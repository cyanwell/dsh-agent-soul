//! `soul-stage` 混合双轨活体舞台核心引擎（`AgentSoulNative` 四位一体统一舞台架构）。
//!
//! 统一调度四大活体轨道：
//! 1. **单图即刻高定微动 (`ActorKind::SinglePortraitMicro`)**：
//!    自动将零白边透明立绘 (`portraits/<theme>.png` / `stage-mascot.png`) 包装为 `12x16` 非对称胸廓呼吸网格
//!    + 鼠标 2.5D 轻视差 + 脚底锚定落地 + 底部柔和羽化 + 皮肤环境光融合；
//! 2. **二游精品微动包 (`ActorKind::MicroRig`, `*.microrig`)**：
//!    主呼吸视差网格 + 亚像素同坐标锁位眼/口羽化差分 ROI + 外延发丝/晶蝶/鲸尾二阶动力学弹簧；
//! 3. **透明循环视频双缓冲 (`ActorKind::AlphaVideo`, `*.avloop`)**：
//!    Packed H.264（左 RGB + 8px Guard Band + 右全分辨率 Alpha）+ 后台零窗 `ffmpeg` 3 槽复用环
//!    + GLSL 330 单 Pass BT.709 扣 TV-Range `16/255` 去灰框 + First-Frame Barrier `250ms` 零黑闪交叉淡入；
//! 4. **多层骨骼网格 & Clean-Room 外置插件 (`ActorKind::SoulRig` / `ActorKind::ExternalPlugin`)**：
//!    无缝兼容 `SoulRigStageController` (`*.soulrig`) 与 `soul_stage_plugin_v1` C-ABI 动态插件 (`*.dll` / `*.moc3`)。

#![allow(dead_code, unused_imports)]

pub mod alpha_video;
pub mod external_slot;
pub mod gl_common;
pub mod micro_motion;
pub mod soulrig_actor;

use std::env;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use egui::{vec2, Painter, Rect};
use serde::{Deserialize, Serialize};
use studio_rig::ir::AmbientLightConfig;

use crate::affective::{AffectiveModulation, AffectiveState};
use crate::live2d::{Live2DAction, Live2DState};
use crate::theme::{active_motion_mode, MotionMode, ThemePalette};

pub use alpha_video::{
    decode_bt709_packed_pixel_cpu, discover_ffmpeg_binary, AlphaVideoActor,
    AlphaVideoPlaybackPhase, AvLoopManifest, Yuv420TripleRing, DEFAULT_GUARD_BAND_PX,
};
pub use external_slot::{
    ExternalSlotActor, PluginDrawCmdV1, PluginDrawListV1, PluginFrameInputV1, PluginTextureDescV1,
    PluginVertexV1, SoulStagePluginEntryFn, SoulStagePluginVTableV1, PLUGIN_BLEND_ADD,
    PLUGIN_BLEND_MULTIPLY, PLUGIN_BLEND_NORMAL, PLUGIN_BLEND_SCREEN, SOUL_STAGE_ABI_VERSION_V1,
    SOUL_STAGE_ENTRY_SYMBOL,
};
pub use gl_common::{compute_grounded_contain_rect, glow, StageGlStateGuard, StageGlViewport};
pub use micro_motion::{
    pack_microrig_container, unpack_microrig_container, MicroHitRegion, MicroMotionActor,
    MicroRigManifest, PoseVariantSpec, RoiPatchRole, RoiPatchSpec, SecondOrderSpring2D,
    SpringAppendageSpec, TransitionClipSpec, GRID_COLS, GRID_ROWS, MAX_BLOB_COUNT, MICRORIG_MAGIC,
    POSE_CROSSFADE_DURATION_SEC,
};
pub use soulrig_actor::SoulRigStageActor;

/// 默认开源主题标识（`AbyssalBiolume` 深海鲸歌 · 开源大肥鱼）。
pub const DEFAULT_OPEN_SOURCE_THEME_SLUG: &str = "abyssal-biolume";

/// 舞台角色底部柔和羽化配置（归一化画布纵向坐标：`0.0` 顶部 -> `1.0` 底部）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BottomFeather {
    pub start_y: f32,
    pub end_y: f32,
}

impl BottomFeather {
    /// 不启用底部羽化（用于透明悬浮桌宠或需要完整脚尖轮廓的场景）。
    pub const NONE: Self = Self {
        start_y: 1.0,
        end_y: 1.0,
    };

    /// 主舞台柔和底部羽化默认值（`0.86 -> 0.995` 自然融入舞台底色）。
    pub const STAGE_SOFT: Self = Self {
        start_y: 0.86,
        end_y: 0.995,
    };

    pub const fn new(start_y: f32, end_y: f32) -> Self {
        Self { start_y, end_y }
    }

    #[inline]
    pub fn is_enabled(self) -> bool {
        self.start_y.is_finite()
            && self.end_y.is_finite()
            && self.end_y > self.start_y + 0.0005
            && self.start_y < 0.9995
    }
}

impl Default for BottomFeather {
    fn default() -> Self {
        Self::STAGE_SOFT
    }
}

/// 实时皮肤环境光融合参数（与具体主题枚举解耦，兼容任意数量的主题扩展）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StageAmbientTint {
    pub multiply: [f32; 3],
    pub screen: [f32; 3],
    pub opacity: f32,
}

impl StageAmbientTint {
    pub const IDENTITY: Self = Self {
        multiply: [1.0, 1.0, 1.0],
        screen: [0.0, 0.0, 0.0],
        opacity: 1.0,
    };

