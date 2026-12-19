import SwiftUI

extension Color {
    init(hex: UInt32) {
        self.init(red: Double((hex >> 16) & 0xFF) / 255, green: Double((hex >> 8) & 0xFF) / 255, blue: Double(hex & 0xFF) / 255)
    }
}

enum Tone {
    static let night = Color(hex: 0x121526)
    static let sky = Color(hex: 0x0B0E24)
    static let pane = Color(hex: 0x161A2E)
    static let section = Color(hex: 0x1A2042)
    static let raised = Color(hex: 0x252C55)
    static let active = Color(hex: 0x343D70)
    static let header = Color(hex: 0xF1F2FF)
    static let text = Color(hex: 0xD6D9F0)
    static let muted = Color(hex: 0xA5ABCC)
    static let dim = Color(hex: 0x5A6185)
    static let accent = Color(hex: 0x6273F8)
    static let accentLit = Color(hex: 0x8F9CFF)
    static let accentStrong = Color(hex: 0x5262EC)
    static let orchid = Color(hex: 0xB48CFF)
    static let live = Color(hex: 0x62D6A0)
    static let mainKey = LinearGradient(colors: [Color(hex: 0x5565EF), Color(hex: 0x4A59D6)], startPoint: .top, endPoint: .bottom)
    static let faces: [(fill: Color, ink: Color)] = [
        (Color(hex: 0x5EC8F2), Color(hex: 0x0D2A3A)),
        (Color(hex: 0x5262EC), .white),
        (Color(hex: 0xFF8F7A), Color(hex: 0x40160E)),
        (Color(hex: 0xB48CFF), Color(hex: 0x1B1440)),
        (Color(hex: 0x62D6A0), Color(hex: 0x0E3323)),
    ]
}

struct Face: View {
    let id: String
    let name: String
    var size: CGFloat = 48
    var lit = false
    @ObservedObject var faces = Faces.shared

    var body: some View {
        let look = Tone.faces[Int(id.unicodeScalars.reduce(UInt32(0)) { ($0 &* 31) &+ $1.value } % UInt32(Tone.faces.count))]
        Group {
            switch faces.look(id) {
            case .picture(let picture):
                RoundPicture(picture: picture).frame(width: size, height: size).clipShape(Circle())
            case .emoji(let emoji):
                Text(emoji).font(.system(size: size * 0.56)).frame(width: size, height: size).background(look.fill.opacity(0.35), in: Circle())
            case nil:
                Image(GeneratedFace.asset(for: id))
                    .resizable()
                    .interpolation(.high)
                    .scaledToFill()
                    .frame(width: size, height: size)
                    .clipShape(Circle())
                    .accessibilityLabel(name)
            }
        }
        .overlay { if lit { Circle().stroke(Tone.live.opacity(0.6), lineWidth: size * 0.1).padding(-size * 0.08) } }
        .task(id: faces.known[id]) { faces.want(id) }
    }
}

enum GeneratedFace {
    static let names = ["fox", "owl", "finch", "visor", "moon", "frog", "cat", "bear", "rabbit", "planet"]

    static func hash(_ id: String) -> UInt32 {
        var hash: UInt32 = 2166136261
        for character in id {
            hash ^= UInt32(String(character).utf16.first ?? 0)
            hash = hash &* 16777619
        }
        return hash
    }

    static func asset(for id: String) -> String {
        "Face-" + names[Int(hash(id) & 65535) % names.count]
    }
}

struct KeyFace: View {
    @Environment(\.isFocused) private var focused
    @Environment(\.isEnabled) private var enabled
    let label: AnyView

    var body: some View {
        label
            .font(.system(size: 32, weight: .semibold))
            .foregroundStyle(focused ? Color.white : Tone.header)
            .padding(.horizontal, 40)
            .frame(height: 88)
            .background {
                if focused { Capsule().fill(Tone.mainKey) } else { Capsule().fill(Tone.raised.opacity(0.92)) }
            }
            .opacity(enabled ? 1 : 0.45)
            .scaleEffect(focused ? 1.05 : 1)
            .shadow(color: .black.opacity(focused ? 0.45 : 0), radius: 20, y: 12)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct KeyStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        KeyFace(label: AnyView(configuration.label))
    }
}

struct BlankStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
    }
}

