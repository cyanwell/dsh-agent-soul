//! 检索的时间意图（移植电脑端 v4.2.0 `src/db/echo-temporal.mjs` 的 `extractTemporalQuerySpec` / `computeBitemporalBoost`，
//! 对齐 v4.2.4 差距 K-12）。纯函数：解析中英文的绝对 / 相对时间和排序意图，给落在时间窗里的命中有界加分。
//!
//! 和电脑端的差别：
//! - 日界线按**本地时区**算（电脑端按 UTC，在东八区「昨天」会偏 8 小时）。为了测试可复现，偏移量由调用方传入。
//! - 中文多认几种常见说法：「今天」「三天前」「两周前」，以及「最近三天」这类。
//! - 手机的单元只有一个时间（帧或账本行的时间），当事件时间用；没有记录时间这一维，所以只用 eventHit 那一档加分。
//! - 电脑端的冲突证据链（`computeBitemporalConflictProvenance`）依赖《墨》废止链（K-09，作者冻结了），这里不移植。

use chrono::{Datelike, Duration, NaiveDate, TimeZone, Utc};
use regex::Regex;
use std::sync::OnceLock;

const DAY: i64 = 86_400_000;
/// 「之前 / 之后」没有另一端时用的极远时间（同电脑端的 ±8.64e15）。
const FAR: i64 = 8_640_000_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// 毫秒时间戳，闭区间。
    pub start_ms: i64,
    pub end_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Latest,
    Earliest,
    Chronological,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemporalSpec {
    pub window: Option<Window>,
    /// 查询里出现的绝对日期（按出现先后）。
    pub anchors: Vec<Window>,
    pub direction: Option<Direction>,
    pub relative: bool,
    pub has_temporal: bool,
    /// 查询里表达时间的那些片段（检索词面时去掉，免得「昨天」这样的字眼拉低词面分）。
    pub phrases: Vec<String>,
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).expect("正则写错了"))
}

fn month_of(name: &str) -> Option<u32> {
    let n = name.to_lowercase();
    let m = match n.get(..3)? {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    Some(m)
}

fn zh_num(s: &str) -> Option<i64> {
    if let Ok(n) = s.parse::<i64>() {
        return Some(n);
    }
    let digit = |c: char| "零一二三四五六七八九".find(c).map(|i| (i / 3) as i64).or(if c == '两' { Some(2) } else { None });
    let cs: Vec<char> = s.chars().collect();
    match cs.as_slice() {
        [c] if *c == '十' => Some(10),
        [c] => digit(*c),
        ['十', b] => Some(10 + digit(*b)?),
        [a, '十'] => Some(digit(*a)? * 10),
        [a, '十', b] => Some(digit(*a)? * 10 + digit(*b)?),
        _ => None,
    }
}

/// 本地时区的某天零点（毫秒）。
fn local_midnight(date: NaiveDate, offset_ms: i64) -> i64 {
    Utc.from_utc_datetime(&date.and_hms_opt(0, 0, 0).expect("零点总是合法")).timestamp_millis() - offset_ms
}

fn local_date(now_ms: i64, offset_ms: i64) -> NaiveDate {
    Utc.timestamp_millis_opt(now_ms + offset_ms).single().map(|d| d.date_naive()).unwrap_or_default()
}

fn day_window(date: NaiveDate, offset_ms: i64) -> Window {
    let s = local_midnight(date, offset_ms);
    Window { start_ms: s, end_ms: s + DAY - 1 }
}

fn month_window(y: i32, m: u32, offset_ms: i64) -> Option<Window> {
    let first = NaiveDate::from_ymd_opt(y, m, 1)?;
    let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(y, m + 1, 1)? };
    Some(Window { start_ms: local_midnight(first, offset_ms), end_ms: local_midnight(next, offset_ms) - 1 })
}

struct Found {
    start: usize,
    window: Window,
    text: String,
}

