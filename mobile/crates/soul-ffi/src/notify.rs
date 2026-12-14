//! 提示音与语音播报（对应电脑端 `src/notify/`：settings / chime / events / service / tts-*）。
//!
//! - **设置**：存 `config/notify.json`，字段与默认值照 `settings.mjs`（手机端不适用的去掉：`playOn`
//!   只有本机一个播放端、`cache` 不做磁盘缓存、`phrase` 常用语音库没做、`edge` 引擎要走非官方 WebSocket）。
//!   读的时候宽进（坏了的项退回默认值），写的时候严出（有一项不过就一项都不改，报第一处错）。
//! - **密钥**：语音接口的密钥进密钥柜，槽位 `tts:api`、`tts:breezeblue`，不进 notify.json。
//! - **什么时候响**：照 `service.mjs` 的 `classifyTurn` / `turnEnded` / `attention` 和 `events.mjs` 的冷却。
//!   手机端没有联邦投递，对应「别人投来的活做完默认不响」的是**自主回合**（`include_autonomy`）。
//!   判定在 Rust 里做（可测），Kotlin 只负责在回合开始、结束、需要关注时把事实交进来，按返回的提示去播放。
//! - **默认提示音**：照 `chime.mjs` 现算的 16-bit PCM WAV，同一份代码永远算出同一串字节。

use std::collections::HashMap;
use std::fs;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use soul_llm::tts::{self, ApiProvider, AudioFormat, BreezeBlueVoices, TtsError};
use soul_llm::weburl::WebUrl;
use zeroize::Zeroizing;

use crate::engine::{Inner, SoulEngine};
use crate::error::{SendPhase, SoulError};
use crate::types::{AttentionItem, TurnOrigin, TurnOutcome};

/// 语音接口密钥在密钥柜里的槽位。
pub const SLOT_API: &str = "tts:api";
pub const SLOT_BREEZEBLUE: &str = "tts:breezeblue";
/// 播报文字最多多少字（码点）。
pub const TEXT_MAX: usize = tts::TEXT_MAX;

