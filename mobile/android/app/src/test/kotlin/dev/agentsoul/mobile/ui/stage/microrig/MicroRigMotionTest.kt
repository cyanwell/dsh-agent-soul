package dev.agentsoul.mobile.ui.stage.microrig

import dev.agentsoul.mobile.ui.stage.AffectiveModulation
import dev.agentsoul.mobile.ui.stage.AffectiveState
import dev.agentsoul.mobile.ui.stage.StageAction
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/**
 * 鲸歌分层微动的逐帧纯逻辑（对照电脑端 micro_motion.rs 的 MicroMotionActor 与其单测）。
 * Bitmap 合成在 JVM 上测不了，这里只测纯逻辑：眨眼、口型、笑眼红晕、虹膜、弹簧、点按、动效 Off、主网格、重画判断。
 */
class MicroRigMotionTest {

    private val dt60 = 1f / 60f

    private fun rect(x: Long, y: Long, w: Long, h: Long) = RectPx(x, y, w, h)

    private fun roi(id: String, role: RoiPatchRole, r: RectPx, gaze: Vec2 = Vec2(0f, 0f)) =
        RoiPatchSpec(id, role, "$id.png", r, featherUv = 0.06f, zOrder = 0, gazeShiftPx = gaze)

    /** 电脑端 test_microrig_v2_iris_gaze_blink_smile_occlusion_and_interactive_timers 的清单，补上口型四张。 */
    private fun v2Manifest() = MicroRigManifest(
        schemaVersion = 2,
        id = "v2-live-test",
        name = "活体测试",
        canvasWidth = 300,
        canvasHeight = 500,
        breathAmpY = 0.005f,
        breathAmpX = 0.006f,
        breathPeriodSec = 3.6f,
        parallaxPx = Vec2(10f, 6f),
        roiPatches = listOf(
            roi("sclera", RoiPatchRole.EyeSclera, rect(110, 100, 80, 26)),
            roi("iris_l", RoiPatchRole.EyeIrisL, rect(118, 104, 24, 20)),
            roi("iris_r", RoiPatchRole.EyeIrisR, rect(158, 104, 24, 20), gaze = Vec2(8f, 4f)),
            roi("eye_half", RoiPatchRole.EyeHalf, rect(110, 100, 80, 26)),
            roi("eye_closed", RoiPatchRole.EyeClosed, rect(110, 100, 80, 26)),
            roi("eye_smile", RoiPatchRole.EyeSmile, rect(110, 100, 80, 26)),
            roi("blush", RoiPatchRole.CheekBlush, rect(105, 130, 90, 22)),
            roi("mouth_closed", RoiPatchRole.MouthClosed, rect(130, 155, 40, 24)),
            roi("mouth_half", RoiPatchRole.MouthHalf, rect(130, 155, 40, 24)),
            roi("mouth_open", RoiPatchRole.MouthOpen, rect(130, 155, 40, 24)),
            roi("mouth_smile", RoiPatchRole.MouthSmile, rect(130, 155, 40, 24)),
        ),
        springAppendages = listOf(
            SpringAppendageSpec(
                "butterfly_hairpin", "hair.png", rect(190, 60, 50, 50), Vec2(200f, 85f),
                tipDir = Vec2(1f, -0.3f), freqHz = 3.2f, dampingRatio = 0.30f, windAmpDeg = 6f, parallaxScale = 1.1f, zOrder = 2,
            ),
            SpringAppendageSpec(
                "silver_tassel_chain", "hair.png", rect(195, 95, 36, 90), Vec2(205f, 95f),
                tipDir = Vec2(0f, 1f), freqHz = 2.6f, dampingRatio = 0.28f, windAmpDeg = 8f, parallaxScale = 1.15f, zOrder = 2,
            ),
            SpringAppendageSpec(
                "hair_back_l", "hair.png", rect(60, 100, 60, 120), Vec2(90f, 100f),
                tipDir = Vec2(0f, 1f), freqHz = 1.4f, dampingRatio = 0.42f, windAmpDeg = 5f, parallaxScale = 1.0f, zOrder = -1,
            ),
        ),
        hitRegions = defaultPortraitHitRegions(),
    )

    private fun layer(m: MicroRigMotion, id: String) = m.layers.indexOfFirst { it.id == id }.also { assertTrue(id, it >= 0) }

    private fun app(m: MicroRigMotion, id: String) = m.appendages.indexOfFirst { it.id == id }.also { assertTrue(id, it >= 0) }

    // ---------------- 眨眼 ----------------

