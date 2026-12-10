package dev.agentsoul.mobile.ui.stage

import androidx.compose.ui.geometry.Offset
import kotlin.math.PI
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

/*
 * 灵境舞台的网格形变和小动作（纯逻辑，不碰 Android）。单图立绘现在用；下一步 MicroRig 接进舞台时复用 [StageMesh.displace]。
 *
 * 出处：电脑端 native/agent-soul-desktop/src/stage/micro_motion.rs（v2.6.1 @8dd2015）的 MicroMotionActor::step：
 * - 主网格形变（呼吸、视差、头部侧倾、底边钉死、边缘衰减）：2548-2632 行；常数是 50-52、66-77 行的默认值；
 * - 情绪点头：2415-2417、2559-2563 行；小动作的头部晃动：2569-2574 行；整身上弹：2556-2557、2624 行；
 * - 红晕：2506-2538 行（情绪调制、摸头计时、动作计时三路取最大，再平滑）；动作附带的红晕：2960-3041 行 trigger_motion。
 */

/**
 * 叠加位移，单位是立绘像素（和立绘宽高同一套），在 [StageMesh.displace] 里按部位加权：
 * - [headDx]、[headDy]：头部平移，乘头部权重（v < 0.10 全量，到 0.36 平滑降到 0），
 *   即电脑端 `motion_sway_x * head_env`、`nod_offset_y * head_env` 的位置（micro_motion.rs:2618-2622）；
 * - [tilt]：头部侧倾，v = 0 处为全量，往下线性减到脖子（v = 0.34）为 0，和视线带的头部侧倾同一形状；
 * - [bodyDx]、[bodyDy]：整身平移，即电脑端 `pose_bounce_y` 的位置；底边照样钉死，所以是「身子动、脚不动」。
 */
data class StageMeshOverlay(
    val headDx: Float = 0f,
    val headDy: Float = 0f,
    val tilt: Float = 0f,
    val bodyDx: Float = 0f,
    val bodyDy: Float = 0f,
) {
    operator fun plus(o: StageMeshOverlay) =
        StageMeshOverlay(headDx + o.headDx, headDy + o.headDy, tilt + o.tilt, bodyDx + o.bodyDx, bodyDy + o.bodyDy)

    operator fun times(k: Float) = StageMeshOverlay(headDx * k, headDy * k, tilt * k, bodyDx * k, bodyDy * k)

    companion object {
        val ZERO = StageMeshOverlay()
    }
}

/** 立绘在画布里的摆放：等比缩放、水平居中、脚底贴底（电脑端 stage/mod.rs 的 compute_grounded_contain_rect，bottom_reserve = 0）。 */
data class StagePortraitFit(val left: Float, val top: Float, val scale: Float, val width: Float, val height: Float)

/** 单图立绘的网格形变（micro_motion.rs:2548-2632）。 */
object StageMesh {
    /** 网格 12 列 × 16 行（micro_motion.rs:50-52）。 */
    const val GRID_COLS = 12
    const val GRID_ROWS = 16

    // 下面几个照 micro_motion.rs:66-77 的默认值
    const val BREATH_AMP_Y = 0.0052f
    const val BREATH_AMP_X = 0.0065f
    const val BREATH_PERIOD_SEC = 3.8f
    const val PARALLAX_PX_X = 13.5f
    const val PARALLAX_PX_Y = 8.5f

    /** 底部羽化：最下面 8.5% 渐隐（电脑端 feather_uv 0.085）。 */
    const val FEATHER_UV = 0.085f

    /** 把 [imgW]×[imgH] 的立绘放进 [viewW]×[viewH] 的画布：等比缩放、水平居中、脚底贴底。 */
    fun fit(viewW: Float, viewH: Float, imgW: Float, imgH: Float): StagePortraitFit {
        val fit = min(viewW / imgW, viewH / imgH)
        val dw = imgW * fit
        val dh = imgH * fit
        return StagePortraitFit(left = (viewW - dw) / 2f, top = viewH - dh, scale = fit, width = dw, height = dh)
    }

