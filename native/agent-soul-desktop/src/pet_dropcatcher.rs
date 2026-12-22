//! Phase 2 生产级独立无激活 COM `DropCatcher` + `.lnk`/符号链接敏感路径校验。
//!
//! 硬红线（严格遵守 RFC §2.3 & §4）：
//! - 严禁使用 `WH_MOUSE_LL` / `WH_KEYBOARD_LL` 全局钩子；
//! - 严禁对已由 `winit` 注册拖放的 Avatar 主窗二次调用 `RegisterDragDrop` 或瞬态改 WGL 窗口样式；
//! - 独立无激活 `DropCatcher` HWND（`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED` + `LWA_ALPHA = 1`）
//!   自持原生 Win32 COM `IDropTarget`，在物理像素坐标系下按双阶防误触策略按需 arm；
//! - 全链路有序事件队列（`DragEnter` / `DragLeave` / `Dropped`），根治 `DraggingOver` 滞留缺陷；
//! - 零新增 crate 依赖，全部 Win32 / OLE / Shell API 通过 `#[link(name = "...")] extern "system"` 声明。

use crate::pet_window::RectPx;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

/// 与服务端 `/api/attachments/stage` 严格对齐的单张图片字节上限（8 MiB）。
pub const MAX_STAGE_IMAGE_BYTES: usize = 8 * 1024 * 1024;
/// 拖入文本截断上限（32 KiB，防止超大剪贴板文本撑爆内存）。
pub const MAX_DROP_TEXT_BYTES: usize = 32 * 1024;
/// `CF_DIB` 原始未压缩内存拷贝安全上限（32 MiB，防恶意超大 DIB 导致 OOM）。
const MAX_RAW_DIB_COPY_BYTES: usize = 32 * 1024 * 1024;
/// 单次 `CF_HDROP` 最多读取文件数。
const MAX_DROP_FILES_COUNT: usize = 32;

// ═════════════════════════════════════════════════════════════════════════════
// 1. 载荷类型、有序事件队列与双阶防误触探测状态机
// ═════════════════════════════════════════════════════════════════════════════

/// COM `IDropTarget::Drop` 真实提取的多格式载荷。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropPayload {
    Files(Vec<PathBuf>),
    ImageBytes {
        filename: String,
        mime: String,
        bytes: Vec<u8>,
    },
    Text(String),
}

/// 独立 `DropCatcher` 有序事件（取代 PoC 的单布尔标志，确保每次 `DragLeave` / `Dropped` 必重置状态机）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropCatcherEvent {
    DragEnter,
    DragLeave,
    Dropped(DropPayload),
}

/// COM 回调与 UI 主循环之间的共享事件队列与遥测计数。
#[derive(Debug, Default)]
pub struct DropCatcherShared {
    pub events: Vec<DropCatcherEvent>,
    pub drag_enter_count: u32,
    pub drag_over_count: u32,
    pub drag_leave_count: u32,
    pub drop_count: u32,
    pub last_enter_supported: bool,
}

impl DropCatcherShared {
    /// 按 FIFO 顺序取出并清空当前累积的全部事件。
    pub fn drain_events(&mut self) -> Vec<DropCatcherEvent> {
        std::mem::take(&mut self.events)
    }
}

/// 双阶防误触探测状态机状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropCatcherState {
    Idle,
    DwellPending { started_ms: u64 },
    Armed { armed_at_ms: u64, via_tier1: bool },
    DraggingOver,
    SelfLockedUntilRelease,
}

/// 每帧送入 `DropCatcherArbiter` 的纯数据探测样本（脱离 Win32 句柄，可 100% 无头单测）。
#[derive(Debug, Clone, Copy, Default)]
pub struct DragProbeSample {
    pub sys_drag_image_visible: bool,
    pub lbutton_down: bool,
    pub alt_held: bool,
    pub cursor_in_loose_silhouette: bool,
    pub fg_gui_in_movesize: bool,
    pub fg_is_game_or_creative: bool,
    pub fg_is_privacy: bool,
    /// 前台窗口归属本桌宠进程（如 InputWing / 暂存闸门聚焦）或本次左键按下起手于可交互 Live2D 角色自身：
    /// 无系统 `SysDragImage` 时绝不 arm `DropCatcher`，防止吞掉桌宠自身拖动与摸头交互。
    pub fg_is_self_interaction: bool,
    pub now_ms: u64,
}

/// 独立 `DropCatcher` 探测仲裁器：
/// - Tier 1：`SysDragImage` 可见窗优先 arm（仍避开 `privacy` 窗）；
/// - Tier 2：`VK_LBUTTON` 按下 + 宽松轮廓内驻留 `150ms`（严格排除 `GUI_INMOVESIZE`、`game`、`creative`、`privacy`）；
/// - 自锁退避：arm 后 `100ms` 未收到 `DragEnter` 立刻自锁至左键松开；
/// - `Alt` 手动投喂兜底：左键拖动（或 `SysDragImage`）期间按住 `Alt` 绕过驻留与创作窗排除，但不拦 `privacy` 窗；
/// - 收到 `DragLeave` 或 `Dropped` 时必然将 `DraggingOver` 重置回 `Idle`。
#[derive(Debug, Clone)]
pub struct DropCatcherArbiter {
    pub state: DropCatcherState,
    pub dwell_ms: u64,
    pub arm_timeout_ms: u64,
    pub self_lock_count: u32,
    pub tier1_arm_count: u32,
    pub tier2_arm_count: u32,
    pub alt_arm_count: u32,
    dragging_release_seen_ms: Option<u64>,
}

impl Default for DropCatcherArbiter {
    fn default() -> Self {
        Self {
            state: DropCatcherState::Idle,
            dwell_ms: 150,
            arm_timeout_ms: 100,
            self_lock_count: 0,
            tier1_arm_count: 0,
            tier2_arm_count: 0,
            alt_arm_count: 0,
            dragging_release_seen_ms: None,
        }
    }
}

impl DropCatcherArbiter {
    pub fn should_catch_window_be_armed(&self) -> bool {
        matches!(
            self.state,
            DropCatcherState::Armed { .. } | DropCatcherState::DraggingOver
        )
    }

    pub fn on_drag_enter(&mut self) {
        if self.should_catch_window_be_armed() {
            self.state = DropCatcherState::DraggingOver;
            self.dragging_release_seen_ms = None;
        }
    }

    pub fn on_drag_leave_or_drop(&mut self) {
        self.state = DropCatcherState::Idle;
        self.dragging_release_seen_ms = None;
    }

    pub fn reset(&mut self) {
        self.state = DropCatcherState::Idle;
        self.dragging_release_seen_ms = None;
    }

    pub fn step(&mut self, s: DragProbeSample) -> bool {
        // 1. DraggingOver 期间保持承接，直到显式收到 DragLeave / Dropped；
        //    附带 400ms 松键看门狗防止源进程崩溃导致永久滞留。
        if self.state == DropCatcherState::DraggingOver {
            if s.lbutton_down || s.sys_drag_image_visible {
                self.dragging_release_seen_ms = None;
                return true;
            }
            let started = *self.dragging_release_seen_ms.get_or_insert(s.now_ms);
            if s.now_ms.saturating_sub(started) >= 400 {
                self.state = DropCatcherState::Idle;
                self.dragging_release_seen_ms = None;
                return false;
            }
            return true;
        }

        // 2. 左键松开且无系统拖拽图时立刻解除自锁与待命
        if !s.lbutton_down && !s.sys_drag_image_visible {
            self.state = DropCatcherState::Idle;
            self.dragging_release_seen_ms = None;
            return false;
        }

        // 2b. 本桌宠自身前台交互（如暂存闸门/InputWing 聚焦，或左键起手按在 Live2D 角色自身准备拖动）：
        //     仅当操作系统确实存在外部 SysDragImage 拖拽时才允许接物，否则绝不弹出隐形 DropCatcher 抢鼠标。
        if s.fg_is_self_interaction && !s.sys_drag_image_visible {
            self.state = DropCatcherState::Idle;
            self.dragging_release_seen_ms = None;
            return false;
        }

        // 3. Alt 手动投喂兜底（绕过 150ms 驻留 / 创作窗排除 / 自锁，但绝不拦截隐私窗或拖窗）
        if s.alt_held && s.cursor_in_loose_silhouette && !s.fg_is_privacy && !s.fg_gui_in_movesize {
            if !self.should_catch_window_be_armed() {
                self.state = DropCatcherState::Armed {
                    armed_at_ms: s.now_ms,
                    via_tier1: false,
                };
                self.alt_arm_count = self.alt_arm_count.saturating_add(1);
            }
            return true;
        }

        // 4. 当次按键周期已自锁：维持静默直至松键
        if self.state == DropCatcherState::SelfLockedUntilRelease {
            return false;
        }

        // 5. 已 arm 状态检查：移出轮廓立即撤防；超过 100ms 未收 DragEnter 立刻自锁
        if let DropCatcherState::Armed { armed_at_ms, .. } = self.state {
            if !s.cursor_in_loose_silhouette {
                self.state = DropCatcherState::Idle;
                return false;
            }
            if s.now_ms.saturating_sub(armed_at_ms) >= self.arm_timeout_ms {
                self.state = DropCatcherState::SelfLockedUntilRelease;
                self.self_lock_count = self.self_lock_count.saturating_add(1);
                return false;
            }
            return true;
        }

        // 6. Tier 1：系统可见 SysDragImage 优先探测（避开隐私窗）
        if s.sys_drag_image_visible && s.cursor_in_loose_silhouette && !s.fg_is_privacy {
            self.state = DropCatcherState::Armed {
                armed_at_ms: s.now_ms,
                via_tier1: true,
            };
            self.tier1_arm_count = self.tier1_arm_count.saturating_add(1);
            return true;
        }

        // 7. Tier 2 严格排除条件：GUI_INMOVESIZE / game / creative / privacy
        if s.fg_gui_in_movesize || s.fg_is_game_or_creative || s.fg_is_privacy {
            self.state = DropCatcherState::Idle;
            return false;
        }

        // 8. Tier 2 驻留判定（150ms 防掠过误触）
        if s.lbutton_down && s.cursor_in_loose_silhouette {
            match self.state {
                DropCatcherState::DwellPending { started_ms } => {
                    if s.now_ms.saturating_sub(started_ms) >= self.dwell_ms {
                        self.state = DropCatcherState::Armed {
                            armed_at_ms: s.now_ms,
                            via_tier1: false,
                        };
                        self.tier2_arm_count = self.tier2_arm_count.saturating_add(1);
                    }
                }
                _ => {
                    self.state = DropCatcherState::DwellPending {
                        started_ms: s.now_ms,
                    };
                }
            }
        } else {
            self.state = DropCatcherState::Idle;
        }

        self.should_catch_window_be_armed()
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 2. 图像魔数识别、CF_DIB -> PNG 转换与 UTF-8 安全截断
// ═════════════════════════════════════════════════════════════════════════════

/// 按字节魔数识别受支持图像格式（与 Node Core `attachment-store.mjs` 100% 同构）。
pub fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// 按 UTF-8 字符边界安全截断文本至不超过 `max_bytes` 字节。
pub fn truncate_utf8_bytes(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !raw.is_char_boundary(end) {
        end -= 1;
    }
    raw[..end].to_string()
}

/// 为原始 Windows `CF_DIB` 字节拼装标准 14 字节 `BITMAPFILEHEADER`，返回完整 BMP 字节流。
pub fn assemble_bmp_from_dib(dib: &[u8]) -> Result<Vec<u8>, String> {
    if dib.len() < 40 {
        return Err("CF_DIB 数据长度不足 BITMAPINFOHEADER (40B)".to_string());
    }
    let header_size = u32::from_le_bytes([dib[0], dib[1], dib[2], dib[3]]) as usize;
    if header_size < 40 || header_size > dib.len() {
        return Err(format!("CF_DIB 头长度非法: {header_size}"));
    }
    let bpp = u16::from_le_bytes([dib[14], dib[15]]);
    let compression = u32::from_le_bytes([dib[16], dib[17], dib[18], dib[19]]);
    let clr_used = u32::from_le_bytes([dib[32], dib[33], dib[34], dib[35]]) as usize;

    let masks_bytes = if header_size == 40 && compression == 3 {
        12usize
    } else {
        0usize
    };
    let palette_entries = if bpp <= 8 {
        if clr_used > 0 {
            clr_used.min(256)
        } else {
            1usize << (bpp as usize)
        }
    } else {
        clr_used.min(256)
    };
    let palette_bytes = palette_entries.saturating_mul(4);
    let pixel_offset = 14usize
        .saturating_add(header_size)
        .saturating_add(masks_bytes)
        .saturating_add(palette_bytes);
    let file_size = 14usize.saturating_add(dib.len());
    if pixel_offset > file_size {
        return Err("CF_DIB 像素偏移越界".to_string());
    }

    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size.min(u32::MAX as usize) as u32).to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes());
    bmp.extend_from_slice(&0u16.to_le_bytes());
    bmp.extend_from_slice(&(pixel_offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Ok(bmp)
}

fn extract_channel_by_mask(pixel: u32, mask: u32) -> u8 {
    if mask == 0 {
        return 0;
    }
    let shift = mask.trailing_zeros();
    let max_val = mask >> shift;
    if max_val == 0 {
        return 0;
    }
    let raw = (pixel & mask) >> shift;
    ((raw as u64 * 255 + (max_val as u64 / 2)) / (max_val as u64)) as u8
}

/// 将 Windows `CF_DIB` 字节拼装 14 字节 `BITMAPFILEHEADER` 后解码为 RGBA8，并经既有 `image` crate 编码为标准 PNG。
/// 确保 `/api/attachments/stage` 魔数校验 100% 通过且不依赖 `image` 的 `bmp` feature。
pub fn dib_to_png_bytes(dib: &[u8]) -> Result<Vec<u8>, String> {
    use image::codecs::png::PngEncoder;
    use image::{ExtendedColorType, ImageEncoder};

    let bmp = assemble_bmp_from_dib(dib)?;
    if bmp.len() < 54 || &bmp[0..2] != b"BM" {
        return Err("BMP 文件头校验失败".to_string());
    }

    let pixel_offset = u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]) as usize;
    let header_size = u32::from_le_bytes([bmp[14], bmp[15], bmp[16], bmp[17]]) as usize;
    let width_i32 = i32::from_le_bytes([bmp[18], bmp[19], bmp[20], bmp[21]]);
    let height_i32 = i32::from_le_bytes([bmp[22], bmp[23], bmp[24], bmp[25]]);
    let bpp = u16::from_le_bytes([bmp[28], bmp[29]]);
    let compression = u32::from_le_bytes([bmp[30], bmp[31], bmp[32], bmp[33]]);
    let clr_used = u32::from_le_bytes([bmp[46], bmp[47], bmp[48], bmp[49]]) as usize;

