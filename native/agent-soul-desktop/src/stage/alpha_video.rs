//! `soul-stage` 路线 C1：双通道 Packed H.264/MP4 透明循环视频渲染引擎 (`AlphaVideoActor`)。
//!
//! 核心架构（SurfCore 双缓冲零黑闪工业升级版）：
//! - **Packed 左右双通道几何布局**：`[左: Logical RGB] + [中间: 8px Guard Band 防宏块串色] + [右: 全分辨率 Alpha]`；
//! - **后台零黑窗 `ffmpeg.exe` 守护流 + 3 槽无锁竞争复用环 (`Yuv420TripleRing`)**：
//!   `CREATE_NO_WINDOW` 管道流式读取 `yuv420p` 裸帧填入固定 3 槽循环缓冲，全程零堆内存重分配；
//! - **OpenGL 3.3 单 Pass BT.709 + TV-Range 去灰框**：
//!   `Y / U / V` 三张 `GL_R8` 纹理 `tex_sub_image_2d` 上传，片元着色器单 Pass 解码 BT.709 色彩并精确扣除
//!   Limited/TV-Range `16.0 / 255.0` 黑电平与 1-LSB 量化底噪，彻底根除透明视频常见的半透明灰雾外框；
//! - **First-Frame Barrier + 250ms 零黑闪交叉淡入状态机**：
//!   `0ms` 由 `poster.png`（内置 `MicroMotionActor` 呼吸垫底）瞬时顶上；启动或切状态时严守首帧屏障，
//!   直到新视频流真实首帧解码就绪才启动 `250ms` 平滑交叉淡入；若本机未安装 `ffmpeg`，100% 优雅回退
//!   静态呼吸 `poster` 模式，绝不报错或崩溃。

use std::collections::BTreeMap;
use std::env;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use eframe::glow::HasContext;
use egui::{vec2, Painter};
use serde::{Deserialize, Serialize};

use super::gl_common::{
    build_stage_ortho_mvp, compile_gl_program, estimate_yuv420p_vram_bytes, f32_slice_as_bytes,
    glow, read_file_no_symlink, u32_slice_as_bytes, upload_r8_plane_texture,
    verify_path_no_symlink, GlInitCleanupGuard, StageGlStateGuard, StageGlViewport,
};
use super::micro_motion::MicroMotionActor;
use super::{
    ActorCapabilities, ActorKind, BottomFeather, StageActor, StageAffectiveInput, StageAmbientTint,
    StageHitOutcome, StageRenderViewport,
};
use crate::affective::AffectiveState;
use crate::live2d::Live2DAction;

/// 默认左右分栏中间隔离带像素宽度（防 H.264 16x16 宏块振铃与 4:2:0 色度越界串色）。
pub const DEFAULT_GUARD_BAND_PX: u32 = 8;
/// 跨越 First-Frame Barrier 后的零黑闪交叉淡入时长（250ms）。
pub const CROSSFADE_DURATION_SEC: f32 = 0.25;
/// 清单文件最大体积（512 KiB）。
const MAX_AVLOOP_MANIFEST_BYTES: u64 = 512 * 1024;
/// 海报图最大体积（64 MiB）。
const MAX_POSTER_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

fn default_schema_version() -> u32 {
    1
}
fn default_guard_band_px() -> u32 {
    DEFAULT_GUARD_BAND_PX
}
fn default_fps() -> f32 {
    30.0
}
fn default_clip_name() -> String {
    "idle".to_string()
}

/// `.avloop` 透明循环视频包配置清单 (`avloop.json`)。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AvLoopManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    /// 角色单侧逻辑画面宽度（像素）
    pub logical_width: u32,
    /// 角色单侧逻辑画面高度（像素）
    pub logical_height: u32,
    /// 左右 RGB 与 Alpha 之间的隔离带宽度（默认 `8` 像素）
    #[serde(default = "default_guard_band_px")]
    pub guard_band_px: u32,
    /// 可选显式指定编码帧总宽度（未填时自动按 `(logical_width * 2 + guard_band_px + 1) & !1` 计算）
    #[serde(default)]
    pub packed_width: u32,
    /// 可选显式指定编码帧总高度（未填时自动按 `(logical_height + 1) & !1` 计算）
    #[serde(default)]
    pub packed_height: u32,
    #[serde(default = "default_fps")]
    pub fps: f32,
    /// 是否为 Full-Range (`0..255`) YUV；默认 `false`（标准 H.264 TV-Range `16..235`）
    #[serde(default)]
    pub full_range: bool,
    /// 首帧 0ms 垫底与无 `ffmpeg` 回退用的透明静态立绘文件名（如 `"poster.png"`）
    #[serde(default)]
    pub poster_image: Option<String>,
    #[serde(default = "default_clip_name")]
    pub default_clip: String,
    /// 状态剪辑表（如 `"idle" -> "idle.mp4"`, `"talking" -> "talking.mp4"`）
    #[serde(default)]
    pub clips: BTreeMap<String, String>,
}

impl AvLoopManifest {
    #[inline]
    pub fn resolved_packed_dims(&self) -> (u32, u32) {
        let pw = if self.packed_width >= self.logical_width * 2 {
            self.packed_width & !1
        } else {
            (self.logical_width.saturating_mul(2) + self.guard_band_px + 1) & !1
        };
        let ph = if self.packed_height >= self.logical_height {
            self.packed_height & !1
        } else {
            (self.logical_height + 1) & !1
        };
        (pw.max(4), ph.max(4))
    }
}

/// First-Frame Barrier 零黑闪交叉淡入状态机公开快照。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlphaVideoPlaybackPhase {
    /// 无 `ffmpeg` 或尚无可用视频剪辑，由呼吸微动 `poster` 优雅兜底
    FallbackPosterBreathing,
    /// `0ms` 海报垫底中，正在等待初始视频流产出第 1 帧
    WaitingInitialFirstFrame,
    /// 后台新状态剪辑正在解码第 1 帧，前台保持旧视频流 100% 不透明零黑闪
    WaitingTargetFirstFrame,
    /// 新剪辑首帧已跨越屏障，正在执行 `250ms` 双槽平滑交叉淡入（参数为 `0.0..=1.0` 混合权重）
    Crossfading { progress: f32 },
    /// 单个活跃视频流稳定播放中
    StreamingActive,
}

// ============================================================================
// 固定 3 槽零分配无竞争 YUV420P 环形缓冲 (`Yuv420TripleRing`)
// ============================================================================

pub struct YuvPlaneSlot {
    pub packed_w: u32,
    pub packed_h: u32,
    pub seq: u64,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
}

