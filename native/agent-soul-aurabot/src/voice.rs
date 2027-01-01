//! 纯 Rust 语音能力：口语文本净化、全部 10 大 TTS 引擎真实分发（auto/edge/windows/cosyvoice/gptsovits/volcano/breeze/minimax/fish/http）
//! 与结构化错误码（零假成功）、以及本地 SenseVoice HTTP 语音转写（ASR）。
//!
//! 凭据安全铁律：
//! - 绝不在源码中硬编码任何 API Key；
//! - 运行时从环境变量或 `cfg.voice.breeze_key_file` 文件读取密钥；
//! - 所有报错与返回体均经过脱敏，绝不回显密钥。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use uuid::Uuid;

use crate::chat::outbound_guard::strip_bare_at_for_tts;
use crate::config::{redact_secrets, AurabotConfig, VoiceConfig};

pub const DEFAULT_SENSEVOICE_ASR_URL: &str = "http://127.0.0.1:8898/asr";

/// 支持的全部 10 个 TTS 引擎标识。
pub const SUPPORTED_TTS_ENGINES: &[&str] = &[
    "auto",
    "edge",
    "windows",
    "cosyvoice",
    "gptsovits",
    "volcano",
    "breeze",
    "minimax",
    "fish",
    "http",
];

#[derive(Debug, Error)]
pub enum VoiceError {
    #[error("语音文本清洗后为空，无内容可朗读")]
    EmptyText,
    #[error("[{code}] {message}")]
    NotConfigured {
        code: &'static str,
        message: String,
    },
    #[error("[{code}] {message}")]
    RequestFailed {
        code: &'static str,
        message: String,
    },
    #[error("语音请求失败: {0}")]
    Request(String),
    #[error("语音文件写入失败: {0}")]
    Io(#[from] std::io::Error),
}

impl VoiceError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::EmptyText => "TTS_EMPTY_TEXT",
            Self::NotConfigured { code, .. } => code,
            Self::RequestFailed { code, .. } => code,
            Self::Request(_) => "TTS_REQUEST_FAILED",
            Self::Io(_) => "TTS_IO_ERROR",
        }
    }

    pub fn not_configured(code: &'static str, message: impl Into<String>) -> Self {
        Self::NotConfigured {
            code,
            message: message.into(),
        }
    }

    pub fn request_failed(code: &'static str, message: impl Into<String>) -> Self {
        Self::RequestFailed {
            code,
            message: message.into(),
        }
    }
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
        } else if (ch.is_whitespace() || matches!(ch, '\n' | '\r' | '\t'))
            && !prev_space
            && !out.is_empty()
        {
            out.push(' ');
            prev_space = true;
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

/// 合成语音（覆盖全部 10 大引擎，未配置或失败时返回结构化错误码，零假成功）：
/// - `auto`：`local.tts`（若启用并配置地址）→ `breeze` → `http`；
/// - `breeze`、`http`、`edge`、`windows`、`cosyvoice`、`gptsovits`、`volcano`、`minimax`、`fish`。
pub async fn synthesize_speech(
    cfg: &AurabotConfig,
    text: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let spoken = sanitize_spoken(text);
    if spoken.is_empty() {
        return Err(VoiceError::EmptyText);
    }

    let raw_engine = cfg.voice.engine.trim().to_ascii_lowercase();
    let engine = if raw_engine == "breezeblue" {
        "breeze".to_string()
    } else {
        raw_engine
    };
    let lang = pick_breeze_voice(&spoken, &cfg.voice).lang;

    match engine.as_str() {
        "edge" => synthesize_edge(&cfg.voice, &spoken, &lang, output_dir).await,
        "windows" => synthesize_windows(&cfg.voice, &spoken, &lang, output_dir).await,
        "cosyvoice" => synthesize_cosyvoice(&cfg.voice, &spoken, &lang, output_dir).await,
        "gptsovits" => synthesize_gptsovits(&cfg.voice, &spoken, &lang, output_dir).await,
        "volcano" => synthesize_volcano(&cfg.voice, &spoken, &lang, output_dir).await,
        "minimax" => synthesize_minimax(&cfg.voice, &spoken, &lang, output_dir).await,
        "fish" => synthesize_fish(&cfg.voice, &spoken, &lang, output_dir).await,
        "breeze" => synthesize_breeze(&cfg.voice, &spoken, output_dir).await,
        "http" => synthesize_http(&cfg.voice, &spoken, &lang, output_dir).await,
        "" | "auto" => synthesize_auto(cfg, &spoken, &lang, output_dir).await,
        other => Err(VoiceError::not_configured(
            "TTS_UNKNOWN_ENGINE",
            format!("不支持的语音引擎: {other}"),
        )),
    }
}

async fn synthesize_auto(
    cfg: &AurabotConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let mut errors: Vec<String> = Vec::new();

    // 1. local.tts 槽位（仅在显式启用且已配置 URL 时尝试）
    if cfg.local.tts {
        let local_url = cfg
            .extra
            .get("local")
            .and_then(|v| v.get("ttsUrl").or_else(|| v.get("tts_url")))
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| std::env::var("AURABOT_LOCAL_TTS_URL").ok())
            .unwrap_or_default();
        if !local_url.trim().is_empty() {
            match call_http_tts(local_url.trim(), &cfg.voice.voice, spoken).await {
                Ok((bytes, ct)) => {
                    let ext = detect_audio_ext(&bytes, ct.as_deref());
                    let file = write_audio_atomic(output_dir, &bytes, ext)?;
                    return Ok(TtsSynthesisResult {
                        engine: "local.tts".to_string(),
                        voice: cfg.voice.voice.clone(),
                        lang: lang.to_string(),
                        bytes: bytes.len(),
                        format: ext.to_string(),
                        file,
                    });
                }
                Err(err) => errors.push(format!("local.tts: {err}")),
            }
        }
    }

    // 2. BreezeBlue（云端需 Key，本地模式直连 breezeUrl）
    let pick = pick_breeze_voice(spoken, &cfg.voice);
    let is_local_breeze = cfg.voice.breeze_mode.eq_ignore_ascii_case("local");
    let breeze_ready = !pick.voice_id.is_empty()
        && (is_local_breeze || resolve_breeze_api_key(&cfg.voice).is_some());
    if breeze_ready {
        match synthesize_breeze(&cfg.voice, spoken, output_dir).await {
            Ok(res) => return Ok(res),
            Err(err) => errors.push(format!("breeze: {err}")),
        }
    }

    // 3. HTTP TTS 模板
    if !cfg.voice.http_url_template.trim().is_empty() {
        match synthesize_http(&cfg.voice, spoken, lang, output_dir).await {
            Ok(res) => return Ok(res),
            Err(err) => errors.push(format!("http: {err}")),
        }
    }

    if errors.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_NOT_CONFIGURED",
            "未配置可用的语音引擎（breeze / http / local.tts），请先在语音设置中配置",
        ));
    }

    Err(VoiceError::request_failed(
        "TTS_AUTO_ALL_FAILED",
        errors.join("；"),
    ))
}

