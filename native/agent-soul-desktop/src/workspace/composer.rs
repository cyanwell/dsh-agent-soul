//! `workspace/composer.rs` —— Antigravity 级多行自适应超级输入舱。
//!
//! 核心能力：
//! - 多行自适应高度 `56..220px`（`Enter` 发送，`Shift+Enter` 换行，`Ctrl+V` 异步贴图）；
//! - **拖拽文件/图片落入**：拖入图片自动编码加入 `pending_images` 真圆角缩略图（**单击即开**画廊/灯箱）；拖入文本或源码文件自动生成彩色 `@file` 上下文微胶囊并在发送时附带引用上下文；
//! - **`/` Slash 命令浮窗**：输入 `/` 自动弹出快捷命令浮窗（`/plan` `/team` `/cognitive` `/compact` `/rig` `/clear`），点击或回车即时触发；
//! - **`@` 上下文提及浮窗与彩色微胶囊**：输入 `@` 弹出快速提及菜单（`@echo` `@ledger` `@memory` `@team` `@file`），选中后转为可一键删除的彩色微胶囊；
//! - **流式期双轨操作**：支持「加入排队 (Queue)」在回合结束自动接续发送，或「立即插话 (Steer)」即时向运行中的 Harness 纠偏。

use crate::chat_panel::{PendingImage, StepBudget, MAX_PENDING_IMAGES, MAX_SINGLE_IMAGE_BYTES};
use crate::models::ContextVitalsResponse;
use crate::soul_gfx::{self, BlurSourceLayer, ClipShape, SdfSurfaceStyle};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId};
use crate::ui_assets::paint_rounded_image;
use crate::ui_kit::{
    action_pill_button, bold_text, interactive_chip, kbd_chip, mono_meta,
    paint_themed_control_surface, semantic_badge, ControlRole, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui,
};
use std::path::Path;

/// 彩色 `@` 上下文微胶囊条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MentionChip {
    pub kind: String, // "echo" | "ledger" | "memory" | "team" | "file"
    pub label: String,
    pub payload: String,
}

impl MentionChip {
    pub fn color(&self) -> Color32 {
        let tp = active_palette();
        match self.kind.as_str() {
            "echo" => tp.accent_secondary,
            "ledger" => tp.accent_highlight,
            "memory" => tp.semantic_ok,
            "team" => tp.seal_red,
            "file" => tp.accent_primary,
            _ => tp.text_secondary,
        }
    }
}

/// 实时补充（现在告诉它）真实投递回执状态机。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SteeringState {
    #[default]
    Idle,
    Pending {
        target: String,
        text: String,
        sent_at: String,
    },
    Acked {
        target: String,
        acked_at: String,
    },
    Failed {
        target: String,
        draft: String,
        reason: String,
    },
}

impl SteeringState {
    pub fn mark_pending(
        &mut self,
        target: impl Into<String>,
        text: impl Into<String>,
        sent_at: impl Into<String>,
    ) {
        *self = Self::Pending {
            target: target.into(),
            text: text.into(),
            sent_at: sent_at.into(),
        };
    }

    pub fn mark_acked(&mut self, acked_at: impl Into<String>) {
        let target = match self {
            Self::Pending { target, .. } | Self::Failed { target, .. } => target.clone(),
            Self::Acked { target, .. } => target.clone(),
            Self::Idle => "当前会话".to_string(),
        };
        *self = Self::Acked {
            target,
            acked_at: acked_at.into(),
        };
    }

    pub fn mark_failed(&mut self, reason: impl Into<String>) {
        let (target, draft) = match self {
            Self::Pending { target, text, .. } => (target.clone(), text.clone()),
            Self::Failed { target, draft, .. } => (target.clone(), draft.clone()),
            Self::Acked { target, .. } => (target.clone(), String::new()),
            Self::Idle => ("当前会话".to_string(), String::new()),
        };
        *self = Self::Failed {
            target,
            draft,
            reason: reason.into(),
        };
    }

    pub fn take_retry_payload(&mut self) -> Option<(String, String)> {
        if let Self::Failed { target, draft, .. } = self {
            if draft.trim().is_empty() {
                return None;
            }
            let payload = (target.clone(), draft.clone());
            *self = Self::Idle;
            Some(payload)
        } else {
            None
        }
    }

    pub fn display_status(&self) -> Option<String> {
        match self {
            Self::Idle => None,
            Self::Pending { target, .. } => {
                Some(format!("已发给 {target}，正在等它接收…"))
            }
            Self::Acked { target, .. } => Some(format!("{target} 已收到")),
            Self::Failed { target, reason, .. } => {
                Some(format!("发给 {target} 失败：{reason}"))
            }
        }
    }

    #[cfg(test)]
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }
}

/// 超级输入舱动作回传。
#[derive(Debug, Clone)]
pub enum ComposerAction {
    SendNow(String),
    QueueMessage(String),
    SteerNow(String),
    RetrySteer,
    RestoreFailedSteerToInput,
    DismissSteeringStatus,
    OpenConnectModel,
    AbortTurn,
    ExecuteSlash(String),
    TriggerPasteImage,
    OpenVisionModelSettings,
    TriggerHuanqi,
    RemovePendingImage(usize),
    OpenPendingImage(usize),
    ToggleModelPicker,
    CycleStepBudget,
    TriggerCompact,
    OpenPromptPreview,
    EditQueued(usize),
    RemoveQueued(usize),
    ClearQueue,
    DroppedImageBytes { media_type: String, bytes: Vec<u8> },
    ShowNotice { text: String, ok: bool },
}

/// 输入舱附加状态（提及胶囊、排队队列、弹窗标记、IME 与剪贴板贴图防抖）。
#[derive(Debug, Default, Clone)]
pub struct ComposerUiState {
    pub mentions: Vec<MentionChip>,
    pub drag_hover_active: bool,
    pub vision_gate_warning: Option<String>,
    pub steering_state: SteeringState,
    pub ime_composing: bool,
    pub ime_suppress_enter_until: Option<std::time::Instant>,
    pub ctrl_v_was_down: bool,
    pub last_text_paste_at: Option<std::time::Instant>,
}

fn should_consume_ime_backspace(composer_focused: bool, ime_composing: bool) -> bool {
    composer_focused && ime_composing
}

#[cfg(target_os = "windows")]
#[inline]
fn is_vk_v_pressed() -> bool {
    extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }
    // 0x56 = 'V'
    unsafe { (GetAsyncKeyState(0x56) as u16 & 0x8000) != 0 }
}

