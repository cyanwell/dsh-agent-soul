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

use crate::chat::group_policy::GroupPolicy;

/// 剥离字符串中的零宽字符并 trim。
pub fn strip_zero_width_trim(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(*c, '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{2060}'))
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
        for part in item.split(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；')
        }) {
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
    b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/')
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
    pub reasoning_effort: String,
    pub vision: String,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            provider: String::new(),
            model: String::new(),
            reasoning_effort: "low".to_string(),
            vision: "auto".to_string(),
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
    pub size: String,
    pub shape: String,
    pub style_prompt: String,
    pub owner_only: bool,
    pub group_cooldown_sec: u64,
    pub see_own: bool,
    pub gallery_shown: usize,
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
            size: "1024x1024".to_string(),
            shape: "her".to_string(),
            style_prompt: String::new(),
            owner_only: true,
            group_cooldown_sec: 0,
            see_own: true,
            gallery_shown: 20,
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
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickersConfig {
    pub enabled: bool,
    pub faces: bool,
    pub auto_chance: f64,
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
            auto_chance: 0.35,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GroupConfig {
    #[serde(flatten)]
    pub policy: GroupPolicy,
    pub overrides: BTreeMap<String, GroupPolicy>,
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
}

impl Default for BiliConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            sessdata: String::new(),
            bili_jct: String::new(),
            cookie: String::new(),
            ffmpeg_path: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SongConfig {
    pub enabled: bool,
    pub owner_only: bool,
    pub netease_cookie: String,
}

impl Default for SongConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            owner_only: true,
            netease_cookie: String::new(),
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
        }
    }
}

/// 完整 AuraBot 配置（100% 兼容本地 `v1.1.24` + 8 个增强 + 上游 `v1.3.2+` 高价值字段）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AurabotConfig {
    pub enabled: bool,
    pub dry_run: bool,
    pub setup_done: bool,
    #[serde(alias = "botQQ")]
    pub bot_qq: String,
    #[serde(alias = "ownerQQ")]
    pub owner_qq: String,
    pub owner_name: String,
    pub owner_level: String,
    pub gateway: String,
    pub workspace_dir: String,
    pub allow: AllowConfig,
    /// 上游/扁平化别名兼容字段：归一化时会与 `allow.groups` 双向合并。
    #[serde(default)]
    pub allowed_groups: Vec<String>,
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
    pub bili: BiliConfig,
    pub song: SongConfig,
    pub diary: DiaryConfig,
    pub bridge: BridgeConfig,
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
            setup_done: false,
            bot_qq: String::new(),
            owner_qq: String::new(),
            owner_name: "主人".to_string(),
            owner_level: "full".to_string(),
            gateway: "snowluma".to_string(),
            workspace_dir: String::new(),
            allow: AllowConfig::default(),
            allowed_groups: Vec::new(),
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
            bili: BiliConfig::default(),
            song: SongConfig::default(),
            diary: DiaryConfig::default(),
            bridge: BridgeConfig::default(),
            safe_mode: false,
            extra: BTreeMap::new(),
        }
    }
}

impl AurabotConfig {
    /// 从 JSON 字符串解析并立刻执行 `normalize()`。
    pub fn from_json_str(raw: &str) -> Result<Self, serde_json::Error> {
        let mut cfg: Self = serde_json::from_str(raw)?;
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
        let mut cfg: Self = serde_json::from_str(raw)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        if !cfg.setup_done && !cfg.bot_qq.is_empty() && !cfg.owner_qq.is_empty() {
            cfg.setup_done = true;
        }
        cfg.normalize();
        Ok(cfg)
    }

