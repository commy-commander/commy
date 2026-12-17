import Foundation

enum WatchSource: Equatable {
    case link(String)
    case file(String)
    case youtube(String)
    case plex(library: String, item: String, title: String)

    init?(wire: Json?, media: Json?) {
        if let media, media["provider"]?.text == "plex", let library = media["library"]?.text, let item = media["item"]?.text {
            self = .plex(library: library, item: item, title: media["title"]?.text ?? "")
        } else if let url = wire?["link"]?["url"]?.text, !url.isEmpty {
            self = .link(url)
        } else if let video = wire?["youtube"]?["video"]?.text, !video.isEmpty {
            self = .youtube(video)
        } else if let name = wire?["attachment"]?["attachment"]?["filename"]?.text {
            self = .file(name)
        } else {
            return nil
        }
    }

    func title(listen: Bool) -> String {
        switch self {
        case .plex(_, _, let title):
            return title.isEmpty ? (listen ? "Song" : "Video") : title
        case .youtube:
            return "YouTube video"
        case .file(let name):
            return WatchSource.tidy(name)
        case .link(let url):
            let file = url.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? url
            let last = file.split(separator: "/").last.map(String.init) ?? url
            return WatchSource.tidy(last.removingPercentEncoding ?? last)
        }
    }

    static let endings = ["mp4", "m4v", "mov", "webm", "ogg", "oga", "mp3", "m4a", "aac", "opus", "flac", "wav", "m3u8"]

    static func tidy(_ name: String) -> String {
        let parts = name.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count > 1, let last = parts.last, endings.contains(last.lowercased()) else { return name }
        let bare = parts.dropLast().joined(separator: ".").replacingOccurrences(of: "_", with: " ").trimmingCharacters(in: .whitespaces)
        return bare.isEmpty ? name : bare
    }
}

struct WatchRun: Equatable, Identifiable {
    let id: String
    let source: WatchSource
    let starter: String
    let listen: Bool

    var title: String { source.title(listen: listen) }

    init?(activity: Json?, media: Json?) {
        if let media, let id = media["id"]?.text, let starter = media["starter"]?.text, let source = WatchSource(wire: nil, media: media["media"]) {
            self.id = id
            self.source = source
            self.starter = starter
            self.listen = media["listen"]?.flag ?? false
        } else if let activity, let id = activity["id"]?.text, let starter = activity["starter"]?.text,
                  activity["more"]?["trivia"] == nil,
                  let source = WatchSource(wire: activity["kind"]?["watch"]?["source"], media: nil) {
            self.id = id
            self.source = source
            self.starter = starter
            self.listen = activity["more"]?.text == "listen"
        } else {
            return nil
        }
    }
}

struct OwnRun {
    let run: String
    let command: String
    let key: String
    let value: Any

    init?(run: String, here: ChannelInfo) {
        if let media = here.media_watch, media["id"]?.text == run {
            command = "set_media_watch"
            key = "watch"
            value = media.plain
        } else if let activity = here.activity, activity["id"]?.text == run {
            command = "set_activity"
            key = "activity"
            value = activity.plain
        } else {
            return nil
        }
        self.run = run
    }
}

struct Playback: Equatable {
    static let tolerance = 1.0

    var playing = false
    var position = 0.0
    var at: Double?

    var held: Bool { !playing && (at ?? 0) < 0 }

    func target(now: Double) -> Double {
        guard playing, let at, at > 0 else { return position }
        return position + max(0, now - at) / 1000
    }

    static func needsSeek(from current: Double, to target: Double) -> Bool {
        abs(current - target) > tolerance
    }

    init(playing: Bool = false, position: Double = 0, at: Double? = nil) {
        self.playing = playing
        self.position = position
        self.at = at
    }

    init?(wire: Json?) {
        guard let wire, let position = wire["position"]?.number, position.isFinite, position >= 0 else { return nil }
        playing = wire["playing"]?.flag ?? false
        self.position = position
        at = wire["at"]?.number.flatMap { $0 == 0 ? nil : $0 }
    }
}

struct SharedClock: Equatable {
    static let mostOffMs = 10 * 60 * 1000.0
    static let refresh = Duration.seconds(30)

    private(set) var offsetMs = 0.0

    func now(localMs: Double) -> Double {
        localMs + offsetMs
    }

    mutating func heard(_ answer: Json?) {
        if let offset = answer?["offset"]?.number, offset.isFinite, abs(offset) <= SharedClock.mostOffMs {
            offsetMs = offset
        } else {
            offsetMs = 0
        }
    }
}

struct QueuedWatch: Equatable, Identifiable {
    static let most = 50
    static let titleMost = 120
    static var standIn: [String: Any] { ["link": ["url": ""]] }

    let slot: Int
    let source: WatchSource
    let title: String
    let by: String
    private let rawSource: Json?
    private let rawMedia: Json?

    var id: Int { slot }

    func label(listen: Bool) -> String { title.isEmpty ? source.title(listen: listen) : WatchSource.tidy(title) }

    var sourceWire: Any { rawSource?.plain ?? QueuedWatch.standIn }

    var wire: [String: Any] {
        var item: [String: Any] = ["slot": slot, "source": rawMedia == nil ? (rawSource?.plain ?? QueuedWatch.standIn) : QueuedWatch.standIn, "title": title, "by": by]
        if let rawMedia { item["media"] = rawMedia.plain }
        return item
    }

