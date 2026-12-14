//! 在线语音合成（对应电脑端 `src/notify/tts-api.mjs`、`tts-breezeblue.mjs`）。
//!
//! - 两类引擎：
//!   - `breezeblue`（ElevenLabs 兼容：`POST {base}/text-to-speech/{voiceId}`）；
//!   - `api`（五种协议模板：openai、fish、cosyvoice、gptsovits、doubao），请求的拼法逐条照电脑端。
//! - 电脑端的 `edge` 引擎走 WebSocket 接非官方接口，手机端先不做；`local` 由 Android 的 TextToSpeech 实现，不经过这里。
//! - 返回的是服务端给的原始音频（WAV / MP3 / OGG / FLAC），由 Android 的播放器解码；
//!   cosyvoice、gptsovits 可能回裸 PCM16，这里补一个 WAV 头。豆包回 JSON 时取 `data` 的 Base64。
//!   电脑端要统一转成 PCM WAV 是因为 Windows 的播放器挑格式，手机端不需要。
//! - 密钥只进请求头；任何报错文字都先脱敏（去掉密钥本身，再过 [`safe_error_text`]）。
//! - 不跟随重定向（hyper 本来就不跟）：跨站跳转时带不带 Authorization 各家不一，宁可报错让用户填最终地址。

use std::time::Duration;

use bytes::Bytes;
use http::Method;
use http::header::{HeaderName, HeaderValue};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::error::{LlmError, safe_error_text};
use crate::http::{Http, Resolver, Timeouts, TooLarge};
use crate::weburl::{Host, WebUrl};

/// 一次合成最多收多少字节（同电脑端 16MB）。
pub const MAX_AUDIO_BYTES: usize = 16 * 1024 * 1024;
/// 合成文字最多多少字（按码点，同电脑端 `TEXT_MAX`）。
pub const TEXT_MAX: usize = 500;
/// BreezeBlue 默认地址。
pub const BREEZEBLUE_DEFAULT_BASE_URL: &str = "https://api.breeze.blue/v1";

/// `api` 引擎的协议模板。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiProvider {
    OpenAi,
    Fish,
    CosyVoice,
    GptSovits,
    Doubao,
}

impl ApiProvider {
    pub const ALL: [ApiProvider; 5] = [ApiProvider::OpenAi, ApiProvider::Fish, ApiProvider::CosyVoice, ApiProvider::GptSovits, ApiProvider::Doubao];

    pub fn id(self) -> &'static str {
        match self {
            ApiProvider::OpenAi => "openai",
            ApiProvider::Fish => "fish",
            ApiProvider::CosyVoice => "cosyvoice",
            ApiProvider::GptSovits => "gptsovits",
            ApiProvider::Doubao => "doubao",
        }
    }

    /// 认不出的一律当 openai（同电脑端 `buildApiRequest`）。
    pub fn parse(s: &str) -> ApiProvider {
        let l = s.trim().to_ascii_lowercase();
        ApiProvider::ALL.into_iter().find(|p| p.id() == l).unwrap_or(ApiProvider::OpenAi)
    }
}

/// 预设（同电脑端 `API_PROVIDER_PRESETS`），界面上「一键模板」用。
#[derive(Debug, Clone, Copy)]
pub struct ApiPreset {
    pub provider: ApiProvider,
    pub name: &'static str,
    pub base_url: &'static str,
    pub model: &'static str,
    pub voice: &'static str,
    pub format: AudioFormat,
    pub note: &'static str,
}

pub const API_PRESETS: [ApiPreset; 5] = [
    ApiPreset {
        provider: ApiProvider::OpenAi,
        name: "OpenAI 兼容",
        base_url: "https://api.openai.com/v1",
        model: "tts-1",
        voice: "alloy",
        format: AudioFormat::Auto,
        note: "标准 /v1/audio/speech，支持 WAV 与 MP3",
    },
    ApiPreset {
        provider: ApiProvider::Fish,
        name: "Fish Audio",
        base_url: "https://api.fish.audio/v1/tts",
        model: "s1",
        voice: "default",
        format: AudioFormat::Mp3,
        note: "音色栏填模型 reference_id，支持 MP3 / WAV",
    },
    ApiPreset {
        provider: ApiProvider::CosyVoice,
        name: "CosyVoice 自建",
        base_url: "http://192.168.1.2:50000",
        model: "cosyvoice-sft",
        voice: "中文女",
        format: AudioFormat::Wav,
        note: "走 /inference_sft，兼容裸 PCM16 / WAV；手机上填局域网里那台电脑的地址",
    },
    ApiPreset {
        provider: ApiProvider::GptSovits,
        name: "GPT-SoVITS v2",
        base_url: "http://192.168.1.2:9880",
        model: "gpt-sovits-v2",
        voice: "default",
        format: AudioFormat::Wav,
        note: "走 /tts 接口，音色栏可填参考音频路径；手机上填局域网里那台电脑的地址",
    },
    ApiPreset {
        provider: ApiProvider::Doubao,
        name: "火山豆包",
        base_url: "https://openspeech.bytedance.com/api/v1/tts",
        model: "volcano_tts",
        voice: "zh_female_cancan_mars_bigtts",
        format: AudioFormat::Mp3,
        note: "密钥写成「appid:token」；也支持返回音频流的兼容网关",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    Wav,
    Mp3,
    Auto,
}

impl AudioFormat {
    pub fn id(self) -> &'static str {
        match self {
            AudioFormat::Wav => "wav",
            AudioFormat::Mp3 => "mp3",
            AudioFormat::Auto => "auto",
        }
    }

    /// 认不出的当 wav（同电脑端）。
    pub fn parse(s: &str) -> AudioFormat {
        match s.trim().to_ascii_lowercase().as_str() {
            "mp3" => AudioFormat::Mp3,
            "auto" => AudioFormat::Auto,
            _ => AudioFormat::Wav,
        }
    }
}

