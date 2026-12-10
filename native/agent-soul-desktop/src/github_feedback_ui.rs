//! AgentSoulNative v2.6.0 桌面端「社区反馈 / 提 Issue」协作弹窗模块 (`github_feedback_ui.rs`)。
//!
//! 对接后端 `/api/github/*` 协作引擎：
//! - `GET  /api/github/status`       探测本机 `gh` CLI 安装、版本与 OAuth 登录态；
//! - `POST /api/github/install-hint` 获取平台一键安装命令与授权指引；
//! - `POST /api/github/auth-login`   安全唤起 `gh auth login --web` 浏览器官方 OAuth；
//! - `POST /api/github/diagnostics`  采集并强制过双重隐私门禁脱敏的系统诊断快照；
//! - `POST /api/github/issue`        通过 `gh CLI` 一键创建 Issue，未登录/未安装时优雅降级为脱敏 Web 预填链接。

use crate::soul_gfx::{self, BlurSourceLayer, SdfSurfaceStyle};
use crate::theme::{active_palette, palette, scaled_px, type_scale};
use crate::ui_kit::{
    action_pill_button, block_card, bold_text, interactive_chip, modal_pop_anim_values, mono_meta,
    paint_icon, semantic_badge, status_beacon, toggle_pill_switch, IconKind,
};
use crate::ui_motion;
use egui::{
    vec2, Align, Align2, Color32, CornerRadius, FontId, Frame, Id, Key, Layout, Margin, Order,
    RichText, ScrollArea, Sense, Shape, Stroke, TextEdit, Ui,
};
use serde_json::Value;

/// 供 `--self-check` 零豆腐块审计的社区反馈弹窗静态中文文案清单。
#[allow(dead_code)]
pub const GITHUB_FEEDBACK_UI_LABELS: &[&str] = &[
    "社区反馈与提交 Issue",
    "零命令行门槛 · 强制双重隐私脱敏 · 支持 gh CLI 直提或浏览器预填",
    "GitHub CLI (gh) 连接态",
    "GitHub CLI 已就绪",
    "未检测到 GitHub CLI (gh)",
    "GitHub CLI 已安装 · 待授权登录",
    "刷新状态",
    "一键复制安装命令",
    "一键浏览器 OAuth 授权",
    "反馈分类",
    "Bug 反馈",
    "功能许愿",
    "主题建议",
    "使用疑问",
    "反馈标题",
    "问题描述与复现步骤",
    "附带脱敏系统诊断快照",
    "刷新诊断快照",
    "复制诊断快照",
    "隐私门禁已核验 · 零密钥/零私人路径",
    "隐私门禁待复核 · 请先刷新脱敏快照",
    "展开脱敏诊断预览",
    "收起脱敏诊断预览",
    "通过 gh CLI 一键创建 Issue",
    "生成脱敏预填 Issue 链接",
    "提交中...",
    "打开已创建 Issue",
    "打开脱敏预填提交页",
    "复制链接",
    "取消 (Esc)",
    "关闭",
];

/// 反馈 Issue 分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IssueCategory {
    #[default]
    Bug,
    Feature,
    Theme,
    Question,
}

impl IssueCategory {
    pub const ALL: [Self; 4] = [Self::Bug, Self::Feature, Self::Theme, Self::Question];

    pub fn api_key(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Feature => "feature",
            Self::Theme => "theme",
            Self::Question => "question",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Bug => "Bug 反馈",
            Self::Feature => "功能许愿",
            Self::Theme => "主题建议",
            Self::Question => "使用疑问",
        }
    }

    pub fn title_prefix(self) -> &'static str {
        match self {
            Self::Bug => "[Bug]",
            Self::Feature => "[Feature]",
            Self::Theme => "[Theme]",
            Self::Question => "[Question]",
        }
    }

    pub fn accent(self) -> Color32 {
        let tp = active_palette();
        match self {
            Self::Bug => tp.semantic_err,
            Self::Feature => tp.accent_primary,
            Self::Theme => tp.accent_highlight,
            Self::Question => tp.accent_secondary,
        }
    }
}

