import AVKit
import SwiftUI

struct ServerScreen: View {
    @EnvironmentObject var model: TvModel
    let row: ServerRow

    var body: some View {
        HStack(alignment: .top, spacing: 48) {
            ChannelList(row: row)
                .frame(width: 520)
                .frame(maxHeight: .infinity, alignment: .top)
                .focusSection()
            ChannelPane()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .focusSection()
        }
        .background(HomeSky().ignoresSafeArea())
        .overlay {
            if model.openServer?.id != row.id { ProgressView() }
        }
        .navigationDestination(isPresented: Binding(get: { model.room != nil }, set: { if !$0 { model.room = nil } })) {
            RoomScreen(theater: model.theater)
        }
        .navigationDestination(item: $model.dmWanted) { thread in
            DmScreen(thread: thread)
        }
        .toolbar(.hidden, for: .navigationBar)
        .safetyFlow(.server)
        .task(id: row.id) {
            await model.arrive(at: row.id)
        }
        .onDisappear {
            if model.room == nil, model.dmWanted == nil { model.leaveServer() }
        }
    }
}

struct ChannelList: View {
    @EnvironmentObject var model: TvModel
    let row: ServerRow

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            Button {
                model.showingPeople.toggle()
            } label: {
                HStack(spacing: 20) {
                    LetterTile(id: row.id, name: model.openServer?.name ?? row.name, size: 80, icon: model.openServer?.icon ?? row.icon)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(model.openServer?.name ?? row.name).font(.system(size: 40, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
                        if let server = model.openServer {
                            Text(model.showingPeople ? "\(server.online) online" : "\(server.online) online · See everyone").font(.system(size: 26)).foregroundStyle(Tone.muted).lineLimit(1)
                        }
                    }
                }
            }
            .buttonStyle(RowStyle())
            .disabled(model.openServer == nil)
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(model.openServer?.groups ?? []) { group in
                        if !group.name.isEmpty {
                            Text(group.name).font(.system(size: 26, weight: .semibold)).foregroundStyle(Tone.muted).padding(.horizontal, 24).padding(.top, 12)
                        }
                        ForEach(group.channels) { channel in
                            Button {
                                if channel.isVoice {
                                    model.room = channel.id
                                } else {
                                    Task { await model.open(channel: channel) }
                                }
                            } label: {
                                ChannelLabel(channel: channel, here: model.listening?.id == channel.id, emojis: model.openServer?.emojis ?? [])
                            }
                            .buttonStyle(ChannelStyle(picked: (!model.showingPeople && model.openChannel?.id == channel.id) || model.listening?.id == channel.id))
                            if channel.isVoice, !channel.voice_users.isEmpty {
                                VoiceRoster(channel: channel)
                            }
                        }
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
            }
            .scrollClipDisabled()
        }
    }
}

struct ChannelLabel: View {
    let channel: ChannelInfo
    let here: Bool
    var emojis: [EmojiInfo] = []

    var body: some View {
        let run = WatchRun(activity: channel.activity, media: channel.media_watch)
        HStack(spacing: 18) {
            Image(systemName: icon(run)).frame(width: 36)
            NameText(name: channel.name, emojis: emojis).lineLimit(1)
            Spacer(minLength: 8)
            if channel.isVoice {
                Text(count(run)).font(.system(size: 26))
            }
        }
    }

    private func icon(_ run: WatchRun?) -> String {
        if !channel.isVoice { return "number" }
        if let run { return run.listen ? "headphones" : "play.fill" }
        switch channel.activity_channel?["kind"]?.text {
        case "listen": return "headphones"
        case .some: return "film"
        case nil: return "speaker.wave.2"
        }
    }

    private func count(_ run: WatchRun?) -> String {
        let people = channel.voice_users.count
        if here { return "You're here" }
        if people == 0 { return "" }
        if let run { return "\(people) \(run.listen ? "listening" : "watching")" }
        return "\(people) here"
    }
}

struct VoiceRoster: View {
    static let most = 6
    let channel: ChannelInfo

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(zip(channel.voice_user_ids, channel.voice_users).prefix(VoiceRoster.most)), id: \.0) { id, name in
                HStack(spacing: 14) {
                    Face(id: id, name: name, size: 40)
                    Text(name).font(.system(size: 26)).foregroundStyle(Tone.text).lineLimit(1)
                }
            }
            if channel.voice_users.count > VoiceRoster.most {
                Text("and \(channel.voice_users.count - VoiceRoster.most) more").font(.system(size: 24)).foregroundStyle(Tone.muted)
            }
        }
        .padding(.leading, 82)
        .padding(.bottom, 8)
    }
}

