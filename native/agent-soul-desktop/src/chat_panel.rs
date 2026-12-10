use crate::api::{ApiExtEvent, ApiHub};
use crate::live2d::{
    apply_director_emotion_to_live2d, render_live2d_vtuber_stage, Live2DAction, Live2DState,
    Live2DTextureBank,
};
use crate::models::{
    CacheTelemetrySnapshot, HarnessSubtaskItem, HealthResponse, ImageView, PromptPreviewResponse,
    QuestionItem, SelectableModelsResponse, SessionEngineSnapshot, SessionFrame, SessionMeta,
    SetSessionModelRequest, SixSlotBreakdown, StatusResponse, TurnRequest, TurnStreamEvent,
};
use crate::soulrig_stage::{
    find_motion_spec, SoulRigStageController, QUICK_COMPANION_MOTION_IDS,
};
use crate::stage_director::{
    analyze_user_message_with_profile, ActiveMotionInstance, EmotionKind, EmotionSignal,
    EmotionSource, EmotionTuningProfile, RigParameterFrame, StageDirector, StageMode,
    StreamingEmotionParser, TuningBiasPreset,
};
use crate::theme::{active_palette, active_theme, palette};
use crate::ui_kit::{
    action_pill_button, paint_fading_hairline, paint_glass_panel, paint_glass_panel_into_slot,
    paint_icon, paint_metric_ring, paint_pill_tray_into_slot, paint_radial_glow,
    paint_vertical_fading_hairline, status_beacon, IconKind,
};
use egui::text::LayoutJob;
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, Order, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextFormat, Ui,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// 5 档思考强度配置（对应后端 `off / low / medium / high / max(xhigh)`）
const REASONING_EFFORT_OPTIONS: [(&str, &str); 5] = [
    ("off", "关闭"),
    ("low", "轻"),
    ("medium", "均"),
    ("high", "深"),
    ("max", "极"),
];

/// 4 档统一会话权限策略（与内核 `permission-policy.mjs` 及标准 ACP 后端严格一致）
const PERMISSION_MODE_OPTIONS: [(&str, &str); 4] = [
    ("default", "默认审批"),
    ("accept-edits", "自动编辑"),
    ("auto", "全自动"),
    ("plan", "只读规划"),
];

/// 供零豆腐块自检审计的对话工作台固定中文标签（严禁任何易乱码 Unicode / Emoji 符号）
#[allow(dead_code)]
pub(crate) const CHAT_PANEL_UI_LABELS: &[&str] = &[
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
    "权限",
    "默认审批",
    "自动编辑",
    "全自动",
    "只读规划",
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
    "合成中…",
    "悬浮",
    "已悬浮",
    "收起",
    "展开",
    "情绪联动",
    "已归档",
    "归档",
    "恢复",
    "删除",
    "归档会话",
    "删除会话",
    "删除归档会话",
    "恢复会话",
    "贴图",
    "待发送图片",
    "图片预览",
    "杂谈直播",
    "工作投屏",
    "经典三栏",
    "会话",
    "直播舞台",
    "占位 Live2D",
    "画中画",
    "展开画中画",
    "切直播",
    "切投屏",
    "试演",
    "调试",
    "倾向",
    "均衡自然",
    "活泼外向",
    "温柔治愈",
    "灵动傲娇",
    "沉静克制",
];

/// 根据助手回复内容语义自动匹配最具表现力的 3D 编舞动作与 Live2D 表情态。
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
        "完成",
        "成功",
        "通过",
        "太棒",
        "开心",
        "祝贺",
        "搞定",
        "完美",
        "恭喜",
        "celebrat",
        "congrat",
        "awesome",
        "all pass",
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
        format!("{trimmed}…")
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
    pub const ALL: [Self; 3] = [Self::Preset120, Self::Preset300, Self::Unlimited];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Preset120 => "120 步",
            Self::Preset300 => "300 步",
            Self::Unlimited => "无限续航",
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

/// 图片对话安全配额（与加固后端保持一致）
pub const MAX_PENDING_IMAGES: usize = 6;
pub const MAX_SINGLE_IMAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TOTAL_IMAGES_BYTES: usize = 12 * 1024 * 1024;
const MAX_CACHED_CHAT_TEXTURES: usize = 48;
const MAX_INFLIGHT_IMG_DECODES: usize = 4;
const MAX_DECODED_IMAGE_DIM: u32 = 12_000;
const MAX_DECODED_IMAGE_PIXELS: u64 = 64_000_000;
const MAX_CLIPBOARD_IMAGE_DIM: u32 = 2048;

/// 对整段 base64 图像内容计算确定性 FNV-1a 64 位哈希（混入长度），
/// 彻底避免前缀切片导致的 UTF-8 panic、进制溢出及等长前缀碰撞。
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

/// 已发送或历史帧中的用户图片（不含纹理句柄，纹理统一由 `ChatPanelState` 有界 LRU 缓存管理）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserImage {
    pub media_type: String,
    pub data: String,
    pub size: [usize; 2],
}

/// 输入框上方等待发送的图片缩略图条目。
pub struct PendingImage {
    pub media_type: String,
    pub data: String,
    pub raw_bytes_len: usize,
    pub thumb: egui::TextureHandle,
    pub thumb_size: [usize; 2],
}

/// 统一放大预览灯箱状态（支持待发送缩略图与消息内历史图片）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageLightbox {
    Pending(usize),
    Message { hash: u64, size: [usize; 2] },
}

/// 会话行操作菜单动作（活跃列表：归档 / 删除；归档箱：恢复 / 删除）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRowAction {
    Archive,
    Delete,
    Restore,
}

enum ClipboardJobResult {
    NoImage { silent: bool },
    Ready {
        media_type: String,
        b64: String,
        raw_bytes_len: usize,
        color_image: egui::ColorImage,
        size: [usize; 2],
    },
    Error(String),
}

struct DecodedImageJobResult {
    hash: u64,
    generation: u64,
    color_image: Option<egui::ColorImage>,
    size: [usize; 2],
}

/// RAII 并发解码线程计数器守卫，确保线程退出或异常时必然归还名额。
struct InflightDecodeGuard(Arc<AtomicUsize>);

impl Drop for InflightDecodeGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// 安全解码历史消息中的 base64 图片：先校验图像尺寸头并施加内存上限，防范畸形图片解压炸弹。
fn decode_chat_image_base64_safe(raw_b64: &str) -> Option<(egui::ColorImage, [usize; 2])> {
    use base64::Engine as _;
    let trimmed = raw_b64.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SINGLE_IMAGE_BYTES.saturating_mul(2) {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed.as_bytes())
        .ok()?;
    if bytes.is_empty() || bytes.len() > MAX_SINGLE_IMAGE_BYTES.saturating_mul(2) {
        return None;
    }
    let dim_reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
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
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes))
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

/// 仅在按下 `Ctrl+V` 且未按 `Alt` / `Shift` 时返回 `true`（兼容某些输入法下 egui 未下发 Key 事件的场景）。
#[cfg(windows)]
fn ctrl_v_physically_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT, VK_V,
    };
    unsafe {
        let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
        let v = (GetAsyncKeyState(VK_V as i32) as u16 & 0x8000) != 0;
        let alt = (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0;
        let shift = (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0;
        ctrl && v && !alt && !shift
    }
}

#[cfg(not(windows))]
fn ctrl_v_physically_down() -> bool {
    false
}

/// 在后台线程读取系统剪贴板图片、必要时缩放并编码为 PNG + base64，同时生成 egui ColorImage。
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
        if dynimg.write_to(&mut cursor, image::ImageFormat::Png).is_err() {
            return ClipboardJobResult::Error("PNG 编码失败".to_string());
        }
    }
    let media_type: &str;
    let payload_bytes: Vec<u8>;
    if png.len() <= MAX_SINGLE_IMAGE_BYTES {
        media_type = "image/png";
        payload_bytes = png;
    } else {
        // 若无损 PNG 仍超 4MB，自动降采一档保证单张不超后端 4MB 安全上限
        let shrunk = dynimg.resize(1440, 1440, image::imageops::FilterType::Triangle);
        let mut jpeg_or_png: Vec<u8> = Vec::new();
        {
            let mut cursor = std::io::Cursor::new(&mut jpeg_or_png);
            let _ = shrunk.write_to(&mut cursor, image::ImageFormat::Jpeg);
        }
        if jpeg_or_png.is_empty() || jpeg_or_png.len() > MAX_SINGLE_IMAGE_BYTES {
            return ClipboardJobResult::Error("单张图片压缩后仍超过 4 MB 上限，无法贴入".to_string());
        }
        dynimg = shrunk;
        media_type = "image/jpeg";
        payload_bytes = jpeg_or_png;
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

/// 原生流式对话 & 完全体 Harness 工作台状态
/// 通用对话输入框右侧“插件快捷开关槽”条目（由宿主根据已装表现/交互类插件同步填入）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickTogglePlugin {
    pub id: String,
    pub label: String,
    pub active: bool,
}

pub struct ChatPanelState {
    pub initialized: bool,

    // 左栏：会话列表
    pub sessions: Vec<SessionMeta>,
    pub sessions_loading: bool,
    pub sessions_error: Option<String>,
    pub session_filter: String,
    pub session_sort: SessionSortMode,
    pub selected_session_id: Option<String>,
    pub selected_session_title: Option<String>,
    pub selected_session_sync_sig: Option<(u64, u64)>,
    pub pending_frames_refresh: Option<String>,
    pub frames_loading: bool,
    pub frames_error: Option<String>,

    // 中栏：对话消息流 & 真 SSE 实时流态
    pub messages: Vec<ChatEntry>,
    pub streaming: bool,
    pub streaming_session_id: Option<String>,
    pub current_step: u32,
    pub active_max_steps: u32,
    pub active_unlimited: bool,
    pub active_safety_cap: Option<u32>,
    pub step_budget: StepBudget,
    pub step_limit_banner: Option<StepLimitBanner>,
    pub auto_scroll_bottom: bool,

    // 输入坞与控制动作
    pub input_text: String,
    pub pending_first_message: Option<String>,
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

    // 右栏：待拍板 ask_user + 实时工具轨迹
    pub open_questions: Vec<QuestionItem>,
    pub questions_loading: bool,
    pub question_drafts: BTreeMap<String, String>,
    pub answering_question_id: Option<String>,
    pub tool_trace: Vec<ToolTraceEntry>,
    pub known_tool_count: Option<usize>,

    // v2.0.0 模型目录 + 5 档思考强度 + 99% 前缀缓存 + 星枢 6 槽位 + 子任务树
    pub selectable_models: Option<SelectableModelsResponse>,
    pub models_loading: bool,
    pub models_error: Option<String>,
    pub selected_provider: Option<String>,
    pub selected_model: Option<String>,
    pub reasoning_effort: String,
    pub permission_mode: String,
    pub default_permission_mode: String,
    pub pending_questions_refresh: bool,
    pub model_picker_open: bool,
    pub model_switching: bool,
    pub last_cache_telemetry: Option<CacheTelemetrySnapshot>,
    pub engine_snapshot: Option<SessionEngineSnapshot>,
    pub engine_loading: bool,
    pub pending_engine_refresh: bool,
    /// 未配置模型直达设置页信号：`(可选供应商 ID, 提示文案)`，由 `main.rs` 消费并切页
    pub pending_open_settings: Option<(Option<String>, String)>,

    // Live2D 实时流式口型能量包络（收到文字 delta 时脉冲突升，自然衰减）
    streaming_text_energy: f32,

    // Phase 4 三机位弹性舞台：显式开关机位 + 默认收缩左右抽屉 + 可调比例/画中画 + 纯 Rust 4 层情绪导演引擎
    pub stage_mode: StageMode,
    pub sessions_drawer_open: bool,
    pub telemetry_drawer_open: bool,
    pub pip_collapsed: bool,
    /// 杂谈直播态左舞台占主区宽度的比例（支持拖拽自由调节，双击分割线复位 0.45）
    pub talk_live_stage_ratio: f32,
    /// 工作投屏态画中画在安全区域内的归一化位置 `(0..=1, 0..=1)`，默认 `(1.0, 0.0)` 右上角，支持自由拖拽
    pub pip_offset_norm: (f32, f32),
    /// 情绪参数调试条开关（正式启用默认关闭零遮挡；打开试演后无操作约 6s 自动退出）
    pub emotion_debug_hud_open: bool,
    /// 情绪动作自动回正倒计时（秒）：动作演完后自动柔和恢复 Live2D Idle 待机
    pub action_return_timer: f32,
    /// 调试参数条空闲自动退出倒计时（秒）
    pub debug_hud_idle_timer: f32,
    pub stage_director: StageDirector,
    pub emotion_parser: StreamingEmotionParser,
    pub last_rig_frame: RigParameterFrame,
    pub last_emotion_label: String,
    pub last_motion_summary: String,
    pub audition_cursor: usize,
    pub pending_live2d_trigger: Option<(EmotionSignal, ActiveMotionInstance)>,

    // Chat 伴随灵境 PiP 与情绪自动驱动通道
    pub companion_pip_expanded: bool,
    pub pending_emotion_motion: Option<(&'static str, Live2DAction)>,
    pub pending_companion_whisper: Option<String>,
    pub pending_open_floating_companion: bool,
    pub pending_companion_toast: Option<(String, bool)>,
    last_emotion_analyzed_len: usize,

    // 图片对话（异步非阻塞剪贴板读图 + 有界 LRU 纹理缓存 + 统一点击关闭灯箱）
    pub pending_images: Vec<PendingImage>,
    pub preview_lightbox: Option<ImageLightbox>,
    pub quick_toggle_plugins: Vec<QuickTogglePlugin>,
    clip_watch_armed: bool,
    clip_busy: bool,
    clip_tx: mpsc::Sender<ClipboardJobResult>,
    clip_rx: mpsc::Receiver<ClipboardJobResult>,
    image_texture_cache: Vec<(u64, egui::TextureHandle)>,
    failed_image_hashes: HashSet<u64>,
    decoding_image_hashes: HashSet<u64>,
    inflight_decode_threads: Arc<AtomicUsize>,
    image_cache_generation: u64,
    img_decode_tx: mpsc::Sender<DecodedImageJobResult>,
    img_decode_rx: mpsc::Receiver<DecodedImageJobResult>,

    // 会话归档箱（活跃/归档切换 + 三点/右键菜单 + 归档只读横幅）
    pub show_archived: bool,
    pub archived_sessions: Vec<SessionMeta>,
    pub viewing_archived_session: Option<SessionMeta>,
    pub session_menu_id: Option<String>,
    pub pending_session_action: Option<(String, SessionRowAction)>,
}

impl Default for ChatPanelState {
    fn default() -> Self {
        let (clip_tx, clip_rx) = mpsc::channel();
        let (img_decode_tx, img_decode_rx) = mpsc::channel();
        Self {
            initialized: false,
            sessions: Vec::new(),
            sessions_loading: false,
            sessions_error: None,
            session_filter: String::new(),
            session_sort: SessionSortMode::ByTime,
            selected_session_id: None,
            selected_session_title: None,
            selected_session_sync_sig: None,
            pending_frames_refresh: None,
            frames_loading: false,
            frames_error: None,
            messages: Vec::new(),
            streaming: false,
            streaming_session_id: None,
            current_step: 0,
            active_max_steps: 120,
            active_unlimited: false,
            active_safety_cap: None,
            step_budget: StepBudget::Preset120,
            step_limit_banner: None,
            auto_scroll_bottom: false,
            input_text: String::new(),
            pending_first_message: None,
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
            permission_mode: "default".to_string(),
            default_permission_mode: "default".to_string(),
            pending_questions_refresh: false,
            model_picker_open: false,
            model_switching: false,
            last_cache_telemetry: None,
            engine_snapshot: None,
            engine_loading: false,
            pending_engine_refresh: false,
            pending_open_settings: None,
            streaming_text_energy: 0.0,
            stage_mode: StageMode::TalkLive,
            sessions_drawer_open: false,
            telemetry_drawer_open: false,
            pip_collapsed: false,
            talk_live_stage_ratio: 0.45,
            pip_offset_norm: (1.0, 0.0),
            emotion_debug_hud_open: false,
            action_return_timer: 0.0,
            debug_hud_idle_timer: 0.0,
            stage_director: StageDirector::with_profile(20261205, EmotionTuningProfile::default()),
            emotion_parser: StreamingEmotionParser::with_profile(EmotionTuningProfile::default()),
            last_rig_frame: RigParameterFrame::default(),
            last_emotion_label: "平静".to_string(),
            last_motion_summary: "平稳呼吸 · 待机监听中".to_string(),
            audition_cursor: 0,
            pending_live2d_trigger: None,
            companion_pip_expanded: true,
            pending_emotion_motion: None,
            pending_companion_whisper: None,
            pending_open_floating_companion: false,
            pending_companion_toast: None,
            last_emotion_analyzed_len: 0,
            pending_images: Vec::new(),
            preview_lightbox: None,
            quick_toggle_plugins: Vec::new(),
            clip_watch_armed: false,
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
            pending_session_action: None,
        }
    }
}

impl ChatPanelState {
    /// 显式切换三机位弹性舞台模式（严格由用户手动开关指定，绝不算法猜测）。
    ///
    /// - 切换到「经典三栏」时自动展开左右两栏（会话列表 + 实时体征），完整复刻原版三栏；
    /// - 切换到「杂谈直播」或「工作投屏」时自动恢复左右抽屉默认收缩态，腾出完整直播/投屏视野。
    pub fn set_stage_mode(&mut self, mode: StageMode) {
        self.stage_mode = mode;
        self.stage_director.set_stage_mode(mode);
        match mode {
            StageMode::Classic => {
                self.sessions_drawer_open = true;
                self.telemetry_drawer_open = true;
            }
            StageMode::TalkLive | StageMode::WorkScreenShare => {
                self.sessions_drawer_open = false;
                self.telemetry_drawer_open = false;
            }
        }
    }

    /// 切换 5 档情绪调参倾向预设，实时同步至识别器与动作随机区间。
    pub fn set_tuning_bias(&mut self, preset: TuningBiasPreset) {
        let profile = EmotionTuningProfile::from_preset(preset);
        self.stage_director.set_profile(profile.clone());
        self.emotion_parser.set_profile(profile);
    }

    /// 顶栏快捷循环切换 5 档情绪调参倾向。
    pub fn cycle_tuning_bias(&mut self) {
        let next = match self.stage_director.profile().preset {
            TuningBiasPreset::Balanced => TuningBiasPreset::Lively,
            TuningBiasPreset::Lively => TuningBiasPreset::Gentle,
            TuningBiasPreset::Gentle => TuningBiasPreset::Tsundere,
            TuningBiasPreset::Tsundere => TuningBiasPreset::Calm,
            TuningBiasPreset::Calm => TuningBiasPreset::Balanced,
        };
        self.set_tuning_bias(next);
    }

    /// 将单条情绪信号推进导演引擎并同步生成 Live2D 动作触发与状态条文案。
    fn apply_emotion_signal(&mut self, sig: EmotionSignal) {
        let inst = self.stage_director.push_emotion_signal(&sig);
        let dir_zh = if inst.direction < 0.0 { "左" } else { "右" };
        self.last_emotion_label = sig.emotion.label_zh().to_string();
        self.last_motion_summary = format!(
            "{} ({}向 {:.2}x {:.2}s)",
            inst.clip.label_zh(),
            dir_zh,
            inst.amp_scale,
            inst.duration_sec
        );
        // 动作演完加轻度余韵后自动柔和回正到待机呼吸，杜绝长期卡在某动作姿态
        self.action_return_timer = (inst.duration_sec + 1.45).clamp(2.2, 3.8);
        if self.emotion_debug_hud_open {
            self.debug_hud_idle_timer = 6.0;
        }
        self.pending_live2d_trigger = Some((sig, inst));
    }

    /// 切换情绪参数调试条显隐（正式态默认隐藏；开启后 6s 无试演/悬停自动退出）。
    pub fn toggle_emotion_debug_hud(&mut self) {
        self.emotion_debug_hud_open = !self.emotion_debug_hud_open;
        if self.emotion_debug_hud_open {
            self.debug_hud_idle_timer = 6.0;
        } else {
            self.debug_hud_idle_timer = 0.0;
        }
    }

    /// 本地 0 Token 试演按钮：按当前调参倾向顺序触发一轮情绪动作，并自动续期动作回正与调试条退出计时。
    pub fn trigger_audition_emotion(&mut self) {
        const ORDER: [EmotionKind; 9] = [
            EmotionKind::Happy,
            EmotionKind::Tease,
            EmotionKind::Warm,
            EmotionKind::Curious,
            EmotionKind::Shy,
            EmotionKind::Pout,
            EmotionKind::Shock,
            EmotionKind::Think,
            EmotionKind::Sleepy,
        ];
        let emo = ORDER[self.audition_cursor % ORDER.len()];
        self.audition_cursor = self.audition_cursor.wrapping_add(1);
        self.emotion_debug_hud_open = true;
        self.debug_hud_idle_timer = 6.0;
        let sig = EmotionSignal::new(emo, 0.76, EmotionSource::ExplicitEvent, 0.95);
        self.apply_emotion_signal(sig);
        let rig_motion = match emo {
            EmotionKind::Happy => Some(("happy_cheer", Live2DAction::Happy)),
            EmotionKind::Tease => Some(("wink_playful", Live2DAction::Butterfly)),
            EmotionKind::Warm => Some(("wave_hello", Live2DAction::Happy)),
            EmotionKind::Shy => Some(("shy_fidget", Live2DAction::Happy)),
            EmotionKind::Think => Some(("think_chin", Live2DAction::Think)),
            EmotionKind::Shock => Some(("surprised_recoil", Live2DAction::Alert)),
            _ => None,
        };
        if let Some(m) = rig_motion {
            self.pending_emotion_motion = Some(m);
        }
    }

    /// 每帧推进动作自动回正与调试参数条空闲自动退出计时器。
    fn tick_stage_timers(&mut self, dt: f32, l2d: Option<&mut Live2DState>, hud_hovered: bool) {
        if self.action_return_timer > 0.0 {
            if !self.streaming {
                self.action_return_timer = (self.action_return_timer - dt).max(0.0);
                if self.action_return_timer <= 0.0 {
                    if let Some(st) = l2d {
                        if st.action != Live2DAction::Idle {
                            st.set_action(Live2DAction::Idle);
                        }
                    }
                    self.last_emotion_label = "平静".to_string();
                    self.last_motion_summary = "平稳呼吸 · 待机监听中".to_string();
                }
            }
        }
        if self.emotion_debug_hud_open && !hud_hovered {
            self.debug_hud_idle_timer = (self.debug_hud_idle_timer - dt).max(0.0);
            if self.debug_hud_idle_timer <= 0.0 {
                self.emotion_debug_hud_open = false;
            }
        }
    }

    /// 消费一次跨端活跃会话帧静默刷新请求（如桌宠刚写入陪伴/后台委派新回复时自动同步主窗内容）。
    pub fn take_pending_frames_refresh(&mut self) -> Option<String> {
        self.pending_frames_refresh.take()
    }

    /// 首次进入工作台时自动发起会话、可选模型目录与待答问题拉取。
    pub fn ensure_loaded(&mut self, api: &ApiHub) {
        if !self.initialized {
            self.initialized = true;
            self.sessions_loading = true;
            self.questions_loading = true;
            self.models_loading = true;
            api.fetch_sessions();
            api.fetch_questions();
            api.fetch_models();
            if let Some(sid) = self.selected_session_id.clone() {
                self.engine_loading = true;
                api.fetch_harness_engine(sid);
            }
        }
    }

    /// 供主循环驱动 Live2D 实时口型：是否正处于流式正文吐字输出状态。
    pub fn is_streaming_output(&self) -> bool {
        self.streaming && self.streaming_text_energy > 0.04
    }

    /// 供主循环驱动 Live2D 实时口型：当前流式语调能量 (0.0..=1.0)。
    pub fn streaming_speech_energy(&self) -> f32 {
        self.streaming_text_energy.clamp(0.0, 1.0)
    }

    /// 每帧自然衰减流式口型能量（停顿时自然柔和闭合，流式结束迅速归零）。
    pub fn tick_speech_energy(&mut self, dt: f32) {
        let step_dt = dt.clamp(0.001, 0.05);
        let rate = if self.streaming { 3.2 } else { 11.0 };
        let decay = (-step_dt * rate).exp();
        self.streaming_text_energy *= decay;
        if self.streaming_text_energy < 0.008 {
            self.streaming_text_energy = 0.0;
        }
    }

    /// 若当前选中模型明确不支持思考强度调节，强制将底层 `reasoning_effort` 归位为 `"off"`。
    pub fn enforce_reasoning_capability(&mut self) {
        if self.current_model_supports_reasoning() == Some(false) {
            self.reasoning_effort = "off".to_string();
        }
    }

    /// 计算实际发往后端的 `reasoning_effort`（不支持思考的模型始终发送 `"off"`）。
    pub fn effective_reasoning_effort(&self) -> String {
        if self.current_model_supports_reasoning() == Some(false) {
            "off".to_string()
        } else {
            self.reasoning_effort.clone()
        }
    }

    /// 统一选中已配置模型，并在模型不支持思考时立刻将 `reasoning_effort` 归 `"off"`。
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