    @Test
    fun blink_scheduleMatchesDesktopSeed() {
        // 随机数与电脑端 xorshift64* 逐位一致（期望值用独立的大整数算法按同一种子算出）
        val rng = BlinkScheduler()
        assertEquals(16_275_420f / 16_777_216f, rng.nextRandUnit(), 0f)
        assertEquals(13_712_491f / 16_777_216f, rng.nextRandUnit(), 0f)
        assertEquals(4_640_107f / 16_777_216f, rng.nextRandUnit(), 0f)

        val b = BlinkScheduler()
        var t = 0.0
        val starts = ArrayList<Double>()
        val ends = ArrayList<Double>()
        val cooldowns = ArrayList<Float>()
        val peaks = ArrayList<Float>()
        var was = false
        var peak = 0f
        repeat(60 * 60) {
            b.update(dt60)
            t += dt60
            if (!was && b.active) {
                starts += t
                peak = 0f
            }
            if (b.active) peak = max(peak, b.value)
            if (was && !b.active) {
                ends += t
                cooldowns += b.cooldown
                peaks += peak
            }
            was = b.active
        }
        // 首次在 2.8 秒
        assertEquals(2.8, starts[0], dt60 + 1e-3)
        // 每次 0.155 秒（按帧取整），几乎全闭
        for (k in ends.indices) {
            val d = ends[k] - starts[k]
            assertTrue("第 $k 次眨了 $d 秒", d >= 0.155 - 1e-4 && d <= 0.155 + 2 * dt60)
            assertTrue("第 $k 次最大闭合 ${peaks[k]}", peaks[k] > 0.9f)
        }
        // 与电脑端同种子：间隔 4.6885、3.2122、4.9911、4.2864，第 5 次眨完预约双眨（间隔 3.0920 之后只隔 0.11 秒）……
        val expected = floatArrayOf(4.6885f, 3.2122f, 4.9911f, 4.2864f, 3.0920f, 0.11f, 4.4414f, 0.11f, 4.6858f)
        for (k in expected.indices) assertEquals("第 $k 个间隔", expected[k], cooldowns[k], 2e-4f)
        // 所有间隔：双眨 0.11 秒，其余 2.4..5.2 秒
        var doubles = 0
        for (k in 1 until starts.size) {
            val gap = starts[k] - ends[k - 1]
            val isDouble = abs(gap - 0.11) <= dt60 + 1e-3
            if (isDouble) doubles++
            assertTrue("间隔 $gap 秒", isDouble || (gap >= 2.4 - 1e-3 && gap <= 5.2 + dt60 + 1e-3))
        }
        assertTrue("一分钟里应有双眨", doubles >= 2)
    }

    @Test
    fun blink_closedDuration() {
        val b = BlinkScheduler()
        b.start()
        val dt = 1f / 2000f
        var total = 0
        var closed = 0
        while (true) {
            b.update(dt)
            if (!b.active) break
            total++
            if (b.value > 0.5f) closed++
        }
        // 全程 0.155 秒；闭合度 > 0.5 的是进度 0.18..0.68 那段 = 0.0775 秒
        assertEquals(0.155, total * dt.toDouble(), 2.0 * dt)
        assertEquals(0.0775, closed * dt.toDouble(), 3.0 * dt)
        assertEquals(0f, b.value, 0f)
    }

    // ---------------- 口型 ----------------

    private fun op(
        role: RoiPatchRole,
        lip: Float = 0f,
        smile: Float = 0f,
        blink: Float = 0f,
        action: StageAction = StageAction.Idle,
        wink: Float = 0f,
    ) = roiLayerOpacity(role, action, blink, smile, 0f, lip, 0f, wink)

    private fun dominantMouth(lip: Float): RoiPatchRole =
        listOf(RoiPatchRole.MouthClosed, RoiPatchRole.MouthHalf, RoiPatchRole.MouthOpen).maxBy { op(it, lip) }

    @Test
    fun mouth_levelThresholds() {
        // 静音只有闭嘴
        assertEquals(1f, op(RoiPatchRole.MouthClosed), 0f)
        assertEquals(0f, op(RoiPatchRole.MouthHalf), 0f)
        assertEquals(0f, op(RoiPatchRole.MouthOpen), 0f)
        // 闭嘴：0.05 起淡出，0.22 没了
        assertEquals(1f, op(RoiPatchRole.MouthClosed, lip = 0.05f), 1e-6f)
        assertEquals(0f, op(RoiPatchRole.MouthClosed, lip = 0.22f), 1e-6f)
        // 半张：0.06 起，0.30 满，0.45 起淡出，0.78 没了
        assertEquals(0f, op(RoiPatchRole.MouthHalf, lip = 0.06f), 1e-6f)
        assertEquals(1f, op(RoiPatchRole.MouthHalf, lip = 0.30f), 1e-6f)
        assertEquals(1f, op(RoiPatchRole.MouthHalf, lip = 0.45f), 1e-6f)
        assertEquals(0f, op(RoiPatchRole.MouthHalf, lip = 0.78f), 1e-6f)
        // 张嘴：0.32 起，0.72 满
        assertEquals(0f, op(RoiPatchRole.MouthOpen, lip = 0.32f), 1e-6f)
        assertEquals(1f, op(RoiPatchRole.MouthOpen, lip = 0.72f), 1e-6f)
        // 档位（最显眼的那张）
        assertEquals(RoiPatchRole.MouthClosed, dominantMouth(0.03f))
        assertEquals(RoiPatchRole.MouthHalf, dominantMouth(0.25f))
        assertEquals(RoiPatchRole.MouthOpen, dominantMouth(0.9f))
        // 能量越大越张：张嘴单调不减、闭嘴单调不增
        var lastOpen = -1f
        var lastClosed = 2f
        for (k in 0..100) {
            val lip = k / 100f
            val o = op(RoiPatchRole.MouthOpen, lip = lip)
            val c = op(RoiPatchRole.MouthClosed, lip = lip)
            assertTrue(o >= lastOpen - 1e-6f && c <= lastClosed + 1e-6f)
            lastOpen = o
            lastClosed = c
        }
        // 笑着：闭嘴时 MouthSmile = 笑眼，开口后按 (1 - lip) 收；闭嘴贴片让出一半
        assertEquals(0.8f, op(RoiPatchRole.MouthSmile, lip = 0.1f, smile = 0.8f), 1e-6f)
        assertEquals(0.4f, op(RoiPatchRole.MouthSmile, lip = 0.5f, smile = 0.8f), 1e-6f)
        assertEquals(0.6f, op(RoiPatchRole.MouthClosed, smile = 0.8f), 1e-6f)
    }

