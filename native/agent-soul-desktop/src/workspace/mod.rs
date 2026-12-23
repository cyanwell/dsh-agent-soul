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
use std::sync::atomic::{AtomicUsize, Ordering};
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

fn request_chat_image_decode_if_room_fields(
    ctx: &egui::Context,
    hash: u64,
    b64: &str,
    failed: &HashSet<u64>,
    decoding: &mut HashSet<u64>,
    inflight_count: &Arc<AtomicUsize>,
    result_tx: &mpsc::Sender<DecodedImageJobResult>,
    generation: u64,
) {
    if failed.contains(&hash) || decoding.contains(&hash) {
        return;
    }
    let cur_inflight = inflight_count.load(Ordering::SeqCst);
    if cur_inflight >= MAX_INFLIGHT_IMG_DECODES || decoding.len() >= MAX_INFLIGHT_IMG_DECODES {
        ctx.request_repaint_after(Duration::from_millis(60));
        return;
    }
    decoding.insert(hash);
    inflight_count.fetch_add(1, Ordering::SeqCst);
    let inflight = Arc::clone(inflight_count);
    let tx = result_tx.clone();
    let raw_b64 = b64.trim().to_string();
    let repaint_ctx = ctx.clone();
    let spawn_result = std::thread::Builder::new()
        .name("agentsoul-img-decode".to_string())
        .spawn(move || {
            let _guard = InflightDecodeGuard(inflight);
            let decoded = decode_chat_image_base64_safe(&raw_b64);
            let result = match decoded {
                Some((color_image, size)) => DecodedImageJobResult {
                    hash,
                    generation,
                    color_image: Some(color_image),
                    size,
                },
                None => DecodedImageJobResult {
                    hash,
                    generation,
                    color_image: None,
                    size: [0, 0],
                },
            };
            if let Err(error) = tx.send(result) {
                eprintln!("聊天图片解码结果未能交付给 UI: {error}");
            }
            repaint_ctx.request_repaint();
        });
    if let Err(error) = spawn_result {
        inflight_count.fetch_sub(1, Ordering::SeqCst);
        decoding.remove(&hash);
        eprintln!("启动聊天图片解码线程失败: {error}");
        ctx.request_repaint_after(Duration::from_millis(240));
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
    message_count: usize,
    items: Vec<VirtualFlowItem>,
    heights: FenwickHeightIndex,
}

impl MessageFlowLayout {
    fn sync(
        &mut self,
        messages: &[ChatEntry],
        durations: &HashMap<String, u64>,
        session_id: Option<&str>,
        tail_limit: usize,
        width: f32,
        theme: ThemeId,
    ) {
        let width_bits = width.to_bits();
        let reset = self.session_id.as_deref() != session_id
            || self.tail_limit != tail_limit
            || self.width_bits != width_bits
            || self.theme != Some(theme)
            || messages.len() < self.message_count;
        if reset {
            self.session_id = session_id.map(str::to_owned);
            self.tail_limit = tail_limit;
            self.width_bits = width_bits;
            self.theme = Some(theme);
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
            session_filter: String::new(),
            session_sort: SessionSortMode::ByTime,
            selected_session_id: None,
            selected_session_title: None,
            frames_loading: false,
            frames_error: None,
            frames_tail_limit: 300,
            frames_truncated: false,
            messages: Vec::new(),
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
            self.messages = cached.messages;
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
            self.messages.clear();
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
                repaint_ctx.request_repaint();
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
                        self.sessions = list.sessions.clone();
                        self.sessions_error = list.error.clone();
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
                            }
                        }
                    }
                    Err(e) => {
                        self.sessions_error = Some(e.clone());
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
                        self.messages.clear();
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

            ApiExtEvent::SessionDeleted { session_id, result } => match result {
                Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(true) => {
                    self.sessions.retain(|s| s.id != *session_id);
                    self.archived_sessions.retain(|s| s.id != *session_id);
                    self.session_streams.remove(session_id);
                    self.turn_queues.remove(session_id);
                    if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                        self.selected_session_id = None;
                        self.selected_session_title = None;
                        self.messages.clear();
                        self.tool_trace.clear();
                        self.clear_session_image_cache();
                    }
                    if self
                        .viewing_archived_session
                        .as_ref()
                        .is_some_and(|m| m.id == *session_id)
                    {
                        self.viewing_archived_session = None;
                    }
                    Some((
                        format!("已彻底删除会话 {}", short_session_id(session_id)),
                        true,
                    ))
                }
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
            },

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
                            self.messages.clear();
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
                            self.messages = entries;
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
                        self.messages.push(ChatEntry::SystemNotice {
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
            } => {
                tool_ui.record_tool_meta(
                    call_id.as_deref(),
                    *duration_ms,
                    *truncated,
                    *full_length,
                    output_ref.as_deref(),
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
                self.messages.push(ChatEntry::ToolCall {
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
            } => {
                self.tool_group_ui.record_tool_meta(
                    call_id.as_deref(),
                    *duration_ms,
                    *truncated,
                    *full_length,
                    output_ref.as_deref(),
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
                    self.messages.push(ChatEntry::ToolCall {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                self.messages.push(ChatEntry::HmmPush {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                self.messages.push(ChatEntry::SystemNotice {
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
                    self.messages.push(ChatEntry::SystemNotice {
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
            self.messages.push(ChatEntry::User {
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

        self.messages.push(ChatEntry::User {
            text: text.clone(),
            time: None,
            is_steer: false,
            images: sent_images,
        });
        self.messages.push(ChatEntry::Assistant {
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
                state.messages.clear();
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

/// 4.5.1 顶栏去冗余判定：普通单聊返回 false（0px 彻底收起），仅多组项目轮次/三稿评选/归档只读浮现 30px 无盒细带。
#[inline]
fn should_show_context_header(state: &ChatPanelState) -> bool {
    state.active_round_id.is_some()
        || state.review_mode_active
        || state.viewing_archived_session.is_some()
}

/// 4.5.1 中栏顶角 30x30px 极轻幽灵图标钮（单聊 0px 顶栏态下的左栏展开与右翼开关入口，零额外垂直占高）。
fn paint_center_corner_toggles(
    ui: &mut Ui,
    state: &mut ChatPanelState,
    center_bounds: Rect,
) {
    if state.narrow_band_active || center_bounds.width() < 260.0 {
        return;
    }
    let tp = active_palette();
    let hov_bg = if tp.is_light {
        palette::with_alpha(tp.text_primary, 18)
    } else {
        Color32::from_rgba_unmultiplied(119, 177, 245, 28)
    };

    // 1) 左上角：当左栏折叠（或专注态收起）时浮现 30x30 幽灵「展开会话栏」图标
    let left_collapsed = state.zen_mode
        || !state.left_rail_open
        || (state.compact_layout && state.compact_inspector);
    if left_collapsed {
        let l_rect = Rect::from_min_size(center_bounds.left_top() + vec2(4.0, 6.0), vec2(30.0, 30.0));
        let l_resp = ui.interact(l_rect, Id::new("ws_corner_expand_left"), Sense::click());
        if l_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if ui.is_rect_visible(l_rect) {
            if l_resp.hovered() {
                ui.painter()
                    .rect_filled(l_rect, CornerRadius::same(8), hov_bg);
            }
            let ic = if l_resp.hovered() {
                tp.text_primary
            } else {
                tp.text_muted
            };
            let c = l_rect.center();
            ui.painter().line_segment(
                [pos2(c.x - 5.5, c.y - 5.5), pos2(c.x - 5.5, c.y + 5.5)],
                Stroke::new(1.3_f32, ic),
            );
            ui.painter().add(Shape::line(
                vec![
                    pos2(c.x + 1.5, c.y - 4.0),
                    pos2(c.x + 5.5, c.y),
                    pos2(c.x + 1.5, c.y + 4.0),
                ],
                Stroke::new(1.35_f32, ic),
            ));
            ui.painter().line_segment(
                [pos2(c.x - 2.0, c.y), pos2(c.x + 5.0, c.y)],
                Stroke::new(1.3_f32, ic),
            );
        }
        if l_resp.on_hover_text("展开左侧会话栏").clicked() {
            if state.zen_mode {
                state.set_ion_window_mode(IonWindowMode::Together);
            } else {
                state.toggle_left_rail();
            }
        }
    }

    // 2) 右上角：30x30 幽灵「右翼面板」开关图标（多稿就绪或展开时点亮微点）
    let r_rect = Rect::from_min_size(
        pos2(center_bounds.right() - 34.0, center_bounds.top() + 6.0),
        vec2(30.0, 30.0),
    );
    let r_resp = ui.interact(r_rect, Id::new("ws_corner_toggle_right"), Sense::click());
    if r_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let insp_open = state.inspector_is_visible();
    let has_ready_drafts = state.active_round_ready_count() >= 2;
    if ui.is_rect_visible(r_rect) {
        if r_resp.hovered() || insp_open {
            ui.painter()
                .rect_filled(r_rect, CornerRadius::same(8), hov_bg);
        }
        let ic = if insp_open {
            tp.accent_primary
        } else if r_resp.hovered() {
            tp.text_primary
        } else {
            tp.text_muted
        };
        let c = r_rect.center();
        let frame_r = Rect::from_center_size(c, vec2(14.0, 12.0));
        ui.painter().rect_stroke(
            frame_r,
            CornerRadius::same(2),
            Stroke::new(1.25_f32, ic),
            StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [
                pos2(frame_r.right() - 4.5, frame_r.top() + 1.0),
                pos2(frame_r.right() - 4.5, frame_r.bottom() - 1.0),
            ],
            Stroke::new(1.2_f32, ic),
        );
        if has_ready_drafts && !insp_open {
            ui.painter().circle_filled(
                pos2(r_rect.right() - 6.0, r_rect.top() + 6.0),
                2.6,
                tp.accent_primary,
            );
        }
    }
    if r_resp
        .on_hover_text(if insp_open {
            "收起右翼检查器 (Ctrl+\\)"
        } else {
            "展开右翼检查器 / 三稿评选 (Ctrl+\\)"
        })
        .clicked()
    {
        state.toggle_inspector();
    }
}

fn header_ghost_link(ui: &mut Ui, label: &str, color: Color32, bold: bool) -> egui::Response {
    let font = if bold {
        FontId::new(
            crate::theme::scaled_px(type_scale::CAPTION),
            crate::theme::font_family_bold(),
        )
    } else {
        FontId::proportional(crate::theme::scaled_px(type_scale::CAPTION))
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, color);
    let w = (galley.size().x + 12.0).ceil();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 24.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), palette::with_alpha(color, 26));
        }
        ui.painter().galley(
            pos2(rect.left() + 6.0, rect.center().y - galley.size().y * 0.5 - 0.5),
            galley,
            color,
        );
    }
    resp
}

/// 4.5.1 按需 30px 无盒上下文细带（普通单聊彻底收起为 0px；仅多组项目/三稿评选/归档态呈现，零胶囊套娃）。
fn render_chat_workspace_header(
    ui: &mut Ui,
    _api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    if !should_show_context_header(state) {
        state.last_chat_header_rect = None;
        return;
    }

    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );

    let hdr_inner = Frame::NONE
        .inner_margin(Margin {
            left: 10,
            right: 40,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.set_min_height(24.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // 双标 1：正在看（无盒纯字，点击定位三稿评选）
                let viewing_lbl = format!("正在看：{}", state.viewing_draft_label());
                if header_ghost_link(ui, &viewing_lbl, tp.accent_secondary, false)
                    .on_hover_text("当前正在查看的稿件版本，点击打开三稿评选")
                    .clicked()
                {
                    state.inspector.open_draft_review(
                        state.active_project_id.clone(),
                        state.active_round_id.clone(),
                        state.viewing_group_id.clone(),
                        state.viewing_version,
                    );
                    state.enter_focus_for_review();
                    state.narrow_page = NarrowWorkspacePage::Artifacts;
                }

                ui.label(mono_meta("·", type_scale::CAPTION, tp.text_muted));

                // 双标 2：发往（主色纯字，点击切换目标组，绝不发错组）
                let target_lbl = format!("发往：{}", state.sending_target_label());
                if header_ghost_link(ui, &target_lbl, tp.accent_primary, true)
                    .on_hover_text("当前消息与补充要求将发往该目标组，点击切换甲/乙/丙")
                    .clicked()
                {
                    state.cycle_target_group();
                }

                if state.streaming {
                    let st_lbl = if state.active_unlimited {
                        format!("· 第 {} 步", state.current_step)
                    } else if state.current_step > 0 {
                        format!("· 第 {}/{} 步", state.current_step, state.active_max_steps)
                    } else {
                        "· 生成中".to_string()
                    };
                    ui.label(mono_meta(&st_lbl, type_scale::CAPTION, tp.semantic_ok));
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let ready_cnt = state.active_round_ready_count();
                    if state.review_mode_active {
                        if header_ghost_link(ui, "退出评选", tp.text_secondary, false).clicked() {
                            state.exit_review_focus();
                            state.inspector.open = false;
                        }
                    } else if ready_cnt >= 2 {
                        if action_pill_button(
                            ui,
                            Some(IconKind::Layers),
                            "看三稿",
                            tp.accent_primary,
                            true,
                            elapsed,
                        )
                        .on_hover_text("展开三稿等权并排初筛与固定基准对照")
                        .clicked()
                        {
                            state.inspector.open_draft_review(
                                state.active_project_id.clone(),
                                state.active_round_id.clone(),
                                state.viewing_group_id.clone(),
                                state.viewing_version,
                            );
                            state.enter_focus_for_review();
                            state.narrow_page = NarrowWorkspacePage::Artifacts;
                        }
                    }
                });
            });
        });

    let hrect = hdr_inner.response.rect;
    state.last_chat_header_rect = Some(hrect);
    ui.painter().line_segment(
        [
            pos2(hrect.left() + 6.0, hrect.bottom()),
            pos2(hrect.right() - 6.0, hrect.bottom()),
        ],
        Stroke::new(
            if is_editorial { 0.65_f32 } else { 1.0_f32 },
            palette::with_alpha(tp.hairline, if is_editorial { 175 } else { 95 }),
        ),
    );
    ui.add_space(3.0);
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
        let cw = (center_w * 0.54).clamp(360.0, 660.0).min((center_w - 48.0).max(320.0));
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
    );
    let mut flow_measurements = Vec::new();
    let mut flow_anchor_index = 0usize;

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
                                    let mut span = group_message_flow(
                                        &state.messages[item.start..item.end],
                                        &state.tool_group_ui.durations_by_call,
                                    )
                                    .into_iter()
                                    .find_map(|segment| match segment {
                                        FlowRenderSegment::ToolGroup(span) => Some(span),
                                        FlowRenderSegment::Single(_) => None,
                                    })
                                    .expect("tool group layout range must contain a tool call");
                                    span.start = item.start;
                                    span.end = item.end;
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
                let disconnected_reason = if let Some(err) = state.models_error.as_deref() {
                    Some(format!("模型服务连接异常：{err}"))
                } else if let Some(err) = state.sessions_error.as_deref() {
                    Some(format!("本地服务未连通：{err}"))
                } else if health.is_some_and(|h| !h.ok) {
                    Some("Core 服务当前离线，请检查模型或服务连接".to_string())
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
        }
    }

    speak_req
}

/// 通透大排印空会话欢迎区（去除旧矩形 Hero 贴图，让右侧 30% 落地立绘与通透底图成为视觉绝对主角）+ 3 张 `soul_gfx` SDF 快捷启程卡。
fn render_welcome_hero(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    max_w: f32,
    max_h: f32,
    elapsed: f32,
) {
    if active_desktop_shell_mode() == DesktopShellMode::TideArc {
        render_tide_arc_welcome_hero(ui, api, state, health, max_w);
        return;
    }
    let tp = active_palette();
    let cur_theme = active_theme();
    if cur_theme == ThemeId::TideLetterR2 {
        let letter_prompts = [
            crate::tide_r2::WelcomePromptItem {
                code: "01",
                title: "体征与记忆巡检",
                hint: "联合体检宿主、换气水位与四域存储健康",
                icon_kind: crate::tide_r2::ArcDomainIcon::Lingxi,
            },
            crate::tide_r2::WelcomePromptItem {
                code: "02",
                title: "ECHO 脉络深挖",
                hint: "穿透 FTS5 真索引、图记忆桥边与《墨》账本",
                icon_kind: crate::tide_r2::ArcDomainIcon::Memory,
            },
            crate::tide_r2::WelcomePromptItem {
                code: "03",
                title: "今日节奏梳理",
                hint: "汇总未完成承诺、待拍板事项与推进优先级",
                icon_kind: crate::tide_r2::ArcDomainIcon::Dialogue,
            },
        ];
        let prompt_bodies = [
            "帮我排查当前体征与记忆状态",
            "检索 ECHO 里的关键脉络",
            "梳理今天的工作待办",
        ];
        let hero_backdrop = state
            .asset_cache
            .load_welcome_hero(ui.ctx(), &state.asset_locator, cur_theme)
            .map(|(tex_id, sz, _)| (tex_id, sz));
        if let Some(picked) = crate::tide_r2::render_chat_welcome_letter_deck(
            ui,
            &mut state.tide_r2_assets,
            cur_theme,
            hero_backdrop,
            &letter_prompts,
        ) {
            if let Some(body) = prompt_bodies.get(picked) {
                state.welcome_prompt(api, (*body).to_string());
            }
        }
        return;
    }
    if crate::ion::active(&tp) {
        let sessions = health
            .filter(|h| h.ok)
            .map(|h| h.sessions.unwrap_or(0) as u64);
        if let Some(request) = crate::ion::welcome(ui, max_w, max_h, sessions) {
            state.ion_start(request);
        }
        render_welcome_resume_pill(ui, api, state, elapsed);
        return;
    }
    let is_editorial = tp.archetype().is_editorial_paper();
    let hero_w = max_w.min(640.0);
    let top_gap = (max_h * 0.12).clamp(24.0, 84.0);
    ui.add_space(top_gap);

    // 1. 4.5.1 轻盈诗意问候区（12px Mono 眉标 + Serif/Bold 问候 + 3 枚 36px 轻圆角建议胶囊，取代 118px 重卡）
    Frame::NONE
        .inner_margin(Margin::symmetric(4, 4))
        .show(ui, |ui| {
            ui.set_max_width(hero_w);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if is_editorial {
                    paint_celadon_diamond_mark(ui, 12.0, tp.accent_primary);
                }
                ui.label(mono_meta(
                    &format!("AGENTSOUL  /  {}", cur_theme.display_name()),
                    type_scale::EYEBROW_MONO,
                    tp.accent_primary,
                ));
            });

            ui.add_space(10.0);
            if tp.archetype().prefers_serif_headings() || is_editorial {
                ui.label(serif_heading(
                    "想从哪里接着聊？",
                    type_scale::HERO_GREETING,
                    tp.text_primary,
                ));
            } else {
                ui.label(bold_text(
                    "想从哪里接着聊？",
                    type_scale::HERO_GREETING - 2.0,
                    tp.text_primary,
                ));
            }
            ui.add_space(6.0);
            let sub = match health {
                Some(h) if h.ok => format!(
                    "Core 在线 · {} 活跃会话 · 按 Ctrl+K 随时唤起全局指令板",
                    h.sessions.unwrap_or(0)
                ),
                _ => "正在确认连接状态 · 按 Ctrl+K 打开指令板".to_string(),
            };
            ui.label(
                RichText::new(sub)
                    .size(type_scale::CAPTION)
                    .color(tp.text_secondary),
            );
        });

    ui.add_space(14.0);

    // 2. 3 枚轻盈 36px 圆角建议胶囊（r=20，无重阴影、无内模糊，彻底告别 118px 重卡片）
    let prompts: &[(IconKind, &str, &str, &str, Color32)] = &[
        (
            IconKind::VitalPulse,
            "体征与记忆巡检",
            "帮我排查当前体征与记忆状态",
            "联合体检 5 大宿主、换气水位与四域存储健康",
            tp.semantic_ok,
        ),
        (
            IconKind::SearchEcho,
            "ECHO 脉络深挖",
            "检索 ECHO 里的关键脉络",
            "穿透 FTS5 真索引、图记忆桥边与《墨》账本",
            tp.accent_secondary,
        ),
        (
            IconKind::InkLedger,
            "今日节奏梳理",
            "梳理今天的工作待办",
            "汇总未完成承诺、待拍板事项与推进优先级",
            tp.accent_highlight,
        ),
    ];

    let mut quick_prompt: Option<String> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
        for &(icon_kind, title, prompt, desc, accent) in prompts {
            let font = FontId::proportional(crate::theme::scaled_px(13.0));
            let galley = ui
                .painter()
                .layout_no_wrap(title.to_string(), font, tp.text_primary);
            let pill_w = (galley.size().x + 42.0).clamp(118.0, 240.0).ceil();
            let (rect, resp) = ui.allocate_exact_size(vec2(pill_w, 36.0), Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if ui.is_rect_visible(rect) {
                let fill = if tp.is_light {
                    palette::mix_color(
                        tp.surface_1,
                        accent,
                        if resp.hovered() { 0.11 } else { 0.04 },
                        234,
                    )
                } else {
                    palette::mix_color(
                        tp.surface_1,
                        accent,
                        if resp.hovered() { 0.16 } else { 0.05 },
                        if resp.hovered() { 218 } else { 178 },
                    )
                };
                let stroke_col = palette::mix_color(
                    tp.hairline,
                    accent,
                    if resp.hovered() { 0.72 } else { 0.30 },
                    if resp.hovered() { 188 } else { 96 },
                );
                let cr = CornerRadius::same(20);
                ui.painter().rect_filled(rect, cr, fill);
                ui.painter()
                    .rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);
                paint_icon(
                    ui.painter(),
                    pos2(rect.left() + 18.0, rect.center().y),
                    14.0,
                    icon_kind,
                    accent,
                    0.0,
                );
                ui.painter().galley(
                    pos2(
                        rect.left() + 31.0,
                        rect.center().y - galley.size().y * 0.5 - 0.5,
                    ),
                    galley,
                    tp.text_primary,
                );
            }
            if resp.on_hover_text(desc).clicked() {
                quick_prompt = Some(prompt.to_string());
            }
        }
    });

    if let Some(p) = quick_prompt {
        state.welcome_prompt(api, p);
    }
    render_welcome_resume_pill(ui, api, state, elapsed);
}

/// 仅当 `project_index.resume` 存在真实上次选稿记录时，在首屏建议丸下方渲染极轻单行「继续上次」胶囊。
fn render_welcome_resume_pill(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    if state.selected_session_id.is_some() || !state.messages.is_empty() {
        return;
    }
    let Some(info) = state.project_index.resume_card_info() else {
        return;
    };
    let tp = active_palette();
    ui.add_space(10.0);
    Frame::NONE
        .fill(palette::mix_color(tp.surface_1, tp.accent_primary, 0.06, 196))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.accent_primary, 110),
        ))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                ui.label(bold_text("继续上次", type_scale::CAPTION, tp.accent_primary));
                ui.label(
                    RichText::new(format!(
                        "{} / {} / {}稿 v{}",
                        info.project_name, info.round_title, info.group_label, info.version
                    ))
                    .size(type_scale::CAPTION)
                    .color(tp.text_primary),
                );
                if action_pill_button(
                    ui,
                    Some(IconKind::Play),
                    &format!("继续改{}", info.group_label),
                    tp.accent_primary,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    state.resume_from_last_selection(api);
                }
            });
        });
}

