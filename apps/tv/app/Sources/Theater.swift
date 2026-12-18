import AVFoundation
import Foundation
import os

@MainActor
final class Theater: ObservableObject {
    enum Stage: Equatable {
        case idle
        case loading
        case ready
        case problem(String)
        case youtube(String)
        case plexSignIn
    }

    struct Track: Decodable, Equatable, Identifiable {
        let id: UInt64
        let label: String
        let picked: Bool
    }

    struct Watcher: Equatable, Identifiable {
        let id: String
        let name: String
    }

    private struct PlexStream: Decodable {
        let path: String
        let session: String?
        let audio: [Track]
        let subtitles: [Track]
    }

    private struct PlexPlay {
        let server: String
        let item: String
        let session: String?
    }

    static let plexReportEvery = 10.0
    static let betweenVideos = 4.0
    static let syncWaits = 6.0
    static let syncAsks = 3
    static let seatGap = 10.0
    static let arrivalWindow = 15.0
    static let cantPlay = "Apple TV can't play this kind of file."

    static func explain(_ url: URL, error: Error?) async -> String {
        guard let answer = await reply(from: url) else { return words(for: error) }
        if let words = words(forStatus: answer.statusCode) { return words }
        if (200..<300).contains(answer.statusCode), answer.mimeType?.lowercased() == "text/html" {
            return "This link opens a web page, not a video file."
        }
        return words(for: error)
    }

    static func words(forStatus status: Int) -> String? {
        switch status {
        case 401, 403: return "The site that hosts this video won't let Apple TV play it. It may need a sign-in, or the link may have run out."
        case 404, 410: return "There's no video at this link anymore."
        case 429, 500...599: return "The site that hosts this video isn't answering right now. Try again in a little while."
        default: return nil
        }
    }

    private static func reply(from url: URL) async -> HTTPURLResponse? {
        var request = URLRequest(url: url, timeoutInterval: 8)
        request.setValue("bytes=0-1", forHTTPHeaderField: "Range")
        guard let (_, response) = try? await URLSession.shared.bytes(for: request) else { return nil }
        return response as? HTTPURLResponse
    }

    static func words(for error: Error?) -> String {
        guard let error = error as NSError? else { return cantPlay }
        if error.domain != NSURLErrorDomain, let cause = error.userInfo[NSUnderlyingErrorKey] as? NSError, cause.domain == NSURLErrorDomain {
            return words(for: cause)
        }
        if error.domain == NSURLErrorDomain {
            switch error.code {
            case NSURLErrorAppTransportSecurityRequiresSecureConnection, NSURLErrorSecureConnectionFailed, NSURLErrorServerCertificateUntrusted:
                return "This link's site doesn't offer a secure address, so Apple TV won't open it."
            case NSURLErrorFileDoesNotExist, NSURLErrorBadServerResponse, NSURLErrorNoPermissionsToReadFile, NSURLErrorUserAuthenticationRequired:
                return "The site wouldn't hand this video to Apple TV."
            default:
                return "Apple TV couldn't reach this link."
            }
        }
        return cantPlay
    }

    @Published var open = false
    @Published private(set) var room: WatchRoom? {
        didSet { if let queue = room?.queue, queue != oldValue?.queue { VideoNames.shared.learn(queue) } }
    }
    @Published private(set) var stage: Stage = .idle
    @Published private(set) var time = 0.0
    @Published private(set) var length: Double?
    @Published private(set) var talking: [String] = []
    @Published private(set) var audio: [Track] = []
    @Published private(set) var subtitles: [Track] = []
    @Published private(set) var pinned = false

    let player = AVPlayer()
    private let log = Logger(subsystem: "chat.commy.tv", category: "watch")
    weak var model: TvModel?

