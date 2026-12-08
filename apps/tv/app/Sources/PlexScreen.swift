import CoreImage.CIFilterBuiltins
import SwiftUI

struct PlexScreen: View {
    @EnvironmentObject var model: TvModel
    @ObservedObject var library: PlexLibrary
    @ObservedObject var theater: Theater
    @Environment(\.dismiss) private var dismiss
    @State private var picked: PlexItem?
    @State private var choosingServer = false
    @State private var wanted = ""
    @State private var problem: String?
    @State private var filtering: PlexSection?
    @State private var choosingGenre: PlexSection?
    @State private var genres: [PlexChoice] = []
    @State private var choosingSort = false
    var connectOnly = false

    static let sorts: [(String, String)] = [("title", "Title"), ("added", "Recently added"), ("released", "Release date"), ("rating", "Rating"), ("runtime", "Runtime"), ("watched", "Recently watched")]

    private var goesBack: (() -> Void)? {
        library.shelves.isEmpty ? nil : { library.back() }
    }

    private var canStart: Bool { theater.room == nil || theater.mine }
    private var canQueue: Bool { theater.room != nil && theater.takesPlex }
    private var listenBlocks: Bool { theater.room != nil && !theater.mine && !theater.takesPlex }
    private let listenWords = "Listen together is on in this room. Plex titles can be added once it ends."

