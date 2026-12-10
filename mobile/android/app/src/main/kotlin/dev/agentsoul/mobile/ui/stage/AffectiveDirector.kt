package dev.agentsoul.mobile.ui.stage

import kotlin.math.exp

/*
 * 声画情绪导演（D16）：电脑端 `native/agent-soul-desktop/src/affective.rs`（v2.6.1）的 AffectiveDirector 逐条移植，
 * 纯 Kotlin，不依赖 Android。
 *
 * - 6 态 + 待机、三种冷却（动作 4.5 秒、温情 18 秒、待拍板 6 秒）、只看最新增量短句（滑窗 48 字、句末标点截断旧句、
 *   不回扫全文）、温情关键词表、ask_user / request_approval 直接当待拍板、静谧、本机朗读、advance 的状态回落，
 *   公式、常数、动作 id、关键词、台词全部照抄电脑端。
 * - 电脑端的 Live2DAction 对应契约里的 [StageAction]；指令由 [StageMood] 编上 seq 后作为 [StageCue] 发出。
 * - 连续调制直接用契约里的 [AffectiveModulation]：gaze_bias[0] → gazeX、gaze_bias[1] → gazeY、nod_intensity → nod、
 *   blush_boost → blush、smile_boost → smile。
 * - 本类不加锁、不看钟：时间只由 [AffectiveDirector.advance] 推进（[StageMood] 按单调时钟分段喂进来），线程安全由 [StageMood] 负责。
 *
 * 为了和 Rust 逐字一致而做的处理（行为与电脑端相同）：
 * - 「字符」一律按 Unicode 码点数（Rust `chars()`），不按 UTF-16 单元，emoji 也算一个字；
 * - 小写只转 ASCII（Rust `to_ascii_lowercase`），不用 Kotlin 的 lowercase()（它会把开尔文符号 K 之类也转成 ASCII）；
 * - 动作轮换计数用 floorMod 取下标（Rust 是 usize 回绕），在能走到的次数内结果完全一样。
 */

/** 离散声画切换指令（affective.rs:100-107 `AffectiveDirective`）。 */
data class AffectiveDirective(
    val state: AffectiveState,
    /** 电脑端 `Live2DAction`。 */
    val action: StageAction,
    /** 动作 id（think_chin、wave_hello……）；null 表示只换姿态、不演动作。 */
    val motionId: String?,
    /** 轻语气泡里的一句话。 */
    val whisper: String?,
)

/**
 * 声画情绪闭环导演（affective.rs:109-550）。
 *
 * - 回合事件：[onTurnStart]、[onReasoningDelta]、[onToolWorking]、[onSpeakingDelta]、[onTurnSuccess]、
 *   [onNeedsApproval]、[onApprovalResolved]；外部状态：[setZenMode]、[onTtsSpeaking]。
 * - 时间：[advance] 推进逻辑时钟（单次最多 0.25 秒）并让短暂的欣喜 / 温情 / 诉说自然回落待机。
 * - 输出：[takeDirective] 取走待下发的离散指令（只有一个槽位，没取走就会被下一条覆盖，同电脑端）；
 *   [currentModulation] 给出当前帧的连续调制目标值（平滑在舞台端做，见 [approach]）。
 */
class AffectiveDirector {
    private var state = AffectiveState.Idle
    private var zenMode = false
    /** 预留充裕初始时钟偏移，保证首轮首次事件不被冷启动 0.0 误挡（affective.rs:147）。 */
    private var nowSec = 100.0
    private var stateEnteredSec = 100.0
    private var lastMotionSec = 0.0
    private var lastAffectionSec = 0.0
    private var lastApprovalSec = 0.0

    private val motionCooldownSec = DEFAULT_MOTION_COOLDOWN_SEC
    private val affectionCooldownSec = DEFAULT_AFFECTION_COOLDOWN_SEC
    private val approvalCooldownSec = DEFAULT_APPROVAL_COOLDOWN_SEC

    private var turnActive = false
    private var reasoningMotionFiredThisTurn = false
    private var affectionFiredThisTurn = false
    private var ttsSpeaking = false
    private var affectionCycle = 0
    private var successCycle = 0

