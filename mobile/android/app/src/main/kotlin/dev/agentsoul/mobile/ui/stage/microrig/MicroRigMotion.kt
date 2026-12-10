package dev.agentsoul.mobile.ui.stage.microrig

import dev.agentsoul.mobile.ui.stage.AffectiveModulation
import dev.agentsoul.mobile.ui.stage.AffectiveState
import dev.agentsoul.mobile.ui.stage.StageAction
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.floor
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.sin
import kotlin.math.sqrt
import kotlin.math.withSign

/*
 * 鲸歌分层微动（D03）的纯逻辑层：眨眼、口型、笑眼、红晕、虹膜追视、二阶弹簧挂件、点按互动、主网格变形，
 * 以及「合成图哪里要重画」的判断。不碰 android.*，全部能在 JVM 上单测；Bitmap 合成在 MicroRigActor.kt。
 *
 * 公式与常数照抄电脑端 `native/agent-soul-desktop/src/stage/micro_motion.rs`（v2.6.1 @8dd2015）的
 * MicroMotionActor：step（第 2390–2835 行）、update_blink（2097–2128）、roi_layer_opacity（2130–2205）、
 * compute_iris_gaze_offset_px（2060–2084）、build_appendage_batch（2246–2311）、trigger_motion（2946–3041）、
 * hit_test_and_interact（3043–3152）、SecondOrderSpring2D（517–565）。
 *
 * 和电脑端有意不同的地方（都在对应位置的注释里写明）：
 * - 动效档 Off（motionScale = 0）停在基础姿态：不眨眼、弹簧挂件不摆、口型闭合、笑眼红晕归零。电脑端 Off 时口型仍会动、
 *   眨眼状态也照算（只是不再连续重绘）；手机端按 D03 的要求一律静止。手机端的「静谧」就是 Off，所以不再单独有 zen_scale；
 * - 不做姿态差分 / 过渡切片（pose_variants，v3 / v4 功能）：鲸歌容器里没有，清单照样解析、校验路径，演员不切姿态；
 * - 环境光色乘、底部羽化留给舞台（SoulStage 已有底部羽化）。
 */

/** 主网格 12 列 × 16 行，13 × 17 个顶点（第 49–52 行）。 */
const val MESH_COLS = 12
const val MESH_ROWS = 16

/** 弹簧挂件细分 4 × 4，5 × 5 个顶点（第 53–54 行 PATCH_SUBDIV）。 */
const val SPRING_MESH_COLS = 4
const val SPRING_MESH_ROWS = 4

/** 弹簧挂件纹理的边缘羽化（第 2308 行 feather_uv: 0.02）。 */
const val SPRING_FEATHER_UV = 0.02f

/** 贴片的 feather_uv 绘制时夹到这个上限（第 2241 行）。 */
const val MAX_PATCH_FEATHER_UV = 0.45f

/** Rust `std::f32::consts::TAU`。 */
private const val TAU = 6.2831855f

/** 低于这个不透明度的贴片 / 挂件不画（第 2692、2812 行的 0.004）。 */
private const val MIN_DRAW_OPACITY = 0.004f

/**
 * 每帧输入（对应电脑端 `StageAffectiveInput`，stage/mod.rs 第 169–204 行）。
 * - [gazeX] / [gazeY]：视线目标 -1..1，+x 向右、+y 向上；演员内部再按 8.5/s 指数平滑；
 * - [speechEnergy]：说话能量 0..1（电脑端 lip_energy），决定口型档位；
 * - [speaking]：正在说话（电脑端 speaking），推进下颌律动的相位；能量 > 0.02 时也会推进；
 * - [modulation]：情绪导演的连续调制：笑眼、红晕、视线偏置、点头；
 * - [action] / [affectiveState]：当前姿态与情绪。Happy / Butterfly 笑眼兜底、Sleepy / Think / 思索半闭眼、呼吸快慢；
 * - [motionScale]：动效系数，1 = Full、0.35 = Reduced、0 = Off（Off 停在基础姿态，见 [MicroRigMotion.step]）。
 *
 * 点按、动作带来的弹簧冲量不放在这里：电脑端是两个一次性入口，这里同样是 [MicroRigMotion.interact] 和
 * [MicroRigMotion.triggerMotion]，避免舞台忘了清零、每帧重复加冲量。
 */
data class MicroRigInput(
    val gazeX: Float = 0f,
    val gazeY: Float = 0f,
    val speechEnergy: Float = 0f,
    val speaking: Boolean = false,
    val modulation: AffectiveModulation = AffectiveModulation.ZERO,
    val action: StageAction = StageAction.Idle,
    val affectiveState: AffectiveState = AffectiveState.Idle,
    val motionScale: Float = 1f,
)

/** 点中热区的结果（电脑端 StageHitOutcome，stage/mod.rs 第 248–255 行）：[whisper] 是这次轮到的轻语原文。 */
data class MicroHitOutcome(
    val regionId: String,
    val label: String,
    val motionId: String?,
    val whisper: String?,
)

/**
 * 二阶阻尼弹簧振子（第 517–565 行 SecondOrderSpring2D）：半隐式欧拉，按 8ms 自动分子步（最多 16 步），
 * 任意低帧率下都不发散。x 轴存摆角（度），y 轴存末端弯曲（像素）。
 */
class SecondOrderSpring2D(freqHz: Float, dampingRatio: Float) {
    val freqHz: Float = freqHz.coerceIn(0.25f, 12f)
    val dampingRatio: Float = dampingRatio.coerceIn(0.08f, 2f)
    var posX = 0f
    var posY = 0f
    var velX = 0f
    var velY = 0f

    /** 冲量直接加到速度上，速度夹在 ±45（第 536–539 行）。 */
    fun injectImpulse(vx: Float, vy: Float) {
        velX = (velX + vx).coerceIn(-45f, 45f)
        velY = (velY + vy).coerceIn(-45f, 45f)
    }

