import Combine
import Foundation

/*
 * 灵境舞台的情绪契约和进程内唯一的情绪导演入口：照安卓 ui/stage/StageMood.kt 一比一翻译。
 *
 * 三方共用：
 * - 情绪导演（D16）实现 StageMood，对应电脑端 affective.rs 的 AffectiveDirector；
 * - 舞台 / 点按 / 对话页伴随舞台（D08、D17）只读 StageMood。
 *
 * 和 Kotlin 不一样的地方：
 * - StageAction、AffectiveState、AffectiveModulation 定义在 AffectiveDirector.swift。
 * - object StageMood 是无成员的 enum（只有静态成员）。Kotlin 的 Flow 换成 Combine：
 *   - state：CurrentValueSubject<AffectiveState, Never>，StageMood.state.value 读当前值，sink 订阅（订阅时先收到当前值）；
 *     值变了才 send（同 StateFlow 的去重）；
 *   - ttsSpeaking：同上，Bool；
 *   - cues：PassthroughSubject<StageCue, Never>，没人订阅时发的直接丢掉（同 SharedFlow replay = 0）。
 *   这三个只由 StageMood 自己 send，外面只读、只订阅。
 *   发送在调用入口的那个线程上同步进行；界面订阅请自己 .receive(on: DispatchQueue.main)。
 *   一次入口里先按顺序发完这次的指令，再发 state 变化（同 Kotlin 的发出顺序）。
 * - 锁：NSRecursiveLock（同一线程在回调里再调 StageMood 不会死锁）。
 * - feed 吃的是中立的 StageTurnInput（接线层从 iOS 的回合事件组装，字段同鸿蒙），不是安卓的 TurnUiState；
 *   turnViewOf 做同样的映射。
 * - Long 一律 Int（seq、毫秒）；时钟是 Int64 纳秒，默认 DispatchTime.now().uptimeNanoseconds（单调）。
 * - 字符串长度、下标照 Kotlin 按 UTF-16 单元算（utf16Length / utf16Substring）；「字数」按 Unicode 码点算。
 */

/// 离散指令（电脑端 AffectiveDirective 编上 seq）：切态时下发一次。
/// - motion：动作 id 照电脑端：free_idle、think_chin、point_explain、wave_hello、happy_cheer、heart_hands、wink_playful、shy_fidget 等；
///   舞台不认识的就只换姿态、不演动作。
/// - whisper：轻语气泡里的一句话，可以为 nil。
/// - seq：单调递增，用来区分两条一样的指令。
struct StageCue: Equatable {
    let seq: Int
    let state: AffectiveState
    let action: StageAction
    let motion: String?
    let whisper: String?
}

/// feed 的中立输入：一个回合到目前为止的累加快照（安卓是 TurnUiState）。接线层从回合事件累加出来，每次变化喂一次。
/// - turnId：还没拿到时为 nil（这时 feed 什么都不做，等下一次）；
/// - reasoning / text：整轮累加的思考 / 正文（不是增量；正文各步连在一起，不要在步之间清空）；
/// - tools：本轮出现过的工具，按出现顺序；running = 正在跑，跑完（成功 / 失败 / 拒绝）为 false；
/// - pendingAskId：正在等用户回答的 ask id，答了 / 关了置 nil；
/// - pendingApprovalId：正在等批准的 request id，批了 / 拒了置 nil；
/// - finished：回合结束了；
/// - completed：结束方式是正常完成；
/// - hasError：结束时带错误（安卓 TurnSummary.error != null）。
struct StageTurnInput: Equatable {
    var turnId: String?
    var reasoning: String
    var text: String
    var tools: [StageToolInput]
    var pendingAskId: String?
    var pendingApprovalId: String?
    var finished: Bool
    var completed: Bool
    var hasError: Bool

    init(
        turnId: String? = nil,
        reasoning: String = "",
        text: String = "",
        tools: [StageToolInput] = [],
        pendingAskId: String? = nil,
        pendingApprovalId: String? = nil,
        finished: Bool = false,
        completed: Bool = false,
        hasError: Bool = false
    ) {
        self.turnId = turnId
        self.reasoning = reasoning
        self.text = text
        self.tools = tools
        self.pendingAskId = pendingAskId
        self.pendingApprovalId = pendingApprovalId
        self.finished = finished
        self.completed = completed
        self.hasError = hasError
    }
}

/// StageTurnInput 里的一个工具。
struct StageToolInput: Equatable {
    var callId: String
    var name: String
    var running: Bool
}

