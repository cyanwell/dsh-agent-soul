import Foundation

// 界面第二阶段要用的值类型（模型能力、中断续跑、接回、贴图、换气、账本写、收件箱、导出、心跳、提示音、引擎事件）。
// 和 EngineApi.swift 一样都是 App 自己的类型，不引用 SoulCore。
// 命名特意避开 SoulCore 生成的类型名（ModelProfileView、ContextVitals、InterruptedTurn、NotifySettings……），
// 免得 LiveEngine.swift 里同名遮挡。每个类型的注释里写了它对应契约里的哪个类型。

// —— 错误码 ——

/// 界面需要分支时用的错误码（`EngineError.code`）。
enum EngineErrorCode {
    /// 当前模型不收图片（§1.10 图片门禁）：引导去换模型或在模型设置里打开图片识别。
    static let modelNoVision = "MODEL_NO_VISION"
    /// 图片张数、大小、格式不合规（适配层先查一遍，引擎也会查）。
    static let invalidImage = "INVALID_IMAGE"
    /// 这个会话有回合、S8 或换气在跑。
    static let turnActive = "TURN_ACTIVE"
    /// 插话太晚：回合已经在收尾，这条插话没有进去，要把原文还回输入框。
    static let turnFinishing = "TURN_FINISHING"
    /// 会话、回合、供应商、收件箱条目不存在（含回合已经结束）。
    static let notFound = "NOT_FOUND"
    /// 供应商没配好（没有 key，或者协议还没实现）。
    static let providerUnconfigured = "PROVIDER_UNCONFIGURED"
}

extension EngineError {
    /// 当前模型不收图片。
    var isModelNoVision: Bool { code == EngineErrorCode.modelNoVision }
}

// —— 模型能力（§1.10，对应 ModelProfileView / ModelOverride）——

/// 上下文窗口的来源（对应 WindowSource）。
enum WindowOrigin: Equatable {
    /// 用户在模型设置里覆写的。
    case user
    /// 上游元数据探测到的（预留）。
    case upstream
    /// 内置预设。
    case preset
    /// 都没有，按默认 1,048,576。
    case fallback

    var label: String {
        switch self {
        case .user: return "自定义"
        case .upstream: return "上游"
        case .preset: return "预设"
        case .fallback: return "默认"
        }
    }
}

/// 一个模型的覆写（对应 ModelOverride）；可空字段 = 这一项不覆写。
struct ModelCustomization: Equatable {
    var provider: String
    var model: String
    /// 2048...10_000_000。
    var contextWindow: UInt64? = nil
    /// 256...1_048_576，就是请求里的 max_tokens。
    var maxOutputTokens: UInt32? = nil
    /// 图片识别。
    var supportsVision: Bool? = nil
    var supportsReasoning: Bool? = nil
    /// 只能是 low / medium / high / max。
    var reasoningEfforts: [String]? = nil
    /// off / low / medium / high / max。
    var defaultReasoningEffort: String? = nil
    /// 关思考兼容。
    var disableThinkingCompat: Bool? = nil
}

/// 某个模型生效后的能力和预算（对应 ModelProfileView）。
struct ModelProfile: Equatable {
    var provider: String
    var model: String
    /// 显示名，取自预设，没有就是模型名。
    var name: String
    var contextWindow: UInt64
    var windowSource: WindowOrigin
    /// 实际发出的 max_tokens。
    var maxOutputTokens: UInt32
    /// 预设给的输出上限（滑块上界）；不知道是 nil。
    var maxOutputLimit: UInt32? = nil
    /// 能不能收图片：附件入口按它置灰。
    var supportsVision: Bool
    var supportsReasoning: Bool
    /// 可选的思考挡位（low / medium / high / max，不含 off）；不支持思考时为空。
    var reasoningEfforts: [String]
    /// 默认挡位（off / low / medium / high / max）；不支持思考时是 off。
    var defaultReasoningEffort: String
    var disableThinkingCompat: Bool
    /// 每一步实际可用的上下文预算。
    var budgetTokens: UInt64
    /// 用户写过的覆写（编辑器回显用）；没写过是 nil。
    var customization: ModelCustomization? = nil

    /// 界面上那一排思考挡位：「关」加上模型支持的挡位；不支持思考时为空（不显示，selectModel 传 nil）。
    var effortChoices: [String] {
        guard supportsReasoning else { return [] }
        return ["off"] + reasoningEfforts.filter { $0 != "off" }
    }
}

/// 思考挡位的中文：off 关、low 低、medium 中、high 高、max 最高。
func reasoningEffortLabel(_ effort: String) -> String {
    switch effort {
    case "off": return "关"
    case "low": return "低"
    case "medium": return "中"
    case "high": return "高"
    case "max": return "最高"
    default: return effort
    }
}