    var body: some View {
        ZStack {
            HomeSky().ignoresSafeArea()
            switch library.link {
            case .checking:
                ProgressView()
            case .missing:
                PlexConnect(library: library)
            case .linked:
                if let shelf = library.shelves.last, shelf.isPage {
                    PlexPageView(library: library, shelf: shelf, canStart: canStart, canQueue: canQueue, pick: pick, start: start, startAll: startAll, queue: queue, queueAll: queueAll, refused: { problem = $0 }).id(shelf.id)
                } else {
                    VStack(alignment: .leading, spacing: 0) {
                        nav
                        if let shelf = library.shelves.last {
                            PlexShelfView(library: library, shelf: shelf, pick: pick, filter: { filtering = $0 }, genres: chooseGenre, sort: { choosingSort = true }).id(shelf.id)
                        } else {
                            home
                        }
                    }
                }
            }
        }
        .toolbar(.hidden, for: .navigationBar)
        .onExitCommand(perform: goesBack)
        .onChange(of: library.link) { _, now in
            if connectOnly, now == .linked { dismiss() }
        }
        .task { await library.open() }
        .onDisappear { library.close() }
        .panelClicks(picked != nil)
        .panelClicks(filtering != nil)
        .panelClicks(choosingGenre != nil)
        .panelClicks(choosingSort)
        .panelClicks(choosingServer)
        .panelClicks(problem != nil)
        .confirmationDialog(picked?.title ?? "", isPresented: Binding(get: { picked != nil }, set: { if !$0 { picked = nil } }), titleVisibility: .visible) {
            if let picked { keys(for: picked) }
        }
        .sheet(item: $filtering) { section in
            PlexFilterSheet(library: library, section: section, filters: library.shelves.last?.filters ?? PlexFilters()) { chosen in
                filtering = nil
                library.refilter(chosen)
            }
        }
        .confirmationDialog("Categories", isPresented: Binding(get: { choosingGenre != nil }, set: { if !$0 { choosingGenre = nil } }), titleVisibility: .visible) {
            Button("All categories") { setGenre(nil) }
            ForEach(genres) { genre in
                Button(genre.count.map { "\(genre.title) (\($0))" } ?? genre.title) { setGenre(genre) }
            }
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog("Sort by", isPresented: $choosingSort, titleVisibility: .visible) {
            ForEach(PlexScreen.sorts, id: \.0) { sort in
                Button(library.shelves.last?.filters?.sort == sort.0 ? "\(sort.1) (now)" : sort.1) {
                    if var filters = library.shelves.last?.filters {
                        filters.sort = sort.0
                        library.refilter(filters)
                    }
                }
            }
            Button("Cancel", role: .cancel) {}
        }
        .confirmationDialog("Plex server", isPresented: $choosingServer, titleVisibility: .visible) {
            ForEach(library.servers) { server in
                Button(server.id == library.server?.id ? "\(server.name) (open now)" : server.name) {
                    Task { await library.choose(server) }
                }
            }
            Button("Cancel", role: .cancel) {}
        }
        .alert("That didn't work", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } })) {
            Button("OK", role: .cancel) {}
        } message: {
            Text(problem ?? "")
        }
    }

    private var navOn: String {
        switch library.shelves.first?.kind {
        case .none: return "home"
        case .playlists: return "playlists"
        case .library(let section, _): return library.shelves.count == 1 ? section.key : ""
        default: return ""
        }
    }

    private var nav: some View {
        HStack(spacing: 18) {
            Button("Home") { library.goHome() }.buttonStyle(PlexChipStyle(on: navOn == "home"))
            ForEach(library.sections) { section in
                Button(section.title) { library.show(section: section) }.buttonStyle(PlexChipStyle(on: navOn == section.key))
            }
            Button("Playlists") { library.showPlaylists() }.buttonStyle(PlexChipStyle(on: navOn == "playlists"))
            Spacer(minLength: 24)
            WordsField(prompt: "Search", text: $wanted) {
                library.search(wanted)
                wanted = ""
            }
            .frame(width: 420)
            if library.servers.count > 1, let server = library.server {
                Button {
                    choosingServer = true
                } label: {
                    Label(server.name, systemImage: "server.rack")
                }
                .buttonStyle(PlexChipStyle())
            }
        }
        .padding(.horizontal, 96)
        .padding(.top, 54)
        .focusSection()
    }

    private func pick(_ item: PlexItem) {
        if item.hasPage {
            library.open(page: item)
        } else if item.playable, listenBlocks {
            problem = listenWords
        } else if item.playable {
            picked = item
        } else {
            library.open(inside: item)
        }
    }

    private func chooseGenre(_ section: PlexSection) {
        Task {
            genres = await library.choices(in: section, field: "genre")
            if genres.isEmpty {
                problem = "Plex has no categories for \(section.title)."
            } else {
                choosingGenre = section
            }
        }
    }

    private func setGenre(_ genre: PlexChoice?) {
        guard var filters = library.shelves.last?.filters else { return }
        filters.genre = genre
        library.refilter(filters)
    }

    @ViewBuilder private func keys(for item: PlexItem) -> some View {
        if canStart {
            if let resume = item.resumeAt {
                Button("Resume together from \(PlexScreen.clock(resume))") { start(item, resume) }
                Button("Start over together") { start(item, 0) }
            } else {
                Button("Watch together") { start(item, 0) }
            }
        }
        if canQueue {
            Button("Add to Up next") { queue(item) }
        }
        Button("Cancel", role: .cancel) {}
    }

    private func start(_ item: PlexItem, _ seconds: Double) {
        if listenBlocks {
            problem = listenWords
            return
        }
        guard let server = library.server?.id else { return }
        Task {
            if let refusal = await theater.play(plex: server, item: item.key, title: item.title, from: seconds) {
                problem = refusal
            } else {
                dismiss()
            }
        }
    }

    private func startAll(_ items: [PlexItem]) {
        let playable = items.filter(\.playable)
        guard let first = playable.first, let server = library.server?.id else {
            problem = "Nothing in here can be played."
            return
        }
        if listenBlocks {
            problem = listenWords
            return
        }
        Task {
            if let refusal = await theater.play(plex: server, item: first.key, title: first.title, from: first.resumeAt ?? 0) {
                problem = refusal
                return
            }
            for item in playable.dropFirst() {
                if theater.queue(plex: server, item: item.key, title: item.title) != nil { break }
            }
            dismiss()
        }
    }

    private func queue(_ item: PlexItem) {
        if let refusal = theater.queue(plex: library.server?.id ?? "", item: item.key, title: item.title) {
            later { problem = refusal }
        } else {
            dismiss()
        }
    }

    private func queueAll(_ items: [PlexItem]) {
        let playable = items.filter(\.playable)
        guard !playable.isEmpty else {
            problem = "Nothing in here can be played."
            return
        }
        var added = 0
        for item in playable {
            if let refusal = theater.queue(plex: library.server?.id ?? "", item: item.key, title: item.title) {
                if added == 0 { later { problem = refusal } }
                break
            }
            added += 1
        }
        if added > 0 { dismiss() }
    }

    private func later(_ act: @escaping () -> Void) {
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            act()
        }
    }

    static func clock(_ seconds: Double) -> String {
        let whole = Int(max(0, seconds))
        let (hours, minutes, rest) = (whole / 3600, (whole % 3600) / 60, whole % 60)
        return hours > 0 ? String(format: "%d:%02d:%02d", hours, minutes, rest) : String(format: "%d:%02d", minutes, rest)
    }

    private var home: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if let problem = library.problem {
                    VStack(alignment: .leading, spacing: 24) {
                        Text(problem).font(PlexLook.body(32)).foregroundStyle(PlexLook.text)
                        Button {
                            library.retry()
                        } label: {
                            Label("Try again", systemImage: "arrow.clockwise").padding(.horizontal, 34)
                        }
                        .buttonStyle(PlexKeyStyle(primary: true))
                    }
                    .padding(.top, 40)
                } else if library.rows.isEmpty {
                    ProgressView().frame(maxWidth: .infinity).padding(.top, 200)
                }
                ForEach(library.rows.filter { $0.section == nil }) { row in
                    rowView(row)
                }
                if !library.playlists.isEmpty {
                    PlexShelfRow(title: "Playlists") {
                        ForEach(library.playlists) { item in
                            Button { pick(item) } label: { PlexCard(library: library, item: item) }
                                .buttonStyle(PlexCardStyle())
                        }
                    }
                }
                if let section = library.categorySection, !library.categories.isEmpty {
                    PlexShelfRow(title: "Categories") {
                        ForEach(library.categories.prefix(16)) { genre in
                            Button { library.open(genre: genre, in: section) } label: { PlexCategoryCard(library: library, genre: genre, section: section) }
                                .buttonStyle(PlexCardStyle())
                        }
                    }
                }
                ForEach(library.rows.filter { $0.section != nil }) { row in
                    rowView(row)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 96)
            .padding(.top, 30)
            .padding(.bottom, 80)
        }
        .scrollClipDisabled()
    }

    @ViewBuilder private func rowView(_ row: PlexLibrary.Row) -> some View {
        if row.busy {
            Text(row.title).font(PlexLook.display(36, bold: true)).foregroundStyle(PlexLook.text)
            ProgressView().frame(height: 200).padding(.leading, 80)
        } else if let failed = row.problem {
            Text(row.title).font(PlexLook.display(36, bold: true)).foregroundStyle(PlexLook.text)
            Text(failed).font(PlexLook.body(26)).foregroundStyle(PlexLook.muted)
        } else if !row.items.isEmpty {
            PlexShelfRow(title: row.title) {
                ForEach(row.items) { item in
                    Button { pick(item) } label: { PlexCard(library: library, item: item, wide: row.section == nil) }
                        .buttonStyle(PlexCardStyle())
                }
                if let section = row.section {
                    Button {
                        library.show(section: section)
                    } label: {
                        VStack(alignment: .leading, spacing: 0) {
                            PlexArtFrame(size: PlexLook.poster) {
                                ZStack {
                                    PlexLook.surface
                                    VStack(spacing: 16) {
                                        Image(systemName: "square.grid.2x2").font(.system(size: 56)).foregroundStyle(PlexLook.lit)
                                        Text("See everything").font(PlexLook.body(26, .semibold)).foregroundStyle(PlexLook.text)
                                    }
                                }
                            }
                            PlexCaption(title: section.title, meta: "All titles", width: PlexLook.poster.width)
                        }
                    }
                    .buttonStyle(PlexCardStyle())
                }
            }
        }
    }
}

