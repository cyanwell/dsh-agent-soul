package dev.agentsoul.mobile.ui.stage

import androidx.compose.ui.geometry.Offset
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * 网格形变重构（SoulStage → StageMesh）前后一致，以及小动作、点头、红晕的叠加。
 * 不碰 StageMood（全局对象），只用它的数据类 AffectiveModulation。
 */
class StageMeshTest {

    // ———— 重构前 SoulStage.kt 里的公式，逐字搬来当基准（提交 6ea7147 的 SoulStage.kt:130-166、198-214） ————

    private object Legacy {
        const val GRID_COLS = 12
        const val GRID_ROWS = 16
        const val BREATH_AMP_Y = 0.0052f
        const val BREATH_AMP_X = 0.0065f
        const val PARALLAX_PX_X = 13.5f
        const val PARALLAX_PX_Y = 8.5f

        fun smoothstep(e0: Float, e1: Float, x: Float): Float {
            val t = ((x - e0) / (e1 - e0)).coerceIn(0f, 1f)
            return t * t * (3f - 2f * t)
        }

        fun verts(viewW: Float, viewH: Float, cw: Float, ch: Float, breathPhase: Float, gaze: Offset, scale: Float): FloatArray {
            val verts = FloatArray((GRID_COLS + 1) * (GRID_ROWS + 1) * 2)
            val fit = min(viewW / cw, viewH / ch)
            val dw = cw * fit
            val dh = ch * fit
            val left = (viewW - dw) / 2f
            val top = viewH - dh

            val raw = sin(breathPhase - 0.24f * sin(breathPhase))
            val breath = raw * scale
            val pxX = PARALLAX_PX_X * scale
            val pxY = PARALLAX_PX_Y * scale
            var i = 0
            for (r in 0..GRID_ROWS) {
                val v = r.toFloat() / GRID_ROWS
                val pinBottom = 1f - smoothstep(0.86f, 1f, v)
                val dvChest = (v - 0.34f) / 0.19f
                val chestVEnv = exp(-dvChest * dvChest)
                val headEnv = 1f - smoothstep(0.10f, 0.36f, v)
                for (c in 0..GRID_COLS) {
                    val u = c.toFloat() / GRID_COLS
                    val duChest = (u - 0.49f) / 0.28f
                    val chestW = chestVEnv * exp(-duChest * duChest)
                    val borderSoft = 0.45f + 0.55f * sqrt((4f * u * (1f - u)).coerceIn(0f, 1f))
                    val dxBreath = (u - 0.49f) * cw * BREATH_AMP_X * chestW * breath
                    val dyBreath = -ch * BREATH_AMP_Y * (0.78f * chestW + 0.32f * headEnv) * breath
                    val depthFocus = (0.35f + 0.65f * (1f - min(hypot(u - 0.5f, (v - 0.28f) * 0.8f), 1f))) * borderSoft
                    val dxPar = gaze.x * 0.65f * pxX * depthFocus
                    val dyPar = -gaze.y * 0.65f * pxY * depthFocus
                    val headTilt = maxOf(0.34f - v, 0f) * gaze.x * (cw * 0.008f) * borderSoft * scale
                    val fx = u * cw + (dxBreath + dxPar + headTilt) * pinBottom
                    val fy = v * ch + (dyBreath + dyPar) * pinBottom
                    verts[i++] = left + fx * fit
                    verts[i++] = top + fy * fit
                }
            }
            return verts
        }
    }

