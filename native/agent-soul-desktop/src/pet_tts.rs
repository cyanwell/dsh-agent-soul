// native/agent-soul-desktop/src/pet_tts.rs
// Batch 1：桌宠语音输出模块 —— 严格复用 Soul 官方 `/api/notify/status` + `/api/notify/tts` + `/api/notify/audio/<id>`，
// 绝不另建独立 TTS 后端接口；当所连 Soul 内核未提供该接口（如 2.0.0 便携内核返回 404）时自动静默降级。
// 音频规整、音量缩放与 WinMM 异步播放 100% 复用 `crate::notify::{wav, player}`。

use crate::notify::player::{AudioCache, PlaybackBackend};
use crate::notify::wav::{parse_wav, prepare_wav_for_playback, volume_to_gain};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Soul 官方语音输出接口能力探测结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PetTtsCapability {
    /// 尚未探测完成
    Probing,
    /// 内核已提供 `/api/notify/tts` 官方语音接口
    Available {
        engine: String,
        local_available: bool,
        api_configured: bool,
    },
    /// 当前连接的 Soul 内核未提供官方语音接口（例如返回 404）
    Unsupported(String),
}

impl Default for PetTtsCapability {
    fn default() -> Self {
        Self::Probing
    }
}

impl PetTtsCapability {
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available { .. })
    }

    /// 供设置窗显示的中文状态描述
    pub fn summary_zh(&self) -> String {
        match self {
            Self::Probing => "正在检测 Soul 内核语音接口...".to_string(),
            Self::Available {
                engine,
                local_available,
                api_configured,
            } => {
                let mode = if engine == "api" && *api_configured {
                    "Soul 官方接口 (在线 TTS)"
                } else if *local_available {
                    "Soul 官方接口 (本机语音)"
                } else if *api_configured {
                    "Soul 官方接口 (在线 TTS)"
                } else {
                    "Soul 官方接口 (需在主设置配置语音引擎)"
                };
                format!("已就绪 · {mode}")
            }
            Self::Unsupported(reason) => format!("当前内核未提供语音接口（{reason}），已预留对接"),
        }
    }
}

/// 清洗桌宠气泡文本，使其适合送入 Soul 官方 `POST /api/notify/tts`：
/// - 剥离首部 `[act:xxx]` / `<act:xxx>` 标签；
/// - 将 `|||` 气泡分隔符与换行转为自然停顿；
/// - 去除常见 Markdown 装饰符（`*`, `` ` ``, `#`）；
/// - 截断到合理朗读长度（最多 180 字，远低于官方 500 字上限）。
pub fn sanitize_text_for_tts(raw: &str) -> String {
    let mut s = strip_leading_tag(raw).trim().to_string();
    if s.is_empty() {
        return String::new();
    }
    s = s.replace("|||", "，");
    s = s.replace('\r', "");
    s = s.replace('\n', "，");

    let mut clean = String::with_capacity(s.len());
    let mut prev_punct = false;
    for ch in s.chars() {
        if matches!(ch, '*' | '`' | '#' | '_' | '~') {
            continue;
        }
        let is_pause = matches!(ch, '，' | ',' | '。' | '；' | ';');
        if is_pause && prev_punct {
            continue;
        }
        prev_punct = is_pause;
        clean.push(ch);
    }

    let trimmed = clean.trim().trim_matches('，').trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let char_count = trimmed.chars().count();
    if char_count <= 180 {
        trimmed.to_string()
    } else {
        let head: String = trimmed.chars().take(180).collect();
        head.trim_end().to_string()
    }
}

fn strip_leading_tag(raw: &str) -> &str {
    let s = raw.trim_start();
    let (open, close) = if s.starts_with('[') {
        ('[', ']')
    } else if s.starts_with('<') {
        ('<', '>')
    } else {
        return s;
    };
    let Some(end_idx) = s.find(close) else {
        return s;
    };
    if end_idx > 24 {
        return s;
    }
    let inside = &s[open.len_utf8()..end_idx];
    let lower = inside.trim().to_ascii_lowercase();
    if lower.starts_with("act:")
        || lower.starts_with("action:")
        || lower.starts_with("mood:")
        || lower.starts_with("emote:")
    {
        s[end_idx + close.len_utf8()..].trim_start()
    } else {
        s
    }
}