    /// 便捷入口：触发对当前选中会话的模型/思考强度/权限档位动态切换。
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
                permission_mode: Some(self.permission_mode.clone()),
            });
        }
    }

    /// 当模型仅声明 `xhigh` 而非 `max` 时（如部分标准 ACP 后端），最高档位优先发送 `xhigh`。
    fn current_model_highest_effort_code(&self) -> &'static str {
        if let Some(catalog) = self.selectable_models.as_ref() {
            if let Some(sel_model) = self
                .selected_model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let sel_prov = self
                    .selected_provider
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                for m in catalog
                    .providers
                    .iter()
                    .flat_map(|g| g.models.iter())
                    .chain(catalog.models.iter())
                {
                    let matched = m.model.eq_ignore_ascii_case(sel_model)
                        || m.id.eq_ignore_ascii_case(sel_model);
                    if !matched {
                        continue;
                    }
                    if let Some(p) = sel_prov {
                        if !m.provider.eq_ignore_ascii_case(p) {
                            continue;
                        }
                    }
                    let has_xhigh = m
                        .reasoning_efforts
                        .iter()
                        .any(|e| e.eq_ignore_ascii_case("xhigh"));
                    let has_max = m
                        .reasoning_efforts
                        .iter()
                        .any(|e| e.eq_ignore_ascii_case("max"));
                    if has_xhigh && !has_max {
                        return "xhigh";
                    }
                    return "max";
                }
            }
        }
        "max"
    }

    /// 取出点击未配置模型触发的设置页直达请求，供 `main.rs` 消费并切换工作台。
    pub fn take_pending_open_settings(&mut self) -> Option<(Option<String>, String)> {
        self.pending_open_settings.take()
    }

    /// 取出对话情绪分析触发的 3D 动作与表情联动指令，供主循环同步到 SoulRig 与悬浮桌宠。
    pub fn take_pending_emotion_motion(&mut self) -> Option<(&'static str, Live2DAction)> {
        self.pending_emotion_motion.take()
    }

    /// 取出最近助手回复提炼出的伴随轻语（供悬浮桌宠头顶气泡同步呈现）。
    pub fn take_pending_companion_whisper(&mut self) -> Option<String> {
        self.pending_companion_whisper.take()
    }

    /// 取出 PiP 卡片上点击「悬浮」按钮触发的透明悬浮桌宠切换请求。
    pub fn take_pending_open_floating_companion(&mut self) -> bool {
        std::mem::take(&mut self.pending_open_floating_companion)
    }

    /// 取出 PiP 伴随语音/交互产生的 Toast 反馈。
    pub fn take_pending_companion_toast(&mut self) -> Option<(String, bool)> {
        self.pending_companion_toast.take()
    }

    /// 获取当前对话流中最近一条非空助手正文（供一键语音朗读使用）。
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

    /// 快捷键 `Ctrl+N` 入口：立即创建新对话会话（若无并发创建请求）。
    pub fn trigger_new_session(&mut self, api: &ApiHub) {
        self.ensure_loaded(api);
        self.viewing_archived_session = None;
        if !self.create_session_busy {
            self.create_session_busy = true;
            api.create_session(None);
        }
    }

    /// 切换会话时释放有界 GPU 图片纹理缓存，并递增代数屏蔽上一会话的在途解码回调。
    pub fn clear_session_image_cache(&mut self) {
        self.image_texture_cache.clear();
        self.failed_image_hashes.clear();
        self.decoding_image_hashes.clear();
        self.image_cache_generation = self.image_cache_generation.wrapping_add(1);
        if matches!(self.preview_lightbox, Some(ImageLightbox::Message { .. })) {
            self.preview_lightbox = None;
        }
    }

    /// 将解码好的纹理压入有界 LRU 缓存（上限 `MAX_CACHED_CHAT_TEXTURES`）。
    fn put_cached_chat_texture(&mut self, hash: u64, tex: egui::TextureHandle) {
        if let Some(pos) = self.image_texture_cache.iter().position(|(k, _)| *k == hash) {
            let _ = self.image_texture_cache.remove(pos);
        }
        self.image_texture_cache.push((hash, tex));
        if self.image_texture_cache.len() > MAX_CACHED_CHAT_TEXTURES {
            let overflow = self.image_texture_cache.len() - MAX_CACHED_CHAT_TEXTURES;
            self.image_texture_cache.drain(0..overflow);
        }
    }

    /// 只读查询缓存纹理（不调整 LRU 顺序，用于滚出屏幕的历史图片保持稳定布局高度）。
    fn peek_cached_chat_texture(&self, hash: u64) -> Option<egui::TextureHandle> {
        self.image_texture_cache
            .iter()
            .find(|(k, _)| *k == hash)
            .map(|(_, tex)| tex.clone())
    }

    /// 命中可视图片时将其提升至 LRU 尾部，避免被屏幕外图片驱逐。
    fn touch_cached_chat_texture(&mut self, hash: u64) {
        if let Some(pos) = self.image_texture_cache.iter().position(|(k, _)| *k == hash) {
            if pos + 1 < self.image_texture_cache.len() {
                let entry = self.image_texture_cache.remove(pos);
                self.image_texture_cache.push(entry);
            }
        }
    }

    fn lookup_cached_chat_texture(&mut self, hash: u64) -> Option<egui::TextureHandle> {
        let pos = self.image_texture_cache.iter().position(|(k, _)| *k == hash)?;
        let entry = self.image_texture_cache.remove(pos);
        let tex = entry.1.clone();
        self.image_texture_cache.push(entry);
        Some(tex)
    }

    fn is_chat_image_failed(&self, hash: u64) -> bool {
        self.failed_image_hashes.contains(&hash)
    }

    /// 仅针对当前可视区内的未缓存历史图片，按并发上限 `MAX_INFLIGHT_IMG_DECODES` 节流派发后台解码。
    fn request_chat_image_decode_if_room(&mut self, ctx: &egui::Context, hash: u64, b64: &str) {
        if self.failed_image_hashes.contains(&hash) || self.decoding_image_hashes.contains(&hash) {
            return;
        }
        // 严格控制并发解码 OS 线程数，防止超长多图会话触发线程风暴
        let cur_inflight = self.inflight_decode_threads.load(Ordering::SeqCst);
        if cur_inflight >= MAX_INFLIGHT_IMG_DECODES
            || self.decoding_image_hashes.len() >= MAX_INFLIGHT_IMG_DECODES
        {
            ctx.request_repaint_after(Duration::from_millis(60));
            return;
        }
        self.decoding_image_hashes.insert(hash);
        self.inflight_decode_threads.fetch_add(1, Ordering::SeqCst);
        let inflight = Arc::clone(&self.inflight_decode_threads);
        let tx = self.img_decode_tx.clone();
        let raw_b64 = b64.trim().to_string();
        let generation = self.image_cache_generation;
        let repaint_ctx = ctx.clone();
        let spawn_res = std::thread::Builder::new()
            .name("agentsoul-img-decode".to_string())
            .spawn(move || {
                let _guard = InflightDecodeGuard(inflight);
                let decoded = decode_chat_image_base64_safe(&raw_b64);
                let res = match decoded {
                    Some((ci, size)) => DecodedImageJobResult {
                        hash,
                        generation,
                        color_image: Some(ci),
                        size,
                    },
                    None => DecodedImageJobResult {
                        hash,
                        generation,
                        color_image: None,
                        size: [0, 0],
                    },
                };
                let _ = tx.send(res);
                repaint_ctx.request_repaint();
            });
        if spawn_res.is_err() {
            // 线程创建失败时立即归还计数与状态位，避免永久卡在“解码中...”
            self.inflight_decode_threads.fetch_sub(1, Ordering::SeqCst);
            self.decoding_image_hashes.remove(&hash);
            ctx.request_repaint_after(Duration::from_millis(240));
        }
    }

    /// 后台线程异步读取剪贴板图片并 PNG 编码（绝不阻塞 60fps UI 主线程）。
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

    /// 安全删除第 `idx` 张待发送缩略图，并同步修正或关闭预览灯箱索引，防止越界/错图。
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

    /// 每帧回收后台剪贴板编码与历史图片解码结果。
    fn drain_async_image_workers(&mut self, ctx: &egui::Context) {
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
            // 忽略来自旧会话缓存代数的迟到解码结果，杜绝跨会话纹理串台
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
                // 同步回填历史消息内图片的真实尺寸，便于灯箱精确缩放与稳定占位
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

    /// 判定一份缓存遥测快照是否已完成真实采样（兜底全 0 初始空快照，避免误亮红色 0% 与假 0 tok）。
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

    /// 获取当前有效的前缀缓存遥测快照（优先 SSE 实时推送，其次 engine 轮询快照）。
    pub fn active_cache_snapshot(&self) -> Option<&CacheTelemetrySnapshot> {
        self.last_cache_telemetry
            .as_ref()
            .or_else(|| self.engine_snapshot.as_ref().and_then(|e| e.cache.as_ref()))
    }

    /// 获取已真实采样过的前缀缓存快照；若尚未采样（全 0 初始态）返回 `None`。
    pub fn sampled_cache_snapshot(&self) -> Option<&CacheTelemetrySnapshot> {
        let slots = self.active_six_slots();
        self.active_cache_snapshot()
            .filter(|c| Self::is_cache_telemetry_sampled(c, slots))
    }

    /// 获取当前有效的星枢 6 槽位分布。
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

    /// 获取非全 0 的已采样星枢 6 槽位分布；全 0 时视为尚未采样返回 `None`。
    pub fn sampled_six_slots(&self) -> Option<&SixSlotBreakdown> {
        self.active_six_slots().filter(|s| s.total_tokens() > 0)
    }

    /// 查询当前选中模型是否支持思考强度调节（在目录已载入且匹配到模型时返回精确布尔值）。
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

    /// 消费 `ApiExtEvent` 并更新对话面板实时状态，按需返回 Toast `(消息文本, ok)`。
    pub fn apply_ext_event(&mut self, ev: &ApiExtEvent) -> Option<(String, bool)> {
        match ev {
            ApiExtEvent::Sessions(res) => {
                self.sessions_loading = false;
                match res {
                    Ok(list) => {
                        self.sessions = list.sessions.clone();
                        self.sessions_error = list.error.clone();
                        if let Some(sel) = self.selected_session_id.clone() {
                            if let Some(meta) = self.sessions.iter().find(|s| s.id == sel) {
                                self.selected_session_title = display_session_title(meta);
                                let next_sig = session_sync_sig(meta);
                                if let Some(prev_sig) = self.selected_session_sync_sig {
                                    if next_sig != prev_sig && !self.streaming && !self.frames_loading {
                                        self.pending_frames_refresh = Some(sel);
                                    }
                                }
                                self.selected_session_sync_sig = Some(next_sig);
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
                    if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                        self.selected_session_id = None;
                        self.selected_session_title = None;
                        self.selected_session_sync_sig = None;
                        self.pending_frames_refresh = None;
                        self.messages.clear();
                        self.tool_trace.clear();
                        self.clear_session_image_cache();
                    }
                    Some((format!("已归档会话 {}", short_id(session_id)), true))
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
                    Some((format!("已恢复会话 {}", short_id(session_id)), true))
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
                    if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                        self.selected_session_id = None;
                        self.selected_session_title = None;
                        self.selected_session_sync_sig = None;
                        self.pending_frames_refresh = None;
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
                    Some((format!("已彻底删除会话 {}", short_id(session_id)), true))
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

            ApiExtEvent::SessionCreated(res) => {
                self.create_session_busy = false;
                match res {
                    Ok(resp) => {
                        if let Some(hdr) = &resp.session {
                            let sid = hdr.id.clone();
                            self.selected_session_id = Some(sid.clone());
                            self.selected_session_title = Some(format!("新会话 ({})", short_id(&sid)));
                            self.messages.clear();
                            self.tool_trace.clear();
                            self.step_limit_banner = None;
                            self.frames_error = None;
                            // 将新会话置于列表前端以便立即可见
                            if !self.sessions.iter().any(|s| s.id == sid) {
                                self.sessions.insert(
                                    0,
                                    SessionMeta {
                                        id: sid.clone(),
                                        title: Some("新会话".to_string()),
                                        role: None,
                                        cwd: hdr.cwd.clone(),
                                        persona: hdr.persona.clone(),
                                        created_at: hdr.t.clone(),
                                        mtime: None,
                                        bytes: Some(0),
                                        frames: Some(0),
                                    },
                                );
                            }
                            return Some((format!("已创建新会话 {}", short_id(&sid)), true));
                        }
                        if let Some(err) = &resp.error {
                            if let Some(unsent) = self.pending_first_message.take() {
                                if self.input_text.is_empty() && !unsent.is_empty() {
                                    self.input_text = unsent;
                                }
                            }
                            return Some((format!("新建会话失败: {err}"), false));
                        }
                        Some(("新建会话完成".to_string(), true))
                    }
                    Err(e) => {
                        if let Some(unsent) = self.pending_first_message.take() {
                            if self.input_text.is_empty() && !unsent.is_empty() {
                                self.input_text = unsent;
                            }
                        }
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
                        if !self.streaming {
                            let (entries, traces) = build_entries_from_frames(&resp.frames);
                            self.messages = entries;
                            self.tool_trace = traces;
                            self.auto_scroll_bottom = true;
                        }
                    }
                    Err(e) => {
                        self.frames_error = Some(e.clone());
                        return Some((format!("加载会话帧失败: {e}"), false));
                    }
                }
                None
            }

            ApiExtEvent::TurnStream(sev) => self.apply_turn_stream_event(sev),

            ApiExtEvent::TurnSteer(res) => {
                self.steer_busy = false;
                match res {
                    Ok(r) if r.ok => {
                        let depth = r.queue_depth.unwrap_or(1);
                        Some((format!("已注入插话纠偏指令 (队列深度 {depth})"), true))
                    }
                    Ok(r) => Some((
                        r.error
                            .clone()
                            .unwrap_or_else(|| "插话纠偏未生效".to_string()),
                        false,
                    )),
                    Err(e) => Some((format!("插话纠偏失败: {e}"), false)),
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
                match res {
                    Ok(r) if r.ok && r.compacted => {
                        let note = format!(
                            "换气整理完成: 压缩 {} 帧，节省约 {} tokens",
                            r.compacted_frames, r.saved_tokens
                        );
                        self.last_compact_note = Some(note.clone());
                        self.messages.push(ChatEntry::SystemNotice {
                            kind: NoticeKind::Success,
                            title: "换气检查点压缩已完成".to_string(),
                            detail: format!(
                                "{} (保留尾帧 {} 条{})",
                                note,
                                r.kept_tail_frames,
                                r.ptr
                                    .as_deref()
                                    .map(|p| format!(", 门牌 {p}"))
                                    .unwrap_or_default()
                            ),
                        });
                        self.auto_scroll_bottom = true;
                        Some((note, true))
                    }
                    Ok(r) if r.ok => {
                        let note = r
                            .reason
                            .clone()
                            .unwrap_or_else(|| "当前上下文窗口健康，无需压缩".to_string());
                        self.last_compact_note = Some(note.clone());
                        Some((note, true))
                    }
                    Ok(r) => {
                        let msg = r
                            .error
                            .clone()
                            .or_else(|| r.reason.clone())
                            .unwrap_or_else(|| "换气整理失败".to_string());
                        Some((msg, false))
                    }
                    Err(e) => Some((format!("换气整理失败: {e}"), false)),
                }
            }

            ApiExtEvent::Questions(res) => {
                self.questions_loading = false;
                if let Ok(q) = res {
                    self.open_questions = q.open.clone();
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
                        if !resp.default_permission_mode.is_empty() {
                            let was_default = self.permission_mode == self.default_permission_mode;
                            self.default_permission_mode = resp.default_permission_mode.clone();
                            if was_default {
                                self.permission_mode = resp.default_permission_mode.clone();
                            }
                        }
                        if let Some(act) = &resp.active {
                            if self.selected_provider.is_none() && !act.provider.is_empty() {
                                self.selected_provider = Some(act.provider.clone());
                            }
                            if self.selected_model.is_none() && !act.model.is_empty() {
                                self.selected_model = Some(act.model.clone());
                            }
                            if !act.reasoning_effort.is_empty() {
                                self.reasoning_effort = act.reasoning_effort.clone();
                            }
                            if !act.permission_mode.is_empty() {
                                self.permission_mode = act.permission_mode.clone();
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
                            if !mc.permission_mode.is_empty() {
                                self.permission_mode = mc.permission_mode.clone();
                            }
                        }
                        let unsupported_reasoning =
                            self.current_model_supports_reasoning() == Some(false);
                        if unsupported_reasoning {
                            self.reasoning_effort = "off".to_string();
                        }
                        if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                            self.pending_engine_refresh = true;
                        }
                        let m_label = self
                            .selected_model
                            .as_deref()
                            .unwrap_or("默认模型");
                        if unsupported_reasoning {
                            Some((
                                format!("已切换模型 {m_label} · 思考强度 [不支持 · 已关闭]"),
                                true,
                            ))
                        } else {
                            let eff_label = reasoning_effort_label(&self.reasoning_effort);
                            Some((format!("已切换模型 {m_label} · 思考强度 [{eff_label}]"), true))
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
                                if !mc.permission_mode.is_empty() {
                                    self.permission_mode = mc.permission_mode.clone();
                                }
                                self.enforce_reasoning_capability();
                            }
                        }
                        self.engine_snapshot = Some(snap.clone());
                    }
                }
                None
            }

            _ => None,
        }
    }

    fn apply_turn_stream_event(&mut self, sev: &TurnStreamEvent) -> Option<(String, bool)> {
        match sev {
            TurnStreamEvent::Start {
                session_id,
                max_steps,
                continue_turn: _,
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
                self.last_emotion_analyzed_len = 0;
                self.emotion_parser.reset_turn();
                self.ensure_streaming_assistant();
                self.auto_scroll_bottom = true;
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
                if is_reasoning {
                    if let Some(ChatEntry::Assistant { reasoning, .. }) = self.messages.last_mut() {
                        reasoning.push_str(delta);
                    }
                } else {
                    // 流式经过纯 Rust 情绪解析器：剥离句内 `[e:...]` 微标记并实时产出情绪信号，同时隔离代码块
                    let parsed = self.emotion_parser.push_chunk(delta);
                    if !parsed.visible_text.is_empty() {
                        if let Some(ChatEntry::Assistant { text, .. }) = self.messages.last_mut() {
                            text.push_str(&parsed.visible_text);
                        }
                    }
                    for sig in parsed.signals {
                        self.apply_emotion_signal(sig);
                    }
                    // 按当前增量字数与标点停顿脉冲突升口型能量，驱动 Live2D / SoulRig 自然说话开合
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

                    if let Some(ChatEntry::Assistant { text, .. }) = self.messages.last() {
                        let cur_len = text.chars().count();
                        if (self.last_emotion_analyzed_len == 0 && cur_len >= 12)
                            || cur_len >= self.last_emotion_analyzed_len.saturating_add(120)
                        {
                            self.last_emotion_analyzed_len = cur_len;
                            if let Some(emo) = detect_reply_emotion_motion(text) {
                                self.pending_emotion_motion = Some(emo);
                            }
                        }
                    }
                }
                self.auto_scroll_bottom = true;
                None
            }

            TurnStreamEvent::Text { text } => {
                if text.is_empty() {
                    return None;
                }
                self.ensure_streaming_assistant();
                if let Some(ChatEntry::Assistant {
                    text: cur_text, ..
                }) = self.messages.last_mut()
                {
                    if cur_text.is_empty() {
                        *cur_text = text.clone();
                    }
                }
                self.auto_scroll_bottom = true;
                None
            }

            TurnStreamEvent::Tool {
                call_id,
                name,
                args,
                parallel,
            } => {
                self.finish_streaming_assistant_if_nonempty();
                // 工具调用阶段绝不把工具参数/JSON 喂给情绪词典，仅温和切入轻幅思索专注态
                self.apply_emotion_signal(EmotionSignal::new(
                    EmotionKind::Think,
                    0.32,
                    EmotionSource::ExplicitEvent,
                    0.85,
                ));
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
                self.auto_scroll_bottom = true;
                None
            }

            TurnStreamEvent::ToolResult {
                call_id,
                name,
                ok,
                content,
                parallel,
            } => {
                let res_summary = truncate_chars(content.trim(), 900);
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

                // 同步更新右栏工具轨迹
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
                self.auto_scroll_bottom = true;
                None
            }

            TurnStreamEvent::SteerApplied { count, texts, step } => {
                let detail = if texts.is_empty() {
                    format!(
                        "已于第 {} 步注入 {} 条插话纠偏指令",
                        step.unwrap_or(self.current_step),
                        count
                    )
                } else {
                    texts.join(" | ")
                };
                self.messages.push(ChatEntry::SystemNotice {
                    kind: NoticeKind::Info,
                    title: format!("插话纠偏已生效 ({count})"),
                    detail,
                });
                self.auto_scroll_bottom = true;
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
                self.auto_scroll_bottom = true;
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
                self.auto_scroll_bottom = true;
                Some((format!("已达 {step} 步预算上限，可一键继续续航"), true))
            }

            TurnStreamEvent::HmmPush {
                ptr,
                snippet,
                weight,
                node_id: _,
                topic_shifted,
            } => {
                self.messages.push(ChatEntry::HmmPush {
                    ptr: ptr.clone(),
                    snippet: snippet.clone(),
                    weight: *weight,
                    topic_shifted: *topic_shifted,
                });
                self.auto_scroll_bottom = true;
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
                self.auto_scroll_bottom = true;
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
                self.auto_scroll_bottom = true;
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
                if let Some(latest_reply) = self.latest_assistant_reply_text() {
                    if self.pending_emotion_motion.is_none() {
                        if let Some(emo) = detect_reply_emotion_motion(&latest_reply) {
                            self.pending_emotion_motion = Some(emo);
                        }
                    }
                    let whisper = clean_reply_for_speech_or_whisper(&latest_reply, 42);
                    if !whisper.is_empty() {
                        self.pending_companion_whisper = Some(whisper);
                    }
                }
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
                self.auto_scroll_bottom = true;
                None
            }

            TurnStreamEvent::Error { message } => {
                self.finish_streaming_assistant();
                self.messages.push(ChatEntry::SystemNotice {
                    kind: NoticeKind::Error,
                    title: "流式执行异常".to_string(),
                    detail: message.clone(),
                });
                self.auto_scroll_bottom = true;
                Some((format!("对话流错误: {}", truncate_chars(message, 80)), false))
            }

            TurnStreamEvent::End {
                session_id,
                steps,
                max_steps,
                max_steps_reached,
                can_continue,
                aborted: _,
                loop_guard_triggered: _,
            } => {
                self.streaming = false;
                self.abort_busy = false;
                self.finish_streaming_assistant();
                if let Some(latest_reply) = self.latest_assistant_reply_text() {
                    if self.pending_emotion_motion.is_none() {
                        if let Some(emo) = detect_reply_emotion_motion(&latest_reply) {
                            self.pending_emotion_motion = Some(emo);
                        }
                    }
                    let whisper = clean_reply_for_speech_or_whisper(&latest_reply, 42);
                    if !whisper.is_empty() {
                        self.pending_companion_whisper = Some(whisper);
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
                self.auto_scroll_bottom = true;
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
            TurnStreamEvent::ApprovalRequest {
                question_id,
                question,
                detail: _,
                options: _,
            } => {
                self.pending_questions_refresh = true;
                self.telemetry_drawer_open = true;
                self.push_tool_trace(ToolTraceEntry {
                    call_id: if question_id.is_empty() {
                        None
                    } else {
                        Some(question_id.clone())
                    },
                    name: "权限审批".to_string(),
                    summary: truncate_chars(question, 72),
                    ok: None,
                    parallel: false,
                });
                Some((format!("等待审批确认: {}", truncate_chars(question, 42)), true))
            }
            TurnStreamEvent::ApprovalResolved {
                question_id,
                decision,
                answer,
            } => {
                self.pending_questions_refresh = true;
                let summary = if answer.is_empty() { decision } else { answer };
                let allowed = !matches!(decision.as_str(), "deny" | "reject" | "cancelled");
                let mut updated = false;
                for tr in self.tool_trace.iter_mut().rev() {
                    let id_match = !question_id.is_empty()
                        && tr.call_id.as_deref() == Some(question_id.as_str());
                    if id_match || (tr.name == "权限审批" && tr.ok.is_none()) {
                        tr.ok = Some(allowed);
                        tr.summary = truncate_chars(summary, 72);
                        updated = true;
                        break;
                    }
                }
                if !updated {
                    self.push_tool_trace(ToolTraceEntry {
                        call_id: if question_id.is_empty() {
                            None
                        } else {
                            Some(question_id.clone())
                        },
                        name: "审批已处理".to_string(),
                        summary: truncate_chars(summary, 72),
                        ok: Some(allowed),
                        parallel: false,
                    });
                }
                None
            }
            TurnStreamEvent::CompanionAction { .. } => None,
            TurnStreamEvent::DelegatedTaskOpened { .. } => None,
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
        let tail = self.emotion_parser.finish_turn();
        if let Some(ChatEntry::Assistant {
            text,
            reasoning,
            streaming,
            ..
        }) = self.messages.last_mut()
        {
            if !tail.visible_text.is_empty() {
                text.push_str(&tail.visible_text);
            }
            *streaming = false;
            if text.is_empty() && reasoning.is_empty() {
                self.messages.pop();
            }
        }
        for sig in tail.signals {
            self.apply_emotion_signal(sig);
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
            *streaming = false;
            if text.is_empty() && reasoning.is_empty() {
                self.messages.pop();
            }
        }
    }

    fn push_tool_trace(&mut self, item: ToolTraceEntry) {
        self.tool_trace.push(item);
        if self.tool_trace.len() > 16 {
            let drain_n = self.tool_trace.len() - 16;
            self.tool_trace.drain(0..drain_n);
        }
    }

    /// 触发发送消息（支持纯文本、纯图片或图文混排）或流式插话纠偏。
    fn trigger_send_or_steer(&mut self, api: &ApiHub) {
        let trimmed = self.input_text.trim().to_string();
        if trimmed.is_empty() && self.pending_images.is_empty() {
            return;
        }
        if self.viewing_archived_session.is_some() {
            self.pending_companion_toast = Some((
                "当前处于已归档会话只读视图，请先点击「恢复会话」后再发送消息".to_string(),
                false,
            ));
            return;
        }

        if self.streaming {
            if trimmed.is_empty() {
                self.pending_companion_toast =
                    Some(("流式运行中插话纠偏需要输入文字指令".to_string(), false));
                return;
            }
            if let Some(sid) = self
                .streaming_session_id
                .clone()
                .or_else(|| self.selected_session_id.clone())
            {
                self.input_text.clear();
                self.steer_busy = true;
                self.messages.push(ChatEntry::User {
                    text: trimmed.clone(),
                    time: Some("实时插话".to_string()),
                    is_steer: true,
                    images: Vec::new(),
                });
                let (_, preheat) =
                    analyze_user_message_with_profile(&trimmed, self.stage_director.profile());
                if let Some(sig) = preheat {
                    self.apply_emotion_signal(sig);
                }
                self.auto_scroll_bottom = true;
                api.steer_turn(sid, trimmed);
            }
            return;
        }

        if let Some(sid) = self.selected_session_id.clone() {
            self.input_text.clear();
            self.launch_user_turn(api, sid, trimmed);
        } else {
            // 尚未选中会话时，先静默创建会话并暂存首句（含纯图片空串）待发送
            self.input_text.clear();
            self.pending_first_message = Some(trimmed);
            if !self.create_session_busy {
                self.create_session_busy = true;
                api.create_session(None);
            }
        }
    }

    /// 迷你伴随态一键速聊复用同一套 Harness 流式通道。
    pub fn quick_send_companion(&mut self, api: &ApiHub, text: String) {
        let trimmed = text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.input_text = trimmed;
        self.trigger_send_or_steer(api);
    }

    fn launch_user_turn(&mut self, api: &ApiHub, sid: String, text: String) {
        self.step_limit_banner = None;
        self.viewing_archived_session = None;
        self.emotion_parser.reset_turn();
        // 阶段 A：用户刚发完消息、模型首字未到前，0 Token 倾听预热（含代码/噪声净化与限幅）
        if !text.trim().is_empty() {
            let (_, preheat) =
                analyze_user_message_with_profile(&text, self.stage_director.profile());
            if let Some(sig) = preheat {
                self.apply_emotion_signal(sig);
            }
        }
        let drained_pending = std::mem::take(&mut self.pending_images);
        if matches!(self.preview_lightbox, Some(ImageLightbox::Pending(_))) {
            self.preview_lightbox = None;
        }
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
        self.auto_scroll_bottom = true;
        self.enforce_reasoning_capability();
        let opt_text = if text.trim().is_empty() {
            None
        } else {
            Some(text)
        };
        let mut req = TurnRequest::new(sid, opt_text, ms, false)
            .with_model_override(
                self.selected_provider.clone(),
                self.selected_model.clone(),
                Some(self.effective_reasoning_effort()),
            )
            .with_permission_mode(Some(self.permission_mode.clone()));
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
        self.auto_scroll_bottom = true;
        self.enforce_reasoning_capability();
        let req = TurnRequest::new(sid, None, max_steps, true)
            .with_model_override(
                self.selected_provider.clone(),
                self.selected_model.clone(),
                Some(self.effective_reasoning_effort()),
            )
            .with_permission_mode(Some(self.permission_mode.clone()));
        api.start_turn_stream_with_request(req);
    }
}

/// Chat 右侧/舞台实时 60fps SoulRig 伴随上下文（同时支持 SoulRig v3 31 层活体与 2D/程序化 Live2D 舞台）。
pub struct ChatCompanionContext<'a> {
    pub live2d: &'a mut Live2DState,
    pub live2d_bank: &'a mut Live2DTextureBank,
    pub soulrig: &'a mut SoulRigStageController,
    pub frame_id: u64,
    pub dt: f32,
    pub floating_open: bool,
}

/// 内部统一舞台渲染上下文：兼容纯 Live2D（`render_chat_panel_with_stage`）与 SoulRig v3 伴随态（`render_chat_panel_with_companion`）。
struct StageAvatarContext<'a> {
    live2d: Option<&'a mut Live2DState>,
    live2d_bank: Option<&'a mut Live2DTextureBank>,
    soulrig: Option<&'a mut SoulRigStageController>,
    frame_id: u64,
    dt: f32,
    floating_open: bool,
}

/// 渲染原生真 SSE 流式对话工作台（向后兼容入口，不挂接外部 Live2D / SoulRig 舞台实例）。
pub fn render_chat_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    elapsed: f32,
) {
    render_chat_panel_with_stage(ui, api, state, None, None, health, status, elapsed, 1.0 / 60.0);
}

/// 渲染三机位弹性舞台对话工作台（挂接 Live2D 舞台实例，支持无头测试与独立舞台调用）：
/// - 显式开关三机位：`杂谈直播`（Live2D / SoulRig 大画幅舞台 + 流式对话）/ `工作投屏`（全宽文档代码 + 可拖拽折叠画中画 PiP）/ `经典三栏`；
/// - 左侧会话列表与右侧实时体征默认收缩，通过顶部控制条一键展开/收起；
/// - 实时接线纯 Rust 四层情绪导演引擎与 5 档调参倾向预设，驱动呼吸、歪头、腮红与口型。
#[allow(clippy::too_many_arguments)]
pub fn render_chat_panel_with_stage(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    live2d_state: Option<&mut Live2DState>,
    live2d_bank: Option<&mut Live2DTextureBank>,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    elapsed: f32,
    dt: f32,
) {
    let avatar = if live2d_state.is_some() || live2d_bank.is_some() {
        Some(StageAvatarContext {
            live2d: live2d_state,
            live2d_bank,
            soulrig: None,
            frame_id: 0,
            dt,
            floating_open: false,
        })
    } else {
        None
    };
    render_chat_panel_inner(ui, api, state, avatar, health, status, elapsed, dt);
}

/// 渲染原生真 SSE 流式对话工作台，融合三机位弹性舞台、4 层情绪导演引擎与 60fps SoulRig v3 灵境伴随。
pub fn render_chat_panel_with_companion(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    elapsed: f32,
    companion: Option<ChatCompanionContext<'_>>,
) {
    let (avatar, dt) = match companion {
        Some(c) => {
            let dt = c.dt;
            (
                Some(StageAvatarContext {
                    live2d: Some(c.live2d),
                    live2d_bank: Some(c.live2d_bank),
                    soulrig: Some(c.soulrig),
                    frame_id: c.frame_id,
                    dt,
                    floating_open: c.floating_open,
                }),
                dt,
            )
        }
        None => (None, 1.0 / 60.0),
    };
    render_chat_panel_inner(ui, api, state, avatar, health, status, elapsed, dt);
}

#[allow(clippy::too_many_arguments)]
fn render_chat_panel_inner(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    mut avatar: Option<StageAvatarContext<'_>>,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    elapsed: f32,
    dt: f32,
) {
    state.ensure_loaded(api);
    state.drain_async_image_workers(ui.ctx());

    // 若之前自动创建了会话并挂起了首句（支持纯文字、纯图片或图文混排），
    // 严格在非流式且会话 ID 已就绪时才 take，绝不因元组求值提前吞掉首句
    if !state.streaming {
        if let Some(sid) = state.selected_session_id.clone() {
            if let Some(first_msg) = state.pending_first_message.take() {
                state.launch_user_turn(api, sid, first_msg);
            }
        }
    }

    // 回合结束或切换模型后自动拉取最新 Harness 引擎遥测快照（六槽位 + 前缀缓存 + 子任务树）
    if state.pending_engine_refresh {
        state.pending_engine_refresh = false;
        if let Some(sid) = state.selected_session_id.clone() {
            state.engine_loading = true;
            api.fetch_harness_engine(sid);
        }
    }
    if state.pending_questions_refresh {
        state.pending_questions_refresh = false;
        state.questions_loading = true;
        api.fetch_questions();
    }

    // 推进纯 Rust 四层情绪导演引擎（60fps 连续阻尼曲线）并把待消费的情绪动作同步到 Live2D / SoulRig 状态
    let step_dt = if dt > 0.0001 {
        dt
    } else {
        ui.input(|i| i.stable_dt)
    }
    .clamp(0.001, 0.05);
    let speak_energy = if state.streaming {
        state.streaming_text_energy
    } else {
        0.0
    };
    state.last_rig_frame = state.stage_director.tick(step_dt, speak_energy);
    if let Some((sig, inst)) = state.pending_live2d_trigger.take() {
        if let Some(l2d) = avatar.as_mut().and_then(|a| a.live2d.as_deref_mut()) {
            apply_director_emotion_to_live2d(l2d, &sig, &inst);
        }
    }

    let tp = active_palette();
    let avail = ui.available_size();
    let total_w = avail.x.max(640.0);
    let total_h = avail.y.max(440.0);
    let gap = 10.0_f32;
    let strip_h = 38.0_f32;
    let body_h = (total_h - strip_h - 8.0).max(360.0);

    // ── 顶部全局舞台控制条（默认收缩左右抽屉开关 + 显式三机位切换 + 调参倾向快切） ──
    render_stage_control_strip(ui, api, state, total_w, strip_h, elapsed);
    ui.add_space(8.0);

    // 计算按需展开的左右抽屉宽度（默认均为 false，即 0px，把完整舞台交还给直播间与对话）
    let (left_open_w, right_open_w) = if total_w >= 1040.0 {
        (232.0_f32, 252.0_f32)
    } else if total_w >= 860.0 {
        (206.0_f32, 224.0_f32)
    } else {
        (188.0_f32, 200.0_f32)
    };
    let left_w = if state.sessions_drawer_open { left_open_w } else { 0.0 };
    let right_w = if state.telemetry_drawer_open { right_open_w } else { 0.0 };
    let used_gaps = (if left_w > 0.0 { gap } else { 0.0 }) + (if right_w > 0.0 { gap } else { 0.0 });
    let main_w = (total_w - left_w - right_w - used_gaps).max(320.0);

    let mut work_chat_rect: Option<Rect> = None;
    let mut debug_hud_hovered = false;

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        // ── 左抽屉（默认收缩）：暗玻璃会话导航列 ─────────────────────────────
        if state.sessions_drawer_open {
            ui.allocate_ui_with_layout(
                vec2(left_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_left_sessions_column(ui, api, state, left_w, body_h, elapsed);
                },
            );
        }

        // ── 中间主区域：按用户显式选择的三机位模式渲染 ───────────────────────
        match state.stage_mode {
            StageMode::TalkLive => {
                // 杂谈直播态：左侧可拖拽调节比例的 Live2D / SoulRig 大舞台 + 中间竖向分割手柄 + 右侧流式对话区
                let splitter_w = 10.0_f32;
                let avail_pair_w = (main_w - splitter_w).max(480.0);
                let min_stage_w = 220.0_f32;
                let min_chat_w = 300.0_f32;
                let max_stage_w = (avail_pair_w - min_chat_w).max(min_stage_w);
                let ratio = state.talk_live_stage_ratio.clamp(0.24, 0.72);
                let stage_w = (avail_pair_w * ratio).clamp(min_stage_w, max_stage_w);
                let chat_w = (avail_pair_w - stage_w).max(min_chat_w);

                // 内部横向使用 0 间距，由中间 10px 可拖拽分割手柄自然留白
                ui.allocate_ui_with_layout(
                    vec2(main_w, body_h),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;

                        ui.allocate_ui_with_layout(
                            vec2(stage_w, body_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                debug_hud_hovered = render_talk_live_stage_card(
                                    ui,
                                    state,
                                    avatar.as_mut(),
                                    stage_w,
                                    body_h,
                                    elapsed,
                                    step_dt,
                                );
                            },
                        );

                        // 可拖拽竖向分割手柄：悬停亮极光微光，拖动丝滑调比例，双击复位 45%
                        let (sep_rect, sep_resp) =
                            ui.allocate_exact_size(vec2(splitter_w, body_h), Sense::click_and_drag());
                        let sep_active = sep_resp.hovered() || sep_resp.dragged();
                        if sep_active {
                            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                        }
                        if sep_resp.dragged() {
                            let next_stage_w =
                                (stage_w + sep_resp.drag_delta().x).clamp(min_stage_w, max_stage_w);
                            state.talk_live_stage_ratio =
                                (next_stage_w / avail_pair_w).clamp(0.24, 0.72);
                        }
                        if sep_resp.double_clicked() {
                            state.talk_live_stage_ratio = 0.45;
                        }
                        {
                            let p = ui.painter();
                            let cx = sep_rect.center().x;
                            let line_col = if sep_resp.dragged() {
                                palette::with_alpha(tp.accent_highlight, 220)
                            } else if sep_resp.hovered() {
                                palette::with_alpha(tp.accent_highlight, 145)
                            } else {
                                palette::with_alpha(tp.border_glass, 86)
                            };
                            p.line_segment(
                                [
                                    pos2(cx, sep_rect.top() + 24.0),
                                    pos2(cx, sep_rect.bottom() - 24.0),
                                ],
                                Stroke::new(if sep_active { 2.0_f32 } else { 1.0_f32 }, line_col),
                            );
                            // 中央三颗微光抓点，提示用户可左右拖动
                            let dot_alpha = if sep_active { 220 } else { 105 };
                            let dot_col = palette::with_alpha(tp.accent_highlight, dot_alpha);
                            for dy in [-8.0_f32, 0.0, 8.0] {
                                p.circle_filled(
                                    pos2(cx, sep_rect.center().y + dy),
                                    if sep_active { 2.0 } else { 1.4 },
                                    dot_col,
                                );
                            }
                        }
                        let _ = sep_resp.on_hover_text("左右拖动调节 Live2D 与对话框比例，双击复位");

                        ui.allocate_ui_with_layout(
                            vec2(chat_w, body_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                render_center_chat_column(
                                    ui, api, state, health, chat_w, body_h, elapsed,
                                );
                            },
                        );
                    },
                );
            }
            StageMode::WorkScreenShare => {
                // 工作投屏态：100% 宽屏文档/代码对话区 + 右上角精致可折叠 Live2D / SoulRig 画中画（PiP）
                let origin = ui.cursor().min;
                work_chat_rect = Some(Rect::from_min_size(origin, vec2(main_w, body_h)));
                ui.allocate_ui_with_layout(
                    vec2(main_w, body_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        render_center_chat_column(ui, api, state, health, main_w, body_h, elapsed);
                    },
                );
            }
            StageMode::Classic => {
                // 经典三栏态：完整保留三栏对话流与右栏灵境伴随 PiP，方便直观切换
                ui.allocate_ui_with_layout(
                    vec2(main_w, body_h),
                    Layout::top_down(Align::Min),
                    |ui| {
                        render_center_chat_column(ui, api, state, health, main_w, body_h, elapsed);
                    },
                );
            }
        }

        // ── 右抽屉（默认收缩）：60fps 灵境伴随控制 + 实时体征 + 待你拍板 ask_user + 工具轨迹 ──
        if state.telemetry_drawer_open {
            ui.allocate_ui_with_layout(
                vec2(right_w, body_h),
                Layout::top_down(Align::Min),
                |ui| {
                    render_right_telemetry_column(
                        ui,
                        api,
                        state,
                        health,
                        status,
                        right_w,
                        body_h,
                        elapsed,
                        avatar.as_mut(),
                    );
                },
            );
        }
    });

    // 工作投屏态画中画（PiP）浮层：在模态窗、模型选择器、图片灯箱与会话弹窗关闭时叠画于安全区内
    if state.stage_mode == StageMode::WorkScreenShare
        && !state.prompt_modal_open
        && !state.model_picker_open
        && state.preview_lightbox.is_none()
        && state.session_menu_id.is_none()
        && state.pending_session_action.is_none()
    {
        if let Some(chat_rect) = work_chat_rect {
            render_work_pip_overlay(
                ui.ctx(),
                chat_rect,
                state,
                avatar.as_mut(),
                elapsed,
                step_dt,
            );
        }
    }

    // 推进动作自动回正（演完柔和退回 Idle 待机）与调试参数框空闲自动退出计时器
    state.tick_stage_timers(
        step_dt,
        avatar.as_mut().and_then(|a| a.live2d.as_deref_mut()),
        debug_hud_hovered,
    );

    // ── Prompt 预览暗玻璃模态窗与统一图片灯箱浮层 ─────────────────────────
    if state.prompt_modal_open {
        render_prompt_preview_modal(ui.ctx(), api, state, elapsed);
    }
    if state.preview_lightbox.is_some() {
        render_image_lightbox_overlay(ui.ctx(), state, elapsed);
    }
}

/// 顶部紧凑舞台控制条：左右默认收缩抽屉开关 + 显式三机位切换 + 调参倾向快切（全量适配 4 主题浅/深色）
fn render_stage_control_strip(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    width: f32,
    height: f32,
    elapsed: f32,
) {
    let tp = active_palette();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    paint_glass_panel(
        ui.painter(),
        rect,
        11.0,
        tp.bg_glass_strong,
        tp.accent_highlight,
        false,
    );

    let inner = rect.shrink2(vec2(10.0, 4.0));
    let mut strip_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    strip_ui.spacing_mut().item_spacing.x = 6.0;

    // 1. 左侧：默认收缩的「会话」列表开关 + 快捷新建会话
    let sess_label = if state.sessions.is_empty() {
        "会话".to_string()
    } else {
        format!("会话 ({})", state.sessions.len())
    };
    if mini_chip_button(
        &mut strip_ui,
        &sess_label,
        state.sessions_drawer_open,
        tp.accent_secondary,
    )
    .on_hover_text(if state.sessions_drawer_open {
        "收起左侧会话列表"
    } else {
        "展开左侧会话列表"
    })
    .clicked()
    {
        state.sessions_drawer_open = !state.sessions_drawer_open;
        if state.sessions_drawer_open {
            state.sessions_loading = true;
            if state.show_archived {
                api.fetch_archived_sessions();
            } else {
                api.fetch_sessions();
            }
        }
    }

    if !state.sessions_drawer_open {
        if mini_chip_button(
            &mut strip_ui,
            "+ 新会话",
            state.create_session_busy,
            tp.accent_highlight,
        )
        .clicked()
            && !state.create_session_busy
        {
            state.viewing_archived_session = None;
            state.create_session_busy = true;
            api.create_session(None);
        }
    }

    strip_ui.add_space(6.0);

    // 2. 中部：显式三机位弹性舞台开关（严格手动指定，绝不算法乱猜）
    for (mode, label, accent, tip) in [
        (
            StageMode::TalkLive,
            "杂谈直播",
            tp.accent_highlight,
            "杂谈直播态：大画幅 Live2D / SoulRig 舞台 + 流式对话区（动作幅度 100%）",
        ),
        (
            StageMode::WorkScreenShare,
            "工作投屏",
            tp.accent_secondary,
            "工作投屏态：宽屏代码/文档阅读 + 右上角可拖拽折叠画中画（动作微敛 72%）",
        ),
        (
            StageMode::Classic,
            "经典三栏",
            tp.accent_primary,
            "经典三栏态：展开左右抽屉并启用右栏灵境伴随卡，回归经典三栏工作台",
        ),
    ] {
        let active = state.stage_mode == mode;
        if mini_chip_button(&mut strip_ui, label, active, accent)
            .on_hover_text(tip)
            .clicked()
            && !active
        {
            state.set_stage_mode(mode);
        }
    }

    // 3. 右侧：情绪倾向快切 + 调试参数条 + 默认收缩的「实时体征」列表开关
    strip_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        let pending_q = state.open_questions.len();
        let telem_label = if pending_q > 0 {
            format!("实时体征 · 待拍板 {pending_q}")
        } else if state.streaming {
            "实时体征 · 运行中".to_string()
        } else {
            "实时体征".to_string()
        };
        let telem_accent = if pending_q > 0 {
            palette::AMBER
        } else {
            tp.accent_primary
        };
        if mini_chip_button(
            ui,
            &telem_label,
            state.telemetry_drawer_open || pending_q > 0,
            telem_accent,
        )
        .on_hover_text(if state.telemetry_drawer_open {
            "收起右侧实时体征、待拍板与工具轨迹面板"
        } else {
            "展开右侧实时体征、待拍板与工具轨迹面板"
        })
        .clicked()
        {
            state.telemetry_drawer_open = !state.telemetry_drawer_open;
        }

        // 情绪参数调试条按需开关（正式态默认关闭零遮挡；打开可试演并在空闲 6s 后自动收起）
        if state.stage_mode != StageMode::Classic {
            if mini_chip_button(ui, "调试", state.emotion_debug_hud_open, tp.accent_secondary)
                .on_hover_text(if state.emotion_debug_hud_open {
                    "关闭情绪动作参数调试条"
                } else {
                    "临时展开情绪动作参数条并试演（无操作 6 秒后自动收起）"
                })
                .clicked()
            {
                state.toggle_emotion_debug_hud();
            }
        }

        // 5 档调参倾向快切胶囊（点击即切换，实时联动情绪识别与动作幅度随机区间）
        let preset = state.stage_director.profile().preset;
        let happy_band = state.stage_director.profile().motion_band_for(EmotionKind::Happy);
        let bias_label = format!("倾向: {}", preset.label_zh());
        if mini_chip_button(
            ui,
            &bias_label,
            preset != TuningBiasPreset::Balanced,
            tp.accent_highlight,
        )
        .on_hover_text(format!(
            "点击循环切换 5 档调参倾向（当前「{}」，开心动作随机幅度 [{:.2}x .. {:.2}x]）",
            preset.label_zh(),
            happy_band.amp_min,
            happy_band.amp_max
        ))
        .clicked()
        {
            state.cycle_tuning_bias();
        }

        let _ = elapsed;
    });
}