    pub fn from_palette(tp: &ThemePalette) -> Self {
        Self {
            multiply: tp.ambient_mult,
            screen: tp.ambient_screen,
            opacity: 1.0,
        }
    }

    pub fn from_ambient_config(cfg: AmbientLightConfig) -> Self {
        Self {
            multiply: cfg.multiply,
            screen: cfg.screen,
            opacity: 1.0,
        }
    }
}

impl Default for StageAmbientTint {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// 活体演员渲染轨道类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActorKind {
    SinglePortraitMicro,
    MicroRig,
    AlphaVideo,
    SoulRig,
    ExternalPlugin,
}

impl ActorKind {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::SinglePortraitMicro => "高定微动立绘",
            Self::MicroRig => "精品分层微动",
            Self::AlphaVideo => "透明循环视频",
            Self::SoulRig => "SoulRig 骨骼活体",
            Self::ExternalPlugin => "外置骨骼插件",
        }
    }
}

/// 演员支持的能力声明矩阵。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ActorCapabilities {
    pub kind: Option<ActorKind>,
    pub supports_gaze_follow: bool,
    pub supports_lip_sync: bool,
    pub supports_blink: bool,
    pub supports_motions: bool,
    pub supports_hit_regions: bool,
    pub supports_transparent_companion: bool,
    pub prefers_60fps_when_idle: bool,
}

/// 每帧输入给 `StageActor` 的统一声画情绪、追视、口型与环境光帧上下文。
#[derive(Debug, Clone, PartialEq)]
pub struct StageAffectiveInput {
    pub frame_id: u64,
    pub dt: f32,
    /// 归一化鼠标视线目标 `[-1.0, 1.0]`（`+X` 向右，`+Y` 向上）
    pub gaze_xy: [f32; 2],
    pub action: Live2DAction,
    pub affective_state: AffectiveState,
    pub modulation: AffectiveModulation,
    pub lip_energy: f32,
    pub speaking: bool,
    pub zen_mode: bool,
    pub ambient: StageAmbientTint,
    pub bottom_feather: BottomFeather,
    pub motion_mode: MotionMode,
}

impl Default for StageAffectiveInput {
    fn default() -> Self {
        Self {
            frame_id: 1,
            dt: 1.0 / 60.0,
            gaze_xy: [0.0, 0.0],
            action: Live2DAction::Idle,
            affective_state: AffectiveState::Idle,
            modulation: AffectiveModulation::ZERO,
            lip_energy: 0.0,
            speaking: false,
            zen_mode: false,
            ambient: StageAmbientTint::IDENTITY,
            bottom_feather: BottomFeather::STAGE_SOFT,
            motion_mode: MotionMode::Full,
        }
    }
}

impl StageAffectiveInput {
    /// 从现有 `Live2DState`、`AffectiveDirector` 输出与 `ThemePalette` 一键构造当前帧输入。
    #[allow(clippy::too_many_arguments)]
    pub fn from_live2d(
        frame_id: u64,
        dt: f32,
        live2d: &Live2DState,
        affective_state: AffectiveState,
        modulation: AffectiveModulation,
        zen_mode: bool,
        palette: &ThemePalette,
        bottom_feather: BottomFeather,
    ) -> Self {
        let speaking = live2d.streaming_speaking || live2d.mouth_val > 0.015;
        Self {
            frame_id,
            dt,
            gaze_xy: [
                live2d.look_x.clamp(-1.0, 1.0),
                (-live2d.look_y).clamp(-1.0, 1.0),
            ],
            action: live2d.action,
            affective_state,
            modulation,
            lip_energy: live2d.mouth_val.clamp(0.0, 1.0),
            speaking,
            zen_mode,
            ambient: StageAmbientTint::from_palette(palette),
            bottom_feather,
            motion_mode: active_motion_mode(),
        }
    }
}

/// 舞台绘制视口描述（支持主舞台落地立绘、Chat 右侧伴随画中画与透明桌宠）。
#[derive(Debug, Clone, Copy)]
pub struct StageRenderViewport {
    pub clip_rect: Rect,
    pub draw_rect: Rect,
    pub is_pip: bool,
}

/// 舞台触控命中交互返回结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageHitOutcome {
    pub region_id: String,
    pub label: String,
    pub motion_id: Option<String>,
    pub whisper: Option<String>,
}

/// 四位一体舞台统一演员契约。
pub trait StageActor: Send {
    fn actor_id(&self) -> &str;
    fn display_name(&self) -> &str;
    fn kind(&self) -> ActorKind;
    fn capabilities(&self) -> ActorCapabilities;
    fn canvas_size(&self) -> [u32; 2];
    fn estimated_vram_bytes(&self) -> u64;
    fn needs_continuous_60fps(&self) -> bool;

    fn step(&mut self, input: &StageAffectiveInput);

    fn paint_gl(
        &mut self,
        painter: &Painter,
        viewport: StageRenderViewport,
        input: &StageAffectiveInput,
    ) -> bool;

    fn trigger_motion(&mut self, motion_id: &str) -> bool {
        let _ = motion_id;
        false
    }

    fn hit_test_and_interact(&mut self, nx: f32, ny: f32) -> Option<StageHitOutcome> {
        let _ = (nx, ny);
        None
    }

    fn take_gl_cleanup(&mut self) -> Option<Box<dyn FnOnce(&glow::Context) + Send + 'static>> {
        None
    }

    fn destroy_gl(&mut self, gl: &glow::Context);
}

type GlCleanupFn = Box<dyn FnOnce(&glow::Context) + Send + 'static>;

