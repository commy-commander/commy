import CoreImage.CIFilterBuiltins
import SwiftUI

struct RootView: View {
    @EnvironmentObject var model: TvModel

    var body: some View {
        switch model.stage {
        case .starting:
            ProgressView()
        case .signedOut(let problem):
            SignedOutView(problem: problem)
        case .showingCode(let code):
            CodeView(code: code)
        case .opening(let what):
            VStack(spacing: 32) {
                ProgressView()
                Text(what).font(.title2)
            }
        case .ready:
            ServersView()
        }
    }
}

struct SignedOutView: View {
    @EnvironmentObject var model: TvModel
    let problem: String?

    var body: some View {
        VStack(spacing: 40) {
            Image("CommyStar").resizable().scaledToFit().frame(width: 180, height: 180).accessibilityHidden(true)
            Text("Commy").font(.system(size: 96, weight: .bold))
            if let problem { Text(problem).foregroundStyle(.secondary) }
            Button("Sign in") { model.beginSignIn() }
        }
    }
}

struct CodeView: View {
    let code: SignInCode

    var body: some View {
        HStack(spacing: 80) {
            if let qr = qrImage(code.approvalAddress) {
                Image(uiImage: qr).interpolation(.none).resizable().frame(width: 360, height: 360)
            }
            VStack(alignment: .leading, spacing: 24) {
                Text("Sign in with your phone").font(.title)
                Text("Scan the code, or go to").foregroundStyle(.secondary)
                Text(code.approvalAddress).font(.headline)
                Text(code.userCode).font(.system(size: 72, weight: .bold, design: .monospaced))
            }
        }
    }

    private func qrImage(_ text: String) -> UIImage? {
        let filter = CIFilter.qrCodeGenerator()
        filter.message = Data(text.utf8)
        guard let output = filter.outputImage, let image = CIContext().createCGImage(output, from: output.extent) else { return nil }
        return UIImage(cgImage: image)
    }
}

enum HomeCard {
    static let width: CGFloat = 480
    static let height: CGFloat = 176
    static let picture: CGFloat = 104
}

struct HomeSky: View {
    var body: some View {
        ZStack {
            Tone.sky
            Image("Stars-a").resizable(resizingMode: .tile)
            Image("Stars-b").resizable(resizingMode: .tile).scaleEffect(x: -1, y: 1)
            RadialGradient(colors: [Color(hex: 0x7686FF).opacity(0.22), Color(hex: 0x5466F0).opacity(0.08), .clear], center: UnitPoint(x: 0.88, y: -0.14), startRadius: 0, endRadius: 1400)
            RadialGradient(colors: [Tone.accent.opacity(0.18), Tone.accent.opacity(0.05), .clear], center: UnitPoint(x: -0.12, y: 1.12), startRadius: 0, endRadius: 1300)
        }
        .allowsHitTesting(false)
    }
}

struct ServersView: View {
    @EnvironmentObject var model: TvModel
    @State private var path: [ServerRow] = []
    @State private var account = false
    @State private var clicks = Clicks.on
    @State private var dm: DmThread?

