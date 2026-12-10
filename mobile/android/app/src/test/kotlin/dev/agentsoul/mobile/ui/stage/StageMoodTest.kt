package dev.agentsoul.mobile.ui.stage

import dev.agentsoul.mobile.core.ApprovalRequest
import dev.agentsoul.mobile.core.AskUserRequest
import dev.agentsoul.mobile.core.CapabilityLevel
import dev.agentsoul.mobile.core.ErrorView
import dev.agentsoul.mobile.core.ToolEvent
import dev.agentsoul.mobile.core.ToolPhase
import dev.agentsoul.mobile.core.TurnOutcome
import dev.agentsoul.mobile.core.TurnState
import dev.agentsoul.mobile.core.TurnSummary
import dev.agentsoul.mobile.core.UsageView
import dev.agentsoul.mobile.engine.TurnUiState
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/**
 * StageMood：把一串 TurnUiState 翻译成导演调用，检查发出的 StageCue、state、modulation。
 * - 假时钟（纳秒），每次喂之前手动往前拨；
 * - 绑定里的 ToolEvent、TurnSummary 等是普通数据类，直接构造（不加载 JNA）；
 * - cues 用 Unconfined 订阅：tryEmit 时在同一线程里同步收到，断言不用等。
 */
class StageMoodTest {
    private var nanos = 0L
    private val got = mutableListOf<StageCue>()
    private lateinit var collector: Job

    @Before
    fun setUp() {
        nanos = 5_000_000_000L
        StageMood.resetForTest { nanos }
        got.clear()
        collector = CoroutineScope(Dispatchers.Unconfined).launch { StageMood.cues.collect { got += it } }
    }

    @After
    fun tearDown() {
        collector.cancel()
        StageMood.resetForTest()
    }

    private fun advance(sec: Double) {
        nanos += (sec * 1e9).toLong()
    }

    /** 隔 sec 秒喂一次。 */
    private fun feedAfter(sec: Double, s: TurnUiState?) {
        advance(sec)
        StageMood.feed(s)
    }

    private fun shape() = got.map { Triple(it.state, it.action, it.motion) }

    private fun tool(id: String, name: String, phase: ToolPhase = ToolPhase.STARTED) =
        ToolEvent(callId = id, name = name, level = CapabilityLevel.L1, phase = phase, argsPreview = "", resultPreview = null, durationMs = null)

    private fun done(outcome: TurnOutcome, error: ErrorView? = null) =
        TurnSummary(turnId = "t", outcome = outcome, steps = 1u, usage = UsageView(0uL, 0uL, 0uL, 0uL, 0u), error = error, lastPtr = null)

    private fun ask(id: String) =
        AskUserRequest(askId = id, question = "喝茶还是咖啡？", options = listOf("茶", "咖啡"), allowFreeText = true, ptr = null)

    private fun approval(id: String) =
        ApprovalRequest(requestId = id, tool = "write_file", level = CapabilityLevel.L2, argsPreview = "notes.md", scopeHash = "h", expiresInSec = 60u)