impl ComposerUiState {
    /// 将已选 `@` 上下文微胶囊格式化拼接到发送文本前。
    pub fn compose_with_mentions(&mut self, raw: &str) -> String {
        if self.mentions.is_empty() {
            return raw.trim().to_string();
        }
        let mut prefix = String::new();
        for chip in self.mentions.drain(..) {
            prefix.push_str(&format!(
                "[上下文 @{} · {}] {}\n",
                chip.kind, chip.label, chip.payload
            ));
        }
        let body = raw.trim();
        if body.is_empty() {
            prefix.trim().to_string()
        } else {
            format!("{prefix}\n{body}")
        }
    }
}

const SLASH_ITEMS: &[(&str, &str, &str)] = &[
    ("/plan", "进入规划模式，拆解步骤与审阅方案", "规划"),
    (
        "/team",
        "切至原生智能体团队指挥台 (Swarm x Committee)",
        "团队",
    ),
    ("/cognitive", "切至原生认知哨兵 (DejaVu x HMM)", "认知"),
    ("/compact", "对当前会话执行换气上下文整理", "换气"),
    ("/rig", "展开右翼 SoulRig 灵境宽舞台", "灵境"),
    ("/clear", "新建空白对话会话", "新建"),
];

const MENTION_ITEMS: &[(&str, &str, &str)] = &[
    ("echo", "ECHO 记忆库", "优先结合 ECHO FTS5 + 图记忆原文回答"),
    (
        "ledger",
        "《墨》账本",
        "引用 SQLite mo_ledger 中的长期事实与约定",
    ),
    ("memory", "既视感认知", "结合当前 HMM 认知态与既视感认识卡"),
    ("team", "团队上下文", "汇总当前活跃 Swarm / Committee 进度"),
];

