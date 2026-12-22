import Foundation

/*
 * 声画情绪导演（D16）：照安卓 ui/stage/AffectiveDirector.kt 一比一翻译（那边是电脑端
 * native/agent-soul-desktop/src/affective.rs v2.6.1 的逐条移植）。纯逻辑，不碰 UIKit / SwiftUI。
 *
 * - 6 态 + 待机、三种冷却（动作 4.5 秒、温情 18 秒、待拍板 6 秒）、只看最新增量短句（滑窗 48 字、句末标点截断旧句、
 *   不回扫全文）、温情关键词表、ask_user / request_approval 直接当待拍板、静谧、本机朗读、advance 的状态回落，
 *   公式、常数、动作 id、关键词、台词全部照抄。
 * - 本类不加锁、不看钟：时间只由 advance 推进（StageMood 按单调时钟分段喂进来），线程安全由 StageMood 负责。
 *
 * 和 Kotlin 不一样的地方（只是语言写法，行为相同）：
 * - 契约类型 StageAction、AffectiveState、AffectiveModulation 在安卓是 StageMood.kt 里定义的；这里放在本文件
 *   （Swift 同一模块里放哪都能用）。
 * - Float 一律 Double；和 Kotlin 的 f32 在小数点后六七位上可能不同，常数、公式、时序照抄。
 * - 枚举成员小写开头（StageAction.idle……）；labelZh 是计算属性。AffectiveModulation.ZERO → .zero。
 * - AffectiveModulation 的扩展函数 approach / isActive 是实例方法（approach(_:dt:)）。
 * - 「字符」一律按 Unicode 码点（Rust chars()），小写只转 ASCII（Rust to_ascii_lowercase）；
 *   Kotlin 的 trim / isBlank 用本文件的 ktTrim / ktIsBlank（空白集合和 Kotlin 的 Char.isWhitespace 一致）。
 */

// ———————————————————————— 契约类型（安卓 StageMood.kt） ————————————————————————

/// 立绘姿态 7 态（电脑端 live2d.rs 的 Live2DAction；文案照抄 label_zh）。
enum StageAction: CaseIterable {
    case idle
    case happy
    case think
    case focus
    case butterfly
    case alert
    case sleepy

    var labelZh: String {
        switch self {
        case .idle: return "待机"
        case .happy: return "开心"
        case .think: return "思考"
        case .focus: return "专注"
        case .butterfly: return "蝶讯"
        case .alert: return "警觉"
        case .sleepy: return "小憩"
        }
    }
}

/// 情绪 6 态 + 待机（电脑端 AffectiveState；文案照抄 label_zh）。
enum AffectiveState: CaseIterable {
    case idle
    case reasoning
    case toolWorking
    case speaking
    case success
    case affection
    case needsApproval

    var labelZh: String {
        switch self {
        case .idle: return "待机"
        case .reasoning: return "思索"
        case .toolWorking: return "专注"
        case .speaking: return "诉说"
        case .success: return "欣喜"
        case .affection: return "温情"
        case .needsApproval: return "待拍板"
        }
    }
}

/// 每帧叠加到立绘上的连续调制（电脑端 AffectiveModulation；静谧时全为 0）。
struct AffectiveModulation: Equatable {
    /// 视线偏移：+x 向右，+y 向上，大致在 [-1, 1]。
    let gazeX: Double
    let gazeY: Double
    /// 诉说时的微点头幅度 [0, 1]。
    let nod: Double
    /// 脸颊红晕 [0, 1]。
    let blush: Double
    /// 笑眼 [0, 1]。
    let smile: Double

    init(gazeX: Double = 0, gazeY: Double = 0, nod: Double = 0, blush: Double = 0, smile: Double = 0) {
        self.gazeX = gazeX
        self.gazeY = gazeY
        self.nod = nod
        self.blush = blush
        self.smile = smile
    }

    static let zero = AffectiveModulation()

