package dev.agentsoul.mobile

import android.Manifest
import android.app.NotificationManager
import android.os.Build
import android.os.SystemClock
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.core.UserInput
import dev.agentsoul.mobile.engine.TurnService
import dev.agentsoul.mobile.engine.TurnSession
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

/**
 * 本机的模拟 SSE 服务器（openai 流格式）：每个请求按 [delayMs] 间隔推 [chunks]，再推 [DONE]。
 * 本机地址免 key，测试不碰任何真实密钥、不联网。
 */
class LoopbackSse(@Volatile var chunks: List<String>, @Volatile var delayMs: Long) : Closeable {
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = server.localPort
    val hits = AtomicInteger()

    init {
        thread(isDaemon = true, name = "loopback-sse") {
            while (!server.isClosed) {
                val s = try {
                    server.accept()
                } catch (e: IOException) {
                    break
                }
                thread(isDaemon = true) { serve(s) }
            }
        }
    }

    private fun readRequest(input: InputStream) {
        val head = StringBuilder()
        var last4 = 0
        while (true) {
            val b = input.read()
            if (b < 0) return
            head.append(b.toChar())
            last4 = (last4 shl 8) or b
            if (last4 == 0x0d0a0d0a) break
        }
        val len = Regex("(?i)content-length:\\s*(\\d+)").find(head)?.groupValues?.get(1)?.toInt() ?: 0
        var left = len
        val buf = ByteArray(8192)
        while (left > 0) {
            val n = input.read(buf, 0, minOf(buf.size, left))
            if (n < 0) break
            left -= n
        }
    }

    private fun serve(s: Socket) {
        try {
            s.use { sock ->
                readRequest(sock.getInputStream())
                hits.incrementAndGet()
                val out = sock.getOutputStream()
                out.write("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n".toByteArray())
                out.flush()
                for (c in chunks) {
                    if (delayMs > 0) Thread.sleep(delayMs)
                    val delta = JSONObject().put("content", c)
                    val choice = JSONObject().put("index", 0).put("delta", delta)
                    val data = JSONObject().put("choices", JSONArray().put(choice))
                    out.write("data: $data\n\n".toByteArray(Charsets.UTF_8))
                    out.flush()
                }
                out.write("data: [DONE]\n\n".toByteArray())
                out.flush()
            }
        } catch (e: IOException) {
            // 客户端取消回合时连接被断开：正常
        } catch (e: InterruptedException) {
            // 同上
        }
    }

    override fun close() {
        server.close()
    }
}

/**
 * P3 仪器测试（DESIGN.md v0.2 §8 P3、§6.3）：TurnService 随回合启动和停止，通知上的「停止」能取消回合；
 * 很短的回合也是「先进前台、再停」，不会因为没调 startForeground 让 App 崩溃。
 *
 * 用的是 App 自己的引擎（TurnService 跟着它的活动回合表走），所以先把 MainActivity 拉到前台。
 */
@RunWith(AndroidJUnit4::class)
class TurnServiceTest {

    private val instr = InstrumentationRegistry.getInstrumentation()
    private val ctx = instr.targetContext
    private val app get() = ctx.applicationContext as AgentSoulApp
    private lateinit var server: LoopbackSse
    private var scenario: ActivityScenario<MainActivity>? = null

    private fun waitUntil(what: String, timeoutMs: Long = 15_000, cond: () -> Boolean) {
        val deadline = SystemClock.uptimeMillis() + timeoutMs
        while (!cond()) {
            assertTrue("超时：$what", SystemClock.uptimeMillis() < deadline)
            Thread.sleep(50)
        }
    }

    @Before
    fun setUp() {
        if (Build.VERSION.SDK_INT >= 33) {
            instr.uiAutomation.grantRuntimePermission(ctx.packageName, Manifest.permission.POST_NOTIFICATIONS)
        }
        server = LoopbackSse(chunks = listOf("好的"), delayMs = 0)
        scenario = ActivityScenario.launch(MainActivity::class.java)
        waitUntil("App 进入前台") { app.appVisible }
    }

    @After
    fun tearDown() {
        scenario?.close()
        server.close()
    }

    private fun engineWithSession(): Pair<SoulEngine, String> = runBlocking {
        val e = app.engineHolder.engine()
        e.saveProvider(ProviderInput("mock-local", "本机模拟", "openai", "http://127.0.0.1:${server.port}/v1", "mock-model", null, null))
        val r = e.selectModel(ModelSelection("mock-local", "mock-model", null))
        assertTrue("本机地址应免 key：$r", r.ready && r.keyless)
        e to e.createSession("TurnServiceTest").sessionId
    }

    @Test
    fun serviceFollowsTurnAndStopActionCancels() {
        server.chunks = List(60) { "第${it}段，" }
        server.delayMs = 150 // 约 9 秒的长回合
        val (engine, sid) = engineWithSession()
        val session = TurnSession()
        val handle = engine.startTurn(sid, UserInput("讲一个长故事", emptyList()), session)
        waitUntil("服务启动并进入前台") { TurnService.running.value && TurnService.foreground.value }
        val nm = ctx.getSystemService(NotificationManager::class.java)
        waitUntil("常驻通知出现") { nm.activeNotifications.any { it.id == TurnService.NOTIFICATION_ID } }
        waitUntil("流式输出开始") { session.ui.value.text.isNotEmpty() }
        // 通知上的「停止」：同一个 PendingIntent
        TurnService.stopPendingIntent(ctx).send()
        waitUntil("回合结束") { session.ui.value.finished != null }
        assertEquals(TurnOutcome.CANCELLED, session.ui.value.finished!!.outcome)
        waitUntil("服务停止") { !TurnService.running.value }
        assertTrue("活动回合表已清空", engine.activeTurns().isEmpty())
        assertTrue("用户停止算放弃，不再弹续跑", engine.pendingResolutions().none { it.sessionId == sid })
        handle.close()
    }

    @Test
    fun shortTurnStillEntersForegroundThenStops() {
        server.chunks = listOf("在的。")
        server.delayMs = 0
        val (engine, sid) = engineWithSession()
        val before = TurnService.startCount.get()
        val session = TurnSession()
        val handle = engine.startTurn(sid, UserInput("在吗", emptyList()), session)
        waitUntil("回合结束") { session.ui.value.finished != null }
        assertEquals(TurnOutcome.COMPLETED, session.ui.value.finished!!.outcome)
        assertEquals("在的。", session.ui.value.text)
        waitUntil("服务至少启动过一次（先进前台）") { TurnService.startCount.get() > before }
        waitUntil("没有回合了，服务自己停下") { !TurnService.running.value }
        assertTrue(engine.activeTurns().isEmpty())
        handle.close()
    }
}