/// 合成失败。`code` 与电脑端一致（TTS_NOT_CONFIGURED / TTS_HTTP / TTS_NETWORK / TTS_TIMEOUT / TTS_TOO_LARGE / TTS_BAD_AUDIO / TTS_CANCELLED / TTS_BAD_TEXT）。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct TtsError {
    pub code: &'static str,
    pub message: String,
    /// `TTS_HTTP` 时是 HTTP 状态码（豆包错误 JSON 时是 200），其余为 0。
    pub status: u16,
}

impl TtsError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), status: 0 }
    }

    fn http(status: u16, message: impl Into<String>) -> Self {
        Self { code: "TTS_HTTP", message: message.into(), status }
    }
}

/// 拼好的请求。`headers` 里可能有密钥，不要打印。
pub struct RequestSpec {
    pub url: String,
    pub method: Method,
    pub headers: Vec<(HeaderName, HeaderValue)>,
    pub body: Bytes,
    /// 服务端可能回裸 PCM16（没有任何文件头）。
    pub allow_raw_pcm: bool,
    pub raw_pcm_rate: u32,
}

impl std::fmt::Debug for RequestSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RequestSpec").field("url", &self.url).field("method", &self.method).field("headers", &"[已隐藏]").finish()
    }
}

/// 校验并拆开用户填的接口地址：只认 http / https，不许带账号密码、查询串和片段。
/// 返回（origin，去掉尾斜杠的 path）。
fn split_base(base: &str) -> Result<(String, String), TtsError> {
    let s = base.trim();
    if s.is_empty() {
        return Err(TtsError::new("TTS_NOT_CONFIGURED", "还没填语音接口地址"));
    }
    let u = WebUrl::parse(s).map_err(|e| TtsError::new("TTS_NOT_CONFIGURED", format!("语音接口地址不对：{e}")))?;
    if u.has_userinfo {
        return Err(TtsError::new("TTS_NOT_CONFIGURED", "语音接口地址里不要带账号密码；密钥请填在「密钥」一栏"));
    }
    if u.has_query || u.has_fragment {
        return Err(TtsError::new("TTS_NOT_CONFIGURED", "语音接口地址里不要带 ? 或 # 后面的部分"));
    }
    let path = u.path.trim_end_matches('/').to_string();
    Ok((u.origin(), path))
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    // 按字节比：路径里有中文时，按 str 切片可能切在字符中间而 panic
    s.len() >= suffix.len() && s.as_bytes()[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// 百分号编码（application/x-www-form-urlencoded 与查询串共用：空格编成 %20，字母数字和 `-._~` 原样）。
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 带密钥的请求头：标成 sensitive，HTTP/2 不进头部压缩表（同 client.rs、probe.rs 的做法）。
fn secret_hv(s: &str) -> Result<HeaderValue, TtsError> {
    let mut v = hv(s)?;
    v.set_sensitive(true);
    Ok(v)
}

fn hv(s: &str) -> Result<HeaderValue, TtsError> {
    HeaderValue::from_str(s).map_err(|_| TtsError::new("TTS_NOT_CONFIGURED", "密钥或参数里有不能放进请求头的字符"))
}

fn json_body(v: serde_json::Value) -> Bytes {
    Bytes::from(serde_json::to_vec(&v).expect("JSON 一定能序列化"))
}

/// 16 字节随机数的十六进制（豆包的 reqid）。
fn random_id() -> String {
    let mut buf = [0u8; 16];
    let _ = crate::crypto_provider().secure_random.fill(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// `api` 引擎：按协议模板拼请求（照电脑端 `buildApiRequest`）。
pub fn build_api_request(
    provider: ApiProvider,
    base_url: &str,
    model: &str,
    voice: &str,
    format: AudioFormat,
    text: &str,
    key: &str,
) -> Result<RequestSpec, TtsError> {
    let (origin, mut path) = split_base(base_url)?;
    let bearer = |k: &str| -> Result<Vec<(HeaderName, HeaderValue)>, TtsError> {
        if k.is_empty() { Ok(vec![]) } else { Ok(vec![(http::header::AUTHORIZATION, secret_hv(&Zeroizing::new(format!("Bearer {k}")))?)]) }
    };
    let ct_json = (http::header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    match provider {
        ApiProvider::Fish => {
            if !ends_with_ci(&path, "/tts") {
                path = if ends_with_ci(&path, "/v1") { format!("{path}/tts") } else { format!("{path}/v1/tts") };
            }
            let fmt = if format == AudioFormat::Wav { "wav" } else { "mp3" };
            let mut payload = serde_json::json!({ "text": text, "format": fmt });
            if !voice.is_empty() && voice != "default" {
                payload["reference_id"] = serde_json::json!(voice);
            }
            let mut headers = vec![ct_json, (http::header::ACCEPT, HeaderValue::from_static("audio/mpeg, audio/wav, audio/*;q=0.9, */*;q=0.1"))];
            if !model.is_empty() {
                headers.push((HeaderName::from_static("model"), hv(model)?));
            }
            headers.extend(bearer(key)?);
            Ok(RequestSpec { url: format!("{origin}{path}"), method: Method::POST, headers, body: json_body(payload), allow_raw_pcm: false, raw_pcm_rate: 0 })
        }
        ApiProvider::CosyVoice => {
            let p = path.to_ascii_lowercase();
            if !(p.ends_with("/inference_sft") || p.ends_with("/inference_instruct") || p.ends_with("/inference_zero_shot")) {
                path.push_str("/inference_sft");
            }
            let spk = if voice.is_empty() { "中文女" } else { voice };
            let form = format!("tts_text={}&spk_id={}", percent_encode(text), percent_encode(spk));
            let mut headers = vec![
                (http::header::CONTENT_TYPE, HeaderValue::from_static("application/x-www-form-urlencoded")),
                (http::header::ACCEPT, HeaderValue::from_static("audio/wav, audio/*, application/octet-stream")),
            ];
            headers.extend(bearer(key)?);
            Ok(RequestSpec { url: format!("{origin}{path}"), method: Method::POST, headers, body: Bytes::from(form), allow_raw_pcm: true, raw_pcm_rate: 22050 })
        }
        ApiProvider::GptSovits => {
            if !ends_with_ci(&path, "/tts") {
                path.push_str("/tts");
            }
            let mut q = format!("text={}&text_lang=zh", percent_encode(text));
            if !voice.is_empty() && voice != "default" {
                q.push_str(&format!("&ref_audio_path={}", percent_encode(voice)));
            }
            q.push_str(&format!("&prompt_lang=zh&media_type={}", if format == AudioFormat::Mp3 { "mp3" } else { "wav" }));
            let mut headers = vec![(http::header::ACCEPT, HeaderValue::from_static("audio/wav, audio/mpeg, audio/*;q=0.9"))];
            headers.extend(bearer(key)?);
            Ok(RequestSpec { url: format!("{origin}{path}?{q}"), method: Method::GET, headers, body: Bytes::new(), allow_raw_pcm: true, raw_pcm_rate: 32000 })
        }
        ApiProvider::Doubao => {
            if !(ends_with_ci(&path, "/tts") || ends_with_ci(&path, "/audio/speech")) {
                path.push_str("/api/v1/tts");
            }
            let fmt = if format == AudioFormat::Wav { "wav" } else { "mp3" };
            if ends_with_ci(&path, "/audio/speech") {
                // 兼容网关：OpenAI 风格请求体
                let mut headers = vec![ct_json, (http::header::ACCEPT, HeaderValue::from_static("audio/wav, audio/mpeg, audio/*;q=0.9"))];
                headers.extend(bearer(key)?);
                let m = if model.is_empty() { "volcano_tts" } else { model };
                let body = json_body(serde_json::json!({ "model": m, "input": text, "voice": voice, "response_format": fmt }));
                return Ok(RequestSpec { url: format!("{origin}{path}"), method: Method::POST, headers, body, allow_raw_pcm: false, raw_pcm_rate: 0 });
            }
            // 官方接口：key 写成「appid:token」，否则 appid 取模型栏
            let (appid, token) = match key.find(':') {
                Some(i) if i > 0 => (key[..i].to_string(), Zeroizing::new(key[i + 1..].to_string())),
                _ => (if model.is_empty() { "volcano_tts".to_string() } else { model.to_string() }, Zeroizing::new(key.to_string())),
            };
            let mut headers = vec![ct_json, (http::header::ACCEPT, HeaderValue::from_static("application/json, audio/*;q=0.9"))];
            if !token.is_empty() {
                headers.push((http::header::AUTHORIZATION, secret_hv(&Zeroizing::new(format!("Bearer;{}", token.as_str())))?));
            }
            let voice_type = if voice.is_empty() { "zh_female_cancan_mars_bigtts" } else { voice };
            let body = json_body(serde_json::json!({
                "app": { "appid": appid, "token": if token.is_empty() { "fake_token" } else { token.as_str() }, "cluster": "volcano_tts" },
                "user": { "uid": "agentsoul-user" },
                "audio": { "voice_type": voice_type, "encoding": fmt, "speed_ratio": 1.0 },
                "request": { "reqid": random_id(), "text": text, "operation": "query" },
            }));
            Ok(RequestSpec { url: format!("{origin}{path}"), method: Method::POST, headers, body, allow_raw_pcm: false, raw_pcm_rate: 0 })
        }
        ApiProvider::OpenAi => {
            if ends_with_ci(&path, "/audio/speech") {
                // 已经是完整端点
            } else if ends_with_ci(&path, "/v1") {
                path.push_str("/audio/speech");
            } else {
                path.push_str("/v1/audio/speech");
            }
            let fmt = if format == AudioFormat::Wav { "wav" } else { "mp3" };
            let mut headers = vec![ct_json, (http::header::ACCEPT, HeaderValue::from_static("audio/wav, audio/mpeg, audio/*;q=0.9, */*;q=0.1"))];
            headers.extend(bearer(key)?);
            let body = json_body(serde_json::json!({ "model": model, "input": text, "voice": voice, "response_format": fmt }));
            Ok(RequestSpec { url: format!("{origin}{path}"), method: Method::POST, headers, body, allow_raw_pcm: false, raw_pcm_rate: 0 })
        }
    }
}

/// BreezeBlue 的三个音色。
#[derive(Debug, Clone, Default)]
pub struct BreezeBlueVoices {
    pub main: String,
    pub en: String,
    pub ja: String,
}

/// 按文字挑音色（照电脑端 `selectBreezeBlueVoice`）：假名 ≥2 个走日文；纯英文或英文占绝大多数走英文；其余走主音色。
pub fn select_breezeblue_voice<'a>(text: &str, v: &'a BreezeBlueVoices) -> Option<(&'a str, &'static str)> {
    let main = v.main.trim();
    let en = v.en.trim();
    let ja = v.ja.trim();
    let kana = text.chars().filter(|c| ('\u{3040}'..='\u{30ff}').contains(c)).count();
    if !ja.is_empty() && kana >= 2 {
        return Some((ja, "ja"));
    }
    let han = text.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count();
    let latin = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    if !en.is_empty() && ((latin >= 4 && han == 0) || (latin > han * 3 && latin >= 8)) {
        return Some((en, "en"));
    }
    if !main.is_empty() {
        return Some((main, "zh"));
    }
    // 主音色没填：有哪个用哪个
    if !en.is_empty() {
        return Some((en, "en"));
    }
    if !ja.is_empty() {
        return Some((ja, "ja"));
    }
    None
}

/// 朗读前清洗：去代码块、Markdown 符号和网址，保留人话（照电脑端 `cleanTextForSpeech` 的意思，规则从简）。
pub fn clean_for_speech(text: &str) -> String {
    use std::sync::LazyLock;

    use regex::Regex;
    static RULES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
        [
            (r"(?s)```.*?(```|$)", " "),
            (r"`([^`]*)`", "$1"),
            (r"!\[([^\]]*)\]\([^)]*\)", "$1"),
            (r"\[([^\]]*)\]\([^)]*\)", "$1"),
            (r"https?://\S+", " "),
            (r"(?m)^\s{0,3}#{1,6}\s*", ""),
            (r"(?m)^\s{0,3}>\s?", ""),
            (r"(?m)^\s*[-*+]\s+", ""),
            (r"(\*\*|__|~~)", ""),
            (r"[*_]", ""),
            (r"\s+", " "),
        ]
        .into_iter()
        .map(|(re, rep)| (Regex::new(re).expect("清洗规则是合法正则"), rep))
        .collect()
    });
    let mut s = text.to_string();
    for (re, rep) in RULES.iter() {
        s = re.replace_all(&s, *rep).into_owned();
    }
    s.trim().to_string()
}

/// BreezeBlue：`POST {base}/text-to-speech/{voiceId}`，请求体 `{ text, voice_settings }`；`xi-api-key` 和 Bearer 两个头都带。
pub fn build_breezeblue_request(
    base_url: &str,
    voices: &BreezeBlueVoices,
    stability: f32,
    similarity_boost: f32,
    clean_markdown: bool,
    text: &str,
    key: &str,
) -> Result<RequestSpec, TtsError> {
    let base = if base_url.trim().is_empty() { BREEZEBLUE_DEFAULT_BASE_URL } else { base_url };
    let (origin, path) = split_base(base)?;
    let spoken = if clean_markdown { clean_for_speech(text) } else { text.trim().to_string() };
    if spoken.is_empty() {
        return Err(TtsError::new("TTS_BAD_TEXT", "清洗后没有可朗读的文字"));
    }
    let (voice_id, _lang) =
        select_breezeblue_voice(&spoken, voices).ok_or_else(|| TtsError::new("TTS_NOT_CONFIGURED", "还没填 BreezeBlue 的音色 ID"))?;
    if key.is_empty() {
        return Err(TtsError::new("TTS_NOT_CONFIGURED", "还没填 BreezeBlue 的密钥"));
    }
    let clamp01 = |x: f32| if x.is_finite() { x.clamp(0.0, 1.0) } else { 0.5 };
    let headers = vec![
        (http::header::CONTENT_TYPE, HeaderValue::from_static("application/json")),
        (http::header::ACCEPT, HeaderValue::from_static("audio/mpeg, audio/*;q=0.9")),
        (HeaderName::from_static("xi-api-key"), secret_hv(key)?),
        (http::header::AUTHORIZATION, secret_hv(&Zeroizing::new(format!("Bearer {key}")))?),
    ];
    let body = json_body(serde_json::json!({
        "text": spoken,
        "voice_settings": { "stability": clamp01(stability), "similarity_boost": clamp01(similarity_boost) },
    }));
    Ok(RequestSpec {
        url: format!("{origin}{path}/text-to-speech/{}", percent_encode(voice_id)),
        method: Method::POST,
        headers,
        body,
        allow_raw_pcm: false,
        raw_pcm_rate: 0,
    })
}

/// 认得出的音频格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioKind {
    Wav,
    Mp3,
    Ogg,
    Flac,
    Unknown,
}

/// 看文件头认格式。
pub fn sniff_audio(b: &[u8]) -> AudioKind {
    if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE" {
        AudioKind::Wav
    } else if b.len() >= 4 && &b[0..4] == b"OggS" {
        AudioKind::Ogg
    } else if b.len() >= 4 && &b[0..4] == b"fLaC" {
        AudioKind::Flac
    } else if (b.len() >= 3 && &b[0..3] == b"ID3") || (b.len() >= 2 && b[0] == 0xFF && (b[1] & 0xE0) == 0xE0) {
        AudioKind::Mp3
    } else {
        AudioKind::Unknown
    }
}

