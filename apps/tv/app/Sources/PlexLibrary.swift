import Foundation
import os

struct PlexServer: Decodable, Identifiable, Hashable {
    let id: String
    let name: String
    let owned: Bool
}

struct PlexSection: Decodable, Identifiable, Hashable {
    let key: String
    let title: String
    let kind: String

    var id: String { key }
    var holdsShows: Bool { kind == "show" }
    var holdsVideo: Bool { kind == "movie" || kind == "show" }
}

struct PlexItem: Decodable, Identifiable, Hashable {
    let key: String
    let title: String
    let name: String
    let kind: String
    let playable: Bool
    let art: String?
    let still: String?
    let duration_ms: UInt64?
    let offset_ms: UInt64?
    let index: UInt32?
    let season: UInt32?
    let year: UInt32?
    let summary: String?
    let episodes: UInt32?
    let show_key: String?
    let show_title: String?
    let watched: Bool

    var id: String { key }
    var isEpisode: Bool { kind == "episode" }
    var resumeAt: Double? {
        guard let offset_ms, offset_ms > 60_000 else { return nil }
        if let duration_ms, offset_ms + 60_000 > duration_ms { return nil }
        return Double(offset_ms) / 1000
    }

    var progress: Double? {
        guard let offset_ms, let duration_ms, duration_ms > 0, offset_ms > 0 else { return nil }
        return min(1, Double(offset_ms) / Double(duration_ms))
    }

    var label: String {
        if isEpisode, let index { return "\(index). \(name)" }
        return name
    }

    var detail: String {
        switch kind {
        case "episode":
            if let show_title, let season, let index { return "\(show_title) · S\(season) E\(index)" }
            return show_title ?? ""
        case "show":
            return episodes.map { $0 == 1 ? "1 episode" : "\($0) episodes" } ?? ""
        case "season":
            return episodes.map { $0 == 1 ? "1 episode" : "\($0) episodes" } ?? ""
        default:
            return year.map(String.init) ?? ""
        }
    }
}

struct PlexBrowse: Decodable {
    let sections: [PlexSection]
    let items: [PlexItem]
    let more: Bool
}

@MainActor
final class PlexLibrary: ObservableObject {
    enum Link: Equatable {
        case checking
        case missing
        case linked
    }

    struct Code: Decodable, Equatable {
        let pin: UInt64
        let url: String
    }

    struct Row: Identifiable, Equatable {
        let id: String
        let title: String
        let section: PlexSection?
        var items: [PlexItem] = []
        var busy = true
        var problem: String?
    }

    struct Shelf: Identifiable, Equatable {
        enum Kind: Equatable {
            case library(PlexSection)
            case inside(PlexItem)
            case search(String)
        }

        let id = UUID()
        let kind: Kind
        var items: [PlexItem] = []
        var more = false
        var busy = true
        var problem: String?

        var title: String {
            switch kind {
            case .library(let section): return section.title
            case .inside(let item): return item.kind == "season" ? "\(item.show_title ?? "") · \(item.name)" : item.name
            case .search(let text): return "Results for \u{201C}\(text)\u{201D}"
            }
        }

        var lists: Bool {
            if case .inside(let item) = kind { return item.kind == "season" }
            return false
        }
    }

    static let chosenServerKey = "plex.server"
    static let codeChecks = 400

    @Published private(set) var link: Link = .checking
    @Published private(set) var code: Code?
    @Published private(set) var codeProblem: String?
    @Published private(set) var servers: [PlexServer] = []
    @Published private(set) var server: PlexServer?
    @Published private(set) var rows: [Row] = []
    @Published private(set) var problem: String?
    @Published private(set) var shelves: [Shelf] = []

    weak var model: TvModel?
    private let log = Logger(subsystem: "chat.commy.tv", category: "plex")
    private var waiting: Task<Void, Never>?
    private var turn = 0
    private var arts: [String: URL] = [:]