    @Test
    fun mouth_followsSpeechEnergy() {
        val m = MicroRigMotion(v2Manifest())
        val open = layer(m, "mouth_open")
        val closed = layer(m, "mouth_closed")
        repeat(30) { m.step(dt60, MicroRigInput(speechEnergy = 0.9f, speaking = true)) }
        assertEquals(0.9f, m.lip, 0.01f)
        assertTrue(m.layerOpacity[open] > 0.95f)
        assertEquals(0f, m.layerOpacity[closed], 0f)
        repeat(60) { m.step(dt60, MicroRigInput()) }
        assertTrue(m.lip < 0.01f)
        assertEquals(0f, m.layerOpacity[open], 0f)
        assertTrue(m.layerOpacity[closed] > 0.95f)
    }

    // ---------------- 笑眼、红晕、半闭眼 ----------------

    @Test
    fun smileAndBlush_followModulation() {
        val m = MicroRigMotion(v2Manifest())
        val smileL = layer(m, "eye_smile")
        val blushL = layer(m, "blush")
        val irisL = layer(m, "iris_l")
        val mod = AffectiveModulation(smile = 0.72f, blush = 0.68f)
        repeat(60) { m.step(dt60, MicroRigInput(modulation = mod)) }
        assertEquals(0.72f, m.smile, 0.01f)
        assertEquals(0.68f, m.blush, 0.01f)
        assertEquals(m.smile, m.layerOpacity[smileL], 1e-6f)
        assertEquals(m.blush, m.layerOpacity[blushL], 1e-6f)
        assertEquals(0f, m.layerOpacity[irisL], 0f) // 笑眼弯起时虹膜藏起来
        // 撤掉调制，一秒内退回
        repeat(60) { m.step(dt60, MicroRigInput()) }
        assertTrue(m.smile < 0.01f && m.blush < 0.01f)
        assertEquals(0f, m.layerOpacity[smileL], 0f)
        assertEquals(0f, m.layerOpacity[blushL], 0f)
        // Happy：笑眼当帧兜底 0.75，平滑后趋近 0.82
        m.step(dt60, MicroRigInput(action = StageAction.Happy))
        assertTrue(m.layerOpacity[smileL] >= 0.75f)
        repeat(120) { m.step(dt60, MicroRigInput(action = StageAction.Happy)) }
        assertEquals(0.82f, m.smile, 0.01f)
    }

    @Test
    fun eyeHalf_fromActionAndState() {
        val m = MicroRigMotion(v2Manifest())
        repeat(90) { m.step(dt60, MicroRigInput(action = StageAction.Sleepy)) }
        assertEquals(0.74f, m.eyeHalf, 0.01f)
        // Sleepy 姿态眼睛至少闭 0.52
        assertEquals(0.52f, op(RoiPatchRole.EyeClosed, action = StageAction.Sleepy), 1e-6f)
        repeat(90) { m.step(dt60, MicroRigInput(affectiveState = AffectiveState.Reasoning)) }
        assertEquals(0.48f, m.eyeHalf, 0.01f)
        repeat(90) { m.step(dt60, MicroRigInput(action = StageAction.Think)) }
        assertEquals(0.46f, m.eyeHalf, 0.01f)
    }

    // ---------------- 虹膜追视 ----------------