impl YuvPlaneSlot {
    fn new_preallocated(packed_w: u32, packed_h: u32) -> Self {
        let pw = (packed_w.max(2) & !1) as usize;
        let ph = (packed_h.max(2) & !1) as usize;
        let y_len = pw * ph;
        let uv_len = (pw / 2) * (ph / 2);
        // 初始化为标准 TV-Range 透明黑底 (Y=16, U=128, V=128)
        Self {
            packed_w: pw as u32,
            packed_h: ph as u32,
            seq: 0,
            y: vec![16u8; y_len],
            u: vec![128u8; uv_len],
            v: vec![128u8; uv_len],
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct TripleIndexState {
    write_idx: usize,
    ready_idx: usize,
    read_idx: usize,
    has_fresh_ready: bool,
    next_seq: u64,
    published_seq: u64,
}

/// 固定 3 槽乒乓复用环：`{write_idx, ready_idx, read_idx}` 恒为 `{0, 1, 2}` 的全排列，
/// 后台解码线程与 GL 上传线程永不触碰同一槽位，全程零堆内存分配。
pub struct Yuv420TripleRing {
    packed_w: u32,
    packed_h: u32,
    slots: [Mutex<YuvPlaneSlot>; 3],
    index_state: Mutex<TripleIndexState>,
}

impl Yuv420TripleRing {
    pub fn new(packed_w: u32, packed_h: u32) -> Self {
        let pw = (packed_w.max(2)) & !1;
        let ph = (packed_h.max(2)) & !1;
        Self {
            packed_w: pw,
            packed_h: ph,
            slots: [
                Mutex::new(YuvPlaneSlot::new_preallocated(pw, ph)),
                Mutex::new(YuvPlaneSlot::new_preallocated(pw, ph)),
                Mutex::new(YuvPlaneSlot::new_preallocated(pw, ph)),
            ],
            index_state: Mutex::new(TripleIndexState {
                write_idx: 0,
                ready_idx: 1,
                read_idx: 2,
                has_fresh_ready: false,
                next_seq: 1,
                published_seq: 0,
            }),
        }
    }

    #[inline]
    pub fn packed_dims(&self) -> (u32, u32) {
        (self.packed_w, self.packed_h)
    }

    #[inline]
    pub fn frame_byte_len(&self) -> usize {
        let y = (self.packed_w as usize) * (self.packed_h as usize);
        y + (y / 2)
    }

    pub fn has_first_frame(&self) -> bool {
        self.index_state
            .lock()
            .ok()
            .is_some_and(|s| s.published_seq > 0)
    }

    pub fn published_seq(&self) -> u64 {
        self.index_state
            .lock()
            .ok()
            .map(|s| s.published_seq)
            .unwrap_or(0)
    }

    /// 生产者入口：填充当前独占 `write_idx` 槽并在完成后原子交换进 `ready_idx`。
    pub fn write_next_frame_with<F>(&self, writer: F) -> Result<u64, String>
    where
        F: FnOnce(&mut [u8], &mut [u8], &mut [u8]) -> Result<(), String>,
    {
        let (w_idx, seq) = {
            let st = self
                .index_state
                .lock()
                .map_err(|_| "YUV 环索引锁损坏".to_string())?;
            (st.write_idx, st.next_seq)
        };

        {
            let mut guard = self.slots[w_idx]
                .lock()
                .map_err(|_| "YUV 写槽锁损坏".to_string())?;
            let slot = &mut *guard;
            writer(&mut slot.y, &mut slot.u, &mut slot.v)?;
            slot.seq = seq;
        }

        let mut st = self
            .index_state
            .lock()
            .map_err(|_| "YUV 环索引锁损坏".to_string())?;
        let old_ready = st.ready_idx;
        st.ready_idx = w_idx;
        st.write_idx = old_ready;
        st.has_fresh_ready = true;
        st.published_seq = seq;
        st.next_seq = seq.saturating_add(1);
        Ok(seq)
    }

    /// 消费者入口：若有新就绪帧则将其交换进 `read_idx`，并将最新帧借用给回调上传 GPU。
    pub fn read_latest_frame_with<F, R>(&self, reader: F) -> Option<R>
    where
        F: FnOnce(&YuvPlaneSlot) -> R,
    {
        let r_idx = {
            let mut st = self.index_state.lock().ok()?;
            if st.published_seq == 0 {
                return None;
            }
            if st.has_fresh_ready {
                let old_read = st.read_idx;
                st.read_idx = st.ready_idx;
                st.ready_idx = old_read;
                st.has_fresh_ready = false;
            }
            st.read_idx
        };
        let slot = self.slots[r_idx].lock().ok()?;
        if slot.seq == 0 {
            return None;
        }
        Some(reader(&slot))
    }
}

// ============================================================================
// 纯算法参考：BT.709 TV-Range 解码 + 去灰框 Alpha 合成（与 GLSL 100% 数学同源）
// ============================================================================

/// 与 GLSL 330 片元着色器逐项对应的 CPU 参考解码函数（用于离线像素级验收测试）。
pub fn decode_bt709_packed_pixel_cpu(
    y_rgb: u8,
    u_rgb: u8,
    v_rgb: u8,
    y_alpha: u8,
    full_range: bool,
) -> [f32; 4] {
    let y_r = y_rgb as f32 / 255.0;
    let u_r = u_rgb as f32 / 255.0;
    let v_r = v_rgb as f32 / 255.0;
    let a_r = y_alpha as f32 / 255.0;

    let (y_lin, cb, cr, mut alpha) = if full_range {
        (y_r, u_r - (128.0 / 255.0), v_r - (128.0 / 255.0), a_r)
    } else {
        let yl = ((y_r - (16.0 / 255.0)) * (255.0 / 219.0)).clamp(0.0, 1.0);
        let cb_l = (u_r - (128.0 / 255.0)) * (255.0 / 224.0);
        let cr_l = (v_r - (128.0 / 255.0)) * (255.0 / 224.0);
        let al = ((a_r - (16.0 / 255.0)) * (255.0 / 219.0)).clamp(0.0, 1.0);
        (yl, cb_l, cr_l, al)
    };

    // 斩断 H.264 1-LSB 暗部量化残余，确保透明背景绝对 0.0 Alpha 零灰雾框
    let t = ((alpha - 0.006) / (0.022 - 0.006)).clamp(0.0, 1.0);
    let gate = t * t * (3.0 - 2.0 * t);
    alpha *= gate;

    let r = (y_lin + 1.5748 * cr).clamp(0.0, 1.0);
    let g = (y_lin - 0.187324 * cb - 0.468124 * cr).clamp(0.0, 1.0);
    let b = (y_lin + 1.8556 * cb).clamp(0.0, 1.0);

    [r * alpha, g * alpha, b * alpha, alpha]
}

// ============================================================================
// 后台零窗 `ffmpeg.exe` 守护解码流
// ============================================================================

/// 动态按环境变量与相对路径查找 `ffmpeg` 可执行文件（严禁硬编码私人路径，拒绝符号链接）。
pub fn discover_ffmpeg_binary() -> Option<PathBuf> {
    for env_key in ["AGENT_SOUL_FFMPEG_BIN", "FFMPEG_BIN"] {
        if let Ok(val) = env::var(env_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if verify_path_no_symlink(&p).is_ok_and(|m| m.is_file()) {
                    return Some(p);
                }
            }
        }
    }

    let bin_name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };

    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in [
                PathBuf::from(bin_name),
                PathBuf::from("bin").join(bin_name),
                PathBuf::from("tools").join("ffmpeg").join(bin_name),
            ] {
                let cand = dir.join(rel);
                if verify_path_no_symlink(&cand).is_ok_and(|m| m.is_file()) {
                    return Some(cand);
                }
            }
        }
    }

    if let Some(path_os) = env::var_os("PATH") {
        for dir in env::split_paths(&path_os) {
            let cand = dir.join(bin_name);
            if verify_path_no_symlink(&cand).is_ok_and(|m| m.is_file()) {
                return Some(cand);
            }
        }
    }
    None
}

struct FfmpegStreamGuard {
    ring: Arc<Yuv420TripleRing>,
    stop_flag: Arc<AtomicBool>,
    child_handle: Arc<Mutex<Option<Child>>>,
    worker: Option<JoinHandle<()>>,
}

impl FfmpegStreamGuard {
    fn spawn(
        ffmpeg_bin: &Path,
        video_path: &Path,
        packed_w: u32,
        packed_h: u32,
    ) -> Result<Self, String> {
        let meta = verify_path_no_symlink(video_path)?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(format!("无效的视频文件: {}", video_path.display()));
        }

