//! AgentSoul 双轨更新检测与设置中心 UI 模块 (`updater_ui.rs`)
//!
//! 职责边界（独立模块，零冲突）：
//! - 在设置菜单中渲染「版本与更新检测」独立区块：
//!   1. 当前版本与生效轨道徽章（`稳定版` / `预览版`）；
//!   2. 开关：**「启用预览版（Preview）更新检测与通知」**（默认 `false`）；
//!   3. 启动时自动检查更新开关（默认 `true`）；
//!   4. 「立即检查更新」按钮与「忽略此版本 / 恢复提醒」动作；
//! - 渲染非侵入式桌面更新通知弹窗（`render_dual_channel_update_popup`），清晰区分
//!   `[稳定版]` 与 `[预览版]`，支持一键打开/下载发行页与忽略当前版本。
//! - 全量使用 `crate::theme::active_palette()` 语义 Token 与 `ui_kit` 组件，严禁硬编码颜色与易乱码 Emoji。

use crate::config::APP_VERSION;
use crate::theme::{active_palette, palette};
use crate::ui_kit::{
    action_pill_button, action_pill_button_enabled, bold_text, paint_icon, semantic_badge,
    toggle_pill_switch, IconKind,
};
use egui::{
    vec2, Align, Align2, CornerRadius, Frame, Id, Layout, Margin, Order, RichText, ScrollArea,
    Sense, Stroke, Ui,
};
use serde::{Deserialize, Serialize};

/// 供零豆腐块自检审计的固定中文标签。
#[allow(dead_code)]
pub const DUAL_CHANNEL_UPDATER_UI_LABELS: &[&str] = &[
    "版本与更新检测",
    "稳定版",
    "预览版",
    "[稳定版]",
    "[预览版]",
    "启用预览版（Preview）更新检测与通知",
    "启动时自动检查更新",
    "立即检查更新",
    "检查中…",
    "忽略此版本",
    "恢复提醒",
    "前往下载 / 查看发布页",
    "稍后提醒",
];

fn default_channel_stable() -> String {
    "stable".to_string()
}

fn default_true() -> bool {
    true
}

/// 对应 Core `GET/POST /api/update/prefs` 的持久化偏好结构。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DualChannelUpdatePrefs {
    #[serde(default = "default_channel_stable")]
    pub channel: String,
    #[serde(default)]
    pub enable_preview_updates: bool,
    #[serde(default = "default_true")]
    pub auto_check_on_startup: bool,
    #[serde(default)]
    pub dismissed_version: Option<String>,
    #[serde(default)]
    pub last_checked_at: Option<String>,
}

impl Default for DualChannelUpdatePrefs {
    fn default() -> Self {
        Self {
            channel: default_channel_stable(),
            enable_preview_updates: false,
            auto_check_on_startup: true,
            dismissed_version: None,
            last_checked_at: None,
        }
    }
}

impl DualChannelUpdatePrefs {
    pub fn active_channel_label(&self) -> &'static str {
        if self.enable_preview_updates {
            "预览版"
        } else {
            "稳定版"
        }
    }

    pub fn sync_channel_from_toggle(&mut self) {
        self.channel = if self.enable_preview_updates {
            "preview".to_string()
        } else {
            "stable".to_string()
        };
    }
}

/// 单个轨道（稳定版或预览版）的规范化发行版条目。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseChannelEntry {
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub channel_tag: String,
    #[serde(default)]
    pub channel_label: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub release_url: Option<String>,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub prerelease: bool,
}

impl ReleaseChannelEntry {
    pub fn display_tag(&self) -> &str {
        if !self.channel_tag.trim().is_empty() {
            self.channel_tag.as_str()
        } else if self.channel.eq_ignore_ascii_case("preview") || self.prerelease {
            "[预览版]"
        } else {
            "[稳定版]"
        }
    }

    pub fn is_preview(&self) -> bool {
        self.channel.eq_ignore_ascii_case("preview")
            || self.channel_tag.contains("预览")
            || self.prerelease
    }

    pub fn primary_url(&self) -> Option<&str> {
        self.download_url
            .as_deref()
            .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            .or_else(|| {
                self.release_url
                    .as_deref()
                    .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            })
    }
}

