package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.ui.theme.SoulThemeId
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 点按互动（D08）的纯逻辑：坐标换算、热点命中、连击、冷却、台词挑选、立绘随主题、轻语停留时长。
 * 不碰 StageMood（全局对象）。
 */
class StageTapsTest {

    private val others = SoulThemeId.Prism // 用单图默认热点、非鲸歌台词的主题

    // ———— 坐标换算（等比缩放 + 水平居中 + 贴底） ————

    @Test
    fun tallViewLeavesRoomAboveThePortrait() {
        // 400×600 的画布放 768×1024 的立绘：宽撑满，缩放 0.5208，立绘高 533.3，上面空 66.7
        val fit = 400f / 768f
        val top = 600f - 1024f * fit
        val uv = StageTaps.toPortraitUv(200f, top + 1024f * fit * 0.1f, 400f, 600f, 768f, 1024f)
        assertNotNull(uv)
        assertEquals(0.5f, uv!!.x, 1e-4f)
        assertEquals(0.1f, uv.y, 1e-4f)
        // 立绘上方的空白不算
        assertNull(StageTaps.toPortraitUv(200f, 30f, 400f, 600f, 768f, 1024f))
    }

    @Test
    fun wideViewCentersThePortrait() {
        // 1000×500 放 768×1024：高撑满，缩放 0.4883，立绘宽 375，左边空 312.5
        val uv = StageTaps.toPortraitUv(312.5f + 375f * 0.25f, 250f, 1000f, 500f, 768f, 1024f)
        assertNotNull(uv)
        assertEquals(0.25f, uv!!.x, 1e-4f)
        assertEquals(0.5f, uv.y, 1e-4f)
        assertNull(StageTaps.toPortraitUv(100f, 250f, 1000f, 500f, 768f, 1024f))
        assertNull(StageTaps.toPortraitUv(900f, 250f, 1000f, 500f, 768f, 1024f))
        assertNull(StageTaps.toPortraitUv(500f, 250f, 0f, 500f, 768f, 1024f))
    }

    @Test
    fun tapThroughTheFitRectHitsTheHead() {
        // 手机上的整条路：画布坐标 → 立绘坐标 → 热点
        val viewW = 380f
        val viewH = 505f
        val f = StageMesh.fit(viewW, viewH, 583f, 1280f)
        val head = StageTaps.headCenter(SoulThemeId.Starcat)
        val x = f.left + head.x * f.width
        val y = f.top + head.y * f.height
        val uv = StageTaps.toPortraitUv(x, y, viewW, viewH, 583f, 1280f)!!
        val r = StageTapState().tap(uv.x, uv.y, SoulThemeId.Starcat)!!
        assertEquals("head_pat", r.regionId)
    }

    // ———— 热点表 ————

    @Test
    fun defaultPortraitRegionsAreTheDesktopOnes() {
        fun hit(x: Float, y: Float) = StageTaps.hitRegion(StageTaps.DEFAULT_PORTRAIT, x, y)?.id
        assertEquals("head_pat", hit(0.47f, 0.13f))
        assertEquals("hairpin_butterfly", hit(0.78f, 0.15f))
        assertEquals("cheek_poke", hit(0.5f, 0.3f))
        assertEquals("shoulder_tap", hit(0.5f, 0.5f))
        // 边界照电脑端：两端都算；按表顺序取第一块（0.68 同时在头和发饰里，算头；y = 0.36 同时在脸和肩里，算脸）
        assertEquals("head_pat", hit(0.68f, 0.1f))
        assertEquals("cheek_poke", hit(0.32f, 0.36f))
        assertNull(hit(0.5f, 0.85f))
        assertNull(hit(Float.NaN, 0.5f))
        assertEquals(listOf("head_pat", "hairpin_butterfly", "cheek_poke", "shoulder_tap"), StageTaps.DEFAULT_PORTRAIT.map { it.id })
        assertEquals("shy_fidget", StageTaps.DEFAULT_PORTRAIT[0].motionId)
    }