    /// 是否有任何一项明显非零（affective.rs:90-97 is_active；电脑端也没用到，照搬备查）。
    func isActive() -> Bool {
        abs(gazeX) > 1e-3 || abs(gazeY) > 1e-3 || nod > 1e-3 || blush > 1e-3 || smile > 1e-3
    }

    /// 舞台端每帧把「当前显示的调制」向导演给的目标靠拢（电脑端 soulrig_stage.rs:3647-3658：k = 1 − e^(−7.5·dt)，五项同一个 k）。
    /// 导演给的是目标值，切态时会跳变；舞台自己保存一份当前值，每帧 `cur = cur.approach(StageMood.modulation(), dt: dt)`。
    /// dt 不是有限正数时原样返回。
    func approach(_ target: AffectiveModulation, dt: Double) -> AffectiveModulation {
        if !dt.isFinite || dt <= 0 { return self }
        let k = 1 - exp(-7.5 * dt)
        return AffectiveModulation(
            gazeX: gazeX + (target.gazeX - gazeX) * k,
            gazeY: gazeY + (target.gazeY - gazeY) * k,
            nod: nod + (target.nod - nod) * k,
            blush: blush + (target.blush - blush) * k,
            smile: smile + (target.smile - smile) * k
        )
    }
}

// ———————————————————————— 导演 ————————————————————————

/// 离散声画切换指令（affective.rs:100-107 AffectiveDirective）。
struct AffectiveDirective: Equatable {
    let state: AffectiveState
    /// 电脑端 Live2DAction。
    let action: StageAction
    /// 动作 id（think_chin、wave_hello……）；nil 表示只换姿态、不演动作。
    let motionId: String?
    /// 轻语气泡里的一句话。
    let whisper: String?
}

/// 声画情绪闭环导演（affective.rs:109-550）。
/// - 回合事件：onTurnStart、onReasoningDelta、onToolWorking、onSpeakingDelta、onTurnSuccess、onNeedsApproval、onApprovalResolved；
///   外部状态：setZenMode、onTtsSpeaking。
/// - 时间：advance 推进逻辑时钟（单次最多 0.25 秒）并让短暂的欣喜 / 温情 / 诉说自然回落待机。
/// - 输出：takeDirective 取走待下发的离散指令（只有一个槽位，没取走就会被下一条覆盖，同电脑端）；
///   currentModulation 给出当前帧的连续调制目标值。
final class AffectiveDirector {
    /// 全局普通动作最小防抖间隔（秒）（affective.rs:15-16）。
    static let defaultMotionCooldownSec: Double = 4.5
    /// 温情表演专属防抖间隔（秒）（affective.rs:17-18）。
    static let defaultAffectionCooldownSec: Double = 18.0
    /// 待拍板提醒防抖间隔（秒）（affective.rs:19-20）。
    static let defaultApprovalCooldownSec: Double = 6.0
    /// 增量短句滑窗字符上限，绝不回扫整篇正文（affective.rs:21-22）。
    static let recentDeltaWindowChars = 48

    /// 6 个活跃态（affective.rs:45-53；电脑端也没用到，照搬备查）。
    static let activeSix: [AffectiveState] = [.reasoning, .toolWorking, .speaking, .success, .affection, .needsApproval]

    private static let affectionMotions = ["heart_hands", "wink_playful", "shy_fidget"]
    private static let successMotions = ["wave_hello", "happy_cheer"]
    private static let sentenceEnds: Set<Unicode.Scalar> = ["。", "！", "？", "!", "?", "\n"]

    /// 温情 / 表扬 / 鼓励关键词（affective.rs:559-585，顺序照抄）。
    private static let affectionKeys = [
        "谢谢你",
        "多谢你",
        "辛苦啦",
        "辛苦了",
        "真棒",
        "太棒了",
        "好厉害",
        "干得漂亮",
        "很温暖",
        "温暖",
        "陪着你",
        "一直都在",
        "喜欢你",
        "比心",
        "害羞",
        "脸红",
        "俏皮",
        "心动",
        "夸你",
        "thank you",
        "appreciate you",
        "well done",
        "proud of you",
        "heart",
        "blush",
    ]

