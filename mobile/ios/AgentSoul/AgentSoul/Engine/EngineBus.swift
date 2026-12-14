import Combine
import Foundation

// 引擎事件总线（G02 / G13，同安卓 EngineEventsBridge + AgentSoulApp 的钩子）。
// - 适配层（LiveEngine / FakeEngine）把引擎事件转成 EngineSignal，经 EngineApi.events() 推出来；
// - EngineBus.shared 订阅它，在主线程上维护只读告警、收件箱未读数、待处理中断、在跑的回合，
//   并把「需要用户处理」和「回合结束」转发给 Combine 的 PassthroughSubject，供提示音 / 通知 / 横幅使用。
// 界面只看 EngineBus.shared，不直接订阅 events()，ChatModel 也不用参与。

/// 适配层推给 App 的引擎信号（App 自己的类型）。
enum EngineSignal: Equatable {
    /// 回合开始（任何来源）。
    case turnStarted(RunningTurn)
    /// 回合结束（任何来源），每个回合恰好一次。
    case turnEnded(TurnEndedEvent)
    /// ask_user / 审批在等用户，或收件箱有条目过期。
    case attention(AttentionEvent)
    /// 收件箱未读数变了。
    case inboxChanged(unread: UInt32)
    /// 只读告警变了（nil = 恢复可写）。
    case readOnly(ReadOnlyInfo?)
    /// 体检报告（runDoctor 跑完推送）。
    case doctor(DoctorDigest)
    /// 一次心跳跑完。
    case heartbeat(HeartbeatResult)
    /// 待处理中断可能变了（续跑 / 放弃、开了新回合）：总线去重读一遍。
    case pendingChanged
    /// 主动想起（FFI 17 onMemoryRecall）：一个用户回合的第 1 步把一条旧记忆放进了包尾。
    case memoryRecall(RecallHint)
}

/// 线程安全的一对多信号分发（Live / Fake 共用）。send 不阻塞；每个订阅者只留最新的 buffer 条。
final class SignalHub: @unchecked Sendable {
    private let lock = NSLock()
    private var subscribers: [UUID: AsyncStream<EngineSignal>.Continuation] = [:]

    /// 新开一条订阅。流被丢弃或取消时自动退订。
    func stream(buffer: Int = 128) -> AsyncStream<EngineSignal> {
        let id = UUID()
        return AsyncStream(bufferingPolicy: .bufferingNewest(max(1, buffer))) { c in
            self.lock.lock()
            self.subscribers[id] = c
            self.lock.unlock()
            c.onTermination = { [weak self] _ in
                guard let self = self else { return }
                self.lock.lock()
                self.subscribers.removeValue(forKey: id)
                self.lock.unlock()
            }
        }
    }

    func send(_ signal: EngineSignal) {
        lock.lock()
        let targets = Array(subscribers.values)
        lock.unlock()
        for c in targets { c.yield(signal) }
    }
}

/// 记每个回合什么时候开始、谁发起的，结束时算出耗时，并保证每个回合只发一次 turnEnded。
/// 回合开始 / 结束可能从两条路来（引擎事件、回合流），先到的算，后到的忽略。
final class TurnTracker: @unchecked Sendable {
    private struct Start {
        let sessionId: String
        let origin: TurnSource
        let at: TimeInterval
    }

    private let lock = NSLock()
    private var running: [String: Start] = [:]
    /// 最近结束的回合和结局（接回时回合已经结束，用它补一条 finished）。
    private var ended: [String: TurnEnd] = [:]
    private var endedOrder: [String] = []
    private let keepEnded = 200

    private static func now() -> TimeInterval { ProcessInfo.processInfo.systemUptime }

    /// 登记开始。已经登记过或已经结束的不动。
    func began(turnId: String, sessionId: String, origin: TurnSource) {
        lock.lock()
        defer { lock.unlock() }
        if running[turnId] != nil || ended[turnId] != nil { return }
        running[turnId] = Start(sessionId: sessionId, origin: origin, at: TurnTracker.now())
    }

    /// 登记结束。第一次返回要发的事件，之后返回 nil。
    /// - Parameters:
    ///   - steps: 回合流的 summary 里有；引擎事件里没有，传 nil。
    ///   - sessionIdHint: 没登记过开始时用它（回合流知道自己是哪个会话）。
    func finished(turnId: String, outcome: TurnEnd, steps: UInt32?, sessionIdHint: String?) -> TurnEndedEvent? {
        lock.lock()
        defer { lock.unlock() }
        if ended[turnId] != nil { return nil }
        let start = running.removeValue(forKey: turnId)
        ended[turnId] = outcome
        endedOrder.append(turnId)
        if endedOrder.count > keepEnded {
            let drop = endedOrder.removeFirst()
            ended.removeValue(forKey: drop)
        }
        let duration = start.map { max(0, TurnTracker.now() - $0.at) } ?? 0
        return TurnEndedEvent(
            turnId: turnId,
            sessionId: start?.sessionId ?? sessionIdHint ?? "",
            outcome: outcome,
            origin: start?.origin ?? .user,
            durationSec: duration,
            steps: steps ?? 0
        )
    }

