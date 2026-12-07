//! 纯 Rust Clean-room 标准 Adobe PSD v1 (8-bit RGB/RGBA) 双向无损读写器，
//! 以及 16 层标准解剖学演示角色合成器。
//!
//! 严格遵循 Adobe Photoshop File Formats Specification (Version 1)：
//! - 读取：支持负 `layerCount`、Pascal 4B 对齐、`luni` UTF-16BE 中文/日文/韩文名、
//!   `lyid` 稳定 ID、`lsct`/`lsdk` 文件夹组逆序栈重建、`clipping == 1`、`blend_mode`、
//!   Raw(0) 与 PackBits RLE(1)（正确跳过 `-128` no-op）、Straight Alpha 保真，
//!   无有效图层时回退解析 Section 5 合并图像。
//! - 写出：标准 8-bit RGB PSD（Header 3 通道对齐 Section 5 白底合并图，Section 4 每图层完整
//!   R/G/B/A 4 通道 Straight Alpha 保真），PackBits RLE 压缩遇超宽行自动回退 Raw，
//!   完整写出文件夹 `lsct` 边界/头、`luni`、`lyid`、`clipping`、Layer Info 2B 偶数对齐。

use std::collections::HashMap;

use crate::ir::BlendMode;
use crate::{Result, RigError};

/// PSD 单边最大允许尺寸（像素）
pub const MAX_PSD_DIMENSION: u32 = 16384;
/// PSD 允许解析/导出的最大图层记录数
pub const MAX_PSD_LAYER_COUNT: usize = 512;
/// PSD Header 允许的最大通道数（至少为 3）
pub const MAX_PSD_HEADER_CHANNELS: u16 = 16;
/// 单图层允许的最大通道数
pub const MAX_PSD_CHANNELS_PER_LAYER: usize = 16;
/// 单份 PSD 全部图层累计最大像素预算（64M 像素 ≈ 256 MiB RGBA）
pub const MAX_PSD_TOTAL_PIXELS: usize = 64_000_000;

#[derive(Debug, Clone)]
pub struct PsdLayer {
    pub name: String,
    pub folder_path: Vec<String>,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub opacity: u8,
    pub visible: bool,
    pub clipping: bool,
    pub blend_mode: BlendMode,
    pub raw_blend_key: [u8; 4],
    pub layer_id: Option<u32>,
    /// Straight RGBA8 (`width * height * 4`)
    pub rgba: Vec<u8>,
}

impl PsdLayer {
    pub fn right(&self) -> i32 {
        self.left.saturating_add_unsigned(self.width)
    }

    pub fn bottom(&self) -> i32 {
        self.top.saturating_add_unsigned(self.height)
    }

    pub fn bounds(&self) -> [i32; 4] {
        [self.left, self.top, self.right(), self.bottom()]
    }

    /// 计算非透明像素的紧致画布坐标包围盒与质心 `(min_x, min_y, max_x, max_y, cx, cy, count)`
    pub fn alpha_stats(&self) -> Option<(f32, f32, f32, f32, f32, f32, usize)> {
        let w = self.width as usize;
        let h = self.height as usize;
        let needed = w.checked_mul(h)?.checked_mul(4)?;
        if needed == 0 || self.rgba.len() < needed {
            return None;
        }
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        let mut weight_sum = 0.0f64;
        let mut count = 0usize;

        for y in 0..h {
            let row_base = y * w;
            for x in 0..w {
                let a = self.rgba[(row_base + x) * 4 + 3];
                if a > 0 {
                    let gx = self.left as f32 + x as f32 + 0.5;
                    let gy = self.top as f32 + y as f32 + 0.5;
                    min_x = min_x.min(self.left as f32 + x as f32);
                    min_y = min_y.min(self.top as f32 + y as f32);
                    max_x = max_x.max(self.left as f32 + x as f32 + 1.0);
                    max_y = max_y.max(self.top as f32 + y as f32 + 1.0);
                    let wt = a as f64 / 255.0;
                    sum_x += gx as f64 * wt;
                    sum_y += gy as f64 * wt;
                    weight_sum += wt;
                    count += 1;
                }
            }
        }
        if count == 0 || weight_sum <= 0.0 {
            None
        } else {
            Some((
                min_x,
                min_y,
                max_x,
                max_y,
                (sum_x / weight_sum) as f32,
                (sum_y / weight_sum) as f32,
                count,
            ))
        }
    }
}

#[derive(Debug, Clone)]
pub struct PsdDocument {
    pub width: u32,
    pub height: u32,
    /// 自底向上的有效绘图图层列表（不含文件夹标记层）
    pub layers: Vec<PsdLayer>,
}