    @Test
    fun fullTurn_cuesInOrder_stateFollows() {
        StageMood.feed(TurnUiState()) // TurnSession 刚建：还没有 turnId，不算新回合
        var s = TurnUiState(turnId = "t1", state = TurnState.Queued)
        feedAfter(0.1, s)
        assertTrue(got.isEmpty())
        assertEquals(AffectiveState.Idle, StageMood.state.value)

        // 思考
        s = s.copy(state = TurnState.Streaming(1u), reasoning = "先理一理用户想要什么")
        feedAfter(1.0, s)
        assertEquals(AffectiveState.Reasoning, StageMood.state.value)
        assertEquals(AffectiveModulation(gazeX = 0.16f, gazeY = 0.30f), StageMood.modulation())

        // 思考继续变长，同时调工具（一次喂进来）
        s = s.copy(reasoning = s.reasoning + "，得先读一下文件", tools = listOf(tool("c1", "read_file")), state = TurnState.RunningTool(1u, "read_file"))
        feedAfter(1.0, s)
        assertEquals(AffectiveState.ToolWorking, StageMood.state.value)

        // 工具跑完：不是新工具，也没变成运行中，不发
        s = s.copy(tools = listOf(tool("c1", "read_file", ToolPhase.SUCCEEDED)), state = TurnState.Requesting(2u))
        feedAfter(1.0, s)

        // 正文
        s = s.copy(state = TurnState.Streaming(2u), text = "读完了，结论如下：")
        feedAfter(1.0, s)
        assertEquals(AffectiveState.Speaking, StageMood.state.value)
        assertEquals(0.62f, StageMood.modulation().nod, 0f)
        s = s.copy(text = s.text + "一切正常，可以继续。")
        feedAfter(1.0, s)

        // 收尾、结束（离 think_chin 已过 5 秒，动作冷却 4.5 秒已过 → 演 wave_hello）
        s = s.copy(state = TurnState.Finishing)
        feedAfter(0.5, s)
        s = s.copy(finished = done(TurnOutcome.COMPLETED))
        feedAfter(0.5, s)

        assertEquals(
            listOf(
                Triple(AffectiveState.Reasoning, StageAction.Think, "think_chin"),
                Triple(AffectiveState.ToolWorking, StageAction.Focus, null),
                Triple(AffectiveState.Speaking, StageAction.Idle, null),
                Triple(AffectiveState.Success, StageAction.Happy, "wave_hello"),
                Triple(AffectiveState.Success, StageAction.Happy, null), // 回复轻语：不换姿态、不演动作
            ),
            shape(),
        )
        assertEquals(listOf(1L, 2L, 3L, 4L, 5L), got.map { it.seq })
        assertEquals(listOf(null, null, null, null, "读完了，结论如下：一切正常，可以继续。"), got.map { it.whisper })
        assertEquals(AffectiveState.Success, StageMood.state.value)

        // 欣喜 4.2 秒后回落待机（舞台每帧 tick）
        advance(4.3)
        StageMood.tick()
        assertEquals(AffectiveState.Idle, StageMood.state.value)
        assertEquals(AffectiveModulation.ZERO, StageMood.modulation())
        assertEquals(5, got.size)
    }

    @Test
    fun sameStateFedAgain_noRepeatedCues() {
        val s = TurnUiState(turnId = "t1", state = TurnState.RunningTool(1u, "read_file"), reasoning = "想一想", tools = listOf(tool("c1", "read_file")))
        repeat(3) { feedAfter(0.2, s) }
        assertEquals(
            listOf(
                Triple(AffectiveState.Reasoning, StageAction.Think, "think_chin"),
                Triple(AffectiveState.ToolWorking, StageAction.Focus, null),
            ),
            shape(),
        )

        val fin = s.copy(text = "好了", finished = done(TurnOutcome.COMPLETED))
        repeat(3) { feedAfter(0.2, fin) }
        // 正文 → 诉说；结束 → 欣喜（离上一个动作不到 4.5 秒：只换姿态、不演动作）；再一条回复轻语。重复喂不再发
        assertEquals(5, got.size)
        assertEquals(Triple(AffectiveState.Success, StageAction.Happy, null), shape()[3])
        assertNull(got[3].whisper)
        assertEquals("好了", got[4].whisper)

        // 演完的回合，哪怕 feed(null) 之后又被喂进来，也不重演
        StageMood.feed(null)
        feedAfter(0.2, fin)
        assertEquals(5, got.size)
    }