    @Test
    fun starcatRectsAreCroppedFromTheRigCanvas() {
        val head = StageTaps.STARCAT_ON_PORTRAIT[0]
        assertEquals((0.3f * 896f - 156f) / 583f, head.x0, 1e-5f)
        assertEquals((0.7f * 896f - 156f) / 583f, head.x1, 1e-5f)
        assertEquals(0.03f, head.y0, 1e-5f)
        // 尾巴那块右边超出手机立绘，夹到 1
        assertEquals(1f, StageTaps.STARCAT_ON_PORTRAIT[3].x1, 0f)
        // 台词、动作照抄
        assertEquals(StageTaps.STARCAT_RIG.map { it.whispers }, StageTaps.STARCAT_ON_PORTRAIT.map { it.whispers })
        assertEquals(StageTaps.STARCAT_RIG.map { it.motionId }, StageTaps.STARCAT_ON_PORTRAIT.map { it.motionId })
        fun hit(x: Float, y: Float) = StageTaps.hitRegion(StageTaps.regionsFor(SoulThemeId.Starcat), x, y)?.id
        assertEquals("head_pat", hit(0.5f, 0.1f))   // 猫耳、头顶
        assertEquals("cheek_poke", hit(0.5f, 0.2f)) // 脸
        assertEquals("star_chest", hit(0.5f, 0.4f)) // 胸前星徽
        assertEquals("tail_tap", hit(0.8f, 0.75f))  // 星尾
    }

    @Test
    fun abyssalRectsLandOnTheSameBodyParts() {
        fun hit(x: Float, y: Float) = StageTaps.hitRegion(StageTaps.regionsFor(SoulThemeId.Abyssal), x, y)?.id
        // 手机鲸歌立绘（768×1024）上的部位，像素位置是对着图量的
        assertEquals("head_pat", hit(370f / 768f, 50f / 1024f))      // 头顶、呆毛下
        assertEquals("cheek_poke", hit(362f / 768f, 160f / 1024f))   // 脸（双眼中点下面）
        assertEquals("shoulder_tap", hit(356f / 768f, 420f / 1024f)) // 围裙上的小鲸
        assertEquals("whale_tail_tap", hit(600f / 768f, 700f / 1024f)) // 鲸尾
        // 照抄的台词还在
        assertEquals("呜哇，呆毛翘起来啦！深海信号满格！", StageTaps.ABYSSAL_ON_PORTRAIT[0].whispers[0])
        for (r in StageTaps.ABYSSAL_ON_PORTRAIT) {
            assertTrue("${r.id} 要在立绘内", r.x0 in 0f..1f && r.x1 in 0f..1f && r.y0 in 0f..1f && r.y1 in 0f..1f)
            assertTrue(r.x0 < r.x1 && r.y0 < r.y1)
        }
    }

    @Test
    fun regionTablePerTheme() {
        assertEquals(StageTaps.ABYSSAL_ON_PORTRAIT, StageTaps.regionsFor(SoulThemeId.Abyssal))
        assertEquals(StageTaps.STARCAT_ON_PORTRAIT, StageTaps.regionsFor(SoulThemeId.Starcat))
        // P3R（deepseek-whale 头像）和其余 8 套（兜底鲸歌 stage-mascot）在电脑端都是单图微动，用默认热点
        assertEquals("palm_butterfly", StageTaps.hitRegion(StageTaps.regionsFor(SoulThemeId.IonTide), .24f, .15f)?.id)
        assertEquals("ion_stars", StageTaps.hitRegion(StageTaps.regionsFor(SoulThemeId.IonTide), .51f, .37f)?.id)
        for (t in SoulThemeId.entries) if (t != SoulThemeId.Abyssal && t != SoulThemeId.Starcat && t != SoulThemeId.IonTide) {
            assertEquals(t.name, StageTaps.DEFAULT_PORTRAIT, StageTaps.regionsFor(t))
        }
    }

    @Test
    fun legacyHotspotsAreTheDesktopOnes() {
        assertNull(StageTaps.hitLegacy(0.05f, 0.5f))
        assertNull(StageTaps.hitLegacy(0.5f, 0.99f))
        assertNull(StageTaps.hitLegacy(0.5f, 0.01f))
        assertEquals(StageHotspot.HairpinButterfly, StageTaps.hitLegacy(0.2f, 0.2f))
        assertEquals(StageHotspot.HairpinButterfly, StageTaps.hitLegacy(0.6f, 0.1f))
        assertEquals(StageHotspot.HeadPat, StageTaps.hitLegacy(0.5f, 0.1f))
        assertEquals(StageHotspot.HeadPat, StageTaps.hitLegacy(0.25f, 0.1f))
        assertEquals(StageHotspot.Body, StageTaps.hitLegacy(0.5f, 0.6f))
        assertEquals(StageHotspot.Body, StageTaps.hitLegacy(0.8f, 0.26f))
        assertNull(StageTaps.hitLegacy(Float.NaN, 0.5f))
    }

    // ———— 单击的反应：两级热点、连击、冷却 ————

