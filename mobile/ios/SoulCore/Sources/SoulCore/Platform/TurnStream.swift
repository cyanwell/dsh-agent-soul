import Foundation

// 事件类型直接用生成的 `TurnEvent`（FFI 16，UI-CONTRACT §1.16）：和鸿蒙的拉取队列同一套枚举，
// 每个 case 带 turnId，例如 `.text(turnId:chunk:)`、`.finished(turnId:summary:)`。

/// 一个回合在界面上的状态，全部由回调归约得到（对应安卓的 `TurnUiState`）。
public struct TurnSnapshot {
    public var turnId: String?
    public var state: TurnState?
    public var text = ""
    public var reasoning = ""
    /// 收到过几批文字。
    public var chunks = 0
    public var lastSeq: Int64 = -1
    /// 文字批次的 seq 出现过不连续（用来验证 Rust 侧的顺序保证）。
    public var outOfOrder = false
    /// 工具卡片：按 callId 合并，保留出现顺序。
    public var tools: [ToolEvent] = []
    public var usage: UsageView?
    public var finished: TurnSummary?
    /// 收到 onFinished 之后又来的回调次数（合同要求恒为 0）。
    public var callbacksAfterFinish = 0
    public var pendingAsk: AskUserRequest?
    public var pendingApproval: ApprovalRequest?
    /// 主动想起放进这一轮包尾的旧记忆（FFI 17，每个回合至多一条）。
    public var recalls: [MemoryRecall] = []

    public init() {}
}

public enum TurnStreamError: Error, Equatable {
    /// 等回合结束超时。
    case timeout
}

/// `TurnObserver` 的 Swift 封装：把回调转成 `AsyncStream<TurnEvent>`，同时归约出一份 `TurnSnapshot`。
///
/// ```swift
/// let stream = TurnStream()
/// let handle = try engine.startTurn(sessionId: id, input: input, observer: stream)
/// for await event in stream.events {
///     if case .text(_, let chunk) = event { append(chunk.text) }
/// }
/// // 或者只等结果：let summary = try await stream.finished(timeout: 120)
/// ```
///
/// - 回调在 Rust 的派发线程上按顺序到达；这里只做加锁归约和 `yield`，不阻塞，也不回头同步调用引擎。
/// - `events` 不丢事件（无界缓冲），收到 `finished` 后流结束。只能有一个消费者。
/// - `onUpdate` 每次归约后在派发线程上调用；要更新界面，请自己切到主线程。
/// - 回调绝不往 Rust 抛错误（合同 §5.2）：出了 onFinished 以后再来的回调只计数，不转发。
public final class TurnStream: TurnObserver, @unchecked Sendable {

    public let events: AsyncStream<TurnEvent>
    private let continuation: AsyncStream<TurnEvent>.Continuation
    private let onUpdate: ((TurnSnapshot) -> Void)?
    private let lock = NSLock()
    private var current = TurnSnapshot()
    private var waiters: [UUID: CheckedContinuation<TurnSummary?, Never>] = [:]

    public init(onUpdate: ((TurnSnapshot) -> Void)? = nil) {
        var c: AsyncStream<TurnEvent>.Continuation?
        events = AsyncStream(bufferingPolicy: .unbounded) { c = $0 }
        continuation = c!
        self.onUpdate = onUpdate
    }

    /// 当前状态（线程安全的拷贝）。
    public var snapshot: TurnSnapshot {
        lock.lock()
        defer { lock.unlock() }
        return current
    }

    /// 等回合结束。已经结束就立即返回；所在的任务被取消时返回 nil。
    public func finished() async -> TurnSummary? {
        await wait(timeout: nil)
    }

    /// 等回合结束，最多等 `seconds` 秒：超时抛 `TurnStreamError.timeout`，任务被取消抛 `CancellationError`。
    public func finished(timeout seconds: Double) async throws -> TurnSummary {
        if let summary = await wait(timeout: seconds) { return summary }
        try Task.checkCancellation()
        throw TurnStreamError.timeout
    }