        let mut cmd = Command::new(ffmpeg_bin);
        cmd.args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-stream_loop",
            "-1",
            "-re",
            "-i",
        ])
        .arg(video_path)
        .args([
            "-vf",
            &format!("scale={packed_w}:{packed_h}:flags=bicubic"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "yuv420p",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("启动后台 ffmpeg 守护流失败: {e}"))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "无法获取 ffmpeg 标准输出管道".to_string())?;

        let ring = Arc::new(Yuv420TripleRing::new(packed_w, packed_h));
        let ring_bg = Arc::clone(&ring);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop_flag);
        let child_arc = Arc::new(Mutex::new(Some(child)));

        let worker = thread::Builder::new()
            .name("soul-stage-avloop".to_string())
            .spawn(move || {
                while !stop_bg.load(Ordering::Acquire) {
                    let res = ring_bg.write_next_frame_with(|y, u, v| {
                        stdout
                            .read_exact(y)
                            .map_err(|e| format!("read Y plane EOF/err: {e}"))?;
                        stdout
                            .read_exact(u)
                            .map_err(|e| format!("read U plane EOF/err: {e}"))?;
                        stdout
                            .read_exact(v)
                            .map_err(|e| format!("read V plane EOF/err: {e}"))?;
                        Ok(())
                    });
                    if res.is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("创建 avloop 解码线程失败: {e}"))?;

        Ok(Self {
            ring,
            stop_flag,
            child_handle: child_arc,
            worker: Some(worker),
        })
    }

    /// 供离线单元测试注入可控无进程内存环，真实测试 First-Frame Barrier 与 250ms 交叉淡入。
    fn from_mock_ring(ring: Arc<Yuv420TripleRing>) -> Self {
        Self {
            ring,
            stop_flag: Arc::new(AtomicBool::new(false)),
            child_handle: Arc::new(Mutex::new(None)),
            worker: None,
        }
    }

    fn shutdown(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Ok(mut guard) = self.child_handle.lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for FfmpegStreamGuard {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ============================================================================
// OpenGL 3.3 单 Pass BT.709 + Guard Band + 底部羽化渲染器
// ============================================================================

const AVLOOP_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
layout (location = 1) in vec2 a_uv;
uniform mat4 u_mvp;
out vec2 v_uv;
out vec2 v_canvas_pos;
void main() {
    v_uv = a_uv;
    v_canvas_pos = a_pos;
    gl_Position = u_mvp * vec4(a_pos, 0.0, 1.0);
}
"#;

const AVLOOP_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
in vec2 v_canvas_pos;
uniform sampler2D u_tex_y;
uniform sampler2D u_tex_u;
uniform sampler2D u_tex_v;
uniform vec2 u_packed_size;
uniform float u_logical_width;
uniform float u_guard_band;
uniform int u_full_range;
uniform float u_opacity;
uniform vec3 u_ambient_multiply;
uniform vec3 u_ambient_screen;
uniform vec2 u_bottom_fade;
uniform vec2 u_canvas_size;
out vec4 frag_color;
void main() {
    float pw = max(u_packed_size.x, 2.0);
    float ph = max(u_packed_size.y, 2.0);
    float lw = clamp(u_logical_width, 1.0, pw * 0.5);
    float half_x = 0.5 / pw;
    float half_y = 0.5 / ph;

    float sample_y = clamp(v_uv.y, half_y, 1.0 - half_y);
    float u_rgb_x = clamp((v_uv.x * lw) / pw, half_x, (lw - 0.5) / pw);
    float alpha_origin = lw + max(u_guard_band, 0.0);
    float u_alpha_x = clamp(
        (alpha_origin + v_uv.x * lw) / pw,
        (alpha_origin + 0.5) / pw,
        min((alpha_origin + lw - 0.5) / pw, 1.0 - half_x)
    );

    float y_raw = texture(u_tex_y, vec2(u_rgb_x, sample_y)).r;
    float u_raw = texture(u_tex_u, vec2(u_rgb_x, sample_y)).r;
    float v_raw = texture(u_tex_v, vec2(u_rgb_x, sample_y)).r;
    float a_raw = texture(u_tex_y, vec2(u_alpha_x, sample_y)).r;

    float y_lin;
    float cb;
    float cr;
    float alpha;
    if (u_full_range != 0) {
        y_lin = y_raw;
        cb = u_raw - (128.0 / 255.0);
        cr = v_raw - (128.0 / 255.0);
        alpha = a_raw;
    } else {
        // 精确扣除 TV-Range 16/255 黑电平，彻底消除透明底矩形灰雾框
        y_lin = clamp((y_raw - (16.0 / 255.0)) * (255.0 / 219.0), 0.0, 1.0);
        cb = (u_raw - (128.0 / 255.0)) * (255.0 / 224.0);
        cr = (v_raw - (128.0 / 255.0)) * (255.0 / 224.0);
        alpha = clamp((a_raw - (16.0 / 255.0)) * (255.0 / 219.0), 0.0, 1.0);
    }

    // 抑制 H.264 暗部 1-LSB 量化波动底噪
    alpha *= smoothstep(0.006, 0.022, alpha);
    alpha *= u_opacity;

    if (u_bottom_fade.y > u_bottom_fade.x + 0.0001) {
        float y_norm = clamp(v_canvas_pos.y / max(u_canvas_size.y, 1.0), 0.0, 1.0);
        alpha *= (1.0 - smoothstep(u_bottom_fade.x, u_bottom_fade.y, y_norm));
    }

    if (alpha <= 0.0002) discard;

    // ITU-R BT.709 标准色彩矩阵
    vec3 rgb = clamp(vec3(
        y_lin + 1.5748 * cr,
        y_lin - 0.187324 * cb - 0.468124 * cr,
        y_lin + 1.8556 * cb
    ), 0.0, 1.0);

    rgb *= u_ambient_multiply;
    rgb = rgb + u_ambient_screen - rgb * u_ambient_screen;

    frag_color = vec4(rgb * alpha, alpha);
}
"#;

struct GlYuvSlot {
    tex_y: glow::Texture,
    tex_u: glow::Texture,
    tex_v: glow::Texture,
    dims_y: (u32, u32),
    dims_u: (u32, u32),
    dims_v: (u32, u32),
    uploaded_ring_ptr: usize,
    uploaded_seq: u64,
    vram_bytes: u64,
}

impl GlYuvSlot {
    unsafe fn new(
        gl: &glow::Context,
        cleanup: &mut GlInitCleanupGuard<'_>,
    ) -> Result<Self, String> {
        unsafe {
            let tex_y = gl
                .create_texture()
                .map_err(|e| format!("create Y R8 texture failed: {e}"))?;
            cleanup.textures.push(tex_y);
            let tex_u = gl
                .create_texture()
                .map_err(|e| format!("create U R8 texture failed: {e}"))?;
            cleanup.textures.push(tex_u);
            let tex_v = gl
                .create_texture()
                .map_err(|e| format!("create V R8 texture failed: {e}"))?;
            cleanup.textures.push(tex_v);
            Ok(Self {
                tex_y,
                tex_u,
                tex_v,
                dims_y: (0, 0),
                dims_u: (0, 0),
                dims_v: (0, 0),
                uploaded_ring_ptr: 0,
                uploaded_seq: 0,
                vram_bytes: 0,
            })
        }
    }

    unsafe fn sync_from_ring(
        &mut self,
        gl: &glow::Context,
        ring: &Arc<Yuv420TripleRing>,
    ) -> Result<bool, String> {
        let ring_ptr = Arc::as_ptr(ring) as usize;
        let cur_seq = ring.published_seq();
        if cur_seq == 0 {
            return Ok(false);
        }
        if self.uploaded_ring_ptr == ring_ptr && self.uploaded_seq == cur_seq {
            return Ok(true);
        }
        let upload_res = ring.read_latest_frame_with(|slot| unsafe {
            gl.active_texture(glow::TEXTURE0);
            let vy = upload_r8_plane_texture(
                gl,
                self.tex_y,
                slot.packed_w,
                slot.packed_h,
                &mut self.dims_y,
                &slot.y,
            )?;
            gl.active_texture(glow::TEXTURE1);
            let vu = upload_r8_plane_texture(
                gl,
                self.tex_u,
                slot.packed_w / 2,
                slot.packed_h / 2,
                &mut self.dims_u,
                &slot.u,
            )?;
            gl.active_texture(glow::TEXTURE2);
            let vv = upload_r8_plane_texture(
                gl,
                self.tex_v,
                slot.packed_w / 2,
                slot.packed_h / 2,
                &mut self.dims_v,
                &slot.v,
            )?;
            Ok::<(u64, u64), String>((slot.seq, vy + vu + vv))
        });

        match upload_res {
            Some(Ok((seq, bytes))) => {
                self.uploaded_ring_ptr = ring_ptr;
                self.uploaded_seq = seq;
                self.vram_bytes = bytes;
                Ok(true)
            }
            Some(Err(e)) => Err(e),
            None => Ok(false),
        }
    }

    unsafe fn destroy(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_texture(self.tex_y);
            gl.delete_texture(self.tex_u);
            gl.delete_texture(self.tex_v);
        }
    }
}

struct AvLoopUniforms {
    mvp: Option<glow::UniformLocation>,
    tex_y: Option<glow::UniformLocation>,
    tex_u: Option<glow::UniformLocation>,
    tex_v: Option<glow::UniformLocation>,
    packed_size: Option<glow::UniformLocation>,
    logical_width: Option<glow::UniformLocation>,
    guard_band: Option<glow::UniformLocation>,
    full_range: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
    ambient_multiply: Option<glow::UniformLocation>,
    ambient_screen: Option<glow::UniformLocation>,
    bottom_fade: Option<glow::UniformLocation>,
    canvas_size: Option<glow::UniformLocation>,
}

struct AlphaVideoGlRenderer {
    program: glow::Program,
    uniforms: AvLoopUniforms,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    slot_a: GlYuvSlot,
    slot_b: GlYuvSlot,
}

#[derive(Clone)]
struct VideoRenderJob {
    logical_w: u32,
    logical_h: u32,
    guard_band_px: u32,
    full_range: bool,
    primary_ring: Option<(Arc<Yuv420TripleRing>, f32)>,
    secondary_ring: Option<(Arc<Yuv420TripleRing>, f32)>,
    sway_offset_px: [f32; 2],
    ambient: StageAmbientTint,
    bottom_feather: BottomFeather,
}

impl AlphaVideoGlRenderer {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let _guard = StageGlStateGuard::capture(gl);
            let mut cleanup = GlInitCleanupGuard::new(gl);

            let program = compile_gl_program(gl, AVLOOP_VERT_SRC, AVLOOP_FRAG_SRC)?;
            cleanup.programs.push(program);

            let uniforms = AvLoopUniforms {
                mvp: gl.get_uniform_location(program, "u_mvp"),
                tex_y: gl.get_uniform_location(program, "u_tex_y"),
                tex_u: gl.get_uniform_location(program, "u_tex_u"),
                tex_v: gl.get_uniform_location(program, "u_tex_v"),
                packed_size: gl.get_uniform_location(program, "u_packed_size"),
                logical_width: gl.get_uniform_location(program, "u_logical_width"),
                guard_band: gl.get_uniform_location(program, "u_guard_band"),
                full_range: gl.get_uniform_location(program, "u_full_range"),
                opacity: gl.get_uniform_location(program, "u_opacity"),
                ambient_multiply: gl.get_uniform_location(program, "u_ambient_multiply"),
                ambient_screen: gl.get_uniform_location(program, "u_ambient_screen"),
                bottom_fade: gl.get_uniform_location(program, "u_bottom_fade"),
                canvas_size: gl.get_uniform_location(program, "u_canvas_size"),
            };

            let vao = gl
                .create_vertex_array()
                .map_err(|e| format!("create AlphaVideo VAO failed: {e}"))?;
            cleanup.vaos.push(vao);
            let vbo = gl
                .create_buffer()
                .map_err(|e| format!("create AlphaVideo VBO failed: {e}"))?;
            cleanup.buffers.push(vbo);
            let ebo = gl
                .create_buffer()
                .map_err(|e| format!("create AlphaVideo EBO failed: {e}"))?;
            cleanup.buffers.push(ebo);

            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
            let stride = 4 * std::mem::size_of::<f32>() as i32;
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            gl.enable_vertex_attrib_array(1);
            gl.vertex_attrib_pointer_f32(
                1,
                2,
                glow::FLOAT,
                false,
                stride,
                2 * std::mem::size_of::<f32>() as i32,
            );

            let indices: [u32; 6] = [0, 1, 2, 2, 1, 3];
            gl.buffer_data_u8_slice(
                glow::ELEMENT_ARRAY_BUFFER,
                u32_slice_as_bytes(&indices),
                glow::STATIC_DRAW,
            );

            let slot_a = GlYuvSlot::new(gl, &mut cleanup)?;
            let slot_b = GlYuvSlot::new(gl, &mut cleanup)?;

            cleanup.disarm();
            Ok(Self {
                program,
                uniforms,
                vao,
                vbo,
                ebo,
                slot_a,
                slot_b,
            })
        }
    }

    unsafe fn render_job(
        &mut self,
        gl: &glow::Context,
        job: &VideoRenderJob,
        vp: StageGlViewport,
        pan_px: [f32; 2],
        zoom: f32,
    ) -> Result<u64, String> {
        if !vp.is_valid() {
            return Ok(self.slot_a.vram_bytes + self.slot_b.vram_bytes);
        }
        unsafe {
            let guard = StageGlStateGuard::capture(gl);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, guard.target_draw_fbo());
            gl.viewport(vp.x, vp.y, vp.width, vp.height);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.enable(glow::BLEND);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );

            let cw = job.logical_w.max(1) as f32;
            let ch = job.logical_h.max(1) as f32;
            let eff_pan = [
                pan_px[0] + job.sway_offset_px[0],
                pan_px[1] + job.sway_offset_px[1],
            ];
            let mvp =
                build_stage_ortho_mvp(cw, ch, vp.width as f32, vp.height as f32, eff_pan, zoom);

            let quad_verts: [f32; 16] = [
                0.0, 0.0, 0.0, 0.0, // top-left
                0.0, ch, 0.0, 1.0, // bottom-left
                cw, 0.0, 1.0, 0.0, // top-right
                cw, ch, 1.0, 1.0, // bottom-right
            ];

            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(self.uniforms.mvp.as_ref(), false, &mvp);
            gl.uniform_1_i32(self.uniforms.tex_y.as_ref(), 0);
            gl.uniform_1_i32(self.uniforms.tex_u.as_ref(), 1);
            gl.uniform_1_i32(self.uniforms.tex_v.as_ref(), 2);
            gl.uniform_1_f32(self.uniforms.logical_width.as_ref(), cw);
            gl.uniform_1_f32(self.uniforms.guard_band.as_ref(), job.guard_band_px as f32);
            gl.uniform_1_i32(self.uniforms.full_range.as_ref(), i32::from(job.full_range));
            gl.uniform_3_f32_slice(
                self.uniforms.ambient_multiply.as_ref(),
                &job.ambient.multiply,
            );
            gl.uniform_3_f32_slice(self.uniforms.ambient_screen.as_ref(), &job.ambient.screen);
            if job.bottom_feather.is_enabled() {
                gl.uniform_2_f32(
                    self.uniforms.bottom_fade.as_ref(),
                    job.bottom_feather.start_y,
                    job.bottom_feather.end_y,
                );
            } else {
                gl.uniform_2_f32(self.uniforms.bottom_fade.as_ref(), 1.0, 1.0);
            }
            gl.uniform_2_f32(self.uniforms.canvas_size.as_ref(), cw, ch);

            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                f32_slice_as_bytes(&quad_verts),
                glow::STREAM_DRAW,
            );
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.ebo));

            if let Some((ring_a, weight_a)) = &job.primary_ring {
                if *weight_a > 0.002 && self.slot_a.sync_from_ring(gl, ring_a)? {
                    let (pw, ph) = ring_a.packed_dims();
                    Self::draw_bound_slot(
                        gl,
                        &self.uniforms,
                        &self.slot_a,
                        pw,
                        ph,
                        (*weight_a * job.ambient.opacity).clamp(0.0, 1.0),
                    );
                }
            }

            if let Some((ring_b, weight_b)) = &job.secondary_ring {
                if *weight_b > 0.002 && self.slot_b.sync_from_ring(gl, ring_b)? {
                    let (pw, ph) = ring_b.packed_dims();
                    Self::draw_bound_slot(
                        gl,
                        &self.uniforms,
                        &self.slot_b,
                        pw,
                        ph,
                        (*weight_b * job.ambient.opacity).clamp(0.0, 1.0),
                    );
                }
            }

            Ok(self.slot_a.vram_bytes + self.slot_b.vram_bytes)
        }
    }

    unsafe fn draw_bound_slot(
        gl: &glow::Context,
        uniforms: &AvLoopUniforms,
        slot: &GlYuvSlot,
        packed_w: u32,
        packed_h: u32,
        opacity: f32,
    ) {
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(slot.tex_y));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(slot.tex_u));
            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, Some(slot.tex_v));
            gl.uniform_2_f32(
                uniforms.packed_size.as_ref(),
                packed_w.max(2) as f32,
                packed_h.max(2) as f32,
            );
            gl.uniform_1_f32(uniforms.opacity.as_ref(), opacity);
            gl.draw_elements(glow::TRIANGLES, 6, glow::UNSIGNED_INT, 0);
        }
    }

    fn destroy(self, gl: &glow::Context) {
        unsafe {
            self.slot_a.destroy(gl);
            self.slot_b.destroy(gl);
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            gl.delete_buffer(self.ebo);
            gl.delete_program(self.program);
        }
    }
}

