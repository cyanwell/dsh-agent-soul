//! 940px 的 Powertools 仪表盘浮窗（设计稿第 4 节 Part II）：概览 / 请求事件 / 价格。
//!
//! - 顶栏：品牌 + 胶囊滑块 Tabs（指示器 180ms `cubic-bezier(.22,1,.36,1)` 平滑滑动，窗口尺寸变化时静默重算不加过渡）+ 刷新 / 完整页 / 关闭。
//! - 概览：3 张蓝釉渐变 KPI 卡（右上图标盒 + 底部 Sparkline 面积图）、371 格 4 档热力图、32 桶模型健康轨、Token / 费用分布环图。
//! - 请求事件：搜索 + 三个下拉筛选，9 列固定列宽表格（速度 / 延迟双行、缓存命中率阈值着色、骤降红条、高费用黄字）、游标分页。
//! - 价格：标准价 / 优惠价分段开关、模型名 + 思考深度微标签、可编辑并 `POST /api/powertools/pricing` 保存。
//! - 所有数字走等宽字体（见 `widgets::tabular_job`）。

use super::client::{EventsQuery, Fetchable, PtClient, PtRequest};
use super::format::{
    cache_tone, compact_count, cost_is_high, date_to_md, delta_pct, fmt_datetime, fmt_ymd_hm,
    heat_level, heat_opacity, heat_skeleton, local_offset_minutes, normalize_ratio, pct0, pct1,
    secs, tok_per_sec, unit_price, usd, usd_opt, CacheTone, HEAT_AXIS_TICKS, HEAT_COLS, HEAT_ROWS,
};
use super::models::{
    is_error_status, DistItem, EventsResponse, HealthRow, HeatCell, KpiItem, OverviewResponse,
    PriceModel, PriceSet, PricingTable, RequestEvent, SeenModel,
};
use super::widgets::{
    clamp_galley, empty_state, muted_line, number_field, onyx_select, paint_tabular, paint_tag,
    pill_tabs, primary_button, pt_sdf_card, search_box, secondary_button, segmented, status_dot,
    text_field, text_in, text_width, tool_button, trunc_galley, TagStyle,
};
use crate::onyx::{
    alpha, apply_onyx_style, mono, onyx, opacity, paint_linear_gradient_rect, paint_onyx_icon,
    sans, OnyxIcon, OnyxTokens,
};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, ThemeId};
use crate::ui_kit::paint_obsidian_micro_brackets;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Key, Margin, Order, Pos2,
    Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use serde_json::{json, Value};
use std::f32::consts::{PI, TAU};

// ═════════════════════════════════════════════════════════════════════════════
// 枚举与纯函数（可单测）
// ═════════════════════════════════════════════════════════════════════════════

/// 仪表盘页签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DashTab {
    Overview,
    Requests,
    Pricing,
}

impl DashTab {
    pub const ALL: [DashTab; 3] = [DashTab::Overview, DashTab::Requests, DashTab::Pricing];

    pub fn label_zh(self) -> &'static str {
        match self {
            DashTab::Overview => "概览",
            DashTab::Requests => "请求事件",
            DashTab::Pricing => "价格",
        }
    }

    pub fn index(self) -> usize {
        match self {
            DashTab::Overview => 0,
            DashTab::Requests => 1,
            DashTab::Pricing => 2,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            DashTab::Overview => "overview",
            DashTab::Requests => "requests",
            DashTab::Pricing => "pricing",
        }
    }

    pub fn from_str_id(s: &str) -> DashTab {
        match s {
            "requests" => DashTab::Requests,
            "pricing" => DashTab::Pricing,
            _ => DashTab::Overview,
        }
    }
}

/// 概览统计区间。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RangeKey {
    H24,
    D7,
    D30,
}

impl RangeKey {
    pub const ALL: [RangeKey; 3] = [RangeKey::H24, RangeKey::D7, RangeKey::D30];

    pub fn as_param(self) -> &'static str {
        match self {
            RangeKey::H24 => "24h",
            RangeKey::D7 => "7d",
            RangeKey::D30 => "30d",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            RangeKey::H24 => "最近 24 小时",
            RangeKey::D7 => "最近 7 天",
            RangeKey::D30 => "最近 30 天",
        }
    }

    pub fn span_ms(self) -> f64 {
        match self {
            RangeKey::H24 => 24.0 * 3600e3,
            RangeKey::D7 => 7.0 * 86400e3,
            RangeKey::D30 => 30.0 * 86400e3,
        }
    }

    pub fn from_param(s: &str) -> RangeKey {
        match s {
            "24h" => RangeKey::H24,
            "30d" => RangeKey::D30,
            _ => RangeKey::D7,
        }
    }
}

/// 热力图指标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeatMetric {
    Tokens,
    Requests,
    Cost,
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` 缓动：先二分求出参数 t 使 x(t) = x，再取 y(t)。
pub fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let bez = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    let mut t = x;
    for _ in 0..40 {
        t = 0.5 * (lo + hi);
        if bez(x1, x2, t) < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    bez(y1, y2, t).clamp(0.0, 1.0)
}

/// 设计稿滑块缓动 `cubic-bezier(.22, 1, .36, 1)`。
pub fn ease_tab(x: f32) -> f32 {
    cubic_bezier(0.22, 1.0, 0.36, 1.0, x)
}

fn lerp_rect(a: Rect, b: Rect, k: f32) -> Rect {
    Rect::from_min_max(a.min + (b.min - a.min) * k, a.max + (b.max - a.max) * k)
}

/// 胶囊滑块指示器：切换页签时 180ms 平滑滑动；同一页签的目标位置变化（缩放、字体加载）静默重算。
/// 所有矩形都相对 Tabs 槽左上角，窗口拖动不会触发动画。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabIndicator {
    from: Rect,
    to: Rect,
    start: f64,
    active: usize,
    init: bool,
}

impl Default for TabIndicator {
    fn default() -> Self {
        Self {
            from: Rect::NOTHING,
            to: Rect::NOTHING,
            start: 0.0,
            active: 0,
            init: false,
        }
    }
}

impl TabIndicator {
    pub const DURATION: f64 = 0.18;

    pub fn rect_at(&self, now: f64) -> Rect {
        let p = ((now - self.start) / Self::DURATION).clamp(0.0, 1.0) as f32;
        lerp_rect(self.from, self.to, ease_tab(p))
    }

    pub fn animating(&self, now: f64) -> bool {
        self.init && now - self.start < Self::DURATION
    }

    /// 每帧以当前页签下标与目标矩形更新，返回本帧应绘制的矩形。
    pub fn update(&mut self, active: usize, target: Rect, now: f64) -> Rect {
        if !self.init {
            // 起点放在两个时长之前：首帧直接就位，且不受浮点误差影响被误判为「动画中」
            *self = Self {
                from: target,
                to: target,
                start: now - Self::DURATION * 2.0,
                active,
                init: true,
            };
        } else if active != self.active {
            self.from = self.rect_at(now);
            self.to = target;
            self.start = now;
            self.active = active;
        } else if target != self.to {
            if self.animating(now) {
                self.to = target;
            } else {
                self.from = target;
                self.to = target;
            }
        }
        self.rect_at(now)
    }
}

/// 环图分段（角度单位：弧度，起点 12 点钟方向，顺时针）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DonutSeg {
    pub start: f32,
    pub sweep: f32,
    pub share: f64,
}

/// 按数值占比切分环图；多段之间保留 `min(3, 段长 * 0.25)` 的呼吸间隙（以 r=78 的 viewBox 周长计）。
pub fn donut_segments(values: &[f64]) -> Vec<DonutSeg> {
    let total: f64 = values.iter().filter(|v| v.is_finite() && **v > 0.0).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let r = 78.0_f32;
    let circ = TAU * r;
    let multi = values.iter().filter(|v| v.is_finite() && **v > 0.0).count() > 1;
    let mut offset = 0.0_f32;
    let mut out = Vec::new();
    for v in values {
        let v = if v.is_finite() && *v > 0.0 { *v } else { 0.0 };
        let share = v / total;
        let len = share as f32 * circ;
        if len <= 0.0 {
            continue;
        }
        let gap = if multi { (len * 0.25).min(3.0) } else { 0.0 };
        let dash = (len - gap).max(0.0);
        let start = offset + gap * 0.5;
        offset += len;
        out.push(DonutSeg {
            start: start / r - PI * 0.5,
            sweep: dash / r,
            share,
        });
    }
    out
}

/// 区间内全部模型的成功 / 错误数：优先 `requests` KPI 的附加字段 `ok` / `error`；
/// 旧内核没有时才把健康轨各桶加总（健康轨只含请求数前 8 的模型，会漏算）。
pub fn kpi_ok_error(data: &OverviewResponse) -> (u64, u64) {
    if let Some(k) = data.kpi("requests") {
        if let (Some(ok), Some(err)) = (k.ok, k.error) {
            return (ok, err);
        }
    }
    data.health.iter().fold((0u64, 0u64), |(a, b), r| {
        let (o, e) = r.totals();
        (a.saturating_add(o), b.saturating_add(e))
    })
}

/// 单价上限（每百万 Token 美元）：内核 `MAX_PRICE_USD`，超出整表 400（docs 4 节）。
pub const MAX_UNIT_PRICE: f64 = 10_000.0;

/// 价格输入：空串 = 未定价；可带 `$` 前缀；必须是 0–10000 的有限数（与内核校验同口径，免得保存时才被拒）。
pub fn parse_price(raw: &str) -> Result<Option<f64>, ()> {
    let s = raw.trim().trim_start_matches('$').trim();
    if s.is_empty() || s == "-" {
        return Ok(None);
    }
    match s.parse::<f64>() {
        Ok(v) if v.is_finite() && (0.0..=MAX_UNIT_PRICE).contains(&v) => Ok(Some(v)),
        _ => Err(()),
    }
}

/// 思考深度标签：逗号（中英文）、顿号、斜杠或空白分隔。
pub fn split_tags(raw: &str) -> Vec<String> {
    raw.split([',', '\u{FF0C}', '\u{3001}', '/', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// 健康轨单桶色调（优先级：含错误 > 仅成功 > 仅记录未完成 > 无请求）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BucketTone {
    Error,
    /// 有错误但错误占比低于一半：warning 色，透明度与成功格相同
    Mixed,
    Ok,
    Pending,
    Empty,
}

/// 单桶色调。
///
/// ★ 两端约定（R2 第 2 条）：内核按桶内比例给 `state`——没有请求 `empty`、没有错误 `ok`、
///   错误 ÷（成功 + 错误）≥ 0.5 为 `error`、低于 0.5 为 `mixed`。`mixed` 用 warning 色。
/// ★ 上一版内核只要「有错也有成功」就给 `mixed`：这里按同一公式再核一次计数，
///   错误过半仍画成 error，新旧内核同一桶的颜色一致。
/// ★ 内核没给 `mixed`（更早的形状、`state` 缺失）时保持原逻辑：含错误即 error。
pub fn bucket_tone(state: &str, ok: u64, error: u64) -> BucketTone {
    let s = state.trim().to_ascii_lowercase();
    if s == "mixed" {
        let total = ok.saturating_add(error);
        return if total > 0 && error.saturating_mul(2) >= total {
            BucketTone::Error
        } else {
            BucketTone::Mixed
        };
    }
    if error > 0 || s == "error" {
        BucketTone::Error
    } else if ok > 0 || s == "ok" {
        BucketTone::Ok
    } else if matches!(s.as_str(), "pending" | "recorded" | "running") {
        BucketTone::Pending
    } else {
        BucketTone::Empty
    }
}

/// 结果下拉里「缓存骤降」项的取值（不下发给内核的 status，而是换成 `cacheDrop=1`）。
const STATUS_CACHE_DROP: &str = "cacheDrop";

fn source_label(s: &str) -> String {
    match s.trim().to_ascii_lowercase().as_str() {
        "harness" => "Harness".to_string(),
        "chat" => "对话".to_string(),
        "huanqi" => "换气".to_string(),
        "autonomy" => "自主".to_string(),
        "other" => "其他".to_string(),
        "" => "全部来源".to_string(),
        other => other.to_string(),
    }
}

fn wall_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

// ═════════════════════════════════════════════════════════════════════════════
// 弹出完整页：用系统默认浏览器打开内核的 /powertools
// ═════════════════════════════════════════════════════════════════════════════

/// 完整页地址：`http://<内核回环地址>/powertools#<页签>`。
///
/// ★ 令牌不进 URL：`/powertools` 由内核同源注入令牌（docs 7 节），URL 里带令牌会进浏览器历史与同步。
/// ★ 地址再过一遍 `validate_target_url`：只放行本机回环 http，杜绝凭据、空白与控制字符被拼进去。
pub fn full_page_url(base_url: &str, tab: DashTab) -> Option<String> {
    let base = crate::config::validate_target_url(base_url).ok()?;
    Some(format!("{base}/powertools#{}", tab.as_str()))
}

/// 打开网址的实现（测试里替换成桩，绝不真的拉起浏览器）。
pub type UrlOpener = fn(&str) -> Result<(), String>;

/// 用系统默认浏览器打开网址。Windows 走 `ShellExecuteW`（windows-sys 已启用 `Win32_UI_Shell`），不经命令行拼接。
#[cfg(all(windows, not(test)))]
pub fn system_open_url(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |s: &str| {
        s.encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    };
    // ★ 微软文档要求调用 ShellExecute 前先在本线程初始化 COM（协议处理程序可能经 COM / DDE 激活）。
    //   这里只为这一处声明 ole32 的两个函数，不为此改 Cargo.toml 的 windows-sys features；
    //   本线程是专门开的一次性线程，用完即反初始化。
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *const core::ffi::c_void, coinit: u32) -> i32;
        fn CoUninitialize();
    }
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
    // 调用方已保证 url 是「本机回环 http 地址 + /powertools#页签」（见 full_page_url），这里再兜一道
    if !url.starts_with("http://") || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("地址不是本机 http 网址".to_string());
    }
    let (op, file) = (wide("open"), wide(url));
    // SAFETY: 保留参数按文档传空；返回 S_OK / S_FALSE（>= 0）时须配对 CoUninitialize。
    let hr = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
        )
    };
    // SAFETY: 两个以 NUL 结尾的 UTF-16 缓冲在调用期间存活；其余指针参数按文档传空。
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if hr >= 0 {
        // SAFETY: 与上面成功的 CoInitializeEx 配对，在同一线程调用。
        unsafe { CoUninitialize() };
    }
    // 文档约定：返回值大于 32 表示成功，否则是错误码
    if code > 32 {
        Ok(())
    } else {
        Err(format!(
            "系统没有可用的默认浏览器（ShellExecute 错误码 {code}）"
        ))
    }
}

