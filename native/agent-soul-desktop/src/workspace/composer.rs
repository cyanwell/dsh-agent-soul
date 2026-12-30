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
use crate::soul_gfx::{self, BlurSourceLayer, ClipShape, SdfSurfaceStyle, SurfaceRole};
use crate::theme::{active_palette, active_theme, palette, type_scale, ThemeId, ThemePalette};
use crate::ui_assets::paint_rounded_image;
use crate::ui_kit::{
    bold_text, interactive_chip, mono_meta, paint_icon, semantic_badge, IconKind,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextEdit, Ui,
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

/// 4.5.1 输入舱按 16 主题家族分流的壳体骨相。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposerShellStyle {
    /// ION 主角系：右上/左下 14px 45° 对角斜切 + 1px 冰青→薰衣草渐变边 + TR/BL 双角条
    IonChamfer14,
    /// 编辑出版 / 宣纸织我系：8px 轻圆角 + 0.75px 乌丝细边 + 零模糊零霓虹
    EditorialFlat,
    /// P3R / 棱镜 / 终末战术系：10px 对角斜切 + 主题主色锐边
    P3rCut,
    /// 星穹 / 视界 / 氛围液璃系：16px 柔和圆角 + 1px 静谧描边
    SoftRounded,
}

impl ComposerShellStyle {
    pub fn from_theme(tp: &ThemePalette) -> Self {
        if tp.id == ThemeId::IonTide
            && !tp.use_chamfer
            && !crate::theme::is_low_power_lite_mode()
        {
            Self::IonChamfer14
        } else if tp.archetype().is_editorial_paper() {
            Self::EditorialFlat
        } else if tp.use_chamfer
            || matches!(
                tp.id,
                ThemeId::P3rReload
                    | ThemeId::ObsidianPrism
                    | ThemeId::EndfieldIndustrial
                    | ThemeId::AstrolabeLattice
            )
        {
            Self::P3rCut
        } else {
            Self::SoftRounded
        }
    }
}

/// 传入输入舱底行无损收纳的工作区选择槽位状态（替代原输入舱上方独立下拉行）。
pub struct ComposerWorkspaceSlot<'a> {
    pub show_picker: bool,
    pub selected_label: &'a str,
    pub current_workspace_id: Option<&'a str>,
    pub temp_chosen: bool,
    pub need_choice: bool,
    pub options: &'a [(String, String)],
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
    RefreshCatalogues,
    OpenConnectModel,
    AbortTurn,
    ExecuteSlash(String),
    TriggerPasteImage,
    OpenVisionModelSettings,
    TriggerHuanqi,
    RemovePendingImage(usize),
    OpenPendingImage(usize),
    ToggleModelPicker,
    TogglePresetPicker,
    CycleStepBudget,
    TriggerCompact,
    OpenPromptPreview,
    PickWorkspace(Option<String>),
    TriggerAddWorkspace,
    EditQueued(usize),
    RemoveQueued(usize),
    ClearQueue,
    DroppedImageBytes { media_type: String, bytes: Vec<u8> },
    ShowNotice { text: String, ok: bool },
    TriggerPromptEnhance,
    TriggerLocalAdvice,
    RevertPromptEnhance,
}

/// 输入舱附加状态（提及胶囊、排队队列、弹窗标记、IME 与剪贴板贴图防抖、Wave 9 意图预测 & 提示词增强 Beta）。
#[derive(Debug, Clone)]
pub struct ComposerUiState {
    pub mentions: Vec<MentionChip>,
    pub drag_hover_active: bool,
    pub vision_gate_warning: Option<String>,
    pub steering_state: SteeringState,
    pub ime_composing: bool,
    pub ime_suppress_enter_until: Option<std::time::Instant>,
    pub ctrl_v_was_down: bool,
    pub last_text_paste_at: Option<std::time::Instant>,
    pub attach_menu_open: bool,
    pub workspace_menu_open: bool,
    pub more_menu_open: bool,
    pub send_sweep_seq: u64,
    // ── Wave 9：输入框意图预测 (Beta) ──
    pub intent_predict_enabled: bool,
    pub intent_predict_provider: String,
    pub intent_predict_model: String,
    pub intent_predict_idle_delay_ms: u64,
    pub predict_suggestion: Option<String>,
    pub predict_req_id: u64,
    pub predict_inflight_req_id: Option<u64>,
    pub predict_last_key: Option<(String, usize)>,
    pub predict_idle_since: Option<std::time::Instant>,
    pub predict_cursor_to_end: bool,
    // ── Wave 9：输入框提示词增强 (Beta) ──
    pub prompt_enhance_enabled: bool,
    pub prompt_enhance_provider: String,
    pub prompt_enhance_model: String,
    pub enhance_req_id: u64,
    pub enhance_busy: bool,
    pub pre_enhance_draft: Option<String>,
    enhancement_input: Option<String>,
    enhancement_output: Option<String>,
}