    private var state: AffectiveState = .idle
    private var zenMode = false
    /// 预留充裕初始时钟偏移，保证首轮首次事件不被冷启动 0.0 误挡（affective.rs:147）。
    private var nowSec: Double = 100.0
    private var stateEnteredSec: Double = 100.0
    private var lastMotionSec: Double = 0.0
    private var lastAffectionSec: Double = 0.0
    private var lastApprovalSec: Double = 0.0

    private let motionCooldownSec = AffectiveDirector.defaultMotionCooldownSec
    private let affectionCooldownSec = AffectiveDirector.defaultAffectionCooldownSec
    private let approvalCooldownSec = AffectiveDirector.defaultApprovalCooldownSec

    private var turnActive = false
    private var reasoningMotionFiredThisTurn = false
    private var affectionFiredThisTurn = false
    private var ttsSpeaking = false
    private var affectionCycle = 0
    private var successCycle = 0

    /// 只缓存最新增量短句（滑窗 ≤ 48 字，句末标点截断旧句，绝不扫全文）。
    private var recentDeltaBuf = ""
    private var pendingDirective: AffectiveDirective?

    init() {}

    /// affective.rs:166-169。
    func currentState() -> AffectiveState { state }

    /// affective.rs:171-174。
    func isZenMode() -> Bool { zenMode }

    /// 切换静谧：开启时立即收敛为端庄待机，并静默抑制所有新声画表演（affective.rs:176-193）。
    func setZenMode(_ zen: Bool) {
        if zenMode == zen { return }
        zenMode = zen
        if zen {
            state = .idle
            stateEnteredSec = nowSec
            recentDeltaBuf = ""
            pendingDirective = AffectiveDirective(state: .idle, action: .idle, motionId: "free_idle", whisper: nil)
        }
    }

    /// 推进逻辑时钟（秒），让短暂的欣喜 / 温情 / 诉说在收尾后平滑回到待机（affective.rs:195-221）。
    /// 单次最多前进 0.25 秒（电脑端的单帧安全夹紧）；手机上长间隔怎么喂见 StageMood 的 catchUp。
    func advance(_ dt: Double) {
        if !dt.isFinite || dt <= 0 { return }
        nowSec += stageClamp(dt, 0, 0.25)
        if zenMode {
            state = .idle
            return
        }
        let elapsedInState = nowSec - stateEnteredSec
        if state == .success && elapsedInState >= 4.2 && !ttsSpeaking {
            backToIdle()
        } else if state == .affection && elapsedInState >= 4.5 && !turnActive && !ttsSpeaking {
            backToIdle()
        } else if state == .speaking && !turnActive && !ttsSpeaking && elapsedInState >= 1.4 {
            backToIdle()
        }
    }

    private func backToIdle() {
        state = .idle
        stateEnteredSec = nowSec
    }

    /// 取出待下发给舞台的离散指令（affective.rs:223-226）。
    func takeDirective() -> AffectiveDirective? {
        let d = pendingDirective
        pendingDirective = nil
        return d
    }

    /// 当前帧的连续调制：视线偏置 / 朗读微点头 / 红晕 / 笑眼（affective.rs:228-283）。静谧时全为 0。
    func currentModulation() -> AffectiveModulation {
        if zenMode { return .zero }
        let age = max(nowSec - stateEnteredSec, 0)
        switch state {
        case .idle:
            return .zero
        case .reasoning:
            // 托腮思索时眼神自然微上抬
            return AffectiveModulation(gazeX: 0.16, gazeY: 0.30)
        case .toolWorking:
            // 专注微倾并轻微追视活跃工作区
            return AffectiveModulation(gazeX: -0.20, gazeY: -0.14)
        case .speaking:
            return AffectiveModulation(gazeX: 0, gazeY: 0.02, nod: 0.62, blush: 0, smile: 0.16)
        case .success:
            let fade = stageClamp(1 - age / 4.2, 0, 1)
            return AffectiveModulation(gazeX: 0, gazeY: 0.05 * fade, nod: 0, blush: 0.18 * fade, smile: 0.72 * fade)
        case .affection:
            let fade = stageClamp(1 - age / 4.8, 0.25, 1)
            return AffectiveModulation(
                gazeX: 0,
                gazeY: 0.04 * fade,
                nod: (turnActive || ttsSpeaking) ? 0.38 : 0,
                blush: 0.68 * fade,
                smile: 0.78 * fade
            )
        case .needsApproval:
            return AffectiveModulation(gazeX: 0, gazeY: 0.10)
        }
    }