    @Test
    fun feedNull_quietlyBackToIdle_neverSuccess() {
        val s = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), text = "我正在回答这个问题")
        feedAfter(0.1, s)
        assertEquals(AffectiveState.Speaking, StageMood.state.value)

        feedAfter(10.0, null)
        assertEquals(Triple(AffectiveState.Idle, StageAction.Idle, null), shape().last())
        assertNull(got.last().whisper)
        assertEquals(AffectiveState.Idle, StageMood.state.value)
        // 没在跟了，再喂 null 什么都不发
        val n = got.size
        feedAfter(0.1, null)
        assertEquals(n, got.size)

        // 等批准时被切走：警觉一并解除（以后收不到「已解决」）
        val w = TurnUiState(turnId = "t2", state = TurnState.WaitingApproval("r1"), pendingApproval = approval("r1"))
        feedAfter(1.0, w)
        assertEquals(AffectiveState.NeedsApproval, StageMood.state.value)
        feedAfter(1.0, null)
        assertEquals(AffectiveState.Idle, StageMood.state.value)
        assertEquals(Triple(AffectiveState.Idle, StageAction.Idle, null), shape().last())

        assertTrue(got.none { it.state == AffectiveState.Success })
    }

    @Test
    fun zen_noCues_zeroModulation() {
        StageMood.setZen(true)
        assertEquals(listOf(Triple(AffectiveState.Idle, StageAction.Idle, "free_idle")), shape())
        got.clear()

        var s = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), reasoning = "深度分析系统设计...")
        feedAfter(0.5, s)
        assertEquals(AffectiveModulation.ZERO, StageMood.modulation())
        s = s.copy(tools = listOf(tool("c1", "run_command"), tool("c2", "ask_user")), pendingAsk = ask("a1"), state = TurnState.WaitingUser("a1"))
        feedAfter(0.5, s)
        s = s.copy(pendingAsk = null, text = "谢谢你，太棒了！", state = TurnState.Streaming(2u))
        feedAfter(0.5, s)
        assertEquals(AffectiveModulation.ZERO, StageMood.modulation())
        StageMood.setTtsSpeaking(true)
        assertEquals(AffectiveModulation.ZERO, StageMood.modulation())
        s = s.copy(finished = done(TurnOutcome.COMPLETED))
        feedAfter(0.5, s)
        StageMood.setTtsSpeaking(false)

        assertTrue(got.isEmpty())
        assertEquals(AffectiveState.Idle, StageMood.state.value)
        assertEquals(AffectiveModulation.ZERO, StageMood.modulation())

        // 退出静谧后恢复
        StageMood.setZen(false)
        feedAfter(6.0, TurnUiState(turnId = "t2", state = TurnState.Streaming(1u), reasoning = "重新开始深度推演"))
        assertEquals(Triple(AffectiveState.Reasoning, StageAction.Think, "think_chin"), shape().single())
    }

    @Test
    fun longReply_affectionOnce_onlyFromLatestSentence() {
        var text = ""
        val base = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u))
        feedAfter(0.1, base)
        // 一长段技术说明，每 0.2 秒一小段，没有温情词
        repeat(30) {
            text += "这里继续输出很长的技术细节说明与模块分析。"
            feedAfter(0.2, base.copy(text = text))
        }
        assertTrue(got.none { it.state == AffectiveState.Affection })
        // 最新一句带温情词 → 触发一次
        text += "谢谢你一直以来的信任！"
        feedAfter(0.2, base.copy(text = text))
        assertEquals(listOf("heart_hands"), got.filter { it.state == AffectiveState.Affection }.map { it.motion })
        // 之后再长、再夸，同一轮都不再触发（旧做法每 120 字扫全文会反复误触）
        repeat(30) {
            text += "谢谢你辛苦了，真棒。"
            feedAfter(0.2, base.copy(text = text))
        }
        assertEquals(1, got.count { it.state == AffectiveState.Affection })
        feedAfter(0.2, base.copy(text = text, finished = done(TurnOutcome.COMPLETED)))

        // 第二轮落在 18 秒冷却里：开头就有温情词，不触发
        val b2 = TurnUiState(turnId = "t2", state = TurnState.Streaming(1u))
        var t2 = "谢谢你的提问。"
        feedAfter(2.0, b2.copy(text = t2))
        // 隔了 20 秒没有任何入口（没舞台在画）：分段推进到当前时刻，冷却照真实时间过完。
        // 后面的增量都不含温情词：已结束的旧句子里的「谢谢你」不会被再扫到（扫全文的话这里就会误触）
        t2 += "接下来是技术细节，"
        feedAfter(20.0, b2.copy(text = t2))
        t2 += "模块之间的调用关系如下。"
        feedAfter(1.0, b2.copy(text = t2))
        assertEquals(1, got.count { it.state == AffectiveState.Affection })
        // 最新一句出现温情词才触发，动作轮换到 wink_playful
        t2 += "很温暖的合作！"
        feedAfter(1.0, b2.copy(text = t2))
        assertEquals(listOf("heart_hands", "wink_playful"), got.filter { it.state == AffectiveState.Affection }.map { it.motion })
    }

    @Test
    fun failedOrCancelledTurns_neverCelebrate() {
        val failures = listOf(
            done(TurnOutcome.CANCELLED),
            done(TurnOutcome.FAILED, ErrorView("HTTP_402", "余额不足")),
            done(TurnOutcome.INTERRUPTED),
            done(TurnOutcome.UNCONFIRMED, ErrorView("UNCONFIRMED", "结果不明")),
            done(TurnOutcome.STEP_LIMIT),
            done(TurnOutcome.LOOP_FUSED, ErrorView("LOOP_FUSED", "重复调用")),
        )
        for ((i, fin) in failures.withIndex()) {
            StageMood.resetForTest { nanos }
            got.clear()
            val s = TurnUiState(turnId = "f$i", state = TurnState.Streaming(1u), text = "正在处理")
            feedAfter(0.1, s)
            feedAfter(6.0, s.copy(finished = fin))
            assertTrue("${fin.outcome} 不该庆祝", got.none { it.state == AffectiveState.Success })
            assertTrue("${fin.outcome} 不该发回复轻语", got.none { it.whisper != null })
            assertEquals(Triple(AffectiveState.Idle, StageAction.Idle, null), shape().last())
            assertEquals(AffectiveState.Idle, StageMood.state.value)
        }

        // 对照：正常完成才庆祝，随后一条回复轻语
        StageMood.resetForTest { nanos }
        got.clear()
        val ok = TurnUiState(turnId = "ok", state = TurnState.Streaming(1u), text = "正在处理")
        feedAfter(0.1, ok)
        feedAfter(6.0, ok.copy(finished = done(TurnOutcome.COMPLETED)))
        assertEquals(Triple(AffectiveState.Success, StageAction.Happy, "wave_hello"), shape()[shape().size - 2])
        assertEquals("正在处理", got.last().whisper)
    }

    @Test
    fun askUserAndApproval_alertThenResolve() {
        var s = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), text = "我需要问你一件事。")
        feedAfter(0.1, s)

        // ask_user 工具和待回答同一次到：只提醒一次（工具名直接当待拍板，6 秒内同态不重复）
        s = s.copy(tools = listOf(tool("q1", "ask_user")), pendingAsk = ask("a1"), state = TurnState.WaitingUser("a1"))
        feedAfter(1.0, s)
        val alert = got.last()
        assertEquals(AffectiveState.NeedsApproval, alert.state)
        assertEquals(StageAction.Alert, alert.action)
        assertEquals("point_explain", alert.motion)
        assertEquals("有待拍板的确认问题，请查看对话区", alert.whisper)
        assertEquals(AffectiveModulation(gazeX = 0f, gazeY = 0.10f), StageMood.modulation())
        feedAfter(1.0, s)
        assertEquals(2, got.size)

        // 回答了：待回答消失 → 解除
        s = s.copy(pendingAsk = null, tools = listOf(tool("q1", "ask_user", ToolPhase.SUCCEEDED)), state = TurnState.Requesting(2u))
        feedAfter(1.0, s)
        assertEquals(Triple(AffectiveState.Idle, StageAction.Idle, null), shape().last())
        assertEquals(AffectiveState.Idle, StageMood.state.value)

        // 写文件要批准：先专注，再待拍板（离 point_explain 不到 4.5 秒，不演动作）；台词用导演默认的那句
        s = s.copy(tools = s.tools + tool("w1", "write_file"), pendingApproval = approval("r1"), state = TurnState.WaitingApproval("r1"))
        feedAfter(1.0, s)
        assertEquals(
            listOf(
                Triple(AffectiveState.ToolWorking, StageAction.Focus, null),
                Triple(AffectiveState.NeedsApproval, StageAction.Alert, null),
            ),
            shape().takeLast(2),
        )
        assertEquals("有待拍板的事项，等待你的确认。", got.last().whisper)

        // 批准了 → 解除
        s = s.copy(pendingApproval = null, state = TurnState.RunningTool(2u, "write_file"))
        feedAfter(1.0, s)
        assertEquals(AffectiveState.Idle, StageMood.state.value)
        assertEquals(Triple(AffectiveState.Idle, StageAction.Idle, null), shape().last())
    }

    @Test
    fun staleNeedsApproval_clearedWhenTurnEnds() {
        // ask_user 工具名触发了待拍板，但没走到弹窗（没有 pendingAsk）回合就结束了：手机上回合结束后不可能还有待拍板，一并解除
        val s = TurnUiState(turnId = "t1", state = TurnState.RunningTool(1u, "ask_user"), tools = listOf(tool("q1", "ask_user")))
        feedAfter(0.1, s)
        assertEquals(AffectiveState.NeedsApproval, StageMood.state.value)
        feedAfter(1.0, s.copy(tools = listOf(tool("q1", "ask_user", ToolPhase.FAILED)), finished = done(TurnOutcome.COMPLETED)))
        assertEquals(AffectiveState.Idle, StageMood.state.value)
        assertEquals(Triple(AffectiveState.Idle, StageAction.Idle, null), shape().last())
        assertTrue(got.none { it.state == AffectiveState.Success }) // 电脑端：等拍板时结束不庆祝
    }

    @Test
    fun ttsSpeaking_nodsWhileSpeaking_thenSettles() {
        assertFalse(StageMood.ttsSpeaking.value)
        StageMood.setTtsSpeaking(true)
        assertTrue(StageMood.ttsSpeaking.value)
        assertEquals(AffectiveState.Speaking, StageMood.state.value)
        assertEquals(0.62f, StageMood.modulation().nod, 0f)
        assertTrue(got.isEmpty()) // 电脑端朗读只换状态，不发指令
        advance(3.0)
        StageMood.tick()
        assertEquals(AffectiveState.Speaking, StageMood.state.value) // 念着就一直点头
        StageMood.setTtsSpeaking(false)
        assertFalse(StageMood.ttsSpeaking.value)
        advance(1.5)
        StageMood.tick()
        assertEquals(AffectiveState.Idle, StageMood.state.value)
    }

    @Test
    fun ttsSpeakingFlow_followsSetTtsSpeaking_evenInZen() {
        // 舞台照 main.rs:8218 / 8252：朗读时不冒轻语；静谧不影响「是否在念」的事实
        StageMood.setZen(true)
        StageMood.setTtsSpeaking(true)
        assertTrue(StageMood.ttsSpeaking.value)
        StageMood.setTtsSpeaking(true)
        assertTrue(StageMood.ttsSpeaking.value)
        StageMood.setTtsSpeaking(false)
        assertFalse(StageMood.ttsSpeaking.value)
        StageMood.setZen(false)
        StageMood.setTtsSpeaking(true)
        assertTrue(StageMood.ttsSpeaking.value)
        StageMood.resetForTest { nanos }
        assertFalse(StageMood.ttsSpeaking.value)
    }

    @Test
    fun replyWhisper_onSuccess_cleanedLikeDesktop() {
        // 清洗照 mod.rs:225-252：只去 ` * # > [ ] 六个符号、空白折成一个空格；链接地址、代码内容原样留着
        val md = "**你好**，这是 `代码` 和 [链接](http://x)。\n\n> 引用\n# 标题"
        val s = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), text = md)
        feedAfter(0.1, s)
        feedAfter(1.0, s.copy(state = TurnState.Finishing, finished = done(TurnOutcome.COMPLETED)))
        val w = got.filter { it.whisper != null }
        assertEquals(1, w.size)
        val cue = w.single()
        assertEquals("你好，这是 代码 和 链接(http://x)。 引用 标题", cue.whisper)
        assertEquals(cue, got.last()) // 紧跟在欣喜指令后面
        assertEquals(Triple(AffectiveState.Success, StageAction.Happy, "wave_hello"), shape()[shape().size - 2])
        assertEquals(AffectiveState.Success, cue.state)
        assertEquals(StageAction.Happy, cue.action) // 沿用上一条的姿态
        assertNull(cue.motion)
        assertEquals(5200L, StageMood.REPLY_WHISPER_MS)
    }

    @Test
    fun replyWhisper_truncatesWithTwoPassesLikeDesktop() {
        // 第一道 240 字（latest_assistant_reply_text），第二道 96 字（sync_reply_emotion_and_whisper），超了加 "..."
        assertEquals("啊".repeat(96), replyWhisperOf("啊".repeat(96), emptyList()))
        assertEquals("啊".repeat(96) + "...", replyWhisperOf("啊".repeat(97), emptyList()))
        assertEquals("啊".repeat(96) + "...", replyWhisperOf("啊".repeat(300), emptyList()))
        // 原文 110 字里 20 个是 *：清洗后 90 字，两道都不加 "..."（只按原文长度判断一道的话会加）
        assertEquals("好".repeat(90), replyWhisperOf("**".repeat(10) + "好".repeat(90), emptyList()))
        // 按码点数字：emoji 算一个
        assertEquals("😀".repeat(96) + "...", replyWhisperOf("😀".repeat(100), emptyList()))
        // 开头的空白不留，中间连续空白（含 \t、全角空格）只留一个
        assertEquals("a b", cleanReplyForSpeechOrWhisper("  \n a \t　 b  ", 96))
        // 只有符号和空白：没有轻语
        assertNull(replyWhisperOf("**  ``` \n", emptyList()))

        // 走一遍 StageMood：长回复截成 96 字 + "..."
        val long = "这是一段很长的回复。".repeat(30)
        val s = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), text = long)
        feedAfter(0.1, s)
        feedAfter(1.0, s.copy(finished = done(TurnOutcome.COMPLETED)))
        val whisper = got.last().whisper!!
        assertEquals(long.substring(0, 96) + "...", whisper)
    }

    @Test
    fun replyWhisper_takesLastAssistantSegment() {
        // 电脑端每调一次工具就把助手消息切成新的一条，轻语取最后一条非空的（mod.rs:1135-1147、2437）
        var s = TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), text = "我先看一下文件。")
        feedAfter(0.1, s)
        s = s.copy(tools = listOf(tool("c1", "read_file")), state = TurnState.RunningTool(1u, "read_file"))
        feedAfter(1.0, s)
        s = s.copy(tools = listOf(tool("c1", "read_file", ToolPhase.SUCCEEDED)), text = s.text + "看完了：一切正常。", state = TurnState.Streaming(2u))
        feedAfter(1.0, s)
        feedAfter(1.0, s.copy(finished = done(TurnOutcome.COMPLETED)))
        assertEquals("看完了：一切正常。", got.last().whisper)

        // 最后一段是空的（调完工具就结束了）：往前取上一段
        StageMood.resetForTest { nanos }
        got.clear()
        var u = TurnUiState(turnId = "t2", state = TurnState.Streaming(1u), text = "结论写在笔记里了。")
        feedAfter(0.1, u)
        u = u.copy(tools = listOf(tool("w1", "write_file", ToolPhase.SUCCEEDED)))
        feedAfter(1.0, u)
        feedAfter(1.0, u.copy(finished = done(TurnOutcome.COMPLETED)))
        assertEquals("结论写在笔记里了。", got.last().whisper)

        // 整轮没有正文：不发
        StageMood.resetForTest { nanos }
        got.clear()
        val e = TurnUiState(turnId = "t3", state = TurnState.Streaming(1u), tools = listOf(tool("x1", "list_dir", ToolPhase.SUCCEEDED)))
        feedAfter(0.1, e)
        feedAfter(1.0, e.copy(finished = done(TurnOutcome.COMPLETED)))
        assertTrue(got.none { it.whisper != null })
    }

    @Test
    fun replyWhisper_notInZen_notOnErrorOrCancel() {
        // 静谧：不发
        StageMood.setZen(true)
        got.clear()
        val z = TurnUiState(turnId = "z", state = TurnState.Streaming(1u), text = "安静地回答")
        feedAfter(0.1, z)
        feedAfter(1.0, z.copy(finished = done(TurnOutcome.COMPLETED)))
        assertTrue(got.isEmpty())
        StageMood.setZen(false)

        // 出错、取消、步数上限：不发
        val bad = listOf(done(TurnOutcome.FAILED, ErrorView("HTTP_402", "余额不足")), done(TurnOutcome.CANCELLED), done(TurnOutcome.STEP_LIMIT))
        for ((i, fin) in bad.withIndex()) {
            got.clear()
            val s = TurnUiState(turnId = "f$i", state = TurnState.Streaming(1u), text = "这段回复不会变成轻语")
            feedAfter(1.0, s)
            feedAfter(1.0, s.copy(finished = fin))
            assertTrue("${fin.outcome}", got.none { it.whisper != null })
        }

        // 切走（feed(null)）：不发
        got.clear()
        feedAfter(1.0, TurnUiState(turnId = "d", state = TurnState.Streaming(1u), text = "说到一半"))
        feedAfter(1.0, null)
        assertTrue(got.none { it.whisper != null })
    }

    @Test
    fun longGapWithoutEntries_catchesUpInSegments() {
        feedAfter(0.1, TurnUiState(turnId = "t1", state = TurnState.Streaming(1u), text = "好的", finished = done(TurnOutcome.COMPLETED)))
        assertEquals(AffectiveState.Success, StageMood.state.value)
        // 5 秒里没有任何入口：下一次入口先按 ≤ 0.25 秒一段推进到当前时刻（一次只推 0.25 秒的话欣喜还在）
        advance(5.0)
        assertEquals(AffectiveModulation.ZERO, StageMood.modulation())
        assertEquals(AffectiveState.Idle, StageMood.state.value)
    }
}
