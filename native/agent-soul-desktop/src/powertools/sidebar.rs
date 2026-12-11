//! Harness 对话台右侧 320px「概览」侧栏（设计稿第 3 节 Part I）。
//!
//! 结构：顶栏（标题 + Pin + More）→ 4 个导航行 → 折叠区块（子智能体 / 后台任务 / 任务进度 / 当前额度）。
//! - 固定（Pin）时作为右侧停靠栏占位；取消固定后收成 40px 细栏，鼠标悬停细栏时浮出整张卡片，移开自动退隐。
//! - 区块标题与徽章默认 0.5 不透明、箭头默认隐身，悬停 150ms 内浮现（「默认退隐、悬停浮现」）。
//! - 任务进度里是 40×40 的 128 粒子 3D 状态球 + 镂空隔离环时间线；额度是 72×21 的贴底 2px 进度微胶囊。
//! - 数据来自 `/api/powertools/live`：回合进行中每秒一次、空闲 5 秒一次，后台线程取数，失败退避。

use super::client::{FetchError, PollScheduler, PtClient, PtRequest};
use super::format::{clock, pct0, quota_tone, secs, QuotaTone};
use super::models::{is_done_status, is_error_status, is_running_status, LiveResponse, QuotaItem};
use super::orb::{OrbMode, OrbState};
use super::widgets::{paint_tabular, popup_shadow, trunc_galley};
use super::DashTab;
use crate::chat_panel::ChatPanelState;
use crate::onyx::{
    alpha, apply_onyx_style, mix, opacity, paint_onyx_icon, sans, OnyxIcon, OnyxTokens,
};
use egui::epaint::RectShape;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Order,
    Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, UiBuilder,
};
use std::time::Duration;

/// 卡片标准宽度。
pub const CARD_W: f32 = 320.0;
/// 取消固定后的细栏宽度。
pub const RAIL_W: f32 = 40.0;
/// 与对话台三栏一致的外边距。
const EDGE: f32 = 12.0;
/// 时间线最多显示的最近步骤数。
const TRAIL_MAX: usize = 12;
/// 区块正文左右缩进：`.pt-ov-sec` 内边距 4 + `.pt-ov-body` 内边距 8。
const BODY_INSET: f32 = 12.0;

/// 用户没有手动固定 / 取消固定过时，窗口至少这么宽才默认固定侧栏。
/// ★ 固定时侧栏连外边距占 332px：1360px 的窗口里对话中栏会被挤掉四分之一，所以窄窗默认收成 40px 细栏（悬停浮出）。
pub const AUTO_PIN_MIN_WIDTH: f32 = 1500.0;

/// 没有用户偏好时的默认固定状态（按窗口宽度自适应）。
pub fn default_pinned(viewport_w: f32) -> bool {
    viewport_w >= AUTO_PIN_MIN_WIDTH
}

/// 侧栏宽度：常规 320px；窗口 `<= 1120px` 时收到 `clamp(220px, 28vw, 320px)`。
pub fn sidebar_width(viewport_w: f32) -> f32 {
    if viewport_w <= 1120.0 {
        (viewport_w * 0.28).clamp(220.0, CARD_W)
    } else {
        CARD_W
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 视图模型（纯数据，便于单测）
// ═════════════════════════════════════════════════════════════════════════════

/// 区块徽章色调。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Default,
    Active,
    Warning,
    Critical,
}

/// 时间线节点状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailStatus {
    Complete,
    Running,
    Error,
    Neutral,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrailRow {
    pub label: String,
    pub tooltip: String,
    pub dur: String,
    pub status: TrailStatus,
}

/// 本地对话状态（内核没有 live 接口时的兜底来源）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalTurn {
    pub streaming: bool,
    pub running_tool: Option<String>,
    pub waiting_user: bool,
    pub tool_count: usize,
    pub step: u32,
}

impl LocalTurn {
    pub fn from_chat(chat: &ChatPanelState) -> Self {
        let running_tool = chat
            .tool_trace
            .last()
            .filter(|t| t.ok.is_none() && chat.streaming)
            .map(|t| t.name.clone());
        Self {
            streaming: chat.streaming,
            running_tool,
            waiting_user: chat.step_limit_banner.is_some() || !chat.open_questions.is_empty(),
            tool_count: chat.tool_trace.len(),
            step: chat.current_step,
        }
    }

    pub fn orb_mode(&self) -> OrbMode {
        if self.streaming {
            if self.running_tool.is_some() {
                OrbMode::Working
            } else {
                OrbMode::Composing
            }
        } else if self.waiting_user {
            OrbMode::Breathing
        } else {
            OrbMode::Idle
        }
    }
}

/// 「任务进度」区块的全部显示内容。
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressView {
    pub mode: OrbMode,
    pub title: String,
    pub title_warn: bool,
    pub sub: Option<String>,
    pub badge: String,
    pub badge_tone: BadgeTone,
    pub trail: Vec<TrailRow>,
    pub hidden_earlier: usize,
    pub tool_calls: usize,
    pub elapsed_ms: Option<f64>,
    pub hint: Option<String>,
    /// 待办进度（`task.progress`）：有待办才画 20 格点阵条与右侧百分比
    pub dots: Option<DotsView>,
}

/// 20 格点阵进度条的显示内容。
#[derive(Debug, Clone, PartialEq)]
pub struct DotsView {
    pub ratio: f64,
    pub state: DotBarState,
    pub tooltip: String,
}

fn kind_label(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "think" | "thinking" | "reasoning" => "思考",
        "reply" | "text" => "回复",
        "compact" => "压缩上下文",
        "error" => "错误",
        _ => "",
    }
}

fn trail_status(status: &str) -> TrailStatus {
    if is_running_status(status) {
        TrailStatus::Running
    } else if is_error_status(status) {
        TrailStatus::Error
    } else if is_done_status(status) {
        TrailStatus::Complete
    } else {
        TrailStatus::Neutral
    }
}

