import BackgroundTasks
import UIKit

// 系统周期心跳（O-02，同安卓 engine/Heartbeat.kt 的 WorkScheduler + HeartbeatWorker / AutonomyWorker）。
//
// - 两个 BGAppRefreshTask：`dev.agentsoul.mobile.heartbeat` 跑 S1–S7（periodic），
//   `dev.agentsoul.mobile.autonomy` 只跑 S8（autonomyPeriodic，只在引擎说自主打开时排）。
//   两个标识都要写进 Info.plist 的 BGTaskSchedulerPermittedIdentifiers，UIBackgroundModes 要有 fetch（见 project.yml）。
// - 登记（register）必须在「启动完成」之前做，晚了系统直接抛异常，所以由 AppDelegate 调；只登记一次。
// - 排期按引擎的 heartbeatPolicy()：earliestBeginDate =（周期 − 弹性）分钟，至少 15 分钟。
// - **系统不保证准时（K1）**：只是「最早不早于」，实际可能晚几个小时，低电量模式、关了「后台 App 刷新」、
//   很久没打开 App 时可能整天不跑。没有「错过」这回事，不追补；回到前台的心跳（10 分钟去抖由引擎判）兜底。
// - 每次系统只给约 30 秒：传 25 秒的截止时间给引擎，到点停在步骤边界上。系统提前收回（expirationHandler）时先交差，
//   不等 Rust（它到截止时间会自己停），下次心跳接着做。
// - 每次跑之前先排下一次，链不断；排上后 reportPlatform(periodicScheduled: true)。

@MainActor
final class HeartbeatScheduler: ObservableObject {
    static let shared = HeartbeatScheduler()

    /// 周期心跳（S1–S7）。
    static let heartbeatTaskId = "dev.agentsoul.mobile.heartbeat"
    /// 自主（S8），只在自主打开时排。
    static let autonomyTaskId = "dev.agentsoul.mobile.autonomy"
    /// 系统给一次后台刷新约 30 秒，留 5 秒收尾。
    static let deadlineMs: UInt64 = 25_000
    /// iOS 后台刷新最短间隔实际不会短于 15 分钟，排得更短也没用。
    private static let minimumMinutes = 15

    /// 周期心跳排上了没有。
    @Published private(set) var heartbeatScheduled = false
    /// 自主排上了没有（自主关着时恒为 false）。
    @Published private(set) var autonomyScheduled = false
    /// 最近一次排期的「最早不早于」。
    @Published private(set) var earliest: Date? = nil
    /// 引擎给的排期参数。
    @Published private(set) var plan: HeartbeatPlan? = nil
    /// 系统最近一次在后台叫醒我们跑心跳的时间（这次进程里）。
    @Published private(set) var lastWake: Date? = nil
    /// 没排上的原因（给人看）；排上了是 nil。
    @Published private(set) var problem: String? = nil

    private var engine: EngineApi? = nil
    private var registered = false
    private var registerFailed = false

    private init() {}

    /// 登记两个后台任务的处理函数（AppDelegate 在 didFinishLaunching 里调；重复调只更新引擎）。
    func register(engine: EngineApi) {
        self.engine = engine
        guard !registered else { return }
        registered = true
        let scheduler = BGTaskScheduler.shared
        let beat = scheduler.register(forTaskWithIdentifier: Self.heartbeatTaskId, using: nil) { task in
            Task { @MainActor in HeartbeatScheduler.shared.handle(task, reason: .periodic) }
        }
        let auto = scheduler.register(forTaskWithIdentifier: Self.autonomyTaskId, using: nil) { task in
            Task { @MainActor in HeartbeatScheduler.shared.handle(task, reason: .autonomyPeriodic) }
        }
        if !(beat && auto) {
            registerFailed = true
            problem = "系统没接受周期任务的登记：Info.plist 的 BGTaskSchedulerPermittedIdentifiers 里缺这两个标识"
        }
    }