/// 从 16-bit PCM WAV 中按每 40ms 提取归一化语音能量包络（`0.0..=1.0`），供播放期间驱动真实口型。
pub fn extract_wav_lip_envelope(wav_bytes: &[u8]) -> (Vec<f32>, Duration) {
    let Ok(layout) = parse_wav(wav_bytes) else {
        return (Vec::new(), Duration::ZERO);
    };
    let data = &wav_bytes[layout.data_range.clone()];
    let duration = layout.format.duration_of(data.len());
    if !layout.format.is_pcm16() || layout.format.sample_rate == 0 || layout.format.channels == 0 {
        return (Vec::new(), duration);
    }
    let ch = layout.format.channels as usize;
    let frames_per_bin = ((layout.format.sample_rate as usize) / 25).max(1); // 40ms
    let bytes_per_bin = (frames_per_bin * ch * 2).max(2);
    let mut env = Vec::with_capacity(data.len() / bytes_per_bin + 1);
    for chunk in data.chunks(bytes_per_bin) {
        let mut sum_sq = 0.0_f32;
        let mut count = 0usize;
        for pair in chunk.chunks_exact(2) {
            let s = i16::from_le_bytes([pair[0], pair[1]]) as f32 / 32768.0;
            sum_sq += s * s;
            count += 1;
        }
        if count > 0 {
            let rms = (sum_sq / count as f32).sqrt();
            // 语音 RMS 典型范围 0.02..0.28 → 映射至 0..1 口型开合能量
            let lvl = (rms.sqrt() * 2.1).clamp(0.0, 1.0);
            env.push(lvl);
        }
    }
    (env, duration)
}

/// 桌宠官方 TTS 播放器（复用 Soul `notify::player::PlaybackBackend` + `AudioCache` + 真实口型包络）
pub struct PetTtsPlayer {
    pub enabled: bool,
    pub volume: u32,
    pub capability: PetTtsCapability,
    pub synthesizing: bool,
    request_seq: u64,
    backend: PlaybackBackend,
    cache: AudioCache,
    playing_started: Option<Instant>,
    playing_duration: Duration,
    lip_envelope: Vec<f32>,
}

impl Default for PetTtsPlayer {
    fn default() -> Self {
        Self::with_backend(PlaybackBackend::System)
    }
}

impl PetTtsPlayer {
    pub fn with_backend(backend: PlaybackBackend) -> Self {
        Self {
            enabled: true,
            volume: 75,
            capability: PetTtsCapability::Probing,
            synthesizing: false,
            request_seq: 0,
            backend,
            cache: AudioCache::new(24, 12 * 1024 * 1024),
            playing_started: None,
            playing_duration: Duration::ZERO,
            lip_envelope: Vec::new(),
        }
    }

    /// 分配新的语音合成序号（自动作废此前尚未返回的旧合成请求）
    pub fn next_request_seq(&mut self) -> u64 {
        self.request_seq = self.request_seq.wrapping_add(1).max(1);
        self.request_seq
    }

    pub fn current_seq(&self) -> u64 {
        self.request_seq
    }

    /// 当前是否允许触发 Soul 官方语音合成
    pub fn can_speak(&self) -> bool {
        self.enabled && self.volume > 0 && self.capability.is_available()
    }

    /// 尝试直接从本地内存缓存重放，命中则无需再次请求网络
    #[allow(dead_code)]
    pub fn try_play_cached(&mut self, cache_key: &str) -> Option<Result<(), String>> {
        let bytes = self.cache.get(cache_key)?;
        Some(self.play_raw_wav_slice(&bytes))
    }

    /// 缓存并播放从 Soul `/api/notify/audio/<id>` 拉回的 WAV 音频
    pub fn cache_and_play(&mut self, cache_key: String, wav_bytes: Vec<u8>) -> Result<(), String> {
        let arc = Arc::new(wav_bytes);
        self.cache.insert(cache_key, Arc::clone(&arc));
        self.play_raw_wav_slice(&arc)
    }

