package dev.agentsoul.mobile

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.agentsoul.mobile.core.DeleteConfirm
import dev.agentsoul.mobile.core.EchoSurface
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.core.HuanqiSettings
import dev.agentsoul.mobile.core.LedgerDraft
import dev.agentsoul.mobile.core.MemoryRecall
import dev.agentsoul.mobile.core.ModelSelection
import dev.agentsoul.mobile.core.ProviderInput
import dev.agentsoul.mobile.core.SessionFilter
import dev.agentsoul.mobile.core.SoulEngine
import dev.agentsoul.mobile.ui.chat.RECALL_BADGE
import dev.agentsoul.mobile.ui.chat.RecallMark
import dev.agentsoul.mobile.ui.chat.lastUserSeq
import dev.agentsoul.mobile.ui.chat.placeRecalls
import dev.agentsoul.mobile.ui.chat.recallMeta
import dev.agentsoul.mobile.ui.chat.recallScore
import dev.agentsoul.mobile.ui.chat.recallSheetTitle
import dev.agentsoul.mobile.ui.chat.recallSnippet
import dev.agentsoul.mobile.ui.chat.recallSource
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/**
 * 主动想起（FFI 17 onMemoryRecall，UI-CONTRACT §1.17 B / C）在对话页上的线索卡。
 * LLM 是本机按剧本回复的 SSE 服务器（[ScriptedSse]，免 key、不联网）。
 *
 * 确定触发的做法（任务2 确认，同 soul-core 的 `recall_ledger_entry_on_first_turn`）：
 * - 换气设置里打开主动想起：话题停留 1 轮就放、分数门槛 0.34、冷却 0；
 * - 账本里记一条「测试暗号 青瓷灯塔 FAKE」；
 * - 在新会话里发「你还记得青瓷灯塔吗」。想起会把当前会话最近的帧（含刚写的这句）排除掉，命中的就是账本那条。
 *
 * 用完恢复原来的换气设置，删掉这个用例开的会话（账本只追加，那一行留着，不影响别的用例）。
 * 上次没跑完留下的用例会话在开始前也删掉：不然它里面那句话会被当成别的会话的旧记忆想起来，盖过账本那条。
 */
@OptIn(ExperimentalTestApi::class)
@RunWith(AndroidJUnit4::class)
class UiMemoryRecallTest {

    @get:Rule
    val rule = createAndroidComposeRule<MainActivity>()

    private val app get() = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as AgentSoulApp
    private lateinit var llm: ScriptedSse
    private var saved: HuanqiSettings? = null
    private lateinit var sid: String
    private lateinit var otherSid: String