    /** 朝 (targetX, targetY) 推进 [dtRaw] 秒；dt 非有限或 ≤ 0 时不动，否则夹到 0.0005..0.10（第 541–560 行）。 */
    fun step(targetX: Float, targetY: Float, dtRaw: Float) {
        if (!dtRaw.isFinite() || dtRaw <= 0f) return
        val total = dtRaw.coerceIn(0.0005f, 0.10f)
        val omega = TAU * freqHz
        val k = omega * omega
        val c = 2f * dampingRatio * omega
        val substeps = ceil(total / 0.008f).toInt().coerceIn(1, 16)
        val h = total / substeps
        repeat(substeps) {
            val fx = k * (targetX - posX) - c * velX
            velX += fx * h
            posX += velX * h
            val fy = k * (targetY - posY) - c * velY
            velY += fy * h
            posY += velY * h
        }
    }

    fun kineticEnergy(): Float = velX * velX + velY * velY

    /** 回到静止原点（手机端动效 Off 时用；电脑端没有这个入口）。 */
    fun reset() {
        posX = 0f
        posY = 0f
        velX = 0f
        velY = 0f
    }
}

/**
 * 自然眨眼调度（第 2097–2128 行 update_blink + 第 2086–2095 行 xorshift64*）：
 * - 首次眨眼在 2.8 秒后；
 * - 一次眨眼 0.155 秒，前 36% 用 smoothstep 快速闭上，后 64% 慢慢睁开；
 * - 眨完有 22% 的概率预约一次「双眨」：下一次眨完只隔 0.11 秒再眨；其余间隔 2.4..5.2 秒；
 * - 随机数种子与电脑端相同，同一时间序列下眨眼时刻完全一致。
 */
class BlinkScheduler(seed: Long = BLINK_RNG_SEED) {
    /** 闭合度 0..1（1 = 全闭）。 */
    var value = 0f
        private set
    /** 距离下次眨眼还有多少秒（眨眼进行中不走）。 */
    var cooldown = 2.8f
        internal set
    var progress = 0f
        private set
    var active = false
        private set
    var doubleBlinkPending = false
        private set
    private var rng = seed

    /** xorshift64*，取高 24 位映射到 [0, 1)。 */
    internal fun nextRandUnit(): Float {
        var x = rng
        x = x xor (x ushr 12)
        x = x xor (x shl 25)
        x = x xor (x ushr 27)
        rng = x
        val r = x * 0x2545_F491_4F6C_DD1DL
        return (r ushr 40).toFloat() / 16_777_216f
    }

    fun update(dt: Float) {
        if (active) {
            progress += dt / 0.155f
            if (progress >= 1f) {
                active = false
                progress = 0f
                value = 0f
                if (doubleBlinkPending) {
                    doubleBlinkPending = false
                    cooldown = 0.11f
                } else {
                    val r = nextRandUnit()
                    doubleBlinkPending = r < 0.22f
                    cooldown = 2.4f + nextRandUnit() * 2.8f
                }
            } else if (progress < 0.36f) {
                value = smoothstep01(progress / 0.36f)
            } else {
                value = 1f - smoothstep01((progress - 0.36f) / 0.64f)
            }
        } else {
            value = 0f
            cooldown -= dt
            if (cooldown <= 0f) {
                active = true
                progress = 0f
            }
        }
    }

    /** 立刻开始一次眨眼（sleepy_yawn 等动作，第 2993–2994、3031–3032 行）。 */
    fun start() {
        active = true
        progress = 0f
    }

    /** 睁眼并暂停（电脑端 zen 分支第 2485–2486 行：只清闭合度和进行状态，冷却时间不动）。 */
    fun rest() {
        value = 0f
        active = false
    }

    companion object {
        /** 电脑端 rng_seed（第 1552 行）。 */
        const val BLINK_RNG_SEED = 0x517C_C1B7_2722_0A95L
    }
}

/**
 * 某个贴片角色此刻的不透明度（第 2130–2205 行 roi_layer_opacity，纯函数）。
 * - [blink]：眨眼闭合度；[smile]：平滑后的笑眼；[eyeHalf]：平滑后的半闭眼；[lip]：平滑后的口型能量；
 *   [blush]：平滑后的红晕；[winkTimer]：俏皮眨单眼剩余秒数；
 * - 口型档位：lip < 0.05 闭嘴为主；0.06..0.30 半张渐显，0.45..0.78 渐隐；0.32..0.72 张嘴渐显；
 * - Happy / Butterfly 姿态笑眼至少 0.75；Sleepy 姿态眼睛至少闭 0.52。
 */
fun roiLayerOpacity(
    role: RoiPatchRole,
    action: StageAction,
    blink: Float,
    smile: Float,
    eyeHalf: Float,
    lip: Float,
    blush: Float,
    winkTimer: Float,
): Float {
    val happyLike = action == StageAction.Happy || action == StageAction.Butterfly
    val effectiveSmile = (if (happyLike) max(smile, 0.75f) else smile).coerceIn(0f, 1f)
    val sleepyFloor = if (action == StageAction.Sleepy) 0.52f else 0f
    val blinkVal = blink.coerceIn(0f, 1f)
    val blinkClosed = max(blinkVal, sleepyFloor)
    val winkK = smoothstepRange(0f, 0.22f, winkTimer)
    return when (role) {
        RoiPatchRole.EyeSclera -> {
            // 眼白底板：睁眼时不透明，眨眼、笑眼弯起时退让
            val openEye = (1f - blinkClosed).coerceIn(0f, 1f)
            val smileHide = 1f - smoothstepRange(0.32f, 0.65f, effectiveSmile)
            (openEye * smileHide).coerceIn(0f, 1f)
        }
        RoiPatchRole.EyeIrisL -> {
            // 虹膜：闭合 > 0.55 或笑眼 > 0.45 时淡到 0，不穿出眼皮
            val blinkVis = 1f - smoothstepRange(0.32f, 0.55f, blinkVal)
            val smileVis = 1f - smoothstepRange(0.22f, 0.45f, effectiveSmile)
            (blinkVis * smileVis).coerceIn(0f, 1f)
        }
        RoiPatchRole.EyeIrisR -> {
            val blinkVis = 1f - smoothstepRange(0.32f, 0.55f, blinkVal)
            val smileVis = 1f - smoothstepRange(0.22f, 0.45f, effectiveSmile)
            val winkVis = 1f - winkK * 0.92f
            (blinkVis * smileVis * winkVis).coerceIn(0f, 1f)
        }
        RoiPatchRole.EyeHalf -> {
            // 半闭眼：Sleepy / Think / 思索微眯，外加眨眼中段的柔化过渡帧
            val bell = if (blinkVal > 0.12f && blinkVal < 0.78f) {
                val t = ((blinkVal - 0.12f) / 0.66f).coerceIn(0f, 1f)
                sin(t * PI.toFloat()) * 0.68f
            } else {
                0f
            }
            val base = max(eyeHalf, bell)
            val fullCloseHide = 1f - smoothstepRange(0.72f, 0.92f, blinkVal)
            val smileHide = 1f - smoothstepRange(0.45f, 0.75f, effectiveSmile)
            (base * fullCloseHide * smileHide).coerceIn(0f, 1f)
        }
        RoiPatchRole.EyeSmile -> effectiveSmile
        RoiPatchRole.EyeClosed -> (blinkClosed * (1f - effectiveSmile * 0.85f)).coerceIn(0f, 1f)
        RoiPatchRole.MouthOpen -> smoothstepRange(0.32f, 0.72f, lip)
        RoiPatchRole.MouthHalf -> {
            val up = smoothstepRange(0.06f, 0.30f, lip)
            val down = 1f - smoothstepRange(0.45f, 0.78f, lip)
            (up * down).coerceIn(0f, 1f)
        }
        RoiPatchRole.MouthSmile -> if (lip < 0.12f) effectiveSmile else (effectiveSmile * (1f - lip)).coerceIn(0f, 1f)
        RoiPatchRole.MouthClosed ->
            (1f - smoothstepRange(0.05f, 0.22f, lip) - effectiveSmile * 0.5f).coerceIn(0f, 1f)
        RoiPatchRole.CheekBlush -> blush.coerceIn(0f, 1f)
        RoiPatchRole.Custom -> 1f
    }
}