#[inline]
pub(crate) fn should_show_scroll_to_bottom_pill(
    has_messages: bool,
    user_scrolled_up: bool,
    max_scroll_y: f32,
) -> bool {
    has_messages && user_scrolled_up && max_scroll_y > 24.0
}

#[inline]
pub(crate) fn compute_welcome_hero_target_height(avail_h: f32) -> f32 {
    if avail_h.is_finite() && avail_h > 80.0 {
        avail_h.clamp(340.0, 560.0)
    } else {
        480.0
    }
}

fn compute_tide_split_prompt_rects(copy_rect: Rect, cards_top: f32) -> [Rect; 3] {
    let bottom_pad = 8.0_f32;
    let avail_h = (copy_rect.bottom() - cards_top - bottom_pad).max(148.0);
    let gap = (avail_h * 0.055).clamp(8.0, 12.0);
    let card_h = ((avail_h - gap * 2.0) / 3.0).clamp(44.0, 82.0);
    [0, 1, 2].map(|i| {
        Rect::from_min_size(
            pos2(copy_rect.left(), cards_top + i as f32 * (card_h + gap)),
            vec2(copy_rect.width(), card_h),
        )
    })
}

fn compute_widescreen_prompt_rects(bounds: Rect, cards_top: f32) -> [Rect; 3] {
    let col_gap = 12.0_f32;
    let card_w = ((bounds.width() - col_gap * 2.0) / 3.0).max(140.0);
    let card_h = (bounds.bottom() - cards_top - 4.0).clamp(80.0, 144.0);
    [0, 1, 2].map(|i| {
        Rect::from_min_size(
            pos2(bounds.left() + i as f32 * (card_w + col_gap), cards_top),
            vec2(card_w, card_h),
        )
    })
}

