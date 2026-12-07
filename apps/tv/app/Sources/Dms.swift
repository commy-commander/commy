import SwiftUI

struct DmThread: Decodable, Identifiable, Hashable {
    let user: String
    let name: String
    let last_message: String
    let last_at: String
    let kind: String
    var blocked: Bool?

    var id: String { user }
}

struct DmMessage: Decodable {
    let id: String
    let from: String
    let from_name: String
    let content: String
    let created_at: String
    let outgoing: Bool
    let edited: Bool
    let reactions: [MessageInfo.Reaction]?

    func shown(myName: String?) -> MessageInfo {
        MessageInfo(id: id, author_id: from, author_name: outgoing ? (myName ?? from_name) : from_name, content: content, created_at: created_at, edited: edited, sealed: false, reactions: reactions)
    }
}

struct DmTile: View {
    let thread: DmThread

    var body: some View {
        HStack(spacing: 22) {
            Face(id: thread.user, name: thread.name, size: HomeCard.picture)
            VStack(alignment: .leading, spacing: 6) {
                Text(thread.name).font(.system(size: 32, weight: .semibold)).foregroundStyle(Tone.header).lineLimit(1)
                Text(thread.last_message.isEmpty ? "No messages yet" : thread.last_message).font(.system(size: 26)).foregroundStyle(Tone.muted).lineLimit(2)
            }
            Spacer(minLength: 0)
        }
        .padding(28)
        .frame(width: HomeCard.width, height: HomeCard.height, alignment: .leading)
    }
}

struct DmScreen: View {
    @EnvironmentObject var model: TvModel
    let thread: DmThread
    @State private var draft = ""
    @State private var problem: String?

    private var target: ReportTarget { ReportTarget(user: thread.user, name: thread.name, place: .dm) }

    var body: some View {
        VStack(alignment: .leading, spacing: 20) {
            HStack(spacing: 22) {
                Face(id: thread.user, name: thread.name, size: 72)
                Text(thread.name).font(.system(size: 38, weight: .bold)).foregroundStyle(Tone.header).lineLimit(1)
                Spacer(minLength: 0)
                Button { model.ask(about: target) } label: {
                    Label("Report or block", systemImage: "hand.raised")
                }
                .buttonStyle(KeyStyle())
            }
            ScrollViewReader { reader in
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        ForEach(model.dmMessages) { message in
                            MessageRow(message: message, me: model.me, target: target).id(message.id)
                        }
                    }
                    .padding(.top, 12)
                    .padding(.bottom, 36)
                }
                .defaultScrollAnchor(.bottom)
                .overlay {
                    if model.dmMessages.isEmpty { Text("No messages yet").font(.system(size: 30)).foregroundStyle(Tone.muted) }
                }
                .onChange(of: model.dmMessages.last?.id, initial: true) { _, last in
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
            WordsField(prompt: "Message \(thread.name)", text: $draft) {
                let words = draft
                draft = ""
                Task { problem = await model.say(words, to: thread) }
            }
        }
        .padding(.horizontal, 48)
        .padding(.vertical, 40)
        .background(Tone.pane, in: RoundedRectangle(cornerRadius: 28))
        .padding(.horizontal, 200)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(HomeSky().ignoresSafeArea())
        .toolbar(.hidden, for: .navigationBar)
        .safetyFlow(.dm)
        .task(id: thread.user) { await model.open(dm: thread) }
        .onDisappear { model.closeDm(thread) }
    }
}