fn stage_cover_uv(rect: Rect, tex_size: egui::Vec2) -> Rect {
    let rw = rect.width().max(1.0);
    let rh = rect.height().max(1.0);
    let tw = tex_size.x.max(1.0);
    let th = tex_size.y.max(1.0);
    let r_aspect = rw / rh;
    let t_aspect = tw / th;
    if t_aspect > r_aspect {
        let keep_u = (r_aspect / t_aspect).clamp(0.05, 1.0);
        let u0 = (1.0 - keep_u) * 0.5;
        Rect::from_min_max(pos2(u0, 0.0), pos2(1.0 - u0, 1.0))
    } else {
        let keep_v = (t_aspect / r_aspect).clamp(0.05, 1.0);
        let v0 = (1.0 - keep_v) * 0.5;
        Rect::from_min_max(pos2(0.0, v0), pos2(1.0, 1.0 - v0))
    }
}

/// 统一渲染杂谈直播大舞台 / 工作投屏画中画里的角色画布：
/// - 若 `SoulRig v3` 活体已启用且具备 GL 上下文，直接走 60fps OpenGL 活体 + 四层情绪参数联动；
/// - 否则无缝走 `render_live2d_vtuber_stage`（36 切片双世界立绘 / 程序化守护形态），并在语音播报时推进 PCM 口型；
/// - 无头单测或未挂接舞台实例时渲染 4 主题自适应玻璃占位卡片。
#[allow(clippy::too_many_arguments)]
fn render_stage_avatar_surface(
    ui: &mut Ui,
    state: &ChatPanelState,
    avatar: Option<&mut StageAvatarContext<'_>>,
    size: egui::Vec2,
    elapsed: f32,
    dt: f32,
    is_pip: bool,
) {
    let tp = active_palette();
    let cur_theme = active_theme();
    let rounding: u8 = if is_pip { 12 } else { 14 };
    let target_size = vec2(size.x.max(40.0), size.y.max(40.0));

    if let Some(ctx) = avatar {
        if let (Some(l2d), Some(bank)) = (ctx.live2d.as_deref_mut(), ctx.live2d_bank.as_deref_mut()) {
            let soulrig_active = ctx
                .soulrig
                .as_deref()
                .is_some_and(SoulRigStageController::is_render_active);
            if soulrig_active {
                let sr = ctx.soulrig.as_deref_mut().expect("checked active");
                if l2d.active_theme != cur_theme {
                    l2d.sync_theme(cur_theme);
                }
                bank.sync_theme(ui.ctx(), cur_theme);

                let step_dt = dt.clamp(0.001, 0.05);
                let rig = &state.last_rig_frame;
                l2d.streaming_energy = l2d.streaming_energy.max(rig.mouth_open * 0.92);
                l2d.streaming_speaking = l2d.streaming_speaking || rig.mouth_open > 0.08;
                l2d.tick(step_dt);
                let follow_k = (1.0 - (-step_dt * 10.0).exp()).clamp(0.05, 0.45);
                let rig_roll = (rig.head_roll / 16.0).clamp(-1.35, 1.35);
                let rig_yaw = (rig.head_yaw / 22.0).clamp(-1.25, 1.25);
                let rig_pitch = (rig.head_pitch / 20.0).clamp(-1.10, 1.10);
                let rig_sway = (rig.body_sway / 9.5).clamp(-1.15, 1.15);
                l2d.head_roll.pos += (rig_roll - l2d.head_roll.pos) * follow_k * 0.55;
                l2d.head_yaw.pos += (rig_yaw - l2d.head_yaw.pos) * follow_k * 0.50;
                l2d.head_pitch.pos += (rig_pitch - l2d.head_pitch.pos) * follow_k * 0.45;
                l2d.body_sway.pos += (rig_sway - l2d.body_sway.pos) * follow_k * 0.55;
                if rig.blush > 0.04 {
                    l2d.blush_alpha = l2d.blush_alpha.max(rig.blush * 0.92);
                }

                let (rect, resp) = ui.allocate_exact_size(target_size, Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                if let Some(pos) = resp.hover_pos() {
                    let nx = ((pos.x - rect.center().x) / (rect.width() * 0.5).max(1.0))
                        .clamp(-1.0, 1.0);
                    let ny = ((pos.y - rect.center().y) / (rect.height() * 0.5).max(1.0))
                        .clamp(-1.0, 1.0);
                    l2d.set_pointer_normalized(nx, ny);
                }
                if resp.clicked() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let nx = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                        let ny = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
                        if let Some(outcome) = sr.interact_manifest_at(nx, ny) {
                            l2d.speak(outcome.whisper, 3.6);
                        } else {
                            let _ = sr.play_motion("wave_hello");
                            l2d.speak("我在这里听着呢，随时吩咐。", 3.0);
                        }
                    }
                }

                let painter = ui.painter_at(rect);
                let cr = CornerRadius::same(rounding);
                painter.rect_filled(rect, cr, tp.bg_void);
                if let Some(bg) = bank.backdrop_for_theme(cur_theme) {
                    let uv = stage_cover_uv(rect, bg.size_vec2());
                    let bg_alpha = if is_pip { 192 } else { 222 };
                    painter.image(
                        bg.id(),
                        rect,
                        uv,
                        Color32::from_rgba_unmultiplied(255, 255, 255, bg_alpha),
                    );
                    let veil = match cur_theme {
                        crate::theme::ThemeId::YanqingObsidian => {
                            Color32::from_rgba_unmultiplied(7, 10, 18, if is_pip { 84 } else { 62 })
                        }
                        crate::theme::ThemeId::DeepSeekWhale => {
                            Color32::from_rgba_unmultiplied(4, 12, 28, if is_pip { 74 } else { 52 })
                        }
                        crate::theme::ThemeId::MoonlightGlass => {
                            Color32::from_rgba_unmultiplied(10, 9, 29, if is_pip { 92 } else { 76 })
                        }
                        crate::theme::ThemeId::CeladonLight => Color32::from_rgba_unmultiplied(
                            243,
                            247,
                            244,
                            if is_pip { 196 } else { 182 },
                        ),
                    };
                    painter.rect_filled(rect, cr, veil);
                }

                let voice_energy = state
                    .streaming_speech_energy()
                    .max(sr.lip_level())
                    .max(rig.mouth_open)
                    .clamp(0.0, 1.0);
                let ring_r = (rect.width().min(rect.height()) * 0.34).clamp(34.0, 118.0);
                paint_voice_aura_ring(
                    &painter,
                    rect.center() + vec2(0.0, rect.height() * 0.04),
                    ring_r,
                    voice_energy,
                    elapsed,
                    tp.accent_primary,
                    tp.accent_secondary,
                    tp.accent_highlight,
                );

                let draw_rect = rect.shrink(if is_pip { 2.0 } else { 4.0 });
                let gl_ok = sr.paint_gl_pip(
                    &painter,
                    ctx.frame_id,
                    ui.clip_rect().intersect(rect),
                    draw_rect,
                    l2d,
                    step_dt,
                );
                if !gl_ok {
                    if let Some(tex) = bank.texture_for_action(l2d.action) {
                        let ts = tex.size_vec2();
                        let aspect = (ts.x / ts.y.max(1.0)).clamp(0.45, 1.6);
                        let h = draw_rect.height();
                        let w = (h * aspect).min(draw_rect.width());
                        let img_rect = Rect::from_center_size(
                            draw_rect.center() + vec2(0.0, 4.0 - l2d.bounce * 3.0),
                            vec2(w, h),
                        );
                        painter.image(
                            tex.id(),
                            img_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }

                if !is_pip && !state.emotion_debug_hud_open {
                    if let Some((line, expire_at)) = &l2d.speech {
                        if l2d.elapsed < *expire_at && !line.trim().is_empty() {
                            let bar_rect = Rect::from_min_max(
                                pos2(rect.left() + 12.0, rect.bottom() - 34.0),
                                pos2(rect.right() - 12.0, rect.bottom() - 10.0),
                            );
                            painter.rect_filled(
                                bar_rect,
                                CornerRadius::same(9),
                                palette::with_alpha(tp.bg_glass_strong, 214),
                            );
                            painter.rect_stroke(
                                bar_rect,
                                CornerRadius::same(9),
                                Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 145)),
                                StrokeKind::Inside,
                            );
                            painter.text(
                                bar_rect.center(),
                                Align2::CENTER_CENTER,
                                truncate_chars(line.trim(), 28),
                                FontId::proportional(11.0),
                                tp.text_primary,
                            );
                        }
                    }
                }

                painter.rect_stroke(
                    rect,
                    cr,
                    Stroke::new(
                        1.0_f32,
                        palette::mix_color(
                            tp.border_glass,
                            tp.accent_highlight,
                            0.20 + 0.45 * voice_energy,
                            (130.0 + 90.0 * voice_energy).min(230.0) as u8,
                        ),
                    ),
                    StrokeKind::Inside,
                );
                return;
            }

            // 2D Live2D / 程序化形态回退路径：若 SoulRig 音频正在播报则同步推进 PCM 口型
            if let Some(sr) = ctx.soulrig.as_deref_mut() {
                if sr.is_voice_playing() {
                    sr.tick_voice_only(l2d, dt.clamp(0.001, 0.05));
                }
            }
            let _ = render_live2d_vtuber_stage(
                ui,
                l2d,
                bank,
                &state.last_rig_frame,
                target_size,
                elapsed,
                dt,
                is_pip,
            );
            return;
        }
    }

    // 无图形后端或无头单测时渲染 4 主题自适应玻璃占位舞台
    let (r, _) = ui.allocate_exact_size(target_size, Sense::hover());
    paint_glass_panel(
        ui.painter(),
        r,
        rounding as f32,
        tp.bg_glass_strong,
        tp.accent_highlight,
        !is_pip,
    );
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        if is_pip {
            "占位 Live2D"
        } else {
            "直播舞台 · 占位 Live2D"
        },
        FontId::proportional(if is_pip { 11.0 } else { 13.0 }),
        tp.text_secondary,
    );
}

/// 杂谈直播态左侧大画幅 Live2D / SoulRig 舞台卡片：
/// - 正式启用态（默认）保持 100% 纯净无参数框零遮挡；
/// - 仅当用户手动点开顶栏「调试」或试演时，底部临时浮出情绪参数条与试演按钮，空闲自动退出。
#[allow(clippy::too_many_arguments)]
fn render_talk_live_stage_card(
    ui: &mut Ui,
    state: &mut ChatPanelState,
    avatar: Option<&mut StageAvatarContext<'_>>,
    width: f32,
    height: f32,
    elapsed: f32,
    dt: f32,
) -> bool {
    let tp = active_palette();
    // 必须显式向父级 horizontal_top 占住完整 (width, height)，避免 new_child 不推进父光标导致宽度塌陷为 0
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );

    // 1. 底层 Live2D / SoulRig 直播间渲染（显式传精确尺寸吃满整张卡片，零外框浪费）
    render_stage_avatar_surface(&mut child, state, avatar, rect.size(), elapsed, dt, false);

    // 正式启用态直接保持画面纯净无遮挡；仅在打开调试/试演时展示悬浮标牌与参数条
    if !state.emotion_debug_hud_open {
        return false;
    }

    // 2. 调试态顶部极淡悬浮标牌
    let top_hud = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.top() + 10.0),
        vec2((rect.width() - 20.0).max(120.0), 28.0),
    );
    let mut top_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(top_hud)
            .layout(Layout::left_to_right(Align::Center)),
    );
    Frame::NONE
        .fill(palette::with_alpha(tp.bg_glass_strong, 206))
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.accent_highlight, 118),
        ))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(8, 3))
        .show(&mut top_ui, |ui| {
            status_beacon(
                ui,
                "直播舞台 · 调试模式",
                tp.accent_highlight,
                state.streaming,
                elapsed,
            );
        });

    // 3. 调试态底部磨砂情绪参数条（悬停暂停自动退出倒计时；空闲 6s 或点关闭即退出）
    let hud_h = 56.0_f32;
    let hud_rect = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.bottom() - hud_h - 10.0),
        vec2((rect.width() - 20.0).max(140.0), hud_h),
    );
    let hud_hovered = ui
        .ctx()
        .pointer_latest_pos()
        .map(|p| hud_rect.contains(p))
        .unwrap_or(false);
    paint_glass_panel(
        ui.painter(),
        hud_rect,
        11.0,
        palette::with_alpha(tp.bg_glass_strong, 224),
        tp.accent_highlight,
        false,
    );
    let mut hud_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(hud_rect.shrink2(vec2(10.0, 6.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    hud_ui.horizontal(|ui| {
        ui.label(
            RichText::new(&state.last_emotion_label)
                .size(12.0)
                .strong()
                .color(tp.accent_highlight),
        );
        ui.label(
            RichText::new(truncate_chars(&state.last_motion_summary, 22))
                .size(11.0)
                .color(tp.text_secondary),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if mini_chip_button(ui, "关闭", false, tp.accent_secondary)
                .on_hover_text("立即隐藏情绪参数调试条")
                .clicked()
            {
                state.emotion_debug_hud_open = false;
                state.debug_hud_idle_timer = 0.0;
            }
            if mini_chip_button(ui, "试演", false, tp.accent_highlight)
                .on_hover_text("0 Token 随机试演下一条情绪动作（演完自动回正待机）")
                .clicked()
            {
                state.trigger_audition_emotion();
            }
        });
    });

    hud_ui.add_space(4.0);
    // 迷你 V/A 二维连续情绪光条
    let rig = state.last_rig_frame;
    hud_ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let bar_w = ((hud_rect.width() - 128.0) * 0.5).clamp(38.0, 120.0);
        ui.label(
            RichText::new(format!("V {:+.2}", rig.valence))
                .size(10.0)
                .color(tp.text_muted),
        );
        paint_mini_va_bar(ui, bar_w, (rig.valence + 1.0) * 0.5, tp.accent_highlight);
        ui.label(
            RichText::new(format!("A {:.2}", rig.arousal))
                .size(10.0)
                .color(tp.text_muted),
        );
        paint_mini_va_bar(ui, bar_w, rig.arousal, tp.accent_primary);
    });

    hud_hovered
}

fn paint_mini_va_bar(ui: &mut Ui, width: f32, ratio: f32, accent: Color32) {
    let tp = active_palette();
    let (r, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(3), palette::with_alpha(tp.bg_input, 210));
    let fill_w = (r.width() * ratio.clamp(0.0, 1.0)).max(2.0);
    p.rect_filled(
        Rect::from_min_size(r.min, vec2(fill_w, r.height())),
        CornerRadius::same(3),
        palette::with_alpha(accent, 215),
    );
}

/// 工作投屏态精致 Live2D / SoulRig 画中画（PiP）浮层：
/// - 按住顶栏即可在对话流安全区内自由拖拽定位，缩放窗口或开关抽屉时相对方位不变，绝不压住顶栏和输入坞；
/// - 双击顶栏一键归位右上角，支持一键折叠为迷你角标或一键切回杂谈直播。
fn render_work_pip_overlay(
    ctx: &egui::Context,
    chat_rect: Rect,
    state: &mut ChatPanelState,
    avatar: Option<&mut StageAvatarContext<'_>>,
    elapsed: f32,
    dt: f32,
) {
    // 若对话区空间过矮，自动避让避免盖住输入坞
    if chat_rect.height() < 340.0 || chat_rect.width() < 360.0 {
        return;
    }
    let tp = active_palette();
    let safe_rect = Rect::from_min_max(
        pos2(chat_rect.left() + 14.0, chat_rect.top() + 60.0),
        pos2(
            chat_rect.right() - 14.0,
            (chat_rect.bottom() - 190.0).max(chat_rect.top() + 120.0),
        ),
    );

    if state.pip_collapsed {
        let pill_w = 170.0_f32;
        let pill_h = 30.0_f32;
        let max_dx = (safe_rect.width() - pill_w).max(0.0);
        let max_dy = (safe_rect.height() - pill_h).max(0.0);
        let (nx, ny) = (
            state.pip_offset_norm.0.clamp(0.0, 1.0),
            state.pip_offset_norm.1.clamp(0.0, 1.0),
        );
        let pos = pos2(safe_rect.left() + nx * max_dx, safe_rect.top() + ny * max_dy);
        egui::Area::new(Id::new("chat_work_pip_collapsed_pill"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_glass_strong, 236))
                    .stroke(Stroke::new(
                        1.0_f32,
                        palette::with_alpha(tp.accent_highlight, 130),
                    ))
                    .corner_radius(CornerRadius::same(13))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let drag_resp = ui.interact(
                                Rect::from_min_size(ui.cursor().min, vec2(66.0, 22.0)),
                                Id::new("chat_work_pip_pill_drag"),
                                Sense::click_and_drag(),
                            );
                            if drag_resp.dragged() {
                                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                                let d = drag_resp.drag_delta();
                                let next_x = if max_dx > 1.0 {
                                    (nx + d.x / max_dx).clamp(0.0, 1.0)
                                } else {
                                    nx
                                };
                                let next_y = if max_dy > 1.0 {
                                    (ny + d.y / max_dy).clamp(0.0, 1.0)
                                } else {
                                    ny
                                };
                                state.pip_offset_norm = (next_x, next_y);
                            } else if drag_resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                            }
                            if drag_resp.double_clicked() {
                                state.pip_offset_norm = (1.0, 0.0);
                            }
                            status_beacon(
                                ui,
                                "画中画",
                                tp.accent_highlight,
                                state.streaming,
                                elapsed,
                            );
                            if mini_chip_button(ui, "展开画中画", false, tp.accent_highlight)
                                .clicked()
                            {
                                state.pip_collapsed = false;
                            }
                        });
                    });
            });
        return;
    }

    let pip_w = 202.0_f32;
    let pip_h = safe_rect.height().clamp(180.0, 256.0);
    let max_dx = (safe_rect.width() - pip_w).max(0.0);
    let max_dy = (safe_rect.height() - pip_h).max(0.0);
    let (nx, ny) = (
        state.pip_offset_norm.0.clamp(0.0, 1.0),
        state.pip_offset_norm.1.clamp(0.0, 1.0),
    );
    let pos = pos2(safe_rect.left() + nx * max_dx, safe_rect.top() + ny * max_dy);

    egui::Area::new(Id::new("chat_work_pip_stage_card"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            let (card_rect, _) = ui.allocate_exact_size(vec2(pip_w, pip_h), Sense::hover());
            paint_glass_panel(
                ui.painter(),
                card_rect,
                13.0,
                palette::with_alpha(tp.bg_glass_strong, 238),
                tp.accent_highlight,
                true,
            );

            // 顶部 24px 可拖拽 PiP 控制条（按住左侧标题区自由拖动，双击归位右上角）
            let bar_rect = Rect::from_min_size(
                pos2(card_rect.left() + 8.0, card_rect.top() + 5.0),
                vec2(pip_w - 16.0, 24.0),
            );
            let drag_rect = Rect::from_min_size(
                bar_rect.min,
                vec2((bar_rect.width() - 96.0).max(52.0), bar_rect.height()),
            );
            let drag_resp = ui.interact(
                drag_rect,
                Id::new("chat_work_pip_card_drag"),
                Sense::click_and_drag(),
            );
            if drag_resp.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                let d = drag_resp.drag_delta();
                let next_x = if max_dx > 1.0 {
                    (nx + d.x / max_dx).clamp(0.0, 1.0)
                } else {
                    nx
                };
                let next_y = if max_dy > 1.0 {
                    (ny + d.y / max_dy).clamp(0.0, 1.0)
                } else {
                    ny
                };
                state.pip_offset_norm = (next_x, next_y);
            } else if drag_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            if drag_resp.double_clicked() {
                state.pip_offset_norm = (1.0, 0.0);
            }
            let _ = drag_resp.on_hover_text("按住此处拖动画中画位置，双击归位右上角");

            let mut bar_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(bar_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let pip_title = if state.emotion_debug_hud_open {
                format!("画中画 · {}", state.last_emotion_label)
            } else {
                "画中画".to_string()
            };
            bar_ui.label(RichText::new(pip_title).size(10.5).color(tp.text_primary));
            bar_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if mini_chip_button(ui, "收起", false, tp.accent_secondary)
                    .on_hover_text("将画中画折叠为迷你角标")
                    .clicked()
                {
                    state.pip_collapsed = true;
                }
                if mini_chip_button(ui, "切直播", false, tp.accent_highlight)
                    .on_hover_text("切回杂谈直播大舞台")
                    .clicked()
                {
                    state.set_stage_mode(StageMode::TalkLive);
                }
            });

            // 画中画 Live2D / SoulRig 取景框（显式精确尺寸，杜绝零尺寸塌陷）
            let stage_rect = Rect::from_min_max(
                pos2(card_rect.left() + 6.0, card_rect.top() + 31.0),
                pos2(card_rect.right() - 6.0, card_rect.bottom() - 6.0),
            );
            let mut stage_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(stage_rect)
                    .layout(Layout::top_down(Align::Min)),
            );
            render_stage_avatar_surface(
                &mut stage_ui,
                state,
                avatar,
                stage_rect.size(),
                elapsed,
                dt,
                true,
            );
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// 左栏：会话列表与筛选排序
// ═════════════════════════════════════════════════════════════════════════════

fn render_left_sessions_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    width: f32,
    height: f32,
    elapsed: f32,
) {
    let tp = active_palette();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        tp.bg_glass_strong,
        tp.accent_secondary,
        true,
    );

    let inner_rect = rect.shrink(12.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(Layout::top_down(Align::Min)),
    );

    // 顶行：+ 新会话 主胶囊 + 矢量刷新
    child.horizontal(|ui| {
        if action_pill_button(
            ui,
            Some(IconKind::Sparkles),
            if state.create_session_busy {
                "创建中..."
            } else {
                "+ 新会话"
            },
            palette::NEON_CYAN,
            true,
            elapsed,
        )
        .clicked()
            && !state.create_session_busy
        {
            state.create_session_busy = true;
            api.create_session(None);
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if mini_chip_button(ui, "收起", false, tp.accent_secondary)
                .on_hover_text("收起会话列表")
                .clicked()
            {
                state.sessions_drawer_open = false;
            }
            let refresh_resp = action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "",
                tp.accent_secondary,
                false,
                elapsed,
            );
            if refresh_resp.on_hover_text("刷新会话列表").clicked() {
                state.sessions_loading = true;
                if state.show_archived {
                    api.fetch_archived_sessions();
                } else {
                    api.fetch_sessions();
                }
            }
        });
    });

    child.add_space(8.0);

    // 过滤输入框（暗墨玻璃输入槽）
    Frame::NONE
        .fill(tp.bg_input)
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(9, 6))
        .show(&mut child, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut state.session_filter)
                    .frame(false)
                    .hint_text("过滤会话标题或 ID...")
                    .desired_width(f32::INFINITY),
            );
        });

    child.add_space(7.0);

    // 排序与归档箱切换胶囊收纳于深空内凹玻璃托盘：按时间 / 按标题 / 仅 v4 / 已归档
    let sort_slot = child.painter().add(Shape::Noop);
    let sort_inner = Frame::NONE
        .inner_margin(Margin::symmetric(4, 3))
        .show(&mut child, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for mode in SessionSortMode::ALL {
                    let active = state.session_sort == mode;
                    if mini_chip_button(ui, mode.label_zh(), active, tp.accent_secondary).clicked() {
                        state.session_sort = mode;
                    }
                }
                if mini_chip_button(ui, "已归档", state.show_archived, palette::AMBER)
                    .on_hover_text("切换查看会话归档箱（已归档会话可随时恢复或彻底删除）")
                    .clicked()
                {
                    state.show_archived = !state.show_archived;
                    state.session_menu_id = None;
                    state.sessions_loading = true;
                    if state.show_archived {
                        api.fetch_archived_sessions();
                    } else {
                        state.viewing_archived_session = None;
                        api.fetch_sessions();
                    }
                }
            });
        });
    paint_pill_tray_into_slot(
        child.painter(),
        sort_slot,
        sort_inner.response.rect,
        10.0,
        if state.show_archived {
            palette::AMBER
        } else {
            tp.accent_secondary
        },
    );

    child.add_space(6.0);

    // 会话计数与错误提示
    let source_sessions: &Vec<SessionMeta> = if state.show_archived {
        &state.archived_sessions
    } else {
        &state.sessions
    };
    let filtered =
        filter_and_sort_sessions(source_sessions, &state.session_filter, state.session_sort);
    child.horizontal(|ui| {
        ui.label(
            RichText::new(if state.show_archived {
                format!("归档箱 {} 条", filtered.len())
            } else {
                format!("共 {} 条会话", filtered.len())
            })
            .size(11.0)
            .color(if state.show_archived {
                palette::AMBER
            } else {
                tp.text_muted
            }),
        );
        if state.sessions_loading {
            ui.label(
                RichText::new("同步中...")
                    .size(11.0)
                    .color(tp.accent_secondary),
            );
        }
    });
    if let Some(err) = &state.sessions_error {
        child.add_space(4.0);
        child.label(
            RichText::new(truncate_chars(err, 80))
                .size(11.0)
                .color(palette::SOFT_RED),
        );
    }

    child.add_space(6.0);

    // 可滚动会话列表（活跃态与归档箱均支持三点菜单与右键菜单）
    let mut clicked_session: Option<(SessionMeta, Option<String>)> = None;
    let mut row_action: Option<(String, SessionRowAction)> = None;
    let mut more_menu_id: Option<String> = None;
    let in_archive = state.show_archived;
    ScrollArea::vertical()
        .id_salt("chat_sessions_scroll")
        .auto_shrink([false; 2])
        .show(&mut child, |ui| {
            if filtered.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(if in_archive {
                            "归档箱为空"
                        } else {
                            "暂无匹配会话"
                        })
                        .size(12.5)
                        .color(tp.text_muted),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if in_archive {
                            "在会话行右键或点击三点按钮即可归档会话"
                        } else {
                            "点击上方「+ 新会话」或在输入框直接发送消息"
                        })
                        .size(11.0)
                        .color(tp.text_muted),
                    );
                });
                return;
            }

            for meta in &filtered {
                let is_selected = if in_archive {
                    state
                        .viewing_archived_session
                        .as_ref()
                        .is_some_and(|a| a.id == meta.id)
                } else {
                    state.selected_session_id.as_deref() == Some(meta.id.as_str())
                };
                let is_running = !in_archive
                    && state.streaming
                    && state.streaming_session_id.as_deref() == Some(meta.id.as_str());
                let title = display_session_title(meta)
                    .unwrap_or_else(|| format!("会话 {}", short_id(&meta.id)));
                let time_str = format_session_time(meta);
                let badge = if let Some(fr) = meta.frames {
                    format!("{fr} 帧")
                } else if let Some(b) = meta.bytes {
                    format_bytes_brief(b)
                } else {
                    short_id(&meta.id)
                };

                let (row_resp, more_clicked) = render_session_row(
                    ui,
                    &title,
                    &time_str,
                    &badge,
                    is_selected,
                    is_running,
                    elapsed,
                );
                if more_clicked {
                    more_menu_id = Some(meta.id.clone());
                }

                // 右键上下文菜单严格区分活跃态（归档 / 删除）与归档箱（恢复 / 删除）
                let mut ctx_picked: Option<SessionRowAction> = None;
                let _ = row_resp.context_menu(|ui| {
                    ui.set_min_width(120.0);
                    if in_archive {
                        if ui.button("恢复").clicked() {
                            ctx_picked = Some(SessionRowAction::Restore);
                            ui.close_menu();
                        }
                        if ui.button("删除").clicked() {
                            ctx_picked = Some(SessionRowAction::Delete);
                            ui.close_menu();
                        }
                    } else {
                        if ui.button("归档").clicked() {
                            ctx_picked = Some(SessionRowAction::Archive);
                            ui.close_menu();
                        }
                        if ui.button("删除").clicked() {
                            ctx_picked = Some(SessionRowAction::Delete);
                            ui.close_menu();
                        }
                    }
                });
                if let Some(act) = ctx_picked {
                    row_action = Some((meta.id.clone(), act));
                } else if !more_clicked && row_resp.clicked() {
                    clicked_session = Some(((*meta).clone(), Some(title)));
                }
                ui.add_space(5.0);
            }
        });

    if let Some(sid) = more_menu_id {
        state.session_menu_id = Some(sid);
    }
    if let Some((sid, act)) = row_action {
        state.pending_session_action = Some((sid, act));
    }

    if let Some((meta, title)) = clicked_session {
        if state.show_archived {
            // 归档会话只读提示：避免对已移入归档目录的会话触发 404 报错
            state.viewing_archived_session = Some(meta.clone());
            state.selected_session_title = title;
            state.frames_loading = false;
            state.frames_error = None;
            state.step_limit_banner = None;
            state.messages.clear();
            state.tool_trace.clear();
            state.clear_session_image_cache();
        } else if state.selected_session_id.as_deref() != Some(meta.id.as_str()) {
            state.viewing_archived_session = None;
            state.selected_session_id = Some(meta.id.clone());
            state.selected_session_title = title;
            state.selected_session_sync_sig = state
                .sessions
                .iter()
                .find(|s| s.id == meta.id)
                .map(session_sync_sig);
            state.pending_frames_refresh = None;
            state.step_limit_banner = None;
            state.frames_loading = true;
            state.frames_error = None;
            state.last_cache_telemetry = None;
            state.engine_snapshot = None;
            state.engine_loading = true;
            state.clear_session_image_cache();
            api.fetch_session_frames(meta.id.clone(), 300);
            api.fetch_harness_engine(meta.id);
        }
    }

    // ── 会话操作三点浮层菜单（100% 遵循 active_palette 4 主题）──
    if let Some(menu_id) = state.session_menu_id.clone() {
        let mut picked: Option<SessionRowAction> = None;
        let mut close = ui.ctx().input(|i| i.key_pressed(Key::Escape));
        egui::Window::new("sess_more_menu")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(themed_chat_popup_frame())
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.set_min_width(164.0);
                ui.label(
                    RichText::new(truncate_chars(&format!("会话 {}", short_id(&menu_id)), 22))
                        .size(11.0)
                        .color(tp.text_muted),
                );
                ui.add_space(8.0);
                if in_archive {
                    if themed_popup_menu_item(ui, "恢复", palette::NEON_CYAN).clicked() {
                        picked = Some(SessionRowAction::Restore);
                    }
                    ui.add_space(3.0);
                    if themed_popup_menu_item(ui, "删除", palette::AMBER).clicked() {
                        picked = Some(SessionRowAction::Delete);
                    }
                } else {
                    if themed_popup_menu_item(ui, "归档", tp.accent_secondary).clicked() {
                        picked = Some(SessionRowAction::Archive);
                    }
                    ui.add_space(3.0);
                    if themed_popup_menu_item(ui, "删除", palette::AMBER).clicked() {
                        picked = Some(SessionRowAction::Delete);
                    }
                }
                ui.add_space(6.0);
                if themed_popup_menu_item(ui, "取消", tp.text_muted).clicked() {
                    close = true;
                }
            });
        if let Some(act) = picked {
            state.session_menu_id = None;
            state.pending_session_action = Some((menu_id, act));
        } else if close {
            state.session_menu_id = None;
        }
    }

    // ── 归档 / 删除确认浮层（恢复为安全可逆操作，立即执行）──
    if let Some((pending_id, action)) = state.pending_session_action.clone() {
        if action == SessionRowAction::Restore {
            api.restore_session(pending_id);
            state.pending_session_action = None;
        } else {
            let mut decision: Option<bool> = if ui.ctx().input(|i| i.key_pressed(Key::Escape)) {
                Some(false)
            } else {
                None
            };
            let (title, accent, body, warn) = match action {
                SessionRowAction::Archive => (
                    "归档会话",
                    tp.accent_secondary,
                    format!("将「{}」移入会话归档箱？", short_id(&pending_id)),
                    "归档后将从活跃列表隐藏，文件保存至归档箱目录，随时可一键恢复。".to_string(),
                ),
                SessionRowAction::Delete => (
                    if in_archive {
                        "删除归档会话"
                    } else {
                        "删除会话"
                    },
                    palette::AMBER,
                    format!("彻底删除「{}」？", short_id(&pending_id)),
                    if in_archive {
                        "此操作不可恢复，将从归档箱中永久移除该会话的全部帧与索引。".to_string()
                    } else {
                        "此操作不可恢复，将永久移除整个会话目录及其全部历史帧。".to_string()
                    },
                ),
                SessionRowAction::Restore => unreachable!(),
            };
            egui::Window::new("sess_confirm_modal")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .frame(themed_chat_popup_frame())
                .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
                    ui.set_max_width(344.0);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(2), accent);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(title)
                                .size(15.0)
                                .strong()
                                .color(tp.text_primary),
                        );
                    });
                    ui.add_space(10.0);
                    ui.label(RichText::new(body).size(12.5).color(tp.text_primary));
                    ui.add_space(6.0);
                    ui.label(RichText::new(warn).size(11.2).color(tp.text_muted));
                    ui.add_space(14.0);
                    ui.horizontal(|ui| {
                        if action_pill_button(ui, None, "确认", accent, true, elapsed).clicked() {
                            decision = Some(true);
                        }
                        ui.add_space(8.0);
                        if action_pill_button(ui, None, "取消", tp.text_secondary, false, elapsed)
                            .clicked()
                        {
                            decision = Some(false);
                        }
                    });
                });
            if let Some(ok) = decision {
                if ok {
                    match action {
                        SessionRowAction::Archive => api.archive_session(pending_id),
                        SessionRowAction::Delete => api.delete_session(pending_id),
                        SessionRowAction::Restore => api.restore_session(pending_id),
                    }
                }
                state.pending_session_action = None;
            }
        }
    }

    ui.allocate_rect(rect, Sense::hover());
}

