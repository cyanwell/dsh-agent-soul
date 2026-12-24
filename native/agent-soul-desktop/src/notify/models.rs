//! 提示音接口（`/api/notify/*`，约定 v1）的数据结构与宽容解析。
//!
//! ★ 入站数据一律手工从 `serde_json::Value` 宽容解析，而不是 derive 反序列化：
//!   缺字段取约定默认值、未知字段忽略、类型不符回退默认，单个字段写坏不会让整条配置或事件作废。
//!   出站（保存设置）只发「与内核当前值不同」的字段，见 [`NotifyConfig::patch_against`]。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::{Duration, Instant};

pub const DEFAULT_VOLUME: u32 = 70;
pub const DEFAULT_COOLDOWN_SEC: u32 = 3;
pub const DEFAULT_DONE_MIN_TURN_SEC: u32 = 5;
/// 「停下待处理」类提醒（步数上限、熔断、出错、超时）的回合最短时长默认值（`events.attention.minTurnSec`）。
pub const DEFAULT_ATTENTION_MIN_TURN_SEC: u32 = 3;
/// 联邦投递触发的回合完成时是否提示（`events.done.includeFederation`）默认值。
pub const DEFAULT_DONE_INCLUDE_FEDERATION: bool = false;
pub const DEFAULT_ATTENTION_TEXT: &str = "需要你来处理一下";
pub const DEFAULT_DONE_TEXT: &str = "任务完成了";
pub const MAX_TTS_TEXT_CHARS: usize = 500;
pub const TTS_RATE_MIN: i32 = -10;
pub const TTS_RATE_MAX: i32 = 10;
pub const TTS_PITCH_MIN: i32 = -50;
pub const TTS_PITCH_MAX: i32 = 50;
pub const DEFAULT_EDGE_VOICE: &str = "zh-CN-XiaoxiaoNeural";
pub const DEFAULT_BREEZEBLUE_BASE_URL: &str = "https://api.breeze.blue/v1";
pub const DEFAULT_PREVIEW_TEXT: &str = "你好，AgentSoul 语音合成测试成功";

/// 播放端（`playOn`）取值与中文说明。
pub const PLAY_ON_OPTIONS: [(&str, &str); 4] = [
    ("auto", "自动（原生端优先）"),
    ("native", "仅原生桌面端"),
    ("web", "仅网页端"),
    ("both", "两端都播"),
];

/// 声音来源（`sound.mode`）取值与中文说明。
#[cfg(test)]
pub const SOUND_MODES: [(&str, &str); 3] = [
    ("chime", "默认提示音"),
    ("tts", "语音播报"),
    ("phrase", "常用语音"),
];

/// 语音合成引擎（`tts.engine`）取值与中文说明（BreezeBlue 为一等定制引擎）。
pub const TTS_ENGINES: [(&str, &str); 4] = [
    ("breezeblue", "BreezeBlue (专属定制)"),
    ("edge", "Edge 神经语音"),
    ("local", "本机语音合成"),
    ("api", "在线 API (OpenAI 兼容)"),
];

/// 在线 API 音频格式选项（`tts.api.format`）。
pub const API_FORMAT_OPTIONS: [(&str, &str); 3] =
    [("auto", "自动兼容"), ("wav", "WAV"), ("mp3", "MP3")];

/// 内置高质量 Edge 中文神经音色预设（免费免 Key）。
pub const EDGE_VOICE_PRESETS: [(&str, &str); 8] = [
    ("zh-CN-XiaoxiaoNeural", "晓晓（温暖自然 · 女声）"),
    ("zh-CN-XiaoyiNeural", "晓伊（灵动活泼 · 女声）"),
    ("zh-CN-YunxiNeural", "云希（阳光青年 · 男声）"),
    ("zh-CN-YunjianNeural", "云健（沉稳播音 · 男声）"),
    ("zh-CN-YunxiaNeural", "云夏（清亮少年 · 男声）"),
    ("zh-CN-YunyangNeural", "云扬（新闻专业 · 男声）"),
    ("zh-CN-liaoning-XiaobeiNeural", "晓北（东北风趣 · 女声）"),
    ("zh-CN-shaanxi-XiaoniNeural", "晓妮（陕西特色 · 女声）"),
];

/// 在线 API 一键快捷模板。
#[derive(Debug, Clone, Copy)]
pub struct ApiProviderPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
    pub voice: &'static str,
    pub format: &'static str,
}

pub const API_PROVIDER_PRESETS: [ApiProviderPreset; 5] = [
    ApiProviderPreset {
        id: "openai",
        label: "OpenAI 兼容",
        base_url: "https://api.openai.com/v1",
        model: "tts-1",
        voice: "alloy",
        format: "auto",
    },
    ApiProviderPreset {
        id: "fish",
        label: "Fish Audio",
        base_url: "https://api.fish.audio/v1/tts",
        model: "s1",
        voice: "default",
        format: "mp3",
    },
    ApiProviderPreset {
        id: "cosyvoice",
        label: "CosyVoice 本地",
        base_url: "http://127.0.0.1:50000",
        model: "cosyvoice-sft",
        voice: "中文女",
        format: "wav",
    },
    ApiProviderPreset {
        id: "gptsovits",
        label: "GPT-SoVITS v2",
        base_url: "http://127.0.0.1:9880",
        model: "gpt-sovits-v2",
        voice: "default",
        format: "wav",
    },
    ApiProviderPreset {
        id: "doubao",
        label: "火山豆包",
        base_url: "https://openspeech.bytedance.com/api/v1/tts",
        model: "volcano_tts",
        voice: "zh_female_cancan_mars_bigtts",
        format: "mp3",
    },
];

/// 事件类型（`kind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotifyKind {
    Attention,
    Done,
}

impl NotifyKind {
    pub const ALL: [Self; 2] = [Self::Attention, Self::Done];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Attention => "attention",
            Self::Done => "done",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "attention" => Some(Self::Attention),
            "done" => Some(Self::Done),
            _ => None,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Attention => "需要你处理时",
            Self::Done => "任务完成时",
        }
    }

    /// 事件未带标题时，提示卡片使用的默认标题。
    pub fn default_title_zh(self) -> &'static str {
        match self {
            Self::Attention => "需要你来处理",
            Self::Done => "任务完成",
        }
    }

    pub fn default_text(self) -> &'static str {
        match self {
            Self::Attention => DEFAULT_ATTENTION_TEXT,
            Self::Done => DEFAULT_DONE_TEXT,
        }
    }

    /// 内核用代码合成的默认提示音。
    pub fn chime_path(self) -> &'static str {
        match self {
            Self::Attention => "/api/notify/chime/attention",
            Self::Done => "/api/notify/chime/done",
        }
    }
}

// ── 宽容取值小工具 ────────────────────────────────────────────────────────────

