#if canImport(SoulCore)
import Foundation
import SoulCore

/// 真引擎：把 SoulCore（UniFFI 生成的 Swift 绑定）转成界面用的 EngineApi。
/// - 同步的引擎方法放到后台队列上调，界面不卡；
/// - 回合的回调经 SoulCore 的 TurnStream 转成 AsyncStream<TurnUpdate>（见文件末尾的 TurnPipe）；
/// - 引擎事件经 SoulCore 的 EngineEventsHub 转成 EngineSignal，由 EngineBus 订阅；
/// - 错误翻成一句人话（同安卓 EngineVm.describe）。
/// 数据目录：Application Support/AgentSoul 和 Caches/AgentSoul（大小写和 SoulCore 的 SoulPaths 一致）。
final class LiveEngine: EngineApi, @unchecked Sendable {
    let kind = "live"

    private let engine: SoulEngine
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

    private init(engine: SoulEngine, hub: EngineEventsHub, signals: SignalHub, tracker: TurnTracker) {
        self.engine = engine
        self.hub = hub
        self.signals = signals
        self.tracker = tracker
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
            let e = try SoulEngine.open(config: config, cipher: KeychainCipher(), events: hub)
            let live = LiveEngine(engine: e, hub: hub, signals: signals, tracker: tracker)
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
        pump = Task.detached {
            for await event in stream {
                switch event {
                case let .inboxChanged(unread):
                    signals.send(.inboxChanged(unread: unread))
                case let .readOnly(state):
                    signals.send(.readOnly(state.map(LiveEngine.readOnlyInfo)))
                case let .doctor(report):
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
        if let e = error as? SoulError { return EngineError(message: describe(e), code: code(e), field: field(e)) }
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
        SessionItem(id: s.sessionId, title: s.title, updatedAt: s.updatedAt, frames: s.frames, archived: s.archived, activeTurn: s.activeTurn)
    }

    private static func frame(_ f: FrameView) -> FrameItem {
        FrameItem(seq: f.seq, kind: f.kind, subKind: f.subKind, t: f.t, text: f.text, toolName: f.toolName, steer: f.steer, images: f.images)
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
            blocked: r.blocked.map { SecretHit(location: $0.location, kind: $0.kind) }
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

    func startTurn(sessionId: String, text: String, images: [ImageAttachment]) async throws -> LiveTurn {
        try ImageLimits.check(images)
        let input = UserInput(
            text: text,
            images: images.map { ImageInput(mediaType: ImageLimits.normalizedMime($0.mime), bytes: $0.data) }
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

    func compactSession(sessionId: String, useModel: Bool) async throws -> CompactResult {
        let r = try await call { try await engine.compactSession(sessionId: sessionId, useModel: useModel) }
        return LiveEngine.compactResult(r)
    }

    // —— 账本 ——

    func ledgerPage(afterRow: UInt64, limit: UInt32) async throws -> LedgerBatch {
        try await io { [engine] () throws -> LedgerBatch in
            let p = try engine.ledgerPage(query: LedgerQuery(afterRow: afterRow, limit: limit))
            return LedgerBatch(rows: p.entries.map(LiveEngine.ledgerRow), total: p.total, name: engine.ledgerName())
        }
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

    // —— 导出 ——

    func exportBundle() async throws -> ExportResult {
        let r = try await call { try await engine.exportBundle() }
        return LiveEngine.exportResult(r)
    }

    // —— 心跳与平台 ——

    func heartbeat(_ reason: HeartbeatReason, deadlineMs: UInt64?) async -> HeartbeatResult {
        let t = LiveEngine.trigger(reason)
        // 绑定里 heartbeat 不抛；写成 try? 是为了万一生成成 throws 也能编过
        if let o = try? await engine.heartbeat(trigger: t, deadlineMs: deadlineMs) {
            return LiveEngine.heartbeatResult(o)
        }
        return HeartbeatResult(runId: nil, ran: false, skipped: "心跳没能跑起来", resumed: false, steps: [], autonomy: nil)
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
///   FFI 17：TurnObserver 新增 onMemoryRecall(turnId:recall:)，由 TurnStream 补上（主动想起，onFinished 之前推一次）；
///   到了这里是 TurnEvent 的新 case，先落在 forward 的 default 分支，不推给界面。
/// - 这里把 TurnEvent 转成 TurnUpdate；回合结束时在派发线程上同步登记 turnEnded（带步数），比引擎事件 onTurnFinished 先到。
private final class TurnPipe: @unchecked Sendable {
    /// 交给 startTurn / attachObserver 的观察者。
    let observer: TurnStream
    let updates: AsyncStream<TurnUpdate>
    private let lock = NSLock()
    private var continuation: AsyncStream<TurnUpdate>.Continuation? = nil
    private var task: Task<Void, Never>? = nil

    init(sessionId: String, tracker: TurnTracker, signals: SignalHub) {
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
                argsPreview: request.argsPreview,
                expiresInSec: request.expiresInSec
            )))
        case let .usage(_, usage):
            yield(.usage(LiveEngine.usage(usage)))
        case let .finished(_, summary):
            finish(LiveEngine.end(summary))
        default:
            // FFI 17 的 memoryRecall 走这里（以后新加的回合事件也是），先不推给界面
            break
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
#endif
