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
/// 上一轮请求的上下文统计（FFI 17 ContextStats 里界面要用的部分）：六槽 token、缓存、前缀缓存断开的原因。
/// 三段式肺活量（U-01）和六槽透视（U-23）用；拿不到的项是 nil。
struct ContextSlots: Equatable {
    var persona: UInt64?
    var manual: UInt64?
    var index: UInt64?
    var tools: UInt64?
    var body: UInt64?
    var tail: UInt64?
    var cacheHitRatio: Double?
    var cacheReadTokens: UInt64?
    var cacheWriteTokens: UInt64?
    /// model-switch / tools-changed / compact / … ；nil 表示没断开。
    var breakReason: String?
    /// FFI 19（§1.19 C）：前缀缓存锁死到第几条消息；步级遮蔽；行为监督。
    var prefixCacheBoundary: UInt32? = nil
    var stepMaskedResults: UInt32 = 0
    var stepMaskSavedTokens: UInt64 = 0
    var watchdog: WatchdogInfo? = nil

    /// 固定前缀：人格 + 手册 + 索引 + 工具（能吃到前缀缓存的部分）。
    var prefixTokens: UInt64 { (persona ?? 0) + (manual ?? 0) + (index ?? 0) + (tools ?? 0) }
    /// 六槽里至少有一项有数。
    var hasSlots: Bool { prefixTokens + (body ?? 0) + (tail ?? 0) > 0 }
}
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
    /// 包里 manifest.json 的 sha256（小写十六进制，FFI 17）；被拦下时为空串。界面可以显示前 12 位方便对照。
    var manifestSha256: String = ""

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

// ============================================================================
// FFI 17（UI-CONTRACT §1.17）：检索与门牌、回合控制、主动想起、用量与价格、导出与还原、
// 账本统计、体检与六层、自主。命名照样避开 SoulCore 生成的类型名（EchoQuery、HuanqiSettings、UsageOverview……）。
// ============================================================================

extension EngineErrorCode {
    /// 旧引擎已经关掉（重启引擎之后还拿着旧对象在调）：整页按 EngineBus.generation 重载即可。
    static let engineClosed = "ENGINE_CLOSED"
    /// 门牌格式不对，或者 file: 指向书房以外（echoOpen，field = ptr）。
    static let ptrInvalid = "PTR_INVALID"
    /// 引擎正在重启，又点了一次重启（适配层自己的码）。
    static let restarting = "ENGINE_RESTARTING"
}

/// 回合步数（§1.17 B）。
enum StepLimits {
    /// 0 = 不封顶（内核仍有 500 步的安全上限），同电脑端「∞ 无限」。
    static let unlimited: UInt32 = 0
    /// 安全上限：本回合步数、continueTurn、换气设置的 maxSteps 都不能超过它（超了报 Invalid，field = maxSteps）。
    static let safetyCap: UInt32 = 500
    /// 「继续执行（+80 步）」不填步数时的默认值。
    static let continueDefault: UInt32 = 80
}

/// 会话单独用的模型（对应 ModelSelection；setSessionModel / sessionModel / SessionItem.model）。
struct ModelChoice: Equatable {
    var provider: String
    var model: String
    /// off / low / medium / high / max；nil = 不发思考参数。
    var reasoningEffort: String? = nil
}

// —— A. 检索与门牌（对应 EchoQuery / EchoResult / EchoHit / EchoOpened / EchoSegment）——

/// 检索面（对应 EchoSurface）。
enum EchoScope: Equatable, CaseIterable {
    /// 会话帧，门牌 v4log:<会话>#seq=<n>。
    case sessions
    /// 账本，门牌 墨:<行>。
    case ledger
    /// 书房（soul/ 下的 .md），门牌 file:soul/<路径>:<行>。
    case docs
}

/// 多个词怎么算命中（对应 SearchMode）。
enum EchoMatch: Equatable {
    /// 整串命中，或者每个词都命中（契约默认）。
    case allTerms
    /// 部分命中也算（命中词的比例 ≥ 0.34）。
    case anyTerm
}