#[cfg(all(not(windows), not(test)))]
pub fn system_open_url(url: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 单元测试与无头渲染：一律报「打不开」，走应用内兜底，不碰真实浏览器。
#[cfg(test)]
pub fn system_open_url(_url: &str) -> Result<(), String> {
    Err("测试环境不打开浏览器".to_string())
}

// ═════════════════════════════════════════════════════════════════════════════
// 价格编辑草稿
// ═════════════════════════════════════════════════════════════════════════════

#[derive(Debug, Clone, PartialEq)]
pub struct PriceDraftRow {
    pub group: String,
    pub model: String,
    pub tags: String,
    /// 顺序：输入、输出、缓存读取、缓存写入
    pub prices: [String; 4],
    /// 对应原表中的模型（新加行为 `None`），保存时沿用其余字段
    pub origin: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PriceDraft {
    /// 草稿编辑的是哪套价（标准 / 优惠）
    pub discount: bool,
    pub rows: Vec<PriceDraftRow>,
}

fn price_set_strings(set: Option<&PriceSet>) -> [String; 4] {
    let f = |v: Option<f64>| {
        v.map(|x| super::format::trim_decimals(x, 6))
            .unwrap_or_default()
    };
    match set {
        Some(s) => [f(s.input), f(s.output), f(s.cache_read), f(s.cache_write)],
        None => Default::default(),
    }
}

impl PriceDraft {
    /// 从现有价格表生成草稿；优惠口径下只编辑显式优惠价（留空表示回退标准价）。
    pub fn from_table(table: &PricingTable, discount: bool) -> Self {
        let rows = table
            .models
            .iter()
            .enumerate()
            .map(|(i, m)| PriceDraftRow {
                group: m.group.clone(),
                model: m.model.clone(),
                tags: m.thinking_tags.join(", "),
                prices: price_set_strings(if discount {
                    m.discount.as_ref()
                } else {
                    m.standard.as_ref()
                }),
                origin: Some(i),
            })
            .collect();
        Self { discount, rows }
    }

    /// 校验：每行的错误（模型名为空 / 重名 / 价格非法）。
    pub fn row_errors(&self) -> Vec<Option<String>> {
        let mut seen = std::collections::HashSet::new();
        self.rows
            .iter()
            .map(|r| {
                let name = r.model.trim();
                if name.is_empty() {
                    return Some("模型名不能为空".to_string());
                }
                if !seen.insert(name.to_ascii_lowercase()) {
                    return Some("模型名重复".to_string());
                }
                if r.prices.iter().any(|p| parse_price(p).is_err()) {
                    return Some("单价需为 0 到 10000 之间的数字，留空表示未定价".to_string());
                }
                None
            })
            .collect()
    }

    pub fn is_valid(&self) -> bool {
        self.row_errors().iter().all(Option::is_none)
    }

    /// 把草稿里还没有的已用模型追加成空价行（模型名忽略大小写去重，思考深度首字母大写，与网页端一致）。
    /// 返回追加了几行。
    pub fn append_seen(&mut self, seen: &[SeenModel]) -> usize {
        let mut have: std::collections::HashSet<String> = self
            .rows
            .iter()
            .map(|r| r.model.trim().to_ascii_lowercase())
            .collect();
        let mut added = 0;
        for s in seen {
            let model = s.model.trim();
            if model.is_empty() || !have.insert(model.to_ascii_lowercase()) {
                continue;
            }
            let tags: Vec<String> = s
                .thinking
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("off"))
                .map(|t| {
                    let mut c = t.chars();
                    c.next()
                        .map(|f| f.to_uppercase().chain(c).collect())
                        .unwrap_or_default()
                })
                .collect();
            self.rows.push(PriceDraftRow {
                group: String::new(),
                model: model.to_string(),
                tags: tags.join(", "),
                prices: Default::default(),
                origin: None,
            });
            added += 1;
        }
        added
    }

    /// 「从已用模型开始填写 / 加入价格表并填写」：按标准价口径打开草稿（新模型先得有标准价），并追加已用未定价模型。
    pub fn with_seen(table: &PricingTable) -> Self {
        let mut d = Self::from_table(table, false);
        d.append_seen(&table.unpriced_seen());
        d
    }

    /// 合成要 POST 的整张价格表：沿用原表的其它字段（含内核新增的未知字段）。
    pub fn to_table(&self, base: &PricingTable) -> Result<PricingTable, String> {
        if let Some((i, err)) = self
            .row_errors()
            .iter()
            .enumerate()
            .find_map(|(i, e)| e.as_ref().map(|e| (i, e.clone())))
        {
            return Err(format!("第 {} 行：{err}", i + 1));
        }
        let mut out = base.clone();
        out.models = self
            .rows
            .iter()
            .map(|r| {
                let mut m: PriceModel = r
                    .origin
                    .and_then(|i| base.models.get(i).cloned())
                    .unwrap_or_default();
                m.group = r.group.trim().to_string();
                m.model = r.model.trim().to_string();
                m.thinking_tags = split_tags(&r.tags);
                let p = |i: usize| parse_price(&r.prices[i]).ok().flatten();
                let set = PriceSet {
                    input: p(0),
                    output: p(1),
                    cache_read: p(2),
                    cache_write: p(3),
                };
                if self.discount {
                    m.discount = if set.is_empty() { None } else { Some(set) };
                } else {
                    m.standard = if set.is_empty() { None } else { Some(set) };
                }
                m
            })
            .collect();
        if out.currency.trim().is_empty() {
            out.currency = "USD".to_string();
        }
        Ok(out)
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 仪表盘状态
// ═════════════════════════════════════════════════════════════════════════════

/// 渲染过程中收集的动作，渲染结束后统一执行（避免把网络客户端层层传进绘制函数）。
#[derive(Debug, Clone)]
enum Intent {
    FetchOverview,
    FetchEvents { reset: bool },
    EventsPage(i32),
    FetchPricing,
    PostPricing(Value),
    SwitchTab(DashTab),
    OpenFullPage,
}

pub struct Dashboard {
    pub open: bool,
    was_open_last_frame: bool,
    pub tab: DashTab,
    pub maximized: bool,
    pub prefs_dirty: bool,
    /// 打开浏览器的实现（测试替换成桩）
    pub opener: UrlOpener,
    /// 后台打开浏览器的结果（`ShellExecuteW` 可能慢，不在界面线程上等）
    open_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// 页面级提示（文字、是否成功、到期时间）
    page_notice: Option<(String, bool, f64)>,
    pos: Option<Pos2>,
    indicator: TabIndicator,
    spin_until: f64,
    pub range: RangeKey,
    pub heat_metric: HeatMetric,
    pub overview: Fetchable<OverviewResponse>,
    pub(crate) overview_range: Option<RangeKey>,
    pub ev_query: String,
    ev_query_sent: String,
    ev_query_changed_at: Option<f64>,
    pub ev_model: String,
    pub ev_source: String,
    pub ev_status: String,
    /// 附加筛选：只看某个会话（由侧栏「缓存」额度下钻带入，可在筛选栏清除）
    pub ev_session: String,
    /// 附加筛选：只看缓存骤降
    pub ev_cache_drop: bool,
    /// 每一页使用的 `before` 游标（第 1 页为 `None`）
    ev_cursors: Vec<Option<String>>,
    pub events: Fetchable<EventsResponse>,
    known_models: Vec<String>,
    known_sources: Vec<String>,
    pub pricing: Fetchable<PricingTable>,
    pub draft: Option<PriceDraft>,
    price_saving: bool,
    post_mode_only: bool,
    price_notice: Option<(String, bool, f64)>,
    intents: Vec<Intent>,
}

impl Default for Dashboard {
    fn default() -> Self {
        Self {
            open: false,
            was_open_last_frame: false,
            tab: DashTab::Overview,
            maximized: false,
            prefs_dirty: false,
            opener: system_open_url,
            open_rx: None,
            page_notice: None,
            pos: None,
            indicator: TabIndicator::default(),
            spin_until: 0.0,
            range: RangeKey::D7,
            heat_metric: HeatMetric::Tokens,
            overview: Fetchable::default(),
            overview_range: None,
            ev_query: String::new(),
            ev_query_sent: String::new(),
            ev_query_changed_at: None,
            ev_model: String::new(),
            ev_source: String::new(),
            ev_status: "all".to_string(),
            ev_session: String::new(),
            ev_cache_drop: false,
            ev_cursors: vec![None],
            events: Fetchable::default(),
            known_models: Vec::new(),
            known_sources: Vec::new(),
            pricing: Fetchable::default(),
            draft: None,
            price_saving: false,
            post_mode_only: false,
            price_notice: None,
            intents: Vec::new(),
        }
    }
}

impl Dashboard {
    pub fn open_tab(&mut self, tab: DashTab) {
        self.open = true;
        if self.tab != tab {
            self.tab = tab;
            self.prefs_dirty = true;
        }
    }

    pub fn page_index(&self) -> usize {
        self.ev_cursors.len()
    }

    /// 打开「请求事件」并只看某个会话的缓存骤降（侧栏「缓存」额度告警时的下钻）。
    pub fn open_cache_drops(&mut self, session_id: Option<&str>) {
        self.open_tab(DashTab::Requests);
        self.ev_session = session_id.map(str::trim).unwrap_or_default().to_string();
        self.ev_cache_drop = true;
        self.intents.push(Intent::FetchEvents { reset: true });
    }

    pub(crate) fn events_query(&self) -> EventsQuery {
        EventsQuery {
            q: self.ev_query_sent.clone(),
            model: self.ev_model.clone(),
            status: self.ev_status.clone(),
            source: self.ev_source.clone(),
            session_id: self.ev_session.clone(),
            cache_drop: self.ev_cache_drop,
            limit: 50,
            before: self.ev_cursors.last().cloned().flatten(),
        }
    }

    /// 弹出完整页：先试系统浏览器（后台线程，不卡界面）；地址不合法或打不开时退回应用内最大化。
    fn open_full_page(&mut self, base_url: &str, ctx: &egui::Context, now: f64) {
        if self.open_rx.is_some() {
            return;
        }
        let Some(url) = full_page_url(base_url, self.tab) else {
            self.fallback_maximize("内核地址不是本机回环地址", now);
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let opener = self.opener;
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("as-powertools-open".to_string())
            .spawn(move || {
                let _ = tx.send(opener(&url));
                ctx.request_repaint();
            });
        match spawned {
            Ok(_) => self.open_rx = Some(rx),
            Err(e) => self.fallback_maximize(&e.to_string(), now),
        }
    }

    /// 请求「在浏览器打开完整页」（与顶栏按钮相同，本帧末尾执行）。
    #[allow(dead_code)]
    pub fn request_full_page(&mut self) {
        self.intents.push(Intent::OpenFullPage);
    }

    /// 当前的页面级提示（测试与无头渲染检查用）。
    #[allow(dead_code)]
    pub fn page_notice_text(&self) -> Option<&str> {
        self.page_notice.as_ref().map(|(s, _, _)| s.as_str())
    }

    /// 是否还在等后台打开浏览器的结果。
    #[allow(dead_code)]
    pub fn opening_full_page(&self) -> bool {
        self.open_rx.is_some()
    }

    /// 从侧栏「更多」菜单直接在浏览器打开完整页（仪表盘浮窗可以是关着的）。
    pub fn open_full_page_now(&mut self, base_url: &str, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        self.open_full_page(base_url, ctx, now);
    }

    fn fallback_maximize(&mut self, reason: &str, now: f64) {
        // 浏览器打不开时退回应用内：浮窗即使关着也打开并铺满
        self.open = true;
        self.maximized = true;
        self.page_notice = Some((
            format!("没能用浏览器打开完整页（{reason}），已在应用内展开"),
            false,
            now + 6.0,
        ));
    }

    /// 收取后台打开浏览器的结果。
    fn poll_open_result(&mut self, now: f64) {
        let Some(rx) = &self.open_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(())) => {
                self.open_rx = None;
                self.page_notice = Some(("已在浏览器打开完整页".to_string(), true, now + 3.0));
            }
            Ok(Err(e)) => {
                self.open_rx = None;
                self.fallback_maximize(&e, now);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.open_rx = None;
                self.fallback_maximize("打开浏览器的线程意外退出", now);
            }
        }
    }

    // ── 回包 ───────────────────────────────────────────────────────────────
    pub fn accept_overview(
        &mut self,
        seq: u64,
        result: Result<OverviewResponse, super::client::FetchError>,
        now: f64,
    ) {
        self.overview.accept(seq, result, now);
    }

    pub fn accept_events(
        &mut self,
        seq: u64,
        result: Result<EventsResponse, super::client::FetchError>,
        now: f64,
    ) {
        if let Ok(ev) = &result {
            if seq == self.events.seq {
                // 记住出现过的模型与来源，翻页 / 筛选时下拉项不丢
                for m in &ev.models {
                    if !self.known_models.contains(m) {
                        self.known_models.push(m.clone());
                    }
                }
                for s in &ev.sources {
                    if !self.known_sources.contains(s) {
                        self.known_sources.push(s.clone());
                    }
                }
                for it in &ev.items {
                    if !it.model.is_empty() && !self.known_models.contains(&it.model) {
                        self.known_models.push(it.model.clone());
                    }
                }
            }
        }
        self.events.accept(seq, result, now);
    }

    pub fn accept_pricing(
        &mut self,
        seq: u64,
        saved: bool,
        result: Result<PricingTable, super::client::FetchError>,
        now: f64,
    ) {
        if seq != self.pricing.seq {
            return;
        }
        if saved {
            self.price_saving = false;
            match &result {
                Ok(table) => {
                    let msg = if self.post_mode_only {
                        if table.is_discount() {
                            "已切换为「含 API 优惠」口径"
                        } else {
                            "已切换为「正式标准价」口径"
                        }
                    } else {
                        self.draft = None;
                        "价格表已保存"
                    };
                    self.price_notice = Some((msg.to_string(), true, now + 3.0));
                }
                Err(e) => {
                    self.price_notice =
                        Some((format!("保存失败：{}", e.summary()), false, now + 6.0));
                    // 保存失败不覆盖当前表、不进错误页；标记过期，下一帧从内核重新拉取，撤销本地乐观改动
                    self.pricing.loading = false;
                    self.pricing.fetched_at = None;
                    return;
                }
            }
        }
        self.pricing.accept(seq, result, now);
    }

    // ── 动作执行 ───────────────────────────────────────────────────────────
    fn fetch_overview(&mut self, client: &PtClient, seq: &mut u64) {
        *seq += 1;
        self.overview.begin(*seq);
        self.overview_range = Some(self.range);
        client.request(
            *seq,
            PtRequest::Overview {
                range: self.range.as_param().to_string(),
            },
        );
    }

    fn fetch_events(&mut self, client: &PtClient, seq: &mut u64) {
        *seq += 1;
        self.events.begin(*seq);
        client.request(*seq, PtRequest::Events(self.events_query()));
    }

    fn fetch_pricing(&mut self, client: &PtClient, seq: &mut u64) {
        *seq += 1;
        self.pricing.begin(*seq);
        client.request(*seq, PtRequest::PricingGet);
    }

    fn post_pricing(&mut self, client: &PtClient, seq: &mut u64, body: Value) {
        *seq += 1;
        self.pricing.begin(*seq);
        self.price_saving = true;
        // 只含 mode 的部分更新 = 切换口径；否则是整表保存
        self.post_mode_only = body
            .as_object()
            .map(|o| o.len() == 1 && o.contains_key("mode"))
            .unwrap_or(false);
        client.request(*seq, PtRequest::PricingPost { body });
    }

    fn run_intents(&mut self, ctx: &egui::Context, client: &PtClient, seq: &mut u64, now: f64) {
        let intents = std::mem::take(&mut self.intents);
        for it in intents {
            match it {
                Intent::OpenFullPage => self.open_full_page(client.base_url(), ctx, now),
                Intent::FetchOverview => self.fetch_overview(client, seq),
                Intent::FetchEvents { reset } => {
                    if reset {
                        self.ev_cursors = vec![None];
                    }
                    self.fetch_events(client, seq);
                }
                Intent::EventsPage(dir) => {
                    if dir > 0 {
                        if let Some(next) = self
                            .events
                            .data
                            .as_ref()
                            .and_then(|d| d.next_before.clone())
                        {
                            self.ev_cursors.push(Some(next));
                            self.fetch_events(client, seq);
                        }
                    } else if self.ev_cursors.len() > 1 {
                        self.ev_cursors.pop();
                        self.fetch_events(client, seq);
                    }
                }
                Intent::FetchPricing => self.fetch_pricing(client, seq),
                Intent::PostPricing(body) => self.post_pricing(client, seq, body),
                Intent::SwitchTab(tab) => {
                    if self.tab != tab {
                        self.tab = tab;
                        self.prefs_dirty = true;
                    }
                }
            }
        }
        // 搜索框防抖：停止输入 350ms 后才查询
        if let Some(at) = self.ev_query_changed_at {
            if now - at >= 0.35 {
                self.ev_query_changed_at = None;
                if self.ev_query.trim() != self.ev_query_sent.trim() {
                    self.ev_query_sent = self.ev_query.trim().to_string();
                    self.ev_cursors = vec![None];
                    self.fetch_events(client, seq);
                }
            }
        }
    }

    /// 当前页签的自动拉取：数据缺失、过期或失败后过了退避期才发请求，不会每帧刷屏。
    fn auto_fetch(&mut self, client: &PtClient, seq: &mut u64, now: f64) {
        match self.tab {
            DashTab::Overview => {
                let range_changed =
                    self.overview_range != Some(self.range) && !self.overview.loading;
                if range_changed || self.overview.wants_auto_fetch(now, 60.0) {
                    self.fetch_overview(client, seq);
                }
            }
            DashTab::Requests => {
                // 只有停留在第 1 页时才定时刷新，翻页中的列表不跳动
                if self.ev_cursors.len() == 1 && self.events.wants_auto_fetch(now, 30.0) {
                    self.fetch_events(client, seq);
                }
            }
            DashTab::Pricing => {
                if self.draft.is_none()
                    && !self.price_saving
                    && self.pricing.wants_auto_fetch(now, 300.0)
                {
                    self.fetch_pricing(client, seq);
                }
            }
        }
    }

    fn refresh_current(&mut self) {
        let it = match self.tab {
            DashTab::Overview => Intent::FetchOverview,
            DashTab::Requests => Intent::FetchEvents { reset: false },
            DashTab::Pricing => Intent::FetchPricing,
        };
        self.intents.push(it);
    }

    fn current_loading(&self) -> bool {
        match self.tab {
            DashTab::Overview => self.overview.loading,
            DashTab::Requests => self.events.loading,
            DashTab::Pricing => self.pricing.loading,
        }
    }

    // ═════════════════════════════════════════════════════════════════════
    // 浮窗
    // ═════════════════════════════════════════════════════════════════════

    pub fn show(&mut self, ctx: &egui::Context, client: &PtClient, seq: &mut u64) {
        if self.open_rx.is_some() {
            self.poll_open_result(ctx.input(|i| i.time));
        }
        let pop_t =
            crate::ui_motion::animate_bool(ctx, Id::new("pt_dashboard_modal_pop"), self.open, 0.17);
        if !self.open && pop_t <= 0.01 {
            self.was_open_last_frame = false;
            return;
        }
        if self.open && !self.was_open_last_frame {
            soul_gfx::bump_modal_rack_focus_epoch();
            self.was_open_last_frame = true;
        } else if !self.open {
            self.was_open_last_frame = false;
        }
        let ion_focus = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
        let has_err = self.page_notice.as_ref().is_some_and(|(_, ok, _)| !*ok);
        let (modal_opacity, modal_scale, modal_dy) =
            crate::ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus || has_err);
        let tp = active_palette();
        let cur_theme = active_theme();
        let t = onyx();
        let now = ctx.input(|i| i.time);
        // 渲染前先记下是否有下拉浮层：Esc 先关浮层，不连带关掉整个仪表盘
        let popup_open_before = ctx.memory(|m| m.any_popup_open());
        self.auto_fetch(client, seq, now);

        let screen = ctx.screen_rect();
        let (pos, size) = if self.maximized {
            (
                screen.min + vec2(12.0, 12.0),
                screen.size() - vec2(24.0, 24.0),
            )
        } else {
            let w = (screen.width() - 24.0).min(940.0).max(320.0);
            let h = (screen.height() * 0.76)
                .clamp(420.0, 760.0)
                .min(screen.height() - 24.0)
                .max(240.0);
            let default = pos2(
                screen.center().x - w * 0.5,
                (screen.center().y - h * 0.5).max(screen.top() + 12.0),
            );
            let p = self.pos.unwrap_or(default);
            let clamped = pos2(
                p.x.clamp(screen.left() - w + 120.0, screen.right() - 120.0),
                p.y.clamp(screen.top(), screen.bottom() - 48.0),
            );
            (clamped, vec2(w, h))
        };

        // L2 Cinema Rack Focus 全屏景深模糊渐进暗幕（随 ModalPop 同步淡入/淡出）
        egui::Area::new(Id::new("pt_dashboard_rack_focus_backdrop"))
            .order(Order::Middle)
            .fixed_pos(screen.min)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), screen, &tp, modal_opacity);
            });

        let anim_size = size * modal_scale;
        let anim_pos = pos2(
            pos.x + (size.x - anim_size.x) * 0.5,
            pos.y + (size.y - anim_size.y) * 0.5 + modal_dy,
        );

        let mut close = false;
        egui::Window::new("Powertools")
            .id(Id::new("pt_dashboard_window"))
            .order(Order::Middle)
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .movable(false)
            .fixed_pos(anim_pos)
            .fixed_size(anim_size)
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                ui.multiply_opacity(modal_opacity);
                apply_onyx_style(ui.style_mut(), t);
                let win_slot = ui.painter().add(Shape::Noop);
                let win_rect = Rect::from_min_size(anim_pos, anim_size);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.set_min_size(anim_size);
                if self.header(ui, t, now, anim_size.x, anim_pos) {
                    close = true;
                }
                let body_h = (anim_size.y - 50.0).max(60.0);
                ScrollArea::vertical()
                    .id_salt(("pt_dash_scroll", self.tab.as_str()))
                    .auto_shrink([false, false])
                    .max_height(body_h)
                    .show(ui, |ui| {
                        Frame::NONE
                            .inner_margin(Margin {
                                left: 16,
                                right: 16,
                                top: 14,
                                bottom: 20,
                            })
                            .show(ui, |ui| {
                                let content_w = (size.x - 32.0).max(200.0);
                                ui.set_width(content_w);
                                ui.spacing_mut().item_spacing = vec2(8.0, 14.0);
                                if let Some((msg, ok, _)) = self.page_notice.clone() {
                                    if ok {
                                        ui.label(
                                            egui::RichText::new(msg)
                                                .font(sans(12.0))
                                                .color(t.success_text()),
                                        );
                                    } else {
                                        error_banner(ui, t, &msg);
                                    }
                                }
                                match self.tab {
                                    DashTab::Overview => self.overview_tab(ui, t, content_w),
                                    DashTab::Requests => self.events_tab(ui, t, content_w, now),
                                    DashTab::Pricing => self.pricing_tab(ui, t, content_w, now),
                                }
                            });
                    });

                // 主窗走 `soul_gfx` SDF 表面（`L2ModalRackFocus` 景深毛玻璃 + 七曜浅色/切角适配）
                let lite_or_focus = crate::theme::is_low_power_lite_mode() || ion_focus;
                let win_fill = if lite_or_focus {
                    if tp.is_light { tp.surface_0 } else { tp.bg_glass_strong }
                } else if tp.is_light {
                    palette::with_alpha(tp.surface_0, 226)
                } else {
                    palette::with_alpha(tp.bg_glass_strong, 206)
                };
                let mut win_st = SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(win_fill),
                    Some(tp.accent_primary),
                    None,
                    !lite_or_focus,
                    ui.ctx().input(|i| i.pointer.hover_pos()),
                );
                if lite_or_focus {
                    win_st.blur_layer = BlurSourceLayer::None;
                    win_st.refraction_strength = 0.0;
                    win_st.shadow_blur = 0.0;
                } else {
                    win_st.blur_layer = BlurSourceLayer::L2ModalRackFocus;
                    win_st.shadow_blur = if tp.is_light { 16.0 } else { 24.0 };
                    win_st.refraction_strength = tp
                        .glass_refraction
                        .max(if tp.is_light { 0.30 } else { 0.36 });
                    win_st.shimmer_strength = win_st.shimmer_strength.max(0.42);
                }
                soul_gfx::paint_sdf_surface_into_slot(ui.painter(), win_slot, win_rect, &win_st);
                if cur_theme == ThemeId::ObsidianPrism {
                    paint_obsidian_micro_brackets(
                        ui.painter(),
                        win_rect,
                        palette::with_alpha(tp.accent_primary, 190),
                        9.0,
                    );
                }
            });

        if ctx.input(|i| i.key_pressed(Key::Escape))
            && !ctx.wants_keyboard_input()
            && !popup_open_before
        {
            close = true;
        }
        if close {
            self.open = false;
        }
        if !self.intents.is_empty() {
            // 切页签等动作在本帧末尾才生效，补一帧让滑块指示器开始动画
            ctx.request_repaint();
        }
        self.run_intents(ctx, client, seq, now);
        if self.ev_query_changed_at.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
        let lite_or_no_motion = crate::theme::is_low_power_lite_mode()
            || crate::theme::active_motion_mode() == crate::theme::MotionMode::Off;
        if self.indicator.animating(now) && !lite_or_no_motion {
            ctx.request_repaint();
        } else if (self.current_loading() || now < self.spin_until) && !lite_or_no_motion {
            // 刷新图标转圈 30fps 足够，等回包期间不必满帧重绘
            ctx.request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
        } else if self.current_loading() {
            ctx.request_repaint_after(std::time::Duration::from_millis(400));
        }
        for notice in [&mut self.price_notice, &mut self.page_notice] {
            if let Some((_, _, until)) = notice {
                if now >= *until {
                    *notice = None;
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                        (*until - now).max(0.05),
                    ));
                }
            }
        }
    }

    /// 顶栏：品牌 + 七曜自适应滑块 Tabs + 刷新 / 完整页 / 关闭。返回是否关闭。
    fn header(&mut self, ui: &mut Ui, t: &OnyxTokens, now: f64, w: f32, win_pos: Pos2) -> bool {
        let tp = active_palette();
        let (rect, drag) = ui.allocate_exact_size(vec2(w, 50.0), Sense::drag());
        if drag.dragged() && !self.maximized {
            self.pos = Some(win_pos + drag.drag_delta());
        }
        let p = ui.painter().clone();
        p.hline(
            (rect.left() + 8.0)..=(rect.right() - 8.0),
            rect.bottom() - 0.5,
            Stroke::new(tp.border_width.max(0.75), tp.hairline),
        );

        // 左：品牌
        let cy = rect.center().y;
        paint_onyx_icon(
            &p,
            pos2(rect.left() + 14.0 + 8.0, cy),
            16.0,
            OnyxIcon::Sliders,
            tp.accent_primary,
            2.0,
            0.0,
            false,
        );
        p.text(
            pos2(rect.left() + 14.0 + 16.0 + 7.0, cy),
            Align2::LEFT_CENTER,
            "Powertools",
            sans(14.0),
            tp.text_primary,
        );

        // 中：七曜自适应滑块 Tabs
        let font = sans(12.0);
        let widths: Vec<f32> = DashTab::ALL
            .iter()
            .map(|d| text_width(&p, d.label_zh(), font.clone()) + 22.0)
            .collect();
        let tab_h = 24.0;
        let track_w = widths.iter().sum::<f32>() + 2.0 * (widths.len() - 1) as f32 + 6.0;
        let track = Rect::from_center_size(rect.center(), vec2(track_w, tab_h + 6.0));
        let track_r = if tp.use_chamfer {
            3u8
        } else if tp.is_light {
            5u8
        } else {
            15u8
        };
        let ind_r = if tp.use_chamfer {
            2u8
        } else if tp.is_light {
            4u8
        } else {
            12u8
        };
        p.rect_filled(
            track,
            CornerRadius::same(track_r),
            palette::with_alpha(t.tabs_track(), if tp.is_light { 225 } else { 196 }),
        );
        p.rect_stroke(
            track,
            CornerRadius::same(track_r),
            Stroke::new(tp.border_width.max(0.75), tp.hairline),
            StrokeKind::Inside,
        );
        let mut tab_rects = Vec::with_capacity(widths.len());
        let mut x = track.left() + 3.0;
        for wv in &widths {
            tab_rects.push(Rect::from_min_size(
                pos2(x, track.top() + 3.0),
                vec2(*wv, tab_h),
            ));
            x += wv + 2.0;
        }
        let active = self.tab.index();
        let target_rel = tab_rects[active].translate(-track.min.to_vec2());
        let ind = self
            .indicator
            .update(active, target_rel, now)
            .translate(track.min.to_vec2());
        if !tp.is_light {
            p.rect_filled(
                ind.translate(vec2(0.0, 1.0)),
                CornerRadius::same(ind_r),
                palette::with_alpha(tp.bg_deep, 64),
            );
        }
        p.rect_filled(ind, CornerRadius::same(ind_r), tp.surface_1);
        p.rect_stroke(
            ind,
            CornerRadius::same(ind_r),
            Stroke::new(0.8_f32, palette::with_alpha(tp.accent_primary, 138)),
            StrokeKind::Inside,
        );
        for (i, tab) in DashTab::ALL.iter().enumerate() {
            let resp = ui.interact(tab_rects[i], Id::new(("pt_dash_tab", i)), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let col = if i == active {
                if tp.is_light {
                    tp.accent_primary
                } else {
                    tp.text_primary
                }
            } else if resp.hovered() {
                tp.text_primary
            } else {
                tp.text_muted
            };
            p.text(
                tab_rects[i].center(),
                Align2::CENTER_CENTER,
                tab.label_zh(),
                font.clone(),
                col,
            );
            if resp.clicked() && i != active {
                self.intents.push(Intent::SwitchTab(*tab));
            }
        }

        // 右：刷新 / 应用内最大化 / 浏览器打开完整页 / 关闭
        let mut closed = false;
        let right = rect.right() - 14.0;
        let close_rect = Rect::from_center_size(pos2(right - 14.0, cy), vec2(28.0, 28.0));
        let page_rect = close_rect.translate(vec2(-31.0, 0.0));
        let max_rect = page_rect.translate(vec2(-31.0, 0.0));
        let refresh_rect = max_rect.translate(vec2(-31.0, 0.0));
        let spin = if self.current_loading() || now < self.spin_until {
            ((now * 360.0 / 0.65) % 360.0) as f32
        } else {
            0.0
        };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(refresh_rect));
        if tool_button(&mut child, t, OnyxIcon::Refresh, 15.0, spin, "刷新数据").clicked() {
            self.spin_until = now + 0.65;
            self.refresh_current();
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(max_rect));
        let (icon, tip) = if self.maximized {
            (OnyxIcon::Restore, "还原为浮窗")
        } else {
            (OnyxIcon::Maximize, "在应用内铺满窗口")
        };
        if tool_button(&mut child, t, icon, 14.0, 0.0, tip).clicked() {
            self.maximized = !self.maximized;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(page_rect));
        let opening = self.open_rx.is_some();
        if tool_button(
            &mut child,
            t,
            OnyxIcon::External,
            14.0,
            0.0,
            if opening {
                "正在打开浏览器..."
            } else {
                "在浏览器打开完整页"
            },
        )
        .clicked()
            && !opening
        {
            self.intents.push(Intent::OpenFullPage);
        }
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(close_rect));
        if tool_button(&mut child, t, OnyxIcon::Close, 14.0, 0.0, "关闭（Esc）").clicked() {
            closed = true;
        }
        closed
    }

    // ═════════════════════════════════════════════════════════════════════
    // 概览页
    // ═════════════════════════════════════════════════════════════════════

    fn overview_tab(&mut self, ui: &mut Ui, t: &OnyxTokens, w: f32) {
        // 顶部筛选栏：统计区间 + 时间说明
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
            let options: Vec<(String, String)> = RangeKey::ALL
                .iter()
                .map(|r| (r.as_param().to_string(), r.label_zh().to_string()))
                .collect();
            if let Some(v) = onyx_select(
                ui,
                "pt_dash_range",
                t,
                self.range.as_param(),
                &options,
                150.0,
                220.0,
            ) {
                self.range = RangeKey::from_param(&v);
                self.prefs_dirty = true;
                self.intents.push(Intent::FetchOverview);
            }
            let gen = self
                .overview
                .data
                .as_ref()
                .and_then(|d| d.generated_at)
                .filter(|g| *g > 0.0)
                .unwrap_or_else(wall_ms);
            let off = local_offset_minutes();
            let desc = format!(
                "{} - 现在 · {}",
                fmt_ymd_hm(gen - self.range.span_ms(), off),
                if self.overview.loading {
                    "正在刷新"
                } else {
                    "按模型服务商请求实时汇总"
                }
            );
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            paint_tabular(
                ui.painter(),
                pos2(r.left(), r.center().y),
                Align2::LEFT_CENTER,
                &desc,
                12.0,
                t.muted_foreground,
            );
        });

        let Some(data) = self.overview.data.clone() else {
            self.fetch_state_placeholder(ui, t, StateFor::Overview);
            return;
        };
        if let Some(err) = &self.overview.error {
            error_banner(
                ui,
                t,
                &format!("刷新失败，显示的是上次数据：{}", err.summary()),
            );
        }

        self.kpi_row(ui, t, &data, w);
        self.heatmap_card(ui, t, &data, w);
        self.health_card(ui, t, &data, w);
        self.distribution_row(ui, t, &data, w);
    }

    fn fetch_state_placeholder(&mut self, ui: &mut Ui, t: &OnyxTokens, which: StateFor) {
        let (loading, err) = match which {
            StateFor::Overview => (self.overview.loading, self.overview.error.clone()),
            StateFor::Events => (self.events.loading, self.events.error.clone()),
            StateFor::Pricing => (self.pricing.loading, self.pricing.error.clone()),
        };
        let retry = match err {
            Some(e) if e.is_unsupported() => empty_state(
                ui,
                t,
                OnyxIcon::Sliders,
                "当前内核没有提供 Powertools 接口",
                "升级 AgentSoul 内核到包含 /api/powertools/* 的版本后，这里会显示请求遥测、热力图与价格表。",
                Some("重新检测"),
            ),
            Some(e) => empty_state(
                ui,
                t,
                OnyxIcon::Refresh,
                "暂时取不到数据",
                &format!("{}。已自动退避重试，也可以手动重试。", e.summary()),
                Some("重试"),
            ),
            None if loading => {
                empty_state(ui, t, OnyxIcon::Refresh, "正在向内核拉取数据...", "", None)
            }
            None => empty_state(ui, t, OnyxIcon::Sliders, "暂无数据", "", Some("刷新")),
        };
        if retry {
            self.intents.push(match which {
                StateFor::Overview => Intent::FetchOverview,
                StateFor::Events => Intent::FetchEvents { reset: false },
                StateFor::Pricing => Intent::FetchPricing,
            });
        }
    }

    fn kpi_row(&mut self, ui: &mut Ui, t: &OnyxTokens, data: &OverviewResponse, w: f32) {
        let single = w <= 620.0;
        let card_h = 186.0;
        let gap = 14.0;
        let (cols, rows) = if single { (1usize, 3usize) } else { (3, 1) };
        let card_w = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let total_h = card_h * rows as f32 + gap * (rows as f32 - 1.0);
        let (area, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());

        let req = data.kpi("requests");
        let tok = data.kpi("tokens");
        let cost = data.kpi("cost");
        let req_n = req.and_then(|k| k.value).unwrap_or(0.0);
        let (ok_sum, err_sum) = kpi_ok_error(data);

        for i in 0..3 {
            let (c, r) = if single { (0, i) } else { (i, 0) };
            let rect = Rect::from_min_size(
                pos2(
                    area.left() + c as f32 * (card_w + gap),
                    area.top() + r as f32 * (card_h + gap),
                ),
                vec2(card_w, card_h),
            );
            match i {
                0 => {
                    let lines = vec![KpiLine::Counts {
                        ok: ok_sum,
                        err: err_sum,
                    }];
                    if self.kpi_card(ui, t, rect, "请求次数", OnyxIcon::Requests, req, &lines) {
                        self.ev_status = "error".to_string();
                        // 骤降只出现在成功请求上，和「错误」同时勾选必然为空
                        self.ev_cache_drop = false;
                        self.intents.push(Intent::SwitchTab(DashTab::Requests));
                        self.intents.push(Intent::FetchEvents { reset: true });
                    }
                }
                1 => {
                    let mut lines = Vec::new();
                    if let Some((i, o)) = tok.and_then(|k| k.input.zip(k.output)) {
                        lines.push(KpiLine::Text(format!(
                            "{} 输入 / {} 输出",
                            compact_count(i as f64),
                            compact_count(o as f64)
                        )));
                    }
                    lines.push(match data.cache_hit_ratio {
                        Some(r) => KpiLine::Cache(r, tok.and_then(|k| k.cache_read)),
                        None => KpiLine::Text("缓存命中率暂无数据".to_string()),
                    });
                    self.kpi_card(ui, t, rect, "累计 Token", OnyxIcon::Tokens, tok, &lines);
                }
                _ => {
                    let mut lines = Vec::new();
                    match cost.and_then(|k| k.value) {
                        Some(v) if req_n > 0.0 => {
                            // ★ 内核口径：priced / unpriced 只数「有用量」的请求（报错没用量的不算），
                            //   不能拿总请求数减 unpriced；新内核直接给 priced 与 avgUsd。
                            let unpriced = cost.and_then(|k| k.unpriced).unwrap_or(0);
                            let priced = cost
                                .and_then(|k| k.priced)
                                .unwrap_or_else(|| (req_n as u64).saturating_sub(unpriced));
                            let avg = cost.and_then(|k| k.avg_usd).unwrap_or(if priced > 0 {
                                v / priced as f64
                            } else {
                                0.0
                            });
                            lines.push(KpiLine::Text(format!("单次均价 {}", usd(avg))));
                            if unpriced > 0 {
                                lines.push(KpiLine::Text(format!(
                                    "已定价 {priced} 次 · 未定价 {unpriced} 次"
                                )));
                            }
                        }
                        Some(_) => lines.push(KpiLine::Text("单次均价 --".to_string())),
                        None => {
                            lines.push(KpiLine::Link("尚未定价，去「价格」页填写单价".to_string()))
                        }
                    }
                    if self.kpi_card(ui, t, rect, "费用", OnyxIcon::Receipt, cost, &lines) {
                        self.intents.push(Intent::SwitchTab(DashTab::Pricing));
                    }
                }
            }
        }
    }

    /// 单张 KPI 卡：左上 5% 蓝釉渐变 + 右上 28×28 图标盒 + 26px 数值 + 明细 + 底部 Sparkline。返回明细里的可点区域是否被点击。
    #[allow(clippy::too_many_arguments)]
    fn kpi_card(
        &mut self,
        ui: &mut Ui,
        t: &OnyxTokens,
        rect: Rect,
        label: &str,
        icon: OnyxIcon,
        kpi: Option<&KpiItem>,
        lines: &[KpiLine],
    ) -> bool {
        let tp = active_palette();
        let p = ui.painter().clone();
        let kpi_fill = palette::with_alpha(t.kpi_glaze(), if tp.is_light { 246 } else { 222 });
        let mut kst = SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(kpi_fill),
            Some(tp.accent_primary),
            None,
            true,
            ui.ctx().input(|i| i.pointer.hover_pos()),
        );
        kst.blur_layer = BlurSourceLayer::None;
        soul_gfx::paint_sdf_surface(&p, rect, &kst);
        if !tp.use_chamfer && !tp.is_light {
            // 非切角深色主题叠加轻柔左上斜角釉面微光（严格内缩 1px 零刺边）
            paint_linear_gradient_rect(
                &p,
                rect.shrink(1.0),
                (tp.card_radius.clamp(6.0, 14.0) - 1.0).max(2.0),
                155.0,
                palette::with_alpha(tp.accent_primary, 16),
                Color32::TRANSPARENT,
                0.55,
            );
        }
        if active_theme() == ThemeId::ObsidianPrism {
            paint_obsidian_micro_brackets(
                &p,
                rect,
                palette::with_alpha(tp.accent_primary, 130),
                6.5,
            );
        }
        let inner = Rect::from_min_max(
            pos2(rect.left() + 16.0, rect.top() + 15.0),
            pos2(rect.right() - 16.0, rect.bottom() - 15.0),
        );
        // 顶行：指标名（含环比）+ 图标盒
        let icon_box =
            Rect::from_min_size(pos2(inner.right() - 28.0, inner.top()), vec2(28.0, 28.0));
        p.rect_filled(icon_box, CornerRadius::same(8), t.icon_box());
        paint_onyx_icon(
            &p,
            icon_box.center(),
            15.0,
            icon,
            t.primary,
            1.9,
            0.0,
            false,
        );
        let label_text = match kpi.and_then(|k| k.delta_pct) {
            Some(d) => format!("{label} · 较上期 {}", delta_pct(d)),
            None => label.to_string(),
        };
        let label_rect = Rect::from_min_max(
            pos2(inner.left(), inner.top()),
            pos2(icon_box.left() - 8.0, icon_box.bottom()),
        );
        let g = ui.painter().layout_job(super::widgets::tabular_job(
            &label_text,
            12.0,
            t.muted_foreground,
        ));
        let lg = if g.size().x > label_rect.width() {
            trunc_galley(
                &p,
                &label_text,
                sans(12.0),
                t.muted_foreground,
                label_rect.width(),
            )
        } else {
            g
        };
        p.galley(
            pos2(label_rect.left(), label_rect.center().y - lg.size().y * 0.5),
            lg,
            t.muted_foreground,
        );

        // 核心数值
        let value_text = kpi
            .and_then(|k| k.display.clone())
            .or_else(|| {
                kpi.and_then(|k| k.value).map(|v| {
                    if label == "费用" {
                        usd(v)
                    } else {
                        compact_count(v)
                    }
                })
            })
            .unwrap_or_else(|| "--".to_string());
        let vr = paint_tabular(
            &p,
            pos2(inner.left(), icon_box.bottom() + 8.0),
            Align2::LEFT_TOP,
            &value_text,
            26.0,
            t.foreground,
        );

        // 明细
        let mut y = vr.bottom() + 8.0;
        let mut clicked = false;
        for (li, line) in lines.iter().enumerate() {
            let line_rect = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), 17.0));
            match line {
                KpiLine::Counts { ok, err } => {
                    let c = pos2(line_rect.left() + 3.0, line_rect.center().y);
                    status_dot(&p, c, t.success);
                    let r1 = paint_tabular(
                        &p,
                        pos2(c.x + 9.0, c.y),
                        Align2::LEFT_CENTER,
                        &format!("{ok} 成功"),
                        12.0,
                        t.success_text(),
                    );
                    let c2 = pos2(r1.right() + 12.0 + 3.0, c.y);
                    status_dot(&p, c2, t.error);
                    let r2 = paint_tabular(
                        &p,
                        pos2(c2.x + 9.0, c.y),
                        Align2::LEFT_CENTER,
                        &format!("{err} 错误"),
                        12.0,
                        t.error_text(),
                    );
                    if *err > 0 {
                        let hit = Rect::from_min_max(
                            pos2(c2.x - 4.0, line_rect.top()),
                            pos2(r2.right(), line_rect.bottom()),
                        );
                        let resp = ui
                            .interact(hit, Id::new(("pt_kpi_err", li)), Sense::click())
                            .on_hover_text("查看错误请求");
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            clicked = true;
                        }
                    }
                }
                KpiLine::Cache(r, read) => {
                    let tone = cache_tone(Some(*r), false);
                    let r0 = paint_tabular(
                        &p,
                        pos2(line_rect.left(), line_rect.center().y),
                        Align2::LEFT_CENTER,
                        "缓存命中",
                        12.0,
                        t.muted_foreground,
                    );
                    let col = match tone {
                        CacheTone::High => t.success_text(),
                        CacheTone::Low => t.warning,
                        CacheTone::Drop => t.error_text(),
                        CacheTone::Neutral => t.foreground,
                    };
                    let r1 = paint_tabular(
                        &p,
                        pos2(r0.right() + 4.0, line_rect.center().y),
                        Align2::LEFT_CENTER,
                        &pct1(*r),
                        12.0,
                        col,
                    );
                    if let Some(n) = read {
                        paint_tabular(
                            &p,
                            pos2(r1.right() + 4.0, line_rect.center().y),
                            Align2::LEFT_CENTER,
                            &format!("({})", compact_count(*n as f64)),
                            12.0,
                            t.muted_foreground,
                        );
                    }
                }
                KpiLine::Text(s) => {
                    paint_tabular(
                        &p,
                        pos2(line_rect.left(), line_rect.center().y),
                        Align2::LEFT_CENTER,
                        s,
                        12.0,
                        t.muted_foreground,
                    );
                }
                KpiLine::Link(s) => {
                    let r = paint_tabular(
                        &p,
                        pos2(line_rect.left(), line_rect.center().y),
                        Align2::LEFT_CENTER,
                        s,
                        12.0,
                        t.primary,
                    );
                    let resp = ui.interact(r, Id::new(("pt_kpi_link", label)), Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        clicked = true;
                    }
                }
            }
            y += 19.0;
        }

        // 底部 Sparkline（8% 面积 + 1.5px 折线）
        let spark = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 34.0), inner.max);
        let series: Vec<f64> = kpi.map(|k| k.series.clone()).unwrap_or_default();
        paint_spark(&p, t, spark, &series);
        clicked
    }

    fn heatmap_card(&mut self, ui: &mut Ui, t: &OnyxTokens, data: &OverviewResponse, w: f32) {
        let has_cost = data.heatmap.cells.iter().any(|c| c.cost_usd.is_some());
        if !has_cost && self.heat_metric == HeatMetric::Cost {
            self.heat_metric = HeatMetric::Tokens;
        }
        pt_sdf_card(ui, None, |ui| {
            ui.set_width(w - 2.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            // 卡片头：左标题，右 Token | 请求 | 费用 胶囊切换
            let head_w = w - 2.0;
            let (head, _) = ui.allocate_exact_size(vec2(head_w, 54.0), Sense::hover());
            ui.painter().text(
                pos2(head.left() + 16.0, head.center().y),
                Align2::LEFT_CENTER,
                "用量热力图",
                sans(14.0),
                t.foreground,
            );
            let tabs_slot = Rect::from_min_max(
                pos2(head.left() + 140.0, head.top()),
                pos2(head.right() - 16.0, head.bottom()),
            );
            let mut tabs_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(tabs_slot)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            let sel = match self.heat_metric {
                HeatMetric::Tokens => 0,
                HeatMetric::Requests => 1,
                HeatMetric::Cost => 2,
            };
            if let Some(i) = pill_tabs(
                &mut tabs_ui,
                "pt_heat_metric",
                t,
                &["Token", "请求", "费用"],
                sel,
                &[false, false, !has_cost],
            ) {
                self.heat_metric = match i {
                    0 => HeatMetric::Tokens,
                    1 => HeatMetric::Requests,
                    _ => HeatMetric::Cost,
                };
                self.prefs_dirty = true;
            }
            let inner_w = head_w - 32.0;
            let grid_w = inner_w.max(430.0);
            let need_scroll = grid_w > inner_w + 0.5;
            let metric = self.heat_metric;
            let draw = |ui: &mut Ui| {
                paint_heatmap(ui, t, data, metric, grid_w);
            };
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                if need_scroll {
                    ScrollArea::horizontal()
                        .id_salt("pt_heat_scroll")
                        .max_width(inner_w)
                        .show(ui, draw);
                } else {
                    ui.vertical(draw);
                }
            });
            ui.add_space(14.0);
        });
    }

    fn health_card(&mut self, ui: &mut Ui, t: &OnyxTokens, data: &OverviewResponse, w: f32) {
        let (ok_sum, err_sum) = kpi_ok_error(data);
        let overall = if ok_sum + err_sum > 0 {
            format!("{} 成功", pct0(ok_sum as f64 / (ok_sum + err_sum) as f64))
        } else {
            "暂无请求".to_string()
        };
        let mut drill: Option<String> = None;
        pt_sdf_card(ui, None, |ui| {
            ui.set_width(w - 2.0);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let (head, _) = ui.allocate_exact_size(vec2(w - 2.0, 46.0), Sense::hover());
            ui.painter().text(
                pos2(head.left() + 16.0, head.center().y + 2.0),
                Align2::LEFT_CENTER,
                "模型健康时间线",
                sans(14.0),
                t.foreground,
            );
            paint_tabular(
                ui.painter(),
                pos2(head.right() - 16.0, head.center().y + 2.0),
                Align2::RIGHT_CENTER,
                &overall,
                12.0,
                t.muted_foreground,
            );
            if data.health.is_empty() {
                let (r, _) = ui.allocate_exact_size(vec2(w - 2.0, 40.0), Sense::hover());
                ui.painter().text(
                    pos2(r.left() + 16.0, r.center().y),
                    Align2::LEFT_CENTER,
                    "所选区间内没有模型请求",
                    sans(12.0),
                    t.muted_foreground,
                );
                return;
            }
            let narrow = w <= 620.0;
            let (name_w, pct_w) = if narrow { (108.0, 38.0) } else { (135.0, 44.0) };
            let inner_w = w - 2.0 - 32.0;
            for (ri, row) in data.health.iter().take(8).enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(w - 2.0, 26.0), Sense::hover());
                let rr = Rect::from_min_max(
                    pos2(r.left() + 16.0, r.top()),
                    pos2(r.left() + 16.0 + inner_w, r.bottom()),
                );
                if let Some(model) = paint_health_row(ui, t, rr, row, ri, name_w, pct_w) {
                    drill = Some(model);
                }
            }
            ui.add_space(12.0);
        });
        if let Some(model) = drill {
            self.ev_model = model;
            self.intents.push(Intent::SwitchTab(DashTab::Requests));
            self.intents.push(Intent::FetchEvents { reset: true });
        }
    }

    fn distribution_row(&mut self, ui: &mut Ui, t: &OnyxTokens, data: &OverviewResponse, w: f32) {
        let single = w <= 620.0;
        let gap = 14.0;
        let card_w = if single { w } else { (w - gap) * 0.5 };
        let tokens: Vec<(String, f64)> = data
            .distribution
            .iter()
            .map(|d| (d.model.clone(), d.tokens as f64))
            .collect();
        let costs: Vec<(String, f64)> = data
            .distribution
            .iter()
            .filter_map(|d: &DistItem| d.cost_usd.map(|c| (d.model.clone(), c)))
            .collect();
        let token_total: f64 = tokens.iter().map(|(_, v)| v).sum();
        let cost_total: f64 = costs.iter().map(|(_, v)| v).sum();
        let token_card = DistCard {
            title: "Token 分布",
            items: &tokens,
            total_text: compact_count(token_total),
            unit: "Token",
            fmt: &compact_count,
            empty: "暂无 Token 数据",
        };
        let cost_card = DistCard {
            title: "费用分布",
            items: &costs,
            total_text: if costs.is_empty() {
                "--".to_string()
            } else {
                usd(cost_total)
            },
            unit: "费用 (USD)",
            fmt: &usd,
            empty: "暂无定价数据",
        };
        if single {
            dist_card(ui, t, card_w, &token_card);
            dist_card(ui, t, card_w, &cost_card);
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, 0.0);
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    dist_card(ui, t, card_w, &token_card);
                });
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    dist_card(ui, t, card_w, &cost_card);
                });
            });
        }
    }

    // ═════════════════════════════════════════════════════════════════════
    // 请求事件页
    // ═════════════════════════════════════════════════════════════════════

    fn events_tab(&mut self, ui: &mut Ui, t: &OnyxTokens, w: f32, now: f64) {
        // 筛选栏：搜索 + 模型 / 来源 / 结果
        let mut filters_changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            let selects_w = 150.0 + 130.0 + 120.0 + 8.0 * 3.0;
            let search_w = (w - selects_w).max(176.0);
            let before = self.ev_query.clone();
            search_box(
                ui,
                "pt_ev_search",
                t,
                &mut self.ev_query,
                "搜索事件（模型、错误、会话）",
                search_w,
            );
            if self.ev_query != before {
                self.ev_query_changed_at = Some(now);
            }
            let mut models: Vec<(String, String)> = vec![(String::new(), "全部模型".to_string())];
            models.extend(self.known_models.iter().map(|m| (m.clone(), m.clone())));
            if let Some(v) =
                onyx_select(ui, "pt_ev_model", t, &self.ev_model, &models, 150.0, 150.0)
            {
                self.ev_model = v;
                filters_changed = true;
            }
            let mut sources: Vec<(String, String)> = vec![(String::new(), "全部来源".to_string())];
            let mut src_list = self.known_sources.clone();
            for s in ["harness", "chat", "huanqi", "autonomy", "other"] {
                if !src_list.iter().any(|x| x == s) {
                    src_list.push(s.to_string());
                }
            }
            sources.extend(src_list.iter().map(|s| (s.clone(), source_label(s))));
            if let Some(v) = onyx_select(
                ui,
                "pt_ev_source",
                t,
                &self.ev_source,
                &sources,
                130.0,
                130.0,
            ) {
                self.ev_source = v;
                filters_changed = true;
            }
            // ★ 「缓存骤降」并进结果下拉：骤降只会出现在成功的请求上（docs 3.2），
            //   选它 = status 不限 + cacheDrop=1，不必再占一个控件位。
            let statuses: Vec<(String, String)> = [
                ("all", "全部结果"),
                ("ok", "成功"),
                ("error", "错误"),
                ("aborted", "中止"),
                (STATUS_CACHE_DROP, "缓存骤降"),
            ]
            .iter()
            .map(|(v, l)| (v.to_string(), l.to_string()))
            .collect();
            let current = if self.ev_cache_drop {
                STATUS_CACHE_DROP
            } else {
                self.ev_status.as_str()
            };
            if let Some(v) = onyx_select(ui, "pt_ev_status", t, current, &statuses, 120.0, 120.0) {
                if v == STATUS_CACHE_DROP {
                    self.ev_cache_drop = true;
                    self.ev_status = "all".to_string();
                } else {
                    self.ev_cache_drop = false;
                    self.ev_status = v;
                }
                filters_changed = true;
            }
        });
        if !self.ev_session.is_empty() {
            // 会话筛选（由侧栏下钻带入）：显示并允许清除
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                let label = format!("只看会话 {}", self.ev_session);
                let (r, _) = ui.allocate_exact_size(
                    vec2((w - 90.0).clamp(120.0, 520.0), 30.0),
                    Sense::hover(),
                );
                text_in(
                    ui.painter(),
                    r,
                    Align2::LEFT_CENTER,
                    &label,
                    sans(12.0),
                    t.muted_foreground,
                );
                if secondary_button(ui, t, "清除", true).clicked() {
                    self.ev_session.clear();
                    filters_changed = true;
                }
            });
        }
        if filters_changed {
            self.ev_query_sent = self.ev_query.trim().to_string();
            self.ev_query_changed_at = None;
            self.intents.push(Intent::FetchEvents { reset: true });
        }

        let Some(data) = self.events.data.clone() else {
            self.fetch_state_placeholder(ui, t, StateFor::Events);
            return;
        };
        if let Some(err) = &self.events.error {
            error_banner(
                ui,
                t,
                &format!("刷新失败，显示的是上次数据：{}", err.summary()),
            );
        }

        let off = local_offset_minutes();
        // 卡片内宽不足 840px 时横向滚动，保证 9 列定宽不串列
        let inner_w = w - 2.0;
        let table_w = inner_w.max(840.0);
        let draw = |ui: &mut Ui| paint_events_table(ui, t, &data.items, table_w, off);
        pt_sdf_card(ui, None, |ui| {
            ui.set_width(inner_w);
            if table_w > inner_w + 0.5 {
                ScrollArea::horizontal()
                    .id_salt("pt_ev_table_scroll")
                    .max_width(w - 2.0)
                    .show(ui, draw);
            } else {
                draw(ui);
            }
        });

        // 分页：左侧页码说明，右侧上一页 / 下一页
        let page = self.page_index();
        let has_next = data.next_before.is_some();
        let loading = self.events.loading;
        let (row, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        let info = format!(
            "第 {page} 页 · 本页 {} 条{}",
            data.items.len(),
            if loading { " · 加载中" } else { "" }
        );
        paint_tabular(
            ui.painter(),
            pos2(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            &info,
            12.0,
            t.muted_foreground,
        );
        let mut pager = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        pager.spacing_mut().item_spacing = vec2(8.0, 0.0);
        if secondary_button(&mut pager, t, "下一页", has_next && !loading).clicked() {
            self.intents.push(Intent::EventsPage(1));
        }
        if secondary_button(&mut pager, t, "上一页", page > 1 && !loading).clicked() {
            self.intents.push(Intent::EventsPage(-1));
        }
    }

    // ═════════════════════════════════════════════════════════════════════
    // 价格页
    // ═════════════════════════════════════════════════════════════════════

    fn pricing_tab(&mut self, ui: &mut Ui, t: &OnyxTokens, w: f32, now: f64) {
        let table = self.pricing.data.clone();
        let discount = table.as_ref().map(|d| d.is_discount()).unwrap_or(false);
        let currency = table
            .as_ref()
            .map(|d| d.currency.trim().to_string())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "USD".to_string());

        // 顶部操作行：左侧口径说明，右侧控件靠右排列（right_to_left 布局下按从右到左的顺序添加）
        let (row, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        ui.painter().text(
            pos2(row.left(), row.center().y),
            Align2::LEFT_CENTER,
            format!("每百万 Token 单价 ({currency})"),
            sans(12.0),
            t.muted_foreground,
        );
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        bar.spacing_mut().item_spacing = vec2(8.0, 0.0);
        self.pricing_toolbar(&mut bar, t, table.as_ref(), discount, now);

        if let Some((msg, ok, _)) = &self.price_notice {
            let col = if *ok {
                t.success_text()
            } else {
                t.error_text()
            };
            ui.label(egui::RichText::new(msg).font(sans(12.0)).color(col));
        }

        let Some(table) = table else {
            self.fetch_state_placeholder(ui, t, StateFor::Pricing);
            return;
        };
        self.pricing_body(ui, t, table, discount, w);
    }

    /// 价格页右上角控件：浏览态（口径开关 / 重新拉取 / 编辑）与编辑态（添加模型 / 取消 / 保存）。
    fn pricing_toolbar(
        &mut self,
        ui: &mut Ui,
        t: &OnyxTokens,
        table: Option<&PricingTable>,
        discount: bool,
        now: f64,
    ) {
        if self.draft.is_none() {
            if table.is_some() && secondary_button(ui, t, "编辑", !self.pricing.loading).clicked()
            {
                if let Some(tb) = &table {
                    self.draft = Some(PriceDraft::from_table(tb, discount));
                }
            }
            let label = if self.pricing.loading && !self.price_saving {
                "正在拉取..."
            } else {
                "重新拉取价格"
            };
            if secondary_button(ui, t, label, !self.pricing.loading).clicked() {
                self.intents.push(Intent::FetchPricing);
            }
            if let Some(tb) = &table {
                if let Some(i) = segmented(
                    ui,
                    "pt_price_mode",
                    t,
                    &["正式标准价", "含 API 优惠"],
                    if discount { 1 } else { 0 },
                ) {
                    let mode = if i == 1 { "discount" } else { "standard" };
                    let mut local = (*tb).clone();
                    local.mode = mode.to_string();
                    self.pricing.data = Some(local);
                    self.intents
                        .push(Intent::PostPricing(json!({ "mode": mode })));
                }
            }
        } else {
            let valid = self.draft.as_ref().map(|d| d.is_valid()).unwrap_or(false);
            let save_label = if self.price_saving {
                "正在保存..."
            } else {
                "保存"
            };
            if primary_button(ui, t, save_label, valid && !self.price_saving).clicked() {
                if let (Some(d), Some(tb)) = (&self.draft, &table) {
                    match d.to_table(tb) {
                        Ok(full) => {
                            // ★ 不能把 GET 回来的整张表原样 POST：内核拒收 source / updatedAt / seenModels 等字段
                            self.intents.push(Intent::PostPricing(full.to_post_body()));
                        }
                        Err(e) => {
                            self.price_notice = Some((e, false, now + 5.0));
                        }
                    }
                }
            }
            if secondary_button(ui, t, "取消", !self.price_saving).clicked() {
                self.draft = None;
            }
            if secondary_button(ui, t, "添加模型", !self.price_saving).clicked() {
                if let Some(d) = self.draft.as_mut() {
                    d.rows.push(PriceDraftRow {
                        group: String::new(),
                        model: String::new(),
                        tags: String::new(),
                        prices: Default::default(),
                        origin: None,
                    });
                }
            }
            // 草稿里还缺已用未定价的模型时，给一个一键补齐（标准价草稿才给：新模型得先有标准价）
            let seen = table.map(|tb| tb.unpriced_seen()).unwrap_or_default();
            let missing = match &self.draft {
                Some(d) if !d.discount && !seen.is_empty() => d.clone().append_seen(&seen),
                _ => 0,
            };
            if missing > 0 && secondary_button(ui, t, "加入已用模型", !self.price_saving).clicked()
            {
                if let Some(d) = self.draft.as_mut() {
                    d.append_seen(&seen);
                }
            }
        }
    }

    /// 价格页正文：错误横幅、编辑表或只读表、空表引导与表尾说明。
    fn pricing_body(
        &mut self,
        ui: &mut Ui,
        t: &OnyxTokens,
        table: PricingTable,
        discount: bool,
        w: f32,
    ) {
        if let Some(err) = &self.pricing.error {
            error_banner(
                ui,
                t,
                &format!("刷新失败，显示的是上次数据：{}", err.summary()),
            );
        }

        if let Some(mut draft) = self.draft.take() {
            if draft.discount {
                muted_line(
                    ui,
                    t,
                    "正在编辑「含 API 优惠」口径：只填写有优惠的单价，留空表示沿用标准价。",
                );
            } else {
                muted_line(ui, t, "正在编辑「正式标准价」：单价单位为每百万 Token 美元，留空表示未定价；请以服务商官方价格为准。");
            }
            paint_price_editor(ui, t, &mut draft, &table, w);
            self.draft = Some(draft);
            return;
        }

        // ★ 内核附带的 seenModels：有请求但还没定价的模型可以一键加入草稿（docs 4 节，与网页端一致），
        //   免得用户手敲模型名——名字要和请求记录忽略大小写对上才算得出费用。
        let seen = table.unpriced_seen();
        if table.models.is_empty() {
            let label = if seen.is_empty() {
                "添加模型".to_string()
            } else {
                format!("从已用的 {} 个模型开始填写", seen.len())
            };
            if empty_state(
                ui,
                t,
                OnyxIcon::Receipt,
                "还没有价格数据",
                "内核没有内置这些模型的价格。点「编辑」添加模型与单价（每百万 Token 美元），未定价的请求费用显示为 -。",
                Some(label.as_str()),
            ) {
                let d = if seen.is_empty() {
                    let mut d = PriceDraft::from_table(&table, discount);
                    d.rows.push(PriceDraftRow {
                        group: String::new(),
                        model: String::new(),
                        tags: String::new(),
                        prices: Default::default(),
                        origin: None,
                    });
                    d
                } else {
                    PriceDraft::with_seen(&table)
                };
                self.draft = Some(d);
            }
        } else {
            if !seen.is_empty() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
                    let names: Vec<String> = seen
                        .iter()
                        .take(6)
                        .map(|s| format!("{}（{} 次）", s.model.trim(), s.requests))
                        .collect();
                    let text = format!(
                        "有请求但还没定价：{}{}",
                        names.join("、"),
                        if seen.len() > 6 { " 等" } else { "" }
                    );
                    let btn_w = 132.0;
                    let (r, _) = ui.allocate_exact_size(
                        vec2((w - btn_w - 10.0).max(120.0), 30.0),
                        Sense::hover(),
                    );
                    text_in(
                        ui.painter(),
                        r,
                        Align2::LEFT_CENTER,
                        &text,
                        sans(12.0),
                        t.muted_foreground,
                    );
                    if secondary_button(ui, t, "加入价格表并填写", !self.pricing.loading).clicked()
                    {
                        self.draft = Some(PriceDraft::with_seen(&table));
                    }
                });
            }
            pt_sdf_card(ui, None, |ui| {
                ui.set_width(w - 2.0);
                paint_price_table(ui, t, &table, discount, w - 2.0);
            });
        }
        for note in &table.notes {
            muted_line(ui, t, note);
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum StateFor {
    Overview,
    Events,
    Pricing,
}

/// KPI 卡明细行。
enum KpiLine {
    Counts {
        ok: u64,
        err: u64,
    },
    /// 缓存命中率与缓存读取 Token 数（新内核给 `cacheRead`）
    Cache(f64, Option<u64>),
    Text(String),
    Link(String),
}

// ═════════════════════════════════════════════════════════════════════════════
// 绘制函数
// ═════════════════════════════════════════════════════════════════════════════

fn error_banner(ui: &mut Ui, t: &OnyxTokens, text: &str) {
    Frame::NONE
        .fill(alpha(t.error, 0.08))
        .stroke(Stroke::new(1.0_f32, alpha(t.error, 0.3)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(text)
                    .font(sans(12.0))
                    .color(t.error_text()),
            );
        });
}