/// 渲染多行自适应 `56..220px` 超级输入舱。
#[allow(clippy::too_many_arguments)]
pub fn render_composer(
    ui: &mut Ui,
    input_text: &mut String,
    pending_images: &[PendingImage],
    composer_state: &mut ComposerUiState,
    queued: &[super::DeferredTurn],
    streaming: bool,
    steer_busy: bool,
    abort_busy: bool,
    compact_busy: bool,
    read_only_archived: bool,
    model_label: &str,
    model_supports_vision: Option<bool>,
    context_vitals: Option<&ContextVitalsResponse>,
    huanqi_busy: bool,
    step_budget: StepBudget,
    target_label: &str,
    disconnected_reason: Option<&str>,
    elapsed: f32,
) -> Vec<ComposerAction> {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let mut actions = Vec::new();

    if model_supports_vision == Some(true) {
        composer_state.vision_gate_warning = None;
    }

    // 0. 拖放文件 / 图片检测（来自 OS 拖拽到主窗口）
    let hovering_files = ui.ctx().input(|i| !i.raw.hovered_files.is_empty());
    composer_state.drag_hover_active = hovering_files;
    let dropped_files = ui.ctx().input(|i| i.raw.dropped_files.clone());
    if !dropped_files.is_empty() && !read_only_archived {
        for f in dropped_files {
            if let Some(path) = f.path {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                let is_img = matches!(
                    ext.as_str(),
                    "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
                );
                if is_img && model_supports_vision == Some(false) {
                    composer_state.vision_gate_warning = Some(format!(
                        "当前模型「{model_label}」尚未开启多模态图片识别，已温和拦截发图以避免上游报错。"
                    ));
                } else {
                    handle_dropped_path(&path, pending_images.len(), composer_state, &mut actions);
                }
            } else if let Some(bytes) = f.bytes {
                let name = f.name.to_ascii_lowercase();
                if name.ends_with(".png")
                    || name.ends_with(".jpg")
                    || name.ends_with(".jpeg")
                    || name.ends_with(".webp")
                {
                    if model_supports_vision == Some(false) {
                        composer_state.vision_gate_warning = Some(format!(
                            "当前模型「{model_label}」尚未开启多模态图片识别，已温和拦截发图以避免上游报错。"
                        ));
                    } else {
                        let mt = if name.ends_with(".jpg") || name.ends_with(".jpeg") {
                            "image/jpeg"
                        } else if name.ends_with(".webp") {
                            "image/webp"
                        } else {
                            "image/png"
                        };
                        actions.push(ComposerAction::DroppedImageBytes {
                            media_type: mt.to_string(),
                            bytes: bytes.to_vec(),
                        });
                    }
                }
            }
        }
    }

    // 0b. 服务断连提示条（保留草稿并提供直达「连接模型」入口）
    if let Some(reason) = disconnected_reason.filter(|r| !r.trim().is_empty()) {
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                tp.semantic_warn,
                0.12,
                236,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.semantic_warn, 165),
            ))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    semantic_badge(ui, &tp, "服务未连接", tp.semantic_warn);
                    ui.label(
                        RichText::new(format!("{reason}（草稿已保留）"))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if interactive_chip(ui, &tp, "连接模型", true, tp.accent_primary).clicked()
                        {
                            actions.push(ComposerAction::OpenConnectModel);
                        }
                    });
                });
            });
        ui.add_space(5.0);
    }

    // 0c. 「现在告诉它」真实未达回执状态条（Pending / Acked / Failed 一键重试）
    if let Some(status_text) = composer_state.steering_state.display_status() {
        let (st_col, is_failed, is_acked) = match &composer_state.steering_state {
            SteeringState::Pending { .. } => (tp.semantic_info, false, false),
            SteeringState::Acked { .. } => (tp.semantic_ok, false, true),
            SteeringState::Failed { .. } => (tp.semantic_err, true, false),
            SteeringState::Idle => (tp.text_muted, false, false),
        };
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, st_col, 0.12, 234))
            .stroke(Stroke::new(1.0_f32, palette::with_alpha(st_col, 165)))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    semantic_badge(
                        ui,
                        &tp,
                        if is_failed {
                            "补充未送达"
                        } else if is_acked {
                            "已收到"
                        } else {
                            "等待接收"
                        },
                        st_col,
                    );
                    ui.label(
                        RichText::new(status_text)
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            actions.push(ComposerAction::DismissSteeringStatus);
                        }
                        if is_failed {
                            if crate::ui_kit::micro_pill_button(
                                ui,
                                "放回输入框",
                                tp.accent_secondary,
                                false,
                            )
                            .clicked()
                            {
                                actions.push(ComposerAction::RestoreFailedSteerToInput);
                            }
                            if interactive_chip(ui, &tp, "一键重试", true, tp.accent_primary)
                                .clicked()
                            {
                                actions.push(ComposerAction::RetrySteer);
                            }
                        }
                    });
                });
            });
        ui.add_space(5.0);
    }

    // 1. 排队等待消息队列预览条（本轮后发送 · 可改可撤）
    if !queued.is_empty() {
        let q_slot = ui.painter().add(Shape::Noop);
        let q_inner = Frame::NONE
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        format!("本轮后发送队列 ({} 条 · 结束后自动发往 {target_label})", queued.len()),
                        type_scale::MICRO,
                        tp.accent_highlight,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "全部撤回", tp.semantic_warn, false)
                            .clicked()
                        {
                            actions.push(ComposerAction::ClearQueue);
                        }
                    });
                });
                ui.add_space(3.0);
                let mut edit_idx = None;
                let mut remove_idx = None;
                for (qi, qm) in queued.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(mono_meta(
                            format!(
                                "{}. {}{}",
                                qi + 1,
                                qm.text.chars().take(50).collect::<String>(),
                                if qm.images.is_empty() {
                                    String::new()
                                } else {
                                    format!(" · {} 张图", qm.images.len())
                                }
                            ),
                            type_scale::MICRO,
                            tp.text_secondary,
                        ));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if crate::ui_kit::micro_pill_button(
                                ui,
                                "撤回",
                                tp.semantic_warn,
                                false,
                            )
                            .clicked()
                            {
                                remove_idx = Some(qi);
                            }
                            if crate::ui_kit::micro_pill_button(
                                ui,
                                "修改",
                                tp.accent_secondary,
                                false,
                            )
                            .clicked()
                            {
                                edit_idx = Some(qi);
                            }
                        });
                    });
                }
                if let Some(ei) = edit_idx {
                    actions.push(ComposerAction::EditQueued(ei));
                } else if let Some(ri) = remove_idx {
                    actions.push(ComposerAction::RemoveQueued(ri));
                }
            });
        let q_st = SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(palette::mix_color(
                tp.surface_2,
                tp.accent_highlight,
                0.08,
                226,
            )),
            Some(tp.accent_highlight),
            Some(tp.accent_highlight),
            false,
            None,
        );
        soul_gfx::paint_sdf_surface_into_slot(ui.painter(), q_slot, q_inner.response.rect, &q_st);
        ui.add_space(5.0);
    }

    // 2. `/` Slash 命令自动浮窗
    let trimmed = input_text.trim();
    if trimmed.starts_with('/') && !trimmed.contains('\n') && !trimmed.contains(' ') {
        let q = trimmed.to_ascii_lowercase();
        let matched: Vec<_> = SLASH_ITEMS
            .iter()
            .filter(|(cmd, desc, _)| cmd.starts_with(&q) || desc.to_lowercase().contains(&q[1..]))
            .collect();
        if !matched.is_empty() {
            let sl_slot = ui.painter().add(Shape::Noop);
            let sl_inner = Frame::NONE.inner_margin(Margin::same(9)).show(ui, |ui| {
                ui.label(mono_meta(
                    "Slash 快捷命令 (点击或回车执行)",
                    type_scale::MICRO,
                    tp.accent_primary,
                ));
                ui.add_space(4.0);
                for &&(cmd, desc, tag) in &matched {
                    let resp = ui
                        .horizontal(|ui| {
                            semantic_badge(ui, &tp, cmd, tp.accent_primary);
                            ui.label(
                                RichText::new(desc)
                                    .size(type_scale::CAPTION)
                                    .color(tp.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(mono_meta(tag, type_scale::MICRO, tp.text_muted));
                            });
                        })
                        .response
                        .interact(Sense::click());
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        input_text.clear();
                        actions.push(ComposerAction::ExecuteSlash(cmd.to_string()));
                    }
                }
            });
            let sl_st = SdfSurfaceStyle::from_theme(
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
                sl_slot,
                sl_inner.response.rect,
                &sl_st,
            );
            ui.add_space(5.0);
        }
    }

    // 3. `@` 上下文提及浮窗
    if let Some(at_pos) = input_text.rfind('@') {
        let after_at = &input_text[at_pos + 1..];
        let valid_prefix = at_pos == 0
            || input_text[..at_pos]
                .chars()
                .last()
                .is_some_and(char::is_whitespace);
        if valid_prefix
            && !after_at.contains(' ')
            && !after_at.contains('\n')
            && after_at.len() <= 20
        {
            let q = after_at.to_ascii_lowercase();
            let matched: Vec<_> = MENTION_ITEMS
                .iter()
                .filter(|(k, lbl, _)| k.contains(&q) || lbl.to_lowercase().contains(&q))
                .collect();
            if !matched.is_empty() {
                let at_slot = ui.painter().add(Shape::Noop);
                let at_inner = Frame::NONE.inner_margin(Margin::same(9)).show(ui, |ui| {
                    ui.label(mono_meta(
                        "@ 上下文提及 (点击注入彩色微胶囊)",
                        type_scale::MICRO,
                        tp.accent_secondary,
                    ));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        for &&(kind, label, payload) in &matched {
                            if interactive_chip(
                                ui,
                                &tp,
                                &format!("@{kind} · {label}"),
                                false,
                                tp.accent_secondary,
                            )
                            .clicked()
                            {
                                input_text.truncate(at_pos);
                                if !composer_state
                                    .mentions
                                    .iter()
                                    .any(|m| m.kind == kind && m.label == label)
                                {
                                    composer_state.mentions.push(MentionChip {
                                        kind: kind.to_string(),
                                        label: label.to_string(),
                                        payload: payload.to_string(),
                                    });
                                }
                            }
                        }
                    });
                });
                let at_st = SdfSurfaceStyle::from_theme(
                    &tp,
                    None,
                    Some(tp.bg_glass_strong),
                    Some(tp.accent_secondary),
                    None,
                    true,
                    None,
                );
                soul_gfx::paint_sdf_surface_into_slot(
                    ui.painter(),
                    at_slot,
                    at_inner.response.rect,
                    &at_st,
                );
                ui.add_space(5.0);
            }
        }
    }

    // 3b. 提案 C：输入框紧上方 3.5px 呼吸「肺活量」微条 + 右侧紧凑百分比与一键换气
    if !read_only_archived {
        if let Some(v) = context_vitals.filter(|v| v.ok && v.window_tokens > 0) {
            render_context_vitals_strip(ui, &tp, v, huanqi_busy, elapsed, &mut actions);
            ui.add_space(4.0);
        }
    }

    // 3c. Track 3：视觉传图温和门禁提示条（模型未开 supportsVision 时给出直达模型设置入口）
    if let Some(warn_msg) = composer_state.vision_gate_warning.clone() {
        let mut dismiss_warn = false;
        Frame::NONE
            .fill(palette::mix_color(
                tp.surface_2,
                tp.semantic_warn,
                0.12,
                234,
            ))
            .stroke(Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.semantic_warn, 165),
            ))
            .corner_radius(tp.chip_radius())
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    semantic_badge(ui, &tp, "视觉门禁", tp.semantic_warn);
                    ui.label(
                        RichText::new(warn_msg)
                            .size(crate::theme::scaled_px(type_scale::MICRO))
                            .color(tp.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            dismiss_warn = true;
                        }
                        if interactive_chip(
                            ui,
                            &tp,
                            "前往模型设置开启图片识别",
                            true,
                            tp.accent_primary,
                        )
                        .clicked()
                        {
                            dismiss_warn = true;
                            actions.push(ComposerAction::OpenVisionModelSettings);
                        }
                    });
                });
            });
        if dismiss_warn {
            composer_state.vision_gate_warning = None;
        }
        ui.add_space(5.0);
    }

    // 4. 超级输入舱主体 `soul_gfx` SDF 表面（01 45°斜切 / 02 液态折射 / 03&08 宣纸细墨方框 / 09 菱形双细线）
    let te_id = Id::new("workspace_composer_input");
    let composer_focused = !read_only_archived && ui.memory(|m| m.has_focus(te_id));
    let comp_accent = if composer_state.drag_hover_active {
        Some(tp.accent_highlight)
    } else if streaming || composer_focused {
        Some(tp.accent_primary)
    } else {
        None
    };
    let comp_slot = ui.painter().add(Shape::Noop);
    let comp_inner = Frame::NONE
        .inner_margin(Margin::symmetric(12, 9))
        .show(ui, |ui| {
            // 4a. 拖拽提示条
            if composer_state.drag_hover_active {
                ui.label(bold_text(
                    "松开鼠标即可附入图片缩略图或 @file 上下文微胶囊",
                    type_scale::CAPTION,
                    tp.accent_highlight,
                ));
                ui.add_space(4.0);
            }

            // 4b. `@` 彩色上下文微胶囊栏
            if !composer_state.mentions.is_empty() {
                let mut remove_m = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    for (idx, chip) in composer_state.mentions.iter().enumerate() {
                        let c = chip.color();
                        let resp = Frame::NONE
                            .fill(palette::mix_color(tp.surface_2, c, 0.16, 232))
                            .stroke(Stroke::new(1.0_f32, palette::with_alpha(c, 165)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 2))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    ui.label(bold_text(
                                        format!("@{} · {}", chip.kind, chip.label),
                                        type_scale::MICRO,
                                        c,
                                    ));
                                    ui.label(mono_meta("x", type_scale::MICRO, tp.text_muted));
                                });
                            })
                            .response
                            .interact(Sense::click())
                            .on_hover_text(format!("{}\n点击移除", chip.payload));
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            remove_m = Some(idx);
                        }
                    }
                });
                if let Some(rm) = remove_m {
                    composer_state.mentions.remove(rm);
                }
                ui.add_space(6.0);
            }

            // 4c. 待发送图片真圆角缩略图栏（单击即开预览 / 右上角移除）
            if !pending_images.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    for (idx, img) in pending_images.iter().enumerate() {
                        let thumb_sz = vec2(58.0, 58.0);
                        let (rect, resp) = ui.allocate_exact_size(thumb_sz, Sense::click());
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        paint_rounded_image(
                            ui.painter(),
                            rect,
                            img.thumb.id(),
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            8.0,
                            Color32::WHITE,
                        );
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(8),
                            Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 190)),
                            StrokeKind::Inside,
                        );

                        // 右上角删除小圆钮
                        let del_c = pos2(rect.right() - 7.0, rect.top() + 7.0);
                        let del_rect = Rect::from_center_size(del_c, vec2(15.0, 15.0));
                        let del_resp = ui.interact(
                            del_rect,
                            Id::new("composer_del_img").with(idx),
                            Sense::click(),
                        );
                        ui.painter().circle_filled(
                            del_c,
                            7.0,
                            palette::with_alpha(tp.bg_deep, 215),
                        );
                        ui.painter().line_segment(
                            [pos2(del_c.x - 2.6, del_c.y - 2.6), pos2(del_c.x + 2.6, del_c.y + 2.6)],
                            Stroke::new(1.3_f32, tp.text_primary),
                        );
                        ui.painter().line_segment(
                            [pos2(del_c.x + 2.6, del_c.y - 2.6), pos2(del_c.x - 2.6, del_c.y + 2.6)],
                            Stroke::new(1.3_f32, tp.text_primary),
                        );
                        if del_resp.clicked() {
                            actions.push(ComposerAction::RemovePendingImage(idx));
                        } else if resp
                            .on_hover_text(format!(
                                "待发图片 #{} ({}x{}) · 单击在画廊预览",
                                idx + 1,
                                img.thumb_size[0],
                                img.thumb_size[1]
                            ))
                            .clicked()
                        {
                            actions.push(ComposerAction::OpenPendingImage(idx));
                        }
                    }
                });
                ui.add_space(6.0);
            }

            // 4d. 多行自适应文本输入区（56..220px）
            let line_count = input_text.lines().count().max(1);
            let target_h = (line_count as f32 * 21.0 + 18.0).clamp(56.0, 220.0);
            let mut enter_submit = false;

            if read_only_archived {
                ui.label(
                    RichText::new("当前正在只读预览已归档会话。点击顶部「一键恢复会话」后即可继续对话。")
                        .size(type_scale::CAPTION)
                        .color(tp.text_muted),
                );
            } else {
                // 先在 TextEdit 消费前检测 IME 状态、无 Shift 的 Enter 提交、以及 Ctrl+V 图片粘贴
                let has_focus = composer_focused;
                let now = std::time::Instant::now();

                // 跟踪本帧 IME 事件与文本粘贴事件，避免中文输入法按 Enter 上屏英文时误发送
                let (has_ime_event, has_text_paste, mod_cmd_only, key_v_release) = ui.ctx().input(|i| {
                    let mut ime_ev = false;
                    let mut text_paste = false;
                    let mut v_rel = false;
                    for ev in &i.events {
                        match ev {
                            egui::Event::Ime(ime) => {
                                ime_ev = true;
                                match ime {
                                    egui::ImeEvent::Preedit(s) => {
                                        composer_state.ime_composing = !s.is_empty();
                                        composer_state.ime_suppress_enter_until =
                                            Some(now + std::time::Duration::from_millis(120));
                                    }
                                    egui::ImeEvent::Commit(_) => {
                                        composer_state.ime_composing = false;
                                        composer_state.ime_suppress_enter_until =
                                            Some(now + std::time::Duration::from_millis(120));
                                    }
                                    egui::ImeEvent::Enabled | egui::ImeEvent::Disabled => {
                                        composer_state.ime_composing = false;
                                    }
                                }
                            }
                            egui::Event::Paste(s) if !s.is_empty() => {
                                text_paste = true;
                            }
                            egui::Event::Key {
                                key: Key::V,
                                pressed: false,
                                modifiers,
                                ..
                            } if modifiers.command && !modifiers.alt && !modifiers.shift => {
                                v_rel = true;
                            }
                            _ => {}
                        }
                    }
                    let cmd_only = i.modifiers.command && !i.modifiers.alt && !i.modifiers.shift;
                    (ime_ev, text_paste, cmd_only, v_rel)
                });
                if has_text_paste {
                    composer_state.last_text_paste_at = Some(now);
                }

                // Some Windows IMEs deliver Backspace as an ordinary key event while
                // a candidate window is active. Keep it away from TextEdit so the
                // committed text is never edited during a live preedit composition.
                if should_consume_ime_backspace(has_focus, composer_state.ime_composing) {
                    ui.ctx().input_mut(|input| {
                        while input.consume_key(Modifiers::NONE, Key::Backspace) {}
                    });
                }

                // 绕过 egui-winit 0.31 在剪贴板为图片时吞掉 Ctrl+V KeyDown 的问题
                let paste_image_triggered = if has_focus || !ui.ctx().wants_keyboard_input() {
                    #[cfg(target_os = "windows")]
                    {
                        let v_down = mod_cmd_only && is_vk_v_pressed();
                        let rising = v_down && !composer_state.ctrl_v_was_down;
                        composer_state.ctrl_v_was_down = v_down;
                        let recent_text_paste = has_text_paste
                            || composer_state
                                .last_text_paste_at
                                .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(80));
                        rising && !recent_text_paste
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let recent_text_paste = has_text_paste
                            || composer_state
                                .last_text_paste_at
                                .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(400));
                        key_v_release && !recent_text_paste
                    }
                } else {
                    composer_state.ctrl_v_was_down = false;
                    let _ = (mod_cmd_only, key_v_release);
                    false
                };
                if paste_image_triggered {
                    if model_supports_vision == Some(false) {
                        composer_state.vision_gate_warning = Some(format!(
                            "当前模型「{model_label}」尚未开启多模态图片识别，已温和拦截发图以避免上游报错。"
                        ));
                    } else {
                        actions.push(ComposerAction::TriggerPasteImage);
                    }
                }

                if has_focus {
                    let ime_guard_active = composer_state.ime_composing
                        || has_ime_event
                        || composer_state
                            .ime_suppress_enter_until
                            .is_some_and(|until| now < until);
                    let hit = ui.ctx().input_mut(|i| {
                        if !i.modifiers.shift && !i.modifiers.ctrl && !i.modifiers.alt {
                            i.consume_key(Modifiers::NONE, Key::Enter)
                        } else {
                            false
                        }
                    });
                    if hit && !ime_guard_active {
                        enter_submit = true;
                    }
                }

                ScrollArea::vertical()
                    .id_salt("workspace_composer_text_scroll")
                    .max_height(target_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let hint = if streaming {
                            format!(
                                "正在运行：Enter 排入「本轮后发送」(发往 {target_label})，或点「现在告诉它」立即补充…"
                            )
                        } else if cur_theme == ThemeId::IonTide {
                            format!("发往 {target_label}…   @ 引用上下文    / 查看命令")
                        } else {
                            format!(
                                "发往 {target_label} (Enter 发送 · Shift+Enter 换行 · / 命令 · @ 上下文 · 支持拖拽图片/文件)..."
                            )
                        };
                        ui.add_sized(
                            vec2(ui.available_width().max(180.0), target_h - 4.0),
                            TextEdit::multiline(input_text)
                                .id(te_id)
                                .hint_text(hint)
                                .font(FontId::proportional(type_scale::BODY))
                                .frame(false),
                        );
                    });
            }

            ui.add_space(6.0);

            // 4e. 底部工具条（收敛在 30px 同一基线：左 工具/附件/换气/步数；右 停止/现在告诉它/本轮后发送）
            ui.allocate_ui_with_layout(
                vec2(ui.available_width().max(220.0), 30.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

                    if interactive_chip(ui, &tp, model_label, false, tp.accent_secondary)
                        .on_hover_text("切换会话模型与 5 档思考强度")
                        .clicked()
                    {
                        actions.push(ComposerAction::ToggleModelPicker);
                    }

                    if interactive_chip(ui, &tp, step_budget.label_zh(), false, tp.accent_primary)
                        .on_hover_text("点击循环切换单轮步数预算 (120 步 / 300 步 / 无限续航)")
                        .clicked()
                    {
                        actions.push(ComposerAction::CycleStepBudget);
                    }

                    if !read_only_archived {
                        if interactive_chip(ui, &tp, "附件/贴图", false, tp.accent_highlight)
                            .on_hover_text(if model_supports_vision == Some(false) {
                                "当前模型尚未开启图片识别，点击可前往模型设置开启"
                            } else {
                                "从剪贴板粘贴图片 (Ctrl+V)，或直接拖拽图片/文件进入输入框"
                            })
                            .clicked()
                        {
                            if model_supports_vision == Some(false) {
                                composer_state.vision_gate_warning = Some(format!(
                                    "当前模型「{model_label}」尚未开启多模态图片识别，请先在模型设置中打开图片识别开关。"
                                ));
                            } else {
                                actions.push(ComposerAction::TriggerPasteImage);
                            }
                        }
                        if interactive_chip(
                            ui,
                            &tp,
                            if compact_busy { "整理中..." } else { "换气" },
                            false,
                            tp.semantic_ok,
                        )
                        .on_hover_text("压缩历史上下文以释放窗口")
                        .clicked()
                            && !compact_busy
                        {
                            actions.push(ComposerAction::TriggerCompact);
                        }
                    }

                    if ui.available_width() > 300.0 {
                        if interactive_chip(ui, &tp, "Prompt", false, tp.text_secondary)
                            .on_hover_text("查看系统提示词与六槽位结构")
                            .clicked()
                        {
                            actions.push(ComposerAction::OpenPromptPreview);
                        }
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if read_only_archived {
                            kbd_chip(ui, &tp, "只读");
                            return;
                        }

                        let can_send = !input_text.trim().is_empty()
                            || !pending_images.is_empty()
                            || !composer_state.mentions.is_empty();

                        if streaming {
                            if render_themed_cta_button(
                                ui,
                                &tp,
                                cur_theme,
                                ControlRole::PrimaryCta,
                                "本轮后发送",
                                tp.accent_primary,
                                can_send,
                            )
                            .on_hover_text(format!(
                                "Enter 排入待发队列（可改可撤），本轮结束后自动发往 {target_label}"
                            ))
                            .clicked()
                                && can_send
                            {
                                let body = composer_state.compose_with_mentions(input_text);
                                input_text.clear();
                                if !body.is_empty() || !pending_images.is_empty() {
                                    actions.push(ComposerAction::QueueMessage(body));
                                }
                            }

                            if action_pill_button(
                                ui,
                                Some(IconKind::Sparkles),
                                if steer_busy { "发送中..." } else { "现在告诉它" },
                                tp.semantic_warn,
                                can_send && !steer_busy,
                                elapsed,
                            )
                            .on_hover_text(format!(
                                "立即向正在运行的 {target_label} 补充这条要求，等待收到回执"
                            ))
                            .clicked()
                                && can_send
                                && !steer_busy
                            {
                                let body = composer_state.compose_with_mentions(input_text);
                                input_text.clear();
                                if !body.is_empty() {
                                    actions.push(ComposerAction::SteerNow(body));
                                }
                            }

                            if render_themed_cta_button(
                                ui,
                                &tp,
                                cur_theme,
                                ControlRole::DangerCta,
                                if abort_busy { "停止中..." } else { "停止" },
                                tp.semantic_err,
                                !abort_busy,
                            )
                            .clicked()
                                && !abort_busy
                            {
                                actions.push(ComposerAction::AbortTurn);
                            }
                        } else if render_themed_cta_button(
                            ui,
                            &tp,
                            cur_theme,
                            ControlRole::PrimaryCta,
                            "发送",
                            tp.accent_primary,
                            can_send,
                        )
                        .clicked()
                            && can_send
                        {
                            enter_submit = true;
                        }
                    });
                },
            );

            // 处理 Enter 提交或点击发送
            if enter_submit && !read_only_archived {
                let raw_trim = input_text.trim().to_string();
                if raw_trim.starts_with('/') && !raw_trim.contains('\n') && !raw_trim.contains(' ') {
                    input_text.clear();
                    actions.push(ComposerAction::ExecuteSlash(raw_trim));
                } else {
                    let composed = composer_state.compose_with_mentions(input_text);
                    let has_payload = !composed.is_empty() || !pending_images.is_empty();
                    if has_payload {
                        input_text.clear();
                        if streaming {
                            actions.push(ComposerAction::QueueMessage(composed));
                        } else {
                            actions.push(ComposerAction::SendNow(composed));
                        }
                    }
                }
            }
        });

    let mut comp_st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(if tp.use_chamfer {
            0.0
        } else if is_editorial {
            4.0
        } else {
            15.0
        }),
        Some(if is_editorial {
            palette::with_alpha(tp.surface_1, 246)
        } else {
            tp.bg_glass_strong
        }),
        comp_accent,
        None,
        composer_state.drag_hover_active || streaming,
        ui.ctx().input(|i| i.pointer.hover_pos()),
    );
    if crate::ion::active(&tp) {
        let focus = crate::ui_motion::animate_bool(
            ui.ctx(),
            te_id.with("ion_focus"),
            composer_focused || streaming,
            0.18,
        );
        comp_st.shape = ClipShape::RoundedRect { radius: 20. };
        comp_st.border_color = palette::with_alpha(tp.accent_secondary, (85. + 90. * focus) as u8);
        comp_st.border_color_alt =
            palette::with_alpha(tp.accent_primary, (102. + 106. * focus) as u8);
        comp_st.dual_rail_glow = 0.12 * focus;
        comp_st.shimmer_strength = if composer_focused || streaming || composer_state.drag_hover_active { 0.38 * focus.max(0.35) } else { 0.0 };
        comp_st.fill_bottom = palette::with_alpha(tp.bg_input, 236);
    }
    if composer_state.drag_hover_active {
        comp_st.border_width = 1.6;
        comp_st.border_color = tp.accent_highlight;
    } else if is_editorial {
        comp_st.border_width = 0.75;
        comp_st.shadow_blur = 4.0;
    }
    if !is_editorial && tp.glass_refraction > 0.02 {
        comp_st.blur_layer = BlurSourceLayer::L1StageBackdrop;
    }
    soul_gfx::paint_sdf_surface_into_slot(
        ui.painter(),
        comp_slot,
        comp_inner.response.rect,
        &comp_st,
    );

    // 4f. JOUSKA v3.2 输入框角色同步边缘流光束（与当前 01-09 P3R 角色主色 / 主题主色同步，
    // 焦点或流式/拖拽活跃态柔和呼吸；纯白极简低功耗模式与宣纸编辑风物理跳过，0 GPU 浪费）
    if !crate::theme::is_low_power_lite_mode() && !is_editorial {
        let motion_mode = crate::theme::active_motion_mode();
        let active_beam = composer_focused || streaming || composer_state.drag_hover_active;
        let focus_t = crate::ui_motion::animate_bool(
            ui.ctx(),
            Id::new("workspace_composer_role_beam_focus"),
            active_beam,
            0.18,
        );
        let eff_strength = if !active_beam {
            0.0
        } else {
            focus_t.clamp(0.0, 1.0)
        };
        if eff_strength > 0.02 {
            let beam_radius = if tp.use_chamfer { 3.0 } else { 15.0 };
            let beam_primary = if composer_state.drag_hover_active {
                tp.accent_highlight
            } else {
                tp.accent_primary
            };
            crate::liquid_glass::paint_composer_role_beam(
                ui.painter(),
                comp_inner.response.rect.shrink(0.5),
                beam_radius,
                beam_primary,
                tp.accent_secondary,
                eff_strength,
                elapsed,
                motion_mode,
            );
            if active_beam && motion_mode != crate::theme::MotionMode::Off {
                ui.ctx()
                    .request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
            }
        }
    }

    actions
}

