package dev.agentsoul.mobile

import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.agentsoul.mobile.core.SendPhase
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.ui.memsync.EngineMemorySync
import dev.agentsoul.mobile.ui.memsync.skipReasonLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 「记忆同步」的错误码翻译（UI-CONTRACT §1.15）。纯逻辑，不开引擎、不联网。
 * 预览（memorySyncPreview）和执行（memorySyncRun）的异常都经 EngineMemorySync.guard → translate，这里直接测 translate。
 */
@RunWith(AndroidJUnit4::class)
class UiMemorySyncTest {

    /** 官方 2.6.0 电脑端没有 /api/memory/ 下的三条路由：手机通道回 404 NO_ROUTE，核心层报 Http(404)。要说清是电脑端版本不支持，不引导去开开关。 */
    @Test
    fun desktopWithoutMemorySyncSays404Plainly() {
        val e = EngineMemorySync.translate(SoulException.Http(404u, "NO_ROUTE 没有这个路由"))
        assertEquals(EngineMemorySync.DESKTOP_UNSUPPORTED, e.message)
        assertTrue(e.message!!.contains("还不支持记忆同步"))
        assertFalse("不是电脑端开关的问题", e.needsDesktopSetting)
        assertFalse(e.originChanged || e.desktopEpoch || e.needsLink)
        assertFalse("不能把原始的 404 / NO_ROUTE 甩给用户", e.message!!.contains("NO_ROUTE"))
        // 其他状态码不套这句话
        val other = EngineMemorySync.translate(SoulException.Http(500u, "INTERNAL 电脑端出错"))
        assertFalse(other.message.orEmpty().contains("还不支持记忆同步"))
    }

    /** 拉取时手机发现电脑变了才给「从头对一遍」；推送时电脑端拦下的走另一条（契约 0ad51ce）。 */
    @Test
    fun originChangedAndDesktopEpochAreDistinct() {
        val pull = EngineMemorySync.translate(SoulException.Gate("MEMSYNC_ORIGIN_CHANGED", "x"))
        assertTrue(pull.originChanged)
        assertFalse(pull.desktopEpoch)
        val push = EngineMemorySync.translate(SoulException.Gate("MEMSYNC_DESKTOP_EPOCH", "x"))
        assertTrue(push.desktopEpoch)
        assertFalse(push.originChanged)
    }

    @Test
    fun otherCodesMapToFlags() {
        assertTrue(EngineMemorySync.translate(SoulException.Gate("MEMSYNC_DESKTOP_DISABLED", "x")).needsDesktopSetting)
        assertTrue(EngineMemorySync.translate(SoulException.NotConfigured("LINK_NOT_PAIRED", "x")).needsLink)
        assertTrue(EngineMemorySync.translate(SoulException.Gate("LINK_UNPAIRED", "x")).needsLink)
        assertTrue(EngineMemorySync.translate(SoulException.Busy("MEMSYNC_BUSY", "x")).message!!.contains("稍后再试"))
        assertTrue(EngineMemorySync.translate(SoulException.Invalid("BODY_TOO_LARGE", "page", "x")).message!!.contains("太大"))
        // 网络错误走「连接电脑」那套翻译，不会落成空文案
        assertTrue(EngineMemorySync.translate(SoulException.Network(SendPhase.BEFORE_SEND, "x")).message.orEmpty().isNotBlank())
    }

    /** 跳过原因（契约 §1.15 的全部取值）都有中文，不把原码露给用户。 */
    @Test
    fun skipReasonsAllTranslated() {
        for (r in listOf("SECRET", "DUP", "DUP_CONTENT", "HASH_MISMATCH", "TYPE", "AUDIENCE", "EMPTY", "TOO_LARGE")) {
            assertTrue("$r 没有中文", skipReasonLabel(r) != r)
        }
    }
}