// ———————————————————————————— 设置 ————————————————————————————

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum NotifyKind {
    /// 需要你操作（ask_user、审批、回合停在半路）。
    Attention,
    /// 任务完成。
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum SoundMode {
    /// 默认提示音。
    Chime,
    /// 把「播报文字」念出来。
    Tts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum TtsEngine {
    /// Android 系统的 TextToSpeech（对应电脑端的 local / SAPI）。由 Kotlin 合成，Rust 不经手。
    Local,
    /// BreezeBlue（ElevenLabs 兼容）。
    Breezeblue,
    /// 在线 / 自建接口（五种协议模板）。
    Api,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum TtsApiProvider {
    Openai,
    Fish,
    Cosyvoice,
    Gptsovits,
    Doubao,
}

impl TtsApiProvider {
    fn to_llm(self) -> ApiProvider {
        match self {
            TtsApiProvider::Openai => ApiProvider::OpenAi,
            TtsApiProvider::Fish => ApiProvider::Fish,
            TtsApiProvider::Cosyvoice => ApiProvider::CosyVoice,
            TtsApiProvider::Gptsovits => ApiProvider::GptSovits,
            TtsApiProvider::Doubao => ApiProvider::Doubao,
        }
    }

    fn from_llm(p: ApiProvider) -> Self {
        match p {
            ApiProvider::OpenAi => TtsApiProvider::Openai,
            ApiProvider::Fish => TtsApiProvider::Fish,
            ApiProvider::CosyVoice => TtsApiProvider::Cosyvoice,
            ApiProvider::GptSovits => TtsApiProvider::Gptsovits,
            ApiProvider::Doubao => TtsApiProvider::Doubao,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
#[serde(rename_all = "lowercase")]
pub enum TtsAudioFormat {
    Wav,
    Mp3,
    Auto,
}

impl TtsAudioFormat {
    fn to_llm(self) -> AudioFormat {
        match self {
            TtsAudioFormat::Wav => AudioFormat::Wav,
            TtsAudioFormat::Mp3 => AudioFormat::Mp3,
            TtsAudioFormat::Auto => AudioFormat::Auto,
        }
    }

    fn from_llm(f: AudioFormat) -> Self {
        match f {
            AudioFormat::Wav => TtsAudioFormat::Wav,
            AudioFormat::Mp3 => TtsAudioFormat::Mp3,
            AudioFormat::Auto => TtsAudioFormat::Auto,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase", default)]
pub struct NotifyEventSettings {
    pub enabled: bool,
    /// 回合至少跑了这么多秒才提示（短回合人多半还盯着屏幕）。ask_user / 审批不看这一项，一律立即提示。
    pub min_turn_sec: u32,
    pub mode: SoundMode,
    /// `mode = Tts` 时念的文字。
    pub text: String,
}

impl Default for NotifyEventSettings {
    fn default() -> Self {
        Self { enabled: true, min_turn_sec: 3, mode: SoundMode::Chime, text: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalTtsSettings {
    /// 系统语音名；空 = 系统默认。
    pub voice: String,
    /// 语速 -10..=10（0 = 正常）。
    pub rate: i32,
    /// 音量 0..=100。
    pub volume: u32,
}

impl Default for LocalTtsSettings {
    fn default() -> Self {
        Self { voice: String::new(), rate: 0, volume: 100 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase", default)]
pub struct BreezeBlueSettings {
    pub base_url: String,
    pub voice_id: String,
    pub voice_id_en: String,
    pub voice_id_ja: String,
    pub stability: f32,
    pub similarity_boost: f32,
    pub clean_markdown: bool,
}

impl Default for BreezeBlueSettings {
    fn default() -> Self {
        Self {
            base_url: tts::BREEZEBLUE_DEFAULT_BASE_URL.into(),
            voice_id: String::new(),
            voice_id_en: String::new(),
            voice_id_ja: String::new(),
            stability: 0.5,
            similarity_boost: 0.78,
            clean_markdown: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase", default)]
pub struct ApiTtsSettings {
    pub provider: TtsApiProvider,
    pub base_url: String,
    pub model: String,
    pub voice: String,
    pub format: TtsAudioFormat,
}

impl Default for ApiTtsSettings {
    fn default() -> Self {
        Self { provider: TtsApiProvider::Openai, base_url: String::new(), model: "tts-1".into(), voice: "alloy".into(), format: TtsAudioFormat::Wav }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase", default)]
pub struct TtsSettings {
    pub engine: TtsEngine,
    pub local: LocalTtsSettings,
    pub breezeblue: BreezeBlueSettings,
    pub api: ApiTtsSettings,
}

impl Default for TtsSettings {
    fn default() -> Self {
        Self { engine: TtsEngine::Local, local: LocalTtsSettings::default(), breezeblue: BreezeBlueSettings::default(), api: ApiTtsSettings::default() }
    }
}

/// 提示音设置（`config/notify.json`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase", default)]
pub struct NotifySettings {
    /// 总开关。
    pub enabled: bool,
    /// 提示音量 0..=100。
    pub volume: u32,
    /// 同一类提示在这么多秒内只响一次。
    pub cooldown_sec: u32,
    pub attention: NotifyEventSettings,
    pub done: NotifyEventSettings,
    /// 自主回合做完也提示（对应电脑端的 `done.includeFederation`：不是人交代的活，默认不响）。
    pub include_autonomy: bool,
    pub tts: TtsSettings,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            volume: 70,
            cooldown_sec: 3,
            attention: NotifyEventSettings { enabled: true, min_turn_sec: 3, mode: SoundMode::Chime, text: "需要你来处理一下".into() },
            done: NotifyEventSettings { enabled: true, min_turn_sec: 5, mode: SoundMode::Chime, text: "任务完成了".into() },
            include_autonomy: false,
            tts: TtsSettings::default(),
        }
    }
}

fn bad(field: &str, msg: impl Into<String>) -> SoulError {
    SoulError::invalid("INVALID_INPUT", field, msg)
}

/// 文字收拾：\r\n → \n，去掉控制字符（保留换行和制表），去首尾空白。
pub fn clean_text(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect::<String>().trim().to_string()
}

fn short_text(field: &str, label: &str, v: &str, min: usize, max: usize) -> Result<String, SoulError> {
    let s = v.trim();
    if s.chars().any(char::is_control) {
        return Err(bad(field, format!("{label}里不能有换行或控制字符")));
    }
    let n = s.chars().count();
    if n < min {
        return Err(bad(field, format!("{label}不能为空")));
    }
    if n > max {
        return Err(bad(field, format!("{label}太长（最多 {max} 个字符）")));
    }
    Ok(s.to_string())
}

/// 接口地址：空串（= 没配）或不带账号密码、查询串的 http(s) 地址。
fn base_url(field: &str, label: &str, v: &str) -> Result<String, SoulError> {
    let s = v.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    if s.chars().count() > 500 {
        return Err(bad(field, format!("{label}太长（最多 500 个字符）")));
    }
    let u = WebUrl::parse(s).map_err(|e| bad(field, format!("{label}不对：{e}")))?;
    if u.has_userinfo {
        return Err(bad(field, format!("{label}里不要带账号密码（会被明文存下来）；密钥请填在「密钥」一栏")));
    }
    if u.has_query || u.has_fragment {
        return Err(bad(field, format!("{label}里不要带 ? 或 # 后面的部分")));
    }
    Ok(s.to_string())
}

fn range_u32(field: &str, label: &str, v: u32, lo: u32, hi: u32) -> Result<u32, SoulError> {
    if v < lo || v > hi { Err(bad(field, format!("{label}要是 {lo} 到 {hi} 之间的整数"))) } else { Ok(v) }
}

fn unit_f32(field: &str, label: &str, v: f32) -> Result<f32, SoulError> {
    if !v.is_finite() || !(0.0..=1.0).contains(&v) {
        return Err(bad(field, format!("{label}要是 0 到 1 之间的数字")));
    }
    Ok((v * 100.0).round() / 100.0)
}

fn event(field: &str, e: &NotifyEventSettings) -> Result<NotifyEventSettings, SoulError> {
    let min_turn_sec = range_u32(&format!("{field}.minTurnSec"), "回合最短时长", e.min_turn_sec, 0, 86_400)?;
    let text = clean_text(&e.text);
    if text.chars().count() > TEXT_MAX {
        return Err(bad(&format!("{field}.text"), format!("播报文字最多 {TEXT_MAX} 字")));
    }
    if e.mode == SoundMode::Tts && text.is_empty() {
        return Err(bad(&format!("{field}.text"), "选了语音播报，但播报文字是空的"));
    }
    Ok(NotifyEventSettings { enabled: e.enabled, min_turn_sec, mode: e.mode, text })
}

/// 严格校验（写入前）：有一项不过就报那一项，不改任何东西。返回规整后的设置。
pub fn validate(s: &NotifySettings) -> Result<NotifySettings, SoulError> {
    let volume = range_u32("volume", "音量", s.volume, 0, 100)?;
    let cooldown_sec = range_u32("cooldownSec", "冷却时间", s.cooldown_sec, 0, 3600)?;
    let attention = event("attention", &s.attention)?;
    let done = event("done", &s.done)?;
    let l = &s.tts.local;
    if !(-10..=10).contains(&l.rate) {
        return Err(bad("tts.local.rate", "语速要是 -10 到 10 之间的整数"));
    }
    let local = LocalTtsSettings {
        voice: short_text("tts.local.voice", "本机语音名", &l.voice, 0, 200)?,
        rate: l.rate,
        volume: range_u32("tts.local.volume", "本机合成音量", l.volume, 0, 100)?,
    };
    let b = &s.tts.breezeblue;
    let bb_url = base_url("tts.breezeblue.baseUrl", "BreezeBlue 接口地址", &b.base_url)?;
    let breezeblue = BreezeBlueSettings {
        base_url: if bb_url.is_empty() { tts::BREEZEBLUE_DEFAULT_BASE_URL.into() } else { bb_url },
        voice_id: short_text("tts.breezeblue.voiceId", "BreezeBlue 主音色 ID", &b.voice_id, 0, 160)?,
        voice_id_en: short_text("tts.breezeblue.voiceIdEn", "BreezeBlue 英文音色 ID", &b.voice_id_en, 0, 160)?,
        voice_id_ja: short_text("tts.breezeblue.voiceIdJa", "BreezeBlue 日文音色 ID", &b.voice_id_ja, 0, 160)?,
        stability: unit_f32("tts.breezeblue.stability", "BreezeBlue 稳定性", b.stability)?,
        similarity_boost: unit_f32("tts.breezeblue.similarityBoost", "BreezeBlue 相似度", b.similarity_boost)?,
        clean_markdown: b.clean_markdown,
    };
    let a = &s.tts.api;
    let api = ApiTtsSettings {
        provider: a.provider,
        base_url: base_url("tts.api.baseUrl", "语音接口地址", &a.base_url)?,
        model: short_text("tts.api.model", "语音模型名", &a.model, 1, 100)?,
        voice: short_text("tts.api.voice", "接口音色", &a.voice, 1, 100)?,
        format: a.format,
    };
    Ok(NotifySettings {
        enabled: s.enabled,
        volume,
        cooldown_sec,
        attention,
        done,
        include_autonomy: s.include_autonomy,
        tts: TtsSettings { engine: s.tts.engine, local, breezeblue, api },
    })
}

/// 宽进（读盘时）：哪一项不合法就退回那一项的默认值，绝不因为一个字段让提示音起不来。
pub fn sanitize(s: NotifySettings) -> NotifySettings {
    let d = NotifySettings::default();
    let mut out = s;
    if validate(&out).is_ok() {
        return out;
    }
    // 逐项试：把不合法的那一项换成默认值，直到整体通过（字段有限，最多十几轮）
    for _ in 0..32 {
        let Err(SoulError::Invalid { field, .. }) = validate(&out) else { break };
        match field.as_str() {
            "volume" => out.volume = d.volume,
            "cooldownSec" => out.cooldown_sec = d.cooldown_sec,
            "attention.minTurnSec" => out.attention.min_turn_sec = d.attention.min_turn_sec,
            "attention.text" => {
                out.attention.text = d.attention.text.clone();
                out.attention.mode = SoundMode::Chime;
            }
            "done.minTurnSec" => out.done.min_turn_sec = d.done.min_turn_sec,
            "done.text" => {
                out.done.text = d.done.text.clone();
                out.done.mode = SoundMode::Chime;
            }
            "tts.local.voice" => out.tts.local.voice = d.tts.local.voice.clone(),
            "tts.local.rate" => out.tts.local.rate = d.tts.local.rate,
            "tts.local.volume" => out.tts.local.volume = d.tts.local.volume,
            f if f.starts_with("tts.breezeblue.") => out.tts.breezeblue = d.tts.breezeblue.clone(),
            f if f.starts_with("tts.api.") => out.tts.api = d.tts.api.clone(),
            _ => return d,
        }
    }
    validate(&out).unwrap_or(d)
}

fn path(inner: &Inner) -> std::path::PathBuf {
    inner.paths.config().join("notify.json")
}

/// 读设置；没有或坏了用默认值。
pub(crate) fn load(inner: &Inner) -> NotifySettings {
    match fs::read(path(inner)) {
        Ok(b) => match serde_json::from_slice::<NotifySettings>(&b) {
            Ok(s) => sanitize(s),
            Err(e) => {
                log::warn!("notify.json 读不了，用默认值：{e}");
                NotifySettings::default()
            }
        },
        Err(_) => NotifySettings::default(),
    }
}

static IO: Mutex<()> = Mutex::new(());

fn save(inner: &Inner, s: &NotifySettings) -> Result<(), SoulError> {
    let _g = IO.lock().unwrap_or_else(|p| p.into_inner());
    fs::create_dir_all(inner.paths.config())?;
    let bytes = serde_json::to_vec_pretty(s).map_err(|e| SoulError::internal(e.to_string()))?;
    soul_core::fsx::atomic_write(&path(inner), &bytes).map_err(|e| SoulError::Io { detail: e.to_string() })
}

// ———————————————————————————— 提示事件 ————————————————————————————

/// 一条要播放的提示。`speak` 为 None 就放默认提示音（`notify_chime_wav(kind)`）；
/// 有文字就按 `engine` 念：`Local` 由 Kotlin 用系统 TextToSpeech 念，其余调 `notify_synthesize` 拿音频。
/// 合成失败一律退回默认提示音。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NotifyCue {
    pub kind: NotifyKind,
    /// 通知标题（最多 60 字）。
    pub title: String,
    /// 通知正文（最多 160 字）。
    pub text: String,
    pub speak: Option<String>,
    pub engine: TtsEngine,
    /// 0..=100。
    pub volume: u32,
    pub test: bool,
}

/// 冷却和「刚响过需要操作」的去重（进程内，一个进程一个引擎）。
struct Hub {
    last_emit: HashMap<NotifyKind, u64>,
    attention_at: HashMap<String, u64>,
}

static HUB: Mutex<Option<Hub>> = Mutex::new(None);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn clip(s: &str, n: usize) -> String {
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = collapsed.chars().collect();
    if chars.len() > n { chars[..n].iter().collect::<String>() + "…" } else { collapsed }
}

/// 回合停在半路时的说明（照电脑端 `STOP_TEXT`；`unconfirmed` 是手机端特有的）。
fn stop_text(reason: &str) -> &'static str {
    match reason {
        "max-steps" => "到了步数上限，停在半路了 —— 要接着做就点「继续」",
        "loop-guard" => "同一个工具反复调用没有进展，已经自动停下，等你看一眼",
        "unconfirmed" => "网络断在半路，这一轮结果不明 —— 要不要重发由你决定",
        _ => "这一轮出错停下了，去对话页看看原因",
    }
}

/// 回合结局 → 该发哪一类（None = 不发）。被人停下的（Cancelled）和进程被杀的（Interrupted）不响。
pub fn classify(outcome: TurnOutcome) -> Option<(NotifyKind, &'static str)> {
    match outcome {
        TurnOutcome::Completed => Some((NotifyKind::Done, "")),
        TurnOutcome::Cancelled | TurnOutcome::Interrupted => None,
        TurnOutcome::Failed => Some((NotifyKind::Attention, "error")),
        TurnOutcome::Unconfirmed => Some((NotifyKind::Attention, "unconfirmed")),
        TurnOutcome::StepLimit => Some((NotifyKind::Attention, "max-steps")),
        TurnOutcome::LoopFused => Some((NotifyKind::Attention, "loop-guard")),
    }
}

/// 时长说法（照电脑端 `formatDuration`）。
pub fn format_duration(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    if s < 60 {
        return format!("{s} 秒");
    }
    let m = s / 60;
    if m < 60 {
        return if !s.is_multiple_of(60) { format!("{m} 分 {} 秒", s % 60) } else { format!("{m} 分钟") };
    }
    let h = m / 60;
    if !m.is_multiple_of(60) { format!("{h} 小时 {} 分", m % 60) } else { format!("{h} 小时") }
}

/// 发一条：查总开关、这一类的开关和冷却；通过就占住冷却并拼出提示。
fn emit(s: &NotifySettings, kind: NotifyKind, session: Option<&str>, title: &str, text: &str, now: u64, test: bool) -> Option<NotifyCue> {
    let ev = match kind {
        NotifyKind::Attention => &s.attention,
        NotifyKind::Done => &s.done,
    };
    if !test {
        if !s.enabled || !ev.enabled {
            return None;
        }
        let mut g = HUB.lock().unwrap_or_else(|p| p.into_inner());
        let hub = g.get_or_insert_with(|| Hub { last_emit: HashMap::new(), attention_at: HashMap::new() });
        if kind == NotifyKind::Attention
            && let Some(sid) = session
        {
            hub.attention_at.insert(sid.to_string(), now);
            if hub.attention_at.len() > 500 {
                hub.attention_at.retain(|_, t| now.saturating_sub(*t) <= 3_600_000);
            }
        }
        let last = hub.last_emit.get(&kind).copied();
        if let Some(t) = last
            && now.saturating_sub(t) < u64::from(s.cooldown_sec) * 1000
        {
            return None;
        }
        hub.last_emit.insert(kind, now);
    }
    let speak = (ev.mode == SoundMode::Tts && !ev.text.is_empty()).then(|| ev.text.clone());
    Some(NotifyCue { kind, title: clip(title, 60), text: clip(text, 160), speak, engine: s.tts.engine, volume: s.volume, test })
}

fn attention_since(session: &str, since: u64) -> bool {
    let g = HUB.lock().unwrap_or_else(|p| p.into_inner());
    g.as_ref().and_then(|h| h.attention_at.get(session)).is_some_and(|t| *t >= since)
}

/// 回合结束时该不该响（纯函数部分，测试直接调）。
pub fn cue_for_turn(
    s: &NotifySettings,
    outcome: TurnOutcome,
    origin: TurnOrigin,
    session_id: &str,
    duration_ms: u64,
    steps: u32,
    now: u64,
) -> Option<NotifyCue> {
    let (kind, reason) = classify(outcome)?;
    if kind == NotifyKind::Done && origin == TurnOrigin::Autonomy && !s.include_autonomy {
        return None;
    }
    let min_sec = match kind {
        NotifyKind::Done => s.done.min_turn_sec,
        NotifyKind::Attention => s.attention.min_turn_sec,
    };
    if duration_ms < u64::from(min_sec) * 1000 {
        return None;
    }
    let started = now.saturating_sub(duration_ms);
    if attention_since(session_id, started) {
        return None;
    }
    match kind {
        NotifyKind::Done => {
            let steps = if steps > 0 { format!("，{steps} 步") } else { String::new() };
            emit(s, kind, Some(session_id), "任务完成", &format!("这一轮做完了（用时 {}{steps}）", format_duration(duration_ms)), now, false)
        }
        NotifyKind::Attention => emit(s, kind, Some(session_id), "需要你来处理", stop_text(reason), now, false),
    }
}

/// 需要用户操作（ask_user、审批、收件箱超时）：一律立即提示（不看回合时长），只受开关和冷却约束。
pub fn cue_for_attention(s: &NotifySettings, item: &AttentionItem, now: u64) -> Option<NotifyCue> {
    let title = if item.title.trim().is_empty() { "需要你来处理" } else { item.title.as_str() };
    emit(s, NotifyKind::Attention, item.session_id.as_deref(), title, &item.body, now, false)
}

/// 测试一条（不受总开关和冷却约束）。
pub fn cue_for_test(s: &NotifySettings, kind: NotifyKind) -> NotifyCue {
    let text = match kind {
        NotifyKind::Done => "这是一条「任务完成」的测试",
        NotifyKind::Attention => "这是一条「需要你操作」的测试",
    };
    emit(s, kind, None, "测试提示音", text, now_ms(), true).expect("测试提示一定会发")
}

// ———————————————————————————— 默认提示音 ————————————————————————————

pub const CHIME_SAMPLE_RATE: u32 = 44_100;
const CHIME_PEAK: f64 = 0.6;

struct Note {
    freq: f64,
    at: f64,
    dur: f64,
    tau: f64,
    gain: f64,
}

fn raised_cos(i: usize, n: usize) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * i as f64 / n as f64).cos()
}

/// 照 `chime.mjs` 现算：attention 上扬双音 E5→A5，done 下行琶音 G5→E5→C5。
pub fn chime_samples(kind: NotifyKind) -> Vec<f64> {
    let (total, notes): (f64, &[Note]) = match kind {
        NotifyKind::Attention => (
            0.66,
            &[Note { freq: 659.25, at: 0.00, dur: 0.22, tau: 0.11, gain: 0.8 }, Note { freq: 880.00, at: 0.17, dur: 0.49, tau: 0.18, gain: 1.0 }],
        ),
        NotifyKind::Done => (
            1.2,
            &[
                Note { freq: 783.99, at: 0.00, dur: 0.55, tau: 0.22, gain: 0.7 },
                Note { freq: 659.25, at: 0.13, dur: 0.65, tau: 0.27, gain: 0.75 },
                Note { freq: 523.25, at: 0.26, dur: 0.94, tau: 0.36, gain: 0.85 },
            ],
        ),
    };
    let sr = f64::from(CHIME_SAMPLE_RATE);
    let n = (total * sr).ceil() as usize;
    let mut out = vec![0.0f64; n];
    let att = ((0.008 * sr).round() as usize).max(1);
    let rel = ((0.02 * sr).round() as usize).max(1);
    for nt in notes {
        let start = (nt.at * sr).round() as usize;
        let len = (n - start).min((nt.dur * sr).round() as usize);
        for i in 0..len {
            let t = i as f64 / sr;
            let mut env = (-t / nt.tau).exp();
            if i < att {
                env *= raised_cos(i, att);
            }
            let left = len - 1 - i;
            if left < rel {
                env *= raised_cos(left, rel);
            }
            let w = 2.0 * std::f64::consts::PI * nt.freq * t;
            let s = w.sin() + 0.18 * (-t / (nt.tau * 0.6)).exp() * (2.0 * w).sin() + 0.05 * (-t / (nt.tau * 0.35)).exp() * (3.0 * w).sin();
            out[start + i] += nt.gain * env * s;
        }
    }
    let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    let k = if peak > 0.0 { CHIME_PEAK / peak } else { 0.0 };
    let fi = ((0.004 * sr).round() as usize).max(1);
    let fo = ((0.03 * sr).round() as usize).max(1);
    for (i, v) in out.iter_mut().enumerate() {
        let mut g = k;
        if i < fi {
            g *= raised_cos(i, fi);
        }
        let left = n - 1 - i;
        if left < fo {
            g *= raised_cos(left, fo);
        }
        *v *= g;
    }
    out
}

/// 默认提示音的 WAV 字节（16-bit 单声道 44.1kHz）。量化照 JS 的 `Math.round`（.5 向正无穷）。
pub fn chime_wav(kind: NotifyKind) -> Vec<u8> {
    let pcm: Vec<u8> = chime_samples(kind)
        .into_iter()
        .flat_map(|v| {
            let v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
            ((v * 32767.0 + 0.5).floor() as i16).to_le_bytes()
        })
        .collect();
    tts::pcm16_to_wav(&pcm, CHIME_SAMPLE_RATE)
}

// ———————————————————————————— 合成 ————————————————————————————

/// 语音接口预设（界面上的「一键模板」）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TtsApiPreset {
    pub provider: TtsApiProvider,
    pub name: String,
    pub base_url: String,
    pub model: String,
    pub voice: String,
    pub format: TtsAudioFormat,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct NotifyStatus {
    pub api_has_key: bool,
    pub breezeblue_has_key: bool,
    /// 存过密钥但解不开（换机、恢复出厂、Keystore 被清）：要提示「需要重新输入」，不是「没有密钥」。
    pub api_key_needs_reentry: bool,
    pub breezeblue_key_needs_reentry: bool,
    pub presets: Vec<TtsApiPreset>,
}

fn tts_error(e: TtsError) -> SoulError {
    let code = e.code.to_string();
    match e.code {
        "TTS_NOT_CONFIGURED" | "TTS_BAD_TEXT" => SoulError::NotConfigured { code, detail: e.message },
        "TTS_CANCELLED" => SoulError::Cancelled,
        "TTS_NETWORK" => SoulError::Network { phase: SendPhase::BeforeSend, detail: e.message },
        "TTS_TIMEOUT" => SoulError::Network { phase: SendPhase::AfterSend, detail: e.message },
        "TTS_HTTP" => SoulError::Http { status: e.status, detail: e.message },
        _ => SoulError::Internal { detail: format!("{code}：{}", e.message) },
    }
}

fn slot_for(engine: TtsEngine) -> Result<&'static str, SoulError> {
    match engine {
        TtsEngine::Api => Ok(SLOT_API),
        TtsEngine::Breezeblue => Ok(SLOT_BREEZEBLUE),
        TtsEngine::Local => Err(bad("engine", "本机语音不需要密钥")),
    }
}

fn need_text(text: &str) -> Result<String, SoulError> {
    let t = clean_text(text);
    if t.is_empty() {
        return Err(bad("text", "要合成的文字是空的"));
    }
    let n = t.chars().count();
    if n > TEXT_MAX {
        return Err(bad("text", format!("文字最多 {TEXT_MAX} 字（现在 {n} 字）")));
    }
    Ok(t)
}

/// 按当前设置拼请求并合成（在引擎运行时上跑）。
async fn synth(s: NotifySettings, key: Zeroizing<String>, text: String, cancel: tokio_util::sync::CancellationToken) -> Result<Vec<u8>, SoulError> {
    let spec = match s.tts.engine {
        TtsEngine::Local => return Err(SoulError::NotConfigured { code: "TTS_LOCAL".into(), detail: "本机语音由系统 TextToSpeech 合成，不经过这里".into() }),
        TtsEngine::Breezeblue => {
            let b = &s.tts.breezeblue;
            let voices = BreezeBlueVoices { main: b.voice_id.clone(), en: b.voice_id_en.clone(), ja: b.voice_id_ja.clone() };
            tts::build_breezeblue_request(&b.base_url, &voices, b.stability, b.similarity_boost, b.clean_markdown, &text, &key)
        }
        TtsEngine::Api => {
            let a = &s.tts.api;
            tts::build_api_request(a.provider.to_llm(), &a.base_url, &a.model, &a.voice, a.format.to_llm(), &text, &key)
        }
    }
    .map_err(tts_error)?;
    let http = tts::tts_http()?;
    tts::synthesize(&http, spec, &key, &cancel).await.map_err(tts_error)
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 当前提示音设置（没配过就是默认值）。
    pub fn notify_settings(&self) -> NotifySettings {
        load(&self.inner)
    }

    /// 整份保存。有一项不合规就报那一项（`Invalid.field` 是点分字段名，如 `tts.api.baseUrl`），一项都不改。返回规整后的设置。
    pub fn set_notify_settings(&self, settings: NotifySettings) -> Result<NotifySettings, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let clean = validate(&settings)?;
        save(&self.inner, &clean)?;
        Ok(clean)
    }

    /// 密钥有没有、预设表。
    pub fn notify_status(&self) -> NotifyStatus {
        // 解一遍看状态，明文立刻丢掉（Zeroizing 清零）：Ok(有) = 有密钥；Err = 存过但解不开
        let state = |slot| match self.inner.llm.vault.reveal_slot(slot) {
            Ok(k) => (k.is_some_and(|k| !k.is_empty()), false),
            Err(_) => (false, true),
        };
        let (api_has_key, api_key_needs_reentry) = state(SLOT_API);
        let (breezeblue_has_key, breezeblue_key_needs_reentry) = state(SLOT_BREEZEBLUE);
        NotifyStatus {
            api_has_key,
            breezeblue_has_key,
            api_key_needs_reentry,
            breezeblue_key_needs_reentry,
            presets: tts::API_PRESETS
                .iter()
                .map(|p| TtsApiPreset {
                    provider: TtsApiProvider::from_llm(p.provider),
                    name: p.name.into(),
                    base_url: p.base_url.into(),
                    model: p.model.into(),
                    voice: p.voice.into(),
                    format: TtsAudioFormat::from_llm(p.format),
                    note: p.note.into(),
                })
                .collect(),
        }
    }

    /// 存语音接口的密钥（进密钥柜，不进 notify.json）。校验同 API Key：不许空白和控制字符、最长 1024。
    pub fn set_tts_key(&self, engine: TtsEngine, key: String) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let slot = slot_for(engine)?;
        let key = Zeroizing::new(key);
        let k = key.trim();
        if k.is_empty() {
            return Err(bad("key", "密钥是空的；要清除请用 clear_tts_key"));
        }
        if k.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(bad("key", "密钥里不能有空格、换行或控制字符"));
        }
        if k.len() > 1024 {
            return Err(bad("key", "密钥太长（超过 1024 个字符）"));
        }
        self.inner.llm.vault.store(slot, &Zeroizing::new(k.to_string()))
    }

    pub fn clear_tts_key(&self, engine: TtsEngine) -> Result<(), SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        self.inner.llm.vault.remove(slot_for(engine)?)
    }

    /// 回合开始到结束的事实交进来，判断要不要响。`duration_ms` 由 Kotlin 从 `onTurnStarted` 起计时。
    pub fn notify_turn_ended(&self, outcome: TurnOutcome, origin: TurnOrigin, session_id: String, duration_ms: u64, steps: u32) -> Option<NotifyCue> {
        cue_for_turn(&load(&self.inner), outcome, origin, &session_id, duration_ms, steps, now_ms())
    }

    /// 需要用户操作（`EngineEvents.on_attention` 收到的那一条）时要不要响。
    pub fn notify_attention(&self, item: AttentionItem) -> Option<NotifyCue> {
        cue_for_attention(&load(&self.inner), &item, now_ms())
    }

    /// 设置页的「测试」：不受总开关和冷却约束。
    pub fn notify_test(&self, kind: NotifyKind) -> NotifyCue {
        cue_for_test(&load(&self.inner), kind)
    }

    /// 默认提示音（WAV 字节）。
    pub fn notify_chime_wav(&self, kind: NotifyKind) -> Vec<u8> {
        chime_wav(kind)
    }

    /// 用当前设置的在线引擎（breezeblue / api）合成一句，返回能直接播放的音频（WAV / MP3 / OGG / FLAC）。
    /// `Local` 引擎报 `NotConfigured(TTS_LOCAL)`：本机语音由 Kotlin 自己合成。设置页的「立即试听」也用它。
    pub async fn notify_synthesize(&self, text: String) -> Result<Vec<u8>, SoulError> {
        self.inner.alive()?;
        let text = need_text(&text)?;
        let s = load(&self.inner);
        let key = match s.tts.engine {
            TtsEngine::Local => Zeroizing::new(String::new()),
            e => self.inner.llm.vault.reveal_slot(slot_for(e)?)?.unwrap_or_else(|| Zeroizing::new(String::new())),
        };
        let cancel = tokio_util::sync::CancellationToken::new();
        let _guard = cancel.clone().drop_guard();
        let handle = self.inner.rt().spawn(synth(s, key, text, cancel));
        handle.await.map_err(|e| SoulError::internal(format!("后台任务异常结束：{e}")))?
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)] // 测试里逐项改一个默认值，读起来更清楚
mod tests {
    use super::*;
    use crate::types::AttentionKind;

    /// HUB 是进程级的：用到它的测试要串行，免得并行的测试互相清掉对方的冷却记录。
    static SERIAL: Mutex<()> = Mutex::new(());

    fn reset_hub() -> std::sync::MutexGuard<'static, ()> {
        let g = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
        *HUB.lock().unwrap() = None;
        g
    }

    #[test]
    fn defaults_match_desktop_and_validate() {
        let d = NotifySettings::default();
        assert_eq!((d.volume, d.cooldown_sec, d.attention.min_turn_sec, d.done.min_turn_sec), (70, 3, 3, 5));
        assert_eq!(d.tts.breezeblue.similarity_boost, 0.78);
        assert_eq!(validate(&d).unwrap(), d);
        let j = serde_json::to_value(&d).unwrap();
        assert_eq!(j["tts"]["engine"], "local");
        assert_eq!(j["tts"]["breezeblue"]["voiceIdEn"], "");
        assert_eq!(j["cooldownSec"], 3);
    }

    #[test]
    fn strict_validation_reports_field() {
        let mut s = NotifySettings::default();
        s.volume = 101;
        assert!(matches!(validate(&s), Err(SoulError::Invalid { field, .. }) if field == "volume"));
        let mut s = NotifySettings::default();
        s.done.mode = SoundMode::Tts;
        s.done.text = "  \u{0007} ".into();
        assert!(matches!(validate(&s), Err(SoulError::Invalid { field, .. }) if field == "done.text"));
        let mut s = NotifySettings::default();
        s.tts.api.base_url = "https://user:pw@x.example".into();
        assert!(matches!(validate(&s), Err(SoulError::Invalid { field, .. }) if field == "tts.api.baseUrl"));
        let mut s = NotifySettings::default();
        s.tts.breezeblue.base_url = "  ".into();
        s.tts.breezeblue.stability = 0.333;
        let v = validate(&s).unwrap();
        assert_eq!(v.tts.breezeblue.base_url, tts::BREEZEBLUE_DEFAULT_BASE_URL);
        assert_eq!(v.tts.breezeblue.stability, 0.33);
    }

    #[test]
    fn lenient_load_resets_only_bad_items() {
        let mut s = NotifySettings::default();
        s.volume = 500;
        s.tts.api.model = String::new();
        s.cooldown_sec = 9;
        let fixed = sanitize(s);
        assert_eq!(fixed.volume, 70);
        assert_eq!(fixed.tts.api.model, "tts-1");
        assert_eq!(fixed.cooldown_sec, 9, "合法的项保留");
        let partial: NotifySettings = serde_json::from_str(r#"{"volume":40,"done":{"enabled":false}}"#).unwrap();
        assert_eq!(partial.volume, 40);
        assert!(!partial.done.enabled);
        assert_eq!(partial.done.min_turn_sec, 3, "缺的字段取类型默认值");
    }

    #[test]
    fn turn_classification_and_rules() {
        let _serial = reset_hub();
        let s = NotifySettings { cooldown_sec: 0, ..Default::default() };
        let now = 10_000_000;
        // 短回合不响
        assert!(cue_for_turn(&s, TurnOutcome::Completed, TurnOrigin::User, "s1", 4_000, 2, now).is_none());
        let c = cue_for_turn(&s, TurnOutcome::Completed, TurnOrigin::User, "s1", 65_000, 7, now).unwrap();
        assert_eq!(c.kind, NotifyKind::Done);
        assert_eq!(c.text, "这一轮做完了（用时 1 分 5 秒，7 步）");
        assert!(c.speak.is_none());
        // 被人停下 / 进程被杀不响
        assert!(cue_for_turn(&s, TurnOutcome::Cancelled, TurnOrigin::User, "s1", 60_000, 1, now).is_none());
        assert!(cue_for_turn(&s, TurnOutcome::Interrupted, TurnOrigin::User, "s1", 60_000, 1, now).is_none());
        // 自主回合做完默认不响，停在半路照样响
        assert!(cue_for_turn(&s, TurnOutcome::Completed, TurnOrigin::Autonomy, "s2", 60_000, 1, now).is_none());
        let a = cue_for_turn(&s, TurnOutcome::StepLimit, TurnOrigin::Autonomy, "s2", 60_000, 1, now).unwrap();
        assert_eq!(a.kind, NotifyKind::Attention);
        assert!(a.text.contains("步数上限"));
        let inc = NotifySettings { include_autonomy: true, ..s.clone() };
        assert!(cue_for_turn(&inc, TurnOutcome::Completed, TurnOrigin::Autonomy, "s9", 60_000, 1, now).is_some());
    }

    #[test]
    fn attention_dedupes_turn_end_and_cooldown_applies() {
        let _serial = reset_hub();
        let mut s = NotifySettings::default();
        s.done.mode = SoundMode::Tts;
        let now = 50_000_000;
        let item = AttentionItem { kind: AttentionKind::AskUser, turn_id: Some("t".into()), session_id: Some("s3".into()), title: "".into(), body: "选哪个？".into() };
        let c = cue_for_attention(&s, &item, now).unwrap();
        assert_eq!(c.title, "需要你来处理");
        // 冷却 3 秒内同类不再响
        assert!(cue_for_attention(&s, &item, now + 1_000).is_none());
        assert!(cue_for_attention(&s, &item, now + 3_000).is_some());
        // 这个会话回合期间响过「需要操作」，回合结束不再补一声
        assert!(cue_for_turn(&s, TurnOutcome::Completed, TurnOrigin::User, "s3", 60_000, 3, now + 10_000).is_none());
        // 别的会话照常，且按设置念文字
        let d = cue_for_turn(&s, TurnOutcome::Completed, TurnOrigin::User, "s4", 60_000, 3, now + 10_000).unwrap();
        assert_eq!(d.speak.as_deref(), Some("任务完成了"));
        // 总开关
        let off = NotifySettings { enabled: false, ..NotifySettings::default() };
        assert!(cue_for_attention(&off, &item, now + 99_000).is_none());
        // 测试不受开关约束
        assert!(cue_for_test(&off, NotifyKind::Done).test);
    }

    #[test]
    fn duration_wording() {
        assert_eq!(format_duration(4_400), "4 秒");
        assert_eq!(format_duration(120_000), "2 分钟");
        assert_eq!(format_duration(3_660_000), "1 小时 1 分");
        assert_eq!(format_duration(7_200_000), "2 小时");
    }

    #[test]
    fn chime_is_deterministic_clean_and_distinct() {
        for kind in [NotifyKind::Attention, NotifyKind::Done] {
            let a = chime_wav(kind);
            assert_eq!(a, chime_wav(kind), "同一份代码算出同一串字节");
            assert_eq!(tts::sniff_audio(&a), tts::AudioKind::Wav);
            let s = chime_samples(kind);
            let peak = s.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            assert!((peak - CHIME_PEAK).abs() < 0.02, "峰值归一到 0.6 左右：{peak}");
            assert_eq!(s[0], 0.0);
            assert!(s.last().unwrap().abs() < 1e-9, "首尾样本都是 0");
        }
        let att = chime_samples(NotifyKind::Attention).len();
        let done = chime_samples(NotifyKind::Done).len();
        assert_eq!(att, (0.66f64 * 44_100.0).ceil() as usize);
        assert_eq!(done, (1.2f64 * 44_100.0).ceil() as usize);
    }

    #[test]
    fn key_slot_rules() {
        assert_eq!(slot_for(TtsEngine::Api).unwrap(), "tts:api");
        assert!(slot_for(TtsEngine::Local).is_err());
        assert!(need_text("   ").is_err());
        assert!(need_text(&"字".repeat(501)).is_err());
        assert_eq!(need_text(" 你好\r\n ").unwrap(), "你好");
    }
}
