package dev.agentsoul.mobile.ui.chat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** 会话列表折叠和相对时间（U-07）。iOS SessionListRulesTests、鸿蒙 SessionListRules.test 是同一组用例。 */
class SessionListRulesTest {

    @Test
    fun foldsAfterTen() {
        assertEquals(10, SessionListRules.visibleCount(15, showAll = false, searching = false))
        assertEquals(15, SessionListRules.visibleCount(15, showAll = true, searching = false))
        assertEquals(15, SessionListRules.visibleCount(15, showAll = false, searching = true))
        assertEquals(7, SessionListRules.visibleCount(7, showAll = false, searching = false))
    }

    @Test
    fun foldToggleOnlyWhenOverLimitAndNotSearching() {
        assertFalse(SessionListRules.hasFoldToggle(10, searching = false))
        assertTrue(SessionListRules.hasFoldToggle(11, searching = false))
        assertFalse(SessionListRules.hasFoldToggle(11, searching = true))
        assertEquals("展开更多（5）", SessionListRules.foldLabel(15, showAll = false))
        assertEquals("收起", SessionListRules.foldLabel(15, showAll = true))
    }

    @Test
    fun relativeTime() {
        val now = 1_800_000_000_000L
        assertEquals("", SessionListRules.relativeTime(0L, now))
        assertEquals("刚刚", SessionListRules.relativeTime(now - 59_000, now))
        assertEquals("刚刚", SessionListRules.relativeTime(now + 5_000, now))
        assertEquals("5m", SessionListRules.relativeTime(now - 5 * 60_000L, now))
        assertEquals("7h", SessionListRules.relativeTime(now - 7 * 3_600_000L, now))
        assertEquals("2d", SessionListRules.relativeTime(now - 2 * 86_400_000L, now))
        assertEquals("3mo", SessionListRules.relativeTime(now - 95 * 86_400_000L, now))
        assertEquals("1y", SessionListRules.relativeTime(now - 400 * 86_400_000L, now))
    }
}
