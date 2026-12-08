import UIKit
import UIKit.UIGestureRecognizerSubclass

final class PressWatcher: UIGestureRecognizer, UIGestureRecognizerDelegate {
    var seen: (@MainActor (UIPress.PressType?) -> Void)?

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent) {
        seen?(presses.first?.type)
        state = .failed
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        seen?(nil)
        state = .failed
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        true
    }
}

@MainActor
enum Presses {
    private static var watcher: PressWatcher?

    static func watch(_ seen: @escaping @MainActor (UIPress.PressType?) -> Void) {
        guard watcher == nil else { return }
        let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        guard let window = windows.first(where: \.isKeyWindow) ?? windows.first else { return }
        let made = PressWatcher()
        let presses: [UIPress.PressType] = [.select, .menu, .playPause, .upArrow, .downArrow, .leftArrow, .rightArrow]
        made.allowedPressTypes = presses.map { NSNumber(value: $0.rawValue) }
        made.allowedTouchTypes = [NSNumber(value: UITouch.TouchType.indirect.rawValue), NSNumber(value: UITouch.TouchType.direct.rawValue)]
        made.cancelsTouchesInView = false
        made.delaysTouchesBegan = false
        made.delaysTouchesEnded = false
        made.seen = seen
        made.delegate = made
        window.addGestureRecognizer(made)
        watcher = made
    }
}