async fn synthesize_breeze(
    cfg: &VoiceConfig,
    spoken: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let pick = pick_breeze_voice(spoken, cfg);
    if pick.voice_id.trim().is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_BREEZE_VOICE_MISSING",
            "BreezeBlue 未配置 voiceId",
        ));
    }
    let is_local = cfg.breeze_mode.eq_ignore_ascii_case("local");
    // P1-04：local 模式严禁解析或转发任何云端凭据
    let api_key = if is_local {
        String::new()
    } else {
        resolve_breeze_api_key(cfg).unwrap_or_default()
    };
    if !is_local && api_key.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_BREEZE_KEY_MISSING",
            "BreezeBlue 云端模式缺少 BREEZE_API_KEY 或 breezeKeyFile",
        ));
    }
    match call_breeze_tts(&cfg.breeze_url, &pick.voice_id, &api_key, spoken).await {
        Ok((bytes, ct)) => {
            let ext = detect_audio_ext(&bytes, ct.as_deref());
            let file = write_audio_atomic(output_dir, &bytes, ext)?;
            Ok(TtsSynthesisResult {
                engine: "breeze".to_string(),
                voice: pick.voice_id,
                lang: pick.lang,
                bytes: bytes.len(),
                format: ext.to_string(),
                file,
            })
        }
        Err(err) => {
            let key_arr = [api_key.as_str()];
            let secrets: &[&str] = if api_key.is_empty() { &[] } else { &key_arr };
            Err(VoiceError::request_failed(
                "TTS_BREEZE_FAILED",
                redact_secrets(&err, secrets),
            ))
        }
    }
}

