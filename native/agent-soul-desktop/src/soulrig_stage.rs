//! AgentSoul v4 Native Phase 3 原生实时 SoulRig 活体舞台控制器。
//!
//! 职责：
//! - 相对/配置化自动发现本地 `*.soulrig` 活体模型（`src/web/avatars/soulrig/` 与 `<data_dir>/avatars/soulrig/`），
//!   优先默认装载 `yanqing-live.soulrig` 或任意有效 `.soulrig` 模型；
//! - 后台线程免阻塞拉取本机 Creative Studio Core（默认 `http://127.0.0.1:47321/api/v1/agent/rigs` 与
//!   `/api/v1/agent/rigs/{id}/export/soulrig`，严格回环校验、不传 `Origin` 头）并原子写盘热重载；
//! - 基于 `eframe::egui_glow::CallbackFn` + `SoulRigGlRenderer` 的 60fps OpenGL 实时渲染，
//!   同时适配主舞台与 380x540 伴随态，退出时经 `destroy_gl` 完整释放 GPU 资源，无 GL/无模型时零 panic 回退；
//! - 全维度生命联动：鼠标追视、7 态 `Live2DAction` 平滑表情（先按模型参数区间限幅防永不收敛）、
//!   摸头/晶蝶发饰/轻点热点物理脉冲、SSE 实时口型通道 A + 本机 `:8899` TTS 真声 WAV 播放与 PCM RMS 口型通道 B。

use std::collections::HashMap;
use std::env;
use std::f32::consts::PI;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use egui::{pos2, vec2, Painter, Rect, Vec2};
use http::{Method, Request, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use studio_rig::behavior::BehaviorEngine;
use studio_rig::container_v5::{
    load_any_soulrig, load_publishable_soulrig, LoadedSoulRig, SOULRIG5_MAGIC,
};
use studio_rig::dynamics::GestureCrossfader;
use studio_rig::eval::{EvaluatedFrame, RigRuntime};
use studio_rig::gl_renderer::{
    DebugOverlayOptions, GlViewport, Material25DConfig, Render25DState, SoulRigGlRenderer,
};
use studio_rig::ir::{
    AmbientLightConfig, SoulRigDocument, PARAM_ANGLE_X, PARAM_ANGLE_Y, PARAM_ANGLE_Z,
    PARAM_ARM_L_WRIST, PARAM_ARM_R_WRIST, PARAM_BODY_ANGLE_X, PARAM_BODY_ANGLE_Y,
    PARAM_BODY_ANGLE_Z, PARAM_BODY_SCALE, PARAM_BROW_L_Y, PARAM_BROW_R_Y, PARAM_CHEEK_BLUSH,
    PARAM_EYE_BALL_X, PARAM_EYE_BALL_Y, PARAM_EYE_L_OPEN, PARAM_EYE_L_SMILE, PARAM_EYE_R_OPEN,
    PARAM_EYE_R_SMILE, PARAM_HAND_L_GESTURE, PARAM_HAND_R_GESTURE, PARAM_MOUTH_FORM,
    PARAM_MOUTH_OPEN_Y,
};
use studio_rig::motion::{
    find_builtin_motion, ChannelMask, MotionBlendMode, MotionLayerSlot, MotionPlayer,
};
use studio_rig::physics::PhysicsSolver;
use studio_rig::raster::CpuRasterizer;
use tokio::net::TcpStream;
use url::Url;

use crate::affective::AffectiveModulation;
use crate::config::resolve_code_dir;
use crate::live2d::{HotspotZone, Live2DAction, Live2DState};
use crate::theme::{active_palette, ThemePalette};

pub const DEFAULT_STUDIO_ORIGIN: &str = "http://127.0.0.1:47321";
pub const DEFAULT_TTS_ORIGIN: &str = "http://127.0.0.1:8899";
pub const PREFERRED_SOULRIG_FILENAME: &str = "yanqing-live.soulrig";

const STUDIO_ORIGIN_ENV: &str = "AGENT_SOUL_STUDIO_ORIGIN";
const TTS_ORIGIN_ENV: &str = "AGENT_SOUL_TTS_ORIGIN";
const TTS_PORT_ENV: &str = "AGENT_SOUL_TTS_PORT";

const MAX_JSON_LIST_BYTES: usize = 4 * 1024 * 1024;

/// 桌面舞台与透明桌宠统一采用的 SoulRig v6 3D 游戏级 2.5D NPR 光照配置
/// （SDF 脸部阴影 + 暖桃 SSS + 动态刘海/下巴投射阴影 + SS Rim + 发丝天使环 + 虹膜视差 + Stencil 透发眼眉）。
fn desktop_material_25d_config() -> Material25DConfig {
    Material25DConfig {
        enabled: true,
        light_azimuth_deg: -28.0,
        light_elevation_deg: 34.0,
        toon_strength: 0.26,
        toon_softness: 0.22,
        rim_strength: 0.52,
        rim_temp_kelvin: 7200.0,
        rim_radius_px: 2.0,
        hair_angel_ring_strength: 0.40,
        iris_parallax_strength: 0.48,
        iris_cornea_gloss: 0.46,
        face_sdf_strength: 0.48,
        face_sdf_softness: 0.10,
        cast_shadow_strength: 0.36,
        cast_shadow_offset_px: [4.5, 8.0],
        hair_eye_stencil_alpha: 0.80,
        ..Material25DConfig::default()
    }
}
const MAX_SOULRIG_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
const MAX_TTS_WAV_BYTES: usize = 32 * 1024 * 1024;
const MAX_WAV_FRAMES: usize = 48_000 * 300;
const DEFAULT_VOICE_TEST_LINE: &str = "月曜星辉已就位，实时骨骼与语音口型同步运行正常。";

static ATOMIC_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// 供零豆腐块与文本规范审计的 SoulRig 舞台静态文案清单。
pub const SOULRIG_STAGE_UI_LABELS: &[&str] = &[
    "SoulRig 60fps 骨骼活体",
    "60fps 活体",
    "切片立绘",
    "从工坊同步活体",
    "同步中…",
    "试声对口型",
    "停止试声",
    "合成中…",
    "骨骼活体已就绪",
    "当前",
    "切换",
    "3D 编舞动作",
    "停止动作",
    "灵动待机",
    "元气挥手",
    "托腮思索",
    "开心欢呼",
    "俏皮眨眼",
    "害羞脸红",
    "惊讶后仰",
    "优雅欠身",
    "月蝶旋身",
    "困倦哈欠",
    "双手比心",
    "指点解说",
    "自然舒展",
    "手势",
    "自然",
    "握拳",
    "指点",
    "头顶轻抚",
    "双颊轻戳",
    "月蝶发饰",
    "双肩轻拍",
];

// ============================================================================
// 全 13 套 SoulRig v4 3D 动作编舞规范 + 6 套互斥手势规范（与 studio-rig v4 100% 对齐）
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct BuiltinMotionSpec {
    pub id: &'static str,
    pub short_zh: &'static str,
    pub full_zh: &'static str,
    pub accent_rgb: [u8; 3],
}

pub const BUILTIN_MOTION_SPECS: [BuiltinMotionSpec; 13] = [
    BuiltinMotionSpec {
        id: "free_idle",
        short_zh: "待机",
        full_zh: "灵动待机",
        accent_rgb: [0x76, 0xA9, 0xFA],
    },
    BuiltinMotionSpec {
        id: "wave_hello",
        short_zh: "挥手",
        full_zh: "元气挥手",
        accent_rgb: [0x3D, 0xD9, 0xB3],
    },
    BuiltinMotionSpec {
        id: "think_chin",
        short_zh: "托腮",
        full_zh: "托腮思索",
        accent_rgb: [0xA7, 0x8B, 0xFA],
    },
    BuiltinMotionSpec {
        id: "happy_cheer",
        short_zh: "欢呼",
        full_zh: "开心欢呼",
        accent_rgb: [0x38, 0xBD, 0xF8],
    },
    BuiltinMotionSpec {
        id: "wink_playful",
        short_zh: "眨眼",
        full_zh: "俏皮眨眼",
        accent_rgb: [0xF4, 0xA8, 0xC4],
    },
    BuiltinMotionSpec {
        id: "shy_fidget",
        short_zh: "害羞",
        full_zh: "害羞脸红",
        accent_rgb: [0xFB, 0x71, 0x85],
    },
    BuiltinMotionSpec {
        id: "surprised_recoil",
        short_zh: "惊讶",
        full_zh: "惊讶后仰",
        accent_rgb: [0xF5, 0xB8, 0x41],
    },
    BuiltinMotionSpec {
        id: "bow_greet",
        short_zh: "欠身",
        full_zh: "优雅欠身",
        accent_rgb: [0x2D, 0xD4, 0xBF],
    },
    BuiltinMotionSpec {
        id: "butterfly_twirl",
        short_zh: "旋身",
        full_zh: "月蝶旋身",
        accent_rgb: [0xC4, 0xB5, 0xFD],
    },
    BuiltinMotionSpec {
        id: "sleepy_yawn",
        short_zh: "哈欠",
        full_zh: "困倦哈欠",
        accent_rgb: [0x81, 0x8C, 0xF8],
    },
    BuiltinMotionSpec {
        id: "heart_hands",
        short_zh: "比心",
        full_zh: "双手比心",
        accent_rgb: [0xF4, 0x72, 0xB6],
    },
    BuiltinMotionSpec {
        id: "point_explain",
        short_zh: "指点",
        full_zh: "指点解说",
        accent_rgb: [0x60, 0xA5, 0xFA],
    },
    BuiltinMotionSpec {
        id: "gentle_stretch",
        short_zh: "舒展",
        full_zh: "自然舒展",
        accent_rgb: [0x34, 0xD3, 0x99],
    },
];

/// SoulRig v4 6 套互斥手势槽定义（驱动 `ParamHandLGesture` / `ParamHandRGesture` + 80ms 挤压拉伸过渡）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HandGestureSpec {
    pub slot: u8,
    pub label_zh: &'static str,
    pub desc_zh: &'static str,
}

pub const HAND_GESTURE_SPECS: [HandGestureSpec; 6] = [
    HandGestureSpec {
        slot: 0,
        label_zh: "自然",
        desc_zh: "自然放松默认手势",
    },
    HandGestureSpec {
        slot: 1,
        label_zh: "挥手",
        desc_zh: "舒张挥手问好手势",
    },
    HandGestureSpec {
        slot: 2,
        label_zh: "比心",
        desc_zh: "温暖比心手势",
    },
    HandGestureSpec {
        slot: 3,
        label_zh: "握拳",
        desc_zh: "元气握拳加油手势",
    },
    HandGestureSpec {
        slot: 4,
        label_zh: "指点",
        desc_zh: "单指点拨解说手势",
    },
    HandGestureSpec {
        slot: 5,
        label_zh: "托腮",
        desc_zh: "指尖轻托思索手势",
    },
];

/// 将当前四界 `ThemePalette` 的实时环境光权重构造为 SoulRig v4 OpenGL `AmbientLightConfig`。
///
/// - `bottom_fade == true`（主舞台 / 右翼宽舞台）：启用温和底部羽化 `[0.84, 0.99]`，衣摆丝滑融入背景；
/// - `bottom_fade == false`（透明悬浮桌宠）：保持完整轮廓不裁底 `[1.0, 1.0]`。
pub fn ambient_light_for_palette(tp: &ThemePalette, bottom_fade: bool) -> AmbientLightConfig {
    let ac = tp.accent_primary;
    let rim_alpha = 0.0;
    let (bottom_fade_start, bottom_fade_end) = if bottom_fade {
        (0.84, 0.99)
    } else {
        (1.0, 1.0)
    };
    AmbientLightConfig {
        multiply: tp.ambient_mult,
        screen: tp.ambient_screen,
        bottom_fade_start,
        bottom_fade_end,
        rim_color: [
            ac.r() as f32 / 255.0,
            ac.g() as f32 / 255.0,
            ac.b() as f32 / 255.0,
            rim_alpha,
        ],
    }
}

/// 悬浮桌宠与画中画高频快捷 5 动作（挥手 / 比心 / 眨眼 / 旋身 / 托腮）
pub const QUICK_COMPANION_MOTION_IDS: [&str; 5] = [
    "wave_hello",
    "heart_hands",
    "wink_playful",
    "butterfly_twirl",
    "think_chin",
];

pub fn find_motion_spec(id: &str) -> Option<&'static BuiltinMotionSpec> {
    BUILTIN_MOTION_SPECS.iter().find(|m| m.id == id)
}

// ============================================================================
// SurfCore #6 (Native 侧)：数据驱动皮肤与触控交互清单 (SkinInteractionManifest)
// ============================================================================

const MAX_SKIN_MANIFEST_BYTES: u64 = 512 * 1024;

fn default_skin_manifest_version() -> u32 {
    1
}

/// 单个归一化触控交互热点定义（`rect = [x0, y0, x1, y1]`，均在 `0.0..=1.0`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkinHitRegion {
    pub id: String,
    pub label: String,
    pub rect: [f32; 4],
    pub motion_id: String,
    #[serde(default)]
    pub whispers: Vec<String>,
    #[serde(default)]
    pub affinity_delta: i32,
}

impl SkinHitRegion {
    pub fn contains_normalized(&self, nx: f32, ny: f32) -> bool {
        if !nx.is_finite() || !ny.is_finite() {
            return false;
        }
        let [rx0, ry0, rx1, ry1] = self.rect;
        if !rx0.is_finite() || !ry0.is_finite() || !rx1.is_finite() || !ry1.is_finite() {
            return false;
        }
        let x0 = rx0.min(rx1);
        let x1 = rx0.max(rx1);
        let y0 = ry0.min(ry1);
        let y1 = ry0.max(ry1);
        nx >= x0 && nx <= x1 && ny >= y0 && ny <= y1
    }
}

/// 数据驱动皮肤交互清单：自动探测同目录 `<model_stem>.manifest.json`，缺失或非法时回退内置 4 区清单。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkinInteractionManifest {
    #[serde(default = "default_skin_manifest_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub default_motion: Option<String>,
    #[serde(default)]
    pub regions: Vec<SkinHitRegion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinInteractionOutcome {
    pub region_id: String,
    pub label: String,
    pub motion_id: String,
    pub whisper: String,
    pub affinity_delta: i32,
    pub total_affinity: i32,
}

impl Default for SkinInteractionManifest {
    fn default() -> Self {
        Self::builtin_default()
    }
}

impl SkinInteractionManifest {
    /// 内置 4 区域高定交互清单：月蝶发饰 / 头顶轻抚 / 双颊轻戳 / 双肩轻拍。
    pub fn builtin_default() -> Self {
        Self {
            schema_version: 1,
            default_motion: Some("free_idle".to_string()),
            regions: vec![
                SkinHitRegion {
                    id: "hairpin_butterfly".to_string(),
                    label: "月蝶发饰".to_string(),
                    rect: [0.56, 0.06, 0.78, 0.24],
                    motion_id: "butterfly_twirl".to_string(),
                    whispers: vec![
                        "月蝶发饰共鸣中，蓝紫星辉旋舞起翼！".to_string(),
                        "晶蝶感受到你的触碰，轻振双翼回应你。".to_string(),
                    ],
                    affinity_delta: 3,
                },
                SkinHitRegion {
                    id: "head_pat".to_string(),
                    label: "头顶轻抚".to_string(),
                    rect: [0.26, 0.03, 0.68, 0.21],
                    motion_id: "shy_fidget".to_string(),
                    whispers: vec![
                        "唔……轻轻摸头会有点害羞的呢。".to_string(),
                        "头顶信号满格，星辉暖暖的！".to_string(),
                        "收到你的鼓励，今天也稳稳向前吧。".to_string(),
                    ],
                    affinity_delta: 2,
                },
                SkinHitRegion {
                    id: "cheek_poke".to_string(),
                    label: "双颊轻戳".to_string(),
                    rect: [0.32, 0.21, 0.68, 0.34],
                    motion_id: "wink_playful".to_string(),
                    whispers: vec![
                        "哎呀，别戳脸颊啦，会被看穿小心思的！".to_string(),
                        "俏皮眨眼回敬你一下！".to_string(),
                    ],
                    affinity_delta: 2,
                },
                SkinHitRegion {
                    id: "shoulder_tap".to_string(),
                    label: "双肩轻拍".to_string(),
                    rect: [0.20, 0.35, 0.80, 0.66],
                    motion_id: "wave_hello".to_string(),
                    whispers: vec![
                        "在呢在呢！随时听候你的调度。".to_string(),
                        "轻拍双肩收到，元气满满向你挥手！".to_string(),
                        "优雅欠身致意，有什么新想法吗？".to_string(),
                    ],
                    affinity_delta: 1,
                },
            ],
        }
    }

    /// 计算与指定 `.soulrig` 模型同目录对应的 `<model_stem>.manifest.json` 路径。
    pub fn sidecar_path_for_model(model_path: &Path) -> Option<PathBuf> {
        let stem = model_path.file_stem()?.to_str()?;
        let parent = model_path.parent().unwrap_or_else(|| Path::new("."));
        Some(parent.join(format!("{stem}.manifest.json")))
    }

    /// 尝试加载 `<model_stem>.manifest.json`（严格拒绝符号链接与超大文件），失败时优雅回退内置 4 区清单。
    pub fn load_for_model(model_path: &Path) -> Self {
        let Some(sidecar) = Self::sidecar_path_for_model(model_path) else {
            return Self::builtin_default();
        };
        let Ok(meta) = fs::symlink_metadata(&sidecar) else {
            return Self::builtin_default();
        };
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || meta.len() == 0
            || meta.len() > MAX_SKIN_MANIFEST_BYTES
        {
            return Self::builtin_default();
        }
        let Ok(raw) = fs::read_to_string(&sidecar) else {
            return Self::builtin_default();
        };
        // 二次体积门禁：封死 stat 与 read 之间的 TOCTOU 窗口
        if raw.is_empty() || (raw.len() as u64) > MAX_SKIN_MANIFEST_BYTES {
            return Self::builtin_default();
        }
        match serde_json::from_str::<SkinInteractionManifest>(&raw) {
            Ok(parsed) if !parsed.regions.is_empty() => parsed,
            _ => Self::builtin_default(),
        }
    }

    /// 归一化坐标 `(nx, ny)` 命中测试，返回首个匹配的交互区域。
    pub fn hit_test(&self, nx: f32, ny: f32) -> Option<&SkinHitRegion> {
        self.regions.iter().find(|r| r.contains_normalized(nx, ny))
    }
}

// ============================================================================
// 悬浮桌宠独立 OpenGL 渲染槽（隔离次级 Viewport GL 上下文，透明零黑框）
// ============================================================================

#[derive(Clone, Default)]
pub struct FloatingRigGlSlot {
    renderer: Arc<Mutex<Option<SoulRigGlRenderer>>>,
    pending_destroy: Arc<Mutex<Vec<SoulRigGlRenderer>>>,
    gl_error: Arc<Mutex<Option<String>>>,
}

impl FloatingRigGlSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn has_error(&self) -> bool {
        self.gl_error.lock().ok().is_some_and(|e| e.is_some())
    }

    pub fn has_pending_destroy(&self) -> bool {
        self.pending_destroy
            .lock()
            .ok()
            .is_some_and(|q| !q.is_empty())
    }

    /// 在透明悬浮桌宠视口中直接提交 Premultiplied-Alpha 实时 OpenGL 绘制回调（带四界环境光、完整不裁底、零不透明黑底）。
    #[allow(clippy::too_many_arguments)]
    pub fn paint_transparent(
        &self,
        painter: &Painter,
        viewport_rect: Rect,
        draw_rect: Rect,
        doc_arc: Arc<SoulRigDocument>,
        eval_arc: Arc<EvaluatedFrame>,
        float_y: f32,
        ambient: AmbientLightConfig,
    ) -> bool {
        if self.has_error() {
            return false;
        }
        let pad_x = (draw_rect.width() * 0.22).clamp(12.0, 72.0);
        let pad_y = (draw_rect.height() * 0.08).clamp(8.0, 36.0);
        let callback_rect = draw_rect
            .expand2(vec2(pad_x, pad_y))
            .intersect(viewport_rect);
        if callback_rect.width() < 4.0 || callback_rect.height() < 4.0 {
            return false;
        }

        let cw = doc_arc.canvas.width.max(1) as f32;
        let ch = doc_arc.canvas.height.max(1) as f32;
        let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
        let target_scale = (draw_rect.width() / cw).min(draw_rect.height() / ch);
        let zoom = if fit_scale > 1e-5 {
            (target_scale / fit_scale).clamp(0.1, 16.0)
        } else {
            1.0
        };
        let offset = draw_rect.center() - callback_rect.center();
        let pan_logical = [offset.x, offset.y + float_y];

        let renderer_arc = Arc::clone(&self.renderer);
        let pending_arc = Arc::clone(&self.pending_destroy);
        let err_arc = Arc::clone(&self.gl_error);

        let callback = egui::PaintCallback {
            rect: callback_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    // 优先在共享 GL 上下文中回收任何已排队的旧渲染器资源，杜绝显存泄漏
                    if let Ok(mut pending) = pending_arc.lock() {
                        for r in pending.drain(..) {
                            r.destroy(gl);
                        }
                    }
                    let vp = info.viewport_in_pixels();
                    if vp.width_px <= 0 || vp.height_px <= 0 {
                        return;
                    }
                    let Ok(mut guard) = renderer_arc.lock() else {
                        return;
                    };
                    if guard.is_none() {
                        match SoulRigGlRenderer::new(gl) {
                            Ok(r) => *guard = Some(r),
                            Err(err) => {
                                if let Ok(mut e) = err_arc.lock() {
                                    *e = Some(format!("悬浮桌宠 GL 初始化失败: {err}"));
                                }
                                return;
                            }
                        }
                    }
                    if let Some(renderer) = guard.as_mut() {
                        let gl_vp = GlViewport {
                            x: vp.left_px,
                            y: vp.from_bottom_px,
                            width: vp.width_px,
                            height: vp.height_px,
                        };
                        let pan_px = [
                            pan_logical[0] * info.pixels_per_point,
                            pan_logical[1] * info.pixels_per_point,
                        ];
                        let state_25d = Render25DState {
                            config: desktop_material_25d_config(),
                            ..Render25DState::default()
                        };
                        if let Err(err) = renderer.render_with_25d(
                            gl,
                            &doc_arc,
                            &eval_arc,
                            gl_vp,
                            pan_px,
                            zoom,
                            DebugOverlayOptions::default(),
                            ambient,
                            &state_25d,
                        ) {
                            if let Ok(mut e) = err_arc.lock() {
                                *e = Some(format!("悬浮桌宠 GL 渲染异常: {err}"));
                            }
                        }
                    }
                },
            )),
        };

        painter.add(callback);
        true
    }

    /// 安排异步安全销毁：将当前活跃 `SoulRigGlRenderer` 移入 `pending_destroy`，
    /// 绝不未经 `destroy(gl)` 直接 drop，等待主视口下一帧 GL 回调或 `destroy_gl` 释放显存。
    pub fn schedule_release(&self) {
        if let Ok(mut guard) = self.renderer.lock() {
            if let Some(r) = guard.take() {
                if let Ok(mut pending) = self.pending_destroy.lock() {
                    pending.push(r);
                }
            }
        }
        if let Ok(mut err) = self.gl_error.lock() {
            *err = None;
        }
    }

    /// 在主视口提交轻量清理回调，在共享 OpenGL 上下文中调用 `renderer.destroy(gl)` 释放已关闭悬浮桌宠的 GPU 资源。
    pub fn paint_drain_pending_destroy(&self, painter: &Painter, anchor: Rect) {
        if !self.has_pending_destroy() {
            return;
        }
        let pending_arc = Arc::clone(&self.pending_destroy);
        let cleanup_rect = Rect::from_min_size(anchor.min, vec2(1.0, 1.0));
        let callback = egui::PaintCallback {
            rect: cleanup_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |_info, gl_painter| {
                    let gl = gl_painter.gl();
                    if let Ok(mut pending) = pending_arc.lock() {
                        for r in pending.drain(..) {
                            r.destroy(gl);
                        }
                    }
                },
            )),
        };
        painter.add(callback);
    }

    /// 退出应用时在 `on_exit` 的 GL 上下文中彻底销毁全部活跃与待回收渲染器资源。
    pub fn destroy_gl(&self, gl: &eframe::glow::Context) {
        if let Ok(mut guard) = self.renderer.lock() {
            if let Some(r) = guard.take() {
                r.destroy(gl);
            }
        }
        if let Ok(mut pending) = self.pending_destroy.lock() {
            for r in pending.drain(..) {
                r.destroy(gl);
            }
        }
        if let Ok(mut err) = self.gl_error.lock() {
            *err = None;
        }
    }
}

// ============================================================================
// 本地模型清单与后台事件模型
// ============================================================================

#[derive(Debug, Clone)]
pub struct SoulRigModelEntry {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub is_preferred: bool,
}

#[derive(Debug, Clone)]
pub struct SoulRigActiveSummary {
    pub name: String,
    pub mesh_count: usize,
    pub physics_count: usize,
    pub fps_ema: f32,
}

