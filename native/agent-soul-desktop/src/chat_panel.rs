use crate::api::{ApiExtEvent, ApiHub};
use crate::models::{
    CacheTelemetrySnapshot, HarnessSubtaskItem, HealthResponse, PromptPreviewResponse,
    QuestionItem, SelectableModelsResponse, SessionEngineSnapshot, SessionFrame, SessionMeta,
    SetSessionModelRequest, SixSlotBreakdown, StatusResponse, TurnRequest, TurnStreamEvent,
};
use crate::theme::{active_palette, palette};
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
use std::collections::BTreeMap;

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
];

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

#[derive(Clone)]
/// 对话里显示的一张图（发出去之后不再是 pending，而是消息的一部分）
pub struct UserImage {
    pub media_type: String,
    pub data: String,
    pub thumb: Option<egui::TextureHandle>,
    pub size: [usize; 2],
}

// egui::TextureHandle 没实现 Debug，所以手写一个 —— 只打元信息，不打纹理
impl std::fmt::Debug for UserImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserImage")
            .field("media_type", &self.media_type)
            .field("bytes", &self.data.len())
            .field("size", &self.size)
            .finish()
    }
}

pub enum ChatEntry {
    User {
        text: String,
        time: Option<String>,
        is_steer: bool,
        /// 这条消息附带的图片（发出去之后仍要能看到自己发了什么）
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

/// 轻量时间戳（不引 chrono，只用 SystemTime 自纪元秒）
fn chrono_like_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}s", secs)
}

/// 一张已贴进输入框、等待随消息发送的图片。
/// ★ data 是 base64（不带 data: 前缀），发送时直接进 /api/turn 的 images 字段。
pub struct PendingImage {
    pub media_type: String,
    pub data: String,
    /// 缩略图纹理（输入框上方显示一张小图，让主人确认贴对了）
    pub thumb: egui::TextureHandle,
    pub thumb_size: [usize; 2],
}

/// 从系统剪贴板读一张图，编码成 PNG + base64。读不到就返回 None。
///
/// ★ 为什么是「主动读剪贴板」而不是等 egui 的粘贴事件：
///   egui 的 TextEdit 只处理 Event::Paste(String)，剪贴板里是位图时它根本收不到事件。
///   所以只能自己问系统要。
/// ★ 编码统一走 PNG —— 剪贴板给的是裸 RGBA，体积太大，PNG 无损且够小。
fn read_clipboard_image() -> Option<(String, String, Vec<u8>, [usize; 2])> {
    use base64::Engine as _;
    let mut cb = arboard::Clipboard::new().ok()?;
    let img = cb.get_image().ok()?;
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    // RGBA → PNG（走 DynamicImage::write_to，比直接用 PngEncoder 少一个 trait 依赖）
    let buf: image::RgbaImage = image::ImageBuffer::from_raw(w as u32, h as u32, img.bytes.into_owned())?;
    let dynimg = image::DynamicImage::ImageRgba8(buf);
    let mut png: Vec<u8> = Vec::new();
    {
        let mut cursor = std::io::Cursor::new(&mut png);
        dynimg.write_to(&mut cursor, image::ImageFormat::Png).ok()?;
    }
    if png.len() > 8 * 1024 * 1024 {
        return None;
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(&png);
    Some(("image/png".to_string(), b64, png, [w, h]))
}

/// 直接问 Windows：Ctrl 和 V 现在是不是同时按着。
///
/// ★ 为什么不用 egui 的 key_pressed：实测这台机器上 egui 只收到鼠标事件和 Event::Text，
///   Event::Key 一条都没有（Ctrl 状态还会粘住不放）。但 GetAsyncKeyState 是查物理键状态，
///   跟哪个 UI 框架、有没有 IME 都没关系 —— 这是唯一能做到「真的按了才触发」的路。
#[cfg(windows)]
fn ctrl_v_physically_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_V};
    unsafe {
        let ctrl = (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0;
        let v = (GetAsyncKeyState(VK_V as i32) as u16 & 0x8000) != 0;
        ctrl && v
    }
}

#[cfg(not(windows))]
fn ctrl_v_physically_down() -> bool {
    false
}

/// 轻量指纹（FNV-1a 变体）：只用来判断「剪贴板里的图换没换」，不用来防碰撞。
fn clip_fingerprint(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    // 采样：整张图 5000 个点就够区分了，不必全量
    let step = (bytes.len() / 5000).max(1);
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
        i += step;
    }
    h
}


/// base64 PNG → egui 纹理，带缓存（同 id 只解码一次）。
///
/// ★ 为什么必须缓存：消息列表每帧都会重绘，如果每次都 base64 解码 + 上传纹理，
///   一张 1080p 截图就能把帧率拖到个位数。缓存挂在 ctx 的临时存储里，按 id 取。
fn chat_image_texture(
    ctx: &egui::Context,
    cache_id: egui::Id,
    b64: &str,
) -> Option<egui::TextureHandle> {
    if let Some(h) = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(cache_id)) {
        return Some(h);
    }
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
    let handle = ctx.load_texture("chat_img", ci, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(cache_id, handle.clone()));
    Some(handle)
}

/// PNG 字节 → egui 纹理（缩略图用）
fn make_paste_texture(ctx: &egui::Context, png: &[u8]) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(png).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let ci = egui::ColorImage::from_rgba_unmultiplied([w, h], rgba.as_raw());
    Some(ctx.load_texture("paste_thumb", ci, egui::TextureOptions::LINEAR))
}

/// 会话行右键菜单的两个动作。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionRowAction {
    /// 归档：把会话目录挪进 sessions-archive，可恢复
    Archive,
    /// 删除：彻底删掉目录，不可恢复
    Delete,
    /// 恢复：把归档的会话挪回正常列表
    Restore,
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
    /// 输入框里已贴好、还没发出去的图片
    pub pending_images: Vec<PendingImage>,
    /// 上一帧 Ctrl+V 是不是按着（做边沿触发用）
    pub clip_watch_armed: bool,
    /// 正在放大预览第几张图（None = 没在预览）
    pub preview_image: Option<usize>,
    /// 是否在看待归档箱
    pub show_archived: bool,
    /// 归档箱里的会话（show_archived 时用它代替 sessions）
    pub archived_sessions: Vec<SessionMeta>,
    /// 哪个会话的「⋯」菜单正开着（Some = 显示浮层菜单）
    pub session_menu_id: Option<String>,
    /// 待确认的会话操作（菜单里点了归档/删除之后，等用户在这里确认）。
    /// (会话 id, 是删除还是归档)
    pub pending_session_action: Option<(String, SessionRowAction)>,
    /// 会话操作结果提示（一条临时消息，渲染在列表下方）
    pub session_action_msg: Option<(String, bool)>,
    pub selected_session_title: Option<String>,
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
    pub model_picker_open: bool,
    pub model_switching: bool,
    pub last_cache_telemetry: Option<CacheTelemetrySnapshot>,
    pub engine_snapshot: Option<SessionEngineSnapshot>,
    pub engine_loading: bool,
    pub pending_engine_refresh: bool,

    // Live2D 实时流式口型能量包络（收到文字 delta 时脉冲突升，自然衰减）
    streaming_text_energy: f32,
}

impl Default for ChatPanelState {
    fn default() -> Self {
        Self {
            initialized: false,
            sessions: Vec::new(),
            sessions_loading: false,
            sessions_error: None,
            session_filter: String::new(),
            session_sort: SessionSortMode::ByTime,
            selected_session_id: None,
    pending_images: Vec::new(),
    clip_watch_armed: false,
    preview_image: None,
    show_archived: false,
    archived_sessions: Vec::new(),
    session_menu_id: None,
    pending_session_action: None,
    session_action_msg: None,
            selected_session_title: None,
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
            model_picker_open: false,
            model_switching: false,
            last_cache_telemetry: None,
            engine_snapshot: None,
            engine_loading: false,
            pending_engine_refresh: false,
            streaming_text_energy: 0.0,
        }
    }
}

impl ChatPanelState {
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

    /// 便捷入口：触发对当前选中会话的模型/思考强度动态切换。
    fn commit_session_model_change(&mut self, api: &ApiHub) {
        if let Some(sid) = self.selected_session_id.clone() {
            self.model_switching = true;
            api.set_session_model(SetSessionModelRequest {
                session_id: sid,
                provider: self.selected_provider.clone(),
                model: self.selected_model.clone(),
                reasoning_effort: Some(self.reasoning_effort.clone()),
            });
        }
    }

