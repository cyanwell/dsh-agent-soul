//! SoulRig 基于 `glow` 的次世代 2.5D NPR 二次元 OpenGL 3.3 实时渲染器 (`SoulRigGlRenderer`)。
//!
//! 设计面向 `dsh-creative-studio` (`egui_glow`) 与 `AgentSoulNative` 双端共享：
//! - 纹理上传自动生成 Mipmap (`GL_LINEAR_MIPMAP_LINEAR`)，杜绝小窗 2K 细线稿闪烁锯齿；
//! - 动态按视口伸缩的单通道 `R8` Alpha Coverage Mask FBO（`GL_LINEAR` + 5-tap 柔边采样与 `invert_mask` 支持）；
//! - 完整向后兼容的 `render` / `render_with_ambient` 经典 2D 管线 + 全新 `render_with_25d` 五大类 2.5D NPR 光影：
//!   1. 切线空间法线旋转 + 二次元球面平滑 Toon Ramp 侧光；
//!   2. `R16F` 连续深度 Pass + 屏幕空间深度/法线边缘光（SS Rim Light，彻底消除半透明发丝白边）；
//!   3. 发丝各向异性天使环高光（`MaterialId::Hair`）；
//!   4. 眼睛虹膜 Parallax 视差与水润角膜微光（`MaterialId::Iris`）；
//!   5. 可复用 `RGBA16F` 离屏组 FBO（`RenderGroupMode::Isolated` 离屏渲染组无重影合成）；
//! - 按 `mesh_id` 持久复用的 VBO/EBO 池（`buffer_sub_data` 零重分配 + 拓扑索引哈希免重复上传）；
//! - RAII `GlStateGuard` 入口保存、出口 100% 恢复全套 GL 状态（含 `TEXTURE0..TEXTURE4`），零污染 `egui_glow` 上下文。

use std::collections::{HashMap, HashSet};

use crc32fast::Hasher as Crc32;
use glow::HasContext;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::eval::{EvaluatedDeformer, EvaluatedFrame, EvaluatedMesh};
pub use crate::ir::AmbientLightConfig;
use crate::ir::{
    ArtMesh, BlendMode, PARAM_ANGLE_X, PARAM_ANGLE_Y, PARAM_ANGLE_Z, PARAM_EYE_BALL_X,
    PARAM_EYE_BALL_Y, Point2, RenderGroup, RenderGroupMode, SemanticPart, SoulRigDocument,
};
pub use crate::raster::{
    FACE_SDF_SIZE, collect_linear_data_texture_ids, compute_cast_shadow_offset_canvas,
    dilate_color_rgba8, dilate_normal_or_aux_rgba8, generate_anime_face_sdf_map,
    premultiply_rgba8_in_place,
};
use crate::{Result, RigError};

// ============================================================================
// 公共视口、调试与 2.5D NPR 材质配置类型
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct GlViewport {
    /// OpenGL 视口左下角 X（像素）
    pub x: i32,
    /// OpenGL 视口左下角 Y（像素）
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DebugOverlayOptions {
    pub show_wireframe: bool,
    pub show_deformers: bool,
    pub show_physics: bool,
}

/// 2.5D NPR 材质分类编号（与 GLSL `u_material_id` 严格对齐）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum MaterialId {
    #[default]
    Standard = 0,
    /// 皮肤（脸部/脖颈/耳朵/四肢/身体）：二次元球面平滑法线 + 暖色明暗交界 SSS
    Skin = 1,
    /// 发丝（前发/侧发/后发/呆毛）：各向异性天使环高光
    Hair = 2,
    /// 眼睛虹膜/瞳孔：视差 Parallax UV 偏移 + 水润角膜微光
    Iris = 3,
    /// 眼白/巩膜：柔和低对比保护，避免阴影发脏
    EyeWhite = 4,
    /// 配饰/金属/高光装饰：偏锐镜面反射
    Accessory = 5,
}

impl MaterialId {
    /// 根据解剖学语义部位自动推断 2.5D 材质类别。
    pub fn from_semantic(part: SemanticPart) -> Self {
        if part.is_hair_front()
            || part.is_hair_side()
            || part.is_hair_back()
            || matches!(
                part,
                SemanticPart::CatEarLeft
                    | SemanticPart::CatEarRight
                    | SemanticPart::CatEarBackLeft
                    | SemanticPart::CatEarBackRight
                    | SemanticPart::CatEarTuftLeft
                    | SemanticPart::CatEarTuftRight
                    | SemanticPart::TailRoot
                    | SemanticPart::TailMid
                    | SemanticPart::TailTip
            )
        {
            return Self::Hair;
        }
        if part.is_eye_iris() || part.is_eye_pupil() {
            return Self::Iris;
        }
        if part.is_eye_white() || part.is_eye_sclera_shadow() {
            return Self::EyeWhite;
        }
        if matches!(part, SemanticPart::Accessory | SemanticPart::AccessoryChain) {
            return Self::Accessory;
        }
        if matches!(
            part,
            SemanticPart::Face
                | SemanticPart::Neck
                | SemanticPart::Nose
                | SemanticPart::Blush
                | SemanticPart::MouthUpperSkin
                | SemanticPart::MouthLowerSkin
        ) || part.is_ear()
            || part.is_eyelid_skin()
            || part.is_hand()
            || part.is_arm_wrist()
        {
            return Self::Skin;
        }
        Self::Standard
    }

    #[inline]
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// 次世代 2.5D NPR 二次元光影实时调校参数。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Material25DConfig {
    /// 2.5D 光影总开关（`false` 时退化为 100% 经典 2D 渲染路径）
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 主光源方位角（度，`-180..=180`；0 为正前，负为左，正为右）
    #[serde(default = "default_light_azimuth")]
    pub light_azimuth_deg: f32,
    /// 主光源仰角（度，`-85..=85`；正为上方打光）
    #[serde(default = "default_light_elevation")]
    pub light_elevation_deg: f32,
    /// 二次元 Toon Ramp 侧光强度（`0.0..=1.0`）
    #[serde(default = "default_toon_strength")]
    pub toon_strength: f32,
    /// Toon 明暗交界柔和度（`0.04..=0.50`）
    #[serde(default = "default_toon_softness")]
    pub toon_softness: f32,
    /// 暗部通透阴影染色（默认淡紫蓝，避免二次元发灰变脏）
    #[serde(default = "default_shadow_tint")]
    pub shadow_tint: [f32; 3],
    /// 屏幕空间深度/法线边缘光（SS Rim Light）强度（`0.0..=1.5`）
    #[serde(default = "default_rim_strength")]
    pub rim_strength: f32,
    /// 边缘光色温（开尔文 `2500..=12000`，默认 `6800K` 月光微冷）
    #[serde(default = "default_rim_temp_kelvin")]
    pub rim_temp_kelvin: f32,
    /// 屏幕空间深度采样半径（像素 `0.5..=6.0`）
    #[serde(default = "default_rim_radius_px")]
    pub rim_radius_px: f32,
    /// 发丝各向异性天使环高光强度（`0.0..=1.5`）
    #[serde(default = "default_hair_angel_ring_strength")]
    pub hair_angel_ring_strength: f32,
    /// 发丝天使环垂直偏移（`-0.4..=0.4`）
    #[serde(default = "default_hair_angel_ring_offset")]
    pub hair_angel_ring_offset: f32,
    /// 眼睛虹膜 Parallax 视差深度强度（`0.0..=1.5`）
    #[serde(default = "default_iris_parallax_strength")]
    pub iris_parallax_strength: f32,
    /// 眼睛角膜水润微光强度（`0.0..=1.5`）
    #[serde(default = "default_iris_cornea_gloss")]
    pub iris_cornea_gloss: f32,
    /// 是否启用 `RGBA16F` 离屏组 FBO 合成 `RenderGroupMode::Isolated` 组
    #[serde(default = "default_true")]
    pub isolated_groups_enabled: bool,
    /// 原神/终末地级二次元脸部 SDF 阴影图强度（`0.0..=1.0`，默认 `0.55`）
    #[serde(default = "default_face_sdf_strength")]
    pub face_sdf_strength: f32,
    /// 二次元脸部 SDF 阴影交界柔和度（`0.015..=0.35`，默认 `0.08`）
    #[serde(default = "default_face_sdf_softness")]
    pub face_sdf_softness: f32,
    /// 动态发丝投脸与下巴投脖阴影强度（`0.0..=1.0`，默认 `0.42`）
    #[serde(default = "default_cast_shadow_strength")]
    pub cast_shadow_strength: f32,
    /// 发丝投影基准画布像素偏移 `[dx, dy]`（默认 `[5.0, 9.0]`）
    #[serde(default = "default_cast_shadow_offset_px")]
    pub cast_shadow_offset_px: [f32; 2],
    /// 刘海覆眼区 Stencil 柔和透眼透明度（`0.15..=1.0`，默认 `0.78`）
    #[serde(default = "default_hair_eye_stencil_alpha")]
    pub hair_eye_stencil_alpha: f32,
}

fn default_true() -> bool {
    true
}
fn default_light_azimuth() -> f32 {
    -32.0
}
fn default_light_elevation() -> f32 {
    34.0
}
fn default_toon_strength() -> f32 {
    0.38
}
fn default_toon_softness() -> f32 {
    0.18
}
fn default_shadow_tint() -> [f32; 3] {
    [0.83, 0.82, 0.94]
}
fn default_rim_strength() -> f32 {
    0.52
}
fn default_rim_temp_kelvin() -> f32 {
    6800.0
}
fn default_rim_radius_px() -> f32 {
    2.2
}
fn default_hair_angel_ring_strength() -> f32 {
    0.45
}
fn default_hair_angel_ring_offset() -> f32 {
    0.06
}
fn default_iris_parallax_strength() -> f32 {
    0.55
}
fn default_iris_cornea_gloss() -> f32 {
    0.48
}
fn default_face_sdf_strength() -> f32 {
    0.55
}
fn default_face_sdf_softness() -> f32 {
    0.08
}
fn default_cast_shadow_strength() -> f32 {
    0.42
}
fn default_cast_shadow_offset_px() -> [f32; 2] {
    [5.0, 9.0]
}
fn default_hair_eye_stencil_alpha() -> f32 {
    0.78
}

impl Default for Material25DConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            light_azimuth_deg: default_light_azimuth(),
            light_elevation_deg: default_light_elevation(),
            toon_strength: default_toon_strength(),
            toon_softness: default_toon_softness(),
            shadow_tint: default_shadow_tint(),
            rim_strength: default_rim_strength(),
            rim_temp_kelvin: default_rim_temp_kelvin(),
            rim_radius_px: default_rim_radius_px(),
            hair_angel_ring_strength: default_hair_angel_ring_strength(),
            hair_angel_ring_offset: default_hair_angel_ring_offset(),
            iris_parallax_strength: default_iris_parallax_strength(),
            iris_cornea_gloss: default_iris_cornea_gloss(),
            isolated_groups_enabled: true,
            face_sdf_strength: default_face_sdf_strength(),
            face_sdf_softness: default_face_sdf_softness(),
            cast_shadow_strength: default_cast_shadow_strength(),
            cast_shadow_offset_px: default_cast_shadow_offset_px(),
            hair_eye_stencil_alpha: default_hair_eye_stencil_alpha(),
        }
    }
}

impl Material25DConfig {
    /// 返回完全关闭 2.5D 光影的经典 2D 兼容配置。
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            toon_strength: 0.0,
            rim_strength: 0.0,
            hair_angel_ring_strength: 0.0,
            iris_parallax_strength: 0.0,
            iris_cornea_gloss: 0.0,
            isolated_groups_enabled: true,
            face_sdf_strength: 0.0,
            cast_shadow_strength: 0.0,
            hair_eye_stencil_alpha: 1.0,
            ..Self::default()
        }
    }

    /// 判断当前是否真正启用了任何 2.5D 着色效果。
    pub fn is_shading_active(&self) -> bool {
        self.enabled
            && (self.toon_strength > 1e-4
                || self.rim_strength > 1e-4
                || self.hair_angel_ring_strength > 1e-4
                || self.iris_parallax_strength > 1e-4
                || self.iris_cornea_gloss > 1e-4
                || self.face_sdf_strength > 1e-4
                || self.cast_shadow_strength > 1e-4)
    }

    /// 计算归一化主光源方向向量 `[lx, ly, lz]`（视图空间：X 右、Y 上、Z 朝向观众）。
    pub fn light_dir(&self) -> [f32; 3] {
        azimuth_elevation_to_dir(self.light_azimuth_deg, self.light_elevation_deg)
    }

    /// 由色温（Kelvin）计算归一化边缘光 RGB 色相。
    pub fn rim_color_rgb(&self) -> [f32; 3] {
        kelvin_to_rgb(self.rim_temp_kelvin)
    }
}

/// 单个 ArtMesh 可选的 2.5D 法线与辅助深度贴图（Straight RGBA8 像素缓冲）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeshMaterialMaps {
    pub width: u32,
    pub height: u32,
    /// 切线空间法线图（RGBA8，`[0..255] -> [-1..1]`，Z 朝向观众）
    pub normal_rgba: Option<Vec<u8>>,
    /// 辅助深度/AO/材质权重图（RGBA8：R=局部深度 height, G=AO, B=高光/天使环权重, A=保留）
    pub aux_rgba: Option<Vec<u8>>,
}

impl MeshMaterialMaps {
    pub fn is_empty(&self) -> bool {
        self.width == 0
            || self.height == 0
            || (self.normal_rgba.as_ref().is_none_or(|v| v.is_empty())
                && self.aux_rgba.as_ref().is_none_or(|v| v.is_empty()))
    }
}

/// 单帧 2.5D 渲染状态包（可向后兼容传入 `render_with_25d`）。
#[derive(Debug, Clone, Default)]
pub struct Render25DState {
    pub config: Material25DConfig,
    /// 角色头部/视图伪 3D 旋转角 `[yaw_x_deg, pitch_y_deg, roll_z_deg]`
    pub head_angles_deg: [f32; 3],
    /// 视线归一化方向 `[eye_x, eye_y]`（`-1..=1`），用于驱动虹膜视差与角膜微光
    pub eye_gaze: [f32; 2],
    /// 可选逐网格法线/辅助深度贴图覆盖（`mesh_id -> MeshMaterialMaps`）
    pub mesh_maps: HashMap<String, MeshMaterialMaps>,
}

impl Render25DState {
    pub fn disabled() -> Self {
        Self {
            config: Material25DConfig::disabled(),
            head_angles_deg: [0.0; 3],
            eye_gaze: [0.0; 2],
            mesh_maps: HashMap::new(),
        }
    }

    /// 直接从当前参数表提取转头角与视线方向构造帧状态。
    pub fn from_params(config: Material25DConfig, params: &HashMap<String, f32>) -> Self {
        let get = |k: &str| params.get(k).copied().filter(|v| v.is_finite()).unwrap_or(0.0);
        Self {
            config,
            head_angles_deg: [get(PARAM_ANGLE_X), get(PARAM_ANGLE_Y), get(PARAM_ANGLE_Z)],
            eye_gaze: [get(PARAM_EYE_BALL_X), get(PARAM_EYE_BALL_Y)],
            mesh_maps: HashMap::new(),
        }
    }
}

/// 将方位角与仰角（度）转换为视图空间单位方向向量（X 右、Y 上、Z 朝向观众）。
pub fn azimuth_elevation_to_dir(azimuth_deg: f32, elevation_deg: f32) -> [f32; 3] {
    let az = azimuth_deg.clamp(-180.0, 180.0).to_radians();
    let el = elevation_deg.clamp(-85.0, 85.0).to_radians();
    let cos_el = el.cos();
    let x = az.sin() * cos_el;
    let y = el.sin();
    let z = az.cos() * cos_el;
    let len = (x * x + y * y + z * z).sqrt().max(1e-6);
    [x / len, y / len, z / len]
}

/// 将色温（开尔文 `1800K..=15000K`）近似转换为归一化线性 sRGB 色相（Tanner 黑体近似）。
pub fn kelvin_to_rgb(kelvin: f32) -> [f32; 3] {
    let temp = kelvin.clamp(1800.0, 15000.0) / 100.0;
    let r = if temp <= 66.0 {
        255.0
    } else {
        (329.69873 * (temp - 60.0).powf(-0.13320476)).clamp(0.0, 255.0)
    };
    let g = if temp <= 66.0 {
        (99.470802 * temp.ln() - 161.11957).clamp(0.0, 255.0)
    } else {
        (288.12217 * (temp - 60.0).powf(-0.07551485)).clamp(0.0, 255.0)
    };
    let b = if temp >= 66.0 {
        255.0
    } else if temp <= 19.0 {
        0.0
    } else {
        (138.51773 * (temp - 10.0).ln() - 305.0448).clamp(0.0, 255.0)
    };
    [r / 255.0, g / 255.0, b / 255.0]
}

// ============================================================================
// 内部缓存与 VBO/EBO 池结构
// ============================================================================

struct CachedGlTexture {
    handle: glow::Texture,
    byte_len: usize,
    crc32: u32,
    vram_bytes: u64,
    /// `true` 表示该纹理为非预乘线性数据（Normal/Aux），`false` 为 Premultiplied 色彩纹理
    is_linear_data: bool,
}

struct CachedMaterialMapTex {
    normal: Option<CachedGlTexture>,
    aux: Option<CachedGlTexture>,
}

/// 单网格持久复用的 GPU VBO/EBO 池槽，消除每帧 `glBufferData` 显存重分配。
struct PooledMeshBuffer {
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    vbo_cap_bytes: usize,
    ebo_cap_bytes: usize,
    last_index_count: usize,
    last_index_crc: u32,
    last_used_frame: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SyncedDocFastKey {
    doc_ptr: usize,
    doc_id: String,
    updated_at: String,
    textures_ptr: usize,
    texture_count: usize,
    non_empty_count: usize,
    total_png_bytes: usize,
    sample_sig: u64,
}

fn compute_doc_textures_fast_key(doc: &SoulRigDocument) -> SyncedDocFastKey {
    let mut sig = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut non_empty_count = 0usize;
    let mut total_png_bytes = 0usize;
    for t in &doc.textures {
        let len = t.png_bytes.len();
        total_png_bytes = total_png_bytes.saturating_add(len);
        if len > 0 {
            non_empty_count += 1;
        }
        for b in t.id.as_bytes() {
            mix(&mut sig, *b as u64);
        }
        mix(&mut sig, t.png_bytes.as_ptr() as usize as u64);
        mix(&mut sig, len as u64);
        if len > 0 {
            let head = t.png_bytes[0] as u64;
            let mid = t.png_bytes[len / 2] as u64;
            let tail = t.png_bytes[len - 1] as u64;
            mix(&mut sig, (head << 16) | (mid << 8) | tail);
        }
    }
    // 混入各网格的 normal_texture_id / aux_texture_id 引用，防止纹理角色切换时快路径漏重传
    for m in &doc.meshes {
        if let Some(nid) = m.normal_texture_id.as_deref() {
            mix(&mut sig, 0x4E4F_524Du64);
            for b in nid.as_bytes() {
                mix(&mut sig, *b as u64);
            }
        }
        if let Some(aid) = m.aux_texture_id.as_deref() {
            mix(&mut sig, 0x4155_5831u64);
            for b in aid.as_bytes() {
                mix(&mut sig, *b as u64);
            }
        }
    }
    SyncedDocFastKey {
        doc_ptr: doc as *const SoulRigDocument as usize,
        doc_id: doc.id.clone(),
        updated_at: doc.updated_at.clone(),
        textures_ptr: doc.textures.as_ptr() as usize,
        texture_count: doc.textures.len(),
        non_empty_count,
        total_png_bytes,
        sample_sig: sig,
    }
}

struct MainUniforms {
    mvp: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    mask_tex: Option<glow::UniformLocation>,
    normal_tex: Option<glow::UniformLocation>,
    aux_tex: Option<glow::UniformLocation>,
    depth_tex: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
    multiply_color: Option<glow::UniformLocation>,
    screen_color: Option<glow::UniformLocation>,
    use_mask: Option<glow::UniformLocation>,
    invert_mask: Option<glow::UniformLocation>,
    viewport_origin: Option<glow::UniformLocation>,
    ambient_multiply: Option<glow::UniformLocation>,
    ambient_screen: Option<glow::UniformLocation>,
    bottom_fade: Option<glow::UniformLocation>,
    rim_color: Option<glow::UniformLocation>,
    canvas_size: Option<glow::UniformLocation>,
    // 2.5D NPR 扩展 uniforms
    enable_25d: Option<glow::UniformLocation>,
    material_id: Option<glow::UniformLocation>,
    has_normal_map: Option<glow::UniformLocation>,
    has_aux_map: Option<glow::UniformLocation>,
    has_depth_pass: Option<glow::UniformLocation>,
    mesh_depth_base: Option<glow::UniformLocation>,
    light_dir: Option<glow::UniformLocation>,
    head_rot_rad: Option<glow::UniformLocation>,
    eye_gaze: Option<glow::UniformLocation>,
    toon_params: Option<glow::UniformLocation>,
    shadow_tint: Option<glow::UniformLocation>,
    ss_rim_color: Option<glow::UniformLocation>,
    ss_rim_params: Option<glow::UniformLocation>,
    hair_params: Option<glow::UniformLocation>,
    iris_params: Option<glow::UniformLocation>,
    // v6 3D-Game NPR 扩展 uniforms（Face SDF + Hair/Chin Cast Shadow）
    face_sdf_tex: Option<glow::UniformLocation>,
    cast_shadow_tex: Option<glow::UniformLocation>,
    head_yaw_rad: Option<glow::UniformLocation>,
    is_face_mesh: Option<glow::UniformLocation>,
    receive_cast_shadow: Option<glow::UniformLocation>,
    face_sdf_params: Option<glow::UniformLocation>,
    cast_shadow_strength: Option<glow::UniformLocation>,
    viewport_size: Option<glow::UniformLocation>,
}

struct MaskUniforms {
    mvp: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
}

struct DepthUniforms {
    mvp: Option<glow::UniformLocation>,
    tex: Option<glow::UniformLocation>,
    aux_tex: Option<glow::UniformLocation>,
    has_aux_map: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
    mesh_depth_base: Option<glow::UniformLocation>,
}

struct CompositeUniforms {
    tex: Option<glow::UniformLocation>,
    mask_tex: Option<glow::UniformLocation>,
    opacity: Option<glow::UniformLocation>,
    multiply_color: Option<glow::UniformLocation>,
    screen_color: Option<glow::UniformLocation>,
    use_mask: Option<glow::UniformLocation>,
    invert_mask: Option<glow::UniformLocation>,
    viewport_origin: Option<glow::UniformLocation>,
}

struct DebugUniforms {
    mvp: Option<glow::UniformLocation>,
    color: Option<glow::UniformLocation>,
}

pub struct SoulRigGlRenderer {
    main_program: glow::Program,
    main_uniforms: MainUniforms,
    mask_program: glow::Program,
    mask_uniforms: MaskUniforms,
    depth_program: glow::Program,
    depth_uniforms: DepthUniforms,
    composite_program: glow::Program,
    composite_uniforms: CompositeUniforms,
    debug_program: glow::Program,
    debug_uniforms: DebugUniforms,

