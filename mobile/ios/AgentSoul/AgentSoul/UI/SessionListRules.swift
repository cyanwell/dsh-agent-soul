import Foundation

/// 会话列表的纯规则（U-07，照电脑端 v4.2.4 `workspace/left_rail.rs` 的 DEFAULT_VISIBLE_LIMIT 和 format_relative_time）：
/// - 默认只列前 10 条，其余收进「展开更多（N）」；搜索时全部列出；
/// - 每行右侧一个低饱和的相对时间：刚刚 / 5m / 7h / 2d / 3mo / 1y。
/// 安卓 SessionListRules.kt、鸿蒙 SessionListRules.ets 是同一套。
enum SessionListRules {
    /// 默认显示的条数。
    static let visibleLimit = 10

    /// 折叠后要显示的条数：搜索中或已展开时全部显示。
    static func visibleCount(total: Int, showAll: Bool, searching: Bool) -> Int {
        if showAll || searching { return total }
        return min(total, visibleLimit)
    }

    /// 要不要出「展开更多 / 收起」那一行。
    static func hasFoldToggle(total: Int, searching: Bool) -> Bool {
        !searching && total > visibleLimit
    }

    /// 「展开更多 / 收起」的文字。
    static func foldLabel(total: Int, showAll: Bool) -> String {
        showAll ? "收起" : "展开更多（\(total - visibleLimit)）"
    }

    /// 相对时间。tsMs、nowMs 都是毫秒；时间戳为 0 时返回空串；时间在将来（时钟往回拨过）按「刚刚」。
    static func relativeTime(_ tsMs: UInt64, nowMs: UInt64) -> String {
        if tsMs == 0 { return "" }
        let sec = nowMs > tsMs ? (nowMs - tsMs) / 1000 : 0
        let day: UInt64 = 86_400
        if sec < 60 { return "刚刚" }
        if sec < 3600 { return "\(sec / 60)m" }
        if sec < day { return "\(sec / 3600)h" }
        if sec < day * 30 { return "\(sec / day)d" }
        if sec < day * 365 { return "\(sec / (day * 30))mo" }
        return "\(sec / (day * 365))y"
    }

    /// 当前时刻（毫秒）。
    static func nowMs() -> UInt64 {
        UInt64(max(0, Date().timeIntervalSince1970 * 1000))
    }
}
