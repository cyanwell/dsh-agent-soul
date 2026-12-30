//! 100% 兼容 `config.json` 的配置与编译期安全脱敏体系。
//!
//! 设计原则：
//! - 兼容本地 `v1.1.24` + 8 个增强字段 + 上游 `v1.3.2+` 高价值字段；
//! - `AurabotConfig::normalize()` 对全部数值、时间、白名单、头衔过滤做确定性范围钳制；
//! - `PublicAurabotConfig` 作为独立编译期类型，**物理不包含**任何明文 Token / Password / ApiKey / Cookie 字段，
//!   杜绝前端响应或日志打印回显密钥。

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::chat::group_policy::{GroupPolicy, GroupPolicyOverride};

/// 剥离字符串中的零宽字符并 trim。
pub fn strip_zero_width_trim(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(
                *c,
                '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{2060}'
            )
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// 仅提取数字（QQ 号清洗）。
pub fn clean_qq(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).collect()
}

/// 去重清洗 QQ 列表。
pub fn clean_qq_list(items: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for item in items {
        for part in item.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；'))
        {
            let q = clean_qq(part);
            if !q.is_empty() && seen.insert(q.clone()) {
                out.push(q);
            }
        }
    }
    out
}

/// 校验并归一 `HH:MM` 格式。
pub fn clean_hhmm(raw: &str, default_val: &str) -> String {
    let s = raw.trim();
    if let Some((h, m)) = s.split_once(':') {
        if (1..=2).contains(&h.len())
            && m.len() == 2
            && h.chars().all(|c| c.is_ascii_digit())
            && m.chars().all(|c| c.is_ascii_digit())
        {
            if let (Ok(hh), Ok(mm)) = (h.parse::<u8>(), m.parse::<u8>()) {
                if hh <= 23 && mm <= 59 {
                    return format!("{hh:02}:{mm:02}");
                }
            }
        }
    }
    default_val.to_string()
}

fn clamp_f64(v: f64, default_val: f64, lo: f64, hi: f64) -> f64 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        default_val
    }
}