    func picture(of source: WatchSource) async -> URL? {
        switch source {
        case .youtube(let video):
            guard !video.isEmpty, video.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }) else { return nil }
            return URL(string: "https://i.ytimg.com/vi/\(video)/hqdefault.jpg")
        case .plex(let library, let item, _):
            let key = "\(library)/\(item)"
            if let known = arts[key] { return known }
            guard let model, link == .linked,
                  let found: PlexBrowse = try? await model.fetch("plex_browse", ["server": library, "place": ["at": "item", "key": item]]),
                  let first = found.items.first,
                  let url = (first.still ?? first.art).flatMap(URL.init(string:)) else { return nil }
            arts[key] = url
            return url
        default:
            return nil
        }
    }

    func open() async {
        guard let model else { return }
        let linked = (try? await model.send("plex_status", [:])) == "true"
        log.info("opened, linked \(linked)")
        if linked {
            await becomeLinked()
        } else {
            link = .missing
            servers = []
            server = nil
            rows = []
            shelves = []
            beginCode()
        }
    }

    func close() {
        waiting?.cancel()
        waiting = nil
    }

    func linkChanged(_ linked: Bool) {
        log.info("link changed, linked \(linked)")
        Task {
            if linked {
                if link != .linked { await becomeLinked() }
            } else if link == .linked {
                await open()
            }
        }
    }

    private func becomeLinked() async {
        waiting?.cancel()
        waiting = nil
        code = nil
        codeProblem = nil
        link = .linked
        model?.theater.plexLinked()
        if servers.isEmpty { await loadServers() }
    }

    private func beginCode() {
        guard let model else { return }
        waiting?.cancel()
        codeProblem = nil
        waiting = Task {
            do {
                let fresh: Code = try await model.fetch("plex_sign_in", [:])
                guard !Task.isCancelled else { return }
                code = fresh
                for _ in 0..<PlexLibrary.codeChecks {
                    try await Task.sleep(for: .seconds(2))
                    let claimed = (try? await model.send("plex_sign_in_check", ["pin": fresh.pin])) == "true"
                    if claimed {
                        log.info("the code was used")
                        await becomeLinked()
                        return
                    }
                }
                code = nil
                codeProblem = "That code ran out."
            } catch is CancellationError {
                return
            } catch {
                log.error("no code: \(String(describing: error), privacy: .public)")
                if !Task.isCancelled { codeProblem = "Plex could not be reached. Check that this Apple TV is online." }
            }
        }
    }

    func newCode() {
        beginCode()
    }

    private func words(_ error: Error) -> String {
        if let refused = error as? TvError, case .Refused(let message) = refused { return message }
        return "Plex could not be reached."
    }

    private func loadServers() async {
        guard let model else { return }
        problem = nil
        do {
            let found: [PlexServer] = try await model.fetch("plex_servers", [:])
            servers = found
            let chosen = UserDefaults.standard.string(forKey: PlexLibrary.chosenServerKey)
            guard let pick = found.first(where: { $0.id == chosen }) ?? found.first(where: \.owned) ?? found.first else {
                problem = "This Plex account has no servers shared with it."
                return
            }
            await choose(pick)
        } catch {
            log.error("no servers: \(String(describing: error), privacy: .public)")
            problem = words(error)
        }
    }

    func retry() {
        Task {
            if servers.isEmpty {
                await loadServers()
            } else if let server {
                await choose(server)
            }
        }
    }

    func choose(_ pick: PlexServer) async {
        guard let model else { return }
        UserDefaults.standard.set(pick.id, forKey: PlexLibrary.chosenServerKey)
        server = pick
        shelves = []
        rows = []
        problem = nil
        turn += 1
        let mine = turn
        do {
            let found: PlexBrowse = try await model.fetch("plex_browse", ["server": pick.id, "place": ["at": "libraries"]])
            guard mine == turn else { return }
            let sections = found.sections.filter(\.holdsVideo)
            rows = [Row(id: "continue", title: "Continue watching", section: nil)] + sections.map { Row(id: $0.key, title: "Recently added in \($0.title)", section: $0) }
            for row in rows {
                let place: [String: Any] = row.section.map { ["at": "library", "key": $0.key, "sort": "added", "unwatched": false, "shows": $0.holdsShows] } ?? ["at": "continue"]
                Task { await fill(row.id, place, server: pick.id, turn: mine) }
            }
        } catch {
            guard mine == turn else { return }
            log.error("no libraries: \(String(describing: error), privacy: .public)")
            problem = words(error)
        }
    }

    private func fill(_ id: String, _ place: [String: Any], server: String, turn mine: Int) async {
        guard let model else { return }
        let result: Result<PlexBrowse, Error>
        do {
            result = .success(try await model.fetch("plex_browse", ["server": server, "place": place]))
        } catch {
            result = .failure(error)
        }
        guard mine == turn, let at = rows.firstIndex(where: { $0.id == id }) else { return }
        rows[at].busy = false
        switch result {
        case .success(let found): rows[at].items = found.items
        case .failure(let error): rows[at].problem = words(error)
        }
    }

    func open(library section: PlexSection) {
        push(Shelf(kind: .library(section)))
    }

    func open(inside item: PlexItem) {
        push(Shelf(kind: .inside(item)))
    }

    func search(_ text: String) {
        let wanted = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !wanted.isEmpty else { return }
        if case .search = shelves.last?.kind { shelves.removeLast() }
        push(Shelf(kind: .search(wanted)))
    }

    func back() {
        if !shelves.isEmpty { shelves.removeLast() }
    }

    private func push(_ shelf: Shelf) {
        shelves.append(shelf)
        Task { await load(shelf.id, from: 0) }
    }

    func loadMore() {
        guard let shelf = shelves.last, shelf.more, !shelf.busy, let at = shelves.indices.last else { return }
        shelves[at].busy = true
        Task { await load(shelf.id, from: shelf.items.count) }
    }

    private func place(of shelf: Shelf, from start: Int) -> [String: Any] {
        switch shelf.kind {
        case .library(let section):
            return ["at": "library", "key": section.key, "start": start, "sort": "title", "unwatched": false, "shows": section.holdsShows]
        case .inside(let item):
            return ["at": "children", "key": item.key]
        case .search(let text):
            return ["at": "search", "text": text, "unwatched": false]
        }
    }

    private func load(_ id: UUID, from start: Int) async {
        guard let model, let server, let shelf = shelves.first(where: { $0.id == id }) else { return }
        let result: Result<PlexBrowse, Error>
        do {
            result = .success(try await model.fetch("plex_browse", ["server": server.id, "place": place(of: shelf, from: start)]))
        } catch {
            result = .failure(error)
        }
        guard let at = shelves.firstIndex(where: { $0.id == id }) else { return }
        shelves[at].busy = false
        switch result {
        case .success(let found):
            let known = Set(shelves[at].items.map(\.key))
            shelves[at].items += found.items.filter { !known.contains($0.key) }
            shelves[at].more = found.more
            shelves[at].problem = nil
        case .failure(let error):
            log.error("could not browse: \(String(describing: error), privacy: .public)")
            shelves[at].problem = words(error)
            shelves[at].more = false
        }
    }
}
