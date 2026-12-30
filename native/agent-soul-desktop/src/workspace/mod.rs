//! `workspace/mod.rs` —— AgentSoulNative v2.2 Antigravity 级弹性三栏对话工作台核心模块。
//!
//! 模块树架构：
//! - `workspace/left_rail.rs`：左栏会话树（置顶/星标/重命名/归档只读预览/后台流式脉冲灯 + 底部 Hub 入口）
//! - `workspace/markdown.rs`：杂志级流式 Markdown（GFM 斑马纹表格 + 多语言词法高亮 + 行号复制 + 连续引用合并 + 旋转思考折叠 + 悬停操作条）
//! - `workspace/tool_group.rs`：Antigravity 工具调用折叠聚合摘要条 + 按需拉取完整输出 + 内联 `ask_user` 审批卡
//! - `workspace/focus_capsule.rs`：Live Focus 悬浮胶囊 + 180ms 纵向切文案 + Live Steps 打勾清单
//! - `workspace/composer.rs`：多行自适应 56..220px 超级输入舱 + 拖拽文件/图片 + `/` Slash + `@` 微胶囊 + Queue/Steer
//! - `workspace/right_inspector.rs`：唯一可拖宽 (`360..620px`) 可收纳 (`Ctrl+\`) 5-Tab 右翼检查器（Artifact / Diff / Media / SoulRig / Telemetry）

pub mod composer;
pub mod focus_capsule;
pub mod left_rail;
pub mod markdown;
pub mod project_index;
pub mod right_inspector;
pub mod tool_group;
mod chat_header;
mod huanqi_feedback;
mod modals;
mod render_message;
mod session_frames;
#[cfg(test)]
mod tests;
mod welcome;
#[allow(unused_imports)]
use chat_header::{
    header_ghost_link, paint_center_corner_toggles, render_chat_workspace_header,
    should_show_context_header,
};
#[allow(unused_imports)]
use huanqi_feedback::{
    format_non_compacted_huanqi_feedback, is_internal_huanqi_trigger_reason,
};
#[allow(unused_imports)]
use modals::{
    render_image_lightbox_modal, render_model_picker_modal, render_preset_picker_modal,
    render_prompt_preview_modal,
};
#[allow(unused_imports)]
use render_message::{
    paint_themed_assistant_avatar, render_inline_pin_controls, render_single_message,
};
pub use session_frames::build_entries_from_frames;
#[allow(unused_imports)]
pub(crate) use session_frames::resolve_effective_context_vitals;
#[allow(unused_imports)]
use session_frames::{reasoning_effort_label, summarize_json, truncate_chars};
#[allow(unused_imports)]
use welcome::{
    compute_tide_split_prompt_rects, compute_welcome_hero_target_height,
    compute_widescreen_prompt_rects, paint_celadon_diamond_mark, render_tide_arc_welcome_hero,
    render_welcome_hero, render_welcome_resume_pill, should_show_scroll_to_bottom_pill,
};

use crate::affective::AffectiveDirector;
use crate::api::{ApiExtEvent, ApiHub};
use crate::ion::IonWindowMode;
use crate::live2d::{Live2DAction, Live2DState, Live2DTextureBank};
use crate::models::{
    CacheTelemetrySnapshot, ContextVitalsResponse, HarnessPresetItem, HealthResponse, ImageView,
    LedgerAppendRequest, PromptPreviewResponse, PtcCheckpointItem, QuestionItem,
    SelectableModelsResponse, SessionEngineSnapshot, SessionFrame, SessionMeta,
    SessionPresetResponse, SetSessionModelRequest, SixSlotBreakdown, StatusResponse, TurnRequest,
    TurnStreamEvent,
};
use crate::powertools::{PowertoolsNav, PowertoolsUi};
use crate::soul_gfx::{self, BlurSourceLayer, ClipShape, SdfSurfaceStyle};
use crate::soulrig_stage::SoulRigStageController;
use crate::theme::{
    active_desktop_shell_mode, active_palette, active_theme, palette, type_scale, DesktopShellMode,
    ThemeId,
};
use crate::ui_assets::{
    compute_cover_uv, paint_rounded_image, TextureLruCache, V22AssetLocator,
};
use crate::ui_kit::{
    action_pill_button, bold_text, interactive_chip, mono_meta, paint_icon, semantic_badge,
    serif_heading, IconKind,
};
use crate::ui_motion::{SpringConfig, SpringPool};
use composer::{render_composer, ComposerAction, ComposerUiState, ComposerWorkspaceSlot};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Order, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    Ui,
};
use focus_capsule::{render_focus_capsule, FocusCapsuleState};
use left_rail::{render_left_rail, short_session_id, LeftRailAction, LeftRailUiState};
use markdown::{
    is_message_hover_zone_hit, render_markdown_body, render_message_hover_actions_aligned,
    render_reasoning_collapsible, MessageHoverAction,
};
use right_inspector::{
    render_right_inspector, DraftReviewAction, InspectorTab, MediaGalleryItem, RightInspectorState,
};
use project_index::{GroupStatus, MemoryScope, WorkspaceProjectIndex};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tool_group::{
    group_message_flow, render_active_ptc_progress_strip, render_inline_ask_user_cards,
    render_tool_group_card, FlowRenderSegment, ToolGroupUiState,
};

/// Map Tide R2's six illustrated home stamps onto the existing primary workspaces.
pub(crate) fn tide_r2_workspace_tab(
    destination: crate::tide_r2::EntryDestination,
) -> crate::WorkspaceTab {
    match destination {
        crate::tide_r2::EntryDestination::Dialogue => crate::WorkspaceTab::Chat,
        crate::tide_r2::EntryDestination::Stage => crate::WorkspaceTab::Stage,
        crate::tide_r2::EntryDestination::Memory => crate::WorkspaceTab::Echo,
        crate::tide_r2::EntryDestination::Team => crate::WorkspaceTab::Team,
        crate::tide_r2::EntryDestination::Lingxi => crate::WorkspaceTab::Events,
        crate::tide_r2::EntryDestination::Plugins => crate::WorkspaceTab::PluginsHub,
        crate::tide_r2::EntryDestination::Settings => crate::WorkspaceTab::Settings,
    }
}

/// 5 档思考强度配置（对应后端 `off / low / medium / high / max`）
const REASONING_EFFORT_OPTIONS: [(&str, &str); 5] = [
    ("off", "关闭"),
    ("low", "轻"),
    ("medium", "均"),
    ("high", "深"),
    ("max", "极"),
];

/// 供零豆腐块自检审计的对话工作台固定中文标签（严禁任何易乱码 Unicode / Emoji 符号）
#[allow(dead_code)]
pub const CHAT_PANEL_UI_LABELS: &[&str] = &[
    "+ 新会话",
    "按时间",
    "按标题",
    "仅 v4",
    "Prompt 预览",
    "换气整理",
    "深度思考 / 推理过程",
    "继续执行 (+80 步)",
    "继续续航 (无限)",
    "120 步",
    "300 步",
    "无限续航",
    "停止",
    "发送",
    "Tab 采纳",
    "增强",
    "增强中...",
    "撤回原稿",
    "插话纠偏",
    "立即插话",
    "加入排队",
    "实时体征",
    "待你拍板 ask_user",
    "实时工具轨迹",
    "系统提示词预览",
    "复制全文",
    "关闭",
    "帮我排查当前体征与记忆状态",
    "检索 ECHO 里的关键脉络",
    "梳理今天的工作待办",
    "复制代码",
    "思考强度",
    "轻",
    "均",
    "深",
    "极",
    "选择模型",
    "99% 前缀缓存",
    "前缀已锁定",
    "前缀已重建",
    "等待遥测",
    "星枢 6 槽位",
    "人格",
    "手册",
    "索引",
    "历史",
    "材料",
    "输入",
    "活跃子任务树",
    "暂无活跃子任务",
    "刷新引擎",
    "灵境伴随",
    "语音朗读",
    "停止朗读",
    "悬浮",
    "已悬浮",
    "收起",
    "展开",
    "已归档",
    "归档",
    "恢复",
    "删除",
    "归档会话",
    "删除会话",
    "恢复会话",
    "贴图",
    "待发送图片",
    "图片预览",
    "回到底部",
    "加载更早历史",
    "一键恢复会话",
    "肺活量",
    "换气",
    "视觉门禁",
    "前往模型设置开启图片识别",
    "运行预设",
    "按需 PTC",
    "PTC: 开",
    "PTC: 关",
    "PTC: 只读禁用",
    "PTC 阶段进度",
    "切换会话运行预设 (Preset)",
    "只读安全",
    "内置",
    "自定义",
    "六槽令牌分布",
    "dSB 三态打包决策",
    "Watchdog 行为监督",
    "Harness v4 工程驾驶舱",
    "工程",
];

/// 图片对话安全配额（与加固后端保持一致）
pub const MAX_PENDING_IMAGES: usize = 6;
pub const MAX_SINGLE_IMAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TOTAL_IMAGES_BYTES: usize = 12 * 1024 * 1024;
const MAX_CACHED_CHAT_TEXTURES: usize = 48;
const MAX_INFLIGHT_IMG_DECODES: usize = 4;
const MAX_DECODED_IMAGE_DIM: u32 = 12_000;
const MAX_DECODED_IMAGE_PIXELS: u64 = 64_000_000;
const MAX_CLIPBOARD_IMAGE_DIM: u32 = 2048;

/// 对整段 base64 图像内容计算确定性 FNV-1a 64 位哈希（混入长度）。
pub fn image_content_hash(b64: &str) -> u64 {
    let trimmed = b64.trim();
    let bytes = trimmed.as_bytes();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h ^= bytes.len() as u64;
    h = h.wrapping_mul(0x0000_0100_0000_01b3);
    h
}

/// 根据助手回复内容语义自动匹配最具表现力的 3D 编舞动作与 Live2D 表情态（向后兼容工具函数）。
#[allow(dead_code)]
pub fn detect_reply_emotion_motion(text: &str) -> Option<(&'static str, Live2DAction)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    let has_any = |keys: &[&str]| keys.iter().any(|k| lower.contains(k));

    if has_any(&[
        "竟然",
        "居然",
        "惊讶",
        "没想到",
        "出乎意料",
        "惊艳",
        "哇",
        "surpris",
        "whoa",
        "unexpected",
    ]) {
        return Some(("surprised_recoil", Live2DAction::Alert));
    }
    if has_any(&[
        "害羞",
        "脸红",
        "不好意思",
        "谢谢你",
        "多谢",
        "一直都在",
        "陪着你",
        "陪伴",
        "温暖",
        "心动",
        "shy",
        "blush",
        "thank you",
    ]) {
        return Some(("shy_fidget", Live2DAction::Happy));
    }
    if has_any(&[
        "哈哈",
        "嘻嘻",
        "嘿嘿",
        "眨眼",
        "俏皮",
        "开玩笑",
        "彩蛋",
        "小秘密",
        "wink",
        "playful",
        "hehe",
        "haha",
    ]) {
        return Some(("wink_playful", Live2DAction::Happy));
    }
    if has_any(&[
        "蝴蝶",
        "月蝶",
        "月光",
        "星穹",
        "星海",
        "优雅",
        "翩翩",
        "琉璃",
        "butterfly",
        "moonlight",
        "graceful",
    ]) {
        return Some(("butterfly_twirl", Live2DAction::Butterfly));
    }
    if has_any(&[
        "早安",
        "晚安",
        "你好",
        "欢迎回来",
        "早上好",
        "晚上好",
        "hello",
        "good morning",
        "good night",
        "welcome back",
    ]) {
        return Some(("wave_hello", Live2DAction::Happy));
    }
    if has_any(&[
        "完成", "成功", "通过", "太棒", "开心", "祝贺", "搞定", "完美", "恭喜", "celebrat",
        "congrat", "awesome", "all pass",
    ]) {
        return Some(("happy_cheer", Live2DAction::Happy));
    }
    if has_any(&[
        "分析",
        "思考",
        "推理",
        "排查",
        "原因",
        "建议",
        "步骤",
        "方案",
        "架构",
        "原理",
        "analyz",
        "think",
        "investigat",
        "architecture",
    ]) {
        return Some(("think_chin", Live2DAction::Think));
    }
    None
}

fn clean_reply_for_speech_or_whisper(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        if matches!(ch, '`' | '*' | '#' | '>' | '[' | ']') {
            continue;
        }
        let mapped = if ch.is_whitespace() { ' ' } else { ch };
        if mapped == ' ' {
            if !prev_space && !out.is_empty() {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(mapped);
            prev_space = false;
        }
        if out.chars().count() >= max_chars {
            break;
        }
    }
    let trimmed = out.trim();
    if raw.chars().count() > max_chars && !trimmed.is_empty() {
        format!("{trimmed}...")
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionSortMode {
    ByTime,
    ByTitle,
    V4Only,
}

#[allow(dead_code)]
impl SessionSortMode {
    pub const ALL: [Self; 3] = [Self::ByTime, Self::ByTitle, Self::V4Only];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ByTime => "按时间",
            Self::ByTitle => "按标题",
            Self::V4Only => "仅 v4",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepBudget {
    Preset120,
    Preset300,
    Unlimited,
}

impl StepBudget {
    #[allow(dead_code)]
    pub const ALL: [Self; 3] = [Self::Preset120, Self::Preset300, Self::Unlimited];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Preset120 => "120 步",
            Self::Preset300 => "300 步",
            Self::Unlimited => "无限续航",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Preset120 => Self::Preset300,
            Self::Preset300 => Self::Unlimited,
            Self::Unlimited => Self::Preset120,
        }
    }

    pub fn to_max_steps(self) -> Option<u32> {
        match self {
            Self::Preset120 => Some(120),
            Self::Preset300 => Some(300),
            Self::Unlimited => Some(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Warn,
    Error,
    Success,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserImage {
    pub media_type: String,
    pub data: String,
    pub size: [usize; 2],
}

/// A queued turn owns its attachments. A later draft cannot get attached
/// just because it happens to be visible when streaming finishes.
pub struct DeferredTurn {
    pub text: String,
    pub images: Vec<PendingImage>,
}

pub struct PendingImage {
    pub media_type: String,
    pub data: String,
    pub raw_bytes_len: usize,
    pub thumb: egui::TextureHandle,
    pub thumb_size: [usize; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageLightbox {
    Pending(usize),
    Message { hash: u64, size: [usize; 2] },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRowAction {
    Archive,
    Delete,
    Restore,
}

enum ClipboardJobResult {
    NoImage {
        silent: bool,
    },
    Ready {
        media_type: String,
        b64: String,
        raw_bytes_len: usize,
        color_image: egui::ColorImage,
        size: [usize; 2],
    },
    Error(String),
}

pub(crate) struct DecodedImageJobResult {
    pub(crate) hash: u64,
    pub(crate) generation: u64,
    pub(crate) color_image: Option<egui::ColorImage>,
    pub(crate) size: [usize; 2],
}

struct InflightDecodeGuard(Arc<AtomicUsize>);

impl Drop for InflightDecodeGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct ChatImageDecodeJob {
    hash: u64,
    generation: u64,
    current_generation: Arc<AtomicU64>,
    inflight: Arc<AtomicUsize>,
    raw_b64: String,
    result_tx: mpsc::Sender<DecodedImageJobResult>,
    repaint_ctx: egui::Context,
}

struct ChatImageDecodePool {
    tx: mpsc::Sender<ChatImageDecodeJob>,
    #[cfg(test)]
    workers: usize,
}

fn chat_image_decode_worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2)
        .clamp(2, MAX_INFLIGHT_IMG_DECODES)
}

impl ChatImageDecodePool {
    fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<ChatImageDecodeJob>();
        let shared_rx = Arc::new(std::sync::Mutex::new(rx));
        let target = chat_image_decode_worker_count();
        #[cfg(test)]
        let mut spawned = 0usize;
        for idx in 0..target {
            let rx = Arc::clone(&shared_rx);
            if std::thread::Builder::new()
                .name(format!("agentsoul-img-pool-{idx}"))
                .spawn(move || loop {
                    let job = match rx.lock() {
                        Ok(guard) => match guard.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        },
                        Err(_) => break,
                    };
                    let _guard = InflightDecodeGuard(Arc::clone(&job.inflight));
                    // 会话已切换时在 base64 与 PNG 解压前立即丢弃过期任务
                    if job.generation != job.current_generation.load(Ordering::Acquire) {
                        continue;
                    }
                    let decoded = decode_chat_image_base64_safe(&job.raw_b64);
                    if job.generation != job.current_generation.load(Ordering::Acquire) {
                        continue;
                    }
                    let result = match decoded {
                        Some((color_image, size)) => DecodedImageJobResult {
                            hash: job.hash,
                            generation: job.generation,
                            color_image: Some(color_image),
                            size,
                        },
                        None => DecodedImageJobResult {
                            hash: job.hash,
                            generation: job.generation,
                            color_image: None,
                            size: [0, 0],
                        },
                    };
                    if job.result_tx.send(result).is_ok() {
                        crate::frame_scheduler::request_repaint_if_visible(&job.repaint_ctx);
                    }
                })
                .is_ok()
            {
                #[cfg(test)]
                {
                    spawned += 1;
                }
            }
        }
        Self {
            tx,
            #[cfg(test)]
            workers: spawned,
        }
    }

    fn submit(&self, job: ChatImageDecodeJob) -> Result<(), mpsc::SendError<ChatImageDecodeJob>> {
        self.tx.send(job)
    }
}

fn shared_chat_image_decode_pool() -> &'static ChatImageDecodePool {
    static POOL: std::sync::OnceLock<ChatImageDecodePool> = std::sync::OnceLock::new();
    POOL.get_or_init(ChatImageDecodePool::spawn)
}

fn request_chat_image_decode_if_room_fields(
    ctx: &egui::Context,
    hash: u64,
    b64: &str,
    failed: &HashSet<u64>,
    decoding: &mut HashSet<u64>,
    inflight_count: &Arc<AtomicUsize>,
    result_tx: &mpsc::Sender<DecodedImageJobResult>,
    generation: u64,
    current_generation: &Arc<AtomicU64>,
) {
    if failed.contains(&hash) || decoding.contains(&hash) {
        return;
    }
    let cur_inflight = inflight_count.load(Ordering::SeqCst);
    if cur_inflight >= MAX_INFLIGHT_IMG_DECODES || decoding.len() >= MAX_INFLIGHT_IMG_DECODES {
        crate::frame_scheduler::request_repaint_after_if_visible(ctx, Duration::from_millis(60));
        return;
    }
    decoding.insert(hash);
    inflight_count.fetch_add(1, Ordering::SeqCst);
    let job = ChatImageDecodeJob {
        hash,
        generation,
        current_generation: Arc::clone(current_generation),
        inflight: Arc::clone(inflight_count),
        raw_b64: b64.trim().to_string(),
        result_tx: result_tx.clone(),
        repaint_ctx: ctx.clone(),
    };
    if shared_chat_image_decode_pool().submit(job).is_err() {
        inflight_count.fetch_sub(1, Ordering::SeqCst);
        decoding.remove(&hash);
        crate::frame_scheduler::request_repaint_after_if_visible(ctx, Duration::from_millis(240));
    }
}

/// 安全解码历史消息中的 base64 图片：先校验尺寸并施加解压内存上限。
pub fn decode_chat_image_base64_safe(raw_b64: &str) -> Option<(egui::ColorImage, [usize; 2])> {
    use base64::Engine as _;
    let trimmed = raw_b64.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SINGLE_IMAGE_BYTES.saturating_mul(2) {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed.as_bytes())
        .ok()?;
    decode_chat_image_bytes_safe(&bytes)
}

fn decode_chat_image_bytes_safe(bytes: &[u8]) -> Option<(egui::ColorImage, [usize; 2])> {
    if bytes.is_empty() || bytes.len() > MAX_SINGLE_IMAGE_BYTES.saturating_mul(2) {
        return None;
    }
    let dim_reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let (w, h) = dim_reader.into_dimensions().ok()?;
    let pixels = (w as u64).saturating_mul(h as u64);
    if w == 0
        || h == 0
        || w > MAX_DECODED_IMAGE_DIM
        || h > MAX_DECODED_IMAGE_DIM
        || pixels == 0
        || pixels > MAX_DECODED_IMAGE_PIXELS
    {
        return None;
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODED_IMAGE_DIM);
    limits.max_image_height = Some(MAX_DECODED_IMAGE_DIM);
    limits.max_alloc = Some(MAX_DECODED_IMAGE_PIXELS.saturating_mul(4));
    reader.limits(limits);
    let img = reader.decode().ok()?;
    let rgba = img.to_rgba8();
    let (rw, rh) = (rgba.width() as usize, rgba.height() as usize);
    if rw == 0 || rh == 0 {
        return None;
    }
    Some((
        egui::ColorImage::from_rgba_unmultiplied([rw, rh], rgba.as_raw()),
        [rw, rh],
    ))
}

fn read_and_encode_clipboard_image_blocking(silent_if_no_image: bool) -> ClipboardJobResult {
    use base64::Engine as _;
    let Ok(mut cb) = arboard::Clipboard::new() else {
        return ClipboardJobResult::NoImage {
            silent: silent_if_no_image,
        };
    };
    let Ok(img) = cb.get_image() else {
        return ClipboardJobResult::NoImage {
            silent: silent_if_no_image,
        };
    };
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || w > 12_000 || h > 12_000 {
        return ClipboardJobResult::Error("剪贴板图片尺寸超出支持范围".to_string());
    }
    let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, img.bytes.into_owned()) else {
        return ClipboardJobResult::Error("剪贴板位图缓冲区格式异常".to_string());
    };
    let mut dynimg = image::DynamicImage::ImageRgba8(buf);
    if dynimg.width() > MAX_CLIPBOARD_IMAGE_DIM || dynimg.height() > MAX_CLIPBOARD_IMAGE_DIM {
        dynimg = dynimg.resize(
            MAX_CLIPBOARD_IMAGE_DIM,
            MAX_CLIPBOARD_IMAGE_DIM,
            image::imageops::FilterType::Triangle,
        );
    }

    let mut png: Vec<u8> = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png);
        if dynimg
            .write_to(&mut cursor, image::ImageFormat::Png)
            .is_err()
        {
            return ClipboardJobResult::Error("PNG 编码失败".to_string());
        }
    }
    let media_type: &str;
    let payload_bytes: Vec<u8>;
    if png.len() <= MAX_SINGLE_IMAGE_BYTES {
        media_type = "image/png";
        payload_bytes = png;
    } else {
        let shrunk = dynimg.resize(1440, 1440, image::imageops::FilterType::Triangle);
        let mut jpeg: Vec<u8> = Vec::new();
        {
            let mut cursor = std::io::Cursor::new(&mut jpeg);
            let _ = shrunk.write_to(&mut cursor, image::ImageFormat::Jpeg);
        }
        if jpeg.is_empty() || jpeg.len() > MAX_SINGLE_IMAGE_BYTES {
            return ClipboardJobResult::Error("单张图片压缩后仍超过 4 MB 上限".to_string());
        }
        dynimg = shrunk;
        media_type = "image/jpeg";
        payload_bytes = jpeg;
    }

    let rgba = dynimg.to_rgba8();
    let (rw, rh) = (rgba.width() as usize, rgba.height() as usize);
    let color_image = egui::ColorImage::from_rgba_unmultiplied([rw, rh], rgba.as_raw());
    let b64 = base64::engine::general_purpose::STANDARD.encode(&payload_bytes);
    ClipboardJobResult::Ready {
        media_type: media_type.to_string(),
        b64,
        raw_bytes_len: payload_bytes.len(),
        color_image,
        size: [rw, rh],
    }
}