// —— 回合：贴图、用量、来源 ——

/// 发消息时带的一张图（对应 ImageInput）。iOS 相册里的 HEIC 要先转成 JPEG。
struct ImageAttachment: Equatable {
    var data: Data
    /// image/png、image/jpeg、image/gif、image/webp；空串表示让引擎看文件头。
    var mime: String
}

/// 帧里存的一张原图（对应 FrameImage，按需取）。
struct StoredImage: Equatable {
    var mime: String
    var data: Data
}

/// 图片上限（同 soul-core session/images.rs）：最多 6 张、单张 4MB、合计 12MB，只收 png / jpeg / gif / webp。
enum ImageLimits {
    static let maxCount = 6
    static let maxBytes = 4 * 1024 * 1024
    static let maxTotalBytes = 12 * 1024 * 1024
    static let mimes: Set<String> = ["image/png", "image/jpeg", "image/gif", "image/webp"]

    /// image/jpg 当 image/jpeg；去空白、转小写。
    static func normalizedMime(_ raw: String) -> String {
        let m = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return m == "image/jpg" ? "image/jpeg" : m
    }

    /// 发之前在适配层先查一遍，超限就报一句说清楚的话（code = INVALID_IMAGE）。引擎还会再查文件头。
    static func check(_ images: [ImageAttachment]) throws {
        if images.count > maxCount {
            throw EngineError(message: "一次最多发 \(maxCount) 张图，这次选了 \(images.count) 张", code: EngineErrorCode.invalidImage)
        }
        var total = 0
        for (i, img) in images.enumerated() {
            let n = i + 1
            if img.data.isEmpty {
                throw EngineError(message: "第 \(n) 张图是空的", code: EngineErrorCode.invalidImage)
            }
            if img.data.count > maxBytes {
                throw EngineError(message: "第 \(n) 张图有 \(megabytes(img.data.count))，单张最多 4MB", code: EngineErrorCode.invalidImage)
            }
            total += img.data.count
            if total > maxTotalBytes {
                throw EngineError(message: "这几张图加起来超过 12MB 了，少选几张再发", code: EngineErrorCode.invalidImage)
            }
            let m = normalizedMime(img.mime)
            if !m.isEmpty && !mimes.contains(m) {
                throw EngineError(message: "第 \(n) 张是 \(img.mime)，只收 png / jpeg / gif / webp（HEIC 要先转成 JPEG）", code: EngineErrorCode.invalidImage)
            }
        }
    }

    private static func megabytes(_ n: Int) -> String {
        String(format: "%.1fMB", Double(n) / 1_048_576.0)
    }
}

/// 回合的用量（对应 UsageView），进行中的回合经 TurnUpdate.usage 推过来。
struct TurnUsage: Equatable {
    var promptTokens: UInt64
    var completionTokens: UInt64
    var cachedTokens: UInt64
    var reasoningTokens: UInt64
    var calls: UInt32
}

/// 回合是谁发起的（对应 TurnOrigin）。
enum TurnSource: Equatable {
    /// 用户发消息。
    case user
    /// 用户选了「续跑」。
    case resume
    /// 自主回合（心跳里的 S8）。
    case autonomy
}

/// 一个正在跑的回合（对应 TurnBrief）。
struct RunningTurn: Identifiable, Equatable {
    var turnId: String
    var sessionId: String
    var origin: TurnSource
    /// 引擎给的开始时间（RFC 3339 字符串）。
    var startedAt: String
    var id: String { turnId }
}

// —— 中断与续跑（G01，对应 InterruptedTurn / InterruptKind / InterruptAction）——

enum PendingTurnKind: Equatable {
    /// 回合中断（进程被杀之类）。
    case interrupted
    /// 请求发出后结果不明：要明确告诉用户「请求已发出、结果不明」。
    case unconfirmed
}

/// 用户对中断回合的选择。
enum ResolveAction: Equatable {
    /// 续跑：返回和 startTurn 同样形态的回合。
    case resume
    /// 放弃：返回 nil。
    case abandon
}

/// 一个待处理的中断回合。永不自动重发，只有用户选了「续跑」或「放弃」才动。
struct PendingTurn: Identifiable, Equatable {
    var sessionId: String
    /// 帧里不记回合 id，这里是「<会话>#<seq>」。
    var turnId: String
    var kind: PendingTurnKind
    var lastSeq: UInt64
    /// 毫秒时间戳。
    var at: UInt64
    /// 引擎给的说明。
    var detail: String
    /// 会话标题（适配层补的；没有标题是 nil）。
    var sessionTitle: String? = nil
    /// 被中断的那句用户原话，前 80 字（适配层从帧里找的；找不到是 nil）。
    var userPreview: String? = nil
    var id: String { turnId }
}

