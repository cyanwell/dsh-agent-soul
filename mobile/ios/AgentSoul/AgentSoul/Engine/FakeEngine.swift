import Foundation

/// 假引擎：数据都在内存里，流式回复是定时吐字。用于 SwiftUI 预览、UI 测试（启动参数 -ui-testing），
/// 以及 SoulCore 没链进来的时候（界面会标「演示模式」）。不联网、不碰钥匙串。
final class FakeEngine: EngineApi {
    let kind = "fake"

    private let lock = NSLock()
    private var onboarded: Bool
    private var assistantName = "小墨"
    private var userCall = "你"
    private var ledgerName = "记忆账本"
    private var providerList: [ProviderItem]
    private var selectedProvider: String?
    private var selectedModel: String?
    private var sessions: [SessionItem] = []
    private var frameStore: [String: [FrameItem]] = [:]
    private var ledger: [LedgerRow] = []
    private var nextSeq: UInt64 = 1
    private var nextSession = 1
    private var nextTurn = 1

    /// - Parameter onboarded: true 时跳过首启，并预先选好一个免 key 的模拟供应商，可以直接对话。
    init(onboarded: Bool = false) {
        self.onboarded = onboarded
        providerList = [
            ProviderItem(
                id: "deepseek", name: "DeepSeek", proto: "openai", protocolSupported: true,
                baseUrl: "https://api.deepseek.com/v1", defaultModel: "deepseek-chat",
                models: ["deepseek-chat", "deepseek-reasoner"], keyStatus: .missing, active: false, custom: false
            ),
            ProviderItem(
                id: "claude", name: "Claude 官方", proto: "anthropic", protocolSupported: false,
                baseUrl: "https://api.anthropic.com", defaultModel: "claude-sonnet-5-5",
                models: [], keyStatus: .missing, active: false, custom: false
            ),
            ProviderItem(
                id: "mock-local", name: "本机模拟", proto: "openai", protocolSupported: true,
                baseUrl: "http://127.0.0.1:11434/v1", defaultModel: "m",
                models: ["m", "m2"], keyStatus: .notNeeded, active: false, custom: true
            ),
        ]
        if onboarded {
            selectedProvider = "mock-local"
            selectedModel = "m"
            ledger.append(seedRow())
        }
    }

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    private static func nowMs() -> UInt64 { UInt64(Date().timeIntervalSince1970 * 1000) }

    private func seedRow() -> LedgerRow {
        LedgerRow(
            rowId: 1, t: "2026-12-09T09:00:00+08:00", entryType: "fact",
            text: "《\(ledgerName)》初始化完成（演示数据，接上真引擎后是真的账本）",
            ledgerRef: nil, byUser: false, imported: false, origin: nil, legacyLine: nil
        )
    }

    /// 调用方已持锁。
    private func readinessLocked() -> Readiness {
        guard let pid = selectedProvider, let model = selectedModel,
              let p = providerList.first(where: { $0.id == pid }) else {
            return Readiness(ready: false, provider: "deepseek", model: "deepseek-chat", reason: "还没有 API Key")
        }
        if !p.protocolSupported {
            return Readiness(ready: false, provider: pid, model: model, reason: "协议还没做")
        }
        let hasKey = p.keyStatus == .stored || p.keyStatus == .notNeeded
        return Readiness(ready: hasKey, provider: pid, model: model, reason: hasKey ? nil : "还没有 API Key")
    }

    // —— 状态与首启 ——

    func status() async throws -> AppStatus {
        locked {
            AppStatus(onboardingDone: onboarded, ledgerName: ledgerName, ledgerRows: UInt64(ledger.count), llm: readinessLocked())
        }
    }

    func onboardingDefaults() async -> OnboardingDefaults {
        locked { OnboardingDefaults(assistantName: assistantName, userCall: userCall) }
    }

    func completeOnboarding(assistantName: String, userCall: String, ledgerName: String?) async throws {
        try locked {
            let name = assistantName.trimmingCharacters(in: .whitespacesAndNewlines)
            let call = userCall.trimmingCharacters(in: .whitespacesAndNewlines)
            if name.isEmpty || call.isEmpty {
                throw EngineError(message: "名字和称呼都要填", code: "INVALID_INPUT")
            }
            self.assistantName = name
            self.userCall = call
            if let l = ledgerName?.trimmingCharacters(in: .whitespacesAndNewlines), !l.isEmpty {
                self.ledgerName = l
            }
            if ledger.isEmpty { ledger.append(seedRow()) }
            onboarded = true
        }
    }

    // —— 供应商 ——

    func providers() async throws -> [ProviderItem] {
        locked {
            providerList.map { p in
                var q = p
                q.active = (p.id == selectedProvider)
                return q
            }
        }
    }