#[derive(Debug, Clone)]
pub struct DecodedWavAudio {
    pub sample_rate: u32,
    pub channels: u16,
    /// 播放用 16-bit 交错有符号 PCM
    pub pcm_i16: Vec<i16>,
    /// 口型驱动用单声道归一化 `f32` (`[-1.0, 1.0]`)
    pub mono_f32: Vec<f32>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
struct StudioRigSummary {
    id: String,
    name: String,
    updated_at: String,
}

enum StageBgEvent {
    StudioSyncFinished(Result<StudioSyncPayload, String>),
    VoiceTestFinished(Result<DecodedWavAudio, String>),
}

struct StudioSyncPayload {
    saved_path: PathBuf,
    doc: SoulRigDocument,
    byte_len: usize,
    format_version: String,
    legacy_v1: bool,
    draft_unverified: bool,
}

/// 统一双格式容器加载（Wave 10 P1 #15）：
/// - `SOULRIG5` 优先经 `load_publishable_soulrig` 做生产级发布验真；
/// - 仅在 `allow_draft_or_legacy == true` 时，才允许回退 `load_any_soulrig` 加载未验收草稿或传统 `SOULRIG1` v1，
///   并在返回值中诚实保留 `draft_unverified` / `legacy_v1` 标记供 UI 与日志显式标注。
fn decode_soulrig_bytes_dual(
    bytes: &[u8],
    allow_draft_or_legacy: bool,
) -> Result<LoadedSoulRig, String> {
    if bytes.len() >= 8 && &bytes[0..8] == SOULRIG5_MAGIC {
        match load_publishable_soulrig(bytes) {
            Ok(loaded) => Ok(loaded),
            Err(pub_err) => {
                if !allow_draft_or_legacy {
                    return Err(format!("发布级 SOULRIG5 验真未通过: {pub_err}"));
                }
                load_any_soulrig(bytes).map_err(|any_err| {
                    format!("解析 SOULRIG5 模型失败 (发布验真: {pub_err}; 草稿回退: {any_err})")
                })
            }
        }
    } else if allow_draft_or_legacy {
        load_any_soulrig(bytes).map_err(|e| format!("解析 .soulrig 模型失败: {e}"))
    } else {
        load_publishable_soulrig(bytes)
            .map_err(|e| format!("严格发布模式仅接受已验收 SOULRIG5 模型: {e}"))
    }
}

struct LipSyncSession {
    mono_f32: Vec<f32>,
    sample_rate: u32,
    duration_ms: u64,
    started_at: Instant,
    audio_player: Option<PcmPlaybackHandle>,
}

impl LipSyncSession {
    fn is_audio_active(&self) -> bool {
        self.audio_player
            .as_ref()
            .is_some_and(PcmPlaybackHandle::is_playing)
    }

    fn is_finished(&self) -> bool {
        if self.audio_player.is_some() {
            !self.is_audio_active()
        } else {
            self.mono_f32.is_empty() || self.elapsed_ms() >= self.duration_ms.saturating_add(60)
        }
    }

    fn elapsed_ms(&self) -> u64 {
        if let Some(player) = &self.audio_player {
            if player.is_playing() {
                return player.position_ms();
            }
        }
        self.started_at.elapsed().as_millis() as u64
    }

    fn sample_window_at(&self, elapsed_ms: u64) -> Option<&[f32]> {
        if self.mono_f32.is_empty() || elapsed_ms >= self.duration_ms.saturating_add(60) {
            return None;
        }
        let center = ((elapsed_ms as u128 * self.sample_rate as u128) / 1000) as usize;
        if center >= self.mono_f32.len() {
            return None;
        }
        let window_samples = ((self.sample_rate as usize) * 32 / 1000).max(256);
        let start = center.saturating_sub(window_samples / 2);
        let end = (start + window_samples).min(self.mono_f32.len());
        Some(&self.mono_f32[start..end])
    }

    fn stop(&mut self) {
        if let Some(mut player) = self.audio_player.take() {
            player.stop();
        }
    }
}

impl Drop for LipSyncSession {
    fn drop(&mut self) {
        self.stop();
    }
}

// ============================================================================
// 严格回环 HTTP 安全校验（防 SSRF / 凭据注入 / CRLF 注入）
// ============================================================================

/// 校验本机回环 HTTP origin（仅允许 `http://127.0.0.1[:port]` / `localhost` / `[::1]`，拒绝外网、非 http、内嵌凭据、非根路径/查询/锚点）。
pub fn validate_loopback_http_origin(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("本机服务地址不能为空".to_string());
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("本机服务地址包含非法空白或控制字符".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|e| format!("本机服务地址解析失败: {e}"))?;
    if parsed.scheme() != "http" {
        return Err(format!(
            "安全限制：仅允许本机 http 协议（拒绝 {}）",
            parsed.scheme()
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("安全限制：地址禁止包含内嵌用户名或密码".to_string());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("安全限制：基础地址禁止附加查询参数或片段".to_string());
    }
    if !parsed.path().is_empty() && parsed.path() != "/" {
        return Err("安全限制：基础地址禁止包含额外路径前缀".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "本机服务地址缺少主机名".to_string())?
        .to_ascii_lowercase();
    let is_loopback =
        host == "127.0.0.1" || host == "localhost" || host == "[::1]" || host == "::1";
    if !is_loopback {
        return Err(format!(
            "安全限制：仅允许本机回环地址 (127.0.0.1 / localhost / ::1)，拒绝 {host}"
        ));
    }
    let port = match parsed.port() {
        Some(p) => p,
        None => {
            // `url::Url` 会把 http 默认端口 `:80` 归一化为 `port() == None`；仅当原始 authority 显式声明 `:80` 时放行
            let after_scheme = trimmed.get(7..).unwrap_or("");
            let authority = after_scheme.split('/').next().unwrap_or("");
            if authority.ends_with(":80") && parsed.port_or_known_default() == Some(80) {
                80
            } else {
                return Err("安全限制：必须显式指定本机服务端口".to_string());
            }
        }
    };
    if port == 0 {
        return Err("安全限制：端口不能为 0".to_string());
    }
    Ok(format!("http://{host}:{port}"))
}

pub fn resolve_studio_origin() -> Result<String, String> {
    if let Ok(raw) = env::var(STUDIO_ORIGIN_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return validate_loopback_http_origin(trimmed);
        }
    }
    validate_loopback_http_origin(DEFAULT_STUDIO_ORIGIN)
}

pub fn resolve_tts_origin() -> Result<String, String> {
    if let Ok(raw) = env::var(TTS_ORIGIN_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return validate_loopback_http_origin(trimmed);
        }
    }
    if let Ok(port_raw) = env::var(TTS_PORT_ENV) {
        let trimmed = port_raw.trim();
        if !trimmed.is_empty() {
            let port = trimmed
                .parse::<u16>()
                .map_err(|_| format!("无效的本机 TTS 端口配置: {trimmed}"))?;
            if port == 0 {
                return Err("本机 TTS 端口不能为 0".to_string());
            }
            return validate_loopback_http_origin(&format!("http://127.0.0.1:{port}"));
        }
    }
    validate_loopback_http_origin(DEFAULT_TTS_ORIGIN)
}

// ============================================================================
// 相对/配置化 `*.soulrig` 发现与安全原子落盘
// ============================================================================

fn collect_soulrig_search_dirs(app_root: Option<&Path>, data_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    };

    if let Ok(env_data) = env::var("AGENT_SOUL_DATA") {
        let d = env_data.trim();
        if !d.is_empty() {
            push_unique(PathBuf::from(d).join("avatars").join("soulrig"));
        }
    }
    if let Some(dd) = data_dir {
        push_unique(dd.join("avatars").join("soulrig"));
    }
    if let Some(root) = app_root {
        let code_dir = resolve_code_dir(root);
        push_unique(
            code_dir
                .join("src")
                .join("web")
                .join("avatars")
                .join("soulrig"),
        );
        if code_dir != root {
            push_unique(root.join("src").join("web").join("avatars").join("soulrig"));
        }
        push_unique(root.join("data").join("avatars").join("soulrig"));
    }
    if let Ok(cwd) = env::current_dir() {
        let mut cur: Option<&Path> = Some(cwd.as_path());
        for _ in 0..4 {
            if let Some(dir) = cur {
                push_unique(dir.join("src").join("web").join("avatars").join("soulrig"));
                push_unique(dir.join("data").join("avatars").join("soulrig"));
                cur = dir.parent();
            } else {
                break;
            }
        }
    }
    if let Ok(exe) = env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = cur {
                let code_dir = resolve_code_dir(dir);
                push_unique(
                    code_dir
                        .join("src")
                        .join("web")
                        .join("avatars")
                        .join("soulrig"),
                );
                push_unique(dir.join("src").join("web").join("avatars").join("soulrig"));
                push_unique(dir.join("avatars").join("soulrig"));
                push_unique(dir.join("data").join("avatars").join("soulrig"));
                cur = dir.parent();
            } else {
                break;
            }
        }
    }
    dirs
}

fn resolve_soulrig_save_dir(app_root: Option<&Path>, data_dir: Option<&Path>) -> PathBuf {
    if let Some(root) = app_root {
        let code_dir = resolve_code_dir(root);
        let web_dir = code_dir.join("src").join("web");
        if web_dir.is_dir() {
            return web_dir.join("avatars").join("soulrig");
        }
        let root_web = root.join("src").join("web");
        if root_web.is_dir() {
            return root_web.join("avatars").join("soulrig");
        }
        return root.join("data").join("avatars").join("soulrig");
    }
    if let Some(dd) = data_dir {
        return dd.join("avatars").join("soulrig");
    }
    if let Ok(env_data) = env::var("AGENT_SOUL_DATA") {
        let d = env_data.trim();
        if !d.is_empty() {
            return PathBuf::from(d).join("avatars").join("soulrig");
        }
    }
    if let Ok(cwd) = env::current_dir() {
        let web_dir = cwd.join("src").join("web");
        if web_dir.is_dir() {
            return web_dir.join("avatars").join("soulrig");
        }
        return cwd.join("data").join("avatars").join("soulrig");
    }
    PathBuf::from("avatars").join("soulrig")
}

/// 判断模型 ID 或展示名是否属于主角色优先模型族（识别通用主角色标识，并支持 `AGENT_SOUL_PREFERRED_RIG` 自定义关键词）。
pub fn is_yanqing_named(id: &str, name: &str) -> bool {
    let env_hint = env::var("AGENT_SOUL_PREFERRED_RIG").ok();
    is_preferred_rig_named_with_hint(id, name, env_hint.as_deref())
}

fn is_preferred_rig_named_with_hint(id: &str, name: &str, extra_hint: Option<&str>) -> bool {
    let lower_id = id.to_ascii_lowercase();
    let lower_name = name.to_ascii_lowercase();
    if lower_id == "yanqing-live"
        || lower_id.contains("yanqing")
        || lower_name.contains("yanqing")
        || lower_id.contains("primary-live")
        || lower_id.contains("soul-live")
        || id.contains("主角色")
        || name.contains("主角色")
    {
        return true;
    }
    if let Some(raw) = extra_hint {
        for kw in raw
            .split([',', ';'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let kw_lower = kw.to_ascii_lowercase();
            if id.contains(kw)
                || name.contains(kw)
                || lower_id.contains(&kw_lower)
                || lower_name.contains(&kw_lower)
            {
                return true;
            }
        }
    }
    false
}

/// 极速安全窥探 `.soulrig` 容器头部的明文 `META` 摘要块（支持 `SOULRIG1` 与 `SOULRIG5` 双格式），
/// 提取真实的 `(doc.id, doc.name)`，以便中文命名新模型即便文件名为 `rig_xxx.soulrig` 也能被准确识别。
fn peek_soulrig_meta_id_and_name(path: &Path) -> Option<(String, String)> {
    use std::io::Read;
    use studio_rig::container::{ContainerSummaryMeta, SOULRIG_MAGIC};

    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut buf = Vec::with_capacity(8192);
    file.take(64 * 1024).read_to_end(&mut buf).ok()?;
    if buf.len() >= 8 && &buf[0..8] == SOULRIG5_MAGIC {
        if meta.len() > MAX_SOULRIG_DOWNLOAD_BYTES as u64 {
            return None;
        }
        let raw = fs::read(path).ok()?;
        let loaded = load_any_soulrig(&raw).ok()?;
        return Some((loaded.document.id, loaded.document.name));
    }
    if buf.len() < 32 || &buf[0..8] != SOULRIG_MAGIC {
        return None;
    }
    let chunk_count = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]) as usize;
    let toc_offset = u32::from_le_bytes([buf[20], buf[21], buf[22], buf[23]]) as usize;
    if chunk_count == 0 || toc_offset < 32 || toc_offset >= buf.len() {
        return None;
    }
    let mut pos = toc_offset;
    for _ in 0..chunk_count.min(8) {
        let hdr_end = pos.checked_add(7)?;
        if hdr_end > buf.len() {
            return None;
        }
        let kind = [buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]];
        let comp = buf[pos + 4];
        let name_len = u16::from_le_bytes([buf[pos + 5], buf[pos + 6]]) as usize;
        pos = hdr_end;
        let meta_end = pos.checked_add(name_len)?.checked_add(28)?;
        if meta_end > buf.len() {
            return None;
        }
        pos += name_len;
        let offset =
            usize::try_from(u64::from_le_bytes(buf[pos..pos + 8].try_into().ok()?)).ok()?;
        let stored_len =
            usize::try_from(u64::from_le_bytes(buf[pos + 8..pos + 16].try_into().ok()?)).ok()?;
        pos += 28;
        if &kind == b"META" && comp == 0 {
            let end = offset.checked_add(stored_len)?;
            if end <= buf.len() {
                if let Ok(summary) =
                    serde_json::from_slice::<ContainerSummaryMeta>(&buf[offset..end])
                {
                    return Some((summary.id, summary.name));
                }
            }
            return None;
        }
    }
    None
}

/// 在给定目录列表中扫描 `*.soulrig` 文件（优先主角色模型，同优先级严格按 `mtime` 最新排前，防旧文件截胡）。
pub fn discover_soulrig_models_in_dirs(dirs: &[PathBuf]) -> Vec<SoulRigModelEntry> {
    let mut found: Vec<(SoulRigModelEntry, SystemTime)> = Vec::new();
    let mut seen_keys: Vec<PathBuf> = Vec::new();

    for dir in dirs {
        let Ok(dir_meta) = fs::symlink_metadata(dir) else {
            continue;
        };
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for ent in entries.flatten() {
            let path = ent.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            if meta.len() == 0 || meta.len() > MAX_SOULRIG_DOWNLOAD_BYTES as u64 {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("soulrig") {
                continue;
            }
            let canon = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if seen_keys.contains(&canon) {
                continue;
            }
            seen_keys.push(canon);

            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("model.soulrig");
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("soulrig")
                .to_string();
            let peeked = peek_soulrig_meta_id_and_name(&path);
            let display_name = peeked
                .as_ref()
                .map(|(_, n)| n.trim())
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| stem.clone());
            let meta_id = peeked
                .as_ref()
                .map(|(i, _)| i.as_str())
                .unwrap_or(stem.as_str());
            let is_preferred = file_name.eq_ignore_ascii_case(PREFERRED_SOULRIG_FILENAME)
                || is_yanqing_named(&stem, file_name)
                || is_yanqing_named(meta_id, &display_name);
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);

            found.push((
                SoulRigModelEntry {
                    id: stem,
                    name: display_name,
                    path,
                    size_bytes: meta.len(),
                    is_preferred,
                },
                modified,
            ));
        }
    }

    found.sort_by(|a, b| {
        b.0.is_preferred
            .cmp(&a.0.is_preferred)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.id.cmp(&b.0.id))
    });
    found.into_iter().map(|(entry, _)| entry).collect()
}

pub fn discover_soulrig_models(
    app_root: Option<&Path>,
    data_dir: Option<&Path>,
) -> Vec<SoulRigModelEntry> {
    let dirs = collect_soulrig_search_dirs(app_root, data_dir);
    discover_soulrig_models_in_dirs(&dirs)
}

fn sanitize_soulrig_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    let mut collapsed = String::with_capacity(trimmed.len());
    let mut prev_dash = false;
    for ch in trimmed.chars().take(64) {
        if ch == '-' {
            if !prev_dash {
                collapsed.push('-');
                prev_dash = true;
            }
        } else {
            collapsed.push(ch);
            prev_dash = false;
        }
    }
    let stem = collapsed.trim_matches('-');
    if stem.is_empty() || is_windows_reserved_name(stem) {
        "studio-live".to_string()
    } else {
        stem.to_string()
    }
}

fn is_windows_reserved_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

pub fn choose_synced_filename(project_id: &str, project_name: &str) -> String {
    if is_yanqing_named(project_id, project_name) {
        return PREFERRED_SOULRIG_FILENAME.to_string();
    }
    let stem = sanitize_soulrig_stem(project_id);
    format!("{stem}.soulrig")
}

/// 原子写盘（拒绝符号链接父目录与目标、拒绝已存在目录、写 `.part` 并安全替换、失败自动清理 `.part`）。
pub fn write_bytes_atomic(dest: &Path, bytes: &[u8]) -> Result<usize, String> {
    if dest.as_os_str().is_empty() {
        return Err("写入目标路径为空".to_string());
    }
    match fs::symlink_metadata(dest) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err("安全限制：拒绝通过符号链接写入文件".to_string());
            }
            if meta.is_dir() {
                return Err("写入失败：目标路径是目录而非文件".to_string());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("读取目标文件状态失败: {e}")),
    }

    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        // 拒绝任何已有祖先目录或直接父目录为符号链接
        let mut cur: Option<&Path> = Some(parent);
        while let Some(anc) = cur {
            if anc.as_os_str().is_empty() {
                break;
            }
            match fs::symlink_metadata(anc) {
                Ok(m) => {
                    if m.file_type().is_symlink() {
                        return Err("安全限制：拒绝向符号链接目录写入文件".to_string());
                    }
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    cur = anc.parent();
                }
                Err(e) => return Err(format!("读取目标父目录状态失败: {e}")),
            }
        }
        fs::create_dir_all(parent).map_err(|e| format!("创建目标目录失败: {e}"))?;
        let parent_meta =
            fs::symlink_metadata(parent).map_err(|e| format!("校验目标父目录状态失败: {e}"))?;
        if parent_meta.file_type().is_symlink() || !parent_meta.is_dir() {
            return Err("安全限制：目标父目录必须是有效的非符号链接目录".to_string());
        }
    }

    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "目标文件名无效".to_string())?;
    let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let part_path = parent.join(format!(".{file_name}.{pid}.{seq}.part"));

    let write_res = (|| -> Result<(), String> {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part_path)
            .map_err(|e| format!("创建临时文件失败: {e}"))?;
        f.write_all(bytes)
            .map_err(|e| format!("写入临时文件失败: {e}"))?;
        f.sync_all().map_err(|e| format!("刷盘临时文件失败: {e}"))?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&part_path);
        return Err(e);
    }

    if fs::rename(&part_path, dest).is_ok() {
        return Ok(bytes.len());
    }

    // Windows 覆盖已存在文件时安全换入（先用 symlink_metadata 确认非符号链接普通文件，挪为 .bak，再 rename，失败则回滚）
    let bak_path = parent.join(format!(".{file_name}.{pid}.{seq}.bak"));
    let had_existing = match fs::symlink_metadata(dest) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                let _ = fs::remove_file(&part_path);
                return Err("安全限制：拒绝覆盖符号链接目标文件".to_string());
            }
            if !meta.is_file() {
                let _ = fs::remove_file(&part_path);
                return Err("写入失败：目标路径不是普通文件".to_string());
            }
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            return Err(format!("读取目标文件状态失败: {e}"));
        }
    };
    if had_existing {
        if let Err(e) = fs::rename(dest, &bak_path) {
            let _ = fs::remove_file(&part_path);
            return Err(format!("替换旧模型文件失败: {e}"));
        }
    }
    match fs::rename(&part_path, dest) {
        Ok(()) => {
            if had_existing {
                let _ = fs::remove_file(&bak_path);
            }
            Ok(bytes.len())
        }
        Err(e) => {
            let _ = fs::remove_file(&part_path);
            if had_existing {
                let _ = fs::rename(&bak_path, dest);
            }
            Err(format!("原子落盘重命名失败: {e}"))
        }
    }
}

// ============================================================================
// 本机回环 HTTP 客户端（基于 hyper 1.x + tokio，零 Origin 头，严格上限与超时）
// ============================================================================

async fn loopback_http_request(
    origin: &str,
    method: Method,
    path_and_query: &str,
    content_type: Option<&str>,
    body: Option<Vec<u8>>,
    timeout: Duration,
    max_response_bytes: usize,
) -> Result<(StatusCode, Vec<u8>), String> {
    let safe_origin = validate_loopback_http_origin(origin)?;
    let parsed = Url::parse(&safe_origin).map_err(|e| format!("地址解析失败: {e}"))?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "缺少端口号".to_string())?;
    let connect_addr = format!("{host}:{port}");
    let host_header = format!("{host}:{port}");

    let fut = async move {
        let stream = TcpStream::connect(&connect_addr)
            .await
            .map_err(|e| format!("无法连接本机服务 {connect_addr}: {e}"))?;
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|e| format!("本机 HTTP 握手失败: {e}"))?;

        tokio::spawn(async move {
            let _ = conn.await;
        });

        let payload = body.unwrap_or_default();
        // 严禁附加 Origin 请求头（满足本机 Agent 通道安全守卫）
        let mut builder = Request::builder()
            .method(method)
            .uri(path_and_query)
            .header("Host", host_header)
            .header("Accept", "*/*")
            .header("Connection", "close");

        if let Some(ct) = content_type {
            builder = builder.header("Content-Type", ct);
        }

        let req = builder
            .body(Full::new(Bytes::from(payload)))
            .map_err(|e| format!("构造 HTTP 请求失败: {e}"))?;

        let resp = sender
            .send_request(req)
            .await
            .map_err(|e| format!("发送 HTTP 请求失败: {e}"))?;
        let status = resp.status();

        let mut resp_body = resp.into_body();
        let mut collected = Vec::new();
        while let Some(frame_res) = resp_body.frame().await {
            let frame = frame_res.map_err(|e| format!("读取响应流失败: {e}"))?;
            if let Some(chunk) = frame.data_ref() {
                if collected.len().saturating_add(chunk.len()) > max_response_bytes {
                    return Err(format!("响应体积超过安全上限 ({max_response_bytes} 字节)"));
                }
                collected.extend_from_slice(chunk);
            }
        }
        Ok::<(StatusCode, Vec<u8>), String>((status, collected))
    };

    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("本机服务响应超时 ({}s)", timeout.as_secs()))?
}

fn run_single_thread_async<F, T>(fut: F) -> Result<T, String>
where
    F: std::future::Future<Output = Result<T, String>>,
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("创建异步运行时失败: {e}"))?;
    rt.block_on(fut)
}

fn parse_studio_rigs_json(bytes: &[u8]) -> Result<Vec<StudioRigSummary>, String> {
    let val: Value =
        serde_json::from_slice(bytes).map_err(|e| format!("解析工坊模型列表 JSON 失败: {e}"))?;
    let data = val.get("data").unwrap_or(&val);
    let arr = data
        .get("projects")
        .or_else(|| data.get("rigs"))
        .or_else(|| if data.is_array() { Some(data) } else { None })
        .and_then(|v| v.as_array())
        .ok_or_else(|| "工坊响应中缺少工程列表字段".to_string())?;

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_str()).map(str::trim) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();
        let updated_at = item
            .get("updatedAt")
            .or_else(|| item.get("updated_at"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        out.push(StudioRigSummary {
            id: id.to_string(),
            name,
            updated_at,
        });
    }
    Ok(out)
}

fn pick_best_studio_rig(list: &[StudioRigSummary]) -> Option<&StudioRigSummary> {
    if list.is_empty() {
        return None;
    }
    let rig_priority = |item: &StudioRigSummary| -> u8 {
        let lower_id = item.id.to_ascii_lowercase();
        let lower_name = item.name.to_ascii_lowercase();
        if is_yanqing_named(&item.id, &item.name) {
            2
        } else if lower_id.contains("live")
            || lower_name.contains("live")
            || item.name.contains("活体")
        {
            1
        } else {
            0
        }
    };
    let mut ranked: Vec<&StudioRigSummary> = list.iter().collect();
    ranked.sort_by(|a, b| {
        rig_priority(b)
            .cmp(&rig_priority(a))
            .then_with(|| b.updated_at.cmp(&a.updated_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    ranked.into_iter().next()
}

/// 纯 RFC 3986 path-segment 百分号编码（拒绝空、`.`、`..`、`/`、`\` 与控制字符；空格编码为 `%20` 而非 `+`）。
fn encode_uri_segment(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw == "." || raw == ".." {
        return Err("安全限制：非法的工程路径标识符".to_string());
    }
    if raw.chars().any(|c| c == '/' || c == '\\' || c.is_control()) {
        return Err("安全限制：工程路径标识符包含非法分隔符或控制字符".to_string());
    }
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0F) as usize] as char);
        }
    }
    Ok(out)
}

fn sync_latest_from_studio_blocking(
    origin: &str,
    save_dir: &Path,
) -> Result<StudioSyncPayload, String> {
    let safe_origin = validate_loopback_http_origin(origin)?;
    run_single_thread_async(async move {
        let (list_status, list_bytes) = loopback_http_request(
            &safe_origin,
            Method::GET,
            "/api/v1/agent/rigs",
            None,
            None,
            Duration::from_secs(8),
            MAX_JSON_LIST_BYTES,
        )
        .await?;
        if !list_status.is_success() {
            return Err(format!(
                "Creative Studio 返回 HTTP {}，无法读取活体工程列表",
                list_status.as_u16()
            ));
        }

        let rigs = parse_studio_rigs_json(&list_bytes)?;
        let target = pick_best_studio_rig(&rigs)
            .ok_or_else(|| "Creative Studio 中尚未创建任何 SoulRig 工程".to_string())?;

        let encoded_id = encode_uri_segment(&target.id)?;
        let export_path = format!("/api/v1/agent/rigs/{encoded_id}/export/soulrig");
        let (dl_status, soulrig_bytes) = loopback_http_request(
            &safe_origin,
            Method::GET,
            &export_path,
            None,
            None,
            Duration::from_secs(25),
            MAX_SOULRIG_DOWNLOAD_BYTES,
        )
        .await?;
        if !dl_status.is_success() {
            return Err(format!(
                "导出工程「{}」失败 (HTTP {})",
                target.name,
                dl_status.as_u16()
            ));
        }
        if soulrig_bytes.is_empty() {
            return Err("Creative Studio 返回了空的 .soulrig 字节流".to_string());
        }

        // 先在内存中做完整 v5 发布验真 / v1 兼容与 CRC32 拓扑校验，确认有效后再原子落盘
        let loaded = decode_soulrig_bytes_dual(&soulrig_bytes, true)
            .map_err(|e| format!("校验 .soulrig 模型失败: {e}"))?;
        let doc = loaded.document;

        let file_name = if is_yanqing_named(&target.id, &target.name)
            || is_yanqing_named(&target.id, &doc.name)
        {
            PREFERRED_SOULRIG_FILENAME.to_string()
        } else {
            choose_synced_filename(&target.id, &doc.name)
        };
        let dest_path = save_dir.join(file_name);
        let byte_len = write_bytes_atomic(&dest_path, &soulrig_bytes)?;

        Ok(StudioSyncPayload {
            saved_path: dest_path,
            doc,
            byte_len,
            format_version: loaded.format_version,
            legacy_v1: loaded.legacy_v1,
            draft_unverified: loaded.draft_unverified,
        })
    })
}

