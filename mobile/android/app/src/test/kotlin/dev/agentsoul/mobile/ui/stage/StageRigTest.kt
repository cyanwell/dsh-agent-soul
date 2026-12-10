package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.ui.stage.microrig.MicroRigContainer
import dev.agentsoul.mobile.ui.stage.microrig.MicroRigMotion
import dev.agentsoul.mobile.ui.theme.SoulThemeId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import kotlin.math.exp
import kotlin.math.max
import kotlin.math.min

/**
 * 鲸歌 MicroRig 接进舞台的纯逻辑：口型、导演指令 → 演员输入、指令台词分流、点按分级（演员热点 → 旧热点）。
 * 不碰 StageMood 这个全局对象（只用它的数据类和常量）。点按分级用真的 .microrig 清单和演员逻辑（MicroRigMotion）。
 */
class StageRigTest {

    // ———— 口型 ————

    private fun run(lip: StageLipSync, seconds: Float, streaming: Boolean, each: (Float) -> Unit = {}) {
        var t = 0f
        while (t < seconds - 1e-4f) {
            each(lip.step(FRAME, streaming))
            t += FRAME
        }
    }

    @Test
    fun silentMouthStaysShut() {
        val lip = StageLipSync()
        run(lip, 2f, streaming = false) { assertEquals(0f, it, 0f) }
    }

    @Test
    fun streamingSpeechOpensAndClosesLikeSyllables() {
        val lip = StageLipSync()
        run(lip, 1f, streaming = true)
        var lo = 1f
        var hi = 0f
        var sum = 0f
        var n = 0
        run(lip, 4f, streaming = true) {
            lo = min(lo, it)
            hi = max(hi, it)
            sum += it
            n++
        }
        // 目标夹在 0.06..0.96（live2d.rs:908-909），能量用电脑端的兜底 0.62，所以张不满
        assertTrue("最小 $lo", lo >= 0.05f)
        assertTrue("最大 $hi", hi <= 0.62f)
        assertTrue("要看得出一开一合：$lo..$hi", hi - lo > 0.15f)
        val mean = sum / n
        assertTrue("平均开合 $mean", mean in 0.12f..0.45f)
        // 停下来嘴很快合上（live2d.rs:913-921，13.5/秒）
        run(lip, 0.6f, streaming = false)
        assertTrue(lip.mouth < 0.02f)
    }

    @Test
    fun spokenLineMovesTheMouthAtMostTwoPointSixSeconds() {
        val lip = StageLipSync()
        lip.talk(3.4f) // 电脑端 speak(line, 3.4)：嘴只动 2.6 秒
        var at05 = 0f
        var t = 0f
        while (t < 0.5f) {
            at05 = lip.step(FRAME, streaming = false)
            t += FRAME
        }
        assertTrue("说台词时张嘴：$at05", at05 > 0.08f)
        run(lip, 2.1f + 0.7f, streaming = false)
        assertEquals(0f, lip.mouth, 0f)
        // 很短的台词也至少动 1.2 秒
        val short = StageLipSync()
        short.talk(0.3f)
        var atOne = 0f
        t = 0f
        while (t < 1.0f) {
            atOne = short.step(FRAME, streaming = false)
            t += FRAME
        }
        assertTrue(atOne > 0.05f)
        run(short, 1f, streaming = false)
        assertEquals(0f, short.mouth, 0f)
        short.talk(Float.NaN)
        assertEquals(0f, short.step(FRAME, streaming = false), 0f)
    }

    // ———— 指令 → 演员输入 ————

    private fun cue(action: StageAction, motion: String?, whisper: String? = null, state: AffectiveState = AffectiveState.Idle) =
        StageCue(1, state, action, motion, whisper)

    @Test
    fun cueMotionsGoToTheActor() {
        val d = StageRigDriver()
        assertEquals("think_chin", d.onCue(cue(StageAction.Think, "think_chin", state = AffectiveState.Reasoning)))
        assertEquals(StageAction.Think, d.action)
        assertEquals("wave_hello", d.onCue(cue(StageAction.Happy, " wave_hello ")))
        // 回正不交给演员（鲸歌没有姿态差分，演员会把它当成「眨一下 + 轻晃」）
        assertNull(d.onCue(cue(StageAction.Idle, "free_idle")))
        assertEquals(StageAction.Idle, d.action)
        // 待拍板：带了动作交动作，没带（导演动作冷却中）交 alert
        assertEquals("point_explain", d.onCue(cue(StageAction.Alert, "point_explain", "有待拍板的事项", AffectiveState.NeedsApproval)))
        assertEquals("alert", d.onCue(cue(StageAction.Alert, null, "有待拍板的事项", AffectiveState.NeedsApproval)))
        // 只换姿态、不带动作：不演
        assertNull(d.onCue(cue(StageAction.Focus, null, state = AffectiveState.ToolWorking)))
        assertEquals(StageAction.Focus, d.action)
        // 回复轻语（motion 为空、姿态沿用）：不演
        assertNull(d.onCue(cue(StageAction.Happy, null, "这是最新的回复", AffectiveState.Success)))
        assertEquals(StageAction.Happy, d.action)
    }

