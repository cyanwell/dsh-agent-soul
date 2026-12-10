import Foundation

/// 引擎级事件：`EngineEvents` 回调的 Swift 表示。
public enum EngineEvent {
    case turnStarted(TurnBrief)
    case turnFinished(turnId: String, outcome: TurnOutcome)
    case doctor(DoctorReport)
    case heartbeat(HeartbeatOutcome)
    case inboxChanged(unread: UInt32)
    case readOnly(ReadOnlyState?)
    case attention(AttentionItem)
}

/// App 挂上的钩子。在 Rust 的派发线程上调用，里面只做非阻塞的事（例如登记后台任务、发本地通知）。
public struct EngineEventHooks {
    /// 回合开始：可以在这里申请后台执行时间。
    public var turnStarted: ((TurnBrief) -> Void)?
    /// 回合结束：提示音、结束后台任务。
    public var turnFinished: ((String, TurnOutcome) -> Void)?
    /// ask_user 或审批在后台等着：发本地通知，不做判断。
    public var attention: ((AttentionItem) -> Void)?

    public init(
        turnStarted: ((TurnBrief) -> Void)? = nil,
        turnFinished: ((String, TurnOutcome) -> Void)? = nil,
        attention: ((AttentionItem) -> Void)? = nil
    ) {
        self.turnStarted = turnStarted
        self.turnFinished = turnFinished
        self.attention = attention
    }
}

/// `EngineEvents` 的 Swift 封装（对应安卓的 `EngineEventsBridge`）。
///
/// - `subscribe()` 给每个订阅者一条 `AsyncStream<EngineEvent>`，可以有多个订阅者；
///   每条流只留最新的 64 个事件，界面跟不上时丢最旧的，和安卓的 `DROP_OLDEST` 一致。
/// - `readOnly`、`lastDoctor`、`activeTurns` 是随时可读的当前状态，不会丢更新。
/// - 回调只做加锁更新和 `yield`，不阻塞，不回头同步调用引擎，也绝不往 Rust 抛错误。
public final class EngineEventsHub: EngineEvents, @unchecked Sendable {

    public static let defaultBuffer = 64

    private let lock = NSLock()
    private var subscribers: [UUID: AsyncStream<EngineEvent>.Continuation] = [:]
    private var _hooks = EngineEventHooks()
    private var _readOnly: ReadOnlyState?
    private var _lastDoctor: DoctorReport?
    private var _activeTurns: Set<String> = []

    public init() {}

    /// App 的钩子，随时可以换。
    public var hooks: EngineEventHooks {
        get { lock.lock(); defer { lock.unlock() }; return _hooks }
        set { lock.lock(); _hooks = newValue; lock.unlock() }
    }

    /// 当前的只读状态；nil 表示可写。
    public var readOnly: ReadOnlyState? {
        lock.lock(); defer { lock.unlock() }; return _readOnly
    }

    /// 最近一次推过来的体检报告（`runDoctor` 跑完由引擎推送）。
    public var lastDoctor: DoctorReport? {
        lock.lock(); defer { lock.unlock() }; return _lastDoctor
    }

    /// 正在跑的回合 id。
    public var activeTurns: Set<String> {
        lock.lock(); defer { lock.unlock() }; return _activeTurns
    }

    /// 订阅引擎事件。流被丢弃或取消时自动退订。
    public func subscribe(bufferingNewest limit: Int = EngineEventsHub.defaultBuffer) -> AsyncStream<EngineEvent> {
        let id = UUID()
        return AsyncStream(bufferingPolicy: .bufferingNewest(max(1, limit))) { c in
            self.lock.lock()
            self.subscribers[id] = c
            self.lock.unlock()
            c.onTermination = { [weak self] _ in
                guard let self else { return }
                self.lock.lock()
                self.subscribers.removeValue(forKey: id)
                self.lock.unlock()
            }
        }
    }

    // MARK: - EngineEvents

    public func onTurnStarted(brief: TurnBrief) throws {
        let hooks = update { _ = $0._activeTurns.insert(brief.turnId) }
        broadcast(.turnStarted(brief))
        hooks.turnStarted?(brief)
    }

    public func onTurnFinished(turnId: String, outcome: TurnOutcome) throws {
        let hooks = update { _ = $0._activeTurns.remove(turnId) }
        broadcast(.turnFinished(turnId: turnId, outcome: outcome))
        hooks.turnFinished?(turnId, outcome)
    }

    public func onDoctorReport(report: DoctorReport) throws {
        _ = update { $0._lastDoctor = report }
        broadcast(.doctor(report))
    }

    public func onHeartbeat(outcome: HeartbeatOutcome) throws {
        broadcast(.heartbeat(outcome))
    }

    public func onInboxChanged(unread: UInt32) throws {
        broadcast(.inboxChanged(unread: unread))
    }

    public func onReadOnly(state: ReadOnlyState?) throws {
        _ = update { $0._readOnly = state }
        broadcast(.readOnly(state))
    }

    public func onAttention(item: AttentionItem) throws {
        let hooks = update { _ in }
        broadcast(.attention(item))
        hooks.attention?(item)
    }

    // MARK: - 内部

    /// 加锁改状态，顺手取出当前的钩子（钩子在锁外调用）。
    private func update(_ change: (EngineEventsHub) -> Void) -> EngineEventHooks {
        lock.lock()
        defer { lock.unlock() }
        change(self)
        return _hooks
    }

    private func broadcast(_ event: EngineEvent) {
        lock.lock()
        let targets = Array(subscribers.values)
        lock.unlock()
        for c in targets { c.yield(event) }
    }
}
