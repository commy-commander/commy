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
        .background(Tone.night.ignoresSafeArea())
        .overlay {
            if model.openServer?.id != row.id { ProgressView() }
        }
        .navigationDestination(isPresented: Binding(get: { model.room != nil }, set: { if !$0 { model.room = nil } })) {
            RoomScreen(theater: model.theater)
        }
        .toolbar(.hidden, for: .navigationBar)
        .task(id: row.id) {
            await model.arrive(at: row.id)
        }
        .onDisappear {
            if model.room == nil { model.leaveServer() }
        }
    }
}

struct ChannelList: View {
    @EnvironmentObject var model: TvModel
    let row: ServerRow

    var body: some View {
        VStack(alignment: .leading, spacing: 28) {
            HStack(spacing: 20) {
                LetterTile(id: row.id, name: model.openServer?.name ?? row.name, size: 80)
                VStack(alignment: .leading, spacing: 2) {
                    Text(model.openServer?.name ?? row.name).font(.system(size: 40, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
                    if let server = model.openServer {
                        Text("\(server.online) online").font(.system(size: 26)).foregroundStyle(Tone.muted)
                    }
                }
            }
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
                                ChannelLabel(channel: channel, here: model.listening?.id == channel.id)
                            }
                            .buttonStyle(ChannelStyle(picked: model.openChannel?.id == channel.id || model.listening?.id == channel.id))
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

    var body: some View {
        let run = WatchRun(activity: channel.activity, media: channel.media_watch)
        HStack(spacing: 18) {
            Image(systemName: icon(run)).frame(width: 36)
            Text(channel.name).lineLimit(1)
            Spacer(minLength: 8)
            if channel.isVoice {
                Text(count(run)).font(.system(size: 26))
            }
        }
    }

    private func icon(_ run: WatchRun?) -> String {
        if !channel.isVoice { return "number" }
        if let run { return run.listen ? "headphones" : "play.fill" }
        return "speaker.wave.2"
    }

    private func count(_ run: WatchRun?) -> String {
        let people = channel.voice_users.count
        if here { return "You're here" }
        if people == 0 { return "" }
        if let run { return "\(people) \(run.listen ? "listening" : "watching")" }
        return "\(people) here"
    }
}

struct ChannelPane: View {
    @EnvironmentObject var model: TvModel

    var body: some View {
        if let channel = model.openChannel, channel.holdsMessages {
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
            Label(channel.name, systemImage: "number").font(.system(size: 38, weight: .bold)).foregroundStyle(Tone.header)
            if let topic = channel.topic, !topic.isEmpty {
                Text(topic).font(.system(size: 26)).foregroundStyle(Tone.muted).lineLimit(2)
            }
            ScrollViewReader { reader in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(model.messages) { message in
                            MessageRow(message: message, me: model.me).id(message.id)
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
                    if let last { reader.scrollTo(last, anchor: .bottom) }
                }
            }
            if let problem {
                Text(problem).font(.system(size: 26)).foregroundStyle(Tone.muted)
            }
            if channel.can_send {
                TextField("Write a message", text: $draft)
                    .onSubmit {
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
}

struct MessageRow: View {
    let message: MessageInfo
    var me: String?
    @FocusState private var focused: Bool

    var body: some View {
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
                    AsyncImage(url: url, transaction: Transaction(animation: nil)) { phase in
                        if let image = phase.image {
                            image.resizable().scaledToFit().clipShape(RoundedRectangle(cornerRadius: 20))
                                .frame(maxWidth: 560, maxHeight: 320, alignment: .leading)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        } else {
                            Label("GIF", systemImage: "photo").font(.system(size: 30)).foregroundStyle(Tone.muted)
                        }
                    }
                }
                if let reactions = message.reactions, !reactions.isEmpty {
                    ReactionRow(reactions: reactions, me: me)
                }
            }
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(focused ? Tone.raised : Color.clear, in: RoundedRectangle(cornerRadius: 22))
        .focusable()
        .focused($focused)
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
        .background(Tone.night.ignoresSafeArea())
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
    let server: ServerInfo
    let channel: ChannelInfo
    let openPlex: () -> Void

    private var here: Bool { model.listening?.id == channel.id }
    private var run: WatchRun? { WatchRun(activity: channel.activity, media: channel.media_watch) }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(server.name).font(.system(size: 28)).foregroundStyle(Tone.muted)
            HStack(spacing: 20) {
                Image(systemName: "speaker.wave.2.fill").font(.system(size: 44)).foregroundStyle(Tone.accentLit)
                Text(channel.name).font(.system(size: 60, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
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
                                RoomCard(title: run.title, hint: run.listen ? "Press to listen together" : "Press to watch together") {
                                    if run.listen {
                                        LinearGradient(colors: [Tone.orchid, Tone.accent, Color(hex: 0x5EC8F2)], startPoint: .topLeading, endPoint: .bottomTrailing)
                                    } else {
                                        Dusk()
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
                    Text(micWords).font(.system(size: 30)).foregroundStyle(Tone.text)
                }
            }
            if let problem = model.micProblem ?? model.voiceProblem {
                Text(problem).font(.system(size: 28)).foregroundStyle(Tone.muted).padding(.top, 8)
            }
            HStack(spacing: 24) {
                Button {
                    Task { here ? await model.stopListening() : await model.listen(to: channel) }
                } label: {
                    Label(here ? "Leave" : "Listen", systemImage: here ? "rectangle.portrait.and.arrow.right" : "headphones")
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
                if here {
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
        if user == model.me { return "On Apple TV" }
        if speaks { return "Talking" }
        if server.screen_shares.contains(where: { $0.user == user && $0.channel == channel.id }) { return "Sharing a screen" }
        if at < channel.voice_muted.count, channel.voice_muted[at] { return "Mic off" }
        return ""
    }
}
