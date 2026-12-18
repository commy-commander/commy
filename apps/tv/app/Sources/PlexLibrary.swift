import Foundation
import os

struct PlexServer: Decodable, Sendable, Identifiable, Hashable {
    let id: String
    let name: String
    let owned: Bool
}

struct PlexSection: Decodable, Sendable, Identifiable, Hashable {
    let key: String
    let title: String
    let kind: String

    var id: String { key }
    var holdsShows: Bool { kind == "show" }
    var holdsVideo: Bool { kind == "movie" || kind == "show" }
}

struct PlexItem: Decodable, Sendable, Identifiable, Hashable {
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
    let banner: String?
    let rating: Double?
    let content_rating: String?
    let resolution: String?
    let studio: String?
    let aired: String?
    let genres: [String]?
    let directors: [String]?
    let cast: [PlexPerson]?
    let audio_languages: [String]?
    let subtitle_languages: [String]?
    let watched_episodes: UInt32?
    let seasons: UInt32?
    let children: UInt32?
    let next: PlexNext?

    var id: String { key }
    var isMovie: Bool { kind == "movie" }
    var isShow: Bool { kind == "show" }
    var isGroup: Bool { kind == "playlist" || kind == "collection" }
    var hasPage: Bool { kind == "movie" || kind == "show" || isGroup || (kind == "season" && show_key != nil) }
    var count: UInt32? { isGroup ? (children ?? episodes) : nil }
    var nextUp: PlexItem? { next?.item }

    var leftMs: UInt64? {
        guard !watched, let offset_ms, let duration_ms, offset_ms > 0, offset_ms < duration_ms else { return nil }
        return duration_ms - offset_ms
    }

    var watchedShare: String? {
        guard let episodes, episodes > 0 else { return nil }
        return "\(min(watched_episodes ?? 0, episodes)) of \(episodes) watched"
    }

    static func stub(key: String, title: String, kind: String, art: String?) -> PlexItem {
        PlexItem(key: key, title: title, name: title, kind: kind, playable: false, art: art, still: nil, duration_ms: nil, offset_ms: nil, index: nil, season: nil, year: nil, summary: nil, episodes: nil, show_key: nil, show_title: nil, watched: false, banner: nil, rating: nil, content_rating: nil, resolution: nil, studio: nil, aired: nil, genres: nil, directors: nil, cast: nil, audio_languages: nil, subtitle_languages: nil, watched_episodes: nil, seasons: nil, children: nil, next: nil)
    }

    static func runtime(_ ms: UInt64?) -> String? {
        guard let ms, ms >= 60_000 else { return nil }
        let minutes = Int(ms / 60_000)
        return minutes >= 60 ? "\(minutes / 60) h \(minutes % 60) min" : "\(minutes) min"
    }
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
        case "collection", "playlist":
            let count = children ?? episodes
            return count.map { $0 == 1 ? "1 title" : "\($0) titles" } ?? ""
        default:
            return [year.map(String.init), PlexItem.runtime(duration_ms)].compactMap { $0 }.joined(separator: " · ")
        }
    }
}

struct PlexPerson: Decodable, Sendable, Hashable, Identifiable {
    let name: String
    let role: String?
    let photo: String?

    var id: String { "\(name) \(role ?? "")" }
}

indirect enum PlexNext: Decodable, Hashable, Sendable {
    case one(PlexItem)

    init(from decoder: Decoder) throws {
        self = .one(try PlexItem(from: decoder))
    }

    var item: PlexItem {
        switch self {
        case .one(let item): return item
        }
    }
}

struct PlexChoice: Decodable, Sendable, Hashable, Identifiable {
    let value: String
    let title: String
    let count: UInt32?

    var id: String { value }
}

struct PlexFilters: Equatable {
    var genre: PlexChoice?
    var decade: PlexChoice?
    var contentRating: PlexChoice?
    var resolution: PlexChoice?
    var status = "all"
    var sort = "title"

    var wire: [String: Any] {
        var out: [String: Any] = ["status": status]
        if let genre { out["genre"] = genre.value }
        if let decade { out["decade"] = decade.value }
        if let contentRating { out["content_rating"] = contentRating.value }
        if let resolution { out["resolution"] = resolution.value }
        return out
    }

    var words: [String] {
        var out = [genre, decade, contentRating, resolution].compactMap { $0?.title }
        switch status {
        case "unwatched": out.append("Unwatched")
        case "in_progress": out.append("In progress")
        case "watched": out.append("Watched")
        default: break
        }
        return out
    }
}