// —— 换气（G07，对应 ContextVitals / ContextLevel / CompactReport）——

enum ContextUsageLevel: Equatable {
    case ok, warn, alert, emergency
}

/// 会话的上下文水位（对应 ContextVitals）。刷新时机见 §1.10：回合结束后、选模型后、改覆写后、切会话时，不要轮询。
struct ContextUsage: Equatable {
    var sessionId: String
    var provider: String
    var model: String
    var estimatedTokens: UInt64
    var windowTokens: UInt64
    var windowSource: WindowOrigin
    var budgetTokens: UInt64
    /// estimatedTokens / windowTokens，上限 1.5。
    var usageRatio: Double
    var level: ContextUsageLevel
    var watermarkWarn: Double
    var watermarkAlert: Double
    var watermarkEmergency: Double
    var frameCount: UInt32
    /// 最近一个压缩检查点的 seq；没有是 nil。
    var lastCheckpointSeq: UInt64? = nil
    /// 估算用真实 usage 校准过。
    var calibrated: Bool
    /// 到了 Alert 档：「换气」按钮可点（低于 Alert 也允许手动换气，只是建议置灰）。
    var canCompact: Bool
}

/// 一次换气的结果（对应 CompactReport）。帧太少、没有安全切点不算错误：compacted = false 并写明原因。
struct CompactResult: Equatable {
    var compacted: Bool
    /// 写了：触发原因；没写：跳过原因（below-min-frames / no-safe-cut-point）。
    var reason: String
    var summarySeq: UInt64? = nil
    var coveredFromSeq: UInt64? = nil
    var coveredToSeq: UInt64? = nil
    var tailStartSeq: UInt64? = nil
    var compactedFrames: UInt32
    var keptTailFrames: UInt32
    var beforeTokens: UInt64
    var afterTokens: UInt64
    var savedTokens: UInt64
    /// 模型填写有没有被采用。
    var usedModel: Bool
    /// 想用模型但退回了规则版的原因（timeout、invalid-json、llm-unavailable……）。
    var degradeReason: String? = nil
}

// —— 账本写（G08，对应 LedgerDraft）——

/// 界面上写一条账本。从界面写的算本人操作，promise 的人签由引擎置位。
struct LedgerNote: Equatable {
    /// fact / gain / loss / promise / lead / shelved / persona / container。
    var entryType: String
    var text: String
    /// 引用写门牌原文，如「墨:12」（界面显示成「<账本名> 第 12 行」，交给引擎的永远是门牌）。
    var ledgerRef: String? = nil
    var feel: String? = nil
    /// 写入者：会话 id（s_…，引擎取这个会话的 actorUuid）或规范 UUID。
    var actor: String
    /// 受众；不填回落到最严的 self / direct。
    var audience: String? = nil
    var scene: String? = nil
}

// —— 收件箱（G10，对应 InboxItem / InboxStatus）——

enum InboxEntryStatus: Equatable {
    case pending, seen, replied, blocked
}

struct InboxEntry: Identifiable, Equatable {
    var id: String
    var at: String
    var tier: String
    var title: String
    var facts: String
    var why: String
    var status: InboxEntryStatus
    var auditDeadline: String? = nil
    var overdue: Bool
    /// pass / ask / unchecked / block。
    var charter: String? = nil
}

// —— 导出（G14，对应 ExportReport / SecretFinding）——

/// 扫到的一处密钥（只给位置和类型，不给原文）。
struct SecretHit: Equatable {
    var location: String
    var kind: String
}

/// 导出结果。扫到密钥时 blocked 非空、path 为 nil，一个字节都没写；
/// 否则 path 是缓存目录里那份 .tar，界面经分享 / 存到文件导出后删掉它。
struct ExportResult: Equatable {
    var path: String? = nil
    var files: UInt32
    var bytes: UInt64
    var excluded: [String]
    var blocked: [SecretHit]

    var isBlocked: Bool { !blocked.isEmpty }
    var fileURL: URL? { path.map { URL(fileURLWithPath: $0) } }
}

// —— 心跳与平台（O-02，对应 HeartbeatTrigger / HeartbeatOutcome / HeartbeatPolicy / PlatformStatus）——

/// 心跳的触发方式。界面上的按钮只用 manual；其余由 App 自己发（冷启动、回前台、系统周期任务）。
enum HeartbeatReason: Equatable {
    case coldStart
    case foreground
    case periodic
    case autonomyPeriodic
    case manual
}

