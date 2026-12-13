//! 纯 Rust 语音能力：口语文本净化、BreezeBlue 三语自动选音色、BreezeBlue + 本地 HTTP TTS 自动回落与原子落盘、
//! 以及本地 SenseVoice HTTP 语音转写（ASR）。
//!
//! 凭据安全铁律：
//! - 绝不在源码中硬编码任何 API Key；
//! - 运行时从 `BREEZE_API_KEY` 环境变量或 `cfg.voice.breeze_key_file` 文件读取密钥；
//! - 所有报错与返回体均经过脱敏，绝不回显密钥。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use uuid::Uuid;

use crate::chat::outbound_guard::strip_bare_at_for_tts;
use crate::config::{redact_secrets, AurabotConfig, VoiceConfig};

pub const DEFAULT_SENSEVOICE_ASR_URL: &str = "http://127.0.0.1:8898/asr";

#[derive(Debug, Error)]
pub enum VoiceError {
    #[error("语音文本清洗后为空，无内容可朗读")]
    EmptyText,
    #[error("未配置可用的语音引擎（BreezeBlue 或本地 HTTP TTS）: {0}")]
    NotConfigured(String),
    #[error("语音请求失败: {0}")]
    Request(String),
    #[error("语音文件写入失败: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreezeVoicePick {
    pub voice_id: String,
    pub lang: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtsSynthesisResult {
    pub engine: String,
    pub voice: String,
    pub lang: String,
    pub bytes: usize,
    pub format: String,
    pub file: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AsrResult {
    pub text: String,
    pub language: Option<String>,
}

/// 朗读前口语净化：
/// - 剥离围栏代码块与行内代码；
/// - 剥离 URL、Windows/POSIX 文件路径；
/// - 剥离 QQ 内部格式标签（`<face:...>` / `<sticker:...>` / `<poke>` / `<voice>` / `<at:...>`）；
/// - 剥离裸 `@`（保留邮箱地址里的 `@`）；
/// - 剥离 Markdown 标记与多余括号/符号，保留中文口语标点（`，。！？、；：……—`）。
pub fn sanitize_spoken(text: &str) -> String {
    let mut s = strip_fenced_blocks(text);
    s = strip_inline_code(&s);
    s = strip_angle_tags(&s);
    s = strip_urls_and_paths(&s);
    s = strip_bare_at_for_tts(&s);

    let mut out = String::with_capacity(s.len());
    let mut prev_space = false;
    for ch in s.chars() {
        let keep = ch.is_alphanumeric()
            || is_cjk_or_kana(ch)
            || matches!(
                ch,
                '，' | '。'
                    | '！'
                    | '？'
                    | '、'
                    | '；'
                    | '：'
                    | '…'
                    | '—'
                    | '～'
                    | ','
                    | '.'
                    | '!'
                    | '?'
                    | ';'
                    | ':'
                    | '\''
                    | '-'
                    | '@'
            );
        if keep {
            out.push(ch);
            prev_space = false;
        } else if ch.is_whitespace() || matches!(ch, '\n' | '\r' | '\t') {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        }
        // 其它 Markdown / 括号 / 装饰符号 / emoji 全部静默过滤
    }

    out.trim().to_string()
}

fn is_cjk_or_kana(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{309F}' // Hiragana
            | '\u{30A0}'..='\u{30FF}' // Katakana
            | '\u{4E00}'..='\u{9FFF}' // CJK Unified
            | '\u{3400}'..='\u{4DBF}' // CJK Ext A
    )
}

fn is_kana(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{309F}' | '\u{30A0}'..='\u{30FF}')
}

fn is_cjk_han(ch: char) -> bool {
    matches!(ch, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

fn strip_fenced_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find("```").or_else(|| rest.find("~~~")) {
        let fence = &rest[pos..pos + 3];
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 3..];
        if let Some(close) = after.find(fence) {
            out.push(' ');
            rest = &after[close + 3..];
        } else {
            // 未闭合代码块：截断至末尾
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn strip_inline_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    for ch in text.chars() {
        if ch == '`' {
            in_code = !in_code;
            continue;
        }
        if !in_code {
            out.push(ch);
        }
    }
    out
}

fn strip_angle_tags(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with('<') {
            if let Some(gt) = rest.find('>') {
                let inner = rest[1..gt].trim().to_ascii_lowercase();
                if inner.starts_with("face:")
                    || inner.starts_with("/face")
                    || inner.starts_with("sticker:")
                    || inner.starts_with("/sticker")
                    || inner.starts_with("poke")
                    || inner.starts_with("/poke")
                    || inner.starts_with("voice")
                    || inner.starts_with("/voice")
                    || inner.starts_with("at:")
                    || inner.starts_with("reply:")
                    || inner.starts_with("/reply")
                {
                    i += gt + 1;
                    continue;
                }
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn strip_urls_and_paths(text: &str) -> String {
    let mut kept = Vec::new();
    for token in text.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        if lower.starts_with("http://")
            || lower.starts_with("https://")
            || lower.starts_with("www.")
            || lower.starts_with("file:///")
            || is_windows_path_token(token)
            || is_unix_path_token(token)
        {
            continue;
        }
        kept.push(token);
    }
    kept.join(" ")
}

fn is_windows_path_token(token: &str) -> bool {
    let trimmed =
        token.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '（' | '）' | '[' | ']'));
    let b = trimmed.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn is_unix_path_token(token: &str) -> bool {
    let trimmed = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | '[' | ']'));
    trimmed.starts_with('/') && trimmed.len() >= 3 && trimmed[1..].contains('/')
}

/// BreezeBlue 三语自动音色路由：
/// - 含日文假名（平/片假名） -> JA（`breeze_voice_id_ja`，空则回落 `breeze_voice_id`）；
/// - 纯拉丁字母文本（含英文且无汉字/假名） -> EN（`breeze_voice_id_en`，空则回落 `breeze_voice_id`）；
/// - 其余 -> ZH（`breeze_voice_id`）。
pub fn pick_breeze_voice(text: &str, cfg: &VoiceConfig) -> BreezeVoicePick {
    let mut has_kana = false;
    let mut has_han = false;
    let mut has_latin = false;

    for ch in text.chars() {
        if is_kana(ch) {
            has_kana = true;
            break;
        } else if is_cjk_han(ch) {
            has_han = true;
        } else if ch.is_ascii_alphabetic() {
            has_latin = true;
        }
    }

    let primary = cfg.breeze_voice_id.trim();
    if has_kana {
        let ja = cfg.breeze_voice_id_ja.trim();
        let voice_id = if !ja.is_empty() { ja } else { primary };
        return BreezeVoicePick {
            voice_id: voice_id.to_string(),
            lang: "ja".to_string(),
        };
    }

    if has_latin && !has_han {
        let en = cfg.breeze_voice_id_en.trim();
        let voice_id = if !en.is_empty() { en } else { primary };
        return BreezeVoicePick {
            voice_id: voice_id.to_string(),
            lang: "en".to_string(),
        };
    }

    BreezeVoicePick {
        voice_id: primary.to_string(),
        lang: "zh".to_string(),
    }
}

/// 运行时加载 BreezeBlue API Key（优先 `BREEZE_API_KEY` 环境变量，其次 `cfg.breeze_key_file` 文件）。
pub fn resolve_breeze_api_key(cfg: &VoiceConfig) -> Option<String> {
    if let Ok(env_key) = std::env::var("BREEZE_API_KEY") {
        let t = env_key.trim();
        if !t.is_empty() {
            return Some(t.to_string());
        }
    }
    let path_str = cfg.breeze_key_file.trim();
    if path_str.is_empty() {
        return None;
    }
    let raw = fs::read_to_string(path_str).ok()?;
    extract_key_from_file_content(&raw)
}

fn extract_key_from_file_content(raw: &str) -> Option<String> {
    let clean = raw.trim_start_matches('\u{FEFF}').trim();
    if clean.is_empty() {
        return None;
    }
    if clean.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(clean) {
            for k in ["apiKey", "api_key", "key", "token", "BREEZE_API_KEY"] {
                if let Some(s) = v.get(k).and_then(Value::as_str).map(str::trim) {
                    if !s.is_empty() {
                        return Some(s.to_string());
                    }
                }
            }
        }
    }
    for line in clean.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some((_, rhs)) = l.split_once('=') {
            let v = rhs.trim().trim_matches('"').trim_matches('\'');
            if !v.is_empty() {
                return Some(v.to_string());
            }
        } else {
            return Some(l.to_string());
        }
    }
    None
}