/// 裸 PCM16（单声道小端）包成 WAV。
pub fn pcm16_to_wav(pcm: &[u8], sample_rate: u32) -> Vec<u8> {
    let data_len = (pcm.len() & !1) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // 单声道
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(&pcm[..data_len as usize]);
    out
}

/// 标准 Base64 解码（豆包回包用；不引新依赖）。忽略空白，非法字符返回 None。
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// 去掉密钥再脱敏。
pub fn redact(text: &str, key: &str) -> String {
    let mut s = text.to_string();
    if key.len() >= 4 {
        s = s.replace(key, "***");
        if let Some(i) = key.find(':') {
            let tok = &key[i + 1..];
            if tok.len() >= 4 {
                s = s.replace(tok, "***");
            }
        }
    }
    safe_error_text(&s)
}

fn status_hint(code: u16) -> &'static str {
    match code {
        400 => "（请求不被接受：模型名、音色或参数不对）",
        401 => "（密钥不对或没填）",
        403 => "（密钥没有这个权限）",
        404 => "（地址或模型名不对）",
        413 => "（文字太长）",
        415 => "（对方不接受这个请求格式）",
        429 => "（请求太频繁或额度用完了）",
        c if c >= 500 => "（对方服务出错）",
        _ => "",
    }
}

fn error_detail(body: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(body).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    if let Ok(j) = serde_json::from_str::<serde_json::Value>(text) {
        let pick = j["error"]["message"]
            .as_str()
            .or_else(|| j["error"]["code"].as_str())
            .or_else(|| j["error"].as_str())
            .or_else(|| j["message"].as_str())
            .or_else(|| j["detail"].as_str())
            .or_else(|| j["msg"].as_str());
        if let Some(m) = pick {
            return m.chars().take(200).collect();
        }
    }
    text.chars().take(200).collect()
}

