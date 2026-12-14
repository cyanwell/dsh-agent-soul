package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.ui.stage.microrig.MicroRigInput
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin

/*
 * 鲸歌 MicroRig 接进舞台的纯逻辑（不碰 Android，JVM 可测）：口型、导演指令和情绪态 → 演员每帧输入。
 * 画法、加载、手势在 SoulStage.kt；演员本身在 ui/stage/microrig/。
 */

/**
 * 口型开合 0..1（电脑端 live2d.rs 的 mouth_val，交给演员当 lip_energy）。两路来源，照电脑端：
 *
 * 1. **流式说话 / 朗读**（[step] 的 streaming = true）：live2d.rs:886-923 drive_streaming_lip_sync 的多频音节包络
 *    （主音节 8.2、次共振峰 13.7、语流起伏 2.55 弧度/秒）。
 *    - 有意和电脑端不同：电脑端的能量来自正文增量（workspace/mod.rs:2393-2402：每段增量按字数、有没有标点给 0.46–0.96，
 *      流式时每秒 3.2 衰减），舞台这里拿不到增量，用电脑端自己在「能量未知」时的兜底值 0.62（live2d.rs:890-898）。
 *      朗读时电脑端用 PCM 电平（soulrig_stage.rs:2930），手机系统 TTS 拿不到电平，同样走这套包络。
 * 2. **说台词**：电脑端 speak()（点按轻语、换姿态时的 7 态台词）把 talk_until 推到最多 2.6 秒后（live2d.rs:1053-1058），
 *    期间按 live2d.rs:1624-1630 的包络开合；show_bubble_silent（导演轻语、回复轻语）不张嘴。舞台调 [talk]。
 *
 * 静谧 / 动效 Off：舞台不推进、口型为 0（调 [reset]）。
 */
class StageLipSync {
    /** 当前开合 0..1。 */
    var mouth = 0f
        private set

    private var energy = 0f
    private var phase = 0f
    private var clock = 0f
    private var talkUntil = 0f

    /** 说一句台词：嘴跟着动 [seconds] 秒，至少 1.2、最多 2.6（live2d.rs:1054-1055）。 */
    fun talk(seconds: Float) {
        if (!seconds.isFinite()) return
        talkUntil = max(talkUntil, clock + min(max(seconds, 1.2f), 2.6f))
    }

    /** 推进 [dt] 秒，返回本帧开合。[streaming] 为 true 表示正在流式说话或朗读。 */
    fun step(dt: Float, streaming: Boolean): Float {
        val d = if (dt.isFinite() && dt > 0f) dt.coerceIn(0.001f, 0.05f) else 1f / 60f
        clock += d
        if (streaming) {
            // live2d.rs:889-912
            energy += (SPEECH_ENERGY_FALLBACK - energy) * (1f - exp(-d * 12f))
            phase += d
            val syllable = sin(phase * 8.2f) * 0.5f + 0.5f
            val overtone = sin(phase * 13.7f + 0.9f) * 0.5f + 0.5f
            val cadence = 0.35f + 0.65f * (sin(phase * 2.55f + 0.4f) * 0.5f + 0.5f).pow(0.65f)
            val target = (energy * cadence * (0.28f + 0.52f * syllable + 0.20f * overtone)).coerceIn(0.06f, 0.96f)
            mouth += (target - mouth) * (1f - exp(-d * 16.5f))
        } else {
            val decay = 1f - exp(-d * 13.5f)
            energy += (0f - energy) * decay
            if (clock < talkUntil) {
                // live2d.rs:1624-1630：说台词时的开合
                val p = clock
                val env = (0.35f + 0.65f * (sin(p * 3.1f) * 0.5f + 0.5f)) *
                    (0.34f + 0.46f * (sin(p * 9.8f) * 0.5f + 0.5f) + 0.20f * (cos(p * 15.2f) * 0.5f + 0.5f))
                mouth += (env.coerceIn(0.08f, 0.88f) - mouth) * (1f - exp(-d * 14.5f))
            } else {
                mouth += (0f - mouth) * decay
                if (mouth < 0.005f) mouth = 0f
            }
        }
        // 闭上嘴、也不在说的时候把相位和秒表归零，免得长时间运行后浮点精度不够（电脑端不归零）
        if (!streaming && mouth == 0f && clock >= talkUntil) {
            phase = 0f
            clock = 0f
            talkUntil = 0f
        }
        return mouth
    }