pub(crate) fn json_str(o: &Map<String, Value>, key: &str) -> Option<String> {
    match o.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

pub(crate) fn json_u64(o: &Map<String, Value>, key: &str) -> Option<u64> {
    value_to_f64(o.get(key)?).map(|f| if f <= 0.0 { 0 } else { f.round() as u64 })
}

pub(crate) fn json_i64(o: &Map<String, Value>, key: &str) -> Option<i64> {
    value_to_f64(o.get(key)?).map(|f| f.round() as i64)
}

pub(crate) fn json_bool(o: &Map<String, Value>, key: &str) -> Option<bool> {
    match o.get(key)? {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_f64().map(|f| f != 0.0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn value_to_f64(v: &Value) -> Option<f64> {
    let f = match v {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    f.is_finite().then_some(f)
}

/// 取时间戳（毫秒）：数字（秒或毫秒）、数字字符串或 ISO-8601 字符串都认。
pub(crate) fn json_time_ms(o: &Map<String, Value>, key: &str) -> Option<i64> {
    match o.get(key)? {
        Value::String(s) => {
            let t = s.trim();
            if let Ok(f) = t.parse::<f64>() {
                normalize_epoch(f)
            } else {
                parse_iso8601_ms(t)
            }
        }
        v => normalize_epoch(value_to_f64(v)?),
    }
}

fn normalize_epoch(f: f64) -> Option<i64> {
    if !f.is_finite() || f <= 0.0 {
        return None;
    }
    // ★ 小于 1e11 的数字按「秒」理解（毫秒级时间戳早已超过 1e12）
    Some(if f < 1e11 {
        (f * 1000.0) as i64
    } else {
        f as i64
    })
}

/// 解析 `YYYY-MM-DD[THH:MM[:SS[.fff]]][Z|±HH:MM]`，返回 UNIX 毫秒；不带时区按 UTC 处理。
pub(crate) fn parse_iso8601_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = s.get(r)?;
        if part.is_empty() || !part.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return None;
    }
    let mut ms = days_from_civil(y, mo, d) * 86_400_000;
    let mut rest = &s[10..];
    if let Some(t) = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' ')) {
        let tb = t.as_bytes();
        if tb.len() < 5 || tb[2] != b':' {
            return None;
        }
        let hh: i64 = t.get(0..2)?.parse().ok()?;
        let mm: i64 = t.get(3..5)?.parse().ok()?;
        let mut consumed = 5;
        let mut ss = 0i64;
        let mut frac_ms = 0i64;
        if tb.len() >= 8 && tb[5] == b':' {
            ss = t.get(6..8)?.parse().ok()?;
            consumed = 8;
            if tb.len() > 8 && tb[8] == b'.' {
                let digits: String = t[9..].chars().take_while(|c| c.is_ascii_digit()).collect();
                consumed = 9 + digits.len();
                let padded = format!("{:0<3}", &digits[..digits.len().min(3)]);
                frac_ms = padded.parse().unwrap_or(0);
            }
        }
        if hh > 23 || mm > 59 || ss > 60 {
            return None;
        }
        ms += ((hh * 60 + mm) * 60 + ss) * 1000 + frac_ms;
        rest = &t[consumed..];
    }
    let rest = rest.trim();
    if rest.is_empty() || rest.eq_ignore_ascii_case("z") {
        return Some(ms);
    }
    let (sign, off) = match rest.as_bytes()[0] {
        b'+' => (1i64, &rest[1..]),
        b'-' => (-1i64, &rest[1..]),
        _ => return None,
    };
    let off = off.replace(':', "");
    if off.len() != 4 || !off.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let oh: i64 = off[0..2].parse().ok()?;
    let om: i64 = off[2..4].parse().ok()?;
    Some(ms - sign * (oh * 60 + om) * 60_000)
}

/// 公历日期到 1970-01-01 起的天数（Howard Hinnant 算法）。
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 相对时间的中文描述（「刚刚」「5 分钟前」「3 天前」）。
pub fn relative_time_zh(ts_ms: i64, now_ms: i64) -> String {
    let diff = (now_ms - ts_ms).max(0) / 1000;
    if diff < 45 {
        "刚刚".to_string()
    } else if diff < 3600 {
        format!("{} 分钟前", (diff / 60).max(1))
    } else if diff < 86_400 {
        format!("{} 小时前", diff / 3600)
    } else {
        format!("{} 天前", diff / 86_400)
    }
}

// ── 配置 ──────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifySound {
    /// `chime` | `tts` | `phrase`
    pub mode: String,
    pub text: String,
    pub phrase_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyEventRule {
    pub enabled: bool,
    /// 回合用时不少于该秒数才提示：`done` 管「任务完成」，`attention` 只管「停下待处理」
    /// （`ask_user` 提问一律立即提醒，不受它约束）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_turn_sec: Option<u32>,
    /// 只有 `done` 有：联邦投递（别的智能体投进来的消息）触发的回合，完成时是否也提示。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_federation: Option<bool>,
    pub sound: NotifySound,
}

impl NotifyEventRule {
    fn default_for(kind: NotifyKind) -> Self {
        Self {
            enabled: true,
            min_turn_sec: Some(match kind {
                NotifyKind::Attention => DEFAULT_ATTENTION_MIN_TURN_SEC,
                NotifyKind::Done => DEFAULT_DONE_MIN_TURN_SEC,
            }),
            include_federation: match kind {
                NotifyKind::Attention => None,
                NotifyKind::Done => Some(DEFAULT_DONE_INCLUDE_FEDERATION),
            },
            sound: NotifySound {
                mode: "chime".to_string(),
                text: kind.default_text().to_string(),
                phrase_id: None,
            },
        }
    }

    fn merge_from(&mut self, v: &Value) {
        let Some(o) = v.as_object() else {
            return;
        };
        if let Some(b) = json_bool(o, "enabled") {
            self.enabled = b;
        }
        if let Some(n) = json_u64(o, "minTurnSec") {
            self.min_turn_sec = Some(n.min(86_400) as u32);
        }
        // 只有本来就有这一项的类别（done）才认，别的类别带了也忽略
        if self.include_federation.is_some() {
            if let Some(b) = json_bool(o, "includeFederation") {
                self.include_federation = Some(b);
            }
        }
        if let Some(s) = o.get("sound").and_then(Value::as_object) {
            if let Some(m) = json_str(s, "mode") {
                let m = m.trim().to_ascii_lowercase();
                if !m.is_empty() {
                    self.sound.mode = m;
                }
            }
            if let Some(t) = json_str(s, "text") {
                self.sound.text = t;
            }
            match s.get("phraseId") {
                Some(Value::String(id)) if !id.trim().is_empty() => {
                    self.sound.phrase_id = Some(id.trim().to_string());
                }
                Some(Value::String(_)) | Some(Value::Null) => self.sound.phrase_id = None,
                _ => {}
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotifyEventsConfig {
    pub attention: NotifyEventRule,
    pub done: NotifyEventRule,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyTtsLocal {
    /// 为空表示用系统默认语音。
    pub voice: String,
    /// -10 到 10。
    pub rate: i32,
    /// 0 到 100（本机 SAPI 合成音量）。
    pub volume: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyTtsEdge {
    pub voice: String,
    /// -10 到 10。
    pub rate: i32,
    /// -50 到 50 Hz。
    pub pitch: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyTtsBreezeBlue {
    pub base_url: String,
    pub voice_id: String,
    pub voice_id_en: String,
    pub voice_id_ja: String,
    pub stability: f32,
    pub similarity_boost: f32,
    pub clean_markdown: bool,
    /// 密钥只写不读：内核只回 `hasKey`，保存时永不回传。
    #[serde(skip_serializing)]
    pub has_key: bool,
    #[serde(skip_serializing)]
    pub key_source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyTtsApi {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub voice: String,
    pub format: String,
    /// ★ 密钥只写不读：内核只回 `hasKey`，保存时永不回传（不参与序列化与差异比较）。
    #[serde(skip_serializing)]
    pub has_key: bool,
    /// 密钥来源标签（内核增补字段 `keySource`）：`dpapi` / `env` / `none`，只读、不回传。
    #[serde(skip_serializing)]
    pub key_source: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotifyTtsConfig {
    /// `local` | `edge` | `breezeblue` | `api`
    pub engine: String,
    pub local: NotifyTtsLocal,
    pub edge: NotifyTtsEdge,
    pub breezeblue: NotifyTtsBreezeBlue,
    pub api: NotifyTtsApi,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyCacheConfig {
    pub max_entries: u32,
    #[serde(rename = "maxMB")]
    pub max_mb: u32,
}

/// 内核读配置时有没有给出后来新增的字段（旧内核没有）。
///
/// ★ 旧内核的 `POST /api/notify/config` 遇到不认识的字段会报「没有这个配置项」，并把整次保存都拒掉；
///   而且旧内核的实际行为也和新字段的默认值对不上（停下待处理沿用 `done.minTurnSec`、联邦投递照样提示）。
///   所以内核没给的字段：数值按约定默认值填上，界面不让改，保存时也不发。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NotifyKernelFields {
    /// `events.attention.minTurnSec`
    pub attention_min_turn: bool,
    /// `events.done.includeFederation`
    pub done_include_federation: bool,
    /// `tts.local.volume`
    pub local_volume: bool,
    /// `tts.edge`
    pub tts_edge: bool,
    /// `tts.breezeblue`
    pub tts_breezeblue: bool,
    /// `tts.api.provider`
    pub api_provider: bool,
}

/// `GET /api/notify/config` 的完整配置。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyConfig {
    pub enabled: bool,
    /// 0–100，播放时作为增益 `volume / 100`。
    pub volume: u32,
    /// `auto` | `native` | `web` | `both`
    pub play_on: String,
    pub cooldown_sec: u32,
    pub events: NotifyEventsConfig,
    pub tts: NotifyTtsConfig,
    pub cache: NotifyCacheConfig,
    /// 内核给出了哪些新增字段（只读，不序列化）。
    #[serde(skip)]
    pub kernel_fields: NotifyKernelFields,
}

/// 合成一句语音（试听、新增常用语音）时发给内核的参数，取自设置页草稿。
#[derive(Debug, Clone, PartialEq)]
pub struct NotifySynthParams {
    pub engine: String,
    /// ★ 总是发出：本机引擎下空串表示「系统默认语音」，省略的话内核会改用已保存的语音。
    pub voice: String,
    /// 本机 / Edge 引擎的语速（-10–10）；其他引擎为 `None`。
    pub rate: Option<i32>,
    /// 附加草稿字段（Edge 音调、本机音量、BreezeBlue 参数、在线 API 模板/地址/模型/格式）。
    pub extra: Map<String, Value>,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            volume: DEFAULT_VOLUME,
            play_on: "auto".to_string(),
            cooldown_sec: DEFAULT_COOLDOWN_SEC,
            events: NotifyEventsConfig {
                attention: NotifyEventRule::default_for(NotifyKind::Attention),
                done: NotifyEventRule::default_for(NotifyKind::Done),
            },
            tts: NotifyTtsConfig {
                engine: "local".to_string(),
                local: NotifyTtsLocal {
                    voice: String::new(),
                    rate: 0,
                    volume: 100,
                },
                edge: NotifyTtsEdge {
                    voice: DEFAULT_EDGE_VOICE.to_string(),
                    rate: 0,
                    pitch: 0,
                },
                breezeblue: NotifyTtsBreezeBlue {
                    base_url: DEFAULT_BREEZEBLUE_BASE_URL.to_string(),
                    voice_id: String::new(),
                    voice_id_en: String::new(),
                    voice_id_ja: String::new(),
                    stability: 0.5,
                    similarity_boost: 0.78,
                    clean_markdown: true,
                    has_key: false,
                    key_source: "none".into(),
                },
                api: NotifyTtsApi {
                    provider: "openai".to_string(),
                    base_url: String::new(),
                    model: "tts-1".to_string(),
                    voice: "alloy".to_string(),
                    format: "wav".to_string(),
                    has_key: false,
                    key_source: "none".into(),
                },
            },
            cache: NotifyCacheConfig {
                max_entries: 200,
                max_mb: 50,
            },
            kernel_fields: NotifyKernelFields::default(),
        }
    }
}

impl NotifyConfig {
    /// 宽容解析：从约定默认值出发，只覆盖类型正确的已知字段；兼容 `{ ok, config: {...} }` 包装。
    pub fn from_value(v: &Value) -> Self {
        let mut c = Self::default();
        let v = match v.get("config") {
            Some(inner) if inner.is_object() => inner,
            _ => v,
        };
        let Some(o) = v.as_object() else {
            return c;
        };
        if let Some(b) = json_bool(o, "enabled") {
            c.enabled = b;
        }
        if let Some(n) = json_u64(o, "volume") {
            c.volume = n.min(100) as u32;
        }
        if let Some(s) = json_str(o, "playOn") {
            let s = s.trim().to_ascii_lowercase();
            if !s.is_empty() {
                c.play_on = s;
            }
        }
        if let Some(n) = json_u64(o, "cooldownSec") {
            c.cooldown_sec = n.min(86_400) as u32;
        }
        if let Some(ev) = o.get("events").and_then(Value::as_object) {
            if let Some(a) = ev.get("attention") {
                c.events.attention.merge_from(a);
                c.kernel_fields.attention_min_turn = a
                    .as_object()
                    .and_then(|a| json_u64(a, "minTurnSec"))
                    .is_some();
            }
            if let Some(d) = ev.get("done") {
                c.events.done.merge_from(d);
                c.kernel_fields.done_include_federation = d
                    .as_object()
                    .and_then(|d| json_bool(d, "includeFederation"))
                    .is_some();
            }
        }
        if let Some(t) = o.get("tts").and_then(Value::as_object) {
            if let Some(e) = json_str(t, "engine") {
                let e = e.trim().to_ascii_lowercase();
                if !e.is_empty() {
                    c.tts.engine = e;
                }
            }
            if let Some(l) = t.get("local").and_then(Value::as_object) {
                if let Some(s) = json_str(l, "voice") {
                    c.tts.local.voice = s;
                }
                if let Some(n) = json_i64(l, "rate") {
                    c.tts.local.rate = n.clamp(TTS_RATE_MIN as i64, TTS_RATE_MAX as i64) as i32;
                }
                if let Some(n) = json_u64(l, "volume") {
                    c.tts.local.volume = n.min(100) as u32;
                    c.kernel_fields.local_volume = true;
                }
            }
            if let Some(ed) = t.get("edge").and_then(Value::as_object) {
                c.kernel_fields.tts_edge = true;
                if let Some(s) = json_str(ed, "voice") {
                    if !s.trim().is_empty() {
                        c.tts.edge.voice = s.trim().to_string();
                    }
                }
                if let Some(n) = json_i64(ed, "rate") {
                    c.tts.edge.rate = n.clamp(TTS_RATE_MIN as i64, TTS_RATE_MAX as i64) as i32;
                }
                if let Some(n) = json_i64(ed, "pitch") {
                    c.tts.edge.pitch = n.clamp(TTS_PITCH_MIN as i64, TTS_PITCH_MAX as i64) as i32;
                }
            }
            if let Some(bb) = t.get("breezeblue").and_then(Value::as_object) {
                c.kernel_fields.tts_breezeblue = true;
                if let Some(s) = json_str(bb, "baseUrl") {
                    if !s.trim().is_empty() {
                        c.tts.breezeblue.base_url = s;
                    }
                }
                if let Some(s) = json_str(bb, "voiceId") {
                    c.tts.breezeblue.voice_id = s;
                }
                if let Some(s) = json_str(bb, "voiceIdEn") {
                    c.tts.breezeblue.voice_id_en = s;
                }
                if let Some(s) = json_str(bb, "voiceIdJa") {
                    c.tts.breezeblue.voice_id_ja = s;
                }
                if let Some(f) = bb.get("stability").and_then(value_to_f64) {
                    c.tts.breezeblue.stability = (f as f32).clamp(0.0, 1.0);
                }
                if let Some(f) = bb.get("similarityBoost").and_then(value_to_f64) {
                    c.tts.breezeblue.similarity_boost = (f as f32).clamp(0.0, 1.0);
                }
                if let Some(b) = json_bool(bb, "cleanMarkdown") {
                    c.tts.breezeblue.clean_markdown = b;
                }
                if let Some(b) = json_bool(bb, "hasKey") {
                    c.tts.breezeblue.has_key = b;
                }
                if let Some(s) = json_str(bb, "keySource") {
                    c.tts.breezeblue.key_source = s.trim().to_ascii_lowercase();
                } else if c.tts.breezeblue.has_key {
                    c.tts.breezeblue.key_source.clear();
                }
            }
            if let Some(a) = t.get("api").and_then(Value::as_object) {
                if let Some(s) = json_str(a, "provider") {
                    let s = s.trim().to_ascii_lowercase();
                    if !s.is_empty() {
                        c.tts.api.provider = s;
                        c.kernel_fields.api_provider = true;
                    }
                }
                if let Some(s) = json_str(a, "baseUrl") {
                    c.tts.api.base_url = s;
                }
                if let Some(s) = json_str(a, "model") {
                    c.tts.api.model = s;
                }
                if let Some(s) = json_str(a, "voice") {
                    c.tts.api.voice = s;
                }
                if let Some(s) = json_str(a, "format") {
                    c.tts.api.format = s;
                }
                if let Some(b) = json_bool(a, "hasKey") {
                    c.tts.api.has_key = b;
                }
                if let Some(s) = json_str(a, "keySource") {
                    c.tts.api.key_source = s.trim().to_ascii_lowercase();
                } else if c.tts.api.has_key {
                    c.tts.api.key_source.clear();
                }
            }
        }
        if let Some(cc) = o.get("cache").and_then(Value::as_object) {
            if let Some(n) = json_u64(cc, "maxEntries") {
                c.cache.max_entries = n.min(u32::MAX as u64) as u32;
            }
            if let Some(n) = json_u64(cc, "maxMB") {
                c.cache.max_mb = n.min(u32::MAX as u64) as u32;
            }
        }
        c
    }

    /// 响应是否像一份配置（`POST` 只回 `{ ok: true }` 时需要再 `GET` 一次）。
    pub fn looks_like_config(v: &Value) -> bool {
        let v = match v.get("config") {
            Some(inner) if inner.is_object() => inner,
            _ => v,
        };
        ["enabled", "volume", "events", "tts", "playOn"]
            .iter()
            .any(|k| v.get(*k).is_some())
    }

    pub fn rule(&self, kind: NotifyKind) -> &NotifyEventRule {
        match kind {
            NotifyKind::Attention => &self.events.attention,
            NotifyKind::Done => &self.events.done,
        }
    }

    pub fn rule_mut(&mut self, kind: NotifyKind) -> &mut NotifyEventRule {
        match kind {
            NotifyKind::Attention => &mut self.events.attention,
            NotifyKind::Done => &mut self.events.done,
        }
    }

    /// 按草稿里的引擎、语音、语速生成试听 / 新增常用语音的合成参数。
    ///
    /// ★ 设置页是「先改草稿、再保存」，内核对没给的参数会用**已保存**的值，所以草稿里的值要明确带上：
    ///   本机引擎的语音为空表示系统默认，也要发 `"voice": ""`；语速发草稿里的。
    ///   接口引擎的音色不能为空（内核保存时也不接受空音色），为空时直接报错，不拿已保存的音色顶替。
    pub fn synth_params(&self) -> Result<NotifySynthParams, String> {
        let engine = match self.tts.engine.trim() {
            "" => "local".to_string(),
            e => e.to_string(),
        };
        let mut extra = Map::new();
        match engine.as_str() {
            "breezeblue" => {
                let vid = self.tts.breezeblue.voice_id.trim();
                let vid_en = self.tts.breezeblue.voice_id_en.trim();
                let vid_ja = self.tts.breezeblue.voice_id_ja.trim();
                if vid.is_empty() && vid_en.is_empty() && vid_ja.is_empty() {
                    return Err("使用 BreezeBlue 合成时请先填写主音色 Voice ID".to_string());
                }
                let base_url = self.tts.breezeblue.base_url.trim();
                if !base_url.is_empty() {
                    extra.insert("baseUrl".into(), Value::String(base_url.to_string()));
                }
                if !vid_en.is_empty() {
                    extra.insert("voiceIdEn".into(), Value::String(vid_en.to_string()));
                }
                if !vid_ja.is_empty() {
                    extra.insert("voiceIdJa".into(), Value::String(vid_ja.to_string()));
                }
                extra.insert(
                    "stability".into(),
                    serde_json::json!(
                        (self.tts.breezeblue.stability.clamp(0.0, 1.0) * 100.0).round() / 100.0
                    ),
                );
                extra.insert(
                    "similarityBoost".into(),
                    serde_json::json!(
                        (self.tts.breezeblue.similarity_boost.clamp(0.0, 1.0) * 100.0).round()
                            / 100.0
                    ),
                );
                extra.insert(
                    "cleanMarkdown".into(),
                    Value::Bool(self.tts.breezeblue.clean_markdown),
                );
                Ok(NotifySynthParams {
                    engine,
                    voice: vid.to_string(),
                    rate: None,
                    extra,
                })
            }
            "edge" => {
                let voice = self.tts.edge.voice.trim();
                let voice = if voice.is_empty() {
                    DEFAULT_EDGE_VOICE
                } else {
                    voice
                };
                extra.insert(
                    "pitch".into(),
                    Value::from(self.tts.edge.pitch.clamp(TTS_PITCH_MIN, TTS_PITCH_MAX)),
                );
                Ok(NotifySynthParams {
                    engine,
                    voice: voice.to_string(),
                    rate: Some(self.tts.edge.rate.clamp(TTS_RATE_MIN, TTS_RATE_MAX)),
                    extra,
                })
            }
            "api" => {
                let voice = self.tts.api.voice.trim();
                if voice.is_empty() {
                    return Err("使用在线 API 合成时请先填写音色".to_string());
                }
                if self.kernel_fields.api_provider && !self.tts.api.provider.trim().is_empty() {
                    extra.insert(
                        "provider".into(),
                        Value::String(self.tts.api.provider.trim().to_string()),
                    );
                }
                if !self.tts.api.base_url.trim().is_empty() {
                    extra.insert(
                        "baseUrl".into(),
                        Value::String(self.tts.api.base_url.trim().to_string()),
                    );
                }
                if !self.tts.api.model.trim().is_empty() {
                    extra.insert(
                        "model".into(),
                        Value::String(self.tts.api.model.trim().to_string()),
                    );
                }
                if !self.tts.api.format.trim().is_empty() {
                    extra.insert(
                        "format".into(),
                        Value::String(self.tts.api.format.trim().to_string()),
                    );
                }
                Ok(NotifySynthParams {
                    engine,
                    voice: voice.to_string(),
                    rate: None,
                    extra,
                })
            }
            _ => {
                if self.kernel_fields.local_volume {
                    extra.insert(
                        "localVolume".into(),
                        Value::from(self.tts.local.volume.min(100)),
                    );
                }
                Ok(NotifySynthParams {
                    engine,
                    voice: self.tts.local.voice.trim().to_string(),
                    rate: Some(self.tts.local.rate.clamp(TTS_RATE_MIN, TTS_RATE_MAX)),
                    extra,
                })
            }
        }
    }

    /// 生成部分更新：只包含与 `server` 不同的字段（不含 `hasKey`）；没有差异时返回 `None`。
    ///
    /// ★ 内核读配置时没给的新增字段（见 [`NotifyKernelFields`]）一律不发：旧内核会因为一个不认识的字段拒掉整次保存。
    pub fn patch_against(&self, server: &NotifyConfig) -> Option<Value> {
        let old = serde_json::to_value(server).ok()?;
        let new = serde_json::to_value(self).ok()?;
        let mut patch = json_diff(&old, &new)?;
        if !server.kernel_fields.attention_min_turn {
            json_remove_path(&mut patch, &["events", "attention", "minTurnSec"]);
        }
        if !server.kernel_fields.done_include_federation {
            json_remove_path(&mut patch, &["events", "done", "includeFederation"]);
        }
        if !server.kernel_fields.local_volume {
            json_remove_path(&mut patch, &["tts", "local", "volume"]);
        }
        if !server.kernel_fields.tts_edge {
            json_remove_path(&mut patch, &["tts", "edge"]);
        }
        if !server.kernel_fields.tts_breezeblue {
            json_remove_path(&mut patch, &["tts", "breezeblue"]);
        }
        if !server.kernel_fields.api_provider {
            json_remove_path(&mut patch, &["tts", "api", "provider"]);
        }
        match &patch {
            Value::Object(m) if m.is_empty() => None,
            _ => Some(patch),
        }
    }
}

/// 递归比较两份 JSON，返回 `new` 中与 `old` 不同的部分（对象逐键比较，其余整值比较）。
pub fn json_diff(old: &Value, new: &Value) -> Option<Value> {
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            let mut out = Map::new();
            for (k, nv) in b {
                match a.get(k) {
                    Some(ov) => {
                        if let Some(d) = json_diff(ov, nv) {
                            out.insert(k.clone(), d);
                        }
                    }
                    None => {
                        out.insert(k.clone(), nv.clone());
                    }
                }
            }
            if out.is_empty() {
                None
            } else {
                Some(Value::Object(out))
            }
        }
        _ if old == new => None,
        _ => Some(new.clone()),
    }
}

/// 按路径删掉一个字段，并顺手删掉因此变空的上层对象；返回是否删到了。
pub fn json_remove_path(root: &mut Value, path: &[&str]) -> bool {
    let Some((first, rest)) = path.split_first() else {
        return false;
    };
    let Value::Object(map) = root else {
        return false;
    };
    if rest.is_empty() {
        return map.remove(*first).is_some();
    }
    let Some(child) = map.get_mut(*first) else {
        return false;
    };
    let removed = json_remove_path(child, rest);
    if removed && child.as_object().is_some_and(Map::is_empty) {
        map.remove(*first);
    }
    removed
}

/// 在 JSON 对象里按路径写入值（中间层不存在时自动建对象）。
pub fn json_set_path(root: &mut Value, path: &[&str], value: Value) {
    if path.is_empty() {
        *root = value;
        return;
    }
    if !root.is_object() {
        *root = Value::Object(Map::new());
    }
    let mut cur = root;
    for (i, key) in path.iter().enumerate() {
        let obj = match cur {
            Value::Object(m) => m,
            _ => return,
        };
        if i + 1 == path.len() {
            obj.insert((*key).to_string(), value);
            return;
        }
        let entry = obj
            .entry((*key).to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        cur = entry;
    }
}

// ── 事件 ──────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotifyAudio {
    pub url: String,
    /// 0–100；缺省时按 [`DEFAULT_VOLUME`] 播放。
    pub volume: Option<u32>,
    /// 实际用的声音（内核增补字段 `audio.mode`）：`chime` / `tts` / `phrase`；旧内核不带时为 `None`。
    pub mode: Option<String>,
}

/// 事件流里的一条提示事件（`type: "notify"`）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotifyEvent {
    pub seq: u64,
    pub kind: String,
    pub session_id: String,
    pub title: String,
    pub text: String,
    pub audio: Option<NotifyAudio>,
    pub sink: String,
    pub ts: i64,
    /// 语音播报失败或常用语音找不到、已回退默认提示音时为 `Some("chime")`。
    pub fallback: Option<String>,
    /// 回退的中文原因（内核增补字段 `fallbackReason`，≤ 160 字）。
    pub fallback_reason: Option<String>,
    /// 事件来源（内核增补字段 `source`）：`turn` / `ask_user` / `test`。
    pub source: String,
    /// 设置页「发送测试提示」发出的事件（内核增补字段 `test`）。
    pub test: bool,
}

impl NotifyEvent {
    /// 解析一条事件：`type` 存在时必须是 `notify`；缺 `type` 时至少要有 `kind`。
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let ty = json_str(o, "type").unwrap_or_default();
        let ty = ty.trim();
        if !ty.is_empty() && !ty.eq_ignore_ascii_case("notify") {
            return None;
        }
        if ty.is_empty() && !o.contains_key("kind") {
            return None;
        }
        let audio = o.get("audio").and_then(Value::as_object).and_then(|a| {
            let url = json_str(a, "url")?.trim().to_string();
            if url.is_empty() {
                return None;
            }
            Some(NotifyAudio {
                url,
                volume: json_u64(a, "volume").map(|n| n.min(100) as u32),
                mode: json_str(a, "mode")
                    .map(|m| m.trim().to_ascii_lowercase())
                    .filter(|m| !m.is_empty()),
            })
        });
        let fallback = json_str(o, "fallback").filter(|s| !s.trim().is_empty());
        // ★ 只在确实回退时才带原因；原因来自内核，按单行、限长处理后才进界面
        let fallback_reason = fallback.as_ref().and_then(|_| {
            json_str(o, "fallbackReason")
                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(160).collect::<String>())
        });
        Some(Self {
            seq: json_u64(o, "seq").unwrap_or(0),
            kind: json_str(o, "kind")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase(),
            session_id: json_str(o, "sessionId").unwrap_or_default(),
            title: json_str(o, "title").unwrap_or_default(),
            text: json_str(o, "text").unwrap_or_default(),
            audio,
            sink: json_str(o, "sink").unwrap_or_default(),
            ts: json_i64(o, "ts").unwrap_or(0),
            fallback,
            fallback_reason,
            source: json_str(o, "source")
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase(),
            test: json_bool(o, "test").unwrap_or(false),
        })
    }

    pub fn from_json_str(s: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(s.trim()).ok()?;
        Self::from_value(&v)
    }

    pub fn kind_enum(&self) -> Option<NotifyKind> {
        NotifyKind::parse(&self.kind)
    }

    /// ★ 只处理发给本端（`native`）或两端（`all`）的事件；`web` 以及缺省 / 未知取值一律不处理。
    pub fn is_for_native(&self) -> bool {
        sink_accepts_native(&self.sink)
    }

    /// 将当前通知事件精确映射到编译期内嵌 ION 轻音（若存在）。
    ///
    /// - 显式事件类型/来源：`echo_hit` / `memory_write` / `stage_complete` / `task_delivered` / `soft_reminder`；
    /// - 当内核未附带独立音频（`audio == None`）时，`done` → `TaskDelivered`、`attention` → `SoftReminder`。
    pub fn ion_audio_cue(&self) -> Option<IonAudioCue> {
        IonAudioCue::from_event_fields(&self.kind, &self.source, self.audio.is_some())
    }
}

pub fn sink_accepts_native(sink: &str) -> bool {
    let s = sink.trim();
    s.eq_ignore_ascii_case("native") || s.eq_ignore_ascii_case("all")
}

/// `GET /api/notify/recent?after=<seq>` → `(items, 最新 seq)`。
pub fn parse_recent(v: &Value) -> (Vec<NotifyEvent>, Option<u64>) {
    let items = v
        .get("items")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(NotifyEvent::from_value).collect())
        .unwrap_or_default();
    let latest = v.as_object().and_then(|o| json_u64(o, "seq"));
    (items, latest)
}

// ── 语音、常用语音库、TTS ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotifyVoice {
    pub name: String,
    pub culture: String,
    pub gender: String,
}