    mesh_vao: glow::VertexArray,
    /// 回退单槽 VBO/EBO（同时作为匿名/零散绘制的后备池）
    mesh_vbo: glow::Buffer,
    mesh_ebo: glow::Buffer,
    mesh_vbo_cap: usize,
    mesh_ebo_cap: usize,
    /// 按 `mesh_id` 持久复用的 VBO/EBO 池，消除逐帧显存重分配
    mesh_buffer_pool: HashMap<String, PooledMeshBuffer>,
    frame_counter: u64,
    vertex_scratch: Vec<f32>,
    index_scratch: Vec<u32>,
    cached_document_generation: Option<u64>,
    art_indices_by_id: Arc<HashMap<String, usize>>,
    isolated_group_indices_by_id: Arc<HashMap<String, usize>>,
    topology_digests_by_mesh_id: Arc<HashMap<String, MeshTopologyDigest>>,

    quad_vao: glow::VertexArray,
    quad_vbo: glow::Buffer,

    debug_vao: glow::VertexArray,
    debug_vbo: glow::Buffer,
    debug_vbo_cap: usize,

    mask_fbo: glow::Framebuffer,
    mask_tex: glow::Texture,
    mask_size: (i32, i32),

    /// `R16F` 连续深度 Pass FBO（供 SS Rim Light 屏幕空间深度边缘采样）
    depth_fbo: glow::Framebuffer,
    depth_tex: glow::Texture,
    depth_size: (i32, i32),

    /// 可复用 `RGBA16F` 离屏组 FBO（供 `RenderGroupMode::Isolated` 离屏组合成）
    iso_fbo: glow::Framebuffer,
    iso_tex: glow::Texture,
    iso_size: (i32, i32),

    /// 256×256 `R8` 程序化二次元脸部 SDF 阴影图（零外部依赖，离线生成）
    face_sdf_tex: glow::Texture,

    /// 轻量级半分辨率 `RG8` 动态投影 FBO（R=HairFront 投脸阴影，G=Face 下巴投脖阴影）
    cast_shadow_fbo: glow::Framebuffer,
    cast_shadow_tex: glow::Texture,
    cast_shadow_size: (i32, i32),

    /// 1x1 默认占位法线/辅助/空投影贴图
    fallback_normal_tex: glow::Texture,
    fallback_aux_tex: glow::Texture,
    fallback_cast_shadow_tex: glow::Texture,

    textures: HashMap<String, CachedGlTexture>,
    material_maps: HashMap<String, CachedMaterialMapTex>,
    last_synced_doc: Option<SyncedDocFastKey>,
    last_synced_generation: Option<u64>,
    ambient_light: AmbientLightConfig,
}

#[derive(Debug, Clone, Copy)]
struct MeshTopologyDigest {
    vertex_count: usize,
    index_count: usize,
    crc32: u32,
}

fn document_generation_key(doc: &SoulRigDocument) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mix = |hash: &mut u64, value: u64| {
        *hash ^= value;
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for byte in doc.id.bytes().chain(doc.updated_at.bytes()) {
        mix(&mut hash, byte as u64);
    }
    mix(&mut hash, doc as *const SoulRigDocument as usize as u64);
    mix(&mut hash, doc.meshes.as_ptr() as usize as u64);
    mix(&mut hash, doc.meshes.len() as u64);
    mix(&mut hash, doc.render_groups.as_ptr() as usize as u64);
    mix(&mut hash, doc.render_groups.len() as u64);
    mix(&mut hash, doc.textures.as_ptr() as usize as u64);
    mix(&mut hash, doc.textures.len() as u64);
    hash
}

fn mesh_by_cached_index<'a>(
    doc: &'a SoulRigDocument,
    indices: &HashMap<String, usize>,
    id: &str,
) -> Option<&'a ArtMesh> {
    indices.get(id).and_then(|index| doc.meshes.get(*index))
}

fn mesh_topology_digest(mesh: &ArtMesh) -> MeshTopologyDigest {
    let vertex_count = mesh.positions.len().min(mesh.uvs.len());
    let mut sanitized = Vec::with_capacity(mesh.indices.len());
    sanitize_mesh_triangle_indices(&mesh.indices, vertex_count, &mut sanitized);
    let mut hasher = Crc32::new();
    hasher.update(u32_slice_as_bytes(&sanitized));
    MeshTopologyDigest {
        vertex_count,
        index_count: sanitized.len(),
        crc32: hasher.finalize(),
    }
}

// ============================================================================
// GLSL 330 Core 着色器源码
// ============================================================================

const MESH_VERT_SRC: &str = r#"#version 330 core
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

const MASK_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
uniform float u_opacity;
out vec4 frag_color;
void main() {
    float a = texture(u_tex, v_uv).a * u_opacity;
    if (a <= 0.0001) discard;
    frag_color = vec4(a, a, 0.0, a);
}
"#;

/// R16F 连续深度 Pass：仅写入实心像素（alpha > 0.45），杜绝半透明抗锯齿边缘产生错误深度台阶。
const DEPTH_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
uniform sampler2D u_aux_tex;
uniform int u_has_aux_map;
uniform float u_opacity;
uniform float u_mesh_depth_base;
out float frag_depth;
void main() {
    float a = texture(u_tex, v_uv).a * u_opacity;
    if (a < 0.45) discard;
    vec2 centered = (v_uv - vec2(0.5)) * 2.0;
    float dome = clamp(1.0 - dot(centered, centered) * 0.55, 0.0, 1.0);
    float local_h = dome * 0.04;
    if (u_has_aux_map != 0) {
        float aux_d = texture(u_aux_tex, v_uv).r;
        local_h = mix(local_h, aux_d * 0.06, 0.85);
    }
    frag_depth = clamp(u_mesh_depth_base + local_h, 0.05, 0.995);
}
"#;

/// 主 2.5D NPR 二次元片元着色器（完全向后兼容经典 2D 与五大类 2.5D 实时光影）。
const MAIN_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
in vec2 v_canvas_pos;
uniform sampler2D u_tex;
uniform sampler2D u_mask_tex;
uniform sampler2D u_normal_tex;
uniform sampler2D u_aux_tex;
uniform sampler2D u_depth_tex;
uniform float u_opacity;
uniform vec4 u_multiply_color;
uniform vec4 u_screen_color;
uniform int u_use_mask;
uniform int u_invert_mask;
uniform ivec2 u_viewport_origin;
uniform vec3 u_ambient_multiply;
uniform vec3 u_ambient_screen;
uniform vec2 u_bottom_fade;
uniform vec4 u_rim_color;
uniform vec2 u_canvas_size;

// 2.5D NPR uniforms
uniform int u_enable_25d;
uniform int u_material_id;
uniform int u_has_normal_map;
uniform int u_has_aux_map;
uniform int u_has_depth_pass;
uniform float u_mesh_depth_base;
uniform vec3 u_light_dir;
uniform vec3 u_head_rot_rad;   // (yaw, pitch, roll)
uniform vec2 u_eye_gaze;       // (-1..1, -1..1)
uniform vec2 u_toon_params;    // (strength, softness)
uniform vec3 u_shadow_tint;
uniform vec3 u_ss_rim_color;
uniform vec2 u_ss_rim_params;  // (strength, radius_px)
uniform vec2 u_hair_params;    // (angel_ring_strength, vertical_offset)
uniform vec2 u_iris_params;    // (parallax_strength, cornea_gloss)

// v6 3D-Game NPR uniforms (Genshin/Endfield Face SDF + Hair/Chin Cast Shadow)
uniform sampler2D u_face_sdf_tex;
uniform sampler2D u_cast_shadow_tex;
uniform float u_head_yaw_rad;
uniform int u_is_face_mesh;
uniform int u_receive_cast_shadow;  // 0=none, 1=hair-to-face, 2=hair+chin-to-neck
uniform vec2 u_face_sdf_params;     // (strength, softness)
uniform float u_cast_shadow_strength;
uniform vec2 u_viewport_size;

out vec4 frag_color;

mat3 build_head_rot(vec3 r) {
    float cy = cos(r.x), sy = sin(r.x);
    float cp = cos(r.y), sp = sin(r.y);
    float cz = cos(r.z), sz = sin(r.z);
    mat3 ry = mat3(
         cy, 0.0,  sy,
        0.0, 1.0, 0.0,
        -sy, 0.0,  cy
    );
    mat3 rx = mat3(
        1.0, 0.0, 0.0,
        0.0,  cp, -sp,
        0.0,  sp,  cp
    );
    mat3 rz = mat3(
         cz, -sz, 0.0,
         sz,  cz, 0.0,
        0.0, 0.0, 1.0
    );
    return rz * rx * ry;
}

void main() {
    vec2 sample_uv = v_uv;

    // 4. 眼睛虹膜 Parallax 视差（采样基色之前做轻微凹面折射 UV 偏移）
    if (u_enable_25d != 0 && u_material_id == 3 && u_iris_params.x > 0.0001) {
        vec2 iris_c = (v_uv - vec2(0.5)) * 2.0;
        float r2 = dot(iris_c, iris_c);
        float bowl = clamp(1.0 - r2 * 0.85, 0.0, 1.0);
        vec2 view_xy = vec2(u_head_rot_rad.x * 0.75 + u_eye_gaze.x * 0.45,
                            -u_head_rot_rad.y * 0.75 - u_eye_gaze.y * 0.45);
        vec2 shift = view_xy * bowl * u_iris_params.x * 0.045;
        sample_uv = clamp(v_uv + shift, vec2(0.002), vec2(0.998));
    }

    vec4 pm = texture(u_tex, sample_uv);
    if (pm.a <= 0.0001) discard;

    // Unpremultiply -> mesh & ambient multiply/screen -> 2.5D NPR -> rim -> re-premultiply
    vec3 straight = pm.rgb / pm.a;
    straight *= u_multiply_color.rgb * u_ambient_multiply;
    straight = straight + u_screen_color.rgb - straight * u_screen_color.rgb;
    straight = straight + u_ambient_screen - straight * u_ambient_screen;

    float y_norm = clamp(v_canvas_pos.y / max(u_canvas_size.y, 1.0), 0.0, 1.0);

    if (u_enable_25d != 0) {
        // 1. 切线空间法线解包或二次元球面平滑法线合成 + 随头转动旋转
        vec2 uv_c = (sample_uv - vec2(0.5)) * 2.0;
        vec3 n_sphere = normalize(vec3(
            uv_c.x * 0.62,
            -uv_c.y * 0.56,
            sqrt(max(0.20, 1.0 - clamp(dot(uv_c, uv_c) * 0.45, 0.0, 0.80)))
        ));
        vec3 n_tangent = n_sphere;
        if (u_has_normal_map != 0) {
            vec3 n_map = texture(u_normal_tex, sample_uv).xyz * 2.0 - vec3(1.0);
            float n_len = length(n_map);
            if (n_len > 0.05) {
                n_map /= n_len;
                // 皮肤材质自动与二次元球面法线平滑混合，杜绝鼻梁/嘴角丑陋 3D 脏阴影
                float smooth_mix = (u_material_id == 1) ? 0.58 : 0.18;
                n_tangent = normalize(mix(n_map, n_sphere, smooth_mix));
            }
        }
        vec3 N = normalize(build_head_rot(u_head_rot_rad) * n_tangent);
        vec3 L = normalize(u_light_dir);
        vec3 V = vec3(0.0, 0.0, 1.0);
        vec3 H = normalize(L + V);

        float ao = 1.0;
        float aux_depth = clamp(1.0 - dot(uv_c, uv_c) * 0.55, 0.0, 1.0) * 0.04;
        float spec_weight = 1.0;
        if (u_has_aux_map != 0) {
            vec4 aux = texture(u_aux_tex, sample_uv);
            aux_depth = aux.r * 0.06;
            ao = mix(0.65, 1.0, aux.g);
            spec_weight = mix(0.35, 1.25, aux.b);
        }

        // 1b. 原神/终末地级二次元 Face SDF 阴影图（仅柔和压暗背光侧，绝不抬亮/漂白受光侧肤色与腮红）
        float face_sdf_str = clamp(u_face_sdf_params.x, 0.0, 1.0);
        if (u_material_id == 1 && u_is_face_mesh != 0 && face_sdf_str > 0.0001) {
            float cy_yaw = cos(u_head_yaw_rad);
            float sy_yaw = sin(u_head_yaw_rad);
            // 将主光源投影并逆旋转至头部水平局部空间，联合头部偏航与光源方位驱动二分脸影
            vec2 light_xz = normalize(vec2(L.x * cy_yaw - L.z * sy_yaw, L.x * sy_yaw + L.z * cy_yaw) + vec2(0.0, 0.0001));
            vec2 sdf_uv = (light_xz.x >= 0.0) ? vec2(1.0 - sample_uv.x, sample_uv.y) : sample_uv;
            float sdf_val = texture(u_face_sdf_tex, clamp(sdf_uv, vec2(0.002), vec2(0.998))).r;
            float sdf_threshold = clamp(0.5 - light_xz.y * 0.54, -0.06, 0.98);
            float sdf_soft = clamp(u_face_sdf_params.y, 0.015, 0.35);
            float sdf_lit = smoothstep(sdf_threshold - sdf_soft, sdf_threshold + sdf_soft, sdf_val) * ao;
            float side_light_gate = smoothstep(0.18, 0.72, abs(light_xz.x));
            float eff_sdf_str = face_sdf_str * (0.25 + 0.75 * side_light_gate);

            vec3 face_shadow_tint = mix(u_shadow_tint, vec3(0.905, 0.800, 0.865), 0.35);
            vec3 face_shadow_col = straight * mix(vec3(1.0), face_shadow_tint, 0.75);
            vec3 face_lit_col = straight;
            vec3 face_shaded = mix(face_shadow_col, face_lit_col, sdf_lit);

            // 明暗交界暖桃色次表面散射过渡带（严禁超过原色亮度漂白）
            float edge_dist = (sdf_val - sdf_threshold) / max(sdf_soft * 1.45, 0.02);
            float sss_band = exp(-edge_dist * edge_dist);
            vec3 sss_tint = vec3(0.99, 0.91, 0.88);
            face_shaded = mix(face_shaded, min(face_shaded * sss_tint, straight), sss_band * 0.22 * eff_sdf_str);
            straight = mix(straight, clamp(face_shaded, 0.0, 1.0), eff_sdf_str);
        } else if (u_material_id != 3) {
            // 二次元球面平滑 Toon Ramp 侧光（虹膜材质跳过，100% 保持原画异色瞳饱和度）
            float toon_str = clamp(u_toon_params.x, 0.0, 1.0);
            if (toon_str > 0.0001) {
                float soft = max(u_toon_params.y, 0.03);
                float ndotl = dot(N, L);
                // 眼白与皮肤减轻对比并禁止亮面过曝漂白
                float mat_scale = (u_material_id == 4) ? 0.25 : ((u_material_id == 1) ? 0.65 : 0.85);
                float ramp = smoothstep(-soft, soft, ndotl + 0.06) * ao;
                vec3 shadow_col = straight * mix(vec3(1.0), u_shadow_tint, 0.80);
                float lift = (u_material_id == 1 || u_material_id == 4) ? 1.0 : (1.0 + 0.04 * max(ndotl, 0.0));
                vec3 lit_col = clamp(straight * lift, 0.0, 1.0);
                vec3 shaded = mix(shadow_col, lit_col, ramp);
                if (u_material_id == 1) {
                    float sss_band = exp(-pow((ndotl + 0.02) / (soft * 1.15), 2.0));
                    shaded = mix(shaded, min(shaded * vec3(0.99, 0.91, 0.88), straight), sss_band * 0.20 * toon_str);
                }
                straight = mix(straight, shaded, toon_str * mat_scale);
            }
        }

        // 1c. 动态发丝投脸与下巴投脖 5-tap 柔边投影（仅皮肤受影，绝不弄脏异色瞳孔）
        float cast_str = clamp(u_cast_shadow_strength, 0.0, 1.0);
        if (u_receive_cast_shadow != 0 && cast_str > 0.0001) {
            vec2 cs_dim = vec2(max(textureSize(u_cast_shadow_tex, 0), ivec2(1)));
            vec2 cs_uv = (gl_FragCoord.xy - vec2(u_viewport_origin)) / max(u_viewport_size, vec2(1.0));
            vec2 cs_step = vec2(1.6) / cs_dim;
            vec2 half_t = vec2(0.5) / cs_dim;
            vec2 s0 = texture(u_cast_shadow_tex, clamp(cs_uv, half_t, vec2(1.0) - half_t)).rg;
            vec2 s1 = texture(u_cast_shadow_tex, clamp(cs_uv + vec2(cs_step.x, 0.0), half_t, vec2(1.0) - half_t)).rg;
            vec2 s2 = texture(u_cast_shadow_tex, clamp(cs_uv - vec2(cs_step.x, 0.0), half_t, vec2(1.0) - half_t)).rg;
            vec2 s3 = texture(u_cast_shadow_tex, clamp(cs_uv + vec2(0.0, cs_step.y), half_t, vec2(1.0) - half_t)).rg;
            vec2 s4 = texture(u_cast_shadow_tex, clamp(cs_uv - vec2(0.0, cs_step.y), half_t, vec2(1.0) - half_t)).rg;
            vec2 cs_avg = s0 * 0.4 + (s1 + s2 + s3 + s4) * 0.15;
            float shadow_mask = (u_receive_cast_shadow == 2) ? max(cs_avg.r, cs_avg.g) : cs_avg.r;
            vec3 cast_tint = mix(u_shadow_tint, vec3(0.76, 0.70, 0.86), 0.45);
            straight *= mix(vec3(1.0), cast_tint, clamp(shadow_mask * cast_str, 0.0, 0.85));
        }

        // 3. 发丝各向异性天使环高光（MaterialId == Hair）
        if (u_material_id == 2 && u_hair_params.x > 0.0001) {
            // 沿 U 方向叠合轻度双频发束波纹，形成灵动二次元分段天使环
            float strand_wave = 0.045 * sin(sample_uv.x * 26.0 + 0.7)
                              + 0.022 * sin(sample_uv.x * 61.0 - 1.3);
            float ring_center = clamp(0.30 + u_hair_params.y - u_head_rot_rad.y * 0.22 - L.y * 0.14, 0.08, 0.82);
            float v_dist = (sample_uv.y - (ring_center + strand_wave)) / 0.095;
            float ring_band = exp(-v_dist * v_dist);
            // Kajiya-Kay 各向异性切线项
            vec3 T = normalize(vec3(0.08 * sin(sample_uv.x * 18.0) + N.x * 0.25, 1.0, N.z * 0.15));
            float t_dot_h = dot(T, H);
            float sin_th = sqrt(max(0.0, 1.0 - t_dot_h * t_dot_h));
            float aniso_spec = pow(sin_th, 18.0) * ring_band;
            float light_gate = smoothstep(-0.25, 0.45, dot(N, L) + 0.25);
            float ring_w = clamp(aniso_spec * light_gate * u_hair_params.x * spec_weight * 0.72, 0.0, 0.85);
            vec3 hair_tint = mix(straight + vec3(0.28), vec3(1.0, 0.98, 0.96), 0.55);
            straight = clamp(straight + hair_tint * ring_w * (vec3(1.0) - straight), 0.0, 1.0);
        }

        // 4b. 眼睛虹膜水润角膜微光（MaterialId == Iris：严格同色相克制增润，绝不洗白异色瞳）
        if (u_material_id == 3 && u_iris_params.y > 0.0001) {
            vec3 cornea_n = normalize(vec3(uv_c.x * 0.72, -uv_c.y * 0.72, 0.75));
            vec3 cornea_h = normalize(L + V);
            float glint = pow(max(dot(cornea_n, cornea_h), 0.0), 64.0);
            float lower_arc = smoothstep(0.28, 0.82, uv_c.y) * smoothstep(0.95, 0.45, length(uv_c));
            float gloss = u_iris_params.y;
            vec3 wet_col = vec3(1.0, 0.99, 0.98) * glint * gloss * 0.25
                         + straight * (vec3(1.0) - straight) * lower_arc * gloss * 0.14;
            straight = clamp(straight + wet_col, 0.0, 1.0);
        }

        // 2. 屏幕空间深度/法线边缘光（SS Rim Light），严格保护眼睛/眼白并避免脸部内部层间跳变白边
        if (u_ss_rim_params.x > 0.0001 && u_material_id != 3 && u_material_id != 4) {
            float solid_gate = smoothstep(0.55, 0.92, pm.a);
            float fresnel = pow(clamp(1.0 - max(N.z, 0.0), 0.0, 1.0), 2.1);
            float rim_factor = 0.0;
            if (u_has_depth_pass != 0) {
                vec2 depth_dim = vec2(max(textureSize(u_depth_tex, 0), ivec2(1)));
                vec2 screen_uv = (gl_FragCoord.xy - vec2(u_viewport_origin)) / depth_dim;
                vec2 light_xy = normalize(L.xy + vec2(0.0001, 0.0002));
                vec2 offset_uv = (light_xy * max(u_ss_rim_params.y, 0.5)) / depth_dim;
                vec2 half_t = vec2(0.5) / depth_dim;
                float cur_d = clamp(u_mesh_depth_base + aux_depth, 0.05, 0.995);
                float d_l = texture(u_depth_tex, clamp(screen_uv + offset_uv, half_t, vec2(1.0) - half_t)).r;
                float d_n = texture(u_depth_tex, clamp(screen_uv + normalize(N.xy + vec2(0.0001)) * max(u_ss_rim_params.y, 0.5) / depth_dim, half_t, vec2(1.0) - half_t)).r;
                float depth_drop = max(cur_d - d_l, (cur_d - d_n) * 0.75);
                bool outer_sil = (d_l <= 0.02 || d_n <= 0.02);
                float min_drop = outer_sil ? 0.015 : 0.18;
                float inner_scale = outer_sil ? 1.0 : ((u_is_face_mesh != 0) ? 0.0 : 0.28);
                float depth_edge = smoothstep(min_drop, min_drop + 0.12, depth_drop) * inner_scale;
                float light_dir_align = smoothstep(-0.35, 0.55, dot(N.xy, light_xy) + 0.35);
                float fresnel_scale = (u_is_face_mesh != 0) ? 0.0 : 0.25;
                rim_factor = max(depth_edge * light_dir_align, fresnel * fresnel_scale * max(dot(N, L) + 0.35, 0.0));
            } else {
                float fresnel_scale = (u_is_face_mesh != 0) ? 0.15 : 1.0;
                rim_factor = fresnel * fresnel_scale * smoothstep(-0.2, 0.8, dot(N, L) + 0.3);
            }
            float rim_w = clamp(rim_factor * solid_gate * u_ss_rim_params.x * 0.52, 0.0, 0.78);
            straight = clamp(straight + u_ss_rim_color * rim_w * (vec3(1.0) - straight), 0.0, 1.0);
        }
    }

    if (u_rim_color.a > 0.0001) {
        float interior_mask = smoothstep(0.65, 0.98, pm.a);
        float sky_w = interior_mask * (1.0 - y_norm) * 0.12;
        float rw = clamp(u_rim_color.a, 0.0, 1.0) * sky_w;
        straight = clamp(straight + u_rim_color.rgb * rw * (vec3(1.0) - straight), 0.0, 1.0);
    }

    float alpha = pm.a * u_multiply_color.a * u_opacity;

    if (u_use_mask != 0) {
        vec2 mask_dim = vec2(max(textureSize(u_mask_tex, 0), ivec2(1)));
        vec2 uv = (gl_FragCoord.xy - vec2(u_viewport_origin)) / mask_dim;
        vec2 half_texel = vec2(0.5) / mask_dim;
        // 5-tap 线性柔和 Alpha Coverage 采样，彻底消除硬锯齿
        float c0 = texture(u_mask_tex, clamp(uv, half_texel, vec2(1.0) - half_texel)).r;
        float c1 = texture(u_mask_tex, clamp(uv + vec2(half_texel.x, 0.0), half_texel, vec2(1.0) - half_texel)).r;
        float c2 = texture(u_mask_tex, clamp(uv - vec2(half_texel.x, 0.0), half_texel, vec2(1.0) - half_texel)).r;
        float c3 = texture(u_mask_tex, clamp(uv + vec2(0.0, half_texel.y), half_texel, vec2(1.0) - half_texel)).r;
        float c4 = texture(u_mask_tex, clamp(uv - vec2(0.0, half_texel.y), half_texel, vec2(1.0) - half_texel)).r;
        float cov = c0 * 0.5 + (c1 + c2 + c3 + c4) * 0.125;
        if (u_invert_mask != 0) {
            cov = 1.0 - cov;
        }
        alpha *= cov;
    }

    if (u_bottom_fade.y > u_bottom_fade.x + 0.0001) {
        float fade = 1.0 - smoothstep(u_bottom_fade.x, u_bottom_fade.y, y_norm);
        alpha *= fade;
    }

    if (alpha <= 0.0001) discard;
    frag_color = vec4(straight * alpha, alpha);
}
"#;