    fn play_raw_wav_slice(&mut self, wav_bytes: &[u8]) -> Result<(), String> {
        let gain = volume_to_gain(self.volume);
        if gain <= 0.001 {
            self.stop();
            return Ok(());
        }
        let prepared = prepare_wav_for_playback(wav_bytes, gain)
            .map_err(|e| format!("音频解析失败：{}", e.message_zh()))?;
        let (env, dur) = extract_wav_lip_envelope(&prepared.bytes);
        self.backend.play(prepared.bytes)?;
        self.playing_started = Some(Instant::now());
        self.playing_duration = if dur.is_zero() {
            prepared.duration
        } else {
            dur
        };
        self.lip_envelope = env;
        Ok(())
    }

    /// 立即停止正在播放的语音并递增序号丢弃在途请求（按下 PTT、发送新消息、按取消键时调用）
    pub fn stop(&mut self) {
        self.synthesizing = false;
        self.request_seq = self.request_seq.wrapping_add(1).max(1);
        if self.playing_started.is_some() {
            self.backend.stop();
            self.playing_started = None;
            self.playing_duration = Duration::ZERO;
            self.lip_envelope.clear();
        }
    }

    pub fn is_playing(&mut self) -> bool {
        let Some(started) = self.playing_started else {
            return false;
        };
        if started.elapsed() >= self.playing_duration + Duration::from_millis(120) {
            self.playing_started = None;
            self.playing_duration = Duration::ZERO;
            self.lip_envelope.clear();
            false
        } else {
            true
        }
    }

    /// 播放期间按当前时间点查表返回真实语音口型能量（`0.0..=1.0`）；未播报时返回 `None`。
    pub fn current_lip_energy(&mut self) -> Option<f32> {
        if !self.is_playing() {
            return None;
        }
        let started = self.playing_started?;
        let ms = started.elapsed().as_millis() as usize;
        if self.lip_envelope.is_empty() {
            return Some(0.45);
        }
        let idx = (ms / 40).min(self.lip_envelope.len() - 1);
        Some(self.lip_envelope[idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice_ptt::encode_pcm16_wav;
    use std::f32::consts::TAU;

    #[test]
    fn sanitize_text_strips_action_tags_bars_and_markdown() {
        let raw = "[act:happy] **早安呀**|||今天也要加油~ `code`";
        let clean = sanitize_text_for_tts(raw);
        assert_eq!(clean, "早安呀，今天也要加油 code");

        let empty = sanitize_text_for_tts("[act:idle]   ");
        assert!(empty.is_empty());

        let long = "啊".repeat(260);
        assert_eq!(sanitize_text_for_tts(&long).chars().count(), 180);
    }

    #[test]
    fn pet_tts_player_prepares_wav_extracts_envelope_and_captures_playback() {
        // 构造 0.4s 440Hz 测试 WAV
        let mut pcm = Vec::with_capacity(6400);
        for i in 0..6400 {
            let t = i as f32 / 16_000.0;
            pcm.push((10_000.0 * (TAU * 440.0 * t).sin()) as i16);
        }
        let wav = encode_pcm16_wav(&pcm, 16_000, 1);

        let (tx, rx) = std::sync::mpsc::channel();
        let mut player = PetTtsPlayer::with_backend(PlaybackBackend::Capture(tx));
        player.capability = PetTtsCapability::Available {
            engine: "local".to_string(),
            local_available: true,
            api_configured: false,
        };
        assert!(player.can_speak());

        player
            .cache_and_play("/api/notify/audio/0123456789abcdef".to_string(), wav)
            .expect("播放应成功送入后端");
        let played = rx.try_recv().expect("Capture 通道应收到规整 WAV");
        assert_eq!(&played[0..4], b"RIFF");
        assert!(player.is_playing());
        let energy = player.current_lip_energy().expect("播放期间应有口型能量");
        assert!(energy > 0.25, "能量应明显高于静音: {energy}");

        player.stop();
        assert!(!player.is_playing());
    }
}