/// Sparkline：viewBox 300×36 拉伸填满，8% 面积 + 1.5px 折线；数据不足两点时画一条贴底基线。
fn paint_spark(p: &egui::Painter, t: &OnyxTokens, rect: Rect, series: &[f64]) {
    let vals: Vec<f32> = series
        .iter()
        .map(|v| {
            if v.is_finite() {
                v.max(0.0) as f32
            } else {
                0.0
            }
        })
        .collect();
    if vals.len() < 2 {
        p.hline(
            rect.x_range(),
            rect.bottom() - 2.0,
            Stroke::new(1.5_f32, alpha(t.primary, 0.5)),
        );
        return;
    }
    let max = vals.iter().cloned().fold(0.0_f32, f32::max);
    let n = vals.len();
    let pts: Vec<Pos2> = vals
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = rect.left() + rect.width() * i as f32 / (n - 1) as f32;
            let norm = if max > 0.0 { v / max } else { 0.0 };
            let y = rect.bottom() - 2.0 - norm * (rect.height() - 4.0);
            pos2(x, y)
        })
        .collect();
    let fill = alpha(t.primary, 0.08);
    let mut mesh = Mesh::default();
    for (i, pt) in pts.iter().enumerate() {
        let idx = (i * 2) as u32;
        mesh.vertices.push(Vertex {
            pos: *pt,
            uv: WHITE_UV,
            color: fill,
        });
        mesh.vertices.push(Vertex {
            pos: pos2(pt.x, rect.bottom()),
            uv: WHITE_UV,
            color: fill,
        });
        if i + 1 < pts.len() {
            mesh.add_triangle(idx, idx + 1, idx + 2);
            mesh.add_triangle(idx + 2, idx + 1, idx + 3);
        }
    }
    p.add(Shape::mesh(mesh));
    p.add(Shape::line(pts, Stroke::new(1.5_f32, t.primary)));
}

