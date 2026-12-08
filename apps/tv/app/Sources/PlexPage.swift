import SwiftUI

struct PlexPageView: View {
    @ObservedObject var library: PlexLibrary
    let shelf: PlexLibrary.Shelf
    let canStart: Bool
    let canQueue: Bool
    let pick: (PlexItem) -> Void
    let start: (PlexItem, Double) -> Void
    let startAll: ([PlexItem]) -> Void
    let queue: (PlexItem) -> Void
    let queueAll: ([PlexItem]) -> Void
    let refused: (String) -> Void
    @State private var more = false

    private var item: PlexItem {
        if case .page(let item) = shelf.kind { return shelf.details ?? item }
        return shelf.details ?? PlexItem.stub(key: "", title: "", kind: "movie", art: nil)
    }

    private var next: PlexItem? {
        guard item.isShow else { return nil }
        if let next = item.nextUp { return next }
        return shelf.episodes.first(where: { $0.leftMs != nil }) ?? shelf.episodes.first(where: { !$0.watched })
    }

    private var seen: Bool {
        if item.watched { return true }
        if let episodes = item.episodes, episodes > 0 { return (item.watched_episodes ?? 0) >= episodes }
        return false
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                hero
                if let problem = shelf.problem, shelf.details == nil || item.isGroup {
                    Text(problem).font(PlexLook.body(28)).foregroundStyle(PlexLook.text).padding(.top, 40)
                }
                shelves
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 96)
            .padding(.bottom, 80)
        }
        .background(alignment: .top) { backdrop }
        .background(PlexLook.ground.ignoresSafeArea())
        .scrollClipDisabled()
        .ignoresSafeArea()
        .panelClicks(more)
        .confirmationDialog(item.name, isPresented: $more, titleVisibility: .visible) {
            if !item.isGroup {
                Button(seen ? "Mark unwatched" : "Mark watched") { mark(!seen) }
            }
            if item.isShow, canQueue, !shelf.episodes.isEmpty {
                Button("Add this season to Up next") { queueAll(shelf.episodes) }
            }
            if item.isGroup, canStart {
                Button("Shuffle together") { startAll(shelf.items.shuffled()) }
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    private var bannerURL: URL? {
        if let banner = item.banner { return URL(string: banner) }
        if item.isGroup, let first = shelf.items.first { return (first.banner ?? first.art).flatMap(URL.init(string:)) }
        return item.art.flatMap(URL.init(string:))
    }

    private var backdrop: some View {
        PlexPicture(url: bannerURL, movie: !item.isShow, plain: true)
            .blur(radius: item.banner == nil ? 30 : 0)
            .frame(maxWidth: .infinity)
            .frame(height: 1080)
            .clipped()
            .overlay {
                LinearGradient(stops: [.init(color: PlexLook.ground.opacity(0.97), location: 0), .init(color: PlexLook.ground.opacity(0.85), location: 0.38), .init(color: PlexLook.ground.opacity(0.05), location: 0.75)], startPoint: .leading, endPoint: .trailing)
            }
            .overlay {
                LinearGradient(stops: [.init(color: PlexLook.ground.opacity(0), location: 0.55), .init(color: PlexLook.ground, location: 1)], startPoint: .top, endPoint: .bottom)
            }
            .ignoresSafeArea()
    }

    private var hero: some View {
        VStack(alignment: .leading, spacing: 18) {
            Text(item.name).font(PlexLook.display(84)).foregroundStyle(PlexLook.text).lineLimit(2).minimumScaleFactor(0.6)
            facts
            if shelf.busy, shelf.details == nil { ProgressView().padding(.vertical, 20) }
            standing
            if let summary = item.summary, !summary.isEmpty {
                Text(summary).font(PlexLook.body(24)).foregroundStyle(PlexLook.muted).lineSpacing(6).lineLimit(4)
            }
            keys.padding(.top, 12).focusSection()
            credits
        }
        .padding(.top, 120)
        .frame(maxWidth: 900, alignment: .leading)
        .frame(minHeight: 760, alignment: .top)
    }

    private var facts: some View {
        var parts: [Text] = []
        if let year = item.year { parts.append(Text(String(year))) }
        if item.isShow {
            if let seasons = item.seasons { parts.append(Text(seasons == 1 ? "1 season" : "\(seasons) seasons")) }
        } else if item.isGroup {
            parts.append(Text(item.kind == "playlist" ? "Playlist" : "Collection"))
            if let count = item.count { parts.append(Text(count == 1 ? "1 title" : "\(count) titles")) }
        } else if let length = PlexItem.runtime(item.duration_ms) {
            parts.append(Text(length))
        }
        if let rated = item.content_rating, !rated.isEmpty { parts.append(badge(rated)) }
        if let rating = item.rating, rating > 0 { parts.append(Text(String(format: "\u{2605} %.1f", rating))) }
        if let resolution = item.resolution, !resolution.isEmpty { parts.append(badge(resolution.allSatisfy(\.isNumber) ? "\(resolution)p" : resolution.uppercased())) }
        if let genres = item.genres, !genres.isEmpty { parts.append(Text(genres.prefix(2).joined(separator: ", "))) }
        let line = parts.enumerated().reduce(Text("")) { sum, part in part.offset == 0 ? part.element : sum + Text("  ·  ").foregroundColor(PlexLook.muted.opacity(0.5)) + part.element }
        return line.font(PlexLook.body(24)).foregroundColor(PlexLook.muted)
    }

    private func badge(_ words: String) -> Text {
        Text(" \(words) ").font(PlexLook.body(20, .bold)).foregroundColor(PlexLook.text)
    }

    @ViewBuilder private var standing: some View {
        if item.isShow || item.isGroup {
            if let episodes = item.episodes, episodes > 0, item.kind != "collection" {
                let watched = min(item.watched_episodes ?? 0, episodes)
                if watched >= episodes {
                    done("\(watched) of \(episodes) watched")
                } else {
                    ring(Double(watched) / Double(episodes), "\(watched) of \(episodes) watched")
                }
            }
        } else if let left = item.leftMs, let duration = item.duration_ms, duration > 0 {
            ring(Double(duration - left) / Double(duration), "\(PlexItem.runtime(left) ?? "1 min") left · ends \(PlexLook.ends(after: left))")
        } else if item.watched {
            done("Watched")
        } else if shelf.details != nil {
            ring(0, "Not watched yet")
        }
    }

    private func done(_ words: String) -> some View {
        HStack(spacing: 12) {
            PlexWatchedBadge(size: 30)
            Text(words).font(PlexLook.body(24, .semibold)).foregroundStyle(PlexLook.text)
        }
    }

    private func ring(_ share: Double, _ words: String) -> some View {
        HStack(spacing: 12) {
            ZStack {
                Circle().stroke(Color.white.opacity(0.25), lineWidth: 4)
                Circle().trim(from: 0, to: max(0, min(1, share))).stroke(PlexLook.lit, style: StrokeStyle(lineWidth: 4, lineCap: .round)).rotationEffect(.degrees(-90))
            }
            .frame(width: 26, height: 26)
            Text(words).font(PlexLook.body(24, .semibold)).foregroundStyle(PlexLook.text)
        }
    }

    @ViewBuilder private var keys: some View {
        HStack(spacing: 18) {
            if item.isGroup {
                if canStart, !shelf.items.isEmpty {
                    PlexKey(words: "Play all together", icon: "play.fill", primary: true) { startAll(shelf.items) }
                    PlexKey(words: "Shuffle", icon: "shuffle") { startAll(shelf.items.shuffled()) }
                }
                if canQueue, !shelf.items.isEmpty {
                    PlexKey(words: "Add to Up next", icon: "plus", primary: !canStart) { queueAll(shelf.items) }
                }
            } else if item.isShow {
                if let next {
                    if canStart {
                        PlexKey(words: showWords(next), icon: "play.fill", primary: true) { start(next, next.resumeAt ?? 0) }
                    }
                    if canQueue {
                        PlexKey(words: "Add to Up next", icon: "plus", primary: !canStart) { queue(next) }
                    }
                }
                PlexKey(words: "More", icon: "ellipsis", iconOnly: true) { more = true }
            } else if shelf.details != nil {
                if canStart {
                    if let resume = item.resumeAt {
                        PlexKey(words: "Resume together", icon: "play.fill", primary: true) { start(item, resume) }
                        PlexKey(words: "Start over", icon: "arrow.counterclockwise") { start(item, 0) }
                    } else {
                        PlexKey(words: "Watch together", icon: "play.fill", primary: true) { start(item, 0) }
                    }
                }
                if canQueue {
                    PlexKey(words: "Add to Up next", icon: "plus", primary: !canStart) { queue(item) }
                }
                PlexKey(words: "More", icon: "ellipsis", iconOnly: true) { more = true }
            }
        }
    }

    private func showWords(_ episode: PlexItem) -> String {
        let place = episode.season.flatMap { season in episode.index.map { "S\(season) E\($0)" } }
        let verb = episode.resumeAt == nil ? "Watch" : "Resume"
        return place.map { "\(verb) \($0) together" } ?? "\(verb) together"
    }

    private func mark(_ watched: Bool) {
        let target = item
        Task {
            if let refusal = await library.mark(target, watched: watched) { refused(refusal) }
        }
    }

    @ViewBuilder private var credits: some View {
        let names = (item.cast ?? []).prefix(3).map(\.name)
        let directors = item.directors ?? []
        let parts = [names.isEmpty ? nil : names.joined(separator: ", "), directors.isEmpty ? nil : "Directed by \(directors.prefix(2).joined(separator: ", "))"].compactMap { $0 }
        if !parts.isEmpty {
            Text(parts.joined(separator: " · ")).font(PlexLook.body(20)).foregroundStyle(PlexLook.muted).lineLimit(1)
        }
    }

    @ViewBuilder private var shelves: some View {
        if item.isShow {
            seasons
        } else if item.isGroup {
            if item.kind == "playlist" {
                LazyVStack(alignment: .leading, spacing: 12) {
                    ForEach(Array(shelf.items.enumerated()), id: \.element.id) { place, entry in
                        Button {
                            pick(entry)
                        } label: {
                            HStack(spacing: 20) {
                                Text("\(place + 1)").font(PlexLook.body(24)).foregroundStyle(PlexLook.muted).frame(width: 44, alignment: .trailing)
                                PlexEpisodeRow(item: entry, numbered: false)
                            }
                        }
                        .buttonStyle(RowStyle())
                    }
                }
                .focusSection()
                .padding(.top, 20)
            } else if !shelf.items.isEmpty {
                PlexShelfRow(title: "In this collection") {
                    ForEach(shelf.items) { entry in
                        Button { pick(entry) } label: { PlexCard(library: library, item: entry) }
                            .buttonStyle(PlexCardStyle())
                    }
                }
            }
        } else if !shelf.items.isEmpty {
            PlexShelfRow(title: "More like this") {
                ForEach(shelf.items) { entry in
                    Button { pick(entry) } label: { PlexCard(library: library, item: entry) }
                        .buttonStyle(PlexCardStyle())
                }
            }
        }
        if let cast = item.cast, !cast.isEmpty {
            people(cast)
        }
    }

    @ViewBuilder private var seasons: some View {
        if shelf.items.count > 1 {
            ScrollView(.horizontal) {
                HStack(spacing: 18) {
                    ForEach(shelf.items) { season in
                        Button(season.name) { library.pick(season: season.key) }
                            .buttonStyle(PlexChipStyle(on: season.key == shelf.season))
                    }
                }
                .padding(.vertical, 20)
            }
            .scrollClipDisabled()
            .focusSection()
        }
        if shelf.episodesBusy, shelf.episodes.isEmpty {
            ProgressView().frame(maxWidth: .infinity).padding(.vertical, 60)
        }
        LazyVStack(alignment: .leading, spacing: 12) {
            ForEach(shelf.episodes) { episode in
                Button {
                    pick(episode)
                } label: {
                    PlexEpisodeRow(item: episode, next: episode.key == next?.key)
                }
                .buttonStyle(RowStyle())
            }
        }
        .focusSection()
        .padding(.top, 12)
    }

    private func people(_ cast: [PlexPerson]) -> some View {
        PlexShelfRow(title: "Cast") {
            ForEach(cast.prefix(16)) { person in
                VStack(spacing: 10) {
                    AsyncImage(url: person.photo.flatMap(URL.init(string:)), transaction: Transaction(animation: nil)) { phase in
                        if let image = phase.image {
                            image.resizable().scaledToFill()
                        } else {
                            ZStack {
                                PlexLook.surface
                                Image(systemName: "person.fill").font(.system(size: 48)).foregroundStyle(PlexLook.muted)
                            }
                        }
                    }
                    .frame(width: 140, height: 140)
                    .clipShape(Circle())
                    Text(person.name).font(PlexLook.body(22, .semibold)).foregroundStyle(PlexLook.text).lineLimit(1)
                    if let role = person.role {
                        Text(role).font(PlexLook.body(20)).foregroundStyle(PlexLook.muted).lineLimit(1)
                    }
                }
                .frame(width: 180)
                .focusable()
            }
        }
        .padding(.top, 24)
    }
}

struct PlexFilterSheet: View {
    @ObservedObject var library: PlexLibrary
    let section: PlexSection
    @State var filters: PlexFilters
    let done: (PlexFilters) -> Void
    @State private var decades: [PlexChoice] = []
    @State private var ratings: [PlexChoice] = []
    @State private var resolutions: [PlexChoice] = []

    private static let statuses: [(String, String)] = [("all", "All"), ("unwatched", "Unwatched"), ("in_progress", "In progress"), ("watched", "Watched")]

    var body: some View {
        ZStack {
            HomeSky().ignoresSafeArea()
            ScrollView {
                VStack(alignment: .leading, spacing: 40) {
                    Text("Filter \(section.title)").font(PlexLook.display(56)).foregroundStyle(PlexLook.text)
                    group("Watch status") {
                        ForEach(PlexFilterSheet.statuses, id: \.0) { status in
                            pill(status.1, on: filters.status == status.0) { filters.status = status.0 }
                        }
                    }
                    choices("Decade", decades, \.decade)
                    choices("Rating", ratings, \.contentRating)
                    choices("Quality", resolutions, \.resolution)
                    HStack(spacing: 24) {
                        Button {
                            done(filters)
                        } label: {
                            Label("Show titles", systemImage: "checkmark").padding(.horizontal, 34)
                        }
                        .buttonStyle(PlexKeyStyle(primary: true))
                        Button {
                            let sort = filters.sort
                            filters = PlexFilters()
                            filters.sort = sort
                        } label: {
                            Label("Clear filters", systemImage: "xmark").padding(.horizontal, 34)
                        }
                        .buttonStyle(PlexKeyStyle())
                    }
                    .focusSection()
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(80)
            }
        }
        .task {
            async let decade = library.choices(in: section, field: "decade")
            async let rating = library.choices(in: section, field: "content_rating")
            async let resolution = library.choices(in: section, field: "resolution")
            (decades, ratings, resolutions) = await (decade, rating, resolution)
        }
    }

    @ViewBuilder private func choices(_ title: String, _ list: [PlexChoice], _ path: WritableKeyPath<PlexFilters, PlexChoice?>) -> some View {
        if !list.isEmpty {
            group(title) {
                pill("Any", on: filters[keyPath: path] == nil) { filters[keyPath: path] = nil }
                ForEach(list) { choice in
                    pill(choice.title, on: filters[keyPath: path]?.value == choice.value) { filters[keyPath: path] = choice }
                }
            }
        }
    }

    private func group<Content: View>(_ title: String, @ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title).font(PlexLook.body(28, .semibold)).foregroundStyle(PlexLook.muted)
            ScrollView(.horizontal) {
                HStack(spacing: 20, content: content).padding(.vertical, 20)
            }
            .scrollClipDisabled()
        }
        .focusSection()
    }

    private func pill(_ words: String, on: Bool, _ act: @escaping () -> Void) -> some View {
        Button(action: act) {
            HStack(spacing: 10) {
                if on { Image(systemName: "checkmark") }
                Text(words)
            }
        }
        .buttonStyle(PlexChipStyle(on: on))
    }
}
