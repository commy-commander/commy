import Foundation
import os

@MainActor
final class VideoNames: ObservableObject {
    static let shared = VideoNames()

    @Published private(set) var names: [String: String] = [:]

    private var asked: Set<String> = []
    private let http = URLSession(configuration: .ephemeral)
    private let log = Logger(subsystem: "chat.commy.tv", category: "watch")

    private struct Answer: Decodable {
        let title: String?
    }

    func title(of source: WatchSource, listen: Bool) -> String {
        guard case .youtube(let video) = source else { return source.title(listen: listen) }
        if let name = names[video] { return name }
        lookUp(source)
        return source.title(listen: listen)
    }

    func label(of item: QueuedWatch, listen: Bool) -> String {
        item.title.isEmpty ? title(of: item.source, listen: listen) : item.label(listen: listen)
    }

    func learn(_ queue: [QueuedWatch]) {
        for item in queue {
            guard case .youtube(let video) = item.source, !item.title.isEmpty, names[video] == nil else { continue }
            names[video] = item.title
        }
    }

    func lookUp(_ source: WatchSource) {
        guard case .youtube(let video) = source, names[video] == nil, let url = VideoNames.oembed(video), asked.insert(video).inserted else { return }
        Task { await fetch(video, from: url) }
    }

    private func fetch(_ video: String, from url: URL) async {
        guard let (data, response) = try? await http.data(from: url), (response as? HTTPURLResponse)?.statusCode == 200,
              let answer = try? JSONDecoder().decode(Answer.self, from: data) else {
            log.info("no YouTube title for \(video, privacy: .public)")
            return
        }
        let title = QueuedWatch.plain(answer.title ?? "")
        if !title.isEmpty, names[video] == nil { names[video] = title }
    }

    static func oembed(_ video: String) -> URL? {
        guard video.range(of: "^[A-Za-z0-9_-]{11}$", options: .regularExpression) != nil else { return nil }
        var parts = URLComponents(string: "https://www.youtube.com/oembed")
        parts?.queryItems = [URLQueryItem(name: "url", value: "https://www.youtube.com/watch?v=\(video)"), URLQueryItem(name: "format", value: "json")]
        return parts?.url
    }
}
