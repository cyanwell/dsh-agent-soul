//! 数字格式化、阈值着色判定、热力图分档与本地时间换算（纯函数，便于单元测试）。
//!
//! 设计稿约定的显示形态：`191.4 tok/s`、`96.6%`、`$0.08`、`35.13M`、`4.11K`、`6.8s`、`用时 5:15`。

use super::models::HeatCell;

// ═════════════════════════════════════════════════════════════════════════════
// 数字格式化
// ═════════════════════════════════════════════════════════════════════════════

/// 保留至多 `max_dec` 位小数并去掉末尾的 0 与小数点：`2.40 -> 2.4`、`2.00 -> 2`。
pub fn trim_decimals(v: f64, max_dec: usize) -> String {
    let s = format!("{:.*}", max_dec, v);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// 紧凑计数：`363`、`4.11K`、`115.47K`、`35.13M`、`1.2B`（四舍五入进位时自动升级单位）。
pub fn compact_count(v: f64) -> String {
    if !v.is_finite() {
        return "--".to_string();
    }
    let neg = v < 0.0;
    let a = v.abs();
    let body = if a.round() < 1000.0 {
        format!("{}", a.round() as u64)
    } else {
        const UNITS: [(f64, &str); 4] = [(1e3, "K"), (1e6, "M"), (1e9, "B"), (1e12, "T")];
        let mut idx = 0;
        for (i, (base, _)) in UNITS.iter().enumerate() {
            if a >= *base {
                idx = i;
            }
        }
        let mut rounded = (a / UNITS[idx].0 * 100.0).round() / 100.0;
        if rounded >= 1000.0 && idx + 1 < UNITS.len() {
            idx += 1;
            rounded = (a / UNITS[idx].0 * 100.0).round() / 100.0;
        }
        format!("{}{}", trim_decimals(rounded, 2), UNITS[idx].1)
    };
    if neg {
        format!("-{body}")
    } else {
        body
    }
}

/// 内核约定比例是 0..=1；个别老字段可能直接给百分数（如 96.6），超过 1 且不超过 100 时按百分数折算。
pub fn normalize_ratio(v: f64) -> f64 {
    if !v.is_finite() {
        0.0
    } else if v > 1.0 && v <= 100.0 {
        v / 100.0
    } else {
        v
    }
}

/// 一位小数百分比：`0.966 -> 96.6%`。
pub fn pct1(ratio: f64) -> String {
    if !ratio.is_finite() {
        return "--".to_string();
    }
    format!("{:.1}%", normalize_ratio(ratio) * 100.0)
}

/// 整数百分比（额度胶囊）：`0.87 -> 87%`。
pub fn pct0(ratio: f64) -> String {
    if !ratio.is_finite() {
        return "--".to_string();
    }
    format!("{:.0}%", normalize_ratio(ratio) * 100.0)
}

/// 与上一个等长区间的变化：`+12.5%` / `-3.1%`。
pub fn delta_pct(p: f64) -> String {
    if !p.is_finite() {
        return "--".to_string();
    }
    if p > 0.0 {
        format!("+{p:.1}%")
    } else {
        format!("{p:.1}%")
    }
}

fn group_thousands(int_part: &str) -> String {
    let bytes = int_part.as_bytes();
    let mut out = String::with_capacity(int_part.len() + int_part.len() / 3);
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 美元金额：`$0.08`、`$16.08`、`$1,234.50`；大于 0 但不足一分显示 `<$0.01`。
pub fn usd(v: f64) -> String {
    if !v.is_finite() {
        return "--".to_string();
    }
    if v == 0.0 {
        return "$0.00".to_string();
    }
    if v.abs() < 0.005 {
        return if v > 0.0 {
            "<$0.01".to_string()
        } else {
            "-<$0.01".to_string()
        };
    }
    let s = format!("{:.2}", v.abs());
    let (int_part, frac) = s.split_once('.').unwrap_or((s.as_str(), "00"));
    format!(
        "{}${}.{}",
        if v < 0.0 { "-" } else { "" },
        group_thousands(int_part),
        frac
    )
}

/// 可空金额：没有定价时显示 `-`。
pub fn usd_opt(v: Option<f64>) -> String {
    v.map(usd).unwrap_or_else(|| "-".to_string())
}

/// 单价（每百万 Token）：`$4`、`$0.2`、`$0.075`、`$1.5`；未定价 `-`。
pub fn unit_price(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("${}", trim_decimals(x, 4)),
        _ => "-".to_string(),
    }
}

/// 生成速度：`191.4 tok/s`、`142 tok/s`。
pub fn tok_per_sec(v: f64) -> String {
    if !v.is_finite() || v < 0.0 {
        return "--".to_string();
    }
    format!("{} tok/s", trim_decimals(v, 1))
}

/// 耗时：`0.4s`、`6.8s`、`10.2s`；满 1 分钟 `1m05s`，满 1 小时 `1h02m`。
pub fn secs(ms: f64) -> String {
    if !ms.is_finite() || ms < 0.0 {
        return "--".to_string();
    }
    let s = ms / 1000.0;
    if s < 59.95 {
        format!("{s:.1}s")
    } else if s < 3600.0 {
        let total = s.round() as u64;
        format!("{}m{:02}s", total / 60, total % 60)
    } else {
        let total = (s / 60.0).round() as u64;
        format!("{}h{:02}m", total / 60, total % 60)
    }
}

/// 计时器：`5:15`、`1:02:03`。
pub fn clock(ms: f64) -> String {
    if !ms.is_finite() || ms < 0.0 {
        return "0:00".to_string();
    }
    let total = (ms / 1000.0).floor() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 阈值着色判定（只对有决策意义的阈值着色）
// ═════════════════════════════════════════════════════════════════════════════

/// 缓存命中率色阶（设计稿 `cacheTone`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheTone {
    /// `>= 75%`：成功绿字加粗
    High,
    /// `40% <= pct < 75%` 或 `0%`：普通前景色
    Neutral,
    /// `0% < pct < 40%`：警告黄
    Low,
    /// 同一会话内骤降：红字加粗 + 行左侧 3px 红条
    Drop,
}

pub fn cache_tone(ratio: Option<f64>, drop: bool) -> CacheTone {
    if drop {
        return CacheTone::Drop;
    }
    match ratio.filter(|r| r.is_finite()).map(normalize_ratio) {
        None => CacheTone::Neutral,
        Some(r) if r >= 0.75 => CacheTone::High,
        Some(r) if r > 0.0 && r < 0.40 => CacheTone::Low,
        Some(_) => CacheTone::Neutral,
    }
}

/// 单次费用 `>= $1` 切换警告黄加粗。
pub fn cost_is_high(v: Option<f64>) -> bool {
    v.map(|x| x.is_finite() && x >= 1.0).unwrap_or(false)
}

/// 额度胶囊色调。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaTone {
    Ok,
    Warning,
    Critical,
}