fn absolute_dates(text: &str, now_ms: i64, offset_ms: i64) -> Vec<Found> {
    static ISO: OnceLock<Regex> = OnceLock::new();
    static SLASH: OnceLock<Regex> = OnceLock::new();
    static ZH: OnceLock<Regex> = OnceLock::new();
    static ZH_MONTH: OnceLock<Regex> = OnceLock::new();
    static EN_MONTH: OnceLock<Regex> = OnceLock::new();
    static LAST_MONTH_NAME: OnceLock<Regex> = OnceLock::new();
    let mut out = Vec::new();
    // 不用 \b：Rust 的 \b 认 Unicode，「从2026-11-01」里汉字和数字之间不算词边界。改成手动看两边不是数字
    let digit_at = |i: usize, before: bool| if before { text[..i].chars().next_back() } else { text[i..].chars().next() }.is_some_and(|c| c.is_ascii_digit());
    for r in [re(&ISO, r"(\d{4})-(\d{1,2})-(\d{1,2})"), re(&SLASH, r"(\d{4})/(\d{1,2})/(\d{1,2})"), re(&ZH, r"(\d{4})年(\d{1,2})月(\d{1,2})[日号]?")] {
        for c in r.captures_iter(text) {
            let whole = c.get(0).expect("整段总在");
            if digit_at(whole.start(), true) || digit_at(whole.end(), false) {
                continue;
            }
            let (Ok(y), Ok(m), Ok(d)) = (c[1].parse::<i32>(), c[2].parse::<u32>(), c[3].parse::<u32>()) else { continue };
            if let Some(date) = NaiveDate::from_ymd_opt(y, m, d) {
                out.push(Found { start: whole.start(), window: day_window(date, offset_ms), text: whole.as_str().to_string() });
            }
        }
    }
    // 「2026年11月」这种只到月的（后面不跟日）
    for c in re(&ZH_MONTH, r"(\d{4})年(\d{1,2})月").captures_iter(text) {
        let whole = c.get(0).expect("整段总在");
        if text[whole.end()..].chars().next().is_some_and(|ch| ch.is_ascii_digit()) {
            continue;
        }
        if let (Ok(y), Ok(m)) = (c[1].parse::<i32>(), c[2].parse::<u32>())
            && let Some(w) = month_window(y, m, offset_ms)
        {
            out.push(Found { start: whole.start(), window: w, text: whole.as_str().to_string() });
        }
    }
    for c in re(&EN_MONTH, r"(?i)\b(january|jan|february|feb|march|mar|april|apr|may|june|jun|july|jul|august|aug|september|sept?|october|oct|november|nov|december|dec)\s+(\d{4})\b").captures_iter(text) {
        if let (Some(m), Ok(y)) = (month_of(&c[1]), c[2].parse::<i32>())
            && let Some(w) = month_window(y, m, offset_ms)
        {
            let whole = c.get(0).expect("整段总在");
            out.push(Found { start: whole.start(), window: w, text: whole.as_str().to_string() });
        }
    }
    // 「last May」：相对今天往前找最近的那个五月，占整个月
    let today = local_date(now_ms, offset_ms);
    for c in re(&LAST_MONTH_NAME, r"(?i)\blast\s+(january|jan|february|feb|march|mar|april|apr|may|june|jun|july|jul|august|aug|september|sept?|october|oct|november|nov|december|dec)\b").captures_iter(text) {
        let Some(m) = month_of(&c[1]) else { continue };
        let y = if m >= today.month() { today.year() - 1 } else { today.year() };
        if let Some(w) = month_window(y, m, offset_ms) {
            let whole = c.get(0).expect("整段总在");
            out.push(Found { start: whole.start(), window: w, text: whole.as_str().to_string() });
        }
    }
    out.sort_by_key(|f| f.start);
    out
}

