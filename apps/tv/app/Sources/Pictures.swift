import ImageIO
import SwiftUI
import os

enum PictureData {
    static let mostFrames = 150

    static func bytes(fromReply reply: String) -> Data? {
        guard let address = Json.parse(reply)?.text, let comma = address.firstIndex(of: ",") else { return nil }
        return Data(base64Encoded: String(address[address.index(after: comma)...]))
    }

    static func picture(from data: Data, side: CGFloat) -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let count = CGImageSourceGetCount(source)
        guard count > 0 else { return nil }
        let small: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceThumbnailMaxPixelSize: side,
        ]
        let step = max(1, Int((Double(count) / Double(mostFrames)).rounded(.up)))
        var frames: [UIImage] = []
        var length = 0.0
        for at in stride(from: 0, to: count, by: step) {
            guard let frame = CGImageSourceCreateThumbnailAtIndex(source, at, small as CFDictionary) else { continue }
            frames.append(UIImage(cgImage: frame))
            for skipped in at..<min(count, at + step) { length += delay(source, skipped) }
        }
        guard let first = frames.first else { return nil }
        if frames.count == 1 { return first }
        return UIImage.animatedImage(with: frames, duration: max(0.2, length)) ?? first
    }

    private static func delay(_ source: CGImageSource, _ at: Int) -> Double {
        guard let all = CGImageSourceCopyPropertiesAtIndex(source, at, nil) as? [CFString: Any] else { return 0.1 }
        for (book, exact, plain) in [
            (kCGImagePropertyGIFDictionary, kCGImagePropertyGIFUnclampedDelayTime, kCGImagePropertyGIFDelayTime),
            (kCGImagePropertyWebPDictionary, kCGImagePropertyWebPUnclampedDelayTime, kCGImagePropertyWebPDelayTime),
            (kCGImagePropertyPNGDictionary, kCGImagePropertyAPNGUnclampedDelayTime, kCGImagePropertyAPNGDelayTime),
        ] {
            guard let found = all[book] as? [CFString: Any] else { continue }
            let seconds = (found[exact] as? Double).flatMap { $0 > 0 ? $0 : nil } ?? (found[plain] as? Double) ?? 0.1
            return seconds < 0.02 ? 0.1 : seconds
        }
        return 0.1
    }
}

struct MovingPicture: UIViewRepresentable {
    let picture: UIImage
    var fills = false

    func makeUIView(context: Context) -> UIImageView {
        let view = UIImageView()
        view.contentMode = fills ? .scaleAspectFill : .scaleAspectFit
        view.clipsToBounds = true
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        view.setContentHuggingPriority(.defaultLow, for: .vertical)
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        return view
    }

    func updateUIView(_ view: UIImageView, context: Context) {
        if view.image !== picture { view.image = picture }
        if picture.images != nil, !view.isAnimating { view.startAnimating() }
    }
}

struct RoundPicture: View {
    let picture: UIImage

    var body: some View {
        if picture.images == nil {
            Image(uiImage: picture).resizable().scaledToFill()
        } else {
            MovingPicture(picture: picture, fills: true)
        }
    }
}

struct FittedPicture: View {
    let picture: UIImage

    var body: some View {
        MovingPicture(picture: picture)
            .aspectRatio(picture.size.width / max(1, picture.size.height), contentMode: .fit)
    }
}

@MainActor
final class Faces: ObservableObject {
    static let shared = Faces()
    static let kept = 400

    enum Look {
        case emoji(String)
        case picture(UIImage)
    }

    struct Known: Equatable {
        let avatar: String
        let provider: String?
    }

    @Published private(set) var pictures: [String: UIImage] = [:]
    @Published private(set) var known: [String: Known] = [:]

    weak var model: TvModel?
    private let log = Logger(subsystem: "chat.commy.tv", category: "pictures")
    private var asked: Set<String> = []

    func learn(_ members: [MemberInfo]) {
        var next = known
        for member in members {
            if let avatar = member.avatar, !avatar.isEmpty {
                next[member.id] = Known(avatar: avatar, provider: member.avatar_provider)
            } else {
                next[member.id] = nil
            }
        }
        if next != known { known = next }
    }

