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
    /// 引擎异常的原样分类（远程灵魂按它说人话，§1.18 G）；不是引擎抛的错误时为 nil。
    var remote: RemoteFailure? = nil
    var errorDescription: String? { message }

    /// 引擎没有检查点时间旅行（FFI 19）。
    static let unsupportedTimeTravel = EngineError(message: "这个引擎不支持检查点时间轴", code: "UNSUPPORTED")
    /// 引擎没有 FFI 20 的写操作（假引擎）。
    static let unsupportedFfi20 = EngineError(message: "这个引擎不支持这项操作", code: "UNSUPPORTED")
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
    /// 会话单独用的模型（FFI 17 setSessionModel）；nil = 跟随全局。
    var model: ModelChoice? = nil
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
    /// assistant 帧里存的思考内容（FFI 17）；没有是 nil。最多 16000 字，超出截断并以「…」结尾。历史帧的思考默认折叠。
    var reasoning: String? = nil
    /// 被回溯跳过了（FFI 19 §1.19 A）：照常显示、画灰。
    var rewoundAway: Bool = false
    /// kind = "rewind" 的回溯控制帧才有：对话里画分隔线。
    var rewind: RewindNote? = nil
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
    /// 整本账本的行数（不受筛选影响）。
    var total: UInt64
    var name: String
    /// 最后一条之后还有没有（符合筛选条件的）行。翻下一页时把 afterRow 设成这一页最后一行的 rowId。
    var hasMore: Bool = false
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
    /// 审批原因（FFI 21 §1.21 C）：内核写好的中文说明，原样显示在标题下面；没有是 nil。
    var reason: String? = nil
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
/// 主动想起（FFI 17 onMemoryRecall）不在这里推，走 EngineBus.recalls / EngineBus.memoryRecall（RecallHint 带 turnId）：
/// 线索要按会话留到回合结束以后，界面重建、接回时也要拿得到。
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
    /// maxSteps（FFI 17）：本回合的步数上限；nil = 用换气设置里的 maxSteps，0 = 不封顶（安全上限 500），大于 500 报 Invalid(field = maxSteps)。
    func startTurn(sessionId: String, text: String, images: [ImageAttachment], maxSteps: UInt32?) async throws -> LiveTurn
    /// 步数到顶（回合以 stepLimit 结束）后「继续执行」（FFI 17）：引擎在会话末尾落一条用户帧「请继续完成上一轮没做完的工作。」再开一个用户回合，
    /// 返回和 startTurn 同样形态的回合。maxSteps 为 nil 是 80 步（StepLimits.continueDefault），0 = 不封顶；
    /// 会话里有回合在跑报 Busy(TURN_ACTIVE)。末尾有待续跑的中断时一并记成「续跑」。
    func continueTurn(sessionId: String, maxSteps: UInt32?) async throws -> LiveTurn
    /// 这个会话单独用的供应商、模型、思考强度（FFI 17）；nil = 恢复跟随全局。下一步生效（回合中途换也行）。
    /// 供应商没 key（又不是免 key 的）报 NotConfigured(PROVIDER_UNCONFIGURED)；思考强度不合法报 Invalid。
    func setSessionModel(sessionId: String, choice: ModelChoice?) async throws
    /// 这个会话单独设的模型；nil = 跟随全局。会话不存在报 NotFound。
    func sessionModel(sessionId: String) async throws -> ModelChoice?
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
    /// 上一轮请求的上下文统计（六槽、缓存）；拿不到时 nil，不抛。
    func contextStats(sessionId: String) async -> ContextSlots?
    /// 手动换气。useModel = false 是纯规则版（毫秒级、不联网），true 是两段式（用当前模型，最多 25 秒）。
    func compactSession(sessionId: String, useModel: Bool) async throws -> CompactResult
    /// 换气设置（FFI 17 起含步数上限、停滞检测、主动想起），整包读。
    func huanqiSettings() async -> HuanqiPrefs
    /// 整包写入换气设置，返回规整后的值（下一个回合生效）。有一项越界报 Invalid，EngineError.field 是字段名（如 maxSteps），一项都不改。
    func setHuanqiSettings(_ prefs: HuanqiPrefs) async throws -> HuanqiPrefs

    // —— 检查点时间旅行（FFI 19，§1.19 A）——
    // 书签、回溯都只追加控制帧，原话不删。有回合在跑或正在换气报 Busy(TURN_ACTIVE)；只读时打书签、回溯报 ReadOnly。

    /// 时间轴，按时间升序。
    func checkpoints(sessionId: String) async throws -> [CheckpointEntry]
    /// 在当前活跃头打一个书签；label 为 nil 不带说明。
    func createCheckpoint(sessionId: String, label: String?) async throws -> CheckpointEntry
    /// 对比两个检查点；toId = "current" 是和当前比。
    func checkpointDiff(sessionId: String, fromId: String, toId: String) async throws -> CheckpointCompare
    /// 回溯第一步：会跳过多少帧，拿确认令牌。
    func rewindPreview(sessionId: String, checkpointId: String) async throws -> RewindTicket
    /// 回溯第二步。令牌作废报 Gate(REWIND_STALE) 或 Invalid(REWIND_TOKEN_INVALID)，要重新预览。
    func rewindToCheckpoint(sessionId: String, checkpointId: String, confirmToken: String) async throws -> RewindOutcome

    // —— FFI 20（§1.20）：聚焦态置顶、盲区、编译清单、远程定时同步 ——

    /// 聚焦态；没有 focus.json 给空的。
    func focusState(sessionId: String) async throws -> FocusInfo
    /// 置顶一项，从下一步起生效。便签满了报 Invalid(FOCUS_PIN_LIMIT)，置顶合计超 600 token 报 Invalid(FOCUS_PIN_BUDGET)。
    func focusPin(sessionId: String, _ request: FocusPinRequest) async throws -> FocusInfo
    /// 取消置顶（便签是删除）；pinId 原样用条目给的。
    func focusUnpin(sessionId: String, pinId: String) async throws -> FocusInfo
    /// 盲区总览（limit 1..200）。
    func blindspots(limit: UInt32) async -> BlindspotSummary?
    /// 人工解盲；sourcePtr 记进 resolvedByPtr。找不到返回 nil。
    func resolveBlindspot(topic: String, sourcePtr: String?) async throws -> BlindspotItem?
    /// 编译清单，最新的在前。
    func compileManifests(sessionId: String, limit: UInt32) async throws -> [CompileStep]
    /// 远程定时同步间隔（秒，0 = 关）。
    func remoteSyncInterval() async -> UInt32
    /// 设定时同步间隔：0 或 10..3600，其余报 Invalid(field = secs)。
    func setRemoteSyncInterval(_ secs: UInt32) async throws

    // —— FFI 21（§1.21）：可逆自净、情绪 ——

    /// 只读扫描一页（三类：系统注入、二手转录、账本重复的旧副本）。
    func hygieneScan(limit: UInt32) async -> HygieneScanInfo?
    /// 把扫出来的记进隔离（零删除），返回实际新隔离的条数。
    func hygienePurify(limit: UInt32) async throws -> UInt32
    /// 当前隔离的条目，新的在前。
    func hygieneQuarantined(limit: UInt32) async -> [HygieneEntryItem]
    /// 手动隔离（手机独有）：只收会话帧和账本门牌。返回实际新隔离的条数。
    func hygieneQuarantine(pointers: [String]) async throws -> UInt32
    /// 按门牌或全量恢复，返回恢复了几条。
    func hygieneRestore(pointers: [String], all: Bool) async throws -> UInt32
    /// 当前情绪；拿不到 nil。
    func emotionState() async -> EmotionInfo?
    /// 五档气质预设。
    func emotionPresets() async -> [EmotionPresetItem]
    /// 换气质预设，立即生效。
    func setEmotionPreset(_ code: String) async throws

    // —— 账本（§1.6、§1.17 F）——

    /// 按 afterRow 往后翻。entryType / keyword（FFI 17）为 nil 或空串不筛；筛选时 afterRow 仍是账本行号，
    /// limit 按符合条件的行数算，hasMore 是最后一条之后还有没有符合条件的；total 照旧是整本账本的行数。
    /// keyword 不分大小写，匹配正文、感受、引用和写入者。
    func ledgerPage(afterRow: UInt64, limit: UInt32, entryType: String?, keyword: String?) async throws -> LedgerBatch
    /// 界面上写一条账本（算本人操作，promise 的人签由引擎置位）。
    func ledgerAppend(_ note: LedgerNote) async throws -> LedgerRow
    /// 账本统计和未结事项（FFI 17）。
    func ledgerStats() async -> LedgerSummary

    // —— 检索与门牌（FFI 17，§1.17 A）——

    /// 查会话、账本、书房三个面。参数不对报 Invalid（field 是 query / since / until）；给了 sessionId 但会话不存在报 NotFound。删除的会话搜不到。
    func echoSearch(_ request: EchoSearchRequest) async throws -> EchoSearchResult
    /// 会话正文全文检索：等于 echoSearch(surfaces = [.sessions], mode = .allTerms, fresh = true)。
    func searchSessions(query: String, limit: UInt32) async throws -> EchoSearchResult
    /// 打开一个门牌，取回原文和前后各 context 帧 / 行（最多 20）。门牌原文照传（如「墨:3」），不要自己改写。
    /// 门牌格式不对或指向书房以外报 Invalid(code = PTR_INVALID, field = ptr)；不存在报 NotFound。
    func echoOpen(pointer: String, context: UInt32) async throws -> EchoPassage

    // —— 用量与价格（FFI 17，§1.17 D）——

    /// 按天 / 模型 / 供应商 / 会话 / 发起方汇总。
    func usageOverview(_ range: UsageWindow) async throws -> UsageReport
    /// 最近的请求明细，按时间倒序。
    func requestEvents(_ filter: RequestFilter) async throws -> [RequestLog]
    /// 内置价目加用户自定义的（用户的在前）。内置价目目前是空表：界面引导用户从用过的模型添加。
    func pricing() async -> [PriceEntry]
    /// 整表替换用户自定义的价目（传空表就是清空；内置的删不掉，只能覆盖）。
    /// 校验没过报 Invalid，field 是 prices[<下标>].<字段>（如 prices[2].inputPerM），条数超限是 prices。整体只读报 ReadOnly。
    func setPricing(_ prices: [PriceEntry]) async throws
    /// 今天、本月的用量和花费。
    func spendSummary() async -> SpendReport

    // —— 收件箱（§1.7）——

    /// includeDone = false 只列待处理和被拦下的；true 连已读、已回复一起列。
    func inbox(includeDone: Bool) async -> [InboxEntry]
    func inboxAck(id: String) async throws
    /// id 为 nil 是给灵魂留一句话（不针对某一条）。
    func inboxReply(id: String?, text: String) async throws

    // —— 导出与还原（§1.7、§1.17 E）——

    /// 扫到密钥时 blocked 非空、path 为 nil；否则 path 是缓存里那份 .tar，界面导出后删掉它。
    /// label（FFI 17）：写进包里 manifest.json 的标签，最多 80 字、不能有换行，超了报 Invalid(field = label)；nil 或空串不带。
    func exportBundle(label: String?) async throws -> ExportResult
    /// 方舟导回前，把用户选的文件复制到这个目录下再交给 arkVerify / arkRestore（契约约定 <缓存根>/ark-import/，保留原扩展名）。
    /// 目录不一定存在，界面自己建；内核不删这个文件，用完由界面删。
    func arkImportDirectory() -> URL
    /// 只读检查一个待还原文件（导出包，或电脑端方舟的 mo-ledger.jsonl）。文件不存在报 NotFound。
    func arkVerify(path: String) async throws -> ArkCheck
    /// 还原（先照 arkVerify 校验，没过在 problems 里说明、什么都不写）。dryRun = true 只校验、只统计，一个字节都不写。
    /// 导出包返回 restartRequired = true：接着调 AppModel.restartEngine()（不要直接调 restartEngine）。整体只读时（非预演）报 ReadOnly。
    func arkRestore(path: String, dryRun: Bool) async throws -> ArkRestoreResult
    /// 关掉引擎再用原来的配置打开（§1.17 H；方舟导回导出包之后用），返回新引擎打开时的换根说明（BootstrapReport.restoreNote，可能为 nil）。
    /// 在跑的回合一律被取消（回合流照常收到 finished(cancelled)）；旧引擎上的调用报 Busy(ENGINE_CLOSED)。
    /// 失败时旧引擎已经关了：可以再调一次重试。界面一律经 AppModel.restartEngine() 调，它会把 EngineBus.generation +1 并补做冷启动的事。
    func restartEngine() async throws -> String?
    /// 最近一次打开引擎（冷启动或重启）时的换根说明；没有待换的还原时为 nil。
    func lastRestoreNote() async -> String?

    // —— 体检、诊断、六层（G09，§1.7、§1.17 F）——

    /// 跑一次体检，结果同时经 EngineBus.lastDoctor（摘要）推出来。从不抛。
    func runDoctor(_ mode: DoctorDepth) async -> DoctorSheet
    /// 这个引擎最近一次体检的完整报告（runDoctor 或心跳里的体检）；还没体检过（或刚重启过）是 nil。
    func lastDoctorReport() async -> DoctorSheet?
    /// 某几项体检的诊断说明（点 warn / error 的项时用）。
    func diagnose(checkIds: [String]) async -> [CheckDiagnosis]
    /// 回看会话，找绕圈、空转、重复、重影（只读）。sessionId 为 nil 取最近更新的会话；给了先按完整 id 找、再按唯一片段找，
    /// 找不到报 NotFound。kind 为 nil 是全部类型；limit 夹在 1–100；结果按影响大小排。
    func sessionDiagnose(sessionId: String?, kind: DiagnoseKind?, limit: UInt32) async throws -> [SessionFinding]
    /// 六层的健康状况，取自最近一次体检。
    func layersStatus() async -> [LayerHealth]

    // —— 自主（G11，§1.7、§1.17 F）——

    func autonomySettings() async -> AutonomyPrefs
    /// 保存自主设置。安静时段的小时超出 0–23 报 Invalid(field = quietHours)；目标会话不存在报 NotFound。
    /// 存完要重排系统周期任务：await HeartbeatScheduler.shared.schedule()。
    func setAutonomy(_ prefs: AutonomyPrefs) async throws
    /// 现在会不会主动找你、为什么（不看 App 在不在前台）。
    func autonomyStatus() async -> AutonomyState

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

    // —— 远程灵魂（FFI 18，§1.18 A–D）——
    // 和本机灵魂分开：remote* 不写手机的账本和会话；没连上报 Gate(ACP_CLOSED)，绝不落回本机灵魂（H 节）。
    // 假引擎用下面协议扩展里的默认实现（连接报「演示模式不支持远程灵魂」，其余返回空）。

    /// 连上并握手（A 节）。url 是 ws://局域网IP:端口/api/acp/ws 或 wss://主机名/api/acp/ws；pin 只给 wss；auth 为 nil 用默认。
    /// 已连着或正在连的先断开旧的，旧的 handler 之后不再收到信号。成功后引擎负责断线重连（F 节）。
    func remoteConnect(url: String, pin: String?, auth: RemoteAuthSpec?, onSignal: @escaping RemoteSignalHandler) async throws -> RemoteAgentInfo
    /// 断开，并停掉自动重连。幂等。
    func remoteDisconnect() async
    /// 当前连接状态，不联网。
    func remoteStatus() async -> RemoteLinkStatus
    /// 忘掉记下的远程地址（地址、pin、auth 三项），连着的先断开。幂等，不抛错；不动配对和 remoteSetToken 存的凭证。
    func remoteForget() async
    /// 存一个 ACP 专用凭证（auth.source = acp-token 用）；nil 清掉。整体只读时报 ReadOnly。
    func remoteSetToken(_ token: String?) async throws
    /// 电脑上的会话（B 节）；对方没声明 list 时报 Gate(ACP_UNSUPPORTED)。
    func remoteSessions(cursor: String?) async throws -> RemoteSessionList
    /// 开新会话，它成为「当前会话」。cwd 为 nil 用对方声明的默认目录，没有就报 Invalid(REMOTE_CWD_REQUIRED)。
    func remoteNewSession(cwd: String?) async throws -> RemoteSessionEntry
    /// 载入历史，它成为「当前会话」。回放先经信号到达，全部到齐后才返回。
    func remoteLoad(sessionId: String, afterSeq: UInt64?) async throws -> RemoteLoadOutcome
    /// 发一轮（C 节），发出即返回；过程和结果都走信号，最后以 turnEnded 收尾。这一期只发文字。
    /// requestId 由 App 生成（1..=64 个字母、数字、-、_）；手动重发用同一个。结果不明时绝不自动重发。
    func remotePrompt(sessionId: String, text: String, requestId: String) async throws
    /// 停下这个会话的回合，挂着的审批、提问一并按「取消」答掉。
    func remoteCancel(sessionId: String) async throws
    /// 答审批：true = 允许一次，false = 拒绝一次（对方没给拒绝一次时走「停下这一轮」）。返回 false 表示没送出去。
    func remoteAnswerPermission(requestKey: String, allow: Bool) async -> Bool
    /// 答提问。表单模式 accept 时带 contentJson；不合规报 Invalid(REMOTE_FORM_INVALID)，什么都不发。返回 false 表示没送出去。
    func remoteAnswerElicitation(requestKey: String, action: RemoteElicitReply, contentJson: String?) async throws -> Bool
    /// 这个会话最新的配置项（D 节）；还不知道时为 nil。
    func remoteConfig(sessionId: String) async -> RemoteSessionConfig?
    /// 设一个配置项，返回设完以后的整份配置。值不在 choices 里报 Invalid(ACP_INVALID)，什么都不发。
    func remoteSetConfig(sessionId: String, configId: String, value: String) async throws -> RemoteSessionConfig
}