/// 合成用的 HTTP 客户端：等响应头 20 秒（同电脑端 `timeoutMs`），连接 10 秒。
pub fn tts_http() -> Result<Http, LlmError> {
    let tls = crate::tls_client_config()?;
    Ok(Http::new(
        tls,
        Resolver::new(std::sync::Arc::new(crate::http::SystemLookup), Some(tts_guard)),
        Timeouts { connect: Duration::from_secs(10), headers: Duration::from_secs(20), idle: Duration::from_secs(20) },
    ))
}

/// 地址过滤：自建引擎常在局域网，所以私有地址放行；只拦云元数据和未指定地址。
pub fn tts_guard(ip: std::net::IpAddr) -> Option<&'static str> {
    match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            if o[0] == 169 && o[1] == 254 {
                Some("链路本地地址（云元数据）")
            } else if v4.is_unspecified() || v4.is_broadcast() {
                Some("未指定或广播地址")
            } else {
                None
            }
        }
        std::net::IpAddr::V6(v6) => {
            if v6.is_unspecified() || (v6.segments()[0] & 0xffc0) == 0xfe80 {
                Some("未指定或链路本地地址")
            } else if let Some(v4) = v6.to_ipv4_mapped() {
                tts_guard(std::net::IpAddr::V4(v4))
            } else {
                None
            }
        }
    }
}

