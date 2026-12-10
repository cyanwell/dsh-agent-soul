package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.ui.theme.MotionMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** 对话页伴随灵境的纯规则（[CompanionPolicy]）：形态、尺寸、轻语清洗和停留时长、头像裁切。 */
class CompanionPolicyTest {

    @Test
    fun motionScaleMatchesStageSlot() {
        assertEquals(1f, CompanionPolicy.motionScale(MotionMode.Full), 0f)
        assertEquals(0.35f, CompanionPolicy.motionScale(MotionMode.Reduced), 0f)
        assertEquals(0f, CompanionPolicy.motionScale(MotionMode.Off), 0f)
    }

    @Test
    fun formFollowsPrefWhenKeyboardIsDown() {
        assertEquals(CompanionForm.Collapsed, CompanionPolicy.form(expandedPref = false, imeDp = 0f, screenHeightDp = 800))
        assertEquals(CompanionForm.Expanded, CompanionPolicy.form(expandedPref = true, imeDp = 0f, screenHeightDp = 800))
    }

    @Test
    fun keyboardFoldsStageIntoOneRow() {
        // 键盘弹出、空间还够：展开的小舞台临时收成一行（偏好不改）
        assertEquals(CompanionForm.Collapsed, CompanionPolicy.form(expandedPref = true, imeDp = 300f, screenHeightDp = 900))
        assertEquals(CompanionForm.Collapsed, CompanionPolicy.form(expandedPref = false, imeDp = 300f, screenHeightDp = 900))
    }

    @Test
    fun keyboardOnShortScreenHidesTheBar() {
        // 640 高的手机弹出 260 的键盘只剩 380：整条先藏起来，输入框不被挤没
        assertEquals(CompanionForm.Hidden, CompanionPolicy.form(expandedPref = false, imeDp = 260f, screenHeightDp = 640))
        assertEquals(CompanionForm.Hidden, CompanionPolicy.form(expandedPref = true, imeDp = 260f, screenHeightDp = 640))
    }

    @Test
    fun tinyWindowStaysCollapsed() {
        // 分屏小窗：30% 不到 100dp，展开后按钮和轻语会叠在一起，保持一行
        assertFalse(CompanionPolicy.canExpand(300))
        assertEquals(CompanionForm.Collapsed, CompanionPolicy.form(expandedPref = true, imeDp = 0f, screenHeightDp = 300))
        // 横屏手机（约 360 高）还放得下
        assertTrue(CompanionPolicy.canExpand(360))
    }

    @Test
    fun expandedHeightAbout200AndAtMost30Percent() {
        assertEquals(200f, CompanionPolicy.expandedHeightDp(900), 0.01f)
        assertEquals(200f, CompanionPolicy.expandedHeightDp(667), 0.01f)
        assertEquals(150f, CompanionPolicy.expandedHeightDp(500), 0.01f)
        assertEquals(108f, CompanionPolicy.expandedHeightDp(360), 0.01f)
    }

    @Test
    fun sheetStageHeight() {
        // 竖屏按 3:4 由宽定；横屏不超过屏高 62%；大屏封顶 560；再小也有 160
        assertEquals((412 - 32) * 4f / 3f, CompanionPolicy.sheetStageHeightDp(412, 915), 0.01f)
        assertEquals(411 * 0.62f, CompanionPolicy.sheetStageHeightDp(915, 411), 0.01f)
        assertEquals(560f, CompanionPolicy.sheetStageHeightDp(800, 1280), 0.01f)
        assertEquals(160f, CompanionPolicy.sheetStageHeightDp(150, 200), 0.01f)
    }

    @Test
    fun whisperHoldsAboutSixSeconds() {
        // 从电脑端的 4.4 秒起、每字加 80ms，最少 6 秒、最多 8 秒
        assertEquals(6_000L, CompanionPolicy.whisperHoldMs("好的"))
        assertEquals(6_000L, CompanionPolicy.whisperHoldMs(TEN.repeat(2)))
        assertEquals(6_800L, CompanionPolicy.whisperHoldMs(TEN.repeat(3)))
        assertEquals(8_000L, CompanionPolicy.whisperHoldMs(TEN.repeat(5) + "…"))
        // 按码点数：一个表情算一个字
        assertEquals(CompanionPolicy.whisperHoldMs("好".repeat(30)), CompanionPolicy.whisperHoldMs("😀".repeat(30)))
    }

    @Test
    fun cleanWhisperFlattensMarkdownAndWhitespace() {
        assertEquals("你好 世界", CompanionPolicy.cleanWhisper("  **你好**\n\n  `世界`  "))
        assertEquals("标题 一 二", CompanionPolicy.cleanWhisper("# 标题\n> 一\t　二"))
        assertEquals("链接 尾巴", CompanionPolicy.cleanWhisper("[链接] 尾巴"))
    }

    @Test
    fun cleanWhisperBlankBecomesNull() {
        assertNull(CompanionPolicy.cleanWhisper(null))
        assertNull(CompanionPolicy.cleanWhisper(""))
        assertNull(CompanionPolicy.cleanWhisper(" \n\t "))
        assertNull(CompanionPolicy.cleanWhisper("**``##"))
    }