/// 对应 Core `GET /api/update/check` 的双轨检测返回结构。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DualChannelUpdateCheck {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub current_version: String,
    #[serde(default = "default_channel_stable")]
    pub active_channel: String,
    #[serde(default)]
    pub enable_preview_updates: bool,
    #[serde(default)]
    pub has_update: bool,
    #[serde(default)]
    pub should_popup: bool,
    #[serde(default)]
    pub dismissed: bool,
    #[serde(default)]
    pub dismissed_version: Option<String>,
    #[serde(default)]
    pub latest_stable: Option<ReleaseChannelEntry>,
    #[serde(default)]
    pub latest_preview: Option<ReleaseChannelEntry>,
    #[serde(default)]
    pub recommended_release: Option<ReleaseChannelEntry>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

/// 交由上层 `main.rs` / `ApiHub` 执行的副作用动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DualChannelUpdaterAction {
    /// 拉取 `GET /api/update/prefs`
    LoadPrefs,
    /// 提交 `POST /api/update/prefs`
    SavePrefs(DualChannelUpdatePrefs),
    /// 调用 `GET /api/update/check?force=...`
    CheckNow { force: bool },
    /// 调用 `POST /api/update/dismiss`（`None` 表示清除忽略）
    DismissVersion(Option<String>),
    /// 打开外部下载页或 GitHub Release 页面
    OpenReleaseUrl(String),
    /// 轻量提示气泡
    Toast { text: String, ok: bool },
}

/// 双轨更新检测的前端状态机。
#[derive(Debug, Clone)]
pub struct DualChannelUpdaterState {
    pub current_version: String,
    pub prefs: DualChannelUpdatePrefs,
    pub prefs_loaded: bool,
    pub checking: bool,
    pub saving_prefs: bool,
    pub last_check: Option<DualChannelUpdateCheck>,
    pub last_error: Option<String>,
    pub popup_open: bool,
    pub popup_shown_this_launch: bool,
}

impl Default for DualChannelUpdaterState {
    fn default() -> Self {
        Self::new(APP_VERSION)
    }
}

impl DualChannelUpdaterState {
    pub fn new(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            prefs: DualChannelUpdatePrefs::default(),
            prefs_loaded: false,
            checking: false,
            saving_prefs: false,
            last_check: None,
            last_error: None,
            popup_open: false,
            popup_shown_this_launch: false,
        }
    }

    pub fn on_prefs_loaded(&mut self, result: Result<DualChannelUpdatePrefs, String>) {
        self.saving_prefs = false;
        match result {
            Ok(p) => {
                self.prefs = p;
                self.prefs_loaded = true;
                self.last_error = None;
            }
            Err(err) => {
                self.last_error = Some(err);
            }
        }
    }

    /// 处理 `GET /api/update/check` 返回结果：
    /// - 自动检查（`force == false`）：仅在 `should_popup && !popup_shown_this_launch` 时弹出一次通知；
    /// - 手动检查（`force == true`）：有新版本立即弹出；无新版本发轻提示。
    pub fn on_check_result(
        &mut self,
        force: bool,
        result: Result<DualChannelUpdateCheck, String>,
    ) -> Vec<DualChannelUpdaterAction> {
        self.checking = false;
        let mut actions = Vec::new();
        match result {
            Ok(resp) => {
                if !resp.current_version.trim().is_empty() {
                    self.current_version = resp.current_version.clone();
                }
                if !resp.ok {
                    let msg = resp
                        .error
                        .clone()
                        .unwrap_or_else(|| "更新服务暂不可用".to_string());
                    self.last_error = Some(msg.clone());
                    self.last_check = Some(resp);
                    if force {
                        actions.push(DualChannelUpdaterAction::Toast {
                            text: format!("检查更新失败：{msg}"),
                            ok: false,
                        });
                    }
                    return actions;
                }

                self.last_error = None;
                self.prefs.enable_preview_updates = resp.enable_preview_updates;
                self.prefs.sync_channel_from_toggle();
                self.prefs.dismissed_version = resp.dismissed_version.clone();
                if resp.checked_at.is_some() {
                    self.prefs.last_checked_at = resp.checked_at.clone();
                }

                let has_update = resp.has_update && resp.recommended_release.is_some();
                let should_popup = resp.should_popup && has_update;
                self.last_check = Some(resp);

                if force {
                    if has_update {
                        self.popup_open = true;
                        self.popup_shown_this_launch = true;
                    } else {
                        actions.push(DualChannelUpdaterAction::Toast {
                            text: format!(
                                "当前已是{}最新版本 v{}",
                                self.prefs.active_channel_label(),
                                self.current_version
                            ),
                            ok: true,
                        });
                    }
                } else if should_popup && !self.popup_shown_this_launch {
                    self.popup_open = true;
                    self.popup_shown_this_launch = true;
                }
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                if force {
                    actions.push(DualChannelUpdaterAction::Toast {
                        text: format!("检查更新失败：{err}"),
                        ok: false,
                    });
                }
            }
        }
        actions
    }

    pub fn on_dismiss_completed(&mut self, dismissed_version: Option<String>) {
        self.prefs.dismissed_version = dismissed_version.clone();
        if let Some(check) = self.last_check.as_mut() {
            check.dismissed_version = dismissed_version.clone();
            let same = dismissed_version
                .as_deref()
                .zip(check.recommended_release.as_ref())
                .is_some_and(|(d, r)| d.eq_ignore_ascii_case(r.version.trim()));
            check.dismissed = same;
            check.should_popup = check.has_update && !same;
        }
        if dismissed_version.is_some() {
            self.popup_open = false;
        }
    }
}