#[cfg(test)]
mod ime_backspace_tests {
    use super::{should_consume_ime_backspace, SteeringState};

    #[test]
    fn backspace_is_blocked_only_while_focused_composer_has_preedit() {
        assert!(should_consume_ime_backspace(true, true));
        assert!(!should_consume_ime_backspace(true, false));
        assert!(!should_consume_ime_backspace(false, true));
        assert!(!should_consume_ime_backspace(false, false));
    }

    #[test]
    fn steering_state_machine_tracks_pending_acked_and_failed_retry() {
        let mut st = SteeringState::Idle;
        assert!(st.display_status().is_none());

        st.mark_pending("丙组", "让人物看向对方", "ts-100");
        assert_eq!(
            st.display_status().as_deref(),
            Some("已发给 丙组，正在等它接收…")
        );

        st.mark_acked("ts-102");
        assert_eq!(st.display_status().as_deref(), Some("丙组 已收到"));

        st.mark_pending("丙组", "微调眼神", "ts-200");
        st.mark_failed("网络中断");
        assert_eq!(
            st.display_status().as_deref(),
            Some("发给 丙组 失败：网络中断")
        );
        let (target, draft) = st
            .take_retry_payload()
            .expect("failed steer must preserve draft for one-click retry");
        assert_eq!(target, "丙组");
        assert_eq!(draft, "微调眼神");
        assert!(st.is_idle());
    }
}

