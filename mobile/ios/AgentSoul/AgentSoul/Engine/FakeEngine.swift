import Foundation

/// 假引擎的场景开关：启动参数（只在 -ui-testing 下生效），给第二阶段的 XCUITest 用。默认全关，行为和以前一样。
struct FakeOptions: Equatable {
    /// -fake-interrupted：开局有一个「被打断的对话」会话，带一个待续跑的中断（kind = interrupted）。
    var interrupted = false
    /// -fake-unconfirmed：开局有一个「结果不明的请求」会话，带一个待处理的中断（kind = unconfirmed）。
    var unconfirmed = false
    /// -fake-readonly：账本只读（写账本报 ReadOnly）；-fake-readonly-whole：整体只读（开回合、建会话等一切写都报 ReadOnly）。
    var readOnly: ReadOnlyScope? = nil
    /// -fake-inbox：收件箱有两条未读。
    var inbox = false
    /// -fake-history：有一个 320 帧的「很长的历史」会话（测加载更早；当前模型是 m 时水位到 Alert，可以换气）。
    var history = false
    /// -fake-vision-off：模型 m 不收图片（带图发消息报 MODEL_NO_VISION）。默认 m 收图、m2 不收。
    var visionOff = false
    /// -fake-active-turn：开局有一个正在跑的回合（会话「正在跑的回合」），停在提问上等回答，测接回。
    var activeTurn = false
    /// -fake-attention：EngineBus 接上 1.5 秒后发一条 attention（收件箱过期）。
    var attention = false
    /// -fake-autonomy-done：EngineBus 接上 1.5 秒后发一次自主回合开始 + 结束（origin = autonomy，用时 42 秒，3 步）。
    var autonomyDone = false
    /// -fake-export-blocked：导出时扫到两处密钥，被拦下。
    var exportBlocked = false

    static func from(arguments args: [String]) -> FakeOptions {
        var o = FakeOptions()
        o.interrupted = args.contains("-fake-interrupted")
        o.unconfirmed = args.contains("-fake-unconfirmed")
        if args.contains("-fake-readonly-whole") {
            o.readOnly = .whole
        } else if args.contains("-fake-readonly") {
            o.readOnly = .ledgerOnly
        }
        o.inbox = args.contains("-fake-inbox")
        o.history = args.contains("-fake-history")
        o.visionOff = args.contains("-fake-vision-off")
        o.activeTurn = args.contains("-fake-active-turn")
        o.attention = args.contains("-fake-attention")
        o.autonomyDone = args.contains("-fake-autonomy-done")
        o.exportBlocked = args.contains("-fake-export-blocked")
        return o
    }
}

/// 假回合的脚本：由消息里的记号决定（见 FakeEngine 的说明）。
struct FakeScript: Equatable {
    var ask = false
    var approve = false
    var slow = false
    var fail = false
    var unconfirmed = false
    /// 续跑的回合（回复换成「接着上次没做完的继续」）。
    var resume = false
    /// 回复末尾带一段固定的 Markdown（标题、代码块、表格），给 UI 测试用，不用在输入框里打多行。
    var md = false

    static func from(text: String) -> FakeScript {
        FakeScript(
            ask: text.contains("#ask"),
            approve: text.contains("#approve"),
            slow: text.contains("#slow"),
            fail: text.contains("#fail"),
            unconfirmed: text.contains("#unconfirmed"),
            md: text.contains("#md")
        )
    }
}

/// 假引擎：数据都在内存里，流式回复是定时吐字。用于 SwiftUI 预览、UI 测试（启动参数 -ui-testing），
/// 以及 SoulCore 没链进来的时候（界面会标「演示模式」）。不联网、不碰钥匙串。
///
/// 行为是确定的，给 XCUITest 用。场景用启动参数打开（FakeOptions）；回合行为用消息里的记号控制：
/// - 「#ask」：回合中途问「要我把这件事记进记忆账本吗？」（选项「记下来」「先不用」，也能自由回答），回答后接着说；
/// - 「#approve」：回合中途要求批准一次 soul_ledger_write（L2），批准 / 拒绝后接着说；
/// - 「#slow」：慢速吐字（约 15 秒），测切后台、接回；
/// - 「#fail」：回合以失败结束；
/// - 「#unconfirmed」：回合以「结果不明」结束，并留下一个待处理的中断；
/// - 「#md」：回复末尾带一段固定的 Markdown（标题、代码块、表格）。
/// 没有记号时和以前完全一样：请求 → 想一想 → 检索工具 → 吐字「收到：<原话>。……」→ 完成。
/// 每个回合开始 / 结束、提问 / 审批都会经 events() 发 EngineSignal（turnStarted / turnEnded / attention）。
final class FakeEngine: EngineApi {
    let kind = "fake"
    let options: FakeOptions

    private let lock = NSLock()
    private var onboarded: Bool
    private var assistantName = "小墨"
    private var userCall = "你"
    private var ledgerName = "记忆账本"
    private var providerList: [ProviderItem]
    private var selectedProvider: String?
    private var selectedModel: String?
    private var selectedEffort: String? = nil
    private var sessions: [SessionItem] = []
    private var frameStore: [String: [FrameItem]] = [:]
    /// 会话 → 帧 seq → 这一帧的原图。
    private var frameImages: [String: [UInt64: [StoredImage]]] = [:]
    private var ledger: [LedgerRow] = []
    private var nextSeq: UInt64 = 1
    private var nextSession = 1
    private var nextTurn = 1
    /// 正在跑的回合。
    private var runs: [String: FakeTurnRun] = [:]
    private var pending: [PendingTurn] = []
    private var inboxItems: [InboxEntry] = []
    private var nextNote = 1
    private var readOnly: ReadOnlyInfo? = nil
    /// 「供应商/模型」→ 覆写。
    private var overrides: [String: ModelCustomization] = [:]
    private var notifyPrefs = NotifyPrefs.defaults
    private var apiKeyStored = false
    private var breezeKeyStored = false
    /// 提示音冷却：类别 → 上次响的时间（秒）。
    private var lastCue: [String: TimeInterval] = [:]
    private var heartbeats = 0
    private var scriptedEventsSent = false
    private let signals = SignalHub()
    private let tracker = TurnTracker()

