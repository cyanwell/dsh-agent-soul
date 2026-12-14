import SwiftUI

/// 底栏五页：对话 / 灵境 / 记忆 / 事件（收件箱）/ 设置（同安卓底栏的对话、灵境、记忆、事件、设置）。
enum AppTab: Hashable {
    case chat, stage, memory, inbox, settings
}

/// App 级状态：用哪个引擎、首启做没做、当前底栏页；冷启动 / 前后台切换时告诉引擎（O-02 心跳）。
@MainActor
final class AppModel: ObservableObject {
    /// 进程里唯一的一份：App 的 @StateObject、AppDelegate（登记后台任务）、点通知回来都用它。
    /// 预览可以另建（AppModel(engine:uiTesting:)），不影响这一份。
    static let shared = AppModel.boot()

    let engine: EngineApi
    /// UI 测试（启动参数 -ui-testing）用假引擎，界面不标「演示模式」。
    let uiTesting: Bool
    @Published var status: AppStatus?
    @Published var startupError: String?
    @Published var tab: AppTab = .chat
    /// 点通知要打开的会话 id。对话页看到后切过去，再把它清成 nil（接线在对话页）。
    @Published var chatSessionRequest: String? = nil
    /// 引擎事件总线（只读告警、收件箱未读、待处理中断、提问 / 审批、回合结束）。
    let bus: EngineBus
    /// 提示音与语音播报、后台提醒（同安卓 AgentSoulApp.notifier）。设置页的「测试」「试听」也用它。
    let notifier: Notifier

    private var coldStarted = false
    private var becameActiveOnce = false
    /// App 现在在不在前台（重启引擎后要告诉新引擎）。
    private var appVisible = false

    init(engine: EngineApi, uiTesting: Bool = false) {
        self.engine = engine
        self.uiTesting = uiTesting
        bus = EngineBus.shared
        // UI 测试里不弹通知权限：系统弹窗会挡住测试
        notifier = Notifier(engine: engine, allowPermissionPrompt: !uiTesting)
        bus.connect(engine)
        notifier.onAuthorizationChange = { [weak self] in
            Task { await self?.reportPlatform() }
        }
        notifier.start()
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

    /// 冷启动：排系统周期心跳、报一次平台事实，再续跑上次断掉的心跳（只跑一次）。去抖、预算都由引擎判。
    /// 回前台的心跳在 sceneBecameActive 里，冷启动那一次 active 不补，两边不重复。
    func coldStart() async {
        guard !coldStarted else { return }
        coldStarted = true
        await HeartbeatScheduler.shared.schedule()
        await reportPlatform()
        _ = await engine.heartbeat(.coldStart, deadlineMs: nil)
    }

    /// 回到前台。第一次（就是冷启动那次）不补心跳，冷启动已经跑了。
    func sceneBecameActive() async {
        appVisible = true
        await engine.setAppVisible(true)
        let first = !becameActiveOnce
        becameActiveOnce = true
        if first { return }
        await reportPlatform()
        await bus.refresh()
        _ = await engine.heartbeat(.foreground, deadlineMs: nil)
    }

    /// 切到后台：告诉引擎，再看系统周期任务还排着没有（没有就补排，排着就不动）。
    func sceneEnteredBackground() async {
        appVisible = false
        await engine.setAppVisible(false)
        let before = HeartbeatScheduler.shared.heartbeatScheduled
        await HeartbeatScheduler.shared.ensureScheduled()
        if HeartbeatScheduler.shared.heartbeatScheduled != before {
            await reportPlatform()
        }
    }

    // —— 引擎重启（FFI 17 §1.17 H，方舟导回导出包之后；同安卓 EngineHolder.restartEngine + AgentSoulApp 的 onReopened）——

    /// 关掉引擎再用原来的配置打开。界面一律调这个，不要直接调 engine.restartEngine()。
    /// - 成功：EngineBus.generation +1（页面按它整页重载）、EngineBus.lastRestoreNote 换成这次的换根说明，返回同一句（可能为 nil）；
    ///   再在后台补做冷启动的事：告诉新引擎人在不在场、刷新状态、重排系统周期任务、报平台事实、冷启动心跳。
    /// - 失败：抛错，代数不变；旧引擎已经关了（旧对象上的调用报 ENGINE_CLOSED），可以再调一次重试。
    /// - 在跑的回合会被取消，回合流照常收到 finished(cancelled)。
    @discardableResult
    func restartEngine() async throws -> String? {
        let note = try await engine.restartEngine()
        bus.noteRestarted(restoreNote: note)
        Task { await self.afterReopen() }
        return note
    }

    /// 新引擎换上以后补做冷启动的事（同安卓 onReopened：setAppVisible、冷启动心跳、重排周期任务）。
    private func afterReopen() async {
        await engine.setAppVisible(appVisible)
        await refresh()
        await HeartbeatScheduler.shared.schedule()
        await reportPlatform()
        _ = await engine.heartbeat(.coldStart, deadlineMs: nil)
    }

    /// 把通知权限、周期任务排上没有报给引擎（能力清单用）。问过通知权限后、排期变了以后再调一次。
    /// iOS 没有前台服务，foregroundServiceOk 恒为 false。
    func reportPlatform() async {
        await engine.reportPlatform(await HeartbeatScheduler.platformFacts())
    }

    /// 点了通知：对话类切到对话页并请对话页打开那个会话；收件箱类切到「事件」页。做不到的（会话已删）就停在对话页。
    func openFromNotification(kind: String?, sessionId: String?) {
        if kind == LocalAlerts.kindInbox {
            tab = .inbox
            return
        }
        tab = .chat
        if let s = sessionId, !s.isEmpty {
            chatSessionRequest = s
        }
    }
}