/// 热力图每格的档位（0 = 空格，1..=4 四档主色），按所选指标相对本图最大值分档。
///
/// ★ 内核的 `level` 是按请求数分档的：只在「请求」指标下、且请求数全为 0（旧内核只给 level）时拿来兜底。
///   Token / 费用指标全为 0 时就该是一片空格，不能借请求数的档位冒充用量；
///   费用指标下未定价的日子（`costUsd` 为 null）也画成空格，悬停说明里再标「未定价」。
pub fn heat_levels(slots: &[Option<&HeatCell>], metric: HeatMetric) -> Vec<u8> {
    let value_of = |c: &HeatCell| -> f64 {
        match metric {
            HeatMetric::Tokens => c.tokens as f64,
            HeatMetric::Requests => c.requests as f64,
            HeatMetric::Cost => c.cost_usd.unwrap_or(0.0),
        }
    };
    let max = slots
        .iter()
        .flatten()
        .map(|c| value_of(c))
        .fold(0.0_f64, f64::max);
    let use_kernel_level = metric == HeatMetric::Requests && max <= 0.0;
    slots
        .iter()
        .map(|slot| match slot {
            Some(c) if use_kernel_level => c.level.unwrap_or(0).min(4) as u8,
            Some(c) => heat_level(value_of(c), max),
            None => 0,
        })
        .collect()
}