async fn synthesize_http(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let http_tpl = cfg.http_url_template.trim();
    if http_tpl.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_HTTP_URL_MISSING",
            "未配置 voice.httpUrlTemplate",
        ));
    }
    match call_http_tts(http_tpl, &cfg.voice, spoken).await {
        Ok((bytes, ct)) => {
            let ext = detect_audio_ext(&bytes, ct.as_deref());
            let file = write_audio_atomic(output_dir, &bytes, ext)?;
            Ok(TtsSynthesisResult {
                engine: "http".to_string(),
                voice: cfg.voice.clone(),
                lang: lang.to_string(),
                bytes: bytes.len(),
                format: ext.to_string(),
                file,
            })
        }
        Err(err) => Err(VoiceError::request_failed(
            "TTS_HTTP_FAILED",
            redact_secrets(&err, &[]),
        )),
    }
}

async fn synthesize_edge(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    fs::create_dir_all(output_dir)?;
    let voice = if cfg.voice.trim().is_empty() {
        "zh-CN-XiaoyiNeural"
    } else {
        cfg.voice.trim()
    };
    let rate = if cfg.rate.trim().is_empty() {
        "+0%"
    } else {
        cfg.rate.trim()
    };
    let pitch = if cfg.pitch.trim().is_empty() {
        "+0Hz"
    } else {
        cfg.pitch.trim()
    };
    let stem = Uuid::new_v4().to_string();
    let out_file = output_dir.join(format!("{stem}.mp3"));
    let out_str = out_file.to_string_lossy().to_string();
    let args = [
        format!("--voice={voice}"),
        format!("--rate={rate}"),
        format!("--pitch={pitch}"),
        "--text".to_string(),
        spoken.to_string(),
        "--write-media".to_string(),
        out_str.clone(),
    ];

    let (ok, err_msg) = tokio::task::spawn_blocking(move || {
        // 优先直接调 edge-tts，其次尝试 python -m edge_tts
        let first = Command::new("edge-tts").args(&args).output();
        let output = match first {
            Ok(o) => o,
            Err(_) => {
                let mut py_args = vec!["-m".to_string(), "edge_tts".to_string()];
                py_args.extend(args.iter().cloned());
                match Command::new("python").args(&py_args).output() {
                    Ok(o) => o,
                    Err(e) => {
                        return (
                            false,
                            format!("EDGE_CLI_MISSING: 未找到 edge-tts 或 python ({e})"),
                        );
                    }
                }
            }
        };
        if output.status.success() {
            (true, String::new())
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            (false, format!("edge-tts 退出非零: {}", stderr.trim()))
        }
    })
    .await
    .map_err(|e| VoiceError::request_failed("TTS_EDGE_JOIN_ERROR", e.to_string()))?;

    if !ok {
        let _ = fs::remove_file(&out_file);
        if err_msg.starts_with("EDGE_CLI_MISSING:") {
            return Err(VoiceError::not_configured("TTS_EDGE_CLI_MISSING", err_msg));
        }
        return Err(VoiceError::request_failed("TTS_EDGE_FAILED", err_msg));
    }

    let bytes = fs::read(&out_file).unwrap_or_default();
    if bytes.is_empty() {
        let _ = fs::remove_file(&out_file);
        return Err(VoiceError::request_failed(
            "TTS_EDGE_EMPTY_OUTPUT",
            "edge-tts 未生成有效音频文件",
        ));
    }
    Ok(TtsSynthesisResult {
        engine: "edge".to_string(),
        voice: voice.to_string(),
        lang: lang.to_string(),
        bytes: bytes.len(),
        format: "mp3".to_string(),
        file: out_file,
    })
}