// ============================================================================
// 字节读取游标
// ============================================================================

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    fn read_bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(|| {
            RigError::Psd(format!(
                "offset overflow at {} while reading {} bytes",
                self.pos, n
            ))
        })?;
        if end > self.data.len() {
            return Err(RigError::Psd(format!(
                "unexpected EOF at offset {} (need {} bytes, remaining {})",
                self.pos,
                n,
                self.remaining()
            )));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn skip(&mut self, n: usize) -> Result<()> {
        let _ = self.read_bytes(n)?;
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8> {
        Ok(self.read_bytes(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn read_i16(&mut self) -> Result<i16> {
        let b = self.read_bytes(2)?;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_i32(&mut self) -> Result<i32> {
        let b = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_fourcc(&mut self) -> Result<[u8; 4]> {
        let b = self.read_bytes(4)?;
        Ok([b[0], b[1], b[2], b[3]])
    }
}

fn blend_mode_from_psd_key(key: [u8; 4]) -> BlendMode {
    match &key {
        b"mul " | b"idiv" | b"lbrn" | b"dkCl" => BlendMode::Multiply,
        b"scrn" => BlendMode::Screen,
        b"lddg" | b"add " | b"div " | b"lite" => BlendMode::Add,
        _ => BlendMode::Normal,
    }
}

pub fn psd_key_from_blend_mode(mode: BlendMode) -> [u8; 4] {
    match mode {
        BlendMode::Normal => *b"norm",
        BlendMode::Add => *b"lddg",
        BlendMode::Multiply => *b"mul ",
        BlendMode::Screen => *b"scrn",
    }
}

// ============================================================================
// PackBits RLE 编解码
// ============================================================================

/// 解码单行 PackBits RLE，严格跳过 `-128` no-op，输出长度为 `expected_len`。
fn decode_packbits_row(src: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(expected_len);
    let mut i = 0usize;
    while i < src.len() && out.len() < expected_len {
        let header = src[i] as i8;
        i += 1;
        if header >= 0 {
            let count = (header as usize) + 1;
            if i + count > src.len() {
                return Err(RigError::Psd(format!(
                    "PackBits literal overrun: need {count} bytes, remaining {}",
                    src.len().saturating_sub(i)
                )));
            }
            let take = count.min(expected_len - out.len());
            out.extend_from_slice(&src[i..i + take]);
            i += count;
        } else if header == -128 {
            // Adobe PackBits 规范：-128 (0x80) 为无操作 no-op，直接跳过
            continue;
        } else {
            let count = (1i32 - header as i32) as usize;
            if i >= src.len() {
                return Err(RigError::Psd("PackBits repeat missing value byte".into()));
            }
            let val = src[i];
            i += 1;
            let take = count.min(expected_len - out.len());
            out.resize(out.len() + take, val);
        }
    }
    if out.len() < expected_len {
        out.resize(expected_len, 0);
    }
    Ok(out)
}

/// 编码单行 PackBits RLE
fn encode_packbits_row(row: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(row.len() + row.len() / 64 + 4);
    let n = row.len();
    let mut i = 0usize;
    while i < n {
        // 检测连续相同字节（至少 3 字节才跑 repeat，2 字节归并入 literal 更紧凑）
        let mut run = 1usize;
        while i + run < n && run < 128 && row[i + run] == row[i] {
            run += 1;
        }
        if run >= 3 {
            let hdr = (1i32 - run as i32) as i8 as u8;
            out.push(hdr);
            out.push(row[i]);
            i += run;
        } else {
            let lit_start = i;
            let mut lit_len = 0usize;
            while i < n && lit_len < 128 {
                let mut ahead = 1usize;
                while i + ahead < n && ahead < 3 && row[i + ahead] == row[i] {
                    ahead += 1;
                }
                if ahead >= 3 && lit_len > 0 {
                    break;
                }
                i += 1;
                lit_len += 1;
            }
            out.push((lit_len - 1) as u8);
            out.extend_from_slice(&row[lit_start..lit_start + lit_len]);
        }
    }
    out
}

/// 解码单通道（Raw=0 或 PackBits RLE=1）
fn decode_single_channel(data: &[u8], width: usize, height: usize) -> Result<Vec<u8>> {
    let expected = width
        .checked_mul(height)
        .ok_or_else(|| RigError::Psd("channel pixel count overflow".into()))?;
    if expected == 0 {
        return Ok(Vec::new());
    }
    if expected > MAX_PSD_TOTAL_PIXELS {
        return Err(RigError::Psd(format!(
            "channel pixel count {expected} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
        )));
    }
    let mut cur = Cursor::new(data);
    let compression = cur.read_u16()?;
    match compression {
        0 => {
            let raw = cur.read_bytes(expected)?;
            Ok(raw.to_vec())
        }
        1 => {
            let mut row_counts = Vec::with_capacity(height.min(cur.remaining() / 2));
            for _ in 0..height {
                row_counts.push(cur.read_u16()? as usize);
            }
            let mut out = Vec::with_capacity(expected);
            for &rc in &row_counts {
                let row_data = cur.read_bytes(rc)?;
                let decoded = decode_packbits_row(row_data, width)?;
                out.extend_from_slice(&decoded);
            }
            Ok(out)
        }
        other => Err(RigError::Psd(format!(
            "unsupported PSD channel compression {other} (only Raw=0 and PackBits=1 supported)"
        ))),
    }
}

/// 编码单通道：优先 PackBits RLE；若任一行超 `u16::MAX` 或 RLE 不比 Raw 更小，则回退 Raw (`0`)。
fn encode_single_channel(pixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let expected = width * height;
    if expected == 0 {
        return vec![0u8, 0u8]; // Raw compression header only
    }

    let mut rle_rows: Vec<Vec<u8>> = Vec::with_capacity(height);
    let mut total_rle_bytes = 2 + height * 2;
    let mut can_rle = true;

    for y in 0..height {
        let row = &pixels[y * width..(y + 1) * width];
        let enc = encode_packbits_row(row);
        if enc.len() > u16::MAX as usize {
            can_rle = false;
            break;
        }
        total_rle_bytes += enc.len();
        rle_rows.push(enc);
    }

    let raw_total = 2 + expected;
    if can_rle && total_rle_bytes < raw_total {
        let mut out = Vec::with_capacity(total_rle_bytes);
        out.extend_from_slice(&1u16.to_be_bytes());
        for r in &rle_rows {
            out.extend_from_slice(&(r.len() as u16).to_be_bytes());
        }
        for r in &rle_rows {
            out.extend_from_slice(r);
        }
        out
    } else {
        let mut out = Vec::with_capacity(raw_total);
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(&pixels[..expected]);
        out
    }
}

// ============================================================================
// PSD 读取实现
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct RawMaskInfo {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    default_color: u8,
    flags: u8,
    density: u8,
}

impl RawMaskInfo {
    fn dims(self) -> Result<(usize, usize)> {
        let w_i64 = (self.right as i64) - (self.left as i64);
        let h_i64 = (self.bottom as i64) - (self.top as i64);
        if w_i64 > MAX_PSD_DIMENSION as i64 || h_i64 > MAX_PSD_DIMENSION as i64 {
            return Err(RigError::Psd(format!(
                "PSD mask dimensions {w_i64}x{h_i64} exceed limit {MAX_PSD_DIMENSION}"
            )));
        }
        Ok((w_i64.max(0) as usize, h_i64.max(0) as usize))
    }
}

#[derive(Debug)]
struct RawLayerRecord {
    top: i32,
    left: i32,
    bottom: i32,
    right: i32,
    channels: Vec<(i16, usize)>,
    blend_key: [u8; 4],
    opacity: u8,
    clipping: bool,
    visible: bool,
    name: String,
    layer_id: Option<u32>,
    /// `lsct` / `lsdk` section divider type:
    /// `1` = open folder, `2` = closed folder, `3` = bounding section divider
    section_type: Option<u32>,
    /// 通道 `-2`（User Supplied Layer Mask）元数据
    user_mask: Option<RawMaskInfo>,
    /// 通道 `-3`（Real User Supplied Layer Mask，栅格+矢量合并）元数据
    real_mask: Option<RawMaskInfo>,
}

/// 解析标准 8-bit RGB/RGBA PSD v1 字节流。
pub fn read_psd(bytes: &[u8]) -> Result<PsdDocument> {
    let mut cur = Cursor::new(bytes);

    // ---- Section 1: File Header (26 bytes) ----
    let sig = cur.read_fourcc()?;
    if &sig != b"8BPS" {
        return Err(RigError::Psd(format!("invalid PSD signature: {sig:?}")));
    }
    let version = cur.read_u16()?;
    if version != 1 {
        return Err(RigError::Psd(format!(
            "unsupported PSD version {version} (only PSD v1 is supported)"
        )));
    }
    cur.skip(6)?; // reserved
    let header_channels = cur.read_u16()?;
    let canvas_height = cur.read_u32()?;
    let canvas_width = cur.read_u32()?;
    let depth = cur.read_u16()?;
    let color_mode = cur.read_u16()?;

    if depth != 8 {
        return Err(RigError::Psd(format!(
            "unsupported PSD bit depth {depth} (only 8-bit supported)"
        )));
    }
    if color_mode != 3 {
        return Err(RigError::Psd(format!(
            "unsupported PSD color mode {color_mode} (only RGB=3 supported)"
        )));
    }
    if !(3..=MAX_PSD_HEADER_CHANNELS).contains(&header_channels) {
        return Err(RigError::Psd(format!(
            "unsupported PSD channel count {header_channels} (must be 3..={MAX_PSD_HEADER_CHANNELS})"
        )));
    }
    if canvas_width == 0
        || canvas_height == 0
        || canvas_width > MAX_PSD_DIMENSION
        || canvas_height > MAX_PSD_DIMENSION
    {
        return Err(RigError::Psd(format!(
            "invalid PSD canvas size {canvas_width}x{canvas_height} (limit {MAX_PSD_DIMENSION})"
        )));
    }
    let canvas_pixels = (canvas_width as usize)
        .checked_mul(canvas_height as usize)
        .ok_or_else(|| RigError::Psd("PSD canvas pixel count overflow".into()))?;
    if canvas_pixels > MAX_PSD_TOTAL_PIXELS {
        return Err(RigError::Psd(format!(
            "PSD canvas pixel count {canvas_pixels} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
        )));
    }

    // ---- Section 2: Color Mode Data ----
    let color_mode_len = cur.read_u32()? as usize;
    cur.skip(color_mode_len)?;

    // ---- Section 3: Image Resources ----
    let img_res_len = cur.read_u32()? as usize;
    cur.skip(img_res_len)?;

    // ---- Section 4: Layer and Mask Information ----
    let layer_mask_section_len = cur.read_u32()? as usize;
    let section4_end = cur
        .pos
        .checked_add(layer_mask_section_len)
        .ok_or_else(|| RigError::Psd("Layer and Mask section length overflow".into()))?;
    if section4_end > bytes.len() {
        return Err(RigError::Psd("Layer and Mask section exceeds file length".into()));
    }

    let mut parsed_layers: Vec<PsdLayer> = Vec::new();

    if layer_mask_section_len >= 4 {
        let layer_info_len = cur.read_u32()? as usize;
        if layer_info_len > 0 {
            let layer_info_end = cur
                .pos
                .checked_add(layer_info_len)
                .ok_or_else(|| RigError::Psd("layer_info_len overflow".into()))?
                .min(section4_end);
            let raw_layer_count = cur.read_i16()?;
            let layer_count = raw_layer_count.unsigned_abs() as usize;
            if layer_count > MAX_PSD_LAYER_COUNT {
                return Err(RigError::Psd(format!(
                    "PSD layer count {layer_count} exceeds limit {MAX_PSD_LAYER_COUNT}"
                )));
            }

            let mut records = Vec::with_capacity(layer_count.min(cur.remaining() / 34));
            for _ in 0..layer_count {
                let top = cur.read_i32()?;
                let left = cur.read_i32()?;
                let bottom = cur.read_i32()?;
                let right = cur.read_i32()?;

                // 使用 i64 计算图层宽高差值，杜绝 i32 减法溢出
                let w_i64 = (right as i64) - (left as i64);
                let h_i64 = (bottom as i64) - (top as i64);
                if w_i64 > MAX_PSD_DIMENSION as i64 || h_i64 > MAX_PSD_DIMENSION as i64 {
                    return Err(RigError::Psd(format!(
                        "PSD layer dimensions {w_i64}x{h_i64} exceed limit {MAX_PSD_DIMENSION}"
                    )));
                }

                let ch_count = cur.read_u16()? as usize;
                if ch_count > MAX_PSD_CHANNELS_PER_LAYER {
                    return Err(RigError::Psd(format!(
                        "PSD layer channel count {ch_count} exceeds limit {MAX_PSD_CHANNELS_PER_LAYER}"
                    )));
                }
                let mut channels = Vec::with_capacity(ch_count.min(cur.remaining() / 6));
                for _ in 0..ch_count {
                    let ch_id = cur.read_i16()?;
                    let ch_len = cur.read_u32()? as usize;
                    channels.push((ch_id, ch_len));
                }

                let blend_sig = cur.read_fourcc()?;
                if &blend_sig != b"8BIM" {
                    return Err(RigError::Psd(format!(
                        "invalid layer blend signature: {blend_sig:?}"
                    )));
                }
                let blend_key = cur.read_fourcc()?;
                let opacity = cur.read_u8()?;
                let clipping = cur.read_u8()? == 1;
                let flags = cur.read_u8()?;
                let visible = (flags & 0x02) == 0;
                let _filler = cur.read_u8()?;

                let extra_len = cur.read_u32()? as usize;
                let extra_end = cur
                    .pos
                    .checked_add(extra_len)
                    .ok_or_else(|| RigError::Psd("layer extra_len overflow".into()))?;
                if extra_end > layer_info_end {
                    return Err(RigError::Psd("layer extra data exceeds layer info".into()));
                }
                // 先切出隔离的 extra 字节片并构造独立子 Cursor，彻底防子字段越界污染主游标
                let extra_slice = cur.read_bytes(extra_len)?;
                let mut ecur = Cursor::new(extra_slice);

                // Layer mask data（完整解析 mask_len = 0 / 20 / 36+ 与可选参数块，隔离游标防越界）
                let mask_len = ecur.read_u32()? as usize;
                let mask_slice = ecur.read_bytes(mask_len)?;
                let mut user_mask: Option<RawMaskInfo> = None;
                let mut real_mask: Option<RawMaskInfo> = None;
                if mask_len >= 20 {
                    let mut mcur = Cursor::new(mask_slice);
                    let m_top = mcur.read_i32()?;
                    let m_left = mcur.read_i32()?;
                    let m_bottom = mcur.read_i32()?;
                    let m_right = mcur.read_i32()?;
                    let m_default_color = mcur.read_u8()?;
                    let m_flags = mcur.read_u8()?;
                    let mut user_density = 255u8;
                    let mut real_density = 255u8;

                    if mask_len == 20 {
                        mcur.skip(2)?;
                    } else {
                        if (m_flags & 0x10) != 0 && mcur.remaining() >= 1 {
                            let param_flags = mcur.read_u8()?;
                            if (param_flags & 0x01) != 0 && mcur.remaining() >= 1 {
                                user_density = mcur.read_u8()?;
                            }
                            if (param_flags & 0x02) != 0 && mcur.remaining() >= 8 {
                                mcur.skip(8)?;
                            }
                            if (param_flags & 0x04) != 0 && mcur.remaining() >= 1 {
                                real_density = mcur.read_u8()?;
                            }
                            if (param_flags & 0x08) != 0 && mcur.remaining() >= 8 {
                                mcur.skip(8)?;
                            }
                        }
                        if mcur.remaining() >= 18 {
                            let r_flags = mcur.read_u8()?;
                            let r_default_color = mcur.read_u8()?;
                            let r_top = mcur.read_i32()?;
                            let r_left = mcur.read_i32()?;
                            let r_bottom = mcur.read_i32()?;
                            let r_right = mcur.read_i32()?;
                            let rm = RawMaskInfo {
                                top: r_top,
                                left: r_left,
                                bottom: r_bottom,
                                right: r_right,
                                default_color: r_default_color,
                                flags: r_flags,
                                density: real_density,
                            };
                            let _ = rm.dims()?;
                            real_mask = Some(rm);
                        }
                    }
                    let um = RawMaskInfo {
                        top: m_top,
                        left: m_left,
                        bottom: m_bottom,
                        right: m_right,
                        default_color: m_default_color,
                        flags: m_flags,
                        density: user_density,
                    };
                    let _ = um.dims()?;
                    user_mask = Some(um);
                }

                // Layer blending ranges
                let ranges_len = ecur.read_u32()? as usize;
                ecur.skip(ranges_len)?;

                // Layer name: Pascal string padded to multiple of 4 bytes (including len byte)
                let pascal_len = ecur.read_u8()? as usize;
                let pascal_bytes = ecur.read_bytes(pascal_len)?;
                let mut name = String::from_utf8_lossy(pascal_bytes).into_owned();
                let total_pascal = 1 + pascal_len;
                let pad = (4 - (total_pascal % 4)) % 4;
                ecur.skip(pad)?;

                let mut layer_id: Option<u32> = None;
                let mut section_type: Option<u32> = None;

                // Additional Layer Information tagged blocks（完全在 ecur 隔离边界内解析）
                while ecur.remaining() >= 12 {
                    let tag_sig = ecur.read_fourcc()?;
                    if &tag_sig != b"8BIM" && &tag_sig != b"8B64" {
                        // 容错：有些工具在 block 间写入 2B 对齐填充
                        ecur.pos -= 4;
                        if ecur.remaining() >= 2 {
                            ecur.pos += 2;
                            continue;
                        }
                        break;
                    }
                    let key = ecur.read_fourcc()?;
                    let data_len = ecur.read_u32()? as usize;
                    if data_len > ecur.remaining() {
                        break;
                    }
                    let payload = ecur.read_bytes(data_len)?;
                    match &key {
                        b"luni" if payload.len() >= 4 => {
                            let char_count = u32::from_be_bytes([
                                payload[0], payload[1], payload[2], payload[3],
                            ]) as usize;
                            let byte_needed = char_count
                                .checked_mul(2)
                                .and_then(|v| v.checked_add(4));
                            if byte_needed.is_some_and(|bn| bn <= payload.len()) {
                                let mut utf16 = Vec::with_capacity(char_count);
                                for idx in 0..char_count {
                                    let off = 4 + idx * 2;
                                    utf16.push(u16::from_be_bytes([
                                        payload[off],
                                        payload[off + 1],
                                    ]));
                                }
                                let decoded = String::from_utf16_lossy(&utf16);
                                let trimmed = decoded.trim_end_matches('\0');
                                if !trimmed.is_empty() {
                                    name = trimmed.to_string();
                                }
                            }
                        }
                        b"lyid" if payload.len() >= 4 => {
                            layer_id = Some(u32::from_be_bytes([
                                payload[0], payload[1], payload[2], payload[3],
                            ]));
                        }
                        b"lsct" | b"lsdk" if payload.len() >= 4 => {
                            section_type = Some(u32::from_be_bytes([
                                payload[0], payload[1], payload[2], payload[3],
                            ]));
                        }
                        _ => {}
                    }
                    // 对齐至偶数边界（Photoshop tagged block padding）
                    if data_len % 2 == 1 && ecur.remaining() > 0 {
                        ecur.pos += 1;
                    }
                }

                records.push(RawLayerRecord {
                    top,
                    left,
                    bottom,
                    right,
                    channels,
                    blend_key,
                    opacity,
                    clipping,
                    visible,
                    name,
                    layer_id,
                    section_type,
                    user_mask,
                    real_mask,
                });
            }

            // 读取紧跟在所有 Layer Records 之后的 Channel Image Data（全程受总像素预算保护）
            let mut total_pixels: usize = 0;
            let mut layer_channel_pixels: Vec<Vec<(i16, Vec<u8>)>> =
                Vec::with_capacity(records.len());
            for rec in &records {
                let w = ((rec.right as i64) - (rec.left as i64)).max(0) as usize;
                let h = ((rec.bottom as i64) - (rec.top as i64)).max(0) as usize;
                let layer_px = w
                    .checked_mul(h)
                    .ok_or_else(|| RigError::Psd("layer pixel count overflow".into()))?;
                total_pixels = total_pixels
                    .checked_add(layer_px)
                    .ok_or_else(|| RigError::Psd("total PSD pixel count overflow".into()))?;
                if total_pixels > MAX_PSD_TOTAL_PIXELS {
                    return Err(RigError::Psd(format!(
                        "total PSD layer pixels {total_pixels} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
                    )));
                }
                let mut ch_list = Vec::with_capacity(rec.channels.len());
                for &(ch_id, ch_len) in &rec.channels {
                    let ch_bytes = cur.read_bytes(ch_len)?;
                    // 解码 RGBA 通道（0=R, 1=G, 2=B, -1=A）与用户图层蒙版通道（-2=UserMask, -3=RealUserMask）
                    if matches!(ch_id, 0 | 1 | 2 | -1) && w > 0 && h > 0 {
                        let decoded = decode_single_channel(ch_bytes, w, h)?;
                        ch_list.push((ch_id, decoded));
                    } else if ch_id == -2 {
                        if let Some(um) = rec.user_mask {
                            let (mw, mh) = um.dims()?;
                            if mw > 0 && mh > 0 {
                                let mpx = mw
                                    .checked_mul(mh)
                                    .ok_or_else(|| RigError::Psd("mask pixel count overflow".into()))?;
                                total_pixels = total_pixels
                                    .checked_add(mpx)
                                    .ok_or_else(|| RigError::Psd("total PSD pixel count overflow".into()))?;
                                if total_pixels > MAX_PSD_TOTAL_PIXELS {
                                    return Err(RigError::Psd(format!(
                                        "total PSD layer+mask pixels {total_pixels} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
                                    )));
                                }
                                let decoded = decode_single_channel(ch_bytes, mw, mh)?;
                                ch_list.push((ch_id, decoded));
                            }
                        }
                    } else if ch_id == -3 {
                        if let Some(rm) = rec.real_mask.or(rec.user_mask) {
                            let (mw, mh) = rm.dims()?;
                            if mw > 0 && mh > 0 {
                                let mpx = mw
                                    .checked_mul(mh)
                                    .ok_or_else(|| RigError::Psd("real mask pixel count overflow".into()))?;
                                total_pixels = total_pixels
                                    .checked_add(mpx)
                                    .ok_or_else(|| RigError::Psd("total PSD pixel count overflow".into()))?;
                                if total_pixels > MAX_PSD_TOTAL_PIXELS {
                                    return Err(RigError::Psd(format!(
                                        "total PSD layer+mask pixels {total_pixels} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
                                    )));
                                }
                                let decoded = decode_single_channel(ch_bytes, mw, mh)?;
                                ch_list.push((ch_id, decoded));
                            }
                        }
                    }
                }
                layer_channel_pixels.push(ch_list);
            }

            // 文件夹组逆序栈重建（Top → Bottom 扫描，因 PSD 底部为 divider=3，顶部为 folder head=1|2）
            let mut folder_paths: Vec<Option<Vec<String>>> = vec![None; records.len()];
            let mut folder_stack: Vec<String> = Vec::new();

            for idx in (0..records.len()).rev() {
                match records[idx].section_type {
                    Some(1) | Some(2) => {
                        folder_stack.push(records[idx].name.clone());
                    }
                    Some(3) => {
                        let _ = folder_stack.pop();
                    }
                    _ => {
                        folder_paths[idx] = Some(folder_stack.clone());
                    }
                }
            }

            // 组装自底向上的有效绘图图层
            for (idx, rec) in records.into_iter().enumerate() {
                let Some(folder_path) = folder_paths[idx].take() else {
                    continue; // 跳过文件夹头/尾标记层
                };
                let w = ((rec.right as i64) - (rec.left as i64)).max(0) as u32;
                let h = ((rec.bottom as i64) - (rec.top as i64)).max(0) as u32;
                let pixel_count = (w as usize)
                    .checked_mul(h as usize)
                    .ok_or_else(|| RigError::Psd("layer pixel count overflow".into()))?;
                let rgba_len = pixel_count
                    .checked_mul(4)
                    .ok_or_else(|| RigError::Psd("layer RGBA byte length overflow".into()))?;
                let mut rgba = vec![0u8; rgba_len];

                let mut ch_map: HashMap<i16, &[u8]> = HashMap::new();
                for (cid, data) in &layer_channel_pixels[idx] {
                    ch_map.insert(*cid, data.as_slice());
                }
                let r_ch = ch_map.get(&0).copied();
                let g_ch = ch_map.get(&1).copied();
                let b_ch = ch_map.get(&2).copied();
                let a_ch = ch_map.get(&-1).copied();

                for p in 0..pixel_count {
                    rgba[p * 4] = r_ch.map_or(0, |c| c[p]);
                    rgba[p * 4 + 1] = g_ch.map_or(0, |c| c[p]);
                    rgba[p * 4 + 2] = b_ch.map_or(0, |c| c[p]);
                    // Straight Alpha 保真：无 Alpha 通道时按 255 不透明处理
                    rgba[p * 4 + 3] = a_ch.map_or(255, |c| c[p]);
                }

                // 若图层携带启用的蒙版（优先 Real User Mask -3，其次 User Mask -2），将蒙版乘入 Alpha 通道
                let active_mask: Option<(RawMaskInfo, Option<&[u8]>)> =
                    if let (Some(rm), Some(&rm_data)) = (rec.real_mask, ch_map.get(&-3)) {
                        if (rm.flags & 0x02) == 0 {
                            Some((rm, Some(rm_data)))
                        } else {
                            None
                        }
                    } else if let Some(um) = rec.user_mask {
                        if (um.flags & 0x02) == 0 {
                            Some((um, ch_map.get(&-2).copied()))
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                if let Some((mask_info, mask_pixels)) = active_mask {
                    let (mw, mh) = mask_info.dims()?;
                    let relative = (mask_info.flags & 0x01) != 0;
                    let invert = (mask_info.flags & 0x04) != 0;
                    let m_left = if relative {
                        rec.left.saturating_add(mask_info.left)
                    } else {
                        mask_info.left
                    };
                    let m_top = if relative {
                        rec.top.saturating_add(mask_info.top)
                    } else {
                        mask_info.top
                    };
                    let m_right = m_left.saturating_add_unsigned(mw as u32);
                    let m_bottom = m_top.saturating_add_unsigned(mh as u32);
                    let density = mask_info.density as u32;

                    for ly in 0..(h as usize) {
                        let gy = rec.top.saturating_add_unsigned(ly as u32);
                        let row_base = ly * (w as usize);
                        for lx in 0..(w as usize) {
                            let gx = rec.left.saturating_add_unsigned(lx as u32);
                            let mut m_val = if gx >= m_left
                                && gx < m_right
                                && gy >= m_top
                                && gy < m_bottom
                            {
                                if let Some(mp) = mask_pixels {
                                    let mx = (gx - m_left) as usize;
                                    let my = (gy - m_top) as usize;
                                    mp.get(my * mw + mx)
                                        .copied()
                                        .unwrap_or(mask_info.default_color)
                                } else {
                                    mask_info.default_color
                                }
                            } else {
                                mask_info.default_color
                            };
                            if invert {
                                m_val = 255 - m_val;
                            }
                            if density < 255 {
                                m_val = ((m_val as u32 * density
                                    + 255u32 * (255 - density)
                                    + 127)
                                    / 255) as u8;
                            }
                            let a_idx = (row_base + lx) * 4 + 3;
                            let orig_a = rgba[a_idx] as u32;
                            rgba[a_idx] = ((orig_a * m_val as u32 + 127) / 255) as u8;
                        }
                    }
                }

                parsed_layers.push(PsdLayer {
                    name: rec.name,
                    folder_path,
                    left: rec.left,
                    top: rec.top,
                    width: w,
                    height: h,
                    opacity: rec.opacity,
                    visible: rec.visible,
                    clipping: rec.clipping,
                    blend_mode: blend_mode_from_psd_key(rec.blend_key),
                    raw_blend_key: rec.blend_key,
                    layer_id: rec.layer_id,
                    rgba,
                });
            }
        }
    }

    // 跳到 Section 5 起点
    cur.pos = section4_end;

    // 若无有效图层，回退解析 Section 5 Merged Image Data
    if parsed_layers.is_empty() && cur.remaining() >= 2 {
        let merged_rgba = decode_section5_merged(
            &bytes[cur.pos..],
            canvas_width as usize,
            canvas_height as usize,
            header_channels as usize,
        )?;
        parsed_layers.push(PsdLayer {
            name: "Background".to_string(),
            folder_path: Vec::new(),
            left: 0,
            top: 0,
            width: canvas_width,
            height: canvas_height,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: Some(1),
            rgba: merged_rgba,
        });
    }

    Ok(PsdDocument {
        width: canvas_width,
        height: canvas_height,
        layers: parsed_layers,
    })
}

fn decode_section5_merged(
    data: &[u8],
    width: usize,
    height: usize,
    channels: usize,
) -> Result<Vec<u8>> {
    let mut cur = Cursor::new(data);
    let compression = cur.read_u16()?;
    let ch_count = channels.clamp(3, MAX_PSD_HEADER_CHANNELS as usize);
    let plane_size = width
        .checked_mul(height)
        .ok_or_else(|| RigError::Psd("Section 5 pixel count overflow".into()))?;
    if plane_size > MAX_PSD_TOTAL_PIXELS {
        return Err(RigError::Psd(format!(
            "Section 5 pixel count {plane_size} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
        )));
    }

    let mut planes: Vec<Vec<u8>> = Vec::with_capacity(ch_count);
    match compression {
        0 => {
            for _ in 0..ch_count {
                let slice = cur.read_bytes(plane_size)?;
                planes.push(slice.to_vec());
            }
        }
        1 => {
            let total_rows = ch_count
                .checked_mul(height)
                .ok_or_else(|| RigError::Psd("Section 5 row count overflow".into()))?;
            let mut row_counts = Vec::with_capacity(total_rows.min(cur.remaining() / 2));
            for _ in 0..total_rows {
                row_counts.push(cur.read_u16()? as usize);
            }
            for ch in 0..ch_count {
                let mut plane = Vec::with_capacity(plane_size);
                for y in 0..height {
                    let rc = row_counts[ch * height + y];
                    let row_data = cur.read_bytes(rc)?;
                    let dec = decode_packbits_row(row_data, width)?;
                    plane.extend_from_slice(&dec);
                }
                planes.push(plane);
            }
        }
        other => {
            return Err(RigError::Psd(format!(
                "unsupported Section 5 compression {other}"
            )));
        }
    }

    let rgba_len = plane_size
        .checked_mul(4)
        .ok_or_else(|| RigError::Psd("Section 5 RGBA byte length overflow".into()))?;
    let mut rgba = vec![255u8; rgba_len];
    for i in 0..plane_size {
        rgba[i * 4] = planes[0][i];
        rgba[i * 4 + 1] = planes[1][i];
        rgba[i * 4 + 2] = planes[2][i];
        rgba[i * 4 + 3] = if planes.len() >= 4 { planes[3][i] } else { 255 };
    }
    Ok(rgba)
}

// ============================================================================
// PSD 写出实现
// ============================================================================

enum OutRecord<'a> {
    FolderDivider {
        id: u32,
    },
    FolderHeader {
        name: String,
        id: u32,
    },
    ImageLayer {
        layer: &'a PsdLayer,
        id: u32,
    },
}

fn push_pascal_4b(buf: &mut Vec<u8>, name: &str) {
    // Pascal 字段用 ASCII 安全回退名（完整 Unicode 名由 `luni` 提供）
    let ascii: Vec<u8> = name
        .chars()
        .map(|c| if c.is_ascii() && !c.is_control() { c as u8 } else { b'_' })
        .take(255)
        .collect();
    buf.push(ascii.len() as u8);
    buf.extend_from_slice(&ascii);
    let total = 1 + ascii.len();
    let pad = (4 - (total % 4)) % 4;
    for _ in 0..pad {
        buf.push(0);
    }
}

fn push_tagged_block(buf: &mut Vec<u8>, key: &[u8; 4], payload: &[u8]) {
    buf.extend_from_slice(b"8BIM");
    buf.extend_from_slice(key);
    buf.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    buf.extend_from_slice(payload);
    if payload.len() % 2 == 1 {
        buf.push(0);
    }
}

fn build_luni_payload(name: &str) -> Vec<u8> {
    let utf16: Vec<u16> = name.encode_utf16().collect();
    let mut payload = Vec::with_capacity(4 + utf16.len() * 2 + 2);
    payload.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
    for u in &utf16 {
        payload.extend_from_slice(&u.to_be_bytes());
    }
    // 4 字节对齐填充（char_count 已明确记录真实长度）
    if utf16.len() % 2 == 1 {
        payload.extend_from_slice(&0u16.to_be_bytes());
    }
    payload
}

/// 写出标准 8-bit RGB/RGBA PSD v1 字节流（包含文件夹 `lsct`、`luni`、`lyid`、
/// `clipping`、PackBits RLE 压缩、2B 对齐以及 Section 5 白底 3 通道合并预览图）。
pub fn write_psd(doc: &PsdDocument) -> Result<Vec<u8>> {
    if doc.width == 0
        || doc.height == 0
        || doc.width > MAX_PSD_DIMENSION
        || doc.height > MAX_PSD_DIMENSION
    {
        return Err(RigError::Psd(format!(
            "invalid PSD export canvas size {}x{} (limit {MAX_PSD_DIMENSION})",
            doc.width, doc.height
        )));
    }
    let canvas_px = (doc.width as usize)
        .checked_mul(doc.height as usize)
        .ok_or_else(|| RigError::Psd("PSD export canvas pixel count overflow".into()))?;
    if canvas_px > MAX_PSD_TOTAL_PIXELS {
        return Err(RigError::Psd(format!(
            "PSD export canvas pixel count {canvas_px} exceeds budget {MAX_PSD_TOTAL_PIXELS}"
        )));
    }

    // 1. 将带 folder_path 的自底向上图层列表展开为带 lsct 边界与头部的 PSD 记录序列
    let mut out_records: Vec<OutRecord<'_>> = Vec::new();
    let mut open_stack: Vec<String> = Vec::new();
    let mut next_auto_id: u32 = doc
        .layers
        .iter()
        .filter_map(|l| l.layer_id)
        .max()
        .unwrap_or(100)
        + 1;

    for layer in &doc.layers {
        let target = &layer.folder_path;
        let mut common = 0usize;
        while common < open_stack.len() && common < target.len() && open_stack[common] == target[common] {
            common += 1;
        }
        // 关闭不再共同的文件夹（在顶端写入 lsct=1 文件夹头）
        while open_stack.len() > common {
            let folder_name = open_stack.pop().unwrap();
            let fid = next_auto_id;
            next_auto_id += 1;
            out_records.push(OutRecord::FolderHeader {
                name: folder_name,
                id: fid,
            });
        }
        // 打开新增文件夹（在底端写入 lsct=3 边界分隔符）
        for folder_name in &target[common..] {
            let did = next_auto_id;
            next_auto_id += 1;
            out_records.push(OutRecord::FolderDivider { id: did });
            open_stack.push(folder_name.clone());
        }

        let lid = layer.layer_id.unwrap_or_else(|| {
            let v = next_auto_id;
            next_auto_id += 1;
            v
        });
        out_records.push(OutRecord::ImageLayer { layer, id: lid });
    }

    // 关闭所有剩余打开的文件夹（顶端写入文件夹头）
    while let Some(folder_name) = open_stack.pop() {
        let fid = next_auto_id;
        next_auto_id += 1;
        out_records.push(OutRecord::FolderHeader {
            name: folder_name,
            id: fid,
        });
    }

    if out_records.len() > i16::MAX as usize {
        return Err(RigError::Psd("too many PSD layer records".into()));
    }

    // 2. 预编码每个记录的通道数据
    let mut encoded_channels: Vec<Vec<(i16, Vec<u8>)>> = Vec::with_capacity(out_records.len());
    for rec in &out_records {
        match rec {
            OutRecord::FolderDivider { .. } | OutRecord::FolderHeader { .. } => {
                // 空图层 4 通道占位（2 字节 Raw header）
                encoded_channels.push(vec![
                    (-1, vec![0, 0]),
                    (0, vec![0, 0]),
                    (1, vec![0, 0]),
                    (2, vec![0, 0]),
                ]);
            }
            OutRecord::ImageLayer { layer, .. } => {
                let w = layer.width as usize;
                let h = layer.height as usize;
                let n = w
                    .checked_mul(h)
                    .ok_or_else(|| RigError::Psd("layer export pixel count overflow".into()))?;
                let expected_rgba = n
                    .checked_mul(4)
                    .ok_or_else(|| RigError::Psd("layer export RGBA byte length overflow".into()))?;
                if layer.rgba.len() != expected_rgba {
                    return Err(RigError::Psd(format!(
                        "layer '{}' RGBA byte length mismatch: got {}, expected {}",
                        layer.name,
                        layer.rgba.len(),
                        expected_rgba
                    )));
                }
                let mut r = Vec::with_capacity(n);
                let mut g = Vec::with_capacity(n);
                let mut b = Vec::with_capacity(n);
                let mut a = Vec::with_capacity(n);
                for i in 0..n {
                    r.push(layer.rgba[i * 4]);
                    g.push(layer.rgba[i * 4 + 1]);
                    b.push(layer.rgba[i * 4 + 2]);
                    a.push(layer.rgba[i * 4 + 3]);
                }
                encoded_channels.push(vec![
                    (-1, encode_single_channel(&a, w, h)),
                    (0, encode_single_channel(&r, w, h)),
                    (1, encode_single_channel(&g, w, h)),
                    (2, encode_single_channel(&b, w, h)),
                ]);
            }
        }
    }

    // 3. 构造 Layer Info 块
    let mut layer_info = Vec::new();
    layer_info.extend_from_slice(&(out_records.len() as i16).to_be_bytes());

    for (idx, rec) in out_records.iter().enumerate() {
        let chs = &encoded_channels[idx];
        match rec {
            OutRecord::FolderDivider { id } => {
                layer_info.extend_from_slice(&0i32.to_be_bytes()); // top
                layer_info.extend_from_slice(&0i32.to_be_bytes()); // left
                layer_info.extend_from_slice(&0i32.to_be_bytes()); // bottom
                layer_info.extend_from_slice(&0i32.to_be_bytes()); // right
                layer_info.extend_from_slice(&(chs.len() as u16).to_be_bytes());
                for (cid, data) in chs {
                    layer_info.extend_from_slice(&cid.to_be_bytes());
                    layer_info.extend_from_slice(&(data.len() as u32).to_be_bytes());
                }
                layer_info.extend_from_slice(b"8BIM");
                layer_info.extend_from_slice(b"norm");
                layer_info.push(255); // opacity
                layer_info.push(0); // clipping
                layer_info.push(0x02); // hidden marker
                layer_info.push(0); // filler

                let mut extra = Vec::new();
                extra.extend_from_slice(&0u32.to_be_bytes()); // mask data
                extra.extend_from_slice(&0u32.to_be_bytes()); // blending ranges
                push_pascal_4b(&mut extra, "</Layer group>");
                push_tagged_block(&mut extra, b"luni", &build_luni_payload("</Layer group>"));
                push_tagged_block(&mut extra, b"lyid", &id.to_be_bytes());
                push_tagged_block(&mut extra, b"lsct", &3u32.to_be_bytes());

                layer_info.extend_from_slice(&(extra.len() as u32).to_be_bytes());
                layer_info.extend_from_slice(&extra);
            }
            OutRecord::FolderHeader { name, id } => {
                layer_info.extend_from_slice(&0i32.to_be_bytes());
                layer_info.extend_from_slice(&0i32.to_be_bytes());
                layer_info.extend_from_slice(&0i32.to_be_bytes());
                layer_info.extend_from_slice(&0i32.to_be_bytes());
                layer_info.extend_from_slice(&(chs.len() as u16).to_be_bytes());
                for (cid, data) in chs {
                    layer_info.extend_from_slice(&cid.to_be_bytes());
                    layer_info.extend_from_slice(&(data.len() as u32).to_be_bytes());
                }
                layer_info.extend_from_slice(b"8BIM");
                layer_info.extend_from_slice(b"pass");
                layer_info.push(255);
                layer_info.push(0);
                layer_info.push(0); // visible
                layer_info.push(0);

                let mut extra = Vec::new();
                extra.extend_from_slice(&0u32.to_be_bytes());
                extra.extend_from_slice(&0u32.to_be_bytes());
                push_pascal_4b(&mut extra, name);
                push_tagged_block(&mut extra, b"luni", &build_luni_payload(name));
                push_tagged_block(&mut extra, b"lyid", &id.to_be_bytes());
                let mut lsct = Vec::with_capacity(12);
                lsct.extend_from_slice(&1u32.to_be_bytes()); // open folder
                lsct.extend_from_slice(b"8BIM");
                lsct.extend_from_slice(b"pass");
                push_tagged_block(&mut extra, b"lsct", &lsct);

                layer_info.extend_from_slice(&(extra.len() as u32).to_be_bytes());
                layer_info.extend_from_slice(&extra);
            }
            OutRecord::ImageLayer { layer, id } => {
                layer_info.extend_from_slice(&layer.top.to_be_bytes());
                layer_info.extend_from_slice(&layer.left.to_be_bytes());
                layer_info.extend_from_slice(&layer.bottom().to_be_bytes());
                layer_info.extend_from_slice(&layer.right().to_be_bytes());
                layer_info.extend_from_slice(&(chs.len() as u16).to_be_bytes());
                for (cid, data) in chs {
                    layer_info.extend_from_slice(&cid.to_be_bytes());
                    layer_info.extend_from_slice(&(data.len() as u32).to_be_bytes());
                }
                layer_info.extend_from_slice(b"8BIM");
                let bkey = if layer.raw_blend_key == [0, 0, 0, 0] {
                    psd_key_from_blend_mode(layer.blend_mode)
                } else {
                    layer.raw_blend_key
                };
                layer_info.extend_from_slice(&bkey);
                layer_info.push(layer.opacity);
                layer_info.push(u8::from(layer.clipping));
                layer_info.push(if layer.visible { 0x00 } else { 0x02 });
                layer_info.push(0);

                let mut extra = Vec::new();
                extra.extend_from_slice(&0u32.to_be_bytes());
                extra.extend_from_slice(&0u32.to_be_bytes());
                push_pascal_4b(&mut extra, &layer.name);
                push_tagged_block(&mut extra, b"luni", &build_luni_payload(&layer.name));
                push_tagged_block(&mut extra, b"lyid", &id.to_be_bytes());

                layer_info.extend_from_slice(&(extra.len() as u32).to_be_bytes());
                layer_info.extend_from_slice(&extra);
            }
        }
    }

    // 追加所有通道数据
    for chs in &encoded_channels {
        for (_, data) in chs {
            layer_info.extend_from_slice(data);
        }
    }

    // Layer Info 必须 2 字节对齐
    if layer_info.len() % 2 == 1 {
        layer_info.push(0);
    }

    // 4. 合成 Section 5 白底 3 通道合并预览图
    let merged = composite_white_rgb(doc);
    let merged_section = encode_section5_rgb(&merged, doc.width as usize, doc.height as usize);

    // 5. 组装完整 PSD 文件
    let mut out = Vec::with_capacity(26 + 16 + layer_info.len() + merged_section.len());
    // Header (26 bytes)
    out.extend_from_slice(b"8BPS");
    out.extend_from_slice(&1u16.to_be_bytes()); // version 1
    out.extend_from_slice(&[0u8; 6]); // reserved
    out.extend_from_slice(&3u16.to_be_bytes()); // 3 channels (matches Section 5 RGB composite)
    out.extend_from_slice(&doc.height.to_be_bytes());
    out.extend_from_slice(&doc.width.to_be_bytes());
    out.extend_from_slice(&8u16.to_be_bytes()); // 8-bit depth
    out.extend_from_slice(&3u16.to_be_bytes()); // RGB mode

    // Section 2: Color Mode Data (0)
    out.extend_from_slice(&0u32.to_be_bytes());
    // Section 3: Image Resources (0)
    out.extend_from_slice(&0u32.to_be_bytes());

    // Section 4: Layer and Mask Information（严查 u32 长度溢出）
    let layer_info_len_u32 = u32::try_from(layer_info.len())
        .map_err(|_| RigError::Psd("PSD Layer Info exceeds 4 GiB v1 limit".into()))?;
    let section4_len = layer_info
        .len()
        .checked_add(8)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| RigError::Psd("PSD Section 4 exceeds 4 GiB v1 limit".into()))?;
    out.extend_from_slice(&section4_len.to_be_bytes());
    out.extend_from_slice(&layer_info_len_u32.to_be_bytes());
    out.extend_from_slice(&layer_info);
    out.extend_from_slice(&0u32.to_be_bytes()); // Global Layer Mask Info (0)

    // Section 5: Merged Image Data
    out.extend_from_slice(&merged_section);
    Ok(out)
}

fn composite_white_rgb(doc: &PsdDocument) -> [Vec<u8>; 3] {
    let w = doc.width as usize;
    let h = doc.height as usize;
    let w_i64 = w as i64;
    let h_i64 = h as i64;
    let n = w * h;
    let mut buf = vec![[1.0f32, 1.0f32, 1.0f32]; n];

    // 记录当前非剪贴基层的 alpha 画布，供后续 clipping==true 图层裁剪
    let mut base_alpha: Vec<f32> = vec![1.0f32; n];

    for layer in &doc.layers {
        if !layer.visible || layer.opacity == 0 {
            if !layer.clipping {
                base_alpha.fill(0.0);
            }
            continue;
        }
        let lw = layer.width as usize;
        let lh = layer.height as usize;
        let Some(expected_rgba) = lw.checked_mul(lh).and_then(|v| v.checked_mul(4)) else {
            continue;
        };
        if layer.rgba.len() < expected_rgba {
            continue;
        }
        let op = layer.opacity as f32 / 255.0;

        if !layer.clipping {
            base_alpha.fill(0.0);
            for ly in 0..lh {
                let gy = (layer.top as i64) + (ly as i64);
                if gy < 0 || gy >= h_i64 {
                    continue;
                }
                let dst_row = (gy as usize) * w;
                let src_row = ly * lw;
                for lx in 0..lw {
                    let gx = (layer.left as i64) + (lx as i64);
                    if gx < 0 || gx >= w_i64 {
                        continue;
                    }
                    let si = (src_row + lx) * 4;
                    base_alpha[dst_row + (gx as usize)] =
                        (layer.rgba[si + 3] as f32 / 255.0) * op;
                }
            }
        }

        for ly in 0..lh {
            let gy = (layer.top as i64) + (ly as i64);
            if gy < 0 || gy >= h_i64 {
                continue;
            }
            let dst_row = (gy as usize) * w;
            let src_row = ly * lw;
            for lx in 0..lw {
                let gx = (layer.left as i64) + (lx as i64);
                if gx < 0 || gx >= w_i64 {
                    continue;
                }
                let si = (src_row + lx) * 4;
                let di = dst_row + (gx as usize);
                let mut sa = (layer.rgba[si + 3] as f32 / 255.0) * op;
                if layer.clipping {
                    sa *= base_alpha[di];
                }
                if sa <= 1e-5 {
                    continue;
                }
                let sr = layer.rgba[si] as f32 / 255.0;
                let sg = layer.rgba[si + 1] as f32 / 255.0;
                let sb = layer.rgba[si + 2] as f32 / 255.0;
                let dst = buf[di];

                let (br, bg, bb) = match layer.blend_mode {
                    BlendMode::Normal => (sr, sg, sb),
                    BlendMode::Multiply => (sr * dst[0], sg * dst[1], sb * dst[2]),
                    BlendMode::Screen => (
                        1.0 - (1.0 - sr) * (1.0 - dst[0]),
                        1.0 - (1.0 - sg) * (1.0 - dst[1]),
                        1.0 - (1.0 - sb) * (1.0 - dst[2]),
                    ),
                    BlendMode::Add => (
                        (dst[0] + sr).min(1.0),
                        (dst[1] + sg).min(1.0),
                        (dst[2] + sb).min(1.0),
                    ),
                };
                buf[di] = [
                    br * sa + dst[0] * (1.0 - sa),
                    bg * sa + dst[1] * (1.0 - sa),
                    bb * sa + dst[2] * (1.0 - sa),
                ];
            }
        }
    }

    let mut r = Vec::with_capacity(n);
    let mut g = Vec::with_capacity(n);
    let mut b = Vec::with_capacity(n);
    for px in buf {
        r.push((px[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        g.push((px[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        b.push((px[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
    }
    [r, g, b]
}

fn encode_section5_rgb(planes: &[Vec<u8>; 3], width: usize, height: usize) -> Vec<u8> {
    let mut rle_rows: Vec<Vec<u8>> = Vec::with_capacity(3 * height);
    let mut can_rle = true;
    let mut total_rle = 2 + 3 * height * 2;

    for plane in planes {
        for y in 0..height {
            let enc = encode_packbits_row(&plane[y * width..(y + 1) * width]);
            if enc.len() > u16::MAX as usize {
                can_rle = false;
                break;
            }
            total_rle += enc.len();
            rle_rows.push(enc);
        }
        if !can_rle {
            break;
        }
    }

    let raw_total = 2 + 3 * width * height;
    if can_rle && total_rle < raw_total {
        let mut out = Vec::with_capacity(total_rle);
        out.extend_from_slice(&1u16.to_be_bytes());
        for row in &rle_rows {
            out.extend_from_slice(&(row.len() as u16).to_be_bytes());
        }
        for row in &rle_rows {
            out.extend_from_slice(row);
        }
        out
    } else {
        let mut out = Vec::with_capacity(raw_total);
        out.extend_from_slice(&0u16.to_be_bytes());
        for plane in planes {
            out.extend_from_slice(plane);
        }
        out
    }
}

// ============================================================================
// 16 层高颜值二次元演示角色程序化绘制（512 x 640）
// ============================================================================

struct CanvasPaint {
    w: usize,
    h: usize,
    /// Premultiplied RGBA f32 for crisp antialiased drawing
    buf: Vec<[f32; 4]>,
}

impl CanvasPaint {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            buf: vec![[0.0; 4]; w * h],
        }
    }

    /// 以 Straight RGBA `[r,g,b,a]` (0..1) 叠加到一个像素（Porter-Duff Over）
    #[inline]
    fn blend_px(&mut self, x: usize, y: usize, color: [f32; 4]) {
        if x >= self.w || y >= self.h || color[3] <= 1e-5 {
            return;
        }
        let a = color[3].clamp(0.0, 1.0);
        let idx = y * self.w + x;
        let dst = self.buf[idx];
        let inv = 1.0 - a;
        self.buf[idx] = [
            color[0] * a + dst[0] * inv,
            color[1] * a + dst[1] * inv,
            color[2] * a + dst[2] * inv,
            a + dst[3] * inv,
        ];
    }

    /// 基于有向距离场函数 `sdf(x, y) <= 0` 绘制抗锯齿图形（支持动态着色器）
    fn fill_sdf<S, C>(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, sdf: S, color_fn: C)
    where
        S: Fn(f32, f32) -> f32,
        C: Fn(f32, f32, f32) -> [f32; 4],
    {
        let min_x = x0.max(0) as usize;
        let min_y = y0.max(0) as usize;
        let max_x = (x1.min(self.w as i32 - 1)).max(0) as usize;
        let max_y = (y1.min(self.h as i32 - 1)).max(0) as usize;

        for y in min_y..=max_y {
            let fy = y as f32 + 0.5;
            for x in min_x..=max_x {
                let fx = x as f32 + 0.5;
                let d = sdf(fx, fy);
                if d < 1.25 {
                    let cov = smoothstep(1.1, -0.7, d);
                    if cov > 1e-4 {
                        let mut c = color_fn(fx, fy, d);
                        c[3] *= cov;
                        self.blend_px(x, y, c);
                    }
                }
            }
        }
    }

    /// 绘制二次贝塞尔柔滑变宽笔触（适用于睫毛、眉毛、发缕高光与领边）
    #[allow(clippy::too_many_arguments)]
    fn stroke_quad_bezier<C>(
        &mut self,
        p0: [f32; 2],
        p1: [f32; 2],
        p2: [f32; 2],
        w0: f32,
        w_mid: f32,
        w2: f32,
        steps: usize,
        color_fn: C,
    ) where
        C: Fn(f32, f32, f32) -> [f32; 4],
    {
        let mut pts = Vec::with_capacity(steps + 1);
        let mut rads = Vec::with_capacity(steps + 1);
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let max_r = w0.max(w_mid).max(w2) + 2.0;

        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let mt = 1.0 - t;
            let px = mt * mt * p0[0] + 2.0 * mt * t * p1[0] + t * t * p2[0];
            let py = mt * mt * p0[1] + 2.0 * mt * t * p1[1] + t * t * p2[1];
            let r = mt * mt * w0 + 2.0 * mt * t * w_mid + t * t * w2;
            min_x = min_x.min(px - max_r);
            min_y = min_y.min(py - max_r);
            max_x = max_x.max(px + max_r);
            max_y = max_y.max(py + max_r);
            pts.push([px, py]);
            rads.push(r);
        }

        let bx0 = (min_x.floor() as i32).max(0) as usize;
        let by0 = (min_y.floor() as i32).max(0) as usize;
        let bx1 = (max_x.ceil() as i32).min(self.w as i32 - 1).max(0) as usize;
        let by1 = (max_y.ceil() as i32).min(self.h as i32 - 1).max(0) as usize;

        for y in by0..=by1 {
            let fy = y as f32 + 0.5;
            for x in bx0..=bx1 {
                let fx = x as f32 + 0.5;
                let mut best_d = f32::INFINITY;
                let mut best_t = 0.0f32;
                for i in 0..steps {
                    let (dist, seg_t) = dist_to_segment([fx, fy], pts[i], pts[i + 1]);
                    let r = rads[i] + (rads[i + 1] - rads[i]) * seg_t;
                    let signed = dist - r;
                    if signed < best_d {
                        best_d = signed;
                        best_t = (i as f32 + seg_t) / steps as f32;
                    }
                }
                if best_d < 1.25 {
                    let cov = smoothstep(1.0, -0.6, best_d);
                    if cov > 1e-4 {
                        let mut c = color_fn(fx, fy, best_t);
                        c[3] *= cov;
                        self.blend_px(x, y, c);
                    }
                }
            }
        }
    }

    /// 裁剪至紧致包围盒（外留 2px 缓冲）并转回 Straight RGBA8 `PsdLayer`
    fn into_trimmed_layer(
        self,
        name: &str,
        folder_path: &[&str],
        clipping: bool,
        blend_mode: BlendMode,
        layer_id: u32,
    ) -> PsdLayer {
        let mut min_x = self.w;
        let mut min_y = self.h;
        let mut max_x = 0usize;
        let mut max_y = 0usize;

        for y in 0..self.h {
            for x in 0..self.w {
                if self.buf[y * self.w + x][3] > (0.5 / 255.0) {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }

        if min_x > max_x || min_y > max_y {
            return PsdLayer {
                name: name.to_string(),
                folder_path: folder_path.iter().map(|s| (*s).to_string()).collect(),
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                opacity: 255,
                visible: true,
                clipping,
                blend_mode,
                raw_blend_key: psd_key_from_blend_mode(blend_mode),
                layer_id: Some(layer_id),
                rgba: Vec::new(),
            };
        }

        let pad = 2usize;
        let x0 = min_x.saturating_sub(pad);
        let y0 = min_y.saturating_sub(pad);
        let x1 = (max_x + pad + 1).min(self.w);
        let y1 = (max_y + pad + 1).min(self.h);
        let tw = x1 - x0;
        let th = y1 - y0;

        let mut rgba = vec![0u8; tw * th * 4];
        for y in 0..th {
            for x in 0..tw {
                let pm = self.buf[(y0 + y) * self.w + (x0 + x)];
                let a = pm[3].clamp(0.0, 1.0);
                let out_i = (y * tw + x) * 4;
                if a > 1e-5 {
                    let r = (pm[0] / a).clamp(0.0, 1.0);
                    let g = (pm[1] / a).clamp(0.0, 1.0);
                    let b = (pm[2] / a).clamp(0.0, 1.0);
                    rgba[out_i] = (r * 255.0 + 0.5) as u8;
                    rgba[out_i + 1] = (g * 255.0 + 0.5) as u8;
                    rgba[out_i + 2] = (b * 255.0 + 0.5) as u8;
                    rgba[out_i + 3] = (a * 255.0 + 0.5) as u8;
                }
            }
        }

        PsdLayer {
            name: name.to_string(),
            folder_path: folder_path.iter().map(|s| (*s).to_string()).collect(),
            left: x0 as i32,
            top: y0 as i32,
            width: tw as u32,
            height: th as u32,
            opacity: 255,
            visible: true,
            clipping,
            blend_mode,
            raw_blend_key: psd_key_from_blend_mode(blend_mode),
            layer_id: Some(layer_id),
            rgba,
        }
    }
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len2 = abx * abx + aby * aby;
    if len2 < 1e-6 {
        let dx = p[0] - a[0];
        let dy = p[1] - a[1];
        return ((dx * dx + dy * dy).sqrt(), 0.0);
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * aby) / len2).clamp(0.0, 1.0);
    let qx = a[0] + abx * t;
    let qy = a[1] + aby * t;
    let dx = p[0] - qx;
    let dy = p[1] - qy;
    ((dx * dx + dy * dy).sqrt(), t)
}

#[inline]
fn sd_ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
    let nx = (x - cx) / rx;
    let ny = (y - cy) / ry;
    let r = (nx * nx + ny * ny).sqrt();
    (r - 1.0) * rx.min(ry)
}

/// 生成 16 层规范解剖学结构的演示二次元角色（画布 `512 x 640`）：
/// 蓝紫渐变长发、冰蓝蝴蝶发饰、宝石紫眸（独立眼白/瞳孔/高光/睫毛）、
/// 独立口腔/牙齿/舌头、墨绿玉扣立领上衣、独立前发/侧发/后发/脸/耳/颈/躯干/眉毛。
pub fn generate_demo_character_layers() -> PsdDocument {
    const W: usize = 512;
    const H: usize = 640;
    const CX: f32 = 256.0;

    // 调色板（蓝紫长发 + 紫眸 + 暖白透亮肌 + 墨绿立领玉扣上衣）
    let hair_top = [0.22, 0.25, 0.46];
    let hair_mid = [0.35, 0.34, 0.64];
    let hair_tip = [0.55, 0.45, 0.78];
    let hair_dark = [0.14, 0.16, 0.32];
    let hair_line = [0.11, 0.12, 0.25];

    let skin_base = [1.00, 0.92, 0.88];
    let skin_warm = [0.97, 0.84, 0.80];
    let skin_shadow = [0.89, 0.72, 0.71];
    let skin_line = [0.46, 0.30, 0.32];

    let mut layers = Vec::with_capacity(16);

    // ------------------------------------------------------------------------
    // 1. 后发 (HairBack)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        p.fill_sdf(
            70,
            60,
            442,
            620,
            |x, y| {
                let dx = x - CX;
                // 头部上方半椭圆 + 向下飘逸微张的三簇发摆
                if y < 220.0 {
                    sd_ellipse(x, y, CX, 220.0, 140.0, 148.0)
                } else {
                    let t = ((y - 220.0) / 375.0).clamp(0.0, 1.15);
                    let half_w = 140.0 + 36.0 * t.sin() - 18.0 * (t * t);
                    // 下摆三簇流动波浪切口
                    let wave = 24.0 * ((dx * 0.036).cos()) + 14.0 * ((dx * 0.075).sin().abs());
                    let bottom_y = 588.0 - wave - (dx.abs() / 160.0).powf(2.0) * 34.0;
                    let d_side = dx.abs() - half_w;
                    let d_bot = y - bottom_y;
                    d_side.max(d_bot)
                }
            },
            |x, y, d| {
                let ty = ((y - 72.0) / 515.0).clamp(0.0, 1.0);
                let mut col = if ty < 0.55 {
                    mix3(hair_top, hair_mid, ty / 0.55)
                } else {
                    mix3(hair_mid, hair_tip, (ty - 0.55) / 0.45)
                };
                // 细微纵向发束明暗
                let strand = ((x - CX) * 0.095 + (y * 0.012).sin() * 1.4).sin();
                col = mix3(col, hair_dark, (0.5 - 0.5 * strand) * 0.24);
                // 颈后与中心暗部加深立体感
                let center_shade = (-((x - CX) / 90.0).powi(2)).exp() * smoothstep(220.0, 400.0, y);
                col = mix3(col, hair_dark, center_shade * 0.42);
                // 柔和轮廓描边
                let rim = smoothstep(-3.2, -0.4, d);
                col = mix3(col, hair_line, rim * 0.65);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer("后发", &["头发"], false, BlendMode::Normal, 1));
    }

    // ------------------------------------------------------------------------
    // 2. 躯干 (Body - 墨绿玉扣立领新中式上衣)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        let cloth_main = [0.11, 0.30, 0.26];
        let cloth_light = [0.18, 0.42, 0.36];
        let cloth_dark = [0.06, 0.19, 0.17];
        let cloth_line = [0.04, 0.12, 0.11];
        let gold_trim = [0.85, 0.76, 0.52];
        let jade = [0.83, 0.95, 0.90];

        // 躯干与双肩廓形
        p.fill_sdf(
            90,
            395,
            422,
            638,
            |x, y| {
                let dx = (x - CX).abs();
                let top_shoulder = 420.0 + (dx / 138.0).powf(1.8) * 44.0;
                let side_w = if y < 490.0 {
                    92.0 + smoothstep(420.0, 490.0, y) * 52.0
                } else {
                    144.0 - smoothstep(490.0, 636.0, y) * 14.0
                };
                // 领口收口
                let collar_bump = if dx < 42.0 && y < 432.0 {
                    (404.0 - y).max(dx - 38.0)
                } else {
                    1e5
                };
                let body_d = (top_shoulder - y).max(dx - side_w).max(y - 636.0);
                body_d.min(collar_bump)
            },
            |x, y, d| {
                let ty = ((y - 404.0) / 232.0).clamp(0.0, 1.0);
                let sx = ((x - CX) / 145.0).clamp(-1.0, 1.0);
                let mut col = mix3(cloth_light, cloth_main, ty * 0.7 + sx.abs() * 0.3);
                // 胸廓与肩折自然柔和明暗
                let chest_hl = (-((x - CX) / 72.0).powi(2) - ((y - 472.0) / 42.0).powi(2)).exp();
                col = mix3(col, cloth_light, chest_hl * 0.38);
                let fold = ((x - CX).abs() - 62.0).abs();
                let fold_s = (-((fold) / 14.0).powi(2)).exp() * smoothstep(445.0, 560.0, y);
                col = mix3(col, cloth_dark, fold_s * 0.45);
                // 立领区域略深显立体
                if y < 434.0 && (x - CX).abs() < 40.0 {
                    col = mix3(col, cloth_dark, 0.28);
                }
                let rim = smoothstep(-3.0, -0.3, d);
                col = mix3(col, cloth_line, rim * 0.7);
                [col[0], col[1], col[2], 1.0]
            },
        );

        // 淡金立领与斜襟滚边
        p.stroke_quad_bezier(
            [CX - 36.0, 408.0],
            [CX, 417.0],
            [CX + 36.0, 408.0],
            2.2,
            2.4,
            2.2,
            28,
            |_, _, _| [gold_trim[0], gold_trim[1], gold_trim[2], 0.95],
        );
        p.stroke_quad_bezier(
            [CX - 34.0, 430.0],
            [CX + 18.0, 444.0],
            [CX + 78.0, 496.0],
            2.4,
            2.6,
            2.2,
            36,
            |_, _, _| [gold_trim[0], gold_trim[1], gold_trim[2], 0.92],
        );
        p.stroke_quad_bezier(
            [CX + 78.0, 496.0],
            [CX + 82.0, 562.0],
            [CX + 74.0, 632.0],
            2.2,
            2.0,
            1.8,
            28,
            |_, _, _| [gold_trim[0], gold_trim[1], gold_trim[2], 0.85],
        );

        // 三枚翡翠白玉盘扣（立领中 + 斜襟两枚）
        for &(bx, by, br) in &[
            (CX + 1.0, 424.0, 6.2),
            (CX + 38.0, 456.0, 5.5),
            (CX + 69.0, 491.0, 5.2),
        ] {
            p.fill_sdf(
                (bx - 12.0) as i32,
                (by - 12.0) as i32,
                (bx + 12.0) as i32,
                (by + 12.0) as i32,
                |x, y| ((x - bx).hypot(y - by)) - br,
                |x, y, d| {
                    let hl = (-((x - (bx - 2.0)).powi(2) + (y - (by - 2.0)).powi(2)) / 6.0).exp();
                    let mut col = mix3(jade, [1.0, 1.0, 1.0], hl * 0.7);
                    let rim = smoothstep(-1.8, -0.2, d);
                    col = mix3(col, gold_trim, rim * 0.85);
                    [col[0], col[1], col[2], 1.0]
                },
            );
        }

        layers.push(p.into_trimmed_layer("躯干", &["身体"], false, BlendMode::Normal, 2));
    }

    // ------------------------------------------------------------------------
    // 3. 颈 (Neck)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        p.fill_sdf(
            210,
            345,
            302,
            436,
            |x, y| {
                let t = ((y - 350.0) / 80.0).clamp(0.0, 1.0);
                let hw = 25.0 + 7.5 * t * t;
                ((x - CX).abs() - hw).max(350.0 - y).max(y - 430.0)
            },
            |x, y, d| {
                let jaw_shadow = smoothstep(404.0, 366.0, y) * (1.0 - ((x - CX).abs() / 36.0).powi(2) * 0.3);
                let mut col = mix3(skin_base, skin_shadow, jaw_shadow.clamp(0.0, 1.0) * 0.72);
                let rim = smoothstep(-2.4, -0.3, d);
                col = mix3(col, skin_line, rim * 0.55);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer("颈", &["身体"], false, BlendMode::Normal, 3));
    }

    // ------------------------------------------------------------------------
    // 4. 耳 (Ear - 双耳)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        for &sign in &[-1.0f32, 1.0f32] {
            let ecx = CX + sign * 102.0;
            let ecy = 276.0;
            p.fill_sdf(
                (ecx - 26.0) as i32,
                (ecy - 34.0) as i32,
                (ecx + 26.0) as i32,
                (ecy + 34.0) as i32,
                |x, y| {
                    let dx = x - ecx;
                    let dy = y - ecy;
                    let rot = sign * -0.18;
                    let rx = dx * rot.cos() - dy * rot.sin();
                    let ry = dx * rot.sin() + dy * rot.cos();
                    sd_ellipse(rx, ry, 0.0, 0.0, 16.0, 27.0)
                },
                |x, y, d| {
                    let inner = (-((x - (ecx - sign * 3.0)) / 9.0).powi(2) - ((y - (ecy + 2.0)) / 14.0).powi(2)).exp();
                    let mut col = mix3(skin_base, skin_shadow, inner * 0.55);
                    let rim = smoothstep(-2.3, -0.3, d);
                    col = mix3(col, skin_line, rim * 0.58);
                    [col[0], col[1], col[2], 1.0]
                },
            );
        }
        layers.push(p.into_trimmed_layer("耳", &["头部"], false, BlendMode::Normal, 4));
    }

    // ------------------------------------------------------------------------
    // 5. 脸 (Face - 精致二次元鹅蛋微尖下巴 + 腮红 + 微鼻影)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        p.fill_sdf(
            142,
            128,
            370,
            386,
            |x, y| {
                let dx = x - CX;
                let dy = y - 246.0;
                // 上半饱满圆润、下半自然柔和收尖成甜美下巴
                if dy < 0.0 {
                    sd_ellipse(x, y, CX, 246.0, 102.0, 114.0)
                } else {
                    let t = (dy / 132.0).clamp(0.0, 1.2);
                    let half_w = 102.0 * (1.0 - 0.88 * t.powf(1.85)).max(0.01);
                    let d_side = dx.abs() - half_w;
                    let d_chin = sd_ellipse(x, y, CX, 250.0, 102.0, 128.0);
                    d_side.max(d_chin * 0.85)
                }
            },
            |x, y, d| {
                let ty = ((y - 135.0) / 245.0).clamp(0.0, 1.0);
                let mut col = mix3(skin_base, skin_warm, ty * 0.25);
                // 额顶发影微柔光
                let forehead = smoothstep(205.0, 148.0, y);
                col = mix3(col, skin_shadow, forehead * 0.20);
                // 柔美桃粉双颊腮红
                let blush_l = (-((x - (CX + 56.0)) / 24.0).powi(2) - ((y - 294.0) / 14.0).powi(2)).exp();
                let blush_r = (-((x - (CX - 56.0)) / 24.0).powi(2) - ((y - 294.0) / 14.0).powi(2)).exp();
                col = mix3(col, [0.99, 0.70, 0.73], (blush_l + blush_r).min(1.0) * 0.42);
                // 精致小巧微鼻点与淡鼻影
                let nose = (-((x - CX) / 2.6).powi(2) - ((y - 289.0) / 4.2).powi(2)).exp();
                col = mix3(col, skin_shadow, nose * 0.55);
                // 柔和下巴轮廓线
                let rim = smoothstep(-2.4, -0.3, d);
                col = mix3(col, skin_line, rim * 0.55);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer("脸", &["头部"], false, BlendMode::Normal, 5));
    }

    // ------------------------------------------------------------------------
    // 6. 口腔 (MouthInterior - 作为牙与舌的 Alpha Coverage 遮罩底)
    // ------------------------------------------------------------------------
    let mouth_cy = 326.0f32;
    {
        let mut p = CanvasPaint::new(W, H);
        p.fill_sdf(
            222,
            306,
            290,
            348,
            |x, y| {
                // 微微笑的柔弧口腔
                let dx = x - CX;
                let curve = (dx * dx) / 260.0; // 嘴角自然微微上挑
                let dy = (y - (mouth_cy - curve)) / 10.5;
                let nx = dx / 20.0;
                ((nx * nx + dy * dy).sqrt() - 1.0) * 10.5
            },
            |_, y, d| {
                let t = ((y - (mouth_cy - 10.0)) / 22.0).clamp(0.0, 1.0);
                let mut col = mix3([0.42, 0.13, 0.20], [0.64, 0.24, 0.30], t);
                let rim = smoothstep(-1.6, -0.2, d);
                col = mix3(col, [0.35, 0.12, 0.18], rim * 0.65);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer(
            "口腔",
            &["头部", "嘴部"],
            false,
            BlendMode::Normal,
            6,
        ));
    }

    // ------------------------------------------------------------------------
    // 7. 牙齿 (Teeth - clipping = true)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        p.fill_sdf(
            230,
            310,
            282,
            330,
            |x, y| sd_ellipse(x, y, CX, mouth_cy - 7.5, 19.0, 6.2),
            |_, y, _| {
                let t = ((y - (mouth_cy - 13.0)) / 11.0).clamp(0.0, 1.0);
                let col = mix3([0.96, 0.95, 0.97], [1.0, 0.99, 0.99], t);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer(
            "牙齿",
            &["头部", "嘴部"],
            true,
            BlendMode::Normal,
            7,
        ));
    }

    // ------------------------------------------------------------------------
    // 8. 舌头 (Tongue - clipping = true)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        p.fill_sdf(
            232,
            322,
            280,
            344,
            |x, y| sd_ellipse(x, y, CX, mouth_cy + 8.0, 16.0, 8.5),
            |_, y, _| {
                let t = ((y - mouth_cy) / 14.0).clamp(0.0, 1.0);
                let col = mix3([0.95, 0.56, 0.62], [0.85, 0.40, 0.48], t);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer(
            "舌头",
            &["头部", "嘴部"],
            true,
            BlendMode::Normal,
            8,
        ));
    }

    // 双眼中心：角色右眼在画面左 (202, 254)，角色左眼在画面右 (310, 254)
    let eye_centers = [(202.0f32, 254.0f32, -1.0f32), (310.0f32, 254.0f32, 1.0f32)];

    // ------------------------------------------------------------------------
    // 9. 眼白 (EyeWhite - 作为瞳孔与高光的 Alpha Coverage 遮罩底)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        for &(ecx, ecy, _side) in &eye_centers {
            p.fill_sdf(
                (ecx - 34.0) as i32,
                (ecy - 26.0) as i32,
                (ecx + 34.0) as i32,
                (ecy + 26.0) as i32,
                |x, y| {
                    // 上弧圆润饱满、下弧柔和的二次元杏仁眼白
                    let dx = (x - ecx) / 27.0;
                    let dy_scale = if y < ecy { 20.5 } else { 17.0 };
                    let dy = (y - ecy) / dy_scale;
                    ((dx * dx + dy * dy).sqrt() - 1.0) * 18.0
                },
                |_, y, _| {
                    // 上眼睑自然投射浅薰衣草灰投影
                    let top_shade = smoothstep(ecy - 4.0, ecy - 19.0, y);
                    let col = mix3([0.99, 0.99, 1.0], [0.85, 0.84, 0.93], top_shade * 0.72);
                    [col[0], col[1], col[2], 1.0]
                },
            );
        }
        layers.push(p.into_trimmed_layer(
            "眼白",
            &["头部", "眼睛"],
            false,
            BlendMode::Normal,
            9,
        ));
    }

    // ------------------------------------------------------------------------
    // 10. 瞳孔 (EyeIris - 宝石紫渐变虹膜, clipping = true)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        for &(ecx, ecy, _side) in &eye_centers {
            p.fill_sdf(
                (ecx - 24.0) as i32,
                (ecy - 24.0) as i32,
                (ecx + 24.0) as i32,
                (ecy + 24.0) as i32,
                |x, y| sd_ellipse(x, y, ecx, ecy + 1.0, 16.5, 18.5),
                |x, y, d| {
                    let nx = (x - ecx) / 16.5;
                    let ny = (y - (ecy + 1.0)) / 18.5;
                    let r = (nx * nx + ny * ny).sqrt();
                    let ty = ((ny + 1.0) * 0.5).clamp(0.0, 1.0);
                    // 上深靛紫 → 中宝石紫 → 下莹亮丁香淡紫月牙
                    let mut col = if ty < 0.52 {
                        mix3([0.16, 0.12, 0.34], [0.43, 0.28, 0.72], ty / 0.52)
                    } else {
                        mix3([0.43, 0.28, 0.72], [0.76, 0.62, 0.98], (ty - 0.52) / 0.48)
                    };
                    // 下月牙星透光带
                    let crescent = smoothstep(0.15, 0.65, ny) * smoothstep(0.95, 0.55, r);
                    col = mix3(col, [0.90, 0.84, 1.0], crescent * 0.55);
                    // 中心深邃瞳仁
                    let pupil = smoothstep(0.46, 0.26, r);
                    col = mix3(col, [0.10, 0.08, 0.22], pupil * 0.90);
                    // 虹膜外圈深紫勾边
                    let rim = smoothstep(-2.6, -0.3, d);
                    col = mix3(col, [0.12, 0.09, 0.26], rim * 0.88);
                    [col[0], col[1], col[2], 1.0]
                },
            );
        }
        layers.push(p.into_trimmed_layer(
            "瞳孔",
            &["头部", "眼睛"],
            true,
            BlendMode::Normal,
            10,
        ));
    }

    // ------------------------------------------------------------------------
    // 11. 眼高光 (EyeHighlight - 星眸双点高光, clipping = true)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        for &(ecx, ecy, _side) in &eye_centers {
            // 主椭圆大高光（左上）
            p.fill_sdf(
                (ecx - 18.0) as i32,
                (ecy - 18.0) as i32,
                (ecx + 8.0) as i32,
                (ecy + 6.0) as i32,
                |x, y| sd_ellipse(x, y, ecx - 6.5, ecy - 6.0, 5.2, 4.4),
                |_, _, _| [1.0, 1.0, 1.0, 0.96],
            );
            // 右下小星点
            p.fill_sdf(
                (ecx - 2.0) as i32,
                (ecy + 2.0) as i32,
                (ecx + 18.0) as i32,
                (ecy + 18.0) as i32,
                |x, y| sd_ellipse(x, y, ecx + 7.5, ecy + 8.0, 2.6, 2.6),
                |_, _, _| [0.94, 0.96, 1.0, 0.90],
            );
        }
        layers.push(p.into_trimmed_layer(
            "眼高光",
            &["头部", "眼睛"],
            true,
            BlendMode::Normal,
            11,
        ));
    }

    // ------------------------------------------------------------------------
    // 12. 睫毛 (EyeLash - 羽感浓密上睫毛 + 眼尾微挑 + 细双眼皮 + 轻下睫)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        let lash_col = [0.13, 0.11, 0.24];
        for &(ecx, ecy, side) in &eye_centers {
            let inner_x = ecx - side * 27.0;
            let outer_x = ecx + side * 31.0;
            // 主上睫毛弧线
            p.stroke_quad_bezier(
                [inner_x, ecy - 6.0],
                [ecx + side * 2.0, ecy - 27.0],
                [outer_x, ecy - 9.0],
                2.0,
                4.2,
                2.8,
                36,
                |_, _, _| [lash_col[0], lash_col[1], lash_col[2], 1.0],
            );
            // 眼尾俏皮微翘睫羽
            p.stroke_quad_bezier(
                [outer_x - side * 3.0, ecy - 10.0],
                [outer_x + side * 4.0, ecy - 12.0],
                [outer_x + side * 8.0, ecy - 16.5],
                2.2,
                1.4,
                0.5,
                16,
                |_, _, _| [lash_col[0], lash_col[1], lash_col[2], 0.95],
            );
            // 细雅双眼皮褶线
            p.stroke_quad_bezier(
                [inner_x + side * 4.0, ecy - 15.0],
                [ecx, ecy - 32.0],
                [outer_x - side * 4.0, ecy - 18.0],
                0.6,
                1.0,
                0.6,
                24,
                |_, _, _| [0.36, 0.24, 0.36, 0.72],
            );
            // 下眼角柔和轻描
            p.stroke_quad_bezier(
                [inner_x + side * 8.0, ecy + 14.0],
                [ecx + side * 2.0, ecy + 18.5],
                [outer_x - side * 5.0, ecy + 13.0],
                0.5,
                1.1,
                0.7,
                22,
                |_, _, _| [0.32, 0.22, 0.38, 0.68],
            );
        }
        layers.push(p.into_trimmed_layer(
            "睫毛",
            &["头部", "眼睛"],
            false,
            BlendMode::Normal,
            12,
        ));
    }

    // ------------------------------------------------------------------------
    // 13. 眉毛 (Eyebrow - 温柔细弯双眉)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        let brow_col = [0.20, 0.21, 0.39];
        for &(ecx, ecy, side) in &eye_centers {
            let inner_x = ecx - side * 22.0;
            let outer_x = ecx + side * 26.0;
            p.stroke_quad_bezier(
                [inner_x, ecy - 34.0],
                [ecx + side * 2.0, ecy - 41.5],
                [outer_x, ecy - 35.5],
                1.8,
                2.3,
                1.1,
                28,
                |_, _, _| [brow_col[0], brow_col[1], brow_col[2], 0.94],
            );
        }
        layers.push(p.into_trimmed_layer(
            "眉毛",
            &["头部", "眉毛"],
            false,
            BlendMode::Normal,
            13,
        ));
    }

    // ------------------------------------------------------------------------
    // 14. 侧发 (HairSide - 左右垂落脸颊两侧的长鬓发)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        for &side in &[-1.0f32, 1.0f32] {
            p.fill_sdf(
                if side < 0.0 { 112 } else { 320 },
                156,
                if side < 0.0 { 192 } else { 400 },
                492,
                |x, y| {
                    let t = ((y - 165.0) / 310.0).clamp(0.0, 1.1);
                    // 鬓发中心线微微向脸颊内弯后再自然下垂收尖
                    let spine_x = CX + side * (104.0 - 9.0 * (t * std::f32::consts::PI).sin() + 10.0 * t);
                    let half_w = 24.0 * (1.0 - t.powf(1.55)).max(0.0) * smoothstep(-0.05, 0.12, t);
                    let d_x = (x - spine_x).abs() - half_w;
                    let d_y = (165.0 - y).max(y - 476.0);
                    d_x.max(d_y)
                },
                |x, y, d| {
                    let t = ((y - 165.0) / 310.0).clamp(0.0, 1.0);
                    let mut col = mix3(hair_top, hair_tip, t * 0.88);
                    // 鬓发高光丝带
                    let hl = (-((y - 255.0) / 22.0).powi(2)).exp()
                        * (0.5 + 0.5 * ((x - CX) * 0.15).cos());
                    col = mix3(col, [0.76, 0.78, 0.99], hl * 0.42);
                    let rim = smoothstep(-2.4, -0.3, d);
                    col = mix3(col, hair_line, rim * 0.65);
                    [col[0], col[1], col[2], 1.0]
                },
            );
        }
        layers.push(p.into_trimmed_layer("侧发", &["头发"], false, BlendMode::Normal, 14));
    }

    // ------------------------------------------------------------------------
    // 15. 前发 (HairFront - 空气感多层刘海 + 天使环高光)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        // 顶部发冠 + 5 缕空气感交错刘海发束
        let strands: &[(f32, f32, f32, f32)] = &[
            // (root_x, tip_x, tip_y, width)
            (CX - 76.0, CX - 92.0, 266.0, 24.0),
            (CX - 42.0, CX - 56.0, 234.0, 23.0),
            (CX - 6.0, CX - 10.0, 242.0, 26.0),
            (CX + 34.0, CX + 44.0, 232.0, 24.0),
            (CX + 74.0, CX + 90.0, 268.0, 25.0),
        ];

        p.fill_sdf(
            132,
            72,
            380,
            280,
            |x, y| {
                // 头顶弧形发冠
                let crown = sd_ellipse(x, y, CX, 198.0, 114.0, 116.0).max(y - 196.0);
                let mut best = crown;
                for &(rx, tx, ty, w) in strands {
                    let t = ((y - 118.0) / (ty - 118.0)).clamp(0.0, 1.08);
                    if y >= 115.0 && y <= ty + 4.0 {
                        let cx_s = rx + (tx - rx) * t * t;
                        let hw = w * (1.0 - t.powf(1.65)).max(0.0);
                        let ds = ((x - cx_s).abs() - hw).max(118.0 - y).max(y - ty);
                        best = best.min(ds);
                    }
                }
                best
            },
            |x, y, d| {
                let ty = ((y - 82.0) / 188.0).clamp(0.0, 1.0);
                let mut col = mix3(hair_top, hair_mid, ty * 0.9);
                // 柔和天使环发顶高光
                let halo_y = 160.0 + ((x - CX) / 96.0).powi(2) * 18.0;
                let halo = (-((y - halo_y) / 11.0).powi(2)).exp()
                    * (0.55 + 0.45 * ((x - CX) * 0.14).cos())
                    * smoothstep(106.0, 42.0, (x - CX).abs());
                col = mix3(col, [0.78, 0.80, 1.0], halo * 0.56);
                let rim = smoothstep(-2.4, -0.3, d);
                col = mix3(col, hair_line, rim * 0.65);
                [col[0], col[1], col[2], 1.0]
            },
        );
        layers.push(p.into_trimmed_layer("前发", &["头发"], false, BlendMode::Normal, 15));
    }

    // ------------------------------------------------------------------------
    // 16. 蓝蝴蝶发饰 (Accessory - 冰蓝晶莹蝴蝶发饰)
    // ------------------------------------------------------------------------
    {
        let mut p = CanvasPaint::new(W, H);
        let bcx = 340.0f32;
        let bcy = 156.0f32;
        let tilt = 0.28f32; // 俏皮斜别角度
        let wing_outer = [0.22, 0.58, 0.96];
        let wing_inner = [0.68, 0.92, 1.00];
        let wing_rim = [0.10, 0.28, 0.58];

        p.fill_sdf(
            290,
            110,
            394,
            210,
            |x, y| {
                let dx = x - bcx;
                let dy = y - bcy;
                let lx = dx * tilt.cos() + dy * tilt.sin();
                let ly = -dx * tilt.sin() + dy * tilt.cos();
                // 蝴蝶四翼（上两片大翼 + 下两片圆润小翼）
                let ul = sd_ellipse(lx, ly, -16.0, -9.0, 19.0, 12.0);
                let ur = sd_ellipse(lx, ly, 16.0, -9.0, 19.0, 12.0);
                let ll = sd_ellipse(lx, ly, -12.0, 10.0, 13.0, 10.0);
                let lr = sd_ellipse(lx, ly, 12.0, 10.0, 13.0, 10.0);
                let body = sd_ellipse(lx, ly, 0.0, 1.0, 4.2, 14.0);
                ul.min(ur).min(ll).min(lr).min(body)
            },
            |x, y, d| {
                let r = ((x - bcx).hypot(y - bcy) / 34.0).clamp(0.0, 1.0);
                let mut col = mix3(wing_inner, wing_outer, r);
                // 珍珠中心亮点
                let pearl = (-((x - bcx).powi(2) + (y - bcy).powi(2)) / 24.0).exp();
                col = mix3(col, [0.97, 0.99, 1.0], pearl * 0.85);
                let rim = smoothstep(-2.0, -0.2, d);
                col = mix3(col, wing_rim, rim * 0.72);
                [col[0], col[1], col[2], 0.96]
            },
        );
        // 纤细光脉触角
        p.stroke_quad_bezier(
            [bcx - 2.0, bcy - 10.0],
            [bcx - 10.0, bcy - 22.0],
            [bcx - 16.0, bcy - 25.0],
            1.1,
            0.8,
            0.5,
            12,
            |_, _, _| [0.76, 0.94, 1.0, 0.9],
        );
        p.stroke_quad_bezier(
            [bcx + 4.0, bcy - 10.0],
            [bcx + 12.0, bcy - 23.0],
            [bcx + 18.0, bcy - 24.0],
            1.1,
            0.8,
            0.5,
            12,
            |_, _, _| [0.76, 0.94, 1.0, 0.9],
        );
        layers.push(p.into_trimmed_layer(
            "蓝蝴蝶发饰",
            &["头发"],
            false,
            BlendMode::Normal,
            16,
        ));
    }

    PsdDocument {
        width: W as u32,
        height: H as u32,
        layers,
    }
}