impl NotifyVoice {
    pub fn label_zh(&self) -> String {
        let gender = match self.gender.trim().to_ascii_lowercase().as_str() {
            "female" => "女声",
            "male" => "男声",
            "neutral" => "中性",
            "" => "",
            _ => self.gender.trim(),
        };
        let mut meta = Vec::new();
        if !self.culture.trim().is_empty() {
            meta.push(self.culture.trim().to_string());
        }
        if !gender.is_empty() {
            meta.push(gender.to_string());
        }
        if meta.is_empty() {
            self.name.clone()
        } else {
            format!("{}（{}）", self.name, meta.join(" · "))
        }
    }
}

/// `GET /api/notify/voices`。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotifyVoices {
    pub available: bool,
    pub local: Vec<NotifyVoice>,
    pub edge_available: bool,
    pub edge: Vec<NotifyVoice>,
    /// 不可用的原因（内核增补字段 `error`）。
    pub error: Option<String>,
}

impl NotifyVoices {
    pub fn from_value(v: &Value) -> Self {
        let Some(o) = v.as_object() else {
            return Self::default();
        };
        let parse_list = |key: &str| -> Vec<NotifyVoice> {
            o.get(key)
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| {
                            let io = it.as_object()?;
                            let name = json_str(io, "name")?.trim().to_string();
                            if name.is_empty() {
                                return None;
                            }
                            Some(NotifyVoice {
                                name,
                                culture: json_str(io, "culture").unwrap_or_default(),
                                gender: json_str(io, "gender").unwrap_or_default(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let local = parse_list("local");
        let edge = parse_list("edge");
        Self {
            available: json_bool(o, "available").unwrap_or(!local.is_empty()),
            local,
            edge_available: json_bool(o, "edgeAvailable").unwrap_or(!edge.is_empty()),
            edge,
            error: json_str(o, "error")
                .map(|s| s.trim().chars().take(200).collect::<String>())
                .filter(|s| !s.is_empty()),
        }
    }
}

/// 常用语音库的一条。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotifyPhrase {
    pub id: String,
    pub name: String,
    pub text: String,
    pub engine: String,
    pub voice: String,
    pub bytes: u64,
    pub duration_ms: u64,
    pub created_at_ms: Option<i64>,
    pub last_used_at_ms: Option<i64>,
    pub uses: u64,
    pub pinned: bool,
    /// 音频地址（内核增补字段 `url`）；旧内核不带时按 id 拼出 `/api/notify/audio/<id>`。
    pub url: Option<String>,
}

impl NotifyPhrase {
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let id = json_str(o, "id")?.trim().to_string();
        if !valid_audio_id(&id) {
            return None;
        }
        Some(Self {
            id,
            name: json_str(o, "name").unwrap_or_default(),
            text: json_str(o, "text").unwrap_or_default(),
            engine: json_str(o, "engine").unwrap_or_default(),
            voice: json_str(o, "voice").unwrap_or_default(),
            bytes: json_u64(o, "bytes").unwrap_or(0),
            duration_ms: json_u64(o, "durationMs").unwrap_or(0),
            created_at_ms: json_time_ms(o, "createdAt"),
            last_used_at_ms: json_time_ms(o, "lastUsedAt"),
            uses: json_u64(o, "uses").unwrap_or(0),
            pinned: json_bool(o, "pinned").unwrap_or(false),
            url: json_str(o, "url")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
        })
    }

    /// 播放用的地址：优先用内核给的 `url`，没有时按 id 拼；最终仍要过 [`resolve_audio_path`] 的白名单。
    pub fn audio_url(&self) -> Option<String> {
        self.url.clone().or_else(|| audio_path_for_id(&self.id))
    }

    /// 兼容直接返回条目，或包在 `item` / `phrase` 里。
    pub fn from_response(v: &Value) -> Option<Self> {
        Self::from_value(v)
            .or_else(|| v.get("item").and_then(Self::from_value))
            .or_else(|| v.get("phrase").and_then(Self::from_value))
    }

    /// 列表里显示的名字：没有名字时取文字开头。
    pub fn display_name(&self) -> String {
        let n = self.name.trim();
        if !n.is_empty() {
            return n.to_string();
        }
        let t: String = self.text.trim().chars().take(16).collect();
        if t.is_empty() {
            self.id.clone()
        } else if self.text.trim().chars().count() > 16 {
            format!("{t}...")
        } else {
            t
        }
    }
}

/// `GET /api/notify/phrases` → 条目列表（也接受直接返回数组）。
pub fn parse_phrase_list(v: &Value) -> Vec<NotifyPhrase> {
    let arr = v
        .get("items")
        .and_then(Value::as_array)
        .or_else(|| v.as_array());
    arr.map(|a| a.iter().filter_map(NotifyPhrase::from_value).collect())
        .unwrap_or_default()
}

/// `POST /api/notify/tts` 的结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotifyTtsResult {
    pub id: String,
    pub cached: bool,
    pub bytes: u64,
    pub duration_ms: u64,
    pub url: String,
}

impl NotifyTtsResult {
    pub fn from_value(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let id = json_str(o, "id").unwrap_or_default().trim().to_string();
        let url = json_str(o, "url")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| audio_path_for_id(&id))?;
        Some(Self {
            id,
            cached: json_bool(o, "cached").unwrap_or(false),
            bytes: json_u64(o, "bytes").unwrap_or(0),
            duration_ms: json_u64(o, "durationMs").unwrap_or(0),
            url,
        })
    }
}

/// 音频 / 常用语音 id：只允许字母、数字、`-`、`_`（拼进 URL 路径前的防注入校验）。
pub fn valid_audio_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub fn audio_path_for_id(id: &str) -> Option<String> {
    valid_audio_id(id).then(|| format!("/api/notify/audio/{id}"))
}

/// 把事件里的 `audio.url` 解析成可请求的路径。
///
/// ★ 只接受本机内核 `/api/notify/` 下的地址：相对路径，或主机端口与内核一致的绝对地址；
///   其余一律拒绝，避免被一条事件带去请求任意接口。
pub fn resolve_audio_path(url: &str, base_url: &str) -> Result<String, String> {
    let u = url.trim();
    if u.is_empty() {
        return Err("事件没有携带音频地址".to_string());
    }
    if u.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("音频地址包含非法字符".to_string());
    }
    let path = if u.starts_with("//") {
        return Err("音频地址格式不受支持".to_string());
    } else if u.starts_with('/') {
        u.to_string()
    } else if u.starts_with("http://") || u.starts_with("https://") {
        let parsed = url::Url::parse(u).map_err(|_| "音频地址无法解析".to_string())?;
        let base = url::Url::parse(base_url).map_err(|_| "内核地址无法解析".to_string())?;
        let same_origin = parsed.scheme() == "http"
            && parsed.host_str().map(|h| h.to_ascii_lowercase())
                == base.host_str().map(|h| h.to_ascii_lowercase())
            && parsed.port_or_known_default() == base.port_or_known_default();
        if !same_origin {
            return Err("音频地址不属于本机内核，已拒绝".to_string());
        }
        match parsed.query() {
            Some(q) => format!("{}?{q}", parsed.path()),
            None => parsed.path().to_string(),
        }
    } else {
        return Err("音频地址格式不受支持".to_string());
    };
    let lower = path.to_ascii_lowercase();
    if !lower.starts_with("/api/notify/") {
        return Err("音频地址不在 /api/notify/ 之下，已拒绝".to_string());
    }
    if lower.contains("..") || lower.contains("%2e") || lower.contains('\\') {
        return Err("音频地址包含路径穿越片段，已拒绝".to_string());
    }
    Ok(path)
}