/// 解析查询里的时间意图。`now_ms` 是当前时刻，`offset_ms` 是本地时区相对 UTC 的偏移（东八区 = 8 × 3600 × 1000）。
pub fn extract(query: &str, now_ms: i64, offset_ms: i64) -> TemporalSpec {
    static BETWEEN: OnceLock<Regex> = OnceLock::new();
    static BEFORE_AFTER_EN: OnceLock<Regex> = OnceLock::new();
    static BEFORE_AFTER_ZH: OnceLock<Regex> = OnceLock::new();
    static AGO_EN: OnceLock<Regex> = OnceLock::new();
    static AGO_ZH: OnceLock<Regex> = OnceLock::new();
    static N_AGO_ZH: OnceLock<Regex> = OnceLock::new();
    static RECENT_N_ZH: OnceLock<Regex> = OnceLock::new();
    static DIR_CHRONO: OnceLock<Regex> = OnceLock::new();
    static DIR_LATEST: OnceLock<Regex> = OnceLock::new();
    static DIR_EARLIEST: OnceLock<Regex> = OnceLock::new();
    static RELATIVE: OnceLock<Regex> = OnceLock::new();

    let low = query.to_lowercase();
    let dates = absolute_dates(query, now_ms, offset_ms);
    let mut phrases: Vec<String> = dates.iter().map(|d| d.text.clone()).collect();
    let mut window = dates.first().map(|d| d.window);
    if dates.len() >= 2 && re(&BETWEEN, r"\bbetween\b|介于|从.{0,12}到").is_match(&low) {
        window = Some(Window { start_ms: dates[0].window.start_ms.min(dates[1].window.start_ms), end_ms: dates[0].window.end_ms.max(dates[1].window.end_ms) });
    }
    let before_after = re(&BEFORE_AFTER_EN, r"(?i)\b(before|after)\s+(.+?)(?:[?.!,]|$)").captures(query).or_else(|| re(&BEFORE_AFTER_ZH, r"(之前|之后|以前|以后)").captures(query));
    let is_before = before_after.as_ref().map(|c| matches!(c[1].to_lowercase().as_str(), "before" | "之前" | "以前"));
    if let (Some(b), Some(anchor)) = (is_before, dates.first()) {
        window = Some(if b { Window { start_ms: -FAR, end_ms: anchor.window.start_ms - 1 } } else { Window { start_ms: anchor.window.end_ms + 1, end_ms: FAR } });
    }

    let today = local_date(now_ms, offset_ms);
    let ago_en = re(&AGO_EN, r"\b(today|yesterday|last week|last month|last year|(\w+)\s+(days?|weeks?|months?|years?)\s+ago)\b").captures(&low);
    let ago_zh = re(&AGO_ZH, r"(今天|昨天|前天|上周|上个?星期|上个月|去年|前(\d+|[一二两三四五六七八九十]{1,3})(天|周|个月|月|年))").captures(query);
    let n_ago_zh = re(&N_AGO_ZH, r"(\d+|[一二两三四五六七八九十]{1,3})(天|周|个?星期|个月|年)(?:前|以前|之前)").captures(query);
    let recent_n_zh = re(&RECENT_N_ZH, r"最近(\d+|[一二两三四五六七八九十]{1,3})(天|周|个?星期|个月|年)").captures(query);
    let unit_ms = |unit: &str| if unit.contains("week") || unit.contains('周') || unit.contains("星期") { 7 * DAY } else if unit.contains("month") || unit.contains('月') { 30 * DAY } else if unit.contains("year") || unit.contains('年') { 365 * DAY } else { DAY };
    let ago_hit = ago_en.is_some() || ago_zh.is_some() || n_ago_zh.is_some() || recent_n_zh.is_some();
    if window.is_none() && ago_hit {
        let mut set = |w: Window, phrase: &str| {
            window = Some(w);
            phrases.push(phrase.to_string());
        };
        if let Some(c) = &ago_zh {
            let tok = &c[1];
            match tok {
                "今天" => set(day_window(today, offset_ms), tok),
                "昨天" => set(day_window(today - Duration::days(1), offset_ms), tok),
                "前天" => set(day_window(today - Duration::days(2), offset_ms), tok),
                "上周" | "上星期" | "上个星期" => {
                    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64) - Duration::days(7);
                    let s = local_midnight(monday, offset_ms);
                    set(Window { start_ms: s, end_ms: s + 7 * DAY - 1 }, tok)
                }
                "上个月" => {
                    let (y, m) = if today.month() == 1 { (today.year() - 1, 12) } else { (today.year(), today.month() - 1) };
                    if let Some(w) = month_window(y, m, offset_ms) {
                        set(w, tok)
                    }
                }
                "去年" => {
                    let y = today.year() - 1;
                    if let (Some(a), Some(b)) = (NaiveDate::from_ymd_opt(y, 1, 1), NaiveDate::from_ymd_opt(y + 1, 1, 1)) {
                        set(Window { start_ms: local_midnight(a, offset_ms), end_ms: local_midnight(b, offset_ms) - 1 }, tok)
                    }
                }
                _ => {
                    let n = c.get(2).and_then(|m| zh_num(m.as_str())).unwrap_or(1);
                    let unit = c.get(3).map(|m| m.as_str()).unwrap_or("天");
                    set(Window { start_ms: now_ms - n * unit_ms(unit), end_ms: now_ms }, tok)
                }
            }
        } else if let Some(c) = n_ago_zh.as_ref().or(recent_n_zh.as_ref()) {
            let n = zh_num(&c[1]).unwrap_or(1);
            set(Window { start_ms: now_ms - n * unit_ms(&c[2]), end_ms: now_ms }, &c[0])
        } else if let Some(c) = &ago_en {
            let tok = c[1].to_string();
            match tok.as_str() {
                "today" => set(day_window(today, offset_ms), &tok),
                "yesterday" => set(day_window(today - Duration::days(1), offset_ms), &tok),
                "last week" => {
                    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64) - Duration::days(7);
                    let s = local_midnight(monday, offset_ms);
                    set(Window { start_ms: s, end_ms: s + 7 * DAY - 1 }, &tok)
                }
                "last month" => {
                    let (y, m) = if today.month() == 1 { (today.year() - 1, 12) } else { (today.year(), today.month() - 1) };
                    if let Some(w) = month_window(y, m, offset_ms) {
                        set(w, &tok)
                    }
                }
                "last year" => {
                    let y = today.year() - 1;
                    if let (Some(a), Some(b)) = (NaiveDate::from_ymd_opt(y, 1, 1), NaiveDate::from_ymd_opt(y + 1, 1, 1)) {
                        set(Window { start_ms: local_midnight(a, offset_ms), end_ms: local_midnight(b, offset_ms) - 1 }, &tok)
                    }
                }
                _ => {
                    let words = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
                    let first = c.get(2).map(|m| m.as_str()).unwrap_or("1");
                    let n = first.parse::<i64>().ok().or_else(|| words.iter().position(|w| *w == first).map(|i| i as i64 + 1)).unwrap_or(1);
                    let unit = c.get(3).map(|m| m.as_str()).unwrap_or("day");
                    set(Window { start_ms: now_ms - n * unit_ms(unit), end_ms: now_ms }, &tok)
                }
            }
        }
    }
    // 「昨天之前」这类：没有绝对日期，以相对窗口为锚。「三天之前」里的「之前」是「三天前」本身，不算
    let ago_owns_before = n_ago_zh.as_ref().is_some_and(|c| c[0].ends_with("之前") || c[0].ends_with("以前"));
    if let (Some(b), Some(w), true, false) = (is_before, window, dates.is_empty(), ago_owns_before) {
        window = Some(if b { Window { start_ms: -FAR, end_ms: w.start_ms - 1 } } else { Window { start_ms: w.end_ms + 1, end_ms: now_ms } });
    }

    let direction = if re(&DIR_CHRONO, r"\b(?:chronological(?:ly)?|order|first and last)\b|排序|先后").is_match(&low) {
        Some(Direction::Chronological)
    } else if re(&DIR_LATEST, r"\b(latest|most recent|newest|current|now)\b|最新|最近|目前|当前").is_match(&low) {
        Some(Direction::Latest)
    } else if re(&DIR_EARLIEST, r"\b(earliest|oldest|first|before)\b|最早|之前").is_match(&low) {
        Some(Direction::Earliest)
    } else {
        None
    };
    let relative = ago_hit || re(&RELATIVE, r"\b(before|after|between|how long ago)\b|之前|之后|以前|以后|多久以前").is_match(&low);
    let has_temporal = window.is_some() || !dates.is_empty() || relative || direction.is_some();
    TemporalSpec { window, anchors: dates.iter().map(|d| d.window).collect(), direction, relative, has_temporal, phrases }
}

