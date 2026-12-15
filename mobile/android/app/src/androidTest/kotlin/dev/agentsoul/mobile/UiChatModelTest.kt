package dev.agentsoul.mobile

import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.agentsoul.mobile.core.FrameView
import dev.agentsoul.mobile.ui.chat.ChatItem
import dev.agentsoul.mobile.ui.chat.MdAlign
import dev.agentsoul.mobile.ui.chat.MdBlock
import dev.agentsoul.mobile.ui.chat.MdSpan
import dev.agentsoul.mobile.ui.chat.TokKind
import dev.agentsoul.mobile.ui.chat.ToolCallView
import dev.agentsoul.mobile.ui.chat.ToolStatus
import dev.agentsoul.mobile.ui.chat.groupFrames
import dev.agentsoul.mobile.ui.chat.highlightLine
import dev.agentsoul.mobile.ui.chat.parseInline
import dev.agentsoul.mobile.ui.chat.parseMarkdown
import dev.agentsoul.mobile.ui.chat.toolGroupSummary
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** 对话区的纯逻辑：Markdown 解析、行内样式、代码高亮、工具帧分组。不碰引擎。 */
@RunWith(AndroidJUnit4::class)
class UiChatModelTest {

    @Test
    fun blocks() {
        val md = """
            # 标题
            第一段
            接着一行

            - 甲
            - 乙
            1. 一
            > 引用一
            > 引用二
            ---
            | 名 | 数 |
            |:--|--:|
            | a | 1 |
            | b |
            ```kotlin
            val x = 1
            ```
        """.trimIndent()
        val b = parseMarkdown(md)
        assertEquals(MdBlock.Heading(1, "标题"), b[0])
        assertEquals(MdBlock.Paragraph("第一段\n接着一行"), b[1])
        assertEquals(MdBlock.ListItem(false, "•", "甲", 0), b[2])
        assertEquals(MdBlock.ListItem(false, "•", "乙", 0), b[3])
        assertEquals(MdBlock.ListItem(true, "1.", "一", 0), b[4])
        assertEquals(MdBlock.Quote("引用一\n引用二"), b[5])
        assertEquals(MdBlock.Rule, b[6])
        val t = b[7] as MdBlock.Table
        assertEquals(listOf("名", "数"), t.header)
        assertEquals(listOf(MdAlign.Left, MdAlign.Right), t.aligns)
        assertEquals(listOf(listOf("a", "1"), listOf("b", "")), t.rows)
        assertEquals(MdBlock.Code("kotlin", "val x = 1", closed = true), b[8])
        assertEquals(9, b.size)
    }

    @Test
    fun streamingUnclosedFenceIsCodeToEnd() {
        val b = parseMarkdown("看这个：\n```rust\nfn main() {\n  let a = 1;")
        assertEquals(MdBlock.Paragraph("看这个："), b[0])
        assertEquals(MdBlock.Code("rust", "fn main() {\n  let a = 1;", closed = false), b[1])
    }

    @Test
    fun inlineSpans() {
        assertEquals(
            listOf(MdSpan("普通 "), MdSpan("粗", bold = true), MdSpan(" 和 "), MdSpan("斜", italic = true), MdSpan(" "), MdSpan("code", code = true), MdSpan(" "), MdSpan("删", strike = true), MdSpan(" "), MdSpan("链", link = "https://example.com")),
            parseInline("普通 **粗** 和 *斜* `code` ~~删~~ [链](https://example.com)"),
        )
        // 没闭合的标记按原文显示（流式途中）
        assertEquals(listOf(MdSpan("半截 **粗")), parseInline("半截 **粗"))
        // snake_case 里的下划线不算斜体
        assertEquals(listOf(MdSpan("tool_log_read 和 a_b_c")), parseInline("tool_log_read 和 a_b_c"))
    }

    @Test
    fun highlight() {
        val toks = highlightLine("fn main() { let s = \"hi\"; // 注释", "rust")
        assertTrue(toks.any { it.kind == TokKind.Keyword && it.text == "fn" })
        assertTrue(toks.any { it.kind == TokKind.Str && it.text == "\"hi\"" })
        assertTrue(toks.any { it.kind == TokKind.Comment && it.text == "// 注释" })
        assertEquals("fn main() { let s = \"hi\"; // 注释", toks.joinToString("") { it.text })
        assertTrue(highlightLine("x = 1  # c", "python").last().kind == TokKind.Comment)
    }

    private fun f(seq: Int, kind: String, text: String = "", tool: String? = null, sub: String? = null) =
        FrameView(seq.toULong(), kind, sub, 0u, text, null, 0u, false, tool, false)

