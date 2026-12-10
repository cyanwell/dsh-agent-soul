import SwiftUI

@main
struct AgentSoulApp: App {
    @StateObject private var model = AppModel.boot()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .soulThemed()
                .task { await model.coldStart() }
        }
        .onChange(of: scenePhase) { phase in
            // 前后台切换告诉引擎（自主判定「人在不在」），回前台补一次心跳（10 分钟去抖由引擎判）
            switch phase {
            case .active:
                Task { @MainActor in await model.sceneBecameActive() }
            case .background:
                Task { @MainActor in await model.sceneEnteredBackground() }
            default:
                break
            }
        }
    }
}
