import Foundation

// 界面层唯一依赖的引擎接口（和安卓的 EngineXxx 适配层同一个思路）。
// 真引擎在 LiveEngine.swift（接 SoulCore 的 UniFFI 绑定），假引擎在 FakeEngine.swift（预览、UI 测试、没链 SoulCore 时用）。
// 这里的类型都是 App 自己的，不引用 SoulCore，界面文件也一律不 import SoulCore。

/// 引擎错误，已经翻成给人看的一句话（翻译在 LiveEngine.map 里，同安卓 EngineVm.describe）。
struct EngineError: Error, LocalizedError, Equatable {
    var message: String
    /// 引擎的错误码（Gate / Invalid / Busy 等才有），界面需要分支时用；常用的见 EngineErrorCode。
    var code: String? = nil
    /// Invalid 才有：哪个字段不合规（点分字段名，如 tts.api.baseUrl、done.text、images）。
    var field: String? = nil
    var errorDescription: String? { message }
}

/// 把任意错误翻成一句话：引擎错误直接用它的话，其余加「出错了：」。
func describeError(_ error: Error) -> String {
    if let e = error as? EngineError { return e.message }
    return "出错了：\(error.localizedDescription)"
}

/// 对话模型能不能用（对应 LlmReadiness）。
struct Readiness: Equatable {
    var ready: Bool
    var provider: String
    var model: String
    var reason: String?
    /// 当前选的思考挡位（off / low / medium / high / max）；nil = 不发思考参数。
    var reasoningEffort: String? = nil
}

struct AppStatus: Equatable {
    var onboardingDone: Bool
    var ledgerName: String
    var ledgerRows: UInt64
    var llm: Readiness
    /// 只读告警；nil 表示可写。
    var readOnly: ReadOnlyInfo? = nil
    /// 正在跑的回合数。
    var activeTurns: UInt32 = 0
    /// 待处理的「续跑 / 放弃」数。
    var pendingResolutions: UInt32 = 0
    /// 收件箱未读数。
    var unreadInbox: UInt32 = 0
}

struct OnboardingDefaults: Equatable {
    var assistantName: String
    var userCall: String
}

enum KeyStatus: Equatable {
    case missing, stored, needsReentry, notNeeded
}

/// 供应商（对应 ProviderView）。
struct ProviderItem: Identifiable, Equatable {
    var id: String
    var name: String
    /// 协议名：openai（OpenAI 兼容）/ anthropic / gemini。
    var proto: String
    /// 手机端实现了这个协议（三种都实现了；不认识的协议为 false）。
    var protocolSupported: Bool
    var baseUrl: String
    var defaultModel: String
    var models: [String]
    var keyStatus: KeyStatus
    var active: Bool
    var custom: Bool
}

/// 自定义供应商表单。apiKey 只在提交这一下带上，不留存。
struct ProviderDraft: Equatable {
    var id: String
    var name: String
    /// 协议：openai（OpenAI 兼容，默认）/ anthropic / gemini。
    var proto: String = "openai"
    var baseUrl: String
    var model: String
    var apiKey: String?
}

struct ProviderCheckResult: Equatable {
    var model: String
    var replyPreview: String
    var latencyMs: UInt64
}

struct ProbeOutcome: Equatable {
    var ok: Bool
    var models: [String]
    var error: String?
    var hint: String?
}

/// 会话（对应 SessionSummary）。
struct SessionItem: Identifiable, Equatable {
    var id: String
    var title: String?
    var updatedAt: UInt64
    var frames: UInt64
    var archived: Bool
    var activeTurn: String?
}

/// 会话里的一帧（对应 FrameView）。
struct FrameItem: Identifiable, Equatable {
    var seq: UInt64
    var kind: String
    var subKind: String?
    var t: UInt64
    var text: String
    var toolName: String?
    var steer: Bool
    /// 这一帧带了几张图（用户帧）；原图按需用 frameImage(sessionId:seq:index:) 取，index 从 0 开始。
    var images: UInt32 = 0
    var id: UInt64 { seq }
}