    @Test
    fun toolFramesGrouped() {
        val items = groupFrames(
            listOf(
                f(1, "session"),
                f(2, "user", "查一下"),
                f(3, "tool_call", "{q}", "echo_search"),
                f(4, "tool_call", "{r}", "tool_log_read"),
                f(5, "tool_result", "找到 3 条", "echo_search"),
                f(6, "tool_result", "日志", "tool_log_read"),
                f(7, "assistant", ""),
                f(8, "assistant", "好了"),
                f(9, "tool_call", "{x}", "ask_user"),
                f(10, "event", "到上限", sub = "step-limit"),
                f(11, "event", "别的", sub = "other"),
                // 换气（§1.11）：检查点 summary 帧和一行 event 要显示；别的 summary 不显示
                f(12, "summary", "检查点正文", sub = "native-checkpoint"),
                f(13, "event", "整理了 40 帧", sub = "huanqi-native-compact"),
                f(14, "summary", "旧式摘要", sub = "other"),
                // 过程熔断（§1.12）
                f(15, "event", "思考复读，已掐断", sub = "huanqi-break"),
            ),
        )
        assertEquals(listOf("f2", "t3", "f8", "t9", "f10", "f12", "f13", "f15"), items.map { it.key })
        val g = items[1] as ChatItem.Tools
        assertEquals(listOf("echo_search", "tool_log_read"), g.calls.map { it.name })
        assertEquals(listOf("找到 3 条", "日志"), g.calls.map { it.result })
        // 帧号留着，给「展开全文」按帧回读原文
        assertEquals(listOf(3uL, 4uL), g.calls.map { it.callSeq })
        assertEquals(listOf(5uL, 6uL), g.calls.map { it.resultSeq })
        // 历史里只有调用没有结果：不显示成「运行中」
        assertEquals(ToolStatus.Done, (items[3] as ChatItem.Tools).calls.single().status)
    }

    /** U-24：被回溯跳过的帧照常分组、带上标记（界面画灰）；回溯控制帧有 RewindMark 才显示成分隔线。 */
    @Test
    fun rewoundFramesAndRewindDivider() {
        val mark = dev.agentsoul.mobile.core.RewindMark("cp_1", "定稿前", 3u, "cp_2")
        val items = groupFrames(
            listOf(
                f(2, "user", "第一句"),
                f(3, "assistant", "回一"),
                f(4, "user", "第二句").copy(rewoundAway = true),
                f(5, "tool_call", "{q}", "echo_search").copy(rewoundAway = true),
                f(6, "tool_result", "找到", "echo_search").copy(rewoundAway = true),
                f(7, "rewind").copy(rewind = mark),
                f(8, "rewind"),
                f(9, "user", "重来"),
            ),
        )
        assertEquals(listOf("f2", "f3", "f4", "t5", "f7", "f9"), items.map { it.key })
        assertEquals(true, (items[2] as ChatItem.Single).frame.rewoundAway)
        assertEquals(true, (items[3] as ChatItem.Tools).away)
        assertEquals(false, (items[1] as ChatItem.Single).frame.rewoundAway)
        assertEquals("回溯到「定稿前」（跳过 3 帧）", dev.agentsoul.mobile.ui.chat.TimelineText.rewindDivider(mark.label, mark.hiddenFrames.toLong()))
    }

    private fun s(id: String, updated: Long, title: String? = null) =
        dev.agentsoul.mobile.core.SessionSummary(id, "00000000-0000-0000-0000-000000000000", title, 0u, updated.toULong(), 1u, false, false, null)

    @Test
    fun sessionOrderPinnedThenStarredThenRecent() {
        val list = listOf(s("a", 10), s("b", 30), s("c", 20), s("d", 40))
        val meta = dev.agentsoul.mobile.ui.chat.SessionMeta(pinned = setOf("c"), starred = setOf("a"), titles = mapOf("b" to "改过的名字"))
        assertEquals(listOf("c", "a", "d", "b"), dev.agentsoul.mobile.ui.chat.SessionPrefs.order(list, meta).map { it.sessionId })
        assertEquals("改过的名字", meta.title(s("b", 0, "原名")))
        assertEquals("原名", meta.title(s("x", 0, "原名")))
        assertEquals("会话 x", meta.title(s("x", 0)))
    }

    @Test
    fun groupSummary() {
        val ok = ToolCallView("a", "", "r", ToolStatus.Ok, 400)
        val slow = ToolCallView("b", "", "r", ToolStatus.Ok, 1300)
        assertEquals("执行耗时 1.7s · 2 次工具调用", toolGroupSummary(listOf(ok, slow)))
        assertEquals("执行耗时 400ms · 2 次工具调用（1 异常）", toolGroupSummary(listOf(ok, ok.copy(status = ToolStatus.Err, durationMs = null))))
        assertEquals("正在执行工具 · 2 次调用（进行中 1）", toolGroupSummary(listOf(ok, ok.copy(status = ToolStatus.Running))))
        assertEquals("执行耗时 已完成 · 1 次工具调用", toolGroupSummary(listOf(ToolCallView("c", "", null, ToolStatus.Done, null))))
    }
}
