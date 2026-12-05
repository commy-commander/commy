import SwiftUI
import os

enum ExpressionText {
    static let reference = "[A-Za-z0-9]{1,128}@[A-Za-z0-9]{1,128}"
    static let emojiToken = try! NSRegularExpression(pattern: "<:([a-z0-9_]{2,32}):(\(reference))>")
    static let stickerToken = try! NSRegularExpression(pattern: "^<sticker:([a-z0-9_]{2,32}):(\(reference))>$")

    enum Piece: Equatable {
        case words(String)
        case emoji(name: String, ref: String)
    }

    struct Token: Equatable {
        let name: String
        let ref: String
    }

    static func sticker(in content: String) -> Token? {
        token(stickerToken, in: content.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    static func emoji(in content: String) -> Token? {
        let trimmed = content.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let found = token(emojiToken, in: trimmed), "<:\(found.name):\(found.ref)>" == trimmed else { return nil }
        return found
    }

    private static func token(_ pattern: NSRegularExpression, in text: String) -> Token? {
        let whole = NSRange(text.startIndex..., in: text)
        guard let match = pattern.firstMatch(in: text, range: whole), let name = Range(match.range(at: 1), in: text), let ref = Range(match.range(at: 2), in: text) else { return nil }
        return Token(name: String(text[name]), ref: String(text[ref]))
    }

    static func pieces(of content: String) -> [Piece] {
        var pieces: [Piece] = []
        var from = content.startIndex
        for match in emojiToken.matches(in: content, range: NSRange(content.startIndex..., in: content)) {
            guard let all = Range(match.range, in: content), let name = Range(match.range(at: 1), in: content), let ref = Range(match.range(at: 2), in: content) else { continue }
            if from < all.lowerBound { pieces.append(.words(String(content[from..<all.lowerBound]))) }
            pieces.append(.emoji(name: String(content[name]), ref: String(content[ref])))
            from = all.upperBound
        }
        if from < content.endIndex { pieces.append(.words(String(content[from...]))) }
        return pieces
    }

    static func onlyEmoji(_ pieces: [Piece]) -> Bool {
        var emoji = 0
        for piece in pieces {
            switch piece {
            case .emoji: emoji += 1
            case .words(let text): if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return false }
            }
        }
        return emoji > 0 && emoji <= 6
    }
}

@MainActor
final class Expressions: ObservableObject {
    static let kept = 300

    @Published private(set) var pictures: [String: UIImage] = [:]

    weak var model: TvModel?
    private let log = Logger(subsystem: "chat.commy.tv", category: "pictures")
    private var asked: Set<String> = []

    func want(_ ref: String) {
        guard pictures[ref] == nil, !asked.contains(ref), let model else { return }
        asked.insert(ref)
        Task {
            do {
                let reply = try await model.send("fetch_expression", ["blob": ref])
                guard let data = PictureData.bytes(fromReply: reply), let picture = PictureData.picture(from: data, side: 320) else {
                    log.error("a picture could not be read")
                    return
                }
                if pictures.count >= Expressions.kept { pictures.removeAll() }
                pictures[ref] = picture
            } catch {
                log.error("no picture: \(String(describing: error), privacy: .public)")
                try? await Task.sleep(for: .seconds(15))
                asked.remove(ref)
            }
        }
    }

    func inline(_ ref: String, side: CGFloat) -> UIImage? {
        guard let picture = pictures[ref], picture.size.width > 0, picture.size.height > 0 else { return nil }
        let scale = min(side / picture.size.width, side / picture.size.height)
        let size = CGSize(width: picture.size.width * scale, height: picture.size.height * scale)
        return UIGraphicsImageRenderer(size: size).image { _ in picture.draw(in: CGRect(origin: .zero, size: size)) }
    }
}

struct RichText: View {
    @EnvironmentObject var expressions: Expressions
    let content: String
    var size: CGFloat = 34

    var body: some View {
        let pieces = ExpressionText.pieces(of: content)
        let side = ExpressionText.onlyEmoji(pieces) ? size * 2.4 : size * 1.25
        pieces.reduce(Text("")) { (text: Text, piece: ExpressionText.Piece) -> Text in
            switch piece {
            case .words(let words):
                return text + Text(words)
            case .emoji(let name, let ref):
                if let picture = expressions.inline(ref, side: side) {
                    return text + Text(Image(uiImage: picture)).baselineOffset(-side * 0.2)
                }
                return text + Text(":\(name):").foregroundColor(Tone.muted)
            }
        }
        .font(.system(size: size))
        .foregroundStyle(Tone.text)
        .task(id: content) {
            for case .emoji(_, let ref) in pieces { expressions.want(ref) }
        }
    }
}

struct NameText: View {
    static let lead = try! NSRegularExpression(pattern: "^:([a-z0-9_]{2,32}):[-_ ]?")

    @EnvironmentObject var expressions: Expressions
    let name: String
    var emojis: [EmojiInfo] = []
    var side: CGFloat = 40

    private var parts: (ref: String, rest: String)? {
        guard !emojis.isEmpty,
              let match = NameText.lead.firstMatch(in: name, range: NSRange(name.startIndex..., in: name)),
              let all = Range(match.range, in: name), let word = Range(match.range(at: 1), in: name),
              let emoji = emojis.first(where: { $0.name == name[word] }) else { return nil }
        return (emoji.image, String(name[all.upperBound...]))
    }

    var body: some View {
        let parts = parts
        Group {
            if let parts, let picture = expressions.inline(parts.ref, side: side) {
                Text(Image(uiImage: picture)).baselineOffset(-side * 0.2) + Text(" " + parts.rest)
            } else {
                Text(parts?.rest ?? name)
            }
        }
        .task(id: parts?.ref) {
            if let parts { expressions.want(parts.ref) }
        }
    }
}

struct StickerView: View {
    @EnvironmentObject var expressions: Expressions
    let sticker: ExpressionText.Token

    var body: some View {
        Group {
            if let picture = expressions.pictures[sticker.ref] {
                FittedPicture(picture: picture)
            } else {
                Label("Sticker: \(sticker.name.replacingOccurrences(of: "_", with: " "))", systemImage: "face.smiling").font(.system(size: 30)).foregroundStyle(Tone.muted)
            }
        }
        .frame(width: 260, height: 260, alignment: .leading)
        .task(id: sticker.ref) { expressions.want(sticker.ref) }
    }
}

struct ReactionRow: View {
    @EnvironmentObject var expressions: Expressions
    let reactions: [MessageInfo.Reaction]
    let me: String?

    var body: some View {
        HStack(spacing: 12) {
            ForEach(reactions.prefix(8), id: \.emoji) { reaction in
                HStack(spacing: 10) {
                    if let token = ExpressionText.emoji(in: reaction.emoji) {
                        if let picture = expressions.inline(token.ref, side: 38) {
                            Image(uiImage: picture)
                        } else {
                            Text(":\(token.name):").font(.system(size: 24)).foregroundStyle(Tone.muted)
                        }
                    } else {
                        Text(reaction.emoji).font(.system(size: 30))
                    }
                    Text("\(reaction.count)").font(.system(size: 26, weight: .semibold)).foregroundStyle(Tone.header)
                }
                .padding(.horizontal, 16)
                .frame(height: 52)
                .background(reaction.users.contains(me ?? "") ? Tone.active : Tone.section, in: Capsule())
                .task(id: reaction.emoji) {
                    if let token = ExpressionText.emoji(in: reaction.emoji) { expressions.want(token.ref) }
                }
            }
        }
        .padding(.top, 6)
    }
}