/// 一键生成 16 层规范演示二次元角色的标准 `.psd` 文件字节与对应 `PsdDocument`。
pub fn generate_demo_character_psd() -> Result<(PsdDocument, Vec<u8>)> {
    let doc = generate_demo_character_layers();
    let bytes = write_psd(&doc)?;
    Ok((doc, bytes))
}

#[derive(Debug, serde::Deserialize)]
struct IndustrialLayerManifest {
    width: u32,
    height: u32,
    layers: Vec<IndustrialLayerEntry>,
}

#[derive(Debug, serde::Deserialize)]
struct IndustrialLayerEntry {
    index: u32,
    name: String,
    file: String,
    left: i32,
    top: i32,
    #[serde(default)]
    clipping: bool,
    #[serde(default)]
    folder_path: Vec<String>,
    #[serde(default)]
    blend_mode: Option<BlendMode>,
    #[serde(default)]
    opacity: Option<u8>,
}

fn infer_industrial_blend_mode(entry: &IndustrialLayerEntry) -> BlendMode {
    if let Some(bm) = entry.blend_mode {
        return bm;
    }
    let low = entry.name.to_lowercase();
    if low.contains("shadow")
        || low.contains("阴影")
        || low.contains("发影")
        || low.contains("颈影")
        || low.contains("影")
        || low.contains("그림자")
    {
        return BlendMode::Multiply;
    }
    if low.contains("screen")
        || low.contains("highlight")
        || low.contains("glow")
        || low.contains("specular")
        || low.contains("高光")
        || low.contains("星光")
        || low.contains("ハイライト")
        || low.contains("하이라이트")
    {
        return BlendMode::Screen;
    }
    BlendMode::Normal
}