/// 社区反馈弹窗状态机（由主应用持有，后端异步响应直接回填）。
#[derive(Debug, Clone)]
pub struct GithubFeedbackState {
    pub open: bool,
    pub gh_installed: bool,
    pub gh_authenticated: bool,
    pub gh_version: String,
    pub gh_account: String,
    pub install_cmd: String,
    pub category: IssueCategory,
    pub title: String,
    pub body: String,
    pub include_diagnostics: bool,
    pub diagnostics_preview: String,
    pub diagnostics_clean: bool,
    pub diagnostics_blocked_secrets: usize,
    pub busy: bool,
    pub submitting: bool,
    pub notice: Option<(String, bool)>,
    pub last_issue_url: Option<String>,
    pub last_prefill_url: Option<String>,
    // 扩展辅助展示字段
    pub diagnostics_expanded: bool,
    pub diagnostics_redacted_privacy: usize,
    pub repo: String,
}

impl Default for GithubFeedbackState {
    fn default() -> Self {
        Self {
            open: false,
            gh_installed: false,
            gh_authenticated: false,
            gh_version: String::new(),
            gh_account: String::new(),
            install_cmd: "winget install --id GitHub.cli -e".to_string(),
            category: IssueCategory::Bug,
            title: String::new(),
            body: String::new(),
            include_diagnostics: true,
            diagnostics_preview: String::new(),
            diagnostics_clean: true,
            diagnostics_blocked_secrets: 0,
            busy: false,
            submitting: false,
            notice: None,
            last_issue_url: None,
            last_prefill_url: None,
            diagnostics_expanded: false,
            diagnostics_redacted_privacy: 0,
            repo: "cyanwell/dsh-agent-soul".to_string(),
        }
    }
}

impl GithubFeedbackState {
    /// 打开社区反馈弹窗。
    pub fn open_modal(&mut self) {
        self.open = true;
        self.notice = None;
    }

    /// 关闭社区反馈弹窗。
    #[allow(dead_code)]
    pub fn close_modal(&mut self) {
        self.open = false;
    }

