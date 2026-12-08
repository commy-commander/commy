import AVFoundation
import SwiftUI
import os

@MainActor
enum Clicks {
    enum Kind: String {
        case select
        case open
        case close
    }

    static let onKey = "sounds.clicks"
    static let pairedWithin = 0.15

    static var on: Bool {
        get { UserDefaults.standard.object(forKey: onKey) as? Bool ?? true }
        set { UserDefaults.standard.set(newValue, forKey: onKey) }
    }

    static var videoOnScreen: @MainActor () -> Bool = { false }

    private static var players: [Kind: AVAudioPlayer] = [:]
    private static var selectedAt = Date.distantPast
    private static let log = Logger(subsystem: "chat.commy.tv", category: "clicks")

    static func play(_ kind: Kind) {
        guard on, !videoOnScreen(), let player = player(for: kind) else { return }
        if kind == .select {
            selectedAt = Date()
        } else if Date().timeIntervalSince(selectedAt) < pairedWithin {
            players[.select]?.stop()
        }
        player.currentTime = 0
        player.play()
    }

    private static func player(for kind: Kind) -> AVAudioPlayer? {
        if let made = players[kind] { return made }
        guard let url = Bundle.main.url(forResource: "click-\(kind.rawValue)", withExtension: "wav") else {
            log.error("no sound file for \(kind.rawValue, privacy: .public)")
            return nil
        }
        do {
            let made = try AVAudioPlayer(contentsOf: url)
            made.prepareToPlay()
            players[kind] = made
            return made
        } catch {
            log.error("sound \(kind.rawValue, privacy: .public) can't play: \(String(describing: error), privacy: .public)")
            return nil
        }
    }
}

extension View {
    func panelClicks(_ open: Bool) -> some View {
        onChange(of: open) { _, now in Clicks.play(now ? .open : .close) }
    }
}
