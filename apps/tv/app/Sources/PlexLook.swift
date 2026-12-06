import SwiftUI

enum PlexLook {
    static let ground = Color(hex: 0x161B38)
    static let surface = Color(hex: 0x1F2547)
    static let key = Color(hex: 0x4A5CFF)
    static let lit = Color(hex: 0x8B9BFF)
    static let text = Color(hex: 0xEEF0FA)
    static let muted = Color(hex: 0xAAB1D3)
    static let poster = CGSize(width: 250, height: 375)
    static let wide = CGSize(width: 520, height: 292)

    static func display(_ size: CGFloat, bold: Bool = false) -> Font {
        .custom(bold ? "FunnelDisplay-Bold" : "FunnelDisplay-ExtraBold", size: size)
    }

    static func body(_ size: CGFloat, _ weight: Font.Weight = .regular) -> Font {
        switch weight {
        case .bold, .heavy, .black: return .custom("Onest-Bold", size: size)
        case .semibold, .medium: return .custom("Onest-SemiBold", size: size)
        default: return .custom("Onest-Regular", size: size)
        }
    }

    static let dim = Color(red: 12 / 255, green: 15 / 255, blue: 36 / 255).opacity(0.38)

    static func ends(after ms: UInt64) -> String {
        Date().addingTimeInterval(Double(ms) / 1000).formatted(date: .omitted, time: .shortened)
    }
}

private struct PlexFocusedKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var plexFocused: Bool {
        get { self[PlexFocusedKey.self] }
        set { self[PlexFocusedKey.self] = newValue }
    }
}

struct PlexCardStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        PlexCardFace(label: AnyView(configuration.label))
    }
}