struct PlexShelfView: View {
    @ObservedObject var library: PlexLibrary
    let shelf: PlexLibrary.Shelf
    let pick: (PlexItem) -> Void
    var filter: (PlexSection) -> Void = { _ in }
    var genres: (PlexSection) -> Void = { _ in }
    var sort: () -> Void = {}

    private let columns = [GridItem(.adaptive(minimum: PlexLook.poster.width, maximum: PlexLook.poster.width), spacing: 40, alignment: .top)]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                Text(shelf.title).font(PlexLook.display(56)).foregroundStyle(PlexLook.text).lineLimit(1)
                if let section = shelf.section, let filters = shelf.filters {
                    let others = filters.words.filter { $0 != filters.genre?.title }
                    HStack(spacing: 18) {
                        Button { genres(section) } label: { Label(filters.genre?.title ?? "Categories", systemImage: "square.grid.2x2") }
                            .buttonStyle(PlexChipStyle(on: filters.genre != nil))
                        Button { library.open(collectionsIn: section) } label: { Label("Collections", systemImage: "rectangle.stack") }
                            .buttonStyle(PlexChipStyle())
                        Button { filter(section) } label: { Label(others.isEmpty ? "Filter" : "Filter (\(others.count))", systemImage: "line.3.horizontal.decrease") }
                            .buttonStyle(PlexChipStyle(on: !others.isEmpty))
                        Button { sort() } label: { Label("Sort: \(PlexScreen.sorts.first(where: { $0.0 == filters.sort })?.1 ?? "Title")", systemImage: "arrow.up.arrow.down") }
                            .buttonStyle(PlexChipStyle())
                        if let total = shelf.total {
                            Text(total == 1 ? "1 title" : "\(total) titles").font(PlexLook.body(24)).foregroundStyle(PlexLook.muted).padding(.leading, 12)
                        }
                    }
                    .focusSection()
                }
                if let problem = shelf.problem {
                    Text(problem).font(PlexLook.body(30)).foregroundStyle(PlexLook.text)
                    Button {
                        library.back()
                    } label: {
                        Label("Back", systemImage: "chevron.left").padding(.horizontal, 34)
                    }
                    .buttonStyle(PlexKeyStyle())
                } else if !shelf.busy, shelf.items.isEmpty {
                    Text("Nothing here.").font(PlexLook.body(30)).foregroundStyle(PlexLook.muted)
                }
                if shelf.lists {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(shelf.items) { item in
                            Button {
                                pick(item)
                            } label: {
                                PlexEpisodeRow(item: item)
                            }
                            .buttonStyle(RowStyle())
                        }
                    }
                } else {
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 44) {
                        ForEach(shelf.items) { item in
                            Button {
                                pick(item)
                            } label: {
                                PlexCard(library: library, item: item)
                            }
                            .buttonStyle(PlexCardStyle())
                            .onAppear {
                                if item.id == shelf.items.last?.id { library.loadMore() }
                            }
                        }
                    }
                }
                if shelf.busy { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 60) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 96)
            .padding(.vertical, 40)
        }
        .scrollClipDisabled()
    }
}