fn detect_audio_ext(bytes: &[u8], content_type: Option<&str>) -> &'static str {
    if bytes.len() >= 4 && &bytes[..4] == b"RIFF" {
        return "wav";
    }
    if bytes.len() >= 4 && &bytes[..4] == b"OggS" {
        return "ogg";
    }
    if bytes.len() >= 3 && &bytes[..3] == b"ID3" {
        return "mp3";
    }
    if bytes.len() >= 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0 {
        return "mp3";
    }
    if let Some(ct) = content_type {
        let l = ct.to_ascii_lowercase();
        if l.contains("wav") {
            return "wav";
        }
        if l.contains("ogg") {
            return "ogg";
        }
    }
    "mp3"
}

/// 原子落盘音频文件（写入 `<uuid>.<ext>.part` 后 `rename` 替换，杜绝半截文件）。
fn write_audio_atomic(
    output_dir: &Path,
    bytes: &[u8],
    ext: &str,
) -> Result<PathBuf, std::io::Error> {
    fs::create_dir_all(output_dir)?;
    let stem = Uuid::new_v4().to_string();
    let final_path = output_dir.join(format!("{stem}.{ext}"));
    let part_path = output_dir.join(format!("{stem}.{ext}.part"));
    fs::write(&part_path, bytes)?;
    if let Err(err) = fs::rename(&part_path, &final_path) {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }
    Ok(final_path)
}