    @Before
    fun setUp() {
        // 第一次发送时 App 会申请通知权限：系统弹窗会挡住后面的点按，先授予（同 UiFlowTest）
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            val instr = InstrumentationRegistry.getInstrumentation()
            instr.uiAutomation.grantRuntimePermission(instr.targetContext.packageName, android.Manifest.permission.POST_NOTIFICATIONS)
        }
        llm = ScriptedSse()
        runBlocking {
            val e = app.engineHolder.engine()
            e.saveProvider(ProviderInput("mock-ui", "本机模拟", "openai", "http://127.0.0.1:${llm.port}/v1", "m", null, null))
            e.selectModel(ModelSelection("mock-ui", "m", null))
            dropTestSessions(e)
            val cur = e.huanqiSettings()
            saved = cur
            e.setHuanqiSettings(cur.copy(recallEnabled = true, recallDwellTurns = 1u, recallMinScore = 0.34, recallCooldownTurns = 0u))
            sid = e.createSession(SESSION_TITLE).sessionId
            otherSid = e.createSession(OTHER_TITLE).sessionId
            // 写账本传会话 id，由引擎换成这个会话的写入者身份（同账本页的做法）
            e.ledgerAppend(
                LedgerDraft(entryType = "fact", text = SECRET, ledgerRef = null, feel = null, actorUuid = sid, audience = null, scene = null),
            )
        }
    }

    @After
    fun tearDown() {
        try {
            runBlocking {
                val e = app.engineHolder.engine()
                saved?.let { e.setHuanqiSettings(it) }
                dropTestSessions(e)
            }
        } finally {
            llm.close()
        }
    }

    /**
     * 发一句话 → 对话页出现线索卡（账本门牌 `墨:<行>`、片段里有暗号）→ 回合结束、重读历史后还在，
     * 而且在这条用户消息下面、回复上面 → 切到别的会话再切回来还在 → 点开是门牌原文抽屉，正文段里有暗号。
     */
    @Test
    fun recallCardShowsLedgerHitAndSurvivesReload() {
        ensureOnboarded()
        openSession(sid, SESSION_TITLE)
        llm.text(REPLY)
        send(QUESTION)
        waitRecallCard()

        // 门牌是账本那条；来源说成「<账本名> 第 N 行」；片段里有暗号；分值两位小数；徽章「想起了」
        rule.waitUntil(15_000) { textOf("recall_card_ptr")?.startsWith("墨:") == true }
        val ptr = textOf("recall_card_ptr").orEmpty()
        val row = ptr.removePrefix("墨:")
        assertTrue("来源应写成账本第 $row 行：「${textOf("recall_card_source")}」", textOf("recall_card_source").orEmpty().contains(" 第 $row 行"))
        assertTrue("片段里应有暗号：「${textOf("recall_card_snippet")}」", textOf("recall_card_snippet").orEmpty().contains("青瓷灯塔"))
        assertTrue("分值两位小数：「${textOf("recall_card_score")}」", Regex("分值 \\d\\.\\d\\d").matches(textOf("recall_card_score").orEmpty()))
        assertEquals(RECALL_BADGE, textOf("recall_card_badge"))

        // 回合结束、重读历史（进行中那一项没了，回复从历史帧里出来）之后，线索卡还在
        rule.waitUntil(30_000) { !exists("chat_stop") }
        // 只认消息列表里的：伴随灵境（列表上方那一条）的气泡里也会出现回复原文，不能拿它比位置
        val inList = hasAnyAncestor(hasTestTag("chat_list"))
        rule.waitUntil(30_000) { !exists("live_turn") && exists(hasText(REPLY, substring = true) and inList) }
        assertTrue("回合结束、重读历史后线索卡不见了", exists("recall_card"))
        assertEquals("重读后门牌变了", ptr, textOf("recall_card_ptr"))
        // 位置：这条用户消息下面、回复上面
        val user = bounds(hasText(QUESTION) and inList)
        val card = bounds(hasTestTag("recall_card"))
        val reply = bounds(hasText(REPLY, substring = true) and inList)
        assertTrue("线索卡应在用户消息下面：消息 $user，卡 $card", card.top >= user.bottom - 1f)
        assertTrue("线索卡应在回复上面：卡 $card，回复 $reply", card.bottom <= reply.top + 1f)

        // 切到别的会话再切回来：还在（线索只在内存里，按会话留着）
        openSession(otherSid, OTHER_TITLE)
        rule.waitUntil(15_000) { !exists("recall_card") }
        openSession(sid, SESSION_TITLE)
        waitTag("recall_card")
        assertEquals(ptr, textOf("recall_card_ptr"))

        // 点开：门牌原文抽屉，门牌对得上，门牌指的那段正文里有暗号
        rule.onNodeWithTag("recall_card").performClick()
        waitTag("echo_sheet")
        rule.waitUntil(15_000) { textOf("echo_sheet_ptr") == ptr }
        rule.waitUntil(15_000) { exists(hasText("青瓷灯塔", substring = true) and hasAnyAncestor(hasTestTag("echo_segments"))) }
        waitTag("echo_focus_badge")
    }

    // —— 工具 ——

    /** 这个用例开的会话：标题是用例起的，或者帧里有那句问话（上次没收拾干净的）。 */
    private fun testSessions(e: SoulEngine): List<String> =
        e.listSessions(SessionFilter(archived = false)).filter { s ->
            s.title?.startsWith(SESSION_TITLE) == true ||
                runCatching { e.frames(s.sessionId, null, 50u).frames.any { it.kind == "user" && it.text.contains(QUESTION) } }.getOrDefault(false)
        }.map { it.sessionId }

    private fun dropTestSessions(e: SoulEngine) {
        testSessions(e).forEach { s -> runCatching { e.deleteSession(s, DeleteConfirm(s)) } }
    }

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
        // 会话是在 setUp 里用引擎开的，对话页可能早就读过会话列表了：切一下页签，回来时对话页会重读
        rule.onNodeWithTag("tab_events").performClick()
        waitTag("inbox_list")
        rule.onNodeWithTag("tab_chat").performClick()
        waitTag("chat_input")
    }

    /** 从会话抽屉里按会话 id 搜出来点开，等顶栏标题换过来。 */
    private fun openSession(id: String, title: String) {
        rule.onNodeWithTag("chat_drawer").performClick()
        waitTag("drawer_search")
        rule.onNodeWithTag("drawer_search").performTextReplacement(id)
        waitTag("session_row_$id")
        rule.onNodeWithTag("session_row_$id").performClick()
        rule.waitUntil(15_000) { textOf("chat_title") == title }
    }

    private fun send(text: String) {
        waitTag("chat_input")
        rule.onNodeWithTag("chat_input").performTextInput(text)
        rule.onNodeWithTag("chat_send").performClick()
    }

    /** 等线索卡出现；等不到就看请求包尾里有没有「主动想起」，分清是引擎没想起来还是界面没接上。 */
    private fun waitRecallCard(ms: Long = 30_000) {
        try {
            waitTag("recall_card", ms)
        } catch (e: Throwable) {
            val pushed = llm.bodies.any { it.contains("主动想起") }
            throw AssertionError(
                (
                    if (pushed) {
                        "请求包尾里已经有「主动想起」，但对话页没出现线索卡：界面没接上 onMemoryRecall / TurnUiState.recalls"
                    } else {
                        "请求包尾里没有「主动想起」：引擎没想起来（看换气设置里的 recall* 有没有生效、账本那行有没有进索引）"
                    }
                    ) + "；对话页错误「${textOf("chat_error")}」",
                e,
            )
        }
    }

    private fun waitTag(tag: String, ms: Long = 15_000) = rule.waitUntil(ms) { exists(tag) }

    /** 查「未合并」的语义树：线索卡整张可点，会把子节点的语义合并进来，合并树里找不到 recall_card_ptr 这些子节点。 */
    private fun exists(tag: String) = exists(hasTestTag(tag))

    private fun exists(m: SemanticsMatcher) = rule.onAllNodes(m, useUnmergedTree = true).fetchSemanticsNodes().isNotEmpty()

    private fun textOf(tag: String): String? =
        rule.onAllNodes(hasTestTag(tag), useUnmergedTree = true).fetchSemanticsNodes().firstOrNull()
            ?.config?.getOrNull(SemanticsProperties.Text)?.joinToString { it.text }

    private fun bounds(m: SemanticsMatcher): Rect = rule.onAllNodes(m, useUnmergedTree = true).onFirst().fetchSemanticsNode().boundsInRoot

    companion object {
        const val QUESTION = "你还记得青瓷灯塔吗"
        const val SECRET = "测试暗号 青瓷灯塔 FAKE"
        const val REPLY = "记得那盏灯。"
        const val SESSION_TITLE = "想起用例"
        const val OTHER_TITLE = "想起用例（切走）"
    }
}