    /// 获取当前有效的前缀缓存遥测快照（优先 SSE 实时推送，其次 engine 轮询快照）。
    pub fn active_cache_snapshot(&self) -> Option<&CacheTelemetrySnapshot> {
        self.last_cache_telemetry
            .as_ref()
            .or_else(|| self.engine_snapshot.as_ref().and_then(|e| e.cache.as_ref()))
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
                    Ok(resp) => {
                        self.archived_sessions = resp.sessions.clone();
                        None
                    }
                    Err(e) => {
                        self.sessions_error = Some(format!("读取归档箱失败：{e}"));
                        None
                    }
                }
            }

            ApiExtEvent::SessionRestored { session_id, result } => {
                match result {
                    Ok(_) => {
                        self.archived_sessions.retain(|s| s.id.as_str() != session_id.as_str());
                        // 恢复后刷新正常列表，让它出现在该在的位置
                        self.sessions_loading = true;
                        Some((format!("已恢复 {}", short_id(&session_id)), true))
                    }
                    Err(e) => Some((format!("恢复失败：{e}"), false)),
                }
            }

            ApiExtEvent::SessionArchived { session_id, result } => {
                match result {
                    Ok(_) => {
                        self.sessions.retain(|s| s.id.as_str() != session_id.as_str());
                        if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                            self.selected_session_id = None;
                            self.selected_session_title = None;
                            self.messages.clear();
                            self.tool_trace.clear();
                        }
                        self.session_action_msg = Some((
                            format!("已归档 {}", short_id(&session_id)), true,
                        ));
                        // 归档箱开着的时候顺手把它列进去，省一次刷新
                        if self.show_archived {
                            self.sessions_loading = true;
                        }
                        Some((format!("已归档 {}", short_id(&session_id)), true))
                    }
                    Err(e) => {
                        self.session_action_msg = Some((format!("归档失败：{e}"), false));
                        Some((format!("归档失败：{e}"), false))
                    }
                }
            }

            ApiExtEvent::SessionDeleted { session_id, result } => {
                match result {
                    Ok(_) => {
                        self.sessions.retain(|s| s.id.as_str() != session_id.as_str());
                        self.archived_sessions.retain(|s| s.id.as_str() != session_id.as_str());
                        if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                            self.selected_session_id = None;
                            self.selected_session_title = None;
                            self.messages.clear();
                            self.tool_trace.clear();
                        }
                        self.session_action_msg = Some((
                            format!("已删除 {}", short_id(&session_id)), true,
                        ));
                        Some((format!("已删除 {}", short_id(&session_id)), true))
                    }
                    Err(e) => {
                        self.session_action_msg = Some((format!("删除失败：{e}"), false));
                        Some((format!("删除失败：{e}"), false))
                    }
                }
            }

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
                            return Some((format!("新建会话失败: {err}"), false));
                        }
                        Some(("新建会话完成".to_string(), true))
                    }
                    Err(e) => Some((format!("新建会话失败: {e}"), false)),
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
                        }
                        self.selectable_models = Some(resp.clone());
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
                        if self.selected_session_id.as_deref() == Some(session_id.as_str()) {
                            self.pending_engine_refresh = true;
                        }
                        let m_label = self
                            .selected_model
                            .as_deref()
                            .unwrap_or("默认模型");
                        let eff_label = reasoning_effort_label(&self.reasoning_effort);
                        Some((format!("已切换模型 {m_label} · 思考强度 [{eff_label}]"), true))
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
                if !is_reasoning {
                    // 按当前增量字数与标点停顿脉冲突升口型能量，驱动 Live2D 自然说话开合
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

    /// 触发发送消息或流式插话纠偏。
    fn trigger_send_or_steer(&mut self, api: &ApiHub) {
        let trimmed = self.input_text.trim().to_string();
        if trimmed.is_empty() {
            return;
        }

        if self.streaming {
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
                self.auto_scroll_bottom = true;
                api.steer_turn(sid, trimmed);
            }
            return;
        }

        if let Some(sid) = self.selected_session_id.clone() {
            self.input_text.clear();
            self.launch_user_turn(api, sid, trimmed);
        } else {
            // 尚未选中会话时，先静默创建会话并暂存首句待发送
            self.input_text.clear();
            self.pending_first_message = Some(trimmed);
            self.create_session_busy = true;
            api.create_session(None);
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
        // 发出去之后，图片也要留在消息里 —— 不然用户看不到自己发了什么。
        // 这里只搬数据，纹理在渲染时按需生成（纹理句柄不能跨帧 clone）。
        let sent_images: Vec<UserImage> = self
            .pending_images
            .iter()
            .map(|p| UserImage {
                media_type: p.media_type.clone(),
                data: p.data.clone(),
                thumb: None,
                size: p.thumb_size,
            })
            .collect();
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
        let mut req = TurnRequest::new(sid, Some(text), ms, false).with_model_override(
            self.selected_provider.clone(),
            self.selected_model.clone(),
            Some(self.reasoning_effort.clone()),
        );
        // 贴好但没发的图片一起送出去，然后清空
        if !self.pending_images.is_empty() {
            req.images = self
                .pending_images
                .iter()
                .map(|p| crate::models::ImageView {
                    media_type: p.media_type.clone(),
                    data: p.data.clone(),
                })
                .collect();
            self.pending_images.clear();
        }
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
        let req = TurnRequest::new(sid, None, max_steps, true).with_model_override(
            self.selected_provider.clone(),
            self.selected_model.clone(),
            Some(self.reasoning_effort.clone()),
        );
        api.start_turn_stream_with_request(req);
    }
}