/// 检索条件（对应 EchoQuery）。默认值同契约；mode 在绑定里没有默认值，适配层总会显式传。
struct EchoSearchRequest: Equatable {
    /// 查询串（大小写不敏感）。去掉首尾空白后为空报 Invalid(field = query)。
    var query: String
    /// 只搜这些面；空 = 全部。给了 sessionId 时只搜那一个会话，这一项不起作用。
    var surfaces: [EchoScope] = []
    /// 只搜这个会话（活动区、归档区都行）；不存在报 NotFound。
    var sessionId: String? = nil
    var mode: EchoMatch = .allTerms
    /// RFC 3339（带偏移或 Z），或纯日期 YYYY-MM-DD（since 取当天本地 0 点、until 取当天本地 24 点不含）。
    /// 解析不了报 Invalid，field 是 since / until。书房没有时间，不受过滤。
    var since: String? = nil
    var until: String? = nil
    /// 按帧类型或账本类型过滤（user、assistant、fact……）；空 = 全部。
    var kinds: [String] = []
    /// 1–200，超出按边界算。
    var limit: UInt32 = 50
    /// 也查还没进索引的最新几帧。
    var fresh: Bool = true
    /// 每条命中带上白盒归因（FFI 19 §1.19 B）。
    var explain: Bool = false
    /// 也查注入面 / 二手转录（FFI 20 §1.20 C），默认不查。
    var includeInjected: Bool = false
    var includeTranscripts: Bool = false
}

/// 一条命中（对应 EchoHit）。
struct EchoSearchHit: Identifiable, Equatable {
    /// 门牌原文，点开用 echoOpen(pointer:context:)。
    var ptr: String
    var surface: EchoScope
    /// 会话帧命中才有。
    var sessionId: String? = nil
    var sessionTitle: String? = nil
    var seq: UInt64? = nil
    /// 账本命中才有（行号）。
    var row: UInt64? = nil
    /// 帧类型、账本类型；书房是 doc。
    var kind: String
    /// 本地时区 ISO 8601（毫秒、带偏移）；书房为 nil。
    var t: String? = nil
    /// 命中处前后截出来，不超过 300 字，换行已压成空格。
    var snippet: String
    var score: Double
    /// 会话在归档区。
    var archived: Bool
    /// 记忆同步进来的账本行：「来自 <电脑名>」。
    var origin: String? = nil
    /// 白盒归因（FFI 19，请求带 explain 时才有）。
    var explain: EchoWhy? = nil
    /// 内容面（FFI 20）：dialogue / injection / secondhand_transcript。
    var contentClass: String = "dialogue"
    var id: String { ptr }
}

/// 检索结果（对应 EchoResult）。hits 按分数降序、时间升序。
struct EchoSearchResult: Equatable {
    var hits: [EchoSearchHit]
    /// 索引里的检索单元总数。
    var indexedUnits: UInt64
    /// 索引最后一次提交的时间；还没建过索引为 nil。
    var indexUpdatedAt: String? = nil
    /// 查询里解析出的时间窗（FFI 19）。
    var temporal: EchoWindow? = nil
    /// CRAG 裁决（correct / ambiguous / incorrect）和原因；这一版内核恒为 nil。
    var verdict: String? = nil
    var verdictReason: String? = nil
}

/// 门牌打开的是哪一类原文（对应 EchoOpenKind）。
enum EchoPassageKind: Equatable {
    case frames, ledger, file
}

/// 原文里的一段：一帧、一行账本或一行文件（对应 EchoSegment）。
struct EchoPassageSegment: Identifiable, Equatable {
    /// 这一段自己的门牌。
    var ptr: String
    /// 给人看的标签，如「#12 · user」「墨:34 · fact · <时间>」「第 34 行」。
    var label: String
    var text: String
    /// 是门牌本身指的那一段（不是前后文），界面高亮。
    var focus: Bool
    var id: String { ptr }
}

/// 打开一个门牌得到的原文和前后文（对应 EchoOpened）。
struct EchoPassage: Equatable {
    /// 规范化后的门牌。
    var ptr: String
    var kind: EchoPassageKind
    /// 会话 id、账本行号或文件相对路径。
    var source: String
    /// 会话在归档区。
    var archived: Bool
    var segments: [EchoPassageSegment]
    /// 有段落被截断（单段 12000 字、前后文 1500 字、合计 40000 字），或者范围超过 50 帧被截短。
    var truncated: Bool
}

// —— C. 主动想起（对应 TurnObserver.onMemoryRecall 的 MemoryRecall）——