/// 371 格热力图（7 行 × 53 列，按列填充）+ 底部 5 等分时间轴。
fn paint_heatmap(
    ui: &mut Ui,
    t: &OnyxTokens,
    data: &OverviewResponse,
    metric: HeatMetric,
    grid_w: f32,
) {
    let gap = 4.0;
    let cell = ((grid_w - gap * (HEAT_COLS as f32 - 1.0)) / HEAT_COLS as f32).max(7.0);
    let grid_h = cell * HEAT_ROWS as f32 + gap * (HEAT_ROWS as f32 - 1.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(grid_w, grid_h + 22.0), Sense::hover());
    let grid = Rect::from_min_size(rect.min, vec2(grid_w, grid_h));
    let slots = heat_skeleton(&data.heatmap.cells);
    let levels = heat_levels(&slots, metric);
    let p = ui.painter();
    let hover = resp.hover_pos();
    let mut hovered: Option<usize> = None;
    for (i, &level) in levels.iter().enumerate() {
        let (col, row) = super::format::heat_cell_grid_pos(i);
        let mut r = Rect::from_min_size(
            pos2(
                grid.left() + col as f32 * (cell + gap),
                grid.top() + row as f32 * (cell + gap),
            ),
            vec2(cell, cell),
        );
        if hover
            .map(|h| r.expand(gap * 0.5).contains(h))
            .unwrap_or(false)
        {
            hovered = Some(i);
            r = r.expand(cell * 0.09);
        }
        let color = match heat_opacity(level) {
            Some(op) => opacity(t.primary, op),
            None => t.secondary,
        };
        p.rect_filled(r, CornerRadius::same(3), color);
    }
    // 时间轴
    let axis_y = grid.bottom() + 12.0;
    for (k, idx) in HEAT_AXIS_TICKS.iter().enumerate() {
        let label = slots[*idx].map(|c| date_to_md(&c.date)).unwrap_or_default();
        if label.is_empty() {
            continue;
        }
        let x = grid.left() + grid_w * k as f32 / (HEAT_AXIS_TICKS.len() - 1) as f32;
        let align = match k {
            0 => Align2::LEFT_CENTER,
            4 => Align2::RIGHT_CENTER,
            _ => Align2::CENTER_CENTER,
        };
        paint_tabular(p, pos2(x, axis_y), align, &label, 10.5, t.muted_foreground);
    }
    if let Some(i) = hovered {
        let tip = match slots[i] {
            Some(c) => {
                let mut s = format!(
                    "{} · {} 次请求 · {} Token",
                    c.date,
                    c.requests,
                    compact_count(c.tokens as f64)
                );
                if let Some(cost) = c.cost_usd {
                    s.push_str(&format!(" · {}", usd(cost)));
                } else if metric == HeatMetric::Cost && c.requests > 0 {
                    s.push_str(" · 未定价");
                }
                s
            }
            None => "无数据".to_string(),
        };
        resp.on_hover_text_at_pointer(tip);
    }
}