/**
 * 贴片边缘羽化系数（电脑端片元着色器第 716–720 行）：离四边最近的 UV 距离过 smoothstep(0, feather)。
 * feather ≤ 0.0005 视为不羽化。合成层把它预先乘进贴片的 alpha。
 */
fun featherMask(u: Float, v: Float, feather: Float): Float {
    if (feather <= 0.0005f) return 1f
    val edge = min(min(u, 1f - u), min(v, 1f - v))
    return smoothstepRange(0f, feather, edge)
}

/** 第 3185–3189 行 smoothstep01。 */
internal fun smoothstep01(t: Float): Float {
    val x = t.coerceIn(0f, 1f)
    return x * x * (3f - 2f * x)
}

/** 第 3191–3197 行 smoothstep_range（两端相等时退化成阶跃）。 */
internal fun smoothstepRange(edge0: Float, edge1: Float, x: Float): Float {
    if (abs(edge1 - edge0) < 1e-6f) return if (x >= edge1) 1f else 0f
    return smoothstep01((x - edge0) / (edge1 - edge0))
}

/** Rust `f32::signum`：+0 → 1，-0 → -1（Kotlin 的 sign 对 0 返回 0，不能直接用）。 */
private fun rustSignum(x: Float): Float = if (x.isNaN()) x else 1f.withSign(x)

/** Rust `to_ascii_lowercase`：只改 A–Z。 */
private fun asciiLower(s: String): String {
    if (s.none { it in 'A'..'Z' }) return s
    return buildString(s.length) { s.forEach { append(if (it in 'A'..'Z') it + 32 else it) } }
}

private fun finite(x: Float): Float = if (x.isFinite()) x else 0f

/**
 * 演员的逐帧状态（电脑端 MicroMotionActor 去掉 GPU 部分）。所有坐标都是清单的画布像素（[canvasWidth] × [canvasHeight]），
 * 和解码时缩小了多少无关。不是线程安全的：[step]、[interact]、[triggerMotion] 和读输出要在同一线程（舞台的主线程）。
 *
 * 每次 [step] 之后可读的输出：
 * - [masterMesh]：主立绘 13 × 17 个变形后顶点 (x, y)，按行排列，可直接给 `drawBitmapMesh(bmp, 12, 16, …)`；
 * - [layerOpacity] / [layerOffsetX] / [layerOffsetY]：[layers] 每个贴片的不透明度与位移（只有虹膜有位移）；
 * - [springMesh]、[springAngleDeg]、[springBendPx]、[springAnchorX] / [springAnchorY]：[appendages] 每个挂件。
 */
class MicroRigMotion(val manifest: MicroRigManifest) {
    val canvasWidth: Float = manifest.canvasWidth.coerceAtLeast(1L).toFloat()
    val canvasHeight: Float = manifest.canvasHeight.coerceAtLeast(1L).toFloat()

    /** 贴片层：去掉宽高为 0 的，按 (z_order, 角色默认次序) 稳定排序（第 1355–1371 行）。 */
    val layers: List<RoiPatchSpec> = sortedLayers(manifest)

    /** 弹簧挂件：去掉宽高为 0 的，按 z_order 稳定排序（第 1373–1390 行）；风相位差与冲量正负号都按这个下标。 */
    val appendages: List<SpringAppendageSpec> = sortedAppendages(manifest)

    /** 点击热区（清单为空时用默认四区，第 1339–1341 行）。 */
    val hitRegions: List<MicroHitRegion> = manifest.hitRegions.ifEmpty { defaultPortraitHitRegions() }

    internal val springs: List<SecondOrderSpring2D> = appendages.map { SecondOrderSpring2D(it.freqHz, it.dampingRatio) }
    internal val bodySpring = SecondOrderSpring2D(2.1f, 0.45f)
    internal val blink = BlinkScheduler()

    private var breathPhase = 0f
    private var windPhase = 0f
    private var nodPhase = 0f
    private var talkPhase = 0f
    private var prevGazeX = 0f
    private var prevGazeY = 0f

    /** 平滑后的视线（-1..1，+y 向上）。 */
    var gazeX = 0f
        private set
    var gazeY = 0f
        private set

    /** 平滑后的笑眼 / 红晕 / 半闭眼 / 口型能量（电脑端 *_smooth）。 */
    var smile = 0f
        internal set
    var blush = 0f
        internal set
    var eyeHalf = 0f
        internal set
    var lip = 0f
        internal set

