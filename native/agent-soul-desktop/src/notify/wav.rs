//! WAV（RIFF/WAVE）解析与按音量缩放。
//!
//! ★ 播放走 `PlaySoundW(SND_MEMORY)`：系统只凭 RIFF 头里写的长度去读这块内存。
//!   流式合成的 WAV（例如在线 TTS 边合成边返回）常把长度写成 0 或 0xFFFFFFFF，
//!   原样交给系统可能越界读。所以播放前一律重建一份规整的 RIFF：
//!   保留 `fmt `（以及压缩格式需要的 `fact`）块，`data` 按实际收到的字节截断并写回真实长度，其余元数据块丢弃。
//!
//! 音量：只对 16-bit PCM（单声道或双声道）逐样本乘以增益，结果钳在 i16 范围内（饱和而不回绕，防止削顶破音）；
//! 其他格式原样播放，不做缩放。

use std::ops::Range;

/// 单个 WAV 的大小上限（提示音和短句播报远小于此）。
pub const MAX_WAV_BYTES: usize = 32 * 1024 * 1024;

const WAVE_FORMAT_PCM: u16 = 0x0001;
const WAVE_FORMAT_ADPCM: u16 = 0x0002;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 0x0003;
const WAVE_FORMAT_ALAW: u16 = 0x0006;
const WAVE_FORMAT_MULAW: u16 = 0x0007;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavFormat {
    pub format_tag: u16,
    /// `WAVE_FORMAT_EXTENSIBLE` 时 SubFormat GUID 的前 16 位（即实际编码）。
    pub sub_format: Option<u16>,
    pub channels: u16,
    pub sample_rate: u32,
    /// fmt 块里的 `nAvgBytesPerSec`（写坏时为 0，用 采样率 × 块对齐 兜底）。
    pub avg_bytes_per_sec: u32,
    pub block_align: u16,
    pub bits_per_sample: u16,
}

impl WavFormat {
    /// 每秒字节数：优先用头里声明的，缺失时按 采样率 × 块对齐 估算。
    pub fn byte_rate(&self) -> u64 {
        if self.avg_bytes_per_sec > 0 {
            self.avg_bytes_per_sec as u64
        } else {
            self.sample_rate as u64 * self.block_align as u64
        }
    }

    /// 按数据长度估算播放时长（用于排队播放时等上一条放完）。
    pub fn duration_of(&self, data_bytes: usize) -> std::time::Duration {
        let rate = self.byte_rate().max(1);
        std::time::Duration::from_millis((data_bytes as u64).saturating_mul(1000) / rate)
    }

    pub fn effective_format(&self) -> u16 {
        if self.format_tag == WAVE_FORMAT_EXTENSIBLE {
            self.sub_format.unwrap_or(0)
        } else {
            self.format_tag
        }
    }

    pub fn is_pcm16(&self) -> bool {
        self.effective_format() == WAVE_FORMAT_PCM && self.bits_per_sample == 16
    }

    /// 是否按约定做逐样本音量缩放：16-bit PCM，单声道或双声道。
    pub fn supports_gain(&self) -> bool {
        self.is_pcm16() && (self.channels == 1 || self.channels == 2)
    }

    pub fn describe_zh(&self) -> String {
        let codec = match self.effective_format() {
            WAVE_FORMAT_PCM => "PCM",
            WAVE_FORMAT_IEEE_FLOAT => "浮点 PCM",
            WAVE_FORMAT_ADPCM => "ADPCM",
            WAVE_FORMAT_ALAW => "A-law",
            WAVE_FORMAT_MULAW => "mu-law",
            _ => "其他编码",
        };
        format!(
            "{codec} {} bit · {} 声道 · {} Hz",
            self.bits_per_sample, self.channels, self.sample_rate
        )
    }
}