struct PlexBrowse: Decodable, Sendable {
    let sections: [PlexSection]
    let items: [PlexItem]
    let more: Bool
    let total: UInt32?
    let choices: [PlexChoice]?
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
        let code: String?
        let expires_in: UInt64?

        var life: Double {
            expires_in.map { max(PlexLibrary.shortestLife, Double($0) - PlexLibrary.lifeMargin) } ?? PlexLibrary.fallbackLife
        }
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
            case library(PlexSection, PlexFilters)
            case collections(PlexSection)
            case playlists
            case inside(PlexItem)
            case search(String)
            case page(PlexItem)
        }

        let id = UUID()
        var kind: Kind
        var items: [PlexItem] = []
        var more = false
        var busy = true
        var problem: String?
        var total: UInt32?
        var details: PlexItem?
        var episodes: [PlexItem] = []
        var season: String?
        var episodesBusy = false

        var title: String {
            switch kind {
            case .library(let section, _): return section.title
            case .collections(let section): return "Collections in \(section.title)"
            case .playlists: return "Playlists"
            case .inside(let item): return item.kind == "season" ? "\(item.show_title ?? "") · \(item.name)" : item.name
            case .search(let text): return "Results for \u{201C}\(text)\u{201D}"
            case .page(let item): return details?.name ?? item.name
            }
        }

        var lists: Bool {
            switch kind {
            case .inside(let item): return item.kind == "season"
            default: return false
            }
        }

        var isPage: Bool {
            if case .page = kind { return true }
            return false
        }

        var section: PlexSection? {
            switch kind {
            case .library(let section, _), .collections(let section): return section
            default: return nil
            }
        }

        var filters: PlexFilters? {
            if case .library(_, let filters) = kind { return filters }
            return nil
        }
    }

    static let chosenServerKey = "plex.server"
    static let checkEvery = 2.0
    nonisolated static let shortestLife = 60.0
    nonisolated static let lifeMargin = 30.0
    nonisolated static let fallbackLife = 840.0
    static let renewals = 4

    @Published private(set) var link: Link = .checking
    @Published private(set) var code: Code?
    @Published private(set) var shortCode: Code?
    @Published private(set) var codeProblem: String?
    @Published private(set) var servers: [PlexServer] = []
    @Published private(set) var server: PlexServer?
    @Published private(set) var rows: [Row] = []
    @Published private(set) var problem: String?
    @Published private(set) var shelves: [Shelf] = []
    @Published private(set) var sections: [PlexSection] = []
    @Published private(set) var playlists: [PlexItem] = []
    @Published private(set) var categories: [PlexChoice] = []
    @Published private(set) var categorySection: PlexSection?
    @Published private(set) var mosaics: [String: [URL]] = [:]

    weak var model: TvModel?
    private let log = Logger(subsystem: "chat.commy.tv", category: "plex")
    private var waiting: Task<Void, Never>?
    private var turn = 0
    private var arts: [String: URL] = [:]
    private var choiceCache: [String: [PlexChoice]] = [:]

    func picture(of source: WatchSource) async -> URL? {
        switch source {
        case .youtube(let video):
            guard !video.isEmpty, video.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }) else { return nil }
            return URL(string: "https://i.ytimg.com/vi/\(video)/hqdefault.jpg")
        case .plex(let library, let item, _):
            let key = "\(library)/\(item)"
            if let known = arts[key] { return known }
            guard let model, await reachesPlex(),
                  let found: PlexBrowse = try? await model.fetch("plex_browse", ["server": library, "place": ["at": "item", "key": item]]),
                  let first = found.items.first,
                  let url = (first.still ?? first.art).flatMap(URL.init(string:)) else { return nil }
            arts[key] = url
            return url
        default:
            return nil
        }
    }

    private func reachesPlex() async -> Bool {
        if link != .checking { return link == .linked }
        guard let model else { return false }
        return (try? await model.send("plex_status", [:])) == "true"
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

    func forget() {
        close()
        turn += 1
        link = .checking
        code = nil
        shortCode = nil
        codeProblem = nil
        servers = []
        server = nil
        rows = []
        problem = nil
        shelves = []
        sections = []
        playlists = []
        categories = []
        categorySection = nil
        mosaics = [:]
        arts = [:]
        choiceCache = [:]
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
        shortCode = nil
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
                for _ in 0...PlexLibrary.renewals {
                    let fresh: Code = try await model.fetch("plex_sign_in", [:])
                    let short: Code? = try? await model.fetch("plex_link_code", [:])
                    guard !Task.isCancelled else { return }
                    code = fresh
                    shortCode = short
                    if try await claimed(of: [fresh, short].compactMap { $0 }, model: model) {
                        log.info("the code was used")
                        await becomeLinked()
                        return
                    }
                    log.info("the codes ran out, asking for new ones")
                }
                code = nil
                shortCode = nil
                codeProblem = "Those codes ran out."
            } catch is CancellationError {
                return
            } catch {
                log.error("no code: \(String(describing: error), privacy: .public)")
                if !Task.isCancelled { codeProblem = "Plex could not be reached. Check that this Apple TV is online." }
            }
        }
    }

    private func claimed(of codes: [Code], model: TvModel) async throws -> Bool {
        let until = Date().addingTimeInterval(codes.map(\.life).min() ?? PlexLibrary.fallbackLife)
        while Date() < until {
            try await Task.sleep(for: .seconds(PlexLibrary.checkEvery))
            for code in codes {
                if (try? await model.send("plex_sign_in_check", ["pin": code.pin])) == "true" { return true }
            }
        }
        return false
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
        sections = []
        playlists = []
        categories = []
        categorySection = nil
        mosaics = [:]
        problem = nil
        turn += 1
        let mine = turn
        do {
            let found: PlexBrowse = try await model.fetch("plex_browse", ["server": pick.id, "place": ["at": "libraries"]])
            guard mine == turn else { return }
            let sections = found.sections.filter(\.holdsVideo)
            self.sections = sections
            Task { await fillGroups(sections, server: pick.id, turn: mine) }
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

    private func fillGroups(_ sections: [PlexSection], server: String, turn mine: Int) async {
        let lists = await browse(server, ["at": "playlists"])?.items ?? []
        guard mine == turn else { return }
        playlists = lists
        guard let first = sections.first(where: { !$0.holdsShows }) ?? sections.first else { return }
        let genres = await choices(in: first, field: "genre")
        guard mine == turn else { return }
        categorySection = first
        categories = genres.sorted { ($0.count ?? 0) > ($1.count ?? 0) }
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

    func open(library section: PlexSection, filters: PlexFilters = PlexFilters()) {
        push(Shelf(kind: .library(section, filters)))
    }

    func open(collectionsIn section: PlexSection) {
        push(Shelf(kind: .collections(section)))
    }

    func openPlaylists() {
        push(Shelf(kind: .playlists))
    }

    func goHome() {
        shelves = []
    }

    func show(section: PlexSection) {
        shelves = []
        open(library: section)
    }

    func showPlaylists() {
        shelves = []
        openPlaylists()
    }

    func keep(mosaic pictures: [URL], for key: String) {
        mosaics[key] = pictures
    }

    func mosaic(of item: PlexItem) async -> [URL] {
        guard let server else { return [] }
        let place: [String: Any] = item.kind == "playlist" ? ["at": "playlist_items", "key": item.key] : ["at": "children", "key": item.key]
        return posters(await browse(server.id, place)?.items ?? [])
    }

    func mosaic(genre: PlexChoice, in section: PlexSection) async -> [URL] {
        guard let server else { return [] }
        let place: [String: Any] = ["at": "library", "key": section.key, "start": 0, "size": 4, "sort": "added", "unwatched": false, "shows": section.holdsShows, "filters": ["genre": genre.value, "status": "all"]]
        return posters(await browse(server.id, place)?.items ?? [])
    }

    private func posters(_ items: [PlexItem]) -> [URL] {
        Array(items.compactMap { ($0.art ?? $0.still).flatMap(URL.init(string:)) }.prefix(4))
    }

    func open(genre: PlexChoice, in section: PlexSection) {
        var filters = PlexFilters()
        filters.genre = genre
        shelves = []
        open(library: section, filters: filters)
    }

    func open(page item: PlexItem) {
        if item.kind == "season", let show = item.show_key {
            var shelf = Shelf(kind: .page(item))
            shelf.season = item.key
            shelf.kind = .page(PlexItem.stub(key: show, title: item.show_title ?? item.title, kind: "show", art: item.art))
            push(shelf)
        } else {
            push(Shelf(kind: .page(item)))
        }
    }

    func refilter(_ filters: PlexFilters) {
        guard let at = shelves.indices.last, case .library(let section, _) = shelves[at].kind else { return }
        let fresh = Shelf(kind: .library(section, filters))
        shelves[at] = fresh
        Task { await load(fresh.id, from: 0) }
    }

    func choices(in section: PlexSection, field: String) async -> [PlexChoice] {
        let key = "\(server?.id ?? "") \(section.key) \(field)"
        if let known = choiceCache[key] { return known }
        guard let model, let server else { return [] }
        do {
            let found: PlexBrowse = try await model.fetch("plex_browse", ["server": server.id, "place": ["at": "choices", "key": section.key, "field": field]])
            let picked = found.choices ?? []
            choiceCache[key] = picked
            return picked
        } catch {
            log.error("no choices: \(String(describing: error), privacy: .public)")
            return []
        }
    }

    func pick(season key: String) {
        guard let at = shelves.indices.last, shelves[at].isPage else { return }
        shelves[at].season = key
        let id = shelves[at].id
        Task { await loadEpisodes(id) }
    }

    func mark(_ item: PlexItem, watched: Bool) async -> String? {
        guard let model, let server else { return "Plex could not be reached." }
        do {
            _ = try await model.send("plex_mark", ["server": server.id, "item": item.key, "watched": watched])
        } catch {
            log.error("could not mark: \(String(describing: error), privacy: .public)")
            return words(error)
        }
        if let shelf = shelves.last, shelf.isPage { await loadPage(shelf.id) }
        return nil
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
        Task {
            if shelf.isPage {
                await loadPage(shelf.id)
            } else {
                await load(shelf.id, from: 0)
            }
        }
    }

    private func loadPage(_ id: UUID) async {
        guard let model, let server, let shelf = shelves.first(where: { $0.id == id }), case .page(let item) = shelf.kind else { return }
        if item.isGroup {
            let place: [String: Any] = item.kind == "playlist" ? ["at": "playlist_items", "key": item.key] : ["at": "children", "key": item.key]
            let found = await browse(server.id, place)
            guard let at = shelves.firstIndex(where: { $0.id == id }) else { return }
            shelves[at].busy = false
            shelves[at].details = item
            shelves[at].items = found?.items ?? []
            shelves[at].problem = found == nil ? "Plex could not be reached." : nil
            return
        }
        let result: Result<PlexBrowse, Error>
        do {
            result = .success(try await model.fetch("plex_browse", ["server": server.id, "place": ["at": "details", "key": item.key]]))
        } catch {
            result = .failure(error)
        }
        let found = await browse(server.id, ["at": item.isShow ? "children" : "similar", "key": item.key])?.items.filter { $0.key != item.key } ?? []
        guard let at = shelves.firstIndex(where: { $0.id == id }) else { return }
        shelves[at].busy = false
        switch result {
        case .success(let browse):
            shelves[at].details = browse.items.first
            shelves[at].problem = browse.items.isEmpty ? "Plex has nothing more on this title." : nil
        case .failure(let error):
            log.error("no details: \(String(describing: error), privacy: .public)")
            if shelves[at].details == nil { shelves[at].problem = words(error) }
        }
        if item.isShow {
            shelves[at].items = found
            let wanted = shelves[at].season
            let next = shelves[at].details?.nextUp
            let season = found.first(where: { $0.key == wanted }) ?? found.first(where: { next?.season != nil && $0.index == next?.season }) ?? found.first(where: { ($0.watched_episodes ?? 0) < ($0.episodes ?? 1) }) ?? found.first
            shelves[at].season = season?.key
            await loadEpisodes(id)
        } else {
            shelves[at].items = found
        }
    }

    private func browse(_ server: String, _ place: [String: Any]) async -> PlexBrowse? {
        guard let model else { return nil }
        return try? await model.fetch("plex_browse", ["server": server, "place": place])
    }

    private func loadEpisodes(_ id: UUID) async {
        guard let server, let at = shelves.firstIndex(where: { $0.id == id }), let season = shelves[at].season else { return }
        shelves[at].episodesBusy = true
        let found = await browse(server.id, ["at": "children", "key": season])
        guard let now = shelves.firstIndex(where: { $0.id == id }), shelves[now].season == season else { return }
        shelves[now].episodesBusy = false
        shelves[now].episodes = found?.items ?? []
    }

    func loadMore() {
        guard let shelf = shelves.last, shelf.more, !shelf.busy, let at = shelves.indices.last else { return }
        shelves[at].busy = true
        Task { await load(shelf.id, from: shelf.items.count) }
    }

    private func place(of shelf: Shelf, from start: Int) -> [String: Any] {
        switch shelf.kind {
        case .library(let section, let filters):
            return ["at": "library", "key": section.key, "start": start, "size": 60, "sort": filters.sort, "unwatched": false, "shows": section.holdsShows, "filters": filters.wire]
        case .collections(let section):
            return ["at": "collections", "key": section.key]
        case .playlists:
            return ["at": "playlists"]
        case .page(let item):
            return ["at": "details", "key": item.key]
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
            shelves[at].total = found.total ?? shelves[at].total
            shelves[at].problem = nil
        case .failure(let error):
            log.error("could not browse: \(String(describing: error), privacy: .public)")
            shelves[at].problem = words(error)
            shelves[at].more = false
        }
    }
}