/// 离屏隔离组 (`RGBA16F`) 全屏合成顶点着色器。
const COMPOSITE_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_ndc;
layout (location = 1) in vec2 a_uv;
out vec2 v_uv;
void main() {
    v_uv = a_uv;
    gl_Position = vec4(a_ndc, 0.0, 1.0);
}
"#;

/// 离屏隔离组 (`RGBA16F`) 全屏合成片元着色器。
const COMPOSITE_FRAG_SRC: &str = r#"#version 330 core
in vec2 v_uv;
uniform sampler2D u_tex;
uniform sampler2D u_mask_tex;
uniform float u_opacity;
uniform vec4 u_multiply_color;
uniform vec4 u_screen_color;
uniform int u_use_mask;
uniform int u_invert_mask;
uniform ivec2 u_viewport_origin;
out vec4 frag_color;
void main() {
    vec4 pm = texture(u_tex, v_uv);
    if (pm.a <= 0.0001) discard;
    vec3 straight = clamp(pm.rgb / pm.a, 0.0, 1.0);
    straight *= u_multiply_color.rgb;
    straight = straight + u_screen_color.rgb - straight * u_screen_color.rgb;
    float alpha = clamp(pm.a * u_multiply_color.a * u_opacity, 0.0, 1.0);

    if (u_use_mask != 0) {
        vec2 mask_dim = vec2(max(textureSize(u_mask_tex, 0), ivec2(1)));
        vec2 uv = (gl_FragCoord.xy - vec2(u_viewport_origin)) / mask_dim;
        vec2 half_texel = vec2(0.5) / mask_dim;
        float cov = texture(u_mask_tex, clamp(uv, half_texel, vec2(1.0) - half_texel)).r;
        if (u_invert_mask != 0) {
            cov = 1.0 - cov;
        }
        alpha *= cov;
    }

    if (alpha <= 0.0001) discard;
    frag_color = vec4(straight * alpha, alpha);
}
"#;

const DEBUG_VERT_SRC: &str = r#"#version 330 core
layout (location = 0) in vec2 a_pos;
uniform mat4 u_mvp;
void main() {
    gl_Position = u_mvp * vec4(a_pos, 0.0, 1.0);
    gl_PointSize = 6.0;
}
"#;

const DEBUG_FRAG_SRC: &str = r#"#version 330 core
uniform vec4 u_color;
out vec4 frag_color;
void main() {
    frag_color = u_color;
}
"#;

// ============================================================================
// RAII GL 状态全量保存与恢复守卫（零污染 egui_glow 上下文）
// ============================================================================

struct GlStateSnapshot {
    draw_fbo: Option<glow::Framebuffer>,
    read_fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    scissor_enabled: bool,
    scissor_box: [i32; 4],
    blend_enabled: bool,
    blend_src_rgb: u32,
    blend_dst_rgb: u32,
    blend_src_alpha: u32,
    blend_dst_alpha: u32,
    blend_eq_rgb: u32,
    blend_eq_alpha: u32,
    cull_face_enabled: bool,
    depth_test_enabled: bool,
    stencil_test_enabled: bool,
    stencil_func: u32,
    stencil_ref: i32,
    stencil_value_mask: u32,
    stencil_writemask: u32,
    stencil_fail: u32,
    stencil_pass_depth_fail: u32,
    stencil_pass_depth_pass: u32,
    program_point_size_enabled: bool,
    active_texture: u32,
    tex_2d_slots: [Option<glow::Texture>; 7],
    active_tex_2d: Option<glow::Texture>,
    vao: Option<glow::VertexArray>,
    array_buf: Option<glow::Buffer>,
    elem_buf: Option<glow::Buffer>,
    program: Option<glow::Program>,
    color_mask: [bool; 4],
    clear_color: [f32; 4],
    unpack_alignment: i32,
    unpack_row_length: i32,
}

const TEX_UNITS: [u32; 7] = [
    glow::TEXTURE0,
    glow::TEXTURE1,
    glow::TEXTURE2,
    glow::TEXTURE3,
    glow::TEXTURE4,
    glow::TEXTURE5,
    glow::TEXTURE6,
];

struct GlStateGuard<'a> {
    gl: &'a glow::Context,
    snap: GlStateSnapshot,
}

impl<'a> GlStateGuard<'a> {
    unsafe fn capture(gl: &'a glow::Context) -> Self {
        let mut viewport = [0i32; 4];
        let mut scissor_box = [0i32; 4];
        let mut clear_color = [0.0f32; 4];
        unsafe {
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            gl.get_parameter_i32_slice(glow::SCISSOR_BOX, &mut scissor_box);
            gl.get_parameter_f32_slice(glow::COLOR_CLEAR_VALUE, &mut clear_color);

            let active_texture = gl.get_parameter_i32(glow::ACTIVE_TEXTURE) as u32;
            let active_tex_2d = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);

            let mut tex_2d_slots = [None; 7];
            for (slot, &unit) in tex_2d_slots.iter_mut().zip(TEX_UNITS.iter()) {
                gl.active_texture(unit);
                *slot = gl.get_parameter_texture(glow::TEXTURE_BINDING_2D);
            }
            gl.active_texture(active_texture);

            let snap = GlStateSnapshot {
                draw_fbo: gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING),
                read_fbo: gl.get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING),
                viewport,
                scissor_enabled: gl.is_enabled(glow::SCISSOR_TEST),
                scissor_box,
                blend_enabled: gl.is_enabled(glow::BLEND),
                blend_src_rgb: gl.get_parameter_i32(glow::BLEND_SRC_RGB) as u32,
                blend_dst_rgb: gl.get_parameter_i32(glow::BLEND_DST_RGB) as u32,
                blend_src_alpha: gl.get_parameter_i32(glow::BLEND_SRC_ALPHA) as u32,
                blend_dst_alpha: gl.get_parameter_i32(glow::BLEND_DST_ALPHA) as u32,
                blend_eq_rgb: gl.get_parameter_i32(glow::BLEND_EQUATION_RGB) as u32,
                blend_eq_alpha: gl.get_parameter_i32(glow::BLEND_EQUATION_ALPHA) as u32,
                cull_face_enabled: gl.is_enabled(glow::CULL_FACE),
                depth_test_enabled: gl.is_enabled(glow::DEPTH_TEST),
                stencil_test_enabled: gl.is_enabled(glow::STENCIL_TEST),
                stencil_func: gl.get_parameter_i32(glow::STENCIL_FUNC) as u32,
                stencil_ref: gl.get_parameter_i32(glow::STENCIL_REF),
                stencil_value_mask: gl.get_parameter_i32(glow::STENCIL_VALUE_MASK) as u32,
                stencil_writemask: gl.get_parameter_i32(glow::STENCIL_WRITEMASK) as u32,
                stencil_fail: gl.get_parameter_i32(glow::STENCIL_FAIL) as u32,
                stencil_pass_depth_fail: gl.get_parameter_i32(glow::STENCIL_PASS_DEPTH_FAIL) as u32,
                stencil_pass_depth_pass: gl.get_parameter_i32(glow::STENCIL_PASS_DEPTH_PASS) as u32,
                program_point_size_enabled: gl.is_enabled(glow::PROGRAM_POINT_SIZE),
                active_texture,
                tex_2d_slots,
                active_tex_2d,
                vao: gl.get_parameter_vertex_array(glow::VERTEX_ARRAY_BINDING),
                array_buf: gl.get_parameter_buffer(glow::ARRAY_BUFFER_BINDING),
                elem_buf: gl.get_parameter_buffer(glow::ELEMENT_ARRAY_BUFFER_BINDING),
                program: gl.get_parameter_program(glow::CURRENT_PROGRAM),
                color_mask: gl.get_parameter_bool_array::<4>(glow::COLOR_WRITEMASK),
                clear_color,
                unpack_alignment: gl.get_parameter_i32(glow::UNPACK_ALIGNMENT),
                unpack_row_length: gl.get_parameter_i32(glow::UNPACK_ROW_LENGTH),
            };
            Self { gl, snap }
        }
    }
}

impl Drop for GlStateGuard<'_> {
    fn drop(&mut self) {
        let gl = self.gl;
        let s = &self.snap;
        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, s.draw_fbo);
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, s.read_fbo);
            gl.viewport(s.viewport[0], s.viewport[1], s.viewport[2], s.viewport[3]);
            if s.scissor_enabled {
                gl.enable(glow::SCISSOR_TEST);
            } else {
                gl.disable(glow::SCISSOR_TEST);
            }
            gl.scissor(
                s.scissor_box[0],
                s.scissor_box[1],
                s.scissor_box[2],
                s.scissor_box[3],
            );
            if s.blend_enabled {
                gl.enable(glow::BLEND);
            } else {
                gl.disable(glow::BLEND);
            }
            gl.blend_func_separate(
                s.blend_src_rgb,
                s.blend_dst_rgb,
                s.blend_src_alpha,
                s.blend_dst_alpha,
            );
            gl.blend_equation_separate(s.blend_eq_rgb, s.blend_eq_alpha);
            if s.cull_face_enabled {
                gl.enable(glow::CULL_FACE);
            } else {
                gl.disable(glow::CULL_FACE);
            }
            if s.depth_test_enabled {
                gl.enable(glow::DEPTH_TEST);
            } else {
                gl.disable(glow::DEPTH_TEST);
            }
            if s.stencil_test_enabled {
                gl.enable(glow::STENCIL_TEST);
            } else {
                gl.disable(glow::STENCIL_TEST);
            }
            gl.stencil_func(s.stencil_func, s.stencil_ref, s.stencil_value_mask);
            gl.stencil_mask(s.stencil_writemask);
            gl.stencil_op(
                s.stencil_fail,
                s.stencil_pass_depth_fail,
                s.stencil_pass_depth_pass,
            );
            if s.program_point_size_enabled {
                gl.enable(glow::PROGRAM_POINT_SIZE);
            } else {
                gl.disable(glow::PROGRAM_POINT_SIZE);
            }
            gl.color_mask(
                s.color_mask[0],
                s.color_mask[1],
                s.color_mask[2],
                s.color_mask[3],
            );
            gl.clear_color(
                s.clear_color[0],
                s.clear_color[1],
                s.clear_color[2],
                s.clear_color[3],
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, s.unpack_alignment);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, s.unpack_row_length);

            for (&unit, &tex) in TEX_UNITS.iter().zip(s.tex_2d_slots.iter()) {
                gl.active_texture(unit);
                gl.bind_texture(glow::TEXTURE_2D, tex);
            }
            gl.active_texture(s.active_texture);
            if !TEX_UNITS.contains(&s.active_texture) {
                gl.bind_texture(glow::TEXTURE_2D, s.active_tex_2d);
            }

            gl.bind_vertex_array(s.vao);
            gl.bind_buffer(glow::ARRAY_BUFFER, s.array_buf);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, s.elem_buf);
            gl.use_program(s.program);
        }
    }
}

/// 初始化阶段失败时的 GL 资源回收守卫，确保零句柄泄漏。
struct InitCleanupGuard<'a> {
    gl: &'a glow::Context,
    programs: Vec<glow::Program>,
    vaos: Vec<glow::VertexArray>,
    buffers: Vec<glow::Buffer>,
    fbos: Vec<glow::Framebuffer>,
    textures: Vec<glow::Texture>,
    armed: bool,
}