/// 地址里的主机名（报错时用，不含路径和密钥）。
fn host_of(url: &str) -> String {
    WebUrl::parse(url)
        .map(|u| match u.host {
            Host::Domain(d) => d,
            Host::V4(a) => a.to_string(),
            Host::V6(a) => format!("[{a}]"),
        })
        .unwrap_or_default()
}

/// 发请求、收音频。成功时返回能直接交给播放器的字节（WAV / MP3 / OGG / FLAC）。
pub async fn synthesize(http: &Http, spec: RequestSpec, key: &Zeroizing<String>, cancel: &CancellationToken) -> Result<Vec<u8>, TtsError> {
    let host = host_of(&spec.url);
    let allow_raw = spec.allow_raw_pcm;
    let raw_rate = if spec.raw_pcm_rate > 0 { spec.raw_pcm_rate } else { 22050 };
    let sent = http.send(spec.method, &spec.url, spec.headers, spec.body, cancel).await.map_err(|e| net_error(e, &host, key))?;
    if !sent.ok() {
        let status = sent.status;
        let body = match sent.read_limited(4096, cancel).await {
            Ok(Ok(b)) => b,
            _ => Vec::new(),
        };
        let detail = redact(&error_detail(&body), key);
        return Err(TtsError::http(
            status,
            format!("语音接口返回 HTTP {status}{}{}", status_hint(status), if detail.is_empty() { String::new() } else { format!("：{detail}") }),
        ));
    }
    let is_json = sent
        .headers
        .get(http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("application/json"));
    let body = match sent.read_limited(MAX_AUDIO_BYTES, cancel).await {
        Ok(Ok(b)) => b,
        Ok(Err(TooLarge)) => {
            return Err(TtsError::new("TTS_TOO_LARGE", format!("语音接口返回的音频太大（超过 {} MB）", MAX_AUDIO_BYTES / 1024 / 1024)));
        }
        Err(e) => return Err(net_error(e, &host, key)),
    };
    let mut audio = body;
    if is_json || audio.first() == Some(&b'{') {
        let parsed: Option<serde_json::Value> = serde_json::from_slice(&audio).ok();
        if let Some(j) = parsed {
            match j["data"].as_str() {
                Some(d) if d.len() > 32 => {
                    audio = base64_decode(d).ok_or_else(|| TtsError::new("TTS_BAD_AUDIO", "语音接口回的 Base64 音频解不开"))?;
                }
                _ => {
                    let detail = redact(&error_detail(&audio), key);
                    return Err(TtsError::http(200, format!("语音接口返回了错误 JSON{}", if detail.is_empty() { String::new() } else { format!("：{detail}") })));
                }
            }
        }
    }
    finish_audio(audio, allow_raw, raw_rate)
}