/// 合成语音：
/// 1. 优先尝试 BreezeBlue (`POST {breeze_url}/text-to-speech/{voice_id}`，双头 `xi-api-key` + `Authorization: Bearer`，
///    请求体 `{ text, voice_settings: { stability: 0.5, similarity_boost: 0.78 } }`，不强传 `model_id`)；
/// 2. 不可用或失败时自动回退本地 HTTP TTS (`cfg.voice.http_url_template`，支持 `/say`、`/v1/audio/speech` 或 `{text}` 模板)；
/// 3. 使用 `.part` + `rename` 原子落盘至 `output_dir`。
pub async fn synthesize_speech(
    cfg: &AurabotConfig,
    text: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let spoken = sanitize_spoken(text);
    if spoken.is_empty() {
        return Err(VoiceError::EmptyText);
    }

    let engine = cfg.voice.engine.trim().to_ascii_lowercase();
    let try_breeze = matches!(engine.as_str(), "breeze" | "breezeblue" | "auto");
    let mut breeze_err: Option<String> = None;

    if try_breeze {
        let pick = pick_breeze_voice(&spoken, &cfg.voice);
        let api_key = resolve_breeze_api_key(&cfg.voice);
        if !pick.voice_id.is_empty() && api_key.is_some() {
            let key = api_key.unwrap();
            match call_breeze_tts(&cfg.voice.breeze_url, &pick.voice_id, &key, &spoken).await {
                Ok((bytes, ct)) => {
                    let ext = detect_audio_ext(&bytes, ct.as_deref());
                    let file = write_audio_atomic(output_dir, &bytes, ext)?;
                    return Ok(TtsSynthesisResult {
                        engine: "breeze".to_string(),
                        voice: pick.voice_id,
                        lang: pick.lang,
                        bytes: bytes.len(),
                        format: ext.to_string(),
                        file,
                    });
                }
                Err(err) => {
                    breeze_err = Some(redact_secrets(&err, &[&key]));
                }
            }
        } else if engine == "breeze" || engine == "breezeblue" {
            breeze_err = Some("BreezeBlue 缺少 voice_id 或运行时 API Key".to_string());
        }
    }

    // 回退到本地 HTTP TTS
    let http_tpl = cfg.voice.http_url_template.trim();
    if !http_tpl.is_empty() {
        match call_http_tts(http_tpl, &cfg.voice.voice, &spoken).await {
            Ok((bytes, ct)) => {
                let ext = detect_audio_ext(&bytes, ct.as_deref());
                let file = write_audio_atomic(output_dir, &bytes, ext)?;
                return Ok(TtsSynthesisResult {
                    engine: "http".to_string(),
                    voice: cfg.voice.voice.clone(),
                    lang: pick_breeze_voice(&spoken, &cfg.voice).lang,
                    bytes: bytes.len(),
                    format: ext.to_string(),
                    file,
                });
            }
            Err(http_err) => {
                let combined = match breeze_err {
                    Some(be) => {
                        format!("BreezeBlue 失败({be})；本地 HTTP TTS 回退失败({http_err})")
                    }
                    None => format!("本地 HTTP TTS 失败: {http_err}"),
                };
                return Err(VoiceError::Request(redact_secrets(&combined, &[])));
            }
        }
    }

    if let Some(be) = breeze_err {
        return Err(VoiceError::Request(be));
    }

    Err(VoiceError::NotConfigured(
        "未配置 BreezeBlue（voiceId/API Key）且 voice.httpUrlTemplate 为空".to_string(),
    ))
}