    /// 原子落盘 `config.json`。
    pub fn save_to_path(&self, path: &Path) -> Result<(), std::io::Error> {
        let normalized = self.clone().normalized();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let body = serde_json::to_string_pretty(&normalized)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        fs::write(&tmp, format!("{body}\n"))?;
        fs::rename(&tmp, path)?;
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
        self.merge.max_sec =
            clamp_f64(self.merge.max_sec, 8.0, 0.0, 60.0).max(self.merge.wait_sec);
        self.merge.group_wait_sec = clamp_f64(self.merge.group_wait_sec, 5.0, 0.0, 60.0);
        self.merge.group_max_sec = clamp_f64(self.merge.group_max_sec, 15.0, 0.0, 120.0)
            .max(self.merge.group_wait_sec);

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
        if !is_valid_size(&self.image_gen.size) {
            self.image_gen.size = "1024x1024".to_string();
        }
        if !matches!(
            self.image_gen.shape.as_str(),
            "her" | "square" | "portrait" | "landscape" | "wide"
        ) {
            self.image_gen.shape = "her".to_string();
        }
        if !matches!(self.image_gen.provider.as_str(), "openai" | "custom" | "codex") {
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
        self.image_gen.custom.params.retain(|p| !p.key.trim().is_empty());
        self.image_gen.custom.params.truncate(30);

        // Voice
        if !matches!(
            self.voice.engine.as_str(),
            "auto" | "edge" | "windows" | "cosyvoice" | "gptsovits" | "http"
        ) {
            self.voice.engine = "auto".to_string();
        }
        self.voice.auto_chance = clamp_f64(self.voice.auto_chance, 0.15, 0.0, 1.0);
        self.voice.auto_max_chars = self.voice.auto_max_chars.clamp(1, 500);
        self.voice.rate = normalize_signed_unit(&self.voice.rate, "%", -50, 50);
        self.voice.pitch = normalize_signed_unit(&self.voice.pitch, "Hz", -80, 80);

        // Stickers
        self.stickers.auto_chance = clamp_f64(self.stickers.auto_chance, 0.35, 0.0, 1.0);
        if !matches!(
            self.stickers.collect_from.as_str(),
            "owner" | "whitelist" | "all"
        ) {
            self.stickers.collect_from = "owner".to_string();
        }
        self.stickers.max_per_hour = self.stickers.max_per_hour.clamp(0, 200);
        self.stickers.max_library = self.stickers.max_library.clamp(20, 2000);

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
        if !matches!(self.outbound_policy.tier.as_str(), "pass" | "gate" | "broker") {
            self.outbound_policy.tier = "pass".to_string();
        }
        if self.outbound_policy.active_policy == "speakup" {
            self.outbound_policy.active_policy = "purpose".to_string();
        } else if !matches!(self.outbound_policy.active_policy.as_str(), "purpose" | "auto") {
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
            setup_done: self.setup_done,
            bot_qq: self.bot_qq.clone(),
            owner_qq: self.owner_qq.clone(),
            owner_name: self.owner_name.clone(),
            owner_level: self.owner_level.clone(),
            gateway: self.gateway.clone(),
            workspace_dir: self.workspace_dir.clone(),
            allow: self.allow.clone(),
            allowed_groups: self.allowed_groups.clone(),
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
                size: self.image_gen.size.clone(),
                shape: self.image_gen.shape.clone(),
                style_prompt: self.image_gen.style_prompt.clone(),
                owner_only: self.image_gen.owner_only,
                group_cooldown_sec: self.image_gen.group_cooldown_sec,
                see_own: self.image_gen.see_own,
                gallery_shown: self.image_gen.gallery_shown,
                custom: self.image_gen.custom.clone(),
                codex: self.image_gen.codex.clone(),
            },
            voice: self.voice.clone(),
            stickers: self.stickers.clone(),
            persona: self.persona.clone(),
            local: self.local.clone(),
            outbound_policy: self.outbound_policy.clone(),
            bili: PublicBiliConfig {
                enabled: self.bili.enabled,
                sessdata_set: !self.bili.sessdata.trim().is_empty(),
                sessdata_hint: secret_tail_hint(&self.bili.sessdata),
                bili_jct_set: !self.bili.bili_jct.trim().is_empty(),
                bili_jct_hint: secret_tail_hint(&self.bili.bili_jct),
                cookie_set: !self.bili.cookie.trim().is_empty(),
                ffmpeg_path: self.bili.ffmpeg_path.clone(),
            },
            song: PublicSongConfig {
                enabled: self.song.enabled,
                owner_only: self.song.owner_only,
                netease_cookie_set: !self.song.netease_cookie.trim().is_empty(),
            },
            diary: self.diary.clone(),
            bridge: PublicBridgeConfig {
                dsh_tools: self.bridge.dsh_tools,
                http: self.bridge.http,
                token_set: !self.bridge.token.trim().is_empty(),
                allow_targets: self.bridge.allow_targets.clone(),
            },
            safe_mode: self.safe_mode,
        }
    }