    @Test
    fun backToIdleResetsThePose() {
        val d = StageRigDriver()
        d.onCue(cue(StageAction.Happy, "happy_cheer", state = AffectiveState.Success))
        d.onState(AffectiveState.Speaking)
        assertEquals(StageAction.Happy, d.action)
        d.onState(AffectiveState.Idle)
        assertEquals(StageAction.Idle, d.action)
        assertEquals(StageAction.Idle, d.frame(FRAME, AffectiveModulation.ZERO, AffectiveState.Idle, false, null, null, 1f).action)
    }

    @Test
    fun fingerWinsOverTheDirectorsGaze() {
        val look = AffectiveModulation(gazeX = 0.16f, gazeY = 0.30f, blush = 0.5f)
        val d = StageRigDriver()
        val free = d.frame(FRAME, look, AffectiveState.Reasoning, false, null, null, 1f)
        // 没跟手：视线目标 0，偏置放在调制里（演员自己加上、再平滑）；调制按 approach 平滑
        val k = 1f - exp(-7.5f * FRAME)
        assertEquals(0f, free.gazeX, 0f)
        assertEquals(0.30f * k, free.modulation.gazeY, 1e-5f)
        assertEquals(0.5f * k, free.modulation.blush, 1e-5f)
        assertEquals(AffectiveState.Reasoning, free.affectiveState)
        // 跟手：以手指为准，调制里的视线偏置清零，其余照旧
        val follow = d.frame(FRAME, look, AffectiveState.Reasoning, false, 0.5f, -0.2f, 1f)
        assertEquals(0.5f, follow.gazeX, 0f)
        assertEquals(-0.2f, follow.gazeY, 0f)
        assertEquals(0f, follow.modulation.gazeX, 0f)
        assertEquals(0f, follow.modulation.gazeY, 0f)
        assertTrue(follow.modulation.blush > free.modulation.blush)
    }

    @Test
    fun speakingDrivesTheMouthAndOffSilencesIt() {
        val d = StageRigDriver()
        var last = d.frame(FRAME, AffectiveModulation.ZERO, AffectiveState.Speaking, false, null, null, 1f)
        repeat(30) { last = d.frame(FRAME, AffectiveModulation.ZERO, AffectiveState.Speaking, false, null, null, 1f) }
        assertTrue(last.speaking)
        assertTrue("诉说时张嘴：${last.speechEnergy}", last.speechEnergy > 0.05f)
        // 朗读（state 不一定是诉说）也张嘴
        val tts = StageRigDriver()
        repeat(30) { last = tts.frame(FRAME, AffectiveModulation.ZERO, AffectiveState.Idle, true, null, null, 0.35f) }
        assertTrue(last.speaking && last.speechEnergy > 0.05f)
        assertEquals(0.35f, last.motionScale, 0f)
        // 不说了：嘴合上，不再算在说
        repeat(30) { last = d.frame(FRAME, AffectiveModulation.ZERO, AffectiveState.Idle, false, null, null, 1f) }
        assertFalse(last.speaking)
        assertEquals(0f, last.speechEnergy, 0f)
        // 动效 Off：口型清零
        val off = d.frame(FRAME, AffectiveModulation.ZERO, AffectiveState.Speaking, true, null, null, 0f)
        assertEquals(0f, off.speechEnergy, 0f)
        assertFalse(off.speaking)
        assertEquals(0f, off.motionScale, 0f)
    }

    // ———— 指令台词分流 ————

    @Test
    fun cueLinesFollowTheDesktopBubbleRules() {
        val theme = SoulThemeId.Abyssal
        // 换姿态：说 7 态台词、按字数停、张嘴
        val line = StageLines.forCue(cue(StageAction.Happy, "wave_hello", state = AffectiveState.Success), theme, ttsSpeaking = false)!!
        assertEquals(StageLines.action(StageAction.Happy, theme), line.text)
        assertEquals(stageWhisperHoldMs(line.text), line.holdMs)
        assertTrue(line.voiced)
        // 回复轻语：停 5.2 秒、不张嘴
        val reply = StageLines.forCue(cue(StageAction.Happy, null, " 这是最新的回复 ", AffectiveState.Success), theme, false)!!
        assertEquals("这是最新的回复", reply.text)
        assertEquals(StageMood.REPLY_WHISPER_MS, reply.holdMs)
        assertFalse(reply.voiced)
        // 待拍板（导演自己带的轻语）：停 4.4 秒；同一帧 set_action 已经说了台词，算张嘴
        for (m in listOf("point_explain", null)) {
            val ask = StageLines.forCue(cue(StageAction.Alert, m, "有待拍板的事项", AffectiveState.NeedsApproval), theme, false)!!
            assertEquals("有待拍板的事项", ask.text)
            assertEquals(4_400L, ask.holdMs)
            assertTrue(ask.voiced)
        }
        // 朗读时一句都不冒
        assertNull(StageLines.forCue(cue(StageAction.Happy, "wave_hello"), theme, ttsSpeaking = true))
        assertNull(StageLines.forCue(cue(StageAction.Happy, null, "回复"), theme, ttsSpeaking = true))
        // 空白轻语当作没带
        assertEquals(StageLines.action(StageAction.Think, theme), StageLines.forCue(cue(StageAction.Think, null, "   "), theme, false)!!.text)
    }