/// 渲染原生真 SSE 流式对话 & 完全体 Harness 三栏墨曜极光工作台。
pub fn render_chat_panel(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    elapsed: f32,
) {
    state.ensure_loaded(api);

    // 若之前自动创建了会话并挂起了首句，立即发出首轮流式请求
    if let (Some(sid), Some(first_msg)) = (
        state.selected_session_id.clone(),
        state.pending_first_message.take(),
    ) {
        if !state.streaming {
            state.launch_user_turn(api, sid, first_msg);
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

    let avail = ui.available_size();
    let total_w = avail.x.max(640.0);
    let total_h = avail.y.max(440.0);
    let gap = 10.0_f32;

    // 宽屏严格左 236px + 右 252px；极窄窗口下优雅压缩以保中栏可读
    let (left_w, right_w) = if total_w >= 960.0 {
        (236.0_f32, 252.0_f32)
    } else if total_w >= 820.0 {
        (208.0_f32, 224.0_f32)
    } else {
        (188.0_f32, 200.0_f32)
    };
    let center_w = (total_w - left_w - right_w - gap * 2.0).max(280.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;

        // ── 左栏：暗玻璃会话导航列 (236px) ─────────────────────────────────
        ui.allocate_ui_with_layout(
            vec2(left_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                render_left_sessions_column(ui, api, state, left_w, total_h, elapsed);
            },
        );

        // ── 中栏：主对话流 + 底部控制坞 ───────────────────────────────────
        ui.allocate_ui_with_layout(
            vec2(center_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                render_center_chat_column(ui, api, state, health, center_w, total_h, elapsed);
            },
        );

        // ── 右栏：实时体征 + 待你拍板 ask_user + 实时工具轨迹 (252px) ───────
        ui.allocate_ui_with_layout(
            vec2(right_w, total_h),
            Layout::top_down(Align::Min),
            |ui| {
                render_right_telemetry_column(
                    ui, api, state, health, status, right_w, total_h, elapsed,
                );
            },
        );
    });

    // ── Prompt 预览暗玻璃模态窗 ───────────────────────────────────────────
    if state.prompt_modal_open {
        render_prompt_preview_modal(ui.ctx(), api, state, elapsed);
    }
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
    let rect = Rect::from_min_size(ui.cursor().min, vec2(width, height));
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        palette::BG_GLASS_STRONG,
        palette::ICE_BLUE,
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
            let refresh_resp = action_pill_button(
                ui,
                Some(IconKind::RefreshSync),
                "",
                palette::ICE_BLUE,
                false,
                elapsed,
            );
            if refresh_resp.on_hover_text("刷新会话列表").clicked() {
                state.sessions_loading = true;
                api.fetch_sessions();
            }
        });
    });

    child.add_space(8.0);

    // 过滤输入框（暗墨玻璃输入槽）
    Frame::NONE
        .fill(palette::BG_INPUT)
        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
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

    // 排序切换胶囊收纳于深空内凹玻璃托盘：按时间 / 按标题 / 仅 v4
    let sort_slot = child.painter().add(Shape::Noop);
    let sort_inner = Frame::NONE
        .inner_margin(Margin::symmetric(4, 3))
        .show(&mut child, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for mode in SessionSortMode::ALL {
                    let active = state.session_sort == mode;
                    if mini_chip_button(ui, mode.label_zh(), active, palette::ICE_BLUE).clicked() {
                        state.session_sort = mode;
                    }
                }
                ui.add_space(6.0);
                // 「已归档」开关：切到归档箱看被归档的会话，可恢复
                if mini_chip_button(
                    ui,
                    "已归档",
                    state.show_archived,
                    palette::AMBER,
                )
                .on_hover_text("查看归档箱（归档的会话可以恢复）")
                .clicked()
                {
                    state.show_archived = !state.show_archived;
                    if state.show_archived {
                        state.sessions_loading = true;
                        api.fetch_archived_sessions();
                    } else {
                        state.sessions_loading = true;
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
        palette::ICE_BLUE,
    );

    child.add_space(6.0);

    // 会话计数与错误提示
    let source_sessions: &Vec<SessionMeta> = if state.show_archived {
        &state.archived_sessions
    } else {
        &state.sessions
    };
    let filtered = filter_and_sort_sessions(source_sessions, &state.session_filter, state.session_sort);
    child.horizontal(|ui| {
        ui.label(
            RichText::new(if state.show_archived {
                format!("归档箱 {} 条", filtered.len())
            } else {
                format!("共 {} 条会话", filtered.len())
            })
                .size(11.0)
                .color(palette::TEXT_MUTED),
        );
        if state.sessions_loading {
            ui.label(
                RichText::new("同步中...")
                    .size(11.0)
                    .color(palette::ICE_BLUE),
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

    // 可滚动会话列表
    let mut clicked_session: Option<(String, Option<String>)> = None;
    // 右键菜单选中的动作（循环里只收集，循环外统一落到 state）
    let mut row_action: Option<(String, SessionRowAction)> = None;
    // 「⋯」点开了哪个会话的菜单（只表示展开，不是最终动作）
    let mut more_menu_id: Option<String> = None;
    ScrollArea::vertical()
        .id_salt("chat_sessions_scroll")
        .auto_shrink([false; 2])
        .show(&mut child, |ui| {
            if filtered.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("暂无匹配会话")
                            .size(12.5)
                            .color(palette::TEXT_MUTED),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("点击上方「+ 新会话」或在输入框直接发送消息")
                            .size(11.0)
                            .color(palette::TEXT_MUTED),
                    );
                });
                return;
            }

            for meta in &filtered {
                let is_selected = state.selected_session_id.as_deref() == Some(meta.id.as_str());
                let is_running = state.streaming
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
                    ui, &title, &time_str, &badge, is_selected, is_running, elapsed,
                );
                if more_clicked {
                    more_menu_id = Some(meta.id.clone());
                }
                // ★ 右键菜单：归档 / 删除。会话是主人自己的东西，两个动作都只发本地请求。
                let mut picked: Option<SessionRowAction> = None;
                let _ = row_resp.context_menu(|ui| {
                    ui.set_min_width(120.0);
                    if ui.button("归档").clicked() {
                        picked = Some(SessionRowAction::Archive);
                        ui.close_menu();
                    }
                    if ui.button("删除").clicked() {
                        picked = Some(SessionRowAction::Delete);
                        ui.close_menu();
                    }
                });
                if let Some(action) = picked {
                    row_action = Some((meta.id.clone(), action));
                }
                if row_resp.clicked() {
                    clicked_session = Some((meta.id.clone(), Some(title)));
                }
                ui.add_space(5.0);
            }
        });

    // 循环里只收集，这里统一落到 state（避免借用 filtered 时改 state）
    if let Some(sid) = more_menu_id {
        state.session_menu_id = Some(sid);
    }
    if let Some((sid, action)) = row_action {
        state.pending_session_action = Some((sid, action));
    }

    if let Some((sid, title)) = clicked_session {
        if state.selected_session_id.as_deref() != Some(sid.as_str()) {
            state.selected_session_id = Some(sid.clone());
            state.selected_session_title = title;
            state.step_limit_banner = None;
            state.frames_loading = true;
            state.frames_error = None;
            state.last_cache_telemetry = None;
            state.engine_snapshot = None;
            state.engine_loading = true;
            api.fetch_session_frames(sid.clone(), 300);
            api.fetch_harness_engine(sid);
        }
    }

    // ── 「⋯」浮层菜单：归档 / 删除 ──
    if let Some(menu_id) = state.session_menu_id.clone() {
        let mut picked: Option<SessionRowAction> = None;
        let mut close = false;
        let in_archive = state.show_archived;
        egui::Window::new("sess_more_menu")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(glass_popup_frame())
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.set_min_width(150.0);
                ui.label(
                    RichText::new(truncate_chars(&format!("会话 {}", short_id(&menu_id)), 22))
                        .size(11.0)
                        .color(palette::TEXT_MUTED),
                );
                ui.add_space(8.0);
                if in_archive {
                    // 归档箱里：恢复（挪回去）+ 删除（彻底删）
                    if popup_menu_item(ui, "恢复", palette::NEON_CYAN).clicked() {
                        picked = Some(SessionRowAction::Restore);
                    }
                    ui.add_space(3.0);
                    if popup_menu_item(ui, "删除", palette::AMBER).clicked() {
                        picked = Some(SessionRowAction::Delete);
                    }
                } else {
                    if popup_menu_item(ui, "归档", palette::ICE_BLUE).clicked() {
                        picked = Some(SessionRowAction::Archive);
                    }
                    ui.add_space(3.0);
                    if popup_menu_item(ui, "删除", palette::AMBER).clicked() {
                        picked = Some(SessionRowAction::Delete);
                    }
                }
                ui.add_space(6.0);
                if popup_menu_item(ui, "取消", palette::TEXT_MUTED).clicked() {
                    close = true;
                }
            });
        if let Some(action) = picked {
            state.session_menu_id = None;
            state.pending_session_action = Some((menu_id, action));
        } else if close {
            state.session_menu_id = None;
        }
    }

    // ── 归档 / 删除的确认浮层（玻璃风格，跟主界面一套皮肤）──
    if let Some((pending_id, action)) = state.pending_session_action.clone() {
        let mut decision: Option<bool> = None;
        // 恢复是「往回挪」的安全操作，不需要确认 —— 直接做
        if action == SessionRowAction::Restore {
            api.restore_session(pending_id.clone());
            state.pending_session_action = None;
            return;
        }
        let archived_mode = state.show_archived;
        let (title, accent, body, warn) = match action {
            SessionRowAction::Archive => (
                "归档会话",
                palette::ICE_BLUE,
                format!("把「{}」归档？", short_id(&pending_id)),
                "归档后不在列表显示，文件挪到 sessions-archive，以后可以恢复。".to_string(),
            ),
            SessionRowAction::Restore => (
                "恢复会话",
                palette::NEON_CYAN,
                String::new(),
                String::new(),
            ),
            SessionRowAction::Delete => (
                if archived_mode { "删除归档会话" } else { "删除会话" },
                palette::AMBER,
                format!("彻底删除「{}」？", short_id(&pending_id)),
                if archived_mode {
                    "不可恢复：会从归档箱里彻底删掉（帧 + 索引全部消失）。".to_string()
                } else {
                    "不可恢复：整个会话目录（帧 + 索引）都会被删掉。".to_string()
                },
            ),
        };
        egui::Window::new("sess_confirm")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .frame(glass_popup_frame())
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ui.ctx(), |ui| {
                ui.set_max_width(340.0);
                // 标题：带左侧强调竖条，跟会话行的选中条呼应
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(3.0, 16.0), Sense::hover());
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(2), accent);
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(title)
                            .size(15.0)
                            .strong()
                            .color(palette::STARLIGHT),
                    );
                });
                ui.add_space(10.0);
                ui.label(RichText::new(body).size(12.5).color(palette::TEXT_PRIMARY));
                ui.add_space(6.0);
                ui.label(RichText::new(warn).size(11.5).color(palette::TEXT_MUTED));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if popup_menu_item(ui, "确认", accent).clicked() {
                        decision = Some(true);
                    }
                    ui.add_space(8.0);
                    if popup_menu_item(ui, "取消", palette::TEXT_MUTED).clicked() {
                        decision = Some(false);
                    }
                });
            });
        if let Some(ok) = decision {
            if ok {
                match action {
                    SessionRowAction::Archive => api.archive_session(pending_id.clone()),
                    SessionRowAction::Delete => api.delete_session(pending_id.clone()),
                    SessionRowAction::Restore => api.restore_session(pending_id.clone()),
                }
            }
            state.pending_session_action = None;
        }
    }

    ui.allocate_rect(rect, Sense::hover());
}

/// 浮层通用玻璃底：深色玻璃 + 冰蓝描边 + 大圆角。
/// ★ 别用 egui 默认 Window 皮肤 —— 那是系统灰，跟这套深空玻璃完全不搭。
fn glass_popup_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(palette::BG_GLASS_STRONG)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::new(1.0_f32, palette::BORDER_GLOW))
        .inner_margin(Margin::symmetric(16, 14))
}