    /// 消化 `GET /api/github/status` 或 `POST /api/github/install-hint` 返回的 JSON。
    pub fn apply_status_json(&mut self, v: &Value) {
        self.busy = false;
        if let Some(inst) = v.get("installed").and_then(Value::as_bool) {
            self.gh_installed = inst;
        }
        if let Some(auth) = v.get("authenticated").and_then(Value::as_bool) {
            self.gh_authenticated = auth;
        }
        if let Some(ver) = v.get("version").and_then(Value::as_str) {
            self.gh_version = ver.trim().to_string();
        } else if !self.gh_installed {
            self.gh_version.clear();
        }
        if let Some(acc) = v.get("account").and_then(Value::as_str) {
            self.gh_account = acc.trim().to_string();
        } else if !self.gh_authenticated {
            self.gh_account.clear();
        }
        if let Some(repo) = v
            .get("repo")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            self.repo = repo.trim().to_string();
        }
        if let Some(cmd) = v
            .get("installCommand")
            .and_then(Value::as_str)
            .or_else(|| {
                v.get("installGuide")
                    .and_then(|g| g.get("windows"))
                    .and_then(Value::as_str)
            })
            .filter(|s| !s.trim().is_empty())
        {
            self.install_cmd = cmd.trim().to_string();
        }
    }

    /// 消化 `POST /api/github/auth-login` 返回的 JSON。
    pub fn apply_auth_login_json(&mut self, v: &Value) {
        self.busy = false;
        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if let Some(inst) = v.get("installed").and_then(Value::as_bool) {
            self.gh_installed = inst;
        }
        if let Some(auth) = v.get("authenticated").and_then(Value::as_bool) {
            self.gh_authenticated = auth;
        }
        if let Some(acc) = v.get("account").and_then(Value::as_str) {
            self.gh_account = acc.trim().to_string();
        }
        let msg = v
            .get("hint")
            .and_then(Value::as_str)
            .or_else(|| v.get("error").and_then(Value::as_str))
            .unwrap_or(if ok {
                "已唤起 GitHub 官方浏览器 OAuth 授权，完成后请点击刷新状态。"
            } else {
                "唤起 GitHub CLI 授权登录失败。"
            });
        self.notice = Some((msg.to_string(), ok));
    }

    /// 消化 `POST /api/github/diagnostics` 返回的 JSON。
    pub fn apply_diagnostics_json(&mut self, v: &Value) {
        self.busy = false;
        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if let Some(md) = v.get("markdown").and_then(Value::as_str) {
            self.diagnostics_preview = md.to_string();
        }
        self.diagnostics_clean = v
            .get("verifiedClean")
            .and_then(Value::as_bool)
            .unwrap_or(ok);
        self.diagnostics_blocked_secrets = v
            .get("blockedSecretsCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        self.diagnostics_redacted_privacy = v
            .get("redactedPrivacyCount")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        if ok {
            let msg = if self.diagnostics_clean {
                format!(
                    "已刷新脱敏系统诊断快照（拦截凭据 {} 处 · 擦除隐私 {} 处）。",
                    self.diagnostics_blocked_secrets, self.diagnostics_redacted_privacy
                )
            } else {
                "诊断快照存在待复核项，请展开预览核对后再提交。".to_string()
            };
            self.notice = Some((msg, self.diagnostics_clean));
        } else {
            let err = v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("采集系统诊断快照失败");
            self.notice = Some((err.to_string(), false));
        }
    }

    /// 消化 `POST /api/github/issue` 返回的 JSON。
    pub fn apply_issue_submit_json(&mut self, v: &Value) {
        self.submitting = false;
        let ok = v.get("ok").and_then(Value::as_bool).unwrap_or(false);
        if !ok {
            let err = v
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("提交社区反馈失败，请稍后重试");
            self.notice = Some((err.to_string(), false));
            return;
        }
        let issue_url = v
            .get("issueUrl")
            .or_else(|| v.get("url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let prefill_url = v
            .get("prefillUrl")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        if let Some(n) = v.get("blockedSecretsCount").and_then(Value::as_u64) {
            self.diagnostics_blocked_secrets = n as usize;
        }
        self.last_issue_url = issue_url.clone();
        self.last_prefill_url = prefill_url.clone();

        if let Some(url) = issue_url {
            self.notice = Some((format!("Issue 已通过 gh CLI 成功创建: {url}"), true));
        } else if prefill_url.is_some() {
            let hint = v
                .get("hint")
                .and_then(Value::as_str)
                .unwrap_or("已生成脱敏预填 Issue 链接，点击下方按钮即可在浏览器一键提交。");
            self.notice = Some((hint.to_string(), true));
        } else {
            self.notice = Some(("反馈已提交完成。".to_string(), true));
        }
    }
}

/// 社区反馈弹窗对外动作枚举（交由主应用调用对应后端路由或系统能力）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GithubFeedbackAction {
    RefreshStatus,
    LaunchAuthLogin,
    CollectDiagnostics,
    SubmitIssue {
        title: String,
        body: String,
        category: IssueCategory,
        include_diagnostics: bool,
    },
    CopyDiagnostics,
    OpenUrl(String),
}

/// 渲染桌面端「反馈 / 提 Issue」居中悬浮协作弹窗。
///
/// - 使用半透明深浅自适应柔焦遮罩 + `egui::Area` 居中悬浮卡片；
/// - 支持 `Esc` 键或点击遮罩快捷关闭；
/// - 全部文案零 Emoji / 零生僻符号，全部字号 `>= 11.0px`。
pub fn render_github_feedback_modal(
    ctx: &egui::Context,
    state: &mut GithubFeedbackState,
    elapsed: f32,
) -> Option<GithubFeedbackAction> {
    let pop_t = ui_motion::animate_bool(
        ctx,
        Id::new("github_feedback_modal_pop"),
        state.open,
        0.16,
    );
    if !state.open && pop_t <= 0.01 {
        return None;
    }

    if state.open && !state.submitting && ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.open = false;
        return None;
    }

    let (modal_opacity, modal_scale, modal_dy) = modal_pop_anim_values(pop_t);
    let tp = active_palette();
    let screen = ctx.screen_rect();
    let base_w = 680.0_f32.min((screen.width() - 36.0).max(360.0));
    let modal_w = (base_w * modal_scale).max(340.0);
    let content_w = (modal_w - 40.0).max(280.0);
    let max_body_h = (screen.height() - 120.0).max(320.0);

    let mut action: Option<GithubFeedbackAction> = None;
    let mut close_requested = false;

    // 1. 全屏半透明深浅自适应柔焦遮罩
    egui::Area::new(Id::new("github_feedback_modal_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(state.open)
        .show(ctx, |ui| {
            let (bg_r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            soul_gfx::paint_rack_focus_backdrop_alpha(ui.painter(), bg_r, &tp, modal_opacity);
            if resp.clicked() && state.open && !state.submitting {
                close_requested = true;
            }
        });

    // 2. 居中悬浮协作弹窗主卡
    egui::Area::new(Id::new("github_feedback_modal_card"))
        .order(Order::Tooltip)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, -6.0 + modal_dy))
        .constrain_to(screen)
        .interactable(state.open)
        .show(ctx, |ui| {
            ui.multiply_opacity(modal_opacity);
            ui.set_min_width(modal_w);
            ui.set_max_width(modal_w);

            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_min_width(content_w);
                    ui.set_max_width(content_w);

                    // 顶栏：标题 + 仓库标签 + 关闭按钮
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        let cr = CornerRadius::same(if tp.use_chamfer { 4 } else { 8 });
                        ui.painter().rect_filled(
                            ir,
                            cr,
                            palette::mix_color(tp.surface_2, tp.accent_primary, 0.16, 232),
                        );
                        ui.painter().rect_stroke(
                            ir,
                            cr,
                            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 138)),
                            egui::StrokeKind::Inside,
                        );
                        paint_icon(
                            ui.painter(),
                            ir.center(),
                            15.0,
                            IconKind::FederationMesh,
                            tp.accent_primary,
                            elapsed,
                        );
                        let title_max_w = (content_w - 118.0).max(180.0);
                        ui.vertical(|ui| {
                            ui.set_max_width(title_max_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal_wrapped(|ui| {
                                ui.label(bold_text(
                                    "社区反馈与提交 Issue",
                                    type_scale::SUBTITLE,
                                    tp.text_primary,
                                ));
                                if !state.repo.trim().is_empty() {
                                    semantic_badge(ui, &tp, &state.repo, tp.accent_secondary);
                                }
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(
                                        "零命令行门槛 · 强制双重隐私脱敏 · 支持 gh CLI 直提或浏览器预填",
                                    )
                                    .size(type_scale::MICRO)
                                    .color(tp.text_secondary),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Close),
                                "关闭",
                                tp.text_secondary,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !state.submitting
                            {
                                close_requested = true;
                            }
                        });
                    });

                    ui.add_space(10.0);

                    ScrollArea::vertical()
                        .id_salt("github_feedback_modal_scroll")
                        .max_height(max_body_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_max_width(content_w);

                            // ── 区块 A：GitHub CLI (gh) 连接态卡片 ──────────────
                            render_gh_connection_card(ui, &tp, state, elapsed, &mut action);
                            ui.add_space(10.0);

                            // ── 区块 B：分类胶囊 + 标题 + 问题描述 ──────────────
                            block_card(ui, &tp, Some(state.category.accent()), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(bold_text(
                                        "反馈分类",
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    ui.add_space(6.0);
                                    for cat in IssueCategory::ALL {
                                        let active = state.category == cat;
                                        if interactive_chip(
                                            ui,
                                            &tp,
                                            cat.label_zh(),
                                            active,
                                            cat.accent(),
                                        )
                                        .clicked()
                                        {
                                            state.category = cat;
                                        }
                                    }
                                });

                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.label(bold_text(
                                        "反馈标题",
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    semantic_badge(
                                        ui,
                                        &tp,
                                        state.category.title_prefix(),
                                        state.category.accent(),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let cnt = state.title.chars().count();
                                        let col = if cnt > 160 {
                                            tp.semantic_err
                                        } else {
                                            tp.text_muted
                                        };
                                        ui.label(mono_meta(
                                            format!("{cnt} / 160"),
                                            type_scale::MICRO,
                                            col,
                                        ));
                                    });
                                });
                                ui.add_space(4.0);
                                ui.add_sized(
                                    vec2(ui.available_width(), 32.0),
                                    TextEdit::singleline(&mut state.title)
                                        .font(FontId::proportional(scaled_px(type_scale::BODY)))
                                        .hint_text("用一句话描述遇到的问题或希望新增的能力..."),
                                );

                                ui.add_space(10.0);
                                ui.label(bold_text(
                                    "问题描述与复现步骤",
                                    type_scale::CAPTION,
                                    tp.text_primary,
                                ));
                                ui.add_space(4.0);
                                ui.add(
                                    TextEdit::multiline(&mut state.body)
                                        .desired_width(ui.available_width())
                                        .desired_rows(5)
                                        .font(FontId::proportional(scaled_px(type_scale::CAPTION)))
                                        .hint_text(
                                            "可描述当前操作路径、预期行为与实际现象；如不慎粘贴敏感路径或 Key，后端会自动脱敏拦截。",
                                        ),
                                );
                            });

                            ui.add_space(10.0);

                            // ── 区块 C：脱敏系统诊断快照开关与可折叠预览 ──────────
                            render_diagnostics_card(ui, &tp, state, elapsed, &mut action);

                            // ── 区块 D：反馈提示与提交结果链接卡片 ──────────────
                            if let Some((msg, ok)) = state.notice.as_ref() {
                                ui.add_space(10.0);
                                let col = if *ok { tp.semantic_ok } else { tp.semantic_err };
                                Frame::NONE
                                    .fill(palette::mix_color(tp.surface_2, col, 0.14, 232))
                                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(col, 165)))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(12, 8))
                                    .show(ui, |ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            let (ir, _) = ui.allocate_exact_size(
                                                vec2(16.0, 16.0),
                                                Sense::hover(),
                                            );
                                            paint_icon(
                                                ui.painter(),
                                                ir.center(),
                                                14.0,
                                                if *ok {
                                                    IconKind::Check
                                                } else {
                                                    IconKind::Warn
                                                },
                                                col,
                                                elapsed,
                                            );
                                            ui.label(
                                                RichText::new(msg)
                                                    .size(type_scale::CAPTION)
                                                    .color(tp.text_primary),
                                            );
                                        });
                                    });
                            }

                            let result_url = state
                                .last_issue_url
                                .as_ref()
                                .map(|u| (u.clone(), true))
                                .or_else(|| {
                                    state
                                        .last_prefill_url
                                        .as_ref()
                                        .map(|u| (u.clone(), false))
                                });
                            if let Some((url_owned, is_direct)) = result_url {
                                ui.add_space(10.0);
                                let accent = if is_direct {
                                    tp.semantic_ok
                                } else {
                                    tp.accent_secondary
                                };
                                block_card(ui, &tp, Some(accent), |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            if is_direct {
                                                "Issue 已创建"
                                            } else {
                                                "脱敏预填链接就绪"
                                            },
                                            accent,
                                        );
                                        ui.label(mono_meta(
                                            truncate_display(&url_owned, 58),
                                            type_scale::MICRO,
                                            tp.text_secondary,
                                        ));
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Galaxy),
                                            if is_direct {
                                                "打开已创建 Issue"
                                            } else {
                                                "打开脱敏预填提交页"
                                            },
                                            accent,
                                            true,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            action =
                                                Some(GithubFeedbackAction::OpenUrl(url_owned.clone()));
                                        }
                                        if action_pill_button(
                                            ui,
                                            Some(IconKind::Layers),
                                            "复制链接",
                                            tp.text_secondary,
                                            false,
                                            elapsed,
                                        )
                                        .clicked()
                                        {
                                            ui.ctx().copy_text(url_owned);
                                            state.notice = Some((
                                                "已复制 Issue 链接到剪贴板。".to_string(),
                                                true,
                                            ));
                                        }
                                    });
                                });
                            }
                        });

                    ui.add_space(12.0);

                    // ── 底栏提交按钮区 ──────────────────────────────────────────
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("提交前强制执行双重隐私门禁脱敏 · 绝不上传凭据与本机路径")
                                .size(type_scale::MICRO)
                                .color(tp.text_muted),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let direct_ready = state.gh_installed && state.gh_authenticated;
                            let submit_label = if state.submitting {
                                "提交中..."
                            } else if direct_ready {
                                "通过 gh CLI 一键创建 Issue"
                            } else {
                                "生成脱敏预填 Issue 链接"
                            };
                            let submit_accent = if direct_ready {
                                tp.semantic_ok
                            } else {
                                tp.accent_primary
                            };
                            if action_pill_button(
                                ui,
                                Some(if direct_ready {
                                    IconKind::Check
                                } else {
                                    IconKind::Sparkles
                                }),
                                submit_label,
                                submit_accent,
                                !state.submitting,
                                elapsed,
                            )
                            .clicked()
                                && !state.submitting
                            {
                                let clean_title = state.title.trim().to_string();
                                if clean_title.is_empty() {
                                    state.notice = Some((
                                        "请先填写简洁的反馈标题（1-160 字符）。".to_string(),
                                        false,
                                    ));
                                } else if clean_title.chars().count() > 160 {
                                    state.notice = Some((
                                        "反馈标题请控制在 160 字符以内。".to_string(),
                                        false,
                                    ));
                                } else {
                                    state.submitting = true;
                                    state.notice = None;
                                    action = Some(GithubFeedbackAction::SubmitIssue {
                                        title: clean_title,
                                        body: state.body.trim().to_string(),
                                        category: state.category,
                                        include_diagnostics: state.include_diagnostics,
                                    });
                                }
                            }

                            if action_pill_button(
                                ui,
                                None,
                                "取消 (Esc)",
                                tp.text_secondary,
                                false,
                                elapsed,
                            )
                            .clicked()
                                && !state.submitting
                            {
                                close_requested = true;
                            }
                        });
                    });
                });

            let mut style = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_elevated),
                Some(tp.accent_primary),
                None,
                true,
                None,
            );
            style.blur_layer = BlurSourceLayer::L2ModalRackFocus;
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), bg_slot, inner.response.rect, &style);
        });

    if close_requested {
        state.open = false;
    }

    action
}