struct RowFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView

    var body: some View {
        label
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(focused ? Tone.active : Color.clear, in: RoundedRectangle(cornerRadius: 22))
    }
}

struct RowStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        RowFace(label: AnyView(configuration.label))
    }
}

struct TileFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView

    var body: some View {
        label
            .background(focused ? Tone.active : Tone.section, in: RoundedRectangle(cornerRadius: 28))
            .scaleEffect(focused ? 1.04 : 1)
            .shadow(color: .black.opacity(focused ? 0.5 : 0), radius: 28, y: 18)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct TileStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        TileFace(label: AnyView(configuration.label))
    }
}

struct ChannelFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView
    let picked: Bool

    var body: some View {
        label
            .font(.system(size: 32, weight: focused ? .semibold : .medium))
            .foregroundStyle(focused ? Color.white : (picked ? Tone.header : Tone.text))
            .padding(.horizontal, 28)
            .frame(height: 76)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                if focused { Capsule().fill(Tone.mainKey) } else if picked { Capsule().fill(Tone.section) }
            }
            .scaleEffect(focused ? 1.03 : 1)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct ChannelStyle: ButtonStyle {
    let picked: Bool

    func makeBody(configuration: Configuration) -> some View {
        ChannelFace(label: AnyView(configuration.label), picked: picked)
    }
}

struct LetterTile: View {
    let id: String
    let name: String
    var size: CGFloat = 88
    var icon: String?
    @ObservedObject var faces = Faces.shared

    var body: some View {
        let look = Tone.faces[Int(id.unicodeScalars.reduce(UInt32(0)) { ($0 &* 31) &+ $1.value } % UInt32(Tone.faces.count))]
        Group {
            if let picture = faces.icon(icon) {
                RoundPicture(picture: picture).frame(width: size, height: size).clipShape(RoundedRectangle(cornerRadius: size * 0.3))
            } else {
                Text(String(name.prefix(1)).uppercased())
                    .font(.system(size: size * 0.48, weight: .bold))
                    .foregroundStyle(look.ink)
                    .frame(width: size, height: size)
                    .background(look.fill, in: RoundedRectangle(cornerRadius: size * 0.3))
            }
        }
        .task(id: icon) { faces.want(icon: icon) }
    }
}

struct WordsField: View {
    let prompt: String
    @Binding var text: String
    let submit: () -> Void
    @FocusState private var focused: Bool

    var body: some View {
        TextField("", text: $text, prompt: Text(prompt).foregroundStyle(focused ? Tone.dim : Tone.text))
            .textFieldStyle(.plain)
            .focused($focused)
            .font(.system(size: 30))
            .foregroundStyle(focused ? Tone.night : Tone.header)
            .tint(Tone.accent)
            .frame(height: 80)
            .scaleEffect(focused ? 1.02 : 1)
            .animation(.easeOut(duration: 0.15), value: focused)
            .onSubmit(submit)
    }
}

struct Dusk: View {
    var body: some View {
        GeometryReader { box in
            ZStack {
                LinearGradient(colors: [Color(hex: 0x2B2F6E), Color(hex: 0x6A4F9C), Color(hex: 0xE58A7A), Color(hex: 0xF3C08A)], startPoint: .top, endPoint: .bottom)
                Circle().fill(Color(hex: 0xFFE2B0)).frame(width: box.size.height * 0.36).position(x: box.size.width * 0.68, y: box.size.height * 0.6)
                Ellipse().fill(Color(hex: 0x171A38)).frame(width: box.size.width * 1.1, height: box.size.height * 0.7).position(x: box.size.width * 0.3, y: box.size.height * 1.08)
                Ellipse().fill(Color(hex: 0x0F1126)).frame(width: box.size.width * 1.0, height: box.size.height * 0.5).position(x: box.size.width * 0.8, y: box.size.height * 1.08)
            }
        }
    }
}

struct PillFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView

    var body: some View {
        label
            .foregroundStyle(focused ? Color.white : Tone.header)
            .background {
                if focused { Capsule().fill(Tone.mainKey) } else { Capsule().fill(Tone.section) }
            }
            .scaleEffect(focused ? 1.05 : 1)
            .animation(.easeOut(duration: 0.15), value: focused)
    }
}

struct PillStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        PillFace(label: AnyView(configuration.label))
    }
}
