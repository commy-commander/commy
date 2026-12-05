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
    var connectOnly = false

    private var goesBack: (() -> Void)? {
        library.shelves.isEmpty ? nil : { library.back() }
    }

    var body: some View {
        ZStack {
            Tone.night.ignoresSafeArea()
            switch library.link {
            case .checking:
                ProgressView()
            case .missing:
                PlexConnect(library: library)
            case .linked:
                if let shelf = library.shelves.last {
                    PlexShelfView(library: library, shelf: shelf, pick: pick).id(shelf.id)
                } else {
                    home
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
        .confirmationDialog(picked?.title ?? "", isPresented: Binding(get: { picked != nil }, set: { if !$0 { picked = nil } }), titleVisibility: .visible) {
            if let picked { keys(for: picked) }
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

    private func pick(_ item: PlexItem) {
        if item.playable, theater.room != nil, !theater.mine, !theater.takesPlex {
            problem = "Listen together is on in this room. Plex titles can be added once it ends."
        } else if item.playable {
            picked = item
        } else {
            library.open(inside: item)
        }
    }

    @ViewBuilder private func keys(for item: PlexItem) -> some View {
        if theater.room == nil || theater.mine {
            if let resume = item.resumeAt {
                Button("Resume for everyone from \(PlexScreen.clock(resume))") { play(item, from: resume) }
                Button("Play for everyone from the start") { play(item, from: 0) }
            } else {
                Button(theater.room == nil ? "Play for everyone" : "Play now for everyone") { play(item, from: 0) }
            }
        }
        if theater.room != nil, theater.takesPlex {
            Button("Add to Up next") {
                if let refusal = theater.queue(plex: library.server?.id ?? "", item: item.key, title: item.title) {
                    later { problem = refusal }
                } else {
                    dismiss()
                }
            }
        }
        Button("Cancel", role: .cancel) {}
    }

    private func play(_ item: PlexItem, from seconds: Double) {
        guard let server = library.server?.id else { return }
        Task {
            if let refusal = await theater.play(plex: server, item: item.key, title: item.title, from: seconds) {
                problem = refusal
            } else {
                dismiss()
            }
        }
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
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 24) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Plex").font(.system(size: 56, weight: .bold)).foregroundStyle(Tone.header)
                        Text(theater.room == nil ? "Pick something to watch together" : "Pick something for Up next").font(.system(size: 28)).foregroundStyle(Tone.muted)
                    }
                    Spacer()
                    WordsField(prompt: "Search", text: $wanted) {
                        library.search(wanted)
                        wanted = ""
                    }
                    .frame(width: 520)
                    if library.servers.count > 1, let server = library.server {
                        Button {
                            choosingServer = true
                        } label: {
                            Label(server.name, systemImage: "server.rack").font(.system(size: 28, weight: .semibold)).padding(.horizontal, 28).frame(height: 72)
                        }
                        .buttonStyle(PillStyle())
                    }
                }
                .focusSection()
                if let problem = library.problem {
                    VStack(alignment: .leading, spacing: 24) {
                        Text(problem).font(.system(size: 32)).foregroundStyle(Tone.text)
                        Button {
                            library.retry()
                        } label: {
                            Label("Try again", systemImage: "arrow.clockwise")
                        }
                        .buttonStyle(KeyStyle())
                    }
                    .padding(.top, 60)
                } else if library.rows.isEmpty {
                    ProgressView().frame(maxWidth: .infinity).padding(.top, 200)
                }
                ForEach(library.rows) { row in
                    if row.busy || row.problem != nil || !row.items.isEmpty {
                        PlexRowView(row: row, pick: pick) {
                            if let section = row.section { library.open(library: section) }
                        }
                        .padding(.top, 36)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 80)
            .padding(.vertical, 60)
        }
        .scrollClipDisabled()
        .ignoresSafeArea()
    }
}

struct PlexRowView: View {
    let row: PlexLibrary.Row
    let pick: (PlexItem) -> Void
    let all: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(row.title).font(.system(size: 34, weight: .semibold)).foregroundStyle(Tone.muted)
            if row.busy {
                ProgressView().frame(height: 300).padding(.leading, 80)
            } else if let problem = row.problem {
                Text(problem).font(.system(size: 28)).foregroundStyle(Tone.muted).padding(.vertical, 24)
            }
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: 32) {
                    ForEach(row.items) { item in
                        Button {
                            pick(item)
                        } label: {
                            PlexTile(item: item, wide: row.section == nil)
                        }
                    }
                    if row.section != nil, !row.items.isEmpty {
                        Button(action: all) {
                            VStack(spacing: 16) {
                                Image(systemName: "square.grid.2x2").font(.system(size: 56)).foregroundStyle(Tone.accentLit)
                                Text("See everything").font(.system(size: 28, weight: .semibold)).foregroundStyle(Tone.header)
                            }
                            .frame(width: PlexTile.tall.width + 24, height: PlexTile.tall.height + 24)
                        }
                    }
                }
                .buttonStyle(TileStyle())
                .padding(.vertical, 24)
            }
            .scrollClipDisabled()
        }
        .focusSection()
    }
}

struct PlexTile: View {
    static let tall = CGSize(width: 240, height: 360)
    static let flat = CGSize(width: 400, height: 225)

    let item: PlexItem
    var wide = false

