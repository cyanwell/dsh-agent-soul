package dev.agentsoul.mobile

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import java.io.Closeable
import java.io.IOException
import java.io.InputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.ConcurrentLinkedQueue
import kotlin.concurrent.thread

/** 按剧本回复的本机 SSE 服务器：每个请求取一条剧本（文字或工具调用），剧本用完回一句固定的话。 */
class ScriptedSse : Closeable {
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = server.localPort
    val script = ConcurrentLinkedQueue<Pair<List<String>, Long>>()

    init {
        thread(isDaemon = true, name = "scripted-sse") {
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

    fun text(t: String, chunks: Int = 1, delayMs: Long = 0) {
        val parts = if (chunks <= 1) listOf(t) else t.chunked(maxOf(1, t.length / chunks))
        script.add(parts.map { JSONObject().put("choices", JSONArray().put(JSONObject().put("index", 0).put("delta", JSONObject().put("content", it)))).toString() } to delayMs)
    }

    fun tool(id: String, name: String, args: JSONObject) {
        val call = JSONObject().put("index", 0).put("id", id).put("type", "function").put("function", JSONObject().put("name", name).put("arguments", args.toString()))
        script.add(listOf(JSONObject().put("choices", JSONArray().put(JSONObject().put("index", 0).put("delta", JSONObject().put("tool_calls", JSONArray().put(call))))).toString()) to 0L)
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
                val (events, delay) = script.poll() ?: (listOf(JSONObject().put("choices", JSONArray().put(JSONObject().put("index", 0).put("delta", JSONObject().put("content", "好的。")))).toString()) to 0L)
                val out = sock.getOutputStream()
                out.write("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n".toByteArray())
                out.flush()
                for (e in events) {
                    if (delay > 0) Thread.sleep(delay)
                    out.write("data: $e\n\n".toByteArray(Charsets.UTF_8))
                    out.flush()
                }
                out.write("data: [DONE]\n\n".toByteArray())
                out.flush()
            }
        } catch (e: IOException) {
            // 取消时连接被断开：正常
        } catch (e: InterruptedException) {
            // 同上
        }
    }

    override fun close() {
        server.close()
    }
}

/**
 * P5 的 Compose UI 测试（DESIGN.md v0.2 §8 P5）：首启、发消息、取消、回答 ask_user、批准审批、
 * 账本追加被闸门拒绝时的提示、导出被拦截时的提示。LLM 是本机按剧本回复的 SSE 服务器（免 key、不联网）。
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class UiFlowTest {

    @get:Rule
    val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as AgentSoulApp
    private lateinit var llm: ScriptedSse

    @Before
    fun setUp() {
        llm = ScriptedSse()
        runBlocking {
            val e = app.engineHolder.engine()
            e.saveProvider(ProviderInput("mock-ui", "本机模拟", "openai", "http://127.0.0.1:${llm.port}/v1", "m", null, null))
            e.selectModel(ModelSelection("mock-ui", "m", null))
        }
    }

    @After
    fun tearDown() {
        llm.close()
    }

    private fun waitTag(tag: String, ms: Long = 15_000) = rule.waitUntilAtLeastOneExists(hasTestTag(tag), ms)

    private fun waitText(text: String, ms: Long = 15_000) = rule.waitUntilAtLeastOneExists(hasText(text, substring = true), ms)

    /** 首启做过就跳过（同一次运行里各用例共用 App 数据）。 */
    private fun ensureOnboarded() {
        rule.waitUntil(15_000) {
            rule.onAllNodes(hasTestTag("onboarding_done")).fetchSemanticsNodes().isNotEmpty() ||
                rule.onAllNodes(hasTestTag("tab_chat")).fetchSemanticsNodes().isNotEmpty()
        }
        if (rule.onAllNodes(hasTestTag("onboarding_done")).fetchSemanticsNodes().isNotEmpty()) {
            rule.onNodeWithTag("onboarding_name").performTextReplacement("小墨")
            rule.onNodeWithTag("onboarding_call").performTextReplacement("你")
            rule.onNodeWithTag("onboarding_done").performClick()
        }
        waitTag("tab_chat")
    }

    private fun send(text: String) {
        waitTag("chat_input")
        rule.onNodeWithTag("chat_input").performTextInput(text)
        rule.onNodeWithTag("chat_send").performClick()
    }

    @Test
    fun a_onboardingThenChatTabs() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_inbox").performClick()
        waitTag("inbox_list")
        rule.onNodeWithTag("tab_chat").performClick()
        waitTag("chat_input")
    }

    @Test
    fun b_sendStreamsAndCancelStops() {
        ensureOnboarded()
        llm.text("你好，我在。")
        send("在吗")
        waitText("你好，我在。")
        // 一个慢的长回答：中途点停止
        llm.text("这是一个很长很长的回答".repeat(20), chunks = 40, delayMs = 150)
        send("讲个长故事")
        waitTag("chat_stop")
        waitTag("live_turn")
        rule.onNodeWithTag("chat_stop").performClick()
        rule.waitUntil(15_000) { rule.onAllNodes(hasTestTag("chat_stop")).fetchSemanticsNodes().isEmpty() }
    }

    @Test
    fun c_answerAskUser() {
        ensureOnboarded()
        llm.tool("q1", "ask_user", JSONObject().put("question", "喝茶还是咖啡？").put("options", JSONArray().put("茶").put("咖啡")))
        llm.text("那就泡茶。")
        send("问我一个问题")
        waitTag("ask_option_0")
        waitText("喝茶还是咖啡？")
        rule.onNodeWithTag("ask_option_0").performClick()
        waitText("那就泡茶。")
    }

    @Test
    fun d_approveApproval() {
        ensureOnboarded()
        llm.tool("p1", "soul_ledger_append", JSONObject().put("type", "promise").put("text", "明天早上提醒你喝水"))
        llm.text("批准收到，已经按账本闸门的结果处理。")
        send("答应我一件事")
        waitTag("approve_button")
        rule.onNodeWithTag("approve_button").performClick()
        waitText("批准收到")
    }

    @Test
    fun e_ledgerAppendRejectedByGateShowsReason() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_ledger").performClick()
        waitTag("ledger_type")
        rule.onNodeWithTag("ledger_type").performClick()
        waitTag("ledger_type_promise")
        rule.onNodeWithTag("ledger_type_promise").performClick()
        rule.onNodeWithTag("ledger_text").performTextInput("下周一前把报告交出去")
        rule.onNodeWithTag("ledger_append").performClick()
        // 写 promise 的会话不是当前主导（或者还没有 lead）：闸门拦下，界面给出码和原因
        waitTag("error_text")
        waitText("被闸门拦下")
    }

    @Test
    fun f_exportBlockedShowsLocations() {
        ensureOnboarded()
        // 对话里出现了像 key 的串（测试用的假 key）
        llm.text("收到。")
        send("我的 key 是 sk-test-FAKE-0123456789abcdefEXAMPLE")
        waitText("收到。")
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("export_button")
        // 设置页是可滚动的长列：按钮可能在屏幕外，先滚过去再点
        rule.onNodeWithTag("export_button").performScrollTo().performClick()
        rule.waitUntil(30_000) { exists("export_blocked") || exists("error_text") }
        assertTrue("导出没有被拦下：${textOf("error_text")}", exists("export_blocked"))
        rule.onNodeWithTag("export_blocked").performScrollTo()
        waitText("导出被拦下")
    }

    private fun exists(tag: String) = rule.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()

    private fun textOf(tag: String): String? =
        rule.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().firstOrNull()?.config?.getOrNull(SemanticsProperties.Text)?.joinToString { it.text }
}
