import SwiftUI
import UserNotifications

enum AppTab: Hashable {
    case chat, memory, settings
}

/// App 级状态：用哪个引擎、首启做没做、当前底栏页；冷启动 / 前后台切换时告诉引擎（O-02 心跳）。
@MainActor
final class AppModel: ObservableObject {
    let engine: EngineApi
    /// UI 测试（启动参数 -ui-testing）用假引擎，界面不标「演示模式」。
    let uiTesting: Bool
    @Published var status: AppStatus?
    @Published var startupError: String?
    @Published var tab: AppTab = .chat
    /// 引擎事件总线（只读告警、收件箱未读、待处理中断、提问 / 审批、回合结束）。
    let bus: EngineBus

    private var coldStarted = false
    private var becameActiveOnce = false

    init(engine: EngineApi, uiTesting: Bool = false) {
        self.engine = engine
        self.uiTesting = uiTesting
        bus = EngineBus.shared
        bus.connect(engine)
    }

    /// 选引擎：
    /// - 启动参数 `-ui-testing`：假引擎，从首启开始；再加 `-onboarded` 就跳过首启、能直接对话；
    ///   `-fake-*` 打开演示场景（见 FakeOptions）；
    /// - 链了 SoulCore：真引擎，打不开就报错，不悄悄换成假数据；
    /// - 没链 SoulCore：假引擎（演示模式）。
    static func boot() -> AppModel {
        let args = ProcessInfo.processInfo.arguments
        if args.contains("-ui-testing") {
            let fake = FakeEngine(onboarded: args.contains("-onboarded"), options: FakeOptions.from(arguments: args))
            return AppModel(engine: fake, uiTesting: true)
        }
        // 当单元测试的宿主（SoulCoreHostedTests）时不开真引擎：测试自己在临时目录里开引擎，宿主别去碰真数据目录
        if ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil {
            return AppModel(engine: FakeEngine(onboarded: true), uiTesting: true)
        }
        #if canImport(SoulCore)
        do {
            return AppModel(engine: try LiveEngine.open())
        } catch {
            let m = AppModel(engine: FakeEngine(onboarded: false))
            m.startupError = "引擎没能启动：" + describeError(error)
            return m
        }
        #else
        return AppModel(engine: FakeEngine(onboarded: false))
        #endif
    }

    /// 演示模式：没接上真引擎，数据是假的。
    var isDemo: Bool { engine.kind == "fake" && !uiTesting }

    func refresh() async {
        do {
            status = try await engine.status()
        } catch {
            startupError = describeError(error)
        }
    }

    // —— 生命周期（同安卓 AgentSoulApp：冷启动 heartbeat(ColdStart)，回前台 setAppVisible(true) + heartbeat(Foreground)）——

    /// 冷启动：报一次平台事实，再续跑上次断掉的心跳（只跑一次）。去抖、预算都由引擎判。
    func coldStart() async {
        guard !coldStarted else { return }
        coldStarted = true
        await reportPlatform()
        _ = await engine.heartbeat(.coldStart, deadlineMs: nil)
    }

    /// 回到前台。第一次（就是冷启动那次）不补心跳，冷启动已经跑了。
    func sceneBecameActive() async {
        await engine.setAppVisible(true)
        let first = !becameActiveOnce
        becameActiveOnce = true
        if first { return }
        await reportPlatform()
        await bus.refresh()
        _ = await engine.heartbeat(.foreground, deadlineMs: nil)
    }

    /// 切到后台。
    func sceneEnteredBackground() async {
        await engine.setAppVisible(false)
    }

    /// 把通知权限等平台事实报给引擎（能力清单用）。拿到通知权限后再调一次。
    /// iOS 没有前台服务，foregroundServiceOk 恒为 false；周期心跳（BGTaskScheduler）还没排，periodicScheduled 为 false。
    func reportPlatform() async {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        let granted: Bool
        switch settings.authorizationStatus {
        case .authorized, .provisional, .ephemeral:
            granted = true
        default:
            granted = false
        }
        await engine.reportPlatform(PlatformFacts(notificationsGranted: granted, foregroundServiceOk: false, periodicScheduled: false))
    }
}