/// 主动想起放进这一轮包尾的一条旧记忆（每个用户回合至多一条，只在第 1 步；自主回合不推）。
/// 线索不落帧：回合结束重读历史后引擎里就没有了，所以 EngineBus.recalls 按会话留着，界面自己决定显示到什么时候。
struct RecallHint: Identifiable, Equatable {
    /// 推这条线索的回合。
    var turnId: String
    /// 这个回合所在的会话（线索显示在这个会话的对话页里）。
    var turnSessionId: String
    /// 门牌原文（墨:3、v4log:<会话>#seq=<n>、file:soul/<路径>:<行>），点开用 echoOpen(pointer:context:)。
    var ptr: String
    /// 命中处前后截出来，不超过 200 字。
    var snippet: String
    var score: Double
    var surface: EchoScope
    /// 记忆同步进来的账本行：「来自 <电脑名>」。
    var origin: String? = nil
    /// 命中会话帧时：那条旧记忆所在的会话 id 和标题（可能是别的会话）。
    var sessionId: String? = nil
    var sessionTitle: String? = nil
    /// 那一条的时间（本地时区 RFC 3339）；书房条目为 nil。
    var t: String? = nil
    var id: String { "\(turnId)|\(ptr)" }
}

// —— B. 换气设置（对应 HuanqiSettings，§1.12、§1.17 B）——

/// 换气设置。整包读、整包存；有一项越界引擎报 Invalid（field 是字段名，如 maxSteps、recallMinScore），一项都不改。
struct HuanqiPrefs: Equatable {
    /// 回合内水位到了就自动压缩。
    var autoCompact: Bool
    /// 水位线（0.10–1.50；alert 比 warn、emergency 比 alert 至少大 0.05）。
    var watermarkWarn: Double
    var watermarkAlert: Double
    var watermarkEmergency: Double
    /// 回合内自动压缩的水位（0.30–0.98）。
    var compactWatermark: Double
    /// 压缩比例（0.20–0.85）。
    var compactRatio: Double
    /// 压缩时保留的尾部帧数（2–60）。
    var keepTailFrames: UInt32
    /// 每步上下文预算上限：0 = 只按模型窗口算，否则 2000–1000000。
    var contextMaxTokens: UInt64
    /// 回合折叠。
    var turnFold: Bool
    /// 过程熔断（推理原地复读时中断）。
    var processGuard: Bool
    /// 单回合步数上限（120；0–500，0 = 不封顶，安全上限 500）。
    var maxSteps: UInt32 = 120
    /// 同参重复几次提醒（4；2–50），再多 2 次熔断。
    var loopRepeatLimit: UInt32 = 4
    /// 只读工具同批并发。
    var parallelReadOnly: Bool = true
    /// 每步预算占窗口的比例（0.80；0.40–0.95）。
    var budgetRatio: Double = 0.8
    /// 回合内自动压缩时让模型提炼检查点。
    var checkpointModelFill: Bool = true
    /// 检查点保留陪伴 / 情绪事件（这些事件会随对话发给模型服务，界面要写明）。
    var checkpointKeepRelational: Bool = true
    /// 换气停滞检测：一步只有推理没有正文、或推理在复述上一步，算一次停滞。
    var stallDetect: Bool = true
    /// 连续停滞几次中断回合（3；1–50）。
    var stallThreshold: UInt32 = 3
    /// 推理复述上一步的包含度阈值（0.85；0.50–0.99）。
    var containmentMin: Double = 0.85
    /// 主动想起（默认开）。
    var recallEnabled: Bool = true
    /// 最好的一条分数够这个才放进包尾（0.60；0.34–1.0）。
    var recallMinScore: Double = 0.6
    /// 话题连续停留几轮才放（2；1–10）。
    var recallDwellTurns: UInt32 = 2
    /// 同一条放过以后几轮内不再放（4；0–50）。
    var recallCooldownTurns: UInt32 = 4
    /// 行为监督（H-01，FFI 19 §1.19 C）：反复出错或没有进展时提醒模型换做法；阈值用内核默认。默认开。
    var watchdogEnabled: Bool = true

    /// 默认值（同内核 LoopConfig::default 和电脑端 config.mjs）。
    static let defaults = HuanqiPrefs(
        autoCompact: true,
        watermarkWarn: 0.45,
        watermarkAlert: 0.60,
        watermarkEmergency: 0.80,
        compactWatermark: 0.72,
        compactRatio: 0.5,
        keepTailFrames: 12,
        contextMaxTokens: 40_000,
        turnFold: true,
        processGuard: true
    )
}

// —— D. 用量与价格（对应 UsageRange / UsageOverview / RequestQuery / RequestEvent / ModelPrice / SpendSummary）——

/// 汇总按什么分组（对应 UsageGroup）。
enum UsageGrouping: Equatable, CaseIterable {
    /// key、label 都是 YYYY-MM-DD，行按日期从早到晚。
    case day
    /// key 是「<供应商 id>/<模型>」（按第一个 / 拆），label 是模型名。
    case model
    /// key 是供应商 id，label 是显示名。
    case provider
    /// key 是会话 id，label 是标题（没有标题用 id 前 8 位）。
    case session
    /// key 是 user / resume / autonomy，label 是「对话 / 续跑 / 自主」。
    case origin
}