    func saveProvider(_ draft: ProviderDraft) async throws -> ProviderItem {
        try locked {
            let url = draft.baseUrl.trimmingCharacters(in: .whitespaces)
            guard url.hasPrefix("http://") || url.hasPrefix("https://") else {
                throw EngineError(message: "Base URL 要以 http:// 或 https:// 开头", code: "INVALID_INPUT")
            }
            let local = url.contains("127.0.0.1") || url.contains("localhost")
            let hasKey = !(draft.apiKey ?? "").isEmpty
            let old = providerList.first { $0.id == draft.id }
            var keyStatus: KeyStatus = hasKey ? .stored : (local ? .notNeeded : .missing)
            if !hasKey, let o = old, o.keyStatus == .stored { keyStatus = .stored }
            let item = ProviderItem(
                id: draft.id, name: draft.name, proto: "openai", protocolSupported: true,
                baseUrl: url, defaultModel: draft.model, models: draft.model.isEmpty ? [] : [draft.model],
                keyStatus: keyStatus, active: draft.id == selectedProvider, custom: true
            )
            if let i = providerList.firstIndex(where: { $0.id == draft.id }) {
                providerList[i] = item
            } else {
                providerList.append(item)
            }
            return item
        }
    }

    func removeProvider(id: String) async throws {
        locked {
            providerList.removeAll { $0.id == id && $0.custom }
            if selectedProvider == id {
                selectedProvider = nil
                selectedModel = nil
            }
        }
    }

    func setApiKey(provider: String, key: String) async throws {
        try locked {
            guard let i = providerList.firstIndex(where: { $0.id == provider }) else {
                throw EngineError(message: "找不到：\(provider)")
            }
            providerList[i].keyStatus = key.isEmpty ? .missing : .stored
        }
    }

    func clearApiKey(provider: String) async throws {
        locked {
            if let i = providerList.firstIndex(where: { $0.id == provider }), providerList[i].keyStatus != .notNeeded {
                providerList[i].keyStatus = .missing
            }
        }
    }

    func testProvider(id: String) async throws -> ProviderCheckResult {
        try? await Task.sleep(nanoseconds: 300_000_000)
        return try locked {
            guard let p = providerList.first(where: { $0.id == id }) else { throw EngineError(message: "找不到：\(id)") }
            if p.keyStatus == .missing || p.keyStatus == .needsReentry {
                throw EngineError(message: "还没配好模型：\(p.name) 还没有 API Key", code: "LLM_NOT_READY")
            }
            return ProviderCheckResult(model: p.defaultModel, replyPreview: "你好，我在。", latencyMs: 320)
        }
    }

    func probeModels(provider: ProviderItem) async throws -> ProbeOutcome {
        try? await Task.sleep(nanoseconds: 300_000_000)
        let models = provider.models.isEmpty ? ["m", "m2"] : provider.models
        return ProbeOutcome(ok: true, models: models, error: nil, hint: nil)
    }

    func selectModel(provider: String, model: String) async throws -> Readiness {
        try locked {
            guard providerList.contains(where: { $0.id == provider }) else { throw EngineError(message: "找不到：\(provider)") }
            selectedProvider = provider
            selectedModel = model
            return readinessLocked()
        }
    }

    // —— 会话 ——

    func listSessions() async throws -> [SessionItem] {
        locked { sessions.filter { !$0.archived }.sorted { $0.updatedAt > $1.updatedAt } }
    }

    func createSession(title: String?) async throws -> SessionItem {
        locked {
            let s = SessionItem(id: "s_fake\(nextSession)", title: title, updatedAt: Self.nowMs(), frames: 0, archived: false, activeTurn: nil)
            nextSession += 1
            sessions.append(s)
            frameStore[s.id] = []
            return s
        }
    }

    func deleteSession(id: String) async throws {
        locked {
            sessions.removeAll { $0.id == id }
            frameStore[id] = nil
        }
    }

    func frames(sessionId: String, beforeSeq: UInt64?, limit: UInt32) async throws -> FrameBatch {
        try locked {
            guard let all = frameStore[sessionId] else { throw EngineError(message: "找不到：会话 \(sessionId)") }
            let older = all.filter { f in beforeSeq.map { f.seq < $0 } ?? true }
            let page = Array(older.suffix(Int(limit)))
            return FrameBatch(frames: page, hasMore: older.count > page.count)
        }
    }

    /// 调用方已持锁。
    private func appendFrameLocked(_ sessionId: String, kind: String, text: String, toolName: String? = nil, steer: Bool = false) {
        let f = FrameItem(seq: nextSeq, kind: kind, subKind: nil, t: Self.nowMs(), text: text, toolName: toolName, steer: steer)
        nextSeq += 1
        frameStore[sessionId, default: []].append(f)
        if let i = sessions.firstIndex(where: { $0.id == sessionId }) {
            sessions[i].updatedAt = f.t
            sessions[i].frames += 1
            if sessions[i].title == nil, kind == "user" {
                sessions[i].title = String(text.prefix(20))
            }
        }
    }