    /** 互动表情计时器（秒，随 dt 衰减到 0）。 */
    var patBlushTimer = 0f
        private set
    var patSmileTimer = 0f
        private set
    var winkTimer = 0f
        private set
    var actionSmileTimer = 0f
        private set
    var actionBlushTimer = 0f
        private set
    var actionHalfEyeTimer = 0f
        private set
    var activeMotionTimer = 0f
        private set

    /** 正在演的动作名（原样大小写；演完回到 null）。 */
    var activeMotion: String? = null
        private set

    private val hitCounters = HashMap<String, Int>()

    /** 主立绘 13 × 17 个变形后顶点（画布像素），按行排列。只读。 */
    val masterMesh = FloatArray((MESH_COLS + 1) * (MESH_ROWS + 1) * 2)

    /** [layers] 每层的不透明度（≤ 0.004 记为 0，不画）。只读。 */
    val layerOpacity = FloatArray(layers.size)

    /** [layers] 每层的位移（画布像素，只有虹膜追视非 0）。只读。 */
    val layerOffsetX = FloatArray(layers.size)
    val layerOffsetY = FloatArray(layers.size)

    private val springMeshes = Array(appendages.size) { FloatArray((SPRING_MESH_COLS + 1) * (SPRING_MESH_ROWS + 1) * 2) }
    private val springAnchors = FloatArray(appendages.size * 2)
    private val sampleOut = FloatArray(2)

    init {
        // 电脑端 build_internal 末尾先用默认输入走一帧（第 1572 行）
        step(1f / 60f, MicroRigInput())
    }

    /** 挂件 [i] 当前摆角（度，绕锚点，正值在画布坐标系里顺时针）。 */
    fun springAngleDeg(i: Int): Float = springs[i].posX

    /** 挂件 [i] 当前末端弯曲（画布像素，沿主轴法线方向）。 */
    fun springBendPx(i: Int): Float = springs[i].posY

    /** 挂件 [i] 的 5 × 5 网格顶点（画布像素），可直接给 `drawBitmapMesh(bmp, 4, 4, …)`。只读。 */
    fun springMesh(i: Int): FloatArray = springMeshes[i]

    /** 挂件 [i] 本帧锚点（原锚点 + 主网格在锚点处的位移 × parallax_scale，画布像素）。 */
    fun springAnchorX(i: Int): Float = springAnchors[2 * i]
    fun springAnchorY(i: Int): Float = springAnchors[2 * i + 1]

    /**
     * 推进一帧。[dt] 非有限或 ≤ 0 时按 1/60 秒，否则夹到 0.001..0.05 秒（第 2391–2395 行）。
     *
     * 动效系数 0（动效档 Off）：停在基础姿态，所有输出回到静止值（眼睛睁开、嘴闭、挂件不摆、网格不变形），
     * 互动计时器清零、弹簧归位。这里有意和电脑端不同（电脑端 Off 时口型照动、眨眼状态照算）。
     * 舞台切到 Off 时调一次就够，之后可以不再逐帧推进。
     */
    fun step(dt: Float, input: MicroRigInput) {
        val d = if (dt.isFinite() && dt > 0f) dt.coerceIn(0.001f, 0.05f) else 1f / 60f
        val scale = if (input.motionScale.isFinite()) input.motionScale.coerceIn(0f, 1f) else 1f
        if (scale <= 0f) {
            settleAtRest()
        } else {
            advance(d, scale, input)
        }
    }

    /**
     * 点按（第 3043–3152 行 hit_test_and_interact）。[nx]、[ny] 是相对立绘显示区域的归一化坐标（0..1，y 向下）。
     * 没点中返回 null。摸头 / 戳脸 / 点发饰有专门的表情与冲量，其余热区演它的 motion_id（没有就演 interact_pulse）。
     * 轻语按这个热区被点中的次数轮换。电脑端这里还会切姿态差分，鲸歌没有，不做。
     */
    fun interact(nx: Float, ny: Float): MicroHitOutcome? {
        if (!nx.isFinite() || !ny.isFinite()) return null
        val region = hitRegions.firstOrNull { it.contains(nx, ny) } ?: return null
        val count = (hitCounters[region.id] ?: 0).let { if (it == Int.MAX_VALUE) it else it + 1 }
        hitCounters[region.id] = count
        val whisper = if (region.whispers.isEmpty()) null else region.whispers[(count - 1) % region.whispers.size]

        val rid = asciiLower(region.id)
        var handled = false
        if (rid.contains("head_pat") || rid == "head") {
            patBlushTimer = 2.8f
            patSmileTimer = 2.6f
            activeMotionTimer = max(activeMotionTimer, 2.2f)
            activeMotion = "head_pat"
            // 头颈轻柔微歪 + 全部挂件柔和回弹
            bodySpring.injectImpulse(1.35f, -0.75f)
            kickSprings(16f, 6.5f)
            handled = true
        } else if (rid.contains("cheek_poke") || rid.contains("cheek") || rid.contains("face")) {
            patBlushTimer = max(patBlushTimer, 2.0f)
            winkTimer = 1.4f
            activeMotionTimer = max(activeMotionTimer, 1.5f)
            activeMotion = "cheek_poke"
            bodySpring.injectImpulse(-1.4f, -0.55f)
            kickSprings(12f, 5f)
            handled = true
        } else if (rid.contains("hairpin_butterfly") || rid.contains("hairpin") || rid.contains("butterfly")) {
            activeMotionTimer = max(activeMotionTimer, 1.8f)
            activeMotion = "hairpin_butterfly"
            bodySpring.injectImpulse(0.75f, -0.35f)
            for (idx in springs.indices) {
                val idLow = asciiLower(appendages[idx].id)
                val sign = if (idx % 2 == 0) 1f else -1f
                if (idLow.contains("butterfly") || idLow.contains("tassel")) {
                    springs[idx].injectImpulse(sign * 38f, sign * 16f) // 发饰、流苏定向高频微颤
                } else {
                    springs[idx].injectImpulse(sign * 5f, sign * 2f)
                }
            }
            handled = true
        }
        if (!handled) {
            val mid = region.motionId
            if (mid != null) triggerMotion(mid) else triggerMotion("interact_pulse")
        }
        return MicroHitOutcome(region.id, region.label, region.motionId, whisper)
    }