struct HeartbeatStep: Equatable {
    var step: String
    /// ok / warn / error / pending / info（pending 表示跳过，不等于通过）。
    var status: String
    var ms: UInt64
    var note: String
}

struct AutonomyResult: Equatable {
    var acted: Bool
    var reason: String
    /// disabled / unknown / idle / autonomous。
    var phase: String
    var delivered: Bool
}

struct HeartbeatResult: Equatable {
    var runId: String? = nil
    var ran: Bool
    /// 没跑的原因。
    var skipped: String? = nil
    var resumed: Bool
    var steps: [HeartbeatStep]
    var autonomy: AutonomyResult? = nil
}

/// 周期心跳的排期参数（给系统周期任务用）。
struct HeartbeatPlan: Equatable {
    var periodicMinutes: UInt32
    var flexMinutes: UInt32
    var autonomyEnabled: Bool
    var autonomyPeriodicMinutes: UInt32
}

/// App 层探测到的平台事实（引擎自己看不到）。
struct PlatformFacts: Equatable {
    var notificationsGranted: Bool
    /// 安卓是「能挂前台服务保活回合」；iOS 没有对应物，填 false。
    var foregroundServiceOk: Bool
    /// 系统周期任务（iOS 是 BGTaskScheduler）已排期。
    var periodicScheduled: Bool
}

// —— 提示音与语音播报（V-13，§1.7a，对应 NotifySettings 一族）——

/// 提示的类别（对应 NotifyKind）。
enum CueKind: Equatable, CaseIterable {
    /// 需要你操作（ask_user、审批、回合停在半路）。
    case attention
    /// 任务完成。
    case done
}

/// 响什么（对应 SoundMode）。
enum NotifySound: Equatable, CaseIterable {
    /// 默认提示音。
    case chime
    /// 把「播报文字」念出来。
    case tts
}

/// 语音引擎（对应 TtsEngine）。
enum VoiceEngine: Equatable, CaseIterable {
    /// 系统语音（AVSpeechSynthesizer），由 App 自己念，不经过引擎。
    case local
    /// BreezeBlue（ElevenLabs 兼容）。
    case breezeblue
    /// 在线 / 自建接口（五种协议模板）。
    case api
}

/// 在线语音接口的协议（对应 TtsApiProvider）。
enum VoiceApiKind: Equatable, CaseIterable {
    case openai, fish, cosyvoice, gptsovits, doubao
}

/// 在线语音的音频格式（对应 TtsAudioFormat）。
enum VoiceFormat: Equatable, CaseIterable {
    case wav, mp3, auto
}

/// 一类提示的设置（对应 NotifyEventSettings）。
struct NotifyEventPrefs: Equatable {
    var enabled: Bool
    /// 回合至少跑了这么多秒才提示（0...86400）。ask_user / 审批不看这一项。
    var minTurnSec: UInt32
    var mode: NotifySound
    /// mode = tts 时念的文字（最多 500 字，tts 时不能空）。
    var text: String
}

/// 系统语音（对应 LocalTtsSettings）。
struct LocalVoicePrefs: Equatable {
    /// 语音名；空 = 系统默认。
    var voice: String
    /// 语速 -10...10（0 = 正常）。
    var rate: Int32
    /// 0...100。
    var volume: UInt32
}

/// BreezeBlue（对应 BreezeBlueSettings）。
struct BreezeBluePrefs: Equatable {
    var baseUrl: String
    var voiceId: String
    var voiceIdEn: String
    var voiceIdJa: String
    /// 0...1。
    var stability: Float
    /// 0...1。
    var similarityBoost: Float
    var cleanMarkdown: Bool
}

/// 在线语音接口（对应 ApiTtsSettings）。
struct VoiceApiPrefs: Equatable {
    var provider: VoiceApiKind
    var baseUrl: String
    var model: String
    var voice: String
    var format: VoiceFormat
}

/// 语音播报（对应 TtsSettings）。
struct VoicePrefs: Equatable {
    var engine: VoiceEngine
    var local: LocalVoicePrefs
    var breezeblue: BreezeBluePrefs
    var api: VoiceApiPrefs
}

/// 提示音设置（对应 NotifySettings）。整份读、整份存；有一项不合规引擎报 Invalid，field 是点分字段名（如 tts.api.baseUrl）。
struct NotifyPrefs: Equatable {
    /// 总开关。
    var enabled: Bool
    /// 0...100。
    var volume: UInt32
    /// 同一类提示在这么多秒内只响一次（0...3600）。
    var cooldownSec: UInt32
    var attention: NotifyEventPrefs
    var done: NotifyEventPrefs
    /// 自主回合做完也提示（默认关）。
    var includeAutonomy: Bool
    var tts: VoicePrefs