/// 浮层里的一行菜单项：hover 有玻璃高光，文字用主题色。
fn popup_menu_item(ui: &mut Ui, label: &str, accent: Color32) -> egui::Response {
    let w = ui.available_width().max(90.0);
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
                palette::with_alpha(palette::BG_GLASS_HOVER, (220.0 * hov) as u8),
            );
        }
        p.text(
            pos2(rect.left() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            if resp.hovered() { palette::STARLIGHT } else { accent },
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
    let w = ui.available_width().max(120.0);
    let h = 52.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    // 「⋯」热区：右下角，独立 id —— 否则点它会连带触发整行的「选中会话」。
    let more_rect = Rect::from_center_size(
        pos2(rect.right() - 17.0, rect.top() + 17.0),
        vec2(22.0, 20.0),
    );
    let more_resp = ui.interact(more_rect, resp.id.with("sess_more"), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }

    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("sess_hov"), resp.hovered(), 0.14);
    let sel = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("sess_sel"), selected, 0.18);

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(11);
        let fill = if sel > 0.04 {
            palette::mix_color(palette::BG_GLASS_ACTIVE, palette::ICE_BLUE, 0.17 * sel + 0.05 * hov, 232)
        } else {
            palette::mix_color(palette::BG_CARD, palette::BG_GLASS_HOVER, hov, (172.0 + 52.0 * hov) as u8)
        };
        let stroke_col = if sel > 0.04 {
            palette::with_alpha(palette::ICE_BLUE, (95.0 + 105.0 * sel + 20.0 * hov).min(235.0) as u8)
        } else {
            palette::mix_color(palette::BORDER_SUBTLE, palette::ICE_BLUE, 0.45 * hov, (80.0 + 60.0 * hov) as u8)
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
                palette::with_alpha(palette::ICE_BLUE, (65.0 * sel) as u8),
            );
            p.rect_filled(bar, CornerRadius::same(2), palette::with_alpha(palette::ICE_BLUE, (240.0 * sel) as u8));
            paint_fading_hairline(
                p,
                rect.left() + 10.0,
                rect.right() - 10.0,
                rect.top() + 1.0,
                1.0,
                palette::with_alpha(palette::STARLIGHT, (52.0 * sel) as u8),
            );
        }

        // 标题行
        let title_trimmed = truncate_chars(title, 20);
        p.text(
            pos2(rect.left() + 11.0, rect.top() + 10.0),
            Align2::LEFT_TOP,
            title_trimmed,
            FontId::proportional(12.5),
            if selected {
                palette::STARLIGHT
            } else {
                palette::TEXT_PRIMARY
            },
        );

        // 运行中呼吸光点
        // ★ 它和「⋯」抢同一个角落（都在右上）。规则：鼠标没过来时显示状态光点，
        //   一 hover 就让位给操作按钮 —— 没鼠标时看状态，有鼠标时能操作。
        if running && hov < 0.25 {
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
            palette::TEXT_MUTED,
        );

        let badge_galley = p.layout_no_wrap(
            badge.to_string(),
            FontId::proportional(10.0),
            if selected {
                palette::ICE_BLUE
            } else {
                palette::TEXT_SECONDARY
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
            palette::with_alpha(palette::BG_INPUT, 210),
        );
        p.rect_stroke(
            brect,
            CornerRadius::same(8),
            Stroke::new(
                0.8_f32,
                if selected {
                    palette::with_alpha(palette::ICE_BLUE, 120)
                } else {
                    palette::BORDER_GLASS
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
                palette::ICE_BLUE
            } else {
                palette::TEXT_SECONDARY
            },
        );
    }

    // ── 「⋯」按钮：整行 hover 或鼠标落在按钮上才浮现 ──
    // ★ 跟 EAC 那套手感一致：平时不占版面，鼠标过来才出现，不打扰读标题。
    let more_hov = ui
        .ctx()
        .animate_bool_with_time(more_resp.id.with("sess_more_hov"), more_resp.hovered(), 0.12);
    let more_vis = hov.max(more_hov);
    if ui.is_rect_visible(rect) && more_vis > 0.06 {
        let p = ui.painter();
        let c = more_rect.center();
        p.circle_filled(
            c,
            10.0,
            palette::with_alpha(palette::BG_GLASS_HOVER, (218.0 * more_vis) as u8),
        );
        p.circle_stroke(
            c,
            10.0,
            Stroke::new(
                1.0_f32,
                palette::with_alpha(palette::BORDER_GLOW, (175.0 * more_vis) as u8),
            ),
        );
        let dot = palette::with_alpha(
            if more_resp.hovered() {
                palette::STARLIGHT
            } else {
                palette::TEXT_SECONDARY
            },
            (255.0 * more_vis) as u8,
        );
        for i in -1..=1 {
            p.circle_filled(pos2(c.x + i as f32 * 4.4, c.y), 1.5, dot);
        }
    }
    if more_resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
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
    let rect = Rect::from_min_size(ui.cursor().min, vec2(width, height));
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        palette::BG_GLASS,
        palette::NEON_CYAN,
        true,
    );

    let inner = rect.shrink(12.0);
    let top_bar_h = 46.0_f32;
    let dock_h = 178.0_f32;
    let stream_h = (inner.height() - top_bar_h - dock_h - 16.0).max(160.0);

    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );

    // ── 1. 中栏顶部操作条 ───────────────────────────────────────────────────
    let top_rect = Rect::from_min_size(child.cursor().min, vec2(inner.width(), top_bar_h));
    paint_glass_panel(
        child.painter(),
        top_rect,
        11.0,
        palette::BG_GLASS_STRONG,
        palette::ICE_BLUE,
        false,
    );
    {
        let mut top_ui = child.new_child(
            egui::UiBuilder::new()
                .max_rect(top_rect.shrink2(vec2(12.0, 6.0)))
                .layout(Layout::left_to_right(Align::Center)),
        );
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
            RichText::new(truncate_chars(&title, 26))
                .size(14.0)
                .strong()
                .color(palette::STARLIGHT),
        );

        top_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // 模型状态徽章（优先显示会话已选模型）
            let chosen_model = state
                .selected_model
                .as_deref()
                .filter(|s| !s.trim().is_empty());
            let (model_label, model_col, pulse) = match health {
                Some(h) if h.llm_usable.unwrap_or(h.llm_ready.unwrap_or(false)) => (
                    truncate_chars(
                        chosen_model.or(h.model.as_deref()).unwrap_or("LLM 就绪"),
                        20,
                    ),
                    palette::NEON_CYAN,
                    state.streaming,
                ),
                Some(h) => (
                    truncate_chars(
                        chosen_model.or(h.model.as_deref()).unwrap_or("模型未就绪"),
                        20,
                    ),
                    palette::AMBER,
                    false,
                ),
                None => (
                    chosen_model
                        .map(|m| truncate_chars(m, 20))
                        .unwrap_or_else(|| "等待 Core".to_string()),
                    palette::TEXT_MUTED,
                    false,
                ),
            };
            status_beacon(ui, &model_label, model_col, pulse, elapsed);

            // 99% 前缀缓存实时快览微徽章（有遥测数据时直接呈现在顶栏）
            if let Some(cache) = state.active_cache_snapshot() {
                let ratio = cache.effective_cache_ratio().clamp(0.0, 1.0);
                let c_col = cache_ratio_color(ratio);
                let pct = (ratio * 100.0).round() as u32;
                let lock_tag = if cache.prefix_stable { "锁定" } else { "重建" };
                status_beacon(
                    ui,
                    &format!("缓存 {pct}% · {lock_tag}"),
                    c_col,
                    cache.prefix_stable && ratio >= 0.85,
                    elapsed,
                );
            }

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
                palette::VIOLET,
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
                if state.frames_loading {
                    ui.add_space(28.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("正在从内核高速加载历史会话帧...")
                                .size(13.0)
                                .color(palette::ICE_BLUE),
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
                    for (idx, entry) in state.messages.iter_mut().enumerate() {
                        render_chat_entry(ui, idx, entry, elapsed);
                        ui.add_space(10.0);
                    }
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
                        palette::NEON_CYAN,
                        (38.0 + 22.0 * breath) as u8,
                    );
                    paint_radial_glow(
                        ui.painter(),
                        orb_rect.center(),
                        22.0 + breath * 5.0,
                        palette::ICE_BLUE,
                        (44.0 + 18.0 * breath) as u8,
                    );
                    paint_icon(
                        ui.painter(),
                        orb_rect.center(),
                        40.0,
                        IconKind::BrandOrb,
                        palette::NEON_CYAN,
                        elapsed,
                    );

                    ui.add_space(10.0);
                    ui.label(
                        RichText::new("AgentSoul v4 原生流式对话台")
                            .size(18.0)
                            .strong()
                            .color(palette::STARLIGHT),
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
                            .color(palette::TEXT_SECONDARY),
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
                        palette::mix_color(palette::BORDER_GLASS, palette::NEON_CYAN, 0.35, 110),
                    );
                    ui.add_space(14.0);

                    ui.label(
                        RichText::new("快速开始 · 点击任一灵感胶囊即刻对话")
                            .size(11.0)
                            .color(palette::TEXT_MUTED),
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
                            .color(palette::TEXT_MUTED),
                    );
                });
            });

        let rect = hero_inner.response.rect;
        paint_glass_panel_into_slot(
            ui.painter(),
            hero_slot,
            rect,
            18.0,
            palette::BG_GLASS_STRONG,
            palette::NEON_CYAN,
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
            palette::BG_CARD,
            accent,
            0.05 + 0.11 * hov,
            (204.0 + 30.0 * hov) as u8,
        );
        let border = palette::mix_color(
            palette::BORDER_GLASS,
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
                palette::mix_color(palette::STARLIGHT, accent, 0.45, (115.0 * hov) as u8),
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
            palette::mix_color(palette::TEXT_PRIMARY, palette::STARLIGHT, hov, 255),
        );
        p.text(
            pos2(rect.left() + 46.0, rect.bottom() - 9.0),
            Align2::LEFT_BOTTOM,
            subtitle,
            FontId::proportional(10.5),
            palette::TEXT_MUTED,
        );

        // 右侧矢量箭头（悬停时微微右移 + 亮起）
        let arrow_c = pos2(rect.right() - 18.0 + hov * 2.5, rect.center().y);
        paint_icon(
            p,
            arrow_c,
            12.0,
            IconKind::ChevronRight,
            palette::mix_color(palette::TEXT_MUTED, accent, 0.35 + 0.65 * hov, 255),
            elapsed,
        );
    }

    resp
}