    /**
     * 演一个动作（第 2946–3041 行 trigger_motion）：笑眼 / 红晕 / 半闭眼计时、身体微晃、挂件冲量。
     * 认识的 id：happy_cheer / happy / wave_hello、shy_fidget / shy、think_chin / think、sleepy_yawn / sleepy、
     * butterfly_twirl / butterfly、wink_playful / wink；其余（含 interact_pulse）走通用的眨一下 + 轻晃。
     * idle / reset 在电脑端用来取消姿态差分，这里没有姿态差分，按通用动作处理（同电脑端 match 的兜底分支）。
     * 空白 id 返回 false。
     */
    fun triggerMotion(motionId: String): Boolean {
        val trimmed = motionId.trim()
        if (trimmed.isEmpty()) return false
        val key = asciiLower(trimmed)
        activeMotion = trimmed
        when (key) {
            "happy_cheer", "happy", "wave_hello" -> {
                activeMotionTimer = 2.0f
                actionSmileTimer = max(actionSmileTimer, 2.6f)
                actionBlushTimer = max(actionBlushTimer, 1.8f)
                bodySpring.injectImpulse(2.1f, -1.5f)
                kickSprings(24f, 10f)
            }
            "shy_fidget", "shy" -> {
                activeMotionTimer = 2.2f
                patBlushTimer = max(patBlushTimer, 2.8f)
                patSmileTimer = max(patSmileTimer, 2.4f)
                bodySpring.injectImpulse(-1.45f, -0.65f)
                kickSprings(15f, 6f)
            }
            "think_chin", "think" -> {
                activeMotionTimer = 1.8f
                actionHalfEyeTimer = max(actionHalfEyeTimer, 2.6f)
                bodySpring.injectImpulse(0.95f, 0.80f)
                kickSprings(10f, 4f)
            }
            "sleepy_yawn", "sleepy" -> {
                activeMotionTimer = 2.5f
                actionHalfEyeTimer = max(actionHalfEyeTimer, 3.2f)
                blink.start()
                bodySpring.injectImpulse(0.45f, -0.95f)
                kickSprings(7.5f, 3.5f)
            }
            "butterfly_twirl", "butterfly" -> {
                activeMotionTimer = 2.2f
                actionSmileTimer = max(actionSmileTimer, 2.4f)
                bodySpring.injectImpulse(1.6f, -1.1f)
                for (idx in springs.indices) {
                    val idLow = asciiLower(appendages[idx].id)
                    val sign = if (idx % 2 == 0) 1f else -1f
                    if (idLow.contains("butterfly") || idLow.contains("tassel") || idLow.contains("hairpin")) {
                        springs[idx].injectImpulse(sign * 36f, sign * 15f)
                    } else {
                        springs[idx].injectImpulse(sign * 20f, sign * 8.5f)
                    }
                }
            }
            "wink_playful", "wink" -> {
                activeMotionTimer = 1.5f
                winkTimer = max(winkTimer, 1.4f)
                actionSmileTimer = max(actionSmileTimer, 1.8f)
                actionBlushTimer = max(actionBlushTimer, 1.5f)
                bodySpring.injectImpulse(1.55f, -0.85f)
                kickSprings(14f, 6f)
            }
            else -> {
                activeMotionTimer = 1.4f
                blink.start()
                bodySpring.injectImpulse(1.8f, -1.2f)
                kickSprings(22f, 9f)
            }
        }
        return true
    }

    /**
     * 在当前变形后的主网格上按原画布像素 (px, py) 双线性取点（第 1594–1621 行），结果写进 [out] 的前两个元素。
     */
    fun sampleDeformed(px: Float, py: Float, out: FloatArray) {
        val u = (px / canvasWidth).coerceIn(0f, 1f)
        val v = (py / canvasHeight).coerceIn(0f, 1f)
        val gx = u * MESH_COLS
        val gy = v * MESH_ROWS
        val c0 = min(floor(gx).toInt(), MESH_COLS - 1)
        val r0 = min(floor(gy).toInt(), MESH_ROWS - 1)
        val tx = (gx - c0).coerceIn(0f, 1f)
        val ty = (gy - r0).coerceIn(0f, 1f)
        val stride = MESH_COLS + 1
        val i00 = (r0 * stride + c0) * 2
        val i10 = i00 + 2
        val i01 = ((r0 + 1) * stride + c0) * 2
        val i11 = i01 + 2
        val m = masterMesh
        val topX = m[i00] + (m[i10] - m[i00]) * tx
        val topY = m[i00 + 1] + (m[i10 + 1] - m[i00 + 1]) * tx
        val botX = m[i01] + (m[i11] - m[i01]) * tx
        val botY = m[i01 + 1] + (m[i11 + 1] - m[i01 + 1]) * tx
        out[0] = topX + (botX - topX) * ty
        out[1] = topY + (botY - topY) * ty
    }

    // ---------------- 内部 ----------------

    private fun kickSprings(vx: Float, vy: Float) {
        for (idx in springs.indices) {
            val sign = if (idx % 2 == 0) 1f else -1f
            springs[idx].injectImpulse(sign * vx, sign * vy)
        }
    }