    fun reset() {
        mouth = 0f
        energy = 0f
        phase = 0f
        clock = 0f
        talkUntil = 0f
    }

    private companion object {
        /** 电脑端 drive_streaming_lip_sync 在能量未知（≤ 0.01）时用的值（live2d.rs:890-898）。 */
        const val SPEECH_ENERGY_FALLBACK = 0.62f
    }
}

/**
 * 情绪导演 → 鲸歌演员的每帧输入（电脑端 main.rs:8227-8248 sync_companion_input：导演的调制 + 立绘姿态 + 情绪态，
 * 经 stage/mod.rs:209-237 StageAffectiveInput::from_live2d 交给演员）。只在主线程用。
 */
class StageRigDriver {
    /** 立绘姿态：取最近一条指令的（电脑端 live2d_state.action 由 set_action(dir.action) 设）。 */
    var action = StageAction.Idle
        private set

    /** 平滑后的情绪调制（导演给的是目标值，切态时会跳；用导演提供的 approach，同电脑端 soulrig_stage.rs:3647-3658）。 */
    var modulation = AffectiveModulation.ZERO
        private set

    val lip = StageLipSync()

    /**
     * 收到一条导演指令：记下姿态，返回要交给 `actor.triggerMotion` 的动作 id（没有就 null）。
     * - 回正指令（free_idle 等）不交给演员：鲸歌没有姿态差分，演员把不认识的 id 当成「眨一下 + 轻晃」，回正反而会动一下；
     * - 待拍板（Alert）没带动作时（导演动作冷却中）交 "alert"：演员走通用分支（眨一下、身子一缩、挂件一抖），当作「警觉」。
     *   电脑端单图 / 分层演员不接导演的动作（main.rs:8215-8216 只交给 SoulRig），这是手机为了「警觉」看得出来补的。
     */
    fun onCue(cue: StageCue): String? {
        action = cue.action
        val m = cue.motion?.trim().orEmpty()
        return when {
            m.isNotEmpty() -> m.takeUnless { StageMotions.isReset(it) }
            cue.action == StageAction.Alert -> "alert"
            else -> null
        }
    }

    /**
     * 情绪态变了（开始朗读、回到待机只改 state、不发指令）。回到待机时姿态也回待机：
     * 有意和电脑端不同——电脑端立绘姿态要等下一条指令才换，欣喜之后会一直保持开心的笑眼；手机按主会话要求在回到待机时自然收掉。
     */
    fun onState(state: AffectiveState) {
        if (state == AffectiveState.Idle) action = StageAction.Idle
    }

    /**
     * 推进一帧，给出演员输入。
     * - [target]：StageMood.modulation() 这一帧的目标值；[state]：StageMood.state；[ttsSpeaking]：正在朗读；
     * - [fingerX] / [fingerY]：长按跟手时手指对应的视线（-1..1，+y 向上），null 表示没在跟手。跟手时以手指为准，
     *   不叠导演的视线偏置；没跟手时视线目标是 0，演员自己加上调制里的偏置再平滑（micro_motion.rs:2467-2475）；
     * - [scale]：动效系数。0 时口型清零（舞台 Off 档本来就不逐帧推进）。
     */
    fun frame(
        dt: Float,
        target: AffectiveModulation,
        state: AffectiveState,
        ttsSpeaking: Boolean,
        fingerX: Float?,
        fingerY: Float?,
        scale: Float,
    ): MicroRigInput {
        modulation = modulation.approach(target, dt)
        val streaming = state == AffectiveState.Speaking || ttsSpeaking
        val mouth = if (scale > 0f) {
            lip.step(dt, streaming)
        } else {
            lip.reset()
            0f
        }
        val fx = fingerX
        val fy = fingerY
        val following = fx != null && fy != null
        return MicroRigInput(
            gazeX = if (fx != null && fy != null) fx else 0f,
            gazeY = if (fx != null && fy != null) fy else 0f,
            speechEnergy = mouth,
            // 电脑端 from_live2d：speaking = streaming_speaking || mouth_val > 0.015
            speaking = (streaming && scale > 0f) || mouth > 0.015f,
            modulation = if (following) modulation.copy(gazeX = 0f, gazeY = 0f) else modulation,
            action = action,
            affectiveState = state,
            motionScale = scale,
        )
    }
}