async fn call_breeze_tts(
    base_url: &str,
    voice_id: &str,
    api_key: &str,
    spoken: &str,
) -> Result<(Vec<u8>, Option<String>), String> {
    let base = if base_url.trim().is_empty() {
        "https://api.breeze.blue"
    } else {
        base_url.trim().trim_end_matches('/')
    };
    let endpoint = format!("{base}/text-to-speech/{voice_id}");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;

    let payload = json!({
        "text": spoken,
        "voice_settings": {
            "stability": 0.5,
            "similarity_boost": 0.78
        }
    });

    let resp = client
        .post(&endpoint)
        .header("xi-api-key", api_key)
        .header("Authorization", format!("Bearer {api_key}"))
        .header("Accept", "audio/mpeg")
        .json(&payload)
        .send()
        .await
        .map_err(|e| redact_secrets(&e.to_string(), &[api_key]))?;

    let status = resp.status();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = resp
        .bytes()
        .await
        .map_err(|e| redact_secrets(&e.to_string(), &[api_key]))?;

    if !status.is_success() {
        let preview = String::from_utf8_lossy(&body[..body.len().min(200)]);
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            redact_secrets(&preview, &[api_key])
        ));
    }
    if body.is_empty() {
        return Err("BreezeBlue 返回空音频流".to_string());
    }
    Ok((body.to_vec(), ct))
}

async fn call_http_tts(
    url_template: &str,
    voice: &str,
    spoken: &str,
) -> Result<(Vec<u8>, Option<String>), String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;

    let resp = if url_template.contains("{text}") {
        let encoded_text = percent_encode_query(spoken);
        let encoded_voice = percent_encode_query(voice);
        let target = url_template
            .replace("{text}", &encoded_text)
            .replace("{voice}", &encoded_voice);
        client
            .get(&target)
            .send()
            .await
            .map_err(|e| redact_secrets(&e.to_string(), &[]))?
    } else if url_template
        .to_ascii_lowercase()
        .ends_with("/v1/audio/speech")
    {
        client
            .post(url_template)
            .json(&json!({
                "model": "tts-1",
                "voice": if voice.trim().is_empty() { "alloy" } else { voice.trim() },
                "input": spoken,
                "response_format": "mp3"
            }))
            .send()
            .await
            .map_err(|e| redact_secrets(&e.to_string(), &[]))?
    } else {
        client
            .post(url_template)
            .json(&json!({
                "text": spoken,
                "voice": voice,
            }))
            .send()
            .await
            .map_err(|e| redact_secrets(&e.to_string(), &[]))?
    };

    let status = resp.status();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = resp
        .bytes()
        .await
        .map_err(|e| redact_secrets(&e.to_string(), &[]))?;

    if !status.is_success() {
        let preview = String::from_utf8_lossy(&body[..body.len().min(200)]);
        return Err(format!(
            "HTTP {}: {}",
            status.as_u16(),
            redact_secrets(&preview, &[])
        ));
    }
    if body.is_empty() {
        return Err("HTTP TTS 返回空音频".to_string());
    }
    Ok((body.to_vec(), ct))
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// 调用本地 SenseVoice HTTP 接口（默认 `http://127.0.0.1:8898/asr`）转写 WAV 音频。
pub async fn transcribe_audio_http(
    asr_url: &str,
    wav_bytes: &[u8],
) -> Result<AsrResult, VoiceError> {
    if wav_bytes.is_empty() {
        return Err(VoiceError::EmptyText);
    }
    let target = if asr_url.trim().is_empty() {
        DEFAULT_SENSEVOICE_ASR_URL
    } else {
        asr_url.trim()
    };

    let boundary = format!("----AuraBotAsr{}", Uuid::new_v4().simple());
    let mut body = Vec::with_capacity(wav_bytes.len() + 256);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\n\
             Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\n\
             Content-Type: audio/wav\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(wav_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| VoiceError::Request(e.to_string()))?;

    let resp = client
        .post(target)
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .send()
        .await
        .map_err(|e| VoiceError::Request(redact_secrets(&e.to_string(), &[])))?;

    let status = resp.status();
    let raw_text = resp
        .text()
        .await
        .map_err(|e| VoiceError::Request(redact_secrets(&e.to_string(), &[])))?;

    if !status.is_success() {
        return Err(VoiceError::Request(format!(
            "ASR HTTP {}: {}",
            status.as_u16(),
            redact_secrets(&raw_text, &[])
        )));
    }

    if let Ok(v) = serde_json::from_str::<Value>(&raw_text) {
        let text = v
            .get("text")
            .or_else(|| v.get("transcript"))
            .or_else(|| v.get("result"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let language = v
            .get("language")
            .or_else(|| v.get("lang"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        return Ok(AsrResult { text, language });
    }

    Ok(AsrResult {
        text: raw_text.trim().to_string(),
        language: None,
    })
}
