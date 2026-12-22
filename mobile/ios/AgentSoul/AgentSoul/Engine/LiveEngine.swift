#if canImport(SoulCore)
import Foundation
import SoulCore

/// 真引擎：把 SoulCore（UniFFI 生成的 Swift 绑定）转成界面用的 EngineApi。
/// - 同步的引擎方法放到后台队列上调，界面不卡；
/// - 回合的回调经 SoulCore 的 TurnStream 转成 AsyncStream<TurnUpdate>（见文件末尾的 TurnPipe）；
/// - 引擎事件经 SoulCore 的 EngineEventsHub 转成 EngineSignal，由 EngineBus 订阅；
/// - 错误翻成一句人话（同安卓 EngineVm.describe）。
/// 数据目录：Application Support/AgentSoul 和 Caches/AgentSoul（大小写和 SoulCore 的 SoulPaths 一致）。
/// FFI 17：引擎可以重启（restartEngine，方舟导回导出包之后），所以持有的 SoulEngine 是可替换的（加锁）；
/// 每次调用时取一次当前引擎，旧引擎上还没返回的调用会报 Busy(ENGINE_CLOSED)。
final class LiveEngine: EngineApi, @unchecked Sendable {
    let kind = "live"

    /// 当前的引擎（restartEngine 之后换成新的）。用 engine 读，不要直接碰。
    private var current: SoulEngine
    private let engineLock = NSLock()
    /// 正在重启（同一时刻只许一次）。
    private var restarting = false
    /// 打开引擎用的配置和加密器：重启时原样再用一次（同 SoulCore 的 SoulHost.restart）。
    private let config: EngineConfig
    private let cipher: SecretCipher
    /// 缓存根（Caches/AgentSoul）：方舟导回的文件复制到它下面的 ark-import/。
    private let cacheDir: URL
    /// 最近一次打开引擎时的换根说明（BootstrapReport.restoreNote）。
    private let restoreNote: LockedValue<String?>
    /// 这个引擎最近一次的完整体检报告（runDoctor 的返回值，或者心跳里体检推过来的）。重启后清空。
    private let lastDoctor = LockedValue<DoctorReport?>(nil)

    /// 当前的引擎。
    private var engine: SoulEngine {
        engineLock.lock()
        defer { engineLock.unlock() }
        return current
    }

    private let queue = DispatchQueue(label: "dev.agentsoul.engine", qos: .userInitiated, attributes: .concurrent)
    /// 引擎事件中心：回合开始 / 结束和 attention 走它的钩子（派发线程上同步记时），其余走订阅。
    private let hub: EngineEventsHub
    /// 推给 EngineBus 的信号。
    private let signals: SignalHub
    /// 回合开始时间和来源；保证每个回合只发一次 turnEnded。
    private let tracker: TurnTracker
    private var pump: Task<Void, Never>? = nil
    /// 每个回合当前接着的那条流：同一回合再接一次时，旧的那条直接结束（不带 finished）。
    private let pipesLock = NSLock()
    private var pipes: [String: TurnPipe] = [:]

    private init(
        engine: SoulEngine, hub: EngineEventsHub, signals: SignalHub, tracker: TurnTracker,
        config: EngineConfig, cipher: SecretCipher, cacheDir: URL, restoreNote: String?
    ) {
        self.current = engine
        self.hub = hub
        self.signals = signals
        self.tracker = tracker
        self.config = config
        self.cipher = cipher
        self.cacheDir = cacheDir
        self.restoreNote = LockedValue(restoreNote)
    }