    /// 面板局部保存合并：未填写（空字符串）的敏感字段保留原值；显式传 `null` 则清空。
    pub fn merge_from_panel(current: &Self, incoming: &Value) -> Result<Self, serde_json::Error> {
        let mut base = serde_json::to_value(current)?;
        deep_merge_json(&mut base, incoming);

        // 敏感字段路径：空字符串保留 current，null 清空
        let secret_paths: &[&[&str]] = &[
            &["onebot", "accessToken"],
            &["snowluma", "webuiPassword"],
            &["snowluma", "httpToken"],
            &["snowluma", "wsToken"],
            &["imageGen", "apiKey"],
            &["bili", "sessdata"],
            &["bili", "biliJct"],
            &["bili", "cookie"],
            &["song", "neteaseCookie"],
        ];

        let cur_val = serde_json::to_value(current)?;
        for path in secret_paths {
            let inc_v = get_json_path(incoming, path);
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

        let mut next: Self = serde_json::from_value(base)?;
        next.normalize();
        Ok(next)
    }

    /// 返回当前生效的 OneBot HTTP URL（优先 `onebot.http_url`，回退 `snowluma.http_url`）。
    pub fn effective_http_url(&self) -> &str {
        if !self.onebot.http_url.trim().is_empty() {
            self.onebot.http_url.trim()
        } else {
            self.snowluma.http_url.trim()
        }
    }

    /// 返回当前生效的 OneBot WS URL。
    pub fn effective_ws_url(&self) -> &str {
        if !self.onebot.ws_url.trim().is_empty() {
            self.onebot.ws_url.trim()
        } else {
            self.snowluma.ws_url.trim()
        }
    }

    /// 返回当前生效的 HTTP Token（仅供内存内部调用，严禁回显）。
    pub fn effective_http_token(&self) -> &str {
        if !self.onebot.access_token.trim().is_empty() {
            self.onebot.access_token.trim()
        } else {
            self.snowluma.http_token.trim()
        }
    }

    /// 返回当前生效的 WS Token（仅供内存内部调用，严禁回显）。
    pub fn effective_ws_token(&self) -> &str {
        if !self.onebot.access_token.trim().is_empty() {
            self.onebot.access_token.trim()
        } else if !self.snowluma.ws_token.trim().is_empty() {
            self.snowluma.ws_token.trim()
        } else {
            self.snowluma.http_token.trim()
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
    pub size: String,
    pub shape: String,
    pub style_prompt: String,
    pub owner_only: bool,
    pub group_cooldown_sec: u64,
    pub see_own: bool,
    pub gallery_shown: usize,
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicSongConfig {
    pub enabled: bool,
    pub owner_only: bool,
    pub netease_cookie_set: bool,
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
    pub setup_done: bool,
    pub bot_qq: String,
    pub owner_qq: String,
    pub owner_name: String,
    pub owner_level: String,
    pub gateway: String,
    pub workspace_dir: String,
    pub allow: AllowConfig,
    pub allowed_groups: Vec<String>,
    pub onebot: PublicOneBotEndpointConfig,
    pub snowluma: PublicSnowLumaConfig,
    pub model: ModelConfig,
    pub vision_model: Option<ModelConfig>,
    pub compaction_threshold: f64,
    pub merge: MergeConfig,
    pub group: GroupConfig,
    pub title_filter: TitleFilterConfig,
    pub image_gen: PublicImageGenConfig,
    pub voice: VoiceConfig,
    pub stickers: StickersConfig,
    pub persona: PersonaConfig,
    pub local: LocalSlotConfig,
    pub outbound_policy: OutboundPolicyConfig,
    pub bili: PublicBiliConfig,
    pub song: PublicSongConfig,
    pub diary: DiaryConfig,
    pub bridge: PublicBridgeConfig,
    pub safe_mode: bool,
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