    @Test
    fun regionTapBlushesAndRotatesWhispers() {
        val s = StageTapState()
        val a = s.tap(0.47f, 0.13f, others)!!
        val b = s.tap(0.47f, 0.13f, others)!!
        val c = s.tap(0.47f, 0.13f, others)!!
        val w = StageTaps.DEFAULT_PORTRAIT[0].whispers
        assertEquals(listOf(w[0], w[1], w[0]), listOf(a, b, c).map { it.lines.single().text })
        assertEquals("head_pat", a.regionId)
        assertEquals(2.8f, a.blushSec, 0f)
        assertEquals(listOf("shy_fidget"), a.motions)
        assertEquals(3, s.patCount)
        // 戳脸：2 秒红晕、往左；点肩：不脸红、上弹（happy_cheer）
        val cheek = s.tap(0.5f, 0.3f, others)!!
        assertEquals(2.0f, cheek.blushSec, 0f)
        assertEquals(-1f, cheek.dir, 0f)
        val shoulder = s.tap(0.5f, 0.5f, others)!!
        assertEquals(0f, shoulder.blushSec, 0f)
        assertEquals(listOf("happy_cheer"), shoulder.motions)
        assertEquals("状态满格，随时准备出发。", shoulder.lines.single().text)
        // 每块热点各自计数：头那块已经点过 3 次，再点是第 2 句
        assertEquals(w[1], s.tap(0.47f, 0.13f, others)!!.lines.single().text)
    }

    @Test
    fun missingTheRegionsFallsBackToLegacyHotspots() {
        val s = StageTapState()
        // (0.2, 0.2) 不在默认四块里，落到旧热点的左鬓发饰
        val pin = s.tap(0.2f, 0.2f, others)!!
        assertEquals("legacy_hairpin", pin.regionId)
        assertEquals("蓝紫晶蝶发饰共鸣中——双螺旋群蝶正环绕传讯！", pin.lines.single().text)
        assertEquals(listOf("butterfly_twirl"), pin.motions)
        assertEquals(1, s.butterflyCount)
        assertEquals(0, s.patCount)
        // 腿上：旧热点身体
        val body = s.tap(0.5f, 0.85f, others)!!
        assertEquals("legacy_body", body.regionId)
        assertEquals("我在认真值守呢。", body.lines.single().text)
        // 立绘四周的空白：没有反应
        assertNull(s.tap(0.02f, 0.5f, others))
        assertNull(s.tap(Float.NaN, 0.5f, others))
        // 鲸歌的旧热点台词用鲸歌那套
        assertEquals("鲸鳍耳饰共鸣——深海小蓝鲸与气泡环跃动传讯！", StageTapState().tap(0.15f, 0.3f, SoulThemeId.Abyssal)!!.lines.single().text)
    }

    @Test
    fun headPatComboStartsFromTheSecondPat() {
        val s = StageTapState()
        // (0.25, 0.1)：默认热点头那块从 0.26 开始，这里落到旧热点摸头
        val first = s.tap(0.25f, 0.1f, others)!!
        assertEquals("legacy_head_pat", first.regionId)
        // pat_count = 1 → 第 1 句（live2d.rs:1126 下标是 pat_count % 3）
        assertEquals(StageLines.pat(others)[1], first.lines.single().text)
        assertEquals(-1f, first.dir, 0f)
        val second = s.tap(0.25f, 0.1f, others)!!
        assertEquals("head_pat_combo", second.regionId)
        assertEquals(StageLines.HEAD_PAT_COMBO, second.lines)
        assertEquals(listOf(0f, 1.25f, 2.6f), second.lines.map { it.atSec })
        assertEquals(1f, second.dir, 0f)
        assertEquals(2.8f, second.blushSec, 0f)
        // 没有连击时间窗（pat_count 只增不减）：再过多久点都是连击
        assertEquals("head_pat_combo", s.tap(0.25f, 0.1f, others)!!.regionId)
    }

    @Test
    fun regionTapsCountTowardTheCombo() {
        val s = StageTapState()
        s.tap(0.5f, 0.5f, others) // 点肩，pat_count = 1（live2d.rs:3011）
        assertEquals("head_pat_combo", s.tap(0.25f, 0.1f, others)!!.regionId)
    }

    @Test
    fun noCooldownEveryTapReacts() {
        // 电脑端点按没有冷却：连点 30 下，每下都有反应、都有一句
        val s = StageTapState()
        repeat(30) { assertTrue(s.tap(0.5f, 0.5f, others)!!.lines.isNotEmpty()) }
        assertEquals(30, s.patCount)
    }

