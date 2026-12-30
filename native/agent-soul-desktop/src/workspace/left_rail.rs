//! `workspace/left_rail.rs` —— Antigravity 级克制清晰左栏会话树。
//!
//! 核心能力：
//! - 默认会话区仅展示 AgentSoul 原生会话（`is_native == true`），告别外部同步会话刷屏；
//! - 列表下方提供清晰克制的单击入口 `🌐 外部平台会话 (N) ▸/▾`（默认收起），展开后带平台短标签（AGY / AuraBot / DSH 等）浏览；
//! - 原生区与外部区均支持默认前 10 条折叠 + `展开更多 (M)` / `收起`；
//! - 每条会话极简单行排版（状态点 + 按像素宽度精准截断标题 + hover 完整 tooltip + 右侧低饱和相对时间 `刚刚/5m/7h/2d`）；
//! - 置顶 / 重命名 / 归档 / 恢复 / 删除全链路持久化至后端 `PATCH /api/sessions/:id` 等接口。

use crate::api::ApiHub;
use crate::chat_panel::{SessionRowAction, SessionSortMode};
use crate::models::SessionMeta;
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_kit::{
    action_pill_button, bold_text, interactive_chip, micro_pill_button, mono_meta,
    paint_themed_control_surface, semantic_badge, ControlRole, IconKind,
};
use super::project_index::{GroupRefSpec, GroupStatus, WorkspaceProjectIndex};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui,
};
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_VISIBLE_LIMIT: usize = 10;
/// 大列表（3,000+ 会话）保护：单分区展开态最多同时绘制 120 行，防止 egui 单帧卡顿。
pub(crate) const MAX_EXPANDED_VISIBLE_ROWS: usize = 120;
pub const TEMP_WORKSPACE_SENTINEL: &str = "__temporary__";

/// 左栏会话列表诚实异步状态（对齐宪法 Rule 9：禁止把断连/超时误渲染为空列表）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeftRailAsyncState {
    Loading,
    Disconnected,
    CachedSnapshot,
    Empty,
    Ready,
}

pub(crate) fn compute_left_rail_async_state(
    loading: bool,
    error: Option<&str>,
    session_count: usize,
) -> LeftRailAsyncState {
    if loading && session_count == 0 {
        LeftRailAsyncState::Loading
    } else if error.is_some() && session_count == 0 {
        LeftRailAsyncState::Disconnected
    } else if error.is_some() && session_count > 0 {
        LeftRailAsyncState::CachedSnapshot
    } else if session_count == 0 {
        LeftRailAsyncState::Empty
    } else {
        LeftRailAsyncState::Ready
    }
}

/// 计算大列表渲染条数上限（兼顾折叠态、搜索态与 3,000+ 会话防卡顿上限）。
pub(crate) fn capped_session_render_limit(
    total: usize,
    expanded: bool,
    has_query: bool,
    collapsed_limit: usize,
) -> usize {
    if expanded || has_query {
        total.min(MAX_EXPANDED_VISIBLE_ROWS)
    } else {
        total.min(collapsed_limit)
    }
}

/// 宪法 Rule 9：`1px` 虚线零态基线（禁止在加载/断连/空态画装饰性起伏曲线）。
fn paint_dashed_baseline(ui: &mut Ui, color: Color32) {
    let width = ui.available_width().max(24.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let y = rect.center().y;
    let mut x = rect.left();
    while x < rect.right() {
        let seg_end = (x + 4.0).min(rect.right());
        ui.painter()
            .line_segment([pos2(x, y), pos2(seg_end, y)], Stroke::new(1.0_f32, color));
        x += 8.0;
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct WorkspaceFolder {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default = "default_true")]
    pub expanded: bool,
    #[serde(default)]
    pub show_all: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
struct PersistedWorkspaces {
    #[serde(default)]
    workspaces: Vec<WorkspaceFolder>,
    #[serde(default)]
    session_workspace: HashMap<String, String>,
    #[serde(default)]
    active_workspace_id: Option<String>,
    #[serde(default)]
    active_temp_workspace: bool,
}

fn workspaces_json_path() -> Option<std::path::PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("data").join("workspaces.json")))
}

pub fn open_native_folder_dialog() -> Option<String> {
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '选择工作区文件夹'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Write($d.SelectedPath) }";
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-STA",
        "-WindowStyle",
        "Hidden",
        "-Command",
        script,
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    let chosen = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if chosen.is_empty() {
        None
    } else {
        Some(chosen)
    }
}

/// 左栏操作回传动作，由 `workspace/mod.rs` 统一调度状态与后端持久化。
#[derive(Debug, Clone)]
pub enum LeftRailAction {
    CreateSession,
    SelectActiveSession(String),
    SelectArchivedSession(SessionMeta),
    SwitchArchiveMode(bool),
    RenameSession {
        id: String,
        title: String,
    },
    TogglePinSession {
        id: String,
        pinned: bool,
    },
    SessionRowCmd {
        id: String,
        action: SessionRowAction,
    },
    CreateProject {
        name: String,
        shared_refs: Vec<String>,
    },
    CreateRound {
        project_id: String,
        title: String,
        goal: String,
        shared_refs: Vec<String>,
        group_specs: [GroupRefSpec; 3],
    },
    FocusProjectGroup {
        project_id: String,
        round_id: String,
        group_id: String,
        open_review: bool,
    },
    OpenRoundReview {
        project_id: String,
        round_id: String,
    },
    RetryGroup {
        project_id: String,
        round_id: String,
        group_id: String,
    },
    CollapseRail,
    #[allow(dead_code)]
    OpenHubTarget(String),
}

/// 左栏分组、折叠抽屉与重命名 UI 状态。
#[derive(Debug, Default, Clone)]
pub struct LeftRailUiState {
    pub pinned_ids: HashSet<String>,
    pub starred_ids: HashSet<String>,
    pub custom_titles: HashMap<String, String>,
    pub renaming_id: Option<String>,
    pub rename_draft: String,
    pub menu_id: Option<String>,
    pub menu_pos: Option<Pos2>,
    /// ★ FIX2(sess-menu-close)：打开菜单的那一帧跳过「点在外面」关闭判定。
    pub menu_skip_close_frame: bool,
    pub ws_loaded: bool,
    pub workspaces: Vec<WorkspaceFolder>,
    pub session_workspace: HashMap<String, String>,
    pub temp_confirmed_sessions: HashSet<String>,
    pub active_workspace_id: Option<String>,
    pub active_temp_workspace: bool,
    pub temp_expanded: bool,
    pub show_sort_bar: bool,
    pub draft_workspace_choice: Option<Option<String>>,
    pub pending_draft_ws: Option<Option<String>>,
    pub ws_pick_rx: Option<Arc<Mutex<mpsc::Receiver<Option<String>>>>>,
    /// 原生会话超过 10 条时是否展开全部（默认 false 折叠）。
    pub native_expanded: bool,
    /// 外部平台会话抽屉展开态（默认 false 收起，单击展开）。
    pub external_drawer_open: bool,
    /// 外部平台会话超过 10 条时是否展开全部（默认 false 折叠）。
    pub external_expanded: bool,
    /// 项目与轮次结构树折叠与新建表单状态
    pub collapsed_project_ids: HashSet<String>,
    pub show_new_project_form: bool,
    pub new_project_name: String,
    pub new_project_shared_refs: String,
    pub new_round_for_project: Option<String>,
    pub new_round_title: String,
    pub new_round_goal: String,
    pub new_round_shared_ref: String,
    pub new_round_group_use_shared: [bool; 3],
    pub new_round_group_own_refs: [String; 3],
    /// 聚光灯新手指引细粒度锚点（每帧由 render_left_rail 刷新）
    pub last_new_session_rect: Option<Rect>,
    pub last_workspace_toolbar_rect: Option<Rect>,
}

impl LeftRailUiState {
    pub fn ensure_workspaces_loaded(&mut self) {
        if self.ws_loaded {
            return;
        }
        self.ws_loaded = true;
        self.temp_expanded = true;
        if let Some(path) = workspaces_json_path() {
            if let Ok(raw) = std::fs::read_to_string(path) {
                if let Ok(data) = serde_json::from_str::<PersistedWorkspaces>(&raw) {
                    self.workspaces = data.workspaces;
                    self.session_workspace = data.session_workspace;
                    self.active_workspace_id = data.active_workspace_id;
                    self.active_temp_workspace = data.active_temp_workspace;
                }
            }
        }
    }