    /** 现在 SoulStage 画网格的写法（StageMesh.fit + StageMesh.displace），逐行同 SoulStage.kt 的 Canvas 里那段。 */
    private fun currentVerts(
        viewW: Float,
        viewH: Float,
        cw: Float,
        ch: Float,
        phase: Float,
        g: Offset,
        scale: Float,
        ov: StageMeshOverlay = StageMeshOverlay.ZERO,
    ): FloatArray {
        val verts = FloatArray((StageMesh.GRID_COLS + 1) * (StageMesh.GRID_ROWS + 1) * 2)
        val fit = StageMesh.fit(viewW, viewH, cw, ch)
        var i = 0
        for (r in 0..StageMesh.GRID_ROWS) {
            val v = r.toFloat() / StageMesh.GRID_ROWS
            for (c in 0..StageMesh.GRID_COLS) {
                val u = c.toFloat() / StageMesh.GRID_COLS
                val d = StageMesh.displace(u, v, cw, ch, phase, g.x, g.y, scale, ov)
                verts[i++] = fit.left + (u * cw + d.x) * fit.scale
                verts[i++] = fit.top + (v * ch + d.y) * fit.scale
            }
        }
        return verts
    }

    @Test
    fun refactorMatchesLegacyBitForBit() {
        val views = listOf(400f to 520f, 1080f to 1300f, 900f to 400f, 333f to 777f)
        val images = listOf(768f to 1024f, 583f to 1280f, 896f to 1200f)
        val phases = listOf(0f, 0.7f, 1.9f, 3.3f, 5.1f, 6.2f)
        val gazes = listOf(Offset.Zero, Offset(0.6f, -0.4f), Offset(-1f, 1f), Offset(0.25f, 0.9f))
        val scales = listOf(1f, 0.35f, 0f)
        var cases = 0
        for ((vw, vh) in views) for ((cw, ch) in images) for (ph in phases) for (g in gazes) for (s in scales) {
            val old = Legacy.verts(vw, vh, cw, ch, ph, g, s)
            val now = currentVerts(vw, vh, cw, ch, ph, g, s)
            // delta 0：逐位相同，一像素都不差
            assertArrayEquals("view=${vw}x$vh img=${cw}x$ch phase=$ph gaze=$g scale=$s", old, now, 0f)
            cases++
        }
        assertEquals(4 * 3 * 6 * 4 * 3, cases)
    }

    @Test
    fun goldenValuesFromTheOldFormula() {
        // 用旧公式按双精度另算的值（PowerShell 逐项照抄公式），容差 0.001 像素
        fun check(u: Float, v: Float, cw: Float, ch: Float, ph: Float, gx: Float, gy: Float, s: Float, ex: Double, ey: Double) {
            val d = StageMesh.displace(u, v, cw, ch, ph, gx, gy, s)
            assertEquals("dx @($u,$v)", ex, d.x.toDouble(), 1e-3)
            assertEquals("dy @($u,$v)", ey, d.y.toDouble(), 1e-3)
        }
        check(0.5f, 0.25f, 768f, 1024f, 1.2f, 0.3f, -0.2f, 1f, 2.7903225516420127, -2.2021763705033068)
        check(0.25f, 0.5f, 768f, 1024f, 4.0f, -0.5f, 0.5f, 0.35f, -1.0544289871389476, -0.42174649042819523)
        check(0.5f, 0.95f, 583f, 1280f, 0.9f, 1f, 1f, 1f, 1.6669944097532836, -1.0496218917143993)
        check(0f, 0f, 768f, 1024f, 2.0f, 0.7f, -0.3f, 1f, 2.4332260334326303, -1.1936305214466525)
        check(0.75f, 0.125f, 768f, 1024f, 5.5f, 0f, 0f, 1f, -0.087724002242103458, 1.2367452632975131)
        check(5f / 12f, 3f / 16f, 896f, 1200f, 3.0f, -1f, 0.25f, 1f, -9.1979828998832929, -1.9445830933307864)
    }

    @Test
    fun bottomEdgeStaysPinnedEvenWithOverlay() {
        val ov = StageMeshOverlay(headDx = 9f, headDy = 9f, tilt = 9f, bodyDx = 9f, bodyDy = -9f)
        for (c in 0..12) {
            val d = StageMesh.displace(c / 12f, 1f, 768f, 1024f, 1.3f, 1f, -1f, 1f, ov)
            assertEquals(0f, d.x, 0f)
            assertEquals(0f, d.y, 0f)
        }
    }