/// 健康轨格子的填充色：成功 `--success` 0.75、部分失败 `--warning` 0.75（与成功格同透明度）、
/// 报错 `--error` 不透明、仅记录未完成 `primary 22% + secondary`、无请求 `--secondary`。
pub fn bucket_color(t: &OnyxTokens, tone: BucketTone) -> Color32 {
    match tone {
        BucketTone::Error => t.error,
        BucketTone::Mixed => opacity(t.warning, 0.75),
        BucketTone::Ok => opacity(t.success, 0.75),
        BucketTone::Pending => t.health_pending(),
        BucketTone::Empty => t.secondary,
    }
}

/// 健康轨一行：模型名 135px | 32 桶状态轨 | 成功率 44px。点击模型名返回该模型（下钻到请求事件）。
fn paint_health_row(
    ui: &mut Ui,
    t: &OnyxTokens,
    rect: Rect,
    row: &HealthRow,
    ri: usize,
    name_w: f32,
    pct_w: f32,
) -> Option<String> {
    let p = ui.painter().clone();
    let name_rect = Rect::from_min_size(rect.min, vec2(name_w, rect.height()));
    let name_resp = ui.interact(name_rect, Id::new(("pt_health_name", ri)), Sense::click());
    let name_col = if name_resp.hovered() {
        t.foreground
    } else {
        t.secondary_foreground
    };
    text_in(
        &p,
        name_rect,
        Align2::LEFT_CENTER,
        &row.model,
        sans(12.0),
        name_col,
    );
    if name_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let (ok, err) = row.totals();
    let name_resp = name_resp.on_hover_text(format!(
        "{}{}\n成功 {ok} · 错误 {err}\n点击查看该模型的请求",
        row.model,
        if row.provider.is_empty() {
            String::new()
        } else {
            format!("（{}）", row.provider)
        }
    ));
    let rail = Rect::from_min_max(
        pos2(rect.left() + name_w + 10.0, rect.top()),
        pos2(rect.right() - pct_w - 10.0, rect.bottom()),
    );
    let n = 32usize;
    let gap = 3.0;
    let cw = ((rail.width() - gap * (n as f32 - 1.0)) / n as f32).max(2.0);
    // 桶数不足 32 时左侧补空，保证最右是最近的时间桶
    let pad = n.saturating_sub(row.buckets.len());
    let skip = row.buckets.len().saturating_sub(n);
    let rail_resp = ui.interact(rail, Id::new(("pt_health_rail", ri)), Sense::hover());
    let hover = rail_resp.hover_pos();
    let mut tip: Option<String> = None;
    for i in 0..n {
        let r = Rect::from_min_size(
            pos2(rail.left() + i as f32 * (cw + gap), rect.center().y - 8.0),
            vec2(cw, 16.0),
        );
        let bucket = if i < pad {
            None
        } else {
            row.buckets.get(skip + i - pad)
        };
        let tone = bucket
            .map(|b| bucket_tone(&b.state, b.ok, b.error))
            .unwrap_or(BucketTone::Empty);
        let color = bucket_color(t, tone);
        p.rect_filled(r, CornerRadius::same(3), color);
        if hover
            .map(|h| r.expand(gap * 0.5).contains(h))
            .unwrap_or(false)
        {
            let off = local_offset_minutes();
            tip = Some(match bucket {
                Some(b) => format!(
                    "{}成功 {} · 错误 {}{}",
                    b.start
                        .map(|s| format!("{} 起 · ", fmt_ymd_hm(s, off)))
                        .unwrap_or_default(),
                    b.ok,
                    b.error,
                    if tone == BucketTone::Mixed {
                        " · 部分失败"
                    } else {
                        ""
                    }
                ),
                None => "无请求".to_string(),
            });
        }
    }
    if let Some(tip) = tip {
        rail_resp.on_hover_text_at_pointer(tip);
    }
    let ratio = row
        .ok_ratio
        .map(normalize_ratio)
        .or_else(|| (ok + err > 0).then(|| ok as f64 / (ok + err) as f64));
    paint_tabular(
        &p,
        pos2(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        &ratio.map(pct0).unwrap_or_else(|| "--".to_string()),
        12.0,
        t.foreground,
    );
    name_resp.clicked().then(|| row.model.clone())
}

/// 一张分布卡的内容。
struct DistCard<'a> {
    title: &'a str,
    items: &'a [(String, f64)],
    total_text: String,
    unit: &'a str,
    fmt: &'a dyn Fn(f64) -> String,
    empty: &'a str,
}