fn fetch_local_tts_wav_blocking(origin: &str, text: &str) -> Result<DecodedWavAudio, String> {
    let safe_origin = validate_loopback_http_origin(origin)?;
    let payload = serde_json::to_vec(&json!({
        "model": "tts-1",
        "voice": "yanqing",
        "input": text,
        "response_format": "wav",
    }))
    .map_err(|e| format!("序列化 TTS 请求失败: {e}"))?;

    run_single_thread_async(async move {
        let (status, wav_bytes) = loopback_http_request(
            &safe_origin,
            Method::POST,
            "/v1/audio/speech",
            Some("application/json; charset=utf-8"),
            Some(payload),
            Duration::from_secs(30),
            MAX_TTS_WAV_BYTES,
        )
        .await?;

        if !status.is_success() {
            return Err(format!(
                "本机语音服务返回 HTTP {}，请确认 TTS 引擎状态",
                status.as_u16()
            ));
        }
        if wav_bytes.is_empty() {
            return Err("本机语音服务返回了空的 WAV 数据".to_string());
        }
        decode_wav_pcm(&wav_bytes)
    })
}

// ============================================================================
// 纯 Rust RIFF/WAVE PCM 解码器（支持 8/16/24/32-bit PCM 与 32-bit Float）
// ============================================================================

#[derive(Clone, Copy)]
enum WavFormatKind {
    PcmU8,
    PcmI16,
    PcmI24,
    PcmI32,
    Float32,
}

#[derive(Clone, Copy)]
struct WavFmt {
    channels: u16,
    sample_rate: u32,
    kind: WavFormatKind,
    bytes_per_sample: usize,
}

fn parse_wav_fmt(payload: &[u8]) -> Result<WavFmt, String> {
    if payload.len() < 16 {
        return Err("WAV fmt 块过短".to_string());
    }
    let format_tag = u16::from_le_bytes([payload[0], payload[1]]);
    let channels = u16::from_le_bytes([payload[2], payload[3]]);
    let sample_rate = u32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]);
    let bits_per_sample = u16::from_le_bytes([payload[14], payload[15]]);

    if channels == 0 || channels > 8 {
        return Err(format!("不支持的 WAV 声道数: {channels}"));
    }
    if !(8_000..=192_000).contains(&sample_rate) {
        return Err(format!("不支持的 WAV 采样率: {sample_rate}"));
    }

    let effective_tag = if format_tag == 0xFFFE && payload.len() >= 40 {
        u16::from_le_bytes([payload[24], payload[25]])
    } else {
        format_tag
    };

    let (kind, bytes_per_sample) = match (effective_tag, bits_per_sample) {
        (1, 8) => (WavFormatKind::PcmU8, 1),
        (1, 16) => (WavFormatKind::PcmI16, 2),
        (1, 24) => (WavFormatKind::PcmI24, 3),
        (1, 32) => (WavFormatKind::PcmI32, 4),
        (3, 32) => (WavFormatKind::Float32, 4),
        _ => {
            return Err(format!(
                "不支持的 WAV 编码格式 (tag={effective_tag}, bits={bits_per_sample})"
            ));
        }
    };

    Ok(WavFmt {
        channels,
        sample_rate,
        kind,
        bytes_per_sample,
    })
}

#[inline]
fn decode_sample_f32(raw: &[u8], kind: WavFormatKind) -> f32 {
    match kind {
        WavFormatKind::PcmU8 => ((raw[0] as f32) - 128.0) / 128.0,
        WavFormatKind::PcmI16 => i16::from_le_bytes([raw[0], raw[1]]) as f32 / 32768.0,
        WavFormatKind::PcmI24 => {
            let sign_ext = if raw[2] & 0x80 != 0 { 0xFF } else { 0x00 };
            let v = i32::from_le_bytes([raw[0], raw[1], raw[2], sign_ext]);
            (v as f32 / 8_388_608.0).clamp(-1.0, 1.0)
        }
        WavFormatKind::PcmI32 => {
            (i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as f64 / 2_147_483_648.0) as f32
        }
        WavFormatKind::Float32 => {
            let v = f32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
            if v.is_finite() {
                v.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        }
    }
}

/// 纯 Rust 零依赖解析 RIFF/WAVE PCM 字节，产出播放用 16-bit PCM 与口型用单声道 `f32` 序列。
pub fn decode_wav_pcm(bytes: &[u8]) -> Result<DecodedWavAudio, String> {
    if bytes.len() > MAX_TTS_WAV_BYTES {
        return Err(format!(
            "WAV 音频体积超过安全上限 ({} > {MAX_TTS_WAV_BYTES} 字节)",
            bytes.len()
        ));
    }
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("无效的 WAV 音频头（缺少 RIFF/WAVE 标识）".to_string());
    }

    let mut offset = 12usize;
    let mut fmt_opt: Option<WavFmt> = None;
    let mut data_opt: Option<&[u8]> = None;

    while offset < bytes.len() {
        if bytes.len() - offset < 8 {
            if fmt_opt.is_some() && data_opt.is_some() {
                break;
            }
            return Err("WAV chunk 头部截断".to_string());
        }
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        offset += 8;

        let remaining = bytes.len() - offset;
        let payload_len = if id == b"data" && size == (u32::MAX as usize) {
            remaining
        } else if size > remaining {
            return Err("WAV chunk 长度超出文件范围".to_string());
        } else {
            size
        };

        let payload = &bytes[offset..offset + payload_len];
        match id {
            b"fmt " => fmt_opt = Some(parse_wav_fmt(payload)?),
            b"data" => data_opt = Some(payload),
            _ => {}
        }

        let padded = payload_len.saturating_add(payload_len & 1);
        offset = offset.saturating_add(padded);
    }

    let fmt = fmt_opt.ok_or_else(|| "WAV 缺少 fmt 块".to_string())?;
    let data = data_opt.ok_or_else(|| "WAV 缺少 data 块".to_string())?;
    let frame_stride = fmt
        .bytes_per_sample
        .checked_mul(fmt.channels as usize)
        .ok_or_else(|| "WAV 帧步长计算溢出".to_string())?;
    if frame_stride == 0 {
        return Err("WAV 帧步长为 0".to_string());
    }
    let frames = data.len() / frame_stride;
    if frames == 0 {
        return Err("WAV 音频为空（0 采样帧）".to_string());
    }
    if frames > MAX_WAV_FRAMES {
        return Err(format!(
            "WAV 采样帧数超过安全上限 ({frames} > {MAX_WAV_FRAMES})"
        ));
    }

    let out_channels: u16 = if fmt.channels == 1 { 1 } else { 2 };
    let pcm_cap = frames
        .checked_mul(out_channels as usize)
        .ok_or_else(|| "WAV PCM 缓冲区容量计算溢出".to_string())?;
    let mut pcm_i16 = Vec::with_capacity(pcm_cap);
    let mut mono_f32 = Vec::with_capacity(frames);

    for f in 0..frames {
        let base = f * frame_stride;
        if fmt.channels == 1 {
            let s = decode_sample_f32(&data[base..base + fmt.bytes_per_sample], fmt.kind)
                .clamp(-1.0, 1.0);
            mono_f32.push(s);
            pcm_i16.push((s * 32767.0).round().clamp(-32768.0, 32767.0) as i16);
        } else {
            let mut sum = 0.0_f32;
            let mut left = 0.0_f32;
            let mut right = 0.0_f32;
            for ch in 0..(fmt.channels as usize) {
                let off = base + ch * fmt.bytes_per_sample;
                let s = decode_sample_f32(&data[off..off + fmt.bytes_per_sample], fmt.kind)
                    .clamp(-1.0, 1.0);
                if ch == 0 {
                    left = s;
                } else if ch == 1 {
                    right = s;
                }
                sum += s;
            }
            let mono = (sum / fmt.channels as f32).clamp(-1.0, 1.0);
            mono_f32.push(mono);
            pcm_i16.push((left * 32767.0).round().clamp(-32768.0, 32767.0) as i16);
            pcm_i16.push((right * 32767.0).round().clamp(-32768.0, 32767.0) as i16);
        }
    }

    let duration_ms = ((frames as u64).saturating_mul(1000)) / (fmt.sample_rate as u64).max(1);
    Ok(DecodedWavAudio {
        sample_rate: fmt.sample_rate,
        channels: out_channels,
        pcm_i16,
        mono_f32,
        duration_ms: duration_ms.max(1),
    })
}

/// 生成一段纯离线多音节模拟语流 PCM（供单元测试与离线验证使用）。
#[cfg(test)]
pub fn synthesize_simulated_speech_pcm(sample_rate: u32, duration_sec: f32) -> Vec<f32> {
    use std::f32::consts::TAU;
    let sr = sample_rate.max(8_000) as f32;
    let total = (sr * duration_sec.clamp(0.4, 8.0)).round() as usize;
    let mut out = Vec::with_capacity(total);
    const SYLLABLES: [(f32, f32, f32); 8] = [
        (0.08, 0.30, 0.48),
        (0.36, 0.62, 0.62),
        (0.72, 0.96, 0.42),
        (1.04, 1.32, 0.68),
        (1.42, 1.66, 0.50),
        (1.80, 2.08, 0.64),
        (2.16, 2.42, 0.46),
        (2.50, 2.78, 0.56),
    ];
    for i in 0..total {
        let t = i as f32 / sr;
        let mut env = 0.0_f32;
        for &(s, e, amp) in &SYLLABLES {
            if t >= s && t <= e {
                let u = (t - s) / (e - s).max(1e-4);
                let shape = (u * PI).sin().powf(0.8);
                env = env.max(shape * amp);
            }
        }
        let carrier = (TAU * 235.0 * t).sin() * 0.65 + (TAU * 470.0 * t).sin() * 0.35;
        out.push((carrier * env).clamp(-1.0, 1.0));
    }
    out
}

// ============================================================================
// 轻量纯 Rust Windows `winmm.dll` 实时流式 PCM 播放器（非 Windows / 无声卡优雅静默时钟）
// ============================================================================

struct PcmPlaybackHandle {
    stop_flag: Arc<AtomicBool>,
    playing: Arc<AtomicBool>,
    pos_ms: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl PcmPlaybackHandle {
    fn spawn(
        sample_rate: u32,
        channels: u16,
        pcm_i16: Vec<i16>,
        duration_ms: u64,
        repaint_ctx: Arc<Mutex<Option<egui::Context>>>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let playing = Arc::new(AtomicBool::new(true));
        let pos_ms = Arc::new(AtomicU64::new(0));

        let stop_bg = Arc::clone(&stop_flag);
        let playing_bg = Arc::clone(&playing);
        let pos_bg = Arc::clone(&pos_ms);

        let worker = thread::Builder::new()
            .name("agentsoul-winmm-tts".to_string())
            .spawn(move || {
                #[cfg(windows)]
                {
                    match winmm_player::play_pcm_stream(
                        sample_rate,
                        channels,
                        &pcm_i16,
                        &stop_bg,
                        &pos_bg,
                    ) {
                        winmm_player::WinMmPlayOutcome::OpenFailed => {
                            run_silent_realtime_clock(duration_ms, &stop_bg, &pos_bg);
                        }
                        winmm_player::WinMmPlayOutcome::Completed
                        | winmm_player::WinMmPlayOutcome::DeviceLostMidStream => {}
                    }
                }
                #[cfg(not(windows))]
                {
                    let _ = (sample_rate, channels, pcm_i16);
                    run_silent_realtime_clock(duration_ms, &stop_bg, &pos_bg);
                }
                playing_bg.store(false, Ordering::Release);
                if let Ok(guard) = repaint_ctx.lock() {
                    if let Some(ctx) = guard.as_ref() {
                        crate::frame_scheduler::request_repaint_if_visible(ctx);
                    }
                }
            })
            .ok();

        if worker.is_none() {
            playing.store(false, Ordering::Release);
        }

        Self {
            stop_flag,
            playing,
            pos_ms,
            worker,
        }
    }

    fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Acquire)
    }

    fn position_ms(&self) -> u64 {
        self.pos_ms.load(Ordering::Acquire)
    }

    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.playing.store(false, Ordering::Release);
    }
}

impl Drop for PcmPlaybackHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_silent_realtime_clock(duration_ms: u64, stop_flag: &AtomicBool, pos_ms: &AtomicU64) {
    let started = Instant::now();
    while !stop_flag.load(Ordering::Acquire) {
        let elapsed = started.elapsed().as_millis() as u64;
        pos_ms.store(elapsed.min(duration_ms), Ordering::Release);
        if elapsed >= duration_ms {
            break;
        }
        thread::sleep(Duration::from_millis(12));
    }
}

#[cfg(windows)]
mod winmm_player {
    use std::ffi::c_void;
    use std::mem::{offset_of, size_of};
    use std::ptr::{self, addr_of};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    type HWaveOut = *mut c_void;
    type MmResult = u32;

    const MMSYSERR_NOERROR: MmResult = 0;
    const WAVERR_STILLPLAYING: MmResult = 33;
    const WAVE_MAPPER: u32 = u32::MAX;
    const WAVE_FORMAT_PCM: u16 = 1;
    const CALLBACK_NULL: u32 = 0;
    const WHDR_DONE: u32 = 0x0000_0001;
    const WHDR_PREPARED: u32 = 0x0000_0002;
    const RING_SLOTS: usize = 3;
    const MAX_CHANNELS: u16 = 8;
    const UNPREPARE_RETRY_ATTEMPTS: usize = 20;
    const UNPREPARE_RETRY_SLEEP_MS: u64 = 5;

    pub(super) enum WinMmPlayOutcome {
        /// 正常播完或收到外部主动停止信号
        Completed,
        /// `waveOutOpen` 失败（系统无可用音频设备或被独占），可回退静默实时时钟
        OpenFailed,
        /// 播放中途音频设备丢失/写入失败，直接收尾不倒带从 0 重播
        DeviceLostMidStream,
    }

    /// 对应 Win32 `WAVEFORMATEX`：
    /// - Win32 SDK 在 `#pragma pack(1)` 下精确为 18 字节，各字段偏移为 0/2/4/8/12/14/16；
    /// - Rust `#[repr(C)]` 下因最大字段对齐为 4 (`u32`)，`size_of::<WaveFormatEx>()` 为 20 字节（末 2 字节尾填充），
    ///   前 18 字节布局与 Win32 `WAVEFORMATEX` 逐字节完全一致，`waveOutOpen` 在 `WAVE_FORMAT_PCM` (`cb_size == 0`) 下仅读取前 18 字节。
    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    impl WaveHdr {
        fn zeroed() -> Self {
            Self {
                lp_data: ptr::null_mut(),
                dw_buffer_length: 0,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: ptr::null_mut(),
                reserved: 0,
            }
        }
    }

    const _: () = {
        assert!(size_of::<WaveFormatEx>() == 20);
        assert!(offset_of!(WaveFormatEx, w_format_tag) == 0);
        assert!(offset_of!(WaveFormatEx, n_channels) == 2);
        assert!(offset_of!(WaveFormatEx, n_samples_per_sec) == 4);
        assert!(offset_of!(WaveFormatEx, n_avg_bytes_per_sec) == 8);
        assert!(offset_of!(WaveFormatEx, n_block_align) == 12);
        assert!(offset_of!(WaveFormatEx, w_bits_per_sample) == 14);
        assert!(offset_of!(WaveFormatEx, cb_size) == 16);

        #[cfg(target_pointer_width = "64")]
        {
            assert!(size_of::<WaveHdr>() == 48);
            assert!(offset_of!(WaveHdr, lp_data) == 0);
            assert!(offset_of!(WaveHdr, dw_buffer_length) == 8);
            assert!(offset_of!(WaveHdr, dw_bytes_recorded) == 12);
            assert!(offset_of!(WaveHdr, dw_user) == 16);
            assert!(offset_of!(WaveHdr, dw_flags) == 24);
            assert!(offset_of!(WaveHdr, dw_loops) == 28);
            assert!(offset_of!(WaveHdr, lp_next) == 32);
            assert!(offset_of!(WaveHdr, reserved) == 40);
        }

        #[cfg(target_pointer_width = "32")]
        {
            assert!(size_of::<WaveHdr>() == 32);
            assert!(offset_of!(WaveHdr, lp_data) == 0);
            assert!(offset_of!(WaveHdr, dw_buffer_length) == 4);
            assert!(offset_of!(WaveHdr, dw_bytes_recorded) == 8);
            assert!(offset_of!(WaveHdr, dw_user) == 12);
            assert!(offset_of!(WaveHdr, dw_flags) == 16);
            assert!(offset_of!(WaveHdr, dw_loops) == 20);
            assert!(offset_of!(WaveHdr, lp_next) == 24);
            assert!(offset_of!(WaveHdr, reserved) == 28);
        }
    };

    #[link(name = "winmm")]
    extern "system" {
        fn waveOutOpen(
            phwo: *mut HWaveOut,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> MmResult;
        fn waveOutPrepareHeader(hwo: HWaveOut, pwh: *mut WaveHdr, cbwh: u32) -> MmResult;
        fn waveOutUnprepareHeader(hwo: HWaveOut, pwh: *mut WaveHdr, cbwh: u32) -> MmResult;
        fn waveOutWrite(hwo: HWaveOut, pwh: *mut WaveHdr, cbwh: u32) -> MmResult;
        fn waveOutReset(hwo: HWaveOut) -> MmResult;
        fn waveOutClose(hwo: HWaveOut) -> MmResult;
    }

    /// 音频环形槽位：PCM 缓冲区经 `Box::into_raw` 转为裸指针管理，确保 `in_flight == true` 期间
    /// 绝不产生 `Box<[i16]>` / `&mut [i16]` 的 Rust `noalias`/`Unique` 别名。
    struct Slot {
        hdr: *mut WaveHdr,
        buf_ptr: *mut i16,
        buf_len: usize,
        in_flight: bool,
        prepared: bool,
    }

    struct WaveOutGuard {
        handle: HWaveOut,
        slots: Vec<Slot>,
    }

    impl Drop for WaveOutGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = waveOutReset(self.handle);
                let hdr_size = size_of::<WaveHdr>() as u32;
                let mut slot_reclaimable = vec![false; self.slots.len()];

                // 有界轮询等待驱动归还全部已提交缓冲（WHDR_DONE）并成功 unprepare（兼容 WAVERR_STILLPLAYING）
                for attempt in 0..UNPREPARE_RETRY_ATTEMPTS {
                    let mut all_settled = true;
                    for (idx, slot) in self.slots.iter_mut().enumerate() {
                        if slot_reclaimable[idx] {
                            continue;
                        }
                        if slot.hdr.is_null() {
                            slot_reclaimable[idx] = true;
                            continue;
                        }
                        let flags = ptr::read_volatile(addr_of!((*slot.hdr).dw_flags));
                        let driver_done = !slot.in_flight || (flags & WHDR_DONE) != 0;
                        if !driver_done {
                            all_settled = false;
                            continue;
                        }
                        let needs_unprepare = slot.prepared || (flags & WHDR_PREPARED) != 0;
                        if needs_unprepare {
                            let res = waveOutUnprepareHeader(self.handle, slot.hdr, hdr_size);
                            if res == MMSYSERR_NOERROR {
                                slot.prepared = false;
                                slot.in_flight = false;
                                slot_reclaimable[idx] = true;
                            } else if res == WAVERR_STILLPLAYING {
                                all_settled = false;
                            } else {
                                // 非 STILLPLAYING 错误时复核 WHDR_PREPARED；未确认解除则保守跳过回收，绝不 UAF
                                let post_flags = ptr::read_volatile(addr_of!((*slot.hdr).dw_flags));
                                if (post_flags & WHDR_PREPARED) == 0 && !slot.in_flight {
                                    slot.prepared = false;
                                    slot_reclaimable[idx] = true;
                                } else {
                                    all_settled = false;
                                }
                            }
                        } else {
                            slot.in_flight = false;
                            slot_reclaimable[idx] = true;
                        }
                    }
                    if all_settled {
                        break;
                    }
                    if attempt + 1 < UNPREPARE_RETRY_ATTEMPTS {
                        thread::sleep(Duration::from_millis(UNPREPARE_RETRY_SLEEP_MS));
                    }
                }

                // `waveOutClose` 同样对 `WAVERR_STILLPLAYING` 做有界轮询重试
                for attempt in 0..UNPREPARE_RETRY_ATTEMPTS {
                    let close_res = waveOutClose(self.handle);
                    if close_res == MMSYSERR_NOERROR || close_res != WAVERR_STILLPLAYING {
                        break;
                    }
                    for (idx, slot) in self.slots.iter_mut().enumerate() {
                        if !slot_reclaimable[idx] && !slot.hdr.is_null() {
                            let flags = ptr::read_volatile(addr_of!((*slot.hdr).dw_flags));
                            if !slot.in_flight || (flags & WHDR_DONE) != 0 {
                                let ures = waveOutUnprepareHeader(self.handle, slot.hdr, hdr_size);
                                if ures == MMSYSERR_NOERROR {
                                    slot.prepared = false;
                                    slot.in_flight = false;
                                    slot_reclaimable[idx] = true;
                                }
                            }
                        }
                    }
                    if attempt + 1 < UNPREPARE_RETRY_ATTEMPTS {
                        thread::sleep(Duration::from_millis(UNPREPARE_RETRY_SLEEP_MS));
                    }
                }

                // 仅当确认驱动已归还且 unprepare 成功时才回收对应 hdr 与 buf；
                // 极端驱动卡死场景宁可跳过回收也不触发 Use-After-Free。
                for (idx, slot) in self.slots.iter_mut().enumerate() {
                    if !slot_reclaimable[idx] {
                        continue;
                    }
                    if !slot.hdr.is_null() {
                        drop(Box::from_raw(slot.hdr));
                        slot.hdr = ptr::null_mut();
                    }
                    if !slot.buf_ptr.is_null() {
                        let raw_slice = ptr::slice_from_raw_parts_mut(slot.buf_ptr, slot.buf_len);
                        drop(Box::from_raw(raw_slice));
                        slot.buf_ptr = ptr::null_mut();
                        slot.buf_len = 0;
                    }
                }
            }
        }
    }

    /// 流式播放 16-bit PCM；严格区分 `waveOutOpen` 失败（可回退静默时钟）与播放中途设备丢失（直接收尾不倒带）。
    pub(super) fn play_pcm_stream(
        sample_rate: u32,
        channels: u16,
        pcm_i16: &[i16],
        stop_flag: &AtomicBool,
        pos_ms: &AtomicU64,
    ) -> WinMmPlayOutcome {
        if pcm_i16.is_empty() || sample_rate == 0 || channels == 0 || channels > MAX_CHANNELS {
            return WinMmPlayOutcome::Completed;
        }
        let block_align = channels.saturating_mul(2);
        let fmt = WaveFormatEx {
            w_format_tag: WAVE_FORMAT_PCM,
            n_channels: channels,
            n_samples_per_sec: sample_rate,
            n_avg_bytes_per_sec: sample_rate.saturating_mul(block_align as u32),
            n_block_align: block_align,
            w_bits_per_sample: 16,
            cb_size: 0,
        };

        let mut handle: HWaveOut = ptr::null_mut();
        let open_res = unsafe { waveOutOpen(&mut handle, WAVE_MAPPER, &fmt, 0, 0, CALLBACK_NULL) };
        if open_res != MMSYSERR_NOERROR || handle.is_null() {
            return WinMmPlayOutcome::OpenFailed;
        }

        // 每块约 40ms 缓冲，兼顾低延迟停止响应与零卡顿
        let chunk_frames = ((sample_rate as usize) / 25).clamp(512, 4096);
        let chunk_samples = chunk_frames * (channels as usize);
        let mut slots = Vec::with_capacity(RING_SLOTS);
        for _ in 0..RING_SLOTS {
            let boxed_slice: Box<[i16]> = vec![0i16; chunk_samples].into_boxed_slice();
            let raw_slice: *mut [i16] = Box::into_raw(boxed_slice);
            slots.push(Slot {
                hdr: Box::into_raw(Box::new(WaveHdr::zeroed())),
                buf_ptr: raw_slice as *mut i16,
                buf_len: chunk_samples,
                in_flight: false,
                prepared: false,
            });
        }

        let mut guard = WaveOutGuard { handle, slots };
        let hdr_size = size_of::<WaveHdr>() as u32;
        let total_samples = pcm_i16.len();
        let total_frames = (total_samples / (channels as usize)).max(1);
        let total_ms = ((total_frames as u64) * 1000) / (sample_rate as u64).max(1);
        let mut cursor = 0usize;
        let started = Instant::now();

        loop {
            if stop_flag.load(Ordering::Acquire) {
                break;
            }

            let mut in_flight_count = 0usize;
            for slot in &mut guard.slots {
                if !slot.in_flight {
                    continue;
                }
                let flags = unsafe { ptr::read_volatile(addr_of!((*slot.hdr).dw_flags)) };
                if (flags & WHDR_DONE) != 0 {
                    if slot.prepared {
                        let ures =
                            unsafe { waveOutUnprepareHeader(guard.handle, slot.hdr, hdr_size) };
                        if ures == MMSYSERR_NOERROR {
                            slot.prepared = false;
                            slot.in_flight = false;
                        } else if ures == WAVERR_STILLPLAYING {
                            in_flight_count += 1;
                        } else {
                            return WinMmPlayOutcome::DeviceLostMidStream;
                        }
                    } else {
                        slot.in_flight = false;
                    }
                } else {
                    in_flight_count += 1;
                }
            }

            for (idx, slot) in guard.slots.iter_mut().enumerate() {
                if cursor >= total_samples || slot.in_flight || slot.prepared {
                    continue;
                }
                let take = (total_samples - cursor).min(slot.buf_len);
                // 仅在 `!slot.in_flight && !slot.prepared` 时创建极短生命周期切片写入 PCM
                unsafe {
                    let dst = std::slice::from_raw_parts_mut(slot.buf_ptr, take);
                    dst.copy_from_slice(&pcm_i16[cursor..cursor + take]);
                }
                cursor += take;

                let Some(byte_len) = take
                    .checked_mul(size_of::<i16>())
                    .and_then(|n| u32::try_from(n).ok())
                else {
                    return WinMmPlayOutcome::DeviceLostMidStream;
                };
                let data_ptr = slot.buf_ptr as *mut u8;
                unsafe {
                    (*slot.hdr).lp_data = data_ptr;
                    (*slot.hdr).dw_buffer_length = byte_len;
                    (*slot.hdr).dw_bytes_recorded = 0;
                    (*slot.hdr).dw_user = idx;
                    (*slot.hdr).dw_flags = 0;
                    (*slot.hdr).dw_loops = 0;
                    (*slot.hdr).lp_next = ptr::null_mut();
                    (*slot.hdr).reserved = 0;

                    if waveOutPrepareHeader(guard.handle, slot.hdr, hdr_size) != MMSYSERR_NOERROR {
                        return WinMmPlayOutcome::DeviceLostMidStream;
                    }
                    slot.prepared = true;

                    if waveOutWrite(guard.handle, slot.hdr, hdr_size) != MMSYSERR_NOERROR {
                        let ures = waveOutUnprepareHeader(guard.handle, slot.hdr, hdr_size);
                        if ures == MMSYSERR_NOERROR {
                            slot.prepared = false;
                        }
                        return WinMmPlayOutcome::DeviceLostMidStream;
                    }
                }
                slot.in_flight = true;
                in_flight_count += 1;
            }

            let elapsed = started.elapsed().as_millis() as u64;
            pos_ms.store(elapsed.min(total_ms), Ordering::Release);

            if cursor >= total_samples && in_flight_count == 0 {
                pos_ms.store(total_ms, Ordering::Release);
                break;
            }
            thread::sleep(Duration::from_millis(8));
        }

        WinMmPlayOutcome::Completed
    }
}