async fn synthesize_windows(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    if !cfg!(windows) {
        return Err(VoiceError::not_configured(
            "TTS_WINDOWS_ONLY",
            "Windows SAPI 语音合成仅支持 Windows 平台",
        ));
    }
    fs::create_dir_all(output_dir)?;
    let stem = Uuid::new_v4().to_string();
    let out_file = output_dir.join(format!("{stem}.wav"));
    let out_str = out_file.to_string_lossy().to_string();
    let rate_pct = cfg
        .rate
        .trim()
        .trim_end_matches('%')
        .parse::<i32>()
        .unwrap_or(0)
        .clamp(-50, 50);
    // System.Speech.Rate 范围 [-10, 10]
    let sapi_rate = ((rate_pct as f64) / 5.0).round().clamp(-10.0, 10.0) as i32;
    let voice_name = cfg.voice.trim().to_string();
    let text_owned = spoken.to_string();

    let res = tokio::task::spawn_blocking(move || {
        let script = r#"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
try {
  $synth.Rate = [int]$env:AS_TTS_RATE
  $reqVoice = $env:AS_TTS_VOICE
  if ($reqVoice) {
    $hit = $synth.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Name -like "*$reqVoice*" } | Select-Object -First 1
    if ($hit) { $synth.SelectVoice($hit.VoiceInfo.Name) }
  }
  $synth.SetOutputToWaveFile($env:AS_TTS_OUT)
  $synth.Speak($env:AS_TTS_TEXT)
} finally {
  $synth.Dispose()
}
"#;
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ])
            .env("AS_TTS_OUT", &out_str)
            .env("AS_TTS_TEXT", &text_owned)
            .env("AS_TTS_RATE", sapi_rate.to_string())
            .env("AS_TTS_VOICE", &voice_name)
            .output()
    })
    .await
    .map_err(|e| VoiceError::request_failed("TTS_WINDOWS_JOIN_ERROR", e.to_string()))?;

    match res {
        Ok(out) if out.status.success() => {
            let bytes = fs::read(&out_file).unwrap_or_default();
            if bytes.is_empty() {
                let _ = fs::remove_file(&out_file);
                return Err(VoiceError::request_failed(
                    "TTS_WINDOWS_EMPTY_OUTPUT",
                    "Windows SAPI 未生成有效音频",
                ));
            }
            Ok(TtsSynthesisResult {
                engine: "windows".to_string(),
                voice: if cfg.voice.trim().is_empty() {
                    "windows-default".to_string()
                } else {
                    cfg.voice.trim().to_string()
                },
                lang: lang.to_string(),
                bytes: bytes.len(),
                format: "wav".to_string(),
                file: out_file,
            })
        }
        Ok(out) => {
            let _ = fs::remove_file(&out_file);
            let stderr = String::from_utf8_lossy(&out.stderr);
            Err(VoiceError::request_failed(
                "TTS_WINDOWS_SAPI_FAILED",
                format!("Windows SAPI 合成失败: {}", stderr.trim()),
            ))
        }
        Err(e) => {
            let _ = fs::remove_file(&out_file);
            Err(VoiceError::not_configured(
                "TTS_WINDOWS_PS_MISSING",
                format!("无法启动 powershell.exe: {e}"),
            ))
        }
    }
}

async fn synthesize_cosyvoice(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let base = cfg.cosyvoice_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_COSYVOICE_URL_MISSING",
            "未配置 voice.cosyvoiceUrl",
        ));
    }
    let mode = if cfg.cosyvoice_mode.trim().is_empty() {
        "sft"
    } else {
        cfg.cosyvoice_mode.trim()
    };
    let spk = if cfg.cosyvoice_spk_id.trim().is_empty() {
        "中文女"
    } else {
        cfg.cosyvoice_spk_id.trim()
    };
    let endpoint = format!("{base}/inference_{mode}");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| VoiceError::request_failed("TTS_COSYVOICE_CLIENT_ERR", e.to_string()))?;
    let resp = client
        .post(&endpoint)
        .form(&[("tts_text", spoken), ("spk_id", spk)])
        .send()
        .await
        .map_err(|e| {
            VoiceError::request_failed(
                "TTS_COSYVOICE_UNREACHABLE",
                format!("无法连接 CosyVoice ({endpoint}): {e}"),
            )
        })?;
    let status = resp.status();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = resp
        .bytes()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_COSYVOICE_READ_ERR", e.to_string()))?;
    if !status.is_success() || body.is_empty() {
        return Err(VoiceError::request_failed(
            "TTS_COSYVOICE_HTTP_ERROR",
            format!("CosyVoice 返回 HTTP {} (bytes={})", status.as_u16(), body.len()),
        ));
    }
    let ext = detect_audio_ext(&body, ct.as_deref());
    let file = write_audio_atomic(output_dir, &body, ext)?;
    Ok(TtsSynthesisResult {
        engine: "cosyvoice".to_string(),
        voice: spk.to_string(),
        lang: lang.to_string(),
        bytes: body.len(),
        format: ext.to_string(),
        file,
    })
}