    if width_i32 <= 0 || height_i32 == 0 {
        return Err("CF_DIB 宽高非法".to_string());
    }
    let width = width_i32 as u32;
    let top_down = height_i32 < 0;
    let height = height_i32.unsigned_abs();
    if width > 16_384 || height > 16_384 || (width as u64) * (height as u64) > 36_000_000 {
        return Err(format!("CF_DIB 尺寸超出安全限制: {width}x{height}"));
    }

    let stride = ((width as usize)
        .saturating_mul(bpp as usize)
        .saturating_add(31)
        / 32)
        .saturating_mul(4);
    let required_pixels = stride.saturating_mul(height as usize);
    if pixel_offset > bmp.len() || bmp.len() - pixel_offset < required_pixels {
        return Err("CF_DIB 像素数据不完整".to_string());
    }
    let pixels = &bmp[pixel_offset..];
    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];

    match (bpp, compression) {
        (32, 0) => {
            let mut any_nonzero_alpha = false;
            for y in 0..height as usize {
                let src_y = if top_down { y } else { height as usize - 1 - y };
                let src_row = &pixels[src_y * stride..src_y * stride + (width as usize) * 4];
                let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
                for x in 0..width as usize {
                    let s = x * 4;
                    let a = src_row[s + 3];
                    if a != 0 {
                        any_nonzero_alpha = true;
                    }
                    dst_row[s] = src_row[s + 2];
                    dst_row[s + 1] = src_row[s + 1];
                    dst_row[s + 2] = src_row[s];
                    dst_row[s + 3] = a;
                }
            }
            if !any_nonzero_alpha {
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
        (32, 3) => {
            // BI_BITFIELDS：读取 R/G/B/(A) 通道掩码
            let mask_off = 14 + header_size.min(40);
            if bmp.len() < mask_off + 12 {
                return Err("CF_DIB BI_BITFIELDS 掩码不完整".to_string());
            }
            let r_mask = u32::from_le_bytes([
                bmp[mask_off],
                bmp[mask_off + 1],
                bmp[mask_off + 2],
                bmp[mask_off + 3],
            ]);
            let g_mask = u32::from_le_bytes([
                bmp[mask_off + 4],
                bmp[mask_off + 5],
                bmp[mask_off + 6],
                bmp[mask_off + 7],
            ]);
            let b_mask = u32::from_le_bytes([
                bmp[mask_off + 8],
                bmp[mask_off + 9],
                bmp[mask_off + 10],
                bmp[mask_off + 11],
            ]);
            let a_mask = if header_size >= 56 && bmp.len() >= mask_off + 16 {
                u32::from_le_bytes([
                    bmp[mask_off + 12],
                    bmp[mask_off + 13],
                    bmp[mask_off + 14],
                    bmp[mask_off + 15],
                ])
            } else {
                0
            };
            let mut any_nonzero_alpha = false;
            for y in 0..height as usize {
                let src_y = if top_down { y } else { height as usize - 1 - y };
                let src_row = &pixels[src_y * stride..src_y * stride + (width as usize) * 4];
                let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
                for x in 0..width as usize {
                    let s = x * 4;
                    let val = u32::from_le_bytes([
                        src_row[s],
                        src_row[s + 1],
                        src_row[s + 2],
                        src_row[s + 3],
                    ]);
                    dst_row[s] = extract_channel_by_mask(val, r_mask);
                    dst_row[s + 1] = extract_channel_by_mask(val, g_mask);
                    dst_row[s + 2] = extract_channel_by_mask(val, b_mask);
                    let a = if a_mask != 0 {
                        let av = extract_channel_by_mask(val, a_mask);
                        if av != 0 {
                            any_nonzero_alpha = true;
                        }
                        av
                    } else {
                        255
                    };
                    dst_row[s + 3] = a;
                }
            }
            if a_mask != 0 && !any_nonzero_alpha {
                for px in rgba.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }
        (24, 0) => {
            for y in 0..height as usize {
                let src_y = if top_down { y } else { height as usize - 1 - y };
                let src_row = &pixels[src_y * stride..src_y * stride + (width as usize) * 3];
                let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
                for x in 0..width as usize {
                    let s = x * 3;
                    let d = x * 4;
                    dst_row[d] = src_row[s + 2];
                    dst_row[d + 1] = src_row[s + 1];
                    dst_row[d + 2] = src_row[s];
                    dst_row[d + 3] = 255;
                }
            }
        }
        (8, 0) => {
            let pal_start = 14 + header_size;
            let pal_count = if clr_used > 0 { clr_used.min(256) } else { 256 };
            if pal_start + pal_count * 4 > bmp.len() {
                return Err("CF_DIB 8-bit 调色板不完整".to_string());
            }
            let palette = &bmp[pal_start..pal_start + pal_count * 4];
            for y in 0..height as usize {
                let src_y = if top_down { y } else { height as usize - 1 - y };
                let src_row = &pixels[src_y * stride..src_y * stride + (width as usize)];
                let dst_row = &mut rgba[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
                for x in 0..width as usize {
                    let idx = (src_row[x] as usize).min(pal_count.saturating_sub(1));
                    let p = idx * 4;
                    let d = x * 4;
                    dst_row[d] = palette[p + 2];
                    dst_row[d + 1] = palette[p + 1];
                    dst_row[d + 2] = palette[p];
                    dst_row[d + 3] = 255;
                }
            }
        }
        _ => {
            return Err(format!(
                "暂不支持该 CF_DIB 位深/压缩格式 (bpp={bpp}, compression={compression})"
            ));
        }
    }

    let mut png_out = Vec::new();
    let encoder = PngEncoder::new(&mut png_out);
    encoder
        .write_image(&rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|e| format!("PNG 编码失败: {e}"))?;
    Ok(png_out)
}

// ═════════════════════════════════════════════════════════════════════════════
// 3. MS-SHLLINK `.lnk` 二进制目标解析 + 符号链接展开 + 敏感路径硬拒绝
// ═════════════════════════════════════════════════════════════════════════════

/// 拖入路径安全校验结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DroppedPathVerdict {
    ImageFile(PathBuf),
    ReadableExternalFile(PathBuf),
    RejectedSensitive(String),
}

const SHELL_LINK_HEADER_SIZE: usize = 0x4C;
const SHELL_LINK_CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
const LINK_FLAG_HAS_TARGET_ID_LIST: u32 = 0x0000_0001;
const LINK_FLAG_HAS_LINK_INFO: u32 = 0x0000_0002;
const LINK_FLAG_FORCE_NO_LINKINFO: u32 = 0x0000_0100;
const LINK_INFO_FLAG_VOLUME_ID_AND_LOCAL_BASE_PATH: u32 = 0x0000_0001;

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let slice = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let slice = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_nul_utf16le(buf: &[u8], start: usize) -> Option<String> {
    if start >= buf.len() {
        return None;
    }
    let mut units = Vec::new();
    let mut pos = start;
    while pos + 2 <= buf.len() {
        let u = u16::from_le_bytes([buf[pos], buf[pos + 1]]);
        if u == 0 {
            return Some(String::from_utf16_lossy(&units));
        }
        units.push(u);
        pos += 2;
        if units.len() > 4096 {
            return None;
        }
    }
    None
}

fn read_nul_ansi(buf: &[u8], start: usize) -> Option<String> {
    let rest = buf.get(start..)?;
    let nul_pos = rest.iter().position(|&b| b == 0)?;
    if nul_pos > 4096 {
        return None;
    }
    let raw = &rest[..nul_pos];
    if let Ok(s) = std::str::from_utf8(raw) {
        return Some(s.to_string());
    }
    #[cfg(windows)]
    {
        if let Some(decoded) = com_drop::decode_ansi_cp_acp(raw) {
            return Some(decoded);
        }
    }
    Some(String::from_utf8_lossy(raw).into_owned())
}

/// 纯 Rust 解析 MS-SHLLINK (`.lnk`) 二进制结构中的 `LinkInfo.LocalBasePath` (+ `CommonPathSuffix`)。
/// 与 Node Core 侧 `.lnk` 解析同构；任何格式损坏、截断或缺失 `LocalBasePath` 一律返回 `Err`（fail-closed）。
pub fn parse_lnk_local_base_path_bytes(data: &[u8]) -> Result<PathBuf, String> {
    if data.len() < SHELL_LINK_HEADER_SIZE {
        return Err("文件长度小于 ShellLinkHeader (76B)".to_string());
    }
    let hdr_size = read_u32_le(data, 0).unwrap_or(0) as usize;
    if hdr_size != SHELL_LINK_HEADER_SIZE {
        return Err(format!("非法 ShellLinkHeader 长度: 0x{hdr_size:X}"));
    }
    if data.get(4..20) != Some(&SHELL_LINK_CLSID) {
        return Err("ShellLink CLSID 校验失败".to_string());
    }
    let flags = read_u32_le(data, 20).ok_or_else(|| "无法读取 LinkFlags".to_string())?;
    if (flags & LINK_FLAG_FORCE_NO_LINKINFO) != 0 {
        return Err("快捷方式设置 ForceNoLinkInfo (0x100) 标志，已按 fail-closed 拒收".to_string());
    }
    let mut offset = SHELL_LINK_HEADER_SIZE;

    if (flags & LINK_FLAG_HAS_TARGET_ID_LIST) != 0 {
        let id_list_size =
            read_u16_le(data, offset).ok_or_else(|| "LinkTargetIDList 截断".to_string())? as usize;
        offset = offset
            .checked_add(2)
            .and_then(|v| v.checked_add(id_list_size))
            .ok_or_else(|| "LinkTargetIDList 偏移溢出".to_string())?;
        if offset > data.len() {
            return Err("LinkTargetIDList 超出文件边界".to_string());
        }
    }

    if (flags & LINK_FLAG_HAS_LINK_INFO) == 0 {
        return Err("快捷方式缺少 LinkInfo 块".to_string());
    }
    let info_start = offset;
    let info_hdr_end = info_start
        .checked_add(28)
        .ok_or_else(|| "LinkInfo 起始偏移溢出".to_string())?;
    if info_hdr_end > data.len() {
        return Err("LinkInfo 头部截断".to_string());
    }
    let info_size =
        read_u32_le(data, info_start).ok_or_else(|| "LinkInfo 长度字段缺失".to_string())? as usize;
    let info_hdr_size = read_u32_le(data, info_start + 4)
        .ok_or_else(|| "LinkInfoHeaderSize 缺失".to_string())? as usize;
    let info_flags =
        read_u32_le(data, info_start + 8).ok_or_else(|| "LinkInfoFlags 缺失".to_string())?;

    let info_end = info_start
        .checked_add(info_size)
        .ok_or_else(|| "LinkInfo 长度字段溢出".to_string())?;
    if info_size < 28 || info_hdr_size < 28 || info_hdr_size > info_size || info_end > data.len() {
        return Err("LinkInfo 结构截断或越界".to_string());
    }
    if (info_flags & LINK_INFO_FLAG_VOLUME_ID_AND_LOCAL_BASE_PATH) == 0 {
        return Err("快捷方式不包含本地路径 LocalBasePath（可能指向网络/虚拟目标）".to_string());
    }
    let info_slice = &data[info_start..info_end];

    let mut resolved: Option<String> = None;

    // 优先读取 Unicode 偏移（LinkInfoHeaderSize >= 36）；所有非零偏移严格 fail-closed，绝不吞损坏
    if info_hdr_size >= 36 {
        let uni_base_off = read_u32_le(info_slice, 28).unwrap_or(0) as usize;
        let uni_suf_off = read_u32_le(info_slice, 32).unwrap_or(0) as usize;
        if uni_base_off != 0 {
            if uni_base_off < info_hdr_size || uni_base_off >= info_slice.len() {
                return Err("LinkInfo LocalBasePathUnicode 偏移越界".to_string());
            }
            let base = read_nul_utf16le(info_slice, uni_base_off)
                .ok_or_else(|| "LinkInfo LocalBasePathUnicode 缺少 NUL 终止符".to_string())?;
            if !base.trim().is_empty() {
                let suffix = if uni_suf_off != 0 {
                    if uni_suf_off < info_hdr_size || uni_suf_off >= info_slice.len() {
                        return Err("LinkInfo CommonPathSuffixUnicode 偏移越界".to_string());
                    }
                    read_nul_utf16le(info_slice, uni_suf_off).ok_or_else(|| {
                        "LinkInfo CommonPathSuffixUnicode 缺少 NUL 终止符".to_string()
                    })?
                } else {
                    String::new()
                };
                resolved = Some(join_base_and_suffix(&base, &suffix));
            }
        }
    }

    // 回退标准 ANSI LocalBasePathOffset (offset 16) + CommonPathSuffixOffset (offset 24)
    if resolved.is_none() {
        let base_off = read_u32_le(info_slice, 16).unwrap_or(0) as usize;
        let suf_off = read_u32_le(info_slice, 24).unwrap_or(0) as usize;
        if base_off != 0 {
            if base_off < info_hdr_size || base_off >= info_slice.len() {
                return Err("LinkInfo LocalBasePath 偏移越界".to_string());
            }
            let base = read_nul_ansi(info_slice, base_off)
                .ok_or_else(|| "LinkInfo LocalBasePath 缺少 NUL 终止符".to_string())?;
            if !base.trim().is_empty() {
                let suffix = if suf_off != 0 {
                    if suf_off < info_hdr_size || suf_off >= info_slice.len() {
                        return Err("LinkInfo CommonPathSuffix 偏移越界".to_string());
                    }
                    read_nul_ansi(info_slice, suf_off)
                        .ok_or_else(|| "LinkInfo CommonPathSuffix 缺少 NUL 终止符".to_string())?
                } else {
                    String::new()
                };
                resolved = Some(join_base_and_suffix(&base, &suffix));
            }
        }
    }

    let final_str = resolved
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "LinkInfo 未能提取有效 LocalBasePath".to_string())?;
    if has_control_chars(&final_str) {
        return Err("快捷方式目标路径包含非法控制字符".to_string());
    }
    Ok(PathBuf::from(final_str))
}

fn join_base_and_suffix(base: &str, suffix: &str) -> String {
    let b = base.trim();
    let s = suffix.trim();
    if s.is_empty() {
        return b.to_string();
    }
    if b.ends_with('\\') || b.ends_with('/') {
        format!("{b}{}", s.trim_start_matches(['\\', '/']))
    } else {
        format!("{b}\\{}", s.trim_start_matches(['\\', '/']))
    }
}

/// 从磁盘读取 `.lnk` 文件并解析真实本地目标路径（上限 1MB 防异常文件）。
pub fn parse_lnk_local_base_path(path: &Path) -> Result<PathBuf, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取快捷方式元数据: {e}"))?;
    if meta.len() > 1024 * 1024 {
        return Err("快捷方式体积超过 1MB 安全上限".to_string());
    }
    let data = std::fs::read(path).map_err(|e| format!("无法读取快捷方式内容: {e}"))?;
    parse_lnk_local_base_path_bytes(&data)
}

