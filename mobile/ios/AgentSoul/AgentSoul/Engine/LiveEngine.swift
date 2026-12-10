#if canImport(SoulCore)
import Foundation
import SoulCore

/// 真引擎：把 SoulCore（UniFFI 生成的 Swift 绑定）转成界面用的 EngineApi。
/// - 同步的引擎方法放到后台队列上调，界面不卡；
/// - 回合的回调（TurnObserver）转成 AsyncStream<TurnUpdate>；
/// - 错误翻成一句人话（同安卓 EngineVm.describe）。
/// 数据目录：Application Support/AgentSoul 和 Caches/AgentSoul（大小写和 SoulCore 的 SoulPaths 一致）。
final class LiveEngine: EngineApi, @unchecked Sendable {
    let kind = "live"

    private let engine: SoulEngine
    private let queue = DispatchQueue(label: "dev.agentsoul.engine", qos: .userInitiated, attributes: .concurrent)

    private init(engine: SoulEngine) {
        self.engine = engine
    }

    /// 打开引擎。同一个数据根只能开一次（第二次报 Busy(ENGINE_OPEN)），App 里只在启动时调一次。
    static func open() throws -> LiveEngine {
        do {
            let fm = FileManager.default
            let support = try fm.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            let caches = try fm.url(for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            let dataRoot = support.appendingPathComponent("AgentSoul", isDirectory: true)
            let cacheDir = caches.appendingPathComponent("AgentSoul", isDirectory: true)
            try fm.createDirectory(at: dataRoot, withIntermediateDirectories: true)
            try fm.createDirectory(at: cacheDir, withIntermediateDirectories: true)
            let version = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "0"
            #if DEBUG
            let debugTools = true
            #else
            let debugTools = false
            #endif
            let config = EngineConfig(
                dataRoot: dataRoot.path,
                cacheDir: cacheDir.path,
                appVersion: version,
                deviceModel: deviceModel(),
                androidApi: 0,
                locale: Locale.current.identifier,
                debugTools: debugTools
            )
            let e = try SoulEngine.open(config: config, cipher: KeychainCipher(), events: AppEngineEvents())
            return LiveEngine(engine: e)
        } catch {
            throw LiveEngine.map(error)
        }
    }

    /// 机型标识，如「iPhone iPhone15,2」；取不到就是「iPhone」。
    private static func deviceModel() -> String {
        var sys = utsname()
        uname(&sys)
        let id = Mirror(reflecting: sys.machine).children.reduce(into: "") { acc, el in
            if let v = el.value as? Int8, v != 0 {
                acc.append(Character(UnicodeScalar(UInt8(bitPattern: v))))
            }
        }
        return id.isEmpty ? "iPhone" : "iPhone \(id)"
    }

    // —— 线程与错误 ——

    /// 在后台队列上调同步的引擎方法。
    private func io<T>(_ body: @escaping () throws -> T) async throws -> T {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<T, Error>) in
            queue.async {
                do {
                    cont.resume(returning: try body())
                } catch {
                    cont.resume(throwing: LiveEngine.map(error))
                }
            }
        }
    }

    /// 调 async 的引擎方法，错误翻成人话。
    private func call<T>(_ body: () async throws -> T) async throws -> T {
        do {
            return try await body()
        } catch {
            throw LiveEngine.map(error)
        }
    }

    /// 引擎错误 → EngineError（话术同安卓 EngineVm.describe）。
    static func map(_ error: Error) -> Error {
        if let e = error as? EngineError { return e }
        if let e = error as? SoulError { return EngineError(message: describe(e), code: code(e)) }
        if let e = error as? CipherError { return EngineError(message: "密钥需要重新输入：\(e)", code: "CIPHER") }
        return EngineError(message: "出错了：\(error.localizedDescription)")
    }

    private static func describe(_ e: SoulError) -> String {
        switch e {
        case let .NotConfigured(_, detail): return "还没配好模型：\(detail)"
        case let .Busy(_, detail): return "正忙：\(detail)"
        case let .ReadOnly(_, detail): return "只读：\(detail)"
        case let .Gate(code, detail): return "被闸门拦下（\(code)）：\(detail)"
        case let .Invalid(_, _, detail): return detail
        case let .NotFound(what): return "找不到：\(what)"
        case let .Network(_, detail): return "网络：\(detail)"
        case let .Http(status, detail): return "服务商返回 \(status)：\(detail)"
        case let .Cipher(detail): return "密钥需要重新输入：\(detail)"
        default: return "出错了：\(e)"
        }
    }

    private static func code(_ e: SoulError) -> String? {
        switch e {
        case let .NotConfigured(code, _): return code
        case let .Busy(code, _): return code
        case let .ReadOnly(code, _): return code
        case let .Gate(code, _): return code
        case let .Invalid(code, _, _): return code
        default: return nil
        }
    }

    // —— 转换 ——

    private static func readiness(_ r: LlmReadiness) -> Readiness {
        Readiness(ready: r.ready, provider: r.provider, model: r.model, reason: r.reason)
    }

    private static func appStatus(_ s: EngineStatus) -> AppStatus {
        AppStatus(onboardingDone: s.onboardingDone, ledgerName: s.ledgerName, ledgerRows: s.ledgerRows, llm: readiness(s.llm))
    }

    // 下面几个 switch 都带 default：绑定里的枚举以后加了值也能编过（穷尽时只是一条「不会走到」的警告）。

    private static func keyStatus(_ k: KeyState) -> KeyStatus {
        switch k {
        case .missing: return .missing
        case .stored: return .stored
        case .needsReentry: return .needsReentry
        case .notNeeded: return .notNeeded
        default: return .missing
        }
    }

    private static func provider(_ p: ProviderView) -> ProviderItem {
        ProviderItem(
            id: p.id, name: p.name, proto: p.`protocol`, protocolSupported: p.protocolSupported,
            baseUrl: p.baseUrl, defaultModel: p.defaultModel, models: p.models,
            keyStatus: keyStatus(p.keyState), active: p.active, custom: p.custom
        )
    }

    private static func session(_ s: SessionSummary) -> SessionItem {
        SessionItem(id: s.sessionId, title: s.title, updatedAt: s.updatedAt, frames: s.frames, archived: s.archived, activeTurn: s.activeTurn)
    }

    private static func frame(_ f: FrameView) -> FrameItem {
        FrameItem(seq: f.seq, kind: f.kind, subKind: f.subKind, t: f.t, text: f.text, toolName: f.toolName, steer: f.steer)
    }

    private static func ledgerRow(_ e: LedgerEntryView) -> LedgerRow {
        LedgerRow(
            rowId: e.rowId, t: e.t, entryType: e.entryType, text: e.text, ledgerRef: e.ledgerRef,
            byUser: e.byUser, imported: e.imported, origin: e.origin, legacyLine: e.legacyLine
        )
    }

    static func phase(_ s: TurnState) -> TurnPhase {
        switch s {
        case .queued: return .queued
        case let .requesting(step): return .requesting(step: step)
        case let .streaming(step): return .streaming(step: step)
        case let .runningTool(step, tool): return .runningTool(step: step, tool: tool)
        case .waitingUser: return .waitingUser
        case .waitingApproval: return .waitingApproval
        case .finishing: return .finishing
        default: return .finishing
        }
    }

    static func level(_ l: CapabilityLevel) -> String {
        switch l {
        case .l1: return "L1"
        case .l2: return "L2"
        case .l3: return "L3"
        default: return "\(l)"
        }
    }

    static func tool(_ e: ToolEvent) -> ToolRun {
        let status: ToolRunStatus
        switch e.phase {
        case .started: status = .running
        case .succeeded: status = .ok
        case .failed: status = .failed
        case .denied: status = .denied
        default: status = .done
        }
        return ToolRun(id: e.callId, name: e.name, args: e.argsPreview, result: e.resultPreview, status: status, durationMs: e.durationMs, level: level(e.level))
    }

    static func end(_ s: TurnSummary) -> TurnEnd {
        switch s.outcome {
        case .completed: return .completed
        case .cancelled: return .cancelled
        case .failed:
            if let err = s.error { return .failed("\(err.code)：\(err.detail)") }
            return .failed("回合失败")
        case .interrupted: return .interrupted
        case .unconfirmed: return .unconfirmed
        case .stepLimit: return .stepLimit
        case .loopFused: return .loopFused
        default: return .failed("回合结束：\(s.outcome)")
        }
    }

    // —— 状态与首启 ——

    func status() async throws -> AppStatus {
        try await io { [engine] in LiveEngine.appStatus(engine.status()) }
    }

    func onboardingDefaults() async -> OnboardingDefaults {
        let d = try? await io { [engine] in engine.onboardingDefaults() }
        return OnboardingDefaults(assistantName: d?.assistantName ?? "", userCall: d?.userCall ?? "")
    }

    func completeOnboarding(assistantName: String, userCall: String, ledgerName: String?) async throws {
        let answers = OnboardingAnswers(assistantName: assistantName, userCall: userCall, ledgerName: ledgerName)
        _ = try await io { [engine] () throws -> BootstrapReport in try engine.completeOnboarding(answers: answers) }
    }

    // —— 供应商 ——

    func providers() async throws -> [ProviderItem] {
        try await io { [engine] in engine.providers().map(LiveEngine.provider) }
    }

    func saveProvider(_ draft: ProviderDraft) async throws -> ProviderItem {
        let input = ProviderInput(
            id: draft.id,
            name: draft.name,
            protocol: "openai",
            baseUrl: draft.baseUrl,
            model: draft.model.isEmpty ? nil : draft.model,
            models: nil,
            apiKey: draft.apiKey
        )
        return try await io { [engine] () throws -> ProviderItem in
            let v = try engine.saveProvider(input: input)
            return LiveEngine.provider(v)
        }
    }

    func removeProvider(id: String) async throws {
        try await io { [engine] () throws -> Void in try engine.removeProvider(provider: id) }
    }

    func setApiKey(provider: String, key: String) async throws {
        try await io { [engine] () throws -> Void in try engine.setApiKey(provider: provider, apiKey: key) }
    }

    func clearApiKey(provider: String) async throws {
        try await io { [engine] () throws -> Void in try engine.clearApiKey(provider: provider) }
    }

    func testProvider(id: String) async throws -> ProviderCheckResult {
        let c = try await call { try await engine.testProvider(provider: id) }
        return ProviderCheckResult(model: c.model, replyPreview: c.replyPreview, latencyMs: c.latencyMs)
    }

    func probeModels(provider p: ProviderItem) async throws -> ProbeOutcome {
        let input = ProbeInput(protocol: p.proto, baseUrl: p.baseUrl, apiKey: nil, provider: p.id)
        let r = try await call { try await engine.probeModels(input: input) }
        return ProbeOutcome(ok: r.ok, models: r.models, error: r.error, hint: r.hint)
    }

    func selectModel(provider: String, model: String) async throws -> Readiness {
        let sel = ModelSelection(provider: provider, model: model, reasoningEffort: nil)
        return try await io { [engine] () throws -> Readiness in
            let r = try engine.selectModel(selection: sel)
            return LiveEngine.readiness(r)
        }
    }

    // —— 会话 ——

    func listSessions() async throws -> [SessionItem] {
        try await io { [engine] in engine.listSessions(filter: SessionFilter(archived: false)).map(LiveEngine.session) }
    }

    func createSession(title: String?) async throws -> SessionItem {
        try await io { [engine] () throws -> SessionItem in
            let s = try engine.createSession(title: title)
            return LiveEngine.session(s)
        }
    }

    func deleteSession(id: String) async throws {
        try await io { [engine] () throws -> Void in
            try engine.deleteSession(sessionId: id, confirm: DeleteConfirm(sessionId: id))
        }
    }

    func frames(sessionId: String, beforeSeq: UInt64?, limit: UInt32) async throws -> FrameBatch {
        try await io { [engine] () throws -> FrameBatch in
            let p = try engine.frames(sessionId: sessionId, beforeSeq: beforeSeq, limit: limit)
            return FrameBatch(frames: p.frames.map(LiveEngine.frame), hasMore: p.hasMore)
        }
    }

    func startTurn(sessionId: String, text: String) async throws -> LiveTurn {
        var captured: AsyncStream<TurnUpdate>.Continuation?
        let stream = AsyncStream<TurnUpdate> { captured = $0 }
        guard let continuation = captured else { throw EngineError(message: "出错了：回合流没建起来") }
        let observer = TurnBridge(continuation: continuation)
        let input = UserInput(text: text, images: [])
        do {
            let handle = try await io { [engine] () throws -> TurnHandle in
                try engine.startTurn(sessionId: sessionId, input: input, observer: observer)
            }
            return LiveTurn(control: LiveTurnControl(handle: handle), updates: stream)
        } catch {
            continuation.finish()
            throw error
        }
    }

    // —— 账本 ——

    func ledgerPage(afterRow: UInt64, limit: UInt32) async throws -> LedgerBatch {
        try await io { [engine] () throws -> LedgerBatch in
            let p = try engine.ledgerPage(query: LedgerQuery(afterRow: afterRow, limit: limit))
            return LedgerBatch(rows: p.entries.map(LiveEngine.ledgerRow), total: p.total, name: engine.ledgerName())
        }
    }

    // —— 关于 ——

    func about() async -> AboutInfo {
        let info = try? await io { [engine] in engine.info() }
        return AboutInfo(
            coreVersion: info?.coreVersion ?? "?",
            ffiApiVersion: info?.ffiApiVersion ?? 0,
            gitRev: info?.gitRev ?? "?",
            engineKind: kind
        )
    }
}

