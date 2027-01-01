//! AuraBot 原生工坊（Soul 化 6 组 16 视图）状态机、脱敏数据模型与动作协议。
//!
//! 设计原则：
//! - 所有对外展示配置均对应 `PublicAurabotConfig` 脱敏结构（零明文 Token / ApiKey / Cookie）；
//! - 全部反序列化结构带 `#[serde(rename_all = "camelCase", default)]`，无缝兼容 Rust 原生微内核
//!   （`/api/aurabot/rust/api/*`）与 Node 兼容引擎返回形状；
//! - 严禁外跳外部浏览器动作，全功能在 AgentSoul 原生 8 主题工坊内闭环完成。

use crate::theme::ThemePalette;
use crate::ui_kit::IconKind;
use crate::ui_motion::SpringPool;
use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// 6 大功能分组。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AurabotGroup {
    CoreGateway,
    PersonaGroup,
    ModelMedia,
    SocialLife,
    ModulesSim,
    OpsSecurity,
}

impl AurabotGroup {
    pub const ALL: [Self; 6] = [
        Self::CoreGateway,
        Self::PersonaGroup,
        Self::ModelMedia,
        Self::SocialLife,
        Self::ModulesSim,
        Self::OpsSecurity,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::CoreGateway => "运行与连接",
            Self::PersonaGroup => "人格与群防",
            Self::ModelMedia => "模型与表达",
            Self::SocialLife => "社交与生活",
            Self::ModulesSim => "扩展与模拟",
            Self::OpsSecurity => "观测与安全",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::CoreGateway => IconKind::BrandOrb,
            Self::PersonaGroup => IconKind::Butterfly,
            Self::ModelMedia => IconKind::Sparkles,
            Self::SocialLife => IconKind::CeladonLeaf,
            Self::ModulesSim => IconKind::PluginCube,
            Self::OpsSecurity => IconKind::DualCoreShield,
        }
    }

    pub fn accent(self, tp: &ThemePalette) -> Color32 {
        match self {
            Self::CoreGateway => tp.accent_primary,
            Self::PersonaGroup => tp.accent_highlight,
            Self::ModelMedia => tp.accent_secondary,
            Self::SocialLife => tp.accent_warm,
            Self::ModulesSim => tp.semantic_info,
            Self::OpsSecurity => tp.semantic_ok,
        }
    }

    pub fn sections(self) -> &'static [AurabotSection] {
        match self {
            Self::CoreGateway => &[AurabotSection::Overview, AurabotSection::Gateway],
            Self::PersonaGroup => &[
                AurabotSection::Personas,
                AurabotSection::GroupTitleFilter,
                AurabotSection::AccessCommands,
            ],
            Self::ModelMedia => &[
                AurabotSection::ModelsVision,
                AurabotSection::VoiceAsr,
                AurabotSection::StickersImageGen,
            ],
            Self::SocialLife => &[
                AurabotSection::QzoneDiary,
                AurabotSection::ProactiveMood,
                AurabotSection::BiliSong,
            ],
            Self::ModulesSim => &[
                AurabotSection::ModulesCenter,
                AurabotSection::OfflineSimulator,
                AurabotSection::LocalSlots,
            ],
            Self::OpsSecurity => &[
                AurabotSection::LogsTranscript,
                AurabotSection::SecurityBackup,
            ],
        }
    }
}

/// 精确 6 组 16 视图枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AurabotSection {
    // 组 1：运行与连接
    Overview,
    Gateway,
    // 组 2：人格与群防
    Personas,
    GroupTitleFilter,
    AccessCommands,
    // 组 3：模型与表达
    ModelsVision,
    VoiceAsr,
    StickersImageGen,
    // 组 4：社交与生活
    QzoneDiary,
    ProactiveMood,
    BiliSong,
    // 组 5：扩展与模拟
    ModulesCenter,
    OfflineSimulator,
    LocalSlots,
    // 组 6：观测与安全
    LogsTranscript,
    SecurityBackup,
}

impl AurabotSection {
    pub const ALL: [Self; 16] = [
        Self::Overview,
        Self::Gateway,
        Self::Personas,
        Self::GroupTitleFilter,
        Self::AccessCommands,
        Self::ModelsVision,
        Self::VoiceAsr,
        Self::StickersImageGen,
        Self::QzoneDiary,
        Self::ProactiveMood,
        Self::BiliSong,
        Self::ModulesCenter,
        Self::OfflineSimulator,
        Self::LocalSlots,
        Self::LogsTranscript,
        Self::SecurityBackup,
    ];

    pub fn group(self) -> AurabotGroup {
        match self {
            Self::Overview | Self::Gateway => AurabotGroup::CoreGateway,
            Self::Personas | Self::GroupTitleFilter | Self::AccessCommands => {
                AurabotGroup::PersonaGroup
            }
            Self::ModelsVision | Self::VoiceAsr | Self::StickersImageGen => {
                AurabotGroup::ModelMedia
            }
            Self::QzoneDiary | Self::ProactiveMood | Self::BiliSong => AurabotGroup::SocialLife,
            Self::ModulesCenter | Self::OfflineSimulator | Self::LocalSlots => {
                AurabotGroup::ModulesSim
            }
            Self::LogsTranscript | Self::SecurityBackup => AurabotGroup::OpsSecurity,
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&s| s == self).unwrap_or(0)
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Overview => "总览仪盘",
            Self::Gateway => "网关与 QQ 身份",
            Self::Personas => "人格工坊",
            Self::GroupTitleFilter => "群聊与头衔防护",
            Self::AccessCommands => "权限与命令",
            Self::ModelsVision => "对话与识图模型",
            Self::VoiceAsr => "语音与 ASR",
            Self::StickersImageGen => "表情包与生图画廊",
            Self::QzoneDiary => "空间与互动",
            Self::ProactiveMood => "主动搭话与心情",
            Self::BiliSong => "B站与翻唱",
            Self::ModulesCenter => "模块中心",
            Self::OfflineSimulator => "离线模拟器",
            Self::LocalSlots => "本地槽位",
            Self::LogsTranscript => "实时日志与流水",
            Self::SecurityBackup => "安全与备份",
        }
    }

    pub fn subtitle_zh(self) -> &'static str {
        match self {
            Self::Overview => "全局运行态势、Token 用量与费用 KPI、会话与 Outbox 队列概览",
            Self::Gateway => "SnowLuma 启停附着、OneBot HTTP/WS 端点与 4 步通道打通联动",
            Self::Personas => "多节人格卡编辑、草稿保护与 ECHO 长期记忆规则提示",
            Self::GroupTitleFilter => "防刷屏、跨天静默窗口、追聊 engageSec 与鱼头衔双冷却锁",
            Self::AccessCommands => "主人 QQ、白名单会话与私聊全权 / 社交零本机执行安全隔离",
            Self::ModelsVision => "主对话模型、独立识图槽位、压缩水位线与峰谷省钱配置",
            Self::VoiceAsr => "多引擎 TTS 语音合成、语速音调参数与云端语音识别 (ASR)",
            Self::StickersImageGen => "表情包库检索、群生图分权冷却与高清大图 file:/// 发图管线",
            Self::QzoneDiary => "QQ 空间定时日记窗口、自动配图与好友动态互动策略",
            Self::ProactiveMood => "主动私聊出站治理档位、心情半衰期与 Waker 唤醒联动",
            Self::BiliSong => "B 站自动值守浏览配置（脱敏 Cookie 提示）与 AI 翻唱权限",
            Self::ModulesCenter => "内置与扩展功能模块启停、健康状态与一键热重载",
            Self::OfflineSimulator => {
                "本地沙盒推演：实时验证头衔过滤、群聊策略与 leak-guard 出站清洗"
            }
            Self::LocalSlots => "接管本机自托管 TTS / 生图 / 翻唱 / ASR 脚本槽位开关",
            Self::LogsTranscript => "按级别筛选脱敏运行日志与近期 QQ 聊天流水记录",
            Self::SecurityBackup => "编译期零密钥泄露校验、出站红线自检与配置快照一键导出",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            Self::Overview => IconKind::VitalPulse,
            Self::Gateway => IconKind::FederationMesh,
            Self::Personas => IconKind::Butterfly,
            Self::GroupTitleFilter => IconKind::ArkShield,
            Self::AccessCommands => IconKind::Lock,
            Self::ModelsVision => IconKind::EyeDejaVu,
            Self::VoiceAsr => IconKind::VoiceWave,
            Self::StickersImageGen => IconKind::Sparkles,
            Self::QzoneDiary => IconKind::InkLedger,
            Self::ProactiveMood => IconKind::MoonGlass,
            Self::BiliSong => IconKind::Play,
            Self::ModulesCenter => IconKind::PluginCube,
            Self::OfflineSimulator => IconKind::SearchEcho,
            Self::LocalSlots => IconKind::Layers,
            Self::LogsTranscript => IconKind::CommitteeGroup,
            Self::SecurityBackup => IconKind::DualCoreShield,
        }
    }
}

/// 日志级别筛选枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevelFilter {
    All,
    Info,
    Warn,
    Error,
}