struct PersonLabel: View {
    let id: String
    let name: String
    let detail: String
    var lit = false
    var dim = false

    var body: some View {
        HStack(spacing: 22) {
            Face(id: id, name: name, size: 68, lit: lit)
            VStack(alignment: .leading, spacing: 2) {
                Text(name).font(.system(size: 30, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(1)
                if !detail.isEmpty {
                    Text(detail).font(.system(size: 24)).foregroundStyle(lit ? Tone.live : Tone.muted).lineLimit(1)
                }
            }
            Spacer(minLength: 0)
        }
        .opacity(dim ? 0.55 : 1)
        .frame(height: 68)
    }
}

struct PersonRow: View {
    let id: String
    let name: String
    let detail: String
    var lit = false
    var dim = false
    @FocusState private var focused: Bool

    var body: some View {
        PersonLabel(id: id, name: name, detail: detail, lit: lit, dim: dim)
            .padding(14)
            .background(focused ? Tone.raised : Color.clear, in: RoundedRectangle(cornerRadius: 22))
            .focusable()
            .focused($focused)
    }
}

struct MembersPane: View {
    @EnvironmentObject var model: TvModel
    let server: ServerInfo

    struct Part: Identifiable {
        let id: String
        let people: [MemberInfo]
    }

    private var rooms: [String: String] {
        var rooms: [String: String] = [:]
        for channel in server.channels where channel.isVoice {
            for user in channel.voice_user_ids { rooms[user] = channel.name }
        }
        return rooms
    }

    private func parts(_ rooms: [String: String]) -> [Part] {
        let sorted = server.members.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        return [
            Part(id: "In voice", people: sorted.filter { rooms[$0.id] != nil }),
            Part(id: "Online", people: sorted.filter { rooms[$0.id] == nil && $0.online }),
            Part(id: "Offline", people: sorted.filter { rooms[$0.id] == nil && !$0.online }),
        ].filter { !$0.people.isEmpty }
    }

    var body: some View {
        let rooms = rooms
        VStack(alignment: .leading, spacing: 20) {
            Label("People", systemImage: "person.2.fill").font(.system(size: 38, weight: .bold)).foregroundStyle(Tone.header)
            Text("Press someone to message, report or block them").font(.system(size: 26)).foregroundStyle(Tone.muted)
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 8) {
                    ForEach(parts(rooms)) { part in
                        Text("\(part.id) · \(part.people.count)").font(.system(size: 26, weight: .semibold)).foregroundStyle(Tone.muted).padding(.horizontal, 18).padding(.top, 18)
                        LazyVGrid(columns: [GridItem(.flexible(), spacing: 16), GridItem(.flexible(), spacing: 16)], alignment: .leading, spacing: 8) {
                            ForEach(part.people) { person in
                                let dim = rooms[person.id] == nil && !person.online
                                if person.id == model.me || person.bot == true {
                                    PersonRow(id: person.id, name: person.id == model.me ? "\(person.name) (you)" : person.name, detail: words(person, rooms), dim: dim)
                                } else {
                                    Button {
                                        model.ask(about: ReportTarget(user: person.id, name: person.name, serverId: server.id, canMessage: true, place: .server))
                                    } label: {
                                        PersonLabel(id: person.id, name: person.name, detail: words(person, rooms), dim: dim)
                                    }
                                    .buttonStyle(RowStyle())
                                }
                            }
                        }
                    }
                }
                .padding(.bottom, 36)
            }
        }
        .padding(.horizontal, 48)
        .padding(.vertical, 40)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Tone.pane, in: RoundedRectangle(cornerRadius: 28))
    }

    private func words(_ person: MemberInfo, _ rooms: [String: String]) -> String {
        if model.blocked.contains(person.id) { return "Blocked" }
        if let room = rooms[person.id] { return "In \(room)" }
        if let status = person.custom_status, !status.isEmpty { return status }
        switch person.presence {
        case "idle": return "Away"
        case "do_not_disturb": return "Do not disturb"
        default: return ""
        }
    }
}

struct ChannelPane: View {
    @EnvironmentObject var model: TvModel