    /** 照电脑端 step 的顺序推进（第 2390–2643 行），motion_scale > 0、zen_scale = 1。 */
    private fun advance(dt: Float, scale: Float, input: MicroRigInput) {
        val action = input.action
        val mod = input.modulation
        val nod = finite(mod.nod)
        val energy = finite(input.speechEnergy)

        val period = when (action) {
            StageAction.Sleepy -> manifest.breathPeriodSec * 1.35f
            StageAction.Happy, StageAction.Butterfly -> manifest.breathPeriodSec * 0.84f
            else -> manifest.breathPeriodSec
        }.coerceIn(1.6f, 8f)
        breathPhase = (breathPhase + (TAU / period) * dt) % TAU
        windPhase = (windPhase + 1.35f * dt) % (TAU * 4f)
        if (nod > 0.01f) nodPhase = (nodPhase + 3.5f * dt) % TAU
        if (input.speaking || energy > 0.02f) talkPhase = (talkPhase + 9.2f * dt) % TAU

        if (activeMotionTimer > 0f) {
            activeMotionTimer = max(activeMotionTimer - dt, 0f)
            if (activeMotionTimer == 0f) activeMotion = null
        }
        patBlushTimer = decay(patBlushTimer, dt)
        patSmileTimer = decay(patSmileTimer, dt)
        winkTimer = decay(winkTimer, dt)
        actionSmileTimer = decay(actionSmileTimer, dt)
        actionBlushTimer = decay(actionBlushTimer, dt)
        actionHalfEyeTimer = decay(actionHalfEyeTimer, dt)

        // 平滑追视 + 情绪视线偏置（第 2467–2479 行）
        val targetGx = (finite(input.gazeX) + finite(mod.gazeX)).coerceIn(-1f, 1f)
        val targetGy = (finite(input.gazeY) + finite(mod.gazeY)).coerceIn(-1f, 1f)
        val gazeK = 1f - exp(-8.5f * dt)
        prevGazeX = gazeX
        prevGazeY = gazeY
        gazeX += (targetGx - gazeX) * gazeK
        gazeY += (targetGy - gazeY) * gazeK
        val gazeVelX = (gazeX - prevGazeX) / dt
        bodySpring.step(gazeX * 0.65f, gazeY * 0.45f, dt)

        // 眨眼与表情（第 2481–2546 行）
        blink.update(dt)
        val expK = 1f - exp(-10f * dt)
        val happyLike = action == StageAction.Happy || action == StageAction.Butterfly
        val targetSmile = maxOf(
            finite(mod.smile).coerceIn(0f, 1f),
            smoothstepRange(0f, 0.55f, patSmileTimer),
            smoothstepRange(0f, 0.45f, actionSmileTimer) * 0.92f,
            if (happyLike) 0.82f else 0f,
        ).coerceIn(0f, 1f)
        val targetBlush = maxOf(
            finite(mod.blush).coerceIn(0f, 1f),
            smoothstepRange(0f, 0.65f, patBlushTimer),
            smoothstepRange(0f, 0.50f, actionBlushTimer) * 0.85f,
        ).coerceIn(0f, 1f)
        val targetEyeHalf = maxOf(
            when (action) {
                StageAction.Sleepy -> 0.74f
                StageAction.Think -> 0.46f
                else -> 0f
            },
            if (input.affectiveState == AffectiveState.Reasoning) 0.48f else 0f,
            smoothstepRange(0f, 0.45f, actionHalfEyeTimer) * 0.80f,
        ).coerceIn(0f, 1f)
        smile += (targetSmile - smile) * expK
        blush += (targetBlush - blush) * expK
        eyeHalf += (targetEyeHalf - eyeHalf) * expK
        val targetLip = if (input.speaking || energy > 0.01f) energy.coerceIn(0f, 1f) else 0f
        val lipK = 1f - exp(-16f * dt)
        lip += (targetLip - lip) * lipK

        // 主网格（第 2548–2632 行）：呼吸、视差只乘动效系数；手机端静谧即 Off，不会走到这里，zen_scale 恒为 1
        val rawSin = sin(breathPhase - 0.24f * sin(breathPhase))
        val breathWave = rawSin * scale
        val nodOffsetY = if (nod > 0.01f) nod * (canvasHeight * 0.0038f) * sin(nodPhase) else 0f
        val talkJawDy = if (lip > 0.02f) lip * (canvasHeight * 0.0022f) * (0.5f + 0.5f * sin(talkPhase)) else 0f
        val motionSwayX = if (activeMotionTimer > 0f) {
            val env = (activeMotionTimer / 1.4f).coerceIn(0f, 1f)
            sin(windPhase * 3.2f) * (canvasWidth * 0.008f) * env
        } else {
            0f
        }
        fillMasterMesh(
            breathWave = breathWave,
            pxAmpX = manifest.parallaxPx.x * scale,
            pxAmpY = manifest.parallaxPx.y * scale,
            nodOffsetY = nodOffsetY,
            talkJawDy = talkJawDy,
            motionSwayX = motionSwayX,
        )

        // 挂件弹簧：两路正弦叠出的微风 + 视线甩动（第 2634–2643 行）
        for (idx in springs.indices) {
            val spec = appendages[idx]
            val phaseOff = idx * 1.17f
            val breeze = sin(windPhase + phaseOff) * 0.65f + sin(windPhase * 1.93f + phaseOff) * 0.35f
            val targetDeg = breeze * spec.windAmpDeg - gazeVelX * 1.8f * rustSignum(spec.windAmpDeg)
            val targetBend = breeze * 3.5f - gazeX * 2.5f
            springs[idx].step(targetDeg, targetBend, dt)
        }

        evaluateOutputs(action)
    }

    /** 动效 Off：一切回到静止（手机端专有，见 [step]）。呼吸 / 风的相位冻结在原处。 */
    private fun settleAtRest() {
        blink.rest()
        smile = 0f
        blush = 0f
        eyeHalf = 0f
        lip = 0f
        patBlushTimer = 0f
        patSmileTimer = 0f
        winkTimer = 0f
        actionSmileTimer = 0f
        actionBlushTimer = 0f
        actionHalfEyeTimer = 0f
        activeMotionTimer = 0f
        activeMotion = null
        gazeX = 0f
        gazeY = 0f
        prevGazeX = 0f
        prevGazeY = 0f
        bodySpring.reset()
        springs.forEach { it.reset() }
        fillMasterMesh(0f, 0f, 0f, 0f, 0f, 0f)
        evaluateOutputs(StageAction.Idle)
    }

    private fun decay(t: Float, dt: Float): Float = if (t > 0f) max(t - dt, 0f) else t