/// 额度胶囊色调。内核给了 `level` 就以它为准（docs 5.4：颜色以 `level` 为准）。
///
/// ★ 只有没给 `level` 的旧形状才按 `pct` 兜底。`pct` 是「胶囊底条的填充比例」——上下文是占用、缓存是命中，
///   不是设计稿的「剩余额度」，所以不能套「剩余 <10% / <25%」直接比 `pct`（那样占用 9% 会被画成红色）：
///   - 占用类（上下文、旧形状的预算用量）：占用 ≥90% critical、≥75% warning，即余量 <10% / <25%，与内核同口径；
///   - 缓存命中：命中越高越好，而「首条没命中」「骤降」只有内核判断得了，客户端不自行着色。
pub fn quota_tone(key: &str, pct: Option<f64>, level: &str) -> QuotaTone {
    match level.trim().to_ascii_lowercase().as_str() {
        "error" | "critical" | "danger" => return QuotaTone::Critical,
        "warn" | "warning" => return QuotaTone::Warning,
        "ok" | "normal" | "good" => return QuotaTone::Ok,
        _ => {}
    }
    if key.trim().eq_ignore_ascii_case("cache") {
        return QuotaTone::Ok;
    }
    match pct.filter(|p| p.is_finite()).map(normalize_ratio) {
        Some(p) if p >= 0.90 => QuotaTone::Critical,
        Some(p) if p >= 0.75 => QuotaTone::Warning,
        _ => QuotaTone::Ok,
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 371 格热力图：4 档离散强度 + 固定骨架
// ═════════════════════════════════════════════════════════════════════════════

pub const HEAT_ROWS: usize = 7;
pub const HEAT_COLS: usize = 53;
pub const HEAT_CELLS: usize = HEAT_ROWS * HEAT_COLS;
/// 底部 5 个等分刻度对应的格子下标。
pub const HEAT_AXIS_TICKS: [usize; 5] = [0, 92, 185, 278, 370];

/// 设计稿公式 `ceil(v / max * 4)`：0 表示无请求，1..=4 是四档主色。
pub fn heat_level(v: f64, max: f64) -> u8 {
    if !(v.is_finite() && max.is_finite()) || v <= 0.0 || max <= 0.0 {
        return 0;
    }
    ((v / max) * 4.0).ceil().clamp(1.0, 4.0) as u8
}

/// 四档离散不透明度 `0.2 + 0.8 * level / 4`：0.40 / 0.60 / 0.80 / 1.00；0 档返回 `None`（画空态底色）。
pub fn heat_opacity(level: u8) -> Option<f32> {
    match level {
        0 => None,
        l => Some(0.2 + 0.8 * (l.min(4) as f32) / 4.0),
    }
}

/// 固定 371 格骨架：数据不足时在左侧补空格，超出时只取最近的 371 格，保证最后一格永远是今天。
pub fn heat_skeleton(cells: &[HeatCell]) -> Vec<Option<&HeatCell>> {
    let mut out: Vec<Option<&HeatCell>> = vec![None; HEAT_CELLS];
    let n = cells.len().min(HEAT_CELLS);
    let src = &cells[cells.len() - n..];
    for (i, c) in src.iter().enumerate() {
        out[HEAT_CELLS - n + i] = Some(c);
    }
    out
}

/// 按列填充（`grid-auto-flow: column`）：下标 = 列 × 7 + 行。
pub fn heat_cell_grid_pos(index: usize) -> (usize, usize) {
    (index / HEAT_ROWS, index % HEAT_ROWS)
}

// ═════════════════════════════════════════════════════════════════════════════
// 本地时间（不引入时区库：Windows 取系统时区偏移，其它平台按 UTC）
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CivilTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// 纪元日 -> 公历年月日（Howard Hinnant `civil_from_days`）。
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 毫秒时间戳按给定 UTC 偏移（分钟）换算成本地日历时间。
pub fn civil_time(ms: f64, offset_min: i32) -> CivilTime {
    let secs = (ms / 1000.0).floor() as i64 + offset_min as i64 * 60;
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400) as u32;
    let (year, month, day) = civil_from_days(days);
    CivilTime {
        year,
        month,
        day,
        hour: sod / 3600,
        minute: (sod % 3600) / 60,
        second: sod % 60,
    }
}

/// `2026-12-03 04:22:31`
pub fn fmt_datetime(ms: f64, offset_min: i32) -> String {
    if !ms.is_finite() || ms <= 0.0 {
        return "--".to_string();
    }
    let t = civil_time(ms, offset_min);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// `2026/11/30 23:56`
pub fn fmt_ymd_hm(ms: f64, offset_min: i32) -> String {
    if !ms.is_finite() || ms <= 0.0 {
        return "--".to_string();
    }
    let t = civil_time(ms, offset_min);
    format!(
        "{:04}/{:02}/{:02} {:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute
    )
}

/// 热力图日期 `2026-12-03` -> 刻度 `12/03`；解析不了就原样截断。
pub fn date_to_md(date: &str) -> String {
    let parts: Vec<&str> = date.trim().split(['-', '/']).collect();
    if parts.len() >= 3 {
        if let (Ok(m), Ok(d)) = (parts[1].parse::<u32>(), parts[2].parse::<u32>()) {
            return format!("{m:02}/{d:02}");
        }
    }
    date.chars().take(10).collect()
}

/// 当前机器的本地时区偏移（分钟，东八区为 +480），60 秒内复用缓存。
pub fn local_offset_minutes() -> i32 {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static CACHE: Mutex<Option<(Instant, i32)>> = Mutex::new(None);
    if let Ok(mut guard) = CACHE.lock() {
        if let Some((at, v)) = *guard {
            if at.elapsed() < Duration::from_secs(60) {
                return v;
            }
        }
        let v = query_local_offset_minutes();
        *guard = Some((Instant::now(), v));
        return v;
    }
    query_local_offset_minutes()
}

#[cfg(windows)]
fn query_local_offset_minutes() -> i32 {
    // ★ 只为读一次时区偏移，直接声明 kernel32 的 GetTimeZoneInformation，
    //   不为此改 Cargo.toml 的 windows-sys features（避免与并行分支在同一行冲突）。
    #[repr(C)]
    struct SystemTime {
        _w: [u16; 8],
    }
    #[repr(C)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: SystemTime,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: SystemTime,
        daylight_bias: i32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
    }
    let mut tzi = TimeZoneInformation {
        bias: 0,
        standard_name: [0; 32],
        standard_date: SystemTime { _w: [0; 8] },
        standard_bias: 0,
        daylight_name: [0; 32],
        daylight_date: SystemTime { _w: [0; 8] },
        daylight_bias: 0,
    };
    // SAFETY: 传入的是按 Win32 布局声明、生命周期覆盖本次调用的可写结构体。
    let id = unsafe { GetTimeZoneInformation(&mut tzi) };
    let extra = match id {
        1 => tzi.standard_bias,
        2 => tzi.daylight_bias,
        _ => 0,
    };
    if id == u32::MAX {
        return 0;
    }
    -(tzi.bias + extra)
}

#[cfg(not(windows))]
fn query_local_offset_minutes() -> i32 {
    0
}
