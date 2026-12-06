import AVFoundation
import SwiftUI

struct PlayerSurface: UIViewRepresentable {
    let player: AVPlayer

    final class Surface: UIView {
        override class var layerClass: AnyClass { AVPlayerLayer.self }
    }

    func makeUIView(context: Context) -> Surface {
        let surface = Surface()
        surface.backgroundColor = .black
        if let layer = surface.layer as? AVPlayerLayer {
            layer.player = player
            layer.videoGravity = .resizeAspect
        }
        return surface
    }

    func updateUIView(_ surface: Surface, context: Context) {}
}

struct TheaterCover: ViewModifier {
    @ObservedObject var theater: Theater

    func body(content: Content) -> some View {
        content.fullScreenCover(isPresented: $theater.open) {
            TheaterScreen(theater: theater)
        }
    }
}

struct TheaterScreen: View {
    enum Key: Hashable {
        case wake
        case play
        case skip
        case upNext
        case more
        case plex
        case close
        case people
    }

    enum PlexUse: Identifiable {
        case browse
        case connect

        var id: Self { self }
    }

    enum Tracks: Identifiable {
        case subtitles
        case audio

        var id: Self { self }
    }

    @ObservedObject var theater: Theater
    @State private var chrome = true
    @State private var pressed = Date()
    @State private var woke = Date.distantPast
    @State private var upNext = false
    @State private var more = false
    @State private var people = false
    @State private var tracks: Tracks?
    @State private var plex: PlexUse?
    @State private var removing: QueuedWatch?
    @FocusState private var focus: Key?

    private var listening: Bool { theater.room?.run.listen ?? false }
    private var playing: Bool { theater.room?.playback.playing ?? false }
    private var hides: Bool { theater.stage == .ready && playing && !listening && !upNext && !people && !more && tracks == nil }
    private var shown: Bool { chrome || !hides }

    var body: some View {
        ZStack {
            backdrop
            centre
            if shown {
                chromeLayer.transition(.opacity)
            } else {
                wake
            }
            if upNext { upNextPanel.transition(.move(edge: .trailing)) }
            if people { peoplePanel.transition(.move(edge: .trailing)) }
        }
        .ignoresSafeArea()
        .animation(.easeInOut(duration: 0.25), value: shown)
        .animation(.easeInOut(duration: 0.25), value: upNext)
        .animation(.easeInOut(duration: 0.25), value: people)
        .onPlayPauseCommand {
            theater.togglePlay()
            press()
        }
        .onChange(of: theater.canControl) { _, now in
            if now, shown, !upNext, !people, !more, tracks == nil, focus != .more { focus = .play }
        }
        .onExitCommand(perform: closesPanel)
        .task(id: "\(pressed.timeIntervalSince1970) \(hides)") {
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled, hides { chrome = false }
        }
        .onChange(of: focus) { _, now in
            if let now, now != .wake { press() }
        }
        .onChange(of: shown) { _, now in
            if now { woke = Date() }
            focus = now ? (theater.canControl ? .play : .upNext) : .wake
        }
        .onChange(of: upNext) { _, now in
            focus = now ? (theater.takesPlex ? .plex : .close) : .upNext
        }
        .onChange(of: people) { _, now in
            focus = now ? .people : .more
        }
        .confirmationDialog("More", isPresented: $more, titleVisibility: .hidden) { moreKeys }
        .confirmationDialog(tracks == .audio ? "Audio" : "Subtitles", isPresented: Binding(get: { tracks != nil }, set: { if !$0 { tracks = nil } })) { trackKeys }
        .confirmationDialog(removing?.label(listen: listening) ?? "", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible) {
            if let item = removing {
                Button("Remove from Up next", role: .destructive) { theater.remove(item) }
            }
            Button("Cancel", role: .cancel) {}
        }
        .fullScreenCover(item: $plex) { use in
            if let model = theater.model {
                PlexScreen(library: model.plex, theater: theater, connectOnly: use == .connect)
                    .environmentObject(model)
                    .environmentObject(model.expressions)
            }
        }
        .onDisappear { theater.close() }
    }

    private var closesPanel: (() -> Void)? {
        if upNext { return { upNext = false } }
        if people { return { people = false } }
        return nil
    }

    private func press() {
        chrome = true
        pressed = Date()
    }

    private func key(_ act: () -> Void) {
        guard Date().timeIntervalSince(woke) > 0.7 else { return }
        act()
    }

    @ViewBuilder private var backdrop: some View {
        if listening {
            RadialGradient(colors: [Color(hex: 0x2A2560), Tone.night], center: UnitPoint(x: 0.3, y: 0.45), startRadius: 0, endRadius: 900)
        } else {
            Color.black
            PlayerSurface(player: theater.player)
        }
    }