    /// 默认值（同引擎 / 电脑端）：音量 70、冷却 3 秒、需要操作 ≥3 秒、完成 ≥5 秒、默认提示音、系统语音。
    static let defaults = NotifyPrefs(
        enabled: true,
        volume: 70,
        cooldownSec: 3,
        attention: NotifyEventPrefs(enabled: true, minTurnSec: 3, mode: .chime, text: "需要你来处理一下"),
        done: NotifyEventPrefs(enabled: true, minTurnSec: 5, mode: .chime, text: "任务完成了"),
        includeAutonomy: false,
        tts: VoicePrefs(
            engine: .local,
            local: LocalVoicePrefs(voice: "", rate: 0, volume: 100),
            breezeblue: BreezeBluePrefs(baseUrl: "", voiceId: "", voiceIdEn: "", voiceIdJa: "", stability: 0.5, similarityBoost: 0.78, cleanMarkdown: true),
            api: VoiceApiPrefs(provider: .openai, baseUrl: "", model: "tts-1", voice: "alloy", format: .wav)
        )
    )
}

/// 在线语音的一键模板（对应 TtsApiPreset）。
struct VoicePreset: Identifiable, Equatable {
    var provider: VoiceApiKind
    var name: String
    var baseUrl: String
    var model: String
    var voice: String
    var format: VoiceFormat
    var note: String
    var id: String { name }
}

/// 语音密钥状态和模板（对应 NotifyStatus）。密钥不回显明文。
struct NotifyKeys: Equatable {
    var apiHasKey: Bool
    var breezeblueHasKey: Bool
    /// 存过但解不开：显示「需要重新输入」，不是「没有密钥」。
    var apiKeyNeedsReentry: Bool
    var breezeblueKeyNeedsReentry: Bool
    var presets: [VoicePreset]
}

/// 一条要播放的提示（对应 NotifyCue）。speak 为 nil 就放默认提示音（notifyChimeWav(kind)）；
/// 有文字就按 engine 念：local 由 App 用系统语音念，其余调 notifySynthesize 拿音频。合成失败一律退回默认提示音。
struct SoundCue: Equatable {
    var kind: CueKind
    /// 通知标题（最多 60 字）。
    var title: String
    /// 通知正文（最多 160 字）。
    var text: String
    var speak: String? = nil
    var engine: VoiceEngine
    /// 0...100。
    var volume: UInt32
    /// 设置页的「测试」。
    var test: Bool
}

// —— 引擎事件（G02 / G13，对应 EngineEvents 回调）——

/// 只读的范围（对应 ReadOnlyLevel）。
enum ReadOnlyScope: Equatable {
    /// 只拒绝写账本（存储不足、账本校验失败）。
    case ledgerOnly
    /// 整体只读（拿不到单写锁）。
    case whole
}

/// 只读告警（对应 ReadOnlyState）。nil 表示可写。
struct ReadOnlyInfo: Equatable {
    var scope: ReadOnlyScope
    var code: String
    var reason: String
}

/// 需要用户注意的事（对应 AttentionKind）。
enum AttentionType: Equatable {
    /// 灵魂在等你回答（ask_user）。
    case askUser
    /// 有一个操作需要你批准。
    case approval
    /// 收件箱里有条目过期没处理。
    case inboxOverdue
}

/// 一条「需要用户处理」的事（对应 AttentionItem）。
struct AttentionEvent: Identifiable, Equatable {
    var type: AttentionType
    var sessionId: String? = nil
    var turnId: String? = nil
    var title: String
    /// 预览文字（提问原文、审批的工具和参数预览）。
    var preview: String
    /// 只用于 SwiftUI 列表 / 去重，每条事件各不相同。
    var id: String = UUID().uuidString
}

/// 一个回合结束了（任何回合：用户发的、续跑的、自主的都发）。
struct TurnEndedEvent: Equatable {
    var turnId: String
    var sessionId: String
    var outcome: TurnEnd
    var origin: TurnSource
    /// 从回合开始到结束的秒数（适配层自己计时；不知道开始时间时是 0）。
    var durationSec: Double
    /// 走了几步；不知道是 0。
    var steps: UInt32
}

/// 体检报告的摘要（对应 DoctorReport）。
struct DoctorDigest: Equatable {
    var at: String
    /// ok / warn / error / pending / info。
    var overall: String
    var ok: UInt32
    var warn: UInt32
    var error: UInt32
    var pending: UInt32
    var info: UInt32
    var ms: UInt64
}