/// 提案 C：输入框紧上方 3.5px 呼吸「肺活量」微条 + 右侧紧凑百分比与一键换气入口。
fn render_context_vitals_strip(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    vitals: &ContextVitalsResponse,
    huanqi_busy: bool,
    elapsed: f32,
    actions: &mut Vec<ComposerAction>,
) {
    let ratio = (vitals.usage_ratio as f32).clamp(0.0, 1.0);
    let pct_raw = ratio * 100.0;
    let pct = if vitals.estimated_tokens > 0 && pct_raw > 0.0 && pct_raw < 1.0 {
        1u32
    } else {
        pct_raw.round().clamp(0.0, 100.0) as u32
    };
    let level = vitals.level.trim().to_ascii_lowercase();
    let (bar_col, pulse_speed, level_zh) = match level.as_str() {
        "emergency" => (tp.semantic_err, 3.8_f32, "紧急"),
        "alert" => (tp.semantic_warn, 2.4_f32, "预警"),
        "warn" => (tp.semantic_info, 1.5_f32, "温和"),
        _ => (tp.accent_primary, 0.9_f32, "充沛"),
    };
    let pulse = crate::ui_motion::motion_pulse(elapsed as f64, pulse_speed as f64);

    let ws = vitals.working_set.as_ref();
    let cache_hit = ws
        .and_then(|w| w.cache_shield.hit_ratio)
        .or(vitals.cache_hit_ratio);
    let ptr_saved_tokens = ws.map(|w| w.pointers.saved_tokens).unwrap_or(0);
    let step_masked_cnt = ws.map(|w| w.pointers.step_masked_count).unwrap_or(0);

    let vm_extra = if let Some(w) = ws {
        format!(
            "\n换气 v3 虚拟内存: 前缀锁定 {} / 热工作集 {} / 温指针 {}\n无损指针已省: {} tok (步级遮蔽 {} 步) · 冷库已换出 {} 页",
            w.layers.prefix_locked_tokens,
            w.layers.hot_working_tokens,
            w.layers.warm_pointer_tokens,
            w.pointers.saved_tokens,
            w.pointers.step_masked_count,
            vitals.paged_out_count,
        )
    } else {
        String::new()
    };

    let tooltip = format!(
        "会话肺活量 · {level_zh} ({pct}%)\n估算 Token: {} / 有效窗口 {} ({})\n上下文帧数: {} / {}\n自动压缩触发线: {:.0}%  (warn {:.0}% / alert {:.0}% / emergency {:.0}%){vm_extra}",
        vitals.estimated_tokens,
        vitals.window_tokens,
        if vitals.context_window_source.trim().is_empty() {
            "default"
        } else {
            vitals.context_window_source.as_str()
        },
        vitals.frame_count,
        vitals.max_frames,
        vitals.watermark.compact * 100.0,
        vitals.watermark.warn * 100.0,
        vitals.watermark.alert * 100.0,
        vitals.watermark.emergency * 100.0,
    );

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);

        let mut right_reserve = 128.0_f32;
        if cache_hit.is_some() {
            right_reserve += 76.0;
        }
        if ptr_saved_tokens > 0 || step_masked_cnt > 0 {
            right_reserve += 86.0;
        }
        let bar_w = (ui.available_width() - right_reserve).max(72.0);
        let (bar_rect, bar_resp) = ui.allocate_exact_size(vec2(bar_w, 12.0), Sense::hover());
        if ui.is_rect_visible(bar_rect) {
            let p = ui.painter();
            let cy = bar_rect.center().y;
            let track_rect = Rect::from_min_max(
                pos2(bar_rect.left(), cy - 2.25),
                pos2(bar_rect.right(), cy + 2.25),
            );
            let cr = CornerRadius::same(2);
            p.rect_filled(track_rect, cr, palette::with_alpha(tp.surface_3, 210));

            let fill_alpha = (205.0 + 45.0 * pulse).round() as u8;
            if let Some(w) = ws {
                // v3.0 三段色虚拟内存绘制：前缀 Cache 锁定(青蓝) + 热工作集(状态主色) + 温指针骨架(紫)
                let p_r = (w.layers.prefix_ratio as f32).clamp(0.0, 1.0);
                let h_r = (w.layers.hot_ratio as f32).clamp(0.0, (1.0 - p_r).max(0.0));
                let w_r = (w.layers.warm_ratio as f32).clamp(0.0, (1.0 - p_r - h_r).max(0.0));
                let mut cur_x = track_rect.left();
                let pw = track_rect.width() * p_r;
                if pw > 0.8 {
                    let r = Rect::from_min_max(
                        pos2(cur_x, track_rect.min.y),
                        pos2(cur_x + pw, track_rect.max.y),
                    );
                    p.rect_filled(r, cr, palette::with_alpha(tp.semantic_info, 225));
                    cur_x += pw;
                }
                let hw = track_rect.width() * h_r;
                if hw > 0.8 {
                    let r = Rect::from_min_max(
                        pos2(cur_x, track_rect.min.y),
                        pos2(cur_x + hw, track_rect.max.y),
                    );
                    p.rect_filled(
                        r,
                        CornerRadius::ZERO,
                        palette::with_alpha(bar_col, fill_alpha),
                    );
                    cur_x += hw;
                }
                let ww = track_rect.width() * w_r;
                if ww > 0.8 {
                    let r = Rect::from_min_max(
                        pos2(cur_x, track_rect.min.y),
                        pos2(cur_x + ww, track_rect.max.y),
                    );
                    p.rect_filled(r, cr, palette::with_alpha(tp.accent_secondary, 220));
                }
            } else {
                let fill_w =
                    (track_rect.width() * ratio).max(if ratio > 0.002 { 3.0 } else { 0.0 });
                if fill_w > 0.5 {
                    let fill_rect = Rect::from_min_max(
                        track_rect.min,
                        pos2(track_rect.left() + fill_w, track_rect.max.y),
                    );
                    p.rect_filled(fill_rect, cr, palette::with_alpha(bar_col, fill_alpha));
                }
            }

            // 自动压缩触发线微刻痕
            let compact_x = track_rect.left()
                + track_rect.width() * (vitals.watermark.compact as f32).clamp(0.05, 0.98);
            p.line_segment(
                [pos2(compact_x, cy - 4.0), pos2(compact_x, cy + 4.0)],
                Stroke::new(1.2_f32, palette::with_alpha(tp.text_muted, 175)),
            );
        }
        bar_resp.on_hover_text(tooltip.clone());

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let btn_lbl = if huanqi_busy {
                "换气中..."
            } else {
                "换气"
            };
            let btn_resp = crate::ui_kit::micro_pill_button(
                ui,
                btn_lbl,
                bar_col,
                !huanqi_busy && matches!(level.as_str(), "alert" | "emergency"),
            )
            .on_hover_text("一键优雅换气压缩旧历史，立即释放上下文窗口");
            if btn_resp.clicked() && !huanqi_busy {
                actions.push(ComposerAction::TriggerHuanqi);
            }
            ui.label(mono_meta(
                format!("肺活量 {pct}%"),
                type_scale::MICRO,
                bar_col,
            ))
            .on_hover_text(tooltip.clone());
            if ptr_saved_tokens > 0 || step_masked_cnt > 0 {
                let saved_k = (ptr_saved_tokens as f64) / 1000.0;
                ui.label(mono_meta(
                    format!("省 {saved_k:.1}K"),
                    type_scale::MICRO,
                    tp.accent_secondary,
                ))
                .on_hover_text(tooltip.clone());
            }
            if let Some(hit) = cache_hit {
                let hit_pct = (hit * 100.0).round().clamp(0.0, 100.0) as u32;
                let shield_col = if hit >= 0.80 {
                    tp.semantic_ok
                } else if hit >= 0.55 {
                    tp.semantic_warn
                } else {
                    tp.semantic_err
                };
                ui.label(mono_meta(
                    format!("Cache {hit_pct}%"),
                    type_scale::MICRO,
                    shield_col,
                ))
                .on_hover_text("Prompt KV Cache 前缀命中护盾");
            }
        });
    });
}