    var body: some View {
        NavigationStack(path: $path) {
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    header
                    if !model.live.isEmpty {
                        heading("Happening now").padding(.top, 44)
                        ScrollView(.horizontal) {
                            HStack(spacing: 40) {
                                ForEach(model.live) { item in
                                    Button {
                                        model.pendingChannel = item.channel.id
                                        path = [item.server]
                                    } label: {
                                        LiveCard(item: item, plex: model.plex, here: model.listening?.id == item.channel.id)
                                    }
                                    .buttonStyle(TileStyle())
                                }
                            }
                            .padding(.vertical, 24)
                        }
                        .scrollClipDisabled()
                        .focusSection()
                    }
                    heading("Your servers").padding(.top, model.live.isEmpty ? 44 : 24)
                    if model.servers.isEmpty {
                        Text("No servers yet. Join one from Commy on your phone or computer.")
                            .font(.system(size: 30)).foregroundStyle(Tone.muted).padding(.top, 24)
                    }
                    ScrollView(.horizontal) {
                        HStack(spacing: 40) {
                            ForEach(model.servers) { server in
                                NavigationLink(value: server) {
                                    HStack(spacing: 24) {
                                        LetterTile(id: server.id, name: server.name, size: HomeCard.picture, icon: server.icon)
                                        VStack(alignment: .leading, spacing: 6) {
                                            Text(server.name).font(.system(size: 32, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(2)
                                            Text(server.member_count == 1 ? "1 member" : "\(server.member_count) members").font(.system(size: 26)).foregroundStyle(Tone.muted)
                                        }
                                        Spacer(minLength: 0)
                                    }
                                    .padding(28)
                                    .frame(width: HomeCard.width, height: HomeCard.height, alignment: .leading)
                                }
                                .buttonStyle(TileStyle())
                            }
                        }
                        .padding(.vertical, 24)
                    }
                    .scrollClipDisabled()
                    .focusSection()
                    if !model.dmThreads.isEmpty {
                        heading("Direct messages").padding(.top, 24)
                        ScrollView(.horizontal) {
                            HStack(spacing: 40) {
                                ForEach(model.dmThreads) { thread in
                                    Button {
                                        dm = thread
                                    } label: {
                                        DmTile(thread: thread)
                                    }
                                    .buttonStyle(TileStyle())
                                }
                            }
                            .padding(.vertical, 24)
                        }
                        .scrollClipDisabled()
                        .focusSection()
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollClipDisabled()
            .background(HomeSky().ignoresSafeArea())
            .navigationDestination(for: ServerRow.self) { server in
                ServerScreen(row: server)
            }
            .navigationDestination(item: $dm) { thread in
                DmScreen(thread: thread)
            }
            .toolbar(.hidden, for: .navigationBar)
            .task { await model.refreshLive() }
            .panelClicks(account)
            .confirmationDialog("Signed in as \(model.myName ?? "you")", isPresented: $account, titleVisibility: .visible) {
                Button(clicks ? "Turn off click sounds" : "Turn on click sounds") {
                    clicks.toggle()
                    Clicks.on = clicks
                }
                Button("Sign out", role: .destructive) { Task { await model.signOut() } }
                Button("Cancel", role: .cancel) {}
            }
        }
        .fullScreenCover(item: $model.watching) { watch in
            StreamScreen(watch: watch).environmentObject(model)
        }
        .modifier(TheaterCover(theater: model.theater))
    }

    private func heading(_ words: String) -> some View {
        Text(words).font(.system(size: 34, weight: .semibold)).foregroundStyle(Tone.muted)
    }

    private var header: some View {
        HStack(spacing: 20) {
            Image("CommyStar")
                .resizable()
                .scaledToFit()
                .frame(width: 68, height: 68)
                .accessibilityHidden(true)
            Text("Commy").font(.system(size: 42, weight: .bold)).foregroundStyle(Tone.header)
            Spacer()
            Button {
                account = true
            } label: {
                HStack(spacing: 18) {
                    Face(id: model.me ?? "", name: model.myName ?? "?", size: 56)
                    Text(model.myName ?? "Account").font(.system(size: 30, weight: .semibold))
                }
                .padding(.leading, 8)
                .padding(.trailing, 28)
                .frame(height: 72)
            }
            .buttonStyle(PillStyle())
        }
        .focusSection()
    }
}

struct LiveCard: View {
    let item: LiveItem
    @ObservedObject private var names = VideoNames.shared
    @ObservedObject var plex: PlexLibrary
    var here = false

    var body: some View {
        VStack(alignment: .leading, spacing: 18) {
            art
                .frame(width: 528, height: 236)
                .clipShape(RoundedRectangle(cornerRadius: 20))
                .overlay(alignment: .topLeading) {
                    Text(badge)
                        .font(.system(size: 24, weight: .semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 18)
                        .padding(.vertical, 6)
                        .background(live ? Tone.accentStrong : Tone.night, in: Capsule())
                        .padding(16)
                }
            VStack(alignment: .leading, spacing: 6) {
                Text(title).font(.system(size: 36, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
                Text(detail).font(.system(size: 28)).foregroundStyle(Tone.muted).lineLimit(1)
            }
            .padding(.horizontal, 12)
            Spacer(minLength: 0)
        }
        .padding(16)
        .frame(width: 560, height: 400, alignment: .topLeading)
    }

    private var people: Int { item.channel.voice_users.count }

    private var live: Bool {
        if case .watch = item.kind { return true }
        return false
    }

    private var badge: String {
        switch item.kind {
        case .watch(_, let listen): return listen ? "Listen together" : "Watch together"
        case .screen: return "Screen share"
        case .voice: return "Voice"
        }
    }

    private var title: String {
        switch item.kind {
        case .watch(let title, let listen):
            guard let run = WatchRun(activity: item.channel.activity, media: item.channel.media_watch) else { return title }
            return names.title(of: run.source, listen: listen)
        case .screen(let name): return "\(name)'s screen"
        case .voice: return item.channel.name
        }
    }

    private var detail: String {
        if here {
            if case .voice = item.kind { return "\(item.server.name) · You're in this room" }
            return "\(item.channel.name) · You're in this room"
        }
        switch item.kind {
        case .watch(_, let listen): return "\(item.channel.name) · \(people) \(listen ? "listening" : "watching")"
        case .screen: return "\(item.channel.name) · \(people) here"
        case .voice: return "\(item.server.name) · \(people) here"
        }
    }

    @ViewBuilder private var art: some View {
        switch item.kind {
        case .watch(_, let listen):
            if listen {
                ZStack {
                    LinearGradient(colors: [Tone.orchid, Tone.accent, Color(hex: 0x5EC8F2)], startPoint: .topLeading, endPoint: .bottomTrailing)
                    Circle().fill(Tone.night).frame(width: 150, height: 150)
                    Circle().fill(Tone.header).frame(width: 56, height: 56)
                }
            } else if let run = WatchRun(activity: item.channel.activity, media: item.channel.media_watch) {
                WatchArt(plex: plex, run: run)
            } else {
                Dusk()
            }
        case .screen:
            ZStack {
                Tone.raised
                VStack(alignment: .leading, spacing: 14) {
                    Capsule().fill(Tone.accentLit).frame(width: 180, height: 14)
                    Capsule().fill(Color(hex: 0x3D467C)).frame(width: 320, height: 14)
                    Capsule().fill(Color(hex: 0x3D467C)).frame(width: 260, height: 14)
                    Capsule().fill(Tone.orchid).frame(width: 300, height: 14)
                }
                .padding(24)
                .frame(width: 400, height: 170, alignment: .topLeading)
                .background(Tone.pane, in: RoundedRectangle(cornerRadius: 14))
            }
        case .voice:
            ZStack {
                Tone.raised
                HStack(spacing: 28) {
                    ForEach(Array(zip(item.channel.voice_user_ids, item.channel.voice_users).prefix(3)), id: \.0) { id, name in
                        Face(id: id, name: name, size: 120)
                    }
                }
            }
        }
    }
}
