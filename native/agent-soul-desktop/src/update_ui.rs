//! AgentSoul v2.5 无痛检测更新模块（非强制 + 启动仅提醒一次 + 双模式应用 + 底栏胶囊）。
//!
//! 设计约束：
//! - 严禁强制阻断用户：任何弹窗均可一键「暂不更新」或「跳过此版本」；
//! - 本次进程生命周期内最多自动弹出一次更新提醒（`update_prompt_shown_this_launch`）；
//! - 全量使用 `theme::active_palette()` 语义 Token 渲染，适配 8 套暗/浅主题，零硬编码颜色；
//! - 所有网络交互均经由 `ApiHub` 走本地 Core HTTP 接口，零新增 Rust TLS crate。

use crate::config::APP_VERSION;
use crate::models::{UpdateApplyResponse, UpdateCheckResponse, UpdateDownloadStatus};
use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, palette};
use crate::ui_kit::{action_pill_button, bold_text, paint_icon, paint_radial_glow, IconKind};
use egui::{
    pos2, vec2, Align, Align2, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Modifiers, Order, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::time::{Duration, Instant};

/// 启动完成约 5 秒后异步静默检测一次更新。
pub const AUTO_CHECK_DELAY: Duration = Duration::from_secs(5);

/// 下载/校验进行中时的状态轮询间隔。
pub const DOWNLOAD_POLL_INTERVAL: Duration = Duration::from_millis(400);

/// 将旧版 Core 缺失 `/api/update/check` 路由的生硬 404 错误翻译为友好中文升级引导。
pub fn friendly_update_check_error(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.contains("没有这个路由") || lower.contains("404") || lower.contains("not found")
    {
        format!(
            "当前后台 Core 版本偏旧，暂未内置更新接口；请点击顶部「重启 Core」同步至最新 v{APP_VERSION} 后重试。"
        )
    } else if trimmed.is_empty() {
        "更新服务暂不可用".to_string()
    } else {
        trimmed.to_string()
    }
}

/// 供 `main.rs` 消费的更新交互动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateUiAction {
    CheckNow { force: bool },
    StartDownload { version: String, asset_kind: String },
    PollDownloadStatus,
    ApplyUpdate { mode: String, version: String },
    SkipVersion(String),
    OpenExternalUrl(String),
    Toast { text: String, ok: bool },
    ExitDesktopForUpdate,
}

/// 底栏版本/更新胶囊点击回执。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdatePillClick {
    OpenModal,
    TriggerForceCheck,
}

#[derive(Debug, Clone)]
pub struct UpdateUiState {
    pub launch_at: Instant,
    pub auto_check_dispatched: bool,
    pub update_prompt_shown_this_launch: bool,
    pub skipped_update_version: Option<String>,
    pub checking: bool,
    pub check_error: Option<String>,
    pub last_check: Option<UpdateCheckResponse>,
    pub download_status: Option<UpdateDownloadStatus>,
    pub pending_apply_mode: Option<String>,
    pub applying: bool,
    pub apply_error: Option<String>,
    pub modal_open: bool,
    pub last_download_poll: Instant,
}

impl UpdateUiState {
    pub fn new(skipped_update_version: Option<String>) -> Self {
        Self {
            launch_at: Instant::now(),
            auto_check_dispatched: false,
            update_prompt_shown_this_launch: false,
            skipped_update_version,
            checking: false,
            check_error: None,
            last_check: None,
            download_status: None,
            pending_apply_mode: None,
            applying: false,
            apply_error: None,
            modal_open: false,
            last_download_poll: Instant::now() - DOWNLOAD_POLL_INTERVAL,
        }
    }

    /// 每帧心跳：驱动启动 5s 静默检测与下载中 400ms 进度轮询。
    pub fn tick(&mut self, core_online: bool) -> Vec<UpdateUiAction> {
        let mut actions = Vec::new();
        if !core_online {
            return actions;
        }
        if !self.auto_check_dispatched && self.launch_at.elapsed() >= AUTO_CHECK_DELAY {
            self.auto_check_dispatched = true;
            self.checking = true;
            self.check_error = None;
            actions.push(UpdateUiAction::CheckNow { force: false });
        }
        let downloading = self
            .download_status
            .as_ref()
            .is_some_and(UpdateDownloadStatus::is_active);
        if downloading && self.last_download_poll.elapsed() >= DOWNLOAD_POLL_INTERVAL {
            self.last_download_poll = Instant::now();
            actions.push(UpdateUiAction::PollDownloadStatus);
        }
        actions
    }

    pub fn has_available_update(&self) -> bool {
        self.last_check
            .as_ref()
            .is_some_and(|c| c.ok && c.has_update && !c.latest_version.trim().is_empty())
    }

    pub fn latest_version_str(&self) -> Option<&str> {
        self.last_check
            .as_ref()
            .map(|c| c.latest_version.trim())
            .filter(|s| !s.is_empty())
    }