/// 回合回调 → AsyncStream。回调在引擎的分发线程上按先后顺序来；这里只往流里塞，不阻塞、不抛。
private final class TurnBridge: TurnObserver, @unchecked Sendable {
    private let continuation: AsyncStream<TurnUpdate>.Continuation

    init(continuation: AsyncStream<TurnUpdate>.Continuation) {
        self.continuation = continuation
    }

    func onState(turnId: String, state: TurnState) {
        continuation.yield(.phase(LiveEngine.phase(state)))
    }

    func onText(turnId: String, chunk: TextChunk) {
        continuation.yield(.text(chunk.text))
    }

    func onReasoning(turnId: String, chunk: TextChunk) {
        continuation.yield(.reasoning(chunk.text))
    }

    func onTool(turnId: String, event: ToolEvent) {
        continuation.yield(.tool(LiveEngine.tool(event)))
    }

    func onAskUser(turnId: String, request: AskUserRequest) {
        continuation.yield(.ask(AskPrompt(id: request.askId, question: request.question, options: request.options, allowFreeText: request.allowFreeText)))
    }

    func onApproval(turnId: String, request: ApprovalRequest) {
        continuation.yield(.approval(ApprovalPrompt(
            id: request.requestId,
            tool: request.tool,
            level: LiveEngine.level(request.level),
            argsPreview: request.argsPreview,
            expiresInSec: request.expiresInSec
        )))
    }