    func startTurn(sessionId: String, text: String) async throws -> LiveTurn {
        let turnId: String = try locked {
            guard frameStore[sessionId] != nil else { throw EngineError(message: "找不到：会话 \(sessionId)") }
            let r = readinessLocked()
            guard r.ready else {
                throw EngineError(message: "还没配好模型：\(r.reason ?? "先在「设置 → 模型与供应商」选一个能用的模型")", code: "LLM_NOT_READY")
            }
            appendFrameLocked(sessionId, kind: "user", text: text)
            let id = "turn-fake-\(nextTurn)"
            nextTurn += 1
            return id
        }
        var captured: AsyncStream<TurnUpdate>.Continuation?
        let stream = AsyncStream<TurnUpdate> { captured = $0 }
        guard let continuation = captured else { throw EngineError(message: "出错了：回合流没建起来") }
        let control = FakeTurnControl(turnId: turnId)
        control.onSteer = { [weak self] s in
            guard let self = self else { return }
            self.locked { self.appendFrameLocked(sessionId, kind: "user", text: s, steer: true) }
        }
        let reply = "收到：\(text)。这是演示引擎的回复，接上真引擎以后，就是灵魂自己在说话了。"
        let toolArgs = "{\"query\":\"\(text.prefix(20))\"}"
        control.task = Task { [weak self] in
            continuation.yield(.phase(.requesting(step: 1)))
            try? await Task.sleep(nanoseconds: 200_000_000)
            continuation.yield(.reasoning("先想一想："))
            continuation.yield(.reasoning("用户说的是「\(text.prefix(20))」，翻一下记忆再回答。"))
            var tool = ToolRun(id: "call-\(turnId)", name: "soul_echo_search", args: toolArgs, result: nil, status: .running, durationMs: nil, level: "L1")
            continuation.yield(.phase(.runningTool(step: 1, tool: tool.name)))
            continuation.yield(.tool(tool))
            try? await Task.sleep(nanoseconds: 300_000_000)
            tool.status = .ok
            tool.result = "没有找到相关的旧记忆"
            tool.durationMs = 300
            continuation.yield(.tool(tool))
            continuation.yield(.phase(.streaming(step: 2)))
            var said = ""
            for piece in FakeEngine.pieces(reply) {
                if Task.isCancelled { break }
                said += piece
                continuation.yield(.text(piece))
                try? await Task.sleep(nanoseconds: 60_000_000)
            }
            let cancelled = Task.isCancelled
            if let self = self {
                self.locked {
                    self.appendFrameLocked(sessionId, kind: "tool_call", text: toolArgs, toolName: tool.name)
                    self.appendFrameLocked(sessionId, kind: "tool_result", text: tool.result ?? "", toolName: tool.name)
                    if !said.isEmpty { self.appendFrameLocked(sessionId, kind: "assistant", text: said) }
                }
            }
            continuation.yield(.finished(cancelled ? .cancelled : .completed))
            continuation.finish()
        }
        return LiveTurn(control: control, updates: stream)
    }

    private static func pieces(_ s: String, size: Int = 3) -> [String] {
        var out: [String] = []
        var cur = ""
        for ch in s {
            cur.append(ch)
            if cur.count >= size {
                out.append(cur)
                cur = ""
            }
        }
        if !cur.isEmpty { out.append(cur) }
        return out
    }

    // —— 账本 ——

    func ledgerPage(afterRow: UInt64, limit: UInt32) async throws -> LedgerBatch {
        locked {
            let rows = ledger.filter { $0.rowId > afterRow }.prefix(Int(limit))
            return LedgerBatch(rows: Array(rows), total: UInt64(ledger.count), name: ledgerName)
        }
    }

    // —— 关于 ——

    func about() async -> AboutInfo {
        AboutInfo(coreVersion: "演示", ffiApiVersion: 15, gitRev: "-", engineKind: kind)
    }
}

/// 假引擎的回合控制：停止就是取消吐字的任务。
final class FakeTurnControl: TurnControl {
    let turnId: String
    var task: Task<Void, Never>?
    var onSteer: ((String) -> Void)?

    init(turnId: String) {
        self.turnId = turnId
    }

    func cancel() {
        task?.cancel()
    }

    func steer(_ text: String) throws {
        onSteer?(text)
    }

    func answer(askId: String, reply: AskReply) throws {}

    func approve(requestId: String, allow: Bool) throws {}
}