impl<'a> InitCleanupGuard<'a> {
    fn new(gl: &'a glow::Context) -> Self {
        Self {
            gl,
            programs: Vec::new(),
            vaos: Vec::new(),
            buffers: Vec::new(),
            fbos: Vec::new(),
            textures: Vec::new(),
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InitCleanupGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        unsafe {
            for t in self.textures.drain(..) {
                self.gl.delete_texture(t);
            }
            for f in self.fbos.drain(..) {
                self.gl.delete_framebuffer(f);
            }
            for v in self.vaos.drain(..) {
                self.gl.delete_vertex_array(v);
            }
            for b in self.buffers.drain(..) {
                self.gl.delete_buffer(b);
            }
            for p in self.programs.drain(..) {
                self.gl.delete_program(p);
            }
        }
    }
}

// ============================================================================
// SoulRigGlRenderer 实现
// ============================================================================

impl SoulRigGlRenderer {
    pub fn new(gl: &glow::Context) -> Result<Self> {
        unsafe {
            let _guard = GlStateGuard::capture(gl);
            let mut cleanup = InitCleanupGuard::new(gl);

            let main_program = compile_program(gl, MESH_VERT_SRC, MAIN_FRAG_SRC)?;
            cleanup.programs.push(main_program);
            let mask_program = compile_program(gl, MESH_VERT_SRC, MASK_FRAG_SRC)?;
            cleanup.programs.push(mask_program);
            let depth_program = compile_program(gl, MESH_VERT_SRC, DEPTH_FRAG_SRC)?;
            cleanup.programs.push(depth_program);
            let composite_program = compile_program(gl, COMPOSITE_VERT_SRC, COMPOSITE_FRAG_SRC)?;
            cleanup.programs.push(composite_program);
            let debug_program = compile_program(gl, DEBUG_VERT_SRC, DEBUG_FRAG_SRC)?;
            cleanup.programs.push(debug_program);

            let main_uniforms = MainUniforms {
                mvp: gl.get_uniform_location(main_program, "u_mvp"),
                tex: gl.get_uniform_location(main_program, "u_tex"),
                mask_tex: gl.get_uniform_location(main_program, "u_mask_tex"),
                normal_tex: gl.get_uniform_location(main_program, "u_normal_tex"),
                aux_tex: gl.get_uniform_location(main_program, "u_aux_tex"),
                depth_tex: gl.get_uniform_location(main_program, "u_depth_tex"),
                opacity: gl.get_uniform_location(main_program, "u_opacity"),
                multiply_color: gl.get_uniform_location(main_program, "u_multiply_color"),
                screen_color: gl.get_uniform_location(main_program, "u_screen_color"),
                use_mask: gl.get_uniform_location(main_program, "u_use_mask"),
                invert_mask: gl.get_uniform_location(main_program, "u_invert_mask"),
                viewport_origin: gl.get_uniform_location(main_program, "u_viewport_origin"),
                ambient_multiply: gl.get_uniform_location(main_program, "u_ambient_multiply"),
                ambient_screen: gl.get_uniform_location(main_program, "u_ambient_screen"),
                bottom_fade: gl.get_uniform_location(main_program, "u_bottom_fade"),
                rim_color: gl.get_uniform_location(main_program, "u_rim_color"),
                canvas_size: gl.get_uniform_location(main_program, "u_canvas_size"),
                enable_25d: gl.get_uniform_location(main_program, "u_enable_25d"),
                material_id: gl.get_uniform_location(main_program, "u_material_id"),
                has_normal_map: gl.get_uniform_location(main_program, "u_has_normal_map"),
                has_aux_map: gl.get_uniform_location(main_program, "u_has_aux_map"),
                has_depth_pass: gl.get_uniform_location(main_program, "u_has_depth_pass"),
                mesh_depth_base: gl.get_uniform_location(main_program, "u_mesh_depth_base"),
                light_dir: gl.get_uniform_location(main_program, "u_light_dir"),
                head_rot_rad: gl.get_uniform_location(main_program, "u_head_rot_rad"),
                eye_gaze: gl.get_uniform_location(main_program, "u_eye_gaze"),
                toon_params: gl.get_uniform_location(main_program, "u_toon_params"),
                shadow_tint: gl.get_uniform_location(main_program, "u_shadow_tint"),
                ss_rim_color: gl.get_uniform_location(main_program, "u_ss_rim_color"),
                ss_rim_params: gl.get_uniform_location(main_program, "u_ss_rim_params"),
                hair_params: gl.get_uniform_location(main_program, "u_hair_params"),
                iris_params: gl.get_uniform_location(main_program, "u_iris_params"),
                face_sdf_tex: gl.get_uniform_location(main_program, "u_face_sdf_tex"),
                cast_shadow_tex: gl.get_uniform_location(main_program, "u_cast_shadow_tex"),
                head_yaw_rad: gl.get_uniform_location(main_program, "u_head_yaw_rad"),
                is_face_mesh: gl.get_uniform_location(main_program, "u_is_face_mesh"),
                receive_cast_shadow: gl.get_uniform_location(main_program, "u_receive_cast_shadow"),
                face_sdf_params: gl.get_uniform_location(main_program, "u_face_sdf_params"),
                cast_shadow_strength: gl.get_uniform_location(main_program, "u_cast_shadow_strength"),
                viewport_size: gl.get_uniform_location(main_program, "u_viewport_size"),
            };
            let mask_uniforms = MaskUniforms {
                mvp: gl.get_uniform_location(mask_program, "u_mvp"),
                tex: gl.get_uniform_location(mask_program, "u_tex"),
                opacity: gl.get_uniform_location(mask_program, "u_opacity"),
            };
            let depth_uniforms = DepthUniforms {
                mvp: gl.get_uniform_location(depth_program, "u_mvp"),
                tex: gl.get_uniform_location(depth_program, "u_tex"),
                aux_tex: gl.get_uniform_location(depth_program, "u_aux_tex"),
                has_aux_map: gl.get_uniform_location(depth_program, "u_has_aux_map"),
                opacity: gl.get_uniform_location(depth_program, "u_opacity"),
                mesh_depth_base: gl.get_uniform_location(depth_program, "u_mesh_depth_base"),
            };
            let composite_uniforms = CompositeUniforms {
                tex: gl.get_uniform_location(composite_program, "u_tex"),
                mask_tex: gl.get_uniform_location(composite_program, "u_mask_tex"),
                opacity: gl.get_uniform_location(composite_program, "u_opacity"),
                multiply_color: gl.get_uniform_location(composite_program, "u_multiply_color"),
                screen_color: gl.get_uniform_location(composite_program, "u_screen_color"),
                use_mask: gl.get_uniform_location(composite_program, "u_use_mask"),
                invert_mask: gl.get_uniform_location(composite_program, "u_invert_mask"),
                viewport_origin: gl.get_uniform_location(composite_program, "u_viewport_origin"),
            };
            let debug_uniforms = DebugUniforms {
                mvp: gl.get_uniform_location(debug_program, "u_mvp"),
                color: gl.get_uniform_location(debug_program, "u_color"),
            };

            let mesh_vao = gl
                .create_vertex_array()
                .map_err(|e| RigError::Render(format!("create mesh VAO failed: {e}")))?;
            cleanup.vaos.push(mesh_vao);
            let mesh_vbo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create mesh VBO failed: {e}")))?;
            cleanup.buffers.push(mesh_vbo);
            let mesh_ebo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create mesh EBO failed: {e}")))?;
            cleanup.buffers.push(mesh_ebo);

            gl.bind_vertex_array(Some(mesh_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh_vbo));
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(mesh_ebo));
            bind_mesh_vertex_layout(gl);

            // 全屏四边形 VAO/VBO（供 RGBA16F 离屏组合成使用）
            let quad_vao = gl
                .create_vertex_array()
                .map_err(|e| RigError::Render(format!("create quad VAO failed: {e}")))?;
            cleanup.vaos.push(quad_vao);
            let quad_vbo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create quad VBO failed: {e}")))?;
            cleanup.buffers.push(quad_vbo);
            #[rustfmt::skip]
            let quad_verts: [f32; 16] = [
                -1.0, -1.0, 0.0, 0.0,
                 1.0, -1.0, 1.0, 0.0,
                -1.0,  1.0, 0.0, 1.0,
                 1.0,  1.0, 1.0, 1.0,
            ];
            gl.bind_vertex_array(Some(quad_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo));
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                f32_slice_as_bytes(&quad_verts),
                glow::STATIC_DRAW,
            );
            bind_mesh_vertex_layout(gl);

            let debug_vao = gl
                .create_vertex_array()
                .map_err(|e| RigError::Render(format!("create debug VAO failed: {e}")))?;
            cleanup.vaos.push(debug_vao);
            let debug_vbo = gl
                .create_buffer()
                .map_err(|e| RigError::Render(format!("create debug VBO failed: {e}")))?;
            cleanup.buffers.push(debug_vbo);
            gl.bind_vertex_array(Some(debug_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(debug_vbo));
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(
                0,
                2,
                glow::FLOAT,
                false,
                2 * std::mem::size_of::<f32>() as i32,
                0,
            );

            let mask_fbo = gl
                .create_framebuffer()
                .map_err(|e| RigError::Render(format!("create mask FBO failed: {e}")))?;
            cleanup.fbos.push(mask_fbo);
            let mask_tex = gl
                .create_texture()
                .map_err(|e| RigError::Render(format!("create mask texture failed: {e}")))?;
            cleanup.textures.push(mask_tex);

            let depth_fbo = gl
                .create_framebuffer()
                .map_err(|e| RigError::Render(format!("create depth FBO failed: {e}")))?;
            cleanup.fbos.push(depth_fbo);
            let depth_tex = gl
                .create_texture()
                .map_err(|e| RigError::Render(format!("create depth texture failed: {e}")))?;
            cleanup.textures.push(depth_tex);

            let iso_fbo = gl
                .create_framebuffer()
                .map_err(|e| RigError::Render(format!("create isolated group FBO failed: {e}")))?;
            cleanup.fbos.push(iso_fbo);
            let iso_tex = gl
                .create_texture()
                .map_err(|e| RigError::Render(format!("create isolated group texture failed: {e}")))?;
            cleanup.textures.push(iso_tex);

            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            let face_sdf_tex = create_face_sdf_r8_texture(gl)?;
            cleanup.textures.push(face_sdf_tex);

            let cast_shadow_fbo = gl
                .create_framebuffer()
                .map_err(|e| RigError::Render(format!("create cast shadow FBO failed: {e}")))?;
            cleanup.fbos.push(cast_shadow_fbo);
            let cast_shadow_tex = gl
                .create_texture()
                .map_err(|e| RigError::Render(format!("create cast shadow texture failed: {e}")))?;
            cleanup.textures.push(cast_shadow_tex);

            let fallback_normal_tex = create_1x1_rgba_texture(gl, [128, 128, 255, 255])?;
            cleanup.textures.push(fallback_normal_tex);
            let fallback_aux_tex = create_1x1_rgba_texture(gl, [128, 255, 128, 255])?;
            cleanup.textures.push(fallback_aux_tex);
            let fallback_cast_shadow_tex = create_1x1_rgba_texture(gl, [0, 0, 0, 255])?;
            cleanup.textures.push(fallback_cast_shadow_tex);

            cleanup.disarm();
            Ok(Self {
                main_program,
                main_uniforms,
                mask_program,
                mask_uniforms,
                depth_program,
                depth_uniforms,
                composite_program,
                composite_uniforms,
                debug_program,
                debug_uniforms,
                mesh_vao,
                mesh_vbo,
                mesh_ebo,
                mesh_vbo_cap: 0,
                mesh_ebo_cap: 0,
                mesh_buffer_pool: HashMap::new(),
                frame_counter: 0,
                vertex_scratch: Vec::new(),
                index_scratch: Vec::new(),
                cached_document_generation: None,
                art_indices_by_id: Arc::new(HashMap::new()),
                isolated_group_indices_by_id: Arc::new(HashMap::new()),
                topology_digests_by_mesh_id: Arc::new(HashMap::new()),
                quad_vao,
                quad_vbo,
                debug_vao,
                debug_vbo,
                debug_vbo_cap: 0,
                mask_fbo,
                mask_tex,
                mask_size: (0, 0),
                depth_fbo,
                depth_tex,
                depth_size: (0, 0),
                iso_fbo,
                iso_tex,
                iso_size: (0, 0),
                face_sdf_tex,
                cast_shadow_fbo,
                cast_shadow_tex,
                cast_shadow_size: (0, 0),
                fallback_normal_tex,
                fallback_aux_tex,
                fallback_cast_shadow_tex,
                textures: HashMap::new(),
                material_maps: HashMap::new(),
                last_synced_doc: None,
                last_synced_generation: None,
                ambient_light: AmbientLightConfig::default(),
            })
        }
    }

    /// 设置实时环境光融合与底部羽化配置。
    pub fn set_ambient_light(&mut self, config: AmbientLightConfig) {
        self.ambient_light = config;
    }

    /// 读取当前实时环境光配置。
    pub fn ambient_light(&self) -> AmbientLightConfig {
        self.ambient_light
    }

    /// 显式上传或更新单个网格的 2.5D 法线 / 辅助深度贴图缓存。
    pub fn set_mesh_material_maps(
        &mut self,
        gl: &glow::Context,
        mesh_id: &str,
        maps: &MeshMaterialMaps,
    ) -> Result<()> {
        if maps.is_empty() {
            self.clear_mesh_material_maps(gl, mesh_id);
            return Ok(());
        }
        unsafe {
            let _guard = GlStateGuard::capture(gl);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            self.sync_single_material_map_inner(gl, mesh_id, maps)
        }
    }

    /// 清除单个网格缓存的 2.5D 法线 / 辅助深度贴图。
    pub fn clear_mesh_material_maps(&mut self, gl: &glow::Context, mesh_id: &str) {
        if let Some(entry) = self.material_maps.remove(mesh_id) {
            unsafe {
                if let Some(n) = entry.normal {
                    gl.delete_texture(n.handle);
                }
                if let Some(a) = entry.aux {
                    gl.delete_texture(a.handle);
                }
            }
        }
    }

    /// 汇总当前已上传 OpenGL 纹理（含全链 Mipmap）、2.5D 材质图与各离屏 FBO 的估算显存占用（字节）。
    pub fn estimated_vram_bytes(&self) -> u64 {
        let tex_bytes: u64 = self.textures.values().map(|t| t.vram_bytes).sum();
        let map_bytes: u64 = self
            .material_maps
            .values()
            .map(|m| {
                m.normal.as_ref().map_or(0, |t| t.vram_bytes)
                    + m.aux.as_ref().map_or(0, |t| t.vram_bytes)
            })
            .sum();
        let mask_bytes = if self.mask_size.0 > 0 && self.mask_size.1 > 0 {
            (self.mask_size.0 as u64).saturating_mul(self.mask_size.1 as u64)
        } else {
            0
        };
        let depth_bytes = if self.depth_size.0 > 0 && self.depth_size.1 > 0 {
            (self.depth_size.0 as u64)
                .saturating_mul(self.depth_size.1 as u64)
                .saturating_mul(2)
        } else {
            0
        };
        let iso_bytes = if self.iso_size.0 > 0 && self.iso_size.1 > 0 {
            (self.iso_size.0 as u64)
                .saturating_mul(self.iso_size.1 as u64)
                .saturating_mul(8)
        } else {
            0
        };
        let face_sdf_bytes = (FACE_SDF_SIZE as u64).saturating_mul(FACE_SDF_SIZE as u64);
        let cast_shadow_bytes = if self.cast_shadow_size.0 > 0 && self.cast_shadow_size.1 > 0 {
            (self.cast_shadow_size.0 as u64)
                .saturating_mul(self.cast_shadow_size.1 as u64)
                .saturating_mul(2)
        } else {
            0
        };
        tex_bytes
            .saturating_add(map_bytes)
            .saturating_add(mask_bytes)
            .saturating_add(depth_bytes)
            .saturating_add(iso_bytes)
            .saturating_add(face_sdf_bytes)
            .saturating_add(cast_shadow_bytes)
    }

    /// `estimated_vram_bytes` 的简写别名。
    #[inline]
    pub fn vram_bytes(&self) -> u64 {
        self.estimated_vram_bytes()
    }

    fn refresh_document_caches(&mut self, doc: &SoulRigDocument) {
        let generation = document_generation_key(doc);
        if self.cached_document_generation == Some(generation) {
            return;
        }

        let mut art_indices = HashMap::with_capacity(doc.meshes.len());
        let mut topology_digests = HashMap::with_capacity(doc.meshes.len());
        for (index, mesh) in doc.meshes.iter().enumerate() {
            art_indices.insert(mesh.id.clone(), index);
            topology_digests.insert(mesh.id.clone(), mesh_topology_digest(mesh));
        }
        let isolated_groups = doc
            .render_groups
            .iter()
            .enumerate()
            .filter(|(_, group)| group.mode == RenderGroupMode::Isolated)
            .map(|(index, group)| (group.id.clone(), index))
            .collect::<HashMap<_, _>>();
        self.art_indices_by_id = Arc::new(art_indices);
        self.isolated_group_indices_by_id = Arc::new(isolated_groups);
        self.topology_digests_by_mesh_id = Arc::new(topology_digests);
        self.cached_document_generation = Some(generation);
    }

    /// 同步文档中的纹理至 GPU Premultiplied RGBA8 纹理缓存，自动清理已移除或置空纹理。
    pub fn sync_textures(&mut self, gl: &glow::Context, doc: &SoulRigDocument) -> Result<()> {
        self.refresh_document_caches(doc);
        let generation = document_generation_key(doc);
        if self.cached_document_generation == Some(generation)
            && self.last_synced_generation == Some(generation)
            && self.last_synced_doc.as_ref().is_some_and(|key| self.textures.len() == key.non_empty_count)
        {
            return Ok(());
        }
        let fast_key = compute_doc_textures_fast_key(doc);
        if self.last_synced_doc.as_ref() == Some(&fast_key)
            && self.textures.len() == fast_key.non_empty_count
        {
            return Ok(());
        }
        unsafe {
            let _guard = GlStateGuard::capture(gl);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            self.sync_textures_inner(gl, doc)
        }
    }