/// 统一活体舞台总控制器：负责活跃 `StageActor` 管理、跨视口 `frame_id` 去重、
/// 热切换 GPU 延迟垃圾回收与按主题自动探测（`.microrig` / `.avloop` / `.soulrig` / 单图微动立绘）。
pub struct StageController {
    has_gl: bool,
    active_theme_slug: String,
    active_source_path: Option<PathBuf>,
    active_actor: Option<Box<dyn StageActor>>,
    last_stepped_frame_id: u64,
    step_execution_count: u64,
    last_input: StageAffectiveInput,
    pending_gl_cleanups: Arc<Mutex<Vec<GlCleanupFn>>>,
    last_error: Option<String>,
}

impl StageController {
    pub fn new(has_gl: bool) -> Self {
        Self {
            has_gl,
            active_theme_slug: DEFAULT_OPEN_SOURCE_THEME_SLUG.to_string(),
            active_source_path: None,
            active_actor: None,
            last_stepped_frame_id: 0,
            step_execution_count: 0,
            last_input: StageAffectiveInput::default(),
            pending_gl_cleanups: Arc::new(Mutex::new(Vec::new())),
            last_error: None,
        }
    }

    #[inline]
    pub fn active_theme_slug(&self) -> &str {
        &self.active_theme_slug
    }

    #[inline]
    pub fn active_source_path(&self) -> Option<&Path> {
        self.active_source_path.as_deref()
    }

    #[inline]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    #[inline]
    pub fn active_actor(&self) -> Option<&dyn StageActor> {
        self.active_actor.as_deref()
    }

    #[inline]
    pub fn active_actor_mut(&mut self) -> Option<&mut (dyn StageActor + '_)> {
        match self.active_actor.as_mut() {
            Some(b) => Some(b.as_mut()),
            None => None,
        }
    }

    pub fn active_kind(&self) -> Option<ActorKind> {
        self.active_actor.as_ref().map(|a| a.kind())
    }

    pub fn capabilities(&self) -> ActorCapabilities {
        self.active_actor
            .as_ref()
            .map(|a| a.capabilities())
            .unwrap_or_default()
    }

    pub fn estimated_vram_bytes(&self) -> u64 {
        self.active_actor
            .as_ref()
            .map(|a| a.estimated_vram_bytes())
            .unwrap_or(0)
    }

    pub fn needs_continuous_60fps(&self) -> bool {
        self.active_actor
            .as_ref()
            .is_some_and(|a| a.needs_continuous_60fps())
    }

    pub fn step_execution_count(&self) -> u64 {
        self.step_execution_count
    }

    pub fn pending_cleanup_count(&self) -> usize {
        self.pending_gl_cleanups
            .lock()
            .ok()
            .map(|q| q.len())
            .unwrap_or(0)
    }

    /// 安装新的活跃 `StageActor`，自动将旧演员的 OpenGL 句柄移入延迟销毁队列（零显存泄漏）。
    pub fn install_actor(&mut self, actor: Box<dyn StageActor>) {
        self.retire_current_actor();
        self.active_actor = Some(actor);
        self.last_stepped_frame_id = 0;
        self.last_error = None;
    }

    /// 卸载当前演员并排队回收其 GPU 资源。
    pub fn clear_actor(&mut self) {
        self.retire_current_actor();
        self.active_source_path = None;
        self.last_stepped_frame_id = 0;
    }

    fn retire_current_actor(&mut self) {
        if let Some(mut old) = self.active_actor.take() {
            if let Some(cleanup) = old.take_gl_cleanup() {
                if let Ok(mut queue) = self.pending_gl_cleanups.lock() {
                    queue.push(cleanup);
                }
            }
        }
    }

    /// 将内存中的单张高精透明 PNG/WebP 立绘直接装载为 `12x16` 呼吸视差微动演员。
    pub fn load_single_portrait_png(
        &mut self,
        actor_id: impl Into<String>,
        png_bytes: &[u8],
    ) -> Result<(), String> {
        let actor = MicroMotionActor::from_single_portrait_png(actor_id, png_bytes)?;
        self.active_source_path = None;
        self.install_actor(Box::new(actor));
        Ok(())
    }