/// 导演关心的那部分回合状态（安卓 TurnView，internal）。由 turnViewOf 映射，单元测试也可以直接喂。
struct TurnView: Equatable {
    let turnId: String?
    let reasoning: String
    let text: String
    let tools: [ToolView]
    /// 待回答的 askId。
    let askId: String?
    /// 待批准的 requestId。
    let approvalId: String?
    let finished: Bool
    /// 结束了且不是正常完成（取消、出错、中断、结果不明、步数上限、重复熔断）。
    let failed: Bool

    init(
        turnId: String?,
        reasoning: String = "",
        text: String = "",
        tools: [ToolView] = [],
        askId: String? = nil,
        approvalId: String? = nil,
        finished: Bool = false,
        failed: Bool = false
    ) {
        self.turnId = turnId
        self.reasoning = reasoning
        self.text = text
        self.tools = tools
        self.askId = askId
        self.approvalId = approvalId
        self.finished = finished
        self.failed = failed
    }
}

/// 安卓 ToolView。running = 这个工具此刻在运行（安卓是 phase == STARTED）。
struct ToolView: Equatable {
    let callId: String
    let name: String
    let running: Bool
}

/// StageTurnInput → TurnView，尽量薄（安卓 turnViewOf(TurnUiState)）。
/// 结束判定和电脑端有意不同：只有正常完成且没有错误才算成功，步数上限、重复熔断这类没做完的也不庆祝。
func turnViewOf(_ s: StageTurnInput) -> TurnView {
    TurnView(
        turnId: s.turnId,
        reasoning: s.reasoning,
        text: s.text,
        tools: s.tools.map { ToolView(callId: $0.callId, name: $0.name, running: $0.running) },
        askId: s.pendingAskId,
        approvalId: s.pendingApprovalId,
        finished: s.finished,
        failed: s.finished && (!s.completed || s.hasError)
    )
}

/// 进程内唯一的情绪导演入口（Kotlin object StageMood）。
/// - 输入：feed（正在跟的回合快照；nil 表示不再跟，比如换会话、页面销毁）、setTtsSpeaking（本机朗读开始 / 结束）、
///   setZen（静谧，动效档 Off 时为 true；静谧时不发动作、调制全为 0）。
/// - 输出：state（当前状态）、cues（离散指令）、modulation()（当前连续调制目标值，舞台每帧读一次）、ttsSpeaking。
/// - 时间：内部按单调时钟推进。舞台在画时每帧调 tick；没有舞台在画时，各入口会先推进到当前时刻。
/// - 线程：任何入口都可以在任意线程调，内部加锁。
/// - 回合正常完成（不静谧）时，在收尾指令之后另发一条回复轻语（形状见 replyWhisperMs）。
enum StageMood {
    /// 当前状态（只读、只订阅）。
    static let state = CurrentValueSubject<AffectiveState, Never>(.idle)

    /// 离散指令（只订阅）。
    static let cues = PassthroughSubject<StageCue, Never>()

    /// 本机正在朗读（由 setTtsSpeaking 驱动，静谧时也照实反映）。
    /// 电脑端朗读时不冒轻语气泡，朗读期间来的那句直接丢掉，不排队。
    static let ttsSpeaking = CurrentValueSubject<Bool, Never>(false)

    /// 回复轻语显示多久（毫秒）：电脑端 show_bubble_silent(whisper, 5.2)（main.rs:8251-8255）。
    ///
    /// 回复轻语是单独一条 StageCue：回合正常完成（不静谧）时，紧跟在这一轮的收尾指令后面发；
    /// whisper 是清洗过的最新回复（最多 96 字，超出加 "..."），motion 为 nil，state 是导演当前状态，
    /// action 沿用上一条指令的姿态（不换姿态，不会是 Alert）。
    /// 导演自己带 whisper 的指令只有待拍板一种（action = .alert），电脑端显示 4.4 秒。
    static let replyWhisperMs = 5200

    /// 当前连续调制（舞台每帧读）。给的是目标值，切态时会跳变；舞台自己用 AffectiveModulation.approach 平滑。
    static func modulation() -> AffectiveModulation {
        lock.lock()
        defer { lock.unlock() }
        catchUp()
        // 内核情绪当底色（FFI 21 §1.21 B）：静谧时不叠，和导演的静谧一致
        let m = EmotionBase.apply(director.currentModulation(), zen ? nil : tint)
        finishEntry()
        return m
    }