    pub fn save_workspaces(&self) {
        if let Some(path) = workspaces_json_path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let data = PersistedWorkspaces {
                workspaces: self.workspaces.clone(),
                session_workspace: self.session_workspace.clone(),
                active_workspace_id: self.active_workspace_id.clone(),
                active_temp_workspace: self.active_temp_workspace,
            };
            if let Ok(raw) = serde_json::to_string_pretty(&data) {
                let _ = std::fs::write(path, raw);
            }
        }
    }

    pub fn trigger_folder_picker(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.ws_pick_rx = Some(Arc::new(Mutex::new(rx)));
        let _ = std::thread::Builder::new()
            .name("workspace-folder-picker".into())
            .spawn(move || {
                let _ = tx.send(open_native_folder_dialog());
            });
    }

    pub fn add_workspace_from_path(&mut self, folder_path: String) -> Option<String> {
        let trimmed = folder_path.trim().trim_end_matches(['\\', '/']).to_string();
        if trimmed.is_empty() {
            return None;
        }
        let name = std::path::Path::new(&trimmed)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&trimmed)
            .to_string();
        if let Some(existing) = self.workspaces.iter_mut().find(|w| {
            w.path
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case(&trimmed))
        }) {
            existing.expanded = true;
            let id = existing.id.clone();
            self.active_workspace_id = Some(id.clone());
            self.active_temp_workspace = false;
            self.save_workspaces();
            return Some(id);
        }
        let id = format!(
            "ws-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        );
        self.workspaces.push(WorkspaceFolder {
            id: id.clone(),
            name,
            path: Some(trimmed),
            expanded: true,
            show_all: false,
        });
        self.active_workspace_id = Some(id.clone());
        self.active_temp_workspace = false;
        self.save_workspaces();
        Some(id)
    }

    pub fn session_has_workspace_choice(&self, sid: &str) -> bool {
        self.session_workspace.contains_key(sid) || self.temp_confirmed_sessions.contains(sid)
    }

    pub fn is_pinned(&self, meta: &SessionMeta) -> bool {
        meta.pinned || self.pinned_ids.contains(&meta.id)
    }

    pub fn effective_title(&self, meta: &SessionMeta) -> String {
        if let Some(custom) = self.custom_titles.get(&meta.id) {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        if let Some(t) = meta
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !is_placeholder_title(t, &meta.id) {
                return t.to_string();
            }
        }
        if !meta.resolved_is_native() {
            let clean = strip_external_prefix(&meta.id);
            if !clean.is_empty() {
                return clean.chars().take(18).collect();
            }
        }
        "新对话".to_string()
    }

    #[allow(dead_code)]
    pub fn toggle_pin(&mut self, id: &str) -> bool {
        if self.pinned_ids.remove(id) {
            false
        } else {
            self.pinned_ids.insert(id.to_string());
            true
        }
    }

    pub fn toggle_star(&mut self, id: &str) {
        if !self.starred_ids.remove(id) {
            self.starred_ids.insert(id.to_string());
        }
    }
}

pub fn short_session_id(id: &str) -> String {
    id.chars().take(10).collect()
}

pub fn is_placeholder_title(title: &str, session_id: &str) -> bool {
    let t = title.trim();
    if t.is_empty() {
        return true;
    }
    let low = t.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "新会话"
            | "新建会话"
            | "新对话"
            | "未命名"
            | "未命名会话"
            | "untitled"
            | "untitled chat"
            | "new chat"
            | "new session"
            | "default"
    ) {
        return true;
    }
    let sid_low = session_id.trim().to_ascii_lowercase();
    if !sid_low.is_empty() && (low == sid_low || (low.len() >= 6 && sid_low.starts_with(&low))) {
        return true;
    }
    if t.starts_with("会话 ") || t.starts_with("对话 ") {
        let rest = t.split_whitespace().nth(1).unwrap_or("");
        if rest.len() >= 4
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
        {
            return true;
        }
    }
    false
}

fn strip_external_prefix(id: &str) -> &str {
    let trimmed = id.trim();
    for p in [
        "agy-",
        "agy_",
        "antigravity-",
        "ab-",
        "ab_",
        "aurabot-",
        "qq-",
        "qq_",
        "dsh-",
        "dsh_",
        "wb-",
        "wb_",
        "workbuddy-",
        "claude-",
        "cc-",
        "codex-",
        "cursor-",
        "gemini-",
        "ext-",
    ] {
        if let Some((head, tail)) = trimmed.get(..p.len()).zip(trimmed.get(p.len()..)) {
            if !tail.is_empty() && head.eq_ignore_ascii_case(p) {
                return tail;
            }
        }
    }
    trimmed
}

/// 格式化低饱和相对时间（`刚刚 / 5m / 7h / 2d / 3mo`）。
pub fn format_relative_time(ts_ms: Option<f64>) -> String {
    let Some(ms) = ts_ms.filter(|v| v.is_finite() && *v > 0.0) else {
        return String::new();
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(ms);
    let diff_sec = ((now_ms - ms) / 1000.0).max(0.0) as u64;
    if diff_sec < 60 {
        "刚刚".to_string()
    } else if diff_sec < 3600 {
        format!("{}m", diff_sec / 60)
    } else if diff_sec < 86_400 {
        format!("{}h", diff_sec / 3600)
    } else if diff_sec < 86_400 * 30 {
        format!("{}d", diff_sec / 86_400)
    } else if diff_sec < 86_400 * 365 {
        format!("{}mo", diff_sec / (86_400 * 30))
    } else {
        format!("{}y", diff_sec / (86_400 * 365))
    }
}

/// 按真实像素宽度精准截断单行文字并补省略号，杜绝溢出与右栏时间相撞。
fn truncate_to_width(painter: &egui::Painter, text: &str, font: &FontId, max_width: f32) -> String {
    if max_width <= 24.0 || text.is_empty() {
        return String::new();
    }
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE);
    if full.size().x <= max_width {
        return text.to_string();
    }
    let ell_w = painter
        .layout_no_wrap("…".to_string(), font.clone(), Color32::WHITE)
        .size()
        .x;
    let budget = (max_width - ell_w).max(12.0);
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let cand: String = chars[..mid].iter().collect();
        let w = painter
            .layout_no_wrap(cand, font.clone(), Color32::WHITE)
            .size()
            .x;
        if w <= budget {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_string()
    } else {
        let mut out: String = chars[..lo].iter().collect();
        out.push('…');
        out
    }
}