/// 收到的字节 → 播放器能放的音频。
pub fn finish_audio(audio: Vec<u8>, allow_raw_pcm: bool, raw_rate: u32) -> Result<Vec<u8>, TtsError> {
    if audio.is_empty() {
        return Err(TtsError::new("TTS_BAD_AUDIO", "语音接口回了空内容"));
    }
    match sniff_audio(&audio) {
        AudioKind::Unknown if allow_raw_pcm => Ok(pcm16_to_wav(&audio, raw_rate)),
        AudioKind::Unknown => Err(TtsError::new("TTS_BAD_AUDIO", "语音接口回的不是认得的音频（WAV / MP3 / OGG / FLAC）")),
        _ => Ok(audio),
    }
}

fn net_error(e: LlmError, host: &str, key: &str) -> TtsError {
    match e {
        LlmError::Cancelled => TtsError::new("TTS_CANCELLED", "已取消"),
        LlmError::Network { detail, .. } if detail.contains("超时") => TtsError::new("TTS_TIMEOUT", format!("语音接口超时（{host}）：{}", redact(&detail, key))),
        other => TtsError::new("TTS_NETWORK", format!("连不上语音接口（{host}）：{}", redact(&other.to_string(), key))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAKE: &str = "sk-test-FAKE-EXAMPLE-0000";

    fn header<'a>(spec: &'a RequestSpec, name: &str) -> Option<&'a str> {
        spec.headers.iter().find(|(k, _)| k.as_str().eq_ignore_ascii_case(name)).and_then(|(_, v)| v.to_str().ok())
    }

    #[test]
    fn openai_url_rules_match_desktop() {
        let mk = |base| build_api_request(ApiProvider::OpenAi, base, "tts-1", "alloy", AudioFormat::Wav, "你好", FAKE).unwrap().url;
        assert_eq!(mk("https://api.example.com"), "https://api.example.com/v1/audio/speech");
        assert_eq!(mk("https://api.example.com/v1/"), "https://api.example.com/v1/audio/speech");
        assert_eq!(mk("https://api.example.com/v1/audio/speech"), "https://api.example.com/v1/audio/speech");
        let spec = build_api_request(ApiProvider::OpenAi, "https://api.example.com/v1", "tts-1", "alloy", AudioFormat::Auto, "你好", FAKE).unwrap();
        let body: serde_json::Value = serde_json::from_slice(&spec.body).unwrap();
        assert_eq!(body["response_format"], "mp3", "auto 向服务端要 mp3（同电脑端）");
        assert_eq!(body["input"], "你好");
        assert_eq!(header(&spec, "authorization"), Some(format!("Bearer {FAKE}").as_str()));
        assert!(!format!("{spec:?}").contains(FAKE), "Debug 输出不能带密钥");
        assert!(spec.headers.iter().filter(|(k, _)| k == http::header::AUTHORIZATION).all(|(_, v)| v.is_sensitive()), "鉴权头要标 sensitive");
    }

    #[test]
    fn fish_cosy_sovits_doubao_templates() {
        let fish = build_api_request(ApiProvider::Fish, "https://api.fish.audio", "s1", "ref1", AudioFormat::Auto, "hi", "").unwrap();
        assert_eq!(fish.url, "https://api.fish.audio/v1/tts");
        let fb: serde_json::Value = serde_json::from_slice(&fish.body).unwrap();
        assert_eq!(fb["reference_id"], "ref1");
        assert_eq!(fb["format"], "mp3");
        assert_eq!(header(&fish, "model"), Some("s1"));
        assert!(header(&fish, "authorization").is_none(), "没 key 就不带鉴权头");

        let cosy = build_api_request(ApiProvider::CosyVoice, "http://192.168.1.2:50000", "", "中文女", AudioFormat::Wav, "你 好&", "").unwrap();
        assert_eq!(cosy.url, "http://192.168.1.2:50000/inference_sft");
        assert_eq!(std::str::from_utf8(&cosy.body).unwrap(), "tts_text=%E4%BD%A0%20%E5%A5%BD%26&spk_id=%E4%B8%AD%E6%96%87%E5%A5%B3");
        assert!(cosy.allow_raw_pcm && cosy.raw_pcm_rate == 22050);

        let sov = build_api_request(ApiProvider::GptSovits, "http://10.0.0.5:9880/", "", "default", AudioFormat::Mp3, "a b", "").unwrap();
        assert_eq!(sov.method, Method::GET);
        assert_eq!(sov.url, "http://10.0.0.5:9880/tts?text=a%20b&text_lang=zh&prompt_lang=zh&media_type=mp3");

        let dou = build_api_request(ApiProvider::Doubao, "https://openspeech.bytedance.com", "", "", AudioFormat::Mp3, "你好", "app1:tok-FAKE-EXAMPLE").unwrap();
        assert_eq!(dou.url, "https://openspeech.bytedance.com/api/v1/tts");
        assert_eq!(header(&dou, "authorization"), Some("Bearer;tok-FAKE-EXAMPLE"));
        let db: serde_json::Value = serde_json::from_slice(&dou.body).unwrap();
        assert_eq!(db["app"]["appid"], "app1");
        assert_eq!(db["request"]["reqid"].as_str().unwrap().len(), 32);

        let gw = build_api_request(ApiProvider::Doubao, "https://gw.example.com/v1/audio/speech", "", "v", AudioFormat::Wav, "x", FAKE).unwrap();
        let gb: serde_json::Value = serde_json::from_slice(&gw.body).unwrap();
        assert_eq!(gb["model"], "volcano_tts");
        assert_eq!(gb["response_format"], "wav");
    }

    #[test]
    fn ends_with_ci_is_safe_on_multibyte_paths() {
        assert!(!ends_with_ci("/语音/接口", "/v1"));
        assert!(!ends_with_ci("/接口", "/tts"));
        assert!(ends_with_ci("/中文/TTS", "/tts"));
    }

    #[test]
    fn base_url_problems_are_rejected() {
        for bad in ["", "ftp://x.example", "https://u:p@x.example", "https://x.example/v1?k=1", "not a url"] {
            let e = build_api_request(ApiProvider::OpenAi, bad, "m", "v", AudioFormat::Wav, "x", FAKE).unwrap_err();
            assert_eq!(e.code, "TTS_NOT_CONFIGURED", "{bad}");
            assert!(!e.message.contains(FAKE));
        }
    }

    #[test]
    fn breezeblue_voice_selection_and_request() {
        let v = BreezeBlueVoices { main: "zhVoice".into(), en: "enVoice".into(), ja: "jaVoice".into() };
        assert_eq!(select_breezeblue_voice("こんにちは", &v).unwrap().0, "jaVoice");
        assert_eq!(select_breezeblue_voice("hello there", &v).unwrap().0, "enVoice");
        assert_eq!(select_breezeblue_voice("任务完成了 ok", &v).unwrap().0, "zhVoice");
        let only_en = BreezeBlueVoices { en: "enVoice".into(), ..Default::default() };
        assert_eq!(select_breezeblue_voice("中文", &only_en).unwrap().0, "enVoice");
        assert!(select_breezeblue_voice("中文", &BreezeBlueVoices::default()).is_none());

        let spec = build_breezeblue_request("", &v, 0.5, 2.0, true, "**做完了** 见 https://x.example/a", FAKE).unwrap();
        assert_eq!(spec.url, "https://api.breeze.blue/v1/text-to-speech/zhVoice");
        assert_eq!(header(&spec, "xi-api-key"), Some(FAKE));
        assert!(spec.headers.iter().filter(|(k, _)| k.as_str() == "xi-api-key" || k == http::header::AUTHORIZATION).all(|(_, v)| v.is_sensitive()));
        let b: serde_json::Value = serde_json::from_slice(&spec.body).unwrap();
        assert_eq!(b["text"], "做完了 见");
        assert_eq!(b["voice_settings"]["similarity_boost"], 1.0, "超范围收进 0..1");
        let e = build_breezeblue_request("", &v, 0.5, 0.5, true, "hi", "").unwrap_err();
        assert_eq!(e.code, "TTS_NOT_CONFIGURED");
    }

    #[test]
    fn clean_for_speech_drops_code_links_and_marks() {
        let s = clean_for_speech("# 标题\n> 引用\n- 列表项\n```rust\nfn x(){}\n```\n[链接](https://a.example) `代码` **粗**");
        assert_eq!(s, "标题 引用 列表项 链接 代码 粗");
    }

    #[test]
    fn audio_sniff_and_pcm_wrap() {
        assert_eq!(sniff_audio(b"RIFF\0\0\0\0WAVEfmt "), AudioKind::Wav);
        assert_eq!(sniff_audio(b"ID3\x04"), AudioKind::Mp3);
        assert_eq!(sniff_audio(&[0xFF, 0xFB, 0x90, 0x00]), AudioKind::Mp3);
        assert_eq!(sniff_audio(b"OggS"), AudioKind::Ogg);
        assert_eq!(sniff_audio(b"fLaC"), AudioKind::Flac);
        assert_eq!(sniff_audio(b"\x01\x02\x03\x04"), AudioKind::Unknown);
        let wav = finish_audio(vec![1, 0, 2, 0, 3], true, 32000).unwrap();
        assert_eq!(sniff_audio(&wav), AudioKind::Wav);
        assert_eq!(wav.len(), 44 + 4, "奇数字节去掉最后半个样本");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 32000);
        assert_eq!(finish_audio(vec![1, 2, 3], false, 0).unwrap_err().code, "TTS_BAD_AUDIO");
        assert_eq!(finish_audio(vec![], true, 0).unwrap_err().code, "TTS_BAD_AUDIO");
    }

    #[test]
    fn base64_roundtrip_known_vectors() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVs\nbG8").unwrap(), b"hello");
        assert_eq!(base64_decode("").unwrap(), b"");
        assert!(base64_decode("a$b").is_none());
    }

    #[test]
    fn redact_removes_key_and_doubao_token() {
        let s = redact("bad key app1:tok-FAKE-EXAMPLE and tok-FAKE-EXAMPLE and Bearer abcdefgh123", "app1:tok-FAKE-EXAMPLE");
        assert!(!s.contains("tok-FAKE-EXAMPLE") && !s.contains("abcdefgh123"), "{s}");
    }

    #[test]
    fn guard_blocks_metadata_only() {
        use std::net::IpAddr;
        assert!(tts_guard("169.254.169.254".parse::<IpAddr>().unwrap()).is_some());
        assert!(tts_guard("0.0.0.0".parse::<IpAddr>().unwrap()).is_some());
        assert!(tts_guard("::ffff:169.254.169.254".parse::<IpAddr>().unwrap()).is_some());
        assert!(tts_guard("192.168.1.2".parse::<IpAddr>().unwrap()).is_none(), "局域网自建引擎要放行");
        assert!(tts_guard("8.8.8.8".parse::<IpAddr>().unwrap()).is_none());
    }
}