async fn synthesize_gptsovits(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let base = cfg.gptsovits_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_GPTSOVITS_URL_MISSING",
            "未配置 voice.gptsovitsUrl",
        ));
    }
    let text_lang = match lang {
        "ja" => "ja",
        "en" => "en",
        _ => "zh",
    };
    let endpoint = format!("{base}/tts");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| VoiceError::request_failed("TTS_GPTSOVITS_CLIENT_ERR", e.to_string()))?;
    let resp = client
        .post(&endpoint)
        .json(&json!({
            "text": spoken,
            "text_lang": text_lang,
            "media_type": "wav",
        }))
        .send()
        .await
        .map_err(|e| {
            VoiceError::request_failed(
                "TTS_GPTSOVITS_UNREACHABLE",
                format!("无法连接 GPT-SoVITS ({endpoint}): {e}"),
            )
        })?;
    let status = resp.status();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let body = resp
        .bytes()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_GPTSOVITS_READ_ERR", e.to_string()))?;
    if !status.is_success() || body.is_empty() {
        return Err(VoiceError::request_failed(
            "TTS_GPTSOVITS_HTTP_ERROR",
            format!("GPT-SoVITS 返回 HTTP {} (bytes={})", status.as_u16(), body.len()),
        ));
    }
    let ext = detect_audio_ext(&body, ct.as_deref());
    let file = write_audio_atomic(output_dir, &body, ext)?;
    Ok(TtsSynthesisResult {
        engine: "gptsovits".to_string(),
        voice: cfg.voice.clone(),
        lang: lang.to_string(),
        bytes: body.len(),
        format: ext.to_string(),
        file,
    })
}

async fn synthesize_volcano(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let app_id = std::env::var("VOLCANO_TTS_APP_ID")
        .or_else(|_| std::env::var("VOLC_TTS_APP_ID"))
        .unwrap_or_default();
    let token = std::env::var("VOLCANO_TTS_TOKEN")
        .or_else(|_| std::env::var("VOLCANO_ACCESS_TOKEN"))
        .unwrap_or_default();
    let app_id = app_id.trim();
    let token = token.trim();
    if app_id.is_empty() || token.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_VOLCANO_NOT_CONFIGURED",
            "火山引擎 TTS 缺少环境变量 VOLCANO_TTS_APP_ID 或 VOLCANO_TTS_TOKEN",
        ));
    }
    let voice_type = if cfg.volcano_voice_type.trim().is_empty() {
        "zh_female_vv_uranus_bigtts"
    } else {
        cfg.volcano_voice_type.trim()
    };
    let req_id = Uuid::new_v4().to_string();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| VoiceError::request_failed("TTS_VOLCANO_CLIENT_ERR", e.to_string()))?;
    let resp = client
        .post("https://openspeech.bytedance.com/api/v1/tts")
        .header("Authorization", format!("Bearer;{token}"))
        .json(&json!({
            "app": { "appid": app_id, "token": token, "cluster": "volcano_tts" },
            "user": { "uid": "agentsoul-aurabot" },
            "audio": { "voice_type": voice_type, "encoding": "mp3", "speed_ratio": 1.0 },
            "request": { "reqid": req_id, "text": spoken, "operation": "query" }
        }))
        .send()
        .await
        .map_err(|e| {
            VoiceError::request_failed("TTS_VOLCANO_UNREACHABLE", redact_secrets(&e.to_string(), &[token]))
        })?;
    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_VOLCANO_READ_ERR", redact_secrets(&e.to_string(), &[token])))?;
    if !status.is_success() {
        let preview: String = body_text.chars().take(200).collect();
        return Err(VoiceError::request_failed(
            "TTS_VOLCANO_HTTP_ERROR",
            redact_secrets(&format!("HTTP {}: {preview}", status.as_u16()), &[token]),
        ));
    }
    let v: Value = serde_json::from_str(&body_text)
        .map_err(|e| VoiceError::request_failed("TTS_VOLCANO_BAD_JSON", e.to_string()))?;
    let b64 = v
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| VoiceError::request_failed("TTS_VOLCANO_NO_AUDIO", "响应缺少 base64 音频字段 data"))?;
    let bytes = B64
        .decode(b64.trim())
        .map_err(|e| VoiceError::request_failed("TTS_VOLCANO_BAD_BASE64", e.to_string()))?;
    if bytes.is_empty() {
        return Err(VoiceError::request_failed("TTS_VOLCANO_EMPTY_AUDIO", "火山 TTS 返回空音频"));
    }
    let file = write_audio_atomic(output_dir, &bytes, "mp3")?;
    Ok(TtsSynthesisResult {
        engine: "volcano".to_string(),
        voice: voice_type.to_string(),
        lang: lang.to_string(),
        bytes: bytes.len(),
        format: "mp3".to_string(),
        file,
    })
}

