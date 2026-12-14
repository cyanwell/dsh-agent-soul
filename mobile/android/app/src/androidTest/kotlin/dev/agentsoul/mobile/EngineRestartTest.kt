package dev.agentsoul.mobile

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.core.SoulException
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.core.UserInput
import dev.agentsoul.mobile.engine.TurnSession
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * [dev.agentsoul.mobile.engine.EngineHolder.restartEngine]（UI-CONTRACT §1.17 H；方舟导回手机导出包后换根用）：
 * 关掉引擎、用原配置在同一个数据根上重新打开。
 *
 * 用本机模拟 SSE（[LoopbackSse]，不联网、不碰任何真实密钥）跑一个长回合：重开时它要被取消，
 * 旧对象报 `ENGINE_CLOSED`，新引擎拿到单写锁（不是只读）、数据还在、代数 +1。
 */
@RunWith(AndroidJUnit4::class)
class EngineRestartTest {

    private val ctx = InstrumentationRegistry.getInstrumentation().targetContext
    private val app get() = ctx.applicationContext as AgentSoulApp
    private lateinit var server: LoopbackSse

    private fun waitUntil(what: String, timeoutMs: Long = 15_000, cond: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (!cond()) {
            assertTrue("超时：$what", SystemClock.uptimeMillis() < deadline)
            SystemClock.sleep(50)
        }
    }

    @Before
    fun setUp() {
        // 80 段、每段 100ms：回合至少跑 8 秒，重开时一定还在跑
        server = LoopbackSse(chunks = List(80) { "第${it}段，" }, delayMs = 100)
    }

    @After
    fun tearDown() {
        server.close()
    }

    @Test
    fun restartCancelsRunningTurnAndReopensSameRoot() = runBlocking {
        val holder = app.engineHolder
        val old = holder.engine()
        old.saveProvider(ProviderInput("mock-local", "本机模拟", "openai", "http://127.0.0.1:${server.port}/v1", "mock-model", null, null))
        assertTrue("本机地址应免 key", old.selectModel(ModelSelection("mock-local", "mock-model", null)).ready)
        val sid = old.createSession("EngineRestartTest").sessionId
        val session = TurnSession()
        old.startTurn(sid, UserInput("讲一个长故事", emptyList()), session)
        waitUntil("回合开始吐字") { session.ui.value.chunks > 0 }
        val gen0 = holder.generation.value

        val report = holder.restartEngine()

        assertEquals("代数 +1", gen0 + 1, holder.generation.value)
        assertTrue("至少取消了这个在跑的回合：$report", report.cancelledTurns >= 1u)
        waitUntil("旧回合收到 onFinished") { session.ui.value.finished != null }
        assertEquals(TurnOutcome.CANCELLED, session.ui.value.finished!!.outcome)

        val fresh = holder.engine()
        assertNotSame("换上了新引擎", old, fresh)
        assertTrue("同一个数据根：重开前建的会话还在", fresh.listSessions(SessionFilter(archived = false)).any { it.sessionId == sid })
        assertNull("新引擎拿到了单写锁（不是只读）", fresh.status().readOnly)
        fresh.createSession("重开后能写")
        assertNull("没有待换的根时没有换根说明", holder.lastRestoreNote)

        // 旧对象：会报错的方法一律 Busy(ENGINE_CLOSED)
        val err = runCatching { old.createSession("旧对象不该能写") }.exceptionOrNull()
        assertTrue("旧对象应报 Busy(ENGINE_CLOSED)：$err", err is SoulException.Busy && err.code == "ENGINE_CLOSED")
    }
}
