import SwiftUI

@main
struct AgentSoulApp: App {
    @StateObject private var model = AppModel.boot()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .soulThemed()
        }
    }
}