fn is_abs_path(s: &str) -> bool {
    let b = s.as_bytes();
    if b.starts_with(b"/") {
        return true;
    }
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn secret_tail_hint(secret: &str) -> String {
    let s = secret.trim();
    if s.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = s.chars().collect();
    let tail: String = chars[chars.len().saturating_sub(4)..].iter().collect();
    format!("…{tail}")
}

/// 通用敏感凭据脱敏：替换 `sk-...`、`Bearer ...`、`access_token=...` 以及显式传入的密钥值。
pub fn redact_secrets(text: &str, extra_secrets: &[&str]) -> String {
    let mut s = text.to_string();
    for &sec in extra_secrets {
        let trimmed = sec.trim();
        if trimmed.len() >= 4 && s.contains(trimmed) {
            s = s.replace(trimmed, "***");
        }
    }
    s = redact_bearer_tokens(&s);
    s = redact_query_access_token(&s);
    s = redact_api_keys(&s);
    s
}

fn redact_bearer_tokens(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        if lower[i..].starts_with("bearer ") {
            out.push_str(&input[i..i + 7]);
            let mut j = i + 7;
            while j < bytes.len() && bytes[j] == b' ' {
                out.push(' ');
                j += 1;
            }
            let start = j;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric()
                    || matches!(bytes[j], b'.' | b'_' | b'~' | b'+' | b'/' | b'=' | b'-'))
            {
                j += 1;
            }
            if j - start >= 4 {
                out.push_str("***");
            } else {
                out.push_str(&input[start..j]);
            }
            i = j;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_query_access_token(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if lower[i..].starts_with("access_token=") {
            out.push_str(&input[i..i + 13]);
            let mut j = i + 13;
            let bytes = input.as_bytes();
            while j < bytes.len()
                && !matches!(bytes[j], b'&' | b' ' | b'\t' | b'\r' | b'\n' | b'"' | b'\'')
            {
                j += 1;
            }
            if j > i + 13 {
                out.push_str("***");
            }
            i = j;
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn redact_api_keys(input: &str) -> String {
    // 识别常见 `sk-...` / `ghp_...` / `AIza...` 长密钥串
    let prefixes = ["sk-", "ghp_", "gho_", "AIza"];
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let matched = prefixes.iter().find(|&&p| input[i..].starts_with(p));
        if let Some(&prefix) = matched {
            let mut j = i + prefix.len();
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'-'))
            {
                j += 1;
            }
            if j - i >= 16 {
                out.push_str("[REDACTED_KEY]");
                i = j;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AllowConfig {
    pub private: Vec<String>,
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OneBotEndpointConfig {
    pub http_url: String,
    pub ws_url: String,
    #[serde(alias = "token")]
    pub access_token: String,
    pub timeout_ms: u64,
}

impl Default for OneBotEndpointConfig {
    fn default() -> Self {
        Self {
            http_url: String::new(),
            ws_url: String::new(),
            access_token: String::new(),
            timeout_ms: 30_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SnowLumaConfig {
    pub dir: String,
    pub auto_start: bool,
    pub webui_port: u16,
    pub webui_password: String,
    pub password_auto: bool,
    pub auto_attach: bool,
    pub http_url: String,
    pub ws_url: String,
    pub http_token: String,
    pub ws_token: String,
}

impl Default for SnowLumaConfig {
    fn default() -> Self {
        Self {
            dir: r"C:\Aurabot\snowluma".to_string(),
            auto_start: true,
            webui_port: 5099,
            webui_password: String::new(),
            password_auto: false,
            auto_attach: true,
            http_url: String::new(),
            ws_url: String::new(),
            http_token: String::new(),
            ws_token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelConfig {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub reasoning_effort: String,
    pub vision: String,
    pub compaction_retain_ratio: f64,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            provider: String::new(),
            model: String::new(),
            base_url: String::new(),
            reasoning_effort: "low".to_string(),
            vision: "auto".to_string(),
            compaction_retain_ratio: 0.05,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MergeConfig {
    pub enabled: bool,
    pub wait_sec: f64,
    pub max_sec: f64,
    pub group_wait_sec: f64,
    pub group_max_sec: f64,
}

impl Default for MergeConfig {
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
pub struct TitleFilterConfig {
    pub enabled: bool,
    pub groups: Vec<String>,
    pub title: String,
    pub allow_at: bool,
    pub at_cooldown_sec: u64,
    pub group_at_cooldown_sec: u64,
    pub all_allowed_groups: bool,
}

impl Default for TitleFilterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            groups: Vec::new(),
            title: "大肥鱼".to_string(),
            allow_at: false,
            at_cooldown_sec: 300,
            group_at_cooldown_sec: 180,
            all_allowed_groups: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomImageParam {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomImageGenConfig {
    pub method: String,
    pub url: String,
    pub body_type: String,
    pub response_path: String,
    pub params: Vec<CustomImageParam>,
}

impl Default for CustomImageGenConfig {
    fn default() -> Self {
        Self {
            method: "GET".to_string(),
            url: String::new(),
            body_type: "json".to_string(),
            response_path: String::new(),
            params: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CodexImageGenConfig {
    pub model: String,
    pub quality: String,
    pub background: String,
}

impl Default for CodexImageGenConfig {
    fn default() -> Self {
        Self {
            model: "gpt-image-2".to_string(),
            quality: "auto".to_string(),
            background: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageGenConfig {
    pub enabled: bool,
    pub provider: String,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    /// 多模型池：非空时每次生图随机挑一个（空则回落到 model）。
    pub models: Vec<String>,
    pub size: String,
    pub shape: String,
    pub style_prompt: String,
    pub owner_only: bool,
    pub group_cooldown_sec: u64,
    pub see_own: bool,
    pub img2img: bool,
    pub allow_gif: bool,
    pub file_first_over_1mb: bool,
    pub gallery_shown: usize,
    pub character_ref_images: Vec<String>,
    pub character_ref_prompt: String,
    pub custom: CustomImageGenConfig,
    pub codex: CodexImageGenConfig,
}

impl Default for ImageGenConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "openai".to_string(),
            base_url: String::new(),
            api_key: String::new(),
            model: String::new(),
            models: Vec::new(),
            size: "1024x1024".to_string(),
            shape: "her".to_string(),
            style_prompt: String::new(),
            owner_only: true,
            group_cooldown_sec: 0,
            see_own: true,
            img2img: true,
            allow_gif: false,
            file_first_over_1mb: true,
            gallery_shown: 20,
            character_ref_images: Vec::new(),
            character_ref_prompt: String::new(),
            custom: CustomImageGenConfig::default(),
            codex: CodexImageGenConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceConfig {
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

impl Default for VoiceConfig {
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
pub struct StickersConfig {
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

impl Default for StickersConfig {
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
pub struct PersonaConfig {
    pub current: String,
}

impl Default for PersonaConfig {
    fn default() -> Self {
        Self {
            current: "dafeiyu".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSlotConfig {
    pub tts: bool,
    pub image: bool,
    pub song: bool,
    pub asr: bool,
    pub video: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilesConfig {
    pub enabled: bool,
    #[serde(alias = "maxMB")]
    pub max_mb: u32,
    pub image_by_path: bool,
}

impl Default for FilesConfig {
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
pub struct SecurityConfig {
    pub danger_confirm: bool,
    pub ssrf_mode: String,
    pub panel_remote_access: bool,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self {
            danger_confirm: true,
            ssrf_mode: "strict".to_string(),
            panel_remote_access: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CostConfig {
    pub off_peak: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ForwardConfig {
    pub expand_early: bool,
    pub expand_history: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QzoneSocialConfig {
    pub enabled: bool,
    pub reply_own: bool,
    pub comment_friends: bool,
    pub like: bool,
    pub friend_chance: f64,
    pub owner_chance: f64,
    pub max_per_day: u32,
    pub interval_min: u32,
}

impl Default for QzoneSocialConfig {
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
pub struct SpeakUpConfig {
    pub enabled: bool,
    pub idle_minutes: u32,
    pub min_interval_minutes: u32,
    pub max_interval_minutes: u32,
    pub max_per_day: u32,
    pub nudge: bool,
    pub awake_from: u8,
    pub awake_to: u8,
}

impl Default for SpeakUpConfig {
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
pub struct MoodConfig {
    pub enabled: bool,
    pub half_life_hours: f64,
    pub judge: bool,
}

impl Default for MoodConfig {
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
pub struct MemoryConfig {
    pub enabled: bool,
    pub recall_count: u32,
    pub daily_consolidate: bool,
    pub consolidate_times: Vec<String>,
}

impl Default for MemoryConfig {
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
pub struct DouyinConfig {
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

impl Default for DouyinConfig {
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
pub struct ModuleToggleConfig {
    pub enabled: bool,
    pub use_builtin: bool,
}

impl Default for ModuleToggleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            use_builtin: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupConfig {
    #[serde(flatten)]
    pub policy: GroupPolicy,
    pub overrides: BTreeMap<String, GroupPolicyOverride>,
}

impl Default for GroupConfig {
    fn default() -> Self {
        Self {
            policy: GroupPolicy::default(),
            overrides: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OutboundPolicyConfig {
    pub tier: String,
    pub active_policy: String,
}

impl Default for OutboundPolicyConfig {
    fn default() -> Self {
        Self {
            tier: "pass".to_string(),
            active_policy: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BiliConfig {
    pub enabled: bool,
    pub sessdata: String,
    pub bili_jct: String,
    pub cookie: String,
    pub ffmpeg_path: String,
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
    pub share_groups: Vec<String>,
    pub share_at_owner: bool,
    pub max_shares_per_day: u32,
    pub share_avoid_days: u32,
    pub share_interval_min_minutes: u32,
    pub share_interval_max_minutes: u32,
    pub share_weight_group: u32,
    pub share_weight_private: u32,
    pub like: bool,
    pub vision: bool,
    pub vision_frames: u32,
    pub shot_chance: f64,
}

impl Default for BiliConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sessdata: String::new(),
            bili_jct: String::new(),
            cookie: String::new(),
            ffmpeg_path: String::new(),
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
            share_groups: Vec::new(),
            share_at_owner: true,
            max_shares_per_day: 6,
            share_avoid_days: 7,
            share_interval_min_minutes: 90,
            share_interval_max_minutes: 180,
            share_weight_group: 1,
            share_weight_private: 3,
            like: false,
            vision: false,
            vision_frames: 6,
            shot_chance: 0.35,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SongConfig {
    pub enabled: bool,
    pub owner_only: bool,
    pub netease_cookie: String,
    pub pitch: i32,
    pub max_voice_sec: u32,
    pub clip_start: String,
    pub vocal_volume: f64,
    pub inst_volume: f64,
    pub pypi_mirror: String,
}

impl Default for SongConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            owner_only: true,
            netease_cookie: String::new(),
            pitch: 0,
            max_voice_sec: 120,
            clip_start: "auto".to_string(),
            vocal_volume: 1.0,
            inst_volume: 0.8,
            pypi_mirror: "auto".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BridgeConfig {
    pub dsh_tools: bool,
    pub http: bool,
    pub token: String,
    pub allow_targets: String,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            dsh_tools: false,
            http: false,
            token: String::new(),
            allow_targets: "whitelist".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DiaryConfig {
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
}

impl Default for DiaryConfig {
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
        }
    }
}

/// 完整 AuraBot 配置（100% 兼容本地 `v1.1.24` + 8 个增强 + 上游 `v1.3.2+` 高价值字段）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotConfig {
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
    pub allow: AllowConfig,
    /// 上游/扁平化别名兼容字段：归一化时会与 `allow.groups` 双向合并。
    #[serde(default)]
    pub allowed_groups: Vec<String>,
    pub files: FilesConfig,
    pub security: SecurityConfig,
    pub cost: CostConfig,
    pub forward: ForwardConfig,
    pub onebot: OneBotEndpointConfig,
    pub snowluma: SnowLumaConfig,
    pub model: ModelConfig,
    /// 上游 `v1.3.2+` 独立视觉模型槽位。
    pub vision_model: Option<ModelConfig>,
    /// 上游 `v1.3.2+` 上下文压缩水位阈值（0.30 ~ 0.98）。
    pub compaction_threshold: f64,
    pub merge: MergeConfig,
    pub group: GroupConfig,
    pub title_filter: TitleFilterConfig,
    pub image_gen: ImageGenConfig,
    pub voice: VoiceConfig,
    pub stickers: StickersConfig,
    pub persona: PersonaConfig,
    pub local: LocalSlotConfig,
    pub outbound_policy: OutboundPolicyConfig,
    pub qzone_social: QzoneSocialConfig,
    pub speak_up: SpeakUpConfig,
    pub mood: MoodConfig,
    pub memory: MemoryConfig,
    pub bili: BiliConfig,
    pub douyin: DouyinConfig,
    pub song: SongConfig,
    pub diary: DiaryConfig,
    pub bridge: BridgeConfig,
    pub modules: BTreeMap<String, ModuleToggleConfig>,
    pub profile_perms: BTreeMap<String, String>,
    pub safe_mode: bool,
    /// 保留老配置/扩展模块中的其它未知键，避免落盘丢字段。
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for AurabotConfig {
    fn default() -> Self {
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
            allow: AllowConfig::default(),
            allowed_groups: Vec::new(),
            files: FilesConfig::default(),
            security: SecurityConfig::default(),
            cost: CostConfig::default(),
            forward: ForwardConfig::default(),
            onebot: OneBotEndpointConfig::default(),
            snowluma: SnowLumaConfig::default(),
            model: ModelConfig::default(),
            vision_model: None,
            compaction_threshold: 0.80,
            merge: MergeConfig::default(),
            group: GroupConfig::default(),
            title_filter: TitleFilterConfig::default(),
            image_gen: ImageGenConfig::default(),
            voice: VoiceConfig::default(),
            stickers: StickersConfig::default(),
            persona: PersonaConfig::default(),
            local: LocalSlotConfig::default(),
            outbound_policy: OutboundPolicyConfig::default(),
            qzone_social: QzoneSocialConfig::default(),
            speak_up: SpeakUpConfig::default(),
            mood: MoodConfig::default(),
            memory: MemoryConfig::default(),
            bili: BiliConfig::default(),
            douyin: DouyinConfig::default(),
            song: SongConfig::default(),
            diary: DiaryConfig::default(),
            bridge: BridgeConfig::default(),
            modules: BTreeMap::new(),
            profile_perms: BTreeMap::new(),
            safe_mode: false,
            extra: BTreeMap::new(),
        }
    }
}

impl AurabotConfig {
    /// 从 JSON 字符串解析：先运行 JSON 预规范化（别名去重、宽容旧 JS 类型强转、旧嵌套 voice 迁移），再执行 `normalize()`。
    pub fn from_json_str(raw: &str) -> Result<Self, serde_json::Error> {
        let mut val: Value = serde_json::from_str(raw)?;
        pre_normalize_config_json(&mut val);
        let mut cfg: Self = serde_json::from_value(val)?;
        cfg.normalize();
        Ok(cfg)
    }

    /// 从磁盘读取 `config.json`（文件不存在时返回归一化默认配置）。
    pub fn load_from_path(path: &Path) -> Result<Self, std::io::Error> {
        if !path.exists() {
            let mut cfg = Self::default();
            cfg.normalize();
            return Ok(cfg);
        }
        let raw = fs::read_to_string(path)?;
        let raw = raw.trim_start_matches('\u{FEFF}');
        let mut val: Value = serde_json::from_str(raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        pre_normalize_config_json(&mut val);
        let mut cfg: Self = serde_json::from_value(val)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if !cfg.setup_done && !cfg.bot_qq.is_empty() && !cfg.owner_qq.is_empty() {
            cfg.setup_done = true;
        }
        cfg.normalize();
        Ok(cfg)
    }

    /// 原子落盘 `config.json`：
    /// - 唯一临时文件名（`<name>.<pid>.<nanos>.<seq>.tmp`），杜绝并发写同一个 `.tmp`；
    /// - 写入后 `sync_all()`；
    /// - Windows 短暂文件锁退避重试 `rename`（最多 5 次、20ms 递增退避）；
    /// - 落盘后立即回读验证 JSON 完整可解析，确保零半截写、零假成功。
    pub fn save_to_path(&self, path: &Path) -> Result<(), std::io::Error> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

        let normalized = self.clone().normalized();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let pid = std::process::id();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json");
        let tmp_name = format!("{file_name}.{pid}.{nanos}.{seq}.tmp");
        let tmp = match path.parent() {
            Some(parent) => parent.join(tmp_name),
            None => Path::new(&tmp_name).to_path_buf(),
        };

        let body = serde_json::to_string_pretty(&normalized)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let bytes = format!("{body}\n");

        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes.as_bytes())?;
            let _ = f.sync_all();
        }

        let mut last_err: Option<std::io::Error> = None;
        let max_attempts = 5u32;
        for attempt in 1..=max_attempts {
            match fs::rename(&tmp, path) {
                Ok(()) => {
                    last_err = None;
                    break;
                }
                Err(err) => {
                    let retryable = matches!(
                        err.kind(),
                        std::io::ErrorKind::PermissionDenied
                            | std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::AlreadyExists
                    ) || matches!(err.raw_os_error(), Some(5 | 32 | 33 | 183));
                    last_err = Some(err);
                    if retryable && attempt < max_attempts {
                        std::thread::sleep(Duration::from_millis(20 * u64::from(attempt)));
                        continue;
                    }
                    break;
                }
            }
        }

        if let Some(err) = last_err {
            let _ = fs::remove_file(&tmp);
            return Err(err);
        }

        // 写后立即回读验证磁盘 JSON 完整可解析
        let verify_raw = fs::read_to_string(path)?;
        let verify_clean = verify_raw.trim_start_matches('\u{FEFF}');
        let _: Value = serde_json::from_str(verify_clean).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("落盘后回读 JSON 校验失败: {e}"),
            )
        })?;
        Ok(())
    }

    /// 返回归一化后的新副本。
    pub fn normalized(mut self) -> Self {
        self.normalize();
        self
    }

    /// 全字段范围钳制与规范化（与 `src/aurabot/src/core/config.js` 对齐）。
    pub fn normalize(&mut self) {
        self.bot_qq = clean_qq(&self.bot_qq);
        self.owner_qq = clean_qq(&self.owner_qq);
        if self.owner_name.trim().is_empty() {
            self.owner_name = "主人".to_string();
        }
        if !matches!(self.owner_level.as_str(), "full" | "social" | "chat") {
            self.owner_level = "full".to_string();
        }
        self.gateway = if self.gateway == "onebot" {
            "onebot".to_string()
        } else {
            "snowluma".to_string()
        };

        self.workspace_dir = self.workspace_dir.trim().to_string();
        if !self.workspace_dir.is_empty() && !is_abs_path(&self.workspace_dir) {
            self.workspace_dir.clear();
        }

        // 合并 `allow.groups` 与扁平别名 `allowedGroups`
        let mut combined_groups = self.allow.groups.clone();
        combined_groups.extend(self.allowed_groups.clone());
        let cleaned_groups = clean_qq_list(&combined_groups);
        self.allow.groups = cleaned_groups.clone();
        self.allowed_groups = cleaned_groups;
        self.allow.private = clean_qq_list(&self.allow.private);

        // OneBot & SnowLuma
        self.onebot.timeout_ms = self.onebot.timeout_ms.clamp(1_000, 120_000);
        if self.snowluma.webui_port == 0 {
            self.snowluma.webui_port = 5099;
        }

        // Model & compactionThreshold
        if !matches!(self.model.vision.as_str(), "auto" | "on" | "off") {
            self.model.vision = "auto".to_string();
        }
        self.compaction_threshold = clamp_f64(self.compaction_threshold, 0.80, 0.30, 0.98);

        // Merge
        self.merge.wait_sec = clamp_f64(self.merge.wait_sec, 2.5, 0.0, 30.0);
        self.merge.max_sec = clamp_f64(self.merge.max_sec, 8.0, 0.0, 60.0).max(self.merge.wait_sec);
        self.merge.group_wait_sec = clamp_f64(self.merge.group_wait_sec, 5.0, 0.0, 60.0);
        self.merge.group_max_sec =
            clamp_f64(self.merge.group_max_sec, 15.0, 0.0, 120.0).max(self.merge.group_wait_sec);

        // Group policy
        self.group.policy.normalize();
        for ov in self.group.overrides.values_mut() {
            ov.normalize();
        }

        // TitleFilter
        self.title_filter.groups = clean_qq_list(&self.title_filter.groups);
        let cleaned_title: String = strip_zero_width_trim(&self.title_filter.title)
            .chars()
            .take(30)
            .collect();
        self.title_filter.title = if cleaned_title.is_empty() {
            "大肥鱼".to_string()
        } else {
            cleaned_title
        };
        self.title_filter.at_cooldown_sec = self.title_filter.at_cooldown_sec.clamp(10, 86_400);
        self.title_filter.group_at_cooldown_sec =
            self.title_filter.group_at_cooldown_sec.clamp(10, 86_400);

        // ImageGen
        self.image_gen.group_cooldown_sec = self.image_gen.group_cooldown_sec.clamp(0, 86_400);
        self.image_gen.gallery_shown = self.image_gen.gallery_shown.clamp(1, 50);
        // 多模型池：去零宽/去空/去重/保序，最多 16 个
        let mut seen_models = BTreeSet::new();
        self.image_gen.models = self
            .image_gen
            .models
            .iter()
            .map(|m| strip_zero_width_trim(m))
            .filter(|m| !m.is_empty() && seen_models.insert(m.clone()))
            .take(16)
            .collect();
        if !is_valid_size(&self.image_gen.size) {
            self.image_gen.size = "1024x1024".to_string();
        }
        if !matches!(
            self.image_gen.shape.as_str(),
            "her" | "square" | "portrait" | "landscape" | "wide"
        ) {
            self.image_gen.shape = "her".to_string();
        }
        if !matches!(
            self.image_gen.provider.as_str(),
            "openai" | "custom" | "codex"
        ) {
            self.image_gen.provider = "openai".to_string();
        }
        self.image_gen.custom.method = if self.image_gen.custom.method.eq_ignore_ascii_case("POST")
        {
            "POST".to_string()
        } else {
            "GET".to_string()
        };
        self.image_gen.custom.body_type = if self.image_gen.custom.body_type == "form" {
            "form".to_string()
        } else {
            "json".to_string()
        };
        self.image_gen.custom.url = self
            .image_gen
            .custom
            .url
            .trim()
            .chars()
            .take(2000)
            .collect();
        self.image_gen
            .custom
            .params
            .retain(|p| !p.key.trim().is_empty());
        self.image_gen.custom.params.truncate(30);

        // Voice
        self.voice.engine = self.voice.engine.trim().to_ascii_lowercase();
        if self.voice.engine == "breezeblue" {
            self.voice.engine = "breeze".to_string();
        }
        if !matches!(
            self.voice.engine.as_str(),
            "auto"
                | "edge"
                | "windows"
                | "cosyvoice"
                | "gptsovits"
                | "volcano"
                | "breeze"
                | "minimax"
                | "fish"
                | "http"
        ) {
            self.voice.engine = "auto".to_string();
        }
        self.voice.breeze_voice_id = self.voice.breeze_voice_id.trim().to_string();
        self.voice.breeze_voice_id_en = self.voice.breeze_voice_id_en.trim().to_string();
        self.voice.breeze_voice_id_ja = self.voice.breeze_voice_id_ja.trim().to_string();
        self.voice.breeze_key_file = self.voice.breeze_key_file.trim().to_string();
        self.voice.auto_chance = clamp_f64(self.voice.auto_chance, 0.15, 0.0, 1.0);
        self.voice.auto_max_chars = self.voice.auto_max_chars.clamp(1, 500);
        self.voice.rate = normalize_signed_unit(&self.voice.rate, "%", -50, 50);
        self.voice.pitch = normalize_signed_unit(&self.voice.pitch, "Hz", -80, 80);
        if !matches!(self.voice.cloud_asr_prefer.as_str(), "qq" | "cloud") {
            self.voice.cloud_asr_prefer = "qq".to_string();
        }
        if !matches!(self.voice.breeze_mode.as_str(), "cloud" | "local") {
            self.voice.breeze_mode = "cloud".to_string();
        }

        // Stickers
        self.stickers.auto_chance = clamp_f64(self.stickers.auto_chance, 0.35, 0.0, 1.0);
        self.stickers.react_chance = clamp_f64(self.stickers.react_chance, 0.15, 0.0, 1.0);
        self.stickers.react_max_per_hour = self.stickers.react_max_per_hour.clamp(0, 100);
        if !matches!(
            self.stickers.collect_from.as_str(),
            "owner" | "whitelist" | "all"
        ) {
            self.stickers.collect_from = "owner".to_string();
        }
        self.stickers.max_per_hour = self.stickers.max_per_hour.clamp(0, 200);
        self.stickers.max_library = self.stickers.max_library.clamp(20, 2000);

        // Files / Security / Approval / Social / Bili / Douyin / Song / Memory
        self.approval_timeout_sec = self.approval_timeout_sec.clamp(30, 1800);
        self.files.max_mb = self.files.max_mb.clamp(1, 2048);
        if !matches!(self.security.ssrf_mode.as_str(), "strict" | "balanced") {
            self.security.ssrf_mode = "strict".to_string();
        }
        self.qzone_social.friend_chance =
            clamp_f64(self.qzone_social.friend_chance, 0.30, 0.0, 1.0);
        self.qzone_social.owner_chance = clamp_f64(self.qzone_social.owner_chance, 0.70, 0.0, 1.0);
        self.qzone_social.max_per_day = self.qzone_social.max_per_day.clamp(0, 50);
        self.qzone_social.interval_min = self.qzone_social.interval_min.clamp(5, 1440);
        self.speak_up.idle_minutes = self.speak_up.idle_minutes.clamp(5, 1440);
        self.speak_up.min_interval_minutes = self.speak_up.min_interval_minutes.clamp(5, 1440);
        self.speak_up.max_interval_minutes = self
            .speak_up
            .max_interval_minutes
            .clamp(self.speak_up.min_interval_minutes, 2880);
        self.speak_up.max_per_day = self.speak_up.max_per_day.clamp(0, 20);
        self.speak_up.awake_from = self.speak_up.awake_from.min(23);
        self.speak_up.awake_to = self.speak_up.awake_to.min(23);
        self.mood.half_life_hours = clamp_f64(self.mood.half_life_hours, 3.0, 0.25, 72.0);
        self.memory.recall_count = self.memory.recall_count.clamp(0, 20);
        self.bili.interval_hours = self.bili.interval_hours.clamp(1, 48);
        self.bili.max_runs_per_day = self.bili.max_runs_per_day.clamp(0, 24);
        self.bili.per_run = self.bili.per_run.clamp(1, 8);
        {
            let mut seen = std::collections::HashSet::new();
            self.bili.share_groups = self
                .bili
                .share_groups
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && seen.insert(s.clone()))
                .collect();
        }
        self.bili.max_shares_per_day = self.bili.max_shares_per_day.clamp(0, 50);
        self.bili.share_avoid_days = self.bili.share_avoid_days.clamp(0, 90);
        self.bili.share_interval_min_minutes = self.bili.share_interval_min_minutes.clamp(5, 1440);
        self.bili.share_interval_max_minutes = self
            .bili
            .share_interval_max_minutes
            .clamp(self.bili.share_interval_min_minutes, 2880);
        self.bili.share_weight_group = self.bili.share_weight_group.clamp(0, 100);
        self.bili.share_weight_private = self.bili.share_weight_private.clamp(0, 100);
        self.bili.vision_frames = self.bili.vision_frames.clamp(2, 12);
        self.bili.shot_chance = clamp_f64(self.bili.shot_chance, 0.35, 0.0, 1.0);
        self.douyin.interval_hours = self.douyin.interval_hours.clamp(1, 48);
        self.douyin.max_runs_per_day = self.douyin.max_runs_per_day.clamp(0, 24);
        self.douyin.per_run = self.douyin.per_run.clamp(1, 10);
        self.douyin.max_watch_per_day = self.douyin.max_watch_per_day.clamp(0, 200);
        if !matches!(
            self.douyin.share_bias.as_str(),
            "stingy" | "normal" | "proactive"
        ) {
            self.douyin.share_bias = "proactive".to_string();
        }
        if !matches!(self.douyin.share_to.as_str(), "douyin" | "qq" | "both") {
            self.douyin.share_to = "douyin".to_string();
        }
        self.song.pitch = self.song.pitch.clamp(-24, 24);
        self.song.max_voice_sec = self.song.max_voice_sec.clamp(15, 600);
        self.song.vocal_volume = clamp_f64(self.song.vocal_volume, 1.0, 0.2, 2.0);
        self.song.inst_volume = clamp_f64(self.song.inst_volume, 0.8, 0.1, 2.0);
        if !matches!(self.song.clip_start.as_str(), "auto" | "head") {
            self.song.clip_start = "auto".to_string();
        }
        if !matches!(self.song.pypi_mirror.as_str(), "auto" | "cn" | "off") {
            self.song.pypi_mirror = "auto".to_string();
        }
        self.model.compaction_retain_ratio =
            clamp_f64(self.model.compaction_retain_ratio, 0.05, 0.01, 0.50);

        // Diary
        self.diary.times_per_day = self.diary.times_per_day.clamp(0, 6);
        self.diary.window_start = clean_hhmm(&self.diary.window_start, "10:00");
        self.diary.window_end = clean_hhmm(&self.diary.window_end, "23:30");
        self.diary.min_gap_minutes = self.diary.min_gap_minutes.clamp(0, 1440);
        self.diary.min_chars = self.diary.min_chars.clamp(10, 500);
        self.diary.max_chars = self.diary.max_chars.clamp(20, 1000);
        if !matches!(
            self.diary.visibility.as_str(),
            "all" | "friends" | "selected" | "self" | "excluded"
        ) {
            self.diary.visibility = "all".to_string();
        }

        // Outbound policy
        if !matches!(
            self.outbound_policy.tier.as_str(),
            "pass" | "gate" | "broker"
        ) {
            self.outbound_policy.tier = "pass".to_string();
        }
        if self.outbound_policy.active_policy == "speakup" {
            self.outbound_policy.active_policy = "purpose".to_string();
        } else if !matches!(
            self.outbound_policy.active_policy.as_str(),
            "purpose" | "auto"
        ) {
            self.outbound_policy.active_policy = "auto".to_string();
        }

        // Bridge
        if !matches!(self.bridge.allow_targets.as_str(), "whitelist" | "owner") {
            self.bridge.allow_targets = "whitelist".to_string();
        }
    }

    /// 转换为**编译期安全脱敏**结构体，绝不携带任何明文凭据。
    pub fn to_public(&self) -> PublicAurabotConfig {
        PublicAurabotConfig {
            enabled: self.enabled,
            dry_run: self.dry_run,
            debug: self.debug,
            setup_done: self.setup_done,
            bot_qq: self.bot_qq.clone(),
            owner_qq: self.owner_qq.clone(),
            owner_name: self.owner_name.clone(),
            owner_level: self.owner_level.clone(),
            long_tasks: self.long_tasks,
            approval_notify: self.approval_notify,
            approval_via_qq: self.approval_via_qq,
            approval_timeout_sec: self.approval_timeout_sec,
            subagent_background: self.subagent_background,
            gateway: self.gateway.clone(),
            workspace_dir: self.workspace_dir.clone(),
            allow: self.allow.clone(),
            allowed_groups: self.allowed_groups.clone(),
            files: self.files.clone(),
            security: self.security.clone(),
            cost: self.cost.clone(),
            forward: self.forward.clone(),
            onebot: PublicOneBotEndpointConfig {
                http_url: self.onebot.http_url.clone(),
                ws_url: self.onebot.ws_url.clone(),
                access_token_set: !self.onebot.access_token.trim().is_empty(),
                timeout_ms: self.onebot.timeout_ms,
            },
            snowluma: PublicSnowLumaConfig {
                dir: self.snowluma.dir.clone(),
                auto_start: self.snowluma.auto_start,
                webui_port: self.snowluma.webui_port,
                webui_password_set: !self.snowluma.webui_password.trim().is_empty(),
                password_auto: self.snowluma.password_auto,
                auto_attach: self.snowluma.auto_attach,
                http_url: self.snowluma.http_url.clone(),
                ws_url: self.snowluma.ws_url.clone(),
                http_token_set: !self.snowluma.http_token.trim().is_empty(),
                ws_token_set: !self.snowluma.ws_token.trim().is_empty(),
            },
            model: self.model.clone(),
            vision_model: self.vision_model.clone(),
            compaction_threshold: self.compaction_threshold,
            merge: self.merge.clone(),
            group: self.group.clone(),
            title_filter: self.title_filter.clone(),
            image_gen: PublicImageGenConfig {
                enabled: self.image_gen.enabled,
                provider: self.image_gen.provider.clone(),
                base_url: self.image_gen.base_url.clone(),
                api_key_set: !self.image_gen.api_key.trim().is_empty(),
                model: self.image_gen.model.clone(),
                models: self.image_gen.models.clone(),
                size: self.image_gen.size.clone(),
                shape: self.image_gen.shape.clone(),
                style_prompt: self.image_gen.style_prompt.clone(),
                owner_only: self.image_gen.owner_only,
                group_cooldown_sec: self.image_gen.group_cooldown_sec,
                see_own: self.image_gen.see_own,
                img2img: self.image_gen.img2img,
                allow_gif: self.image_gen.allow_gif,
                file_first_over_1mb: self.image_gen.file_first_over_1mb,
                gallery_shown: self.image_gen.gallery_shown,
                character_ref_images: self.image_gen.character_ref_images.clone(),
                character_ref_prompt: self.image_gen.character_ref_prompt.clone(),
                custom: self.image_gen.custom.clone(),
                codex: self.image_gen.codex.clone(),
            },
            voice: PublicVoiceConfig {
                enabled: self.voice.enabled,
                engine: self.voice.engine.clone(),
                voice: self.voice.voice.clone(),
                rate: self.voice.rate.clone(),
                pitch: self.voice.pitch.clone(),
                auto_chance: self.voice.auto_chance,
                auto_max_chars: self.voice.auto_max_chars,
                asr: self.voice.asr,
                emoji_separate: self.voice.emoji_separate,
                cosyvoice_url: self.voice.cosyvoice_url.clone(),
                cosyvoice_spk_id: self.voice.cosyvoice_spk_id.clone(),
                cosyvoice_mode: self.voice.cosyvoice_mode.clone(),
                gptsovits_url: self.voice.gptsovits_url.clone(),
                http_url_template: redact_secrets(&self.voice.http_url_template, &[]),
                volcano_voice_type: self.voice.volcano_voice_type.clone(),
                breeze_mode: self.voice.breeze_mode.clone(),
                breeze_url: self.voice.breeze_url.clone(),
                breeze_voice_id: self.voice.breeze_voice_id.clone(),
                breeze_voice_id_en: self.voice.breeze_voice_id_en.clone(),
                breeze_voice_id_ja: self.voice.breeze_voice_id_ja.clone(),
                breeze_key_file_set: !self.voice.breeze_key_file.trim().is_empty(),
                minimax_voice_id: self.voice.minimax_voice_id.clone(),
                minimax_model: self.voice.minimax_model.clone(),
                fish_reference_id: self.voice.fish_reference_id.clone(),
                cloud_asr_provider: self.voice.cloud_asr_provider.clone(),
                cloud_asr_base_url: self.voice.cloud_asr_base_url.clone(),
                cloud_asr_model: self.voice.cloud_asr_model.clone(),
                cloud_asr_prefer: self.voice.cloud_asr_prefer.clone(),
            },
            stickers: self.stickers.clone(),
            persona: self.persona.clone(),
            local: self.local.clone(),
            outbound_policy: self.outbound_policy.clone(),
            qzone_social: self.qzone_social.clone(),
            speak_up: self.speak_up.clone(),
            mood: self.mood.clone(),
            memory: self.memory.clone(),
            bili: PublicBiliConfig {
                enabled: self.bili.enabled,
                sessdata_set: !self.bili.sessdata.trim().is_empty(),
                sessdata_hint: secret_tail_hint(&self.bili.sessdata),
                bili_jct_set: !self.bili.bili_jct.trim().is_empty(),
                bili_jct_hint: secret_tail_hint(&self.bili.bili_jct),
                cookie_set: !self.bili.cookie.trim().is_empty(),
                ffmpeg_path: self.bili.ffmpeg_path.clone(),
                auto_browse: self.bili.auto_browse,
                offpeak: self.bili.offpeak,
                interval_hours: self.bili.interval_hours,
                max_runs_per_day: self.bili.max_runs_per_day,
                per_run: self.bili.per_run,
                min_views: self.bili.min_views,
                max_age_days: self.bili.max_age_days,
                comment: self.bili.comment,
                max_comments_per_day: self.bili.max_comments_per_day,
                reply: self.bili.reply,
                max_replies_per_day: self.bili.max_replies_per_day,
                danmaku_enabled: self.bili.danmaku_enabled,
                auto_danmaku: self.bili.auto_danmaku,
                share_to_owner: self.bili.share_to_owner,
                share_groups: self.bili.share_groups.clone(),
                share_at_owner: self.bili.share_at_owner,
                max_shares_per_day: self.bili.max_shares_per_day,
                share_avoid_days: self.bili.share_avoid_days,
                share_interval_min_minutes: self.bili.share_interval_min_minutes,
                share_interval_max_minutes: self.bili.share_interval_max_minutes,
                share_weight_group: self.bili.share_weight_group,
                share_weight_private: self.bili.share_weight_private,
                like: self.bili.like,
                vision: self.bili.vision,
                vision_frames: self.bili.vision_frames,
                shot_chance: self.bili.shot_chance,
            },
            douyin: self.douyin.clone(),
            song: PublicSongConfig {
                enabled: self.song.enabled,
                owner_only: self.song.owner_only,
                netease_cookie_set: !self.song.netease_cookie.trim().is_empty(),
                pitch: self.song.pitch,
                max_voice_sec: self.song.max_voice_sec,
                clip_start: self.song.clip_start.clone(),
                vocal_volume: self.song.vocal_volume,
                inst_volume: self.song.inst_volume,
                pypi_mirror: self.song.pypi_mirror.clone(),
            },
            diary: self.diary.clone(),
            bridge: PublicBridgeConfig {
                dsh_tools: self.bridge.dsh_tools,
                http: self.bridge.http,
                token_set: !self.bridge.token.trim().is_empty(),
                allow_targets: self.bridge.allow_targets.clone(),
            },
            modules: self.modules.clone(),
            profile_perms: self.profile_perms.clone(),
            safe_mode: self.safe_mode,
            chat_models: self
                .extra
                .get("chatModels")
                .or_else(|| self.extra.get("chat_models"))
                .map(sanitize_public_extra_value),
        }
    }
}

/// `merge_from_panel_guarded` 的合并结果：包含归一化后的新配置与可读警告列表。
#[derive(Debug, Clone)]
pub struct PanelMergeResult {
    pub config: AurabotConfig,
    pub warnings: Vec<String>,
    pub migrated_keys: Vec<String>,
}

/// 面板局部保存合并（带核心字段防清零守卫与守护开关透明提示）：
/// - 未填写（空字符串）的敏感字段保留原值；显式传 `null` 则清空；
/// - 预规范化别名键与旧类型（`botQQ`→`botQq`、`ownerQQ`→`ownerQq`），防止 serde duplicate field 崩溃；
/// - 修复 `allow.groups` 与 `allowedGroups` 单侧更新导致删除群复活；
/// - `group.overrides` 显式传入时整图替换，确保删掉的单群覆盖不会复活；
/// - 核心保护字段（`botQq`、`ownerQq`、`allow.groups`、`allow.private`、非默认 `ownerName`）
///   在未显式传 `forceReset: true` / `allowClear: true` 时禁止从非空被误清空，并在 `warnings` 中明确说明；
/// - 当 `snowluma.autoStart` 或 `snowluma.autoAttach` 从 `true` 被翻为 `false` 时，在 `warnings` 中附加可读提示。
impl AurabotConfig {
    pub fn merge_from_panel(current: &Self, incoming: &Value) -> Result<Self, serde_json::Error> {
        Ok(Self::merge_from_panel_guarded(current, incoming)?.config)
    }

    pub fn merge_from_panel_guarded(
        current: &Self,
        incoming: &Value,
    ) -> Result<PanelMergeResult, serde_json::Error> {
        let mut base = serde_json::to_value(current)?;
        let mut normalized_incoming = incoming.clone();

        // 提取显式清空授权标志（绝不落盘进 extra）
        let allow_clear = normalized_incoming
            .as_object_mut()
            .map(|obj| {
                let force = obj
                    .remove("forceReset")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let clear = obj
                    .remove("allowClear")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                force || clear
            })
            .unwrap_or(false);

        let migrated_keys = pre_normalize_config_json_with_notes(&mut normalized_incoming);

        // 记录删除防复活与整图替换意图
        let has_allow_groups = get_json_path(&normalized_incoming, &["allow", "groups"]).is_some();
        let has_allowed_groups = get_json_path(&normalized_incoming, &["allowedGroups"]).is_some();
        let explicit_overrides =
            get_json_path(&normalized_incoming, &["group", "overrides"]).cloned();

        deep_merge_json(&mut base, &normalized_incoming);

        if has_allow_groups && !has_allowed_groups {
            if let Some(g) = get_json_path(&normalized_incoming, &["allow", "groups"]).cloned() {
                set_json_path(&mut base, &["allowedGroups"], g);
            }
        } else if has_allowed_groups && !has_allow_groups {
            if let Some(g) = get_json_path(&normalized_incoming, &["allowedGroups"]).cloned() {
                set_json_path(&mut base, &["allow", "groups"], g);
            }
        }

        if let Some(ov_val) = explicit_overrides {
            let replacement = if ov_val.is_object() {
                ov_val
            } else {
                Value::Object(serde_json::Map::new())
            };
            set_json_path(&mut base, &["group", "overrides"], replacement);
        }

        // 敏感字段路径：空字符串保留 current，null 清空
        let secret_paths: &[&[&str]] = &[
            &["onebot", "accessToken"],
            &["snowluma", "webuiPassword"],
            &["snowluma", "httpToken"],
            &["snowluma", "wsToken"],
            &["imageGen", "apiKey"],
            &["voice", "breezeKeyFile"],
            &["bili", "sessdata"],
            &["bili", "biliJct"],
            &["bili", "cookie"],
            &["song", "neteaseCookie"],
        ];

        let cur_val = serde_json::to_value(current)?;
        for path in secret_paths {
            let inc_v = get_json_path(&normalized_incoming, path);
            match inc_v {
                Some(Value::Null) => set_json_path(&mut base, path, Value::String(String::new())),
                None | Some(Value::String(_))
                    if inc_v
                        .and_then(Value::as_str)
                        .map(|s| s.is_empty())
                        .unwrap_or(true) =>
                {
                    if let Some(old) = get_json_path(&cur_val, path).cloned() {
                        set_json_path(&mut base, path, old);
                    }
                }
                _ => {}
            }
        }
        // bridge.token 不允许由面板改写，始终保留原值
        if let Some(old_tok) = get_json_path(&cur_val, &["bridge", "token"]).cloned() {
            set_json_path(&mut base, &["bridge", "token"], old_tok);
        }

        pre_normalize_config_json(&mut base);
        let mut next: Self = serde_json::from_value(base)?;
        next.normalize();

        let mut warnings: Vec<String> = Vec::new();

        // 防未水合整份回写误清零守卫（除非显式 forceReset: true / allowClear: true）
        if !allow_clear {
            if !current.bot_qq.trim().is_empty() && next.bot_qq.trim().is_empty() {
                next.bot_qq = current.bot_qq.clone();
                warnings.push(
                    "已拦截对 botQq 的误清空（当前配置非空；如确需重置请显式传 allowClear=true 或 forceReset=true）"
                        .to_string(),
                );
            }
            if !current.owner_qq.trim().is_empty() && next.owner_qq.trim().is_empty() {
                next.owner_qq = current.owner_qq.clone();
                warnings.push(
                    "已拦截对 ownerQq 的误清空（当前配置非空；如确需重置请显式传 allowClear=true 或 forceReset=true）"
                        .to_string(),
                );
            }
            if !current.allow.groups.is_empty() && next.allow.groups.is_empty() {
                next.allow.groups = current.allow.groups.clone();
                next.allowed_groups = current.allow.groups.clone();
                warnings.push(
                    "已拦截对 allow.groups 的整表清空（当前白名单群非空；如确需全部清空请显式传 allowClear=true）"
                        .to_string(),
                );
            }
            if !current.allow.private.is_empty() && next.allow.private.is_empty() {
                next.allow.private = current.allow.private.clone();
                warnings.push(
                    "已拦截对 allow.private 的整表清空（当前私聊白名单非空；如确需全部清空请显式传 allowClear=true）"
                        .to_string(),
                );
            }
            let cur_owner_name = current.owner_name.trim();
            let incoming_owner_name = normalized_incoming
                .get("ownerName")
                .and_then(Value::as_str)
                .map(str::trim);
            if !cur_owner_name.is_empty()
                && cur_owner_name != "主人"
                && incoming_owner_name
                    .map(|s| s.is_empty() || s == "主人")
                    .unwrap_or(false)
            {
                next.owner_name = current.owner_name.clone();
                warnings.push(
                    "已拦截将自定义 ownerName 退回默认值「主人」（如确需重置请显式传 allowClear=true 或 forceReset=true）"
                        .to_string(),
                );
            }
        }

        // 守护开关被翻为 false 时附加透明提示（不阻断显式关闭）
        if current.snowluma.auto_start && !next.snowluma.auto_start {
            warnings.push(
                "提示：snowluma.autoStart 已从 true 变更为 false（SnowLuma 将不再随启动自动拉起）"
                    .to_string(),
            );
        }
        if current.snowluma.auto_attach && !next.snowluma.auto_attach {
            warnings.push(
                "提示：snowluma.autoAttach 已从 true 变更为 false（SnowLuma 将不再自动附着注入 QQ 进程）"
                    .to_string(),
            );
        }

        next.normalize();
        Ok(PanelMergeResult {
            config: next,
            warnings,
            migrated_keys,
        })
    }

    /// 返回当前生效的 OneBot HTTP URL（优先 `snowluma.http_url`，回退 `onebot.http_url`；`gateway=onebot` 时反向）。
    pub fn effective_http_url(&self) -> &str {
        if self.gateway.eq_ignore_ascii_case("snowluma") {
            if !self.snowluma.http_url.trim().is_empty() {
                return self.snowluma.http_url.trim();
            }
            return self.onebot.http_url.trim();
        }
        if !self.onebot.http_url.trim().is_empty() {
            self.onebot.http_url.trim()
        } else {
            self.snowluma.http_url.trim()
        }
    }

    /// 返回当前生效的 OneBot WS URL（按 gateway 优先，另一侧非空时自动平滑回退）。
    pub fn effective_ws_url(&self) -> &str {
        if self.gateway.eq_ignore_ascii_case("snowluma") {
            if !self.snowluma.ws_url.trim().is_empty() {
                return self.snowluma.ws_url.trim();
            }
            return self.onebot.ws_url.trim();
        }
        if !self.onebot.ws_url.trim().is_empty() {
            self.onebot.ws_url.trim()
        } else {
            self.snowluma.ws_url.trim()
        }
    }

    /// 返回当前生效的 HTTP Token（仅供内存内部调用，严禁回显）。
    /// 优先使用 `snowluma.httpToken`（非空时），再回落 `onebot.accessToken`（严禁拿 `snowluma.wsToken` 跨通道充当 HTTP Token）。
    pub fn effective_http_token(&self) -> &str {
        if !self.snowluma.http_token.trim().is_empty() {
            self.snowluma.http_token.trim()
        } else {
            self.onebot.access_token.trim()
        }
    }

    /// 返回当前生效的 WS Token（仅供内存内部调用，严禁回显）。
    /// 优先使用 `snowluma.wsToken`（非空时），再回落 `onebot.accessToken`（严禁拿 `snowluma.httpToken` 跨通道充当 WS Token）。
    pub fn effective_ws_token(&self) -> &str {
        if !self.snowluma.ws_token.trim().is_empty() {
            self.snowluma.ws_token.trim()
        } else {
            self.onebot.access_token.trim()
        }
    }
}

/// ── 编译期安全脱敏结构体族（物理移除所有明文凭据字段） ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicOneBotEndpointConfig {
    pub http_url: String,
    pub ws_url: String,
    pub access_token_set: bool,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicSnowLumaConfig {
    pub dir: String,
    pub auto_start: bool,
    pub webui_port: u16,
    pub webui_password_set: bool,
    pub password_auto: bool,
    pub auto_attach: bool,
    pub http_url: String,
    pub ws_url: String,
    pub http_token_set: bool,
    pub ws_token_set: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicImageGenConfig {
    pub enabled: bool,
    pub provider: String,
    pub base_url: String,
    pub api_key_set: bool,
    pub model: String,
    pub models: Vec<String>,
    pub size: String,
    pub shape: String,
    pub style_prompt: String,
    pub owner_only: bool,
    pub group_cooldown_sec: u64,
    pub see_own: bool,
    pub img2img: bool,
    pub allow_gif: bool,
    pub file_first_over_1mb: bool,
    pub gallery_shown: usize,
    pub character_ref_images: Vec<String>,
    pub character_ref_prompt: String,
    pub custom: CustomImageGenConfig,
    pub codex: CodexImageGenConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicBiliConfig {
    pub enabled: bool,
    pub sessdata_set: bool,
    pub sessdata_hint: String,
    pub bili_jct_set: bool,
    pub bili_jct_hint: String,
    pub cookie_set: bool,
    pub ffmpeg_path: String,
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
    pub share_groups: Vec<String>,
    pub share_at_owner: bool,
    pub max_shares_per_day: u32,
    pub share_avoid_days: u32,
    pub share_interval_min_minutes: u32,
    pub share_interval_max_minutes: u32,
    pub share_weight_group: u32,
    pub share_weight_private: u32,
    pub like: bool,
    pub vision: bool,
    pub vision_frames: u32,
    pub shot_chance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicSongConfig {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicVoiceConfig {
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
    pub breeze_key_file_set: bool,
    pub minimax_voice_id: String,
    pub minimax_model: String,
    pub fish_reference_id: String,
    pub cloud_asr_provider: String,
    pub cloud_asr_base_url: String,
    pub cloud_asr_model: String,
    pub cloud_asr_prefer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicBridgeConfig {
    pub dsh_tools: bool,
    pub http: bool,
    pub token_set: bool,
    pub allow_targets: String,
}

/// 独立编译期安全脱敏配置视图：前端 `/aurabot/api/config` 与日志输出只允许使用此类型。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicAurabotConfig {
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
    pub allow: AllowConfig,
    pub allowed_groups: Vec<String>,
    pub files: FilesConfig,
    pub security: SecurityConfig,
    pub cost: CostConfig,
    pub forward: ForwardConfig,
    pub onebot: PublicOneBotEndpointConfig,
    pub snowluma: PublicSnowLumaConfig,
    pub model: ModelConfig,
    pub vision_model: Option<ModelConfig>,
    pub compaction_threshold: f64,
    pub merge: MergeConfig,
    pub group: GroupConfig,
    pub title_filter: TitleFilterConfig,
    pub image_gen: PublicImageGenConfig,
    pub voice: PublicVoiceConfig,
    pub stickers: StickersConfig,
    pub persona: PersonaConfig,
    pub local: LocalSlotConfig,
    pub outbound_policy: OutboundPolicyConfig,
    pub qzone_social: QzoneSocialConfig,
    pub speak_up: SpeakUpConfig,
    pub mood: MoodConfig,
    pub memory: MemoryConfig,
    pub bili: PublicBiliConfig,
    pub douyin: DouyinConfig,
    pub song: PublicSongConfig,
    pub diary: DiaryConfig,
    pub bridge: PublicBridgeConfig,
    pub modules: BTreeMap<String, ModuleToggleConfig>,
    pub profile_perms: BTreeMap<String, String>,
    pub safe_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_models: Option<Value>,
}

fn is_valid_size(s: &str) -> bool {
    let Some((w, h)) = s.split_once('x') else {
        return false;
    };
    (3..=4).contains(&w.len())
        && (3..=4).contains(&h.len())
        && w.chars().all(|c| c.is_ascii_digit())
        && h.chars().all(|c| c.is_ascii_digit())
}

fn normalize_signed_unit(raw: &str, unit: &str, lo: i32, hi: i32) -> String {
    let trimmed = raw.trim();
    let lower_unit = unit.to_ascii_lowercase();
    let val = if trimmed.to_ascii_lowercase().ends_with(&lower_unit) {
        let num_part = trimmed[..trimmed.len() - unit.len()].trim();
        num_part.parse::<i32>().unwrap_or(0).clamp(lo, hi)
    } else {
        0
    };
    if val < 0 {
        format!("-{}{unit}", val.unsigned_abs())
    } else {
        format!("+{val}{unit}")
    }
}

fn deep_merge_json(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                if v.is_object() {
                    if let Some(existing) = b.get_mut(k) {
                        if existing.is_object() {
                            deep_merge_json(existing, v);
                            continue;
                        }
                    }
                }
                b.insert(k.clone(), v.clone());
            }
        }
        (b, o) => *b = o.clone(),
    }
}

fn get_json_path<'a>(root: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = root;
    for &k in path {
        cur = cur.get(k)?;
    }
    Some(cur)
}

fn set_json_path(root: &mut Value, path: &[&str], value: Value) {
    if path.is_empty() {
        return;
    }
    let mut cur = root;
    for &k in &path[..path.len() - 1] {
        if !cur.is_object() {
            return;
        }
        let map = cur.as_object_mut().unwrap();
        cur = map
            .entry(k.to_string())
            .or_insert_with(|| Value::Object(serde_json::Map::new()));
    }
    if let Some(map) = cur.as_object_mut() {
        map.insert(path[path.len() - 1].to_string(), value);
    }
}

/// JSON 预规范化管线：在 `serde_json::from_value::<AurabotConfig>` 之前执行：
/// 1. 别名键去重（杜绝 `duplicate field` 崩溃），若发现旧大小写键自动归并并输出 info 日志；
/// 2. 宽容旧 JS 类型强转（字符串/数字数组 -> `Vec<String>`、数组 -> `diary.audienceQqs`、`visionModel: ""` -> `null`、`quietHours` 长度修复）；
/// 3. 旧嵌套 `voice.{http, cosyvoice, gptsovits}` 迁移至扁平字段。
pub fn pre_normalize_config_json(val: &mut Value) {
    let notes = pre_normalize_config_json_with_notes(val);
    for note in notes {
        eprintln!("[aurabot-config] [info] {note}");
    }
}

/// 带迁移说明返回的 JSON 预规范化管线（供 `http_api` 写入结构化 `info` 运行日志及测试断言）。
pub fn pre_normalize_config_json_with_notes(val: &mut Value) -> Vec<String> {
    let mut notes = Vec::new();
    let Some(root) = val.as_object_mut() else {
        return notes;
    };

    // 1. 顶层别名去重（记录旧大小写键归并日志）
    if dedup_alias_key(root, "botQQ", "botQq") {
        notes.push("发现旧大小写键 botQQ，已自动归并至规范键 botQq".to_string());
    }
    if dedup_alias_key(root, "ownerQQ", "ownerQq") {
        notes.push("发现旧大小写键 ownerQQ，已自动归并至规范键 ownerQq".to_string());
    }
    if dedup_alias_key(root, "approvalViaQQ", "approvalViaQq") {
        notes.push("发现旧大小写键 approvalViaQQ，已自动归并至规范键 approvalViaQq".to_string());
    }

    // 兼容数字型 QQ 号
    coerce_scalar_to_string_in_obj(root, "botQq");
    coerce_scalar_to_string_in_obj(root, "ownerQq");

    // 顶层 allowedGroups
    coerce_string_vec_field(root, "allowedGroups");

    // visionModel: "" 或非对象 -> null
    if let Some(vm) = root.get_mut("visionModel") {
        match vm {
            Value::Null => {}
            Value::Object(_) => {}
            Value::String(s) if s.trim().is_empty() => *vm = Value::Null,
            _ => *vm = Value::Null,
        }
    }

    // allow.{private, groups}
    if let Some(allow) = root.get_mut("allow").and_then(Value::as_object_mut) {
        coerce_string_vec_field(allow, "private");
        coerce_string_vec_field(allow, "groups");
    }

    // onebot.token -> onebot.accessToken
    if let Some(ob) = root.get_mut("onebot").and_then(Value::as_object_mut) {
        dedup_alias_key(ob, "token", "accessToken");
    }

    // files.maxMB -> files.maxMb
    if let Some(files) = root.get_mut("files").and_then(Value::as_object_mut) {
        dedup_alias_key(files, "maxMB", "maxMb");
    }

    // diary.audienceQQs -> diary.audienceQqs（兼容数组/数字）
    if let Some(diary) = root.get_mut("diary").and_then(Value::as_object_mut) {
        dedup_alias_key(diary, "audienceQQs", "audienceQqs");
        if let Some(v) = diary.get_mut("audienceQqs") {
            *v = coerce_to_csv_string(v);
        }
    }

    // titleFilter.groups
    if let Some(tf) = root.get_mut("titleFilter").and_then(Value::as_object_mut) {
        coerce_string_vec_field(tf, "groups");
    }

    // memory.consolidateTimes
    if let Some(mem) = root.get_mut("memory").and_then(Value::as_object_mut) {
        coerce_string_vec_field(mem, "consolidateTimes");
    }

    // group.{wakeWords, interests, quietHours} 与 group.overrides.*
    if let Some(grp) = root.get_mut("group").and_then(Value::as_object_mut) {
        coerce_string_vec_field(grp, "wakeWords");
        coerce_string_vec_field(grp, "interests");
        if let Some(qh) = grp.get_mut("quietHours") {
            *qh = coerce_quiet_hours(qh);
        }
        if let Some(ovs) = grp.get_mut("overrides").and_then(Value::as_object_mut) {
            for ov_val in ovs.values_mut() {
                if let Some(ov_obj) = ov_val.as_object_mut() {
                    coerce_string_vec_field(ov_obj, "wakeWords");
                    coerce_string_vec_field(ov_obj, "interests");
                    if let Some(qh) = ov_obj.get("quietHours") {
                        if qh.is_null() {
                            ov_obj.remove("quietHours");
                        } else {
                            let fixed = coerce_quiet_hours(qh);
                            ov_obj.insert("quietHours".to_string(), fixed);
                        }
                    }
                }
            }
        }
    }

    // Legacy nested voice.{http.urlTemplate, cosyvoice.{url,mode,spkId}, gptsovits.url} 迁移
    if let Some(voice) = root.get_mut("voice").and_then(Value::as_object_mut) {
        if let Some(http_obj) = voice.remove("http").and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        }) {
            if let Some(tpl) = http_obj.get("urlTemplate").and_then(Value::as_str) {
                set_if_missing_or_empty(voice, "httpUrlTemplate", tpl);
            }
        }
        if let Some(cosy_obj) = voice.remove("cosyvoice").and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        }) {
            if let Some(u) = cosy_obj.get("url").and_then(Value::as_str) {
                set_if_missing_or_empty(voice, "cosyvoiceUrl", u);
            }
            if let Some(m) = cosy_obj.get("mode").and_then(Value::as_str) {
                set_if_missing_or_empty(voice, "cosyvoiceMode", m);
            }
            if let Some(spk) = cosy_obj.get("spkId").and_then(Value::as_str) {
                set_if_missing_or_empty(voice, "cosyvoiceSpkId", spk);
            }
        }
        if let Some(gsv_obj) = voice.remove("gptsovits").and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        }) {
            if let Some(u) = gsv_obj.get("url").and_then(Value::as_str) {
                set_if_missing_or_empty(voice, "gptsovitsUrl", u);
            }
        }
    }

    notes
}

fn is_empty_json_value(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

/// 若存在 `alias` 旧键则归并到 `canonical` 并移除旧键，返回是否检测到并归并了旧键。
fn dedup_alias_key(map: &mut serde_json::Map<String, Value>, alias: &str, canonical: &str) -> bool {
    if let Some(alias_val) = map.remove(alias) {
        match map.get(canonical) {
            None => {
                map.insert(canonical.to_string(), alias_val);
            }
            Some(existing) if is_empty_json_value(existing) && !is_empty_json_value(&alias_val) => {
                map.insert(canonical.to_string(), alias_val);
            }
            _ => {}
        }
        return true;
    }
    false
}

fn set_if_missing_or_empty(map: &mut serde_json::Map<String, Value>, key: &str, val: &str) {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return;
    }
    let needs_set = match map.get(key) {
        None => true,
        Some(v) => is_empty_json_value(v),
    };
    if needs_set {
        map.insert(key.to_string(), Value::String(trimmed.to_string()));
    }
}

fn coerce_scalar_to_string_in_obj(map: &mut serde_json::Map<String, Value>, key: &str) {
    if let Some(v) = map.get_mut(key) {
        match v {
            Value::Number(n) => *v = Value::String(n.to_string()),
            Value::Null => *v = Value::String(String::new()),
            _ => {}
        }
    }
}

fn coerce_string_vec_field(map: &mut serde_json::Map<String, Value>, key: &str) {
    if let Some(v) = map.get_mut(key) {
        *v = coerce_to_string_vec(v);
    }
}

fn coerce_to_string_vec(v: &Value) -> Value {
    match v {
        Value::Array(arr) => {
            let items: Vec<Value> = arr
                .iter()
                .filter_map(|it| match it {
                    Value::String(s) => {
                        let t = s.trim();
                        (!t.is_empty()).then(|| Value::String(t.to_string()))
                    }
                    Value::Number(n) => Some(Value::String(n.to_string())),
                    _ => None,
                })
                .collect();
            Value::Array(items)
        }
        Value::String(s) => {
            let items: Vec<Value> = s
                .split(|c: char| matches!(c, ',' | '，' | ';' | '；' | '\r' | '\n'))
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| Value::String(p.to_string()))
                .collect();
            Value::Array(items)
        }
        Value::Number(n) => Value::Array(vec![Value::String(n.to_string())]),
        Value::Null => Value::Array(Vec::new()),
        other => other.clone(),
    }
}

fn coerce_to_csv_string(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::String(s.clone()),
        Value::Number(n) => Value::String(n.to_string()),
        Value::Array(arr) => {
            let parts: Vec<String> = arr
                .iter()
                .filter_map(|it| match it {
                    Value::String(s) => {
                        let t = s.trim();
                        (!t.is_empty()).then(|| t.to_string())
                    }
                    Value::Number(n) => Some(n.to_string()),
                    _ => None,
                })
                .collect();
            Value::String(parts.join(","))
        }
        _ => Value::String(String::new()),
    }
}

fn value_to_hour_u8(v: &Value) -> Option<u8> {
    match v {
        Value::Number(n) => n
            .as_u64()
            .and_then(|u| u8::try_from(u).ok())
            .map(|h| h.min(23)),
        Value::String(s) => s.trim().parse::<u8>().ok().map(|h| h.min(23)),
        _ => None,
    }
}

fn coerce_quiet_hours(v: &Value) -> Value {
    if let Value::Array(arr) = v {
        if arr.len() == 2 {
            if let (Some(a), Some(b)) = (value_to_hour_u8(&arr[0]), value_to_hour_u8(&arr[1])) {
                return Value::Array(vec![Value::from(a), Value::from(b)]);
            }
        }
    }
    Value::Array(vec![Value::from(1u8), Value::from(8u8)])
}

/// 递归脱敏 `extra.chatModels` 中的潜在凭据字段，严禁密钥泄露到 `PublicAurabotConfig`。
fn sanitize_public_extra_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                let kl = k.to_ascii_lowercase();
                if kl.contains("apikey")
                    || kl.contains("api_key")
                    || kl.contains("secret")
                    || kl.contains("password")
                    || kl.contains("token")
                    || kl.contains("cookie")
                {
                    let is_set = match val {
                        Value::String(s) => !s.trim().is_empty(),
                        Value::Bool(b) => *b,
                        Value::Null => false,
                        _ => true,
                    };
                    out.insert(format!("{k}Set"), Value::Bool(is_set));
                } else {
                    out.insert(k.clone(), sanitize_public_extra_value(val));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(sanitize_public_extra_value).collect()),
        Value::String(s) => Value::String(redact_secrets(s, &[])),
        other => other.clone(),
    }
}