// ── ION v2.0 5 枚编译期内嵌事件音与单通道非重叠冷却守卫 ─────────────────────

/// ION Style v2.0 5 枚默认静默事件音（编译期 `include_bytes!` 内嵌，脱离源码树独立单包仍可离线播放）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IonAudioCue {
    /// 回声命中（`D4 → A4`, 490ms, 冷却 3s）
    EchoHit,
    /// 记忆写入（`F4 → D4`, 510ms, 冷却 4.5s）
    MemoryWrite,
    /// 阶段完成（`D4 → F4 → A4 → D5`, 840ms, 冷却 5s）
    StageComplete,
    /// 任务交付（六音签名 `D4-F4-A4-C5-E5-D5`, 1560ms, 冷却 12s）
    TaskDelivered,
    /// 柔和提醒（`E4 → D4`, 1130ms, 冷却 30s）
    SoftReminder,
}

impl IonAudioCue {
    pub const COUNT: usize = 5;

    pub const ALL: [Self; Self::COUNT] = [
        Self::EchoHit,
        Self::MemoryWrite,
        Self::StageComplete,
        Self::TaskDelivered,
        Self::SoftReminder,
    ];

    #[inline]
    pub const fn index(self) -> usize {
        match self {
            Self::EchoHit => 0,
            Self::MemoryWrite => 1,
            Self::StageComplete => 2,
            Self::TaskDelivered => 3,
            Self::SoftReminder => 4,
        }
    }

