// native/agent-soul-desktop/src/voice_ptt.rs
// Phase 2 + Batch 1：独立常驻桌宠按键说话（PTT）音频采集、软件麦克风增强、实时试麦监听、
// 本地抗噪 VAD 裁剪、全自定义热键接入与 Phase 3 扩展口预留。
//
// ★ 零新增 Cargo 依赖：直接复用项目已启用的 `windows-sys::Win32::Media::Audio` (WinMM waveIn)
//   与 `pet_hotkeys::KeyBinding` (GetAsyncKeyState)，稳定兼容 MinGW GNU 工具链。
// ★ 耳机优先抗噪管线：
//   16kHz / 16-bit / Mono PCM → 90Hz 一阶高通去直流/低频嗡声 → 可调软件麦克风增强 + C1 软膝点限幅
//   → 首尾键盘咔哒声抑制 → 自适应底噪 RMS VAD + 180ms Pre-roll 防吞首字 + 260ms 尾音保护
//   → 温和自动补底归一化 → 标准 WAV。

use crate::pet_hotkeys::KeyBinding;
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const PTT_SAMPLE_RATE: u32 = 16_000;
pub const PTT_CHANNELS: u16 = 1;
pub const PTT_MAX_RECORD_SEC: f32 = 30.0;
pub const MIC_GAIN_MIN: f32 = 1.0;
pub const MIC_GAIN_MAX: f32 = 8.0;
const FRAME_SAMPLES: usize = 480; // 30ms @ 16kHz

/// 软件麦克风增益倍数转换为 dB（`1.0x -> 0.0 dB`, `4.0x -> +12.0 dB`, `8.0x -> +18.1 dB`）
pub fn mic_gain_to_db(gain: f32) -> f32 {
    20.0 * gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX).log10()
}

/// 对归一化 PCM 样本（`-1.0..=1.0`）施加软件麦克风增强与 C1 软膝点限幅：
/// - `|x * gain| <= 0.70` 区间 100% 线性无失真，保留清晰人声细节；
/// - 超过 `0.70` 的突发高音量柔和压向 `±0.98`，防止削顶破音。
#[inline]
pub fn apply_mic_gain_soft_clip(sample: f32, gain: f32) -> f32 {
    let g = gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
    let x = sample * g;
    let abs_x = x.abs();
    if abs_x <= 0.70 {
        x
    } else {
        let sign = x.signum();
        let excess = abs_x - 0.70;
        sign * (0.70 + 0.28 * (excess / 0.28).tanh())
    }
}

/// 将线性 RMS（`0.0..=0.5`）映射为界面直观可视化的非线性条长度（`0.0..=1.0`），
/// 兼顾轻声耳麦（`0.003..0.02`）与高音量麦的清晰读数。
#[inline]
pub fn rms_to_meter_pos(rms: f32) -> f32 {
    (rms.max(0.0).sqrt() * 2.25).clamp(0.0, 1.0)
}

/// 语音唤醒与触发模式（Phase 2 实装 Hold / Toggle；预留 Phase 3 唤醒词热对话窗）
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceTriggerMode {
    /// 按住说话，松手识别并发送（耳机场景抗误触首选）
    PushToTalkHold,
    /// 按一下开始听，再按一下结束识别
    PushToTalkToggle,
    /// Phase 3 扩展预留：本地关键词唤醒 + 连续热对话窗口
    #[allow(dead_code)]
    WakeWordWindow {
        wake_phrase: String,
        hot_window_sec: f32,
    },
}

impl VoiceTriggerMode {
    pub fn id(&self) -> &'static str {
        match self {
            Self::PushToTalkHold => "hold",
            Self::PushToTalkToggle => "toggle",
            Self::WakeWordWindow { .. } => "wake-word",
        }
    }

    pub fn from_id(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "toggle" | "switch" => Self::PushToTalkToggle,
            _ => Self::PushToTalkHold,
        }
    }
}

/// 流式语音输出（TTS）分句器：将流式正文按中英文句末标点切分为自然语段
#[allow(dead_code)]
#[derive(Debug, Default)]
pub struct SentenceChunker {
    buf: String,
}

#[allow(dead_code)]
impl SentenceChunker {
    pub fn push_delta(&mut self, delta: &str) -> Vec<String> {
        self.buf.push_str(delta);
        let mut out = Vec::new();
        while let Some(cut) = self.find_sentence_end() {
            let chunk: String = self.buf.drain(..cut).collect();
            let trimmed = chunk.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_string());
            }
        }
        out
    }

    pub fn flush(&mut self) -> Option<String> {
        let rem = self.buf.trim().to_string();
        self.buf.clear();
        if rem.is_empty() {
            None
        } else {
            Some(rem)
        }
    }

    fn find_sentence_end(&self) -> Option<usize> {
        for (idx, ch) in self.buf.char_indices() {
            if matches!(ch, '。' | '！' | '？' | '!' | '?' | '…' | '\n') {
                return Some(idx + ch.len_utf8());
            }
        }
        None
    }
}

/// 枚举到的系统麦克风输入设备
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioInputDevice {
    pub id: u32,
    pub name: String,
}