    @Test
    fun overlayIsWeightedByBodyPart() {
        val base = { u: Float, v: Float -> StageMesh.displace(u, v, 768f, 1024f, 0.8f, 0.2f, 0.1f, 1f) }
        fun delta(u: Float, v: Float, ov: StageMeshOverlay): Offset {
            val a = base(u, v)
            val b = StageMesh.displace(u, v, 768f, 1024f, 0.8f, 0.2f, 0.1f, 1f, ov)
            return Offset(b.x - a.x, b.y - a.y)
        }
        // 头部平移：头顶全量，胸口以下没有
        assertEquals(5f, delta(0.5f, 0.05f, StageMeshOverlay(headDx = 5f)).x, 1e-4f)
        assertEquals(-4f, delta(0.5f, 0.05f, StageMeshOverlay(headDy = -4f)).y, 1e-4f)
        assertEquals(0f, delta(0.5f, 0.5f, StageMeshOverlay(headDx = 5f, headDy = 5f)).x, 1e-4f)
        assertEquals(0f, delta(0.5f, 0.5f, StageMeshOverlay(headDx = 5f, headDy = 5f)).y, 1e-4f)
        // 侧倾：头顶（中线）全量，到脖子 v = 0.34 为 0
        assertEquals(6f, delta(0.5f, 0f, StageMeshOverlay(tilt = 6f)).x, 1e-4f)
        assertEquals(0f, delta(0.5f, 0.34f, StageMeshOverlay(tilt = 6f)).x, 1e-4f)
        // 整身：腰部全量，脚底钉死
        assertEquals(-7f, delta(0.5f, 0.5f, StageMeshOverlay(bodyDy = -7f)).y, 1e-4f)
        assertEquals(3f, delta(0.5f, 0.5f, StageMeshOverlay(bodyDx = 3f)).x, 1e-4f)
        assertEquals(0f, delta(0.5f, 1f, StageMeshOverlay(bodyDy = -7f)).y, 1e-4f)
    }

    @Test
    fun fitIsTheOldInlineMath() {
        for ((vw, vh) in listOf(400f to 520f, 900f to 400f, 1f to 1f)) for ((cw, ch) in listOf(768f to 1024f, 583f to 1280f)) {
            val fit = min(vw / cw, vh / ch)
            val f = StageMesh.fit(vw, vh, cw, ch)
            assertEquals(fit, f.scale, 0f)
            assertEquals((vw - cw * fit) / 2f, f.left, 0f)
            assertEquals(vh - ch * fit, f.top, 0f)
            assertEquals(ch * fit, f.height, 0f)
            assertEquals(cw * fit, f.width, 0f)
        }
    }

    // ———— 小动作 ————

    @Test
    fun desktopMotionIdsMapToMeshMotions() {
        assertEquals(StageMotionKind.Think, StageMotions.kindOf("think_chin"))
        assertEquals(StageMotionKind.Hop, StageMotions.kindOf("wave_hello"))
        assertEquals(StageMotionKind.Hop, StageMotions.kindOf("happy_cheer"))
        assertEquals(StageMotionKind.Sway, StageMotions.kindOf("heart_hands"))
        assertEquals(StageMotionKind.Sway, StageMotions.kindOf("shy_fidget"))
        assertEquals(StageMotionKind.Sway, StageMotions.kindOf(" Wink_Playful "))
        assertEquals(StageMotionKind.Point, StageMotions.kindOf("point_explain"))
        assertEquals(StageMotionKind.Twirl, StageMotions.kindOf("butterfly_twirl"))
        assertNull(StageMotions.kindOf("free_idle"))
        assertTrue(StageMotions.isReset("free_idle"))
        assertNull(StageMotions.kindOf("moonwalk"))
        assertNull(StageMotions.kindOf(null))
        // 动作附带的红晕（micro_motion.rs trigger_motion）
        assertEquals(2.8f, StageMotions.patBlushSec("shy_fidget"), 0f)
        assertEquals(1.5f, StageMotions.actionBlushSec("wink_playful"), 0f)
        assertEquals(1.8f, StageMotions.actionBlushSec("wave_hello"), 0f)
        assertEquals(0f, StageMotions.actionBlushSec("think_chin"), 0f)
    }

