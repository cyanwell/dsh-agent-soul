package dev.agentsoul.mobile

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.longClick
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.ui.desktop.DesktopLinkState
import dev.agentsoul.mobile.ui.desktop.LinkMode
import dev.agentsoul.mobile.ui.desktop.LinkStatus
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.json.JSONObject
import org.junit.After
import org.junit.Assert.assertEquals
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

/**
 * 按剧本回复的本机 SSE 服务器：每个对话请求取一条剧本（文字或工具调用），剧本用完回一句固定的话。
 * `GET …/models` 回一份固定的模型清单（m、m2），不占剧本。收到的请求体都记在 [bodies] 里。
 */
class ScriptedSse : Closeable {
    private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
    val port: Int = server.localPort
    val script = ConcurrentLinkedQueue<Pair<List<String>, Long>>()
    val bodies = ConcurrentLinkedQueue<String>()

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

    /** 读完一个请求，返回请求行（如 `GET /v1/models HTTP/1.1`）。 */
    private fun readRequest(input: InputStream): String {
        val head = StringBuilder()
        var last4 = 0
        while (true) {
            val b = input.read()
            if (b < 0) return head.lineSequence().firstOrNull().orEmpty()
            head.append(b.toChar())
            last4 = (last4 shl 8) or b
            if (last4 == 0x0d0a0d0a) break
        }
        val len = Regex("(?i)content-length:\\s*(\\d+)").find(head)?.groupValues?.get(1)?.toInt() ?: 0
        val body = java.io.ByteArrayOutputStream()
        var left = len
        val buf = ByteArray(8192)
        while (left > 0) {
            val n = input.read(buf, 0, minOf(buf.size, left))
            if (n < 0) break
            body.write(buf, 0, n)
            left -= n
        }
        if (len > 0) bodies.add(body.toString(Charsets.UTF_8.name()))
        return head.lineSequence().firstOrNull().orEmpty()
    }

    private fun serve(s: Socket) {
        try {
            s.use { sock ->
                val requestLine = readRequest(sock.getInputStream())
                if (requestLine.startsWith("GET ") && requestLine.substringBefore(" HTTP").trimEnd('/').endsWith("/models")) {
                    val json = JSONObject().put("object", "list").put(
                        "data",
                        JSONArray().put(JSONObject().put("id", "m").put("object", "model")).put(JSONObject().put("id", "m2").put("object", "model")),
                    ).toString().toByteArray(Charsets.UTF_8)
                    val out = sock.getOutputStream()
                    out.write("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: ${json.size}\r\nConnection: close\r\n\r\n".toByteArray())
                    out.write(json)
                    out.flush()
                    return@use
                }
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
        // 第一次发送时 App 会申请通知权限：系统权限弹窗盖在 App 上面，会让后面的点按和取节点失效
        // （设备测试里 l、s 在清过数据后报「No compose hierarchies」/ 发送没反应）。这里先授予，弹窗就不会出现。
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            val instr = InstrumentationRegistry.getInstrumentation()
            instr.uiAutomation.grantRuntimePermission(instr.targetContext.packageName, android.Manifest.permission.POST_NOTIFICATIONS)
        }
        llm = ScriptedSse()
        runBlocking {
            val e = app.engineHolder.engine()
            e.saveProvider(ProviderInput("mock-ui", "本机模拟", "openai", "http://127.0.0.1:${llm.port}/v1", "m", null, null))
            e.selectModel(ModelSelection("mock-ui", "m", null))
        }
        clearRemoteResidue()
    }

    /**
     * 隔离：UiRemoteSoulTest 中途挂掉时，可能留下回环的远程地址（ws://127.0.0.1:…）和远程模式。
     * 对话页顶部的「本机 / 远程」切换条会因此出现，占掉高度，把 k 的工具组挤出可见范围。
     * 这里只清这种测试残留：真实地址（非回环）一律不动；配对和凭证也不动（remoteForget 只清地址、pin、auth）。
     */
    private fun clearRemoteResidue() {
        val prefs = dev.agentsoul.mobile.ui.remote.RemoteSoulStore.get(app).prefs
        val url = prefs.endpoint?.url ?: return
        if (!url.startsWith("ws://127.0.0.1:")) return
        prefs.endpoint = null
        prefs.lastSessionId = null
        prefs.setRemoteMode(false)
        try { runBlocking { app.engineHolder.engine().remoteForget() } } catch (ignored: Throwable) { }
        rule.waitForIdle()
    }

    @After
    fun tearDown() {
        llm.close()
    }

    /**
     * 等某个 testTag 出现。查「未合并」的语义树：可点的容器（整条助手消息、会话行）会把子节点的语义合并进来，
     * 合并后只留父节点的 testTag，子节点的 tag（代码块、星标点）在合并树里就找不到了。
     */
    private fun waitTag(tag: String, ms: Long = 15_000) =
        rule.waitUntil(ms) { rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }

    private fun waitText(text: String, ms: Long = 15_000) = rule.waitUntilAtLeastOneExists(hasText(text, substring = true), ms)

    /** 首启做过就跳过（同一次运行里各用例共用 App 数据）。这一次真做了首启就返回 true。 */
    private fun ensureOnboarded(): Boolean {
        rule.waitUntil(15_000) {
            rule.onAllNodes(hasTestTag("onboarding_name")).fetchSemanticsNodes().isNotEmpty() ||
                rule.onAllNodes(hasTestTag("tab_chat")).fetchSemanticsNodes().isNotEmpty()
        }
        var did = false
        if (rule.onAllNodes(hasTestTag("onboarding_name")).fetchSemanticsNodes().isNotEmpty()) {
            // 首启三步：① 认识 → ② 配置模型（setUp 里已经配好模拟供应商）→ ③ 启程
            rule.onNodeWithTag("onboarding_name").performTextReplacement("小墨")
            rule.onNodeWithTag("onboarding_call").performTextReplacement("你")
            rule.onNodeWithTag("onboarding_ledger").performTextReplacement("测试账本")
            rule.onNodeWithTag("onboarding_next").performClick()
            waitTag("onboarding_next_model")
            rule.waitForIdle()
            rule.onNodeWithTag("onboarding_next_model").assertIsDisplayed().assertIsEnabled().performClick()
            waitTag("onboarding_done")
            rule.waitUntil(15_000) { textOf("onboarding_llm")?.contains("可以对话") == true }
            rule.onNodeWithTag("onboarding_done").performClick()
            did = true
        }
        waitTag("tab_chat")
        return did
    }

    private fun send(text: String) {
        waitTag("chat_input")
        rule.onNodeWithTag("chat_input").performTextInput(text)
        rule.onNodeWithTag("chat_send").performClick()
    }

    /** 打开「记忆」底栏页，再点其中的子页签（tab_ledger / tab_doctor）。 */
    private fun openMemory(sub: String) {
        rule.onNodeWithTag("tab_memory").performClick()
        waitTag(sub)
        rule.onNodeWithTag(sub).performClick()
    }

    @Test
    fun a_onboardingThenChatTabs() {
        val did = ensureOnboarded()
        // 底栏五页：对话 / 灵境 / 记忆 / 事件 / 设置
        listOf("tab_chat", "tab_stage", "tab_memory", "tab_events", "tab_settings").forEach { waitTag(it) }
        // 首启时起的账本名直接出现在「记忆」里账本的页签上（不叫《墨》）
        rule.onNodeWithTag("tab_memory").performClick()
        waitTag("tab_ledger")
        if (did) rule.waitUntil(15_000) { textOf("tab_ledger")?.contains("测试账本") == true }
        rule.onNodeWithTag("tab_events").performClick()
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
        openMemory("tab_ledger")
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
        // 导出在「设置 → 灵魂方舟」二级页里；设置首页是可滚动的长列，入口可能在屏幕外，先滚过去再点
        waitTag("open_ark")
        rule.onNodeWithTag("open_ark").performScrollTo().performClick()
        waitTag("export_button")
        rule.onNodeWithTag("export_button").performScrollTo().performClick()
        rule.waitUntil(30_000) { exists("export_blocked") || exists("error_text") }
        assertTrue("导出没有被拦下：${textOf("error_text")}", exists("export_blocked"))
        rule.onNodeWithTag("export_blocked").performScrollTo()
        waitText("导出被拦下")
    }

    /** 账本展示名：设置里改名后页签、账本页标题、体检里账本那一项都跟着变；长正文折叠，点开能看全文。 */
    @Test
    fun g_ledgerNameRenameAndLongTextExpands() {
        ensureOnboarded()
        // 账本名存在 App 数据里，跨轮保留：先回到默认名。不然第二次跑时「小本本」已经是现名，保存按钮是灰的，等不到提示（int-17 设备测试碰到）
        runBlocking { app.engineHolder.engine().setLedgerName("") }
        try {
            ledgerRenameFlow()
        } finally {
            runCatching { runBlocking { app.engineHolder.engine().setLedgerName("") } }
        }
    }

    private fun ledgerRenameFlow() {
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("ledger_name_field")
        rule.onNodeWithTag("ledger_name_field").performScrollTo().performTextReplacement("小本本")
        rule.onNodeWithTag("ledger_name_save").performScrollTo().performClick()
        rule.waitUntil(15_000) { rule.onAllNodes(hasText("账本现在叫「小本本」", substring = true)).fetchSemanticsNodes().isNotEmpty() }

        // 「记忆」里账本的页签跟着改名
        rule.onNodeWithTag("tab_memory").performClick()
        waitTag("tab_ledger")
        rule.waitUntil(15_000) { textOf("tab_ledger")?.contains("小本本") == true }
        rule.onNodeWithTag("tab_ledger").performClick()
        rule.waitUntil(15_000) { textOf("ledger_title")?.contains("小本本") == true }
        // 宽屏（MuMu 横屏 1920）一行能放八十来个字，写长一些，保证超过折叠的四行
        val long = "这是一段很长的账本正文，用来检查长文本不会在右边被截断。".repeat(40)
        rule.onNodeWithTag("ledger_type").performClick()
        waitTag("ledger_type_fact")
        rule.onNodeWithTag("ledger_type_fact").performClick()
        rule.onNodeWithTag("ledger_text").performTextInput(long)
        rule.onNodeWithTag("ledger_append").assertIsDisplayed().performClick()
        rule.waitUntil(15_000) {
            rule.onAllNodes(hasText("已写入第", substring = true)).fetchSemanticsNodes().isNotEmpty() || exists("error_text")
        }
        assertTrue("长正文没写进去：${textOf("error_text")}", !exists("error_text"))
        // 写成功后表单清空；新的一行折叠显示，滚过去点「展开全文」
        rule.waitUntil(15_000) { inputOf("ledger_text").isNullOrEmpty() }
        rule.onNodeWithTag("ledger_list").performScrollToNode(hasTestTag("expand_toggle"))
        rule.onAllNodes(hasTestTag("expand_toggle")).onFirst().performClick()
        waitText("收起")

        rule.onNodeWithTag("tab_doctor").performClick()
        waitText("小本本（mo）")
    }

    /** 自定义供应商：内置供应商用下拉选；加一个本机「中转站」，存 key、测试连接、探测模型、选用，回对话页就走它。 */
    @Test
    fun h_customProviderFormSaveTestProbeSelect() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("open_providers")
        rule.onNodeWithTag("open_providers").performScrollTo().performClick()

        // 内置供应商：卡片网格里点一张（电脑端「快速选型」），不再手输 id
        waitTag("providers_grid")
        waitTag("builtin_item_siliconflow")
        rule.onNodeWithTag("builtin_item_siliconflow").performScrollTo().performClick()
        rule.waitUntil(15_000) { textOf("provider_base_url")?.contains("api.siliconflow.cn") == true }

        // 自定义供应商表单
        rule.onNodeWithTag("custom_add").performScrollTo().performClick()
        waitTag("custom_name")
        rule.onNodeWithTag("custom_name").performTextInput("本机中转")
        rule.onNodeWithTag("custom_base_url").performTextInput("http://127.0.0.1:${llm.port}/v1")
        rule.onNodeWithTag("custom_model").performTextInput("m")
        rule.onNodeWithTag("custom_key").performTextInput("fake-ui-key-EXAMPLE-0001")
        rule.onNodeWithTag("custom_save").performClick()
        waitTag("custom_item_127-0-0-1")
        rule.waitUntil(15_000) { textOf("provider_base_url")?.contains("127.0.0.1:${llm.port}") == true }

        // 测试连接
        llm.text("在的")
        rule.onNodeWithTag("provider_test").performScrollTo().performClick()
        rule.waitUntil(15_000) { textOf("providers_notice")?.contains("连接正常") == true }

        // 探测模型 → 点 m2 选用
        rule.onNodeWithTag("provider_probe").performScrollTo().performClick()
        waitTag("provider_model_m2")
        rule.onNodeWithTag("provider_model_m2").performScrollTo().performClick()
        rule.waitUntil(15_000) { textOf("providers_readiness")?.contains("本机中转 / m2") == true }

        // 回对话页：这一回合走的是刚选的中转站和模型
        rule.onNodeWithTag("sub_back").performClick()
        rule.onNodeWithTag("tab_chat").performClick()
        llm.text("中转站回话了")
        send("走中转站")
        waitText("中转站回话了")
        assertTrue("对话请求用的是选中的模型 m2", llm.bodies.any { it.contains("走中转站") && it.contains("\"model\":\"m2\"") })
        assertTrue("key 只走请求头，不出现在任何请求正文里", llm.bodies.none { it.contains("fake-ui-key-EXAMPLE-0001") })
    }

