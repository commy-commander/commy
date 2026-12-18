import AVFoundation
import AVKit
import Foundation
import SwiftUI

struct ServerRow: Decodable, Identifiable, Hashable {
    let id: String
    let name: String
    let member_count: Int
    let icon: String?
}

enum Stage: Equatable {
    case starting
    case signedOut(problem: String?)
    case showingCode(SignInCode)
    case opening(String)
    case ready
}

@MainActor
final class TvModel: ObservableObject {
    @Published var stage: Stage = .starting
    @Published var servers: [ServerRow] = []
    @Published var openServer: ServerInfo?
    @Published var openChannel: ChannelInfo?
    @Published var messages: [MessageInfo] = []
    @Published var listening: ChannelInfo?
    @Published private(set) var screenOnly = false
    @Published var voiceProblem: String?
    @Published var watching: Watch?
    @Published var frame: Frame?
    @Published var watchProblem: String?
    @Published var me: String?
    @Published var myName: String?
    @Published var live: [LiveItem] = []
    @Published var room: String?
    @Published var showingPeople = false
    @Published var dmWanted: DmThread?
    @Published private(set) var dmThreads: [DmThread] = []
    @Published private(set) var openDm: DmThread?
    @Published private(set) var dmMessages: [MessageInfo] = []
    @Published private(set) var mic: String?
    @Published private(set) var muted = true
    @Published var pickingMic = false
    @Published var micProblem: String?
    @Published private(set) var hushed = false
    @Published private(set) var blocked: Set<String> = []
    @Published private(set) var safety: SafetyStep?
    private var atHome = true
    var pendingChannel: String?

    let theater = Theater()
    let plex = PlexLibrary()
    let expressions = Expressions()

    let server: URL
    private var host: CoreHost!
    private var core: TvClient!
    private var signIn: Task<Void, Never>?
    private var frames: FrameDecoder!
    private var keepActive: Task<Void, Never>?
    private var keepWithCompany: Task<Void, Never>?
    private var roomBeforeAfk: (left: ChannelInfo, afk: String)?
    private var lastActivity = Date.distantPast
    private var liveSoon: Task<Void, Never>?

    init() {
        let configured = Bundle.main.object(forInfoDictionaryKey: "CommyAccountServer") as? String
        server = URL(string: configured ?? "https://commy.chat")!
        let frames = FrameDecoder { [weak self] feed, user, frame in
            Task { @MainActor in self?.show(feed, user, frame) }
        }
        self.frames = frames
        startCore()
        theater.model = self
        plex.model = self
        Clicks.videoOnScreen = { [weak self] in self?.videoOnScreen ?? false }
        Faces.shared.model = self
        expressions.model = self
    }

    var videoOnScreen: Bool { watching != nil || theater.showsVideo }

    var listeningNow: ChannelInfo? {
        guard let listening else { return nil }
        return openServer?.channels.first { $0.id == listening.id } ?? listening
    }

    var myVoiceRoom: String? {
        guard let me else { return nil }
        return openServer?.members.first { $0.id == me }?.voice_channel
    }

    func voiceElsewhere(in channel: ChannelInfo) -> Bool {
        myVoiceRoom == channel.id && (screenOnly || listening?.id != channel.id)
    }

    func start() async {
        if Keychain.read(CoreHost.sessionTokenKey) == nil {
            stage = .signedOut(problem: nil)
            if ProcessInfo.processInfo.arguments.contains("-signInNow") { beginSignIn() }
        } else {
            await open()
        }
    }

    func beginSignIn() {
        signIn?.cancel()
        let flow = DeviceSignIn(server: server)
        signIn = Task {
            do {
                let token = try await flow.run { code in
                    await MainActor.run { self.stage = .showingCode(code) }
                }
                Keychain.write(CoreHost.sessionTokenKey, token)
                await open()
            } catch SignInProblem.refused(let message) {
                stage = .signedOut(problem: message)
            } catch is CancellationError {
                stage = .signedOut(problem: nil)
            } catch {
                stage = .signedOut(problem: "Could not reach \(server.host ?? "the account server").")
            }
        }
    }