#[derive(Debug, Clone)]
pub enum ChatEntry {
    User {
        text: String,
        time: Option<String>,
        is_steer: bool,
        images: Vec<UserImage>,
    },
    Assistant {
        text: String,
        reasoning: String,
        reasoning_open: bool,
        streaming: bool,
        time: Option<String>,
    },
    ToolCall {
        call_id: Option<String>,
        name: String,
        args_summary: String,
        result_summary: Option<String>,
        ok: Option<bool>,
        parallel: bool,
        expanded: bool,
    },
    HmmPush {
        ptr: String,
        snippet: String,
        weight: f64,
        topic_shifted: bool,
    },
    SystemNotice {
        kind: NoticeKind,
        title: String,
        detail: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VirtualFlowItem {
    start: usize,
    end: usize,
    tool_group: bool,
}

#[derive(Debug, Clone, Default)]
struct FenwickHeightIndex {
    values: Vec<f32>,
    tree: Vec<f32>,
}

impl FenwickHeightIndex {
    fn reset(&mut self, heights: impl IntoIterator<Item = f32>) {
        self.values.clear();
        self.values.extend(heights);
        self.tree.clear();
        self.tree.resize(self.values.len() + 1, 0.0);
        for (index, value) in self.values.iter().copied().enumerate() {
            let mut node = index + 1;
            while node < self.tree.len() {
                self.tree[node] += value;
                node += node & node.wrapping_neg();
            }
        }
    }

    fn push(&mut self, height: f32) {
        let index = self.values.len();
        self.values.push(height);
        self.tree.push(0.0);
        let node = index + 1;
        let range_start = node - (node & node.wrapping_neg());
        let value = height + self.prefix_sum(index) - self.prefix_sum(range_start);
        self.tree[node] = value;
    }

    fn set(&mut self, index: usize, height: f32) -> f32 {
        let Some(old) = self.values.get_mut(index) else {
            return 0.0;
        };
        let height = height.max(1.0);
        let delta = height - *old;
        if !delta.is_finite() || delta.abs() < 0.05 {
            return 0.0;
        }
        *old = height;
        let mut node = index + 1;
        while node < self.tree.len() {
            self.tree[node] += delta;
            node += node & node.wrapping_neg();
        }
        delta
    }

    fn prefix_sum(&self, mut count: usize) -> f32 {
        let mut sum = 0.0;
        while count > 0 {
            sum += self.tree[count];
            count &= count - 1;
        }
        sum
    }

    fn total(&self) -> f32 {
        self.prefix_sum(self.values.len())
    }

    fn find_index(&self, offset: f32) -> usize {
        if self.values.is_empty() {
            return 0;
        }
        let target = offset.max(0.0);
        let mut index = 0usize;
        let mut accumulated = 0.0;
        let mut bit = 1usize;
        while bit < self.tree.len() {
            bit <<= 1;
        }
        bit >>= 1;
        while bit > 0 {
            let next = index + bit;
            if next < self.tree.len() && accumulated + self.tree[next] <= target {
                index = next;
                accumulated += self.tree[next];
            }
            bit >>= 1;
        }
        index.min(self.values.len() - 1)
    }
}

#[derive(Debug, Clone, Default)]
struct MessageFlowLayout {
    session_id: Option<String>,
    tail_limit: usize,
    width_bits: u32,
    theme: Option<ThemeId>,
    messages_epoch: u64,
    message_count: usize,
    dirty: bool,
    items: Vec<VirtualFlowItem>,
    heights: FenwickHeightIndex,
}

impl MessageFlowLayout {
    fn invalidate(&mut self) {
        self.dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        messages: &[ChatEntry],
        durations: &HashMap<String, u64>,
        session_id: Option<&str>,
        tail_limit: usize,
        width: f32,
        theme: ThemeId,
        messages_epoch: u64,
    ) {
        let width_bits = width.to_bits();
        let reset = self.dirty
            || self.session_id.as_deref() != session_id
            || self.tail_limit != tail_limit
            || self.width_bits != width_bits
            || self.theme != Some(theme)
            || self.messages_epoch != messages_epoch
            || messages.len() < self.message_count;
        if reset {
            self.dirty = false;
            self.session_id = session_id.map(str::to_owned);
            self.tail_limit = tail_limit;
            self.width_bits = width_bits;
            self.theme = Some(theme);
            self.messages_epoch = messages_epoch;
            self.items.clear();
            self.heights.reset(std::iter::empty());
            let segments = group_message_flow(messages, durations);
            let mut heights = Vec::with_capacity(segments.len());
            for segment in segments {
                match segment {
                    FlowRenderSegment::Single(index) => {
                        self.items.push(VirtualFlowItem {
                            start: index,
                            end: index + 1,
                            tool_group: false,
                        });
                        heights.push(estimated_message_height(&messages[index], width));
                    }
                    FlowRenderSegment::ToolGroup(span) => {
                        self.items.push(VirtualFlowItem {
                            start: span.start,
                            end: span.end,
                            tool_group: true,
                        });
                        heights.push(58.0);
                    }
                }
            }
            self.heights.reset(heights);
            self.message_count = messages.len();
            return;
        }

        for index in self.message_count..messages.len() {
            if matches!(messages[index], ChatEntry::ToolCall { .. })
                && self.items.last().is_some_and(|item| item.tool_group && item.end == index)
            {
                if let Some(last) = self.items.last_mut() {
                    last.end = index + 1;
                }
            } else {
                self.items.push(VirtualFlowItem {
                    start: index,
                    end: index + 1,
                    tool_group: matches!(messages[index], ChatEntry::ToolCall { .. }),
                });
                self.heights.push(estimated_message_height(&messages[index], width));
            }
        }
        self.message_count = messages.len();
        if let Some((index, entry)) = messages.iter().enumerate().next_back() {
            if matches!(entry, ChatEntry::Assistant { streaming: true, .. }) {
                if let Some(item_index) = self
                    .items
                    .iter()
                    .position(|item| !item.tool_group && item.start == index)
                {
                    self.heights
                        .set(item_index, estimated_message_height(entry, width));
                }
            }
        }
    }

    fn visible_range(&self, offset: f32, height: f32, overscan: usize) -> std::ops::Range<usize> {
        if self.items.is_empty() {
            return 0..0;
        }
        let first = self.heights.find_index(offset);
        let last = self.heights.find_index(offset + height.max(1.0));
        first.saturating_sub(overscan)..(last + 1 + overscan).min(self.items.len())
    }
}

/// Safely extracts a `ToolGroupSpan` for a virtual layout item.
/// Returns `None` instead of panicking if `messages` mutated out from under the cached layout.
fn resolve_tool_group_span(
    messages: &[ChatEntry],
    durations: &HashMap<String, u64>,
    item: VirtualFlowItem,
) -> Option<tool_group::ToolGroupSpan> {
    if item.start >= item.end || item.end > messages.len() {
        return None;
    }
    let mut span = group_message_flow(&messages[item.start..item.end], durations)
        .into_iter()
        .find_map(|segment| match segment {
            FlowRenderSegment::ToolGroup(span) => Some(span),
            FlowRenderSegment::Single(_) => None,
        })?;
    span.start = item.start;
    span.end = item.end;
    Some(span)
}

fn estimated_message_height(entry: &ChatEntry, width: f32) -> f32 {
    let chars_per_line = (width / (type_scale::BODY * 0.56).max(5.0)).max(12.0);
    let estimate_text = |text: &str| {
        let newlines = text.bytes().filter(|byte| *byte == b'\n').count();
        let wrapped = (text.len() as f32 / chars_per_line).ceil().max(1.0);
        (newlines as f32 + wrapped) * (type_scale::BODY + 7.0)
    };
    match entry {
        ChatEntry::User { text, images, .. } => {
            24.0 + estimate_text(text) + if images.is_empty() { 0.0 } else { 188.0 }
        }
        ChatEntry::Assistant { text, reasoning, .. } => {
            42.0 + estimate_text(text) + if reasoning.is_empty() { 0.0 } else { 34.0 }
        }
        ChatEntry::ToolCall { .. } => 58.0,
        ChatEntry::HmmPush { snippet, .. } => 54.0 + estimate_text(snippet),
        ChatEntry::SystemNotice { detail, .. } => 48.0 + estimate_text(detail),
    }
    .clamp(36.0, 1200.0)
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct StepLimitBanner {
    pub step: u32,
    pub max_steps: u32,
    pub can_continue: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct ToolTraceEntry {
    pub call_id: Option<String>,
    pub name: String,
    pub summary: String,
    pub ok: Option<bool>,
    pub parallel: bool,
}

/// 单会话独立流式隔离状态 —— 彻底根治切会话 SSE 窜流。
#[derive(Debug, Clone, Default)]
pub struct SessionStreamState {
    pub messages: Vec<ChatEntry>,
    pub streaming: bool,
    pub current_step: u32,
    pub active_max_steps: u32,
    pub active_unlimited: bool,
    pub active_safety_cap: Option<u32>,
    pub step_limit_banner: Option<StepLimitBanner>,
    pub tool_trace: Vec<ToolTraceEntry>,
    pub focus: FocusCapsuleState,
    pub ptc_checkpoints_by_call: HashMap<String, Vec<PtcCheckpointItem>>,
    pub ptc_description_by_call: HashMap<String, String>,
    pub active_ptc_checkpoints: Vec<PtcCheckpointItem>,
    pub active_ptc_description: Option<String>,
}

impl SessionStreamState {
    fn ensure_streaming_assistant(&mut self) {
        let already = matches!(
            self.messages.last(),
            Some(ChatEntry::Assistant {
                streaming: true,
                ..
            })
        );
        if !already {
            self.messages.push(ChatEntry::Assistant {
                text: String::new(),
                reasoning: String::new(),
                reasoning_open: false,
                streaming: true,
                time: None,
            });
        }
    }

    fn finish_streaming_assistant(&mut self) {
        if let Some(ChatEntry::Assistant {
            text,
            reasoning,
            streaming,
            ..
        }) = self.messages.last_mut()
        {
            *streaming = false;
            if text.is_empty() && reasoning.is_empty() {
                self.messages.pop();
            }
        }
    }

    fn finish_streaming_assistant_if_nonempty(&mut self) {
        if let Some(ChatEntry::Assistant {
            text,
            reasoning,
            streaming,
            ..
        }) = self.messages.last_mut()
        {
            if !text.is_empty() || !reasoning.is_empty() {
                *streaming = false;
            } else {
                self.messages.pop();
            }
        }
    }

    fn push_tool_trace(&mut self, item: ToolTraceEntry) {
        self.tool_trace.push(item);
        if self.tool_trace.len() > 24 {
            let drain_n = self.tool_trace.len() - 24;
            self.tool_trace.drain(0..drain_n);
        }
    }
}

/// 窄窗口 (`< 960px`) 单页栈式切换页签，零丢草稿。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NarrowWorkspacePage {
    List,
    #[default]
    Chat,
    Artifacts,
}

const NEW_CHAT_DRAFT_KEY: &str = "__new_chat__";

/// 跨会话导航 / 动作信号（由 `main.rs` 消费）。
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceCrossNav {
    OpenTabKey(String),
    OpenSettings(Option<String>, String),
    OpenTeamDualSpawn,
    OpenEchoObservatory,
    OpenKernelDiagnostics,
}

/// 原生流式对话 & Antigravity 级三栏超级工作台状态。
pub struct ChatPanelState {
    pub initialized: bool,
    /// Main-window renderer uses this flag to select the solid Focus canvas.
    pub review_mode_active: bool,
    pub pending_open_role_popover: bool,

    // 左栏：会话列表
    pub sessions: Vec<SessionMeta>,
    pub sessions_loading: bool,
    pub sessions_error: Option<String>,
    pub sessions_loaded_once: bool,
    pub sessions_using_cache: bool,
    pub sessions_last_synced_at: Option<std::time::Instant>,
    pub session_filter: String,
    pub session_sort: SessionSortMode,
    pub selected_session_id: Option<String>,
    pub selected_session_title: Option<String>,
    pub frames_loading: bool,
    pub frames_error: Option<String>,
    pub frames_tail_limit: usize,
    pub frames_truncated: bool,

    // 中栏：当前选中会话对话流 & SSE 实时状态（并由 `session_streams` 隔离全部后台会话）
    pub messages: Vec<ChatEntry>,
    messages_epoch: u64,
    message_layout: MessageFlowLayout,
    pub streaming: bool,
    pub streaming_session_id: Option<String>,
    pub current_step: u32,
    pub active_max_steps: u32,
    pub active_unlimited: bool,
    pub active_safety_cap: Option<u32>,
    pub step_budget: StepBudget,
    pub step_limit_banner: Option<StepLimitBanner>,
    pub auto_scroll_bottom: bool,
    /// 智能滚动贴底：用户主动向上滚动离底超过容差时为 `true`，暂停自动强抢滚动条
    pub user_scrolled_up: bool,
    /// 智能滚动帧间追踪：区分「用户向上滚」与「流式输出导致内容增高」
    pub last_scroll_offset_y: f32,
    pub last_scroll_content_h: f32,
    pub scroll_lock_grace_frames: u8,
    /// 多会话 SSE 严格隔离容器（彻底防窜流 + 左栏后台脉冲灯）
    pub session_streams: HashMap<String, SessionStreamState>,

    // 弹性三栏布局尺寸 & 弹簧收纳
    pub left_rail_open: bool,
    pub left_rail_width: f32,
    compact_layout: bool,
    compact_inspector: bool,
    pub zen_mode: bool,
    /// ION 04 三态工作窗。仅由工作台消费，协议层保持不变。
    pub ion_window_mode: IonWindowMode,
    pub ion_previous_mode: Option<IonWindowMode>,
    pub workspace_group_filter: String,
    pub continue_last_mode: IonWindowMode,
    pub comparison_candidates: Vec<String>,
    pub selected_candidate: Option<usize>,
    pub retry_draft: Option<String>,
    pub retry_notice: Option<String>,
    pub layout_springs: SpringPool,

    // 子模块 UI 状态
    pub left_rail_ui: LeftRailUiState,
    pub tool_group_ui: ToolGroupUiState,
    pub focus_capsule: FocusCapsuleState,
    pub composer_ui: ComposerUiState,
    pub inspector: RightInspectorState,

    // 项目/轮次/三稿评选持久化索引与响应式视图状态
    pub project_index: WorkspaceProjectIndex,
    pub active_project_id: Option<String>,
    pub active_round_id: Option<String>,
    pub viewing_group_id: Option<String>,
    pub viewing_version: Option<u32>,
    pub target_group_id: Option<String>,
    pub fullpage_review_active: bool,
    pub narrow_band_active: bool,
    pub narrow_page: NarrowWorkspacePage,
    pub pin_picker_message_key: Option<String>,
    pub pin_picker_scope: MemoryScope,
    pub has_unread_progress: bool,
    pub pending_scroll_restore: Option<f32>,
    last_persisted_draft: String,
    draft_asset_textures: HashMap<String, (egui::TextureHandle, [usize; 2])>,
    failed_draft_asset_paths: HashSet<String>,
    pending_group_session_binds: VecDeque<(String, String, String)>,
    pending_steer_session_id: Option<String>,

    // 输入坞与控制动作
    pub input_text: String,
    pub pending_first_message: Option<String>,
    first_images: Vec<PendingImage>,
    first_workspace: Option<Option<String>>,
    turn_queues: HashMap<String, Vec<DeferredTurn>>,
    pub create_session_busy: bool,
    pub steer_busy: bool,
    pub abort_busy: bool,
    pub compact_busy: bool,
    pub last_compact_note: Option<String>,

    // Prompt 预览暗玻璃模态窗
    pub prompt_modal_open: bool,
    pub prompt_loading: bool,
    pub prompt_preview: Option<PromptPreviewResponse>,
    pub prompt_error: Option<String>,
    pub prompt_copied_until: f32,

    // 待拍板 ask_user + 实时工具轨迹
    pub open_questions: Vec<QuestionItem>,
    pub questions_loading: bool,
    pub question_drafts: BTreeMap<String, String>,
    pub answering_question_id: Option<String>,
    pub tool_trace: Vec<ToolTraceEntry>,
    #[allow(dead_code)]
    pub known_tool_count: Option<usize>,

    // 模型目录 + 5 档思考强度 + 99% 前缀缓存 + 星枢 6 槽位 + 子任务树
    pub selectable_models: Option<SelectableModelsResponse>,
    pub models_loading: bool,
    pub models_error: Option<String>,
    pub selected_provider: Option<String>,
    pub selected_model: Option<String>,
    pub reasoning_effort: String,
    pub model_picker_open: bool,
    /// 对标 DSH：在对话模型选择器点选任意内置/自定义模型时，是否同时设为全局默认（新会话自动沿用）
    pub sync_model_to_global: bool,
    pub model_switching: bool,
    pub last_cache_telemetry: Option<CacheTelemetrySnapshot>,
    pub engine_snapshot: Option<SessionEngineSnapshot>,
    pub engine_loading: bool,
    pub pending_engine_refresh: bool,
    // v3.2.0 原生 Harness Preset 一键切换 + 按需 PTC 开关状态
    pub harness_presets: Vec<HarnessPresetItem>,
    pub presets_loaded: bool,
    pub presets_loading: bool,
    pub active_preset_id: String,
    pub active_preset_name: String,
    pub active_ptc_enabled: bool,
    pub active_preset_readonly: bool,
    pub preset_switching: bool,
    pub preset_picker_open: bool,
    pub pending_preset_sync: Option<(Option<String>, Option<bool>)>,
    pub pending_preset_fetch: bool,
    // 提案 C：会话上下文肺活量与一键优雅换气
    pub context_vitals: Option<ContextVitalsResponse>,
    pub huanqi_busy: bool,
    pub pending_vitals_refresh: bool,
    pub pending_checkpoint_refresh: bool,
    pub pending_frames_refresh: bool,
    pub last_vitals_poll_elapsed: f32,
    pub last_vitals_session_id: Option<String>,
    pub pending_open_settings: Option<(Option<String>, String)>,
    pub pending_cross_nav: Option<WorkspaceCrossNav>,
    pub pending_powertools_nav: Option<PowertoolsNav>,

    // Live2D 实时流式口型能量包络
    pub(crate) streaming_text_energy: f32,

    // Chat 伴随灵境与 AffectiveDirector 6 态声画情绪闭环
    pub companion_pip_expanded: bool,
    pub affective: AffectiveDirector,
    pub pending_companion_whisper: Option<String>,
    pub pending_open_floating_companion: bool,
    pub pending_companion_toast: Option<(String, bool)>,

    // 图片对话（异步剪贴板 + 有界 LRU 纹理缓存 + 灯箱）
    pub pending_images: Vec<PendingImage>,
    pub preview_lightbox: Option<ImageLightbox>,
    clip_busy: bool,
    clip_tx: mpsc::Sender<ClipboardJobResult>,
    clip_rx: mpsc::Receiver<ClipboardJobResult>,
    image_texture_cache: Vec<(u64, egui::TextureHandle)>,
    failed_image_hashes: HashSet<u64>,
    decoding_image_hashes: HashSet<u64>,
    inflight_decode_threads: Arc<AtomicUsize>,
    pub(crate) image_cache_generation: u64,
    pub(crate) image_cache_generation_atomic: Arc<AtomicU64>,
    pub(crate) img_decode_tx: mpsc::Sender<DecodedImageJobResult>,
    img_decode_rx: mpsc::Receiver<DecodedImageJobResult>,

    // 会话归档箱
    pub show_archived: bool,
    pub archived_sessions: Vec<SessionMeta>,
    pub viewing_archived_session: Option<SessionMeta>,
    #[allow(dead_code)]
    pub session_menu_id: Option<String>,
    #[allow(dead_code)]
    pub session_menu_pos: Option<Pos2>,
    #[allow(dead_code)]
    pub pending_session_action: Option<(String, SessionRowAction)>,

    // v2.2 资产缓存（公私双轨 Welcome Hero + 徽章 Atlas）与动态输入舱高度测量
    asset_locator: V22AssetLocator,
    prefs_dir: Option<std::path::PathBuf>,
    asset_cache: TextureLruCache,
    tide_r2_assets: crate::tide_r2::TideR2Assets,
    last_composer_height: f32,
    last_focus_height: f32,
    pub(crate) last_composer_rect: Option<Rect>,
    pub(crate) last_left_rail_rect: Option<Rect>,
    pub(crate) last_chat_header_rect: Option<Rect>,
    pub(crate) last_chat_center_rect: Option<Rect>,
    #[cfg(test)]
    pub(crate) last_focus_rect: Option<Rect>,
}

impl Default for ChatPanelState {
    fn default() -> Self {
        let (clip_tx, clip_rx) = mpsc::channel();
        let (img_decode_tx, img_decode_rx) = mpsc::channel();
        Self {
            initialized: false,
            review_mode_active: false,
            pending_open_role_popover: false,
            sessions: Vec::new(),
            sessions_loading: false,
            sessions_error: None,
            sessions_loaded_once: false,
            sessions_using_cache: false,
            sessions_last_synced_at: None,
            session_filter: String::new(),
            session_sort: SessionSortMode::ByTime,
            selected_session_id: None,
            selected_session_title: None,
            frames_loading: false,
            frames_error: None,
            frames_tail_limit: 300,
            frames_truncated: false,
            messages: Vec::new(),
            messages_epoch: 0,
            message_layout: MessageFlowLayout::default(),
            streaming: false,
            streaming_session_id: None,
            current_step: 0,
            active_max_steps: 120,
            active_unlimited: false,
            active_safety_cap: None,
            step_budget: StepBudget::Preset120,
            step_limit_banner: None,
            auto_scroll_bottom: false,
            user_scrolled_up: false,
            last_scroll_offset_y: 0.0,
            last_scroll_content_h: 0.0,
            scroll_lock_grace_frames: 0,
            session_streams: HashMap::new(),
            left_rail_open: true,
            left_rail_width: 240.0,
            compact_layout: false,
            compact_inspector: false,
            zen_mode: false,
            ion_window_mode: IonWindowMode::Together,
            ion_previous_mode: None,
            workspace_group_filter: String::new(),
            continue_last_mode: IonWindowMode::Together,
            comparison_candidates: Vec::new(),
            selected_candidate: None,
            retry_draft: None,
            retry_notice: None,
            layout_springs: SpringPool::new(),
            left_rail_ui: LeftRailUiState::default(),
            tool_group_ui: ToolGroupUiState::default(),
            focus_capsule: FocusCapsuleState::default(),
            composer_ui: ComposerUiState::default(),
            inspector: RightInspectorState::default(),
            project_index: WorkspaceProjectIndex::default(),
            active_project_id: None,
            active_round_id: None,
            viewing_group_id: None,
            viewing_version: None,
            target_group_id: None,
            fullpage_review_active: false,
            narrow_band_active: false,
            narrow_page: NarrowWorkspacePage::Chat,
            pin_picker_message_key: None,
            pin_picker_scope: MemoryScope::ThisRound,
            has_unread_progress: false,
            pending_scroll_restore: None,
            last_persisted_draft: String::new(),
            draft_asset_textures: HashMap::new(),
            failed_draft_asset_paths: HashSet::new(),
            pending_group_session_binds: VecDeque::new(),
            pending_steer_session_id: None,
            input_text: String::new(),
            pending_first_message: None,
            first_images: Vec::new(),
            first_workspace: None,
            turn_queues: HashMap::new(),
            create_session_busy: false,
            steer_busy: false,
            abort_busy: false,
            compact_busy: false,
            last_compact_note: None,
            prompt_modal_open: false,
            prompt_loading: false,
            prompt_preview: None,
            prompt_error: None,
            prompt_copied_until: 0.0,
            open_questions: Vec::new(),
            questions_loading: false,
            question_drafts: BTreeMap::new(),
            answering_question_id: None,
            tool_trace: Vec::new(),
            known_tool_count: None,
            selectable_models: None,
            models_loading: false,
            models_error: None,
            selected_provider: None,
            selected_model: None,
            reasoning_effort: "medium".to_string(),
            model_picker_open: false,
            sync_model_to_global: true,
            model_switching: false,
            last_cache_telemetry: None,
            engine_snapshot: None,
            engine_loading: false,
            pending_engine_refresh: false,
            harness_presets: Vec::new(),
            presets_loaded: false,
            presets_loading: false,
            active_preset_id: "yanqing-all".to_string(),
            active_preset_name: "全能探索".to_string(),
            active_ptc_enabled: true,
            active_preset_readonly: false,
            preset_switching: false,
            preset_picker_open: false,
            pending_preset_sync: None,
            pending_preset_fetch: false,
            context_vitals: None,
            huanqi_busy: false,
            pending_vitals_refresh: false,
            pending_checkpoint_refresh: false,
            pending_frames_refresh: false,
            last_vitals_poll_elapsed: -30.0,
            last_vitals_session_id: None,
            pending_open_settings: None,
            pending_cross_nav: None,
            pending_powertools_nav: None,
            streaming_text_energy: 0.0,
            companion_pip_expanded: true,
            affective: AffectiveDirector::new(),
            pending_companion_whisper: None,
            pending_open_floating_companion: false,
            pending_companion_toast: None,
            pending_images: Vec::new(),
            preview_lightbox: None,
            clip_busy: false,
            clip_tx,
            clip_rx,
            image_texture_cache: Vec::new(),
            failed_image_hashes: HashSet::new(),
            decoding_image_hashes: HashSet::new(),
            inflight_decode_threads: Arc::new(AtomicUsize::new(0)),
            image_cache_generation: 0,
            image_cache_generation_atomic: Arc::new(AtomicU64::new(0)),
            img_decode_tx,
            img_decode_rx,
            show_archived: false,
            archived_sessions: Vec::new(),
            viewing_archived_session: None,
            session_menu_id: None,
            session_menu_pos: None,
            pending_session_action: None,
            asset_locator: V22AssetLocator::discover(None),
            prefs_dir: None,
            asset_cache: TextureLruCache::new(),
            tide_r2_assets: crate::tide_r2::TideR2Assets::default(),
            last_composer_height: 152.0,
            last_focus_height: 0.0,
            last_composer_rect: None,
            last_left_rail_rect: None,
            last_chat_header_rect: None,
            last_chat_center_rect: None,
            #[cfg(test)]
            last_focus_rect: None,
        }
    }
}

impl ChatPanelState {
    pub fn active_ion_mode(&self) -> crate::ion::IonWindowMode { self.ion_window_mode }

    pub fn set_ion_window_mode(&mut self, mode: IonWindowMode) {
        self.ion_window_mode = mode;
        self.continue_last_mode = mode;
        self.zen_mode = mode == IonWindowMode::Focus;
    }

    #[allow(dead_code)]
    pub fn toggle_ion_focus(&mut self) {
        self.set_ion_window_mode(self.ion_window_mode.toggle_together_focus());
    }

    pub fn enter_focus_for_review(&mut self) {
        self.review_mode_active = true;
        if self.ion_window_mode != IonWindowMode::Focus {
            self.ion_previous_mode = Some(self.ion_window_mode);
            self.set_ion_window_mode(IonWindowMode::Focus);
        }
    }

    pub fn exit_review_focus(&mut self) {
        self.review_mode_active = false;
        self.fullpage_review_active = false;
        if let Some(previous) = self.ion_previous_mode.take() {
            self.set_ion_window_mode(previous);
        }
    }

    pub fn active_draft_key(&self) -> String {
        self.selected_session_id
            .clone()
            .unwrap_or_else(|| NEW_CHAT_DRAFT_KEY.to_string())
    }

    pub fn persist_project_index(&self) {
        if let Some(dir) = self.prefs_dir.as_deref() {
            let _ = self.project_index.save_atomic(dir);
        }
    }

    pub fn save_active_draft_to_index(&mut self) {
        let key = self.active_draft_key();
        self.project_index.save_draft(&key, &self.input_text);
        self.project_index.resume.last_scroll_offset = self.last_scroll_offset_y;
        self.last_persisted_draft = self.input_text.clone();
        self.persist_project_index();
    }

    pub fn restore_draft_for_key(&mut self, key: &str) {
        self.input_text = self.project_index.load_draft(key);
        self.last_persisted_draft = self.input_text.clone();
    }

    pub fn peek_draft_asset_texture(&self, path: &str) -> Option<(egui::TextureId, [usize; 2])> {
        self.draft_asset_textures
            .get(path)
            .map(|(tex, sz)| (tex.id(), *sz))
    }

    fn ensure_draft_asset_textures_loaded(&mut self, ctx: &egui::Context) {
        if !self.inspector.open && !self.review_mode_active && !self.fullpage_review_active {
            return;
        }
        let mut candidate_paths = Vec::new();
        if let Some(pid) = self
            .inspector
            .review_project_id
            .as_deref()
            .or(self.active_project_id.as_deref())
        {
            if let Some(proj) = self.project_index.find_project(pid) {
                let rid = self
                    .inspector
                    .review_round_id
                    .as_deref()
                    .or(self.active_round_id.as_deref())
                    .or(proj.active_round_id.as_deref());
                if let Some(round) = rid.and_then(|r| proj.rounds.iter().find(|x| x.id == r)) {
                    for g in &round.groups {
                        for dv in &g.versions {
                            if let Some(p) = dv.asset_path.as_deref() {
                                if !p.is_empty() && !p.starts_with("gallery:") {
                                    candidate_paths.push(p.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        for path in candidate_paths {
            if self.draft_asset_textures.contains_key(&path)
                || self.failed_draft_asset_paths.contains(&path)
            {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                if let Some((color_image, size)) = decode_chat_image_bytes_safe(&bytes) {
                    let tex = ctx.load_texture(
                        format!("draft_asset_{}", self.draft_asset_textures.len()),
                        color_image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.draft_asset_textures.insert(path, (tex, size));
                    continue;
                }
            }
            self.failed_draft_asset_paths.insert(path);
        }
    }

    pub fn viewing_draft_label(&self) -> String {
        if let (Some(pid), Some(rid), Some(gid)) = (
            self.active_project_id
                .as_deref()
                .or(self.inspector.review_project_id.as_deref()),
            self.active_round_id
                .as_deref()
                .or(self.inspector.review_round_id.as_deref()),
            self.viewing_group_id
                .as_deref()
                .or(self.inspector.review_selected_group_id.as_deref()),
        ) {
            if let Some(g) = self.project_index.find_group(pid, rid, gid) {
                let ver = self
                    .viewing_version
                    .or(self.inspector.review_selected_version)
                    .or_else(|| g.latest_version_num())
                    .unwrap_or(1);
                return format!("{}稿 v{ver}", g.label);
            }
        }
        if let Some(cand) = self
            .selected_candidate
            .and_then(|i| self.comparison_candidates.get(i))
        {
            return cand.clone();
        }
        "未选稿".to_string()
    }

    pub fn sending_target_label(&self) -> String {
        if let (Some(pid), Some(rid), Some(gid)) = (
            self.active_project_id.as_deref(),
            self.active_round_id.as_deref(),
            self.target_group_id.as_deref(),
        ) {
            if let Some(g) = self.project_index.find_group(pid, rid, gid) {
                return format!("{}组", g.label);
            }
        }
        if !self.workspace_group_filter.trim().is_empty() {
            return self.workspace_group_filter.trim().to_string();
        }
        "当前会话".to_string()
    }

    pub fn active_round_ready_count(&self) -> usize {
        if let (Some(pid), Some(rid)) = (
            self.active_project_id.as_deref(),
            self.active_round_id.as_deref(),
        ) {
            if let Some(round) = self.project_index.find_round(pid, rid) {
                return round.ready_group_count();
            }
        }
        self.comparison_candidates.len()
    }

    pub fn cycle_target_group(&mut self) {
        if let (Some(pid), Some(rid)) = (
            self.active_project_id.clone(),
            self.active_round_id.clone(),
        ) {
            if let Some(round) = self.project_index.find_round(&pid, &rid) {
                if !round.groups.is_empty() {
                    let cur_idx = self
                        .target_group_id
                        .as_deref()
                        .and_then(|gid| round.groups.iter().position(|g| g.id == gid))
                        .unwrap_or(0);
                    let next_idx = (cur_idx + 1) % round.groups.len();
                    let next_g = &round.groups[next_idx];
                    self.target_group_id = Some(next_g.id.clone());
                    self.workspace_group_filter = format!("{}组", next_g.label);
                    return;
                }
            }
        }
        let next = match self.workspace_group_filter.trim() {
            "甲组" => "乙组",
            "乙组" => "丙组",
            _ => "甲组",
        };
        self.workspace_group_filter = next.to_string();
    }

    pub fn resume_from_last_selection(&mut self, api: &ApiHub) -> bool {
        let Some(info) = self.project_index.resume_card_info() else {
            return false;
        };
        self.active_project_id = Some(info.project_id.clone());
        self.active_round_id = Some(info.round_id.clone());
        self.viewing_group_id = Some(info.group_id.clone());
        self.viewing_version = Some(info.version);
        self.target_group_id = Some(info.group_id.clone());
        self.workspace_group_filter = format!("{}组", info.group_label);
        if !info.session_id.is_empty() {
            self.select_session(api, info.session_id);
        }
        self.inspector.open_draft_review(
            Some(info.project_id),
            Some(info.round_id),
            Some(info.group_id),
            Some(info.version),
        );
        self.enter_focus_for_review();
        self.narrow_page = NarrowWorkspacePage::Artifacts;
        true
    }

    pub(crate) fn should_use_fullpage_review(&self, total_w: f32, splitter_w: f32) -> bool {
        if self.zen_mode || !self.inspector.open {
            return false;
        }
        if total_w >= 960.0 && total_w < 1280.0 {
            let right_w = self.inspector.width.clamp(360.0, 620.0);
            let center_rem = total_w - right_w - splitter_w;
            return center_rem < 520.0;
        }
        false
    }

    #[allow(dead_code)]
    pub fn set_comparison_candidates<I, S>(&mut self, candidates: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.comparison_candidates = candidates.into_iter().map(Into::into).take(3).collect();
        self.selected_candidate = self.comparison_candidates.first().map(|_| 0);
        if self.comparison_candidates.len() > 1 {
            self.enter_focus_for_review();
        }
    }

    pub fn retry_last_draft(&mut self, api: &ApiHub) -> bool {
        let Some(text) = self.retry_draft.take() else { return false };
        self.retry_notice = None;
        self.submit_turn(api, text, false);
        true
    }

    /// 绑定应用根目录与配置根以启用 v2.2 公私双轨资产自动探测，并加载工作台项目索引与草稿恢复态。
    pub fn configure_assets(
        &mut self,
        app_root: Option<&std::path::Path>,
        soul_root: Option<&std::path::Path>,
    ) {
        self.asset_locator = V22AssetLocator::discover_with_options(app_root, None, soul_root);
        let prefs_dir = crate::lifecycle::resolve_desktop_prefs_dir(app_root);
        let prefs_path = prefs_dir.join("desktop-prefs.json");
        if let Ok(index) = WorkspaceProjectIndex::load(&prefs_dir) {
            self.project_index = index;
            if self.project_index.resume.restore_enabled {
                self.active_project_id = self.project_index.resume.last_project_id.clone();
                self.active_round_id = self.project_index.resume.last_round_id.clone();
                self.viewing_group_id = self.project_index.resume.last_group_id.clone();
                self.viewing_version = self.project_index.resume.last_version;
                self.target_group_id = self.project_index.resume.last_group_id.clone();
                if let Some(sid) = self.project_index.resume.last_session_id.clone() {
                    if !sid.trim().is_empty() {
                        self.selected_session_id = Some(sid.clone());
                        self.restore_draft_for_key(&sid);
                        if self.project_index.resume.last_scroll_offset > 0.0 {
                            self.pending_scroll_restore =
                                Some(self.project_index.resume.last_scroll_offset);
                        }
                    }
                } else {
                    self.restore_draft_for_key(NEW_CHAT_DRAFT_KEY);
                }
            }
        }
        self.prefs_dir = Some(prefs_dir);
        if let Ok(raw) = std::fs::read_to_string(&prefs_path) {
            let prefs = crate::config::decode_desktop_prefs(&raw);
            self.set_ion_window_mode(prefs.ion_window_mode);
        }
    }

    /// 启动时应用持久化的三栏宽度与显隐偏好。
    pub fn apply_layout_prefs(&mut self, prefs: crate::lifecycle::WorkspaceLayoutPrefs) {
        self.left_rail_open = prefs.left_rail_open;
        self.left_rail_width = prefs.left_rail_width.clamp(190.0, 340.0);
        self.inspector.open = prefs.inspector_open;
        self.inspector.width = prefs.inspector_width.clamp(360.0, 620.0);
    }

    /// 导出当前三栏宽度与显隐快照供持久化。
    pub fn current_layout_prefs(&self) -> crate::lifecycle::WorkspaceLayoutPrefs {
        crate::lifecycle::WorkspaceLayoutPrefs {
            left_rail_open: self.left_rail_open,
            left_rail_width: self.left_rail_width.clamp(190.0, 340.0),
            inspector_open: self.inspector.open,
            inspector_width: self.inspector.width.clamp(360.0, 620.0),
        }
    }

    pub fn ensure_loaded(&mut self, api: &ApiHub) {
        if !self.initialized {
            self.initialized = true;
            self.sessions_loading = true;
            self.questions_loading = true;
            self.models_loading = true;
            self.presets_loading = true;
            api.fetch_sessions();
            api.fetch_questions();
            api.fetch_models();
            api.fetch_harness_presets();
            api.fetch_config();
            if let Some(sid) = self.selected_session_id.clone() {
                self.engine_loading = true;
                api.fetch_harness_engine(sid.clone());
                api.fetch_session_preset(sid.clone());
                api.list_artifacts(Some(sid), None);
            } else {
                api.fetch_session_preset(String::new());
            }
        }
    }

    /// 供顶栏胶囊展示的紧凑预设中文名。
    pub fn preset_short_label(&self) -> String {
        let name = self.active_preset_name.trim();
        if !name.is_empty() {
            return name
                .trim_end_matches("（默认）")
                .trim_end_matches("(默认)")
                .to_string();
        }
        match self.active_preset_id.trim() {
            "yanqing-all" => "全能探索".to_string(),
            "yanqing-coding" | "geek-coding" => "极客编码".to_string(),
            "yanqing-social-readonly" => "社交只读".to_string(),
            other if !other.is_empty() => other.to_string(),
            _ => "全能探索".to_string(),
        }
    }

    /// 应用 `/api/harness/session/preset` 返回的会话预设与 PTC 状态。
    pub fn apply_session_preset_response(&mut self, resp: &SessionPresetResponse) {
        let pid = resp.preset_id.trim();
        if !pid.is_empty() {
            self.active_preset_id = pid.to_string();
        }
        let readonly = resp.effective_readonly();
        self.active_preset_readonly = readonly;
        self.active_ptc_enabled = if readonly { false } else { resp.ptc_enabled };
        if let Some(p) = &resp.preset {
            if !p.name.trim().is_empty() {
                self.active_preset_name = p.name.trim().to_string();
            }
        } else if let Some(found) = self
            .harness_presets
            .iter()
            .find(|p| p.id == self.active_preset_id)
        {
            if !found.name.trim().is_empty() {
                self.active_preset_name = found.name.trim().to_string();
            }
        }
    }

    /// 从 `/api/harness/engine` 附带的 `preset` 对象增量同步当前会话预设与 PTC 状态。
    fn sync_preset_from_engine_value(&mut self, val: &Value) {
        let Some(obj) = val.as_object() else {
            return;
        };
        if let Some(pid) = obj
            .get("presetId")
            .or_else(|| obj.get("id"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.active_preset_id = pid.to_string();
        }
        if let Some(name) = obj
            .get("name")
            .or_else(|| obj.get("preset").and_then(|p| p.get("name")))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            self.active_preset_name = name.to_string();
        }
        let readonly = obj
            .get("readonly")
            .and_then(Value::as_bool)
            .or_else(|| {
                obj.get("preset")
                    .and_then(|p| p.get("readonly"))
                    .and_then(Value::as_bool)
            })
            .unwrap_or(self.active_preset_readonly);
        self.active_preset_readonly = readonly;
        if let Some(ptc_en) = obj
            .get("ptcEnabled")
            .and_then(Value::as_bool)
            .or_else(|| {
                obj.get("ptc")
                    .and_then(|p| p.get("enabled"))
                    .and_then(Value::as_bool)
            })
            .or_else(|| {
                obj.get("preset")
                    .and_then(|p| p.get("ptc"))
                    .and_then(|p| p.get("enabled"))
                    .and_then(Value::as_bool)
            })
        {
            self.active_ptc_enabled = if readonly { false } else { ptc_en };
        } else if readonly {
            self.active_ptc_enabled = false;
        }
    }

    /// 提交 Preset 或按需 PTC 开关切换：已有会话立即发往后端，尚未建会话则记录并随新建会话同步。
    pub fn commit_preset_change(
        &mut self,
        api: &ApiHub,
        preset_id: Option<String>,
        ptc_enabled: Option<bool>,
    ) {
        if let Some(pid) = preset_id.as_deref() {
            self.active_preset_id = pid.to_string();
            if let Some(found) = self.harness_presets.iter().find(|p| p.id == pid) {
                self.active_preset_name = found.name.clone();
                self.active_preset_readonly = found.is_readonly();
                if self.active_preset_readonly {
                    self.active_ptc_enabled = false;
                } else if let Some(en) = ptc_enabled {
                    self.active_ptc_enabled = en;
                } else {
                    self.active_ptc_enabled = found.ptc.enabled;
                }
            }
        } else if let Some(en) = ptc_enabled {
            if self.active_preset_readonly {
                return;
            }
            self.active_ptc_enabled = en;
        }

        if let Some(sid) = self.selected_session_id.clone() {
            self.preset_switching = true;
            api.set_session_preset(sid, preset_id, ptc_enabled);
        } else {
            self.pending_preset_sync = Some((
                Some(self.active_preset_id.clone()),
                if self.active_preset_readonly {
                    None
                } else {
                    Some(self.active_ptc_enabled)
                },
            ));
            self.pending_companion_toast = Some((
                format!(
                    "已预设模式：{}（新建会话后立即生效）",
                    self.preset_short_label()
                ),
                true,
            ));
        }
    }

    pub fn is_streaming_output(&self) -> bool {
        self.streaming && self.streaming_text_energy > 0.04
    }

    pub fn streaming_speech_energy(&self) -> f32 {
        self.streaming_text_energy.clamp(0.0, 1.0)
    }

    pub fn tick_speech_energy(&mut self, dt: f32) {
        let step_dt = dt.clamp(0.001, 0.05);
        let rate = if self.streaming { 3.2 } else { 11.0 };
        let decay = (-step_dt * rate).exp();
        self.streaming_text_energy *= decay;
        if self.streaming_text_energy < 0.008 {
            self.streaming_text_energy = 0.0;
        }
    }

    pub fn enforce_reasoning_capability(&mut self) {
        if self.current_model_supports_reasoning() == Some(false) {
            self.reasoning_effort = "off".to_string();
        }
    }

    pub fn effective_reasoning_effort(&self) -> String {
        if self.current_model_supports_reasoning() == Some(false) {
            "off".to_string()
        } else {
            self.reasoning_effort.clone()
        }
    }

    pub(crate) fn select_configured_model(
        &mut self,
        provider: String,
        model: String,
        supports_reasoning: bool,
    ) {
        self.selected_provider = if provider.is_empty() {
            None
        } else {
            Some(provider)
        };
        self.selected_model = Some(model);
        if !supports_reasoning || self.current_model_supports_reasoning() == Some(false) {
            self.reasoning_effort = "off".to_string();
        }
    }

    fn commit_session_model_change(&mut self, api: &ApiHub) {
        self.enforce_reasoning_capability();
        if let Some(sid) = self.selected_session_id.clone() {
            self.model_switching = true;
            let eff = self.effective_reasoning_effort();
            api.set_session_model(SetSessionModelRequest {
                session_id: sid,
                provider: self.selected_provider.clone(),
                model: self.selected_model.clone(),
                reasoning_effort: Some(eff),
            });
        }
    }

    pub fn take_pending_open_settings(&mut self) -> Option<(Option<String>, String)> {
        self.pending_open_settings.take()
    }

    pub fn take_pending_cross_nav(&mut self) -> Option<WorkspaceCrossNav> {
        self.pending_cross_nav.take()
    }

    pub fn take_pending_powertools_nav(&mut self) -> Option<PowertoolsNav> {
        self.pending_powertools_nav.take()
    }

    pub fn take_pending_companion_whisper(&mut self) -> Option<String> {
        self.pending_companion_whisper.take()
    }

    pub fn take_pending_open_floating_companion(&mut self) -> bool {
        std::mem::take(&mut self.pending_open_floating_companion)
    }

    pub fn take_pending_companion_toast(&mut self) -> Option<(String, bool)> {
        self.pending_companion_toast.take()
    }

    /// In a narrow window history and inspector share space. The user's
    /// full-width arrangement is restored when the window grows again.
    pub(crate) fn panel_targets(&self, total_w: f32, splitter_w: f32) -> (f32, f32) {
        let compact_right = total_w < 1280.0 && self.compact_inspector && self.inspector.open;
        let left_target = if self.zen_mode
            || !self.left_rail_open
            || total_w < 960.0
            || compact_right
        {
            0.0
        } else if total_w < 1280.0 {
            // 960..1279px: right inspector closed -> allow compact left rail; opening right auto-collapses left!
            self.left_rail_width.clamp(196.0, 240.0)
        } else {
            self.left_rail_width.clamp(206.0, 320.0)
        };
        let right_target = if self.zen_mode
            || !self.inspector.open
            || total_w < 960.0
            || (total_w < 1280.0 && !compact_right)
        {
            0.0
        } else {
            let max_for_center = (total_w - left_target - 520.0 - splitter_w * 2.0).max(0.0);
            if max_for_center < 300.0 {
                0.0
            } else if total_w < 1520.0 {
                let max_r = max_for_center.min((total_w * 0.34).clamp(360.0, 460.0));
                let min_r = 320.0_f32.min(max_r);
                self.inspector.width.clamp(min_r, max_r)
            } else {
                let max_r = max_for_center.min((total_w * 0.42).clamp(380.0, 620.0));
                self.inspector.width.clamp(360.0_f32.min(max_r), max_r)
            }
        };
        (left_target, right_target)
    }

    pub(crate) fn inspector_is_visible(&self) -> bool {
        !self.zen_mode && self.inspector.open && (!self.compact_layout || self.compact_inspector)
    }

    pub(crate) fn toggle_left_rail(&mut self) {
        if self.compact_layout && self.compact_inspector {
            self.compact_inspector = false;
            self.companion_pip_expanded = false;
            self.left_rail_open = true;
        } else {
            self.left_rail_open = !self.left_rail_open;
        }
    }

    pub fn toggle_inspector(&mut self) {
        if self.compact_layout {
            self.compact_inspector = !self.inspector_is_visible();
            if self.compact_inspector {
                self.inspector.open = true;
            }
        } else {
            self.inspector.open = !self.inspector.open;
        }
        self.companion_pip_expanded =
            self.inspector_is_visible() && self.inspector.active_tab == InspectorTab::SoulRig;
    }

    /// 获取全部正在后台流式生成中的会话 ID 集合（供左栏呼吸脉冲灯展示）。
    pub fn active_streaming_session_ids(&self) -> HashSet<String> {
        let mut set = HashSet::new();
        if self.streaming {
            if let Some(sid) = self
                .streaming_session_id
                .as_ref()
                .or(self.selected_session_id.as_ref())
            {
                set.insert(sid.clone());
            }
        }
        for (sid, st) in &self.session_streams {
            if st.streaming {
                set.insert(sid.clone());
            }
        }
        set
    }

    /// 将当前前台会话状态快照保存进 `session_streams`，避免切会话后丢失流式进度。
    fn save_current_to_stream_cache(&mut self) {
        if let Some(cur_id) = self.selected_session_id.clone() {
            if self.viewing_archived_session.is_none() {
                self.session_streams.insert(
                    cur_id,
                    SessionStreamState {
                        messages: self.messages.clone(),
                        streaming: self.streaming,
                        current_step: self.current_step,
                        active_max_steps: self.active_max_steps,
                        active_unlimited: self.active_unlimited,
                        active_safety_cap: self.active_safety_cap,
                        step_limit_banner: self.step_limit_banner.clone(),
                        tool_trace: self.tool_trace.clone(),
                        focus: self.focus_capsule.clone(),
                        ptc_checkpoints_by_call: self.tool_group_ui.ptc_checkpoints_by_call.clone(),
                        ptc_description_by_call: self.tool_group_ui.ptc_description_by_call.clone(),
                        active_ptc_checkpoints: self.tool_group_ui.active_ptc_checkpoints.clone(),
                        active_ptc_description: self.tool_group_ui.active_ptc_description.clone(),
                    },
                );
            }
        }
    }

    /// 切换活跃会话（严格保留原会话后台 SSE 流状态与未发草稿，并加载目标会话草稿与历史帧）。
    pub fn select_session(&mut self, api: &ApiHub, target_id: String) {
        if self.selected_session_id.as_deref() == Some(target_id.as_str())
            && self.viewing_archived_session.is_none()
        {
            return;
        }
        self.save_active_draft_to_index();
        self.save_current_to_stream_cache();
        self.composer_ui.on_session_or_stream_change();
        self.viewing_archived_session = None;
        self.selected_session_id = Some(target_id.clone());
        self.project_index.resume.last_session_id = Some(target_id.clone());
        self.restore_draft_for_key(&target_id);
        if let Some((proj_id, round_id, group_id, group_label, latest_ver)) = self
            .project_index
            .find_by_session_id(&target_id)
            .map(|(p, r, g)| {
                (
                    p.id.clone(),
                    r.id.clone(),
                    g.id.clone(),
                    g.label.clone(),
                    g.latest_version_num(),
                )
            })
        {
            self.active_project_id = Some(proj_id);
            self.active_round_id = Some(round_id);
            self.target_group_id = Some(group_id.clone());
            self.workspace_group_filter = format!("{group_label}组");
            if self.viewing_group_id.is_none() {
                self.viewing_group_id = Some(group_id);
                self.viewing_version = latest_ver;
            }
        }
        self.persist_project_index();
        self.selected_session_title = self
            .sessions
            .iter()
            .find(|s| s.id == target_id)
            .map(|m| self.left_rail_ui.effective_title(m));
        self.frames_error = None;
        self.frames_tail_limit = 300;
        self.frames_truncated = false;
        self.user_scrolled_up = false;
        self.has_unread_progress = false;
        self.auto_scroll_bottom = true;
        self.scroll_lock_grace_frames = 3;
        self.context_vitals = None;
        self.last_cache_telemetry = None;
        self.engine_snapshot = None;
        self.last_vitals_session_id = Some(target_id.clone());
        self.clear_session_image_cache();

        if let Some(cached) = self.session_streams.get(&target_id).cloned() {
            self.replace_messages(cached.messages);
            self.streaming = cached.streaming;
            self.streaming_session_id = if cached.streaming {
                Some(target_id.clone())
            } else {
                None
            };
            self.current_step = cached.current_step;
            self.active_max_steps = cached.active_max_steps;
            self.active_unlimited = cached.active_unlimited;
            self.active_safety_cap = cached.active_safety_cap;
            self.step_limit_banner = cached.step_limit_banner;
            self.tool_trace = cached.tool_trace;
            self.focus_capsule = cached.focus;
            self.tool_group_ui.ptc_checkpoints_by_call = cached.ptc_checkpoints_by_call;
            self.tool_group_ui.ptc_description_by_call = cached.ptc_description_by_call;
            self.tool_group_ui.active_ptc_checkpoints = cached.active_ptc_checkpoints;
            self.tool_group_ui.active_ptc_description = cached.active_ptc_description;
            self.auto_scroll_bottom = true;
            if !self.streaming {
                self.frames_loading = true;
                api.fetch_session_frames(target_id.clone(), self.frames_tail_limit);
            }
        } else {
            self.clear_messages();
            self.streaming = false;
            self.streaming_session_id = None;
            self.current_step = 0;
            self.step_limit_banner = None;
            self.tool_trace.clear();
            self.focus_capsule = FocusCapsuleState::default();
            self.tool_group_ui.ptc_checkpoints_by_call.clear();
            self.tool_group_ui.ptc_description_by_call.clear();
            self.tool_group_ui.clear_active_ptc();
            self.frames_loading = true;
            api.fetch_session_frames(target_id.clone(), self.frames_tail_limit);
        }

        self.engine_loading = true;
        api.fetch_harness_engine(target_id.clone());
        if !self.presets_loaded && !self.presets_loading {
            self.presets_loading = true;
            api.fetch_harness_presets();
        }
        api.fetch_session_preset(target_id.clone());
        api.fetch_context_vitals(Some(target_id.clone()));
        api.list_artifacts(Some(target_id), None);
    }

    /// 点击归档会话进入完整只读浏览（绝不清空原消息，而是加载归档帧 + 顶部轻量只读横幅 + 一键恢复按钮）。
    pub fn select_archived_session(&mut self, api: &ApiHub, meta: SessionMeta) {
        self.save_active_draft_to_index();
        self.save_current_to_stream_cache();
        self.viewing_archived_session = Some(meta.clone());
        self.selected_session_id = Some(meta.id.clone());
        self.selected_session_title = Some(self.left_rail_ui.effective_title(&meta));
        self.streaming = false;
        self.streaming_session_id = None;
        self.step_limit_banner = None;
        self.frames_error = None;
        self.frames_tail_limit = 300;
        self.frames_truncated = false;
        self.user_scrolled_up = false;
        self.auto_scroll_bottom = true;
        self.scroll_lock_grace_frames = 3;
        self.context_vitals = None;
        self.last_cache_telemetry = None;
        self.engine_snapshot = None;
        self.last_vitals_session_id = Some(meta.id.clone());
        self.clear_session_image_cache();
        self.frames_loading = true;
        api.fetch_session_frames(meta.id, self.frames_tail_limit);
    }

    pub fn latest_assistant_reply_text(&self) -> Option<String> {
        self.messages.iter().rev().find_map(|entry| match entry {
            ChatEntry::Assistant { text, .. } => {
                let cleaned = clean_reply_for_speech_or_whisper(text, 240);
                if cleaned.is_empty() {
                    None
                } else {
                    Some(cleaned)
                }
            }
            _ => None,
        })
    }

    pub fn trigger_new_session(&mut self, api: &ApiHub) {
        self.ensure_loaded(api);
        self.save_active_draft_to_index();
        self.save_current_to_stream_cache();
        self.composer_ui.on_session_or_stream_change();
        self.composer_ui.pre_enhance_draft = None;
        self.viewing_archived_session = None;
        self.selected_provider = None;
        self.selected_model = None;
        if let Some(active) = self
            .selectable_models
            .as_ref()
            .and_then(|r| r.active.as_ref())
        {
            if !active.provider.is_empty() {
                self.selected_provider = Some(active.provider.clone());
            }
            if !active.model.is_empty() {
                self.selected_model = Some(active.model.clone());
            }
            if !active.reasoning_effort.is_empty() {
                self.reasoning_effort = active.reasoning_effort.clone();
            }
            self.enforce_reasoning_capability();
        }
        api.fetch_models();
        if !self.create_session_busy {
            self.create_session_busy = true;
            api.create_session(None);
        }
    }

    pub fn clear_session_image_cache(&mut self) {
        self.image_texture_cache.clear();
        self.failed_image_hashes.clear();
        self.decoding_image_hashes.clear();
        self.image_cache_generation = self.image_cache_generation.wrapping_add(1);
        self.image_cache_generation_atomic
            .store(self.image_cache_generation, Ordering::Release);
        if matches!(self.preview_lightbox, Some(ImageLightbox::Message { .. })) {
            self.preview_lightbox = None;
        }
    }

    fn put_cached_chat_texture(&mut self, hash: u64, tex: egui::TextureHandle) {
        if let Some(pos) = self
            .image_texture_cache
            .iter()
            .position(|(k, _)| *k == hash)
        {
            let _ = self.image_texture_cache.remove(pos);
        }
        self.image_texture_cache.push((hash, tex));
        if self.image_texture_cache.len() > MAX_CACHED_CHAT_TEXTURES {
            let overflow = self.image_texture_cache.len() - MAX_CACHED_CHAT_TEXTURES;
            self.image_texture_cache.drain(0..overflow);
        }
    }

    pub(crate) fn peek_cached_chat_texture(&self, hash: u64) -> Option<egui::TextureHandle> {
        self.image_texture_cache
            .iter()
            .find(|(k, _)| *k == hash)
            .map(|(_, tex)| tex.clone())
    }

    fn request_clipboard_image_async(&mut self, ctx: &egui::Context, silent_if_no_image: bool) {
        if self.clip_busy {
            return;
        }
        if self.pending_images.len() >= MAX_PENDING_IMAGES {
            if !silent_if_no_image {
                self.pending_companion_toast = Some((
                    format!("单条消息最多附加 {MAX_PENDING_IMAGES} 张图片"),
                    false,
                ));
            }
            return;
        }
        self.clip_busy = true;
        let tx = self.clip_tx.clone();
        let repaint_ctx = ctx.clone();
        if std::thread::Builder::new()
            .name("agentsoul-clip-img".to_string())
            .spawn(move || {
                let res = read_and_encode_clipboard_image_blocking(silent_if_no_image);
                let _ = tx.send(res);
                crate::frame_scheduler::request_repaint_if_visible(&repaint_ctx);
            })
            .is_err()
        {
            self.clip_busy = false;
        }
    }

    pub fn remove_pending_image(&mut self, idx: usize) {
        if idx >= self.pending_images.len() {
            return;
        }
        self.pending_images.remove(idx);
        if let Some(ImageLightbox::Pending(cur)) = self.preview_lightbox {
            if cur == idx {
                self.preview_lightbox = None;
            } else if cur > idx {
                self.preview_lightbox = Some(ImageLightbox::Pending(cur - 1));
            }
        }
    }

    fn ingest_dropped_image(&mut self, ctx: &egui::Context, media_type: String, bytes: Vec<u8>) {
        use base64::Engine as _;
        if self.pending_images.len() >= MAX_PENDING_IMAGES {
            self.pending_companion_toast = Some((
                format!("单条消息最多附加 {MAX_PENDING_IMAGES} 张图片"),
                false,
            ));
            return;
        }
        let cur_total: usize = self.pending_images.iter().map(|p| p.raw_bytes_len).sum();
        if cur_total.saturating_add(bytes.len()) > MAX_TOTAL_IMAGES_BYTES {
            self.pending_companion_toast =
                Some(("待发送图片总大小超过 12 MB 上限".to_string(), false));
            return;
        }
        let Some((ci, size)) = decode_chat_image_bytes_safe(&bytes) else {
            self.pending_companion_toast = Some(("无法解码拖入的图片文件".to_string(), false));
            return;
        };
        let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let hash = image_content_hash(&b64);
        let tex = ctx.load_texture(
            format!("drop_thumb_{hash:016x}"),
            ci,
            egui::TextureOptions::LINEAR,
        );
        self.pending_images.push(PendingImage {
            media_type,
            data: b64,
            raw_bytes_len: bytes.len(),
            thumb: tex,
            thumb_size: size,
        });
    }

    pub(crate) fn drain_async_image_workers(&mut self, ctx: &egui::Context) {
        while let Ok(res) = self.clip_rx.try_recv() {
            self.clip_busy = false;
            match res {
                ClipboardJobResult::NoImage { silent } => {
                    if !silent {
                        self.pending_companion_toast =
                            Some(("剪贴板中没有可用图片".to_string(), false));
                    }
                }
                ClipboardJobResult::Error(msg) => {
                    self.pending_companion_toast = Some((msg, false));
                }
                ClipboardJobResult::Ready {
                    media_type,
                    b64,
                    raw_bytes_len,
                    color_image,
                    size,
                } => {
                    if self.pending_images.len() >= MAX_PENDING_IMAGES {
                        self.pending_companion_toast = Some((
                            format!("单条消息最多附加 {MAX_PENDING_IMAGES} 张图片"),
                            false,
                        ));
                        continue;
                    }
                    let cur_total: usize =
                        self.pending_images.iter().map(|p| p.raw_bytes_len).sum();
                    if cur_total.saturating_add(raw_bytes_len) > MAX_TOTAL_IMAGES_BYTES {
                        self.pending_companion_toast = Some((
                            "待发送图片总大小超过 12 MB 上限，请先移除部分图片".to_string(),
                            false,
                        ));
                        continue;
                    }
                    let hash = image_content_hash(&b64);
                    let tex = ctx.load_texture(
                        format!("paste_thumb_{hash:016x}"),
                        color_image,
                        egui::TextureOptions::LINEAR,
                    );
                    self.pending_images.push(PendingImage {
                        media_type,
                        data: b64,
                        raw_bytes_len,
                        thumb: tex,
                        thumb_size: size,
                    });
                }
            }
        }

        while let Ok(res) = self.img_decode_rx.try_recv() {
            if res.generation != self.image_cache_generation {
                continue;
            }
            self.decoding_image_hashes.remove(&res.hash);
            if let Some(ci) = res.color_image {
                let tex = ctx.load_texture(
                    format!("chat_img_{:016x}", res.hash),
                    ci,
                    egui::TextureOptions::LINEAR,
                );
                self.put_cached_chat_texture(res.hash, tex);
                for entry in &mut self.messages {
                    if let ChatEntry::User { images, .. } = entry {
                        for im in images {
                            if image_content_hash(&im.data) == res.hash {
                                im.size = res.size;
                            }
                        }
                    }
                }
            } else {
                self.failed_image_hashes.insert(res.hash);
            }
        }
    }

    pub fn is_cache_telemetry_sampled(
        cache: &CacheTelemetrySnapshot,
        slots: Option<&SixSlotBreakdown>,
    ) -> bool {
        let slots_all_zero = slots
            .or(cache.six_slot_breakdown.as_ref())
            .map(|s| s.total_tokens() == 0)
            .unwrap_or(true);
        !(slots_all_zero
            && cache.cache_hit_ratio.is_none()
            && cache.cache_read_tokens == 0
            && cache.prefix_match_tokens == 0)
    }

    pub fn active_cache_snapshot(&self) -> Option<&CacheTelemetrySnapshot> {
        self.last_cache_telemetry
            .as_ref()
            .or_else(|| self.engine_snapshot.as_ref().and_then(|e| e.cache.as_ref()))
    }

    pub fn sampled_cache_snapshot(&self) -> Option<&CacheTelemetrySnapshot> {
        let slots = self.active_six_slots();
        self.active_cache_snapshot()
            .filter(|c| Self::is_cache_telemetry_sampled(c, slots))
    }

    pub fn active_six_slots(&self) -> Option<&SixSlotBreakdown> {
        self.last_cache_telemetry
            .as_ref()
            .and_then(|c| c.six_slot_breakdown.as_ref())
            .or_else(|| {
                self.engine_snapshot
                    .as_ref()
                    .and_then(|e| e.six_slot_breakdown.as_ref())
            })
            .or_else(|| {
                self.engine_snapshot
                    .as_ref()
                    .and_then(|e| e.cache.as_ref())
                    .and_then(|c| c.six_slot_breakdown.as_ref())
            })
    }

    pub fn sampled_six_slots(&self) -> Option<&SixSlotBreakdown> {
        self.active_six_slots().filter(|s| s.total_tokens() > 0)
    }

    pub fn current_model_supports_reasoning(&self) -> Option<bool> {
        let catalog = self.selectable_models.as_ref()?;
        let sel_model = self
            .selected_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let sel_prov = self
            .selected_provider
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut fallback: Option<bool> = None;
        for m in catalog
            .providers
            .iter()
            .flat_map(|g| g.models.iter())
            .chain(catalog.models.iter())
        {
            let model_match =
                m.model.eq_ignore_ascii_case(sel_model) || m.id.eq_ignore_ascii_case(sel_model);
            if !model_match {
                continue;
            }
            if let Some(p) = sel_prov {
                if m.provider.eq_ignore_ascii_case(p) {
                    return Some(m.supports_reasoning);
                }
            }
            if fallback.is_none() {
                fallback = Some(m.supports_reasoning);
            }
        }
        fallback
    }

    /// 返回当前激活模型是否支持多模态图片识别（未知时返回 `None`，避免误拦）。
    pub fn current_model_supports_vision(&self) -> Option<bool> {
        let catalog = self.selectable_models.as_ref()?;
        let sel_model = self
            .selected_model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        let sel_prov = self
            .selected_provider
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut fallback: Option<bool> = None;
        for m in catalog
            .providers
            .iter()
            .flat_map(|g| g.models.iter())
            .chain(catalog.models.iter())
        {
            let model_match =
                m.model.eq_ignore_ascii_case(sel_model) || m.id.eq_ignore_ascii_case(sel_model);
            if !model_match {
                continue;
            }
            if let Some(p) = sel_prov {
                if m.provider.eq_ignore_ascii_case(p) {
                    return Some(m.supports_image_input());
                }
            }
            if fallback.is_none() {
                fallback = Some(m.supports_image_input());
            }
        }
        fallback
    }

    /// 消费 `ApiExtEvent` 并更新对话面板实时状态（含严格按 `session_id` 路由的多会话 SSE 隔离）。
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
            ApiExtEvent::Sessions(res) => {
                self.sessions_loading = false;
                match res {
                    Ok(list) => {
                        let has_err = list.error.is_some();
                        if !(has_err && list.sessions.is_empty() && !self.sessions.is_empty()) {
                            self.sessions = list.sessions.clone();
                        }
                        self.sessions_error = list.error.clone();
                        self.sessions_loaded_once = true;
                        if has_err {
                            self.sessions_using_cache = !self.sessions.is_empty();
                        } else {
                            self.sessions_using_cache = false;
                            self.sessions_last_synced_at = Some(std::time::Instant::now());
                        }
                        self.left_rail_ui.pinned_ids = self
                            .sessions
                            .iter()
                            .filter(|s| s.pinned)
                            .map(|s| s.id.clone())
                            .collect();
                        if let Some(sel) = self.selected_session_id.clone() {
                            if let Some(meta) = self.sessions.iter().find(|s| s.id == sel) {
                                self.selected_session_title =
                                    Some(self.left_rail_ui.effective_title(meta));
                            } else if !has_err
                                && !self.create_session_busy
                                && !self.archived_sessions.iter().any(|s| s.id == sel)
                            {
                                // 刷新后服务端列表已无该会话，自动清空幽灵选中态避免发消息报 HTTP 404
                                self.selected_session_id = None;
                                self.selected_session_title = None;
                                self.clear_messages();
                                self.tool_trace.clear();
                                self.clear_session_image_cache();
                                if self.project_index.resume.last_session_id.as_deref()
                                    == Some(sel.as_str())
                                {
                                    self.project_index.resume.last_session_id = None;
                                    self.persist_project_index();
                                }
                            }
                        }
                    }
                    Err(e) => {
                        self.sessions_error = Some(e.clone());
                        // 大列表超时或断连时保留已有快照，禁止清空假装空列表。
                        self.sessions_using_cache = !self.sessions.is_empty();
                    }
                }
                None
            }

            ApiExtEvent::SessionsArchived(res) => {
                self.sessions_loading = false;
                match res {
                    Ok(list) => {
                        self.archived_sessions = list.sessions.clone();
                        self.sessions_error = list.error.clone();
                    }
                    Err(e) => {
                        self.sessions_error = Some(format!("读取归档箱失败: {e}"));
                    }
                }
                None
            }

            ApiExtEvent::SessionArchived { session_id, result } => match result {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => {
                    self.sessions.retain(|s| s.id != *session_id);
                    self.session_streams.remove(session_id);
                    self.turn_queues.remove(session_id);
                    if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                        self.selected_session_id = None;
                        self.selected_session_title = None;
                        self.clear_messages();
                        self.tool_trace.clear();
                        self.clear_session_image_cache();
                    }
                    Some((format!("已归档会话 {}", short_session_id(session_id)), true))
                }
                Ok(v) => {
                    let err = v
                        .get("error")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("服务端未确认归档成功");
                    Some((format!("归档失败: {err}"), false))
                }
                Err(e) => Some((format!("归档失败: {e}"), false)),
            },

            ApiExtEvent::SessionRestored { session_id, result } => match result {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => {
                    self.archived_sessions.retain(|s| s.id != *session_id);
                    if self
                        .viewing_archived_session
                        .as_ref()
                        .is_some_and(|m| m.id == *session_id)
                    {
                        self.viewing_archived_session = None;
                        self.show_archived = false;
                    }
                    Some((format!("已恢复会话 {}", short_session_id(session_id)), true))
                }
                Ok(v) => {
                    let err = v
                        .get("error")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("服务端未确认恢复成功");
                    Some((format!("恢复失败: {err}"), false))
                }
                Err(e) => Some((format!("恢复失败: {e}"), false)),
            },

            ApiExtEvent::SessionDeleted { session_id, result } => {
                let is_ok_deleted = matches!(
                    result,
                    Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true)
                );
                let is_already_gone_404 = match result {
                    Ok(v) => v
                        .get("error")
                        .and_then(Value::as_str)
                        .is_some_and(|s| s.contains("不存在") || s.contains("404")),
                    Err(e) => e.contains("404") || e.contains("不存在"),
                };
                if is_ok_deleted || is_already_gone_404 {
                    self.sessions.retain(|s| s.id != *session_id);
                    self.archived_sessions.retain(|s| s.id != *session_id);
                    self.session_streams.remove(session_id);
                    self.turn_queues.remove(session_id);
                    let removed_ws = self.left_rail_ui.session_workspace.remove(session_id).is_some();
                    let removed_tmp = self.left_rail_ui.temp_confirmed_sessions.remove(session_id);
                    if removed_ws || removed_tmp {
                        self.left_rail_ui.save_workspaces();
                    }
                    if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                        self.selected_session_id = None;
                        self.selected_session_title = None;
                        self.clear_messages();
                        self.tool_trace.clear();
                        self.clear_session_image_cache();
                    }
                    if self.project_index.resume.last_session_id.as_deref()
                        == Some(session_id.as_str())
                    {
                        self.project_index.resume.last_session_id = None;
                        self.persist_project_index();
                    }
                    if self
                        .viewing_archived_session
                        .as_ref()
                        .is_some_and(|m| m.id == *session_id)
                    {
                        self.viewing_archived_session = None;
                    }
                    Some((
                        if is_ok_deleted {
                            format!("已彻底删除会话 {}", short_session_id(session_id))
                        } else {
                            format!("已清理失效会话 {}", short_session_id(session_id))
                        },
                        true,
                    ))
                } else {
                    match result {
                        Ok(v) => {
                            let err = v
                                .get("error")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("服务端未确认删除成功");
                            Some((format!("删除失败: {err}"), false))
                        }
                        Err(e) => Some((format!("删除失败: {e}"), false)),
                    }
                }
            }

            ApiExtEvent::SessionUpdated { session_id, result } => match result {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => {
                    if let Some(sess_obj) = v.get("session") {
                        let new_title = sess_obj
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let new_pinned = sess_obj.get("pinned").and_then(Value::as_bool);
                        if let Some(meta) = self.sessions.iter_mut().find(|s| s.id == *session_id) {
                            if let Some(t) = new_title.clone() {
                                meta.title = Some(t);
                                meta.auto_titled = false;
                                meta.title_locked = true;
                            }
                            if let Some(p) = new_pinned {
                                meta.pinned = p;
                            }
                        }
                        if let Some(t) = new_title {
                            self.left_rail_ui.custom_titles.remove(session_id);
                            if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                                self.selected_session_title = Some(t);
                            }
                        }
                        if let Some(p) = new_pinned {
                            if p {
                                self.left_rail_ui.pinned_ids.insert(session_id.clone());
                            } else {
                                self.left_rail_ui.pinned_ids.remove(session_id);
                            }
                        }
                    }
                    Some(("会话已更新".to_string(), true))
                }
                Ok(v) => {
                    let err = v
                        .get("error")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("服务端未确认更新");
                    Some((format!("更新失败: {err}"), false))
                }
                Err(e) => Some((format!("更新失败: {e}"), false)),
            },

            ApiExtEvent::SessionCreated(res) => {
                self.create_session_busy = false;
                match res {
                    Ok(resp) => {
                        if let Some(hdr) = resp.session.as_ref().filter(|h| {
                            !h.id.trim().is_empty()
                                && resp.ok != Some(false)
                                && resp.error.as_deref().unwrap_or_default().is_empty()
                        }) {
                            let sid = hdr.id.clone();
                            let was_first = self.pending_first_message.is_some();
                            let choice = if was_first {
                                self.first_workspace.take()
                            } else {
                                self.left_rail_ui.draft_workspace_choice.take()
                            };
                            if let Some(choice) = choice {
                                match choice {
                                    Some(workspace_id) => {
                                        self.left_rail_ui
                                            .session_workspace
                                            .insert(sid.clone(), workspace_id);
                                    }
                                    None => {
                                        self.left_rail_ui.session_workspace.insert(
                                            sid.clone(),
                                            left_rail::TEMP_WORKSPACE_SENTINEL.to_string(),
                                        );
                                        self.left_rail_ui
                                            .temp_confirmed_sessions
                                            .insert(sid.clone());
                                    }
                                }
                                self.left_rail_ui.save_workspaces();
                            }
                            if let Some((pid, rid, gid)) = self.pending_group_session_binds.pop_front() {
                                if let Some(group) = self.project_index.find_group_mut(&pid, &rid, &gid) {
                                    group.session_id = sid.clone();
                                    self.persist_project_index();
                                }
                            }
                            if !self.sessions.iter().any(|s| s.id == sid) {
                                self.sessions.insert(
                                    0,
                                    SessionMeta {
                                        id: sid.clone(),
                                        title: hdr
                                            .title
                                            .clone()
                                            .or_else(|| Some("新对话".to_string())),
                                        cwd: hdr.cwd.clone(),
                                        persona: hdr.persona.clone(),
                                        created_at: hdr.t.clone(),
                                        mtime: None,
                                        bytes: Some(0),
                                        frames: Some(0),
                                        source: Some("native".to_string()),
                                        is_native: Some(true),
                                        ..Default::default()
                                    },
                                );
                            }
                            if let Some(first) = self.pending_first_message.take() {
                                let images = std::mem::take(&mut self.first_images);
                                self.add_turn_to_queue(sid.clone(), first, images);
                                if self.selected_session_id.as_ref().is_some_and(|s| s != &sid)
                                    || self.viewing_archived_session.is_some()
                                {
                                    return Some((
                                        "会话已创建，切回新会话后发送首条消息。".into(),
                                        true,
                                    ));
                                }
                            }
                            self.save_current_to_stream_cache();
                            self.selected_session_id = Some(sid.clone());
                            self.selected_session_title =
                                Some(format!("新会话 ({})", short_session_id(&sid)));
                            self.clear_messages();
                            self.tool_trace.clear();
                            self.streaming = false;
                            self.streaming_session_id = None;
                            self.step_limit_banner = None;
                            self.frames_error = None;
                            self.frames_truncated = false;
                            self.user_scrolled_up = false;
                            self.context_vitals = None;
                            self.last_cache_telemetry = None;
                            self.engine_snapshot = None;
                            self.pending_vitals_refresh = true;
                            self.pending_preset_fetch = true;
                            self.last_vitals_session_id = Some(sid.clone());
                            self.focus_capsule = FocusCapsuleState::default();
                            self.tool_group_ui.ptc_checkpoints_by_call.clear();
                            self.tool_group_ui.ptc_description_by_call.clear();
                            self.tool_group_ui.clear_active_ptc();
                            return Some((
                                format!("已创建新会话 {}", short_session_id(&sid)),
                                true,
                            ));
                        }
                        self.restore_first_draft();
                        let err = resp
                            .error
                            .as_deref()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("缺少有效的会话标识");
                        Some((format!("新建会话失败: {err}"), false))
                    }
                    Err(e) => {
                        self.restore_first_draft();
                        Some((format!("新建会话失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::SessionFrames { session_id, result } => {
                if self.selected_session_id.as_deref() != Some(session_id.as_str()) {
                    return None;
                }
                self.frames_loading = false;
                match result {
                    Ok(resp) => {
                        if let Some(err) = &resp.error {
                            self.frames_error = Some(err.clone());
                            return Some((format!("加载历史帧失败: {err}"), false));
                        }
                        self.frames_error = None;
                        self.frames_truncated = resp.truncated.unwrap_or(false);
                        if let Some(hdr_title) = resp
                            .header
                            .as_ref()
                            .and_then(|h| h.title.as_deref())
                            .map(str::trim)
                            .filter(|t| {
                                !t.is_empty() && !left_rail::is_placeholder_title(t, session_id)
                            })
                        {
                            if let Some(meta) =
                                self.sessions.iter_mut().find(|s| s.id == *session_id)
                            {
                                meta.title = Some(hdr_title.to_string());
                            }
                            if !self.left_rail_ui.custom_titles.contains_key(session_id) {
                                self.selected_session_title = Some(hdr_title.to_string());
                            }
                        }
                        if !self.streaming {
                            let (entries, traces) = build_entries_from_frames(&resp.frames);
                            self.replace_messages(entries);
                            self.tool_trace = traces;
                            if !self.user_scrolled_up {
                                self.auto_scroll_bottom = true;
                                self.scroll_lock_grace_frames = 3;
                            }
                        }
                        self.pending_vitals_refresh = true;
                    }
                    Err(e) => {
                        self.frames_error = Some(e.clone());
                        if self.viewing_archived_session.is_none() {
                            return Some((format!("加载会话帧失败: {e}"), false));
                        }
                    }
                }
                None
            }

            ApiExtEvent::SessionCheckpoints { session_id, result } => {
                if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                    if let Ok(items) = result {
                        self.inspector.checkpoints = Some(items.clone());
                    }
                }
                None
            }
            ApiExtEvent::CheckpointDiff { session_id, result } => {
                if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                    match result {
                        Ok(diff) => {
                            self.inspector.checkpoint_diff = Some(diff.clone());
                            return None;
                        }
                        Err(err) => return Some((format!("检查点差异对比失败：{err}"), false)),
                    }
                }
                None
            }
            ApiExtEvent::CheckpointCreated { session_id, result } => {
                if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                    match result {
                        Ok(resp) if resp.ok => {
                            self.pending_checkpoint_refresh = true;
                        }
                        Ok(_) => return Some(("检查点创建失败".into(), false)),
                        Err(err) => return Some((format!("检查点创建失败：{err}"), false)),
                    }
                }
                None
            }
            ApiExtEvent::SessionRewound { session_id, result } => match result {
                Ok(resp) if resp.ok && resp.preserved_original_frames => {
                    if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                        self.pending_frames_refresh = true;
                        self.pending_checkpoint_refresh = true;
                        self.pending_vitals_refresh = true;
                        self.inspector.checkpoint_diff = None;
                        self.inspector.rewind_confirm_id = None;
                    }
                    Some(("已安全回溯，会话已刷新，原始对话帧完整保留".into(), true))
                }
                Ok(_) => Some(("回溯未完成，原始对话保持不变".into(), false)),
                Err(err) => Some((format!("安全回溯失败：{err}"), false)),
            },

            ApiExtEvent::TurnStream(sev) => {
                let target_sid = sev
                    .session_id()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
                    .or_else(|| self.streaming_session_id.clone())
                    .or_else(|| self.selected_session_id.clone());
                self.apply_turn_stream_event_routed(target_sid.as_deref(), sev)
            }

            ApiExtEvent::TurnStreamSession { session_id, event } => {
                self.apply_turn_stream_event_routed(Some(session_id.as_str()), event)
            }

            ApiExtEvent::ToolOutput { output_ref, result } => match result {
                Ok(resp) if resp.ok => {
                    self.tool_group_ui
                        .ingest_full_output(output_ref, resp.clone());
                    None
                }
                Ok(resp) => {
                    self.tool_group_ui.mark_load_failed(output_ref);
                    Some((
                        resp.error
                            .clone()
                            .unwrap_or_else(|| "完整工具输出拉取失败".to_string()),
                        false,
                    ))
                }
                Err(e) => {
                    self.tool_group_ui.mark_load_failed(output_ref);
                    Some((format!("拉取完整输出失败: {e}"), false))
                }
            },

            ApiExtEvent::ArtifactsList(res) => {
                self.inspector.artifacts_loading = false;
                if let Ok(list) = res {
                    self.inspector.artifacts = list.artifacts.clone();
                    if self.inspector.selected_artifact_id.is_none() {
                        if let Some(first) = self.inspector.artifacts.first() {
                            self.inspector.selected_artifact_id = Some(first.artifact_id.clone());
                            self.inspector.active_artifact = Some(first.clone());
                        }
                    }
                }
                None
            }

            ApiExtEvent::ArtifactDetail {
                artifact_id,
                result,
            } => {
                self.inspector.artifact_loading_detail = false;
                if let Ok(resp) = result {
                    if let Some(art) = &resp.artifact {
                        if self.inspector.selected_artifact_id.as_deref()
                            == Some(artifact_id.as_str())
                        {
                            self.inspector.active_artifact = Some(art.clone());
                        }
                    }
                }
                None
            }

            ApiExtEvent::ArtifactReviewed {
                artifact_id,
                result,
            } => {
                self.inspector.artifact_review_busy = false;
                match result {
                    Ok(r) if r.ok => {
                        if let Some(art) = &r.artifact {
                            if self.inspector.selected_artifact_id.as_deref()
                                == Some(artifact_id.as_str())
                            {
                                self.inspector.active_artifact = Some(art.clone());
                            }
                            if let Some(slot) = self
                                .inspector
                                .artifacts
                                .iter_mut()
                                .find(|a| a.artifact_id == *artifact_id)
                            {
                                *slot = art.clone();
                            }
                        }
                        self.affective.on_approval_resolved();
                        let msg = r.message.clone().unwrap_or_else(|| {
                            format!(
                                "产物审阅已提交 ({})",
                                r.status
                                    .as_deref()
                                    .or(r.review_status.as_deref())
                                    .unwrap_or("ok")
                            )
                        });
                        Some((msg, true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "产物审阅提交未生效".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("产物审阅提交失败: {e}"), false)),
                }
            }

            ApiExtEvent::CodingCockpit(res) => {
                self.inspector.coding_loading = false;
                match res {
                    Ok(snap) => {
                        if snap.errors.is_empty() {
                            self.inspector.coding_error = None;
                        } else {
                            self.inspector.coding_error = Some(snap.errors.join(" · "));
                        }
                        self.inspector.coding_cockpit = Some(snap.clone());
                    }
                    Err(e) => {
                        self.inspector.coding_error = Some(e.clone());
                    }
                }
                None
            }

            ApiExtEvent::CodingRunAction {
                run_id,
                action,
                result,
            } => {
                self.inspector.coding_action_busy = None;
                match result {
                    Ok(resp) if resp.ok => {
                        if let Some(updated) = &resp.run {
                            if let Some(cockpit) = self.inspector.coding_cockpit.as_mut() {
                                if let Some(slot) =
                                    cockpit.runs.iter_mut().find(|r| r.id == *run_id)
                                {
                                    *slot = updated.clone();
                                } else {
                                    cockpit.runs.insert(0, updated.clone());
                                }
                            }
                        }
                        self.inspector.coding_needs_refresh = true;
                        let act_zh = match action.as_str() {
                            "pause" => "已暂停",
                            "resume" => "已继续",
                            "abort" => "已中止",
                            _ => "已更新",
                        };
                        Some((format!("工程任务 {run_id} {act_zh}"), true))
                    }
                    Ok(resp) => {
                        let err = resp
                            .error
                            .clone()
                            .unwrap_or_else(|| format!("工程任务操作 {action} 失败"));
                        self.inspector.coding_error = Some(err.clone());
                        Some((err, false))
                    }
                    Err(e) => {
                        let msg = format!("工程任务操作失败: {e}");
                        self.inspector.coding_error = Some(msg.clone());
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::CodingReviewTriggered(res) => {
                self.inspector.coding_action_busy = None;
                match res {
                    Ok(resp) if resp.ok => {
                        let label = if let Some(run) = &resp.run {
                            if let Some(cockpit) = self.inspector.coding_cockpit.as_mut() {
                                cockpit.review_runs.retain(|r| r.id != run.id);
                                cockpit.review_runs.insert(0, run.clone());
                            }
                            let hash = run
                                .effective_snapshot_hash()
                                .map(|h| h.chars().take(10).collect::<String>())
                                .unwrap_or_else(|| "-".to_string());
                            format!(
                                "独立代码审阅完成（{} · 快照 {}）",
                                if run.is_passed() {
                                    "通过"
                                } else {
                                    "待修改"
                                },
                                hash
                            )
                        } else {
                            "独立代码审阅已触发".to_string()
                        };
                        self.inspector.coding_needs_refresh = true;
                        Some((label, true))
                    }
                    Ok(resp) => {
                        let err = resp
                            .error
                            .clone()
                            .unwrap_or_else(|| "触发代码审阅失败".to_string());
                        self.inspector.coding_error = Some(err.clone());
                        Some((err, false))
                    }
                    Err(e) => {
                        let msg = format!("触发代码审阅失败: {e}");
                        self.inspector.coding_error = Some(msg.clone());
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::CodingHookTested { hook_id, result } => {
                self.inspector.coding_action_busy = None;
                match result {
                    Ok(resp) if resp.ok => {
                        self.inspector
                            .coding_hook_results
                            .insert(hook_id.clone(), resp.clone());
                        if let Some(cockpit) = self.inspector.coding_cockpit.as_mut() {
                            if let Some(h) = cockpit.hooks.iter_mut().find(|h| h.id == *hook_id) {
                                h.last_status = if resp.passed {
                                    "passed".to_string()
                                } else {
                                    "failed".to_string()
                                };
                            }
                        }
                        let files_note = resp
                            .checked_files
                            .map(|n| format!("，检查 {n} 个文件"))
                            .unwrap_or_default();
                        let msg = format!(
                            "钩子 {} 测试{}（{}ms{}）",
                            hook_id,
                            if resp.passed { "通过" } else { "阻断" },
                            resp.duration_ms,
                            files_note
                        );
                        Some((msg, resp.passed))
                    }
                    Ok(resp) => {
                        let err = resp
                            .error
                            .clone()
                            .or_else(|| resp.message.clone())
                            .unwrap_or_else(|| format!("测试钩子 {hook_id} 失败"));
                        self.inspector.coding_error = Some(err.clone());
                        Some((err, false))
                    }
                    Err(e) => {
                        let msg = format!("测试钩子 {hook_id} 失败: {e}");
                        self.inspector.coding_error = Some(msg.clone());
                        Some((msg, false))
                    }
                }
            }

            ApiExtEvent::TurnSteer(res) => {
                self.steer_busy = false;
                match res {
                    Ok(r) if r.ok => {
                        let depth = r.queue_depth.unwrap_or(1);
                        Some((format!("已投递补充要求，正在等待接收 (队列深度 {depth})"), true))
                    }
                    Ok(r) => {
                        let reason = r
                            .error
                            .clone()
                            .unwrap_or_else(|| "补充指令未被接收".to_string());
                        self.composer_ui.steering_state.mark_failed(reason.clone());
                        Some((format!("现在告诉它未送达: {reason}"), false))
                    }
                    Err(e) => {
                        self.composer_ui.steering_state.mark_failed(e.clone());
                        Some((format!("现在告诉它发送失败: {e}"), false))
                    }
                }
            }

            ApiExtEvent::TurnAbort(res) => {
                self.abort_busy = false;
                match res {
                    Ok(r) if r.ok && r.aborted => {
                        self.streaming = false;
                        self.finish_streaming_assistant();
                        Some(("已请求优雅停止当前回合".to_string(), true))
                    }
                    Ok(r) if r.ok => Some(("当前会话无运行中回合".to_string(), true)),
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "停止回合失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("停止回合失败: {e}"), false)),
                }
            }

            ApiExtEvent::PromptPreview(res) => {
                self.prompt_loading = false;
                match res {
                    Ok(p) => {
                        if let Some(err) = &p.error {
                            self.prompt_error = Some(err.clone());
                            self.prompt_preview = None;
                        } else {
                            self.prompt_error = None;
                            self.prompt_preview = Some(p.clone());
                        }
                    }
                    Err(e) => {
                        self.prompt_error = Some(e.clone());
                        self.prompt_preview = None;
                    }
                }
                None
            }

            ApiExtEvent::HarnessCompact(res) => {
                self.compact_busy = false;
                self.pending_vitals_refresh = true;
                self.pending_engine_refresh = true;
                match res {
                    Ok(r) if r.ok && r.compacted => {
                        self.last_cache_telemetry = None;
                        let note = format!(
                            "换气整理完成：折叠 {} 帧（保留 {} 帧），释放约 {} tokens",
                            r.compacted_frames, r.kept_tail_frames, r.saved_tokens
                        );
                        self.last_compact_note = Some(note.clone());
                        self.push_message(ChatEntry::SystemNotice {
                            kind: NoticeKind::Success,
                            title: "换气检查点压缩已完成".to_string(),
                            detail: note.clone(),
                        });
                        if !self.user_scrolled_up {
                            self.auto_scroll_bottom = true;
                        }
                        Some((note, true))
                    }
                    Ok(r) if r.ok => {
                        let (note, is_green) = format_non_compacted_huanqi_feedback(
                            r.skipped_reason.as_deref(),
                            r.reason.as_deref(),
                            r.message.as_deref(),
                            r.fidelity_block_details.as_ref(),
                            r.dry_run,
                            r.would_commit,
                            r.saved_tokens,
                        );
                        self.last_compact_note = Some(note.clone());
                        Some((note, is_green))
                    }
                    Ok(r) => {
                        let msg = r
                            .error
                            .clone()
                            .or_else(|| r.message.clone())
                            .or_else(|| {
                                r.reason
                                    .as_deref()
                                    .filter(|s| !is_internal_huanqi_trigger_reason(s))
                                    .map(str::to_string)
                            })
                            .unwrap_or_else(|| "换气整理失败".to_string());
                        Some((msg, false))
                    }
                    Err(e) => Some((format!("换气整理失败: {e}"), false)),
                }
            }

            ApiExtEvent::ContextVitals(res) => {
                if let Ok(v) = res {
                    if v.ok {
                        let session_matches = match (
                            v.session_id
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty()),
                            self.selected_session_id
                                .as_deref()
                                .map(str::trim)
                                .filter(|s| !s.is_empty()),
                        ) {
                            (Some(vs), Some(cur)) => vs == cur,
                            _ => true,
                        };
                        if session_matches {
                            self.context_vitals = Some(v.clone());
                        }
                    }
                }
                None
            }

            ApiExtEvent::Config(Ok(view)) => {
                self.composer_ui.sync_beta_config_from_view(view);
                None
            }

            ApiExtEvent::ComposerPredicted {
                req_id,
                session_id,
                result,
            } => {
                let cur_sid = self.selected_session_id.as_deref().unwrap_or("");
                let eligible = self.composer_ui.intent_predict_enabled
                    && !self.streaming
                    && self.viewing_archived_session.is_none()
                    && cur_sid == session_id.as_str()
                    && !ComposerUiState::is_slash_or_mention_open(&self.input_text);
                let sug = match result {
                    Ok(r) if r.ok => Some(r.suggestion.clone()),
                    _ => None,
                };
                self.composer_ui
                    .apply_predict_response(*req_id, sug, self.input_text.is_empty(), eligible);
                None
            }

            ApiExtEvent::ComposerEnhanced { req_id, result } => match result {
                Ok(r) if r.ok => {
                    if self.composer_ui.apply_enhance_response(
                        *req_id,
                        r.original.clone(),
                        r.enhanced.clone(),
                        &mut self.input_text,
                    ) {
                        self.save_active_draft_to_index();
                        Some(("提示词已增强，可点击「撤回原稿」一键恢复".to_string(), true))
                    } else {
                        None
                    }
                }
                Ok(r) => {
                    if *req_id == self.composer_ui.enhance_req_id {
                        self.composer_ui.enhance_busy = false;
                        let err = r
                            .error
                            .clone()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| "提示词增强未返回有效结果".to_string());
                        Some((format!("提示词增强失败: {err}"), false))
                    } else {
                        None
                    }
                }
                Err(e) => {
                    if *req_id == self.composer_ui.enhance_req_id {
                        self.composer_ui.enhance_busy = false;
                        Some((format!("提示词增强失败: {e}"), false))
                    } else {
                        None
                    }
                }
            },

            ApiExtEvent::ContextHuanqi(res) => {
                self.huanqi_busy = false;
                self.pending_vitals_refresh = true;
                self.pending_engine_refresh = true;
                match res {
                    Ok(r) if r.ok && r.compacted => {
                        self.last_cache_telemetry = None;
                        let folded = if r.compacted_frames > 0 {
                            r.compacted_frames
                        } else {
                            r.dropped_frames
                        };
                        let kept = if r.kept_tail_frames > 0 {
                            r.kept_tail_frames
                        } else {
                            r.kept_frames
                        };
                        let saved = if r.saved_tokens > 0 {
                            r.saved_tokens
                        } else {
                            r.before_tokens.saturating_sub(r.after_tokens)
                        };
                        let msg = if saved > 0 {
                            format!(
                                "换气整理完成：折叠 {} 帧（保留 {} 帧），释放约 {} tokens",
                                folded, kept, saved
                            )
                        } else {
                            format!("换气整理完成：折叠 {} 帧（保留 {} 帧）", folded, kept)
                        };
                        self.last_compact_note = Some(msg.clone());
                        Some((msg, true))
                    }
                    Ok(r) if r.ok => {
                        let fallback_msg = r
                            .message
                            .as_deref()
                            .or(r.note.as_deref())
                            .or(r.summary.as_deref());
                        let (msg, is_green) = format_non_compacted_huanqi_feedback(
                            r.skipped_reason.as_deref(),
                            r.reason.as_deref(),
                            fallback_msg,
                            r.fidelity_block_details.as_ref(),
                            r.dry_run,
                            r.would_commit,
                            r.saved_tokens,
                        );
                        self.last_compact_note = Some(msg.clone());
                        Some((msg, is_green))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .or_else(|| r.message.clone())
                            .unwrap_or_else(|| "一键换气未成功".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("换气请求失败: {e}"), false)),
                }
            }

            ApiExtEvent::Questions(res) => {
                self.questions_loading = false;
                if let Ok(q) = res {
                    let prev_ids: HashSet<&str> = self
                        .open_questions
                        .iter()
                        .map(|it| it.id.as_str())
                        .collect();
                    let has_new_question =
                        q.open.iter().any(|it| !prev_ids.contains(it.id.as_str()));
                    self.open_questions = q.open.clone();
                    if has_new_question {
                        self.affective
                            .on_needs_approval("收到待拍板的确认问题，请查看并决定");
                    }
                }
                None
            }

            ApiExtEvent::QuestionAnswered { id, result } => {
                if self.answering_question_id.as_deref() == Some(id.as_str()) {
                    self.answering_question_id = None;
                }
                match result {
                    Ok(r) if r.ok => {
                        self.open_questions.retain(|q| q.id != *id);
                        self.question_drafts.remove(id);
                        if self.open_questions.is_empty() {
                            self.affective.on_approval_resolved();
                        }
                        Some(("已提交拍板回复，Agent 将继续推进".to_string(), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "提交拍板回复失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("提交拍板回复失败: {e}"), false)),
                }
            }

            ApiExtEvent::SelectableModels(res) => {
                self.models_loading = false;
                match res {
                    Ok(resp) => {
                        self.models_error = resp.error.clone();
                        if let Some(act) = &resp.active {
                            let sync_default =
                                self.selected_model.is_none() || self.messages.is_empty();
                            if (sync_default || self.selected_provider.is_none())
                                && !act.provider.is_empty()
                            {
                                self.selected_provider = Some(act.provider.clone());
                            }
                            if (sync_default || self.selected_model.is_none())
                                && !act.model.is_empty()
                            {
                                self.selected_model = Some(act.model.clone());
                            }
                            if sync_default && !act.reasoning_effort.is_empty() {
                                self.reasoning_effort = act.reasoning_effort.clone();
                            }
                        }
                        self.selectable_models = Some(resp.clone());
                        self.enforce_reasoning_capability();
                    }
                    Err(e) => {
                        self.models_error = Some(e.clone());
                    }
                }
                None
            }

            ApiExtEvent::SessionModelSet { session_id, result } => {
                self.model_switching = false;
                match result {
                    Ok(r) if r.ok => {
                        if let Some(mc) = &r.model_config {
                            if !mc.provider.is_empty() {
                                self.selected_provider = Some(mc.provider.clone());
                            }
                            if !mc.model.is_empty() {
                                self.selected_model = Some(mc.model.clone());
                            }
                            if !mc.reasoning_effort.is_empty() {
                                self.reasoning_effort = mc.reasoning_effort.clone();
                            }
                        }
                        let unsupported_reasoning =
                            self.current_model_supports_reasoning() == Some(false);
                        if unsupported_reasoning {
                            self.reasoning_effort = "off".to_string();
                        }
                        if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                            self.pending_engine_refresh = true;
                            self.pending_vitals_refresh = true;
                        }
                        let m_label = self.selected_model.as_deref().unwrap_or("默认模型");
                        if unsupported_reasoning {
                            Some((
                                format!("已切换模型 {m_label} · 思考强度 [不支持 · 已关闭]"),
                                true,
                            ))
                        } else {
                            let eff_label = reasoning_effort_label(&self.reasoning_effort);
                            Some((
                                format!("已切换模型 {m_label} · 思考强度 [{eff_label}]"),
                                true,
                            ))
                        }
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .or_else(|| r.reason.clone())
                            .unwrap_or_else(|| "切换会话模型失败".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("切换会话模型失败: {e}"), false)),
                }
            }

            ApiExtEvent::HarnessEngine { session_id, result } => {
                let matches_cur = self.selected_session_id.is_none()
                    || self.selected_session_id.as_deref() == Some(session_id.as_str())
                    || session_id.trim().is_empty();
                if matches_cur {
                    self.engine_loading = false;
                    if let Ok(snap) = result {
                        if let Some(cache) = &snap.cache {
                            self.last_cache_telemetry = Some(cache.clone());
                        }
                        if !self.model_switching {
                            if let Some(mc) = &snap.model_config {
                                if !mc.provider.is_empty() {
                                    self.selected_provider = Some(mc.provider.clone());
                                }
                                if !mc.model.is_empty() {
                                    self.selected_model = Some(mc.model.clone());
                                }
                                if !mc.reasoning_effort.is_empty() {
                                    self.reasoning_effort = mc.reasoning_effort.clone();
                                }
                                self.enforce_reasoning_capability();
                            }
                        }
                        if !self.preset_switching {
                            if let Some(pv) = &snap.preset {
                                self.sync_preset_from_engine_value(pv);
                            }
                        }
                        self.engine_snapshot = Some(snap.clone());
                    }
                }
                None
            }

            ApiExtEvent::HarnessPresets(res) => {
                self.presets_loading = false;
                if let Ok(resp) = res {
                    if resp.ok || !resp.presets.is_empty() {
                        self.presets_loaded = true;
                        self.harness_presets = resp.presets.clone();
                        if let Some(found) = self
                            .harness_presets
                            .iter()
                            .find(|p| p.id == self.active_preset_id)
                        {
                            if !found.name.trim().is_empty() {
                                self.active_preset_name = found.name.clone();
                            }
                            self.active_preset_readonly = found.is_readonly();
                            if self.active_preset_readonly {
                                self.active_ptc_enabled = false;
                            }
                        }
                    }
                }
                None
            }

            ApiExtEvent::SessionPreset { session_id, result } => {
                let matches_cur = self.selected_session_id.is_none()
                    || self.selected_session_id.as_deref() == Some(session_id.as_str())
                    || session_id.trim().is_empty();
                if matches_cur && !self.preset_switching {
                    if let Ok(resp) = result {
                        if resp.ok || !resp.preset_id.trim().is_empty() {
                            self.apply_session_preset_response(resp);
                        }
                    }
                }
                None
            }

            ApiExtEvent::SessionPresetSet { session_id, result } => {
                self.preset_switching = false;
                let matches_cur = self.selected_session_id.is_none()
                    || self.selected_session_id.as_deref() == Some(session_id.as_str())
                    || session_id.trim().is_empty();
                match result {
                    Ok(resp) if resp.ok => {
                        if matches_cur {
                            self.apply_session_preset_response(resp);
                            self.pending_engine_refresh = true;
                        }
                        let mode_lbl = self.preset_short_label();
                        let ptc_note = if self.active_preset_readonly {
                            "只读安全 · PTC 已强制禁用"
                        } else if self.active_ptc_enabled {
                            "按需 PTC 已开启"
                        } else {
                            "按需 PTC 已关闭"
                        };
                        Some((format!("运行模式：{mode_lbl}（{ptc_note}）"), true))
                    }
                    Ok(resp) => {
                        let err = resp
                            .error
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("切换运行预设失败");
                        Some((format!("切换预设失败: {err}"), false))
                    }
                    Err(e) => Some((format!("切换预设失败: {e}"), false)),
                }
            }

            _ => None,
        }
    }

    /// 核心防窜流路由器：严格校验 `target_sid` 是否等于当前选中的 `selected_session_id`。
    /// - 属于后台其他会话的事件严格写入 `self.session_streams[sid]`，绝不污染当前会话视图！
    /// - 属于当前选中会话的事件写入当前视图并镜像同步。
    pub fn apply_turn_stream_event_routed(
        &mut self,
        target_sid: Option<&str>,
        sev: &TurnStreamEvent,
    ) -> Option<(String, bool)> {
        if let TurnStreamEvent::SessionTitle {
            session_id,
            title,
            auto_titled,
        } = sev
        {
            let sid = session_id
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or(target_sid)
                .or(self.selected_session_id.as_deref());
            if let Some(sid) = sid {
                let clean = title.trim().to_string();
                if !clean.is_empty() {
                    if let Some(meta) = self.sessions.iter_mut().find(|s| s.id == sid) {
                        if !meta.title_locked {
                            meta.title = Some(clean.clone());
                            meta.auto_titled = *auto_titled;
                        }
                    }
                    if self.selected_session_id.as_deref() == Some(sid)
                        && !self.left_rail_ui.custom_titles.contains_key(sid)
                    {
                        self.selected_session_title = Some(clean);
                    }
                }
            }
            return None;
        }

        let is_background = match (target_sid, self.selected_session_id.as_deref()) {
            (Some(ev_sid), Some(cur_sid)) if !ev_sid.is_empty() && ev_sid != cur_sid => true,
            _ => false,
        };

        if is_background {
            let sid = target_sid.unwrap().to_string();
            let entry = self.session_streams.entry(sid).or_default();
            Self::apply_event_to_bg_stream(entry, sev, &mut self.tool_group_ui);
            return None;
        }

        let toast = self.apply_turn_stream_event_foreground(sev);
        if let Some(sid) = target_sid
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .or_else(|| self.selected_session_id.clone())
        {
            if self.viewing_archived_session.is_none() {
                self.session_streams.insert(
                    sid,
                    SessionStreamState {
                        messages: self.messages.clone(),
                        streaming: self.streaming,
                        current_step: self.current_step,
                        active_max_steps: self.active_max_steps,
                        active_unlimited: self.active_unlimited,
                        active_safety_cap: self.active_safety_cap,
                        step_limit_banner: self.step_limit_banner.clone(),
                        tool_trace: self.tool_trace.clone(),
                        focus: self.focus_capsule.clone(),
                        ptc_checkpoints_by_call: self.tool_group_ui.ptc_checkpoints_by_call.clone(),
                        ptc_description_by_call: self.tool_group_ui.ptc_description_by_call.clone(),
                        active_ptc_checkpoints: self.tool_group_ui.active_ptc_checkpoints.clone(),
                        active_ptc_description: self.tool_group_ui.active_ptc_description.clone(),
                    },
                );
            }
        }
        toast
    }

    fn apply_event_to_bg_stream(
        st: &mut SessionStreamState,
        sev: &TurnStreamEvent,
        tool_ui: &mut ToolGroupUiState,
    ) {
        match sev {
            TurnStreamEvent::Start { max_steps, .. } => {
                st.streaming = true;
                st.current_step = 0;
                st.active_max_steps = max_steps.unwrap_or(120);
                st.active_unlimited = st.active_max_steps == 0;
                st.step_limit_banner = None;
                st.ensure_streaming_assistant();
            }
            TurnStreamEvent::Step {
                step,
                max_steps,
                unlimited,
                safety_cap,
            } => {
                st.streaming = true;
                st.current_step = *step;
                st.active_max_steps = *max_steps;
                st.active_unlimited = *unlimited || *max_steps == 0;
                st.active_safety_cap = *safety_cap;
            }
            TurnStreamEvent::Delta { delta_type, delta } => {
                if delta.is_empty() {
                    return;
                }
                st.streaming = true;
                st.ensure_streaming_assistant();
                let is_reasoning = delta_type.eq_ignore_ascii_case("reasoning")
                    || delta_type.eq_ignore_ascii_case("thinking");
                if let Some(ChatEntry::Assistant {
                    text, reasoning, ..
                }) = st.messages.last_mut()
                {
                    if is_reasoning {
                        reasoning.push_str(delta);
                    } else {
                        text.push_str(delta);
                    }
                }
            }
            TurnStreamEvent::Text { text } => {
                if !text.is_empty() {
                    st.ensure_streaming_assistant();
                    if let Some(ChatEntry::Assistant { text: cur_text, .. }) =
                        st.messages.last_mut()
                    {
                        if cur_text.is_empty() {
                            *cur_text = text.clone();
                        }
                    }
                }
            }
            TurnStreamEvent::Tool {
                call_id,
                name,
                args,
                parallel,
            } => {
                st.finish_streaming_assistant_if_nonempty();
                let args_summary = summarize_json(args, 240);
                st.messages.push(ChatEntry::ToolCall {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    args_summary: args_summary.clone(),
                    result_summary: None,
                    ok: None,
                    parallel: *parallel,
                    expanded: false,
                });
                st.push_tool_trace(ToolTraceEntry {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    summary: truncate_chars(&args_summary, 72),
                    ok: None,
                    parallel: *parallel,
                });
                st.focus
                    .update_focus(format!("正在调用工具 {name}"), Some("tool"), Some(name));
            }
            TurnStreamEvent::ToolResult {
                call_id,
                name,
                ok,
                content,
                parallel,
                duration_ms,
                truncated,
                full_length,
                output_ref,
                context_folded,
                pinned,
                preview_truncated,
            } => {
                tool_ui.record_tool_meta(
                    call_id.as_deref(),
                    *duration_ms,
                    *truncated,
                    *full_length,
                    output_ref.as_deref(),
                );
                tool_ui.record_tool_folding_meta(
                    call_id.as_deref(),
                    *context_folded,
                    *pinned,
                    *preview_truncated,
                );
                let summary = truncate_chars(content.trim(), 900);
                let mut matched = false;
                for entry in st.messages.iter_mut().rev() {
                    if let ChatEntry::ToolCall {
                        call_id: cid,
                        name: tname,
                        result_summary,
                        ok: tok,
                        ..
                    } = entry
                    {
                        if (call_id.is_some() && cid == call_id)
                            || (call_id.is_none() && tname == name && tok.is_none())
                        {
                            *result_summary = Some(summary.clone());
                            *tok = Some(*ok);
                            matched = true;
                            break;
                        }
                    }
                }
                if !matched {
                    st.messages.push(ChatEntry::ToolCall {
                        call_id: call_id.clone(),
                        name: name.clone(),
                        args_summary: String::new(),
                        result_summary: Some(summary),
                        ok: Some(*ok),
                        parallel: *parallel,
                        expanded: false,
                    });
                }
            }
            TurnStreamEvent::FocusUpdate {
                focus,
                stage,
                detail,
                ..
            } => {
                st.focus
                    .update_focus(focus.clone(), stage.as_deref(), detail.as_deref());
            }
            TurnStreamEvent::StepsUpdate { steps, .. } => {
                st.focus.update_steps(steps.clone());
            }
            TurnStreamEvent::PtcCheckpoint {
                description,
                checkpoint,
                ..
            } => {
                let target_cid = st.messages.iter().rev().find_map(|entry| {
                    if let ChatEntry::ToolCall {
                        call_id, name, ok, ..
                    } = entry
                    {
                        if name == "soul_ptc_exec" && ok.is_none() {
                            return call_id.clone();
                        }
                    }
                    None
                });
                let desc_trim = description.trim();
                if !desc_trim.is_empty() {
                    st.active_ptc_description = Some(desc_trim.to_string());
                }
                st.active_ptc_checkpoints.push(checkpoint.clone());
                if st.active_ptc_checkpoints.len() > 40 {
                    let drain_n = st.active_ptc_checkpoints.len() - 40;
                    st.active_ptc_checkpoints.drain(0..drain_n);
                }
                if let Some(cid) = target_cid.as_deref().filter(|s| !s.trim().is_empty()) {
                    if !desc_trim.is_empty() {
                        st.ptc_description_by_call
                            .insert(cid.to_string(), desc_trim.to_string());
                    }
                    let list = st
                        .ptc_checkpoints_by_call
                        .entry(cid.to_string())
                        .or_default();
                    list.push(checkpoint.clone());
                    if list.len() > 40 {
                        let drain_n = list.len() - 40;
                        list.drain(0..drain_n);
                    }
                }
                st.focus.update_focus(
                    format!("PTC 检查点 #{} · {}", checkpoint.index, checkpoint.label),
                    Some("ptc"),
                    if checkpoint.data_summary.is_empty() {
                        None
                    } else {
                        Some(checkpoint.data_summary.as_str())
                    },
                );
            }
            TurnStreamEvent::Aborted { .. } | TurnStreamEvent::End { .. } => {
                st.streaming = false;
                st.finish_streaming_assistant();
                st.focus.clear_turn();
                st.active_ptc_checkpoints.clear();
                st.active_ptc_description = None;
            }
            TurnStreamEvent::Error { message } => {
                st.finish_streaming_assistant();
                st.messages.push(ChatEntry::SystemNotice {
                    kind: NoticeKind::Error,
                    title: "流式执行异常".to_string(),
                    detail: message.clone(),
                });
            }
            _ => {}
        }
    }

    fn apply_turn_stream_event_foreground(
        &mut self,
        sev: &TurnStreamEvent,
    ) -> Option<(String, bool)> {
        match sev {
            TurnStreamEvent::Start {
                session_id,
                max_steps,
                ..
            } => {
                self.streaming = true;
                self.abort_busy = false;
                if !session_id.is_empty() {
                    self.streaming_session_id = Some(session_id.clone());
                    if self.selected_session_id.is_none() {
                        self.selected_session_id = Some(session_id.clone());
                    }
                }
                self.current_step = 0;
                let ms = max_steps.unwrap_or(120);
                self.active_max_steps = ms;
                self.active_unlimited = ms == 0;
                self.step_limit_banner = None;
                self.affective.on_turn_start();
                self.focus_capsule
                    .update_focus("正在思考与规划中...", Some("thinking"), None);
                self.ensure_streaming_assistant();
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::Step {
                step,
                max_steps,
                unlimited,
                safety_cap,
            } => {
                self.streaming = true;
                self.current_step = *step;
                self.active_max_steps = *max_steps;
                self.active_unlimited = *unlimited || *max_steps == 0;
                self.active_safety_cap = *safety_cap;
                None
            }

            TurnStreamEvent::Delta { delta_type, delta } => {
                if delta.is_empty() {
                    return None;
                }
                self.streaming = true;
                self.ensure_streaming_assistant();
                let is_reasoning = delta_type.eq_ignore_ascii_case("reasoning")
                    || delta_type.eq_ignore_ascii_case("thinking");
                if let Some(ChatEntry::Assistant {
                    text, reasoning, ..
                }) = self.messages.last_mut()
                {
                    if is_reasoning {
                        reasoning.push_str(delta);
                    } else {
                        text.push_str(delta);
                    }
                }
                if is_reasoning {
                    self.affective.on_reasoning_delta(delta);
                } else {
                    let chars_n = delta.chars().count();
                    let has_pause = delta
                        .chars()
                        .any(|c| matches!(c, '。' | '，' | '！' | '？' | '.' | ',' | '\n'));
                    let boost = if has_pause {
                        0.46
                    } else {
                        (0.56 + (chars_n as f32).min(12.0) * 0.032).clamp(0.52, 0.96)
                    };
                    self.streaming_text_energy = self.streaming_text_energy.max(boost);
                    // AffectiveDirector：仅扫描最新增量短句（冷却防抖），彻底取代每 120 字扫全文的旧逻辑！
                    self.affective.on_speaking_delta(delta);
                }
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                } else {
                    self.has_unread_progress = true;
                }
                None
            }

            TurnStreamEvent::Text { text } => {
                if text.is_empty() {
                    return None;
                }
                self.ensure_streaming_assistant();
                if let Some(ChatEntry::Assistant { text: cur_text, .. }) = self.messages.last_mut()
                {
                    if cur_text.is_empty() {
                        *cur_text = text.clone();
                    }
                }
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                } else {
                    self.has_unread_progress = true;
                }
                None
            }

            TurnStreamEvent::Tool {
                call_id,
                name,
                args,
                parallel,
            } => {
                self.finish_streaming_assistant_if_nonempty();
                if name == "soul_ptc_exec" {
                    self.tool_group_ui.clear_active_ptc();
                }
                let args_summary = summarize_json(args, 260);
                self.push_message(ChatEntry::ToolCall {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    args_summary: args_summary.clone(),
                    result_summary: None,
                    ok: None,
                    parallel: *parallel,
                    expanded: false,
                });
                self.push_tool_trace(ToolTraceEntry {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    summary: if args_summary.is_empty() {
                        "调用执行中...".to_string()
                    } else {
                        truncate_chars(&args_summary, 72)
                    },
                    ok: None,
                    parallel: *parallel,
                });
                self.focus_capsule.update_focus(
                    format!("正在执行工具 · {name}"),
                    Some("tool"),
                    Some(name),
                );
                self.affective.on_tool_working(name);
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::ToolResult {
                call_id,
                name,
                ok,
                content,
                parallel,
                duration_ms,
                truncated,
                full_length,
                output_ref,
                context_folded,
                pinned,
                preview_truncated,
            } => {
                self.tool_group_ui.record_tool_meta(
                    call_id.as_deref(),
                    *duration_ms,
                    *truncated,
                    *full_length,
                    output_ref.as_deref(),
                );
                self.tool_group_ui.record_tool_folding_meta(
                    call_id.as_deref(),
                    *context_folded,
                    *pinned,
                    *preview_truncated,
                );
                let mut res_summary = truncate_chars(content.trim(), 900);
                if let Some(ms) = duration_ms {
                    res_summary.push_str(&format!(" ({ms}ms)"));
                }
                if *truncated {
                    if let Some(fl) = full_length {
                        res_summary.push_str(&format!(" [已截断，完整 {fl} 字符]"));
                    }
                }
                let mut matched = false;
                for entry in self.messages.iter_mut().rev() {
                    if let ChatEntry::ToolCall {
                        call_id: cid,
                        name: tname,
                        result_summary,
                        ok: tok,
                        ..
                    } = entry
                    {
                        let id_match = call_id.is_some() && cid == call_id;
                        let name_match = call_id.is_none() && tname == name && tok.is_none();
                        if id_match || name_match {
                            *result_summary = Some(res_summary.clone());
                            *tok = Some(*ok);
                            matched = true;
                            break;
                        }
                    }
                }
                if !matched {
                    self.push_message(ChatEntry::ToolCall {
                        call_id: call_id.clone(),
                        name: name.clone(),
                        args_summary: String::new(),
                        result_summary: Some(res_summary.clone()),
                        ok: Some(*ok),
                        parallel: *parallel,
                        expanded: false,
                    });
                }

                let mut trace_updated = false;
                for tr in self.tool_trace.iter_mut().rev() {
                    let id_match = call_id.is_some() && tr.call_id == *call_id;
                    let name_match = tr.name == *name && tr.ok.is_none();
                    if id_match || name_match {
                        tr.ok = Some(*ok);
                        if !res_summary.is_empty() {
                            tr.summary = truncate_chars(&res_summary, 72);
                        }
                        trace_updated = true;
                        break;
                    }
                }
                if !trace_updated {
                    self.push_tool_trace(ToolTraceEntry {
                        call_id: call_id.clone(),
                        name: name.clone(),
                        summary: truncate_chars(&res_summary, 72),
                        ok: Some(*ok),
                        parallel: *parallel,
                    });
                }
                if name == "soul_ptc_exec" {
                    if let Some(cid) = call_id.as_deref().filter(|s| !s.trim().is_empty()) {
                        let has_bound = self
                            .tool_group_ui
                            .ptc_checkpoints_by_call
                            .get(cid)
                            .is_some_and(|v| !v.is_empty());
                        if !has_bound && !self.tool_group_ui.active_ptc_checkpoints.is_empty() {
                            self.tool_group_ui.ptc_checkpoints_by_call.insert(
                                cid.to_string(),
                                self.tool_group_ui.active_ptc_checkpoints.clone(),
                            );
                            if let Some(desc) = self.tool_group_ui.active_ptc_description.clone() {
                                self.tool_group_ui
                                    .ptc_description_by_call
                                    .insert(cid.to_string(), desc);
                            }
                        }
                    }
                    self.tool_group_ui.clear_active_ptc();
                }
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::FocusUpdate {
                focus,
                stage,
                detail,
                ..
            } => {
                self.focus_capsule
                    .update_focus(focus.clone(), stage.as_deref(), detail.as_deref());
                None
            }

            TurnStreamEvent::StepsUpdate { steps, .. } => {
                self.focus_capsule.update_steps(steps.clone());
                None
            }

            TurnStreamEvent::ArtifactEvent {
                artifact_id,
                title,
                kind,
                status,
                ..
            } => {
                let lbl = title.as_deref().unwrap_or(artifact_id.as_str());
                let k = kind.as_deref().unwrap_or("artifact");
                let st = status.as_deref().unwrap_or("updated");
                self.push_message(ChatEntry::SystemNotice {
                    kind: NoticeKind::Info,
                    title: format!("产物已更新 · {lbl}"),
                    detail: format!("类型 {k} · 状态 {st}（可在右翼「产物」Tab 审阅并 Proceed）"),
                });
                self.inspector.selected_artifact_id = Some(artifact_id.clone());
                let st_lower = st.to_ascii_lowercase();
                if !matches!(
                    st_lower.as_str(),
                    "approved" | "proceed" | "accepted" | "rejected"
                ) {
                    self.affective
                        .on_needs_approval(&format!("产物「{lbl}」等待审阅与 Proceed 确认"));
                }
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::SteerApplied { count, texts, step } => {
                self.pending_steer_session_id = None;
                self.composer_ui
                    .steering_state
                    .mark_acked(project_index::now_iso_compact());
                let detail = if texts.is_empty() {
                    format!(
                        "已于第 {} 步收到 {} 条补充要求",
                        step.unwrap_or(self.current_step),
                        count
                    )
                } else {
                    texts.join(" | ")
                };
                self.push_message(ChatEntry::SystemNotice {
                    kind: NoticeKind::Success,
                    title: format!("{} 已收到 ({count})", self.sending_target_label()),
                    detail,
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                } else {
                    self.has_unread_progress = true;
                }
                None
            }

            TurnStreamEvent::StepWarning {
                step,
                max_steps,
                remaining,
                message,
            } => {
                let detail = message.clone().unwrap_or_else(|| {
                    format!(
                        "当前第 {step} / {} 步，剩余 {remaining} 步预算",
                        max_steps.unwrap_or(self.active_max_steps)
                    )
                });
                self.push_message(ChatEntry::SystemNotice {
                    kind: NoticeKind::Warn,
                    title: "步数预算接近上限".to_string(),
                    detail,
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::StepLimit {
                step,
                max_steps,
                can_continue,
                message,
            } => {
                self.finish_streaming_assistant();
                let msg = message.clone().unwrap_or_else(|| {
                    format!(
                        "已到达本轮步数预算上限 ({step} / {max_steps} 步)，已安全暂停等待你的指令。"
                    )
                });
                self.step_limit_banner = Some(StepLimitBanner {
                    step: *step,
                    max_steps: *max_steps,
                    can_continue: *can_continue,
                    message: msg,
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                Some((format!("已达 {step} 步预算上限，可一键继续续航"), true))
            }

            TurnStreamEvent::HmmPush {
                ptr,
                snippet,
                weight,
                topic_shifted,
                ..
            } => {
                self.push_message(ChatEntry::HmmPush {
                    ptr: ptr.clone(),
                    snippet: snippet.clone(),
                    weight: *weight,
                    topic_shifted: *topic_shifted,
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::HuanqiBreak { reason, chars } => {
                let extra = chars
                    .map(|c| format!(" (检测长度 {c} 字符)"))
                    .unwrap_or_default();
                self.push_message(ChatEntry::SystemNotice {
                    kind: NoticeKind::Warn,
                    title: "换气护栏触发".to_string(),
                    detail: format!("{reason}{extra}"),
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::LoopGuard {
                step,
                repeat_count,
                tools,
                message,
                is_break,
            } => {
                let title = if *is_break {
                    format!("死循环安全熔断 (重复 {repeat_count} 次)")
                } else {
                    format!("死循环预警 (重复 {repeat_count} 次)")
                };
                let tool_str = if tools.is_empty() {
                    String::new()
                } else {
                    format!(" [工具: {}]", tools.join(", "))
                };
                let step_str = step.map(|s| format!("第 {s} 步: ")).unwrap_or_default();
                self.push_message(ChatEntry::SystemNotice {
                    kind: if *is_break {
                        NoticeKind::Error
                    } else {
                        NoticeKind::Warn
                    },
                    title,
                    detail: format!("{step_str}{message}{tool_str}"),
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::Aborted {
                step,
                stage,
                reason,
            } => {
                self.streaming = false;
                self.abort_busy = false;
                self.finish_streaming_assistant();
                self.focus_capsule.clear_turn();
                self.affective.on_turn_success(true);
                self.sync_reply_emotion_and_whisper();
                let st = step.map(|s| format!("第 {s} 步 ")).unwrap_or_default();
                let sg = stage
                    .as_deref()
                    .map(|v| format!("({v}) "))
                    .unwrap_or_default();
                self.push_message(ChatEntry::SystemNotice {
                    kind: NoticeKind::Warn,
                    title: "回合已中止".to_string(),
                    detail: format!("{st}{sg}{reason}"),
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::Error { message } => {
                self.finish_streaming_assistant();
                if let Some(draft) = self.retry_draft.clone() {
                    self.input_text = draft;
                    self.retry_notice = Some("发送失败，草稿已保留，可一键重试".to_string());
                }
                if let Some(sid) = self
                    .streaming_session_id
                    .clone()
                    .or_else(|| self.selected_session_id.clone())
                {
                    if let Some((pid, rid, gid)) = self
                        .project_index
                        .find_by_session_id(&sid)
                        .map(|(p, r, g)| (p.id.clone(), r.id.clone(), g.id.clone()))
                    {
                        if let Some(g) = self.project_index.find_group_mut(&pid, &rid, &gid) {
                            g.status = GroupStatus::Failed;
                            g.failure_reason = Some(truncate_chars(message, 60));
                        }
                        self.persist_project_index();
                    }
                }
                self.affective.on_turn_success(true);
                self.push_message(ChatEntry::SystemNotice {
                    kind: NoticeKind::Error,
                    title: "流式执行异常".to_string(),
                    detail: message.clone(),
                });
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                } else {
                    self.has_unread_progress = true;
                }
                Some((
                    format!("对话流错误: {}", truncate_chars(message, 80)),
                    false,
                ))
            }

            TurnStreamEvent::End {
                session_id,
                steps,
                max_steps,
                max_steps_reached,
                can_continue,
                ..
            } => {
                self.retry_draft = None;
                self.retry_notice = None;
                self.streaming = false;
                self.abort_busy = false;
                self.finish_streaming_assistant();
                self.focus_capsule.clear_turn();
                self.affective.on_turn_success(false);
                self.sync_reply_emotion_and_whisper();
                if let Some(sid) = session_id
                    .clone()
                    .filter(|s| !s.is_empty())
                    .or_else(|| self.selected_session_id.clone())
                {
                    if let Some((pid, rid, gid)) = self
                        .project_index
                        .find_by_session_id(&sid)
                        .map(|(p, r, g)| (p.id.clone(), r.id.clone(), g.id.clone()))
                    {
                        let reply_summary = self
                            .latest_assistant_reply_text()
                            .unwrap_or_else(|| "本轮回复已生成".to_string());
                        if let Some(g) = self.project_index.find_group_mut(&pid, &rid, &gid) {
                            g.status = GroupStatus::Ready;
                            g.failure_reason = None;
                            if g.versions.is_empty() {
                                let label = g.label.clone();
                                g.versions.push(project_index::DraftVersion {
                                    version: 1,
                                    parent_version: None,
                                    title: format!("{label}稿 v1"),
                                    summary: truncate_chars(&reply_summary, 80),
                                    asset_path: None,
                                    annotations: Vec::new(),
                                    created_at: project_index::now_iso_compact(),
                                });
                            }
                        }
                        self.persist_project_index();
                    }
                }
                if let Some(s) = steps {
                    self.current_step = *s;
                }
                if let Some(ms) = max_steps {
                    self.active_max_steps = *ms;
                }
                if *max_steps_reached && *can_continue && self.step_limit_banner.is_none() {
                    let s = steps.unwrap_or(self.current_step);
                    let ms = max_steps.unwrap_or(self.active_max_steps);
                    self.step_limit_banner = Some(StepLimitBanner {
                        step: s,
                        max_steps: ms,
                        can_continue: true,
                        message: format!(
                            "已到达本轮步数上限 ({s} / {ms} 步)，点击下方按钮无缝继续执行。"
                        ),
                    });
                }
                if let Some(sid) = session_id {
                    if self.selected_session_id.is_none() && !sid.is_empty() {
                        self.selected_session_id = Some(sid.clone());
                    }
                }
                self.pending_engine_refresh = true;
                self.pending_vitals_refresh = true;
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                } else {
                    self.has_unread_progress = true;
                }
                None
            }

            TurnStreamEvent::CacheTelemetry(snap) => {
                self.last_cache_telemetry = Some(snap.clone());
                if let Some(engine) = self.engine_snapshot.as_mut() {
                    engine.cache = Some(snap.clone());
                    if let Some(slots) = &snap.six_slot_breakdown {
                        engine.six_slot_breakdown = Some(slots.clone());
                    }
                }
                None
            }

            TurnStreamEvent::ContextCompacted {
                before_chars,
                after_chars,
                saved_chars,
                reason,
                summary,
                ..
            } => {
                // v3.0 去噪护栏：零收益换气（before == after 或 saved == 0 且无显式摘要）静默刷新水位，不再刷屏插横幅
                let zero_gain = *saved_chars == Some(0)
                    || matches!((*before_chars, *after_chars), (Some(b), Some(a)) if a >= b);
                if zero_gain
                    && summary
                        .as_deref()
                        .map(|s| s.trim().is_empty())
                        .unwrap_or(true)
                {
                    self.pending_vitals_refresh = true;
                    self.pending_engine_refresh = true;
                    self.last_cache_telemetry = None;
                    return None;
                }
                let reason_zh = reason.as_deref().map(|r| match r.trim() {
                    "watermark" => "上下文水位达到阈值，已自动完成换气整理",
                    "manual" => "已按手动指令完成换气整理",
                    "overflow" | "context_length" => "上下文接近上限，已自动压缩整理",
                    "step_mask" => "单回合旧工具输出已转为无损指针",
                    other if !other.is_empty() => other,
                    _ => "已完成上下文换气整理",
                });
                let detail = summary.clone().unwrap_or_else(|| {
                    match (before_chars, after_chars, saved_chars) {
                        (Some(b), Some(a), _) => format!(
                            "上下文已整理：{b} -> {a} 字符{}",
                            reason_zh.map(|r| format!(" ({r})")).unwrap_or_default()
                        ),
                        (_, _, Some(s)) => format!("上下文已整理，释放 {s} 字符"),
                        _ => reason_zh.unwrap_or("已完成上下文换气整理").to_string(),
                    }
                });
                // 合并本回合工具波次内连续的「上下文换气整理」横幅，避免长链任务出现 3+ 条重复提示
                let mut merged_into_existing = false;
                for entry in self.messages.iter_mut().rev().take(8) {
                    match entry {
                        ChatEntry::User { .. } | ChatEntry::Assistant { .. } => break,
                        ChatEntry::SystemNotice {
                            title,
                            detail: existing_detail,
                            ..
                        } if title.starts_with("上下文换气整理") => {
                            let prev_count = title
                                .strip_prefix("上下文换气整理 (x")
                                .and_then(|s| s.strip_suffix(')'))
                                .and_then(|n| n.parse::<usize>().ok())
                                .unwrap_or(1);
                            *title = format!("上下文换气整理 (x{})", prev_count + 1);
                            *existing_detail = detail.clone();
                            merged_into_existing = true;
                            break;
                        }
                        _ => {}
                    }
                }
                if !merged_into_existing {
                    self.push_message(ChatEntry::SystemNotice {
                        kind: NoticeKind::Info,
                        title: "上下文换气整理".to_string(),
                        detail,
                    });
                }
                self.pending_vitals_refresh = true;
                self.pending_engine_refresh = true;
                self.last_cache_telemetry = None;
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::PtcCheckpoint {
                description,
                checkpoint,
                ..
            } => {
                // 优先挂到当前活跃（ok.is_none()）的 soul_ptc_exec 工具调用卡片，其次最近一条 soul_ptc_exec
                let target_cid = self
                    .messages
                    .iter()
                    .rev()
                    .find_map(|entry| {
                        if let ChatEntry::ToolCall {
                            call_id, name, ok, ..
                        } = entry
                        {
                            if name == "soul_ptc_exec" && ok.is_none() {
                                return call_id.clone();
                            }
                        }
                        None
                    })
                    .or_else(|| {
                        self.messages.iter().rev().find_map(|entry| {
                            if let ChatEntry::ToolCall { call_id, name, .. } = entry {
                                if name == "soul_ptc_exec" {
                                    return call_id.clone();
                                }
                            }
                            None
                        })
                    });
                self.tool_group_ui.record_ptc_checkpoint(
                    target_cid.as_deref(),
                    description,
                    checkpoint.clone(),
                );
                let focus_title =
                    format!("PTC 检查点 #{} · {}", checkpoint.index, checkpoint.label);
                let detail_str = if !checkpoint.data_summary.is_empty() {
                    Some(checkpoint.data_summary.as_str())
                } else if !description.is_empty() {
                    Some(description.as_str())
                } else {
                    None
                };
                self.focus_capsule
                    .update_focus(focus_title, Some("ptc"), detail_str);
                if !self.user_scrolled_up {
                    self.auto_scroll_bottom = true;
                }
                None
            }

            TurnStreamEvent::SessionTitle { .. } => None,
        }
    }

    fn sync_reply_emotion_and_whisper(&mut self) {
        if let Some(latest_reply) = self.latest_assistant_reply_text() {
            let whisper = clean_reply_for_speech_or_whisper(&latest_reply, 96);
            if !whisper.is_empty() {
                self.pending_companion_whisper = Some(whisper);
            }
        }
    }

    fn replace_messages(&mut self, messages: Vec<ChatEntry>) {
        self.messages = messages;
        self.messages_epoch = self.messages_epoch.wrapping_add(1);
    }

    fn clear_messages(&mut self) {
        self.messages.clear();
        self.messages_epoch = self.messages_epoch.wrapping_add(1);
    }

    fn push_message(&mut self, entry: ChatEntry) {
        self.messages.push(entry);
        self.messages_epoch = self.messages_epoch.wrapping_add(1);
    }

    fn pop_message(&mut self) -> Option<ChatEntry> {
        let popped = self.messages.pop();
        if popped.is_some() {
            self.messages_epoch = self.messages_epoch.wrapping_add(1);
        }
        popped
    }

    fn ensure_streaming_assistant(&mut self) {
        let already = matches!(
            self.messages.last(),
            Some(ChatEntry::Assistant {
                streaming: true,
                ..
            })
        );
        if !already {
            self.push_message(ChatEntry::Assistant {
                text: String::new(),
                reasoning: String::new(),
                reasoning_open: false,
                streaming: true,
                time: None,
            });
        }
    }

    fn finish_streaming_assistant(&mut self) {
        let should_pop = match self.messages.last_mut() {
            Some(ChatEntry::Assistant {
                text,
                reasoning,
                streaming,
                ..
            }) => {
                *streaming = false;
                text.is_empty() && reasoning.is_empty()
            }
            _ => false,
        };
        if should_pop {
            self.pop_message();
        }
    }

    fn finish_streaming_assistant_if_nonempty(&mut self) {
        let should_pop = match self.messages.last_mut() {
            Some(ChatEntry::Assistant {
                text,
                reasoning,
                streaming,
                ..
            }) => {
                if !text.is_empty() || !reasoning.is_empty() {
                    *streaming = false;
                    false
                } else {
                    true
                }
            }
            _ => false,
        };
        if should_pop {
            self.pop_message();
        }
    }

    fn push_tool_trace(&mut self, item: ToolTraceEntry) {
        self.tool_trace.push(item);
        if self.tool_trace.len() > 24 {
            let drain_n = self.tool_trace.len() - 24;
            self.tool_trace.drain(0..drain_n);
        }
    }

    /// 迷你伴随态一键速聊复用同一套 Harness 流式通道。
    pub fn quick_send_companion(&mut self, api: &ApiHub, text: String) {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if self.streaming {
            self.send_steer(api, trimmed);
        } else {
            self.send_user_message(api, trimmed);
        }
    }

    pub fn execute_slash_command(&mut self, api: &ApiHub, cmd: &str) {
        match cmd.trim().to_ascii_lowercase().as_str() {
            "/plan" => {
                self.send_user_message(
                    api,
                    "请先进入规划模式：拆解执行步骤并生成可审阅的计划产物，等待我确认 Proceed 后再实施。".to_string(),
                );
            }
            "/team" => {
                self.pending_cross_nav = Some(WorkspaceCrossNav::OpenTabKey("team".to_string()));
            }
            "/cognitive" => {
                self.pending_cross_nav =
                    Some(WorkspaceCrossNav::OpenTabKey("cognitive".to_string()));
            }
            "/compact" => {
                if let Some(sid) = self.selected_session_id.clone() {
                    if !self.compact_busy {
                        self.compact_busy = true;
                        api.trigger_harness_compact(sid);
                    }
                }
            }
            "/rig" => {
                self.inspector.open_soulrig();
                self.compact_inspector = self.compact_layout;
            }
            "/clear" | "/new" => {
                self.trigger_new_session(api);
            }
            other => {
                self.send_user_message(api, other.to_string());
            }
        }
    }

    fn send_steer(&mut self, api: &ApiHub, text: String) {
        let target_label = self.sending_target_label();
        let target_sid = self
            .active_project_id
            .as_deref()
            .zip(self.active_round_id.as_deref())
            .zip(self.target_group_id.as_deref())
            .and_then(|((pid, rid), gid)| {
                self.project_index
                    .find_group(pid, rid, gid)
                    .map(|g| g.session_id.clone())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| self.streaming_session_id.clone())
            .or_else(|| self.selected_session_id.clone());

        if let Some(sid) = target_sid {
            self.steer_busy = true;
            self.pending_steer_session_id = Some(sid.clone());
            self.composer_ui.steering_state.mark_pending(
                target_label.clone(),
                text.clone(),
                project_index::now_iso_compact(),
            );
            self.push_message(ChatEntry::User {
                text: text.clone(),
                time: Some(format!("现在告诉 {target_label}")),
                is_steer: true,
                images: Vec::new(),
            });
            self.user_scrolled_up = false;
            self.has_unread_progress = false;
            self.auto_scroll_bottom = true;
            api.steer_turn(sid, text);
        } else {
            self.composer_ui.steering_state.mark_pending(
                target_label,
                text,
                project_index::now_iso_compact(),
            );
            self.composer_ui
                .steering_state
                .mark_failed("当前没有正在运行的目标会话");
        }
    }

    fn needs_workspace_choice(&self) -> bool {
        if self.pending_first_message.is_some() {
            return false;
        }
        self.viewing_archived_session.is_none()
            && self.messages.is_empty()
            && !self
                .selected_session_id
                .as_deref()
                .map(|sid| self.left_rail_ui.session_has_workspace_choice(sid))
                .unwrap_or(self.left_rail_ui.draft_workspace_choice.is_some())
    }

    fn restore_first_draft(&mut self) {
        if let Some(text) = self.pending_first_message.take() {
            if !self.input_text.is_empty() && !text.is_empty() {
                self.input_text.insert(0, '\n');
            }
            self.input_text.insert_str(0, &text);
            self.pending_images
                .splice(0..0, std::mem::take(&mut self.first_images));
            if self.left_rail_ui.draft_workspace_choice.is_none() {
                self.left_rail_ui.draft_workspace_choice = self.first_workspace.take();
            }
        }
    }

    fn add_turn_to_queue(&mut self, sid: String, text: String, images: Vec<PendingImage>) {
        self.turn_queues
            .entry(sid)
            .or_default()
            .push(DeferredTurn { text, images });
    }

    fn take_turn_for_active_session(&mut self) -> Option<(String, DeferredTurn)> {
        if self.streaming || self.viewing_archived_session.is_some() {
            return None;
        }
        let sid = self.selected_session_id.as_ref()?;
        let turns = self.turn_queues.get_mut(sid)?;
        if turns.is_empty() {
            return None;
        }
        let turn = turns.remove(0);
        if turns.is_empty() {
            self.turn_queues.remove(sid);
        }
        Some((sid.clone(), turn))
    }

    fn take_draft_images(&mut self) -> Vec<PendingImage> {
        if matches!(self.preview_lightbox, Some(ImageLightbox::Pending(_))) {
            self.preview_lightbox = None;
        }
        std::mem::take(&mut self.pending_images)
    }

    fn welcome_prompt(&mut self, api: &ApiHub, prompt: String) {
        if self.pending_first_message.is_some() || !self.input_text.trim().is_empty() {
            self.pending_companion_toast = Some(("已保留正在编辑的消息。".into(), false));
        } else if self.needs_workspace_choice()
            || !self.pending_images.is_empty()
            || !self.composer_ui.mentions.is_empty()
        {
            self.input_text = prompt;
            self.pending_companion_toast =
                Some(("问题已填入，确认工作区和附件后发送。".into(), true));
        } else {
            self.send_user_message(api, prompt);
        }
    }

    fn ion_start(&mut self, action: crate::ion::WelcomeAction) {
        use crate::ion::WelcomeAction;
        match action {
            WelcomeAction::Recall => {
                self.pending_cross_nav = Some(WorkspaceCrossNav::OpenEchoObservatory)
            }
            WelcomeAction::Diagnostics => {
                self.pending_cross_nav = Some(WorkspaceCrossNav::OpenKernelDiagnostics)
            }
            WelcomeAction::Plan => {
                if self.input_text.trim().is_empty() {
                    self.input_text =
                        "帮我整理今天的待办，标明哪些已经完成，建议下一步先做什么。".into();
                    self.pending_companion_toast =
                        Some(("问题已填入，可以修改后再发送。".into(), true));
                } else {
                    self.pending_companion_toast = Some(("已保留正在编辑的消息。".into(), false));
                }
            }
        }
    }

    fn send_user_message(&mut self, api: &ApiHub, text: String) {
        self.submit_turn(api, text, false);
    }

    fn submit_turn(&mut self, api: &ApiHub, text: String, with_images: bool) {
        if text.trim().is_empty() && (!with_images || self.pending_images.is_empty()) {
            return;
        }
        if self.viewing_archived_session.is_some() {
            self.pending_companion_toast = Some((
                "当前处于已归档会话只读视图，请先点击「一键恢复会话」后再发送消息".to_string(),
                false,
            ));
            return;
        }
        if let Some(sid) = self.selected_session_id.clone() {
            let images = if with_images {
                self.take_draft_images()
            } else {
                Vec::new()
            };
            self.launch_user_turn(api, sid, text, images);
        } else {
            if self.pending_first_message.is_some() {
                if self.input_text.is_empty() {
                    self.input_text = text;
                }
                self.pending_companion_toast =
                    Some(("首条消息正在等待创建会话，已保留新草稿。".into(), false));
                return;
            }
            self.first_workspace = self.left_rail_ui.draft_workspace_choice.take();
            self.first_images = if with_images {
                self.take_draft_images()
            } else {
                Vec::new()
            };
            self.pending_first_message = Some(text);
            if !self.create_session_busy {
                self.create_session_busy = true;
                api.create_session(None);
            }
        }
    }

    fn launch_user_turn(
        &mut self,
        api: &ApiHub,
        sid: String,
        text: String,
        drained_pending: Vec<PendingImage>,
    ) {
        self.composer_ui.on_session_or_stream_change();
        self.composer_ui.pre_enhance_draft = None;
        self.retry_draft = Some(text.clone());
        self.retry_notice = None;
        self.step_limit_banner = None;
        self.viewing_archived_session = None;
        let mut sent_images: Vec<UserImage> = Vec::with_capacity(drained_pending.len());
        let mut req_images: Vec<ImageView> = Vec::with_capacity(drained_pending.len());
        for p in drained_pending {
            let hash = image_content_hash(&p.data);
            self.put_cached_chat_texture(hash, p.thumb);
            req_images.push(ImageView {
                media_type: p.media_type.clone(),
                data: p.data.clone(),
            });
            sent_images.push(UserImage {
                media_type: p.media_type,
                data: p.data,
                size: p.thumb_size,
            });
        }

        self.push_message(ChatEntry::User {
            text: text.clone(),
            time: None,
            is_steer: false,
            images: sent_images,
        });
        self.push_message(ChatEntry::Assistant {
            text: String::new(),
            reasoning: String::new(),
            reasoning_open: false,
            streaming: true,
            time: None,
        });
        self.streaming = true;
        self.streaming_session_id = Some(sid.clone());
        self.current_step = 0;
        let ms = self.step_budget.to_max_steps();
        self.active_max_steps = ms.unwrap_or(120);
        self.active_unlimited = ms == Some(0);
        self.user_scrolled_up = false;
        self.auto_scroll_bottom = true;
        self.enforce_reasoning_capability();
        let opt_text = if text.trim().is_empty() {
            None
        } else {
            Some(text)
        };
        let mut req = TurnRequest::new(sid, opt_text, ms, false).with_model_override(
            self.selected_provider.clone(),
            self.selected_model.clone(),
            Some(self.effective_reasoning_effort()),
        );
        req.images = req_images;
        api.start_turn_stream_with_request(req);
    }

    fn continue_after_step_limit(&mut self, api: &ApiHub, max_steps: Option<u32>) {
        let Some(sid) = self
            .streaming_session_id
            .clone()
            .or_else(|| self.selected_session_id.clone())
        else {
            return;
        };
        self.step_limit_banner = None;
        self.streaming = true;
        self.streaming_session_id = Some(sid.clone());
        self.active_max_steps = max_steps.unwrap_or(80);
        self.active_unlimited = max_steps == Some(0);
        self.ensure_streaming_assistant();
        self.user_scrolled_up = false;
        self.auto_scroll_bottom = true;
        self.enforce_reasoning_capability();
        let req = TurnRequest::new(sid, None, max_steps, true).with_model_override(
            self.selected_provider.clone(),
            self.selected_model.clone(),
            Some(self.effective_reasoning_effort()),
        );
        api.start_turn_stream_with_request(req);
    }

    /// 收集当前会话与待发送的全部图像，供右翼 Media 画廊与 A/B 对比使用。
    fn collect_media_gallery(&self) -> Vec<MediaGalleryItem> {
        let mut items = Vec::new();
        for (idx, p) in self.pending_images.iter().enumerate() {
            items.push(MediaGalleryItem {
                id: format!("pending_{idx}"),
                label: format!("待发图 #{}", idx + 1),
                source_desc: p.media_type.clone(),
                tex_id: p.thumb.id(),
                size: p.thumb_size,
                copy_hint: format!(
                    "pending-image-{} ({}x{})",
                    idx + 1,
                    p.thumb_size[0],
                    p.thumb_size[1]
                ),
            });
        }
        for (m_idx, entry) in self.messages.iter().enumerate() {
            if let ChatEntry::User { images, .. } = entry {
                for (i_idx, im) in images.iter().enumerate() {
                    let h = image_content_hash(&im.data);
                    if let Some(tex) = self.peek_cached_chat_texture(h) {
                        let sz = if im.size[0] > 0 && im.size[1] > 0 {
                            im.size
                        } else {
                            tex.size()
                        };
                        items.push(MediaGalleryItem {
                            id: format!("msg_{m_idx}_{i_idx}_{h:016x}"),
                            label: format!("消息图 #{}-{}", m_idx + 1, i_idx + 1),
                            source_desc: im.media_type.clone(),
                            tex_id: tex.id(),
                            size: sz,
                            copy_hint: format!("chat-image:{h:016x} ({}x{})", sz[0], sz[1]),
                        });
                    }
                }
            }
        }
        items
    }
}

/// Chat 右翼实时 60fps SoulRig 宽舞台 & Powertools 嵌入式遥测上下文。
pub struct ChatCompanionContext<'a> {
    pub live2d: &'a mut Live2DState,
    pub live2d_bank: &'a Live2DTextureBank,
    pub soulrig: &'a mut SoulRigStageController,
    pub stage_ctrl: Option<&'a mut crate::stage::StageController>,
    pub powertools: Option<&'a mut PowertoolsUi>,
    pub frame_id: u64,
    pub dt: f32,
    pub floating_open: bool,
}

/// 兼容渲染入口（无伴随上下文）。
pub fn render_chat_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    elapsed: f32,
) {
    render_chat_panel_with_companion(ui, api, state, health, status, elapsed, None);
}

/// 渲染 AgentSoulNative v2.2 弹性三栏 Antigravity 超级拼装对话工作台。
pub fn render_chat_panel_with_companion(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    _status: Option<&StatusResponse>,
    elapsed: f32,
    mut companion: Option<ChatCompanionContext<'_>>,
) {
    let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.001, 0.05);
    state.ensure_loaded(api);
    state.ensure_draft_asset_textures_loaded(ui.ctx());
    if state.input_text != state.last_persisted_draft {
        let key = state.active_draft_key();
        state.project_index.save_draft(&key, &state.input_text);
        state.last_persisted_draft = state.input_text.clone();
        state.persist_project_index();
    }
    state.drain_async_image_workers(ui.ctx());
    state.focus_capsule.tick(ui.ctx(), dt);

    // Auto-send only a turn bound to this exact, active, writable session.
    if let Some((sid, turn)) = state.take_turn_for_active_session() {
        state.launch_user_turn(api, sid, turn.text, turn.images);
    }

    // 回合结束或切换模型后自动拉取最新 Harness 引擎遥测快照
    if state.pending_engine_refresh {
        state.pending_engine_refresh = false;
        if let Some(sid) = state.selected_session_id.clone() {
            state.engine_loading = true;
            api.fetch_harness_engine(sid);
        }
    }

    // 新建会话后同步待应用 Preset/PTC 或拉取当前会话预设状态
    if let Some(sid) = state.selected_session_id.clone() {
        if let Some((pid_opt, ptc_opt)) = state.pending_preset_sync.take() {
            state.pending_preset_fetch = false;
            state.preset_switching = true;
            api.set_session_preset(sid, pid_opt, ptc_opt);
        } else if state.pending_preset_fetch {
            state.pending_preset_fetch = false;
            api.fetch_session_preset(sid);
        }
    }

    // 提案 C：自动刷新当前会话肺活量水位（会话对齐 + 流式 4s 实时刷新 / 空闲 20s 保底刷新）
    if state.last_vitals_session_id != state.selected_session_id {
        state.last_vitals_session_id = state.selected_session_id.clone();
        state.pending_vitals_refresh = true;
        state.pending_checkpoint_refresh = true;
        state.inspector.checkpoints = None;
        state.inspector.checkpoint_diff = None;
        state.inspector.selected_checkpoint_id = None;
        state.inspector.rewind_confirm_id = None;
    }
    if state.pending_frames_refresh {
        state.pending_frames_refresh = false;
        if let Some(sid) = state.selected_session_id.clone() {
            state.frames_loading = true;
            api.fetch_session_frames(sid, state.frames_tail_limit);
        }
    }
    if state.pending_checkpoint_refresh {
        state.pending_checkpoint_refresh = false;
        if let Some(sid) = state.selected_session_id.clone() {
            api.fetch_session_checkpoints(sid);
        }
    }
    let vitals_poll_interval = if state.streaming { 4.0_f32 } else { 20.0_f32 };
    if state.pending_vitals_refresh
        || (elapsed - state.last_vitals_poll_elapsed) >= vitals_poll_interval
    {
        state.pending_vitals_refresh = false;
        state.last_vitals_poll_elapsed = elapsed;
        api.fetch_context_vitals(state.selected_session_id.clone());
    }

    // 融合右翼 Powertools 实时 context 额度 + SSE/引擎 CacheTelemetry + 服务端 /api/context/vitals，
    // 彻底杜绝「右翼已显示 77.17K 上下文占用、输入框肺活量仍停在 0%」的脱节问题。
    let effective_vitals = {
        let live_quota = companion
            .as_ref()
            .and_then(|c| c.powertools.as_ref())
            .and_then(|pt| pt.sidebar.live.as_ref())
            .and_then(|live| {
                live.quotas
                    .iter()
                    .find(|q| q.key.eq_ignore_ascii_case("context"))
                    .map(|q| (live.session_id.as_deref(), q))
            });
        resolve_effective_context_vitals(
            state.selected_session_id.as_deref(),
            state.context_vitals.as_ref(),
            state.sampled_cache_snapshot(),
            live_quota,
            state.streaming,
        )
    };

    // 三档真响应式：
    // 1) >= 1280px: 三栏（右栏默认收起，左栏 240px）
    // 2) 960..1279px: 展开右栏自动优先折叠左栏；中栏正文 < 520px 自动切全页审阅并给顶部「返回原消息」锚点
    // 3) < 960px: 单页栈式切换（列表 / 对话 / 成果）零丢草稿
    let avail = ui.available_size();
    let total_w = avail.x.max(320.0);
    let total_h = avail.y.max(400.0);
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_structural = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let is_editorial = is_structural;
    let ion_focus_solid = crate::ion::is_focus_solid_canvas(state.active_ion_mode());
    let splitter_w = if is_editorial { 5.0_f32 } else { 6.0_f32 };

    let is_narrow_band = total_w < 960.0;
    state.narrow_band_active = is_narrow_band;
    state.compact_layout = total_w < 1280.0;
    if state.compact_layout && !is_narrow_band && state.inspector.open {
        state.compact_inspector = true;
    } else if !state.compact_layout || !state.inspector.open || is_narrow_band {
        state.compact_inspector = false;
    }
    state.fullpage_review_active = !is_narrow_band && state.should_use_fullpage_review(total_w, splitter_w);

    let (left_target, right_target) = if is_narrow_band || state.fullpage_review_active {
        (0.0, 0.0)
    } else {
        state.panel_targets(total_w, splitter_w)
    };
    state.companion_pip_expanded =
        (right_target > 0.0 || (is_narrow_band && state.narrow_page == NarrowWorkspacePage::Artifacts))
            && state.inspector.active_tab == InspectorTab::SoulRig;
    if state.compact_layout || ion_focus_solid {
        // Focus 模式与紧凑窗口均严守 0ms 瞬切，杜绝双栏动画穿越。
        state.layout_springs.snap("ws_left_w", left_target);
        state.layout_springs.snap("ws_right_w", right_target);
    }

    let left_w = state.layout_springs.animate(
        "ws_left_w",
        left_target,
        left_target,
        SpringConfig::DRAWER_SLIDE,
    );
    let right_w = state.layout_springs.animate(
        "ws_right_w",
        right_target,
        right_target,
        SpringConfig::DRAWER_SLIDE,
    );
    state.layout_springs.tick_and_request_repaint(ui.ctx(), dt);

    let streaming_ids = state.active_streaming_session_ids();
    let mut left_actions = Vec::new();
    let mut speak_text_req: Option<String> = None;

    // < 960px 窄窗单页栈式切换栏（列表 / 对话 / 成果）
    let mut page_h = total_h;
    if is_narrow_band {
        Frame::NONE
            .fill(palette::with_alpha(tp.surface_1, 224))
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (page, lbl) in [
                        (NarrowWorkspacePage::List, "列表"),
                        (NarrowWorkspacePage::Chat, "对话"),
                        (NarrowWorkspacePage::Artifacts, "成果"),
                    ] {
                        let active = state.narrow_page == page;
                        if interactive_chip(ui, &tp, lbl, active, tp.accent_primary).clicked() {
                            state.narrow_page = page;
                            if page == NarrowWorkspacePage::Artifacts {
                                state.inspector.open = true;
                            }
                        }
                    }
                });
            });
        page_h = (ui.available_height()).max(260.0);
    }

    let show_left = if is_narrow_band {
        state.narrow_page == NarrowWorkspacePage::List
    } else if state.fullpage_review_active {
        false
    } else {
        left_w > 18.0
    };
    let show_center = if is_narrow_band {
        state.narrow_page == NarrowWorkspacePage::Chat
    } else {
        !state.fullpage_review_active
    };
    let show_right = if is_narrow_band {
        state.narrow_page == NarrowWorkspacePage::Artifacts
    } else if state.fullpage_review_active {
        true
    } else {
        right_w > 24.0
    };
    let eff_left_w = if is_narrow_band { total_w } else { left_w };
    let eff_right_w = if is_narrow_band || state.fullpage_review_active {
        total_w
    } else {
        right_w
    };
    let used_side = if is_narrow_band || state.fullpage_review_active {
        0.0
    } else {
        (if show_left { left_w + splitter_w } else { 0.0 })
            + (if show_right {
                right_w + splitter_w
            } else {
                0.0
            })
    };
    let center_w = (total_w - used_side).max(280.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;

        // ── 1. 左栏：4.5.1 去四边发光盒，改为通高贴边半透明垂幕 + 单侧 1px 分割发丝线 ──
        state.last_left_rail_rect = None;
        if show_left {
            let rail_resp = ui.allocate_ui_with_layout(vec2(eff_left_w, page_h), Layout::top_down(Align::Min), |ui| {
                let left_slot = ui.painter().add(Shape::Noop);
                let left_inner = Frame::NONE
                    .inner_margin(Margin::symmetric(10, 10))
                    .show(ui, |ui| {
                        ui.set_min_width((eff_left_w - 20.0).max(120.0));
                        ui.set_min_height((page_h - 20.0).max(120.0));
                        left_actions = render_left_rail(
                            ui,
                            api,
                            &state.sessions,
                            &state.archived_sessions,
                            state.show_archived,
                            state.selected_session_id.as_deref(),
                            state
                                .viewing_archived_session
                                .as_ref()
                                .map(|m| m.id.as_str()),
                            &streaming_ids,
                            &mut state.session_filter,
                            &mut state.session_sort,
                            state.sessions_loading,
                            state.sessions_error.as_deref(),
                            state.create_session_busy,
                            &state.project_index,
                            state.target_group_id.as_deref(),
                            &mut state.left_rail_ui,
                            elapsed,
                        );
                    });
                let lr = left_inner.response.rect;
                if cur_theme == ThemeId::IonTide && !tp.is_light && !ion_focus_solid {
                    let top_col = Color32::from_rgba_unmultiplied(8, 21, 43, 202);
                    let bot_col = Color32::from_rgba_unmultiplied(5, 13, 28, 245);
                    let mut mesh = egui::epaint::Mesh::default();
                    mesh.colored_vertex(lr.left_top(), top_col);
                    mesh.colored_vertex(lr.right_top(), top_col);
                    mesh.colored_vertex(lr.left_bottom(), bot_col);
                    mesh.colored_vertex(lr.right_bottom(), bot_col);
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(1, 3, 2);
                    ui.painter().set(left_slot, Shape::mesh(mesh));
                } else {
                    let left_fill = if ion_focus_solid {
                        tp.surface_0
                    } else if tp.is_light {
                        palette::with_alpha(tp.surface_0, 236)
                    } else {
                        palette::with_alpha(tp.surface_0, 224)
                    };
                    ui.painter().set(
                        left_slot,
                        Shape::rect_filled(lr, CornerRadius::ZERO, left_fill),
                    );
                }
            });
            state.last_left_rail_rect = Some(rail_resp.response.rect);

            if !is_narrow_band {
                // 单侧 1px 分割发丝线（拖拽或悬停高亮调节，零四边发光盒裁切）
                let (spl_r, spl_resp) =
                    ui.allocate_exact_size(vec2(splitter_w, page_h), Sense::drag());
                let line_w = if is_editorial { 0.65_f32 } else { 1.0_f32 };
                let line_col = if cur_theme == ThemeId::IonTide && !tp.is_light {
                    Color32::from_rgba_unmultiplied(156, 197, 255, 37)
                } else if is_editorial {
                    palette::with_alpha(tp.hairline, 210)
                } else {
                    palette::with_alpha(tp.hairline, 135)
                };
                ui.painter().line_segment(
                    [
                        pos2(spl_r.center().x, spl_r.top()),
                        pos2(spl_r.center().x, spl_r.bottom()),
                    ],
                    Stroke::new(line_w, line_col),
                );
                if spl_resp.hovered() || spl_resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    ui.painter().line_segment(
                        [
                            pos2(spl_r.center().x, spl_r.top() + 20.0),
                            pos2(spl_r.center().x, spl_r.bottom() - 20.0),
                        ],
                        Stroke::new(2.0_f32, tp.accent_primary),
                    );
                }
                if spl_resp.dragged() {
                    state.left_rail_width =
                        (state.left_rail_width + spl_resp.drag_delta().x).clamp(196.0, 320.0);
                    state
                        .layout_springs
                        .snap("ws_left_w", state.left_rail_width);
                }
            }
        }

        // ── 2. 中栏：4.5.1 彻底零外盒，直接呼吸在三态光学场景画布之上 ──────────
        if show_center {
            ui.allocate_ui_with_layout(
                vec2(center_w, page_h),
                Layout::top_down(Align::Min),
                |ui| {
                    Frame::NONE
                        .inner_margin(Margin::symmetric(8, 2))
                        .show(ui, |ui| {
                            let inner_w = (center_w - 16.0).max(260.0);
                            let inner_h = (page_h - 4.0).max(200.0);
                            ui.set_min_size(vec2(inner_w, inner_h));
                            speak_text_req = render_center_column(
                                ui,
                                api,
                                state,
                                health,
                                effective_vitals.as_ref(),
                                inner_w,
                                inner_h,
                                elapsed,
                            );
                        });
                },
            );
        }

        // ── 3. 右翼三稿评选 / 产物 / Diff / 媒体 / 灵境检查器（默认收起，贴边单线无外盒） ──
        if show_right {
            if !is_narrow_band && !state.fullpage_review_active {
                let (spl_r, spl_resp) =
                    ui.allocate_exact_size(vec2(splitter_w, page_h), Sense::drag());
                let line_w = if is_editorial { 0.65_f32 } else { 1.0_f32 };
                let line_col = if cur_theme == ThemeId::IonTide && !tp.is_light {
                    Color32::from_rgba_unmultiplied(156, 197, 255, 37)
                } else if is_editorial {
                    palette::with_alpha(tp.hairline, 210)
                } else {
                    palette::with_alpha(tp.hairline, 135)
                };
                ui.painter().line_segment(
                    [
                        pos2(spl_r.center().x, spl_r.top()),
                        pos2(spl_r.center().x, spl_r.bottom()),
                    ],
                    Stroke::new(line_w, line_col),
                );
                if spl_resp.hovered() || spl_resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                    ui.painter().line_segment(
                        [
                            pos2(spl_r.center().x, spl_r.top() + 20.0),
                            pos2(spl_r.center().x, spl_r.bottom() - 20.0),
                        ],
                        Stroke::new(2.0_f32, tp.accent_secondary),
                    );
                }
                if spl_resp.dragged() {
                    state.inspector.width =
                        (state.inspector.width - spl_resp.drag_delta().x).clamp(320.0, 620.0);
                    state
                        .layout_springs
                        .snap("ws_right_w", state.inspector.width);
                }
            }

            let gallery = state.collect_media_gallery();
            let latest_reply = state.latest_assistant_reply_text();
            let cache_snap = state.sampled_cache_snapshot().cloned();
            let six_slots = state.sampled_six_slots().cloned();
            let engine_snap = state.engine_snapshot.clone();
            let tool_trace = state.tool_trace.clone();
            let sid_clone = state.selected_session_id.clone();

            // 暂移出 inspector 以规避与 chat_snapshot 不可变借用冲突
            let mut inspector_tmp = std::mem::take(&mut state.inspector);
            let mut res_tuple = (None, None, false);
            let is_stage_tab = inspector_tmp.active_tab == InspectorTab::SoulRig;

            ui.allocate_ui_with_layout(
                vec2(eff_right_w, page_h),
                Layout::top_down(Align::Min),
                |ui| {
                    if is_stage_tab {
                        Frame::NONE.inner_margin(Margin::ZERO).show(ui, |ui| {
                            ui.set_min_size(vec2(eff_right_w, page_h));
                            res_tuple = render_right_inspector(
                                ui,
                                api,
                                &mut inspector_tmp,
                                state,
                                sid_clone.as_deref(),
                                latest_reply.as_deref(),
                                &gallery,
                                cache_snap.as_ref(),
                                six_slots.as_ref(),
                                state.context_vitals.as_ref(),
                                engine_snap.as_ref(),
                                &tool_trace,
                                companion.as_mut(),
                                elapsed,
                            );
                        });
                    } else {
                        let right_fill = if ion_focus_solid {
                            tp.surface_0
                        } else if cur_theme == ThemeId::IonTide && !tp.is_light {
                            Color32::from_rgba_unmultiplied(7, 17, 36, 232)
                        } else {
                            palette::with_alpha(tp.surface_0, 234)
                        };
                        Frame::NONE
                            .fill(right_fill)
                            .inner_margin(Margin::ZERO)
                            .show(ui, |ui| {
                                ui.set_min_size(vec2(eff_right_w, page_h));
                                res_tuple = render_right_inspector(
                                    ui,
                                    api,
                                    &mut inspector_tmp,
                                    state,
                                    sid_clone.as_deref(),
                                    latest_reply.as_deref(),
                                    &gallery,
                                    cache_snap.as_ref(),
                                    six_slots.as_ref(),
                                    state.context_vitals.as_ref(),
                                    engine_snap.as_ref(),
                                    &tool_trace,
                                    companion.as_mut(),
                                    elapsed,
                                );
                            });
                    }
                },
            );

            state.inspector = inspector_tmp;
            if let Some(nav) = res_tuple.0 {
                state.pending_powertools_nav = Some(nav);
            }
            if let Some(t) = res_tuple.1 {
                state.pending_companion_toast = Some(t);
            }
            if res_tuple.2 {
                state.pending_open_floating_companion = true;
            }
        }
    });

    // 处理右翼三稿评选动作（选稿、区域批注、以该稿继续、重试该组、退出评选）
    let review_actions: Vec<DraftReviewAction> =
        std::mem::take(&mut state.inspector.pending_review_actions);
    for ract in review_actions {
        match ract {
            DraftReviewAction::SelectDraft {
                project_id,
                round_id,
                group_id,
                version,
            } => {
                state.active_project_id = Some(project_id.clone());
                state.active_round_id = Some(round_id.clone());
                state.viewing_group_id = Some(group_id.clone());
                state.viewing_version = Some(version);
                state
                    .project_index
                    .record_draft_selection(&project_id, &round_id, &group_id, version);
                state.persist_project_index();
            }
            DraftReviewAction::AddAnnotation {
                project_id,
                round_id,
                group_id,
                version,
                rect_norm,
                note,
            } => {
                if state
                    .project_index
                    .add_region_annotation(
                        &project_id,
                        &round_id,
                        &group_id,
                        version,
                        rect_norm,
                        note,
                    )
                    .is_some()
                {
                    state.persist_project_index();
                    state.pending_companion_toast =
                        Some((format!("已保存区域批注 (绑定 v{version})"), true));
                }
            }
            DraftReviewAction::RemoveAnnotation {
                project_id,
                round_id,
                group_id,
                version,
                annotation_id,
            } => {
                if state.project_index.remove_region_annotation(
                    &project_id,
                    &round_id,
                    &group_id,
                    version,
                    &annotation_id,
                ) {
                    state.persist_project_index();
                }
            }
            DraftReviewAction::ContinueFromDraft {
                project_id,
                round_id,
                group_id,
                source_version,
                instruction,
            } => {
                let (group_label, src_asset, anns_desc, target_sid) = state
                    .project_index
                    .find_group(&project_id, &round_id, &group_id)
                    .map(|g| {
                        let asset = g
                            .version(source_version)
                            .and_then(|v| v.asset_path.clone());
                        let anns = g
                            .annotations_for_version(source_version)
                            .iter()
                            .enumerate()
                            .map(|(i, a)| {
                                format!(
                                    "区域#{}[{:.2},{:.2}-{:.2},{:.2}]: {}",
                                    i + 1,
                                    a.rect_norm[0],
                                    a.rect_norm[1],
                                    a.rect_norm[2],
                                    a.rect_norm[3],
                                    a.note
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("；");
                        (g.label.clone(), asset, anns, g.session_id.clone())
                    })
                    .unwrap_or_else(|| ("乙".to_string(), None, String::new(), String::new()));

                let mut full_prompt = format!(
                    "基于 {}稿 v{source_version} 继续生成新版草稿（保留旧版与其他组原稿）：",
                    group_label
                );
                if !anns_desc.is_empty() {
                    full_prompt.push_str(&format!("\n区域批注：{anns_desc}"));
                }
                if !instruction.trim().is_empty() {
                    full_prompt.push_str(&format!("\n修改要求：{}", instruction.trim()));
                }
                let next_draft = state.project_index.create_next_draft_version(
                    &project_id,
                    &round_id,
                    &group_id,
                    Some(source_version),
                    format!("{group_label}稿 v{}", source_version + 1),
                    if instruction.trim().is_empty() {
                        format!("基于 v{source_version} 继续")
                    } else {
                        instruction.clone()
                    },
                    src_asset,
                );
                if let Some(dv) = next_draft {
                    state.active_project_id = Some(project_id.clone());
                    state.active_round_id = Some(round_id.clone());
                    state.viewing_group_id = Some(group_id.clone());
                    state.viewing_version = Some(dv.version);
                    state.target_group_id = Some(group_id.clone());
                    state.workspace_group_filter = format!("{group_label}组");
                    state.inspector.review_selected_version = Some(dv.version);
                    state.project_index.record_draft_selection(
                        &project_id,
                        &round_id,
                        &group_id,
                        dv.version,
                    );
                    state.persist_project_index();
                    if !target_sid.is_empty() {
                        state.select_session(api, target_sid);
                    }
                    state.input_text = full_prompt;
                    state.save_active_draft_to_index();
                    state.pending_companion_toast = Some((
                        format!(
                            "已创建 {}稿 v{} 草稿并填入目标指令（v{source_version} 与其余组原样保留）",
                            group_label, dv.version
                        ),
                        true,
                    ));
                }
            }
            DraftReviewAction::RetryGroup {
                project_id,
                round_id,
                group_id,
            } => {
                let mut retry_sid = String::new();
                let mut g_label = String::new();
                if let Some(g) = state
                    .project_index
                    .find_group_mut(&project_id, &round_id, &group_id)
                {
                    g.status = GroupStatus::Running;
                    g.failure_reason = None;
                    retry_sid = g.session_id.clone();
                    g_label = g.label.clone();
                }
                state.persist_project_index();
                state.active_project_id = Some(project_id.clone());
                state.active_round_id = Some(round_id.clone());
                state.target_group_id = Some(group_id.clone());
                if !retry_sid.is_empty() {
                    state.select_session(api, retry_sid);
                } else {
                    state
                        .pending_group_session_binds
                        .push_back((project_id, round_id, group_id));
                    state.trigger_new_session(api);
                }
                state.pending_companion_toast =
                    Some((format!("正在单独重试 {g_label}组（其余已完成稿件保持不动）"), true));
            }
            DraftReviewAction::AttachGalleryToGroup {
                project_id,
                round_id,
                group_id,
                gallery_idx,
            } => {
                if let Some(dv) = state.project_index.create_next_draft_version(
                    &project_id,
                    &round_id,
                    &group_id,
                    None,
                    String::new(),
                    "已关联会话图像".to_string(),
                    Some(format!("gallery:{gallery_idx}")),
                ) {
                    state.viewing_group_id = Some(group_id.clone());
                    state.viewing_version = Some(dv.version);
                    state.inspector.review_selected_group_id = Some(group_id.clone());
                    state.inspector.review_selected_version = Some(dv.version);
                    state.persist_project_index();
                    state.pending_companion_toast =
                        Some((format!("已将当前图像关联为 {} v{}", dv.title, dv.version), true));
                }
            }
            DraftReviewAction::ExitReview => {
                state.exit_review_focus();
                state.inspector.open = false;
                state.narrow_page = NarrowWorkspacePage::Chat;
            }
            DraftReviewAction::ReturnToChatMessage => {
                state.fullpage_review_active = false;
                state.inspector.open = false;
                state.narrow_page = NarrowWorkspacePage::Chat;
            }
        }
    }

    // 执行消息悬停触发的语音朗读请求
    if let Some(txt) = speak_text_req {
        if let Some(comp) = companion.as_mut() {
            match comp.soulrig.start_voice_test(Some(&txt)) {
                Ok(()) => {
                    state.pending_companion_toast = Some(("正在合成朗读此条回复".to_string(), true))
                }
                Err(e) => {
                    state.pending_companion_toast = Some((format!("语音朗读不可用: {e}"), false))
                }
            }
        }
    }

    // 处理左栏动作
    for act in left_actions {
        match act {
            LeftRailAction::CreateSession => {
                state.save_active_draft_to_index();
                state.save_current_to_stream_cache();
                state.viewing_archived_session = None;
                state.selected_session_id = None;
                state.clear_messages();
                state.streaming = false;
                state.left_rail_ui.draft_workspace_choice =
                    state.left_rail_ui.pending_draft_ws.take();
                state.pending_images.clear();
                state.restore_draft_for_key(NEW_CHAT_DRAFT_KEY);
                state.narrow_page = NarrowWorkspacePage::Chat;
                state.selected_provider = None;
                state.selected_model = None;
                if let Some(active) = state
                    .selectable_models
                    .as_ref()
                    .and_then(|models| models.active.as_ref())
                {
                    if !active.provider.is_empty() {
                        state.selected_provider = Some(active.provider.clone());
                    }
                    if !active.model.is_empty() {
                        state.selected_model = Some(active.model.clone());
                    }
                    if !active.reasoning_effort.is_empty() {
                        state.reasoning_effort = active.reasoning_effort.clone();
                    }
                    state.enforce_reasoning_capability();
                }
                api.fetch_models();
            }
            LeftRailAction::SelectActiveSession(sid) => {
                state.select_session(api, sid);
                state.narrow_page = NarrowWorkspacePage::Chat;
            }
            LeftRailAction::SelectArchivedSession(meta) => {
                state.select_archived_session(api, meta);
                state.narrow_page = NarrowWorkspacePage::Chat;
            }
            LeftRailAction::SwitchArchiveMode(arch) => {
                state.show_archived = arch;
                if arch {
                    state.sessions_loading = true;
                    api.fetch_archived_sessions();
                } else {
                    state.viewing_archived_session = None;
                    api.fetch_sessions();
                }
            }
            LeftRailAction::RenameSession { id, title } => {
                if let Some(meta) = state.sessions.iter_mut().find(|s| s.id == id) {
                    meta.title = Some(title.clone());
                    meta.title_locked = true;
                    meta.auto_titled = false;
                }
                if state.selected_session_id.as_deref() == Some(id.as_str()) {
                    state.selected_session_title = Some(title.clone());
                }
                api.patch_session(id, Some(title), None);
            }
            LeftRailAction::TogglePinSession { id, pinned } => {
                if let Some(meta) = state.sessions.iter_mut().find(|s| s.id == id) {
                    meta.pinned = pinned;
                }
                api.patch_session(id, None, Some(pinned));
            }
            LeftRailAction::SessionRowCmd { id, action } => match action {
                SessionRowAction::Archive => api.archive_session(id),
                SessionRowAction::Restore => api.restore_session(id),
                SessionRowAction::Delete => api.delete_session(id),
            },
            LeftRailAction::CreateProject { name, shared_refs } => {
                let pid = state.project_index.create_project(name.clone(), shared_refs);
                state.active_project_id = Some(pid);
                state.persist_project_index();
                state.pending_companion_toast =
                    Some((format!("已新建项目「{name}」"), true));
            }
            LeftRailAction::CreateRound {
                project_id,
                title,
                goal,
                shared_refs,
                group_specs,
            } => {
                if let Some(rid) = state.project_index.create_round(
                    &project_id,
                    title.clone(),
                    goal,
                    shared_refs,
                    group_specs,
                ) {
                    state.active_project_id = Some(project_id.clone());
                    state.active_round_id = Some(rid.clone());
                    if let Some(first_gid) = state
                        .project_index
                        .find_round(&project_id, &rid)
                        .and_then(|r| r.groups.first())
                        .map(|g| g.id.clone())
                    {
                        state.target_group_id = Some(first_gid);
                        state.workspace_group_filter = "甲组".to_string();
                    }
                    state.persist_project_index();
                    state.pending_companion_toast =
                        Some((format!("已建立新一轮「{title}」（甲/乙/丙三组）"), true));
                }
            }
            LeftRailAction::FocusProjectGroup {
                project_id,
                round_id,
                group_id,
                open_review,
            } => {
                state.active_project_id = Some(project_id.clone());
                state.active_round_id = Some(round_id.clone());
                state.target_group_id = Some(group_id.clone());
                let (sid, g_label, latest_ver) = state
                    .project_index
                    .find_group(&project_id, &round_id, &group_id)
                    .map(|g| (g.session_id.clone(), g.label.clone(), g.latest_version_num()))
                    .unwrap_or_default();
                if !g_label.is_empty() {
                    state.workspace_group_filter = format!("{g_label}组");
                }
                if let Some(ver) = latest_ver {
                    state.viewing_group_id = Some(group_id.clone());
                    state.viewing_version = Some(ver);
                    state.project_index.record_draft_selection(
                        &project_id,
                        &round_id,
                        &group_id,
                        ver,
                    );
                    state.persist_project_index();
                }
                if !sid.is_empty() {
                    state.select_session(api, sid);
                }
                if open_review {
                    state.inspector.open_draft_review(
                        Some(project_id),
                        Some(round_id),
                        Some(group_id),
                        latest_ver,
                    );
                    state.enter_focus_for_review();
                    state.narrow_page = NarrowWorkspacePage::Artifacts;
                } else {
                    state.narrow_page = NarrowWorkspacePage::Chat;
                }
            }
            LeftRailAction::OpenRoundReview {
                project_id,
                round_id,
            } => {
                state.active_project_id = Some(project_id.clone());
                state.active_round_id = Some(round_id.clone());
                let first_ready = state
                    .project_index
                    .find_round(&project_id, &round_id)
                    .and_then(|r| {
                        r.last_selected_group_id
                            .clone()
                            .zip(r.last_selected_version)
                            .or_else(|| {
                                r.groups
                                    .iter()
                                    .find_map(|g| g.latest_version_num().map(|v| (g.id.clone(), v)))
                            })
                    });
                state.inspector.open_draft_review(
                    Some(project_id),
                    Some(round_id),
                    first_ready.as_ref().map(|(g, _)| g.clone()),
                    first_ready.as_ref().map(|(_, v)| *v),
                );
                state.enter_focus_for_review();
                state.narrow_page = NarrowWorkspacePage::Artifacts;
            }
            LeftRailAction::RetryGroup {
                project_id,
                round_id,
                group_id,
            } => {
                let mut sid = String::new();
                let mut lbl = String::new();
                if let Some(g) = state
                    .project_index
                    .find_group_mut(&project_id, &round_id, &group_id)
                {
                    g.status = GroupStatus::Running;
                    g.failure_reason = None;
                    sid = g.session_id.clone();
                    lbl = g.label.clone();
                }
                state.persist_project_index();
                state.active_project_id = Some(project_id.clone());
                state.active_round_id = Some(round_id.clone());
                state.target_group_id = Some(group_id.clone());
                if !lbl.is_empty() {
                    state.workspace_group_filter = format!("{lbl}组");
                }
                if !sid.is_empty() {
                    state.select_session(api, sid);
                } else {
                    state
                        .pending_group_session_binds
                        .push_back((project_id, round_id, group_id));
                    state.trigger_new_session(api);
                }
                state.narrow_page = NarrowWorkspacePage::Chat;
                state.pending_companion_toast = Some((
                    format!("已仅重启 {lbl}组（已完成稿件与阅读位置保持不动）"),
                    true,
                ));
            }
            LeftRailAction::CollapseRail => {
                state.toggle_left_rail();
            }
            LeftRailAction::OpenHubTarget(key) => {
                state.pending_cross_nav = Some(WorkspaceCrossNav::OpenTabKey(key));
            }
        }
    }

    // 模态浮层：模型选择器 / Preset 运行预设选择器 / Prompt 预览 / 图片独立灯箱
    if state.model_picker_open {
        render_model_picker_modal(ui.ctx(), api, state, elapsed);
    }
    if state.preset_picker_open {
        render_preset_picker_modal(ui.ctx(), api, state, elapsed);
    }
    if state.prompt_modal_open {
        render_prompt_preview_modal(ui.ctx(), state, elapsed);
    }
    if state.preview_lightbox.is_some() {
        render_image_lightbox_modal(ui.ctx(), state);
    }
}

/// 渲染中栏（38px 极简双标顶栏 + 杂志居中正文流 + Live Focus 悬浮胶囊 + 超级输入舱）。
#[allow(clippy::too_many_arguments)]
fn render_center_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    effective_vitals: Option<&ContextVitalsResponse>,
    center_w: f32,
    total_h: f32,
    elapsed: f32,
) -> Option<String> {
    let tp = active_palette();
    let cur_theme = active_theme();
    let mut speak_req = None;
    let center_top_bounds = Rect::from_min_size(ui.cursor().min, vec2(center_w, 40.0));

    // 1. 按需 30px 无盒上下文细带（普通单聊彻底收起为 0px，左右角挂 30x30 幽灵折叠/右翼标）
    render_chat_workspace_header(ui, api, state, elapsed);
    paint_center_corner_toggles(ui, state, center_top_bounds);

    // 2. 归档会话轻量只读横幅 + 一键恢复按钮（SDF 表面）
    if let Some(arch) = state.viewing_archived_session.clone() {
        let arch_slot = ui.painter().add(Shape::Noop);
        let arch_inner = Frame::NONE
            .inner_margin(Margin {
                left: 15,
                right: 12,
                top: 7,
                bottom: 7,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    semantic_badge(ui, &tp, "只读归档会话", tp.semantic_warn);
                    ui.label(
                        RichText::new(format!(
                            "正在完整浏览归档会话「{}」的历史记录",
                            state.left_rail_ui.effective_title(&arch)
                        ))
                        .size(type_scale::CAPTION)
                        .color(tp.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if action_pill_button(
                            ui,
                            Some(IconKind::RefreshSync),
                            "一键恢复会话",
                            tp.semantic_ok,
                            true,
                            elapsed,
                        )
                        .clicked()
                        {
                            api.restore_session(arch.id);
                        }
                    });
                });
            });
        let arch_st = SdfSurfaceStyle::from_theme(
            &tp,
            None,
            Some(palette::mix_color(
                tp.surface_2,
                tp.semantic_warn,
                0.12,
                232,
            )),
            Some(tp.semantic_warn),
            Some(tp.semantic_warn),
            false,
            None,
        );
        soul_gfx::paint_sdf_surface_into_slot(
            ui.painter(),
            arch_slot,
            arch_inner.response.rect,
            &arch_st,
        );
        ui.add_space(6.0);
    }

    // 3. 中央消息流（严格水平居中约束 760px，宽代码块/表格放宽至 860px；按顶栏与横幅扣减后的真实剩余高度精确扣减
    //    实测输入舱高度 + 实测 Live Focus 高度 + 全部 egui item_spacing 与底部 8px 呼吸留白，数学上杜绝底栏遮挡）
    let _ = total_h;
    let remaining_h = ui.available_height().max(200.0);
    let sy = ui.spacing().item_spacing.y;
    let focus_visible = state.focus_capsule.has_visible_content(state.streaming);
    let focus_h_est = if focus_visible {
        state.last_focus_height.clamp(34.0, 260.0)
    } else {
        0.0
    };
    let comp_h_est = if state.viewing_archived_session.is_some() {
        state.last_composer_height.clamp(68.0, 140.0)
    } else {
        state.last_composer_height.clamp(112.0, 320.0)
    };
    let inter_gap = if focus_visible {
        4.0 + 5.0 + sy * 4.0 + 10.0
    } else {
        4.0 + sy * 2.0 + 10.0
    };
    let max_reserve = (remaining_h - 88.0).max(120.0);
    let composer_reserve = (comp_h_est + focus_h_est + inter_gap).clamp(110.0, max_reserve);
    let scroll_h = (remaining_h - composer_reserve).max(80.0);
    let avail_center = ui.available_rect_before_wrap();
    state.last_chat_center_rect = Some(Rect::from_min_size(
        avail_center.min,
        vec2(avail_center.width().max(120.0), scroll_h),
    ));

    // 4.5.1 三态版心宽度：
    // - Home 空首屏：左安全区 `min(36vw..54%, 660px)`，完整让出右侧 58% 主角画布；
    // - Together 阅读态：居中 `<=68ch` (`min(740px, 76%)`)，宽代码块/表格放宽至 `840px`；
    // - Focus 专注态：居中宽列 `min(760px, 88vw)`。
    let ion_mode = state.active_ion_mode();
    let is_home_empty = state.viewing_archived_session.is_none() && state.messages.is_empty();
    let (content_col_w, text_col_w, side_pad) = if ion_mode == IonWindowMode::Focus {
        let tw = (center_w * 0.88).clamp(280.0, 760.0).min((center_w - 24.0).max(260.0));
        let cw = (center_w * 0.88).clamp(tw, 840.0).min((center_w - 24.0).max(260.0));
        (cw, tw, ((center_w - cw) * 0.5).max(8.0))
    } else if is_home_empty && cur_theme != ThemeId::TideLetterR2 && center_w >= 760.0 {
        let cw = (center_w * 0.42).clamp(320.0, 440.0).min((center_w - 48.0).max(320.0));
        let pad = (center_w * 0.045).clamp(28.0, 96.0);
        (cw, cw, pad)
    } else {
        let tw = (center_w * 0.76).clamp(280.0, 740.0).min((center_w - 24.0).max(260.0));
        let cw = (center_w * 0.84).clamp(tw, 840.0).min((center_w - 24.0).max(260.0));
        (cw, tw, ((center_w - cw) * 0.5).max(8.0))
    };

    let mut flow_layout = std::mem::take(&mut state.message_layout);
    flow_layout.sync(
        &state.messages,
        &state.tool_group_ui.durations_by_call,
        state.selected_session_id.as_deref(),
        state.frames_tail_limit,
        content_col_w,
        active_theme(),
        state.messages_epoch,
    );
    let mut flow_measurements = Vec::new();
    let mut flow_anchor_index = 0usize;
    let mut needs_layout_resync = false;

    let mut scroll_out = ScrollArea::vertical()
        .id_salt(if state.messages.is_empty() {
            "workspace_empty_welcome"
        } else {
            "workspace_center_msg_scroll"
        })
        .max_height(scroll_h)
        .auto_shrink([false, false])
        .stick_to_bottom(!state.messages.is_empty() && !state.user_scrolled_up)
        .show_viewport(ui, |ui, viewport| {
            let scroll_content_y = ui.cursor().top();
            ui.set_width(center_w);
            ui.horizontal_top(|ui| {
                ui.add_space(side_pad);
                ui.allocate_ui_with_layout(
                    vec2(content_col_w, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        ui.set_max_width(content_col_w);

                        // 顶部「加载更早历史」翻页按钮（突破 300 帧死锁！）
                        if state.selected_session_id.is_some()
                            && !state.messages.is_empty()
                            && (state.frames_truncated || state.frames_tail_limit < 2000)
                        {
                            ui.horizontal(|ui| {
                                let next_limit = match state.frames_tail_limit {
                                    0..=300 => 600,
                                    301..=600 => 1200,
                                    601..=1200 => 2000,
                                    _ => 0,
                                };
                                let lbl = if state.frames_loading {
                                    "正在加载更早历史...".to_string()
                                } else if next_limit == 0 {
                                    "加载全部历史记录".to_string()
                                } else {
                                    format!(
                                        "加载更早历史 (当前 {} 帧 -> {} 帧)",
                                        state.frames_tail_limit, next_limit
                                    )
                                };
                                if interactive_chip(ui, &tp, &lbl, false, tp.accent_secondary)
                                    .clicked()
                                    && !state.frames_loading
                                {
                                    if let Some(sid) = state.selected_session_id.clone() {
                                        state.frames_tail_limit = next_limit;
                                        state.frames_loading = true;
                                        state.user_scrolled_up = true;
                                        api.fetch_session_frames(sid, next_limit);
                                    }
                                }
                            });
                            ui.add_space(8.0);
                        }

                        let message_top_offset = ui.cursor().top() - scroll_content_y;
                        let message_offset = (viewport.min.y - message_top_offset).max(0.0);
                        flow_anchor_index = flow_layout.heights.find_index(message_offset);

                        if state.messages.is_empty() && !state.frames_loading {
                            render_welcome_hero(
                                ui, api, state, health, text_col_w, scroll_h, elapsed,
                                crate::theme::with_active_theme_overrides(|ov| {
                                    ov.backdrop_mode == crate::theme::BackdropMode::Image
                                }),
                            );
                        } else {
                            let mut open_img_req: Option<(u64, [usize; 2])> = None;
                            let mut quote_req: Option<String> = None;

                            let visible = flow_layout.visible_range(message_offset, viewport.height(), 4);
                            let prefix_height = flow_layout.heights.prefix_sum(visible.start);
                            let content_height = flow_layout.heights.total();
                            ui.add_space(prefix_height);
                            for item_index in visible.clone() {
                                let item = flow_layout.items[item_index];
                                let row_top = ui.cursor().top();
                                if item.tool_group {
                                    if let Some(span) = resolve_tool_group_span(
                                        &state.messages,
                                        &state.tool_group_ui.durations_by_call,
                                        item,
                                    ) {
                                        let sid = state.selected_session_id.clone();
                                        render_tool_group_card(
                                            ui,
                                            api,
                                            sid.as_deref(),
                                            &span,
                                            &mut state.messages,
                                            &mut state.tool_group_ui,
                                            elapsed,
                                        );
                                        ui.add_space(8.0);
                                    } else {
                                        // Layout drifted out of sync with `state.messages`; degrade gracefully
                                        // to per-message rendering and force a full layout rebuild next pass.
                                        needs_layout_resync = true;
                                        let safe_end = item.end.min(state.messages.len());
                                        for msg_idx in item.start..safe_end {
                                            let (img_click, q_txt, spk) = render_single_message(
                                                ui,
                                                api,
                                                state,
                                                msg_idx,
                                                text_col_w,
                                                content_col_w,
                                                health.is_some_and(|h| h.ok),
                                                elapsed,
                                            );
                                            if img_click.is_some() {
                                                open_img_req = img_click;
                                            }
                                            if q_txt.is_some() {
                                                quote_req = q_txt;
                                            }
                                            if spk.is_some() {
                                                speak_req = spk;
                                            }
                                            ui.add_space(10.0);
                                        }
                                    }
                                } else {
                                    let (img_click, q_txt, spk) = render_single_message(
                                        ui,
                                        api,
                                        state,
                                        item.start,
                                        text_col_w,
                                        content_col_w,
                                        health.is_some_and(|h| h.ok),
                                        elapsed,
                                    );
                                    if img_click.is_some() {
                                        open_img_req = img_click;
                                    }
                                    if q_txt.is_some() {
                                        quote_req = q_txt;
                                    }
                                    if spk.is_some() {
                                        speak_req = spk;
                                    }
                                    ui.add_space(10.0);
                                }
                                flow_measurements.push((item_index, (ui.cursor().top() - row_top).max(1.0)));
                            }
                            ui.add_space((content_height - flow_layout.heights.prefix_sum(visible.end)).max(0.0));

                            if let Some((hash, sz)) = open_img_req {
                                // 单击图片即开：优先跳右翼 Media 画廊高亮定位，若右翼收起则弹灯箱
                                let gallery = state.collect_media_gallery();
                                let hash_tag = format!("{hash:016x}");
                                if !state.zen_mode {
                                    if let Some(g_idx) =
                                        gallery.iter().position(|g| g.id.contains(&hash_tag))
                                    {
                                        state.inspector.open_media_index(g_idx);
                                        state.compact_inspector = state.compact_layout;
                                    } else {
                                        state.preview_lightbox =
                                            Some(ImageLightbox::Message { hash, size: sz });
                                    }
                                } else {
                                    state.preview_lightbox =
                                        Some(ImageLightbox::Message { hash, size: sz });
                                }
                            }
                            if let Some(qt) = quote_req {
                                let clean: String = qt.chars().take(120).collect();
                                if !state.input_text.is_empty() {
                                    state.input_text.push('\n');
                                }
                                state.input_text.push_str(&format!("> {clean}\n\n"));
                            }
                        }

                        // 内联 `ask_user` 审批卡片
                        render_inline_ask_user_cards(
                            ui,
                            api,
                            &state.open_questions,
                            &mut state.question_drafts,
                            &mut state.answering_question_id,
                            elapsed,
                        );

                        // 步数预算达到上限一键续跑横幅
                        if let Some(banner) = state.step_limit_banner.clone() {
                            let sb_slot = ui.painter().add(Shape::Noop);
                            let sb_inner = Frame::NONE
                                .inner_margin(Margin {
                                    left: 14,
                                    right: 10,
                                    top: 10,
                                    bottom: 10,
                                })
                                .show(ui, |ui| {
                                    ui.label(bold_text(
                                        &banner.message,
                                        type_scale::CAPTION,
                                        tp.text_primary,
                                    ));
                                    if banner.can_continue {
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Play),
                                                "继续执行 (+80 步)",
                                                tp.accent_primary,
                                                true,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                state.continue_after_step_limit(api, Some(80));
                                            }
                                            if action_pill_button(
                                                ui,
                                                Some(IconKind::Sparkles),
                                                "继续续航 (无限)",
                                                tp.accent_highlight,
                                                false,
                                                elapsed,
                                            )
                                            .clicked()
                                            {
                                                state.continue_after_step_limit(api, Some(0));
                                            }
                                        });
                                    }
                                });
                            let sb_st = SdfSurfaceStyle::from_theme(
                                &tp,
                                None,
                                Some(palette::mix_color(
                                    tp.surface_2,
                                    tp.semantic_warn,
                                    0.12,
                                    232,
                                )),
                                Some(tp.semantic_warn),
                                Some(tp.semantic_warn),
                                false,
                                None,
                            );
                            soul_gfx::paint_sdf_surface_into_slot(
                                ui.painter(),
                                sb_slot,
                                sb_inner.response.rect,
                                &sb_st,
                            );
                            ui.add_space(6.0);
                        }

                        // v3.2.0 流式期活跃 PTC 检查点实时进度条
                        render_active_ptc_progress_strip(
                            ui,
                            &state.tool_group_ui,
                            state.streaming,
                            elapsed,
                        );

                        if !state.messages.is_empty()
                            && state.auto_scroll_bottom
                            && !state.user_scrolled_up
                        {
                            ui.scroll_to_cursor(Some(Align::BOTTOM));
                            state.auto_scroll_bottom = false;
                        }
                    },
                );
            });
        });

    let mut anchor_shift = 0.0_f32;
    for (item_index, measured_height) in flow_measurements {
        let delta = flow_layout.heights.set(item_index, measured_height);
        if item_index < flow_anchor_index {
            anchor_shift += delta;
        }
    }
    if let Some(restore_y) = state.pending_scroll_restore.take() {
        if !state.messages.is_empty() && restore_y > 0.0 {
            scroll_out.state.offset.y = restore_y;
            scroll_out.state.store(ui.ctx(), scroll_out.id);
            state.user_scrolled_up = true;
            state.auto_scroll_bottom = false;
        }
    }
    if state.user_scrolled_up && anchor_shift.abs() >= 0.05 {
        scroll_out.state.offset.y = (scroll_out.state.offset.y + anchor_shift).max(0.0);
        scroll_out.state.store(ui.ctx(), scroll_out.id);
    }
    if needs_layout_resync {
        flow_layout.invalidate();
    }
    state.message_layout = flow_layout;

    // 智能粘底检测（Sticky Auto-Scroll）：
    // - 用户主动向上滚动（滚轮上滑或拖动滚动条使 offset 减小）立即解除粘底，绝不跟用户抢滚动条；
    // - 流式输出导致 content_size 瞬时增高、或刚切换会话/点击回到底部的宽限帧内，不误判脱底；
    // - 用户滚回底部 36px 容差内时自动恢复粘底。
    let max_scroll_y = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
    let cur_offset_y = scroll_out.state.offset.y;
    let dist_from_bottom = (max_scroll_y - cur_offset_y).max(0.0);
    let content_grew = (scroll_out.content_size.y - state.last_scroll_content_h) > 6.0;
    let user_wheel_up = ui.ctx().input(|i| {
        let hovered_scroll = i
            .pointer
            .hover_pos()
            .is_some_and(|p| scroll_out.inner_rect.contains(p));
        hovered_scroll && i.raw_scroll_delta.y > 0.5
    });
    let offset_moved_up = cur_offset_y < state.last_scroll_offset_y - 2.0;

    if state.messages.is_empty() || max_scroll_y <= 24.0 {
        state.user_scrolled_up = false;
        state.has_unread_progress = false;
        state.scroll_lock_grace_frames = 0;
    } else if user_wheel_up || (offset_moved_up && dist_from_bottom > 28.0) {
        state.user_scrolled_up = true;
        state.auto_scroll_bottom = false;
        state.scroll_lock_grace_frames = 0;
    } else if state.scroll_lock_grace_frames > 0 {
        state.scroll_lock_grace_frames = state.scroll_lock_grace_frames.saturating_sub(1);
        state.user_scrolled_up = false;
        state.has_unread_progress = false;
        if dist_from_bottom > 4.0 {
            state.auto_scroll_bottom = true;
        }
    } else if dist_from_bottom <= 36.0 {
        state.user_scrolled_up = false;
        state.has_unread_progress = false;
    } else if !content_grew && !state.auto_scroll_bottom && dist_from_bottom > 48.0 {
        state.user_scrolled_up = true;
    }
    state.last_scroll_offset_y = cur_offset_y;
    state.last_scroll_content_h = scroll_out.content_size.y;

    if should_show_scroll_to_bottom_pill(
        !state.messages.is_empty(),
        state.user_scrolled_up,
        max_scroll_y,
    ) {
        let has_new = state.streaming || state.has_unread_progress;
        let pill_lbl = if has_new { "有新进展" } else { "回到底部" };
        let pill_w = 104.0_f32;
        let btn_pos = pos2(
            (scroll_out.inner_rect.center().x - pill_w * 0.5)
                .max(scroll_out.inner_rect.left() + 8.0),
            scroll_out.inner_rect.bottom() - 36.0,
        );
        egui::Area::new(Id::new("workspace_scroll_to_bottom_pill"))
            .order(Order::Foreground)
            .fixed_pos(btn_pos)
            .show(ui.ctx(), |ui| {
                let (b_rect, b_resp) = ui.allocate_exact_size(vec2(pill_w, 28.0), Sense::click());
                if b_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if ui.is_rect_visible(b_rect) {
                    let fill = if b_resp.hovered() {
                        palette::mix_color(tp.bg_glass_strong, tp.accent_primary, 0.22, 245)
                    } else if has_new {
                        palette::mix_color(tp.bg_glass_strong, tp.accent_primary, 0.14, 242)
                    } else {
                        palette::with_alpha(tp.bg_glass_strong, 238)
                    };
                    ui.painter()
                        .rect_filled(b_rect, CornerRadius::same(14), fill);
                    ui.painter().rect_stroke(
                        b_rect,
                        CornerRadius::same(14),
                        Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 185)),
                        StrokeKind::Inside,
                    );
                    // 纯矢量向下箭头（零豆腐块）
                    let ax = b_rect.left() + 18.0;
                    let ay = b_rect.center().y;
                    ui.painter().line_segment(
                        [pos2(ax, ay - 4.5), pos2(ax, ay + 3.5)],
                        Stroke::new(1.4_f32, tp.accent_primary),
                    );
                    ui.painter().add(Shape::line(
                        vec![
                            pos2(ax - 3.2, ay + 0.8),
                            pos2(ax, ay + 4.2),
                            pos2(ax + 3.2, ay + 0.8),
                        ],
                        Stroke::new(1.4_f32, tp.accent_primary),
                    ));
                    ui.painter().text(
                        pos2(b_rect.left() + 30.0, ay),
                        Align2::LEFT_CENTER,
                        pill_lbl,
                        FontId::proportional(type_scale::CAPTION),
                        tp.text_primary,
                    );
                }
                if b_resp.clicked() {
                    state.user_scrolled_up = false;
                    state.has_unread_progress = false;
                    state.auto_scroll_bottom = true;
                    state.scroll_lock_grace_frames = 3;
                }
            });
    }

    ui.add_space(4.0);

    // 4. Live Focus 悬浮胶囊（居中置于输入舱上方，同步记录实测高度供下一帧动态扣减）
    if state.focus_capsule.has_visible_content(state.streaming) {
        let focus_resp = ui.horizontal(|ui| {
            let cap_est = center_w.min(540.0);
            let pad = ((center_w - cap_est) * 0.5).max(8.0);
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_max_width(cap_est);
                render_focus_capsule(
                    ui,
                    &mut state.focus_capsule,
                    state.streaming,
                    state.current_step,
                    state.active_max_steps,
                    elapsed,
                );
            });
        });
        state.last_focus_height = focus_resp.response.rect.height().clamp(34.0, 260.0);
        #[cfg(test)]
        {
            state.last_focus_rect = Some(focus_resp.response.rect);
        }
        ui.add_space(5.0);
    } else {
        state.last_focus_height = 0.0;
        #[cfg(test)]
        {
            state.last_focus_rect = None;
        }
    }

    // 5. 超级输入舱（严格与正文居中对齐，记录真实渲染高度供下一帧消息区动态扣减）
    let model_lbl = state
        .selected_model
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("选择模型")
        .to_string();
    let model_supports_vision = state.current_model_supports_vision();
    let mut composer_actions = Vec::new();
    let is_brand_new_session =
        state.viewing_archived_session.is_none() && state.messages.is_empty();
    let sid_for_workspace = state.selected_session_id.clone();
    let need_workspace_choice = state.needs_workspace_choice();
    let preset_short_lbl = state.preset_short_label();
    state.left_rail_ui.ensure_workspaces_loaded();
    let current_workspace = sid_for_workspace
        .as_deref()
        .and_then(|sid| {
            state
                .left_rail_ui
                .session_workspace
                .get(sid)
                .filter(|id| id.as_str() != left_rail::TEMP_WORKSPACE_SENTINEL)
                .cloned()
        })
        .or_else(|| {
            state
                .left_rail_ui
                .draft_workspace_choice
                .as_ref()
                .and_then(Clone::clone)
        });
    let temp_chosen = sid_for_workspace
        .as_deref()
        .map(|sid| {
            (state.left_rail_ui.temp_confirmed_sessions.contains(sid)
                || state
                    .left_rail_ui
                    .session_workspace
                    .get(sid)
                    .is_some_and(|id| id == left_rail::TEMP_WORKSPACE_SENTINEL))
                && current_workspace.is_none()
        })
        .unwrap_or(matches!(
            state.left_rail_ui.draft_workspace_choice,
            Some(None)
        ));
    let workspace_options: Vec<(String, String)> = state
        .left_rail_ui
        .workspaces
        .iter()
        .map(|w| (w.id.clone(), w.name.clone()))
        .collect();
    let selected_ws_label = current_workspace
        .as_ref()
        .and_then(|id| {
            workspace_options
                .iter()
                .find(|(wid, _)| wid == id)
                .map(|(_, name)| name.as_str())
        })
        .or(if temp_chosen { Some("临时会话") } else { None })
        .unwrap_or("选择工作区");
    let ws_slot = ComposerWorkspaceSlot {
        show_picker: state.viewing_archived_session.is_none(),
        selected_label: selected_ws_label,
        current_workspace_id: current_workspace.as_deref(),
        temp_chosen,
        need_choice: need_workspace_choice,
        options: &workspace_options,
    };
    let comp_resp = ui.horizontal(|ui| {
        ui.add_space(side_pad);
        ui.allocate_ui_with_layout(
            vec2(content_col_w, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                if let Some(notice) = state.retry_notice.clone() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(mono_meta(&notice, 12.0, tp.semantic_warn));
                        if crate::ui_kit::micro_pill_button(ui, "一键重试", tp.accent_primary, true).clicked() {
                            state.retry_last_draft(api);
                        }
                        if crate::ui_kit::micro_pill_button(ui, "知道了", tp.text_muted, false).clicked() {
                            state.retry_notice = None;
                        }
                    });
                    ui.add_space(4.0);
                }
                let target_label = state.sending_target_label();
                let disconnected_reason = if health.is_some_and(|h| !h.ok) {
                    Some("Core 当前离线，请检查本地服务".to_string())
                } else if let Some(err) = state.models_error.as_deref() {
                    Some(format!("未能读取本地模型列表 · {err}"))
                } else if let Some(err) = state.sessions_error.as_deref() {
                    Some(format!("未能读取会话列表 · {err}"))
                } else {
                    None
                };
                let mut used_tide_breathing_bar = false;
                if active_theme() == ThemeId::TideLetterR2
                    && state.viewing_archived_session.is_none()
                {
                    if let Some(v) = effective_vitals.filter(|v| v.ok && v.window_tokens > 0) {
                        let ws = v.working_set.as_ref();
                        let cache_hit_pct = ws
                            .and_then(|w| w.cache_shield.hit_ratio)
                            .or(v.cache_hit_ratio)
                            .map(|r| (r as f32 * 100.0).clamp(0.0, 100.0))
                            .unwrap_or(0.0);
                        let saved_tokens = ws.map(|w| w.pointers.saved_tokens).unwrap_or(0);
                        let saved_lbl = if saved_tokens > 0 {
                            format!("{:.1}K", saved_tokens as f64 / 1000.0)
                        } else {
                            "0".to_string()
                        };
                        let lung_pct = ((v.usage_ratio as f32) * 100.0).clamp(0.0, 100.0);
                        if crate::tide_r2::render_chat_breathing_bar(
                            ui,
                            cache_hit_pct,
                            &saved_lbl,
                            lung_pct,
                        ) && !state.huanqi_busy
                        {
                            if let Some(sid) = state.selected_session_id.clone() {
                                state.huanqi_busy = true;
                                api.trigger_context_huanqi(sid, true);
                            }
                        }
                        ui.add_space(4.0);
                        used_tide_breathing_bar = true;
                    }
                }
                let composer_vitals = if used_tide_breathing_bar {
                    None
                } else {
                    effective_vitals
                };
                // Wave 9：输入框意图预测 (Beta) 空闲防抖推进（(session_id, frame_count) 缓存去重）
                let predict_eligible = state.composer_ui.intent_predict_enabled
                    && !state.streaming
                    && state.viewing_archived_session.is_none()
                    && state.input_text.is_empty()
                    && !ComposerUiState::is_slash_or_mention_open(&state.input_text)
                    && disconnected_reason.is_none();
                let predict_sid = state.selected_session_id.as_deref().unwrap_or("");
                let predict_frames = state.messages.len();
                let (fire_predict_req, wait_ms) = state.composer_ui.tick_intent_prediction(
                    std::time::Instant::now(),
                    predict_eligible,
                    predict_sid,
                    predict_frames,
                );
                if let Some(req_id) = fire_predict_req {
                    let ws_hint = current_workspace
                        .as_ref()
                        .and_then(|wid| {
                            state
                                .left_rail_ui
                                .workspaces
                                .iter()
                                .find(|w| w.id == *wid)
                                .and_then(|w| w.path.clone())
                        })
                        .unwrap_or_default();
                    api.predict_composer_intent(
                        req_id,
                        predict_sid.to_string(),
                        ws_hint,
                        state.composer_ui.intent_predict_provider.clone(),
                        state.composer_ui.intent_predict_model.clone(),
                    );
                } else if let Some(ms) = wait_ms {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(ms));
                }

                composer_actions = render_composer(
                    ui,
                    &mut state.input_text,
                    &state.pending_images,
                    &mut state.composer_ui,
                    sid_for_workspace
                        .as_ref()
                        .and_then(|sid| state.turn_queues.get(sid))
                        .map(Vec::as_slice)
                        .unwrap_or_default(),
                    state.streaming,
                    state.steer_busy,
                    state.abort_busy,
                    state.compact_busy,
                    state.viewing_archived_session.is_some(),
                    &model_lbl,
                    model_supports_vision,
                    &preset_short_lbl,
                    state.active_preset_readonly,
                    Some(&ws_slot),
                    is_brand_new_session,
                    composer_vitals,
                    state.huanqi_busy,
                    state.step_budget,
                    &target_label,
                    disconnected_reason.as_deref(),
                    elapsed,
                );
            },
        );
    });
    let measured_comp_h = comp_resp.response.rect.height();
    state.last_composer_rect = Some(comp_resp.response.rect);
    if measured_comp_h >= 60.0 {
        state.last_composer_height = measured_comp_h.clamp(84.0, 320.0);
    }

    for ca in composer_actions {
        match ca {
            ComposerAction::SendNow(msg) => {
                if need_workspace_choice {
                    if state.input_text.trim().is_empty() {
                        state.input_text = msg;
                    }
                    state.pending_companion_toast = Some((
                        "请先选择一个工作区（或临时会话）后再开始对话".to_string(),
                        false,
                    ));
                } else {
                    state.submit_turn(api, msg, true);
                }
            }
            ComposerAction::QueueMessage(msg) => {
                if let Some(sid) = state.selected_session_id.clone() {
                    let images = state.take_draft_images();
                    state.add_turn_to_queue(sid, msg, images);
                    state.pending_companion_toast =
                        Some(("已在本会话排队，当前回合结束后接续。".into(), true));
                } else {
                    state.input_text = msg;
                    state.pending_companion_toast =
                        Some(("没有可排队的会话，已保留草稿。".into(), false));
                }
            }
            ComposerAction::SteerNow(msg) => state.send_steer(api, msg),
            ComposerAction::RetrySteer => {
                if let Some((target, draft)) = state.composer_ui.steering_state.take_retry_payload()
                {
                    if let Some(prev_sid) = state.pending_steer_session_id.clone() {
                        state.steer_busy = true;
                        state.composer_ui.steering_state.mark_pending(
                            target,
                            draft.clone(),
                            project_index::now_iso_compact(),
                        );
                        api.steer_turn(prev_sid, draft);
                    } else {
                        state.send_steer(api, draft);
                    }
                }
            }
            ComposerAction::RestoreFailedSteerToInput => {
                state.pending_steer_session_id = None;
                if let Some((_target, draft)) = state.composer_ui.steering_state.take_retry_payload()
                {
                    if !state.input_text.is_empty() && !draft.is_empty() {
                        state.input_text.push('\n');
                    }
                    state.input_text.push_str(&draft);
                    state.save_active_draft_to_index();
                }
            }
            ComposerAction::DismissSteeringStatus => {
                state.pending_steer_session_id = None;
                state.composer_ui.steering_state = composer::SteeringState::Idle;
            }
            ComposerAction::RefreshCatalogues => {
                if !state.models_loading {
                    state.models_loading = true;
                    api.fetch_models();
                }
                if !state.sessions_loading {
                    state.sessions_loading = true;
                    if state.show_archived {
                        api.fetch_archived_sessions();
                    } else {
                        api.fetch_sessions();
                    }
                }
            }
            ComposerAction::OpenConnectModel => {
                api.fetch_models();
                api.fetch_sessions();
                state.pending_cross_nav = Some(WorkspaceCrossNav::OpenSettings(
                    state.selected_provider.clone(),
                    "请检查模型供应商连接配置与本地 Core 服务状态（输入草稿已保留）".to_string(),
                ));
            }
            ComposerAction::AbortTurn => {
                if let Some(sid) = state
                    .streaming_session_id
                    .clone()
                    .or_else(|| state.selected_session_id.clone())
                {
                    state.abort_busy = true;
                    api.abort_turn(sid, Some("user_stop".to_string()));
                }
            }
            ComposerAction::ExecuteSlash(cmd) => state.execute_slash_command(api, &cmd),
            ComposerAction::TriggerPasteImage => {
                if state.current_model_supports_vision() == Some(false) {
                    state.composer_ui.vision_gate_warning = Some(format!(
                        "当前模型「{model_lbl}」尚未开启多模态图片识别，请先在模型设置中打开图片识别开关。"
                    ));
                } else {
                    state.request_clipboard_image_async(ui.ctx(), false);
                }
            }
            ComposerAction::OpenVisionModelSettings => {
                state.pending_cross_nav = Some(WorkspaceCrossNav::OpenSettings(
                    state.selected_provider.clone(),
                    format!("请为当前模型「{model_lbl}」展开「配置」并打开多模态图片识别开关"),
                ));
            }
            ComposerAction::TriggerHuanqi => {
                if let Some(sid) = state.selected_session_id.clone() {
                    state.huanqi_busy = true;
                    api.trigger_context_huanqi(sid, true);
                }
            }
            ComposerAction::RemovePendingImage(idx) => state.remove_pending_image(idx),
            ComposerAction::OpenPendingImage(idx) => {
                if !state.zen_mode {
                    state.inspector.open_media_index(idx);
                    state.compact_inspector = state.compact_layout;
                } else {
                    state.preview_lightbox = Some(ImageLightbox::Pending(idx));
                }
            }
            ComposerAction::ToggleModelPicker => {
                state.model_picker_open = !state.model_picker_open;
                if state.model_picker_open && state.selectable_models.is_none() {
                    state.models_loading = true;
                    api.fetch_models();
                }
            }
            ComposerAction::TogglePresetPicker => {
                state.preset_picker_open = !state.preset_picker_open;
                if state.preset_picker_open && !state.presets_loaded && !state.presets_loading {
                    state.presets_loading = true;
                    api.fetch_harness_presets();
                }
            }
            ComposerAction::PickWorkspace(choice) => {
                match choice {
                    Some(workspace_id) => {
                        if let Some(sid) = sid_for_workspace.as_deref() {
                            state
                                .left_rail_ui
                                .session_workspace
                                .insert(sid.to_string(), workspace_id.clone());
                            state.left_rail_ui.temp_confirmed_sessions.remove(sid);
                        } else {
                            state.left_rail_ui.draft_workspace_choice =
                                Some(Some(workspace_id.clone()));
                        }
                        state.left_rail_ui.active_workspace_id = Some(workspace_id);
                        state.left_rail_ui.active_temp_workspace = false;
                    }
                    None => {
                        if let Some(sid) = sid_for_workspace.as_deref() {
                            state.left_rail_ui.session_workspace.insert(
                                sid.to_string(),
                                left_rail::TEMP_WORKSPACE_SENTINEL.to_string(),
                            );
                            state
                                .left_rail_ui
                                .temp_confirmed_sessions
                                .insert(sid.to_string());
                        } else {
                            state.left_rail_ui.draft_workspace_choice = Some(None);
                        }
                        state.left_rail_ui.active_workspace_id = None;
                        state.left_rail_ui.active_temp_workspace = true;
                    }
                }
                state.left_rail_ui.save_workspaces();
            }
            ComposerAction::TriggerAddWorkspace => {
                state.left_rail_ui.trigger_folder_picker();
            }
            ComposerAction::CycleStepBudget => {
                state.step_budget = state.step_budget.next();
            }
            ComposerAction::TriggerCompact => {
                if let Some(sid) = state.selected_session_id.clone() {
                    state.compact_busy = true;
                    api.trigger_harness_compact(sid);
                }
            }
            ComposerAction::OpenPromptPreview => {
                state.prompt_modal_open = true;
                state.prompt_loading = true;
                api.fetch_prompt_preview(state.selected_session_id.clone());
            }
            ComposerAction::EditQueued(idx) => {
                if let Some(queue) = sid_for_workspace
                    .as_ref()
                    .and_then(|sid| state.turn_queues.get_mut(sid))
                {
                    if idx < queue.len() {
                        let item = queue.remove(idx);
                        if !state.input_text.trim().is_empty() && !item.text.trim().is_empty() {
                            state.input_text.push('\n');
                        }
                        state.input_text.push_str(&item.text);
                        state.pending_images.extend(item.images);
                        state.save_active_draft_to_index();
                        state.pending_companion_toast =
                            Some(("已将待发消息放回输入框供修改".to_string(), true));
                    }
                }
            }
            ComposerAction::RemoveQueued(idx) => {
                if let Some(queue) = sid_for_workspace
                    .as_ref()
                    .and_then(|sid| state.turn_queues.get_mut(sid))
                {
                    if idx < queue.len() {
                        queue.remove(idx);
                    }
                }
            }
            ComposerAction::ClearQueue => {
                if let Some(sid) = sid_for_workspace.as_ref() {
                    state.turn_queues.remove(sid);
                }
            }
            ComposerAction::DroppedImageBytes { media_type, bytes } => {
                state.ingest_dropped_image(ui.ctx(), media_type, bytes);
            }
            ComposerAction::ShowNotice { text, ok } => {
                state.pending_companion_toast = Some((text, ok));
            }
            ComposerAction::TriggerPromptEnhance => {
                if let Some(req_id) = state.composer_ui.begin_prompt_enhance(&state.input_text) {
                    let sid = state.selected_session_id.clone().unwrap_or_default();
                    let ws_hint = current_workspace
                        .as_ref()
                        .and_then(|wid| {
                            state
                                .left_rail_ui
                                .workspaces
                                .iter()
                                .find(|w| w.id == *wid)
                                .and_then(|w| w.path.clone())
                        })
                        .unwrap_or_default();
                    api.enhance_composer_prompt(
                        req_id,
                        state.input_text.clone(),
                        sid,
                        ws_hint,
                        state.composer_ui.prompt_enhance_provider.clone(),
                        state.composer_ui.prompt_enhance_model.clone(),
                    );
                }
            }
            ComposerAction::RevertPromptEnhance => {
                if state.composer_ui.revert_enhanced_draft(&mut state.input_text) {
                    state.save_active_draft_to_index();
                    state.pending_companion_toast =
                        Some(("已撤回并恢复增强前原稿".to_string(), true));
                }
            }
        }
    }

    speak_req
}

#[cfg(test)]
mod ghost_session_tests {
    use super::*;
    use crate::models::SessionsListResponse;

    #[test]
    fn delete_session_cleans_workspace_binding_and_handles_404_idempotently() {
        let mut st = ChatPanelState::default();
        let sid = "s_ghost_12345".to_string();
        st.sessions.push(SessionMeta {
            id: sid.clone(),
            title: Some("新对话".to_string()),
            ..Default::default()
        });
        st.selected_session_id = Some(sid.clone());
        st.selected_session_title = Some("新对话".to_string());
        st.left_rail_ui
            .session_workspace
            .insert(sid.clone(), "ws_test".to_string());
        st.project_index.resume.last_session_id = Some(sid.clone());

        // 模拟后端返回 404（会话已不存在）
        let notice = st.apply_ext_event(&ApiExtEvent::SessionDeleted {
            session_id: sid.clone(),
            result: Err("HTTP 404: 会话不存在".to_string()),
        });
        assert!(notice.as_ref().is_some_and(|(_, ok)| *ok));
        assert!(st.sessions.is_empty());
        assert!(st.selected_session_id.is_none());
        assert!(!st.left_rail_ui.session_workspace.contains_key(&sid));
        assert!(st.project_index.resume.last_session_id.is_none());
    }

    #[test]
    fn refresh_sessions_clears_stale_selected_session_id() {
        let mut st = ChatPanelState::default();
        st.selected_session_id = Some("s_deleted_earlier".to_string());
        st.selected_session_title = Some("已删除会话".to_string());
        st.project_index.resume.last_session_id = Some("s_deleted_earlier".to_string());

        let _ = st.apply_ext_event(&ApiExtEvent::Sessions(Ok(SessionsListResponse {
            sessions: vec![SessionMeta {
                id: "s_other_alive".to_string(),
                title: Some("存活会话".to_string()),
                ..Default::default()
            }],
            error: None,
            ..Default::default()
        })));

        assert!(st.selected_session_id.is_none());
        assert!(st.selected_session_title.is_none());
        assert!(st.project_index.resume.last_session_id.is_none());
    }
}