    /// 新一轮对话开始：重置本轮一次性计数与增量短句滑窗（affective.rs:285-291）。
    func onTurnStart() {
        turnActive = true
        reasoningMotionFiredThisTurn = false
        affectionFiredThisTurn = false
        recentDeltaBuf = ""
    }

    /// 1. 深度思考增量：Reasoning → think_chin 托腮思索 + 视线微上抬（affective.rs:293-324）。
    func onReasoningDelta(_ delta: String) {
        if ktIsBlank(delta) { return }
        turnActive = true
        if zenMode { return }
        let enteredNewly = state != .reasoning
        if enteredNewly {
            state = .reasoning
            stateEnteredSec = nowSec
        }
        if !reasoningMotionFiredThisTurn && canFireMotion() {
            reasoningMotionFiredThisTurn = true
            lastMotionSec = nowSec
            pendingDirective = AffectiveDirective(state: .reasoning, action: .think, motionId: "think_chin", whisper: nil)
        } else if enteredNewly {
            pendingDirective = AffectiveDirective(state: .reasoning, action: .think, motionId: nil, whisper: nil)
        }
    }

    /// 2. 执行工具：ToolWorking → 专注微倾 + 瞳孔微追视活跃区；ask_user / request_approval 直接当待拍板（affective.rs:326-348）。
    func onToolWorking(_ toolName: String) {
        turnActive = true
        let lower = asciiLowercase(ktTrim(toolName))
        if lower == "ask_user" || lower.contains("ask_user") || lower.contains("request_approval") {
            onNeedsApproval("有待拍板的确认问题，请查看对话区")
            return
        }
        if zenMode { return }
        let enteredNewly = state != .toolWorking
        if enteredNewly {
            state = .toolWorking
            stateEnteredSec = nowSec
            pendingDirective = AffectiveDirective(state: .toolWorking, action: .focus, motionId: nil, whisper: nil)
        }
    }

    /// 3 & 5. 流式正文增量（affective.rs:350-405）：
    /// - 只扫最新增量短句（滑窗 ≤ 48 字），命中温情 / 表扬信号且冷却已过时触发一次 Affection（每轮最多一次 + 18 秒冷却）；
    /// - 其余常规吐字进入 Speaking（自然微点头）。
    func onSpeakingDelta(_ delta: String) {
        if delta.isEmpty { return }
        turnActive = true
        pushRecentDelta(delta)
        if zenMode { return }

        if !affectionFiredThisTurn && canFireAffection() && AffectiveDirector.containsAffectionSignal(recentDeltaBuf) {
            affectionFiredThisTurn = true
            lastAffectionSec = nowSec
            lastMotionSec = nowSec
            state = .affection
            stateEnteredSec = nowSec
            let motions = AffectiveDirector.affectionMotions
            let mid = motions[floorMod(affectionCycle, motions.count)]
            affectionCycle += 1
            pendingDirective = AffectiveDirective(state: .affection, action: .happy, motionId: mid, whisper: nil)
            return
        }

        // 正处于短时 Affection 展示期（< 3.2 秒）：不立刻把红晕 / 笑眼抹掉
        if state == .affection && (nowSec - stateEnteredSec) < 3.2 { return }

        if state != .speaking {
            state = .speaking
            stateEnteredSec = nowSec
            pendingDirective = AffectiveDirective(state: .speaking, action: .idle, motionId: nil, whisper: nil)
        }
    }