fn render_tide_arc_welcome_hero(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    max_w: f32,
) {
    let tp = active_palette();
    let theme = active_theme();
    let ov = crate::theme::active_theme_overrides();
    let eff_surface = crate::theme::effective_surface_style(&tp, &ov);
    let elapsed = ui.ctx().input(|i| i.time as f32);
    let avail = ui.available_rect_before_wrap();
    let target_w = max_w.min(avail.width()).max(560.0);
    let target_h = compute_welcome_hero_target_height(avail.height());
    let (bounds, _) = ui.allocate_exact_size(vec2(target_w, target_h), Sense::hover());
    let painter = ui.painter().with_clip_rect(bounds);

    let subtitle = match health {
        Some(status) if status.ok => {
            format!("CORE ONLINE  ·  {} 活跃会话", status.sessions.unwrap_or(0))
        }
        _ => "等待 Core 连接".to_string(),
    };
    let quick_prompts = [
        (
            "01",
            "检查当前状态",
            "梳理当下进展与优先事项",
            "检查当前状态，并梳理需要优先关注的事项",
        ),
        (
            "02",
            "检索记忆脉络",
            "召回关联记忆与关键线索",
            "检索与当前问题相关的关键记忆",
        ),
        (
            "03",
            "整理今日待办",
            "拆解行动项并排好优先级",
            "整理今天的工作待办并给出优先级建议",
        ),
    ];

    let mut send_prompt: Option<&str> = None;

    if theme == ThemeId::TideLetterR2 {
        // ── 布局 A：潮汐来信专属经典左右分栏（左 54% 护脸插画 + 48px 柔和渐变斜切带，右 46% 写一封信 + 3 张斜切启程卡）──
        painter.rect_filled(bounds, CornerRadius::ZERO, tp.surface_0);
        let hero_w = bounds.width() * 0.54;
        let hero_rect = Rect::from_min_size(bounds.min, vec2(hero_w, bounds.height()));
        let copy_rect = Rect::from_min_max(
            pos2(hero_rect.right() + 18.0, bounds.top()),
            pos2(bounds.right() - 4.0, bounds.bottom()),
        );

        if let Some((texture, size, _)) =
            state
                .asset_cache
                .load_welcome_hero(ui.ctx(), &state.asset_locator, theme)
        {
            painter.image(
                texture,
                hero_rect,
                compute_cover_uv(hero_rect, size, 0.50, 0.36),
                Color32::WHITE,
            );
        } else {
            painter.rect_filled(hero_rect, CornerRadius::ZERO, tp.surface_1);
        }

        // 48px 精致柔和半透明渐变斜切过渡带（彻底消除旧版 126px 实心大斜切块挡脸 bug）
        let seam_w = 48.0_f32;
        let slant_dx = 22.0_f32;
        let bands = 4usize;
        let band_alphas = [48u8, 108u8, 178u8, 236u8];
        for i in 0..bands {
            let t0 = i as f32 / bands as f32;
            let t1 = (i + 1) as f32 / bands as f32;
            let x_top0 = hero_rect.right() - seam_w + seam_w * t0 + slant_dx * 0.5;
            let x_top1 = hero_rect.right() - seam_w + seam_w * t1 + slant_dx * 0.5;
            let x_bot0 = hero_rect.right() - seam_w + seam_w * t0 - slant_dx * 0.5;
            let x_bot1 = hero_rect.right() - seam_w + seam_w * t1 - slant_dx * 0.5;
            painter.add(egui::Shape::convex_polygon(
                vec![
                    pos2(x_top0, hero_rect.top()),
                    pos2(x_top1, hero_rect.top()),
                    pos2(x_bot1, hero_rect.bottom()),
                    pos2(x_bot0, hero_rect.bottom()),
                ],
                palette::with_alpha(tp.surface_0, band_alphas[i]),
                Stroke::NONE,
            ));
        }
        // 紧贴右侧羽化边缘的 1px 主题斜切细线
        painter.line_segment(
            [
                pos2(hero_rect.right() + slant_dx * 0.5, hero_rect.top()),
                pos2(hero_rect.right() - slant_dx * 0.5, hero_rect.bottom()),
            ],
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 165)),
        );
        painter.line_segment(
            [hero_rect.left_bottom(), hero_rect.right_bottom()],
            Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 185)),
        );
        for index in 0..5 {
            let x = hero_rect.left() + 64.0 + index as f32 * 22.0;
            painter.line_segment(
                [
                    pos2(x, hero_rect.bottom() - 34.0),
                    pos2(x + 28.0, hero_rect.bottom() - 34.0),
                ],
                Stroke::new(0.7_f32, palette::with_alpha(tp.accent_primary, 115)),
            );
        }

        let compact = bounds.height() < 430.0;
        let top_pad = (bounds.height() * 0.06).clamp(14.0, 34.0);
        let eyebrow_y = copy_rect.top() + top_pad + 8.0;
        let heading_sz = if compact { 32.0 } else { 40.0 };
        let heading_y = eyebrow_y + if compact { 34.0 } else { 46.0 };
        let subtitle_y = heading_y + if compact { 26.0 } else { 34.0 };
        let cards_top = subtitle_y + if compact { 18.0 } else { 26.0 };

        painter.text(
            pos2(copy_rect.left(), eyebrow_y),
            Align2::LEFT_CENTER,
            "AGENT SOUL   /   OUTGOING",
            FontId::proportional(12.5),
            tp.accent_primary,
        );
        painter.text(
            pos2(copy_rect.left(), heading_y),
            Align2::LEFT_CENTER,
            "写一封信",
            FontId::proportional(heading_sz),
            tp.text_primary,
        );
        painter.text(
            pos2(copy_rect.left() + 2.0, subtitle_y),
            Align2::LEFT_CENTER,
            &subtitle,
            FontId::proportional(12.0),
            tp.text_secondary,
        );

        let card_rects = compute_tide_split_prompt_rects(copy_rect, cards_top);
        for (index, ((number, label, desc, prompt), row)) in
            quick_prompts.iter().zip(card_rects.iter()).enumerate()
        {
            let response = ui.interact(
                *row,
                ui.id().with(("tide_arc_chat_prompt", index)),
                Sense::click(),
            );
            let cut = (row.height() * 0.24).clamp(10.0, 18.0);
            let chamfer = vec![
                row.left_top(),
                pos2(row.right() - cut, row.top()),
                row.right_top(),
                pos2(row.right() - cut, row.bottom()),
                row.left_bottom(),
            ];
            painter.add(egui::Shape::convex_polygon(
                chamfer,
                if response.hovered() {
                    palette::with_alpha(tp.surface_1, 248)
                } else {
                    palette::with_alpha(tp.surface_1, 226)
                },
                Stroke::new(
                    if response.hovered() { 1.25_f32 } else { 1.0_f32 },
                    if response.hovered() {
                        palette::with_alpha(tp.accent_primary, 210)
                    } else {
                        palette::with_alpha(tp.hairline, 190)
                    },
                ),
            ));
            painter.line_segment(
                [
                    pos2(row.left() + 44.0, row.top()),
                    pos2(row.left() + 90.0, row.top()),
                ],
                Stroke::new(2.0_f32, tp.accent_primary),
            );
            let circle_r = (row.height() * 0.21).clamp(11.0, 15.0);
            painter.circle_stroke(
                pos2(row.left() + 24.0, row.center().y),
                circle_r,
                Stroke::new(1.3_f32, tp.accent_primary),
            );
            painter.text(
                pos2(row.left() + 24.0, row.center().y),
                Align2::CENTER_CENTER,
                *number,
                FontId::proportional(11.0),
                tp.accent_primary,
            );
            let title_dy = if row.height() < 56.0 { -7.0 } else { -9.0 };
            let sub_dy = if row.height() < 56.0 { 10.0 } else { 14.0 };
            painter.text(
                pos2(row.left() + 50.0, row.center().y + title_dy),
                Align2::LEFT_CENTER,
                *label,
                FontId::proportional(if row.height() < 56.0 { 15.0 } else { 17.0 }),
                tp.text_primary,
            );
            painter.text(
                pos2(row.left() + 50.0, row.center().y + sub_dy),
                Align2::LEFT_CENTER,
                *desc,
                FontId::proportional(11.5),
                tp.text_secondary,
            );
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                send_prompt = Some(*prompt);
            }
        }
    } else {
        // ── 布局 B：其余 11 套主题（上 16:9 电影宽屏剧照画框不裁脸 + 中标题行 + 下横向 3 列快捷启程卡）──
        let banner_h = (bounds.height() * 0.46).clamp(150.0, 258.0);
        let gap_mid = (bounds.height() * 0.032).clamp(10.0, 16.0);
        let header_h = (bounds.height() * 0.115).clamp(38.0, 48.0);
        let gap_cards = (bounds.height() * 0.025).clamp(8.0, 12.0);

        let banner_rect = Rect::from_min_size(
            pos2(bounds.left() + 1.0, bounds.top() + 1.0),
            vec2((bounds.width() - 2.0).max(200.0), banner_h),
        );
        let banner_style = SdfSurfaceStyle::from_theme_with_overrides(
            &tp,
            &ov,
            None,
            Some(tp.surface_1),
            Some(tp.accent_primary),
            None,
            true,
            None,
        );
        soul_gfx::paint_sdf_surface(&painter, banner_rect, &banner_style);

        let banner_radius = match banner_style.shape {
            ClipShape::RoundedRect { radius } => radius,
            ClipShape::Chamfer45 { .. } | ClipShape::Hexagon { .. } => 0.0,
        };
        if let Some((texture, size, _)) =
            state
                .asset_cache
                .load_welcome_hero(ui.ctx(), &state.asset_locator, theme)
        {
            let uv = compute_cover_uv(banner_rect, size, 0.50, 0.34);
            paint_rounded_image(
                &painter,
                banner_rect,
                texture,
                uv,
                banner_radius,
                Color32::WHITE,
            );
        }

        // 若当前表面材质为 45° 战术斜切，对宽屏剧照四角叠加与外框精准吻合的 45° 斜角遮罩
        if let ClipShape::Chamfer45 { corners } = banner_style.shape {
            let max_c = (banner_rect.width() * 0.45).min(banner_rect.height() * 0.45);
            let [tl, tr, br, bl] = corners.map(|c| c.clamp(0.0, max_c));
            let mask_col = tp.surface_0;
            if tl > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.left_top(),
                        pos2(banner_rect.left() + tl, banner_rect.top()),
                        pos2(banner_rect.left(), banner_rect.top() + tl),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            if tr > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.right_top(),
                        pos2(banner_rect.right(), banner_rect.top() + tr),
                        pos2(banner_rect.right() - tr, banner_rect.top()),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            if br > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.right_bottom(),
                        pos2(banner_rect.right() - br, banner_rect.bottom()),
                        pos2(banner_rect.right(), banner_rect.bottom() - br),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            if bl > 0.5 {
                painter.add(Shape::convex_polygon(
                    vec![
                        banner_rect.left_bottom(),
                        pos2(banner_rect.left(), banner_rect.bottom() - bl),
                        pos2(banner_rect.left() + bl, banner_rect.bottom()),
                    ],
                    mask_col,
                    Stroke::NONE,
                ));
            }
            let outline = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                banner_rect,
                banner_style.shape,
            );
            painter.add(Shape::closed_line(
                outline,
                Stroke::new(banner_style.border_width, banner_style.border_color),
            ));
        } else {
            let cr = CornerRadius::same(banner_radius.round().clamp(0.0, 24.0) as u8);
            painter.rect_stroke(
                banner_rect,
                cr,
                Stroke::new(banner_style.border_width, banner_style.border_color),
                StrokeKind::Inside,
            );
        }

        // 宽屏剧照底缘 34px 柔和渐变薄纱（仅衬托底部状态徽标，绝不遮挡人物面部）
        let scrim_h = 34.0_f32;
        let scrim_steps = 4usize;
        for step in 0..scrim_steps {
            let t0 = step as f32 / scrim_steps as f32;
            let t1 = (step + 1) as f32 / scrim_steps as f32;
            let y0 = banner_rect.bottom() - scrim_h + scrim_h * t0;
            let y1 = banner_rect.bottom() - scrim_h + scrim_h * t1;
            let a = (18.0 + t1 * t1 * if tp.is_light { 118.0 } else { 150.0 }) as u8;
            painter.rect_filled(
                Rect::from_min_max(pos2(banner_rect.left(), y0), pos2(banner_rect.right(), y1)),
                CornerRadius::ZERO,
                palette::with_alpha(tp.surface_0, a),
            );
        }
        painter.text(
            pos2(banner_rect.left() + 14.0, banner_rect.bottom() - 14.0),
            Align2::LEFT_CENTER,
            format!("{}  ·  {}", theme.code_num(), theme.display_name()),
            FontId::monospace(11.0),
            tp.text_primary,
        );
        soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
            &painter,
            banner_rect,
            &tp,
            eff_surface,
            elapsed,
        );

        if theme == ThemeId::IonTide && banner_rect.width() > 390.0 {
            let rail = Rect::from_min_size(
                pos2(banner_rect.right() - 160., banner_rect.bottom() - 40.),
                vec2(144., 32.),
            );
            crate::ui_kit::paint_ion_signature(ui, rail, "ion_wide_welcome");
        }

        // 中间标题行：左侧「开始一段对话」，右侧眉标与 Core 状态
        let header_top = banner_rect.bottom() + gap_mid;
        let header_mid_y = header_top + header_h * 0.5;
        let heading_sz = if bounds.height() < 420.0 { 24.0 } else { 28.0 };
        let heading_fam = if tp.is_light {
            crate::theme::serif_family_for(ui.ctx())
        } else {
            crate::theme::bold_family_for(ui.ctx())
        };
        painter.text(
            pos2(bounds.left() + 4.0, header_mid_y),
            Align2::LEFT_CENTER,
            if theme == ThemeId::IonTide {
                "想从哪里接着聊？"
            } else {
                "开始一段对话"
            },
            FontId::new(heading_sz, heading_fam),
            tp.text_primary,
        );
        painter.text(
            pos2(bounds.right() - 4.0, header_mid_y - 8.0),
            Align2::RIGHT_CENTER,
            if theme == ThemeId::IonTide {
                "ION   /   AGENTSOUL"
            } else {
                "AGENT SOUL   /   OUTGOING"
            },
            FontId::monospace(11.0),
            tp.accent_primary,
        );
        painter.text(
            pos2(bounds.right() - 4.0, header_mid_y + 9.0),
            Align2::RIGHT_CENTER,
            &subtitle,
            FontId::proportional(11.5),
            tp.text_secondary,
        );

        // 下方横向 3 列快捷启程卡（完整响应当前表面材质工艺）
        let cards_top = header_top + header_h + gap_cards;
        let card_rects = compute_widescreen_prompt_rects(bounds, cards_top);
        let hover_ptr = ui.ctx().input(|i| i.pointer.hover_pos());
        for (index, ((number, label, desc, prompt), card_r)) in
            quick_prompts.iter().zip(card_rects.iter()).enumerate()
        {
            let response = ui.interact(
                *card_r,
                ui.id().with(("tide_arc_chat_prompt", index)),
                Sense::click(),
            );
            let card_hover = hover_ptr.filter(|&m| card_r.expand(32.0).contains(m));
            let base_fill = if response.hovered() {
                palette::mix_color(
                    tp.bg_glass_strong,
                    tp.accent_primary,
                    if tp.is_light { 0.08 } else { 0.14 },
                    tp.bg_glass_strong.a(),
                )
            } else {
                tp.bg_glass_strong
            };
            let mut card_st = SdfSurfaceStyle::from_theme_with_overrides(
                &tp,
                &ov,
                None,
                Some(base_fill),
                Some(tp.accent_primary),
                None,
                response.hovered(),
                card_hover,
            );
            if response.hovered() {
                card_st.border_color = palette::with_alpha(tp.accent_primary, 224);
                card_st.border_width = card_st.border_width.max(1.3);
            }
            soul_gfx::paint_sdf_surface(&painter, *card_r, &card_st);
            soul_gfx::stage_widgets::paint_surface_style_craft_overlay(
                &painter,
                *card_r,
                &tp,
                eff_surface,
                elapsed,
            );

            let pad_x = 14.0_f32;
            let badge_c = pos2(card_r.left() + pad_x + 12.0, card_r.top() + 22.0);
            painter.circle_stroke(
                badge_c,
                11.5,
                Stroke::new(1.25_f32, tp.accent_primary),
            );
            painter.text(
                badge_c,
                Align2::CENTER_CENTER,
                *number,
                FontId::monospace(11.0),
                tp.accent_primary,
            );
            painter.text(
                pos2(card_r.left() + pad_x + 32.0, card_r.top() + 22.0),
                Align2::LEFT_CENTER,
                "快捷启程",
                FontId::proportional(11.0),
                tp.text_muted,
            );
            painter.text(
                pos2(card_r.left() + pad_x, card_r.center().y + 3.0),
                Align2::LEFT_CENTER,
                *label,
                FontId::new(15.5, crate::theme::bold_family_for(ui.ctx())),
                tp.text_primary,
            );
            painter.text(
                pos2(card_r.left() + pad_x, card_r.bottom() - 17.0),
                Align2::LEFT_CENTER,
                *desc,
                FontId::proportional(11.5),
                tp.text_secondary,
            );

            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.clicked() {
                send_prompt = Some(*prompt);
            }
        }
    }

    if let Some(prompt) = send_prompt {
        state.welcome_prompt(api, prompt.to_string());
    }
}

fn paint_celadon_diamond_mark(ui: &mut Ui, size: f32, color: Color32) {
    let (dr, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let c = dr.center();
    let r_out = size * 0.44;
    let r_in = size * 0.16;
    let pts = [
        pos2(c.x, c.y - r_out),
        pos2(c.x + r_in, c.y - r_in),
        pos2(c.x + r_out, c.y),
        pos2(c.x + r_in, c.y + r_in),
        pos2(c.x, c.y + r_out),
        pos2(c.x - r_in, c.y + r_in),
        pos2(c.x - r_out, c.y),
        pos2(c.x - r_in, c.y - r_in),
    ];
    ui.painter().add(Shape::convex_polygon(
        vec![pts[0], pts[1], pts[4], pts[7]],
        color,
        Stroke::NONE,
    ));
    ui.painter().add(Shape::convex_polygon(
        vec![pts[2], pts[3], pts[6], pts[5]],
        color,
        Stroke::NONE,
    ));
}

fn paint_themed_assistant_avatar(
    ui: &mut Ui,
    tp: &crate::theme::ThemePalette,
    cur_theme: ThemeId,
    role_col: Color32,
    streaming: bool,
    elapsed: f32,
) {
    match cur_theme {
        ThemeId::ObsidianPrism => {
            // 01 玄曜：尖顶六边形翡翠棱镜徽标（1:1 呼应 `ui_page_01`）
            let (ar, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            let mut hst = SdfSurfaceStyle::from_theme(
                tp,
                None,
                Some(palette::mix_color(tp.surface_1, role_col, 0.22, 240)),
                Some(role_col),
                None,
                streaming,
                None,
            );
            hst.shape = ClipShape::Hexagon { pointy_top: true };
            hst.border_color = role_col;
            hst.border_width = 1.2;
            hst.shadow_blur = 6.0;
            hst.shadow_color = palette::with_alpha(role_col, 72);
            hst.blur_layer = BlurSourceLayer::None;
            soul_gfx::paint_sdf_surface(ui.painter(), ar, &hst);
            paint_icon(
                ui.painter(),
                ar.center(),
                12.0,
                IconKind::BrandOrb,
                role_col,
                elapsed,
            );
        }
        ThemeId::SpatialAstralStudy => {
            // 02 星穹：发光冰蓝星环圆标（1:1 呼应 `ui_page_02`）
            let (ar, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            let c = ar.center();
            let pulse = if streaming {
                0.5 + 0.5 * (elapsed * 4.0).sin()
            } else {
                0.3
            };
            ui.painter().circle_filled(
                c,
                11.0 + pulse * 1.4,
                palette::with_alpha(tp.accent_primary, 42),
            );
            ui.painter().circle_filled(
                c,
                9.6,
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.24, 224),
            );
            ui.painter().circle_stroke(
                c,
                9.6,
                Stroke::new(1.25_f32, palette::with_alpha(tp.accent_primary, 215)),
            );
            paint_icon(
                ui.painter(),
                c,
                11.5,
                IconKind::Sparkles,
                tp.accent_highlight,
                elapsed,
            );
        }
        ThemeId::AstrolabeLattice => {
            // 09 星象：香槟金 6px 菱形标
            let (ar, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            let c = ar.center();
            let rad = 9.5_f32;
            let pts = vec![
                pos2(c.x, c.y - rad),
                pos2(c.x + rad, c.y),
                pos2(c.x, c.y + rad),
                pos2(c.x - rad, c.y),
            ];
            ui.painter().add(Shape::convex_polygon(
                pts,
                palette::mix_color(tp.surface_2, tp.accent_primary, 0.22, 232),
                Stroke::new(1.0_f32, tp.accent_primary),
            ));
            paint_icon(
                ui.painter(),
                c,
                10.5,
                IconKind::Sparkles,
                tp.accent_primary,
                elapsed,
            );
        }
        _ => {
            let (ir, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            ui.painter()
                .circle_filled(ir.center(), 9.2, palette::with_alpha(role_col, 32));
            ui.painter().circle_stroke(
                ir.center(),
                9.2,
                Stroke::new(1.0_f32, palette::with_alpha(role_col, 145)),
            );
            paint_icon(
                ui.painter(),
                ir.center(),
                12.0,
                if streaming {
                    IconKind::BrandOrb
                } else {
                    IconKind::Sparkles
                },
                role_col,
                elapsed,
            );
        }
    }
}

/// 在消息下方渲染「记住这条」作用范围微选条及已固定芯片/取消固定/待同步重试控件。
fn render_inline_pin_controls(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    msg_key: &str,
    excerpt_src: &str,
    health_online: bool,
    align_right: bool,
) {
    let tp = active_palette();
    let session_key = state.active_draft_key();
    let existing = state
        .project_index
        .find_pinned_note(&session_key, msg_key)
        .cloned();
    let picker_open = state.pin_picker_message_key.as_deref() == Some(msg_key);

    if !picker_open && existing.is_none() {
        return;
    }

    let layout = if align_right {
        Layout::right_to_left(Align::Center)
    } else {
        Layout::left_to_right(Align::Center)
    };

    if let Some(note) = existing {
        ui.with_layout(layout, |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let src_short = short_session_id(&note.source_session_id);
            let sync_part = if note.backend_sync_status.is_empty() {
                String::new()
            } else {
                format!(" · {}", note.backend_sync_status)
            };
            let badge_txt = format!(
                "已记住 · {} · 来源 {}{}",
                note.scope.label_zh(),
                src_short,
                sync_part
            );
            semantic_badge(ui, &tp, &badge_txt, tp.semantic_ok);
            if crate::ui_kit::micro_pill_button(ui, "取消固定", tp.text_secondary, false).clicked()
            {
                state.project_index.unpin_memory_note(&note.id);
                state.persist_project_index();
                state.pending_companion_toast = Some(("已取消固定该条记录".to_string(), true));
            }
            if note.scope == MemoryScope::GlobalLongTerm
                && note.backend_sync_status.contains("待同步")
            {
                if crate::ui_kit::micro_pill_button(ui, "重试同步", tp.accent_primary, true)
                    .clicked()
                {
                    api.append_ledger(LedgerAppendRequest {
                        r#type: "rule".to_string(),
                        text: note.excerpt.clone(),
                        r#ref: Some(format!("workspace:{}:{}", note.source_session_id, note.message_id)),
                        feel: None,
                        session_id: state.selected_session_id.clone(),
                        by_user: true,
                        allow_promise: true,
                    });
                    if let Some(target) = state
                        .project_index
                        .pinned_notes
                        .iter_mut()
                        .find(|n| n.id == note.id)
                    {
                        target.backend_sync_status = if health_online {
                            "已提交后端同步".to_string()
                        } else {
                            "本地已存 · 离线待同步".to_string()
                        };
                    }
                    state.persist_project_index();
                }
            }
        });
    }

    if picker_open {
        ui.add_space(3.0);
        Frame::NONE
            .fill(palette::mix_color(tp.surface_2, tp.accent_primary, 0.08, 232))
            .stroke(Stroke::new(
                0.9_f32,
                palette::with_alpha(tp.accent_primary, 155),
            ))
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                    ui.label(bold_text("记住范围:", type_scale::CAPTION, tp.text_primary));
                    for scope in MemoryScope::ALL {
                        if interactive_chip(
                            ui,
                            &tp,
                            scope.label_zh(),
                            state.pin_picker_scope == scope,
                            tp.accent_primary,
                        )
                        .clicked()
                        {
                            state.pin_picker_scope = scope;
                        }
                    }
                    if crate::ui_kit::micro_pill_button(ui, "确认记住", tp.accent_primary, true)
                        .clicked()
                    {
                        let excerpt = truncate_chars(excerpt_src.trim(), 160);
                        let scope = state.pin_picker_scope;
                        let sync_status = if scope == MemoryScope::GlobalLongTerm {
                            api.append_ledger(LedgerAppendRequest {
                                r#type: "rule".to_string(),
                                text: excerpt.clone(),
                                r#ref: Some(format!("workspace:{session_key}:{msg_key}")),
                                feel: None,
                                session_id: state.selected_session_id.clone(),
                                by_user: true,
                                allow_promise: true,
                            });
                            if health_online {
                                "已提交后端同步".to_string()
                            } else {
                                "本地已存 · 离线待同步".to_string()
                            }
                        } else {
                            String::new()
                        };
                        state.project_index.pin_memory_note(
                            msg_key.to_string(),
                            excerpt,
                            scope,
                            session_key.clone(),
                            state.active_project_id.clone(),
                            state.active_round_id.clone(),
                            sync_status.clone(),
                        );
                        state.persist_project_index();
                        state.pin_picker_message_key = None;
                        // ION 420ms 「记住这条」确认单次扫光脉冲
                        let now_t = ui.ctx().input(|i| i.time);
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                Id::new("ws_pin_confirm_sweep_v45"),
                                (msg_key.to_string(), now_t),
                            );
                        });
                        let toast_msg = if sync_status.is_empty() {
                            format!("已记住该条（范围：{}）", scope.label_zh())
                        } else {
                            format!("已记住该条（范围：{} · {}）", scope.label_zh(), sync_status)
                        };
                        state.pending_companion_toast = Some((toast_msg, true));
                    }
                    if crate::ui_kit::micro_pill_button(ui, "取消", tp.text_secondary, false)
                        .clicked()
                    {
                        state.pin_picker_message_key = None;
                    }
                });
            });
    }
}