fn themed_chat_popup_frame() -> Frame {
    let tp = active_palette();
    Frame::NONE
        .fill(tp.bg_glass_strong)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, tp.border_glow))
        .inner_margin(Margin::symmetric(16, 14))
}

fn themed_popup_menu_item(ui: &mut Ui, label: &str, accent: Color32) -> egui::Response {
    let tp = active_palette();
    let w = ui.available_width().max(96.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("pm_hov"), resp.hovered(), 0.12);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if hov > 0.02 {
            p.rect_filled(
                rect,
                CornerRadius::same(8),
                palette::with_alpha(tp.bg_elevated, (220.0 * hov) as u8),
            );
        }
        p.text(
            pos2(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            if resp.hovered() { tp.text_primary } else { accent },
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn render_session_row(
    ui: &mut Ui,
    title: &str,
    time_str: &str,
    badge: &str,
    selected: bool,
    running: bool,
    elapsed: f32,
) -> (egui::Response, bool) {
    let tp = active_palette();
    let w = ui.available_width().max(120.0);
    let h = 52.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let more_rect = Rect::from_center_size(
        pos2(rect.right() - 17.0, rect.top() + 16.0),
        vec2(22.0, 20.0),
    );
    let more_resp = ui.interact(more_rect, resp.id.with("sess_more"), Sense::click());
    if resp.hovered() || more_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("sess_hov"), resp.hovered(), 0.14);
    let more_hov = ui
        .ctx()
        .animate_bool_with_time(more_resp.id.with("sess_more_hov"), more_resp.hovered(), 0.12);
    let sel = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("sess_sel"), selected, 0.18);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(11);
        let active_base = palette::mix_color(tp.bg_elevated, tp.accent_primary, 0.12, 240);
        let hover_base = palette::mix_color(tp.bg_elevated, tp.accent_secondary, 0.08, 232);
        let fill = if sel > 0.04 {
            palette::mix_color(active_base, tp.accent_secondary, 0.17 * sel + 0.05 * hov, 232)
        } else {
            palette::mix_color(tp.bg_card, hover_base, hov, (172.0 + 52.0 * hov) as u8)
        };
        let stroke_col = if sel > 0.04 {
            palette::with_alpha(tp.accent_secondary, (95.0 + 105.0 * sel + 20.0 * hov).min(235.0) as u8)
        } else {
            palette::mix_color(palette::with_alpha(tp.border_glass, 96), tp.accent_secondary, 0.45 * hov, (80.0 + 60.0 * hov) as u8)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, stroke_col), StrokeKind::Inside);

        // 选中态左侧发光极光冰蓝竖条 + 顶部微高光
        if sel > 0.03 {
            let bar_h = (rect.height() - 16.0) * sel;
            let bar = Rect::from_center_size(
                pos2(rect.left() + 3.5, rect.center().y),
                vec2(2.8, bar_h.max(6.0)),
            );
            p.rect_filled(
                bar.expand2(vec2(1.4, 1.2)),
                CornerRadius::same(3),
                palette::with_alpha(tp.accent_secondary, (65.0 * sel) as u8),
            );
            p.rect_filled(bar, CornerRadius::same(2), palette::with_alpha(tp.accent_secondary, (240.0 * sel) as u8));
            paint_fading_hairline(
                p,
                rect.left() + 10.0,
                rect.right() - 10.0,
                rect.top() + 1.0,
                1.0,
                palette::with_alpha(tp.text_primary, (52.0 * sel) as u8),
            );
        }

        // 标题行
        let title_trimmed = truncate_chars(title, 18);
        p.text(
            pos2(rect.left() + 11.0, rect.top() + 10.0),
            Align2::LEFT_TOP,
            title_trimmed,
            FontId::proportional(12.5),
            if selected {
                tp.text_primary
            } else {
                tp.text_secondary
            },
        );

        // 运行中呼吸光点（悬停时让位给操作三点按钮）
        let more_vis = hov.max(more_hov);
        if running && more_vis < 0.25 {
            let pulse = 0.5 + 0.5 * (elapsed * 3.6).sin();
            let c = pos2(rect.right() - 12.0, rect.top() + 16.0);
            p.circle_filled(c, 4.5 + pulse * 2.0, palette::with_alpha(palette::NEON_CYAN, 70));
            p.circle_filled(c, 2.6, palette::NEON_CYAN);
        }

        // 底行：更新时间 + 帧数微徽章
        p.text(
            pos2(rect.left() + 11.0, rect.bottom() - 10.0),
            Align2::LEFT_BOTTOM,
            time_str,
            FontId::proportional(10.5),
            tp.text_muted,
        );

        let badge_galley = p.layout_no_wrap(
            badge.to_string(),
            FontId::proportional(10.0),
            if selected {
                tp.accent_secondary
            } else {
                tp.text_secondary
            },
        );
        let bw = badge_galley.size().x + 10.0;
        let bh = 16.0_f32;
        let brect = Rect::from_min_size(
            pos2(rect.right() - bw - 8.0, rect.bottom() - bh - 7.0),
            vec2(bw, bh),
        );
        p.rect_filled(
            brect,
            CornerRadius::same(8),
            palette::with_alpha(tp.bg_input, 210),
        );
        p.rect_stroke(
            brect,
            CornerRadius::same(8),
            Stroke::new(
                0.8_f32,
                if selected {
                    palette::with_alpha(tp.accent_secondary, 120)
                } else {
                    tp.border_glass
                },
            ),
            StrokeKind::Inside,
        );
        p.galley(
            pos2(
                brect.center().x - badge_galley.size().x * 0.5,
                brect.center().y - badge_galley.size().y * 0.5,
            ),
            badge_galley,
            if selected {
                tp.accent_secondary
            } else {
                tp.text_secondary
            },
        );

        // 悬停浮现矢量三点操作按钮（4 主题适配，零 Unicode 豆腐块风险）
        if more_vis > 0.06 {
            let c = more_rect.center();
            p.circle_filled(
                c,
                9.5,
                palette::with_alpha(tp.bg_elevated, (220.0 * more_vis) as u8),
            );
            p.circle_stroke(
                c,
                9.5,
                Stroke::new(
                    1.0_f32,
                    palette::with_alpha(tp.border_glow, (175.0 * more_vis) as u8),
                ),
            );
            let dot_col = palette::with_alpha(
                if more_resp.hovered() {
                    tp.text_primary
                } else {
                    tp.text_secondary
                },
                (255.0 * more_vis) as u8,
            );
            for i in -1..=1 {
                p.circle_filled(pos2(c.x + i as f32 * 4.2, c.y), 1.45, dot_col);
            }
        }
    }

    (resp, more_resp.clicked())
}

// ═════════════════════════════════════════════════════════════════════════════
// 中栏：顶栏 + 真 SSE 滚动消息流 + StepLimit 暂停卡 + 输入控制坞
// ═════════════════════════════════════════════════════════════════════════════

fn render_center_chat_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    width: f32,
    height: f32,
    elapsed: f32,
) {
    let tp = active_palette();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        tp.bg_glass,
        tp.accent_highlight,
        true,
    );

    let inner = rect.shrink(12.0);
    // 1024px 窄窗保护：中栏窄宽下顶栏与输入坞自动舒展换行；存在待发送缩略图时自动扩展输入坞高度
    let narrow_top = inner.width() < 640.0;
    let narrow_dock = inner.width() < 560.0;
    let top_bar_h = if narrow_top { 76.0_f32 } else { 46.0_f32 };
    let thumb_extra_h = if state.pending_images.is_empty() {
        0.0_f32
    } else {
        56.0_f32
    };
    let dock_h = (if narrow_dock { 202.0_f32 } else { 178.0_f32 }) + thumb_extra_h;
    let stream_h = (inner.height() - top_bar_h - dock_h - 16.0).max(140.0);

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );

    // ── 1. 中栏顶部操作条（窄窗双行自适应，防叠字；未采样缓存显示柔和中性等待态）──
    let top_rect = Rect::from_min_size(child.cursor().min, vec2(inner.width(), top_bar_h));
    paint_glass_panel(
        child.painter(),
        top_rect,
        11.0,
        tp.bg_glass_strong,
        tp.accent_secondary,
        false,
    );
    {
        let title = state
            .selected_session_title
            .clone()
            .or_else(|| {
                state
                    .selected_session_id
                    .as_deref()
                    .map(|s| format!("会话 {}", short_id(s)))
            })
            .unwrap_or_else(|| "原生 Harness 流式对话".to_string());

        let chosen_model = state
            .selected_model
            .as_deref()
            .filter(|s| !s.trim().is_empty());
        let model_max_chars = if narrow_top { 16 } else { 20 };
        let (model_label, model_col, pulse) = match health {
            Some(h) if h.llm_usable.unwrap_or(h.llm_ready.unwrap_or(false)) => (
                truncate_chars(
                    chosen_model.or(h.model.as_deref()).unwrap_or("LLM 就绪"),
                    model_max_chars,
                ),
                palette::NEON_CYAN,
                state.streaming,
            ),
            Some(h) => (
                truncate_chars(
                    chosen_model.or(h.model.as_deref()).unwrap_or("模型未就绪"),
                    model_max_chars,
                ),
                palette::AMBER,
                false,
            ),
            None => (
                chosen_model
                    .map(|m| truncate_chars(m, model_max_chars))
                    .unwrap_or_else(|| "等待 Core".to_string()),
                tp.text_muted,
                false,
            ),
        };

        let cache_badge: Option<(String, Color32, bool)> =
            if let Some(cache) = state.sampled_cache_snapshot() {
                let ratio = cache.effective_cache_ratio().clamp(0.0, 1.0);
                let c_col = cache_ratio_color(ratio);
                let pct = (ratio * 100.0).round() as u32;
                let lock_tag = if cache.prefix_stable { "锁定" } else { "重建" };
                Some((
                    format!("缓存 {pct}% · {lock_tag}"),
                    c_col,
                    cache.prefix_stable && ratio >= 0.85,
                ))
            } else if state.active_cache_snapshot().is_some() {
                Some(("缓存 · 待采样".to_string(), tp.text_muted, false))
            } else {
                None
            };
        let render_cache_badge = |ui: &mut Ui| {
            if let Some((ref label, col, pulse_flag)) = cache_badge {
                status_beacon(ui, label, col, pulse_flag, elapsed);
            }
        };

        if narrow_top {
            let mut top_ui = child.new_child(
                egui::UiBuilder::new()
                    .max_rect(top_rect.shrink2(vec2(10.0, 5.0)))
                    .layout(Layout::top_down(Align::Min)),
            );
            top_ui.horizontal(|ui| {
                let (ic_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic_rect.center(),
                    15.5,
                    IconKind::BrandOrb,
                    palette::NEON_CYAN,
                    elapsed,
                );
                ui.label(
                    RichText::new(truncate_chars(&title, 18))
                        .size(13.2)
                        .strong()
                        .color(tp.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status_beacon(ui, &model_label, model_col, pulse, elapsed);
                });
            });
            top_ui.add_space(3.0);
            top_ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "Prompt 预览",
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.prompt_modal_open = true;
                    state.prompt_loading = true;
                    state.prompt_error = None;
                    api.fetch_prompt_preview(state.selected_session_id.clone());
                }
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if state.compact_busy {
                        "整理中..."
                    } else {
                        "换气整理"
                    },
                    palette::AURORA_TEAL,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.compact_busy
                {
                    if let Some(sid) = state.selected_session_id.clone() {
                        state.compact_busy = true;
                        api.trigger_harness_compact(sid);
                    }
                }
                render_cache_badge(ui);
            });
        } else {
            let mut top_ui = child.new_child(
                egui::UiBuilder::new()
                    .max_rect(top_rect.shrink2(vec2(12.0, 6.0)))
                    .layout(Layout::left_to_right(Align::Center)),
            );
            let (ic_rect, _) = top_ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(
                top_ui.painter(),
                ic_rect.center(),
                17.0,
                IconKind::BrandOrb,
                palette::NEON_CYAN,
                elapsed,
            );
            top_ui.label(
                RichText::new(truncate_chars(&title, 24))
                    .size(14.0)
                    .strong()
                    .color(tp.text_primary),
            );

            top_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_beacon(ui, &model_label, model_col, pulse, elapsed);
                render_cache_badge(ui);

                // 换气整理按钮
                if action_pill_button(
                    ui,
                    Some(IconKind::Sparkles),
                    if state.compact_busy {
                        "整理中..."
                    } else {
                        "换气整理"
                    },
                    palette::AURORA_TEAL,
                    false,
                    elapsed,
                )
                .clicked()
                    && !state.compact_busy
                {
                    if let Some(sid) = state.selected_session_id.clone() {
                        state.compact_busy = true;
                        api.trigger_harness_compact(sid);
                    }
                }

                // Prompt 预览按钮
                if action_pill_button(
                    ui,
                    Some(IconKind::Layers),
                    "Prompt 预览",
                    tp.accent_primary,
                    false,
                    elapsed,
                )
                .clicked()
                {
                    state.prompt_modal_open = true;
                    state.prompt_loading = true;
                    state.prompt_error = None;
                    api.fetch_prompt_preview(state.selected_session_id.clone());
                }
            });
        }
    }
    child.allocate_rect(top_rect, Sense::hover());
    child.add_space(8.0);

    // ── 2. 中央滚动消息流 ───────────────────────────────────────────────────
    let stream_rect = Rect::from_min_size(child.cursor().min, vec2(inner.width(), stream_h));
    {
        let mut stream_ui = child.new_child(
            egui::UiBuilder::new()
                .max_rect(stream_rect)
                .layout(Layout::top_down(Align::Min)),
        );

        ScrollArea::vertical()
            .id_salt("chat_message_stream_scroll")
            .auto_shrink([false; 2])
            .stick_to_bottom(true)
            .show(&mut stream_ui, |ui| {
                if let Some(archived_meta) = state.viewing_archived_session.clone() {
                    let restore_clicked = render_archived_session_banner(ui, &archived_meta, elapsed);
                    if restore_clicked {
                        // 等待服务端确认 SessionRestored(ok == true) 后再退出只读归档视图
                        api.restore_session(archived_meta.id.clone());
                    }
                    ui.add_space(10.0);
                    return;
                }

                if state.frames_loading {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("正在从内核高速加载历史会话帧...")
                                .size(13.0)
                                .color(tp.accent_secondary),
                        );
                    });
                    return;
                }

                if let Some(err) = &state.frames_error {
                    render_notice_card(
                        ui,
                        NoticeKind::Error,
                        "会话历史加载失败",
                        err,
                        elapsed,
                    );
                    ui.add_space(8.0);
                }

                let mut quick_prompt_clicked: Option<&'static str> = None;
                if state.messages.is_empty() {
                    quick_prompt_clicked = render_empty_chat_hero(ui, health, elapsed);
                } else {
                    let mut entries = std::mem::take(&mut state.messages);
                    for (idx, entry) in entries.iter_mut().enumerate() {
                        render_chat_entry(ui, idx, entry, state, elapsed);
                        ui.add_space(10.0);
                    }
                    state.messages = entries;
                }
                if let Some(prompt_text) = quick_prompt_clicked {
                    state.input_text = prompt_text.to_string();
                    state.trigger_send_or_steer(api);
                }

                // StepLimit 醒目琥珀极光暂停卡 + 一键续跑双主胶囊
                let mut continue_action: Option<Option<u32>> = None;
                if let Some(banner) = &state.step_limit_banner {
                    continue_action = render_step_limit_card(ui, banner, state.streaming, elapsed);
                    ui.add_space(8.0);
                }
                if let Some(next_steps) = continue_action {
                    state.continue_after_step_limit(api, next_steps);
                }

                if state.auto_scroll_bottom {
                    ui.scroll_to_cursor(Some(Align::BOTTOM));
                    state.auto_scroll_bottom = false;
                }
            });
    }
    child.allocate_rect(stream_rect, Sense::hover());
    child.add_space(8.0);

    // ── 3. 底部输入与步数控制坞 ─────────────────────────────────────────────
    let dock_rect = Rect::from_min_size(child.cursor().min, vec2(inner.width(), dock_h));
    render_chat_input_dock(&mut child, api, state, dock_rect, elapsed);

    ui.allocate_rect(rect, Sense::hover());
}

fn render_empty_chat_hero(
    ui: &mut Ui,
    health: Option<&HealthResponse>,
    elapsed: f32,
) -> Option<&'static str> {
    const QUICK_PROMPTS: [(&str, &str, IconKind, Color32); 3] = [
        (
            "帮我排查当前体征与记忆状态",
            "体检水位 · 内核状态 · 记忆索引",
            IconKind::VitalPulse,
            palette::NEON_CYAN,
        ),
        (
            "检索 ECHO 里的关键脉络",
            "图联想召回 · FTS5 全文直达",
            IconKind::SearchEcho,
            palette::ICE_BLUE,
        ),
        (
            "梳理今天的工作待办",
            "聚焦优先级 · 拆解推进步骤",
            IconKind::Sparkles,
            palette::VIOLET,
        ),
    ];

    let tp = active_palette();
    let mut picked: Option<&'static str> = None;
    ui.add_space(26.0);
    let card_w = (ui.available_width() - 32.0).clamp(280.0, 580.0);

    ui.vertical_centered(|ui| {
        let hero_slot = ui.painter().add(Shape::Noop);
        let hero_inner = Frame::NONE
            .inner_margin(Margin::symmetric(24, 22))
            .show(ui, |ui| {
                ui.set_width(card_w - 48.0);
                ui.vertical_centered(|ui| {
                    // 居中呼吸发光 BrandOrb（多层径向极光外晕）
                    let (orb_rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
                    let breath = 0.5 + 0.5 * (elapsed * 1.8).sin();
                    paint_radial_glow(
                        ui.painter(),
                        orb_rect.center(),
                        34.0 + breath * 10.0,
                        tp.accent_highlight,
                        (38.0 + 22.0 * breath) as u8,
                    );
                    paint_radial_glow(
                        ui.painter(),
                        orb_rect.center(),
                        22.0 + breath * 5.0,
                        tp.accent_secondary,
                        (44.0 + 18.0 * breath) as u8,
                    );
                    paint_icon(
                        ui.painter(),
                        orb_rect.center(),
                        40.0,
                        IconKind::BrandOrb,
                        tp.accent_highlight,
                        elapsed,
                    );

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("AgentSoul v4 原生流式对话台")
                            .size(18.0)
                            .strong()
                            .color(tp.text_primary),
                    );
                    ui.add_space(5.0);
                    let model_hint = health
                        .and_then(|h| h.model.as_deref())
                        .filter(|s| !s.trim().is_empty())
                        .map(|m| format!("当前模型 {m} · 真 SSE 逐字流式 · 实时插话纠偏 · 无限续航"))
                        .unwrap_or_else(|| {
                            "深空暗玻璃原生工作台 · 真 SSE 逐字流式 · 深度思考折叠 · 工具轨迹追踪"
                                .to_string()
                        });
                    ui.label(
                        RichText::new(model_hint)
                            .size(12.0)
                            .color(tp.text_secondary),
                    );

                    ui.add_space(14.0);
                    let sep_y = ui.cursor().min.y;
                    let sx = ui.cursor().min.x;
                    let sw = ui.available_width();
                    paint_fading_hairline(
                        ui.painter(),
                        sx + 16.0,
                        sx + sw - 16.0,
                        sep_y,
                        1.0,
                        palette::mix_color(tp.border_glass, tp.accent_highlight, 0.35, 110),
                    );
                    ui.add_space(14.0);

                    ui.label(
                        RichText::new("快速开始 · 点击任一灵感胶囊即刻对话")
                            .size(11.0)
                            .color(tp.text_muted),
                    );
                    ui.add_space(9.0);

                    for (prompt, subtitle, icon, accent) in QUICK_PROMPTS {
                        if render_quick_prompt_pill(ui, prompt, subtitle, icon, accent, elapsed)
                            .clicked()
                        {
                            picked = Some(prompt);
                        }
                        ui.add_space(7.0);
                    }

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("或直接在下方输入指令，Enter 发送 · Shift+Enter 换行")
                            .size(10.8)
                            .color(tp.text_muted),
                    );
                });
            });

        let rect = hero_inner.response.rect;
        paint_glass_panel_into_slot(
            ui.painter(),
            hero_slot,
            rect,
            18.0,
            tp.bg_glass_strong,
            tp.accent_highlight,
            true,
        );
    });

    picked
}

fn render_quick_prompt_pill(
    ui: &mut Ui,
    prompt: &str,
    subtitle: &str,
    icon: IconKind,
    accent: Color32,
    elapsed: f32,
) -> egui::Response {
    let tp = active_palette();
    let w = ui.available_width().clamp(220.0, 520.0);
    let h = 48.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("qprompt_hov"), resp.hovered(), 0.14);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(12);

        if hov > 0.02 {
            p.rect_filled(
                rect.expand(1.6),
                CornerRadius::same(13),
                palette::with_alpha(accent, (26.0 * hov) as u8),
            );
        }

        let fill = palette::mix_color(
            tp.bg_card,
            accent,
            0.05 + 0.11 * hov,
            (204.0 + 30.0 * hov) as u8,
        );
        let border = palette::mix_color(
            tp.border_glass,
            accent,
            0.25 + 0.65 * hov,
            (118.0 + 95.0 * hov) as u8,
        );
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);

        // 顶部渐隐极光高光线
        if hov > 0.05 {
            paint_fading_hairline(
                p,
                rect.left() + 14.0,
                rect.right() - 14.0,
                rect.top() + 1.0,
                1.0,
                palette::mix_color(tp.text_primary, accent, 0.45, (115.0 * hov) as u8),
            );
        }

        // 左侧圆环矢量微标
        let icon_c = pos2(rect.left() + 24.0, rect.center().y);
        p.circle_filled(
            icon_c,
            13.0,
            palette::with_alpha(accent, (28.0 + 30.0 * hov) as u8),
        );
        p.circle_stroke(
            icon_c,
            13.0,
            Stroke::new(1.0_f32, palette::with_alpha(accent, (95.0 + 95.0 * hov) as u8)),
        );
        paint_icon(p, icon_c, 13.5, icon, accent, elapsed);

        // 主文案与副说明
        p.text(
            pos2(rect.left() + 46.0, rect.top() + 10.0),
            Align2::LEFT_TOP,
            prompt,
            FontId::proportional(13.0),
            palette::mix_color(tp.text_secondary, tp.text_primary, (0.55 + 0.45 * hov).clamp(0.0, 1.0), 255),
        );
        p.text(
            pos2(rect.left() + 46.0, rect.bottom() - 9.0),
            Align2::LEFT_BOTTOM,
            subtitle,
            FontId::proportional(10.5),
            tp.text_muted,
        );

        // 右侧矢量箭头（悬停时微微右移 + 亮起）
        let arrow_c = pos2(rect.right() - 18.0 + hov * 2.5, rect.center().y);
        paint_icon(
            p,
            arrow_c,
            12.0,
            IconKind::ChevronRight,
            palette::mix_color(tp.text_muted, accent, 0.35 + 0.65 * hov, 255),
            elapsed,
        );
    }

    resp
}

fn render_archived_session_banner(ui: &mut Ui, meta: &SessionMeta, elapsed: f32) -> bool {
    let tp = active_palette();
    let mut restore_clicked = false;
    ui.add_space(16.0);
    let slot = ui.painter().add(Shape::Noop);
    let inner = Frame::NONE
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width().min(540.0));
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(3.0, 18.0), Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), palette::AMBER);
                ui.add_space(6.0);
                ui.label(
                    RichText::new("已归档会话（只读提示）")
                        .size(14.5)
                        .strong()
                        .color(tp.text_primary),
                );
                mini_tag(ui, "已归档", palette::AMBER);
            });
            ui.add_space(8.0);
            let title = display_session_title(meta)
                .unwrap_or_else(|| format!("会话 {}", short_id(&meta.id)));
            ui.label(
                RichText::new(format!(
                    "「{title}」目前存放在归档箱中，无法直接继续发送消息。点击下方按钮即可一键恢复到活跃会话列表并加载完整历史。"
                ))
                .size(12.2)
                .color(tp.text_secondary),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if action_pill_button(
                    ui,
                    Some(IconKind::RefreshSync),
                    "恢复会话",
                    palette::NEON_CYAN,
                    true,
                    elapsed,
                )
                .clicked()
                {
                    restore_clicked = true;
                }
                ui.label(
                    RichText::new(format!("ID: {}", short_id(&meta.id)))
                        .size(10.5)
                        .monospace()
                        .color(tp.text_muted),
                );
            });
        });
    paint_glass_panel_into_slot(
        ui.painter(),
        slot,
        inner.response.rect,
        14.0,
        palette::mix_color(tp.bg_card, palette::AMBER, 0.08, 224),
        palette::AMBER,
        true,
    );
    restore_clicked
}

fn render_chat_entry(
    ui: &mut Ui,
    idx: usize,
    entry: &mut ChatEntry,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let code_bg = palette::mix_color(tp.bg_deep, tp.bg_input, 0.45, 255);
    let max_bubble_w = (ui.available_width() * 0.86).max(220.0);

    match entry {
        ChatEntry::User {
            text,
            time,
            is_steer,
            images,
        } => {
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                let accent = if *is_steer {
                    palette::AMBER
                } else {
                    tp.accent_secondary
                };
                let bg = if *is_steer {
                    palette::mix_color(tp.bg_elevated, palette::AMBER, 0.16, 232)
                } else {
                    palette::mix_color(tp.bg_elevated, tp.accent_primary, 0.24, 234)
                };

                let slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE
                    .inner_margin(Margin::symmetric(15, 11))
                    .show(ui, |ui| {
                        ui.set_max_width(max_bubble_w);
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            if *is_steer || time.is_some() {
                                ui.horizontal(|ui| {
                                    if *is_steer {
                                        mini_tag(ui, "插话纠偏", palette::AMBER);
                                    }
                                    if let Some(ts) = time.as_deref() {
                                        ui.label(
                                            RichText::new(ts)
                                                .size(10.5)
                                                .color(tp.text_muted),
                                        );
                                    }
                                });
                                ui.add_space(4.0);
                            }
                            if !text.trim().is_empty() {
                                ui.label(
                                    RichText::new(text.as_str())
                                        .size(13.2)
                                        .color(tp.text_primary),
                                );
                            }
                            if !images.is_empty() {
                                if !text.trim().is_empty() {
                                    ui.add_space(6.0);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    for im in images.iter() {
                                        let hash = image_content_hash(&im.data);
                                        let max_w = (max_bubble_w * 0.56).max(120.0);
                                        if let Some(tex) = state.peek_cached_chat_texture(hash) {
                                            let sz = tex.size_vec2();
                                            let scale = (max_w / sz.x.max(1.0))
                                                .min(200.0 / sz.y.max(1.0))
                                                .min(1.0);
                                            let disp = vec2(
                                                (sz.x * scale).max(48.0),
                                                (sz.y * scale).max(48.0),
                                            );
                                            let (r, resp) =
                                                ui.allocate_exact_size(disp, Sense::click());
                                            if ui.is_rect_visible(r) {
                                                state.touch_cached_chat_texture(hash);
                                                if resp.hovered() {
                                                    ui.ctx()
                                                        .set_cursor_icon(CursorIcon::PointingHand);
                                                }
                                                let p = ui.painter();
                                                p.rect_filled(r, CornerRadius::same(8), tp.bg_input);
                                                p.image(
                                                    tex.id(),
                                                    r,
                                                    Rect::from_min_max(
                                                        pos2(0.0, 0.0),
                                                        pos2(1.0, 1.0),
                                                    ),
                                                    Color32::WHITE,
                                                );
                                                p.rect_stroke(
                                                    r,
                                                    CornerRadius::same(8),
                                                    Stroke::new(1.0_f32, tp.border_glow),
                                                    StrokeKind::Inside,
                                                );
                                                if resp.on_hover_text("双击放大预览").double_clicked()
                                                {
                                                    state.preview_lightbox =
                                                        Some(ImageLightbox::Message {
                                                            hash,
                                                            size: [
                                                                sz.x.round() as usize,
                                                                sz.y.round() as usize,
                                                            ],
                                                        });
                                                }
                                            }
                                        } else if state.is_chat_image_failed(hash) {
                                            ui.label(
                                                RichText::new("(图片解码失败)")
                                                    .size(11.0)
                                                    .color(palette::AMBER),
                                            );
                                        } else {
                                            let est_disp = if im.size[0] > 0 && im.size[1] > 0 {
                                                let sx = im.size[0] as f32;
                                                let sy = im.size[1] as f32;
                                                let scale = (max_w / sx.max(1.0))
                                                    .min(200.0 / sy.max(1.0))
                                                    .min(1.0);
                                                vec2(
                                                    (sx * scale).max(48.0),
                                                    (sy * scale).max(48.0),
                                                )
                                            } else {
                                                vec2(88.0, 64.0)
                                            };
                                            let (r, _) =
                                                ui.allocate_exact_size(est_disp, Sense::hover());
                                            if ui.is_rect_visible(r) {
                                                state.request_chat_image_decode_if_room(
                                                    ui.ctx(),
                                                    hash,
                                                    &im.data,
                                                );
                                                let p = ui.painter();
                                                p.rect_filled(r, CornerRadius::same(8), tp.bg_input);
                                                p.rect_stroke(
                                                    r,
                                                    CornerRadius::same(8),
                                                    Stroke::new(1.0_f32, tp.border_glass),
                                                    StrokeKind::Inside,
                                                );
                                                p.text(
                                                    r.center(),
                                                    Align2::CENTER_CENTER,
                                                    "解码中...",
                                                    FontId::proportional(10.5),
                                                    tp.text_muted,
                                                );
                                            }
                                        }
                                    }
                                });
                            }
                        });
                    });

                paint_glass_panel_into_slot(
                    ui.painter(),
                    slot,
                    inner.response.rect,
                    14.0,
                    bg,
                    accent,
                    true,
                );
            });
        }

        ChatEntry::Assistant {
            text,
            reasoning,
            reasoning_open,
            streaming,
            time,
        } => {
            let glow_slot = ui.painter().add(Shape::Noop);
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin {
                    left: 17,
                    right: 15,
                    top: 12,
                    bottom: 12,
                })
                .show(ui, |ui| {
                    ui.set_max_width(max_bubble_w);
                    ui.horizontal(|ui| {
                        // 带极光圆环底座的矢量角色微标
                        let (ic_r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                        let role_col = if *streaming {
                            palette::NEON_CYAN
                        } else {
                            tp.accent_secondary
                        };
                        ui.painter().circle_filled(
                            ic_r.center(),
                            9.5,
                            palette::with_alpha(role_col, 30),
                        );
                        ui.painter().circle_stroke(
                            ic_r.center(),
                            9.5,
                            Stroke::new(0.9_f32, palette::with_alpha(role_col, 130)),
                        );
                        paint_icon(
                            ui.painter(),
                            ic_r.center(),
                            12.5,
                            if *streaming {
                                IconKind::BrandOrb
                            } else {
                                IconKind::Sparkles
                            },
                            role_col,
                            elapsed,
                        );
                        ui.label(
                            RichText::new("AgentSoul")
                                .size(12.0)
                                .strong()
                                .color(tp.accent_highlight),
                        );
                        if *streaming {
                            mini_tag(ui, "流式生成中", palette::NEON_CYAN);
                        }
                        if let Some(ts) = time.as_deref() {
                            ui.label(
                                RichText::new(ts)
                                    .size(10.5)
                                    .color(tp.text_muted),
                            );
                        }
                    });

                    // 可折叠「深度思考 / 推理过程」灰紫微光块
                    if !reasoning.is_empty() {
                        ui.add_space(7.0);
                        render_reasoning_fold(ui, idx, reasoning, reasoning_open, elapsed);
                    }

                    ui.add_space(7.0);
                    if text.is_empty() && *streaming {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("正在组织回复")
                                    .size(12.5)
                                    .color(tp.text_muted),
                            );
                            paint_stream_cursor(ui, elapsed);
                        });
                    } else if !text.is_empty() {
                        render_markdown_message(ui, idx, text, elapsed);
                        if *streaming {
                            ui.add_space(3.0);
                            ui.horizontal(|ui| {
                                ui.add_space(2.0);
                                paint_stream_cursor(ui, elapsed);
                            });
                        }
                    }
                });

            let rect = inner.response.rect;
            let accent = if *streaming {
                palette::NEON_CYAN
            } else {
                tp.accent_secondary
            };
            let fill = palette::mix_color(tp.bg_card, accent, 0.045, 232);

            // 流式生成中：外围柔和呼吸极光边框光晕
            if *streaming {
                let pulse = 0.5 + 0.5 * (elapsed * 3.2).sin();
                let halo_shapes = vec![
                    Shape::rect_filled(
                        rect.expand(3.2),
                        CornerRadius::same(17),
                        palette::with_alpha(palette::NEON_CYAN, (16.0 + 20.0 * pulse) as u8),
                    ),
                    Shape::rect_stroke(
                        rect.expand(1.0),
                        CornerRadius::same(15),
                        Stroke::new(
                            1.25_f32,
                            palette::with_alpha(palette::NEON_CYAN, (96.0 + 84.0 * pulse) as u8),
                        ),
                        StrokeKind::Outside,
                    ),
                ];
                ui.painter().set(glow_slot, Shape::Vec(halo_shapes));
            }

            paint_glass_panel_into_slot(ui.painter(), bg_slot, rect, 14.0, fill, accent, true);

            // 助手气泡左侧极细渐隐极光能量丝（静息柔亮、流式态呼吸脉动）
            if rect.height() > 26.0 {
                let energy_alpha = if *streaming {
                    let pulse = 0.5 + 0.5 * (elapsed * 3.6).sin();
                    (155.0 + 85.0 * pulse) as u8
                } else {
                    150
                };
                paint_vertical_fading_hairline(
                    ui.painter(),
                    rect.left() + 4.0,
                    rect.top() + 10.0,
                    rect.bottom() - 10.0,
                    2.4,
                    palette::with_alpha(accent, energy_alpha),
                );
            }
        }

        ChatEntry::ToolCall {
            call_id: _,
            name,
            args_summary,
            result_summary,
            ok,
            parallel,
            expanded,
        } => {
            let (status_col, status_label) = match ok {
                None => (palette::AMBER, "执行中"),
                Some(true) => (palette::NEON_CYAN, "成功"),
                Some(false) => (palette::SOFT_RED, "失败"),
            };

            let bg_slot = ui.painter().add(Shape::Noop);
            let bg = palette::mix_color(tp.bg_card, status_col, 0.055, 224);
            let inner = Frame::NONE
                .inner_margin(Margin {
                    left: 15,
                    right: 12,
                    top: 9,
                    bottom: 9,
                })
                .show(ui, |ui| {
                    ui.set_max_width(max_bubble_w);
                    let hdr = ui.horizontal(|ui| {
                        // 矢量状态脉冲点
                        let (dot_r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        if ok.is_none() {
                            let p = 0.5 + 0.5 * (elapsed * 4.0).sin();
                            ui.painter().circle_filled(
                                dot_r.center(),
                                5.0 + p * 2.2,
                                palette::with_alpha(status_col, 78),
                            );
                        } else {
                            ui.painter().circle_filled(
                                dot_r.center(),
                                4.6,
                                palette::with_alpha(status_col, 38),
                            );
                        }
                        ui.painter().circle_filled(dot_r.center(), 3.0, status_col);

                        let (ic_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ic_r.center(),
                            13.0,
                            IconKind::PluginCube,
                            tp.accent_secondary,
                            elapsed,
                        );

                        ui.label(
                            RichText::new(name.as_str())
                                .size(12.0)
                                .monospace()
                                .strong()
                                .color(tp.text_primary),
                        );
                        mini_tag(ui, status_label, status_col);
                        if *parallel {
                            mini_tag(ui, "并发", tp.accent_primary);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(if *expanded { "收起" } else { "展开详情" })
                                    .size(11.0)
                                    .color(tp.text_muted),
                            );
                        });
                    });
                    if hdr
                        .response
                        .interact(Sense::click())
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        *expanded = !*expanded;
                    }

                    if *expanded {
                        ui.add_space(7.0);
                        if !args_summary.is_empty() {
                            ui.label(
                                RichText::new("调用参数")
                                    .size(10.5)
                                    .color(tp.text_muted),
                            );
                            ui.add_space(3.0);
                            Frame::NONE
                                .fill(code_bg)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(tp.accent_secondary, 76),
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(args_summary.as_str())
                                            .size(11.2)
                                            .monospace()
                                            .color(tp.text_secondary),
                                    );
                                });
                        }
                        if let Some(res_txt) = result_summary.as_deref() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("工具返回")
                                    .size(10.5)
                                    .color(tp.text_muted),
                            );
                            ui.add_space(3.0);
                            Frame::NONE
                                .fill(code_bg)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(status_col, 88),
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(if res_txt.is_empty() {
                                            "(空返回)"
                                        } else {
                                            res_txt
                                        })
                                        .size(11.2)
                                        .monospace()
                                        .color(tp.text_primary),
                                    );
                                });
                        }
                    }
                });

            let rect = inner.response.rect;
            paint_glass_panel_into_slot(ui.painter(), bg_slot, rect, 11.0, bg, status_col, false);

            // 左侧 3px 语义发光状态色条（成功翠青 / 失败柔红 / 执行中呼吸琥珀）
            if rect.height() > 16.0 {
                let bar = Rect::from_min_size(
                    pos2(rect.left() + 3.0, rect.top() + 7.0),
                    vec2(3.0, (rect.height() - 14.0).max(6.0)),
                );
                let glow_a = if ok.is_none() {
                    let p = 0.5 + 0.5 * (elapsed * 4.0).sin();
                    (46.0 + 54.0 * p) as u8
                } else {
                    44
                };
                ui.painter().rect_filled(
                    bar.expand2(vec2(1.8, 1.5)),
                    CornerRadius::same(3),
                    palette::with_alpha(status_col, glow_a),
                );
                ui.painter().rect_filled(bar, CornerRadius::same(2), status_col);
            }
        }

        ChatEntry::HmmPush {
            ptr,
            snippet,
            weight,
            topic_shifted,
        } => {
            let bg = palette::mix_color(tp.bg_card, tp.accent_primary, 0.14, 218);
            let bd = palette::with_alpha(tp.accent_primary, 130);
            Frame::NONE
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, bd))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_max_width(max_bubble_w);
                    ui.horizontal_wrapped(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ic_r.center(),
                            13.0,
                            IconKind::Sparkles,
                            tp.accent_primary,
                            elapsed,
                        );
                        ui.label(
                            RichText::new("HMM 主动联想推送")
                                .size(11.5)
                                .strong()
                                .color(tp.accent_primary),
                        );
                        mini_tag(ui, &format!("权重 {:.2}", weight), palette::AURORA_TEAL);
                        if *topic_shifted {
                            mini_tag(ui, "话题切换", palette::AMBER);
                        }
                        if !ptr.is_empty() {
                            ui.label(
                                RichText::new(ptr.as_str())
                                    .size(10.5)
                                    .monospace()
                                    .color(tp.text_muted),
                            );
                        }
                    });
                    if !snippet.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(truncate_chars(snippet, 220))
                                .size(12.0)
                                .color(tp.text_primary),
                        );
                    }
                });
        }

        ChatEntry::SystemNotice {
            kind,
            title,
            detail,
        } => {
            render_notice_card(ui, *kind, title, detail, elapsed);
        }
    }
}

