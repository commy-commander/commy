import Tauri
import UIKit

class ShareRequest: Decodable {
  let url: String
  let from: ShareSpot?
}

struct ShareSpot: Decodable {
  let x: Double
  let y: Double
  let width: Double
  let height: Double

  var rect: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

struct ShareResult: Encodable {
  let shared: Bool
}

extension AppleSignInPlugin {
  @objc public func shareLink(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(ShareRequest.self)
    guard let link = URL(string: args.url), link.scheme == "https" || link.scheme == "commy" else {
      invoke.reject("That isn't a link Commy can share")
      return
    }
    DispatchQueue.main.async {
      guard let host = AppleSignInPlugin.frontScreen(), !(host is UIActivityViewController) else {
        invoke.reject("The share menu could not open")
        return
      }
      var answered = false
      let mark = self.shareMark(at: args.from, over: host)
      let menu = UIActivityViewController(activityItems: [link], applicationActivities: nil)
      menu.completionWithItemsHandler = { _, completed, _, _ in
        if answered { return }
        answered = true
        mark.removeFromSuperview()
        invoke.resolve(ShareResult(shared: completed))
      }
      if let popover = menu.popoverPresentationController {
        popover.sourceView = mark
        popover.sourceRect = mark.bounds
        popover.permittedArrowDirections = .any
      }
      host.present(menu, animated: true)
    }
  }

  private func shareMark(at spot: ShareSpot?, over host: UIViewController) -> UIView {
    let base: UIView = page ?? host.view
    let mark = UIView(frame: AppleSignInPlugin.markPlace(for: spot, in: base))
    mark.isUserInteractionEnabled = false
    mark.backgroundColor = .clear
    base.addSubview(mark)
    return mark
  }

  private static func markPlace(for spot: ShareSpot?, in base: UIView) -> CGRect {
    let area = base.bounds
    if UIDevice.current.userInterfaceIdiom != .pad {
      let floor = area.maxY - max(base.safeAreaInsets.bottom, 12)
      return CGRect(x: area.minX + 8, y: floor - 1, width: area.width - 16, height: 1)
    }
    let key = spot.map { $0.rect.intersection(area) } ?? .null
    return key.isEmpty ? CGRect(x: area.midX - 1, y: area.midY - 1, width: 2, height: 2) : key
  }

  private static func frontScreen() -> UIViewController? {
    let windows = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap { $0.windows }
    var front = (windows.first { $0.isKeyWindow } ?? windows.first)?.rootViewController
    while let shown = front?.presentedViewController, !shown.isBeingDismissed {
      front = shown
    }
    return front
  }
}
