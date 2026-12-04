import Foundation
import UIKit

struct Frame: @unchecked Sendable {
    let image: UIImage
}

enum Feed: String, Sendable {
    case screen
    case camera

    var event: String { self == .screen ? "video-frame" : "camera-frame" }
    var watchCommand: String { self == .screen ? "watch_screen" : "watch_camera" }
    var stopCommand: String { self == .screen ? "stop_watching" : "stop_watching_camera" }
}

final class FrameDecoder: @unchecked Sendable {
    private let queue = DispatchQueue(label: "chat.commy.tv.frames", qos: .userInteractive)
    private let lock = NSLock()
    private var pending: (Feed, String)?
    private var busy = false
    private let deliver: @Sendable (Feed, String, Frame) -> Void

    init(deliver: @escaping @Sendable (Feed, String, Frame) -> Void) {
        self.deliver = deliver
    }

    static func feed(of event: String) -> Feed? {
        switch event {
        case Feed.screen.event: return .screen
        case Feed.camera.event: return .camera
        default: return nil
        }
    }

    func offer(_ feed: Feed, _ payload: String) {
        let start = lock.withLock {
            pending = (feed, payload)
            if busy { return false }
            busy = true
            return true
        }
        if start { queue.async { self.drain() } }
    }

    private func drain() {
        while true {
            let next: (Feed, String)? = lock.withLock {
                defer { pending = nil }
                if pending == nil { busy = false }
                return pending
            }
            guard let next else { return }
            if let decoded = Self.decode(next.1) { deliver(next.0, decoded.0, decoded.1) }
        }
    }

    private static func decode(_ payload: String) -> (String, Frame)? {
        guard let object = try? JSONSerialization.jsonObject(with: Data(payload.utf8)) as? [String: Any],
              let user = object["user"] as? String,
              let text = object["jpeg"] as? String,
              let data = Data(base64Encoded: text),
              let image = UIImage(data: data) else { return nil }
        return (user, Frame(image: image.preparingForDisplay() ?? image))
    }
}