/// 轻量原生 Markdown 排版渲染器（标题字阶 / 深空冰蓝代码块 + 复制 / 引用块 / 矢量圆点列表 / 行内代码与加粗）
fn render_markdown_message(ui: &mut Ui, entry_idx: usize, text: &str, elapsed: f32) {
    let tp = active_palette();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut code_block_idx = 0usize;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```") {
            if !in_code {
                in_code = true;
                code_lang = rest.trim().to_string();
                code_buf.clear();
            } else {
                render_markdown_code_block(
                    ui,
                    entry_idx,
                    code_block_idx,
                    &code_lang,
                    &code_buf,
                    elapsed,
                );
                code_block_idx += 1;
                in_code = false;
                code_lang.clear();
                code_buf.clear();
            }
            continue;
        }

        if in_code {
            if !code_buf.is_empty() {
                code_buf.push('\n');
            }
            code_buf.push_str(raw_line);
            continue;
        }

        if trimmed.is_empty() {
            ui.add_space(5.0);
            continue;
        }

        // Markdown 标题 (# / ## / ###)
        if let Some(h3) = trimmed.strip_prefix("### ") {
            ui.add_space(4.0);
            ui.label(
                RichText::new(h3.trim())
                    .size(13.8)
                    .strong()
                    .color(tp.accent_secondary),
            );
            ui.add_space(2.0);
            continue;
        }
        if let Some(h2) = trimmed.strip_prefix("## ") {
            ui.add_space(6.0);
            ui.label(
                RichText::new(h2.trim())
                    .size(14.8)
                    .strong()
                    .color(tp.text_primary),
            );
            let y = ui.cursor().min.y;
            let x0 = ui.cursor().min.x;
            paint_fading_hairline(
                ui.painter(),
                x0,
                x0 + ui.available_width().min(320.0),
                y,
                1.0,
                palette::with_alpha(tp.accent_secondary, 72),
            );
            ui.add_space(3.0);
            continue;
        }
        if let Some(h1) = trimmed.strip_prefix("# ") {
            ui.add_space(7.0);
            ui.label(
                RichText::new(h1.trim())
                    .size(16.2)
                    .strong()
                    .color(tp.text_primary),
            );
            let y = ui.cursor().min.y;
            let x0 = ui.cursor().min.x;
            paint_fading_hairline(
                ui.painter(),
                x0,
                x0 + ui.available_width().min(380.0),
                y,
                1.1,
                palette::with_alpha(tp.accent_highlight, 96),
            );
            ui.add_space(4.0);
            continue;
        }

        // 引用块 (> ...)
        if let Some(quote) = trimmed.strip_prefix("> ") {
            let q_slot = ui.painter().add(Shape::Noop);
            let q_inner = Frame::NONE
                .inner_margin(Margin {
                    left: 12,
                    right: 10,
                    top: 5,
                    bottom: 5,
                })
                .show(ui, |ui| {
                    ui.label(build_inline_markdown_job(quote, 12.6, tp.text_secondary));
                });
            let qr = q_inner.response.rect;
            ui.painter().set(
                q_slot,
                Shape::Vec(vec![
                    Shape::rect_filled(
                        qr,
                        CornerRadius::same(7),
                        palette::with_alpha(tp.bg_input, 155),
                    ),
                    Shape::rect_filled(
                        Rect::from_min_size(
                            pos2(qr.left() + 2.0, qr.top() + 3.0),
                            vec2(2.5, (qr.height() - 6.0).max(4.0)),
                        ),
                        CornerRadius::same(2),
                        palette::with_alpha(tp.accent_highlight, 195),
                    ),
                ]),
            );
            ui.add_space(3.0);
            continue;
        }

        // 无序列表 (- / * )：纯矢量发光圆点（零豆腐块）
        if let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        {
            ui.horizontal_top(|ui| {
                ui.add_space(4.0);
                let (dot_r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                let c = pos2(dot_r.center().x, dot_r.top() + 8.5);
                ui.painter()
                    .circle_filled(c, 3.8, palette::with_alpha(tp.accent_highlight, 42));
                ui.painter().circle_filled(c, 2.2, tp.accent_highlight);
                ui.label(build_inline_markdown_job(item, 13.0, tp.text_primary));
            });
            ui.add_space(2.0);
            continue;
        }

        // 有序列表 (1. / 2. ...)
        if let Some((num_lbl, item_body)) = split_ordered_list_item(trimmed) {
            ui.horizontal_top(|ui| {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(num_lbl)
                        .size(12.2)
                        .monospace()
                        .strong()
                        .color(tp.accent_secondary),
                );
                ui.label(build_inline_markdown_job(
                    item_body,
                    13.0,
                    tp.text_primary,
                ));
            });
            ui.add_space(2.0);
            continue;
        }

        // 普通段落（支持行内 `code` 与 **加粗**）
        ui.label(build_inline_markdown_job(
            raw_line,
            13.0,
            tp.text_primary,
        ));
    }

    // 流式输出尚未闭合代码块时，优雅实时渲染当前代码块内容
    if in_code && !code_buf.is_empty() {
        render_markdown_code_block(ui, entry_idx, code_block_idx, &code_lang, &code_buf, elapsed);
    }
}

fn split_ordered_list_item(trimmed: &str) -> Option<(&str, &str)> {
    let dot_idx = trimmed.find(". ")?;
    if dot_idx == 0 || dot_idx > 3 {
        return None;
    }
    let prefix = &trimmed[..dot_idx];
    if prefix.chars().all(|c| c.is_ascii_digit()) {
        Some((&trimmed[..=dot_idx], &trimmed[dot_idx + 2..]))
    } else {
        None
    }
}

fn build_inline_markdown_job(line: &str, font_size: f32, base_color: Color32) -> LayoutJob {
    let tp = active_palette();
    let code_bg = palette::mix_color(tp.bg_deep, tp.bg_input, 0.45, 235);
    let mut job = LayoutJob::default();
    let normal_fmt = TextFormat {
        font_id: FontId::proportional(font_size),
        color: base_color,
        ..Default::default()
    };
    let bold_fmt = TextFormat {
        font_id: FontId::proportional(font_size + 0.2),
        color: tp.text_primary,
        ..Default::default()
    };
    let code_fmt = TextFormat {
        font_id: FontId::monospace((font_size - 1.0).max(10.5)),
        color: tp.accent_secondary,
        background: code_bg,
        ..Default::default()
    };

    let mut rest = line;
    while !rest.is_empty() {
        let next_code = rest.find('`');
        let next_bold = rest.find("**");

        let next_special = match (next_code, next_bold) {
            (Some(c), Some(b)) => {
                if c < b {
                    Some((c, '`'))
                } else {
                    Some((b, '*'))
                }
            }
            (Some(c), None) => Some((c, '`')),
            (None, Some(b)) => Some((b, '*')),
            (None, None) => None,
        };

        let Some((pos, kind)) = next_special else {
            job.append(rest, 0.0, normal_fmt.clone());
            break;
        };

        if pos > 0 {
            job.append(&rest[..pos], 0.0, normal_fmt.clone());
        }

        if kind == '`' {
            let after = &rest[pos + 1..];
            if let Some(end) = after.find('`') {
                if end > 0 {
                    job.append(&format!(" {} ", &after[..end]), 0.0, code_fmt.clone());
                }
                rest = &after[end + 1..];
            } else {
                job.append("`", 0.0, normal_fmt.clone());
                rest = after;
            }
        } else {
            let after = &rest[pos + 2..];
            if let Some(end) = after.find("**") {
                if end > 0 {
                    job.append(&after[..end], 0.0, bold_fmt.clone());
                }
                rest = &after[end + 2..];
            } else {
                job.append("**", 0.0, normal_fmt.clone());
                rest = after;
            }
        }
    }
    job
}

fn render_markdown_code_block(
    ui: &mut Ui,
    entry_idx: usize,
    block_idx: usize,
    lang: &str,
    code: &str,
    elapsed: f32,
) {
    let tp = active_palette();
    let code_bg = palette::mix_color(tp.bg_deep, tp.bg_input, 0.45, 255);
    ui.add_space(5.0);
    let copy_id = Id::new(("chat_md_code_copied", entry_idx, block_idx));
    let copied_until: f32 = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(copy_id).unwrap_or(-1.0));
    let is_copied = elapsed < copied_until;

    Frame::NONE
        .fill(code_bg)
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(tp.accent_secondary, 92),
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(11, 8))
        .show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 4.0).min(480.0).max(160.0));
            ui.horizontal(|ui| {
                let lang_lbl = if lang.is_empty() { "code" } else { lang };
                ui.label(
                    RichText::new(lang_lbl)
                        .size(10.5)
                        .monospace()
                        .color(tp.accent_secondary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if mini_chip_button(
                        ui,
                        if is_copied { "已复制" } else { "复制代码" },
                        is_copied,
                        if is_copied {
                            palette::NEON_CYAN
                        } else {
                            tp.accent_secondary
                        },
                    )
                    .clicked()
                    {
                        ui.ctx().copy_text(code.to_string());
                        ui.ctx().data_mut(|d| d.insert_temp(copy_id, elapsed + 1.8));
                    }
                });
            });
            let sep_y = ui.cursor().min.y + 2.0;
            let sx = ui.cursor().min.x;
            paint_fading_hairline(
                ui.painter(),
                sx,
                sx + ui.available_width(),
                sep_y,
                1.0,
                palette::with_alpha(tp.accent_secondary, 56),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(code)
                    .size(11.6)
                    .monospace()
                    .color(tp.text_primary),
            );
        });
    ui.add_space(5.0);
}

fn render_reasoning_fold(
    ui: &mut Ui,
    _idx: usize,
    reasoning: &str,
    open: &mut bool,
    elapsed: f32,
) {
    let tp = active_palette();
    let bg = palette::mix_color(tp.bg_input, tp.accent_primary, 0.08, 220);
    let bd = palette::with_alpha(tp.accent_primary, 88);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, bd))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            let hdr = ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic_r.center(),
                    11.5,
                    IconKind::ChevronRight,
                    tp.accent_primary,
                    elapsed,
                );
                ui.label(
                    RichText::new("深度思考 / 推理过程")
                        .size(11.5)
                        .strong()
                        .color(tp.accent_primary),
                );
                let char_count = reasoning.chars().count();
                ui.label(
                    RichText::new(format!("({char_count} 字)"))
                        .size(10.5)
                        .color(tp.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if *open { "收起" } else { "展开" })
                            .size(10.5)
                            .color(tp.text_secondary),
                    );
                });
            });
            if hdr
                .response
                .interact(Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                *open = !*open;
            }
            if *open {
                ui.add_space(5.0);
                ui.label(
                    RichText::new(reasoning)
                        .size(11.5)
                        .color(tp.text_secondary),
                );
            }
        });
}

fn paint_stream_cursor(ui: &mut Ui, elapsed: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(6.0, 14.0), Sense::hover());
    let alpha = (110.0 + 135.0 * (elapsed * 5.2).sin().abs()) as u8;
    let bar = Rect::from_center_size(rect.center(), vec2(2.6, 13.0));
    ui.painter().rect_filled(
        bar.expand(1.2),
        CornerRadius::same(2),
        palette::with_alpha(palette::NEON_CYAN, alpha / 3),
    );
    ui.painter().rect_filled(
        bar,
        CornerRadius::same(1),
        palette::with_alpha(palette::NEON_CYAN, alpha),
    );
}

fn render_notice_card(
    ui: &mut Ui,
    kind: NoticeKind,
    title: &str,
    detail: &str,
    elapsed: f32,
) {
    let tp = active_palette();
    let (accent, icon) = match kind {
        NoticeKind::Info => (tp.accent_secondary, IconKind::Sparkles),
        NoticeKind::Warn => (palette::AMBER, IconKind::Warn),
        NoticeKind::Error => (palette::SOFT_RED, IconKind::Error),
        NoticeKind::Success => (palette::NEON_CYAN, IconKind::Check),
    };
    let bg = palette::mix_color(tp.bg_card, accent, 0.11, 215);
    let bd = palette::with_alpha(accent, 128);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, bd))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                paint_icon(ui.painter(), ic_r.center(), 13.5, icon, accent, elapsed);
                ui.label(RichText::new(title).size(12.0).strong().color(accent));
            });
            if !detail.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(detail)
                        .size(11.5)
                        .color(tp.text_secondary),
                );
            }
        });
}

fn render_step_limit_card(
    ui: &mut Ui,
    banner: &StepLimitBanner,
    streaming: bool,
    elapsed: f32,
) -> Option<Option<u32>> {
    let tp = active_palette();
    let mut picked: Option<Option<u32>> = None;
    let bg = palette::mix_color(tp.bg_elevated, palette::AMBER, 0.16, 236);
    let bd = palette::with_alpha(palette::AMBER, 190);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.2_f32, bd))
        .corner_radius(CornerRadius::same(13))
        .inner_margin(Margin::same(13))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic_r.center(),
                    15.5,
                    IconKind::Warn,
                    palette::AMBER,
                    elapsed,
                );
                ui.label(
                    RichText::new(format!(
                        "步数预算已暂停 (第 {} / {} 步)",
                        banner.step, banner.max_steps
                    ))
                    .size(13.0)
                    .strong()
                    .color(palette::AMBER),
                );
            });
            ui.add_space(5.0);
            ui.label(
                RichText::new(banner.message.as_str())
                    .size(12.0)
                    .color(tp.text_primary),
            );
            if banner.can_continue && !streaming {
                ui.add_space(9.0);
                ui.horizontal_wrapped(|ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Play),
                        "继续执行 (+80 步)",
                        palette::AMBER,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        picked = Some(Some(80));
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::Sparkles),
                        "继续续航 (无限)",
                        palette::NEON_CYAN,
                        true,
                        elapsed,
                    )
                    .clicked()
                    {
                        picked = Some(Some(0));
                    }
                });
            }
        });
    picked
}

fn render_chat_input_dock(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    dock_rect: Rect,
    elapsed: f32,
) {
    let tp = active_palette();
    let dock_accent = if state.streaming {
        palette::AMBER
    } else {
        tp.accent_secondary
    };
    paint_glass_panel(
        ui.painter(),
        dock_rect,
        14.0,
        tp.bg_glass_strong,
        dock_accent,
        true,
    );

    let mut dock_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(dock_rect.shrink2(vec2(14.0, 9.0)))
            .layout(Layout::top_down(Align::Min)),
    );

    // ── 第 1 行：模型选择胶囊（按供应商分组下拉）+ 5 档思考强度药丸组（窄窗折行 + 省略次要 slug）──
    let mut model_btn_rect = Rect::NOTHING;
    let mut effort_changed = false;
    let dock_avail_w = dock_ui.available_width();
    let supports_reasoning = state.current_model_supports_reasoning().unwrap_or(true);
    let show_provider_slug = dock_avail_w >= 580.0;

    dock_ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
        let max_model_chars = if dock_avail_w < 520.0 { 15 } else { 20 };
        let current_model_text = state
            .selected_model
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|m| truncate_chars(m, max_model_chars))
            .unwrap_or_else(|| {
                if state.models_loading {
                    "加载模型...".to_string()
                } else {
                    "选择模型".to_string()
                }
            });
        let model_hover = if let Some(prov) = state.selected_provider.as_deref().filter(|s| !s.is_empty()) {
            format!("当前供应商: {prov}\n点击切换当前会话模型（按供应商分组，实时生效）")
        } else {
            "切换当前会话模型（按供应商分组，实时生效）".to_string()
        };
        let model_btn = action_pill_button(
            ui,
            Some(IconKind::Layers),
            &current_model_text,
            if state.model_picker_open {
                palette::NEON_CYAN
            } else {
                tp.accent_secondary
            },
            state.model_picker_open,
            elapsed,
        );
        model_btn_rect = model_btn.rect;
        if model_btn.on_hover_text(model_hover).clicked() {
            state.model_picker_open = !state.model_picker_open;
            if state.model_picker_open && state.selectable_models.is_none() && !state.models_loading
            {
                state.models_loading = true;
                api.fetch_models();
            }
        }

        // 5 档思考强度药丸组（内凹暗玻璃托盘：关闭 / 轻 / 均 / 深 / 极；不支持思考时灰置非 off 档）
        ui.label(
            RichText::new("思考强度")
                .size(10.8)
                .color(tp.text_muted),
        );
        let eff_slot = ui.painter().add(Shape::Noop);
        let eff_inner = Frame::NONE
            .inner_margin(Margin::symmetric(3, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let highest_code = state.current_model_highest_effort_code();
                    for (code, label) in REASONING_EFFORT_OPTIONS {
                        let is_off = code == "off";
                        let is_highest = code == "max";
                        let slot_enabled = supports_reasoning || is_off;
                        let active = if !supports_reasoning {
                            is_off
                        } else if is_highest {
                            state.reasoning_effort.eq_ignore_ascii_case("max")
                                || state.reasoning_effort.eq_ignore_ascii_case("xhigh")
                        } else {
                            state.reasoning_effort.eq_ignore_ascii_case(code)
                        };
                        let acc = match code {
                            "off" => tp.text_secondary,
                            "low" => tp.accent_secondary,
                            "medium" => palette::NEON_CYAN,
                            "high" => tp.accent_primary,
                            _ => palette::AMBER,
                        };
                        let resp = ui
                            .add_enabled(
                                slot_enabled,
                                MiniChipWidget {
                                    label,
                                    active,
                                    accent: acc,
                                },
                            )
                            .on_disabled_hover_text("当前模型不支持思考强度调节");
                        if slot_enabled && resp.clicked() && !active {
                            state.reasoning_effort = if is_highest {
                                highest_code.to_string()
                            } else {
                                code.to_string()
                            };
                            effort_changed = true;
                        }
                    }
                });
            });
        paint_pill_tray_into_slot(
            ui.painter(),
            eff_slot,
            eff_inner.response.rect,
            10.0,
            tp.accent_primary,
        );

        if state.model_switching {
            ui.label(
                RichText::new("切换中...")
                    .size(10.5)
                    .color(tp.accent_secondary),
            );
        } else if show_provider_slug {
            if let Some(prov) = state.selected_provider.as_deref().filter(|s| !s.is_empty()) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(truncate_chars(prov, 16))
                            .size(10.2)
                            .monospace()
                            .color(tp.text_muted),
                    );
                });
            }
        }
    });

    if effort_changed {
        state.commit_session_model_change(api);
    }

    if state.model_picker_open {
        render_model_picker_popup(ui.ctx(), api, state, model_btn_rect, elapsed);
    }

    dock_ui.add_space(6.0);

    // ── 第 2 行：步数档位胶囊 + 流式实时步数与停止按钮（窄窗自动换行防 1024px 擦边） ──
    dock_ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new("步数预算")
                .size(11.0)
                .color(tp.text_muted),
        );
        let budget_slot = ui.painter().add(Shape::Noop);
        let budget_inner = Frame::NONE
            .inner_margin(Margin::symmetric(4, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    for b in StepBudget::ALL {
                        let active = state.step_budget == b;
                        let accent = if b == StepBudget::Unlimited {
                            palette::NEON_CYAN
                        } else {
                            tp.accent_secondary
                        };
                        if mini_chip_button(ui, b.label_zh(), active, accent).clicked() {
                            state.step_budget = b;
                        }
                    }
                });
            });
        paint_pill_tray_into_slot(
            ui.painter(),
            budget_slot,
            budget_inner.response.rect,
            11.0,
            dock_accent,
        );

        // 统一 4 档会话权限策略药丸托盘（默认审批 / 自动编辑 / 全自动 / 只读规划）
        ui.add_space(4.0);
        ui.label(
            RichText::new("权限")
                .size(11.0)
                .color(tp.text_muted),
        );
        let perm_slot = ui.painter().add(Shape::Noop);
        let mut perm_changed = false;
        let perm_inner = Frame::NONE
            .inner_margin(Margin::symmetric(3, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (code, label) in PERMISSION_MODE_OPTIONS {
                        let active = state.permission_mode.eq_ignore_ascii_case(code);
                        let acc = match code {
                            "default" => palette::AMBER,
                            "accept-edits" => palette::NEON_CYAN,
                            "auto" => palette::SOFT_RED,
                            _ => tp.accent_secondary,
                        };
                        if mini_chip_button(ui, label, active, acc).clicked() && !active {
                            state.permission_mode = code.to_string();
                            perm_changed = true;
                        }
                    }
                });
            });
        paint_pill_tray_into_slot(
            ui.painter(),
            perm_slot,
            perm_inner.response.rect,
            10.0,
            palette::AMBER,
        );
        if perm_changed {
            state.commit_session_model_change(api);
        }

        let mut render_row2_tail = |ui: &mut Ui| {
            if state.streaming {
                if action_pill_button(
                    ui,
                    Some(IconKind::Close),
                    if state.abort_busy { "停止中..." } else { "停止" },
                    palette::SOFT_RED,
                    true,
                    elapsed,
                )
                .clicked()
                    && !state.abort_busy
                {
                    if let Some(sid) = state
                        .streaming_session_id
                        .clone()
                        .or_else(|| state.selected_session_id.clone())
                    {
                        state.abort_busy = true;
                        api.abort_turn(sid, Some("user_aborted".to_string()));
                    }
                }

                let step_text = if state.active_unlimited || state.active_max_steps == 0 {
                    format!("第 {} 步 · 无限", state.current_step.max(1))
                } else {
                    format!(
                        "第 {} / {} 步",
                        state.current_step.max(1),
                        state.active_max_steps
                    )
                };
                status_beacon(ui, &step_text, palette::NEON_CYAN, true, elapsed);
            } else if let Some(note) = state.last_compact_note.as_deref() {
                ui.label(
                    RichText::new(truncate_chars(note, 34))
                        .size(10.5)
                        .color(palette::AURORA_TEAL),
                );
            }
        };
        if dock_avail_w >= 540.0 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                render_row2_tail(ui);
            });
        } else {
            render_row2_tail(ui);
        }
    });

    dock_ui.add_space(8.0);

    // 底行：宽敞圆润琉璃输入槽（聚焦时双层柔和外晕 + 安全 Ctrl+V 贴图 + 上方缩略图条）+ 发送主胶囊
    let input_id = Id::new("chat_composer_multiline_input");
    let has_focus = dock_ui.ctx().memory(|m| m.has_focus(input_id));
    let any_overlay_open = state.prompt_modal_open
        || state.model_picker_open
        || state.session_menu_id.is_some()
        || state.pending_session_action.is_some()
        || state.preview_lightbox.is_some();

    // 安全 Ctrl+V 贴图：仅在输入框拥有焦点且无浮层打开时监听；排除 Alt/Shift，且与 Event::Paste 同帧去重
    let window_focused = dock_ui.ctx().input(|i| i.focused);
    let paste_event_now = has_focus
        && !any_overlay_open
        && dock_ui
            .ctx()
            .input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
    let phys_held = window_focused && has_focus && !any_overlay_open && ctrl_v_physically_down();
    let phys_edge = phys_held && !state.clip_watch_armed;
    state.clip_watch_armed = phys_held;
    let mut triggered_paste_this_frame = false;
    if paste_event_now && state.pending_images.len() < MAX_PENDING_IMAGES {
        state.request_clipboard_image_async(dock_ui.ctx(), true);
        triggered_paste_this_frame = true;
    }
    if !triggered_paste_this_frame && phys_edge && state.pending_images.len() < MAX_PENDING_IMAGES {
        state.request_clipboard_image_async(dock_ui.ctx(), true);
    }

    // 输入槽正上方：待发送图片缩略图条（最多 6 张，悬停点 x 移除，双击打开灯箱）
    if !state.pending_images.is_empty() {
        let mut remove_at: Option<usize> = None;
        let mut preview_at: Option<usize> = None;
        dock_ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            for (idx, img) in state.pending_images.iter().enumerate() {
                let side = 46.0_f32;
                let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let p = ui.painter();
                p.rect_filled(r, CornerRadius::same(8), tp.bg_input);
                p.rect_stroke(
                    r,
                    CornerRadius::same(8),
                    Stroke::new(1.0_f32, tp.border_glow),
                    StrokeKind::Inside,
                );
                let [iw, ih] = img.thumb_size;
                let scale = (side / iw.max(1) as f32).min(side / ih.max(1) as f32);
                let dw = (iw as f32 * scale).max(1.0);
                let dh = (ih as f32 * scale).max(1.0);
                let dst = Rect::from_center_size(r.center(), vec2(dw, dh));
                p.image(
                    img.thumb.id(),
                    dst,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );

                // 右上角主题适配移除圆钮
                let xr = Rect::from_center_size(
                    pos2(r.right() - 5.0, r.top() + 5.0),
                    vec2(14.0, 14.0),
                );
                let x_resp = ui.interact(xr, resp.id.with(("del", idx)), Sense::click());
                if x_resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
                let xc = if x_resp.hovered() {
                    palette::AMBER
                } else {
                    palette::with_alpha(tp.bg_elevated, 232)
                };
                p.circle_filled(xr.center(), 6.8, xc);
                p.circle_stroke(
                    xr.center(),
                    6.8,
                    Stroke::new(0.9_f32, palette::with_alpha(tp.border_glass, 180)),
                );
                p.text(
                    xr.center(),
                    Align2::CENTER_CENTER,
                    "x",
                    FontId::proportional(9.0),
                    if x_resp.hovered() {
                        tp.bg_void
                    } else {
                        tp.text_primary
                    },
                );
                if x_resp.on_hover_text("移除这张图片").clicked() {
                    remove_at = Some(idx);
                } else if resp.on_hover_text("双击放大预览").double_clicked() {
                    preview_at = Some(idx);
                }
            }
            ui.vertical(|ui| {
                ui.add_space(14.0);
                ui.label(
                    RichText::new(format!(
                        "{} / {} 张",
                        state.pending_images.len(),
                        MAX_PENDING_IMAGES
                    ))
                    .size(10.5)
                    .color(tp.text_muted),
                );
            });
        });
        if let Some(i) = preview_at {
            state.preview_lightbox = Some(ImageLightbox::Pending(i));
        }
        if let Some(i) = remove_at {
            state.remove_pending_image(i);
        }
        dock_ui.add_space(5.0);
    }

    let focus_anim = dock_ui
        .ctx()
        .animate_bool_with_time(input_id.with("focus_glow"), has_focus, 0.16);
    let mut trigger_submit = false;
    if has_focus && !any_overlay_open {
        let shift_down = dock_ui.input(|i| i.modifiers.shift);
        if !shift_down && dock_ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            trigger_submit = true;
        }
    }

    let send_btn_w = 108.0_f32;
    let input_w = (dock_ui.available_width() - send_btn_w - 12.0).max(160.0);
    let input_h = (dock_ui.available_height()).clamp(50.0, 82.0);

    dock_ui.horizontal_top(|ui| {
        let box_rect = Rect::from_min_size(ui.cursor().min, vec2(input_w, input_h));
        let focus_col = if state.streaming {
            palette::AMBER
        } else {
            tp.accent_secondary
        };

        // 聚焦时叠加双层柔和极光外晕
        if focus_anim > 0.02 {
            let breath = 0.85 + 0.15 * (elapsed * 2.4).sin();
            ui.painter().rect_filled(
                box_rect.expand(4.2),
                CornerRadius::same(16),
                palette::with_alpha(focus_col, (18.0 * focus_anim * breath) as u8),
            );
            ui.painter().rect_filled(
                box_rect.expand(2.0),
                CornerRadius::same(14),
                palette::with_alpha(focus_col, (34.0 * focus_anim * breath) as u8),
            );
        }

        let box_fill = palette::mix_color(tp.bg_input, focus_col, 0.04 * focus_anim, 245);
        let box_bd = palette::mix_color(
            tp.border_glass,
            focus_col,
            0.18 + 0.72 * focus_anim,
            (150.0 + 75.0 * focus_anim) as u8,
        );
        ui.painter()
            .rect_filled(box_rect, CornerRadius::same(12), box_fill);
        ui.painter().rect_stroke(
            box_rect,
            CornerRadius::same(12),
            Stroke::new(1.0 + 0.25 * focus_anim, box_bd),
            StrokeKind::Inside,
        );
        if focus_anim > 0.05 && box_rect.width() > 36.0 {
            paint_fading_hairline(
                ui.painter(),
                box_rect.left() + 14.0,
                box_rect.right() - 14.0,
                box_rect.top() + 1.1,
                1.0,
                palette::mix_color(tp.text_primary, focus_col, 0.45, (112.0 * focus_anim) as u8),
            );
        }
        {
            let mut ed_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(box_rect.shrink2(vec2(12.0, 8.0)))
                    .layout(Layout::top_down(Align::Min)),
            );
            ScrollArea::vertical()
                .id_salt("chat_composer_scroll")
                .auto_shrink([false; 2])
                .show(&mut ed_ui, |ui| {
                    let hint = if state.viewing_archived_session.is_some() {
                        "已归档会话仅只读，请先点击上方「恢复会话」后再发送消息..."
                    } else if state.streaming {
                        "流式运行中: 输入内容按 Enter 即时插话纠偏 (Shift+Enter 换行)..."
                    } else {
                        "输入对话指令，Enter 发送，Shift+Enter 换行，Ctrl+V 贴图..."
                    };
                    ui.add(
                        egui::TextEdit::multiline(&mut state.input_text)
                            .id(input_id)
                            .frame(false)
                            .hint_text(hint)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                });
        }
        ui.allocate_rect(box_rect, Sense::hover());

        ui.vertical(|ui| {
            ui.add_space(4.0);
            let can_send = (!state.input_text.trim().is_empty()
                || (!state.pending_images.is_empty() && !state.streaming))
                && !state.steer_busy
                && state.viewing_archived_session.is_none();
            let (btn_label, btn_icon, btn_accent) = if state.streaming {
                (
                    if state.steer_busy {
                        "纠偏中..."
                    } else {
                        "插话纠偏"
                    },
                    IconKind::Sparkles,
                    palette::AMBER,
                )
            } else {
                ("发送", IconKind::Play, palette::NEON_CYAN)
            };
            let resp = action_pill_button(
                ui,
                Some(btn_icon),
                btn_label,
                btn_accent,
                can_send,
                elapsed,
            );
            if resp.clicked() && can_send {
                trigger_submit = true;
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if mini_chip_button(
                    ui,
                    if state.clip_busy { "贴图中" } else { "贴图" },
                    !state.pending_images.is_empty(),
                    tp.accent_secondary,
                )
                .on_hover_text("从剪贴板粘贴图片（也可聚焦输入框直接按 Ctrl+V，最多 6 张）")
                .clicked()
                {
                    state.request_clipboard_image_async(ui.ctx(), false);
                }

                // 通用“插件快捷开关槽”：已装可快捷切换的插件直接在此一键开关
                for plugin in &mut state.quick_toggle_plugins {
                    let tip = if plugin.active {
                        format!("点击停用插件「{}」", plugin.label)
                    } else {
                        format!("点击启用插件「{}」", plugin.label)
                    };
                    if mini_chip_button(ui, &plugin.label, plugin.active, tp.accent_primary)
                        .on_hover_text(tip)
                        .clicked()
                    {
                        plugin.active = !plugin.active;
                        let action = if plugin.active { "enable" } else { "disable" };
                        api.plugin_action(plugin.id.clone(), action.to_string());
                    }
                }
            });
        });
    });

    if trigger_submit {
        state.trigger_send_or_steer(api);
    }

    ui.allocate_rect(dock_rect, Sense::hover());
}

