package dev.agentsoul.mobile

import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ComposeTimeoutException
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.UiMockAcpAgent.Scripts
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.core.RemoteItemKind
import dev.agentsoul.mobile.ui.remote.RemoteEndpoint
import dev.agentsoul.mobile.ui.remote.RemoteSoulStore
import dev.agentsoul.mobile.ui.remote.RemoteTimeline
import kotlinx.coroutines.runBlocking
import org.json.JSONArray
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeFalse
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters
import java.util.concurrent.atomic.AtomicReference
import dev.agentsoul.mobile.UiMockAcpAgent.Companion as Fake

/**
 * 远程灵魂（UI-CONTRACT §1.18，FFI 18）的设备用例。电脑端是进程内的假 ACP agent（[UiMockAcpAgent]，127.0.0.1 随机端口，
 * debug 构建收回环地址、`source = none` 不带凭证）；本机灵魂的 LLM 是 [ScriptedSse]（用来证明远程模式下本机引擎没出回合）。
 *
 * - a 连接：设置 → 远程灵魂，填地址、选「不带」凭证、连接 → 已连上、局域网明文、电脑名；升级请求没有 Origin；握手声明 form / url 提问、不开 fs / terminal；断开。
 * - b 切换：`soul_mode_remote` → 远程对话页；会话抽屉列两页、新建会话（用握手给的默认目录）；切回本机。
 * - c 发一轮：思考、分段流式文字、工具卡、计划、用量；requestId 合规；重新载入后用户消息仍只有一条；配置项改模型。
 * - d / e / f 审批：有 reject_once 时「拒绝」= reject_once；没有时「拒绝并停下这一轮」= 先 session/cancel 再 cancelled；「允许一次」。
 * - g 表单提问：漏填必填项交不出去；填好后 content 符合 schema。
 * - h url 提问：主机名、完整网址；点同意后出二次确认；不打开浏览器，电脑端 elicitation/complete 收起。
 * - i 停止：session/cancel，cancelled 收尾。
 * - j 断线：审批卡收起、横幅「正在重连」、结果不明；重连后审批卡换新 id 重新出现、只有一张、cookie 带回、prompt 只收到一次。
 * - k 不降级：假 agent 关了以后发消息，提示没连上，本机灵魂不出回合，模式不自动切回。
 * - l 401：假 agent 要凭证，不带 → 提示要重新配对。
 *
 * 收尾（每个用例）：store.forget()（切回本机、清地址和当前会话）、断开远程、关假 agent，再把远程灵魂的持久设置恢复成用例前的样子；
 * 用例前引擎里没记别的远程地址时，用 remoteForget 清掉 remoteConnect 记进 config/link.json 的测试地址（不动配对）。
 */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class UiRemoteSoulTest {

    @get:Rule
    val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as AgentSoulApp
    private val store get() = RemoteSoulStore.get(app)
    private lateinit var llm: ScriptedSse
    private lateinit var agent: UiMockAcpAgent
    private var saved: Saved? = null

    /** 用例前的远程灵魂设置。 */
    private data class Saved(val remoteMode: Boolean, val endpoint: RemoteEndpoint?, val lastSessionId: String?, val paired: Boolean, val engineUrl: String?)

    @Before
    fun setUp() {
        // 同 UiFlowTest：先授予通知权限，免得系统弹窗挡住点按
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
        saved = snapshot()
        store.prefs.setRemoteMode(false)
        store.prefs.lastSessionId = null
        store.dismissError()
        agent = UiMockAcpAgent()
    }

    @After
    fun tearDown() {
        try {
            try { store.forget() } catch (ignored: Throwable) { }
            try { runBlocking { app.engineHolder.engine().remoteDisconnect() } } catch (ignored: Throwable) { }
            try { agent.close() } catch (ignored: Throwable) { }
            restore()
            store.dismissError()
        } finally {
            llm.close()
        }
    }

    // —— 用例 ——

    @Test
    fun a_connectPageShowsPlaintextAndDesktopName() {
        ensureOnboarded()
        store.prefs.endpoint = null
        openConnectPage()
        replaceText(T.URL, agent.url)
        // 「不带」凭证在「高级」里，只有 debug 构建有
        if (!exists(T.SOURCE_NONE)) click(T.ADVANCED)
        click(T.SOURCE_NONE)
        click(T.CONNECT)
        waitFor("连上假 agent", 20_000) { store.state.value.connected }
        waitFor("状态写成已连上") { hasTextUnder(T.STATUS, "已连上") }
        waitFor("保护等级写「局域网明文」") { hasTextUnder(T.PROTECTION, "局域网明文") }
        assertTrue("明文要提示只在信得过的网络里用", hasTextUnder(T.PLAINTEXT, "信得过"))
        waitFor("显示电脑名") { textOf(T.DESKTOP_NAME) == Fake.DESKTOP_TITLE }

        val up = agent.upgrades.first { it.status == 101 }
        assertEquals(Fake.PATH, up.path)
        assertNull("升级请求不能带 Origin：${up.headers}", up.header("origin"))
        assertNull("source = none 不该带凭证头：${up.headers}", up.header("authorization"))
        assertTrue("地址里不能有查询串：${up.query}", up.query.isEmpty())
        val init = agent.initializeParams()
        assertEquals("协议版本 1：$init", 1, init?.optInt("protocolVersion"))
        val caps = init?.optJSONObject("clientCapabilities")
        val el = caps?.optJSONObject("elicitation")
        assertTrue("握手要声明 form 提问：$caps", el != null && el.has("form") && !el.isNull("form"))
        assertTrue("握手要声明 url 提问：$caps", el != null && el.has("url") && !el.isNull("url"))
        val fs = caps?.optJSONObject("fs")
        assertFalse("不声明读写手机文件：$caps", fs?.optBoolean("readTextFile") == true || fs?.optBoolean("writeTextFile") == true)
        assertFalse("不声明终端：$caps", caps?.optBoolean("terminal") == true)

        click(T.DISCONNECT)
        waitFor("断开") { !store.state.value.connected }
        waitFor("状态不再是已连上") { !hasTextUnder(T.STATUS, "已连上") }
    }

    @Test
    fun b_switchModeListsTwoPagesAndCreatesSession() {
        ensureOnboarded()
        connectDirect()
        waitTag("chat_input")
        waitTag(T.MODE_SWITCH)
        chooseMode(remote = true)
        waitFor("远程模式下不再显示本机输入框") { !exists("chat_input") }

        openSessionsSheet()
        waitTag(T.session(0))
        waitTag(T.session(1))
        assertTrue("远程会话要标「来自 <电脑名>」", exists(hasText("来自 ${Fake.DESKTOP_TITLE}", substring = true)))
        // 第二页
        try { rule.onAllNodes(hasTestTag(T.SESSIONS), useUnmergedTree = true).onFirst().performScrollToNode(hasTestTag(T.SESSIONS_MORE)) } catch (ignored: Throwable) { }
        click(T.SESSIONS_MORE)
        waitFor("第二页会话") { exists(T.session(2)) }
        val lists = agent.received("session/list")
        assertTrue("第二页要带上一页给的游标：${lists.map { it.params }}", lists.any { it.params?.acpStr("cursor") == "page:${Fake.PAGE_SIZE}" })

        // 新建：不用填目录，引擎用握手给的默认目录
        val before = agent.received("session/new").size
        click(T.NEW_SESSION)
        waitFor("假 agent 收到 session/new（或者弹了目录对话框）") { agent.received("session/new").size > before || exists(T.CWD_DIALOG) }
        assertFalse("对方握手给了默认目录，不该再问目录：${diagnose()}", exists(T.CWD_DIALOG))
        assertEquals("新会话用握手给的默认目录", Fake.DEFAULT_CWD, agent.received("session/new").last().params?.acpStr("cwd"))
        val sid = agent.createdSessions.last()
        waitFor("新会话成了当前会话") { store.prefs.lastSessionId == sid }
        waitTag(T.INPUT)

        chooseMode(remote = false)
        waitFor("本机模式下不再显示远程对话页") { !exists(T.CHAT_PAGE) }
    }

    @Test
    fun c_turnStreamsThoughtToolPlanUsageAndDedupsUser() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.FULL)
        send(TURN_TEXT)
        waitTag(T.item("user"))
        waitFor("思考流出来") { exists(T.item("thought")) }
        waitFor("第一段文字流出来") { hasTextUnder(T.item("agent"), Fake.FULL_PART1) }
        waitTag(T.STOP)
        assertFalse("检查点之前不该已经有工具卡", exists(T.item("tool")))
        agent.release(Fake.CHECKPOINT_MID)
        waitFor("工具卡") { hasTextUnder(T.item("tool"), Fake.TOOL_TITLE) }
        waitFor("第二段文字") { hasTextUnder(T.item("agent"), Fake.FULL_PART2) }
        waitTag(T.PLAN)
        waitTag(T.USAGE)
        waitFor("回合 end_turn 收尾", 20_000) { timeline(sid).lastEnd?.stopReason == "end_turn" }
        waitGone(T.STOP)
        assertEquals("用户消息只能有一条", 1, countUser())

        val prompts = agent.prompts(sid)
        assertEquals("prompt 只发一次", 1, prompts.size)
        val rid = prompts[0].optJSONObject("_meta")?.acpStr(Fake.META_REQUEST_ID)
        assertTrue("prompt 要带 requestId（1..64 个字母、数字、-、_）：${prompts[0]}", rid != null && Regex("^[A-Za-z0-9_-]{1,64}$").matches(rid))

        // 重新载入：电脑端整份回放，用户消息第一片带同一个 requestId，引擎认作同一项。
        // 定时同步（§1.19 D）在回合收尾后已经补拉过，时间线里有了 seq，store.open 会走增量补拉、不再整份回放；
        // 这里要测的是整份回放，所以直接让引擎不带 afterSeq 载入（补拉还在做时引擎会等它做完，不报 REMOTE_BUSY）。
        val resets = timeline(sid).resets
        val served = agent.servedLoads.get()
        runBlocking { app.engineHolder.engine().remoteLoad(sid, null) }
        waitFor("假 agent 回放完", 20_000) { agent.servedLoads.get() > served }
        waitFor("引擎先清空再回放（onReset）", 20_000) { timeline(sid).resets > resets }
        waitFor("回放后内容都在", 20_000) {
            val items = timeline(sid).items
            items.any { it.kind == RemoteItemKind.USER } && items.any { it.kind == RemoteItemKind.AGENT && it.text.contains(Fake.FULL_PART2) } &&
                items.any { it.kind == RemoteItemKind.TOOL }
        }
        rule.waitForIdle()
        assertEquals("回放后用户消息还是一条（状态中心）：${timeline(sid).items.map { it.kind to it.text }}", 1, timeline(sid).items.count { it.kind == RemoteItemKind.USER })
        assertEquals("回放后用户消息还是一条（界面）", 1, countUser())

        // 配置项：顶栏写当前模型；从下拉里换一个，假 agent 收到设值，界面跟着换
        waitFor("模型选择器显示当前模型") { hasTextUnder(T.CONFIG_MODEL, Fake.MODEL_A_NAME) }
        waitTag(T.CONFIG_THOUGHT)
        click(T.CONFIG_MODEL)
        click("remote_choice_${Fake.CONFIG_MODEL}_fake-model-b")
        waitFor("假 agent 收到设值") { agent.received("session/set_config_option").any { it.params?.acpStr("value") == "fake-model-b" } }
        waitFor("界面换成新模型") { hasTextUnder(T.CONFIG_MODEL, Fake.MODEL_B_NAME) }
    }

    @Test
    fun d_permissionRejectOnceSendsRejectOption() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.permission(rejectOnce = true))
        send("改一下账本备注")
        waitTag(T.PERMISSION)
        assertEquals(Fake.PERM_TITLE, textOf(T.PERMISSION_TITLE))
        assertTrue("要显示等级 L2", hasTextUnder(T.PERMISSION_LEVEL, "L2"))
        assertTrue("要显示工具种类", exists(T.PERMISSION_KIND))
        waitFor("对方给了「拒绝一次」，按钮就写「拒绝」") { hasTextUnder(T.REJECT, "拒绝") && !hasTextUnder(T.REJECT, "停下") }
        assertFalse(exists(T.REJECT_NOTE))
        click(T.REJECT)
        waitFor("假 agent 收到审批答复") { agent.permissionAnswers().isNotEmpty() }
        val a = agent.permissionAnswers().single()
        assertEquals("selected", a.outcome)
        assertEquals("「拒绝」要选对方的 reject_once", Fake.OPT_REJECT_ONCE, a.optionId)
        waitGone(T.PERMISSION)
        waitFor("回复") { hasTextUnder(T.item("agent"), Fake.PERM_REJECTED) }
        waitFor("end_turn 收尾") { timeline(sid).lastEnd?.stopReason == "end_turn" }
        assertTrue("有 reject_once 时不该停下这一轮", agent.received("session/cancel").isEmpty())
    }

    @Test
    fun e_permissionWithoutRejectOnceStopsTurn() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.permission(rejectOnce = false))
        send("改一下账本备注")
        waitTag(T.PERMISSION)
        waitFor("对方没给「拒绝一次」，按钮写「拒绝并停下这一轮」") { hasTextUnder(T.REJECT, "拒绝并停下这一轮") }
        waitTag(T.REJECT_NOTE)
        click(T.REJECT)
        waitFor("cancelled 收尾", 20_000) { timeline(sid).lastEnd?.stopReason == "cancelled" }
        val cancel = agent.received("session/cancel").firstOrNull { it.sessionId == sid }
        assertTrue("要先发 session/cancel：${agent.describe()}", cancel != null)
        waitFor("审批答成 cancelled") { agent.permissionAnswers().isNotEmpty() }
        val a = agent.permissionAnswers().single()
        assertEquals("审批要答成 cancelled（不能拿「总是拒绝」代选）：${a.msg}", "cancelled", a.outcome)
        assertTrue("先 session/cancel、再答 cancelled：cancel #${cancel?.index}，答复 #${a.index}", (cancel?.index ?: Int.MAX_VALUE) < a.index)
        assertTrue("没发过任何 optionId", agent.permissionAnswers().none { it.optionId != null })
        waitGone(T.PERMISSION)
        waitGone(T.STOP)
    }

    @Test
    fun f_permissionAllowOnce() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.permission(rejectOnce = true))
        send("改一下账本备注")
        waitTag(T.PERMISSION)
        click(T.ALLOW)
        waitFor("假 agent 收到审批答复") { agent.permissionAnswers().isNotEmpty() }
        assertEquals("「允许一次」要选 allow_once", Fake.OPT_ALLOW_ONCE, agent.permissionAnswers().single().optionId)
        waitGone(T.PERMISSION)
        waitFor("工具做完后的回复") { hasTextUnder(T.item("agent"), Fake.PERM_DONE) }
        waitFor("end_turn 收尾") { timeline(sid).lastEnd?.stopReason == "end_turn" }
    }

    @Test
    fun g_formElicitationValidatesThenSubmits() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.FORM)
        send("问我点事")
        waitTag(T.ELICITATION)
        assertEquals(Fake.FORM_MESSAGE, textOf(T.ELICIT_MESSAGE))
        waitTag(T.field("name"))
        assertTrue("要有明确的「拒绝」「取消」", exists(T.ELICIT_DECLINE) && exists(T.ELICIT_CANCEL))
        assertTrue("必填项要标出来", exists(hasText("称呼 *", substring = true)))

        // 漏填必填项：提交不出去
        click(T.ELICIT_ACCEPT)
        waitTag(T.FORM_ERRORS)
        Thread.sleep(800)
        assertTrue("漏填必填项时不该发出任何答复：${agent.elicitationAnswers().map { it.msg }}", agent.elicitationAnswers().isEmpty())
        assertTrue("卡片应该还在", exists(T.ELICITATION))

        typeInto(T.field("name"), FORM_NAME)
        typeInto(T.field("age"), "18")
        click(T.field("drink") + "_咖啡")
        click(T.field("tags") + "_工作")
        click(T.field("remind"))
        click(T.ELICIT_ACCEPT)
        waitFor("假 agent 收到表单") { agent.elicitationAnswers().isNotEmpty() }
        val a = agent.elicitationAnswers().single()
        assertEquals("accept", a.action)
        assertEquals("content 要符合 schema：${a.content}", emptyList<String>(), a.problems)
        val c = a.content
        assertEquals(FORM_NAME, c?.acpStr("name"))
        assertEquals("年龄要按整数发", 18, c?.opt("age"))
        assertEquals("咖啡", c?.acpStr("drink"))
        assertEquals(true, c?.opt("remind"))
        assertEquals(JSONArray().put("工作").toString(), c?.optJSONArray("tags")?.toString())
        waitGone(T.ELICITATION)
        waitFor("回复") { hasTextUnder(T.item("agent"), "好的，$FORM_NAME。") }
        waitFor("end_turn 收尾") { timeline(sid).lastEnd?.stopReason == "end_turn" }
    }

    @Test
    fun h_urlElicitationShowsHostAndAsksTwice() {
        val sid = openRemoteSession()
        val el = agent.initializeParams()?.optJSONObject("clientCapabilities")?.optJSONObject("elicitation")
        assertTrue("握手没声明 url 提问，规范不许 agent 发：$el", el != null && el.has("url") && !el.isNull("url"))
        agent.enqueue(Scripts.URL)
        send("帮我授权")
        waitTag(T.ELICITATION)
        waitFor("显示主机名") { textOf(T.URL_HOST) == Fake.URL_HOST }
        assertEquals("显示完整网址", Fake.URL_TARGET, textOf(T.URL_FULL))
        assertFalse("同意之前不该有「打开」", exists(T.URL_OPEN))

        click(T.URL_CONSENT)
        waitTag(T.URL_OPEN)
        assertTrue("二次确认里要再写主机名", exists(hasText("用浏览器打开 ${Fake.URL_HOST}", substring = true)))
        assertTrue("没点「打开」之前什么都不答", agent.elicitationAnswers().isEmpty())
        // 不真的打开浏览器：点「算了」收起确认框，卡片还在
        click(T.URL_BACK)
        waitGone(T.URL_OPEN)
        assertTrue(exists(T.ELICITATION))
        assertTrue("没打开就不该答复", agent.elicitationAnswers().isEmpty())

        // 网页那边办完了：电脑端发 elicitation/complete，卡片收起，回合接着跑完
        assertTrue(agent.completeUrl(Fake.ELICITATION_ID))
        waitGone(T.ELICITATION)
        waitFor("回复") { hasTextUnder(T.item("agent"), Fake.URL_DONE) }
        waitFor("end_turn 收尾") { timeline(sid).lastEnd?.stopReason == "end_turn" }
    }

    @Test
    fun i_stopCancelsTurn() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.SLOW)
        send("慢慢想")
        waitFor("回合在跑") { hasTextUnder(T.item("agent"), Fake.SLOW_TEXT) }
        click(T.STOP)
        waitFor("假 agent 收到 session/cancel") { agent.received("session/cancel").any { it.sessionId == sid } }
        waitFor("cancelled 收尾", 20_000) { timeline(sid).lastEnd?.stopReason == "cancelled" }
        waitGone(T.STOP)
        assertTrue("prompt 的结果送到了：${agent.describe()}", agent.turnEnds.any { it.sessionId == sid && it.stopReason == "cancelled" && it.delivered })
    }

    @Test
    fun j_disconnectWithdrawsCardThenResendsOnce() {
        val sid = openRemoteSession()
        agent.enqueue(Scripts.permission(rejectOnce = true))
        send("断线前发的一句")
        waitTag(T.PERMISSION)
        val firstId = agent.sentRequests.last { it.method == "session/request_permission" }.id
        val upgradesBefore = agent.upgrades.size

        agent.dropConnections(hold = true)
        waitFor("引擎发现断线") { !store.state.value.connected }
        waitGone(T.PERMISSION)
        waitFor("横幅显示正在重连") { hasTextUnder(T.CONN_BANNER, "重连") }
        waitFor("结果不明") { timeline(sid).lastEnd?.unconfirmed == true }
        waitTag(T.UNCONFIRMED)

        agent.allowReconnect()
        waitFor("重新连上", 45_000) { store.state.value.connected }
        waitFor("审批卡重新出现", 20_000) { exists(T.PERMISSION) }
        Thread.sleep(1_000)
        rule.waitForIdle()
        assertEquals("审批卡只能有一张", 1, count(T.PERMISSION))
        val re = agent.resent().lastOrNull()
        assertTrue("挂着的审批要换新 id 重发：${agent.describe()}", re != null && re.resentFrom == firstId)
        assertNotEquals("新 id 不能和旧的一样", firstId, re?.id)
        val reUpgrade = agent.upgrades.drop(upgradesBefore).lastOrNull { it.status == 101 }
        assertTrue("重连要带回电脑端设的 cookie：${reUpgrade?.headers}", reUpgrade?.header("cookie")?.contains(Fake.COOKIE) == true)
        assertEquals("结果不明时不能自动重发", 1, agent.prompts(sid).size)

        // 在新卡上允许一次：答复走新 id，回合在电脑上照常跑完，后面的内容推到新连接
        click(T.ALLOW)
        waitFor("新 id 收到答复") { agent.permissionAnswers().any { it.request?.id == re?.id } }
        assertEquals(Fake.OPT_ALLOW_ONCE, agent.permissionAnswers().last().optionId)
        waitFor("后续回复到了新连接") { hasTextUnder(T.item("agent"), Fake.PERM_DONE) }
        waitFor("回合在电脑上收尾") { agent.turnEnds.any { it.sessionId == sid } }
        assertFalse("prompt 的结果回给的是已经断了的旧连接", agent.turnEnds.first { it.sessionId == sid }.delivered)
        assertEquals("整个过程 prompt 只收到一次", 1, agent.prompts(sid).size)
    }

    @Test
    fun k_offlineNeverFallsBackToLocal() {
        val sid = openRemoteSession()
        llm.text(LOCAL_REPLY)
        agent.close()
        waitFor("断开") { !store.state.value.connected }
        typeInto(T.INPUT, OFFLINE_TEXT)
        try { rule.onAllNodes(hasTestTag(T.SEND), useUnmergedTree = true).onFirst().performClick() } catch (ignored: Throwable) { }
        waitFor("提示没连上") { hasTextUnder(T.SEND_BLOCKED, "没连上") || exists(hasText("没连上", substring = true)) }
        waitTag(T.CONN_BANNER)
        Thread.sleep(3_000)
        rule.waitForIdle()
        assertTrue("远程模式不能自动切回本机", store.prefs.remoteMode.value)
        assertTrue(exists(T.CHAT_PAGE))
        assertFalse("不该出现本机对话页", exists("chat_input"))
        assertTrue("本机灵魂不该收到这句：${llm.bodies.size} 个请求", llm.bodies.none { it.contains(OFFLINE_TEXT) })
        assertFalse("不该有本机回复", exists(hasText(LOCAL_REPLY, substring = true)))
        assertFalse("不该有本机回合", exists("live_turn") || exists("chat_stop"))
        assertTrue("假 agent 关着，也不该收到", agent.prompts(sid).isEmpty())
    }

    @Test
    fun l_unauthorizedAsksToRepair() {
        ensureOnboarded()
        assumeFalse("这台手机和电脑配对着：401 会把配对记成「要重配」，不在这里测", saved?.paired ?: true)
        agent.close()
        agent = UiMockAcpAgent(requiredToken = Fake.FAKE_TOKEN)
        store.prefs.endpoint = null
        openConnectPage()
        replaceText(T.URL, agent.url)
        if (!exists(T.SOURCE_NONE)) click(T.ADVANCED)
        click(T.SOURCE_NONE)
        click(T.CONNECT)
        waitFor("假 agent 回了 401") { agent.upgrades.any { it.status == 401 } }
        assertNull("source = none 不带凭证头", agent.upgrades.first().header("authorization"))
        waitFor("界面提示要重新配对") { exists(hasText("重新配对", substring = true)) }
        assertFalse(store.state.value.connected)
        assertTrue("401 时不该走到握手", agent.received("initialize").isEmpty())
    }

    // —— 步骤 ——

    /** 首启做过就跳过；没做过就照 UiFlowTest 的三步做完。 */
    private fun ensureOnboarded() {
        rule.waitUntil(15_000) { exists("onboarding_name") || exists("tab_chat") }
        if (exists("onboarding_name")) {
            rule.onNodeWithTag("onboarding_name").performTextReplacement("小墨")
            rule.onNodeWithTag("onboarding_call").performTextReplacement("你")
            rule.onNodeWithTag("onboarding_ledger").performTextReplacement("测试账本")
            rule.onNodeWithTag("onboarding_next").performClick()
            waitTag("onboarding_next_model")
            rule.onNodeWithTag("onboarding_next_model").performClick()
            waitTag("onboarding_done")
            rule.waitUntil(15_000) { textOf("onboarding_llm")?.contains("可以对话") == true }
            rule.onNodeWithTag("onboarding_done").performClick()
        }
        waitTag("tab_chat")
    }

    private fun testEndpoint() = RemoteEndpoint(url = agent.url, source = RemoteEndpoint.AUTH_SOURCE_NONE)

    /** 不走界面直接连（别的用例的准备步骤；连接页本身由 a 测）。 */
    private fun connectDirect() {
        val done = AtomicReference<Boolean?>(null)
        store.connect(testEndpoint()) { done.set(it) }
        waitFor("连上假 agent", 20_000) { done.get() == false || store.state.value.connected }
        assertTrue("连不上假 agent：${diagnose()}", store.state.value.connected)
    }

    /** 连上、新建一个会话、切到远程模式，停在远程对话页上。返回会话 id。 */
    private fun openRemoteSession(): String {
        ensureOnboarded()
        connectDirect()
        val got = AtomicReference<String?>(null)
        store.newSession(null) { got.set(it) }
        waitFor("新建远程会话", 20_000) { got.get() != null }
        val sid = got.get().orEmpty()
        store.prefs.setRemoteMode(true)
        waitTag(T.CHAT_PAGE)
        waitTag(T.INPUT)
        return sid
    }

    private fun openConnectPage() {
        if (exists(T.CONNECT_PAGE)) return
        if (!exists("tab_settings") && exists("sub_back")) click("sub_back")
        click("tab_settings")
        click(T.OPEN_REMOTE)
        // 入口可能被短提示挡住：没进去就再点一次
        if (runCatching { waitTag(T.CONNECT_PAGE, 5_000) }.isFailure) {
            click(T.OPEN_REMOTE)
            waitTag(T.CONNECT_PAGE)
        }
    }

    private fun chooseMode(remote: Boolean) {
        val option = if (remote) T.MODE_REMOTE else T.MODE_LOCAL
        click(option)
        waitFor("切到${if (remote) "远程" else "本机"}灵魂") { store.prefs.remoteMode.value == remote }
        waitTag(if (remote) T.CHAT_PAGE else "chat_input")
        node(option).assertIsSelected()
    }

    private fun openSessionsSheet() {
        if (exists(T.SESSIONS)) return
        waitFor("会话抽屉入口") { exists(T.SESSIONS_BUTTON) || exists(T.OPEN_SESSIONS) }
        click(if (exists(T.OPEN_SESSIONS)) T.OPEN_SESSIONS else T.SESSIONS_BUTTON)
        waitTag(T.SESSIONS)
    }

    private fun send(text: String) {
        typeInto(T.INPUT, text)
        click(T.SEND)
    }

    private fun timeline(sid: String): RemoteTimeline = store.state.value.timeline(sid)

    /** 界面上的用户消息条数（先滚到列表顶上，免得懒加载没画出来）。 */
    private fun countUser(): Int {
        try { node(T.CHAT_LIST).performScrollToIndex(0) } catch (ignored: Throwable) { }
        rule.waitForIdle()
        return count(T.item("user"))
    }

    // —— 工具 ——

    private fun node(tag: String): SemanticsNodeInteraction = rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).onFirst()

    // 下面几处「滚过去」包在 try 里：节点不在可滚动容器里时 performScrollTo 抛的是 AssertionError（不是 Exception），
    // 所以吞 Throwable（原来的 runCatching 也是这样）。
    private fun click(tag: String) {
        waitTag(tag)
        val n = node(tag)
        try { n.performScrollTo() } catch (ignored: Throwable) { }
        n.performClick()
    }

    private fun typeInto(tag: String, text: String) {
        waitTag(tag)
        val n = node(tag)
        try { n.performScrollTo() } catch (ignored: Throwable) { }
        n.performTextInput(text)
    }

    private fun replaceText(tag: String, text: String) {
        waitTag(tag)
        val n = node(tag)
        try { n.performScrollTo() } catch (ignored: Throwable) { }
        n.performTextReplacement(text)
    }

    /** 等条件成立；等不到时把连接状态、状态中心的错误和假 agent 的现场带进失败信息。 */
    private fun waitFor(what: String, ms: Long = 15_000, cond: () -> Boolean) {
        try {
            rule.waitUntil(ms) { cond() }
        } catch (e: ComposeTimeoutException) {
            throw AssertionError("等不到：$what。${diagnose()}", e)
        }
    }

    private fun waitTag(tag: String, ms: Long = 15_000) = waitFor("出现 $tag", ms) { exists(tag) }

    private fun waitGone(tag: String, ms: Long = 15_000) = waitFor("$tag 消失", ms) { !exists(tag) }

    /** 查「未合并」的语义树：卡片、按钮会把子节点合并进来，合并树里找不到子节点的 tag。 */
    private fun exists(tag: String) = exists(hasTestTag(tag))

    private fun exists(m: SemanticsMatcher) = rule.onAllNodes(m, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun count(tag: String) = rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().size

    /** 这个 tag 的节点自己、或者它下面的某个节点，文字里含 [text]。 */
    private fun hasTextUnder(tag: String, text: String) =
        exists(hasTestTag(tag) and hasText(text, substring = true)) || exists(hasText(text, substring = true) and hasAnyAncestor(hasTestTag(tag)))

    private fun textOf(tag: String): String? =
        rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().firstOrNull()
            ?.config?.getOrNull(SemanticsProperties.Text)?.joinToString { it.text }

    private fun diagnose(): String {
        val st = store.state.value.status
        val fake = if (this::agent.isInitialized) agent.describe() else "未启动"
        return "连接=${st?.state} 错误码=${st?.errorCode}（${st?.errorDetail}） 状态中心错误「${store.error.value}」；假 agent：$fake"
    }

    // —— 持久设置：用例前记下，用例后恢复 ——

    private fun snapshot(): Saved {
        val p = store.prefs
        val (paired, url) = runBlocking {
            val e = app.engineHolder.engine()
            // 读不出来就当配对着：宁可不清，也不误清真实的配对
            runCatching { e.linkStatus().paired }.getOrDefault(true) to runCatching { e.remoteStatus().url }.getOrNull()
        }
        // 上次没收拾干净的用例残留（地址是回环）：当作没有
        val residue = p.endpoint?.url?.startsWith(LOOPBACK) == true
        return if (residue) Saved(false, null, null, paired, url) else Saved(p.remoteMode.value, p.endpoint, p.lastSessionId, paired, url)
    }

    private fun restore() {
        val s = saved ?: return
        store.prefs.endpoint = s.endpoint
        store.prefs.lastSessionId = s.lastSessionId
        store.prefs.setRemoteMode(s.remoteMode)
        // remoteConnect 成功时把地址记进了 config/link.json：用例前引擎里没有别的远程地址（或只有回环残留）时，
        // remoteForget 只清远程地址、pin、auth 三项，不动配对和凭证（§1.18 A）
        if (s.engineUrl == null || s.engineUrl.startsWith(LOOPBACK)) {
            try { runBlocking { app.engineHolder.engine().remoteForget() } } catch (ignored: Throwable) { }
        }
    }

    /** 界面那边的 testTag（以 ui/remote 下各文件现在的实现为准）。 */
    private object T {
        // 设置 → 远程灵魂
        const val OPEN_REMOTE = "open_remote"
        const val CONNECT_PAGE = "remote_connect_page"
        const val URL = "remote_url"
        const val ADVANCED = "remote_advanced"
        const val SOURCE_NONE = "remote_source_none"
        const val CONNECT = "remote_connect"
        const val DISCONNECT = "remote_disconnect"
        const val STATUS = "remote_status"
        const val PROTECTION = "remote_protection"
        const val PLAINTEXT = "remote_plaintext"
        const val DESKTOP_NAME = "remote_desktop_name"

        // 切换和会话抽屉
        const val MODE_SWITCH = "soul_mode_switch"
        const val MODE_LOCAL = "soul_mode_local"
        const val MODE_REMOTE = "soul_mode_remote"
        const val SESSIONS_BUTTON = "remote_sessions_button"
        const val OPEN_SESSIONS = "remote_open_sessions"
        const val SESSIONS = "remote_sessions"
        const val SESSIONS_MORE = "remote_sessions_more"
        const val NEW_SESSION = "remote_new_session"
        const val CWD_DIALOG = "remote_cwd_dialog"
        fun session(i: Int) = "remote_session_$i"

        // 对话页
        const val CHAT_PAGE = "remote_chat_page"
        const val CHAT_LIST = "remote_chat_list"
        const val INPUT = "remote_input"
        const val SEND = "remote_send"
        const val SEND_BLOCKED = "remote_send_blocked"
        const val STOP = "remote_stop"
        const val CONN_BANNER = "remote_conn_banner"
        const val UNCONFIRMED = "remote_unconfirmed"
        const val PLAN = "remote_plan"
        const val USAGE = "remote_usage"
        const val CONFIG_MODEL = "remote_config_model"
        const val CONFIG_THOUGHT = "remote_config_thought"
        fun item(kind: String) = "remote_item_$kind"

        // 审批卡
        const val PERMISSION = "remote_permission"
        const val PERMISSION_TITLE = "remote_permission_title"
        const val PERMISSION_LEVEL = "remote_permission_level"
        const val PERMISSION_KIND = "remote_permission_kind"
        const val ALLOW = "remote_allow"
        const val REJECT = "remote_reject"
        const val REJECT_NOTE = "remote_reject_note"

        // 提问卡
        const val ELICITATION = "remote_elicitation"
        const val ELICIT_MESSAGE = "remote_elicit_message"
        const val ELICIT_ACCEPT = "remote_elicit_accept"
        const val ELICIT_DECLINE = "remote_elicit_decline"
        const val ELICIT_CANCEL = "remote_elicit_cancel"
        const val FORM_ERRORS = "remote_form_errors"
        const val URL_HOST = "remote_url_host"
        const val URL_FULL = "remote_url_full"
        const val URL_CONSENT = "remote_url_consent"
        const val URL_OPEN = "remote_url_open"
        const val URL_BACK = "remote_url_back"
        fun field(name: String) = "remote_field_$name"
    }

    private companion object {
        const val TURN_TEXT = "帮我看看账本（FAKE 测试）"
        const val FORM_NAME = "小测"
        const val OFFLINE_TEXT = "离线时发的一句 FAKE"
        const val LOCAL_REPLY = "本机灵魂的回答 FAKE"
        const val LOOPBACK = "ws://127.0.0.1:"
    }
}