fn has_control_chars(raw: &str) -> bool {
    raw.bytes().any(|b| b < 0x20 || b == 0x7F)
}

fn is_raw_unc_or_device_path(raw: &str) -> bool {
    let s = raw.trim();
    s.starts_with(r"\\")
        || s.starts_with("//")
        || s.starts_with(r"\??\")
        || s.starts_with("/??/")
}

fn is_canonical_unc_or_device_path(raw: &str) -> bool {
    let s = raw.trim();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        // 仅允许标准本地盘符 verbatim 路径 \\?\C:\...，其余如 \\?\UNC\... 一律拒收
        return !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\');
    }
    is_raw_unc_or_device_path(s)
}

fn has_windows_ads_colon(raw: &str) -> bool {
    let trimmed = raw.trim();
    let without_verbatim = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    let b = without_verbatim.as_bytes();
    let rest = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        &without_verbatim[2..]
    } else {
        without_verbatim
    };
    rest.contains(':')
}

fn has_lnk_extension_windows(norm_lower: &str) -> bool {
    let trimmed = norm_lower.trim_end_matches('\\');
    let base = trimmed.rsplit('\\').next().unwrap_or("");
    let stripped = base.trim_end_matches(['.', ' ']);
    base.ends_with(".lnk") || stripped.ends_with(".lnk")
}

fn normalize_windows_path_lower(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    s.trim().to_ascii_lowercase()
}

fn normalize_dir_candidates(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let raw = normalize_windows_path_lower(dir)
        .trim_end_matches('\\')
        .to_string();
    if !raw.is_empty() {
        out.push(raw.clone());
    }
    if let Ok(canon) = std::fs::canonicalize(dir) {
        let real = normalize_windows_path_lower(&canon)
            .trim_end_matches('\\')
            .to_string();
        if !real.is_empty() && !out.iter().any(|x| x == &real) {
            out.push(real);
        }
    }
    out
}

fn is_same_or_within_dir(target_trimmed: &str, dir_trimmed: &str) -> bool {
    if dir_trimmed.is_empty() {
        return false;
    }
    target_trimmed == dir_trimmed || target_trimmed.starts_with(&format!("{dir_trimmed}\\"))
}

fn is_same_or_ancestor_of_dir(target_trimmed: &str, dir_trimmed: &str) -> bool {
    if target_trimmed.is_empty() || dir_trimmed.is_empty() {
        return false;
    }
    target_trimmed == dir_trimmed || dir_trimmed.starts_with(&format!("{target_trimmed}\\"))
}

fn is_drive_root_or_system_root(norm_lower: &str) -> bool {
    let trimmed = norm_lower.trim_end_matches('\\');
    if trimmed.is_empty() {
        return true;
    }
    // 盘符根：如 "c:" / "d:"（原路径 "C:\"、"D:\"）
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    // POSIX 根目录 "/"
    if norm_lower == "\\" {
        return true;
    }
    // UNC 远程共享路径
    if norm_lower.starts_with(r"\\") {
        return true;
    }
    false
}