/// 渲染单条非工具消息（用户、助手、HMM 图脉冲、系统提示），返回 `(点击图片, 引用文本, 朗读文本)`。
#[allow(clippy::too_many_arguments)]
fn render_single_message(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    idx: usize,
    text_col_w: f32,
    content_col_w: f32,
    health_online: bool,
    elapsed: f32,
) -> (Option<(u64, [usize; 2])>, Option<String>, Option<String>) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let is_editorial = matches!(
        cur_theme,
        ThemeId::NeoCeladonEditorial | ThemeId::SunlitConservatory
    );
    let mut clicked_img = None;
    let mut quote_req = None;
    let mut speak_req = None;

    let mut reasoning_open_update = None;
    let mut post_pin_render: Option<(String, String, bool)> = None;

    // 1. 最新一条非流式消息 160ms 平滑淡入 + 8px 上浮入场（Full 物理 / Reduced 90ms 纯淡入 / Focus 0ms，落稳即 0Hz）
    let is_latest_msg = idx + 1 == state.messages.len();
    let is_streaming_entry = matches!(&state.messages[idx], ChatEntry::Assistant { streaming: true, .. });
    let motion_mode = crate::theme::active_motion_mode();
    let mut latest_entry_t = 1.0_f32;
    if is_latest_msg && !is_streaming_entry && motion_mode != crate::theme::MotionMode::Off {
        let now_t = ui.ctx().input(|i| i.time);
        let msg_sig = (state.selected_session_id.clone(), idx, state.messages.len());
        let entry_id = Id::new("ws_latest_msg_entry_v45");
        let start_t = ui.ctx().data_mut(|d| {
            let prev = d.get_temp::<((Option<String>, usize, usize), f64)>(entry_id);
            match prev {
                Some((sig, t0)) if sig == msg_sig => t0,
                _ => {
                    d.insert_temp(entry_id, (msg_sig, now_t));
                    now_t
                }
            }
        });
        let dur = if motion_mode == crate::theme::MotionMode::Full {
            0.16_f32
        } else {
            crate::ui_motion::REDUCED_FADE_SEC
        };
        let dt_e = (now_t - start_t) as f32;
        if dt_e >= 0.0 && dt_e < dur {
            let u = (dt_e / dur).clamp(0.0, 1.0);
            latest_entry_t = 1.0 - (1.0 - u) * (1.0 - u) * (1.0 - u);
            ui.ctx()
                .request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
        }
    }
    let entry_dy = if motion_mode == crate::theme::MotionMode::Full && latest_entry_t < 0.995 {
        (1.0 - latest_entry_t) * 8.0
    } else {
        0.0
    };
    if entry_dy > 0.05 {
        ui.add_space(entry_dy);
    }

    // 2. 「记住这条」确认 420ms 单次扫光查询（匹配当前消息即点亮收束，结束后自动 0Hz）
    let pin_ctx = ui.ctx().clone();
    let pin_sweep_for = |target_key: &str| -> f32 {
        if motion_mode != crate::theme::MotionMode::Full {
            return -1.0;
        }
        let Some((key, t0)) = pin_ctx
            .data(|d| d.get_temp::<(String, f64)>(Id::new("ws_pin_confirm_sweep_v45")))
        else {
            return -1.0;
        };
        if key != target_key {
            return -1.0;
        }
        let dt_p = (pin_ctx.input(|i| i.time) - t0) as f32;
        if dt_p >= 0.0 && dt_p < 0.42 {
            pin_ctx
                .request_repaint_after(crate::frame_scheduler::TARGET_FRAME_PERIOD);
            (dt_p / 0.42).clamp(0.01, 0.99)
        } else {
            -1.0
        }
    };

    match &state.messages[idx] {
        ChatEntry::User {
            text,
            time,
            is_steer,
            images,
        } => {
            let accent = if *is_steer {
                tp.semantic_warn
            } else {
                tp.accent_primary
            };
            let bg = if is_editorial {
                palette::mix_color(tp.surface_2, tp.accent_warm, 0.14, 240)
            } else {
                palette::mix_color(tp.surface_2, accent, 0.12, 212)
            };
            let user_row_bar_rect_key = Id::new("u_hov_bar_rect").with(idx);
            let prev_bar_rect = ui.ctx().data(|d| d.get_temp::<Rect>(user_row_bar_rect_key));
            let pointer_pos = ui.ctx().input(|i| i.pointer.hover_pos());
            let mut bubble_rect = Rect::NOTHING;
            let mut bubble_hovered = false;

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    let bubble_max = (text_col_w * 0.84).max(220.0);
                    let u_slot = ui.painter().add(Shape::Noop);
                    let resp = Frame::NONE
                        .inner_margin(Margin::symmetric(13, 9))
                        .show(ui, |ui| {
                            ui.set_max_width(bubble_max);
                            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                if *is_steer || time.is_some() {
                                    ui.horizontal(|ui| {
                                        if *is_steer {
                                            semantic_badge(ui, &tp, "实时插话", tp.semantic_warn);
                                        }
                                        if let Some(t) = time.as_deref() {
                                            ui.label(mono_meta(
                                                t,
                                                type_scale::CAPTION,
                                                tp.text_muted,
                                            ));
                                        }
                                    });
                                    ui.add_space(3.0);
                                }
                                if !text.is_empty() {
                                    ui.label(
                                        RichText::new(text)
                                            .size(type_scale::BODY)
                                            .color(tp.text_primary),
                                    );
                                }
                                if !images.is_empty() {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                                        for im in images {
                                            let hash = image_content_hash(&im.data);
                                            let cached_texture = state
                                                .image_texture_cache
                                                .iter()
                                                .find(|(cached_hash, _)| *cached_hash == hash)
                                                .map(|(_, texture)| texture.clone());
                                            if let Some(tex) = cached_texture
                                            {
                                                let sz = tex.size_vec2();
                                                let scale = (220.0 / sz.x.max(1.0))
                                                    .min(180.0 / sz.y.max(1.0))
                                                    .min(1.0);
                                                let disp = vec2(
                                                    (sz.x * scale).max(52.0),
                                                    (sz.y * scale).max(52.0),
                                                );
                                                let (r, rresp) =
                                                    ui.allocate_exact_size(disp, Sense::click());
                                                if rresp.hovered() {
                                                    ui.ctx()
                                                        .set_cursor_icon(CursorIcon::PointingHand);
                                                }
                                                if ui.is_rect_visible(r) {
                                                    if let Some(pos) = state
                                                        .image_texture_cache
                                                        .iter()
                                                        .position(|(cached_hash, _)| *cached_hash == hash)
                                                    {
                                                        if pos + 1 < state.image_texture_cache.len() {
                                                            let entry = state.image_texture_cache.remove(pos);
                                                            state.image_texture_cache.push(entry);
                                                        }
                                                    }
                                                    paint_rounded_image(
                                                        ui.painter(),
                                                        r,
                                                        tex.id(),
                                                        Rect::from_min_max(
                                                            pos2(0.0, 0.0),
                                                            pos2(1.0, 1.0),
                                                        ),
                                                        8.0,
                                                        Color32::WHITE,
                                                    );
                                                    ui.painter().rect_stroke(
                                                        r,
                                                        CornerRadius::same(8),
                                                        Stroke::new(1.0_f32, tp.border_glass),
                                                        StrokeKind::Inside,
                                                    );
                                                }
                                                // 关键改进：单击即开画廊 / 灯箱预览！
                                                if rresp
                                                    .on_hover_text("单击在画廊放大预览")
                                                    .clicked()
                                                {
                                                    clicked_img = Some((
                                                        hash,
                                                        [
                                                            sz.x.round() as usize,
                                                            sz.y.round() as usize,
                                                        ],
                                                    ));
                                                }
                                            } else if state.failed_image_hashes.contains(&hash) {
                                                ui.label(mono_meta(
                                                    "(图片解码失败)",
                                                    type_scale::CAPTION,
                                                    tp.semantic_warn,
                                                ));
                                            } else {
                                                let (r, _) = ui.allocate_exact_size(
                                                    vec2(88.0, 62.0),
                                                    Sense::hover(),
                                                );
                                                if ui.is_rect_visible(r) {
                                                    request_chat_image_decode_if_room_fields(
                                                        ui.ctx(),
                                                        hash,
                                                        &im.data,
                                                        &state.failed_image_hashes,
                                                        &mut state.decoding_image_hashes,
                                                        &state.inflight_decode_threads,
                                                        &state.img_decode_tx,
                                                        state.image_cache_generation,
                                                    );
                                                    ui.painter().rect_filled(
                                                        r,
                                                        CornerRadius::same(8),
                                                        tp.bg_input,
                                                    );
                                                    ui.painter().text(
                                                        r.center(),
                                                        Align2::CENTER_CENTER,
                                                        "解码中...",
                                                        FontId::proportional(type_scale::CAPTION),
                                                        tp.text_muted,
                                                    );
                                                }
                                            }
                                        }
                                    });
                                }
                            });
                        })
                        .response;

                    // 4.5.1 克制右对齐用户气泡：CornerRadius {17, 17, 3, 17} + 2px 右侧薰衣草棱线 + 零投影零二次模糊
                    let _ = (bg, accent);
                    let u_fill_base = if cur_theme == ThemeId::IonTide && !tp.is_light {
                        Color32::from_rgb(0x14, 0x23, 0x46)
                    } else if is_editorial {
                        palette::mix_color(tp.surface_2, tp.accent_warm, 0.12, 242)
                    } else if tp.is_light {
                        palette::mix_color(tp.surface_2, tp.accent_secondary, 0.09, 240)
                    } else {
                        palette::mix_color(tp.surface_1, tp.accent_secondary, 0.12, 236)
                    };
                    let u_fill = palette::with_alpha(
                        u_fill_base,
                        (u_fill_base.a() as f32 * latest_entry_t).round() as u8,
                    );
                    let u_sweep = pin_sweep_for(&format!("u_msg_{idx}"));
                    let u_cr = if tp.use_chamfer {
                        CornerRadius::same(tp.chip_radius())
                    } else {
                        CornerRadius {
                            nw: 17,
                            ne: 17,
                            se: 3,
                            sw: 17,
                        }
                    };
                    let u_border = if u_sweep > 0.0 {
                        tp.semantic_ok
                    } else if cur_theme == ThemeId::IonTide && !tp.is_light {
                        Color32::from_rgba_unmultiplied(120, 155, 239, 36)
                    } else {
                        palette::with_alpha(tp.hairline, 125)
                    };
                    let right_edge_col = if *is_steer {
                        tp.semantic_warn
                    } else if cur_theme == ThemeId::IonTide && !tp.is_light {
                        Color32::from_rgba_unmultiplied(167, 154, 255, 140)
                    } else {
                        palette::with_alpha(tp.accent_secondary, 155)
                    };
                    let ur = resp.rect;
                    let right_bar = Rect::from_min_max(
                        pos2(ur.right() - 2.0, ur.top() + 8.0),
                        pos2(ur.right(), (ur.bottom() - 4.0).max(ur.top() + 10.0)),
                    );
                    ui.painter().set(
                        u_slot,
                        Shape::Vec(vec![
                            Shape::rect_filled(ur, u_cr, u_fill),
                            Shape::rect_stroke(ur, u_cr, Stroke::new(1.0_f32, u_border), StrokeKind::Inside),
                            Shape::rect_filled(right_bar, CornerRadius::same(1), right_edge_col),
                        ]),
                    );
                    bubble_rect = resp.rect;
                    bubble_hovered = resp.hovered();
                });

                // 紧贴用户气泡正下方右对齐渲染 [复制] [引用] 操作条，包裹统一连续热区，杜绝隔空与捉迷藏消失
                if !text.is_empty() {
                    let row_hovered = bubble_hovered
                        || is_message_hover_zone_hit(bubble_rect, prev_bar_rect, pointer_pos);
                    let (act_opt, bar_rect) = render_message_hover_actions_aligned(
                        ui,
                        &format!("u_hov_{idx}"),
                        row_hovered,
                        false,
                        true,
                        elapsed,
                    );
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(user_row_bar_rect_key, bar_rect));
                    let msg_key = format!("u_msg_{idx}");
                    if let Some(act) = act_opt {
                        match act {
                            MessageHoverAction::Copy => {
                                ui.ctx().copy_text(text.clone());
                                state.pending_companion_toast =
                                    Some(("已复制用户消息".to_string(), true));
                            }
                            MessageHoverAction::Quote => {
                                quote_req = Some(text.clone());
                            }
                            MessageHoverAction::Speak => {}
                            MessageHoverAction::Remember => {
                                if state.pin_picker_message_key.as_deref() == Some(msg_key.as_str())
                                {
                                    state.pin_picker_message_key = None;
                                } else {
                                    state.pin_picker_message_key = Some(msg_key.clone());
                                }
                            }
                        }
                    }
                    post_pin_render = Some((msg_key, text.clone(), true));
                }
            });
        }

        ChatEntry::Assistant {
            text,
            reasoning,
            reasoning_open,
            streaming,
            time,
        } => {
            let mut reasoning_open = *reasoning_open;
            // 若消息包含表格或代码块，自动放宽至 content_col_w (860px)，普通纯文本严守 760px 杂志列宽
            let has_wide_block = text.contains("```") || text.contains("\n|");
            let max_w = if has_wide_block {
                content_col_w
            } else {
                text_col_w
            };
            let role_col = if *streaming {
                tp.semantic_ok
            } else if cur_theme == ThemeId::ObsidianPrism {
                tp.accent_primary
            } else {
                tp.accent_secondary
            };

            // 4.5.1 全 16 主题助手正文彻底去气泡化（严守 LG-002：零边框、零 SdfSurfaceStyle 贴卡、零 L1StageBackdrop 模糊）
            let a_sweep = pin_sweep_for(&format!("a_msg_{idx}"));
            let card_resp = {
                let inner_r = Frame::NONE
                    .inner_margin(Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.set_max_width(max_w);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 7.0;
                            if is_editorial {
                                paint_celadon_diamond_mark(ui, 13.0, tp.accent_primary);
                                ui.label(serif_heading(
                                    "AgentSoul",
                                    type_scale::CAPTION + 1.0,
                                    tp.accent_primary,
                                ));
                            } else {
                                paint_themed_assistant_avatar(
                                    ui, &tp, cur_theme, role_col, *streaming, elapsed,
                                );
                                ui.label(bold_text(
                                    "AgentSoul",
                                    type_scale::CAPTION,
                                    tp.accent_highlight,
                                ));
                            }
                            if *streaming {
                                semantic_badge(ui, &tp, "流式生成中", tp.semantic_ok);
                            }
                            if let Some(t) = time.as_deref() {
                                ui.label(mono_meta(t, type_scale::CAPTION, tp.text_muted));
                            }
                        });

                        if !reasoning.is_empty() {
                            ui.add_space(6.0);
                            render_reasoning_collapsible(
                                ui,
                                &format!("reason_{idx}"),
                                &reasoning,
                                &mut reasoning_open,
                                *streaming,
                                elapsed,
                            );
                        }

                        ui.add_space(7.0);
                        if text.is_empty() && *streaming {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    RichText::new("正在组织回复")
                                        .size(type_scale::READING_BODY)
                                        .color(tp.text_muted),
                                );
                                let pulse = 0.28 + 0.72 * (elapsed * 4.6).sin().abs();
                                let (cr, _) =
                                    ui.allocate_exact_size(vec2(3.0, 15.0), Sense::hover());
                                ui.painter().rect_filled(
                                    cr,
                                    CornerRadius::same(1),
                                    palette::with_alpha(tp.accent_primary, (255.0 * pulse) as u8),
                                );
                            });
                        } else if !text.is_empty() {
                            render_markdown_body(ui, &format!("md_{idx}"), &text, elapsed);
                            if *streaming {
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    let pulse = 0.22 + 0.78 * (elapsed * 5.0).sin().abs();
                                    let (cr, _) =
                                        ui.allocate_exact_size(vec2(3.0, 15.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        cr,
                                        CornerRadius::same(1),
                                        palette::with_alpha(
                                            tp.accent_primary,
                                            (255.0 * pulse) as u8,
                                        ),
                                    );
                                    ui.label(mono_meta(
                                        "生成中...",
                                        type_scale::CAPTION,
                                        palette::with_alpha(tp.text_muted, (210.0 * pulse) as u8),
                                    ));
                                });
                            }
                        }
                    })
                    .response;
                if a_sweep > 0.0 && a_sweep < 1.0 {
                    let env = (a_sweep * std::f32::consts::PI).sin();
                    ui.painter().line_segment(
                        [
                            pos2(inner_r.rect.left() + 2.0, inner_r.rect.top() + 4.0),
                            pos2(inner_r.rect.left() + 2.0, inner_r.rect.bottom() - 4.0),
                        ],
                        Stroke::new(2.0_f32, palette::with_alpha(tp.semantic_ok, (220.0 * env) as u8)),
                    );
                }
                // 极淡底部分隔发丝线（轻呼吸留白，无框无糊）
                ui.painter().line_segment(
                    [
                        pos2(inner_r.rect.left() + 8.0, inner_r.rect.bottom() + 4.0),
                        pos2(inner_r.rect.right() - 8.0, inner_r.rect.bottom() + 4.0),
                    ],
                    Stroke::new(
                        0.65_f32,
                        palette::with_alpha(tp.hairline, if is_editorial { 145 } else { 58 }),
                    ),
                );
                inner_r
            };

            reasoning_open_update = Some(reasoning_open);

            // 悬停操作栏（复制 / 引用 / 朗读），统一连续热区 + 柔和常驻微显
            if !*streaming && !text.is_empty() {
                let ai_bar_rect_key = Id::new("a_hov_bar_rect").with(idx);
                let prev_ai_bar_rect = ui.ctx().data(|d| d.get_temp::<Rect>(ai_bar_rect_key));
                let pointer_pos = ui.ctx().input(|i| i.pointer.hover_pos());
                let ai_hovered = card_resp.hovered()
                    || is_message_hover_zone_hit(card_resp.rect, prev_ai_bar_rect, pointer_pos);
                let (act_opt, ai_bar_rect) = render_message_hover_actions_aligned(
                    ui,
                    &format!("a_hov_{idx}"),
                    ai_hovered,
                    true,
                    false,
                    elapsed,
                );
                ui.ctx()
                    .data_mut(|d| d.insert_temp(ai_bar_rect_key, ai_bar_rect));
                let msg_key = format!("a_msg_{idx}");
                if let Some(act) = act_opt {
                    match act {
                        MessageHoverAction::Copy => {
                            ui.ctx().copy_text(text.clone());
                            state.pending_companion_toast =
                                Some(("已复制助手回复全文".to_string(), true));
                        }
                        MessageHoverAction::Quote => {
                            quote_req = Some(text.clone());
                        }
                        MessageHoverAction::Speak => {
                            speak_req = Some(clean_reply_for_speech_or_whisper(&text, 240));
                        }
                        MessageHoverAction::Remember => {
                            if state.pin_picker_message_key.as_deref() == Some(msg_key.as_str()) {
                                state.pin_picker_message_key = None;
                            } else {
                                state.pin_picker_message_key = Some(msg_key.clone());
                            }
                        }
                    }
                }
                post_pin_render = Some((msg_key, text.clone(), false));
            }
        }

        ChatEntry::HmmPush {
            ptr,
            snippet,
            weight,
            topic_shifted,
        } => {
            let h_slot = ui.painter().add(Shape::Noop);
            let h_inner = Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    right: 11,
                    top: 7,
                    bottom: 7,
                })
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        semantic_badge(ui, &tp, "HMM 图脉冲线索", tp.accent_primary);
                        ui.label(mono_meta(
                            format!("{ptr} · w={weight:.2}"),
                            type_scale::CAPTION,
                            tp.text_secondary,
                        ));
                        if *topic_shifted {
                            semantic_badge(ui, &tp, "话题跃迁", tp.semantic_warn);
                        }
                    });
                    if !snippet.trim().is_empty() {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(truncate_chars(&snippet, 160))
                                .size(type_scale::CAPTION)
                                .color(tp.text_primary),
                        );
                    }
                });
            let hst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(palette::mix_color(
                    tp.surface_2,
                    tp.accent_primary,
                    0.08,
                    218,
                )),
                Some(tp.accent_primary),
                Some(tp.accent_primary),
                false,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                h_slot,
                h_inner.response.rect,
                &hst,
            );
        }

        ChatEntry::SystemNotice {
            kind,
            title,
            detail,
        } => {
            let col = match kind {
                NoticeKind::Success => tp.semantic_ok,
                NoticeKind::Warn => tp.semantic_warn,
                NoticeKind::Error => tp.semantic_err,
                NoticeKind::Info => tp.accent_secondary,
            };
            let n_slot = ui.painter().add(Shape::Noop);
            let n_inner = Frame::NONE
                .inner_margin(Margin {
                    left: 14,
                    right: 11,
                    top: 7,
                    bottom: 7,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        semantic_badge(ui, &tp, &title, col);
                        ui.add(
                            egui::Label::new(
                                RichText::new(detail)
                                    .size(type_scale::CAPTION)
                                    .color(tp.text_secondary),
                            )
                            .wrap(),
                        );
                    });
                });
            let nst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(palette::mix_color(tp.surface_1, col, 0.07, 222)),
                Some(col),
                Some(col),
                false,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(
                ui.painter(),
                n_slot,
                n_inner.response.rect,
                &nst,
            );
        }

        ChatEntry::ToolCall { .. } => {}
    }

    if let Some((msg_key, excerpt_src, align_right)) = post_pin_render {
        render_inline_pin_controls(
            ui,
            api,
            state,
            &msg_key,
            &excerpt_src,
            health_online,
            align_right,
        );
    }

    if let Some(reasoning_open) = reasoning_open_update {
        if let Some(ChatEntry::Assistant {
            reasoning_open: current,
            ..
        }) = state.messages.get_mut(idx)
        {
            *current = reasoning_open;
        }
    }

    (clicked_img, quote_req, speak_req)
}