    fn sync_textures_inner(&mut self, gl: &glow::Context, doc: &SoulRigDocument) -> Result<()> {
        self.refresh_document_caches(doc);
        let generation = document_generation_key(doc);
        if self.last_synced_generation == Some(generation)
            && self.last_synced_doc.as_ref().is_some_and(|key| self.textures.len() == key.non_empty_count)
        {
            return Ok(());
        }
        let fast_key = compute_doc_textures_fast_key(doc);
        if self.last_synced_doc.as_ref() == Some(&fast_key)
            && self.textures.len() == fast_key.non_empty_count
        {
            return Ok(());
        }

        let (normal_ids, aux_ids) = collect_linear_data_texture_ids(doc);
        let mut active_ids: HashSet<&str> = HashSet::with_capacity(doc.textures.len());
        for t in &doc.textures {
            if t.png_bytes.is_empty() {
                if let Some(removed) = self.textures.remove(&t.id) {
                    unsafe {
                        gl.delete_texture(removed.handle);
                    }
                }
                continue;
            }
            active_ids.insert(t.id.as_str());
            let is_normal = normal_ids.contains(&t.id);
            let is_aux = aux_ids.contains(&t.id);
            let is_linear_data = is_normal || is_aux;

            let mut hasher = Crc32::new();
            hasher.update(&t.png_bytes);
            let crc = hasher.finalize();
            let byte_len = t.png_bytes.len();

            let up_to_date = self.textures.get(&t.id).is_some_and(|c| {
                c.byte_len == byte_len && c.crc32 == crc && c.is_linear_data == is_linear_data
            });
            if up_to_date {
                continue;
            }

            let img = image::load_from_memory(&t.png_bytes)
                .map_err(|e| RigError::Image(format!("GL decode texture '{}' failed: {e}", t.id)))?
                .to_rgba8();
            let w = img.width() as i32;
            let h = img.height() as i32;
            let mut upload_rgba = img.into_raw();
            // Normal/Aux 严格跳过 Premultiply 并做 4px 边缘扩张；Color 先做 4px Alpha Bleed 再 Premultiply
            prepare_texture_rgba8_for_gl(
                &mut upload_rgba,
                w.max(0) as usize,
                h.max(0) as usize,
                is_normal,
                is_aux,
            );

            unsafe {
                let handle = if let Some(existing) = self.textures.get(&t.id) {
                    existing.handle
                } else {
                    gl.create_texture()
                        .map_err(|e| RigError::Render(format!("create texture failed: {e}")))?
                };
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(handle));
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR_MIPMAP_LINEAR as i32,
                );
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::CLAMP_TO_EDGE as i32,
                );
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    w,
                    h,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(&upload_rgba)),
                );
                gl.generate_mipmap(glow::TEXTURE_2D);
                let vram_bytes =
                    estimate_rgba8_mipmapped_vram_bytes(w.max(0) as u32, h.max(0) as u32);
                self.textures.insert(
                    t.id.clone(),
                    CachedGlTexture {
                        handle,
                        byte_len,
                        crc32: crc,
                        vram_bytes,
                        is_linear_data,
                    },
                );
            }
        }

        // 清理文档中已不存在的旧纹理
        let stale: Vec<String> = self
            .textures
            .keys()
            .filter(|k| !active_ids.contains(k.as_str()))
            .cloned()
            .collect();
        for key in stale {
            if let Some(removed) = self.textures.remove(&key) {
                unsafe {
                    gl.delete_texture(removed.handle);
                }
            }
        }

        self.last_synced_doc = Some(fast_key);
        self.last_synced_generation = Some(generation);
        Ok(())
    }

    fn sync_single_material_map_inner(
        &mut self,
        gl: &glow::Context,
        mesh_id: &str,
        maps: &MeshMaterialMaps,
    ) -> Result<()> {
        let expected_len = (maps.width as usize)
            .checked_mul(maps.height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| RigError::Render("material map dimensions overflow".into()))?;
        if expected_len == 0 {
            return Ok(());
        }

        let entry = self
            .material_maps
            .entry(mesh_id.to_owned())
            .or_insert(CachedMaterialMapTex {
                normal: None,
                aux: None,
            });

        if let Some(normal_bytes) = maps.normal_rgba.as_deref() {
            if normal_bytes.len() == expected_len {
                upload_or_update_raw_rgba_tex(
                    gl,
                    glow::TEXTURE2,
                    maps.width,
                    maps.height,
                    normal_bytes,
                    [128, 128, 255, 255],
                    &mut entry.normal,
                )?;
            }
        } else if let Some(old) = entry.normal.take() {
            unsafe {
                gl.delete_texture(old.handle);
            }
        }

        if let Some(aux_bytes) = maps.aux_rgba.as_deref() {
            if aux_bytes.len() == expected_len {
                upload_or_update_raw_rgba_tex(
                    gl,
                    glow::TEXTURE3,
                    maps.width,
                    maps.height,
                    aux_bytes,
                    [0, 255, 128, 255],
                    &mut entry.aux,
                )?;
            }
        } else if let Some(old) = entry.aux.take() {
            unsafe {
                gl.delete_texture(old.handle);
            }
        }
        Ok(())
    }

    fn ensure_mask_fbo(&mut self, gl: &glow::Context, width: i32, height: i32) -> Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        if self.mask_size == (w, h) {
            return Ok(());
        }
        unsafe {
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                w,
                h,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.mask_fbo));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.mask_tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(RigError::Render(format!(
                    "Alpha Coverage Mask FBO incomplete: status {status:#x}"
                )));
            }
        }
        self.mask_size = (w, h);
        Ok(())
    }

    fn ensure_depth_fbo(&mut self, gl: &glow::Context, width: i32, height: i32) -> Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        if self.depth_size == (w, h) {
            return Ok(());
        }
        unsafe {
            gl.active_texture(glow::TEXTURE4);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.depth_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R16F as i32,
                w,
                h,
                0,
                glow::RED,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(None),
            );

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.depth_fbo));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.depth_tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(RigError::Render(format!(
                    "2.5D R16F Depth Pass FBO incomplete: status {status:#x}"
                )));
            }
        }
        self.depth_size = (w, h);
        Ok(())
    }

    fn ensure_iso_fbo(&mut self, gl: &glow::Context, width: i32, height: i32) -> Result<()> {
        let w = width.max(1);
        let h = height.max(1);
        if self.iso_size == (w, h) {
            return Ok(());
        }
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.iso_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA16F as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(None),
            );

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.iso_fbo));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.iso_tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(RigError::Render(format!(
                    "Isolated Group RGBA16F FBO incomplete: status {status:#x}"
                )));
            }
        }
        self.iso_size = (w, h);
        Ok(())
    }

    /// 确保半分辨率 `RG8` 动态投影 FBO（R=发丝投脸，G=下巴投脖）就绪，显存极省且自带柔边过滤。
    fn ensure_cast_shadow_fbo(&mut self, gl: &glow::Context, width: i32, height: i32) -> Result<()> {
        let w = ((width + 1) / 2).max(1);
        let h = ((height + 1) / 2).max(1);
        if self.cast_shadow_size == (w, h) {
            return Ok(());
        }
        unsafe {
            gl.active_texture(glow::TEXTURE6);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.cast_shadow_tex));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RG8 as i32,
                w,
                h,
                0,
                glow::RG,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );

            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.cast_shadow_fbo));
            gl.framebuffer_texture_2d(
                glow::DRAW_FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(self.cast_shadow_tex),
                0,
            );
            let status = gl.check_framebuffer_status(glow::DRAW_FRAMEBUFFER);
            if status != glow::FRAMEBUFFER_COMPLETE {
                return Err(RigError::Render(format!(
                    "Dynamic Cast Shadow FBO incomplete: status {status:#x}"
                )));
            }
        }
        self.cast_shadow_size = (w, h);
        Ok(())
    }

    /// 渲染当前已求值帧到当前绑定的 OpenGL Framebuffer 指定视口，严格保护并恢复 GL 状态。
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        viewport: GlViewport,
        pan_px: Point2,
        zoom: f32,
        debug: DebugOverlayOptions,
    ) -> Result<()> {
        let ambient = self.ambient_light;
        self.render_with_ambient(gl, doc, evaluated, viewport, pan_px, zoom, debug, ambient)
    }

    /// 渲染当前已求值帧并显式指定 `AmbientLightConfig`（100% 保持原签名与向后兼容）。
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_ambient(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        viewport: GlViewport,
        pan_px: Point2,
        zoom: f32,
        debug: DebugOverlayOptions,
        ambient: AmbientLightConfig,
    ) -> Result<()> {
        let disabled = Render25DState::disabled();
        self.render_with_25d(
            gl,
            doc,
            evaluated,
            viewport,
            pan_px,
            zoom,
            debug,
            ambient,
            &disabled,
        )
    }

    /// 次世代 2.5D NPR 实时渲染入口：支持切线空间法线旋转、Toon Ramp、`R16F` 深度 SS Rim Light、
    /// 发丝天使环、眼睛虹膜视差与 `RGBA16F` 离屏隔离组合成。
    #[allow(clippy::too_many_arguments)]
    pub fn render_with_25d(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        viewport: GlViewport,
        pan_px: Point2,
        zoom: f32,
        debug: DebugOverlayOptions,
        ambient: AmbientLightConfig,
        state_25d: &Render25DState,
    ) -> Result<()> {
        if viewport.width <= 0 || viewport.height <= 0 {
            return Ok(());
        }
        let mut vertex_scratch = std::mem::take(&mut self.vertex_scratch);
        let mut index_scratch = std::mem::take(&mut self.index_scratch);
        let result = self.render_with_25d_scratch(
            gl,
            doc,
            evaluated,
            viewport,
            pan_px,
            zoom,
            debug,
            ambient,
            state_25d,
            &mut vertex_scratch,
            &mut index_scratch,
        );
        self.vertex_scratch = vertex_scratch;
        self.index_scratch = index_scratch;
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn render_with_25d_scratch(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        viewport: GlViewport,
        pan_px: Point2,
        zoom: f32,
        debug: DebugOverlayOptions,
        ambient: AmbientLightConfig,
        state_25d: &Render25DState,
        vertex_scratch: &mut Vec<f32>,
        index_scratch: &mut Vec<u32>,
    ) -> Result<()> {
        if viewport.width <= 0 || viewport.height <= 0 {
            return Ok(());
        }

        self.frame_counter = self.frame_counter.wrapping_add(1);
        let cfg = state_25d.config;
        let shading_25d = cfg.is_shading_active();
        let need_depth_pass = shading_25d && cfg.rim_strength > 1e-4;
        let need_cast_shadow_pass = shading_25d && cfg.cast_shadow_strength > 0.001;

        self.refresh_document_caches(doc);
        let art_indices = Arc::clone(&self.art_indices_by_id);
        let isolated_group_indices = Arc::clone(&self.isolated_group_indices_by_id);

        // 计算连续深度基线（与绘制顺序单调递增，并融合 Phase 1A 透传的动态 3D 代理壳 depth_bias）
        let total_meshes = evaluated.meshes.len().max(1);
        let mesh_depth_base = |idx: usize, depth_bias: f32| -> f32 {
            let order_d = 0.12 + 0.78 * (idx as f32 / total_meshes as f32);
            (order_d + (depth_bias * 0.0015).clamp(-0.08, 0.08)).clamp(0.06, 0.96)
        };

        unsafe {
            let guard = GlStateGuard::capture(gl);
            let target_fbo = guard.snap.draw_fbo;
            let orig_scissor = guard.snap.scissor_enabled;
            let orig_scissor_box = guard.snap.scissor_box;

            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            self.sync_textures_inner(gl, doc)?;
            for (mid, maps) in &state_25d.mesh_maps {
                self.sync_single_material_map_inner(gl, mid, maps)?;
            }
            self.ensure_mask_fbo(gl, viewport.width, viewport.height)?;
            if need_depth_pass {
                self.ensure_depth_fbo(gl, viewport.width, viewport.height)?;
            }
            if need_cast_shadow_pass {
                self.ensure_cast_shadow_fbo(gl, viewport.width, viewport.height)?;
            }
            if cfg.isolated_groups_enabled && !isolated_group_indices.is_empty() {
                self.ensure_iso_fbo(gl, viewport.width, viewport.height)?;
            }

            let mvp = build_canvas_mvp(
                doc.canvas.width as f32,
                doc.canvas.height as f32,
                viewport.width as f32,
                viewport.height as f32,
                pan_px,
                zoom,
            );

            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DEPTH_TEST);
            gl.color_mask(true, true, true, true);

            vertex_scratch.clear();
            index_scratch.clear();

            // ================================================================
            // Pass 1：R16F 连续深度 Pass（仅写入实心像素，用于 SS Rim Light）
            // ================================================================
            if need_depth_pass {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.depth_fbo));
                gl.disable(glow::SCISSOR_TEST);
                gl.viewport(0, 0, viewport.width, viewport.height);
                gl.disable(glow::BLEND);
                gl.clear_color(0.0, 0.0, 0.0, 0.0);
                gl.clear(glow::COLOR_BUFFER_BIT);
                gl.use_program(Some(self.depth_program));
                gl.uniform_matrix_4_f32_slice(self.depth_uniforms.mvp.as_ref(), false, &mvp);
                gl.uniform_1_i32(self.depth_uniforms.tex.as_ref(), 0);
                gl.uniform_1_i32(self.depth_uniforms.aux_tex.as_ref(), 3);
                gl.bind_vertex_array(Some(self.mesh_vao));

                for (idx, mesh) in evaluated.meshes.iter().enumerate() {
                    if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                        continue;
                    }
                    // 仅正常覆盖类网格写入连续轮廓深度，避免 Add/Multiply 阴影与光晕误抬深度
                    if matches!(mesh.blend_mode, BlendMode::Add | BlendMode::Multiply) {
                        continue;
                    }
                    let Some(tex_handle) = self.textures.get(&mesh.texture_id).map(|t| t.handle)
                    else {
                        continue;
                    };
                    let aux_handle = self
                        .material_maps
                        .get(&mesh.mesh_id)
                        .and_then(|m| m.aux.as_ref().map(|t| t.handle))
                        .or_else(|| {
                            mesh.aux_texture_id
                                .as_deref()
                                .and_then(|tid| self.textures.get(tid).map(|t| t.handle))
                        });

                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(tex_handle));
                    gl.active_texture(glow::TEXTURE3);
                    gl.bind_texture(
                        glow::TEXTURE_2D,
                        Some(aux_handle.unwrap_or(self.fallback_aux_tex)),
                    );
                    gl.uniform_1_i32(
                        self.depth_uniforms.has_aux_map.as_ref(),
                        i32::from(aux_handle.is_some()),
                    );
                    gl.uniform_1_f32(self.depth_uniforms.opacity.as_ref(), mesh.opacity);
                    gl.uniform_1_f32(
                        self.depth_uniforms.mesh_depth_base.as_ref(),
                        mesh_depth_base(idx, mesh.depth_bias),
                    );
                    self.upload_and_draw_pooled_mesh(
                        gl,
                        mesh,
                        vertex_scratch,
                        index_scratch,
                    );
                }
            }

            // 预计算 2.5D 帧级常量
            let light_dir = cfg.light_dir();
            let ss_rim_rgb = cfg.rim_color_rgb();
            let head_rot_rad = [
                state_25d.head_angles_deg[0].clamp(-45.0, 45.0).to_radians(),
                state_25d.head_angles_deg[1].clamp(-45.0, 45.0).to_radians(),
                state_25d.head_angles_deg[2].clamp(-45.0, 45.0).to_radians(),
            ];
            let eye_gaze = [
                state_25d.eye_gaze[0].clamp(-1.0, 1.0),
                state_25d.eye_gaze[1].clamp(-1.0, 1.0),
            ];

            // ================================================================
            // Pass 1b：轻量级动态发丝投脸 (R) & 下巴投脖 (G) 阴影遮罩 Pass
            // ================================================================
            if need_cast_shadow_pass {
                self.render_cast_shadow_pass(
                    gl,
                    doc,
                    evaluated,
                    &art_indices,
                    &mvp,
                    light_dir,
                    cfg.cast_shadow_offset_px,
                    vertex_scratch,
                    index_scratch,
                );
            }

            // 切回主目标 Framebuffer 与状态
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
            gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
            if orig_scissor {
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(
                    orig_scissor_box[0],
                    orig_scissor_box[1],
                    orig_scissor_box[2],
                    orig_scissor_box[3],
                );
            }
            gl.enable(glow::BLEND);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);

            // 若当前目标 FBO 具备 Stencil Buffer 且启用了刘海透眼，仅在视口区域清零 Stencil
            let use_eye_stencil = shading_25d
                && cfg.hair_eye_stencil_alpha < 0.999
                && detect_draw_fbo_has_stencil(gl, target_fbo);
            if use_eye_stencil {
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(viewport.x, viewport.y, viewport.width, viewport.height);
                gl.stencil_mask(0xFF);
                gl.clear_stencil(0);
                gl.clear(glow::STENCIL_BUFFER_BIT);
                if orig_scissor {
                    gl.scissor(
                        orig_scissor_box[0],
                        orig_scissor_box[1],
                        orig_scissor_box[2],
                        orig_scissor_box[3],
                    );
                } else {
                    gl.disable(glow::SCISSOR_TEST);
                }
            }
            gl.disable(glow::STENCIL_TEST);

            // ================================================================
            // Pass 2：主色彩渲染（支持 Isolated 离屏组 RGBA16F 自动切分合成）
            // ================================================================
            let mut cached_mask_key: Option<Vec<String>> = None;
            let mut cursor = 0usize;
            while cursor < evaluated.meshes.len() {
                let first_mesh = &evaluated.meshes[cursor];
                let first_iso_group = mesh_by_cached_index(doc, &art_indices, &first_mesh.mesh_id)
                    .and_then(|art| art.render_group_id.as_deref())
                    .and_then(|group_id| {
                        isolated_group_indices
                            .get(group_id)
                            .and_then(|index| doc.render_groups.get(*index))
                    });

                if let Some(rg) = first_iso_group {
                    // 收集连续属于同一 Isolated 组的所有网格
                    let start = cursor;
                    let mut end = cursor + 1;
                    while end < evaluated.meshes.len() {
                        let next_gid = mesh_by_cached_index(
                            doc,
                            &art_indices,
                            &evaluated.meshes[end].mesh_id,
                        )
                        .and_then(|art| art.render_group_id.as_deref());
                        if next_gid == Some(rg.id.as_str()) {
                            end += 1;
                        } else {
                            break;
                        }
                    }
                    cursor = end;

                    if rg.opacity <= 1e-4 {
                        continue;
                    }

                    // 2a. 清空 RGBA16F 离屏组 FBO，在零偏移 [0..vp.w, 0..vp.h] 中绘制组内子网格
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.iso_fbo));
                    gl.disable(glow::SCISSOR_TEST);
                    gl.viewport(0, 0, viewport.width, viewport.height);
                    gl.clear_color(0.0, 0.0, 0.0, 0.0);
                    gl.clear(glow::COLOR_BUFFER_BIT);

                    for idx in start..end {
                        let mesh = &evaluated.meshes[idx];
                        if !mesh.visible || mesh.indices.len() < 3 {
                            continue;
                        }
                        let art = mesh_by_cached_index(doc, &art_indices, &mesh.mesh_id);
                        let local = resolve_isolated_child_override(mesh, art, rg);
                        if local.opacity <= 1e-4 {
                            continue;
                        }
                        if !local.mask_meshes.is_empty() {
                            self.render_mask_pass(
                                gl,
                                evaluated,
                                &local.mask_meshes,
                                viewport,
                                &mvp,
                                &mut cached_mask_key,
                                vertex_scratch,
                                index_scratch,
                            );
                            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.iso_fbo));
                            gl.disable(glow::SCISSOR_TEST);
                            gl.viewport(0, 0, viewport.width, viewport.height);
                        }
                        let semantic = art.map(|a| a.semantic).unwrap_or(SemanticPart::Unknown);
                        let mat_id = MaterialId::from_semantic(semantic);
                        gl.disable(glow::STENCIL_TEST);
                        self.draw_single_main_mesh(
                            gl,
                            doc,
                            mesh,
                            local.opacity,
                            local.multiply_color,
                            local.screen_color,
                            !local.mask_meshes.is_empty(),
                            local.invert_mask,
                            (0, 0),
                            (viewport.width, viewport.height),
                            &mvp,
                            ambient,
                            shading_25d,
                            semantic,
                            mat_id,
                            need_depth_pass,
                            need_cast_shadow_pass,
                            mesh_depth_base(idx, mesh.depth_bias),
                            light_dir,
                            head_rot_rad,
                            eye_gaze,
                            cfg,
                            ss_rim_rgb,
                            vertex_scratch,
                            index_scratch,
                        );
                    }

                    // 2b. 若组自身带遮罩，则先更新 R8 Mask FBO
                    let rg_use_mask = !rg.mask_meshes.is_empty();
                    if rg_use_mask {
                        self.render_mask_pass(
                            gl,
                            evaluated,
                            &rg.mask_meshes,
                            viewport,
                            &mvp,
                            &mut cached_mask_key,
                            vertex_scratch,
                            index_scratch,
                        );
                    }

                    // 2c. 切回主目标 FBO，将 RGBA16F 离屏组整体无重影合成到主画面
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                    gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                    if orig_scissor {
                        gl.enable(glow::SCISSOR_TEST);
                        gl.scissor(
                            orig_scissor_box[0],
                            orig_scissor_box[1],
                            orig_scissor_box[2],
                            orig_scissor_box[3],
                        );
                    }
                    apply_blend_mode(gl, rg.blend_mode);
                    gl.use_program(Some(self.composite_program));
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.iso_tex));
                    gl.uniform_1_i32(self.composite_uniforms.tex.as_ref(), 0);
                    gl.active_texture(glow::TEXTURE1);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
                    gl.uniform_1_i32(self.composite_uniforms.mask_tex.as_ref(), 1);
                    gl.uniform_1_f32(self.composite_uniforms.opacity.as_ref(), rg.opacity.clamp(0.0, 1.0));
                    gl.uniform_4_f32_slice(
                        self.composite_uniforms.multiply_color.as_ref(),
                        &rg.multiply_color,
                    );
                    gl.uniform_4_f32_slice(
                        self.composite_uniforms.screen_color.as_ref(),
                        &rg.screen_color,
                    );
                    gl.uniform_1_i32(
                        self.composite_uniforms.use_mask.as_ref(),
                        i32::from(rg_use_mask),
                    );
                    gl.uniform_1_i32(
                        self.composite_uniforms.invert_mask.as_ref(),
                        i32::from(rg.invert_mask),
                    );
                    gl.uniform_2_i32(
                        self.composite_uniforms.viewport_origin.as_ref(),
                        viewport.x,
                        viewport.y,
                    );
                    gl.bind_vertex_array(Some(self.quad_vao));
                    gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
                } else {
                    let idx = cursor;
                    cursor += 1;
                    let mesh = &evaluated.meshes[idx];
                    if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                        continue;
                    }
                    if !self.textures.contains_key(&mesh.texture_id) {
                        continue;
                    }

                    let use_mask = !mesh.mask_meshes.is_empty();
                    if use_mask {
                        self.render_mask_pass(
                            gl,
                            evaluated,
                            &mesh.mask_meshes,
                            viewport,
                            &mvp,
                            &mut cached_mask_key,
                            vertex_scratch,
                            index_scratch,
                        );
                    }
                    gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                    gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                    if orig_scissor {
                        gl.enable(glow::SCISSOR_TEST);
                        gl.scissor(
                            orig_scissor_box[0],
                            orig_scissor_box[1],
                            orig_scissor_box[2],
                            orig_scissor_box[3],
                        );
                    }

                    let semantic = mesh_by_cached_index(doc, &art_indices, &mesh.mesh_id)
                        .map(|art| art.semantic)
                        .unwrap_or(SemanticPart::Unknown);
                    let mat_id = MaterialId::from_semantic(semantic);
                    let marks_eye = semantic.is_eye_iris()
                        || semantic.is_eye_pupil()
                        || semantic.is_eye_highlight()
                        || semantic.is_eye_white()
                        || semantic.is_eye_sclera_shadow();
                    let is_hair_bang =
                        semantic.is_hair_front() && semantic != SemanticPart::Ahoge;

                    if use_eye_stencil && marks_eye {
                        // 在眼部虹膜/瞳孔/高光/眼白实心区域写入 Stencil = 1，保护异色瞳不被前发糊死
                        gl.enable(glow::STENCIL_TEST);
                        gl.stencil_func(glow::ALWAYS, 1, 0xFF);
                        gl.stencil_op(glow::KEEP, glow::KEEP, glow::REPLACE);
                        gl.stencil_mask(0xFF);
                        self.draw_single_main_mesh(
                            gl,
                            doc,
                            mesh,
                            mesh.opacity,
                            mesh.multiply_color,
                            mesh.screen_color,
                            use_mask,
                            mesh.invert_mask,
                            (viewport.x, viewport.y),
                            (viewport.width, viewport.height),
                            &mvp,
                            ambient,
                            shading_25d,
                            semantic,
                            mat_id,
                            need_depth_pass,
                            need_cast_shadow_pass,
                            mesh_depth_base(idx, mesh.depth_bias),
                            light_dir,
                            head_rot_rad,
                            eye_gaze,
                            cfg,
                            ss_rim_rgb,
                            vertex_scratch,
                            index_scratch,
                        );
                        gl.disable(glow::STENCIL_TEST);
                    } else if use_eye_stencil && is_hair_bang {
                        // Pass A: 非眼部区域保持完整不透明度
                        gl.enable(glow::STENCIL_TEST);
                        gl.stencil_mask(0x00);
                        gl.stencil_op(glow::KEEP, glow::KEEP, glow::KEEP);
                        gl.stencil_func(glow::NOTEQUAL, 1, 0xFF);
                        self.draw_single_main_mesh(
                            gl,
                            doc,
                            mesh,
                            mesh.opacity,
                            mesh.multiply_color,
                            mesh.screen_color,
                            use_mask,
                            mesh.invert_mask,
                            (viewport.x, viewport.y),
                            (viewport.width, viewport.height),
                            &mvp,
                            ambient,
                            shading_25d,
                            semantic,
                            mat_id,
                            need_depth_pass,
                            need_cast_shadow_pass,
                            mesh_depth_base(idx, mesh.depth_bias),
                            light_dir,
                            head_rot_rad,
                            eye_gaze,
                            cfg,
                            ss_rim_rgb,
                            vertex_scratch,
                            index_scratch,
                        );
                        // Pass B: 眼部区域采用 anime eye-through-hair 柔和透眼透明度
                        gl.stencil_func(glow::EQUAL, 1, 0xFF);
                        self.draw_single_main_mesh(
                            gl,
                            doc,
                            mesh,
                            mesh.opacity * cfg.hair_eye_stencil_alpha.clamp(0.15, 1.0),
                            mesh.multiply_color,
                            mesh.screen_color,
                            use_mask,
                            mesh.invert_mask,
                            (viewport.x, viewport.y),
                            (viewport.width, viewport.height),
                            &mvp,
                            ambient,
                            shading_25d,
                            semantic,
                            mat_id,
                            need_depth_pass,
                            need_cast_shadow_pass,
                            mesh_depth_base(idx, mesh.depth_bias),
                            light_dir,
                            head_rot_rad,
                            eye_gaze,
                            cfg,
                            ss_rim_rgb,
                            vertex_scratch,
                            index_scratch,
                        );
                        gl.disable(glow::STENCIL_TEST);
                    } else {
                        gl.disable(glow::STENCIL_TEST);
                        self.draw_single_main_mesh(
                            gl,
                            doc,
                            mesh,
                            mesh.opacity,
                            mesh.multiply_color,
                            mesh.screen_color,
                            use_mask,
                            mesh.invert_mask,
                            (viewport.x, viewport.y),
                            (viewport.width, viewport.height),
                            &mvp,
                            ambient,
                            shading_25d,
                            semantic,
                            mat_id,
                            need_depth_pass,
                            need_cast_shadow_pass,
                            mesh_depth_base(idx, mesh.depth_bias),
                            light_dir,
                            head_rot_rad,
                            eye_gaze,
                            cfg,
                            ss_rim_rgb,
                            vertex_scratch,
                            index_scratch,
                        );
                    }
                }
            }

            // 定期清理长时间未使用的 VBO/EBO 池槽（防止频繁换模后残留）
            if self.frame_counter % 240 == 0 && self.mesh_buffer_pool.len() > 256 {
                let cutoff = self.frame_counter.saturating_sub(240);
                let stale_ids: Vec<String> = self
                    .mesh_buffer_pool
                    .iter()
                    .filter(|(_, b)| b.last_used_frame < cutoff)
                    .map(|(k, _)| k.clone())
                    .collect();
                for sid in stale_ids {
                    if let Some(old) = self.mesh_buffer_pool.remove(&sid) {
                        gl.delete_buffer(old.vbo);
                        gl.delete_buffer(old.ebo);
                    }
                }
            }

            // ================================================================
            // Pass 3：调试叠加层（线框 / Deformer 格网 / 物理摆锤）
            // ================================================================
            if debug.show_wireframe || debug.show_deformers || debug.show_physics {
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
                gl.viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                if orig_scissor {
                    gl.enable(glow::SCISSOR_TEST);
                    gl.scissor(
                        orig_scissor_box[0],
                        orig_scissor_box[1],
                        orig_scissor_box[2],
                        orig_scissor_box[3],
                    );
                }
                gl.blend_func_separate(
                    glow::SRC_ALPHA,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
                gl.use_program(Some(self.debug_program));
                gl.uniform_matrix_4_f32_slice(self.debug_uniforms.mvp.as_ref(), false, &mvp);
                gl.bind_vertex_array(Some(self.debug_vao));

                let mut line_pts: Vec<f32> = Vec::new();
                if debug.show_wireframe {
                    line_pts.clear();
                    for mesh in &evaluated.meshes {
                        if !mesh.visible {
                            continue;
                        }
                        let vlen = mesh.positions.len();
                        for tri in mesh.indices.chunks_exact(3) {
                            let i0 = tri[0] as usize;
                            let i1 = tri[1] as usize;
                            let i2 = tri[2] as usize;
                            if i0 >= vlen || i1 >= vlen || i2 >= vlen {
                                continue;
                            }
                            let p0 = mesh.positions[i0];
                            let p1 = mesh.positions[i1];
                            let p2 = mesh.positions[i2];
                            line_pts.extend_from_slice(&[
                                p0[0], p0[1], p1[0], p1[1], p1[0], p1[1], p2[0], p2[1], p2[0],
                                p2[1], p0[0], p0[1],
                            ]);
                        }
                    }
                    self.draw_debug_primitives_pooled(
                        gl,
                        &line_pts,
                        glow::LINES,
                        [0.25, 0.88, 0.95, 0.52],
                    );
                }

                if debug.show_deformers {
                    line_pts.clear();
                    for def in evaluated.deformers.values() {
                        if let EvaluatedDeformer::Warp { cols, rows, points } = def {
                            if *cols < 2
                                || *rows < 2
                                || cols
                                    .checked_mul(*rows)
                                    .is_none_or(|needed| points.len() < needed)
                            {
                                continue;
                            }
                            for r in 0..*rows {
                                for c in 0..*cols {
                                    let p = points[r * *cols + c];
                                    if c + 1 < *cols {
                                        let pr = points[r * *cols + c + 1];
                                        line_pts.extend_from_slice(&[p[0], p[1], pr[0], pr[1]]);
                                    }
                                    if r + 1 < *rows {
                                        let pd = points[(r + 1) * *cols + c];
                                        line_pts.extend_from_slice(&[p[0], p[1], pd[0], pd[1]]);
                                    }
                                }
                            }
                        }
                    }
                    self.draw_debug_primitives_pooled(
                        gl,
                        &line_pts,
                        glow::LINES,
                        [0.98, 0.78, 0.25, 0.70],
                    );
                }

                if debug.show_physics {
                    line_pts.clear();
                    let mut joint_pts: Vec<f32> = Vec::new();
                    for chain in &evaluated.physics_chains {
                        for seg in chain.points.windows(2) {
                            line_pts.extend_from_slice(&[
                                seg[0][0], seg[0][1], seg[1][0], seg[1][1],
                            ]);
                        }
                        for p in &chain.points {
                            joint_pts.extend_from_slice(&[p[0], p[1]]);
                        }
                    }
                    self.draw_debug_primitives_pooled(
                        gl,
                        &line_pts,
                        glow::LINES,
                        [0.96, 0.35, 0.78, 0.90],
                    );
                    gl.enable(glow::PROGRAM_POINT_SIZE);
                    self.draw_debug_primitives_pooled(
                        gl,
                        &joint_pts,
                        glow::POINTS,
                        [1.0, 0.95, 0.40, 1.0],
                    );
                }
            }
        }

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn render_mask_pass(
        &mut self,
        gl: &glow::Context,
        evaluated: &EvaluatedFrame,
        mask_ids: &[String],
        viewport: GlViewport,
        mvp: &[f32; 16],
        cached_mask_key: &mut Option<Vec<String>>,
        vertex_scratch: &mut Vec<f32>,
        index_scratch: &mut Vec<u32>,
    ) {
        let mut key = mask_ids.to_vec();
        key.sort();
        if cached_mask_key.as_ref() == Some(&key) {
            return;
        }
        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.mask_fbo));
            gl.disable(glow::SCISSOR_TEST);
            gl.viewport(0, 0, viewport.width, viewport.height);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.use_program(Some(self.mask_program));
            gl.uniform_matrix_4_f32_slice(self.mask_uniforms.mvp.as_ref(), false, mvp);
            gl.uniform_1_i32(self.mask_uniforms.tex.as_ref(), 0);
            gl.bind_vertex_array(Some(self.mesh_vao));

            for mask_id in mask_ids {
                if let Some(&mi) = evaluated.mesh_index_by_id.get(mask_id) {
                    let mm = &evaluated.meshes[mi];
                    if !mm.visible || mm.opacity <= 1e-4 || mm.indices.len() < 3 {
                        continue;
                    }
                    if let Some(mtex_handle) = self.textures.get(&mm.texture_id).map(|t| t.handle) {
                        gl.active_texture(glow::TEXTURE0);
                        gl.bind_texture(glow::TEXTURE_2D, Some(mtex_handle));
                        gl.uniform_1_f32(self.mask_uniforms.opacity.as_ref(), mm.opacity);
                        self.upload_and_draw_pooled_mesh(gl, mm, vertex_scratch, index_scratch);
                    }
                }
            }
        }
        *cached_mask_key = Some(key);
    }

    /// 渲染轻量级半分辨率 `RG8` 动态投影 Pass：
    /// - R 通道：偏移后的 `HairFront*` 网格轮廓，投射到脸部与脖颈；
    /// - G 通道：略微下移的 `Face` 网格轮廓，仅投射到脖颈（形成动态下巴投影，绝不污染脸部自身）。
    #[allow(clippy::too_many_arguments)]
    unsafe fn render_cast_shadow_pass(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        evaluated: &EvaluatedFrame,
        art_indices: &HashMap<String, usize>,
        mvp: &[f32; 16],
        light_dir: [f32; 3],
        base_offset_px: [f32; 2],
        vertex_scratch: &mut Vec<f32>,
        index_scratch: &mut Vec<u32>,
    ) {
        let (cw, ch) = self.cast_shadow_size;
        if cw <= 0 || ch <= 0 {
            return;
        }
        let [cs_dx, cs_dy] = compute_cast_shadow_offset_canvas(light_dir, base_offset_px);
        let hair_mvp = build_offset_mvp(mvp, cs_dx, cs_dy);
        let chin_mvp = build_offset_mvp(mvp, cs_dx * 0.35, cs_dy.abs() * 0.85 + 6.0);

        unsafe {
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(self.cast_shadow_fbo));
            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::STENCIL_TEST);
            gl.viewport(0, 0, cw, ch);
            gl.color_mask(true, true, true, true);
            gl.clear_color(0.0, 0.0, 0.0, 0.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.enable(glow::BLEND);
            gl.blend_equation_separate(glow::FUNC_ADD, glow::FUNC_ADD);
            gl.blend_func_separate(
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.use_program(Some(self.mask_program));
            gl.uniform_1_i32(self.mask_uniforms.tex.as_ref(), 0);
            gl.bind_vertex_array(Some(self.mesh_vao));

            // R 通道：HairFront* 投脸阴影
            gl.color_mask(true, false, false, false);
            gl.uniform_matrix_4_f32_slice(self.mask_uniforms.mvp.as_ref(), false, &hair_mvp);
            for mesh in &evaluated.meshes {
                if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                    continue;
                }
                let semantic = mesh_by_cached_index(doc, art_indices, &mesh.mesh_id)
                    .map(|art| art.semantic)
                    .unwrap_or(SemanticPart::Unknown);
                if !semantic.is_hair_front() {
                    continue;
                }
                if let Some(tex_handle) = self.textures.get(&mesh.texture_id).map(|t| t.handle) {
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(tex_handle));
                    gl.uniform_1_f32(self.mask_uniforms.opacity.as_ref(), mesh.opacity);
                    self.upload_and_draw_pooled_mesh(gl, mesh, vertex_scratch, index_scratch);
                }
            }

            // G 通道：Face 下移轮廓 -> 下巴投脖阴影
            gl.color_mask(false, true, false, false);
            gl.uniform_matrix_4_f32_slice(self.mask_uniforms.mvp.as_ref(), false, &chin_mvp);
            for mesh in &evaluated.meshes {
                if !mesh.visible || mesh.opacity <= 1e-4 || mesh.indices.len() < 3 {
                    continue;
                }
                let semantic = mesh_by_cached_index(doc, art_indices, &mesh.mesh_id)
                    .map(|art| art.semantic)
                    .unwrap_or(SemanticPart::Unknown);
                if semantic != SemanticPart::Face {
                    continue;
                }
                if let Some(tex_handle) = self.textures.get(&mesh.texture_id).map(|t| t.handle) {
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(tex_handle));
                    gl.uniform_1_f32(self.mask_uniforms.opacity.as_ref(), mesh.opacity);
                    self.upload_and_draw_pooled_mesh(gl, mesh, vertex_scratch, index_scratch);
                }
            }

            gl.color_mask(true, true, true, true);
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_single_main_mesh(
        &mut self,
        gl: &glow::Context,
        doc: &SoulRigDocument,
        mesh: &EvaluatedMesh,
        opacity: f32,
        multiply_color: [f32; 4],
        screen_color: [f32; 4],
        use_mask: bool,
        invert_mask: bool,
        viewport_origin: (i32, i32),
        viewport_size: (i32, i32),
        mvp: &[f32; 16],
        ambient: AmbientLightConfig,
        shading_25d: bool,
        semantic: SemanticPart,
        material_id: MaterialId,
        has_depth_pass: bool,
        has_cast_shadow_pass: bool,
        depth_base: f32,
        light_dir: [f32; 3],
        head_rot_rad: [f32; 3],
        eye_gaze: [f32; 2],
        cfg: Material25DConfig,
        ss_rim_rgb: [f32; 3],
        vertex_scratch: &mut Vec<f32>,
        index_scratch: &mut Vec<u32>,
    ) {
        let Some(tex_handle) = self.textures.get(&mesh.texture_id).map(|t| t.handle) else {
            return;
        };
        let (map_normal, map_aux) = self
            .material_maps
            .get(&mesh.mesh_id)
            .map(|m| {
                (
                    m.normal.as_ref().map(|t| t.handle),
                    m.aux.as_ref().map(|t| t.handle),
                )
            })
            .unwrap_or((None, None));
        let normal_handle = map_normal.or_else(|| {
            mesh.normal_texture_id
                .as_deref()
                .and_then(|tid| self.textures.get(tid).map(|t| t.handle))
        });
        let aux_handle = map_aux.or_else(|| {
            mesh.aux_texture_id
                .as_deref()
                .and_then(|tid| self.textures.get(tid).map(|t| t.handle))
        });

        unsafe {
            apply_blend_mode(gl, mesh.blend_mode);
            gl.use_program(Some(self.main_program));
            gl.uniform_matrix_4_f32_slice(self.main_uniforms.mvp.as_ref(), false, mvp);

            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(tex_handle));
            gl.uniform_1_i32(self.main_uniforms.tex.as_ref(), 0);

            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.mask_tex));
            gl.uniform_1_i32(self.main_uniforms.mask_tex.as_ref(), 1);

            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(
                glow::TEXTURE_2D,
                Some(normal_handle.unwrap_or(self.fallback_normal_tex)),
            );
            gl.uniform_1_i32(self.main_uniforms.normal_tex.as_ref(), 2);

            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(
                glow::TEXTURE_2D,
                Some(aux_handle.unwrap_or(self.fallback_aux_tex)),
            );
            gl.uniform_1_i32(self.main_uniforms.aux_tex.as_ref(), 3);

            gl.active_texture(glow::TEXTURE4);
            gl.bind_texture(
                glow::TEXTURE_2D,
                Some(if has_depth_pass {
                    self.depth_tex
                } else {
                    self.fallback_aux_tex
                }),
            );
            gl.uniform_1_i32(self.main_uniforms.depth_tex.as_ref(), 4);

            gl.active_texture(glow::TEXTURE5);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.face_sdf_tex));
            gl.uniform_1_i32(self.main_uniforms.face_sdf_tex.as_ref(), 5);

            gl.active_texture(glow::TEXTURE6);
            gl.bind_texture(
                glow::TEXTURE_2D,
                Some(if has_cast_shadow_pass {
                    self.cast_shadow_tex
                } else {
                    self.fallback_cast_shadow_tex
                }),
            );
            gl.uniform_1_i32(self.main_uniforms.cast_shadow_tex.as_ref(), 6);

            gl.uniform_1_f32(self.main_uniforms.opacity.as_ref(), opacity);
            gl.uniform_4_f32_slice(self.main_uniforms.multiply_color.as_ref(), &multiply_color);
            gl.uniform_4_f32_slice(self.main_uniforms.screen_color.as_ref(), &screen_color);
            gl.uniform_1_i32(self.main_uniforms.use_mask.as_ref(), i32::from(use_mask));
            gl.uniform_1_i32(
                self.main_uniforms.invert_mask.as_ref(),
                i32::from(invert_mask),
            );
            gl.uniform_2_i32(
                self.main_uniforms.viewport_origin.as_ref(),
                viewport_origin.0,
                viewport_origin.1,
            );
            gl.uniform_3_f32_slice(
                self.main_uniforms.ambient_multiply.as_ref(),
                &ambient.multiply,
            );
            gl.uniform_3_f32_slice(self.main_uniforms.ambient_screen.as_ref(), &ambient.screen);
            gl.uniform_2_f32(
                self.main_uniforms.bottom_fade.as_ref(),
                ambient.bottom_fade_start,
                ambient.bottom_fade_end,
            );
            gl.uniform_4_f32_slice(self.main_uniforms.rim_color.as_ref(), &ambient.rim_color);
            gl.uniform_2_f32(
                self.main_uniforms.canvas_size.as_ref(),
                doc.canvas.width.max(1) as f32,
                doc.canvas.height.max(1) as f32,
            );

            // 2.5D NPR uniforms（Add/Multiply 纯叠加光效层跳过自身 Toon 阴影染色防止失真）
            let mesh_enable_25d = shading_25d
                && !matches!(mesh.blend_mode, BlendMode::Add | BlendMode::Multiply);
            gl.uniform_1_i32(
                self.main_uniforms.enable_25d.as_ref(),
                i32::from(mesh_enable_25d),
            );
            if mesh_enable_25d {
                gl.uniform_1_i32(
                    self.main_uniforms.material_id.as_ref(),
                    material_id.as_i32(),
                );
                gl.uniform_1_i32(
                    self.main_uniforms.has_normal_map.as_ref(),
                    i32::from(normal_handle.is_some()),
                );
                gl.uniform_1_i32(
                    self.main_uniforms.has_aux_map.as_ref(),
                    i32::from(aux_handle.is_some()),
                );
                gl.uniform_1_i32(
                    self.main_uniforms.has_depth_pass.as_ref(),
                    i32::from(has_depth_pass),
                );
                gl.uniform_1_f32(self.main_uniforms.mesh_depth_base.as_ref(), depth_base);
                gl.uniform_3_f32_slice(self.main_uniforms.light_dir.as_ref(), &light_dir);
                gl.uniform_3_f32_slice(self.main_uniforms.head_rot_rad.as_ref(), &head_rot_rad);
                gl.uniform_2_f32_slice(self.main_uniforms.eye_gaze.as_ref(), &eye_gaze);
                gl.uniform_2_f32(
                    self.main_uniforms.toon_params.as_ref(),
                    cfg.toon_strength.clamp(0.0, 1.0),
                    cfg.toon_softness.clamp(0.03, 0.5),
                );
                gl.uniform_3_f32_slice(self.main_uniforms.shadow_tint.as_ref(), &cfg.shadow_tint);
                gl.uniform_3_f32_slice(self.main_uniforms.ss_rim_color.as_ref(), &ss_rim_rgb);
                gl.uniform_2_f32(
                    self.main_uniforms.ss_rim_params.as_ref(),
                    cfg.rim_strength.clamp(0.0, 1.5),
                    cfg.rim_radius_px.clamp(0.5, 6.0),
                );
                gl.uniform_2_f32(
                    self.main_uniforms.hair_params.as_ref(),
                    cfg.hair_angel_ring_strength.clamp(0.0, 1.5),
                    cfg.hair_angel_ring_offset.clamp(-0.4, 0.4),
                );
                gl.uniform_2_f32(
                    self.main_uniforms.iris_params.as_ref(),
                    cfg.iris_parallax_strength.clamp(0.0, 1.5),
                    cfg.iris_cornea_gloss.clamp(0.0, 1.5),
                );
                gl.uniform_1_f32(self.main_uniforms.head_yaw_rad.as_ref(), head_rot_rad[0]);
                gl.uniform_1_i32(
                    self.main_uniforms.is_face_mesh.as_ref(),
                    i32::from(semantic == SemanticPart::Face),
                );
                let receive_cs = if !has_cast_shadow_pass {
                    0
                } else if semantic == SemanticPart::Neck {
                    2
                } else if matches!(
                    semantic,
                    SemanticPart::Face | SemanticPart::Blush | SemanticPart::Nose
                ) {
                    1
                } else {
                    0
                };
                gl.uniform_1_i32(self.main_uniforms.receive_cast_shadow.as_ref(), receive_cs);
                gl.uniform_2_f32(
                    self.main_uniforms.face_sdf_params.as_ref(),
                    cfg.face_sdf_strength.clamp(0.0, 1.0),
                    cfg.face_sdf_softness.clamp(0.015, 0.35),
                );
                gl.uniform_1_f32(
                    self.main_uniforms.cast_shadow_strength.as_ref(),
                    cfg.cast_shadow_strength.clamp(0.0, 1.0),
                );
                gl.uniform_2_f32(
                    self.main_uniforms.viewport_size.as_ref(),
                    viewport_size.0.max(1) as f32,
                    viewport_size.1.max(1) as f32,
                );
            }

            gl.bind_vertex_array(Some(self.mesh_vao));
            self.upload_and_draw_pooled_mesh(gl, mesh, vertex_scratch, index_scratch);
        }
    }

    /// VBO/EBO 池复用上传与绘制：按 `mesh_id` 持久复用缓冲，`buffer_sub_data` 零重分配，
    /// 且拓扑索引 CRC 未变时完全跳过 EBO 上传。
    unsafe fn upload_and_draw_pooled_mesh(
        &mut self,
        gl: &glow::Context,
        mesh: &EvaluatedMesh,
        scratch: &mut Vec<f32>,
        index_scratch: &mut Vec<u32>,
    ) {
        let vlen = mesh.positions.len().min(mesh.uvs.len());
        if vlen == 0 {
            return;
        }
        sanitize_mesh_triangle_indices(&mesh.indices, vlen, index_scratch);
        if index_scratch.is_empty() {
            return;
        }
        scratch.clear();
        scratch.reserve(vlen * 4);
        for i in 0..vlen {
            let p = mesh.positions[i];
            let uv = mesh.uvs[i];
            scratch.push(p[0]);
            scratch.push(p[1]);
            scratch.push(uv[0]);
            scratch.push(uv[1]);
        }
        let v_bytes = f32_slice_as_bytes(scratch);
        let i_bytes = u32_slice_as_bytes(index_scratch);

        let idx_count = index_scratch.len();
        let idx_crc = self
            .topology_digests_by_mesh_id
            .get(&mesh.mesh_id)
            .filter(|digest| {
                digest.vertex_count == vlen && digest.index_count == idx_count
            })
            .map(|digest| digest.crc32)
            .unwrap_or_else(|| {
                let mut hasher = Crc32::new();
                hasher.update(i_bytes);
                hasher.finalize()
            });
        let frame_now = self.frame_counter;

        unsafe {
            // 若该 mesh_id 尚未建槽则分配持久缓冲（失败时优雅回退到公共后备槽）
            if !self.mesh_buffer_pool.contains_key(&mesh.mesh_id) {
                if let (Ok(vbo), Ok(ebo)) = (gl.create_buffer(), gl.create_buffer()) {
                    self.mesh_buffer_pool.insert(
                        mesh.mesh_id.clone(),
                        PooledMeshBuffer {
                            vbo,
                            ebo,
                            vbo_cap_bytes: 0,
                            ebo_cap_bytes: 0,
                            last_index_count: 0,
                            last_index_crc: 0,
                            last_used_frame: frame_now,
                        },
                    );
                }
            }

            if let Some(slot) = self.mesh_buffer_pool.get_mut(&mesh.mesh_id) {
                slot.last_used_frame = frame_now;
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(slot.vbo));
                upload_buffer_pooled(
                    gl,
                    glow::ARRAY_BUFFER,
                    v_bytes,
                    &mut slot.vbo_cap_bytes,
                    glow::DYNAMIC_DRAW,
                );
                bind_mesh_vertex_layout(gl);

                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(slot.ebo));
                if slot.last_index_count != idx_count || slot.last_index_crc != idx_crc {
                    upload_buffer_pooled(
                        gl,
                        glow::ELEMENT_ARRAY_BUFFER,
                        i_bytes,
                        &mut slot.ebo_cap_bytes,
                        glow::STATIC_DRAW,
                    );
                    slot.last_index_count = idx_count;
                    slot.last_index_crc = idx_crc;
                }
            } else {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.mesh_vbo));
                upload_buffer_pooled(
                    gl,
                    glow::ARRAY_BUFFER,
                    v_bytes,
                    &mut self.mesh_vbo_cap,
                    glow::STREAM_DRAW,
                );
                bind_mesh_vertex_layout(gl);
                gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(self.mesh_ebo));
                upload_buffer_pooled(
                    gl,
                    glow::ELEMENT_ARRAY_BUFFER,
                    i_bytes,
                    &mut self.mesh_ebo_cap,
                    glow::STREAM_DRAW,
                );
            }

            gl.draw_elements(glow::TRIANGLES, idx_count as i32, glow::UNSIGNED_INT, 0);
        }
    }

    unsafe fn draw_debug_primitives_pooled(
        &mut self,
        gl: &glow::Context,
        coords: &[f32],
        mode: u32,
        color: [f32; 4],
    ) {
        if coords.is_empty() {
            return;
        }
        unsafe {
            gl.uniform_4_f32_slice(self.debug_uniforms.color.as_ref(), &color);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.debug_vbo));
            upload_buffer_pooled(
                gl,
                glow::ARRAY_BUFFER,
                f32_slice_as_bytes(coords),
                &mut self.debug_vbo_cap,
                glow::STREAM_DRAW,
            );
            gl.draw_arrays(mode, 0, (coords.len() / 2) as i32);
        }
    }

    pub fn destroy(self, gl: &glow::Context) {
        unsafe {
            for (_, tex) in self.textures {
                gl.delete_texture(tex.handle);
            }
            for (_, mats) in self.material_maps {
                if let Some(n) = mats.normal {
                    gl.delete_texture(n.handle);
                }
                if let Some(a) = mats.aux {
                    gl.delete_texture(a.handle);
                }
            }
            for (_, slot) in self.mesh_buffer_pool {
                gl.delete_buffer(slot.vbo);
                gl.delete_buffer(slot.ebo);
            }
            gl.delete_framebuffer(self.mask_fbo);
            gl.delete_texture(self.mask_tex);
            gl.delete_framebuffer(self.depth_fbo);
            gl.delete_texture(self.depth_tex);
            gl.delete_framebuffer(self.iso_fbo);
            gl.delete_texture(self.iso_tex);
            gl.delete_texture(self.face_sdf_tex);
            gl.delete_framebuffer(self.cast_shadow_fbo);
            gl.delete_texture(self.cast_shadow_tex);
            gl.delete_texture(self.fallback_normal_tex);
            gl.delete_texture(self.fallback_aux_tex);
            gl.delete_texture(self.fallback_cast_shadow_tex);
            gl.delete_vertex_array(self.mesh_vao);
            gl.delete_buffer(self.mesh_vbo);
            gl.delete_buffer(self.mesh_ebo);
            gl.delete_vertex_array(self.quad_vao);
            gl.delete_buffer(self.quad_vbo);
            gl.delete_vertex_array(self.debug_vao);
            gl.delete_buffer(self.debug_vbo);
            gl.delete_program(self.main_program);
            gl.delete_program(self.mask_program);
            gl.delete_program(self.depth_program);
            gl.delete_program(self.composite_program);
            gl.delete_program(self.debug_program);
        }
    }
}