fn reject_symlink_and_canonicalize(
    path: &std::path::Path,
    label: &str,
) -> Result<std::path::PathBuf> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| {
        RigError::Psd(format!(
            "inspect {label} '{}' failed: {e}",
            path.display()
        ))
    })?;
    if meta.file_type().is_symlink() {
        return Err(RigError::Psd(format!(
            "refusing symlink for {label} '{}'",
            path.display()
        )));
    }
    std::fs::canonicalize(path).map_err(|e| {
        RigError::Psd(format!(
            "canonicalize {label} '{}' failed: {e}",
            path.display()
        ))
    })
}

fn validate_industrial_layer_png_filename(file: &str) -> Result<()> {
    if file.is_empty()
        || file.chars().any(char::is_control)
        || file.contains(':')
        || file.contains('/')
        || file.contains('\\')
        || file == "."
        || file == ".."
        || file.contains("..")
    {
        return Err(RigError::Psd(format!(
            "unsafe layer filename '{file}' in layers_manifest.json"
        )));
    }
    let rel = std::path::Path::new(file);
    let mut comps = rel.components();
    let single_normal = matches!(comps.next(), Some(std::path::Component::Normal(_)))
        && comps.next().is_none();
    if !single_normal {
        return Err(RigError::Psd(format!(
            "layer filename '{file}' must be a single normal path component"
        )));
    }
    let is_png = rel
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !is_png {
        return Err(RigError::Psd(format!(
            "layer filename '{file}' must have .png extension"
        )));
    }
    Ok(())
}

