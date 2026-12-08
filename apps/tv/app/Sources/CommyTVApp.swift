import SwiftUI

@main
struct CommyTVApp: App {
    @StateObject private var model = TvModel()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .environmentObject(model.expressions)
                .task {
                    Presses.watch { press in
                        model.noteActivity()
                        if press == .select { Clicks.play(.select) }
                    }
                    await model.start()
                }
        }
    }
}