    /** 外观：主题卡先预览、点「应用」才保存；动效档选了立即保存；用完还原成「跟随系统」。 */
    @Test
    fun i_appearanceThemePreviewApplyAndMotion() {
        ensureOnboarded()
        val prefs = dev.agentsoul.mobile.ui.theme.ThemePrefs.get(app)
        val initial = prefs.state.value
        try {
            rule.onNodeWithTag("tab_settings").performClick()
            waitTag("open_appearance")
            rule.onNodeWithTag("open_appearance").performScrollTo().performClick()
            waitTag("appearance_page")
            rule.onNodeWithTag("appearance_theme_gemini-starcat").performScrollTo().performClick()
            // 只是预览：还没保存
            assertEquals("预览不应直接保存", initial.themeId, prefs.state.value.themeId)
            rule.onNodeWithTag("appearance_apply").performScrollTo().performClick()
            rule.waitUntil(5_000) { prefs.state.value.themeId == dev.agentsoul.mobile.ui.theme.SoulThemeId.Starcat }
            // 统一的短提示（Snackbar）
            waitTag("toast")
            waitText("已应用「Gemini 星语猫娘")
            rule.onNodeWithTag("motion_Off").performScrollTo().performClick()
            rule.waitUntil(5_000) { prefs.state.value.motion == dev.agentsoul.mobile.ui.theme.MotionMode.Off }
            // 背景图默认开，关掉就只剩纯色底
            waitTag("theme_backdrop")
            rule.onNodeWithTag("appearance_backdrop").performScrollTo().performClick()
            rule.waitUntil(5_000) { !prefs.state.value.backdrop && !exists("theme_backdrop") }
            rule.onNodeWithTag("sub_back").performClick()
            // 设置首页的外观摘要条跟着变
            waitText("Gemini 星语猫娘")
        } finally {
            prefs.setTheme(initial.themeId)
            prefs.setCommunity(initial.communityId)
            prefs.setMotion(initial.motion)
            prefs.setFontScale(initial.fontScale)
            prefs.setBackdrop(initial.backdrop)
        }
    }

    /**
     * U-14 社区主题：调试包里「从内置样本导入」→ 审核通过 → 导入 → 应用（背景图不画）→ 再导入一次问覆盖 → 删除。
     * 结尾把外观设置和导入的主题都收回去。
     */
    @Test
    fun i2_communityThemeImportApplyDelete() {
        ensureOnboarded()
        val prefs = dev.agentsoul.mobile.ui.theme.ThemePrefs.get(app)
        val themes = dev.agentsoul.mobile.ui.theme.community.CommunityThemes.get(app)
        try {
            rule.onNodeWithTag("tab_settings").performClick()
            waitTag("open_appearance")
            rule.onNodeWithTag("open_appearance").performScrollTo().performClick()
            waitTag("community_card")
            rule.onNodeWithTag("community_sample").performScrollTo().performClick()
            waitTag("community_report")
            waitText("审核通过")
            waitText("未校验完整性")
            rule.onNodeWithTag("community_report_ok").performClick()
            rule.waitUntil(5_000) { themes.exists("sample-paper") }
            rule.onNodeWithTag("community_apply_sample-paper").performScrollTo().performClick()
            rule.waitUntil(5_000) { prefs.state.value.communityId == "sample-paper" }
            // 社区主题不画背景图
            rule.waitUntil(5_000) { !exists("theme_backdrop") }
            // 再导入一次：同 id，问要不要覆盖
            rule.onNodeWithTag("community_sample").performScrollTo().performClick()
            rule.onNodeWithTag("community_report_ok").performClick()
            waitTag("community_overwrite")
            rule.onNodeWithTag("community_overwrite").performClick()
            // 删掉正在用的：回到旗舰主题
            rule.onNodeWithTag("community_delete_sample-paper").performScrollTo().performClick()
            rule.waitUntil(5_000) { !themes.exists("sample-paper") && prefs.state.value.communityId == null }
        } finally {
            prefs.setCommunity(null)
            themes.delete("sample-paper")
            prefs.setTheme(null)
        }
    }