    /// 登记一个等待者：回合结束、超时（由定时器摘掉）或任务取消时恢复，三者只有一个生效。
    /// 不用 TaskGroup：那要求 `TurnSummary: Sendable`，生成的绑定只在 Swift 6 编译器下才声明它。
    private func wait(timeout seconds: Double?) async -> TurnSummary? {
        let id = UUID()
        return await withTaskCancellationHandler {
            await withCheckedContinuation { (c: CheckedContinuation<TurnSummary?, Never>) in
                self.lock.lock()
                if let done = self.current.finished {
                    self.lock.unlock()
                    c.resume(returning: done)
                    return
                }
                if Task.isCancelled {
                    self.lock.unlock()
                    c.resume(returning: nil)
                    return
                }
                self.waiters[id] = c
                self.lock.unlock()
                if let seconds {
                    DispatchQueue.global().asyncAfter(deadline: .now() + max(0, seconds)) { [weak self] in
                        self?.dropWaiter(id)
                    }
                }
            }
        } onCancel: {
            self.dropWaiter(id)
        }
    }

    /// 摘掉一个还没被恢复的等待者，并以 nil 恢复它。已经恢复过的（回合先结束了）什么都不做。
    private func dropWaiter(_ id: UUID) {
        lock.lock()
        let c = waiters.removeValue(forKey: id)
        lock.unlock()
        c?.resume(returning: nil)
    }

    // MARK: - TurnObserver

    public func onState(turnId: String, state: TurnState) throws {
        reduce(.state(turnId: turnId, state: state)) { s in
            s.turnId = turnId
            s.state = state
            // 离开等待态说明已经回答 / 批准过了：弹窗收起
            if case .waitingUser = state {} else { s.pendingAsk = nil }
            if case .waitingApproval = state {} else { s.pendingApproval = nil }
        }
    }

    public func onText(turnId: String, chunk: TextChunk) throws {
        reduce(.text(turnId: turnId, chunk: chunk)) { s in
            let seq = Int64(clamping: chunk.seq)
            s.turnId = turnId
            s.text += chunk.text
            s.chunks += 1
            s.outOfOrder = s.outOfOrder || seq != s.lastSeq + 1
            s.lastSeq = seq
        }
    }

    public func onReasoning(turnId: String, chunk: TextChunk) throws {
        reduce(.reasoning(turnId: turnId, chunk: chunk)) { s in s.reasoning += chunk.text }
    }

    public func onTool(turnId: String, event: ToolEvent) throws {
        reduce(.tool(turnId: turnId, event: event)) { s in
            if let i = s.tools.firstIndex(where: { $0.callId == event.callId }) {
                s.tools[i] = event
            } else {
                s.tools.append(event)
            }
        }
    }

    public func onAskUser(turnId: String, request: AskUserRequest) throws {
        reduce(.askUser(turnId: turnId, request: request)) { s in s.pendingAsk = request }
    }

    public func onApproval(turnId: String, request: ApprovalRequest) throws {
        reduce(.approval(turnId: turnId, request: request)) { s in s.pendingApproval = request }
    }

    public func onUsage(turnId: String, usage: UsageView) throws {
        reduce(.usage(turnId: turnId, usage: usage)) { s in s.usage = usage }
    }

    public func onMemoryRecall(turnId: String, recall: MemoryRecall) throws {
        reduce(.memoryRecall(turnId: turnId, recall: recall)) { s in s.recalls.append(recall) }
    }

    public func onFinished(turnId: String, summary: TurnSummary) throws {
        reduce(.finished(turnId: turnId, summary: summary)) { s in
            s.turnId = turnId
            s.finished = summary
            s.pendingAsk = nil
            s.pendingApproval = nil
        }
    }

    // MARK: - 归约

    private func reduce(_ event: TurnEvent, _ apply: (inout TurnSnapshot) -> Void) {
        lock.lock()
        if current.finished != nil {
            current.callbacksAfterFinish += 1
            lock.unlock()
            return
        }
        apply(&current)
        let snap = current
        var ready: [CheckedContinuation<TurnSummary?, Never>] = []
        if snap.finished != nil {
            ready = Array(waiters.values)
            waiters.removeAll()
        }
        lock.unlock()

        continuation.yield(event)
        onUpdate?(snap)
        if let done = snap.finished {
            continuation.finish()
            for w in ready { w.resume(returning: done) }
        }
    }
}