/// 由 live 数据（或本地兜底）推导「任务进度」视图。
/// `now_ms` 为当前墙钟毫秒，`live_age_ms` 为这份 live 数据距今多久（用于本地外推运行中的计时）。
pub fn build_progress_view(
    live: Option<&LiveResponse>,
    live_err: Option<&FetchError>,
    local: &LocalTurn,
    now_ms: f64,
    live_age_ms: f64,
) -> ProgressView {
    let Some(live) = live else {
        // 没有 live 数据：用本地对话状态兜底，并说明原因
        let mode = local.orb_mode();
        let title = match mode {
            OrbMode::Working => match &local.running_tool {
                Some(n) => format!("正在执行：{n}"),
                None => "正在执行工具".to_string(),
            },
            OrbMode::Composing => "正在生成回复".to_string(),
            OrbMode::Breathing => "等待你的确认".to_string(),
            _ => "待命".to_string(),
        };
        let hint = match live_err {
            Some(FetchError::Unsupported) => {
                Some("内核未提供 /api/powertools/live，以下为本地对话状态".to_string())
            }
            Some(
                e @ (FetchError::Network(_) | FetchError::Http { .. } | FetchError::Decode(_)),
            ) => Some(format!("{}，稍后自动重试", e.summary())),
            Some(FetchError::Offline) => Some("后台取数通道不可用".to_string()),
            None => None,
        };
        return ProgressView {
            mode,
            title,
            title_warn: mode == OrbMode::Breathing,
            sub: None,
            badge: local.tool_count.to_string(),
            badge_tone: if local.streaming {
                BadgeTone::Active
            } else {
                BadgeTone::Default
            },
            trail: Vec::new(),
            hidden_earlier: 0,
            tool_calls: local.tool_count,
            elapsed_ms: None,
            hint,
            dots: None,
        };
    };

    let mode = OrbMode::from_api(&live.orb.mode);
    let running_tool = live
        .timeline
        .iter()
        .rev()
        .find(|t| is_running_status(&t.status) && t.kind.eq_ignore_ascii_case("tool"))
        .map(|t| t.name.clone())
        .filter(|n| !n.trim().is_empty());
    let running_subagents = live
        .subagents
        .iter()
        .filter(|s| is_running_status(&s.status))
        .count();
    let since_s = live
        .orb
        .since
        .filter(|s| *s > 0.0)
        .map(|s| ((now_ms - s) / 1000.0).max(0.0));
    let task_title = live
        .task
        .as_ref()
        .map(|t| t.title.trim().to_string())
        .filter(|s| !s.is_empty());
    // 内核给的报错摘要 / 待回答的问题
    let task_detail = live
        .task
        .as_ref()
        .and_then(|t| t.detail.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let headline = live
        .task
        .as_ref()
        .and_then(|t| t.headline.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // ★ 新内核给了 `task.headline` 就用它（与网页侧栏同一份文案，如「正在执行：a 等 2 个」「正在停止」）；
    //   思考 / 生成 / 等待模型这类长阶段在回合进行中再补上已持续的秒数。旧内核没有 headline 时本地推导。
    let title = if let Some(h) = headline {
        let timed = matches!(
            mode,
            OrbMode::Solving | OrbMode::Composing | OrbMode::Connecting
        ) && live.turn_active();
        match since_s {
            Some(s) if timed => format!("{h} ({:.0}s)", s.floor()),
            _ => h,
        }
    } else {
        match mode {
            OrbMode::Complete => "已完成".to_string(),
            OrbMode::Idle => "待命".to_string(),
            OrbMode::Stopped => "已停止".to_string(),
            OrbMode::Error => "执行异常".to_string(),
            OrbMode::Solving => match since_s {
                Some(s) => format!("正在思考 ({:.0}s)", s.floor()),
                None => "正在思考".to_string(),
            },
            OrbMode::Searching => match &running_tool {
                Some(n) => format!("正在检索：{n}"),
                None => "正在检索".to_string(),
            },
            OrbMode::Working => match &running_tool {
                Some(n) => format!("正在执行：{n}"),
                None => "正在执行工具".to_string(),
            },
            OrbMode::Composing => "正在生成回复".to_string(),
            OrbMode::Connecting => {
                if running_subagents > 0 {
                    format!("子智能体运行中（{running_subagents} 个）")
                } else {
                    "等待模型响应".to_string()
                }
            }
            OrbMode::Breathing => match &task_title {
                Some(tt) => format!("等待操作确认：{tt}"),
                None => "等待操作确认".to_string(),
            },
        }
    };
    let sub = match mode {
        // 等待用户：优先显示内核给的问题原文
        OrbMode::Breathing => task_detail
            .clone()
            .or_else(|| Some("需要你确认后继续".to_string())),
        OrbMode::Error => task_detail
            .clone()
            .or_else(|| {
                live.timeline
                    .iter()
                    .rev()
                    .find(|t| is_error_status(&t.status) || t.kind.eq_ignore_ascii_case("error"))
                    .map(|t| {
                        if t.detail.trim().is_empty() {
                            t.name.clone()
                        } else {
                            t.detail.clone()
                        }
                    })
                    .filter(|s| !s.trim().is_empty())
            })
            .or(task_title.clone()),
        _ => task_detail.clone().or(task_title.clone()),
    };

    let total = live.timeline.len();
    let skip = total.saturating_sub(TRAIL_MAX);
    let trail: Vec<TrailRow> = live
        .timeline
        .iter()
        .skip(skip)
        .map(|item| {
            let status = trail_status(&item.status);
            let kind_zh = kind_label(&item.kind);
            let name = item.name.trim();
            let detail = item.detail.trim();
            let head = if !name.is_empty() {
                name.to_string()
            } else if !kind_zh.is_empty() {
                kind_zh.to_string()
            } else {
                item.kind.clone()
            };
            let label = if detail.is_empty() {
                head.clone()
            } else {
                format!("{head} {detail}")
            };
            let dur = if status == TrailStatus::Running {
                match item.started_at.filter(|s| *s > 0.0) {
                    Some(st) => secs((now_ms - st).max(0.0)),
                    None => "执行中".to_string(),
                }
            } else {
                item.duration_ms.map(secs).unwrap_or_default()
            };
            let mut tooltip = label.clone();
            if !kind_zh.is_empty() && !name.is_empty() {
                tooltip = format!("[{kind_zh}] {tooltip}");
            }
            TrailRow {
                label,
                tooltip,
                dur,
                status,
            }
        })
        .collect();

    // 时间线最多 50 条：内核给了 toolCalls 就用它，否则数时间线里的工具步骤
    let tool_calls = live
        .task
        .as_ref()
        .and_then(|t| t.tool_calls)
        .map(|n| n.min(usize::MAX as u64) as usize)
        .unwrap_or_else(|| {
            live.timeline
                .iter()
                .filter(|t| t.kind.eq_ignore_ascii_case("tool"))
                .count()
        });
    let elapsed_ms = live.task.as_ref().and_then(|task| {
        let base = task.elapsed_ms.filter(|e| e.is_finite() && *e >= 0.0);
        // 没有任何回合（status = idle、startedAt = null、elapsedMs = 0）时不显示「用时 0:00」
        if task.started_at.filter(|s| *s > 0.0).is_none() && base.unwrap_or(0.0) <= 0.0 {
            return None;
        }
        // 只有回合真在跑才按数据年龄外推；等待用户回答（waiting）时回合已结束，用时不再增长
        let running = live.active.unwrap_or_else(|| {
            is_running_status(&task.status) && !task.status.trim().eq_ignore_ascii_case("waiting")
        });
        if running {
            match base {
                Some(e) => Some(e + live_age_ms.max(0.0)),
                None => task
                    .started_at
                    .filter(|s| *s > 0.0)
                    .map(|s| (now_ms - s).max(0.0)),
            }
        } else {
            base
        }
    });

    let progress = live
        .task
        .as_ref()
        .and_then(|t| t.progress.as_ref())
        .and_then(|p| p.ratio().map(|r| (p, r)));
    let dots = progress.map(|(p, ratio)| DotsView {
        ratio,
        state: match mode {
            OrbMode::Error => DotBarState::Error,
            OrbMode::Breathing => DotBarState::Warning,
            _ => DotBarState::Running,
        },
        tooltip: match p
            .current
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(cur) => format!("待办 {} / {} · 正在：{cur}", p.done, p.total),
            None => format!("待办 {} / {}", p.done, p.total),
        },
    });

    // 徽章：有待办给「完成/总数」，否则给步数（旧内核没有 steps 时退回时间线条数）
    let count = match (progress, live.task.as_ref().and_then(|t| t.steps)) {
        (Some((p, _)), _) => format!("{}/{}", p.done, p.total),
        (None, Some(steps)) => steps.to_string(),
        (None, None) => total.to_string(),
    };
    let (badge, badge_tone) = match mode {
        OrbMode::Breathing => ("等待确认".to_string(), BadgeTone::Warning),
        OrbMode::Error => ("错误".to_string(), BadgeTone::Critical),
        m if m.is_animated() => (count, BadgeTone::Active),
        _ => (count, BadgeTone::Default),
    };

    ProgressView {
        mode,
        title,
        title_warn: mode == OrbMode::Breathing,
        sub,
        badge,
        badge_tone,
        trail,
        hidden_earlier: skip,
        tool_calls,
        elapsed_ms,
        hint: None,
        dots,
    }
}

/// 额度按 `group`（缺失时按 `label`、再缺按 `key`）分组成行，同组的 5h / 周 等窗口并排成胶囊，保持首次出现的顺序。
///
/// ★ 内核的花费两项 `label` 分别是「近 5 小时花费」「本周花费」，`group` 都是「花费」；
///   按 `label` 分组会拆成两行、各挂一颗胶囊，失去设计稿「同一行并排对齐」的意义。
pub fn group_quotas(quotas: &[QuotaItem]) -> Vec<(String, Vec<&QuotaItem>)> {
    let mut out: Vec<(String, Vec<&QuotaItem>)> = Vec::new();
    for q in quotas {
        let name = [q.group.trim(), q.label.trim(), q.key.trim()]
            .into_iter()
            .find(|s| !s.is_empty())
            .unwrap_or_default()
            .to_string();
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some((_, items)) => items.push(q),
            None => out.push((name, vec![q])),
        }
    }
    out
}

/// 额度胶囊底条的填充比例：约定里 `pct` 就是「胶囊底条的填充比例」（docs 5.4 节）。
/// 新内核给了 `display` 却把 `pct` 置空（花费类），表示「没有比例可画」，此时不拿 `used / limit` 去猜；
/// 只有旧形状（既没有 `pct` 也没有 `display`）才退回 `used / limit`。
pub fn quota_ratio(q: &QuotaItem) -> Option<f64> {
    if let Some(p) = q.pct.filter(|p| p.is_finite()) {
        return Some(super::format::normalize_ratio(p).clamp(0.0, 1.0));
    }
    if q.display.is_some() {
        return None;
    }
    match (q.used, q.limit) {
        (Some(u), Some(l)) if l > 0.0 => Some((u / l).clamp(0.0, 1.0)),
        _ => None,
    }
}

/// 胶囊右侧的文字：优先内核给的 `display`（如 `42%`、`$1.23`、`120K`），否则按比例显示整数百分比。
pub fn quota_text(q: &QuotaItem) -> String {
    match q
        .display
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(d) => d.to_string(),
        None => quota_ratio(q).map(pct0).unwrap_or_else(|| "--".to_string()),
    }
}