    /**
     * 立绘上一点的位移（立绘像素，还没乘缩放）。[u]、[v] 是立绘归一化坐标，可以是任意点，不限网格顶点。
     *
     * - [cw]、[ch]：立绘宽高（像素）；
     * - [breathPhase]：呼吸相位（弧度，0..2π）；
     * - [gazeX]、[gazeY]：平滑后的视线，+x 向右、+y 向上，大致在 [-1, 1]；
     * - [scale]：动效系数，Full 1、Reduced 0.35、Off 0（电脑端同样乘这个系数）；
     * - [overlay]：叠加位移（调用方已乘动效系数）。全为 0 时，结果和重构前 SoulStage 里的公式逐位相同（见 StageMeshTest）。
     */
    fun displace(
        u: Float,
        v: Float,
        cw: Float,
        ch: Float,
        breathPhase: Float,
        gazeX: Float,
        gazeY: Float,
        scale: Float,
        overlay: StageMeshOverlay = StageMeshOverlay.ZERO,
    ): Offset {
        // 非对称胸廓呼吸波形（吸气快、呼气慢），乘动效系数
        val raw = sin(breathPhase - 0.24f * sin(breathPhase))
        val breath = raw * scale
        val pxX = PARALLAX_PX_X * scale
        val pxY = PARALLAX_PX_Y * scale
        // 底边 v ∈ [0.86, 1] 平滑钉死，立绘落地不漂
        val pinBottom = 1f - smoothstep(0.86f, 1f, v)
        // 胸肩呼吸纵向包络（峰值在 v = 0.34）
        val dvChest = (v - 0.34f) / 0.19f
        val chestVEnv = exp(-dvChest * dvChest)
        // 头部权重：v < 0.10 全量，到 0.36 平滑降到 0
        val headEnv = 1f - smoothstep(0.10f, 0.36f, v)
        // 胸廓横向包络（中心 u = 0.49，略带侧身）
        val duChest = (u - 0.49f) / 0.28f
        val chestW = chestVEnv * exp(-duChest * duChest)
        // 四周边缘衰减，视差不拉扯画布外框
        val borderSoft = 0.45f + 0.55f * sqrt((4f * u * (1f - u)).coerceIn(0f, 1f))
        val dxBreath = (u - 0.49f) * cw * BREATH_AMP_X * chestW * breath
        val dyBreath = -ch * BREATH_AMP_Y * (0.78f * chestW + 0.32f * headEnv) * breath
        // 2.5D 伪深度视差
        val depthFocus = (0.35f + 0.65f * (1f - min(hypot(u - 0.5f, (v - 0.28f) * 0.8f), 1f))) * borderSoft
        val dxPar = gazeX * 0.65f * pxX * depthFocus
        val dyPar = -gazeY * 0.65f * pxY * depthFocus
        // 头部随视线侧倾：离脖子越高偏得越多
        val neck = maxOf(0.34f - v, 0f)
        val headTilt = neck * gazeX * (cw * 0.008f) * borderSoft * scale
        // 叠加位移放在最后加：全为 0 时加的是 +0f，不改变前面的和
        val ox = overlay.headDx * headEnv + overlay.tilt * (neck / 0.34f) * borderSoft + overlay.bodyDx
        val oy = overlay.headDy * headEnv + overlay.bodyDy
        return Offset((dxBreath + dxPar + headTilt + ox) * pinBottom, (dyBreath + dyPar + oy) * pinBottom)
    }

    fun smoothstep(e0: Float, e1: Float, x: Float): Float {
        val t = ((x - e0) / (e1 - e0)).coerceIn(0f, 1f)
        return t * t * (3f - 2f * t)
    }
}

/**
 * 单图能近似的小动作：电脑端的 3D / 分层动作在网格层面的替身。[durationSec] 都 ≤ 1.5 秒，结束时位移回到 0。
 * 幅度参照电脑端：头部晃动 cw × 0.008（micro_motion.rs:2571）、点头 ch × 0.0038（2560）；
 * 上弹比电脑端的 pose 弹跳（ch × 0.0055，2556 行）略大，手机舞台小，太小看不出来。
 */
enum class StageMotionKind(val durationSec: Float) {
    /** think_chin：头微侧、视线上抬。 */
    Think(1.5f),

    /** wave_hello / happy_cheer：轻快上弹两下。 */
    Hop(0.7f),

    /** heart_hands / shy_fidget / wink_playful：左右轻晃（红晕另记）。 */
    Sway(1.4f),

    /** point_explain：头往前点一下。 */
    Point(0.6f),

    /** 警觉（指令的 action 是 Alert）：快速小幅抖一下。 */
    Shake(0.5f),

    /** butterfly_twirl（点发饰）：发饰轻颤，头部快速小晃。 */
    Twirl(1.0f),