    /**
     * 主网格 13 × 17 顶点（第 2576–2632 行）：非对称胸廓呼吸（峰值 v = 0.34）、头部轻随、视线 + 身体弹簧 2.5D 视差、
     * 头部微倾、点头、下颌说话律动、动作摇摆；底边 v ∈ [0.86, 1] 平滑钉死。
     * 头部微倾不乘动效系数（照电脑端；SoulStage 现有的单图网格乘了，接入时以这里为准）。
     * 姿态弹跳 pose_bounce_y 只在有姿态差分时非 0，鲸歌恒为 0。
     */
    private fun fillMasterMesh(
        breathWave: Float,
        pxAmpX: Float,
        pxAmpY: Float,
        nodOffsetY: Float,
        talkJawDy: Float,
        motionSwayX: Float,
    ) {
        val cw = canvasWidth
        val ch = canvasHeight
        val ampX = manifest.breathAmpX
        val ampY = manifest.breathAmpY
        val bodyX = bodySpring.posX
        val bodyY = bodySpring.posY
        var i = 0
        for (r in 0..MESH_ROWS) {
            val v = r.toFloat() / MESH_ROWS
            val pinBottom = 1f - smoothstepRange(0.86f, 1f, v)
            val dvChest = (v - 0.34f) / 0.19f
            val chestVEnv = exp(-dvChest * dvChest)
            val headEnv = 1f - smoothstepRange(0.10f, 0.36f, v)
            val dvJaw = (v - 0.24f) / 0.055f
            val jawEnv = exp(-dvJaw * dvJaw)
            for (c in 0..MESH_COLS) {
                val u = c.toFloat() / MESH_COLS
                val duChest = (u - 0.49f) / 0.28f
                val chestUEnv = exp(-duChest * duChest)
                val chestW = chestVEnv * chestUEnv
                val borderSoft = 0.45f + 0.55f * sqrt((4f * u * (1f - u)).coerceIn(0f, 1f))
                val dxBreath = (u - 0.49f) * cw * ampX * chestW * breathWave
                val dyBreath = -ch * ampY * (0.78f * chestW + 0.32f * headEnv) * breathWave
                val depthFocus = (0.35f + 0.65f * (1f - min(hypot(u - 0.5f, (v - 0.28f) * 0.8f), 1f))) * borderSoft
                val dxParallax = (gazeX * 0.65f + bodyX * 0.55f) * pxAmpX * depthFocus
                val dyParallax = -(gazeY * 0.65f + bodyY * 0.55f) * pxAmpY * depthFocus
                val headTiltDx = max(0.34f - v, 0f) * gazeX * (cw * 0.008f) * borderSoft
                val totalDx = (dxBreath + dxParallax + headTiltDx + motionSwayX * headEnv) * pinBottom
                val totalDy = (dyBreath + dyParallax + nodOffsetY * headEnv + talkJawDy * jawEnv * chestUEnv) * pinBottom
                masterMesh[i++] = u * cw + totalDx
                masterMesh[i++] = v * ch + totalDy
            }
        }
    }

    /** 贴片不透明度、虹膜位移、挂件网格（第 2683–2821 行组批次的部分；没有姿态差分，主图权重恒为 1）。 */
    private fun evaluateOutputs(action: StageAction) {
        for (i in layers.indices) {
            val spec = layers[i]
            val op = roiLayerOpacity(spec.role, action, blink.value, smile, eyeHalf, lip, blush, winkTimer)
            layerOpacity[i] = if (op > MIN_DRAW_OPACITY) op else 0f
            if (spec.role == RoiPatchRole.EyeIrisL || spec.role == RoiPatchRole.EyeIrisR) {
                irisOffset(spec)
                layerOffsetX[i] = sampleOut[0]
                layerOffsetY[i] = sampleOut[1]
            } else {
                layerOffsetX[i] = 0f
                layerOffsetY[i] = 0f
            }
        }
        for (idx in appendages.indices) fillSpringMesh(idx)
    }

    /** 虹膜追视位移（第 2060–2084 行）：椭圆归一化防止斜向冲出眼眶；画布 y 向下，所以纵向是 -ey。结果写进 sampleOut。 */
    private fun irisOffset(spec: RoiPatchSpec) {
        val sx = spec.gazeShiftPx.x
        val sy = spec.gazeShiftPx.y
        val maxX = if (abs(sx) > 1e-3f) abs(sx) else 6f
        val maxY = if (abs(sy) > 1e-3f) abs(sy) else 3.5f
        val gx = gazeX.coerceIn(-1f, 1f)
        val gy = gazeY.coerceIn(-1f, 1f)
        val mag = hypot(gx, gy)
        val ex = if (mag > 1f) gx / mag else gx
        val ey = if (mag > 1f) gy / mag else gy
        sampleOut[0] = ex * maxX
        sampleOut[1] = -ey * maxY
    }

    /** 挂件 5 × 5 网格（第 2246–2311 行）：根部跟主网格走，越往末端摆角（flex = along^1.35）与法向弯曲越大。 */
    private fun fillSpringMesh(idx: Int) {
        val spec = appendages[idx]
        val spring = springs[idx]
        val out = springMeshes[idx]
        val x0 = spec.rectPx.x.toFloat()
        val y0 = spec.rectPx.y.toFloat()
        val w = spec.rectPx.w.toFloat()
        val h = spec.rectPx.h.toFloat()
        val ax = spec.pivotPx.x
        val ay = spec.pivotPx.y
        sampleDeformed(ax, ay, sampleOut)
        val anchorDx = sampleOut[0] - ax
        val anchorDy = sampleOut[1] - ay
        val dirLen = max(hypot(spec.tipDir.x, spec.tipDir.y), 1e-4f)
        val axisX = spec.tipDir.x / dirLen
        val axisY = spec.tipDir.y / dirLen
        val normalX = -axisY
        val normalY = axisX
        val maxSpan = max(hypot(w, h), 16f)
        val angleRad = spring.posX * (PI.toFloat() / 180f)
        val tipBend = spring.posY
        val baseX = ax + anchorDx * spec.parallaxScale
        val baseY = ay + anchorDy * spec.parallaxScale
        springAnchors[2 * idx] = baseX
        springAnchors[2 * idx + 1] = baseY
        var k = 0
        for (r in 0..SPRING_MESH_ROWS) {
            val lv = r.toFloat() / SPRING_MESH_ROWS
            for (c in 0..SPRING_MESH_COLS) {
                val lu = c.toFloat() / SPRING_MESH_COLS
                val relX = x0 + lu * w - ax
                val relY = y0 + lv * h - ay
                val along = ((relX * axisX + relY * axisY) / maxSpan).coerceIn(0f, 1f)
                val flex = along.pow(1.35f)
                val effAng = angleRad * flex
                val ec = cos(effAng)
                val es = sin(effAng)
                val rotX = relX * ec - relY * es
                val rotY = relX * es + relY * ec
                out[k++] = baseX + rotX + normalX * tipBend * flex * flex
                out[k++] = baseY + rotY + normalY * tipBend * flex * flex
            }
        }
    }

