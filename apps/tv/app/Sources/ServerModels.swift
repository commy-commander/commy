import Foundation

struct ChannelInfo: Decodable, Identifiable, Equatable {
    let id: String
    let name: String
    let kind: String
    let topic: String?
    let voice_users: [String]
    let voice_user_ids: [String]
    let voice_muted: [Bool]
    let parent: String?
    let position: UInt32
    let can_view: Bool
    let can_send: Bool
    let activity: Json?
    let activity_channel: Json?
    let media_watch: Json?

    var holdsMessages: Bool { kind == "text" || kind == "announcement" }
    var isVoice: Bool { kind == "voice" || kind == "stage" }
}

struct EmojiInfo: Decodable, Equatable {
    let name: String
    let image: String
}

struct ScreenShareInfo: Decodable, Equatable {
    let user: String
    let name: String
    let channel: String
}

struct MemberInfo: Decodable, Equatable, Identifiable {
    let id: String
    let name: String
    let presence: String
    let avatar: String?
    let avatar_provider: String?
    let custom_status: String?
    let bot: Bool?
    let voice_channel: String?
    let voice_screen: Bool?

    var online: Bool { presence == "online" || presence == "idle" || presence == "do_not_disturb" }
}

struct LiveItem: Identifiable, Equatable {
    enum Kind: Equatable {
        case watch(title: String, listen: Bool)
        case screen(name: String)
        case voice
    }

    let server: ServerRow
    let channel: ChannelInfo
    let kind: Kind

    var id: String { channel.id }

    var rank: Int {
        switch kind {
        case .watch: return 0
        case .screen: return 1
        case .voice: return 2
        }
    }
}

struct ServerInfo: Decodable, Equatable {
    let id: String
    let name: String
    let icon: String?
    let emojis: [EmojiInfo]?
    let channels: [ChannelInfo]
    let members: [MemberInfo]
    let afk_channel: String?

    var online: Int { members.filter(\.online).count }

    func name(of user: String) -> String? {
        members.first { $0.id == user }?.name
    }

    func live(for row: ServerRow) -> [LiveItem] {
        channels.filter { $0.isVoice && $0.can_view && !$0.voice_users.isEmpty && !isAfk($0) }.map { channel in
            if let run = WatchRun(activity: channel.activity, media: channel.media_watch) {
                return LiveItem(server: row, channel: channel, kind: .watch(title: run.title, listen: run.listen))
            }
            if let share = screen_shares.first(where: { $0.channel == channel.id }) {
                return LiveItem(server: row, channel: channel, kind: .screen(name: share.name))
            }
            return LiveItem(server: row, channel: channel, kind: .voice)
        }
    }
    let screen_shares: [ScreenShareInfo]
    let cameras: [String]

    func screens(in channel: ChannelInfo) -> [Watch] {
        screen_shares.filter { $0.channel == channel.id }.map { Watch(feed: .screen, user: $0.user, name: $0.name) }
    }

    func cameras(in channel: ChannelInfo) -> [Watch] {
        zip(channel.voice_user_ids, channel.voice_users)
            .filter { cameras.contains($0.0) }
            .map { Watch(feed: .camera, user: $0.0, name: $0.1) }
    }

    struct Group: Identifiable, Equatable {
        let id: String
        let name: String
        let channels: [ChannelInfo]
    }

    func isAfk(_ channel: ChannelInfo) -> Bool {
        channel.id == afk_channel
    }

    var groups: [Group] {
        let shown = channels.filter { $0.can_view && ($0.holdsMessages || $0.isVoice) && !isAfk($0) }
        let categories = channels.filter { $0.kind == "category" }.sorted { $0.position < $1.position }
        let loose = shown.filter { $0.parent == nil }.sorted { $0.position < $1.position }
        var groups = loose.isEmpty ? [] : [Group(id: "", name: "", channels: loose)]
        for category in categories {
            let inside = shown.filter { $0.parent == category.id }.sorted { $0.position < $1.position }
            if !inside.isEmpty { groups.append(Group(id: category.id, name: category.name, channels: inside)) }
        }
        return groups
    }
}

struct MessageInfo: Decodable, Identifiable, Equatable {
    let id: String
    let author_id: String
    let author_name: String
    let content: String
    let created_at: String
    let edited: Bool
    let sealed: Bool
    let reactions: [Reaction]?

    struct Reaction: Decodable, Equatable {
        let emoji: String
        let count: Int
        let users: [String]
    }

    enum Body: Equatable {
        case text(String)
        case sticker(ExpressionText.Token)
        case picture(URL)
        case sealed
    }

    var body: Body {
        if sealed { return .sealed }
        let trimmed = content.trimmingCharacters(in: .whitespacesAndNewlines)
        if let sticker = ExpressionText.sticker(in: trimmed) { return .sticker(sticker) }
        if !trimmed.contains(where: \.isWhitespace), let url = URL(string: trimmed), url.scheme == "https", let host = url.host?.lowercased() {
            let picture = ["gif", "webp", "png", "jpg", "jpeg"].contains(url.pathExtension.lowercased())
            if picture || host == "klipy.com" || host.hasSuffix(".klipy.com") { return .picture(url) }
        }
        return .text(content)
    }

    var sentAt: Date? {
        let precise = ISO8601DateFormatter()
        precise.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return precise.date(from: created_at) ?? ISO8601DateFormatter().date(from: created_at)
    }
}