    pub fn is_downloading_or_verifying(&self) -> bool {
        self.download_status
            .as_ref()
            .is_some_and(UpdateDownloadStatus::is_active)
    }

    /// 消费 `GET /api/update/check` 结果：
    /// - 启动静默检测（`force == false`）：仅在有更新、未被跳过、且本次启动尚未弹过时弹一次提醒卡；
    /// - 用户手动检测（`force == true`）：有更新立即打开更新卡；无更新弹轻量提示。
    pub fn on_check_result(
        &mut self,
        force: bool,
        result: Result<UpdateCheckResponse, String>,
    ) -> Vec<UpdateUiAction> {
        self.checking = false;
        let mut actions = Vec::new();
        match result {
            Ok(resp) => {
                if !resp.ok {
                    let raw_err = resp
                        .error
                        .clone()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "更新服务暂不可用".to_string());
                    let err = friendly_update_check_error(&raw_err);
                    self.check_error = Some(err.clone());
                    if force {
                        actions.push(UpdateUiAction::Toast {
                            text: format!("检查更新失败：{err}"),
                            ok: false,
                        });
                    }
                    return actions;
                }
                self.check_error = None;
                let has_update = resp.has_update && !resp.latest_version.trim().is_empty();
                let latest = resp.latest_version.trim().to_string();
                let is_skipped = self
                    .skipped_update_version
                    .as_deref()
                    .is_some_and(|sk| sk.eq_ignore_ascii_case(&latest));
                self.last_check = Some(resp);

                if force {
                    if has_update {
                        self.open_modal();
                    } else {
                        actions.push(UpdateUiAction::Toast {
                            text: format!("当前已是最新版本 v{APP_VERSION}"),
                            ok: true,
                        });
                    }
                } else if has_update && !is_skipped && !self.update_prompt_shown_this_launch {
                    self.update_prompt_shown_this_launch = true;
                    self.open_modal();
                }
            }
            Err(raw_err) => {
                let err = friendly_update_check_error(&raw_err);
                self.check_error = Some(err.clone());
                if force {
                    actions.push(UpdateUiAction::Toast {
                        text: format!("检查更新失败：{err}"),
                        ok: false,
                    });
                }
            }
        }
        actions
    }

    pub fn on_download_event(
        &mut self,
        result: Result<UpdateDownloadStatus, String>,
    ) -> Vec<UpdateUiAction> {
        let mut actions = Vec::new();
        match result {
            Ok(st) => {
                let err_text = st.error.clone().filter(|s| !s.trim().is_empty());
                let is_ready = st.is_ready();
                let is_err = !st.ok || st.state.eq_ignore_ascii_case("error");
                let ver = st
                    .version
                    .clone()
                    .or_else(|| self.latest_version_str().map(str::to_string))
                    .unwrap_or_default();
                self.download_status = Some(st);

                if is_err {
                    self.pending_apply_mode = None;
                    let msg = err_text.unwrap_or_else(|| "下载或校验更新包失败".to_string());
                    self.apply_error = Some(msg.clone());
                    actions.push(UpdateUiAction::Toast {
                        text: format!("更新下载失败：{msg}"),
                        ok: false,
                    });
                } else if is_ready && !self.applying {
                    if let Some(mode) = self.pending_apply_mode.take() {
                        if !ver.is_empty() {
                            self.applying = true;
                            self.apply_error = None;
                            actions.push(UpdateUiAction::ApplyUpdate { mode, version: ver });
                        }
                    }
                }
            }
            Err(err) => {
                self.pending_apply_mode = None;
                self.apply_error = Some(err.clone());
                actions.push(UpdateUiAction::Toast {
                    text: format!("获取更新进度失败：{err}"),
                    ok: false,
                });
            }
        }
        actions
    }

    pub fn on_apply_result(
        &mut self,
        result: Result<UpdateApplyResponse, String>,
    ) -> Vec<UpdateUiAction> {
        self.applying = false;
        let mut actions = Vec::new();
        match result {
            Ok(resp) => {
                if !resp.ok {
                    let msg = resp
                        .error
                        .or(resp.message)
                        .unwrap_or_else(|| "应用更新失败".to_string());
                    self.apply_error = Some(msg.clone());
                    actions.push(UpdateUiAction::Toast {
                        text: format!("应用更新失败：{msg}"),
                        ok: false,
                    });
                    return actions;
                }
                self.apply_error = None;
                let msg = resp
                    .message
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| {
                        if resp.mode == "open_folder" {
                            "已打开更新包所在目录，请手动完成替换或安装".to_string()
                        } else {
                            "更新程序已就绪，正在优雅切换版本…".to_string()
                        }
                    });
                if resp.should_exit_desktop {
                    // 启动已校验的安装器时不经 PowerShell，避免把文件路径拼进命令脚本；
                    // 若直接 spawn 返回 os error 740 (ERROR_ELEVATION_REQUIRED)，自动回退 Win32 ShellExecuteW("runas") 发起 UAC 提权。
                    #[cfg(target_os = "windows")]
                    {
                        let exe_cand = resp.file_path.as_deref().or(resp.target_path.as_deref());
                        if let Some(path) = exe_cand {
                            if path.to_ascii_lowercase().ends_with(".exe")
                                && std::path::Path::new(path).is_file()
                            {
                                if let Err(err) = spawn_windows_installer(path) {
                                    self.apply_error = Some(err.clone());
                                    actions.push(UpdateUiAction::Toast {
                                        text: format!("启动更新安装程序失败：{err}"),
                                        ok: false,
                                    });
                                    return actions;
                                }
                            }
                        }
                    }
                    actions.push(UpdateUiAction::Toast {
                        text: msg,
                        ok: true,
                    });
                    self.modal_open = false;
                    actions.push(UpdateUiAction::ExitDesktopForUpdate);
                } else {
                    actions.push(UpdateUiAction::Toast {
                        text: msg,
                        ok: true,
                    });
                }
            }
            Err(err) => {
                self.apply_error = Some(err.clone());
                actions.push(UpdateUiAction::Toast {
                    text: format!("应用更新失败：{err}"),
                    ok: false,
                });
            }
        }
        actions
    }

    pub fn open_modal(&mut self) {
        if !self.modal_open {
            soul_gfx::bump_modal_rack_focus_epoch();
        }
        self.modal_open = true;
    }

    pub fn request_force_check(&mut self) -> UpdateUiAction {
        self.checking = true;
        self.check_error = None;
        UpdateUiAction::CheckNow { force: true }
    }
}