impl Default for ComposerUiState {
    fn default() -> Self {
        Self {
            mentions: Vec::new(),
            drag_hover_active: false,
            vision_gate_warning: None,
            steering_state: SteeringState::default(),
            ime_composing: false,
            ime_suppress_enter_until: None,
            ctrl_v_was_down: false,
            last_text_paste_at: None,
            attach_menu_open: false,
            workspace_menu_open: false,
            more_menu_open: false,
            send_sweep_seq: 0,
            intent_predict_enabled: true,
            intent_predict_provider: String::new(),
            intent_predict_model: String::new(),
            intent_predict_idle_delay_ms: 650,
            predict_suggestion: None,
            predict_req_id: 0,
            predict_inflight_req_id: None,
            predict_last_key: None,
            predict_idle_since: None,
            predict_cursor_to_end: false,
            prompt_enhance_enabled: false,
            prompt_enhance_provider: String::new(),
            prompt_enhance_model: String::new(),
            enhance_req_id: 0,
            enhance_busy: false,
            pre_enhance_draft: None,
            enhancement_input: None,
            enhancement_output: None,
        }
    }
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
    /// 从 `/api/config` 快照热同步输入框 Beta 配置（意图预测 + 提示词增强）。
    pub fn sync_beta_config_from_view(&mut self, view: &crate::models::ConfigViewResponse) {
        for group in &view.groups {
            for field in &group.fields {
                match field.key.as_str() {
                    "composer.intentPredict.enabled" => {
                        if let Some(b) = field.value.as_bool() {
                            if !b && self.intent_predict_enabled {
                                self.cancel_intent_prediction();
                            }
                            self.intent_predict_enabled = b;
                        }
                    }
                    "composer.intentPredict.provider" => {
                        if let Some(s) = field.value.as_str() {
                            self.intent_predict_provider = s.trim().to_string();
                        }
                    }
                    "composer.intentPredict.model" => {
                        if let Some(s) = field.value.as_str() {
                            self.intent_predict_model = s.trim().to_string();
                        }
                    }
                    "composer.intentPredict.idleDelayMs" => {
                        if let Some(n) = field.value.as_u64() {
                            self.intent_predict_idle_delay_ms = n.clamp(100, 5000);
                        }
                    }
                    "composer.promptEnhance.enabled" => {
                        if let Some(b) = field.value.as_bool() {
                            self.prompt_enhance_enabled = b;
                        }
                    }
                    "composer.promptEnhance.provider" => {
                        if let Some(s) = field.value.as_str() {
                            self.prompt_enhance_provider = s.trim().to_string();
                        }
                    }
                    "composer.promptEnhance.model" => {
                        if let Some(s) = field.value.as_str() {
                            self.prompt_enhance_model = s.trim().to_string();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// 判断当前输入是否会打开 `/` 或 `@` 快捷浮窗。
    pub fn is_slash_or_mention_open(input_text: &str) -> bool {
        let trimmed = input_text.trim();
        if trimmed.starts_with('/') && !trimmed.contains('\n') && !trimmed.contains(' ') {
            return true;
        }
        if let Some(at_pos) = input_text.rfind('@') {
            let after_at = input_text.get(at_pos + 1..).unwrap_or("");
            let valid_prefix = at_pos == 0
                || input_text
                    .get(..at_pos)
                    .and_then(|s| s.chars().last())
                    .is_some_and(char::is_whitespace);
            if valid_prefix
                && !after_at.contains(' ')
                && !after_at.contains('\n')
                && after_at.len() <= 20
            {
                return true;
            }
        }
        false
    }

    /// 立即清空行内预测建议并递增 `predict_req_id` 丢弃在途响应。
    pub fn cancel_intent_prediction(&mut self) {
        self.predict_suggestion = None;
        self.predict_inflight_req_id = None;
        self.predict_idle_since = None;
        self.predict_req_id = self.predict_req_id.wrapping_add(1).max(1);
    }

    /// 切换会话或进入流式运行态时重置预测与增强在途状态。
    pub fn on_session_or_stream_change(&mut self) {
        self.cancel_intent_prediction();
        self.predict_last_key = None;
        self.invalidate_enhancement();
    }

    pub fn invalidate_enhancement(&mut self) {
        if self.enhance_busy {
            self.enhance_req_id = self.enhance_req_id.wrapping_add(1).max(1);
        }
        self.enhance_busy = false;
        self.enhancement_input = None;
        self.enhancement_output = None;
        self.pre_enhance_draft = None;
    }

    /// 空闲防抖推进：满足条件且经过 `idle_delay_ms` 后，按 `(session_id, frame_count)` 去重返回一次 `req_id`。
    /// 第二个返回值给出距离触发的剩余毫秒数（供 UI 调度单次延迟重绘，静息保持 0Hz）。
    pub fn tick_intent_prediction(
        &mut self,
        now: std::time::Instant,
        eligible: bool,
        session_id: &str,
        frame_count: usize,
    ) -> (Option<u64>, Option<u64>) {
        if !eligible {
            self.predict_idle_since = None;
            if self.predict_suggestion.is_some() || self.predict_inflight_req_id.is_some() {
                self.cancel_intent_prediction();
            }
            return (None, None);
        }
        let key = (session_id.to_string(), frame_count);
        if self.predict_last_key.as_ref() == Some(&key) {
            return (None, None);
        }
        if self.predict_inflight_req_id.is_some() {
            return (None, None);
        }
        let delay_ms = self.intent_predict_idle_delay_ms.clamp(100, 5000);
        let since = match self.predict_idle_since {
            Some(t) => t,
            None => {
                self.predict_idle_since = Some(now);
                return (None, Some(delay_ms));
            }
        };
        let elapsed_ms = now.duration_since(since).as_millis() as u64;
        if elapsed_ms >= delay_ms {
            self.predict_req_id = self.predict_req_id.wrapping_add(1).max(1);
            let req_id = self.predict_req_id;
            self.predict_inflight_req_id = Some(req_id);
            self.predict_last_key = Some(key);
            (Some(req_id), None)
        } else {
            (None, Some(delay_ms.saturating_sub(elapsed_ms).max(16)))
        }
    }

    /// 处理预测回包：自动丢弃过期 `req_id`，仅在当前仍空闲且输入框为空时展示建议。
    pub fn apply_predict_response(
        &mut self,
        req_id: u64,
        suggestion: Option<String>,
        input_is_empty: bool,
        eligible: bool,
    ) -> bool {
        if req_id != self.predict_req_id {
            return false;
        }
        self.predict_inflight_req_id = None;
        if !eligible || !input_is_empty {
            self.predict_suggestion = None;
            return false;
        }
        let clean = suggestion
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let accepted = clean.is_some();
        self.predict_suggestion = clean;
        accepted
    }

    /// 按 Tab 一键采纳当前行内续写建议并请求光标移至末尾。
    pub fn accept_predict_suggestion(&mut self, input_text: &mut String) -> bool {
        let Some(sug) = self.predict_suggestion.take() else {
            return false;
        };
        if sug.trim().is_empty() {
            return false;
        }
        *input_text = sug;
        self.predict_cursor_to_end = true;
        self.predict_inflight_req_id = None;
        self.predict_idle_since = None;
        self.predict_req_id = self.predict_req_id.wrapping_add(1).max(1);
        true
    }

    /// 触发一次提示词增强请求，返回唯一 `req_id`。
    pub fn begin_prompt_enhance(&mut self, input_text: &str) -> Option<u64> {
        if !self.prompt_enhance_enabled { return None; }
        self.begin_local_advice(input_text)
    }

    pub fn begin_local_advice(&mut self, input_text: &str) -> Option<u64> {
        if self.enhance_busy || input_text.trim().is_empty() {
            return None;
        }
        self.enhance_req_id = self.enhance_req_id.wrapping_add(1).max(1);
        self.enhancement_input = Some(input_text.to_owned());
        self.enhance_busy = true;
        Some(self.enhance_req_id)
    }

    /// 应用提示词增强回包：忽略过期 `req_id`，保存 `pre_enhance_draft` 并平滑替换输入框文本。
    pub fn apply_enhance_response(
        &mut self,
        req_id: u64,
        original: String,
        enhanced: String,
        input_text: &mut String,
    ) -> bool {
        if req_id != self.enhance_req_id || !self.enhance_busy {
            return false;
        }
        self.enhance_busy = false;
        let Some(backup) = self.enhancement_input.take() else {return false;};
        if backup != *input_text || original != backup || enhanced.trim().is_empty() || enhanced == backup {
            return false;
        }
        self.pre_enhance_draft = Some(backup);
        self.enhancement_output = Some(enhanced.clone());
        *input_text = enhanced;
        self.predict_cursor_to_end = true;
        true
    }

    /// 撤回至增强前原稿。
    pub fn revert_enhanced_draft(&mut self, input_text: &mut String) -> bool {
        let Some(orig) = self.pre_enhance_draft.take() else {
            return false;
        };
        if self.enhancement_output.take().as_deref() != Some(input_text.as_str()) {
            return false;
        }
        *input_text = orig;
        self.predict_cursor_to_end = true;
        true
    }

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
    ("/onechat", "单入口话题分流与持续任务", "OneChat"),
    (
        "/team",
        "切至原生智能体团队指挥台 (Swarm x Committee)",
        "团队",
    ),
    ("/cognitive", "切至原生认知哨兵 (DejaVu x HMM)", "认知"),
    (
        "/compact",
        "尝试安全压缩旧历史（若保真检查未通过会保留原文不强压）",
        "换气整理",
    ),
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
    preset_label: &str,
    preset_readonly: bool,
    workspace_slot: Option<&ComposerWorkspaceSlot<'_>>,
    is_home_empty: bool,
    context_vitals: Option<&ContextVitalsResponse>,
    huanqi_busy: bool,
    step_budget: StepBudget,
    target_label: &str,
    disconnected_reason: Option<&str>,
    elapsed: f32,
) -> Vec<ComposerAction> {
    let tp = active_palette();
    let cur_theme = active_theme();
    let shell_style = ComposerShellStyle::from_theme(&tp);
    let is_editorial = matches!(shell_style, ComposerShellStyle::EditorialFlat);
    let _ = cur_theme;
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
                    semantic_badge(ui, &tp, "连接检查", tp.semantic_warn);
                    ui.label(
                        RichText::new(format!("{reason}（草稿已保留）"))
                            .size(type_scale::CAPTION)
                            .color(tp.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if interactive_chip(ui, &tp, "连接设置", false, tp.accent_primary).clicked() {
                            actions.push(ComposerAction::OpenConnectModel);
                        }
                        if interactive_chip(ui, &tp, "重新读取", true, tp.accent_primary).clicked() {
                            actions.push(ComposerAction::RefreshCatalogues);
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
                        type_scale::CAPTION,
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
                            type_scale::CAPTION,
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
        let q_body = q.strip_prefix('/').unwrap_or(&q);
        let matched: Vec<_> = SLASH_ITEMS
            .iter()
            .filter(|(cmd, desc, _)| cmd.starts_with(&q) || desc.to_lowercase().contains(q_body))
            .collect();
        if !matched.is_empty() {
            let sl_slot = ui.painter().add(Shape::Noop);
            let sl_inner = Frame::NONE.inner_margin(Margin::same(9)).show(ui, |ui| {
                ui.label(mono_meta(
                    "Slash 快捷命令 (点击或回车执行)",
                    type_scale::CAPTION,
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
                                ui.label(mono_meta(tag, type_scale::CAPTION, tp.text_muted));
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
        let after_at = input_text.get(at_pos + 1..).unwrap_or("");
        let valid_prefix = at_pos == 0
            || input_text
                .get(..at_pos)
                .and_then(|s| s.chars().last())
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
                        type_scale::CAPTION,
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

    // 3b. 4.5.1 肺活量已无损收编为输入舱顶内沿 2px 呼吸微线 + 底行紧凑「42% · 换气」，不再在舱外多占一行。
    let active_vitals = if !read_only_archived {
        context_vitals.filter(|v| v.ok && v.window_tokens > 0)
    } else {
        None
    };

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
                            .size(crate::theme::scaled_px(type_scale::CAPTION))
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
    let inner_margin = if is_home_empty {
        Margin {
            left: 16,
            right: 16,
            top: 15,
            bottom: 11,
        }
    } else {
        Margin {
            left: 16,
            right: 16,
            top: 10,
            bottom: 9,
        }
    };
    let mut attach_btn_rect: Option<Rect> = None;
    let mut ws_btn_rect: Option<Rect> = None;
    let mut more_btn_rect: Option<Rect> = None;
    let comp_inner = Frame::NONE
        .inner_margin(inner_margin)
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
                                        type_scale::CAPTION,
                                        c,
                                    ));
                                    ui.label(mono_meta("x", type_scale::CAPTION, tp.text_muted));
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

            // 4d. 多行自适应文本输入区（Home 64px / 阅读态 48px ~ 180px，15px 舒适阅读字号）
            let line_count = input_text.lines().count().max(1);
            let min_h = if is_home_empty { 64.0_f32 } else { 48.0_f32 };
            let target_h = (line_count as f32 * 22.0 + 18.0).clamp(min_h, 180.0);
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

                // Wave 9：输入任意字符或进入流式运行立即清空预测建议并丢弃在途响应；手工清空输入框时清除撤回原稿缓存
                if (!input_text.is_empty() || streaming)
                    && (composer_state.predict_suggestion.is_some()
                        || composer_state.predict_inflight_req_id.is_some())
                {
                    composer_state.cancel_intent_prediction();
                }
                if input_text.trim().is_empty() && composer_state.pre_enhance_draft.is_some() {
                    composer_state.pre_enhance_draft = None;
                }

                // Wave 9：行内意图预测 Tab 一键采纳 / Esc 取消（必须在 TextEdit 消费按键前拦截）
                if has_focus
                    && !streaming
                    && input_text.is_empty()
                    && composer_state.predict_suggestion.is_some()
                {
                    let tab_hit = ui.ctx().input_mut(|i| {
                        if !i.modifiers.shift && !i.modifiers.ctrl && !i.modifiers.alt {
                            i.consume_key(Modifiers::NONE, Key::Tab)
                        } else {
                            false
                        }
                    });
                    if tab_hit {
                        composer_state.accept_predict_suggestion(input_text);
                    } else if ui.ctx().input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                        composer_state.cancel_intent_prediction();
                    }
                }

                // Wave 9：Alt+Shift+E 快捷键触发提示词增强 (Beta)
                if !streaming
                    && !read_only_archived
                    && !composer_state.ime_composing
                    && !composer_state.enhance_busy
                    && !input_text.trim().is_empty()
                {
                    let enhance_hotkey = ui.ctx().input_mut(|i| {
                        i.consume_key(
                            Modifiers {
                                alt: true,
                                shift: true,
                                ..Modifiers::NONE
                            },
                            Key::E,
                        )
                    });
                    if enhance_hotkey {
                        actions.push(ComposerAction::TriggerPromptEnhance);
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

                let show_ghost_predict = !streaming
                    && input_text.is_empty()
                    && composer_state
                        .predict_suggestion
                        .as_deref()
                        .is_some_and(|s| !s.trim().is_empty());

                ScrollArea::vertical()
                    .id_salt("workspace_composer_text_scroll")
                    .max_height(target_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let hint = if show_ghost_predict {
                            String::new()
                        } else if streaming {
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
                        let font_id = FontId::proportional(crate::theme::scaled_px(
                            type_scale::READING_BODY,
                        ));
                        let mut te_out = TextEdit::multiline(input_text)
                            .id(te_id)
                            .hint_text(hint)
                            .font(font_id.clone())
                            .frame(false)
                            .desired_width(ui.available_width().max(180.0))
                            .min_size(vec2(ui.available_width().max(180.0), target_h - 4.0))
                            .show(ui);

                        if te_out.response.changed() {
                            composer_state.invalidate_enhancement();
                        }
                        if composer_state.predict_cursor_to_end {
                            let end_idx = input_text.chars().count();
                            te_out.state.cursor.set_char_range(Some(
                                egui::text::CCursorRange::one(egui::text::CCursor::new(end_idx)),
                            ));
                            te_out.state.store(ui.ctx(), te_id);
                            composer_state.predict_cursor_to_end = false;
                        }

                        if show_ghost_predict {
                            if let Some(sug) = composer_state.predict_suggestion.as_deref() {
                                let te_rect = te_out.response.rect;
                                let pill_font = FontId::proportional(type_scale::CAPTION);
                                let pill_galley = ui.painter().layout_no_wrap(
                                    "Tab 采纳".to_string(),
                                    pill_font,
                                    tp.accent_primary,
                                );
                                let pill_w = pill_galley.size().x + 12.0;
                                let pill_h = (pill_galley.size().y + 4.0).max(18.0);
                                let max_ghost_w = (te_rect.width() - pill_w - 18.0).max(60.0);
                                let first_line = sug.lines().next().unwrap_or(sug).trim();
                                let ghost_galley = ui.painter().layout(
                                    first_line.to_string(),
                                    font_id,
                                    palette::with_alpha(tp.text_muted, 195),
                                    max_ghost_w,
                                );
                                let text_pos = pos2(te_rect.left() + 4.0, te_rect.top() + 2.0);
                                ui.painter().with_clip_rect(te_rect).galley(
                                    text_pos,
                                    ghost_galley.clone(),
                                    palette::with_alpha(tp.text_muted, 195),
                                );
                                let pill_x = (text_pos.x + ghost_galley.size().x + 8.0)
                                    .min(te_rect.right() - pill_w - 2.0);
                                let pill_y = text_pos.y
                                    + (ghost_galley.size().y.min(22.0) - pill_h) * 0.5;
                                let pill_rect = Rect::from_min_size(
                                    pos2(pill_x, pill_y.max(te_rect.top())),
                                    vec2(pill_w, pill_h),
                                );
                                ui.painter().rect_filled(
                                    pill_rect,
                                    CornerRadius::same(6),
                                    palette::mix_color(tp.surface_2, tp.accent_primary, 0.14, 224),
                                );
                                ui.painter().rect_stroke(
                                    pill_rect,
                                    CornerRadius::same(6),
                                    Stroke::new(
                                        0.9_f32,
                                        palette::with_alpha(tp.accent_primary, 150),
                                    ),
                                    StrokeKind::Inside,
                                );
                                ui.painter().galley(
                                    pos2(
                                        pill_rect.center().x - pill_galley.size().x * 0.5,
                                        pill_rect.center().y - pill_galley.size().y * 0.5,
                                    ),
                                    pill_galley,
                                    tp.accent_primary,
                                );
                            }
                        }
                    });
            }

            ui.add_space(6.0);

            // 4e. 4.5.1 底部 36px 静默工具基线（去外框化 + 全屏唯一实心圆形发送键）
            let bar_avail_w = ui.available_width().max(220.0);
            ui.allocate_ui_with_layout(
                vec2(bar_avail_w, 36.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 0.0);

                    // 1) (+) 圆形附件钮（31x31px，底行唯一带 1px 极细圆环的图标钮）
                    if !read_only_archived {
                        let (ar, aresp) =
                            ui.allocate_exact_size(vec2(31.0, 31.0), Sense::click());
                        attach_btn_rect = Some(ar);
                        if aresp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(ar) {
                            let c = ar.center();
                            let r = 14.5_f32;
                            if aresp.hovered() || composer_state.attach_menu_open {
                                let hov_bg = if tp.is_light {
                                    palette::with_alpha(tp.text_primary, 16)
                                } else {
                                    Color32::from_rgba_unmultiplied(119, 177, 245, 28)
                                };
                                ui.painter().circle_filled(c, r, hov_bg);
                            }
                            let ring_col = if composer_state.attach_menu_open || aresp.hovered() {
                                palette::with_alpha(tp.accent_primary, 175)
                            } else if tp.is_light {
                                palette::with_alpha(tp.hairline, 180)
                            } else {
                                Color32::from_rgba_unmultiplied(156, 197, 255, 58)
                            };
                            ui.painter()
                                .circle_stroke(c, r, Stroke::new(1.0_f32, ring_col));
                            let plus_col = if aresp.hovered() || composer_state.attach_menu_open {
                                tp.text_primary
                            } else {
                                tp.text_secondary
                            };
                            ui.painter().line_segment(
                                [pos2(c.x - 4.8, c.y), pos2(c.x + 4.8, c.y)],
                                Stroke::new(1.5_f32, plus_col),
                            );
                            ui.painter().line_segment(
                                [pos2(c.x, c.y - 4.8), pos2(c.x, c.y + 4.8)],
                                Stroke::new(1.5_f32, plus_col),
                            );
                        }
                        if aresp
                            .on_hover_text("粘贴图片 (Ctrl+V) · 插入 @上下文引用 · 支持直接拖放文件")
                            .clicked()
                        {
                            composer_state.attach_menu_open = !composer_state.attach_menu_open;
                            composer_state.workspace_menu_open = false;
                            composer_state.more_menu_open = false;
                        }
                    }

                    // 2) 工作区路径选择器（无损迁入底行，彻底移除舱外独立下拉行）
                    let compact_bar = bar_avail_w < 580.0;
                    if let Some(ws) = workspace_slot.filter(|w| w.show_picker) {
                        let ws_lbl = truncate_composer_label(
                            ws.selected_label,
                            if compact_bar { 8 } else { 14 },
                        );
                        let ws_resp = composer_ghost_btn(
                            ui,
                            &tp,
                            &ws_lbl,
                            if ws.need_choice {
                                Some(tp.semantic_warn)
                            } else {
                                None
                            },
                            composer_state.workspace_menu_open || ws.need_choice,
                            ws.need_choice,
                        );
                        ws_btn_rect = Some(ws_resp.rect);
                        if ws_resp
                            .on_hover_text(if ws.need_choice {
                                "请先选择工作区文件夹或临时会话后再发送"
                            } else {
                                "切换当前会话绑定的工作区文件夹或临时会话"
                            })
                            .clicked()
                        {
                            composer_state.workspace_menu_open = !composer_state.workspace_menu_open;
                            composer_state.attach_menu_open = false;
                            composer_state.more_menu_open = false;
                        }
                        paint_toolbar_split(ui, &tp);
                    }

                    // 3) 模型 · 预设 · 步数（无框纯字触发组；窄舱自动折叠进右锚「···」防挤撞）
                    let short_model =
                        truncate_composer_label(model_label, if compact_bar { 12 } else { 18 });
                    if composer_ghost_btn(ui, &tp, &short_model, None, false, false)
                        .on_hover_text(format!("当前模型：{model_label}\n点击切换会话模型与思考强度"))
                        .clicked()
                    {
                        actions.push(ComposerAction::ToggleModelPicker);
                    }

                    if bar_avail_w >= 620.0 && !preset_label.trim().is_empty() {
                        let p_lbl = truncate_composer_label(preset_label, 10);
                        if composer_ghost_btn(
                            ui,
                            &tp,
                            &p_lbl,
                            if preset_readonly {
                                Some(tp.semantic_warn)
                            } else {
                                None
                            },
                            preset_readonly,
                            preset_readonly,
                        )
                        .on_hover_text(format!(
                            "当前运行预设：{preset_label}{}\n点击切换会话运行预设 (Preset)",
                            if preset_readonly { "（只读安全模式）" } else { "" }
                        ))
                        .clicked()
                        {
                            actions.push(ComposerAction::TogglePresetPicker);
                        }
                    }

                    if bar_avail_w >= 560.0 {
                        if composer_ghost_btn(
                            ui,
                            &tp,
                            step_budget.label_zh(),
                            None,
                            false,
                            false,
                        )
                        .on_hover_text("点击循环切换单轮步数预算 (120 步 / 300 步 / 无限续航)")
                        .clicked()
                        {
                            actions.push(ComposerAction::CycleStepBudget);
                        }
                    }

                    // 4) 肺活量直达「42% 换气」（「···」更多钮固定右锚于发送键左侧，任何宽度 100% 不可压死）
                    if !read_only_archived {
                        if let Some(v) = active_vitals {
                            paint_toolbar_split(ui, &tp);
                            let (pct, vitals_col, tooltip) = compute_vitals_summary(&tp, v);
                            let h_lbl = if huanqi_busy {
                                "换气中...".to_string()
                            } else {
                                format!("{pct}% 换气")
                            };
                            let h_resp = composer_ghost_btn(
                                ui,
                                &tp,
                                &h_lbl,
                                Some(vitals_col),
                                huanqi_busy || pct >= 75,
                                pct >= 75,
                            );
                            if h_resp
                                .on_hover_text(format!(
                                    "{tooltip}\n\n点击立即执行「换气」：将过旧轮次整理为外部记忆指针并重开清爽窗口；触发保真护栏时会保留原文不强压"
                                ))
                                .clicked()
                                && !huanqi_busy
                            {
                                actions.push(ComposerAction::TriggerHuanqi);
                            }
                        }
                    }

                    // 5) 右翼提交簇：永久右锚 [···] [↑]（空闲态全屏唯一实心圆形发送键；流式态人话双轨）
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if read_only_archived {
                            ui.label(mono_meta("只读", type_scale::CAPTION, tp.text_muted));
                            return;
                        }

                        let can_send = !input_text.trim().is_empty()
                            || !pending_images.is_empty()
                            || !composer_state.mentions.is_empty();

                        if streaming {
                            if paint_solid_pill_cta(
                                ui,
                                &tp,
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

                            let steer_lbl = if steer_busy {
                                "发送中..."
                            } else {
                                "现在告诉它"
                            };
                            if composer_ghost_btn(
                                ui,
                                &tp,
                                steer_lbl,
                                Some(tp.semantic_warn),
                                can_send && !steer_busy,
                                false,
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

                            let stop_lbl = if abort_busy { "停止中..." } else { "停止" };
                            if composer_ghost_btn(
                                ui,
                                &tp,
                                stop_lbl,
                                Some(tp.semantic_err),
                                !abort_busy,
                                false,
                            )
                            .on_hover_text("立即中断当前回合生成")
                            .clicked()
                                && !abort_busy
                            {
                                actions.push(ComposerAction::AbortTurn);
                            }
                        } else if paint_circular_send_button(ui, &tp, shell_style, can_send)
                            .on_hover_text(format!("发往 {target_label} (Enter)"))
                            .clicked()
                            && can_send
                        {
                            enter_submit = true;
                        }

                        // Wave 9：提示词增强 (Beta) 一键增强按钮（紧邻发送按钮左侧）+ 撤回原稿轻量胶囊
                        if !streaming && !read_only_archived {
                            let can_enhance = !input_text.trim().is_empty() && !composer_state.enhance_busy;
                            let enh_lbl = if composer_state.enhance_busy {
                                "增强中..."
                            } else if composer_state.prompt_enhance_enabled {
                                "模型增强"
                            } else {
                                "万我智库"
                            };
                            let enh_galley = ui.painter().layout_no_wrap(
                                enh_lbl.to_string(),
                                FontId::proportional(type_scale::CAPTION),
                                if can_enhance { tp.accent_primary } else { tp.text_muted },
                            );
                            let enh_w = (22.0 + enh_galley.size().x + 12.0).max(56.0).ceil();
                            let (er, eresp) = ui.allocate_exact_size(vec2(enh_w, 26.0), Sense::click());
                            if eresp.hovered() && can_enhance {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if ui.is_rect_visible(er) {
                                let acc = tp.accent_primary;
                                let bg = if composer_state.enhance_busy {
                                    palette::mix_color(tp.surface_2, acc, 0.16, 224)
                                } else if eresp.hovered() && can_enhance {
                                    palette::mix_color(tp.surface_2, acc, 0.18, 236)
                                } else if can_enhance {
                                    palette::mix_color(tp.surface_2, acc, 0.09, 214)
                                } else {
                                    palette::with_alpha(tp.surface_2, 120)
                                };
                                let border = if can_enhance || composer_state.enhance_busy {
                                    palette::with_alpha(acc, if eresp.hovered() { 210 } else { 135 })
                                } else {
                                    palette::with_alpha(tp.border_glass, 90)
                                };
                                let cr = CornerRadius::same(13);
                                ui.painter().rect_filled(er, cr, bg);
                                ui.painter().rect_stroke(er, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
                                let icon_col = if can_enhance || composer_state.enhance_busy {
                                    acc
                                } else {
                                    tp.text_muted
                                };
                                paint_icon(
                                    ui.painter(),
                                    pos2(er.left() + 12.0, er.center().y),
                                    12.0,
                                    IconKind::Sparkles,
                                    icon_col,
                                    elapsed,
                                );
                                let txt_col = if can_enhance || composer_state.enhance_busy {
                                    if eresp.hovered() { tp.text_primary } else { acc }
                                } else {
                                    tp.text_muted
                                };
                                ui.painter().galley(
                                    pos2(er.left() + 22.0, er.center().y - enh_galley.size().y * 0.5),
                                    enh_galley,
                                    txt_col,
                                );
                            }
                            if eresp
                                .on_hover_text(if composer_state.prompt_enhance_enabled {
                                    "使用已配置的模型增强 (Alt+Shift+E)"
                                } else {
                                    "万我智库只在本机整理草稿 (Alt+Shift+E)"
                                })
                                .clicked()
                                && can_enhance
                            {
                                actions.push(ComposerAction::TriggerPromptEnhance);
                            }

                            if composer_state.prompt_enhance_enabled && can_enhance
                                && crate::ui_kit::micro_pill_button(ui,"智库",tp.accent_secondary,false)
                                    .on_hover_text("只在本机整理，保留原文").clicked() {
                                actions.push(ComposerAction::TriggerLocalAdvice);
                            }
                            if composer_state.pre_enhance_draft.is_some() {
                                if crate::ui_kit::micro_pill_button(
                                    ui,
                                    "撤回原稿",
                                    tp.accent_secondary,
                                    false,
                                )
                                .on_hover_text("恢复增强前的原始输入草稿")
                                .clicked()
                                {
                                    actions.push(ComposerAction::RevertPromptEnhance);
                                }
                            }
                        }

                        // 永久右锚「···」无框三点矢量按钮（紧邻发送键左侧，绝不被覆盖）
                        let (mr, mresp) =
                            ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                        more_btn_rect = Some(mr);
                        if mresp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if ui.is_rect_visible(mr) {
                            if mresp.hovered() || composer_state.more_menu_open {
                                let hov_bg = if tp.is_light {
                                    palette::with_alpha(tp.text_primary, 15)
                                } else {
                                    Color32::from_rgba_unmultiplied(119, 177, 245, 24)
                                };
                                ui.painter()
                                    .rect_filled(mr, CornerRadius::same(7), hov_bg);
                            }
                            let dot_c = if mresp.hovered() || composer_state.more_menu_open {
                                tp.text_primary
                            } else {
                                tp.text_muted
                            };
                            let cy = mr.center().y;
                            let cx = mr.center().x;
                            for dx in [-4.5_f32, 0.0, 4.5] {
                                ui.painter().circle_filled(pos2(cx + dx, cy), 1.35, dot_c);
                            }
                        }
                        if mresp
                            .on_hover_text("更多：换气整理 · Prompt 预览 · 运行预设 · 步数预算")
                            .clicked()
                        {
                            composer_state.more_menu_open = !composer_state.more_menu_open;
                            composer_state.attach_menu_open = false;
                            composer_state.workspace_menu_open = false;
                        }
                    });
                },
            );

            // 处理 Enter 提交或点击发送
            if enter_submit && !read_only_archived {
                composer_state.cancel_intent_prediction();
                let raw_trim = input_text.trim().to_string();
                if raw_trim.starts_with('/') && !raw_trim.contains('\n') && !raw_trim.contains(' ') {
                    input_text.clear();
                    composer_state.pre_enhance_draft = None;
                    actions.push(ComposerAction::ExecuteSlash(raw_trim));
                } else {
                    let composed = composer_state.compose_with_mentions(input_text);
                    let has_payload = !composed.is_empty() || !pending_images.is_empty();
                    if has_payload {
                        input_text.clear();
                        composer_state.pre_enhance_draft = None;
                        composer_state.send_sweep_seq =
                            composer_state.send_sweep_seq.wrapping_add(1).max(1);
                        if streaming {
                            actions.push(ComposerAction::QueueMessage(composed));
                        } else {
                            actions.push(ComposerAction::SendNow(composed));
                        }
                    }
                }
            }
        });

    // 4f. 渲染输入舱底部 3 个轻量锚定浮层（附件 / 工作区 / 更多）
    if composer_state.attach_menu_open {
        if let Some(anchor) = attach_btn_rect {
            render_composer_attach_popover(
                ui.ctx(),
                anchor,
                &tp,
                model_label,
                model_supports_vision,
                input_text,
                composer_state,
                &mut actions,
            );
        } else {
            composer_state.attach_menu_open = false;
        }
    }
    if composer_state.workspace_menu_open {
        if let (Some(anchor), Some(ws)) = (ws_btn_rect, workspace_slot) {
            render_composer_workspace_popover(
                ui.ctx(),
                anchor,
                &tp,
                ws,
                composer_state,
                &mut actions,
            );
        } else {
            composer_state.workspace_menu_open = false;
        }
    }
    if composer_state.more_menu_open {
        if let Some(anchor) = more_btn_rect {
            render_composer_more_popover(
                ui.ctx(),
                anchor,
                &tp,
                preset_label,
                step_budget,
                compact_busy,
                composer_state,
                &mut actions,
            );
        } else {
            composer_state.more_menu_open = false;
        }
    }

    // 4g. 按主题家族绘制输入舱外壳（ION 14px 对角渐变切角 + 双角条 / 纸墨 / P3R / 柔圆角）
    let mut comp_st = SdfSurfaceStyle::from_theme(
        &tp,
        Some(match shell_style {
            ComposerShellStyle::IonChamfer14 | ComposerShellStyle::P3rCut => 0.0,
            ComposerShellStyle::EditorialFlat => 8.0,
            ComposerShellStyle::SoftRounded => 16.0,
        }),
        Some(match shell_style {
            ComposerShellStyle::EditorialFlat => palette::with_alpha(tp.surface_1, 248),
            _ => tp.bg_glass_strong,
        }),
        comp_accent,
        None,
        false,
        ui.ctx().input(|i| i.pointer.hover_pos()),
    );
    let motion_mode = crate::theme::active_motion_mode();
    let ion_focus_solid = crate::ion::is_focus_solid_canvas(crate::theme::active_ion_window_mode());
    let ion_no_optics = ion_focus_solid
        || motion_mode == crate::theme::MotionMode::Off
        || crate::theme::is_low_power_lite_mode();
    let focus_anim = crate::ui_motion::animate_bool(
        ui.ctx(),
        te_id.with("ws_comp_focus_v451"),
        composer_focused || streaming || composer_state.drag_hover_active,
        0.16,
    );

    // 静息严格 0Hz：shimmer_strength 恒 0.0，禁用旧版持续扫光循环
    comp_st.shimmer_strength = 0.0;
    comp_st.dual_rail_glow = 0.0;

    match shell_style {
        ComposerShellStyle::IonChamfer14 => {
            comp_st.shape = ClipShape::Chamfer45 {
                corners: [0.0, 14.0, 0.0, 14.0],
            };
            comp_st.surface_role = if ion_no_optics {
                SurfaceRole::Solid
            } else {
                SurfaceRole::FloatingChrome
            };
            comp_st.dual_rail_glow = if ion_no_optics {
                0.0
            } else {
                0.24 + 0.34 * focus_anim
            };
            comp_st.fill_top =
                Color32::from_rgba_unmultiplied(11, 29, 51, if ion_no_optics { 255 } else { 216 });
            comp_st.fill_bottom =
                Color32::from_rgba_unmultiplied(19, 25, 53, if ion_no_optics { 255 } else { 226 });
            comp_st.border_width = 1.1 + 0.30 * focus_anim;
            comp_st.border_color = palette::mix_color(
                Color32::from_rgba_unmultiplied(85, 244, 241, 188),
                Color32::from_rgba_unmultiplied(92, 237, 255, 248),
                focus_anim,
                (188.0 + 60.0 * focus_anim) as u8,
            );
            comp_st.border_color_alt = palette::mix_color(
                Color32::from_rgba_unmultiplied(143, 174, 255, 182),
                Color32::from_rgba_unmultiplied(255, 225, 0, 212),
                focus_anim * 0.45,
                (182.0 + 60.0 * focus_anim) as u8,
            );
            comp_st.blur_layer = if ion_no_optics {
                BlurSourceLayer::None
            } else {
                BlurSourceLayer::L1StageBackdrop
            };
            comp_st.blur_mix = if ion_no_optics { 0.0 } else { 0.42 };
            comp_st.refraction_strength = if ion_no_optics { 0.0 } else { 0.056 };
            comp_st.caustic_gain = if ion_no_optics { 0.0 } else { 0.90 };
            comp_st.ion_tactical_ticks = if ion_no_optics { 0.0 } else { 0.84 };
            comp_st.glass_gloss = if ion_no_optics { 0.0 } else { 0.92 };
            comp_st.top_border_boost = if ion_no_optics { 0.0 } else { 0.95 };
            comp_st.shadow_blur = if ion_no_optics { 0.0 } else { 14.0 };
            comp_st.shadow_offset = vec2(0.0, 4.0);
            comp_st.shadow_color = Color32::from_rgba_unmultiplied(2, 12, 32, 108);
        }
        ComposerShellStyle::EditorialFlat => {
            comp_st.surface_role = SurfaceRole::Solid;
            comp_st.blur_layer = BlurSourceLayer::None;
            comp_st.blur_mix = 0.0;
            comp_st.refraction_strength = 0.0;
            comp_st.glass_gloss = 0.0;
            comp_st.border_width = 0.85 + 0.35 * focus_anim;
            comp_st.border_color = palette::mix_color(
                tp.hairline,
                tp.accent_primary,
                0.55 * focus_anim,
                (170.0 + 60.0 * focus_anim) as u8,
            );
            comp_st.shadow_blur = 2.0;
            comp_st.shadow_offset = vec2(0.0, 1.0);
        }
        ComposerShellStyle::P3rCut => {
            comp_st.shape = ClipShape::Chamfer45 {
                corners: [0.0, 10.0, 0.0, 10.0],
            };
            comp_st.surface_role = if ion_focus_solid {
                SurfaceRole::Solid
            } else {
                SurfaceRole::FloatingChrome
            };
            comp_st.border_width = 1.1 + 0.35 * focus_anim;
            comp_st.border_color = palette::mix_color(
                tp.border_glass,
                tp.accent_primary,
                0.38 + 0.50 * focus_anim,
                (165.0 + 75.0 * focus_anim) as u8,
            );
            comp_st.border_color_alt = palette::with_alpha(tp.accent_secondary, 160);
            comp_st.blur_mix = if ion_focus_solid || tp.id == ThemeId::EndfieldIndustrial {
                0.0
            } else {
                0.20
            };
            comp_st.refraction_strength = 0.0;
            comp_st.shadow_blur = if ion_focus_solid { 0.0 } else { 3.0 };
            comp_st.shadow_offset = vec2(0.0, 1.2);
        }
        ComposerShellStyle::SoftRounded => {
            comp_st.shape = ClipShape::RoundedRect { radius: 16.0 };
            comp_st.surface_role = if ion_focus_solid {
                SurfaceRole::Solid
            } else {
                SurfaceRole::FloatingChrome
            };
            comp_st.border_width = 1.0 + 0.3 * focus_anim;
            comp_st.border_color = palette::mix_color(
                tp.border_glass,
                tp.accent_primary,
                0.28 + 0.52 * focus_anim,
                (150.0 + 80.0 * focus_anim) as u8,
            );
            comp_st.blur_mix = if ion_focus_solid { 0.0 } else { 0.24 };
            comp_st.refraction_strength = 0.0;
            comp_st.shadow_blur = if ion_focus_solid { 0.0 } else { 3.5 };
            comp_st.shadow_offset = vec2(0.0, 1.5);
        }
    }

    if composer_state.drag_hover_active {
        comp_st.border_width = 1.6;
        comp_st.border_color = tp.accent_highlight;
    } else if ion_focus_solid && composer_focused {
        comp_st.border_width = 1.8;
        comp_st.border_color = tp.accent_primary;
    }

    // 发送瞬间单次 420ms 45° 扫光确认（对齐 ION v3.0 ION_COMMIT_SEC，收束后自动 0Hz 休眠；取消/错误 < 60ms 抢占瞬收）
    let send_sweep_id = Id::new("ws_comp_send_sweep_451");
    let abort_or_error_preempt = read_only_archived
        || disconnected_reason.is_some_and(|r| !r.trim().is_empty())
        || matches!(composer_state.steering_state, SteeringState::Failed { .. })
        || actions
            .iter()
            .any(|a| matches!(a, ComposerAction::AbortTurn));
    if abort_or_error_preempt {
        crate::ui_motion::oneshot_reset_instant(
            ui.ctx(),
            send_sweep_id,
            composer_state.send_sweep_seq,
        );
    } else if actions.iter().any(|a| {
        matches!(
            a,
            ComposerAction::SendNow(_)
                | ComposerAction::QueueMessage(_)
                | ComposerAction::SteerNow(_)
        )
    }) {
        composer_state.send_sweep_seq = composer_state.send_sweep_seq.wrapping_add(1).max(1);
    }
    let mut send_sweep_p = -1.0_f32;
    if composer_state.send_sweep_seq > 0
        && !abort_or_error_preempt
        && motion_mode == crate::theme::MotionMode::Full
        && !is_editorial
        && !ion_focus_solid
    {
        let p = crate::ui_motion::oneshot_progress(
            ui.ctx(),
            send_sweep_id,
            composer_state.send_sweep_seq,
            crate::ui_motion::ION_COMMIT_SEC,
        );
        if p > 0.0 && p < 0.999 {
            send_sweep_p = p;
            comp_st = comp_st.with_sweep_progress(send_sweep_p);
        }
    } else if composer_state.send_sweep_seq > 0 && !abort_or_error_preempt {
        crate::ui_motion::oneshot_reset_instant(
            ui.ctx(),
            send_sweep_id,
            composer_state.send_sweep_seq,
        );
    }
    soul_gfx::paint_sdf_surface_into_slot(
        ui.painter(),
        comp_slot,
        comp_inner.response.rect,
        &comp_st,
    );

    // 4h. JOUSKA 角色同步边缘流光束（严格尊重 MotionMode 与 0Hz idle，不触发额外重绘）
    let rect = comp_inner.response.rect;
    if !is_editorial
        && !crate::theme::is_low_power_lite_mode()
        && !ion_focus_solid
        && focus_anim > 0.02
    {
        let beam_radius = match shell_style {
            ComposerShellStyle::SoftRounded => 16.0,
            ComposerShellStyle::IonChamfer14 => 10.0,
            ComposerShellStyle::P3rCut => 8.0,
            ComposerShellStyle::EditorialFlat => 8.0,
        };
        let (beam_primary, beam_secondary) = if composer_state.drag_hover_active {
            (tp.accent_highlight, tp.accent_primary)
        } else if matches!(composer_state.steering_state, SteeringState::Failed { .. }) {
            (tp.semantic_err, tp.semantic_warn)
        } else {
            (comp_accent.unwrap_or(tp.accent_primary), tp.accent_secondary)
        };
        let beam_strength = if streaming || composer_state.drag_hover_active {
            focus_anim * 0.85
        } else {
            focus_anim * 0.52
        };
        crate::soul_gfx::aesthetics::paint_composer_role_beam(
            ui.painter(),
            rect,
            beam_radius,
            beam_primary,
            beam_secondary,
            beam_strength,
            elapsed,
            motion_mode,
        );
    }

    // ION 14px 切角专属双对角装饰角条：右上薰衣草 22x2px + 左下冰青 35x2px
    if shell_style == ComposerShellStyle::IonChamfer14 && !ion_focus_solid {
        // 右上 45° 薰衣草角条（紧贴 14px 斜边）
        let tr_a = pos2(rect.right() - 15.5, rect.top() + 0.5);
        let tr_b = pos2(rect.right() - 0.5, rect.top() + 15.5);
        ui.painter().line_segment(
            [tr_a, tr_b],
            Stroke::new(2.0_f32, Color32::from_rgb(0xB4, 0xAB, 0xF1)),
        );
        // 左下 45° 冰青角条 + 底边轻延（总视觉约 35px）
        let bl_a = pos2(rect.left() + 0.5, rect.bottom() - 15.5);
        let bl_b = pos2(rect.left() + 15.5, rect.bottom() - 0.5);
        let bl_c = pos2((rect.left() + 30.0).min(rect.right() - 12.0), rect.bottom() - 0.5);
        ui.painter().add(Shape::line(
            vec![bl_a, bl_b, bl_c],
            Stroke::new(2.0_f32, Color32::from_rgb(0x49, 0xE6, 0xFF)),
        ));
    }

    // 顶内沿 2px 呼吸肺活量微线（嵌入输入舱顶边内侧，避开切角，零额外占行）
    if let Some(v) = active_vitals {
        let ratio = (v.usage_ratio as f32).clamp(0.0, 1.0);
        let (_, bar_col, _) = compute_vitals_summary(&tp, v);
        let left_x = rect.left() + 12.0;
        let right_x = (rect.right() - 22.0).max(left_x + 24.0);
        let y = rect.top() + 1.5;
        let track_col = if tp.is_light {
            palette::with_alpha(tp.hairline, 70)
        } else {
            Color32::from_rgba_unmultiplied(156, 197, 255, 24)
        };
        ui.painter()
            .line_segment([pos2(left_x, y), pos2(right_x, y)], Stroke::new(1.5_f32, track_col));
        let fill_x = left_x + (right_x - left_x) * ratio;
        ui.painter().line_segment(
            [pos2(left_x, y), pos2(fill_x, y)],
            Stroke::new(2.0_f32, palette::with_alpha(bar_col, 210)),
        );
    }

    if send_sweep_p > 0.0 && send_sweep_p < 1.0 {
        let x0 = rect.left() + 18.0;
        let x1 = (rect.right() - 18.0).max(x0);
        let pulse_x = x0 + (x1 - x0) * send_sweep_p;
        let half_w = (rect.width() * 0.16).clamp(28.0, 96.0);
        let env = (send_sweep_p * std::f32::consts::PI).sin();
        let seg_l = (pulse_x - half_w).max(rect.left() + 14.0);
        let seg_r = (pulse_x + half_w).min(rect.right() - 14.0);
        ui.painter().line_segment(
            [pos2(seg_l, rect.bottom() - 1.2), pos2(seg_r, rect.bottom() - 1.2)],
            Stroke::new(
                2.0_f32,
                palette::with_alpha(tp.accent_primary, (220.0 * env) as u8),
            ),
        );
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
    #[test]
    fn composer_shell_style_routes_all_theme_families() {
        use super::ComposerShellStyle;
        use crate::theme::ThemeId;
        assert_eq!(
            ComposerShellStyle::from_theme(&ThemeId::IonTide.palette()),
            ComposerShellStyle::IonChamfer14
        );
        assert_eq!(
            ComposerShellStyle::from_theme(&ThemeId::TideLetterR2.palette()),
            ComposerShellStyle::EditorialFlat
        );
        assert_eq!(
            ComposerShellStyle::from_theme(&ThemeId::WeaveLinenDay.palette()),
            ComposerShellStyle::EditorialFlat
        );
        assert_eq!(
            ComposerShellStyle::from_theme(&ThemeId::P3rReload.palette()),
            ComposerShellStyle::P3rCut
        );
        assert_eq!(
            ComposerShellStyle::from_theme(&ThemeId::SpatialAstralStudy.palette()),
            ComposerShellStyle::SoftRounded
        );
    }

    #[test]
    fn composer_motion_v3_role_beam_and_error_preempt_preserve_0hz_idle() {
        use super::{render_composer, ComposerUiState};
        use crate::chat_panel::StepBudget;
        use crate::theme::{
            active_theme_overrides, set_active_theme_overrides, MotionMode,
            TEST_GLOBAL_THEME_LOCK,
        };
        use egui::{pos2, vec2, RawInput, Rect};
        use std::time::Duration;

        let _guard = TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let prev = active_theme_overrides();
        let prev_ion = crate::theme::active_ion_window_mode();
        let prev_lp = crate::theme::is_low_power_lite_mode();
        crate::theme::set_active_ion_window_mode(crate::ion::IonWindowMode::Together);
        crate::theme::set_low_power_lite_mode(false);
        let mut full_ov = prev.clone();
        full_ov.motion_mode = MotionMode::Full;
        set_active_theme_overrides(full_ov);

        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        if let Some(prop) = fonts.families.get(&egui::FontFamily::Proportional).cloned() {
            fonts
                .families
                .insert(egui::FontFamily::Name("Bold".into()), prop);
        }
        ctx.set_fonts(fonts);
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 640.0));
        let make_raw = |time_s: f64| RawInput {
            screen_rect: Some(screen),
            time: Some(time_s),
            ..Default::default()
        };

        let mut input = String::from("test role beam");
        let mut state = ComposerUiState::default();
        state.send_sweep_seq = 2;

        // 1. 先验证 Full 模式下发送触发 ION_COMMIT_SEC (0.42s) 扫光，随后 AbortTurn / 断连抢占立即 oneshot_reset_instant 至 1.0
        let sweep_id = egui::Id::new("ws_comp_send_sweep_451");
        let _ = ctx.run(make_raw(0.0), |ctx| {
            let p = crate::ui_motion::oneshot_progress(
                ctx,
                sweep_id,
                state.send_sweep_seq,
                crate::ui_motion::ION_COMMIT_SEC,
            );
            assert!(p < 1.0, "ION_COMMIT_SEC sweep must start active in Full mode, p={p}");
        });

        // 2. 切到 MotionMode::Off + 错误断连抢占，连续稳定帧后验证 0Hz 静止（无额外重绘）
        let mut off_ov = prev.clone();
        off_ov.motion_mode = MotionMode::Off;
        set_active_theme_overrides(off_ov);

        let mut last_out = None;
        for step in 1..=8 {
            let t = step as f64 * 0.05;
            let out = ctx.run(make_raw(t), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_composer(
                        ui,
                        &mut input,
                        &[],
                        &mut state,
                        &[],
                        true,
                        false,
                        false,
                        false,
                        false,
                        "glm-5",
                        Some(true),
                        "default",
                        false,
                        None,
                        false,
                        None,
                        false,
                        StepBudget::Preset120,
                        "主会话",
                        Some("连接中断"),
                        1.0 + step as f32 * 0.05,
                    );
                });
            });
            last_out = Some(out);
        }
        let out_idle = last_out.expect("composer rendered");
        assert!(!out_idle.shapes.is_empty());
        let delay = out_idle
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX);
        assert_eq!(
            delay, Duration::MAX,
            "composer role beam + preempt under MotionMode::Off must preserve 0Hz idle"
        );
        // 验证抢占后 oneshot_progress 保持 1.0 瞬收完成态
        let post_preempt = crate::ui_motion::oneshot_progress_with_mode(
            &ctx,
            sweep_id,
            state.send_sweep_seq,
            crate::ui_motion::ION_COMMIT_SEC,
            MotionMode::Full,
        );
        assert_eq!(post_preempt, 1.0);

        crate::theme::set_low_power_lite_mode(prev_lp);
        crate::theme::set_active_ion_window_mode(prev_ion);
        set_active_theme_overrides(prev);
    }
}

fn truncate_composer_label(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

fn paint_toolbar_split(ui: &mut Ui, tp: &ThemePalette) {
    let (r, _) = ui.allocate_exact_size(vec2(7.0, 16.0), Sense::hover());
    if ui.is_rect_visible(r) {
        let col = if tp.is_light {
            palette::with_alpha(tp.hairline, 140)
        } else {
            Color32::from_rgba_unmultiplied(156, 197, 255, 42)
        };
        ui.painter().line_segment(
            [
                pos2(r.center().x, r.top() + 1.0),
                pos2(r.center().x, r.bottom() - 1.0),
            ],
            Stroke::new(1.0_f32, col),
        );
    }
}

/// 4.5.1 输入舱底行静默无框文字按钮：默认透明无描边，仅悬停浮现轻底雾。
fn composer_ghost_btn(
    ui: &mut Ui,
    tp: &ThemePalette,
    label: &str,
    accent: Option<Color32>,
    active: bool,
    show_dot: bool,
) -> egui::Response {
    let font = FontId::proportional(crate::theme::scaled_px(type_scale::CAPTION));
    let fg_idle = if let Some(a) = accent {
        if active {
            a
        } else {
            palette::mix_color(tp.text_secondary, a, 0.55, 235)
        }
    } else if active {
        tp.text_primary
    } else if tp.is_light {
        tp.text_secondary
    } else {
        Color32::from_rgb(0xBF, 0xD0, 0xEA)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, fg_idle);
    let dot_pad = if show_dot { 11.0 } else { 0.0 };
    let w = (galley.size().x + 14.0 + dot_pad).ceil();
    let h = 26.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if resp.hovered() || active {
            let bg = if let Some(a) = accent {
                palette::with_alpha(a, if resp.hovered() { 34 } else { 20 })
            } else if tp.is_light {
                palette::with_alpha(tp.text_primary, if resp.hovered() { 18 } else { 10 })
            } else {
                Color32::from_rgba_unmultiplied(119, 177, 245, if resp.hovered() { 28 } else { 16 })
            };
            ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
        }
        let fg = if resp.hovered() {
            accent.unwrap_or(tp.text_primary)
        } else {
            fg_idle
        };
        let mut tx = rect.left() + 7.0;
        if show_dot {
            let dc = accent.unwrap_or(tp.accent_primary);
            ui.painter()
                .circle_filled(pos2(tx + 3.0, rect.center().y), 2.8, dc);
            tx += 10.0;
        }
        ui.painter().galley(
            pos2(tx, rect.center().y - galley.size().y * 0.5 - 0.5),
            galley,
            fg,
        );
    }
    resp
}

/// 全屏唯一实心圆形发送键（35x35px，ION 135° 冰青渐变 `#9bf7ff -> #50dfff` + 深海纯矢量向上箭头）。
fn paint_circular_send_button(
    ui: &mut Ui,
    tp: &ThemePalette,
    shell_style: ComposerShellStyle,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (hit, resp) = ui.allocate_exact_size(vec2(35.0, 35.0), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(hit) {
        let p = ui.painter();
        let pressed = enabled && resp.is_pointer_button_down_on();
        let r = if pressed && crate::theme::active_motion_mode() == crate::theme::MotionMode::Full {
            16.7_f32
        } else {
            17.5_f32
        };
        let c = hit.center();
        if crate::ion::active(tp) {
            let btn_rect = Rect::from_center_size(c, vec2(36.0, 30.0));
            let pts = crate::soul_gfx::fallback_cpu::build_shape_perimeter_points(
                btn_rect,
                crate::soul_gfx::ClipShape::Chamfer45 {
                    corners: [6.0, 1.5, 6.0, 1.5],
                },
            );
            if enabled {
                let fill = if resp.hovered() {
                    Color32::from_rgb(0xFF, 0xEC, 0x48)
                } else {
                    crate::ion::ION_TACTICAL_YELLOW
                };
                p.add(Shape::convex_polygon(pts, fill, Stroke::new(1.0_f32, crate::ion::ION_TACTICAL_YELLOW)));
                let ink = crate::ion::ION_TACTICAL_INK;
                p.line_segment([pos2(c.x, c.y + 5.2), pos2(c.x, c.y - 4.8)], Stroke::new(2.1_f32, ink));
                p.add(Shape::line(vec![pos2(c.x - 4.4, c.y - 0.6), pos2(c.x, c.y - 5.2), pos2(c.x + 4.4, c.y - 0.6)], Stroke::new(2.1_f32, ink)));
            } else {
                p.add(Shape::convex_polygon(
                    pts,
                    palette::with_alpha(tp.bg_input, 128),
                    Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 118)),
                ));
                let muted = palette::with_alpha(tp.accent_primary, 165);
                p.line_segment([pos2(c.x, c.y + 4.8), pos2(c.x, c.y - 4.2)], Stroke::new(1.7_f32, muted));
                p.add(Shape::line(vec![pos2(c.x - 4.0, c.y - 0.4), pos2(c.x, c.y - 4.6), pos2(c.x + 4.0, c.y - 0.4)], Stroke::new(1.7_f32, muted)));
            }
            return resp;
        }
        if enabled {
            let (top_col, bot_col, icon_col) = match shell_style {
                ComposerShellStyle::IonChamfer14 => (
                    Color32::from_rgb(0x9B, 0xF7, 0xFF),
                    Color32::from_rgb(0x50, 0xDF, 0xFF),
                    Color32::from_rgb(0x05, 0x22, 0x34),
                ),
                _ => {
                    let top = palette::shift_rgb(tp.accent_primary, 18, 18, 18, 255);
                    let bot = tp.accent_primary;
                    (top, bot, crate::theme::contrast_on(tp.accent_primary))
                }
            };
            if resp.hovered() {
                p.circle_filled(c, r + 2.5, palette::with_alpha(bot_col, 42));
            }
            // 用圆形顶点网格实现平滑 135° 渐变填充（零锯齿、零额外 shader 槽）
            let mut mesh = egui::epaint::Mesh::default();
            let segs = 28u32;
            let mid = palette::mix_color(top_col, bot_col, 0.5, 255);
            mesh.colored_vertex(c, mid);
            for i in 0..=segs {
                let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
                let dx = a.cos();
                let dy = a.sin();
                let t = ((dx + dy) * 0.35 + 0.5).clamp(0.0, 1.0);
                let col = palette::mix_color(top_col, bot_col, t, 255);
                mesh.colored_vertex(pos2(c.x + dx * r, c.y + dy * r), col);
                if i > 0 {
                    mesh.add_triangle(0, i, i + 1);
                }
            }
            p.add(Shape::mesh(mesh));
            // 纯矢量向上箭头（2.3px 线宽，零 Unicode 豆腐块）
            p.line_segment(
                [pos2(c.x, c.y + 5.8), pos2(c.x, c.y - 5.2)],
                Stroke::new(2.2_f32, icon_col),
            );
            p.add(Shape::line(
                vec![
                    pos2(c.x - 4.8, c.y - 0.8),
                    pos2(c.x, c.y - 5.8),
                    pos2(c.x + 4.8, c.y - 0.8),
                ],
                Stroke::new(2.2_f32, icon_col),
            ));
        } else {
            let ring = if tp.is_light {
                palette::with_alpha(tp.hairline, 165)
            } else {
                Color32::from_rgba_unmultiplied(156, 197, 255, 56)
            };
            p.circle_stroke(c, r - 0.5, Stroke::new(1.0_f32, ring));
            let muted = palette::with_alpha(tp.text_muted, 165);
            p.line_segment(
                [pos2(c.x, c.y + 5.2), pos2(c.x, c.y - 4.6)],
                Stroke::new(1.8_f32, muted),
            );
            p.add(Shape::line(
                vec![
                    pos2(c.x - 4.2, c.y - 0.6),
                    pos2(c.x, c.y - 5.0),
                    pos2(c.x + 4.2, c.y - 0.6),
                ],
                Stroke::new(1.8_f32, muted),
            ));
        }
    }
    resp
}

/// 流式态唯一主实心行动圆角钮（「本轮后发送」，高 32px，r=16）。
fn paint_solid_pill_cta(
    ui: &mut Ui,
    tp: &ThemePalette,
    label: &str,
    accent: Color32,
    enabled: bool,
) -> egui::Response {
    let font = FontId::new(
        crate::theme::scaled_px(type_scale::CAPTION),
        crate::theme::bold_family_for(ui.ctx()),
    );
    let fg = if enabled {
        crate::theme::contrast_on(accent)
    } else {
        tp.text_muted
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, fg);
    let w = (galley.size().x + 24.0).max(86.0).ceil();
    let h = 32.0_f32;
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
        let r = CornerRadius::same(16);
        if enabled {
            let fill = if resp.hovered() {
                palette::shift_rgb(accent, 14, 14, 14, 255)
            } else {
                accent
            };
            ui.painter().rect_filled(rect, r, fill);
        } else {
            ui.painter().rect_stroke(
                rect,
                r,
                Stroke::new(1.0_f32, palette::with_alpha(tp.hairline, 120)),
                StrokeKind::Inside,
            );
        }
        ui.painter().galley(
            pos2(
                rect.center().x - galley.size().x * 0.5,
                rect.center().y - galley.size().y * 0.5 - 0.5,
            ),
            galley,
            fg,
        );
    }
    resp
}

fn compute_vitals_summary(
    tp: &ThemePalette,
    vitals: &ContextVitalsResponse,
) -> (u32, Color32, String) {
    let ratio = (vitals.usage_ratio as f32).max(0.0);
    let pct_raw = ratio * 100.0;
    let pct = if vitals.estimated_tokens > 0 && pct_raw > 0.0 && pct_raw < 1.0 {
        1u32
    } else {
        pct_raw.round() as u32
    };
    let level = vitals.level.trim().to_ascii_lowercase();
    let (col, level_zh) = match level.as_str() {
        _ if ratio > 1.0 => (tp.semantic_err, "超出窗口"),
        "emergency" => (tp.semantic_err, "紧急"),
        "alert" => (tp.semantic_warn, "预警"),
        "warn" => (tp.semantic_info, "温和"),
        _ => (tp.accent_primary, "充沛"),
    };
    let ws = vitals.working_set.as_ref();
    let cache_hit = ws
        .and_then(|w| w.cache_shield.hit_ratio)
        .or(vitals.cache_hit_ratio);
    let mut extra = String::new();
    if let Some(hit) = cache_hit {
        let hit_pct = (hit * 100.0).round().clamp(0.0, 100.0) as u32;
        extra.push_str(&format!("\nPrompt KV Cache 命中率: {hit_pct}%"));
    }
    if let Some(w) = ws {
        let saved_k = (w.pointers.saved_tokens as f64) / 1000.0;
        extra.push_str(&format!(
            "\n换气 v3 虚拟内存: 前缀 {} / 热工作集 {} / 温指针 {}\n无损指针已省: {saved_k:.1}K tok (步级遮蔽 {} 步) · 冷库换出 {} 页",
            w.layers.prefix_locked_tokens,
            w.layers.hot_working_tokens,
            w.layers.warm_pointer_tokens,
            w.pointers.step_masked_count,
            vitals.paged_out_count,
        ));
    }
    let tooltip = format!(
        "会话肺活量 · {level_zh} ({pct}%)\n估算 Token: {} / 有效窗口 {} ({})\n上下文帧数: {} / {}{extra}",
        vitals.estimated_tokens,
        vitals.window_tokens,
        if vitals.context_window_source.trim().is_empty() {
            "default"
        } else {
            vitals.context_window_source.as_str()
        },
        vitals.frame_count,
        vitals.max_frames,
    );
    (pct, col, tooltip)
}

fn composer_popover_row(
    ui: &mut Ui,
    tp: &ThemePalette,
    title: &str,
    sub: &str,
    active: bool,
    accent: Option<Color32>,
) -> egui::Response {
    let w = ui.available_width().max(180.0);
    let h = if sub.is_empty() { 30.0 } else { 42.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if resp.hovered() || active {
            let bg = if active {
                palette::with_alpha(accent.unwrap_or(tp.accent_primary), 32)
            } else if tp.is_light {
                palette::with_alpha(tp.text_primary, 16)
            } else {
                Color32::from_rgba_unmultiplied(119, 177, 245, 28)
            };
            ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
        }
        let tc = if active {
            accent.unwrap_or(tp.accent_primary)
        } else {
            tp.text_primary
        };
        if sub.is_empty() {
            ui.painter().text(
                pos2(rect.left() + 10.0, rect.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(crate::theme::scaled_px(type_scale::CAPTION)),
                tc,
            );
        } else {
            ui.painter().text(
                pos2(rect.left() + 10.0, rect.top() + 13.0),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(crate::theme::scaled_px(type_scale::CAPTION)),
                tc,
            );
            ui.painter().text(
                pos2(rect.left() + 10.0, rect.top() + 29.0),
                Align2::LEFT_CENTER,
                sub,
                FontId::proportional(crate::theme::scaled_px(type_scale::MICRO)),
                tp.text_muted,
            );
        }
    }
    resp
}

#[allow(clippy::too_many_arguments)]
fn render_composer_attach_popover(
    ctx: &egui::Context,
    anchor: Rect,
    tp: &ThemePalette,
    model_label: &str,
    model_supports_vision: Option<bool>,
    input_text: &mut String,
    composer_state: &mut ComposerUiState,
    actions: &mut Vec<ComposerAction>,
) {
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        composer_state.attach_menu_open = false;
        return;
    }
    let pop_w = 236.0_f32;
    let est_h = if model_supports_vision == Some(false) {
        148.0
    } else {
        104.0
    };
    let screen = ctx.screen_rect();
    let pos = pos2(
        anchor.left().clamp(screen.left() + 8.0, screen.right() - pop_w - 8.0),
        (anchor.top() - est_h - 8.0).max(screen.top() + 8.0),
    );
    let area = egui::Area::new(Id::new("ws_composer_attach_popover"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(pop_w);
            let slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                if composer_popover_row(
                    ui,
                    tp,
                    "粘贴剪贴板图片 (Ctrl+V)",
                    if model_supports_vision == Some(false) {
                        "当前模型未开启图片识别"
                    } else {
                        "支持直接拖放图片或源码文件"
                    },
                    false,
                    Some(tp.accent_primary),
                )
                .clicked()
                {
                    composer_state.attach_menu_open = false;
                    if model_supports_vision == Some(false) {
                        composer_state.vision_gate_warning = Some(format!(
                            "当前模型「{model_label}」尚未开启多模态图片识别，请先在模型设置中打开图片识别开关。"
                        ));
                    } else {
                        actions.push(ComposerAction::TriggerPasteImage);
                    }
                }
                if composer_popover_row(
                    ui,
                    tp,
                    "插入 @ 上下文引用",
                    "快速引用 ECHO / 记忆 / 账本 / 文件",
                    false,
                    Some(tp.accent_secondary),
                )
                .clicked()
                {
                    composer_state.attach_menu_open = false;
                    if !input_text.is_empty() && !input_text.ends_with(char::is_whitespace) {
                        input_text.push(' ');
                    }
                    input_text.push('@');
                }
                if model_supports_vision == Some(false)
                    && composer_popover_row(
                        ui,
                        tp,
                        "开启模型图片识别",
                        "前往设置页打开当前模型视觉开关",
                        false,
                        Some(tp.semantic_warn),
                    )
                    .clicked()
                {
                    composer_state.attach_menu_open = false;
                    actions.push(ComposerAction::OpenVisionModelSettings);
                }
            });
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                Some(12.0),
                Some(tp.bg_glass_strong),
                Some(tp.accent_primary),
                None,
                false,
                None,
            );
            st.surface_role = SurfaceRole::ModalOverlay;
            st.shadow_blur = 6.0;
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
        });
    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
    });
    if clicked_outside {
        composer_state.attach_menu_open = false;
    }
}