// ============================================================================
// 主透明循环视频演员 `AlphaVideoActor`
// ============================================================================

struct ActiveStreamSlot {
    clip_id: String,
    guard: FfmpegStreamGuard,
}

pub struct AlphaVideoActor {
    base_dir: PathBuf,
    manifest: AvLoopManifest,
    ffmpeg_bin: Option<PathBuf>,
    /// `0ms` 首帧垫底与无 `ffmpeg` 优雅回退用的呼吸微动立绘演员
    poster_actor: Option<MicroMotionActor>,

    primary_stream: Option<ActiveStreamSlot>,
    pending_stream: Option<ActiveStreamSlot>,
    crossfade_elapsed: Option<f32>,

    gaze_smooth: [f32; 2],
    auto_state_switching: bool,
    gl_renderer: Arc<Mutex<Option<AlphaVideoGlRenderer>>>,
    gl_error: Arc<Mutex<Option<String>>>,
    video_vram_bytes: Arc<AtomicU64>,
}

impl AlphaVideoActor {
    /// 从 `.avloop` 目录、`avloop.json`、`stage_loop.json`、`active_stage_loop.json` 或独立 `*.mp4` 路径加载透明视频舞台角色。
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let meta = verify_path_no_symlink(path)?;
        if meta.is_dir() {
            let fallback_id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("avloop");
            let manifest_path = if path.join("avloop.json").is_file() {
                path.join("avloop.json")
            } else if path.join("stage_loop.json").is_file() {
                path.join("stage_loop.json")
            } else if path.join("active_stage_loop.json").is_file() {
                return Self::from_path(&path.join("active_stage_loop.json"));
            } else {
                path.join("avloop.json")
            };
            let raw = read_file_no_symlink(&manifest_path, MAX_AVLOOP_MANIFEST_BYTES)?;
            let manifest = parse_avloop_manifest_compat(&raw, fallback_id)
                .map_err(|e| format!("解析 {} 失败: {e}", manifest_path.display()))?;
            return Self::from_manifest_in_dir(path, manifest);
        }

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if file_name == "active_stage_loop.json" {
            let raw = read_file_no_symlink(path, MAX_AVLOOP_MANIFEST_BYTES)?;
            let val: serde_json::Value = serde_json::from_slice(&raw)
                .map_err(|e| format!("解析 active_stage_loop.json 失败: {e}"))?;
            if let Some(bundle_dir) = val
                .get("bundleDir")
                .or_else(|| val.get("targetBundleDir"))
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let base = path.parent().unwrap_or_else(|| Path::new("."));
                let resolved = if Path::new(bundle_dir).is_absolute() {
                    std::path::PathBuf::from(bundle_dir)
                } else {
                    base.join(bundle_dir)
                };
                return Self::from_path(&resolved);
            }
        }
        if file_name == "avloop.json" || file_name == "stage_loop.json" {
            let dir = path.parent().unwrap_or_else(|| Path::new("."));
            let fallback_id = dir.file_stem().and_then(|s| s.to_str()).unwrap_or("avloop");
            let raw = read_file_no_symlink(path, MAX_AVLOOP_MANIFEST_BYTES)?;
            let manifest = parse_avloop_manifest_compat(&raw, fallback_id)
                .map_err(|e| format!("解析 {} 失败: {e}", path.display()))?;
            return Self::from_manifest_in_dir(dir, manifest);
        }

        // 单文件 *.mp4 便捷加载：自动寻找同级 <stem>.poster.png 或 poster.png
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("avloop")
            .trim_end_matches(".avloop")
            .to_string();
        let mp4_rel = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| "视频文件名无效".to_string())?
            .to_string();

        let poster_cand = [format!("{stem}.poster.png"), "poster.png".to_string()]
            .into_iter()
            .find(|cand| verify_path_no_symlink(&dir.join(cand)).is_ok_and(|m| m.is_file()));

        let mut clips = BTreeMap::new();
        clips.insert("idle".to_string(), mp4_rel);
        let manifest = AvLoopManifest {
            schema_version: 1,
            id: stem.clone(),
            name: stem,
            logical_width: 1080,
            logical_height: 1440,
            guard_band_px: DEFAULT_GUARD_BAND_PX,
            packed_width: 0,
            packed_height: 0,
            fps: 30.0,
            full_range: false,
            poster_image: poster_cand,
            default_clip: "idle".to_string(),
            clips,
        };
        Self::from_manifest_in_dir(dir, manifest)
    }

    /// 从目录与清单构建演员（若无 `ffmpeg` 自动启用 `poster.png` 呼吸微动回退，绝不失败崩溃）。
    pub fn from_manifest_in_dir(
        base_dir: &Path,
        mut manifest: AvLoopManifest,
    ) -> Result<Self, String> {
        let _ = verify_path_no_symlink(base_dir)?;
        let mut poster_actor = None;
        if let Some(poster_rel) = manifest.poster_image.clone() {
            if is_safe_relative_asset_name(&poster_rel) {
                let poster_path = base_dir.join(&poster_rel);
                if let Ok(bytes) = read_file_no_symlink(&poster_path, MAX_POSTER_IMAGE_BYTES) {
                    if let Ok(actor) =
                        MicroMotionActor::from_single_portrait_png(manifest.id.clone(), &bytes)
                    {
                        if manifest.logical_width == 0 || manifest.logical_height == 0 {
                            let [cw, ch] = actor.canvas_size();
                            manifest.logical_width = cw;
                            manifest.logical_height = ch;
                        }
                        poster_actor = Some(actor);
                    }
                }
            }
        }
        if manifest.logical_width == 0 {
            manifest.logical_width = 1080;
        }
        if manifest.logical_height == 0 {
            manifest.logical_height = 1440;
        }

        let ffmpeg_bin = discover_ffmpeg_binary();
        let (pw, ph) = manifest.resolved_packed_dims();
        let default_vram = estimate_yuv420p_vram_bytes(pw, ph);

        let mut actor = Self {
            base_dir: base_dir.to_path_buf(),
            manifest,
            ffmpeg_bin,
            poster_actor,
            primary_stream: None,
            pending_stream: None,
            crossfade_elapsed: None,
            gaze_smooth: [0.0, 0.0],
            auto_state_switching: true,
            gl_renderer: Arc::new(Mutex::new(None)),
            gl_error: Arc::new(Mutex::new(None)),
            video_vram_bytes: Arc::new(AtomicU64::new(0)),
        };

        let def_clip = actor.manifest.default_clip.clone();
        if actor.try_open_clip_into_pending(&def_clip) {
            actor
                .video_vram_bytes
                .store(default_vram, Ordering::Release);
        }
        Ok(actor)
    }

    /// 供单元测试构造带 `poster` 与可控内存解码环的 `AlphaVideoActor`（零外部进程依赖）。
    pub fn new_with_poster_for_test(
        manifest: AvLoopManifest,
        poster_png: Option<&[u8]>,
    ) -> Result<Self, String> {
        let poster_actor = match poster_png {
            Some(bytes) => Some(MicroMotionActor::from_single_portrait_png(
                manifest.id.clone(),
                bytes,
            )?),
            None => None,
        };
        Ok(Self {
            base_dir: PathBuf::from("."),
            manifest,
            ffmpeg_bin: None,
            poster_actor,
            primary_stream: None,
            pending_stream: None,
            crossfade_elapsed: None,
            gaze_smooth: [0.0, 0.0],
            auto_state_switching: false,
            gl_renderer: Arc::new(Mutex::new(None)),
            gl_error: Arc::new(Mutex::new(None)),
            video_vram_bytes: Arc::new(AtomicU64::new(0)),
        })
    }

    /// 向待切换槽注入一个可控的 `Yuv420TripleRing`（供离线测试验证 First-Frame Barrier 250ms 交叉淡入）。
    pub fn inject_mock_clip_ring(
        &mut self,
        clip_id: impl Into<String>,
        ring: Arc<Yuv420TripleRing>,
    ) {
        let cid = clip_id.into();
        let (pw, ph) = ring.packed_dims();
        self.pending_stream = Some(ActiveStreamSlot {
            clip_id: cid,
            guard: FfmpegStreamGuard::from_mock_ring(ring),
        });
        self.crossfade_elapsed = None;
        self.video_vram_bytes
            .store(estimate_yuv420p_vram_bytes(pw, ph), Ordering::Release);
    }

    /// 查询当前 First-Frame Barrier 与交叉淡入相位。
    pub fn playback_phase(&self) -> AlphaVideoPlaybackPhase {
        if let Some(elapsed) = self.crossfade_elapsed {
            let p = smoothstep01(elapsed / CROSSFADE_DURATION_SEC);
            return AlphaVideoPlaybackPhase::Crossfading { progress: p };
        }
        if self.pending_stream.is_some() {
            if self.primary_stream.is_some() {
                return AlphaVideoPlaybackPhase::WaitingTargetFirstFrame;
            }
            return AlphaVideoPlaybackPhase::WaitingInitialFirstFrame;
        }
        if self
            .primary_stream
            .as_ref()
            .is_some_and(|s| s.guard.ring.has_first_frame())
        {
            return AlphaVideoPlaybackPhase::StreamingActive;
        }
        AlphaVideoPlaybackPhase::FallbackPosterBreathing
    }

    /// 返回当前时刻 `(poster_opacity, primary_video_opacity, pending_video_opacity)` 三者精确权重。
    /// 不变量：只要存在垫底海报或已就绪视频流，总前景覆盖不透明度恒满足零黑闪连续性！
    pub fn layer_opacities(&self) -> (f32, f32, f32) {
        let primary_ready = self
            .primary_stream
            .as_ref()
            .is_some_and(|s| s.guard.ring.has_first_frame());
        let pending_ready = self
            .pending_stream
            .as_ref()
            .is_some_and(|s| s.guard.ring.has_first_frame());

        if let Some(elapsed) = self.crossfade_elapsed {
            if pending_ready {
                let w = smoothstep01(elapsed / CROSSFADE_DURATION_SEC);
                if primary_ready {
                    return (0.0, 1.0 - w, w);
                }
                let poster_w = if self.poster_actor.is_some() {
                    1.0 - w
                } else {
                    0.0
                };
                return (poster_w, 0.0, w);
            }
        }

        if primary_ready {
            (0.0, 1.0, 0.0)
        } else if self.poster_actor.is_some() {
            (1.0, 0.0, 0.0)
        } else {
            (0.0, 0.0, 0.0)
        }
    }

    pub fn active_clip_id(&self) -> Option<&str> {
        self.pending_stream
            .as_ref()
            .or(self.primary_stream.as_ref())
            .map(|s| s.clip_id.as_str())
    }

    pub fn set_auto_state_switching(&mut self, enabled: bool) {
        self.auto_state_switching = enabled;
    }

    fn try_open_clip_into_pending(&mut self, clip_id: &str) -> bool {
        if self
            .primary_stream
            .as_ref()
            .is_some_and(|s| s.clip_id == clip_id)
            && self.pending_stream.is_none()
        {
            return true;
        }
        if self
            .pending_stream
            .as_ref()
            .is_some_and(|s| s.clip_id == clip_id)
        {
            return true;
        }
        let Some(ffmpeg) = self.ffmpeg_bin.as_deref() else {
            return false;
        };
        let Some(rel_file) = self.manifest.clips.get(clip_id) else {
            return false;
        };
        if !is_safe_relative_asset_name(rel_file) {
            return false;
        }
        let full_path = self.base_dir.join(rel_file);
        let (pw, ph) = self.manifest.resolved_packed_dims();
        match FfmpegStreamGuard::spawn(ffmpeg, &full_path, pw, ph) {
            Ok(guard) => {
                self.pending_stream = Some(ActiveStreamSlot {
                    clip_id: clip_id.to_string(),
                    guard,
                });
                self.crossfade_elapsed = None;
                true
            }
            Err(_) => false,
        }
    }

    fn select_desired_clip_for_input(&self, input: &StageAffectiveInput) -> Option<&str> {
        if input.speaking || input.lip_energy > 0.12 {
            if self.manifest.clips.contains_key("talking") {
                return Some("talking");
            }
        }
        match input.affective_state {
            AffectiveState::Reasoning if self.manifest.clips.contains_key("thinking") => {
                return Some("thinking");
            }
            AffectiveState::Success | AffectiveState::Affection
                if self.manifest.clips.contains_key("happy") =>
            {
                return Some("happy");
            }
            _ => {}
        }
        match input.action {
            Live2DAction::Think if self.manifest.clips.contains_key("thinking") => {
                return Some("thinking");
            }
            Live2DAction::Happy | Live2DAction::Butterfly
                if self.manifest.clips.contains_key("happy") =>
            {
                return Some("happy");
            }
            Live2DAction::Sleepy if self.manifest.clips.contains_key("sleepy") => {
                return Some("sleepy");
            }
            _ => {}
        }
        if self
            .manifest
            .clips
            .contains_key(&self.manifest.default_clip)
        {
            Some(self.manifest.default_clip.as_str())
        } else {
            self.manifest.clips.keys().next().map(String::as_str)
        }
    }
}