    func learn(id: String, avatar: String?, provider: String?) {
        let next = avatar.flatMap { $0.isEmpty ? nil : Known(avatar: $0, provider: provider) }
        if known[id] != next { known[id] = next }
    }

    func look(_ id: String) -> Look? {
        guard let found = known[id] else { return nil }
        if found.avatar.hasPrefix("emoji:") { return .emoji(String(found.avatar.dropFirst(6))) }
        if found.avatar.hasPrefix("blob:"), let picture = pictures[String(found.avatar.dropFirst(5))] { return .picture(picture) }
        return nil
    }

    func want(_ id: String) {
        guard let found = known[id], found.avatar.hasPrefix("blob:") else { return }
        let blob = String(found.avatar.dropFirst(5))
        var args: [String: Any] = ["blob": blob]
        if let provider = found.provider { args["provider"] = provider }
        fetch(blob, "get_profile_image", args)
    }

    func icon(_ image: String?) -> UIImage? {
        image.flatMap { pictures[$0] }
    }

    func want(icon image: String?) {
        guard let image, !image.isEmpty else { return }
        fetch(image, "fetch_server_image", ["image": image])
    }

    private func fetch(_ key: String, _ cmd: String, _ args: [String: Any]) {
        guard pictures[key] == nil, !asked.contains(key), let model else { return }
        asked.insert(key)
        Task {
            do {
                let reply = try await model.send(cmd, args)
                guard let data = PictureData.bytes(fromReply: reply), let picture = PictureData.picture(from: data, side: 256) else {
                    log.error("a picture could not be read")
                    return
                }
                if pictures.count >= Faces.kept { pictures.removeAll() }
                pictures[key] = picture
            } catch {
                log.error("no picture: \(String(describing: error), privacy: .public)")
                try? await Task.sleep(for: .seconds(20))
                asked.remove(key)
            }
        }
    }
}

@MainActor
final class LinkedPictures: ObservableObject {
    static let shared = LinkedPictures()
    static let kept = 40
    nonisolated static let mostBytes = 12_000_000

    @Published private(set) var pictures: [URL: UIImage] = [:]
    @Published private(set) var failed: Set<URL> = []
    private var asked: Set<URL> = []
    private var order: [URL] = []

    func want(_ url: URL) {
        guard pictures[url] == nil, !asked.contains(url) else { return }
        asked.insert(url)
        Task {
            let found = await LinkedPictures.load(url)
            if let found {
                pictures[url] = found
                order.append(url)
                if order.count > LinkedPictures.kept {
                    let old = order.removeFirst()
                    pictures[old] = nil
                    asked.remove(old)
                }
            } else {
                failed.insert(url)
            }
        }
    }

    nonisolated private static func load(_ url: URL) async -> UIImage? {
        var request = URLRequest(url: url, timeoutInterval: 30)
        request.setValue("image/gif,image/webp,image/png,image/jpeg,image/*;q=0.8", forHTTPHeaderField: "accept")
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false,
              data.count <= mostBytes else { return nil }
        return PictureData.picture(from: data, side: 640)
    }
}

struct LinkedPicture: View {
    static let tall: CGFloat = 320

    @ObservedObject var all = LinkedPictures.shared
    let url: URL

    var body: some View {
        Group {
            if let picture = all.pictures[url] {
                FittedPicture(picture: picture)
                    .clipShape(RoundedRectangle(cornerRadius: 20))
                    .frame(maxWidth: 560, maxHeight: LinkedPicture.tall, alignment: .leading)
                    .frame(maxWidth: .infinity, minHeight: LinkedPicture.tall, maxHeight: LinkedPicture.tall, alignment: .leading)
            } else if all.failed.contains(url) {
                Label("Picture", systemImage: "photo").font(.system(size: 30)).foregroundStyle(Tone.muted)
            } else {
                RoundedRectangle(cornerRadius: 20).fill(Tone.raised).frame(width: 420, height: LinkedPicture.tall)
                    .overlay { ProgressView() }
            }
        }
        .task(id: url) { all.want(url) }
    }
}