fn render_composer_workspace_popover(
    ctx: &egui::Context,
    anchor: Rect,
    tp: &ThemePalette,
    ws: &ComposerWorkspaceSlot<'_>,
    composer_state: &mut ComposerUiState,
    actions: &mut Vec<ComposerAction>,
) {
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        composer_state.workspace_menu_open = false;
        return;
    }
    let pop_w = 236.0_f32;
    let est_h = ((ws.options.len() + 2) as f32 * 33.0 + 20.0).clamp(96.0, 260.0);
    let screen = ctx.screen_rect();
    let pos = pos2(
        anchor.left().clamp(screen.left() + 8.0, screen.right() - pop_w - 8.0),
        (anchor.top() - est_h - 8.0).max(screen.top() + 8.0),
    );
    let area = egui::Area::new(Id::new("ws_composer_workspace_popover"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(pop_w);
            let slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(8)).show(ui, |ui| {
                ScrollArea::vertical()
                    .id_salt("ws_composer_workspace_scroll")
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (wid, name) in ws.options {
                            let is_cur = ws.current_workspace_id == Some(wid.as_str());
                            if composer_popover_row(ui, tp, name, "", is_cur, Some(tp.accent_primary))
                                .clicked()
                            {
                                composer_state.workspace_menu_open = false;
                                actions.push(ComposerAction::PickWorkspace(Some(wid.clone())));
                            }
                        }
                        if composer_popover_row(
                            ui,
                            tp,
                            "临时会话",
                            "",
                            ws.temp_chosen,
                            Some(tp.accent_secondary),
                        )
                        .clicked()
                        {
                            composer_state.workspace_menu_open = false;
                            actions.push(ComposerAction::PickWorkspace(None));
                        }
                        if composer_popover_row(
                            ui,
                            tp,
                            "+ 添加工作区文件夹...",
                            "",
                            false,
                            Some(tp.accent_primary),
                        )
                        .clicked()
                        {
                            composer_state.workspace_menu_open = false;
                            actions.push(ComposerAction::TriggerAddWorkspace);
                        }
                    });
            });
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                Some(12.0),
                Some(tp.bg_glass_strong),
                Some(tp.accent_primary),
                None,
                false,
                None,
            );
            st.surface_role = SurfaceRole::ModalOverlay;
            st.shadow_blur = 6.0;
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
        });
    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
    });
    if clicked_outside {
        composer_state.workspace_menu_open = false;
    }
}