impl StageActor for AlphaVideoActor {
    fn actor_id(&self) -> &str {
        &self.manifest.id
    }

    fn display_name(&self) -> &str {
        &self.manifest.name
    }

    fn kind(&self) -> ActorKind {
        ActorKind::AlphaVideo
    }

    fn capabilities(&self) -> ActorCapabilities {
        ActorCapabilities {
            kind: Some(ActorKind::AlphaVideo),
            supports_gaze_follow: true,
            supports_lip_sync: self.manifest.clips.contains_key("talking")
                || self.poster_actor.is_some(),
            supports_blink: true,
            supports_motions: self.manifest.clips.len() > 1 || self.poster_actor.is_some(),
            supports_hit_regions: self.poster_actor.is_some(),
            supports_transparent_companion: true,
            prefers_60fps_when_idle: self.primary_stream.is_some(),
        }
    }

    fn canvas_size(&self) -> [u32; 2] {
        [
            self.manifest.logical_width.max(1),
            self.manifest.logical_height.max(1),
        ]
    }

    fn estimated_vram_bytes(&self) -> u64 {
        let poster_vram = self
            .poster_actor
            .as_ref()
            .map(|p| p.estimated_vram_bytes())
            .unwrap_or(0);
        poster_vram.saturating_add(self.video_vram_bytes.load(Ordering::Acquire))
    }