async fn synthesize_minimax(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let api_key = std::env::var("MINIMAX_API_KEY").unwrap_or_default();
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_MINIMAX_NOT_CONFIGURED",
            "MiniMax TTS 缺少环境变量 MINIMAX_API_KEY",
        ));
    }
    let voice_id = if cfg.minimax_voice_id.trim().is_empty() {
        "Chinese (Mandarin)_Soft_Girl"
    } else {
        cfg.minimax_voice_id.trim()
    };
    let model = if cfg.minimax_model.trim().is_empty() {
        "speech-2.8-turbo"
    } else {
        cfg.minimax_model.trim()
    };
    let group_id = std::env::var("MINIMAX_GROUP_ID").unwrap_or_default();
    let endpoint = if group_id.trim().is_empty() {
        "https://api.minimax.chat/v1/t2a_v2".to_string()
    } else {
        format!("https://api.minimax.chat/v1/t2a_v2?GroupId={}", percent_encode_query(group_id.trim()))
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| VoiceError::request_failed("TTS_MINIMAX_CLIENT_ERR", e.to_string()))?;
    let resp = client
        .post(&endpoint)
        .header("Authorization", format!("Bearer {api_key}"))
        .json(&json!({
            "model": model,
            "text": spoken,
            "stream": false,
            "voice_setting": { "voice_id": voice_id, "speed": 1.0, "vol": 1.0, "pitch": 0 },
            "audio_setting": { "sample_rate": 32000, "bitrate": 128000, "format": "mp3", "channel": 1 }
        }))
        .send()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_MINIMAX_UNREACHABLE", redact_secrets(&e.to_string(), &[api_key])))?;
    let status = resp.status();
    let body_text = resp
        .text()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_MINIMAX_READ_ERR", redact_secrets(&e.to_string(), &[api_key])))?;
    if !status.is_success() {
        let preview: String = body_text.chars().take(200).collect();
        return Err(VoiceError::request_failed(
            "TTS_MINIMAX_HTTP_ERROR",
            redact_secrets(&format!("HTTP {}: {preview}", status.as_u16()), &[api_key]),
        ));
    }
    let v: Value = serde_json::from_str(&body_text)
        .map_err(|e| VoiceError::request_failed("TTS_MINIMAX_BAD_JSON", e.to_string()))?;
    let hex_audio = v
        .get("data")
        .and_then(|d| d.get("audio"))
        .and_then(Value::as_str)
        .ok_or_else(|| VoiceError::request_failed("TTS_MINIMAX_NO_AUDIO", "响应缺少 data.audio"))?;
    let bytes = decode_hex_bytes(hex_audio.trim())
        .ok_or_else(|| VoiceError::request_failed("TTS_MINIMAX_BAD_HEX", "无法解码 MiniMax 十六进制音频"))?;
    if bytes.is_empty() {
        return Err(VoiceError::request_failed("TTS_MINIMAX_EMPTY_AUDIO", "MiniMax 返回空音频"));
    }
    let file = write_audio_atomic(output_dir, &bytes, "mp3")?;
    Ok(TtsSynthesisResult {
        engine: "minimax".to_string(),
        voice: voice_id.to_string(),
        lang: lang.to_string(),
        bytes: bytes.len(),
        format: "mp3".to_string(),
        file,
    })
}