extension EngineApi {
    /// 假引擎等不提供上下文统计的实现：一律没有。
    func contextStats(sessionId: String) async -> ContextSlots? { nil }

    // 检查点时间旅行：没有实现的引擎（预览用的假引擎）一律报「不支持」；时间轴弹层把它当普通错误显示。
    func checkpoints(sessionId: String) async throws -> [CheckpointEntry] { throw EngineError.unsupportedTimeTravel }
    func createCheckpoint(sessionId: String, label: String?) async throws -> CheckpointEntry { throw EngineError.unsupportedTimeTravel }
    func checkpointDiff(sessionId: String, fromId: String, toId: String) async throws -> CheckpointCompare { throw EngineError.unsupportedTimeTravel }
    func rewindPreview(sessionId: String, checkpointId: String) async throws -> RewindTicket { throw EngineError.unsupportedTimeTravel }
    func rewindToCheckpoint(sessionId: String, checkpointId: String, confirmToken: String) async throws -> RewindOutcome {
        throw EngineError.unsupportedTimeTravel
    }

    // FFI 20：没有实现的引擎（假引擎）读的给空、写的报「不支持」
    func focusState(sessionId: String) async throws -> FocusInfo {
        FocusInfo(goal: nil, constraints: [], activeFiles: [], currentStep: nil, notes: [], updatedAt: nil, renderTokens: 0, truncated: false)
    }
    func focusPin(sessionId: String, _ request: FocusPinRequest) async throws -> FocusInfo { throw EngineError.unsupportedFfi20 }
    func focusUnpin(sessionId: String, pinId: String) async throws -> FocusInfo { throw EngineError.unsupportedFfi20 }
    func blindspots(limit: UInt32) async -> BlindspotSummary? { nil }
    func resolveBlindspot(topic: String, sourcePtr: String?) async throws -> BlindspotItem? { throw EngineError.unsupportedFfi20 }
    func compileManifests(sessionId: String, limit: UInt32) async throws -> [CompileStep] { [] }
    func remoteSyncInterval() async -> UInt32 { 60 }
    func setRemoteSyncInterval(_ secs: UInt32) async throws { throw EngineError.unsupportedFfi20 }

