import Foundation

// 界面层唯一依赖的引擎接口（和安卓的 EngineXxx 适配层同一个思路）。
// 真引擎在 LiveEngine.swift（接 SoulCore 的 UniFFI 绑定），假引擎在 FakeEngine.swift（预览、UI 测试、没链 SoulCore 时用）。
// 这里的类型都是 App 自己的，不引用 SoulCore，界面文件也一律不 import SoulCore。

/// 引擎错误，已经翻成给人看的一句话（翻译在 LiveEngine.map 里，同安卓 EngineVm.describe）。
struct EngineError: Error, LocalizedError, Equatable {
    var message: String
    /// 引擎的错误码（Gate / Invalid / Busy 等才有），界面需要分支时用。
    var code: String? = nil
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
}

struct AppStatus: Equatable {
    var onboardingDone: Bool
    var ledgerName: String
    var ledgerRows: UInt64
    var llm: Readiness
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
    /// 协议名（openai / anthropic / gemini 等）。
    var proto: String
    var protocolSupported: Bool
    var baseUrl: String
    var defaultModel: String
    var models: [String]
    var keyStatus: KeyStatus
    var active: Bool
    var custom: Bool
}

/// 自定义供应商表单（只有 openai 兼容协议）。apiKey 只在提交这一下带上，不留存。
struct ProviderDraft: Equatable {
    var id: String
    var name: String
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
    var id: UInt64 { seq }
}

struct FrameBatch: Equatable {
    var frames: [FrameItem]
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
    /// 回合进行中再发消息是插话，不是开新回合。
    func steer(_ text: String) throws
    func answer(askId: String, reply: AskReply) throws
    func approve(requestId: String, allow: Bool) throws
}

struct LiveTurn {
    let control: TurnControl
    let updates: AsyncStream<TurnUpdate>
}

/// 界面用到的全部引擎能力（MVP）。方法都是 async：真引擎在后台线程上调 Rust，界面不卡。
protocol EngineApi: AnyObject {
    /// "live" 或 "fake"。
    var kind: String { get }

    func status() async throws -> AppStatus
    func onboardingDefaults() async -> OnboardingDefaults
    func completeOnboarding(assistantName: String, userCall: String, ledgerName: String?) async throws

    func providers() async throws -> [ProviderItem]
    func saveProvider(_ draft: ProviderDraft) async throws -> ProviderItem
    func removeProvider(id: String) async throws
    func setApiKey(provider: String, key: String) async throws
    func clearApiKey(provider: String) async throws
    func testProvider(id: String) async throws -> ProviderCheckResult
    func probeModels(provider: ProviderItem) async throws -> ProbeOutcome
    func selectModel(provider: String, model: String) async throws -> Readiness

    func listSessions() async throws -> [SessionItem]
    func createSession(title: String?) async throws -> SessionItem
    func deleteSession(id: String) async throws
    func frames(sessionId: String, beforeSeq: UInt64?, limit: UInt32) async throws -> FrameBatch
    func startTurn(sessionId: String, text: String) async throws -> LiveTurn

    func ledgerPage(afterRow: UInt64, limit: UInt32) async throws -> LedgerBatch

    func about() async -> AboutInfo
}