/// 枚举 Windows 录音麦克风设备（自动保留原始名称，零额外依赖）
pub fn enumerate_input_devices() -> Vec<AudioInputDevice> {
    #[cfg(windows)]
    {
        use std::mem::{size_of, zeroed};
        use windows_sys::Win32::Media::Audio::{
            waveInGetDevCapsW, waveInGetNumDevs, WAVEINCAPSW,
        };

        let mut list = Vec::new();
        let count = unsafe { waveInGetNumDevs() };
        for id in 0..count {
            let mut caps: WAVEINCAPSW = unsafe { zeroed() };
            let rc = unsafe {
                waveInGetDevCapsW(id as usize, &mut caps, size_of::<WAVEINCAPSW>() as u32)
            };
            if rc == 0 {
                let pname = caps.szPname;
                let end = pname.iter().position(|&c| c == 0).unwrap_or(pname.len());
                let name = String::from_utf16_lossy(&pname[..end])
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    list.push(AudioInputDevice { id, name });
                }
            }
        }
        list
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// 抗噪预处理与 VAD 裁剪结果
#[derive(Debug, Clone)]
pub struct PttProcessedAudio {
    pub wav_bytes: Vec<u8>,
    pub speech_ms: u32,
    pub total_ms: u32,
    /// 应用当前麦克风增强后的峰值 RMS
    pub peak_rms: f32,
    /// 应用当前麦克风增强后的底噪 RMS
    pub noise_floor: f32,
    /// 未增强的原始人声峰值 RMS（供一键自动适配计算最佳增益倍数）
    pub raw_peak_rms: f32,
    /// 未增强的原始底噪 RMS
    pub raw_noise_floor: f32,
    pub valid: bool,
    pub reject_reason: Option<&'static str>,
}

/// 本地抗噪、软件麦克风增强与 VAD 裁剪管线：
/// 1. 一阶高通滤波 (~90Hz) 滤除直流偏置、风扇低频嗡声与喷麦底噪；
/// 2. 软件麦克风增益 (`mic_gain`: 1.0x~8.0x) + C1 软膝点限幅，避免放大小信号时削顶爆音；
/// 3. 首尾 60ms/45ms 柔和淡入淡出抑制机械按键咔哒声；
/// 4. 自适应底噪 + RMS 门限分帧 VAD（误触静默丢弃）；
/// 5. 180ms Pre-roll 防吞首字 + 260ms 尾音保护 + 温和补底归一化；
/// 6. 编码标准 16kHz 16-bit 单声道 WAV。
pub fn process_and_trim_ptt_audio(
    raw_pcm: &[i16],
    vad_threshold: f32,
    mic_gain: f32,
) -> PttProcessedAudio {
    let total_ms = ((raw_pcm.len() as u64) * 1000 / PTT_SAMPLE_RATE as u64) as u32;
    if raw_pcm.len() < (PTT_SAMPLE_RATE as usize / 5) {
        return PttProcessedAudio {
            wav_bytes: Vec::new(),
            speech_ms: 0,
            total_ms,
            peak_rms: 0.0,
            noise_floor: 0.0,
            raw_peak_rms: 0.0,
            raw_noise_floor: 0.0,
            valid: false,
            reject_reason: Some("按键时间太短（不足 0.2 秒），已忽略"),
        };
    }

    let eff_gain = mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);

    // 1. 一阶高通滤波器 y[n] = a * (y[n-1] + x[n] - x[n-1])，截止频率约 90Hz @ 16kHz
    let mut hp_raw = Vec::with_capacity(raw_pcm.len());
    let mut boosted = Vec::with_capacity(raw_pcm.len());
    let alpha = 0.965_f32;
    let mut prev_x = 0.0_f32;
    let mut prev_y = 0.0_f32;
    for &s in raw_pcm {
        let x = s as f32 / 32768.0;
        let y = (alpha * (prev_y + x - prev_x)).clamp(-1.0, 1.0);
        prev_x = x;
        prev_y = y;
        hp_raw.push(y);
        boosted.push(apply_mic_gain_soft_clip(y, eff_gain));
    }

    // 2. 首尾键盘/鼠标咔哒声软抑制（前 60ms 淡入、后 45ms 淡出）
    let head_fade = ((PTT_SAMPLE_RATE as usize) * 60 / 1000).min(boosted.len() / 4);
    for i in 0..head_fade {
        let g = (i as f32) / (head_fade.max(1) as f32);
        let w = g * g;
        hp_raw[i] *= w;
        boosted[i] *= w;
    }
    let tail_fade = ((PTT_SAMPLE_RATE as usize) * 45 / 1000).min(boosted.len() / 4);
    let len = boosted.len();
    for i in 0..tail_fade {
        let g = (i as f32) / (tail_fade.max(1) as f32);
        let w = g * g;
        hp_raw[len - 1 - i] *= w;
        boosted[len - 1 - i] *= w;
    }

    // 3. 20ms 分帧计算原始/增强双路 RMS 能量 + 自适应环境底噪估计
    let frame_len = (PTT_SAMPLE_RATE as usize) / 50; // 320 samples = 20ms
    let frame_count = boosted.len() / frame_len;
    if frame_count < 8 {
        return PttProcessedAudio {
            wav_bytes: Vec::new(),
            speech_ms: 0,
            total_ms,
            peak_rms: 0.0,
            noise_floor: 0.0,
            raw_peak_rms: 0.0,
            raw_noise_floor: 0.0,
            valid: false,
            reject_reason: Some("录音过短，已忽略"),
        };
    }

    let mut frame_rms = Vec::with_capacity(frame_count);
    let mut raw_frame_rms = Vec::with_capacity(frame_count);
    for f in 0..frame_count {
        let b_slice = &boosted[f * frame_len..(f + 1) * frame_len];
        let r_slice = &hp_raw[f * frame_len..(f + 1) * frame_len];
        let mut b_sq = 0.0_f32;
        let mut r_sq = 0.0_f32;
        for i in 0..frame_len {
            b_sq += b_slice[i] * b_slice[i];
            r_sq += r_slice[i] * r_slice[i];
        }
        frame_rms.push((b_sq / frame_len as f32).sqrt());
        raw_frame_rms.push((r_sq / frame_len as f32).sqrt());
    }

    let mut sorted_rms = frame_rms.clone();
    sorted_rms.sort_by(|a, b| a.total_cmp(b));
    let noise_idx = ((sorted_rms.len() as f32) * 0.20).floor() as usize;
    let noise_floor = sorted_rms[noise_idx.min(sorted_rms.len() - 1)];
    let peak_rms = sorted_rms.last().copied().unwrap_or(0.0);

    let mut sorted_raw = raw_frame_rms;
    sorted_raw.sort_by(|a, b| a.total_cmp(b));
    let raw_noise_floor = sorted_raw[noise_idx.min(sorted_raw.len() - 1)];
    let raw_peak_rms = sorted_raw.last().copied().unwrap_or(0.0);

    let base_thresh = vad_threshold.clamp(0.002, 0.08);
    let eff_thresh = base_thresh.max(noise_floor * 2.0).min(0.18);

    // 忽略极首/极尾各 2 帧瞬态按键冲击进行语音起止检测
    let scan_start = 2.min(frame_count.saturating_sub(1));
    let scan_end = frame_count.saturating_sub(2).max(scan_start);
    let mut active_frames = 0usize;
    let mut max_run = 0usize;
    let mut cur_run = 0usize;
    let mut first_voice: Option<usize> = None;
    let mut last_voice: Option<usize> = None;

    for (idx, &rms) in frame_rms
        .iter()
        .enumerate()
        .take(scan_end)
        .skip(scan_start)
    {
        if rms >= eff_thresh {
            active_frames += 1;
            cur_run += 1;
            max_run = max_run.max(cur_run);
            if first_voice.is_none() {
                first_voice = Some(idx);
            }
            last_voice = Some(idx);
        } else {
            cur_run = 0;
        }
    }

    let speech_ms = (active_frames * 20) as u32;
    if max_run < 2 || active_frames < 4 || peak_rms < eff_thresh * 1.05 {
        return PttProcessedAudio {
            wav_bytes: Vec::new(),
            speech_ms,
            total_ms,
            peak_rms,
            noise_floor,
            raw_peak_rms,
            raw_noise_floor,
            valid: false,
            reject_reason: Some("未检测到清晰人声（可提高麦克风增强或调低抗噪门限）"),
        };
    }

    // 4. 180ms Pre-roll（9 帧）+ 260ms Tail（13 帧）防吞首尾字
    let start_f = first_voice.unwrap_or(0).saturating_sub(9);
    let end_f = (last_voice.unwrap_or(frame_count - 1) + 14).min(frame_count);
    let trimmed = &boosted[start_f * frame_len..(end_f * frame_len).min(boosted.len())];

    // 5. 温和自动峰值归一化补底（若用户已开麦克风增强，则适当收缩后级上限防止总增益过大）
    let mut max_abs = 0.0_f32;
    for &v in trimmed {
        max_abs = max_abs.max(v.abs());
    }
    let max_auto_boost = (10.0 / eff_gain).clamp(1.6, 10.0);
    let post_gain = if max_abs > 0.004 && max_abs < 0.72 {
        (0.72 / max_abs).min(max_auto_boost)
    } else {
        1.0
    };

    let mut out_pcm = Vec::with_capacity(trimmed.len());
    for &v in trimmed {
        let s = (v * post_gain * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        out_pcm.push(s);
    }

    let wav_bytes = encode_pcm16_wav(&out_pcm, PTT_SAMPLE_RATE, PTT_CHANNELS);
    PttProcessedAudio {
        wav_bytes,
        speech_ms,
        total_ms,
        peak_rms,
        noise_floor,
        raw_peak_rms,
        raw_noise_floor,
        valid: true,
        reject_reason: None,
    }
}

/// 根据未增强的原始底噪与说话峰值，联合计算推荐的 `(mic_gain, vad_threshold)`
pub fn compute_recommended_mic_tuning(raw_noise_floor: f32, raw_peak_rms: f32) -> Option<(f32, f32)> {
    if !raw_peak_rms.is_finite() || raw_peak_rms <= 0.0005 {
        return None;
    }
    let noise = raw_noise_floor.max(0.0);
    // 目标把正常说话峰值拉到 ~0.12 RMS（既清晰易识别又远离限幅），同时限制增强后底噪 <= 0.018
    let by_peak = (0.12 / raw_peak_rms).clamp(MIC_GAIN_MIN, 6.0);
    let by_noise_cap = if noise > 0.0002 {
        (0.018 / noise).clamp(MIC_GAIN_MIN, MIC_GAIN_MAX)
    } else {
        MIC_GAIN_MAX
    };
    let raw_gain = by_peak.min(by_noise_cap).clamp(MIC_GAIN_MIN, 6.0);
    // 按 0.1 步进取整便于 UI 滑块显示整洁
    let rec_gain = (raw_gain * 10.0).round() / 10.0;

    let eff_noise = noise * rec_gain;
    let eff_peak = (raw_peak_rms * rec_gain).min(0.65);
    let rec_vad = (eff_noise * 2.3)
        .max(eff_peak * 0.20)
        .min(eff_peak * 0.55)
        .clamp(0.002, 0.045);
    let rec_vad_rounded = (rec_vad * 1000.0).round() / 1000.0;
    Some((rec_gain, rec_vad_rounded))
}

/// 将 16-bit PCM 样本编码为标准 44 字节头 RIFF/WAVE 字节流
pub fn encode_pcm16_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = sample_rate * (channels as u32) * 2;
    let block_align = channels * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes()); // 16-bit
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// 活跃中的 WinMM 麦克风采集会话句柄（支持正式录音与实时试麦监听两种模式）
struct ActiveRecorder {
    stop_flag: Arc<AtomicBool>,
    live_level_bits: Arc<AtomicU32>,
    raw_rms_bits: Arc<AtomicU32>,
    boosted_rms_bits: Arc<AtomicU32>,
    sample_count: Arc<AtomicUsize>,
    pcm_buf: Arc<Mutex<Vec<i16>>>,
    error_slot: Arc<Mutex<Option<String>>>,
    #[cfg(windows)]
    wake_event_raw: usize,
    worker: Option<JoinHandle<()>>,
}