    /// 根据文件或目录自动识别格式并热切换舞台演员：
    /// `.microrig` -> `MicroMotionActor`；
    /// `.avloop` / `avloop.json` / `.mp4` -> `AlphaVideoActor`；
    /// `.soulrig` -> `SoulRigStageActor`；
    /// `.dll` / `.moc3` / `.inx` -> `ExternalSlotActor`；
    /// `.png` / `.webp` / `.jpg` -> 自动包装为单图呼吸微动 `MicroMotionActor::from_single_portrait_file`！
    pub fn load_from_path(&mut self, path: &Path) -> Result<ActorKind, String> {
        let meta = match gl_common::verify_path_no_symlink(path) {
            Ok(m) => m,
            Err(err) => {
                self.last_error = Some(err.clone());
                return Err(err);
            }
        };

        let actor_res: Result<Box<dyn StageActor>, String> = if meta.is_dir() {
            if path.join("microrig.json").is_file() {
                MicroMotionActor::from_path(path).map(|a| Box::new(a) as Box<dyn StageActor>)
            } else if path.join("avloop.json").is_file()
                || path.join("stage_loop.json").is_file()
                || path.join("active_stage_loop.json").is_file()
            {
                AlphaVideoActor::from_path(path).map(|a| Box::new(a) as Box<dyn StageActor>)
            } else {
                Err(format!(
                    "目录缺少 microrig.json / avloop.json / stage_loop.json 清单: {}",
                    path.display()
                ))
            }
        } else {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();

            if matches!(
                file_name.as_str(),
                "avloop.json" | "stage_loop.json" | "active_stage_loop.json"
            ) || ext == "mp4"
                || ext == "avloop"
            {
                AlphaVideoActor::from_path(path).map(|a| Box::new(a) as Box<dyn StageActor>)
            } else if file_name == "microrig.json" || ext == "microrig" {
                MicroMotionActor::from_path(path).map(|a| Box::new(a) as Box<dyn StageActor>)
            } else if ext == "soulrig" {
                SoulRigStageActor::from_soulrig_path(path, self.has_gl)
                    .map(|a| Box::new(a) as Box<dyn StageActor>)
            } else if matches!(ext.as_str(), "dll" | "moc3" | "inx" | "inp")
                || file_name.ends_with(".model3.json")
            {
                ExternalSlotActor::from_path(path).map(|a| Box::new(a) as Box<dyn StageActor>)
            } else if matches!(ext.as_str(), "png" | "webp" | "jpg" | "jpeg") {
                MicroMotionActor::from_single_portrait_file(path)
                    .map(|a| Box::new(a) as Box<dyn StageActor>)
            } else {
                Err(format!("不支持的舞台资产格式: {}", path.display()))
            }
        };

        match actor_res {
            Ok(actor) => {
                let kind = actor.kind();
                self.install_actor(actor);
                self.active_source_path = Some(path.to_path_buf());
                Ok(kind)
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                Err(err)
            }
        }
    }

    /// 按皮肤主题标识（默认开源主题 `abyssal-biolume`）在候选根目录下自动探测并热加载最佳舞台角色：
    /// 优先级：`.microrig` > `.avloop` > `.soulrig` > `portraits/<theme>.png` 单图高定微动 > `stage-mascot.png` 通用立绘微动。
    pub fn load_for_theme_slug(
        &mut self,
        theme_slug: &str,
        explicit_roots: &[PathBuf],
    ) -> Result<ActorKind, String> {
        let clean_slug = normalize_theme_slug(theme_slug);
        self.active_theme_slug = clean_slug.clone();
        let slug_variants = build_theme_slug_candidates(&clean_slug);
        let roots = if explicit_roots.is_empty() {
            collect_default_stage_roots()
        } else {
            explicit_roots.to_vec()
        };

        // 1. 精品分层微动 (.microrig 容器或目录)
        for root in &roots {
            for slug in &slug_variants {
                for cand in [
                    root.join("microrig").join(format!("{slug}.microrig")),
                    root.join("avatars")
                        .join("microrig")
                        .join(format!("{slug}.microrig")),
                    root.join(format!("{slug}.microrig")),
                ] {
                    if path_exists_safe(&cand) {
                        if let Ok(k) = self.load_from_path(&cand) {
                            return Ok(k);
                        }
                    }
                }
            }
        }

        // 2. 透明循环视频 (.avloop 目录或 .avloop.mp4)
        for root in &roots {
            for slug in &slug_variants {
                for cand in [
                    root.join("avloop").join(format!("{slug}.avloop")),
                    root.join("avatars")
                        .join("avloop")
                        .join(format!("{slug}.avloop")),
                    root.join("avloop").join(format!("{slug}.avloop.mp4")),
                ] {
                    if path_exists_safe(&cand) {
                        if let Ok(k) = self.load_from_path(&cand) {
                            return Ok(k);
                        }
                    }
                }
            }
        }

        // 3. SoulRig 骨骼模型 (.soulrig)
        for root in &roots {
            for slug in &slug_variants {
                for cand in [
                    root.join("soulrig").join(format!("{slug}.soulrig")),
                    root.join("avatars")
                        .join("soulrig")
                        .join(format!("{slug}.soulrig")),
                    root.join(format!("{slug}.soulrig")),
                ] {
                    if path_exists_safe(&cand) {
                        if let Ok(k) = self.load_from_path(&cand) {
                            return Ok(k);
                        }
                    }
                }
            }
        }

        // 4. 高精零白边透明静态立绘自动包装为 12x16 呼吸视差微动 (portraits/<theme>.png / .webp)
        for root in &roots {
            for slug in &slug_variants {
                for ext in ["png", "webp"] {
                    for cand in [
                        root.join("portraits").join(format!("{slug}.{ext}")),
                        root.join("avatars")
                            .join("portraits")
                            .join(format!("{slug}.{ext}")),
                        root.join(format!("{slug}.{ext}")),
                    ] {
                        if path_exists_safe(&cand) {
                            if let Ok(k) = self.load_from_path(&cand) {
                                return Ok(k);
                            }
                        }
                    }
                }
            }
        }

        // 5. 开源通用主视觉兜底立绘 (stage-mascot.png / .webp)
        for root in &roots {
            for ext in ["png", "webp"] {
                for cand in [
                    root.join("portraits").join(format!("stage-mascot.{ext}")),
                    root.join("avatars").join(format!("stage-mascot.{ext}")),
                    root.join(format!("stage-mascot.{ext}")),
                ] {
                    if path_exists_safe(&cand) {
                        if let Ok(k) = self.load_from_path(&cand) {
                            return Ok(k);
                        }
                    }
                }
            }
        }

        let err = format!("未在候选资源目录中找到主题 '{clean_slug}' 的可用舞台资产");
        self.last_error = Some(err.clone());
        Err(err)
    }