/// 全屏 4 主题琉璃图片灯箱（点击遮罩、点击图片本身、点关闭按钮或按 Esc 均可优雅关闭）。
fn render_image_lightbox_overlay(
    ctx: &egui::Context,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let Some(target) = state.preview_lightbox else {
        return;
    };
    let tp = active_palette();

    let (title_label, tex_opt, size_vec) = match target {
        ImageLightbox::Pending(idx) => {
            if let Some(item) = state.pending_images.get(idx) {
                let [w, h] = item.thumb_size;
                (
                    format!("待发送图片 · {w}x{h}"),
                    Some(item.thumb.clone()),
                    vec2(w.max(1) as f32, h.max(1) as f32),
                )
            } else {
                state.preview_lightbox = None;
                return;
            }
        }
        ImageLightbox::Message { hash, size } => {
            let tex = state.lookup_cached_chat_texture(hash);
            let sz = tex
                .as_ref()
                .map(|t| t.size_vec2())
                .unwrap_or_else(|| vec2(size[0].max(1) as f32, size[1].max(1) as f32));
            (
                format!("图片预览 · {:.0}x{:.0}", sz.x, sz.y),
                tex,
                sz,
            )
        }
    };

    let Some(tex) = tex_opt else {
        state.preview_lightbox = None;
        return;
    };

    let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
    let screen = ctx.screen_rect();

    // 全屏半透明点击关闭遮罩（Order::Foreground）
    egui::Area::new(Id::new("chat_image_lightbox_backdrop"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .interactable(true)
        .show(ctx, |ui| {
            let (_, bg_resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                palette::with_alpha(tp.bg_void, 178),
            );
            if bg_resp.clicked() {
                close = true;
            }
        });

    let max_w = (screen.width() * 0.82).max(220.0);
    let max_h = (screen.height() * 0.78).max(180.0);
    let scale = (max_w / size_vec.x.max(1.0))
        .min(max_h / size_vec.y.max(1.0))
        .min(1.0);
    let disp = vec2(
        (size_vec.x * scale).max(80.0),
        (size_vec.y * scale).max(80.0),
    );

    egui::Area::new(Id::new("chat_image_lightbox_card"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .interactable(true)
        .show(ctx, |ui| {
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = Frame::NONE
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(title_label)
                                .size(12.5)
                                .strong()
                                .color(tp.text_primary),
                        );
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
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let (img_rect, img_resp) = ui.allocate_exact_size(disp, Sense::click());
                    if img_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    ui.painter()
                        .rect_filled(img_rect, CornerRadius::same(10), tp.bg_input);
                    ui.painter().image(
                        tex.id(),
                        img_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.painter().rect_stroke(
                        img_rect,
                        CornerRadius::same(10),
                        Stroke::new(1.0_f32, tp.border_glass),
                        StrokeKind::Inside,
                    );
                    if img_resp.on_hover_text("点击图片或按 Esc 关闭预览").clicked() {
                        close = true;
                    }
                });
            paint_glass_panel_into_slot(
                ui.painter(),
                bg_slot,
                inner.response.rect,
                16.0,
                tp.bg_glass_strong,
                tp.accent_highlight,
                true,
            );
        });

    if close {
        state.preview_lightbox = None;
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 右栏顶置：实时 60fps SoulRig 灵境伴随 PiP + 声波光环 (Voice Aura Ring)
// ═════════════════════════════════════════════════════════════════════════════

fn paint_voice_aura_ring(
    painter: &egui::Painter,
    center: egui::Pos2,
    base_radius: f32,
    energy: f32,
    elapsed: f32,
    primary: Color32,
    secondary: Color32,
    highlight: Color32,
) {
    let e = energy.clamp(0.0, 1.0);
    let breath = 0.5 + 0.5 * (elapsed * 2.1).sin();

    // 外层多层径向氛围光晕（随语流/PCM RMS 能量动态膨胀与提亮）
    paint_radial_glow(
        painter,
        center,
        base_radius * (1.28 + 0.24 * e + 0.05 * breath),
        primary,
        (24.0 + 48.0 * e + 10.0 * breath).clamp(16.0, 96.0) as u8,
    );
    paint_radial_glow(
        painter,
        center,
        base_radius * (0.96 + 0.16 * e),
        secondary,
        (22.0 + 54.0 * e).clamp(14.0, 108.0) as u8,
    );

    // 内环与外环同心发光轨
    let r_outer = base_radius + 4.0 + 8.5 * e + 1.8 * breath;
    let r_inner = base_radius - 3.5 + 3.2 * e;
    painter.circle_stroke(
        center,
        r_outer,
        Stroke::new(
            1.2 + 1.1 * e,
            palette::with_alpha(secondary, (56.0 + 130.0 * e + 24.0 * breath).min(220.0) as u8),
        ),
    );
    painter.circle_stroke(
        center,
        r_inner,
        Stroke::new(
            1.0 + 0.8 * e,
            palette::with_alpha(primary, (48.0 + 110.0 * e).min(195.0) as u8),
        ),
    );

    // 32 段谐波声纹弧：静止时呈月光细丝慢旋，说话/朗读时按多频波形实时起伏
    let segments = 32usize;
    let mut ring_pts = Vec::with_capacity(segments + 1);
    for i in 0..=segments {
        let frac = (i % segments) as f32 / segments as f32;
        let angle = frac * std::f32::consts::TAU + elapsed * (0.45 + 0.85 * e);
        let wave1 = (angle * 3.0 - elapsed * 5.6).sin();
        let wave2 = (angle * 5.0 + elapsed * 8.4).cos();
        let harmonic = (0.55 * wave1 + 0.45 * wave2).abs();
        let ripple = (1.2 + 0.8 * breath) + e * (4.5 + 9.5 * harmonic);
        let r = base_radius + ripple;
        ring_pts.push(pos2(center.x + angle.cos() * r, center.y + angle.sin() * r));
    }
    painter.add(Shape::line(
        ring_pts,
        Stroke::new(
            1.35 + 1.25 * e,
            palette::mix_color(
                secondary,
                highlight,
                (0.28 + 0.62 * e).clamp(0.0, 1.0),
                (78.0 + 158.0 * e + 26.0 * breath).min(242.0) as u8,
            ),
        ),
    ));

    // 2 道反向旋转的高光声波弧段
    let arc_span = 0.55 + 0.65 * e;
    for k in 0..2 {
        let start = elapsed * (1.1 + 1.8 * e) * if k == 0 { 1.0 } else { -0.82 }
            + (k as f32) * std::f32::consts::PI;
        let arc_r = r_outer + 2.5 + (k as f32) * 2.5;
        let steps = 14usize;
        let mut pts = Vec::with_capacity(steps + 1);
        for s in 0..=steps {
            let a = start + arc_span * (s as f32 / steps as f32);
            pts.push(pos2(center.x + a.cos() * arc_r, center.y + a.sin() * arc_r));
        }
        let col = if k == 0 { highlight } else { primary };
        painter.add(Shape::line(
            pts,
            Stroke::new(
                1.6 + 1.0 * e,
                palette::with_alpha(col, (68.0 + 162.0 * e).min(238.0) as u8),
            ),
        ));
    }
}

fn render_companion_pip_card(
    ui: &mut Ui,
    state: &mut ChatPanelState,
    comp: &mut ChatCompanionContext<'_>,
    elapsed: f32,
) {
    let tp = active_palette();
    let voice_energy = state
        .streaming_speech_energy()
        .max(comp.soulrig.lip_level())
        .clamp(0.0, 1.0);
    let is_speaking =
        state.is_streaming_output() || comp.soulrig.is_voice_playing() || voice_energy > 0.06;

    // 标题行：灵境伴随 + 悬浮开关 + 折叠按钮
    ui.horizontal(|ui| {
        render_section_title(
            ui,
            IconKind::VoiceWave,
            "灵境伴随",
            if is_speaking {
                tp.accent_highlight
            } else {
                tp.accent_secondary
            },
            elapsed,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let fold_lbl = if state.companion_pip_expanded {
                "收起"
            } else {
                "展开"
            };
            if mini_chip_button(ui, fold_lbl, false, tp.text_secondary).clicked() {
                state.companion_pip_expanded = !state.companion_pip_expanded;
            }
            let float_lbl = if comp.floating_open {
                "已悬浮"
            } else {
                "悬浮"
            };
            if mini_chip_button(ui, float_lbl, comp.floating_open, tp.accent_primary)
                .on_hover_text("唤出或收起独立无边框透明悬浮桌宠 (Ctrl+Shift+C)")
                .clicked()
            {
                state.pending_open_floating_companion = true;
            }
        });
    });

    if !state.companion_pip_expanded {
        ui.add_space(4.0);
        Frame::NONE
            .fill(palette::with_alpha(tp.bg_card, 190))
            .stroke(Stroke::new(1.0_f32, tp.border_glass))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(9, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let status_txt = if comp.soulrig.is_voice_playing() {
                        "原声朗读对口型中"
                    } else if state.streaming {
                        "流式情绪联动中"
                    } else {
                        "60fps 灵境伴随待命中"
                    };
                    status_beacon(
                        ui,
                        status_txt,
                        if is_speaking {
                            tp.accent_highlight
                        } else {
                            tp.accent_secondary
                        },
                        is_speaking,
                        elapsed,
                    );
                });
            });
        return;
    }

    ui.add_space(6.0);
    let card_slot = ui.painter().add(Shape::Noop);
    let inner_res = Frame::NONE
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            let stage_w = ui.available_width().max(150.0);
            let stage_h = 148.0_f32;
            let (stage_rect, stage_resp) =
                ui.allocate_exact_size(vec2(stage_w, stage_h), Sense::click());
            if stage_resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }

            // 鼠标追视与数据驱动皮肤区域点击互动
            if let Some(pos) = stage_resp.hover_pos() {
                let nx = ((pos.x - stage_rect.center().x) / (stage_rect.width() * 0.5))
                    .clamp(-1.0, 1.0);
                let ny = ((pos.y - stage_rect.center().y) / (stage_rect.height() * 0.5))
                    .clamp(-1.0, 1.0);
                comp.live2d.target_look_x = nx;
                comp.live2d.target_look_y = ny;
            }
            if stage_resp.clicked() {
                if let Some(pos) = stage_resp.interact_pointer_pos() {
                    let nx = ((pos.x - stage_rect.left()) / stage_rect.width().max(1.0))
                        .clamp(0.0, 1.0);
                    let ny = ((pos.y - stage_rect.top()) / stage_rect.height().max(1.0))
                        .clamp(0.0, 1.0);
                    if let Some(outcome) = comp.soulrig.interact_manifest_at(nx, ny) {
                        comp.live2d.speak(outcome.whisper, 3.6);
                    } else {
                        let _ = comp.soulrig.play_motion("wave_hello");
                        comp.live2d.speak("我在这里听着呢，随时吩咐。", 3.0);
                    }
                }
            }

            let p = ui.painter();
            let stage_cr = CornerRadius::same(11);
            let stage_bg = palette::mix_color(tp.bg_deep, tp.accent_primary, 0.08, 224);
            p.rect_filled(stage_rect, stage_cr, stage_bg);
            p.rect_stroke(
                stage_rect,
                stage_cr,
                Stroke::new(
                    1.0_f32,
                    palette::mix_color(
                        tp.border_glass,
                        tp.accent_highlight,
                        0.22 + 0.58 * voice_energy,
                        (126.0 + 96.0 * voice_energy).min(235.0) as u8,
                    ),
                ),
                StrokeKind::Inside,
            );

            // 反应式声波光环 (Voice Aura Ring)
            let ring_radius = (stage_rect.width().min(stage_rect.height()) * 0.36).clamp(36.0, 56.0);
            paint_voice_aura_ring(
                p,
                stage_rect.center() + vec2(0.0, 2.0),
                ring_radius,
                voice_energy,
                elapsed,
                tp.accent_primary,
                tp.accent_secondary,
                tp.accent_highlight,
            );

            // 实时 60fps OpenGL SoulRig 渲染；无 GL / 无模型时优雅回退透明立绘或发光灵核
            let gl_ok = comp.soulrig.paint_gl_pip(
                p,
                comp.frame_id,
                ui.clip_rect().intersect(stage_rect),
                stage_rect.shrink(3.0),
                comp.live2d,
                comp.dt,
            );
            if !gl_ok {
                if let Some(tex) = comp.live2d_bank.texture_for_action(comp.live2d.action) {
                    let ts = tex.size_vec2();
                    let aspect = (ts.x / ts.y.max(1.0)).clamp(0.45, 1.8);
                    let h = stage_rect.height() - 8.0;
                    let w = (h * aspect).min(stage_rect.width() - 10.0);
                    let img_rect = Rect::from_center_size(
                        stage_rect.center() + vec2(0.0, 4.0 - comp.live2d.bounce * 3.0),
                        vec2(w, h),
                    );
                    p.image(
                        tex.id(),
                        img_rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    paint_icon(
                        p,
                        stage_rect.center(),
                        34.0,
                        IconKind::BrandOrb,
                        tp.accent_highlight,
                        elapsed,
                    );
                }
            }

            // 顶部情绪联动状态胶囊 + 实时能量微标
            let mode_badge = if comp.soulrig.is_voice_playing() {
                "PCM 对口型"
            } else if state.is_streaming_output() {
                "流式说话中"
            } else if let Some(mid) = comp.soulrig.active_motion_id() {
                find_motion_spec(mid).map(|s| s.full_zh).unwrap_or("3D 动作")
            } else {
                "情绪联动"
            };
            let badge_rect = Rect::from_min_size(
                pos2(stage_rect.left() + 6.0, stage_rect.top() + 6.0),
                vec2(72.0, 18.0),
            );
            p.rect_filled(
                badge_rect,
                CornerRadius::same(9),
                palette::with_alpha(tp.bg_void, 178),
            );
            p.rect_stroke(
                badge_rect,
                CornerRadius::same(9),
                Stroke::new(
                    1.0_f32,
                    palette::with_alpha(
                        if is_speaking {
                            tp.accent_highlight
                        } else {
                            tp.accent_secondary
                        },
                        136,
                    ),
                ),
                StrokeKind::Inside,
            );
            p.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                mode_badge,
                FontId::proportional(9.8),
                if is_speaking {
                    tp.accent_highlight
                } else {
                    tp.text_primary
                },
            );

            // 底部柔和轻语条（若当前处于轻语气泡有效期内）
            if let Some((line, expire_at)) = &comp.live2d.speech {
                if comp.live2d.elapsed < *expire_at && !line.trim().is_empty() {
                    let bar_rect = Rect::from_min_max(
                        pos2(stage_rect.left() + 5.0, stage_rect.bottom() - 22.0),
                        pos2(stage_rect.right() - 5.0, stage_rect.bottom() - 4.0),
                    );
                    p.rect_filled(
                        bar_rect,
                        CornerRadius::same(7),
                        palette::with_alpha(tp.bg_void, 192),
                    );
                    p.text(
                        bar_rect.center(),
                        Align2::CENTER_CENTER,
                        truncate_chars(line.trim(), 17),
                        FontId::proportional(10.0),
                        tp.text_primary,
                    );
                }
            }

            ui.add_space(7.0);

            // 一键「语音朗读」+ 当前能量百分比读数
            let tts_busy = comp.soulrig.is_tts_busy();
            let tts_playing = comp.soulrig.is_voice_playing();
            ui.horizontal(|ui| {
                let (tts_lbl, tts_accent, tts_primary) = if tts_busy {
                    ("合成中…", palette::AMBER, false)
                } else if tts_playing {
                    ("停止朗读", palette::SOFT_RED, true)
                } else {
                    ("语音朗读", tp.accent_secondary, true)
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::VoiceWave),
                    tts_lbl,
                    tts_accent,
                    tts_primary,
                    elapsed,
                )
                .on_hover_text("调用本机 :8899 语音服务朗读最近一条回复并驱动实时口型")
                .clicked()
                {
                    if tts_playing {
                        comp.soulrig.stop_audio();
                        state.pending_companion_toast = Some(("已停止语音朗读".to_string(), true));
                    } else if !tts_busy {
                        let text = state.latest_assistant_reply_text();
                        if let Err(err) = comp.soulrig.start_voice_test(text.as_deref()) {
                            state.pending_companion_toast =
                                Some((format!("语音朗读启动失败: {err}"), false));
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let pct = (voice_energy * 100.0).round() as u32;
                    ui.label(
                        RichText::new(format!("声能 {pct}%"))
                            .size(10.2)
                            .monospace()
                            .color(if is_speaking {
                                tp.accent_highlight
                            } else {
                                tp.text_muted
                            }),
                    );
                });
            });

            ui.add_space(6.0);

            // 快捷 5 动作编舞胶囊（挥手 / 眨眼 / 旋身 / 害羞 / 托腮）
            let cur_motion = comp.soulrig.active_motion_id().map(str::to_string);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for mid in QUICK_COMPANION_MOTION_IDS {
                    let spec = find_motion_spec(mid);
                    let lbl = spec.map(|s| s.short_zh).unwrap_or(mid);
                    let active = cur_motion.as_deref() == Some(mid);
                    if mini_chip_button(ui, lbl, active, tp.accent_primary)
                        .on_hover_text(spec.map(|s| s.full_zh).unwrap_or(mid))
                        .clicked()
                    {
                        if active {
                            comp.soulrig.stop_motion();
                        } else if comp.soulrig.play_motion(mid) {
                            let label_zh = spec.map(|s| s.full_zh).unwrap_or(lbl);
                            comp.live2d.speak(format!("为你演示「{label_zh}」！"), 2.8);
                        }
                    }
                }
            });
        });

    paint_glass_panel_into_slot(
        ui.painter(),
        card_slot,
        inner_res.response.rect,
        12.0,
        palette::with_alpha(tp.bg_card, 212),
        if is_speaking {
            tp.accent_highlight
        } else {
            tp.accent_secondary
        },
        is_speaking,
    );
}

/// 当主舞台或工作投屏画中画已展示角色时，在右抽屉顶部渲染紧凑伴随控制条（零重复 GL 画面，完整保留语音朗读、悬浮桌宠与 5 快捷 3D 动作）。
fn render_companion_controls_strip(
    ui: &mut Ui,
    state: &mut ChatPanelState,
    comp: &mut ChatCompanionContext<'_>,
    elapsed: f32,
) {
    let tp = active_palette();
    let voice_energy = state
        .streaming_speech_energy()
        .max(comp.soulrig.lip_level())
        .clamp(0.0, 1.0);
    let is_speaking =
        state.is_streaming_output() || comp.soulrig.is_voice_playing() || voice_energy > 0.06;

    ui.horizontal(|ui| {
        render_section_title(
            ui,
            IconKind::VoiceWave,
            "灵境伴随",
            if is_speaking {
                tp.accent_highlight
            } else {
                tp.accent_secondary
            },
            elapsed,
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let float_lbl = if comp.floating_open {
                "已悬浮"
            } else {
                "悬浮"
            };
            if mini_chip_button(ui, float_lbl, comp.floating_open, tp.accent_primary)
                .on_hover_text("唤出或收起独立无边框透明悬浮桌宠 (Ctrl+Shift+C)")
                .clicked()
            {
                state.pending_open_floating_companion = true;
            }
        });
    });

    ui.add_space(6.0);
    let tts_busy = comp.soulrig.is_tts_busy();
    let tts_playing = comp.soulrig.is_voice_playing();
    Frame::NONE
        .fill(palette::with_alpha(tp.bg_card, 205))
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (tts_lbl, tts_accent, tts_primary) = if tts_busy {
                    ("合成中…", palette::AMBER, false)
                } else if tts_playing {
                    ("停止朗读", palette::SOFT_RED, true)
                } else {
                    ("语音朗读", tp.accent_secondary, true)
                };
                if action_pill_button(
                    ui,
                    Some(IconKind::VoiceWave),
                    tts_lbl,
                    tts_accent,
                    tts_primary,
                    elapsed,
                )
                .on_hover_text("调用本机 :8899 语音服务朗读最近一条回复并驱动实时口型")
                .clicked()
                {
                    if tts_playing {
                        comp.soulrig.stop_audio();
                        state.pending_companion_toast = Some(("已停止语音朗读".to_string(), true));
                    } else if !tts_busy {
                        let text = state.latest_assistant_reply_text();
                        if let Err(err) = comp.soulrig.start_voice_test(text.as_deref()) {
                            state.pending_companion_toast =
                                Some((format!("语音朗读启动失败: {err}"), false));
                        }
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let pct = (voice_energy * 100.0).round() as u32;
                    ui.label(
                        RichText::new(format!("声能 {pct}%"))
                            .size(10.2)
                            .monospace()
                            .color(if is_speaking {
                                tp.accent_highlight
                            } else {
                                tp.text_muted
                            }),
                    );
                });
            });

            ui.add_space(6.0);
            let cur_motion = comp.soulrig.active_motion_id().map(str::to_string);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for mid in QUICK_COMPANION_MOTION_IDS {
                    let spec = find_motion_spec(mid);
                    let lbl = spec.map(|s| s.short_zh).unwrap_or(mid);
                    let active = cur_motion.as_deref() == Some(mid);
                    if mini_chip_button(ui, lbl, active, tp.accent_primary)
                        .on_hover_text(spec.map(|s| s.full_zh).unwrap_or(mid))
                        .clicked()
                    {
                        if active {
                            comp.soulrig.stop_motion();
                        } else if comp.soulrig.play_motion(mid) {
                            let label_zh = spec.map(|s| s.full_zh).unwrap_or(lbl);
                            comp.live2d.speak(format!("为你演示「{label_zh}」！"), 2.8);
                        }
                    }
                }
            });
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// 右栏：实时体征 + 待你拍板 ask_user + 实时工具轨迹 (252px)
// ═════════════════════════════════════════════════════════════════════════════

#[allow(clippy::too_many_arguments)]
fn render_right_telemetry_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    width: f32,
    height: f32,
    elapsed: f32,
    avatar: Option<&mut StageAvatarContext<'_>>,
) {
    let tp = active_palette();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        tp.bg_glass_strong,
        tp.accent_primary,
        true,
    );

    let inner = rect.shrink(12.0);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );

    ScrollArea::vertical()
        .id_salt("chat_right_telemetry_scroll")
        .auto_shrink([false; 2])
        .show(&mut child, |ui| {
            // ── 0. 实时 60fps SoulRig 灵境伴随卡（经典三栏/折叠 PiP 显示全量画中画，直播/投屏态显示紧凑语音与动作条）──
            if let Some(av) = avatar {
                let frame_id = av.frame_id;
                let dt = av.dt;
                let floating_open = av.floating_open;
                if let (Some(live2d), Some(live2d_bank), Some(soulrig)) = (
                    av.live2d.as_deref_mut(),
                    av.live2d_bank.as_deref_mut(),
                    av.soulrig.as_deref_mut(),
                ) {
                    let mut comp = ChatCompanionContext {
                        live2d,
                        live2d_bank,
                        soulrig,
                        frame_id,
                        dt,
                        floating_open,
                    };
                    if state.stage_mode == StageMode::Classic
                        || (state.stage_mode == StageMode::WorkScreenShare && state.pip_collapsed)
                    {
                        render_companion_pip_card(ui, state, &mut comp, elapsed);
                    } else {
                        render_companion_controls_strip(ui, state, &mut comp, elapsed);
                    }
                    ui.add_space(10.0);
                }
            }

            // ── 1. 实时体征卡 ───────────────────────────────────────────────
            ui.horizontal(|ui| {
                render_section_title(ui, IconKind::VitalPulse, "实时体征", tp.accent_secondary, elapsed);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if mini_chip_button(ui, "收起", false, tp.accent_primary)
                        .on_hover_text("收起实时体征面板")
                        .clicked()
                    {
                        state.telemetry_drawer_open = false;
                    }
                    if mini_chip_button(ui, "刷新引擎", state.engine_loading, palette::NEON_CYAN)
                        .clicked()
                    {
                        state.engine_loading = true;
                        let sid = state.selected_session_id.clone().unwrap_or_default();
                        api.fetch_harness_engine(sid);
                        api.fetch_models();
                    }
                });
            });
            ui.add_space(6.0);
            Frame::NONE
                .fill(palette::with_alpha(tp.bg_card, 210))
                .stroke(Stroke::new(1.0_f32, tp.border_glass))
                .corner_radius(CornerRadius::same(11))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    let model = state
                        .selected_model
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| health.and_then(|h| h.model.as_deref()))
                        .unwrap_or("未配置");
                    let proto = health
                        .and_then(|h| h.protocol.as_deref())
                        .unwrap_or("--");
                    let node_mem = status
                        .and_then(|s| s.core.as_ref())
                        .and_then(|c| c.rss_mb)
                        .map(|m| format!("{m:.1} MB"))
                        .unwrap_or_else(|| "--".to_string());
                    let rust_mem = health
                        .and_then(|h| h.kernel.as_ref())
                        .and_then(|k| k.rss_mb)
                        .map(|m| format!("{m:.1} MB"))
                        .unwrap_or_else(|| "--".to_string());
                    let sessions_cnt = health
                        .and_then(|h| h.sessions)
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| state.sessions.len().to_string());
                    let tool_cnt = state
                        .known_tool_count
                        .map(|n| format!("{n} 个"))
                        .unwrap_or_else(|| format!("本轮 {} 次", state.tool_trace.len()));

                    let eff_lbl = if state.current_model_supports_reasoning() == Some(false) {
                        "不支持"
                    } else {
                        reasoning_effort_label(&state.reasoning_effort)
                    };
                    kv_row(ui, "模型", &truncate_chars(model, 20), palette::NEON_CYAN);
                    kv_row(ui, "思考强度", eff_lbl, tp.accent_primary);
                    kv_row(ui, "协议", proto, tp.accent_secondary);
                    kv_row(ui, "工具调用", &tool_cnt, tp.accent_primary);
                    kv_row(ui, "Node 内存", &node_mem, tp.text_primary);
                    kv_row(ui, "Rust 内核", &rust_mem, palette::AURORA_TEAL);
                    kv_row(ui, "实时会话", &sessions_cnt, tp.text_primary);
                });

            ui.add_space(11.0);

            // ── 1b. DSH 级 99% 前缀缓存仪表盘（兜底全 0 未采样态）──────────────
            render_cache_telemetry_card(ui, state.sampled_cache_snapshot(), elapsed);

            ui.add_space(11.0);

            // ── 1c. 星枢 6 槽位实时水平堆叠能量条（兜底全 0 未采样态）──────────
            render_six_slots_card(ui, state.sampled_six_slots(), elapsed);

            ui.add_space(11.0);

            // ── 1d. 多代理活跃子任务树 ──────────────────────────────────────
            render_subtask_tree_card(ui, state.engine_snapshot.as_ref(), elapsed);

            ui.add_space(12.0);

            // ── 2. 待你拍板 ask_user 卡片 ──────────────────────────────────
            ui.horizontal(|ui| {
                render_section_title(
                    ui,
                    IconKind::Warn,
                    "待你拍板 ask_user",
                    if state.open_questions.is_empty() {
                        tp.text_secondary
                    } else {
                        palette::AMBER
                    },
                    elapsed,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if mini_chip_button(ui, "刷新", false, tp.accent_secondary).clicked() {
                        state.questions_loading = true;
                        api.fetch_questions();
                    }
                });
            });
            ui.add_space(6.0);

            if state.open_questions.is_empty() {
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_card, 175))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 96)))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(if state.questions_loading {
                                "正在同步待拍板队列..."
                            } else {
                                "暂无待你拍板的问题"
                            })
                            .size(11.5)
                            .color(tp.text_muted),
                        );
                    });
            } else {
                let mut submit_answer: Option<(String, String)> = None;
                for q in &state.open_questions {
                    let urgency_col = if q.urgency.eq_ignore_ascii_case("block") {
                        palette::SOFT_RED
                    } else {
                        palette::AMBER
                    };
                    Frame::NONE
                        .fill(palette::mix_color(tp.bg_card, urgency_col, 0.10, 224))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(urgency_col, 130)))
                        .corner_radius(CornerRadius::same(11))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                mini_tag(
                                    ui,
                                    if q.urgency.is_empty() {
                                        "待回复"
                                    } else {
                                        q.urgency.as_str()
                                    },
                                    urgency_col,
                                );
                                if let Some(sid) = q.session_id.as_deref() {
                                    ui.label(
                                        RichText::new(short_id(sid))
                                            .size(10.0)
                                            .monospace()
                                            .color(tp.text_muted),
                                    );
                                }
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(q.question.as_str())
                                    .size(12.0)
                                    .strong()
                                    .color(tp.text_primary),
                            );
                            if !q.detail.is_empty() {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(truncate_chars(&q.detail, 120))
                                        .size(11.0)
                                        .color(tp.text_secondary),
                                );
                            }

                            let busy = state.answering_question_id.as_deref() == Some(q.id.as_str());
                            let is_approval = q.stage.as_deref() == Some("approval-pending");
                            let draft = state.question_drafts.entry(q.id.clone()).or_default();
                            if !q.options.is_empty() {
                                ui.add_space(5.0);
                                ui.horizontal_wrapped(|ui| {
                                    for opt in &q.options {
                                        if mini_chip_button(
                                            ui,
                                            &truncate_chars(opt, 18),
                                            draft == opt,
                                            tp.accent_secondary,
                                        )
                                        .clicked()
                                        {
                                            *draft = opt.clone();
                                            if is_approval && !busy {
                                                submit_answer = Some((q.id.clone(), opt.clone()));
                                            }
                                        }
                                    }
                                });
                            }

                            ui.add_space(5.0);
                            Frame::NONE
                                .fill(tp.bg_input)
                                .stroke(Stroke::new(1.0_f32, tp.border_glass))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(draft)
                                            .frame(false)
                                            .hint_text("输入你的拍板回复...")
                                            .desired_width(f32::INFINITY),
                                    );
                                });
                            ui.add_space(5.0);
                            let can_reply = !draft.trim().is_empty() && !busy;
                            if action_pill_button(
                                ui,
                                Some(IconKind::Check),
                                if busy { "提交中..." } else { "提交拍板" },
                                palette::NEON_CYAN,
                                can_reply,
                                elapsed,
                            )
                            .clicked()
                                && can_reply
                            {
                                submit_answer = Some((q.id.clone(), draft.trim().to_string()));
                            }
                        });
                    ui.add_space(6.0);
                }
                if let Some((qid, ans)) = submit_answer {
                    state.answering_question_id = Some(qid.clone());
                    api.answer_question(qid, ans);
                }
            }

            ui.add_space(12.0);

            // ── 3. 实时工具轨迹时间轴（最近 16 条）──────────────────────────
            render_section_title(
                ui,
                IconKind::PluginCube,
                "实时工具轨迹",
                tp.accent_primary,
                elapsed,
            );
            ui.add_space(6.0);
            if state.tool_trace.is_empty() {
                Frame::NONE
                    .fill(palette::with_alpha(tp.bg_card, 175))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 96)))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("尚未记录工具调用")
                                .size(11.5)
                                .color(tp.text_muted),
                        );
                    });
            } else {
                for tr in state.tool_trace.iter().rev() {
                    let dot_col = match tr.ok {
                        None => palette::AMBER,
                        Some(true) => palette::NEON_CYAN,
                        Some(false) => palette::SOFT_RED,
                    };
                    Frame::NONE
                        .fill(palette::with_alpha(tp.bg_card, 200))
                        .stroke(Stroke::new(1.0_f32, palette::with_alpha(tp.border_glass, 96)))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(9, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (dr, _) =
                                    ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.0, dot_col);
                                ui.label(
                                    RichText::new(truncate_chars(&tr.name, 20))
                                        .size(11.5)
                                        .monospace()
                                        .strong()
                                        .color(tp.text_primary),
                                );
                            });
                            if !tr.summary.is_empty() {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(tr.summary.as_str())
                                        .size(10.5)
                                        .color(tp.text_muted),
                                );
                            }
                        });
                    ui.add_space(4.0);
                }
            }
        });

    ui.allocate_rect(rect, Sense::hover());
}