// ============================================================================
// 7 态 `Live2DAction` 表情映射与热点瞬态脉冲状态
// ============================================================================

/// 返回 7 态动作对应的目标参数配置：
/// - `base_expr`: 写入 `behavior.update` 前的基础表情参数（眼开度 / 眉毛 / 嘴型）；
/// - `pose_delta`: 在 `behavior.update` 之后叠加到追视姿态上的头/身/眼球姿态增量（不与追视冲突）。
fn action_expression_targets(
    action: Live2DAction,
) -> (
    &'static [(&'static str, f32)],
    &'static [(&'static str, f32)],
    f32,
) {
    match action {
        Live2DAction::Idle => (
            &[
                (PARAM_EYE_L_OPEN, 1.0),
                (PARAM_EYE_R_OPEN, 1.0),
                (PARAM_BROW_L_Y, 0.0),
                (PARAM_BROW_R_Y, 0.0),
                (PARAM_MOUTH_FORM, 0.28),
                (PARAM_MOUTH_OPEN_Y, 0.0),
            ],
            &[
                (PARAM_ANGLE_X, 0.0),
                (PARAM_ANGLE_Y, 0.0),
                (PARAM_ANGLE_Z, 0.0),
                (PARAM_BODY_ANGLE_X, 0.0),
                (PARAM_BODY_ANGLE_Y, 0.0),
                (PARAM_BODY_ANGLE_Z, 0.0),
                (PARAM_EYE_BALL_X, 0.0),
                (PARAM_EYE_BALL_Y, 0.0),
            ],
            3.6,
        ),
        Live2DAction::Think => (
            &[
                (PARAM_EYE_L_OPEN, 0.84),
                (PARAM_EYE_R_OPEN, 0.84),
                (PARAM_BROW_L_Y, 0.28),
                (PARAM_BROW_R_Y, -0.24),
                (PARAM_MOUTH_FORM, -0.14),
                (PARAM_MOUTH_OPEN_Y, 0.04),
            ],
            &[
                (PARAM_ANGLE_X, 8.5),
                (PARAM_ANGLE_Y, 5.5),
                (PARAM_ANGLE_Z, -9.5),
                (PARAM_BODY_ANGLE_X, 2.0),
                (PARAM_BODY_ANGLE_Y, 1.0),
                (PARAM_BODY_ANGLE_Z, -2.0),
                (PARAM_EYE_BALL_X, 0.34),
                (PARAM_EYE_BALL_Y, 0.36),
            ],
            4.0,
        ),
        Live2DAction::Happy => (
            &[
                (PARAM_EYE_L_OPEN, 0.74),
                (PARAM_EYE_R_OPEN, 0.74),
                (PARAM_BROW_L_Y, 0.42),
                (PARAM_BROW_R_Y, 0.42),
                (PARAM_MOUTH_FORM, 0.96),
                (PARAM_MOUTH_OPEN_Y, 0.22),
            ],
            &[
                (PARAM_ANGLE_X, 3.5),
                (PARAM_ANGLE_Y, 3.0),
                (PARAM_ANGLE_Z, 6.5),
                (PARAM_BODY_ANGLE_X, 1.5),
                (PARAM_BODY_ANGLE_Y, 1.5),
                (PARAM_BODY_ANGLE_Z, 2.2),
                (PARAM_EYE_BALL_X, 0.0),
                (PARAM_EYE_BALL_Y, 0.06),
            ],
            3.0,
        ),
        Live2DAction::Alert => (
            &[
                (PARAM_EYE_L_OPEN, 1.0),
                (PARAM_EYE_R_OPEN, 1.0),
                (PARAM_BROW_L_Y, 0.84),
                (PARAM_BROW_R_Y, 0.84),
                (PARAM_MOUTH_FORM, -0.18),
                (PARAM_MOUTH_OPEN_Y, 0.30),
            ],
            &[
                (PARAM_ANGLE_X, 0.0),
                (PARAM_ANGLE_Y, 7.5),
                (PARAM_ANGLE_Z, -3.5),
                (PARAM_BODY_ANGLE_X, 0.0),
                (PARAM_BODY_ANGLE_Y, 2.4),
                (PARAM_BODY_ANGLE_Z, -1.2),
                (PARAM_EYE_BALL_X, 0.0),
                (PARAM_EYE_BALL_Y, 0.14),
            ],
            2.4,
        ),
        Live2DAction::Focus => (
            &[
                (PARAM_EYE_L_OPEN, 0.92),
                (PARAM_EYE_R_OPEN, 0.92),
                (PARAM_BROW_L_Y, -0.26),
                (PARAM_BROW_R_Y, -0.26),
                (PARAM_MOUTH_FORM, 0.08),
                (PARAM_MOUTH_OPEN_Y, 0.0),
            ],
            &[
                (PARAM_ANGLE_X, 0.0),
                (PARAM_ANGLE_Y, -5.5),
                (PARAM_ANGLE_Z, 2.0),
                (PARAM_BODY_ANGLE_X, 0.0),
                (PARAM_BODY_ANGLE_Y, -3.8),
                (PARAM_BODY_ANGLE_Z, 0.8),
                (PARAM_EYE_BALL_X, 0.0),
                (PARAM_EYE_BALL_Y, 0.16),
            ],
            3.3,
        ),
        Live2DAction::Butterfly => (
            &[
                (PARAM_EYE_L_OPEN, 0.86),
                (PARAM_EYE_R_OPEN, 0.86),
                (PARAM_BROW_L_Y, 0.46),
                (PARAM_BROW_R_Y, 0.46),
                (PARAM_MOUTH_FORM, 0.88),
                (PARAM_MOUTH_OPEN_Y, 0.16),
            ],
            &[
                (PARAM_ANGLE_X, -5.5),
                (PARAM_ANGLE_Y, 5.0),
                (PARAM_ANGLE_Z, 8.0),
                (PARAM_BODY_ANGLE_X, -2.0),
                (PARAM_BODY_ANGLE_Y, 1.8),
                (PARAM_BODY_ANGLE_Z, 2.8),
                (PARAM_EYE_BALL_X, -0.20),
                (PARAM_EYE_BALL_Y, 0.22),
            ],
            3.1,
        ),
        Live2DAction::Sleepy => (
            &[
                (PARAM_EYE_L_OPEN, 0.34),
                (PARAM_EYE_R_OPEN, 0.34),
                (PARAM_BROW_L_Y, -0.32),
                (PARAM_BROW_R_Y, -0.32),
                (PARAM_MOUTH_FORM, 0.18),
                (PARAM_MOUTH_OPEN_Y, 0.04),
            ],
            &[
                (PARAM_ANGLE_X, 2.0),
                (PARAM_ANGLE_Y, -11.5),
                (PARAM_ANGLE_Z, 10.5),
                (PARAM_BODY_ANGLE_X, 1.0),
                (PARAM_BODY_ANGLE_Y, -2.6),
                (PARAM_BODY_ANGLE_Z, 3.8),
                (PARAM_EYE_BALL_X, 0.0),
                (PARAM_EYE_BALL_Y, -0.22),
            ],
            5.4,
        ),
    }
}

#[derive(Debug, Default)]
struct HotspotImpulseState {
    age: f32,
    duration: f32,
    wind_x: f32,
    wind_y: f32,
    head_z_amp: f32,
    head_y_amp: f32,
    head_x_amp: f32,
    body_z_amp: f32,
    shy_smile: f32,
    osc_freq: f32,
}

impl HotspotImpulseState {
    fn is_active(&self) -> bool {
        self.duration > 0.0 && self.age < self.duration
    }

    fn trigger(&mut self, zone: HotspotZone, sign: f32) {
        self.age = 0.0;
        match zone {
            HotspotZone::HeadPat => {
                self.duration = 2.1;
                self.wind_x = -sign * 0.72;
                self.wind_y = -0.10;
                self.head_z_amp = sign * 11.5;
                self.head_y_amp = -7.5;
                self.head_x_amp = sign * 5.0;
                self.body_z_amp = sign * 2.8;
                self.shy_smile = 1.0;
                self.osc_freq = 6.2;
            }
            HotspotZone::HairpinButterfly => {
                self.duration = 2.4;
                self.wind_x = 1.55;
                self.wind_y = -0.18;
                self.head_z_amp = -8.0;
                self.head_y_amp = 6.0;
                self.head_x_amp = -9.5;
                self.body_z_amp = 3.2;
                self.shy_smile = 0.75;
                self.osc_freq = 4.8;
            }
            HotspotZone::Body => {
                self.duration = 1.5;
                self.wind_x = sign * 0.62;
                self.wind_y = 0.0;
                self.head_z_amp = sign * 4.5;
                self.head_y_amp = 2.5;
                self.head_x_amp = sign * 3.5;
                self.body_z_amp = sign * 4.2;
                self.shy_smile = 0.40;
                self.osc_freq = 5.4;
            }
        }
    }

