// 会话列表的纯规则（U-07，照电脑端 v4.2.4 workspace/left_rail.rs 的 DEFAULT_VISIBLE_LIMIT 和 format_relative_time）：
// - 默认只列前 10 条，其余收进「展开更多（N）」；搜索时全部列出；
// - 每行右侧一个低饱和的相对时间：刚刚 / 5m / 7h / 2d / 3mo / 1y。
// 安卓 SessionListRules.kt、iOS SessionListRules.swift 是同一套。

/** 默认显示的条数。 */
export const SESSION_VISIBLE_LIMIT: number = 10;

/** 折叠后要显示的条数：搜索中或已展开时全部显示。 */
export function sessionVisibleCount(total: number, showAll: boolean, searching: boolean): number {
  if (showAll || searching) {
    return total;
  }
  return Math.min(total, SESSION_VISIBLE_LIMIT);
}

/** 要不要出「展开更多 / 收起」那一行。 */
export function sessionHasFoldToggle(total: number, searching: boolean): boolean {
  return !searching && total > SESSION_VISIBLE_LIMIT;
}

/** 「展开更多 / 收起」的文字。 */
export function sessionFoldLabel(total: number, showAll: boolean): string {
  return showAll ? '收起' : `展开更多（${total - SESSION_VISIBLE_LIMIT}）`;
}

/** 相对时间。tsMs、nowMs 都是毫秒；时间戳为 0 时返回空串；时间在将来（时钟往回拨过）按「刚刚」。 */
export function sessionRelativeTime(tsMs: number, nowMs: number): string {
  if (tsMs <= 0) {
    return '';
  }
  const sec: number = nowMs > tsMs ? Math.floor((nowMs - tsMs) / 1000) : 0;
  const day: number = 86400;
  if (sec < 60) {
    return '刚刚';
  }
  if (sec < 3600) {
    return `${Math.floor(sec / 60)}m`;
  }
  if (sec < day) {
    return `${Math.floor(sec / 3600)}h`;
  }
  if (sec < day * 30) {
    return `${Math.floor(sec / day)}d`;
  }
  if (sec < day * 365) {
    return `${Math.floor(sec / (day * 30))}mo`;
  }
  return `${Math.floor(sec / (day * 365))}y`;
}