    /// 计算当前活跃演员在 `stage_rect` 中自然贴底落地 (`bottom_reserve = 0.0`) 的绘制框。
    pub fn compute_grounded_draw_rect(&self, stage_rect: Rect, sway_x: f32) -> Rect {
        let [cw, ch] = self
            .active_actor
            .as_ref()
            .map(|a| a.canvas_size())
            .unwrap_or([1024, 1536]);
        compute_grounded_contain_rect(stage_rect, cw, ch, 0.0, sway_x)
    }

    /// 按 `frame_id` 严格去重推进物理与动画：同一渲染帧内无论多少个视口请求，仅执行一次 `step()`！
    pub fn step_frame_dedup(&mut self, input: &StageAffectiveInput) -> bool {
        let Some(actor) = self.active_actor.as_mut() else {
            return false;
        };
        if input.frame_id != 0 && self.last_stepped_frame_id == input.frame_id {
            return false;
        }
        actor.step(input);
        self.last_stepped_frame_id = input.frame_id;
        self.step_execution_count = self.step_execution_count.saturating_add(1);
        self.last_input = input.clone();
        true
    }

    /// 同步最新情绪与口型上下文（供 Chat 右翼或独立悬浮桌宠在主舞台未显示时继承最新状态）。
    pub fn sync_companion_input(&mut self, input: &StageAffectiveInput) {
        self.last_input = input.clone();
    }

    /// 渲染舞台角色至指定视口（自动处理已退役演员的延迟 GPU 清理 + 帧号去重步进）。
    pub fn paint_stage(
        &mut self,
        painter: &Painter,
        viewport: StageRenderViewport,
        input: &StageAffectiveInput,
    ) -> bool {
        self.schedule_drain_gl_cleanups(painter, viewport.clip_rect);
        if !self.has_gl {
            let _ = self.step_frame_dedup(input);
            return false;
        }
        let _ = self.step_frame_dedup(input);
        let Some(actor) = self.active_actor.as_mut() else {
            return false;
        };
        actor.paint_gl(painter, viewport, input)
    }

    /// 面向 Chat 右翼与透明悬浮桌宠的极简三端复用落地渲染接口：
    /// - 复用当前已装载的 `.microrig` / 活体演员，支持 `BottomFeather::NONE` 零黑框落地渲染；
    /// - 自动基于 `painter.ctx().cumulative_pass_nr()` 去重，同一帧若主舞台已步进物理绝不重复步进；
    /// - 若本帧尚未步进（如 Chat 页右翼或独立悬浮窗），自动采样鼠标相对视线与当前主题环境光推进物理。
    pub fn paint_companion_stage(
        &mut self,
        painter: &Painter,
        stage_rect: Rect,
        bottom_feather: BottomFeather,
    ) -> bool {
        if stage_rect.width() < 8.0 || stage_rect.height() < 8.0 || self.active_actor.is_none() {
            return false;
        }
        let ctx = painter.ctx();
        let frame_id = ctx.cumulative_pass_nr().max(1);
        let (stable_dt, hover_pos) = ctx.input(|i| (i.stable_dt, i.pointer.hover_pos()));

        let mut input = self.last_input.clone();
        input.frame_id = frame_id;
        input.dt = if stable_dt.is_finite() && stable_dt > 0.0 {
            stable_dt.clamp(0.001, 0.05)
        } else {
            1.0 / 60.0
        };
        if let Some(pos) = hover_pos {
            let center = stage_rect.center();
            let half_w = (stage_rect.width() * 0.5).max(1.0);
            let half_h = (stage_rect.height() * 0.5).max(1.0);
            let gx = ((pos.x - center.x) / half_w).clamp(-1.0, 1.0);
            let gy = ((center.y - pos.y) / half_h).clamp(-1.0, 1.0);
            input.gaze_xy = [gx, gy];
        }
        let tp = crate::theme::active_palette();
        input.ambient = StageAmbientTint::from_palette(&tp);
        input.bottom_feather = bottom_feather;

        let draw_rect = self.compute_grounded_draw_rect(stage_rect, 0.0);
        let viewport = StageRenderViewport {
            clip_rect: stage_rect,
            draw_rect,
            is_pip: false,
        };
        self.paint_stage(painter, viewport, &input)
    }

    /// 供独立透明悬浮桌宠 Viewport 调用的零黑框落地渲染接口（强制 `BottomFeather::NONE` + 帧号去重）。
    pub fn paint_floating_transparent(
        &mut self,
        painter: &Painter,
        stage_rect: Rect,
        input: &StageAffectiveInput,
    ) -> bool {
        if stage_rect.width() < 8.0 || stage_rect.height() < 8.0 || self.active_actor.is_none() {
            return false;
        }
        let mut eff_input = input.clone();
        eff_input.bottom_feather = BottomFeather::NONE;
        let draw_rect = self.compute_grounded_draw_rect(stage_rect, 0.0);
        let viewport = StageRenderViewport {
            clip_rect: stage_rect,
            draw_rect,
            is_pip: false,
        };
        self.paint_stage(painter, viewport, &eff_input)
    }

    pub fn trigger_motion(&mut self, motion_id: &str) -> bool {
        self.active_actor
            .as_mut()
            .is_some_and(|a| a.trigger_motion(motion_id))
    }

    pub fn hit_test_and_interact(&mut self, nx: f32, ny: f32) -> Option<StageHitOutcome> {
        self.active_actor
            .as_mut()
            .and_then(|a| a.hit_test_and_interact(nx, ny))
    }

    /// 主动在当前渲染帧派发待执行的 OpenGL 纹理/缓冲区回收回调（供切入低功耗模式卸载活体后立即归还显存）。
    pub fn flush_pending_gl_cleanups(&self, painter: &Painter, anchor: Rect) {
        self.schedule_drain_gl_cleanups(painter, anchor);
    }