    fn step(&mut self, dt: f32) -> (f32, f32, f32, f32, f32, f32, f32) {
        if !self.is_active() {
            return (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        }
        self.age += dt;
        if self.age >= self.duration {
            self.duration = 0.0;
            return (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        }
        let u = (self.age / self.duration).clamp(0.0, 1.0);
        let env = (1.0 - u).powf(1.65);
        let wind_env = (u * PI).sin().max(0.0) * (1.0 - u * 0.35);
        let osc = (self.age * self.osc_freq).sin() * env;
        let wx = self.wind_x * wind_env;
        let wy = self.wind_y * wind_env;
        let dz = self.head_z_amp * (0.45 * env + 0.55 * osc);
        let dy = self.head_y_amp * env;
        let dx = self.head_x_amp * osc;
        let dbz = self.body_z_amp * osc;
        let shy = self.shy_smile * env;
        (wx, wy, dx, dy, dz, dbz, shy)
    }
}

// ============================================================================
// 主控制器 `SoulRigStageController`
// ============================================================================

pub struct SoulRigStageController {
    app_root: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    has_gl: bool,
    repaint_ctx: Arc<Mutex<Option<egui::Context>>>,

    bg_tx: mpsc::Sender<StageBgEvent>,
    bg_rx: mpsc::Receiver<StageBgEvent>,

    /// 用户开关：是否启用 60fps 骨骼活体模式（发现模型时自动开启，可随时切回切片立绘）
    enabled: bool,
    discovered: Vec<SoulRigModelEntry>,
    active_model_path: Option<PathBuf>,
    active_model_id: Option<String>,
    active_doc: Option<Arc<SoulRigDocument>>,
    active_format_version: String,
    active_draft_unverified: bool,
    active_legacy_v1: bool,

    runtime: RigRuntime,
    physics: PhysicsSolver,
    behavior: BehaviorEngine,
    motion_player: MotionPlayer,

    // 7 态平滑表情状态（参数与姿态增量分别插值，均按模型边界限幅以保证有限步收敛）
    current_action: Live2DAction,
    expr_cur: HashMap<String, f32>,
    expr_target: HashMap<String, f32>,
    pose_cur: HashMap<String, f32>,
    pose_target: HashMap<String, f32>,
    expr_transitioning: bool,

    // 热点物理与风力瞬态脉冲
    hotspot_impulse: HotspotImpulseState,
    hotspot_toggle_sign: f32,
    butterfly_breeze_phase: f32,

    // SoulRig v4 6 套互斥手势平滑过渡器（80ms 挤压拉伸 + 腕部微扭转）
    hand_gesture_slot: u8,
    hand_gesture_override: bool,
    hand_l_fader: GestureCrossfader,
    hand_r_fader: GestureCrossfader,

    // AffectiveDirector 声画连续调制通道（视线偏置 / 朗读微点头 / 红晕 / 笑眼）
    affective_target: AffectiveModulation,
    affective_smooth: AffectiveModulation,
    affective_nod_phase: f32,

    // 双通道口型状态
    sse_lip_driving: bool,
    lip_sync_session: Option<LipSyncSession>,
    lip_level_display: f32,

    // 后台任务状态
    sync_busy: bool,
    tts_busy: bool,
    pending_voice_line: Option<String>,
    last_status_note: Option<String>,

    // SurfCore #6: 数据驱动皮肤交互清单与好感交互计数
    interaction_manifest: SkinInteractionManifest,
    affinity_score: i32,
    manifest_hit_counts: HashMap<String, u32>,

    // 跨视口帧求值缓存（同一渲染帧内主舞台 / Chat PiP / 悬浮桌宠复用求值结果，防双倍步进）
    last_eval_frame_id: u64,
    last_eval_frame: Option<Arc<EvaluatedFrame>>,

    // OpenGL 渲染器（GL 线程懒初始化）与两级错误状态：
    // - `gl_context_fatal_error`: GL 上下文 / 着色器编译等致命初始化失败（本会话永久禁用）
    // - `gl_doc_render_error`: 单模型渲染损坏错误（切回完好 `.soulrig` 时自动重置恢复 60fps GL）
    gl_renderer: Arc<Mutex<Option<SoulRigGlRenderer>>>,
    gl_context_fatal_error: Arc<Mutex<Option<String>>>,
    gl_doc_render_error: Arc<Mutex<Option<String>>>,

    // CPU 无头软光栅缓存（供无头测试与检验）
    cpu_rasterizer: Option<CpuRasterizer>,

    // 实时帧率平滑统计与相机微动
    fps_ema: f32,
    last_frame_instant: Option<Instant>,
}

impl SoulRigStageController {
    pub fn new(app_root: Option<&Path>, data_dir: Option<&Path>, has_gl: bool) -> Self {
        let (bg_tx, bg_rx) = mpsc::channel();
        let mut ctrl = Self {
            app_root: app_root.map(Path::to_path_buf),
            data_dir: data_dir.map(Path::to_path_buf),
            has_gl,
            repaint_ctx: Arc::new(Mutex::new(None)),
            bg_tx,
            bg_rx,
            enabled: false,
            discovered: Vec::new(),
            active_model_path: None,
            active_model_id: None,
            active_doc: None,
            active_format_version: String::new(),
            active_draft_unverified: false,
            active_legacy_v1: false,
            runtime: RigRuntime::default(),
            physics: PhysicsSolver::default(),
            behavior: BehaviorEngine::default(),
            motion_player: MotionPlayer::new(),
            current_action: Live2DAction::Idle,
            expr_cur: HashMap::new(),
            expr_target: HashMap::new(),
            pose_cur: HashMap::new(),
            pose_target: HashMap::new(),
            expr_transitioning: false,
            hotspot_impulse: HotspotImpulseState::default(),
            hotspot_toggle_sign: 1.0,
            butterfly_breeze_phase: 0.0,
            hand_gesture_slot: 0,
            hand_gesture_override: false,
            hand_l_fader: GestureCrossfader::new(0.0, 0.08),
            hand_r_fader: GestureCrossfader::new(0.0, 0.08),
            affective_target: AffectiveModulation::ZERO,
            affective_smooth: AffectiveModulation::ZERO,
            affective_nod_phase: 0.0,
            sse_lip_driving: false,
            lip_sync_session: None,
            lip_level_display: 0.0,
            sync_busy: false,
            tts_busy: false,
            pending_voice_line: None,
            last_status_note: None,
            interaction_manifest: SkinInteractionManifest::builtin_default(),
            affinity_score: 0,
            manifest_hit_counts: HashMap::new(),
            last_eval_frame_id: 0,
            last_eval_frame: None,
            gl_renderer: Arc::new(Mutex::new(None)),
            gl_context_fatal_error: Arc::new(Mutex::new(None)),
            gl_doc_render_error: Arc::new(Mutex::new(None)),
            cpu_rasterizer: None,
            fps_ema: 60.0,
            last_frame_instant: None,
        };
        ctrl.rescan_and_autoload();
        ctrl
    }

    pub fn attach_egui_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.repaint_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    /// 扫描所有候选目录的 `*.soulrig`；若尚未加载活体模型且发现有效模型，则自动设为默认活体模型。
    pub fn rescan_and_autoload(&mut self) {
        self.discovered =
            discover_soulrig_models(self.app_root.as_deref(), self.data_dir.as_deref());

        if self.active_doc.is_none() {
            let candidates = self.discovered.clone();
            for entry in candidates {
                if self.load_model_from_path(&entry.path).is_ok() {
                    self.enabled = true;
                    break;
                }
            }
        }
    }

    /// 严格发布级加载入口：仅接受通过独立 QA 与摘要校验的 `SOULRIG5` 容器，拒绝未验收草稿与无 QA 证据的旧 v1。
    #[allow(dead_code)]
    pub fn load_publishable_model_from_path(&mut self, path: &Path) -> Result<(), String> {
        self.load_model_from_path_with_policy(path, false)
    }

    /// 加载指定磁盘路径的 `.soulrig` 文件并安装到实时引擎（支持 `SOULRIG5` v5 发布/草稿与传统 `SOULRIG1` v1 双格式；
    /// 先经 `symlink_metadata` 拒绝符号链接并校验体积上限；若为未验收草稿则在状态提示明确标注）。
    pub fn load_model_from_path(&mut self, path: &Path) -> Result<(), String> {
        self.load_model_from_path_with_policy(path, true)
    }

    fn load_model_from_path_with_policy(
        &mut self,
        path: &Path,
        allow_draft_or_legacy: bool,
    ) -> Result<(), String> {
        let meta =
            fs::symlink_metadata(path).map_err(|e| format!("读取 .soulrig 文件元数据失败: {e}"))?;
        if meta.file_type().is_symlink() {
            return Err("安全限制：拒绝加载符号链接形式的 .soulrig 模型".to_string());
        }
        if !meta.is_file() {
            return Err("读取失败：目标路径不是普通文件".to_string());
        }
        if meta.len() == 0 {
            return Err("读取失败：.soulrig 模型文件为空".to_string());
        }
        if meta.len() > MAX_SOULRIG_DOWNLOAD_BYTES as u64 {
            return Err(format!(
                "安全限制：.soulrig 文件体积超过上限 ({} > {MAX_SOULRIG_DOWNLOAD_BYTES} 字节)",
                meta.len()
            ));
        }
        let raw = fs::read(path).map_err(|e| format!("读取 .soulrig 文件失败: {e}"))?;
        if raw.len() > MAX_SOULRIG_DOWNLOAD_BYTES {
            return Err(format!(
                "安全限制：.soulrig 文件体积超过上限 ({} > {MAX_SOULRIG_DOWNLOAD_BYTES} 字节)",
                raw.len()
            ));
        }
        let loaded = decode_soulrig_bytes_dual(&raw, allow_draft_or_legacy)
            .map_err(|e| format!("读取 .soulrig 模型失败: {e}"))?;
        let doc = loaded.document;
        let model_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(doc.id.as_str())
            .to_string();
        let display_name = doc.name.clone();
        self.active_format_version = loaded.format_version.clone();
        self.active_draft_unverified = loaded.draft_unverified;
        self.active_legacy_v1 = loaded.legacy_v1;
        self.install_document(doc, Some(path.to_path_buf()), Some(model_id));
        if loaded.draft_unverified {
            self.last_status_note = Some(format!(
                "已加载「{}」({} · 未验收草稿，仅供预览)",
                display_name, loaded.format_version
            ));
        } else if loaded.legacy_v1 {
            self.last_status_note = Some(format!(
                "已加载「{}」({} · 传统 v1 兼容)",
                display_name, loaded.format_version
            ));
        } else {
            self.last_status_note = Some(format!(
                "已加载发布级模型「{}」({})",
                display_name, loaded.format_version
            ));
        }
        self.interaction_manifest = SkinInteractionManifest::load_for_model(path);
        // SoulRig v4：加载模型后默认启动 BaseIdle 自然待机循环（严格保追视），不再跳过 free_idle！
        self.ensure_base_idle();
        if let Some(def_motion) = self.interaction_manifest.default_motion.clone() {
            if def_motion != "free_idle" {
                let _ = self.play_motion(&def_motion);
            }
        }
        if let Some(slot) = self.discovered.iter_mut().find(|m| m.path == path) {
            if !display_name.trim().is_empty() {
                slot.name = display_name;
            }
        }
        Ok(())
    }

    #[allow(dead_code)]
    pub fn active_format_version(&self) -> &str {
        &self.active_format_version
    }

    #[allow(dead_code)]
    pub fn is_active_draft_unverified(&self) -> bool {
        self.active_draft_unverified
    }

    /// 按需 CPU 光栅化当前活跃角色帧（仅在掩码指纹变更时调用，绝不每帧运行、零 GPU 读回），
    /// 返回 `(rgba, width, height)` 供桌宠 `AlphaHitMask` 构建真实角色像素轮廓。
    pub fn sample_active_alpha_rgba(
        &mut self,
        max_w: u32,
        max_h: u32,
    ) -> Option<(Vec<u8>, u32, u32)> {
        let doc = self.active_doc.as_ref()?.clone();
        let w = max_w.clamp(64, 512);
        let h = max_h.clamp(64, 512);
        let eval = self
            .last_eval_frame
            .as_ref()
            .map(|a| a.as_ref().clone())
            .unwrap_or_else(|| {
                let chains = self.physics.debug_chains(&doc);
                self.runtime.evaluate(&doc, chains)
            });
        if self.cpu_rasterizer.is_none() {
            let raster = CpuRasterizer::from_document(&doc).ok()?;
            self.cpu_rasterizer = Some(raster);
        }
        let raster = self.cpu_rasterizer.as_mut()?;
        let rgba = raster.render_rgba(&doc, &eval, w, h, None).ok()?;
        if rgba.len() == (w as usize) * (h as usize) * 4 {
            Some((rgba, w, h))
        } else {
            None
        }
    }

    /// 直接安装内存中的 `SoulRigDocument`（供工坊同步热重载与纯离线单元测试使用）。
    pub fn install_document(
        &mut self,
        doc: SoulRigDocument,
        path: Option<PathBuf>,
        model_id: Option<String>,
    ) {
        self.runtime = RigRuntime::from_document(&doc);
        self.physics = PhysicsSolver::from_document(&doc);
        let mut init_params = doc.default_param_map();
        self.physics.stabilize(&doc, &mut init_params);
        self.behavior = BehaviorEngine::new(doc.behavior.clone(), 0x50A1_716E_2026_1204);
        self.behavior.config.blink_enabled = true;
        self.behavior.config.breath_enabled = true;
        self.behavior.config.gaze_follow_enabled = true;

        self.expr_cur.clear();
        self.expr_target.clear();
        self.pose_cur.clear();
        self.pose_target.clear();
        let (base_expr, pose_delta, breath_period) = action_expression_targets(self.current_action);
        self.behavior.config.breath_period_sec = breath_period;
        for &(pid, val) in base_expr {
            let clamped = clamp_for_doc(&doc, pid, val);
            self.expr_cur.insert(pid.to_string(), clamped);
            self.expr_target.insert(pid.to_string(), clamped);
        }
        for &(pid, val) in pose_delta {
            let clamped = clamp_for_doc(&doc, pid, val);
            self.pose_cur.insert(pid.to_string(), clamped);
            self.pose_target.insert(pid.to_string(), clamped);
        }
        self.expr_transitioning = false;
        self.motion_player.stop(0.0);
        self.hand_gesture_slot = 0;
        self.hand_gesture_override = false;
        self.hand_l_fader = GestureCrossfader::new(0.0, 0.08);
        self.hand_r_fader = GestureCrossfader::new(0.0, 0.08);
        self.cpu_rasterizer = None;
        self.last_eval_frame = None;
        self.last_eval_frame_id = 0;
        // 切换/安装新模型时自动清除单模型渲染异常，确保切回完好 `.soulrig` 立即恢复 60fps GL 渲染
        if let Ok(mut doc_err) = self.gl_doc_render_error.lock() {
            *doc_err = None;
        }

        self.active_model_id = model_id.or_else(|| Some(doc.id.clone()));
        self.active_model_path = path;
        self.active_doc = Some(Arc::new(doc));
    }

    /// 在 `eframe::App::on_exit(Some(gl))` 中释放全部 OpenGL 着色器/VAO/VBO/FBO/纹理句柄，零显存泄漏。
    pub fn destroy_gl(&mut self, gl: &eframe::glow::Context) {
        if let Ok(mut guard) = self.gl_renderer.lock() {
            if let Some(renderer) = guard.take() {
                renderer.destroy(gl);
            }
        }
    }

    /// 提取内部 OpenGL 渲染器为延迟清理闭包（供 `soul-stage` 热切换 Actor 时安全在 GL 线程释放显存）。
    #[allow(dead_code)]
    pub fn take_gl_renderer_cleanup(
        &mut self,
    ) -> Option<Box<dyn FnOnce(&eframe::glow::Context) + Send + 'static>> {
        let renderer = self.gl_renderer.lock().ok()?.take()?;
        Some(Box::new(move |gl: &eframe::glow::Context| {
            renderer.destroy(gl);
        }))
    }

    /// 估算当前已上传或待上传的 OpenGL 纹理显存占用字节数。
    #[allow(dead_code)]
    pub fn estimated_vram_bytes(&self) -> u64 {
        if let Ok(guard) = self.gl_renderer.lock() {
            if let Some(renderer) = guard.as_ref() {
                let actual = renderer.estimated_vram_bytes();
                if actual > 0 {
                    return actual;
                }
            }
        }
        let Some(doc) = self.active_doc.as_ref() else {
            return 0;
        };
        doc.textures
            .iter()
            .filter(|t| !t.png_bytes.is_empty())
            .map(|t| {
                studio_rig::gl_renderer::estimate_rgba8_mipmapped_vram_bytes(
                    t.width.max(1),
                    t.height.max(1),
                )
            })
            .sum()
    }

    /// 停止本地 PCM 语音播放并归零释放嘴部控制权。
    pub fn stop_audio(&mut self) {
        if let Some(mut sess) = self.lip_sync_session.take() {
            sess.stop();
        }
        self.behavior.stop_lip_sync();
        self.sse_lip_driving = false;
        self.lip_level_display = 0.0;
    }

    /// 当舞台当前处于 36 切片回退态而用户点击「试声对口型」时，独立推进 PCM 时间窗并把口型振幅同步到 `Live2DState`。
    pub fn tick_voice_only(&mut self, live2d_state: &mut Live2DState, dt_raw: f32) {
        let dt = dt_raw.clamp(0.001, 0.05);
        let mut finished = false;
        if let Some(sess) = &self.lip_sync_session {
            let elapsed_ms = sess.elapsed_ms();
            if let Some(window) = sess.sample_window_at(elapsed_ms) {
                let level = self.behavior.drive_lip_sync_from_pcm_f32(window);
                let speed = if level > self.lip_level_display {
                    24.0
                } else {
                    12.0
                };
                let alpha = 1.0 - (-speed * dt).exp();
                self.lip_level_display += (level - self.lip_level_display) * alpha;
                live2d_state.mouth_val = live2d_state.mouth_val.max(self.lip_level_display);
            } else if sess.is_audio_active() {
                // 底层声卡尾音缓冲仍在播放：仅平滑闭嘴，绝不提前 drop 播放句柄截断尾音
                self.behavior.set_lip_sync_level(0.0);
                self.lip_level_display *= (-12.0 * dt).exp();
                if self.lip_level_display < 0.002 {
                    self.lip_level_display = 0.0;
                }
            } else {
                self.behavior.stop_lip_sync();
                finished = true;
            }
        } else {
            self.lip_level_display *= (-12.0 * dt).exp();
            if self.lip_level_display < 0.002 {
                self.lip_level_display = 0.0;
            }
        }
        if finished {
            self.lip_sync_session = None;
            self.lip_level_display = 0.0;
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled && self.active_doc.is_none() {
            self.rescan_and_autoload();
        }
        self.enabled = enabled && self.active_doc.is_some();
        if !self.enabled {
            self.motion_player.stop(0.0);
        }
    }

    pub fn has_document(&self) -> bool {
        self.active_doc.is_some()
    }

    pub fn has_gl_error(&self) -> bool {
        let fatal = self
            .gl_context_fatal_error
            .lock()
            .ok()
            .is_some_and(|e| e.is_some());
        let doc_err = self
            .gl_doc_render_error
            .lock()
            .ok()
            .is_some_and(|e| e.is_some());
        fatal || doc_err
    }

    pub fn gl_error_message(&self) -> Option<String> {
        if let Ok(e) = self.gl_context_fatal_error.lock() {
            if let Some(msg) = e.as_ref() {
                return Some(msg.clone());
            }
        }
        self.gl_doc_render_error.lock().ok().and_then(|e| e.clone())
    }

    /// 当且仅当用户开启活体、已加载有效 `.soulrig`、且存在健康 OpenGL 上下文时启用实时骨骼渲染；
    /// 否则 100% 优雅回退至原有 36 切片 PNG 渲染器（含 `--self-check` 无头模式）。
    pub fn is_render_active(&self) -> bool {
        self.enabled && self.active_doc.is_some() && self.has_gl && !self.has_gl_error()
    }

    pub fn discovered_models(&self) -> &[SoulRigModelEntry] {
        &self.discovered
    }

    pub fn active_model_path(&self) -> Option<&Path> {
        self.active_model_path.as_deref()
    }

    pub fn active_summary(&self) -> Option<SoulRigActiveSummary> {
        let doc = self.active_doc.as_ref()?;
        Some(SoulRigActiveSummary {
            name: doc.name.clone(),
            mesh_count: doc.meshes.len(),
            physics_count: doc.physics_groups.len(),
            fps_ema: self.fps_ema,
        })
    }

    pub fn is_sync_busy(&self) -> bool {
        self.sync_busy
    }

    pub fn is_tts_busy(&self) -> bool {
        self.tts_busy
    }

    pub fn is_voice_playing(&self) -> bool {
        self.lip_sync_session.is_some()
    }

    pub fn lip_level(&self) -> f32 {
        self.lip_level_display
    }

    #[allow(dead_code)]
    pub fn last_status_note(&self) -> Option<&str> {
        self.last_status_note.as_deref()
    }

    /// 判断当前是否需要 60fps(16ms) 高刷（口型同步 / 3D 动作编舞 / 表情平滑过渡 / 手势过渡 / 热点风力脉冲 / 蝶讯风暴）。
    #[allow(dead_code)]
    pub fn needs_60fps(&self) -> bool {
        if self.lip_sync_session.is_some() {
            return true;
        }
        self.is_render_active()
            && (self.expr_transitioning
                || self.motion_player.is_playing()
                || self.is_hand_gesture_transitioning()
                || self.affective_smooth.is_active()
                || self.hotspot_impulse.is_active()
                || self.sse_lip_driving
                || self.current_action == Live2DAction::Butterfly)
    }

    /// 悬浮桌宠专用活跃度判断（区别“仅自然待机微呼吸”与“主动 3D 表演/口型/交互”），避免桌宠静止时空转 60fps GPU。
    pub fn needs_floating_60fps(&self) -> bool {
        if self.lip_sync_session.is_some() {
            return true;
        }
        self.is_render_active()
            && (self.expr_transitioning
                || self.is_gesture_motion_playing()
                || self.is_hand_gesture_transitioning()
                || self.hotspot_impulse.is_active()
                || self.sse_lip_driving
                || self.current_action == Live2DAction::Butterfly)
    }

    /// 在第 0 层 `BaseIdle` 启动自然呼吸待机循环（严格放行鼠标追视与基础呼吸，绝不覆盖用户注视）。
    pub fn ensure_base_idle(&mut self) {
        if self
            .motion_player
            .is_layer_playing(MotionLayerSlot::BaseIdle)
        {
            return;
        }
        if let Some(clip) = find_builtin_motion("free_idle") {
            self.motion_player.play_on_layer(
                MotionLayerSlot::BaseIdle,
                clip,
                0.35,
                ChannelMask::GESTURE_PRESERVE_GAZE,
                MotionBlendMode::Additive,
                0.72,
            );
        }
    }

    /// 触发 SoulRig v4 内置 13 套 3D 编舞动作（使用 5 层混合器 + `ChannelMask::GESTURE_PRESERVE_GAZE`，播任何动作都不吞噬鼠标追视！）。
    pub fn play_motion(&mut self, motion_id: &str) -> bool {
        let Some(clip) = find_builtin_motion(motion_id) else {
            return false;
        };
        if motion_id == "free_idle" {
            self.motion_player
                .stop_layer(MotionLayerSlot::GestureAction, 0.0);
            self.motion_player.play_on_layer(
                MotionLayerSlot::BaseIdle,
                clip,
                0.30,
                ChannelMask::GESTURE_PRESERVE_GAZE,
                MotionBlendMode::Additive,
                0.72,
            );
        } else {
            self.motion_player.play_masked(
                clip,
                0.22,
                ChannelMask::GESTURE_PRESERVE_GAZE,
                MotionBlendMode::Blend,
            );
        }
        true
    }

    /// 平滑淡出停止当前 3D 动作并交还自然追视与表情控制权。
    #[allow(dead_code)]
    pub fn stop_motion(&mut self) {
        self.motion_player.stop(0.22);
    }

    /// 仅淡出停止主表演层 `GestureAction`，保留底层 `BaseIdle` 自然待机循环。
    #[allow(dead_code)]
    pub fn stop_gesture_motion(&mut self) {
        self.motion_player
            .stop_layer(MotionLayerSlot::GestureAction, 0.22);
    }

    #[allow(dead_code)]
    pub fn active_motion_id(&self) -> Option<&str> {
        self.motion_player.active_clip_id()
    }

    #[allow(dead_code)]
    pub fn is_motion_playing(&self) -> bool {
        self.motion_player.is_playing()
    }

    pub fn is_gesture_motion_playing(&self) -> bool {
        self.motion_player
            .is_layer_playing(MotionLayerSlot::GestureAction)
    }

    #[allow(dead_code)]
    pub fn is_base_idle_playing(&self) -> bool {
        self.motion_player
            .is_layer_playing(MotionLayerSlot::BaseIdle)
    }

    /// 切换 SoulRig v4 6 套互斥手势槽（`0=自然 / 1=挥手 / 2=比心 / 3=握拳 / 4=指点 / 5=托腮`），
    /// 驱动 `ParamHandLGesture / ParamHandRGesture` 并附带 80ms 弹性挤压拉伸与腕部微扭转过渡。
    pub fn set_hand_gesture(&mut self, slot: u8) {
        let clamped = slot.min(5);
        self.hand_gesture_slot = clamped;
        self.hand_gesture_override = true;
        self.hand_l_fader.set_target_slot(clamped as f32);
        self.hand_r_fader.set_target_slot(clamped as f32);
    }

    pub fn current_hand_gesture(&self) -> u8 {
        self.hand_gesture_slot
    }

    pub fn is_hand_gesture_transitioning(&self) -> bool {
        self.hand_l_fader.is_transitioning() || self.hand_r_fader.is_transitioning()
    }

    /// 接收 `AffectiveDirector` 每帧声画连续调制参数（视线偏置 / 朗读微点头 / 红晕 / 笑眼）。
    pub fn set_affective_modulation(&mut self, modulation: AffectiveModulation) {
        self.affective_target = modulation;
    }

    pub fn interaction_manifest(&self) -> &SkinInteractionManifest {
        &self.interaction_manifest
    }

    #[allow(dead_code)]
    pub fn set_interaction_manifest(&mut self, manifest: SkinInteractionManifest) {
        self.interaction_manifest = manifest;
    }

    #[allow(dead_code)]
    pub fn affinity_score(&self) -> i32 {
        self.affinity_score
    }

    #[allow(dead_code)]
    pub fn active_doc_arc(&self) -> Option<Arc<SoulRigDocument>> {
        self.active_doc.as_ref().map(Arc::clone)
    }

    pub fn latest_evaluated_frame(&self) -> Option<(Arc<SoulRigDocument>, Arc<EvaluatedFrame>)> {
        let doc = self.active_doc.as_ref().map(Arc::clone)?;
        let eval = self.last_eval_frame.as_ref().map(Arc::clone)?;
        Some((doc, eval))
    }

    /// 基于 `SkinInteractionManifest` 对归一化坐标 `(nx, ny)` 执行数据驱动触控交互，
    /// 自动播放对应 3D 动作、施加物理风力脉冲并轮换返回轻语反馈。
    pub fn interact_manifest_at(&mut self, nx: f32, ny: f32) -> Option<SkinInteractionOutcome> {
        let region = self.interaction_manifest.hit_test(nx, ny)?.clone();
        let hit_n = self
            .manifest_hit_counts
            .entry(region.id.clone())
            .and_modify(|c| *c = c.saturating_add(1))
            .or_insert(1);
        let hit_count = *hit_n;

        // 对内置标准区域保留灵动交替动作，同时严格尊重外部 manifest 自定义的 motion_id
        let effective_motion =
            if region.id == "head_pat" && region.motion_id == "shy_fidget" && hit_count % 2 == 0 {
                "happy_cheer".to_string()
            } else if region.id == "shoulder_tap"
                && region.motion_id == "wave_hello"
                && hit_count % 2 == 0
            {
                "bow_greet".to_string()
            } else {
                region.motion_id.clone()
            };

        self.hotspot_toggle_sign = -self.hotspot_toggle_sign;
        match region.id.as_str() {
            "hairpin_butterfly" => {
                self.hotspot_impulse
                    .trigger(HotspotZone::HairpinButterfly, self.hotspot_toggle_sign);
            }
            "head_pat" | "cheek_poke" => {
                self.behavior.trigger_blink();
                self.hotspot_impulse
                    .trigger(HotspotZone::HeadPat, self.hotspot_toggle_sign);
            }
            _ => {
                self.hotspot_impulse
                    .trigger(HotspotZone::Body, self.hotspot_toggle_sign);
            }
        }
        let _ = self.play_motion(&effective_motion);

        self.affinity_score = self.affinity_score.saturating_add(region.affinity_delta);
        let whisper = if region.whispers.is_empty() {
            format!("{} 互动响应中！", region.label)
        } else {
            let idx = ((hit_count as usize).saturating_sub(1)) % region.whispers.len();
            region.whispers[idx].clone()
        };

        Some(SkinInteractionOutcome {
            region_id: region.id,
            label: region.label,
            motion_id: effective_motion,
            whisper,
            affinity_delta: region.affinity_delta,
            total_affinity: self.affinity_score,
        })
    }

    /// 跨视口共享求值：同一帧 `frame_id` 内仅步进一次物理/行为/编舞并缓存结果，供主舞台、Chat PiP 与悬浮桌宠共享 60fps 帧。
    pub fn evaluate_frame_shared(
        &mut self,
        frame_id: u64,
        live2d_state: &Live2DState,
        dt: f32,
    ) -> Option<(Arc<SoulRigDocument>, Arc<EvaluatedFrame>)> {
        let doc = self.active_doc.as_ref().map(Arc::clone)?;
        if frame_id != 0 && self.last_eval_frame_id == frame_id {
            if let Some(cached) = self.last_eval_frame.as_ref() {
                return Some((doc, Arc::clone(cached)));
            }
        }
        let evaluated = Arc::new(self.step_and_evaluate(live2d_state, dt)?);
        self.last_eval_frame_id = frame_id;
        self.last_eval_frame = Some(Arc::clone(&evaluated));
        Some((doc, evaluated))
    }

    /// 在指定紧凑矩形内以 60fps OpenGL 渲染活体（专为 Chat 右侧伴随 PiP 画中画设计，同上下文零冲突）。
    pub fn paint_gl_pip(
        &mut self,
        painter: &Painter,
        frame_id: u64,
        clip_rect: Rect,
        draw_rect: Rect,
        live2d_state: &Live2DState,
        dt: f32,
    ) -> bool {
        if !self.is_render_active() {
            return false;
        }
        let Some((doc_arc, eval_arc)) = self.evaluate_frame_shared(frame_id, live2d_state, dt)
        else {
            return false;
        };
        let callback_rect = draw_rect.intersect(clip_rect);
        if callback_rect.width() < 8.0 || callback_rect.height() < 8.0 {
            return false;
        }

        let cw = doc_arc.canvas.width.max(1) as f32;
        let ch = doc_arc.canvas.height.max(1) as f32;
        let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
        let target_scale = (draw_rect.width() / cw).min(draw_rect.height() / ch);
        // 轻微聚焦半身/面部构图，让 PiP 画中画清晰突出表情与口型
        let zoom = if fit_scale > 1e-5 {
            ((target_scale / fit_scale) * 1.18).clamp(0.1, 16.0)
        } else {
            1.18
        };
        let offset = draw_rect.center() - callback_rect.center();
        let pan_logical = [
            offset.x,
            offset.y + draw_rect.height() * 0.10 - live2d_state.bounce * 4.0,
        ];
        let ambient = ambient_light_for_palette(&active_palette(), true);

        let renderer_arc = Arc::clone(&self.gl_renderer);
        let fatal_err_arc = Arc::clone(&self.gl_context_fatal_error);
        let doc_err_arc = Arc::clone(&self.gl_doc_render_error);
        let state_25d =
            Render25DState::from_params(desktop_material_25d_config(), &self.runtime.params);

        let callback = egui::PaintCallback {
            rect: callback_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    if vp.width_px <= 0 || vp.height_px <= 0 {
                        return;
                    }
                    let Ok(mut guard) = renderer_arc.lock() else {
                        return;
                    };
                    if guard.is_none() {
                        match SoulRigGlRenderer::new(gl) {
                            Ok(renderer) => *guard = Some(renderer),
                            Err(err) => {
                                if let Ok(mut e) = fatal_err_arc.lock() {
                                    *e = Some(format!("SoulRig GL 初始化失败: {err}"));
                                }
                                return;
                            }
                        }
                    }
                    if let Some(renderer) = guard.as_mut() {
                        let gl_vp = GlViewport {
                            x: vp.left_px,
                            y: vp.from_bottom_px,
                            width: vp.width_px,
                            height: vp.height_px,
                        };
                        let pan_px = [
                            pan_logical[0] * info.pixels_per_point,
                            pan_logical[1] * info.pixels_per_point,
                        ];
                        if let Err(err) = renderer.render_with_25d(
                            gl,
                            &doc_arc,
                            &eval_arc,
                            gl_vp,
                            pan_px,
                            zoom,
                            DebugOverlayOptions::default(),
                            ambient,
                            &state_25d,
                        ) {
                            if let Ok(mut e) = doc_err_arc.lock() {
                                *e = Some(format!("SoulRig GL 渲染异常: {err}"));
                            }
                        }
                    }
                },
            )),
        };

