//! `workspace/left_rail.rs` —— 极简精致左栏会话树。
//!
//! 核心能力：
//! - 置顶 / 星标分组置顶展示 + 右键 / 三点菜单支持「置顶 / 星标 / 重命名 / 归档 / 恢复 / 彻底删除」；
//! - 内联重命名输入框（Enter 提交，Esc 取消），本地覆盖展示标题并保留服务端原 ID；
//! - 后台运行中会话点亮绿色呼吸脉冲灯（配合多会话 SSE 隔离状态，切走会话后台仍在安全推进）；
//! - 归档会话列表支持点击后**完整只读浏览**（不清空消息，顶部展示轻量只读横幅 + 一键恢复按钮）；
//! - 整个左栏纯净还给会话列表与检索，工作台导航统一归口顶栏 7 主域。

use crate::api::ApiHub;
use crate::chat_panel::{SessionRowAction, SessionSortMode};
use crate::models::SessionMeta;
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_kit::{
    action_pill_button, interactive_chip, mono_meta, paint_themed_control_surface, semantic_badge,
    ControlRole, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui,
};
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc, Mutex};

/// DSH 风格工作区目录项（持久化在 `<exe_dir>/data/workspaces.json`）。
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
}

fn workspaces_json_path() -> Option<std::path::PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("data").join("workspaces.json")))
}

pub fn open_native_folder_dialog() -> Option<String> {
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = '选择工作区文件夹'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { Write-Output $d.SelectedPath }";
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if chosen.is_empty() { None } else { Some(chosen) }
}

/// 左栏操作回传动作，由 `workspace/mod.rs` 统一调度状态。
#[derive(Debug, Clone)]
pub enum LeftRailAction {
    CreateSession,
    SelectActiveSession(String),
    SelectArchivedSession(SessionMeta),
    SwitchArchiveMode(bool),
    SessionRowCmd { id: String, action: SessionRowAction },
    #[allow(dead_code)]
    OpenHubTarget(String),
}

/// 左栏额外分组与重命名 UI 状态。
#[derive(Debug, Default, Clone)]
pub struct LeftRailUiState {
    pub pinned_ids: HashSet<String>,
    pub starred_ids: HashSet<String>,
    pub custom_titles: HashMap<String, String>,
    pub renaming_id: Option<String>,
    pub rename_draft: String,
    pub menu_id: Option<String>,
    pub menu_pos: Option<Pos2>,
    /// ★ FIX2(sess-menu-close)：菜单打开的那一帧不要判「点在外面」。
    /// 因为打开菜单的点击事件就发生在这一帧，pointer.any_click() 必然为 true，
    /// 而菜单是这一帧才创建的、指针又在三点按钮上（不在菜单矩形内），
    /// 两个条件合起来会把菜单当帧关掉 —— 表现就是「闪一下就消失」。
    /// 这里用一次性标记跳过那一帧的关闭判定。
    pub menu_skip_close_frame: bool,
    // ── DSH 风格工作区树状态 ──
    pub ws_loaded: bool,
    pub workspaces: Vec<WorkspaceFolder>,
    pub session_workspace: HashMap<String, String>,
    pub temp_confirmed_sessions: HashSet<String>,
    pub active_workspace_id: Option<String>,
    pub temp_expanded: bool,
    pub temp_show_all: bool,
    pub show_search_bar: bool,
    pub show_sort_bar: bool,
    pub pending_assign_ws: Option<(String, HashSet<String>)>,
    pub draft_workspace_choice: Option<Option<String>>,
    pub pending_draft_ws: Option<Option<String>>,
    pub ws_pick_rx: Option<Arc<Mutex<mpsc::Receiver<Option<String>>>>>,
    pub ws_gate_notice: Option<String>,
}

impl LeftRailUiState {
    pub fn ensure_workspaces_loaded(&mut self) {
        if self.ws_loaded {
            return;
        }
        self.ws_loaded = true;
        self.temp_expanded = true;
        if let Some(p) = workspaces_json_path() {
            if let Ok(raw) = std::fs::read_to_string(&p) {
                if let Ok(data) = serde_json::from_str::<PersistedWorkspaces>(&raw) {
                    self.workspaces = data.workspaces;
                    self.session_workspace = data.session_workspace;
                    self.active_workspace_id = data.active_workspace_id;
                }
            }
        }
    }

    pub fn save_workspaces(&self) {
        if let Some(p) = workspaces_json_path() {
            if let Some(parent) = p.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let payload = PersistedWorkspaces {
                workspaces: self.workspaces.clone(),
                session_workspace: self.session_workspace.clone(),
                active_workspace_id: self.active_workspace_id.clone(),
            };
            if let Ok(s) = serde_json::to_string_pretty(&payload) {
                let _ = std::fs::write(p, s);
            }
        }
    }