    private func startCore() {
        let frames = frames!
        host = CoreHost(server: server) { [weak self] event, payload in
            if let feed = FrameDecoder.feed(of: event) {
                frames.offer(feed, payload)
            } else {
                Task { @MainActor in self?.heard(event, payload) }
            }
        }
        core = TvClient(host: host, origin: server.absoluteString, relays: nil)
    }

    func signOut() async {
        signIn?.cancel()
        if let watch = watching { await stopWatching(watch) }
        if listening != nil, let id = openServer?.id {
            _ = try? await send(screenOnly ? "set_screen_room" : "set_voice_channel", ["serverId": id])
            listening = nil
        }
        closeServer()
        _ = try? await core.invoke(cmd: "account_sign_out", args: "{}")
        Keychain.remove(CoreHost.sessionTokenKey)
        host.stopVoice()
        keepActive?.cancel()
        keepWithCompany?.cancel()
        liveSoon?.cancel()
        plex.forget()
        servers = []
        dmThreads = []
        openDm = nil
        dmMessages = []
        live = []
        me = nil
        myName = nil
        hushed = false
        watchProblem = nil
        micProblem = nil
        pendingChannel = nil
        startCore()
        stage = .signedOut(problem: nil)
    }

    private func ask(_ cmd: String) async throws -> Any {
        let reply = try await core.invoke(cmd: cmd, args: "{}")
        return try JSONSerialization.jsonObject(with: Data(reply.utf8), options: [.fragmentsAllowed])
    }

    func send(_ cmd: String, _ args: [String: Any]) async throws -> String {
        let encoded = String(decoding: try JSONSerialization.data(withJSONObject: args), as: UTF8.self)
        return try await core.invoke(cmd: cmd, args: encoded)
    }

    func fetch<T: Decodable>(_ cmd: String, _ args: [String: Any]) async throws -> T {
        let reply = try await send(cmd, args)
        return try JSONDecoder().decode(T.self, from: Data(reply.utf8))
    }

    var hearsRoom: Bool { listening != nil && !screenOnly && !hushed }

    func toggleHearingRoom() async {
        if screenOnly, let channel = listening {
            hush(false)
            _ = await takeVoice(in: channel)
        } else {
            hush(!hushed)
        }
    }

    private func hush(_ on: Bool) {
        hushed = on
        host.hush(on)
    }

    func listen(to channel: ChannelInfo) async {
        voiceProblem = nil
        if voiceElsewhere(in: channel) {
            _ = await beScreen(in: channel)
        } else {
            _ = await takeVoice(in: channel)
        }
    }

    private func takeVoice(in channel: ChannelInfo) async -> Bool {
        guard let server = openServer else { return false }
        do {
            _ = try await send("set_muted", ["muted": mic == nil || muted])
            _ = try await send("set_voice_channel", ["serverId": server.id, "channelId": channel.id])
            screenOnly = false
            listening = channel
            noteActivity()
            keepActiveWithCompany()
            await refreshServer()
            return true
        } catch TvError.Refused(let message) {
            voiceProblem = message
        } catch {
            voiceProblem = "Could not join \(channel.name)."
        }
        return false
    }

    private func beScreen(in channel: ChannelInfo) async -> Bool {
        guard let server = openServer else { return false }
        do {
            _ = try await send("set_screen_room", ["serverId": server.id, "channelId": channel.id])
        } catch TvError.Refused(let message) {
            voiceProblem = message
            return false
        } catch {
            voiceProblem = "Could not use this TV as the screen."
            return false
        }
        dropMic()
        screenOnly = true
        listening = channel
        await refreshServer()
        return true
    }

    private func handedOver() async {
        dropMic()
        theater.holdForSeat()
        for attempt in 0..<TvModel.screenTries {
            if attempt > 0 { try? await Task.sleep(for: .seconds(1)) }
            await refreshServer()
            if let room = myVoiceRoom, let channel = openServer?.channels.first(where: { $0.id == room }), await beScreen(in: channel) {
                voiceProblem = nil
                await theater.startAgainAfterSeat()
                return
            }
        }
        theater.releaseSeatHold()
        screenOnly = false
        listening = nil
        theater.reconcile(nil)
        voiceProblem = "You joined voice on another device."
    }