fn render_chat_entry(ui: &mut Ui, idx: usize, entry: &mut ChatEntry, elapsed: f32) {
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
                    palette::ICE_BLUE
                };
                let bg = if *is_steer {
                    palette::mix_color(palette::BG_ELEVATED, palette::AMBER, 0.16, 232)
                } else {
                    palette::mix_color(palette::BG_ELEVATED, palette::AURORA_INDIGO, 0.24, 234)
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
                                                .color(palette::TEXT_MUTED),
                                        );
                                    }
                                });
                                ui.add_space(4.0);
                            }
                            ui.label(
                                RichText::new(text.as_str())
                                    .size(13.2)
                                    .color(palette::STARLIGHT),
                            );

                            // ── 消息里附带的图片（双击放大）──
                            // 纹理按内容 id 缓存在 ctx 里，避免每帧重解码
                            if !images.is_empty() {
                                ui.add_space(6.0);
                                for im in images.iter() {
                                    let cache_id = egui::Id::new((
                                        "chat_img_cache",
                                        im.data.len(),
                                        u64::from_str_radix(
                                            &im.data[..im.data.len().min(16)],
                                            36,
                                        )
                                        .unwrap_or(0),
                                    ));
                                    let Some(tex) =
                                        chat_image_texture(ui.ctx(), cache_id, &im.data)
                                    else {
                                        ui.label(
                                            RichText::new("(图片解码失败)")
                                                .size(11.0)
                                                .color(palette::AMBER),
                                        );
                                        continue;
                                    };
                                    let sz = tex.size_vec2();
                                    let max_w = (max_bubble_w * 0.62).max(120.0);
                                    let scale = (max_w / sz.x.max(1.0))
                                        .min(220.0 / sz.y.max(1.0))
                                        .min(1.0);
                                    let disp = vec2(
                                        (sz.x * scale).max(48.0),
                                        (sz.y * scale).max(48.0),
                                    );
                                    let (r, resp) =
                                        ui.allocate_exact_size(disp, Sense::click());
                                    ui.painter().rect_filled(
                                        r,
                                        CornerRadius::same(8),
                                        palette::BG_INPUT,
                                    );
                                    ui.painter().image(
                                        tex.id(),
                                        r,
                                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                        Color32::WHITE,
                                    );
                                    ui.painter().rect_stroke(
                                        r,
                                        CornerRadius::same(8),
                                        Stroke::new(1.0_f32, palette::BORDER_GLOW),
                                        StrokeKind::Inside,
                                    );
                                    if resp.on_hover_text("双击放大").double_clicked() {
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                egui::Id::new("chat_preview_tex"),
                                                tex.clone(),
                                            );
                                            d.insert_temp(
                                                egui::Id::new("chat_preview_size"),
                                                sz,
                                            );
                                            d.insert_temp(
                                                egui::Id::new("chat_preview_on"),
                                                true,
                                            );
                                        });
                                    }
                                    ui.add_space(4.0);
                                }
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
                            palette::ICE_BLUE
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
                                .color(palette::NEON_CYAN),
                        );
                        if *streaming {
                            mini_tag(ui, "流式生成中", palette::NEON_CYAN);
                        }
                        if let Some(ts) = time.as_deref() {
                            ui.label(
                                RichText::new(ts)
                                    .size(10.5)
                                    .color(palette::TEXT_MUTED),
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
                                    .color(palette::TEXT_MUTED),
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
                palette::ICE_BLUE
            };
            let fill = palette::mix_color(palette::BG_CARD, accent, 0.045, 232);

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
            let bg = palette::mix_color(palette::BG_CARD, status_col, 0.055, 224);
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
                            palette::ICE_BLUE,
                            elapsed,
                        );

                        ui.label(
                            RichText::new(name.as_str())
                                .size(12.0)
                                .monospace()
                                .strong()
                                .color(palette::STARLIGHT),
                        );
                        mini_tag(ui, status_label, status_col);
                        if *parallel {
                            mini_tag(ui, "并发", palette::VIOLET);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(if *expanded { "收起" } else { "展开详情" })
                                    .size(11.0)
                                    .color(palette::TEXT_MUTED),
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
                                    .color(palette::TEXT_MUTED),
                            );
                            ui.add_space(3.0);
                            Frame::NONE
                                .fill(palette::CODE_SURFACE)
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    palette::with_alpha(palette::ICE_BLUE, 76),
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 7))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(args_summary.as_str())
                                            .size(11.2)
                                            .monospace()
                                            .color(palette::TEXT_SECONDARY),
                                    );
                                });
                        }
                        if let Some(res_txt) = result_summary.as_deref() {
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("工具返回")
                                    .size(10.5)
                                    .color(palette::TEXT_MUTED),
                            );
                            ui.add_space(3.0);
                            Frame::NONE
                                .fill(palette::CODE_SURFACE)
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
                                        .color(palette::TEXT_PRIMARY),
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
            let bg = palette::mix_color(palette::BG_CARD, palette::VIOLET, 0.14, 218);
            let bd = palette::with_alpha(palette::VIOLET, 130);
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
                            palette::VIOLET,
                            elapsed,
                        );
                        ui.label(
                            RichText::new("HMM 主动联想推送")
                                .size(11.5)
                                .strong()
                                .color(palette::VIOLET),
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
                                    .color(palette::TEXT_MUTED),
                            );
                        }
                    });
                    if !snippet.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(truncate_chars(snippet, 220))
                                .size(12.0)
                                .color(palette::TEXT_PRIMARY),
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
                    .color(palette::ICE_BLUE),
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
                    .color(palette::STARLIGHT),
            );
            let y = ui.cursor().min.y;
            let x0 = ui.cursor().min.x;
            paint_fading_hairline(
                ui.painter(),
                x0,
                x0 + ui.available_width().min(320.0),
                y,
                1.0,
                palette::with_alpha(palette::ICE_BLUE, 72),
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
                    .color(palette::STARLIGHT),
            );
            let y = ui.cursor().min.y;
            let x0 = ui.cursor().min.x;
            paint_fading_hairline(
                ui.painter(),
                x0,
                x0 + ui.available_width().min(380.0),
                y,
                1.1,
                palette::with_alpha(palette::NEON_CYAN, 96),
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
                    ui.label(build_inline_markdown_job(quote, 12.6, palette::TEXT_SECONDARY));
                });
            let qr = q_inner.response.rect;
            ui.painter().set(
                q_slot,
                Shape::Vec(vec![
                    Shape::rect_filled(
                        qr,
                        CornerRadius::same(7),
                        palette::with_alpha(palette::BG_INPUT, 155),
                    ),
                    Shape::rect_filled(
                        Rect::from_min_size(
                            pos2(qr.left() + 2.0, qr.top() + 3.0),
                            vec2(2.5, (qr.height() - 6.0).max(4.0)),
                        ),
                        CornerRadius::same(2),
                        palette::with_alpha(palette::NEON_CYAN, 195),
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
                    .circle_filled(c, 3.8, palette::with_alpha(palette::NEON_CYAN, 42));
                ui.painter().circle_filled(c, 2.2, palette::NEON_CYAN);
                ui.label(build_inline_markdown_job(item, 13.0, palette::TEXT_PRIMARY));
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
                        .color(palette::ICE_BLUE),
                );
                ui.label(build_inline_markdown_job(
                    item_body,
                    13.0,
                    palette::TEXT_PRIMARY,
                ));
            });
            ui.add_space(2.0);
            continue;
        }

        // 普通段落（支持行内 `code` 与 **加粗**）
        ui.label(build_inline_markdown_job(
            raw_line,
            13.0,
            palette::TEXT_PRIMARY,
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
    let mut job = LayoutJob::default();
    let normal_fmt = TextFormat {
        font_id: FontId::proportional(font_size),
        color: base_color,
        ..Default::default()
    };
    let bold_fmt = TextFormat {
        font_id: FontId::proportional(font_size + 0.2),
        color: palette::STARLIGHT,
        ..Default::default()
    };
    let code_fmt = TextFormat {
        font_id: FontId::monospace((font_size - 1.0).max(10.5)),
        color: palette::ICE_BLUE,
        background: palette::with_alpha(palette::CODE_SURFACE, 235),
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
    ui.add_space(5.0);
    let copy_id = Id::new(("chat_md_code_copied", entry_idx, block_idx));
    let copied_until: f32 = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(copy_id).unwrap_or(-1.0));
    let is_copied = elapsed < copied_until;

    Frame::NONE
        .fill(palette::CODE_SURFACE)
        .stroke(Stroke::new(
            1.0_f32,
            palette::with_alpha(palette::ICE_BLUE, 92),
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
                        .color(palette::ICE_BLUE),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if mini_chip_button(
                        ui,
                        if is_copied { "已复制" } else { "复制代码" },
                        is_copied,
                        if is_copied {
                            palette::NEON_CYAN
                        } else {
                            palette::ICE_BLUE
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
                palette::with_alpha(palette::ICE_BLUE, 56),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(code)
                    .size(11.6)
                    .monospace()
                    .color(palette::STARLIGHT),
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
    let bg = palette::mix_color(palette::BG_INPUT, palette::VIOLET, 0.08, 220);
    let bd = palette::with_alpha(palette::VIOLET, 88);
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
                    palette::VIOLET,
                    elapsed,
                );
                ui.label(
                    RichText::new("深度思考 / 推理过程")
                        .size(11.5)
                        .strong()
                        .color(palette::VIOLET),
                );
                let char_count = reasoning.chars().count();
                ui.label(
                    RichText::new(format!("({char_count} 字)"))
                        .size(10.5)
                        .color(palette::TEXT_MUTED),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(if *open { "收起" } else { "展开" })
                            .size(10.5)
                            .color(palette::TEXT_SECONDARY),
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
                        .color(palette::TEXT_SECONDARY),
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
    let (accent, icon) = match kind {
        NoticeKind::Info => (palette::ICE_BLUE, IconKind::Sparkles),
        NoticeKind::Warn => (palette::AMBER, IconKind::Warn),
        NoticeKind::Error => (palette::SOFT_RED, IconKind::Error),
        NoticeKind::Success => (palette::NEON_CYAN, IconKind::Check),
    };
    let bg = palette::mix_color(palette::BG_CARD, accent, 0.11, 215);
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
                        .color(palette::TEXT_SECONDARY),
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
    let mut picked: Option<Option<u32>> = None;
    let bg = palette::mix_color(palette::BG_ELEVATED, palette::AMBER, 0.16, 236);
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
                    .color(palette::TEXT_PRIMARY),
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
    let dock_accent = if state.streaming {
        palette::AMBER
    } else {
        palette::ICE_BLUE
    };
    paint_glass_panel(
        ui.painter(),
        dock_rect,
        14.0,
        palette::BG_GLASS_STRONG,
        dock_accent,
        true,
    );

    let mut dock_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(dock_rect.shrink2(vec2(14.0, 9.0)))
            .layout(Layout::top_down(Align::Min)),
    );

    // ── 第 1 行：模型选择胶囊（按供应商分组下拉）+ 5 档思考强度药丸组 ─────────
    let mut model_btn_rect = Rect::NOTHING;
    let mut effort_changed = false;
    dock_ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let current_model_text = state
            .selected_model
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|m| truncate_chars(m, 20))
            .unwrap_or_else(|| {
                if state.models_loading {
                    "加载模型...".to_string()
                } else {
                    "选择模型".to_string()
                }
            });
        let model_btn = action_pill_button(
            ui,
            Some(IconKind::Layers),
            &current_model_text,
            if state.model_picker_open {
                palette::NEON_CYAN
            } else {
                palette::ICE_BLUE
            },
            state.model_picker_open,
            elapsed,
        );
        model_btn_rect = model_btn.rect;
        if model_btn
            .on_hover_text("切换当前会话模型（按供应商分组，实时生效）")
            .clicked()
        {
            state.model_picker_open = !state.model_picker_open;
            if state.model_picker_open && state.selectable_models.is_none() && !state.models_loading
            {
                state.models_loading = true;
                api.fetch_models();
            }
        }

        // 5 档思考强度药丸组（内凹暗玻璃托盘：关闭 / 轻 / 均 / 深 / 极）
        ui.label(
            RichText::new("思考强度")
                .size(10.8)
                .color(palette::TEXT_MUTED),
        );
        let eff_slot = ui.painter().add(Shape::Noop);
        let eff_inner = Frame::NONE
            .inner_margin(Margin::symmetric(3, 2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (code, label) in REASONING_EFFORT_OPTIONS {
                        let active = state.reasoning_effort.eq_ignore_ascii_case(code);
                        let acc = match code {
                            "off" => palette::TEXT_SECONDARY,
                            "low" => palette::ICE_BLUE,
                            "medium" => palette::NEON_CYAN,
                            "high" => palette::VIOLET,
                            _ => palette::AMBER,
                        };
                        if mini_chip_button(ui, label, active, acc).clicked() && !active {
                            state.reasoning_effort = code.to_string();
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
            palette::VIOLET,
        );

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if state.model_switching {
                ui.label(
                    RichText::new("切换中...")
                        .size(10.5)
                        .color(palette::ICE_BLUE),
                );
            } else if let Some(prov) = state.selected_provider.as_deref().filter(|s| !s.is_empty())
            {
                ui.label(
                    RichText::new(truncate_chars(prov, 16))
                        .size(10.2)
                        .monospace()
                        .color(palette::TEXT_MUTED),
                );
            }
        });
    });

    if effort_changed {
        state.commit_session_model_change(api);
    }

    if state.model_picker_open {
        render_model_picker_popup(ui.ctx(), api, state, model_btn_rect, elapsed);
    }

    dock_ui.add_space(6.0);

    // ── 第 2 行：步数档位胶囊 + 流式实时步数与停止按钮 ──────────────────────
    dock_ui.horizontal(|ui| {
        ui.label(
            RichText::new("步数预算")
                .size(11.0)
                .color(palette::TEXT_MUTED),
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
                            palette::ICE_BLUE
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

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
        });
    });

    dock_ui.add_space(8.0);

    // 底行：宽敞圆润暗玻璃输入槽（聚焦时双层冰蓝柔和外晕）+ 发送 / 插话纠偏 主胶囊
    let input_id = Id::new("chat_composer_multiline_input");
    let has_focus = dock_ui.ctx().memory(|m| m.has_focus(input_id));
    let focus_anim = dock_ui
        .ctx()
        .animate_bool_with_time(input_id.with("focus_glow"), has_focus, 0.16);
    let mut trigger_submit = false;
    if has_focus {
        let shift_down = dock_ui.input(|i| i.modifiers.shift);
        if !shift_down && dock_ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            trigger_submit = true;
        }
    }

    let send_btn_w = 108.0_f32;
    let input_w = (dock_ui.available_width() - send_btn_w - 12.0).max(160.0);
    let input_h = (dock_ui.available_height()).clamp(56.0, 82.0);

    dock_ui.horizontal_top(|ui| {
        let box_rect = Rect::from_min_size(ui.cursor().min, vec2(input_w, input_h));
        let focus_col = if state.streaming {
            palette::AMBER
        } else {
            palette::ICE_BLUE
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

        let box_fill = palette::mix_color(palette::BG_INPUT, focus_col, 0.04 * focus_anim, 245);
        let box_bd = palette::mix_color(
            palette::BORDER_GLASS,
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
                palette::mix_color(palette::STARLIGHT, focus_col, 0.45, (112.0 * focus_anim) as u8),
            );
        }
        // ── Ctrl+V：先问系统要图片。剪贴板里是位图时 egui 的 TextEdit 收不到事件，
        //    所以必须在这里自己拦一道；是纯文本时这里读不到图，照常让 TextEdit 粘文字。
        // ★ Ctrl+V 贴图：走 Event::Paste，不是 key_pressed。
        //   实测这台机器 egui 收不到 Key 事件（Key 事件恒为 0、Ctrl 状态还会粘住），
        //   但**文字粘贴是正常的** —— 说明 winit 的 Paste 通道是通的。所以监听 Paste：
        //   剪贴板里是图就抓进来，是文字就什么也不做（照常让 TextEdit 自己粘文字）。
        let pasted_now = ui
            .ctx()
            .input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));

        // ★ 读剪贴板并挂进待发送列表（按钮和 Ctrl+V 共用）。
        //   注意：这台机器上 egui 收不到键盘事件（实测 Key 事件恒为 0，Ctrl 状态还会粘住），
        //   所以 Ctrl+V 这条路不可靠 —— 改成点按钮触发，不依赖任何快捷键。
        let mut grab_clipboard_image = |ctx: &egui::Context, state: &mut ChatPanelState| -> bool {
            if state.pending_images.len() >= 6 {
                return false;
            }
            match read_clipboard_image() {
                Some((mt, b64, png, [w, h])) => match make_paste_texture(ctx, &png) {
                    Some(tex) => {
                        state.pending_images.push(PendingImage {
                            media_type: mt,
                            data: b64,
                            thumb: tex,
                            thumb_size: [w, h],
                        });
                        true
                    }
                    None => false,
                },
                None => false,
            }
        };

        // Ctrl+V 时先试着读图；读不到就算了，文字粘贴交给 TextEdit。
        // ★ 实测：剪贴板里是**图片**时 winit 根本不发 Paste 事件（只对文本发），
        //   所以上面这条对贴图基本无效 —— 真正兜底的是下面的轮询。
        if pasted_now && state.pending_images.len() < 6 {
            let _ = grab_clipboard_image(ui.ctx(), state);
        }

        // ── Ctrl+V 贴图 ──
        // 按键状态直接问 Windows（egui 这条路上收不到 Key 事件）。
        // 只在窗口有焦点时才认，免得在别的程序里按 Ctrl+V 也往这儿塞图。
        // 用「上一帧按着、这一帧刚松开」做边沿触发，避免按住不放时连续贴同一张。
        let window_focused = ui.ctx().input(|i| i.focused);
        let held_now = window_focused && ctrl_v_physically_down();
        let just_pressed = held_now && !state.clip_watch_armed;
        state.clip_watch_armed = held_now;
        if just_pressed && state.pending_images.len() < 6 {
            let _ = grab_clipboard_image(ui.ctx(), state);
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
                    // 已贴好的图片：一排小缩略图，点右上角叉删掉
                    if !state.pending_images.is_empty() {
                        let mut remove_at: Option<usize> = None;
                        let mut preview_at: Option<usize> = None;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                            for (idx, img) in state.pending_images.iter().enumerate() {
                                let side = 44.0_f32;
                                let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
                                let p = ui.painter();
                                p.rect_filled(r, CornerRadius::same(8), palette::BG_INPUT);
                                p.rect_stroke(
                                    r,
                                    CornerRadius::same(8),
                                    Stroke::new(1.0_f32, palette::BORDER_GLOW),
                                    StrokeKind::Inside,
                                );
                                // 等比缩放贴进小方块
                                let [iw, ih] = img.thumb_size;
                                let scale = (side / iw.max(1) as f32).min(side / ih.max(1) as f32);
                                let dw = iw as f32 * scale;
                                let dh = ih as f32 * scale;
                                let dst = Rect::from_center_size(
                                    r.center(),
                                    vec2(dw.max(1.0), dh.max(1.0)),
                                );
                                p.image(
                                    img.thumb.id(),
                                    dst,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                                // 右上角删除叉
                                let xr = Rect::from_center_size(
                                    pos2(r.right() - 5.0, r.top() + 5.0),
                                    vec2(13.0, 13.0),
                                );
                                let x_resp = ui.interact(xr, resp.id.with(("del", idx)), Sense::click());
                                let xc = if x_resp.hovered() {
                                    palette::AMBER
                                } else {
                                    palette::with_alpha(palette::BG_DEEP, 220)
                                };
                                ui.painter().circle_filled(xr.center(), 6.5, xc);
                                ui.painter().text(
                                    xr.center(),
                                    Align2::CENTER_CENTER,
                                    "x",
                                    FontId::proportional(9.0),
                                    palette::STARLIGHT,
                                );
                                if x_resp.on_hover_text("移除这张图").clicked() {
                                    remove_at = Some(idx);
                                }
                                // 双击缩略图 → 放大预览
                                if resp.on_hover_text("双击放大").double_clicked() {
                                    preview_at = Some(idx);
                                }
                            }
                        });
                        if let Some(i) = preview_at {
                            state.preview_image = Some(i);
                        }
                        if let Some(i) = remove_at {
                            state.pending_images.remove(i);
                        }
                        ui.add_space(4.0);
                    }
                    let hint = if state.streaming {
                        "流式运行中: 输入内容按 Enter 即时插话纠偏 (Shift+Enter 换行)..."
                    } else {
                        "输入对话指令，按 Enter 发送，Shift+Enter 换行..."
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
            ui.add_space(9.0);
            let can_send = (!state.input_text.trim().is_empty() || !state.pending_images.is_empty())
                && !state.steer_busy;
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
            ui.add_space(5.0);
            ui.label(
                RichText::new("Shift+Enter 换行")
                    .size(10.0)
                    .color(palette::TEXT_MUTED),
            );
        });
    });

    if trigger_submit {
        state.trigger_send_or_steer(api);
    }

    // ── 双击对话里图片的放大预览 ──
    if ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new("chat_preview_on")))
        .unwrap_or(false)
    {
        let tex = ui
            .ctx()
            .data(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new("chat_preview_tex")));
        let sz = ui
            .ctx()
            .data(|d| d.get_temp::<egui::Vec2>(egui::Id::new("chat_preview_size")))
            .unwrap_or(vec2(400.0, 300.0));
        if let Some(tex) = tex {
            let mut close = false;
            let screen = ui.ctx().screen_rect();
            let max_w = (screen.width() * 0.85).max(200.0);
            let max_h = (screen.height() * 0.85).max(200.0);
            let scale = (max_w / sz.x.max(1.0)).min(max_h / sz.y.max(1.0)).min(1.0);
            let disp = vec2((sz.x * scale).max(80.0), (sz.y * scale).max(80.0));
            let frame = egui::Frame::NONE
                .fill(palette::BG_GLASS_STRONG)
                .corner_radius(CornerRadius::same(14))
                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLOW))
                .inner_margin(Margin::same(12));
            egui::Window::new("chat_image_preview")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .frame(frame)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("图片 · {:.0}×{:.0}", sz.x, sz.y))
                                .size(12.0)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("关闭").size(11.5).color(Color32::BLACK),
                                    )
                                    .small()
                                    .fill(Color32::from_gray(0xE0)),
                                )
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let (r, resp) = ui.allocate_exact_size(disp, Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if resp.clicked() {
                        close = true;
                    }
                });
            if close {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::new("chat_preview_on"), false);
                });
            }
        }
    }

    // ── 双击缩略图的放大预览 ──
    if let Some(idx) = state.preview_image {
        if idx < state.pending_images.len() {
            let mut close = false;
            let [w, h] = state.pending_images[idx].thumb_size;
            // 按屏幕大小收着点，别超出可视区
            let screen = ui.ctx().screen_rect();
            let max_w = (screen.width() * 0.8).max(200.0);
            let max_h = (screen.height() * 0.8).max(200.0);
            let scale = (max_w / w.max(1) as f32).min(max_h / h.max(1) as f32).min(1.0);
            let disp = vec2(
                (w as f32 * scale).max(80.0),
                (h as f32 * scale).max(80.0),
            );

            let frame = egui::Frame::NONE
                .fill(palette::BG_GLASS_STRONG)
                .corner_radius(CornerRadius::same(14))
                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLOW))
                .inner_margin(Margin::same(12));

            egui::Window::new("image_preview")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .frame(frame)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("待发送图片 · {w}×{h}"))
                                .size(12.0)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(egui::Button::new(
                                    RichText::new("关闭").size(11.5).color(Color32::BLACK),
                                )
                                .small()
                                .fill(Color32::from_gray(0xE0)))
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let (r, resp) = ui.allocate_exact_size(disp, Sense::hover());
                    ui.painter().image(
                        state.pending_images[idx].thumb.id(),
                        r,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    // 点图也关（跟大部分看图工具一致）
                    if resp.clicked() {
                        close = true;
                    }
                });

            // Esc 或点关闭 → 退出预览
            if close || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
                state.preview_image = None;
            }
        } else {
            state.preview_image = None;
        }
    }

    ui.allocate_rect(dock_rect, Sense::hover());
}

