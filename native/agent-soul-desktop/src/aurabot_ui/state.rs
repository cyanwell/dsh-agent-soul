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
            Self::Gateway => "网关与连接",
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
            Self::OfflineSimulator => "本地沙盒推演：实时验证头衔过滤、群聊策略与 leak-guard 出站清洗",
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
    /// 兼容 `/aurabot/api/usage` 顶层 `summary` 字段。
    pub summary: AurabotUsageSummaryView,
}

impl AurabotUsageView {
    pub fn effective_today(&self) -> &AurabotUsageSummaryView {
        if self.today.total_calls > 0 || self.summary.total_calls == 0 {
            &self.today
        } else {
            &self.summary
        }
    }

    pub fn effective_30d(&self) -> &AurabotUsageSummaryView {
        if self.last_30d.total_calls > 0 {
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
    pub mode: String,
    pub gateway: String,
    pub bot_qq: String,
    pub allowed_groups_count: usize,
    pub active_sessions: usize,
    pub outbox_depth: usize,
    pub snowluma_running: bool,
    pub snowluma_attached: bool,
    pub title_filter_stats: TitleFilterStatsView,
    pub usage: AurabotUsageSummaryView,
}

impl AurabotRustStatus {
    pub fn is_rust_engine(&self) -> bool {
        self.engine.to_ascii_lowercase().starts_with("rust")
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
    pub reasoning_effort: String,
    pub vision: String,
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
    pub gallery_shown: usize,
    /// 大图 `>1MB` 优先走 `file:///` 本地路径防 `ECONNRESET`（前端展示与控制项）。
    pub file_first_over_1mb: bool,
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
            gallery_shown: 20,
            file_first_over_1mb: true,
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
    pub cloud_asr_provider: String,
}

impl Default for VoiceConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            engine: "edge".to_string(),
            voice: "zh-CN-XiaoyiNeural".to_string(),
            rate: "+0%".to_string(),
            pitch: "+0Hz".to_string(),
            auto_chance: 0.15,
            auto_max_chars: 80,
            asr: true,
            cloud_asr_provider: "whisper-compatible".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickersConfigView {
    pub enabled: bool,
    pub faces: bool,
    pub auto_chance: f64,
    pub random_fallback: bool,
    pub collect: bool,
    pub collect_from: String,
    pub max_per_hour: u32,
    pub max_library: usize,
    pub caption: bool,
}

impl Default for StickersConfigView {
    fn default() -> Self {
        Self {
            enabled: true,
            faces: true,
            auto_chance: 0.35,
            random_fallback: false,
            collect: true,
            collect_from: "owner".to_string(),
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
    pub visibility: String,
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
            visibility: "all".to_string(),
            qzone_social_enabled: false,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BiliPublicView {
    pub enabled: bool,
    pub sessdata_set: bool,
    pub sessdata_hint: String,
    pub bili_jct_set: bool,
    pub bili_jct_hint: String,
    pub auto_browse: bool,
    pub interval_hours: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SongPublicView {
    pub enabled: bool,
    pub owner_only: bool,
    pub netease_cookie_set: bool,
}

impl Default for SongPublicView {
    fn default() -> Self {
        Self {
            enabled: false,
            owner_only: true,
            netease_cookie_set: false,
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
            current: "yanqing".to_string(),
        }
    }
}

/// 完整脱敏配置草稿视图（物理不含任何明文密钥字段）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotPublicConfigView {
    pub enabled: bool,
    pub dry_run: bool,
    pub bot_qq: String,
    pub owner_qq: String,
    pub owner_name: String,
    pub owner_level: String,
    pub gateway: String,
    pub allow: AllowListView,
    pub onebot: OneBotPublicView,
    pub snowluma: SnowLumaPublicView,
    pub model: ModelConfigView,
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
    pub outbound_policy: OutboundPolicyView,
    pub bili: BiliPublicView,
    pub song: SongPublicView,
    pub local: LocalSlotsView,
    pub bridge: BridgePublicView,
    pub safe_mode: bool,
}

impl Default for AurabotPublicConfigView {
    fn default() -> Self {
        Self {
            enabled: false,
            dry_run: true,
            bot_qq: String::new(),
            owner_qq: String::new(),
            owner_name: "主人".to_string(),
            owner_level: "full".to_string(),
            gateway: "snowluma".to_string(),
            allow: AllowListView::default(),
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
                reasoning_effort: "low".to_string(),
                vision: "auto".to_string(),
            },
            vision_model: ModelConfigView::default(),
            compaction_threshold: 0.80,
            deepseek_offpeak_saver: true,
            merge: MergeConfigView::default(),
            group: GroupPolicyView::default(),
            title_filter: TitleFilterView::default(),
            image_gen: ImageGenPublicView::default(),
            voice: VoiceConfigView::default(),
            stickers: StickersConfigView::default(),
            persona: PersonaSelectionView::default(),
            diary: DiaryConfigView::default(),
            outbound_policy: OutboundPolicyView::default(),
            bili: BiliPublicView::default(),
            song: SongPublicView::default(),
            local: LocalSlotsView::default(),
            bridge: BridgePublicView::default(),
            safe_mode: false,
        }
    }
}

impl AurabotPublicConfigView {
    /// 序列化为提交给 `POST /api/aurabot/rust/api/config` 的脱敏补丁 JSON（绝不写入空密钥去清空已有密钥）。
    pub fn to_panel_patch_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "dryRun": self.dry_run,
            "botQq": self.bot_qq,
            "ownerQq": self.owner_qq,
            "ownerName": self.owner_name,
            "ownerLevel": self.owner_level,
            "gateway": self.gateway,
            "allow": {
                "private": self.allow.private,
                "groups": self.allow.groups,
            },
            "onebot": {
                "httpUrl": self.onebot.http_url,
                "wsUrl": self.onebot.ws_url,
                "timeoutMs": self.onebot.timeout_ms,
            },
            "snowluma": {
                "autoStart": self.snowluma.auto_start,
                "webuiPort": self.snowluma.webui_port,
                "autoAttach": self.snowluma.auto_attach,
            },
            "model": self.model,
            "visionModel": if self.vision_model.model.trim().is_empty() {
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
                "galleryShown": self.image_gen.gallery_shown,
            },
            "voice": {
                "enabled": self.voice.enabled,
                "engine": self.voice.engine,
                "voice": self.voice.voice,
                "rate": self.voice.rate,
                "pitch": self.voice.pitch,
                "autoChance": self.voice.auto_chance,
                "autoMaxChars": self.voice.auto_max_chars,
                "asr": self.voice.asr,
            },
            "stickers": self.stickers,
            "persona": self.persona,
            "diary": {
                "enabled": self.diary.enabled,
                "timesPerDay": self.diary.times_per_day,
                "windowStart": self.diary.window_start,
                "windowEnd": self.diary.window_end,
                "minGapMinutes": self.diary.min_gap_minutes,
                "attachImage": self.diary.attach_image,
                "visibility": self.diary.visibility,
            },
            "outboundPolicy": {
                "tier": self.outbound_policy.tier,
                "activePolicy": self.outbound_policy.active_policy,
            },
            "bili": {
                "enabled": self.bili.enabled,
            },
            "song": {
                "enabled": self.song.enabled,
                "ownerOnly": self.song.owner_only,
            },
            "local": self.local,
            "bridge": {
                "dshTools": self.bridge.dsh_tools,
                "http": self.bridge.http,
                "allowTargets": self.bridge.allow_targets,
            },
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
    pub body: String,
    pub chars: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotSimulateRequest {
    pub group_id: String,
    pub text: String,
    pub mentioned: bool,
    pub replied_to_bot: bool,
    pub from_owner: bool,
    pub hour: u8,
    pub sample_reply: Option<String>,
    /// 模拟发送者昵称与头衔（用于前端本地叠加鱼头衔预演提示）。
    pub sender_name: String,
    pub sender_title: String,
    pub is_group: bool,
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
    pub title_filter_verdict: String,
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
        }
    }
}

/// AuraBot 原生工坊向外冒泡的宿主异步动作枚举（彻底消灭任何外部浏览器跳转动作）。
#[derive(Debug, Clone)]
pub enum AurabotStudioAction {
    RefreshAll,
    ToggleEnabled(bool),
    ToggleDryRun(bool),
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
    ReloadModules,
    JumpToWaker,
}

/// AuraBot 原生工坊完整前端状态机。
pub struct AurabotStudioState {
    pub active_section: AurabotSection,
    pub springs: SpringPool,

    // 远端状态与脱敏配置基线
    pub status: AurabotRustStatus,
    pub saved_config: AurabotPublicConfigView,
    pub draft_config: AurabotPublicConfigView,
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
    pub chat_logs: Vec<AurabotLogEntry>,
    pub stickers: Vec<AurabotStickerView>,
    pub modules: Vec<AurabotModuleView>,

    // 交互筛选与表单草稿
    pub new_allowed_group: String,
    pub new_allowed_private: String,
    pub new_title_group: String,
    pub sticker_query: String,
    pub module_query: String,
    pub log_level: LogLevelFilter,
    pub log_query: String,

    // 离线模拟聊天台状态
    pub sim_is_group: bool,
    pub sim_group_id: String,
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

    // 备份与忙态提示
    pub busy: bool,
    pub saving: bool,
    pub backup_busy: bool,
    pub last_backup_preview: Option<String>,
    pub notice_text: Option<String>,
    pub notice_is_err: bool,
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
                description: "拦截受控头衔机器人日常刷屏，允许显式 @ 按单人+整群双锁放行并斩断乒乓链".to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "imagegen".to_string(),
                name: "生图与大图防断连管线".to_string(),
                description: "群聊分权冷却（主人免冷却）+ >1MB 优先 file:/// 绕开网关 2MB 上限".to_string(),
                enabled: true,
                builtin: true,
            },
            AurabotModuleView {
                id: "leak-guard".to_string(),
                name: "出站防泄露清洗".to_string(),
                description: "剥离 DSML/antml、内部备忘、system-reminder、空间日记头与孤立 HTML 碎片".to_string(),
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
                description: "Edge / Windows / CosyVoice / GPT-SoVITS / 火山豆包 / Breeze / Fish Audio".to_string(),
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
            },
            saved_config: default_cfg.clone(),
            draft_config: default_cfg,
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
            chat_logs: Vec::new(),
            stickers: Vec::new(),
            modules: default_modules,
            new_allowed_group: String::new(),
            new_allowed_private: String::new(),
            new_title_group: String::new(),
            sticker_query: String::new(),
            module_query: String::new(),
            log_level: LogLevelFilter::All,
            log_query: String::new(),
            sim_is_group: true,
            sim_group_id: "800000001".to_string(),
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
            busy: false,
            saving: false,
            backup_busy: false,
            last_backup_preview: None,
            notice_text: None,
            notice_is_err: false,
        };
        st.springs.snap("dirty_bar", 0.0);
        st
    }
}

impl AurabotStudioState {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn discard_draft(&mut self) {
        self.draft_config = self.saved_config.clone();
        self.dirty = false;
        self.notice_text = Some("已放弃未保存的本地草稿更改".to_string());
        self.notice_is_err = false;
    }

    /// 后端返回最新脱敏配置时同步基线（若当前无未保存草稿则同步草稿）。
    pub fn apply_remote_config(&mut self, cfg: AurabotPublicConfigView) {
        self.saved_config = cfg.clone();
        if !self.dirty {
            self.draft_config = cfg;
        }
        self.saving = false;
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
}