    private var seq = Date().timeIntervalSince1970 * 1000
    private var channel: String? {
        didSet { if channel != oldValue { arrivedAt = Date() } }
    }
    private var arrivedAt = Date.distantPast
    private var loaded: String?
    private var loading = 0
    private var plexTries = 0
    static let plexRetries = 2
    static let plexRetryWait = 3.0
    private var ticker: Task<Void, Never>?
    private var closing: Task<Void, Never>?
    private var plexStop: Task<Void, Never>?
    private var endObserver: NSObjectProtocol?
    private var endedRun: String?
    private var advancedFrom: String?
    private var startAt: (run: String, seconds: Double)?
    private var seeking = false
    private var plex: PlexPlay?
    private var plexReportedAt = Date.distantPast
    private var picks: [String: UInt64] = [:]
    private var ownRun: OwnRun?
    private var seatHold: Task<Void, Never>?
    private var heldRun: String?
    static let qualityKey = "watch.quality"
    static let plexFailed = "Plex couldn't play this title. Some Dolby Vision movies only play in the Plex app."
    static let qualities: [(name: String, kbps: UInt32?, height: UInt32?)] = [("Original", nil, nil), ("1080p", 20_000, 1080), ("720p", 4_000, 720), ("480p", 1_500, 480)]
    @Published private(set) var quality = UserDefaults.standard.string(forKey: Theater.qualityKey) ?? "Original"
    var showsVideo: Bool {
        guard open, let room, !room.run.listen, stage == .ready else { return false }
        return player.timeControlStatus != .paused
    }

    var playsPlex: Bool {
        if case .plex = room?.run.source { return true }
        return false
    }

    private var choice: [String: Any] {
        var out: [String: Any] = picks
        if let level = Theater.qualities.first(where: { $0.name == quality }) {
            if let kbps = level.kbps { out["maxKbps"] = kbps }
            if let height = level.height { out["maxHeight"] = height }
        }
        return out
    }

    func pick(quality name: String) {
        guard name != quality else { return }
        quality = name
        UserDefaults.standard.set(name, forKey: Theater.qualityKey)
        if playsPlex { reload() }
    }
    private var started: Set<String> = []
    private var synced = true
    private var syncWait: Task<Void, Never>?

    private var nowMs: Double { Date().timeIntervalSince1970 * 1000 }
    private var clock = SharedClock()
    private var clockKeeper: Task<Void, Never>?
    private var sharedMs: Double { clock.now(localMs: nowMs) }

    var watchers: [Watcher] {
        guard let room, let here = model?.listeningNow else { return [] }
        let names = Dictionary(zip(here.voice_user_ids, here.voice_users), uniquingKeysWith: { first, _ in first })
        return room.participants.compactMap { id in names[id].map { Watcher(id: id, name: $0) } }
    }

    var talkingName: String? {
        guard let here = model?.listeningNow else { return nil }
        let names = Dictionary(zip(here.voice_user_ids, here.voice_users), uniquingKeysWith: { first, _ in first })
        return talking.compactMap { names[$0] }.first
    }

    var canControl: Bool {
        guard let room, stage == .ready, synced else { return false }
        return room.watches(model?.me)
    }

    private var keeps: Bool { mine && synced }

    var canSkip: Bool { room?.maySkip(model?.me) ?? false }

    var mine: Bool {
        guard let room, let me = model?.me else { return false }
        return room.run.starter == me
    }

    var takesPlex: Bool { room.map { !$0.run.listen } ?? true }

    func name(of user: String) -> String {
        model?.openServer?.name(of: user) ?? "Someone"
    }

    func reconcile(_ here: ChannelInfo?) {
        pinned = here?.activity_channel != nil
        guard let here, let next = WatchRun(activity: here.activity, media: here.media_watch) else {
            channel = here?.id
            if here == nil { talking = [] }
            if room != nil, !holdsForSeat(in: here) { endRun() }
            return
        }
        channel = here.id
        let arriving = Date().timeIntervalSince(arrivedAt) < Theater.arrivalWindow
        if next.starter == model?.me { ownRun = OwnRun(run: next.id, here: here) }
        if let current = room, current.run.id == next.id {
            if current.run.starter != next.starter { takeOver(current, next) }
            return
        }
        adopt(next, arriving: arriving)
    }

    private func takeOver(_ current: WatchRoom, _ next: WatchRun) {
        log.info("run \(next.id, privacy: .public) now kept by its next starter")
        room = current.handed(to: next)
        if keeps { welcome() }
    }