    /// 更新情绪底色：回合结束后、打开灵境页时 emotionState() 拉的。
    static func setEmotion(_ t: EmotionTint?) {
        lock.lock()
        defer { lock.unlock() }
        tint = t
    }

    /// 当前的情绪底色（静谧时为 nil）。
    static var emotionTint: EmotionTint? {
        lock.lock()
        defer { lock.unlock() }
        return zen ? nil : tint
    }

    /// 推进到当前时刻（舞台每帧调）。
    static func tick() {
        lock.lock()
        defer { lock.unlock() }
        catchUp()
        finishEntry()
    }

    /// 喂入正在跟的回合状态；nil 表示不再跟。
    static func feed(_ turn: StageTurnInput?) {
        feedView(turn.map(turnViewOf))
    }

    static func setZen(_ zen: Bool) {
        lock.lock()
        defer { lock.unlock() }
        catchUp()
        self.zen = zen
        act { $0.setZenMode(zen) }
        finishEntry()
    }

    static func setTtsSpeaking(_ active: Bool) {
        lock.lock()
        defer { lock.unlock() }
        catchUp()
        act { $0.onTtsSpeaking(active) }
        if ttsSpeaking.value != active { ttsSpeaking.send(active) }
        finishEntry()
    }

    // ———————————————————————— 以下是实现 ————————————————————————

    private static let lock = NSRecursiveLock()

    /// 单调时钟（纳秒）。单元测试用 resetForTest 换成假时钟。
    static var clock: () -> Int64 = defaultClock

    private static func defaultClock() -> Int64 {
        Int64(clamping: DispatchTime.now().uptimeNanoseconds)
    }

    private static let noTime = Int64.min
    private static let stepSec: Double = 0.25
    private static let maxCatchUpSec: Double = 30.0
    private static let askReason = "收到待拍板的确认问题，请查看并决定"

    private static var director = AffectiveDirector()
    private static var tint: EmotionTint? = nil
    private static var zen = false
    private static var lastNanos: Int64 = noTime
    private static var seq = 0

    /// 上一条发出的指令的姿态：回复轻语沿用它，不换姿态。
    private static var lastAction: StageAction = .idle

    /// 正在跟的回合；nil 表示没在跟。
    private static var track: Track?

    /// 最近一个已经演完结束的回合：它的状态再被喂进来（哪怕中间 feed(nil) 过）也不重演。
    private static var lastFinishedId: String?

    /// 这次入口里攒下、还没发出去的指令（入口做完再按顺序发）。
    private static var outbox: [StageCue] = []

    /// 跟着的回合里，已经交给导演的部分。
    private final class Track {
        let turnId: String
        var reasoningLen = 0
        var textLen = 0
        /// callId → 上次看到时是否在运行（只增不删：重新挂 observer 后工具列表从空开始，旧的不算新的）。
        var tools: [String: Bool] = [:]
        var askId: String?
        var approvalId: String?
        var finished = false
        /// 正文分段点：每出现一个新工具时的正文长度（UTF-16 单元）。电脑端每调一次工具就把助手消息切成新的一条，回复轻语取最后一条。
        var segmentStarts: [Int] = []

        init(turnId: String) {
            self.turnId = turnId
        }
    }

    /// feed 的本体：映射之后的一层（单元测试也可以直接喂这一层）。
    static func feedView(_ view: TurnView?) {
        lock.lock()
        defer { lock.unlock() }
        catchUp()
        applyView(view)
        finishEntry()
    }