struct PlexEpisodeRow: View {
    let item: PlexItem
    var numbered = true
    var next = false

    var body: some View {
        HStack(spacing: 28) {
            PlexPicture(url: (item.still ?? item.art).flatMap(URL.init(string:)), movie: true)
                .frame(width: 320, height: 180)
                .clipShape(RoundedRectangle(cornerRadius: 14))
                .overlay(alignment: .bottom) {
                    if item.leftMs != nil, let share = item.progress {
                        GeometryReader { box in
                            ZStack(alignment: .leading) {
                                Capsule().fill(Color.white.opacity(0.28))
                                Capsule().fill(PlexLook.lit).frame(width: box.size.width * share)
                            }
                        }
                        .frame(height: 6)
                        .padding(10)
                    }
                }
                .overlay { if item.watched { PlexLook.dim.clipShape(RoundedRectangle(cornerRadius: 14)) } }
                .overlay(alignment: .topTrailing) {
                    if item.watched { PlexWatchedBadge(size: 34).padding(10) }
                }
            VStack(alignment: .leading, spacing: 8) {
                if next {
                    Text("UP NEXT").font(PlexLook.body(18, .bold)).foregroundStyle(PlexLook.lit)
                }
                Text(numbered ? item.label : (item.isEpisode ? "\(item.show_title ?? "") · \(item.name)" : item.name)).font(PlexLook.body(30, .semibold)).foregroundStyle(PlexLook.text).lineLimit(1)
                Text(words).font(PlexLook.body(22)).foregroundStyle(PlexLook.muted)
                if let summary = item.summary {
                    Text(summary).font(PlexLook.body(22)).foregroundStyle(PlexLook.muted).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
            Group {
                if item.watched {
                    Text("\u{2713} Watched").foregroundStyle(PlexLook.lit)
                } else if let length = PlexItem.runtime(item.duration_ms) {
                    Text(length).foregroundStyle(PlexLook.muted)
                }
            }
            .font(PlexLook.body(22, .semibold))
            .padding(.trailing, 20)
        }
    }

    private var words: String {
        var parts: [String] = []
        if let aired = item.aired { parts.append(aired) }
        if let left = item.leftMs, item.resumeAt != nil {
            parts.append("\(PlexItem.runtime(left) ?? "1 min") left")
        }
        return parts.joined(separator: " · ")
    }
}

struct WatchArt: View {
    @ObservedObject var plex: PlexLibrary
    let run: WatchRun
    @State private var picture: URL?

    var body: some View {
        Dusk()
            .overlay {
                if let picture {
                    AsyncImage(url: picture, transaction: Transaction(animation: nil)) { phase in
                        if let image = phase.image { image.resizable().scaledToFill() }
                    }
                }
            }
            .clipped()
            .task(id: "\(run.id) \(plex.link == .linked)") { picture = await plex.picture(of: run.source) }
    }
}

struct PlexPicture: View {
    let url: URL?
    let movie: Bool
    var plain = false

    var body: some View {
        AsyncImage(url: url, transaction: Transaction(animation: nil)) { phase in
            if let image = phase.image {
                image.resizable().scaledToFill()
            } else if plain {
                Color.clear
            } else {
                ZStack {
                    PlexLook.surface
                    Image(systemName: movie ? "film" : "tv").font(.system(size: 54)).foregroundStyle(PlexLook.muted)
                }
            }
        }
    }
}

struct PlexConnect: View {
    @ObservedObject var library: PlexLibrary

    var body: some View {
        HStack(spacing: 90) {
            Group {
                if let code = library.code, let picture = PlexConnect.qr(code.url) {
                    Image(uiImage: picture).interpolation(.none).resizable().padding(24).background(Color.white, in: RoundedRectangle(cornerRadius: 28))
                } else if library.codeProblem == nil {
                    ProgressView()
                } else {
                    Image(systemName: "qrcode").font(.system(size: 160)).foregroundStyle(Tone.muted)
                }
            }
            .frame(width: 420, height: 420)
            VStack(alignment: .leading, spacing: 22) {
                Text("Connect Plex").font(PlexLook.display(60)).foregroundStyle(Tone.header)
                Text("If Plex is already connected in Commy on your phone or computer, it shows up here by itself in a moment.")
                    .font(PlexLook.body(30)).foregroundStyle(Tone.text)
                Text("Otherwise scan the code with your phone's camera and sign in to Plex there. This screen moves on when you're done.")
                    .font(PlexLook.body(30)).foregroundStyle(Tone.text)
                if library.codeProblem == nil, let short = library.shortCode?.code {
                    VStack(alignment: .leading, spacing: 8) {
                        Text("No camera? Go to plex.tv/link on any phone or computer and enter")
                            .font(PlexLook.body(28)).foregroundStyle(Tone.text)
                        Text(short).font(PlexLook.display(72)).kerning(14).foregroundStyle(Tone.header)
                    }
                    .padding(.top, 6)
                }
                if let problem = library.codeProblem {
                    Text(problem).font(PlexLook.body(28)).foregroundStyle(Tone.muted)
                    Button {
                        library.newCode()
                    } label: {
                        Label("Get new codes", systemImage: "arrow.clockwise").padding(.horizontal, 34)
                    }
                    .buttonStyle(PlexKeyStyle(primary: true))
                } else if library.code != nil {
                    HStack(spacing: 16) {
                        ProgressView()
                        Text("Waiting for you to sign in").font(PlexLook.body(28)).foregroundStyle(Tone.muted)
                    }
                    .padding(.top, 8)
                }
                Text("Works with Plex").font(PlexLook.body(24)).foregroundStyle(Tone.muted).padding(.top, 12)
            }
            .frame(maxWidth: 900, alignment: .leading)
        }
        .padding(80)
    }

    static func qr(_ text: String) -> UIImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        guard let output = filter.outputImage, let image = CIContext().createCGImage(output, from: output.extent) else { return nil }
        return UIImage(cgImage: image)
    }
}