    @Test
    fun everyMotionStartsAtRestAndEndsWithinOneAndAHalfSeconds() {
        for (k in StageMotionKind.entries) {
            assertTrue("$k 时长 ${k.durationSec}", k.durationSec <= 1.5f)
            for (dir in listOf(1f, -1f)) {
                val start = StageMotions.sample(k, 0f, 768f, 1024f, dir)
                assertTrue("$k 起点要从 0 开始：$start", magnitude(start.overlay) < 1e-3f && abs(start.gazeY) < 1e-3f)
                val nearEnd = StageMotions.sample(k, k.durationSec - 0.001f, 768f, 1024f, dir)
                assertTrue("$k 收尾要回到 0：$nearEnd", magnitude(nearEnd.overlay) < 0.1f && abs(nearEnd.gazeY) < 0.01f)
                assertSame(StageMotionSample.NONE, StageMotions.sample(k, k.durationSec, 768f, 1024f, dir))
                assertSame(StageMotionSample.NONE, StageMotions.sample(k, -0.1f, 768f, 1024f, dir))
                // 中途确实在动
                var peak = 0f
                var t = 0f
                while (t < k.durationSec) {
                    peak = max(peak, magnitude(StageMotions.sample(k, t, 768f, 1024f, dir).overlay))
                    t += 0.01f
                }
                assertTrue("$k 应该看得出来动：$peak", peak > 2f)
            }
        }
    }

    @Test
    fun hopGoesUpTwiceAndPointDipsDown() {
        val first = StageMotions.sample(StageMotionKind.Hop, 0.175f, 768f, 1024f).overlay.bodyDy
        val second = StageMotions.sample(StageMotionKind.Hop, 0.525f, 768f, 1024f).overlay.bodyDy
        assertTrue(first < 0f && second < 0f && second > first)
        assertTrue(StageMotions.sample(StageMotionKind.Point, 0.3f, 768f, 1024f).overlay.headDy > 0f)
        assertTrue(StageMotions.sample(StageMotionKind.Think, 0.7f, 768f, 1024f).gazeY > 0.3f)
    }

    // ———— 播放器 ————

    private fun run(p: StageMotionPlayer, seconds: Float, target: AffectiveModulation = AffectiveModulation.ZERO, scale: Float = 1f): StageMotionFrame {
        var f = p.step(0f, target, 768f, 1024f, scale)
        var t = 0f
        while (t < seconds - 1e-4f) {
            f = p.step(FRAME, target, 768f, 1024f, scale)
            t += FRAME
        }
        return f
    }

    @Test
    fun playerFinishesShortMotions() {
        val p = StageMotionPlayer()
        p.play("wave_hello")
        val mid = run(p, 0.17f)
        assertTrue("上弹时整身往上：${mid.overlay}", mid.overlay.bodyDy < -3f)
        val end = run(p, 0.8f)
        assertEquals(0, p.runningCount)
        assertTrue(magnitude(end.overlay) < 1e-4f)
    }

    @Test
    fun unknownMotionDoesNothing() {
        val p = StageMotionPlayer()
        p.play("moonwalk")
        assertEquals(0, p.runningCount)
        val f = run(p, 0.3f)
        assertTrue(magnitude(f.overlay) < 1e-6f && f.blush < 1e-6f)
    }