    private func screenEnded(_ payload: String) async {
        let ended = Json.parse(payload)
        guard screenOnly, let server = openServer, ended?["server"]?.text == server.id, ended?["channel"]?.text == listening?.id else { return }
        screenOnly = false
        let why = ended?["why"]?.text ?? ""
        switch why {
        case "moved":
            if let to = ended?["room"]?.text, let channel = server.channels.first(where: { $0.id == to }), await beScreen(in: channel) {
                theater.reconcile(listeningNow)
                return
            }
        case "left":
            theater.holdForSeat()
            if let channel = listeningNow, await takeVoice(in: channel) {
                await theater.startAgainAfterSeat()
                return
            }
            theater.releaseSeatHold()
        default:
            break
        }
        listening = nil
        theater.reconcile(nil)
        voiceProblem = why == "taken" ? "The picture moved back to your phone or computer." : "Your phone or computer left this room. Press Listen on this TV to stay."
    }

    func watch(_ watch: Watch, in channel: ChannelInfo) async {
        guard let server = openServer else { return }
        if listening?.id != channel.id { await listen(to: channel) }
        frame = nil
        watchProblem = nil
        watching = watch
        keepActiveWhileWatching()
        do {
            _ = try await send(watch.feed.watchCommand, ["serverId": server.id, "userId": watch.user])
        } catch TvError.Refused(let message) {
            if watching == watch { watchProblem = message }
        } catch {
            if watching == watch { watchProblem = "Could not open \(watch.name)'s stream." }
        }
    }

    func stopWatching(_ watch: Watch) async {
        if watching == watch {
            watching = nil
            frame = nil
            watchProblem = nil
        }
        _ = try? await send(watch.feed.stopCommand, ["userId": watch.user])
    }

    static let micWaits = 24
    static let screenTries = 4

    var micPickerWorks: Bool { AVContinuityDevicePickerViewController.isSupported }

    func wantMic() async {
        micProblem = nil
        guard await withCheckedContinuation({ answer in AVAudioApplication.requestRecordPermission { answer.resume(returning: $0) } }) else {
            micProblem = "Commy isn't allowed to use a microphone. Allow it in Settings on this Apple TV."
            return
        }
        if AVAudioSession.sharedInstance().isInputAvailable, await startMic() { return }
        if micPickerWorks {
            _ = await AVCaptureDevice.requestAccess(for: .video)
            pickingMic = true
        } else {
            micProblem = "This Apple TV can't use an iPhone as a microphone."
        }
    }

    func micPicked(_ connected: Bool) async {
        guard connected else {
            micProblem = "No iPhone was connected. Pick your iPhone in the list, then accept on the iPhone."
            return
        }
        micProblem = "Connecting to your iPhone's microphone."
        for _ in 0..<TvModel.micWaits {
            if host.micShowing { break }
            try? await Task.sleep(for: .milliseconds(500))
        }
        guard listening != nil, !screenOnly else {
            micProblem = nil
            return
        }
        guard host.micShowing else {
            micProblem = "Your iPhone connected, but its microphone didn't show up on this Apple TV."
            return
        }
        for _ in 0..<5 {
            if await startMic() { return }
            try? await Task.sleep(for: .milliseconds(800))
        }
        micProblem = "Your iPhone's microphone showed up, but it could not be started."
    }

    private func startMic() async -> Bool {
        let core = core!
        let on = await host.startMic(send: { core.voiceFrame(pcm: $0) }, lost: { [weak self] in
            Task { @MainActor in await self?.micWentAway() }
        })
        guard on, listening != nil, !screenOnly else {
            if on { host.stopMic() }
            return false
        }
        mic = host.micName ?? "iPhone"
        micProblem = nil
        await setMuted(false)
        return true
    }

    private func micWentAway() async {
        guard mic != nil else { return }
        mic = nil
        micProblem = "The iPhone's microphone disconnected. Your mic is off."
        await setMuted(true)
    }

    private func dropMic() {
        micProblem = nil
        guard mic != nil else { return }
        host.stopMic()
        mic = nil
        muted = true
    }

    func setMuted(_ now: Bool) async {
        muted = now || mic == nil
        noteActivity()
        _ = try? await send("set_muted", ["muted": muted])
    }

