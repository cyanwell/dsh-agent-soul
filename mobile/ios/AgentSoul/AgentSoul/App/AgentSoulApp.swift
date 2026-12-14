import SwiftUI

@main
struct AgentSoulApp: App {
    /// 登记系统周期任务、接上通知代理（都要在启动完成之前做，见 AppDelegate）。
    @UIApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    /// 进程里唯一的 AppModel（AppDelegate、点通知回来、后台心跳用的是同一个）。
    @StateObject private var model = AppModel.shared
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            RootView()
                .environmentObject(model)
                .soulThemed()
                .task { await model.coldStart() }
        }
        .onChange(of: scenePhase) { phase in
            // 前后台切换告诉引擎（自主判定「人在不在」），回前台补一次心跳（10 分钟去抖由引擎判）；
            // 切到后台时看一眼系统周期任务还排着没有，没有就补排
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