    @Test
    fun iris_followsGaze() {
        val m = MicroRigMotion(v2Manifest())
        val l = layer(m, "iris_l")
        val r = layer(m, "iris_r")
        fun run(frames: Int, gx: Float, gy: Float) = repeat(frames) {
            m.blink.rest()
            m.blink.cooldown = 9f
            m.step(1f / 30f, MicroRigInput(gazeX = gx, gazeY = gy))
        }
        // 电脑端：向右看，缺省最大 6 像素，自定义 8 像素
        run(35, 1f, 0f)
        assertTrue("${m.layerOffsetX[l]}", m.layerOffsetX[l] > 5f && m.layerOffsetX[l] <= 6.05f)
        assertTrue("${m.layerOffsetX[r]}", m.layerOffsetX[r] > 6.8f && m.layerOffsetX[r] <= 8.05f)
        assertEquals(0f, m.layerOffsetY[l], 1e-3f)
        assertTrue(m.layerOpacity[l] > 0.99f && m.layerOpacity[r] > 0.99f)
        assertEquals(0f, m.layerOffsetX[layer(m, "eye_closed")], 0f)
        // 向上看：画布 y 向下，位移为负；缺省纵向 3.5，自定义 4
        run(60, 0f, 1f)
        assertEquals(-3.5f, m.layerOffsetY[l], 0.01f)
        assertEquals(-4f, m.layerOffsetY[r], 0.01f)
        assertEquals(0f, m.layerOffsetX[l], 0.01f)
        // 斜看：椭圆归一化，不冲出眼眶
        run(60, 1f, 1f)
        val inv = 1f / sqrt(2f)
        assertEquals(6f * inv, m.layerOffsetX[l], 0.01f)
        assertEquals(-3.5f * inv, m.layerOffsetY[l], 0.01f)
    }

    @Test
    fun iris_hiddenWhenBlinkingSmilingOrWinking() {
        // 电脑端第 3514–3526 行：闭合 > 0.55 或笑眼 > 0.45 时虹膜严格为 0
        assertEquals(0f, op(RoiPatchRole.EyeIrisL, blink = 0.62f), 0f)
        assertEquals(0f, op(RoiPatchRole.EyeIrisR, blink = 0.62f), 0f)
        assertTrue(op(RoiPatchRole.EyeSclera, blink = 0.62f) < 0.40f)
        assertEquals(0f, op(RoiPatchRole.EyeIrisL, smile = 0.52f), 0f)
        assertEquals(0f, op(RoiPatchRole.EyeIrisR, smile = 0.52f), 0f)
        // 俏皮眨右眼：右虹膜淡到 0.08，左眼不受影响
        assertEquals(0.08f, op(RoiPatchRole.EyeIrisR, wink = 1.4f), 1e-5f)
        assertEquals(1f, op(RoiPatchRole.EyeIrisL, wink = 1.4f), 0f)
        // 闭合度直接驱动闭眼贴片
        assertEquals(0.7f, op(RoiPatchRole.EyeClosed, blink = 0.7f), 1e-6f)
    }

    // ---------------- 弹簧 ----------------

    @Test
    fun spring_underdampedReboundsThenSettles() {
        val s = SecondOrderSpring2D(1.75f, 0.38f)
        s.injectImpulse(24f, 10f)
        var maxX = 0f
        var minX = 0f
        repeat(60 * 4) {
            s.step(0f, 0f, dt60)
            maxX = max(maxX, s.posX)
            minX = min(minX, s.posX)
        }
        assertTrue("峰值 $maxX", maxX > 1f)
        // 欠阻尼：越过平衡点反向回弹（理论回弹比 exp(-ζπ/√(1-ζ²)) ≈ 0.275）
        assertTrue("回弹 $minX / $maxX", minX < -0.2f * maxX)
        // 4 秒内回到静止
        assertTrue("位置 ${s.posX}, ${s.posY}", abs(s.posX) < 1e-3f && abs(s.posY) < 1e-3f)
        assertTrue("动能 ${s.kineticEnergy()}", s.kineticEnergy() < 1e-4f)
    }

    @Test
    fun spring_overdampedDoesNotRebound() {
        val s = SecondOrderSpring2D(1.75f, 1.5f)
        s.injectImpulse(24f, 0f)
        var maxX = 0f
        var minX = 0f
        repeat(60 * 6) {
            s.step(0f, 0f, dt60)
            maxX = max(maxX, s.posX)
            minX = min(minX, s.posX)
        }
        // 连续解峰值约 0.60；半隐式欧拉每个子步的阻尼略强，实测约 0.49
        assertTrue("峰值 $maxX", maxX > 0.3f)
        // ζ = 1.5 时离散系统的两个特征值都是正实数（约 0.978 与 0.836），不会越过平衡点
        assertTrue("过阻尼不该反向：$minX", minX > -0.01f * maxX)
        assertTrue(abs(s.posX) < 1e-3f)
    }

    @Test
    fun spring_clampsAndStaysStable() {
        val s = SecondOrderSpring2D(100f, 0f)
        assertEquals(12f, s.freqHz, 0f)
        assertEquals(0.08f, s.dampingRatio, 0f)
        s.injectImpulse(1000f, -1000f)
        assertEquals(45f, s.velX, 0f)
        assertEquals(-45f, s.velY, 0f)
        // 帧间隔很大（夹到 0.1 秒，分 13 个子步）也不发散
        repeat(1000) { s.step(5f, -5f, 0.5f) }
        assertTrue("${s.posX}", s.posX.isFinite() && abs(s.posX - 5f) < 1e-2f)
        assertTrue("${s.posY}", abs(s.posY + 5f) < 1e-2f)
        // dt ≤ 0 或非有限：不动
        val before = s.posX
        s.step(0f, 0f, 0f)
        s.step(0f, 0f, Float.NaN)
        s.step(0f, 0f, -1f)
        assertEquals(before, s.posX, 0f)
    }