// ============================================================================
// 离屏隔离组子网格参数还原（兼容 eval.rs 预乘与未预乘两种路径，绝不双倍叠乘）
// ============================================================================

struct IsolatedChildOverride {
    opacity: f32,
    multiply_color: [f32; 4],
    screen_color: [f32; 4],
    mask_meshes: Vec<String>,
    invert_mask: bool,
}

fn resolve_isolated_child_override(
    mesh: &EvaluatedMesh,
    art: Option<&ArtMesh>,
    rg: &RenderGroup,
) -> IsolatedChildOverride {
    // 1. 不透明度：若 eval.rs 已把 rg.opacity 乘进 mesh.opacity，则除回避免组合成时双倍衰减
    let opacity = if rg.opacity > 1e-4 && (rg.opacity - 1.0).abs() > 1e-4 {
        let already_premultiplied = art.is_none_or(|a| {
            a.opacity_grid.is_some()
                || (mesh.opacity - a.opacity * rg.opacity).abs()
                    <= (mesh.opacity - a.opacity).abs() + 1e-4
        });
        if already_premultiplied {
            (mesh.opacity / rg.opacity).clamp(0.0, 1.0)
        } else {
            mesh.opacity.clamp(0.0, 1.0)
        }
    } else {
        mesh.opacity.clamp(0.0, 1.0)
    };

    // 2. Multiply / Screen 调色：优先使用 ArtMesh 自身原始调色，组级调色留待整组合成时一次性应用
    let multiply_color = art.map(|a| a.multiply_color).unwrap_or(mesh.multiply_color);
    let screen_color = art.map(|a| a.screen_color).unwrap_or(mesh.screen_color);

    // 3. 遮罩：若组自身带遮罩而子网格没有独立遮罩，留到组合成阶段统一裁切
    let (mask_meshes, invert_mask) = if let Some(a) = art {
        (a.mask_meshes.clone(), a.invert_mask)
    } else if !rg.mask_meshes.is_empty() && mesh.mask_meshes == rg.mask_meshes {
        (Vec::new(), false)
    } else {
        (mesh.mask_meshes.clone(), mesh.invert_mask)
    };

    IsolatedChildOverride {
        opacity,
        multiply_color,
        screen_color,
        mask_meshes,
        invert_mask,
    }
}