    /// 这个回合结束了的话，它的结局。
    func outcome(of turnId: String) -> TurnEnd? {
        lock.lock()
        defer { lock.unlock() }
        return ended[turnId]
    }

    /// 等一个回合的结局，最多等 seconds 秒（接回时回合刚好结束，结束事件可能还在路上）。
    func waitOutcome(of turnId: String, seconds: Double) async -> TurnEnd? {
        let deadline = TurnTracker.now() + seconds
        while true {
            if let e = outcome(of: turnId) { return e }
            if TurnTracker.now() >= deadline || Task.isCancelled { return nil }
            try? await Task.sleep(nanoseconds: 50_000_000)
        }
    }
}

/// 只读状态的线程安全副本：后台线程也能同步读（EngineBus.currentReadOnly()）。
private final class ReadOnlyMirror: @unchecked Sendable {
    private let lock = NSLock()
    private var value: ReadOnlyInfo? = nil

    func get() -> ReadOnlyInfo? {
        lock.lock()
        defer { lock.unlock() }
        return value
    }

    func set(_ v: ReadOnlyInfo?) {
        lock.lock()
        value = v
        lock.unlock()
    }
}

private let readOnlyMirror = ReadOnlyMirror()

/// 引擎事件总线：界面看这里，不直接订阅引擎事件。全部在主线程上更新。
///
/// - 状态（@Published）：`readOnly`、`unreadInbox`、`pendingInterrupts`、`activeTurns`、`lastDoctor`、`lastHeartbeat`，
///   FFI 17 加 `generation`、`lastRestoreNote`、`recalls`；
/// - 事件（PassthroughSubject，主线程发）：`attention`、`turnEnded`、`turnStarted`、`heartbeat`，FFI 17 加 `memoryRecall`；
/// - 由 AppModel 在建好引擎后 `connect(engine)` 一次；引擎重启后由 AppModel 调 `noteRestarted(restoreNote:)`。
@MainActor
final class EngineBus: ObservableObject {
    static let shared = EngineBus()

    /// 引擎代数：每次重启引擎（AppModel.restartEngine，方舟导回导出包之后）+1。
    /// 页面收到变化要整页重载：旧引擎上拿到的回合、列表、正在跟的回合都作废（旧对象上的调用报 Busy(ENGINE_CLOSED)）。
    @Published private(set) var generation: Int = 0
    /// 最近一次打开引擎时的换根说明（冷启动或重启，BootstrapReport.restoreNote）；界面显示过、用户点掉后调 dismissRestoreNote()。
    @Published private(set) var lastRestoreNote: String? = nil
    /// 主动想起的线索，按回合所在的会话分开（键是 RecallHint.turnSessionId），先来的在前，每个会话最多留 20 条。
    /// 线索不落帧，引擎里回合结束后就没有了，这里一直留到重启引擎或 clearRecalls(sessionId:)。
    @Published private(set) var recalls: [String: [RecallHint]] = [:]
    /// 每来一条主动想起发一次（同一条只发一次）。
    let memoryRecall = PassthroughSubject<RecallHint, Never>()

    /// 只读告警；nil 表示可写。界面要常驻显示（whole：整体只读；ledgerOnly：只是账本不能写）。
    @Published private(set) var readOnly: ReadOnlyInfo? = nil
    /// 收件箱未读数（角标用）。
    @Published private(set) var unreadInbox: UInt32 = 0
    /// 待处理的中断回合（续跑横幅用），按引擎给的顺序。
    @Published private(set) var pendingInterrupts: [PendingTurn] = []
    /// 正在跑的回合（含自主回合），按开始先后。
    @Published private(set) var activeTurns: [RunningTurn] = []
    /// 最近一次体检报告。
    @Published private(set) var lastDoctor: DoctorDigest? = nil
    /// 最近一次心跳结果。
    @Published private(set) var lastHeartbeat: HeartbeatResult? = nil

    /// 需要用户处理的提问 / 审批（以及收件箱过期）：提示音、通知、横幅用。
    let attention = PassthroughSubject<AttentionEvent, Never>()
    /// 任何回合结束时发（用户发的、续跑的、自主的）：提示音、完成通知用。
    let turnEnded = PassthroughSubject<TurnEndedEvent, Never>()
    /// 任何回合开始时发。
    let turnStarted = PassthroughSubject<RunningTurn, Never>()
    /// 一次心跳跑完时发。
    let heartbeat = PassthroughSubject<HeartbeatResult, Never>()

