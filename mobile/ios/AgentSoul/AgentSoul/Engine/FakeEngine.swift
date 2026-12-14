import CryptoKit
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

    // —— FFI 17 ——

    /// -fake-recall：每个用户回合的第 1 步推一条主动想起（EngineBus.recalls），命中账本 墨:3，echoOpen 能打开、带前后文；
    /// 账本预先铺好 6 行（同 -fake-ledger）。不开这个时，消息里带「#recall」也会推。
    var recall = false
    /// -fake-ledger：账本预先铺 6 行演示数据（fact / promise / shelved / lead，第 4 行是放了 10 天的承诺），测统计、筛选、关键字。
    var ledger = false
    /// -fake-step-limit：换气设置的步数上限预设成 3，而每件事要走 5 步，所以用户回合以 stepLimit 结束（会话里留一条 step-limit 事件帧）；
    /// 「继续执行」（continueTurn，默认 +80 步）能做完。本回合步数填 0（不封顶）或 ≥ 5 也能一次做完。
    var stepLimit = false
    /// -fake-ark-files：在 FakeEngine.demoArkDirectory 里放两份演示文件（demoExportFile 导出包、demoLedgerFile 电脑端账本），
    /// UI 测试不经过系统文件选择器也能测方舟导回：导出包还原 restartRequired = true，重启后换根说明非空；账本文件当场并进 3 行。
    var arkFiles = false
    /// -fake-restart-fail：重启引擎一律失败（EngineError code = ENGINE_OPEN）。
    var restartFail = false
    /// -fake-restart-fail-once：只有第一次重启失败，再试一次就成功（测「重试」）。
    var restartFailOnce = false
    /// -fake-restore-note：开局就有一句换根说明（模拟冷启动时接着换完了上次的还原），EngineBus.lastRestoreNote 非空。
    var restoreNote = false
    /// -fake-pricing：预先填两条用户价目（CNY），用量页能算出花费。不开时价目表是空的（同真引擎，不编造价格）。
    var pricing = false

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
        o.recall = args.contains("-fake-recall")
        o.ledger = args.contains("-fake-ledger")
        o.stepLimit = args.contains("-fake-step-limit")
        o.arkFiles = args.contains("-fake-ark-files")
        o.restartFail = args.contains("-fake-restart-fail")
        o.restartFailOnce = args.contains("-fake-restart-fail-once")
        o.restoreNote = args.contains("-fake-restore-note")
        o.pricing = args.contains("-fake-pricing")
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
    /// 第 1 步推一条主动想起（「#recall」或 -fake-recall）。
    var recall = false
    /// 「继续执行」的回合（continueTurn）：回复换成「接着上一轮继续」。
    var proceed = false
    /// 这件事要走几步（-fake-step-limit 时 5 步；平时 2 步，和以前一样）。
    var needSteps: UInt32 = 2
    /// 本回合的步数上限：0 = 不封顶（安全上限 500）。
    var stepCap: UInt32 = 0

    static func from(text: String) -> FakeScript {
        FakeScript(
            ask: text.contains("#ask"),
            approve: text.contains("#approve"),
            slow: text.contains("#slow"),
            fail: text.contains("#fail"),
            unconfirmed: text.contains("#unconfirmed"),
            md: text.contains("#md"),
            recall: text.contains("#recall")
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
/// - 「#md」：回复末尾带一段固定的 Markdown（标题、代码块、表格）；
/// - 「#recall」：第 1 步推一条主动想起（命中账本 墨:3，账本不够 3 行时命中最后一行）。
/// 没有记号时和以前完全一样：请求 → 想一想 → 检索工具 → 吐字「收到：<原话>。……」→ 完成。
/// 每个回合开始 / 结束、提问 / 审批都会经 events() 发 EngineSignal（turnStarted / turnEnded / attention）。
///
/// FFI 17 的部分（检索与门牌、步数与继续执行、会话级模型、换气设置、用量与价格、方舟导回与重启、账本统计、体检与六层、
/// 会话诊断、自主）都在文件后半的扩展里，数据是确定的：用量是最近 3 天 6 次请求（按今天往回算）加上每个假回合各记一次，
/// 体检固定有一项 warn（index），书房有两篇演示文档。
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

    // —— FFI 17 的状态 ——
    private var huanqi = HuanqiPrefs.defaults
    private var autonomy = AutonomyPrefs(
        enabled: false, idleThresholdMinutes: 120, warmupMinutes: 30, maxRunsPerDay: 4,
        quietHours: QuietWindow(start: 23, end: 7), targetSession: nil
    )
    /// 每次模型请求一条（花费不存，读的时候按当前价目算）。
    private var requestLog: [RequestLog] = []
    /// 用户自定义的价目（内置价目同真引擎是空表）。
    private var userPrices: [PriceEntry] = []
    private var lastDoctor: DoctorSheet? = nil
    /// 方舟：导出包已经暂存好，等重启引擎时换上；stagedLabel 是包里的标签。
    private var restoreStaged = false
    private var stagedLabel: String? = nil
    /// 最近一次「打开引擎」时的换根说明。
    private var restoreNoteText: String? = nil
    /// 已经并进账本的电脑端方舟文件（内容的 sha256）：同一个文件导第二次什么都不写。
    private var importedArkFiles: Set<String> = []
    private var restartAttempts = 0
    /// 索引「最后一次提交」的时间（echoSearch 的 indexUpdatedAt）。
    private let indexUpdatedAt = FakeEngine.iso(Date())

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
        if options.stepLimit { huanqi.maxSteps = 3 }
        if options.pricing { userPrices = Self.demoPrices }
        if options.restoreNote {
            restoreNoteText = "上次换到一半被打断，这次接着换完了「演示导出」；原来的数据挪到了旁边的 AgentSoul.before-restore-20261209-213000；本机的供应商、密钥和设置照旧（演示）"
        }
        if options.arkFiles { Self.writeDemoArkFiles() }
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
        seedUsageLocked()
        if options.ledger || options.recall { seedLedgerLocked() }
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
            // 每 20 答带一段存下来的思考（FFI 17 FrameView.reasoning），测历史帧的思考折叠
            let thought: String? = i % 20 == 0 ? "（演示）第 \(i) 问要先翻一下前面聊过的几件事，再接着答。" : nil
            appendFrameLocked(sid, kind: "assistant", text: "第 \(i) 答：" + filler, at: t + 60_000, reasoning: thought)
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
        steer: Bool = false, images: UInt32 = 0, at: UInt64? = nil, reasoning: String? = nil
    ) {
        let f = FrameItem(
            seq: nextSeq, kind: kind, subKind: subKind, t: at ?? Self.nowMs(), text: text, toolName: toolName, steer: steer, images: images,
            reasoning: reasoning
        )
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

    func startTurn(sessionId: String, text: String, images: [ImageAttachment], maxSteps: UInt32?) async throws -> LiveTurn {
        try ImageLimits.check(images)
        if let m = maxSteps, m > StepLimits.safetyCap {
            throw Self.invalid("maxSteps", "本回合步数要在 0–\(StepLimits.safetyCap)（0 表示不封顶）")
        }
        let (run, script): (FakeTurnRun, FakeScript) = try locked {
            guard frameStore[sessionId] != nil else { throw EngineError(message: "找不到：会话 \(sessionId)", code: EngineErrorCode.notFound) }
            try writableLocked(ledgerWrite: false)
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && images.isEmpty {
                throw Self.invalid("text", "消息不能为空")
            }
            if busyLocked(sessionId) {
                throw EngineError(message: "正忙：这个会话里已经有回合在跑", code: EngineErrorCode.turnActive)
            }
            // 设了会话级模型就按它判（FFI 17）
            let r = sessionReadinessLocked(sessionId)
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
            var s = FakeScript.from(text: text)
            s.recall = s.recall || options.recall
            s.needSteps = options.stepLimit ? 5 : 2
            s.stepCap = maxSteps ?? huanqi.maxSteps
            return (run, s)
        }
        let updates = run.attach(replay: false)
        startRun(run, text: text, script: script)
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

    /// 回合脚本。没有记号、没开 FFI 17 场景时和以前的演示完全一样（多出来的只是存进 assistant 帧的思考）。
    private func play(_ run: FakeTurnRun, text: String, script: FakeScript) async {
        let turnId = run.turnId
        let sid = run.sessionId
        var steps: UInt32 = 1
        var calls: [ToolRun] = []
        var note = ""
        run.emit(.phase(.requesting(step: 1)))
        await Self.pause(200)
        // 主动想起（FFI 17）：只在第 1 步，onFinished 之前
        if script.recall && !Task.isCancelled { pushRecall(turnId: turnId, sessionId: sid) }
        let thought = "用户说的是「\(text.prefix(20))」，翻一下记忆再回答。"
        run.emit(.reasoning("先想一想："))
        run.emit(.reasoning(thought))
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
        // 步数上限（FFI 17）：这件事要走 needSteps 步；上限（0 = 不封顶，安全上限 500）不够就停在上限那一步，以 stepLimit 结束
        let cap = script.stepCap == 0 ? StepLimits.safetyCap : script.stepCap
        let limited = script.needSteps > cap
        var reply: String
        if limited {
            var k: UInt32 = 0
            while steps <= cap && !Task.isCancelled {
                k += 1
                var t = ToolRun(id: "call-\(turnId)-\(steps)", name: "soul_frame", args: "{\"ptr\":\"墨:\(k)\"}", result: nil, status: .running, durationMs: nil, level: "L1")
                run.emit(.phase(.runningTool(step: steps, tool: t.name)))
                run.emit(.tool(t))
                await Self.pause(150)
                t.status = .ok
                t.result = "取回了一段旧记录（演示）"
                t.durationMs = 150
                run.emit(.tool(t))
                calls.append(t)
                if steps == cap { break }
                steps += 1
            }
            run.emit(.phase(.streaming(step: steps)))
            reply = "先做到这里：这件事要走 \(script.needSteps) 步，本轮上限是 \(cap) 步，还没做完。点「继续执行」接着做。"
        } else {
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
            if script.proceed {
                reply = "接着上一轮继续：剩下的几步也做完了。这是演示引擎「继续执行」的回复。"
            } else if script.resume {
                reply = "接着上次没做完的继续：\(text)。这是演示引擎的续跑回复。"
            } else {
                reply = "收到：\(text)。这是演示引擎的回复，接上真引擎以后，就是灵魂自己在说话了。"
            }
        }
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
        if !cancelled && limited { end = .stepLimit }
        if !cancelled && script.fail { end = .failed("HTTP_500：演示用的失败（服务商返回 500）") }
        if !cancelled && script.unconfirmed { end = .unconfirmed }
        let leavesPending = end == .unconfirmed
        let finalSteps = steps
        let saidCount = UInt64(said.count)
        locked {
            for c in calls {
                appendFrameLocked(sid, kind: "tool_call", text: c.args, toolName: c.name)
                appendFrameLocked(sid, kind: "tool_result", text: c.result ?? "", toolName: c.name)
            }
            // 思考存进 assistant 帧（FFI 17 FrameView.reasoning），历史里能折叠显示
            if !said.isEmpty { appendFrameLocked(sid, kind: "assistant", text: said, reasoning: "先想一想：" + thought) }
            if end == .stepLimit {
                appendFrameLocked(
                    sid, kind: "event",
                    text: "[步数上限] 本轮走了 \(finalSteps) 步，到了上限 \(cap) 步，停在半路（演示）",
                    subKind: "step-limit"
                )
            }
            recordRequestLocked(sessionId: sid, turnId: turnId, origin: run.origin, completion: saidCount, end: end)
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
                // 先确认能发，再记处理（同引擎；设了会话级模型就按它判）
                let r = sessionReadinessLocked(sessionId)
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
            let r = sessionReadinessLocked(sessionId)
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

    func ledgerPage(afterRow: UInt64, limit: UInt32, entryType: String?, keyword: String?) async throws -> LedgerBatch {
        locked {
            let type = entryType?.trimmingCharacters(in: .whitespaces) ?? ""
            let word = keyword?.trimmingCharacters(in: .whitespaces).lowercased() ?? ""
            let matched = ledger.filter { r in
                r.rowId > afterRow
                    && (type.isEmpty || r.entryType == type)
                    && (word.isEmpty || r.text.lowercased().contains(word) || (r.ledgerRef ?? "").lowercased().contains(word))
            }
            let page = Array(matched.prefix(Int(min(max(limit, 1), 500))))
            return LedgerBatch(rows: page, total: UInt64(ledger.count), name: ledgerName, hasMore: matched.count > page.count)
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

    func exportBundle(label: String?) async throws -> ExportResult {
        let tag = label?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if tag.count > 80 || tag.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) }) {
            throw Self.invalid("label", "标签不超过 80 个字，不能有换行等控制字符")
        }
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
        let info: (Int, String, Int) = locked { (ledger.count, ledgerName, sessions.count) }
        let body = Self.exportBody(label: tag.isEmpty ? nil : tag, ledgerName: info.1, rows: info.0, sessions: info.2)
        let data = Data(body.utf8)
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("agentsoul-fake-\(Self.nowMs()).tar")
        do {
            try data.write(to: url)
        } catch {
            throw EngineError(message: "磁盘读写失败：\(error.localizedDescription)")
        }
        return ExportResult(
            path: url.path, files: 3, bytes: UInt64(data.count), excluded: ["cache/", "logs/"], blocked: [],
            manifestSha256: Self.sha256Hex(data)
        )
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
        let autonomyOn: Bool = locked { autonomy.enabled }
        return HeartbeatPlan(periodicMinutes: 360, flexMinutes: 60, autonomyEnabled: autonomyOn, autonomyPeriodicMinutes: 30)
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
        AboutInfo(coreVersion: "演示", ffiApiVersion: 17, gitRev: "-", engineKind: kind)
    }
}

// MARK: - FFI 17（UI-CONTRACT §1.17）

extension FakeEngine {

    // —— 时间与小工具 ——

    /// 本地时区 RFC 3339，带毫秒和偏移（同引擎，如 2026-12-10T09:30:00.000+08:00）。
    private static func iso(_ date: Date) -> String {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        f.timeZone = TimeZone.current
        return f.string(from: date)
    }

    private static func iso(ms: UInt64) -> String {
        iso(Date(timeIntervalSince1970: Double(ms) / 1000))
    }

    /// 解析 RFC 3339（带不带毫秒都行）；解析不了是 nil。
    private static func parseISO(_ s: String) -> Date? {
        let f = ISO8601DateFormatter()
        f.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        if let d = f.date(from: s) { return d }
        f.formatOptions = [.withInternetDateTime]
        return f.date(from: s)
    }

    private static func dayFormatter(_ format: String = "yyyy-MM-dd") -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone.current
        f.dateFormat = format
        return f
    }

    /// 本地日期 YYYY-MM-DD。
    private static func localDay(_ date: Date) -> String {
        dayFormatter().string(from: date)
    }

    /// 备份目录名里的时间戳。
    private static func stamp() -> String {
        dayFormatter("yyyyMMdd-HHmmss").string(from: Date())
    }

    private static func sha256Hex(_ data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    /// RFC 3339 或纯日期 → 毫秒（since 取当天本地 0 点，until 取次日 0 点前 1 毫秒）；空 = 不限；解析不了报 Invalid。
    private static func timeBound(_ raw: String?, field: String, isUntil: Bool) throws -> UInt64? {
        guard let s = raw?.trimmingCharacters(in: .whitespaces), !s.isEmpty else { return nil }
        if let d = parseISO(s) {
            return UInt64(max(0, d.timeIntervalSince1970 * 1000))
        }
        if let d = dayFormatter().date(from: s) {
            let start = d.timeIntervalSince1970 * 1000
            return UInt64(max(0, isUntil ? start + 86_400_000 - 1 : start))
        }
        throw Self.invalid(field, "\(field) 不是 ISO 8601 时间：\(s)")
    }

    /// 本地日期 YYYY-MM-DD（用量的 since / until）；空 = 不限；格式不对报 Invalid。
    private static func dayBound(_ raw: String?, field: String) throws -> String? {
        guard let s = raw?.trimmingCharacters(in: .whitespaces), !s.isEmpty else { return nil }
        guard let d = dayFormatter().date(from: s) else { throw Self.invalid(field, "\(field) 要写成 YYYY-MM-DD") }
        return localDay(d)
    }

    // —— B. 回合控制、会话级模型、换气设置 ——

    /// 「继续执行」落的那条用户帧（同引擎）。
    private static let continueText = "请继续完成上一轮没做完的工作。"

    /// 调用方已持锁。这个会话实际用的模型：设了会话级模型就按它判，否则跟随全局。
    private func sessionReadinessLocked(_ sessionId: String) -> Readiness {
        guard let m = sessions.first(where: { $0.id == sessionId })?.model else { return readinessLocked() }
        guard let p = providerList.first(where: { $0.id == m.provider }) else {
            return Readiness(ready: false, provider: m.provider, model: m.model, reason: "会话指定的供应商已经删了", reasoningEffort: m.reasoningEffort)
        }
        let ok = p.protocolSupported && (p.keyStatus == .stored || p.keyStatus == .notNeeded)
        return Readiness(ready: ok, provider: m.provider, model: m.model, reason: ok ? nil : "还没有 API Key", reasoningEffort: m.reasoningEffort)
    }

    func continueTurn(sessionId: String, maxSteps: UInt32?) async throws -> LiveTurn {
        if let m = maxSteps, m > StepLimits.safetyCap {
            throw Self.invalid("maxSteps", "步数要在 0–\(StepLimits.safetyCap)（0 表示不封顶）")
        }
        let run: FakeTurnRun = try locked {
            guard frameStore[sessionId] != nil else { throw Self.notFound("会话 \(sessionId)") }
            try writableLocked(ledgerWrite: false)
            if busyLocked(sessionId) {
                throw EngineError(message: "正忙：这个会话里已经有回合在跑", code: EngineErrorCode.turnActive)
            }
            let r = sessionReadinessLocked(sessionId)
            guard r.ready else {
                throw EngineError(message: "还没配好模型：\(r.reason ?? "当前供应商还没配好")", code: EngineErrorCode.providerUnconfigured)
            }
            // 末尾有待处理的中断：一并记成「续跑」（同引擎）
            pending.removeAll { $0.sessionId == sessionId }
            appendFrameLocked(sessionId, kind: "user", text: Self.continueText)
            let run = FakeTurnRun(turnId: "turn-fake-\(nextTurn)", sessionId: sessionId, origin: .user, startedAt: Self.isoNow())
            nextTurn += 1
            runs[run.turnId] = run
            setActiveTurnLocked(sessionId, run.turnId)
            return run
        }
        let updates = run.attach(replay: false)
        startRun(run, text: Self.continueText, script: FakeScript(proceed: true, stepCap: maxSteps ?? StepLimits.continueDefault))
        signals.send(.pendingChanged)
        return LiveTurn(control: run, updates: updates)
    }

    func setSessionModel(sessionId: String, choice: ModelChoice?) async throws {
        try locked {
            guard let i = sessions.firstIndex(where: { $0.id == sessionId }) else { throw Self.notFound("会话 \(sessionId)") }
            try writableLocked(ledgerWrite: false)
            guard let c = choice else {
                sessions[i].model = nil
                return
            }
            guard let p = providerList.first(where: { $0.id == c.provider }) else { throw Self.notFound("供应商 \(c.provider)") }
            if !(p.keyStatus == .stored || p.keyStatus == .notNeeded) {
                throw EngineError(message: "还没配好模型：\(p.name) 还没有 API Key", code: EngineErrorCode.providerUnconfigured)
            }
            if c.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                throw Self.invalid("model", "模型名不能为空")
            }
            if let e = c.reasoningEffort, !["off", "low", "medium", "high", "max"].contains(e) {
                throw Self.invalid("reasoningEffort", "思考挡位只能是 off / low / medium / high / max")
            }
            sessions[i].model = c
        }
    }

    func sessionModel(sessionId: String) async throws -> ModelChoice? {
        try locked {
            guard let s = sessions.first(where: { $0.id == sessionId }) else { throw Self.notFound("会话 \(sessionId)") }
            return s.model
        }
    }

    func huanqiSettings() async -> HuanqiPrefs {
        locked { huanqi }
    }

    func setHuanqiSettings(_ prefs: HuanqiPrefs) async throws -> HuanqiPrefs {
        try locked {
            try writableLocked(ledgerWrite: false)
            try Self.checkHuanqi(prefs)
            huanqi = prefs
            return prefs
        }
    }

    /// 同内核 harness.rs 的 validate_settings：逐项校验，不合法就点名字段，整包拒绝。
    private static func checkHuanqi(_ s: HuanqiPrefs) throws {
        func range(_ field: String, _ v: Double, _ lo: Double, _ hi: Double) throws {
            if !(v.isFinite && v >= lo && v <= hi) {
                throw FakeEngine.invalid(field, "要在 \(lo) 到 \(hi) 之间（收到 \(v)）")
            }
        }
        func whole(_ field: String, _ v: UInt64, _ lo: UInt64, _ hi: UInt64) throws {
            if v < lo || v > hi {
                throw FakeEngine.invalid(field, "要在 \(lo) 到 \(hi) 之间（收到 \(v)）")
            }
        }
        try range("watermarkWarn", s.watermarkWarn, 0.10, 1.50)
        try range("watermarkAlert", s.watermarkAlert, 0.10, 1.50)
        try range("watermarkEmergency", s.watermarkEmergency, 0.10, 1.50)
        if s.watermarkAlert < s.watermarkWarn + 0.05 - 1e-9 {
            throw FakeEngine.invalid("watermarkAlert", "要比 warn 至少大 0.05")
        }
        if s.watermarkEmergency < s.watermarkAlert + 0.05 - 1e-9 {
            throw FakeEngine.invalid("watermarkEmergency", "要比 alert 至少大 0.05")
        }
        try range("compactWatermark", s.compactWatermark, 0.30, 0.98)
        try range("compactRatio", s.compactRatio, 0.20, 0.85)
        try whole("keepTailFrames", UInt64(s.keepTailFrames), 2, 60)
        if s.contextMaxTokens != 0 && !(2000...1_000_000).contains(s.contextMaxTokens) {
            throw FakeEngine.invalid("contextMaxTokens", "要么是 0（只按模型窗口算），要么在 2000 到 1000000 之间（收到 \(s.contextMaxTokens)）")
        }
        try whole("maxSteps", UInt64(s.maxSteps), 0, UInt64(StepLimits.safetyCap))
        try whole("loopRepeatLimit", UInt64(s.loopRepeatLimit), 2, 50)
        try range("budgetRatio", s.budgetRatio, 0.40, 0.95)
        try whole("stallThreshold", UInt64(s.stallThreshold), 1, 50)
        try range("containmentMin", s.containmentMin, 0.50, 0.99)
        try range("recallMinScore", s.recallMinScore, 0.34, 1.0)
        try whole("recallDwellTurns", UInt64(s.recallDwellTurns), 1, 10)
        try whole("recallCooldownTurns", UInt64(s.recallCooldownTurns), 0, 50)
    }

    // —— C. 主动想起 ——

    /// 主动想起：命中账本第 3 行（不够 3 行就最后一行）。同引擎：换气设置里关了、分数够不上都不推。
    private func pushRecall(turnId: String, sessionId: String) {
        let hint: RecallHint? = locked {
            let score = 0.82
            guard huanqi.recallEnabled, score >= huanqi.recallMinScore, !ledger.isEmpty else { return nil }
            let row = ledger[min(2, ledger.count - 1)]
            return RecallHint(
                turnId: turnId, turnSessionId: sessionId,
                ptr: "墨:\(row.rowId)", snippet: String(row.text.prefix(200)), score: score, surface: .ledger,
                origin: row.origin, sessionId: nil, sessionTitle: nil, t: row.t
            )
        }
        if let h = hint { signals.send(.memoryRecall(h)) }
    }

    // —— F. 账本 ——

    /// 调用方已持锁。账本演示数据（-fake-ledger、-fake-recall）：第 1 行是初始化那行，2–6 行各种类型，第 4 行是放了 10 天的承诺。
    private func seedLedgerLocked() {
        if ledger.isEmpty { ledger.append(seedRow()) }
        guard ledger.count == 1 else { return }
        let now = Date()
        let rows: [(type: String, text: String, days: Double, ref: String?)] = [
            ("fact", "你说过每周日晚上整理一次下周的计划（演示数据）", 9, nil),
            ("fact", "你喜欢周末去湖边散步，天冷了就改去书店（演示数据）", 8, nil),
            ("promise", "答应你：每周五下午提醒你交周报（演示数据）", 10, "墨:2"),
            ("shelved", "先搁着：等你有空再一起排旅行计划（演示数据）", 3, nil),
            ("lead", "这周先把周报写完，旅行的事往后放（演示数据）", 1, "墨:4"),
        ]
        for r in rows {
            ledger.append(LedgerRow(
                rowId: UInt64(ledger.count + 1), t: Self.iso(now.addingTimeInterval(-r.days * 86_400)), entryType: r.type, text: r.text,
                ledgerRef: r.ref, byUser: r.type == "promise", imported: false, origin: nil, legacyLine: nil
            ))
        }
    }

    func ledgerStats() async -> LedgerSummary {
        locked {
            let types = ["fact", "gain", "loss", "promise", "lead", "shelved", "persona", "container"]
            let now = Date()
            var stale: UInt32 = 0
            for r in ledger where r.entryType == "promise" || r.entryType == "shelved" {
                if let d = Self.parseISO(r.t), now.timeIntervalSince(d) > 7 * 86_400 { stale += 1 }
            }
            let imported = UInt64(ledger.filter { $0.imported }.count)
            return LedgerSummary(
                total: UInt64(ledger.count), local: UInt64(ledger.count) - imported, imported: imported,
                byType: types.map { t in LedgerTypeCount(entryType: t, count: UInt64(ledger.filter { $0.entryType == t }.count)) },
                firstT: ledger.first?.t, lastT: ledger.last?.t,
                openPromises: UInt32(ledger.filter { $0.entryType == "promise" }.count),
                openShelved: UInt32(ledger.filter { $0.entryType == "shelved" }.count),
                staleOpen: stale,
                currentLeadRow: ledger.last(where: { $0.entryType == "lead" })?.rowId
            )
        }
    }

    // —— A. 检索与门牌 ——

    /// 书房演示内容（docs 面）。
    private static let demoDocs: [(path: String, lines: [String])] = [
        ("soul/10-自我/SELF.src.md", ["# 我是谁（演示）", "我叫小墨，住在你的手机里。", "我会记住你说过的话，也会主动想起旧事。", "账本是我的记忆，门牌是找回它们的路。"]),
        ("soul/50-日记/2026-12-08.md", ["# 十二月八日（演示）", "今天陪你把这周的计划理了一遍。", "你说周末想去湖边散步，我记下了。"]),
    ]

    func echoSearch(_ request: EchoSearchRequest) async throws -> EchoSearchResult {
        try locked { try searchLocked(request) }
    }

    func searchSessions(query: String, limit: UInt32) async throws -> EchoSearchResult {
        try await echoSearch(EchoSearchRequest(query: query, surfaces: [.sessions], mode: .allTerms, limit: limit, fresh: true))
    }

    func echoOpen(pointer: String, context: UInt32) async throws -> EchoPassage {
        try locked { try openLocked(pointer.trimmingCharacters(in: .whitespacesAndNewlines), context: Int(min(context, 20))) }
    }

    /// 调用方已持锁。演示检索：小写后整串包含算 1.0；多个词时 allTerms 要每个词都在（0.9），anyTerm 命中比例 ≥ 0.34 就算。
    private func searchLocked(_ q: EchoSearchRequest) throws -> EchoSearchResult {
        let query = q.query.trimmingCharacters(in: .whitespacesAndNewlines)
        if query.isEmpty { throw Self.invalid("query", "查询串是空的") }
        let since = try Self.timeBound(q.since, field: "since", isUntil: false)
        let until = try Self.timeBound(q.until, field: "until", isUntil: true)
        let only = q.sessionId?.trimmingCharacters(in: .whitespaces) ?? ""
        if !only.isEmpty && frameStore[only] == nil { throw Self.notFound("会话 \(only)") }
        let want: Set<EchoScope> = !only.isEmpty ? [.sessions] : (q.surfaces.isEmpty ? Set(EchoScope.allCases) : Set(q.surfaces))
        let kinds = Set(q.kinds.map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty })
        let terms = query.lowercased().split(whereSeparator: { $0.isWhitespace }).map(String.init)
        func inRange(_ ms: UInt64?) -> Bool {
            guard let t = ms else { return true }
            if let a = since, t < a { return false }
            if let b = until, t > b { return false }
            return true
        }
        var found: [(hit: EchoSearchHit, at: UInt64)] = []
        if want.contains(.sessions) {
            for s in sessions where only.isEmpty || s.id == only {
                for f in frameStore[s.id] ?? [] where (kinds.isEmpty || kinds.contains(f.kind)) && inRange(f.t) {
                    guard let score = Self.matchScore(f.text, query: query, terms: terms, mode: q.mode) else { continue }
                    let hit = EchoSearchHit(
                        ptr: "v4log:\(s.id)#seq=\(f.seq)", surface: .sessions, sessionId: s.id, sessionTitle: s.title, seq: f.seq, row: nil,
                        kind: f.kind, t: Self.iso(ms: f.t), snippet: Self.snippet(f.text, query: query), score: score,
                        archived: s.archived, origin: nil
                    )
                    found.append((hit, f.t))
                }
            }
        }
        if want.contains(.ledger) {
            for r in ledger where kinds.isEmpty || kinds.contains(r.entryType) {
                let at = Self.parseISO(r.t).map { UInt64(max(0, $0.timeIntervalSince1970 * 1000)) }
                guard inRange(at), let score = Self.matchScore(r.text, query: query, terms: terms, mode: q.mode) else { continue }
                let hit = EchoSearchHit(
                    ptr: "墨:\(r.rowId)", surface: .ledger, sessionId: nil, sessionTitle: nil, seq: nil, row: r.rowId,
                    kind: r.entryType, t: r.t, snippet: Self.snippet(r.text, query: query), score: score, archived: false, origin: r.origin
                )
                found.append((hit, at ?? 0))
            }
        }
        if want.contains(.docs) && (kinds.isEmpty || kinds.contains("doc")) {
            for doc in Self.demoDocs {
                for (i, line) in doc.lines.enumerated() {
                    guard let score = Self.matchScore(line, query: query, terms: terms, mode: q.mode) else { continue }
                    let hit = EchoSearchHit(
                        ptr: "file:\(doc.path):\(i + 1)", surface: .docs, sessionId: nil, sessionTitle: nil, seq: nil, row: nil,
                        kind: "doc", t: nil, snippet: Self.snippet(line, query: query), score: score, archived: false, origin: nil
                    )
                    found.append((hit, 0))
                }
            }
        }
        // 分数降序、时间升序
        found.sort { ($0.hit.score, $1.at) > ($1.hit.score, $0.at) }
        let limit = Int(min(max(q.limit, 1), 200))
        let units = frameStore.values.reduce(0) { $0 + $1.count } + ledger.count + Self.demoDocs.reduce(0) { $0 + $1.lines.count }
        return EchoSearchResult(hits: found.prefix(limit).map { $0.hit }, indexedUnits: UInt64(units), indexUpdatedAt: indexUpdatedAt)
    }

    private static func matchScore(_ text: String, query: String, terms: [String], mode: EchoMatch) -> Double? {
        let low = text.lowercased()
        if low.contains(query.lowercased()) { return 1.0 }
        guard terms.count > 1 else { return nil }
        let hit = terms.filter { low.contains($0) }.count
        switch mode {
        case .allTerms:
            return hit == terms.count ? 0.9 : nil
        case .anyTerm:
            let ratio = Double(hit) / Double(terms.count)
            return ratio >= 0.34 ? (ratio * 80).rounded() / 100 : nil
        }
    }

    /// 片段：短的整段给；长的以命中处为中心截 limit 字，截掉的一头补「…」。换行压成空格（同引擎）。
    private static func snippet(_ text: String, query: String, limit: Int = 300) -> String {
        let flat = text.replacingOccurrences(of: "\r", with: " ").replacingOccurrences(of: "\n", with: " ").replacingOccurrences(of: "\t", with: " ")
        let chars = Array(flat)
        if chars.count <= limit { return flat }
        let low = flat.lowercased()
        var at = 0
        if let r = low.range(of: query.lowercased()) {
            at = low.distance(from: low.startIndex, to: r.lowerBound)
        }
        let body = limit - 2
        let end = min(chars.count, max(0, at - 60) + body)
        let start = max(0, end - body)
        var s = start > 0 ? "…" : ""
        s += String(chars[start..<end])
        if end < chars.count { s += "…" }
        return s
    }

    private static func badPointer(_ ptr: String) -> EngineError {
        EngineError(
            message: "门牌格式不对：\(ptr)（认得 墨:<行>、v4log:<会话>#seq=<n>、file:soul/<路径>:<行>）",
            code: EngineErrorCode.ptrInvalid,
            field: "ptr"
        )
    }

    /// 调用方已持锁。打开门牌：墨:<行>、v4log:<会话>#seq=<n> 或 <a>-<b>（最多 50 帧）、file:soul/<路径>:<行>。
    private func openLocked(_ ptr: String, context c: Int) throws -> EchoPassage {
        let inkPrefix = "墨:"
        if ptr.hasPrefix(inkPrefix) {
            guard let n = Int(ptr.dropFirst(inkPrefix.count)), n >= 1 else { throw Self.badPointer(ptr) }
            guard n <= ledger.count else { throw Self.notFound("账本第 \(n) 行") }
            let lo = max(1, n - c)
            let hi = min(ledger.count, n + c)
            let segs = ledger[(lo - 1)...(hi - 1)].map { r in
                EchoPassageSegment(ptr: "墨:\(r.rowId)", label: "墨:\(r.rowId) · \(r.entryType) · \(r.t)", text: r.text, focus: r.rowId == UInt64(n))
            }
            return EchoPassage(ptr: "墨:\(n)", kind: .ledger, source: "\(n)", archived: false, segments: segs, truncated: false)
        }
        let framePrefix = "v4log:"
        if ptr.hasPrefix(framePrefix) {
            let rest = ptr.dropFirst(framePrefix.count)
            guard let mark = rest.range(of: "#seq=") else { throw Self.badPointer(ptr) }
            let sid = String(rest[..<mark.lowerBound])
            let parts = rest[mark.upperBound...].split(separator: "-", omittingEmptySubsequences: false)
            guard parts.count == 1 || parts.count == 2, let a = UInt64(parts[0]) else { throw Self.badPointer(ptr) }
            var b = a
            if parts.count == 2 {
                guard let x = UInt64(parts[1]), x >= a else { throw Self.badPointer(ptr) }
                b = x
            }
            guard let all = frameStore[sid] else { throw Self.notFound("会话 \(sid)") }
            var truncated = false
            if b - a >= 50 {
                b = a + 49
                truncated = true
            }
            guard let first = all.firstIndex(where: { $0.seq >= a }), all[first].seq <= b else { throw Self.notFound("\(sid)#seq=\(a)") }
            let last = all.lastIndex(where: { $0.seq <= b }) ?? first
            let lo = max(0, first - c)
            let hi = min(all.count - 1, last + c)
            let segs = all[lo...hi].map { f in
                EchoPassageSegment(ptr: "v4log:\(sid)#seq=\(f.seq)", label: "#\(f.seq) · \(f.kind)", text: f.text, focus: f.seq >= a && f.seq <= b)
            }
            let norm = a == b ? "v4log:\(sid)#seq=\(a)" : "v4log:\(sid)#seq=\(a)-\(b)"
            return EchoPassage(ptr: norm, kind: .frames, source: sid, archived: false, segments: segs, truncated: truncated)
        }
        let filePrefix = "file:"
        if ptr.hasPrefix(filePrefix) {
            let body = String(ptr.dropFirst(filePrefix.count))
            guard body.hasPrefix("soul/"), !body.contains(".."), let colon = body.lastIndex(of: ":"),
                  let line = Int(body[body.index(after: colon)...]), line >= 1 else { throw Self.badPointer(ptr) }
            let path = String(body[..<colon])
            guard let doc = Self.demoDocs.first(where: { $0.path == path }) else { throw Self.notFound("书房文件 \(path)") }
            guard line <= doc.lines.count else { throw Self.notFound("\(path) 第 \(line) 行") }
            let lo = max(1, line - c)
            let hi = min(doc.lines.count, line + c)
            let segs = (lo...hi).map { i in
                EchoPassageSegment(ptr: "file:\(path):\(i)", label: "第 \(i) 行", text: doc.lines[i - 1], focus: i == line)
            }
            return EchoPassage(ptr: "file:\(path):\(line)", kind: .file, source: path, archived: false, segments: segs, truncated: false)
        }
        throw Self.badPointer(ptr)
    }

    // —— D. 用量与价格 ——

    /// 演示价目（-fake-pricing），币种都是 CNY。
    private static let demoPrices: [PriceEntry] = [
        PriceEntry(provider: "deepseek", model: "deepseek-*", currency: "CNY", inputPerM: 2, outputPerM: 8, cachedInputPerM: 0.5, cacheWritePerM: nil, source: .user),
        PriceEntry(provider: "mock-local", model: "m", currency: "CNY", inputPerM: 1, outputPerM: 2, cachedInputPerM: nil, cacheWritePerM: nil, source: .user),
    ]

    /// 调用方已持锁。用量演示数据：最近 3 天（含今天）6 次请求，两个供应商三个模型，一次 429 失败。时间按今天本地 0 点往回算。
    private func seedUsageLocked() {
        let cal = Calendar.current
        let today = cal.startOfDay(for: Date())
        func add(
            _ daysAgo: Int, _ minute: Int, _ provider: String, _ model: String, _ sid: String, _ origin: TurnSource,
            prompt: UInt64, completion: UInt64, cached: UInt64, reasoning: UInt64 = 0, code: String? = nil
        ) {
            guard let day = cal.date(byAdding: .day, value: -daysAgo, to: today) else { return }
            requestLog.append(RequestLog(
                t: Self.iso(day.addingTimeInterval(Double(minute) * 60)), sessionId: sid, turnId: "turn-fake-usage-\(requestLog.count + 1)",
                origin: origin, provider: provider, model: model,
                promptTokens: prompt, completionTokens: completion, cachedTokens: cached, cacheWriteTokens: 0, reasoningTokens: reasoning,
                latencyMs: code == nil ? 1800 : 300, ok: code == nil, errorCode: code, cost: nil
            ))
        }
        add(2, 9 * 60, "deepseek", "deepseek-chat", "s_fake_usage", .user, prompt: 5200, completion: 640, cached: 3100)
        add(2, 9 * 60 + 5, "deepseek", "deepseek-chat", "s_fake_usage", .user, prompt: 0, completion: 0, cached: 0, code: "HTTP_429")
        add(1, 21 * 60, "deepseek", "deepseek-reasoner", "s_fake_usage", .resume, prompt: 7400, completion: 1500, cached: 5200, reasoning: 900)
        add(1, 22 * 60, "mock-local", "m", "s_fake_autonomy", .autonomy, prompt: 3000, completion: 300, cached: 0)
        add(0, 5, "mock-local", "m", "s_fake_usage", .user, prompt: 2400, completion: 260, cached: 1600, reasoning: 40)
        add(0, 20, "deepseek", "deepseek-chat", "s_fake_usage", .user, prompt: 4100, completion: 520, cached: 2900)
    }

    /// 调用方已持锁。一个假回合记一次请求（同引擎每次模型请求记一行）。
    private func recordRequestLocked(sessionId: String, turnId: String, origin: TurnSource, completion: UInt64, end: TurnEnd) {
        let r = sessionReadinessLocked(sessionId)
        let code: String?
        switch end {
        case .completed, .stepLimit, .loopFused: code = nil
        case .cancelled: code = "CANCELLED"
        case .failed: code = "HTTP_500"
        case .interrupted: code = "INTERRUPTED"
        case .unconfirmed: code = "UNCONFIRMED"
        }
        requestLog.append(RequestLog(
            t: Self.iso(Date()), sessionId: sessionId, turnId: turnId, origin: origin, provider: r.provider, model: r.model,
            promptTokens: 1200, completionTokens: completion, cachedTokens: 800, cacheWriteTokens: 0, reasoningTokens: 40,
            latencyMs: 900, ok: code == nil, errorCode: code, cost: nil
        ))
    }

    /// 调用方已持锁。这条请求按哪条价目算：同供应商，模型相同或前缀匹配（末尾带 *）。
    private func priceLocked(provider: String, model: String) -> PriceEntry? {
        userPrices.first { p in
            guard p.provider == provider else { return false }
            if p.model.hasSuffix("*") { return model.hasPrefix(String(p.model.dropLast())) }
            return p.model == model
        }
    }

    /// 调用方已持锁。带上按当前价目算的花费，和这条价目的币种；没有价目或没有用量时花费为 nil。
    private func pricedLocked(_ r: RequestLog) -> (RequestLog, String?) {
        var x = r
        x.cost = nil
        guard r.promptTokens + r.completionTokens > 0, let p = priceLocked(provider: r.provider, model: r.model) else { return (x, nil) }
        let uncached = Double(r.promptTokens > r.cachedTokens ? r.promptTokens - r.cachedTokens : 0)
        let cost = uncached * p.inputPerM
            + Double(r.cachedTokens) * (p.cachedInputPerM ?? p.inputPerM)
            + Double(r.cacheWriteTokens) * (p.cacheWritePerM ?? p.inputPerM)
            + Double(r.completionTokens) * p.outputPerM
        x.cost = cost / 1_000_000
        return (x, p.currency)
    }

    /// 调用方已持锁。一条请求在某种分组下的 key 和显示名（同引擎）。
    private func usageKeyLocked(_ r: RequestLog, day: String, by group: UsageGrouping) -> (String, String) {
        switch group {
        case .day:
            return (day, day)
        case .model:
            return ("\(r.provider)/\(r.model)", r.model)
        case .provider:
            return (r.provider, providerList.first(where: { $0.id == r.provider })?.name ?? r.provider)
        case .session:
            return (r.sessionId, sessions.first(where: { $0.id == r.sessionId })?.title ?? String(r.sessionId.prefix(8)))
        case .origin:
            switch r.origin {
            case .user: return ("user", "对话")
            case .resume: return ("resume", "续跑")
            case .autonomy: return ("autonomy", "自主")
            }
        }
    }

    func usageOverview(_ range: UsageWindow) async throws -> UsageReport {
        let since = try Self.dayBound(range.since, field: "since")
        let until = try Self.dayBound(range.until, field: "until")
        if let a = since, let b = until, b < a { throw Self.invalid("until", "结束日期不能早于开始日期") }
        return locked {
            var total = UsageTally()
            var buckets: [String: UsageBucket] = [:]
            var order: [String] = []
            var unpriced: UInt64 = 0
            for raw in requestLog {
                let day = String(raw.t.prefix(10))
                if let a = since, day < a { continue }
                if let b = until, day > b { continue }
                let (r, currency) = pricedLocked(raw)
                if r.promptTokens + r.completionTokens > 0 && r.cost == nil { unpriced += 1 }
                total.add(r, currency: currency)
                let (key, label) = usageKeyLocked(r, day: day, by: range.groupBy)
                if buckets[key] == nil {
                    buckets[key] = UsageBucket(label: label)
                    order.append(key)
                }
                buckets[key]?.tally.add(r, currency: currency)
            }
            var rows = order.compactMap { key -> UsageLine? in
                guard let b = buckets[key] else { return nil }
                return UsageLine(key: key, label: b.label, totals: b.tally.totals)
            }
            if range.groupBy == .day {
                rows.sort { $0.key < $1.key }
            } else {
                rows.sort { ($0.totals.requests, $1.key) > ($1.totals.requests, $0.key) }
            }
            return UsageReport(totals: total.totals, rows: rows, currency: total.currency, unpricedRequests: unpriced)
        }
    }

    func requestEvents(_ filter: RequestFilter) async throws -> [RequestLog] {
        let raw = filter.before?.trimmingCharacters(in: .whitespaces) ?? ""
        let cutoff: Date? = raw.isEmpty ? nil : Self.parseISO(raw)
        if !raw.isEmpty && cutoff == nil {
            throw Self.invalid("before", "before 要写成带时区偏移的 ISO 时间，例如 2026-12-09T21:30:00+08:00")
        }
        let only = filter.sessionId?.trimmingCharacters(in: .whitespaces) ?? ""
        let limit = Int(min(max(filter.limit, 1), 500))
        return locked {
            var list: [(at: Date, log: RequestLog)] = []
            for r in requestLog {
                if !only.isEmpty && r.sessionId != only { continue }
                if filter.failedOnly && r.ok { continue }
                guard let at = Self.parseISO(r.t) else { continue }
                if let c = cutoff, at >= c { continue }
                list.append((at, pricedLocked(r).0))
            }
            list.sort { $0.at > $1.at }
            return list.prefix(limit).map { $0.log }
        }
    }

    func pricing() async -> [PriceEntry] {
        locked { userPrices }
    }

    func setPricing(_ prices: [PriceEntry]) async throws {
        try locked {
            try writableLocked(ledgerWrite: false)
            if prices.count > 200 { throw Self.invalid("prices", "价目最多 200 条") }
            var clean: [PriceEntry] = []
            for (i, p) in prices.enumerated() {
                let at = "prices[\(i)]."
                let provider = p.provider.trimmingCharacters(in: .whitespaces)
                let model = p.model.trimmingCharacters(in: .whitespaces)
                if provider.isEmpty { throw Self.invalid(at + "provider", "供应商不能为空") }
                if model.isEmpty || model == "*" { throw Self.invalid(at + "model", "模型不能为空") }
                if !["CNY", "USD"].contains(p.currency) { throw Self.invalid(at + "currency", "币种只能是 CNY 或 USD") }
                let required: [(String, Double)] = [("inputPerM", p.inputPerM), ("outputPerM", p.outputPerM)]
                for (name, v) in required where !(v.isFinite && v >= 0 && v <= 10_000) {
                    throw Self.invalid(at + name, "单价要在 0–10000（每百万 token）")
                }
                let extras: [(String, Double?)] = [("cachedInputPerM", p.cachedInputPerM), ("cacheWritePerM", p.cacheWritePerM)]
                for (name, v) in extras {
                    if let x = v, !(x.isFinite && x >= 0 && x <= 10_000) {
                        throw Self.invalid(at + name, "单价要在 0–10000（每百万 token）")
                    }
                }
                var q = p
                q.provider = provider
                q.model = model
                q.source = .user
                clean.append(q)
            }
            userPrices = clean
        }
    }

    func spendSummary() async -> SpendReport {
        locked {
            let today = Self.localDay(Date())
            let month = String(today.prefix(7))
            var day = UsageTally()
            var whole = UsageTally()
            for raw in requestLog {
                let d = String(raw.t.prefix(10))
                guard d.hasPrefix(month), d <= today else { continue }
                let (r, currency) = pricedLocked(raw)
                whole.add(r, currency: currency)
                if d == today { day.add(r, currency: currency) }
            }
            return SpendReport(today: day.totals, month: whole.totals, currency: whole.currency)
        }
    }

    // —— E. 导出与还原、重启 ——

    /// 演示文件的目录（-fake-ark-files）。UI 测试里可以直接把这里的文件交给 arkVerify / arkRestore，不经过系统文件选择器。
    static var demoArkDirectory: URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("agentsoul-fake-ark-demo", isDirectory: true)
    }

    /// 演示导出包：还原要重启引擎，重启后多一个「还原来的会话（演示）」。
    static var demoExportFile: URL {
        demoArkDirectory.appendingPathComponent("demo-export.tar")
    }

    /// 演示的电脑端账本（3 行）：当场并进账本，第二次导什么都不写。
    static var demoLedgerFile: URL {
        demoArkDirectory.appendingPathComponent("mo-ledger.jsonl")
    }

    /// 演示导出包的开头（arkVerify 按它认）。
    private static let exportMagic = "AgentSoul 演示导出"

    private static func exportBody(label: String?, ledgerName: String, rows: Int, sessions: Int) -> String {
        var s = "\(exportMagic)（假引擎，不是真的导出包）\n账本：\(ledgerName)，\(rows) 行\n会话：\(sessions) 个\n导出时间：\(iso(Date()))\n"
        if let l = label { s += "标签：\(l)\n" }
        return s
    }

    private static func writeDemoArkFiles() {
        let ledgerLines = [
            #"{"t":"2026-11-20T21:00:00+08:00","type":"fact","text":"电脑端记下的一条事实：你习惯晚上十点后不再看工作消息（演示）"}"#,
            #"{"t":"2026-11-22T09:30:00+08:00","type":"gain","text":"电脑端记下的收获：周报模板定下来了（演示）"}"#,
            #"{"t":"2026-11-25T20:15:00+08:00","type":"fact","text":"电脑端记下的一条事实：你最近在学做手冲咖啡（演示）"}"#,
        ]
        do {
            try FileManager.default.createDirectory(at: demoArkDirectory, withIntermediateDirectories: true)
            try Data(exportBody(label: "演示导出", ledgerName: "记忆账本", rows: 6, sessions: 2).utf8).write(to: demoExportFile)
            try Data((ledgerLines.joined(separator: "\n") + "\n").utf8).write(to: demoLedgerFile)
        } catch {
            // 写不了只影响方舟导回的演示（界面拿不到演示文件），别的照常
        }
    }

    func arkImportDirectory() -> URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("agentsoul-fake/ark-import", isDirectory: true)
    }

    /// 读要还原的文件：空路径、目录报 Invalid(field = path)，不存在报 NotFound。
    private static func readArkFile(_ path: String) throws -> Data {
        let p = path.trimmingCharacters(in: .whitespaces)
        if p.isEmpty { throw invalid("path", "没给要还原的文件") }
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: p, isDirectory: &isDir) else { throw notFound("要还原的文件") }
        if isDir.boolValue { throw invalid("path", "要还原的必须是一个文件") }
        do {
            return try Data(contentsOf: URL(fileURLWithPath: p))
        } catch {
            throw EngineError(message: "读不了这个文件：\(error.localizedDescription)", code: "IO")
        }
    }

    /// 电脑端账本的每一行：认得的类型、正文不空的才导，其余算跳过。
    private static func jsonlRows(_ data: Data) -> (rows: [(t: String, type: String, text: String)], skipped: UInt64) {
        let types: Set<String> = ["fact", "gain", "loss", "promise", "lead", "shelved", "persona", "container"]
        var rows: [(t: String, type: String, text: String)] = []
        var skipped: UInt64 = 0
        for line in String(decoding: data, as: UTF8.self).split(whereSeparator: \.isNewline) {
            // 解析不了的行就是跳过的行（计数），不是要往上报的错误
            guard let obj = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any],
                  let type = obj["type"] as? String, types.contains(type),
                  let text = (obj["text"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else {
                skipped += 1
                continue
            }
            rows.append((t: (obj["t"] as? String) ?? iso(Date()), type: type, text: text))
        }
        return (rows, skipped)
    }

    /// 按内容认（不看扩展名）：演示导出包、每行都是 JSON 对象的电脑端账本，其余认不出。
    private static func inspect(_ data: Data) -> ArkCheck {
        let text = String(decoding: data, as: UTF8.self)
        if text.hasPrefix(exportMagic) {
            let lines = text.split(separator: "\n").map(String.init)
            func value(_ key: String) -> String? {
                lines.first(where: { $0.hasPrefix(key) }).map { String($0.dropFirst(key.count)) }
            }
            let rows = value("账本：")?.split(separator: "，").last.flatMap { UInt64($0.replacingOccurrences(of: " 行", with: "")) } ?? 0
            let sessions = value("会话：").flatMap { UInt32($0.replacingOccurrences(of: " 个", with: "")) } ?? 0
            return ArkCheck(
                kind: .mobileExport, ok: true, label: value("标签："), createdAt: value("导出时间："),
                files: 3, bytes: UInt64(data.count), ledgerRows: rows, sessions: sessions,
                manifestOk: true, problems: [], blocked: []
            )
        }
        let lines = text.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        if !lines.isEmpty && lines.allSatisfy({ $0.hasPrefix("{") && $0.hasSuffix("}") }) {
            let parsed = jsonlRows(data)
            let ok = !parsed.rows.isEmpty
            return ArkCheck(
                kind: .desktopLedgerJsonl, ok: ok, label: nil, createdAt: nil,
                files: 1, bytes: UInt64(data.count), ledgerRows: UInt64(parsed.rows.count), sessions: 0,
                manifestOk: nil, problems: ok ? [] : ["没有能导入的行"], blocked: []
            )
        }
        return ArkCheck(
            kind: .unknown, ok: false, label: nil, createdAt: nil,
            files: 0, bytes: UInt64(data.count), ledgerRows: 0, sessions: 0, manifestOk: nil,
            problems: ["认不出这个文件：既不是本 App 的导出包，也不是电脑端方舟的 mo-ledger.jsonl"], blocked: []
        )
    }

    func arkVerify(path: String) async throws -> ArkCheck {
        let data = try Self.readArkFile(path)
        await Self.pause(200)
        return Self.inspect(data)
    }

    func arkRestore(path: String, dryRun: Bool) async throws -> ArkRestoreResult {
        let data = try Self.readArkFile(path)
        await Self.pause(dryRun ? 200 : 500)
        let check = Self.inspect(data)
        let digest = Self.sha256Hex(data)
        return try locked {
            if !dryRun { try writableLocked(ledgerWrite: false) }
            var r = ArkRestoreResult(
                kind: check.kind, dryRun: dryRun, importedRows: 0, skippedRows: 0, restoredFiles: 0,
                restartRequired: false, backupPath: nil, problems: check.problems
            )
            guard check.ok else {
                if r.problems.isEmpty { r.problems.append("校验没通过，不能还原") }
                return r
            }
            switch check.kind {
            case .desktopLedgerJsonl:
                let parsed = Self.jsonlRows(data)
                let fresh = !importedArkFiles.contains(digest)
                if dryRun {
                    r.importedRows = fresh ? UInt64(parsed.rows.count) : 0
                    r.skippedRows = fresh ? parsed.skipped : 0
                } else if fresh {
                    // 账本只读时并不进去（同引擎的账本闸门）
                    try writableLocked(ledgerWrite: true)
                    for row in parsed.rows {
                        ledger.append(LedgerRow(
                            rowId: UInt64(ledger.count + 1), t: row.t, entryType: row.type, text: row.text,
                            ledgerRef: nil, byUser: false, imported: true, origin: nil, legacyLine: nil
                        ))
                    }
                    importedArkFiles.insert(digest)
                    r.importedRows = UInt64(parsed.rows.count)
                    r.skippedRows = parsed.skipped
                }
            case .mobileExport:
                r.restoredFiles = check.files
                if !dryRun {
                    restoreStaged = true
                    stagedLabel = check.label
                    r.restartRequired = true
                    r.backupPath = "Application Support/AgentSoul.before-restore-\(Self.stamp())"
                }
            case .unknown:
                r.problems.append("认不出这个文件")
            }
            return r
        }
    }

    /// 同引擎：先「关掉」（在跑的回合一律取消），再「打开」（换上暂存的还原）。
    /// -fake-restart-fail 一律失败，-fake-restart-fail-once 只有第一次失败；失败时回合也已经取消了，可以再调一次。
    func restartEngine() async throws -> String? {
        let fail: Bool = locked {
            restartAttempts += 1
            return options.restartFail || (options.restartFailOnce && restartAttempts == 1)
        }
        let running: [FakeTurnRun] = locked { Array(runs.values) }
        for r in running { r.cancel() }
        await Self.pause(400)
        if fail {
            throw EngineError(message: "引擎没能重新打开：数据目录被占着（演示），可以再试一次", code: "ENGINE_OPEN")
        }
        return locked { () -> String? in
            lastDoctor = nil
            guard restoreStaged else {
                restoreNoteText = nil
                return nil
            }
            restoreStaged = false
            applyRestoreLocked()
            let label = stagedLabel.map { "「\($0)」" } ?? ""
            let note = "已换上还原的数据\(label)；原来的数据挪到了旁边的 AgentSoul.before-restore-\(Self.stamp())；本机的供应商、密钥和设置照旧（演示）"
            restoreNoteText = note
            return note
        }
    }

    func lastRestoreNote() async -> String? {
        locked { restoreNoteText }
    }

    /// 调用方已持锁。演示的「换根」：多出一个还原来的会话。
    private func applyRestoreLocked() {
        let sid = "s_fake_restored"
        guard frameStore[sid] == nil else { return }
        let now = Self.nowMs()
        sessions.append(SessionItem(id: sid, title: "还原来的会话（演示）", updatedAt: now, frames: 0, archived: false, activeTurn: nil))
        frameStore[sid] = []
        appendFrameLocked(sid, kind: "user", text: "这是导出包里带来的一句话（演示）", at: now - 60_000)
        appendFrameLocked(sid, kind: "assistant", text: "还原好了，之前聊的都在。（演示）", at: now)
    }

    // —— G09. 体检、诊断、六层 ——

    /// 六层（同 soul-core layers.rs）：id、名字、管的资源、体检项、权威源。
    private static let layerTable: [(id: String, name: String, resource: String, checks: [String], authority: [String])] = [
        ("echo", "Ⅰ ECHO · 生命核心", "上下文空间：会满，满了要丢，丢了还要能找回来", ["doorsign", "anchor", "index", "self", "mo"], ["ledger/", "hub/index/", "soul/SELF.md"]),
        ("vital", "Ⅱ VITAL · 稳态", "时间与方向：预算会烧光，轮数有限", ["vital", "loop", "heartbeat", "clock"], ["config/harness.json"]),
        ("capability", "Ⅲ 能力", "不管稀缺资源", ["tools", "sandbox"], []),
        ("archive", "Ⅳ 档案", "对外可访问：唯一看得见的那一层", ["archive"], ["soul/"]),
        ("ops", "Ⅴ 运维", "让前四层持续跑下去", ["assets", "migrate"], ["config/"]),
        ("event", "Ⅵ 事件层", "人的注意力：什么值得叫醒我、什么只记录、什么必须问你", ["events"], ["events/"]),
    ]

    private static let checkLabels: [String: String] = [
        "doorsign": "门牌回取", "anchor": "门牌解析与抽样回取", "index": "检索索引", "self": "SELF 预算", "mo": "账本完整性",
        "vital": "预算与水位", "loop": "绕圈与空转", "heartbeat": "心跳", "clock": "时钟",
        "tools": "工具", "sandbox": "沙盒", "archive": "门面文件", "assets": "骨架与模板", "migrate": "迁移", "events": "事件与收件箱",
    ]

    /// 调用方已持锁。演示体检的逐项结果：index 固定 warn，anchor 只在深检里跑，心跳没跑过是 pending，账本只读时 mo 是 error。
    private func doctorStatusLocked(_ id: String, mode: DoctorDepth) -> (String, String) {
        switch id {
        case "anchor":
            return mode == .deep ? ("ok", "抽样回取了 5 个门牌，都取得回来（演示）") : ("pending", "深检才跑")
        case "index":
            return ("warn", "索引落后：最新几帧还没进索引，跑一次心跳会补上（演示）")
        case "heartbeat":
            return heartbeats > 0 ? ("ok", "最近一次心跳正常（演示）") : ("pending", "这次打开以来还没跑过心跳")
        case "mo":
            if let ro = readOnly { return ("error", "账本只读：\(ro.reason)") }
            return ("ok", "账本 \(ledger.count) 行，哈希链完整（演示）")
        case "sandbox":
            return ("info", "工具只能碰数据目录里的 workspace/（演示）")
        default:
            return ("ok", "正常（演示）")
        }
    }

    func runDoctor(_ mode: DoctorDepth) async -> DoctorSheet {
        await Self.pause(mode == .deep ? 500 : 200)
        let sheet: DoctorSheet = locked {
            var checks: [DoctorCheck] = []
            for layer in Self.layerTable {
                for id in layer.checks {
                    let (status, detail) = doctorStatusLocked(id, mode: mode)
                    checks.append(DoctorCheck(
                        id: id, label: Self.checkLabels[id] ?? id, status: status, detail: detail,
                        evidence: status == "warn" || status == "error" ? ["演示数据"] : [], deep: id == "anchor"
                    ))
                }
            }
            func count(_ s: String) -> UInt32 { UInt32(checks.filter { $0.status == s }.count) }
            let nOk = count("ok"), nWarn = count("warn"), nError = count("error")
            let overall = nError > 0 ? "error" : (nWarn > 0 ? "warn" : (nOk > 0 ? "ok" : "pending"))
            let s = DoctorSheet(
                at: Self.iso(Date()), mode: mode, overall: overall,
                ok: nOk, warn: nWarn, error: nError, pending: count("pending"), info: count("info"),
                ms: mode == .deep ? 420 : 35, checks: checks
            )
            lastDoctor = s
            return s
        }
        // 同引擎：体检报告也经引擎事件推一次（EngineBus.lastDoctor）
        signals.send(.doctor(sheet.digest))
        return sheet
    }

    func lastDoctorReport() async -> DoctorSheet? {
        locked { lastDoctor }
    }

    func diagnose(checkIds: [String]) async -> [CheckDiagnosis] {
        checkIds.map { Self.diagnosis($0) }
    }

    private static func diagnosis(_ id: String) -> CheckDiagnosis {
        switch id {
        case "index":
            return CheckDiagnosis(
                checkId: id, says: "检索索引落后了：最新几帧还没进索引（演示）",
                means: "主动想起和检索暂时找不到最新的内容；检索时勾上「也查最新」还能查到",
                locations: ["hub/index/meta.json"], fix: "跑一次心跳，会补建索引", lookAt: "设置 → 心跳"
            )
        case "heartbeat":
            return CheckDiagnosis(
                checkId: id, says: "这次打开以来还没跑过心跳（演示）", means: "索引、收件箱、自检都靠心跳往前推",
                locations: ["hub/heartbeat/"], fix: "点「立即心跳」，或者等系统的周期任务", lookAt: "设置 → 心跳"
            )
        case "mo":
            return CheckDiagnosis(
                checkId: id, says: "账本只读（演示）", means: "账本写不进去，承诺和主导都记不下来",
                locations: ["ledger/"], fix: "照顶部只读横幅的说明处理，再把 App 彻底关掉重开", lookAt: "顶部的只读横幅"
            )
        default:
            return CheckDiagnosis(checkId: id, says: "\(id) 这一项正常（演示）", means: "不用处理", locations: [], fix: "无", lookAt: "体检页")
        }
    }

    /// 调用方已持锁。会话诊断找哪个会话：nil 取最近更新的；给了先按完整 id，再按唯一片段。
    private func resolveSessionLocked(_ raw: String?) throws -> String {
        let s = raw?.trimmingCharacters(in: .whitespaces) ?? ""
        if s.isEmpty {
            guard let latest = sessions.max(by: { $0.updatedAt < $1.updatedAt }) else { throw Self.notFound("会话（还没有任何会话）") }
            return latest.id
        }
        if sessions.contains(where: { $0.id == s }) { return s }
        let hits = sessions.filter { $0.id.contains(s) }
        if hits.count == 1 { return hits[0].id }
        if hits.isEmpty { throw Self.notFound("会话 \(s)") }
        throw Self.notFound("会话片段「\(s)」对上了 \(hits.count) 个：\(hits.prefix(5).map { $0.id }.joined(separator: "、"))")
    }

    /// 演示判据：≥ 4 帧给一条绕圈，≥ 8 帧再给一条空转，≥ 40 帧再给一条重复（-fake-history 那个会话三条都有）。
    func sessionDiagnose(sessionId: String?, kind: DiagnoseKind?, limit: UInt32) async throws -> [SessionFinding] {
        await Self.pause(150)
        return try locked {
            let sid = try resolveSessionLocked(sessionId)
            let frames = frameStore[sid] ?? []
            var out: [SessionFinding] = []
            func range(_ from: Int, _ to: Int) -> (UInt64, UInt64, String) {
                let a = frames[from].seq
                let b = frames[to].seq
                return (a, b, "v4log:\(sid)#seq=\(a)-\(b)")
            }
            if frames.count >= 4 {
                let (a, b, ptr) = range(0, 3)
                out.append(SessionFinding(
                    sessionId: sid, kind: .spin, fromSeq: a, toSeq: b, ptr: ptr,
                    summary: "同一个工具调用连续失败了 3 次，中间没换办法（演示）", score: 3, count: 3,
                    sample: "soul_echo_search {\"query\":\"周末\"}", alive: nil
                ))
            }
            if frames.count >= 8 {
                let (a, b, ptr) = range(frames.count - 4, frames.count - 1)
                out.append(SessionFinding(
                    sessionId: sid, kind: .empty, fromSeq: a, toSeq: b, ptr: ptr,
                    summary: "连续 4 条助手输出几乎没有内容（演示）", score: 4, count: 4, sample: nil, alive: nil
                ))
            }
            if frames.count >= 40 {
                let (a, b, ptr) = range(10, 30)
                out.append(SessionFinding(
                    sessionId: sid, kind: .repeated, fromSeq: a, toSeq: b, ptr: ptr,
                    summary: "同一大段文字出现了 5 次（演示）", score: 5, count: 5, sample: "这是演示用的长回复，用来把上下文撑大一些…", alive: nil
                ))
            }
            let picked = out.filter { kind == nil || $0.kind == kind }.sorted { $0.score > $1.score }
            return Array(picked.prefix(Int(min(max(limit, 1), 100))))
        }
    }

    func layersStatus() async -> [LayerHealth] {
        locked {
            Self.layerTable.map { (l) -> LayerHealth in
                guard let d = lastDoctor else {
                    return LayerHealth(id: l.id, name: l.name, health: "pending", summary: "\(l.resource)。还没体检过", checks: l.checks, authority: l.authority)
                }
                let statuses = l.checks.map { id in d.checks.first(where: { $0.id == id })?.status ?? "pending" }
                let health = statuses.contains("error") ? "error" : (statuses.contains("warn") ? "warn" : (statuses.contains("ok") ? "ok" : "pending"))
                let tally = ["ok", "warn", "error", "pending", "info"].compactMap { (s) -> String? in
                    let n = statuses.filter { $0 == s }.count
                    return n > 0 ? "\(s) \(n)" : nil
                }.joined(separator: " / ")
                return LayerHealth(
                    id: l.id, name: l.name, health: health, summary: "\(l.resource)。最近一次体检（\(d.at)）：\(tally)",
                    checks: l.checks, authority: l.authority
                )
            }
        }
    }

    // —— G11. 自主 ——

    func autonomySettings() async -> AutonomyPrefs {
        locked { autonomy }
    }

    func setAutonomy(_ prefs: AutonomyPrefs) async throws {
        try locked {
            try writableLocked(ledgerWrite: false)
            if let q = prefs.quietHours, q.start > 23 || q.end > 23 {
                throw EngineError(message: "安静时段的小时要在 0–23", code: "INVALID_QUIET_HOURS", field: "quietHours")
            }
            if let t = prefs.targetSession?.trimmingCharacters(in: .whitespaces), !t.isEmpty, !sessions.contains(where: { $0.id == t }) {
                throw Self.notFound("会话 \(t)")
            }
            var p = prefs
            p.idleThresholdMinutes = min(max(p.idleThresholdMinutes, 1), 1440)
            p.warmupMinutes = min(p.warmupMinutes, 1440)
            p.maxRunsPerDay = min(max(p.maxRunsPerDay, 1), 96)
            autonomy = p
        }
    }

    /// 演示判定：没开 DISABLED；整体只读 READ_ONLY；供应商没配好 NO_CHANNEL；没有会话 NO_TARGET；否则 USER_PRESENT（App 在前台）。
    func autonomyStatus() async -> AutonomyState {
        locked {
            let a = autonomy
            let verdict: (String, String)
            if !a.enabled {
                verdict = ("DISABLED", "自主没打开")
            } else if readOnly?.scope == .whole {
                verdict = ("READ_ONLY", "整体只读，不会主动找你")
            } else if !readinessLocked().ready {
                verdict = ("NO_CHANNEL", "供应商还没配好，没法主动找你")
            } else if sessions.isEmpty {
                verdict = ("NO_TARGET", "还没有可以接着聊的会话")
            } else {
                verdict = ("USER_PRESENT", "你还在，静默满 \(a.idleThresholdMinutes) 分钟后才会主动找你（演示）")
            }
            let target = a.targetSession ?? sessions.max(by: { $0.updatedAt < $1.updatedAt })?.id
            return AutonomyState(
                enabled: a.enabled, decision: verdict.0, reason: verdict.1, runsToday: 0, dailyBudget: a.maxRunsPerDay,
                lastAttemptAt: nil, lastSuccessAt: nil, targetSession: target
            )
        }
    }
}