/// 读取 SoulRig v3 工业拆件产线目录 (`layers_manifest.json` + `layers/*.png`)，
/// 严格按 Cubism 5 图层组与 Clipping 规范打包成无损标准 8-bit RGBA `.psd` 文件字节。
pub fn pack_industrial_layers_dir_to_psd(dir: &std::path::Path) -> Result<(PsdDocument, Vec<u8>)> {
    let canon_dir = reject_symlink_and_canonicalize(dir, "industrial layers root")?;
    if !canon_dir.is_dir() {
        return Err(RigError::Psd(format!(
            "industrial layers root '{}' is not a directory",
            dir.display()
        )));
    }

    let manifest_path = dir.join("layers_manifest.json");
    let canon_manifest = reject_symlink_and_canonicalize(&manifest_path, "layers_manifest.json")?;
    if !canon_manifest.starts_with(&canon_dir) || !canon_manifest.is_file() {
        return Err(RigError::Psd(format!(
            "layers_manifest.json '{}' escapes industrial layers root or is not a regular file",
            manifest_path.display()
        )));
    }
    let raw = std::fs::read(&canon_manifest).map_err(|e| {
        RigError::Psd(format!(
            "read industrial layers_manifest.json failed ({}): {e}",
            manifest_path.display()
        ))
    })?;
    let manifest: IndustrialLayerManifest = serde_json::from_slice(&raw)
        .map_err(|e| RigError::Psd(format!("parse layers_manifest.json failed: {e}")))?;

    if manifest.width == 0
        || manifest.height == 0
        || manifest.width > MAX_PSD_DIMENSION
        || manifest.height > MAX_PSD_DIMENSION
    {
        return Err(RigError::Psd(format!(
            "invalid industrial canvas size {}x{}",
            manifest.width, manifest.height
        )));
    }
    if manifest.layers.is_empty() || manifest.layers.len() > MAX_PSD_LAYER_COUNT {
        return Err(RigError::Psd(format!(
            "invalid industrial layer count {}",
            manifest.layers.len()
        )));
    }

    let layers_dir = dir.join("layers");
    let canon_layers_dir = reject_symlink_and_canonicalize(&layers_dir, "industrial layers dir")?;
    if !canon_layers_dir.starts_with(&canon_dir) || !canon_layers_dir.is_dir() {
        return Err(RigError::Psd(format!(
            "industrial layers dir '{}' escapes root or is not a directory",
            layers_dir.display()
        )));
    }

    let mut psd_layers = Vec::with_capacity(manifest.layers.len());
    let mut total_pixels: usize = 0;

    for entry in &manifest.layers {
        // 安全门禁：单一 Normal .png 文件名、拒绝符号链接与路径越界、解码前先预检尺寸防 OOM 炸弹
        validate_industrial_layer_png_filename(&entry.file)?;
        let img_path = canon_layers_dir.join(&entry.file);
        let canon_img = reject_symlink_and_canonicalize(&img_path, &entry.file)?;
        if !canon_img.starts_with(&canon_layers_dir) || !canon_img.is_file() {
            return Err(RigError::Psd(format!(
                "layer image '{}' escapes layers directory or is not a regular file",
                entry.file
            )));
        }

        let probe_reader = image::ImageReader::open(&canon_img)
            .map_err(|e| {
                RigError::Psd(format!(
                    "open layer PNG '{}' failed: {e}",
                    img_path.display()
                ))
            })?
            .with_guessed_format()
            .map_err(|e| {
                RigError::Psd(format!(
                    "detect layer PNG '{}' format failed: {e}",
                    img_path.display()
                ))
            })?;
        if probe_reader.format() != Some(image::ImageFormat::Png) {
            return Err(RigError::Psd(format!(
                "layer image '{}' must be a valid PNG file",
                entry.file
            )));
        }
        let (w, h) = probe_reader.into_dimensions().map_err(|e| {
            RigError::Psd(format!(
                "read layer PNG '{}' dimensions failed: {e}",
                img_path.display()
            ))
        })?;
        if w == 0 || h == 0 || w > MAX_PSD_DIMENSION || h > MAX_PSD_DIMENSION {
            return Err(RigError::Psd(format!(
                "industrial layer '{}' dimensions {}x{} exceed limit 1..={MAX_PSD_DIMENSION}",
                entry.file, w, h
            )));
        }
        let layer_pixels = (w as usize).checked_mul(h as usize).ok_or_else(|| {
            RigError::Psd(format!(
                "industrial layer '{}' pixel count overflow ({w}x{h})",
                entry.file
            ))
        })?;
        total_pixels = total_pixels.checked_add(layer_pixels).ok_or_else(|| {
            RigError::Psd("industrial layers cumulative pixel count overflow".into())
        })?;
        if total_pixels > MAX_PSD_TOTAL_PIXELS {
            return Err(RigError::Psd(format!(
                "industrial layers exceed pixel budget ({total_pixels} > {MAX_PSD_TOTAL_PIXELS})"
            )));
        }

        let img = image::ImageReader::open(&canon_img)
            .map_err(|e| {
                RigError::Psd(format!(
                    "reopen layer PNG '{}' failed: {e}",
                    img_path.display()
                ))
            })?
            .with_guessed_format()
            .map_err(|e| {
                RigError::Psd(format!(
                    "detect layer PNG '{}' format failed: {e}",
                    img_path.display()
                ))
            })?
            .decode()
            .map_err(|e| {
                RigError::Psd(format!(
                    "decode layer PNG '{}' failed: {e}",
                    img_path.display()
                ))
            })?
            .to_rgba8();
        if img.width() != w || img.height() != h {
            return Err(RigError::Psd(format!(
                "industrial layer '{}' decoded dimensions {}x{} mismatch header {}x{}",
                entry.file,
                img.width(),
                img.height(),
                w,
                h
            )));
        }
        let folder_path = if !entry.folder_path.is_empty() {
            entry.folder_path.clone()
        } else {
            default_cubism_folder_for_layer(&entry.name)
        };
        let blend_mode = infer_industrial_blend_mode(entry);
        let raw_blend_key = psd_key_from_blend_mode(blend_mode);
        psd_layers.push(PsdLayer {
            name: entry.name.clone(),
            folder_path,
            left: entry.left,
            top: entry.top,
            width: w,
            height: h,
            opacity: entry.opacity.unwrap_or(255),
            visible: true,
            clipping: entry.clipping,
            blend_mode,
            raw_blend_key,
            layer_id: Some(entry.index),
            rgba: img.into_raw(),
        });
    }

    let doc = PsdDocument {
        width: manifest.width,
        height: manifest.height,
        layers: psd_layers,
    };
    let bytes = write_psd(&doc)?;
    Ok((doc, bytes))
}