    /// 待处理中断的个数。
    var pendingCount: Int { pendingInterrupts.count }

    private weak var engine: EngineApi? = nil
    private var pump: Task<Void, Never>? = nil
    private var pendingRefresh: Task<Void, Never>? = nil

    init() {}

    /// 接上引擎：订阅它的事件流，再读一遍当前状态。同一个引擎重复接只算一次；换引擎时退掉旧的订阅。
    func connect(_ engine: EngineApi) {
        if let current = self.engine, current === engine { return }
        pump?.cancel()
        self.engine = engine
        let stream = engine.events()
        pump = Task { [weak self] in
            for await signal in stream {
                guard let self = self else { return }
                self.handle(signal)
            }
        }
        Task {
            await self.refresh()
            // 冷启动时如果接着换完了上次的还原，这里会有一句说明（只在接上引擎时读一次，回前台不重读）
            self.lastRestoreNote = await engine.lastRestoreNote()
        }
    }

    /// 引擎重启了（AppModel.restartEngine 在新引擎换上之后调）：代数 +1，记下换根说明，
    /// 清掉旧引擎上的线索和在跑的回合（它们都被取消了），再读一遍当前状态。
    func noteRestarted(restoreNote: String?) {
        generation += 1
        lastRestoreNote = restoreNote
        recalls = [:]
        activeTurns = []
        Task { await self.refresh() }
    }

    /// 换根说明已经给用户看过了。
    func dismissRestoreNote() {
        lastRestoreNote = nil
    }

    /// 清掉一个会话的主动想起线索（会话删除、用户关掉线索时）。
    func clearRecalls(sessionId: String) {
        recalls[sessionId] = nil
    }

    /// 重读一遍当前状态（只读、未读数、待处理中断、在跑的回合）。回到前台时调一次。
    func refresh() async {
        guard let e = engine else { return }
        let ro = await e.readOnlyState()
        setReadOnly(ro)
        if let s = try? await e.status() {
            unreadInbox = s.unreadInbox
        }
        let running = await e.activeTurns()
        activeTurns = running
        let pending = await e.pendingResolutions()
        pendingInterrupts = pending
    }

    /// 重读待处理中断。
    func refreshPending() async {
        guard let e = engine else { return }
        let pending = await e.pendingResolutions()
        pendingInterrupts = pending
    }

    /// 当前的只读状态（主线程同步读）。
    func readOnlyState() -> ReadOnlyInfo? { readOnly }

    /// 当前的只读状态，任何线程都能同步读。
    nonisolated static func currentReadOnly() -> ReadOnlyInfo? { readOnlyMirror.get() }

    /// 手动塞一条信号（SwiftUI 预览用；平时信号都来自引擎）。
    func inject(_ signal: EngineSignal) { handle(signal) }

    // —— 内部 ——

    private func handle(_ signal: EngineSignal) {
        switch signal {
        case let .turnStarted(t):
            if !activeTurns.contains(where: { $0.turnId == t.turnId }) {
                activeTurns.append(t)
            }
            turnStarted.send(t)
            schedulePendingRefresh()
        case let .turnEnded(e):
            activeTurns.removeAll { $0.turnId == e.turnId }
            turnEnded.send(e)
            schedulePendingRefresh()
        case let .attention(a):
            attention.send(a)
        case let .inboxChanged(unread):
            unreadInbox = unread
        case let .readOnly(info):
            setReadOnly(info)
        case let .doctor(d):
            lastDoctor = d
        case let .heartbeat(h):
            lastHeartbeat = h
            heartbeat.send(h)
            schedulePendingRefresh()
        case .pendingChanged:
            schedulePendingRefresh()
        case let .memoryRecall(hint):
            var list = recalls[hint.turnSessionId] ?? []
            guard !list.contains(where: { $0.id == hint.id }) else { return }
            list.append(hint)
            if list.count > EngineBus.recallsPerSession {
                list.removeFirst(list.count - EngineBus.recallsPerSession)
            }
            recalls[hint.turnSessionId] = list
            memoryRecall.send(hint)
        }
    }

    /// 每个会话最多留几条主动想起线索。
    private static let recallsPerSession = 20

    private func setReadOnly(_ info: ReadOnlyInfo?) {
        readOnlyMirror.set(info)
        if readOnly != info { readOnly = info }
    }

    /// 一串信号挨着来时只读一次。
    private func schedulePendingRefresh() {
        pendingRefresh?.cancel()
        pendingRefresh = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 150_000_000)
            if Task.isCancelled { return }
            await self?.refreshPending()
        }
    }
}