#[allow(clippy::too_many_arguments)]
fn render_composer_more_popover(
    ctx: &egui::Context,
    anchor: Rect,
    tp: &ThemePalette,
    preset_label: &str,
    step_budget: StepBudget,
    compact_busy: bool,
    composer_state: &mut ComposerUiState,
    actions: &mut Vec<ComposerAction>,
) {
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        composer_state.more_menu_open = false;
        return;
    }
    let pop_w = 248.0_f32;
    let est_h = 196.0_f32;
    let screen = ctx.screen_rect();
    let pos = pos2(
        (anchor.right() - pop_w).clamp(screen.left() + 8.0, screen.right() - pop_w - 8.0),
        (anchor.top() - est_h - 8.0).max(screen.top() + 8.0),
    );
    let area = egui::Area::new(Id::new("ws_composer_more_popover"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(pop_w);
            let slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE.inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let compact_title = if compact_busy {
                    "换气整理中..."
                } else {
                    "换气整理"
                };
                if composer_popover_row(
                    ui,
                    tp,
                    compact_title,
                    "安全压缩旧历史；保真未过保留原文",
                    compact_busy,
                    Some(tp.semantic_ok),
                )
                .on_hover_text(
                    "手动整理历史上下文：尝试安全压缩旧历史以释放窗口；若保真检查未通过会保留原文不强压",
                )
                .clicked()
                    && !compact_busy
                {
                    composer_state.more_menu_open = false;
                    actions.push(ComposerAction::TriggerCompact);
                }
                if composer_popover_row(
                    ui,
                    tp,
                    "Prompt 预览",
                    "查看系统提示词与六槽位结构",
                    false,
                    Some(tp.accent_secondary),
                )
                .clicked()
                {
                    composer_state.more_menu_open = false;
                    actions.push(ComposerAction::OpenPromptPreview);
                }
                let preset_sub = if preset_label.trim().is_empty() {
                    "切换会话运行预设 (Preset)".to_string()
                } else {
                    format!("当前：{preset_label}")
                };
                if composer_popover_row(
                    ui,
                    tp,
                    "切换运行预设",
                    &preset_sub,
                    false,
                    Some(tp.accent_primary),
                )
                .clicked()
                {
                    composer_state.more_menu_open = false;
                    actions.push(ComposerAction::TogglePresetPicker);
                }
                if composer_popover_row(
                    ui,
                    tp,
                    "切换步数预算",
                    &format!("当前：{} (120 步 / 300 步 / 无限续航)", step_budget.label_zh()),
                    false,
                    Some(tp.accent_secondary),
                )
                .clicked()
                {
                    composer_state.more_menu_open = false;
                    actions.push(ComposerAction::CycleStepBudget);
                }
            });
            let mut st = SdfSurfaceStyle::from_theme(
                tp,
                Some(12.0),
                Some(tp.bg_glass_strong),
                Some(tp.accent_secondary),
                None,
                false,
                None,
            );
            st.surface_role = SurfaceRole::ModalOverlay;
            st.shadow_blur = 6.0;
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), slot, inner.response.rect, &st);
        });
    let clicked_outside = ctx.input(|i| {
        i.pointer.any_click()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
    });
    if clicked_outside {
        composer_state.more_menu_open = false;
    }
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