/// 汇总范围（对应 UsageRange）。since / until 是本地日期 YYYY-MM-DD，闭区间，nil 表示不限；
/// 格式不对、until 早于 since 报 Invalid（field 是 since / until）。
struct UsageWindow: Equatable {
    var since: String? = nil
    var until: String? = nil
    var groupBy: UsageGrouping = .day
}

/// 一组请求的合计（对应 UsageTotals）。
struct UsageSum: Equatable {
    var requests: UInt64
    /// 失败的请求数（含半路取消）。
    var failures: UInt64
    /// 含缓存的有效输入。
    var promptTokens: UInt64
    var completionTokens: UInt64
    /// 缓存命中。
    var cachedTokens: UInt64
    var cacheWriteTokens: UInt64
    var reasoningTokens: UInt64
    /// 有价目的请求的花费合计；混了币种、或者有用量的请求全都没有价目时为 nil；一条有用量的都没有为 0。
    var cost: Double? = nil

    static let zero = UsageSum(requests: 0, failures: 0, promptTokens: 0, completionTokens: 0, cachedTokens: 0, cacheWriteTokens: 0, reasoningTokens: 0, cost: 0)
}

/// 汇总里的一行（对应 UsageRow）。key / label 的写法见 UsageGrouping。
struct UsageLine: Identifiable, Equatable {
    var key: String
    var label: String
    var totals: UsageSum
    var id: String { key }
}

/// 用量汇总（对应 UsageOverview）。
struct UsageReport: Equatable {
    var totals: UsageSum
    /// 按天的从早到晚；其余按请求数从多到少。
    var rows: [UsageLine]
    /// 有价请求都是同一币种时给出（CNY / USD）；混了币种或没有价目时为 nil。
    var currency: String? = nil
    /// 有用量但没有价目的请求数（界面引导用户去「模型价格」从用过的模型添加）。
    var unpricedRequests: UInt64
}

/// 最近请求明细的查询条件（对应 RequestQuery）。
struct RequestFilter: Equatable {
    /// 1–500。
    var limit: UInt32 = 100
    var sessionId: String? = nil
    var failedOnly: Bool = false
    /// 严格早于这个时刻（RFC 3339 带偏移）：翻页时传上一页最后一条的 t。格式不对报 Invalid(field = before)。
    var before: String? = nil
}

/// 一次模型请求（对应 RequestEvent）。不含提示词和回复正文。
struct RequestLog: Identifiable, Equatable {
    /// 请求发出的时刻，本地 RFC 3339，精确到毫秒。
    var t: String
    var sessionId: String
    /// 不属于任何回合的请求（手动换气的模型填写）为空串。
    var turnId: String
    var origin: TurnSource
    var provider: String
    var model: String
    var promptTokens: UInt64
    var completionTokens: UInt64
    var cachedTokens: UInt64
    var cacheWriteTokens: UInt64
    var reasoningTokens: UInt64
    var latencyMs: UInt64
    var ok: Bool
    /// 失败时的错误码：HTTP_429、UNCONFIRMED、CANCELLED……
    var errorCode: String? = nil
    /// 按当前价目算的花费（这条价目的币种）；没有价目或没有用量时为 nil。
    var cost: Double? = nil
    var id: String { "\(t)|\(sessionId)|\(turnId)|\(provider)/\(model)|\(latencyMs)" }
}

/// 价目来源（对应 PriceSource）。
enum PriceOrigin: Equatable {
    /// 内置价目（目前是空表，同电脑端 pricing.mjs，不编造价格）。
    case preset
    /// 用户自定义的。
    case user
}

/// 一条价目，单价都是每百万 token（对应 ModelPrice）。
struct PriceEntry: Identifiable, Equatable {
    var provider: String
    /// 末尾可以带 * 表示前缀匹配。
    var model: String
    /// CNY / USD。
    var currency: String
    var inputPerM: Double
    var outputPerM: Double
    /// 缓存命中的单价；nil 按 inputPerM。
    var cachedInputPerM: Double? = nil
    /// 缓存写入的单价；nil 按 inputPerM。
    var cacheWritePerM: Double? = nil
    /// setPricing 时忽略。
    var source: PriceOrigin = .user
    var id: String { "\(provider)/\(model)" }
}

/// 今天、本月的用量和花费（对应 SpendSummary）。
struct SpendReport: Equatable {
    var today: UsageSum
    /// 本月 1 号到今天。
    var month: UsageSum
    /// 本月有价请求都是同一币种时给出；否则 nil。
    var currency: String? = nil
}