/// 给一条命中的时间加分（电脑端 `computeBitemporalBoost` 的事件时间那一档）：落在窗口里 +0.12；问「最新」且落在窗口里再 +0.035；
/// 问「最早」、有多个日期锚点、正好是最早那个锚点的起点 +0.05。总在 [-0.08, 0.18] 之间。没有时间（`t_ms <= 0`）不加不减。
pub fn boost(t_ms: i64, spec: &TemporalSpec) -> f64 {
    if !spec.has_temporal || t_ms <= 0 {
        return 0.0;
    }
    let Some(target) = spec.window.or_else(|| spec.anchors.first().copied()) else { return 0.0 };
    let hit = t_ms >= target.start_ms && t_ms <= target.end_ms;
    let mut b: f64 = if hit { 0.12 } else { 0.0 };
    if spec.direction == Some(Direction::Latest) && spec.window.is_some() && hit {
        b += 0.035;
    }
    if spec.direction == Some(Direction::Earliest) && spec.anchors.len() > 1 && spec.anchors.iter().map(|a| a.start_ms).min() == Some(t_ms) {
        b += 0.05;
    }
    b.clamp(-0.08, 0.18)
}

/// 去掉查询里表达时间的片段，剩下的用来算词面分；去完是空的就用原文。
pub fn strip_phrases(query: &str, spec: &TemporalSpec) -> String {
    let mut q = query.to_string();
    for p in &spec.phrases {
        q = q.replacen(p.as_str(), " ", 1);
    }
    let q = q.trim();
    if q.chars().filter(|c| c.is_alphanumeric()).count() == 0 { query.to_string() } else { q.to_string() }
}