    /// 把这次的回合状态和上次的比，差异翻译成导演调用。同一个状态重复喂进来没有差异，什么都不发。
    /// 一次里有好几处变化时按这个顺序：新回合 → 待拍板解除 → 思考 → 正文 → 工具 → 待拍板出现 → 结束。
    private static func applyView(_ v: TurnView?) {
        guard let v = v else {
            detachQuietly()
            return
        }
        // TurnSession 刚建好、还没有 turnId：状态是累加的，等 turnId 到了，这段内容会一起出现在下一次的状态里，不会丢。
        guard let id = v.turnId else { return }
        if id == lastFinishedId { return }
        let t: Track
        if let cur = track, cur.turnId == id {
            t = cur
        } else {
            // 新回合：turnId 变了，或者从没在跟变成在跟
            t = Track(turnId: id)
            track = t
            act { $0.onTurnStart() }
        }
        if t.finished { return }

        // 1. 待回答 / 待批准 全部消失 → 解除警觉（电脑端 open_questions 清空才解除）
        let hadPending = t.askId != nil || t.approvalId != nil
        if hadPending && v.askId == nil && v.approvalId == nil { act { $0.onApprovalResolved() } }

        // 2. 思考变长 → 新增的部分（变短说明重新挂了 observer、从头累加，只记长度不补发）
        let reasoningLen = utf16Length(v.reasoning)
        if reasoningLen > t.reasoningLen {
            let delta = utf16Substring(v.reasoning, t.reasoningLen, reasoningLen)
            act { $0.onReasoningDelta(delta) }
        }
        t.reasoningLen = reasoningLen

        // 3. 正文变长 → 新增的部分（导演自己只看最新 48 字的短句）
        let textLen = utf16Length(v.text)
        if textLen > t.textLen {
            let delta = utf16Substring(v.text, t.textLen, textLen)
            act { $0.onSpeakingDelta(delta) }
        } else if textLen < t.textLen {
            t.segmentStarts.removeAll() // 重新挂了 observer、正文从头累加：旧分段点作废
        }
        t.textLen = textLen

        // 4. 新工具，或某个工具变成运行中 → 专注（ask_user 由导演自己转成待拍板）；新工具同时记一个正文分段点
        for tool in v.tools {
            let before = t.tools.updateValue(tool.running, forKey: tool.callId)
            if before == nil && t.segmentStarts.last != textLen { t.segmentStarts.append(textLen) }
            if before == nil || (tool.running && before == false) {
                let name = tool.name
                act { $0.onToolWorking(name) }
            }
        }

        // 5. 待回答 / 待批准 出现（换了一个新的也算）→ 待拍板，台词照电脑端
        let newAsk = v.askId != nil && v.askId != t.askId
        let newApproval = v.approvalId != nil && v.approvalId != t.approvalId
        t.askId = v.askId
        t.approvalId = v.approvalId
        if newAsk {
            // 电脑端收到新的待拍板问题时的原话（workspace/mod.rs:1979）
            act { $0.onNeedsApproval(askReason) }
        } else if newApproval {
            // 电脑端没有工具审批这回事；传空串用导演自己的默认台词「有待拍板的事项，等待你的确认。」
            act { $0.onNeedsApproval("") }
        }

        // 6. 结束：只有正常完成且没有错误才算成功，其余都算出错或中止
        if v.finished {
            t.finished = true
            lastFinishedId = id
            endTurn(failed: v.failed)
            // 7. 回复轻语：只在正常完成、且不静谧时发
            if !v.failed && !director.isZenMode(), let w = replyWhisperOf(text: v.text, segmentStarts: t.segmentStarts) {
                emitReplyWhisper(w)
            }
        }
    }

    /// 回合收尾：on_turn_success，然后如果导演还停在待拍板就解除（手机上回合一结束挂起的 ask / 审批就作废了，有意和电脑端不同）。
    private static func endTurn(failed: Bool) {
        act { $0.onTurnSuccess(failed) }
        if director.currentState() == .needsApproval { act { $0.onApprovalResolved() } }
    }

    /// feed(nil)：不再跟这个回合。按「中止」收尾——安静回到待机，绝不演成功动作；挂着的待拍板一并解除。
    /// 回合已经结束过（成功动作已经在演）就什么都不做，不打断。
    private static func detachQuietly() {
        guard let t = track else { return }
        track = nil
        if t.finished { return }
        endTurn(failed: true)
    }

    /// 调导演的一个方法；它产生了指令就编号放进待发队列。
    private static func act(_ call: (AffectiveDirector) -> Void) {
        call(director)
        guard let d = director.takeDirective() else { return }
        seq += 1
        lastAction = d.action
        outbox.append(StageCue(seq: seq, state: d.state, action: d.action, motion: d.motionId, whisper: d.whisper))
    }

    /// 回复轻语单独发一条 StageCue（形状见 replyWhisperMs）。舞台按「后来的盖掉先来的」处理。
    private static func emitReplyWhisper(_ whisper: String) {
        seq += 1
        outbox.append(StageCue(seq: seq, state: director.currentState(), action: lastAction, motion: nil, whisper: whisper))
    }

    /// 入口收尾：先按顺序发这次攒下的指令，再同步 state（Kotlin publishState）。
    private static func finishEntry() {
        let out = outbox
        outbox = []
        for c in out { cues.send(c) }
        let s = director.currentState()
        if state.value != s { state.send(s) }
    }