/// 渲染左栏会话树（顶部 +新对话/搜索 + 等我处理汇聚区 + 项目与轮次树 + 最近会话 + 外部平台抽屉）。
#[allow(clippy::too_many_arguments)]
pub fn render_left_rail(
    ui: &mut Ui,
    api: &ApiHub,
    sessions: &[SessionMeta],
    archived_sessions: &[SessionMeta],
    show_archived: bool,
    selected_session_id: Option<&str>,
    viewing_archived_id: Option<&str>,
    streaming_session_ids: &HashSet<String>,
    session_filter: &mut String,
    session_sort: &mut SessionSortMode,
    sessions_loading: bool,
    sessions_error: Option<&str>,
    create_busy: bool,
    project_index: &WorkspaceProjectIndex,
    active_group_id: Option<&str>,
    rail_state: &mut LeftRailUiState,
    elapsed: f32,
) -> Vec<LeftRailAction> {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let mut actions = Vec::new();
    rail_state.ensure_workspaces_loaded();
    if let Some(receiver) = rail_state.ws_pick_rx.clone() {
        if let Ok(lock) = receiver.lock() {
            if let Ok(result) = lock.try_recv() {
                drop(lock);
                rail_state.ws_pick_rx = None;
                if let Some(path) = result {
                    if let Some(workspace_id) = rail_state.add_workspace_from_path(path) {
                        if let Some(session_id) = selected_session_id {
                            rail_state
                                .session_workspace
                                .insert(session_id.to_string(), workspace_id);
                            rail_state.temp_confirmed_sessions.remove(session_id);
                            rail_state.save_workspaces();
                        } else {
                            rail_state.draft_workspace_choice = Some(Some(workspace_id));
                        }
                    }
                }
            }
        }
    }
    // Bind workspace choices to the returned session id in SessionCreated only.

    // 1. 顶部新建会话 CTA + 归档切换 + 刷新
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let new_lbl = if create_busy {
            "创建中..."
        } else {
            "+ 新对话"
        };
        let new_font = FontId::new(type_scale::CAPTION, crate::theme::font_family_bold());
        let new_fg = if crate::ion::active(&tp) && !create_busy {
            crate::ion::ION_TACTICAL_INK
        } else if cur_theme == ThemeId::ObsidianPrism || is_editorial {
            tp.accent_primary
        } else {
            tp.text_primary
        };
        let galley = ui
            .painter()
            .layout_no_wrap(new_lbl.to_string(), new_font, new_fg);
        let btn_w = (galley.size().x + 22.0).max(84.0).ceil();
        let (btn_rect, btn_resp) = ui.allocate_exact_size(vec2(btn_w, 28.0), Sense::click());
    rail_state.last_new_session_rect = Some(btn_rect);
        if btn_resp.hovered() && !create_busy {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(btn_rect) {
            if crate::ion::active(&tp) && !create_busy {
                crate::ui_kit::paint_ion_liquid_pill(
                    ui.painter(),
                    btn_rect,
                    &tp,
                    tp.accent_primary,
                    true,
                    btn_resp.hovered(),
                    btn_resp.is_pointer_button_down_on(),
                    None,
                );
            } else {
            paint_themed_control_surface(
                ui.painter(),
                btn_rect,
                &tp,
                ControlRole::PrimaryCta,
                tp.accent_primary,
                !create_busy,
                btn_resp.hovered(),
                None,
            );
            }
            let tpos = pos2(
                btn_rect.center().x - galley.size().x * 0.5,
                btn_rect.center().y - galley.size().y * 0.5 - 0.5,
            );
            ui.painter().galley(tpos, galley, new_fg);
        }
        if btn_resp.clicked() && !create_busy {
            rail_state.pending_draft_ws = rail_state
                .active_workspace_id
                .clone()
                .map(Some)
                .or_else(|| rail_state.active_temp_workspace.then_some(None));
            actions.push(LeftRailAction::CreateSession);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // 4.5.1 极轻 28x28 折叠左栏矢量图标（单聊收起 38px 顶栏后的无损入口）
            let (col_rect, col_resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            if col_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(col_rect) {
                if col_resp.hovered() {
                    let hov_bg = if tp.is_light {
                        palette::with_alpha(tp.text_primary, 16)
                    } else {
                        Color32::from_rgba_unmultiplied(119, 177, 245, 24)
                    };
                    ui.painter()
                        .rect_filled(col_rect, CornerRadius::same(7), hov_bg);
                }
                let ic = if col_resp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_muted
                };
                let c = col_rect.center();
                // 纯矢量侧栏收起标（竖线 + 向左折箭，零豆腐块）
                ui.painter().line_segment(
                    [pos2(c.x - 5.5, c.y - 5.5), pos2(c.x - 5.5, c.y + 5.5)],
                    Stroke::new(1.3_f32, ic),
                );
                ui.painter().add(Shape::line(
                    vec![
                        pos2(c.x + 2.5, c.y - 4.0),
                        pos2(c.x - 1.5, c.y),
                        pos2(c.x + 2.5, c.y + 4.0),
                    ],
                    Stroke::new(1.35_f32, ic),
                ));
                ui.painter().line_segment(
                    [pos2(c.x - 1.0, c.y), pos2(c.x + 5.5, c.y)],
                    Stroke::new(1.3_f32, ic),
                );
            }
            if col_resp.on_hover_text("收起左侧会话栏").clicked() {
                actions.push(LeftRailAction::CollapseRail);
            }

            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "",
                tp.accent_secondary,
                false,
                elapsed,
            )
            .on_hover_text("刷新会话列表")
            .clicked()
            {
                api.fetch_sessions();
                if show_archived {
                    api.fetch_archived_sessions();
                }
            }

            let arch_lbl = if show_archived { "返回" } else { "归档" };
            let arch_resp = interactive_chip(ui, &tp, arch_lbl, show_archived, tp.semantic_warn);
            if arch_resp
                .on_hover_text(if show_archived {
                    "返回原生对话列表"
                } else {
                    "查看已归档会话（支持只读浏览与恢复）"
                })
                .clicked()
            {
                actions.push(LeftRailAction::SwitchArchiveMode(!show_archived));
            }
        });
    });
    ui.add_space(6.0);

    if !show_archived {
        ui.horizontal(|ui| {
            if interactive_chip(ui, &tp, "OneChat", false, tp.accent_primary)
                .on_hover_text("打开独立话题与持续任务 (Ctrl+Shift+O)").clicked() {
                actions.push(LeftRailAction::OpenHubTarget("onechat".to_owned()));
            }
            if ui.available_width() > 102.0 {
                ui.label(egui::RichText::new("话题与持续任务").size(12.0).color(tp.text_secondary));
            }
        });
        ui.add_space(4.0);
    }

    // 2. 紧凑搜索条常驻 + 排序与工作区文件夹管理
    {
        let search_slot = ui.painter().add(Shape::Noop);
        let search_inner = Frame::NONE
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.add_sized(
                    vec2((ui.available_width() - 2.0).max(100.0), 20.0),
                    TextEdit::singleline(session_filter)
                        .hint_text("搜索项目、轮次或会话...")
                        .frame(false),
                );
            });
        let mut search_st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer {
                0.0
            } else if is_editorial {
                4.0
            } else {
                9.0
            }),
            Some(palette::with_alpha(
                tp.bg_input,
                if tp.is_light { 236 } else { 196 },
            )),
            None,
            None,
            false,
            None,
        );
        search_st.shadow_blur = 0.0;
        search_st.shadow_color = Color32::TRANSPARENT;
        search_st.blur_layer = BlurSourceLayer::None;
        soul_gfx::paint_sdf_surface_into_slot(
            ui.painter(),
            search_slot,
            search_inner.response.rect,
            &search_st,
        );
        ui.add_space(5.0);
    }

    let ws_bar_resp = ui.horizontal(|ui| {
        let small = crate::ion::active(&tp) && ui.available_width() < 214.0;
        if !small || ui.available_width() >= 180.0 {
            ui.label(
                RichText::new("工作台")
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
            );
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if action_pill_button(ui, None, "文件夹", tp.accent_primary, false, elapsed)
                .on_hover_text("添加本地文件夹作为工作区")
                .clicked()
            {
                rail_state.trigger_folder_picker();
            }
            if action_pill_button(
                ui,
                None,
                "排序",
                tp.text_secondary,
                rail_state.show_sort_bar,
                elapsed,
            )
            .on_hover_text("排序")
            .clicked()
            {
                rail_state.show_sort_bar = !rail_state.show_sort_bar;
            }
        });
    });
    rail_state.last_workspace_toolbar_rect = Some(ws_bar_resp.response.rect);

    // 3. 精简排序条（默认原生视图无需冗余「仅 v4」按钮）
    if !show_archived && rail_state.show_sort_bar {
        if *session_sort == SessionSortMode::V4Only {
            *session_sort = SessionSortMode::ByTime;
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (mode, lbl) in [
                (SessionSortMode::ByTime, "最近"),
                (SessionSortMode::ByTitle, "标题"),
            ] {
                let active = *session_sort == mode;
                if interactive_chip(ui, &tp, lbl, active, tp.accent_secondary).clicked() {
                    *session_sort = mode;
                }
            }
            let native_total = sessions.iter().filter(|s| s.resolved_is_native()).count();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(mono_meta(
                    &format!("{native_total} 对话"),
                    type_scale::MICRO,
                    tp.text_muted,
                ));
            });
        });
        ui.add_space(5.0);
    } else if show_archived {
        ui.horizontal(|ui| {
            semantic_badge(
                ui,
                &tp,
                &format!("归档箱 · {} 条", archived_sessions.len()),
                tp.semantic_warn,
            );
        });
        ui.add_space(5.0);
    }

    let rail_async_state = compute_left_rail_async_state(
        sessions_loading,
        sessions_error,
        if show_archived {
            archived_sessions.len()
        } else {
            sessions.len()
        },
    );

    if let Some(err) = sessions_error {
        let banner_col = if rail_async_state == LeftRailAsyncState::CachedSnapshot {
            tp.semantic_warn
        } else {
            tp.semantic_err
        };
        let header_lbl = if rail_async_state == LeftRailAsyncState::CachedSnapshot {
            format!("已断连 · 保留缓存快照 ({} 条)", if show_archived { archived_sessions.len() } else { sessions.len() })
        } else {
            "会话服务未连通或超时".to_string()
        };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_1, banner_col, 0.08, 226))
            .stroke(Stroke::new(0.9_f32, palette::with_alpha(banner_col, 155)))
            .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 8 }))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(&header_lbl, type_scale::MICRO, banner_col));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if micro_pill_button(ui, "重试", tp.accent_primary, true)
                            .on_hover_text("重新请求会话列表")
                            .clicked()
                        {
                            if show_archived {
                                api.fetch_archived_sessions();
                            } else {
                                api.fetch_sessions();
                            }
                        }
                    });
                });
                ui.label(
                    RichText::new(err)
                        .size(type_scale::MICRO)
                        .color(tp.text_muted),
                );
            });
        ui.add_space(4.0);
    }

    // 4. 过滤、分区与排序
    let q = session_filter.trim().to_lowercase();
    let matches_query = |s: &SessionMeta, rail: &LeftRailUiState| -> bool {
        if q.is_empty() {
            return true;
        }
        let title = rail.effective_title(s).to_lowercase();
        let tag = s.resolved_source_tag().unwrap_or("").to_lowercase();
        title.contains(&q)
            || s.id.to_lowercase().contains(&q)
            || (!tag.is_empty() && tag.contains(&q))
    };

    let sort_vec = |vec: &mut Vec<&SessionMeta>, rail: &LeftRailUiState| {
        vec.sort_by(|a, b| {
            let pa = rail.is_pinned(a);
            let pb = rail.is_pinned(b);
            if pa != pb {
                return pb.cmp(&pa);
            }
            let sa = rail.starred_ids.contains(&a.id);
            let sb = rail.starred_ids.contains(&b.id);
            if sa != sb {
                return sb.cmp(&sa);
            }
            match *session_sort {
                SessionSortMode::ByTitle => rail.effective_title(a).cmp(&rail.effective_title(b)),
                SessionSortMode::ByTime | SessionSortMode::V4Only => {
                    let ta = a.activity_ts_ms().unwrap_or(0.0);
                    let tb = b.activity_ts_ms().unwrap_or(0.0);
                    tb.partial_cmp(&ta).unwrap_or(std::cmp::Ordering::Equal)
                }
            }
        });
    };

    let list_h = ui.available_height().max(120.0);

    ScrollArea::vertical()
        .id_salt("workspace_left_rail_scroll")
        .max_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if show_archived {
                let mut arch_vis: Vec<&SessionMeta> = archived_sessions
                    .iter()
                    .filter(|s| matches_query(s, rail_state))
                    .collect();
                sort_vec(&mut arch_vis, rail_state);
                if sessions_loading && arch_vis.is_empty() {
                    ui.label(
                        RichText::new("正在载入归档会话...")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                    paint_dashed_baseline(ui, palette::with_alpha(tp.text_muted, 130));
                    return;
                }
                if rail_async_state == LeftRailAsyncState::Disconnected {
                    ui.label(
                        RichText::new("暂未获取到归档会话（非空归档箱），请检查 Core 后重试。")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                    paint_dashed_baseline(ui, palette::with_alpha(tp.semantic_err, 145));
                    return;
                }
                if arch_vis.is_empty() {
                    ui.label(
                        RichText::new("归档箱暂无匹配会话")
                            .size(type_scale::CAPTION)
                            .color(tp.text_muted),
                    );
                    paint_dashed_baseline(ui, palette::with_alpha(tp.text_muted, 110));
                    return;
                }
                let arch_limit = capped_session_render_limit(
                    arch_vis.len(),
                    true,
                    !q.is_empty(),
                    DEFAULT_VISIBLE_LIMIT,
                );
                for meta in arch_vis.iter().take(arch_limit) {
                    render_session_row(
                        ui,
                        meta,
                        true,
                        !meta.resolved_is_native(),
                        viewing_archived_id == Some(meta.id.as_str()),
                        false,
                        rail_state,
                        &tp,
                        cur_theme,
                        is_editorial,
                        elapsed,
                        &mut actions,
                    );
                }
                if arch_vis.len() > MAX_EXPANDED_VISIBLE_ROWS {
                    ui.label(mono_meta(
                        format!(
                            "已显示前 {} / {} 条，请输入关键词筛选",
                            MAX_EXPANDED_VISIBLE_ROWS,
                            arch_vis.len()
                        ),
                        type_scale::MICRO,
                        tp.text_muted,
                    ));
                }
                return;
            }

            let all_native: Vec<&SessionMeta> =
                sessions.iter().filter(|s| s.resolved_is_native()).collect();
            let all_external: Vec<&SessionMeta> = sessions
                .iter()
                .filter(|s| !s.resolved_is_native())
                .collect();

            let mut native_vis: Vec<&SessionMeta> = all_native
                .iter()
                .copied()
                .filter(|s| matches_query(s, rail_state))
                .collect();
            let mut external_vis: Vec<&SessionMeta> = all_external
                .iter()
                .copied()
                .filter(|s| matches_query(s, rail_state))
                .collect();
            sort_vec(&mut native_vis, rail_state);
            sort_vec(&mut external_vis, rail_state);

            if sessions_loading && sessions.is_empty() {
                ui.label(
                    RichText::new("正在载入会话列表...")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
                paint_dashed_baseline(ui, palette::with_alpha(tp.text_muted, 130));
                return;
            }

            if rail_async_state == LeftRailAsyncState::Disconnected {
                ui.label(
                    RichText::new("暂未获取到会话列表（非空列表），请检查 Core 状态后点击重试。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
                paint_dashed_baseline(ui, palette::with_alpha(tp.semantic_err, 145));
                return;
            }

            // ── 0a. 「等我处理」跨组汇聚区（NeedsDecision / Failed / Ready 未看稿）──
            let attention_items = project_index.pending_attention_items();
            if !attention_items.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "等我处理",
                        type_scale::CAPTION,
                        tp.semantic_warn,
                    ));
                    semantic_badge(
                        ui,
                        &tp,
                        &format!("{}", attention_items.len()),
                        tp.semantic_warn,
                    );
                });
                ui.add_space(4.0);
                for item in &attention_items {
                    let st_col = match item.status {
                        GroupStatus::NeedsDecision => tp.semantic_warn,
                        GroupStatus::Failed => tp.semantic_err,
                        GroupStatus::Ready => tp.semantic_ok,
                        _ => tp.accent_secondary,
                    };
                    Frame::NONE
                        .fill(palette::mix_color(tp.surface_1, st_col, 0.09, 224))
                        .stroke(Stroke::new(0.9_f32, palette::with_alpha(st_col, 145)))
                        .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 8 }))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            let row_resp = ui
                                .horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let (dot_r, _) =
                                        ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                                    ui.painter().circle_filled(dot_r.center(), 3.2, st_col);
                                    ui.label(bold_text(
                                        format!("{} · {}组", item.project_name, item.group_label),
                                        type_scale::MICRO,
                                        tp.text_primary,
                                    ));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(mono_meta(
                                            item.status.label_zh(),
                                            type_scale::MICRO,
                                            st_col,
                                        ));
                                    });
                                })
                                .response
                                .interact(Sense::click());
                            if row_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if row_resp.clicked() {
                                actions.push(LeftRailAction::FocusProjectGroup {
                                    project_id: item.project_id.clone(),
                                    round_id: item.round_id.clone(),
                                    group_id: item.group_id.clone(),
                                    open_review: item.status == GroupStatus::Ready,
                                });
                            }
                            ui.label(
                                RichText::new(&item.summary)
                                    .size(type_scale::MICRO)
                                    .color(tp.text_secondary),
                            );
                            if item.status == GroupStatus::Failed {
                                ui.add_space(3.0);
                                ui.horizontal(|ui| {
                                    if micro_pill_button(ui, "只重试该组", tp.semantic_err, true)
                                        .on_hover_text("仅重试当前失败组别，保留其余已完成稿件")
                                        .clicked()
                                    {
                                        actions.push(LeftRailAction::RetryGroup {
                                            project_id: item.project_id.clone(),
                                            round_id: item.round_id.clone(),
                                            group_id: item.group_id.clone(),
                                        });
                                    }
                                });
                            }
                        });
                    ui.add_space(4.0);
                }
                ui.add_space(4.0);
            }

            // ── 0b. 「项目与轮次」结构树（新建项目 / 新建一轮 甲乙丙 / 进度与参考来源）──
            ui.horizontal(|ui| {
                ui.label(bold_text(
                    "项目与轮次",
                    type_scale::CAPTION,
                    tp.text_primary,
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if micro_pill_button(
                        ui,
                        if rail_state.show_new_project_form {
                            "收起"
                        } else {
                            "+ 新建项目"
                        },
                        tp.accent_primary,
                        rail_state.show_new_project_form,
                    )
                    .clicked()
                    {
                        rail_state.show_new_project_form = !rail_state.show_new_project_form;
                    }
                });
            });
            ui.add_space(4.0);

            if rail_state.show_new_project_form {
                Frame::NONE
                    .fill(tp.surface_1)
                    .stroke(Stroke::new(
                        0.9_f32,
                        palette::with_alpha(tp.accent_primary, 150),
                    ))
                    .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 8 }))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.add_sized(
                            vec2(ui.available_width().max(120.0), 22.0),
                            TextEdit::singleline(&mut rail_state.new_project_name)
                                .hint_text("项目名称，如 明天有现货"),
                        );
                        ui.add_space(4.0);
                        ui.add_sized(
                            vec2(ui.available_width().max(120.0), 22.0),
                            TextEdit::singleline(&mut rail_state.new_project_shared_refs)
                                .hint_text("共享参考（逗号分隔，可选）"),
                        );
                        ui.add_space(5.0);
                        ui.horizontal(|ui| {
                            if micro_pill_button(ui, "创建项目", tp.accent_primary, true).clicked()
                                && !rail_state.new_project_name.trim().is_empty()
                            {
                                let refs: Vec<String> = rail_state
                                    .new_project_shared_refs
                                    .split([',', '，', ';', '；'])
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_string)
                                    .collect();
                                actions.push(LeftRailAction::CreateProject {
                                    name: rail_state.new_project_name.trim().to_string(),
                                    shared_refs: refs,
                                });
                                rail_state.new_project_name.clear();
                                rail_state.new_project_shared_refs.clear();
                                rail_state.show_new_project_form = false;
                            }
                            if micro_pill_button(ui, "取消", tp.text_secondary, false).clicked() {
                                rail_state.show_new_project_form = false;
                            }
                        });
                    });
                ui.add_space(5.0);
            }

            if project_index.projects.is_empty() {
                ui.label(
                    RichText::new("尚未建立项目。直接聊天即可开始，需要三稿对照时点「+ 新建项目」。")
                        .size(type_scale::MICRO)
                        .color(tp.text_muted),
                );
                ui.add_space(6.0);
            } else {
                for proj in &project_index.projects {
                    if !q.is_empty() {
                        let proj_hit = proj.name.to_lowercase().contains(&q)
                            || proj
                                .rounds
                                .iter()
                                .any(|r| r.title.to_lowercase().contains(&q));
                        if !proj_hit {
                            continue;
                        }
                    }
                    let expanded = !rail_state.collapsed_project_ids.contains(&proj.id);
                    ui.horizontal(|ui| {
                        let arrow = if expanded { "v" } else { ">" };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("{arrow} {}", proj.name))
                                        .size(type_scale::CAPTION)
                                        .color(tp.text_primary),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            if expanded {
                                rail_state.collapsed_project_ids.insert(proj.id.clone());
                            } else {
                                rail_state.collapsed_project_ids.remove(&proj.id);
                            }
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let creating_here =
                                rail_state.new_round_for_project.as_deref() == Some(proj.id.as_str());
                            if micro_pill_button(
                                ui,
                                if creating_here { "取消" } else { "+ 新一轮" },
                                tp.accent_secondary,
                                creating_here,
                            )
                            .clicked()
                            {
                                if creating_here {
                                    rail_state.new_round_for_project = None;
                                } else {
                                    rail_state.new_round_for_project = Some(proj.id.clone());
                                    rail_state.new_round_title =
                                        format!("第 {} 轮", proj.rounds.len() + 1);
                                    rail_state.new_round_goal.clear();
                                    rail_state.new_round_shared_ref.clear();
                                    rail_state.new_round_group_use_shared = [true, true, false];
                                    rail_state.new_round_group_own_refs =
                                        [String::new(), String::new(), String::new()];
                                }
                            }
                        });
                    });

                    // 新建一轮（甲/乙/丙分组 + 共享参考 vs 各组独立参考）内联表单
                    if rail_state.new_round_for_project.as_deref() == Some(proj.id.as_str()) {
                        Frame::NONE
                            .fill(tp.surface_1)
                            .stroke(Stroke::new(
                                0.9_f32,
                                palette::with_alpha(tp.accent_secondary, 155),
                            ))
                            .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 8 }))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                ui.add_sized(
                                    vec2(ui.available_width().max(120.0), 22.0),
                                    TextEdit::singleline(&mut rail_state.new_round_title)
                                        .hint_text("轮次名，如 人物实验"),
                                );
                                ui.add_space(3.0);
                                ui.add_sized(
                                    vec2(ui.available_width().max(120.0), 22.0),
                                    TextEdit::singleline(&mut rail_state.new_round_goal)
                                        .hint_text("本轮共同目标"),
                                );
                                ui.add_space(3.0);
                                ui.add_sized(
                                    vec2(ui.available_width().max(120.0), 22.0),
                                    TextEdit::singleline(&mut rail_state.new_round_shared_ref)
                                        .hint_text("共享参考路径/说明（可选）"),
                                );
                                ui.add_space(4.0);
                                for (gi, glbl) in ["甲", "乙", "丙"].into_iter().enumerate() {
                                    ui.horizontal(|ui| {
                                        ui.label(bold_text(
                                            format!("{glbl}组"),
                                            type_scale::MICRO,
                                            tp.text_primary,
                                        ));
                                        let shared = rail_state.new_round_group_use_shared[gi];
                                        if micro_pill_button(
                                            ui,
                                            if shared { "共享参考" } else { "独立参考" },
                                            if shared {
                                                tp.accent_secondary
                                            } else {
                                                tp.accent_highlight
                                            },
                                            !shared,
                                        )
                                        .clicked()
                                        {
                                            rail_state.new_round_group_use_shared[gi] = !shared;
                                        }
                                    });
                                    if !rail_state.new_round_group_use_shared[gi] {
                                        ui.add_sized(
                                            vec2(ui.available_width().max(110.0), 20.0),
                                            TextEdit::singleline(
                                                &mut rail_state.new_round_group_own_refs[gi],
                                            )
                                            .hint_text(format!("{glbl}组独立参考（留空则自行找图）")),
                                        );
                                    }
                                }
                                ui.add_space(5.0);
                                ui.horizontal(|ui| {
                                    if micro_pill_button(
                                        ui,
                                        "建立甲/乙/丙",
                                        tp.accent_primary,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        let shared_refs: Vec<String> = rail_state
                                            .new_round_shared_ref
                                            .split([',', '，', ';', '；'])
                                            .map(str::trim)
                                            .filter(|s| !s.is_empty())
                                            .map(str::to_string)
                                            .collect();
                                        let make_spec = |idx: usize, lbl: &str| {
                                            let own: Vec<String> = rail_state
                                                .new_round_group_own_refs[idx]
                                                .split([',', '，', ';', '；'])
                                                .map(str::trim)
                                                .filter(|s| !s.is_empty())
                                                .map(str::to_string)
                                                .collect();
                                            GroupRefSpec {
                                                label: lbl.to_string(),
                                                use_shared_refs: rail_state
                                                    .new_round_group_use_shared[idx],
                                                own_refs: own,
                                            }
                                        };
                                        actions.push(LeftRailAction::CreateRound {
                                            project_id: proj.id.clone(),
                                            title: rail_state.new_round_title.trim().to_string(),
                                            goal: rail_state.new_round_goal.trim().to_string(),
                                            shared_refs,
                                            group_specs: [
                                                make_spec(0, "甲"),
                                                make_spec(1, "乙"),
                                                make_spec(2, "丙"),
                                            ],
                                        });
                                        rail_state.new_round_for_project = None;
                                    }
                                });
                            });
                        ui.add_space(4.0);
                    }

                    if expanded {
                        if !proj.shared_refs.is_empty() {
                            ui.label(mono_meta(
                                format!("共享参考: {}", proj.shared_refs.join(" / ")),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                        }
                        for round in &proj.rounds {
                            Frame::NONE
                                .fill(palette::with_alpha(tp.surface_1, 165))
                                .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 7 }))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(bold_text(
                                            &round.title,
                                            type_scale::MICRO,
                                            tp.text_primary,
                                        ));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if micro_pill_button(
                                                ui,
                                                "看三稿",
                                                tp.accent_primary,
                                                round.ready_group_count() >= 2,
                                            )
                                            .clicked()
                                            {
                                                actions.push(LeftRailAction::OpenRoundReview {
                                                    project_id: proj.id.clone(),
                                                    round_id: round.id.clone(),
                                                });
                                            }
                                            ui.label(mono_meta(
                                                round.progress_label(),
                                                type_scale::MICRO,
                                                tp.text_muted,
                                            ));
                                        });
                                    });
                                    ui.add_space(3.0);
                                    for group in &round.groups {
                                        let g_col = match group.status {
                                            GroupStatus::Ready => tp.semantic_ok,
                                            GroupStatus::Running => tp.accent_primary,
                                            GroupStatus::Failed => tp.semantic_err,
                                            GroupStatus::NeedsDecision => tp.semantic_warn,
                                            GroupStatus::Idle => tp.text_muted,
                                        };
                                        let is_cur = active_group_id == Some(group.id.as_str())
                                            || (!group.session_id.is_empty()
                                                && selected_session_id
                                                    == Some(group.session_id.as_str()));
                                        let ver_tag = group
                                            .latest_version_num()
                                            .map(|v| format!("v{v}"))
                                            .unwrap_or_else(|| group.status.label_zh().to_string());
                                        let ref_src = group.ref_source_summary(&proj.shared_refs);
                                        let gresp = ui
                                            .horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                let (dr, _) = ui.allocate_exact_size(
                                                    vec2(8.0, 14.0),
                                                    Sense::hover(),
                                                );
                                                ui.painter().circle_filled(dr.center(), 3.0, g_col);
                                                ui.label(bold_text(
                                                    format!("{}组", group.label),
                                                    type_scale::MICRO,
                                                    if is_cur {
                                                        tp.accent_primary
                                                    } else {
                                                        tp.text_primary
                                                    },
                                                ));
                                                ui.label(mono_meta(
                                                    &ver_tag,
                                                    type_scale::MICRO,
                                                    g_col,
                                                ));
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(mono_meta(
                                                            &ref_src,
                                                            type_scale::MICRO,
                                                            tp.text_muted,
                                                        ));
                                                    },
                                                );
                                            })
                                            .response
                                            .interact(Sense::click())
                                            .on_hover_text(format!(
                                                "{} / {} · {}组 ({})\n参考来源: {}",
                                                proj.name,
                                                round.title,
                                                group.label,
                                                ver_tag,
                                                ref_src
                                            ));
                                        if gresp.hovered() {
                                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                        }
                                        if gresp.clicked() {
                                            actions.push(LeftRailAction::FocusProjectGroup {
                                                project_id: proj.id.clone(),
                                                round_id: round.id.clone(),
                                                group_id: group.id.clone(),
                                                open_review: false,
                                            });
                                        }
                                    }
                                });
                            ui.add_space(3.0);
                        }
                    }
                    ui.add_space(4.0);
                }
            }

            let sep_p = ui.available_rect_before_wrap();
            ui.painter().line_segment(
                [
                    pos2(sep_p.left() + 4.0, sep_p.top()),
                    pos2(sep_p.right() - 4.0, sep_p.top()),
                ],
                Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 145)),
            );
            ui.add_space(6.0);
            ui.label(bold_text("最近会话", type_scale::CAPTION, tp.text_secondary));
            ui.add_space(3.0);

            // ── A. 工作区会话树。外部平台区仍由下方原有抽屉管理。 ──
            let live_workspace_ids: HashSet<String> =
                rail_state.workspaces.iter().map(|w| w.id.clone()).collect();
            let temp_sessions: Vec<&SessionMeta> = native_vis
                .iter()
                .copied()
                .filter(|s| {
                    rail_state
                        .session_workspace
                        .get(&s.id)
                        .is_none_or(|id| !live_workspace_ids.contains(id))
                })
                .collect();
            let mut remove_workspace: Option<usize> = None;
            let mut workspace_state_dirty = false;
            let workspaces_snapshot = rail_state.workspaces.clone();
            for (index, workspace) in workspaces_snapshot.iter().enumerate() {
                let workspace_id = workspace.id.clone();
                let workspace_name = workspace.name.clone();
                let is_active =
                    rail_state.active_workspace_id.as_deref() == Some(workspace_id.as_str());
                ui.horizontal(|ui| {
                    let arrow = if workspace.expanded { "v" } else { ">" };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{arrow}  {}", workspace.name))
                                    .size(type_scale::CAPTION)
                                    .color(if is_active {
                                        tp.accent_primary
                                    } else {
                                        tp.text_primary
                                    }),
                            )
                            .frame(false),
                        )
                        .on_hover_text(workspace.path.as_deref().unwrap_or("工作区"))
                        .clicked()
                    {
                        if let Some(ws) = rail_state.workspaces.get_mut(index) {
                            ws.expanded = !workspace.expanded;
                        }
                        rail_state.active_workspace_id = Some(workspace_id.clone());
                        rail_state.active_temp_workspace = false;
                        workspace_state_dirty = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "移除",
                            tp.semantic_warn,
                            false,
                            elapsed,
                        )
                        .on_hover_text("移除工作区，会话移回临时会话")
                        .clicked()
                        {
                            remove_workspace = Some(index);
                        }
                        if action_pill_button(ui, None, "新建", tp.accent_primary, false, elapsed)
                            .on_hover_text(format!("在「{workspace_name}」中新建会话"))
                            .clicked()
                            && !create_busy
                        {
                            rail_state.active_workspace_id = Some(workspace_id.clone());
                            rail_state.active_temp_workspace = false;
                            if let Some(ws) = rail_state.workspaces.get_mut(index) {
                                ws.expanded = true;
                            }
                            rail_state.pending_draft_ws = Some(Some(workspace_id.clone()));
                            actions.push(LeftRailAction::CreateSession);
                            workspace_state_dirty = true;
                        }
                    });
                });
                let workspace_sessions: Vec<&SessionMeta> = native_vis
                    .iter()
                    .copied()
                    .filter(|s| {
                        rail_state.session_workspace.get(&s.id).map(String::as_str)
                            == Some(workspace_id.as_str())
                    })
                    .collect();
                if workspace.expanded || !q.is_empty() {
                    let limit = capped_session_render_limit(
                        workspace_sessions.len(),
                        workspace.show_all,
                        !q.is_empty(),
                        5,
                    );
                    for meta in workspace_sessions.iter().take(limit) {
                        render_session_row(
                            ui,
                            meta,
                            false,
                            false,
                            selected_session_id == Some(meta.id.as_str()),
                            streaming_session_ids.contains(&meta.id),
                            rail_state,
                            &tp,
                            cur_theme,
                            is_editorial,
                            elapsed,
                            &mut actions,
                        );
                    }
                    if workspace_sessions.len() > MAX_EXPANDED_VISIBLE_ROWS
                        && (workspace.show_all || !q.is_empty())
                    {
                        ui.label(mono_meta(
                            format!(
                                "已显示前 {} / {} 条，请输入关键词筛选",
                                MAX_EXPANDED_VISIBLE_ROWS,
                                workspace_sessions.len()
                            ),
                            type_scale::MICRO,
                            tp.text_muted,
                        ));
                    }
                    if q.is_empty() && workspace_sessions.len() > 5 {
                        let label = if workspace.show_all {
                            "收起会话列表".to_string()
                        } else {
                            format!("展开其余 {} 个会话", workspace_sessions.len() - 5)
                        };
                        if render_expand_more_button(ui, &tp, &label) {
                            if let Some(ws) = rail_state.workspaces.get_mut(index) {
                                ws.show_all = !workspace.show_all;
                            }
                            workspace_state_dirty = true;
                        }
                    }
                }
                ui.add_space(3.0);
            }

            ui.horizontal(|ui| {
                let arrow = if rail_state.temp_expanded { "v" } else { ">" };
                let active = rail_state.active_temp_workspace;
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{arrow}  临时会话 ({})", temp_sessions.len()))
                                .size(type_scale::CAPTION)
                                .color(if active {
                                    tp.accent_primary
                                } else {
                                    tp.text_secondary
                                }),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    rail_state.temp_expanded = !rail_state.temp_expanded;
                    rail_state.active_workspace_id = None;
                    rail_state.active_temp_workspace = true;
                    workspace_state_dirty = true;
                }
            });
            if rail_state.temp_expanded || !q.is_empty() {
                let limit = capped_session_render_limit(
                    temp_sessions.len(),
                    rail_state.native_expanded,
                    !q.is_empty(),
                    5,
                );
                for meta in temp_sessions.iter().take(limit) {
                    render_session_row(
                        ui,
                        meta,
                        false,
                        false,
                        selected_session_id == Some(meta.id.as_str()),
                        streaming_session_ids.contains(&meta.id),
                        rail_state,
                        &tp,
                        cur_theme,
                        is_editorial,
                        elapsed,
                        &mut actions,
                    );
                }
                if temp_sessions.len() > MAX_EXPANDED_VISIBLE_ROWS
                    && (rail_state.native_expanded || !q.is_empty())
                {
                    ui.label(mono_meta(
                        format!(
                            "已显示前 {} / {} 条，请输入关键词筛选",
                            MAX_EXPANDED_VISIBLE_ROWS,
                            temp_sessions.len()
                        ),
                        type_scale::MICRO,
                        tp.text_muted,
                    ));
                }
                if q.is_empty() && temp_sessions.len() > 5 {
                    let label = if rail_state.native_expanded {
                        "收起临时会话".to_string()
                    } else {
                        format!("展开其余 {} 个会话", temp_sessions.len() - 5)
                    };
                    if render_expand_more_button(ui, &tp, &label) {
                        rail_state.native_expanded = !rail_state.native_expanded;
                        workspace_state_dirty = true;
                    }
                }
            }
            if let Some(index) = remove_workspace {
                if index < rail_state.workspaces.len() {
                    let removed = rail_state.workspaces.remove(index);
                    rail_state
                        .session_workspace
                        .retain(|_, workspace_id| workspace_id != &removed.id);
                    if rail_state.active_workspace_id.as_deref() == Some(removed.id.as_str()) {
                        rail_state.active_workspace_id = None;
                        rail_state.active_temp_workspace = false;
                    }
                    workspace_state_dirty = true;
                }
            }
            if workspace_state_dirty {
                rail_state.save_workspaces();
            }

            // ── B. 外部平台会话单击折叠抽屉（默认收起） ──
            if !all_external.is_empty() {
                ui.add_space(8.0);
                let sep_rect = ui.available_rect_before_wrap();
                ui.painter().line_segment(
                    [
                        pos2(sep_rect.left() + 4.0, sep_rect.top()),
                        pos2(sep_rect.right() - 4.0, sep_rect.top()),
                    ],
                    Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 145)),
                );
                ui.add_space(7.0);

                let drawer_lbl = if !q.is_empty() {
                    format!(
                        "外部平台会话 (命中 {} / {})",
                        external_vis.len(),
                        all_external.len()
                    )
                } else {
                    format!("外部平台会话 ({})", all_external.len())
                };
                if render_external_drawer_toggle(
                    ui,
                    &tp,
                    &drawer_lbl,
                    rail_state.external_drawer_open,
                ) {
                    rail_state.external_drawer_open = !rail_state.external_drawer_open;
                }

                if rail_state.external_drawer_open {
                    ui.add_space(4.0);
                    if external_vis.is_empty() {
                        ui.label(
                            RichText::new("无匹配的外部平台会话")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                    } else {
                        let ext_limit = capped_session_render_limit(
                            external_vis.len(),
                            rail_state.external_expanded,
                            !q.is_empty(),
                            DEFAULT_VISIBLE_LIMIT,
                        );
                        for meta in external_vis.iter().take(ext_limit) {
                            render_session_row(
                                ui,
                                meta,
                                false,
                                true,
                                selected_session_id == Some(meta.id.as_str()),
                                streaming_session_ids.contains(&meta.id),
                                rail_state,
                                &tp,
                                cur_theme,
                                is_editorial,
                                elapsed,
                                &mut actions,
                            );
                        }
                        if external_vis.len() > MAX_EXPANDED_VISIBLE_ROWS
                            && (rail_state.external_expanded || !q.is_empty())
                        {
                            ui.label(mono_meta(
                                format!(
                                    "已显示前 {} / {} 条，请输入关键词筛选",
                                    MAX_EXPANDED_VISIBLE_ROWS,
                                    external_vis.len()
                                ),
                                type_scale::MICRO,
                                tp.text_muted,
                            ));
                        }
                        if q.is_empty() && external_vis.len() > DEFAULT_VISIBLE_LIMIT {
                            let ext_hidden = external_vis.len() - DEFAULT_VISIBLE_LIMIT;
                            let lbl = if rail_state.external_expanded {
                                "收起外部会话".to_string()
                            } else {
                                format!("展开更多 ({ext_hidden})")
                            };
                            if render_expand_more_button(ui, &tp, &lbl) {
                                rail_state.external_expanded = !rail_state.external_expanded;
                            }
                        }
                    }
                }
            }
        });

    // 5. 会话行上下文弹出菜单（置顶 / 星标 / 重命名 / 归档 / 恢复 / 删除）
    if let (Some(mid), Some(mpos)) = (rail_state.menu_id.clone(), rail_state.menu_pos) {
        let mut close_menu = false;
        let screen = ui.ctx().screen_rect();
        let clamped_pos = pos2(
            mpos.x.min(screen.right() - 156.0).max(8.0),
            mpos.y.min(screen.bottom() - 190.0).max(8.0),
        );
        let area_resp = egui::Area::new(Id::new("workspace_session_ctx_menu"))
            .order(Order::Tooltip)
            .fixed_pos(clamped_pos)
            .show(ui.ctx(), |ui| {
                let menu_slot = ui.painter().add(Shape::Noop);
                let menu_inner = Frame::NONE.inner_margin(Margin::same(6)).show(ui, |ui| {
                    ui.set_width(138.0);
                    let meta_ref = sessions.iter().find(|s| s.id == mid);
                    let is_p = meta_ref
                        .map(|m| rail_state.is_pinned(m))
                        .unwrap_or_else(|| rail_state.pinned_ids.contains(&mid));
                    let is_s = rail_state.starred_ids.contains(&mid);
                    let mut menu_btn = |lbl: &str, col: Color32| {
                        ui.add_sized(
                            vec2(126.0, 26.0),
                            egui::Button::new(
                                RichText::new(lbl).size(type_scale::CAPTION).color(col),
                            )
                            .fill(Color32::TRANSPARENT)
                            .corner_radius(CornerRadius::same(if tp.use_chamfer { 2 } else { 6 })),
                        )
                        .clicked()
                    };

                    if !show_archived {
                        if menu_btn(if is_p { "取消置顶" } else { "置顶会话" }, tp.text_primary)
                        {
                            let next_pin = !is_p;
                            if next_pin {
                                rail_state.pinned_ids.insert(mid.clone());
                            } else {
                                rail_state.pinned_ids.remove(&mid);
                            }
                            actions.push(LeftRailAction::TogglePinSession {
                                id: mid.clone(),
                                pinned: next_pin,
                            });
                            close_menu = true;
                        }
                        if menu_btn(
                            if is_s { "取消星标" } else { "加入星标" },
                            tp.accent_highlight,
                        ) {
                            rail_state.toggle_star(&mid);
                            close_menu = true;
                        }
                        if menu_btn("重命名", tp.accent_secondary) {
                            let cur = meta_ref
                                .map(|s| rail_state.effective_title(s))
                                .unwrap_or_default();
                            rail_state.renaming_id = Some(mid.clone());
                            rail_state.rename_draft = cur;
                            close_menu = true;
                        }
                        let workspace_choices: Vec<(String, String)> = rail_state
                            .workspaces
                            .iter()
                            .map(|workspace| (workspace.id.clone(), workspace.name.clone()))
                            .collect();
                        for (workspace_id, workspace_name) in workspace_choices {
                            if menu_btn(&format!("归入: {workspace_name}"), tp.accent_primary) {
                                rail_state
                                    .session_workspace
                                    .insert(mid.clone(), workspace_id);
                                rail_state.temp_confirmed_sessions.remove(&mid);
                                rail_state.save_workspaces();
                                close_menu = true;
                            }
                        }
                        if rail_state.session_workspace.contains_key(&mid)
                            && menu_btn("移回临时会话", tp.text_secondary)
                        {
                            rail_state
                                .session_workspace
                                .insert(mid.clone(), TEMP_WORKSPACE_SENTINEL.to_string());
                            rail_state.temp_confirmed_sessions.insert(mid.clone());
                            rail_state.save_workspaces();
                            close_menu = true;
                        }
                        if menu_btn("归档会话", tp.semantic_warn) {
                            actions.push(LeftRailAction::SessionRowCmd {
                                id: mid.clone(),
                                action: SessionRowAction::Archive,
                            });
                            close_menu = true;
                        }
                    } else if menu_btn("恢复会话", tp.semantic_ok) {
                        actions.push(LeftRailAction::SessionRowCmd {
                            id: mid.clone(),
                            action: SessionRowAction::Restore,
                        });
                        close_menu = true;
                    }

                    if menu_btn("删除会话", tp.semantic_err) {
                        actions.push(LeftRailAction::SessionRowCmd {
                            id: mid.clone(),
                            action: SessionRowAction::Delete,
                        });
                        close_menu = true;
                    }
                });
                let menu_st = SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(tp.bg_glass_strong),
                    Some(tp.accent_primary),
                    None,
                    true,
                    None,
                );
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    menu_slot,
                    menu_inner.response.rect,
                    &menu_st,
                );
            });

        let skip_this_frame = rail_state.menu_skip_close_frame;
        if skip_this_frame {
            rail_state.menu_skip_close_frame = false;
        }
        let clicked_outside = !skip_this_frame
            && ui.ctx().input(|i| i.pointer.any_click())
            && !area_resp.response.contains_pointer();

        if close_menu || clicked_outside || ui.ctx().input(|i| i.key_pressed(Key::Escape)) {
            rail_state.menu_id = None;
            rail_state.menu_pos = None;
            rail_state.menu_skip_close_frame = false;
        }
    }

    actions
}