// ============================================================================
// 底层 GL 辅助函数
// ============================================================================

#[inline]
unsafe fn bind_mesh_vertex_layout(gl: &glow::Context) {
    let stride = 4 * std::mem::size_of::<f32>() as i32;
    unsafe {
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
    }
}

#[inline]
unsafe fn apply_blend_mode(gl: &glow::Context, mode: BlendMode) {
    unsafe {
        match mode {
            BlendMode::Normal => {
                gl.blend_func_separate(
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
            }
            BlendMode::Add => {
                gl.blend_func_separate(
                    glow::ONE,
                    glow::ONE,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
            }
            BlendMode::Multiply => {
                // 透明底修正版 Premultiplied Multiply：
                // RGB = src_pm * dst_pm + dst_pm * (1 - src_a)，Alpha 保持目标 Alpha，杜绝透明底黑斑
                gl.blend_func_separate(
                    glow::DST_COLOR,
                    glow::ONE_MINUS_SRC_ALPHA,
                    glow::ZERO,
                    glow::ONE,
                );
            }
            BlendMode::Screen => {
                // 精确 Premultiplied Screen：RGB = src_pm + dst_pm * (1 - src_pm) = src + dst - src*dst
                gl.blend_func_separate(
                    glow::ONE,
                    glow::ONE_MINUS_SRC_COLOR,
                    glow::ONE,
                    glow::ONE_MINUS_SRC_ALPHA,
                );
            }
        }
    }
}

/// 池化缓冲上传：容量足够时仅 `buffer_sub_data` 原地写入，容量不足时按倍增策略扩容一次。
unsafe fn upload_buffer_pooled(
    gl: &glow::Context,
    target: u32,
    bytes: &[u8],
    cap_bytes: &mut usize,
    usage: u32,
) {
    if bytes.is_empty() {
        return;
    }
    unsafe {
        if bytes.len() <= *cap_bytes {
            gl.buffer_sub_data_u8_slice(target, 0, bytes);
        } else {
            let new_cap = bytes
                .len()
                .max((*cap_bytes).saturating_mul(2))
                .next_power_of_two()
                .max(256);
            gl.buffer_data_size(target, new_cap as i32, usage);
            gl.buffer_sub_data_u8_slice(target, 0, bytes);
            *cap_bytes = new_cap;
        }
    }
}

unsafe fn create_1x1_rgba_texture(gl: &glow::Context, rgba: [u8; 4]) -> Result<glow::Texture> {
    unsafe {
        let tex = gl
            .create_texture()
            .map_err(|e| RigError::Render(format!("create 1x1 fallback texture failed: {e}")))?;
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            1,
            1,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&rgba)),
        );
        Ok(tex)
    }
}

/// 按纹理用途执行上传前 RGBA8 像素预处理：
/// - `is_normal` / `is_aux`：**严禁 Premultiply Alpha**，改用 4px 边缘值扩张并置 `alpha = 255`；
/// - 普通 Color 纹理：先做 4px Color Dilation（Alpha Bleed）再执行 Premultiplied Alpha。
pub fn prepare_texture_rgba8_for_gl(
    raw: &mut [u8],
    width: usize,
    height: usize,
    is_normal: bool,
    is_aux: bool,
) {
    if is_normal || is_aux {
        let default_rgba = if is_normal {
            [128, 128, 255, 255]
        } else {
            [0, 255, 128, 255]
        };
        dilate_normal_or_aux_rgba8(raw, width, height, 4, default_rgba);
    } else {
        dilate_color_rgba8(raw, width, height, 4);
        premultiply_rgba8_in_place(raw);
    }
}

/// 生成并上传 256×256 单通道 `R8` 程序化二次元 Face SDF Shadow Map（零外部文件依赖）。
unsafe fn create_face_sdf_r8_texture(gl: &glow::Context) -> Result<glow::Texture> {
    let sdf_data = generate_anime_face_sdf_map();
    unsafe {
        let tex = gl
            .create_texture()
            .map_err(|e| RigError::Render(format!("create face SDF texture failed: {e}")))?;
        gl.active_texture(glow::TEXTURE5);
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::R8 as i32,
            FACE_SDF_SIZE as i32,
            FACE_SDF_SIZE as i32,
            0,
            glow::RED,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&sdf_data)),
        );
        Ok(tex)
    }
}

/// 构造在画布空间平移 `(dx, dy)` 像素的正交投影矩阵（专供动态 Cast Shadow 偏移渲染，零顶点修改）。
#[inline]
pub fn build_offset_mvp(base_mvp: &[f32; 16], dx_canvas: f32, dy_canvas: f32) -> [f32; 16] {
    let mut m = *base_mvp;
    m[12] += base_mvp[0] * dx_canvas;
    m[13] += base_mvp[5] * dy_canvas;
    m
}

/// 安全探测当前绘制目标 Framebuffer 是否具备 Stencil Buffer（兼容 OpenGL 3.3 Core Profile）。
unsafe fn detect_draw_fbo_has_stencil(
    gl: &glow::Context,
    target_fbo: Option<glow::Framebuffer>,
) -> bool {
    unsafe {
        gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, target_fbo);
        let has = if target_fbo.is_none() {
            let bits = gl.get_framebuffer_attachment_parameter_i32(
                glow::DRAW_FRAMEBUFFER,
                glow::STENCIL,
                glow::FRAMEBUFFER_ATTACHMENT_STENCIL_SIZE,
            );
            bits > 0
        } else {
            let obj_type = gl.get_framebuffer_attachment_parameter_i32(
                glow::DRAW_FRAMEBUFFER,
                glow::STENCIL_ATTACHMENT,
                glow::FRAMEBUFFER_ATTACHMENT_OBJECT_TYPE,
            ) as u32;
            obj_type != glow::NONE
        };
        // 清空极端驱动下查询默认缓冲可能留下的无害 GL error
        while gl.get_error() != glow::NO_ERROR {}
        has
    }
}

fn upload_or_update_raw_rgba_tex(
    gl: &glow::Context,
    unit: u32,
    width: u32,
    height: u32,
    rgba: &[u8],
    default_rgba: [u8; 4],
    slot: &mut Option<CachedGlTexture>,
) -> Result<()> {
    let mut hasher = Crc32::new();
    hasher.update(rgba);
    let crc = hasher.finalize();
    let byte_len = rgba.len();
    if slot
        .as_ref()
        .is_some_and(|c| c.byte_len == byte_len && c.crc32 == crc)
    {
        return Ok(());
    }
    let has_zero_alpha = rgba.chunks_exact(4).any(|c| c[3] == 0);
    let dilated_buf = if has_zero_alpha {
        let mut copy = rgba.to_vec();
        dilate_normal_or_aux_rgba8(&mut copy, width as usize, height as usize, 4, default_rgba);
        Some(copy)
    } else {
        None
    };
    let upload_slice = dilated_buf.as_deref().unwrap_or(rgba);
    unsafe {
        let handle = if let Some(existing) = slot.as_ref() {
            existing.handle
        } else {
            gl.create_texture()
                .map_err(|e| RigError::Render(format!("create material map texture failed: {e}")))?
        };
        gl.active_texture(unit);
        gl.bind_texture(glow::TEXTURE_2D, Some(handle));
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR_MIPMAP_LINEAR as i32,
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_S,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_WRAP_T,
            glow::CLAMP_TO_EDGE as i32,
        );
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            width as i32,
            height as i32,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(upload_slice)),
        );
        gl.generate_mipmap(glow::TEXTURE_2D);
        let vram_bytes = estimate_rgba8_mipmapped_vram_bytes(width, height);
        *slot = Some(CachedGlTexture {
            handle,
            byte_len,
            crc32: crc,
            vram_bytes,
            is_linear_data: true,
        });
    }
    Ok(())
}

/// 构造列主序正交投影矩阵：画布像素坐标（左上原点、Y 向下）→ OpenGL NDC（`[-1..1]`）。
pub fn build_canvas_mvp(
    canvas_w: f32,
    canvas_h: f32,
    viewport_w: f32,
    viewport_h: f32,
    pan_px: Point2,
    zoom: f32,
) -> [f32; 16] {
    let cw = canvas_w.max(1.0);
    let ch = canvas_h.max(1.0);
    let vw = viewport_w.max(1.0);
    let vh = viewport_h.max(1.0);
    let base_scale = (vw / cw).min(vh / ch) * zoom.clamp(0.1, 16.0);

    // 映射画布中心 `(cw/2, ch/2)` 到视口中心 `(0, 0)` + pan 偏移
    let sx = (2.0 * base_scale) / vw;
    let sy = -(2.0 * base_scale) / vh; // Y 向下翻转为 OpenGL 向上
    let tx = -cw * 0.5 * sx + (2.0 * pan_px[0]) / vw;
    let ty = -ch * 0.5 * sy - (2.0 * pan_px[1]) / vh;

    // Column-major 4x4 matrix
    [
        sx, 0.0, 0.0, 0.0,
        0.0, sy, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        tx, ty, 0.0, 1.0,
    ]
}

unsafe fn compile_program(
    gl: &glow::Context,
    vert_src: &str,
    frag_src: &str,
) -> Result<glow::Program> {
    unsafe {
        let vs = compile_shader(gl, glow::VERTEX_SHADER, vert_src)?;
        let fs = match compile_shader(gl, glow::FRAGMENT_SHADER, frag_src) {
            Ok(s) => s,
            Err(e) => {
                gl.delete_shader(vs);
                return Err(e);
            }
        };
        let prog = gl
            .create_program()
            .map_err(|e| RigError::Render(format!("create GL program failed: {e}")))?;
        gl.attach_shader(prog, vs);
        gl.attach_shader(prog, fs);
        gl.link_program(prog);
        let ok = gl.get_program_link_status(prog);
        let log = gl.get_program_info_log(prog);
        gl.detach_shader(prog, vs);
        gl.detach_shader(prog, fs);
        gl.delete_shader(vs);
        gl.delete_shader(fs);
        if !ok {
            gl.delete_program(prog);
            return Err(RigError::Render(format!("GL program link failed: {log}")));
        }
        Ok(prog)
    }
}

unsafe fn compile_shader(gl: &glow::Context, kind: u32, src: &str) -> Result<glow::Shader> {
    unsafe {
        let shader = gl
            .create_shader(kind)
            .map_err(|e| RigError::Render(format!("create GL shader failed: {e}")))?;
        gl.shader_source(shader, src);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(RigError::Render(format!("GL shader compile failed: {log}")));
        }
        Ok(shader)
    }
}