// —— E. 导出与还原（对应 BundleKind / ArkVerifyReport / ArkRestoreReport）——

/// 待还原文件的种类（只按内容认，不看扩展名）。
enum ArkFileKind: Equatable {
    /// 本 App 导出的包（.tar）。还原要重启引擎。
    case mobileExport
    /// 电脑端方舟里的 mo-ledger.jsonl。当场并进账本，不用重启。
    case desktopLedgerJsonl
    /// 认不出来。
    case unknown
}

/// 只读检查一个待还原文件的结果（对应 ArkVerifyReport）。一个字节都不写。
struct ArkCheck: Equatable {
    var kind: ArkFileKind
    /// 能不能还原：认得出、没有问题、没扫到密钥、清单（有的话）对得上。
    var ok: Bool
    /// 导出包清单里的标签。
    var label: String? = nil
    /// 导出包清单里的导出时间（RFC 3339）。
    var createdAt: String? = nil
    /// 导出包：数据文件数（不含清单）；方舟 jsonl：1。
    var files: UInt32
    var bytes: UInt64
    /// 导出包：账本行数；方舟 jsonl：能导入的行数。
    var ledgerRows: UInt64
    /// 导出包里的会话数（含归档）。
    var sessions: UInt32
    /// 清单逐个文件核对的结果；没有清单（老包、方舟 jsonl）为 nil。
    var manifestOk: Bool? = nil
    var problems: [String]
    /// 扫到的疑似密钥（只有位置和种类）；非空就不准还原。
    var blocked: [SecretHit]

    /// 认得出来、校验也过了，才给还原按钮（同安卓 ArkRestore.restorable）。
    var restorable: Bool { kind != .unknown && ok }
}

/// 还原的结果（对应 ArkRestoreReport）。problems 非空表示什么都没写。
struct ArkRestoreResult: Equatable {
    var kind: ArkFileKind
    var dryRun: Bool
    /// 方舟 jsonl：并进账本的行数（预演时是「会导入多少」；同一个文件第二次为 0）。导出包恒为 0（账本整个换掉），看 restoredFiles。
    var importedRows: UInt64
    /// 方舟 jsonl：导入器跳过的行。
    var skippedRows: UInt64
    /// 导出包：解到暂存区的文件数（预演时是「会还原多少」）。
    var restoredFiles: UInt32
    /// 导出包暂存好了：要调 AppModel.restartEngine() 关掉引擎再打开才换上。
    var restartRequired: Bool
    /// 换上时原来的数据挪去的目录；只有暂存好了才有。不会自动清理，界面可以提示用户确认没问题后删掉。
    var backupPath: String? = nil
    var problems: [String]
}

// —— F. 账本统计（对应 LedgerStats / TypeCount）——

struct LedgerTypeCount: Identifiable, Equatable {
    var entryType: String
    var count: UInt64
    var id: String { entryType }
}

/// 账本统计和未结事项（对应 LedgerStats）。「未结」照电脑端砚台：每一条 promise、shelved 都算。
struct LedgerSummary: Equatable {
    var total: UInt64
    var local: UInt64
    var imported: UInt64
    /// 八种类型都列出，没有的记 0。
    var byType: [LedgerTypeCount]
    var firstT: String? = nil
    var lastT: String? = nil
    var openPromises: UInt32
    var openShelved: UInt32
    /// 放了 7 天以上还没结的 promise 和 shelved。
    var staleOpen: UInt32
    var currentLeadRow: UInt64? = nil
}

// —— G09. 体检、诊断、六层（对应 DoctorMode / DoctorReport / CheckItem / Diagnosis / DiagKind / DiagFinding / LayerStatus）——

/// 体检深度（对应 DoctorMode）。
enum DoctorDepth: Equatable {
    /// 快检。
    case fast
    /// 深检（多几项抽样回取，慢一些）。
    case deep
}

/// 体检的一项（对应 CheckItem）。
struct DoctorCheck: Identifiable, Equatable {
    /// 体检项 id（如 mo、index、heartbeat），诊断和六层都用它。
    var id: String
    var label: String
    /// ok / warn / error / pending / info（pending 是跳过，不等于通过）。
    var status: String
    var detail: String
    var evidence: [String]
    /// 只在深检里跑的项。
    var deep: Bool
}

/// 一次完整的体检报告（对应 DoctorReport）。EngineBus.lastDoctor 只是它的摘要。
struct DoctorSheet: Equatable {
    var at: String
    var mode: DoctorDepth
    /// ok / warn / error / pending / info。
    var overall: String
    var ok: UInt32
    var warn: UInt32
    var error: UInt32
    var pending: UInt32
    var info: UInt32
    var ms: UInt64
    var checks: [DoctorCheck]