        painter.add(callback);
        true
    }

    /// 切换 7 态 `Live2DAction` 目标表情（先按模型参数区间 clamp 目标值，绝不永不收敛）。
    pub fn set_action(&mut self, action: Live2DAction) {
        if self.current_action == action && !self.expr_target.is_empty() {
            return;
        }
        self.current_action = action;
        let (base_expr, pose_delta, breath_period) = action_expression_targets(action);
        self.behavior.config.breath_period_sec = breath_period;

        if let Some(doc) = &self.active_doc {
            for &(pid, val) in base_expr {
                let clamped = clamp_for_doc(doc, pid, val);
                self.expr_target.insert(pid.to_string(), clamped);
                self.expr_cur
                    .entry(pid.to_string())
                    .or_insert_with(|| doc.parameter_def(pid).map(|p| p.default).unwrap_or(0.0));
            }
            for &(pid, val) in pose_delta {
                let clamped = clamp_for_doc(doc, pid, val);
                self.pose_target.insert(pid.to_string(), clamped);
                self.pose_cur.entry(pid.to_string()).or_insert(0.0);
            }
            self.expr_transitioning = true;
        }
    }

    /// 响应摸头 / 碰晶蝶发饰 / 轻点身体热点，注入风力与头动瞬态物理脉冲，并联动 3D 编舞微动作。
    pub fn trigger_hotspot(&mut self, zone: HotspotZone) {
        self.hotspot_toggle_sign = -self.hotspot_toggle_sign;
        self.hotspot_impulse.trigger(zone, self.hotspot_toggle_sign);
        match zone {
            HotspotZone::HeadPat => {
                self.behavior.trigger_blink();
                let _ = self.play_motion("shy_fidget");
            }
            HotspotZone::HairpinButterfly => {
                let _ = self.play_motion("butterfly_twirl");
            }
            HotspotZone::Body => {
                let _ = self.play_motion("wave_hello");
            }
        }
    }

    /// 后台线程从本机 Creative Studio Core 一键同步最新 `.soulrig` 活体模型并原子落盘热重载。
    pub fn start_studio_sync(&mut self) -> Result<(), String> {
        if self.sync_busy {
            return Ok(());
        }
        let origin = resolve_studio_origin()?;
        let save_dir = resolve_soulrig_save_dir(self.app_root.as_deref(), self.data_dir.as_deref());
        let tx = self.bg_tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.sync_busy = true;
        self.last_status_note = Some("正在从 Creative Studio 同步最新活体模型…".to_string());

        thread::Builder::new()
            .name("agentsoul-rig-sync".to_string())
            .spawn(move || {
                let res = sync_latest_from_studio_blocking(&origin, &save_dir);
                let _ = tx.send(StageBgEvent::StudioSyncFinished(res));
                if let Ok(guard) = repaint.lock() {
                    if let Some(ctx) = guard.as_ref() {
                        crate::frame_scheduler::request_repaint_if_visible(ctx);
                    }
                }
            })
            .map_err(|e| {
                self.sync_busy = false;
                format!("启动工坊同步线程失败: {e}")
            })?;
        Ok(())
    }

    /// 后台线程请求本机 `:8899/v1/audio/speech`（30s 超时，严格回环校验）播放原声并驱动实时 PCM 口型。
    pub fn start_voice_test(&mut self, text: Option<&str>) -> Result<(), String> {
        if self.tts_busy {
            return Ok(());
        }
        let origin = resolve_tts_origin()?;
        let line = text
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_VOICE_TEST_LINE)
            .to_string();
        let tx = self.bg_tx.clone();
        let repaint = Arc::clone(&self.repaint_ctx);
        self.tts_busy = true;
        self.pending_voice_line = Some(line.clone());
        self.last_status_note = Some("正在请求本机语音服务合成试听…".to_string());

        thread::Builder::new()
            .name("agentsoul-tts-test".to_string())
            .spawn(move || {
                let res = fetch_local_tts_wav_blocking(&origin, &line);
                let _ = tx.send(StageBgEvent::VoiceTestFinished(res));
                if let Ok(guard) = repaint.lock() {
                    if let Some(ctx) = guard.as_ref() {
                        crate::frame_scheduler::request_repaint_if_visible(ctx);
                    }
                }
            })
            .map_err(|e| {
                self.tts_busy = false;
                format!("启动试声线程失败: {e}")
            })?;
        Ok(())
    }

    /// 消费后台线程同步与 TTS 事件；返回可选 `(提示文本, 是否成功)` 供主窗 Toast 反馈。
    pub fn poll(&mut self, live2d_state: &mut Live2DState) -> Option<(String, bool)> {
        let mut toast: Option<(String, bool)> = None;
        while let Ok(ev) = self.bg_rx.try_recv() {
            match ev {
                StageBgEvent::StudioSyncFinished(res) => {
                    self.sync_busy = false;
                    match res {
                        Ok(payload) => {
                            let name = payload.doc.name.clone();
                            let meshes = payload.doc.meshes.len();
                            let phys = payload.doc.physics_groups.len();
                            let kb = (payload.byte_len as f64) / 1024.0;
                            let stem = payload
                                .saved_path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("soulrig")
                                .to_string();
                            self.active_format_version = payload.format_version.clone();
                            self.active_draft_unverified = payload.draft_unverified;
                            self.active_legacy_v1 = payload.legacy_v1;
                            self.install_document(
                                payload.doc,
                                Some(payload.saved_path.clone()),
                                Some(stem),
                            );
                            self.ensure_base_idle();
                            self.discovered = discover_soulrig_models(
                                self.app_root.as_deref(),
                                self.data_dir.as_deref(),
                            );
                            if let Some(slot) = self
                                .discovered
                                .iter_mut()
                                .find(|m| m.path == payload.saved_path)
                            {
                                slot.name = name.clone();
                            }
                            self.enabled = true;
                            let tag = if payload.draft_unverified {
                                " [未验收草稿]"
                            } else if payload.legacy_v1 {
                                " [v1 兼容]"
                            } else {
                                " [v5 发布级]"
                            };
                            let msg = format!(
                                "已同步活体「{name}」{tag} ({meshes} 网格 / {phys} 物理组, {kb:.0} KB)"
                            );
                            self.last_status_note = Some(msg.clone());
                            live2d_state.speak("最新骨骼活体已热重载就位！", 3.4);
                            toast = Some((msg, true));
                        }
                        Err(err) => {
                            let msg = format!("工坊活体同步失败: {err}");
                            self.last_status_note = Some(msg.clone());
                            toast = Some((msg, false));
                        }
                    }
                }
                StageBgEvent::VoiceTestFinished(res) => {
                    self.tts_busy = false;
                    match res {
                        Ok(audio) => {
                            self.stop_audio();
                            let duration_ms = audio.duration_ms;
                            let player = PcmPlaybackHandle::spawn(
                                audio.sample_rate,
                                audio.channels,
                                audio.pcm_i16,
                                duration_ms,
                                Arc::clone(&self.repaint_ctx),
                            );
                            self.lip_sync_session = Some(LipSyncSession {
                                mono_f32: audio.mono_f32,
                                sample_rate: audio.sample_rate,
                                duration_ms,
                                started_at: Instant::now(),
                                audio_player: Some(player),
                            });
                            if !live2d_state.streaming_speaking {
                                live2d_state.talk_until = 0.0;
                                live2d_state.mouth_val = 0.0;
                            }
                            let sec = duration_ms as f32 / 1000.0;
                            let msg = format!("原声朗读开始 ({sec:.1} 秒)，实时 PCM 对口型中");
                            self.last_status_note = Some(msg.clone());
                            let spoken_line = self
                                .pending_voice_line
                                .take()
                                .filter(|s| !s.trim().is_empty())
                                .unwrap_or_else(|| DEFAULT_VOICE_TEST_LINE.to_string());
                            live2d_state.show_bubble_silent(spoken_line, sec.max(2.6));
                            toast = Some((msg, true));
                        }
                        Err(err) => {
                            self.pending_voice_line = None;
                            let msg = format!("语音朗读失败: {err}");
                            self.last_status_note = Some(msg.clone());
                            live2d_state.show_bubble_silent(
                                "本机语音服务未响应，请先启动 :8899 TTS 服务。",
                                3.8,
                            );
                            toast = Some((msg, false));
                        }
                    }
                }
            }
        }
        // 每帧检查并回收已播完的语音会话（即使用户切离 Live2D 舞台也可及时释放句柄与口型控制权）
        if let Some(sess) = &self.lip_sync_session {
            if sess.is_finished() {
                self.lip_sync_session = None;
                self.behavior.stop_lip_sync();
                self.lip_level_display = 0.0;
            }
        }
        toast
    }

    /// 按帧推进表情插值、鼠标追视、双通道口型与摆锤物理，输出本帧 `EvaluatedFrame`。
    pub fn step_and_evaluate(
        &mut self,
        live2d_state: &Live2DState,
        dt_raw: f32,
    ) -> Option<EvaluatedFrame> {
        let now = Instant::now();
        let real_dt = self
            .last_frame_instant
            .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
            .unwrap_or(1.0 / 60.0);
        self.last_frame_instant = Some(now);
        if real_dt > 0.0005 && real_dt < 0.5 {
            let inst = (1.0 / real_dt).clamp(1.0, 240.0);
            self.fps_ema = self.fps_ema * 0.90 + inst * 0.10;
        }

        let dt = dt_raw.clamp(0.001, 0.05);
        self.set_action(live2d_state.action);
        let doc = self.active_doc.as_ref()?.clone();

        // 1. 7 态表情与姿态增量平滑插值（严格按模型参数区间先 clamp 目标值，有限步必收敛）
        if self.expr_transitioning {
            let k = 1.0 - (-8.5 * dt).exp();
            let mut max_diff = 0.0_f32;
            for (pid, &raw_target) in &self.expr_target {
                let target = clamp_for_doc(&doc, pid, raw_target);
                let cur =
                    self.expr_cur.get(pid).copied().unwrap_or_else(|| {
                        doc.parameter_def(pid).map(|p| p.default).unwrap_or(0.0)
                    });
                let next = clamp_for_doc(&doc, pid, cur + (target - cur) * k);
                max_diff = max_diff.max((target - next).abs());
                self.expr_cur.insert(pid.clone(), next);
            }
            for (pid, &raw_target) in &self.pose_target {
                let target = clamp_for_doc(&doc, pid, raw_target);
                let cur = self.pose_cur.get(pid).copied().unwrap_or(0.0);
                let next = clamp_for_doc(&doc, pid, cur + (target - cur) * k);
                max_diff = max_diff.max((target - next).abs());
                self.pose_cur.insert(pid.clone(), next);
            }
            if max_diff < 0.003 {
                for (pid, &raw_target) in &self.expr_target {
                    self.expr_cur
                        .insert(pid.clone(), clamp_for_doc(&doc, pid, raw_target));
                }
                for (pid, &raw_target) in &self.pose_target {
                    self.pose_cur
                        .insert(pid.clone(), clamp_for_doc(&doc, pid, raw_target));
                }
                self.expr_transitioning = false;
            }
        }

        // 1b. 平滑推进 AffectiveDirector 连续声画调制
        let aff_k = 1.0 - (-7.5 * dt).exp();
        self.affective_smooth.gaze_bias[0] +=
            (self.affective_target.gaze_bias[0] - self.affective_smooth.gaze_bias[0]) * aff_k;
        self.affective_smooth.gaze_bias[1] +=
            (self.affective_target.gaze_bias[1] - self.affective_smooth.gaze_bias[1]) * aff_k;
        self.affective_smooth.nod_intensity +=
            (self.affective_target.nod_intensity - self.affective_smooth.nod_intensity) * aff_k;
        self.affective_smooth.blush_boost +=
            (self.affective_target.blush_boost - self.affective_smooth.blush_boost) * aff_k;
        self.affective_smooth.smile_boost +=
            (self.affective_target.smile_boost - self.affective_smooth.smile_boost) * aff_k;
        if self.affective_smooth.nod_intensity > 0.01 {
            self.affective_nod_phase += dt * 3.4;
        }

        // 2. 鼠标平滑追视 + Affective 视线偏置（live2d.rs Y 向下为正；BehaviorEngine Y 向上为正 -> 取反映射）
        let gaze_x = (live2d_state.look_x + self.affective_smooth.gaze_bias[0]).clamp(-1.0, 1.0);
        let gaze_y = (-live2d_state.look_y + self.affective_smooth.gaze_bias[1]).clamp(-1.0, 1.0);
        self.behavior.set_look_target(gaze_x, gaze_y);

        // 3. 双通道口型同步：通道 B（真实 PCM WAV）优先；否则通道 A（SSE 对话 / 舞台台词）
        let mut pcm_finished = false;
        if let Some(sess) = &self.lip_sync_session {
            self.sse_lip_driving = false;
            let elapsed_ms = sess.elapsed_ms();
            if let Some(window) = sess.sample_window_at(elapsed_ms) {
                self.behavior.drive_lip_sync_from_pcm_f32(window);
            } else if sess.is_audio_active() {
                // 声卡尾音缓冲仍在播放，仅平滑闭嘴，绝不提前 drop 播放句柄截断尾音
                self.behavior.set_lip_sync_level(0.0);
            } else {
                self.behavior.stop_lip_sync();
                pcm_finished = true;
            }
        } else {
            let sse_active = live2d_state.streaming_speaking || live2d_state.mouth_val > 0.015;
            if sse_active {
                self.behavior
                    .set_lip_sync_level(live2d_state.mouth_val.clamp(0.0, 1.0));
                self.sse_lip_driving = true;
            } else if self.sse_lip_driving {
                self.behavior.stop_lip_sync();
                self.sse_lip_driving = false;
            }
        }
        if pcm_finished {
            self.lip_sync_session = None;
        }

        // 4. 热点瞬态物理脉冲与蝶讯微风
        let (imp_wx, imp_wy, imp_dx, imp_dy, imp_dz, imp_dbz, imp_shy) =
            self.hotspot_impulse.step(dt);
        self.butterfly_breeze_phase += dt;
        let action_wind_x = if self.current_action == Live2DAction::Butterfly
            || live2d_state.elapsed < live2d_state.butterfly_storm_until
        {
            0.35 + 0.30 * (self.butterfly_breeze_phase * 2.4).sin()
        } else {
            0.05 * (self.butterfly_breeze_phase * 0.9).sin()
        };
        self.physics.set_wind(action_wind_x + imp_wx, imp_wy);

        // 5. 分层合成帧参数：先基础表情 -> 自然行为(眨眼/呼吸/追视/口型) -> 叠加姿态偏移与热点脉冲 -> 摆锤物理
        let mut frame_params = doc.default_param_map();
        for (pid, &val) in &self.expr_cur {
            frame_params.insert(pid.clone(), clamp_for_doc(&doc, pid, val));
        }

        // 热点害羞微笑温柔叠加（作用于眼开度与微笑弧，在眨眼之前写入以便眨眼自然衔接）
        if imp_shy > 0.01 {
            let eye_cap = 1.0 - 0.30 * imp_shy;
            for pid in [PARAM_EYE_L_OPEN, PARAM_EYE_R_OPEN] {
                let cur = frame_params.get(pid).copied().unwrap_or(1.0);
                frame_params.insert(pid.to_string(), clamp_for_doc(&doc, pid, cur.min(eye_cap)));
            }
            let cur_form = frame_params.get(PARAM_MOUTH_FORM).copied().unwrap_or(0.0);
            let shy_form = cur_form + (0.94 - cur_form) * imp_shy;
            frame_params.insert(
                PARAM_MOUTH_FORM.to_string(),
                clamp_for_doc(&doc, PARAM_MOUTH_FORM, shy_form),
            );
            for pid in [PARAM_BROW_L_Y, PARAM_BROW_R_Y] {
                let cur_b = frame_params.get(pid).copied().unwrap_or(0.0);
                frame_params.insert(
                    pid.to_string(),
                    clamp_for_doc(&doc, pid, cur_b + 0.28 * imp_shy),
                );
            }
            for (pid, target_v) in [
                (PARAM_CHEEK_BLUSH, 0.72 * imp_shy),
                (PARAM_EYE_L_SMILE, 0.68 * imp_shy),
                (PARAM_EYE_R_SMILE, 0.68 * imp_shy),
            ] {
                if doc.parameter_def(pid).is_some() {
                    let cur_v = frame_params.get(pid).copied().unwrap_or(0.0);
                    frame_params.insert(
                        pid.to_string(),
                        clamp_for_doc(&doc, pid, cur_v.max(target_v)),
                    );
                }
            }
        }

        self.behavior.update(&doc, &mut frame_params, dt);

        // 在追视输出之上叠加 7 态姿态偏移与热点头动脉冲（全部经模型区间 clamp）
        let add_delta = |params: &mut HashMap<String, f32>, pid: &str, delta: f32| {
            if delta.abs() <= 1e-5 {
                return;
            }
            let base = params
                .get(pid)
                .copied()
                .or_else(|| doc.parameter_def(pid).map(|p| p.default))
                .unwrap_or(0.0);
            params.insert(pid.to_string(), clamp_for_doc(&doc, pid, base + delta));
        };
        for (pid, &delta) in &self.pose_cur {
            add_delta(&mut frame_params, pid, delta);
        }
        add_delta(&mut frame_params, PARAM_ANGLE_X, imp_dx);
        let nod_dy = if self.affective_smooth.nod_intensity > 0.01 {
            self.affective_smooth.nod_intensity * 3.6 * self.affective_nod_phase.sin()
        } else {
            0.0
        };
        add_delta(&mut frame_params, PARAM_ANGLE_Y, imp_dy + nod_dy);
        add_delta(&mut frame_params, PARAM_ANGLE_Z, imp_dz);
        add_delta(&mut frame_params, PARAM_BODY_ANGLE_Z, imp_dbz);

        // 5a. 叠加 AffectiveDirector 的柔和红晕与笑眼（绝不覆盖硬表情，仅温和取最大值）
        if self.affective_smooth.blush_boost > 0.01
            && doc.parameter_def(PARAM_CHEEK_BLUSH).is_some()
        {
            let cur_b = frame_params.get(PARAM_CHEEK_BLUSH).copied().unwrap_or(0.0);
            frame_params.insert(
                PARAM_CHEEK_BLUSH.to_string(),
                clamp_for_doc(
                    &doc,
                    PARAM_CHEEK_BLUSH,
                    cur_b.max(self.affective_smooth.blush_boost),
                ),
            );
        }
        if self.affective_smooth.smile_boost > 0.01 {
            for pid in [PARAM_EYE_L_SMILE, PARAM_EYE_R_SMILE] {
                if doc.parameter_def(pid).is_some() {
                    let cur_s = frame_params.get(pid).copied().unwrap_or(0.0);
                    frame_params.insert(
                        pid.to_string(),
                        clamp_for_doc(&doc, pid, cur_s.max(self.affective_smooth.smile_boost)),
                    );
                }
            }
        }

        // 5b. 叠加 SoulRig v4 5 层动作混合器（ChannelMask::GESTURE_PRESERVE_GAZE 严保鼠标追视与呼吸），
        //     仅在真声/SSE 播报口型活跃时保护 PARAM_MOUTH_OPEN_Y 不被动作嘴型覆盖
        let saved_lip_mouth = if self.behavior.is_lip_sync_active() {
            frame_params.get(PARAM_MOUTH_OPEN_Y).copied()
        } else {
            None
        };
        let gesture_drives_hand_l = self
            .motion_player
            .active_clip_on_layer(MotionLayerSlot::GestureAction)
            .is_some_and(|c| c.drives_param(PARAM_HAND_L_GESTURE));
        let gesture_drives_hand_r = self
            .motion_player
            .active_clip_on_layer(MotionLayerSlot::GestureAction)
            .is_some_and(|c| c.drives_param(PARAM_HAND_R_GESTURE));
        self.motion_player.update(&doc, &mut frame_params, dt);
        if let Some(m) = saved_lip_mouth {
            frame_params.insert(PARAM_MOUTH_OPEN_Y.to_string(), m);
        }

        // 5c. SoulRig v4 6 套互斥手势 80ms 平滑挤压拉伸过渡（仅在用户主动选择手势且非编舞显式覆写手势时写入）
        let (hl_val, hl_squash, hl_twist) = self.hand_l_fader.update(dt);
        let (hr_val, hr_squash, hr_twist) = self.hand_r_fader.update(dt);
        if self.hand_gesture_override {
            if !gesture_drives_hand_l {
                frame_params.insert(
                    PARAM_HAND_L_GESTURE.to_string(),
                    clamp_for_doc(&doc, PARAM_HAND_L_GESTURE, hl_val),
                );
                add_delta(&mut frame_params, PARAM_ARM_L_WRIST, hl_twist);
            }
            if !gesture_drives_hand_r {
                frame_params.insert(
                    PARAM_HAND_R_GESTURE.to_string(),
                    clamp_for_doc(&doc, PARAM_HAND_R_GESTURE, hr_val),
                );
                add_delta(&mut frame_params, PARAM_ARM_R_WRIST, hr_twist);
            }
            let peak_squash = hl_squash.max(hr_squash);
            if peak_squash > 1.0005 && doc.parameter_def(PARAM_BODY_SCALE).is_some() {
                let cur_scale = frame_params.get(PARAM_BODY_SCALE).copied().unwrap_or(1.0);
                let boosted = cur_scale * (1.0 + (peak_squash - 1.0) * 0.35);
                frame_params.insert(
                    PARAM_BODY_SCALE.to_string(),
                    clamp_for_doc(&doc, PARAM_BODY_SCALE, boosted),
                );
            }
            if self.hand_gesture_slot == 0 && !self.is_hand_gesture_transitioning() {
                self.hand_gesture_override = false;
            }
        }

        self.physics.step(&doc, &mut frame_params, dt);

        self.lip_level_display = if self.behavior.is_lip_sync_active() {
            self.behavior.current_lip_envelope()
        } else {
            let decayed = self.lip_level_display * (-12.0 * dt).exp();
            if decayed < 0.002 {
                0.0
            } else {
                decayed
            }
        };
        self.runtime.params = frame_params;

        let chains = self.physics.debug_chains(&doc);
        Some(self.runtime.evaluate(&doc, chains))
    }

    /// 将当前帧以 60fps OpenGL `egui_glow::CallbackFn` 渲染到舞台 `draw_rect` 中。
    /// 返回是否成功提交 GL 渲染回调（返回 `false` 时调用方立即无缝回退 36 切片 PNG 渲染器）。
    pub fn paint_gl_stage(
        &mut self,
        painter: &Painter,
        stage_rect: Rect,
        draw_rect: Rect,
        live2d_state: &Live2DState,
        dt: f32,
    ) -> bool {
        if !self.is_render_active() {
            return false;
        }
        let Some(evaluated) = self.step_and_evaluate(live2d_state, dt) else {
            return false;
        };
        let eval_arc = Arc::new(evaluated);
        self.last_eval_frame = Some(Arc::clone(&eval_arc));
        let Some(doc_arc) = self.active_doc.as_ref().map(Arc::clone) else {
            return false;
        };

        // 为发丝与转头预留适度外扩视口并裁剪在舞台内，避免边缘裁切
        let pad_x = (draw_rect.width() * 0.24).clamp(18.0, 140.0);
        let pad_y = (draw_rect.height() * 0.08).clamp(10.0, 56.0);
        let callback_rect = draw_rect.expand2(vec2(pad_x, pad_y)).intersect(stage_rect);
        if callback_rect.width() < 4.0 || callback_rect.height() < 4.0 {
            return false;
        }

        let cw = doc_arc.canvas.width.max(1) as f32;
        let ch = doc_arc.canvas.height.max(1) as f32;
        let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
        let target_scale = (draw_rect.width() / cw).min(draw_rect.height() / ch);
        let zoom = if fit_scale > 1e-5 {
            (target_scale / fit_scale).clamp(0.1, 16.0)
        } else {
            1.0
        };

        // 将画布中心精确锚定到 draw_rect 中心并叠加轻微呼吸浮游与弹性轻弹
        let offset = draw_rect.center() - callback_rect.center();
        let float_y = -live2d_state.bounce * 8.0;
        let pan_logical = [offset.x, offset.y + float_y];
        let ambient = ambient_light_for_palette(&active_palette(), true);

        let renderer_arc = Arc::clone(&self.gl_renderer);
        let fatal_err_arc = Arc::clone(&self.gl_context_fatal_error);
        let doc_err_arc = Arc::clone(&self.gl_doc_render_error);
        let state_25d =
            Render25DState::from_params(desktop_material_25d_config(), &self.runtime.params);

        let callback = egui::PaintCallback {
            rect: callback_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    if vp.width_px <= 0 || vp.height_px <= 0 {
                        return;
                    }
                    let Ok(mut guard) = renderer_arc.lock() else {
                        return;
                    };
                    if guard.is_none() {
                        match SoulRigGlRenderer::new(gl) {
                            Ok(renderer) => *guard = Some(renderer),
                            Err(err) => {
                                if let Ok(mut e) = fatal_err_arc.lock() {
                                    *e = Some(format!("SoulRig GL 初始化失败: {err}"));
                                }
                                return;
                            }
                        }
                    }
                    if let Some(renderer) = guard.as_mut() {
                        let gl_vp = GlViewport {
                            x: vp.left_px,
                            y: vp.from_bottom_px,
                            width: vp.width_px,
                            height: vp.height_px,
                        };
                        let pan_px = [
                            pan_logical[0] * info.pixels_per_point,
                            pan_logical[1] * info.pixels_per_point,
                        ];
                        if let Err(err) = renderer.render_with_25d(
                            gl,
                            &doc_arc,
                            &eval_arc,
                            gl_vp,
                            pan_px,
                            zoom,
                            DebugOverlayOptions::default(),
                            ambient,
                            &state_25d,
                        ) {
                            if let Ok(mut e) = doc_err_arc.lock() {
                                *e = Some(format!("SoulRig GL 渲染异常: {err}"));
                            }
                        }
                    }
                },
            )),
        };

        painter.add(callback);
        true
    }

    /// 供 `soul-stage` 统一管线调用的显式环境光/底部羽化 OpenGL 渲染入口（支持帧去重、主舞台与 PiP 构图）。
    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn paint_gl_with_ambient(
        &mut self,
        painter: &Painter,
        frame_id: u64,
        clip_rect: Rect,
        draw_rect: Rect,
        is_pip: bool,
        live2d_state: &Live2DState,
        dt: f32,
        ambient: AmbientLightConfig,
    ) -> bool {
        if !self.is_render_active() {
            return false;
        }
        let Some((doc_arc, eval_arc)) = self.evaluate_frame_shared(frame_id, live2d_state, dt)
        else {
            return false;
        };
        let callback_rect = if is_pip {
            draw_rect.intersect(clip_rect)
        } else {
            let pad_x = (draw_rect.width() * 0.24).clamp(18.0, 140.0);
            let pad_y = (draw_rect.height() * 0.08).clamp(10.0, 56.0);
            draw_rect.expand2(vec2(pad_x, pad_y)).intersect(clip_rect)
        };
        if callback_rect.width() < 4.0 || callback_rect.height() < 4.0 {
            return false;
        }

        let cw = doc_arc.canvas.width.max(1) as f32;
        let ch = doc_arc.canvas.height.max(1) as f32;
        let fit_scale = (callback_rect.width() / cw).min(callback_rect.height() / ch);
        let target_scale = (draw_rect.width() / cw).min(draw_rect.height() / ch);
        let pip_boost = if is_pip { 1.18 } else { 1.0 };
        let zoom = if fit_scale > 1e-5 {
            ((target_scale / fit_scale) * pip_boost).clamp(0.1, 16.0)
        } else {
            pip_boost
        };
        let offset = draw_rect.center() - callback_rect.center();
        let pan_logical = if is_pip {
            [
                offset.x,
                offset.y + draw_rect.height() * 0.10 - live2d_state.bounce * 4.0,
            ]
        } else {
            [offset.x, offset.y - live2d_state.bounce * 8.0]
        };

        let renderer_arc = Arc::clone(&self.gl_renderer);
        let fatal_err_arc = Arc::clone(&self.gl_context_fatal_error);
        let doc_err_arc = Arc::clone(&self.gl_doc_render_error);
        let state_25d =
            Render25DState::from_params(desktop_material_25d_config(), &self.runtime.params);

        let callback = egui::PaintCallback {
            rect: callback_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |info, gl_painter| {
                    let gl = gl_painter.gl();
                    let vp = info.viewport_in_pixels();
                    if vp.width_px <= 0 || vp.height_px <= 0 {
                        return;
                    }
                    let Ok(mut guard) = renderer_arc.lock() else {
                        return;
                    };
                    if guard.is_none() {
                        match SoulRigGlRenderer::new(gl) {
                            Ok(renderer) => *guard = Some(renderer),
                            Err(err) => {
                                if let Ok(mut e) = fatal_err_arc.lock() {
                                    *e = Some(format!("SoulRig GL 初始化失败: {err}"));
                                }
                                return;
                            }
                        }
                    }
                    if let Some(renderer) = guard.as_mut() {
                        let gl_vp = GlViewport {
                            x: vp.left_px,
                            y: vp.from_bottom_px,
                            width: vp.width_px,
                            height: vp.height_px,
                        };
                        let pan_px = [
                            pan_logical[0] * info.pixels_per_point,
                            pan_logical[1] * info.pixels_per_point,
                        ];
                        if let Err(err) = renderer.render_with_25d(
                            gl,
                            &doc_arc,
                            &eval_arc,
                            gl_vp,
                            pan_px,
                            zoom,
                            DebugOverlayOptions::default(),
                            ambient,
                            &state_25d,
                        ) {
                            if let Ok(mut e) = doc_err_arc.lock() {
                                *e = Some(format!("SoulRig GL 渲染异常: {err}"));
                            }
                        }
                    }
                },
            )),
        };

        painter.add(callback);
        true
    }

    /// 计算与主舞台及 380x540 伴随态均完美贴合的活体主体矩形（供渲染定位、热点命中和气泡锚点共享）。
    pub fn compute_stage_draw_rect(
        &self,
        stage_rect: Rect,
        stage_center: egui::Pos2,
        live2d_state: &Live2DState,
    ) -> Rect {
        let aspect = self
            .active_doc
            .as_ref()
            .map(|d| (d.canvas.width as f32 / d.canvas.height.max(1) as f32).clamp(0.45, 1.45))
            .unwrap_or(0.8);
        let compact = stage_rect.width() < 520.0 || stage_rect.height() < 520.0;
        let bottom_reserve = 0.0_f32;
        let max_h = if compact {
            (stage_rect.height() - 42.0).clamp(180.0, 480.0)
        } else {
            (stage_rect.height() - 36.0).clamp(240.0, 860.0)
        };
        let max_w = if compact {
            stage_rect.width() * 0.88
        } else {
            stage_rect.width() * 0.68
        };

        let w = (max_h * aspect).min(max_w);
        let h = w / aspect;
        let center_x =
            stage_center.x + live2d_state.body_sway.pos * 3.2 + live2d_state.look_x * 4.5;
        let center_y = (stage_rect.bottom() - bottom_reserve - h * 0.5)
            .clamp(stage_rect.top() + h * 0.5, stage_rect.bottom() - h * 0.5);
        Rect::from_center_size(pos2(center_x, center_y), Vec2::new(w, h))
    }

    /// 纯离线 CPU 软光栅无头渲染（供单元测试与无头验证确认骨骼网格像素产出，零 GL 依赖）。
    #[allow(dead_code)]
    pub fn render_cpu_headless(
        &mut self,
        live2d_state: &Live2DState,
        width: u32,
        height: u32,
        dt: f32,
    ) -> Result<Vec<u8>, String> {
        let evaluated = self
            .step_and_evaluate(live2d_state, dt)
            .ok_or_else(|| "尚未加载任何 SoulRig 活体模型".to_string())?;
        let doc = self
            .active_doc
            .as_ref()
            .ok_or_else(|| "尚未加载任何 SoulRig 活体模型".to_string())?
            .clone();
        if self.cpu_rasterizer.is_none() {
            let raster = CpuRasterizer::from_document(&doc)
                .map_err(|e| format!("初始化 CPU 软光栅失败: {e}"))?;
            self.cpu_rasterizer = Some(raster);
        }
        let raster = self
            .cpu_rasterizer
            .as_ref()
            .ok_or_else(|| "CPU 软光栅不可用".to_string())?;
        raster
            .render_rgba(&doc, &evaluated, width, height, None)
            .map_err(|e| format!("CPU 软光栅渲染失败: {e}"))
    }
}

