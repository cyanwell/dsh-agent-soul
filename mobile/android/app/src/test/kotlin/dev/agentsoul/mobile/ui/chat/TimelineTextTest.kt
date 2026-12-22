package dev.agentsoul.mobile.ui.chat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** 检查点时间轴的文字规则（U-24）。iOS TimelineTextTests、鸿蒙 TimelineText.test 是同一组用例。 */
class TimelineTextTest {

    @Test
    fun kindsAndReasons() {
        assertEquals("书签", TimelineText.kindLabel("bookmark"))
        assertEquals("保护点", TimelineText.kindLabel("safety"))
        assertEquals("换气", TimelineText.kindLabel("compaction"))
        assertEquals("会话开头", TimelineText.kindLabel("base"))
        assertEquals("future", TimelineText.kindLabel("future"))
        assertEquals("回溯前自动保护", TimelineText.reasonLabel("pre-rewind-safety"))
        assertEquals("手动", TimelineText.reasonLabel("manual"))
        assertEquals("书签", TimelineText.title("bookmark", "  "))
        assertEquals("定稿前", TimelineText.title("bookmark", "定稿前"))
    }

    @Test
    fun numbers() {
        assertEquals("999", TimelineText.compactNum(999))
        assertEquals("45.7K", TimelineText.compactNum(45_678))
        assertEquals("1.23M", TimelineText.compactNum(1_234_567))
        assertEquals("+12", TimelineText.signed(12))
        assertEquals("−1.5K", TimelineText.signed(-1_500))
        assertEquals("0", TimelineText.signed(0))
        assertEquals("12 帧 · 约 3.4K token", TimelineText.statLine(12, 3_400))
    }

    @Test
    fun kindsLineSortsByCountThenName() {
        assertEquals("回复 3 · 用户 3 · 工具结果 1", TimelineText.kindsLine(mapOf("user" to 3L, "assistant" to 3L, "tool_result" to 1L, "event" to 0L)))
        assertEquals("无", TimelineText.kindsLine(emptyMap()))
    }

    @Test
    fun rewindTexts() {
        assertEquals("回溯到「定稿前」（跳过 8 帧）", TimelineText.rewindDivider("定稿前", 8))
        assertEquals("回溯到「检查点」（跳过 2 帧）", TimelineText.rewindDivider("", 2))
        val c = TimelineText.rewindConfirm("定稿前", 8, 2_000)
        assertTrue(c.contains("8 帧") && c.contains("2.0K") && c.contains("撤销"))
    }
}