/// 渲染底栏右侧紧凑版本/更新状态胶囊：
/// - 下载/校验中：`更新中 42%`
/// - 有新版本：`v2.4.3 → v2.5.0`（带柔和呼吸小圆点）
/// - 检测中：`检查更新中...`
/// - 无更新：`v2.4.3 · 检查更新`
pub fn render_update_status_pill(
    ui: &mut Ui,
    state: &UpdateUiState,
    elapsed: f32,
) -> Option<UpdatePillClick> {
    let tp = active_palette();
    let (label, accent, pulsing, hover_tip, click_kind) =
        if let Some(dl) = state.download_status.as_ref().filter(|d| d.is_active()) {
            let pct = dl.effective_pct();
            let txt = if dl.state.eq_ignore_ascii_case("verifying") {
                "校验更新包…".to_string()
            } else {
                format!("更新中 {pct:.0}%")
            };
            (
                txt,
                tp.accent_highlight,
                true,
                "正在后台下载并校验更新包，点击查看进度".to_string(),
                UpdatePillClick::OpenModal,
            )
        } else if state.has_available_update() {
            let latest = state.latest_version_str().unwrap_or("新版");
            (
                format!("v{APP_VERSION} → v{latest}"),
                tp.accent_highlight,
                true,
                format!("发现新版本 v{latest}，点击查看更新说明或无痛更新"),
                UpdatePillClick::OpenModal,
            )
        } else if state.checking {
            (
                "检查更新中…".to_string(),
                tp.accent_secondary,
                true,
                "正在向 Core 查询最新版本信息…".to_string(),
                UpdatePillClick::OpenModal,
            )
        } else {
            (
                format!("v{APP_VERSION} · 检查更新"),
                tp.text_secondary,
                false,
                format!("当前版本 v{APP_VERSION} · 点击手动检查最新版本"),
                UpdatePillClick::TriggerForceCheck,
            )
        };

    let s = crate::theme::font_scale();
    let galley = ui.painter().layout_no_wrap(
        label,
        FontId::proportional(crate::theme::scaled_px(11.0)),
        tp.text_primary,
    );
    let dot_space = if pulsing { 13.0 } else { 0.0 };
    let w = (8.0 + dot_space + galley.size().x + 9.0).ceil();
    let h = (galley.size().y + 6.0).max(20.0 * s).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if pulsing || resp.hovered() {
            palette::mix_color(
                tp.bg_card,
                accent,
                if resp.hovered() { 0.22 } else { 0.14 },
                224,
            )
        } else {
            palette::with_alpha(tp.bg_input, 168)
        };
        let border = if pulsing || resp.hovered() {
            palette::with_alpha(accent, 148)
        } else {
            palette::with_alpha(tp.hairline, 128)
        };
        let cr = CornerRadius::same(tp.badge_radius());
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        let mut text_x = rect.left() + 8.0;
        if pulsing {
            let dot_c = pos2(rect.left() + 11.0, rect.center().y);
            let pulse = crate::ui_motion::motion_pulse(elapsed as f64, 3.0);
            paint_radial_glow(p, dot_c, 5.2 + pulse * 2.0, accent, 96);
            p.circle_filled(dot_c, 2.8, accent);
            text_x += 11.0;
        }
        let text_col = if pulsing || resp.hovered() {
            tp.text_primary
        } else {
            tp.text_secondary
        };
        p.galley(
            pos2(text_x, rect.center().y - galley.size().y * 0.5),
            galley,
            text_col,
        );
    }

    if resp.on_hover_text(hover_tip).clicked() {
        Some(click_kind)
    } else {
        None
    }
}