private struct PlexCardFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView

    var body: some View {
        label
            .environment(\.plexFocused, focused)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct PlexKeyStyle: ButtonStyle {
    var primary = false

    func makeBody(configuration: Configuration) -> some View {
        PlexKeyFace(label: AnyView(configuration.label), primary: primary)
    }
}

private struct PlexKeyFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView
    let primary: Bool

    var body: some View {
        label
            .font(PlexLook.body(26, .semibold))
            .foregroundStyle(.white)
            .frame(minWidth: 76)
            .frame(height: 76)
            .background(primary ? PlexLook.key : Color.white.opacity(focused ? 0.22 : 0.1), in: Capsule())
            .overlay { if focused { Capsule().stroke(Color.white, lineWidth: 4) } }
            .scaleEffect(focused ? 1.06 : 1)
            .shadow(color: .black.opacity(focused ? 0.45 : 0), radius: 18, y: 10)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct PlexChipStyle: ButtonStyle {
    var on = false

    func makeBody(configuration: Configuration) -> some View {
        PlexChipFace(label: AnyView(configuration.label), on: on)
    }
}

private struct PlexChipFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView
    let on: Bool

    var body: some View {
        label
            .font(PlexLook.body(24, .semibold))
            .lineLimit(1)
            .foregroundStyle(on ? PlexLook.ground : PlexLook.text)
            .padding(.horizontal, 24)
            .frame(height: 60)
            .background(on ? PlexLook.text : Color.white.opacity(focused ? 0.2 : 0.08), in: Capsule())
            .overlay { if focused { Capsule().stroke(Color.white, lineWidth: 4) } }
            .scaleEffect(focused ? 1.06 : 1)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct PlexKey: View {
    let words: String
    let icon: String
    var primary = false
    var iconOnly = false
    let act: () -> Void

    var body: some View {
        Button(action: act) {
            HStack(spacing: 12) {
                Image(systemName: icon).font(.system(size: 24, weight: .semibold))
                if !iconOnly { Text(words) }
            }
            .padding(.horizontal, iconOnly ? 0 : 34)
        }
        .buttonStyle(PlexKeyStyle(primary: primary))
        .accessibilityLabel(words)
    }
}

struct PlexArtFrame<Art: View>: View {
    @Environment(\.plexFocused) private var focused
    let size: CGSize
    var progress: Double?
    var watched = false
    var count: String?
    @ViewBuilder let art: () -> Art

    var body: some View {
        art()
            .frame(width: size.width, height: size.height)
            .clipShape(RoundedRectangle(cornerRadius: 16))
            .overlay { if watched { PlexLook.dim.clipShape(RoundedRectangle(cornerRadius: 16)) } }
            .overlay(alignment: .topTrailing) {
                if watched { PlexWatchedBadge(size: 40).padding(12) }
            }
            .overlay(alignment: .bottom) {
                if let progress {
                    GeometryReader { box in
                        ZStack(alignment: .leading) {
                            Capsule().fill(Color.white.opacity(0.28))
                            Capsule().fill(PlexLook.lit).frame(width: box.size.width * progress)
                        }
                    }
                    .frame(height: 6)
                    .padding(12)
                }
            }
            .overlay(alignment: .bottomLeading) {
                if let count, progress == nil {
                    Text(count)
                        .font(PlexLook.body(18, .semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 5)
                        .background(Color(red: 10 / 255, green: 12 / 255, blue: 30 / 255).opacity(0.78), in: Capsule())
                        .padding(12)
                }
            }
            .overlay { if focused { RoundedRectangle(cornerRadius: 16).stroke(Color.white, lineWidth: 4) } }
            .scaleEffect(focused ? 1.06 : 1)
            .shadow(color: .black.opacity(focused ? 0.5 : 0.25), radius: focused ? 24 : 10, y: focused ? 16 : 6)
    }
}

struct PlexWatchedBadge: View {
    var size: CGFloat = 40

    var body: some View {
        Image(systemName: "checkmark")
            .font(.system(size: size * 0.45, weight: .heavy))
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(PlexLook.key, in: Circle())
            .overlay { Circle().stroke(Color.white, lineWidth: max(2, size * 0.08)) }
            .shadow(color: .black.opacity(0.35), radius: 6, y: 3)
    }
}

struct PlexCaption: View {
    let title: String
    let meta: String
    let width: CGFloat

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title).font(PlexLook.body(24, .semibold)).foregroundStyle(PlexLook.text).lineLimit(1)
            Text(meta.isEmpty ? " " : meta).font(PlexLook.body(20)).foregroundStyle(PlexLook.muted).lineLimit(1)
        }
        .frame(width: width, alignment: .leading)
        .padding(.top, 14)
    }
}

struct PlexMosaic: View {
    let pictures: [URL]

    var body: some View {
        GeometryReader { box in
            let cell = CGSize(width: (box.size.width - 3) / 2, height: (box.size.height - 3) / 2)
            VStack(spacing: 3) {
                ForEach(0..<2, id: \.self) { line in
                    HStack(spacing: 3) {
                        ForEach(0..<2, id: \.self) { place in
                            let at = line * 2 + place
                            PlexPicture(url: at < pictures.count ? pictures[at] : nil, movie: true, plain: true)
                                .frame(width: cell.width, height: cell.height)
                                .background(PlexLook.surface)
                                .clipped()
                        }
                    }
                }
            }
        }
        .background(PlexLook.ground)
    }
}

struct PlexGroupArt: View {
    @ObservedObject var library: PlexLibrary
    let key: String
    let art: URL?
    let fill: @MainActor () async -> [URL]
    @State private var failed = false

    var body: some View {
        Group {
            if let art, !failed {
                AsyncImage(url: art, transaction: Transaction(animation: nil)) { phase in
                    switch phase {
                    case .success(let image): image.resizable().scaledToFill()
                    case .failure: Color.clear.onAppear { failed = true }
                    default: PlexLook.surface
                    }
                }
            } else {
                PlexMosaic(pictures: library.mosaics[key] ?? [])
                    .task(id: key) {
                        if library.mosaics[key] == nil { library.keep(mosaic: await fill(), for: key) }
                    }
            }
        }
    }
}

struct PlexCard: View {
    @ObservedObject var library: PlexLibrary
    let item: PlexItem
    var wide = false

    private var flat: Bool { wide || item.isEpisode }
    private var size: CGSize { flat ? PlexLook.wide : PlexLook.poster }
    private var picture: URL? { ((flat ? item.still : nil) ?? item.art ?? item.still).flatMap(URL.init(string:)) }

    private var seen: Bool {
        if item.watched { return true }
        if let episodes = item.episodes, episodes > 0, let done = item.watched_episodes { return done >= episodes }
        return false
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            PlexArtFrame(size: size, progress: item.leftMs == nil ? nil : item.progress, watched: seen, count: item.count.map { String($0) }) {
                if item.isGroup {
                    PlexGroupArt(library: library, key: "item \(item.key)", art: picture) { await library.mosaic(of: item) }
                } else {
                    PlexPicture(url: picture, movie: !item.isShow && item.kind != "season")
                }
            }
            PlexCaption(title: title, meta: meta, width: size.width)
        }
    }

    private var title: String {
        flat && item.isEpisode ? (item.show_title ?? item.name) : item.name
    }

    private var meta: String {
        let words = plainMeta
        guard seen, item.leftMs == nil else { return words }
        return words.isEmpty ? "Watched" : "Watched · \(words)"
    }

    private var plainMeta: String {
        if flat, item.isEpisode {
            var parts: [String] = []
            if let season = item.season, let index = item.index { parts.append("S\(season) E\(index)") }
            if let left = item.leftMs { parts.append("\(PlexItem.runtime(left) ?? "1 min") left") } else { parts.append(item.name) }
            return parts.joined(separator: " · ")
        }
        if flat, let left = item.leftMs { return "\(PlexItem.runtime(left) ?? "1 min") left" }
        switch item.kind {
        case "playlist": return "Playlist"
        case "collection": return "Collection"
        default: return item.detail
        }
    }
}

struct PlexCategoryCard: View {
    @ObservedObject var library: PlexLibrary
    let genre: PlexChoice
    let section: PlexSection

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            PlexArtFrame(size: PlexLook.poster, count: genre.count.map { String($0) }) {
                PlexGroupArt(library: library, key: "genre \(section.key) \(genre.value)", art: nil) { await library.mosaic(genre: genre, in: section) }
            }
            PlexCaption(title: genre.title, meta: "Category", width: PlexLook.poster.width)
        }
    }
}

struct PlexShelfRow<Content: View>: View {
    let title: String
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(title).font(PlexLook.display(36, bold: true)).foregroundStyle(PlexLook.text)
            ScrollView(.horizontal) {
                LazyHStack(alignment: .top, spacing: 40, content: content)
                    .padding(.vertical, 30)
            }
            .scrollClipDisabled()
        }
        .focusSection()
    }
}