    pub fn trigger_folder_picker(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.ws_pick_rx = Some(Arc::new(Mutex::new(rx)));
        std::thread::spawn(move || {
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
            w.path.as_deref().map(|p| p.eq_ignore_ascii_case(&trimmed)).unwrap_or(false)
                || w.name.eq_ignore_ascii_case(&name)
        }) {
            existing.expanded = true;
            let id = existing.id.clone();
            self.active_workspace_id = Some(id.clone());
            self.save_workspaces();
            return Some(id);
        }
        let id = format!(
            "ws-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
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
        self.save_workspaces();
        Some(id)
    }

    pub fn session_has_workspace_choice(&self, sid: &str) -> bool {
        self.session_workspace.contains_key(sid) || self.temp_confirmed_sessions.contains(sid)
    }
    pub fn effective_title(&self, meta: &SessionMeta) -> String {
        if let Some(custom) = self.custom_titles.get(&meta.id) {
            if !custom.trim().is_empty() {
                return custom.clone();
            }
        }
        if let Some(t) = meta.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return t.to_string();
        }
        format!("会话 {}", short_session_id(&meta.id))
    }

    pub fn toggle_pin(&mut self, id: &str) {
        if !self.pinned_ids.remove(id) {
            self.pinned_ids.insert(id.to_string());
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

/// 渲染左栏会话树。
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

    // 消费后台文件夹选择框结果
    if let Some(rx_arc) = rail_state.ws_pick_rx.clone() {
        if let Ok(guard) = rx_arc.lock() {
            if let Ok(picked) = guard.try_recv() {
                drop(guard);
                rail_state.ws_pick_rx = None;
                if let Some(p) = picked {
                    if let Some(new_wid) = rail_state.add_workspace_from_path(p) {
                        if let Some(sid) = selected_session_id {
                            rail_state.session_workspace.insert(sid.to_string(), new_wid.clone());
                            rail_state.ws_gate_notice = None;
                            rail_state.save_workspaces();
                        } else {
                            rail_state.draft_workspace_choice = Some(Some(new_wid));
                        }
                    }
                }
            }
        }
    }

    // 新建会话后自动归入当时选中的工作区（若从具体工作区 + 新建）
    if let Some((target_ws, prev_ids)) = rail_state.pending_assign_ws.clone() {
        let mut found_new = false;
        for s in sessions {
            if !prev_ids.contains(&s.id) {
                rail_state.session_workspace.insert(s.id.clone(), target_ws.clone());
                found_new = true;
            }
        }
        if found_new {
            rail_state.pending_assign_ws = None;
            rail_state.save_workspaces();
        }
    }

    // 1. 顶部新建会话（七曜专属主题变形 CTA：01 45°斜切翡翠框 / 02 液态玻璃 / 03 宣纸青瓷方钮）+ 归档 + 刷新
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let new_lbl = if create_busy { "创建中..." } else { "+ 新会话" };
        let new_font = FontId::new(type_scale::CAPTION, crate::theme::font_family_bold());
        let new_fg = if cur_theme == ThemeId::ObsidianPrism || is_editorial {
            tp.accent_primary
        } else {
            tp.text_primary
        };
        let galley = ui
            .painter()
            .layout_no_wrap(new_lbl.to_string(), new_font, new_fg);
        let btn_w = (galley.size().x + 22.0).max(86.0).ceil();
        let (btn_rect, btn_resp) = ui.allocate_exact_size(vec2(btn_w, 28.0), Sense::click());
        if btn_resp.hovered() && !create_busy {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(btn_rect) {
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
            let tpos = pos2(
                btn_rect.center().x - galley.size().x * 0.5,
                btn_rect.center().y - galley.size().y * 0.5 - 0.5,
            );
            ui.painter().galley(tpos, galley, new_fg);
        }
        if btn_resp.clicked() && !create_busy {
            actions.push(LeftRailAction::CreateSession);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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

            let arch_lbl = if show_archived { "活跃" } else { "归档" };
            if interactive_chip(ui, &tp, arch_lbl, show_archived, tp.semantic_warn)
                .on_hover_text(if show_archived {
                    "返回活跃会话列表"
                } else {
                    "查看已归档会话（支持完整只读浏览与一键恢复）"
                })
                .clicked()
            {
                actions.push(LeftRailAction::SwitchArchiveMode(!show_archived));
            }
        });
    });
    ui.add_space(7.0);