/// 渲染非侵入式更新提醒与双模式更新卡（全部使用当前主题 Token，绝不硬编码颜色）。
pub fn render_update_modal(
    ctx: &egui::Context,
    state: &mut UpdateUiState,
    elapsed: f32,
) -> Vec<UpdateUiAction> {
    let pop_t = crate::ui_motion::animate_bool(
        ctx,
        Id::new("agentsoul_update_modal_pop"),
        state.modal_open,
        if state.modal_open { 0.17 } else { 0.12 },
    );
    if !state.modal_open && pop_t <= 0.01 {
        return Vec::new();
    }
    let ion_focus = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let has_err = state.apply_error.is_some();
    let (modal_opacity, modal_scale, modal_dy) =
        crate::ui_kit::modal_pop_anim_capped(pop_t, 0.0, ion_focus || has_err);
    let mut actions = Vec::new();
    if state.modal_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.modal_open = false;
        return actions;
    }

    let tp = active_palette();
    let screen = ctx.screen_rect();
    let base_w = (screen.width() * 0.68)
        .clamp(440.0, 620.0)
        .min((screen.width() - 32.0).max(300.0));
    let modal_w = (base_w * modal_scale).max(280.0);
    let content_w = (modal_w - 36.0).max(240.0);
    let accent = tp.accent_highlight;

    let mut close_clicked = false;
    let mut trigger_mode: Option<&'static str> = None;
    let mut skip_clicked = false;
    let mut recheck_clicked = false;
    let mut open_url: Option<String> = None;

    // 1. 渐进景深背景（随 ModalPop 平滑淡入/退场，点外部即可关闭，绝不强制阻断）
    egui::Area::new(Id::new("agentsoul_update_modal_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
            if resp.clicked() && state.modal_open {
                close_clicked = true;
            }
        });

    let check_opt = state.last_check.clone();
    let dl_opt = state.download_status.clone();
    let mouse_pos = ctx.input(|i| i.pointer.hover_pos());

    egui::Area::new(Id::new("agentsoul_update_modal_card"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, -10.0 + modal_dy))
        .constrain_to(screen)
        .interactable(true)
        .show(ctx, |ui| {
            ui.multiply_opacity(modal_opacity);
            ui.set_min_width(modal_w);
            ui.set_max_width(modal_w);
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.set_min_width(content_w);
                ui.set_max_width(content_w);

                // 顶部标题栏
                ui.horizontal(|ui| {
                    let (ic_r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                    ui.painter().circle_filled(
                        ic_r.center(),
                        12.5,
                        palette::with_alpha(accent, 34),
                    );
                    paint_icon(
                        ui.painter(),
                        ic_r.center(),
                        13.5,
                        IconKind::Sparkles,
                        accent,
                        elapsed,
                    );
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let title = if check_opt.as_ref().is_some_and(|c| c.has_update) {
                            "发现 AgentSoul 新版本"
                        } else {
                            "AgentSoul 版本与更新"
                        };
                        ui.label(bold_text(title, 15.0, tp.text_primary));
                        let sub = match &check_opt {
                            Some(c) if c.has_update => {
                                let cur = if c.current_version.is_empty() {
                                    APP_VERSION
                                } else {
                                    c.current_version.as_str()
                                };
                                let pub_at = c
                                    .published_at
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .map(|s| {
                                        format!(
                                            " · 发布于 {}",
                                            s.chars().take(10).collect::<String>()
                                        )
                                    })
                                    .unwrap_or_default();
                                format!("当前 v{cur} → 最新 v{}{pub_at}", c.latest_version)
                            }
                            _ => format!("当前运行版本 v{APP_VERSION}"),
                        };
                        ui.label(RichText::new(sub).size(11.5).color(tp.text_secondary));
                        let channel = check_opt
                            .as_ref()
                            .map(|c| c.update_channel.as_str())
                            .unwrap_or("stable");
                        ui.label(
                            RichText::new(if channel == "preview" {
                                "更新通道 · Preview"
                            } else {
                                "更新通道 · Stable"
                            })
                            .size(11.0)
                            .color(tp.text_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Close),
                            "",
                            tp.text_secondary,
                            false,
                            elapsed,
                        )
                        .on_hover_text("关闭窗口 (Esc)")
                        .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });

                ui.add_space(10.0);

                // 更新亮点 / 发行说明区
                if let Some(c) = &check_opt {
                    Frame::NONE
                        .fill(palette::mix_color(tp.bg_card, accent, 0.06, 214))
                        .stroke(Stroke::new(
                            1.0_f32,
                            palette::with_alpha(tp.border_glass, 128),
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_min_width(content_w - 24.0);
                            ui.set_max_width(content_w - 24.0);
                            if let Some(rname) =
                                c.release_name.as_deref().filter(|s| !s.trim().is_empty())
                            {
                                ui.add(
                                    egui::Label::new(bold_text(rname, 12.5, tp.text_primary))
                                        .wrap(),
                                );
                                ui.add_space(4.0);
                            }
                            ScrollArea::vertical()
                                .id_salt("update_highlights_scroll")
                                .max_height(156.0)
                                .max_width(content_w - 24.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.set_max_width(content_w - 28.0);
                                    if !c.highlights.is_empty() {
                                        for item in &c.highlights {
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(format!("• {item}"))
                                                        .size(12.0)
                                                        .color(tp.text_primary),
                                                )
                                                .wrap(),
                                            );
                                        }
                                    } else if let Some(notes) =
                                        c.notes.as_deref().filter(|s| !s.trim().is_empty())
                                    {
                                        let preview: String = notes.chars().take(600).collect();
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(preview)
                                                    .size(11.5)
                                                    .color(tp.text_secondary),
                                            )
                                            .wrap(),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new(if c.has_update {
                                                "包含最新功能改进与稳定性修复。"
                                            } else {
                                                "当前已是最新版本，无需升级。"
                                            })
                                            .size(11.5)
                                            .color(tp.text_muted),
                                        );
                                    }
                                });

                            if let Some(url) = c
                                .release_url
                                .as_deref()
                                .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
                            {
                                ui.add_space(6.0);
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new("查看完整发布页 →")
                                                .size(11.5)
                                                .color(tp.accent_secondary)
                                                .underline(),
                                        )
                                        .sense(Sense::click()),
                                    )
                                    .on_hover_text(url)
                                    .clicked()
                                {
                                    open_url = Some(url.to_string());
                                }
                            }
                        });
                } else if state.checking {
                    ui.label(
                        RichText::new("正在向本地 Core 请求最新版本信息…")
                            .size(12.0)
                            .color(tp.text_secondary),
                    );
                }

                // 下载进度 + SHA256 校验状态区
                if let Some(dl) = &dl_opt {
                    if !dl.state.is_empty() && !dl.state.eq_ignore_ascii_case("idle") {
                        ui.add_space(10.0);
                        Frame::NONE
                            .fill(palette::with_alpha(tp.bg_input, 200))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(accent, 118)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_min_width(content_w - 20.0);
                                ui.set_max_width(content_w - 20.0);
                                let pct = dl.effective_pct();
                                let status_zh = match dl.state.to_ascii_lowercase().as_str() {
                                    "downloading" => format!("正在下载更新包… {pct:.1}%"),
                                    "verifying" => "正在校验 SHA256 完整性…".to_string(),
                                    "ready" => "下载并校验完成，随时可应用".to_string(),
                                    "applying" => "正在应用更新…".to_string(),
                                    "error" => "下载或校验失败".to_string(),
                                    other => format!("状态：{other}"),
                                };
                                ui.horizontal(|ui| {
                                    ui.label(bold_text(status_zh, 12.0, tp.text_primary));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if dl.total_bytes > 0 {
                                            let cur_mb =
                                                dl.downloaded_bytes as f64 / (1024.0 * 1024.0);
                                            let tot_mb = dl.total_bytes as f64 / (1024.0 * 1024.0);
                                            ui.label(
                                                RichText::new(format!(
                                                    "{cur_mb:.1} / {tot_mb:.1} MB"
                                                ))
                                                .font(FontId::monospace(11.0))
                                                .color(tp.text_muted),
                                            );
                                        }
                                    });
                                });
                                ui.add_space(5.0);
                                let (bar_r, _) = ui.allocate_exact_size(
                                    vec2((content_w - 20.0).max(120.0), 7.0),
                                    Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    bar_r,
                                    CornerRadius::same(4),
                                    palette::with_alpha(tp.hairline, 128),
                                );
                                let fill_w = (bar_r.width() * (pct / 100.0).clamp(0.0, 1.0))
                                    .max(if pct > 0.5 { 6.0 } else { 0.0 });
                                if fill_w > 0.0 {
                                    let bar_col = if dl.state.eq_ignore_ascii_case("error") {
                                        tp.semantic_err
                                    } else if dl.is_ready() {
                                        tp.semantic_ok
                                    } else {
                                        accent
                                    };
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            bar_r.min,
                                            vec2(fill_w, bar_r.height()),
                                        ),
                                        CornerRadius::same(4),
                                        bar_col,
                                    );
                                }

                                let sha_txt = resolve_sha256_badge_text(
                                    &dl.state,
                                    dl.sha256_verified,
                                    tp.semantic_ok,
                                    tp.semantic_warn,
                                    tp.semantic_err,
                                );
                                if let Some((txt, col)) = sha_txt {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(txt).size(11.0).color(col));
                                }
                            });
                    }
                }

                if let Some(err) = state
                    .apply_error
                    .as_deref()
                    .or(state.check_error.as_deref())
                {
                    ui.add_space(6.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("提示：{err}"))
                                .size(11.5)
                                .color(tp.semantic_err),
                        )
                        .wrap(),
                    );
                }

                ui.add_space(12.0);
                let busy = state.is_downloading_or_verifying() || state.applying;
                let has_update = check_opt
                    .as_ref()
                    .is_some_and(|c| c.ok && c.has_update && !c.latest_version.trim().is_empty());

                // 操作按钮区（双模式 + 非强制）
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    if has_update {
                        let primary_lbl = if busy {
                            "更新处理中…"
                        } else {
                            "一键无痛更新"
                        };
                        if ui
                            .add_enabled_ui(!busy, |ui| {
                                action_pill_button(
                                    ui,
                                    Some(IconKind::Sparkles),
                                    primary_lbl,
                                    tp.accent_primary,
                                    true,
                                    elapsed,
                                )
                                .on_hover_text("自动下载、SHA256 校验并热替或拉起安装器")
                            })
                            .inner
                            .clicked()
                        {
                            trigger_mode = Some("in_place");
                        }

                        if ui
                            .add_enabled_ui(!busy, |ui| {
                                action_pill_button(
                                    ui,
                                    Some(IconKind::Layers),
                                    "下载后打开目录手点",
                                    tp.accent_secondary,
                                    false,
                                    elapsed,
                                )
                                .on_hover_text("下载并校验完成后打开文件夹，由你自行双击安装或覆盖")
                            })
                            .inner
                            .clicked()
                        {
                            trigger_mode = Some("open_folder");
                        }

                        if action_pill_button(
                            ui,
                            None,
                            "暂不更新",
                            tp.text_secondary,
                            false,
                            elapsed,
                        )
                        .on_hover_text("关闭本次提醒（本次启动内不再自动弹出）")
                        .clicked()
                        {
                            close_clicked = true;
                        }

                        if action_pill_button(ui, None, "跳过此版本", tp.text_muted, false, elapsed)
                            .on_hover_text("下次启动不再提醒此版本，可随时从底栏手动检查")
                            .clicked()
                        {
                            skip_clicked = true;
                        }
                    } else {
                        if ui
                            .add_enabled_ui(!state.checking, |ui| {
                                action_pill_button(
                                    ui,
                                    Some(IconKind::RefreshSync),
                                    if state.checking {
                                        "检查中…"
                                    } else {
                                        "重新检查"
                                    },
                                    tp.accent_primary,
                                    true,
                                    elapsed,
                                )
                            })
                            .inner
                            .clicked()
                        {
                            recheck_clicked = true;
                        }
                        if action_pill_button(ui, None, "关闭", tp.text_secondary, false, elapsed)
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    }
                });
            });

            let modal_rect = inner.response.rect;
            let hover_pos = mouse_pos.filter(|&m| modal_rect.expand(48.0).contains(m));
            let lite_or_focus = crate::theme::is_low_power_lite_mode() || ion_focus;
            let mut style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(if lite_or_focus {
                    tp.bg_elevated
                } else {
                    palette::with_alpha(tp.bg_elevated, if tp.is_light { 228 } else { 208 })
                }),
                Some(accent),
                Some(tp.accent_primary),
                !lite_or_focus,
                hover_pos,
            );
            if lite_or_focus {
                style.blur_layer = BlurSourceLayer::None;
                style.refraction_strength = 0.0;
            } else {
                style.blur_layer = BlurSourceLayer::L2ModalRackFocus;
                style.refraction_strength = tp
                    .glass_refraction
                    .max(if tp.is_light { 0.30 } else { 0.36 });
                style.shimmer_strength = style.shimmer_strength.max(0.42);
            }
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, modal_rect, &style);
        });

    if let Some(url) = open_url {
        actions.push(UpdateUiAction::OpenExternalUrl(url));
    }
    if recheck_clicked {
        actions.push(state.request_force_check());
    }
    if let Some(mode) = trigger_mode {
        if let Some(ver) = state.latest_version_str().map(str::to_string) {
            state.apply_error = None;
            let already_ready = state.download_status.as_ref().is_some_and(|d| {
                d.is_ready()
                    && d.version
                        .as_deref()
                        .is_none_or(|dv| dv.eq_ignore_ascii_case(&ver))
            });
            if already_ready {
                state.applying = true;
                actions.push(UpdateUiAction::ApplyUpdate {
                    mode: mode.to_string(),
                    version: ver,
                });
            } else {
                let asset_kind = state
                    .last_check
                    .as_ref()
                    .and_then(|c| c.recommended_asset_kind.clone())
                    .filter(|s| matches!(s.as_str(), "auto" | "portable" | "setup"))
                    .unwrap_or_else(|| "auto".to_string());
                state.pending_apply_mode = Some(mode.to_string());
                state.download_status = Some(UpdateDownloadStatus {
                    ok: true,
                    state: "downloading".to_string(),
                    version: Some(ver.clone()),
                    asset_kind: Some(asset_kind.clone()),
                    progress_pct: 0.0,
                    ..Default::default()
                });
                state.last_download_poll = Instant::now();
                actions.push(UpdateUiAction::StartDownload {
                    version: ver,
                    asset_kind,
                });
            }
        }
    }
    if skip_clicked {
        if let Some(ver) = state.latest_version_str().map(str::to_string) {
            state.skipped_update_version = Some(ver.clone());
            state.modal_open = false;
            actions.push(UpdateUiAction::SkipVersion(ver));
        } else {
            state.modal_open = false;
        }
    }
    if close_clicked {
        state.modal_open = false;
    }

    actions
}