/** 线索卡的纯逻辑：挂在哪条用户消息下面、片段截断、来源说法。不开引擎。 */
@RunWith(AndroidJUnit4::class)
class UiMemoryRecallLogicTest {

    private fun frame(seq: Int, kind: String, steer: Boolean = false) =
        FrameView(seq.toULong(), kind, null, 0u, "x", null, 0u, false, null, steer)

    private fun recall(
        ptr: String,
        surface: EchoSurface,
        origin: String? = null,
        sessionId: String? = null,
        sessionTitle: String? = null,
    ) = MemoryRecall(
        ptr = ptr,
        snippet = "片段",
        score = 0.5,
        surface = surface,
        origin = origin,
        sessionId = sessionId,
        sessionTitle = sessionTitle,
        t = null,
    )

    /** 挂在最后一条用户发的消息下面；插话不算。 */
    @Test
    fun anchorIsLastUserMessageNotSteer() {
        val fs = listOf(frame(1, "session"), frame(2, "user"), frame(3, "assistant"), frame(4, "user"), frame(5, "user", steer = true))
        assertEquals(4uL, lastUserSeq(fs))
        assertNull(lastUserSeq(listOf(frame(1, "session"))))
    }

    /** 对上号的挂在那条用户消息下面；进行中回合还没对上号（或用户帧还没刷出来）的放进行中那一项；更早历史里的先不显示。 */
    @Test
    fun placement() {
        val fs = listOf(frame(2, "user"), frame(3, "assistant"), frame(4, "user"))
        val r = recall("墨:3", EchoSurface.LEDGER)
        val a = RecallMark("t1", 2uL, r)
        val b = RecallMark("t2", null, r)
        val c = RecallMark("t0", 1uL, r)
        val d = RecallMark("t2", 9uL, r)
        val running = placeRecalls(listOf(a, b, c, d), fs, "t2")
        assertEquals(mapOf(2uL to listOf(a)), running.under)
        assertEquals(listOf(b, d), running.live)
        val done = placeRecalls(listOf(a, b, c), fs, null)
        assertEquals(mapOf(2uL to listOf(a)), done.under)
        assertTrue(done.live.isEmpty())
    }