    @Test
    fun linesNeverRunOutOfBounds() {
        for (theme in SoulThemeId.entries) {
            val s = StageTapState()
            var x = 0f
            while (x <= 1f) {
                var y = 0f
                while (y <= 1f) {
                    repeat(3) {
                        val r = s.tap(x, y, theme)
                        r?.lines?.forEach { assertTrue("$theme ($x,$y)", it.text.isNotBlank()) }
                        r?.motions?.forEach { assertNotNull("$theme 动作 $it 要认得", StageMotions.kindOf(it)) }
                    }
                    y += 0.05f
                }
                x += 0.05f
            }
            // 7 态台词每个主题 7 句、互不相同
            val lines = StageAction.entries.map { StageLines.action(it, theme) }
            assertEquals(7, lines.toSet().size)
            lines.forEach { assertTrue(it.isNotBlank()) }
        }
    }

    @Test
    fun actionLinesAreCopiedFromTheDesktop() {
        assertEquals("深海极光水殿已点亮，大肥鱼随时待命！", StageLines.action(StageAction.Idle, SoulThemeId.Abyssal))
        assertEquals("喵……让我沿着星语星座梳理一下记忆线索。", StageLines.action(StageAction.Think, SoulThemeId.Starcat))
        assertEquals("星穹液璃已澄澈映照，随时听候调度。", StageLines.action(StageAction.Idle, SoulThemeId.Astral))
        assertEquals("午夜钟声渐缓……切入静默值守模式，随时一键唤醒。", StageLines.action(StageAction.Sleepy, SoulThemeId.P3rReload))
        assertEquals("引力红移告警触发，请立即查看体征与双核看护。", StageLines.action(StageAction.Alert, SoulThemeId.HorizonVoid))
    }

    @Test
    fun bodyLinesDoNotPointToButtonsThePhoneLacks() {
        for (t in SoulThemeId.entries) {
            val line = StageLines.body(t)
            assertFalse(line, "姿态条" in line || "剧情连招" in line)
        }
    }

    @Test
    fun headCenterHitsHeadPatOnEveryTheme() {
        for (t in SoulThemeId.entries) {
            val c = StageTaps.headCenter(t)
            assertEquals(t.name, "head_pat", StageTapState().tap(c.x, c.y, t)!!.regionId)
        }
    }

    // ———— 主题、立绘、轻语 ————

    @Test
    fun themeAliases() {
        assertEquals(SoulThemeId.Starcat, StageTaps.themeOf("gemini-starcat"))
        assertEquals(SoulThemeId.Starcat, StageTaps.themeOf(" Gemini_Starcat "))
        assertEquals(SoulThemeId.P3rReload, StageTaps.themeOf("p3r-reload"))
        assertEquals(SoulThemeId.HorizonVoid, StageTaps.themeOf("horizon-void"))
        assertEquals(SoulThemeId.IonTide, StageTaps.themeOf("no-such-theme"))
        assertEquals(SoulThemeId.IonTide, StageTaps.themeOf("agentsoul-ion"))
    }

    @Test
    fun portraitFollowsTheDesktopMapping() {
        assertEquals("stage/agentsoul-ion.webp", stageAssetFor(""))
        assertEquals("stage/agentsoul-ion.webp", stageAssetFor("agentsoul-ion"))
        assertEquals("stage/gemini-starcat.png", stageAssetFor("gemini-starcat"))
        assertEquals("stage/gemini-starcat.png", stageAssetFor("starcat"))
        // D02：电脑端 P3R 落到 Web 头像 deepseek-whale/base.png
        assertEquals("stage/p3r-deepseek-whale.png", stageAssetFor("p3r-reload"))
        for (slug in listOf("abyssal-biolume", "obsidian-prism", "spatial-astral-study", "neo-celadon-editorial", "sunlit-conservatory",
            "astrolabe-lattice", "golden-dusk-study", "horizon-porcelain", "horizon-void")) {
            assertEquals(slug, "stage/abyssal-biolume.png", stageAssetFor(slug))
        }
    }

    @Test
    fun whisperStaysTwoAndAHalfToFourSecondsByLength() {
        assertEquals(2500L, stageWhisperHoldMs("短"))
        assertEquals(3200L, stageWhisperHoldMs("一二三四五六七八九十一二三四五六七八九十"))
        assertEquals(4000L, stageWhisperHoldMs("长".repeat(60)))
        for (l in StageLines.HEAD_PAT_COMBO) assertTrue(stageWhisperHoldMs(l.text) in 2500L..4000L)
    }

    @Test
    fun whisperStateKeepsOnlyTheLatestLine() {
        val w = StageWhisperState()
        w.show("   ")
        assertNull(w.current)
        w.show("第一句")
        val first = w.current!!
        w.show("第一句")
        val again = w.current!!
        // 同一句再说一次也是新的一条（重新淡入、重新计时）
        assertTrue(again.seq > first.seq)
        w.dismiss(first.seq) // 旧的那条到点了：现在显示的不是它，不收
        assertNotNull(w.current)
        w.dismiss(again.seq)
        assertNull(w.current)
    }
}