/// 在设置菜单中渲染「版本与更新检测」完整分区。
pub fn render_update_settings_section(
    ui: &mut Ui,
    state: &mut DualChannelUpdaterState,
    elapsed: f32,
) -> Vec<DualChannelUpdaterAction> {
    let tp = active_palette();
    let mut actions = Vec::new();
    let is_preview = state.prefs.enable_preview_updates;
    let channel_color = if is_preview {
        tp.semantic_warn
    } else {
        tp.semantic_ok
    };

    Frame::NONE
        .fill(palette::with_alpha(tp.bg_card, 226))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.border_glass, 140),
        ))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            // 1. 头部：标题 + 当前版本号 + 生效频道徽章
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.label(bold_text("版本与更新检测", 14.0, tp.text_primary));
                semantic_badge(
                    ui,
                    &tp,
                    &format!("当前 v{}", state.current_version),
                    tp.accent_secondary,
                );
                semantic_badge(ui, &tp, state.prefs.active_channel_label(), channel_color);
            });

            ui.add_space(4.0);
            ui.label(
                RichText::new(if is_preview {
                    "当前已开启双轨检测：同时关注稳定版（ASstable）与预览版（v4main），稳定正式版始终优先推荐。"
                } else {
                    "默认仅跟踪稳定正式版（ASstable），忽略预览版；如需抢先体验新特性可勾选下方预览版开关。"
                })
                .size(11.5)
                .color(tp.text_secondary),
            );

            ui.add_space(10.0);

            // 2. 双开关区：预览版开关（默认 false）+ 启动自动检测开关（默认 true）
            let mut prefs_changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
                let mut preview_on = state.prefs.enable_preview_updates;
                if toggle_pill_switch(
                    ui,
                    &mut preview_on,
                    "启用预览版（Preview）更新检测与通知",
                    tp.semantic_warn,
                )
                .changed()
                {
                    state.prefs.enable_preview_updates = preview_on;
                    state.prefs.sync_channel_from_toggle();
                    prefs_changed = true;
                }

                let mut auto_on = state.prefs.auto_check_on_startup;
                if toggle_pill_switch(
                    ui,
                    &mut auto_on,
                    "启动时自动检查更新",
                    tp.accent_primary,
                )
                .changed()
                {
                    state.prefs.auto_check_on_startup = auto_on;
                    prefs_changed = true;
                }
            });

            if prefs_changed {
                state.saving_prefs = true;
                actions.push(DualChannelUpdaterAction::SavePrefs(state.prefs.clone()));
                // 切换预览版开关后立即触发一次静默重检，让用户即时看到对应轨道的最新版本
                state.checking = true;
                actions.push(DualChannelUpdaterAction::CheckNow { force: false });
            }

            // 3. 双轨检测快照状态条
            if let Some(check) = &state.last_check {
                ui.add_space(10.0);
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_input, 180))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(tp.hairline, 130),
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let stable_txt = check
                            .latest_stable
                            .as_ref()
                            .map(|r| format!("v{}", r.version))
                            .unwrap_or_else(|| "暂无".to_string());
                        let preview_txt = check
                            .latest_preview
                            .as_ref()
                            .map(|r| format!("v{}", r.version))
                            .unwrap_or_else(|| "暂无".to_string());

                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(12.0, 4.0);
                            ui.label(
                                RichText::new(format!("最新稳定版：{stable_txt}"))
                                    .size(11.5)
                                    .color(tp.text_primary),
                            );
                            ui.label(
                                RichText::new(format!("最新预览版：{preview_txt}"))
                                    .size(11.5)
                                    .color(if state.prefs.enable_preview_updates {
                                        tp.semantic_warn
                                    } else {
                                        tp.text_muted
                                    }),
                            );
                            if let Some(dismissed) = state.prefs.dismissed_version.as_deref() {
                                ui.label(
                                    RichText::new(format!("已忽略：v{dismissed}"))
                                        .size(11.0)
                                        .color(tp.text_muted),
                                );
                            }
                        });

                        if let Some(rec) = &check.recommended_release {
                            if check.has_update {
                                ui.add_space(4.0);
                                let rec_col = if rec.is_preview() {
                                    tp.semantic_warn
                                } else {
                                    tp.semantic_ok
                                };
                                ui.horizontal_wrapped(|ui| {
                                    semantic_badge(ui, &tp, rec.display_tag(), rec_col);
                                    ui.label(bold_text(
                                        format!("发现可更新版本 v{}", rec.version),
                                        12.0,
                                        tp.text_primary,
                                    ));
                                });
                            }
                        }
                    });
            }

            if let Some(err) = state.last_error.as_deref() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!("上次检测异常：{err}"))
                        .size(11.5)
                        .color(tp.semantic_err),
                );
            }

            // 4. 操作按钮行：立即检查更新 / 忽略此版本 / 恢复提醒 / 打开详情弹窗
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                let check_lbl = if state.checking {
                    "检查中…"
                } else {
                    "立即检查更新"
                };
                if action_pill_button_enabled(
                    ui,
                    Some(IconKind::RefreshSync),
                    check_lbl,
                    tp.accent_primary,
                    true,
                    !state.checking,
                    elapsed,
                )
                .clicked()
                {
                    state.checking = true;
                    state.last_error = None;
                    actions.push(DualChannelUpdaterAction::CheckNow { force: true });
                }

                let recommended_ver = state
                    .last_check
                    .as_ref()
                    .filter(|c| c.has_update)
                    .and_then(|c| c.recommended_release.as_ref())
                    .map(|r| r.version.clone());

                if let Some(ver) = recommended_ver {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        "查看更新弹窗",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.popup_open = true;
                    }

                    let already_dismissed = state
                        .prefs
                        .dismissed_version
                        .as_deref()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&ver));

                    if already_dismissed {
                        if action_pill_button(
                            ui,
                            None,
                            "恢复提醒",
                            tp.text_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            actions.push(DualChannelUpdaterAction::DismissVersion(None));
                        }
                    } else if action_pill_button(
                        ui,
                        None,
                        "忽略此版本",
                        tp.text_muted,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        actions.push(DualChannelUpdaterAction::DismissVersion(Some(ver)));
                    }
                } else if state.prefs.dismissed_version.is_some()
                    && action_pill_button(ui, None, "恢复提醒", tp.text_secondary, false, elapsed)
                        .clicked()
                {
                    actions.push(DualChannelUpdaterAction::DismissVersion(None));
                }
            });
        });

    actions
}