fn render_gh_connection_card(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    state: &mut GithubFeedbackState,
    elapsed: f32,
    action: &mut Option<GithubFeedbackAction>,
) {
    let accent = if state.gh_installed && state.gh_authenticated {
        tp.semantic_ok
    } else if state.gh_installed {
        tp.semantic_warn
    } else {
        tp.accent_secondary
    };

    block_card(ui, tp, Some(accent), |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(bold_text(
                "GitHub CLI (gh) 连接态",
                type_scale::CAPTION,
                tp.text_primary,
            ));
            ui.add_space(6.0);
            if state.gh_installed && state.gh_authenticated {
                status_beacon(ui, "GitHub CLI 已就绪", tp.semantic_ok, true, elapsed);
                if !state.gh_version.trim().is_empty() {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("gh v{}", state.gh_version.trim()),
                        tp.accent_secondary,
                    );
                }
                if !state.gh_account.trim().is_empty() {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("@{}", state.gh_account.trim()),
                        tp.semantic_ok,
                    );
                }
            } else if state.gh_installed {
                status_beacon(
                    ui,
                    "GitHub CLI 已安装 · 待授权登录",
                    tp.semantic_warn,
                    false,
                    elapsed,
                );
                if !state.gh_version.trim().is_empty() {
                    semantic_badge(
                        ui,
                        tp,
                        &format!("gh v{}", state.gh_version.trim()),
                        tp.accent_secondary,
                    );
                }
            } else {
                status_beacon(
                    ui,
                    "未检测到 GitHub CLI (gh)",
                    tp.accent_secondary,
                    false,
                    elapsed,
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    if state.busy { "探测中..." } else { "刷新状态" },
                    tp.accent_secondary,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.busy
                {
                    state.busy = true;
                    *action = Some(GithubFeedbackAction::RefreshStatus);
                }
            });
        });

        if !state.gh_installed {
            ui.add_space(8.0);
            let cmd = if state.install_cmd.trim().is_empty() {
                "winget install --id GitHub.cli -e".to_string()
            } else {
                state.install_cmd.trim().to_string()
            };
            Frame::NONE
                .fill(palette::with_alpha(tp.code_bg, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(mono_meta(&cmd, type_scale::CAPTION, tp.code_text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if action_pill_button(
                                ui,
                                Some(IconKind::Layers),
                                "一键复制安装命令",
                                tp.accent_primary,
                                false,
                                elapsed,
                            )
                            .clicked()
                            {
                                ui.ctx().copy_text(cmd.clone());
                                state.notice = Some((
                                    "已复制安装命令到剪贴板，在终端执行后点击刷新状态即可。".to_string(),
                                    true,
                                ));
                            }
                        });
                    });
                });
            ui.add_space(4.0);
            ui.label(
                RichText::new("未安装 gh 也可直接提交：系统将自动生成脱敏预填链接在浏览器打开。")
                    .size(type_scale::MICRO)
                    .color(tp.text_muted),
            );
        } else if !state.gh_authenticated {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::ArkShield),
                    "一键浏览器 OAuth 授权",
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.busy
                {
                    state.busy = true;
                    *action = Some(GithubFeedbackAction::LaunchAuthLogin);
                }
                ui.label(
                    RichText::new("仅唤起官方浏览器 OAuth，AgentSoul 绝不触碰密码或明文 Token。")
                        .size(type_scale::MICRO)
                        .color(tp.text_secondary),
                );
            });
        }
    });
}