/// 过滤非法/越界三角形索引，确保传入 `gl.draw_elements` 的全部顶点下标均严格 `< vertex_count`。
pub fn sanitize_mesh_triangle_indices(indices: &[u32], vertex_count: usize, out: &mut Vec<u32>) {
    out.clear();
    out.reserve(indices.len());
    for tri in indices.chunks_exact(3) {
        if (tri[0] as usize) < vertex_count
            && (tri[1] as usize) < vertex_count
            && (tri[2] as usize) < vertex_count
        {
            out.extend_from_slice(tri);
        }
    }
}

#[inline]
fn f32_slice_as_bytes(slice: &[f32]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            std::mem::size_of_val(slice),
        )
    }
}

#[inline]
fn u32_slice_as_bytes(slice: &[u32]) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            slice.as_ptr() as *const u8,
            std::mem::size_of_val(slice),
        )
    }
}

/// 精确计算单张 RGBA8 纹理及其完整 Mipmap 金字塔占用的显存字节数。
pub fn estimate_rgba8_mipmapped_vram_bytes(width: u32, height: u32) -> u64 {
    if width == 0 || height == 0 {
        return 0;
    }
    let mut mw = width as u64;
    let mut mh = height as u64;
    let mut total: u64 = 0;
    loop {
        total = total.saturating_add(mw.saturating_mul(mh).saturating_mul(4));
        if mw == 1 && mh == 1 {
            break;
        }
        mw = (mw / 2).max(1);
        mh = (mh / 2).max(1);
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topology_test_mesh(indices: Vec<u32>) -> ArtMesh {
        serde_json::from_value(serde_json::json!({
            "id": "mesh-test",
            "name": "mesh-test",
            "textureId": "texture-test",
            "positions": [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            "uvs": [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
            "indices": indices,
            "drawOrder": 0
        }))
        .expect("test ArtMesh JSON should deserialize")
    }

    #[test]
    fn document_generation_and_mesh_topology_digests_invalidate_on_revision() {
        let mut doc: SoulRigDocument = serde_json::from_value(serde_json::json!({
            "id": "doc-test",
            "name": "generation test",
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "revision-a",
            "canvas": { "width": 100, "height": 100, "origin": [50.0, 50.0] }
        }))
        .expect("test SoulRigDocument JSON should deserialize");
        let first_generation = document_generation_key(&doc);
        assert_eq!(first_generation, document_generation_key(&doc));
        doc.updated_at = "revision-b".into();
        assert_ne!(first_generation, document_generation_key(&doc));

        let first = mesh_topology_digest(&topology_test_mesh(vec![0, 1, 2]));
        let changed = mesh_topology_digest(&topology_test_mesh(vec![0, 2, 1]));
        assert_eq!(first.vertex_count, 3);
        assert_eq!(first.index_count, 3);
        assert_ne!(first.crc32, changed.crc32);
    }

    fn glsl_smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    fn eval_top_sky_light_rgb(
        straight_rgb: [f32; 3],
        pm_alpha: f32,
        y_norm: f32,
        rim_color: [f32; 4],
    ) -> [f32; 3] {
        let mut out = straight_rgb;
        if rim_color[3] > 0.0001 {
            let interior_mask = glsl_smoothstep(0.65, 0.98, pm_alpha);
            let sky_w = interior_mask * (1.0 - y_norm.clamp(0.0, 1.0)) * 0.12;
            let rw = rim_color[3].clamp(0.0, 1.0) * sky_w;
            for c in 0..3 {
                out[c] = (out[c] + rim_color[c] * rw * (1.0 - out[c])).clamp(0.0, 1.0);
            }
        }
        out
    }

    #[test]
    fn test_main_frag_eliminates_fringe_rim_and_keeps_interior_sky_light() {
        assert!(
            !MAIN_FRAG_SRC.contains("1.0 - pm.a"),
            "MAIN_FRAG_SRC must not boost semi-transparent fringe alpha (1.0 - pm.a)"
        );
        assert!(
            MAIN_FRAG_SRC.contains("smoothstep(0.65, 0.98, pm.a)"),
            "MAIN_FRAG_SRC must gate sky light strictly inside opaque interior"
        );
        assert!(
            MAIN_FRAG_SRC.contains("(1.0 - y_norm) * 0.12"),
            "MAIN_FRAG_SRC must apply gentle top sky light factor 0.12"
        );

        let base = [0.20, 0.30, 0.45];
        let rim = [0.75, 0.88, 1.0, 1.0];

        // 半透明抗锯齿发丝边缘（alpha <= 0.65）即使开启满额 rim_color 也绝对零白边提亮
        for fringe_alpha in [0.02, 0.15, 0.35, 0.50, 0.65] {
            let res = eval_top_sky_light_rgb(base, fringe_alpha, 0.0, rim);
            assert_eq!(
                res, base,
                "semi-transparent fringe alpha={fringe_alpha} must receive zero rim boost"
            );
        }

        // 实心内部顶部（alpha = 1.0, y_norm = 0.0）保留柔和天光，底部（y_norm = 1.0）归零
        let top_solid = eval_top_sky_light_rgb(base, 1.0, 0.0, rim);
        assert!(top_solid[2] > base[2] + 0.04 && top_solid[2] < base[2] + 0.08);
        let bottom_solid = eval_top_sky_light_rgb(base, 1.0, 1.0, rim);
        assert_eq!(bottom_solid, base);
    }

    #[test]
    fn test_25d_shaders_cover_all_five_npr_features() {
        // 1. 切线空间法线旋转 + 二次元球面平滑 Toon Ramp
        assert!(MAIN_FRAG_SRC.contains("build_head_rot"));
        assert!(MAIN_FRAG_SRC.contains("u_toon_params"));
        assert!(MAIN_FRAG_SRC.contains("u_shadow_tint"));
        // 2. R16F 连续深度 Pass + SS Rim Light 且严控实心门限
        assert!(DEPTH_FRAG_SRC.contains("if (a < 0.45) discard;"));
        assert!(MAIN_FRAG_SRC.contains("u_depth_tex"));
        assert!(MAIN_FRAG_SRC.contains("smoothstep(0.55, 0.92, pm.a)"));
        // 3. 发丝各向异性天使环 (MaterialId::Hair == 2)
        assert!(MAIN_FRAG_SRC.contains("u_material_id == 2"));
        assert!(MAIN_FRAG_SRC.contains("u_hair_params"));
        // 4. 眼睛虹膜 Parallax 视差与水润角膜微光 (MaterialId::Iris == 3)
        assert!(MAIN_FRAG_SRC.contains("u_material_id == 3"));
        assert!(MAIN_FRAG_SRC.contains("u_iris_params"));
        // 5. RGBA16F 离屏组全屏合成着色器
        assert!(COMPOSITE_VERT_SRC.contains("#version 330 core"));
        assert!(COMPOSITE_FRAG_SRC.contains("u_mask_tex"));
    }

    #[test]
    fn test_material_id_semantic_mapping_and_25d_math() {
        assert_eq!(MaterialId::from_semantic(SemanticPart::HairFront), MaterialId::Hair);
        assert_eq!(MaterialId::from_semantic(SemanticPart::Ahoge), MaterialId::Hair);
        assert_eq!(MaterialId::from_semantic(SemanticPart::EyeIrisLeft), MaterialId::Iris);
        assert_eq!(MaterialId::from_semantic(SemanticPart::EyePupilRight), MaterialId::Iris);
        assert_eq!(MaterialId::from_semantic(SemanticPart::EyeWhiteLeft), MaterialId::EyeWhite);
        assert_eq!(MaterialId::from_semantic(SemanticPart::Face), MaterialId::Skin);
        assert_eq!(MaterialId::from_semantic(SemanticPart::Accessory), MaterialId::Accessory);
        assert_eq!(MaterialId::from_semantic(SemanticPart::Skirt), MaterialId::Standard);

        let dir = azimuth_elevation_to_dir(0.0, 0.0);
        assert!((dir[0]).abs() < 1e-5 && (dir[1]).abs() < 1e-5 && (dir[2] - 1.0).abs() < 1e-5);
        let dir2 = azimuth_elevation_to_dir(-35.0, 40.0);
        let len = (dir2[0] * dir2[0] + dir2[1] * dir2[1] + dir2[2] * dir2[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-5);
        assert!(dir2[0] < 0.0 && dir2[1] > 0.0 && dir2[2] > 0.0);

        let warm = kelvin_to_rgb(3000.0);
        let cool = kelvin_to_rgb(9500.0);
        assert!(warm[0] > warm[2], "3000K must be warmer (R > B), got {warm:?}");
        assert!(cool[2] >= cool[0], "9500K must be cooler (B >= R), got {cool:?}");

        assert!(!Material25DConfig::disabled().is_shading_active());
        assert!(Material25DConfig::default().is_shading_active());
    }

    #[test]
    fn test_isolated_child_override_avoids_double_opacity_multiplication() {
        let rg = RenderGroup {
            id: "rg_hair".into(),
            name: "Hair Group".into(),
            mode: RenderGroupMode::Isolated,
            opacity: 0.5,
            blend_mode: BlendMode::Normal,
            multiply_color: [0.8, 0.9, 1.0, 1.0],
            screen_color: [0.1, 0.0, 0.0, 0.0],
            draw_order: 10,
            mask_meshes: vec!["mask_face".into()],
            invert_mask: false,
        };
        let art = ArtMesh {
            id: "m1".into(),
            name: "Bang".into(),
            texture_id: "t1".into(),
            parent_deformer_id: None,
            render_group_id: Some("rg_hair".into()),
            semantic: SemanticPart::HairFront,
            positions: vec![],
            uvs: vec![],
            indices: vec![],
            key_grid: Default::default(),
            blend_bindings: vec![],
            draw_order: 10,
            draw_order_grid: None,
            opacity: 0.8,
            opacity_grid: None,
            multiply_color: [1.0, 1.0, 1.0, 1.0],
            screen_color: [0.0, 0.0, 0.0, 0.0],
            blend_mode: BlendMode::Normal,
            mask_meshes: vec![],
            invert_mask: false,
            visible: true,
            skin_binding: None,
            vertex_z: vec![],
            depth_weight: 0.0,
            view_depth_bias: 0.0,
            draw_order_hysteresis: 0.0,
            normal_texture_id: None,
            aux_texture_id: None,
        };
        // 模拟 eval.rs 已把 rg.opacity(0.5) 预乘进 EvaluatedMesh.opacity (0.8 * 0.5 = 0.4)
        let eval_mesh = EvaluatedMesh {
            mesh_id: "m1".into(),
            name: "Bang".into(),
            texture_id: "t1".into(),
            positions: vec![],
            uvs: vec![],
            indices: vec![],
            draw_order: 10.0,
            opacity: 0.4,
            multiply_color: [0.8, 0.9, 1.0, 1.0],
            screen_color: [0.1, 0.0, 0.0, 0.0],
            blend_mode: BlendMode::Normal,
            mask_meshes: vec!["mask_face".into()],
            invert_mask: false,
            visible: true,
            render_group_id: Some("rg_hair".into()),
            render_group_mode: RenderGroupMode::Isolated,
            render_group_opacity: 0.5,
            depth_bias: 0.0,
            head_angles: [0.0; 3],
            normal_texture_id: None,
            aux_texture_id: None,
        };
        let ov = resolve_isolated_child_override(&eval_mesh, Some(&art), &rg);
        assert!((ov.opacity - 0.8).abs() < 1e-4, "expected 0.8, got {}", ov.opacity);
        assert_eq!(ov.multiply_color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(ov.screen_color, [0.0, 0.0, 0.0, 0.0]);
        assert!(ov.mask_meshes.is_empty());
    }

    #[test]
    fn test_estimate_rgba8_mipmapped_vram_bytes() {
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(0, 512), 0);
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(512, 0), 0);
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(1, 1), 4);
        // 4x4 (64) + 2x2 (16) + 1x1 (4) = 84 bytes
        assert_eq!(estimate_rgba8_mipmapped_vram_bytes(4, 4), 84);

        let full_hd = estimate_rgba8_mipmapped_vram_bytes(1024, 2048);
        let base_only = 1024u64 * 2048 * 4;
        assert!(full_hd > base_only && full_hd < base_only * 2);
    }

    #[test]
    fn test_sanitize_indices_and_canvas_mvp() {
        let mut out = Vec::new();
        sanitize_mesh_triangle_indices(&[0, 1, 2, 1, 5, 2, 0, 2, 3], 4, &mut out);
        assert_eq!(out, vec![0, 1, 2, 0, 2, 3]);

        let mvp = build_canvas_mvp(1000.0, 2000.0, 500.0, 1000.0, [0.0, 0.0], 1.0);
        assert!(mvp[0] > 0.0 && mvp[5] < 0.0);
        assert!((mvp[12] - (-1.0)).abs() < 1e-5);
        assert!((mvp[13] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_normal_and_aux_textures_bypass_premultiply_and_dilate_cleanly() {
        // 16x16 测试法线图：中间 4x4 (6..10) 是有效斜向法线 (180, 110, 240, 255)，外圈全透明黑 (0, 0, 0, 0)
        let w = 16usize;
        let h = 16usize;
        let mut normal_raw = vec![0u8; w * h * 4];
        for y in 6..10 {
            for x in 6..10 {
                let i = (y * w + x) * 4;
                normal_raw[i..i + 4].copy_from_slice(&[180, 110, 240, 255]);
            }
        }
        // 同时给一个低 alpha 有效边界像素 (x=5, y=7)，验证绝不会被 premultiply 乘黑！
        let low_a_idx = (7 * w + 5) * 4;
        normal_raw[low_a_idx..low_a_idx + 4].copy_from_slice(&[160, 128, 250, 16]);

        prepare_texture_rgba8_for_gl(&mut normal_raw, w, h, true, false);

        // 1. 低 alpha 有效边界像素保留原法线 RGB，不被 premultiply 乘黑，且 alpha=255
        assert_eq!(
            &normal_raw[low_a_idx..low_a_idx + 4],
            &[160, 128, 250, 255],
            "normal texture must bypass alpha premultiplication"
        );
        // 2. 紧邻前景的透明边（x=10, y=7，距离 1px）被扩张为近邻法线，非零黑！
        let edge_idx = (7 * w + 10) * 4;
        assert_eq!(&normal_raw[edge_idx..edge_idx + 4], &[180, 110, 240, 255]);
        // 3. 远端空白角落 (0, 0)（距离 > 4px）填充中性法线 [128, 128, 255, 255]，永不归零
        assert_eq!(&normal_raw[0..4], &[128, 128, 255, 255]);
        // 4. 全图无任何 alpha != 255 或纯黑 [0,0,0] 像素
        for px in normal_raw.chunks_exact(4) {
            assert_eq!(px[3], 255);
            assert!(px[2] >= 200, "normal Z channel must stay valid, got {px:?}");
        }

        // Aux 贴图同样跳过 premultiply 并保持 alpha=255
        let mut aux_raw = vec![0u8; w * h * 4];
        let mid = (7 * w + 7) * 4;
        aux_raw[mid..mid + 4].copy_from_slice(&[200, 220, 180, 20]);
        prepare_texture_rgba8_for_gl(&mut aux_raw, w, h, false, true);
        assert_eq!(&aux_raw[mid..mid + 4], &[200, 220, 180, 255]);
        assert_eq!(&aux_raw[0..4], &[0, 255, 128, 255]);
    }

    #[test]
    fn test_color_dilation_fills_transparent_border_rgb_without_changing_alpha() {
        let w = 10usize;
        let h = 10usize;
        let mut raw = vec![0u8; w * h * 4];
        for y in 4..6 {
            for x in 4..6 {
                let i = (y * w + x) * 4;
                raw[i..i + 4].copy_from_slice(&[240, 120, 80, 255]);
            }
        }
        dilate_color_rgba8(&mut raw, w, h, 4);

        // 1px~4px 透明边均被填充为 [240, 120, 80] 且 alpha 严格保持 0
        for dist in 1..=4usize {
            let idx = (4 * w + (4 - dist)) * 4;
            assert_eq!(
                &raw[idx..idx + 3],
                &[240, 120, 80],
                "transparent border at dist={dist} must inherit opaque neighbor RGB"
            );
            assert_eq!(
                raw[idx + 3],
                0,
                "color dilation must never modify original alpha == 0"
            );
        }
        // 不透明中心保持原值不变
        let c = (4 * w + 4) * 4;
        assert_eq!(&raw[c..c + 4], &[240, 120, 80, 255]);
    }

    #[test]
    fn test_generate_anime_face_sdf_map_symmetry_and_smooth_gradient() {
        let sdf = generate_anime_face_sdf_map();
        assert_eq!(sdf.len(), FACE_SDF_SIZE * FACE_SDF_SIZE);

        // 验证全动态范围 [0, 255] 与严格水平互补对称：sdf(x, y) + sdf(255 - x, y) == 255
        let min_v = *sdf.iter().min().unwrap();
        let max_v = *sdf.iter().max().unwrap();
        assert!(min_v <= 2, "SDF min should approach 0, got {min_v}");
        assert!(max_v >= 253, "SDF max should approach 255, got {max_v}");

        for py in [32usize, 96, 128, 160, 224] {
            let row = py * FACE_SDF_SIZE;
            for px in 0..FACE_SDF_SIZE {
                let a = sdf[row + px] as i32;
                let b = sdf[row + (FACE_SDF_SIZE - 1 - px)] as i32;
                assert!(
                    (a + b - 255).abs() <= 1,
                    "row {py} px {px}: expected complementary symmetry a+b==255, got {a}+{b}"
                );
            }
            // 从左脸颊 -> 中心鼻梁 -> 右脸颊单调平滑递减
            let left_cheek = sdf[row + 24];
            let center = sdf[row + 128];
            let right_cheek = sdf[row + 231];
            assert!(
                left_cheek > center + 50 && center > right_cheek + 50,
                "row {py} must have clean cheek-to-center gradient: L={left_cheek}, C={center}, R={right_cheek}"
            );
            for px in 1..FACE_SDF_SIZE {
                let prev = sdf[row + px - 1];
                let cur = sdf[row + px];
                assert!(
                    cur <= prev.saturating_add(1),
                    "row {py} px {px} must decrease smoothly without spikes: {prev} -> {cur}"
                );
                assert!(
                    prev.saturating_sub(cur) <= 8,
                    "row {py} px {px} step too steep (not smooth): {prev} -> {cur}"
                );
            }
        }
    }

    #[test]
    fn test_v6_npr_shader_contracts_and_material_config_defaults() {
        // GLSL 330 源码契约：Face SDF + Dynamic Cast Shadow + Head Yaw
        assert!(MAIN_FRAG_SRC.contains("#version 330 core"));
        assert!(MAIN_FRAG_SRC.contains("u_face_sdf_tex"));
        assert!(MAIN_FRAG_SRC.contains("u_cast_shadow_tex"));
        assert!(MAIN_FRAG_SRC.contains("u_head_yaw_rad"));
        assert!(MAIN_FRAG_SRC.contains("u_cast_shadow_strength"));
        assert!(MAIN_FRAG_SRC.contains("u_viewport_size"));
        assert!(MAIN_FRAG_SRC.contains("1.0 - sample_uv.x"));

        // Material25DConfig 新增字段默认值与 serde 向后兼容
        let cfg = Material25DConfig::default();
        assert!((cfg.face_sdf_strength - 0.55).abs() < 1e-5);
        assert!((cfg.face_sdf_softness - 0.08).abs() < 1e-5);
        assert!((cfg.cast_shadow_strength - 0.42).abs() < 1e-5);
        assert_eq!(cfg.cast_shadow_offset_px, [5.0, 9.0]);
        assert!((cfg.hair_eye_stencil_alpha - 0.78).abs() < 1e-5);

        // 旧版 JSON 缺少新字段时 serde 反序列化无缝填充默认值
        let legacy: Material25DConfig = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!((legacy.face_sdf_strength - 0.55).abs() < 1e-5);
        assert!((legacy.cast_shadow_strength - 0.42).abs() < 1e-5);
        assert_eq!(legacy.cast_shadow_offset_px, [5.0, 9.0]);
        assert!((legacy.hair_eye_stencil_alpha - 0.78).abs() < 1e-5);

        // build_offset_mvp 偏移数学一致性
        let base = build_canvas_mvp(1000.0, 1000.0, 1000.0, 1000.0, [0.0, 0.0], 1.0);
        let shifted = build_offset_mvp(&base, 5.0, 10.0);
        assert!((shifted[12] - (base[12] + base[0] * 5.0)).abs() < 1e-6);
        assert!((shifted[13] - (base[13] + base[5] * 10.0)).abs() < 1e-6);
    }
}