    func noteActivity() {
        guard listening != nil, Date().timeIntervalSince(lastActivity) > 30 else { return }
        lastActivity = Date()
        Task { _ = try? await send("note_user_activity", [:]) }
    }

    private func keepActiveWhileWatching() {
        keepActive?.cancel()
        keepActive = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, self.watching != nil else { return }
                self.noteActivity()
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    var hasCompany: Bool {
        guard let here = listeningNow, let me else { return false }
        return here.voice_user_ids.contains { $0 != me }
    }

    private func keepActiveWithCompany() {
        keepWithCompany?.cancel()
        keepWithCompany = Task { [weak self] in
            while !Task.isCancelled {
                guard let self, self.listening != nil, !self.screenOnly else { return }
                if self.hasCompany { self.noteActivity() }
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    func backFromAfk() async {
        guard let before = roomBeforeAfk else { return }
        roomBeforeAfk = nil
        guard listening?.id == before.afk, let room = openServer?.channels.first(where: { $0.id == before.left.id }) else { return }
        voiceProblem = nil
        await listen(to: room)
    }

    private func movedAway(_ payload: String) {
        let moved = (try? JSONSerialization.jsonObject(with: Data(payload.utf8))) as? [String: Any]
        guard let server = openServer, moved?["server"] as? String == server.id, let to = moved?["channel"] as? String else { return }
        roomBeforeAfk = listening.map { (left: $0, afk: to) }
        listening = server.channels.first { $0.id == to }
        theater.reconcile(listeningNow)
        let name = moved?["name"] as? String ?? "the AFK room"
        voiceProblem = "Moved to \(name) because nothing was pressed for a while."
        Task { await refreshServer() }
    }

    private func show(_ feed: Feed, _ user: String, _ frame: Frame) {
        guard let watching, watching.feed == feed, watching.user == user else { return }
        self.frame = frame
    }

    func stopListening() async {
        guard let server = openServer, listening != nil else { return }
        let screen = screenOnly
        screenOnly = false
        listening = nil
        theater.reconcile(nil)
        dropMic()
        _ = try? await send(screen ? "set_screen_room" : "set_voice_channel", ["serverId": server.id])
    }

    func arrive(at id: String) async {
        atHome = false
        if openServer?.id != id {
            if listening != nil { await stopListening() }
            openServer = nil
            await open(server: id)
            return
        }
        let wanted = openServer?.channels.first { $0.id == pendingChannel }
        pendingChannel = nil
        if let wanted, wanted.isVoice {
            room = wanted.id
        } else if let wanted, wanted.holdsMessages {
            await open(channel: wanted)
        }
    }

    func leaveServer() {
        guard listening != nil else {
            closeServer()
            return
        }
        atHome = true
        room = nil
        refreshLiveSoon()
    }

    func open(server id: String) async {
        openChannel = nil
        messages = []
        room = nil
        openServer = try? await fetch("get_server", ["serverId": id])
        if let members = openServer?.members { Faces.shared.learn(members) }
        let wanted = openServer?.channels.first { $0.id == pendingChannel }
        pendingChannel = nil
        if let wanted, wanted.holdsMessages {
            await open(channel: wanted)
        } else if let first = openServer?.groups.flatMap(\.channels).first(where: { $0.holdsMessages }) {
            await open(channel: first)
        }
        if let wanted, wanted.isVoice { room = wanted.id }
    }

    func say(_ words: String) async -> String? {
        let text = words.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let server = openServer, let channel = openChannel, !text.isEmpty else { return nil }
        noteActivity()
        do {
            _ = try await send("send_message", ["serverId": server.id, "channelId": channel.id, "content": text])
            await refreshMessages()
            return nil
        } catch TvError.Refused(let message) {
            return message
        } catch {
            return "That message could not be sent."
        }
    }

    func refreshDms() async {
        guard stage == .ready else { return }
        let found: [DmThread]? = try? await fetch("list_dm_threads", [:])
        if let found { dmThreads = found.filter { $0.kind == "inbox" && $0.blocked != true } }
        await refreshDmMessages()
    }

    func message(_ person: MemberInfo) async {
        await message(user: person.id)
    }

    func message(user: String) async {
        guard let thread: DmThread = try? await fetch("open_dm", ["userId": user]) else { return }
        dmWanted = thread
    }

    func ask(about target: ReportTarget) {
        safety = .menu(target)
    }

    func step(_ next: SafetyStep) {
        safety = nil
        Task {
            try? await Task.sleep(for: .milliseconds(350))
            safety = next
        }
    }

    func dropSafety() {
        safety = nil
    }

    func loadSafety() async {
        guard let view: SafetyView = try? await fetch("get_safety", [:]) else { return }
        blocked = Set(view.blocked.map(\.id))
    }

    func setBlocked(_ target: ReportTarget, _ on: Bool) async {
        do {
            _ = try await send("set_blocked", ["userId": target.user, "blocked": on])
            await loadSafety()
            await refreshDms()
            if on, openDm?.user == target.user || dmWanted?.user == target.user { dmWanted = nil }
            step(.done(target, on ? "Blocked \(target.name)" : "Unblocked \(target.name)", offerBlock: false))
        } catch TvError.Refused(let message) {
            step(.done(target, message, offerBlock: false))
        } catch {
            step(.done(target, on ? "\(target.name) could not be blocked. Try again." : "\(target.name) could not be unblocked. Try again.", offerBlock: false))
        }
    }

    private func sharedServer(with user: String) async -> String? {
        if let server = openServer, server.members.contains(where: { $0.id == user }) { return server.id }
        for row in servers {
            guard let info: ServerInfo = try? await fetch("get_server", ["serverId": row.id]) else { continue }
            if info.members.contains(where: { $0.id == user }) { return row.id }
        }
        return nil
    }

    func report(_ target: ReportTarget, reason: ReportReason) async {
        var server = target.serverId
        if server == nil { server = await sharedServer(with: target.user) }
        guard let server else {
            step(.done(target, "You can report \(target.name) once you share a server. You can still block them.", offerBlock: true))
            return
        }
        var args: [String: Any] = ["serverId": server, "userId": target.user, "reason": reason.rawValue, "note": ""]
        if let message = target.messageId, let channel = target.channelId {
            args["channelId"] = channel
            args["messageIds"] = [message]
        }
        do {
            let reply = try await send("report_user", args)
            let sent = try? JSONDecoder().decode(ReportSent.self, from: Data(reply.utf8))
            step(.done(target, sent?.words ?? "Report sent", offerBlock: true))
        } catch TvError.Refused(let message) {
            step(.done(target, message, offerBlock: false))
        } catch {
            step(.done(target, "The report was not sent. Try again.", offerBlock: false))
        }
    }

    func open(dm thread: DmThread) async {
        openDm = thread
        dmMessages = []
        await refreshDmMessages()
    }

    func closeDm(_ thread: DmThread) {
        guard openDm == thread else { return }
        openDm = nil
        dmMessages = []
    }

    private func refreshDmMessages() async {
        guard let thread = openDm else { return }
        let found: [DmMessage]? = try? await fetch("get_dm_messages", ["userId": thread.user])
        if let found, openDm?.user == thread.user { dmMessages = found.map { $0.shown(myName: myName) } }
    }

    func say(_ words: String, to thread: DmThread) async -> String? {
        let text = words.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return nil }
        do {
            _ = try await send("send_dm", ["userId": thread.user, "content": text])
            await refreshDms()
            return nil
        } catch TvError.Refused(let message) {
            return message
        } catch {
            return "That message could not be sent."
        }
    }

    func refreshLive() async {
        guard stage == .ready, atHome else { return }
        var found: [LiveItem] = []
        for row in servers.prefix(12) {
            guard let info: ServerInfo = try? await fetch("get_server", ["serverId": row.id]) else { continue }
            found += info.live(for: row)
            Faces.shared.learn(info.members)
        }
        live = found.sorted { $0.rank < $1.rank }
        await refreshDms()
    }

    private func refreshLiveSoon() {
        liveSoon?.cancel()
        liveSoon = Task { [weak self] in
            try? await Task.sleep(for: .seconds(1))
            guard !Task.isCancelled else { return }
            await self?.refreshLive()
        }
    }

    func open(channel: ChannelInfo) async {
        noteActivity()
        showingPeople = false
        openChannel = channel
        messages = []
        await refreshMessages()
    }

    func closeServer() {
        if listening != nil, let id = openServer?.id {
            let leave = screenOnly ? "set_screen_room" : "set_voice_channel"
            Task { _ = try? await send(leave, ["serverId": id]) }
        }
        screenOnly = false
        listening = nil
        theater.reconcile(nil)
        dropMic()
        voiceProblem = nil
        room = nil
        atHome = true
        openServer = nil
        openChannel = nil
        showingPeople = false
        dmWanted = nil
        messages = []
        refreshLiveSoon()
    }

    func refreshServer() async {
        guard let id = openServer?.id else { return }
        guard let fresh: ServerInfo = try? await fetch("get_server", ["serverId": id]), openServer?.id == id else { return }
        openServer = fresh
        Faces.shared.learn(fresh.members)
        if let channel = openChannel, let current = fresh.channels.first(where: { $0.id == channel.id }) { openChannel = current }
        theater.reconcile(listeningNow)
    }

    private func refreshMessages() async {
        guard let server = openServer, let channel = openChannel, channel.holdsMessages else { return }
        let found: [MessageInfo]? = try? await fetch("get_messages", ["serverId": server.id, "channelId": channel.id])
        if let found, openChannel?.id == channel.id { messages = found }
    }

    private func open() async {
        stage = .opening("Signing in")
        do {
            let status = try await ask("account_status") as? [String: Any]
            guard status?["signed_in"] as? Bool == true else {
                Keychain.remove(CoreHost.sessionTokenKey)
                stage = .signedOut(problem: "Your sign-in ended. Sign in again.")
                return
            }
            stage = .opening("Opening your servers")
            let unlock = try await ask("web_unlock") as? [String: Any]
            follow(unlock)
        } catch {
            stage = .signedOut(problem: "\(error)")
        }
    }

    private func follow(_ unlock: [String: Any]?) {
        switch unlock?["state"] as? String {
        case "unlocked":
            stage = .ready
            Task {
                await refreshServers()
                await learnMe()
                await loadSafety()
                await refreshDms()
            }
        case "asking":
            stage = .opening("Approve this Apple TV on your phone or computer")
        case "signed_out":
            stage = .signedOut(problem: unlock?["detail"] as? String)
        default:
            let detail = unlock?["detail"] as? String
            stage = .opening(detail?.isEmpty == false ? detail! : "Opening your servers")
        }
    }

    private func learnMe() async {
        guard me == nil, let reply = try? await core.invoke(cmd: "get_user", args: "{}") else { return }
        let user = Json.parse(reply)
        me = user?["id"]?.text
        myName = user?["display_name"]?.text ?? user?["username"]?.text
        if let me { Faces.shared.learn(id: me, avatar: user?["avatar"]?.text, provider: user?["node"]?.text) }
    }

    private func refreshServers() async {
        guard let reply = try? await core.invoke(cmd: "list_servers", args: "{}") else { return }
        servers = (try? JSONDecoder().decode([ServerRow].self, from: Data(reply.utf8))) ?? []
        refreshLiveSoon()
    }

    private func heard(_ event: String, _ payload: String) {
        switch event {
        case "web-unlock-changed":
            let unlock = (try? JSONSerialization.jsonObject(with: Data(payload.utf8))) as? [String: Any]
            follow(unlock)
        case "servers-changed", "web-servers-loaded":
            if stage == .ready { Task { await refreshServers() } }
        case "server-event":
            if stage == .ready { Task { await refreshServers(); await refreshServer() } }
        case "message-created":
            Task { await refreshMessages() }
        case "safety-changed":
            Task { await loadSafety() }
        case "dm-changed", "dm-received", "dm-sending":
            Task { await refreshDms() }
        case "afk-moved":
            movedAway(payload)
        case "activity-input":
            theater.hear(payload)
        case "voice-speaking":
            theater.heardSpeaking(payload)
        case "plex-link-changed":
            theater.plexLinked()
            plex.linkChanged(payload == "true")
        case "voice-elsewhere":
            Task { await handedOver() }
        case "screen-ended":
            Task { await screenEnded(payload) }
        default:
            break
        }
    }
}