// ═════════════════════════════════════════════════════════════════════════════
// 右栏：实时体征 + 待你拍板 ask_user + 实时工具轨迹 (252px)
// ═════════════════════════════════════════════════════════════════════════════

fn render_right_telemetry_column(
    ui: &mut Ui,
    api: &ApiHub,
    state: &mut ChatPanelState,
    health: Option<&HealthResponse>,
    status: Option<&StatusResponse>,
    width: f32,
    height: f32,
    elapsed: f32,
) {
    let rect = Rect::from_min_size(ui.cursor().min, vec2(width, height));
    paint_glass_panel(
        ui.painter(),
        rect,
        14.0,
        palette::BG_GLASS_STRONG,
        palette::VIOLET,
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
            // ── 1. 实时体征卡 ───────────────────────────────────────────────
            let tp = active_palette();
            ui.horizontal(|ui| {
                render_section_title(ui, IconKind::VitalPulse, "实时体征", tp.accent_secondary, elapsed);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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

                    kv_row(ui, "模型", &truncate_chars(model, 20), palette::NEON_CYAN);
                    kv_row(
                        ui,
                        "思考强度",
                        reasoning_effort_label(&state.reasoning_effort),
                        palette::VIOLET,
                    );
                    kv_row(ui, "协议", proto, palette::ICE_BLUE);
                    kv_row(ui, "工具调用", &tool_cnt, palette::VIOLET);
                    kv_row(ui, "Node 内存", &node_mem, tp.text_primary);
                    kv_row(ui, "Rust 内核", &rust_mem, palette::AURORA_TEAL);
                    kv_row(ui, "实时会话", &sessions_cnt, tp.text_primary);
                });

            ui.add_space(11.0);

            // ── 1b. DSH 级 99% 前缀缓存仪表盘 ───────────────────────────────
            render_cache_telemetry_card(ui, state.active_cache_snapshot(), elapsed);

            ui.add_space(11.0);

            // ── 1c. 星枢 6 槽位实时水平堆叠能量条 ───────────────────────────
            render_six_slots_card(ui, state.active_six_slots(), elapsed);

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
                        palette::TEXT_SECONDARY
                    } else {
                        palette::AMBER
                    },
                    elapsed,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if mini_chip_button(ui, "刷新", false, palette::ICE_BLUE).clicked() {
                        state.questions_loading = true;
                        api.fetch_questions();
                    }
                });
            });
            ui.add_space(6.0);

            if state.open_questions.is_empty() {
                Frame::NONE
                    .fill(palette::with_alpha(palette::BG_CARD, 175))
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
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
                            .color(palette::TEXT_MUTED),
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
                        .fill(palette::mix_color(palette::BG_CARD, urgency_col, 0.10, 224))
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
                                            .color(palette::TEXT_MUTED),
                                    );
                                }
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(q.question.as_str())
                                    .size(12.0)
                                    .strong()
                                    .color(palette::STARLIGHT),
                            );
                            if !q.detail.is_empty() {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(truncate_chars(&q.detail, 120))
                                        .size(11.0)
                                        .color(palette::TEXT_SECONDARY),
                                );
                            }

                            let draft = state.question_drafts.entry(q.id.clone()).or_default();
                            if !q.options.is_empty() {
                                ui.add_space(5.0);
                                ui.horizontal_wrapped(|ui| {
                                    for opt in &q.options {
                                        if mini_chip_button(
                                            ui,
                                            &truncate_chars(opt, 18),
                                            draft == opt,
                                            palette::ICE_BLUE,
                                        )
                                        .clicked()
                                        {
                                            *draft = opt.clone();
                                        }
                                    }
                                });
                            }

                            ui.add_space(5.0);
                            Frame::NONE
                                .fill(palette::BG_INPUT)
                                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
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
                            let busy = state.answering_question_id.as_deref() == Some(q.id.as_str());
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
                palette::VIOLET,
                elapsed,
            );
            ui.add_space(6.0);
            if state.tool_trace.is_empty() {
                Frame::NONE
                    .fill(palette::with_alpha(palette::BG_CARD, 175))
                    .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("尚未记录工具调用")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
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
                        .fill(palette::with_alpha(palette::BG_CARD, 200))
                        .stroke(Stroke::new(1.0_f32, palette::BORDER_SUBTLE))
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
                                        .color(palette::TEXT_PRIMARY),
                                );
                            });
                            if !tr.summary.is_empty() {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(tr.summary.as_str())
                                        .size(10.5)
                                        .color(palette::TEXT_MUTED),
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
                Color32::from_rgba_unmultiplied(0x04, 0x06, 0x0C, 0xB8),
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
                palette::BG_GLASS_STRONG,
                palette::VIOLET,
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
                    palette::VIOLET,
                    elapsed,
                );
                ui.label(
                    RichText::new("系统提示词预览")
                        .size(16.0)
                        .strong()
                        .color(palette::STARLIGHT),
                );
                if let Some(p) = &state.prompt_preview {
                    mini_tag(ui, &format!("{} 字符", p.chars), palette::ICE_BLUE);
                    if let Some(sid) = p.session_id.as_deref() {
                        mini_tag(ui, &short_id(sid), palette::AURORA_TEAL);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action_pill_button(
                        ui,
                        Some(IconKind::Close),
                        "关闭",
                        palette::TEXT_SECONDARY,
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
                        palette::ICE_BLUE,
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
                .fill(palette::BG_INPUT)
                .stroke(Stroke::new(1.0_f32, palette::BORDER_GLASS))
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
                                        .color(palette::ICE_BLUE),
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
                                        .color(palette::TEXT_PRIMARY),
                                );
                            } else {
                                ui.label(
                                    RichText::new("暂无系统提示词内容")
                                        .size(12.5)
                                        .color(palette::TEXT_MUTED),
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
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
        paint_icon(ui.painter(), r.center(), 14.0, icon, accent, elapsed);
        ui.label(
            RichText::new(title)
                .size(12.5)
                .strong()
                .color(palette::STARLIGHT),
        );
    });
}