    @ViewBuilder private var centre: some View {
        switch theater.stage {
        case .idle:
            if theater.room == nil {
                Text("Waiting for the next one").font(.system(size: 34)).foregroundStyle(Tone.muted)
            } else {
                ProgressView()
            }
        case .loading:
            VStack(spacing: 24) {
                ProgressView()
                Text("Getting it ready").font(.system(size: 30)).foregroundStyle(Tone.muted)
            }
        case .ready:
            if listening { record }
        case .problem(let words):
            note(title: "This one can't play here", words: words)
        case .plexSignIn:
            VStack(spacing: 28) {
                note(title: "Plex isn't connected yet", words: "This one plays from Plex. Connect Plex once and it works on this Apple TV from then on.")
                    .padding(.bottom, -180)
                Button {
                    plex = .connect
                } label: {
                    Label("Connect Plex", systemImage: "qrcode")
                }
                .buttonStyle(KeyStyle())
                .focused($focus, equals: .plex)
            }
            .padding(.bottom, 180)
        case .youtube(let video):
            VStack(spacing: 28) {
                note(title: "This one plays on YouTube", words: "Apple TV can't show YouTube videos inside Commy. You still hear everyone, and the picture comes back with the next video.")
                if let link = URL(string: "youtube://watch?v=\(video)"), UIApplication.shared.canOpenURL(link) {
                    Button {
                        UIApplication.shared.open(link)
                    } label: {
                        Label("Open in YouTube", systemImage: "tv")
                    }
                    .buttonStyle(KeyStyle())
                }
            }
        }
    }

    private func note(title: String, words: String) -> some View {
        VStack(spacing: 18) {
            Text(title).font(.system(size: 56, weight: .bold)).foregroundStyle(Tone.header)
            Text(words).font(.system(size: 32)).foregroundStyle(Tone.text).multilineTextAlignment(.center).frame(maxWidth: 1100)
        }
        .padding(.bottom, 180)
    }