    /** 点身体（电脑端旧热点 Body，live2d.rs:1158-1173）：身子轻晃、小弹一下。 */
    BodySway(1.2f),
}

/** 小动作某一时刻的样子：叠加位移（立绘像素，没乘动效系数）和额外的视线偏置（+y 向上）。 */
data class StageMotionSample(val overlay: StageMeshOverlay, val gazeX: Float = 0f, val gazeY: Float = 0f) {
    companion object {
        val NONE = StageMotionSample(StageMeshOverlay.ZERO)
    }
}

/** 动作 id → 小动作；动作附带的红晕。动作 id 照电脑端（affective.rs、micro_motion.rs:2960-3041）。 */
object StageMotions {
    private const val PI_F = PI.toFloat()
    private const val TAU_F = (2.0 * PI).toFloat()
    private const val HOP_SEC = 0.35f

    private fun norm(motionId: String?): String = motionId?.trim()?.lowercase().orEmpty()

    /** 动作 id → 小动作；回正指令和不认识的 id 返回 null（契约：舞台不认识的就不演）。 */
    fun kindOf(motionId: String?): StageMotionKind? = when (norm(motionId)) {
        "think_chin", "think", "think_curious" -> StageMotionKind.Think
        "wave_hello", "happy_cheer", "happy", "bow_greet" -> StageMotionKind.Hop
        "heart_hands", "shy_fidget", "shy", "wink_playful", "wink", "head_pat", "cheek_poke" -> StageMotionKind.Sway
        "point_explain" -> StageMotionKind.Point
        "alert", "alert_spark" -> StageMotionKind.Shake
        "butterfly_twirl", "butterfly" -> StageMotionKind.Twirl
        "body_sway" -> StageMotionKind.BodySway
        else -> null
    }

    /** 回正：free_idle（电脑端进入静谧时下发），以及 micro_motion.rs:2953 认的 idle / reset。 */
    fun isReset(motionId: String?): Boolean = norm(motionId) in setOf("free_idle", "idle", "reset")

    /** 动作附带的「摸头红晕」秒数（micro_motion.rs:2971-2974：shy_fidget → pat_blush_timer 2.8）。 */
    fun patBlushSec(motionId: String?): Float = when (norm(motionId)) {
        "shy_fidget", "shy" -> 2.8f
        else -> 0f
    }

    /**
     * 动作附带的「动作红晕」秒数（micro_motion.rs:2961-2964 happy_cheer / wave_hello 1.8；3018-3022 wink_playful 1.5）。
     * heart_hands 在电脑端单图上走默认分支、不脸红；手机按「比心 → 红晕」给 1.8 秒。
     */
    fun actionBlushSec(motionId: String?): Float = when (norm(motionId)) {
        "happy_cheer", "happy", "wave_hello", "heart_hands" -> 1.8f
        "wink_playful", "wink" -> 1.5f
        else -> 0f
    }

    /** 动作开始后 [t] 秒的样子；[dir] = ±1 决定先往哪边。[t] 超出时长返回 [StageMotionSample.NONE]。 */
    fun sample(kind: StageMotionKind, t: Float, cw: Float, ch: Float, dir: Float = 1f): StageMotionSample {
        if (!(t >= 0f) || t >= kind.durationSec) return StageMotionSample.NONE
        val s = if (dir < 0f) -1f else 1f
        return when (kind) {
            StageMotionKind.Think -> {
                val env = StageMesh.smoothstep(0f, 0.3f, t) * (1f - StageMesh.smoothstep(0.9f, 1.5f, t))
                StageMotionSample(StageMeshOverlay(tilt = -s * cw * 0.006f * env), gazeY = 0.35f * env)
            }
            StageMotionKind.Hop -> {
                val h = if (t < HOP_SEC) sin(PI_F * t / HOP_SEC) else 0.6f * sin(PI_F * (t - HOP_SEC) / HOP_SEC)
                StageMotionSample(StageMeshOverlay(bodyDy = -ch * 0.0075f * h))
            }
            StageMotionKind.Sway -> {
                val env = 1f - StageMesh.smoothstep(0.35f, 1.4f, t)
                StageMotionSample(StageMeshOverlay(headDx = s * cw * 0.008f * sin(TAU_F * t / 0.7f) * env))
            }
            StageMotionKind.Point -> StageMotionSample(StageMeshOverlay(headDy = ch * 0.006f * sin(PI_F * t / 0.6f)))
            StageMotionKind.Shake ->
                StageMotionSample(StageMeshOverlay(bodyDx = s * cw * 0.004f * sin(TAU_F * t / 0.11f) * (1f - t / 0.5f)))
            StageMotionKind.Twirl -> {
                val env = 1f - StageMesh.smoothstep(0.2f, 1.0f, t)
                StageMotionSample(StageMeshOverlay(headDx = s * cw * 0.005f * sin(TAU_F * t / 0.4f) * env))
            }
            StageMotionKind.BodySway -> {
                val sway = s * cw * 0.006f * sin(TAU_F * t / 0.9f) * (1f - StageMesh.smoothstep(0.3f, 1.2f, t))
                val hop = if (t < 0.45f) -ch * 0.004f * sin(PI_F * t / 0.45f) else 0f
                StageMotionSample(StageMeshOverlay(bodyDx = sway, bodyDy = hop))
            }
        }
    }
}