    /// - Parameters:
    ///   - onboarded: true 时跳过首启，并预先选好一个免 key 的模拟供应商，可以直接对话。
    ///   - options: 演示场景（启动参数 -fake-*）。
    init(onboarded: Bool = false, options: FakeOptions = FakeOptions()) {
        self.onboarded = onboarded
        self.options = options
        providerList = [
            ProviderItem(
                id: "deepseek", name: "DeepSeek", proto: "openai", protocolSupported: true,
                baseUrl: "https://api.deepseek.com/v1", defaultModel: "deepseek-chat",
                models: ["deepseek-chat", "deepseek-reasoner"], keyStatus: .missing, active: false, custom: false
            ),
            ProviderItem(
                id: "claude", name: "Claude 官方", proto: "anthropic", protocolSupported: true,
                baseUrl: "https://api.anthropic.com", defaultModel: "claude-sonnet-5-5",
                models: ["claude-sonnet-5-5"], keyStatus: .missing, active: false, custom: false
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
        switch options.readOnly {
        case .some(.ledgerOnly):
            readOnly = ReadOnlyInfo(scope: .ledgerOnly, code: "LEDGER_VERIFY_FAILED", reason: "账本校验没通过（演示数据），只能看不能写")
        case .some(.whole):
            readOnly = ReadOnlyInfo(scope: .whole, code: "LOCK_HELD", reason: "数据目录被别的进程占着（演示数据），整体只读")
        case .none:
            readOnly = nil
        }
        let active: FakeTurnRun? = locked { seedScenariosLocked() }
        if let run = active {
            startRun(run, text: "帮我想想周末去哪儿", script: FakeScript(ask: true))
        }
    }

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    private static func nowMs() -> UInt64 { UInt64(Date().timeIntervalSince1970 * 1000) }

    private static func isoNow() -> String { ISO8601DateFormatter().string(from: Date()) }

    private static func pause(_ ms: UInt64) async {
        try? await Task.sleep(nanoseconds: ms * 1_000_000)
    }

    private static func notFound(_ what: String) -> EngineError {
        EngineError(message: "找不到：\(what)", code: EngineErrorCode.notFound)
    }

    private static func invalid(_ field: String, _ message: String) -> EngineError {
        EngineError(message: message, code: "INVALID_INPUT", field: field)
    }

    /// 调用方已持锁。整体只读时一切写都拒绝；账本只读时只拒绝写账本。
    private func writableLocked(ledgerWrite: Bool) throws {
        guard let ro = readOnly else { return }
        if ro.scope == .whole || ledgerWrite {
            throw EngineError(message: "只读：\(ro.reason)", code: ro.code)
        }
    }

    /// 调用方已持锁。这个会话里有回合在跑。
    private func busyLocked(_ sessionId: String) -> Bool {
        runs.values.contains { $0.sessionId == sessionId }
    }

    /// 调用方已持锁。
    private func setActiveTurnLocked(_ sessionId: String, _ turnId: String?) {
        if let i = sessions.firstIndex(where: { $0.id == sessionId }) {
            sessions[i].activeTurn = turnId
        }
    }

    /// 调用方已持锁。
    private func unreadLocked() -> UInt32 {
        UInt32(inboxItems.filter { $0.status == .pending }.count)
    }

    // —— 演示场景 ——

    /// 调用方已持锁。按启动参数铺好演示数据；有「正在跑的回合」时返回它（锁外再开跑）。
    private func seedScenariosLocked() -> FakeTurnRun? {
        let now = Self.nowMs()
        if options.history { seedHistoryLocked(updatedAt: now - 5000) }
        if options.autonomyDone { seedAutonomyLocked(updatedAt: now - 4000) }
        if options.unconfirmed { seedInterruptedLocked(kind: .unconfirmed, updatedAt: now - 3000) }
        if options.interrupted { seedInterruptedLocked(kind: .interrupted, updatedAt: now - 2000) }
        if options.inbox { inboxItems = Self.demoInbox() }
        guard options.activeTurn else { return nil }
        let sid = "s_fake_active"
        sessions.append(SessionItem(id: sid, title: "正在跑的回合", updatedAt: now - 1000, frames: 0, archived: false, activeTurn: nil))
        frameStore[sid] = []
        appendFrameLocked(sid, kind: "user", text: "帮我想想周末去哪儿", at: now - 1000)
        let run = FakeTurnRun(turnId: "turn-fake-active", sessionId: sid, origin: .user, startedAt: Self.isoNow())
        runs[run.turnId] = run
        setActiveTurnLocked(sid, run.turnId)
        return run
    }

    /// 320 帧：一问一答 160 轮，回答比较长，用模型 m（窗口 32K）时水位到 Alert。
    private func seedHistoryLocked(updatedAt: UInt64) {
        let sid = "s_fake_history"
        sessions.append(SessionItem(id: sid, title: "很长的历史（320 帧）", updatedAt: updatedAt, frames: 0, archived: false, activeTurn: nil))
        frameStore[sid] = []
        let filler = String(repeating: "这是演示用的长回复，用来把上下文撑大一些，方便测试「加载更早」和换气。", count: 7)
        let base = updatedAt - 320 * 60_000
        for i in 1...160 {
            let t = base + UInt64(i - 1) * 120_000
            appendFrameLocked(sid, kind: "user", text: "第 \(i) 问：接着聊第 \(i) 件事", at: t)
            appendFrameLocked(sid, kind: "assistant", text: "第 \(i) 答：" + filler, at: t + 60_000)
        }
        if let i = sessions.firstIndex(where: { $0.id == sid }) { sessions[i].updatedAt = updatedAt }
    }

    private func seedInterruptedLocked(kind: PendingTurnKind, updatedAt: UInt64) {
        let unconfirmed = kind == .unconfirmed
        let sid = unconfirmed ? "s_fake_unconfirmed" : "s_fake_interrupted"
        let title = unconfirmed ? "结果不明的请求" : "被打断的对话"
        let ask = unconfirmed ? "再按优先级排个序" : "顺便提醒我周五交报告"
        sessions.append(SessionItem(id: sid, title: title, updatedAt: updatedAt, frames: 0, archived: false, activeTurn: nil))
        frameStore[sid] = []
        appendFrameLocked(sid, kind: "user", text: "帮我把这周的计划整理成清单", at: updatedAt - 60_000)
        appendFrameLocked(sid, kind: "assistant", text: "好的，先列一下你这周提到的事：周三开会、周五交报告。", at: updatedAt - 55_000)
        appendFrameLocked(sid, kind: "user", text: ask, at: updatedAt - 30_000)
        let last = nextSeq - 1
        pending.append(PendingTurn(
            sessionId: sid,
            turnId: "\(sid)#\(last)",
            kind: kind,
            lastSeq: last,
            at: updatedAt - 30_000,
            detail: unconfirmed ? "请求已经发出，但网络断在半路，结果不明（演示数据）" : "回合进行到一半，App 被系统结束了（演示数据）",
            sessionTitle: title,
            userPreview: ask
        ))
        if let i = sessions.firstIndex(where: { $0.id == sid }) { sessions[i].updatedAt = updatedAt }
    }

    private func seedAutonomyLocked(updatedAt: UInt64) {
        let sid = "s_fake_autonomy"
        sessions.append(SessionItem(id: sid, title: "自主回合", updatedAt: updatedAt, frames: 0, archived: false, activeTurn: nil))
        frameStore[sid] = []
        appendFrameLocked(sid, kind: "assistant", text: "（自主回合，演示）我把昨天聊的几件事整理了一下，放进了记忆账本。", at: updatedAt)
        if let i = sessions.firstIndex(where: { $0.id == sid }) { sessions[i].updatedAt = updatedAt }
    }

    private static func demoInbox() -> [InboxEntry] {
        [
            InboxEntry(
                id: "ib_fake_1", at: "2026-12-09T08:30:00+08:00", tier: "notice",
                title: "体检发现一处小问题", facts: "账本最近 3 行没有引用门牌", why: "心跳自检时发现的，不影响使用（演示数据）",
                status: .pending, auditDeadline: nil, overdue: false, charter: "pass"
            ),
            InboxEntry(
                id: "ib_fake_2", at: "2026-12-09T09:10:00+08:00", tier: "ask",
                title: "要不要把昨天的约定写成承诺？", facts: "你说过「每周日整理一次」", why: "灵魂想确认这是不是长期约定（演示数据）",
                status: .pending, auditDeadline: "2026-12-10T09:00:00+08:00", overdue: false, charter: "ask"
            ),
        ]
    }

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
            return Readiness(ready: false, provider: pid, model: model, reason: "协议还没做", reasoningEffort: selectedEffort)
        }
        let hasKey = p.keyStatus == .stored || p.keyStatus == .notNeeded
        return Readiness(ready: hasKey, provider: pid, model: model, reason: hasKey ? nil : "还没有 API Key", reasoningEffort: selectedEffort)
    }

    // —— 状态与首启 ——

