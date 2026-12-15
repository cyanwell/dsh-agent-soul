package dev.agentsoul.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** 整理记忆（FFI 21 §1.21 A）的文字和净化后的核对。 */
class HygieneTextTest {
    @Test
    fun labelsAndMismatch() {
        assertEquals("系统注入", hygieneKindLabel("injection"))
        assertEquals("二手转录", hygieneKindLabel("secondhand_transcript"))
        assertEquals("重复的旧记录", hygieneKindLabel("duplicate_ledger"))
        assertEquals("手动隔离", hygieneKindLabel("manual"))
        assertNull(purifyMismatch(5, 5))
        assertTrue(purifyMismatch(5, 3)!!.contains("实际隔离了 3 条"))
        assertTrue(purifyMismatch(3, 5)!!.contains("又多了"))
    }
}