    // 2. DSH 风格「工作区」标题栏 + 右侧 3 个暗色融合小按钮（搜索 / 排序筛选 / 添加工作区目录）
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("工作区")
                .size(type_scale::CAPTION)
                .color(tp.text_muted),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let icon_btn = |lbl: &str, col: Color32, active: bool| {
                egui::Button::new(RichText::new(lbl).size(12.0).color(col))
                    .fill(if active { palette::with_alpha(tp.accent_primary, 36) } else { palette::with_alpha(tp.surface_2, 180) })
                    .stroke(Stroke::new(1.0_f32, if active { tp.accent_primary } else { tp.hairline }))
                    .corner_radius(CornerRadius::same(5))
                    .min_size(vec2(22.0, 20.0))
            };
            if ui
                .add(icon_btn("+", tp.accent_primary, false))
                .on_hover_text("添加本地文件夹作为工作区")
                .clicked()
            {
                rail_state.trigger_folder_picker();
            }
            if ui
                .add(icon_btn(
                    "≡",
                    if rail_state.show_sort_bar { tp.accent_primary } else { tp.text_secondary },
                    rail_state.show_sort_bar,
                ))
                .on_hover_text("展开/收起排序与筛选")
                .clicked()
            {
                rail_state.show_sort_bar = !rail_state.show_sort_bar;
            }
            let search_on = rail_state.show_search_bar || !session_filter.is_empty();
            if ui
                .add(icon_btn(
                    "查",
                    if search_on { tp.accent_primary } else { tp.text_secondary },
                    search_on,
                ))
                .on_hover_text("展开/收起会话搜索")
                .clicked()
            {
                rail_state.show_search_bar = !rail_state.show_search_bar;
            }
        });
    });
    ui.add_space(4.0);

    // 2b. 可折叠主题化搜索过滤框
    if rail_state.show_search_bar || !session_filter.is_empty() {
        let search_slot = ui.painter().add(Shape::Noop);
        let search_inner = Frame::NONE
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.add_sized(
                    vec2((ui.available_width() - 2.0).max(110.0), 20.0),
                    TextEdit::singleline(session_filter)
                        .hint_text("检索会话标题或 ID...")
                        .frame(false),
                );
            });
        let mut search_st = SdfSurfaceStyle::from_theme(
            &tp,
            Some(if tp.use_chamfer { 0.0 } else if is_editorial { 4.0 } else { 10.0 }),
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

    // 3. 可折叠排序芯片（活跃态）
    if !show_archived {
        if rail_state.show_sort_bar {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for mode in SessionSortMode::ALL {
                    let active = *session_sort == mode;
                    if interactive_chip(ui, &tp, mode.label_zh(), active, tp.accent_secondary).clicked()
                    {
                        *session_sort = mode;
                    }
                }
            });
            ui.add_space(6.0);
        }
    } else {
        ui.horizontal(|ui| {
            semantic_badge(
                ui,
                &tp,
                &format!("归档箱 · {} 条", archived_sessions.len()),
                tp.semantic_warn,
            );
        });
        ui.add_space(6.0);
    }

    if let Some(err) = sessions_error {
        ui.label(
            RichText::new(format!("加载异常: {err}"))
                .size(type_scale::MICRO)
                .color(tp.semantic_err),
        );
        ui.add_space(4.0);
    }

    // 4. 会话列表（全高释放给会话浏览）
    let list_h = ui.available_height().max(120.0);
    let source_list: &[SessionMeta] = if show_archived {
        archived_sessions
    } else {
        sessions
    };
    let q = session_filter.trim().to_lowercase();
    let mut visible: Vec<&SessionMeta> = source_list
        .iter()
        .filter(|s| {
            if !show_archived && *session_sort == SessionSortMode::V4Only {
                let is_v4 = s.id.starts_with("as-")
                    || s.persona
                        .as_ref()
                        .is_some_and(|p| !p.is_null() && p.as_str().map(|t| !t.is_empty()).unwrap_or(true));
                if !is_v4 {
                    return false;
                }
            }
            if q.is_empty() {
                return true;
            }
            let title = rail_state.effective_title(s).to_lowercase();
            title.contains(&q) || s.id.to_lowercase().contains(&q)
        })
        .collect();

    // 排序：置顶 > 星标 > 选定排序策略
    visible.sort_by(|a, b| {
        let pa = rail_state.pinned_ids.contains(&a.id);
        let pb = rail_state.pinned_ids.contains(&b.id);
        if pa != pb {
            return pb.cmp(&pa);
        }
        let sa = rail_state.starred_ids.contains(&a.id);
        let sb = rail_state.starred_ids.contains(&b.id);
        if sa != sb {
            return sb.cmp(&sa);
        }
        match *session_sort {
            SessionSortMode::ByTitle => rail_state
                .effective_title(a)
                .cmp(&rail_state.effective_title(b)),
            SessionSortMode::ByTime | SessionSortMode::V4Only => {
                let ta = a.mtime.unwrap_or(0.0);
                let tb = b.mtime.unwrap_or(0.0);
                tb.partial_cmp(&ta).unwrap_or(std::cmp::Ordering::Equal)
            }
        }
    });

    ScrollArea::vertical()
        .id_salt("workspace_left_rail_scroll")
        .max_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if sessions_loading && visible.is_empty() {
                ui.label(
                    RichText::new("正在载入会话列表...")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
                return;
            }
            if visible.is_empty() {
                ui.label(
                    RichText::new(if show_archived {
                        "归档箱暂无匹配会话"
                    } else {
                        "暂无匹配会话，点击「+ 新会话」开启对话"
                    })
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
                );
                return;
            }

            let mut pinned_header_shown = false;
            let mut normal_header_shown = false;

            enum RailItem<'a> {
                WsHeader(usize),
                TempHeader(usize),
                Session(&'a SessionMeta),
                ExpandMore {
                    ws_idx: Option<usize>,
                    remaining: usize,
                    expanded_all: bool,
                },
            }

            let mut render_items: Vec<RailItem<'_>> = Vec::new();
            if show_archived {
                for m in &visible {
                    render_items.push(RailItem::Session(*m));
                }
            } else {
                let valid_ws_ids: HashSet<&str> =
                    rail_state.workspaces.iter().map(|w| w.id.as_str()).collect();
                for (w_idx, ws) in rail_state.workspaces.iter().enumerate() {
                    render_items.push(RailItem::WsHeader(w_idx));
                    let ws_sessions: Vec<&SessionMeta> = visible
                        .iter()
                        .copied()
                        .filter(|s| rail_state.session_workspace.get(&s.id).map(|x| x.as_str()) == Some(ws.id.as_str()))
                        .collect();
                    if ws.expanded || !q.is_empty() {
                        let limit = if ws.show_all || !q.is_empty() { ws_sessions.len() } else { 5.min(ws_sessions.len()) };
                        for m in ws_sessions.iter().take(limit) {
                            render_items.push(RailItem::Session(*m));
                        }
                        if q.is_empty() && ws_sessions.len() > 5 {
                            render_items.push(RailItem::ExpandMore {
                                ws_idx: Some(w_idx),
                                remaining: ws_sessions.len() - 5,
                                expanded_all: ws.show_all,
                            });
                        }
                    }
                }
                let temp_sessions: Vec<&SessionMeta> = visible
                    .iter()
                    .copied()
                    .filter(|s| {
                        rail_state
                            .session_workspace
                            .get(&s.id)
                            .map(|x| !valid_ws_ids.contains(x.as_str()))
                            .unwrap_or(true)
                    })
                    .collect();
                render_items.push(RailItem::TempHeader(temp_sessions.len()));
                if rail_state.temp_expanded || !q.is_empty() {
                    let limit = if rail_state.temp_show_all || !q.is_empty() { temp_sessions.len() } else { 5.min(temp_sessions.len()) };
                    for m in temp_sessions.iter().take(limit) {
                        render_items.push(RailItem::Session(*m));
                    }
                    if q.is_empty() && temp_sessions.len() > 5 {
                        render_items.push(RailItem::ExpandMore {
                            ws_idx: None,
                            remaining: temp_sessions.len() - 5,
                            expanded_all: rail_state.temp_show_all,
                        });
                    }
                }
            }

            let mut ws_remove_idx: Option<usize> = None;
            let mut ws_dirty = false;

            for item in render_items {
                let meta = match item {
                    RailItem::WsHeader(w_idx) => {
                        let ws = &rail_state.workspaces[w_idx];
                        let is_active_ws = rail_state.active_workspace_id.as_deref() == Some(ws.id.as_str());
                        let ws_id_clone = ws.id.clone();
                        let ws_name = ws.name.clone();
                        let ws_path_tip = ws.path.clone().unwrap_or_default();
                        let ws_expanded = ws.expanded;
                        ui.horizontal(|ui| {
                            let icon_col = if is_active_ws { tp.accent_primary } else { tp.text_muted };
                            let arrow = if ws_expanded { "v" } else { ">" };
                            let label_resp = ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("{arrow}  {ws_name}"))
                                            .size(type_scale::CAPTION)
                                            .color(if is_active_ws { tp.accent_primary } else { tp.text_primary }),
                                    )
                                    .frame(false),
                                )
                                .on_hover_text(if ws_path_tip.is_empty() {
                                    "点击展开/折叠工作区".to_string()
                                } else {
                                    format!("工作区路径：{ws_path_tip}\n点击展开/折叠")
                                });
                            if label_resp.clicked() {
                                rail_state.workspaces[w_idx].expanded = !ws_expanded;
                                rail_state.active_workspace_id = Some(ws_id_clone.clone());
                                ws_dirty = true;
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add(egui::Button::new(RichText::new("×").size(11.5).color(tp.text_muted)).frame(false))
                                    .on_hover_text("移除该工作区（会话将移回临时会话）")
                                    .clicked()
                                {
                                    ws_remove_idx = Some(w_idx);
                                }
                                if ui
                                    .add(egui::Button::new(RichText::new("+").size(12.0).color(icon_col)).frame(false))
                                    .on_hover_text(format!("在「{ws_name}」下新建会话"))
                                    .clicked()
                                    && !create_busy
                                {
                                    rail_state.active_workspace_id = Some(ws_id_clone.clone());
                                    rail_state.workspaces[w_idx].expanded = true;
                                    rail_state.pending_draft_ws = Some(Some(ws_id_clone));
                                    actions.push(LeftRailAction::CreateSession);
                                    ws_dirty = true;
                                }
                            });
                        });
                        ui.add_space(2.0);
                        continue;
                    }
                    RailItem::TempHeader(cnt) => {
                        ui.add_space(4.0);
                        let arrow = if rail_state.temp_expanded { "v" } else { ">" };
                        let is_temp_active = rail_state.active_workspace_id.is_none();
                        let resp = ui.add(
                            egui::Button::new(
                                RichText::new(format!("{arrow}  临时会话 ({cnt})"))
                                    .size(type_scale::CAPTION)
                                    .color(if is_temp_active { tp.accent_primary } else { tp.text_secondary }),
                            )
                            .frame(false),
                        );
                        if resp.clicked() {
                            rail_state.temp_expanded = !rail_state.temp_expanded;
                            rail_state.active_workspace_id = None;
                            ws_dirty = true;
                        }
                        ui.add_space(2.0);
                        continue;
                    }
                    RailItem::ExpandMore { ws_idx, remaining, expanded_all } => {
                        let txt = if expanded_all {
                            "收起会话列表".to_string()
                        } else {
                            format!("展开其余 {remaining} 个会话")
                        };
                        let btn = egui::Button::new(
                            RichText::new(txt).size(type_scale::MICRO).color(tp.text_secondary),
                        )
                        .fill(palette::with_alpha(tp.surface_2, 175))
                        .corner_radius(CornerRadius::same(8));
                        if ui.add_sized(vec2((ui.available_width() - 6.0).max(100.0), 22.0), btn).clicked() {
                            if let Some(idx) = ws_idx {
                                rail_state.workspaces[idx].show_all = !expanded_all;
                            } else {
                                rail_state.temp_show_all = !expanded_all;
                            }
                            ws_dirty = true;
                        }
                        ui.add_space(4.0);
                        continue;
                    }
                    RailItem::Session(m) => m,
                };
                let is_pinned = rail_state.pinned_ids.contains(&meta.id);
                let is_starred = rail_state.starred_ids.contains(&meta.id);
                let is_streaming_bg = streaming_session_ids.contains(&meta.id);
                let is_selected = if show_archived {
                    viewing_archived_id == Some(meta.id.as_str())
                } else {
                    selected_session_id == Some(meta.id.as_str())
                };

                if !show_archived {
                    if is_pinned && !pinned_header_shown {
                        pinned_header_shown = true;
                        ui.label(mono_meta("置顶会话", type_scale::MICRO, tp.accent_highlight));
                        ui.add_space(2.0);
                    } else if !is_pinned && pinned_header_shown && !normal_header_shown {
                        normal_header_shown = true;
                        ui.add_space(4.0);
                        ui.label(mono_meta("最近会话", type_scale::MICRO, tp.text_muted));
                        ui.add_space(2.0);
                    }
                }

                // 若当前行正处于内联重命名模式
                if rail_state.renaming_id.as_deref() == Some(meta.id.as_str()) {
                    Frame::NONE
                        .fill(tp.surface_2)
                        .stroke(Stroke::new(1.0_f32, tp.accent_primary))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            let te = ui.add(
                                TextEdit::singleline(&mut rail_state.rename_draft)
                                    .desired_width(ui.available_width()),
                            );
                            if te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                let clean = rail_state.rename_draft.trim().to_string();
                                if !clean.is_empty() {
                                    rail_state.custom_titles.insert(meta.id.clone(), clean);
                                }
                                rail_state.renaming_id = None;
                            } else if ui.input(|i| i.key_pressed(Key::Escape)) {
                                rail_state.renaming_id = None;
                            }
                        });
                    ui.add_space(3.0);
                    continue;
                }

                let title = rail_state.effective_title(meta);
                let row_w = ui.available_width().max(120.0);
                let row_h = 44.0_f32;
                let (rect, resp) = ui.allocate_exact_size(vec2(row_w, row_h), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }

                let accent = if show_archived {
                    tp.semantic_warn
                } else {
                    tp.accent_primary
                };

                if is_editorial {
                    // 03 天青 / 08 白昼温室：无厚圆角外框，选中态淡淡宣纸青瓷底 + 左侧 3px 青瓷竖条 + 右侧矢量青瓷书签
                    if is_selected {
                        let fill = palette::mix_color(tp.surface_2, accent, 0.11, 232);
                        ui.painter().rect_filled(rect, CornerRadius::same(2), fill);
                        ui.painter().rect_filled(
                            Rect::from_min_size(rect.left_top(), vec2(3.0, row_h)),
                            CornerRadius::ZERO,
                            accent,
                        );
                    } else if resp.hovered() {
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(2),
                            palette::with_alpha(tp.surface_2, 148),
                        );
                    }
                    // 行底 0.6px 乌丝细墨分隔线
                    ui.painter().line_segment(
                        [
                            pos2(rect.left() + 6.0, rect.bottom() + 1.5),
                            pos2(rect.right() - 6.0, rect.bottom() + 1.5),
                        ],
                        Stroke::new(0.6_f32, palette::with_alpha(tp.hairline, 130)),
                    );
                } else if cur_theme == ThemeId::ObsidianPrism {
                    // 01 玄曜棱镜：通透斜切碳青选中行 + 左侧 3px 翡翠竖柱
                    if is_selected || resp.hovered() {
                        let fill = if is_selected {
                            palette::mix_color(tp.surface_1, accent, 0.14, 218)
                        } else {
                            palette::mix_color(tp.surface_1, accent, 0.05, 138)
                        };
                        let mut st = SdfSurfaceStyle::from_theme(
                            &tp,
                            None,
                            Some(fill),
                            Some(accent),
                            if is_selected { Some(accent) } else { None },
                            is_selected,
                            None,
                        );
                        st.shape = soul_gfx::ClipShape::Chamfer45 {
                            corners: [0.0, 6.0, 0.0, 0.0],
                        };
                        st.border_width = if is_selected { 0.85 } else { 0.0 };
                        st.border_color =
                            palette::with_alpha(accent, if is_selected { 128 } else { 0 });
                        st.shadow_blur = 0.0;
                        st.shadow_color = Color32::TRANSPARENT;
                        st.blur_layer = BlurSourceLayer::None;
                        soul_gfx::paint_sdf_surface(ui.painter(), rect, &st);
                    }
                } else {
                    // 02 星穹液璃 / 04 深海鲸歌 / 09 星象仪轨 / 10 暖暮书斋：SDF 玻璃选中行 + 左侧发光竖柱
                    if is_selected || resp.hovered() {
                        let fill = if is_selected {
                            palette::mix_color(tp.surface_2, accent, 0.18, 206)
                        } else {
                            palette::with_alpha(tp.surface_2, 118)
                        };
                        let mut st = SdfSurfaceStyle::from_theme(
                            &tp,
                            Some(if tp.use_chamfer { 0.0 } else { 10.0 }),
                            Some(fill),
                            Some(accent),
                            if is_selected { Some(accent) } else { None },
                            is_selected,
                            None,
                        );
                        st.border_width = if is_selected { 0.9 } else { 0.0 };
                        st.border_color =
                            palette::with_alpha(accent, if is_selected { 148 } else { 0 });
                        st.shadow_blur = 0.0;
                        st.shadow_color = Color32::TRANSPARENT;
                        st.blur_layer = BlurSourceLayer::None;
                        soul_gfx::paint_sdf_surface(ui.painter(), rect, &st);
                    }
                }

                // 后台运行会话绿色呼吸脉冲灯 / 01 选中翡翠圆点 / 星标小点
                let mut text_x = rect.left() + 12.0;
                if is_streaming_bg {
                    let pulse = 0.5 + 0.5 * (elapsed * 4.5).sin();
                    let dc = pos2(rect.left() + 14.0, rect.top() + 15.0);
                    ui.painter().circle_filled(
                        dc,
                        5.2 + pulse * 1.8,
                        palette::with_alpha(tp.semantic_ok, 75),
                    );
                    ui.painter().circle_filled(dc, 3.0, tp.semantic_ok);
                    text_x += 12.0;
                } else if cur_theme == ThemeId::ObsidianPrism && is_selected {
                    let dc = pos2(rect.left() + 14.0, rect.top() + 15.0);
                    ui.painter()
                        .circle_filled(dc, 4.6, palette::with_alpha(accent, 60));
                    ui.painter().circle_filled(dc, 2.7, accent);
                    text_x += 11.0;
                } else if is_starred {
                    let dc = pos2(rect.left() + 14.0, rect.top() + 15.0);
                    ui.painter().circle_filled(dc, 3.0, tp.accent_highlight);
                    text_x += 10.0;
                }

                // 标题与副行信息
                let menu_btn_rect = Rect::from_min_size(
                    pos2(rect.right() - 26.0, rect.top() + 12.0),
                    vec2(20.0, 20.0),
                );
                let title_clip: String = title.chars().take(18).collect();
                let title_font = if is_selected {
                    FontId::new(type_scale::CAPTION, crate::theme::font_family_bold())
                } else {
                    FontId::proportional(type_scale::CAPTION)
                };
                ui.painter().text(
                    pos2(text_x, rect.top() + 15.0),
                    Align2::LEFT_CENTER,
                    title_clip,
                    title_font,
                    if is_selected {
                        tp.text_primary
                    } else {
                        tp.text_secondary
                    },
                );

                let mut meta_parts = Vec::new();
                if let Some(f) = meta.frames {
                    meta_parts.push(format!("{f} 帧"));
                }
                if is_streaming_bg {
                    meta_parts.push("生成中".to_string());
                } else if is_pinned {
                    meta_parts.push("已置顶".to_string());
                } else if show_archived {
                    meta_parts.push("只读归档".to_string());
                } else {
                    meta_parts.push(short_session_id(&meta.id));
                }
                ui.painter().text(
                    pos2(text_x, rect.top() + 31.5),
                    Align2::LEFT_CENTER,
                    meta_parts.join(" · "),
                    FontId::monospace(type_scale::MICRO),
                    if is_streaming_bg {
                        tp.semantic_ok
                    } else {
                        tp.text_muted
                    },
                );

                // 右侧交互标记：
                // - 悬停时显现三点操作菜单；
                // - 03/08 选中非悬停态绘制精致矢量青瓷小书签；
                // - 01 选中非悬停态绘制细锐翡翠右尖角 `>`。
                // ★ FIX(sess-menu)：原先这里是 Sense::click()，与上面对整行的
                //   allocate_exact_size(..., Sense::click()) 形成两个重叠的点击区，
                //   egui 的 hit-test 互相吃掉，点三点既不开菜单也不选中会话。
                //   改成 Sense::hover() 只用于探悬停（画三点 / 换指针），
                //   真正的点击判定交给整行 resp + 坐标（见 FIX(sess-menu-click)）。
                let menu_resp = ui.interact(
                    menu_btn_rect,
                    Id::new("sess_menu_btn").with(&meta.id),
                    Sense::hover(),
                );
                if resp.hovered() || menu_resp.hovered() {
                    let dot_col = if menu_resp.hovered() {
                        tp.text_primary
                    } else {
                        tp.text_muted
                    };
                    let cy = menu_btn_rect.center().y;
                    let cx = menu_btn_rect.center().x;
                    for dx in [-4.0_f32, 0.0, 4.0] {
                        ui.painter().circle_filled(pos2(cx + dx, cy), 1.3, dot_col);
                    }
                } else if is_selected && is_editorial {
                    // 矢量青瓷小书签（左右两片对称凸四边形精准拼出燕尾缺口）
                    let bc = menu_btn_rect.center();
                    let bw = 4.4_f32;
                    let bh = 6.8_f32;
                    let tl = pos2(bc.x - bw, bc.y - bh);
                    let tm = pos2(bc.x, bc.y - bh);
                    let tr = pos2(bc.x + bw, bc.y - bh);
                    let bl = pos2(bc.x - bw, bc.y + bh);
                    let br = pos2(bc.x + bw, bc.y + bh);
                    let notch = pos2(bc.x, bc.y + bh - 3.6);
                    ui.painter().add(Shape::convex_polygon(
                        vec![tl, tm, notch, bl],
                        accent,
                        Stroke::NONE,
                    ));
                    ui.painter().add(Shape::convex_polygon(
                        vec![tm, tr, br, notch],
                        accent,
                        Stroke::NONE,
                    ));
                } else if is_selected && cur_theme == ThemeId::ObsidianPrism {
                    let bc = menu_btn_rect.center();
                    ui.painter().add(Shape::line(
                        vec![
                            pos2(bc.x - 2.2, bc.y - 4.0),
                            pos2(bc.x + 2.2, bc.y),
                            pos2(bc.x - 2.2, bc.y + 4.0),
                        ],
                        Stroke::new(1.5_f32, accent),
                    ));
                }
                // ★ FIX(sess-menu-click)：用整行 resp 的指针坐标判断点在哪，
                //   取代依赖 menu_resp.clicked() 的写法（那个响应拿不到点击）。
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
                ui.add_space(3.0);
            }
            if let Some(ridx) = ws_remove_idx {
                let removed = rail_state.workspaces.remove(ridx);
                if rail_state.active_workspace_id.as_deref() == Some(removed.id.as_str()) {
                    rail_state.active_workspace_id = None;
                }
                rail_state.session_workspace.retain(|_, v| v != &removed.id);
                ws_dirty = true;
            }
            if ws_dirty {
                rail_state.save_workspaces();
            }
        });

    // 5. 会话行上下文弹出菜单（置顶 / 星标 / 重命名 / 归档 / 恢复 / 彻底删除）
    if let (Some(mid), Some(mpos)) = (rail_state.menu_id.clone(), rail_state.menu_pos) {
        let mut close_menu = false;
        let screen = ui.ctx().screen_rect();
        let clamped_pos = pos2(
            mpos.x.min(screen.right() - 156.0).max(8.0),
            mpos.y.min(screen.bottom() - 180.0).max(8.0),
        );
        let area_resp = egui::Area::new(Id::new("workspace_session_ctx_menu"))
            .order(Order::Tooltip)
            .fixed_pos(clamped_pos)
            .show(ui.ctx(), |ui| {
                let menu_slot = ui.painter().add(Shape::Noop);
                let menu_inner = Frame::NONE.inner_margin(Margin::same(6)).show(ui, |ui| {
                    ui.set_width(138.0);
                    let is_p = rail_state.pinned_ids.contains(&mid);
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
                        if menu_btn(if is_p { "取消置顶" } else { "置顶会话" }, tp.text_primary) {
                            rail_state.toggle_pin(&mid);
                            close_menu = true;
                        }
                        if menu_btn(if is_s { "取消星标" } else { "加入星标" }, tp.accent_highlight)
                        {
                            rail_state.toggle_star(&mid);
                            close_menu = true;
                        }
                        if menu_btn("重命名", tp.accent_secondary) {
                            let cur = sessions
                                .iter()
                                .find(|s| s.id == mid)
                                .map(|s| rail_state.effective_title(s))
                                .unwrap_or_default();
                            rail_state.renaming_id = Some(mid.clone());
                            rail_state.rename_draft = cur;
                            close_menu = true;
                        }
                        if !rail_state.workspaces.is_empty() {
                            let ws_list: Vec<(String, String)> = rail_state
                                .workspaces
                                .iter()
                                .map(|w| (w.id.clone(), w.name.clone()))
                                .collect();
                            for (wid, wname) in ws_list {
                                if menu_btn(&format!("归入: {wname}"), tp.accent_primary) {
                                    rail_state.session_workspace.insert(mid.clone(), wid);
                                    rail_state.save_workspaces();
                                    close_menu = true;
                                }
                            }
                            if rail_state.session_workspace.contains_key(&mid) {
                                if menu_btn("移回临时会话", tp.text_secondary) {
                                    rail_state.session_workspace.remove(&mid);
                                    rail_state.save_workspaces();
                                    close_menu = true;
                                }
                            }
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

        // ★ FIX2(sess-menu-close)：打开菜单的那一帧跳过关闭判定（见 struct 里的说明）。
        let skip_this_frame = rail_state.menu_skip_close_frame;
        if skip_this_frame {
            rail_state.menu_skip_close_frame = false;
        }
        // 真正「点在外面」= 有按下 + 指针不在菜单矩形内。
        // 不用 clicked_elsewhere()：它对本帧新建的 area 语义不够稳
        // （菜单在三点右侧 4px，指针在三点上时 contains_pointer() 为 false，
        //  打开那一帧仍会被判成点在外面）。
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