    /** 只缓存最新增量短句（滑窗 ≤ 48 字，句末标点截断旧句，绝不扫全文）。 */
    private val recentDeltaBuf = StringBuilder()
    private var pendingDirective: AffectiveDirective? = null

    /** affective.rs:166-169。 */
    fun currentState(): AffectiveState = state

    /** affective.rs:171-174。 */
    fun isZenMode(): Boolean = zenMode

    /** 切换静谧：开启时立即收敛为端庄待机，并静默抑制所有新声画表演（affective.rs:176-193）。 */
    fun setZenMode(zen: Boolean) {
        if (zenMode == zen) return
        zenMode = zen
        if (zen) {
            state = AffectiveState.Idle
            stateEnteredSec = nowSec
            recentDeltaBuf.setLength(0)
            pendingDirective = AffectiveDirective(AffectiveState.Idle, StageAction.Idle, "free_idle", null)
        }
    }

    /**
     * 推进逻辑时钟（秒），让短暂的欣喜 / 温情 / 诉说在收尾后平滑回到待机（affective.rs:195-221）。
     * 单次最多前进 0.25 秒（电脑端的单帧安全夹紧）；手机上长间隔怎么喂见 [StageMood] 的 catchUp。
     */
    fun advance(dt: Float) {
        if (!dt.isFinite() || dt <= 0f) return
        nowSec += dt.coerceIn(0f, 0.25f).toDouble()
        if (zenMode) {
            state = AffectiveState.Idle
            return
        }
        val elapsedInState = nowSec - stateEnteredSec
        when {
            state == AffectiveState.Success && elapsedInState >= 4.2 && !ttsSpeaking -> backToIdle()
            state == AffectiveState.Affection && elapsedInState >= 4.5 && !turnActive && !ttsSpeaking -> backToIdle()
            state == AffectiveState.Speaking && !turnActive && !ttsSpeaking && elapsedInState >= 1.4 -> backToIdle()
        }
    }

    private fun backToIdle() {
        state = AffectiveState.Idle
        stateEnteredSec = nowSec
    }

    /** 取出待下发给舞台的离散指令（affective.rs:223-226）。 */
    fun takeDirective(): AffectiveDirective? {
        val d = pendingDirective
        pendingDirective = null
        return d
    }

    /** 当前帧的连续调制：视线偏置 / 朗读微点头 / 红晕 / 笑眼（affective.rs:228-283）。静谧时全为 0。 */
    fun currentModulation(): AffectiveModulation {
        if (zenMode) return AffectiveModulation.ZERO
        val age = (nowSec - stateEnteredSec).coerceAtLeast(0.0).toFloat()
        return when (state) {
            AffectiveState.Idle -> AffectiveModulation.ZERO
            // 托腮思索时眼神自然微上抬
            AffectiveState.Reasoning -> AffectiveModulation(gazeX = 0.16f, gazeY = 0.30f)
            // 专注微倾并轻微追视活跃工作区
            AffectiveState.ToolWorking -> AffectiveModulation(gazeX = -0.20f, gazeY = -0.14f)
            AffectiveState.Speaking -> AffectiveModulation(gazeX = 0f, gazeY = 0.02f, nod = 0.62f, blush = 0f, smile = 0.16f)
            AffectiveState.Success -> {
                val fade = (1f - age / 4.2f).coerceIn(0f, 1f)
                AffectiveModulation(gazeX = 0f, gazeY = 0.05f * fade, nod = 0f, blush = 0.18f * fade, smile = 0.72f * fade)
            }
            AffectiveState.Affection -> {
                val fade = (1f - age / 4.8f).coerceIn(0.25f, 1f)
                AffectiveModulation(
                    gazeX = 0f,
                    gazeY = 0.04f * fade,
                    nod = if (turnActive || ttsSpeaking) 0.38f else 0f,
                    blush = 0.68f * fade,
                    smile = 0.78f * fade,
                )
            }
            AffectiveState.NeedsApproval -> AffectiveModulation(gazeX = 0f, gazeY = 0.10f)
        }
    }