    func status() async throws -> AppStatus {
        locked {
            AppStatus(
                onboardingDone: onboarded,
                ledgerName: ledgerName,
                ledgerRows: UInt64(ledger.count),
                llm: readinessLocked(),
                readOnly: readOnly,
                activeTurns: UInt32(runs.count),
                pendingResolutions: UInt32(pending.count),
                unreadInbox: unreadLocked()
            )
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
                throw EngineError(message: "Base URL 要以 http:// 或 https:// 开头", code: "INVALID_INPUT", field: "baseUrl")
            }
            let proto = draft.proto.isEmpty ? "openai" : draft.proto
            guard ["openai", "anthropic", "gemini"].contains(proto) else {
                throw EngineError(message: "\(proto) 协议在手机端还没实现", code: "PROTOCOL_NOT_IMPLEMENTED", field: "protocol")
            }
            // 回环地址不看协议都免 key（同 soul-llm is_keyless）
            let local = url.contains("127.0.0.1") || url.contains("localhost")
            let hasKey = !(draft.apiKey ?? "").isEmpty
            let old = providerList.first { $0.id == draft.id }
            var keyStatus: KeyStatus = hasKey ? .stored : (local ? .notNeeded : .missing)
            if !hasKey, let o = old, o.keyStatus == .stored { keyStatus = .stored }
            let item = ProviderItem(
                id: draft.id, name: draft.name, proto: proto, protocolSupported: true,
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

    func selectModel(provider: String, model: String, reasoningEffort: String?) async throws -> Readiness {
        try locked {
            guard providerList.contains(where: { $0.id == provider }) else { throw EngineError(message: "找不到：\(provider)") }
            if let e = reasoningEffort, !["off", "low", "medium", "high", "max"].contains(e) {
                throw Self.invalid("reasoningEffort", "思考挡位只能是 off / low / medium / high / max")
            }
            selectedProvider = provider
            selectedModel = model
            selectedEffort = reasoningEffort
            return readinessLocked()
        }
    }

    // —— 模型能力 ——

    func modelProfile(provider: String, model: String) async throws -> ModelProfile {
        try locked {
            guard providerList.contains(where: { $0.id == provider }) else { throw Self.notFound("供应商 \(provider)") }
            let m = model.trimmingCharacters(in: .whitespacesAndNewlines)
            if m.isEmpty || m.count > 160 || m.contains("\n") {
                throw Self.invalid("model", "模型名不能为空、不能超过 160 字、不能换行")
            }
            return profileLocked(provider: provider, model: m)
        }
    }

    func setModelOverride(_ customization: ModelCustomization) async throws -> ModelProfile {
        try locked {
            try writableLocked(ledgerWrite: false)
            guard providerList.contains(where: { $0.id == customization.provider }) else { throw Self.notFound("供应商 \(customization.provider)") }
            let c = customization
            if let w = c.contextWindow, w < 2048 || w > 10_000_000 {
                throw Self.invalid("contextWindow", "上下文窗口要在 2048–10000000")
            }
            if let x = c.maxOutputTokens, x < 256 || x > 1_048_576 {
                throw Self.invalid("maxOutputTokens", "输出上限要在 256–1048576")
            }
            if let es = c.reasoningEfforts, es.contains(where: { !["low", "medium", "high", "max"].contains($0) }) {
                throw Self.invalid("reasoningEfforts", "思考挡位只能是 low / medium / high / max")
            }
            if let d = c.defaultReasoningEffort, !["off", "low", "medium", "high", "max"].contains(d) {
                throw Self.invalid("defaultReasoningEffort", "默认挡位只能是 off / low / medium / high / max")
            }
            let key = "\(c.provider)/\(c.model)"
            let empty = c.contextWindow == nil && c.maxOutputTokens == nil && c.supportsVision == nil && c.supportsReasoning == nil
                && c.reasoningEfforts == nil && c.defaultReasoningEffort == nil && c.disableThinkingCompat == nil
            overrides[key] = empty ? nil : c
            return profileLocked(provider: c.provider, model: c.model)
        }
    }

    func clearModelOverride(provider: String, model: String) async throws -> ModelProfile {
        try locked {
            try writableLocked(ledgerWrite: false)
            guard providerList.contains(where: { $0.id == provider }) else { throw Self.notFound("供应商 \(provider)") }
            overrides["\(provider)/\(model)"] = nil
            return profileLocked(provider: provider, model: model)
        }
    }

    /// 调用方已持锁。演示用的能力表（m 收图、能思考，窗口 32K；m2 都不行，窗口 8K），再叠上覆写。
    private func profileLocked(provider: String, model: String) -> ModelProfile {
        var vision = false
        var reasoning = false
        var efforts: [String] = []
        var defaultEffort = "off"
        var window: UInt64 = 1_048_576
        var source = WindowOrigin.fallback
        var limit: UInt32? = nil
        switch model {
        case "m":
            vision = !options.visionOff
            reasoning = true
            efforts = ["low", "medium", "high", "max"]
            defaultEffort = "medium"
            window = 32_768
            source = .preset
            limit = 8192
        case "m2":
            window = 8192
            source = .preset
            limit = 4096
        case "deepseek-chat":
            window = 131_072
            source = .preset
            limit = 8192
        case "deepseek-reasoner":
            reasoning = true
            efforts = ["low", "medium", "high"]
            defaultEffort = "high"
            window = 131_072
            source = .preset
            limit = 65_536
        case "claude-sonnet-5-5":
            vision = true
            reasoning = true
            efforts = ["low", "medium", "high", "max"]
            defaultEffort = "medium"
            window = 200_000
            source = .preset
            limit = 64_000
        default:
            break
        }
        var maxOut: UInt32 = 4096
        let ov = overrides["\(provider)/\(model)"]
        if let o = ov {
            if let w = o.contextWindow {
                window = w
                source = .user
            }
            if let x = o.maxOutputTokens { maxOut = x }
            if let v = o.supportsVision { vision = v }
            if let es = o.reasoningEfforts {
                efforts = es
                reasoning = !es.isEmpty
            }
            if let r = o.supportsReasoning { reasoning = r }
            if let d = o.defaultReasoningEffort { defaultEffort = d }
        }
        if !reasoning {
            efforts = []
            defaultEffort = "off"
        }
        return ModelProfile(
            provider: provider, model: model, name: model,
            contextWindow: window, windowSource: source,
            maxOutputTokens: maxOut, maxOutputLimit: limit,
            supportsVision: vision, supportsReasoning: reasoning,
            reasoningEfforts: efforts, defaultReasoningEffort: defaultEffort,
            disableThinkingCompat: ov?.disableThinkingCompat ?? false,
            budgetTokens: Self.budget(window: window, maxOut: UInt64(maxOut)),
            customization: ov
        )
    }

    /// 有效预算（同 §1.10）：窗口 × 0.8 − 输出预留 − 安全余量，不低于下限，再和 40000 取小。
    private static func budget(window: UInt64, maxOut: UInt64) -> UInt64 {
        let w = Double(window)
        let reserve = min(w * 0.35, Double(maxOut))
        let margin = min(w * 0.20, 4096)
        let floor = min(w * 0.5, 4096)
        let b = max(w * 0.8 - reserve - margin, floor)
        return min(UInt64(b), 40_000)
    }

    // —— 会话 ——

    func listSessions() async throws -> [SessionItem] {
        locked { sessions.filter { !$0.archived }.sorted { $0.updatedAt > $1.updatedAt } }
    }

    func createSession(title: String?) async throws -> SessionItem {
        try locked {
            try writableLocked(ledgerWrite: false)
            let s = SessionItem(id: "s_fake\(nextSession)", title: title, updatedAt: Self.nowMs(), frames: 0, archived: false, activeTurn: nil)
            nextSession += 1
            sessions.append(s)
            frameStore[s.id] = []
            return s
        }
    }

    func deleteSession(id: String) async throws {
        try locked {
            if busyLocked(id) {
                throw EngineError(message: "正忙：这个会话有回合在跑，等它结束再操作", code: EngineErrorCode.turnActive)
            }
            sessions.removeAll { $0.id == id }
            frameStore[id] = nil
            frameImages[id] = nil
            pending.removeAll { $0.sessionId == id }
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

    func frameImage(sessionId: String, seq: UInt64, index: UInt32) async throws -> StoredImage {
        try locked {
            guard let images = frameImages[sessionId]?[seq], Int(index) < images.count else {
                throw Self.notFound("\(sessionId)#\(seq) 的第 \(index) 张图")
            }
            return images[Int(index)]
        }
    }

    /// 调用方已持锁。at 不给就是现在。
    private func appendFrameLocked(
        _ sessionId: String, kind: String, text: String, subKind: String? = nil, toolName: String? = nil,
        steer: Bool = false, images: UInt32 = 0, at: UInt64? = nil
    ) {
        let f = FrameItem(seq: nextSeq, kind: kind, subKind: subKind, t: at ?? Self.nowMs(), text: text, toolName: toolName, steer: steer, images: images)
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

    func startTurn(sessionId: String, text: String, images: [ImageAttachment]) async throws -> LiveTurn {
        try ImageLimits.check(images)
        let run: FakeTurnRun = try locked {
            guard frameStore[sessionId] != nil else { throw EngineError(message: "找不到：会话 \(sessionId)", code: EngineErrorCode.notFound) }
            try writableLocked(ledgerWrite: false)
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && images.isEmpty {
                throw Self.invalid("text", "消息不能为空")
            }
            if busyLocked(sessionId) {
                throw EngineError(message: "正忙：这个会话里已经有回合在跑", code: EngineErrorCode.turnActive)
            }
            let r = readinessLocked()
            guard r.ready else {
                throw EngineError(message: "还没配好模型：\(r.reason ?? "先在「设置 → 模型与供应商」选一个能用的模型")", code: "LLM_NOT_READY")
            }
            if !images.isEmpty && !profileLocked(provider: r.provider, model: r.model).supportsVision {
                throw EngineError(
                    message: "当前模型 \(r.provider)/\(r.model) 不收图片；可以换一个能看图的模型，或者在模型设置里打开图片识别",
                    code: EngineErrorCode.modelNoVision,
                    field: "images"
                )
            }
            appendFrameLocked(sessionId, kind: "user", text: text, images: UInt32(images.count))
            if !images.isEmpty {
                frameImages[sessionId, default: [:]][nextSeq - 1] = images.map {
                    StoredImage(mime: ImageLimits.normalizedMime($0.mime), data: $0.data)
                }
            }
            // 直接发新消息 = 放弃这个会话里的中断
            pending.removeAll { $0.sessionId == sessionId }
            let run = FakeTurnRun(turnId: "turn-fake-\(nextTurn)", sessionId: sessionId, origin: .user, startedAt: Self.isoNow())
            nextTurn += 1
            runs[run.turnId] = run
            setActiveTurnLocked(sessionId, run.turnId)
            return run
        }
        let updates = run.attach(replay: false)
        startRun(run, text: text, script: FakeScript.from(text: text))
        signals.send(.pendingChanged)
        return LiveTurn(control: run, updates: updates)
    }

    /// 开跑一个回合：登记开始、发 turnStarted、起脚本任务。
    private func startRun(_ run: FakeTurnRun, text: String, script: FakeScript) {
        tracker.began(turnId: run.turnId, sessionId: run.sessionId, origin: run.origin)
        signals.send(.turnStarted(RunningTurn(turnId: run.turnId, sessionId: run.sessionId, origin: run.origin, startedAt: run.startedAt)))
        let sid = run.sessionId
        run.onSteer = { [weak self] s in
            guard let self = self else { return }
            self.locked { self.appendFrameLocked(sid, kind: "user", text: s, steer: true) }
        }
        run.setTask(Task { [weak self] in
            await self?.play(run, text: text, script: script)
        })
    }

    /// 回合脚本。没有记号时和以前的演示完全一样。
    private func play(_ run: FakeTurnRun, text: String, script: FakeScript) async {
        let turnId = run.turnId
        let sid = run.sessionId
        var steps: UInt32 = 1
        var calls: [ToolRun] = []
        var note = ""
        run.emit(.phase(.requesting(step: 1)))
        await Self.pause(200)
        run.emit(.reasoning("先想一想："))
        run.emit(.reasoning("用户说的是「\(text.prefix(20))」，翻一下记忆再回答。"))
        if script.ask && !Task.isCancelled {
            let ask = AskPrompt(id: "ask-\(turnId)", question: "要我把这件事记进记忆账本吗？", options: ["记下来", "先不用"], allowFreeText: true)
            run.emit(.phase(.waitingUser))
            run.emit(.ask(ask))
            signals.send(.attention(AttentionEvent(type: .askUser, sessionId: sid, turnId: turnId, title: "灵魂在等你回答", preview: ask.question)))
            let reply = await run.waitAnswer()
            switch reply {
            case let .choice(i):
                let picked = (i >= 0 && i < ask.options.count) ? ask.options[i] : "第 \(i + 1) 项"
                note += "（你选了「\(picked)」）"
            case let .text(t):
                note += "（你说：\(t)）"
            case .dismissed:
                note += "（你没回答，先不记）"
            }
            steps += 1
            run.emit(.phase(.requesting(step: steps)))
        }
        if script.approve && !Task.isCancelled {
            let args = "{\"type\":\"fact\",\"text\":\"\(text.prefix(20))\"}"
            let req = ApprovalPrompt(id: "approval-\(turnId)", tool: "soul_ledger_write", level: "L2", argsPreview: args, expiresInSec: 300)
            run.emit(.phase(.waitingApproval))
            run.emit(.approval(req))
            signals.send(.attention(AttentionEvent(type: .approval, sessionId: sid, turnId: turnId, title: "有一个操作需要你批准", preview: "soul_ledger_write（L2）：\(args)")))
            let allowed = await run.waitApproval()
            var write = ToolRun(id: "call-write-\(turnId)", name: "soul_ledger_write", args: args, result: nil, status: .running, durationMs: nil, level: "L2")
            if allowed {
                run.emit(.phase(.runningTool(step: steps, tool: write.name)))
                run.emit(.tool(write))
                await Self.pause(200)
                write.status = .ok
                write.result = "已写入（演示，没有真的写账本）"
                write.durationMs = 200
                note += "（按你批准的写好了）"
            } else {
                write.status = .denied
                write.result = "你拒绝了这次写入"
                note += "（你没批准，就不写了）"
            }
            run.emit(.tool(write))
            calls.append(write)
        }
        let toolArgs = "{\"query\":\"\(text.prefix(20))\"}"
        var tool = ToolRun(id: "call-\(turnId)", name: "soul_echo_search", args: toolArgs, result: nil, status: .running, durationMs: nil, level: "L1")
        run.emit(.phase(.runningTool(step: steps, tool: tool.name)))
        run.emit(.tool(tool))
        await Self.pause(300)
        tool.status = .ok
        tool.result = "没有找到相关的旧记忆"
        tool.durationMs = 300
        run.emit(.tool(tool))
        calls.append(tool)
        steps += 1
        run.emit(.phase(.streaming(step: steps)))
        var reply = script.resume
            ? "接着上次没做完的继续：\(text)。这是演示引擎的续跑回复。"
            : "收到：\(text)。这是演示引擎的回复，接上真引擎以后，就是灵魂自己在说话了。"
        reply += note
        if script.md {
            reply += "\n\n## 演示\n\n```swift\nlet greeting = \"你好\"\nprint(greeting)\n```\n\n| 项 | 值 |\n|---|---|\n| 步数 | 1 |\n"
        }
        if script.slow {
            reply += String(repeating: "（慢速演示：每一小段停一会儿，方便测试切后台和接回）", count: 2)
        }
        var said = ""
        for piece in Self.pieces(reply) {
            if Task.isCancelled { break }
            said += piece
            run.emit(.text(piece))
            await Self.pause(script.slow ? 400 : 60)
        }
        run.emit(.usage(TurnUsage(promptTokens: 1200, completionTokens: UInt64(said.count), cachedTokens: 800, reasoningTokens: 40, calls: steps)))
        let cancelled = Task.isCancelled
        var end: TurnEnd = cancelled ? .cancelled : .completed
        if !cancelled && script.fail { end = .failed("HTTP_500：演示用的失败（服务商返回 500）") }
        if !cancelled && script.unconfirmed { end = .unconfirmed }
        let leavesPending = end == .unconfirmed
        locked {
            for c in calls {
                appendFrameLocked(sid, kind: "tool_call", text: c.args, toolName: c.name)
                appendFrameLocked(sid, kind: "tool_result", text: c.result ?? "", toolName: c.name)
            }
            if !said.isEmpty { appendFrameLocked(sid, kind: "assistant", text: said) }
            if leavesPending {
                let last = nextSeq - 1
                let title = sessions.first(where: { $0.id == sid })?.title
                pending.append(PendingTurn(
                    sessionId: sid, turnId: "\(sid)#\(last)", kind: .unconfirmed, lastSeq: last, at: Self.nowMs(),
                    detail: "请求已经发出，但网络断在半路，结果不明（演示）", sessionTitle: title, userPreview: String(text.prefix(80))
                ))
            }
            runs[turnId] = nil
            setActiveTurnLocked(sid, nil)
        }
        run.finish(end)
        if let ev = tracker.finished(turnId: turnId, outcome: end, steps: steps, sessionIdHint: sid) {
            signals.send(.turnEnded(ev))
        }
        if leavesPending { signals.send(.pendingChanged) }
    }

    // —— 中断、接回 ——

    func pendingResolutions() async -> [PendingTurn] {
        locked { pending }
    }

    func resolveInterrupted(sessionId: String, action: ResolveAction) async throws -> LiveTurn? {
        let resumed: (FakeTurnRun, String)? = try locked {
            guard frameStore[sessionId] != nil else { throw Self.notFound("会话 \(sessionId)") }
            try writableLocked(ledgerWrite: false)
            if busyLocked(sessionId) {
                throw EngineError(message: "正忙：这个会话有回合在跑，等它结束再操作", code: EngineErrorCode.turnActive)
            }
            guard let p = pending.first(where: { $0.sessionId == sessionId }) else { return nil }
            if action == .resume {
                // 先确认能发，再记处理（同引擎）
                let r = readinessLocked()
                guard r.ready else {
                    throw EngineError(message: "还没配好模型：\(r.reason ?? "当前供应商还没配好")", code: EngineErrorCode.providerUnconfigured)
                }
            }
            pending.removeAll { $0.sessionId == sessionId }
            guard action == .resume else { return nil }
            let run = FakeTurnRun(turnId: "turn-fake-\(nextTurn)", sessionId: sessionId, origin: .resume, startedAt: Self.isoNow())
            nextTurn += 1
            runs[run.turnId] = run
            setActiveTurnLocked(sessionId, run.turnId)
            return (run, p.userPreview ?? "上次的请求")
        }
        signals.send(.pendingChanged)
        guard let pair = resumed else { return nil }
        let run = pair.0
        let updates = run.attach(replay: false)
        startRun(run, text: pair.1, script: FakeScript(resume: true))
        return LiveTurn(control: run, updates: updates)
    }

    func activeTurns() async -> [RunningTurn] {
        locked {
            runs.values
                .map { RunningTurn(turnId: $0.turnId, sessionId: $0.sessionId, origin: $0.origin, startedAt: $0.startedAt) }
                .sorted { ($0.startedAt, $0.turnId) < ($1.startedAt, $1.turnId) }
        }
    }

    func attachTurn(turnId: String) async throws -> LiveTurn {
        let run: FakeTurnRun? = locked { runs[turnId] }
        guard let r = run else { throw Self.notFound("回合 \(turnId) 已经结束了") }
        return LiveTurn(control: r, updates: r.attach(replay: true))
    }

    func cancelTurn(turnId: String) async throws {
        let run: FakeTurnRun? = locked { runs[turnId] }
        guard let r = run else { throw Self.notFound("回合 \(turnId)") }
        r.cancel()
    }

    func noteUserActivity(sessionId: String) async {}

    // —— 换气 ——

    /// 估算 token：UTF-16 长度 ÷ 2.2，向上取整（同 §1.10 的水位口径）。
    private static func tokens<S: Sequence>(_ frames: S) -> UInt64 where S.Element == FrameItem {
        let units = frames.reduce(0) { $0 + $1.text.utf16.count }
        return UInt64((Double(units) / 2.2).rounded(.up))
    }

    func contextVitals(sessionId: String) async throws -> ContextUsage {
        try locked {
            guard let all = frameStore[sessionId] else { throw Self.notFound("会话 \(sessionId)") }
            let r = readinessLocked()
            let prof = profileLocked(provider: r.provider, model: r.model)
            let from = all.lastIndex(where: { $0.kind == "summary" }) ?? 0
            let slice = all[from...]
            let est = Self.tokens(slice)
            let ratio = min(1.5, Double(est) / Double(max(1, prof.contextWindow)))
            let level: ContextUsageLevel = ratio >= 0.80 ? .emergency : (ratio >= 0.60 ? .alert : (ratio >= 0.45 ? .warn : .ok))
            return ContextUsage(
                sessionId: sessionId, provider: r.provider, model: r.model,
                estimatedTokens: est, windowTokens: prof.contextWindow, windowSource: prof.windowSource,
                budgetTokens: prof.budgetTokens, usageRatio: ratio, level: level,
                watermarkWarn: 0.45, watermarkAlert: 0.60, watermarkEmergency: 0.80,
                frameCount: UInt32(slice.count),
                lastCheckpointSeq: all.last(where: { $0.kind == "summary" && $0.subKind == "native-checkpoint" })?.seq,
                calibrated: false,
                canCompact: level == .alert || level == .emergency
            )
        }
    }

    func compactSession(sessionId: String, useModel: Bool) async throws -> CompactResult {
        if useModel { await Self.pause(600) }
        return try locked {
            guard let all = frameStore[sessionId] else { throw Self.notFound("会话 \(sessionId)") }
            try writableLocked(ledgerWrite: false)
            if busyLocked(sessionId) {
                throw EngineError(message: "正忙：这个会话有回合在跑或正在换气，等它结束再换气", code: EngineErrorCode.turnActive)
            }
            let start = all.lastIndex(where: { $0.kind == "summary" }).map { $0 + 1 } ?? 0
            let live = Array(all[start...])
            let keep = 12
            let before = Self.tokens(live)
            guard live.count >= keep + 8 else {
                return CompactResult(
                    compacted: false, reason: "below-min-frames",
                    compactedFrames: 0, keptTailFrames: UInt32(live.count),
                    beforeTokens: before, afterTokens: before, savedTokens: 0, usedModel: false
                )
            }
            let covered = Array(live.dropLast(keep))
            let tail = Array(live.suffix(keep))
            let reason = useModel ? "manual-compact" : "manual-lung-huanqi"
            let topics = covered.filter { $0.kind == "user" }.suffix(5).map { "「\($0.text.prefix(16))」" }.joined(separator: "、")
            let summary = "## 检查点（演示）\n前面 \(covered.count) 帧聊了：\(topics)\n原文还在，可以凭门牌回取。"
            appendFrameLocked(sessionId, kind: "summary", text: summary, subKind: "native-checkpoint")
            let summarySeq = nextSeq - 1
            let after = Self.tokens(tail) + Self.tokens([FrameItem(seq: summarySeq, kind: "summary", subKind: nil, t: 0, text: summary, toolName: nil, steer: false)])
            let saved = before > after ? before - after : 0
            appendFrameLocked(
                sessionId, kind: "event",
                text: "[换气检查点压缩] reason=\(reason) 压缩 \(covered.count) 帧，节省约 \(saved) tokens，检查点 seq=\(summarySeq)",
                subKind: "huanqi-native-compact"
            )
            return CompactResult(
                compacted: true, reason: reason,
                summarySeq: summarySeq, coveredFromSeq: covered.first?.seq, coveredToSeq: covered.last?.seq, tailStartSeq: tail.first?.seq,
                compactedFrames: UInt32(covered.count), keptTailFrames: UInt32(tail.count),
                beforeTokens: before, afterTokens: after, savedTokens: saved,
                usedModel: useModel, degradeReason: nil
            )
        }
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

    func ledgerAppend(_ note: LedgerNote) async throws -> LedgerRow {
        try locked {
            try writableLocked(ledgerWrite: true)
            let text = note.text.trimmingCharacters(in: .whitespacesAndNewlines)
            if text.isEmpty { throw Self.invalid("text", "正文不能为空") }
            let types: Set<String> = ["fact", "gain", "loss", "promise", "lead", "shelved", "persona", "container"]
            guard types.contains(note.entryType) else { throw Self.invalid("entryType", "不认识的条目类型：\(note.entryType)") }
            var ref: String? = nil
            if let raw = note.ledgerRef?.trimmingCharacters(in: .whitespaces), !raw.isEmpty {
                // 门牌只认「墨:<行号>」，而且那一行要存在（真引擎的闸门更细，这里只演示）
                let prefix = "墨:"
                guard raw.hasPrefix(prefix), let n = UInt64(raw.dropFirst(prefix.count)), n >= 1, n <= UInt64(ledger.count) else {
                    throw EngineError(message: "被闸门拦下（REF_INVALID）：引用要写门牌「墨:<行号>」，而且那一行要存在", code: "REF_INVALID")
                }
                ref = raw
            }
            let row = LedgerRow(
                rowId: UInt64(ledger.count + 1), t: Self.isoNow(), entryType: note.entryType, text: text,
                ledgerRef: ref, byUser: true, imported: false, origin: nil, legacyLine: nil
            )
            ledger.append(row)
            return row
        }
    }

    // —— 收件箱 ——

    func inbox(includeDone: Bool) async -> [InboxEntry] {
        locked { inboxItems.filter { includeDone || $0.status == .pending || $0.status == .blocked } }
    }

    func inboxAck(id: String) async throws {
        let unread: UInt32 = try locked {
            try writableLocked(ledgerWrite: false)
            guard let i = inboxItems.firstIndex(where: { $0.id == id }) else { throw Self.notFound("收件箱 \(id)") }
            inboxItems[i].status = .seen
            return unreadLocked()
        }
        signals.send(.inboxChanged(unread: unread))
    }

    func inboxReply(id: String?, text: String) async throws {
        let unread: UInt32 = try locked {
            try writableLocked(ledgerWrite: false)
            let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
            if t.isEmpty { throw Self.invalid("text", "回复不能为空") }
            if let id = id {
                guard let i = inboxItems.firstIndex(where: { $0.id == id }) else { throw Self.notFound("收件箱 \(id)") }
                inboxItems[i].status = .replied
            } else {
                inboxItems.append(InboxEntry(
                    id: "ib_fake_note_\(nextNote)", at: Self.isoNow(), tier: "note", title: "你的留言", facts: t,
                    why: "你在收件箱里给灵魂留的话（演示）", status: .replied, auditDeadline: nil, overdue: false, charter: nil
                ))
                nextNote += 1
            }
            return unreadLocked()
        }
        signals.send(.inboxChanged(unread: unread))
    }

    // —— 导出 ——

    func exportBundle() async throws -> ExportResult {
        await Self.pause(300)
        if options.exportBlocked {
            return ExportResult(
                path: nil, files: 0, bytes: 0, excluded: [],
                blocked: [
                    SecretHit(location: "config/providers.json:3", kind: "api-key"),
                    SecretHit(location: "hub/notes/2026-12-08.md:12", kind: "bearer-token"),
                ]
            )
        }
        let info: (Int, String) = locked { (ledger.count, ledgerName) }
        let body = "AgentSoul 演示导出（假引擎，不是真的导出包）\n账本：\(info.1)，\(info.0) 行\n"
        let data = Data(body.utf8)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("agentsoul-fake-\(Self.nowMs()).tar")
        do {
            try data.write(to: url)
        } catch {
            throw EngineError(message: "磁盘读写失败：\(error.localizedDescription)")
        }
        return ExportResult(path: url.path, files: 3, bytes: UInt64(data.count), excluded: ["cache/", "logs/"], blocked: [])
    }

    // —— 心跳与平台 ——

    func heartbeat(_ reason: HeartbeatReason, deadlineMs: UInt64?) async -> HeartbeatResult {
        await Self.pause(reason == .manual ? 400 : 50)
        let state: (Int, ReadOnlyInfo?) = locked {
            heartbeats += 1
            return (heartbeats, readOnly)
        }
        let result: HeartbeatResult
        if let ro = state.1, ro.scope == .whole {
            result = HeartbeatResult(runId: nil, ran: false, skipped: "整体只读：\(ro.reason)", resumed: false, steps: [], autonomy: nil)
        } else {
            result = HeartbeatResult(
                runId: "hb-fake-\(state.0)", ran: true, skipped: nil, resumed: false,
                steps: [
                    HeartbeatStep(step: "S1 体检", status: "ok", ms: 12, note: "演示"),
                    HeartbeatStep(step: "S2 收件箱", status: "ok", ms: 3, note: "演示"),
                    HeartbeatStep(step: "S3 账本校验", status: "ok", ms: 8, note: "演示"),
                ],
                autonomy: nil
            )
        }
        signals.send(.heartbeat(result))
        return result
    }

    func heartbeatPolicy() async -> HeartbeatPlan {
        HeartbeatPlan(periodicMinutes: 360, flexMinutes: 60, autonomyEnabled: false, autonomyPeriodicMinutes: 30)
    }

    func setAppVisible(_ visible: Bool) async {}

    func reportPlatform(_ facts: PlatformFacts) async {}

    // —— 提示音与语音播报 ——

    func notifySettings() async -> NotifyPrefs {
        locked { notifyPrefs }
    }

    func setNotifySettings(_ prefs: NotifyPrefs) async throws -> NotifyPrefs {
        try locked {
            try writableLocked(ledgerWrite: false)
            var p = prefs
            if p.volume > 100 { throw Self.invalid("volume", "音量要在 0–100") }
            if p.cooldownSec > 3600 { throw Self.invalid("cooldownSec", "冷却要在 0–3600 秒") }
            p.attention.text = p.attention.text.trimmingCharacters(in: .whitespacesAndNewlines)
            p.done.text = p.done.text.trimmingCharacters(in: .whitespacesAndNewlines)
            for (name, e) in [("attention", p.attention), ("done", p.done)] {
                if e.minTurnSec > 86_400 { throw Self.invalid("\(name).minTurnSec", "最短时长要在 0–86400 秒") }
                if e.text.count > 500 { throw Self.invalid("\(name).text", "播报文字最多 500 字") }
                if e.mode == .tts && e.text.isEmpty { throw Self.invalid("\(name).text", "选了念文字，文字就不能空") }
            }
            if p.tts.local.rate < -10 || p.tts.local.rate > 10 { throw Self.invalid("tts.local.rate", "语速要在 -10–10") }
            if p.tts.local.volume > 100 { throw Self.invalid("tts.local.volume", "音量要在 0–100") }
            let url = p.tts.api.baseUrl.trimmingCharacters(in: .whitespaces)
            if !url.isEmpty && !(url.hasPrefix("http://") || url.hasPrefix("https://")) {
                throw Self.invalid("tts.api.baseUrl", "地址要以 http:// 或 https:// 开头")
            }
            p.tts.api.baseUrl = url
            p.tts.breezeblue.stability = (min(1, max(0, p.tts.breezeblue.stability)) * 100).rounded() / 100
            p.tts.breezeblue.similarityBoost = (min(1, max(0, p.tts.breezeblue.similarityBoost)) * 100).rounded() / 100
            notifyPrefs = p
            return p
        }
    }

    func notifyStatus() async -> NotifyKeys {
        locked {
            NotifyKeys(
                apiHasKey: apiKeyStored, breezeblueHasKey: breezeKeyStored,
                apiKeyNeedsReentry: false, breezeblueKeyNeedsReentry: false,
                presets: Self.voicePresets
            )
        }
    }

    func setTtsKey(_ voice: VoiceEngine, key: String) async throws {
        try locked {
            try writableLocked(ledgerWrite: false)
            if voice == .local { throw Self.invalid("engine", "本机语音不需要密钥") }
            let k = key.trimmingCharacters(in: .whitespaces)
            if k.isEmpty { throw Self.invalid("key", "密钥是空的；要清除请用「清除密钥」") }
            if voice == .api { apiKeyStored = true } else { breezeKeyStored = true }
        }
    }

    func clearTtsKey(_ voice: VoiceEngine) async throws {
        try locked {
            try writableLocked(ledgerWrite: false)
            if voice == .local { throw Self.invalid("engine", "本机语音不需要密钥") }
            if voice == .api { apiKeyStored = false } else { breezeKeyStored = false }
        }
    }

    func notifyTest(_ kind: CueKind) async -> SoundCue {
        locked {
            let s = notifyPrefs
            let ev = kind == .done ? s.done : s.attention
            return SoundCue(
                kind: kind, title: "测试提示音",
                text: kind == .done ? "这是一条「任务完成」的测试" : "这是一条「需要你操作」的测试",
                speak: (ev.mode == .tts && !ev.text.isEmpty) ? ev.text : nil,
                engine: s.tts.engine, volume: s.volume, test: true
            )
        }
    }

    func notifyChimeWav(_ kind: CueKind) async -> Data {
        Self.chimeWav(kind)
    }

    func notifySynthesize(text: String) async throws -> Data {
        let engine: VoiceEngine = locked { notifyPrefs.tts.engine }
        if engine == .local {
            throw EngineError(message: "还没配好模型：本机语音由系统合成，不经过这里", code: "TTS_LOCAL")
        }
        if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            throw Self.invalid("text", "要合成的文字是空的")
        }
        await Self.pause(200)
        return Self.chimeWav(.done)
    }

    func notifyTurnEnded(_ event: TurnEndedEvent) async -> SoundCue? {
        locked {
            let kind: CueKind
            let line: String
            switch event.outcome {
            case .completed:
                kind = .done
                line = "这一轮做完了（用时 \(Int(event.durationSec.rounded())) 秒）"
            case .cancelled, .interrupted:
                return nil
            case .failed:
                kind = .attention
                line = "这一轮出错停下了，去对话页看看原因"
            case .unconfirmed:
                kind = .attention
                line = "网络断在半路，这一轮结果不明 —— 要不要重发由你决定"
            case .stepLimit:
                kind = .attention
                line = "到了步数上限，停在半路了 —— 要接着做就点「继续」"
            case .loopFused:
                kind = .attention
                line = "同一个工具反复调用没有进展，已经自动停下，等你看一眼"
            }
            if kind == .done && event.origin == .autonomy && !notifyPrefs.includeAutonomy { return nil }
            let ev = kind == .done ? notifyPrefs.done : notifyPrefs.attention
            if event.durationSec < Double(ev.minTurnSec) { return nil }
            return cueLocked(kind, title: kind == .done ? "任务完成" : "需要你来处理", text: line)
        }
    }

    func notifyAttention(_ event: AttentionEvent) async -> SoundCue? {
        locked {
            cueLocked(.attention, title: event.title.isEmpty ? "需要你来处理" : event.title, text: event.preview)
        }
    }

    /// 调用方已持锁。查总开关、这一类的开关和冷却；通过就占住冷却并给出提示（同引擎 notify.rs 的 emit）。
    private func cueLocked(_ kind: CueKind, title: String, text: String) -> SoundCue? {
        let s = notifyPrefs
        let ev = kind == .done ? s.done : s.attention
        guard s.enabled, ev.enabled else { return nil }
        let key = kind == .done ? "done" : "attention"
        let now = ProcessInfo.processInfo.systemUptime
        if let last = lastCue[key], now - last < Double(s.cooldownSec) { return nil }
        lastCue[key] = now
        return SoundCue(
            kind: kind, title: String(title.prefix(60)), text: String(text.prefix(160)),
            speak: (ev.mode == .tts && !ev.text.isEmpty) ? ev.text : nil,
            engine: s.tts.engine, volume: s.volume, test: false
        )
    }

    /// 语音接口的一键模板（演示值，不含密钥）。
    private static let voicePresets: [VoicePreset] = [
        VoicePreset(provider: .openai, name: "OpenAI 兼容", baseUrl: "https://api.openai.com/v1", model: "tts-1", voice: "alloy", format: .mp3, note: "也适用于兼容 OpenAI 语音接口的中转站"),
        VoicePreset(provider: .fish, name: "Fish Audio", baseUrl: "https://api.fish.audio", model: "speech-1.5", voice: "", format: .mp3, note: "voice 填音色模型 ID"),
        VoicePreset(provider: .cosyvoice, name: "CosyVoice（自建）", baseUrl: "http://127.0.0.1:50000", model: "", voice: "中文女", format: .wav, note: "局域网自建服务"),
        VoicePreset(provider: .gptsovits, name: "GPT-SoVITS（自建）", baseUrl: "http://127.0.0.1:9880", model: "", voice: "", format: .wav, note: "局域网自建服务"),
        VoicePreset(provider: .doubao, name: "豆包语音", baseUrl: "https://openspeech.bytedance.com", model: "", voice: "", format: .mp3, note: "需要火山引擎的应用 ID 和密钥"),
    ]

    /// 演示用的提示音：16-bit 单声道 22.05kHz 正弦短音（attention 上扬两声，done 下行三声）。
    static func chimeWav(_ kind: CueKind) -> Data {
        let rate = 22_050
        let notes: [(Double, Double)] = kind == .attention
            ? [(659.25, 0.18), (880.0, 0.30)]
            : [(783.99, 0.18), (659.25, 0.18), (523.25, 0.36)]
        var samples: [Int16] = []
        for (freq, dur) in notes {
            let n = Int(Double(rate) * dur)
            for i in 0..<n {
                let t = Double(i) / Double(rate)
                let v = sin(2 * Double.pi * freq * t) * exp(-t / (dur * 0.5)) * 0.5
                samples.append(Int16(max(-1, min(1, v)) * 32_767))
            }
        }
        var d = Data()
        func put(_ s: String) { d.append(contentsOf: Array(s.utf8)) }
        func le(_ x: UInt32, _ count: Int) {
            for i in 0..<count { d.append(UInt8((x >> (8 * UInt32(i))) & 0xFF)) }
        }
        let dataBytes = UInt32(samples.count * 2)
        put("RIFF")
        le(36 + dataBytes, 4)
        put("WAVE")
        put("fmt ")
        le(16, 4)
        le(1, 2) // PCM
        le(1, 2) // 单声道
        le(UInt32(rate), 4)
        le(UInt32(rate * 2), 4)
        le(2, 2)
        le(16, 2)
        put("data")
        le(dataBytes, 4)
        for s in samples { le(UInt32(UInt16(bitPattern: s)), 2) }
        return d
    }

    // —— 引擎事件 ——

    func readOnlyState() async -> ReadOnlyInfo? {
        locked { readOnly }
    }

    func events() -> AsyncStream<EngineSignal> {
        let stream = signals.stream()
        scheduleScriptedEvents()
        return stream
    }

    /// 第一次有人订阅时，按启动参数排好演示事件（-fake-attention、-fake-autonomy-done）。
    private func scheduleScriptedEvents() {
        let first: Bool = locked {
            if scriptedEventsSent { return false }
            scriptedEventsSent = true
            return true
        }
        guard first, options.attention || options.autonomyDone else { return }
        let signals = self.signals
        let o = options
        let started = Self.isoNow()
        Task {
            await FakeEngine.pause(1500)
            if o.attention {
                signals.send(.attention(AttentionEvent(
                    type: .inboxOverdue, sessionId: nil, turnId: nil,
                    title: "收件箱有一条过期没处理",
                    preview: "「要不要把昨天的约定写成承诺？」已经过了审核期限（演示）"
                )))
            }
            if o.autonomyDone {
                let t = RunningTurn(turnId: "turn-fake-autonomy", sessionId: "s_fake_autonomy", origin: .autonomy, startedAt: started)
                signals.send(.turnStarted(t))
                signals.send(.turnEnded(TurnEndedEvent(
                    turnId: t.turnId, sessionId: t.sessionId, outcome: .completed, origin: .autonomy, durationSec: 42, steps: 3
                )))
            }
        }
    }

    // —— 关于 ——

    func about() async -> AboutInfo {
        AboutInfo(coreVersion: "演示", ffiApiVersion: 16, gitRev: "-", engineKind: kind)
    }
}

/// 假引擎的一个回合：按脚本吐更新，能被接回、取消、回答、批准。行为照真引擎：
/// - 接回（attach replay: true）时只补发当前状态和挂起的提问 / 审批，已经吐出的字不补；
/// - 之前接着的那条流直接结束（不带 finished）；回合已经结束时，新流里只有一条 finished。
final class FakeTurnRun: TurnControl, @unchecked Sendable {
    let turnId: String
    let sessionId: String
    let origin: TurnSource
    let startedAt: String
    /// 插话写进帧（FakeEngine 挂上）。
    var onSteer: ((String) -> Void)? = nil

    private let lock = NSLock()
    private var continuation: AsyncStream<TurnUpdate>.Continuation? = nil
    private var task: Task<Void, Never>? = nil
    private var phase: TurnPhase = .queued
    private var ask: AskPrompt? = nil
    private var approval: ApprovalPrompt? = nil
    private var askWaiter: CheckedContinuation<AskReply, Never>? = nil
    private var approvalWaiter: CheckedContinuation<Bool, Never>? = nil
    /// 等待方还没挂上时先到的回答 / 批准。
    private var earlyReply: AskReply? = nil
    private var earlyDecision: Bool? = nil
    private var ended: TurnEnd? = nil

    init(turnId: String, sessionId: String, origin: TurnSource, startedAt: String) {
        self.turnId = turnId
        self.sessionId = sessionId
        self.origin = origin
        self.startedAt = startedAt
    }

    var isFinished: Bool {
        lock.lock()
        defer { lock.unlock() }
        return ended != nil
    }

    func setTask(_ t: Task<Void, Never>) {
        lock.lock()
        task = t
        lock.unlock()
    }

    /// 接一条新的更新流。replay = true 时先补发当前状态和挂起的提问 / 审批。
    func attach(replay: Bool) -> AsyncStream<TurnUpdate> {
        var captured: AsyncStream<TurnUpdate>.Continuation?
        let stream = AsyncStream<TurnUpdate>(bufferingPolicy: .unbounded) { captured = $0 }
        guard let c = captured else { return stream }
        lock.lock()
        if let end = ended {
            lock.unlock()
            c.yield(.finished(end))
            c.finish()
            return stream
        }
        let old = continuation
        continuation = c
        if replay {
            c.yield(.phase(phase))
            if let a = ask { c.yield(.ask(a)) }
            if let a = approval { c.yield(.approval(a)) }
        }
        lock.unlock()
        old?.finish()
        return stream
    }

    /// 推一条更新（顺手记下当前状态和挂起的弹窗，接回时补发）。
    func emit(_ u: TurnUpdate) {
        lock.lock()
        defer { lock.unlock() }
        if ended != nil { return }
        switch u {
        case let .phase(p):
            phase = p
            if case .waitingUser = p {} else { ask = nil }
            if case .waitingApproval = p {} else { approval = nil }
        case let .ask(a):
            ask = a
        case let .approval(a):
            approval = a
        default:
            break
        }
        continuation?.yield(u)
    }

    /// 结束：恰好一次，finished 是最后一条。
    func finish(_ end: TurnEnd) {
        lock.lock()
        if ended != nil {
            lock.unlock()
            return
        }
        ended = end
        ask = nil
        approval = nil
        let c = continuation
        continuation = nil
        let aw = askWaiter
        askWaiter = nil
        let pw = approvalWaiter
        approvalWaiter = nil
        lock.unlock()
        aw?.resume(returning: .dismissed)
        pw?.resume(returning: false)
        c?.yield(.finished(end))
        c?.finish()
    }

    /// 等用户回答（回合被取消时得到 dismissed）。
    func waitAnswer() async -> AskReply {
        await withTaskCancellationHandler {
            await withCheckedContinuation { (c: CheckedContinuation<AskReply, Never>) in
                self.lock.lock()
                if let r = self.earlyReply {
                    self.earlyReply = nil
                    self.lock.unlock()
                    c.resume(returning: r)
                    return
                }
                if self.ended != nil || Task.isCancelled {
                    self.lock.unlock()
                    c.resume(returning: .dismissed)
                    return
                }
                self.askWaiter = c
                self.lock.unlock()
            }
        } onCancel: {
            self.lock.lock()
            let w = self.askWaiter
            self.askWaiter = nil
            self.lock.unlock()
            w?.resume(returning: .dismissed)
        }
    }

    /// 等用户批准（回合被取消时得到 false）。
    func waitApproval() async -> Bool {
        await withTaskCancellationHandler {
            await withCheckedContinuation { (c: CheckedContinuation<Bool, Never>) in
                self.lock.lock()
                if let d = self.earlyDecision {
                    self.earlyDecision = nil
                    self.lock.unlock()
                    c.resume(returning: d)
                    return
                }
                if self.ended != nil || Task.isCancelled {
                    self.lock.unlock()
                    c.resume(returning: false)
                    return
                }
                self.approvalWaiter = c
                self.lock.unlock()
            }
        } onCancel: {
            self.lock.lock()
            let w = self.approvalWaiter
            self.approvalWaiter = nil
            self.lock.unlock()
            w?.resume(returning: false)
        }
    }

    // —— TurnControl ——

    func cancel() {
        lock.lock()
        let t = task
        let aw = askWaiter
        askWaiter = nil
        let pw = approvalWaiter
        approvalWaiter = nil
        lock.unlock()
        t?.cancel()
        aw?.resume(returning: .dismissed)
        pw?.resume(returning: false)
    }

    func steer(_ text: String) throws {
        if isFinished {
            throw EngineError(message: "找不到：回合 \(turnId) 已经结束", code: EngineErrorCode.notFound)
        }
        onSteer?(text)
    }

    func answer(askId: String, reply: AskReply) throws {
        lock.lock()
        guard ended == nil, let a = ask, a.id == askId else {
            lock.unlock()
            throw EngineError(message: "找不到：提问 \(askId)（可能已经回答过或回合已结束）", code: EngineErrorCode.notFound)
        }
        ask = nil
        let w = askWaiter
        askWaiter = nil
        if w == nil { earlyReply = reply }
        lock.unlock()
        w?.resume(returning: reply)
    }

    func approve(requestId: String, allow: Bool) throws {
        lock.lock()
        guard ended == nil, let a = approval, a.id == requestId else {
            lock.unlock()
            throw EngineError(message: "找不到：审批 \(requestId)（可能已经处理过或回合已结束）", code: EngineErrorCode.notFound)
        }
        approval = nil
        let w = approvalWaiter
        approvalWaiter = nil
        if w == nil { earlyDecision = allow }
        lock.unlock()
        w?.resume(returning: allow)
    }
}