    /// 本机朗读状态同步：播报期间进入 Speaking 自然点头；不发指令（affective.rs:407-418）。
    func onTtsSpeaking(_ active: Bool) {
        let prev = ttsSpeaking
        ttsSpeaking = active
        if zenMode { return }
        if active && !prev && state != .affection && state != .needsApproval {
            state = .speaking
            stateEnteredSec = nowSec
        }
    }

    /// 4. 回合结束（affective.rs:420-469）：正常完成 → Success（wave_hello / happy_cheer 轮换 + 笑眼）；
    /// 异常中止或正在等拍板 → 不误播庆祝动作。
    func onTurnSuccess(_ hadErrorOrAbort: Bool) {
        turnActive = false
        recentDeltaBuf = ""
        if zenMode {
            state = .idle
            return
        }
        if hadErrorOrAbort {
            if state != .needsApproval {
                state = .idle
                stateEnteredSec = nowSec
                pendingDirective = AffectiveDirective(state: .idle, action: .idle, motionId: nil, whisper: nil)
            }
            return
        }
        if state == .needsApproval { return }
        // 刚在本轮尾声展示过 Affection（< 3.5 秒）：保持温柔收尾，不抢镜打断
        if state == .affection && (nowSec - stateEnteredSec) < 3.5 { return }

        state = .success
        stateEnteredSec = nowSec
        var motionId: String?
        if canFireMotion() {
            lastMotionSec = nowSec
            let motions = AffectiveDirector.successMotions
            motionId = motions[floorMod(successCycle, motions.count)]
            successCycle += 1
        }
        pendingDirective = AffectiveDirective(state: .success, action: .happy, motionId: motionId, whisper: nil)
    }

    /// 6. 出现 ask_user / 待批准 → NeedsApproval（轻微警觉提醒，6 秒内重复的不再提醒）（affective.rs:471-504）。
    func onNeedsApproval(_ reason: String) {
        if zenMode { return }
        if (nowSec - lastApprovalSec) < approvalCooldownSec && state == .needsApproval { return }
        lastApprovalSec = nowSec
        state = .needsApproval
        stateEnteredSec = nowSec
        let trimmed = ktTrim(reason)
        let whisper = trimmed.isEmpty ? "有待拍板的事项，等待你的确认。" : takeCodePoints(trimmed, 48)
        var motionId: String?
        if canFireMotion() {
            lastMotionSec = nowSec
            motionId = "point_explain"
        }
        pendingDirective = AffectiveDirective(state: .needsApproval, action: .alert, motionId: motionId, whisper: whisper)
    }

    /// 拍板 / 审阅完成后解除 NeedsApproval（affective.rs:506-520）。
    func onApprovalResolved() {
        if state == .needsApproval {
            state = .idle
            stateEnteredSec = nowSec
            if !zenMode {
                pendingDirective = AffectiveDirective(state: .idle, action: .idle, motionId: nil, whisper: nil)
            }
        }
    }

    /// affective.rs:522-524。
    private func canFireMotion() -> Bool { (nowSec - lastMotionSec) >= motionCooldownSec }

    /// affective.rs:526-528。
    private func canFireAffection() -> Bool { (nowSec - lastAffectionSec) >= affectionCooldownSec }

    /// 维护最新增量短句滑窗：上一句已以句末标点或换行收尾就从新句开始，只留最后 48 个字（affective.rs:530-549）。
    private func pushRecentDelta(_ delta: String) {
        if let last = recentDeltaBuf.unicodeScalars.last, AffectiveDirector.sentenceEnds.contains(last) {
            recentDeltaBuf = ""
        }
        recentDeltaBuf += delta
        let charCount = recentDeltaBuf.unicodeScalars.count
        if charCount > AffectiveDirector.recentDeltaWindowChars {
            let skip = charCount - AffectiveDirector.recentDeltaWindowChars
            var kept = String.UnicodeScalarView()
            kept.append(contentsOf: recentDeltaBuf.unicodeScalars.dropFirst(skip))
            recentDeltaBuf = String(kept)
        }
    }