fn render_model_picker_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.model_picker_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let w = (screen.width() - 48.0).clamp(320.0, 520.0);
    let pos = pos2(screen.center().x - w * 0.5, (screen.top() + 86.0).max(24.0));

    egui::Area::new(Id::new("workspace_model_picker"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(w);
            let m_slot = ui.painter().add(Shape::Noop);
            let m_inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "选择会话模型与思考强度",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            state.model_picker_open = false;
                        }
                        if interactive_chip(
                            ui,
                            &tp,
                            if state.sync_model_to_global {
                                "同步全局默认: 开"
                            } else {
                                "同步全局默认: 关"
                            },
                            state.sync_model_to_global,
                            tp.semantic_ok,
                        )
                        .on_hover_text("开启后，点选任意内置或自定义模型会同时设为全局默认，新会话自动沿用")
                        .clicked()
                        {
                            state.sync_model_to_global = !state.sync_model_to_global;
                        }
                    });
                });

                ui.add_space(8.0);
                let supports_r = state.current_model_supports_reasoning();
                ui.horizontal_wrapped(|ui| {
                    ui.label(bold_text("思考强度:", type_scale::CAPTION, tp.text_secondary));
                    for &(val, zh) in &REASONING_EFFORT_OPTIONS {
                        let active = state.effective_reasoning_effort() == val;
                        let disabled = supports_r == Some(false) && val != "off";
                        ui.add_enabled_ui(!disabled, |ui| {
                            if interactive_chip(ui, &tp, zh, active, tp.accent_primary).clicked() {
                                state.reasoning_effort = val.to_string();
                                state.commit_session_model_change(api);
                            }
                        });
                    }
                });

                ui.add_space(8.0);
                ScrollArea::vertical()
                    .id_salt("ws_model_picker_scroll")
                    .max_height(320.0)
                    .show(ui, |ui| {
                        let Some(catalog) = state.selectable_models.clone() else {
                            ui.label(
                                RichText::new(if state.models_loading {
                                    "正在读取可用模型目录..."
                                } else {
                                    "暂无可用模型目录"
                                })
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                            );
                            return;
                        };

                        for grp in &catalog.providers {
                            ui.label(bold_text(
                                &grp.name,
                                type_scale::CAPTION,
                                tp.accent_highlight,
                            ));
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(6.0, 5.0);
                                for m in &grp.models {
                                    let is_cur = state.selected_model.as_deref()
                                        == Some(m.model.as_str())
                                        && state
                                            .selected_provider
                                            .as_deref()
                                            .map(|p| p == m.provider)
                                            .unwrap_or(true);
                                    let lbl = if m.configured {
                                        m.name.clone()
                                    } else {
                                        format!("{} (未配)", m.name)
                                    };
                                    if interactive_chip(
                                        ui,
                                        &tp,
                                        &lbl,
                                        is_cur,
                                        if m.configured {
                                            tp.accent_secondary
                                        } else {
                                            tp.text_muted
                                        },
                                    )
                                    .clicked()
                                    {
                                        if m.configured {
                                            state.select_configured_model(
                                                m.provider.clone(),
                                                m.model.clone(),
                                                m.supports_reasoning,
                                            );
                                            state.commit_session_model_change(api);
                                            if state.sync_model_to_global
                                                || state.selected_session_id.is_none()
                                            {
                                                api.save_config(serde_json::json!({
                                                    "llm.provider": m.provider,
                                                    "llm.model": m.model,
                                                }));
                                            }
                                            state.model_picker_open = false;
                                        } else {
                                            state.pending_open_settings = Some((
                                                Some(m.provider.clone()),
                                                format!("请先为供应商 {} 配置 API Key", grp.name),
                                            ));
                                            state.model_picker_open = false;
                                        }
                                    }
                                }
                            });
                            ui.add_space(6.0);
                        }
                    });
            });
            let mst = SdfSurfaceStyle::from_theme(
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
                m_slot,
                m_inner.response.rect,
                &mst,
            );
        });
    let _ = elapsed;
}