    private func holdsForSeat(in here: ChannelInfo?) -> Bool {
        if seatHold != nil { return true }
        guard let model, model.screenOnly, model.myVoiceRoom == nil, here?.id == channel else { return false }
        return holdForSeat()
    }

    @discardableResult
    func holdForSeat() -> Bool {
        if seatHold != nil { return true }
        guard let room, room.run.starter == model?.me, ownRun?.run == room.run.id, heldRun != room.run.id else { return false }
        heldRun = room.run.id
        log.info("holding run \(room.run.id, privacy: .public) while the voice seat changes")
        seatHold = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Theater.seatGap))
            guard !Task.isCancelled, let self else { return }
            self.seatHold = nil
            self.reconcile(self.model?.listeningNow)
        }
        return true
    }

    func releaseSeatHold() {
        seatHold?.cancel()
        seatHold = nil
    }

    func startAgainAfterSeat() async {
        guard seatHold != nil, let own = ownRun, room?.run.id == own.run, let server = model?.openServer?.id, let model else { return }
        do {
            _ = try await model.send(own.command, ["serverId": server, own.key: own.value])
            heldRun = nil
            log.info("set run \(own.run, privacy: .public) again after the seat changed")
        } catch {
            log.error("could not set run \(own.run, privacy: .public) again: \(String(describing: error), privacy: .public)")
        }
        releaseSeatHold()
        await model.refreshServer()
        guard let room, room.run.id == own.run else { return }
        send(input: room.syncWire(now: sharedMs))
        if !room.queue.isEmpty { sendLineup() }
    }

    private func adopt(_ next: WatchRun, arriving: Bool) {
        closing?.cancel()
        log.info("run \(next.id, privacy: .public) begins, open \(self.open)")
        if let room, room.continues(into: next) {
            self.room = room.carried(into: next)
        } else {
            room = WatchRoom(run: next)
            syncWait?.cancel()
            synced = started.contains(next.id)
        }
        picks = [:]
        releaseMedia()
        if open || arriving || model?.screenOnly == true {
            open = true
            begin()
        }
    }

    private func askForSync(of run: String) {
        syncWait?.cancel()
        syncWait = Task { [weak self] in
            for _ in 0..<Theater.syncAsks {
                guard !Task.isCancelled, let self, self.room?.run.id == run, !self.synced else { return }
                self.send(input: "join")
                try? await Task.sleep(for: .seconds(Theater.syncWaits / Double(Theater.syncAsks)))
            }
            guard !Task.isCancelled, let self, self.room?.run.id == run else { return }
            self.synced = true
            self.sync()
        }
    }

    private func endRun() {
        if let room {
            log.info("run \(room.run.id, privacy: .public) ended")
            started.remove(room.run.id)
        }
        room = nil
        releaseMedia()
        guard open else { return }
        closing?.cancel()
        closing = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Theater.betweenVideos))
            guard !Task.isCancelled, let self, self.room == nil else { return }
            self.open = false
        }
    }

    func enter() {
        guard room != nil else { return }
        open = true
        begin()
    }

    func close() {
        closing?.cancel()
        ticker?.cancel()
        ticker = nil
        clockKeeper?.cancel()
        clockKeeper = nil
        open = false
        releaseMedia()
        if let room, let me = model?.me, me != room.run.starter, room.watches(me) {
            self.room?.participants.removeAll { $0 == me }
            send(input: "leave")
        }
    }

    private func begin() {
        guard let room, let me = model?.me else { return }
        let joins = !room.watches(me)
        if joins { self.room?.participants.append(me) }
        if !synced {
            askForSync(of: room.run.id)
        } else if joins {
            send(input: "join")
        }
        load()
        if clockKeeper == nil {
            clockKeeper = Task { [weak self] in await self?.keepClock() }
        }
        if ticker == nil {
            ticker = Task { [weak self] in
                while !Task.isCancelled {
                    self?.tick()
                    try? await Task.sleep(for: .milliseconds(500))
                }
            }
        }
    }

    private func keepClock() async {
        while !Task.isCancelled {
            if let model, let answer = try? await model.send("server_clock", [:]) {
                clock.heard(Json.parse(answer))
            }
            try? await Task.sleep(for: SharedClock.refresh)
        }
    }

    private func load() {
        guard let room, loaded != room.run.id else { return }
        loaded = room.run.id
        loading += 1
        switch room.run.source {
        case .youtube(let video):
            stage = .youtube(video)
        case .file:
            stage = .problem("This was shared as a file. Apple TV can't play shared files yet.")
        case .link(let text):
            guard var parts = URLComponents(string: text.trimmingCharacters(in: .whitespacesAndNewlines)), let scheme = parts.scheme?.lowercased(), scheme == "https" || scheme == "http" else {
                stage = .problem(Theater.cantPlay)
                return
            }
            parts.scheme = "https"
            guard let url = parts.url else {
                stage = .problem(Theater.cantPlay)
                return
            }
            stage = .loading
            link = url
            start(url)
        case .plex(let library, let item, _):
            stage = .loading
            let turn = loading
            Task { await loadPlex(server: library, item: item, turn: turn) }
        }
    }

    private func loadPlex(server: String, item: String, turn: Int) async {
        guard let model else { return }
        await plexStop?.value
        let signedIn = (try? await model.send("plex_status", [:])) == "true"
        guard turn == loading else { return }
        guard signedIn else {
            stage = .plexSignIn
            return
        }
        do {
            let stream: PlexStream = try await model.fetch("plex_play", ["server": server, "item": item, "choice": choice])
            guard turn == loading else {
                if let session = stream.session { _ = try? await model.send("plex_stop", ["server": server, "session": session]) }
                return
            }
            guard let url = URL(string: stream.path) else {
                stage = .problem(Theater.plexFailed)
                return
            }
            plex = PlexPlay(server: server, item: item, session: stream.session)
            plexItem = (server, item)
            audio = stream.audio
            subtitles = stream.subtitles
            start(url)
        } catch TvError.Refused(let message) {
            if turn == loading, !retryPlex(server: server, item: item) { stage = .problem(message) }
        } catch {
            if turn == loading, !retryPlex(server: server, item: item) { stage = .problem(Theater.plexFailed) }
        }
    }

    private var plexItem: (server: String, item: String)?
    private var link: URL?

    private func retryPlex(server: String, item: String) -> Bool {
        guard plexTries < Theater.plexRetries else { return false }
        plexTries += 1
        log.info("Plex refused, trying again (\(self.plexTries))")
        stage = .loading
        let turn = loading
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(Theater.plexRetryWait))
            guard let self, turn == self.loading else { return }
            await self.loadPlex(server: server, item: item, turn: turn)
        }
        return true
    }

    private func start(_ url: URL) {
        let item = AVPlayerItem(url: url)
        endObserver = NotificationCenter.default.addObserver(forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.finished() }
        }
        player.replaceCurrentItem(with: item)
    }

    private func releaseMedia() {
        loading += 1
        plexTries = 0
        plexItem = nil
        link = nil
        loaded = nil
        seeking = false
        if let endObserver { NotificationCenter.default.removeObserver(endObserver) }
        endObserver = nil
        if let plex, let model {
            let position = Int(time * 1000)
            plexStop = Task {
                var report: [String: Any] = ["server": plex.server, "item": plex.item, "state": "stopped", "positionMs": position]
                if let session = plex.session { report["session"] = session }
                _ = try? await model.send("plex_report", report)
                if let session = plex.session { _ = try? await model.send("plex_stop", ["server": plex.server, "session": session]) }
            }
        }
        plex = nil
        player.replaceCurrentItem(with: nil)
        time = 0
        length = nil
        audio = []
        subtitles = []
        stage = .idle
    }

    private func tick() {
        guard open, let item = player.currentItem else { return }
        switch item.status {
        case .failed:
            guard stage == .loading || stage == .ready else { return }
            if let failed = plexItem, plex != nil {
                plex = nil
                player.replaceCurrentItem(with: nil)
                if retryPlex(server: failed.server, item: failed.item) { return }
            }
            log.error("the video failed: \(item.error.map { String(describing: $0) } ?? "no reason", privacy: .public)")
            if plexItem == nil, let link {
                explain(link, error: item.error)
            } else {
                stage = .problem(plexItem == nil ? Theater.words(for: item.error) : Theater.plexFailed)
            }
            return
        case .readyToPlay:
            if stage == .loading {
                stage = .ready
                plexTries = 0
                opening()
            }
        default:
            return
        }
        let current = player.currentTime().seconds
        if current.isFinite { time = current }
        let total = item.duration.seconds
        length = total.isFinite && total > 0 ? total : nil
        sync()
        reportPlex()
        if room?.playback.playing == true { model?.noteActivity() }
    }

    private func explain(_ link: URL, error: Error?) {
        player.replaceCurrentItem(with: nil)
        let turn = loading
        Task { [weak self] in
            let words = await Theater.explain(link, error: error)
            guard let self, turn == self.loading else { return }
            self.stage = .problem(words)
        }
    }

    private var live: Bool { player.currentItem?.duration.isIndefinite ?? false }

    private func sync() {
        guard let room, stage == .ready, !seeking else { return }
        let target = room.playback.target(now: sharedMs)
        if let length, target >= length - 0.25 {
            if player.timeControlStatus != .paused { player.pause() }
            return
        }
        let current = player.currentTime().seconds
        if !live, current.isFinite, Playback.needsSeek(from: current, to: target) {
            seeking = true
            let near = CMTime(seconds: 0.3, preferredTimescale: 600)
            player.seek(to: CMTime(seconds: target, preferredTimescale: 600), toleranceBefore: near, toleranceAfter: near) { [weak self] _ in
                Task { @MainActor in self?.seeking = false }
            }
        }
        if room.playback.playing, player.timeControlStatus == .paused {
            player.play()
        } else if !room.playback.playing, player.timeControlStatus != .paused {
            player.pause()
        }
    }

    private func reportPlex() {
        guard let plex, let model, stage == .ready, Date().timeIntervalSince(plexReportedAt) >= Theater.plexReportEvery else { return }
        plexReportedAt = Date()
        var report: [String: Any] = ["server": plex.server, "item": plex.item, "state": player.timeControlStatus == .paused ? "paused" : "playing", "positionMs": Int(time * 1000)]
        if let session = plex.session { report["session"] = session }
        Task { _ = try? await model.send("plex_report", report) }
    }

    private func opening() {
        guard mine, let room, let from = startAt, from.run == room.run.id, room.playback.at == nil, !room.playback.playing else { return }
        startAt = nil
        say(Playback(playing: true, position: from.seconds, at: sharedMs))
    }

    private func finished() {
        guard let room, endedRun != room.run.id, room.watches(model?.me) else { return }
        endedRun = room.run.id
        if !keeps {
            send(queue: ["finished": ["run": room.run.id]])
        } else if room.queue.isEmpty {
            say(Playback(playing: false, position: time, at: sharedMs))
        } else {
            advance()
        }
    }

    private func plexWatch(id: String, library: String, item: String, title: String, starter: String) -> [String: Any] {
        ["id": id, "media": ["provider": "plex", "library": library, "item": item, "title": QueuedWatch.plain(title)], "starter": starter, "started_at": Int64(nowMs)]
    }

    func play(plex library: String, item: String, title: String, from seconds: Double) async -> String? {
        await model?.backFromAfk()
        guard let model, let me = model.me, let server = model.openServer?.id, model.listening != nil else { return "Join a voice room first." }
        let id = UUID().uuidString.lowercased()
        started.insert(id)
        do {
            _ = try await model.send("set_media_watch", ["serverId": server, "watch": plexWatch(id: id, library: library, item: item, title: title, starter: me)])
        } catch TvError.Refused(let message) {
            return message
        } catch {
            return "That could not be started."
        }
        log.info("started \(id, privacy: .public) from Plex")
        startAt = (id, max(0, seconds))
        Task {
            try? await Task.sleep(for: .milliseconds(600))
            await model.refreshServer()
            if room?.run.id == id { enter() }
        }
        return nil
    }

    func queue(plex library: String, item: String, title: String) -> String? {
        guard let room, let me = model?.me else { return "Nothing is playing in this room." }
        guard !room.run.listen else { return "Plex titles can't be added to Listen together yet." }
        guard room.queue.count < QueuedWatch.most else { return "Up next is full." }
        let plain = QueuedWatch.plain(title)
        let change: [String: Any] = ["add": ["source": QueuedWatch.standIn, "title": plain, "media": ["provider": "plex", "library": library, "item": item, "title": plain]]]
        if !room.watches(me) {
            self.room?.participants.append(me)
            send(input: "join")
        }
        if keeps {
            keep(change, by: me)
        } else {
            send(queue: change)
        }
        return nil
    }

    func remove(_ item: QueuedWatch) {
        guard let me = model?.me, mine || item.by == me else { return }
        let change: [String: Any] = ["remove": ["slot": item.slot]]
        if keeps {
            keep(change, by: me)
        } else {
            send(queue: change)
        }
    }

    func mayRemove(_ item: QueuedWatch) -> Bool {
        mine || item.by == model?.me
    }

    func stopForEveryone() {
        guard mine, let room, let model, let server = model.openServer?.id else { return }
        let plex: Bool
        if case .plex = room.run.source { plex = true } else { plex = false }
        Task {
            do {
                if plex {
                    _ = try await model.send("set_media_watch", ["serverId": server, "watch": NSNull()])
                } else {
                    _ = try await model.send("set_activity", ["serverId": server, "activity": NSNull()])
                }
                await model.refreshServer()
            } catch {
                log.error("could not stop: \(String(describing: error), privacy: .public)")
            }
        }
    }

    private func keep(_ change: [String: Any], by: String) {
        guard let data = try? JSONSerialization.data(withJSONObject: change), let asked = Json.parse(String(decoding: data, as: UTF8.self)) else { return }
        keep(asked, by: by)
    }

    private func keep(_ change: Json, by: String) {
        guard keeps, var room else { return }
        let kept = room.keep(change, by: by)
        self.room = room
        log.info("kept \(change.kind, privacy: .public) from \(self.name(of: by), privacy: .public): \(String(describing: kept), privacy: .public)")
        switch kept {
        case .lineup: sendLineup()
        case .advance: advance()
        case .nothing: break
        }
    }

    private func sendLineup() {
        guard keeps, let room else { return }
        send(queue: room.lineupWire)
    }

    private func advance() {
        guard keeps, let room, let model, let me = model.me, let server = model.openServer?.id,
              let next = room.queue.first, advancedFrom != room.run.id else { return }
        advancedFrom = room.run.id
        let id = UUID().uuidString.lowercased()
        started.insert(id)
        Task {
            do {
                if case .plex(let library, let item, let title) = next.source {
                    _ = try await model.send("set_media_watch", ["serverId": server, "watch": plexWatch(id: id, library: library, item: item, title: title, starter: me)])
                } else {
                    var activity: [String: Any] = ["id": id, "kind": ["watch": ["source": next.sourceWire]], "starter": me, "started_at": Int64(nowMs)]
                    if room.run.listen { activity["more"] = "listen" }
                    _ = try await model.send("set_activity", ["serverId": server, "activity": activity])
                }
            } catch {
                advancedFrom = nil
                log.error("could not play the next one: \(String(describing: error), privacy: .public)")
                return
            }
            await model.refreshServer()
            guard var carried = self.room, carried.run.id == id else { return }
            let started = sharedMs
            carried.playback = Playback(playing: true, position: 0, at: started)
            self.room = carried
            send(input: carried.syncWire(now: started))
            sendLineup()
            sync()
        }
    }

    func togglePlay() {
        guard canControl, let room else { return }
        let current = player.currentTime().seconds
        say(Playback(playing: !room.playback.playing, position: current.isFinite ? current : time, at: sharedMs))
    }

    func move(by seconds: Double) {
        guard canControl, let room else { return }
        let current = player.currentTime().seconds
        let from = current.isFinite ? current : time
        let to = min(max(0, from + seconds), max(0, (length ?? from + seconds) - 1))
        say(Playback(playing: room.playback.playing, position: to, at: sharedMs))
    }

    func startOver() {
        guard canControl else { return }
        say(Playback(playing: true, position: 0, at: sharedMs))
    }

    func skip() {
        guard let room, canSkip else { return }
        if keeps {
            advance()
        } else {
            send(queue: ["skip": ["run": room.run.id]])
        }
    }

    func pick(audio id: UInt64) {
        picks["audio"] = id
        reload(audio: audio.map { Track(id: $0.id, label: $0.label, picked: $0.id == id) }, subtitles: subtitles)
    }

    func pick(subtitle id: UInt64) {
        picks["subtitle"] = id
        reload(audio: audio, subtitles: subtitles.map { Track(id: $0.id, label: $0.label, picked: $0.id == id) })
    }

    private func reload(audio keptAudio: [Track]? = nil, subtitles keptSubtitles: [Track]? = nil) {
        guard open, room != nil else { return }
        let (heldAudio, heldSubtitles) = (keptAudio ?? audio, keptSubtitles ?? subtitles)
        releaseMedia()
        audio = heldAudio
        subtitles = heldSubtitles
        load()
    }

    private func say(_ playback: Playback) {
        room?.playback = playback
        send(input: ["playback": ["playing": playback.playing, "position": playback.position, "at": Int64(playback.at ?? sharedMs)]])
        sync()
    }

    private func send(input: Any) {
        guard let model, let server = model.openServer?.id else { return }
        seq = max(seq + 1, nowMs)
        let number = Int64(seq)
        let kind = (input as? String) ?? (input as? [String: Any])?.keys.first ?? "other"
        Task { [log] in
            do {
                _ = try await model.send("send_activity_input", ["serverId": server, "seq": number, "input": input])
                log.info("sent \(kind, privacy: .public)")
            } catch {
                log.error("could not send \(kind, privacy: .public): \(String(describing: error), privacy: .public)")
            }
        }
    }

    private func send(queue change: [String: Any]) {
        guard let model, let server = model.openServer?.id else { return }
        seq = max(seq + 1, nowMs)
        let number = Int64(seq)
        let kind = change.keys.first ?? "other"
        Task { [log] in
            do {
                _ = try await model.send("send_activity_queue", ["serverId": server, "seq": number, "change": change])
                log.info("sent queue \(kind, privacy: .public)")
            } catch {
                log.error("could not send queue \(kind, privacy: .public): \(String(describing: error), privacy: .public)")
            }
        }
    }

    func hear(_ payload: String) {
        guard var room, let heard = Json.parse(payload),
              heard["server"]?.text == model?.openServer?.id, heard["channel"]?.text == model?.listening?.id,
              let by = heard["by"]?.text, let input = heard["input"] else { return }
        if by == model?.me, let theirs = heard["seq"]?.number { seq = max(seq, theirs) }
        let result = room.hear(input, by: by, seq: heard["seq"]?.number)
        self.room = room
        log.info("heard \(input.kind, privacy: .public) from \(self.name(of: by), privacy: .public): \(String(describing: result), privacy: .public), playing \(room.playback.playing) at \(room.playback.position)")
        switch result {
        case .playback, .missedJoin:
            if !synced {
                syncWait?.cancel()
                synced = true
            }
            sync()
            if result == .missedJoin, keeps { welcome() }
        case .people, .rejoined:
            if keeps, input.text == "join" { welcome() }
        case .asked(let change):
            keep(change, by: by)
        case .ignored, .lineup:
            break
        }
    }

    private func welcome() {
        guard let room else { return }
        send(input: room.syncWire(now: sharedMs))
        if !room.queue.isEmpty { sendLineup() }
    }

    func plexLinked() {
        guard open, stage == .plexSignIn else { return }
        loaded = nil
        load()
    }

    func heardSpeaking(_ payload: String) {
        guard let heard = Json.parse(payload), let user = heard["user"]?.text, user != model?.me else { return }
        let speaking = heard["speaking"]?.flag ?? false
        if speaking, !talking.contains(user) {
            talking.append(user)
        } else if !speaking {
            talking.removeAll { $0 == user }
        }
    }
}