/** 一帧的结果：叠加位移（已乘动效系数）、视线偏置（情绪调制 + 小动作，+y 向上，未夹）、红晕 [0, 1]。 */
data class StageMotionFrame(val overlay: StageMeshOverlay, val gazeX: Float, val gazeY: Float, val blush: Float)

/**
 * 舞台上的小动作、情绪点头和红晕：点按和情绪指令共用一套。只在主线程用。
 * 时钟只在 [step] 里走；动效关闭时舞台不逐帧调 [step]，什么都不演。
 */
class StageMotionPlayer {
    private class Running(val kind: StageMotionKind, val start: Float, val dir: Float, val fromCue: Boolean) {
        var releaseAt = Float.NaN
    }

    /** 红晕计时（秒）：摸头类 pat（最后 0.65 秒淡出）、动作类 action（最后 0.5 秒淡出，峰值 0.85）——micro_motion.rs:2510-2511。 */
    private class BlushTimers {
        var pat = 0f
        var action = 0f

        fun tick(dt: Float) {
            pat = max(0f, pat - dt)
            action = max(0f, action - dt)
        }

        fun level(): Float = max(StageMesh.smoothstep(0f, 0.65f, pat), StageMesh.smoothstep(0f, 0.5f, action) * 0.85f)

        /** 只留淡出段：剩下的时间截到淡出段的长度，自然收掉。 */
        fun settle() {
            pat = min(pat, 0.65f)
            action = min(action, 0.5f)
        }

        fun clear() {
            pat = 0f
            action = 0f
        }
    }

    private val running = ArrayList<Running>(MAX_RUNNING)
    private val tapBlush = BlushTimers()
    private val cueBlush = BlushTimers()
    private var clock = 0f
    private var mod = AffectiveModulation.ZERO
    private var nodPhase = 0f
    private var blush = 0f

    /** 正在演的动作数。 */
    val runningCount: Int get() = running.size

    /** 按动作 id 演一次：回正指令收掉所有动作；不认识的 id 不演。[fromCue] 区分情绪指令和点按（回到待机时只收前者）。 */
    fun play(motionId: String?, dir: Float = 1f, fromCue: Boolean = false) {
        if (StageMotions.isReset(motionId)) {
            release()
            return
        }
        StageMotions.kindOf(motionId)?.let { play(it, dir, fromCue) }
        val timers = if (fromCue) cueBlush else tapBlush
        timers.pat = max(timers.pat, StageMotions.patBlushSec(motionId))
        timers.action = max(timers.action, StageMotions.actionBlushSec(motionId))
    }

    /** 演一个小动作；同一种正在演就从头再来（电脑端换播也是从头），不叠两份。 */
    fun play(kind: StageMotionKind, dir: Float = 1f, fromCue: Boolean = false) {
        running.removeAll { it.kind == kind }
        if (running.size >= MAX_RUNNING) running.removeAt(0)
        running.add(Running(kind, clock, if (dir < 0f) -1f else 1f, fromCue))
    }

    /** 摸头 / 戳脸的红晕（电脑端 pat_blush_timer，micro_motion.rs:3074、3093）。 */
    fun blush(seconds: Float) {
        if (seconds > 0f) tapBlush.pat = max(tapBlush.pat, seconds)
    }

    /** 回正（free_idle）：所有动作 0.25 秒内淡出，红晕计时清零（显示中的红晕照常平滑褪去）。 */
    fun release() {
        for (r in running) if (r.releaseAt.isNaN()) r.releaseAt = clock
        tapBlush.clear()
        cueBlush.clear()
    }