    @Test
    fun spring_impulseDecaysBackToWindOnly() {
        // 同样的输入跑两份，一份受动作冲量：差值就是冲量响应，应先摆出、再回弹、最后归零（只剩微风）
        val a = MicroRigMotion(v2Manifest())
        val b = MicroRigMotion(v2Manifest())
        val i = app(a, "hair_back_l")
        assertEquals(0, i) // z_order 最小，排第一，happy_cheer 给它 +24°/s
        assertTrue(a.triggerMotion("happy_cheer"))
        var maxDiff = 0f
        var minDiff = 0f
        repeat(60 * 6) {
            a.step(dt60, MicroRigInput())
            b.step(dt60, MicroRigInput())
            val d = a.springAngleDeg(i) - b.springAngleDeg(i)
            maxDiff = max(maxDiff, d)
            minDiff = min(minDiff, d)
        }
        assertTrue("峰值 $maxDiff", maxDiff > 1f)
        assertTrue("回弹 $minDiff", minDiff < -0.1f * maxDiff)
        assertEquals(b.springAngleDeg(i), a.springAngleDeg(i), 1e-3f)
        assertEquals(b.springBendPx(i), a.springBendPx(i), 1e-3f)
        // 微风本身一直在吹
        assertTrue(abs(b.springAngleDeg(i)) > 0f)
    }

    @Test
    fun springMesh_rootFollowsAnchorTipSwings() {
        val m = MicroRigMotion(v2Manifest())
        val i = app(m, "hair_back_l") // 矩形 (60,100,60,120)，锚点 (90,100)，主轴朝下
        val spec = m.appendages[i]
        repeat(20) { m.step(dt60, MicroRigInput(gazeX = 0.7f)) } // 让主网格先动起来，锚点有位移
        // 直接把弹簧摆到 +20°、弯曲 0，再走 1 毫秒（这么短的时间里弹簧几乎不动）
        m.springs[i].apply {
            posX = 20f
            posY = 0f
            velX = 0f
            velY = 0f
        }
        m.step(0.001f, MicroRigInput(gazeX = 0.7f))
        assertEquals(20f, m.springAngleDeg(i), 0.05f)
        assertEquals(0f, m.springBendPx(i), 0.05f)
        val mesh = m.springMesh(i)
        assertEquals((SPRING_MESH_COLS + 1) * (SPRING_MESH_ROWS + 1) * 2, mesh.size)
        // 锚点 = 原锚点 + 主网格在锚点处的位移 × parallax_scale
        val out = FloatArray(2)
        m.sampleDeformed(spec.pivotPx.x, spec.pivotPx.y, out)
        assertEquals(spec.pivotPx.x + (out[0] - spec.pivotPx.x) * spec.parallaxScale, m.springAnchorX(i), 1e-3f)
        assertEquals(spec.pivotPx.y + (out[1] - spec.pivotPx.y) * spec.parallaxScale, m.springAnchorY(i), 1e-3f)
        assertTrue("主网格应带着锚点走", abs(m.springAnchorX(i) - spec.pivotPx.x) > 0.1f)
        // 根部（沿主轴投影 ≤ 0 的顶点）刚性跟随锚点，不转
        assertEquals(m.springAnchorX(i) + (spec.rectPx.x - spec.pivotPx.x), mesh[0], 1e-3f)
        assertEquals(m.springAnchorY(i) + (spec.rectPx.y - spec.pivotPx.y), mesh[1], 1e-3f)
        // 末端（最下一行中点，沿主轴 0.894 处，flex = 0.894^1.35 ≈ 0.86）：画布 y 向下，正摆角顺时针，往左偏
        // 约 120·sin(0.86 × 20°) ≈ 35.5 像素
        val tip = (SPRING_MESH_ROWS * (SPRING_MESH_COLS + 1) + 2) * 2
        val restTipX = m.springAnchorX(i) + (spec.rectPx.x + spec.rectPx.w / 2f - spec.pivotPx.x)
        assertEquals(35.5f, restTipX - mesh[tip], 0.5f)
    }

    // ---------------- 点按与动作 ----------------