#[inline]
fn clamp_for_doc(doc: &SoulRigDocument, param_id: &str, value: f32) -> f32 {
    doc.parameter_def(param_id)
        .map(|p| p.clamp(value))
        .unwrap_or(value)
}

// ============================================================================
// 纯离线单元测试（零假绿、覆盖全链路核心能力与隐私门禁）
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;
    use std::io::Read;
    use std::net::{Shutdown, TcpListener};
    use studio_rig::container::write_soulrig_bytes;

    fn build_test_wav_16bit(sample_rate: u32, channels: u16, frames: usize, amp: f32) -> Vec<u8> {
        let mut pcm = Vec::with_capacity(frames * (channels as usize) * 2);
        for i in 0..frames {
            let t = i as f32 / sample_rate as f32;
            let s = ((TAU * 440.0 * t).sin() * amp * 32767.0).round() as i16;
            for _ in 0..channels {
                pcm.extend_from_slice(&s.to_le_bytes());
            }
        }
        let data_len = pcm.len() as u32;
        let riff_len = 36 + data_len;
        let block_align = channels * 2;
        let byte_rate = sample_rate * (block_align as u32);
        let mut wav = Vec::with_capacity(44 + pcm.len());
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_len.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&pcm);
        wav
    }

    fn make_temp_test_dir(tag: &str) -> PathBuf {
        let seq = ATOMIC_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "agentsoul_soulrig_stage_{tag}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn test_01_demo_rig_seven_actions_and_narrow_range_convergence() {
        let (mut doc, _, _) = studio_rig::create_demo_rig("阶段三演示角色", None).unwrap();
        // 故意收窄 ParamAngleZ 与 ParamMouthForm 范围，验证绝不会永不收敛
        for p in &mut doc.parameters {
            if p.id == PARAM_ANGLE_Z {
                p.min = -4.0;
                p.max = 4.0;
            } else if p.id == PARAM_MOUTH_FORM {
                p.min = -0.25;
                p.max = 0.25;
            }
        }

        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("demo-rig".to_string()));
        ctrl.set_enabled(true);

        let mut l2d = Live2DState::default();
        for action in Live2DAction::ALL {
            l2d.set_action(action);
            ctrl.set_action(action);
            let mut converged = false;
            for _ in 0..160 {
                let frame = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
                assert!(frame.is_some(), "动作 {:?} 求值应返回有效帧", action);
                if !ctrl.expr_transitioning {
                    converged = true;
                    break;
                }
            }
            assert!(
                converged,
                "动作 {:?} 应在窄参数边界模型下于有限帧内收敛",
                action
            );
            let angle_z = ctrl
                .runtime
                .params
                .get(PARAM_ANGLE_Z)
                .copied()
                .unwrap_or(0.0);
            assert!(
                (-4.001..=4.001).contains(&angle_z),
                "ParamAngleZ 必须严守模型范围 [-4, 4]: {angle_z}"
            );
            let mouth_form = ctrl
                .runtime
                .params
                .get(PARAM_MOUTH_FORM)
                .copied()
                .unwrap_or(0.0);
            assert!(
                (-0.251..=0.251).contains(&mouth_form),
                "ParamMouthForm 必须严守模型范围 [-0.25, 0.25]: {mouth_form}"
            );
        }
    }

    #[test]
    fn test_02_hotspot_physics_impulses_and_decay() {
        let (doc, _, _) = studio_rig::create_demo_rig("热点脉冲角色", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("hotspot-demo".to_string()));
        let l2d = Live2DState::default();

        for zone in [
            HotspotZone::HeadPat,
            HotspotZone::HairpinButterfly,
            HotspotZone::Body,
        ] {
            ctrl.trigger_hotspot(zone);
            assert!(ctrl.hotspot_impulse.is_active());
            let mut peak_wind = 0.0_f32;
            let mut peak_angle_z = 0.0_f32;
            for _ in 0..180 {
                let frame = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0).unwrap();
                assert!(!frame.meshes.is_empty());
                peak_wind = peak_wind.max(ctrl.physics.global_wind[0].abs());
                let az = ctrl
                    .runtime
                    .params
                    .get(PARAM_ANGLE_Z)
                    .copied()
                    .unwrap_or(0.0)
                    .abs();
                peak_angle_z = peak_angle_z.max(az);
            }
            assert!(
                peak_wind > 0.35,
                "热点 {:?} 应注入明显微风脉冲: {peak_wind}",
                zone
            );
            assert!(
                peak_angle_z > 1.5,
                "热点 {:?} 应产生明显头动响应: {peak_angle_z}",
                zone
            );
            assert!(
                !ctrl.hotspot_impulse.is_active(),
                "热点 {:?} 脉冲结束后应自动衰减归零",
                zone
            );
        }
    }

    #[test]
    fn test_03_sse_lip_sync_and_release_never_locks_mouth() {
        let (doc, _, _) = studio_rig::create_demo_rig("SSE口型测试", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("sse-demo".to_string()));

        let mut l2d = Live2DState::default();
        l2d.talk_until = 0.0;
        l2d.streaming_speaking = true;
        l2d.mouth_val = 0.78;

        for _ in 0..10 {
            let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        }
        assert!(ctrl.behavior.is_lip_sync_active());
        let open_while_speaking = ctrl
            .runtime
            .params
            .get(PARAM_MOUTH_OPEN_Y)
            .copied()
            .unwrap_or(0.0);
        assert!(
            open_while_speaking > 0.35,
            "SSE 说话时应驱动张嘴: {open_while_speaking}"
        );

        // 停止说话 -> 必须调用 stop_lip_sync() 释放控制权
        l2d.streaming_speaking = false;
        l2d.mouth_val = 0.0;
        let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        assert!(!ctrl.behavior.is_lip_sync_active());
        assert!(!ctrl.sse_lip_driving);

        // 切至 Alert（表情自带张嘴 0.30），验证嘴部参数不再被口型锁死为 0
        l2d.set_action(Live2DAction::Alert);
        for _ in 0..80 {
            let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        }
        let restored = ctrl
            .runtime
            .params
            .get(PARAM_MOUTH_OPEN_Y)
            .copied()
            .unwrap_or(0.0);
        assert!(
            restored > 0.20,
            "停播释放后表情嘴部开度应恢复可控，实测 {restored}"
        );
    }

    #[test]
    fn test_04_wav_pcm_decode_and_pcm_lip_sync_window() {
        // 1. 单声道 24kHz 16-bit WAV 解码
        let mono_wav = build_test_wav_16bit(24_000, 1, 2400, 0.75);
        let decoded = decode_wav_pcm(&mono_wav).expect("16-bit mono WAV must decode");
        assert_eq!(decoded.sample_rate, 24_000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.mono_f32.len(), 2400);
        assert_eq!(decoded.pcm_i16.len(), 2400);
        assert!(decoded.duration_ms >= 90);

        // 2. 立体声 48kHz 16-bit WAV 解码
        let stereo_wav = build_test_wav_16bit(48_000, 2, 4800, 0.6);
        let dec_st = decode_wav_pcm(&stereo_wav).expect("16-bit stereo WAV must decode");
        assert_eq!(dec_st.channels, 2);
        assert_eq!(dec_st.mono_f32.len(), 4800);
        assert_eq!(dec_st.pcm_i16.len(), 9600);

        // 3. 拒绝空帧与损坏头
        let empty_wav = build_test_wav_16bit(24_000, 1, 0, 0.5);
        assert!(decode_wav_pcm(&empty_wav).is_err());
        assert!(decode_wav_pcm(b"NOT_A_WAV").is_err());

        // 4. 真实 PCM 时间窗驱动 BehaviorEngine::drive_lip_sync_from_pcm_f32 并于播完释放
        let (doc, _, _) = studio_rig::create_demo_rig("PCM口型测试", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("pcm-demo".to_string()));

        let sim_pcm = synthesize_simulated_speech_pcm(24_000, 3.0);
        ctrl.lip_sync_session = Some(LipSyncSession {
            mono_f32: sim_pcm,
            sample_rate: 24_000,
            duration_ms: 3000,
            started_at: Instant::now() - Duration::from_millis(1150),
            audio_player: None,
        });

        let l2d = Live2DState::default();
        for _ in 0..10 {
            let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        }
        assert!(ctrl.behavior.is_lip_sync_active());
        let open_y = ctrl
            .runtime
            .params
            .get(PARAM_MOUTH_OPEN_Y)
            .copied()
            .unwrap_or(0.0);
        assert!(open_y > 0.25, "PCM 音节窗应驱动明显张嘴: {open_y}");

        // 令播放超时结束并校验彻底释放
        if let Some(sess) = ctrl.lip_sync_session.as_mut() {
            sess.started_at = Instant::now() - Duration::from_secs(10);
        }
        let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        assert!(ctrl.lip_sync_session.is_none());
        assert!(!ctrl.behavior.is_lip_sync_active());
    }

    #[test]
    fn test_05_loopback_validation_and_mock_studio_sync_no_origin_header() {
        assert_eq!(
            validate_loopback_http_origin("http://127.0.0.1:47321").unwrap(),
            "http://127.0.0.1:47321"
        );
        assert_eq!(
            validate_loopback_http_origin("http://localhost:8899/").unwrap(),
            "http://localhost:8899"
        );
        assert_eq!(
            validate_loopback_http_origin("http://[::1]:47321").unwrap(),
            "http://[::1]:47321"
        );
        for bad in [
            "https://127.0.0.1:47321",
            "http://example.com:47321",
            "http://192.168.1.5:47321",
            "http://user:pass@127.0.0.1:47321",
            "http://127.0.0.1:47321/api",
            "http://127.0.0.1:47321?x=1",
            "http://127.0.0.1:0",
            "http://127.0.0.1:47321\r\nEvil: 1",
        ] {
            assert!(
                validate_loopback_http_origin(bad).is_err(),
                "应拒绝不合法地址: {bad}"
            );
        }

        // 启动本地 mock Creative Studio Core 验证完整拉取、无 Origin 头、CRC 校验、原子落盘与发现
        let (demo_doc, _, _) = studio_rig::create_demo_rig("墨曜 · 实时活体", None).unwrap();
        let soulrig_bytes = write_soulrig_bytes(&demo_doc).unwrap();
        let payload_clone = soulrig_bytes.clone();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for idx in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req_text = String::from_utf8_lossy(&buf[..n]).to_string();
                let lower = req_text.to_ascii_lowercase();
                assert!(
                    !lower.contains("\r\norigin:"),
                    "同步请求严禁携带 Origin 头: {req_text}"
                );

                if idx == 0 {
                    assert!(req_text.starts_with("GET /api/v1/agent/rigs "));
                    let body = r#"{"requestId":"r1","status":"succeeded","data":{"projects":[{"id":"yanqing-live","name":"墨曜 · 实时活体","updatedAt":"2026-12-04T18:00:00Z"}]}}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).unwrap();
                } else {
                    assert!(
                        req_text.starts_with("GET /api/v1/agent/rigs/yanqing-live/export/soulrig ")
                    );
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload_clone.len()
                    );
                    sock.write_all(hdr.as_bytes()).unwrap();
                    sock.write_all(&payload_clone).unwrap();
                }
                sock.flush().unwrap();
                let _ = sock.shutdown(Shutdown::Both);
            }
        });

        let tmp = make_temp_test_dir("sync");
        let save_dir = tmp.join("avatars").join("soulrig");
        let origin = format!("http://{addr}");
        let synced =
            sync_latest_from_studio_blocking(&origin, &save_dir).expect("mock studio sync ok");
        server.join().unwrap();

        assert!(synced.saved_path.ends_with(PREFERRED_SOULRIG_FILENAME));
        assert!(synced.saved_path.is_file());
        assert_eq!(synced.byte_len, soulrig_bytes.len());

        let discovered = discover_soulrig_models_in_dirs(&[save_dir.clone()]);
        assert_eq!(discovered.len(), 1);
        assert!(discovered[0].is_preferred);

        // 验证原子覆盖写盘不会残留 .part / .bak 文件
        let n2 = write_bytes_atomic(&synced.saved_path, &soulrig_bytes).expect("overwrite ok");
        assert_eq!(n2, soulrig_bytes.len());
        let leftovers: Vec<_> = fs::read_dir(&save_dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                name.ends_with(".part") || name.ends_with(".bak")
            })
            .collect();
        assert!(leftovers.is_empty(), "不应残留临时文件: {leftovers:?}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_06_headless_cpu_render_and_graceful_gl_fallback() {
        let (doc, _, _) = studio_rig::create_demo_rig("CPU无头渲染角色", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("cpu-demo".to_string()));
        ctrl.set_enabled(true);

        // 无 GL 上下文时必须回退切片立绘（is_render_active == false），绝不 panic
        assert!(!ctrl.is_render_active());

        let mut l2d = Live2DState::default();
        l2d.set_pointer_normalized(0.45, -0.25);
        l2d.tick(0.02);

        let rgba = ctrl
            .render_cpu_headless(&l2d, 160, 200, 1.0 / 60.0)
            .expect("CPU 无头渲染应成功");
        assert_eq!(rgba.len(), 160 * 200 * 4);
        let visible = rgba.chunks_exact(4).filter(|px| px[3] > 20).count();
        assert!(visible > 400, "CPU 无头渲染应输出有效角色像素: {visible}");

        // 主舞台与 380x540 伴随态视口计算均应合法非空
        let full_stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(1360.0, 800.0));
        let full_draw = ctrl.compute_stage_draw_rect(full_stage, full_stage.center(), &l2d);
        assert!(full_draw.width() > 120.0 && full_draw.height() > 200.0);

        let comp_stage = Rect::from_min_size(pos2(0.0, 40.0), vec2(380.0, 408.0));
        let comp_draw = ctrl.compute_stage_draw_rect(comp_stage, comp_stage.center(), &l2d);
        assert!(comp_draw.width() > 100.0 && comp_draw.height() > 150.0);
        assert!(comp_draw.width() <= comp_stage.width() + 1.0);
    }

    #[test]
    fn test_07_privacy_gate_and_zero_tofu_symbols() {
        use crate::ui_kit::check_text_no_tofu_symbols;

        for label in SOULRIG_STAGE_UI_LABELS {
            assert!(
                check_text_no_tofu_symbols(label),
                "SoulRig UI 文案含高风险豆腐块字符: {label}"
            );
        }
        assert!(check_text_no_tofu_symbols(DEFAULT_VOICE_TEST_LINE));

        // 扫描本源文件严禁硬编码绝对路径或高风险豆腐块符号
        let src_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("soulrig_stage.rs");
        let src = fs::read_to_string(&src_path).expect("read soulrig_stage.rs");
        let lower = src.to_ascii_lowercase();
        let forbidden_a = format!("{}{}{}", 'c', ":\\", "users\\");
        let forbidden_b = format!("{}{}{}", 'd', ":\\", "ai\\");
        assert!(
            !lower.contains(&forbidden_a) && !lower.contains(&forbidden_b),
            "公开仓严禁硬编码本机绝对路径"
        );
        for (idx, line) in src.lines().enumerate() {
            let code_part = line.split("//").next().unwrap_or("").trim();
            if code_part.is_empty() {
                continue;
            }
            assert!(
                check_text_no_tofu_symbols(code_part),
                "soulrig_stage.rs 第 {} 行检出易乱码符号: {}",
                idx + 1,
                code_part
            );
        }
    }

    #[test]
    fn test_08_stage_with_soulrig_headless_main_and_companion() {
        use crate::live2d::{render_live2d_stage_with_soulrig, Live2DTextureBank};

        let (doc, _, _) = studio_rig::create_demo_rig("舞台集成测试", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("stage-demo".to_string()));
        ctrl.set_enabled(true);

        let mut l2d = Live2DState::default();
        l2d.avatar_picker_open = true;
        let mut bank = Live2DTextureBank::new(None);
        let ctx = egui::Context::default();

        for (w, h) in [(1360.0_f32, 800.0_f32), (380.0_f32, 408.0_f32)] {
            let mut raw = egui::RawInput::default();
            raw.screen_rect = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)));
            let out = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_live2d_stage_with_soulrig(
                        ui,
                        &mut l2d,
                        &mut bank,
                        1.2,
                        0.016,
                        None,
                        Some(&mut ctrl),
                    );
                });
            });
            assert!(
                !out.shapes.is_empty(),
                "尺寸 {w}x{h} 下无头集成渲染 SoulRig 舞台应产出有效图元"
            );
        }
    }

    #[test]
    fn test_09_m1_wav_size_and_frame_limits() {
        // 1. 超过 MAX_TTS_WAV_BYTES 直接在入口拒绝
        let oversized = vec![0u8; MAX_TTS_WAV_BYTES + 1];
        assert!(
            decode_wav_pcm(&oversized).is_err(),
            "超过 MAX_TTS_WAV_BYTES 的 WAV 必须被拒绝"
        );

        // 2. 8-bit 单声道 WAV：字节数低于 32MB，但帧数超过 MAX_WAV_FRAMES (48kHz * 300s) 必须被拒绝
        let frames = MAX_WAV_FRAMES + 1;
        let data_len = frames as u32;
        let riff_len = 36u32 + data_len;
        let mut wav = Vec::with_capacity(44 + frames);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&riff_len.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // 1 ch
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8u16.to_le_bytes()); // 8-bit
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(44 + frames, 128u8);
        assert!(wav.len() <= MAX_TTS_WAV_BYTES);
        let err = decode_wav_pcm(&wav).expect_err("超过 MAX_WAV_FRAMES 必须被拒绝");
        assert!(err.contains("上限"), "错误提示应说明超过上限: {err}");
    }

    #[test]
    fn test_10_m2_file_size_limit_and_atomic_write_guards() {
        let tmp = make_temp_test_dir("m2_guard");
        let huge_path = tmp.join("oversized.soulrig");
        {
            let f = fs::File::create(&huge_path).expect("create huge placeholder");
            f.set_len(MAX_SOULRIG_DOWNLOAD_BYTES as u64 + 1)
                .expect("set_len oversized");
        }
        let empty_path = tmp.join("empty.soulrig");
        fs::write(&empty_path, b"").expect("create empty file");

        // 发现与加载均必须拒绝超体积与空文件
        let discovered = discover_soulrig_models_in_dirs(&[tmp.clone()]);
        assert!(
            discovered.is_empty(),
            "超上限与空 .soulrig 不应出现在发现清单: {discovered:?}"
        );

        let mut ctrl = SoulRigStageController::new(None, None, false);
        assert!(ctrl.load_model_from_path(&huge_path).is_err());
        assert!(ctrl.load_model_from_path(&empty_path).is_err());

        // write_bytes_atomic 拒绝写入已存在目录，且正常覆盖不残留临时文件
        let sub_dir = tmp.join("dir_target");
        fs::create_dir_all(&sub_dir).unwrap();
        assert!(write_bytes_atomic(&sub_dir, b"abc").is_err());

        let normal_file = tmp.join("ok.soulrig");
        assert_eq!(write_bytes_atomic(&normal_file, b"v1").unwrap(), 2);
        assert_eq!(write_bytes_atomic(&normal_file, b"v2-updated").unwrap(), 10);
        assert_eq!(fs::read(&normal_file).unwrap(), b"v2-updated");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_11_m3_rfc3986_uri_segment_and_l3_explicit_port_80() {
        // M-3: 合法字符与百分号编码（空格编 %20 而非 +）
        assert_eq!(encode_uri_segment("rig_01-a.b~Z").unwrap(), "rig_01-a.b~Z");
        assert_eq!(
            encode_uri_segment("my rig 2026").unwrap(),
            "my%20rig%202026"
        );
        assert!(
            !encode_uri_segment("a b").unwrap().contains('+'),
            "RFC 3986 path-segment 空格不得编码为 +"
        );
        assert_eq!(encode_uri_segment("墨曜").unwrap(), "%E5%A2%A8%E6%9B%9C");

        // M-3: 拒绝危险路径段与控制字符
        for bad in ["", ".", "..", "a/b", "a\\b", "id\r\nx", "id\0x", "\tbad"] {
            assert!(
                encode_uri_segment(bad).is_err(),
                "应拒绝非法 URI 路径段: {bad:?}"
            );
        }

        // L-3: 显式 :80 端口放行，未指定端口仍拒绝
        assert_eq!(
            validate_loopback_http_origin("http://127.0.0.1:80").unwrap(),
            "http://127.0.0.1:80"
        );
        assert_eq!(
            validate_loopback_http_origin("http://localhost:80/").unwrap(),
            "http://localhost:80"
        );
        assert_eq!(
            validate_loopback_http_origin("http://[::1]:80").unwrap(),
            "http://[::1]:80"
        );
        assert!(
            validate_loopback_http_origin("http://127.0.0.1").is_err(),
            "未显式指定端口仍应拒绝"
        );
        assert!(
            validate_loopback_http_origin("http://localhost/").is_err(),
            "未显式指定端口仍应拒绝"
        );
    }

    #[test]
    fn test_12_m4_gl_doc_error_recovers_on_new_model_while_fatal_persists() {
        let (doc_a, _, _) = studio_rig::create_demo_rig("模型A", None).unwrap();
        let (doc_b, _, _) = studio_rig::create_demo_rig("模型B", None).unwrap();

        let mut ctrl = SoulRigStageController::new(None, None, true);
        ctrl.install_document(doc_a, None, Some("model-a".to_string()));
        ctrl.set_enabled(true);
        assert!(ctrl.is_render_active());

        // 模拟单模型渲染损坏 -> 当前暂时回退，但切回完好模型 B 后立刻恢复 60fps GL
        *ctrl.gl_doc_render_error.lock().unwrap() = Some("单模型纹理异常".to_string());
        assert!(ctrl.has_gl_error());
        assert!(!ctrl.is_render_active());

        ctrl.install_document(doc_b.clone(), None, Some("model-b".to_string()));
        assert!(!ctrl.has_gl_error(), "安装新模型必须清除单模型渲染错误");
        assert!(
            ctrl.is_render_active(),
            "切回完好模型应立刻恢复 60fps GL 渲染"
        );

        // 模拟 GL 上下文/着色器致命错误 -> 换模型也不误恢复
        *ctrl.gl_context_fatal_error.lock().unwrap() = Some("GL 着色器编译失败".to_string());
        assert!(!ctrl.is_render_active());
        ctrl.install_document(doc_b, None, Some("model-b2".to_string()));
        assert!(ctrl.has_gl_error());
        assert!(!ctrl.is_render_active());
    }

    #[test]
    fn test_13_h2_tail_audio_not_truncated_and_m5_decay_and_poll_reclaim() {
        let (doc, _, _) = studio_rig::create_demo_rig("尾音保护测试", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.install_document(doc, None, Some("tail-demo".to_string()));

        // 1. H-2: 构造一个采样窗已越界、但底层 audio_player 仍在播最后尾音的会话
        let playing_flag = Arc::new(AtomicBool::new(true));
        let fake_player = PcmPlaybackHandle {
            stop_flag: Arc::new(AtomicBool::new(false)),
            playing: Arc::clone(&playing_flag),
            pos_ms: Arc::new(AtomicU64::new(5_000)),
            worker: None,
        };
        let sim_pcm = synthesize_simulated_speech_pcm(24_000, 1.0);
        ctrl.lip_sync_session = Some(LipSyncSession {
            mono_f32: sim_pcm,
            sample_rate: 24_000,
            duration_ms: 1_000,
            started_at: Instant::now() - Duration::from_secs(5),
            audio_player: Some(fake_player),
        });

        let mut l2d = Live2DState::default();
        // 驱动一帧 step_and_evaluate 与 tick_voice_only：声卡仍在播尾音，绝不能提前 drop 会话！
        let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        assert!(
            ctrl.lip_sync_session.is_some(),
            "audio_player 仍在播尾音时绝不能提前 drop 会话截断尾音"
        );
        assert!(ctrl.is_voice_playing());

        ctrl.tick_voice_only(&mut l2d, 1.0 / 60.0);
        assert!(
            ctrl.lip_sync_session.is_some(),
            "tick_voice_only 在尾音播放期间也绝不能提前 drop 会话"
        );

        // 2. M-5: 音频播完后，即使不进入 step_and_evaluate，仅靠每帧必调的 poll() 也能回收会话并释放口型
        playing_flag.store(false, Ordering::Release);
        let _ = ctrl.poll(&mut l2d);
        assert!(
            ctrl.lip_sync_session.is_none(),
            "poll() 应及时回收已播完的语音会话"
        );
        assert!(
            !ctrl.behavior.is_lip_sync_active(),
            "poll() 回收会话后应调用 stop_lip_sync()"
        );

        // 3. M-5: 验证 lip_level_display 指数衰减系数为 (-12.0 * dt).exp()，而非 1.0 - exp(...)
        ctrl.lip_level_display = 0.80;
        ctrl.tick_voice_only(&mut l2d, 1.0 / 60.0);
        let expected = 0.80 * (-12.0_f32 / 60.0).exp();
        assert!(
            (ctrl.lip_level_display - expected).abs() < 0.01,
            "lip_level_display 衰减应符合 exp(-12*dt)，期望 {expected:.4}，实测 {:.4}",
            ctrl.lip_level_display
        );
        // 低于 0.002 精确归零
        ctrl.lip_level_display = 0.0015;
        ctrl.tick_voice_only(&mut l2d, 1.0 / 60.0);
        assert_eq!(ctrl.lip_level_display, 0.0);
    }

    #[test]
    fn test_14_v2_motion_player_and_hotspot_3d_triggers() {
        let (doc, _, _) = studio_rig::create_demo_rig("3D动作联调测试", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, true);
        ctrl.install_document(doc, None, Some("motion-demo".to_string()));
        ctrl.set_enabled(true);

        assert!(!ctrl.is_motion_playing());
        assert!(ctrl.play_motion("wave_hello"));
        assert!(ctrl.is_motion_playing());
        assert_eq!(ctrl.active_motion_id(), Some("wave_hello"));
        assert!(ctrl.needs_60fps(), "播放 3D 编舞动作期间应维持 60fps");

        let l2d = Live2DState::default();
        let frame = ctrl.step_and_evaluate(&l2d, 1.0 / 30.0);
        assert!(frame.is_some());

        ctrl.trigger_hotspot(HotspotZone::HairpinButterfly);
        assert_eq!(ctrl.active_motion_id(), Some("butterfly_twirl"));

        ctrl.trigger_hotspot(HotspotZone::HeadPat);
        assert_eq!(ctrl.active_motion_id(), Some("shy_fidget"));

        assert!(!ctrl.play_motion("unknown_motion_xyz"));
        ctrl.stop_motion();
        for _ in 0..20 {
            let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 30.0);
        }
        assert!(!ctrl.is_motion_playing(), "淡出停止后应自动交还控制权");
    }

    #[test]
    fn test_15_all_13_builtin_motions_and_skin_interaction_manifest() {
        // 1. 全 13 套内置 SoulRig v4 3D 动作规范均可被 studio-rig 解析、播放与稳定求值
        assert_eq!(BUILTIN_MOTION_SPECS.len(), 13);
        let (doc, _, _) = studio_rig::create_demo_rig("全13动作与皮肤清单测试", None).unwrap();
        let mut ctrl = SoulRigStageController::new(None, None, true);
        ctrl.install_document(doc, None, Some("manifest-demo".to_string()));
        ctrl.set_enabled(true);

        let l2d = Live2DState::default();
        for spec in BUILTIN_MOTION_SPECS {
            assert!(
                find_motion_spec(spec.id).is_some(),
                "内置动作清单应包含 {}",
                spec.id
            );
            assert!(
                ctrl.play_motion(spec.id),
                "studio-rig v4 应能播放全部 13 个内置动作: {}",
                spec.id
            );
            assert_eq!(ctrl.active_motion_id(), Some(spec.id));
            let frame = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
            assert!(frame.is_some(), "动作 {} 求值应返回有效帧", spec.id);
        }

        // 2. 内置 4 区域 SkinInteractionManifest 精准命中测试与交替动作 + 好感累计
        let manifest = SkinInteractionManifest::builtin_default();
        assert_eq!(manifest.regions.len(), 4);
        assert_eq!(
            manifest.hit_test(0.64, 0.14).map(|r| r.id.as_str()),
            Some("hairpin_butterfly")
        );
        assert_eq!(
            manifest.hit_test(0.45, 0.10).map(|r| r.id.as_str()),
            Some("head_pat")
        );
        assert_eq!(
            manifest.hit_test(0.50, 0.27).map(|r| r.id.as_str()),
            Some("cheek_poke")
        );
        assert_eq!(
            manifest.hit_test(0.50, 0.48).map(|r| r.id.as_str()),
            Some("shoulder_tap")
        );
        assert!(manifest.hit_test(0.02, 0.02).is_none());
        assert!(manifest.hit_test(f32::NAN, 0.5).is_none());

        let hit1 = ctrl.interact_manifest_at(0.45, 0.10).expect("命中头顶轻抚");
        assert_eq!(hit1.region_id, "head_pat");
        assert_eq!(hit1.motion_id, "shy_fidget");
        assert_eq!(hit1.total_affinity, 2);

        let hit2 = ctrl
            .interact_manifest_at(0.45, 0.10)
            .expect("第二次命中头顶轻抚");
        assert_eq!(hit2.motion_id, "happy_cheer");
        assert_eq!(hit2.total_affinity, 4);

        let hit3 = ctrl.interact_manifest_at(0.50, 0.27).expect("命中双颊轻戳");
        assert_eq!(hit3.region_id, "cheek_poke");
        assert_eq!(hit3.motion_id, "wink_playful");

        let hit4 = ctrl.interact_manifest_at(0.64, 0.14).expect("命中月蝶发饰");
        assert_eq!(hit4.region_id, "hairpin_butterfly");
        assert_eq!(hit4.motion_id, "butterfly_twirl");

        // 3. 外部 <model_stem>.manifest.json 自动加载与损坏 JSON 优雅回退
        let tmp = make_temp_test_dir("skin_manifest");
        let fake_model = tmp.join("custom-girl.soulrig");
        let sidecar = tmp.join("custom-girl.manifest.json");
        let custom_json = r#"{
            "schema_version": 1,
            "default_motion": "wave_hello",
            "regions": [
                {
                    "id": "crown_star",
                    "label": "星冠轻触",
                    "rect": [0.35, 0.05, 0.65, 0.25],
                    "motion_id": "bow_greet",
                    "whispers": ["星冠回应你的呼唤。"],
                    "affinity_delta": 5
                }
            ]
        }"#;
        fs::write(&sidecar, custom_json).expect("write sidecar manifest");
        let loaded = SkinInteractionManifest::load_for_model(&fake_model);
        assert_eq!(loaded.regions.len(), 1);
        assert_eq!(loaded.default_motion.as_deref(), Some("wave_hello"));
        assert_eq!(
            loaded.hit_test(0.50, 0.15).map(|r| r.id.as_str()),
            Some("crown_star")
        );

        // 损坏 JSON 自动回退内置 4 区清单
        fs::write(&sidecar, "{ broken json ").expect("write broken json");
        let fallback = SkinInteractionManifest::load_for_model(&fake_model);
        assert_eq!(fallback.regions.len(), 4);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_16_v4_free_idle_masked_gaze_six_hand_gestures_and_quad_ambient_light() {
        use crate::theme::ThemeId;

        // 1. load_model_from_path 加载真实 .soulrig 后默认自动启用 BaseIdle (free_idle)，不再跳过
        let (demo_doc, _, _) = studio_rig::create_demo_rig("SoulRig v4 终极联调", None).unwrap();
        let raw_bytes = write_soulrig_bytes(&demo_doc).unwrap();
        let tmp = make_temp_test_dir("v4_load");
        let model_path = tmp.join("yanqing-v4.soulrig");
        fs::write(&model_path, &raw_bytes).unwrap();

        let mut ctrl = SoulRigStageController::new(None, None, true);
        ctrl.load_model_from_path(&model_path)
            .expect("load model ok");
        ctrl.set_enabled(true);
        assert!(
            ctrl.is_base_idle_playing(),
            "加载模型后默认必须启用 BaseIdle (free_idle) 自然待机循环"
        );
        assert!(
            !ctrl.needs_floating_60fps(),
            "仅自然待机无主动表演时悬浮桌宠应允许降频节电"
        );

        // 2. 播放 v4 旗舰动作 heart_hands + point_explain + gentle_stretch 时严格放行鼠标追视 (GESTURE_PRESERVE_GAZE)
        let mut l2d = Live2DState::default();
        l2d.look_x = 0.85;
        l2d.look_y = -0.35;
        for v4_id in ["heart_hands", "point_explain", "gentle_stretch"] {
            assert!(ctrl.play_motion(v4_id));
            assert!(ctrl.is_gesture_motion_playing());
            assert!(ctrl.needs_floating_60fps());
            for _ in 0..25 {
                let frame = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
                assert!(frame.is_some());
            }
            let eye_x = ctrl
                .runtime
                .params
                .get(PARAM_EYE_BALL_X)
                .copied()
                .unwrap_or(0.0);
            assert!(
                eye_x > 0.35,
                "播放 v4 动作 {v4_id} 时绝不能吞噬鼠标追视 ParamEyeBallX，实测 {eye_x}"
            );
        }

        // 3. 6 套手势切换 API + 80ms 平滑过渡校验
        assert_eq!(HAND_GESTURE_SPECS.len(), 6);
        ctrl.stop_motion();
        for _ in 0..20 {
            let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        }
        for spec in HAND_GESTURE_SPECS.iter().rev() {
            ctrl.set_hand_gesture(spec.slot);
            assert_eq!(ctrl.current_hand_gesture(), spec.slot);
            for _ in 0..10 {
                let _ = ctrl.step_and_evaluate(&l2d, 0.016);
            }
            let gl = ctrl
                .runtime
                .params
                .get(PARAM_HAND_L_GESTURE)
                .copied()
                .unwrap_or(-1.0);
            let gr = ctrl
                .runtime
                .params
                .get(PARAM_HAND_R_GESTURE)
                .copied()
                .unwrap_or(-1.0);
            let expected = spec.slot as f32;
            assert!(
                (gl - expected).abs() < 0.05 && (gr - expected).abs() < 0.05,
                "手势槽 {} 应在 80ms 过渡后准确写入左右手参数，实测 L={gl}, R={gr}",
                spec.slot
            );
        }

        // 4. 四界实时环境光色乘与底部羽化无缝融合配置校验
        for theme in ThemeId::ALL {
            let tp = theme.palette();
            let stage_amb = ambient_light_for_palette(&tp, true);
            assert_eq!(stage_amb.multiply, tp.ambient_mult);
            assert_eq!(stage_amb.screen, tp.ambient_screen);
            assert!(
                stage_amb.bottom_fade_start < stage_amb.bottom_fade_end,
                "主舞台与右翼舞台必须启用温和底部羽化"
            );
            assert!(
                (stage_amb.rim_color[3] - 0.0).abs() < 1e-6,
                "默认 rim_alpha 必须为 0.0 以杜绝半透明抗锯齿边缘假白边"
            );

            let float_amb = ambient_light_for_palette(&tp, false);
            assert_eq!(float_amb.multiply, tp.ambient_mult);
            assert_eq!(float_amb.screen, tp.ambient_screen);
            assert!(
                (float_amb.bottom_fade_start - 1.0).abs() < 1e-4
                    && (float_amb.bottom_fade_end - 1.0).abs() < 1e-4,
                "透明悬浮桌宠必须保持完整不裁底"
            );
        }

        // 5. AffectiveDirector 连续调制叠加校验（红晕 + 笑眼 + 视线偏置）
        ctrl.set_affective_modulation(AffectiveModulation {
            gaze_bias: [0.0, 0.30],
            nod_intensity: 0.65,
            blush_boost: 0.68,
            smile_boost: 0.72,
        });
        for _ in 0..25 {
            let _ = ctrl.step_and_evaluate(&l2d, 1.0 / 60.0);
        }
        let blush = ctrl
            .runtime
            .params
            .get(PARAM_CHEEK_BLUSH)
            .copied()
            .unwrap_or(0.0);
        assert!(blush > 0.45, "AffectiveModulation 红晕应生效，实测 {blush}");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_17_chinese_primary_rig_priority_mtime_override_and_grounded_stage_rect() {
        // 1. is_yanqing_named 与 choose_synced_filename 同时识别中英文主角色名称及自定义关键词
        assert!(is_yanqing_named("rig_aeff8c62", "主角色-Live2D工业80层v4"));
        assert!(is_yanqing_named("yanqing-v4", "默认角色"));
        assert!(is_yanqing_named("custom_id", "Yanqing Study"));
        assert!(is_preferred_rig_named_with_hint(
            "rig_custom",
            "星海伴侣-v4",
            Some("星海伴侣")
        ));
        assert!(!is_yanqing_named("whale_01", "深海鲸歌大肥鱼"));

        assert_eq!(
            choose_synced_filename("rig_aeff8c62", "主角色-Live2D工业80层v4"),
            PREFERRED_SOULRIG_FILENAME
        );
        assert_eq!(
            choose_synced_filename("whale_01", "深海鲸歌"),
            "whale_01.soulrig"
        );

        // 2. pick_best_studio_rig: 更新的中文主角色工程必须击败较早的旧英文 ID "yanqing-live"
        let rigs = vec![
            StudioRigSummary {
                id: "yanqing-live".to_string(),
                name: "墨曜旧版31层".to_string(),
                updated_at: "2026-12-05T04:00:00Z".to_string(),
            },
            StudioRigSummary {
                id: "rig_aeff8c62".to_string(),
                name: "主角色-Live2D工业80层v4".to_string(),
                updated_at: "2026-12-07T03:00:00Z".to_string(),
            },
        ];
        let picked = pick_best_studio_rig(&rigs).expect("must pick best studio rig");
        assert_eq!(picked.id, "rig_aeff8c62");

        // 3. discover_soulrig_models_in_dirs: 即使文件名是 rig_aeff8c62.soulrig，只要容器 META 为中文主角色且 mtime 更新，必须排在旧 yanqing-live.soulrig 之前！
        let tmp = make_temp_test_dir("cn_primary_mtime");
        let (mut old_doc, _, _) = studio_rig::create_demo_rig("旧版31层", None).unwrap();
        old_doc.id = "yanqing-live".to_string();
        let old_path = tmp.join(PREFERRED_SOULRIG_FILENAME);
        fs::write(&old_path, write_soulrig_bytes(&old_doc).unwrap()).unwrap();

        // 保证新文件具有严格更新的文件系统修改时间戳
        thread::sleep(Duration::from_millis(35));
        let (mut new_doc, _, _) = studio_rig::create_demo_rig("主角色-精品微动v4", None).unwrap();
        new_doc.id = "rig_aeff8c62".to_string();
        let new_path = tmp.join("rig_aeff8c62.soulrig");
        fs::write(&new_path, write_soulrig_bytes(&new_doc).unwrap()).unwrap();

        let discovered = discover_soulrig_models_in_dirs(&[tmp.clone()]);
        assert_eq!(discovered.len(), 2);
        assert!(discovered[0].is_preferred);
        assert!(discovered[1].is_preferred);
        assert_eq!(
            discovered[0].path, new_path,
            "mtime 更新的中文命名主角色模型绝不能被旧 yanqing-live.soulrig 截胡"
        );
        assert_eq!(discovered[0].name, "主角色-精品微动v4");

        // 4. 显式加载指定模型路径后，重新扫描不得篡改用户显式选中的模型
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.load_model_from_path(&old_path)
            .expect("explicit load old");
        assert_eq!(ctrl.active_model_path(), Some(old_path.as_path()));
        ctrl.rescan_and_autoload();
        assert_eq!(
            ctrl.active_model_path(),
            Some(old_path.as_path()),
            "rescan_and_autoload 必须尊重已显式加载的模型路径"
        );

        // 5. 主舞台 compute_stage_draw_rect 必须自然贴底落地（bottom_reserve == 0.0）
        let l2d = Live2DState::default();
        let stage_rect = Rect::from_min_size(pos2(0.0, 36.0), vec2(1280.0, 760.0));
        let draw_rect = ctrl.compute_stage_draw_rect(stage_rect, stage_rect.center(), &l2d);
        assert!(
            (draw_rect.bottom() - stage_rect.bottom()).abs() < 1e-3,
            "主舞台立绘底边必须贴底自然落地，stage_bottom={}, draw_bottom={}",
            stage_rect.bottom(),
            draw_rect.bottom()
        );

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_18_soulrig_v5_and_v1_dual_format_loading_and_draft_marking() {
        use studio_rig::autorig::{auto_rig_from_layers, AutoRigOptions};
        use studio_rig::container_v5::{write_soulrig_v5_bytes, PackV5Options};
        use studio_rig::decomposer_v5::{
            compute_alpha_coverage, sha256_hex, BackendProvenance, FaceAnchorSetV5,
            LayerSemanticManifestV5, LayerSpecV5, MANIFEST_V5_SCHEMA,
        };
        use studio_rig::ir::{BlendMode, BodySide, SemanticPart};
        use studio_rig::psd::{psd_key_from_blend_mode, PsdLayer};
        use studio_rig::qa_gate::{run_qa_gates, QaGateBudget, RgbaLayerData};

        let tmp = make_temp_test_dir("dual_v5_v1_load");

        // 1) 构造通过 5 项 QA 门禁的真实发布级 SOULRIG5 模型
        let solid = |w: u32, h: u32, col: [u8; 4]| -> Vec<u8> {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for _ in 0..(w * h) {
                out.extend_from_slice(&col);
            }
            out
        };
        let defs: Vec<(
            &str,
            SemanticPart,
            BodySide,
            i32,
            i32,
            i32,
            u32,
            u32,
            [u8; 4],
            Option<[f32; 2]>,
        )> = vec![
            (
                "hair_back",
                SemanticPart::HairBack,
                BodySide::Center,
                10,
                50,
                24,
                156,
                200,
                [38, 48, 82, 255],
                None,
            ),
            (
                "body",
                SemanticPart::Body,
                BodySide::Center,
                20,
                74,
                152,
                108,
                96,
                [56, 74, 128, 255],
                None,
            ),
            (
                "neck",
                SemanticPart::Neck,
                BodySide::Center,
                30,
                114,
                134,
                28,
                28,
                [242, 212, 194, 255],
                None,
            ),
            (
                "face",
                SemanticPart::Face,
                BodySide::Center,
                40,
                78,
                48,
                100,
                94,
                [248, 222, 204, 255],
                None,
            ),
            (
                "mouth_interior",
                SemanticPart::MouthInterior,
                BodySide::Center,
                46,
                116,
                116,
                24,
                10,
                [148, 56, 72, 255],
                Some([128.0, 121.0]),
            ),
            (
                "mouth_lip",
                SemanticPart::MouthLip,
                BodySide::Center,
                50,
                116,
                118,
                24,
                6,
                [188, 92, 104, 255],
                Some([128.0, 121.0]),
            ),
            (
                "eye_white_left",
                SemanticPart::EyeWhiteLeft,
                BodySide::Left,
                52,
                140,
                82,
                24,
                18,
                [245, 245, 250, 255],
                Some([152.0, 91.0]),
            ),
            (
                "eye_white_right",
                SemanticPart::EyeWhiteRight,
                BodySide::Right,
                53,
                92,
                82,
                24,
                18,
                [245, 245, 250, 255],
                Some([104.0, 91.0]),
            ),
            (
                "eye_iris_left",
                SemanticPart::EyeIrisLeft,
                BodySide::Left,
                56,
                146,
                85,
                12,
                12,
                [48, 72, 150, 255],
                Some([152.0, 91.0]),
            ),
            (
                "eye_iris_right",
                SemanticPart::EyeIrisRight,
                BodySide::Right,
                57,
                98,
                85,
                12,
                12,
                [48, 72, 150, 255],
                Some([104.0, 91.0]),
            ),
            (
                "eye_lash_left",
                SemanticPart::EyeLashLeft,
                BodySide::Left,
                62,
                138,
                80,
                28,
                6,
                [30, 34, 48, 255],
                None,
            ),
            (
                "eye_lash_right",
                SemanticPart::EyeLashRight,
                BodySide::Right,
                63,
                90,
                80,
                28,
                6,
                [30, 34, 48, 255],
                None,
            ),
            (
                "hair_front",
                SemanticPart::HairFront,
                BodySide::Center,
                76,
                72,
                34,
                112,
                38,
                [44, 56, 96, 255],
                None,
            ),
        ];
        let mut layers = Vec::new();
        let mut rgba_map = HashMap::new();
        for (id, sem, side, z, l, t, w, h, col, anchor) in defs {
            let rgba = solid(w, h, col);
            let bbox = [l, t, l + w as i32, t + h as i32];
            layers.push(LayerSpecV5 {
                id: id.to_string(),
                name: id.to_string(),
                semantic: sem,
                side,
                z_order: z,
                bbox,
                pixel_sha256: sha256_hex(&rgba),
                alpha_coverage: compute_alpha_coverage(&rgba, w, h),
                mask_target: None,
                required_anchor: anchor,
                occlusion_inpainted: true,
                inpaint_region_bbox: Some(bbox),
                confidence: 0.96,
                batch_group: "unit_fixture".to_string(),
                alignment_ncc: 0.99,
                alignment_offset: [0.0, 0.0],
                fringe_cleaned_ratio: 0.0,
                revision: 1,
                occlusion_behind: Vec::new(),
            });
            rgba_map.insert(
                id.to_string(),
                RgbaLayerData {
                    left: l,
                    top: t,
                    width: w,
                    height: h,
                    rgba,
                },
            );
        }
        let manifest = LayerSemanticManifestV5 {
            schema: MANIFEST_V5_SCHEMA.to_string(),
            canvas_width: 256,
            canvas_height: 256,
            color_space: "sRGB".to_string(),
            source_sha256: sha256_hex(b"desktop_dual_v5_v1"),
            source_transform: None,
            backend: BackendProvenance {
                backend_id: "see_through_local".to_string(),
                model_version: "local-v2.1".to_string(),
                device: "cpu".to_string(),
                mode: "local".to_string(),
                batch_count: 1,
                limitations: Vec::new(),
            },
            face_anchors: Some(FaceAnchorSetV5 {
                left_eye_center: [152.0, 91.0],
                right_eye_center: [104.0, 91.0],
                left_eye_box: [140.0, 82.0, 164.0, 100.0],
                right_eye_box: [92.0, 82.0, 116.0, 100.0],
                mouth_center: [128.0, 121.0],
                mouth_width: 24.0,
            }),
            layers,
            repair_history: Vec::new(),
            warnings: Vec::new(),
        };
        let mut sorted_layers = manifest.layers.clone();
        sorted_layers.sort_by_key(|l| l.z_order);
        let psd_layers: Vec<PsdLayer> = sorted_layers
            .iter()
            .enumerate()
            .map(|(idx, l)| {
                let img = &rgba_map[&l.id];
                PsdLayer {
                    name: l.name.clone(),
                    folder_path: Vec::new(),
                    left: img.left,
                    top: img.top,
                    width: img.width,
                    height: img.height,
                    opacity: 255,
                    visible: true,
                    clipping: false,
                    blend_mode: BlendMode::Normal,
                    raw_blend_key: psd_key_from_blend_mode(BlendMode::Normal),
                    layer_id: Some((idx + 1) as u32),
                    rgba: img.rgba.clone(),
                }
            })
            .collect();
        let auto_opts = AutoRigOptions {
            project_name: "灵境五代测试模型".to_string(),
            hide_mouth_interior_when_closed: true,
            ..Default::default()
        };
        let mut v5_doc = auto_rig_from_layers(
            &psd_layers,
            manifest.canvas_width,
            manifest.canvas_height,
            &auto_opts,
            None,
        )
        .expect("auto_rig_from_layers for v5 test");
        v5_doc.id = "rig-v5-prod".to_string();
        v5_doc.name = "灵境五代测试模型".to_string();
        let passing_qa = run_qa_gates(
            &manifest,
            &rgba_map,
            Some(&v5_doc),
            &QaGateBudget::default(),
        );
        assert!(
            passing_qa.publishable,
            "qa tickets: {:?}",
            passing_qa.repair_tickets
        );
        let v5_pub_bytes = write_soulrig_v5_bytes(
            &v5_doc,
            &manifest,
            &passing_qa,
            &rgba_map,
            &PackV5Options::default(),
        )
        .expect("pack publishable SOULRIG5");
        assert_eq!(&v5_pub_bytes[0..8], SOULRIG5_MAGIC);

        let v5_pub_path = tmp.join("rig-v5-prod.soulrig");
        fs::write(&v5_pub_path, &v5_pub_bytes).unwrap();

        // 2) 构造未验收草稿 SOULRIG5（强制打草稿标记）
        let mut failing_qa = passing_qa.clone();
        failing_qa.publishable = false;
        let v5_draft_bytes = write_soulrig_v5_bytes(
            &v5_doc,
            &manifest,
            &failing_qa,
            &rgba_map,
            &PackV5Options {
                allow_draft_unverified: true,
                ..PackV5Options::default()
            },
        )
        .expect("pack draft SOULRIG5");
        let v5_draft_path = tmp.join("rig-v5-draft.soulrig");
        fs::write(&v5_draft_path, &v5_draft_bytes).unwrap();

        // 3) 构造传统 SOULRIG1 v1 模型
        let (mut v1_doc, _, _) = studio_rig::create_demo_rig("传统一代模型", None).unwrap();
        v1_doc.id = "rig-v1-legacy".to_string();
        let v1_bytes = write_soulrig_bytes(&v1_doc).unwrap();
        let v1_path = tmp.join("rig-v1-legacy.soulrig");
        fs::write(&v1_path, &v1_bytes).unwrap();

        // 验证严格发布入口接受发布级 v5、拒绝草稿 v5
        let mut ctrl = SoulRigStageController::new(None, None, false);
        ctrl.load_publishable_model_from_path(&v5_pub_path)
            .expect("publishable SOULRIG5 must load");
        assert!(!ctrl.is_active_draft_unverified());
        assert!(ctrl.active_format_version().starts_with("5."));

        assert!(
            ctrl.load_publishable_model_from_path(&v5_draft_path)
                .is_err(),
            "strict publishable loader must reject unverified SOULRIG5 draft"
        );

        // 验证兼容入口加载草稿 v5 时诚实标注「未验收草稿」
        ctrl.load_model_from_path(&v5_draft_path)
            .expect("draft SOULRIG5 should load in compat mode");
        assert!(ctrl.is_active_draft_unverified());
        assert!(ctrl
            .last_status_note
            .as_deref()
            .unwrap_or("")
            .contains("未验收草稿"));

        // 验证传统 v1 兼容加载正常，且目录扫描可同时发现 v5 与 v1 并提取真实 META 名称
        ctrl.load_model_from_path(&v1_path)
            .expect("legacy SOULRIG1 must continue to load");
        assert!(!ctrl.is_active_draft_unverified());
        let discovered = discover_soulrig_models_in_dirs(&[tmp.clone()]);
        assert_eq!(discovered.len(), 3);
        assert!(discovered.iter().any(|m| m.name == "灵境五代测试模型"));
        assert!(discovered.iter().any(|m| m.name == "传统一代模型"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