    #[allow(dead_code)]
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EchoHit => "echo_hit",
            Self::MemoryWrite => "memory_write",
            Self::StageComplete => "stage_complete",
            Self::TaskDelivered => "task_delivered",
            Self::SoftReminder => "soft_reminder",
        }
    }

    /// 从事件 `kind` / `source` 字段精确映射对应的 ION 轻音类型。
    pub fn from_event_fields(kind: &str, source: &str, has_kernel_audio: bool) -> Option<Self> {
        let k = kind.trim().to_ascii_lowercase();
        let s = source.trim().to_ascii_lowercase();
        match k.as_str() {
            "echo_hit" | "echo" => Some(Self::EchoHit),
            "memory_write" | "memory" => Some(Self::MemoryWrite),
            "stage_complete" | "stage" => Some(Self::StageComplete),
            "task_delivered" => Some(Self::TaskDelivered),
            "soft_reminder" => Some(Self::SoftReminder),
            "done" if !has_kernel_audio => match s.as_str() {
                "stage" | "stage_complete" => Some(Self::StageComplete),
                _ => Some(Self::TaskDelivered),
            },
            "attention" if !has_kernel_audio => Some(Self::SoftReminder),
            _ => match s.as_str() {
                "echo" | "echo_hit" => Some(Self::EchoHit),
                "memory" | "memory_write" | "mo" => Some(Self::MemoryWrite),
                "stage" | "stage_complete" => Some(Self::StageComplete),
                "task_delivered" => Some(Self::TaskDelivered),
                "soft_reminder" => Some(Self::SoftReminder),
                _ => None,
            },
        }
    }

    #[inline]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::EchoHit => "回声命中",
            Self::MemoryWrite => "记忆写入",
            Self::StageComplete => "阶段完成",
            Self::TaskDelivered => "任务交付",
            Self::SoftReminder => "柔和提醒",
        }
    }

    #[inline]
    pub const fn duration_ms(self) -> u64 {
        match self {
            Self::EchoHit => 490,
            Self::MemoryWrite => 510,
            Self::StageComplete => 840,
            Self::TaskDelivered => 1_560,
            Self::SoftReminder => 1_130,
        }
    }

    #[inline]
    pub const fn cooldown_ms(self) -> u64 {
        match self {
            Self::EchoHit => 3_000,
            Self::MemoryWrite => 4_500,
            Self::StageComplete => 5_000,
            Self::TaskDelivered => 12_000,
            Self::SoftReminder => 30_000,
        }
    }

    /// 编译期内嵌 WAV 原始字节（合计 799,312 B / ~781 KB，绝不含 `audition.wav`）。
    #[inline]
    pub const fn embedded_wav_bytes(self) -> &'static [u8] {
        match self {
            Self::EchoHit => include_bytes!("../../assets/ion/sounds/echo_hit.wav"),
            Self::MemoryWrite => include_bytes!("../../assets/ion/sounds/memory_write.wav"),
            Self::StageComplete => include_bytes!("../../assets/ion/sounds/stage_complete.wav"),
            Self::TaskDelivered => include_bytes!("../../assets/ion/sounds/task_delivered.wav"),
            Self::SoftReminder => include_bytes!("../../assets/ion/sounds/soft_reminder.wav"),
        }
    }
}