    @Test
    fun interact_headPatCheekPokeAndWhispers() {
        // 电脑端测试第 3528–3545 行
        val m = MicroRigMotion(v2Manifest())
        val hit = m.interact(0.48f, 0.12f)!!
        assertEquals("head_pat", hit.regionId)
        assertEquals("头顶轻抚", hit.label)
        assertEquals("shy_fidget", hit.motionId)
        assertEquals("收到轻抚互动，微风与呼吸节律已共鸣。", hit.whisper)
        assertEquals(2.8f, m.patBlushTimer, 1e-4f)
        assertEquals(2.6f, m.patSmileTimer, 1e-4f)
        assertEquals("head_pat", m.activeMotion)
        repeat(12) { m.step(1f / 30f, MicroRigInput()) }
        assertTrue("红晕 ${m.blush}", m.blush > 0.75f)
        assertTrue("笑眼 ${m.smile}", m.smile > 0.75f)
        assertTrue(m.patBlushTimer < 2.6f)
        // 轻语按次数轮换
        assertEquals("星潮轻拂发梢，随时听候调度。", m.interact(0.48f, 0.12f)!!.whisper)
        assertEquals("收到轻抚互动，微风与呼吸节律已共鸣。", m.interact(0.48f, 0.12f)!!.whisper)
        // 戳脸：俏皮眨眼 1.4 秒
        val cheek = m.interact(0.50f, 0.28f)!!
        assertEquals("cheek_poke", cheek.regionId)
        assertEquals(1.4f, m.winkTimer, 1e-4f)
        assertTrue(m.patBlushTimer >= 2.0f)
        // 没点中、非法坐标
        assertNull(m.interact(0.02f, 0.98f))
        assertNull(m.interact(Float.NaN, 0.5f))
        assertNull(m.interact(0.5f, Float.POSITIVE_INFINITY))
    }

    @Test
    fun interact_hairpinKicksButterflyAndTassel() {
        // 电脑端测试第 3547–3581 行：发饰与流苏的冲量远大于后发
        val m = MicroRigMotion(v2Manifest())
        m.springs.forEach { it.reset() }
        val hit = m.interact(0.75f, 0.12f)!!
        assertEquals("hairpin_butterfly", hit.regionId)
        val pin = abs(m.springs[app(m, "butterfly_hairpin")].velX)
        val tassel = abs(m.springs[app(m, "silver_tassel_chain")].velX)
        val back = abs(m.springs[app(m, "hair_back_l")].velX)
        assertTrue("pin=$pin tassel=$tassel back=$back", pin > back * 4f && tassel > back * 4f)
    }

    @Test
    fun triggerMotion_knownIdsAndFallback() {
        val m = MicroRigMotion(v2Manifest())
        for (id in listOf("happy_cheer", "shy_fidget", "think_chin", "sleepy_yawn", "butterfly_twirl", "wink_playful")) {
            assertTrue(id, m.triggerMotion(id))
        }
        assertFalse(m.triggerMotion("   "))
        assertTrue(m.triggerMotion(" Wave_Hello ")) // 不分大小写，前后空白去掉
        assertEquals("Wave_Hello", m.activeMotion)
        assertEquals(2.6f, m.actionSmileTimer, 1e-4f)
        // 电脑端第 3594–3603 行：sleepy_yawn + Sleepy 姿态 → 半闭眼
        m.triggerMotion("sleepy_yawn")
        repeat(15) { m.step(1f / 30f, MicroRigInput(action = StageAction.Sleepy)) }
        assertTrue("半闭眼 ${m.eyeHalf}", m.eyeHalf > 0.5f)
        // 不认识的动作：立刻眨一下
        val n = MicroRigMotion(v2Manifest())
        assertFalse(n.blink.active)
        assertTrue(n.triggerMotion("interact_pulse"))
        assertTrue(n.blink.active)
        // 动作演完计时归零、名字清掉
        repeat(120) { n.step(dt60, MicroRigInput()) }
        assertNull(n.activeMotion)
        assertEquals(0f, n.activeMotionTimer, 0f)
    }

    // ---------------- 动效 Off ----------------