    var digest: DoctorDigest {
        DoctorDigest(at: at, overall: overall, ok: ok, warn: warn, error: error, pending: pending, info: info, ms: ms)
    }
}

/// 一项体检的诊断说明（对应 Diagnosis）：点 warn / error 的项时给人看。
struct CheckDiagnosis: Identifiable, Equatable {
    var checkId: String
    /// 说了什么。
    var says: String
    /// 意味着什么。
    var means: String
    /// 在哪里（数据根下的相对位置）。
    var locations: [String]
    /// 怎么修。
    var fix: String
    /// 去看哪里。
    var lookAt: String
    var id: String { checkId }
}

/// 会话诊断的候选类型（对应 DiagKind）。
enum DiagnoseKind: Equatable, CaseIterable {
    /// 绕圈：同一个工具调用连续失败 ≥ 3 次，中间没换办法。
    case spin
    /// 空转：连续 ≥ 4 条几乎没有内容的助手输出。
    case empty
    /// 重复：同一大段文字（≥ 400 字）出现 ≥ 3 次（绑定里叫 repeat）。
    case repeated
    /// 重影：同一个 seq 被写了多次（存储层的疤）。
    case dup

    var label: String {
        switch self {
        case .spin: return "绕圈"
        case .empty: return "空转"
        case .repeated: return "重复"
        case .dup: return "重影"
        }
    }
}

/// 一条会话诊断候选（对应 DiagFinding）：「值得看一眼的段落」，不是判决。
struct SessionFinding: Identifiable, Equatable {
    var sessionId: String
    var kind: DiagnoseKind
    var fromSeq: UInt64
    var toSeq: UInt64
    /// 范围门牌 v4log:<会话>#seq=<起>-<止>，用 echoOpen 打开。
    var ptr: String
    /// 为什么可疑（中文一句话）。
    var summary: String
    /// 影响大小，排序用。
    var score: Double
    /// 涉及几次：绕圈 / 空转 / 重复的条数，重影多写的帧数。
    var count: UInt32
    /// 样本：绕圈是调用指纹，重复是文本指纹（截短）；别的类型为 nil。
    var sample: String? = nil
    /// 只有重影有：最近 30 分钟内还在发生。别的类型为 nil。
    var alive: Bool? = nil
    var id: String { "\(sessionId)|\(ptr)|\(kind.label)" }
}

/// 六层的一层（对应 LayerStatus）。
struct LayerHealth: Identifiable, Equatable {
    /// echo / vital / capability / archive / ops / event。
    var id: String
    /// 如「Ⅰ ECHO · 生命核心」。
    var name: String
    /// ok / warn / error / pending / info：取自最近一次体检；没体检过是 pending。
    var health: String
    /// 这一层管的稀缺资源，加上最近一次体检的各状态计数。
    var summary: String
    /// 对应的体检项 id。
    var checks: [String]
    /// 唯一权威源（数据根下的路径模式）；能力层为空。
    var authority: [String]
}

// —— G11. 自主（对应 AutonomySettings / QuietHours / AutonomyStatus）——

/// 安静时段（对应 QuietHours）：小时 0–23，可以跨午夜（如 23 → 7）。
struct QuietWindow: Equatable {
    var start: UInt8
    var end: UInt8
}

/// 自主设置（对应 AutonomySettings）。改完后要重排系统周期任务（HeartbeatScheduler.shared.schedule()）。
struct AutonomyPrefs: Equatable {
    var enabled: Bool
    /// 你静默多久之后才会主动找你（1–1440 分钟，引擎会夹到范围内）。
    var idleThresholdMinutes: UInt32
    /// 打开后先等多久（0–1440 分钟）。
    var warmupMinutes: UInt32
    /// 每天最多几次（1–96）。
    var maxRunsPerDay: UInt32
    /// 安静时段；nil = 不设。小时超出 0–23 报 Invalid(field = quietHours)。
    var quietHours: QuietWindow? = nil
    /// 目标会话；nil = 最近活动的会话。会话不存在报 NotFound。
    var targetSession: String? = nil
}