fn render_diagnostics_card(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    state: &mut GithubFeedbackState,
    elapsed: f32,
    action: &mut Option<GithubFeedbackAction>,
) {
    let shield_col = if state.diagnostics_clean {
        tp.semantic_ok
    } else {
        tp.semantic_warn
    };

    block_card(ui, tp, Some(shield_col), |ui| {
        ui.horizontal_wrapped(|ui| {
            toggle_pill_switch(
                ui,
                &mut state.include_diagnostics,
                "附带脱敏系统诊断快照",
                tp.accent_secondary,
            );
            ui.add_space(6.0);
            semantic_badge(
                ui,
                tp,
                if state.diagnostics_clean {
                    "隐私门禁已核验 · 零密钥/零私人路径"
                } else {
                    "隐私门禁待复核 · 请先刷新脱敏快照"
                },
                shield_col,
            );
            if state.diagnostics_blocked_secrets > 0 {
                semantic_badge(
                    ui,
                    tp,
                    &format!("已拦截敏感凭据 {} 处", state.diagnostics_blocked_secrets),
                    tp.semantic_warn,
                );
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                if state.busy {
                    "采集中..."
                } else {
                    "刷新诊断快照"
                },
                tp.accent_secondary,
                false,
                elapsed,
            )
            .clicked()
                && !state.busy
            {
                state.busy = true;
                *action = Some(GithubFeedbackAction::CollectDiagnostics);
            }

            if !state.diagnostics_preview.trim().is_empty()
                && action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "复制诊断快照",
                    tp.text_secondary,
                    false,
                    elapsed,
                )
                .clicked()
            {
                ui.ctx().copy_text(state.diagnostics_preview.clone());
                state.notice = Some(("已复制脱敏诊断快照到剪贴板。".to_string(), true));
                *action = Some(GithubFeedbackAction::CopyDiagnostics);
            }

            let fold_lbl = if state.diagnostics_expanded {
                "收起脱敏诊断预览"
            } else {
                "展开脱敏诊断预览"
            };
            if interactive_chip(
                ui,
                tp,
                fold_lbl,
                state.diagnostics_expanded,
                tp.accent_primary,
            )
            .clicked()
            {
                state.diagnostics_expanded = !state.diagnostics_expanded;
            }
        });

        if state.diagnostics_expanded {
            ui.add_space(8.0);
            let preview_text = if state.diagnostics_preview.trim().is_empty() {
                "尚未拉取诊断快照，请点击「刷新诊断快照」查看将要附带的脱敏内容。".to_string()
            } else {
                state.diagnostics_preview.clone()
            };
            Frame::NONE
                .fill(palette::with_alpha(tp.code_bg, 224))
                .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 180)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("github_feedback_diag_preview_scroll")
                        .max_height(148.0)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(mono_meta(
                                    preview_text,
                                    type_scale::MICRO,
                                    tp.code_text,
                                ))
                                .wrap(),
                            );
                        });
                });
        }
    });
}