    @Test
    fun motionOff_staysAtRestPose() {
        val m = MicroRigMotion(v2Manifest())
        val busy = MicroRigInput(
            gazeX = 0.8f,
            speechEnergy = 0.7f,
            speaking = true,
            modulation = AffectiveModulation(gazeX = 0.2f, nod = 0.6f, blush = 0.9f, smile = 0.9f),
            action = StageAction.Sleepy,
        )
        m.triggerMotion("wink_playful")
        repeat(30) { m.step(dt60, busy) }
        assertTrue(m.springs.any { abs(it.posX) > 0.1f })
        assertTrue(m.lip > 0.3f)
        val cooldown = m.blink.cooldown
        repeat(120) { m.step(dt60, busy.copy(motionScale = 0f)) }

        // 不眨眼（冷却也不走）、挂件不摆、嘴闭、表情归零
        assertEquals(0f, m.blink.value, 0f)
        assertFalse(m.blink.active)
        assertEquals(cooldown, m.blink.cooldown, 0f)
        for (i in m.appendages.indices) {
            assertEquals(0f, m.springAngleDeg(i), 0f)
            assertEquals(0f, m.springBendPx(i), 0f)
        }
        assertEquals(0f, m.lip, 0f)
        assertEquals(0f, m.smile, 0f)
        assertEquals(0f, m.blush, 0f)
        assertEquals(0f, m.eyeHalf, 0f)
        assertEquals(0f, m.gazeX, 0f)
        assertNull(m.activeMotion)
        // 贴片：睁眼、闭嘴，眼白和虹膜在，其余不显示，虹膜不偏
        val visible = setOf("sclera", "iris_l", "iris_r", "mouth_closed")
        for ((k, spec) in m.layers.withIndex()) {
            assertEquals(spec.id, if (spec.id in visible) 1f else 0f, m.layerOpacity[k], 0f)
            assertEquals(0f, m.layerOffsetX[k], 0f)
            assertEquals(0f, m.layerOffsetY[k], 0f)
        }
        // 主网格不变形
        for (r in 0..MESH_ROWS) {
            for (c in 0..MESH_COLS) {
                val k = (r * (MESH_COLS + 1) + c) * 2
                assertEquals(c.toFloat() / MESH_COLS * 300f, m.masterMesh[k], 1e-3f)
                assertEquals(r.toFloat() / MESH_ROWS * 500f, m.masterMesh[k + 1], 1e-3f)
            }
        }
        // 挂件网格就是原始矩形
        for (i in m.appendages.indices) {
            val spec = m.appendages[i]
            assertEquals(spec.rectPx.x.toFloat(), m.springMesh(i)[0], 1e-3f)
            assertEquals(spec.rectPx.y.toFloat(), m.springMesh(i)[1], 1e-3f)
        }
        // 点按仍返回热区与轻语（舞台可以照常冒轻语），但表情不动
        val hit = m.interact(0.48f, 0.12f)
        assertEquals("head_pat", hit?.regionId)
        m.step(dt60, busy.copy(motionScale = 0f))
        assertEquals(0f, m.blush, 0f)
        assertEquals(0f, m.springAngleDeg(0), 0f)
        // 回到 Full 又开始动
        repeat(30) { m.step(dt60, busy.copy(motionScale = 1f)) }
        assertTrue(m.lip > 0.3f)
    }

    // ---------------- 主网格 ----------------

    @Test
    fun mesh_breathesButBottomStaysPinned() {
        // 电脑端 test_single_portrait_12x16_breathing_parallax_and_grounded_pin
        val m = MicroRigMotion(MicroRigManifest(canvasWidth = 256, canvasHeight = 512))
        assertEquals((MESH_COLS + 1) * (MESH_ROWS + 1) * 2, m.masterMesh.size)
        val chest = (5 * (MESH_COLS + 1) + 6) * 2
        val x0 = m.masterMesh[chest]
        val y0 = m.masterMesh[chest + 1]
        repeat(24) { m.step(1f / 30f, MicroRigInput(gazeX = 0.85f, gazeY = -0.45f, speechEnergy = 0.65f, speaking = true)) }
        val shift = hypot(m.masterMesh[chest] - x0, m.masterMesh[chest + 1] - y0)
        assertTrue("胸口位移 $shift", shift > 1.2f)
        for (c in 0..MESH_COLS) {
            val k = (MESH_ROWS * (MESH_COLS + 1) + c) * 2
            assertEquals(c.toFloat() / MESH_COLS * 256f, m.masterMesh[k], 1e-4f)
            assertEquals(512f, m.masterMesh[k + 1], 1e-4f)
        }
        // 网格角点双线性取样就是顶点本身
        val out = FloatArray(2)
        m.sampleDeformed(0f, 0f, out)
        assertEquals(m.masterMesh[0], out[0], 1e-4f)
        assertEquals(m.masterMesh[1], out[1], 1e-4f)
        // 动效 Reduced 时幅度比 Full 小
        val full = MicroRigMotion(MicroRigManifest(canvasWidth = 256, canvasHeight = 512))
        val reduced = MicroRigMotion(MicroRigManifest(canvasWidth = 256, canvasHeight = 512))
        var maxFull = 0f
        var maxReduced = 0f
        repeat(240) {
            full.step(dt60, MicroRigInput(motionScale = 1f))
            reduced.step(dt60, MicroRigInput(motionScale = 0.35f))
            maxFull = max(maxFull, abs(full.masterMesh[chest + 1] - y0))
            maxReduced = max(maxReduced, abs(reduced.masterMesh[chest + 1] - y0))
        }
        assertTrue("$maxReduced < $maxFull", maxReduced < maxFull * 0.5f && maxReduced > 0f)
    }

    // ---------------- 真实资源 ----------------