    // ———— 点按分级：演员热点 → 旧热点 ————

    private fun abyssalRig(): MicroRigMotion {
        val bytes = File("src/main/assets/stage/abyssal-biolume.microrig").readBytes()
        val manifest = MicroRigContainer.unpack(bytes).manifest.normalizeStudioCompat("abyssal-biolume")
        return MicroRigMotion(manifest)
    }

    @Test
    fun actorRegionsComeFirstThenLegacyHotspots() {
        val rig = abyssalRig()
        val taps = StageTapState()
        val theme = SoulThemeId.Abyssal
        // 头顶（演员 head_pat：0.30..0.62 × 0.01..0.14）：演员当场演了（摸头红晕计时），反应里只带轻语，按次数轮换
        val head = StageTaps.headCenter(rig.hitRegions)!!
        val a = taps.tapWithActor(head.x, head.y, theme) { x, y -> rig.interact(x, y) }!!
        assertEquals("head_pat", a.regionId)
        assertEquals(listOf("呜哇，呆毛翘起来啦！深海信号满格！"), a.lines.map { it.text })
        assertTrue(a.motions.isEmpty())
        assertTrue(rig.patBlushTimer > 2f)
        val b = taps.tapWithActor(head.x, head.y, theme) { x, y -> rig.interact(x, y) }!!
        assertEquals("摸头充电完成，随时可以下潜巡航！", b.lines.single().text)
        assertEquals(2, taps.patCount)
        // 鲸尾（演员 whale_tail_tap）
        assertEquals("whale_tail_tap", taps.tapWithActor(0.75f, 0.8f, theme) { x, y -> rig.interact(x, y) }!!.regionId)
        // 演员没点中：退到旧热点——腿上是身体，左鬓是发饰；旧热点的动作交给舞台转给演员
        val body = taps.tapWithActor(0.5f, 0.85f, theme) { x, y -> rig.interact(x, y) }!!
        assertEquals("legacy_body", body.regionId)
        assertEquals(listOf("body_sway"), body.motions)
        assertEquals("鲸尾正在悠闲摇晃呢！", body.lines.single().text)
        val pin = taps.tapWithActor(0.15f, 0.3f, theme) { x, y -> rig.interact(x, y) }!!
        assertEquals("legacy_hairpin", pin.regionId)
        assertEquals("鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！", pin.lines.single().text)
        // 演员热点也计入摸头次数：旧热点摸头（0.74, 0.10 不在演员四块里）直接接摸头连击
        assertEquals("head_pat_combo", taps.tapWithActor(0.74f, 0.10f, theme) { x, y -> rig.interact(x, y) }!!.regionId)
        // 立绘四周、坏坐标：没反应
        assertNull(taps.tapWithActor(0.02f, 0.5f, theme) { x, y -> rig.interact(x, y) })
        assertNull(taps.tapWithActor(Float.NaN, 0.5f, theme) { x, y -> rig.interact(x, y) })
    }

    @Test
    fun actorHitWithoutWhisperSaysNothing() {
        val taps = StageTapState()
        val r = taps.tapWithActor(0.5f, 0.5f, SoulThemeId.Abyssal) { _, _ ->
            dev.agentsoul.mobile.ui.stage.microrig.MicroHitOutcome("custom", "自定义", null, null)
        }
        assertNotNull(r)
        assertTrue(r!!.lines.isEmpty())
        assertEquals(1, taps.patCount)
    }

    @Test
    fun actorHeadCenterIsInsideItsHeadPat() {
        val rig = abyssalRig()
        val c = StageTaps.headCenter(rig.hitRegions)!!
        val hp = rig.hitRegions.first { it.id == "head_pat" }
        assertTrue(hp.contains(c.x, c.y))
        assertNull(StageTaps.headCenter(emptyList()))
    }

    private companion object {
        const val FRAME = 1f / 30f
    }
}