/// 分布卡外壳：卡片头 + 环图区。
fn dist_card(ui: &mut Ui, t: &OnyxTokens, card_w: f32, card: &DistCard<'_>) {
    pt_sdf_card(ui, None, |ui| {
        ui.set_width(card_w - 2.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let (head, _) = ui.allocate_exact_size(vec2(card_w - 2.0, 44.0), Sense::hover());
        ui.painter().text(
            pos2(head.left() + 16.0, head.center().y + 2.0),
            Align2::LEFT_CENTER,
            card.title,
            sans(14.0),
            t.foreground,
        );
        paint_distribution(ui, t, card_w - 2.0, card);
    });
}

/// 分布卡：128px 环图 + 图例（前 5 项 + 其他）。
fn paint_distribution(ui: &mut Ui, t: &OnyxTokens, w: f32, card: &DistCard<'_>) {
    let (items, total_text, unit, fmt, empty) = (
        card.items,
        card.total_text.as_str(),
        card.unit,
        card.fmt,
        card.empty,
    );
    let mut sorted: Vec<(String, f64)> = items
        .iter()
        .filter(|(_, v)| v.is_finite() && *v > 0.0)
        .cloned()
        .collect();
    sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    if sorted.len() > 5 {
        let rest: f64 = sorted[4..].iter().map(|(_, v)| v).sum();
        sorted.truncate(4);
        sorted.push(("其他".to_string(), rest));
    }
    let (area, resp) = ui.allocate_exact_size(vec2(w, 128.0 + 18.0), Sense::hover());
    let p = ui.painter();
    let donut_rect = Rect::from_min_size(
        pos2(area.left() + 16.0, area.top() + 2.0),
        vec2(128.0, 128.0),
    );
    let c = donut_rect.center();
    let scale = 128.0 / 200.0;
    let radius = 78.0 * scale;
    let stroke_w = 12.0 * scale;
    p.circle_stroke(c, radius, Stroke::new(stroke_w, t.donut_track()));

    if sorted.is_empty() {
        p.text(
            c,
            Align2::CENTER_CENTER,
            "--",
            mono(16.0),
            t.muted_foreground,
        );
        p.text(
            pos2(donut_rect.right() + 16.0, c.y),
            Align2::LEFT_CENTER,
            empty,
            sans(12.0),
            t.muted_foreground,
        );
        return;
    }

    let values: Vec<f64> = sorted.iter().map(|(_, v)| *v).collect();
    let segs = donut_segments(&values);
    // 悬停：按指针角度与半径命中某一段
    let hovered_seg = resp.hover_pos().and_then(|h| {
        let d = h - c;
        let dist = d.length();
        if (dist - radius).abs() > stroke_w * 0.9 {
            return None;
        }
        let ang = d.y.atan2(d.x);
        segs.iter().position(|s| {
            let rel = (ang - s.start).rem_euclid(TAU);
            rel <= s.sweep
        })
    });
    for (i, s) in segs.iter().enumerate() {
        let col = if hovered_seg == Some(i) {
            t.chart[i % 5]
        } else {
            t.chart_soft(i)
        };
        let steps = ((s.sweep / TAU) * 96.0).ceil().max(2.0) as usize;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|k| {
                let a = s.start + s.sweep * k as f32 / steps as f32;
                pos2(c.x + a.cos() * radius, c.y + a.sin() * radius)
            })
            .collect();
        p.add(Shape::line(pts, Stroke::new(stroke_w, col)));
    }
    paint_tabular(
        p,
        c + vec2(0.0, -6.0),
        Align2::CENTER_CENTER,
        total_text,
        16.0,
        t.foreground,
    );
    p.text(
        c + vec2(0.0, 11.0),
        Align2::CENTER_CENTER,
        unit,
        sans(11.0),
        t.muted_foreground,
    );

    // 图例
    let legend_left = donut_rect.right() + 16.0;
    let legend_w = (area.right() - 16.0 - legend_left).max(60.0);
    let row_h = 20.0;
    let total_h = sorted.len() as f32 * row_h + (sorted.len() as f32 - 1.0) * 8.0;
    let mut y = c.y - total_h * 0.5;
    for (i, ((name, v), seg)) in sorted.iter().zip(segs.iter()).enumerate() {
        let r = Rect::from_min_size(pos2(legend_left, y), vec2(legend_w, row_h));
        p.circle_filled(pos2(r.left() + 3.5, r.center().y), 3.5, t.chart[i % 5]);
        let share_w = 42.0;
        let val_text = fmt(*v);
        let val_w = text_width(p, &val_text, mono(12.0)) + 4.0;
        let name_rect = Rect::from_min_max(
            pos2(r.left() + 14.0, r.top()),
            pos2(r.right() - share_w - 10.0 - val_w - 10.0, r.bottom()),
        );
        let name_col = if hovered_seg == Some(i) {
            t.foreground
        } else {
            t.secondary_foreground
        };
        text_in(
            p,
            name_rect,
            Align2::LEFT_CENTER,
            name,
            sans(12.0),
            name_col,
        );
        paint_tabular(
            p,
            pos2(r.right() - share_w - 10.0, r.center().y),
            Align2::RIGHT_CENTER,
            &val_text,
            12.0,
            t.foreground,
        );
        paint_tabular(
            p,
            pos2(r.right(), r.center().y),
            Align2::RIGHT_CENTER,
            &pct1(seg.share),
            11.0,
            t.muted_foreground,
        );
        y += row_h + 8.0;
    }
    if let Some(i) = hovered_seg {
        if let (Some((name, v)), Some(seg)) = (sorted.get(i), segs.get(i)) {
            resp.on_hover_text_at_pointer(format!("{name}：{}（{}）", fmt(*v), pct1(seg.share)));
        }
    }
}

/// 9 列固定列宽请求表：表头 36px、数据行 46px、单元格内边距 9/11。
const EV_COLS: [(&str, f32, bool); 9] = [
    ("时间", 148.0, false),
    ("模型", 0.0, false),
    ("结果", 74.0, false),
    ("速度 / 延迟", 98.0, true),
    ("输入", 78.0, true),
    ("缓存读取", 86.0, true),
    ("缓存命中率", 88.0, true),
    ("输出", 76.0, true),
    ("费用", 78.0, true),
];

/// 各列宽度：「模型」列吃掉剩余宽度（至少 114px）。
pub fn events_column_widths(table_w: f32) -> [f32; 9] {
    let fixed: f32 = EV_COLS.iter().map(|c| c.1).sum();
    let mut out = [0.0; 9];
    for (i, c) in EV_COLS.iter().enumerate() {
        out[i] = if c.1 > 0.0 {
            c.1
        } else {
            (table_w - fixed).max(114.0)
        };
    }
    out
}

/// 事件表的 Token 单元格：有值显示紧凑计数（`4.11K`），服务商没回报（`null`）显示弱化的「--」。
pub fn token_cell(v: Option<u64>, t: &OnyxTokens) -> (String, Color32) {
    match v {
        Some(n) => (compact_count(n as f64), t.foreground),
        None => ("--".to_string(), t.muted_foreground),
    }
}