fn truncate_display(s: &str, max_chars: usize) -> String {
    let mut it = s.chars();
    let taken: String = it.by_ref().take(max_chars).collect();
    if it.next().is_some() {
        format!("{taken}...")
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{set_active_theme, ThemeId};
    use crate::ui_kit::check_text_no_tofu_symbols;
    use serde_json::json;

    #[test]
    fn test_github_feedback_labels_and_source_zero_tofu() {
        for lbl in GITHUB_FEEDBACK_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(lbl),
                "GITHUB_FEEDBACK_UI_LABELS 包含易乱码字符: {lbl}"
            );
        }
        for cat in IssueCategory::ALL {
            assert!(check_text_no_tofu_symbols(cat.label_zh()));
        }
        let src = include_str!("github_feedback_ui.rs");
        for (line_no, line) in src.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            assert!(
                check_text_no_tofu_symbols(line),
                "github_feedback_ui.rs 第 {} 行检出易乱码符号: {}",
                line_no + 1,
                trimmed
            );
        }
    }

    #[test]
    fn test_github_feedback_state_json_adapters() {
        let mut st = GithubFeedbackState::default();
        st.apply_status_json(&json!({
            "ok": true,
            "installed": true,
            "version": "2.65.0",
            "authenticated": true,
            "account": "octocat",
            "repo": "cyanwell/dsh-agent-soul",
            "installGuide": { "windows": "winget install --id GitHub.cli -e" }
        }));
        assert!(st.gh_installed && st.gh_authenticated);
        assert_eq!(st.gh_version, "2.65.0");
        assert_eq!(st.gh_account, "octocat");

        st.apply_diagnostics_json(&json!({
            "ok": true,
            "markdown": "### AgentSoul Diagnostics (Sanitized)\n- OS: win32",
            "verifiedClean": true,
            "blockedSecretsCount": 1,
            "redactedPrivacyCount": 2
        }));
        assert!(st.diagnostics_clean);
        assert_eq!(st.diagnostics_blocked_secrets, 1);
        assert_eq!(st.diagnostics_redacted_privacy, 2);

        st.apply_issue_submit_json(&json!({
            "ok": true,
            "mode": "web-fallback",
            "prefillUrl": "https://github.com/cyanwell/dsh-agent-soul/issues/new?title=test"
        }));
        assert!(st.last_prefill_url.is_some());
    }

    #[test]
    fn test_github_feedback_modal_headless_render_all_themes() {
        let ctx = egui::Context::default();
        crate::theme::apply_theme_for(&ctx, crate::theme::active_theme());
        let mut st = GithubFeedbackState::default();
        st.open = true;
        st.diagnostics_expanded = true;
        st.diagnostics_preview = "### AgentSoul Diagnostics\n- OS: win32".to_string();

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let out = ctx.run(egui::RawInput::default(), |ctx| {
                let _ = render_github_feedback_modal(ctx, &mut st, 1.0);
            });
            assert!(
                !out.shapes.is_empty(),
                "theme {:?} github feedback modal rendered empty",
                theme
            );
        }
        set_active_theme(ThemeId::AbyssalBiolume);
    }
}