    /// 温情 / 表扬 / 鼓励信号检测，只作用于最新增量短句（affective.rs:552-587）。
    static func containsAffectionSignal(_ snippet: String) -> Bool {
        let trimmed = ktTrim(snippet)
        if trimmed.isEmpty { return false }
        let lower = asciiLowercase(trimmed)
        return affectionKeys.contains { lower.contains($0) }
    }

    private func floorMod(_ x: Int, _ m: Int) -> Int {
        let r = x % m
        return r < 0 ? r + m : r
    }
}

// ———————————————————————— 灵境逻辑层共用的小工具（模块内部用） ————————————————————————

/// Kotlin coerceIn（NaN 原样返回）。
func stageClamp(_ x: Double, _ lo: Double, _ hi: Double) -> Double {
    if x < lo { return lo }
    if x > hi { return hi }
    return x
}

/// Kotlin Int.coerceIn。
func stageClamp(_ x: Int, _ lo: Int, _ hi: Int) -> Int {
    if x < lo { return lo }
    if x > hi { return hi }
    return x
}

/// Kotlin Char.isWhitespace：Unicode 的 Zs / Zl / Zp，加上 \t \n \u{0B} \u{0C} \r 和 U+001C–U+001F（不含 U+0085）。
func ktIsWhitespace(_ s: Unicode.Scalar) -> Bool {
    switch s.value {
    case 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0xA0, 0x1680, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000:
        return true
    case 0x2000...0x200A:
        return true
    default:
        return false
    }
}

/// Kotlin String.trim()：去掉两头的 Kotlin 空白。
func ktTrim(_ s: String) -> String {
    let u = Array(s.unicodeScalars)
    var a = 0
    var b = u.count
    while a < b && ktIsWhitespace(u[a]) { a += 1 }
    while b > a && ktIsWhitespace(u[b - 1]) { b -= 1 }
    if a == 0 && b == u.count { return s }
    var v = String.UnicodeScalarView()
    v.append(contentsOf: u[a..<b])
    return String(v)
}

/// Kotlin CharSequence.isBlank()：空串或全是 Kotlin 空白。
func ktIsBlank(_ s: String) -> Bool {
    s.unicodeScalars.allSatisfy { ktIsWhitespace($0) }
}

/// Rust to_ascii_lowercase：只转 A–Z。
func asciiLowercase(_ s: String) -> String {
    if !s.unicodeScalars.contains(where: { $0.value >= 0x41 && $0.value <= 0x5A }) { return s }
    var v = String.UnicodeScalarView()
    for c in s.unicodeScalars {
        if c.value >= 0x41 && c.value <= 0x5A, let lower = Unicode.Scalar(c.value + 0x20) {
            v.append(lower)
        } else {
            v.append(c)
        }
    }
    return String(v)
}

/// Rust chars().take(n).collect()：按码点截前 n 个。
func takeCodePoints(_ s: String, _ n: Int) -> String {
    if s.unicodeScalars.count <= n { return s }
    var v = String.UnicodeScalarView()
    v.append(contentsOf: s.unicodeScalars.prefix(n))
    return String(v)
}

/// Kotlin String.length（UTF-16 单元数）。
func utf16Length(_ s: String) -> Int {
    s.utf16.count
}

/// Kotlin String.substring(from, to)，下标按 UTF-16 单元。
func utf16Substring(_ s: String, _ from: Int, _ to: Int) -> String {
    let u = s.utf16
    let a = u.index(u.startIndex, offsetBy: from)
    let b = u.index(u.startIndex, offsetBy: to)
    return String(decoding: u[a..<b], as: UTF16.self)
}