async fn synthesize_fish(
    cfg: &VoiceConfig,
    spoken: &str,
    lang: &str,
    output_dir: &Path,
) -> Result<TtsSynthesisResult, VoiceError> {
    let api_key = std::env::var("FISH_AUDIO_API_KEY")
        .or_else(|_| std::env::var("FISH_API_KEY"))
        .unwrap_or_default();
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err(VoiceError::not_configured(
            "TTS_FISH_NOT_CONFIGURED",
            "Fish Audio TTS 缺少环境变量 FISH_AUDIO_API_KEY",
        ));
    }
    let mut payload = json!({
        "text": spoken,
        "format": "mp3",
    });
    if !cfg.fish_reference_id.trim().is_empty() {
        payload["reference_id"] = json!(cfg.fish_reference_id.trim());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| VoiceError::request_failed("TTS_FISH_CLIENT_ERR", e.to_string()))?;
    let resp = client
        .post("https://api.fish.audio/v1/tts")
        .header("Authorization", format!("Bearer {api_key}"))
        .json(&payload)
        .send()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_FISH_UNREACHABLE", redact_secrets(&e.to_string(), &[api_key])))?;
    let status = resp.status();
    let ct = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .map(ToString::to_string);
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| VoiceError::request_failed("TTS_FISH_READ_ERR", redact_secrets(&e.to_string(), &[api_key])))?;
    if !status.is_success() || bytes.is_empty() {
        return Err(VoiceError::request_failed(
            "TTS_FISH_HTTP_ERROR",
            format!("Fish Audio 返回 HTTP {} (bytes={})", status.as_u16(), bytes.len()),
        ));
    }
    let ext = detect_audio_ext(&bytes, ct.as_deref());
    let file = write_audio_atomic(output_dir, &bytes, ext)?;
    Ok(TtsSynthesisResult {
        engine: "fish".to_string(),
        voice: if cfg.fish_reference_id.trim().is_empty() {
            "fish-default".to_string()
        } else {
            cfg.fish_reference_id.trim().to_string()
        },
        lang: lang.to_string(),
        bytes: bytes.len(),
        format: ext.to_string(),
        file,
    })
}

fn decode_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let b = hex.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let pair = std::str::from_utf8(&b[i..i + 2]).ok()?;
        let val = u8::from_str_radix(pair, 16).ok()?;
        out.push(val);
        i += 2;
    }
    Some(out)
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
        .redirect(reqwest::redirect::Policy::none())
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

    let mut builder = client
        .post(&endpoint)
        .header("Accept", "audio/mpeg");
    if !api_key.is_empty() {
        builder = builder
            .header("xi-api-key", api_key)
            .header("Authorization", format!("Bearer {api_key}"));
    }
    let resp = builder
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

/// 流式下载入站语音字节（P2-03：禁用重定向 + 前置 Content-Length 校验 + 分块累计硬上限，杜绝先全量读内存再判超限）。
pub async fn download_audio_bytes(url: &str, max_bytes: usize) -> Result<Vec<u8>, VoiceError> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err(VoiceError::request_failed(
            "ASR_INVALID_AUDIO_URL",
            "仅支持 http/https 语音下载地址",
        ));
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| VoiceError::request_failed("ASR_CLIENT_ERR", e.to_string()))?;
    let mut resp = client
        .get(trimmed)
        .send()
        .await
        .map_err(|e| VoiceError::request_failed("ASR_DOWNLOAD_ERR", redact_secrets(&e.to_string(), &[])))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(VoiceError::request_failed(
            "ASR_DOWNLOAD_HTTP_ERR",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    if let Some(cl) = resp.content_length() {
        if cl as usize > max_bytes {
            return Err(VoiceError::request_failed(
                "ASR_AUDIO_TOO_LARGE",
                format!("音频超过大小上限 ({cl} > {max_bytes})"),
            ));
        }
    }
    let mut buf: Vec<u8> = Vec::with_capacity(resp.content_length().unwrap_or(0).min(max_bytes as u64) as usize);
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| VoiceError::request_failed("ASR_READ_ERR", redact_secrets(&e.to_string(), &[])))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(VoiceError::request_failed(
                "ASR_AUDIO_TOO_LARGE",
                format!("音频流超过大小上限 ({max_bytes})"),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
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