fn default_cubism_folder_for_layer(name: &str) -> Vec<String> {
    let low = name.to_ascii_lowercase();
    if low.starts_with("hair_back") {
        vec!["后发".into()]
    } else if low.starts_with("hair_") || low.starts_with("accessory") {
        vec!["前发与发饰".into()]
    } else if low.starts_with("eye_") || low.starts_with("eyebrow") {
        vec!["眼眉".into()]
    } else if low.starts_with("mouth") || low == "teeth" || low == "tongue" {
        vec!["口腔".into()]
    } else if low == "face" || low.starts_with("ear_") || low == "nose" || low == "blush" {
        vec!["头部".into()]
    } else {
        vec!["身体与四肢".into()]
    }
}

#[cfg(test)]
mod industrial_pack_security_tests {
    use super::*;

    /// 仅构造合法 PNG 签名 + IHDR 头部块 + 极小占位 IDAT 块（绝不分配真实像素缓冲），
    /// 用于验证 `into_dimensions` 在真正像素解压之前就拦截超尺寸 / 超像素预算的 PNG 炸弹。
    fn make_ihdr_only_png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let push_chunk = |buf: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]| {
            buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
            buf.extend_from_slice(tag);
            buf.extend_from_slice(data);
            let mut hasher = crc32fast::Hasher::new();
            hasher.update(tag);
            hasher.update(data);
            buf.extend_from_slice(&hasher.finalize().to_be_bytes());
        };
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.push(8); // bit depth
        ihdr.push(6); // RGBA
        ihdr.push(0); // compression
        ihdr.push(0); // filter
        ihdr.push(0); // interlace
        push_chunk(&mut out, b"IHDR", &ihdr);
        // png crate 在读取头部时会确认存在 IDAT 块，但 `into_dimensions()` 不会解压其中的数据
        push_chunk(&mut out, b"IDAT", b"\x78\x9c\x03\x00\x00\x00\x00\x01");
        push_chunk(&mut out, b"IEND", &[]);
        out
    }

    #[test]
    fn pack_industrial_layers_rejects_bad_filenames_non_png_and_oversized_png_before_decode() {
        let tmp = std::env::temp_dir().join(format!(
            "soulrig_psd_sec_test_{}",
            uuid::Uuid::new_v4()
        ));
        let layers = tmp.join("layers");
        std::fs::create_dir_all(&layers).unwrap();

        let write_manifest = |entries: serde_json::Value| {
            let m = serde_json::json!({
                "width": 512,
                "height": 512,
                "layers": entries
            });
            std::fs::write(
                tmp.join("layers_manifest.json"),
                serde_json::to_vec_pretty(&m).unwrap(),
            )
            .unwrap();
        };

        // 1. 拒绝含冒号的 ADS/驱动器前缀样式名 `a:b.png`
        write_manifest(serde_json::json!([{
            "index": 1, "name": "face", "file": "a:b.png", "left": 0, "top": 0
        }]));
        let err = pack_industrial_layers_dir_to_psd(&tmp).unwrap_err();
        assert!(err.to_string().contains("unsafe layer filename"), "{err}");

        // 2. 拒绝非 .png 扩展名 `layer.jpg`
        std::fs::write(layers.join("layer.jpg"), b"not-a-png").unwrap();
        write_manifest(serde_json::json!([{
            "index": 1, "name": "face", "file": "layer.jpg", "left": 0, "top": 0
        }]));
        let err = pack_industrial_layers_dir_to_psd(&tmp).unwrap_err();
        assert!(err.to_string().contains(".png"), "{err}");

        // 3. 拒绝路径穿越与子目录
        for bad in ["../escape.png", "sub/a.png", "sub\\a.png", "..", "."] {
            write_manifest(serde_json::json!([{
                "index": 1, "name": "face", "file": bad, "left": 0, "top": 0
            }]));
            assert!(
                pack_industrial_layers_dir_to_psd(&tmp).is_err(),
                "must reject {bad}"
            );
        }

        // 4. 拒绝单边超过 MAX_PSD_DIMENSION 的 PNG 头部炸弹（无 IDAT 也不触发 OOM）
        std::fs::write(layers.join("bomb_dim.png"), make_ihdr_only_png(20_000, 20_000)).unwrap();
        write_manifest(serde_json::json!([{
            "index": 1, "name": "face", "file": "bomb_dim.png", "left": 0, "top": 0
        }]));
        let err = pack_industrial_layers_dir_to_psd(&tmp).unwrap_err();
        assert!(err.to_string().contains("exceed limit"), "{err}");

        // 5. 拒绝多图层累计像素超过 MAX_PSD_TOTAL_PIXELS（10000x4000 * 2 = 80M > 64M）
        // 第 1 张虽未超单边但无 IDAT，先写第 1 张为合法 1x1? 不，注意每层会在 decode 前就检查累计预算，
        // 为验证“累计像素超预算在解码第 2 张前就被拒绝”，第 1 张给真实 4096x1（不，16000x2000 太大），
        // 我们放第 1 张真实 8x8 PNG，第 2 张 IHDR=16000x4001（单边<=16384，单张 64,016,000 > 64,000,000）！
        let tiny = image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 255, 255, 255]));
        tiny.save(layers.join("ok_tiny.png")).unwrap();
        std::fs::write(
            layers.join("bomb_budget.png"),
            make_ihdr_only_png(16_000, 4_001),
        )
        .unwrap();
        write_manifest(serde_json::json!([
            { "index": 1, "name": "body", "file": "ok_tiny.png", "left": 0, "top": 0 },
            { "index": 2, "name": "face", "file": "bomb_budget.png", "left": 0, "top": 0 }
        ]));
        let err = pack_industrial_layers_dir_to_psd(&tmp).unwrap_err();
        assert!(err.to_string().contains("pixel budget"), "{err}");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