/// 主题变形主行动按钮（01 实心斜切翡翠块 / 02 发光冰蓝胶囊 / 03&08 利落青瓷实心方钮 / 09 菱形金钮）。
fn render_themed_cta_button(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    cur_theme: ThemeId,
    role: ControlRole,
    label: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::new(type_scale::CAPTION, crate::theme::font_family_bold());
    let text_w = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), tp.text_primary)
        .size()
        .x;
    let w = (text_w + 28.0).max(70.0).ceil();
    let h = 28.0_f32;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if crate::ion::active(tp) && enabled && role == ControlRole::PrimaryCta {
            let t = crate::ui_motion::animate_bool(
                ui.ctx(),
                resp.id.with("ion_cta"),
                resp.hovered(),
                0.12,
            );
            let fg = crate::ion::key(p, rect, accent, t, resp.is_pointer_button_down_on());
            p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
            return resp;
        }
        let is_solid_hero = enabled
            && role == ControlRole::PrimaryCta
            && matches!(
                cur_theme,
                ThemeId::ObsidianPrism | ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
            );

        if is_solid_hero {
            let fill = if resp.hovered() {
                palette::shift_rgb(accent, 10, 10, 10, 255)
            } else {
                accent
            };
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                Some(if cur_theme == ThemeId::ObsidianPrism {
                    0.0
                } else {
                    4.0
                }),
                Some(fill),
                Some(accent),
                None,
                true,
                None,
            );
            if cur_theme == ThemeId::ObsidianPrism {
                // 1:1 呼应 `ui_page_01` 右下角左侧 45° 斜切翡翠实心 SEND 块
                st.shape = ClipShape::Chamfer45 {
                    corners: [10.0, 2.0, 6.0, 2.0],
                };
                st.dual_rail_glow = if resp.hovered() { 0.35 } else { 0.16 };
            }
            st.border_width = 0.0;
            st.shadow_blur = if cur_theme == ThemeId::ObsidianPrism {
                10.0
            } else {
                0.0
            };
            st.shadow_color = if cur_theme == ThemeId::ObsidianPrism {
                palette::with_alpha(accent, 90)
            } else {
                Color32::TRANSPARENT
            };
            st.blur_layer = BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface(p, rect, &st);

            let fg = crate::theme::contrast_on(fill);
            p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
        } else {
            paint_themed_control_surface(
                p,
                rect,
                tp,
                role,
                accent,
                enabled,
                enabled && resp.hovered(),
                None,
            );
            let fg = if !enabled {
                tp.text_muted
            } else if role == ControlRole::DangerCta {
                tp.semantic_err
            } else if cur_theme == ThemeId::ObsidianPrism || tp.is_light {
                accent
            } else {
                tp.text_primary
            };
            p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
        }
    }
    resp
}