    @Test
    fun cleanWhisperCutsAt48WithEllipsis() {
        val long = TEN.repeat(6)
        assertEquals(long.take(48) + "…", CompanionPolicy.cleanWhisper(long))
        // 正好 48 字，或者多出来的只是空白和 Markdown 符号：不加省略号（电脑端按原文长度判断，这里有意不同）
        val exact = long.take(48)
        assertEquals(exact, CompanionPolicy.cleanWhisper(exact))
        assertEquals(exact, CompanionPolicy.cleanWhisper("$exact  **  \n"))
        // 自定义上限
        assertEquals("一二三…", CompanionPolicy.cleanWhisper(TEN, maxChars = 3))
    }

    @Test
    fun cleanWhisperNeverSplitsEmoji() {
        val w = CompanionPolicy.cleanWhisper("😀".repeat(50))!!
        assertEquals("😀".repeat(48) + "…", w)
        assertEquals(49, w.codePointCount(0, w.length))
    }

    @Test
    fun nextWhisperIsReplacedOnlyByText() {
        val a = CompanionPolicy.nextWhisper(null, cue(1, "  先想一想\n"))
        assertEquals(CompanionWhisper(1, "先想一想"), a)
        // 不带轻语的指令（只换姿态）：还是原来那句，不重新计时
        assertSame(a, CompanionPolicy.nextWhisper(a, cue(2, null)))
        assertSame(a, CompanionPolicy.nextWhisper(a, cue(3, "  **  ")))
        assertNull(CompanionPolicy.nextWhisper(null, cue(4, null)))
        // 字一样、seq 不同：算新的一句（重新计时）
        assertEquals(CompanionWhisper(5, "先想一想"), CompanionPolicy.nextWhisper(a, cue(5, "先想一想")))
    }

    @Test
    fun avatarCropLandsOnTheFace() {
        // 量过的位置（见 CompanionPolicy.FACES）：鲸歌 768×1024、星语猫娘 583×1280
        assertEquals(CompanionAvatarCrop(245, 27, 253), CompanionPolicy.avatarCrop("stage/abyssal-biolume.png", 768, 1024))
        assertEquals(CompanionAvatarCrop(167, 63, 233), CompanionPolicy.avatarCrop("stage/gemini-starcat.png", 583, 1280))
        // 按 2 的幂缩小解码后，裁切框跟着缩
        assertEquals(CompanionAvatarCrop(122, 13, 127), CompanionPolicy.avatarCrop("stage/abyssal-biolume.png", 384, 512))
    }

    @Test
    fun avatarCropAlwaysInsideTheImage() {
        val assets = listOf("stage/abyssal-biolume.png", "stage/gemini-starcat.png", "stage/somebody-else.png")
        val sizes = listOf(768 to 1024, 384 to 512, 583 to 1280, 291 to 640, 1 to 1, 10 to 3, 3 to 10, 1000 to 200)
        for (a in assets) {
            for ((w, h) in sizes) {
                val c = CompanionPolicy.avatarCrop(a, w, h)
                assertTrue(
                    "$a $w×$h → $c",
                    c.size in 1..minOf(w, h) && c.x >= 0 && c.y >= 0 && c.x + c.size <= w && c.y + c.size <= h,
                )
            }
        }
        assertEquals(0, CompanionPolicy.avatarCrop("stage/abyssal-biolume.png", 0, 100).size)
        assertEquals(0, CompanionPolicy.avatarCrop("stage/abyssal-biolume.png", 100, -1).size)
    }

    @Test
    fun p3rPortraitHasItsOwnFace() {
        // deepseek-whale 896×1200（P3R 的立绘，也是鲸歌 MicroRig 主立绘那张画）：中心 (401, 206)、边长 287，不走通用位置
        assertEquals(CompanionAvatarCrop(258, 63, 287), CompanionPolicy.avatarCrop("stage/p3r-deepseek-whale.png", 896, 1200))
        val c = CompanionPolicy.avatarCrop("stage/p3r-deepseek-whale.png", 896, 1200)
        // 双眼 (361, 212)、(430, 194) 和嘴 (405, 242) 都在框里
        for ((x, y) in listOf(361 to 212, 430 to 194, 405 to 242)) {
            assertTrue("($x, $y) 在 $c 里", x in c.x..(c.x + c.size) && y in c.y..(c.y + c.size))
        }
        // 鲸歌主题台上是 MicroRig 的主立绘，头像跟着从这张画里裁；其余主题和台上的单图一致
        assertEquals("stage/p3r-deepseek-whale.png", stageAvatarAssetFor("abyssal-biolume"))
        assertEquals("stage/p3r-deepseek-whale.png", stageAvatarAssetFor("p3r-reload"))
        assertEquals("stage/gemini-starcat.png", stageAvatarAssetFor("gemini-starcat"))
        assertEquals("stage/abyssal-biolume.png", stageAvatarAssetFor("obsidian-prism"))
    }

    @Test
    fun tapWhisperIsCleanedAndNumberedApartFromCues() {
        assertEquals(CompanionWhisper(-1, "呜哇，呆毛翘起来啦！"), CompanionPolicy.tapWhisper(-1, "  **呜哇，呆毛翘起来啦！**\n"))
        assertNull(CompanionPolicy.tapWhisper(-2, "  #  "))
        // 字一样、seq 不同：伴随条会重新计时
        assertTrue(CompanionPolicy.tapWhisper(-3, "嗨") != CompanionPolicy.tapWhisper(-4, "嗨"))
    }

    private fun cue(seq: Long, whisper: String?) = StageCue(seq, AffectiveState.Reasoning, StageAction.Think, null, whisper)

    private companion object {
        const val TEN = "一二三四五六七八九十"
    }
}