/// 胶囊左侧的窗口词：内核给了 `window`（5h / 周）就用它；上下文、缓存两项没有窗口，按 key 补「占用」「命中」。
pub fn quota_window(q: &QuotaItem) -> String {
    let w = q.window.trim();
    if !w.is_empty() {
        return w.to_string();
    }
    match q.key.trim() {
        "context" => "占用".to_string(),
        "cache" => "命中".to_string(),
        _ => String::new(),
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 侧栏状态
// ═════════════════════════════════════════════════════════════════════════════

/// 侧栏动作：大部分在 Powertools 内部消化，切换工作台的交给主程序。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarAction {
    OpenDashboard(DashTab),
    /// 点「缓存」额度：打开请求事件，只看该会话的缓存骤降（`sessionId` + `cacheDrop=1`）
    OpenCacheDrops(Option<String>),
    /// 「更多」菜单：用系统浏览器打开内核的 /powertools 完整页
    OpenFullPage,
    /// 导航行「设置」：交给主程序切到设置工作台（网页端对应 `/settings`）
    OpenSettings,
}

/// 概览侧栏的 4 个导航行：（图标、文案、右侧是否带箭头、动作）。
///
/// ★ 两端统一（R2 约定第 3 条）：「仪表盘」「请求事件」「价格」打开仪表盘对应页签，
///   「设置」离开对话台去设置工作台，所以像网页端一样右附箭头。
pub fn nav_rows_spec() -> [(OnyxIcon, &'static str, bool, SidebarAction); 4] {
    [
        (
            OnyxIcon::Sliders,
            "仪表盘",
            false,
            SidebarAction::OpenDashboard(DashTab::Overview),
        ),
        (
            OnyxIcon::Activity,
            "请求事件",
            false,
            SidebarAction::OpenDashboard(DashTab::Requests),
        ),
        (
            OnyxIcon::Receipt,
            "价格",
            false,
            SidebarAction::OpenDashboard(DashTab::Pricing),
        ),
        (OnyxIcon::Gear, "设置", true, SidebarAction::OpenSettings),
    ]
}

pub struct OverviewSidebar {
    /// 本帧实际是否固定：`pinned_pref` 有值时取它，否则按窗口宽度取默认（见 [`default_pinned`]）
    pub pinned: bool,
    /// 用户手动选择过的固定状态；只有它会写进偏好文件
    pub pinned_pref: Option<bool>,
    pub open_subagents: bool,
    pub open_background: bool,
    pub open_progress: bool,
    pub open_quota: bool,
    pub prefs_dirty: bool,
    pub poll: PollScheduler,
    pub live: Option<LiveResponse>,
    pub live_error: Option<FetchError>,
    live_seq: u64,
    live_at: f64,
    live_session: Option<String>,
    last_streaming: bool,
    orb: OrbState,
    orb_clock: Option<f64>,
    peek_until: f64,
    peek_hovered: bool,
    rail_hovered: bool,
    rail_rect: Option<Rect>,
}

impl Default for OverviewSidebar {
    fn default() -> Self {
        Self {
            pinned: false,
            pinned_pref: None,
            open_subagents: false,
            open_background: false,
            open_progress: true,
            open_quota: true,
            prefs_dirty: false,
            poll: PollScheduler::default(),
            live: None,
            live_error: None,
            live_seq: 0,
            live_at: 0.0,
            live_session: None,
            last_streaming: false,
            orb: OrbState::new(OrbMode::Idle),
            orb_clock: None,
            peek_until: 0.0,
            peek_hovered: false,
            rail_hovered: false,
            rail_rect: None,
        }
    }
}

fn wall_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}

impl OverviewSidebar {
    #[allow(dead_code)]
    pub fn orb(&self) -> &OrbState {
        &self.orb
    }

    /// 测试用：当前在途 live 请求的序号。
    #[cfg(test)]
    pub fn live_seq_for_test(&self) -> u64 {
        self.live_seq
    }

    /// 接收 live 回包（过期序号直接丢弃）。回合进行中（本地流式或内核报告运行中）切到 1 秒快轮询。
    pub fn accept_live(&mut self, seq: u64, result: Result<LiveResponse, FetchError>, now: f64) {
        if seq != self.live_seq {
            return;
        }
        match result {
            Ok(live) => {
                let fast = self.last_streaming || live.turn_active();
                self.poll
                    .on_success_after(now, live.poll_interval_secs(fast));
                self.live = Some(live);
                self.live_error = None;
                self.live_at = now;
            }
            Err(e) => {
                self.poll.on_failure(now, &e);
                // 接口不存在或连不上时丢弃旧数据，避免展示过期状态
                if e.is_unsupported() || matches!(e, FetchError::Network(_) | FetchError::Offline) {
                    self.live = None;
                }
                self.live_error = Some(e);
            }
        }
    }

    /// 按调度发起轮询；返回下次需要被唤醒的等待秒数。
    pub fn tick_poll(
        &mut self,
        client: &PtClient,
        next_seq: &mut u64,
        now: f64,
        session: Option<&str>,
        streaming: bool,
    ) -> Option<f64> {
        let session = session
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if session != self.live_session {
            // 切换会话：旧数据作废，立刻取新会话
            self.live_session = session.clone();
            self.live = None;
            self.live_seq = 0;
            self.poll.in_flight = false;
            self.poll.poke(now);
        }
        if streaming != self.last_streaming {
            self.last_streaming = streaming;
            self.poll.poke(now);
        }
        if self.poll.due(now) {
            *next_seq += 1;
            self.live_seq = *next_seq;
            self.poll.mark_sent(now);
            client.request(
                self.live_seq,
                PtRequest::Live {
                    session_id: session,
                },
            );
        }
        self.poll.wait_secs(now)
    }

    /// 用户手动固定 / 取消固定：记成偏好，此后不再随窗口宽度自动切换。
    fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
        if self.pinned_pref != Some(pinned) {
            self.pinned_pref = Some(pinned);
            self.prefs_dirty = true;
        }
    }

    /// 本帧的固定状态：用户选过就听用户的，否则按窗口宽度自适应。
    pub fn resolve_pinned(&mut self, viewport_w: f32) -> bool {
        self.pinned = self
            .pinned_pref
            .unwrap_or_else(|| default_pinned(viewport_w));
        self.pinned
    }

    fn set_all_sections(&mut self, open: bool) {
        self.open_subagents = open;
        self.open_background = open;
        self.open_progress = open;
        self.open_quota = open;
        self.prefs_dirty = true;
    }

    /// 推进状态球一帧（仅在侧栏可见时调用），返回是否仍需重绘。
    fn step_orb(&mut self, mode: OrbMode, now: f64) -> bool {
        self.orb.set_mode(mode);
        if self.orb.is_settled() {
            self.orb_clock = None;
            return false;
        }
        let dt = match self.orb_clock {
            Some(prev) => (now - prev) as f32,
            None => 0.016,
        };
        self.orb_clock = Some(now);
        let more = self.orb.step(dt);
        if !more {
            self.orb_clock = None;
        }
        more
    }

    /// 每帧挂载：固定时是右侧停靠栏，取消固定时是细栏 + 悬停浮出卡片。必须在 `CentralPanel` 之前调用。
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        client: &PtClient,
        next_seq: &mut u64,
        chat: &ChatPanelState,
    ) -> Option<SidebarAction> {
        let t = crate::onyx::onyx();
        let now = ctx.input(|i| i.time);
        let now_ms = wall_ms();
        let local = LocalTurn::from_chat(chat);
        let viewport_w = ctx.screen_rect().width();
        self.resolve_pinned(viewport_w);
        // ★ 窗口最小化（含收进托盘）时看不见侧栏：不轮询、不推进状态球、不排重绘，
        //   与网页组件「页面隐藏时暂停」一致。eframe 最小化时仍会按请求的间隔跑帧，不停的话
        //   等用户回答（breathing 动画态）的几个小时里会一直 30fps 空转。还原窗口时下一帧立即补取。
        let hidden = ctx.input(|i| i.viewport().minimized == Some(true));

        if !hidden {
            if let Some(wait) = self.tick_poll(
                client,
                next_seq,
                now,
                chat.selected_session_id.as_deref(),
                chat.streaming,
            ) {
                ctx.request_repaint_after(Duration::from_secs_f64(wait.clamp(0.05, 300.0)));
            }
        }

        let live_age_ms = if self.live.is_some() {
            ((now - self.live_at) * 1000.0).max(0.0)
        } else {
            0.0
        };
        let view = build_progress_view(
            self.live.as_ref(),
            self.live_error.as_ref(),
            &local,
            now_ms,
            live_age_ms,
        );

        // 状态球推进：动画态 30fps 足够细腻；终态收敛期间全速，收敛后停帧不再请求重绘。
        // ★ 只在球真正可见时推进（细栏总显示迷你球；卡片里要「任务进度」展开才显示），看不见就不占 CPU。
        let card_visible = !hidden && (self.pinned || now < self.peek_until);
        let orb_visible = !hidden
            && (!self.pinned || self.open_progress)
            && !crate::theme::is_low_power_lite_mode()
            && crate::theme::active_motion_mode() != crate::theme::MotionMode::Off;
        if orb_visible {
            if self.step_orb(view.mode, now) {
                if view.mode.is_animated() {
                    ctx.request_repaint_after(Duration::from_millis(33));
                } else {
                    ctx.request_repaint();
                }
            }
        } else {
            self.orb.set_mode(view.mode);
            self.orb_clock = None;
        }
        // 运行中的时间线信标与计时需要持续刷新（同样只在可见时）
        let running_trail = view.trail.iter().any(|r| r.status == TrailStatus::Running);
        if card_visible
            && self.open_progress
            && (running_trail || (view.elapsed_ms.is_some() && view.mode.is_animated()))
        {
            let ms = if crate::theme::is_low_power_lite_mode() {
                500
            } else {
                100
            };
            ctx.request_repaint_after(Duration::from_millis(ms));
        }

        let card_w = sidebar_width(viewport_w);
        let panel_bg = crate::theme::active_palette().bg_void;
        let mut action = None;

        if self.pinned {
            egui::SidePanel::right("pt_overview_sidebar")
                .resizable(false)
                .show_separator_line(false)
                .exact_width(card_w + EDGE)
                .frame(Frame::NONE.fill(panel_bg).inner_margin(Margin {
                    left: 0,
                    right: EDGE as i8,
                    top: EDGE as i8,
                    bottom: EDGE as i8,
                }))
                .show(ctx, |ui| {
                    let max_h = ui.available_height();
                    if let Some(a) = self.card_ui(ui, t, &view, now, card_w, max_h) {
                        action = Some(a);
                    }
                });
            self.peek_until = 0.0;
            self.peek_hovered = false;
            self.rail_hovered = false;
            self.rail_rect = None;
        } else {
            let mut rail_max_h = 0.0;
            egui::SidePanel::right("pt_overview_rail")
                .resizable(false)
                .show_separator_line(false)
                .exact_width(RAIL_W + EDGE)
                .frame(Frame::NONE.fill(panel_bg).inner_margin(Margin {
                    left: 0,
                    right: EDGE as i8,
                    top: EDGE as i8,
                    bottom: EDGE as i8,
                }))
                .show(ctx, |ui| {
                    rail_max_h = ui.available_height();
                    if let Some(a) = self.rail_ui(ui, t, &view) {
                        action = Some(a);
                    }
                });

            // 悬停细栏或浮出卡片时保持显示，移开 0.35s 后退隐。
            // ★ 用分层感知的 contains_pointer：仪表盘浮窗等上层盖住细栏时不会误触发浮出。
            let popup_open = ctx.memory(|m| m.is_popup_open(Id::new("pt_overview_more_popup")));
            if self.rail_hovered || self.peek_hovered || (popup_open && now < self.peek_until) {
                self.peek_until = now + 0.35;
            }
            let want = now < self.peek_until;
            let fade = crate::ui_motion::animate_bool(
                ctx,
                Id::new("pt_overview_peek_fade"),
                want,
                0.15,
            );
            if want {
                ctx.request_repaint_after(Duration::from_secs_f64(
                    (self.peek_until - now).clamp(0.02, 0.4),
                ));
            }
            if fade > 0.01 {
                if let Some(rail) = self.rail_rect {
                    let pos = pos2(rail.left() - 8.0 - card_w + (1.0 - fade) * 8.0, rail.top());
                    let max_h = rail_max_h.max(200.0);
                    let area = egui::Area::new(Id::new("pt_overview_peek"))
                        .order(Order::Foreground)
                        .fixed_pos(pos)
                        .show(ctx, |ui| {
                            ui.multiply_opacity(fade);
                            self.card_ui(ui, t, &view, now, card_w, max_h)
                        });
                    self.peek_hovered = area.response.contains_pointer();
                    if let Some(a) = area.inner {
                        action = Some(a);
                    }
                }
            } else {
                self.peek_hovered = false;
            }
        }
        action
    }

    /// v2.2 嵌入式遥测视图：直接绘制在右翼 Inspector 的「引擎遥测」Tab 内，不创建独立 `SidePanel`。
    pub fn show_embedded(
        &mut self,
        ui: &mut Ui,
        client: &PtClient,
        next_seq: &mut u64,
        chat: &ChatPanelState,
    ) -> Option<SidebarAction> {
        let ctx = ui.ctx().clone();
        let t = crate::onyx::onyx();
        let now = ctx.input(|i| i.time);
        let now_ms = wall_ms();
        let local = LocalTurn::from_chat(chat);
        let hidden = ctx.input(|i| i.viewport().minimized == Some(true));

        if !hidden {
            if let Some(wait) = self.tick_poll(
                client,
                next_seq,
                now,
                chat.selected_session_id.as_deref(),
                chat.streaming,
            ) {
                ctx.request_repaint_after(Duration::from_secs_f64(wait.clamp(0.05, 300.0)));
            }
        }

        let live_age_ms = if self.live.is_some() {
            ((now - self.live_at) * 1000.0).max(0.0)
        } else {
            0.0
        };
        let view = build_progress_view(
            self.live.as_ref(),
            self.live_error.as_ref(),
            &local,
            now_ms,
            live_age_ms,
        );

        let lite_or_no_motion = crate::theme::is_low_power_lite_mode()
            || crate::theme::active_motion_mode() == crate::theme::MotionMode::Off;
        if !hidden && self.open_progress && !lite_or_no_motion {
            if self.step_orb(view.mode, now) {
                if view.mode.is_animated() {
                    ctx.request_repaint_after(Duration::from_millis(33));
                } else {
                    ctx.request_repaint();
                }
            }
        } else {
            self.orb.set_mode(view.mode);
            self.orb_clock = None;
        }

        let running_trail = view.trail.iter().any(|r| r.status == TrailStatus::Running);
        if !hidden
            && self.open_progress
            && (running_trail || (view.elapsed_ms.is_some() && view.mode.is_animated()))
        {
            let ms = if lite_or_no_motion { 500 } else { 100 };
            ctx.request_repaint_after(Duration::from_millis(ms));
        }

        let avail_w = ui.available_width().max(240.0);
        let mut action = None;
        Frame::NONE
            .fill(t.card)
            .stroke(Stroke::new(1.0_f32, t.border))
            .corner_radius(CornerRadius::same(11))
            .inner_margin(Margin::symmetric(2, 6))
            .show(ui, |ui| {
                apply_onyx_style(ui.style_mut(), t);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.set_width((avail_w - 6.0).max(220.0));
                if let Some(a) = self.nav_rows(ui, t) {
                    action = Some(a);
                }
                self.subagents_section(ui, t);
                self.background_section(ui, t);
                self.progress_section(ui, t, &view, now);
                if let Some(a) = self.quota_section(ui, t) {
                    action = Some(a);
                }
            });
        action
    }

    // ── 取消固定时的 40px 细栏 ────────────────────────────────────────────
    fn rail_ui(
        &mut self,
        ui: &mut Ui,
        t: &OnyxTokens,
        view: &ProgressView,
    ) -> Option<SidebarAction> {
        let (rect, rail_resp) = ui.allocate_exact_size(vec2(RAIL_W, 104.0), Sense::hover());
        self.rail_rect = Some(rect);
        self.rail_hovered = rail_resp.contains_pointer();
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(12), t.card);
        p.rect_stroke(
            rect,
            CornerRadius::same(12),
            Stroke::new(1.0_f32, t.border),
            StrokeKind::Inside,
        );
        let orb_rect =
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 22.0), vec2(26.0, 26.0));
        self.orb.paint(p, orb_rect, t);
        let tone_col = match view.badge_tone {
            BadgeTone::Active => Some(t.primary),
            BadgeTone::Warning => Some(t.warning),
            BadgeTone::Critical => Some(t.error),
            BadgeTone::Default => None,
        };
        if let Some(c) = tone_col {
            p.circle_filled(pos2(rect.center().x + 10.0, rect.top() + 12.0), 3.0, c);
        }
        let hover_resp = ui.interact(orb_rect, Id::new("pt_rail_orb"), Sense::hover());
        hover_resp.on_hover_text(format!("概览：{}", view.title));

        let btn_rect =
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 56.0), vec2(24.0, 24.0));
        let expand = super::widgets::icon_button_at(
            ui,
            btn_rect,
            Id::new("pt_rail_expand"),
            t,
            OnyxIcon::ChevronLeft,
            14.0,
            false,
            0.0,
            "展开并固定概览侧栏",
        );
        if expand.clicked() {
            self.set_pinned(true);
        }
        let dash_rect =
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 84.0), vec2(24.0, 24.0));
        let dash = super::widgets::icon_button_at(
            ui,
            dash_rect,
            Id::new("pt_rail_dashboard"),
            t,
            OnyxIcon::Sliders,
            14.0,
            false,
            0.0,
            "打开 Powertools 仪表盘",
        );
        if dash.clicked() {
            return Some(SidebarAction::OpenDashboard(DashTab::Overview));
        }
        None
    }

    // ── 320px 概览卡片 ───────────────────────────────────────────────────
    fn card_ui(
        &mut self,
        ui: &mut Ui,
        t: &OnyxTokens,
        view: &ProgressView,
        now: f64,
        card_w: f32,
        max_h: f32,
    ) -> Option<SidebarAction> {
        let origin = ui.cursor().min;
        let max_rect = Rect::from_min_size(origin, vec2(card_w, max_h.max(120.0)));
        let bg_idx = ui.painter().add(Shape::Noop);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(max_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        apply_onyx_style(child.style_mut(), t);
        child.spacing_mut().item_spacing = vec2(0.0, 0.0);
        child.set_clip_rect(max_rect.intersect(ui.clip_rect()));

        let mut action = None;
        if let Some(a) = self.top_bar(&mut child, t, card_w) {
            action = Some(a);
        }
        let body_max_h = (max_rect.height() - 36.0).max(60.0);
        ScrollArea::vertical()
            .id_salt("pt_overview_card_scroll")
            .max_height(body_max_h)
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.set_width(card_w);
                if let Some(a) = self.nav_rows(ui, t) {
                    action = Some(a);
                }
                self.subagents_section(ui, t);
                self.background_section(ui, t);
                self.progress_section(ui, t, view, now);
                if let Some(a) = self.quota_section(ui, t) {
                    action = Some(a);
                }
                ui.add_space(4.0);
            });

        let used = child.min_rect();
        let card_rect = Rect::from_min_size(
            origin,
            vec2(card_w, used.height().clamp(36.0, max_rect.height())),
        );
        ui.painter().set(
            bg_idx,
            RectShape::new(
                card_rect,
                CornerRadius::same(12),
                t.card,
                Stroke::new(1.0_f32, t.border),
                StrokeKind::Inside,
            ),
        );
        ui.advance_cursor_after_rect(card_rect);
        action
    }

    fn top_bar(&mut self, ui: &mut Ui, t: &OnyxTokens, w: f32) -> Option<SidebarAction> {
        let (rect, _) = ui.allocate_exact_size(vec2(w, 36.0), Sense::hover());
        let cy = rect.top() + 20.0;
        ui.painter().text(
            pos2(rect.left() + 12.0, cy),
            Align2::LEFT_CENTER,
            "概览",
            sans(12.0),
            opacity(t.foreground, 0.52),
        );
        let more_rect =
            Rect::from_center_size(pos2(rect.right() - 8.0 - 11.0, cy), vec2(22.0, 22.0));
        let pin_rect = more_rect.translate(vec2(-24.0, 0.0));

        let pin_rot = if crate::theme::active_motion_mode() == crate::theme::MotionMode::Off {
            if self.pinned { 0.0 } else { 35.0 }
        } else {
            ui.ctx().animate_value_with_time(
                Id::new("pt_overview_pin_rot"),
                if self.pinned { 0.0 } else { 35.0 },
                0.14,
            )
        };
        let pin = super::widgets::icon_button_at(
            ui,
            pin_rect,
            Id::new("pt_overview_pin"),
            t,
            OnyxIcon::Pin,
            13.0,
            self.pinned,
            pin_rot,
            if self.pinned {
                "取消固定（收成细栏，悬停浮现）"
            } else {
                "固定概览面板"
            },
        );
        if pin.clicked() {
            let next = !self.pinned;
            self.set_pinned(next);
        }

        let popup_id = Id::new("pt_overview_more_popup");
        let more = super::widgets::icon_button_at(
            ui,
            more_rect,
            Id::new("pt_overview_more"),
            t,
            OnyxIcon::More,
            14.0,
            false,
            0.0,
            "更多",
        );
        if more.clicked() {
            ui.memory_mut(|m| m.toggle_popup(popup_id));
        }
        let mut action = None;
        if ui.memory(|m| m.is_popup_open(popup_id)) {
            let pos = pos2(more_rect.right() - 188.0, more_rect.bottom() + 4.0);
            let mut close = false;
            let area = egui::Area::new(popup_id)
                .order(Order::Foreground)
                .fixed_pos(pos)
                .show(ui.ctx(), |ui| {
                    apply_onyx_style(ui.style_mut(), t);
                    Frame::NONE
                        .fill(t.card)
                        .stroke(Stroke::new(1.0_f32, t.border))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(4))
                        .shadow(popup_shadow())
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                            let all_open = self.open_subagents
                                && self.open_background
                                && self.open_progress
                                && self.open_quota;
                            let items: [(&str, u8); 4] = [
                                ("打开 Powertools 仪表盘", 0),
                                ("在浏览器打开完整页", 3),
                                (
                                    if all_open {
                                        "全部收起"
                                    } else {
                                        "全部展开"
                                    },
                                    1,
                                ),
                                (
                                    if self.pinned {
                                        "取消固定侧栏"
                                    } else {
                                        "固定侧栏"
                                    },
                                    2,
                                ),
                            ];
                            for (label, code) in items {
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(180.0, 28.0), Sense::click());
                                if resp.hovered() {
                                    ui.painter()
                                        .rect_filled(r, CornerRadius::same(6), t.secondary);
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                }
                                ui.painter().text(
                                    pos2(r.left() + 8.0, r.center().y),
                                    Align2::LEFT_CENTER,
                                    label,
                                    sans(12.5),
                                    t.secondary_foreground,
                                );
                                if resp.clicked() {
                                    close = true;
                                    match code {
                                        0 => {
                                            action = Some(SidebarAction::OpenDashboard(
                                                DashTab::Overview,
                                            ))
                                        }
                                        1 => self.set_all_sections(!all_open),
                                        3 => action = Some(SidebarAction::OpenFullPage),
                                        _ => {
                                            let next = !self.pinned;
                                            self.set_pinned(next);
                                        }
                                    }
                                }
                            }
                        });
                });
            if close
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
                || (more.clicked_elsewhere() && area.response.clicked_elsewhere())
            {
                ui.memory_mut(|m| m.close_popup());
            }
        }
        action
    }

    fn nav_rows(&mut self, ui: &mut Ui, t: &OnyxTokens) -> Option<SidebarAction> {
        let rows = nav_rows_spec();
        let w = ui.available_width();
        let total_h = 2.0 + 32.0 * rows.len() as f32 + (rows.len() - 1) as f32 + 6.0;
        let (area, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());
        let mut action = None;
        for (i, (icon, label, chevron, act)) in rows.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(area.left() + 4.0, area.top() + 2.0 + i as f32 * 33.0),
                vec2(w - 8.0, 32.0),
            );
            let resp = ui.interact(r, Id::new(("pt_overview_nav", i)), Sense::click());
            let hov = crate::ui_motion::animate_bool(
                ui.ctx(),
                resp.id.with("hov"),
                resp.hovered(),
                0.12,
            );
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let p = ui.painter();
            if hov > 0.01 {
                p.rect_filled(r, CornerRadius::same(8), opacity(t.nav_hover(), hov));
            }
            let fg = mix(t.foreground, t.secondary_foreground, hov);
            let icon_c = pos2(r.left() + 8.0 + 8.0, r.center().y);
            paint_onyx_icon(p, icon_c, 15.0, *icon, opacity(fg, 0.88), 1.6, 0.0, false);
            p.text(
                pos2(r.left() + 8.0 + 16.0 + 10.0, r.center().y),
                Align2::LEFT_CENTER,
                *label,
                sans(13.5),
                fg,
            );
            if *chevron {
                paint_onyx_icon(
                    p,
                    pos2(r.right() - 8.0 - 7.0, r.center().y),
                    14.0,
                    OnyxIcon::ChevronRight,
                    opacity(t.muted_foreground, 0.72),
                    1.8,
                    0.0,
                    false,
                );
            }
            if resp.clicked() {
                action = Some(act.clone());
            }
        }
        action
    }

    /// 通用折叠区块头（`.pt-ov-sec` + `.pt-ov-toggle`）。返回是否被点击。
    fn section_header(
        ui: &mut Ui,
        t: &OnyxTokens,
        key: &str,
        title: &str,
        badge: &str,
        tone: BadgeTone,
        expanded: bool,
    ) -> bool {
        let w = ui.available_width();
        let (outer, _) = ui.allocate_exact_size(vec2(w, 33.0), Sense::hover());
        let toggle = Rect::from_min_max(
            pos2(outer.left() + 4.0, outer.top() + 5.0),
            pos2(outer.right() - 4.0, outer.bottom() - 4.0),
        );
        let resp = ui.interact(toggle, Id::new(("pt_overview_sec", key)), Sense::click());
        let hov = crate::ui_motion::animate_bool(
            ui.ctx(),
            resp.id.with("hov"),
            resp.hovered() || resp.has_focus(),
            0.15,
        );
        let rot = crate::ui_motion::animate_bool(
            ui.ctx(),
            resp.id.with("rot"),
            expanded,
            0.15,
        );
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let p = ui.painter();
        p.hline(
            outer.x_range(),
            outer.top() + 0.5,
            Stroke::new(1.0_f32, t.border),
        );
        let title_font = sans(12.0);
        let title_w = super::widgets::text_width(p, title, title_font.clone());
        let tx = toggle.left() + 8.0;
        p.text(
            pos2(tx, toggle.center().y),
            Align2::LEFT_CENTER,
            title,
            title_font,
            opacity(t.foreground, 0.5 + 0.5 * hov),
        );
        if !badge.is_empty() {
            let bfont = sans(10.0);
            let bw = super::widgets::text_width(p, badge, bfont.clone()) + 12.0;
            let br = Rect::from_min_size(
                pos2(tx + title_w + 6.0, toggle.center().y - 7.0),
                vec2(bw.ceil(), 14.0),
            );
            let (bg, fg, base_op) = match tone {
                BadgeTone::Default => (t.border, t.foreground, 0.5),
                BadgeTone::Active => (alpha(t.primary, 0.16), t.primary, 0.9),
                BadgeTone::Warning => (alpha(t.warning, 0.18), t.warning, 0.95),
                BadgeTone::Critical => (alpha(t.error, 0.16), t.error_text(), 0.95),
            };
            let op = base_op + (1.0 - base_op) * hov;
            p.rect_filled(br, CornerRadius::same(7), opacity(bg, op));
            paint_tabular(
                p,
                br.center(),
                Align2::CENTER_CENTER,
                badge,
                10.0,
                opacity(fg, op),
            );
        }
        paint_onyx_icon(
            p,
            pos2(toggle.right() - 6.0 - 7.5, toggle.center().y),
            15.0,
            OnyxIcon::ChevronRight,
            opacity(mix(t.secondary_foreground, t.muted_foreground, hov), hov),
            1.8,
            90.0 * rot,
            false,
        );
        resp.clicked()
    }

    fn sub_list_row(
        ui: &mut Ui,
        t: &OnyxTokens,
        key: (&str, usize),
        title: &str,
        meta: &str,
        meta_col: Color32,
    ) {
        let w = ui.available_width();
        let (outer, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
        let r = Rect::from_min_max(
            pos2(outer.left() + 8.0, outer.top() + 1.0),
            pos2(outer.right() - 8.0, outer.bottom() - 1.0),
        );
        let resp = ui.interact(
            r,
            Id::new(("pt_overview_sub", key.0, key.1)),
            Sense::hover(),
        );
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r, CornerRadius::same(7), t.nav_hover());
        }
        let meta_font_size = 11.0;
        let meta_w = if meta.is_empty() {
            0.0
        } else {
            super::widgets::text_width(p, meta, crate::onyx::mono(meta_font_size)) + 4.0
        };
        let title_rect = Rect::from_min_max(
            pos2(r.left() + 8.0, r.top()),
            pos2(r.right() - 8.0 - meta_w - 8.0, r.bottom()),
        );
        let g = trunc_galley(
            p,
            title,
            sans(12.0),
            if resp.hovered() {
                t.foreground
            } else {
                t.secondary_foreground
            },
            title_rect.width(),
        );
        p.galley(
            pos2(title_rect.left(), r.center().y - g.size().y * 0.5),
            g,
            t.secondary_foreground,
        );
        if !meta.is_empty() {
            paint_tabular(
                p,
                pos2(r.right() - 8.0, r.center().y),
                Align2::RIGHT_CENTER,
                meta,
                meta_font_size,
                meta_col,
            );
        }
        resp.on_hover_text(title);
    }

    fn subagents_section(&mut self, ui: &mut Ui, t: &OnyxTokens) {
        let items: Vec<(String, String, bool)> = self
            .live
            .as_ref()
            .map(|l| {
                l.subagents
                    .iter()
                    .map(|s| {
                        let running = is_running_status(&s.status);
                        let meta = match s.elapsed_ms {
                            Some(ms) if running => clock(ms),
                            _ => status_zh(&s.status).to_string(),
                        };
                        let title = if s.title.trim().is_empty() {
                            s.id.clone()
                        } else {
                            s.title.clone()
                        };
                        (title, meta, running)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let any_running = items.iter().any(|(_, _, r)| *r);
        if Self::section_header(
            ui,
            t,
            "subagents",
            "子智能体",
            &items.len().to_string(),
            if any_running {
                BadgeTone::Active
            } else {
                BadgeTone::Default
            },
            self.open_subagents,
        ) {
            self.open_subagents = !self.open_subagents;
            self.prefs_dirty = true;
        }
        if self.open_subagents {
            ui.add_space(2.0);
            if items.is_empty() {
                Self::empty_row(ui, t, "暂无子智能体");
            }
            for (i, (title, meta, running)) in items.iter().enumerate() {
                Self::sub_list_row(
                    ui,
                    t,
                    ("subagent", i),
                    title,
                    meta,
                    if *running {
                        t.primary
                    } else {
                        t.muted_foreground
                    },
                );
            }
            ui.add_space(4.0);
        }
    }

    fn background_section(&mut self, ui: &mut Ui, t: &OnyxTokens) {
        let items: Vec<(String, String, bool, Option<f64>)> = self
            .live
            .as_ref()
            .map(|l| {
                l.background
                    .iter()
                    .map(|b| {
                        let running = is_running_status(&b.status);
                        let prog = b
                            .progress
                            .map(super::format::normalize_ratio)
                            .map(|p| p.clamp(0.0, 1.0));
                        let meta = match prog {
                            Some(p) => pct0(p),
                            None => status_zh(&b.status).to_string(),
                        };
                        let title = if b.title.trim().is_empty() {
                            b.id.clone()
                        } else {
                            b.title.clone()
                        };
                        (title, meta, running, prog)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let any_running = items.iter().any(|(_, _, r, _)| *r);
        if Self::section_header(
            ui,
            t,
            "background",
            "后台任务",
            &items.len().to_string(),
            if any_running {
                BadgeTone::Active
            } else {
                BadgeTone::Default
            },
            self.open_background,
        ) {
            self.open_background = !self.open_background;
            self.prefs_dirty = true;
        }
        if self.open_background {
            ui.add_space(2.0);
            if items.is_empty() {
                Self::empty_row(ui, t, "暂无后台任务");
            }
            for (i, (title, meta, running, prog)) in items.iter().enumerate() {
                Self::sub_list_row(
                    ui,
                    t,
                    ("background", i),
                    title,
                    meta,
                    if *running {
                        t.primary
                    } else {
                        t.muted_foreground
                    },
                );
                if let Some(pv) = prog {
                    let w = ui.available_width();
                    let (r, _) = ui.allocate_exact_size(vec2(w, 17.0), Sense::hover());
                    let bar = Rect::from_min_max(
                        pos2(r.left() + 16.0, r.top() + 1.0),
                        pos2(r.right() - 16.0, r.top() + 14.0),
                    );
                    paint_dot_progress(ui.painter(), t, bar, *pv as f32, DotBarState::Running);
                }
            }
            ui.add_space(4.0);
        }
    }

    fn empty_row(ui: &mut Ui, t: &OnyxTokens, text: &str) {
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        ui.painter().text(
            pos2(r.left() + 16.0, r.center().y),
            Align2::LEFT_CENTER,
            text,
            sans(11.5),
            t.muted_foreground,
        );
    }

    fn progress_section(&mut self, ui: &mut Ui, t: &OnyxTokens, view: &ProgressView, now: f64) {
        if Self::section_header(
            ui,
            t,
            "progress",
            "任务进度",
            &view.badge,
            view.badge_tone,
            self.open_progress,
        ) {
            self.open_progress = !self.open_progress;
            self.prefs_dirty = true;
        }
        if !self.open_progress {
            return;
        }
        let w = ui.available_width();
        // `.pt-ov-sec` 内边距 4 + `.pt-ov-body` 左右内边距 8：正文左右各缩进 12px
        let inset = BODY_INSET;
        let inner_w = w - inset * 2.0;
        ui.add_space(4.0);

        // 头部：40×40 状态球 + 标题 / 副标题
        let (head, _) = ui.allocate_exact_size(vec2(w, 40.0), Sense::hover());
        let orb_rect = Rect::from_min_size(pos2(head.left() + inset, head.top()), vec2(40.0, 40.0));
        let orb_resp = ui.interact(orb_rect, Id::new("pt_overview_orb"), Sense::hover());
        let rel = orb_resp.hover_pos().map(|pos| {
            (
                (pos.x - orb_rect.left()) / orb_rect.width() * 2.0 - 1.0,
                (pos.y - orb_rect.top()) / orb_rect.height() * 2.0 - 1.0,
            )
        });
        self.orb.set_pointer(rel);
        if rel.is_some() && view.mode.is_animated() {
            ui.ctx().request_repaint();
        }
        let p = ui.painter();
        self.orb.paint(p, orb_rect, t);
        orb_resp.on_hover_text(format!("任务进度 · {}", view.mode.label_zh()));

        let text_left = orb_rect.right() + 10.0;
        // `.pt-progress-pct`：有待办进度时标题行右端显示百分比（11.5px / 500 / muted）
        let pct_w = match &view.dots {
            Some(d) => {
                let r = paint_tabular(
                    p,
                    pos2(head.right() - inset, head.center().y),
                    Align2::RIGHT_CENTER,
                    &pct0(d.ratio),
                    11.5,
                    t.muted_foreground,
                );
                r.width() + 10.0
            }
            None => 0.0,
        };
        let text_w = (head.right() - inset - pct_w - text_left).max(20.0);
        let title_col = if view.title_warn {
            t.warning
        } else {
            t.foreground
        };
        let title_g = trunc_galley(p, &view.title, sans(13.0), title_col, text_w);
        let sub_g = view
            .sub
            .as_ref()
            .map(|s| trunc_galley(p, s, sans(11.5), t.muted_foreground, text_w));
        let block_h = title_g.size().y + sub_g.as_ref().map(|g| g.size().y + 1.0).unwrap_or(0.0);
        let mut y = head.center().y - block_h * 0.5;
        let title_h = title_g.size().y;
        p.galley(pos2(text_left, y), title_g, title_col);
        y += title_h + 1.0;
        if let Some(g) = sub_g {
            p.galley(pos2(text_left, y), g, t.muted_foreground);
        }
        if let Some(sub) = view.sub.as_deref() {
            // 副标题可能是被截断的问题原文或报错摘要：悬停看全文
            let sub_rect = Rect::from_min_max(pos2(text_left, head.top()), head.max);
            ui.interact(
                sub_rect,
                Id::new("pt_overview_progress_sub"),
                Sense::hover(),
            )
            .on_hover_text(format!("{}\n{sub}", view.title));
        }

        // 20 格点阵进度条（仅有待办进度时显示）：`.pt-progress-top` 内 7px 间距
        if let Some(d) = &view.dots {
            ui.add_space(7.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 13.0), Sense::hover());
            let bar = Rect::from_min_max(
                pos2(r.left() + inset, r.top()),
                pos2(r.right() - inset, r.bottom()),
            );
            paint_dot_progress(ui.painter(), t, bar, d.ratio as f32, d.state);
            ui.interact(bar, Id::new("pt_overview_dots"), Sense::hover())
                .on_hover_text(d.tooltip.as_str());
        }

        if let Some(hint) = &view.hint {
            ui.add_space(7.0);
            let (r, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            let g = trunc_galley(
                ui.painter(),
                hint,
                sans(11.0),
                opacity(t.muted_foreground, 0.9),
                inner_w,
            );
            ui.painter().galley(
                pos2(r.left() + inset, r.center().y - g.size().y * 0.5),
                g,
                t.muted_foreground,
            );
            ui.interact(r, Id::new("pt_overview_hint"), Sense::hover())
                .on_hover_text(hint.as_str());
        }

        // 工具调用竖向时间线
        if !view.trail.is_empty() {
            ui.add_space(8.0);
            if view.hidden_earlier > 0 {
                let (r, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
                ui.painter().text(
                    pos2(r.left() + inset + 4.0, r.center().y),
                    Align2::LEFT_CENTER,
                    format!("更早的 {} 步已折叠", view.hidden_earlier),
                    sans(11.0),
                    opacity(t.muted_foreground, 0.8),
                );
                ui.add_space(2.0);
            }
            Self::trail(ui, t, &view.trail, now);
        }

        // 底部双端统计脚标
        ui.add_space(8.0);
        let (foot, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        let p = ui.painter();
        paint_tabular(
            p,
            pos2(foot.left() + inset, foot.center().y),
            Align2::LEFT_CENTER,
            &format!("工具调用 {}", view.tool_calls),
            11.5,
            t.muted_foreground,
        );
        if let Some(ms) = view.elapsed_ms {
            paint_tabular(
                p,
                pos2(foot.right() - inset, foot.center().y),
                Align2::RIGHT_CENTER,
                &format!("用时 {}", clock(ms)),
                11.5,
                t.muted_foreground,
            );
        }
        ui.add_space(6.0);
    }

    /// 镂空隔离环时间线：竖线 `left 9.5px / top 11 / bottom 11`，6×6 圆点外套 2.5px 画布底色环切断竖线。
    fn trail(ui: &mut Ui, t: &OnyxTokens, rows: &[TrailRow], now: f64) {
        let w = ui.available_width();
        let n = rows.len();
        let row_h = 24.0;
        let gap = 2.0;
        let total_h = n as f32 * row_h + (n.saturating_sub(1)) as f32 * gap;
        let (outer, _) = ui.allocate_exact_size(vec2(w, total_h), Sense::hover());
        let rect = Rect::from_min_max(
            pos2(outer.left() + BODY_INSET, outer.top()),
            pos2(outer.right() - BODY_INSET, outer.bottom()),
        );
        let line_x = rect.left() + 10.0;
        if rect.height() > 22.0 {
            ui.painter().vline(
                line_x,
                (rect.top() + 11.0)..=(rect.bottom() - 11.0),
                Stroke::new(1.0_f32, t.trail_line()),
            );
        }
        for (i, row) in rows.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(rect.left(), rect.top() + i as f32 * (row_h + gap)),
                vec2(rect.width(), row_h),
            );
            let resp = ui.interact(r, Id::new(("pt_overview_trail", i)), Sense::hover());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(r, CornerRadius::same(7), t.nav_hover());
            }
            let c = pos2(line_x, r.center().y);
            let dot_col = match row.status {
                TrailStatus::Complete => t.success,
                TrailStatus::Running => t.primary,
                TrailStatus::Error => t.error,
                TrailStatus::Neutral => t.muted_foreground,
            };
            if row.status == TrailStatus::Running {
                // pt-beacon：外圈从 2.5px 扩到 7px 并淡出，1.6s 一周期
                let phase = ((now % 1.6) / 1.6) as f32;
                let k = (phase / 0.75).min(1.0);
                let spread = 2.5 + (7.0 - 2.5) * k;
                p.circle_filled(c, 3.0 + spread, alpha(t.primary, 0.45 * (1.0 - k)));
            }
            p.circle_filled(c, 3.0 + 2.5, t.background);
            p.circle_filled(c, 3.0, dot_col);

            let dur_font = 11.0;
            let dur_w = if row.dur.is_empty() {
                0.0
            } else {
                super::widgets::text_width(p, &row.dur, crate::onyx::mono(dur_font)) + 2.0
            };
            let label_left = r.left() + 4.0 + 12.0 + 8.0;
            let label_right = r.right() - 6.0 - dur_w - if dur_w > 0.0 { 8.0 } else { 0.0 };
            let running = row.status == TrailStatus::Running;
            let label_col = if running {
                t.foreground
            } else {
                t.secondary_foreground
            };
            let g = trunc_galley(
                p,
                &row.label,
                sans(12.0),
                label_col,
                (label_right - label_left).max(10.0),
            );
            p.galley(
                pos2(label_left, r.center().y - g.size().y * 0.5),
                g,
                label_col,
            );
            if !row.dur.is_empty() {
                paint_tabular(
                    p,
                    pos2(r.right() - 6.0, r.center().y),
                    Align2::RIGHT_CENTER,
                    &row.dur,
                    dur_font,
                    if running {
                        t.primary
                    } else {
                        t.muted_foreground
                    },
                );
            }
            resp.on_hover_text(row.tooltip.as_str());
        }
    }

    fn quota_section(&mut self, ui: &mut Ui, t: &OnyxTokens) -> Option<SidebarAction> {
        let quotas: Vec<QuotaItem> = self
            .live
            .as_ref()
            .map(|l| l.quotas.clone())
            .unwrap_or_default();
        let session = self.live.as_ref().and_then(|l| l.session_id.clone());
        let groups = group_quotas(&quotas);
        let worst = quotas
            .iter()
            .map(|q| quota_tone(&q.key, quota_ratio(q), &q.level))
            .fold(QuotaTone::Ok, |acc, x| match (acc, x) {
                (QuotaTone::Critical, _) | (_, QuotaTone::Critical) => QuotaTone::Critical,
                (QuotaTone::Warning, _) | (_, QuotaTone::Warning) => QuotaTone::Warning,
                _ => QuotaTone::Ok,
            });
        let tone = match worst {
            QuotaTone::Critical => BadgeTone::Critical,
            QuotaTone::Warning => BadgeTone::Warning,
            QuotaTone::Ok => BadgeTone::Default,
        };
        if Self::section_header(
            ui,
            t,
            "quota",
            "当前额度",
            &groups.len().to_string(),
            tone,
            self.open_quota,
        ) {
            self.open_quota = !self.open_quota;
            self.prefs_dirty = true;
        }
        if !self.open_quota {
            return None;
        }
        ui.add_space(2.0);
        if groups.is_empty() {
            Self::empty_row(ui, t, "暂无额度数据");
            ui.add_space(4.0);
            return None;
        }
        let mut action = None;
        let w = ui.available_width();
        for (gi, (name, items)) in groups.iter().enumerate() {
            let (outer, _) = ui.allocate_exact_size(vec2(w, 33.0), Sense::hover());
            let r = Rect::from_min_max(
                pos2(outer.left() + 4.0, outer.top() + 1.0),
                pos2(outer.right() - 4.0, outer.bottom() - 1.0),
            );
            // 「缓存」一行可点：下钻到该会话的缓存骤降请求
            let drill = items.iter().any(|q| q.key.trim() == "cache");
            let resp = ui.interact(
                r,
                Id::new(("pt_overview_quota", gi)),
                if drill {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            if drill && resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if drill && resp.clicked() {
                action = Some(SidebarAction::OpenCacheDrops(session.clone()));
            }
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(r, CornerRadius::same(8), alpha(t.secondary, 0.8));
            }
            let pills_n = items.len().min(3);
            let pills_w = pills_n as f32 * 72.0 + pills_n.saturating_sub(1) as f32 * 6.0;
            let name_rect = Rect::from_min_max(
                pos2(r.left() + 8.0, r.top()),
                pos2(r.right() - 8.0 - pills_w - 8.0, r.bottom()),
            );
            super::widgets::text_in(
                p,
                name_rect,
                Align2::LEFT_CENTER,
                name,
                sans(12.0),
                t.foreground,
            );
            let mut x = r.right() - 8.0 - pills_w;
            let mut tip = String::new();
            for q in items.iter().take(3) {
                let pill = Rect::from_min_size(pos2(x, r.center().y - 10.5), vec2(72.0, 21.0));
                paint_quota_pill(p, t, pill, q);
                x += 78.0;
                if !tip.is_empty() {
                    tip.push('\n');
                }
                tip.push_str(&quota_tooltip(name, q));
            }
            if drill {
                tip.push_str("\n点击查看本会话的缓存骤降请求");
            }
            resp.on_hover_text(tip);
        }
        ui.add_space(4.0);
        action
    }
}

fn status_zh(status: &str) -> &'static str {
    if is_running_status(status) {
        "运行中"
    } else if is_error_status(status) {
        "失败"
    } else if is_done_status(status) {
        "已完成"
    } else {
        match status.trim().to_ascii_lowercase().as_str() {
            "aborted" | "stopped" | "cancelled" | "canceled" => "已停止",
            "idle" => "空闲",
            "queued" => "排队中",
            _ => "未知",
        }
    }
}

/// 胶囊悬停说明：「近 5 小时花费：$1.23 · 另有 3 次请求未定价」「上下文：42%（55,000 / 131,072 token · deepseek-chat）」。
pub fn quota_tooltip(name: &str, q: &QuotaItem) -> String {
    let label = if q.label.trim().is_empty() {
        let win = q.window.trim();
        if win.is_empty() {
            name.to_string()
        } else {
            format!("{name}（{win}）")
        }
    } else {
        q.label.trim().to_string()
    };
    let mut s = format!("{label}：{}", quota_text(q));
    if q.key.trim() == "context" {
        if let Some(u) = q.used {
            let model = q
                .model
                .as_deref()
                .map(|m| format!(" · {m}"))
                .unwrap_or_default();
            match q.limit.filter(|l| *l > 0.0) {
                Some(l) => s.push_str(&format!(
                    "（{} / {} token{model}）",
                    super::format::trim_decimals(u, 0),
                    super::format::trim_decimals(l, 0)
                )),
                None => s.push_str(&format!(
                    "（{} token{model} · 上下文窗口未知）",
                    super::format::trim_decimals(u, 0)
                )),
            }
        }
    } else if q.display.is_none() {
        if let (Some(u), Some(l)) = (q.used, q.limit.filter(|l| *l > 0.0)) {
            s.push_str(&format!(
                "（{} / {}）",
                super::format::trim_decimals(u, 2),
                super::format::trim_decimals(l, 2)
            ));
        }
    }
    if let Some(n) = q.unpriced.filter(|n| *n > 0) {
        s.push_str(&format!(" · 另有 {n} 次请求未定价"));
    }
    s
}

/// 72×21 额度微胶囊：左弱右强 + 贴底 2px 进度条；色调取内核的 `level`（见 [`quota_tone`]）。
fn paint_quota_pill(p: &egui::Painter, t: &OnyxTokens, rect: Rect, q: &QuotaItem) {
    let ratio = quota_ratio(q);
    let tone = quota_tone(&q.key, ratio, &q.level);
    let (fg, bar) = match tone {
        QuotaTone::Ok => (t.foreground, t.primary),
        QuotaTone::Warning => (t.warning, t.warning),
        QuotaTone::Critical => (t.error_text(), t.error),
    };
    p.rect_filled(rect, CornerRadius::same(6), t.quota_pill());
    let win = quota_window(q);
    let win_w = if win.is_empty() {
        0.0
    } else {
        super::widgets::text_width(p, &win, sans(10.5)) + 4.0
    };
    if !win.is_empty() {
        let wr = Rect::from_min_max(
            pos2(rect.left() + 6.0, rect.top()),
            pos2(rect.center().x + 6.0, rect.bottom()),
        );
        super::widgets::text_in(
            p,
            wr,
            Align2::LEFT_CENTER,
            &win,
            sans(10.5),
            t.muted_foreground,
        );
    }
    // 金额类文字可能比百分比长（如 `$1234.56`）：放不下时逐级缩小字号，保证不压到窗口词
    let text = quota_text(q);
    let room = (rect.width() - 12.0 - win_w).max(12.0);
    let tab_w = |size: f32| {
        p.layout_job(super::widgets::tabular_job(&text, size, fg))
            .size()
            .x
    };
    let mut size = 11.0_f32;
    while size > 8.5 && tab_w(size) > room {
        size -= 0.5;
    }
    paint_tabular(
        p,
        pos2(rect.right() - 6.0, rect.center().y),
        Align2::RIGHT_CENTER,
        &text,
        size,
        fg,
    );
    if let Some(r) = ratio {
        let w = (rect.width() * r as f32).clamp(0.0, rect.width());
        if w > 0.5 {
            let full = w >= rect.width() - 0.5;
            let bar_rect = Rect::from_min_max(
                pos2(rect.left(), rect.bottom() - 2.0),
                pos2(rect.left() + w, rect.bottom()),
            );
            p.rect_filled(
                bar_rect,
                CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 2,
                    se: if full { 2 } else { 0 },
                },
                bar,
            );
        }
    }
}

/// 20 格点阵进度条状态。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotBarState {
    Running,
    Warning,
    Error,
}

/// `.pt-dot-progress`：13px 高底槽 + 百分比填充 + 右端 2px 前沿光标 + 20 颗 2.5px 圆点。
pub fn paint_dot_progress(
    p: &egui::Painter,
    t: &OnyxTokens,
    rect: Rect,
    pct: f32,
    state: DotBarState,
) {
    let pct = pct.clamp(0.0, 1.0);
    p.rect_filled(rect, CornerRadius::same(6), alpha(t.foreground, 0.035));
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, alpha(t.border, 0.8)),
        StrokeKind::Inside,
    );
    let fill_col = match state {
        DotBarState::Running => alpha(t.foreground, 0.13),
        DotBarState::Warning => alpha(t.warning, 0.20),
        DotBarState::Error => alpha(t.error, 0.18),
    };
    let fill_w = rect.width() * pct;
    if fill_w > 0.5 {
        let full = pct >= 0.999;
        let fr = Rect::from_min_size(rect.min, vec2(fill_w, rect.height()));
        p.rect_filled(
            fr,
            if full {
                CornerRadius::same(6)
            } else {
                CornerRadius {
                    nw: 5,
                    sw: 5,
                    ne: 2,
                    se: 2,
                }
            },
            fill_col,
        );
        if !full {
            let edge_h = rect.height() * 0.62;
            p.rect_filled(
                Rect::from_center_size(pos2(fr.right() - 1.0, rect.center().y), vec2(2.0, edge_h)),
                CornerRadius::same(1),
                alpha(t.foreground, 0.62),
            );
        }
    }
    let cell = rect.width() / 20.0;
    for i in 0..20 {
        let filled = pct >= 0.999 || (pct > 0.0 && ((i as f32 + 0.5) / 20.0) <= pct);
        let c = pos2(rect.left() + cell * (i as f32 + 0.5), rect.center().y);
        p.circle_filled(
            c,
            1.25,
            alpha(t.foreground, if filled { 0.58 } else { 0.22 }),
        );
    }
}