fn render_expand_more_button(ui: &mut Ui, tp: &crate::theme::ThemePalette, label: &str) -> bool {
    let w = ui.available_width().max(100.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let fill = if resp.hovered() {
            palette::with_alpha(tp.surface_2, 165)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(if tp.use_chamfer { 2 } else { 7 }),
            fill,
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(if tp.use_chamfer { 2 } else { 7 }),
            Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 150)),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(type_scale::MICRO),
            if resp.hovered() {
                tp.text_primary
            } else {
                tp.text_muted
            },
        );
    }
    ui.add_space(3.0);
    resp.clicked()
}

fn render_external_drawer_toggle(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    label: &str,
    open: bool,
) -> bool {
    let w = ui.available_width().max(100.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let fill = if open || resp.hovered() {
            palette::mix_color(tp.surface_2, tp.accent_secondary, 0.10, 185)
        } else {
            palette::with_alpha(tp.surface_1, 128)
        };
        let border = if open || resp.hovered() {
            palette::with_alpha(tp.accent_secondary, 130)
        } else {
            palette::with_alpha(tp.hairline, 130)
        };
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(if tp.use_chamfer { 2 } else { 8 }),
            fill,
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(if tp.use_chamfer { 2 } else { 8 }),
            Stroke::new(0.85_f32, border),
            egui::StrokeKind::Inside,
        );
        let fg = if open || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        // 左侧纯矢量地球网格图标（零豆腐块）
        let ic = pos2(rect.left() + 14.0, rect.center().y);
        let ir = 5.0_f32;
        let icon_col = if open {
            tp.accent_secondary
        } else {
            tp.text_muted
        };
        ui.painter()
            .circle_stroke(ic, ir, Stroke::new(1.05_f32, icon_col));
        ui.painter().line_segment(
            [pos2(ic.x - ir, ic.y), pos2(ic.x + ir, ic.y)],
            Stroke::new(0.85_f32, icon_col),
        );
        ui.painter().line_segment(
            [pos2(ic.x, ic.y - ir), pos2(ic.x, ic.y + ir)],
            Stroke::new(0.85_f32, icon_col),
        );

        let lbl_font = FontId::proportional(type_scale::MICRO);
        let clipped = truncate_to_width(ui.painter(), label, &lbl_font, (w - 44.0).max(40.0));
        ui.painter().text(
            pos2(rect.left() + 25.0, rect.center().y),
            Align2::LEFT_CENTER,
            clipped,
            lbl_font,
            fg,
        );

        // 右侧纯矢量展开/收起尖角（零豆腐块）
        let ac = pos2(rect.right() - 12.0, rect.center().y);
        let arrow_pts = if open {
            vec![
                pos2(ac.x - 3.5, ac.y - 1.8),
                pos2(ac.x, ac.y + 2.2),
                pos2(ac.x + 3.5, ac.y - 1.8),
            ]
        } else {
            vec![
                pos2(ac.x - 1.8, ac.y - 3.5),
                pos2(ac.x + 2.2, ac.y),
                pos2(ac.x - 1.8, ac.y + 3.5),
            ]
        };
        ui.painter()
            .add(Shape::line(arrow_pts, Stroke::new(1.3_f32, tp.text_muted)));
    }
    resp.clicked()
}