    /// 按引擎的策略排下一次（同一个标识重复提交会顶掉旧的）。自主关着就撤掉自主那一项。
    func schedule() async {
        guard let engine = engine, registered, !registerFailed else {
            heartbeatScheduled = false
            autonomyScheduled = false
            if problem == nil { problem = "周期任务还没登记（只有正式启动的 App 才登记，预览里没有）" }
            return
        }
        let p = await engine.heartbeatPolicy()
        plan = p
        let flex = Int(min(p.flexMinutes, p.periodicMinutes))
        let beatMinutes = max(Self.minimumMinutes, Int(p.periodicMinutes) - flex)
        heartbeatScheduled = submit(Self.heartbeatTaskId, minutes: beatMinutes)
        earliest = heartbeatScheduled ? Date(timeIntervalSinceNow: Double(beatMinutes) * 60) : nil
        if p.autonomyEnabled {
            autonomyScheduled = submit(Self.autonomyTaskId, minutes: max(Self.minimumMinutes, Int(p.autonomyPeriodicMinutes)))
        } else {
            BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: Self.autonomyTaskId)
            autonomyScheduled = false
        }
    }

    /// 切到后台时调：系统里还排着就不动（重新提交会把「最早不早于」往后推），没排着再排。
    func ensureScheduled() async {
        guard engine != nil, registered, !registerFailed else { return }
        let pending = await Self.pendingIdentifiers()
        let wantAutonomy = plan?.autonomyEnabled ?? false
        if !pending.contains(Self.heartbeatTaskId) || (wantAutonomy && !pending.contains(Self.autonomyTaskId)) {
            await schedule()
        } else {
            heartbeatScheduled = true
        }
    }

    /// 引擎自己看不到的平台事实：通知权限、周期任务排上没有。iOS 没有前台服务，foregroundServiceOk 恒为 false。
    static func platformFacts() async -> PlatformFacts {
        let granted = await LocalAlerts.granted()
        return PlatformFacts(notificationsGranted: granted, foregroundServiceOk: false, periodicScheduled: shared.heartbeatScheduled)
    }

    /// 「设置 → 通用 → 后台 App 刷新」的状态（给设置页说明用）。
    var refreshStatusNote: String? {
        switch UIApplication.shared.backgroundRefreshStatus {
        case .available:
            return nil
        case .denied:
            return "「设置 → 通用 → 后台 App 刷新」里关掉了 AgentSoul（或整个开关），系统不会在后台叫醒它跑心跳"
        case .restricted:
            return "这台设备限制了后台 App 刷新（家长控制或设备管理），系统不会在后台叫醒它跑心跳"
        @unknown default:
            return nil
        }
    }

    // —— 内部 ——

    /// 系统叫醒我们：先排下一次、报平台事实，再跑心跳；到期回调里先交差。
    private func handle(_ task: BGTask, reason: HeartbeatReason) {
        lastWake = Date()
        guard let engine = engine else {
            task.setTaskCompleted(success: true)
            return
        }
        let finisher = TaskFinisher(task)
        let work = Task { @MainActor in
            // 先排下一次：这一趟随时可能被系统收回，链不能断
            await self.schedule()
            await engine.reportPlatform(await HeartbeatScheduler.platformFacts())
            _ = await engine.heartbeat(reason, deadlineMs: HeartbeatScheduler.deadlineMs)
            finisher.done(true)
        }
        task.expirationHandler = {
            // 系统收回时间：不等 Rust（到截止时间它会自己停在步骤边界上），先交差，免得 App 被判超时
            work.cancel()
            finisher.done(false)
        }
    }

    private func submit(_ id: String, minutes: Int) -> Bool {
        let request = BGAppRefreshTaskRequest(identifier: id)
        request.earliestBeginDate = Date(timeIntervalSinceNow: Double(minutes) * 60)
        do {
            try BGTaskScheduler.shared.submit(request)
            problem = nil
            return true
        } catch {
            problem = Self.describe(error)
            return false
        }
    }

    private static func pendingIdentifiers() async -> Set<String> {
        await withCheckedContinuation { (c: CheckedContinuation<Set<String>, Never>) in
            BGTaskScheduler.shared.getPendingTaskRequests { requests in
                c.resume(returning: Set(requests.map { $0.identifier }))
            }
        }
    }

    private static func describe(_ error: Error) -> String {
        if let e = error as? BGTaskScheduler.Error {
            switch e.code {
            case .unavailable:
                return "系统现在不让排：模拟器上没有这个功能；真机上可能关了「后台 App 刷新」，或开着低电量模式"
            case .notPermitted:
                return "Info.plist 里没登记这个任务标识"
            case .tooManyPendingTaskRequests:
                return "排着的后台任务太多了"
            @unknown default:
                return "系统没接受（错误码 \(e.code.rawValue)）"
            }
        }
        return "系统没接受：\(error.localizedDescription)"
    }
}

/// 保证 setTaskCompleted 只调一次（正常跑完和系统收回可能前后脚到，回调线程也不确定）。
private final class TaskFinisher: @unchecked Sendable {
    private let lock = NSLock()
    private var task: BGTask?

    init(_ task: BGTask) {
        self.task = task
    }

    func done(_ success: Bool) {
        lock.lock()
        let t = task
        task = nil
        lock.unlock()
        t?.setTaskCompleted(success: success)
    }
}