struct FrameBatch: Equatable {
    /// 按 seq 升序。
    var frames: [FrameItem]
    /// 前面还有更早的帧：加载更早时把 beforeSeq 设成这一页第一帧的 seq。
    var hasMore: Bool
}

/// 账本一行（对应 LedgerEntryView）。
struct LedgerRow: Identifiable, Equatable {
    var rowId: UInt64
    var t: String
    var entryType: String
    var text: String
    var ledgerRef: String?
    var byUser: Bool
    var imported: Bool
    var origin: String?
    var legacyLine: UInt64?
    var id: UInt64 { rowId }
}

struct LedgerBatch: Equatable {
    var rows: [LedgerRow]
    var total: UInt64
    var name: String
}

struct AboutInfo: Equatable {
    var coreVersion: String
    var ffiApiVersion: UInt32
    var gitRev: String
    /// "live"：接着真引擎；"fake"：演示用的假引擎。
    var engineKind: String
}

// —— 回合 ——

/// 回合进行到哪了（对应 TurnState）。
enum TurnPhase: Equatable {
    case queued
    case requesting(step: UInt32)
    case streaming(step: UInt32)
    case runningTool(step: UInt32, tool: String)
    case waitingUser
    case waitingApproval
    case finishing
}

enum ToolRunStatus: Equatable {
    case running, ok, failed, denied, done
}

/// 一次工具调用在界面上的样子。进行中的回合按 callId 合并；历史帧里拿不到成败时是 done。
struct ToolRun: Identifiable, Equatable {
    var id: String
    var name: String
    var args: String
    var result: String?
    var status: ToolRunStatus
    var durationMs: UInt64?
    var level: String?
}

/// 灵魂发起的提问（ask_user）。
struct AskPrompt: Identifiable, Equatable {
    var id: String
    var question: String
    var options: [String]
    var allowFreeText: Bool
}

/// 需要用户批准的工具调用。
struct ApprovalPrompt: Identifiable, Equatable {
    var id: String
    var tool: String
    var level: String
    var argsPreview: String
    var expiresInSec: UInt32
}

/// 回合怎么结束的（对应 TurnOutcome）。
enum TurnEnd: Equatable {
    case completed
    case cancelled
    case failed(String)
    case interrupted
    case unconfirmed
    case stepLimit
    case loopFused
}

/// 进行中回合推给界面的一条更新。
enum TurnUpdate: Equatable {
    case phase(TurnPhase)
    case text(String)
    case reasoning(String)
    case tool(ToolRun)
    case ask(AskPrompt)
    case approval(ApprovalPrompt)
    /// 用量更新（可以在这时刷新一次 contextVitals）。
    case usage(TurnUsage)
    /// 恰好一次，而且是最后一条。流不带 finished 就结束 = 这个回合被别处接走了（同一回合又 attachTurn 了一次）。
    case finished(TurnEnd)
}

enum AskReply: Equatable {
    case choice(Int)
    case text(String)
    case dismissed
}

/// 控制一个进行中的回合。
protocol TurnControl: AnyObject {
    var turnId: String { get }
    func cancel()
    /// 回合进行中再发消息是插话，不是开新回合。报 TURN_FINISHING 时这条插话没进去，要把原文还回输入框。
    func steer(_ text: String) throws
    func answer(askId: String, reply: AskReply) throws
    func approve(requestId: String, allow: Bool) throws
}

/// 一个回合：startTurn、续跑（resolveInterrupted 选 resume）、接回（attachTurn）都返回这个形态。
struct LiveTurn {
    let control: TurnControl
    let updates: AsyncStream<TurnUpdate>
}

/// 界面用到的全部引擎能力。方法都是 async：真引擎在后台线程上调 Rust，界面不卡。
/// 契约见 mobile/UI-CONTRACT.md；类型映射见 EngineTypes.swift。
protocol EngineApi: AnyObject {
    /// "live" 或 "fake"。
    var kind: String { get }