fn render_preset_picker_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.preset_picker_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let w = (screen.width() - 48.0).clamp(320.0, 500.0);
    let pos = pos2(screen.center().x - w * 0.5, (screen.top() + 86.0).max(24.0));

    egui::Area::new(Id::new("workspace_preset_picker"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(w);
            let p_slot = ui.painter().add(Shape::Noop);
            let p_inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "切换会话运行预设 (Preset)",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            state.preset_picker_open = false;
                        }
                        if crate::ui_kit::micro_pill_button(
                            ui,
                            if state.presets_loading { "刷新中..." } else { "刷新" },
                            tp.accent_secondary,
                            false,
                        )
                        .clicked()
                            && !state.presets_loading
                        {
                            state.presets_loading = true;
                            api.fetch_harness_presets();
                        }
                    });
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "内置 5 套预设与自定义预设按会话即时生效；只读安全模式会强制禁用 PTC 与一切写工具。",
                    )
                    .size(type_scale::CAPTION)
                    .color(tp.text_muted),
                );
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("workspace_preset_picker_scroll")
                    .max_height(340.0)
                    .show(ui, |ui| {
                        if state.harness_presets.is_empty() {
                            ui.label(
                                RichText::new(if state.presets_loading {
                                    "正在读取 Harness Preset 目录..."
                                } else {
                                    "暂未获取到 Preset 列表，请点击右上角「刷新」重试。"
                                })
                                .size(type_scale::CAPTION)
                                .color(tp.text_muted),
                            );
                            return;
                        }

                        let presets = state.harness_presets.clone();
                        for p in &presets {
                            let is_active = state.active_preset_id == p.id;
                            let is_ro = p.is_readonly();
                            let card_col = if is_active {
                                if is_ro {
                                    tp.semantic_warn
                                } else {
                                    tp.accent_primary
                                }
                            } else if is_ro {
                                tp.semantic_warn
                            } else {
                                tp.accent_secondary
                            };
                            let fill = if is_active {
                                palette::mix_color(tp.surface_2, card_col, 0.14, 236)
                            } else {
                                palette::with_alpha(tp.surface_2, 206)
                            };
                            let resp = Frame::NONE
                                .fill(fill)
                                .stroke(Stroke::new(
                                    if is_active { 1.4_f32 } else { 1.0_f32 },
                                    palette::with_alpha(
                                        card_col,
                                        if is_active { 210 } else { 95 },
                                    ),
                                ))
                                .corner_radius(CornerRadius::same(if tp.use_chamfer { 3 } else { 9 }))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
                                        let disp_name = if p.name.trim().is_empty() {
                                            p.id.as_str()
                                        } else {
                                            p.name.as_str()
                                        };
                                        ui.label(bold_text(
                                            disp_name,
                                            type_scale::CAPTION,
                                            tp.text_primary,
                                        ));
                                        ui.label(mono_meta(
                                            &p.id,
                                            type_scale::CAPTION,
                                            tp.text_muted,
                                        ));
                                        if !p.badge.trim().is_empty() {
                                            semantic_badge(ui, &tp, &p.badge, card_col);
                                        }
                                        semantic_badge(
                                            ui,
                                            &tp,
                                            if p.builtin { "内置" } else { "自定义" },
                                            tp.text_secondary,
                                        );
                                        if is_ro {
                                            semantic_badge(ui, &tp, "只读安全", tp.semantic_warn);
                                        } else if p.ptc.enabled {
                                            semantic_badge(ui, &tp, "默认开 PTC", tp.semantic_ok);
                                        } else {
                                            semantic_badge(ui, &tp, "默认关 PTC", tp.text_muted);
                                        }
                                        if is_active {
                                            semantic_badge(ui, &tp, "当前生效", tp.accent_highlight);
                                        }
                                    });
                                    if !p.description.trim().is_empty() {
                                        ui.add_space(4.0);
                                        ui.label(
                                            RichText::new(truncate_chars(&p.description, 120))
                                                .size(type_scale::CAPTION)
                                                .color(tp.text_secondary),
                                        );
                                    }
                                })
                                .response
                                .interact(Sense::click());
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() && !state.preset_switching {
                                state.commit_preset_change(api, Some(p.id.clone()), None);
                                state.preset_picker_open = false;
                            }
                            ui.add_space(6.0);
                        }
                    });
            });
            let pst = SdfSurfaceStyle::from_theme(
                &tp,
                None,
                Some(tp.bg_glass_strong),
                Some(tp.accent_primary),
                None,
                true,
                None,
            );
            soul_gfx::paint_sdf_surface_into_slot(ui.painter(), p_slot, p_inner.response.rect, &pst);
        });
    let _ = elapsed;
}

fn render_prompt_preview_modal(ctx: &egui::Context, state: &mut ChatPanelState, elapsed: f32) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.prompt_modal_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let w = (screen.width() - 60.0).clamp(360.0, 680.0);
    let pos = pos2(screen.center().x - w * 0.5, (screen.top() + 72.0).max(24.0));

    egui::Area::new(Id::new("workspace_prompt_preview"))
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            ui.set_width(w);
            let p_slot = ui.painter().add(Shape::Noop);
            let p_inner = Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(
                        "系统提示词预览",
                        type_scale::SUBTITLE,
                        tp.text_primary,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if crate::ui_kit::micro_pill_button(ui, "关闭", tp.text_secondary, false)
                            .clicked()
                        {
                            state.prompt_modal_open = false;
                        }
                        if let Some(p) = &state.prompt_preview {
                            let copied = state.prompt_copied_until > elapsed;
                            if crate::ui_kit::micro_pill_button(
                                ui,
                                if copied { "已复制" } else { "复制全文" },
                                tp.accent_primary,
                                !copied,
                            )
                            .clicked()
                            {
                                ui.ctx().copy_text(p.head.clone());
                                state.prompt_copied_until = elapsed + 1.6;
                            }
                        }
                    });
                });
                ui.add_space(8.0);
                ScrollArea::vertical()
                    .id_salt("ws_prompt_preview_scroll")
                    .max_height(420.0)
                    .show(ui, |ui| {
                        if state.prompt_loading {
                            ui.label(mono_meta(
                                "正在读取系统提示词...",
                                type_scale::CAPTION,
                                tp.text_muted,
                            ));
                        } else if let Some(err) = &state.prompt_error {
                            ui.label(mono_meta(err, type_scale::CAPTION, tp.semantic_err));
                        } else if let Some(p) = &state.prompt_preview {
                            ui.label(mono_meta(&p.head, type_scale::CAPTION, tp.text_primary));
                        }
                    });
            });
            let pst = SdfSurfaceStyle::from_theme(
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
                p_slot,
                p_inner.response.rect,
                &pst,
            );
        });
}

fn render_image_lightbox_modal(ctx: &egui::Context, state: &mut ChatPanelState) {
    let tp = active_palette();
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        state.preview_lightbox = None;
        return;
    }
    let Some(lb) = state.preview_lightbox else {
        return;
    };
    let tex_info = match lb {
        ImageLightbox::Pending(idx) => state
            .pending_images
            .get(idx)
            .map(|p| (p.thumb.id(), p.thumb_size)),
        ImageLightbox::Message { hash, size } => {
            state.peek_cached_chat_texture(hash).map(|t| (t.id(), size))
        }
    };
    let Some((tex_id, sz)) = tex_info else {
        state.preview_lightbox = None;
        return;
    };

    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("workspace_image_lightbox"))
        .order(Order::Tooltip)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                rect,
                CornerRadius::ZERO,
                palette::with_alpha(tp.bg_deep, 210),
            );
            let max_w = (screen.width() * 0.86).max(200.0);
            let max_h = (screen.height() * 0.82).max(200.0);
            let iw = sz[0].max(1) as f32;
            let ih = sz[1].max(1) as f32;
            let scale = (max_w / iw).min(max_h / ih).min(1.5);
            let img_rect = Rect::from_center_size(screen.center(), vec2(iw * scale, ih * scale));
            paint_rounded_image(
                ui.painter(),
                img_rect,
                tex_id,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                12.0,
                Color32::WHITE,
            );
            ui.painter().rect_stroke(
                img_rect,
                CornerRadius::same(12),
                Stroke::new(1.5_f32, tp.accent_highlight),
                StrokeKind::Inside,
            );
            if resp.clicked() {
                state.preview_lightbox = None;
            }
        });
}

/// 将服务端 `/api/session/:id/frames` 历史帧转换为对话消息流与工具轨迹（完整保留纯图片消息帧）。
pub fn build_entries_from_frames(frames: &[SessionFrame]) -> (Vec<ChatEntry>, Vec<ToolTraceEntry>) {
    let mut entries: Vec<ChatEntry> = Vec::new();
    let mut traces: Vec<ToolTraceEntry> = Vec::new();

    for f in frames {
        let kind = f.frame_type.trim().to_ascii_lowercase();
        let time =
            f.t.as_str()
                .filter(|s| s.len() >= 16)
                .map(|s| s[11..16].to_string());

        match kind.as_str() {
            "user" => {
                let text = f.text.clone().unwrap_or_default();
                let imgs: Vec<UserImage> = f
                    .images
                    .iter()
                    .filter(|im| !im.data.trim().is_empty())
                    .map(|im| UserImage {
                        media_type: if im.media_type.trim().is_empty() {
                            "image/png".to_string()
                        } else {
                            im.media_type.clone()
                        },
                        data: im.data.clone(),
                        size: [0, 0],
                    })
                    .collect();
                if text.trim().is_empty() && imgs.is_empty() {
                    continue;
                }
                entries.push(ChatEntry::User {
                    text,
                    time,
                    is_steer: false,
                    images: imgs,
                });
            }
            "assistant" | "reply" | "text" => {
                let text = f.text.clone().unwrap_or_default();
                let reasoning = f.reasoning.clone().unwrap_or_default();
                if text.trim().is_empty() && reasoning.trim().is_empty() {
                    continue;
                }
                entries.push(ChatEntry::Assistant {
                    text,
                    reasoning,
                    reasoning_open: false,
                    streaming: false,
                    time,
                });
            }
            "tool" | "tool_call" => {
                let name = f.name.clone().unwrap_or_else(|| "tool".to_string());
                let args_s = f
                    .args
                    .as_ref()
                    .map(|v| summarize_json(v, 240))
                    .unwrap_or_default();
                entries.push(ChatEntry::ToolCall {
                    call_id: f.call_id.clone(),
                    name: name.clone(),
                    args_summary: args_s.clone(),
                    result_summary: None,
                    ok: None,
                    parallel: false,
                    expanded: false,
                });
                traces.push(ToolTraceEntry {
                    call_id: f.call_id.clone(),
                    name,
                    summary: truncate_chars(&args_s, 72),
                    ok: None,
                    parallel: false,
                });
            }
            "tool_result" => {
                let name = f.name.clone().unwrap_or_else(|| "tool".to_string());
                let content = f
                    .content
                    .as_ref()
                    .map(|v| {
                        if let Some(s) = v.as_str() {
                            s.to_string()
                        } else {
                            summarize_json(v, 900)
                        }
                    })
                    .or_else(|| f.text.clone())
                    .unwrap_or_default();
                let summary = truncate_chars(content.trim(), 900);
                let ok_val = f.ok.unwrap_or_else(|| {
                    if let Some(obj) = f.content.as_ref().and_then(|v| v.as_object()) {
                        if let Some(b) = obj.get("ok").and_then(|v| v.as_bool()) {
                            return b;
                        }
                        if obj
                            .get("error")
                            .and_then(|v| v.as_str())
                            .is_some_and(|s| !s.trim().is_empty())
                        {
                            return false;
                        }
                    }
                    true
                });
                let mut matched = false;
                for e in entries.iter_mut().rev() {
                    if let ChatEntry::ToolCall {
                        call_id,
                        name: tname,
                        result_summary,
                        ok,
                        ..
                    } = e
                    {
                        if (f.call_id.is_some() && *call_id == f.call_id)
                            || (f.call_id.is_none() && *tname == name && ok.is_none())
                        {
                            *result_summary = Some(summary.clone());
                            *ok = Some(ok_val);
                            matched = true;
                            break;
                        }
                    }
                }
                if !matched {
                    entries.push(ChatEntry::ToolCall {
                        call_id: f.call_id.clone(),
                        name: name.clone(),
                        args_summary: String::new(),
                        result_summary: Some(summary.clone()),
                        ok: Some(ok_val),
                        parallel: false,
                        expanded: false,
                    });
                }
                if let Some(tr) = traces
                    .iter_mut()
                    .rev()
                    .find(|t| (f.call_id.is_some() && t.call_id == f.call_id) || t.name == name)
                {
                    tr.ok = Some(ok_val);
                    if !summary.is_empty() {
                        tr.summary = truncate_chars(&summary, 72);
                    }
                }
            }
            _ => {}
        }
    }

    if traces.len() > 24 {
        traces.drain(0..traces.len() - 24);
    }
    (entries, traces)
}

fn summarize_json(val: &Value, max_chars: usize) -> String {
    if val.is_null() {
        return String::new();
    }
    let raw = serde_json::to_string(val).unwrap_or_default();
    truncate_chars(&raw, max_chars)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let head: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{head}...")
    } else {
        head
    }
}

fn reasoning_effort_label(val: &str) -> &'static str {
    match val.trim().to_ascii_lowercase().as_str() {
        "off" => "关闭",
        "low" => "轻",
        "medium" => "均",
        "high" => "深",
        "max" => "极",
        _ => "均",
    }
}

/// 融合服务端 `/api/context/vitals`、SSE/引擎 `CacheTelemetrySnapshot` 与右翼 Powertools 实时 `context` Quota，
/// 确保流式生成期间与右翼「上下文占用」始终 100% 同源一致，杜绝「右翼已显示 77.17K、下方仍显示肺活量 0%」的脱节。
pub(crate) fn resolve_effective_context_vitals(
    selected_session_id: Option<&str>,
    base_vitals: Option<&ContextVitalsResponse>,
    cache_snap: Option<&CacheTelemetrySnapshot>,
    live_context_quota: Option<(Option<&str>, &crate::powertools::models::QuotaItem)>,
    streaming: bool,
) -> Option<ContextVitalsResponse> {
    let cur_sid = selected_session_id.map(str::trim).filter(|s| !s.is_empty());

    let session_compatible = |candidate: Option<&str>| -> bool {
        match (candidate.map(str::trim).filter(|s| !s.is_empty()), cur_sid) {
            (Some(cand), Some(cur)) => cand == cur,
            _ => true,
        }
    };

    let base_valid = base_vitals
        .filter(|v| v.ok && v.window_tokens > 0 && session_compatible(v.session_id.as_deref()));

    let pt_quota = live_context_quota.and_then(|(live_sid, q)| {
        if session_compatible(live_sid) {
            Some(q)
        } else {
            None
        }
    });

    let pt_used: Option<u64> = pt_quota
        .and_then(|q| q.used)
        .filter(|u| u.is_finite() && *u > 0.0)
        .map(|u| u.round() as u64);
    let pt_limit: Option<u64> = pt_quota
        .and_then(|q| q.limit)
        .filter(|l| l.is_finite() && *l > 0.0)
        .map(|l| l.round() as u64);
    let pt_ratio: Option<f64> = pt_quota
        .and_then(crate::powertools::sidebar::quota_ratio)
        .filter(|r| r.is_finite() && *r > 0.0)
        .map(|r| r.clamp(0.0, 1.0));

    let cache_used: Option<u64> = cache_snap.and_then(|s| {
        if s.total_context_tokens > 0 {
            Some(s.total_context_tokens)
        } else if let Some(inp) = s.input_tokens.filter(|&v| v > 0) {
            Some(inp)
        } else {
            s.six_slot_breakdown
                .as_ref()
                .map(|b| b.total_tokens())
                .filter(|&v| v > 0)
        }
    });
    let cache_window: Option<u64> =
        cache_snap.and_then(|s| (s.budget_tokens > 0).then_some(s.budget_tokens));
    let cache_ratio: Option<f64> = cache_snap.and_then(|s| {
        (s.watermark_ratio.is_finite() && s.watermark_ratio > 0.0)
            .then_some(s.watermark_ratio.clamp(0.0, 1.0))
    });

    let live_used = pt_used.unwrap_or(0).max(cache_used.unwrap_or(0));
    let live_ratio = match (pt_ratio, cache_ratio) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let mut out = if let Some(base) = base_valid {
        base.clone()
    } else if live_used > 0 || live_ratio.is_some() {
        let win = pt_limit.or(cache_window).unwrap_or(131_072);
        ContextVitalsResponse {
            ok: true,
            session_id: cur_sid.map(str::to_string),
            model: pt_quota
                .and_then(|q| q.model.clone())
                .or_else(|| cache_snap.and_then(|s| s.model.clone())),
            context_window_source: if pt_limit.is_some() {
                "powertools-live".to_string()
            } else if cache_window.is_some() {
                "turn-budget".to_string()
            } else {
                "default".to_string()
            },
            estimated_tokens: 0,
            window_tokens: win,
            frame_count: 0,
            max_frames: 0,
            usage_ratio: 0.0,
            watermark: crate::models::ContextWatermarkSpec {
                warn: 0.65,
                alert: 0.80,
                emergency: 0.92,
                compact: 0.72,
            },
            level: "ok".to_string(),
            error: None,
            ..Default::default()
        }
    } else {
        return None;
    };

    // 若服务端回包缺少有效窗口，使用实时遥测窗口补齐
    if out.window_tokens == 0 {
        out.window_tokens = pt_limit.or(cache_window).unwrap_or(131_072);
    }

    // 在流式生成期间、静态 vitals 为 0、或同会话实时遥测高于静态快照时，实时同步占用与水位
    let should_apply_live = streaming
        || (out.estimated_tokens == 0 && (live_used > 0 || live_ratio.is_some()))
        || live_used > out.estimated_tokens;

    if should_apply_live {
        if live_used > out.estimated_tokens {
            out.estimated_tokens = live_used;
        }
        let mut next_ratio = if out.window_tokens > 0 && out.estimated_tokens > 0 {
            (out.estimated_tokens as f64 / out.window_tokens as f64).clamp(0.0, 1.0)
        } else {
            out.usage_ratio.clamp(0.0, 1.0)
        };
        if let Some(lr) = live_ratio {
            if out.estimated_tokens == 0 || pt_limit.is_none() {
                next_ratio = next_ratio.max(lr);
            }
        }
        if next_ratio > out.usage_ratio || out.estimated_tokens > 0 {
            out.usage_ratio = next_ratio;
            let warn_th = if out.watermark.warn > 0.0 {
                out.watermark.warn
            } else {
                0.65
            };
            let alert_th = if out.watermark.alert > 0.0 {
                out.watermark.alert
            } else {
                0.80
            };
            let emer_th = if out.watermark.emergency > 0.0 {
                out.watermark.emergency
            } else {
                0.92
            };
            out.level = if out.usage_ratio >= emer_th {
                "emergency".to_string()
            } else if out.usage_ratio >= alert_th {
                "alert".to_string()
            } else if out.usage_ratio >= warn_th {
                "warn".to_string()
            } else {
                "ok".to_string()
            };
        }
    }

    Some(out)
}