    /** 灵境：舞台位置和遥测卡都在；遥测里能看到账本行数和模型。 */
    @Test
    fun j_stageShowsTelemetry() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_stage").performClick()
        waitTag("stage_slot")
        waitTag("stage_telemetry")
        waitText("mock-ui / m")
    }

    /** 对话区：助手回复按 Markdown 渲染（代码块带「复制代码」、表格），工具调用折成一组、点开能看到每一行。 */
    @Test
    fun k_markdownAndToolGroup() {
        ensureOnboarded()
        // 新开会话：工具行就是这一条 ask_user，不会点到前面用例攒下的大块工具结果
        rule.onNodeWithTag("chat_new_session").performClick()
        llm.tool("k1", "ask_user", JSONObject().put("question", "选哪个？").put("options", JSONArray().put("左").put("右")))
        llm.text("看代码：\n```kotlin\nval x = 1\n```\n\n| 名 | 数 |\n|---|---|\n| a | 1 |\n\n**完成**")
        send("给我看看渲染")
        waitTag("ask_option_1")
        rule.onNodeWithTag("ask_option_1").performClick()
        waitTag("md_code_block")
        waitText("复制代码")
        waitTag("md_table")
        waitText("完成")
        // 「完成」是活回合流式出来的字：先等回合真正收尾（live_turn 消失），工具组换成落盘的那一组再点，免得点在要被替换掉的那一组上
        rule.waitUntil(30_000) { rule.onAllNodes(hasTestTag("live_turn")).fetchSemanticsNodes().isEmpty() }
        // 工具调用折成一组：默认折叠，点开出现逐行
        waitTag("tool_group")
        rule.onAllNodes(hasTestTag("tool_group_toggle")).onFirst().performClick()
        waitTag("tool_row")
        waitText("ask_user")
        // 「完整输出」：按帧号分页回读原文（§1.12 toolLogSlice）
        rule.onAllNodes(hasTestTag("tool_row")).onFirst().performClick()
        waitTag("tool_full_text")
        rule.onAllNodes(hasTestTag("tool_full_text")).onFirst().performClick()
        waitTag("tool_full_text_body")
        val fullTextRead = { rule.onAllNodes(hasText("共 ", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
        // 读完（标题出「共 N 字」）或读失败（弹层自己显示错误）都会落定，不会一直停在「读取中」
        try {
            rule.waitUntil(30_000) { fullTextRead() || exists("tool_full_text_error") }
        } catch (e: Throwable) {
            throw AssertionError("「完整输出」既没读完也没报错：正文「${textOf("tool_full_text_body")?.take(80)}」", e)
        }
        assertTrue("「完整输出」读失败：${unmergedText("tool_full_text_error")}", !exists("tool_full_text_error"))
        try {
            rule.waitUntil(5_000) { fullTextRead() }
        } catch (e: Throwable) {
            throw AssertionError("「完整输出」一直没读出来：正文「${textOf("tool_full_text_body")?.take(80)}」，对话页错误「${textOf("chat_error")}」", e)
        }
        rule.onNodeWithText("关闭").performClick()
        // 助手消息的「⋯」菜单：复制全文后出现短提示
        rule.onAllNodes(hasTestTag("msg_more")).onFirst().performScrollTo().performClick()
        waitTag("msg_copy")
        rule.onNodeWithTag("msg_copy").performClick()
        waitText("已复制全文")
    }

    /**
     * 排队发送（PARITY-PLAN 拍板 2）：生成中明确点「排队」才进队列；上一轮 Completed 自动发队首；
     * 用户自己停下（Cancelled）不自动发，队列扣住并给「发送队首」。
     */
    @Test
    fun l_queueSendOnlyAfterCompleted() {
        ensureOnboarded()
        // 新开一个会话：不受前面用例留下的历史和状态影响
        rule.onNodeWithTag("chat_new_session").performClick()
        // 正常结束 → 自动发队首
        llm.text("慢慢讲".repeat(30), chunks = 30, delayMs = 100)
        llm.text("队列里的那条收到了")
        send("先讲个长的")
        waitTag("chat_stop")
        rule.onNodeWithTag("chat_input").performTextInput("排队的问题")
        rule.onNodeWithTag("chat_queue").performClick()
        waitTag("chat_queue_strip")
        waitText("队列里的那条收到了", 60_000)
        rule.waitUntil(15_000) { !exists("chat_queue_strip") }
        // 自动发出的那一轮看到回复文字时可能还在收尾：等它真正结束再发下一句，否则下一句按设计是插话
        waitTurnEnded()

        // 用户自己停下 → 不自动发，扣住
        llm.text("又一个很长的回答".repeat(30), chunks = 40, delayMs = 150)
        send("再讲个长的")
        waitTagOrExplain("chat_stop")
        rule.onNodeWithTag("chat_input").performTextInput("不该自动发出去")
        rule.onNodeWithTag("chat_queue").performClick()
        waitTag("chat_queue_strip")
        rule.onNodeWithTag("chat_stop").performClick()
        waitTag("chat_queue_send_head")
        waitText("上一轮没有正常结束")
        assertTrue("被扣住的队列不应自动发出", llm.bodies.none { it.contains("不该自动发出去") })
        rule.onNodeWithTag("chat_queue_clear").performClick()
        rule.waitUntil(15_000) { !exists("chat_queue_strip") }
    }

    /** 设置首页分组，各二级页能进能回：灵魂机制（自主开关、续接）、灵魂方舟、关于与诊断。 */
    @Test
    fun m_settingsSubPages() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_settings").performClick()
        listOf("open_soul" to "autonomy_switch", "open_ark" to "export_button", "open_about" to "about_page").forEach { (entry, inside) ->
            waitTag(entry)
            rule.onNodeWithTag(entry).performScrollTo().performClick()
            waitTag(inside)
            rule.onNodeWithTag("sub_back").performClick()
            waitTag("open_appearance")
        }
        rule.onNodeWithTag("open_soul").performScrollTo().performClick()
        waitTag("soul_page")
        waitText("既视感续接")
    }

    /** 焦点胶囊在回合进行中出现；归档会话能打开、只读、一键恢复；检查器的遥测页能打开。 */
    @Test
    fun o_focusCapsuleArchivedReadOnlyInspector() {
        ensureOnboarded()
        rule.onNodeWithTag("chat_new_session").performClick()
        llm.text("慢一点的回答".repeat(20), chunks = 20, delayMs = 100)
        send("这个会话等会儿归档")
        waitTag("focus_capsule")
        rule.waitUntil(30_000) { !exists("chat_stop") }
        // 归档当前会话，再从抽屉的归档区打开它
        rule.onNodeWithTag("chat_manage").performClick()
        waitTag("chat_archive")
        rule.onNodeWithTag("chat_archive").performClick()
        rule.onNodeWithTag("chat_drawer").performClick()
        waitTag("drawer_archived")
        rule.onNodeWithTag("drawer_archived").performClick()
        val row = SemanticsMatcher("session_row_*") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("session_row_") == true }
        rule.waitUntilAtLeastOneExists(row, 15_000)
        rule.onAllNodes(row).onFirst().performClick()
        waitTag("archived_banner")
        waitTag("archived_readonly")
        assertTrue("归档会话不该有输入框", !exists("chat_input"))
        rule.onNodeWithTag("archived_restore").performClick()
        rule.waitUntil(15_000) { !exists("archived_banner") }
        waitTag("chat_input")
        // 检查器：遥测页
        rule.onNodeWithTag("chat_inspector").performClick()
        waitTag("inspector")
        rule.onNodeWithTag("inspector_telemetry").performClick()
        waitText("前缀缓存遥测")
    }

    /** 会话抽屉：长按置顶、加星标、重命名（只存本地），顶栏标题跟着变；用完清掉本地记录。 */
    @Test
    fun q_sessionPinStarRename() {
        ensureOnboarded()
        val store = dev.agentsoul.mobile.ui.chat.SessionPrefs.get(app)
        rule.onNodeWithTag("chat_new_session").performClick()
        rule.onNodeWithTag("chat_drawer").performClick()
        waitTag("session_drawer")
        val row = SemanticsMatcher("session_row_*") { it.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("session_row_") == true }
        rule.waitUntilAtLeastOneExists(row, 15_000)
        val sid = rule.onAllNodes(row).fetchSemanticsNodes().first().config[SemanticsProperties.TestTag].removePrefix("session_row_")
        try {
            rule.onNodeWithTag("session_row_$sid").performTouchInput { longClick() }
            waitTag("session_pin")
            rule.onNodeWithTag("session_pin").performClick()
            waitText("置顶会话")
            rule.onNodeWithTag("session_row_$sid").performTouchInput { longClick() }
            waitTag("session_star")
            rule.onNodeWithTag("session_star").performClick()
            waitTag("session_star_$sid")
            rule.onNodeWithTag("session_row_$sid").performTouchInput { longClick() }
            waitTag("session_rename")
            rule.onNodeWithTag("session_rename").performClick()
            waitTag("rename_field")
            rule.onNodeWithTag("rename_field").performTextReplacement("手机上的新名字")
            rule.onNodeWithTag("rename_save").performClick()
            waitText("手机上的新名字")
            assertTrue("置顶、星标、改名只存本地", store.state.value.let { sid in it.pinned && sid in it.starred && it.titles[sid] == "手机上的新名字" })
        } finally {
            store.forget(sid)
        }
    }

    /**
     * 交叉审查 H1：会话 A 还在生成时切到新会话 B，B 里不能出现 A 的流式内容和「停止」，
     * 在 B 里发送必须是 B 的新回合（请求里没有 A 的历史），不能插话进 A。
     */
    @Test
    fun s_switchSessionWhileRunningStartsNewTurnInB() {
        ensureOnboarded()
        rule.onNodeWithTag("chat_new_session").performClick()
        llm.text("A 还在慢慢讲".repeat(30), chunks = 40, delayMs = 150)
        llm.text("B 回复了")
        send("先在 A 讲个长的")
        waitTag("chat_stop")
        waitTag("live_turn")
        // 生成中切到新会话 B
        rule.onNodeWithTag("chat_new_session").performClick()
        rule.waitUntil(15_000) { !exists("chat_stop") && !exists("live_turn") }
        send("B 的新消息")
        waitText("B 回复了", 30_000)
        assertTrue(
            "B 里发送应该是 B 的新回合，请求里不该带 A 的历史",
            llm.bodies.any { it.contains("B 的新消息") && !it.contains("先在 A 讲个长的") },
        )
        assertTrue("B 里的消息不该是插话", rule.onAllNodes(hasText("实时插话", substring = true)).fetchSemanticsNodes().isEmpty())
    }

    /**
     * 对话页伴随灵境（D17）：默认收起的一条在；展开 / 收起会记住；点「全屏」弹出完整舞台（stage_slot），
     * 关掉弹层后伴随条还在；「外观」里关掉开关，对话页就不显示。用完把偏好还原。
     */
    @Test
    fun z_chatCompanionStageExpandFullscreen() {
        ensureOnboarded()
        val prefs = dev.agentsoul.mobile.ui.stage.StagePrefs.get(app)
        val wasExpanded = prefs.state.value.companionExpanded
        try {
            prefs.setCompanionInChat(true)
            prefs.setCompanionExpanded(false)
            rule.onNodeWithTag("tab_chat").performClick()
            waitTag("companion_stage")
            waitTag("companion_mood")
            assertTrue("默认是收起的一行", !exists("companion_expanded"))

            // 展开成小舞台，偏好记住；再点收起
            rule.onNodeWithTag("companion_toggle").performClick()
            waitTag("companion_expanded")
            rule.waitUntil(5_000) { prefs.state.value.companionExpanded }
            rule.onNodeWithTag("companion_toggle").performClick()
            rule.waitUntil(5_000) { !exists("companion_expanded") && !prefs.state.value.companionExpanded }

            // 全屏：底部弹层里是完整的灵境舞台；关掉弹层后伴随条还在
            rule.onNodeWithTag("companion_fullscreen").performClick()
            waitTag("companion_sheet")
            waitTag("stage_slot")
            rule.onNodeWithTag("companion_sheet_close").performClick()
            rule.waitUntil(15_000) { !exists("stage_slot") && !exists("companion_sheet") }
            waitTag("companion_stage")
            assertTrue("关掉全屏后伴随条的按钮还在", exists("companion_fullscreen"))

            // 外观里关掉「对话页显示伴随灵境」：回到对话页就没有这一条
            rule.onNodeWithTag("tab_settings").performClick()
            waitTag("open_appearance")
            rule.onNodeWithTag("open_appearance").performScrollTo().performClick()
            waitTag("appearance_companion")
            rule.onNodeWithTag("appearance_companion").performScrollTo().performClick()
            rule.waitUntil(5_000) { !prefs.state.value.companionInChat }
            rule.onNodeWithTag("sub_back").performClick()
            rule.onNodeWithTag("tab_chat").performClick()
            waitTag("chat_title")
            assertTrue("开关关掉后对话页不显示伴随条", !exists("companion_stage"))
        } finally {
            prefs.setCompanionInChat(true)
            prefs.setCompanionExpanded(wasExpanded)
        }
    }

    /** 记忆 → 体征（VitalsView）；灵魂机制里的换气设置能保存（§1.12）。用完恢复默认。 */
    @Test
    fun r_vitalsAndHuanqiSettings() {
        ensureOnboarded()
        openMemory("tab_vital")
        waitTag("vitals_page")
        waitTag("vitals_huanqi")
        waitText("过程熔断")
        try {
            rule.onNodeWithTag("tab_settings").performClick()
            waitTag("open_soul")
            rule.onNodeWithTag("open_soul").performScrollTo().performClick()
            waitTag("huanqi_card")
            rule.onNodeWithTag("huanqi_guard").performScrollTo().performClick()
            rule.onNodeWithTag("huanqi_save").performScrollTo().performClick()
            waitText("换气设置已保存")
            assertTrue("过程熔断应已关闭", runBlocking { !app.engineHolder.engine().huanqiSettings().processGuard })
            // 主动想起：开关点了就存，不动换气卡里的其他项
            rule.onNodeWithTag("recall_switch").performScrollTo().performClick()
            waitText("主动想起已关闭")
            runBlocking { app.engineHolder.engine().huanqiSettings() }.let { h ->
                assertTrue("主动想起应已关闭", !h.recallEnabled)
                assertTrue("关主动想起不应改回过程熔断", !h.processGuard)
            }
            // 越界：上下文上限 100 < 2000，整包拒绝并点名字段
            rule.onNodeWithTag("huanqi_max").performScrollTo().performTextReplacement("100")
            rule.onNodeWithTag("huanqi_save").performScrollTo().performClick()
            waitTag("huanqi_field_error")
        } finally {
            runBlocking { app.engineHolder.engine().setHuanqiSettings(dev.agentsoul.mobile.ui.settings.HUANQI_DEFAULTS) }
        }
    }
    /**
     * 连接电脑（UI-CONTRACT §1.13）：模拟电脑端跑在 127.0.0.1（debug 构建收回环地址）。
     * 码错 → 配对成功（已配对、明文提示）→ 抽屉里出现「电脑上的灵魂」→ 读最近消息 → 发一条 →
     * 电脑端撤销这台手机 → 再发报「取消了配对」→ 设置页显示凭证失效 → 取消配对。
     */
    @Test
    fun t_desktopLinkPairReadSendRevoke() {
        ensureOnboarded()
        val desk = UiMockDesktop()
        try {
            rule.onNodeWithTag("tab_settings").performClick()
            waitTag("open_desktop")
            rule.onNodeWithTag("open_desktop").performScrollTo().performClick()
            waitTag("desktop_link_page")
            rule.onNodeWithTag("desktop_address").performTextReplacement(desk.address)
            // 码不对
            rule.onNodeWithTag("desktop_code").performTextReplacement("000000")
            rule.onNodeWithTag("desktop_pair").performClick()
            waitTag("desktop_error")
            waitText("配对失败")
            // 码对了
            rule.onNodeWithTag("desktop_code").performTextReplacement(desk.code)
            rule.onNodeWithTag("desktop_pair").performClick()
            rule.waitUntil(15_000) { textOf("desktop_link_status")?.contains("已配对") == true }
            waitTag("desktop_plaintext")
            assertTrue("凭证不能出现在界面上", rule.onAllNodes(hasText(desk.token, substring = true), useUnmergedTree = true).fetchSemanticsNodes().isEmpty())

            // 对话页 → 抽屉 → 电脑上的灵魂
            rule.onNodeWithTag("sub_back").performClick()
            rule.onNodeWithTag("tab_chat").performClick()
            rule.onNodeWithTag("chat_drawer").performClick()
            waitTag("drawer_desktop")
            rule.onNodeWithTag("drawer_desktop").performClick()
            waitTag("desktop_chat_banner")
            waitText("好，我在电脑上陪你写。")
            rule.onNodeWithTag("desktop_chat_input").performTextInput("手机发来的一句")
            rule.onNodeWithTag("desktop_chat_send").performClick()
            waitText("电脑上的灵魂收到了：手机发来的一句")
            assertTrue("电脑端收到了这条", desk.sent.contains("手机发来的一句"))

            // 电脑端撤销了这台手机：再发报「取消了配对」，原文还回输入框
            desk.revoked = true
            rule.onNodeWithTag("desktop_chat_input").performTextInput("撤销后再发")
            rule.onNodeWithTag("desktop_chat_send").performClick()
            waitTag("desktop_chat_error")
            waitText("取消了这台手机的配对")
            rule.waitUntil(15_000) { inputOf("desktop_chat_input") == "撤销后再发" }
            // 先在引擎这一层确认：收到 401 后本地状态已经记成「要重配」（分清是核心层还是界面没刷新）
            val st = runBlocking { app.engineHolder.engine().linkStatus() }
            assertTrue("引擎没把状态记成要重配：paired=${st.paired} needsRepair=${st.needsRepair} lastError=${st.lastError}", st.needsRepair)

            // 设置页：凭证失效，取消配对
            rule.onNodeWithTag("sub_back").performClick()
            rule.onNodeWithTag("tab_settings").performClick()
            waitTag("open_desktop")
            rule.onNodeWithTag("open_desktop").performScrollTo().performClick()
            // 确认真的进了「连接电脑」页（入口可能被短提示挡住，没进去就再点一次）
            if (runCatching { waitTag("desktop_link_page", 5_000) }.isFailure) {
                rule.onNodeWithTag("open_desktop").performScrollTo().performClick()
                waitTag("desktop_link_page")
            }
            try {
                rule.waitUntil(15_000) { textOf("desktop_link_status")?.contains("凭证失效") == true }
            } catch (e: Throwable) {
                throw AssertionError("设置页状态没变成凭证失效，现在是「${textOf("desktop_link_status")}」，错误「${textOf("desktop_error")}」，页面在不在：${exists("desktop_link_page")}", e)
            }
        } finally {
            runCatching { runBlocking { app.engineHolder.engine().linkUnpair() } }
            desk.close()
        }
    }

    /**
     * 反馈（UI-CONTRACT §1.14）：正文里混进一个假 key（带 test/FAKE/EXAMPLE 字样），生成预览后：
     * 预览里看不到它、拦下凭据 ≥ 1、隐私门禁已核验、能打开提交页。不真的打开浏览器。
     */
    @Test
    fun u_feedbackRedactedPreview() {
        ensureOnboarded()
        val fakeKey = "sk-test-FAKE-" + "0123456789abcdef" + "EXAMPLE"
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("open_feedback")
        rule.onNodeWithTag("open_feedback").performScrollTo().performClick()
        waitTag("feedback_page")
        rule.onNodeWithTag("feedback_kind_BUG").performClick()
        rule.onNodeWithTag("feedback_title").performTextInput("对话页偶尔卡住")
        rule.onNodeWithTag("feedback_body").performTextInput("复现：发一句话就卡。我的配置里有 $fakeKey 这一行。")
        rule.onNodeWithTag("feedback_preview").performClick()
        waitTag("feedback_preview_card")
        rule.waitUntil(15_000) { textOf("feedback_preview_title")?.startsWith("[Bug]") == true }
        assertTrue("预览里不能出现假 key", textOf("feedback_preview_body")?.contains(fakeKey) == false)
        val counts = rule.onAllNodes(hasText("拦下凭据", substring = true), useUnmergedTree = true).fetchSemanticsNodes()
            .firstOrNull()?.config?.getOrNull(SemanticsProperties.Text)?.joinToString { it.text }
        assertTrue("应该拦下至少 1 处凭据：$counts", counts != null && !counts.contains("拦下凭据 0 处"))
        waitText("隐私门禁已核验")
        waitTag("feedback_open")
    }
    /**
     * 记忆同步（UI-CONTRACT §1.15）：页首写清「两边各是一个灵魂」；默认关闭；没连电脑时「先预览」是灰的、
     * 给「去连接电脑」；没有预览时「确认同步」永远是灰的（账本只追加，必须先看预览再确认）。
     */
    @Test
    fun v_memorySyncRequiresPreviewAndLink() {
        ensureOnboarded()
        runBlocking { runCatching { app.engineHolder.engine().linkUnpair() } }
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("open_memsync")
        rule.onNodeWithTag("open_memsync").performScrollTo().performClick()
        waitTag("memsync_page")
        waitText("两边各是一个灵魂")
        rule.waitUntil(15_000) { rule.onAllNodes(hasTestTag("memsync_mode_OFF")).fetchSemanticsNodes().isNotEmpty() }
        assertTrue("默认关闭", runBlocking { app.engineHolder.engine().memorySyncStatus().mode == dev.agentsoul.mobile.core.MemorySyncMode.OFF })
        waitTag("memsync_open_link")
        rule.onNodeWithTag("memsync_preview").assertIsNotEnabled()
        rule.onNodeWithTag("memsync_run").assertIsNotEnabled()
        try {
            // 选了方向，没连电脑也照样不能预览、不能同步
            rule.onNodeWithTag("memsync_mode_PULL").performClick()
            rule.waitUntil(15_000) { runBlocking { app.engineHolder.engine().memorySyncStatus().mode == dev.agentsoul.mobile.core.MemorySyncMode.PULL } }
            rule.onNodeWithTag("memsync_preview").assertIsNotEnabled()
            rule.onNodeWithTag("memsync_run").assertIsNotEnabled()
        } finally {
            runBlocking { runCatching { app.engineHolder.engine().setMemorySyncMode(dev.agentsoul.mobile.core.MemorySyncMode.OFF) } }
        }
    }

    /**
     * 记忆同步端到端（UI-CONTRACT §1.15，协议 agent-soul-memsync/v1）。模拟电脑端照协议出页、收页、重算 hash：
     * ① 两端默认都关：手机是 OFF；电脑端 accept=off 时预览报「电脑端没开」或没有要走的方向，什么都没写。
     * ② 电脑端打开双向：先预览（条数、样例、跳过原因），这时手机账本和电脑都没写；确认后，电脑的事实、得进了手机账本，
     *    标「来自 测试电脑（电脑端第 N 行）」；主导、带密钥、场景不在白名单的没进；手机自己写的事实推到了电脑，两端 hash 一致；
     *    从电脑拉进来的不回传。
     * ③ 电脑重装（实例 ID 和账本首行都变了）：报「电脑那边变了」，什么都没写 → 从头对一遍 → 只拉进新的那条，同样内容不重复。
     */
    @Test
    fun w_memorySyncEndToEndWithMockDesktop() {
        ensureOnboarded()
        val desk = UiMockDesktop()
        val mine = "手机上记下的事实：周五要去体检（${desk.tag}）"
        val engine = { runBlocking { app.engineHolder.engine() } }
        fun mode() = runBlocking { engine().memorySyncStatus().mode }
        try {
            runBlocking { assertEquals("手机端默认关闭", dev.agentsoul.mobile.core.MemorySyncMode.OFF, engine().memorySyncStatus().mode) }
            pairMemSyncMock(desk)
            // 手机本机写一条事实（要推给电脑的）
            appendLocalFact(mine)

            openMemSync()
            assertTrue("模式是关时不能预览", !enabled("memsync_preview"))
            assertTrue("没预览不能确认", !enabled("memsync_run"))

            // ① 电脑端默认 off
            rule.onNodeWithTag("memsync_mode_BOTH").performScrollTo().performClick()
            rule.waitUntil(15_000) { mode() == dev.agentsoul.mobile.core.MemorySyncMode.BOTH }
            rule.waitUntil(15_000) { enabled("memsync_preview") }
            rule.onNodeWithTag("memsync_preview").performScrollTo().performClick()
            rule.waitUntil(30_000) { exists("memsync_error") || exists("memsync_preview_card") }
            if (exists("memsync_error")) {
                assertTrue("应提示电脑端没开：${textOf("memsync_error")}", textOf("memsync_error")?.contains("电脑端没开") == true)
                rule.onNodeWithText("知道了").performClick()
                rule.waitUntil(15_000) { !exists("memsync_error") }
            } else {
                waitText("电脑端允许：关闭")
                assertTrue("电脑端一个方向都没允许时不能确认", !enabled("memsync_run"))
            }
            assertTrue("电脑端关着时不能发出任何东西：${desk.memCalls}", desk.memCalls.none { it.startsWith("POST") })
            assertTrue("电脑端关着时手机账本不能有同步进来的行", importedFrom(desk).isEmpty())

            // ② 电脑端打开双向：先预览，什么都不写
            desk.memAccept = "both"
            rule.onNodeWithTag("memsync_preview").performScrollTo().performClick()
            waitTag("memsync_preview_card", 30_000)
            waitText("电脑端允许：双向")
            waitText("电脑 → 手机：能拉进 2 条")
            waitText("不在同步范围的 2 条")
            waitText("里面像有密钥") // 电脑那边带密钥的第 4 行：只报跳过，不发原文
            waitText("手机 → 电脑：能发出")
            assertTrue("预览不能发出任何东西：${desk.memCalls}", desk.memCalls.none { it.startsWith("POST") })
            assertTrue("预览不能写手机账本", importedFrom(desk).isEmpty())

            // 确认同步
            rule.onNodeWithTag("memsync_run").performScrollTo().assertIsEnabled().performClick()
            waitTag("memsync_report", 30_000)
            waitText("这次拉进 2 条")
            val got = importedFrom(desk)
            assertEquals("拉进来的应是电脑的第 1、3 行", setOf(desk.memRows[0].text, desk.memRows[2].text), got.map { it.text }.toSet())
            assertEquals("电脑端原始行号", setOf("1", "3"), got.mapNotNull { it.legacyLine?.toString() }.toSet())
            got.forEach { assertEquals("来源标记", "来自 ${desk.memLabel}", it.origin) }
            val phoneId = runBlocking { engine().memorySyncStatus().instanceId }
            assertTrue("手机自己写的事实应推到电脑：${desk.memReceived}", desk.memReceived.any { it.text == mine && it.type == "fact" && it.kind == "mobile" })
            assertTrue("推来的都是这台手机的实例", desk.memReceived.all { it.instanceId == phoneId })
            assertTrue("两端 canonical / hash 应一致，对不上的行：${desk.memHashMismatch}", desk.memHashMismatch.isEmpty())
            assertTrue("从电脑拉进来的不能再推回去", desk.memReceived.none { r -> desk.memRows.any { it.text == r.text } })

            // ③ 只拉；电脑重装了
            rule.onNodeWithTag("memsync_mode_PULL").performScrollTo().performClick()
            rule.waitUntil(15_000) { mode() == dev.agentsoul.mobile.core.MemorySyncMode.PULL }
            val before = importedFrom(desk).size
            desk.reinstall()
            expectOriginChangedThenReset { assertEquals("电脑变了时什么都不能写", before, importedFrom(desk).size) }
            previewAndConfirm()
            waitText("这次拉进 1 条")
            waitText("内容和已有的一样")
            val after = importedFrom(desk)
            assertEquals("从头对一遍只多出新的那一条", before + 1, after.size)
            assertEquals("同样内容只留一条", 1, after.count { it.text == desk.memRows[2].text })
            assertTrue("重装后电脑的新第一条应拉进来", after.any { it.text == desk.memRows[0].text && it.origin == "来自 ${desk.memLabel}" })

            // 账本页上看得到来源标记
            rule.onNodeWithTag("sub_back").performClick()
            openMemory("tab_ledger")
            // 账本页在写入表单下面多了统计卡，横屏时那一行在屏幕外，懒加载列表不组合它：先滚过去（列表还没加载出来就重试）
            val mark = "来自 ${desk.memLabel}（电脑端第 1 行）"
            rule.waitUntil(15_000) {
                runCatching { rule.onNodeWithTag("ledger_list").performScrollToNode(hasText(mark, substring = true)) }.isSuccess
            }
            waitText(mark)
            waitText(desk.memRows[0].text)
        } finally {
            closeMemSyncMock(desk)
        }
    }

    /**
     * 记忆同步：电脑从备份还原（实例 ID 不变、账本换了）。按协议修订，导入来源带纪元
     * （sync:<实例 ID>#<首行指纹前 12 位>），去重按 (来源, 行号)，跨纪元的真重复交给 DUP_CONTENT，
     * 墨:<k> 只在同一纪元内改写。预期：报「电脑那边变了」，什么都没写；点「从头对一遍」之后——
     * 行号相同、内容不同的行能拉进来；内容完全一样的走 DUP_CONTENT；新纪元里的 墨:1 不会指到旧纪元的行。
     */
    @Test
    fun x_memorySyncSameInstanceReplacedLedger() {
        ensureOnboarded()
        // 实例 ID 和用例 w 的不同（全字母的十六进制），两个用例的来源互不相干
        val desk = UiMockDesktop(instanceId = "abcd".repeat(8))
        val tag = desk.tag
        val oldRows = listOf(
            UiMockDesktop.MemRow(1, "2026-12-08T09:00:00+08:00", "fact", "旧账本：每周一上午开晨会（$tag）"),
            UiMockDesktop.MemRow(2, "2026-12-08T09:05:00+08:00", "fact", "旧账本：周报发到群里（$tag）"),
            UiMockDesktop.MemRow(3, "2026-12-08T09:10:00+08:00", "gain", "旧账本的得：晨会缩短到十五分钟（$tag）", ref = "墨:1"),
        )
        val newRows = listOf(
            // 行号相同、内容不同
            UiMockDesktop.MemRow(1, "2026-12-09T09:00:00+08:00", "fact", "新账本：每周二下午开例会（$tag）"),
            // 内容和旧账本第 2 行完全一样
            oldRows[1],
            // 行号相同、内容不同，引用新账本的第 1 行
            UiMockDesktop.MemRow(3, "2026-12-09T09:10:00+08:00", "gain", "新账本的得：例会挪到了下午（$tag）", ref = "墨:1"),
        )
        desk.replaceLedger(oldRows)
        desk.memAccept = "pull"
        val engine = { runBlocking { app.engineHolder.engine() } }
        try {
            pairMemSyncMock(desk)
            runBlocking { engine().setMemorySyncMode(dev.agentsoul.mobile.core.MemorySyncMode.PULL) }
            openMemSync()

            // 旧账本先同步一遍
            previewAndConfirm()
            waitText("这次拉进 3 条")
            val a = importedFrom(desk)
            assertEquals("旧账本三行都该拉进来：${a.map { it.text }}", oldRows.map { it.text }.toSet(), a.map { it.text }.toSet())
            val oldRow1Local = a.first { it.text == oldRows[0].text }.rowId

            // 电脑从备份还原：实例 ID 不变，账本换了
            desk.replaceLedger(newRows)
            expectOriginChangedThenReset { assertEquals("电脑变了时什么都不能写", 3, importedFrom(desk).size) }
            previewAndConfirm()
            waitText("这次拉进 2 条")
            waitText("内容和已有的一样")
            val b = importedFrom(desk)
            assertEquals("行号相同、内容不同的两行应拉进来：${b.map { it.text }}", 5, b.size)
            assertEquals(1, b.count { it.text == newRows[0].text })
            assertEquals(1, b.count { it.text == newRows[2].text })
            assertEquals("内容完全一样的只留一条（DUP_CONTENT）", 1, b.count { it.text == oldRows[1].text })
            assertEquals("新纪元的原始行号", setOf("1", "3"), b.filter { it.text == newRows[0].text || it.text == newRows[2].text }.mapNotNull { it.legacyLine?.toString() }.toSet())
            val newRow1Local = b.first { it.text == newRows[0].text }.rowId
            val ref = b.first { it.text == newRows[2].text }.ledgerRef
            assertTrue("新纪元的 墨:1 不能指到旧纪元的行（墨:$oldRow1Local）：$ref", ref != "墨:$oldRow1Local")
            assertTrue("新纪元的 墨:1 要么改写成新纪元第 1 行（墨:$newRow1Local），要么为空：$ref", ref == null || ref == "墨:$newRow1Local")
        } finally {
            closeMemSyncMock(desk)
        }
    }

    /**
     * 记忆同步：推送时电脑认为这台手机的账本换了（契约 0ad51ce：手机端报 MEMSYNC_DESKTOP_EPOCH）。
     * 弹「电脑认为这台手机变了」，提示到电脑上重置这台手机的同步纪元，**不给**「从头对一遍」；电脑没收到新内容。
     * 电脑上重置纪元之后再同步，新内容推过去了，推过的旧内容不重复。
     */
    @Test
    fun y_memorySyncDesktopEpochNeedsDesktopReset() {
        ensureOnboarded()
        val desk = UiMockDesktop(instanceId = "bcde".repeat(8))
        val first = "手机上的第一条：周六去爬山（${desk.tag}）"
        val second = "手机上的第二条：爬山带上雨衣（${desk.tag}）"
        desk.memAccept = "push"
        try {
            pairMemSyncMock(desk)
            runBlocking { app.engineHolder.engine().setMemorySyncMode(dev.agentsoul.mobile.core.MemorySyncMode.PUSH) }
            appendLocalFact(first)
            openMemSync()
            previewAndConfirm()
            rule.waitUntil(15_000) { desk.memReceived.any { it.text == first } }
            val phoneId = runBlocking { app.engineHolder.engine().memorySyncStatus().instanceId }
            assertTrue("推送过以后手机应有实例 ID：$phoneId", phoneId.length == 32)

            // 电脑记下的这台手机的纪元对不上了；手机又写了一条
            desk.forgePhoneEpoch(phoneId)
            rule.onNodeWithTag("sub_back").performClick()
            appendLocalFact(second)
            openMemSync()
            rule.waitUntil(15_000) { enabled("memsync_preview") }
            rule.onNodeWithTag("memsync_preview").performScrollTo().performClick()
            waitTag("memsync_preview_card", 30_000) // 预览不发送，电脑那边的纪元要到真推时才知道
            rule.onNodeWithTag("memsync_run").performScrollTo().performClick()
            waitTag("memsync_error", 30_000)
            waitText("电脑认为这台手机变了")
            waitTag("memsync_desktop_epoch_hint")
            assertTrue("推送时电脑端拦下的，手机上的「从头对一遍」没用，不能给", !exists("memsync_reset_peer"))
            assertTrue("电脑不能收到第二条", desk.memReceived.none { it.text == second })
            rule.onNodeWithText("知道了").performClick()
            rule.waitUntil(15_000) { !exists("memsync_error") }

            // 用户在电脑上重置了这台手机的同步纪元
            desk.resetEpoch(phoneId)
            previewAndConfirm()
            waitText("发出 1 条")
            assertEquals("第二条推过去了", 1, desk.memReceived.count { it.text == second })
            assertEquals("第一条不重复", 1, desk.memReceived.count { it.text == first })
        } finally {
            closeMemSyncMock(desk)
        }
    }

    /** 记忆 → 账本，手机本机写一条事实，等写进去（输入框清空）。 */
    private fun appendLocalFact(text: String) {
        openMemory("tab_ledger")
        waitTag("ledger_type")
        rule.onNodeWithTag("ledger_type").performClick()
        waitTag("ledger_type_fact")
        rule.onNodeWithTag("ledger_type_fact").performClick()
        rule.onNodeWithTag("ledger_text").performTextInput(text)
        rule.onNodeWithTag("ledger_append").performClick()
        rule.waitUntil(15_000) { inputOf("ledger_text").isNullOrEmpty() }
    }

    /**
     * 配上模拟电脑，并让手机清掉记下的电脑记录（memorySyncResetPeer）。用例之间、同一台手机不清数据反复跑时，
     * 都不会因为上一次留下的电脑记录报「电脑那边变了」。
     */
    private fun pairMemSyncMock(desk: UiMockDesktop) = runBlocking {
        val e = app.engineHolder.engine()
        runCatching { e.linkUnpair() }
        e.memorySyncResetPeer()
        val s = DesktopLinkState.api.pair(LinkMode.LAN, desk.address, desk.code)
        DesktopLinkState.publish(s)
        assertTrue("没配上：$s", s is LinkStatus.Paired)
    }

    /** 收尾：模式改回关、取消配对、关掉模拟电脑。 */
    private fun closeMemSyncMock(desk: UiMockDesktop) {
        runBlocking {
            val e = app.engineHolder.engine()
            runCatching { e.setMemorySyncMode(dev.agentsoul.mobile.core.MemorySyncMode.OFF) }
            runCatching { e.linkUnpair() }
        }
        DesktopLinkState.publish(LinkStatus.Unpaired)
        desk.close()
    }

    /** 在同步页上：先预览，等预览出来，再确认同步，等结果出来。 */
    private fun previewAndConfirm() {
        rule.waitUntil(15_000) { enabled("memsync_preview") }
        rule.onNodeWithTag("memsync_preview").performScrollTo().performClick()
        waitTag("memsync_preview_card", 30_000)
        // 同一页上第二次预览时，上一次的预览卡还在，上面那句马上就过了；新预览算完以前「确认同步」是禁用的，等它可用
        rule.waitUntil(30_000) { enabled("memsync_run") }
        rule.onNodeWithTag("memsync_run").performScrollTo().assertIsEnabled().performClick()
        waitTag("memsync_report", 30_000)
    }

    /**
     * 电脑那边变了：预览（预览没发现的话，确认同步时也必须拦下）→ 弹「电脑那边变了」→ [checkNothingWritten] →
     * 点「从头对一遍」→ 等手机清掉电脑实例和拉取游标。
     */
    private fun expectOriginChangedThenReset(checkNothingWritten: () -> Unit) {
        rule.waitUntil(15_000) { enabled("memsync_preview") }
        rule.onNodeWithTag("memsync_preview").performScrollTo().performClick()
        rule.waitUntil(30_000) { exists("memsync_error") || exists("memsync_preview_card") }
        if (!exists("memsync_error")) {
            rule.onNodeWithTag("memsync_run").performScrollTo().performClick()
            waitTag("memsync_error", 30_000)
        }
        waitText("电脑那边变了")
        checkNothingWritten()
        rule.onNodeWithTag("memsync_reset_peer").performClick()
        rule.waitUntil(15_000) { !exists("memsync_error") }
        rule.waitUntil(15_000) {
            runBlocking { app.engineHolder.engine().memorySyncStatus().let { it.peerInstanceId == null && it.pullAfter == null } }
        }
    }

    /** 设置 → 记忆同步，等状态读出来（方向按钮可点）。 */
    private fun openMemSync() {
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("open_memsync")
        rule.onNodeWithTag("open_memsync").performScrollTo().performClick()
        waitTag("memsync_page")
        rule.waitUntil(15_000) { enabled("memsync_mode_OFF") }
    }

    /** 手机账本里从这台模拟电脑同步进来的行（引擎直接查，翻完整本；按电脑名和这台的记号筛，不混进以前跑的）。 */
    private fun importedFrom(desk: UiMockDesktop): List<dev.agentsoul.mobile.core.LedgerEntryView> = runBlocking {
        val e = app.engineHolder.engine()
        val out = ArrayList<dev.agentsoul.mobile.core.LedgerEntryView>()
        var after = 0uL
        while (true) {
            val page = e.ledgerPage(dev.agentsoul.mobile.core.LedgerQuery(after, 500u)).entries
            out += page.filter { it.imported && it.origin?.contains(desk.memLabel) == true && it.text.contains(desk.tag) }
            if (page.size < 500) break
            after = page.last().rowId
        }
        out
    }

    /** 有这个 tag、而且没被置灰。 */
    private fun enabled(tag: String): Boolean =
        rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().firstOrNull()?.config?.contains(SemanticsProperties.Disabled) == false

    /** 提示与语音：能进页面、改开关保存、再改回来。 */
    @Test
    fun p_notifySettingsSave() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("open_notify")
        rule.onNodeWithTag("open_notify").performScrollTo().performClick()
        waitTag("notify_page")
        waitTag("notify_enabled")
        rule.onNodeWithTag("notify_enabled").performClick()
        rule.onNodeWithTag("notify_save").performScrollTo().performClick()
        rule.waitUntil(15_000) { textOf("notify_notice")?.contains("已保存") == true }
        rule.onNodeWithTag("notify_enabled").performScrollTo().performClick()
        rule.onNodeWithTag("notify_save").performScrollTo().performClick()
        rule.waitUntil(15_000) { textOf("notify_notice")?.contains("已保存") == true && !exists("notify_field_error") }
    }

    /**
     * 逐模型能力（UI-CONTRACT §1.10）：打开图片识别保存；窗口填越界值被整包拒绝并点名到字段；恢复默认。
     * 回到对话发一句，肺活量微条出现。
     */
    @Test
    fun n_modelHarnessEditorAndLungBar() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_settings").performClick()
        waitTag("open_providers")
        rule.onNodeWithTag("open_providers").performScrollTo().performClick()
        waitTag("custom_item_mock-ui")
        rule.onNodeWithTag("custom_item_mock-ui").performScrollTo().performClick()
        waitTag("provider_model_cfg_m")
        rule.onNodeWithTag("provider_model_cfg_m").performScrollTo().performClick()
        waitTag("harness_editor_m")
        try {
            rule.onNodeWithTag("harness_vision").performScrollTo().performClick()
            rule.onNodeWithTag("harness_save").performScrollTo().performClick()
            rule.waitUntil(15_000) { textOf("providers_notice")?.contains("已保存") == true }
            // 越界：窗口 100 < 2048，整包拒绝，错误落在窗口那一项
            rule.onNodeWithTag("harness_window").performScrollTo().performTextReplacement("100")
            rule.onNodeWithTag("harness_save").performScrollTo().performClick()
            waitTag("harness_field_error")
            waitText("上下文窗口")
        } finally {
            runBlocking { app.engineHolder.engine().clearModelOverride("mock-ui", "m") }
        }
        rule.onNodeWithTag("sub_back").performClick()
        rule.onNodeWithTag("tab_chat").performClick()
        // 新开一个会话：帧数少，换气的结果才确定是「内容还少」（老会话里攒了前面用例的历史，结果不确定）
        rule.onNodeWithTag("chat_new_session").performClick()
        llm.text("水位来了")
        send("看看肺活量")
        waitText("水位来了")
        waitTag("lung_bar")
        // 回合收尾期间「换气」按设计是置灰的：等回合真正结束再点
        waitTurnEnded()
        // 换气（§1.11）：帧还少时不压缩，给「内容还少，不用换气」的短提示，不算错误
        rule.onNodeWithTag("lung_compact").performClick()
        waitText("内容还少，不用换气")
    }

    /**
     * U-24 检查点时间旅行（§1.19 A）：打书签 → 再说一轮 → 回溯到书签（两步确认）→ 对话里出分隔线、跳过的帧画灰 → 撤销。
     * U-20 白盒归因（§1.19 B）：检索刚才那句话，点「为什么命中」看到算式。
     * 新开会话做，不改任何持久设置。
     */
    @Test
    fun o_checkpointTimelineRewindAndEchoExplain() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_chat").performClick()
        rule.onNodeWithTag("chat_new_session").performClick()
        llm.text("回一")
        send("灯塔第一句")
        waitText("回一")
        waitTurnEnded()
        // 打书签
        rule.onNodeWithTag("lung_toggle").performClick()
        rule.onNodeWithTag("lung_timeline").performClick()
        waitTag("timeline_sheet")
        rule.onNodeWithTag("timeline_label").performTextInput("定稿前")
        rule.onNodeWithTag("timeline_bookmark").performClick()
        waitText("已打书签")
        rule.onNodeWithTag("timeline_close").performClick()
        rule.waitUntil(5_000) { !exists("timeline_sheet") }
        // 再说一轮
        llm.text("回二")
        send("灯塔第二句")
        waitText("回二")
        waitTurnEnded()
        // 回溯到书签：先预览，确认后执行
        rule.onNodeWithTag("lung_timeline").performClick()
        waitTag("timeline_sheet")
        val rewindBtn = SemanticsMatcher("回溯按钮") { n -> n.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("timeline_rewind_cp_") == true }
        rule.waitUntil(10_000) { rule.onAllNodes(rewindBtn).fetchSemanticsNodes().isNotEmpty() }
        rule.onAllNodes(rewindBtn).onFirst().performScrollTo().performClick()
        waitTag("rewind_confirm_ok")
        rule.onNodeWithTag("rewind_confirm_ok").performClick()
        waitTag("rewound_strip")
        waitTag("rewind_divider")
        val away = SemanticsMatcher("画灰的帧") { n -> n.config.getOrNull(SemanticsProperties.TestTag)?.startsWith("rewound_away_") == true }
        // 肺活量条展开着（FFI 20 多了「聚焦」）、底下又有撤销条，列表可见高度变小；画灰的帧在分隔线上方，
        // LazyColumn 只生成看得见的项：先收起肺活量条，再在列表里滚到画灰的那一项
        rule.onNodeWithTag("lung_toggle").performClick()
        rule.waitUntil(5_000) { !exists("lung_timeline") }
        rule.onNodeWithTag("chat_list").performScrollToNode(away)
        try {
            rule.waitUntil(10_000) { rule.onAllNodes(away, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty() }
        } catch (e: Throwable) {
            // 带上现场：分隔线写的「跳过 N 帧」是内核给的；N = 0 说明内核没给帧打 rewoundAway
            throw AssertionError(
                "等不到画灰的帧；分隔线「${unmergedText("rewind_divider")}」，撤销条「${unmergedText("rewound_strip")}」，" +
                    "第二句还在=${rule.onAllNodes(hasText("灯塔第二句", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()}",
                e,
            )
        }
        // 撤销：回到回溯前，撤销条消失
        rule.onNodeWithTag("rewind_undo").performClick()
        waitText("已撤销回溯")
        rule.waitUntil(10_000) { !exists("rewound_strip") }
        // 白盒归因：检索刚才那句话
        rule.onNodeWithTag("tab_memory").performClick()
        waitTag("tab_echo")
        rule.onNodeWithTag("tab_echo").performClick()
        waitTag("echo_query")
        rule.onNodeWithTag("echo_query").performTextReplacement("灯塔第一句")
        rule.onNodeWithTag("echo_search").performClick()
        waitTag("echo_why_0", 20_000)
        rule.onNodeWithTag("echo_why_0").performScrollTo().performClick()
        waitTag("echo_explain_0")
        // 命中卡整张可点，里面的文字在合并树里并进了卡片：算式那一行按未合并的树取
        val formula = rule.onAllNodes(hasTestTag("echo_formula_0"), useUnmergedTree = true).fetchSemanticsNodes().firstOrNull()?.config?.getOrNull(SemanticsProperties.Text)?.joinToString { it.text }
        assertTrue("算式里要有「词面」：$formula", formula?.contains("词面") == true)
    }

    /** FFI 20 §1.20 A 聚焦态：从肺活量条打开聚焦弹层，加一条便签再删掉（新会话，不改持久设置）。 */
    @Test
    fun p_focusSheetPinsNote() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_chat").performClick()
        rule.onNodeWithTag("chat_new_session").performClick()
        llm.text("好的")
        send("这一轮只改文档")
        waitText("好的")
        waitTurnEnded()
        rule.onNodeWithTag("lung_toggle").performClick()
        rule.onNodeWithTag("lung_focus").performClick()
        waitTag("focus_sheet")
        try {
            waitTag("focus_note_new")
        } catch (e: Throwable) {
            // 带上现场：还在「读取中…」= focusState 没返回；有 focus_error = 报错了；便签满了也不出输入框
            throw AssertionError(
                "等不到 focus_note_new；focus_error「${unmergedText("focus_error")}」，" +
                    "读取中=${rule.onAllNodes(hasText("读取中", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()}，" +
                    "便签计数在=${rule.onAllNodes(hasText("已用 ", substring = true), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()}，" +
                    "目标行在=${exists("focus_goal")}",
                e,
            )
        }
        rule.onNodeWithTag("focus_note_new").performScrollTo().performTextInput("别动 main 分支")
        rule.onNodeWithTag("focus_note_add").performScrollTo().performClick()
        waitTag("focus_note_0")
        waitText("别动 main 分支")
        rule.onNodeWithTag("focus_note_del_0").performScrollTo().performClick()
        rule.waitUntil(10_000) { !exists("focus_note_0") }
    }

    /** 等某个 tag 出现；等不到就把对话页上的错误、队列提示带进失败信息，方便看是哪里挡住了。 */
    private fun waitTagOrExplain(tag: String, ms: Long = 15_000) {
        try {
            waitTag(tag, ms)
        } catch (e: Throwable) {
            val sendDisabled = rule.onAllNodes(hasTestTag("chat_send"), useUnmergedTree = true).fetchSemanticsNodes().firstOrNull()
                ?.config?.contains(SemanticsProperties.Disabled)
            throw AssertionError(
                "等不到 $tag；对话页错误「${textOf("chat_error")}」，队列条「${textOf("chat_queue_strip")}」，输入框「${inputOf("chat_input")}」，" +
                    "发送按钮禁用=$sendDisabled，短提示在不在=${exists("toast")}「${textOf("toast")}」",
                e,
            )
        }
    }

    /** 等当前回合真正结束（「停止」按钮消失）。看到回复文字时回合可能还在收尾。 */
    private fun waitTurnEnded(ms: Long = 30_000) = rule.waitUntil(ms) { !exists("chat_stop") }

    private fun exists(tag: String) = rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    /** 输入框里现在的内容（不是标签文字）。 */
    private fun inputOf(tag: String): String? =
        rule.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().firstOrNull()?.config?.getOrNull(SemanticsProperties.EditableText)?.text

    /** 未合并树上某个 tag 下面所有文字（失败信息用）。 */
    private fun unmergedText(tag: String): String =
        rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().joinToString(" | ") { n ->
            (n.config.getOrNull(SemanticsProperties.Text)?.joinToString { it.text } ?: "") +
                n.children.joinToString(" ") { c -> c.config.getOrNull(SemanticsProperties.Text)?.joinToString { it.text } ?: "" }
        }

    /** Uses the local ScriptedSse fixture. No paired desktop or project data. */
    @Test
    fun previewAppearanceLayersRemainIndependent() {
        ensureOnboarded()
        val store = dev.agentsoul.mobile.ui.theme.ThemePrefs.get(app)
        val initial = store.state.value
        fun pick(tag: String) {
            waitTag(tag)
            rule.onNodeWithTag(tag).performScrollTo().performClick()
            rule.waitForIdle()
        }
        try {
            rule.onNodeWithTag("tab_settings").performClick()
            pick("open_appearance")
            waitTag("appearance_page")
            pick("preset_classic")
            rule.waitUntil(10_000) { store.state.value.uiPreset.id == "classic" }
            assertEquals(initial.themeId,store.state.value.themeId)
            // The top-level bar is deliberately absent on secondary screens.
            rule.onNodeWithTag("sub_back").performClick()
            waitTag("tab_settings")
            rule.onNodeWithTag("tab_settings").assertIsDisplayed()
            pick("open_appearance")
            waitTag("appearance_page")
            pick("wallpaper_abyssal-biolume")
            rule.waitUntil(10_000) { store.state.value.wallpaper?.slug=="abyssal-biolume" }
            assertEquals(initial.themeId,store.state.value.themeId)
            assertEquals(initial.motion,store.state.value.motion)
            pick("preset_tide-arc")
            rule.waitUntil(10_000) { store.state.value.uiPreset.id == "tide-arc" }
            assertEquals(initial.wallpapers[store.state.value.uiPreset],store.state.value.wallpaper)
            pick("preset_classic")
            rule.waitUntil(10_000) { store.state.value.wallpaper?.slug=="abyssal-biolume" }
            pick("wallpaper_auto")
            rule.waitUntil(10_000) { store.state.value.wallpaper == null }
            pick("preset_ion-star-tide")
            rule.waitUntil(10_000) { store.state.value.uiPreset.id == "ion-star-tide" }
            rule.onNodeWithTag("appearance_page").assertIsDisplayed()
        } finally {
            store.setPreset(dev.agentsoul.mobile.ui.theme.UiPreset.Classic)
            store.setWallpaper(initial.wallpapers[dev.agentsoul.mobile.ui.theme.UiPreset.Classic])
            store.setPreset(initial.uiPreset)
        }
    }

    @Test
    fun previewOneChatLocalWorkflow() {
        ensureOnboarded()
        rule.onNodeWithTag("tab_chat").performClick()
        waitTag("chat_drawer")
        rule.onNodeWithTag("chat_drawer").performClick()
        waitTag("open_onechat")
        rule.onNodeWithTag("open_onechat").performClick()
        waitTag("onechat_local")
        rule.onNodeWithText("新话题").performClick()
        waitTag("onechat_topic")
        rule.onNodeWithTag("onechat_topic").performTextReplacement("云海行程")
        rule.onNodeWithTag("onechat_draft").performTextReplacement("云海行程第三天住大理。")
        rule.onNodeWithTag("onechat_persistent").performClick()
        waitText("步数到顶")
        llm.text("行程已单独记下")
        rule.onNodeWithTag("onechat_send").assertIsEnabled().performClick()
        waitText("行程已单独记下", 35_000)
        rule.waitUntil(15_000) { exists("onechat_persistent") && exists("onechat_send") }
        assertEquals(1,llm.bodies.count{it.contains("云海行程第三天住大理")})
        rule.onNodeWithTag("onechat_draft").performTextReplacement("先别聊云海行程")
        waitText("请在上方明确选择")
        rule.onNodeWithTag("onechat_send").assertIsNotEnabled()
        rule.onNodeWithTag("onechat_draft").performTextReplacement("云海行程，住宿不要超过 200 元")
        waitText("发送到 · 云海行程")
        rule.onNodeWithTag("onechat_send").assertIsEnabled()
        assertTrue(llm.bodies.none{it.contains("先别聊")||it.contains("住宿不要超过")})
        rule.onNodeWithTag("onechat_back").performClick()
        waitTag("chat_input")
    }

    private fun textOf(tag: String): String? =
        rule.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().firstOrNull()?.config?.getOrNull(SemanticsProperties.Text)?.joinToString { it.text }
}