    /// 按单调时钟把导演推进到当前时刻：按每段 ≤ 0.25 秒连续推进（等价于电脑端这段时间里一直在出帧），
    /// 间隔超过 30 秒按 30 秒算（导演里最长的时间门槛是 18 秒）。
    private static func catchUp() {
        let now = clock()
        let last = lastNanos
        lastNanos = now
        if last == noTime || now <= last { return }
        var left = min(Double(now - last) / 1e9, maxCatchUpSec)
        while left > 0 {
            let step = min(left, stepSec)
            director.advance(step)
            left -= step
        }
    }

    /// 单元测试用：换时钟、清空导演和回合跟踪（订阅本身不换，已有的订阅照样收得到）。clock 传 nil 用默认时钟。
    static func resetForTest(clock newClock: (() -> Int64)? = nil) {
        lock.lock()
        defer { lock.unlock() }
        clock = newClock ?? defaultClock
        director = AffectiveDirector()
        tint = nil
        zen = false
        lastNanos = noTime
        seq = 0
        lastAction = .idle
        track = nil
        lastFinishedId = nil
        outbox = []
        if state.value != .idle { state.send(.idle) }
        if ttsSpeaking.value { ttsSpeaking.send(false) }
    }
}

/// 回复轻语的正文：电脑端 latest_assistant_reply_text + sync_reply_emotion_and_whisper。
/// 从最后一段往前找第一段「按 240 字清洗后不为空」的，再把它按 96 字清洗一遍作为轻语（两道清洗都照搬）。
/// segmentStarts 是新工具出现时的正文长度（UTF-16 下标），把整轮正文切成电脑端的一条条消息。整轮都没有正文就返回 nil。
func replyWhisperOf(text: String, segmentStarts: [Int]) -> String? {
    var end = utf16Length(text)
    for k in stride(from: segmentStarts.count, through: 0, by: -1) {
        let start = stageClamp(k == 0 ? 0 : segmentStarts[k - 1], 0, end)
        let latest = cleanReplyForSpeechOrWhisper(raw: utf16Substring(text, start, end), maxChars: 240)
        end = start
        if !latest.isEmpty {
            let w = cleanReplyForSpeechOrWhisper(raw: latest, maxChars: 96)
            return w.isEmpty ? nil : w
        }
    }
    return nil
}

/// 电脑端 clean_reply_for_speech_or_whisper（workspace/mod.rs:225-252）逐字移植：
/// - 去掉 ` * # > [ ] 六个符号；
/// - 空白（Rust 的 Unicode 空白，含换行、全角空格）折成一个空格，开头的空白不留；
/// - 攒够 maxChars 个字（按码点，同 Rust chars）就停，两头去空格；
/// - 原文（含被去掉的符号和空白）超过 maxChars 个字就在末尾加 "..."。
func cleanReplyForSpeechOrWhisper(raw: String, maxChars: Int) -> String {
    var out = String.UnicodeScalarView()
    var count = 0
    var prevSpace = false
    for cp in raw.unicodeScalars {
        switch cp.value {
        case 0x60, 0x2A, 0x23, 0x3E, 0x5B, 0x5D:
            continue
        default:
            break
        }
        if isRustWhitespace(cp) {
            if !prevSpace && count > 0 {
                out.append(" ")
                count += 1
            }
            prevSpace = true
        } else {
            out.append(cp)
            count += 1
            prevSpace = false
        }
        if count >= maxChars { break }
    }
    // 所有空白都已换成 ' '，Rust 的 trim() 在这里就等于只去两头的 ' '
    let scalars = Array(out)
    var a = 0
    var b = scalars.count
    while a < b && scalars[a] == " " { a += 1 }
    while b > a && scalars[b - 1] == " " { b -= 1 }
    var trimmedView = String.UnicodeScalarView()
    trimmedView.append(contentsOf: scalars[a..<b])
    let trimmed = String(trimmedView)
    return (raw.unicodeScalars.count > maxChars && !trimmed.isEmpty) ? trimmed + "..." : trimmed
}

/// Rust char::is_whitespace（Unicode White_Space）。和 Kotlin 的 isWhitespace 不同：含 U+0085，不含 U+001C–U+001F。
private func isRustWhitespace(_ cp: Unicode.Scalar) -> Bool {
    switch cp.value {
    case 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x20, 0x85, 0xA0, 0x1680, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000:
        return true
    case 0x2000...0x200A:
        return true
    default:
        return false
    }
}