    static func plain(_ title: String) -> String {
        let clean = String(title.unicodeScalars.map { CharacterSet.controlCharacters.contains($0) ? " " : Character($0) })
        return String(clean.trimmingCharacters(in: .whitespaces).prefix(titleMost))
    }

    init?(wire: Json) {
        guard let slot = wire["slot"]?.number, slot >= 0, let by = wire["by"]?.text, !by.isEmpty else { return nil }
        self.init(slot: Int(slot), by: by, asked: wire)
    }

    init?(slot: Int, by: String, asked: Json) {
        guard let source = WatchSource(wire: asked["source"], media: asked["media"]) else { return nil }
        self.slot = slot
        self.source = source
        self.title = QueuedWatch.plain(asked["title"]?.text ?? "")
        self.by = by
        rawSource = asked["source"]
        rawMedia = asked["media"]
    }
}

struct WatchRoom: Equatable {
    enum Heard: Equatable {
        case ignored
        case people
        case rejoined
        case playback
        case missedJoin
        case lineup
        case asked(Json)
    }

    enum Kept: Equatable {
        case nothing
        case lineup
        case advance
    }

    let run: WatchRun
    var participants: [String]
    var playback = Playback()
    var queue: [QueuedWatch] = []
    var playingBy: String?
    private var nextSlot = 1
    private var seqs: [String: Double] = [:]

    init(run: WatchRun) {
        self.run = run
        participants = [run.starter]
    }

    func handed(to next: WatchRun) -> WatchRoom {
        var room = WatchRoom(run: next)
        room.participants = [next.starter] + participants.filter { $0 != next.starter && $0 != run.starter }
        room.playback = playback
        room.queue = queue
        room.playingBy = playingBy
        room.nextSlot = nextSlot
        room.seqs = seqs
        return room
    }

    func watches(_ user: String?) -> Bool {
        user.map(participants.contains) ?? false
    }

    func maySkip(_ user: String?) -> Bool {
        guard let user, !queue.isEmpty else { return false }
        return user == run.starter || user == playingBy
    }

    func continues(into next: WatchRun) -> Bool {
        next.listen == run.listen && next.starter == run.starter && queue.first?.source == next.source
    }

    func carried(into next: WatchRun) -> WatchRoom {
        var room = WatchRoom(run: next)
        room.participants = [next.starter] + participants.filter { $0 != next.starter }
        room.queue = Array(queue.dropFirst())
        room.playingBy = queue.first?.by
        room.nextSlot = nextSlot
        return room
    }

    var lineupWire: [String: Any] {
        ["lineup": ["items": queue.prefix(QueuedWatch.most).map(\.wire)]]
    }

    func syncWire(now: Double) -> [String: Any] {
        ["sync": [
            "participants": participants.filter { $0 != run.starter },
            "players": [String](),
            "board": [Int](repeating: 0, count: 9),
            "playing": playback.playing,
            "position": playback.position,
            "at": Int64(playback.at ?? now),
        ] as [String: Any]]
    }

    mutating func keep(_ change: Json, by: String) -> Kept {
        if let add = change["add"] {
            guard participants.contains(by), queue.count < QueuedWatch.most, let item = QueuedWatch(slot: nextSlot, by: by, asked: add) else { return .nothing }
            if case .plex(_, _, let title) = item.source, run.listen || title.isEmpty { return .nothing }
            if case .file = item.source { return .nothing }
            nextSlot += 1
            queue.append(item)
            return .lineup
        }
        if let slot = change["remove"]?["slot"]?.number {
            guard let at = queue.firstIndex(where: { Double($0.slot) == slot }), by == queue[at].by || by == run.starter else { return .nothing }
            queue.remove(at: at)
            return .lineup
        }
        if let skip = change["skip"] {
            guard skip["run"]?.text == run.id, by == run.starter || by == playingBy, !queue.isEmpty else { return .nothing }
            return .advance
        }
        if let done = change["finished"] {
            guard done["run"]?.text == run.id, participants.contains(by), !queue.isEmpty else { return .nothing }
            return .advance
        }
        return .nothing
    }

    private mutating func stale(_ by: String, _ seq: Double?) -> Bool {
        guard let seq else { return false }
        if let last = seqs[by], seq <= last { return true }
        seqs[by] = seq
        return false
    }

    mutating func hear(_ input: Json, by: String, seq: Double?) -> Heard {
        if stale(by, seq) { return .ignored }
        if let change = input["queue"] {
            guard let lineup = change["lineup"] else { return .asked(change) }
            guard by == run.starter else { return .ignored }
            queue = lineup["items"]?.items.compactMap(QueuedWatch.init(wire:)) ?? []
            nextSlot = max(nextSlot, (queue.map(\.slot).max() ?? 0) + 1)
            return .lineup
        }
        if input.text == "join" {
            if participants.contains(by) { return .rejoined }
            participants.append(by)
            return .people
        }
        if input.text == "leave" {
            guard by != run.starter, participants.contains(by) else { return .ignored }
            participants.removeAll { $0 == by }
            return .people
        }
        if let wire = input["playback"] {
            guard let heard = Playback(wire: wire) else { return .ignored }
            let missed = !participants.contains(by)
            if missed { participants.append(by) }
            playback = heard
            return missed ? .missedJoin : .playback
        }
        if let wire = input["sync"] {
            guard by == run.starter else { return .ignored }
            let others = wire["participants"]?.items.compactMap(\.text).filter { $0 != run.starter } ?? []
            participants = [run.starter] + others
            playback = Playback(wire: wire) ?? Playback()
            return .playback
        }
        return .ignored
    }
}
