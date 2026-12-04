import SwiftUI

@main
struct CommyTVApp: App {
    @StateObject private var model = TvModel()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .task {
                    Presses.watch { model.noteActivity() }
                    await model.start()
                }
        }
    }
}