#[cfg(test)]
mod context_vitals_sync_tests {
    use super::*;
    use crate::models::ContextWatermarkSpec;
    use crate::powertools::models::QuotaItem;

    fn make_base_vitals(sid: &str, est: u64, win: u64) -> ContextVitalsResponse {
        ContextVitalsResponse {
            ok: true,
            session_id: Some(sid.to_string()),
            model: Some("deepseek-chat".to_string()),
            context_window_source: "model-catalog".to_string(),
            estimated_tokens: est,
            window_tokens: win,
            frame_count: 12,
            max_frames: 200,
            usage_ratio: if win > 0 {
                est as f64 / win as f64
            } else {
                0.0
            },
            watermark: ContextWatermarkSpec {
                warn: 0.65,
                alert: 0.80,
                emergency: 0.92,
                compact: 0.72,
            },
            level: "ok".to_string(),
            error: None,
            ..Default::default()
        }
    }

    #[test]
    fn merges_powertools_live_77k_when_static_vitals_is_zero() {
        // 复现真机痛点：/api/context/vitals 暂报 0%，右翼 Powertools 已有 77.17K / 131072
        let base = make_base_vitals("sess-1", 0, 131_072);
        let q = QuotaItem {
            key: "context".to_string(),
            used: Some(77_170.0),
            limit: Some(131_072.0),
            pct: Some(58.88),
            level: "ok".to_string(),
            ..Default::default()
        };
        let eff = resolve_effective_context_vitals(
            Some("sess-1"),
            Some(&base),
            None,
            Some((Some("sess-1"), &q)),
            true,
        )
        .expect("must produce merged vitals");
        assert_eq!(eff.estimated_tokens, 77_170);
        assert!((eff.usage_ratio - (77_170.0 / 131_072.0)).abs() < 1e-4);
        assert_eq!((eff.usage_ratio * 100.0).round() as u32, 59);
    }

    #[test]
    fn synthesizes_vitals_from_stream_cache_telemetry_and_escalates_level() {
        let snap = CacheTelemetrySnapshot {
            total_context_tokens: 110_000,
            budget_tokens: 131_072,
            watermark_ratio: 110_000.0 / 131_072.0,
            ..Default::default()
        };
        let eff =
            resolve_effective_context_vitals(Some("sess-stream"), None, Some(&snap), None, true)
                .expect("must synthesize from live cache telemetry");
        assert_eq!(eff.estimated_tokens, 110_000);
        assert_eq!(eff.window_tokens, 131_072);
        assert_eq!(eff.level, "alert");
    }

    #[test]
    fn ignores_mismatched_session_vitals_and_quota() {
        let stale_base = make_base_vitals("sess-old", 90_000, 131_072);
        let stale_q = QuotaItem {
            key: "context".to_string(),
            used: Some(80_000.0),
            limit: Some(131_072.0),
            pct: Some(61.0),
            ..Default::default()
        };
        let eff = resolve_effective_context_vitals(
            Some("sess-new"),
            Some(&stale_base),
            None,
            Some((Some("sess-old"), &stale_q)),
            false,
        );
        assert!(eff.is_none(), "不同会话的旧数据不得串台显示");
    }
}

#[cfg(test)]
mod ion_delivery_tests {
    use super::*;
    use crate::models::{SessionCreateResponse, SessionHeader};

    fn pending_photo() -> PendingImage {
        let context = egui::Context::default();
        let thumb = context.load_texture(
            "synthetic",
            egui::ColorImage::new([1, 1], Color32::WHITE),
            Default::default(),
        );
        PendingImage {
            media_type: "image/png".into(),
            data: "fixture".into(),
            thumb,
            raw_bytes_len: 7,
            thumb_size: [1, 1],
        }
    }

    #[test]
    fn responsive_workspace_uses_three_width_bands_and_preserves_preferences() {
        let mut state = ChatPanelState::default();
        state.inspector.open = true;
        state.left_rail_open = true;
        state.compact_layout = true;
        state.compact_inspector = true;
        let wide = state.panel_targets(1280., 8.);
        assert!(wide.0 > 0. && wide.1 > 0.);
        let mid = state.panel_targets(1100., 8.);
        assert_eq!(mid.0, 0.);
        assert!(mid.1 >= 300. && 1100. - mid.1 - 8. >= 520.);
        assert_eq!(state.panel_targets(959., 8.), (0.0, 0.0));
        assert!(state.inspector_is_visible());
        state.toggle_inspector();
        assert_eq!(state.panel_targets(1100., 8.).1, 0.);
        assert_eq!(wide, state.panel_targets(1280., 8.));
    }

    #[test]
    fn queue_follows_session_and_keeps_original_attachments() {
        let mut state = ChatPanelState::default();
        state.selected_session_id = Some("other".into());
        state.add_turn_to_queue("mine".into(), "one".into(), vec![pending_photo()]);
        state.add_turn_to_queue("mine".into(), "two".into(), vec![]);
        state.pending_images.push(pending_photo());
        assert!(state.take_turn_for_active_session().is_none());
        state.selected_session_id = Some("mine".into());
        state.viewing_archived_session = Some(SessionMeta::default());
        assert!(state.take_turn_for_active_session().is_none());
        state.viewing_archived_session = None;
        state.streaming = true;
        assert!(state.take_turn_for_active_session().is_none());
        state.streaming = false;
        let (sid, t) = state.take_turn_for_active_session().unwrap();
        assert_eq!(
            (sid.as_str(), t.text.as_str(), t.images.len()),
            ("mine", "one", 1)
        );
        let (_, t) = state.take_turn_for_active_session().unwrap();
        assert_eq!((t.text.as_str(), t.images.len()), ("two", 0));
        assert_eq!(state.pending_images.len(), 1);
        assert!(state.turn_queues.is_empty());
    }

    #[test]
    fn first_message_waits_for_its_own_receipt_even_when_another_session_opens() {
        let mut state = ChatPanelState::default();
        state.pending_first_message = Some("first".into());
        state.first_images = vec![pending_photo()];
        state.selected_session_id = Some("existing".into());
        assert!(state.take_turn_for_active_session().is_none());
        let _ = state.apply_ext_event(&ApiExtEvent::SessionCreated(Ok(SessionCreateResponse {
            ok: Some(true),
            session: Some(SessionHeader {
                id: "created".into(),
                ..Default::default()
            }),
            error: None,
        })));
        assert_eq!(state.selected_session_id.as_deref(), Some("existing"));
        assert!(state.take_turn_for_active_session().is_none());
        assert!(state.sessions.iter().any(|s| s.id == "created"));
        state.selected_session_id = Some("created".into());
        let (sid, turn) = state.take_turn_for_active_session().unwrap();
        assert_eq!(
            (sid.as_str(), turn.text.as_str(), turn.images.len()),
            ("created", "first", 1)
        );
    }

    #[test]
    fn failed_creation_and_welcome_actions_keep_drafts_local() {
        use crate::ion::WelcomeAction;
        let mut state = ChatPanelState::default();
        state.pending_first_message = Some("old".into());
        state.input_text = "new".into();
        state.first_images = vec![pending_photo()];
        state.first_workspace = Some(None);
        let _ = state.apply_ext_event(&ApiExtEvent::SessionCreated(Ok(SessionCreateResponse {
            ok: Some(false),
            session: None,
            error: None,
        })));
        assert_eq!(state.input_text, "old\nnew");
        assert_eq!(state.pending_images.len(), 1);
        assert!(!state.needs_workspace_choice());
        state.ion_start(WelcomeAction::Recall);
        assert_eq!(
            state.take_pending_cross_nav(),
            Some(WorkspaceCrossNav::OpenEchoObservatory)
        );
        state.ion_start(WelcomeAction::Diagnostics);
        assert_eq!(
            state.take_pending_cross_nav(),
            Some(WorkspaceCrossNav::OpenKernelDiagnostics)
        );
        state.ion_start(WelcomeAction::Plan);
        assert_eq!(state.input_text, "old\nnew");
        state.input_text.clear();
        state.ion_start(WelcomeAction::Plan);
        assert!(state.input_text.contains("待办"));
        assert_eq!(state.pending_images.len(), 1);
        assert!(!state.streaming && state.turn_queues.is_empty() && !state.create_session_busy);
    }
}

#[cfg(test)]
mod tide_arc_welcome_click_tests {
    use super::{
        compute_tide_split_prompt_rects, compute_welcome_hero_target_height,
        compute_widescreen_prompt_rects, render_tide_arc_welcome_hero,
        should_show_scroll_to_bottom_pill,
    };
    use crate::api::ApiHub;
    use crate::chat_panel::ChatPanelState;
    use crate::theme::{active_theme, set_active_theme, ThemeId};
    use egui::{pos2, vec2, Context, Event, Frame, PointerButton, RawInput, Rect};

    fn raw_frame(events: Vec<Event>) -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0))),
            events,
            ..RawInput::default()
        }
    }

    fn render_welcome(ctx: &Context, api: &ApiHub, state: &mut ChatPanelState, theme: ThemeId) {
        let _ = ctx.run(raw_frame(Vec::new()), |ctx| {
            set_active_theme(theme);
            egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                render_tide_arc_welcome_hero(ui, api, state, None, 1200.0);
            });
        });
    }

    fn click_welcome_prompt(
        ctx: &Context,
        api: &ApiHub,
        state: &mut ChatPanelState,
        theme: ThemeId,
        pos: egui::Pos2,
    ) {
        for pressed in [true, false] {
            let _ = ctx.run(
                raw_frame(vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]),
                |ctx| {
                    set_active_theme(theme);
                    egui::CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                        render_tide_arc_welcome_hero(ui, api, state, None, 1200.0);
                    });
                },
            );
        }
    }

    #[test]
    fn headless_pointer_clicks_fill_each_tide_arc_welcome_prompt() {
        let prev_theme = active_theme();
        let api = ApiHub::new("http://127.0.0.1:1".to_string(), None)
            .expect("loopback API client should initialize without opening a GUI");

        // 1. TideLetterR2 经典左右分栏（3 张纵向斜切卡）
        set_active_theme(ThemeId::TideLetterR2);
        let ctx_tide = Context::default();
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 560.0));
        let copy_rect = Rect::from_min_max(
            pos2(bounds.width() * 0.54 + 18.0, bounds.top()),
            pos2(bounds.right() - 4.0, bounds.bottom()),
        );
        let tide_cards_top = (bounds.height() * 0.06).clamp(14.0, 34.0) + 8.0 + 46.0 + 34.0 + 26.0;
        let tide_rects = compute_tide_split_prompt_rects(copy_rect, tide_cards_top);
        let mut received_tide = Vec::new();
        for rect in tide_rects {
            assert!(rect.bottom() <= bounds.bottom());
            let mut state = ChatPanelState::default();
            state.create_session_busy = true;
            state.left_rail_ui.draft_workspace_choice = Some(None);
            render_welcome(&ctx_tide, &api, &mut state, ThemeId::TideLetterR2);
            click_welcome_prompt(
                &ctx_tide,
                &api,
                &mut state,
                ThemeId::TideLetterR2,
                rect.center(),
            );
            received_tide.push(
                state
                    .pending_first_message
                    .clone()
                    .expect("each TideLetterR2 welcome prompt should queue a message"),
            );
        }
        assert_eq!(received_tide.len(), 3);
        assert!(received_tide[0] != received_tide[1] && received_tide[1] != received_tide[2]);

        // 2. 非 TideLetterR2 宽屏剧照 + 下方横向 3 列快捷启程卡
        set_active_theme(ThemeId::NeoCeladonEditorial);
        let ctx_wide = Context::default();
        let banner_h = (bounds.height() * 0.46).clamp(150.0, 258.0);
        let gap_mid = (bounds.height() * 0.032).clamp(10.0, 16.0);
        let header_h = (bounds.height() * 0.115).clamp(38.0, 48.0);
        let gap_cards = (bounds.height() * 0.025).clamp(8.0, 12.0);
        let wide_rects =
            compute_widescreen_prompt_rects(bounds, 1.0 + banner_h + gap_mid + header_h + gap_cards);
        let mut received_wide = Vec::new();
        for rect in wide_rects {
            assert!(rect.bottom() <= bounds.bottom());
            let mut state = ChatPanelState::default();
            state.create_session_busy = true;
            state.left_rail_ui.draft_workspace_choice = Some(None);
            render_welcome(&ctx_wide, &api, &mut state, ThemeId::NeoCeladonEditorial);
            click_welcome_prompt(
                &ctx_wide,
                &api,
                &mut state,
                ThemeId::NeoCeladonEditorial,
                rect.center(),
            );
            received_wide.push(
                state
                    .pending_first_message
                    .clone()
                    .expect("each widescreen welcome prompt should queue a message"),
            );
        }
        assert_eq!(received_wide.len(), 3);
        assert!(received_wide[0] != received_wide[1] && received_wide[1] != received_wide[2]);

        set_active_theme(prev_theme);
    }

    #[test]
    fn empty_session_suppresses_scroll_to_bottom_and_adapts_welcome_height() {
        // 空会话即使存在残留滚动偏移，也绝不显示「回到底部」浮钮压住欢迎图
        assert!(!should_show_scroll_to_bottom_pill(false, true, 160.0));
        assert!(!should_show_scroll_to_bottom_pill(false, true, 25.0));
        // 非空会话且向上滚动超出阈值时才显示
        assert!(should_show_scroll_to_bottom_pill(true, true, 64.0));
        assert!(!should_show_scroll_to_bottom_pill(true, false, 64.0));
        assert!(!should_show_scroll_to_bottom_pill(true, true, 16.0));

        // 欢迎区响应式高度必须严格落入 [340, 560]，确保 3 张启程卡在紧凑/高屏视口均完整可见
        assert_eq!(compute_welcome_hero_target_height(240.0), 340.0);
        assert_eq!(compute_welcome_hero_target_height(450.0), 450.0);
        assert_eq!(compute_welcome_hero_target_height(920.0), 560.0);
        assert_eq!(compute_welcome_hero_target_height(f32::INFINITY), 480.0);

        for h in [340.0_f32, 420.0, 560.0] {
            let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, h));
            let banner_h = (h * 0.46).clamp(150.0, 258.0);
            let gap_mid = (h * 0.032).clamp(10.0, 16.0);
            let header_h = (h * 0.115).clamp(38.0, 48.0);
            let gap_cards = (h * 0.025).clamp(8.0, 12.0);
            let wide_rects = compute_widescreen_prompt_rects(
                bounds,
                1.0 + banner_h + gap_mid + header_h + gap_cards,
            );
            for (idx, r) in wide_rects.iter().enumerate() {
                assert!(
                    r.bottom() <= bounds.bottom() + 0.5,
                    "h={h} card {idx} bottom {:.1} exceeded bounds {:.1}",
                    r.bottom(),
                    bounds.bottom()
                );
            }
        }
    }
}