    fn needs_continuous_60fps(&self) -> bool {
        self.primary_stream.is_some()
            || self.pending_stream.is_some()
            || self
                .poster_actor
                .as_ref()
                .is_some_and(|p| p.needs_continuous_60fps())
    }

    fn step(&mut self, input: &StageAffectiveInput) {
        let dt = if input.dt.is_finite() && input.dt > 0.0 {
            input.dt.clamp(0.001, 0.05)
        } else {
            1.0 / 60.0
        };

        let k = 1.0 - (-7.5 * dt).exp();
        self.gaze_smooth[0] += (input.gaze_xy[0].clamp(-1.0, 1.0) - self.gaze_smooth[0]) * k;
        self.gaze_smooth[1] += (input.gaze_xy[1].clamp(-1.0, 1.0) - self.gaze_smooth[1]) * k;

        if self.auto_state_switching
            && self.ffmpeg_bin.is_some()
            && self.crossfade_elapsed.is_none()
        {
            if let Some(desired) = self
                .select_desired_clip_for_input(input)
                .map(str::to_string)
            {
                let _ = self.try_open_clip_into_pending(&desired);
            }
        }

        // First-Frame Barrier 状态推进：只有当 pending_stream 真正解码出首帧后才启动 250ms 计时！
        let pending_has_first = self
            .pending_stream
            .as_ref()
            .is_some_and(|s| s.guard.ring.has_first_frame());

        if pending_has_first {
            // 若既无旧视频流也无海报垫底，直接瞬时切入
            let has_floor = self.poster_actor.is_some()
                || self
                    .primary_stream
                    .as_ref()
                    .is_some_and(|s| s.guard.ring.has_first_frame());
            if !has_floor {
                self.primary_stream = self.pending_stream.take();
                self.crossfade_elapsed = None;
            } else {
                let next_elapsed = self.crossfade_elapsed.unwrap_or(0.0) + dt;
                if next_elapsed >= CROSSFADE_DURATION_SEC {
                    // 250ms 交叉淡入完成：晋升新流并立即释放旧后台 ffmpeg 进程
                    self.primary_stream = self.pending_stream.take();
                    self.crossfade_elapsed = None;
                } else {
                    self.crossfade_elapsed = Some(next_elapsed);
                }
            }
        }

        let (poster_op, _, _) = self.layer_opacities();
        if poster_op > 0.001 {
            if let Some(poster) = self.poster_actor.as_mut() {
                poster.step(input);
            }
        }
    }