/// 现在会不会主动找你、为什么（对应 AutonomyStatus）。
struct AutonomyState: Equatable {
    var enabled: Bool
    /// 判定码：READY、DISABLED、NO_CHANNEL、NO_TARGET、NO_ACTIVITY、USER_PRESENT、WARMUP、BUDGET_EXHAUSTED、
    /// QUIET_HOURS、BACKOFF、READ_ONLY、TARGET_BUSY。认不出的码照原样显示 reason。
    var decision: String
    /// 给人看的一句话。
    var reason: String
    var runsToday: UInt32
    var dailyBudget: UInt32
    var lastAttemptAt: String? = nil
    var lastSuccessAt: String? = nil
    var targetSession: String? = nil
}

// —— 远程灵魂（FFI 18，UI-CONTRACT §1.18）——
// App 作 ACP 客户端，经 WebSocket 连电脑上的 soul，手机只当界面。下面都是 App 自己的类型，
// 名字故意和绑定（RemoteStatus、RemoteItem 等）错开：同一个模块里重名会把绑定的类型遮住。

/// 连接状态（对应 RemoteState）。
enum RemoteLinkState: Equatable {
    case disconnected
    case connecting
    case connected
    case reconnecting
    /// 切到后台断开了，回前台会自动重连。
    case paused
}

/// 当前地址的保护等级（对应 RemoteProtection）：界面要常驻标清楚。
enum RemoteProtectionLevel: Equatable {
    /// ws://，只限局域网，明文。
    case plaintext
    /// wss://，公共证书。
    case publicCa
    /// wss://，已钉证书。
    case pinned
}

/// 连接状态（对应 RemoteStatus）。
struct RemoteLinkStatus: Equatable {
    var state: RemoteLinkState
    /// 最近一次成功连上的地址。
    var url: String? = nil
    /// ws:// 为 true。
    var plaintext: Bool = false
    var protection: RemoteProtectionLevel? = nil
    var agentName: String? = nil
    var agentVersion: String? = nil
    /// 本进程里最近一次连上的时间。
    var lastOkAt: String? = nil
    /// 最近一次断开或失败的原因（§1.18 G 的码）；连上后清空。
    var errorCode: String? = nil
    var errorDetail: String? = nil
    /// Reconnecting 时，下一次重试还要等多久。
    var retryInMs: UInt64? = nil
    /// 「当前会话」：重连后引擎恢复的就是它。
    var currentSessionId: String? = nil
}

/// 对方声明的自家扩展（对应 RemoteExt）。为空表示第三方 agent 或旧版电脑端。
struct RemoteAgentExt: Equatable {
    var version: UInt32
    var methods: [String]
    var notifications: [String]
}

/// 握手结果（对应 RemoteInfo）。
struct RemoteAgentInfo: Equatable {
    var agentName: String
    var agentTitle: String?
    var agentVersion: String
    var protocolVersion: UInt16
    var loadSession: Bool
    var listSessions: Bool
    var resume: Bool
    var images: Bool
    var ext: RemoteAgentExt?
}

/// 鉴权（对应 RemoteAuth）：凭证只放在 WebSocket 升级请求的一个头里，这里不含凭证本身。
struct RemoteAuthSpec: Equatable {
    var header: String = "Authorization"
    var prefix: String = "Bearer "
    /// device-token / acp-token / none（none 只给 debug 构建）。
    var source: String = "device-token"
}

/// 电脑上的一个会话（对应 RemoteSessionInfo）。updatedAt 是电脑端给的 ISO 8601 原文。
struct RemoteSessionEntry: Identifiable, Equatable {
    var sessionId: String
    var cwd: String
    var title: String?
    var updatedAt: String?
    var id: String { sessionId }
}

/// 一页会话（对应 RemoteSessionPage）。
struct RemoteSessionList: Equatable {
    var items: [RemoteSessionEntry]
    var nextCursor: String?
}

/// 载入的结果（对应 RemoteLoadResult）。
struct RemoteLoadOutcome: Equatable {
    /// 这次发过 onReset。
    var reset: Bool
    /// 这次回放触到的时间线项数。
    var items: UInt32
}

/// 时间线项的种类（对应 RemoteItemKind）。
enum RemoteEntryKind: Equatable {
    case user
    case agent
    case thought
    case tool
}

/// 时间线的一项（对应 RemoteItem）。界面按 key upsert，不要解析 key。
struct RemoteTimelineEntry: Identifiable, Equatable {
    var key: String
    var kind: RemoteEntryKind
    var text: String
    /// 电脑端会话里的帧号；实时到达的为 nil。
    var seq: UInt64?
    /// 图片等非文字块的个数，这一期不传内容。
    var attachments: UInt32
    /// 门牌，这一期只显示（远程门牌在电脑上，echoOpen 打不开）。
    var pointers: [String]
    var toolTitle: String?
    var toolKind: String?
    /// pending / in_progress / completed / failed。
    var toolStatus: String?
    var id: String { key }
}

