package dev.agentsoul.mobile.ui.chat

import org.junit.Assert.assertEquals
import org.junit.Test

/** 聚焦弹层（FFI 20 §1.20 A）的文字。 */
class FocusTextTest {
    @Test
    fun labels() {
        assertEquals("自动", focusSourceLabel("auto"))
        assertEquals("手写", focusSourceLabel("manual"))
        assertEquals("硬约束", focusSourceLabel("hard_constraint"))
        assertEquals("意外发现", focusSourceLabel("high_surprise"))
        assertEquals("x", focusSourceLabel("x"))
        assertEquals("进行中", focusStepLabel("running"))
        assertEquals("完成了", focusStepLabel("done"))
    }
}