import SwiftUI

struct Watch: Identifiable, Equatable {
    let feed: Feed
    let user: String
    let name: String

    var id: String { "\(feed.rawValue):\(user)" }
}

struct StreamScreen: View {
    @EnvironmentObject var model: TvModel
    let watch: Watch
    @State private var waitedLong = false

    var body: some View {
        ZStack {
            Color.black
            if let frame = model.frame {
                Image(uiImage: frame.image).resizable().scaledToFit()
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let problem = model.watchProblem {
                Text(problem).foregroundStyle(.secondary)
            } else {
                VStack(spacing: 24) {
                    ProgressView()
                    Text(waiting).foregroundStyle(.secondary)
                }
            }
        }
        .ignoresSafeArea()
        .task {
            try? await Task.sleep(for: .seconds(10))
            waitedLong = true
        }
        .overlay(alignment: .topLeading) {
            Label(watch.name, systemImage: watch.feed == .screen ? "rectangle.on.rectangle" : "video")
                .padding(.horizontal, 24).padding(.vertical, 12)
                .background(.ultraThinMaterial, in: Capsule())
                .padding(48)
        }
        .onDisappear { Task { await model.stopWatching(watch) } }
    }

    private var waiting: String {
        let what = watch.feed == .screen ? "screen" : "camera"
        return waitedLong ? "\(watch.name)'s \(what) isn't sending a picture yet." : "Waiting for \(watch.name)'s \(what)"
    }
}