    func onUsage(turnId: String, usage: UsageView) {}

    func onFinished(turnId: String, summary: TurnSummary) {
        continuation.yield(.finished(LiveEngine.end(summary)))
        continuation.finish()
    }
}

private final class LiveTurnControl: TurnControl {
    private let handle: TurnHandle

    init(handle: TurnHandle) {
        self.handle = handle
    }

    var turnId: String { handle.turnId() }

    func cancel() {
        handle.cancel()
    }

    func steer(_ text: String) throws {
        do {
            try handle.steer(text: text)
        } catch {
            throw LiveEngine.map(error)
        }
    }

    func answer(askId: String, reply: AskReply) throws {
        let a: AskAnswer
        switch reply {
        case let .choice(i): a = .choice(index: UInt32(i))
        case let .text(t): a = .text(text: t)
        case .dismissed: a = .dismissed
        }
        do {
            try handle.answer(askId: askId, answer: a)
        } catch {
            throw LiveEngine.map(error)
        }
    }

    func approve(requestId: String, allow: Bool) throws {
        do {
            try handle.approve(requestId: requestId, decision: allow ? .approve : .deny)
        } catch {
            throw LiveEngine.map(error)
        }
    }
}

/// 引擎事件：MVP 先不用（回合开始 / 结束、体检、心跳、收件箱、只读、提醒），收下即可。
private final class AppEngineEvents: EngineEvents, @unchecked Sendable {
    func onTurnStarted(brief: TurnBrief) {}
    func onTurnFinished(turnId: String, outcome: TurnOutcome) {}
    func onDoctorReport(report: DoctorReport) {}
    func onHeartbeat(outcome: HeartbeatOutcome) {}
    func onInboxChanged(unread: UInt32) {}
    func onReadOnly(state: ReadOnlyState?) {}
    func onAttention(item: AttentionItem) {}
}
#endif