impl LogLevelFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Info, Self::Warn, Self::Error];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Info => "信息",
            Self::Warn => "警告",
            Self::Error => "错误",
        }
    }

    pub fn matches(self, line: &str) -> bool {
        let lower = line.to_ascii_lowercase();
        match self {
            Self::All => true,
            Self::Error => {
                lower.contains("error")
                    || lower.contains("err]")
                    || lower.contains("失败")
                    || lower.contains("异常")
            }
            Self::Warn => {
                lower.contains("warn") || lower.contains("警告") || lower.contains("冷却")
            }
            Self::Info => !Self::Error.matches(line) && !Self::Warn.matches(line),
        }
    }
}

/// ── 脱敏 API 数据模型（与 `agent-soul-aurabot` / Core 代理完全对齐） ──

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TitleFilterStatsView {
    pub blocked: u64,
    pub allowed_at: u64,
    pub cached_entries: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotUsageSummaryView {
    pub total_calls: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
    pub total_tokens: u64,
    pub total_cost_usd: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotUsageView {
    pub today: AurabotUsageSummaryView,
    pub last_7d: AurabotUsageSummaryView,
    pub last_30d: AurabotUsageSummaryView,
    /// 兼容顶层 `summary` 汇总字段（仅当分段窗口缺失时兜底）。
    pub summary: AurabotUsageSummaryView,
    /// 是否由后端明确返回了 `today / last7d / last30d` 分窗数据。
    #[serde(skip)]
    pub has_window_breakdown: bool,
}

impl AurabotUsageView {
    pub fn effective_today(&self) -> &AurabotUsageSummaryView {
        if self.has_window_breakdown || self.today.total_calls > 0 || self.summary.total_calls == 0
        {
            &self.today
        } else {
            &self.summary
        }
    }

    pub fn effective_7d(&self) -> &AurabotUsageSummaryView {
        if self.has_window_breakdown
            || self.last_7d.total_calls > 0
            || self.summary.total_calls == 0
        {
            &self.last_7d
        } else {
            &self.summary
        }
    }

    pub fn effective_30d(&self) -> &AurabotUsageSummaryView {
        if self.has_window_breakdown || self.last_30d.total_calls > 0 {
            &self.last_30d
        } else {
            &self.summary
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotRustStatus {
    pub ok: bool,
    /// `"rust-v2.5"` 或 `"node-compat"`。
    pub engine: String,
    pub version: String,
    pub enabled: bool,
    pub dry_run: bool,
    pub online: bool,
    pub ws_worker_active: bool,
    pub mode: String,
    pub gateway: String,
    #[serde(alias = "botQQ")]
    pub bot_qq: String,
    pub allowed_groups_count: usize,
    pub active_sessions: usize,
    pub outbox_depth: usize,
    pub snowluma_running: bool,
    pub snowluma_attached: bool,
    pub title_filter_stats: TitleFilterStatsView,
    pub usage: AurabotUsageSummaryView,
    pub recent_error_count: usize,
    pub log_file: Option<String>,
    pub config_path: Option<String>,
    pub data_dir: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotLogCounts {
    pub info: usize,
    pub warn: usize,
    pub error: usize,
    pub debug: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotRuntimeLogItem {
    pub id: u64,
    pub ts: String,
    pub ts_ms: u64,
    pub level: String,
    pub module: String,
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

impl AurabotRustStatus {
    pub fn is_rust_engine(&self) -> bool {
        self.engine.to_ascii_lowercase().starts_with("rust")
    }

    /// Rust 微内核是否处于默认控制面待命态（消息面由 Core 托管，绝不代表 QQ 离线）。
    pub fn is_control_standby(&self) -> bool {
        self.is_rust_engine()
            && !self.ws_worker_active
            && !self.mode.eq_ignore_ascii_case("direct-ws")
    }
}

/// 控制面与 QQ 消息面解耦后的统一展示口径（供总览仪盘与顶部英雄条共用，防 standby 误报离线）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AurabotChannelStatusSummary {
    pub control_plane_label: String,
    pub control_plane_ok: bool,
    pub qq_channel_label: String,
    pub qq_channel_connected: bool,
    /// `"ok"` | `"warn"` | `"err"` | `"info"`
    pub qq_channel_tone: &'static str,
    pub direct_ws_label: &'static str,
    pub direct_ws_active: bool,
}

/// 综合 Rust 控制面状态、`qq_probe` 与 Core `aurabot_status`，输出解耦后的双面展示口径。
pub fn resolve_aurabot_channel_status(
    status: &AurabotRustStatus,
    ctx_info: &AurabotContextInfo<'_>,
    rust_direct_ws: bool,
) -> AurabotChannelStatusSummary {
    let direct_ws_active =
        status.ws_worker_active || status.mode.eq_ignore_ascii_case("direct-ws") || rust_direct_ws;

    let (control_plane_label, control_plane_ok) = if status.is_rust_engine() {
        if direct_ws_active {
            (
                format!("控制面: Rust 原生直连 {}（实验模式）", status.engine),
                status.ok,
            )
        } else {
            (
                "控制面: Rust 原生控制面就绪（Core 托管 QQ 入站）".to_string(),
                true,
            )
        }
    } else {
        ("控制面: Node 兼容引擎".to_string(), true)
    };

    // 真实 QQ 消息面连通性：在 Rust standby 模式下严禁用 ws_online=false 覆盖 Core 侧已连通态
    let qq_probe_ready = ctx_info.qq_gateway_status == "ready";
    let core_ready = ctx_info.core_qq_connected || qq_probe_ready;

    let (qq_channel_label, qq_channel_connected, qq_channel_tone) =
        if direct_ws_active && status.online {
            ("QQ 通道: 已连通（Rust 直连）".to_string(), true, "ok")
        } else if core_ready {
            ("QQ 通道: 已连通（Core 托管）".to_string(), true, "ok")
        } else if !status.is_control_standby() && status.online {
            ("QQ 通道: 已连通".to_string(), true, "ok")
        } else if ctx_info.qq_gateway_status == "auth_failed" {
            ("QQ 通道: Token 认证失败".to_string(), false, "err")
        } else if ctx_info.qq_gateway_status == "not_logged_in" {
            ("QQ 通道: 待扫码登录".to_string(), false, "warn")
        } else if !ctx_info.core_aurabot_state.trim().is_empty()
            && !ctx_info.core_aurabot_state.eq_ignore_ascii_case("unknown")
        {
            (
                format!(
                    "QQ 通道: {}（Core 托管）",
                    ctx_info.core_aurabot_state.trim()
                ),
                false,
                "info",
            )
        } else {
            ("QQ 通道: 待探测（Core 托管）".to_string(), false, "info")
        };

    let direct_ws_label = if direct_ws_active {
        "rustDirectWs: 默认开启（受 Core 租约门控，关闭后仅走控制面待命）"
    } else {
        "rustDirectWs: 已关闭（仅走控制面待命，消息面由 Core 托管）"
    };

    AurabotChannelStatusSummary {
        control_plane_label,
        control_plane_ok,
        qq_channel_label,
        qq_channel_connected,
        qq_channel_tone,
        direct_ws_label,
        direct_ws_active,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AllowListView {
    pub private: Vec<String>,
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OneBotPublicView {
    pub http_url: String,
    pub ws_url: String,
    pub access_token_set: bool,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SnowLumaPublicView {
    pub dir: String,
    pub auto_start: bool,
    pub webui_port: u16,
    pub webui_password_set: bool,
    pub auto_attach: bool,
    pub http_url: String,
    pub ws_url: String,
    pub http_token_set: bool,
    pub ws_token_set: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelConfigView {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub reasoning_effort: String,
    pub vision: String,
    pub compaction_retain_ratio: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilesConfigView {
    pub enabled: bool,
    pub max_mb: u32,
    pub image_by_path: bool,
}

impl Default for FilesConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            max_mb: 50,
            image_by_path: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SecurityConfigView {
    pub danger_confirm: bool,
    pub ssrf_mode: String,
    pub panel_remote_access: bool,
}

impl Default for SecurityConfigView {
    fn default() -> Self {
        Self {
            danger_confirm: true,
            ssrf_mode: "strict".to_string(),
            panel_remote_access: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CostConfigView {
    pub off_peak: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ForwardConfigView {
    pub expand_early: bool,
    pub expand_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QzoneSocialView {
    pub enabled: bool,
    pub reply_own: bool,
    pub comment_friends: bool,
    pub like: bool,
    pub friend_chance: f64,
    pub owner_chance: f64,
    pub max_per_day: u32,
    pub interval_min: u32,
}

impl Default for QzoneSocialView {
    fn default() -> Self {
        Self {
            enabled: true,
            reply_own: true,
            comment_friends: true,
            like: true,
            friend_chance: 0.30,
            owner_chance: 0.70,
            max_per_day: 8,
            interval_min: 30,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpeakUpView {
    pub enabled: bool,
    pub idle_minutes: u32,
    pub min_interval_minutes: u32,
    pub max_interval_minutes: u32,
    pub max_per_day: u32,
    pub nudge: bool,
    pub awake_from: u8,
    pub awake_to: u8,
}

impl Default for SpeakUpView {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_minutes: 40,
            min_interval_minutes: 90,
            max_interval_minutes: 240,
            max_per_day: 4,
            nudge: true,
            awake_from: 8,
            awake_to: 23,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MoodView {
    pub enabled: bool,
    pub half_life_hours: f64,
    pub judge: bool,
}

impl Default for MoodView {
    fn default() -> Self {
        Self {
            enabled: true,
            half_life_hours: 3.0,
            judge: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemoryView {
    pub enabled: bool,
    pub recall_count: u32,
    pub daily_consolidate: bool,
    pub consolidate_times: Vec<String>,
}

impl Default for MemoryView {
    fn default() -> Self {
        Self {
            enabled: true,
            recall_count: 6,
            daily_consolidate: true,
            consolidate_times: vec!["04:00".to_string(), "16:00".to_string()],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DouyinView {
    pub enabled: bool,
    pub auto_browse: bool,
    pub interval_hours: u32,
    pub max_runs_per_day: u32,
    pub per_run: u32,
    pub max_watch_per_day: u32,
    pub share_bias: String,
    pub share_to: String,
    pub owner_dm: bool,
    pub dm_poll_minutes: u32,
}

impl Default for DouyinView {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_browse: true,
            interval_hours: 4,
            max_runs_per_day: 3,
            per_run: 5,
            max_watch_per_day: 30,
            share_bias: "proactive".to_string(),
            share_to: "douyin".to_string(),
            owner_dm: true,
            dm_poll_minutes: 3,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModuleToggleView {
    pub enabled: bool,
    pub use_builtin: bool,
}

impl Default for ModuleToggleView {
    fn default() -> Self {
        Self {
            enabled: true,
            use_builtin: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeConfigView {
    pub enabled: bool,
    pub wait_sec: f64,
    pub max_sec: f64,
    pub group_wait_sec: f64,
    pub group_max_sec: f64,
}

impl Default for MergeConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            wait_sec: 2.5,
            max_sec: 8.0,
            group_wait_sec: 5.0,
            group_max_sec: 15.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupPolicyView {
    pub wake_words: Vec<String>,
    pub interject_chance: f64,
    pub cooldown_sec: u64,
    pub max_per_hour: u32,
    pub quiet_hours: [u8; 2],
    pub min_recent_messages: usize,
    pub active_window_sec: u64,
    pub interests: Vec<String>,
    pub min_relevance: f64,
    pub burst_max: usize,
    pub burst_window_sec: u64,
    pub engage_sec: u64,
}

impl Default for GroupPolicyView {
    fn default() -> Self {
        Self {
            wake_words: vec!["小鲸".to_string(), "大肥鱼".to_string()],
            interject_chance: 0.15,
            cooldown_sec: 90,
            max_per_hour: 6,
            quiet_hours: [1, 8],
            min_recent_messages: 3,
            active_window_sec: 300,
            interests: vec![
                "白米饭".to_string(),
                "游戏".to_string(),
                "猫".to_string(),
                "天气".to_string(),
            ],
            min_relevance: 0.25,
            burst_max: 8,
            burst_window_sec: 120,
            engage_sec: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TitleFilterView {
    pub enabled: bool,
    pub groups: Vec<String>,
    pub title: String,
    pub allow_at: bool,
    pub at_cooldown_sec: u64,
    pub group_at_cooldown_sec: u64,
    pub all_allowed_groups: bool,
}

impl Default for TitleFilterView {
    fn default() -> Self {
        Self {
            enabled: true,
            groups: Vec::new(),
            title: "鱼".to_string(),
            allow_at: true,
            at_cooldown_sec: 300,
            group_at_cooldown_sec: 180,
            all_allowed_groups: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageGenPublicView {
    pub enabled: bool,
    pub provider: String,
    pub base_url: String,
    pub api_key_set: bool,
    pub model: String,
    pub size: String,
    pub shape: String,
    pub style_prompt: String,
    pub owner_only: bool,
    pub group_cooldown_sec: u64,
    pub see_own: bool,
    pub img2img: bool,
    pub allow_gif: bool,
    pub gallery_shown: usize,
    /// 大图 `>1MB` 优先走 `file:///` 本地路径防 `ECONNRESET`（前端展示与控制项）。
    pub file_first_over_1mb: bool,
    pub custom_url: String,
    pub custom_method: String,
}

impl Default for ImageGenPublicView {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "openai".to_string(),
            base_url: String::new(),
            api_key_set: false,
            model: String::new(),
            size: "1024x1024".to_string(),
            shape: "her".to_string(),
            style_prompt: String::new(),
            owner_only: false,
            group_cooldown_sec: 300,
            see_own: true,
            img2img: true,
            allow_gif: false,
            gallery_shown: 20,
            file_first_over_1mb: true,
            custom_url: String::new(),
            custom_method: "GET".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceConfigView {
    pub enabled: bool,
    pub engine: String,
    pub voice: String,
    pub rate: String,
    pub pitch: String,
    pub auto_chance: f64,
    pub auto_max_chars: usize,
    pub asr: bool,
    pub emoji_separate: bool,
    pub cosyvoice_url: String,
    pub cosyvoice_spk_id: String,
    pub cosyvoice_mode: String,
    pub gptsovits_url: String,
    pub http_url_template: String,
    pub volcano_voice_type: String,
    pub breeze_mode: String,
    pub breeze_url: String,
    pub breeze_voice_id: String,
    pub breeze_voice_id_en: String,
    pub breeze_voice_id_ja: String,
    pub breeze_key_file: String,
    pub minimax_voice_id: String,
    pub minimax_model: String,
    pub fish_reference_id: String,
    pub cloud_asr_provider: String,
    pub cloud_asr_base_url: String,
    pub cloud_asr_model: String,
    pub cloud_asr_prefer: String,
}

impl Default for VoiceConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: "auto".to_string(),
            voice: "zh-CN-XiaoyiNeural".to_string(),
            rate: "+0%".to_string(),
            pitch: "+0Hz".to_string(),
            auto_chance: 0.15,
            auto_max_chars: 80,
            asr: true,
            emoji_separate: true,
            cosyvoice_url: "http://127.0.0.1:50000".to_string(),
            cosyvoice_spk_id: "中文女".to_string(),
            cosyvoice_mode: "sft".to_string(),
            gptsovits_url: "http://127.0.0.1:9880".to_string(),
            http_url_template: String::new(),
            volcano_voice_type: "zh_female_vv_uranus_bigtts".to_string(),
            breeze_mode: "cloud".to_string(),
            breeze_url: "https://api.breeze.blue".to_string(),
            breeze_voice_id: String::new(),
            breeze_voice_id_en: String::new(),
            breeze_voice_id_ja: String::new(),
            breeze_key_file: String::new(),
            minimax_voice_id: "Chinese (Mandarin)_Soft_Girl".to_string(),
            minimax_model: "speech-2.8-turbo".to_string(),
            fish_reference_id: String::new(),
            cloud_asr_provider: String::new(),
            cloud_asr_base_url: String::new(),
            cloud_asr_model: String::new(),
            cloud_asr_prefer: "qq".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickersConfigView {
    pub enabled: bool,
    pub faces: bool,
    pub auto_append: bool,
    pub auto_chance: f64,
    pub limit_tagged: bool,
    pub keyword_exemption: bool,
    pub react: bool,
    pub react_chance: f64,
    pub react_max_per_hour: u32,
    pub random_fallback: bool,
    pub collect: bool,
    pub collect_from: String,
    pub from_groups: bool,
    pub from_private: bool,
    pub max_per_hour: u32,
    pub max_library: usize,
    pub caption: bool,
}

impl Default for StickersConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            faces: true,
            auto_append: true,
            auto_chance: 0.35,
            limit_tagged: false,
            keyword_exemption: false,
            react: false,
            react_chance: 0.15,
            react_max_per_hour: 10,
            random_fallback: false,
            collect: true,
            collect_from: "owner".to_string(),
            from_groups: true,
            from_private: true,
            max_per_hour: 20,
            max_library: 300,
            caption: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiaryConfigView {
    pub enabled: bool,
    pub times_per_day: u32,
    pub window_start: String,
    pub window_end: String,
    pub min_gap_minutes: u32,
    pub attach_image: bool,
    pub min_chars: usize,
    pub max_chars: usize,
    pub visibility: String,
    #[serde(alias = "audienceQQs")]
    pub audience_qqs: String,
    pub qzone_social_enabled: bool,
}

impl Default for DiaryConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            times_per_day: 2,
            window_start: "10:00".to_string(),
            window_end: "23:30".to_string(),
            min_gap_minutes: 180,
            attach_image: true,
            min_chars: 60,
            max_chars: 140,
            visibility: "all".to_string(),
            audience_qqs: String::new(),
            qzone_social_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutboundPolicyView {
    pub tier: String,
    pub active_policy: String,
    pub mood_enabled: bool,
    pub mood_half_life_hours: f64,
    pub speak_up_enabled: bool,
    pub speak_up_max_per_day: u32,
}

impl Default for OutboundPolicyView {
    fn default() -> Self {
        Self {
            tier: "pass".to_string(),
            active_policy: "auto".to_string(),
            mood_enabled: true,
            mood_half_life_hours: 3.0,
            speak_up_enabled: true,
            speak_up_max_per_day: 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BiliPublicView {
    pub enabled: bool,
    pub sessdata_set: bool,
    pub sessdata_hint: String,
    pub bili_jct_set: bool,
    pub bili_jct_hint: String,
    pub auto_browse: bool,
    pub offpeak: bool,
    pub interval_hours: u32,
    pub max_runs_per_day: u32,
    pub per_run: u32,
    pub min_views: u64,
    pub max_age_days: u32,
    pub comment: bool,
    pub max_comments_per_day: u32,
    pub reply: bool,
    pub max_replies_per_day: u32,
    pub danmaku_enabled: bool,
    pub auto_danmaku: bool,
    pub share_to_owner: bool,
    pub like: bool,
    pub vision: bool,
    pub vision_frames: u32,
    pub shot_chance: f64,
}

impl Default for BiliPublicView {
    fn default() -> Self {
        Self {
            enabled: false,
            sessdata_set: false,
            sessdata_hint: String::new(),
            bili_jct_set: false,
            bili_jct_hint: String::new(),
            auto_browse: true,
            offpeak: false,
            interval_hours: 4,
            max_runs_per_day: 3,
            per_run: 3,
            min_views: 5000,
            max_age_days: 60,
            comment: true,
            max_comments_per_day: 3,
            reply: true,
            max_replies_per_day: 6,
            danmaku_enabled: false,
            auto_danmaku: false,
            share_to_owner: true,
            like: false,
            vision: false,
            vision_frames: 6,
            shot_chance: 0.35,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SongPublicView {
    pub enabled: bool,
    pub owner_only: bool,
    pub netease_cookie_set: bool,
    pub pitch: i32,
    pub max_voice_sec: u32,
    pub clip_start: String,
    pub vocal_volume: f64,
    pub inst_volume: f64,
    pub pypi_mirror: String,
}

impl Default for SongPublicView {
    fn default() -> Self {
        Self {
            enabled: false,
            owner_only: true,
            netease_cookie_set: false,
            pitch: 0,
            max_voice_sec: 120,
            clip_start: "auto".to_string(),
            vocal_volume: 1.0,
            inst_volume: 0.8,
            pypi_mirror: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSlotsView {
    pub tts: bool,
    pub image: bool,
    pub song: bool,
    pub asr: bool,
    pub video: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BridgePublicView {
    pub dsh_tools: bool,
    pub http: bool,
    pub token_set: bool,
    pub allow_targets: String,
}

impl Default for BridgePublicView {
    fn default() -> Self {
        Self {
            dsh_tools: false,
            http: false,
            token_set: false,
            allow_targets: "whitelist".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PersonaSelectionView {
    pub current: String,
}

impl Default for PersonaSelectionView {
    fn default() -> Self {
        Self {
            current: "default".to_string(),
        }
    }
}

fn de_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// 完整脱敏配置草稿视图（物理不含任何明文密钥字段）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotPublicConfigView {
    pub enabled: bool,
    pub dry_run: bool,
    pub debug: bool,
    pub setup_done: bool,
    #[serde(alias = "botQQ")]
    pub bot_qq: String,
    #[serde(alias = "ownerQQ")]
    pub owner_qq: String,
    pub owner_name: String,
    pub owner_level: String,
    pub long_tasks: bool,
    pub approval_notify: bool,
    #[serde(alias = "approvalViaQQ")]
    pub approval_via_qq: bool,
    pub approval_timeout_sec: u64,
    pub subagent_background: bool,
    pub gateway: String,
    pub workspace_dir: String,
    pub allow: AllowListView,
    pub files: FilesConfigView,
    pub security: SecurityConfigView,
    pub cost: CostConfigView,
    pub forward: ForwardConfigView,
    pub onebot: OneBotPublicView,
    pub snowluma: SnowLumaPublicView,
    #[serde(default, deserialize_with = "de_null_default")]
    pub model: ModelConfigView,
    #[serde(default, deserialize_with = "de_null_default")]
    pub vision_model: ModelConfigView,
    pub compaction_threshold: f64,
    pub deepseek_offpeak_saver: bool,
    pub merge: MergeConfigView,
    pub group: GroupPolicyView,
    pub title_filter: TitleFilterView,
    pub image_gen: ImageGenPublicView,
    pub voice: VoiceConfigView,
    pub stickers: StickersConfigView,
    pub persona: PersonaSelectionView,
    pub diary: DiaryConfigView,
    pub qzone_social: QzoneSocialView,
    pub speak_up: SpeakUpView,
    pub mood: MoodView,
    pub memory: MemoryView,
    pub outbound_policy: OutboundPolicyView,
    pub bili: BiliPublicView,
    pub douyin: DouyinView,
    pub song: SongPublicView,
    pub local: LocalSlotsView,
    pub bridge: BridgePublicView,
    pub modules: BTreeMap<String, ModuleToggleView>,
    pub profile_perms: BTreeMap<String, String>,
    pub safe_mode: bool,
    pub rust_direct_ws: bool,
}

impl Default for AurabotPublicConfigView {
    fn default() -> Self {
        let mut profile_perms = BTreeMap::new();
        for k in [
            "qqNickname",
            "qqSignature",
            "qqAvatar",
            "qqFriendRequest",
            "whitelist",
            "biliSign",
            "biliComment",
            "douyinBrowse",
            "douyinLike",
            "douyinComment",
        ] {
            profile_perms.insert(k.to_string(), "owner".to_string());
        }
        Self {
            enabled: false,
            dry_run: true,
            debug: false,
            setup_done: false,
            bot_qq: String::new(),
            owner_qq: String::new(),
            owner_name: "主人".to_string(),
            owner_level: "full".to_string(),
            long_tasks: false,
            approval_notify: true,
            approval_via_qq: true,
            approval_timeout_sec: 300,
            subagent_background: false,
            gateway: "snowluma".to_string(),
            workspace_dir: String::new(),
            allow: AllowListView::default(),
            files: FilesConfigView::default(),
            security: SecurityConfigView::default(),
            cost: CostConfigView::default(),
            forward: ForwardConfigView::default(),
            onebot: OneBotPublicView {
                http_url: "http://127.0.0.1:3002".to_string(),
                ws_url: "ws://127.0.0.1:3003/".to_string(),
                access_token_set: false,
                timeout_ms: 30_000,
            },
            snowluma: SnowLumaPublicView {
                dir: String::new(),
                auto_start: true,
                webui_port: 5099,
                webui_password_set: false,
                auto_attach: true,
                http_url: String::new(),
                ws_url: String::new(),
                http_token_set: false,
                ws_token_set: false,
            },
            model: ModelConfigView {
                provider: String::new(),
                model: String::new(),
                base_url: String::new(),
                reasoning_effort: "low".to_string(),
                vision: "auto".to_string(),
                compaction_retain_ratio: 0.05,
            },
            vision_model: ModelConfigView::default(),
            compaction_threshold: 0.80,
            deepseek_offpeak_saver: false,
            merge: MergeConfigView::default(),
            group: GroupPolicyView::default(),
            title_filter: TitleFilterView::default(),
            image_gen: ImageGenPublicView::default(),
            voice: VoiceConfigView::default(),
            stickers: StickersConfigView::default(),
            persona: PersonaSelectionView::default(),
            diary: DiaryConfigView::default(),
            qzone_social: QzoneSocialView::default(),
            speak_up: SpeakUpView::default(),
            mood: MoodView::default(),
            memory: MemoryView::default(),
            outbound_policy: OutboundPolicyView::default(),
            bili: BiliPublicView::default(),
            douyin: DouyinView::default(),
            song: SongPublicView::default(),
            local: LocalSlotsView::default(),
            bridge: BridgePublicView::default(),
            modules: BTreeMap::new(),
            profile_perms,
            safe_mode: false,
            rust_direct_ws: true,
        }
    }
}

impl AurabotPublicConfigView {
    /// 仅提取 ASCII 数字清洗 QQ 号。
    pub fn clean_qq_digits(raw: &str) -> String {
        raw.chars().filter(|c| c.is_ascii_digit()).collect()
    }

    /// 校验机器人 QQ 与主人 QQ（与原版 AuraBot 新手引导一致：5-11 位数字且不可相同）。
    pub fn validate_qq_identity(bot_qq: &str, owner_qq: &str) -> Result<(String, String), String> {
        let bot = Self::clean_qq_digits(bot_qq);
        let owner = Self::clean_qq_digits(owner_qq);
        if !(5..=11).contains(&bot.len()) {
            return Err("机器人 QQ 号应为 5 到 11 位数字（强烈建议使用小号）".to_string());
        }
        if !(5..=11).contains(&owner.len()) {
            return Err("主人 QQ 号应为 5 到 11 位数字（填写你的常用大号）".to_string());
        }
        if bot == owner {
            return Err("机器人 QQ 号和主人 QQ 号不能是同一个账号".to_string());
        }
        Ok((bot, owner))
    }

    /// 序列化快捷身份保存补丁（统一使用规范键名 `botQq`/`ownerQq`，绝不同时输出双大小写键）。
    pub fn to_identity_patch_json(&self) -> Value {
        let bot = Self::clean_qq_digits(&self.bot_qq);
        let owner = Self::clean_qq_digits(&self.owner_qq);
        let name = if self.owner_name.trim().is_empty() {
            "主人"
        } else {
            self.owner_name.trim()
        };
        let setup_done = self.setup_done || (!bot.is_empty() && !owner.is_empty());
        json!({
            "botQq": bot,
            "ownerQq": owner,
            "ownerName": name,
            "ownerLevel": self.owner_level,
            "setupDone": setup_done,
        })
    }

    /// 递归计算两个配置快照 JSON 的最小增量 diff（P4 防未水合整份回写）。
    pub fn to_diff_patch_json(&self, baseline: &Self) -> Value {
        let prev = baseline.to_panel_patch_json();
        let next = self.to_panel_patch_json();
        compute_json_diff(&prev, &next)
    }

    /// 序列化为提交给纯 Rust 控制面 `/api/aurabot/rust/api/config` 的脱敏全量视图 JSON（供最小 diff 对比基准使用）。
    pub fn to_panel_patch_json(&self) -> Value {
        let bot = Self::clean_qq_digits(&self.bot_qq);
        let owner = Self::clean_qq_digits(&self.owner_qq);
        json!({
            "enabled": self.enabled,
            "dryRun": self.dry_run,
            "debug": self.debug,
            "setupDone": self.setup_done || (!bot.is_empty() && !owner.is_empty()),
            "botQq": bot,
            "ownerQq": owner,
            "ownerName": self.owner_name,
            "ownerLevel": self.owner_level,
            "longTasks": self.long_tasks,
            "approvalNotify": self.approval_notify,
            "approvalViaQq": self.approval_via_qq,
            "approvalTimeoutSec": self.approval_timeout_sec,
            "subagentBackground": self.subagent_background,
            "gateway": self.gateway,
            "workspaceDir": self.workspace_dir,
            "allow": {
                "private": self.allow.private,
                "groups": self.allow.groups,
            },
            "files": self.files,
            "security": self.security,
            "cost": {
                "offPeak": self.cost.off_peak || self.deepseek_offpeak_saver,
            },
            "forward": self.forward,
            "onebot": {
                "httpUrl": self.onebot.http_url,
                "wsUrl": self.onebot.ws_url,
                "timeoutMs": self.onebot.timeout_ms,
            },
            "snowluma": {
                "dir": self.snowluma.dir,
                "autoStart": self.snowluma.auto_start,
                "webuiPort": self.snowluma.webui_port,
                "autoAttach": self.snowluma.auto_attach,
                "httpUrl": self.snowluma.http_url,
                "wsUrl": self.snowluma.ws_url,
            },
            "model": self.model,
            "visionModel": if self.vision_model.model.trim().is_empty() && self.vision_model.provider.trim().is_empty() {
                Value::Null
            } else {
                serde_json::to_value(&self.vision_model).unwrap_or(Value::Null)
            },
            "compactionThreshold": self.compaction_threshold,
            "merge": self.merge,
            "group": self.group,
            "titleFilter": self.title_filter,
            "imageGen": {
                "enabled": self.image_gen.enabled,
                "provider": self.image_gen.provider,
                "baseUrl": self.image_gen.base_url,
                "model": self.image_gen.model,
                "size": self.image_gen.size,
                "shape": self.image_gen.shape,
                "stylePrompt": self.image_gen.style_prompt,
                "ownerOnly": self.image_gen.owner_only,
                "groupCooldownSec": self.image_gen.group_cooldown_sec,
                "seeOwn": self.image_gen.see_own,
                "img2img": self.image_gen.img2img,
                "allowGif": self.image_gen.allow_gif,
                "fileFirstOver1mb": self.image_gen.file_first_over_1mb,
                "galleryShown": self.image_gen.gallery_shown,
                "custom": {
                    "method": self.image_gen.custom_method,
                    "url": self.image_gen.custom_url,
                },
            },
            "voice": self.voice,
            "stickers": self.stickers,
            "persona": self.persona,
            "diary": {
                "enabled": self.diary.enabled,
                "timesPerDay": self.diary.times_per_day,
                "windowStart": self.diary.window_start,
                "windowEnd": self.diary.window_end,
                "minGapMinutes": self.diary.min_gap_minutes,
                "attachImage": self.diary.attach_image,
                "minChars": self.diary.min_chars,
                "maxChars": self.diary.max_chars,
                "visibility": self.diary.visibility,
                "audienceQqs": self.diary.audience_qqs,
            },
            "qzoneSocial": self.qzone_social,
            "speakUp": self.speak_up,
            "mood": self.mood,
            "memory": self.memory,
            "outboundPolicy": {
                "tier": self.outbound_policy.tier,
                "activePolicy": self.outbound_policy.active_policy,
            },
            "bili": {
                "enabled": self.bili.enabled,
                "autoBrowse": self.bili.auto_browse,
                "offpeak": self.bili.offpeak,
                "intervalHours": self.bili.interval_hours,
                "maxRunsPerDay": self.bili.max_runs_per_day,
                "perRun": self.bili.per_run,
                "minViews": self.bili.min_views,
                "maxAgeDays": self.bili.max_age_days,
                "comment": self.bili.comment,
                "maxCommentsPerDay": self.bili.max_comments_per_day,
                "reply": self.bili.reply,
                "maxRepliesPerDay": self.bili.max_replies_per_day,
                "danmakuEnabled": self.bili.danmaku_enabled,
                "autoDanmaku": self.bili.auto_danmaku,
                "shareToOwner": self.bili.share_to_owner,
                "like": self.bili.like,
                "vision": self.bili.vision,
                "visionFrames": self.bili.vision_frames,
                "shotChance": self.bili.shot_chance,
            },
            "douyin": self.douyin,
            "song": {
                "enabled": self.song.enabled,
                "ownerOnly": self.song.owner_only,
                "pitch": self.song.pitch,
                "maxVoiceSec": self.song.max_voice_sec,
                "clipStart": self.song.clip_start,
                "vocalVolume": self.song.vocal_volume,
                "instVolume": self.song.inst_volume,
                "pypiMirror": self.song.pypi_mirror,
            },
            "local": self.local,
            "bridge": {
                "dshTools": self.bridge.dsh_tools,
                "http": self.bridge.http,
                "allowTargets": self.bridge.allow_targets,
            },
            "modules": self.modules,
            "profilePerms": self.profile_perms,
            "safeMode": self.safe_mode,
        })
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotPersonaView {
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    #[serde(alias = "content", alias = "prompt")]
    pub body: String,
    pub chars: usize,
}

/// 递归计算最小 JSON 增量补丁（仅输出发生实际变更的叶子键/子对象）。
pub fn compute_json_diff(base: &Value, next: &Value) -> Value {
    match (base, next) {
        (Value::Object(b_map), Value::Object(n_map)) => {
            let mut out = serde_json::Map::new();
            for (k, nv) in n_map {
                match b_map.get(k) {
                    Some(bv) if bv == nv => {}
                    Some(bv) if bv.is_object() && nv.is_object() => {
                        let sub = compute_json_diff(bv, nv);
                        if sub.as_object().map(|m| !m.is_empty()).unwrap_or(false) {
                            out.insert(k.clone(), sub);
                        }
                    }
                    _ => {
                        out.insert(k.clone(), nv.clone());
                    }
                }
            }
            Value::Object(out)
        }
        _ => next.clone(),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotSimulateRequest {
    pub scene: String,
    pub group_id: String,
    pub user_id: String,
    pub text: String,
    pub mentioned: bool,
    pub replied_to_bot: bool,
    pub from_owner: bool,
    pub hour: u8,
    pub sample_reply: Option<String>,
    /// 模拟发送者昵称与头衔（交由后端与鱼头衔过滤器实测判定）。
    pub sender_name: String,
    pub sender_title: String,
    pub is_group: bool,
}

/// UI 宪法 Rule 9：异步 6 态诚实枚举。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AsyncSlotState {
    #[default]
    Unloaded,
    Empty,
    TrueZero,
    Disconnected,
    Cached,
    Ready,
}

impl AsyncSlotState {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Unloaded => "未加载",
            Self::Empty => "空",
            Self::TrueZero => "真零",
            Self::Disconnected => "未连接",
            Self::Cached => "缓存",
            Self::Ready => "已就绪",
        }
    }
}

/// 离线模拟推演中的头衔过滤结构化判定（对齐 Rust `agent-soul-aurabot` `POST /simulate` 返回）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct TitleFilterVerdict {
    pub evaluated: bool,
    pub applies: bool,
    pub ignored: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_filtered_title: Option<String>,
    pub reason: String,
}

impl TitleFilterVerdict {
    pub fn is_empty(&self) -> bool {
        !self.evaluated
            && !self.applies
            && !self.ignored
            && self
                .from_filtered_title
                .as_deref()
                .map(|s| s.trim().is_empty())
                .unwrap_or(true)
            && self.reason.trim().is_empty()
    }

    pub fn summary_text(&self) -> String {
        let r = self.reason.trim();
        if !r.is_empty() {
            return r.to_string();
        }
        if self.ignored {
            if let Some(ref t) = self.from_filtered_title {
                return format!("命中受控头衔「{t}」：静默拦截");
            }
            return "命中头衔过滤规则：静默拦截".to_string();
        }
        if self.applies {
            if let Some(ref t) = self.from_filtered_title {
                return format!("命中受控头衔「{t}」：按规则放行");
            }
            return "已应用头衔过滤规则：放行".to_string();
        }
        if self.evaluated {
            return "未命中受控头衔".to_string();
        }
        String::new()
    }
}

/// 兼容结构化对象 `TitleFilterVerdict`、旧版字符串以及 `null` 的反序列化器。
fn de_title_filter_verdict<'de, D>(deserializer: D) -> Result<TitleFilterVerdict, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    match val {
        Value::Null => Ok(TitleFilterVerdict::default()),
        Value::String(s) => Ok(TitleFilterVerdict {
            evaluated: !s.trim().is_empty(),
            reason: s,
            ..Default::default()
        }),
        Value::Object(_) => serde_json::from_value(val).map_err(serde::de::Error::custom),
        other => Err(serde::de::Error::custom(format!(
            "titleFilterVerdict 类型异常，期望对象或字符串，实际为 {other}"
        ))),
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotSimulateResult {
    pub ok: bool,
    pub group_id: String,
    pub relevance: f64,
    pub reply: bool,
    pub mode: String,
    pub reason: String,
    pub cleaned_reply_preview: Option<String>,
    #[serde(default, deserialize_with = "de_title_filter_verdict")]
    pub title_filter_verdict: TitleFilterVerdict,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotLogEntry {
    pub id: i64,
    pub chat_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub role: String,
    pub content: String,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotStickerView {
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub use_count: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotModuleView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub builtin: bool,
}

/// 宿主渲染上下文（由上层 `events_panel` / `main` 传入，彻底解耦外部类型）。
#[derive(Debug, Clone, Copy)]
pub struct AurabotContextInfo<'a> {
    pub elapsed: f32,
    pub dt: f32,
    pub qq_gateway_status: &'a str,
    pub qq_gateway_hint: &'a str,
    pub qq_probe_busy: bool,
    pub qq_connect_busy: bool,
    /// Core 托管的真实 QQ / OneBot 通道是否已连通（来自 `qq_probe` / `aurabot_status` / `aurabot_panel`）。
    pub core_qq_connected: bool,
    /// Core 侧 `aurabot_status.state` 原始状态标签（只读参考，不覆写已连通态）。
    pub core_aurabot_state: &'a str,
}

impl Default for AurabotContextInfo<'static> {
    fn default() -> Self {
        Self {
            elapsed: 0.0,
            dt: 0.016,
            qq_gateway_status: "unknown",
            qq_gateway_hint: "",
            qq_probe_busy: false,
            qq_connect_busy: false,
            core_qq_connected: false,
            core_aurabot_state: "",
        }
    }
}

/// AuraBot 原生工坊向外冒泡的宿主异步动作枚举（彻底消灭任何外部浏览器跳转动作）。
#[derive(Debug, Clone)]
pub enum AurabotStudioAction {
    RefreshAll,
    ToggleEnabled(bool),
    ToggleDryRun(bool),
    ToggleDebug(bool),
    SaveConfig(Value),
    SavePersona {
        id: String,
        name: String,
        tags: Vec<String>,
        body: String,
        activate: bool,
    },
    SaveGroupPolicy(Value),
    SaveTitleFilter(Value),
    RunSimulate(AurabotSimulateRequest),
    ExportBackup,
    ProbeGateway,
    ConnectGateway,
    StartSnowLuma,
    StopSnowLuma,
    AttachSnowLuma,
    ReloadModules,
    TestTts(String),
    TestSendOwner,
    JumpToWaker,
    ClearRuntimeLogs,
}

/// AuraBot 原生工坊完整前端状态机。
pub struct AurabotStudioState {
    pub active_section: AurabotSection,
    pub springs: SpringPool,

    // 远端状态与脱敏配置基线（P4 水合门禁：首次收到权威远端配置前禁止整份回写）
    pub status: AurabotRustStatus,
    pub saved_config: AurabotPublicConfigView,
    pub draft_config: AurabotPublicConfigView,
    pub config_hydrated: bool,
    pub last_loaded_config: Option<AurabotPublicConfigView>,
    pub dirty: bool,

    // 人格列表与编辑器草稿
    pub personas: Vec<AurabotPersonaView>,
    pub selected_persona_id: String,
    pub persona_draft_id: String,
    pub persona_draft_name: String,
    pub persona_draft_tags: String,
    pub persona_draft_body: String,
    pub persona_dirty: bool,

    // 用量、日志、流水、表情与模块
    pub usage: AurabotUsageView,
    pub runtime_logs: Vec<String>,
    pub runtime_log_entries: Vec<AurabotRuntimeLogItem>,
    pub runtime_log_counts: AurabotLogCounts,
    pub runtime_log_file: Option<String>,
    pub log_module_filter: String,
    pub expanded_log_id: Option<u64>,
    pub chat_logs: Vec<AurabotLogEntry>,
    pub stickers: Vec<AurabotStickerView>,
    pub modules: Vec<AurabotModuleView>,

    // P3: 统一情绪 SSOT / 日记 / Tier 2 能力健康 / QQ 状态（异步 6 态诚实）
    pub mood_state: Option<Value>,
    pub mood_load_state: AsyncSlotState,
    pub diary_state: Option<Value>,
    pub diary_load_state: AsyncSlotState,
    pub capabilities_state: Option<Value>,
    pub capabilities_load_state: AsyncSlotState,
    pub qq_state: Option<Value>,
    pub qq_load_state: AsyncSlotState,

    // 交互筛选与表单草稿
    pub new_allowed_group: String,
    pub new_allowed_private: String,
    pub new_title_group: String,
    pub new_wake_word: String,
    pub new_interest_word: String,
    pub sticker_query: String,
    pub module_query: String,
    pub log_level: LogLevelFilter,
    pub log_query: String,

    // 离线模拟聊天台与试听/自测状态
    pub sim_is_group: bool,
    pub sim_group_id: String,
    pub sim_user_id: String,
    pub sim_sender_name: String,
    pub sim_sender_title: String,
    pub sim_text: String,
    pub sim_mentioned: bool,
    pub sim_replied: bool,
    pub sim_from_owner: bool,
    pub sim_hour: u8,
    pub sim_sample_reply: String,
    pub sim_busy: bool,
    pub sim_result: Option<AurabotSimulateResult>,
    pub tts_test_text: String,
    pub tts_test_busy: bool,
    pub tts_test_result: Option<String>,
    pub test_send_busy: bool,
    pub test_send_result: Option<String>,

    // 单一真相源落盘路径与最近写盘遥测
    pub config_path: Option<String>,
    pub data_dir: Option<String>,
    pub last_save_error: Option<String>,

    // 备份、乐观写锁与忙态提示（彻底防止旧轮询回包把总开关/草稿弹回）
    pub busy: bool,
    pub saving: bool,
    pub pending_save_ops: u32,
    pub save_lock_until: Option<Instant>,
    pub optimistic_enabled: Option<bool>,
    pub optimistic_dry_run: Option<bool>,
    pub optimistic_debug: Option<bool>,
    pub last_save_succeeded_at: Option<Instant>,
    pub backup_busy: bool,
    pub last_backup_preview: Option<String>,
    pub notice_text: Option<String>,
    pub notice_is_err: bool,

    // 4 步极速新手引导与导航分层降噪状态
    pub wizard_open: bool,
    pub wizard_step: usize,
    pub wizard_model_custom: bool,
    /// 0 = 仅 @ 提及回复（推荐防刷屏），1 = 适度参与讨论，2 = 积极互动
    pub wizard_group_preset: u8,
    pub wizard_test_group: String,
    /// 完成引导后等待本次 SaveConfig 落盘再自动触发 ConnectGateway
    pub wizard_finish_pending_connect: bool,
    pub welcome_banner_dismissed: bool,
    /// 左侧「进阶工坊」默认折叠，降低新手认知负担
    pub advanced_nav_expanded: bool,
    /// 总览页快捷编辑 QQ 身份展开开关
    pub overview_identity_edit_open: bool,
}

impl Default for AurabotStudioState {
    fn default() -> Self {
        let default_cfg = AurabotPublicConfigView::default();
        let default_personas = vec![
            AurabotPersonaView {
                id: "default".to_string(),
                name: "小鲸".to_string(),
                tags: vec!["温和".to_string(), "清醒".to_string(), "默认".to_string()],
                body: "你是小鲸，说话自然真诚、不装客套。需要回忆过往细节时，优先使用只读 ECHO 记忆工具。".to_string(),
                chars: 43,
            },
            AurabotPersonaView {
                id: "dafeiyu".to_string(),
                name: "大肥鱼".to_string(),
                tags: vec!["开源默认".to_string(), "简短口语".to_string()],
                body: "你是大肥鱼，一个住在 QQ 里的轻松伙伴，说话简短口语化。".to_string(),
                chars: 28,
            },
        ];
        let default_modules = vec![
            AurabotModuleView {
                id: "title-filter".to_string(),
                name: "群头衔双冷却防护".to_string(),
                description:
                    "拦截受控头衔机器人日常刷屏，允许显式 @ 按单人+整群双锁放行并斩断乒乓链"
                        .to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "imagegen".to_string(),
                name: "生图与大图防断连管线".to_string(),
                description: "群聊分权冷却（主人免冷却）+ >1MB 优先 file:/// 绕开网关 2MB 上限"
                    .to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "leak-guard".to_string(),
                name: "出站防泄露清洗".to_string(),
                description:
                    "剥离 DSML/antml、内部备忘、system-reminder、空间日记头与孤立 HTML 碎片"
                        .to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "stickers".to_string(),
                name: "表情包与小黄脸".to_string(),
                description: "本地表情检索、自动偷表情（按权限）与 QQ 系统小黄脸".to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "voice".to_string(),
                name: "多引擎语音与 ASR".to_string(),
                description:
                    "Edge / Windows / CosyVoice / GPT-SoVITS / 火山豆包 / Breeze / Fish Audio"
                        .to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "qzone-diary".to_string(),
                name: "空间日记与互动".to_string(),
                description: "定时写空间说说、自动配图与好友动态互动".to_string(),
                enabled: true,
                builtin: true,
            },
        ];

        let mut st = Self {
            active_section: AurabotSection::Overview,
            springs: SpringPool::default(),
            status: AurabotRustStatus {
                ok: true,
                engine: "rust-v2.5".to_string(),
                version: "0.1.0".to_string(),
                enabled: default_cfg.enabled,
                dry_run: default_cfg.dry_run,
                online: false,
                ws_worker_active: false,
                mode: "standby".to_string(),
                gateway: "snowluma".to_string(),
                bot_qq: String::new(),
                allowed_groups_count: 0,
                active_sessions: 0,
                outbox_depth: 0,
                snowluma_running: false,
                snowluma_attached: false,
                title_filter_stats: TitleFilterStatsView::default(),
                usage: AurabotUsageSummaryView::default(),
                recent_error_count: 0,
                log_file: None,
                config_path: None,
                data_dir: None,
            },
            saved_config: default_cfg.clone(),
            draft_config: default_cfg,
            config_hydrated: false,
            last_loaded_config: None,
            dirty: false,
            personas: default_personas,
            selected_persona_id: "default".to_string(),
            persona_draft_id: "default".to_string(),
            persona_draft_name: "小鲸".to_string(),
            persona_draft_tags: "温和, 清醒, 默认".to_string(),
            persona_draft_body: "你是小鲸，说话自然真诚、不装客套。需要回忆过往细节时，优先使用只读 ECHO 记忆工具。".to_string(),
            persona_dirty: false,
            usage: AurabotUsageView::default(),
            runtime_logs: Vec::new(),
            runtime_log_entries: Vec::new(),
            runtime_log_counts: AurabotLogCounts::default(),
            runtime_log_file: None,
            log_module_filter: "all".to_string(),
            expanded_log_id: None,
            chat_logs: Vec::new(),
            stickers: Vec::new(),
            modules: default_modules,
            mood_state: None,
            mood_load_state: AsyncSlotState::Unloaded,
            diary_state: None,
            diary_load_state: AsyncSlotState::Unloaded,
            capabilities_state: None,
            capabilities_load_state: AsyncSlotState::Unloaded,
            qq_state: None,
            qq_load_state: AsyncSlotState::Unloaded,
            new_allowed_group: String::new(),
            new_allowed_private: String::new(),
            new_title_group: String::new(),
            new_wake_word: String::new(),
            new_interest_word: String::new(),
            sticker_query: String::new(),
            module_query: String::new(),
            log_level: LogLevelFilter::All,
            log_query: String::new(),
            sim_is_group: true,
            sim_group_id: "100000001".to_string(),
            sim_user_id: "200000001".to_string(),
            sim_sender_name: "小鱼AI".to_string(),
            sim_sender_title: "鱼".to_string(),
            sim_text: "小鲸你怎么看这件事".to_string(),
            sim_mentioned: true,
            sim_replied: false,
            sim_from_owner: false,
            sim_hour: 14,
            sim_sample_reply: "</p>\n挺有意思的呀<system-reminder>内部提示不可外泄</system-reminder>\n内部备忘\n【目的】维持简洁".to_string(),
            sim_busy: false,
            sim_result: None,
            tts_test_text: "你好呀，这是 AuraBot 语音试听测试。".to_string(),
            tts_test_busy: false,
            tts_test_result: None,
            test_send_busy: false,
            test_send_result: None,
            config_path: None,
            data_dir: None,
            last_save_error: None,
            busy: false,
            saving: false,
            pending_save_ops: 0,
            save_lock_until: None,
            optimistic_enabled: None,
            optimistic_dry_run: None,
            optimistic_debug: None,
            last_save_succeeded_at: None,
            backup_busy: false,
            last_backup_preview: None,
            notice_text: None,
            notice_is_err: false,
            wizard_open: false,
            wizard_step: 0,
            wizard_model_custom: false,
            wizard_group_preset: 0,
            wizard_test_group: String::new(),
            wizard_finish_pending_connect: false,
            welcome_banner_dismissed: false,
            advanced_nav_expanded: false,
            overview_identity_edit_open: true,
        };
        st.springs.snap("dirty_bar", 0.0);
        st
    }
}

impl AurabotStudioState {
    /// 构建完整 12 字段 `POST /api/aurabot/rust/api/tts/test` 试听参数。
    pub fn build_tts_test_payload(&self) -> Value {
        let v = &self.draft_config.voice;
        json!({
            "text": self.tts_test_text.trim(),
            "engine": v.engine,
            "voice": v.voice,
            "rate": v.rate,
            "pitch": v.pitch,
            "breezeMode": v.breeze_mode,
            "breezeUrl": v.breeze_url,
            "breezeVoiceId": v.breeze_voice_id,
            "breezeVoiceIdEn": v.breeze_voice_id_en,
            "breezeVoiceIdJa": v.breeze_voice_id_ja,
            "httpUrlTemplate": v.http_url_template,
            "breezeKeyFile": v.breeze_key_file,
        })
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn discard_draft(&mut self) {
        self.draft_config = self.saved_config.clone();
        self.sync_modules_from_config();
        self.dirty = false;
        self.notice_text = Some("已放弃未保存的本地草稿更改".to_string());
        self.notice_is_err = false;
    }

    /// 本地发起保存或开关切换前加乐观写锁：在途轮询与紧随其后的旧状态回包均不得回退本次改动。
    pub fn begin_optimistic_save(
        &mut self,
        toggle_enabled: Option<bool>,
        toggle_dry_run: Option<bool>,
        toggle_debug: Option<bool>,
        ops_count: u32,
    ) {
        self.saving = true;
        self.pending_save_ops = self.pending_save_ops.saturating_add(ops_count.max(1));
        self.save_lock_until = Some(Instant::now() + Duration::from_secs(4));
        if let Some(v) = toggle_enabled {
            self.optimistic_enabled = Some(v);
            self.draft_config.enabled = v;
            self.status.enabled = v;
        }
        if let Some(v) = toggle_dry_run {
            self.optimistic_dry_run = Some(v);
            self.draft_config.dry_run = v;
            self.status.dry_run = v;
        }
        if let Some(v) = toggle_debug {
            self.optimistic_debug = Some(v);
            self.draft_config.debug = v;
        }
    }

    /// 当前是否处于保存乐观锁或后置防抖保护窗内。
    pub fn is_save_locked(&self) -> bool {
        self.saving
            || self.pending_save_ops > 0
            || self
                .save_lock_until
                .map(|until| Instant::now() < until)
                .unwrap_or(false)
    }

    /// 记录并刷新后端返回的单一真相配置文件路径与数据目录。
    pub fn update_truth_paths(&mut self, config_path: Option<String>, data_dir: Option<String>) {
        if let Some(p) = config_path {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                self.config_path = Some(trimmed.to_string());
                self.status.config_path = Some(trimmed.to_string());
            }
        }
        if let Some(d) = data_dir {
            let trimmed = d.trim();
            if !trimmed.is_empty() {
                self.data_dir = Some(trimmed.to_string());
                self.status.data_dir = Some(trimmed.to_string());
            }
        }
    }

    /// 格式化最近一次真实落盘时间（零外部时间依赖，清晰透明）。
    pub fn last_saved_label(&self) -> String {
        if let Some(ref err) = self.last_save_error {
            return format!("最近写盘失败: {err}");
        }
        match self.last_save_succeeded_at {
            Some(at) => {
                let secs = at.elapsed().as_secs();
                if secs < 5 {
                    "已落盘（刚刚）".to_string()
                } else if secs < 60 {
                    format!("已落盘（{secs} 秒前）")
                } else if secs < 3600 {
                    format!("已落盘（{} 分钟前）", secs / 60)
                } else {
                    format!("已落盘（{} 小时前）", secs / 3600)
                }
            }
            None => "当前会话尚未写盘".to_string(),
        }
    }

    /// P4 第二道闸：仅在首次完成服务端配置水合后允许构建最小增量 diff patch；未水合前一律拦截！
    pub fn build_guarded_save_patch(&self) -> Result<Value, String> {
        if !self.config_hydrated {
            return Err(
                "配置尚未完成首次加载与水合，已拦截保存以防覆盖磁盘配置，请点击「刷新」后再试"
                    .to_string(),
            );
        }
        let baseline = self
            .last_loaded_config
            .as_ref()
            .unwrap_or(&self.saved_config);
        Ok(self.draft_config.to_diff_patch_json(baseline))
    }

    /// 唯一权威写盘通道确认落盘成功时提交基线，并保留 1.8s 防旧轮询保护窗。
    pub fn commit_saved_config(&mut self, cfg_opt: Option<AurabotPublicConfigView>) {
        self.saving = false;
        self.pending_save_ops = self.pending_save_ops.saturating_sub(1);
        self.dirty = false;
        self.last_save_error = None;
        self.last_save_succeeded_at = Some(Instant::now());
        self.save_lock_until = Some(Instant::now() + Duration::from_millis(1800));

        if let Some(mut cfg) = cfg_opt {
            // 若刚刚拨动过开关且返回包字段一致，刷新基线并清空乐观意图
            if let Some(v) = self.optimistic_enabled.take() {
                cfg.enabled = v;
            }
            if let Some(v) = self.optimistic_dry_run.take() {
                cfg.dry_run = v;
            }
            if let Some(v) = self.optimistic_debug.take() {
                cfg.debug = v;
            }
            self.sync_nested_aliases(&mut cfg);
            self.status.enabled = cfg.enabled;
            self.status.dry_run = cfg.dry_run;
            self.config_hydrated = true;
            self.last_loaded_config = Some(cfg.clone());
            self.saved_config = cfg.clone();
            self.draft_config = cfg;
            self.sync_modules_from_config();
        } else {
            self.optimistic_enabled = None;
            self.optimistic_dry_run = None;
            self.optimistic_debug = None;
            self.status.enabled = self.draft_config.enabled;
            self.status.dry_run = self.draft_config.dry_run;
            self.saved_config = self.draft_config.clone();
            if self.config_hydrated {
                self.last_loaded_config = Some(self.draft_config.clone());
            }
        }
    }

    /// 单一权威写盘通道失败时立即显性报错并保留 `dirty = true`，绝不静默吞错或伪装成功。
    pub fn finish_failed_save(&mut self) -> bool {
        self.pending_save_ops = 0;
        self.saving = false;
        self.save_lock_until = None;
        self.optimistic_enabled = None;
        self.optimistic_dry_run = None;
        self.optimistic_debug = None;
        self.dirty = true;
        true
    }

    fn sync_nested_aliases(&self, cfg: &mut AurabotPublicConfigView) {
        if cfg.cost.off_peak {
            cfg.deepseek_offpeak_saver = true;
        } else if cfg.deepseek_offpeak_saver {
            cfg.cost.off_peak = true;
        }
        cfg.diary.qzone_social_enabled = cfg.qzone_social.enabled;
        cfg.outbound_policy.mood_enabled = cfg.mood.enabled;
        cfg.outbound_policy.mood_half_life_hours = cfg.mood.half_life_hours;
        cfg.outbound_policy.speak_up_enabled = cfg.speak_up.enabled;
        cfg.outbound_policy.speak_up_max_per_day = cfg.speak_up.max_per_day;
    }

    pub fn sync_modules_from_config(&mut self) {
        for m in &mut self.modules {
            if let Some(entry) = self.draft_config.modules.get(&m.id) {
                m.enabled = entry.enabled;
            }
        }
    }

    /// 后端轮询返回最新脱敏配置时同步基线：在保存乐观锁或本地有草稿期间绝不覆盖开关与草稿。
    pub fn apply_remote_config(&mut self, mut cfg: AurabotPublicConfigView) {
        self.sync_nested_aliases(&mut cfg);
        if self.is_save_locked() {
            // 在途或刚保存完毕的 1.8s 保护窗内，忽略可能过期的轮询包，杜绝总开关弹回
            return;
        }
        let was_hydrated = self.config_hydrated;
        self.config_hydrated = true;
        self.last_loaded_config = Some(cfg.clone());
        self.saved_config = cfg.clone();
        if !self.dirty || !was_hydrated {
            self.status.enabled = cfg.enabled;
            self.status.dry_run = cfg.dry_run;
            self.draft_config = cfg;
            self.sync_modules_from_config();
        }
    }

    /// 后端轮询返回运行态势时更新遥测字段，并在锁窗/草稿期间保护总开关与试运行态不被冲回。
    pub fn apply_remote_status(&mut self, mut parsed: AurabotRustStatus) {
        if self.is_save_locked() || self.dirty {
            parsed.enabled = self.draft_config.enabled;
            parsed.dry_run = self.draft_config.dry_run;
        }
        self.status = parsed;
    }

    /// 选中并载入某个人设到编辑器草稿。
    pub fn select_persona(&mut self, id: &str) {
        if let Some(p) = self.personas.iter().find(|p| p.id == id).cloned() {
            self.selected_persona_id = p.id.clone();
            self.persona_draft_id = p.id;
            self.persona_draft_name = p.name;
            self.persona_draft_tags = p.tags.join(", ");
            self.persona_draft_body = p.body;
            self.persona_dirty = false;
        }
    }

    pub fn set_notice(&mut self, text: impl Into<String>, is_err: bool) {
        self.notice_text = Some(text.into());
        self.notice_is_err = is_err;
    }

    pub fn error_log_count(&self) -> usize {
        self.runtime_log_counts
            .error
            .max(self.status.recent_error_count)
    }

    /// 是否需要提示新手引导：机器人 QQ 或主人 QQ 尚未填写，且 QQ 通道未连通。
    pub fn needs_onboarding(&self, ctx_info: &AurabotContextInfo<'_>) -> bool {
        let missing_identity = self.draft_config.bot_qq.trim().is_empty()
            || self.draft_config.owner_qq.trim().is_empty();
        if !missing_identity {
            return false;
        }
        let ch = resolve_aurabot_channel_status(
            &self.status,
            ctx_info,
            self.draft_config.rust_direct_ws,
        );
        !ch.qq_channel_connected
    }

    /// 打开 4 步极速新手引导向导并同步当前草稿推导的预设项。
    pub fn open_wizard(&mut self, step: usize) {
        self.wizard_open = true;
        self.wizard_step = step.min(3);
        self.wizard_model_custom = !self.draft_config.model.provider.trim().is_empty()
            || !self.draft_config.model.model.trim().is_empty()
            || !self.draft_config.model.base_url.trim().is_empty();
        self.wizard_group_preset = if self.draft_config.group.interject_chance <= 0.001
            && self.draft_config.group.engage_sec == 0
        {
            0
        } else if self.draft_config.group.interject_chance <= 0.20 {
            1
        } else {
            2
        };
    }

    /// 应用向导步骤 4 的群聊响应策略预设（0=仅@防刷屏，1=适度参与，2=积极互动）。
    pub fn apply_wizard_group_preset(&mut self, preset: u8) {
        self.wizard_group_preset = preset.min(2);
        match self.wizard_group_preset {
            0 => {
                self.draft_config.group.interject_chance = 0.0;
                self.draft_config.group.engage_sec = 0;
                self.draft_config.group.cooldown_sec = 120;
                self.draft_config.group.max_per_hour = 6;
            }
            1 => {
                self.draft_config.group.interject_chance = 0.15;
                self.draft_config.group.engage_sec = 0;
                self.draft_config.group.cooldown_sec = 90;
                self.draft_config.group.max_per_hour = 6;
            }
            _ => {
                self.draft_config.group.interject_chance = 0.35;
                self.draft_config.group.engage_sec = 45;
                self.draft_config.group.cooldown_sec = 60;
                self.draft_config.group.max_per_hour = 12;
            }
        }
        self.mark_dirty();
    }

    /// 识别当前分区是否属于顶部「快速上手」高频区（其余归入可折叠的「进阶工坊」）。
    pub fn is_quick_start_section(section: AurabotSection) -> bool {
        matches!(
            section,
            AurabotSection::Overview | AurabotSection::Gateway | AurabotSection::Personas
        )
    }

    /// 尝试从已连接状态（`status.bot_qq`）自动回填机器人 QQ 号。
    pub fn try_autofill_bot_qq(&mut self) -> Option<String> {
        let detected = AurabotPublicConfigView::clean_qq_digits(&self.status.bot_qq);
        if (5..=11).contains(&detected.len()) {
            self.draft_config.bot_qq = detected.clone();
            self.mark_dirty();
            return Some(detected);
        }
        None
    }
}