fn check_normalized_path_sensitive(
    norm_lower: &str,
    extra_sensitive_dirs: &[PathBuf],
) -> Option<&'static str> {
    if is_drive_root_or_system_root(norm_lower) {
        return Some("禁止访问盘符根目录或网络共享路径");
    }
    if norm_lower == "%appdata%" || norm_lower.starts_with(r"%appdata%\") {
        return Some("命中 %APPDATA% 敏感目录保护");
    }

    let trimmed = norm_lower.trim_end_matches('\\');
    let padded = format!("{trimmed}\\");

    // 1. 严禁授权 USERPROFILE / HOME 根本身及其祖先目录（如 C:\Users）
    for env_key in ["USERPROFILE", "HOME"] {
        if let Ok(home_val) = std::env::var(env_key) {
            let h = home_val.trim();
            if !h.is_empty() {
                for home_norm in normalize_dir_candidates(Path::new(h)) {
                    if is_same_or_ancestor_of_dir(trimmed, &home_norm) {
                        return Some("禁止授权用户主目录根及其祖先目录");
                    }
                }
            }
        }
    }

    // 2. 严禁访问 Core dataDir（AGENT_SOUL_DATA 及调用方传入的 extra_sensitive_dirs）及其祖先目录
    if let Ok(data_env) = std::env::var("AGENT_SOUL_DATA") {
        let d = data_env.trim();
        if !d.is_empty() {
            for data_norm in normalize_dir_candidates(Path::new(d)) {
                if is_same_or_within_dir(trimmed, &data_norm)
                    || is_same_or_ancestor_of_dir(trimmed, &data_norm)
                {
                    return Some("禁止访问受保护的核心数据目录或其祖先目录");
                }
            }
        }
    }
    for extra in extra_sensitive_dirs {
        if extra.as_os_str().is_empty() {
            continue;
        }
        for extra_norm in normalize_dir_candidates(extra) {
            if is_same_or_within_dir(trimmed, &extra_norm)
                || is_same_or_ancestor_of_dir(trimmed, &extra_norm)
            {
                return Some("禁止访问受保护的核心数据目录或其祖先目录");
            }
        }
    }

    // 3. %APPDATA% 真实展开路径硬拒
    if let Ok(appdata) = std::env::var("APPDATA") {
        let a = appdata.trim();
        if !a.is_empty() {
            for appdata_norm in normalize_dir_candidates(Path::new(a)) {
                if is_same_or_within_dir(trimmed, &appdata_norm) {
                    return Some("命中 %APPDATA% 敏感目录保护");
                }
            }
        }
    }

    // 4. AppData / AppData\Local / AppData\LocalLow / AppData\Roaming / Temp 根保护：
    //    允许 os.tmpdir() / AppData\Local\Temp 下的普通非敏感临时文件（供单测与常规临时图），
    //    但严格禁止 AppData、AppData\Local、AppData\LocalLow、AppData\Roaming、AppData\Local\Temp 根本身，
    //    以及 AppData\Local 下非 Temp 子目录与 Temp 下 Credentials/Vault/Protect 等敏感子目录。
    let temp_candidates = normalize_dir_candidates(&std::env::temp_dir());
    for tmp_norm in &temp_candidates {
        if trimmed == tmp_norm {
            return Some("禁止授权 Temp 根目录本身");
        }
    }
    if trimmed.ends_with(r"\appdata")
        || trimmed.ends_with(r"\appdata\local")
        || trimmed.ends_with(r"\appdata\locallow")
        || trimmed.ends_with(r"\appdata\roaming")
        || trimmed.ends_with(r"\appdata\local\temp")
        || trimmed.ends_with(r"\windows")
        || trimmed.ends_with(r"\user data")
    {
        return Some("禁止授权高风险系统或用户配置根目录");
    }

    // 4b. 系统根目录（C:\Windows\*、%WINDIR%、%SystemRoot% 及 POSIX /etc /root /proc /sys），与 Node 侧 100% 同构
    if trimmed.len() >= 10
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
        && (&trimmed[2..] == r"\windows" || trimmed[2..].starts_with(r"\windows\"))
    {
        return Some("命中 Windows 系统目录保护");
    }
    for env_key in ["WINDIR", "SystemRoot"] {
        if let Ok(val) = std::env::var(env_key) {
            let v = val.trim();
            if !v.is_empty() {
                for win_norm in normalize_dir_candidates(Path::new(v)) {
                    if is_same_or_within_dir(trimmed, &win_norm) {
                        return Some("命中 Windows 系统目录保护");
                    }
                }
            }
        }
    }
    for posix_root in [r"\etc", r"\root", r"\proc", r"\sys"] {
        if trimmed == posix_root || trimmed.starts_with(&format!("{posix_root}\\")) {
            return Some("命中系统高危根目录保护");
        }
    }

    let strictly_in_temp = (padded.contains(r"\appdata\local\temp\")
        && !trimmed.ends_with(r"\appdata\local\temp"))
        || temp_candidates
            .iter()
            .any(|tmp_norm| trimmed.starts_with(&format!("{tmp_norm}\\")));

    if padded.contains(r"\appdata\roaming\") || padded.contains(r"\appdata\locallow\") {
        return Some("命中 AppData\\Roaming / LocalLow 敏感目录保护");
    }
    if padded.contains(r"\appdata\local\") && !strictly_in_temp {
        return Some("命中 AppData\\Local 敏感目录保护");
    }
    if let Ok(local_appdata) = std::env::var("LOCALAPPDATA") {
        let la = local_appdata.trim();
        if !la.is_empty() && !strictly_in_temp {
            for la_norm in normalize_dir_candidates(Path::new(la)) {
                if is_same_or_within_dir(trimmed, &la_norm) {
                    return Some("命中 %LOCALAPPDATA% 敏感目录保护");
                }
            }
        }
    }

    // 5. 跨路径敏感目录段（含浏览器 Profile、系统账户库、Windows 凭据仓库、云凭据）
    const SENSITIVE_DIR_PATTERNS: &[(&str, &str)] = &[
        (r"\.ssh\", "命中 ~/.ssh 密钥目录保护"),
        (r"\.gnupg\", "命中 ~/.gnupg 密钥目录保护"),
        (r"\.aws\", "命中 ~/.aws 凭据目录保护"),
        (r"\.kube\", "命中 ~/.kube 凭据目录保护"),
        (r"\.azure\", "命中 ~/.azure 云凭据目录保护"),
        (r"\google\chrome\user data\", "命中 Chrome User Data 敏感目录保护"),
        (r"\microsoft\edge\user data\", "命中 Edge User Data 敏感目录保护"),
        (r"\chromium\user data\", "命中 Chromium User Data 敏感目录保护"),
        (r"\brave-browser\user data\", "命中 Brave User Data 敏感目录保护"),
        (r"\bravesoftware\", "命中 Brave 敏感目录保护"),
        (r"\mozilla\firefox\profiles\", "命中 Firefox Profiles 敏感目录保护"),
        (r"\microsoft\credentials\", "命中 Windows Credentials 敏感目录保护"),
        (r"\microsoft\vault\", "命中 Windows Vault 敏感目录保护"),
        (r"\microsoft\protect\", "命中 Windows DPAPI Protect 敏感目录保护"),
        (r"\system32\config\", "命中 Windows System32\\config 系统敏感目录保护"),
        (r"\windows\system32\drivers\etc\", "命中 Windows hosts/etc 系统敏感目录保护"),
        (r"\windows\ntds\", "命中 Windows NTDS 敏感目录保护"),
        (r"\etc\shadow\", "命中系统账户敏感文件保护"),
        (r"\etc\passwd\", "命中系统账户敏感文件保护"),
    ];
    for (pat, reason) in SENSITIVE_DIR_PATTERNS {
        if padded.contains(pat) {
            return Some(reason);
        }
    }
    // AppData（包括 Temp 下伪造子目录）内的 Credentials / Vault / Protect 目录段一律拒收
    if padded.contains(r"\appdata\")
        && (padded.contains(r"\credentials\")
            || padded.contains(r"\vault\")
            || padded.contains(r"\protect\"))
    {
        return Some("命中 AppData 凭据/保险库敏感目录保护");
    }

    // 6. 文件名级敏感模式校验（Windows 尾部点/空格裁剪防绕过，与 Node granted-read-paths.mjs 完全同构）
    let raw_base = trimmed.rsplit('\\').next().unwrap_or("");
    let stripped_base = raw_base.trim_end_matches(['.', ' ']);
    if stripped_base.is_empty() {
        return Some("文件名非法（仅含点号或空白），已拒收");
    }
    for base in [raw_base, stripped_base] {
        if base.is_empty() {
            continue;
        }
        if matches!(
            base,
            "token.txt"
                | "auth-token.txt"
                | "auth_token.txt"
                | "authtoken.txt"
                | ".env"
                | "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "id_dsa"
                | "known_hosts"
                | ".netrc"
                | "_netrc"
                | ".npmrc"
                | ".pypirc"
                | "credentials"
                | "credentials.json"
                | "secrets.json"
                | "sam"
                | "security"
                | "ntds.dit"
        ) || base.starts_with(".env.")
            || base.starts_with("id_rsa.")
            || base.starts_with("id_ed25519.")
            || base.starts_with("id_ecdsa.")
            || base.starts_with("id_dsa.")
            || base.starts_with("auth-token.")
            || base.starts_with("auth_token.")
            || base.contains("private_key")
            || base.contains("private-key")
            || base.ends_with(".pem")
            || base.ends_with(".key")
            || base.ends_with(".p12")
            || base.ends_with(".pfx")
            || base.ends_with(".kdbx")
            || base.ends_with(".ppk")
            || base.ends_with(".jks")
            || base.ends_with(".keystore")
            || base.ends_with(".secret")
        {
            return Some("命中敏感凭据/密钥文件保护");
        }
    }

    None
}

fn is_supported_image_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.trim_end_matches(['.', ' ']).to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp"
    )
}

/// 展开 `.lnk`（MS-SHLLINK）与符号链接（`fs::canonicalize`）并硬拒全部敏感路径（无额外目录参数兼容入口）。
#[allow(dead_code)]
pub fn validate_dropped_path(path: &Path) -> DroppedPathVerdict {
    validate_dropped_path_with_sensitive_dirs(path, &[])
}

/// 展开 `.lnk`（MS-SHLLINK）与符号链接（`fs::canonicalize` 全路径 fail-closed），
/// 并结合 Core `dataDir` 等 `extra_sensitive_dirs` 硬拒全部敏感路径（与 Node 侧安全策略完全同构）。
pub fn validate_dropped_path_with_sensitive_dirs(
    path: &Path,
    extra_sensitive_dirs: &[PathBuf],
) -> DroppedPathVerdict {
    if path.as_os_str().is_empty() {
        return DroppedPathVerdict::RejectedSensitive("空路径已拒收".to_string());
    }
    let raw_str = path.to_string_lossy();
    if has_control_chars(&raw_str) {
        return DroppedPathVerdict::RejectedSensitive("路径包含非法控制字符，已拒收".to_string());
    }
    if is_raw_unc_or_device_path(&raw_str) {
        return DroppedPathVerdict::RejectedSensitive("禁止访问网络 UNC 或系统设备路径".to_string());
    }
    if has_windows_ads_colon(&raw_str) {
        return DroppedPathVerdict::RejectedSensitive("禁止访问含 NTFS 备用数据流（ADS）的路径".to_string());
    }
    if path
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return DroppedPathVerdict::RejectedSensitive("路径包含上级跳转 (..)，已拒收".to_string());
    }

    // 1. 先检查原始路径
    let raw_norm = normalize_windows_path_lower(path);
    if let Some(reason) = check_normalized_path_sensitive(&raw_norm, extra_sensitive_dirs) {
        return DroppedPathVerdict::RejectedSensitive(reason.to_string());
    }

    // 2. 若为 `.lnk` 快捷方式：强制解析 MS-SHLLINK `LinkInfo` LocalBasePath（无法解析则 fail-closed）
    let mut effective_path = path.to_path_buf();
    if has_lnk_extension_windows(&raw_norm) {
        match parse_lnk_local_base_path(path) {
            Ok(target) => {
                let target_raw = target.to_string_lossy();
                if has_control_chars(&target_raw)
                    || is_raw_unc_or_device_path(&target_raw)
                    || has_windows_ads_colon(&target_raw)
                {
                    return DroppedPathVerdict::RejectedSensitive(
                        "快捷方式目标包含非法字符、UNC/设备路径或 NTFS ADS，已拒收".to_string(),
                    );
                }
                if target
                    .components()
                    .any(|c| matches!(c, Component::ParentDir))
                {
                    return DroppedPathVerdict::RejectedSensitive(
                        "快捷方式目标包含上级跳转 (..)，已拒收".to_string(),
                    );
                }
                let target_norm = normalize_windows_path_lower(&target);
                if has_lnk_extension_windows(&target_norm) {
                    return DroppedPathVerdict::RejectedSensitive(
                        "禁止嵌套快捷方式（.lnk -> .lnk），已拒收".to_string(),
                    );
                }
                if let Some(reason) =
                    check_normalized_path_sensitive(&target_norm, extra_sensitive_dirs)
                {
                    return DroppedPathVerdict::RejectedSensitive(format!(
                        "快捷方式目标{reason}"
                    ));
                }
                effective_path = target;
            }
            Err(err) => {
                return DroppedPathVerdict::RejectedSensitive(format!(
                    "快捷方式无法解析，安全策略已拦截：{err}"
                ));
            }
        }
    }

    // 3. 全路径强制 canonicalize 物理展开（fail-closed：任意路径 canonicalize 失败一律拒收，绝不静默放行）
    match std::fs::canonicalize(&effective_path) {
        Ok(canon) => {
            let canon_raw = canon.to_string_lossy();
            if has_control_chars(&canon_raw)
                || is_canonical_unc_or_device_path(&canon_raw)
                || has_windows_ads_colon(&canon_raw)
            {
                return DroppedPathVerdict::RejectedSensitive(
                    "真实物理目标为非法/UNC/设备或 NTFS ADS 路径，已拒收".to_string(),
                );
            }
            let canon_norm = normalize_windows_path_lower(&canon);
            if has_lnk_extension_windows(&canon_norm) {
                return DroppedPathVerdict::RejectedSensitive(
                    "真实物理目标仍为 .lnk 快捷方式，已拒收".to_string(),
                );
            }
            if let Some(reason) = check_normalized_path_sensitive(&canon_norm, extra_sensitive_dirs)
            {
                return DroppedPathVerdict::RejectedSensitive(format!(
                    "真实目标路径{reason}"
                ));
            }
            // 去除 Windows `\\?\` 扩展前缀，保持前端展示和后端传参整洁
            let clean_canon = PathBuf::from(
                canon_raw
                    .strip_prefix(r"\\?\")
                    .unwrap_or(&canon_raw)
                    .to_string(),
            );
            effective_path = clean_canon;
        }
        Err(e) => {
            return DroppedPathVerdict::RejectedSensitive(format!(
                "路径不存在或无法解析真实物理路径（fail-closed）：{e}"
            ));
        }
    }

    if is_supported_image_extension(&effective_path) {
        DroppedPathVerdict::ImageFile(effective_path)
    } else {
        DroppedPathVerdict::ReadableExternalFile(effective_path)
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 4. 原生 Win32 COM IDropTarget + 独立无激活 DropCatcher HWND（零新增 crate）
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(windows)]
pub(crate) mod com_drop {
    use super::*;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MENU};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumWindows,
        GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, PeekMessageW, RegisterClassExW, SetWindowPos,
        ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWL_EXSTYLE, HWND_TOPMOST, MSG,
        PM_REMOVE, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, WNDCLASSEXW, WS_EX_LAYERED,
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
    };

    pub const S_OK: i32 = 0;
    pub const S_FALSE: i32 = 1;
    pub const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
    pub const E_POINTER: i32 = 0x8000_4003u32 as i32;
    #[allow(dead_code)]
    pub const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
    #[allow(dead_code)]
    pub const DV_E_FORMATETC: i32 = 0x8004_0064u32 as i32;

    pub const DROPEFFECT_NONE: u32 = 0;
    pub const DROPEFFECT_COPY: u32 = 1;

    pub const CF_DIB: u16 = 8;
    pub const CF_UNICODETEXT: u16 = 13;
    pub const CF_HDROP: u16 = 15;
    pub const DVASPECT_CONTENT: u32 = 1;
    pub const TYMED_HGLOBAL: u32 = 1;
    pub const LWA_ALPHA: u32 = 0x0000_0002;
    #[allow(dead_code)]
    pub const GMEM_MOVEABLE: u32 = 0x0002;
    pub const GUI_INMOVESIZE: u32 = 0x0002;
    pub const CP_ACP: u32 = 0;
    #[allow(dead_code)]
    pub const GR_GDIOBJECTS: u32 = 0;
    #[allow(dead_code)]
    pub const GR_USEROBJECTS: u32 = 1;

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub struct Guid {
        pub data1: u32,
        pub data2: u16,
        pub data3: u16,
        pub data4: [u8; 8],
    }

    pub const IID_IUNKNOWN: Guid = Guid {
        data1: 0x0000_0000,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    pub const IID_IDROPTARGET: Guid = Guid {
        data1: 0x0000_0122,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    #[allow(dead_code)]
    pub const IID_IDATAOBJECT: Guid = Guid {
        data1: 0x0000_010E,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct POINTL {
        pub x: i32,
        pub y: i32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct FORMATETC {
        pub cf_format: u16,
        pub ptd: *mut c_void,
        pub dw_aspect: u32,
        pub lindex: i32,
        pub tymed: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct STGMEDIUM {
        pub tymed: u32,
        pub h_global: *mut c_void,
        pub p_unk_for_release: *mut c_void,
    }

    #[repr(C)]
    struct GUITHREADINFO {
        cb_size: u32,
        flags: u32,
        hwnd_active: HWND,
        hwnd_focus: HWND,
        hwnd_capture: HWND,
        hwnd_menu_owner: HWND,
        hwnd_move_size: HWND,
        hwnd_caret: HWND,
        rc_caret: RECT,
    }

    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(pvReserved: *mut c_void) -> i32;
        fn OleUninitialize();
        fn RegisterDragDrop(hwnd: HWND, pDropTarget: *mut c_void) -> i32;
        fn RevokeDragDrop(hwnd: HWND) -> i32;
        fn ReleaseStgMedium(pmedium: *mut STGMEDIUM);
    }

    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(hDrop: *mut c_void, iFile: u32, lpszFile: *mut u16, cch: u32) -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetLayeredWindowAttributes(hwnd: HWND, crKey: u32, bAlpha: u8, dwFlags: u32) -> i32;
        fn RegisterClipboardFormatW(lpszFormat: *const u16) -> u32;
        fn GetGUIThreadInfo(idThread: u32, pgui: *mut GUITHREADINFO) -> i32;
        #[allow(dead_code)]
        fn GetGuiResources(hProcess: *mut c_void, uiFlags: u32) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        #[allow(dead_code)]
        pub fn GlobalAlloc(uFlags: u32, dwBytes: usize) -> *mut c_void;
        pub fn GlobalLock(hMem: *mut c_void) -> *mut c_void;
        pub fn GlobalUnlock(hMem: *mut c_void) -> i32;
        pub fn GlobalSize(hMem: *mut c_void) -> usize;
        fn MultiByteToWideChar(
            codePage: u32,
            dwFlags: u32,
            lpMultiByteStr: *const u8,
            cbMultiByte: i32,
            lpWideCharStr: *mut u16,
            cchWideChar: i32,
        ) -> i32;
    }

    pub fn decode_ansi_cp_acp(raw: &[u8]) -> Option<String> {
        if raw.is_empty() {
            return Some(String::new());
        }
        let len_i32 = i32::try_from(raw.len()).ok()?;
        unsafe {
            let needed = MultiByteToWideChar(
                CP_ACP,
                0,
                raw.as_ptr(),
                len_i32,
                std::ptr::null_mut(),
                0,
            );
            if needed <= 0 {
                return None;
            }
            let mut buf = vec![0u16; needed as usize];
            let written = MultiByteToWideChar(
                CP_ACP,
                0,
                raw.as_ptr(),
                len_i32,
                buf.as_mut_ptr(),
                needed,
            );
            if written <= 0 {
                return None;
            }
            Some(String::from_utf16_lossy(&buf[..written as usize]))
        }
    }

    #[repr(C)]
    pub struct IDataObjectVtbl {
        pub query_interface:
            unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
        pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        pub release: unsafe extern "system" fn(*mut c_void) -> u32,
        pub get_data:
            unsafe extern "system" fn(*mut c_void, *mut FORMATETC, *mut STGMEDIUM) -> i32,
        pub get_data_here:
            unsafe extern "system" fn(*mut c_void, *mut FORMATETC, *mut STGMEDIUM) -> i32,
        pub query_get_data: unsafe extern "system" fn(*mut c_void, *mut FORMATETC) -> i32,
        pub get_canonical_format_etc:
            unsafe extern "system" fn(*mut c_void, *mut FORMATETC, *mut FORMATETC) -> i32,
        pub set_data:
            unsafe extern "system" fn(*mut c_void, *mut FORMATETC, *mut STGMEDIUM, i32) -> i32,
        pub enum_format_etc:
            unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
        pub d_advise: unsafe extern "system" fn(
            *mut c_void,
            *mut FORMATETC,
            u32,
            *mut c_void,
            *mut u32,
        ) -> i32,
        pub d_unadvise: unsafe extern "system" fn(*mut c_void, u32) -> i32,
        pub enum_d_advise: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32,
    }

    #[repr(C)]
    struct IDataObjectRaw {
        vtbl: *const IDataObjectVtbl,
    }

    pub fn png_clipboard_format() -> u16 {
        let wide: Vec<u16> = "PNG\0".encode_utf16().collect();
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) as u16 }
    }

    pub fn url_clipboard_format() -> u16 {
        let wide: Vec<u16> = "UniformResourceLocatorW\0".encode_utf16().collect();
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) as u16 }
    }

    unsafe fn data_object_has_supported_format(p_data_obj: *mut c_void) -> bool {
        if p_data_obj.is_null() {
            return false;
        }
        let vtbl = &*(*(p_data_obj as *const IDataObjectRaw)).vtbl;
        let formats = [
            CF_HDROP,
            png_clipboard_format(),
            CF_DIB,
            CF_UNICODETEXT,
            url_clipboard_format(),
        ];
        for cf in formats {
            if cf == 0 {
                continue;
            }
            let mut fmt = FORMATETC {
                cf_format: cf,
                ptd: std::ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            };
            if (vtbl.query_get_data)(p_data_obj, &mut fmt) == S_OK {
                return true;
            }
        }
        false
    }

    unsafe fn copy_hglobal_bytes(h_global: *mut c_void, max_len: usize) -> Vec<u8> {
        let size = GlobalSize(h_global);
        if size == 0 {
            return Vec::new();
        }
        let take = size.min(max_len);
        let ptr = GlobalLock(h_global) as *const u8;
        let out = if !ptr.is_null() {
            std::slice::from_raw_parts(ptr, take).to_vec()
        } else {
            Vec::new()
        };
        if !ptr.is_null() {
            let _ = GlobalUnlock(h_global);
        }
        out
    }

    unsafe fn extract_payload_from_data_object(p_data_obj: *mut c_void) -> Option<DropPayload> {
        if p_data_obj.is_null() {
            return None;
        }
        let vtbl = &*(*(p_data_obj as *const IDataObjectRaw)).vtbl;

        // 1. CF_HDROP 文件列表
        let mut fmt_hdrop = FORMATETC {
            cf_format: CF_HDROP,
            ptd: std::ptr::null_mut(),
            dw_aspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL,
        };
        let mut med = STGMEDIUM {
            tymed: 0,
            h_global: std::ptr::null_mut(),
            p_unk_for_release: std::ptr::null_mut(),
        };
        if (vtbl.get_data)(p_data_obj, &mut fmt_hdrop, &mut med) == S_OK {
            let mut files = Vec::new();
            if med.tymed == TYMED_HGLOBAL && !med.h_global.is_null() {
                let count = DragQueryFileW(med.h_global, u32::MAX, std::ptr::null_mut(), 0)
                    .min(MAX_DROP_FILES_COUNT as u32);
                files.reserve(count as usize);
                for i in 0..count {
                    let len = DragQueryFileW(med.h_global, i, std::ptr::null_mut(), 0);
                    if len > 0 {
                        let mut buf = vec![0u16; (len as usize) + 1];
                        let copied =
                            DragQueryFileW(med.h_global, i, buf.as_mut_ptr(), buf.len() as u32);
                        if copied > 0 {
                            files.push(PathBuf::from(String::from_utf16_lossy(
                                &buf[..copied as usize],
                            )));
                        }
                    }
                }
            }
            ReleaseStgMedium(&mut med);
            if !files.is_empty() {
                return Some(DropPayload::Files(files));
            }
        }

        // 2a. 浏览器图片流 PNG（真实拷贝并限制 <= 8MB + 1，方便上层精确报超限）
        let cf_png = png_clipboard_format();
        if cf_png != 0 {
            let mut fmt = FORMATETC {
                cf_format: cf_png,
                ptd: std::ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            };
            let mut med = STGMEDIUM {
                tymed: 0,
                h_global: std::ptr::null_mut(),
                p_unk_for_release: std::ptr::null_mut(),
            };
            if (vtbl.get_data)(p_data_obj, &mut fmt, &mut med) == S_OK {
                let bytes = if med.tymed == TYMED_HGLOBAL && !med.h_global.is_null() {
                    copy_hglobal_bytes(med.h_global, MAX_STAGE_IMAGE_BYTES + 1)
                } else {
                    Vec::new()
                };
                ReleaseStgMedium(&mut med);
                if !bytes.is_empty() {
                    let mime = detect_image_mime(&bytes).unwrap_or("image/png").to_string();
                    let ext = match mime.as_str() {
                        "image/jpeg" => "jpg",
                        "image/webp" => "webp",
                        "image/gif" => "gif",
                        _ => "png",
                    };
                    return Some(DropPayload::ImageBytes {
                        filename: format!("dropped-image.{ext}"),
                        mime,
                        bytes,
                    });
                }
            }
        }

        // 2b. 浏览器 / 桌面图片流 CF_DIB（拼装 14B BITMAPFILEHEADER 并经 image crate 转为标准 PNG）
        let mut fmt_dib = FORMATETC {
            cf_format: CF_DIB,
            ptd: std::ptr::null_mut(),
            dw_aspect: DVASPECT_CONTENT,
            lindex: -1,
            tymed: TYMED_HGLOBAL,
        };
        let mut med_dib = STGMEDIUM {
            tymed: 0,
            h_global: std::ptr::null_mut(),
            p_unk_for_release: std::ptr::null_mut(),
        };
        if (vtbl.get_data)(p_data_obj, &mut fmt_dib, &mut med_dib) == S_OK {
            let raw_dib = if med_dib.tymed == TYMED_HGLOBAL && !med_dib.h_global.is_null() {
                copy_hglobal_bytes(med_dib.h_global, MAX_RAW_DIB_COPY_BYTES)
            } else {
                Vec::new()
            };
            ReleaseStgMedium(&mut med_dib);
            if !raw_dib.is_empty() {
                if let Ok(mut png_bytes) = dib_to_png_bytes(&raw_dib) {
                    if png_bytes.len() > MAX_STAGE_IMAGE_BYTES + 1 {
                        png_bytes.truncate(MAX_STAGE_IMAGE_BYTES + 1);
                    }
                    return Some(DropPayload::ImageBytes {
                        filename: "dropped-image.png".to_string(),
                        mime: "image/png".to_string(),
                        bytes: png_bytes,
                    });
                }
            }
        }

        // 3. CF_UNICODETEXT / UniformResourceLocatorW（截断上限 32KB）
        for cf in [CF_UNICODETEXT, url_clipboard_format()] {
            if cf == 0 {
                continue;
            }
            let mut fmt = FORMATETC {
                cf_format: cf,
                ptd: std::ptr::null_mut(),
                dw_aspect: DVASPECT_CONTENT,
                lindex: -1,
                tymed: TYMED_HGLOBAL,
            };
            let mut med = STGMEDIUM {
                tymed: 0,
                h_global: std::ptr::null_mut(),
                p_unk_for_release: std::ptr::null_mut(),
            };
            if (vtbl.get_data)(p_data_obj, &mut fmt, &mut med) == S_OK {
                let text = if med.tymed == TYMED_HGLOBAL && !med.h_global.is_null() {
                    let byte_len = GlobalSize(med.h_global);
                    let ptr = GlobalLock(med.h_global) as *const u16;
                    let decoded = if !ptr.is_null() && byte_len >= 2 {
                        let units_cap = (byte_len / 2).min(MAX_DROP_TEXT_BYTES + 1);
                        let slice = std::slice::from_raw_parts(ptr, units_cap);
                        let nul = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                        truncate_utf8_bytes(&String::from_utf16_lossy(&slice[..nul]), MAX_DROP_TEXT_BYTES)
                    } else {
                        String::new()
                    };
                    if !ptr.is_null() {
                        let _ = GlobalUnlock(med.h_global);
                    }
                    decoded
                } else {
                    String::new()
                };
                ReleaseStgMedium(&mut med);
                if !text.trim().is_empty() {
                    return Some(DropPayload::Text(text));
                }
            }
        }

        None
    }

    // ── 原生 COM IDropTarget 实现 ──
    #[repr(C)]
    pub struct IDropTargetVtbl {
        pub query_interface:
            unsafe extern "system" fn(*mut ComDropTarget, *const Guid, *mut *mut c_void) -> i32,
        pub add_ref: unsafe extern "system" fn(*mut ComDropTarget) -> u32,
        pub release: unsafe extern "system" fn(*mut ComDropTarget) -> u32,
        pub drag_enter:
            unsafe extern "system" fn(*mut ComDropTarget, *mut c_void, u32, POINTL, *mut u32) -> i32,
        pub drag_over: unsafe extern "system" fn(*mut ComDropTarget, u32, POINTL, *mut u32) -> i32,
        pub drag_leave: unsafe extern "system" fn(*mut ComDropTarget) -> i32,
        pub drop:
            unsafe extern "system" fn(*mut ComDropTarget, *mut c_void, u32, POINTL, *mut u32) -> i32,
    }

    #[repr(C)]
    pub struct ComDropTarget {
        pub vtbl: *const IDropTargetVtbl,
        ref_count: AtomicU32,
        shared: Arc<Mutex<DropCatcherShared>>,
    }

    static DROP_TARGET_VTBL: IDropTargetVtbl = IDropTargetVtbl {
        query_interface: dt_query_interface,
        add_ref: dt_add_ref,
        release: dt_release,
        drag_enter: dt_drag_enter,
        drag_over: dt_drag_over,
        drag_leave: dt_drag_leave,
        drop: dt_drop,
    };

    unsafe extern "system" fn dt_query_interface(
        this: *mut ComDropTarget,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32 {
        if ppv.is_null() {
            return E_POINTER;
        }
        if riid.is_null() {
            *ppv = std::ptr::null_mut();
            return E_NOINTERFACE;
        }
        let guid = *riid;
        if guid == IID_IUNKNOWN || guid == IID_IDROPTARGET {
            dt_add_ref(this);
            *ppv = this as *mut c_void;
            S_OK
        } else {
            *ppv = std::ptr::null_mut();
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn dt_add_ref(this: *mut ComDropTarget) -> u32 {
        (*this).ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn dt_release(this: *mut ComDropTarget) -> u32 {
        let prev = (*this).ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this));
            0
        } else {
            prev - 1
        }
    }

    unsafe extern "system" fn dt_drag_enter(
        this: *mut ComDropTarget,
        p_data_obj: *mut c_void,
        _grf_key_state: u32,
        _pt: POINTL,
        pdw_effect: *mut u32,
    ) -> i32 {
        let supported = data_object_has_supported_format(p_data_obj);
        if let Ok(mut guard) = (*this).shared.lock() {
            guard.drag_enter_count = guard.drag_enter_count.saturating_add(1);
            guard.last_enter_supported = supported;
            guard.events.push(DropCatcherEvent::DragEnter);
        }
        if !pdw_effect.is_null() {
            *pdw_effect = if supported {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        S_OK
    }

    unsafe extern "system" fn dt_drag_over(
        this: *mut ComDropTarget,
        _grf_key_state: u32,
        _pt: POINTL,
        pdw_effect: *mut u32,
    ) -> i32 {
        let mut supported = false;
        if let Ok(mut guard) = (*this).shared.lock() {
            guard.drag_over_count = guard.drag_over_count.saturating_add(1);
            supported = guard.last_enter_supported;
        }
        if !pdw_effect.is_null() {
            *pdw_effect = if supported {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        S_OK
    }

    unsafe extern "system" fn dt_drag_leave(this: *mut ComDropTarget) -> i32 {
        if let Ok(mut guard) = (*this).shared.lock() {
            guard.drag_leave_count = guard.drag_leave_count.saturating_add(1);
            guard.last_enter_supported = false;
            guard.events.push(DropCatcherEvent::DragLeave);
        }
        S_OK
    }

    unsafe extern "system" fn dt_drop(
        this: *mut ComDropTarget,
        p_data_obj: *mut c_void,
        _grf_key_state: u32,
        _pt: POINTL,
        pdw_effect: *mut u32,
    ) -> i32 {
        let payload = extract_payload_from_data_object(p_data_obj);
        let has_payload = payload.is_some();
        if let Ok(mut guard) = (*this).shared.lock() {
            guard.drop_count = guard.drop_count.saturating_add(1);
            guard.last_enter_supported = false;
            if let Some(p) = payload {
                guard.events.push(DropCatcherEvent::Dropped(p));
            } else {
                // 即使未提取到有效载荷，也发出 DragLeave 确保仲裁器必退出 DraggingOver
                guard.events.push(DropCatcherEvent::DragLeave);
            }
        }
        if !pdw_effect.is_null() {
            *pdw_effect = if has_payload {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        S_OK
    }

    impl ComDropTarget {
        pub fn new_raw(shared: Arc<Mutex<DropCatcherShared>>) -> *mut Self {
            Box::into_raw(Box::new(Self {
                vtbl: &DROP_TARGET_VTBL,
                ref_count: AtomicU32::new(1),
                shared,
            }))
        }
    }

    // ── DropCatcher 独立无激活 Win32 HWND 生命周期管理 ──
    unsafe extern "system" fn drop_catcher_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    pub struct NativeDropCatcherWindow {
        pub hwnd: HWND,
        drop_target_ptr: *mut ComDropTarget,
        pub shared: Arc<Mutex<DropCatcherShared>>,
        ole_hr: i32,
        #[allow(dead_code)]
        pub reg_hr: i32,
        last_armed: bool,
        last_rect: Option<RectPx>,
    }

    impl NativeDropCatcherWindow {
        pub fn create_and_register(rect: RectPx) -> Result<Self, String> {
            unsafe {
                let ole_hr = OleInitialize(std::ptr::null_mut());
                if ole_hr != S_OK && ole_hr != S_FALSE {
                    return Err(format!("OleInitialize 失败 hr=0x{:08X}", ole_hr as u32));
                }

                let hinst = GetModuleHandleW(std::ptr::null());
                let cls_name: Vec<u16> = "AgentSoulPetDropCatcherClass\0".encode_utf16().collect();
                let wc = WNDCLASSEXW {
                    cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(drop_catcher_wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: std::ptr::null_mut(),
                    hCursor: std::ptr::null_mut(),
                    hbrBackground: std::ptr::null_mut(),
                    lpszMenuName: std::ptr::null(),
                    lpszClassName: cls_name.as_ptr(),
                    hIconSm: std::ptr::null_mut(),
                };
                let _ = RegisterClassExW(&wc);

                let win_title: Vec<u16> = "AgentSoulPet::DropCatcher\0".encode_utf16().collect();
                let ex_style =
                    WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED;
                let hwnd = CreateWindowExW(
                    ex_style,
                    cls_name.as_ptr(),
                    win_title.as_ptr(),
                    WS_POPUP,
                    rect.left,
                    rect.top,
                    rect.width().max(1),
                    rect.height().max(1),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null_mut(),
                );
                if hwnd.is_null() {
                    OleUninitialize();
                    return Err("CreateWindowExW 创建 DropCatcher HWND 失败".to_string());
                }

                // 保持 LWA_ALPHA=1 以便 OLE DoDragDrop 命中测试有效且视觉不可见
                let _ = SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA);

                let shared = Arc::new(Mutex::new(DropCatcherShared::default()));
                let dt_ptr = ComDropTarget::new_raw(Arc::clone(&shared));
                let reg_hr = RegisterDragDrop(hwnd, dt_ptr as *mut c_void);
                if reg_hr < 0 {
                    dt_release(dt_ptr);
                    let _ = DestroyWindow(hwnd);
                    OleUninitialize();
                    return Err(format!("RegisterDragDrop 失败 hr=0x{:08X}", reg_hr as u32));
                }

                Ok(Self {
                    hwnd,
                    drop_target_ptr: dt_ptr,
                    shared,
                    ole_hr,
                    reg_hr,
                    last_armed: false,
                    last_rect: None,
                })
            }
        }

        pub fn set_armed_rect(&mut self, armed: bool, rect: RectPx) {
            if !armed && !self.last_armed {
                return;
            }
            if armed && self.last_armed && self.last_rect == Some(rect) {
                return;
            }
            unsafe {
                if armed {
                    let _ = SetWindowPos(
                        self.hwnd,
                        HWND_TOPMOST,
                        rect.left,
                        rect.top,
                        rect.width().max(1),
                        rect.height().max(1),
                        SWP_NOACTIVATE,
                    );
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    self.last_armed = true;
                    self.last_rect = Some(rect);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                    self.last_armed = false;
                }
            }
        }

        pub fn pump_messages(&self) {
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) != 0 {
                    let _ = TranslateMessage(&msg);
                    let _ = DispatchMessageW(&msg);
                }
            }
        }

        pub fn poll_events(&self) -> Vec<DropCatcherEvent> {
            self.shared
                .lock()
                .map(|mut g| g.drain_events())
                .unwrap_or_default()
        }

        #[allow(dead_code)]
        pub fn as_drop_target_raw(&self) -> *mut ComDropTarget {
            self.drop_target_ptr
        }
    }

    impl Drop for NativeDropCatcherWindow {
        fn drop(&mut self) {
            unsafe {
                if !self.hwnd.is_null() {
                    let _ = RevokeDragDrop(self.hwnd);
                    let _ = DestroyWindow(self.hwnd);
                    self.hwnd = std::ptr::null_mut();
                }
                if !self.drop_target_ptr.is_null() {
                    dt_release(self.drop_target_ptr);
                    self.drop_target_ptr = std::ptr::null_mut();
                }
                if self.ole_hr == S_OK || self.ole_hr == S_FALSE {
                    OleUninitialize();
                }
            }
        }
    }

    pub fn is_sys_drag_image_visible() -> bool {
        struct Search {
            found: bool,
        }
        unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
            if IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            let mut buf = [0u16; 64];
            let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if n > 0 {
                let cls = String::from_utf16_lossy(&buf[..n as usize]);
                if cls == "SysDragImage" {
                    let st = &mut *(lp as *mut Search);
                    st.found = true;
                    return 0;
                }
            }
            1
        }
        let mut s = Search { found: false };
        unsafe {
            let _ = EnumWindows(Some(cb), (&mut s as *mut Search) as LPARAM);
        }
        s.found
    }

    fn thread_in_movesize(tid: u32) -> bool {
        if tid == 0 {
            return false;
        }
        unsafe {
            let mut gui: GUITHREADINFO = std::mem::zeroed();
            gui.cb_size = std::mem::size_of::<GUITHREADINFO>() as u32;
            if GetGUIThreadInfo(tid, &mut gui) == 0 {
                return false;
            }
            (gui.flags & GUI_INMOVESIZE) != 0
        }
    }

    /// 探测前台窗是否处于拖窗态（`GUI_INMOVESIZE`）、是否归属本进程，以及经 `desktop_context::classify_window` 判定的 `game`/`creative`/`privacy`。
    pub fn probe_foreground_window_flags(self_pid: u32) -> (bool, bool, bool, bool) {
        unsafe {
            // 若当前桌宠自身 GUI 线程正处于拖动 Avatar 窗口状态，同样视作 movesize 排除
            let self_tid = GetCurrentThreadId();
            if thread_in_movesize(self_tid) {
                return (true, false, false, true);
            }

            let fg = GetForegroundWindow();
            if fg.is_null() {
                return (false, false, false, false);
            }
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(fg, &mut pid);
            let in_movesize = thread_in_movesize(tid);
            if pid == 0 {
                return (in_movesize, false, false, false);
            }
            if pid == self_pid {
                return (in_movesize, false, false, true);
            }

            let mut exe_path = String::new();
            let mut proc_name = String::new();
            let hproc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if !hproc.is_null() {
                let mut pbuf = [0u16; 520];
                let mut plen = pbuf.len() as u32;
                if QueryFullProcessImageNameW(hproc, 0, pbuf.as_mut_ptr(), &mut plen) != 0
                    && plen > 0
                {
                    exe_path = String::from_utf16_lossy(&pbuf[..plen as usize]);
                    proc_name = exe_path
                        .rsplit(['\\', '/'])
                        .next()
                        .unwrap_or("")
                        .to_string();
                }
                CloseHandle(hproc);
            }
            let mut tbuf = [0u16; 256];
            let tn = GetWindowTextW(fg, tbuf.as_mut_ptr(), tbuf.len() as i32);
            let title = if tn > 0 {
                String::from_utf16_lossy(&tbuf[..tn as usize])
            } else {
                String::new()
            };

            let brief =
                crate::desktop_context::classify_window(&proc_name, &exe_path, &title, pid, false);
            let is_privacy = brief.category == "privacy";
            let is_game_or_creative = brief.category == "game" || brief.category == "creative";
            (in_movesize, is_game_or_creative, is_privacy, false)
        }
    }

    pub fn is_lbutton_down() -> bool {
        unsafe { (GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0 }
    }

    pub fn is_alt_down() -> bool {
        unsafe { (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 }
    }

    #[allow(dead_code)]
    pub fn foreground_hwnd_id() -> isize {
        unsafe { GetForegroundWindow() as isize }
    }

    #[allow(dead_code)]
    pub fn sample_gui_resources() -> (u32, u32) {
        unsafe {
            let p = GetCurrentProcess() as *mut c_void;
            (
                GetGuiResources(p, GR_GDIOBJECTS),
                GetGuiResources(p, GR_USEROBJECTS),
            )
        }
    }

    #[allow(dead_code)]
    pub fn has_noactivate_toolwindow_topmost(hwnd: HWND) -> bool {
        let ex = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 };
        let req = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED;
        (ex & req) == req && (ex & WS_EX_TRANSPARENT) == 0
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 5. 高层宿主控制器 `DropCatcherHost`（供 `PetApp` 主循环挂载，初始化失败优雅降级）
// ═════════════════════════════════════════════════════════════════════════════

pub struct DropCatcherHost {
    pub arbiter: DropCatcherArbiter,
    #[cfg(windows)]
    native: Option<com_drop::NativeDropCatcherWindow>,
    degraded_reason: Option<String>,
    prev_lbutton_down: bool,
    lbutton_started_on_avatar: bool,
}

impl Default for DropCatcherHost {
    fn default() -> Self {
        Self::new()
    }
}

impl DropCatcherHost {
    /// 创建独立无激活 COM `DropCatcher` 宿主；若底层 OLE/COM 初始化失败则优雅降级，绝不崩溃桌宠主进程。
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            match com_drop::NativeDropCatcherWindow::create_and_register(RectPx::new(0, 0, 1, 1)) {
                Ok(win) => Self {
                    arbiter: DropCatcherArbiter::default(),
                    native: Some(win),
                    degraded_reason: None,
                    prev_lbutton_down: false,
                    lbutton_started_on_avatar: false,
                },
                Err(err) => Self {
                    arbiter: DropCatcherArbiter::default(),
                    native: None,
                    degraded_reason: Some(err),
                    prev_lbutton_down: false,
                    lbutton_started_on_avatar: false,
                },
            }
        }
        #[cfg(not(windows))]
        {
            Self {
                arbiter: DropCatcherArbiter::default(),
                degraded_reason: Some("非 Windows 平台已降级为面板拖放".to_string()),
                prev_lbutton_down: false,
                lbutton_started_on_avatar: false,
            }
        }
    }

    #[allow(dead_code)]
    pub fn is_native_ready(&self) -> bool {
        #[cfg(windows)]
        {
            self.native.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[allow(dead_code)]
    pub fn degraded_reason(&self) -> Option<&str> {
        self.degraded_reason.as_deref()
    }

    #[allow(dead_code)]
    pub fn is_dragging_over(&self) -> bool {
        self.arbiter.state == DropCatcherState::DraggingOver
    }

    #[allow(dead_code)]
    pub fn is_armed(&self) -> bool {
        self.arbiter.should_catch_window_be_armed()
    }

    /// 立即撤防并隐藏 `DropCatcher` 窗口（例如进入全屏静默态或热键录制态）。
    pub fn disarm(&mut self) {
        self.arbiter.reset();
        #[cfg(windows)]
        if let Some(native) = self.native.as_mut() {
            native.set_armed_rect(false, RectPx::new(0, 0, 1, 1));
        }
    }

    /// 每帧推进：先排空 COM 队列事件并驱动状态机复位，再按双阶探针决定是否在物理像素矩形上 arm。
    pub fn tick(
        &mut self,
        cursor_in_loose_silhouette: bool,
        target_rect_px: Option<RectPx>,
        now_ms: u64,
        self_pid: u32,
        suppress: bool,
    ) -> Vec<DropCatcherEvent> {
        if suppress {
            self.disarm();
            return Vec::new();
        }
        let Some(base_rect) = target_rect_px else {
            self.disarm();
            return Vec::new();
        };

        #[cfg(windows)]
        {
            let Some(native) = self.native.as_mut() else {
                return Vec::new();
            };

            native.pump_messages();
            let events = native.poll_events();
            for ev in &events {
                match ev {
                    DropCatcherEvent::DragEnter => self.arbiter.on_drag_enter(),
                    DropCatcherEvent::DragLeave | DropCatcherEvent::Dropped(_) => {
                        self.arbiter.on_drag_leave_or_drop();
                    }
                }
            }

            let lbutton_down = com_drop::is_lbutton_down();
            let alt_held = com_drop::is_alt_down();
            let active_probe =
                lbutton_down || alt_held || self.arbiter.should_catch_window_be_armed();

            let (
                sys_drag_image_visible,
                fg_gui_in_movesize,
                fg_is_game_or_creative,
                fg_is_privacy,
                fg_is_self_process,
            ) = if active_probe {
                let sys_drag = com_drop::is_sys_drag_image_visible();
                let (movesize, game_creative, privacy, is_self) =
                    com_drop::probe_foreground_window_flags(self_pid);
                (sys_drag, movesize, game_creative, privacy, is_self)
            } else {
                (false, false, false, false, false)
            };

            if !lbutton_down {
                self.lbutton_started_on_avatar = false;
            } else if !self.prev_lbutton_down
                && cursor_in_loose_silhouette
                && !sys_drag_image_visible
            {
                // 本次左键按下起手即在角色轮廓内（拖动角色或摸头），绝不误当作外部拖入
                self.lbutton_started_on_avatar = true;
            }
            self.prev_lbutton_down = lbutton_down;

            let armed = self.arbiter.step(DragProbeSample {
                sys_drag_image_visible,
                lbutton_down,
                alt_held,
                cursor_in_loose_silhouette,
                fg_gui_in_movesize,
                fg_is_game_or_creative,
                fg_is_privacy,
                fg_is_self_interaction: fg_is_self_process || self.lbutton_started_on_avatar,
                now_ms,
            });

            // 外扩 10px 物理像素裕量以完整覆盖 8px 宽松轮廓环
            let catch_rect = RectPx::new(
                base_rect.left.saturating_sub(10),
                base_rect.top.saturating_sub(10),
                base_rect.right.saturating_add(10),
                base_rect.bottom.saturating_add(10),
            );
            native.set_armed_rect(armed, catch_rect);
            events
        }

        #[cfg(not(windows))]
        {
            let _ = (cursor_in_loose_silhouette, base_rect, now_ms, self_pid);
            Vec::new()
        }
    }
}

// ═════════════════════════════════════════════════════════════════════════════
// 6. 完备单元测试
// ═════════════════════════════════════════════════════════════════════════════

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造标准 MS-SHLLINK (`.lnk`) 二进制文件（含 76B ShellLinkHeader + Unicode & ANSI LinkInfo）。
    fn build_synthetic_lnk_bytes(target_path: &str, use_unicode: bool) -> Vec<u8> {
        let mut out = vec![0u8; SHELL_LINK_HEADER_SIZE];
        // HeaderSize = 0x4C
        out[0..4].copy_from_slice(&(SHELL_LINK_HEADER_SIZE as u32).to_le_bytes());
        // LinkCLSID
        out[4..20].copy_from_slice(&SHELL_LINK_CLSID);
        // LinkFlags = HasLinkInfo
        out[20..24].copy_from_slice(&LINK_FLAG_HAS_LINK_INFO.to_le_bytes());

        // 构造 LinkInfo
        let ansi_bytes: Vec<u8> = target_path
            .bytes()
            .chain(std::iter::once(0u8))
            .collect();
        let suffix_ansi = vec![0u8];
        let volume_id: Vec<u8> = vec![
            16, 0, 0, 0, // VolumeIDSize = 16
            3, 0, 0, 0,  // DRIVE_FIXED
            0, 0, 0, 0,  // DriveSerialNumber
            16, 0, 0, 0, // VolumeLabelOffset
        ];

        let mut info = Vec::new();
        if use_unicode {
            let hdr_size = 36u32;
            let vol_off = hdr_size;
            let local_ansi_off = vol_off + volume_id.len() as u32;
            let suf_ansi_off = local_ansi_off + ansi_bytes.len() as u32;
            let uni_base_off = suf_ansi_off + suffix_ansi.len() as u32;
            let uni_base_bytes: Vec<u8> = target_path
                .encode_utf16()
                .chain(std::iter::once(0u16))
                .flat_map(|u| u.to_le_bytes())
                .collect();
            let uni_suf_off = uni_base_off + uni_base_bytes.len() as u32;
            let uni_suf_bytes = vec![0u8, 0u8];
            let total_size = uni_suf_off + uni_suf_bytes.len() as u32;

            info.extend_from_slice(&total_size.to_le_bytes());
            info.extend_from_slice(&hdr_size.to_le_bytes());
            info.extend_from_slice(&LINK_INFO_FLAG_VOLUME_ID_AND_LOCAL_BASE_PATH.to_le_bytes());
            info.extend_from_slice(&vol_off.to_le_bytes());
            info.extend_from_slice(&local_ansi_off.to_le_bytes());
            info.extend_from_slice(&0u32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
            info.extend_from_slice(&suf_ansi_off.to_le_bytes());
            info.extend_from_slice(&uni_base_off.to_le_bytes());
            info.extend_from_slice(&uni_suf_off.to_le_bytes());
            info.extend_from_slice(&volume_id);
            info.extend_from_slice(&ansi_bytes);
            info.extend_from_slice(&suffix_ansi);
            info.extend_from_slice(&uni_base_bytes);
            info.extend_from_slice(&uni_suf_bytes);
        } else {
            let hdr_size = 28u32;
            let vol_off = hdr_size;
            let local_ansi_off = vol_off + volume_id.len() as u32;
            let suf_ansi_off = local_ansi_off + ansi_bytes.len() as u32;
            let total_size = suf_ansi_off + suffix_ansi.len() as u32;

            info.extend_from_slice(&total_size.to_le_bytes());
            info.extend_from_slice(&hdr_size.to_le_bytes());
            info.extend_from_slice(&LINK_INFO_FLAG_VOLUME_ID_AND_LOCAL_BASE_PATH.to_le_bytes());
            info.extend_from_slice(&vol_off.to_le_bytes());
            info.extend_from_slice(&local_ansi_off.to_le_bytes());
            info.extend_from_slice(&0u32.to_le_bytes());
            info.extend_from_slice(&suf_ansi_off.to_le_bytes());
            info.extend_from_slice(&volume_id);
            info.extend_from_slice(&ansi_bytes);
            info.extend_from_slice(&suffix_ansi);
        }

        out.extend_from_slice(&info);
        out
    }

    /// 构造标准 32-bit BGRA `CF_DIB` 测试缓冲。
    fn build_synthetic_32bpp_dib(width: u32, height: u32) -> Vec<u8> {
        let mut dib = Vec::with_capacity(40 + (width * height * 4) as usize);
        dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
        dib.extend_from_slice(&(width as i32).to_le_bytes()); // biWidth
        dib.extend_from_slice(&(height as i32).to_le_bytes()); // biHeight (bottom-up)
        dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        dib.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
        dib.extend_from_slice(&(width * height * 4).to_le_bytes()); // biSizeImage
        dib.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
        dib.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
        dib.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        dib.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant
        for y in 0..height {
            for x in 0..width {
                dib.push(((x * 40) & 0xFF) as u8); // B
                dib.push(((y * 40) & 0xFF) as u8); // G
                dib.push(200); // R
                dib.push(0); // A=0 (测试 Windows 常见全 0 alpha 补 255)
            }
        }
        dib
    }

    #[test]
    fn phase2_arbiter_full_state_machine_tier1_tier2_exclusions_selflock_drag_leave_and_alt() {
        let mut arb = DropCatcherArbiter::default();

        // 1. 排除条件：GUI_INMOVESIZE / game / creative / privacy 绝不 arm
        for (movesize, game_creative, privacy) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let sample = DragProbeSample {
                lbutton_down: true,
                cursor_in_loose_silhouette: true,
                fg_gui_in_movesize: movesize,
                fg_is_game_or_creative: game_creative,
                fg_is_privacy: privacy,
                now_ms: 100,
                ..Default::default()
            };
            assert!(!arb.step(sample));
            assert!(!arb.step(DragProbeSample { now_ms: 500, ..sample }));
            assert_eq!(arb.state, DropCatcherState::Idle);
        }

        // 2. Tier 2 150ms 驻留 arm -> 100ms 无 DragEnter 进入 SelfLockedUntilRelease
        let hover = DragProbeSample {
            lbutton_down: true,
            cursor_in_loose_silhouette: true,
            now_ms: 1000,
            ..Default::default()
        };
        assert!(!arb.step(hover)); // DwellPending(1000)
        assert!(!arb.step(DragProbeSample { now_ms: 1120, ..hover }));
        assert!(arb.step(DragProbeSample { now_ms: 1150, ..hover })); // Armed
        assert_eq!(arb.tier2_arm_count, 1);
        assert!(!arb.step(DragProbeSample { now_ms: 1255, ..hover })); // +105ms -> SelfLock
        assert_eq!(arb.state, DropCatcherState::SelfLockedUntilRelease);
        assert_eq!(arb.self_lock_count, 1);

        // 左键未松开前始终保持自锁
        assert!(!arb.step(DragProbeSample { now_ms: 1400, ..hover }));

        // 松开左键解除自锁
        assert!(!arb.step(DragProbeSample {
            lbutton_down: false,
            now_ms: 1500,
            ..Default::default()
        }));
        assert_eq!(arb.state, DropCatcherState::Idle);

        // 3. Tier 1 SysDragImage 立即 arm -> DragEnter 进入 DraggingOver -> DragLeave 严格复位 Idle
        assert!(arb.step(DragProbeSample {
            sys_drag_image_visible: true,
            lbutton_down: true,
            cursor_in_loose_silhouette: true,
            now_ms: 2000,
            ..Default::default()
        }));
        assert_eq!(arb.tier1_arm_count, 1);
        arb.on_drag_enter();
        assert_eq!(arb.state, DropCatcherState::DraggingOver);
        assert!(arb.step(DragProbeSample {
            sys_drag_image_visible: true,
            lbutton_down: true,
            cursor_in_loose_silhouette: true,
            now_ms: 2800,
            ..Default::default()
        }));
        // 关键修复验证：收到 DragLeave 必须立刻将 DraggingOver 复位为 Idle，绝不滞留
        arb.on_drag_leave_or_drop();
        assert_eq!(arb.state, DropCatcherState::Idle);

        // 4. 暂存闸门/本进程自身前台或角色起手拖动期间（无 SysDragImage），即使按 Alt 或长按左键也绝不 arm 吞鼠标
        let self_drag = DragProbeSample {
            lbutton_down: true,
            alt_held: true,
            cursor_in_loose_silhouette: true,
            fg_is_self_interaction: true,
            now_ms: 3000,
            ..Default::default()
        };
        assert!(!arb.step(self_drag));
        assert!(!arb.step(DragProbeSample { now_ms: 3500, ..self_drag }));
        assert_eq!(arb.state, DropCatcherState::Idle);
        // 但若确实出现外部 SysDragImage，仍可正常通过 Tier 1 接物
        assert!(arb.step(DragProbeSample {
            alt_held: false,
            sys_drag_image_visible: true,
            ..self_drag
        }));
        arb.on_drag_leave_or_drop();

        // 4. Alt 手动投喂兜底：在 creative 窗允许手动投喂，但绝不拦截 privacy 窗
        assert!(!arb.step(DragProbeSample {
            lbutton_down: true,
            alt_held: true,
            cursor_in_loose_silhouette: true,
            fg_is_privacy: true,
            now_ms: 3000,
            ..Default::default()
        }));
        assert_eq!(arb.state, DropCatcherState::Idle);

        assert!(arb.step(DragProbeSample {
            lbutton_down: true,
            alt_held: true,
            cursor_in_loose_silhouette: true,
            fg_is_game_or_creative: true,
            fg_is_privacy: false,
            now_ms: 3100,
            ..Default::default()
        }));
        assert!(arb.should_catch_window_be_armed());
        assert_eq!(arb.alt_arm_count, 1);
    }

    #[test]
    fn phase2_validate_dropped_path_rejects_sensitive_drive_root_and_lnk_targets() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "as_pet_lnk_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);

        // 1. 敏感目录、文件、AppData 分级、盘符根、ADS、尾部点/空格绕过硬拒
        for bad in [
            r"C:\Users\<USER>\.ssh\id_rsa",
            r"C:\Users\<USER>\.ssh\id_ed25519",
            r"C:\Users\<USER>\.ssh\known_hosts",
            r"C:\Users\<USER>\.gnupg\secring.gpg",
            r"C:\Users\<USER>\.aws\credentials",
            r"C:\Users\<USER>\.azure\accessTokens.json",
            r"C:\Users\<USER>\AppData",
            r"C:\Users\<USER>\AppData\Local",
            r"C:\Users\<USER>\AppData\LocalLow\Vendor\cfg.txt",
            r"C:\Users\<USER>\AppData\Local\Temp",
            r"C:\Users\<USER>\AppData\Local\Temp\Credentials\secret.txt",
            r"C:\Users\<USER>\AppData\Local\Microsoft\Vault\vault.vcrd",
            r"C:\Users\<USER>\AppData\Local\Microsoft\Protect\masterkey",
            r"C:\Users\<USER>\AppData\Local\Mozilla\Firefox\Profiles\abc\logins.json",
            r"C:\Users\<USER>\AppData\Roaming\AgentSoul\token.txt",
            r"C:\Users\<USER>\AppData\Local\Google\Chrome\User Data\Default\Cookies",
            r"C:\Users\<USER>\AppData\Local\Microsoft\Edge\User Data\Default\Login Data",
            r"D:\Project\.env",
            r"D:\Project\.env.production",
            r"D:\Project\auth-token.txt",
            r"D:\Project\secrets.json",
            r"D:\Project\token.txt. ",
            r"D:\Certs\server.pem...",
            r"D:\Certs\private.key",
            r"D:\Certs\store.jks",
            r"D:\Certs\app.keystore",
            r"D:\Certs\api.secret",
            r"C:\Windows\System32\config\SAM",
            r"C:\Windows\System32\config\SECURITY",
            r"C:\Windows\NTDS\ntds.dit",
            r"C:\Windows\System32\drivers\etc\hosts",
            r"D:\Work\notes.txt:hidden_ads",
            r"C:\",
            r"D:\",
        ] {
            assert!(
                matches!(
                    validate_dropped_path(Path::new(bad)),
                    DroppedPathVerdict::RejectedSensitive(_)
                ),
                "敏感路径必须被硬拒: {bad}"
            );
        }

        // USERPROFILE 根本身及其祖先目录（如 C:\Users）必须硬拒
        if let Ok(home) = std::env::var("USERPROFILE") {
            let home_p = PathBuf::from(&home);
            assert!(matches!(
                validate_dropped_path(&home_p),
                DroppedPathVerdict::RejectedSensitive(_)
            ));
            if let Some(parent) = home_p.parent() {
                assert!(matches!(
                    validate_dropped_path(parent),
                    DroppedPathVerdict::RejectedSensitive(_)
                ));
            }
        }
        // Temp 根目录本身硬拒
        assert!(matches!(
            validate_dropped_path(&std::env::temp_dir()),
            DroppedPathVerdict::RejectedSensitive(_)
        ));

        // 2. 不存在的路径必须 fail-closed 拒收（禁止 canonicalize 失败后静默放行）
        let ghost_path = tmp_dir.join("definitely_missing_99999.log");
        assert!(
            matches!(
                validate_dropped_path(&ghost_path),
                DroppedPathVerdict::RejectedSensitive(_)
            ),
            "不存在路径必须 fail-closed 拒收"
        );

        // 3. 真实存在的普通临时图片与外部只读文件准确分类（Temp 下的普通非敏感文件放行）
        let normal_png = tmp_dir.join("demo.png");
        let normal_file = tmp_dir.join("normal_notes.log");
        std::fs::write(&normal_png, b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(&normal_file, "hello log").unwrap();
        assert!(matches!(
            validate_dropped_path(&normal_png),
            DroppedPathVerdict::ImageFile(_)
        ));
        assert!(matches!(
            validate_dropped_path(&normal_file),
            DroppedPathVerdict::ReadableExternalFile(_)
        ));

        // 4. extra_sensitive_dirs（Core dataDir）及其内图片/祖先目录硬拒，防止 ImageFile 绕过 Node 侧校验
        let fake_core_parent = tmp_dir.join("fake_core_root");
        let fake_data_dir = fake_core_parent.join("data");
        let _ = std::fs::create_dir_all(&fake_data_dir);
        let core_img = fake_data_dir.join("avatar_secret.png");
        std::fs::write(&core_img, b"\x89PNG\r\n\x1a\n").unwrap();
        let extras = vec![fake_data_dir.clone()];
        assert!(matches!(
            validate_dropped_path_with_sensitive_dirs(&core_img, &extras),
            DroppedPathVerdict::RejectedSensitive(_)
        ));
        assert!(matches!(
            validate_dropped_path_with_sensitive_dirs(&fake_data_dir, &extras),
            DroppedPathVerdict::RejectedSensitive(_)
        ));
        assert!(matches!(
            validate_dropped_path_with_sensitive_dirs(&fake_core_parent, &extras),
            DroppedPathVerdict::RejectedSensitive(_)
        ));

        // 5. 真实二进制 `.lnk`（正常目标 vs 敏感目标 vs `..` 跳转 vs 嵌套 `.lnk` vs ForceNoLinkInfo / 溢出 / 损坏后缀 fail-closed）
        let good_lnk = tmp_dir.join("good_link.lnk");
        std::fs::write(
            &good_lnk,
            build_synthetic_lnk_bytes(&normal_file.to_string_lossy(), true),
        )
        .unwrap();
        match validate_dropped_path(&good_lnk) {
            DroppedPathVerdict::ReadableExternalFile(resolved) => {
                assert!(
                    resolved
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with("normal_notes.log"),
                    "resolved={resolved:?}"
                );
            }
            other => panic!("正常目标 .lnk 应放行并展开至真实文件，实得: {other:?}"),
        }

        let bad_target_lnk = tmp_dir.join("evil_ssh.lnk");
        std::fs::write(
            &bad_target_lnk,
            build_synthetic_lnk_bytes(r"C:\Users\<USER>\.ssh\id_ed25519", false),
        )
        .unwrap();
        assert!(matches!(
            validate_dropped_path(&bad_target_lnk),
            DroppedPathVerdict::RejectedSensitive(_)
        ));

        let parent_dir_lnk = tmp_dir.join("dotdot.lnk");
        std::fs::write(
            &parent_dir_lnk,
            build_synthetic_lnk_bytes(r"C:\Work\..\Users\admin\notes.txt", false),
        )
        .unwrap();
        assert!(matches!(
            validate_dropped_path(&parent_dir_lnk),
            DroppedPathVerdict::RejectedSensitive(_)
        ));

        let nested_lnk = tmp_dir.join("nested.lnk");
        std::fs::write(
            &nested_lnk,
            build_synthetic_lnk_bytes(&good_lnk.to_string_lossy(), true),
        )
        .unwrap();
        assert!(matches!(
            validate_dropped_path(&nested_lnk),
            DroppedPathVerdict::RejectedSensitive(_)
        ));

        // LINK_FLAG_FORCE_NO_LINKINFO (0x100) 必须显式 fail-closed
        let mut force_no_li = build_synthetic_lnk_bytes(&normal_file.to_string_lossy(), true);
        let old_flags = u32::from_le_bytes(force_no_li[20..24].try_into().unwrap());
        force_no_li[20..24].copy_from_slice(&(old_flags | LINK_FLAG_FORCE_NO_LINKINFO).to_le_bytes());
        assert!(parse_lnk_local_base_path_bytes(&force_no_li).is_err());

        // info_size = u32::MAX 溢出防御（绝不 panic）
        let mut overflow_li = build_synthetic_lnk_bytes(&normal_file.to_string_lossy(), false);
        overflow_li[SHELL_LINK_HEADER_SIZE..SHELL_LINK_HEADER_SIZE + 4]
            .copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(parse_lnk_local_base_path_bytes(&overflow_li).is_err());

        // CommonPathSuffix 偏移非 0 但缺少 NUL 终止符必须 fail-closed 返回 Err
        let mut bad_suffix_li = build_synthetic_lnk_bytes(r"C:\Work", false);
        // 把末尾原本给 CommonPathSuffix 预留的 NUL 字节改成非 NUL 字节 'X'
        let last_idx = bad_suffix_li.len() - 1;
        bad_suffix_li[last_idx] = b'X';
        assert!(
            parse_lnk_local_base_path_bytes(&bad_suffix_li).is_err(),
            "损坏且缺少 NUL 终止符的 CommonPathSuffix 必须 fail-closed"
        );

        let corrupt_lnk = tmp_dir.join("corrupt.lnk");
        std::fs::write(&corrupt_lnk, b"NOT_A_VALID_SHLLINK_BINARY").unwrap();
        assert!(matches!(
            validate_dropped_path(&corrupt_lnk),
            DroppedPathVerdict::RejectedSensitive(_)
        ));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn phase2_cf_dib_converts_to_valid_png_magic_bytes() {
        let dib = build_synthetic_32bpp_dib(16, 12);
        let bmp = assemble_bmp_from_dib(&dib).expect("应拼装合法 14B BITMAPFILEHEADER");
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(bmp.len(), 14 + dib.len());

        let png = dib_to_png_bytes(&dib).expect("CF_DIB 应成功转为 PNG 字节");
        assert_eq!(detect_image_mime(&png), Some("image/png"));
        let decoded = image::load_from_memory(&png).expect("输出的 PNG 必须可被标准解码");
        assert_eq!(decoded.width(), 16);
        assert_eq!(decoded.height(), 12);
        // 验证全 0 alpha 已自动补齐为不透明 255
        assert_eq!(decoded.to_rgba8().get_pixel(0, 0)[3], 255);
    }

    #[cfg(windows)]
    #[test]
    fn phase2_native_com_dropcatcher_event_queue_drag_leave_and_synthetic_dib_text_drop() {
        use com_drop::*;
        use std::ffi::c_void;
        use std::sync::atomic::{AtomicU32, Ordering};

        #[repr(C)]
        struct SynthMultiDataObject {
            vtbl: *const IDataObjectVtbl,
            ref_count: AtomicU32,
            format: u16,
            raw_bytes: Vec<u8>,
        }

        unsafe extern "system" fn s_qi(
            this: *mut c_void,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32 {
            if ppv.is_null() {
                return E_POINTER;
            }
            if !riid.is_null() && (*riid == IID_IUNKNOWN || *riid == IID_IDATAOBJECT) {
                s_add_ref(this);
                *ppv = this;
                S_OK
            } else {
                *ppv = std::ptr::null_mut();
                E_NOINTERFACE
            }
        }
        unsafe extern "system" fn s_add_ref(this: *mut c_void) -> u32 {
            (*(this as *mut SynthMultiDataObject))
                .ref_count
                .fetch_add(1, Ordering::Relaxed)
                + 1
        }
        unsafe extern "system" fn s_release(this: *mut c_void) -> u32 {
            let obj = this as *mut SynthMultiDataObject;
            let prev = (*obj).ref_count.fetch_sub(1, Ordering::Release);
            if prev == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                drop(Box::from_raw(obj));
                0
            } else {
                prev - 1
            }
        }
        unsafe extern "system" fn s_qgd(this: *mut c_void, fmt: *mut FORMATETC) -> i32 {
            let obj = &*(this as *const SynthMultiDataObject);
            if !fmt.is_null()
                && (*fmt).cf_format == obj.format
                && ((*fmt).tymed & TYMED_HGLOBAL) != 0
            {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }
        unsafe extern "system" fn s_get_data(
            this: *mut c_void,
            fmt: *mut FORMATETC,
            med: *mut STGMEDIUM,
        ) -> i32 {
            if fmt.is_null() || med.is_null() {
                return E_POINTER;
            }
            if s_qgd(this, fmt) != S_OK {
                return DV_E_FORMATETC;
            }
            let obj = &*(this as *const SynthMultiDataObject);
            let hmem = GlobalAlloc(GMEM_MOVEABLE, obj.raw_bytes.len());
            if hmem.is_null() {
                return E_POINTER;
            }
            let dst = GlobalLock(hmem) as *mut u8;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(obj.raw_bytes.as_ptr(), dst, obj.raw_bytes.len());
                let _ = GlobalUnlock(hmem);
            }
            *med = STGMEDIUM {
                tymed: TYMED_HGLOBAL,
                h_global: hmem,
                p_unk_for_release: std::ptr::null_mut(),
            };
            S_OK
        }
        unsafe extern "system" fn s_ni2(
            _: *mut c_void,
            _: *mut FORMATETC,
            _: *mut STGMEDIUM,
        ) -> i32 {
            E_NOTIMPL
        }
        unsafe extern "system" fn s_nic(
            _: *mut c_void,
            _: *mut FORMATETC,
            _: *mut FORMATETC,
        ) -> i32 {
            E_NOTIMPL
        }
        unsafe extern "system" fn s_nis(
            _: *mut c_void,
            _: *mut FORMATETC,
            _: *mut STGMEDIUM,
            _: i32,
        ) -> i32 {
            E_NOTIMPL
        }
        unsafe extern "system" fn s_nie(_: *mut c_void, _: u32, _: *mut *mut c_void) -> i32 {
            E_NOTIMPL
        }
        unsafe extern "system" fn s_nid(
            _: *mut c_void,
            _: *mut FORMATETC,
            _: u32,
            _: *mut c_void,
            _: *mut u32,
        ) -> i32 {
            E_NOTIMPL
        }
        unsafe extern "system" fn s_niu(_: *mut c_void, _: u32) -> i32 {
            E_NOTIMPL
        }
        unsafe extern "system" fn s_nied(_: *mut c_void, _: *mut *mut c_void) -> i32 {
            E_NOTIMPL
        }

        static VTBL: IDataObjectVtbl = IDataObjectVtbl {
            query_interface: s_qi,
            add_ref: s_add_ref,
            release: s_release,
            get_data: s_get_data,
            get_data_here: s_ni2,
            query_get_data: s_qgd,
            get_canonical_format_etc: s_nic,
            set_data: s_nis,
            enum_format_etc: s_nie,
            d_advise: s_nid,
            d_unadvise: s_niu,
            enum_d_advise: s_nied,
        };

        let make_synth = |format: u16, raw_bytes: Vec<u8>| -> *mut c_void {
            Box::into_raw(Box::new(SynthMultiDataObject {
                vtbl: &VTBL,
                ref_count: AtomicU32::new(1),
                format,
                raw_bytes,
            })) as *mut c_void
        };

        let fg_before = foreground_hwnd_id();
        let (gdi_before, user_before) = sample_gui_resources();

        let mut catcher =
            NativeDropCatcherWindow::create_and_register(RectPx::new(40, 40, 260, 320))
                .expect("NativeDropCatcherWindow 注册必须成功");
        assert_eq!(catcher.reg_hr, S_OK);
        assert!(has_noactivate_toolwindow_topmost(catcher.hwnd));

        // Arm / Disarm 绝不抢占系统前台焦点
        catcher.set_armed_rect(true, RectPx::new(40, 40, 260, 320));
        catcher.pump_messages();
        let fg_during = foreground_hwnd_id();
        assert!(
            fg_during != catcher.hwnd as isize || fg_during == fg_before,
            "DropCatcher arm 绝不能抢占前台焦点"
        );
        catcher.set_armed_rect(false, RectPx::new(40, 40, 260, 320));
        catcher.pump_messages();

        let dt = catcher.as_drop_target_raw();
        let pt = POINTL { x: 100, y: 120 };

        // 场景 A：DragEnter -> DragLeave 有序事件队列 + 状态机复位验证
        let utf16_bytes: Vec<u8> = "测试拖入引用文本"
            .encode_utf16()
            .chain(std::iter::once(0u16))
            .flat_map(|u| u.to_le_bytes())
            .collect();
        let synth_txt = make_synth(CF_UNICODETEXT, utf16_bytes);
        let mut eff = 0u32;
        unsafe {
            assert_eq!(((*(*dt).vtbl).drag_enter)(dt, synth_txt, 1, pt, &mut eff), S_OK);
            assert_eq!(eff, DROPEFFECT_COPY);
            assert_eq!(((*(*dt).vtbl).drag_leave)(dt), S_OK);
        }
        let mut arb = DropCatcherArbiter::default();
        arb.state = DropCatcherState::Armed {
            armed_at_ms: 100,
            via_tier1: true,
        };
        let evs_a = catcher.poll_events();
        assert_eq!(evs_a, vec![DropCatcherEvent::DragEnter, DropCatcherEvent::DragLeave]);
        for ev in &evs_a {
            match ev {
                DropCatcherEvent::DragEnter => arb.on_drag_enter(),
                DropCatcherEvent::DragLeave | DropCatcherEvent::Dropped(_) => {
                    arb.on_drag_leave_or_drop();
                }
            }
        }
        assert_eq!(arb.state, DropCatcherState::Idle, "DragLeave 后必须回到 Idle");

        // 场景 B：DragEnter -> DragOver -> Drop 文本载荷 + CF_DIB 转标准 PNG 载荷
        let synth_dib = make_synth(CF_DIB, build_synthetic_32bpp_dib(8, 8));
        unsafe {
            assert_eq!(((*(*dt).vtbl).drag_enter)(dt, synth_txt, 1, pt, &mut eff), S_OK);
            assert_eq!(((*(*dt).vtbl).drag_over)(dt, 1, pt, &mut eff), S_OK);
            assert_eq!(((*(*dt).vtbl).drop)(dt, synth_txt, 0, pt, &mut eff), S_OK);
            assert_eq!(((*(*dt).vtbl).drag_enter)(dt, synth_dib, 1, pt, &mut eff), S_OK);
            assert_eq!(((*(*dt).vtbl).drop)(dt, synth_dib, 0, pt, &mut eff), S_OK);
            s_release(synth_txt);
            s_release(synth_dib);
        }
        let evs_b = catcher.poll_events();
        assert_eq!(evs_b.len(), 4);
        assert_eq!(evs_b[0], DropCatcherEvent::DragEnter);
        assert_eq!(
            evs_b[1],
            DropCatcherEvent::Dropped(DropPayload::Text("测试拖入引用文本".to_string()))
        );
        assert_eq!(evs_b[2], DropCatcherEvent::DragEnter);
        match &evs_b[3] {
            DropCatcherEvent::Dropped(DropPayload::ImageBytes { mime, bytes, .. }) => {
                assert_eq!(mime, "image/png");
                assert_eq!(detect_image_mime(bytes), Some("image/png"));
            }
            other => panic!("应收到 CF_DIB 转换后的 PNG 载荷，实得: {other:?}"),
        }

        // 干净析构与零句柄泄漏校验
        drop(catcher);
        let (gdi_after, user_after) = sample_gui_resources();
        assert!(
            (gdi_after as i64 - gdi_before as i64).abs() <= 4,
            "GDI 句柄异常增长: before={gdi_before}, after={gdi_after}"
        );
        assert!(
            (user_after as i64 - user_before as i64).abs() <= 4,
            "USER 句柄异常增长: before={user_before}, after={user_after}"
        );
    }
}