/// 解析结果：各块在原始字节里的位置（已按实际长度截断）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WavLayout {
    pub format: WavFormat,
    pub fmt_range: Range<usize>,
    pub fact_range: Option<Range<usize>>,
    pub data_range: Range<usize>,
    /// RIFF 头里声明的 data 长度。
    pub data_declared: u64,
    /// 声明长度超出实际字节（流式 WAV 或下载不完整）。
    pub data_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WavError {
    TooLarge(usize),
    TooShort,
    NotRiff,
    NotWave,
    MissingFmt,
    BadFmt(&'static str),
    MissingData,
    EmptyData,
}

impl WavError {
    pub fn message_zh(&self) -> String {
        match self {
            Self::TooLarge(n) => format!("音频过大（{} 字节），已拒绝播放", n),
            Self::TooShort => "音频数据过短，不是有效的 WAV".to_string(),
            Self::NotRiff => "不是 RIFF 格式的 WAV 音频".to_string(),
            Self::NotWave => "RIFF 文件不是 WAVE 类型".to_string(),
            Self::MissingFmt => "WAV 缺少 fmt 块".to_string(),
            Self::BadFmt(why) => format!("WAV 的 fmt 块无效：{why}"),
            Self::MissingData => "WAV 缺少 data 块".to_string(),
            Self::EmptyData => "WAV 的 data 块为空".to_string(),
        }
    }
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn plausible_chunk_id(b: &[u8], at: usize) -> bool {
    at + 8 <= b.len() && b[at..at + 4].iter().all(|c| (0x20..=0x7E).contains(c))
}

pub fn parse_wav(bytes: &[u8]) -> Result<WavLayout, WavError> {
    if bytes.len() > MAX_WAV_BYTES {
        return Err(WavError::TooLarge(bytes.len()));
    }
    if bytes.len() < 12 {
        return Err(WavError::TooShort);
    }
    if &bytes[0..4] != b"RIFF" {
        return Err(WavError::NotRiff);
    }
    if &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWave);
    }

    let mut fmt: Option<Range<usize>> = None;
    let mut fact: Option<Range<usize>> = None;
    let mut data: Option<(Range<usize>, u64, bool)> = None;

    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let declared = u32_at(bytes, pos + 4) as u64;
        let body_start = pos + 8;
        let available = (bytes.len() - body_start) as u64;
        let body_len = declared.min(available) as usize;
        let body = body_start..body_start + body_len;
        match id {
            b"fmt " if fmt.is_none() => fmt = Some(body),
            b"fact" if fact.is_none() => fact = Some(body),
            b"data" if data.is_none() => data = Some((body, declared, declared > available)),
            _ => {}
        }
        // ★ 规范要求奇数长度的块后补 1 个填充字节；个别写入器漏补，
        //   这时按补齐位置找不到合法块头、而不补齐的位置能找到，就按不补齐继续。
        let unpadded = body_start as u64 + declared;
        let mut next = unpadded + (declared & 1);
        if declared & 1 == 1
            && next < bytes.len() as u64
            && !plausible_chunk_id(bytes, next as usize)
            && plausible_chunk_id(bytes, unpadded as usize)
        {
            next = unpadded;
        }
        if next > bytes.len() as u64 {
            break;
        }
        pos = next as usize;
    }

    let fmt_range = fmt.ok_or(WavError::MissingFmt)?;
    let format = parse_fmt(&bytes[fmt_range.clone()])?;
    let (data_range, data_declared, data_truncated) = data.ok_or(WavError::MissingData)?;
    if data_range.is_empty() {
        return Err(WavError::EmptyData);
    }
    Ok(WavLayout {
        format,
        fmt_range,
        fact_range: fact,
        data_range,
        data_declared,
        data_truncated,
    })
}