/// ION 界面轻音反馈配置（严守 `enabled_by_default = false` 默认静音铁律）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IonUiAudioConfig {
    /// 默认关闭，仅用户在「设置 → 提示音与播报」显式开启后生效。
    pub enabled: bool,
    /// 轻音音量 `0..=100`（默认 `70`）。
    pub volume: u32,
    /// 系统免打扰 / 静默开关。
    pub do_not_disturb: bool,
}

impl Default for IonUiAudioConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            volume: DEFAULT_VOLUME,
            do_not_disturb: false,
        }
    }
}

impl IonUiAudioConfig {
    /// 规整并校验字段范围（音量钳位到 `0..=100`）。
    #[inline]
    pub fn normalized(mut self) -> Self {
        self.volume = self.volume.min(100);
        self
    }

    /// 检查配置是否合法（音量在 `0..=100` 区间）。
    #[allow(dead_code)]
    #[inline]
    pub fn is_valid(&self) -> bool {
        self.volume <= 100
    }
}

/// ION 事件音被守卫静默丢弃的原因（便于单测与观测）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IonAudioSkipReason {
    Disabled,
    FocusMuted,
    DoNotDisturb,
    TtsSpeaking,
    ChannelBusy,
    Cooldown,
    EmptyBatch,
}

/// 全局单通道非重叠、带独立冷却与 TTS `play_hold` 避让的 ION 事件音守卫。
///
/// 铁律：
/// 1. `enabled_by_default = false`；
/// 2. `Focus` 模式与免打扰自动静音；
/// 3. 语音播报（TTS / 内核提示音 `play_hold`）期间直接静默丢弃，绝不调用 `PlaySoundW` 掐断人声；
/// 4. 全局单通道非重叠（`overlap = false`）：上一枚轻音未播完时不叠音；
/// 5. 每枚事件音独立冷却（`3s / 4.5s / 5s / 12s / 30s`），批量动作只响一次。
#[derive(Debug, Default)]
pub struct IonAudioGate {
    channel_busy_until: Option<Instant>,
    last_played: [Option<Instant>; IonAudioCue::COUNT],
    tts_hold_until: Option<Instant>,
}