/// 一组请求的合计（假引擎的用量汇总用）。花费口径同引擎：有价目的才算；混了币种、或有用量的全没价目时为 nil；没有一条有用量的为 0。
private struct UsageTally {
    var sum = UsageSum.zero
    var cost = 0.0
    var currencies: Set<String> = []
    var used = 0
    var priced = 0

    mutating func add(_ r: RequestLog, currency: String?) {
        sum.requests += 1
        if !r.ok { sum.failures += 1 }
        sum.promptTokens += r.promptTokens
        sum.completionTokens += r.completionTokens
        sum.cachedTokens += r.cachedTokens
        sum.cacheWriteTokens += r.cacheWriteTokens
        sum.reasoningTokens += r.reasoningTokens
        if r.promptTokens + r.completionTokens > 0 { used += 1 }
        if let c = r.cost, let cur = currency {
            cost += c
            priced += 1
            currencies.insert(cur)
        }
    }

    var totals: UsageSum {
        var s = sum
        if currencies.count > 1 || (used > 0 && priced == 0) {
            s.cost = nil
        } else {
            s.cost = used == 0 ? 0 : (cost * 10_000).rounded() / 10_000
        }
        return s
    }

    var currency: String? {
        currencies.count == 1 ? currencies.first : nil
    }
}

/// 用量汇总里的一组。
private struct UsageBucket {
    var label: String
    var tally = UsageTally()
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