fn parse_fmt(b: &[u8]) -> Result<WavFormat, WavError> {
    if b.len() < 16 {
        return Err(WavError::BadFmt("fmt 块不足 16 字节"));
    }
    let format_tag = u16_at(b, 0);
    let channels = u16_at(b, 2);
    let sample_rate = u32_at(b, 4);
    let avg_bytes_per_sec = u32_at(b, 8);
    let block_align = u16_at(b, 12);
    let bits_per_sample = u16_at(b, 14);
    if channels == 0 {
        return Err(WavError::BadFmt("声道数为 0"));
    }
    if sample_rate == 0 {
        return Err(WavError::BadFmt("采样率为 0"));
    }
    if block_align == 0 {
        return Err(WavError::BadFmt("块对齐为 0"));
    }
    // WAVEFORMATEXTENSIBLE：cbSize(16) + Samples(18) + ChannelMask(20) + SubFormat GUID(24..40)
    let sub_format = if format_tag == WAVE_FORMAT_EXTENSIBLE && b.len() >= 26 {
        Some(u16_at(b, 24))
    } else {
        None
    };
    Ok(WavFormat {
        format_tag,
        sub_format,
        channels,
        sample_rate,
        avg_bytes_per_sec,
        block_align,
        bits_per_sample,
    })
}

/// 规整并（按需）缩放后的可播放 WAV。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedWav {
    pub bytes: Vec<u8>,
    pub format: WavFormat,
    /// 是否按增益做了逐样本缩放。
    pub scaled: bool,
    /// 缩放后被钳位的样本数。
    pub clipped_samples: usize,
    pub data_truncated: bool,
    /// 按实际数据长度估算的播放时长。
    pub duration: std::time::Duration,
}

/// 音量 0–100 → 线性增益 0.0–1.0（按约定 `volume / 100`）。
pub fn volume_to_gain(volume: u32) -> f32 {
    volume.min(100) as f32 / 100.0
}

fn sanitize_gain(gain: f32) -> f32 {
    if gain.is_finite() && gain > 0.0 {
        gain
    } else {
        0.0
    }
}

fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// 重建规整的 WAV，并对 16-bit PCM 单 / 双声道按 `gain` 缩放；其他格式不缩放。
pub fn prepare_wav_for_playback(src: &[u8], gain: f32) -> Result<PreparedWav, WavError> {
    let layout = parse_wav(src)?;
    let fmt_body = &src[layout.fmt_range.clone()];
    let data_body = &src[layout.data_range.clone()];
    let fact_body = layout.fact_range.clone().map(|r| &src[r]);

    let mut out = Vec::with_capacity(
        12 + 8
            + fmt_body.len()
            + 1
            + fact_body.map_or(0, |f| 9 + f.len())
            + 8
            + data_body.len()
            + 1,
    );
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(b"WAVE");
    push_chunk(&mut out, b"fmt ", fmt_body);
    if let Some(f) = fact_body {
        push_chunk(&mut out, b"fact", f);
    }
    let data_start = out.len() + 8;
    push_chunk(&mut out, b"data", data_body);
    let riff_len = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff_len.to_le_bytes());

    let g = sanitize_gain(gain);
    let mut scaled = false;
    let mut clipped_samples = 0;
    if layout.format.supports_gain() && (g - 1.0).abs() > 1e-6 {
        clipped_samples =
            scale_pcm16_in_place(&mut out[data_start..data_start + data_body.len()], g);
        scaled = true;
    }
    Ok(PreparedWav {
        bytes: out,
        format: layout.format,
        scaled,
        clipped_samples,
        data_truncated: layout.data_truncated,
        duration: layout.format.duration_of(data_body.len()),
    })
}

/// 16-bit 小端 PCM 逐样本乘以增益，四舍五入后钳在 `[-32768, 32767]`；返回被钳位的样本数。
/// 末尾不足 2 字节的残余字节保持原样。
pub fn scale_pcm16_in_place(data: &mut [u8], gain: f32) -> usize {
    let g = sanitize_gain(gain);
    let mut clipped = 0;
    for pair in data.chunks_exact_mut(2) {
        let s = i16::from_le_bytes([pair[0], pair[1]]) as f32;
        let v = (s * g).round();
        let c = v.clamp(i16::MIN as f32, i16::MAX as f32);
        if c != v {
            clipped += 1;
        }
        pair.copy_from_slice(&(c as i16).to_le_bytes());
    }
    clipped
}