    var body: some View {
        if model.showingPeople, let server = model.openServer {
            MembersPane(server: server)
        } else if let channel = model.openChannel, channel.holdsMessages {
            MessagesPane(channel: channel)
        } else if model.openServer != nil {
            Text("Pick a channel").font(.system(size: 32)).foregroundStyle(Tone.muted)
        }
    }
}

struct MessagesPane: View {
    @EnvironmentObject var model: TvModel
    let channel: ChannelInfo
    @State private var draft = ""
    @State private var problem: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(spacing: 14) {
                Image(systemName: "number")
                NameText(name: channel.name, emojis: model.openServer?.emojis ?? [], side: 44).lineLimit(1)
            }
            .font(.system(size: 38, weight: .bold)).foregroundStyle(Tone.header)
            if let topic = channel.topic, !topic.isEmpty {
                Text(topic).font(.system(size: 26)).foregroundStyle(Tone.muted).lineLimit(2)
            }
            ScrollViewReader { reader in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        ForEach(model.messages) { message in
                            MessageRow(message: message, me: model.me, target: target(for: message)).id(message.id)
                        }
                    }
                    .padding(.top, 12)
                    .padding(.bottom, 36)
                }
                .defaultScrollAnchor(.bottom)
                .overlay {
                    if model.messages.isEmpty { Text("No messages yet").font(.system(size: 30)).foregroundStyle(Tone.muted) }
                }
                .onChange(of: model.messages.last?.id, initial: true) { _, last in
                    guard let last else { return }
                    reader.scrollTo(last, anchor: .bottom)
                    Task {
                        try? await Task.sleep(for: .milliseconds(400))
                        reader.scrollTo(last, anchor: .bottom)
                    }
                }
            }
            if let problem {
                Text(problem).font(.system(size: 26)).foregroundStyle(Tone.muted)
            }
            if channel.can_send {
                WordsField(prompt: "Write a message", text: $draft) {
                    let words = draft
                    draft = ""
                    Task { problem = await model.say(words) }
                }
            }
        }
        .padding(.horizontal, 48)
        .padding(.vertical, 40)
        .background(Tone.pane, in: RoundedRectangle(cornerRadius: 28))
    }

    private func target(for message: MessageInfo) -> ReportTarget? {
        guard let server = model.openServer else { return nil }
        if server.members.first(where: { $0.id == message.author_id })?.bot == true { return nil }
        return ReportTarget(user: message.author_id, name: message.author_name, serverId: server.id, channelId: channel.id, messageId: message.id, place: .server)
    }
}

struct MessageRow: View {
    @EnvironmentObject var model: TvModel
    let message: MessageInfo
    var me: String?
    var target: ReportTarget?
    @FocusState private var focused: Bool

    private var hidden: Bool { model.blocked.contains(message.author_id) }

    var body: some View {
        if let target, message.author_id != me {
            Button { model.ask(about: target) } label: { face }
                .buttonStyle(MessageStyle())
                .accessibilityHint("Shows Report and Block")
        } else {
            face
                .background(focused ? Tone.raised : Color.clear, in: RoundedRectangle(cornerRadius: 22))
                .focusable()
                .focused($focused)
        }
    }