    /** 情绪回到待机（只改 state、不发指令）：情绪指令带来的动作淡出、红晕走完淡出段；点按的反应照常演完。 */
    fun settle() {
        for (r in running) if (r.fromCue && r.releaseAt.isNaN()) r.releaseAt = clock
        cueBlush.settle()
    }

    /** 全部清掉（动效关成 Off 时）。 */
    fun clear() {
        running.clear()
        tapBlush.clear()
        cueBlush.clear()
        mod = AffectiveModulation.ZERO
        nodPhase = 0f
        blush = 0f
    }

    /**
     * 推进 [dt] 秒。[target] 是 StageMood.modulation() 当前给的目标值（切态时会跳，这里自己平滑）；
     * [cw]、[ch] 是立绘宽高（像素）；[scale] 是动效系数，叠加位移整体乘它（Reduced 0.35）。
     */
    fun step(dt: Float, target: AffectiveModulation, cw: Float, ch: Float, scale: Float): StageMotionFrame {
        val d = if (dt.isFinite()) dt.coerceIn(0f, 0.1f) else 0f
        // 没有动作在演时把秒表归零，免得长时间运行后浮点精度不够
        if (running.isEmpty()) clock = 0f
        clock += d
        tapBlush.tick(d)
        cueBlush.tick(d)
        mod = smoothToward(mod, target, d)
        // 情绪点头（micro_motion.rs:2415-2417：nod_phase 每秒 3.5 弧度）
        if (mod.nod > 0.01f) nodPhase = (nodPhase + NOD_RAD_PER_SEC * d) % TAU
        var ov = StageMeshOverlay.ZERO
        var gx = mod.gazeX
        var gy = mod.gazeY
        val iter = running.iterator()
        while (iter.hasNext()) {
            val r = iter.next()
            val fade = if (r.releaseAt.isNaN()) 1f else 1f - StageMesh.smoothstep(0f, RELEASE_SEC, clock - r.releaseAt)
            val t = clock - r.start
            if (t >= r.kind.durationSec || fade <= 0f) {
                iter.remove()
                continue
            }
            val s = StageMotions.sample(r.kind, t, cw, ch, r.dir)
            ov += s.overlay * fade
            gx += s.gazeX * fade
            gy += s.gazeY * fade
        }
        // 点头幅度 nod × ch × 0.0038，乘头部权重（micro_motion.rs:2559-2563、2622）
        if (mod.nod > 0.01f) ov += StageMeshOverlay(headDy = mod.nod * (ch * 0.0038f) * sin(nodPhase))
        // 红晕：情绪调制、点按、情绪指令三路取最大，再按 1 − e^(−10·dt) 平滑（micro_motion.rs:2506-2538）
        val want = maxOf(mod.blush.coerceIn(0f, 1f), tapBlush.level(), cueBlush.level())
        blush += (want - blush) * (1f - exp(-10f * d))
        return StageMotionFrame(ov * scale, gx, gy, blush)
    }

    private companion object {
        const val MAX_RUNNING = 4
        const val RELEASE_SEC = 0.25f
        const val NOD_RAD_PER_SEC = 3.5f
        const val TAU = (2.0 * PI).toFloat()
    }
}

/**
 * 情绪调制朝目标指数平滑：StageMood.modulation() 给的是目标值，切态时会跳。
 * 时间常数约 0.29 秒（电脑端 soulrig_stage.rs:3647-3658 用 7.5/秒，约 0.13 秒；手机按主会话要求放慢到 0.25–0.4 秒之间）。
 * 合并时主会话会换成情绪导演提供的 approach()。
 */
private fun smoothToward(cur: AffectiveModulation, target: AffectiveModulation, dt: Float): AffectiveModulation {
    val k = 1f - exp(-MOD_SMOOTH_PER_SEC * dt)
    fun f(c: Float, t: Float) = if (t.isFinite()) c + (t - c) * k else c
    return AffectiveModulation(
        gazeX = f(cur.gazeX, target.gazeX),
        gazeY = f(cur.gazeY, target.gazeY),
        nod = f(cur.nod, target.nod),
        blush = f(cur.blush, target.blush),
        smile = f(cur.smile, target.smile),
    )
}

private const val MOD_SMOOTH_PER_SEC = 3.5f