    @Test
    fun reducedMotionScalesTheOverlay() {
        val full = StageMotionPlayer()
        val reduced = StageMotionPlayer()
        for (p in listOf(full, reduced)) {
            p.play("shy_fidget")
            p.play("think_chin", fromCue = true)
        }
        val nod = AffectiveModulation(nod = 0.6f)
        repeat(12) {
            val a = full.step(FRAME, nod, 768f, 1024f, 1f)
            val b = reduced.step(FRAME, nod, 768f, 1024f, 0.35f)
            assertEquals(a.overlay.headDx * 0.35f, b.overlay.headDx, 1e-4f)
            assertEquals(a.overlay.headDy * 0.35f, b.overlay.headDy, 1e-4f)
            assertEquals(a.overlay.tilt * 0.35f, b.overlay.tilt, 1e-4f)
            // 红晕不是位移，不缩
            assertEquals(a.blush, b.blush, 1e-6f)
        }
    }

    @Test
    fun freeIdleReturnsToRestQuickly() {
        val p = StageMotionPlayer()
        p.play("shy_fidget", fromCue = true)
        p.play("think_chin", fromCue = true)
        run(p, 0.2f)
        p.play("free_idle", fromCue = true)
        val f = run(p, 0.3f)
        assertEquals(0, p.runningCount)
        assertTrue(magnitude(f.overlay) < 1e-4f)
    }

    @Test
    fun backToIdleSettlesCueMotionsButNotTaps() {
        val p = StageMotionPlayer()
        p.play("think_chin", fromCue = true)
        p.play("happy_cheer") // 点按
        run(p, 0.1f)
        p.settle()
        run(p, 0.3f)
        // 情绪的托腮在 0.25 秒内收掉，点按的上弹（0.7 秒）还在演
        assertEquals(1, p.runningCount)
    }

    @Test
    fun modulationTargetIsSmoothed() {
        val p = StageMotionPlayer()
        val blushy = AffectiveModulation(blush = 1f)
        val first = p.step(FRAME, blushy, 768f, 1024f, 1f)
        assertTrue("切态不该一帧到位：${first.blush}", first.blush < 0.2f)
        val later = run(p, 3f, blushy)
        assertTrue("最后要到位：${later.blush}", later.blush > 0.95f)
        // 视线偏置同样平滑
        val q = StageMotionPlayer()
        val look = AffectiveModulation(gazeX = 0.16f, gazeY = 0.30f)
        assertTrue(q.step(FRAME, look, 768f, 1024f, 1f).gazeY < 0.1f)
        assertEquals(0.30f, run(q, 3f, look).gazeY, 0.01f)
    }

    @Test
    fun nodFollowsModulationAtSpeakingAmplitude() {
        val p = StageMotionPlayer()
        val speaking = AffectiveModulation(nod = 0.62f)
        run(p, 2f, speaking)
        var peak = 0f
        repeat(120) { peak = max(peak, abs(p.step(FRAME, speaking, 768f, 1024f, 1f).overlay.headDy)) }
        val amp = 0.62f * 1024f * 0.0038f
        assertTrue("点头幅度 $peak 应接近 $amp", peak > amp * 0.8f && peak <= amp + 1e-3f)
        // 不说了：点头收掉
        val quiet = run(p, 3f)
        assertTrue(abs(quiet.overlay.headDy) < 0.05f)
    }

    @Test
    fun tapBlushRisesThenFades() {
        val p = StageMotionPlayer()
        p.blush(2.8f)
        assertTrue(run(p, 0.5f).blush > 0.8f)
        assertTrue(run(p, 3.5f).blush < 0.02f)
    }

    @Test
    fun clearDropsEverything() {
        val p = StageMotionPlayer()
        p.play("shy_fidget")
        p.blush(2f)
        run(p, 0.3f)
        p.clear()
        assertEquals(0, p.runningCount)
        val f = p.step(FRAME, AffectiveModulation.ZERO, 768f, 1024f, 1f)
        assertTrue(f.blush < 1e-6f && magnitude(f.overlay) < 1e-6f)
    }

    private fun magnitude(o: StageMeshOverlay) =
        maxOf(abs(o.headDx), abs(o.headDy), abs(o.tilt), abs(o.bodyDx), abs(o.bodyDy))

    private companion object {
        const val FRAME = 1f / 30f
    }
}
