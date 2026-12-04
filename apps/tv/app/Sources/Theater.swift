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
    static let cantPlay = "Apple TV can't play this kind of file."

    @Published var open = false
    @Published private(set) var room: WatchRoom?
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
    private var channel: String?
    private var loaded: String?
    private var loading = 0
    private var ticker: Task<Void, Never>?
    private var closing: Task<Void, Never>?
    private var plexStop: Task<Void, Never>?
    private var endObserver: NSObjectProtocol?
    private var endedRun: String?
    private var seeking = false
    private var plex: PlexPlay?
    private var plexReportedAt = Date.distantPast
    private var picks: [String: UInt64] = [:]

    private var nowMs: Double { Date().timeIntervalSince1970 * 1000 }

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
        guard let room, stage == .ready else { return false }
        return room.watches(model?.me)
    }

    var canSkip: Bool { room?.maySkip(model?.me) ?? false }

    func name(of user: String) -> String {
        model?.openServer?.name(of: user) ?? "Someone"
    }

    func reconcile(_ here: ChannelInfo?) {
        pinned = here?.activity_channel != nil
        guard let here, let next = WatchRun(activity: here.activity, media: here.media_watch) else {
            channel = here?.id
            if here == nil { talking = [] }
            if room != nil { endRun() }
            return
        }
        let arriving = channel != here.id
        channel = here.id
        if room?.run.id == next.id { return }
        adopt(next, arriving: arriving)
    }

    private func adopt(_ next: WatchRun, arriving: Bool) {
        closing?.cancel()
        log.info("run \(next.id, privacy: .public) begins, open \(self.open)")
        if let room, room.continues(into: next) {
            self.room = room.carried(into: next)
        } else {
            room = WatchRoom(run: next)
        }
        picks = [:]
        releaseMedia()
        if open || (pinned && arriving) {
            open = true
            begin()
        }
    }

    private func endRun() {
        if let room { log.info("run \(room.run.id, privacy: .public) ended") }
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
        open = false
        releaseMedia()
        if let room, let me = model?.me, me != room.run.starter, room.watches(me) {
            self.room?.participants.removeAll { $0 == me }
            send(input: "leave")
        }
    }

    private func begin() {
        guard let room, let me = model?.me else { return }
        if !room.watches(me) {
            self.room?.participants.append(me)
            send(input: "join")
        }
        load()
        if ticker == nil {
            ticker = Task { [weak self] in
                while !Task.isCancelled {
                    self?.tick()
                    try? await Task.sleep(for: .milliseconds(500))
                }
            }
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
            guard let url = URL(string: text), url.scheme == "https" else {
                stage = .problem(Theater.cantPlay)
                return
            }
            stage = .loading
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
            let stream: PlexStream = try await model.fetch("plex_play", ["server": server, "item": item, "choice": picks])
            guard turn == loading else {
                if let session = stream.session { _ = try? await model.send("plex_stop", ["server": server, "session": session]) }
                return
            }
            guard let url = URL(string: stream.path) else {
                stage = .problem("Plex couldn't play this title.")
                return
            }
            plex = PlexPlay(server: server, item: item, session: stream.session)
            audio = stream.audio
            subtitles = stream.subtitles
            start(url)
        } catch TvError.Refused(let message) {
            if turn == loading { stage = .problem(message) }
        } catch {
            if turn == loading { stage = .problem("Plex couldn't play this title.") }
        }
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
            if stage == .loading || stage == .ready { stage = .problem(plex == nil ? Theater.cantPlay : "Plex couldn't play this title.") }
            return
        case .readyToPlay:
            if stage == .loading { stage = .ready }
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

    private func sync() {
        guard let room, stage == .ready, !seeking else { return }
        let target = room.playback.target(now: nowMs)
        if let length, target >= length - 0.25 {
            if player.timeControlStatus != .paused { player.pause() }
            return
        }
        let current = player.currentTime().seconds
        if current.isFinite, Playback.needsSeek(from: current, to: target) {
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

    private func finished() {
        guard let room, endedRun != room.run.id, room.watches(model?.me) else { return }
        endedRun = room.run.id
        if room.run.starter == model?.me {
            say(Playback(playing: false, position: time, at: nowMs))
        } else {
            send(queue: ["finished": ["run": room.run.id]])
        }
    }

    func togglePlay() {
        guard canControl, let room else { return }
        let current = player.currentTime().seconds
        say(Playback(playing: !room.playback.playing, position: current.isFinite ? current : time, at: nowMs))
    }

    func move(by seconds: Double) {
        guard canControl, let room else { return }
        let current = player.currentTime().seconds
        let from = current.isFinite ? current : time
        let to = min(max(0, from + seconds), max(0, (length ?? from + seconds) - 1))
        say(Playback(playing: room.playback.playing, position: to, at: nowMs))
    }

    func startOver() {
        guard canControl else { return }
        say(Playback(playing: true, position: 0, at: nowMs))
    }

    func skip() {
        guard let room, canSkip else { return }
        send(queue: ["skip": ["run": room.run.id]])
    }

    func pick(audio id: UInt64) {
        picks["audio"] = id
        reload()
    }

    func pick(subtitle id: UInt64) {
        picks["subtitle"] = id
        reload()
    }

    private func reload() {
        guard open, room != nil else { return }
        releaseMedia()
        load()
    }

    private func say(_ playback: Playback) {
        room?.playback = playback
        send(input: ["playback": ["playing": playback.playing, "position": playback.position, "at": Int64(playback.at ?? nowMs)]])
        sync()
    }

    private func send(input: Any) {
        guard let model, let server = model.openServer?.id else { return }
        seq += 1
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
        seq += 1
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
        let result = room.hear(input, by: by, seq: heard["seq"]?.number)
        self.room = room
        log.info("heard \(input.kind, privacy: .public) from \(self.name(of: by), privacy: .public): \(String(describing: result), privacy: .public), playing \(room.playback.playing) at \(room.playback.position)")
        if result == .playback { sync() }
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