fn handle_dropped_path(
    path: &Path,
    cur_img_count: usize,
    composer_state: &mut ComposerUiState,
    actions: &mut Vec<ComposerAction>,
) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let is_image = matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
    );
    if is_image {
        if cur_img_count >= MAX_PENDING_IMAGES {
            actions.push(ComposerAction::ShowNotice {
                text: format!("单条消息最多附加 {MAX_PENDING_IMAGES} 张图片"),
                ok: false,
            });
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) if bytes.len() <= MAX_SINGLE_IMAGE_BYTES => {
                let mt = match ext.as_str() {
                    "jpg" | "jpeg" => "image/jpeg",
                    "webp" => "image/webp",
                    "gif" => "image/gif",
                    _ => "image/png",
                };
                actions.push(ComposerAction::DroppedImageBytes {
                    media_type: mt.to_string(),
                    bytes,
                });
            }
            Ok(_) => actions.push(ComposerAction::ShowNotice {
                text: "拖入图片超过 4MB 安全上限".to_string(),
                ok: false,
            }),
            Err(e) => actions.push(ComposerAction::ShowNotice {
                text: format!("读取拖入图片失败: {e}"),
                ok: false,
            }),
        }
    } else {
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let preview = std::fs::read_to_string(path)
            .ok()
            .map(|s| s.chars().take(600).collect::<String>())
            .unwrap_or_else(|| format!("path={}", path.display()));
        composer_state.mentions.push(MentionChip {
            kind: "file".to_string(),
            label: fname,
            payload: preview,
        });
    }
}