    func status() async throws -> AppStatus
    func onboardingDefaults() async -> OnboardingDefaults
    func completeOnboarding(assistantName: String, userCall: String, ledgerName: String?) async throws

    // —— 供应商与模型（§1.3、§1.10）——

    func providers() async throws -> [ProviderItem]
    /// 保存自定义供应商；协议取 draft.proto（openai / anthropic / gemini）。
    func saveProvider(_ draft: ProviderDraft) async throws -> ProviderItem
    func removeProvider(id: String) async throws
    func setApiKey(provider: String, key: String) async throws
    func clearApiKey(provider: String) async throws
    func testProvider(id: String) async throws -> ProviderCheckResult
    func probeModels(provider: ProviderItem) async throws -> ProbeOutcome
    /// 选定供应商和模型。reasoningEffort：off / low / medium / high / max；模型不支持思考时传 nil（不发思考参数）。
    func selectModel(provider: String, model: String, reasoningEffort: String?) async throws -> Readiness
    /// 某个模型生效后的能力和预算（能不能看图、能不能思考、有哪些挡位、窗口多大）。
    func modelProfile(provider: String, model: String) async throws -> ModelProfile
    /// 写入一个模型的覆写（如「打开图片识别」），返回生效后的能力。任一项越界整包拒绝（Invalid，field 点名）。
    func setModelOverride(_ customization: ModelCustomization) async throws -> ModelProfile
    /// 删掉一个模型的全部覆写，返回恢复后的能力。
    func clearModelOverride(provider: String, model: String) async throws -> ModelProfile

    // —— 会话与回合（§1.4、§1.5）——

    func listSessions() async throws -> [SessionItem]
    func createSession(title: String?) async throws -> SessionItem
    func deleteSession(id: String) async throws
    /// 翻页：beforeSeq 之前（不含）的最后 limit 帧，按 seq 升序；hasMore 表示还有更早的。
    func frames(sessionId: String, beforeSeq: UInt64?, limit: UInt32) async throws -> FrameBatch
    /// 按需取一张原图（FrameItem.images 张，index 从 0 开始）。
    func frameImage(sessionId: String, seq: UInt64, index: UInt32) async throws -> StoredImage
    /// 发消息开回合，可以带图（最多 6 张、单张 4MB、合计 12MB，超限在适配层就报 INVALID_IMAGE）。
    /// 当前模型不收图片时报 EngineError(code: MODEL_NO_VISION)，界面要提前用 modelProfile 的 supportsVision 置灰附件入口。
    func startTurn(sessionId: String, text: String, images: [ImageAttachment]) async throws -> LiveTurn
    /// 待处理的中断回合（G01）。永不自动重发。
    func pendingResolutions() async -> [PendingTurn]
    /// 用户选「续跑」或「放弃」：resume 返回续跑的回合（同 startTurn 的形态），abandon 返回 nil。
    func resolveInterrupted(sessionId: String, action: ResolveAction) async throws -> LiveTurn?
    /// 正在跑的回合（G05）。
    func activeTurns() async -> [RunningTurn]
    /// 按回合 id 接回一个正在跑的回合：先补发当前状态和挂起的提问 / 审批，再接着推。
    /// 注意：已经吐出的文字不补发（同引擎 attach_observer），回合结束后重读帧。回合已经结束时，流里只有一条 finished。
    /// 同一回合之前那条流会直接结束（不带 finished）。
    func attachTurn(turnId: String) async throws -> LiveTurn
    /// 按回合 id 停止（通知上的「停止」用：手里可能没有 TurnControl）。
    func cancelTurn(turnId: String) async throws
    /// 用户在这个会话里有动作（发消息时引擎自己会记，一般不用调）。
    func noteUserActivity(sessionId: String) async

    // —— 换气（§1.10、§1.11）——

    /// 会话的上下文水位，按当前选中的模型算。
    func contextVitals(sessionId: String) async throws -> ContextUsage
    /// 手动换气。useModel = false 是纯规则版（毫秒级、不联网），true 是两段式（用当前模型，最多 25 秒）。
    func compactSession(sessionId: String, useModel: Bool) async throws -> CompactResult