// ═════════════════════════════════════════════════════════════════════════════
// Prompt 预览暗玻璃模态窗
// ═════════════════════════════════════════════════════════════════════════════

fn render_prompt_preview_modal(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut ChatPanelState,
    elapsed: f32,
) {
    let tp = active_palette();
    let screen = ctx.screen_rect();
    egui::Area::new(Id::new("chat_prompt_preview_overlay"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            // 深空暗幕遮罩
            let backdrop = ui.allocate_rect(screen, Sense::click());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                palette::with_alpha(tp.bg_deep, 0xB8),
            );

            let modal_w = (screen.width() * 0.72).clamp(480.0, 820.0);
            let modal_h = (screen.height() * 0.74).clamp(360.0, 620.0);
            let modal_rect = Rect::from_center_size(screen.center(), vec2(modal_w, modal_h));

            if backdrop.clicked() {
                if let Some(pos) = ctx.pointer_interact_pos() {
                    if !modal_rect.contains(pos) {
                        state.prompt_modal_open = false;
                    }
                }
            }

            paint_glass_panel(
                ui.painter(),
                modal_rect,
                16.0,
                tp.bg_glass_strong,
                tp.accent_primary,
                true,
            );

            let mut m_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(modal_rect.shrink(18.0))
                    .layout(Layout::top_down(Align::Min)),
            );

            // 头部
            m_ui.horizontal(|ui| {
                let (ic_r, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic_r.center(),
                    17.0,
                    IconKind::Layers,
                    tp.accent_primary,
                    elapsed,
                );
                ui.label(
                    RichText::new("系统提示词预览")
                        .size(16.0)
                        .strong()
                        .color(tp.text_primary),
                );
                if let Some(p) = &state.prompt_preview {
                    mini_tag(ui, &format!("{} 字符", p.chars), tp.accent_secondary);
                    if let Some(sid) = p.session_id.as_deref() {
                        mini_tag(ui, &short_id(sid), palette::AURORA_TEAL);
                    }
                }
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
                    {
                        state.prompt_modal_open = false;
                    }
                    if action_pill_button(
                        ui,
                        Some(IconKind::RefreshSync),
                        "刷新",
                        tp.accent_secondary,
                        false,
                        elapsed,
                    )
                    .clicked()
                    {
                        state.prompt_loading = true;
                        api.fetch_prompt_preview(state.selected_session_id.clone());
                    }
                    if let Some(p) = &state.prompt_preview {
                        let copied = elapsed < state.prompt_copied_until;
                        if action_pill_button(
                            ui,
                            Some(IconKind::Check),
                            if copied { "已复制" } else { "复制全文" },
                            palette::NEON_CYAN,
                            true,
                            elapsed,
                        )
                        .clicked()
                        {
                            ctx.copy_text(p.head.clone());
                            state.prompt_copied_until = elapsed + 2.0;
                        }
                    }
                });
            });

            m_ui.add_space(10.0);

            Frame::NONE
                .fill(tp.bg_input)
                .stroke(Stroke::new(1.0_f32, tp.border_glass))
                .corner_radius(CornerRadius::same(11))
                .inner_margin(Margin::same(12))
                .show(&mut m_ui, |ui| {
                    ScrollArea::vertical()
                        .id_salt("prompt_preview_body_scroll")
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            if state.prompt_loading {
                                ui.label(
                                    RichText::new("正在向 Core 拉取当前组装的系统提示词...")
                                        .size(13.0)
                                        .color(tp.accent_secondary),
                                );
                            } else if let Some(err) = &state.prompt_error {
                                ui.label(
                                    RichText::new(format!("获取失败: {err}"))
                                        .size(12.5)
                                        .color(palette::SOFT_RED),
                                );
                            } else if let Some(p) = &state.prompt_preview {
                                ui.label(
                                    RichText::new(p.head.as_str())
                                        .size(12.0)
                                        .monospace()
                                        .color(tp.text_primary),
                                );
                            } else {
                                ui.label(
                                    RichText::new("暂无系统提示词内容")
                                        .size(12.5)
                                        .color(tp.text_muted),
                                );
                            }
                        });
                });
        });
}

// ═════════════════════════════════════════════════════════════════════════════
// 内部数据转换与微型 UI 原语
// ═════════════════════════════════════════════════════════════════════════════

fn render_section_title(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    accent: Color32,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
        paint_icon(ui.painter(), r.center(), 14.0, icon, accent, elapsed);
        ui.label(
            RichText::new(title)
                .size(12.5)
                .strong()
                .color(tp.text_primary),
        );
    });
}

fn kv_row(ui: &mut Ui, key: &str, val: &str, val_col: Color32) {
    let tp = active_palette();
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(11.0).color(tp.text_muted));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(val).size(11.5).strong().color(val_col));
        });
    });
}

fn mini_tag(ui: &mut Ui, text: &str, color: Color32) {
    let tp = active_palette();
    let bg = palette::mix_color(tp.bg_card, color, 0.16, 215);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(0.8_f32, palette::with_alpha(color, 130)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(color));
        });
}

/// 支持 `ui.add_enabled(false, ...)` 灰置态的微型胶囊按钮组件
struct MiniChipWidget<'a> {
    label: &'a str,
    active: bool,
    accent: Color32,
}

impl egui::Widget for MiniChipWidget<'_> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        mini_chip_button(ui, self.label, self.active, self.accent)
    }
}

fn mini_chip_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let tp = active_palette();
    let enabled = ui.is_enabled();
    let font = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, tp.text_primary);
    let w = (galley.size().x + 16.0).ceil();
    let h = 22.0_f32;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), sense);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui.ctx().animate_bool_with_time(
        resp.id.with("mchip_hov"),
        enabled && resp.hovered(),
        0.14,
    );
    let act = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("mchip_act"), enabled && active, 0.16);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(10);
        if !enabled {
            p.rect_filled(rect, cr, palette::with_alpha(tp.bg_input, 150));
            p.rect_stroke(
                rect,
                cr,
                Stroke::new(0.9_f32, palette::with_alpha(tp.border_glass, 78)),
                StrokeKind::Inside,
            );
            p.galley(
                pos2(
                    rect.center().x - galley.size().x * 0.5,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                palette::with_alpha(tp.text_muted, 130),
            );
        } else {
            let active_base = palette::mix_color(tp.bg_elevated, tp.accent_primary, 0.12, 240);
            let hover_base = palette::mix_color(tp.bg_elevated, tp.accent_secondary, 0.08, 232);
            let fill = if act > 0.03 {
                palette::mix_color(active_base, accent, 0.22 * act + 0.05 * hov, 232)
            } else {
                palette::mix_color(tp.bg_card, hover_base, hov, (176.0 + 48.0 * hov) as u8)
            };
            let border = if act > 0.03 {
                palette::with_alpha(accent, (110.0 + 95.0 * act) as u8)
            } else {
                palette::mix_color(tp.border_glass, accent, 0.45 * hov, (118.0 + 55.0 * hov) as u8)
            };
            p.rect_filled(rect, cr, fill);
            p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
            let tc = palette::mix_color(
                tp.text_secondary,
                tp.text_primary,
                (act + hov * 0.75).clamp(0.0, 1.0),
                255,
            );
            p.galley(
                pos2(
                    rect.center().x - galley.size().x * 0.5,
                    rect.center().y - galley.size().y * 0.5,
                ),
                galley,
                tc,
            );
        }
    }
    resp
}

fn filter_and_sort_sessions<'a>(
    sessions: &'a [SessionMeta],
    filter: &str,
    sort: SessionSortMode,
) -> Vec<&'a SessionMeta> {
    let q = filter.trim().to_ascii_lowercase();
    let mut out: Vec<&SessionMeta> = sessions
        .iter()
        .filter(|s| {
            if sort == SessionSortMode::V4Only && s.id.starts_with("session-") {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            let title_hit = display_session_title(s)
                .map(|t| t.to_ascii_lowercase().contains(&q))
                .unwrap_or(false);
            title_hit || s.id.to_ascii_lowercase().contains(&q)
        })
        .collect();

    match sort {
        SessionSortMode::ByTime | SessionSortMode::V4Only => {
            out.sort_by(|a, b| {
                let ta = session_sort_ts(a);
                let tb = session_sort_ts(b);
                tb.partial_cmp(&ta).unwrap_or(std::cmp::Ordering::Equal)
            });
        }
        SessionSortMode::ByTitle => {
            out.sort_by(|a, b| {
                let ta = a.title.as_deref().unwrap_or(&a.id).to_ascii_lowercase();
                let tb = b.title.as_deref().unwrap_or(&b.id).to_ascii_lowercase();
                ta.cmp(&tb)
            });
        }
    }
    out
}

fn session_sort_ts(s: &SessionMeta) -> f64 {
    if let Some(m) = s.mtime {
        return m;
    }
    if let Some(v) = &s.created_at {
        if let Some(n) = v.as_f64() {
            return n;
        }
    }
    0.0
}

fn session_sync_sig(meta: &SessionMeta) -> (u64, u64) {
    let bytes = meta.bytes.unwrap_or(0);
    let mtime_ms = meta
        .mtime
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.round() as u64)
        .unwrap_or(0);
    (bytes, mtime_ms)
}

fn display_session_title(meta: &SessionMeta) -> Option<String> {
    if let Some(title) = meta
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(title.to_string());
    }
    match meta.role.as_deref().map(str::trim) {
        Some("companion_worker") => return Some("桌宠后台委派（满血会话）".to_string()),
        Some("companion_foreground") => return Some("桌宠陪伴会话".to_string()),
        _ => {}
    }
    if let Some(persona) = meta
        .persona
        .as_ref()
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("standard") && !s.eq_ignore_ascii_case("default"))
    {
        return Some(persona.to_string());
    }
    None
}

fn format_session_time(meta: &SessionMeta) -> String {
    if let Some(v) = &meta.created_at {
        if let Some(s) = v.as_str() {
            if s.len() >= 16 {
                return s[5..16].replace('T', " ");
            }
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    if let Some(ms) = meta.mtime {
        if ms > 1_000_000_000.0 {
            let secs = if ms > 10_000_000_000.0 {
                (ms / 1000.0) as u64
            } else {
                ms as u64
            };
            let mins = (secs / 60) % 60;
            let hrs = (secs / 3600) % 24;
            return format!("UTC {hrs:02}:{mins:02}");
        }
    }
    "刚刚".to_string()
}

fn format_bytes_brief(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn short_id(id: &str) -> String {
    let chars: Vec<char> = id.chars().collect();
    if chars.len() <= 14 {
        id.to_string()
    } else {
        let head: String = chars[..10].iter().collect();
        format!("{head}...")
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let clean = s.replace('\r', "");
    let mut out = String::new();
    for (i, ch) in clean.chars().enumerate() {
        if i >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn summarize_json(v: &Value, max_chars: usize) -> String {
    if v.is_null() {
        return String::new();
    }
    let raw = match v {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
    };
    truncate_chars(&raw, max_chars)
}

fn build_entries_from_frames(frames: &[SessionFrame]) -> (Vec<ChatEntry>, Vec<ToolTraceEntry>) {
    let mut entries = Vec::new();
    let mut traces = Vec::new();

    for f in frames {
        let ft = f.frame_type.as_str();
        let ts = f
            .t
            .as_str()
            .map(|s| {
                if s.len() >= 19 {
                    s[11..19].to_string()
                } else {
                    s.to_string()
                }
            });

        match ft {
            "user" => {
                let txt = f.content_text();
                let hist_images: Vec<UserImage> = f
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
                // 同时保留纯文本、图文与纯图片历史用户帧
                if !txt.trim().is_empty() || !hist_images.is_empty() {
                    entries.push(ChatEntry::User {
                        text: txt,
                        time: ts,
                        is_steer: f.steer.unwrap_or(false),
                        images: hist_images,
                    });
                }
            }
            "assistant" => {
                let txt = f.content_text();
                let reasoning = f.reasoning.clone().unwrap_or_default();
                if !txt.trim().is_empty() || !reasoning.trim().is_empty() {
                    entries.push(ChatEntry::Assistant {
                        text: txt,
                        reasoning,
                        reasoning_open: false,
                        streaming: false,
                        time: ts,
                    });
                }
            }
            "tool_call" | "tool" => {
                let name = f
                    .name
                    .clone()
                    .unwrap_or_else(|| "tool".to_string());
                let args_summary = f
                    .args
                    .as_ref()
                    .map(|v| summarize_json(v, 260))
                    .unwrap_or_default();
                entries.push(ChatEntry::ToolCall {
                    call_id: f.call_id.clone(),
                    name: name.clone(),
                    args_summary: args_summary.clone(),
                    result_summary: None,
                    ok: None,
                    parallel: false,
                    expanded: false,
                });
                traces.push(ToolTraceEntry {
                    call_id: f.call_id.clone(),
                    name,
                    summary: truncate_chars(&args_summary, 72),
                    ok: None,
                    parallel: false,
                });
            }
            "tool_result" => {
                let name = f.name.clone().unwrap_or_else(|| "tool".to_string());
                let res_txt = truncate_chars(&f.content_text(), 900);
                let mut matched = false;
                for item in entries.iter_mut().rev() {
                    if let ChatEntry::ToolCall {
                        call_id,
                        name: tname,
                        result_summary,
                        ok,
                        ..
                    } = item
                    {
                        let id_ok = f.call_id.is_some() && *call_id == f.call_id;
                        let name_ok = f.call_id.is_none() && *tname == name && ok.is_none();
                        if id_ok || name_ok {
                            *result_summary = Some(res_txt.clone());
                            *ok = Some(true);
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
                        result_summary: Some(res_txt.clone()),
                        ok: Some(true),
                        parallel: false,
                        expanded: false,
                    });
                }
                for tr in traces.iter_mut().rev() {
                    let id_ok = f.call_id.is_some() && tr.call_id == f.call_id;
                    let name_ok = tr.name == name && tr.ok.is_none();
                    if id_ok || name_ok {
                        tr.ok = Some(true);
                        if !res_txt.is_empty() {
                            tr.summary = truncate_chars(&res_txt, 72);
                        }
                        break;
                    }
                }
            }
            "summary" | "compact" => {
                let txt = f.content_text();
                entries.push(ChatEntry::SystemNotice {
                    kind: NoticeKind::Info,
                    title: "换气检查点摘要".to_string(),
                    detail: truncate_chars(&txt, 260),
                });
            }
            "event" => {
                let ev_kind = f
                    .event_type
                    .as_deref()
                    .or(f.kind.as_deref())
                    .map(str::trim)
                    .unwrap_or("");
                if ev_kind == "delegated_task_opened" {
                    entries.push(ChatEntry::SystemNotice {
                        kind: NoticeKind::Info,
                        title: "已派发后台满血任务".to_string(),
                        detail: "该轮请求已交由桌宠后台委派会话异步执行，完整步骤与结果可在「桌宠后台委派（满血会话）」查看。".to_string(),
                    });
                } else if ev_kind == "delegated_task_closed" {
                    let detail = f
                        .projected_note
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| truncate_chars(s, 260))
                        .unwrap_or_else(|| "后台委派任务已结案并同步回灌至陪伴会话。".to_string());
                    entries.push(ChatEntry::SystemNotice {
                        kind: NoticeKind::Success,
                        title: "后台委派任务已结案".to_string(),
                        detail,
                    });
                } else if ev_kind == "companion_bus_note" {
                    let detail = f
                        .projected_note
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(|s| truncate_chars(s, 180))
                        .unwrap_or_else(|| "外部模块已向桌宠推送一条动态。".to_string());
                    entries.push(ChatEntry::SystemNotice {
                        kind: NoticeKind::Info,
                        title: "外部推送简记".to_string(),
                        detail,
                    });
                } else if ev_kind.contains("huanqi")
                    || ev_kind.contains("compact")
                    || ev_kind.contains("steer")
                {
                    entries.push(ChatEntry::SystemNotice {
                        kind: NoticeKind::Info,
                        title: format!("会话事件: {ev_kind}"),
                        detail: truncate_chars(&f.content_text(), 220),
                    });
                }
            }
            _ => {}
        }
    }

    if traces.len() > 16 {
        let drop_n = traces.len() - 16;
        traces.drain(0..drop_n);
    }
    (entries, traces)
}

// ═════════════════════════════════════════════════════════════════════════════
// v2.0.0 正式版 Harness 可视化：模型分组弹出选择器 / 99% 前缀缓存 / 星枢 6 槽位 / 子任务树
// ═════════════════════════════════════════════════════════════════════════════

fn reasoning_effort_label(code: &str) -> &'static str {
    match code.trim().to_ascii_lowercase().as_str() {
        "off" => "关闭",
        "low" => "轻",
        "medium" => "均",
        "high" => "深",
        "max" | "xhigh" => "极",
        _ => "均",
    }
}

fn cache_ratio_color(ratio: f64) -> Color32 {
    if ratio >= 0.85 {
        palette::NEON_CYAN
    } else if ratio >= 0.50 {
        palette::AMBER
    } else {
        palette::SOFT_RED
    }
}

fn format_compact_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 10_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else if tokens >= 1_000 {
        format!("{:.2}k", tokens as f64 / 1_000.0)
    } else {
        format!("{tokens}")
    }
}

/// 暗玻璃按供应商分组的模型下拉选择浮层（零白框、显示已配置/深度思考/缓存能力标签）
fn render_model_picker_popup(
    ctx: &egui::Context,
    api: &ApiHub,
    state: &mut ChatPanelState,
    anchor_rect: Rect,
    elapsed: f32,
) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        state.model_picker_open = false;
        return;
    }

    let screen = ctx.screen_rect();
    let pop_w = 340.0_f32.min((screen.width() - 32.0).max(240.0));
    let pop_h = 340.0_f32.min((screen.height() - 120.0).max(200.0));
    let left_x = anchor_rect
        .left()
        .clamp(screen.left() + 12.0, (screen.right() - pop_w - 12.0).max(screen.left() + 12.0));
    let top_y = (anchor_rect.top() - pop_h - 8.0)
        .clamp(screen.top() + 62.0, (screen.bottom() - pop_h - 36.0).max(screen.top() + 62.0));
    let pop_rect = Rect::from_min_size(pos2(left_x, top_y), vec2(pop_w, pop_h));

    // 点击浮层及锚点外部自动收起
    if ctx.input(|i| i.pointer.any_click()) {
        if let Some(pos) = ctx.pointer_interact_pos() {
            if !pop_rect.contains(pos) && !anchor_rect.contains(pos) {
                state.model_picker_open = false;
                return;
            }
        }
    }

    let mut picked: Option<(String, String, bool)> = None;
    let mut open_settings_target: Option<(String, String, String)> = None;
    let mut close_clicked = false;
    let mut refresh_clicked = false;

    egui::Area::new(Id::new("chat_model_picker_popup"))
        .order(Order::Foreground)
        .fixed_pos(pop_rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_min_size(pop_rect.size());
            ui.set_max_size(pop_rect.size());

            let tp = active_palette();
            paint_glass_panel(
                ui.painter(),
                pop_rect,
                14.0,
                tp.bg_glass_strong,
                tp.accent_secondary,
                true,
            );

            Frame::NONE
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_size(pop_rect.size() - vec2(24.0, 24.0));
                    ui.set_max_size(pop_rect.size() - vec2(24.0, 24.0));

                    ui.horizontal(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ic_r.center(),
                            14.0,
                            IconKind::Layers,
                            palette::NEON_CYAN,
                            elapsed,
                        );
                        ui.label(
                            RichText::new("选择模型")
                                .size(13.0)
                                .strong()
                                .color(tp.text_primary),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if mini_chip_button(ui, "关闭", false, tp.text_secondary).clicked()
                            {
                                close_clicked = true;
                            }
                            if mini_chip_button(ui, "刷新", state.models_loading, tp.accent_secondary)
                                .clicked()
                            {
                                refresh_clicked = true;
                            }
                        });
                    });

                    ui.add_space(6.0);

                    ScrollArea::vertical()
                        .id_salt("chat_model_picker_scroll")
                        .max_height((pop_h - 62.0).max(120.0))
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            if state.models_loading && state.selectable_models.is_none() {
                                ui.label(
                                    RichText::new("正在拉取可用模型目录...")
                                        .size(11.5)
                                        .color(tp.accent_secondary),
                                );
                                return;
                            }
                            if let Some(err) = &state.models_error {
                                ui.label(
                                    RichText::new(truncate_chars(err, 90))
                                        .size(11.0)
                                        .color(palette::SOFT_RED),
                                );
                                ui.add_space(4.0);
                            }
                            let Some(catalog) = &state.selectable_models else {
                                ui.label(
                                    RichText::new("暂未获取到模型目录，请确认 Core 已在线。")
                                        .size(11.5)
                                        .color(tp.text_muted),
                                );
                                return;
                            };

                            if catalog.providers.is_empty() {
                                ui.label(
                                    RichText::new("当前暂无可用供应商模型")
                                        .size(11.5)
                                        .color(tp.text_muted),
                                );
                                return;
                            }

                            for group in &catalog.providers {
                                let grp_name = if group.name.is_empty() {
                                    group.id.as_str()
                                } else {
                                    group.name.as_str()
                                };
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(grp_name)
                                            .size(11.5)
                                            .strong()
                                            .color(tp.accent_secondary),
                                    );
                                    if group.configured {
                                        mini_tag(ui, "已配置", palette::NEON_CYAN);
                                    } else {
                                        mini_tag(ui, "未配置", tp.text_muted);
                                    }
                                });
                                ui.add_space(3.0);

                                for item in &group.models {
                                    let is_configured = item.configured;
                                    let is_cur = is_configured
                                        && state.selected_model.as_deref()
                                            == Some(item.model.as_str())
                                        && (state.selected_provider.is_none()
                                            || state.selected_provider.as_deref()
                                                == Some(item.provider.as_str()));
                                    let row_w = ui.available_width().max(200.0);
                                    let (row_rect, row_resp) =
                                        ui.allocate_exact_size(vec2(row_w, 34.0), Sense::click());
                                    if row_resp.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if ui.is_rect_visible(row_rect) {
                                        let p = ui.painter();
                                        let cr = CornerRadius::same(8);
                                        let bg = if is_cur {
                                            palette::mix_color(tp.bg_elevated, palette::NEON_CYAN, 0.18, 232)
                                        } else if !is_configured {
                                            if row_resp.hovered() {
                                                palette::mix_color(tp.bg_card, palette::AMBER, 0.10, 214)
                                            } else {
                                                palette::with_alpha(tp.bg_input, 138)
                                            }
                                        } else if row_resp.hovered() {
                                            palette::mix_color(tp.bg_card, tp.accent_secondary, 0.12, 224)
                                        } else {
                                            palette::with_alpha(tp.bg_input, 175)
                                        };
                                        let bd = if is_cur {
                                            palette::with_alpha(palette::NEON_CYAN, 175)
                                        } else if !is_configured {
                                            if row_resp.hovered() {
                                                palette::with_alpha(palette::AMBER, 132)
                                            } else {
                                                palette::with_alpha(tp.border_glass, 68)
                                            }
                                        } else if row_resp.hovered() {
                                            palette::with_alpha(tp.accent_secondary, 130)
                                        } else {
                                            palette::with_alpha(tp.border_glass, 90)
                                        };
                                        p.rect_filled(row_rect, cr, bg);
                                        p.rect_stroke(
                                            row_rect,
                                            cr,
                                            Stroke::new(1.0_f32, bd),
                                            StrokeKind::Inside,
                                        );

                                        let disp = if item.name.is_empty() {
                                            item.model.as_str()
                                        } else {
                                            item.name.as_str()
                                        };
                                        let name_col = if is_cur {
                                            tp.text_primary
                                        } else if is_configured {
                                            tp.text_secondary
                                        } else {
                                            palette::with_alpha(tp.text_muted, 210)
                                        };
                                        p.text(
                                            pos2(row_rect.left() + 9.0, row_rect.center().y - 5.5),
                                            Align2::LEFT_CENTER,
                                            truncate_chars(disp, if is_configured { 24 } else { 19 }),
                                            FontId::proportional(11.8),
                                            name_col,
                                        );
                                        let caps = format!(
                                            "{}{}{}",
                                            if item.supports_reasoning { "思考 " } else { "" },
                                            if item.supports_cache { "缓存 " } else { "" },
                                            if item.context_window > 0 {
                                                format!("{} ctx", format_compact_tokens(item.context_window))
                                            } else {
                                                item.protocol.clone()
                                            }
                                        );
                                        p.text(
                                            pos2(row_rect.left() + 9.0, row_rect.center().y + 7.0),
                                            Align2::LEFT_CENTER,
                                            caps.trim(),
                                            FontId::monospace(9.5),
                                            tp.text_muted,
                                        );

                                        if is_cur {
                                            paint_icon(
                                                p,
                                                pos2(row_rect.right() - 14.0, row_rect.center().y),
                                                12.0,
                                                IconKind::Check,
                                                palette::NEON_CYAN,
                                                elapsed,
                                            );
                                        } else if !is_configured {
                                            let hint_col = if row_resp.hovered() {
                                                palette::AMBER
                                            } else {
                                                palette::with_alpha(tp.text_muted, 195)
                                            };
                                            p.text(
                                                pos2(row_rect.right() - 22.0, row_rect.center().y),
                                                Align2::RIGHT_CENTER,
                                                "去配置",
                                                FontId::proportional(10.5),
                                                hint_col,
                                            );
                                            paint_icon(
                                                p,
                                                pos2(row_rect.right() - 12.0, row_rect.center().y),
                                                10.0,
                                                IconKind::ChevronRight,
                                                hint_col,
                                                elapsed,
                                            );
                                        }
                                    }
                                    let row_resp = if !is_configured {
                                        row_resp.on_hover_text(
                                            "该供应商尚未配置凭据，点击直达设置页完成配置（不触发切换请求）",
                                        )
                                    } else {
                                        row_resp
                                    };
                                    if row_resp.clicked() {
                                        if is_configured {
                                            picked = Some((
                                                item.provider.clone(),
                                                item.model.clone(),
                                                item.supports_reasoning,
                                            ));
                                        } else {
                                            let pid = if item.provider.is_empty() {
                                                group.id.clone()
                                            } else {
                                                item.provider.clone()
                                            };
                                            open_settings_target = Some((
                                                pid,
                                                grp_name.to_string(),
                                                item.model.clone(),
                                            ));
                                        }
                                    }
                                    ui.add_space(3.0);
                                }
                                ui.add_space(5.0);
                            }
                        });
                });
        });

    if close_clicked {
        state.model_picker_open = false;
    }
    if refresh_clicked {
        state.models_loading = true;
        api.fetch_models();
    }
    if let Some((provider_id, provider_name, model_name)) = open_settings_target {
        state.model_picker_open = false;
        let prov_disp = if provider_name.is_empty() {
            provider_id.as_str()
        } else {
            provider_name.as_str()
        };
        let hint_msg = format!(
            "模型 {model_name} 所属供应商「{prov_disp}」尚未配置凭据，已为你跳转设置页"
        );
        state.pending_open_settings = Some((
            if provider_id.is_empty() {
                None
            } else {
                Some(provider_id)
            },
            hint_msg,
        ));
    } else if let Some((provider, model, supports_reasoning)) = picked {
        state.select_configured_model(provider, model, supports_reasoning);
        state.model_picker_open = false;
        state.commit_session_model_change(api);
    }
}

/// DSH 级 99% 前缀缓存仪表盘（环形命中率仪表 + 锁态徽章 + cacheRead/Write/Miss + breakReason 警示）
fn render_cache_telemetry_card(
    ui: &mut Ui,
    cache: Option<&CacheTelemetrySnapshot>,
    elapsed: f32,
) {
    let tp = active_palette();
    let accent = cache
        .map(|c| cache_ratio_color(c.effective_cache_ratio()))
        .unwrap_or(tp.accent_secondary);

    render_section_title(ui, IconKind::Lock, "99% 前缀缓存", accent, elapsed);
    ui.add_space(6.0);

    Frame::NONE
        .fill(palette::mix_color(tp.bg_card, accent, 0.05, 215))
        .stroke(Stroke::new(1.0_f32, palette::mix_color(tp.border_glass, accent, 0.32, 145)))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            let Some(snap) = cache else {
                ui.horizontal(|ui| {
                    let (ring_r, _) = ui.allocate_exact_size(vec2(58.0, 58.0), Sense::hover());
                    paint_metric_ring(
                        ui.painter(),
                        ring_r.center(),
                        24.0,
                        0.0,
                        tp.text_muted,
                        4.0,
                        "命中率",
                        "--",
                    );
                    ui.vertical(|ui| {
                        mini_tag(ui, "尚未采样", tp.text_muted);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("首轮对话后自动启用前缀缓存命中与锁态采样。")
                                .size(10.5)
                                .color(tp.text_muted),
                        );
                    });
                });
                return;
            };

            let ratio = snap.effective_cache_ratio().clamp(0.0, 1.0);
            let ring_col = cache_ratio_color(ratio);
            let pct_txt = format!("{:.0}%", ratio * 100.0);

            ui.horizontal(|ui| {
                let (ring_r, _) = ui.allocate_exact_size(vec2(62.0, 62.0), Sense::hover());
                paint_metric_ring(
                    ui.painter(),
                    ring_r.center(),
                    26.0,
                    ratio as f32,
                    ring_col,
                    4.5,
                    "命中率",
                    &pct_txt,
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    if snap.prefix_stable {
                        mini_tag(ui, "前缀已锁定", palette::NEON_CYAN);
                    } else {
                        mini_tag(ui, "前缀已重建", palette::AMBER);
                    }
                    if let Some(mode) = snap.prefix_cache_mode.as_deref() {
                        ui.label(
                            RichText::new(truncate_chars(mode, 18))
                                .size(10.0)
                                .monospace()
                                .color(tp.text_muted),
                        );
                    }
                    let match_pct = (snap.prefix_match_ratio.clamp(0.0, 1.0) * 100.0).round() as u32;
                    ui.label(
                        RichText::new(format!("前缀匹配 {match_pct}%"))
                            .size(10.5)
                            .color(tp.text_secondary),
                    );
                });
            });

            ui.add_space(6.0);
            kv_row(
                ui,
                "Cache Read",
                &format!("{} tok", format_compact_tokens(snap.cache_read_tokens)),
                palette::NEON_CYAN,
            );
            kv_row(
                ui,
                "Cache Write",
                &format!("{} tok", format_compact_tokens(snap.cache_write_tokens)),
                palette::ICE_BLUE,
            );
            let miss_str = snap
                .cache_miss_tokens
                .map(|m| format!("{} tok", format_compact_tokens(m)))
                .unwrap_or_else(|| "--".to_string());
            kv_row(ui, "Cache Miss", &miss_str, palette::AMBER);

            if let Some(reason) = snap.break_reason.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.add_space(6.0);
                Frame::NONE
                    .fill(palette::mix_color(tp.bg_input, palette::SOFT_RED, 0.16, 224))
                    .stroke(Stroke::new(1.0_f32, palette::with_alpha(palette::SOFT_RED, 145)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            let (ir, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                            paint_icon(
                                ui.painter(),
                                ir.center(),
                                11.5,
                                IconKind::Warn,
                                palette::SOFT_RED,
                                elapsed,
                            );
                            ui.label(
                                RichText::new(format!("断裂原因: {}", truncate_chars(reason, 42)))
                                    .size(10.5)
                                    .color(palette::SOFT_RED),
                            );
                        });
                    });
            }
        });
}

/// 星枢 6 槽位实时水平堆叠能量条（人格 / 手册 / 索引 / 历史 / 材料 / 输入）
fn render_six_slots_card(ui: &mut Ui, slots: Option<&SixSlotBreakdown>, elapsed: f32) {
    let tp = active_palette();
    render_section_title(ui, IconKind::Layers, "星枢 6 槽位", palette::AURORA_TEAL, elapsed);
    ui.add_space(6.0);

    Frame::NONE
        .fill(palette::with_alpha(tp.bg_card, 210))
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            let Some(sb) = slots.filter(|s| s.total_tokens() > 0) else {
                ui.horizontal(|ui| {
                    mini_tag(ui, "尚未采样", tp.text_muted);
                    ui.label(
                        RichText::new("首轮对话后自动启用")
                            .size(10.5)
                            .color(tp.text_muted),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("发送首轮对话后实时展示人格、手册、索引、历史、材料与输入六槽位分布。")
                        .size(10.2)
                        .color(tp.text_muted),
                );
                return;
            };

            let total = sb.total_tokens();
            let items: [(&str, u64, Color32); 6] = [
                ("人格", sb.persona, palette::NEON_CYAN),
                ("手册", sb.manual, palette::ICE_BLUE),
                ("索引", sb.index, palette::VIOLET),
                ("历史", sb.history, palette::AURORA_TEAL),
                ("材料", sb.material, palette::AMBER),
                ("输入", sb.input, palette::ROSE_GOLD),
            ];

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("上下文总计")
                        .size(10.5)
                        .color(tp.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} tok", format_compact_tokens(total)))
                            .size(11.0)
                            .strong()
                            .color(tp.text_primary),
                    );
                });
            });

            ui.add_space(5.0);

            // 水平堆叠能量条
            let bar_w = ui.available_width().max(120.0);
            let bar_h = 11.0_f32;
            let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, bar_h), Sense::hover());
            if ui.is_rect_visible(bar_rect) {
                let p = ui.painter();
                p.rect_filled(bar_rect, CornerRadius::same(5), tp.bg_input);
                if total > 0 {
                    let mut cursor_x = bar_rect.left();
                    for (idx, (_, tok, col)) in items.iter().enumerate() {
                        if *tok == 0 {
                            continue;
                        }
                        let frac = (*tok as f32 / total as f32).clamp(0.0, 1.0);
                        let seg_w = if idx == 5 {
                            (bar_rect.right() - cursor_x).max(0.0)
                        } else {
                            (bar_w * frac).max(3.0).min((bar_rect.right() - cursor_x).max(0.0))
                        };
                        if seg_w > 0.5 {
                            let seg_r = Rect::from_min_size(
                                pos2(cursor_x, bar_rect.top()),
                                vec2(seg_w, bar_h),
                            );
                            p.rect_filled(seg_r, CornerRadius::same(3), *col);
                            cursor_x += seg_w;
                        }
                    }
                }
                p.rect_stroke(
                    bar_rect,
                    CornerRadius::same(5),
                    Stroke::new(0.8_f32, tp.border_glass),
                    StrokeKind::Inside,
                );
            }

            ui.add_space(7.0);

            // 2 列紧凑图例（色点 + 名称 + token 数与占比）
            for row in items.chunks(2) {
                ui.columns(2, |cols| {
                    for (col_idx, (name, tok, color)) in row.iter().enumerate() {
                        if let Some(col_ui) = cols.get_mut(col_idx) {
                            col_ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let (dr, _) =
                                    ui.allocate_exact_size(vec2(8.0, 10.0), Sense::hover());
                                ui.painter().circle_filled(dr.center(), 3.0, *color);
                                let pct = if total > 0 {
                                    (*tok as f64 * 100.0 / total as f64).round() as u32
                                } else {
                                    0
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "{name} {} ({pct}%)",
                                        format_compact_tokens(*tok)
                                    ))
                                    .size(9.8)
                                    .color(tp.text_secondary),
                                );
                            });
                        }
                    }
                });
            }
        });
}