    // FFI 21：假引擎读的给空、写的报「不支持」
    func hygieneScan(limit: UInt32) async -> HygieneScanInfo? { nil }
    func hygienePurify(limit: UInt32) async throws -> UInt32 { throw EngineError.unsupportedFfi20 }
    func hygieneQuarantined(limit: UInt32) async -> [HygieneEntryItem] { [] }
    func hygieneQuarantine(pointers: [String]) async throws -> UInt32 { throw EngineError.unsupportedFfi20 }
    func hygieneRestore(pointers: [String], all: Bool) async throws -> UInt32 { throw EngineError.unsupportedFfi20 }
    func emotionState() async -> EmotionInfo? { nil }
    func emotionPresets() async -> [EmotionPresetItem] { [] }
    func setEmotionPreset(_ code: String) async throws { throw EngineError.unsupportedFfi20 }

    /// 不带思考挡位地选模型（不发思考参数）。
    func selectModel(provider: String, model: String) async throws -> Readiness {
        try await selectModel(provider: provider, model: model, reasoningEffort: nil)
    }

    /// 只发文字。
    func startTurn(sessionId: String, text: String) async throws -> LiveTurn {
        try await startTurn(sessionId: sessionId, text: text, images: [])
    }

    /// 不指定本回合步数（用换气设置里的 maxSteps）。
    func startTurn(sessionId: String, text: String, images: [ImageAttachment]) async throws -> LiveTurn {
        try await startTurn(sessionId: sessionId, text: text, images: images, maxSteps: nil)
    }

