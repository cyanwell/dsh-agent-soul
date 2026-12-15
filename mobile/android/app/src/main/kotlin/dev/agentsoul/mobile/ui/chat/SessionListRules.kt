package dev.agentsoul.mobile.ui.chat

/**
 * 会话列表的纯规则（U-07，照电脑端 v4.2.4 `workspace/left_rail.rs` 的 DEFAULT_VISIBLE_LIMIT 和 format_relative_time）：
 * - 默认只列前 10 条，其余收进「展开更多（N）」；搜索时全部列出；
 * - 每行右侧一个低饱和的相对时间：刚刚 / 5m / 7h / 2d / 3mo / 1y。
 * iOS SessionListRules.swift、鸿蒙 SessionListRules.ets 是同一套。
 */
object SessionListRules {
    /** 默认显示的条数。 */
    const val VISIBLE_LIMIT = 10

    /** 折叠后要显示的条数：搜索中或已展开时全部显示。 */
    fun visibleCount(total: Int, showAll: Boolean, searching: Boolean): Int =
        if (showAll || searching) total else minOf(total, VISIBLE_LIMIT)

    /** 要不要出「展开更多 / 收起」那一行。 */
    fun hasFoldToggle(total: Int, searching: Boolean): Boolean = !searching && total > VISIBLE_LIMIT

    /** 「展开更多 / 收起」的文字。 */
    fun foldLabel(total: Int, showAll: Boolean): String =
        if (showAll) "收起" else "展开更多（${total - VISIBLE_LIMIT}）"

    /** 相对时间。tsMs、nowMs 都是毫秒；时间戳为 0 时返回空串；时间在将来（时钟往回拨过）按「刚刚」。 */
    fun relativeTime(tsMs: Long, nowMs: Long): String {
        if (tsMs <= 0L) return ""
        val sec = if (nowMs > tsMs) (nowMs - tsMs) / 1000 else 0L
        val day = 86_400L
        return when {
            sec < 60 -> "刚刚"
            sec < 3600 -> "${sec / 60}m"
            sec < day -> "${sec / 3600}h"
            sec < day * 30 -> "${sec / day}d"
            sec < day * 365 -> "${sec / (day * 30)}mo"
            else -> "${sec / (day * 365)}y"
        }
    }
}