impl IonAudioGate {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::default()
    }

    /// 同步 `NotifyService` 播放队列的 TTS / 语音播报保护窗口。
    pub fn set_tts_hold_until(&mut self, until: Option<Instant>) {
        self.tts_hold_until = until;
    }

    /// 当前是否处于 TTS / 语音播报占用期（此期间严禁播放 UI 轻音）。
    #[inline]
    pub fn is_tts_holding(&self, now: Instant) -> bool {
        self.tts_hold_until.is_some_and(|until| now < until)
    }

    /// 尝试获取一次单通道轻音播放许可；若通过则立即记账冷却与声道占用窗口。
    pub fn try_acquire(
        &mut self,
        cue: IonAudioCue,
        now: Instant,
        cfg: IonUiAudioConfig,
        focus_mode: bool,
    ) -> Result<(), IonAudioSkipReason> {
        let cfg = cfg.normalized();
        if !cfg.enabled || cfg.volume == 0 {
            return Err(IonAudioSkipReason::Disabled);
        }
        if focus_mode {
            return Err(IonAudioSkipReason::FocusMuted);
        }
        if cfg.do_not_disturb {
            return Err(IonAudioSkipReason::DoNotDisturb);
        }
        if self.is_tts_holding(now) {
            return Err(IonAudioSkipReason::TtsSpeaking);
        }
        if self.channel_busy_until.is_some_and(|until| now < until) {
            return Err(IonAudioSkipReason::ChannelBusy);
        }
        let idx = cue.index();
        if let Some(prev) = self.last_played[idx] {
            if now.saturating_duration_since(prev) < Duration::from_millis(cue.cooldown_ms()) {
                return Err(IonAudioSkipReason::Cooldown);
            }
        }
        self.last_played[idx] = Some(now);
        self.channel_busy_until = Some(now + Duration::from_millis(cue.duration_ms()));
        Ok(())
    }

    /// 批量动作入口（如批量写入多条记忆）：整批至多响一次，`count == 0` 直接静默。
    pub fn try_acquire_batch(
        &mut self,
        cue: IonAudioCue,
        count: usize,
        now: Instant,
        cfg: IonUiAudioConfig,
        focus_mode: bool,
    ) -> Result<(), IonAudioSkipReason> {
        if count == 0 {
            return Err(IonAudioSkipReason::EmptyBatch);
        }
        self.try_acquire(cue, now, cfg, focus_mode)
    }

    /// 重置全部冷却与占用态（仅测试或设置重置用）。
    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.channel_busy_until = None;
        self.last_played = [None; IonAudioCue::COUNT];
    }
}