    fn schedule_drain_gl_cleanups(&self, painter: &Painter, anchor: Rect) {
        if !self.has_gl || self.pending_cleanup_count() == 0 {
            return;
        }
        let queue_arc = Arc::clone(&self.pending_gl_cleanups);
        let tiny_rect = Rect::from_min_size(anchor.min, vec2(1.0, 1.0));
        let callback = egui::PaintCallback {
            rect: tiny_rect,
            callback: Arc::new(eframe::egui_glow::CallbackFn::new(
                move |_info, gl_painter| {
                    let gl = gl_painter.gl();
                    if let Ok(mut queue) = queue_arc.lock() {
                        for job in queue.drain(..) {
                            job(gl);
                        }
                    }
                },
            )),
        };
        painter.add(callback);
    }

    /// 应用退出时在 `eframe::App::on_exit(Some(gl))` 中彻底释放全部待清理与当前活跃的 GPU 资源。
    pub fn destroy_gl(&mut self, gl: &glow::Context) {
        if let Ok(mut queue) = self.pending_gl_cleanups.lock() {
            for job in queue.drain(..) {
                job(gl);
            }
        }
        if let Some(mut actor) = self.active_actor.take() {
            actor.destroy_gl(gl);
        }
    }
}

fn normalize_theme_slug(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_OPEN_SOURCE_THEME_SLUG.to_string();
    }
    let mut out = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if matches!(ch, '-' | '_' | ' ') && !out.ends_with('-') {
            out.push('-');
        }
    }
    let cleaned = out.trim_matches('-');
    if cleaned.is_empty() {
        DEFAULT_OPEN_SOURCE_THEME_SLUG.to_string()
    } else {
        cleaned.to_string()
    }
}

fn build_theme_slug_candidates(slug: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_uniq = |s: String| {
        if !s.is_empty() && !out.contains(&s) {
            out.push(s);
        }
    };
    push_uniq(slug.to_string());
    push_uniq(slug.replace('-', "_"));

    if slug.contains("abyssal") || slug.contains("biolume") || slug.contains("whale") {
        push_uniq("abyssal-biolume".to_string());
        push_uniq("abyssal_biolume".to_string());
        push_uniq("deepseek-whale".to_string());
        push_uniq("whale".to_string());
    }
    if slug.contains("astral") || slug.contains("spatial") {
        push_uniq("spatial-astral-study".to_string());
        push_uniq("astral-liquid-glass".to_string());
    }
    if slug.contains("celadon") {
        push_uniq("neo-celadon-editorial".to_string());
    }
    if slug.contains("obsidian") || slug.contains("monolith") || slug.contains("prism") {
        push_uniq("obsidian-prism".to_string());
        push_uniq("kinetic-monolith".to_string());
    }
    out
}

fn path_exists_safe(path: &Path) -> bool {
    gl_common::verify_path_no_symlink(path).is_ok()
}