    // —— 账本（§1.6）——

    func ledgerPage(afterRow: UInt64, limit: UInt32) async throws -> LedgerBatch
    /// 界面上写一条账本（算本人操作，promise 的人签由引擎置位）。
    func ledgerAppend(_ note: LedgerNote) async throws -> LedgerRow

    // —— 收件箱（§1.7）——

    /// includeDone = false 只列待处理和被拦下的；true 连已读、已回复一起列。
    func inbox(includeDone: Bool) async -> [InboxEntry]
    func inboxAck(id: String) async throws
    /// id 为 nil 是给灵魂留一句话（不针对某一条）。
    func inboxReply(id: String?, text: String) async throws

    // —— 导出（§1.7）——

    /// 扫到密钥时 blocked 非空、path 为 nil；否则 path 是缓存里那份 .tar，界面导出后删掉它。
    func exportBundle() async throws -> ExportResult

    // —— 心跳与平台（§1.1、§1.7）——

    /// 跑一次心跳（界面按钮只用 manual）。deadlineMs 是从现在起最多跑多少毫秒，到点停在步骤边界上；nil 不限。从不抛。
    func heartbeat(_ reason: HeartbeatReason, deadlineMs: UInt64?) async -> HeartbeatResult
    func heartbeatPolicy() async -> HeartbeatPlan
    /// 前后台切换（AppModel 按 scenePhase 调）。
    func setAppVisible(_ visible: Bool) async
    /// 通知权限、周期任务是否排上（AppModel 在启动和回前台时报）。
    func reportPlatform(_ facts: PlatformFacts) async

    // —— 提示音与语音播报（§1.7a）——

    func notifySettings() async -> NotifyPrefs
    /// 整份保存，返回规整后的值；有一项不合规报 Invalid（field 是点分字段名），一项都不改。
    func setNotifySettings(_ prefs: NotifyPrefs) async throws -> NotifyPrefs
    func notifyStatus() async -> NotifyKeys
    /// 语音接口的密钥（local 报 Invalid）。不回显明文。
    func setTtsKey(_ engine: VoiceEngine, key: String) async throws
    func clearTtsKey(_ engine: VoiceEngine) async throws
    /// 设置页「测试」：不受总开关和冷却约束。
    func notifyTest(_ kind: CueKind) async -> SoundCue
    /// 默认提示音（WAV 字节）。
    func notifyChimeWav(_ kind: CueKind) async -> Data
    /// 用当前的在线引擎合成一句（WAV / MP3 / OGG / FLAC）；local 报 NotConfigured(TTS_LOCAL)。
    func notifySynthesize(text: String) async throws -> Data
    /// 回合结束了该不该响（开关、时长、冷却、去重都由引擎判）。只给播放器用，界面不要调。
    func notifyTurnEnded(_ event: TurnEndedEvent) async -> SoundCue?
    /// 需要用户操作时该不该响。只给播放器用，界面不要调。
    func notifyAttention(_ event: AttentionEvent) async -> SoundCue?

    // —— 引擎事件（§1.9）——

    /// 当前的只读状态；nil 表示可写。
    func readOnlyState() async -> ReadOnlyInfo?
    /// 引擎事件流（每次调用一条新流，可以多个订阅者）。App 里由 EngineBus 订阅，界面看 EngineBus.shared。
    func events() -> AsyncStream<EngineSignal>

    func about() async -> AboutInfo
}

extension EngineApi {
    /// 不带思考挡位地选模型（不发思考参数）。
    func selectModel(provider: String, model: String) async throws -> Readiness {
        try await selectModel(provider: provider, model: model, reasoningEffort: nil)
    }

    /// 只发文字。
    func startTurn(sessionId: String, text: String) async throws -> LiveTurn {
        try await startTurn(sessionId: sessionId, text: text, images: [])
    }
}