    @ViewBuilder private var face: some View {
        if hidden {
            HStack(spacing: 24) {
                Image(systemName: "hand.raised.fill").font(.system(size: 30)).foregroundStyle(Tone.muted).frame(width: 68)
                Text("Message from someone you blocked").font(.system(size: 28)).foregroundStyle(Tone.muted)
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        } else {
            full
        }
    }

    private var full: some View {
        HStack(alignment: .top, spacing: 24) {
            Face(id: message.author_id, name: message.author_name, size: 68)
            VStack(alignment: .leading, spacing: 6) {
                HStack(alignment: .firstTextBaseline, spacing: 14) {
                    Text(message.author_name).font(.system(size: 28, weight: .semibold)).foregroundStyle(Tone.header)
                    if let sent = message.sentAt {
                        Text(sent, format: .dateTime.month().day().hour().minute()).font(.system(size: 24)).foregroundStyle(Tone.muted)
                    }
                    if message.edited { Text("edited").font(.system(size: 24)).foregroundStyle(Tone.muted) }
                }
                switch message.body {
                case .text(let text):
                    RichText(content: text)
                case .sealed:
                    Text("This message can't be opened on this Apple TV.").font(.system(size: 30)).foregroundStyle(Tone.muted)
                case .sticker(let sticker):
                    StickerView(sticker: sticker)
                case .picture(let url):
                    LinkedPicture(url: url)
                }
                if let reactions = message.reactions, !reactions.isEmpty {
                    ReactionRow(reactions: reactions, me: me)
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct MessageStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        MessageFace(label: AnyView(configuration.label))
    }
}

private struct MessageFace: View {
    @Environment(\.isFocused) private var focused
    let label: AnyView

    var body: some View {
        label.background(focused ? Tone.raised : Color.clear, in: RoundedRectangle(cornerRadius: 22))
    }
}

struct RoomScreen: View {
    @EnvironmentObject var model: TvModel
    @ObservedObject var theater: Theater
    @State private var plex = false

    var body: some View {
        Group {
            if let server = model.openServer, let channel = server.channels.first(where: { $0.id == model.room }) {
                HStack(alignment: .top, spacing: 56) {
                    RoomMain(server: server, channel: channel) { plex = true }
                        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    RoomPeople(server: server, channel: channel, talking: theater.talking)
                        .frame(width: 480)
                }
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(HomeSky().ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .navigationDestination(isPresented: $plex) {
            PlexScreen(library: model.plex, theater: theater)
        }
        .continuityDevicePicker(isPresented: $model.pickingMic) { device in
            Task { await model.micPicked(device != nil) }
        }
    }
}

struct RoomMain: View {
    @EnvironmentObject var model: TvModel
    @ObservedObject private var names = VideoNames.shared
    let server: ServerInfo
    let channel: ChannelInfo
    let openPlex: () -> Void

    private var here: Bool { model.listening?.id == channel.id }
    private var screen: Bool { here && model.screenOnly }
    private var elsewhere: Bool { !here && model.voiceElsewhere(in: channel) }
    private var run: WatchRun? { WatchRun(activity: channel.activity, media: channel.media_watch) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(server.name).font(.system(size: 28)).foregroundStyle(Tone.muted)
            HStack(spacing: 20) {
                Image(systemName: channel.activity_channel == nil ? "speaker.wave.2.fill" : (channel.activity_channel?["kind"]?.text == "listen" ? "headphones" : "film")).font(.system(size: 44)).foregroundStyle(Tone.accentLit)
                NameText(name: channel.name, emojis: server.emojis ?? [], side: 66).font(.system(size: 60, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
            }
            let streams = server.screens(in: channel) + server.cameras(in: channel)
            if run == nil && streams.isEmpty {
                Text("Nothing is on in this room right now. Start something from Plex below, or wait for someone to start Watch together or share a screen.")
                    .font(.system(size: 30)).foregroundStyle(Tone.muted).frame(maxWidth: 820, alignment: .leading).padding(.top, 44)
            } else {
                Text("On in this room").font(.system(size: 32, weight: .semibold)).foregroundStyle(Tone.muted).padding(.top, 44)
                ScrollView(.horizontal) {
                    HStack(spacing: 40) {
                        if let run {
                            Button {
                                Task {
                                    if !here { await model.listen(to: channel) }
                                    model.theater.enter()
                                }
                            } label: {
                                RoomCard(title: names.title(of: run.source, listen: run.listen), hint: run.listen ? "Press to listen together" : "Press to watch together") {
                                    if run.listen {
                                        LinearGradient(colors: [Tone.orchid, Tone.accent, Color(hex: 0x5EC8F2)], startPoint: .topLeading, endPoint: .bottomTrailing)
                                    } else {
                                        WatchArt(plex: model.plex, run: run)
                                    }
                                }
                            }
                        }
                        ForEach(streams) { watch in
                            Button {
                                Task { await model.watch(watch, in: channel) }
                            } label: {
                                RoomCard(title: watch.feed == .screen ? "\(watch.name)'s screen" : "\(watch.name)'s camera", hint: "Press to watch full screen") {
                                    ZStack {
                                        Tone.raised
                                        Image(systemName: watch.feed == .screen ? "rectangle.on.rectangle" : "video.fill").font(.system(size: 72)).foregroundStyle(Tone.accentLit)
                                    }
                                }
                            }
                        }
                    }
                    .buttonStyle(TileStyle())
                    .padding(.vertical, 24)
                }
                .scrollClipDisabled()
            }
            Spacer(minLength: 24)
            if here {
                HStack(spacing: 16) {
                    Circle().fill(Tone.live).frame(width: 16, height: 16)
                    Text(screen ? "This TV is the screen. Your voice is on your phone or computer." : micWords).font(.system(size: 30)).foregroundStyle(Tone.text)
                }
            } else {
                Text(elsewhere ? "You're in this room on your phone or computer. This TV can be the screen." : "To talk, join this room on your phone or computer. The TV keeps the picture.")
                    .font(.system(size: 30)).foregroundStyle(Tone.muted)
            }
            if let problem = model.micProblem ?? model.voiceProblem {
                Text(problem).font(.system(size: 28)).foregroundStyle(Tone.muted).padding(.top, 8)
            }
            HStack(spacing: 24) {
                Button {
                    Task { here ? await model.stopListening() : await model.listen(to: channel) }
                } label: {
                    if here {
                        Label(screen ? "Stop using this TV" : "Leave", systemImage: "rectangle.portrait.and.arrow.right")
                    } else {
                        Label(elsewhere ? "Use this TV as the screen" : "Listen on this TV", systemImage: elsewhere ? "tv" : "headphones")
                    }
                }
                if run?.listen != true {
                    Button {
                        Task {
                            if !here { await model.listen(to: channel) }
                            if model.listening?.id == channel.id { openPlex() }
                        }
                    } label: {
                        Label(run == nil ? "Watch from Plex" : "Add from Plex", systemImage: "film")
                    }
                }
                if here && !screen {
                    Button {
                        Task {
                            if model.mic == nil {
                                await model.wantMic()
                            } else {
                                await model.setMuted(!model.muted)
                            }
                        }
                    } label: {
                        if model.mic == nil {
                            Label("Talk with iPhone", systemImage: "iphone")
                        } else {
                            Label(model.muted ? "Unmute" : "Mute", systemImage: model.muted ? "mic.slash.fill" : "mic.fill")
                        }
                    }
                }
            }
            .buttonStyle(KeyStyle())
            .padding(.top, 24)
            .frame(height: 124, alignment: .bottom)
        }
    }
}

extension RoomMain {
    var micWords: String {
        guard let mic = model.mic else { return "You're listening. Your mic is off." }
        return model.muted ? "You're muted. \(mic) is your mic." : "People can hear you through \(mic)."
    }
}

struct RoomCard<Art: View>: View {
    let title: String
    let hint: String
    @ViewBuilder let art: () -> Art

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            art()
                .frame(width: 448, height: 226)
                .clipShape(RoundedRectangle(cornerRadius: 20))
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(.system(size: 34, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
                Text(hint).font(.system(size: 26)).foregroundStyle(Tone.muted)
            }
            .padding(.horizontal, 12)
            Spacer(minLength: 0)
        }
        .padding(16)
        .frame(width: 480, height: 348, alignment: .topLeading)
    }
}

struct RoomPeople: View {
    @EnvironmentObject var model: TvModel
    let server: ServerInfo
    let channel: ChannelInfo
    let talking: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(channel.voice_users.isEmpty ? "Nobody is here yet" : "Here now · \(channel.voice_users.count)")
                .font(.system(size: 32, weight: .semibold)).foregroundStyle(Tone.muted).padding(.horizontal, 12).padding(.bottom, 6)
            ForEach(Array(zip(channel.voice_user_ids, channel.voice_users).enumerated()), id: \.element.0) { at, person in
                let speaks = talking.contains(person.0)
                HStack(spacing: 22) {
                    Face(id: person.0, name: person.1, size: 72, lit: speaks)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(person.0 == model.me ? "\(person.1) (you)" : person.1).font(.system(size: 32, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(1)
                        let words = status(person.0, at: at, speaks: speaks)
                        if !words.isEmpty {
                            Text(words).font(.system(size: 26)).foregroundStyle(speaks ? Tone.live : Tone.muted)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .padding(.horizontal, 20)
                .frame(height: 104)
                .background(speaks ? Tone.raised : Color.clear, in: RoundedRectangle(cornerRadius: 24))
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 32)
        .padding(.vertical, 36)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Tone.pane, in: RoundedRectangle(cornerRadius: 28))
    }

    private func status(_ user: String, at: Int, speaks: Bool) -> String {
        if user == model.me {
            if model.listening?.id != channel.id { return model.voiceElsewhere(in: channel) ? "On your phone or computer" : "" }
            return model.screenOnly ? "Voice elsewhere · Apple TV screen" : "On Apple TV"
        }
        if speaks { return "Talking" }
        if server.screen_shares.contains(where: { $0.user == user && $0.channel == channel.id }) { return "Sharing a screen" }
        if at < channel.voice_muted.count, channel.voice_muted[at] { return "Mic off" }
        return ""
    }
}
