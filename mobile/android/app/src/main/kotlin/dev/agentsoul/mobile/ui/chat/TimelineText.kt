package dev.agentsoul.mobile.ui.chat

import dev.agentsoul.mobile.core.SoulException

/** 时间轴调用的结果：value 和 error 二选一；stale = 确认令牌作废（过期、用过、中间又说了话），要重新预览。 */
data class TtResult<T>(val value: T?, val error: String?, val stale: Boolean)

/** 时间轴相关错误的中文说法（UI-CONTRACT §1.19 A 规则）。 */
fun ttDescribe(e: SoulException): String = when {
    e is SoulException.Busy -> "这个会话有回合在跑，或者正在换气：等它结束再来"
    e is SoulException.ReadOnly -> "现在是只读状态：可以看时间轴和对比，不能打书签或回溯"
    e is SoulException.NotFound -> "这个检查点已经不在了：刷新一下时间轴"
    e is SoulException.Gate && e.code == "REWIND_STALE" -> "中间有了新内容，这次确认作废了：请重新确认"
    e is SoulException.Invalid && e.code == "REWIND_TOKEN_INVALID" -> "确认已过期或已经用过：请重新确认"
    else -> dev.agentsoul.mobile.ui.describe(e)
}

/**
 * 检查点时间轴（U-24，UI-CONTRACT §1.19 A）的纯文字规则：种类、原因、数字的说法。界面和单测共用。
 * iOS TimelineText.swift、鸿蒙 TimelineText.ets 是同一套。
 */
object TimelineText {
    /** 检查点种类的中文名：bookmark / safety / compaction / base。认不出的原样。 */
    fun kindLabel(kind: String): String = when (kind) {
        "bookmark" -> "书签"
        "safety" -> "保护点"
        "compaction" -> "换气"
        "base" -> "会话开头"
        else -> kind
    }

    /** 原因的中文说法。manual / pre-rewind-safety / watermark，其余原样。 */
    fun reasonLabel(reason: String): String = when (reason) {
        "manual" -> "手动"
        "pre-rewind-safety" -> "回溯前自动保护"
        "watermark" -> "到水位自动换气"
        "" -> ""
        else -> reason
    }

    /** 一行标题：有 label 用 label，没有就用种类名。 */
    fun title(kind: String, label: String): String = label.trim().ifEmpty { kindLabel(kind) }

    /** 「N 帧 · 约 T token」。 */
    fun statLine(frames: Long, tokens: Long): String = "$frames 帧 · 约 ${compactNum(tokens)} token"

    /** 带正负号的差值：+12 / −3 / 0（负号用 U+2212「−」）。 */
    fun signed(n: Long): String = when {
        n > 0 -> "+${compactNum(n)}"
        n < 0 -> "−${compactNum(-n)}"
        else -> "0"
    }

    /** 1234567 → 1.23M；45678 → 45.7K；其余原样。 */
    fun compactNum(n: Long): String = when {
        n >= 1_000_000 -> String.format(java.util.Locale.ROOT, "%.2fM", n / 1_000_000.0)
        n >= 1_000 -> String.format(java.util.Locale.ROOT, "%.1fK", n / 1_000.0)
        else -> n.toString()
    }

    /** 种类计数 Map 的一行：「user 3 · assistant 2」，按次数降序、同次数按名字。空的给「无」。 */
    fun kindsLine(m: Map<String, Long>): String =
        m.entries.filter { it.value > 0 }.sortedWith(compareByDescending<Map.Entry<String, Long>> { it.value }.thenBy { it.key })
            .joinToString(" · ") { "${frameKindLabel(it.key)} ${it.value}" }
            .ifEmpty { "无" }

    /** 帧类型的中文名（对比里列出来用）。 */
    fun frameKindLabel(kind: String): String = when (kind) {
        "user" -> "用户"
        "assistant" -> "回复"
        "tool_call" -> "工具调用"
        "tool_result" -> "工具结果"
        "summary" -> "检查点"
        "event" -> "事件"
        "error" -> "错误"
        "system" -> "系统"
        else -> kind
    }

    /** 回溯预览的确认文字。 */
    fun rewindConfirm(title: String, hiddenFrames: Long, hiddenTokens: Long): String =
        "回溯到「$title」：之后的 $hiddenFrames 帧（约 ${compactNum(hiddenTokens)} token）会被跳过，不再进模型的上下文。" +
            "原话一帧不删，还能检索、导出；回溯前会自动打一个保护点，随时可以撤销。"

    /** 对话里回溯分隔线的文字。 */
    fun rewindDivider(label: String, hiddenFrames: Long): String =
        "回溯到「${label.trim().ifEmpty { "检查点" }}」（跳过 $hiddenFrames 帧）"
}