    private var flat: Bool { wide || item.isEpisode }
    private var size: CGSize { flat ? PlexTile.flat : PlexTile.tall }
    private var picture: URL? { ((flat ? item.still : nil) ?? item.art ?? item.still).flatMap(URL.init(string:)) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            PlexPicture(url: picture, movie: item.kind != "show" && item.kind != "season")
                .frame(width: size.width, height: size.height)
                .clipShape(RoundedRectangle(cornerRadius: 16))
                .overlay(alignment: .bottom) {
                    if let share = item.progress {
                        GeometryReader { box in
                            ZStack(alignment: .leading) {
                                Capsule().fill(Color.black.opacity(0.6))
                                Capsule().fill(Tone.accentLit).frame(width: box.size.width * share)
                            }
                        }
                        .frame(height: 8)
                        .padding(12)
                    }
                }
                .overlay(alignment: .topTrailing) {
                    if item.watched {
                        Image(systemName: "checkmark.circle.fill").font(.system(size: 30)).foregroundStyle(.white, Tone.accent).padding(10)
                    }
                }
            Text(flat && item.isEpisode ? (item.show_title ?? item.name) : item.name).font(.system(size: 26, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(1)
            Text(flat && item.isEpisode ? episodeWords : item.detail).font(.system(size: 22)).foregroundStyle(Tone.muted).lineLimit(1)
        }
        .frame(width: size.width, alignment: .leading)
        .padding(12)
    }

    private var episodeWords: String {
        if let season = item.season, let index = item.index { return "S\(season) E\(index) · \(item.name)" }
        return item.name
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

    var body: some View {
        AsyncImage(url: url, transaction: Transaction(animation: nil)) { phase in
            if let image = phase.image {
                image.resizable().scaledToFill()
            } else {
                ZStack {
                    Tone.raised
                    Image(systemName: movie ? "film" : "tv").font(.system(size: 54)).foregroundStyle(Tone.muted)
                }
            }
        }
    }
}

struct PlexShelfView: View {
    @ObservedObject var library: PlexLibrary
    let shelf: PlexLibrary.Shelf
    let pick: (PlexItem) -> Void

    private let columns = [GridItem(.adaptive(minimum: PlexTile.tall.width + 24, maximum: PlexTile.tall.width + 24), spacing: 32, alignment: .top)]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 28) {
                Text(shelf.title).font(.system(size: 48, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
                if let problem = shelf.problem {
                    Text(problem).font(.system(size: 30)).foregroundStyle(Tone.text)
                    Button {
                        library.back()
                    } label: {
                        Label("Back", systemImage: "chevron.left")
                    }
                    .buttonStyle(KeyStyle())
                } else if !shelf.busy, shelf.items.isEmpty {
                    Text("Nothing here.").font(.system(size: 30)).foregroundStyle(Tone.muted)
                    Button {
                        library.back()
                    } label: {
                        Label("Back", systemImage: "chevron.left")
                    }
                    .buttonStyle(KeyStyle())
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
                    LazyVGrid(columns: columns, alignment: .leading, spacing: 32) {
                        ForEach(shelf.items) { item in
                            Button {
                                pick(item)
                            } label: {
                                PlexTile(item: item)
                            }
                            .buttonStyle(TileStyle())
                            .onAppear {
                                if item.id == shelf.items.last?.id { library.loadMore() }
                            }
                        }
                    }
                }
                if shelf.busy { ProgressView().frame(maxWidth: .infinity).padding(.vertical, 60) }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 80)
            .padding(.vertical, 60)
        }
        .scrollClipDisabled()
        .ignoresSafeArea()
    }
}

struct PlexEpisodeRow: View {
    let item: PlexItem

    var body: some View {
        HStack(spacing: 28) {
            PlexPicture(url: (item.still ?? item.art).flatMap(URL.init(string:)), movie: true)
                .frame(width: 320, height: 180)
                .clipShape(RoundedRectangle(cornerRadius: 14))
            VStack(alignment: .leading, spacing: 8) {
                Text(item.label).font(.system(size: 32, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(1)
                Text(words).font(.system(size: 24)).foregroundStyle(Tone.muted)
                if let summary = item.summary {
                    Text(summary).font(.system(size: 24)).foregroundStyle(Tone.text).lineLimit(2)
                }
            }
            Spacer(minLength: 0)
        }
    }

    private var words: String {
        var parts: [String] = []
        if let length = item.duration_ms { parts.append("\(max(1, Int(length / 60_000))) min") }
        if item.watched {
            parts.append("Watched")
        } else if let at = item.resumeAt {
            parts.append("Stopped at \(PlexScreen.clock(at))")
        }
        return parts.joined(separator: " · ")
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
                Text("Connect Plex").font(.system(size: 60, weight: .bold)).foregroundStyle(Tone.header)
                Text("If Plex is already connected in Commy on your phone or computer, it shows up here by itself in a moment.")
                    .font(.system(size: 30)).foregroundStyle(Tone.text)
                Text("Otherwise scan the code with your phone's camera and sign in to Plex there. This screen moves on when you're done.")
                    .font(.system(size: 30)).foregroundStyle(Tone.text)
                if let problem = library.codeProblem {
                    Text(problem).font(.system(size: 28)).foregroundStyle(Tone.muted)
                    Button {
                        library.newCode()
                    } label: {
                        Label("Get a new code", systemImage: "arrow.clockwise")
                    }
                    .buttonStyle(KeyStyle())
                } else if library.code != nil {
                    HStack(spacing: 16) {
                        ProgressView()
                        Text("Waiting for your phone").font(.system(size: 28)).foregroundStyle(Tone.muted)
                    }
                    .padding(.top, 8)
                }
                Text("Works with Plex").font(.system(size: 24)).foregroundStyle(Tone.muted).padding(.top, 12)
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
