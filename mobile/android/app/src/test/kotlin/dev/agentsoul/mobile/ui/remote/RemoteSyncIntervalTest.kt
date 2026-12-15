package dev.agentsoul.mobile.ui.remote

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** 远程定时同步间隔（FFI 20 §1.20 E）：合法值 0 或 10..3600，界面不悄悄夹值。 */
class RemoteSyncIntervalTest {

    @Test
    fun parse() {
        assertEquals(0u, parseSyncSecs("0"))
        assertEquals(10u, parseSyncSecs("10"))
        assertEquals(3600u, parseSyncSecs(" 3600 "))
        assertNull(parseSyncSecs("9"))
        assertNull(parseSyncSecs("3601"))
        assertNull(parseSyncSecs(""))
        assertNull(parseSyncSecs("abc"))
    }

    @Test
    fun labels() {
        assertEquals("每 30 秒", syncLabel(30u))
        assertEquals("每 5 分钟", syncLabel(300u))
        assertEquals("每 90 秒", syncLabel(90u))
        assertEquals("关掉了（只在连上、切会话时同步）", syncLabel(0u))
    }
}