    /// 「继续执行（+80 步）」。
    func continueTurn(sessionId: String) async throws -> LiveTurn {
        try await continueTurn(sessionId: sessionId, maxSteps: nil)
    }

    /// 不筛选地翻账本。
    func ledgerPage(afterRow: UInt64, limit: UInt32) async throws -> LedgerBatch {
        try await ledgerPage(afterRow: afterRow, limit: limit, entryType: nil, keyword: nil)
    }

    /// 不带标签导出。
    func exportBundle() async throws -> ExportResult {
        try await exportBundle(label: nil)
    }
}

// —— 远程灵魂的默认实现（假引擎用）：连接报「演示模式不支持远程灵魂」，其余返回空 ——

/// 假引擎（演示模式、UI 测试）不支持远程灵魂时报的错。
private func remoteDemoError() -> EngineError {
    EngineError(message: "演示模式不支持远程灵魂")
}

extension EngineApi {
    func remoteConnect(url: String, pin: String?, auth: RemoteAuthSpec?, onSignal: @escaping RemoteSignalHandler) async throws -> RemoteAgentInfo {
        throw remoteDemoError()
    }

    func remoteDisconnect() async {}

    func remoteStatus() async -> RemoteLinkStatus {
        RemoteLinkStatus(state: .disconnected)
    }

    func remoteForget() async {}

    func remoteSetToken(_ token: String?) async throws {}

    func remoteSessions(cursor: String?) async throws -> RemoteSessionList {
        RemoteSessionList(items: [], nextCursor: nil)
    }

    func remoteNewSession(cwd: String?) async throws -> RemoteSessionEntry {
        throw remoteDemoError()
    }

    func remoteLoad(sessionId: String, afterSeq: UInt64?) async throws -> RemoteLoadOutcome {
        RemoteLoadOutcome(reset: false, items: 0)
    }

    func remotePrompt(sessionId: String, text: String, requestId: String) async throws {
        throw remoteDemoError()
    }

    func remoteCancel(sessionId: String) async throws {}

    func remoteAnswerPermission(requestKey: String, allow: Bool) async -> Bool {
        false
    }

    func remoteAnswerElicitation(requestKey: String, action: RemoteElicitReply, contentJson: String?) async throws -> Bool {
        false
    }

    func remoteConfig(sessionId: String) async -> RemoteSessionConfig? {
        nil
    }

    func remoteSetConfig(sessionId: String, configId: String, value: String) async throws -> RemoteSessionConfig {
        throw remoteDemoError()
    }
}