fn collect_default_stage_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };

    if let Ok(data_env) = env::var("AGENT_SOUL_DATA") {
        let trimmed = data_env.trim();
        if !trimmed.is_empty() {
            let base = PathBuf::from(trimmed);
            push_unique(base.join("avatars"));
            push_unique(base);
        }
    }
    if let Ok(cwd) = env::current_dir() {
        let mut cur: Option<&Path> = Some(cwd.as_path());
        for _ in 0..4 {
            if let Some(d) = cur {
                push_unique(d.join("src").join("web").join("avatars"));
                push_unique(d.join("src").join("web").join("assets"));
                push_unique(d.join("assets"));
                cur = d.parent();
            } else {
                break;
            }
        }
    }
    if let Ok(exe) = env::current_exe() {
        let mut cur = exe.parent();
        for _ in 0..4 {
            if let Some(d) = cur {
                push_unique(d.join("src").join("web").join("avatars"));
                push_unique(d.join("avatars"));
                push_unique(d.join("assets"));
                cur = d.parent();
            } else {
                break;
            }
        }
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;
    use std::collections::BTreeMap;
    use std::fs;
    use std::io::Cursor;
    use std::sync::atomic::{AtomicU64, Ordering};

    static STAGE_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn make_temp_stage_dir(tag: &str) -> PathBuf {
        let seq = STAGE_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!(
            "agentsoul_stage_mod_{tag}_{}_{}",
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&dir).expect("create temp stage dir");
        dir
    }

    fn make_png_bytes(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba(rgba));
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    #[test]
    fn test_stage_controller_default_open_source_theme_and_frame_dedup() {
        let mut ctrl = StageController::new(false);
        assert_eq!(ctrl.active_theme_slug(), DEFAULT_OPEN_SOURCE_THEME_SLUG);
        assert_eq!(DEFAULT_OPEN_SOURCE_THEME_SLUG, "abyssal-biolume");

        let png = make_png_bytes(400, 600, [44, 210, 225, 255]);
        ctrl.load_single_portrait_png("abyssal-biolume", &png)
            .expect("load portrait png");
        assert_eq!(ctrl.active_kind(), Some(ActorKind::SinglePortraitMicro));

        // 同一帧号 (frame_id = 42) 连续请求 3 次（模拟主舞台 + Chat PiP + 伴随小窗）：仅步进 1 次！
        let input_f42 = StageAffectiveInput {
            frame_id: 42,
            dt: 1.0 / 60.0,
            gaze_xy: [0.4, 0.2],
            ..Default::default()
        };
        assert!(ctrl.step_frame_dedup(&input_f42));
        assert!(!ctrl.step_frame_dedup(&input_f42));
        assert!(!ctrl.step_frame_dedup(&input_f42));
        assert_eq!(ctrl.step_execution_count(), 1);

        // 下一帧 (frame_id = 43) 正常步进
        let input_f43 = StageAffectiveInput {
            frame_id: 43,
            ..input_f42
        };
        assert!(ctrl.step_frame_dedup(&input_f43));
        assert_eq!(ctrl.step_execution_count(), 2);

        // 验证主舞台立绘矩形严格贴底落地 (bottom_reserve == 0.0)
        let stage_rect = Rect::from_min_size(pos2(20.0, 36.0), vec2(900.0, 720.0));
        let draw_rect = ctrl.compute_grounded_draw_rect(stage_rect, 0.0);
        assert!((draw_rect.bottom() - stage_rect.bottom()).abs() < 1e-4);
    }

    #[test]
    fn test_companion_stage_and_floating_transparent_dedup_no_double_step() {
        let mut ctrl = StageController::new(false);
        let png = make_png_bytes(320, 480, [110, 170, 240, 255]);
        ctrl.load_single_portrait_png("spatial-astral-study", &png)
            .expect("load companion portrait");

        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            ..Default::default()
        };
        // 热身两帧使 cumulative_pass_nr 离开 0/1 初值，模拟真实运行态
        let _ = ctx.run(raw.clone(), |_| {});
        let _ = ctx.run(raw.clone(), |_| {});

        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let stage_rect = Rect::from_min_size(pos2(480.0, 40.0), vec2(300.0, 520.0));
                let cur_pass = ctx.cumulative_pass_nr().max(1);
                let main_inp = StageAffectiveInput {
                    frame_id: cur_pass,
                    dt: 1.0 / 60.0,
                    gaze_xy: [0.3, 0.1],
                    ..Default::default()
                };
                // 同一帧：主舞台先步进 1 次
                assert!(ctrl.step_frame_dedup(&main_inp));
                assert_eq!(ctrl.step_execution_count(), 1);
                // 同一帧：Chat 右翼与透明悬浮桌宠继续绘制，绝不重复步进物理
                let _ = ctrl.paint_companion_stage(ui.painter(), stage_rect, BottomFeather::NONE);
                let _ = ctrl.paint_floating_transparent(ui.painter(), stage_rect, &main_inp);
                assert_eq!(ctrl.step_execution_count(), 1);
            });
        });

        // 下一帧独立调用 paint_companion_stage 时自动推进 1 次，且同帧二次调用去重
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let stage_rect = Rect::from_min_size(pos2(480.0, 40.0), vec2(300.0, 520.0));
                let _ = ctrl.paint_companion_stage(ui.painter(), stage_rect, BottomFeather::NONE);
                let _ =
                    ctrl.paint_companion_stage(ui.painter(), stage_rect, BottomFeather::STAGE_SOFT);
                assert_eq!(ctrl.step_execution_count(), 2);
            });
        });
    }

    #[test]
    fn test_hot_switch_portrait_to_microrig_to_avloop_to_soulrig() {
        let tmp = make_temp_stage_dir("hotswitch");
        let portraits_dir = tmp.join("portraits");
        let microrig_dir = tmp.join("microrig");
        let avloop_dir = tmp.join("avloop").join("abyssal-biolume.avloop");
        let soulrig_dir = tmp.join("soulrig");
        fs::create_dir_all(&portraits_dir).unwrap();
        fs::create_dir_all(&microrig_dir).unwrap();
        fs::create_dir_all(&avloop_dir).unwrap();
        fs::create_dir_all(&soulrig_dir).unwrap();

        let png = make_png_bytes(320, 480, [44, 230, 216, 255]);
        // 1. 仅存在 portraits/abyssal-biolume.png 时，自动包装为 SinglePortraitMicro 高定微动立绘！
        let portrait_path = portraits_dir.join("abyssal-biolume.png");
        fs::write(&portrait_path, &png).unwrap();

        let mut ctrl = StageController::new(false);
        let k1 = ctrl
            .load_for_theme_slug("abyssal-biolume", std::slice::from_ref(&tmp))
            .expect("load single portrait fallback");
        assert_eq!(k1, ActorKind::SinglePortraitMicro);

        // 2. 新增 avloop 包（无 ffmpeg 环境下自动以 poster.png 呼吸垫底优雅运行）
        fs::write(avloop_dir.join("poster.png"), &png).unwrap();
        let av_manifest = AvLoopManifest {
            schema_version: 1,
            id: "abyssal-biolume".to_string(),
            name: "深海鲸歌循环视频".to_string(),
            logical_width: 320,
            logical_height: 480,
            guard_band_px: 8,
            packed_width: 0,
            packed_height: 0,
            fps: 30.0,
            full_range: false,
            poster_image: Some("poster.png".to_string()),
            default_clip: "idle".to_string(),
            clips: BTreeMap::new(),
        };
        fs::write(
            avloop_dir.join("avloop.json"),
            serde_json::to_vec_pretty(&av_manifest).unwrap(),
        )
        .unwrap();
        let k2 = ctrl
            .load_for_theme_slug("abyssal-biolume", std::slice::from_ref(&tmp))
            .expect("upgrade to avloop");
        assert_eq!(k2, ActorKind::AlphaVideo);

        // 3. 新增最高优先级 microrig 容器 -> 自动优先命中 MicroRig
        let mr_manifest = MicroRigManifest::single_portrait_default("abyssal-biolume", 320, 480);
        let mut blobs = BTreeMap::new();
        blobs.insert("master.png".to_string(), png.clone());
        let mr_bytes = pack_microrig_container(&mr_manifest, &blobs).unwrap();
        fs::write(microrig_dir.join("abyssal-biolume.microrig"), &mr_bytes).unwrap();

        let k3 = ctrl
            .load_for_theme_slug("abyssal-biolume", std::slice::from_ref(&tmp))
            .expect("upgrade to microrig");
        assert_eq!(k3, ActorKind::MicroRig);

        // 4. 显式按路径热切 .soulrig
        let (doc, _, _) = studio_rig::create_demo_rig("深海测试模型", None).unwrap();
        let sr_path = soulrig_dir.join("demo.soulrig");
        fs::write(
            &sr_path,
            studio_rig::container::write_soulrig_bytes(&doc).unwrap(),
        )
        .unwrap();
        let k4 = ctrl
            .load_from_path(&sr_path)
            .expect("explicit load soulrig");
        assert_eq!(k4, ActorKind::SoulRig);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_gemini_starcat_bundled_microrig_v4_loads_and_plays_clips() {
        let v22_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("v22");
        let starcat_dir = v22_dir.join("themes").join("gemini-starcat");
        let rig_file = starcat_dir.join("gemini-starcat.microrig");
        assert!(
            rig_file.is_file(),
            "bundled Gemini Starcat MicroRig v4 asset must exist at {}",
            rig_file.display()
        );

        // Verify direct container load exposes all 6 poses & 12 directional one-shot clips
        let mut actor = MicroMotionActor::load_from_container(&rig_file)
            .expect("bundled gemini-starcat.microrig v4 should load cleanly");
        assert_eq!(actor.pose_variant_count(), 6);
        assert_eq!(actor.transition_clip_count(), 12);
        actor.step(&StageAffectiveInput {
            frame_id: 1,
            dt: 1.0 / 24.0,
            action: Live2DAction::Happy,
            ..Default::default()
        });
        assert!(
            actor.is_playing_transition_clip(),
            "switching Idle -> Happy must enter bundled one-shot transition clip playback"
        );
        assert!(actor.active_clip_frame_index().is_some());

        let mut ctrl = StageController::new(false);
        let kind = ctrl
            .load_for_theme_slug("gemini-starcat", &[starcat_dir, v22_dir])
            .expect("StageController should auto-discover gemini-starcat.microrig");
        assert_eq!(
            kind,
            ActorKind::MicroRig,
            "Gemini Starcat theme should load as MicroRig v4 one-shot actor"
        );
        assert_eq!(
            ctrl.active_source_path()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str()),
            Some("gemini-starcat.microrig")
        );

        let actions = [
            Live2DAction::Idle,
            Live2DAction::Happy,
            Live2DAction::Think,
            Live2DAction::Focus,
            Live2DAction::Alert,
            Live2DAction::Sleepy,
            Live2DAction::Butterfly,
            Live2DAction::Idle,
        ];
        let mut frame_id = 1u64;
        for action in actions {
            for sub in 0..4 {
                let input = StageAffectiveInput {
                    frame_id,
                    dt: 0.08,
                    action,
                    gaze_xy: [((sub as f32) - 1.5) * 0.4, 0.15],
                    lip_energy: if action == Live2DAction::Idle {
                        0.45
                    } else {
                        0.0
                    },
                    speaking: action == Live2DAction::Idle && sub % 2 == 0,
                    ..Default::default()
                };
                assert!(ctrl.step_frame_dedup(&input));
                frame_id += 1;
            }
        }
        assert_eq!(ctrl.step_execution_count(), (actions.len() * 4) as u64);
        assert!(ctrl.estimated_vram_bytes() > 0);
        assert!(ctrl.trigger_motion("wave_hello"));
        assert!(ctrl.trigger_motion("shy_fidget"));
    }

    #[test]
    fn test_stage_modules_privacy_and_zero_tofu_gate() {
        use crate::ui_kit::check_text_no_tofu_symbols;

        for kind in [
            ActorKind::SinglePortraitMicro,
            ActorKind::MicroRig,
            ActorKind::AlphaVideo,
            ActorKind::SoulRig,
            ActorKind::ExternalPlugin,
        ] {
            assert!(check_text_no_tofu_symbols(kind.label_zh()));
        }

        let stage_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("stage");
        let forbidden_a = format!("{}{}{}", 'c', ":\\", "users\\");
        let forbidden_b = format!("{}{}{}", 'd', ":\\", "ai\\");

        for file_name in [
            "mod.rs",
            "gl_common.rs",
            "micro_motion.rs",
            "alpha_video.rs",
            "soulrig_actor.rs",
            "external_slot.rs",
        ] {
            let p = stage_dir.join(file_name);
            let src = fs::read_to_string(&p)
                .unwrap_or_else(|e| panic!("failed to read {}: {e}", p.display()));
            let lower = src.to_ascii_lowercase();
            assert!(
                !lower.contains(&forbidden_a) && !lower.contains(&forbidden_b),
                "{file_name} 严禁包含本机绝对路径"
            );
            for (line_idx, line) in src.lines().enumerate() {
                let code_part = line.split("//").next().unwrap_or("").trim();
                if code_part.is_empty() {
                    continue;
                }
                assert!(
                    check_text_no_tofu_symbols(code_part),
                    "stage/{file_name} 第 {} 行检出高风险豆腐块字符: {code_part}",
                    line_idx + 1
                );
            }
        }
    }
}