    /** 片段最多 160 字，超出加「…」；换行压成空格；表情不被劈开。 */
    @Test
    fun snippetClippedTo160() {
        val s = recallSnippet("青".repeat(200))
        assertEquals(161, s.codePointCount(0, s.length))
        assertTrue(s.endsWith("…"))
        assertEquals("一 二", recallSnippet("一\n\n二  "))
        assertEquals("短的不动", recallSnippet("短的不动"))
        val e = recallSnippet("😀".repeat(170))
        assertEquals(161, e.codePointCount(0, e.length))
        assertTrue(e.removeSuffix("…").all { it.isSurrogate() })
    }

    /** 来源：账本第几行、会话标题（本机改过的名字优先）、书房文件；来自哪台电脑；分值两位小数。 */
    @Test
    fun sourceAndMeta() {
        assertEquals("测试账本 第 12 行", recallSource(recall("墨:12", EchoSurface.LEDGER), "测试账本"))
        assertEquals("测试账本 第 12 行 · 来自 测试电脑", recallMeta(recall("墨:12", EchoSurface.LEDGER, origin = "来自 测试电脑"), "测试账本"))
        assertEquals("测试账本 第 12 行 · 来自 测试电脑", recallMeta(recall("墨:12", EchoSurface.LEDGER, origin = "测试电脑"), "测试账本"))
        val s = recall("v4log:s_0123456789abcdef#seq=3", EchoSurface.SESSIONS, sessionId = "s_0123456789abcdef", sessionTitle = "旧话")
        assertEquals("会话「旧话」", recallSource(s, "测试账本"))
        assertEquals("会话「本机名」", recallSource(s, "测试账本", sessionTitle = "本机名"))
        // 没有标题：会话 id 的后 10 位
        assertEquals("会话 6789abcdef", recallSource(s.copy(sessionTitle = null), "测试账本"))
        assertEquals("书房 · 10-宪章/01-我是谁.md 第 3 行", recallSource(recall("file:soul/10-宪章/01-我是谁.md:3", EchoSurface.DOCS), "测试账本"))
        assertEquals("0.72", recallScore(0.7213))
        assertNull(recallSheetTitle(recall("墨:12", EchoSurface.LEDGER)))
        assertEquals("旧话", recallSheetTitle(s))
        assertEquals("本机名", recallSheetTitle(s, "本机名"))
    }
}
