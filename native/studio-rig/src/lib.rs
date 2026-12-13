//! # SoulRig (`studio-rig`)
//!
//! 100% 纯 Rust Clean-room 独立原创 2D 角色绑定与实时渲染核心引擎（MIT）。
//!
//! 核心模块：
//! - [`ir`]：对齐行业 Cubism 5 标准的 8 核心实体中立 IR 数据模型；
//! - [`psd`]：标准 Adobe PSD v1 8-bit RGB/RGBA 双向无损读写器与 16 层演示角色合成器；
//! - [`semantic`]：中/英/日/韩四语种部位语义识别器与角色左右消歧；
//! - [`mesh`]：Alpha 轮廓追踪与 Bowyer-Watson Delaunay 三角网格生成器；
//! - [`autorig`]：6+ 层拓扑 Deformer 树与 5 套核心工业绑定一键自动生成；
//! - [`eval`]：零递归拓扑求值器（Warp 双线性+越界仿射外推、Rotation 切向刚性旋转）；
//! - [`physics`]：Cubism 语义多段链式摆锤定长子步物理求解器；
//! - [`behavior`]：自然眨眼、呼吸、追视与 PCM RMS 口型驱动引擎；
//! - [`container`]：`*.soulrig` 紧凑自校验二进制开放容器与松散目录格式；
//! - [`container_v5`]：Wave 10-A 显式 `.soulrig` v5 (`SOULRIG5`) 自校验容器与 v1 向后兼容加载器；
//! - [`decompose`]：Phase 2 单图自动拆层与端云协同亚像素配准引擎；
//! - [`decomposer_v5`]：Wave 10-A 双引擎语义拆层器（Nano Banana 3 + 本地 See-Through 兜底）与版本化清单；
//! - [`qa_gate`]：Wave 10-A 工业级自动化视觉与几何 QA 门禁引擎及单层返修工单；
//! - [`raster`]：纯 Rust CPU 软光栅渲染器（Alpha Coverage 柔边遮罩）与循环动画 GIF 导出器；
//! - [`plugins`]：零重启热加载插件适配平台（`semantic_pack` / `rig_preset` / `exporter` / `decomposer`）；
//! - [`dynamics`]：SoulRig v4 二阶弹簧阻尼器（t3ssel8r `SecondOrderDynamics`）、1D Simplex fBm 生命噪声与手势过渡器；
//! - [`skinning`]：纯 Rust 2D 余切拉普拉斯调和权重求解器与 2D 对偶复数蒙皮（Dual-Complex Skinning）；
//! - [`ik`]：2-Bone Analytical Soft-IK（指数软限幅零 Pop + 极向锁定）与多节柔性链 FABRIK 求解器；
//! - [`gl_renderer`]（`feature = "gl-renderer"`）：基于 `glow` 的 Alpha-Coverage OpenGL 3.3 Mipmap + 环境光融合实时渲染器。

pub mod autorig;
pub mod behavior;
pub mod container;
pub mod container_v5;
pub mod decompose;
pub mod decomposer_v5;
pub mod dynamics;
pub mod eval;
#[cfg(feature = "gl-renderer")]
pub mod gl_renderer;
pub mod ik;
pub mod ir;
pub mod mesh;
pub mod motion;
pub mod multiview;
pub mod physics;
pub mod plugins;
pub mod psd;
pub mod qa_gate;
pub mod raster;
pub mod semantic;
pub mod skinning;

use thiserror::Error;

pub type Result<T> = std::result::Result<T, RigError>;

#[derive(Debug, Error)]
pub enum RigError {
    #[error("PSD codec error: {0}")]
    Psd(String),

    #[error("auto-rig error: {0}")]
    AutoRig(String),

    #[error("container format error: {0}")]
    Container(String),

    #[error("image codec error: {0}")]
    Image(String),

    #[error("render error: {0}")]
    Render(String),

    #[error("plugin error: {0}")]
    Plugin(String),

    #[error("external plugin timed out after {0}s")]
    PluginTimeout(u64),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// 便捷一键入口：解析标准 `.psd` 字节流并执行工业级自动绑定，输出完整 `SoulRigDocument`。
pub fn import_psd_and_auto_rig(
    psd_bytes: &[u8],
    options: &autorig::AutoRigOptions,
    plugins: Option<&plugins::RigPluginHost>,
) -> Result<ir::SoulRigDocument> {
    let psd_doc = psd::read_psd(psd_bytes)?;
    autorig::auto_rig_from_layers(
        &psd_doc.layers,
        psd_doc.width,
        psd_doc.height,
        options,
        plugins,
    )
}

/// 便捷一键入口：生成 16 层规范二次元演示角色 PSD 并完成工业自动绑定。
pub fn create_demo_rig(
    project_name: impl Into<String>,
    plugins: Option<&plugins::RigPluginHost>,
) -> Result<(ir::SoulRigDocument, psd::PsdDocument, Vec<u8>)> {
    let (psd_doc, psd_bytes) = psd::generate_demo_character_psd()?;
    let options = autorig::AutoRigOptions {
        project_name: project_name.into(),
        ..Default::default()
    };
    let rig_doc = autorig::auto_rig_from_layers(
        &psd_doc.layers,
        psd_doc.width,
        psd_doc.height,
        &options,
        plugins,
    )?;
    Ok((rig_doc, psd_doc, psd_bytes))
}

/// 便捷一键入口：将单张 PNG/JPEG/WebP 角色图自动拆分为标准分层 PSD 并一键完成 Live2D 自动绑定。
pub fn decompose_image_and_auto_rig(
    image_bytes: &[u8],
    cloud: &decompose::CloudInpaintSet,
    options: &decompose::DecomposeOptions,
    plugins: Option<&plugins::RigPluginHost>,
) -> Result<decompose::DecomposeOutput> {
    decompose::decompose_image_with_inpaint(image_bytes, cloud, options, plugins)
}

/// 便捷一键入口：将三视图设定图自动切分、侧面 3D 校准、背面真实纹理融合并产出 60–90 层 SoulRig v5。
pub fn decompose_turnaround_and_auto_rig(
    turnaround_image_bytes: &[u8],
    options: &multiview::TurnaroundBuildOptions,
    plugins: Option<&plugins::RigPluginHost>,
) -> Result<multiview::TurnaroundBuildOutput> {
    multiview::decompose_turnaround_v5(turnaround_image_bytes, options, plugins)
}