#[cfg(test)]
mod virtual_message_layout_tests {
    use super::*;

    #[test]
    fn two_thousand_variable_height_messages_only_select_a_small_visible_window() {
        let messages = (0..2000)
            .map(|index| ChatEntry::Assistant {
                text: "x".repeat((index % 240) + 1),
                reasoning: String::new(),
                reasoning_open: false,
                streaming: false,
                time: None,
            })
            .collect::<Vec<_>>();
        let mut layout = MessageFlowLayout::default();
        layout.sync(&messages, &HashMap::new(), Some("session-a"), 2000, 720.0, ThemeId::default());
        let mid_offset = layout.heights.prefix_sum(1000) + 12.0;
        let visible = layout.visible_range(mid_offset, 640.0, 4);
        assert!(visible.start <= 1000 && visible.end > 1000);
        assert!(visible.len() < 80, "visible range unexpectedly large: {visible:?}");
        assert_eq!(layout.items.len(), 2000);

        let expected_prefix = layout.heights.values.iter().take(1000).sum::<f32>();
        assert!((layout.heights.prefix_sum(1000) - expected_prefix).abs() < 0.1);
    }

    #[test]
    fn measured_height_updates_keep_the_scrolled_anchor_stable() {
        let mut heights = FenwickHeightIndex::default();
        heights.reset((0..2000).map(|index| 40.0 + (index % 11) as f32 * 7.0));
        let anchor = 1200usize;
        let mut scroll_offset = heights.prefix_sum(anchor) + 15.0;
        let mut correction = 0.0;
        for index in 0..anchor {
            correction += heights.set(index, heights.values[index] + 3.0);
        }
        scroll_offset += correction;
        let new_anchor_screen_y = heights.prefix_sum(anchor) + 15.0 - scroll_offset;
        assert!(new_anchor_screen_y.abs() < 0.1);
    }
}

#[cfg(test)]
mod workspace_v45_core_tests {
    use super::*;
    use crate::models::HarnessSteerResponse;

    #[test]
    fn three_band_responsive_auto_collapses_left_and_triggers_fullpage_review() {
        let mut state = ChatPanelState::default();
        state.left_rail_open = true;
        state.inspector.open = false;

        // 1. 960..1279px with right inspector closed: left rail stays available
        let mid_no_right = state.panel_targets(1100.0, 8.0);
        assert!(mid_no_right.0 > 0.0);
        assert_eq!(mid_no_right.1, 0.0);
        assert!(!state.should_use_fullpage_review(1100.0, 8.0));

        // 2. 960..1279px with right inspector opened: auto-collapses left rail
        state.inspector.open = true;
        state.compact_layout = true;
        state.compact_inspector = true;
        let mid_with_right = state.panel_targets(1100.0, 8.0);
        assert_eq!(mid_with_right.0, 0.0);
        assert!(mid_with_right.1 >= 320.0);

        // 3. When center < 520px in 960..1279px, automatically switches to fullpage review
        state.inspector.width = 480.0;
        assert!(state.should_use_fullpage_review(980.0, 8.0));

        // 4. < 960px narrow band switches single-page stack without touching unsent draft
        state.input_text = "保留中的窄屏草稿".to_string();
        state.narrow_page = NarrowWorkspacePage::Artifacts;
        state.narrow_page = NarrowWorkspacePage::List;
        state.narrow_page = NarrowWorkspacePage::Chat;
        assert_eq!(state.input_text, "保留中的窄屏草稿");
    }

    #[test]
    fn switching_sessions_preserves_and_restores_per_session_drafts_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "as-ws-draft-iso-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let api = ApiHub::new("http://127.0.0.1:1".to_string(), None).unwrap();
        let mut state = ChatPanelState::default();
        state.prefs_dir = Some(dir.clone());
        state.selected_session_id = Some("sess-a".into());
        state.input_text = "甲组未发草稿".into();

        state.select_session(&api, "sess-b".into());
        assert_eq!(state.input_text, "");
        state.input_text = "乙组未发草稿".into();

        state.select_session(&api, "sess-a".into());
        assert_eq!(state.input_text, "甲组未发草稿");

        // Reload from disk verifies atomic persistence across restarts
        let reloaded = WorkspaceProjectIndex::load(&dir).unwrap();
        assert_eq!(reloaded.load_draft("sess-a"), "甲组未发草稿");
        assert_eq!(reloaded.load_draft("sess-b"), "乙组未发草稿");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn steering_receipt_transitions_on_steer_applied_and_failure_preserves_draft() {
        let mut state = ChatPanelState::default();
        state.workspace_group_filter = "丙组".into();
        state.composer_ui.steering_state.mark_pending(
            "丙组",
            "只改丙，让人物看向对方",
            "ts-1",
        );
        assert_eq!(
            state.composer_ui.steering_state.display_status().as_deref(),
            Some("已发给 丙组，正在等它接收…")
        );

        // SteerApplied ack flips receipt to "<目标> 已收到"
        let _ = state.apply_turn_stream_event_foreground(&TurnStreamEvent::SteerApplied {
            count: 1,
            texts: vec!["只改丙，让人物看向对方".into()],
            step: Some(3),
        });
        assert_eq!(
            state.composer_ui.steering_state.display_status().as_deref(),
            Some("丙组 已收到")
        );

        // Failed TurnSteer transitions to Failed and preserves draft
        state
            .composer_ui
            .steering_state
            .mark_pending("丙组", "补充细节", "ts-2");
        let _ = state.apply_ext_event(&ApiExtEvent::TurnSteer(Ok(HarnessSteerResponse {
            ok: false,
            queue_depth: None,
            error: Some("服务离线".into()),
            ..Default::default()
        })));
        assert_eq!(
            state.composer_ui.steering_state.display_status().as_deref(),
            Some("发给 丙组 失败：服务离线")
        );
        let (_, retry_draft) = state
            .composer_ui
            .steering_state
            .take_retry_payload()
            .expect("retry draft must be preserved");
        assert_eq!(retry_draft, "补充细节");
    }

    #[test]
    fn inline_remember_note_pins_persists_and_unpins_cleanly() {
        let dir = std::env::temp_dir().join(format!(
            "as-ws-pin-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut state = ChatPanelState::default();
        state.prefs_dir = Some(dir.clone());
        let pinned = state.project_index.pin_memory_note(
            "a_msg_2".into(),
            "保留两人视线交流的感觉".into(),
            MemoryScope::ThisProject,
            "sess-yi".into(),
            Some("proj-1".into()),
            Some("round-1".into()),
            String::new(),
        );
        state.persist_project_index();

        let reloaded = WorkspaceProjectIndex::load(&dir).unwrap();
        let found = reloaded
            .find_pinned_note("sess-yi", "a_msg_2")
            .expect("pinned note must persist");
        assert_eq!(found.scope, MemoryScope::ThisProject);

        assert!(state.project_index.unpin_memory_note(&pinned.id));
        state.persist_project_index();
        let reloaded2 = WorkspaceProjectIndex::load(&dir).unwrap();
        assert!(reloaded2.find_pinned_note("sess-yi", "a_msg_2").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn v450_huanqi_and_compact_events_never_show_fake_green_or_raw_reason_on_fidelity_block() {
        let mut state = ChatPanelState::default();

        // 1. POST /api/context/huanqi returning ok:true, compacted:false, skippedReason:fidelity-blocked
        let ctx_payload = r#"{
            "ok": true,
            "sessionId": "s-demo",
            "compacted": false,
            "wouldCommit": false,
            "skipped": true,
            "skippedReason": "fidelity-blocked",
            "savedTokens": 0,
            "reason": "desktop-vitals-bar",
            "message": "换气未保存：保真保护拦截（关键条件原文缺失），本次释放 0 tokens",
            "fidelityBlockDetails": {
                "blocked": true,
                "reasons": ["condition_missing"],
                "missingObligationCount": 2,
                "missingObligationSeqs": [3, 9]
            }
        }"#;
        let parsed_ctx: crate::models::ContextHuanqiResponse =
            serde_json::from_str(ctx_payload).expect("ContextHuanqiResponse parse");
        assert!(parsed_ctx.ok && !parsed_ctx.compacted);
        assert_eq!(parsed_ctx.skipped_reason.as_deref(), Some("fidelity-blocked"));
        assert!(parsed_ctx.error.is_none(), "message must not alias into error");
        let (msg1, green1) = state
            .apply_ext_event(&ApiExtEvent::ContextHuanqi(Ok(parsed_ctx)))
            .expect("must emit toast");
        assert!(!green1, "fidelity-blocked must NEVER emit a green toast");
        assert!(msg1.contains("保真") && msg1.contains("0 tokens"));
        assert!(!msg1.contains("通畅"), "must not claim window is healthy: {msg1}");

        // 2. POST /api/harness/compact returning ok:true, compacted:false, reason:manual-compact, skippedReason:fidelity-blocked
        let harness_payload = r#"{
            "ok": true,
            "mode": "native",
            "sessionId": "s-demo",
            "compacted": false,
            "wouldCommit": false,
            "skipped": true,
            "skippedReason": "fidelity-blocked",
            "savedTokens": 0,
            "reason": "manual-compact",
            "fidelityBlockDetails": {
                "blocked": true,
                "reasons": ["retention_below_threshold:0.25<0.75", "condition_missing"]
            }
        }"#;
        let parsed_harness: crate::models::HarnessCompactResponse =
            serde_json::from_str(harness_payload).expect("HarnessCompactResponse parse");
        let (msg2, green2) = state
            .apply_ext_event(&ApiExtEvent::HarnessCompact(Ok(parsed_harness)))
            .expect("must emit toast");
        assert!(!green2, "fidelity-blocked harness compact must NEVER emit a green toast");
        assert!(msg2.contains("未压缩") && msg2.contains("保真") && msg2.contains("0 tokens"));
        assert!(!msg2.contains("manual-compact"), "must never leak raw internal reason: {msg2}");

        // 3. True compaction success emits green toast with real frame/token counts
        let ok_payload = r#"{
            "ok": true,
            "sessionId": "s-demo",
            "compacted": true,
            "wouldCommit": true,
            "compactedFrames": 16,
            "keptTailFrames": 12,
            "savedTokens": 1280
        }"#;
        let parsed_ok: crate::models::ContextHuanqiResponse =
            serde_json::from_str(ok_payload).expect("ContextHuanqiResponse ok parse");
        let (msg3, green3) = state
            .apply_ext_event(&ApiExtEvent::ContextHuanqi(Ok(parsed_ok)))
            .expect("must emit toast");
        assert!(green3, "real compaction should emit green toast");
        assert!(msg3.contains("16") && msg3.contains("1280"));
    }
}

fn is_internal_huanqi_trigger_reason(raw: &str) -> bool {
    matches!(
        raw.trim(),
        "manual"
            | "manual-compact"
            | "manual-lung-huanqi"
            | "desktop-vitals-bar"
            | "watermark"
            | "huanqi-intervene"
            | "huanqi-break"
    )
}

fn localize_fidelity_reason_code(code: &str) -> String {
    let base = code.split(':').next().unwrap_or(code).trim();
    match base {
        "condition_missing" => "关键条件原文缺失".to_string(),
        "critical_units_require_exact_restore" => "关键信息需精确还原".to_string(),
        "conflicts_detected" => "摘要与原文存在冲突".to_string(),
        "retention_below_threshold" => "保留度低于安全阈值".to_string(),
        "critical_retention_below_threshold" => "关键信息保留度不足".to_string(),
        "unresolved_binding" => "存在未消解的值冲突".to_string(),
        "reverse_binding_conflict" => "摘要出现已作废或冲突值".to_string(),
        "retired_decision" => "摘要复述了已撤回决策".to_string(),
        "withdrawal_missing" => "缺少撤回/更正记录".to_string(),
        "origin_unavailable" => "原话帧不可读取".to_string(),
        "origin_changed" => "原话帧摘要校验不一致".to_string(),
        "origin_budget" => "原话引用超出安全预算".to_string(),
        "empty_summary" => "候选摘要为空".to_string(),
        _ => code.trim().to_string(),
    }
}

fn format_non_compacted_huanqi_feedback(
    skipped_reason: Option<&str>,
    reason: Option<&str>,
    backend_message: Option<&str>,
    details: Option<&crate::models::FidelityBlockDetails>,
    dry_run: bool,
    would_commit: Option<bool>,
    saved_tokens: u64,
) -> (String, bool) {
    let effective_skip = skipped_reason
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            reason
                .map(str::trim)
                .filter(|s| !s.is_empty() && !is_internal_huanqi_trigger_reason(s))
        });

    if effective_skip == Some("fidelity-blocked") {
        if let Some(msg) = backend_message.map(str::trim).filter(|m| {
            !m.is_empty()
                && !is_internal_huanqi_trigger_reason(m)
                && (m.contains("未保存") || m.contains("未压缩"))
                && m.contains("0 tokens")
        }) {
            return (msg.to_string(), false);
        }
        let mut labels: Vec<String> = Vec::new();
        if let Some(d) = details {
            for code in &d.reasons {
                let lbl = localize_fidelity_reason_code(code);
                if !lbl.is_empty() && !labels.contains(&lbl) {
                    labels.push(lbl);
                }
                if labels.len() >= 4 {
                    break;
                }
            }
        }
        let why = if labels.is_empty() {
            "保真度未达标".to_string()
        } else {
            labels.join("、")
        };
        return (
            format!("未压缩：保真保护拦截（{why}），本次释放 0 tokens"),
            false,
        );
    }

    if effective_skip == Some("below-min-frames") {
        return (
            "未压缩：当前对话帧数较少，无需整理，本次释放 0 tokens".to_string(),
            false,
        );
    }
    if effective_skip == Some("low-savings") {
        return (
            "未压缩：预计可释放空间过小，本次释放 0 tokens".to_string(),
            false,
        );
    }
    if effective_skip == Some("no-safe-cut-point") {
        return (
            "未压缩：未找到安全切点（保护工具调用配对），本次释放 0 tokens".to_string(),
            false,
        );
    }
    if dry_run {
        if would_commit == Some(true) {
            return (
                format!(
                    "换气预演通过：预计可释放约 {} tokens（dryRun 未落盘）",
                    saved_tokens
                ),
                true,
            );
        }
        return ("换气预演未通过：不会落盘，预计释放 0 tokens".to_string(), false);
    }
    if let Some(msg) = backend_message
        .map(str::trim)
        .filter(|m| !m.is_empty() && !is_internal_huanqi_trigger_reason(m))
    {
        return (msg.to_string(), false);
    }
    (
        "未压缩：本次未满足压缩条件，释放 0 tokens".to_string(),
        false,
    )
}