/// 本机当前的时区偏移（毫秒）。
pub fn local_offset_ms() -> i64 {
    i64::from(chrono::Local::now().offset().local_minus_utc()) * 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    const CN: i64 = 8 * 3_600_000;

    /// 2026-12-14 10:00（东八区）。
    fn now() -> i64 {
        local_midnight(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(), CN) + 10 * 3_600_000
    }

    fn day(y: i32, m: u32, d: u32) -> Window {
        day_window(NaiveDate::from_ymd_opt(y, m, d).unwrap(), CN)
    }

    #[test]
    fn relative_days_use_local_midnight() {
        let s = extract("昨天说过什么", now(), CN);
        assert_eq!(s.window, Some(day(2026, 12, 13)), "按东八区的日界线，不是 UTC");
        assert!(s.has_temporal && s.relative);
        assert_eq!(s.phrases, ["昨天"]);
        assert_eq!(extract("前天", now(), CN).window, Some(day(2026, 12, 12)));
        assert_eq!(extract("今天的计划", now(), CN).window, Some(day(2026, 12, 14)));
        assert_eq!(extract("what did we decide yesterday", now(), CN).window, Some(day(2026, 12, 13)));
        // 上周：本周一是 12-14，上周是 12-07 到 12-13
        let w = extract("上周聊的接口", now(), CN).window.unwrap();
        assert_eq!((w.start_ms, w.end_ms), (day(2026, 12, 7).start_ms, day(2026, 12, 13).end_ms));
        let m = extract("上个月", now(), CN).window.unwrap();
        assert_eq!((m.start_ms, m.end_ms), (day(2026, 11, 1).start_ms, day(2026, 11, 30).end_ms));
        let y = extract("last year", now(), CN).window.unwrap();
        assert_eq!((y.start_ms, y.end_ms), (day(2025, 1, 1).start_ms, day(2025, 12, 31).end_ms));
    }

    #[test]
    fn n_units_ago_and_recent() {
        for q in ["前3天", "三天前", "最近三天", "3 days ago", "three days ago"] {
            let w = extract(q, now(), CN).window.unwrap_or_else(|| panic!("{q} 没解析出来"));
            assert_eq!((w.start_ms, w.end_ms), (now() - 3 * DAY, now()), "{q}");
        }
        assert_eq!(extract("两周前", now(), CN).window.unwrap().start_ms, now() - 14 * DAY);
        assert_eq!(extract("三天之前说的", now(), CN).window.unwrap().start_ms, now() - 3 * DAY, "「之前」属于「三天之前」");
        assert_eq!(extract("昨天之前", now(), CN).window.unwrap().end_ms, day(2026, 12, 13).start_ms - 1);
        assert_eq!(extract("十二个月前", now(), CN).window.unwrap().start_ms, now() - 360 * DAY);
    }

    #[test]
    fn absolute_dates_ranges_and_direction() {
        let s = extract("2026-11-02 那次换气", now(), CN);
        assert_eq!(s.window, Some(day(2026, 11, 2)));
        assert_eq!(s.phrases, ["2026-11-02"]);
        assert_eq!(extract("2026年11月2日", now(), CN).window, Some(day(2026, 11, 2)));
        assert_eq!(extract("2026/11/02", now(), CN).window, Some(day(2026, 11, 2)));
        assert_eq!(extract("那天2026/11/02的", now(), CN).phrases, ["2026/11/02"], "片段不带两边的字");
        assert_eq!(extract("2026年11月2日的", now(), CN).phrases[0], "2026年11月2日");
        let mon = extract("2026年11月的记录", now(), CN).window.unwrap();
        assert_eq!((mon.start_ms, mon.end_ms), (day(2026, 11, 1).start_ms, day(2026, 11, 30).end_ms));
        let nov = extract("March 2025", now(), CN).window.unwrap();
        assert_eq!(nov.start_ms, day(2025, 3, 1).start_ms);
        let last_may = extract("last May", now(), CN).window.unwrap();
        assert_eq!(last_may.start_ms, day(2026, 5, 1).start_ms);
        let between = extract("从2026-11-01到2026-11-05之间", now(), CN).window.unwrap();
        assert_eq!((between.start_ms, between.end_ms), (day(2026, 11, 1).start_ms, day(2026, 11, 5).end_ms));
        let before = extract("2026-11-02之前", now(), CN).window.unwrap();
        assert_eq!(before.end_ms, day(2026, 11, 2).start_ms - 1);
        assert!(extract("2026-02-30", now(), CN).window.is_none(), "不存在的日子不认");
        assert_eq!(extract("最新的方案", now(), CN).direction, Some(Direction::Latest));
        assert_eq!(extract("按先后排序", now(), CN).direction, Some(Direction::Chronological));
        let plain = extract("传输层", now(), CN);
        assert!(!plain.has_temporal && plain.window.is_none());
    }

    #[test]
    fn boost_is_bounded_and_ignores_missing_time() {
        let s = extract("昨天说过什么", now(), CN);
        let inside = day(2026, 12, 13).start_ms + 3_600_000;
        assert!((boost(inside, &s) - 0.12).abs() < 1e-9);
        assert_eq!(boost(day(2026, 12, 1).start_ms, &s), 0.0);
        assert_eq!(boost(0, &s), 0.0, "没有时间不加不减");
        let latest = extract("最近三天最新的结论", now(), CN);
        assert!((boost(now() - DAY, &latest) - 0.155).abs() < 1e-9);
        assert_eq!(boost(inside, &extract("传输层", now(), CN)), 0.0);
    }

    #[test]
    fn strip_phrases_keeps_the_rest() {
        let s = extract("昨天提到的传输层", now(), CN);
        assert_eq!(strip_phrases("昨天提到的传输层", &s), "提到的传输层");
        let only = extract("昨天", now(), CN);
        assert_eq!(strip_phrases("昨天", &only), "昨天", "去完是空的就用原文");
    }
}