/// 根据下载状态与校验标志生成 SHA256 状态提示：
/// - `idle` / `downloading`：尚未进入校验阶段，一律不展示校验结果（避免历史 `false` 误报）；
/// - `verifying`：始终展示「SHA256 校验中…」（兼容旧版 Core 在校验中返回 `sha256Verified: false`）；
/// - `ready` / `error`：按真实布尔值展示通过或拦截提示。
fn resolve_sha256_badge_text(
    state: &str,
    sha256_verified: Option<bool>,
    ok_col: egui::Color32,
    warn_col: egui::Color32,
    err_col: egui::Color32,
) -> Option<(&'static str, egui::Color32)> {
    if state.eq_ignore_ascii_case("downloading") || state.eq_ignore_ascii_case("idle") {
        return None;
    }
    if state.eq_ignore_ascii_case("verifying") {
        return Some(("SHA256 校验中…", warn_col));
    }
    match sha256_verified {
        Some(true) => Some(("SHA256 校验通过", ok_col)),
        Some(false) => Some(("SHA256 校验未通过（已拦截）", err_col)),
        None => None,
    }
}

/// Windows 下安全拉起已校验的 `.exe` 更新安装器：
/// 1. 优先直接 `Command::new(path).args(["/SILENT", "/CLOSEAPPLICATIONS", "/RESTART"]).spawn()`；
/// 2. 若返回 `os error 740`（`ERROR_ELEVATION_REQUIRED`），回退 Win32 `ShellExecuteW` (`runas`) 发起 UAC 提权，
///    直接传递规范路径与参数，零 PowerShell/cmd 字符串拼接；
/// 3. 任何失败都向上返回可读错误，禁止静默吞错导致窗口白关。
#[cfg(target_os = "windows")]
fn spawn_windows_installer(path: &str) -> Result<(), String> {
    const ERROR_ELEVATION_REQUIRED: i32 = 740;
    let args = ["/SILENT", "/CLOSEAPPLICATIONS", "/RESTART"];
    match std::process::Command::new(path).args(args).spawn() {
        Ok(_) => Ok(()),
        Err(err) if err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) => {
            use std::ffi::OsStr;
            use std::os::windows::ffi::OsStrExt;
            use windows_sys::Win32::UI::Shell::ShellExecuteW;
            use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

            fn to_wide_nul(s: &OsStr) -> Vec<u16> {
                s.encode_wide().chain(std::iter::once(0)).collect()
            }

            let op_w = to_wide_nul(OsStr::new("runas"));
            let file_w = to_wide_nul(OsStr::new(path));
            let params_w = to_wide_nul(OsStr::new("/SILENT /CLOSEAPPLICATIONS /RESTART"));
            let dir_w = std::path::Path::new(path)
                .parent()
                .map(|p| to_wide_nul(p.as_os_str()));
            let dir_ptr = dir_w
                .as_ref()
                .map(|v| v.as_ptr())
                .unwrap_or(std::ptr::null());

            let hinst = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    op_w.as_ptr(),
                    file_w.as_ptr(),
                    params_w.as_ptr(),
                    dir_ptr,
                    SW_SHOWNORMAL,
                )
            };
            let code = hinst as isize;
            if code > 32 {
                Ok(())
            } else if code == 5 {
                Err("UAC 管理员授权未通过或已取消，已保留当前窗口；可重试或改用「下载后打开目录手点」".to_string())
            } else {
                Err(format!(
                    "UAC 提权启动安装器失败（ShellExecuteW 返回码 {code}），请改用「下载后打开目录手点」手动运行"
                ))
            }
        }
        Err(err) => Err(format!(
            "无法启动更新安装器（{err}），请改用「下载后打开目录手点」手动安装"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{set_active_theme, ThemeId};

    fn sample_check(has_update: bool, latest: &str) -> UpdateCheckResponse {
        UpdateCheckResponse {
            ok: true,
            has_update,
            current_version: "2.4.3".to_string(),
            latest_version: latest.to_string(),
            published_at: Some("2026-12-08T10:00:00Z".to_string()),
            release_url: Some(
                "https://github.com/agentsoul/agent-soul/releases/tag/v2.5.0".to_string(),
            ),
            highlights: vec![
                "彻底退役星系并无损迁移遥测到灵境".to_string(),
                "修复 Capability 弹窗防撑爆护栏".to_string(),
            ],
            recommended_asset_kind: Some("auto".to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn startup_prompt_triggers_only_once_per_launch_and_respects_skipped_version() {
        let mut st = UpdateUiState::new(None);
        // 第一次自动检测：有更新 -> 弹窗一次
        let acts1 = st.on_check_result(false, Ok(sample_check(true, "2.5.0")));
        assert!(acts1.is_empty());
        assert!(st.modal_open);
        assert!(st.update_prompt_shown_this_launch);

        // 用户关闭弹窗后，即使再次收到自动检测结果，本次启动绝不再自动弹
        st.modal_open = false;
        let acts2 = st.on_check_result(false, Ok(sample_check(true, "2.5.0")));
        assert!(acts2.is_empty());
        assert!(!st.modal_open);

        // 已跳过版本：即使新启动也绝不自动弹
        let mut skipped_st = UpdateUiState::new(Some("2.5.0".to_string()));
        let _ = skipped_st.on_check_result(false, Ok(sample_check(true, "2.5.0")));
        assert!(!skipped_st.modal_open);
        assert!(!skipped_st.update_prompt_shown_this_launch);

        // 但用户手动点底栏检查（force=true）仍能主动打开
        let _ = skipped_st.on_check_result(true, Ok(sample_check(true, "2.5.0")));
        assert!(skipped_st.modal_open);
    }

    #[test]
    fn download_ready_auto_triggers_pending_apply_and_exit_signal() {
        let mut st = UpdateUiState::new(None);
        let _ = st.on_check_result(true, Ok(sample_check(true, "2.5.0")));
        st.pending_apply_mode = Some("in_place".to_string());

        let ready = UpdateDownloadStatus {
            ok: true,
            state: "ready".to_string(),
            version: Some("2.5.0".to_string()),
            downloaded_bytes: 20_000_000,
            total_bytes: 20_000_000,
            progress_pct: 100.0,
            sha256_verified: Some(true),
            ..Default::default()
        };
        let acts = st.on_download_event(Ok(ready));
        assert_eq!(
            acts,
            vec![UpdateUiAction::ApplyUpdate {
                mode: "in_place".to_string(),
                version: "2.5.0".to_string(),
            }]
        );
        assert!(st.applying);

        let apply_acts = st.on_apply_result(Ok(UpdateApplyResponse {
            ok: true,
            mode: "in_place".to_string(),
            version: Some("2.5.0".to_string()),
            launched: true,
            should_exit_desktop: true,
            message: Some("更新器已启动".to_string()),
            ..Default::default()
        }));
        assert!(!st.applying);
        assert!(!st.modal_open);
        assert!(apply_acts.contains(&UpdateUiAction::ExitDesktopForUpdate));
    }

    #[test]
    fn update_modal_and_pill_render_cleanly_across_all_themes() {
        let ctx = egui::Context::default();
        let _ = crate::theme::install_cjk_fonts(&ctx);
        let mut st = UpdateUiState::new(None);
        let _ = st.on_check_result(true, Ok(sample_check(true, "2.5.0")));
        st.download_status = Some(UpdateDownloadStatus {
            ok: true,
            state: "downloading".to_string(),
            version: Some("2.5.0".to_string()),
            downloaded_bytes: 8_400_000,
            total_bytes: 20_000_000,
            progress_pct: 42.0,
            ..Default::default()
        });
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 800.0),
            ));
            let _ = ctx.run(raw, |ctx| {
                egui::TopBottomPanel::bottom("test_update_pill_bar").show(ctx, |ui| {
                    let _ = render_update_status_pill(ui, &st, 1.2);
                });
                let _ = render_update_modal(ctx, &mut st, 1.2);
            });
        }
    }

    #[test]
    fn sha256_badge_hides_stale_false_during_downloading_and_verifying() {
        let ok = egui::Color32::GREEN;
        let warn = egui::Color32::YELLOW;
        let err = egui::Color32::RED;

        assert_eq!(
            resolve_sha256_badge_text("idle", Some(false), ok, warn, err),
            None
        );
        assert_eq!(
            resolve_sha256_badge_text("downloading", Some(false), ok, warn, err),
            None
        );
        assert_eq!(
            resolve_sha256_badge_text("verifying", Some(false), ok, warn, err),
            Some(("SHA256 校验中…", warn))
        );
        assert_eq!(
            resolve_sha256_badge_text("verifying", None, ok, warn, err),
            Some(("SHA256 校验中…", warn))
        );
        assert_eq!(
            resolve_sha256_badge_text("ready", Some(true), ok, warn, err),
            Some(("SHA256 校验通过", ok))
        );
        assert_eq!(
            resolve_sha256_badge_text("error", Some(false), ok, warn, err),
            Some(("SHA256 校验未通过（已拦截）", err))
        );
    }
}