    /** 新一轮对话开始：重置本轮一次性计数与增量短句滑窗（affective.rs:285-291）。 */
    fun onTurnStart() {
        turnActive = true
        reasoningMotionFiredThisTurn = false
        affectionFiredThisTurn = false
        recentDeltaBuf.setLength(0)
    }

    /** 1. 深度思考增量：Reasoning → think_chin 托腮思索 + 视线微上抬（affective.rs:293-324）。 */
    fun onReasoningDelta(delta: String) {
        if (delta.isBlank()) return
        turnActive = true
        if (zenMode) return
        val enteredNewly = state != AffectiveState.Reasoning
        if (enteredNewly) {
            state = AffectiveState.Reasoning
            stateEnteredSec = nowSec
        }
        if (!reasoningMotionFiredThisTurn && canFireMotion()) {
            reasoningMotionFiredThisTurn = true
            lastMotionSec = nowSec
            pendingDirective = AffectiveDirective(AffectiveState.Reasoning, StageAction.Think, "think_chin", null)
        } else if (enteredNewly) {
            pendingDirective = AffectiveDirective(AffectiveState.Reasoning, StageAction.Think, null, null)
        }
    }

    /** 2. 执行工具：ToolWorking → 专注微倾 + 瞳孔微追视活跃区；ask_user / request_approval 直接当待拍板（affective.rs:326-348）。 */
    fun onToolWorking(toolName: String) {
        turnActive = true
        val lower = toolName.trim().asciiLowercase()
        if (lower == "ask_user" || lower.contains("ask_user") || lower.contains("request_approval")) {
            onNeedsApproval("有待拍板的确认问题，请查看对话区")
            return
        }
        if (zenMode) return
        val enteredNewly = state != AffectiveState.ToolWorking
        if (enteredNewly) {
            state = AffectiveState.ToolWorking
            stateEnteredSec = nowSec
            pendingDirective = AffectiveDirective(AffectiveState.ToolWorking, StageAction.Focus, null, null)
        }
    }

    /**
     * 3 & 5. 流式正文增量（affective.rs:350-405）：
     * - 只扫最新增量短句（滑窗 ≤ 48 字），命中温情 / 表扬信号且冷却已过时触发一次 Affection（每轮最多一次 + 18 秒冷却）；
     * - 其余常规吐字进入 Speaking（自然微点头）。
     */
    fun onSpeakingDelta(delta: String) {
        if (delta.isEmpty()) return
        turnActive = true
        pushRecentDelta(delta)
        if (zenMode) return

        if (!affectionFiredThisTurn && canFireAffection() && containsAffectionSignal(recentDeltaBuf)) {
            affectionFiredThisTurn = true
            lastAffectionSec = nowSec
            lastMotionSec = nowSec
            state = AffectiveState.Affection
            stateEnteredSec = nowSec
            val mid = AFFECTION_MOTIONS[Math.floorMod(affectionCycle, AFFECTION_MOTIONS.size)]
            affectionCycle += 1
            pendingDirective = AffectiveDirective(AffectiveState.Affection, StageAction.Happy, mid, null)
            return
        }

        // 正处于短时 Affection 展示期（< 3.2 秒）：不立刻把红晕 / 笑眼抹掉
        if (state == AffectiveState.Affection && (nowSec - stateEnteredSec) < 3.2) return

        if (state != AffectiveState.Speaking) {
            state = AffectiveState.Speaking
            stateEnteredSec = nowSec
            pendingDirective = AffectiveDirective(AffectiveState.Speaking, StageAction.Idle, null, null)
        }
    }

    /** 本机朗读状态同步：播报期间进入 Speaking 自然点头；不发指令（affective.rs:407-418）。 */
    fun onTtsSpeaking(active: Boolean) {
        val prev = ttsSpeaking
        ttsSpeaking = active
        if (zenMode) return
        if (active && !prev && state != AffectiveState.Affection && state != AffectiveState.NeedsApproval) {
            state = AffectiveState.Speaking
            stateEnteredSec = nowSec
        }
    }