impl ActiveRecorder {
    fn start(
        preferred_device: Option<&str>,
        repaint_ctx: Option<egui::Context>,
        mic_gain_bits: Arc<AtomicU32>,
        record_pcm: bool,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::mem::{size_of, zeroed};
            use std::ptr;
            use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
            use windows_sys::Win32::Media::Audio::{
                waveInAddBuffer, waveInClose, waveInOpen, waveInPrepareHeader, waveInReset,
                waveInStart, waveInStop, waveInUnprepareHeader, CALLBACK_EVENT, HWAVEIN,
                WAVEFORMATEX, WAVEHDR, WAVE_FORMAT_PCM, WAVE_MAPPER, WHDR_DONE,
            };
            use windows_sys::Win32::System::Threading::{
                CreateEventW, SetEvent, WaitForSingleObject,
            };

            let device_id = resolve_device_id(preferred_device).unwrap_or(WAVE_MAPPER);
            let wake_event: HANDLE = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
            if wake_event.is_null() {
                return Err("创建音频采集事件失败".to_string());
            }
            let wake_raw = wake_event as usize;

            let stop_flag = Arc::new(AtomicBool::new(false));
            let live_level_bits = Arc::new(AtomicU32::new(0));
            let raw_rms_bits = Arc::new(AtomicU32::new(0));
            let boosted_rms_bits = Arc::new(AtomicU32::new(0));
            let sample_count = Arc::new(AtomicUsize::new(0));
            let pcm_buf = Arc::new(Mutex::new(if record_pcm {
                Vec::<i16>::with_capacity((PTT_SAMPLE_RATE as usize) * 6)
            } else {
                Vec::new()
            }));
            let error_slot = Arc::new(Mutex::new(None::<String>));

            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();

            let stop_bg = Arc::clone(&stop_flag);
            let live_bg = Arc::clone(&live_level_bits);
            let raw_bg = Arc::clone(&raw_rms_bits);
            let boosted_bg = Arc::clone(&boosted_rms_bits);
            let count_bg = Arc::clone(&sample_count);
            let pcm_bg = Arc::clone(&pcm_buf);
            let err_bg = Arc::clone(&error_slot);

            let worker = thread::Builder::new()
                .name(if record_pcm {
                    "as-pet-ptt-audio".to_string()
                } else {
                    "as-pet-mic-monitor".to_string()
                })
                .spawn(move || unsafe {
                    let ev = wake_raw as HANDLE;
                    let wfx = WAVEFORMATEX {
                        wFormatTag: WAVE_FORMAT_PCM as u16,
                        nChannels: PTT_CHANNELS,
                        nSamplesPerSec: PTT_SAMPLE_RATE,
                        nAvgBytesPerSec: PTT_SAMPLE_RATE * (PTT_CHANNELS as u32) * 2,
                        nBlockAlign: PTT_CHANNELS * 2,
                        wBitsPerSample: 16,
                        cbSize: 0,
                    };

                    let mut hwi: HWAVEIN = ptr::null_mut();
                    let open_rc = waveInOpen(
                        &mut hwi,
                        device_id,
                        &wfx,
                        wake_raw,
                        0,
                        CALLBACK_EVENT,
                    );
                    if open_rc != 0 || hwi.is_null() {
                        let msg = format!("打开麦克风失败 (WinMM code={open_rc})");
                        if let Ok(mut e) = err_bg.lock() {
                            *e = Some(msg.clone());
                        }
                        let _ = ready_tx.send(Err(msg));
                        let _ = CloseHandle(ev);
                        return;
                    }

                    const NUM_BUFS: usize = 6;
                    let mut raw_bufs: Vec<Box<[i16; FRAME_SAMPLES]>> = (0..NUM_BUFS)
                        .map(|_| Box::new([0i16; FRAME_SAMPLES]))
                        .collect();
                    let mut headers: Vec<Box<WAVEHDR>> = (0..NUM_BUFS)
                        .map(|i| {
                            let mut h: WAVEHDR = zeroed();
                            h.lpData = raw_bufs[i].as_mut_ptr() as *mut u8;
                            h.dwBufferLength = (FRAME_SAMPLES * 2) as u32;
                            Box::new(h)
                        })
                        .collect();

                    for h in headers.iter_mut() {
                        let p = h.as_mut() as *mut WAVEHDR;
                        let _ = waveInPrepareHeader(hwi, p, size_of::<WAVEHDR>() as u32);
                        let _ = waveInAddBuffer(hwi, p, size_of::<WAVEHDR>() as u32);
                    }

                    let start_rc = waveInStart(hwi);
                    if start_rc != 0 {
                        let msg = format!("启动麦克风录音失败 (WinMM code={start_rc})");
                        let _ = waveInReset(hwi);
                        for h in headers.iter_mut() {
                            let _ = waveInUnprepareHeader(
                                hwi,
                                h.as_mut() as *mut WAVEHDR,
                                size_of::<WAVEHDR>() as u32,
                            );
                        }
                        let _ = waveInClose(hwi);
                        let _ = CloseHandle(ev);
                        let _ = ready_tx.send(Err(msg));
                        return;
                    }

                    let _ = ready_tx.send(Ok(()));
                    let max_samples = (PTT_SAMPLE_RATE as usize) * (PTT_MAX_RECORD_SEC as usize);
                    // 实时高通状态（与离线 VAD 管线保持一致，让试麦电平与正式识别完全吻合）
                    let mut hp_prev_x = 0.0_f32;
                    let mut hp_prev_y = 0.0_f32;
                    let hp_alpha = 0.965_f32;

                    while !stop_bg.load(Ordering::Relaxed) {
                        let _ = WaitForSingleObject(ev, 45);
                        let cur_gain = f32::from_bits(mic_gain_bits.load(Ordering::Relaxed))
                            .clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
                        let mut got_new = false;
                        for idx in 0..NUM_BUFS {
                            let h = headers[idx].as_mut();
                            if (h.dwFlags & WHDR_DONE) != 0 {
                                let n_samples = ((h.dwBytesRecorded as usize) / 2)
                                    .min(FRAME_SAMPLES);
                                if n_samples > 0 {
                                    let slice = &raw_bufs[idx][..n_samples];
                                    let mut raw_sq = 0.0_f32;
                                    let mut boosted_sq = 0.0_f32;
                                    for &s in slice {
                                        let x = s as f32 / 32768.0;
                                        let y = (hp_alpha * (hp_prev_y + x - hp_prev_x))
                                            .clamp(-1.0, 1.0);
                                        hp_prev_x = x;
                                        hp_prev_y = y;
                                        raw_sq += y * y;
                                        let by = apply_mic_gain_soft_clip(y, cur_gain);
                                        boosted_sq += by * by;
                                    }
                                    let raw_rms = (raw_sq / n_samples as f32).sqrt();
                                    let boosted_rms = (boosted_sq / n_samples as f32).sqrt();
                                    let vis = rms_to_meter_pos(boosted_rms);
                                    raw_bg.store(raw_rms.to_bits(), Ordering::Relaxed);
                                    boosted_bg.store(boosted_rms.to_bits(), Ordering::Relaxed);
                                    live_bg.store(vis.to_bits(), Ordering::Relaxed);

                                    if record_pcm {
                                        if let Ok(mut guard) = pcm_bg.lock() {
                                            let remain = max_samples.saturating_sub(guard.len());
                                            let take = n_samples.min(remain);
                                            if take > 0 {
                                                guard.extend_from_slice(&slice[..take]);
                                                count_bg.store(guard.len(), Ordering::Relaxed);
                                            }
                                            if guard.len() >= max_samples {
                                                stop_bg.store(true, Ordering::Relaxed);
                                            }
                                        }
                                    }
                                    got_new = true;
                                }
                                if !stop_bg.load(Ordering::Relaxed) {
                                    h.dwBytesRecorded = 0;
                                    let _ = waveInAddBuffer(
                                        hwi,
                                        h as *mut WAVEHDR,
                                        size_of::<WAVEHDR>() as u32,
                                    );
                                }
                            }
                        }
                        if got_new {
                            if let Some(ctx) = &repaint_ctx {
                                ctx.request_repaint();
                            }
                        }
                    }

                    let _ = waveInStop(hwi);
                    let _ = waveInReset(hwi);
                    for idx in 0..NUM_BUFS {
                        let h = headers[idx].as_mut();
                        if record_pcm && (h.dwFlags & WHDR_DONE) != 0 && h.dwBytesRecorded > 0 {
                            let n_samples =
                                ((h.dwBytesRecorded as usize) / 2).min(FRAME_SAMPLES);
                            if let Ok(mut guard) = pcm_bg.lock() {
                                let remain = max_samples.saturating_sub(guard.len());
                                let take = n_samples.min(remain);
                                if take > 0 {
                                    guard.extend_from_slice(&raw_bufs[idx][..take]);
                                    count_bg.store(guard.len(), Ordering::Relaxed);
                                }
                            }
                        }
                        let _ = waveInUnprepareHeader(
                            hwi,
                            h as *mut WAVEHDR,
                            size_of::<WAVEHDR>() as u32,
                        );
                    }
                    let _ = waveInClose(hwi);
                    let _ = CloseHandle(ev);
                    let _ = SetEvent(ptr::null_mut());
                })
                .map_err(|e| format!("启动音频线程失败: {e}"))?;

            match ready_rx.recv_timeout(Duration::from_millis(1200)) {
                Ok(Ok(())) => Ok(Self {
                    stop_flag,
                    live_level_bits,
                    raw_rms_bits,
                    boosted_rms_bits,
                    sample_count,
                    pcm_buf,
                    error_slot,
                    wake_event_raw: wake_raw,
                    worker: Some(worker),
                }),
                Ok(Err(e)) => {
                    let _ = worker.join();
                    Err(e)
                }
                Err(_) => {
                    stop_flag.store(true, Ordering::SeqCst);
                    unsafe {
                        let _ = SetEvent(wake_raw as HANDLE);
                    }
                    let _ = worker.join();
                    Err("初始化麦克风超时".to_string())
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (preferred_device, repaint_ctx, mic_gain_bits, record_pcm);
            Err("当前平台暂不支持 WinMM 麦克风采集".to_string())
        }
    }

    fn live_level(&self) -> f32 {
        f32::from_bits(self.live_level_bits.load(Ordering::Relaxed))
    }

    fn raw_rms(&self) -> f32 {
        f32::from_bits(self.raw_rms_bits.load(Ordering::Relaxed))
    }

    fn boosted_rms(&self) -> f32 {
        f32::from_bits(self.boosted_rms_bits.load(Ordering::Relaxed))
    }

    fn elapsed_audio_sec(&self) -> f32 {
        self.sample_count.load(Ordering::Relaxed) as f32 / PTT_SAMPLE_RATE as f32
    }

    fn stop_and_collect(mut self) -> Result<Vec<i16>, String> {
        self.stop_flag.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::HANDLE;
            use windows_sys::Win32::System::Threading::SetEvent;
            if self.wake_event_raw != 0 {
                unsafe {
                    let _ = SetEvent(self.wake_event_raw as HANDLE);
                }
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        if let Ok(err) = self.error_slot.lock() {
            if let Some(msg) = err.as_ref() {
                return Err(msg.clone());
            }
        }
        let samples = self
            .pcm_buf
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        Ok(samples)
    }
}

impl Drop for ActiveRecorder {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        #[cfg(windows)]
        {
            use windows_sys::Win32::Foundation::HANDLE;
            use windows_sys::Win32::System::Threading::SetEvent;
            if self.wake_event_raw != 0 {
                unsafe {
                    let _ = SetEvent(self.wake_event_raw as HANDLE);
                }
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(windows)]
fn resolve_device_id(preferred_name: Option<&str>) -> Option<u32> {
    let want = preferred_name?.trim();
    if want.is_empty() {
        return None;
    }
    let devs = enumerate_input_devices();
    if let Some(exact) = devs.iter().find(|d| d.name == want) {
        return Some(exact.id);
    }
    let lower = want.to_ascii_lowercase();
    devs.iter()
        .find(|d| d.name.to_ascii_lowercase().contains(&lower))
        .map(|d| d.id)
}

/// PTT 控制器对外发布的离散事件
#[derive(Debug)]
pub enum PttEvent {
    Started,
    Cancelled,
    AudioReady {
        wav_bytes: Vec<u8>,
        #[allow(dead_code)]
        speech_ms: u32,
        #[allow(dead_code)]
        total_ms: u32,
    },
    Ignored {
        reason: String,
    },
    Error(String),
}

/// 桌宠按键语音输入状态机（封装热键轮询、软件增益、实时试麦、录音生命周期与自动校准）
pub struct PttVoiceController {
    pub enabled: bool,
    pub hotkey: KeyBinding,
    pub cancel_key: KeyBinding,
    pub trigger_mode: VoiceTriggerMode,
    pub device_name: Option<String>,
    pub vad_threshold: f32,
    pub mic_gain: f32,
    pub auto_send: bool,
    pub transcribing: bool,
    pub last_noise_floor: f32,
    pub last_peak_rms: f32,
    pub last_raw_noise_floor: f32,
    pub last_raw_peak_rms: f32,

    mic_gain_bits: Arc<AtomicU32>,
    active_rec: Option<ActiveRecorder>,
    monitor_rec: Option<ActiveRecorder>,
    rec_started_at: Option<Instant>,
    prev_key_down: bool,
    last_toggle_at: Instant,
    smoothed_level: f32,
    smoothed_raw_rms: f32,
    smoothed_boosted_rms: f32,
    monitor_noise_est: f32,
    monitor_peak_raw: f32,
    monitor_peak_boosted: f32,
    available_devices: Vec<AudioInputDevice>,
}

impl Default for PttVoiceController {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: KeyBinding::default_ptt(),
            cancel_key: KeyBinding::default_cancel(),
            trigger_mode: VoiceTriggerMode::PushToTalkHold,
            device_name: None,
            vad_threshold: 0.006,
            mic_gain: 1.0,
            auto_send: true,
            transcribing: false,
            last_noise_floor: 0.0,
            last_peak_rms: 0.0,
            last_raw_noise_floor: 0.0,
            last_raw_peak_rms: 0.0,
            mic_gain_bits: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            active_rec: None,
            monitor_rec: None,
            rec_started_at: None,
            prev_key_down: false,
            last_toggle_at: Instant::now() - Duration::from_secs(1),
            smoothed_level: 0.0,
            smoothed_raw_rms: 0.0,
            smoothed_boosted_rms: 0.0,
            monitor_noise_est: 0.0,
            monitor_peak_raw: 0.0,
            monitor_peak_boosted: 0.0,
            available_devices: enumerate_input_devices(),
        }
    }
}

impl PttVoiceController {
    pub fn refresh_devices(&mut self) {
        self.available_devices = enumerate_input_devices();
    }

    pub fn devices(&self) -> &[AudioInputDevice] {
        &self.available_devices
    }

    pub fn is_recording(&self) -> bool {
        self.active_rec.is_some()
    }

    pub fn is_monitoring(&self) -> bool {
        self.monitor_rec.is_some()
    }

    pub fn live_level(&self) -> f32 {
        self.smoothed_level
    }

    pub fn live_raw_rms(&self) -> f32 {
        self.smoothed_raw_rms
    }

    pub fn live_boosted_rms(&self) -> f32 {
        self.smoothed_boosted_rms
    }

    pub fn monitor_peak_boosted_rms(&self) -> f32 {
        self.monitor_peak_boosted
    }

    pub fn sync_mic_gain_atomic(&self) {
        let g = self.mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
        self.mic_gain_bits.store(g.to_bits(), Ordering::Relaxed);
    }

    /// 开启本地实时试麦预览（不落盘、不发 ASR、无 30 秒截断），方便边拖增益滑块边看电平。
    pub fn start_monitor(&mut self, repaint_ctx: Option<egui::Context>) -> Result<(), String> {
        if self.active_rec.is_some() {
            return Err("正在语音录音中，请稍后再开启试麦".to_string());
        }
        self.stop_monitor();
        self.sync_mic_gain_atomic();
        let rec = ActiveRecorder::start(
            self.device_name.as_deref(),
            repaint_ctx,
            Arc::clone(&self.mic_gain_bits),
            false,
        )?;
        self.monitor_rec = Some(rec);
        self.monitor_noise_est = 0.0;
        self.monitor_peak_raw = 0.0;
        self.monitor_peak_boosted = 0.0;
        Ok(())
    }

    /// 关闭实时试麦并释放麦克风句柄
    pub fn stop_monitor(&mut self) {
        if let Some(rec) = self.monitor_rec.take() {
            let _ = rec.stop_and_collect();
        }
        if self.active_rec.is_none() {
            self.smoothed_level = 0.0;
            self.smoothed_raw_rms = 0.0;
            self.smoothed_boosted_rms = 0.0;
        }
    }

    /// 切换麦克风设备时，若正在试麦则自动无缝重连到新设备
    pub fn restart_monitor_if_active(&mut self, repaint_ctx: Option<egui::Context>) -> Result<(), String> {
        if self.is_monitoring() {
            self.start_monitor(repaint_ctx)
        } else {
            Ok(())
        }
    }

    /// 根据试麦实时统计或最近一次录音结果，计算推荐的 `(mic_gain, vad_threshold)`
    pub fn suggested_mic_tuning(&self) -> Option<(f32, f32)> {
        if self.is_monitoring() && self.monitor_peak_raw > 0.0005 {
            return compute_recommended_mic_tuning(self.monitor_noise_est, self.monitor_peak_raw);
        }
        if self.last_raw_peak_rms > 0.0005 {
            return compute_recommended_mic_tuning(
                self.last_raw_noise_floor,
                self.last_raw_peak_rms,
            );
        }
        if self.last_peak_rms > 0.001 {
            let approx_raw_peak = self.last_peak_rms / self.mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
            let approx_raw_noise =
                self.last_noise_floor / self.mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
            return compute_recommended_mic_tuning(approx_raw_noise, approx_raw_peak);
        }
        None
    }

    /// 判断实时试麦当前是否越过有效人声触发门限
    pub fn is_voice_above_threshold(&self) -> bool {
        let g = self.mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
        let eff_noise = self.monitor_noise_est * g;
        let eff_thresh = self.vad_threshold.clamp(0.002, 0.08).max(eff_noise * 2.0);
        self.smoothed_boosted_rms >= eff_thresh
    }

    pub fn recording_seconds(&self) -> f32 {
        self.rec_started_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0)
    }

    /// 每帧调用：同步增益原子值、更新实时电平、检测 PTT 热键沿并管理录音生命周期。
    pub fn poll(
        &mut self,
        dt: f32,
        suspend_hotkey: bool,
        repaint_ctx: Option<egui::Context>,
    ) -> Option<PttEvent> {
        self.sync_mic_gain_atomic();

        // 从正式录音或试麦句柄读取实时电平并平滑
        let active_source = self.active_rec.as_ref().or(self.monitor_rec.as_ref());
        let (vis_lvl, raw_rms, boosted_rms) = active_source
            .map(|r| (r.live_level(), r.raw_rms(), r.boosted_rms()))
            .unwrap_or((0.0, 0.0, 0.0));
        let k = 1.0 - (-dt.clamp(0.001, 0.1) * 18.0).exp();
        self.smoothed_level += (vis_lvl - self.smoothed_level) * k;
        self.smoothed_raw_rms += (raw_rms - self.smoothed_raw_rms) * k;
        self.smoothed_boosted_rms += (boosted_rms - self.smoothed_boosted_rms) * k;

        // 实时试麦期间维护自适应底噪估计与 4 秒慢衰减峰值（供「自动适配」一键校准）
        if self.monitor_rec.is_some() && raw_rms > 0.0 {
            if self.monitor_noise_est <= 0.0 {
                self.monitor_noise_est = raw_rms;
            } else if raw_rms < self.monitor_noise_est {
                self.monitor_noise_est += (raw_rms - self.monitor_noise_est) * 0.25;
            } else if raw_rms < self.monitor_noise_est * 2.2 {
                self.monitor_noise_est += (raw_rms - self.monitor_noise_est) * 0.02;
            }
            let peak_decay = (-dt.clamp(0.001, 0.1) * 0.25).exp();
            self.monitor_peak_raw = (self.monitor_peak_raw * peak_decay).max(raw_rms);
            self.monitor_peak_boosted = (self.monitor_peak_boosted * peak_decay).max(boosted_rms);
            if self.monitor_peak_raw > 0.0005 {
                self.last_raw_noise_floor = self.monitor_noise_est;
                self.last_raw_peak_rms = self.monitor_peak_raw;
                let g = self.mic_gain.clamp(MIC_GAIN_MIN, MIC_GAIN_MAX);
                self.last_noise_floor = self.monitor_noise_est * g;
                self.last_peak_rms = self.monitor_peak_boosted;
            }
        }

        if !self.enabled {
            self.prev_key_down = false;
            if self.active_rec.is_some() {
                self.cancel();
                return Some(PttEvent::Cancelled);
            }
            return None;
        }

        // 录音途中即使焦点在其他应用上，按自定义取消键（默认 Esc）也能立即反悔作废
        if self.active_rec.is_some() && !self.cancel_key.is_empty() && self.cancel_key.is_pressed(false)
        {
            self.cancel();
            self.prev_key_down = self.hotkey.is_pressed(false);
            return Some(PttEvent::Cancelled);
        }

        // 超时安全截停（防止 30 秒以上无限录）
        if let Some(rec) = &self.active_rec {
            if rec.elapsed_audio_sec() >= PTT_MAX_RECORD_SEC - 0.1
                || self.recording_seconds() >= PTT_MAX_RECORD_SEC
            {
                return Some(self.finish_recording());
            }
        }

        if self.hotkey.is_empty() {
            self.prev_key_down = false;
            return None;
        }

        let key_down = self.hotkey.is_pressed(false);
        let rising = key_down && !self.prev_key_down;
        let falling = !key_down && self.prev_key_down;
        self.prev_key_down = key_down;

        match self.trigger_mode {
            VoiceTriggerMode::PushToTalkHold => {
                if rising && !suspend_hotkey && !self.transcribing && self.active_rec.is_none() {
                    return Some(self.start_recording(repaint_ctx));
                }
                if falling && self.active_rec.is_some() {
                    return Some(self.finish_recording());
                }
            }
            VoiceTriggerMode::PushToTalkToggle => {
                if rising && self.last_toggle_at.elapsed() >= Duration::from_millis(260) {
                    self.last_toggle_at = Instant::now();
                    if self.active_rec.is_some() {
                        return Some(self.finish_recording());
                    } else if !suspend_hotkey && !self.transcribing {
                        return Some(self.start_recording(repaint_ctx));
                    }
                }
            }
            VoiceTriggerMode::WakeWordWindow { .. } => {}
        }

        None
    }

    pub fn start_manual(&mut self, repaint_ctx: Option<egui::Context>) -> PttEvent {
        if self.active_rec.is_some() {
            return PttEvent::Started;
        }
        self.start_recording(repaint_ctx)
    }

    pub fn stop_manual(&mut self) -> Option<PttEvent> {
        if self.active_rec.is_some() {
            Some(self.finish_recording())
        } else {
            None
        }
    }

    /// 中途作废本次录音，不发给 ASR。
    pub fn cancel(&mut self) -> bool {
        if let Some(rec) = self.active_rec.take() {
            let _ = rec.stop_and_collect();
            self.rec_started_at = None;
            self.smoothed_level = 0.0;
            true
        } else {
            false
        }
    }

    fn start_recording(&mut self, repaint_ctx: Option<egui::Context>) -> PttEvent {
        // 正式录音前先释放实时试麦句柄，避免部分声卡独占冲突
        self.stop_monitor();
        self.sync_mic_gain_atomic();
        match ActiveRecorder::start(
            self.device_name.as_deref(),
            repaint_ctx,
            Arc::clone(&self.mic_gain_bits),
            true,
        ) {
            Ok(rec) => {
                self.active_rec = Some(rec);
                self.rec_started_at = Some(Instant::now());
                self.smoothed_level = 0.05;
                PttEvent::Started
            }
            Err(e) => PttEvent::Error(e),
        }
    }

    fn finish_recording(&mut self) -> PttEvent {
        self.rec_started_at = None;
        self.smoothed_level = 0.0;
        let Some(rec) = self.active_rec.take() else {
            return PttEvent::Cancelled;
        };
        match rec.stop_and_collect() {
            Ok(pcm) => {
                let proc = process_and_trim_ptt_audio(&pcm, self.vad_threshold, self.mic_gain);
                if proc.peak_rms > 0.0 {
                    self.last_peak_rms = proc.peak_rms;
                    self.last_noise_floor = proc.noise_floor;
                    self.last_raw_peak_rms = proc.raw_peak_rms;
                    self.last_raw_noise_floor = proc.raw_noise_floor;
                }
                if proc.valid {
                    PttEvent::AudioReady {
                        wav_bytes: proc.wav_bytes,
                        speech_ms: proc.speech_ms,
                        total_ms: proc.total_ms,
                    }
                } else {
                    PttEvent::Ignored {
                        reason: proc
                            .reject_reason
                            .unwrap_or("未检测到清晰语音")
                            .to_string(),
                    }
                }
            }
            Err(e) => PttEvent::Error(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn encode_wav_writes_valid_riff_pcm_header() {
        let pcm = vec![0i16, 1200, -1200, 3000];
        let wav = encode_pcm16_wav(&pcm, 16_000, 1);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + pcm.len() * 2);
        let sr = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
        assert_eq!(sr, 16_000);
    }

    #[test]
    fn mic_gain_soft_clip_preserves_small_signals_and_limits_peaks() {
        // 小信号严格线性放大
        let small = apply_mic_gain_soft_clip(0.05, 4.0);
        assert!((small - 0.20).abs() < 1e-5);
        // 超大峰值柔和限幅到 ±0.98 以内，绝不硬削顶超过 1.0
        let loud = apply_mic_gain_soft_clip(0.60, 8.0);
        assert!(loud > 0.90 && loud <= 0.985, "软限幅输出异常: {loud}");
        let neg_loud = apply_mic_gain_soft_clip(-0.60, 8.0);
        assert!((neg_loud + loud).abs() < 1e-5);
        assert!((mic_gain_to_db(1.0) - 0.0).abs() < 1e-4);
        assert!((mic_gain_to_db(4.0) - 12.0412).abs() < 0.05);
    }

    #[test]
    fn vad_rejects_silence_and_isolated_key_click() {
        let silent = vec![12i16; 16_000];
        let r1 = process_and_trim_ptt_audio(&silent, 0.018, 1.0);
        assert!(!r1.valid);

        let mut click_only = vec![0i16; 16_000];
        for s in click_only.iter_mut().take(240) {
            *s = 22_000;
        }
        let r2 = process_and_trim_ptt_audio(&click_only, 0.018, 1.0);
        assert!(!r2.valid);
    }

    #[test]
    fn mic_gain_lifts_very_quiet_headset_above_strict_vad() {
        // 极轻声耳麦人声（amp=180, rms≈0.0038）在 1.0x 增益 + 0.015 门限下会被拦，开启 5.0x 麦克风增强后稳定通过
        let mut ultra_quiet = vec![0i16; 24_000];
        for (i, s) in ultra_quiet.iter_mut().enumerate() {
            let t = i as f32 / 16_000.0;
            if (0.3..=0.9).contains(&t) {
                *s = (180.0 * (TAU * 380.0 * t).sin()) as i16;
            }
        }
        let r_no_gain = process_and_trim_ptt_audio(&ultra_quiet, 0.015, 1.0);
        assert!(!r_no_gain.valid);

        let r_boosted = process_and_trim_ptt_audio(&ultra_quiet, 0.015, 5.0);
        assert!(
            r_boosted.valid,
            "开启 5x 软件麦克风增强后轻声应稳定通过 VAD: {:?}",
            r_boosted.reject_reason
        );
        assert!(r_boosted.peak_rms > r_boosted.raw_peak_rms * 4.5);

        // 自动校准同时给出合理增益与门限
        let (rec_gain, rec_vad) =
            compute_recommended_mic_tuning(0.0004, r_boosted.raw_peak_rms).expect("应能算出建议值");
        assert!(rec_gain >= 2.5 && rec_gain <= 6.0);
        assert!(rec_vad >= 0.002 && rec_vad <= 0.045);
    }

    #[test]
    fn vad_keeps_speech_with_preroll_and_strips_dc_hum() {
        let mut pcm = Vec::with_capacity(32_000);
        for i in 0..32_000 {
            let t = i as f32 / 16_000.0;
            let dc_and_hum = 1200.0 + 400.0 * (TAU * 30.0 * t).sin();
            let voice = if (0.6..=1.4).contains(&t) {
                7000.0 * (TAU * 440.0 * t).sin()
            } else {
                0.0
            };
            pcm.push((dc_and_hum + voice).clamp(-32768.0, 32767.0) as i16);
        }
        let res = process_and_trim_ptt_audio(&pcm, 0.018, 1.0);
        assert!(res.valid, "应识别有效语音段: {:?}", res.reject_reason);
        assert!(res.speech_ms >= 600);
        assert_eq!(&res.wav_bytes[0..4], b"RIFF");
        assert!(res.wav_bytes.len() < 56_000);
        assert!(res.wav_bytes.len() > 30_000);
    }

    #[test]
    fn sentence_chunker_splits_chinese_punctuation_for_future_tts() {
        let mut ch = SentenceChunker::default();
        assert!(ch.push_delta("今天天气").is_empty());
        let parts = ch.push_delta("不错！晚上吃什么？明天");
        assert_eq!(parts, vec!["今天天气不错！", "晚上吃什么？"]);
        assert_eq!(ch.flush().as_deref(), Some("明天"));
    }
}