    @Test
    fun realAsset_motionAndHits() {
        val u = MicroRigContainer.unpack(File("src/main/assets/stage/abyssal-biolume.microrig").readBytes())
        val m = MicroRigMotion(u.manifest.normalizeStudioCompat("abyssal-biolume"))
        assertEquals(896f, m.canvasWidth, 0f)
        assertEquals(1200f, m.canvasHeight, 0f)
        assertEquals(7, m.layers.size)
        assertEquals(4, m.appendages.size)
        // 呆毛：每次点轮换一句
        val pat = m.interact(0.46f, 0.07f)!!
        assertEquals("head_pat", pat.regionId)
        assertEquals("呆毛轻抚", pat.label)
        assertEquals("呜哇，呆毛翘起来啦！深海信号满格！", pat.whisper)
        assertEquals("摸头充电完成，随时可以下潜巡航！", m.interact(0.46f, 0.07f)!!.whisper)
        // 鲸尾：演 happy_cheer
        val tail = m.interact(0.8f, 0.8f)!!
        assertEquals("whale_tail_tap", tail.regionId)
        assertEquals("尾巴很敏感的啦！噗通溅起深海荧光浪花~", tail.whisper)
        assertEquals("happy_cheer", m.activeMotion)
        assertEquals(2.6f, m.actionSmileTimer, 1e-4f)
        // 肩：wave_hello 同 happy_cheer 一组
        assertEquals("shoulder_tap", m.interact(0.5f, 0.5f)!!.regionId)
        assertEquals("wave_hello", m.activeMotion)
        // 说话：张嘴贴片出来、闭嘴没有专门贴片（鲸歌只有 half / open / smile）
        repeat(30) { m.step(dt60, MicroRigInput(speechEnergy = 0.9f, speaking = true)) }
        assertTrue(m.layerOpacity[layer(m, "mouth_open")] > 0.9f)
        // 2.8 秒后第一次眨眼：闭眼贴片出来
        val n = MicroRigMotion(u.manifest)
        val eyeClosed = layer(n, "eye_closed")
        var maxClosed = 0f
        repeat(60 * 4) {
            n.step(dt60, MicroRigInput())
            maxClosed = max(maxClosed, n.layerOpacity[eyeClosed])
        }
        assertTrue("闭眼 $maxClosed", maxClosed > 0.9f)
    }

    // ---------------- 合成图的重画判断 ----------------

    @Test
    fun tracker_redrawsOnlyOnVisibleChanges() {
        val eye = FloatRect(10f, 10f, 30f, 20f)
        val blush = FloatRect(12f, 18f, 28f, 26f)
        val mouth = FloatRect(15f, 24f, 25f, 30f)
        val far = FloatRect(100f, 100f, 110f, 110f)
        val t = CompositeTracker(listOf(eye, blush, mouth, far))
        val a = IntArray(4)
        val dx = FloatArray(4)
        val dy = FloatArray(4)
        assertNull(t.update(a, dx, dy)) // 都不显示：不画
        a[0] = 3
        assertNull(t.update(a, dx, dy)) // 变化小于门槛：先不画
        assertEquals(0, t.drawnAlpha(0))
        a[0] = 200
        assertEquals(eye, t.update(a, dx, dy)) // 眨眼：只重画眼睛那块
        assertEquals(200, t.drawnAlpha(0))
        a[0] = 203
        assertNull(t.update(a, dx, dy))
        a[0] = 255
        assertEquals(eye, t.update(a, dx, dy)) // 到顶必画
        a[0] = 0
        assertEquals(eye, t.update(a, dx, dy)) // 归零必画
        assertEquals(0, t.drawnAlpha(0))

        // 三层都显示
        a[0] = 255
        a[1] = 128
        a[2] = 255
        assertEquals(FloatRect(10f, 10f, 30f, 30f), t.update(a, dx, dy))
        // 只有红晕变了：它和眼睛、嘴都相交，整片并进来，不留半截；远处那层不动
        a[1] = 140
        assertEquals(FloatRect(10f, 10f, 30f, 30f), t.update(a, dx, dy))
        assertEquals(140, t.drawnAlpha(1))
        // 远处一层单独变化，只重画它
        a[3] = 255
        assertEquals(far, t.update(a, dx, dy))
        assertNull(t.update(a, dx, dy))
        // 重置后（合成图重新拷底图）全部重画
        t.reset()
        assertEquals(FloatRect(10f, 10f, 110f, 110f), t.update(a, dx, dy))
    }

    @Test
    fun tracker_irisOffset() {
        val iris = FloatRect(10f, 10f, 20f, 20f)
        val t = CompositeTracker(listOf(iris))
        val a = intArrayOf(255)
        val dx = FloatArray(1)
        val dy = FloatArray(1)
        assertEquals(iris, t.update(a, dx, dy))
        dx[0] = 0.3f
        assertNull(t.update(a, dx, dy)) // 半像素以内不重画
        dx[0] = 2.25f
        assertEquals(FloatRect(10f, 10f, 23f, 20f), t.update(a, dx, dy)) // 旧位置 + 新位置，向外取整
        // 看不见时位移不触发
        a[0] = 0
        assertEquals(FloatRect(12f, 10f, 23f, 20f), t.update(a, dx, dy))
        dx[0] = -3f
        assertNull(t.update(a, dx, dy))
    }

    @Test
    fun featherMask_edges() {
        assertEquals(1f, featherMask(0.5f, 0.5f, 0.03f), 0f)
        assertEquals(0f, featherMask(0f, 0.5f, 0.03f), 0f)
        assertEquals(0f, featherMask(0.5f, 1f, 0.03f), 0f)
        assertEquals(0.5f, featherMask(0.015f, 0.5f, 0.03f), 1e-6f)
        assertEquals(1f, featherMask(0.03f, 0.5f, 0.03f), 0f)
        assertEquals(1f, featherMask(0f, 0f, 0f), 0f) // 不羽化
    }
}