    /**
     * 4. 回合结束（affective.rs:420-469）：正常完成 → Success（wave_hello / happy_cheer 轮换 + 笑眼）；
     * 异常中止或正在等拍板 → 不误播庆祝动作。
     */
    fun onTurnSuccess(hadErrorOrAbort: Boolean) {
        turnActive = false
        recentDeltaBuf.setLength(0)
        if (zenMode) {
            state = AffectiveState.Idle
            return
        }
        if (hadErrorOrAbort) {
            if (state != AffectiveState.NeedsApproval) {
                state = AffectiveState.Idle
                stateEnteredSec = nowSec
                pendingDirective = AffectiveDirective(AffectiveState.Idle, StageAction.Idle, null, null)
            }
            return
        }
        if (state == AffectiveState.NeedsApproval) return
        // 刚在本轮尾声展示过 Affection（< 3.5 秒）：保持温柔收尾，不抢镜打断
        if (state == AffectiveState.Affection && (nowSec - stateEnteredSec) < 3.5) return

        state = AffectiveState.Success
        stateEnteredSec = nowSec
        val motionId = if (canFireMotion()) {
            lastMotionSec = nowSec
            val mid = SUCCESS_MOTIONS[Math.floorMod(successCycle, SUCCESS_MOTIONS.size)]
            successCycle += 1
            mid
        } else {
            null
        }
        pendingDirective = AffectiveDirective(AffectiveState.Success, StageAction.Happy, motionId, null)
    }

    /** 6. 出现 ask_user / 待批准 → NeedsApproval（轻微警觉提醒，6 秒内重复的不再提醒）（affective.rs:471-504）。 */
    fun onNeedsApproval(reason: String) {
        if (zenMode) return
        if ((nowSec - lastApprovalSec) < approvalCooldownSec && state == AffectiveState.NeedsApproval) return
        lastApprovalSec = nowSec
        state = AffectiveState.NeedsApproval
        stateEnteredSec = nowSec
        val trimmed = reason.trim()
        val whisper = if (trimmed.isEmpty()) "有待拍板的事项，等待你的确认。" else trimmed.takeCodePoints(48)
        val motionId = if (canFireMotion()) {
            lastMotionSec = nowSec
            "point_explain"
        } else {
            null
        }
        pendingDirective = AffectiveDirective(AffectiveState.NeedsApproval, StageAction.Alert, motionId, whisper)
    }

    /** 拍板 / 审阅完成后解除 NeedsApproval（affective.rs:506-520）。 */
    fun onApprovalResolved() {
        if (state == AffectiveState.NeedsApproval) {
            state = AffectiveState.Idle
            stateEnteredSec = nowSec
            if (!zenMode) {
                pendingDirective = AffectiveDirective(AffectiveState.Idle, StageAction.Idle, null, null)
            }
        }
    }

    /** affective.rs:522-524。 */
    private fun canFireMotion(): Boolean = (nowSec - lastMotionSec) >= motionCooldownSec

    /** affective.rs:526-528。 */
    private fun canFireAffection(): Boolean = (nowSec - lastAffectionSec) >= affectionCooldownSec

    /** 维护最新增量短句滑窗：上一句已以句末标点或换行收尾就从新句开始，只留最后 48 个字（affective.rs:530-549）。 */
    private fun pushRecentDelta(delta: String) {
        val n = recentDeltaBuf.length
        if (n > 0 && recentDeltaBuf[n - 1] in SENTENCE_ENDS) recentDeltaBuf.setLength(0)
        recentDeltaBuf.append(delta)
        val charCount = recentDeltaBuf.codePointCount(0, recentDeltaBuf.length)
        if (charCount > RECENT_DELTA_WINDOW_CHARS) {
            val skip = charCount - RECENT_DELTA_WINDOW_CHARS
            recentDeltaBuf.delete(0, recentDeltaBuf.offsetByCodePoints(0, skip))
        }
    }