#[cfg(test)]
mod ion_audio_cue_tests {
    use super::{IonAudioCue, IonAudioGate, IonAudioSkipReason, IonUiAudioConfig, NotifyEvent, DEFAULT_VOLUME};
    use crate::notify::wav::parse_wav;
    use std::time::{Duration, Instant};

    #[test]
    fn embedded_ion_wavs_parse_cleanly_and_total_under_800kb() {
        let mut total_bytes = 0usize;
        for cue in IonAudioCue::ALL {
            let bytes = cue.embedded_wav_bytes();
            total_bytes += bytes.len();
            let layout = parse_wav(bytes)
                .unwrap_or_else(|e| panic!("embedded {:?} WAV failed parse: {:?}", cue, e));
            assert_eq!(layout.format.channels, 2, "{:?} channels", cue);
            assert_eq!(layout.format.sample_rate, 44_100, "{:?} sample_rate", cue);
            assert_eq!(layout.format.bits_per_sample, 16, "{:?} bit_depth", cue);
            let dur = layout.format.duration_of(layout.data_range.len());
            assert!(dur.as_millis() >= 400, "{:?} duration", cue);
        }
        assert!(
            total_bytes < 820_000,
            "5 embedded ION WAVs must exclude audition.wav (<820KB), got {total_bytes} B"
        );
    }

    #[test]
    fn ion_audio_gate_enforces_default_mute_focus_cooldown_non_overlap_and_tts_yield() {
        let mut gate = IonAudioGate::new();
        let t0 = Instant::now();
        let default_cfg = IonUiAudioConfig::default();
        assert!(!default_cfg.enabled, "ION UI audio must default to silent");
        assert_eq!(
            gate.try_acquire(IonAudioCue::EchoHit, t0, default_cfg, false),
            Err(IonAudioSkipReason::Disabled)
        );

        let enabled_cfg = IonUiAudioConfig {
            enabled: true,
            volume: 70,
            do_not_disturb: false,
        };
        // Focus & DND mute
        assert_eq!(
            gate.try_acquire(IonAudioCue::EchoHit, t0, enabled_cfg, true),
            Err(IonAudioSkipReason::FocusMuted)
        );
        assert_eq!(
            gate.try_acquire(
                IonAudioCue::EchoHit,
                t0,
                IonUiAudioConfig {
                    do_not_disturb: true,
                    ..enabled_cfg
                },
                false,
            ),
            Err(IonAudioSkipReason::DoNotDisturb)
        );

        // TTS play_hold avoidance
        gate.set_tts_hold_until(Some(t0 + Duration::from_secs(5)));
        assert_eq!(
            gate.try_acquire(IonAudioCue::EchoHit, t0 + Duration::from_secs(1), enabled_cfg, false),
            Err(IonAudioSkipReason::TtsSpeaking)
        );
        gate.set_tts_hold_until(None);

        // First EchoHit passes
        let t1 = t0 + Duration::from_secs(6);
        assert_eq!(gate.try_acquire(IonAudioCue::EchoHit, t1, enabled_cfg, false), Ok(()));
        // Non-overlapping channel busy for another cue within 490ms
        assert_eq!(
            gate.try_acquire(
                IonAudioCue::MemoryWrite,
                t1 + Duration::from_millis(200),
                enabled_cfg,
                false,
            ),
            Err(IonAudioSkipReason::ChannelBusy)
        );
        // After channel clears (>490ms), MemoryWrite passes while EchoHit is still in 3s cooldown
        assert_eq!(
            gate.try_acquire(
                IonAudioCue::EchoHit,
                t1 + Duration::from_millis(1_000),
                enabled_cfg,
                false,
            ),
            Err(IonAudioSkipReason::Cooldown)
        );
        assert_eq!(
            gate.try_acquire_batch(
                IonAudioCue::MemoryWrite,
                5,
                t1 + Duration::from_millis(600),
                enabled_cfg,
                false,
            ),
            Ok(())
        );
        assert_eq!(
            gate.try_acquire_batch(
                IonAudioCue::MemoryWrite,
                0,
                t1 + Duration::from_secs(10),
                enabled_cfg,
                false,
            ),
            Err(IonAudioSkipReason::EmptyBatch)
        );
        // EchoHit passes again after 3s cooldown
        assert_eq!(
            gate.try_acquire(
                IonAudioCue::EchoHit,
                t1 + Duration::from_millis(3_100),
                enabled_cfg,
                false,
            ),
            Ok(())
        );
    }

    #[test]
    fn ion_ui_audio_config_defaults_muted_and_normalizes_serde_roundtrip() {
        let def = IonUiAudioConfig::default();
        assert!(!def.enabled);
        assert_eq!(def.volume, DEFAULT_VOLUME);
        assert!(!def.do_not_disturb);
        assert!(def.is_valid());

        // 空 JSON 或缺省字段保持默认静音（enabled = false）
        let empty: IonUiAudioConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, def);
        assert!(!empty.enabled);

        let partial: IonUiAudioConfig = serde_json::from_str(r#"{"volume":250,"doNotDisturb":true}"#).unwrap();
        assert!(!partial.enabled);
        assert!(!partial.is_valid());
        let clamped = partial.normalized();
        assert_eq!(clamped.volume, 100);
        assert!(clamped.do_not_disturb);
        assert!(clamped.is_valid());

        // Serialize / Deserialize 往返
        let custom = IonUiAudioConfig {
            enabled: true,
            volume: 65,
            do_not_disturb: true,
        };
        let json = serde_json::to_string(&custom).unwrap();
        let decoded: IonUiAudioConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, custom);
    }

    #[test]
    fn notify_event_maps_ion_audio_cues_accurately() {
        let echo = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"echo_hit","sink":"native"}"#).unwrap();
        assert_eq!(echo.ion_audio_cue(), Some(IonAudioCue::EchoHit));

        let mem = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"memory_write","sink":"all"}"#).unwrap();
        assert_eq!(mem.ion_audio_cue(), Some(IonAudioCue::MemoryWrite));

        let stage = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"stage_complete","sink":"native"}"#).unwrap();
        assert_eq!(stage.ion_audio_cue(), Some(IonAudioCue::StageComplete));

        let delivered = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"task_delivered","sink":"native"}"#).unwrap();
        assert_eq!(delivered.ion_audio_cue(), Some(IonAudioCue::TaskDelivered));

        let reminder = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"soft_reminder","sink":"native"}"#).unwrap();
        assert_eq!(reminder.ion_audio_cue(), Some(IonAudioCue::SoftReminder));

        // 传统 done / attention 无内核 audio 时分别映射 TaskDelivered / SoftReminder；有 audio 时让位给内核音频
        let done_no_audio = NotifyEvent::from_json_str(r#"{"type":"notify","kind":"done","sink":"native"}"#).unwrap();
        assert_eq!(done_no_audio.ion_audio_cue(), Some(IonAudioCue::TaskDelivered));
        let done_with_audio = NotifyEvent::from_json_str(
            r#"{"type":"notify","kind":"done","sink":"native","audio":{"url":"/api/notify/chime/done","volume":70}}"#,
        )
        .unwrap();
        assert_eq!(done_with_audio.ion_audio_cue(), None);
    }
}