/// 渲染单条极简会话行（单行标题 + 相对时间 + 悬停三点菜单 + 完整 tooltip）。
#[allow(clippy::too_many_arguments)]
fn render_session_row(
    ui: &mut Ui,
    meta: &SessionMeta,
    show_archived: bool,
    show_source_tag: bool,
    is_selected: bool,
    is_streaming_bg: bool,
    rail_state: &mut LeftRailUiState,
    tp: &crate::theme::ThemePalette,
    cur_theme: ThemeId,
    is_editorial: bool,
    elapsed: f32,
    actions: &mut Vec<LeftRailAction>,
) {
    let is_pinned = rail_state.is_pinned(meta);
    let is_starred = rail_state.starred_ids.contains(&meta.id);

    // 内联重命名模式
    if rail_state.renaming_id.as_deref() == Some(meta.id.as_str()) {
        Frame::NONE
            .fill(tp.surface_2)
            .stroke(Stroke::new(1.0_f32, tp.accent_primary))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                let te = ui.add(
                    TextEdit::singleline(&mut rail_state.rename_draft)
                        .desired_width(ui.available_width()),
                );
                if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let clean = rail_state.rename_draft.trim().to_string();
                    if !clean.is_empty() {
                        rail_state
                            .custom_titles
                            .insert(meta.id.clone(), clean.clone());
                        actions.push(LeftRailAction::RenameSession {
                            id: meta.id.clone(),
                            title: clean,
                        });
                    }
                    rail_state.renaming_id = None;
                } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                    rail_state.renaming_id = None;
                }
            });
        ui.add_space(2.0);
        return;
    }

    let title = rail_state.effective_title(meta);
    let rel_time = format_relative_time(meta.activity_ts_ms());
    let row_w = ui.available_width().max(110.0);
    let row_h = 33.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let accent = if show_archived {
        tp.semantic_warn
    } else {
        tp.accent_primary
    };

    // 背景与选中态（完全遵循当前主题色 token）
    if is_editorial {
        if is_selected {
            let fill = palette::mix_color(tp.surface_2, accent, 0.11, 232);
            ui.painter().rect_filled(rect, CornerRadius::same(3), fill);
            ui.painter().rect_filled(
                Rect::from_min_size(rect.left_top(), vec2(3.0, row_h)),
                CornerRadius::ZERO,
                accent,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(3),
                palette::with_alpha(tp.surface_2, 148),
            );
        }
    } else if cur_theme == ThemeId::ObsidianPrism {
        if is_selected || resp.hovered() {
            let fill = if is_selected {
                palette::mix_color(tp.surface_1, accent, 0.14, 218)
            } else {
                palette::mix_color(tp.surface_1, accent, 0.05, 138)
            };
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                None,
                Some(fill),
                Some(accent),
                if is_selected { Some(accent) } else { None },
                is_selected,
                None,
            );
            st.shape = soul_gfx::ClipShape::Chamfer45 {
                corners: [0.0, 5.0, 0.0, 0.0],
            };
            st.border_width = if is_selected { 0.85 } else { 0.0 };
            st.border_color = palette::with_alpha(accent, if is_selected { 128 } else { 0 });
            st.shadow_blur = 0.0;
            st.shadow_color = Color32::TRANSPARENT;
            st.blur_layer = BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface(ui.painter(), rect, &st);
        }
    } else if is_selected || resp.hovered() {
        let fill = if is_selected {
            palette::mix_color(tp.surface_2, accent, 0.18, 206)
        } else {
            palette::with_alpha(tp.surface_2, 118)
        };
        let mut st = SdfSurfaceStyle::from_theme(
            tp,
            Some(if tp.use_chamfer { 0.0 } else { 8.0 }),
            Some(fill),
            Some(accent),
            if is_selected { Some(accent) } else { None },
            is_selected,
            None,
        );
        st.border_width = if is_selected { 0.85 } else { 0.0 };
        st.border_color = palette::with_alpha(accent, if is_selected { 140 } else { 0 });
        st.shadow_blur = 0.0;
        st.shadow_color = Color32::TRANSPARENT;
        st.blur_layer = BlurSourceLayer::None;
        soul_gfx::paint_sdf_surface(ui.painter(), rect, &st);
    }

    // 左侧状态点（运行绿点 / 置顶色点 / 选中圆点 / 星标点）
    let cy = rect.center().y;
    let mut cursor_x = rect.left() + 9.0;
    if is_streaming_bg {
        let pulse = 0.5 + 0.5 * (elapsed * 4.5).sin();
        let dc = pos2(cursor_x + 3.0, cy);
        ui.painter().circle_filled(
            dc,
            4.8 + pulse * 1.4,
            palette::with_alpha(tp.semantic_ok, 75),
        );
        ui.painter().circle_filled(dc, 2.7, tp.semantic_ok);
        cursor_x += 12.0;
    } else if is_pinned {
        let dc = pos2(cursor_x + 2.5, cy);
        ui.painter().circle_filled(dc, 2.7, tp.accent_highlight);
        cursor_x += 10.0;
    } else if is_selected {
        let dc = pos2(cursor_x + 2.5, cy);
        ui.painter().circle_filled(dc, 2.5, accent);
        cursor_x += 10.0;
    } else if is_starred {
        let dc = pos2(cursor_x + 2.5, cy);
        ui.painter()
            .circle_filled(dc, 2.3, palette::with_alpha(tp.accent_highlight, 190));
        cursor_x += 10.0;
    }

    // 外部平台紧凑短标签（仅在外部抽屉/归档外部条目中渲染）
    if show_source_tag {
        if let Some(tag) = meta.resolved_source_tag() {
            let tag_font = FontId::monospace(type_scale::MICRO);
            let tag_galley = ui
                .painter()
                .layout_no_wrap(tag.to_string(), tag_font, tp.text_muted);
            let tag_w = (tag_galley.size().x + 8.0).ceil();
            let tag_rect = Rect::from_min_size(pos2(cursor_x, cy - 8.5), vec2(tag_w, 17.0));
            ui.painter().rect_filled(
                tag_rect,
                CornerRadius::same(4),
                palette::with_alpha(tp.surface_2, 190),
            );
            ui.painter().rect_stroke(
                tag_rect,
                CornerRadius::same(4),
                Stroke::new(0.7_f32, palette::with_alpha(tp.hairline, 160)),
                egui::StrokeKind::Inside,
            );
            ui.painter().galley(
                pos2(
                    tag_rect.center().x - tag_galley.size().x * 0.5,
                    tag_rect.center().y - tag_galley.size().y * 0.5,
                ),
                tag_galley,
                tp.text_muted,
            );
            cursor_x += tag_w + 5.0;
        }
    }

    // 右侧区域：非悬停显示相对时间，悬停显示三点菜单钮
    let menu_btn_rect = Rect::from_min_size(pos2(rect.right() - 25.0, cy - 10.0), vec2(20.0, 20.0));
    let menu_resp = ui.interact(
        menu_btn_rect,
        Id::new("sess_menu_btn").with(&meta.id),
        Sense::hover(),
    );
    let show_menu_dots = resp.hovered() || menu_resp.hovered();
    let time_font = FontId::monospace(type_scale::MICRO);
    let right_reserved = if show_menu_dots {
        28.0_f32
    } else if !rel_time.is_empty() {
        let tw = ui
            .painter()
            .layout_no_wrap(rel_time.clone(), time_font.clone(), tp.text_muted)
            .size()
            .x;
        (tw + 14.0).max(26.0)
    } else {
        12.0_f32
    };

    // 单行标题（按像素宽度精准截断，永不溢出）
    let title_max_w = (rect.right() - right_reserved - cursor_x).max(24.0);
    let title_font = if is_selected {
        FontId::new(type_scale::CAPTION, crate::theme::font_family_bold())
    } else {
        FontId::proportional(type_scale::CAPTION)
    };
    let title_clip = truncate_to_width(ui.painter(), &title, &title_font, title_max_w);
    ui.painter().text(
        pos2(cursor_x, cy),
        Align2::LEFT_CENTER,
        title_clip,
        title_font,
        if is_selected {
            tp.text_primary
        } else {
            tp.text_secondary
        },
    );

    if show_menu_dots {
        let dot_col = if menu_resp.hovered() {
            tp.text_primary
        } else {
            tp.text_muted
        };
        let cx = menu_btn_rect.center().x;
        for dx in [-4.0_f32, 0.0, 4.0] {
            ui.painter().circle_filled(pos2(cx + dx, cy), 1.3, dot_col);
        }
    } else if !rel_time.is_empty() {
        ui.painter().text(
            pos2(rect.right() - 8.0, cy),
            Align2::RIGHT_CENTER,
            &rel_time,
            time_font,
            if is_streaming_bg {
                tp.semantic_ok
            } else {
                palette::with_alpha(tp.text_muted, 200)
            },
        );
    }

    // 完整 Tooltip（悬停展示完整标题 + 来源 + ID）
    let src_desc = meta.resolved_source_tag().unwrap_or("AgentSoul 原生");
    let tip = if is_streaming_bg {
        format!("{title}\n来源: {src_desc} · 运行中\nID: {}", meta.id)
    } else if !rel_time.is_empty() {
        format!(
            "{title}\n来源: {src_desc} · 更新: {rel_time}\nID: {}",
            meta.id
        )
    } else {
        format!("{title}\n来源: {src_desc}\nID: {}", meta.id)
    };
    let resp = resp.on_hover_text(tip);

    let menu_hit = resp
        .interact_pointer_pos()
        .map(|p| menu_btn_rect.contains(p))
        .unwrap_or(false);

    if resp.secondary_clicked() {
        rail_state.menu_id = Some(meta.id.clone());
        rail_state.menu_pos = resp.interact_pointer_pos();
        rail_state.menu_skip_close_frame = true;
    } else if resp.clicked() && menu_hit {
        rail_state.menu_id = Some(meta.id.clone());
        rail_state.menu_pos = Some(pos2(menu_btn_rect.right() + 4.0, menu_btn_rect.top()));
        rail_state.menu_skip_close_frame = true;
    } else if resp.clicked() {
        if show_archived {
            actions.push(LeftRailAction::SelectArchivedSession(meta.clone()));
        } else {
            actions.push(LeftRailAction::SelectActiveSession(meta.id.clone()));
        }
    }
    ui.add_space(2.0);
}