    fn paint_gl(
        &mut self,
        painter: &Painter,
        viewport: StageRenderViewport,
        input: &StageAffectiveInput,
    ) -> bool {
        let (poster_op, primary_op, pending_op) = self.layer_opacities();
        let mut painted_any = false;

        // 1. 若处于 0ms 首帧垫底、250ms 交叉淡入或无 ffmpeg 回退态，先绘制呼吸微动海报底图
        if poster_op > 0.002 {
            if let Some(poster) = self.poster_actor.as_mut() {
                let mut poster_input = input.clone();
                poster_input.ambient.opacity *= poster_op;
                if poster.paint_gl(painter, viewport, &poster_input) {
                    painted_any = true;
                }
            }
        }

        // 2. 绘制活跃/过渡中的双通道透明视频层
        if (primary_op > 0.002 || pending_op > 0.002)
            && !self.gl_error.lock().ok().is_some_and(|e| e.is_some())
        {
            let pad_x = (viewport.draw_rect.width() * 0.12).clamp(6.0, 72.0);
            let pad_y = (viewport.draw_rect.height() * 0.05).clamp(4.0, 32.0);
            let callback_rect = viewport
                .draw_rect
                .expand2(vec2(pad_x, pad_y))
                .intersect(viewport.clip_rect);
            if callback_rect.width() >= 4.0 && callback_rect.height() >= 4.0 {
                let cw = self.manifest.logical_width.max(1) as f32;
                let ch = self.manifest.logical_height.max(1) as f32;
                let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
                let target_scale =
                    (viewport.draw_rect.width() / cw).min(viewport.draw_rect.height() / ch);
                let pip_boost = if viewport.is_pip { 1.16 } else { 1.0 };
                let zoom = if fit_scale > 1e-5 {
                    ((target_scale / fit_scale) * pip_boost).clamp(0.05, 16.0)
                } else {
                    pip_boost
                };
                let offset = viewport.draw_rect.center() - callback_rect.center();
                let pip_shift_y = if viewport.is_pip {
                    viewport.draw_rect.height() * 0.10
                } else {
                    0.0
                };
                let pan_logical = [offset.x, offset.y + pip_shift_y];

                let primary_ring = if primary_op > 0.002 {
                    self.primary_stream
                        .as_ref()
                        .map(|s| (Arc::clone(&s.guard.ring), primary_op))
                } else {
                    None
                };
                let secondary_ring = if pending_op > 0.002 {
                    self.pending_stream
                        .as_ref()
                        .map(|s| (Arc::clone(&s.guard.ring), pending_op))
                } else {
                    None
                };

                let job = VideoRenderJob {
                    logical_w: self.manifest.logical_width.max(1),
                    logical_h: self.manifest.logical_height.max(1),
                    guard_band_px: self.manifest.guard_band_px,
                    full_range: self.manifest.full_range,
                    primary_ring,
                    secondary_ring,
                    sway_offset_px: [self.gaze_smooth[0] * 5.0, -self.gaze_smooth[1] * 3.0],
                    ambient: input.ambient,
                    bottom_feather: input.bottom_feather,
                };

                let renderer_arc = Arc::clone(&self.gl_renderer);
                let err_arc = Arc::clone(&self.gl_error);
                let vram_arc = Arc::clone(&self.video_vram_bytes);

                let callback = egui::PaintCallback {
                    rect: callback_rect,
                    callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                        move |info, gl_painter| {
                            let gl = gl_painter.gl();
                            let vp = info.viewport_in_pixels();
                            let gl_vp = StageGlViewport {
                                x: vp.left_px,
                                y: vp.from_bottom_px,
                                width: vp.width_px,
                                height: vp.height_px,
                            };
                            if !gl_vp.is_valid() {
                                return;
                            }
                            let Ok(mut guard) = renderer_arc.lock() else {
                                return;
                            };
                            if guard.is_none() {
                                match unsafe { AlphaVideoGlRenderer::new(gl) } {
                                    Ok(r) => *guard = Some(r),
                                    Err(err) => {
                                        if let Ok(mut slot) = err_arc.lock() {
                                            *slot = Some(err);
                                        }
                                        return;
                                    }
                                }
                            }
                            if let Some(renderer) = guard.as_mut() {
                                let pan_px = [
                                    pan_logical[0] * info.pixels_per_point,
                                    pan_logical[1] * info.pixels_per_point,
                                ];
                                match unsafe { renderer.render_job(gl, &job, gl_vp, pan_px, zoom) }
                                {
                                    Ok(vram) => vram_arc.store(vram, Ordering::Release),
                                    Err(err) => {
                                        if let Ok(mut slot) = err_arc.lock() {
                                            *slot = Some(err);
                                        }
                                    }
                                }
                            }
                        },
                    )),
                };
                painter.add(callback);
                painted_any = true;
            }
        }

        painted_any
    }

    fn trigger_motion(&mut self, motion_id: &str) -> bool {
        let trimmed = motion_id.trim();
        if trimmed.is_empty() {
            return false;
        }
        if self.manifest.clips.contains_key(trimmed) && self.try_open_clip_into_pending(trimmed) {
            return true;
        }
        if let Some(poster) = self.poster_actor.as_mut() {
            return poster.trigger_motion(trimmed);
        }
        false
    }

    fn hit_test_and_interact(&mut self, nx: f32, ny: f32) -> Option<StageHitOutcome> {
        if let Some(poster) = self.poster_actor.as_mut() {
            let outcome = poster.hit_test_and_interact(nx, ny)?;
            if let Some(mid) = &outcome.motion_id {
                let _ = self.try_open_clip_into_pending(mid);
            }
            return Some(outcome);
        }
        None
    }

    fn take_gl_cleanup(&mut self) -> Option<Box<dyn FnOnce(&glow::Context) + Send + 'static>> {
        self.primary_stream = None;
        self.pending_stream = None;
        let poster_cleanup = self.poster_actor.as_mut().and_then(|p| p.take_gl_cleanup());
        let video_renderer = self.gl_renderer.lock().ok().and_then(|mut g| g.take());
        if poster_cleanup.is_none() && video_renderer.is_none() {
            return None;
        }
        Some(Box::new(move |gl: &glow::Context| {
            if let Some(pc) = poster_cleanup {
                pc(gl);
            }
            if let Some(vr) = video_renderer {
                vr.destroy(gl);
            }
        }))
    }

    fn destroy_gl(&mut self, gl: &glow::Context) {
        self.primary_stream = None;
        self.pending_stream = None;
        if let Some(poster) = self.poster_actor.as_mut() {
            poster.destroy_gl(gl);
        }
        if let Ok(mut guard) = self.gl_renderer.lock() {
            if let Some(r) = guard.take() {
                r.destroy(gl);
            }
        }
    }
}