    companion object {
        /** 全局普通动作最小防抖间隔（秒）（affective.rs:15-16）。 */
        const val DEFAULT_MOTION_COOLDOWN_SEC = 4.5
        /** 温情表演专属防抖间隔（秒）（affective.rs:17-18）。 */
        const val DEFAULT_AFFECTION_COOLDOWN_SEC = 18.0
        /** 待拍板提醒防抖间隔（秒）（affective.rs:19-20）。 */
        const val DEFAULT_APPROVAL_COOLDOWN_SEC = 6.0
        /** 增量短句滑窗字符上限，绝不回扫整篇正文（affective.rs:21-22）。 */
        const val RECENT_DELTA_WINDOW_CHARS = 48

        /** 6 个活跃态（affective.rs:45-53；电脑端也没用到，照搬备查）。 */
        val ACTIVE_SIX: List<AffectiveState> = listOf(
            AffectiveState.Reasoning,
            AffectiveState.ToolWorking,
            AffectiveState.Speaking,
            AffectiveState.Success,
            AffectiveState.Affection,
            AffectiveState.NeedsApproval,
        )

        private val AFFECTION_MOTIONS = arrayOf("heart_hands", "wink_playful", "shy_fidget")
        private val SUCCESS_MOTIONS = arrayOf("wave_hello", "happy_cheer")
        private val SENTENCE_ENDS = charArrayOf('。', '！', '？', '!', '?', '\n')

        /** 温情 / 表扬 / 鼓励关键词（affective.rs:559-585，顺序照抄）。 */
        private val AFFECTION_KEYS = listOf(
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
        )

        /** 温情 / 表扬 / 鼓励信号检测，只作用于最新增量短句（affective.rs:552-587）。 */
        internal fun containsAffectionSignal(snippet: CharSequence): Boolean {
            val trimmed = snippet.trim()
            if (trimmed.isEmpty()) return false
            val lower = trimmed.toString().asciiLowercase()
            return AFFECTION_KEYS.any { lower.contains(it) }
        }
    }
}

/** 是否有任何一项明显非零（affective.rs:90-97 `is_active`；电脑端也没用到，照搬备查）。 */
fun AffectiveModulation.isActive(): Boolean =
    kotlin.math.abs(gazeX) > 1e-3f ||
        kotlin.math.abs(gazeY) > 1e-3f ||
        nod > 1e-3f ||
        blush > 1e-3f ||
        smile > 1e-3f

/**
 * 舞台端每帧把「当前显示的调制」向导演给的目标靠拢（电脑端 soulrig_stage.rs:3647-3658：k = 1 − e^(−7.5·dt)，五项同一个 k）。
 *
 * 电脑端的导演本身不做平滑：[AffectiveDirector.currentModulation] / [StageMood.modulation] 给的是目标值，
 * 切态时会跳变；舞台自己保存一份当前值，每帧 `cur = cur.approach(StageMood.modulation(), dt)`。
 * dt 不是有限正数时原样返回（电脑端没有这道判断；负 dt 会让 k 变负、越推越远，这里挡掉）。
 */
fun AffectiveModulation.approach(target: AffectiveModulation, dt: Float): AffectiveModulation {
    if (!dt.isFinite() || dt <= 0f) return this
    val k = 1f - exp(-7.5f * dt)
    return AffectiveModulation(
        gazeX = gazeX + (target.gazeX - gazeX) * k,
        gazeY = gazeY + (target.gazeY - gazeY) * k,
        nod = nod + (target.nod - nod) * k,
        blush = blush + (target.blush - blush) * k,
        smile = smile + (target.smile - smile) * k,
    )
}

/** Rust `to_ascii_lowercase`：只转 A–Z。 */
private fun String.asciiLowercase(): String {
    if (none { it in 'A'..'Z' }) return this
    val out = CharArray(length) { i ->
        val c = this[i]
        if (c in 'A'..'Z') c + ('a' - 'A') else c
    }
    return String(out)
}

/** Rust `chars().take(n).collect()`：按码点截前 n 个。 */
private fun String.takeCodePoints(n: Int): String =
    if (codePointCount(0, length) <= n) this else substring(0, offsetByCodePoints(0, n))