fn kv_row(ui: &mut Ui, key: &str, val: &str, val_col: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(11.0).color(palette::TEXT_MUTED));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(val).size(11.5).strong().color(val_col));
        });
    });
}

fn mini_tag(ui: &mut Ui, text: &str, color: Color32) {
    let bg = palette::mix_color(palette::BG_CARD, color, 0.16, 215);
    Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(0.8_f32, palette::with_alpha(color, 130)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(color));
        });
}

fn mini_chip_button(ui: &mut Ui, label: &str, active: bool, accent: Color32) -> egui::Response {
    let font = FontId::proportional(11.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), font, palette::TEXT_PRIMARY);
    let w = (galley.size().x + 16.0).ceil();
    let h = 22.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let hov = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("mchip_hov"), resp.hovered(), 0.14);
    let act = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("mchip_act"), active, 0.16);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let cr = CornerRadius::same(10);
        let fill = if act > 0.03 {
            palette::mix_color(palette::BG_GLASS_ACTIVE, accent, 0.22 * act + 0.05 * hov, 232)
        } else {
            palette::mix_color(palette::BG_CARD, palette::BG_GLASS_HOVER, hov, (176.0 + 48.0 * hov) as u8)
        };
        let border = if act > 0.03 {
            palette::with_alpha(accent, (110.0 + 95.0 * act) as u8)
        } else {
            palette::mix_color(palette::BORDER_GLASS, accent, 0.45 * hov, (118.0 + 55.0 * hov) as u8)
        };
        p.rect_filled(rect, cr, fill);
        p.rect_stroke(rect, cr, Stroke::new(1.0_f32, border), StrokeKind::Inside);
        let tc = palette::mix_color(
            palette::TEXT_SECONDARY,
            palette::STARLIGHT,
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
            let title_hit = s
                .title
                .as_deref()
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

fn display_session_title(meta: &SessionMeta) -> Option<String> {
    meta.title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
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
                if !txt.trim().is_empty() {
                    // 帧里的 images 还原成消息里的图（翻历史时也能看到自己发过什么）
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
                            thumb: None,
                            size: [0, 0],
                        })
                        .collect();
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
                if let Some(k) = f.kind.as_deref() {
                    if k.contains("huanqi") || k.contains("compact") || k.contains("steer") {
                        entries.push(ChatEntry::SystemNotice {
                            kind: NoticeKind::Info,
                            title: format!("会话事件: {k}"),
                            detail: truncate_chars(&f.content_text(), 220),
                        });
                    }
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
        "max" => "极",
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

    let mut picked: Option<(String, String)> = None;
    let mut close_clicked = false;
    let mut refresh_clicked = false;

    egui::Area::new(Id::new("chat_model_picker_popup"))
        .order(Order::Foreground)
        .fixed_pos(pop_rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_min_size(pop_rect.size());
            ui.set_max_size(pop_rect.size());

            paint_glass_panel(
                ui.painter(),
                pop_rect,
                14.0,
                palette::BG_GLASS_STRONG,
                palette::ICE_BLUE,
                true,
            );

            let tp = active_palette();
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
                            if mini_chip_button(ui, "关闭", false, palette::TEXT_SECONDARY).clicked()
                            {
                                close_clicked = true;
                            }
                            if mini_chip_button(ui, "刷新", state.models_loading, palette::ICE_BLUE)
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
                                        .color(palette::ICE_BLUE),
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
                                ui.horizontal(|ui| {
                                    let grp_name = if group.name.is_empty() {
                                        group.id.as_str()
                                    } else {
                                        group.name.as_str()
                                    };
                                    ui.label(
                                        RichText::new(grp_name)
                                            .size(11.5)
                                            .strong()
                                            .color(tp.accent_secondary),
                                    );
                                    if group.configured {
                                        mini_tag(ui, "已配置", palette::NEON_CYAN);
                                    } else {
                                        mini_tag(ui, "未配置", palette::TEXT_MUTED);
                                    }
                                });
                                ui.add_space(3.0);

                                for item in &group.models {
                                    let is_cur = state.selected_model.as_deref()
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
                                        } else if row_resp.hovered() {
                                            palette::mix_color(tp.bg_card, palette::ICE_BLUE, 0.12, 224)
                                        } else {
                                            palette::with_alpha(tp.bg_input, 175)
                                        };
                                        let bd = if is_cur {
                                            palette::with_alpha(palette::NEON_CYAN, 175)
                                        } else if row_resp.hovered() {
                                            palette::with_alpha(palette::ICE_BLUE, 130)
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
                                        p.text(
                                            pos2(row_rect.left() + 9.0, row_rect.center().y - 5.5),
                                            Align2::LEFT_CENTER,
                                            truncate_chars(disp, 24),
                                            FontId::proportional(11.8),
                                            if is_cur {
                                                tp.text_primary
                                            } else {
                                                tp.text_secondary
                                            },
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
                                        }
                                    }
                                    if row_resp.clicked() {
                                        picked = Some((item.provider.clone(), item.model.clone()));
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
    if let Some((provider, model)) = picked {
        state.selected_provider = if provider.is_empty() {
            None
        } else {
            Some(provider)
        };
        state.selected_model = Some(model);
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
        .unwrap_or(palette::ICE_BLUE);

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
                        mini_tag(ui, "等待遥测", tp.text_muted);
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("发送一轮对话后自动采样前缀缓存命中与锁态。")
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
            let Some(sb) = slots else {
                ui.label(
                    RichText::new("等待首帧六槽位 token 分布遥测")
                        .size(10.8)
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