    private var record: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 36).fill(LinearGradient(colors: [Tone.orchid, Tone.accent, Color(hex: 0x5EC8F2)], startPoint: .topLeading, endPoint: .bottomTrailing))
            Circle().fill(Tone.night).frame(width: 240, height: 240)
            Circle().fill(Tone.header).frame(width: 90, height: 90)
        }
        .frame(width: 400, height: 400)
        .shadow(color: .black.opacity(0.5), radius: 40, y: 24)
        .padding(.bottom, 260)
    }

    private var wake: some View {
        Button {
            woke = Date()
            press()
        } label: {
            Color.clear.frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .buttonStyle(BlankStyle())
        .focused($focus, equals: .wake)
        .onMoveCommand { _ in press() }
    }

    private var chromeLayer: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .top) {
                Label(theater.model?.listening?.name ?? "", systemImage: listening ? "headphones" : "play.fill")
                    .font(.system(size: 28, weight: .semibold))
                    .foregroundStyle(Tone.header)
                    .padding(.horizontal, 28)
                    .frame(height: 64)
                    .background(Tone.night.opacity(0.82), in: Capsule())
                Spacer()
                VStack(alignment: .trailing, spacing: 16) {
                    watchersPill
                    if let name = theater.talkingName {
                        HStack(spacing: 14) {
                            Circle().fill(Tone.live).frame(width: 16, height: 16)
                            Text("\(name) is talking").font(.system(size: 28)).foregroundStyle(Tone.header)
                        }
                        .padding(.horizontal, 26)
                        .frame(height: 64)
                        .background(Tone.night.opacity(0.82), in: Capsule())
                    }
                }
            }
            Spacer()
            VStack(alignment: .leading, spacing: 22) {
                VStack(alignment: .leading, spacing: 6) {
                    Text(theater.room?.run.title ?? "").font(.system(size: 64, weight: .bold)).foregroundStyle(.white).lineLimit(1)
                    Text(status).font(.system(size: 32)).foregroundStyle(Tone.text)
                }
                scrubber
                HStack(spacing: 24) {
                    Button {
                        key { theater.togglePlay() }
                    } label: {
                        Label(playing ? "Pause for everyone" : "Play for everyone", systemImage: playing ? "pause.fill" : "play.fill")
                    }
                    .focused($focus, equals: .play)
                    .disabled(!theater.canControl)
                    if theater.canSkip {
                        Button {
                            key { theater.skip() }
                        } label: {
                            Label("Skip", systemImage: "forward.end")
                        }
                        .focused($focus, equals: .skip)
                    }
                    Button {
                        key { upNext = true }
                    } label: {
                        Label(queued == 0 ? "Up next" : "Up next · \(queued)", systemImage: "list.bullet")
                    }
                    .focused($focus, equals: .upNext)
                    Button {
                        key { more = true }
                    } label: {
                        Label("More", systemImage: "ellipsis")
                    }
                    .focused($focus, equals: .more)
                }
                .buttonStyle(KeyStyle())
                .disabled(upNext || people)
                .frame(height: 100)
            }
        }
        .padding(.horizontal, 80)
        .padding(.vertical, 60)
        .background {
            if !listening {
                VStack(spacing: 0) {
                    LinearGradient(colors: [Color(hex: 0x0A0B1C).opacity(0.8), .clear], startPoint: .top, endPoint: .bottom).frame(height: 260)
                    Spacer()
                    LinearGradient(colors: [.clear, Color(hex: 0x0A0B1C).opacity(0.96)], startPoint: .top, endPoint: UnitPoint(x: 0.5, y: 0.7)).frame(height: 560)
                }
            }
        }
        .defaultFocus($focus, .play)
    }

    private var queued: Int { theater.room?.queue.count ?? 0 }

    private var status: String {
        guard let room = theater.room else { return "" }
        if room.playback.held { return "Waiting for someone's picture to catch up" }
        if theater.stage == .ready, !room.playback.playing { return "Paused" }
        if let first = room.queue.first { return "Next: \(first.label(listen: room.run.listen))" }
        return room.run.listen ? "Listen together" : "Watch together"
    }

    private var watchersPill: some View {
        let watchers = theater.watchers
        return HStack(spacing: 16) {
            HStack(spacing: -12) {
                ForEach(watchers.prefix(4)) { watcher in
                    Face(id: watcher.id, name: watcher.name, lit: theater.talking.contains(watcher.id))
                }
            }
            Text("\(watchers.count) \(listening ? "listening" : "watching")").font(.system(size: 28, weight: .semibold)).foregroundStyle(Tone.header)
        }
        .padding(.leading, 10)
        .padding(.trailing, 26)
        .frame(height: 64)
        .background(Tone.night.opacity(0.82), in: Capsule())
    }

    private var scrubber: some View {
        HStack(spacing: 24) {
            Text(clock(theater.time))
            GeometryReader { box in
                let share = theater.length.map { min(1, max(0, theater.time / $0)) } ?? 0
                ZStack(alignment: .leading) {
                    Capsule().fill(Tone.text.opacity(0.28))
                    Capsule().fill(listening ? Tone.orchid : Tone.accentLit).frame(width: box.size.width * share)
                }
            }
            .frame(height: 12)
            Text(theater.length.map(clock) ?? "--:--")
        }
        .font(.system(size: 28, weight: .medium).monospacedDigit())
        .foregroundStyle(Tone.header)
    }

    private func clock(_ seconds: Double) -> String {
        let whole = Int(max(0, seconds))
        let (hours, minutes, rest) = (whole / 3600, (whole % 3600) / 60, whole % 60)
        return hours > 0 ? String(format: "%d:%02d:%02d", hours, minutes, rest) : String(format: "%d:%02d", minutes, rest)
    }

    private var upNextPanel: some View {
        HStack(spacing: 0) {
            Spacer()
            VStack(alignment: .leading, spacing: 12) {
                Text("Up next").font(.system(size: 44, weight: .bold)).foregroundStyle(Tone.header).padding(.horizontal, 14).padding(.bottom, 12)
                if let room = theater.room {
                    queueRow(title: room.run.title, detail: "Playing now", lit: true, source: room.run.source)
                    ScrollView {
                        VStack(alignment: .leading, spacing: 12) {
                            ForEach(room.queue) { item in
                                Button {
                                    if theater.mayRemove(item) { removing = item }
                                } label: {
                                    queueRow(title: item.label(listen: room.run.listen), detail: "Added by \(theater.name(of: item.by))", lit: false, source: item.source)
                                }
                                .buttonStyle(RowStyle())
                            }
                        }
                    }
                    if room.queue.isEmpty {
                        Text(theater.takesPlex ? "Nothing is lined up yet." : "Nothing is lined up. Add more from Commy on a phone or computer.")
                            .font(.system(size: 28)).foregroundStyle(Tone.muted).padding(14)
                    }
                }
                Spacer(minLength: 0)
                HStack(spacing: 20) {
                    if theater.takesPlex {
                        Button {
                            plex = .browse
                        } label: {
                            Label("Add from Plex", systemImage: "plus")
                        }
                        .focused($focus, equals: .plex)
                    }
                    Button {
                        upNext = false
                    } label: {
                        Label("Close", systemImage: "xmark")
                    }
                    .focused($focus, equals: .close)
                }
                .buttonStyle(KeyStyle())
                .padding(.horizontal, 14)
            }
            .padding(.horizontal, 34)
            .padding(.vertical, 60)
            .frame(width: 680)
            .frame(maxHeight: .infinity)
            .background(Tone.pane)
            .focusSection()
        }
    }

    private var peoplePanel: some View {
        let here = theater.model?.listeningNow
        let watching = Set(theater.watchers.map(\.id))
        let everyone = Array(zip(here?.voice_user_ids ?? [], here?.voice_users ?? []))
        return HStack(spacing: 0) {
            Spacer()
            VStack(alignment: .leading, spacing: 12) {
                Text(everyone.isEmpty ? "Who's here" : "Who's here · \(everyone.count)").font(.system(size: 44, weight: .bold)).foregroundStyle(Tone.header).padding(.horizontal, 14).padding(.bottom, 12)
                ScrollView {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(everyone, id: \.0) { id, name in
                            let speaks = theater.talking.contains(id)
                            PersonRow(id: id, name: id == theater.model?.me ? "\(name) (you)" : name, detail: speaks ? "Talking" : (watching.contains(id) ? (listening ? "Listening" : "Watching") : "In the room"), lit: speaks)
                        }
                    }
                }
                if everyone.isEmpty {
                    Text("Nobody else is in this room right now.").font(.system(size: 28)).foregroundStyle(Tone.muted).padding(14)
                }
                Spacer(minLength: 0)
                Button {
                    people = false
                } label: {
                    Label("Close", systemImage: "xmark")
                }
                .focused($focus, equals: .people)
                .buttonStyle(KeyStyle())
                .padding(.horizontal, 14)
            }
            .padding(.horizontal, 34)
            .padding(.vertical, 60)
            .frame(width: 680)
            .frame(maxHeight: .infinity)
            .background(Tone.pane)
            .focusSection()
        }
    }

    private func queueRow(title: String, detail: String, lit: Bool, source: WatchSource) -> some View {
        HStack(spacing: 20) {
            Group {
                if let model = theater.model {
                    QueueArt(plex: model.plex, source: source, lit: lit, listening: listening)
                } else {
                    Tone.raised
                }
            }
            .frame(width: 156, height: 88)
            .clipShape(RoundedRectangle(cornerRadius: 16))
            VStack(alignment: .leading, spacing: 4) {
                Text(detail).font(.system(size: 24, weight: lit ? .semibold : .regular)).foregroundStyle(lit ? Tone.accentLit : Tone.muted)
                Text(title).font(.system(size: 30, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(2)
            }
        }
        .padding(lit ? 14 : 0)
    }

    @ViewBuilder private var moreKeys: some View {
        if theater.canControl {
            Button("Back 30 seconds for everyone") { theater.move(by: -30) }
            Button("Forward 30 seconds for everyone") { theater.move(by: 30) }
            Button("Start over for everyone") { theater.startOver() }
        }
        Button("Who's here") {
            Task {
                try? await Task.sleep(for: .milliseconds(450))
                people = true
            }
        }
        if !theater.subtitles.isEmpty { Button("Subtitles") { later(.subtitles) } }
        if theater.audio.count > 1 { Button("Audio") { later(.audio) } }
        if let model = theater.model, model.mic != nil {
            Button(model.muted ? "Unmute my mic" : "Mute my mic") { Task { await model.setMuted(!model.muted) } }
        }
        if theater.mine { Button("Stop for everyone", role: .destructive) { theater.stopForEveryone() } }
        Button("Back to the room") { theater.open = false }
        Button("Cancel", role: .cancel) {}
    }

    private func later(_ which: Tracks) {
        Task {
            try? await Task.sleep(for: .milliseconds(450))
            tracks = which
        }
    }

    @ViewBuilder private var trackKeys: some View {
        if tracks == .audio {
            ForEach(theater.audio) { track in
                Button(track.picked ? "\(track.label) (on now)" : track.label) { theater.pick(audio: track.id) }
            }
        } else {
            Button(theater.subtitles.contains(where: \.picked) ? "Off" : "Off (on now)") { theater.pick(subtitle: 0) }
            ForEach(theater.subtitles) { track in
                Button(track.picked ? "\(track.label) (on now)" : track.label) { theater.pick(subtitle: track.id) }
            }
        }
        Button("Cancel", role: .cancel) {}
    }
}

struct QueueArt: View {
    @ObservedObject var plex: PlexLibrary
    let source: WatchSource
    let lit: Bool
    let listening: Bool
    @State private var picture: URL?

    var body: some View {
        ZStack {
            Rectangle().fill(lit ? AnyShapeStyle(Tone.mainKey) : AnyShapeStyle(Tone.raised))
            Image(systemName: listening ? "music.note" : "play.fill").font(.system(size: 32)).foregroundStyle(lit ? Color.white : Tone.muted)
            if let picture {
                AsyncImage(url: picture, transaction: Transaction(animation: nil)) { phase in
                    if let image = phase.image { image.resizable().scaledToFill() }
                }
            }
        }
        .task(id: "\(source.title(listen: false)) \(plex.link == .linked)") { picture = await plex.picture(of: source) }
    }
}