/// 多代理活跃子任务树（支持深度缩进、状态色点、步数与耗时）
fn render_subtask_tree_card(
    ui: &mut Ui,
    engine: Option<&SessionEngineSnapshot>,
    elapsed: f32,
) {
    let tp = active_palette();
    ui.horizontal(|ui| {
        render_section_title(ui, IconKind::FederationMesh, "活跃子任务树", palette::ICE_BLUE, elapsed);
        if let Some(cnt) = engine.and_then(|e| e.subtask_counts.as_ref()) {
            if cnt.total > 0 {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let col = if cnt.running > 0 {
                        palette::AMBER
                    } else if cnt.failed > 0 {
                        palette::SOFT_RED
                    } else {
                        palette::NEON_CYAN
                    };
                    mini_tag(ui, &format!("{}/{}", cnt.running, cnt.total), col);
                });
            }
        }
    });
    ui.add_space(6.0);

    let subtasks = engine.map(|e| e.subtasks.as_slice()).unwrap_or(&[]);
    Frame::NONE
        .fill(palette::with_alpha(tp.bg_card, 195))
        .stroke(Stroke::new(1.0_f32, tp.border_glass))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            if subtasks.is_empty() {
                ui.label(
                    RichText::new("暂无活跃子任务")
                        .size(11.0)
                        .color(tp.text_muted),
                );
                return;
            }
            for node in subtasks {
                render_subtask_node_recursive(ui, node, 0, elapsed);
            }
        });
}

fn render_subtask_node_recursive(
    ui: &mut Ui,
    node: &HarnessSubtaskItem,
    level: usize,
    elapsed: f32,
) {
    let tp = active_palette();
    let indent = ((level.max(node.depth as usize)) as f32 * 12.0).min(48.0);
    let st_low = node.status.trim().to_ascii_lowercase();
    let (dot_col, st_lbl, pulsing) = match st_low.as_str() {
        "running" | "active" => (palette::AMBER, "运行中", true),
        "done" | "completed" | "ok" => (palette::NEON_CYAN, "完成", false),
        "failed" | "error" | "aborted" => (palette::SOFT_RED, "失败", false),
        _ => (tp.text_muted, "排队", false),
    };

    ui.horizontal(|ui| {
        if indent > 0.0 {
            ui.add_space(indent);
        }
        let (dr, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
        if pulsing {
            let p = 0.5 + 0.5 * (elapsed * 4.0).sin();
            ui.painter()
                .circle_filled(dr.center(), 4.2 + p * 1.8, palette::with_alpha(dot_col, 70));
        }
        ui.painter().circle_filled(dr.center(), 2.8, dot_col);

        let lbl = if node.label.trim().is_empty() {
            short_id(&node.id)
        } else {
            truncate_chars(&node.label, 18)
        };
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(lbl).size(11.0).strong().color(tp.text_primary));
            let dur_txt = node
                .duration_ms
                .map(|ms| format!(" · {ms}ms"))
                .unwrap_or_default();
            ui.label(
                RichText::new(format!("{st_lbl} · {} 步{dur_txt}", node.steps))
                    .size(9.8)
                    .color(dot_col),
            );
            if let Some(err) = node.error.as_deref().filter(|s| !s.trim().is_empty()) {
                ui.label(
                    RichText::new(truncate_chars(err, 36))
                        .size(9.5)
                        .color(palette::SOFT_RED),
                );
            }
        });
    });
    ui.add_space(4.0);

    for child in &node.children {
        render_subtask_node_recursive(ui, child, level + 1, elapsed);
    }
}

#[cfg(test)]
mod chat_p0_tests {
    use super::*;
    use crate::models::{SelectableModelItem, SelectableProviderGroup};
    use crate::theme::{apply_theme_for, set_active_theme, ThemeId};

    #[test]
    fn test_zero_cache_and_six_slots_treated_as_unsampled() {
        let mut st = ChatPanelState::default();
        let empty_snap = CacheTelemetrySnapshot {
            prefix_stable: true,
            cache_hit_ratio: None,
            cache_read_tokens: 0,
            prefix_match_tokens: 0,
            six_slot_breakdown: Some(SixSlotBreakdown::default()),
            ..Default::default()
        };
        st.last_cache_telemetry = Some(empty_snap);

        assert!(st.active_cache_snapshot().is_some());
        assert!(
            st.sampled_cache_snapshot().is_none(),
            "all-zero snapshot with no ratio must be treated as unsampled"
        );
        assert!(
            st.sampled_six_slots().is_none(),
            "all-zero six-slot breakdown must not display fake 0 tok"
        );

        // 出现真实读数后应立即可用
        let real_snap = CacheTelemetrySnapshot {
            prefix_stable: true,
            cache_hit_ratio: Some(0.96),
            cache_read_tokens: 4200,
            prefix_match_tokens: 4200,
            six_slot_breakdown: Some(SixSlotBreakdown {
                persona: 600,
                manual: 800,
                index: 400,
                history: 1800,
                material: 400,
                input: 200,
            }),
            ..Default::default()
        };
        st.last_cache_telemetry = Some(real_snap);
        assert!(st.sampled_cache_snapshot().is_some());
        assert_eq!(st.sampled_six_slots().unwrap().total_tokens(), 4200);
    }

    #[test]
    fn test_reasoning_support_lookup_and_narrow_1024px_dual_theme_render() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.selected_provider = Some("deepseek-exclusive".to_string());
        st.selected_model = Some("deepseek-chat".to_string());
        st.model_picker_open = true;
        st.last_cache_telemetry = Some(CacheTelemetrySnapshot {
            prefix_stable: true,
            six_slot_breakdown: Some(SixSlotBreakdown::default()),
            ..Default::default()
        });
        st.selectable_models = Some(SelectableModelsResponse {
            ok: true,
            providers: vec![
                SelectableProviderGroup {
                    id: "deepseek-exclusive".to_string(),
                    name: "DeepSeek".to_string(),
                    configured: true,
                    models: vec![
                        SelectableModelItem {
                            provider: "deepseek-exclusive".to_string(),
                            model: "deepseek-chat".to_string(),
                            name: "DeepSeek Chat".to_string(),
                            configured: true,
                            supports_reasoning: false,
                            ..Default::default()
                        },
                        SelectableModelItem {
                            provider: "deepseek-exclusive".to_string(),
                            model: "deepseek-reasoner".to_string(),
                            name: "DeepSeek Reasoner".to_string(),
                            configured: true,
                            supports_reasoning: true,
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                SelectableProviderGroup {
                    id: "openai".to_string(),
                    name: "OpenAI".to_string(),
                    configured: false,
                    models: vec![SelectableModelItem {
                        provider: "openai".to_string(),
                        model: "gpt-4o".to_string(),
                        name: "GPT-4o".to_string(),
                        configured: false,
                        supports_reasoning: false,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        });

        assert_eq!(st.current_model_supports_reasoning(), Some(false));
        st.selected_model = Some("deepseek-reasoner".to_string());
        assert_eq!(st.current_model_supports_reasoning(), Some(true));
        st.selected_model = Some("deepseek-chat".to_string());

        // 1024px 窄窗 + 双世界主题下无头渲染验证（含展开的模型选择器与未采样兜底卡）
        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 700.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel(ui, &api, &mut st, None, None, 1.0);
                });
            });
            assert!(!out.shapes.is_empty());
        }
        set_active_theme(ThemeId::YanqingObsidian);
    }

    #[test]
    fn test_b3_switching_to_non_reasoning_model_clears_effort_and_toast() {
        let mut st = ChatPanelState::default();
        st.selected_session_id = Some("sess-1".to_string());
        st.selected_provider = Some("deepseek-exclusive".to_string());
        st.selected_model = Some("deepseek-reasoner".to_string());
        st.reasoning_effort = "high".to_string();
        st.selectable_models = Some(SelectableModelsResponse {
            ok: true,
            providers: vec![SelectableProviderGroup {
                id: "deepseek-exclusive".to_string(),
                name: "DeepSeek".to_string(),
                configured: true,
                models: vec![
                    SelectableModelItem {
                        provider: "deepseek-exclusive".to_string(),
                        model: "deepseek-reasoner".to_string(),
                        configured: true,
                        supports_reasoning: true,
                        ..Default::default()
                    },
                    SelectableModelItem {
                        provider: "deepseek-exclusive".to_string(),
                        model: "deepseek-chat".to_string(),
                        configured: true,
                        supports_reasoning: false,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        });
        assert_eq!(st.effective_reasoning_effort(), "high");

        // 从 high 切到不支持思考的 deepseek-chat，reasoning_effort 必须立刻归 "off"
        st.select_configured_model(
            "deepseek-exclusive".to_string(),
            "deepseek-chat".to_string(),
            false,
        );
        assert_eq!(st.reasoning_effort, "off");
        assert_eq!(st.effective_reasoning_effort(), "off");

        // 即使外部回包（SessionModelSet）仍携带残留 "high"，也必须强制归 "off" 并展示清晰文案
        let resp = crate::models::SetSessionModelResponse {
            ok: true,
            model_config: Some(crate::models::SessionModelConfig {
                provider: "deepseek-exclusive".to_string(),
                model: "deepseek-chat".to_string(),
                reasoning_effort: "high".to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let (toast_msg, ok) = st
            .apply_ext_event(&ApiExtEvent::SessionModelSet {
                session_id: "sess-1".to_string(),
                result: Ok(resp),
            })
            .expect("should emit switch toast");
        assert!(ok);
        assert_eq!(st.reasoning_effort, "off");
        assert!(
            toast_msg.contains("思考强度 [不支持 · 已关闭]"),
            "unexpected toast: {toast_msg}"
        );
    }

    #[test]
    fn test_companion_emotion_detection_and_pip_render() {
        assert_eq!(
            detect_reply_emotion_motion("太棒了，所有单元测试全部通过！"),
            Some(("happy_cheer", Live2DAction::Happy))
        );
        assert_eq!(
            detect_reply_emotion_motion("让我们逐步分析这个架构的根本原因"),
            Some(("think_chin", Live2DAction::Think))
        );
        assert_eq!(
            detect_reply_emotion_motion("谢谢你一直陪伴，真让人有点害羞"),
            Some(("shy_fidget", Live2DAction::Happy))
        );
        assert_eq!(
            detect_reply_emotion_motion("哈哈，这里藏了一个俏皮的小彩蛋"),
            Some(("wink_playful", Live2DAction::Happy))
        );
        assert_eq!(
            detect_reply_emotion_motion("早安！欢迎回来继续今天的创作"),
            Some(("wave_hello", Live2DAction::Happy))
        );
        assert_eq!(
            detect_reply_emotion_motion("哇，这结果竟然这么惊艳！"),
            Some(("surprised_recoil", Live2DAction::Alert))
        );
        assert_eq!(
            detect_reply_emotion_motion("星穹月光下，翩翩蝴蝶掠过水面"),
            Some(("butterfly_twirl", Live2DAction::Butterfly))
        );

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.streaming = true;
        st.streaming_text_energy = 0.78;
        st.messages.push(ChatEntry::Assistant {
            text: "太棒了，任务已圆满完成！".to_string(),
            reasoning: String::new(),
            reasoning_open: false,
            streaming: false,
            time: None,
        });
        assert!(st
            .latest_assistant_reply_text()
            .as_deref()
            .is_some_and(|s| s.contains("任务已圆满完成")));

        let mut live2d = Live2DState::default();
        let mut live2d_bank = Live2DTextureBank::new(None);
        let mut soulrig = SoulRigStageController::new(None, None, false);

        for theme in ThemeId::ALL {
            set_active_theme(theme);
            let ctx = egui::Context::default();
            apply_theme_for(&ctx, theme);
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let comp = ChatCompanionContext {
                        live2d: &mut live2d,
                        live2d_bank: &mut live2d_bank,
                        soulrig: &mut soulrig,
                        frame_id: 1,
                        dt: 0.016,
                        floating_open: false,
                    };
                    render_chat_panel_with_companion(
                        ui,
                        &api,
                        &mut st,
                        None,
                        None,
                        1.5,
                        Some(comp),
                    );
                });
            });
            assert!(!out.shapes.is_empty());
        }
        // 同时验证经典三栏模式下右栏 SoulRig 伴随 PiP 卡片可安全无头渲染
        st.set_stage_mode(StageMode::Classic);
        let ctx_classic = egui::Context::default();
        apply_theme_for(&ctx_classic, ThemeId::CeladonLight);
        set_active_theme(ThemeId::CeladonLight);
        let out_classic = ctx_classic.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let comp = ChatCompanionContext {
                        live2d: &mut live2d,
                        live2d_bank: &mut live2d_bank,
                        soulrig: &mut soulrig,
                        frame_id: 2,
                        dt: 0.016,
                        floating_open: true,
                    };
                    render_chat_panel_with_companion(
                        ui,
                        &api,
                        &mut st,
                        None,
                        None,
                        2.0,
                        Some(comp),
                    );
                });
            },
        );
        assert!(!out_classic.shapes.is_empty());
        set_active_theme(ThemeId::YanqingObsidian);
    }

    #[test]
    fn test_pr45_image_hash_pure_image_frames_and_provider_archive_contracts() {
        use crate::models::{LlmProviderInfo, SessionsListResponse};

        // 1. 图像内容哈希唯一性（同长度不同后缀绝不碰撞 + 多字节 UTF-8 安全无 panic）
        let prefix = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAAB";
        let a = format!("{prefix}AAAAAA");
        let b = format!("{prefix}AAAAAB");
        assert_eq!(a.len(), b.len());
        assert_ne!(image_content_hash(&a), image_content_hash(&b));
        assert_eq!(image_content_hash(&format!("  {a}\n")), image_content_hash(&a));
        let utf8_non_ascii = "你好世界测试多字节边界不崩溃";
        assert_ne!(image_content_hash(utf8_non_ascii), 0);

        // 2. 纯图片用户历史帧必须保留，不被空文本过滤丢弃
        let pure_img_frame: SessionFrame = serde_json::from_str(
            r#"{
                "seq": 1,
                "t": "2026-12-06T04:00:00Z",
                "type": "user",
                "text": "",
                "images": [{"mediaType": "image/png", "data": "iVBORw0KGgoAAAANSUhEUg=="}]
            }"#,
        )
        .expect("deserialize pure-image SessionFrame");
        let (entries, _) = build_entries_from_frames(&[pure_img_frame]);
        assert_eq!(entries.len(), 1);
        match &entries[0] {
            ChatEntry::User { text, images, .. } => {
                assert!(text.is_empty());
                assert_eq!(images.len(), 1);
                assert_eq!(images[0].media_type, "image/png");
            }
            other => panic!("expected ChatEntry::User, got {:?}", other),
        }

        // 3. 删除待发送缩略图时灯箱预览索引安全同步修正，绝不越界
        let ctx = egui::Context::default();
        let mut st = ChatPanelState::default();
        for idx in 0..3 {
            let tex = ctx.load_texture(
                format!("t_{idx}"),
                egui::ColorImage::example(),
                egui::TextureOptions::LINEAR,
            );
            st.pending_images.push(PendingImage {
                media_type: "image/png".to_string(),
                data: format!("DATA_{idx}"),
                raw_bytes_len: 128,
                thumb: tex,
                thumb_size: [16, 16],
            });
        }
        st.preview_lightbox = Some(ImageLightbox::Pending(2));
        st.remove_pending_image(0);
        assert_eq!(st.preview_lightbox, Some(ImageLightbox::Pending(1)));
        st.remove_pending_image(1);
        assert_eq!(st.preview_lightbox, None);

        // 4. 自定义供应商（custom / preset 标志）与归档会话列表反序列化契约
        let builtin_p: LlmProviderInfo = serde_json::from_str(
            r#"{"id":"dashscope","name":"阿里云百炼","protocol":"openai","preset":true,"custom":false,"createdAt":0}"#,
        )
        .unwrap();
        let custom_p: LlmProviderInfo = serde_json::from_str(
            r#"{"id":"my-relay","name":"自定义中转","protocol":"openai","preset":false,"custom":true,"createdAt":1765000000000,"models":["gpt-4o"]}"#,
        )
        .unwrap();
        assert!(!builtin_p.is_custom_provider());
        assert!(custom_p.is_custom_provider());
        assert_eq!(custom_p.created_at, 1765000000000);

        let arch_resp: SessionsListResponse = serde_json::from_str(
            r#"{"ok":true,"sessions":[{"id":"sess-arch-1","title":"归档会话","frames":12}]}"#,
        )
        .unwrap();
        assert_eq!(arch_resp.sessions.len(), 1);
        assert_eq!(arch_resp.sessions[0].id, "sess-arch-1");
    }

    #[test]
    fn test_session_archive_restore_delete_strict_ok_check() {
        let mut st = ChatPanelState::default();
        let active_meta = SessionMeta {
            id: "sess-active-1".to_string(),
            title: Some("活跃会话".to_string()),
            role: None,
            cwd: None,
            persona: None,
            created_at: None,
            mtime: None,
            bytes: Some(128),
            frames: Some(4),
        };
        let archived_meta = SessionMeta {
            id: "sess-arch-2".to_string(),
            title: Some("归档中会话".to_string()),
            role: None,
            cwd: None,
            persona: None,
            created_at: None,
            mtime: None,
            bytes: Some(64),
            frames: Some(2),
        };
        st.sessions.push(active_meta.clone());
        st.archived_sessions.push(archived_meta.clone());
        st.selected_session_id = Some(active_meta.id.clone());
        st.messages.push(ChatEntry::User {
            text: "保留消息".to_string(),
            time: None,
            is_steer: false,
            images: Vec::new(),
        });
        st.viewing_archived_session = Some(archived_meta.clone());
        st.show_archived = true;

        // 1. ok: false 与缺失 ok 均必须判定为失败，且不得误删本地状态
        for bad_payload in [
            serde_json::json!({"ok": false, "busy": true, "error": "session busy"}),
            serde_json::json!({"error": "missing ok field"}),
            serde_json::json!({}),
        ] {
            let toast_arch = st.apply_ext_event(&ApiExtEvent::SessionArchived {
                session_id: active_meta.id.clone(),
                result: Ok(bad_payload.clone()),
            });
            assert!(matches!(toast_arch, Some((_, false))));
            assert_eq!(st.sessions.len(), 1);
            assert_eq!(st.selected_session_id.as_deref(), Some("sess-active-1"));
            assert_eq!(st.messages.len(), 1);

            let toast_rest = st.apply_ext_event(&ApiExtEvent::SessionRestored {
                session_id: archived_meta.id.clone(),
                result: Ok(bad_payload.clone()),
            });
            assert!(matches!(toast_rest, Some((_, false))));
            assert_eq!(st.archived_sessions.len(), 1);
            assert!(st.viewing_archived_session.is_some());
            assert!(st.show_archived);

            let toast_del = st.apply_ext_event(&ApiExtEvent::SessionDeleted {
                session_id: active_meta.id.clone(),
                result: Ok(bad_payload),
            });
            assert!(matches!(toast_del, Some((_, false))));
            assert_eq!(st.sessions.len(), 1);
            assert_eq!(st.messages.len(), 1);
        }

        // 2. 只有当 ok == true 时才真正提交状态切换
        let ok_rest = st.apply_ext_event(&ApiExtEvent::SessionRestored {
            session_id: archived_meta.id.clone(),
            result: Ok(serde_json::json!({"ok": true})),
        });
        assert!(matches!(ok_rest, Some((_, true))));
        assert!(st.archived_sessions.is_empty());
        assert!(st.viewing_archived_session.is_none());
        assert!(!st.show_archived);

        let ok_arch = st.apply_ext_event(&ApiExtEvent::SessionArchived {
            session_id: active_meta.id.clone(),
            result: Ok(serde_json::json!({"ok": true})),
        });
        assert!(matches!(ok_arch, Some((_, true))));
        assert!(st.sessions.is_empty());
        assert!(st.selected_session_id.is_none());
        assert!(st.messages.is_empty());
    }

    #[test]
    fn test_pending_first_message_preserved_until_session_created() {
        use crate::models::{SessionCreateResponse, SessionHeader};

        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).unwrap();
        let ctx = egui::Context::default();
        let mut st = ChatPanelState::default();
        st.initialized = true;
        st.selected_session_id = None;
        st.pending_first_message = Some("第一条必须完整送达的消息".to_string());

        // 在 selected_session_id 尚未返回期间连跑 3 帧渲染，绝不可提前 take 吞掉 pending_first_message
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel(ui, &api, &mut st, None, None, 0.5);
                });
            });
            assert_eq!(
                st.pending_first_message.as_deref(),
                Some("第一条必须完整送达的消息")
            );
            assert!(!st.streaming);
        }

        // SessionCreated 落地后，下一帧才会真正取出首句并发起流式回合
        let _ = st.apply_ext_event(&ApiExtEvent::SessionCreated(Ok(SessionCreateResponse {
            ok: Some(true),
            session: Some(SessionHeader {
                id: "sess-new-001".to_string(),
                ..Default::default()
            }),
            error: None,
        })));
        assert_eq!(st.selected_session_id.as_deref(), Some("sess-new-001"));
        assert_eq!(
            st.pending_first_message.as_deref(),
            Some("第一条必须完整送达的消息")
        );

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 760.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_chat_panel(ui, &api, &mut st, None, None, 0.6);
            });
        });
        assert!(st.pending_first_message.is_none());
        assert!(st.streaming);
        assert_eq!(st.messages.len(), 2);

        // 若创建会话失败，pending_first_message 应安全回填到 input_text 而不滞留
        let mut st_fail = ChatPanelState::default();
        st_fail.pending_first_message = Some("断网重试草稿".to_string());
        let _ = st_fail.apply_ext_event(&ApiExtEvent::SessionCreated(Err(
            "connection refused".to_string(),
        )));
        assert!(st_fail.pending_first_message.is_none());
        assert_eq!(st_fail.input_text, "断网重试草稿");
    }

    #[test]
    fn test_history_image_decode_safety_and_generation_isolation() {
        use base64::Engine as _;

        // 1. 合法 1x1 PNG 可通过安全解码器
        let mut tiny_png = Vec::new();
        {
            let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([0x22, 0xD3, 0xEE, 0xFF]));
            let dynimg = image::DynamicImage::ImageRgba8(img);
            let mut cur = std::io::Cursor::new(&mut tiny_png);
            dynimg.write_to(&mut cur, image::ImageFormat::Png).unwrap();
        }
        let b64_ok = base64::engine::general_purpose::STANDARD.encode(&tiny_png);
        let decoded = decode_chat_image_base64_safe(&b64_ok).expect("valid 1x1 PNG must decode");
        assert_eq!(decoded.1, [1, 1]);

        // 2. 伪造超限 PNG IHDR (20000x20000) 必须在 into_dimensions 阶段就被安全拒绝
        let mut bomb_png = tiny_png.clone();
        bomb_png[16..20].copy_from_slice(&20_000_u32.to_be_bytes());
        bomb_png[20..24].copy_from_slice(&20_000_u32.to_be_bytes());
        let b64_bomb = base64::engine::general_purpose::STANDARD.encode(&bomb_png);
        assert!(decode_chat_image_base64_safe(&b64_bomb).is_none());
        assert!(decode_chat_image_base64_safe("not-valid-base64!!!").is_none());

        // 3. 切换会话 clear_session_image_cache 后，旧代数的迟到解码结果会被安全丢弃
        let ctx = egui::Context::default();
        let mut st = ChatPanelState::default();
        let old_gen = st.image_cache_generation;
        let stale_hash = image_content_hash(&b64_ok);
        st.clear_session_image_cache();
        assert_ne!(st.image_cache_generation, old_gen);

        st.img_decode_tx
            .send(DecodedImageJobResult {
                hash: stale_hash,
                generation: old_gen,
                color_image: Some(decoded.0.clone()),
                size: [1, 1],
            })
            .unwrap();
        st.drain_async_image_workers(&ctx);
        assert!(st.peek_cached_chat_texture(stale_hash).is_none());

        // 当前代数的结果会被正常载入缓存
        st.img_decode_tx
            .send(DecodedImageJobResult {
                hash: stale_hash,
                generation: st.image_cache_generation,
                color_image: Some(decoded.0),
                size: [1, 1],
            })
            .unwrap();
        st.drain_async_image_workers(&ctx);
        assert!(st.peek_cached_chat_texture(stale_hash).is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dual_stage_defaults_to_talk_live_with_collapsed_drawers_and_renders_all_modes_headless() {
        let api = ApiHub::new("http://127.0.0.1:7310".to_string(), None).expect("api hub");
        let mut state = ChatPanelState::default();
        // 标记为已初始化，避免 headless 测试触发真实本机 HTTP 请求
        state.initialized = true;
        assert_eq!(state.stage_mode, StageMode::TalkLive);
        assert!(!state.sessions_drawer_open, "左侧会话列表默认必须收缩");
        assert!(!state.telemetry_drawer_open, "右侧实时体征列表默认必须收缩");
        assert!(!state.emotion_debug_hud_open, "正式启用态默认不得展示底部参数调试框");
        assert!((state.talk_live_stage_ratio - 0.45).abs() < 0.001);
        assert_eq!(state.pip_offset_norm, (1.0, 0.0));

        // 试演情绪 + 切换倾向应正确联动导演引擎并自动打开临时调试条；计时结束后动作与调试条双双自动退出
        state.cycle_tuning_bias();
        assert_eq!(state.stage_director.profile().preset, TuningBiasPreset::Lively);
        state.trigger_audition_emotion();
        assert!(state.pending_live2d_trigger.is_some());
        assert!(state.emotion_debug_hud_open);
        assert!(state.action_return_timer > 1.5);
        assert_ne!(state.last_emotion_label, "平静");

        let mut l2d = Live2DState::default();
        let mut bank = Live2DTextureBank::new(None);
        let ctx = egui::Context::default();

        // 切回经典三栏时应自动展开左右两栏，切回双舞台时恢复默认收缩
        state.set_stage_mode(StageMode::Classic);
        assert!(state.sessions_drawer_open && state.telemetry_drawer_open);
        state.set_stage_mode(StageMode::TalkLive);
        assert!(!state.sessions_drawer_open && !state.telemetry_drawer_open);

        // 自定义拖拽比例与画中画自定义坐标同样应安全渲染
        state.talk_live_stage_ratio = 0.58;
        state.pip_offset_norm = (0.15, 0.75);

        // 依次覆盖三种显式机位 + 左右抽屉展开/收起 + PiP 展开/折叠的全部无头渲染路径
        let scenarios: [(StageMode, bool, bool, bool, egui::Vec2); 5] = [
            (StageMode::TalkLive, false, false, false, vec2(1280.0, 760.0)),
            (StageMode::TalkLive, true, true, false, vec2(1280.0, 760.0)),
            (StageMode::WorkScreenShare, false, false, false, vec2(1280.0, 760.0)),
            (StageMode::WorkScreenShare, true, false, true, vec2(920.0, 620.0)),
            (StageMode::Classic, true, true, false, vec2(1280.0, 760.0)),
        ];

        for (idx, (mode, left_open, right_open, pip_col, size)) in scenarios.into_iter().enumerate() {
            state.set_stage_mode(mode);
            state.sessions_drawer_open = left_open;
            state.telemetry_drawer_open = right_open;
            state.pip_collapsed = pip_col;

            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)),
                ..Default::default()
            };
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_chat_panel_with_stage(
                        ui,
                        &api,
                        &mut state,
                        Some(&mut l2d),
                        Some(&mut bank),
                        None,
                        None,
                        1.0 + idx as f32 * 0.2,
                        1.0 / 60.0,
                    );
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "场景 #{idx} ({mode:?}) 应成功产出渲染图元"
            );
        }
        assert!(
            state.pending_live2d_trigger.is_none(),
            "渲染首帧后应消费待触发的占位 Live2D 动作"
        );
        // 模拟空闲流逝 7 秒：切出来的动作应自动柔和回正到 Idle，且调试参数条自动退出
        state.tick_stage_timers(4.5, Some(&mut l2d), false);
        assert_eq!(l2d.action, Live2DAction::Idle, "试演动作演完应自动回正到待机 Idle");
        assert_eq!(state.last_emotion_label, "平静");
        state.tick_stage_timers(3.0, Some(&mut l2d), false);
        assert!(!state.emotion_debug_hud_open, "调试参数条无操作后应自动退出");
    }

    #[test]
    fn companion_and_delegated_worker_sessions_display_titles_and_sync_refresh() {
        let mut state = ChatPanelState::default();
        let fg = SessionMeta {
            id: "s_fg_12345678".to_string(),
            title: None,
            role: Some("companion_foreground".to_string()),
            cwd: None,
            persona: None,
            created_at: None,
            mtime: Some(1_796_514_400_000.0),
            bytes: Some(464),
            frames: None,
        };
        let worker = SessionMeta {
            id: "s_wk_87654321".to_string(),
            title: None,
            role: Some("companion_worker".to_string()),
            cwd: None,
            persona: Some(serde_json::json!("standard")),
            created_at: None,
            mtime: Some(1_796_514_500_000.0),
            bytes: Some(523),
            frames: None,
        };
        let custom = SessionMeta {
            id: "s_main_00001111".to_string(),
            title: None,
            role: None,
            cwd: None,
            persona: Some(serde_json::json!("dev 主会话（路线B附身测试）")),
            created_at: None,
            mtime: Some(1_796_514_300_000.0),
            bytes: Some(174),
            frames: None,
        };

        assert_eq!(display_session_title(&fg).as_deref(), Some("桌宠陪伴会话"));
        assert_eq!(
            display_session_title(&worker).as_deref(),
            Some("桌宠后台委派（满血会话）")
        );
        assert_eq!(
            display_session_title(&custom).as_deref(),
            Some("dev 主会话（路线B附身测试）")
        );

        // 搜索中文角色名应同时命中陪伴与满血委派会话
        let all_sessions = [fg.clone(), worker.clone(), custom.clone()];
        let filtered = filter_and_sort_sessions(&all_sessions, "委派", SessionSortMode::ByTime);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].id, worker.id);

        // 选中后台委派会话后，若远端 bytes/mtime 增长（后台任务刚跑完），应自动排队帧刷新
        state.selected_session_id = Some(worker.id.clone());
        let first_resp = crate::models::SessionsListResponse {
            ok: Some(true),
            sessions: vec![fg.clone(), worker.clone(), custom.clone()],
            error: None,
        };
        let _ = state.apply_ext_event(&ApiExtEvent::Sessions(Ok(first_resp)));
        assert_eq!(
            state.selected_session_title.as_deref(),
            Some("桌宠后台委派（满血会话）")
        );
        assert!(state.take_pending_frames_refresh().is_none());

        let mut worker_grown = worker.clone();
        worker_grown.bytes = Some(42_557);
        worker_grown.mtime = Some(1_796_514_562_762.0);
        let second_resp = crate::models::SessionsListResponse {
            ok: Some(true),
            sessions: vec![worker_grown, fg, custom],
            error: None,
        };
        let _ = state.apply_ext_event(&ApiExtEvent::Sessions(Ok(second_resp)));
        assert_eq!(
            state.take_pending_frames_refresh().as_deref(),
            Some("s_wk_87654321")
        );

        // 陪伴会话中的 delegated_task_opened / delegated_task_closed / companion_bus_note 帧应正常可视化
        let frames = vec![
            SessionFrame {
                seq: 1,
                frame_type: "user".to_string(),
                text: Some("帮我查下 PR".to_string()),
                ..Default::default()
            },
            SessionFrame {
                seq: 2,
                frame_type: "event".to_string(),
                event_type: Some("delegated_task_opened".to_string()),
                ..Default::default()
            },
            SessionFrame {
                seq: 3,
                frame_type: "event".to_string(),
                event_type: Some("delegated_task_closed".to_string()),
                projected_note: Some("PR #44 尚未合并".to_string()),
                ..Default::default()
            },
            SessionFrame {
                seq: 4,
                frame_type: "event".to_string(),
                event_type: Some("companion_bus_note".to_string()),
                projected_note: Some("[外部动态·番茄钟] 到点起身活动一下啦".to_string()),
                ..Default::default()
            },
        ];
        let (entries, _) = build_entries_from_frames(&frames);
        assert_eq!(entries.len(), 4);
    }

    #[test]
    fn acp_reasoning_xhigh_permission_mode_and_approval_stream_events() {
        use crate::models::{SelectableModelItem, SelectableModelsResponse, TurnStreamEvent};

        let mut state = ChatPanelState::default();
        let resp = SelectableModelsResponse {
            ok: true,
            default_permission_mode: "accept-edits".to_string(),
            models: vec![SelectableModelItem {
                id: "acp-claude".to_string(),
                provider: "acp:antigravity".to_string(),
                provider_name: "ACP · Antigravity".to_string(),
                protocol: "acp".to_string(),
                model: "acp-claude".to_string(),
                name: "ACP Claude".to_string(),
                configured: true,
                active: false,
                supports_reasoning: true,
                reasoning_efforts: vec![
                    "low".to_string(),
                    "medium".to_string(),
                    "high".to_string(),
                    "xhigh".to_string(),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let _ = state.apply_ext_event(&ApiExtEvent::SelectableModels(Ok(resp)));
        assert_eq!(state.permission_mode, "accept-edits");

        state.selected_provider = Some("acp:antigravity".to_string());
        state.selected_model = Some("acp-claude".to_string());
        assert_eq!(state.current_model_highest_effort_code(), "xhigh");

        let toast = state.apply_turn_stream_event(&TurnStreamEvent::ApprovalRequest {
            question_id: "q_app_1".to_string(),
            question: "允许执行 echo ok？".to_string(),
            detail: "cmd: echo ok".to_string(),
            options: vec!["允许一次".to_string(), "拒绝".to_string()],
        });
        assert!(toast.is_some_and(|(m, ok)| ok && m.contains("等待审批确认")));
        assert!(state.pending_questions_refresh);
        assert!(state.telemetry_drawer_open);
        assert_eq!(state.tool_trace.len(), 1);
        assert_eq!(state.tool_trace[0].ok, None);

        let _ = state.apply_turn_stream_event(&TurnStreamEvent::ApprovalResolved {
            question_id: "q_app_1".to_string(),
            decision: "answered".to_string(),
            answer: "允许一次".to_string(),
        });
        assert_eq!(state.tool_trace.len(), 1);
        assert_eq!(state.tool_trace[0].ok, Some(true));
        assert!(state.tool_trace[0].summary.contains("允许一次"));
    }
}