/// 计划的一项（对应 RemotePlanEntry）。
struct RemotePlanStep: Equatable {
    var content: String
    var priority: String
    var status: String
}

/// 上下文用量（对应 RemoteUsage）。
struct RemoteContextUsage: Equatable {
    var used: UInt64
    var size: UInt64
    var costAmount: Double?
    var costCurrency: String?
}

/// 配置项的一个选项（对应 RemoteChoice）。
struct RemoteConfigChoice: Equatable {
    var value: String
    var name: String
    var description: String?
    /// 分组名；没分组时为 nil。
    var group: String?
}

/// 一个配置项（对应 RemoteConfigOption）。kind 取 select 或 boolean；boolean 时 current 是 "true" / "false"，choices 为空。
struct RemoteConfigItem: Equatable {
    var id: String
    var name: String
    var description: String?
    var category: String?
    var kind: String
    var current: String
    var choices: [RemoteConfigChoice]
}

/// 会话的配置项（对应 RemoteConfig）。
struct RemoteSessionConfig: Equatable {
    var options: [RemoteConfigItem]
    var modelOptionId: String?
    var thoughtLevelOptionId: String?
    /// 电脑端会话的当前模式：只显示，这一期手机不能改。
    var mode: String?
}

/// 审批卡（对应 RemotePermission）。
struct RemoteApproval: Identifiable, Equatable {
    /// 界面原样带回，不要解析。
    var requestKey: String
    var title: String
    var toolKind: String?
    /// 对应时间线里那一项工具调用的 key。
    var toolKey: String?
    /// L1 / L2 / L3，第三方 agent 不给。
    var level: String?
    var canAllow: Bool
    var canReject: Bool
    var id: String { requestKey }
}

/// 提问卡（对应 RemoteElicitation）。mode 取 form / url。
struct RemoteQuestion: Identifiable, Equatable {
    var requestKey: String
    var message: String
    var mode: String
    var schemaJson: String?
    var url: String?
    var toolKey: String?
    var id: String { requestKey }
}

/// 提问的答法（对应 ElicitationAction）。
enum RemoteElicitReply: Equatable {
    case accept
    case decline
    case cancel
}

/// 回调里带的错误（对应 ErrorView）。
struct RemoteErrorInfo: Equatable {
    var code: String
    var detail: String
}

/// 这台手机发起的回合收尾（对应 RemoteTurnEnd），每次 remotePrompt 恰好一次。
struct RemoteTurnResult: Equatable {
    var sessionId: String
    var requestId: String
    /// end_turn / max_tokens / max_turn_requests / refusal / cancelled，以后新增的原样给。
    var stopReason: String?
    var error: RemoteErrorInfo?
    /// 请求已经发出，但连接断了或超时，结果不明。不要自动重发。
    var unconfirmed: Bool
}

/// 远程观察者的 11 种回调（对应 RemoteObserver 的 11 个方法），由适配层转成这个枚举推给界面。
enum RemoteSignal: Equatable {
    case connection(RemoteLinkStatus)
    case item(sessionId: String, item: RemoteTimelineEntry, inserted: Bool)
    case reset(sessionId: String)
    case plan(sessionId: String, entries: [RemotePlanStep])
    case usage(sessionId: String, usage: RemoteContextUsage)
    case config(sessionId: String, config: RemoteSessionConfig)
    case permission(sessionId: String, request: RemoteApproval)
    case elicitation(sessionId: String?, request: RemoteQuestion)
    case withdrawn(sessionId: String?, requestKey: String)
    case turnEnded(RemoteTurnResult)
    case ext(method: String, paramsJson: String)
}

/// 收远程回调的闭包：在引擎的派发线程上调，实现里不许阻塞（RemoteSoulStore 只把信号塞进自己的流，主线程上再归约）。
typealias RemoteSignalHandler = @Sendable (RemoteSignal) -> Void

/// 引擎异常的原样分类（远程灵魂的错误要按异常类型和码说人话，§1.18 G）。LiveEngine.map 填进 EngineError.remote。
enum RemoteFailure: Equatable {
    case invalid(code: String, detail: String)
    case gate(code: String, detail: String)
    case notConfigured(code: String, detail: String)
    case busy(code: String, detail: String)
    case readOnly(code: String, detail: String)
    case notFound(what: String)
    /// afterSend：请求发出后断线或超时，结果不明。
    case network(afterSend: Bool, detail: String)
    case http(status: UInt16, detail: String)
    case tls(detail: String)
    case cancelled
    case other(detail: String)
}