    deinit {
        pump?.cancel()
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
            let signals = SignalHub()
            let tracker = TurnTracker()
            let hub = EngineEventsHub()
            // 钩子在引擎的派发线程上同步调用：只做加锁登记和 send，不阻塞，不回头调引擎
            hub.hooks = EngineEventHooks(
                turnStarted: { brief in
                    let t = LiveEngine.runningTurn(brief)
                    tracker.began(turnId: t.turnId, sessionId: t.sessionId, origin: t.origin)
                    signals.send(.turnStarted(t))
                },
                turnFinished: { turnId, outcome in
                    // 有回合流的回合已经在流的 finished 里发过（带步数，先到）；这里补没有流的（自主回合、还没接回的续跑）
                    if let ev = tracker.finished(turnId: turnId, outcome: LiveEngine.endOf(outcome), steps: nil, sessionIdHint: nil) {
                        signals.send(.turnEnded(ev))
                    }
                },
                attention: { item in
                    signals.send(.attention(LiveEngine.attention(item)))
                }
            )
            let cipher = KeychainCipher()
            let e = try SoulEngine.open(config: config, cipher: cipher, events: hub)
            // 冷启动时如果有没换完的还原（上次换到一半进程被杀），打开时会接着换完，这里有一句说明
            let note = e.bootstrapReport().restoreNote
            let live = LiveEngine(
                engine: e, hub: hub, signals: signals, tracker: tracker,
                config: config, cipher: cipher, cacheDir: cacheDir, restoreNote: note
            )
            live.startPump()
            return live
        } catch {
            throw LiveEngine.map(error)
        }
    }

    /// 订阅引擎事件（引擎打开后只启动一次）：收件箱、只读、体检、心跳转成 EngineSignal。
    private func startPump() {
        let stream = hub.subscribe()
        let signals = self.signals
        let doctorBox = self.lastDoctor
        pump = Task.detached {
            for await event in stream {
                switch event {
                case let .inboxChanged(unread):
                    signals.send(.inboxChanged(unread: unread))
                case let .readOnly(state):
                    signals.send(.readOnly(state.map(LiveEngine.readOnlyInfo)))
                case let .doctor(report):
                    doctorBox.set(report)
                    signals.send(.doctor(LiveEngine.doctor(report)))
                case let .heartbeat(outcome):
                    signals.send(.heartbeat(LiveEngine.heartbeatResult(outcome)))
                default:
                    // 回合开始 / 结束和 attention 走钩子；以后新加的引擎事件（FFI 17 起）也落在这里，先不处理
                    break
                }
            }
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

    /// 在后台队列上调不抛的同步引擎方法。
    private func ioValue<T>(_ body: @escaping () -> T) async -> T {
        await withCheckedContinuation { (cont: CheckedContinuation<T, Never>) in
            queue.async {
                cont.resume(returning: body())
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
        if let e = error as? SoulError { return EngineError(message: describe(e), code: code(e), field: field(e), remote: remoteFailure(e)) }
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
        case .NotFound: return EngineErrorCode.notFound
        default: return nil
        }
    }

    private static func field(_ e: SoulError) -> String? {
        if case let .Invalid(_, field, _) = e { return field }
        return nil
    }

    // —— 转换 ——

    private static func readiness(_ r: LlmReadiness) -> Readiness {
        Readiness(ready: r.ready, provider: r.provider, model: r.model, reason: r.reason, reasoningEffort: r.reasoningEffort)
    }

    private static func appStatus(_ s: EngineStatus) -> AppStatus {
        AppStatus(
            onboardingDone: s.onboardingDone,
            ledgerName: s.ledgerName,
            ledgerRows: s.ledgerRows,
            llm: readiness(s.llm),
            readOnly: s.readOnly.map(LiveEngine.readOnlyInfo),
            activeTurns: s.activeTurns,
            pendingResolutions: s.pendingResolutions,
            unreadInbox: s.unreadInbox
        )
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
        SessionItem(
            id: s.sessionId, title: s.title, updatedAt: s.updatedAt, frames: s.frames, archived: s.archived, activeTurn: s.activeTurn,
            model: s.model.map(LiveEngine.choice)
        )
    }

    private static func frame(_ f: FrameView) -> FrameItem {
        FrameItem(
            seq: f.seq, kind: f.kind, subKind: f.subKind, t: f.t, text: f.text, toolName: f.toolName, steer: f.steer, images: f.images,
            reasoning: f.reasoning,
            rewoundAway: f.rewoundAway,
            rewind: f.rewind.map {
                RewindNote(targetCheckpointId: $0.targetCheckpointId, label: $0.label, hiddenFrames: $0.hiddenFrames, safetyCheckpointId: $0.safetyCheckpointId)
            }
        )
    }

    static func checkpointEntry(_ c: CheckpointInfo) -> CheckpointEntry {
        CheckpointEntry(
            checkpointId: c.checkpointId, seq: c.seq, createdAt: c.createdAt, kind: c.kind, reason: c.reason, label: c.label,
            frameCount: c.frameCount, estimatedTokens: c.estimatedTokens, current: c.current
        )
    }

    static func checkpointCompare(_ d: CheckpointDiff) -> CheckpointCompare {
        CheckpointCompare(
            fromId: d.fromId, toId: d.toId,
            fromFrames: d.from.frameCount, fromTokens: d.from.estimatedTokens,
            toFrames: d.to.frameCount, toTokens: d.to.estimatedTokens,
            deltaFrames: d.deltaFrames, deltaTokens: d.deltaTokens,
            addedKinds: d.addedKinds, removedKinds: d.removedKinds,
            addedPreviews: d.addedPreviews.map { CheckpointPreviewRow(seq: $0.seq, kind: $0.kind, preview: $0.preview) }
        )
    }

    static func echoWhy(_ e: EchoExplain) -> EchoWhy {
        EchoWhy(
            matchKind: e.matchKind, matchedTerms: e.matchedTerms, totalTerms: e.totalTerms, matchedTermList: e.matchedTermList,
            lexicalScore: e.lexicalScore, temporalBoost: e.temporalBoost, temporalReason: e.temporalReason,
            rank: e.rank, channels: e.channels
        )
    }

    private static func ledgerRow(_ e: LedgerEntryView) -> LedgerRow {
        LedgerRow(
            rowId: e.rowId, t: e.t, entryType: e.entryType, text: e.text, ledgerRef: e.ledgerRef,
            byUser: e.byUser, imported: e.imported, origin: e.origin, legacyLine: e.legacyLine
        )
    }

    static func usage(_ u: UsageView) -> TurnUsage {
        TurnUsage(promptTokens: u.promptTokens, completionTokens: u.completionTokens, cachedTokens: u.cachedTokens, reasoningTokens: u.reasoningTokens, calls: u.calls)
    }

    static func source(_ o: TurnOrigin) -> TurnSource {
        switch o {
        case .user: return .user
        case .resume: return .resume
        case .autonomy: return .autonomy
        default: return .user
        }
    }

    static func origin(_ s: TurnSource) -> TurnOrigin {
        switch s {
        case .user: return .user
        case .resume: return .resume
        case .autonomy: return .autonomy
        }
    }

    static func runningTurn(_ b: TurnBrief) -> RunningTurn {
        RunningTurn(turnId: b.turnId, sessionId: b.sessionId, origin: LiveEngine.source(b.origin), startedAt: b.startedAt)
    }

    /// 只有结局、没有详情时（引擎事件 onTurnFinished）。
    static func endOf(_ o: TurnOutcome) -> TurnEnd {
        switch o {
        case .completed: return .completed
        case .cancelled: return .cancelled
        case .failed: return .failed("回合失败")
        case .interrupted: return .interrupted
        case .unconfirmed: return .unconfirmed
        case .stepLimit: return .stepLimit
        case .loopFused: return .loopFused
        default: return .failed("回合结束：\(o)")
        }
    }

    static func outcome(_ e: TurnEnd) -> TurnOutcome {
        switch e {
        case .completed: return .completed
        case .cancelled: return .cancelled
        case .failed: return .failed
        case .interrupted: return .interrupted
        case .unconfirmed: return .unconfirmed
        case .stepLimit: return .stepLimit
        case .loopFused: return .loopFused
        }
    }

    static func readOnlyInfo(_ s: ReadOnlyState) -> ReadOnlyInfo {
        let scope: ReadOnlyScope
        switch s.level {
        case .ledgerOnly: scope = .ledgerOnly
        case .whole: scope = .whole
        default: scope = .whole
        }
        return ReadOnlyInfo(scope: scope, code: s.code, reason: s.reason)
    }

    static func attentionType(_ k: AttentionKind) -> AttentionType {
        switch k {
        case .askUser: return .askUser
        case .approval: return .approval
        case .inboxOverdue: return .inboxOverdue
        default: return .askUser
        }
    }

    static func attentionKind(_ t: AttentionType) -> AttentionKind {
        switch t {
        case .askUser: return .askUser
        case .approval: return .approval
        case .inboxOverdue: return .inboxOverdue
        }
    }

    static func attention(_ a: AttentionItem) -> AttentionEvent {
        AttentionEvent(type: LiveEngine.attentionType(a.kind), sessionId: a.sessionId, turnId: a.turnId, title: a.title, preview: a.body)
    }

    static func checkStatus(_ s: CheckStatus) -> String {
        switch s {
        case .ok: return "ok"
        case .warn: return "warn"
        case .error: return "error"
        case .pending: return "pending"
        case .info: return "info"
        default: return "\(s)"
        }
    }

    static func doctor(_ r: DoctorReport) -> DoctorDigest {
        DoctorDigest(
            at: r.at, overall: LiveEngine.checkStatus(r.overall),
            ok: r.counts.ok, warn: r.counts.warn, error: r.counts.error, pending: r.counts.pending, info: r.counts.info,
            ms: r.ms
        )
    }

    static func heartbeatResult(_ o: HeartbeatOutcome) -> HeartbeatResult {
        HeartbeatResult(
            runId: o.runId,
            ran: o.ran,
            skipped: o.skipped,
            resumed: o.resumed,
            steps: o.steps.map { HeartbeatStep(step: $0.step, status: LiveEngine.checkStatus($0.status), ms: $0.ms, note: $0.note) },
            autonomy: o.autonomy.map { AutonomyResult(acted: $0.acted, reason: $0.reason, phase: $0.phase, delivered: $0.delivered) }
        )
    }

    static func trigger(_ r: HeartbeatReason) -> HeartbeatTrigger {
        switch r {
        case .coldStart: return .coldStart
        case .foreground: return .foreground
        case .periodic: return .periodic
        case .autonomyPeriodic: return .autonomyPeriodic
        case .manual: return .manual
        }
    }

    static func windowOrigin(_ w: WindowSource) -> WindowOrigin {
        switch w {
        case .user: return .user
        case .upstream: return .upstream
        case .preset: return .preset
        default: return .fallback // WindowSource.Default（以及以后新加的）
        }
    }

    static func customization(_ o: ModelOverride) -> ModelCustomization {
        ModelCustomization(
            provider: o.provider, model: o.model,
            contextWindow: o.contextWindow, maxOutputTokens: o.maxOutputTokens,
            supportsVision: o.supportsVision, supportsReasoning: o.supportsReasoning,
            reasoningEfforts: o.reasoningEfforts, defaultReasoningEffort: o.defaultReasoningEffort,
            disableThinkingCompat: o.disableThinkingCompat
        )
    }

    static func overrideOf(_ c: ModelCustomization) -> ModelOverride {
        ModelOverride(
            provider: c.provider, model: c.model,
            contextWindow: c.contextWindow, maxOutputTokens: c.maxOutputTokens,
            supportsVision: c.supportsVision, supportsReasoning: c.supportsReasoning,
            reasoningEfforts: c.reasoningEfforts, defaultReasoningEffort: c.defaultReasoningEffort,
            disableThinkingCompat: c.disableThinkingCompat
        )
    }

    static func profile(_ v: ModelProfileView) -> ModelProfile {
        ModelProfile(
            provider: v.provider, model: v.model, name: v.name,
            contextWindow: v.contextWindow, windowSource: LiveEngine.windowOrigin(v.windowSource),
            maxOutputTokens: v.maxOutputTokens, maxOutputLimit: v.maxOutputLimit,
            supportsVision: v.supportsVision, supportsReasoning: v.supportsReasoning,
            reasoningEfforts: v.reasoningEfforts, defaultReasoningEffort: v.defaultReasoningEffort,
            disableThinkingCompat: v.disableThinkingCompat, budgetTokens: v.budgetTokens,
            customization: v.userOverride.map(LiveEngine.customization)
        )
    }

    static func contextUsage(_ v: ContextVitals) -> ContextUsage {
        let level: ContextUsageLevel
        switch v.level {
        case .ok: level = .ok
        case .warn: level = .warn
        case .alert: level = .alert
        case .emergency: level = .emergency
        default: level = .emergency
        }
        return ContextUsage(
            sessionId: v.sessionId, provider: v.provider, model: v.model,
            estimatedTokens: v.estimatedTokens, windowTokens: v.windowTokens,
            windowSource: LiveEngine.windowOrigin(v.windowSource), budgetTokens: v.budgetTokens,
            usageRatio: v.usageRatio, level: level,
            watermarkWarn: v.watermarkWarn, watermarkAlert: v.watermarkAlert, watermarkEmergency: v.watermarkEmergency,
            frameCount: v.frameCount, lastCheckpointSeq: v.lastCheckpointSeq,
            calibrated: v.calibrated, canCompact: v.canCompact
        )
    }

    static func compactResult(_ r: CompactReport) -> CompactResult {
        CompactResult(
            compacted: r.compacted, reason: r.reason,
            summarySeq: r.summarySeq, coveredFromSeq: r.coveredFromSeq, coveredToSeq: r.coveredToSeq, tailStartSeq: r.tailStartSeq,
            compactedFrames: r.compactedFrames, keptTailFrames: r.keptTailFrames,
            beforeTokens: r.beforeTokens, afterTokens: r.afterTokens, savedTokens: r.savedTokens,
            usedModel: r.usedModel, degradeReason: r.degradeReason
        )
    }

    static func pendingTurn(_ t: InterruptedTurn, title: String?, preview: String?) -> PendingTurn {
        let kind: PendingTurnKind
        switch t.kind {
        case .interrupted: kind = .interrupted
        case .unconfirmed: kind = .unconfirmed
        default: kind = .unconfirmed // 认不出来的按「结果不明」处理，更保守
        }
        return PendingTurn(
            sessionId: t.sessionId, turnId: t.turnId, kind: kind, lastSeq: t.lastSeq, at: t.at, detail: t.detail,
            sessionTitle: title, userPreview: preview
        )
    }

    static func inboxEntry(_ i: InboxItem) -> InboxEntry {
        let status: InboxEntryStatus
        switch i.status {
        case .pending: status = .pending
        case .seen: status = .seen
        case .replied: status = .replied
        case .blocked: status = .blocked
        default: status = .pending
        }
        return InboxEntry(
            id: i.id, at: i.at, tier: i.tier, title: i.title, facts: i.facts, why: i.why, status: status,
            auditDeadline: i.auditDeadline, overdue: i.overdue, charter: i.charter
        )
    }

    static func exportResult(_ r: ExportReport) -> ExportResult {
        ExportResult(
            path: r.path.isEmpty ? nil : r.path,
            files: r.files,
            bytes: r.bytes,
            excluded: r.excluded,
            blocked: r.blocked.map { SecretHit(location: $0.location, kind: $0.kind) },
            manifestSha256: r.manifestSha256
        )
    }

    // —— FFI 17 的转换（§1.17）——
    // 绑定里的枚举在这里一律穷尽地 switch、不写 default：内核以后加了值，这里编不过，正好提醒来补。

    static func choice(_ s: ModelSelection) -> ModelChoice {
        ModelChoice(provider: s.provider, model: s.model, reasoningEffort: s.reasoningEffort)
    }

    static func selection(_ c: ModelChoice) -> ModelSelection {
        ModelSelection(provider: c.provider, model: c.model, reasoningEffort: c.reasoningEffort)
    }

    static func scope(_ s: EchoSurface) -> EchoScope {
        switch s {
        case .sessions: return .sessions
        case .ledger: return .ledger
        case .docs: return .docs
        }
    }

    static func surface(_ s: EchoScope) -> EchoSurface {
        switch s {
        case .sessions: return .sessions
        case .ledger: return .ledger
        case .docs: return .docs
        }
    }

    static func searchMode(_ m: EchoMatch) -> SearchMode {
        switch m {
        case .allTerms: return SearchMode.all
        case .anyTerm: return SearchMode.any
        }
    }

    /// 枚举字段 mode 在绑定里没有默认值，这里所有字段都显式传。
    static func echoQuery(_ r: EchoSearchRequest) -> EchoQuery {
        EchoQuery(
            query: r.query,
            surfaces: r.surfaces.map(LiveEngine.surface),
            sessionId: r.sessionId,
            mode: LiveEngine.searchMode(r.mode),
            since: r.since,
            until: r.until,
            kinds: r.kinds,
            limit: r.limit,
            fresh: r.fresh,
            explain: r.explain,
            includeInjected: r.includeInjected,
            includeTranscripts: r.includeTranscripts
        )
    }

    static func echoHit(_ h: EchoHit) -> EchoSearchHit {
        EchoSearchHit(
            ptr: h.ptr, surface: LiveEngine.scope(h.surface),
            sessionId: h.sessionId, sessionTitle: h.sessionTitle, seq: h.seq, row: h.row,
            kind: h.kind, t: h.t, snippet: h.snippet, score: h.score, archived: h.archived, origin: h.origin,
            explain: h.explain.map(LiveEngine.echoWhy),
            contentClass: h.contentClass
        )
    }

    static func echoResult(_ r: EchoResult) -> EchoSearchResult {
        EchoSearchResult(
            hits: r.hits.map(LiveEngine.echoHit), indexedUnits: r.indexedUnits, indexUpdatedAt: r.indexUpdatedAt,
            temporal: r.temporal.map { EchoWindow(startMs: $0.startMs, endMs: $0.endMs, direction: $0.direction, phrases: $0.phrases) },
            verdict: r.verdict, verdictReason: r.verdictReason
        )
    }

    static func passage(_ o: EchoOpened) -> EchoPassage {
        let kind: EchoPassageKind
        switch o.kind {
        case .frames: kind = .frames
        case .ledger: kind = .ledger
        case .file: kind = .file
        }
        return EchoPassage(
            ptr: o.ptr, kind: kind, source: o.source, archived: o.archived,
            segments: o.segments.map { EchoPassageSegment(ptr: $0.ptr, label: $0.label, text: $0.text, focus: $0.focus) },
            truncated: o.truncated
        )
    }

    static func recallHint(_ r: MemoryRecall, turnId: String, turnSessionId: String) -> RecallHint {
        RecallHint(
            turnId: turnId, turnSessionId: turnSessionId,
            ptr: r.ptr, snippet: r.snippet, score: r.score, surface: LiveEngine.scope(r.surface),
            origin: r.origin, sessionId: r.sessionId, sessionTitle: r.sessionTitle, t: r.t
        )
    }

    static func huanqiPrefs(_ s: HuanqiSettings) -> HuanqiPrefs {
        HuanqiPrefs(
            autoCompact: s.autoCompact,
            watermarkWarn: s.watermarkWarn,
            watermarkAlert: s.watermarkAlert,
            watermarkEmergency: s.watermarkEmergency,
            compactWatermark: s.compactWatermark,
            compactRatio: s.compactRatio,
            keepTailFrames: s.keepTailFrames,
            contextMaxTokens: s.contextMaxTokens,
            turnFold: s.turnFold,
            processGuard: s.processGuard,
            maxSteps: s.maxSteps,
            loopRepeatLimit: s.loopRepeatLimit,
            parallelReadOnly: s.parallelReadOnly,
            budgetRatio: s.budgetRatio,
            checkpointModelFill: s.checkpointModelFill,
            checkpointKeepRelational: s.checkpointKeepRelational,
            stallDetect: s.stallDetect,
            stallThreshold: s.stallThreshold,
            containmentMin: s.containmentMin,
            recallEnabled: s.recallEnabled,
            recallMinScore: s.recallMinScore,
            recallDwellTurns: s.recallDwellTurns,
            recallCooldownTurns: s.recallCooldownTurns,
            watchdogEnabled: s.watchdogEnabled
        )
    }

    static func huanqiInput(_ p: HuanqiPrefs) -> HuanqiSettings {
        HuanqiSettings(
            autoCompact: p.autoCompact,
            watermarkWarn: p.watermarkWarn,
            watermarkAlert: p.watermarkAlert,
            watermarkEmergency: p.watermarkEmergency,
            compactWatermark: p.compactWatermark,
            compactRatio: p.compactRatio,
            keepTailFrames: p.keepTailFrames,
            contextMaxTokens: p.contextMaxTokens,
            turnFold: p.turnFold,
            processGuard: p.processGuard,
            maxSteps: p.maxSteps,
            loopRepeatLimit: p.loopRepeatLimit,
            parallelReadOnly: p.parallelReadOnly,
            budgetRatio: p.budgetRatio,
            checkpointModelFill: p.checkpointModelFill,
            checkpointKeepRelational: p.checkpointKeepRelational,
            stallDetect: p.stallDetect,
            stallThreshold: p.stallThreshold,
            containmentMin: p.containmentMin,
            recallEnabled: p.recallEnabled,
            recallMinScore: p.recallMinScore,
            recallDwellTurns: p.recallDwellTurns,
            recallCooldownTurns: p.recallCooldownTurns,
            watchdogEnabled: p.watchdogEnabled
        )
    }

    static func grouping(_ g: UsageGrouping) -> UsageGroup {
        switch g {
        case .day: return .day
        case .model: return .model
        case .provider: return .provider
        case .session: return .session
        case .origin: return .origin
        }
    }

    static func usageSum(_ t: UsageTotals) -> UsageSum {
        UsageSum(
            requests: t.requests, failures: t.failures,
            promptTokens: t.promptTokens, completionTokens: t.completionTokens, cachedTokens: t.cachedTokens,
            cacheWriteTokens: t.cacheWriteTokens, reasoningTokens: t.reasoningTokens, cost: t.cost
        )
    }

    static func usageReport(_ o: UsageOverview) -> UsageReport {
        UsageReport(
            totals: LiveEngine.usageSum(o.totals),
            rows: o.rows.map { UsageLine(key: $0.key, label: $0.label, totals: LiveEngine.usageSum($0.totals)) },
            currency: o.currency,
            unpricedRequests: o.unpricedRequests
        )
    }

    static func requestLog(_ e: RequestEvent) -> RequestLog {
        RequestLog(
            t: e.t, sessionId: e.sessionId, turnId: e.turnId, origin: LiveEngine.source(e.origin),
            provider: e.provider, model: e.model,
            promptTokens: e.promptTokens, completionTokens: e.completionTokens, cachedTokens: e.cachedTokens,
            cacheWriteTokens: e.cacheWriteTokens, reasoningTokens: e.reasoningTokens,
            latencyMs: e.latencyMs, ok: e.ok, errorCode: e.errorCode, cost: e.cost
        )
    }

    static func priceEntry(_ p: ModelPrice) -> PriceEntry {
        let source: PriceOrigin
        switch p.source {
        case .preset: source = .preset
        case .user: source = .user
        }
        return PriceEntry(
            provider: p.provider, model: p.model, currency: p.currency,
            inputPerM: p.inputPerM, outputPerM: p.outputPerM,
            cachedInputPerM: p.cachedInputPerM, cacheWritePerM: p.cacheWritePerM,
            source: source
        )
    }

    /// source 在 setPricing 时被引擎忽略，照传。
    static func modelPrice(_ p: PriceEntry) -> ModelPrice {
        let source: PriceSource
        switch p.source {
        case .preset: source = .preset
        case .user: source = .user
        }
        return ModelPrice(
            provider: p.provider, model: p.model, currency: p.currency,
            inputPerM: p.inputPerM, outputPerM: p.outputPerM,
            cachedInputPerM: p.cachedInputPerM, cacheWritePerM: p.cacheWritePerM,
            source: source
        )
    }

    static func spendReport(_ s: SpendSummary) -> SpendReport {
        SpendReport(today: LiveEngine.usageSum(s.today), month: LiveEngine.usageSum(s.month), currency: s.currency)
    }

    static func arkKind(_ k: BundleKind) -> ArkFileKind {
        switch k {
        case .mobileExport: return .mobileExport
        case .desktopLedgerJsonl: return .desktopLedgerJsonl
        case .unknown: return .unknown
        }
    }

    static func arkCheck(_ r: ArkVerifyReport) -> ArkCheck {
        ArkCheck(
            kind: LiveEngine.arkKind(r.kind), ok: r.ok, label: r.label, createdAt: r.createdAt,
            files: r.files, bytes: r.bytes, ledgerRows: r.ledgerRows, sessions: r.sessions,
            manifestOk: r.manifestOk, problems: r.problems,
            blocked: r.blocked.map { SecretHit(location: $0.location, kind: $0.kind) }
        )
    }

    static func arkRestoreResult(_ r: ArkRestoreReport) -> ArkRestoreResult {
        ArkRestoreResult(
            kind: LiveEngine.arkKind(r.kind), dryRun: r.dryRun,
            importedRows: r.importedRows, skippedRows: r.skippedRows, restoredFiles: r.restoredFiles,
            restartRequired: r.restartRequired, backupPath: r.backupPath, problems: r.problems
        )
    }

    static func ledgerSummary(_ s: LedgerStats) -> LedgerSummary {
        LedgerSummary(
            total: s.total, local: s.local, imported: s.imported,
            byType: s.byType.map { LedgerTypeCount(entryType: $0.entryType, count: $0.count) },
            firstT: s.firstT, lastT: s.lastT,
            openPromises: s.openPromises, openShelved: s.openShelved, staleOpen: s.staleOpen,
            currentLeadRow: s.currentLeadRow
        )
    }

    static func doctorMode(_ d: DoctorDepth) -> DoctorMode {
        switch d {
        case .fast: return .fast
        case .deep: return .deep
        }
    }

    static func doctorSheet(_ r: DoctorReport) -> DoctorSheet {
        let mode: DoctorDepth
        switch r.mode {
        case .fast: mode = .fast
        case .deep: mode = .deep
        }
        return DoctorSheet(
            at: r.at, mode: mode, overall: LiveEngine.checkStatus(r.overall),
            ok: r.counts.ok, warn: r.counts.warn, error: r.counts.error, pending: r.counts.pending, info: r.counts.info,
            ms: r.ms,
            checks: r.checks.map {
                DoctorCheck(id: $0.id, label: $0.label, status: LiveEngine.checkStatus($0.status), detail: $0.detail, evidence: $0.evidence, deep: $0.deep)
            }
        )
    }

    static func checkDiagnosis(_ d: Diagnosis) -> CheckDiagnosis {
        CheckDiagnosis(checkId: d.checkId, says: d.says, means: d.means, locations: d.locations, fix: d.fix, lookAt: d.lookAt)
    }

    /// 绑定里 DiagKind 的 Repeat 是 Swift 关键字，生成成 `repeat`（带反引号），这里也带上反引号引用。
    static func diagnoseKind(_ k: DiagKind) -> DiagnoseKind {
        switch k {
        case .spin: return .spin
        case .empty: return .empty
        case .`repeat`: return .repeated
        case .dup: return .dup
        }
    }

    static func diagKind(_ k: DiagnoseKind) -> DiagKind {
        switch k {
        case .spin: return .spin
        case .empty: return .empty
        case .repeated: return .`repeat`
        case .dup: return .dup
        }
    }

    static func sessionFinding(_ f: DiagFinding) -> SessionFinding {
        SessionFinding(
            sessionId: f.sessionId, kind: LiveEngine.diagnoseKind(f.kind), fromSeq: f.fromSeq, toSeq: f.toSeq,
            ptr: f.ptr, summary: f.summary, score: f.score, count: f.count, sample: f.sample, alive: f.alive
        )
    }

    static func layerHealth(_ l: LayerStatus) -> LayerHealth {
        LayerHealth(id: l.id, name: l.name, health: LiveEngine.checkStatus(l.health), summary: l.summary, checks: l.checks, authority: l.authority)
    }

    static func autonomyPrefs(_ s: AutonomySettings) -> AutonomyPrefs {
        AutonomyPrefs(
            enabled: s.enabled,
            idleThresholdMinutes: s.idleThresholdMinutes,
            warmupMinutes: s.warmupMinutes,
            maxRunsPerDay: s.maxRunsPerDay,
            quietHours: s.quietHours.map { QuietWindow(start: $0.start, end: $0.end) },
            targetSession: s.targetSession
        )
    }

    static func autonomyInput(_ p: AutonomyPrefs) -> AutonomySettings {
        AutonomySettings(
            enabled: p.enabled,
            idleThresholdMinutes: p.idleThresholdMinutes,
            warmupMinutes: p.warmupMinutes,
            maxRunsPerDay: p.maxRunsPerDay,
            quietHours: p.quietHours.map { QuietHours(start: $0.start, end: $0.end) },
            targetSession: p.targetSession
        )
    }

    static func autonomyState(_ s: AutonomyStatus) -> AutonomyState {
        AutonomyState(
            enabled: s.enabled, decision: s.decision, reason: s.reason,
            runsToday: s.runsToday, dailyBudget: s.dailyBudget,
            lastAttemptAt: s.lastAttemptAt, lastSuccessAt: s.lastSuccessAt, targetSession: s.targetSession
        )
    }

    // 提示音：App 类型 ↔ 绑定类型

    static func cueKind(_ k: NotifyKind) -> CueKind {
        switch k {
        case .attention: return .attention
        case .done: return .done
        default: return .attention
        }
    }

    static func notifyKind(_ k: CueKind) -> NotifyKind {
        switch k {
        case .attention: return .attention
        case .done: return .done
        }
    }

    static func sound(_ m: SoundMode) -> NotifySound {
        switch m {
        case .chime: return .chime
        case .tts: return .tts
        default: return .chime
        }
    }

    static func soundMode(_ s: NotifySound) -> SoundMode {
        switch s {
        case .chime: return .chime
        case .tts: return .tts
        }
    }

    static func voiceEngine(_ e: TtsEngine) -> VoiceEngine {
        switch e {
        case .local: return .local
        case .breezeblue: return .breezeblue
        case .api: return .api
        default: return .local
        }
    }

    static func ttsEngine(_ e: VoiceEngine) -> TtsEngine {
        switch e {
        case .local: return .local
        case .breezeblue: return .breezeblue
        case .api: return .api
        }
    }

    static func voiceApiKind(_ p: TtsApiProvider) -> VoiceApiKind {
        switch p {
        case .openai: return .openai
        case .fish: return .fish
        case .cosyvoice: return .cosyvoice
        case .gptsovits: return .gptsovits
        case .doubao: return .doubao
        default: return .openai
        }
    }

    static func ttsApiProvider(_ k: VoiceApiKind) -> TtsApiProvider {
        switch k {
        case .openai: return .openai
        case .fish: return .fish
        case .cosyvoice: return .cosyvoice
        case .gptsovits: return .gptsovits
        case .doubao: return .doubao
        }
    }

    static func voiceFormat(_ f: TtsAudioFormat) -> VoiceFormat {
        switch f {
        case .wav: return .wav
        case .mp3: return .mp3
        case .auto: return .auto
        default: return .wav
        }
    }

    static func ttsFormat(_ f: VoiceFormat) -> TtsAudioFormat {
        switch f {
        case .wav: return .wav
        case .mp3: return .mp3
        case .auto: return .auto
        }
    }

    static func eventPrefs(_ e: NotifyEventSettings) -> NotifyEventPrefs {
        NotifyEventPrefs(enabled: e.enabled, minTurnSec: e.minTurnSec, mode: LiveEngine.sound(e.mode), text: e.text)
    }

    static func eventSettings(_ e: NotifyEventPrefs) -> NotifyEventSettings {
        NotifyEventSettings(enabled: e.enabled, minTurnSec: e.minTurnSec, mode: LiveEngine.soundMode(e.mode), text: e.text)
    }

    static func prefs(_ s: NotifySettings) -> NotifyPrefs {
        let l = s.tts.local
        let b = s.tts.breezeblue
        let a = s.tts.api
        return NotifyPrefs(
            enabled: s.enabled,
            volume: s.volume,
            cooldownSec: s.cooldownSec,
            attention: LiveEngine.eventPrefs(s.attention),
            done: LiveEngine.eventPrefs(s.done),
            includeAutonomy: s.includeAutonomy,
            tts: VoicePrefs(
                engine: LiveEngine.voiceEngine(s.tts.engine),
                local: LocalVoicePrefs(voice: l.voice, rate: l.rate, volume: l.volume),
                breezeblue: BreezeBluePrefs(
                    baseUrl: b.baseUrl, voiceId: b.voiceId, voiceIdEn: b.voiceIdEn, voiceIdJa: b.voiceIdJa,
                    stability: b.stability, similarityBoost: b.similarityBoost, cleanMarkdown: b.cleanMarkdown
                ),
                api: VoiceApiPrefs(provider: LiveEngine.voiceApiKind(a.provider), baseUrl: a.baseUrl, model: a.model, voice: a.voice, format: LiveEngine.voiceFormat(a.format))
            )
        )
    }

    static func settings(_ p: NotifyPrefs) -> NotifySettings {
        let l = p.tts.local
        let b = p.tts.breezeblue
        let a = p.tts.api
        return NotifySettings(
            enabled: p.enabled,
            volume: p.volume,
            cooldownSec: p.cooldownSec,
            attention: LiveEngine.eventSettings(p.attention),
            done: LiveEngine.eventSettings(p.done),
            includeAutonomy: p.includeAutonomy,
            tts: TtsSettings(
                engine: LiveEngine.ttsEngine(p.tts.engine),
                local: LocalTtsSettings(voice: l.voice, rate: l.rate, volume: l.volume),
                breezeblue: BreezeBlueSettings(
                    baseUrl: b.baseUrl, voiceId: b.voiceId, voiceIdEn: b.voiceIdEn, voiceIdJa: b.voiceIdJa,
                    stability: b.stability, similarityBoost: b.similarityBoost, cleanMarkdown: b.cleanMarkdown
                ),
                api: ApiTtsSettings(provider: LiveEngine.ttsApiProvider(a.provider), baseUrl: a.baseUrl, model: a.model, voice: a.voice, format: LiveEngine.ttsFormat(a.format))
            )
        )
    }

    static func cue(_ c: NotifyCue) -> SoundCue {
        SoundCue(
            kind: LiveEngine.cueKind(c.kind), title: c.title, text: c.text, speak: c.speak,
            engine: LiveEngine.voiceEngine(c.engine), volume: c.volume, test: c.test
        )
    }

    static func keys(_ s: NotifyStatus) -> NotifyKeys {
        NotifyKeys(
            apiHasKey: s.apiHasKey,
            breezeblueHasKey: s.breezeblueHasKey,
            apiKeyNeedsReentry: s.apiKeyNeedsReentry,
            breezeblueKeyNeedsReentry: s.breezeblueKeyNeedsReentry,
            presets: s.presets.map {
                VoicePreset(
                    provider: LiveEngine.voiceApiKind($0.provider), name: $0.name, baseUrl: $0.baseUrl,
                    model: $0.model, voice: $0.voice, format: LiveEngine.voiceFormat($0.format), note: $0.note
                )
            }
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
            protocol: draft.proto.isEmpty ? "openai" : draft.proto,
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

    func selectModel(provider: String, model: String, reasoningEffort: String?) async throws -> Readiness {
        let sel = ModelSelection(provider: provider, model: model, reasoningEffort: reasoningEffort)
        return try await io { [engine] () throws -> Readiness in
            let r = try engine.selectModel(selection: sel)
            return LiveEngine.readiness(r)
        }
    }

    func modelProfile(provider: String, model: String) async throws -> ModelProfile {
        try await io { [engine] () throws -> ModelProfile in
            let v = try engine.modelProfile(provider: provider, model: model)
            return LiveEngine.profile(v)
        }
    }

    func setModelOverride(_ customization: ModelCustomization) async throws -> ModelProfile {
        let input = LiveEngine.overrideOf(customization)
        return try await io { [engine] () throws -> ModelProfile in
            let v = try engine.setModelOverride(input: input)
            return LiveEngine.profile(v)
        }
    }

    func clearModelOverride(provider: String, model: String) async throws -> ModelProfile {
        try await io { [engine] () throws -> ModelProfile in
            let v = try engine.clearModelOverride(provider: provider, model: model)
            return LiveEngine.profile(v)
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

    func frameImage(sessionId: String, seq: UInt64, index: UInt32) async throws -> StoredImage {
        try await io { [engine] () throws -> StoredImage in
            let f = try engine.frameImage(sessionId: sessionId, seq: seq, index: index)
            return StoredImage(mime: f.mediaType, data: f.bytes)
        }
    }

    func startTurn(sessionId: String, text: String, images: [ImageAttachment], maxSteps: UInt32?) async throws -> LiveTurn {
        try ImageLimits.check(images)
        let input = UserInput(
            text: text,
            images: images.map { ImageInput(mediaType: ImageLimits.normalizedMime($0.mime), bytes: $0.data) },
            maxSteps: maxSteps
        )
        let pipe = makePipe(sessionId: sessionId)
        do {
            let handle = try await io { [engine] () throws -> TurnHandle in
                try engine.startTurn(sessionId: sessionId, input: input, observer: pipe.observer)
            }
            let turnId = handle.turnId()
            tracker.began(turnId: turnId, sessionId: sessionId, origin: .user)
            register(pipe, turnId: turnId)
            // 直接发新消息 = 放弃这个会话里的中断：让总线重读待处理中断
            signals.send(.pendingChanged)
            return LiveTurn(control: LiveTurnControl(handle: handle), updates: pipe.updates)
        } catch {
            pipe.detach()
            throw error
        }
    }

    func continueTurn(sessionId: String, maxSteps: UInt32?) async throws -> LiveTurn {
        let handle = try await io { [engine] () throws -> TurnHandle in
            try engine.continueTurn(sessionId: sessionId, maxSteps: maxSteps)
        }
        tracker.began(turnId: handle.turnId(), sessionId: sessionId, origin: .user)
        // 末尾有待续跑的中断时，引擎把它一并记成了「续跑」：让总线重读待处理中断
        signals.send(.pendingChanged)
        // 引擎先挂了一个空的 observer，这里换成我们的流（同续跑）
        return await attach(handle: handle, sessionId: sessionId)
    }

    func setSessionModel(sessionId: String, choice: ModelChoice?) async throws {
        let selection = choice.map(LiveEngine.selection)
        try await io { [engine] () throws -> Void in
            try engine.setSessionModel(sessionId: sessionId, selection: selection)
        }
    }

    func sessionModel(sessionId: String) async throws -> ModelChoice? {
        try await io { [engine] () throws -> ModelChoice? in
            let s = try engine.sessionModel(sessionId: sessionId)
            return s.map(LiveEngine.choice)
        }
    }

    // —— 中断、接回 ——

    func pendingResolutions() async -> [PendingTurn] {
        await ioValue { [engine] () -> [PendingTurn] in
            let raw = engine.pendingResolutions()
            if raw.isEmpty { return [] }
            var titles: [String: String] = [:]
            for s in engine.listSessions(filter: SessionFilter(archived: false)) {
                if let t = s.title { titles[s.sessionId] = t }
            }
            return raw.map { t in
                LiveEngine.pendingTurn(t, title: titles[t.sessionId], preview: LiveEngine.lastUserText(engine, sessionId: t.sessionId, upTo: t.lastSeq))
            }
        }
    }

    /// 被中断的那句用户原话：lastSeq（含）之前最近的一条用户帧，前 80 字。取不到是 nil。
    private static func lastUserText(_ engine: SoulEngine, sessionId: String, upTo seq: UInt64) -> String? {
        guard let page = try? engine.frames(sessionId: sessionId, beforeSeq: seq &+ 1, limit: 40) else { return nil }
        guard let f = page.frames.last(where: { $0.kind == "user" }) else { return nil }
        let t = f.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if t.isEmpty { return nil }
        return t.count > 80 ? String(t.prefix(80)) + "…" : t
    }

    func resolveInterrupted(sessionId: String, action: ResolveAction) async throws -> LiveTurn? {
        let a: InterruptAction = (action == .resume) ? .resume : .abandon
        let handle = try await io { [engine] () throws -> TurnHandle? in
            try engine.resolveInterrupted(sessionId: sessionId, action: a)
        }
        signals.send(.pendingChanged)
        guard let h = handle else { return nil }
        tracker.began(turnId: h.turnId(), sessionId: sessionId, origin: .resume)
        // 引擎先挂了一个空的 observer，这里换成我们的流
        return await attach(handle: h, sessionId: sessionId)
    }

    func activeTurns() async -> [RunningTurn] {
        await ioValue { [engine] () -> [RunningTurn] in
            engine.activeTurns().map(LiveEngine.runningTurn)
        }
    }

    func attachTurn(turnId: String) async throws -> LiveTurn {
        let handle = await ioValue { [engine] () -> TurnHandle? in
            engine.turnHandle(turnId: turnId)
        }
        guard let h = handle else {
            throw EngineError(message: "找不到：回合 \(turnId) 已经结束了", code: EngineErrorCode.notFound)
        }
        return await attach(handle: h, sessionId: h.sessionId())
    }

    /// 给一个已有的回合换上新的流：引擎先补发当前状态和挂起的提问 / 审批。
    /// 回合已经结束（attach 报 NotFound）时，流里只有一条 finished，结局从回合登记里取。
    private func attach(handle: TurnHandle, sessionId: String) async -> LiveTurn {
        let turnId = handle.turnId()
        let pipe = makePipe(sessionId: sessionId)
        do {
            try await io { [engine] () throws -> Void in
                try engine.attachObserver(turnId: turnId, observer: pipe.observer)
            }
            register(pipe, turnId: turnId)
        } catch {
            // 结束事件可能还在路上，最多等 2 秒
            let end = await tracker.waitOutcome(of: turnId, seconds: 2) ?? .failed("回合已经结束，结果看对话记录")
            pipe.finishNow(end)
        }
        return LiveTurn(control: LiveTurnControl(handle: handle), updates: pipe.updates)
    }

    func cancelTurn(turnId: String) async throws {
        try await io { [engine] () throws -> Void in try engine.cancelTurn(turnId: turnId) }
    }

    func noteUserActivity(sessionId: String) async {
        await ioValue { [engine] () -> Void in engine.noteUserActivity(sessionId: sessionId) }
    }

    private func makePipe(sessionId: String) -> TurnPipe {
        let pipe = TurnPipe(sessionId: sessionId, tracker: tracker, signals: signals)
        pipe.start()
        return pipe
    }

    /// 登记这个回合当前的流；之前接着的那条直接结束。顺手清掉已经结束的。
    private func register(_ pipe: TurnPipe, turnId: String) {
        pipesLock.lock()
        let old = pipes[turnId]
        pipes = pipes.filter { !$0.value.isClosed }
        pipes[turnId] = pipe
        pipesLock.unlock()
        if let o = old, o !== pipe { o.detach() }
    }

    // —— 换气 ——

    func contextVitals(sessionId: String) async throws -> ContextUsage {
        try await io { [engine] () throws -> ContextUsage in
            let v = try engine.contextVitals(sessionId: sessionId)
            return LiveEngine.contextUsage(v)
        }
    }

    func contextStats(sessionId: String) async -> ContextSlots? {
        // 绑定里 contextStats 同步、不抛；io 只在引擎已关闭（重启中）时抛，那就当没有
        try? await io { [engine] () throws -> ContextSlots in
            let s = engine.contextStats(sessionId: sessionId)
            return ContextSlots(
                persona: s.personaTokens, manual: s.manualTokens, index: s.indexTokens, tools: s.toolsTokens,
                body: s.bodyTokens, tail: s.tailTokens,
                cacheHitRatio: s.cacheHitRatio,
                cacheReadTokens: s.cacheReadTokens, cacheWriteTokens: s.cacheWriteTokens,
                breakReason: s.breakReason,
                prefixCacheBoundary: s.prefixCacheBoundary,
                stepMaskedResults: s.stepMaskedResults,
                stepMaskSavedTokens: s.stepMaskSavedTokens,
                watchdog: s.watchdog.map {
                    WatchdogInfo(enabled: $0.enabled, nudgeCount: $0.nudgeCount, maxNudges: $0.maxNudges, noProgressSteps: $0.noProgressSteps, lastSignal: $0.lastSignal, lastSummary: $0.lastSummary)
                }
            )
        }
    }
    func compactSession(sessionId: String, useModel: Bool) async throws -> CompactResult {
        let r = try await call { try await engine.compactSession(sessionId: sessionId, useModel: useModel) }
        return LiveEngine.compactResult(r)
    }

    func huanqiSettings() async -> HuanqiPrefs {
        await ioValue { [engine] () -> HuanqiPrefs in LiveEngine.huanqiPrefs(engine.huanqiSettings()) }
    }

    func setHuanqiSettings(_ prefs: HuanqiPrefs) async throws -> HuanqiPrefs {
        let s = LiveEngine.huanqiInput(prefs)
        return try await io { [engine] () throws -> HuanqiPrefs in
            let v = try engine.setHuanqiSettings(settings: s)
            return LiveEngine.huanqiPrefs(v)
        }
    }

    // —— FFI 21（§1.21）——

    static func tally(_ c: HygieneCounts) -> HygieneTally {
        HygieneTally(injection: c.injection, secondhandTranscript: c.secondhandTranscript, duplicateLedger: c.duplicateLedger, manual: c.manual)
    }

    func hygieneScan(limit: UInt32) async -> HygieneScanInfo? {
        guard let s = try? await call({ try await engine.hygieneScan(limit: limit, cursor: nil) }) else { return nil }
        return HygieneScanInfo(
            scannedUnits: s.scannedUnits, findings: LiveEngine.tally(s.findings), quarantined: LiveEngine.tally(s.quarantined),
            samples: s.samples.map { HygieneSampleItem(pointer: $0.pointer, kind: $0.kind, reason: $0.reason, preview: $0.preview) },
            nextCursor: s.nextCursor
        )
    }

    func hygienePurify(limit: UInt32) async throws -> UInt32 {
        try await call { try await engine.hygienePurify(dryRun: false, limit: limit) }.added
    }

    func hygieneQuarantined(limit: UInt32) async -> [HygieneEntryItem] {
        await ioValue { [engine] () -> [HygieneEntryItem] in
            engine.hygieneQuarantined(limit: limit).map {
                HygieneEntryItem(pointer: $0.pointer, kind: $0.kind, reason: $0.reason, quarantinedAt: $0.quarantinedAt)
            }
        }
    }

    func hygieneQuarantine(pointers: [String]) async throws -> UInt32 {
        try await io { [engine] () throws -> UInt32 in try engine.hygieneQuarantine(pointers: pointers, reason: nil).added }
    }

    func hygieneRestore(pointers: [String], all: Bool) async throws -> UInt32 {
        try await io { [engine] () throws -> UInt32 in try engine.hygieneRestore(pointers: pointers, all: all).restored }
    }

    func emotionState() async -> EmotionInfo? {
        try? await io { [engine] () throws -> EmotionInfo in
            let s = engine.emotionState()
            return EmotionInfo(valence: s.valence, arousal: s.arousal, intensity: s.intensity, dominant: s.dominant, dominantLabel: s.dominantLabel, preset: s.preset)
        }
    }

    func emotionPresets() async -> [EmotionPresetItem] {
        await ioValue { [engine] () -> [EmotionPresetItem] in
            engine.emotionPresets().map { EmotionPresetItem(code: $0.code, label: $0.label, description: $0.description, current: $0.current) }
        }
    }

    func setEmotionPreset(_ code: String) async throws {
        try await io { [engine] () throws -> Void in try engine.setEmotionPreset(code: code) }
    }

    // —— FFI 20（§1.20）——

    static func focusInfo(_ s: FocusStateView) -> FocusInfo {
        FocusInfo(
            goal: s.goal.map { FocusGoalItem(pinId: $0.pinId, text: $0.text, source: $0.source, pinned: $0.pinned) },
            constraints: s.constraints.map { FocusConstraintItem(pinId: $0.pinId, text: $0.text, source: $0.source, reference: $0.reference, pinned: $0.pinned) },
            activeFiles: s.activeFiles.map { FocusFileItem(pinId: $0.pinId, path: $0.path, op: $0.op, pinned: $0.pinned, touchedAt: $0.touchedAt) },
            currentStep: s.currentStep.map { FocusStepItem(title: $0.title, status: $0.status, completed: $0.completed, total: $0.total) },
            notes: s.notes.map { FocusNoteItem(pinId: $0.pinId, text: $0.text) },
            updatedAt: s.updatedAt, renderTokens: s.renderTokens, truncated: s.truncated
        )
    }

    static func focusKind(_ k: FocusPinWhat) -> FocusPinKind {
        switch k {
        case .goal: return .goal
        case .constraint: return .constraint
        case .file: return .file
        case .note: return .note
        }
    }

    static func blindspotItem(_ b: BlindspotView) -> BlindspotItem {
        BlindspotItem(
            topic: b.topic, status: b.status, abstainCount: b.abstainCount, lastReason: b.lastReason,
            firstSeenAt: b.firstSeenAt, lastAbstainAt: b.lastAbstainAt, resolvedAt: b.resolvedAt, resolvedByPtr: b.resolvedByPtr,
            samples: b.samples
        )
    }

    static func compileStep(_ m: CompileManifestView) -> CompileStep {
        CompileStep(
            manifestId: m.manifestId, step: m.step, anchorSeq: m.anchorSeq, at: m.at, model: m.model,
            staticCore: m.staticCore, focusState: m.focusState, compiledMemory: m.compiledMemory, hotDialog: m.hotDialog,
            currentInput: m.currentInput, total: m.total, budget: m.budget,
            prefixStable: m.prefixStable, prefixMatchRatio: m.prefixMatchRatio, breakReason: m.breakReason,
            cacheReadTokens: m.cacheReadTokens, cacheWriteTokens: m.cacheWriteTokens,
            trimmedRounds: m.trimmedRounds, trimmedMaterials: m.trimmedMaterials,
            stepMaskedResults: m.stepMaskedResults, stepMaskSavedTokens: m.stepMaskSavedTokens
        )
    }

    func focusState(sessionId: String) async throws -> FocusInfo {
        try await io { [engine] () throws -> FocusInfo in try LiveEngine.focusInfo(engine.focusState(sessionId: sessionId)) }
    }

    func focusPin(sessionId: String, _ request: FocusPinRequest) async throws -> FocusInfo {
        let input = FocusPinInput(kind: LiveEngine.focusKind(request.kind), id: request.id, text: request.text, path: request.path)
        return try await io { [engine] () throws -> FocusInfo in try LiveEngine.focusInfo(engine.focusPin(sessionId: sessionId, input: input)) }
    }

    func focusUnpin(sessionId: String, pinId: String) async throws -> FocusInfo {
        try await io { [engine] () throws -> FocusInfo in try LiveEngine.focusInfo(engine.focusUnpin(sessionId: sessionId, pinId: pinId)) }
    }

    func blindspots(limit: UInt32) async -> BlindspotSummary? {
        try? await io { [engine] () throws -> BlindspotSummary in
            let o = engine.blindspots(limit: limit)
            return BlindspotSummary(openCount: o.openCount, resolvedCount: o.resolvedCount, totalCount: o.totalCount, items: o.items.map(LiveEngine.blindspotItem))
        }
    }

    func resolveBlindspot(topic: String, sourcePtr: String?) async throws -> BlindspotItem? {
        try await io { [engine] () throws -> BlindspotItem? in
            try engine.resolveBlindspot(topic: topic, sourcePtr: sourcePtr).map(LiveEngine.blindspotItem)
        }
    }

    func compileManifests(sessionId: String, limit: UInt32) async throws -> [CompileStep] {
        try await io { [engine] () throws -> [CompileStep] in
            try engine.compileManifests(sessionId: sessionId, limit: limit).map(LiveEngine.compileStep)
        }
    }

    func remoteSyncInterval() async -> UInt32 {
        await ioValue { [engine] () -> UInt32 in engine.remoteSyncInterval() }
    }

    func setRemoteSyncInterval(_ secs: UInt32) async throws {
        try await io { [engine] () throws -> Void in try engine.setRemoteSyncInterval(secs: secs) }
    }

    // —— 检查点时间旅行（FFI 19，§1.19 A）：绑定里都是同步、会抛 ——

    func checkpoints(sessionId: String) async throws -> [CheckpointEntry] {
        try await io { [engine] () throws -> [CheckpointEntry] in
            try engine.checkpoints(sessionId: sessionId).map(LiveEngine.checkpointEntry)
        }
    }

    func createCheckpoint(sessionId: String, label: String?) async throws -> CheckpointEntry {
        try await io { [engine] () throws -> CheckpointEntry in
            try LiveEngine.checkpointEntry(engine.createCheckpoint(sessionId: sessionId, label: label))
        }
    }

    func checkpointDiff(sessionId: String, fromId: String, toId: String) async throws -> CheckpointCompare {
        try await io { [engine] () throws -> CheckpointCompare in
            try LiveEngine.checkpointCompare(engine.checkpointDiff(sessionId: sessionId, fromId: fromId, toId: toId))
        }
    }

    func rewindPreview(sessionId: String, checkpointId: String) async throws -> RewindTicket {
        try await io { [engine] () throws -> RewindTicket in
            let p = try engine.rewindPreview(sessionId: sessionId, checkpointId: checkpointId)
            return RewindTicket(
                checkpointId: p.checkpointId, targetSeq: p.targetSeq, hiddenFrames: p.hiddenFrames, hiddenTokens: p.hiddenTokens,
                confirmToken: p.confirmToken, expiresInSec: p.expiresInSec
            )
        }
    }

    func rewindToCheckpoint(sessionId: String, checkpointId: String, confirmToken: String) async throws -> RewindOutcome {
        try await io { [engine] () throws -> RewindOutcome in
            let r = try engine.rewindToCheckpoint(sessionId: sessionId, checkpointId: checkpointId, confirmToken: confirmToken)
            return RewindOutcome(safetyCheckpointId: r.safetyCheckpointId, activeFrameCount: r.activeFrameCount)
        }
    }

    // —— 账本 ——

    func ledgerPage(afterRow: UInt64, limit: UInt32, entryType: String?, keyword: String?) async throws -> LedgerBatch {
        let query = LedgerQuery(afterRow: afterRow, limit: limit, entryType: entryType, keyword: keyword)
        return try await io { [engine] () throws -> LedgerBatch in
            let p = try engine.ledgerPage(query: query)
            return LedgerBatch(rows: p.entries.map(LiveEngine.ledgerRow), total: p.total, name: engine.ledgerName(), hasMore: p.hasMore)
        }
    }

    func ledgerStats() async -> LedgerSummary {
        await ioValue { [engine] () -> LedgerSummary in LiveEngine.ledgerSummary(engine.ledgerStats()) }
    }

    func ledgerAppend(_ note: LedgerNote) async throws -> LedgerRow {
        let draft = LedgerDraft(
            entryType: note.entryType,
            text: note.text,
            ledgerRef: note.ledgerRef,
            feel: note.feel,
            actorUuid: note.actor,
            audience: note.audience,
            scene: note.scene
        )
        return try await io { [engine] () throws -> LedgerRow in
            let e = try engine.ledgerAppend(draft: draft)
            return LiveEngine.ledgerRow(e)
        }
    }

    // —— 收件箱 ——

    func inbox(includeDone: Bool) async -> [InboxEntry] {
        await ioValue { [engine] () -> [InboxEntry] in
            engine.inbox(filter: InboxFilter(includeDone: includeDone)).map(LiveEngine.inboxEntry)
        }
    }

    func inboxAck(id: String) async throws {
        try await io { [engine] () throws -> Void in try engine.inboxAck(itemId: id) }
    }

    func inboxReply(id: String?, text: String) async throws {
        try await io { [engine] () throws -> Void in try engine.inboxReply(itemId: id, text: text) }
    }

    // —— 检索与门牌（FFI 17）——

    func echoSearch(_ request: EchoSearchRequest) async throws -> EchoSearchResult {
        let q = LiveEngine.echoQuery(request)
        let r = try await call { try await engine.echoSearch(query: q) }
        return LiveEngine.echoResult(r)
    }

    func searchSessions(query: String, limit: UInt32) async throws -> EchoSearchResult {
        let r = try await call { try await engine.searchSessions(query: query, limit: limit) }
        return LiveEngine.echoResult(r)
    }

    func echoOpen(pointer: String, context: UInt32) async throws -> EchoPassage {
        try await io { [engine] () throws -> EchoPassage in
            let o = try engine.echoOpen(pointer: pointer, context: context)
            return LiveEngine.passage(o)
        }
    }

    // —— 用量与价格（FFI 17）——

    func usageOverview(_ range: UsageWindow) async throws -> UsageReport {
        let r = UsageRange(since: range.since, until: range.until, groupBy: LiveEngine.grouping(range.groupBy))
        let o = try await call { try await engine.usageOverview(range: r) }
        return LiveEngine.usageReport(o)
    }

    func requestEvents(_ filter: RequestFilter) async throws -> [RequestLog] {
        let q = RequestQuery(limit: filter.limit, sessionId: filter.sessionId, failedOnly: filter.failedOnly, before: filter.before)
        let list = try await call { try await engine.requestEvents(query: q) }
        return list.map(LiveEngine.requestLog)
    }

    func pricing() async -> [PriceEntry] {
        await ioValue { [engine] () -> [PriceEntry] in engine.pricing().map(LiveEngine.priceEntry) }
    }

    func setPricing(_ prices: [PriceEntry]) async throws {
        let list = prices.map(LiveEngine.modelPrice)
        try await io { [engine] () throws -> Void in try engine.setPricing(prices: list) }
    }

    func spendSummary() async -> SpendReport {
        let s = await engine.spendSummary()
        return LiveEngine.spendReport(s)
    }

    // —— 导出与还原 ——

    func exportBundle(label: String?) async throws -> ExportResult {
        let r = try await call { try await engine.exportBundle(label: label) }
        return LiveEngine.exportResult(r)
    }

    func arkImportDirectory() -> URL {
        cacheDir.appendingPathComponent("ark-import", isDirectory: true)
    }

    func arkVerify(path: String) async throws -> ArkCheck {
        let r = try await call { try await engine.arkVerify(path: path) }
        return LiveEngine.arkCheck(r)
    }

    func arkRestore(path: String, dryRun: Bool) async throws -> ArkRestoreResult {
        let r = try await call { try await engine.arkRestore(path: path, dryRun: dryRun) }
        return LiveEngine.arkRestoreResult(r)
    }

    /// 关掉引擎再用原来的配置、加密器和事件中心打开（同 SoulCore 的 SoulHost.restart）。
    /// - shutdown 在跑的回合一律取消，回合流照常收到 finished(cancelled)；返回前放掉单写锁，所以紧接着能在同一个数据根上 open；
    /// - 事件中心沿用：引擎事件的订阅（startPump）和 EngineBus 都不用重接；
    /// - open 失败时旧引擎已经关了（调用报 ENGINE_CLOSED），可以再调一次：shutdown 是幂等的。
    /// 都在后台队列上做，最多阻塞 3 秒再加打开引擎的时间。
    func restartEngine() async throws -> String? {
        try beginRestart()
        defer { endRestart() }
        let old = engine
        let config = self.config
        let cipher = self.cipher
        let hub = self.hub
        let fresh = try await io { () throws -> (SoulEngine, String?) in
            _ = old.shutdown(timeoutMs: 3000)
            let e = try SoulEngine.open(config: config, cipher: cipher, events: hub)
            return (e, e.bootstrapReport().restoreNote)
        }
        swapEngine(fresh.0)
        restoreNote.set(fresh.1)
        lastDoctor.set(nil)
        return fresh.1
    }

    func lastRestoreNote() async -> String? {
        restoreNote.get()
    }

    /// 同步加锁（不在 async 函数里直接碰锁）。
    private func beginRestart() throws {
        engineLock.lock()
        defer { engineLock.unlock() }
        if restarting {
            throw EngineError(message: "引擎正在重启，稍等一下", code: EngineErrorCode.restarting)
        }
        restarting = true
    }

    private func endRestart() {
        engineLock.lock()
        restarting = false
        engineLock.unlock()
    }

    private func swapEngine(_ fresh: SoulEngine) {
        engineLock.lock()
        current = fresh
        engineLock.unlock()
    }

    // —— 体检、诊断、六层（G09）——

    func runDoctor(_ mode: DoctorDepth) async -> DoctorSheet {
        let r = await engine.runDoctor(mode: LiveEngine.doctorMode(mode))
        lastDoctor.set(r)
        return LiveEngine.doctorSheet(r)
    }

    func lastDoctorReport() async -> DoctorSheet? {
        lastDoctor.get().map(LiveEngine.doctorSheet)
    }

    func diagnose(checkIds: [String]) async -> [CheckDiagnosis] {
        await ioValue { [engine] () -> [CheckDiagnosis] in
            engine.diagnose(checkIds: checkIds).map(LiveEngine.checkDiagnosis)
        }
    }

    func sessionDiagnose(sessionId: String?, kind: DiagnoseKind?, limit: UInt32) async throws -> [SessionFinding] {
        let k = kind.map(LiveEngine.diagKind)
        let list = try await call { try await engine.sessionDiagnose(sessionId: sessionId, kind: k, limit: limit) }
        return list.map(LiveEngine.sessionFinding)
    }

    func layersStatus() async -> [LayerHealth] {
        await ioValue { [engine] () -> [LayerHealth] in engine.layersStatus().map(LiveEngine.layerHealth) }
    }

    // —— 自主（G11）——

    func autonomySettings() async -> AutonomyPrefs {
        await ioValue { [engine] () -> AutonomyPrefs in LiveEngine.autonomyPrefs(engine.autonomySettings()) }
    }

    func setAutonomy(_ prefs: AutonomyPrefs) async throws {
        let s = LiveEngine.autonomyInput(prefs)
        try await io { [engine] () throws -> Void in try engine.setAutonomy(settings: s) }
    }

    func autonomyStatus() async -> AutonomyState {
        await ioValue { [engine] () -> AutonomyState in LiveEngine.autonomyState(engine.autonomyStatus()) }
    }

    // —— 心跳与平台 ——

    func heartbeat(_ reason: HeartbeatReason, deadlineMs: UInt64?) async -> HeartbeatResult {
        let t = LiveEngine.trigger(reason)
        // 绑定里 heartbeat 是 async、不抛（已按 FFI 17 生成物核对），不写 try
        let o = await engine.heartbeat(trigger: t, deadlineMs: deadlineMs)
        return LiveEngine.heartbeatResult(o)
    }

    func heartbeatPolicy() async -> HeartbeatPlan {
        await ioValue { [engine] () -> HeartbeatPlan in
            let p = engine.heartbeatPolicy()
            return HeartbeatPlan(
                periodicMinutes: p.periodicMinutes,
                flexMinutes: p.flexMinutes,
                autonomyEnabled: p.autonomyEnabled,
                autonomyPeriodicMinutes: p.autonomyPeriodicMinutes
            )
        }
    }

    func setAppVisible(_ visible: Bool) async {
        await ioValue { [engine] () -> Void in engine.setAppVisible(visible: visible) }
    }

    func reportPlatform(_ facts: PlatformFacts) async {
        let s = PlatformStatus(
            notificationsGranted: facts.notificationsGranted,
            foregroundServiceOk: facts.foregroundServiceOk,
            periodicScheduled: facts.periodicScheduled
        )
        await ioValue { [engine] () -> Void in engine.reportPlatform(status: s) }
    }

    // —— 提示音与语音播报 ——

    func notifySettings() async -> NotifyPrefs {
        await ioValue { [engine] () -> NotifyPrefs in LiveEngine.prefs(engine.notifySettings()) }
    }

    func setNotifySettings(_ prefs: NotifyPrefs) async throws -> NotifyPrefs {
        let s = LiveEngine.settings(prefs)
        return try await io { [engine] () throws -> NotifyPrefs in
            let v = try engine.setNotifySettings(settings: s)
            return LiveEngine.prefs(v)
        }
    }

    func notifyStatus() async -> NotifyKeys {
        await ioValue { [engine] () -> NotifyKeys in LiveEngine.keys(engine.notifyStatus()) }
    }

    func setTtsKey(_ voice: VoiceEngine, key: String) async throws {
        let e = LiveEngine.ttsEngine(voice)
        try await io { [engine] () throws -> Void in try engine.setTtsKey(engine: e, key: key) }
    }

    func clearTtsKey(_ voice: VoiceEngine) async throws {
        let e = LiveEngine.ttsEngine(voice)
        try await io { [engine] () throws -> Void in try engine.clearTtsKey(engine: e) }
    }

    func notifyTest(_ kind: CueKind) async -> SoundCue {
        let k = LiveEngine.notifyKind(kind)
        return await ioValue { [engine] () -> SoundCue in LiveEngine.cue(engine.notifyTest(kind: k)) }
    }

    func notifyChimeWav(_ kind: CueKind) async -> Data {
        let k = LiveEngine.notifyKind(kind)
        return await ioValue { [engine] () -> Data in engine.notifyChimeWav(kind: k) }
    }

    func notifySynthesize(text: String) async throws -> Data {
        try await call { try await engine.notifySynthesize(text: text) }
    }

    func notifyTurnEnded(_ event: TurnEndedEvent) async -> SoundCue? {
        let outcome = LiveEngine.outcome(event.outcome)
        let origin = LiveEngine.origin(event.origin)
        let sessionId = event.sessionId
        let ms = UInt64((max(0, event.durationSec) * 1000).rounded())
        let steps = event.steps
        return await ioValue { [engine] () -> SoundCue? in
            engine.notifyTurnEnded(outcome: outcome, origin: origin, sessionId: sessionId, durationMs: ms, steps: steps).map(LiveEngine.cue)
        }
    }

    func notifyAttention(_ event: AttentionEvent) async -> SoundCue? {
        let item = AttentionItem(
            kind: LiveEngine.attentionKind(event.type),
            turnId: event.turnId,
            sessionId: event.sessionId,
            title: event.title,
            body: event.preview
        )
        return await ioValue { [engine] () -> SoundCue? in
            engine.notifyAttention(item: item).map(LiveEngine.cue)
        }
    }

    // —— 引擎事件 ——

    func readOnlyState() async -> ReadOnlyInfo? {
        await ioValue { [engine] () -> ReadOnlyInfo? in engine.readOnlyState().map(LiveEngine.readOnlyInfo) }
    }

    func events() -> AsyncStream<EngineSignal> {
        signals.stream()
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

/// 一个回合在 App 这边的一条流。
/// - 回调由 SoulCore 的 TurnStream 收（它实现 TurnObserver，任务2 维护）。
/// - 这里把 TurnEvent 转成 TurnUpdate；回合结束时在派发线程上同步登记 turnEnded（带步数），比引擎事件 onTurnFinished 先到。
/// - FFI 17 的主动想起（.memoryRecall，onFinished 之前至多一次）不进 TurnUpdate，转成 EngineSignal.memoryRecall 交给 EngineBus。
private final class TurnPipe: @unchecked Sendable {
    /// 交给 startTurn / attachObserver 的观察者。
    let observer: TurnStream
    let updates: AsyncStream<TurnUpdate>
    /// 回合所在的会话（主动想起的线索挂在它下面）。
    private let sessionId: String
    private let signals: SignalHub
    private let lock = NSLock()
    private var continuation: AsyncStream<TurnUpdate>.Continuation? = nil
    private var task: Task<Void, Never>? = nil

    init(sessionId: String, tracker: TurnTracker, signals: SignalHub) {
        self.sessionId = sessionId
        self.signals = signals
        var captured: AsyncStream<TurnUpdate>.Continuation?
        updates = AsyncStream<TurnUpdate>(bufferingPolicy: .unbounded) { captured = $0 }
        continuation = captured
        observer = TurnStream(onUpdate: { snapshot in
            // 每次归约后在派发线程上调；收到 finished 的那一次登记回合结束
            guard let summary = snapshot.finished else { return }
            if let ev = tracker.finished(turnId: summary.turnId, outcome: LiveEngine.end(summary), steps: summary.steps, sessionIdHint: sessionId) {
                signals.send(.turnEnded(ev))
            }
        })
    }

    /// 流已经结束（回合结束、被别处接走、开回合失败）。
    var isClosed: Bool {
        lock.lock()
        defer { lock.unlock() }
        return continuation == nil
    }

    /// 开始把 TurnStream 的事件转过来。
    func start() {
        let events = observer.events
        let t = Task.detached { [self] in
            for await event in events {
                self.forward(event)
            }
        }
        lock.lock()
        task = t
        lock.unlock()
    }

    /// 被别处接走（或开回合失败）：结束这条流，不带 finished。
    func detach() {
        lock.lock()
        let c = continuation
        continuation = nil
        let t = task
        lock.unlock()
        t?.cancel()
        c?.finish()
    }

    /// 回合已经结束、接不上了：补一条 finished 再结束。
    func finishNow(_ end: TurnEnd) {
        lock.lock()
        let c = continuation
        continuation = nil
        let t = task
        lock.unlock()
        t?.cancel()
        c?.yield(.finished(end))
        c?.finish()
    }

    private func yield(_ u: TurnUpdate) {
        lock.lock()
        let c = continuation
        lock.unlock()
        c?.yield(u)
    }

    private func finish(_ end: TurnEnd) {
        lock.lock()
        let c = continuation
        continuation = nil
        lock.unlock()
        c?.yield(.finished(end))
        c?.finish()
    }

    private func forward(_ event: TurnEvent) {
        switch event {
        case let .state(_, state):
            yield(.phase(LiveEngine.phase(state)))
        case let .text(_, chunk):
            yield(.text(chunk.text))
        case let .reasoning(_, chunk):
            yield(.reasoning(chunk.text))
        case let .tool(_, toolEvent):
            yield(.tool(LiveEngine.tool(toolEvent)))
        case let .askUser(_, request):
            yield(.ask(AskPrompt(id: request.askId, question: request.question, options: request.options, allowFreeText: request.allowFreeText)))
        case let .approval(_, request):
            yield(.approval(ApprovalPrompt(
                id: request.requestId,
                tool: request.tool,
                level: LiveEngine.level(request.level),
                reason: request.reason,
                argsPreview: request.argsPreview,
                expiresInSec: request.expiresInSec
            )))
        case let .usage(_, usage):
            yield(.usage(LiveEngine.usage(usage)))
        case let .memoryRecall(turnId, recall):
            // 主动想起：交给总线按会话留着（见 TurnUpdate 的说明），不进回合更新
            signals.send(.memoryRecall(LiveEngine.recallHint(recall, turnId: turnId, turnSessionId: sessionId)))
        case let .finished(_, summary):
            finish(LiveEngine.end(summary))
        }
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

// —— 远程灵魂（FFI 18，§1.18）——
// 绑定名已按 swift-names-ffi18/soul_ffi.swift 核对：同步的 remoteStatus / remoteConfig / remoteDisconnect / remoteForget /
// remoteAnswerPermission（不抛）、remoteSetToken / remoteAnswerElicitation（throws），其余 async throws。
// 同步的放到后台队列上调（io / ioValue），async 的经 call 调；错误统一走 LiveEngine.map（EngineError.remote 带原样分类）。

extension LiveEngine {
    func remoteConnect(url: String, pin: String?, auth: RemoteAuthSpec?, onSignal: @escaping RemoteSignalHandler) async throws -> RemoteAgentInfo {
        let target = LinkTarget(kind: .remote, address: "", url: url, pin: pin)
        let a: RemoteAuth? = auth.map { RemoteAuth(header: $0.header, prefix: $0.prefix, source: $0.source) }
        let observer = RemoteObserverBridge(emit: onSignal)
        let info = try await call { try await engine.remoteConnect(target: target, observer: observer, auth: a) }
        return LiveEngine.agentInfoOf(info)
    }

    func remoteDisconnect() async {
        await ioValue { [engine] () -> Void in engine.remoteDisconnect() }
    }

    func remoteStatus() async -> RemoteLinkStatus {
        await ioValue { [engine] () -> RemoteLinkStatus in LiveEngine.linkStatusOf(engine.remoteStatus()) }
    }

    func remoteForget() async {
        await ioValue { [engine] () -> Void in engine.remoteForget() }
    }

    func remoteSetToken(_ token: String?) async throws {
        try await io { [engine] () throws -> Void in try engine.remoteSetToken(token: token) }
    }

    func remoteSessions(cursor: String?) async throws -> RemoteSessionList {
        let page = try await call { try await engine.remoteSessions(cursor: cursor) }
        return RemoteSessionList(items: page.items.map(LiveEngine.sessionEntryOf), nextCursor: page.nextCursor)
    }

    func remoteNewSession(cwd: String?) async throws -> RemoteSessionEntry {
        let s = try await call { try await engine.remoteNewSession(cwd: cwd) }
        return LiveEngine.sessionEntryOf(s)
    }

    func remoteLoad(sessionId: String, afterSeq: UInt64?) async throws -> RemoteLoadOutcome {
        let r = try await call { try await engine.remoteLoad(sessionId: sessionId, afterSeq: afterSeq) }
        return RemoteLoadOutcome(reset: r.reset, items: r.items)
    }

    func remotePrompt(sessionId: String, text: String, requestId: String) async throws {
        // 这一期只发文字；步数由电脑端定，maxSteps 不用
        let input = UserInput(text: text, images: [], maxSteps: nil)
        try await call { try await engine.remotePrompt(sessionId: sessionId, input: input, requestId: requestId) }
    }

    func remoteCancel(sessionId: String) async throws {
        try await call { try await engine.remoteCancel(sessionId: sessionId) }
    }

    func remoteAnswerPermission(requestKey: String, allow: Bool) async -> Bool {
        await ioValue { [engine] () -> Bool in engine.remoteAnswerPermission(requestKey: requestKey, allow: allow) }
    }

    func remoteAnswerElicitation(requestKey: String, action: RemoteElicitReply, contentJson: String?) async throws -> Bool {
        let a = LiveEngine.elicitationActionOf(action)
        return try await io { [engine] () throws -> Bool in
            try engine.remoteAnswerElicitation(requestKey: requestKey, action: a, contentJson: contentJson)
        }
    }

    func remoteConfig(sessionId: String) async -> RemoteSessionConfig? {
        await ioValue { [engine] () -> RemoteSessionConfig? in engine.remoteConfig(sessionId: sessionId).map(LiveEngine.sessionConfigOf) }
    }

    func remoteSetConfig(sessionId: String, configId: String, value: String) async throws -> RemoteSessionConfig {
        let c = try await call { try await engine.remoteSetConfig(sessionId: sessionId, configId: configId, value: value) }
        return LiveEngine.sessionConfigOf(c)
    }

    // —— 远程的转换（绑定 → App 类型）——

    /// SoulError → 远程错误的原样分类（13 种照绑定逐个写，不带 default）。
    fileprivate static func remoteFailure(_ e: SoulError) -> RemoteFailure {
        switch e {
        case let .ReadOnly(code, detail): return .readOnly(code: code, detail: detail)
        case let .Busy(code, detail): return .busy(code: code, detail: detail)
        case let .Gate(code, detail): return .gate(code: code, detail: detail)
        case let .NotConfigured(code, detail): return .notConfigured(code: code, detail: detail)
        case let .Invalid(code, _, detail): return .invalid(code: code, detail: detail)
        case let .NotFound(what): return .notFound(what: what)
        case let .Io(detail): return .other(detail: detail)
        case let .Network(phase, detail): return .network(afterSend: phase == .afterSend, detail: detail)
        case let .Http(status, detail): return .http(status: status, detail: detail)
        case let .Tls(detail): return .tls(detail: detail)
        case let .Cipher(detail): return .other(detail: detail)
        case .Cancelled: return .cancelled
        case let .Internal(detail): return .other(detail: detail)
        }
    }

    fileprivate static func linkStateOf(_ s: RemoteState) -> RemoteLinkState {
        switch s {
        case .disconnected: return .disconnected
        case .connecting: return .connecting
        case .connected: return .connected
        case .reconnecting: return .reconnecting
        case .paused: return .paused
        }
    }

    fileprivate static func protectionOf(_ p: RemoteProtection) -> RemoteProtectionLevel {
        switch p {
        case .plaintext: return .plaintext
        case .publicCa: return .publicCa
        case .pinned: return .pinned
        }
    }

    fileprivate static func linkStatusOf(_ s: RemoteStatus) -> RemoteLinkStatus {
        RemoteLinkStatus(
            state: linkStateOf(s.state),
            url: s.url,
            plaintext: s.plaintext,
            protection: s.protection.map(LiveEngine.protectionOf),
            agentName: s.agentName,
            agentVersion: s.agentVersion,
            lastOkAt: s.lastOkAt,
            errorCode: s.errorCode,
            errorDetail: s.errorDetail,
            retryInMs: s.retryInMs,
            currentSessionId: s.currentSessionId
        )
    }

    fileprivate static func agentInfoOf(_ i: RemoteInfo) -> RemoteAgentInfo {
        RemoteAgentInfo(
            agentName: i.agentName,
            agentTitle: i.agentTitle,
            agentVersion: i.agentVersion,
            protocolVersion: i.protocolVersion,
            loadSession: i.loadSession,
            listSessions: i.listSessions,
            resume: i.resume,
            images: i.images,
            ext: i.ext.map { RemoteAgentExt(version: $0.version, methods: $0.methods, notifications: $0.notifications) }
        )
    }

    fileprivate static func sessionEntryOf(_ s: RemoteSessionInfo) -> RemoteSessionEntry {
        RemoteSessionEntry(sessionId: s.sessionId, cwd: s.cwd, title: s.title, updatedAt: s.updatedAt)
    }

    fileprivate static func entryKindOf(_ k: RemoteItemKind) -> RemoteEntryKind {
        switch k {
        case .user: return .user
        case .agent: return .agent
        case .thought: return .thought
        case .tool: return .tool
        }
    }

    fileprivate static func timelineEntryOf(_ i: RemoteItem) -> RemoteTimelineEntry {
        RemoteTimelineEntry(
            key: i.key,
            kind: entryKindOf(i.kind),
            text: i.text,
            seq: i.seq,
            attachments: i.attachments,
            pointers: i.pointers,
            toolTitle: i.toolTitle,
            toolKind: i.toolKind,
            toolStatus: i.toolStatus
        )
    }

    fileprivate static func sessionConfigOf(_ c: RemoteConfig) -> RemoteSessionConfig {
        RemoteSessionConfig(
            options: c.options.map { o in
                RemoteConfigItem(
                    id: o.id,
                    name: o.name,
                    description: o.description,
                    category: o.category,
                    kind: o.kind,
                    current: o.current,
                    choices: o.choices.map { RemoteConfigChoice(value: $0.value, name: $0.name, description: $0.description, group: $0.group) }
                )
            },
            modelOptionId: c.modelOptionId,
            thoughtLevelOptionId: c.thoughtLevelOptionId,
            mode: c.mode
        )
    }

    fileprivate static func approvalOf(_ p: RemotePermission) -> RemoteApproval {
        RemoteApproval(
            requestKey: p.requestKey,
            title: p.title,
            toolKind: p.toolKind,
            toolKey: p.toolKey,
            level: p.level,
            canAllow: p.canAllow,
            canReject: p.canReject
        )
    }

    fileprivate static func questionOf(_ e: RemoteElicitation) -> RemoteQuestion {
        RemoteQuestion(requestKey: e.requestKey, message: e.message, mode: e.mode, schemaJson: e.schemaJson, url: e.url, toolKey: e.toolKey)
    }

    fileprivate static func turnResultOf(_ t: RemoteTurnEnd) -> RemoteTurnResult {
        RemoteTurnResult(
            sessionId: t.sessionId,
            requestId: t.requestId,
            stopReason: t.stopReason,
            error: t.error.map { RemoteErrorInfo(code: $0.code, detail: $0.detail) },
            unconfirmed: t.unconfirmed
        )
    }

    fileprivate static func elicitationActionOf(_ a: RemoteElicitReply) -> ElicitationAction {
        switch a {
        case .accept: return .accept
        case .decline: return .decline
        case .cancel: return .cancel
        }
    }
}

/// 远程观察者（UniFFI 回调接口 RemoteObserver 的实现，§1.18 F）。
/// - 回调在引擎的 soul-ui-dispatch 线程上：这里只做类型转换，再交给 emit（RemoteSoulStore 把它塞进自己的 AsyncStream，
///   在主线程上按先后归约），不阻塞，也不回头调引擎（同 §1.9）；
/// - 每次 remoteConnect 新建一个；引擎换了观察者以后旧的不再被调。
private final class RemoteObserverBridge: RemoteObserver, @unchecked Sendable {
    private let emit: RemoteSignalHandler

    init(emit: @escaping RemoteSignalHandler) {
        self.emit = emit
    }

    func onConnection(status: RemoteStatus) {
        emit(.connection(LiveEngine.linkStatusOf(status)))
    }

    func onItem(sessionId: String, item: RemoteItem, inserted: Bool) {
        emit(.item(sessionId: sessionId, item: LiveEngine.timelineEntryOf(item), inserted: inserted))
    }

    func onReset(sessionId: String) {
        emit(.reset(sessionId: sessionId))
    }

    func onPlan(sessionId: String, entries: [RemotePlanEntry]) {
        emit(.plan(sessionId: sessionId, entries: entries.map { RemotePlanStep(content: $0.content, priority: $0.priority, status: $0.status) }))
    }

    func onUsage(sessionId: String, usage: RemoteUsage) {
        emit(.usage(sessionId: sessionId, usage: RemoteContextUsage(used: usage.used, size: usage.size, costAmount: usage.costAmount, costCurrency: usage.costCurrency)))
    }

    func onConfig(sessionId: String, config: RemoteConfig) {
        emit(.config(sessionId: sessionId, config: LiveEngine.sessionConfigOf(config)))
    }

    func onPermission(sessionId: String, request: RemotePermission) {
        emit(.permission(sessionId: sessionId, request: LiveEngine.approvalOf(request)))
    }

    func onElicitation(sessionId: String?, request: RemoteElicitation) {
        emit(.elicitation(sessionId: sessionId, request: LiveEngine.questionOf(request)))
    }

    func onRequestWithdrawn(sessionId: String?, requestKey: String) {
        emit(.withdrawn(sessionId: sessionId, requestKey: requestKey))
    }

    func onTurnEnded(end: RemoteTurnEnd) {
        emit(.turnEnded(LiveEngine.turnResultOf(end)))
    }

    func onExt(method: String, paramsJson: String) {
        emit(.ext(method: method, paramsJson: paramsJson))
    }
}

/// 加锁的一格：后台队列、派发线程、事件泵都会读写。
private final class LockedValue<Value>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: Value

    init(_ value: Value) {
        self.value = value
    }

    func get() -> Value {
        lock.lock()
        defer { lock.unlock() }
        return value
    }

    func set(_ v: Value) {
        lock.lock()
        value = v
        lock.unlock()
    }
}
#endif