fn paint_events_table(ui: &mut Ui, t: &OnyxTokens, items: &[RequestEvent], table_w: f32, off: i32) {
    let widths = events_column_widths(table_w);
    let total_w: f32 = widths.iter().sum();
    let rows_h = if items.is_empty() {
        64.0
    } else {
        items.len() as f32 * 46.0
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, 36.0 + rows_h), Sense::hover());
    let p = ui.painter().clone();
    let pad = 11.0;

    // 表头
    let mut x = rect.left();
    for (i, (title, _, right)) in EV_COLS.iter().enumerate() {
        let cell =
            Rect::from_min_size(pos2(x + pad, rect.top()), vec2(widths[i] - pad * 2.0, 36.0));
        text_in(
            &p,
            cell,
            if *right {
                Align2::RIGHT_CENTER
            } else {
                Align2::LEFT_CENTER
            },
            title,
            sans(12.0),
            t.muted_foreground,
        );
        x += widths[i];
    }
    p.hline(
        rect.x_range(),
        rect.top() + 35.5,
        Stroke::new(1.0_f32, t.border),
    );

    if items.is_empty() {
        p.text(
            pos2(rect.center().x, rect.top() + 36.0 + 32.0),
            Align2::CENTER_CENTER,
            "没有符合条件的请求记录",
            sans(12.5),
            t.muted_foreground,
        );
        return;
    }

    let hover = resp.hover_pos();
    let mut tip: Option<String> = None;
    for (ri, ev) in items.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(rect.left(), rect.top() + 36.0 + ri as f32 * 46.0),
            vec2(total_w, 46.0),
        );
        let tone = cache_tone(ev.cache_hit_ratio, ev.cache_drop);
        let hovered = hover.map(|h| row.contains(h)).unwrap_or(false);
        if tone == CacheTone::Drop {
            p.rect_filled(
                row,
                CornerRadius::ZERO,
                if hovered {
                    alpha(t.error, 0.13)
                } else {
                    t.drop_row()
                },
            );
            p.rect_filled(
                Rect::from_min_size(row.min, vec2(3.0, row.height())),
                CornerRadius::ZERO,
                t.error,
            );
        } else if hovered {
            p.rect_filled(row, CornerRadius::ZERO, t.row_hover());
        }
        if ri + 1 < items.len() {
            p.hline(
                row.x_range(),
                row.bottom() - 0.5,
                Stroke::new(1.0_f32, t.border),
            );
        }
        let mut x = row.left();
        let cells: Vec<Rect> = widths
            .iter()
            .map(|w| {
                let r = Rect::from_min_size(
                    pos2(x + pad, row.top()),
                    vec2(w - pad * 2.0, row.height()),
                );
                x += w;
                r
            })
            .collect();

        // 1 时间
        let time_text = ev
            .ts
            .map(|ms| fmt_datetime(ms, off))
            .unwrap_or_else(|| "--".to_string());
        let g = trunc_galley(
            &p,
            &time_text,
            mono(11.5),
            t.muted_foreground,
            cells[0].width(),
        );
        p.galley(
            pos2(cells[0].left(), cells[0].center().y - g.size().y * 0.5),
            g,
            t.muted_foreground,
        );

        // 2 模型（最多两行）+ 思考深度
        let model_text = match &ev.thinking {
            Some(th) if !th.eq_ignore_ascii_case("off") => format!("{} ({})", ev.model, th),
            _ => ev.model.clone(),
        };
        let g = clamp_galley(
            &p,
            &model_text,
            sans(13.0),
            t.foreground,
            cells[1].width(),
            2,
        );
        p.galley(
            pos2(cells[1].left(), cells[1].center().y - g.size().y * 0.5),
            g,
            t.foreground,
        );

        // 3 结果
        let (dot, label, col) = match ev.status.trim().to_ascii_lowercase().as_str() {
            "ok" | "success" => (t.success, "成功", t.success_text()),
            "aborted" => (t.warning, "中止", t.warning),
            s if is_error_status(s) => (t.error, "错误", t.error_text()),
            _ => (t.muted_foreground, "未知", t.muted_foreground),
        };
        status_dot(&p, pos2(cells[2].left() + 3.0, cells[2].center().y), dot);
        p.text(
            pos2(cells[2].left() + 12.0, cells[2].center().y),
            Align2::LEFT_CENTER,
            label,
            sans(13.0),
            col,
        );

        // 4 速度 / 延迟（双行）
        let speed = ev
            .tokens_per_sec
            .map(tok_per_sec)
            .unwrap_or_else(|| "--".to_string());
        let latency = ev.latency_ms.map(secs).unwrap_or_else(|| "--".to_string());
        paint_tabular(
            &p,
            pos2(cells[3].right(), cells[3].center().y - 8.0),
            Align2::RIGHT_CENTER,
            &speed,
            13.0,
            t.foreground,
        );
        paint_tabular(
            &p,
            pos2(cells[3].right(), cells[3].center().y + 9.0),
            Align2::RIGHT_CENTER,
            &latency,
            12.0,
            t.muted_foreground,
        );

        // 5 输入 / 6 缓存读取 / 8 输出：服务商没回报（null）显示「--」，不冒充 0
        for (ci, v) in [
            (4usize, ev.input_tokens),
            (5, ev.cache_read_tokens),
            (7, ev.output_tokens),
        ] {
            let (text, col) = token_cell(v, t);
            paint_tabular(
                &p,
                pos2(cells[ci].right(), cells[ci].center().y),
                Align2::RIGHT_CENTER,
                &text,
                13.0,
                col,
            );
        }

        // 7 缓存命中率（cacheTone）
        let hit_text = ev
            .cache_hit_ratio
            .map(pct1)
            .unwrap_or_else(|| "--".to_string());
        let hit_col = match tone {
            CacheTone::High => t.success_text(),
            CacheTone::Low => t.warning,
            CacheTone::Drop => t.error_text(),
            CacheTone::Neutral => t.foreground,
        };
        if tone == CacheTone::Drop {
            paint_tabular(
                &p,
                pos2(cells[6].right(), cells[6].center().y - 8.0),
                Align2::RIGHT_CENTER,
                &hit_text,
                13.0,
                hit_col,
            );
            let tag_w = text_width(&p, "骤降", sans(11.0)) + 10.0;
            paint_tag(
                &p,
                t,
                pos2(cells[6].right() - tag_w.ceil(), cells[6].center().y + 3.0),
                "骤降",
                TagStyle::Danger,
                15.0,
            );
        } else {
            paint_tabular(
                &p,
                pos2(cells[6].right(), cells[6].center().y),
                Align2::RIGHT_CENTER,
                &hit_text,
                13.0,
                hit_col,
            );
        }

        // 9 费用（>= $1 警告黄）
        let high = cost_is_high(ev.cost_usd);
        paint_tabular(
            &p,
            pos2(cells[8].right(), cells[8].center().y),
            Align2::RIGHT_CENTER,
            &usd_opt(ev.cost_usd),
            13.0,
            if high {
                t.warning
            } else if ev.cost_usd.is_none() {
                t.muted_foreground
            } else {
                t.foreground
            },
        );

        if hovered {
            let mut s = format!(
                "{}\n{} · {}",
                time_text,
                model_text,
                source_label(&ev.source)
            );
            if let Some(d) = ev.duration_ms {
                s.push_str(&format!("\n总耗时 {}", secs(d)));
            }
            if let Some(w) = ev.cache_write_tokens.filter(|w| *w > 0) {
                s.push_str(&format!("\n缓存写入 {}", compact_count(w as f64)));
            }
            if ev.input_tokens.is_none() && ev.output_tokens.is_none() {
                s.push_str("\n用量：服务商没有回报");
            }
            if let Some(code) = ev.http_status {
                s.push_str(&format!("\nHTTP {code}"));
            }
            if let Some(err) = &ev.error {
                s.push_str(&format!("\n错误：{err}"));
            }
            if ev.cost_usd.is_none() {
                s.push_str("\n费用：未定价");
            }
            tip = Some(s);
        }
    }
    if let Some(tip) = tip {
        resp.on_hover_text_at_pointer(tip);
    }
}

/// 价格表（只读）：模型名 + 思考深度微标签；没有任何单价的编排模型合并成一行右对齐说明。
fn paint_price_table(ui: &mut Ui, t: &OnyxTokens, table: &PricingTable, discount: bool, w: f32) {
    let pad = 11.0;
    let num_w = ((w - 260.0) / 4.0).clamp(70.0, 130.0);
    let model_w = w - num_w * 4.0;
    let heads = ["模型", "输入", "输出", "缓存读取", "缓存写入"];
    // 表格行之间靠 1px 底线分隔，不继承外层 14px 的块间距
    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
    let (hr, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
    let p = ui.painter().clone();
    let mut x = hr.left();
    for (i, h) in heads.iter().enumerate() {
        let cw = if i == 0 { model_w } else { num_w };
        let cell = Rect::from_min_size(pos2(x + pad, hr.top()), vec2(cw - pad * 2.0, 36.0));
        text_in(
            &p,
            cell,
            if i == 0 {
                Align2::LEFT_CENTER
            } else {
                Align2::RIGHT_CENTER
            },
            h,
            sans(12.0),
            t.muted_foreground,
        );
        x += cw;
    }
    p.hline(
        hr.x_range(),
        hr.bottom() - 0.5,
        Stroke::new(1.0_f32, t.border),
    );

    let groups: std::collections::BTreeSet<&str> = table
        .models
        .iter()
        .map(|m| m.group.trim())
        .filter(|g| !g.is_empty())
        .collect();
    let show_groups = groups.len() > 1;
    let mut last_group: Option<String> = None;
    let n = table.models.len();
    for (mi, m) in table.models.iter().enumerate() {
        if show_groups && last_group.as_deref() != Some(m.group.trim()) {
            last_group = Some(m.group.trim().to_string());
            let (gr, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
            p.rect_filled(gr, CornerRadius::ZERO, alpha(t.secondary, 0.25));
            p.text(
                pos2(gr.left() + pad, gr.center().y),
                Align2::LEFT_CENTER,
                if m.group.trim().is_empty() {
                    "未分组"
                } else {
                    m.group.trim()
                },
                sans(12.0),
                t.foreground,
            );
            p.hline(
                gr.x_range(),
                gr.bottom() - 0.5,
                Stroke::new(1.0_f32, t.border),
            );
        }
        let has_tags = !m.thinking_tags.is_empty() || (discount && m.has_discount());
        let row_h = if has_tags { 58.0 } else { 40.0 };
        let (row, resp) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
        if resp.hovered() {
            p.rect_filled(row, CornerRadius::ZERO, t.row_hover());
        }
        // 模型名 + 微标签
        let name_top = if has_tags {
            row.top() + 10.0
        } else {
            row.center().y - 8.0
        };
        let name_rect = Rect::from_min_size(
            pos2(row.left() + pad, name_top),
            vec2(model_w - pad * 2.0, 17.0),
        );
        text_in(
            &p,
            name_rect,
            Align2::LEFT_CENTER,
            &m.model,
            sans(13.0),
            t.foreground,
        );
        if has_tags {
            let mut tx = row.left() + pad;
            let ty = name_top + 17.0 + 6.0;
            for tag in &m.thinking_tags {
                let r = paint_tag(&p, t, pos2(tx, ty), tag, TagStyle::Outline, 18.0);
                tx = r.right() + 4.0;
                if tx > row.left() + model_w - 40.0 {
                    break;
                }
            }
            if discount && m.has_discount() {
                // 设计稿：限时优惠追加琥珀色「API 优惠至 MM/DD」；内核没给截止日就只写「API 优惠」
                let promo = match m.discount_until_md() {
                    Some(md) => format!("API 优惠至 {md}"),
                    None => "API 优惠".to_string(),
                };
                paint_tag(&p, t, pos2(tx, ty), &promo, TagStyle::Promo, 18.0);
            }
        }
        if m.is_unpriced() {
            let note = if m.note.trim().is_empty() {
                "未定价（点「编辑」填写单价）"
            } else {
                m.note.trim()
            };
            let cell = Rect::from_min_max(
                pos2(row.left() + model_w + pad, row.top()),
                pos2(row.right() - pad, row.bottom()),
            );
            text_in(
                &p,
                cell,
                Align2::RIGHT_CENTER,
                note,
                sans(12.0),
                t.muted_foreground,
            );
        } else {
            let eff = m.effective(discount);
            let vals = [eff.input, eff.output, eff.cache_read, eff.cache_write];
            let mut x = row.left() + model_w;
            for v in vals {
                paint_tabular(
                    &p,
                    pos2(x + num_w - pad, row.center().y),
                    Align2::RIGHT_CENTER,
                    &unit_price(v),
                    13.0,
                    if v.is_some() {
                        t.foreground
                    } else {
                        t.muted_foreground
                    },
                );
                x += num_w;
            }
            if !m.note.trim().is_empty() {
                resp.on_hover_text(m.note.trim());
            }
        }
        if mi + 1 < n {
            p.hline(
                row.x_range(),
                row.bottom() - 0.5,
                Stroke::new(1.0_f32, t.border),
            );
        }
    }
}

/// 价格编辑表格（草稿的保存 / 取消由顶部按钮控制）。
fn paint_price_editor(
    ui: &mut Ui,
    t: &OnyxTokens,
    draft: &mut PriceDraft,
    table: &PricingTable,
    w: f32,
) {
    let errors = draft.row_errors();
    let pad = 8.0;
    let del_w = 36.0;
    let num_w = ((w - 300.0 - del_w) / 4.0).clamp(72.0, 120.0);
    let model_w = w - num_w * 4.0 - del_w;
    let mut remove: Option<usize> = None;
    pt_sdf_card(ui, None, |ui| {
        ui.set_width(w - 2.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        let heads = [
            "模型 / 分组 / 思考深度",
            "输入",
            "输出",
            "缓存读取",
            "缓存写入",
            "",
        ];
        let (hr, _) = ui.allocate_exact_size(vec2(w - 2.0, 34.0), Sense::hover());
        let p = ui.painter().clone();
        let mut x = hr.left();
        for (i, h) in heads.iter().enumerate() {
            let cw = match i {
                0 => model_w,
                5 => del_w,
                _ => num_w,
            };
            let cell = Rect::from_min_size(
                pos2(x + pad, hr.top()),
                vec2((cw - pad * 2.0).max(1.0), 34.0),
            );
            text_in(
                &p,
                cell,
                if i == 0 {
                    Align2::LEFT_CENTER
                } else {
                    Align2::RIGHT_CENTER
                },
                h,
                sans(12.0),
                t.muted_foreground,
            );
            x += cw;
        }
        p.hline(
            hr.x_range(),
            hr.bottom() - 0.5,
            Stroke::new(1.0_f32, t.border),
        );
        for (ri, row) in draft.rows.iter_mut().enumerate() {
            let base_std = row
                .origin
                .and_then(|i| table.models.get(i))
                .and_then(|m| m.standard.clone())
                .unwrap_or_default();
            let hints = if draft.discount {
                price_set_strings(Some(&base_std))
            } else {
                Default::default()
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.set_min_height(92.0);
                ui.add_space(pad);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                    ui.add_space(8.0);
                    let fw = model_w - pad * 2.0;
                    let name_err = row.model.trim().is_empty();
                    text_field(
                        ui,
                        Id::new(("pt_price_model", ri)),
                        t,
                        &mut row.model,
                        fw,
                        name_err,
                        "模型名，如 deepseek-chat",
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                        let half = (fw - 6.0) * 0.5;
                        text_field(
                            ui,
                            Id::new(("pt_price_group", ri)),
                            t,
                            &mut row.group,
                            half,
                            false,
                            "分组，如 DeepSeek",
                        );
                        text_field(
                            ui,
                            Id::new(("pt_price_tags", ri)),
                            t,
                            &mut row.tags,
                            half,
                            false,
                            "思考深度，如 Low, High",
                        );
                    });
                    if let Some(Some(err)) = errors.get(ri) {
                        ui.label(
                            egui::RichText::new(err)
                                .font(sans(11.0))
                                .color(t.error_text()),
                        );
                    }
                });
                ui.add_space(pad);
                for k in 0..4 {
                    ui.vertical(|ui| {
                        ui.add_space(8.0);
                        let invalid = parse_price(&row.prices[k]).is_err();
                        let hint = if hints[k].is_empty() {
                            "-".to_string()
                        } else {
                            hints[k].clone()
                        };
                        // 每列严格占 num_w（左右各留 pad），与表头逐列对齐
                        ui.horizontal(|ui| {
                            ui.add_space(pad);
                            number_field(
                                ui,
                                Id::new(("pt_price_val", ri, k)),
                                t,
                                &mut row.prices[k],
                                num_w - pad * 2.0,
                                invalid,
                                &hint,
                            );
                            ui.add_space(pad);
                        });
                    });
                }
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    let (r, resp) = ui.allocate_exact_size(vec2(del_w, 26.0), Sense::click());
                    let col = if resp.hovered() {
                        t.error
                    } else {
                        t.muted_foreground
                    };
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    paint_onyx_icon(
                        ui.painter(),
                        r.center(),
                        15.0,
                        OnyxIcon::Trash,
                        col,
                        1.8,
                        0.0,
                        false,
                    );
                    if resp.on_hover_text("删除这一行").clicked() {
                        remove = Some(ri);
                    }
                });
            });
            let (sep, _) = ui.allocate_exact_size(vec2(w - 2.0, 1.0), Sense::hover());
            ui.painter().hline(
                sep.x_range(),
                sep.center().y,
                Stroke::new(1.0_f32, t.border),
            );
        }
        if draft.rows.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(w - 2.0, 44.0), Sense::hover());
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                "表中没有模型，点「添加模型」新增一行",
                sans(12.0),
                t.muted_foreground,
            );
        }
    });
    if let Some(i) = remove {
        draft.rows.remove(i);
    }
}