/// 渲染右下角非侵入式桌面更新通知浮卡（不锁屏、不阻塞主工作区）。
pub fn render_dual_channel_update_popup(
    ctx: &egui::Context,
    state: &mut DualChannelUpdaterState,
    elapsed: f32,
) -> Vec<DualChannelUpdaterAction> {
    let mut actions = Vec::new();
    if !state.popup_open {
        return actions;
    }

    let Some(release) = state
        .last_check
        .as_ref()
        .filter(|c| c.has_update)
        .and_then(|c| c.recommended_release.clone())
    else {
        state.popup_open = false;
        return actions;
    };

    let tp = active_palette();
    let is_preview = release.is_preview();
    let accent = if is_preview {
        tp.semantic_warn
    } else {
        tp.accent_highlight
    };
    let screen = ctx.screen_rect();
    let card_w = (screen.width() * 0.34)
        .clamp(340.0, 440.0)
        .min((screen.width() - 28.0).max(260.0));

    let mut close_clicked = false;
    let mut dismiss_clicked = false;
    let mut open_url: Option<String> = None;

    egui::Area::new(Id::new("agentsoul_dual_channel_update_popup"))
        .order(Order::Foreground)
        .anchor(Align2::RIGHT_BOTTOM, vec2(-18.0, -48.0))
        .constrain_to(screen)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_min_width(card_w);
            ui.set_max_width(card_w);

            Frame::NONE
                .fill(palette::mix_color(tp.bg_elevated, accent, 0.06, 246))
                .stroke(Stroke::new(1.2_f32, palette::with_alpha(accent, 170)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    // 顶部行：图标 + [稳定版]/[预览版] 标签 + 标题 + 关闭按钮
                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                        ui.painter().circle_filled(
                            ic_r.center(),
                            10.5,
                            palette::with_alpha(accent, 36),
                        );
                        paint_icon(
                            ui.painter(),
                            ic_r.center(),
                            12.0,
                            IconKind::Sparkles,
                            accent,
                            elapsed,
                        );

                        semantic_badge(ui, &tp, release.display_tag(), accent);
                        ui.label(bold_text(
                            format!("发现新版本 v{}", release.version),
                            13.5,
                            tp.text_primary,
                        ));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "",
                                tp.text_secondary,
                                false,
                                elapsed,
                            )
                            .on_hover_text("暂不提示")
                            .clicked()
                            {
                                close_clicked = true;
                            }
                        });
                    });

                    ui.add_space(4.0);
                    let pub_hint = release
                        .published_at
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| format!(" · {}", s.chars().take(10).collect::<String>()))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!(
                            "当前 v{} -> v{}{pub_hint}",
                            state.current_version, release.version
                        ))
                        .size(11.5)
                        .color(tp.text_secondary),
                    );

                    if !release.name.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(bold_text(&release.name, 12.0, tp.text_primary))
                                .wrap(),
                        );
                    }

                    // 更新亮点列表
                    if !release.highlights.is_empty() {
                        ui.add_space(6.0);
                        ScrollArea::vertical()
                            .id_salt("dual_channel_update_highlights")
                            .max_height(124.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for line in release.highlights.iter().take(5) {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("• {line}"))
                                                .size(11.5)
                                                .color(tp.text_primary),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                    }

                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        if let Some(url) = release.primary_url() {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Sparkles),
                                "前往下载 / 查看发布页",
                                accent,
                                true,
                                elapsed,
                            )
                            .clicked()
                            {
                                open_url = Some(url.to_string());
                            }
                        }

                        if action_pill_button(
                            ui,
                            None,
                            "忽略此版本",
                            tp.text_muted,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            dismiss_clicked = true;
                        }

                        if action_pill_button(
                            ui,
                            None,
                            "稍后提醒",
                            tp.text_secondary,
                            false,
                            elapsed,
                        )
                        .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                });
        });

    if let Some(url) = open_url {
        actions.push(DualChannelUpdaterAction::OpenReleaseUrl(url));
    }
    if dismiss_clicked {
        state.popup_open = false;
        actions.push(DualChannelUpdaterAction::DismissVersion(Some(
            release.version,
        )));
    } else if close_clicked {
        state.popup_open = false;
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release(channel: &str, version: &str) -> ReleaseChannelEntry {
        let is_preview = channel == "preview";
        ReleaseChannelEntry {
            channel: channel.to_string(),
            channel_tag: if is_preview {
                "[预览版]".to_string()
            } else {
                "[稳定版]".to_string()
            },
            channel_label: if is_preview {
                "预览版".to_string()
            } else {
                "稳定版".to_string()
            },
            version: version.to_string(),
            tag: format!("v{version}"),
            name: format!("AgentSoul v{version}"),
            release_url: Some(format!(
                "https://github.com/cyanwell/dsh-agent-soul/releases/tag/v{version}"
            )),
            highlights: vec!["双轨更新检测".to_string()],
            prerelease: is_preview,
            ..Default::default()
        }
    }

    #[test]
    fn default_prefs_disable_preview_and_enable_auto_check() {
        let prefs = DualChannelUpdatePrefs::default();
        assert_eq!(prefs.channel, "stable");
        assert!(!prefs.enable_preview_updates);
        assert!(prefs.auto_check_on_startup);
        assert!(prefs.dismissed_version.is_none());
        assert_eq!(prefs.active_channel_label(), "稳定版");
    }

    #[test]
    fn startup_check_pops_once_and_respects_dismissed() {
        let mut st = DualChannelUpdaterState::new("4.3.1");
        let resp = DualChannelUpdateCheck {
            ok: true,
            current_version: "4.3.1".to_string(),
            active_channel: "stable".to_string(),
            enable_preview_updates: false,
            has_update: true,
            should_popup: true,
            dismissed: false,
            recommended_release: Some(sample_release("stable", "4.3.2")),
            ..Default::default()
        };

        let actions = st.on_check_result(false, Ok(resp.clone()));
        assert!(actions.is_empty());
        assert!(st.popup_open);
        assert!(st.popup_shown_this_launch);

        // 忽略该版本后关闭弹窗并同步状态
        st.on_dismiss_completed(Some("4.3.2".to_string()));
        assert!(!st.popup_open);
        assert_eq!(st.prefs.dismissed_version.as_deref(), Some("4.3.2"));
        assert!(!st.last_check.as_ref().unwrap().should_popup);

        // 本次启动再次静默检测不会重复弹出
        let _ = st.on_check_result(false, Ok(resp));
        assert!(!st.popup_open);
    }
}