/// 双向兼容解析 `avloop.json` (`snake_case`) 与 Creative Studio v4.3 `stage_loop.json` (`camelCase`)。
pub fn parse_avloop_manifest_compat(
    raw: &[u8],
    fallback_id: &str,
) -> Result<AvLoopManifest, String> {
    if let Ok(m) = serde_json::from_slice::<AvLoopManifest>(raw) {
        return Ok(m);
    }
    let val: serde_json::Value = serde_json::from_slice(raw).map_err(|e| e.to_string())?;
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_id)
        .to_string();
    let id = val
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&name)
        .to_string();
    let u32_of = |a: &str, b: &str, def: u32| -> u32 {
        val.get(a)
            .or_else(|| val.get(b))
            .and_then(|v| v.as_u64())
            .map(|n| n as u32)
            .unwrap_or(def)
    };
    let logical_width = u32_of("logical_width", "logicalWidth", 0);
    let logical_height = u32_of("logical_height", "logicalHeight", 0);
    if logical_width == 0 || logical_height == 0 {
        return Err("清单缺少有效的 logical_width / logicalWidth".to_string());
    }
    let guard_band_px = u32_of("guard_band_px", "guardBandPx", DEFAULT_GUARD_BAND_PX);
    let packed_width = u32_of("packed_width", "packedWidth", 0);
    let packed_height = u32_of("packed_height", "packedHeight", 0);
    let fps = val
        .get("fps")
        .and_then(|v| v.as_f64())
        .map(|f| f as f32)
        .unwrap_or_else(default_fps);
    let full_range = val
        .get("full_range")
        .or_else(|| val.get("fullRange"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let poster_image = val
        .get("poster_image")
        .or_else(|| val.get("posterFile"))
        .or_else(|| val.get("posterImage"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let default_clip = val
        .get("default_clip")
        .or_else(|| val.get("defaultClip"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(default_clip_name);
    let mut clips = BTreeMap::new();
    if let Some(obj) = val.get("clips").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                clips.insert(k.clone(), s.to_string());
            }
        }
    }
    if clips.is_empty() {
        if let Some(vf) = val
            .get("video_file")
            .or_else(|| val.get("videoFile"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            clips.insert(default_clip.clone(), vf.to_string());
        }
    }
    Ok(AvLoopManifest {
        schema_version: default_schema_version(),
        id,
        name,
        logical_width,
        logical_height,
        guard_band_px,
        packed_width,
        packed_height,
        fps,
        full_range,
        poster_image,
        default_clip,
        clips,
    })
}

fn is_safe_relative_asset_name(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.contains(':') {
        return false;
    }
    let p = Path::new(trimmed);
    if p.is_absolute() {
        return false;
    }
    p.components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
}

#[inline]
fn smoothstep01(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn make_poster_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([44, 180, 210, 255]));
        let mut out = Vec::new();
        img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn test_bt709_tv_range_eliminates_gray_box_and_preserves_opaque_colors() {
        // 1. 标准 H.264 透明黑背景为 TV-Range Y=16 (甚至带 1 LSB 量化噪点 Y=17)：解码 Alpha 必须严格等于 0.0！
        for y_bg in [0u8, 15, 16, 17] {
            let pm = decode_bt709_packed_pixel_cpu(16, 128, 128, y_bg, false);
            assert_eq!(
                pm,
                [0.0, 0.0, 0.0, 0.0],
                "TV-range black alpha Y={y_bg} must produce exact zero alpha without gray haze"
            );
        }

        // 2. TV-Range 峰值白前景 (Y=235, Cb=128, Cr=128, Alpha_Y=235) -> 纯白不透明 [1.0, 1.0, 1.0, 1.0]
        let white = decode_bt709_packed_pixel_cpu(235, 128, 128, 235, false);
        for ch in white {
            assert!(
                (ch - 1.0).abs() < 1e-4,
                "expected pure opaque white, got {white:?}"
            );
        }

        // 3. 半透明发丝 (Alpha_Y = 126 -> ~0.502) 线性无损保留预乘过渡
        let half = decode_bt709_packed_pixel_cpu(235, 128, 128, 126, false);
        assert!(half[3] > 0.48 && half[3] < 0.53);
        assert!((half[0] - half[3]).abs() < 1e-4);
    }

    #[test]
    fn test_triple_ring_zero_reallocation_and_disjoint_slots() {
        let ring = Yuv420TripleRing::new(128, 64);
        assert!(!ring.has_first_frame());

        for seq in 1..=15u64 {
            let written = ring
                .write_next_frame_with(|y, u, v| {
                    y.fill((16 + (seq % 200)) as u8);
                    u.fill(128);
                    v.fill(128);
                    Ok(())
                })
                .unwrap();
            assert_eq!(written, seq);

            // 验证三槽下标集合恒为 {0, 1, 2} 互不重叠
            let st = ring.index_state.lock().unwrap();
            let mut indices = [st.write_idx, st.ready_idx, st.read_idx];
            indices.sort_unstable();
            assert_eq!(indices, [0, 1, 2]);
            drop(st);

            let read_val = ring
                .read_latest_frame_with(|slot| (slot.seq, slot.y[0]))
                .unwrap();
            assert_eq!(read_val, (seq, (16 + (seq % 200)) as u8));
        }
    }

    #[test]
    fn test_first_frame_barrier_and_250ms_zero_black_flash_crossfade() {
        let poster = make_poster_png(240, 360);
        let manifest = AvLoopManifest {
            schema_version: 1,
            id: "abyssal-avloop".to_string(),
            name: "深海鲸歌透明循环视频".to_string(),
            logical_width: 240,
            logical_height: 360,
            guard_band_px: 8,
            packed_width: 0,
            packed_height: 0,
            fps: 30.0,
            full_range: false,
            poster_image: Some("poster.png".to_string()),
            default_clip: "idle".to_string(),
            clips: BTreeMap::new(),
        };
        let (pw, ph) = manifest.resolved_packed_dims();
        assert_eq!(pw, 240 * 2 + 8);
        assert_eq!(ph, 360);

        let mut actor =
            AlphaVideoActor::new_with_poster_for_test(manifest, Some(&poster)).expect("init actor");
        assert_eq!(
            actor.playback_phase(),
            AlphaVideoPlaybackPhase::FallbackPosterBreathing
        );
        assert_eq!(actor.layer_opacities(), (1.0, 0.0, 0.0));

        // 1. 注入尚未产出首帧的 idle 环：严守 First-Frame Barrier，海报必须维持 1.0 不透明，绝对零黑闪！
        let ring_idle = Arc::new(Yuv420TripleRing::new(pw, ph));
        actor.inject_mock_clip_ring("idle", Arc::clone(&ring_idle));
        assert_eq!(
            actor.playback_phase(),
            AlphaVideoPlaybackPhase::WaitingInitialFirstFrame
        );
        let mut input = StageAffectiveInput {
            dt: 0.05,
            ..Default::default()
        };
        for f in 1..=5 {
            input.frame_id = f;
            actor.step(&input);
            assert_eq!(
                actor.layer_opacities(),
                (1.0, 0.0, 0.0),
                "before first video frame arrives, poster must stay at 1.0 opacity"
            );
        }

        // 2. idle 环写入第 1 帧 -> 跨越首帧屏障，进入 250ms 平滑交叉淡入，全程权重和恒为 1.0！
        ring_idle
            .write_next_frame_with(|y, _, _| {
                y.fill(200);
                Ok(())
            })
            .unwrap();

        // 按真实 40fps 帧步长 (5 x 25ms = 125ms) 推进至 250ms 淡入中点
        input.dt = 0.025;
        for step_idx in 0..5 {
            input.frame_id = 10 + step_idx;
            actor.step(&input);
        }
        match actor.playback_phase() {
            AlphaVideoPlaybackPhase::Crossfading { progress } => {
                assert!(
                    (progress - 0.5).abs() < 0.02,
                    "expected ~0.5 progress, got {progress}"
                );
            }
            other => panic!("expected Crossfading, got {other:?}"),
        }
        let (p_op, a_op, b_op) = actor.layer_opacities();
        assert!((p_op + a_op + b_op - 1.0).abs() < 1e-5);
        assert!(p_op > 0.4 && b_op > 0.4);

        // 再推进 5 x 25ms 完成全部 250ms 交叉淡入 -> idle 晋升为主流
        for step_idx in 0..6 {
            input.frame_id = 15 + step_idx;
            actor.step(&input);
        }
        assert_eq!(
            actor.playback_phase(),
            AlphaVideoPlaybackPhase::StreamingActive
        );
        assert_eq!(actor.layer_opacities(), (0.0, 1.0, 0.0));
        assert_eq!(actor.active_clip_id(), Some("idle"));

        // 3. 从 idle 热切到 talking：在 talking 首帧到达前，idle 必须保持 1.0 不透明零中断
        let ring_talk = Arc::new(Yuv420TripleRing::new(pw, ph));
        actor.inject_mock_clip_ring("talking", Arc::clone(&ring_talk));
        input.frame_id = 30;
        input.dt = 0.025;
        actor.step(&input);
        assert_eq!(
            actor.playback_phase(),
            AlphaVideoPlaybackPhase::WaitingTargetFirstFrame
        );
        assert_eq!(actor.layer_opacities(), (0.0, 1.0, 0.0));

        ring_talk
            .write_next_frame_with(|y, _, _| {
                y.fill(220);
                Ok(())
            })
            .unwrap();
        for step_idx in 0..11 {
            input.frame_id = 40 + step_idx;
            input.dt = 0.025;
            actor.step(&input);
            let (_, w_old, w_new) = actor.layer_opacities();
            assert!((w_old + w_new - 1.0).abs() < 1e-5);
        }
        assert_eq!(
            actor.playback_phase(),
            AlphaVideoPlaybackPhase::StreamingActive
        );
        assert_eq!(actor.active_clip_id(), Some("talking"));
    }

    #[test]
    fn test_studio_v43_stage_loop_json_camel_case_roundtrip_compat() {
        let studio_json = r#"{
            "schema": "agentsoul.avloop.v1",
            "name": "深海鲸歌循环舞台",
            "createdAt": "2026-12-07T06:00:00Z",
            "videoFile": "loop.mp4",
            "posterFile": "poster.png",
            "logicalWidth": 768,
            "logicalHeight": 1024,
            "guardBandPx": 8,
            "packedWidth": 1544,
            "packedHeight": 1024,
            "fps": 30,
            "frameCount": 120,
            "durationMs": 4000,
            "loopPlayback": true,
            "firstLastFrameLocked": true,
            "encoder": "libx264"
        }"#
        .as_bytes();
        let m = parse_avloop_manifest_compat(studio_json, "abyssal")
            .expect("parse studio stage_loop.json");
        assert_eq!(m.logical_width, 768);
        assert_eq!(m.logical_height, 1024);
        assert_eq!(m.poster_image.as_deref(), Some("poster.png"));
        assert_eq!(m.clips.get("idle").map(String::as_str), Some("loop.mp4"));
    }
}