    companion object {
        /** 贴片层排序（第 1355–1371 行）：跳过宽高为 0 的，按 (z_order, 角色默认次序) 稳定排序。 */
        fun sortedLayers(manifest: MicroRigManifest): List<RoiPatchSpec> = manifest.roiPatches
            .filterNot { it.rectPx.isEmpty }
            .sortedWith(compareBy<RoiPatchSpec>({ it.zOrder }, { it.role.defaultDrawRank }))

        /** 挂件排序（第 1373–1390 行）：跳过宽高为 0 的，按 z_order 稳定排序。 */
        fun sortedAppendages(manifest: MicroRigManifest): List<SpringAppendageSpec> = manifest.springAppendages
            .filterNot { it.rectPx.isEmpty }
            .sortedBy { it.zOrder }
    }
}

/** 合成图里的浮点矩形（纯 Kotlin；android.graphics.RectF 在 JVM 单测里是空桩，不能用）。 */
data class FloatRect(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    fun intersects(o: FloatRect): Boolean = left < o.right && o.left < right && top < o.bottom && o.top < bottom
    fun union(o: FloatRect): FloatRect =
        FloatRect(min(left, o.left), min(top, o.top), max(right, o.right), max(bottom, o.bottom))
    fun offset(dx: Float, dy: Float): FloatRect = FloatRect(left + dx, top + dy, right + dx, bottom + dy)
    /** 向外取整到整像素。 */
    fun snappedOut(): FloatRect = FloatRect(floor(left), floor(top), ceil(right), ceil(bottom))
}

/**
 * 「合成图哪里要重画」的判断（手机端专有；电脑端每帧在 GPU 上逐片叠，不需要）。
 *
 * [rects] 是每层贴片在合成图里的基准矩形（建议四周各留 1 像素，盖住滤波外溢）。每帧把各层目标 alpha（0..255）与位移交给
 * [update]：
 * - 一层的 alpha 变化不小于 [alphaStep]，或者刚好变成 0 / 255，或者位移变了不小于 [offsetStep]，这层才算「变了」；
 *   小于门槛的渐变先攒着，免得口型、笑眼的指数平滑尾巴每帧都触发重画；
 * - 脏区 = 变了的层旧位置与新位置的并集；再把和脏区相交、此前画过或这次要画的层整层并进来（反复到不再扩大），
 *   保证不会出现一层只重画了半截、里外透明度不一致的接缝；
 * - 返回取整后的脏区（null 表示这帧不用重画），并把脏区里各层的「已画」状态记成这次的值。
 * 舞台据此只在脏区里先还原底图、再按顺序重画相交的贴片，不必每帧重画整张。
 */
class CompositeTracker(
    private val rects: List<FloatRect>,
    private val alphaStep: Int = 6,
    private val offsetStep: Float = 0.5f,
) {
    private val n = rects.size
    private val drawnAlpha = IntArray(n)
    private val drawnDx = FloatArray(n)
    private val drawnDy = FloatArray(n)

    /** 第 [i] 层当前已画进合成图的 alpha（0 = 没画）。 */
    fun drawnAlpha(i: Int): Int = drawnAlpha[i]

    /** 合成图重新从底图拷出来时调：认为一层都没画。 */
    fun reset() {
        drawnAlpha.fill(0)
        drawnDx.fill(0f)
        drawnDy.fill(0f)
    }

    fun update(alpha: IntArray, dx: FloatArray, dy: FloatArray): FloatRect? {
        var dirty: FloatRect? = null
        for (i in 0 until n) {
            val a = alpha[i]
            val d = drawnAlpha[i]
            val alphaMoved = a != d && (abs(a - d) >= alphaStep || a == 0 || a == 255)
            val shifted = (a > 0 || d > 0) &&
                (abs(dx[i] - drawnDx[i]) >= offsetStep || abs(dy[i] - drawnDy[i]) >= offsetStep)
            if (!alphaMoved && !shifted) continue
            if (d > 0) dirty = dirty.unionWith(oldRect(i))
            if (a > 0) dirty = dirty.unionWith(newRect(i, dx, dy))
        }
        var region = dirty?.snappedOut() ?: return null
        var grew = true
        while (grew) {
            grew = false
            for (i in 0 until n) {
                val oldVisible = drawnAlpha[i] > 0
                val newVisible = alpha[i] > 0
                if (!oldVisible && !newVisible) continue
                val old = oldRect(i)
                val new = newRect(i, dx, dy)
                val touches = (oldVisible && old.intersects(region)) || (newVisible && new.intersects(region))
                if (!touches) continue
                var u = region
                if (oldVisible) u = u.union(old)
                if (newVisible) u = u.union(new)
                u = u.snappedOut()
                if (u != region) {
                    region = u
                    grew = true
                }
            }
        }
        for (i in 0 until n) {
            val oldTouch = drawnAlpha[i] > 0 && oldRect(i).intersects(region)
            val newTouch = alpha[i] > 0 && newRect(i, dx, dy).intersects(region)
            val invisible = drawnAlpha[i] == 0 && alpha[i] == 0
            if (oldTouch || newTouch || invisible) {
                drawnAlpha[i] = alpha[i]
                drawnDx[i] = dx[i]
                drawnDy[i] = dy[i]
            }
        }
        return region
    }

    private fun oldRect(i: Int): FloatRect = rects[i].offset(drawnDx[i], drawnDy[i])
    private fun newRect(i: Int, dx: FloatArray, dy: FloatArray): FloatRect = rects[i].offset(dx[i], dy[i])
    private fun FloatRect?.unionWith(r: FloatRect): FloatRect = this?.union(r) ?: r
}
