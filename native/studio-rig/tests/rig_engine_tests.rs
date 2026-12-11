use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Write};
use std::process::Command;

use crc32fast::Hasher as Crc32;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use image::AnimationDecoder;
use image::codecs::gif::GifDecoder;
use studio_rig::autorig::{
    AutoRigOptions, LayerSemanticOverride, attach_arm_dual_complex_skinning, auto_rig_from_layers,
};
use studio_rig::behavior::BehaviorEngine;
use studio_rig::container::{
    MAX_CHUNK_COUNT, MAX_CHUNK_UNCOMPRESSED_BYTES, SOULRIG_MAGIC, load_soulrig_dir,
    read_soulrig_bytes, read_soulrig_file, save_soulrig_dir, validate_safe_filename_id,
    write_soulrig_bytes,
};
use studio_rig::decompose::{
    CloudInpaintSet, DecomposeMode, DecomposeOptions, align_auxiliary_to_source,
    apply_rigid_transform_for_test, build_cloud_inpaint_prompts, decompose_image_with_inpaint,
    prepare_standardized_source,
};
use studio_rig::dynamics::{
    GestureCrossfader, SecondOrderDynamics, SimplexNoise1D,
};
use studio_rig::eval::RigRuntime;
use studio_rig::ik::{TwoBoneIkInput, solve_fabrik, solve_two_bone_soft_ik};
use studio_rig::ir::*;
use studio_rig::mesh::{
    MeshGenOptions, generate_mesh_for_layer, generate_mesh_for_layer_with_semantic,
    mesh_min_triangle_angle_deg, tune_mesh_options_for_semantic,
};
use studio_rig::motion::{
    ChannelMask, EasingMode, MotionBlendMode, MotionClip, MotionKeyframe, MotionLayerSlot,
    MotionPlayer, MotionTrack, builtin_motion_clips, find_builtin_motion,
};
use studio_rig::physics::PhysicsSolver;
use studio_rig::plugins::{RigPluginHost, ensure_builtin_sample_plugins, run_loaded_exporter};
use studio_rig::psd::{
    PsdDocument, PsdLayer, generate_demo_character_psd, pack_industrial_layers_dir_to_psd,
    read_psd, write_psd,
};
use studio_rig::raster::{
    CpuRasterizer, MAX_GIF_DIM, MAX_RASTER_DIM, MotionPreset, export_preview_gif,
    render_frame_png, render_frame_rgba, render_motion_gif, render_motion_reel_gif,
};
use studio_rig::semantic::classify_layers;
use studio_rig::skinning::{
    BoneDef, DualComplex2D, SkinBinding, compute_harmonic_weights, deform_mesh_dcs,
};

fn make_temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "soulrig_test_{}_{}",
        tag,
        uuid::Uuid::new_v4().simple()
    ));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn test_psd_roundtrip_16_layers_lossless_and_fallback() {
    let (orig_doc, psd_bytes) = generate_demo_character_psd().expect("generate demo PSD");
    assert_eq!(orig_doc.width, 512);
    assert_eq!(orig_doc.height, 640);
    assert_eq!(orig_doc.layers.len(), 16);
    assert_eq!(&psd_bytes[0..4], b"8BPS");

    // 复读并逐层、逐像素验证 100% 无损
    let parsed = read_psd(&psd_bytes).expect("read back demo PSD");
    assert_eq!(parsed.width, orig_doc.width);
    assert_eq!(parsed.height, orig_doc.height);
    assert_eq!(parsed.layers.len(), orig_doc.layers.len());

    for (a, b) in orig_doc.layers.iter().zip(parsed.layers.iter()) {
        assert_eq!(a.name, b.name, "layer name mismatch");
        assert_eq!(a.folder_path, b.folder_path, "folder path mismatch for {}", a.name);
        assert_eq!(a.left, b.left);
        assert_eq!(a.top, b.top);
        assert_eq!(a.width, b.width);
        assert_eq!(a.height, b.height);
        assert_eq!(a.opacity, b.opacity);
        assert_eq!(a.visible, b.visible);
        assert_eq!(a.clipping, b.clipping);
        assert_eq!(a.blend_mode, b.blend_mode);
        assert_eq!(a.layer_id, b.layer_id);
        assert_eq!(a.rgba, b.rgba, "pixel RGBA mismatch on layer {}", a.name);
    }

    // 测试无图层 PSD 回退 Section 5 合并图像
    let mut flat_psd = Vec::new();
    flat_psd.extend_from_slice(b"8BPS");
    flat_psd.extend_from_slice(&1u16.to_be_bytes());
    flat_psd.extend_from_slice(&[0u8; 6]);
    flat_psd.extend_from_slice(&3u16.to_be_bytes()); // RGB
    flat_psd.extend_from_slice(&4u32.to_be_bytes()); // h=4
    flat_psd.extend_from_slice(&4u32.to_be_bytes()); // w=4
    flat_psd.extend_from_slice(&8u16.to_be_bytes());
    flat_psd.extend_from_slice(&3u16.to_be_bytes());
    flat_psd.extend_from_slice(&0u32.to_be_bytes()); // color mode
    flat_psd.extend_from_slice(&0u32.to_be_bytes()); // image res
    flat_psd.extend_from_slice(&0u32.to_be_bytes()); // empty section 4
    // Section 5: PackBits RLE with explicit -128 (0x80) no-op bytes!
    flat_psd.extend_from_slice(&1u16.to_be_bytes()); // RLE
    // 3 channels * 4 rows = 12 rows, each row is [0x80 (no-op), 0xFD (repeat 4x), val] => 3 bytes
    for _ in 0..12 {
        flat_psd.extend_from_slice(&3u16.to_be_bytes());
    }
    for &ch_val in &[100u8, 150u8, 220u8] {
        for _ in 0..4 {
            flat_psd.extend_from_slice(&[0x80u8, (-3i8) as u8, ch_val]);
        }
    }
    let flat_doc = read_psd(&flat_psd).expect("fallback to section 5 with -128 no-op");
    assert_eq!(flat_doc.layers.len(), 1);
    assert_eq!(flat_doc.layers[0].rgba[0..4], [100, 150, 220, 255]);

    // 测试负 layerCount 兼容（翻转为负号）
    let simple = PsdDocument {
        width: 16,
        height: 16,
        layers: vec![PsdLayer {
            name: "测试层".into(),
            folder_path: vec!["组A".into()],
            left: 2,
            top: 2,
            width: 4,
            height: 4,
            opacity: 200,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Multiply,
            raw_blend_key: *b"mul ",
            layer_id: Some(77),
            rgba: vec![255u8; 4 * 4 * 4],
        }],
    };
    let mut neg_bytes = write_psd(&simple).expect("write simple psd");
    // Header(26) + Sec2(4) + Sec3(4) + Sec4Len(4) + LayerInfoLen(4) = offset 42 is i16 layer_count
    let lc = i16::from_be_bytes([neg_bytes[42], neg_bytes[43]]);
    let neg_lc = (-lc).to_be_bytes();
    neg_bytes[42] = neg_lc[0];
    neg_bytes[43] = neg_lc[1];
    let parsed_neg = read_psd(&neg_bytes).expect("read negative layerCount PSD");
    assert_eq!(parsed_neg.layers.len(), 1);
    assert_eq!(parsed_neg.layers[0].name, "测试层");
    assert_eq!(parsed_neg.layers[0].blend_mode, BlendMode::Multiply);
}

#[test]
fn test_semantic_16_layers_100_percent_and_multilingual_disambiguation() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let matches = classify_layers(&demo_doc.layers, demo_doc.width, &[]);
    assert_eq!(matches.len(), 16);

    let expected = [
        SemanticPart::HairBack,
        SemanticPart::Body,
        SemanticPart::Neck,
        SemanticPart::Ear,
        SemanticPart::Face,
        SemanticPart::MouthInterior,
        SemanticPart::Teeth,
        SemanticPart::Tongue,
        SemanticPart::EyeWhite,
        SemanticPart::EyeIris,
        SemanticPart::EyeHighlight,
        SemanticPart::EyeLash,
        SemanticPart::Eyebrow,
        SemanticPart::HairSide,
        SemanticPart::HairFront,
        SemanticPart::Accessory,
    ];
    for (i, (m, exp)) in matches.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            m.part, *exp,
            "layer #{} '{}' classified as {:?}, expected {:?}",
            i, demo_doc.layers[i].name, m.part, exp
        );
        assert!(m.confidence >= 0.9);
    }

    // 四语种 + 副本后缀剥离 + 文件夹上下文 + Alpha 质心角色左右严格消歧
    let solid_px = vec![255u8; 20 * 20 * 4];
    let multi_layers = vec![
        PsdLayer {
            name: "顔_01".into(),
            folder_path: vec![],
            left: 150,
            top: 100,
            width: 200,
            height: 200,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: None,
            rgba: vec![255u8; 200 * 200 * 4],
        },
        // 两个未写左右的 "눈동자"（韩语瞳孔）：屏幕右(x=310) -> 角色左 EyeIrisLeft；屏幕左(x=170) -> 角色右 EyeIrisRight
        PsdLayer {
            name: "눈동자 복사본".into(),
            folder_path: vec!["눈".into()],
            left: 310,
            top: 180,
            width: 20,
            height: 20,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: None,
            rgba: solid_px.clone(),
        },
        PsdLayer {
            name: "눈동자 (2)".into(),
            folder_path: vec!["눈".into()],
            left: 170,
            top: 180,
            width: 20,
            height: 20,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: None,
            rgba: solid_px.clone(),
        },
        // 英文 + 文件夹继承 + copy 后缀
        PsdLayer {
            name: "Highlight copy 2".into(),
            folder_path: vec!["Eye_L".into()],
            left: 312,
            top: 182,
            width: 20,
            height: 20,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: None,
            rgba: solid_px.clone(),
        },
        // 日文副本剥离
        PsdLayer {
            name: "後ろ髪 のコピー".into(),
            folder_path: vec![],
            left: 120,
            top: 80,
            width: 20,
            height: 20,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: None,
            rgba: solid_px,
        },
    ];

    let mm = classify_layers(&multi_layers, 500, &[]);
    assert_eq!(mm[0].part, SemanticPart::Face);
    assert_eq!(mm[1].part, SemanticPart::EyeIrisLeft);
    assert_eq!(mm[2].part, SemanticPart::EyeIrisRight);
    assert_eq!(mm[3].part, SemanticPart::EyeHighlightLeft);
    assert_eq!(mm[4].part, SemanticPart::HairBack);
}

#[test]
fn test_mesh_generation_full_alpha_coverage_holes_and_zero_degenerate() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let opts = MeshGenOptions::default();

    for layer in &demo_doc.layers {
        let mesh = generate_mesh_for_layer(layer, &opts);
        assert!(
            !mesh.indices.is_empty() && mesh.indices.len() % 3 == 0,
            "empty/invalid indices on {}",
            layer.name
        );

        // 检查所有 UV 范围与零退化三角形
        for uv in &mesh.uvs {
            assert!(
                (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]),
                "UV out of range on {}: {:?}",
                layer.name,
                uv
            );
        }
        for tri in mesh.indices.chunks_exact(3) {
            let a = mesh.positions[tri[0] as usize];
            let b = mesh.positions[tri[1] as usize];
            let c = mesh.positions[tri[2] as usize];
            let area2 = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
            assert!(
                area2 > 1e-4,
                "degenerate triangle on {} with area2={area2}",
                layer.name
            );
        }

        // 双眼白/双侧发应识别出 2 个独立外轮廓岛
        if layer.name == "眼白" || layer.name == "侧发" {
            assert!(
                mesh.outer_contour_count >= 2,
                "{} expected >=2 outer contours, got {}",
                layer.name,
                mesh.outer_contour_count
            );
        }
    }

    // 甜甜圈环状图层测试：验证孔洞识别与挖空
    let size = 140u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - 70.0;
            let dy = y as f32 + 0.5 - 70.0;
            let r = dx.hypot(dy);
            if (26.0..=58.0).contains(&r) {
                let i = ((y * size + x) * 4) as usize;
                rgba[i] = 120;
                rgba[i + 1] = 160;
                rgba[i + 2] = 240;
                rgba[i + 3] = 255;
            }
        }
    }
    let donut = PsdLayer {
        name: "Ring".into(),
        folder_path: vec![],
        left: 0,
        top: 0,
        width: size,
        height: size,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode: BlendMode::Normal,
        raw_blend_key: *b"norm",
        layer_id: None,
        rgba,
    };
    let donut_mesh = generate_mesh_for_layer(&donut, &MeshGenOptions::default());
    assert!(
        donut_mesh.hole_count >= 1,
        "expected donut hole_count >= 1, got {}",
        donut_mesh.hole_count
    );
    // 中心点 (70, 70) 必须被挖空，不在任何三角形内
    let center = [70.0f32, 70.0f32];
    for tri in donut_mesh.indices.chunks_exact(3) {
        let a = donut_mesh.positions[tri[0] as usize];
        let b = donut_mesh.positions[tri[1] as usize];
        let c = donut_mesh.positions[tri[2] as usize];
        let e0 = (b[0] - a[0]) * (center[1] - a[1]) - (b[1] - a[1]) * (center[0] - a[0]);
        let e1 = (c[0] - b[0]) * (center[1] - b[1]) - (c[1] - b[1]) * (center[0] - b[0]);
        let e2 = (a[0] - c[0]) * (center[1] - c[1]) - (a[1] - c[1]) * (center[0] - c[0]);
        let inside = (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0);
        assert!(!inside, "donut hole center should not be covered by mesh triangle");
    }
}

#[test]
fn test_autorig_topology_masks_and_eval_deformation() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .expect("auto rig demo character");

    assert_eq!(rig.meshes.len(), 16);
    assert!(rig.deformers.len() >= 12);
    assert!(rig.physics_groups.len() >= 4);

    // 校验 Deformer 树严格拓扑排序且深度 >= 6
    let mut index_by_id: HashMap<&str, usize> = HashMap::new();
    let mut max_depth = 0usize;
    for (idx, d) in rig.deformers.iter().enumerate() {
        max_depth = max_depth.max(d.depth);
        if let Some(pid) = &d.parent_id {
            let p_idx = index_by_id
                .get(pid.as_str())
                .copied()
                .expect("parent deformer must appear before child");
            assert!(p_idx < idx);
        }
        index_by_id.insert(d.id.as_str(), idx);
    }
    assert!(max_depth >= 6, "expected deformer tree depth >= 6, got {max_depth}");

    // 校验自动 Alpha Coverage 遮罩配置
    let eye_white = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EyeWhite).unwrap();
    let eye_iris = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EyeIris).unwrap();
    let eye_hl = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EyeHighlight).unwrap();
    assert_eq!(eye_iris.mask_meshes, vec![eye_white.id.clone()]);
    assert_eq!(eye_hl.mask_meshes, vec![eye_white.id.clone()]);

    let mouth_in = rig.meshes.iter().find(|m| m.semantic == SemanticPart::MouthInterior).unwrap();
    let teeth = rig.meshes.iter().find(|m| m.semantic == SemanticPart::Teeth).unwrap();
    let tongue = rig.meshes.iter().find(|m| m.semantic == SemanticPart::Tongue).unwrap();
    assert_eq!(teeth.mask_meshes, vec![mouth_in.id.clone()]);
    assert_eq!(tongue.mask_meshes, vec![mouth_in.id.clone()]);

    // 求值对比：静息 vs 右转头 + 闭左眼 + 后发反向防露白
    let mut rt = RigRuntime::from_document(&rig);
    let rest_frame = rt.evaluate(&rig, vec![]);

    rt.set_param(&rig, PARAM_ANGLE_X, 30.0);
    rt.set_param(&rig, PARAM_EYE_L_OPEN, 0.0);
    rt.set_param(&rig, PARAM_MOUTH_OPEN_Y, 1.0);
    let posed_frame = rt.evaluate(&rig, vec![]);

    let avg_x = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        m.positions.iter().map(|p| p[0]).sum::<f32>() / m.positions.len() as f32
    };
    let face_dx = avg_x(&posed_frame, "脸") - avg_x(&rest_frame, "脸");
    let eyes_dx = avg_x(&posed_frame, "眼白") - avg_x(&rest_frame, "眼白");
    let back_hair_dx = avg_x(&posed_frame, "后发") - avg_x(&rest_frame, "后发");
    assert!(face_dx > 3.0, "face should shift right on AngleX=+30, got {face_dx}");
    assert!(eyes_dx > face_dx, "eyes parallax should exceed face base shift");
    assert!(
        back_hair_dx < eyes_dx * 0.5,
        "back hair should counter-parallax to prevent gaps (eyes={eyes_dx}, back={back_hair_dx})"
    );

    // 验证闭左眼残厚 >= 1.0px 防闪烁（按休息位顶点索引严格区分角色左眼 x>256 与睁着的右眼 x<256）
    let eye_white_rest = rest_frame.meshes.iter().find(|m| m.name == "眼白").unwrap();
    let eye_white_posed = posed_frame.meshes.iter().find(|m| m.name == "眼白").unwrap();
    let left_ys: Vec<f32> = eye_white_rest
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| p[0] > 256.0)
        .map(|(i, _)| eye_white_posed.positions[i][1])
        .collect();
    let right_ys: Vec<f32> = eye_white_rest
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| p[0] < 256.0)
        .map(|(i, _)| eye_white_posed.positions[i][1])
        .collect();
    let l_min_y = left_ys.iter().copied().fold(f32::INFINITY, f32::min);
    let l_max_y = left_ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let r_min_y = right_ys.iter().copied().fold(f32::INFINITY, f32::min);
    let r_max_y = right_ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let closed_thickness = l_max_y - l_min_y;
    let open_thickness = r_max_y - r_min_y;
    assert!(
        (1.0..=6.5).contains(&closed_thickness),
        "closed left eye should keep non-zero parabolic residual thickness >= 1px, got {closed_thickness}"
    );
    assert!(
        open_thickness > 24.0,
        "open right eye should stay fully open during left-eye wink, got {open_thickness}"
    );
}

#[test]
fn test_physics_pendulum_stability_sway_and_constant_length() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .expect("auto rig");

    let mut params = rig.default_param_map();
    let mut solver = PhysicsSolver::from_document(&rig);
    solver.stabilize(&rig, &mut params);

    // 稳态后所有输出应为有限数
    for pid in [
        PARAM_HAIR_FRONT,
        PARAM_HAIR_SIDE_L,
        PARAM_HAIR_SIDE_R,
        PARAM_HAIR_BACK_L,
        PARAM_HAIR_BACK_C,
        PARAM_HAIR_BACK_R,
        PARAM_ACCESSORY_SWAY,
    ] {
        let v = params.get(pid).copied().unwrap_or(0.0);
        assert!(v.is_finite(), "physics output {pid} is not finite");
    }

    // 施加正弦晃头激励并检查摆幅与定长约束
    let mut peak_back_sway = 0.0f32;
    let dt = 1.0 / 60.0;
    for step in 0..120 {
        let t = step as f32 * dt;
        params.insert(PARAM_ANGLE_X.into(), (t * 6.0).sin() * 28.0);
        params.insert(PARAM_ANGLE_Z.into(), (t * 6.0).cos() * 16.0);
        solver.step(&rig, &mut params, dt);

        let sway = params.get(PARAM_HAIR_BACK_R).copied().unwrap_or(0.0).abs();
        peak_back_sway = peak_back_sway.max(sway);

        // 校验每条摆锤链每段定长约束
        let chains = solver.debug_chains(&rig);
        for (g, ch) in rig.physics_groups.iter().zip(chains.iter()) {
            for i in 1..g.particles.len() {
                let d = (ch.points[i][0] - ch.points[i - 1][0])
                    .hypot(ch.points[i][1] - ch.points[i - 1][1]);
                let expected = g.particles[i].radius.max(2.0);
                assert!(
                    (d - expected).abs() < 1e-2,
                    "pendulum segment length drift on {}: got {d}, expected {expected}",
                    g.id
                );
            }
        }
    }
    assert!(
        peak_back_sway > 0.15,
        "expected strong back hair pendulum sway under head motion, got {peak_back_sway}"
    );

    // 撤去激励后自然阻尼收敛回稳态
    params.insert(PARAM_ANGLE_X.into(), 0.0);
    params.insert(PARAM_ANGLE_Z.into(), 0.0);
    for _ in 0..240 {
        solver.step(&rig, &mut params, dt);
    }
    let settled = params.get(PARAM_HAIR_BACK_C).copied().unwrap_or(0.0).abs();
    assert!(settled < 0.05, "physics should damp out smoothly to near-zero, got {settled}");
}

#[test]
fn test_warp_extrapolation_and_rotation_rigidity() {
    // 构造一个带 Rotation + Warp 父子链的小型测试模型，验证：
    // 1. Rotation 切向刚性旋转严格保持任意两点间欧氏距离不变；
    // 2. Warp 越界点平滑仿射外推（均匀缩放 2x 在域外同样精确延伸 2x，无硬截断折痕）。
    let mut warp_grid = KeyGrid::new(vec!["P".into()], vec![vec![0.0, 1.0]]);
    let rest_warp = vec![[0.0, 0.0], [100.0, 0.0], [0.0, 100.0], [100.0, 100.0]];
    let scaled_warp = vec![[0.0, 0.0], [200.0, 0.0], [0.0, 200.0], [200.0, 200.0]];
    warp_grid.insert(vec![0], rest_warp.clone());
    warp_grid.insert(vec![1], scaled_warp);

    let mut rot_grid = KeyGrid::new(vec!["R".into()], vec![vec![0.0, 90.0]]);
    rot_grid.insert(vec![0], RotationPose::default());
    rot_grid.insert(
        vec![1],
        RotationPose {
            origin_offset: [0.0, 0.0],
            angle_deg: 90.0,
            scale: [1.0, 1.0],
        },
    );

    let doc = SoulRigDocument {
        schema_version: SOULRIG_SCHEMA_VERSION.into(),
        id: "math_test".into(),
        name: "Math".into(),
        created_at: String::new(),
        updated_at: String::new(),
        canvas: CanvasMeta::new(256, 256),
        textures: vec![],
        parameters: vec![
            ParameterDef::new("P", "P", 0.0, 0.0, 1.0, "Test"),
            ParameterDef::new("R", "R", 0.0, 0.0, 90.0, "Test"),
        ],
        deformers: vec![
            DeformerNode {
                id: "rot".into(),
                name: "Rot".into(),
                parent_id: None,
                depth: 0,
                enabled: true,
                kind: DeformerKind::Rotation {
                    rest_origin: [50.0, 50.0],
                    rest_angle_deg: 0.0,
                    rest_scale: [1.0, 1.0],
                    key_grid: rot_grid,
                    blend_bindings: vec![],
                },
            },
            DeformerNode {
                id: "warp".into(),
                name: "Warp".into(),
                parent_id: Some("rot".into()),
                depth: 1,
                enabled: true,
                kind: DeformerKind::Warp {
                    cols: 2,
                    rows: 2,
                    rest_points: rest_warp,
                    key_grid: warp_grid,
                    blend_bindings: vec![],
                },
            },
        ],
        meshes: vec![ArtMesh {
            id: "m".into(),
            name: "M".into(),
            texture_id: "t".into(),
            parent_deformer_id: Some("warp".into()),
            render_group_id: None,
            semantic: SemanticPart::Unknown,
            // 包含 1 个域内点和 1 个域外点 (150, 50)
            positions: vec![[50.0, 50.0], [150.0, 50.0], [50.0, 150.0]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            indices: vec![0, 1, 2],
            key_grid: KeyGrid::empty(),
            blend_bindings: vec![],
            draw_order: 0,
            draw_order_grid: None,
            opacity: 1.0,
            opacity_grid: None,
            multiply_color: [1.0; 4],
            screen_color: [0.0; 4],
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
        }],
        render_groups: vec![],
        physics_groups: vec![],
        ik_chains: vec![],
        proxy_head_shell: None,
        colliders: vec![],
        glue_bindings: vec![],
        expressions: vec![],
        behavior: BehaviorConfig::default(),
        layers: vec![],
        metadata: Default::default(),
    };

    // 1. 纯旋转 90° 保距校验
    let mut rt = RigRuntime::from_document(&doc);
    rt.set_param(&doc, "R", 90.0);
    let f_rot = rt.evaluate(&doc, vec![]);
    let p = &f_rot.meshes[0].positions;
    let d01 = (p[1][0] - p[0][0]).hypot(p[1][1] - p[0][1]);
    let d02 = (p[2][0] - p[0][0]).hypot(p[2][1] - p[0][1]);
    assert!((d01 - 100.0).abs() < 1e-4, "rotation must preserve distance, got {d01}");
    assert!((d02 - 100.0).abs() < 1e-4, "rotation must preserve distance, got {d02}");
    // (150, 50) 绕 (50, 50) 顺时针旋转 90° -> (50, 150)
    assert!((p[1][0] - 50.0).abs() < 1e-4 && (p[1][1] - 150.0).abs() < 1e-4);

    // 2. Warp 越界仿射平滑外推：均匀放大 2x 时，域外点 (150, 50) 应平滑外推至 (300, 100)
    rt.set_param(&doc, "R", 0.0);
    rt.set_param(&doc, "P", 1.0);
    let f_warp = rt.evaluate(&doc, vec![]);
    let pw = &f_warp.meshes[0].positions;
    assert!(
        (pw[1][0] - 300.0).abs() < 1e-3 && (pw[1][1] - 100.0).abs() < 1e-3,
        "out-of-bounds warp point should smoothly extrapolate to (300,100), got {:?}",
        pw[1]
    );
}

#[test]
fn test_behavior_engine_blink_breath_gaze_and_pcm_lip_sync() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .expect("auto rig");

    let mut params = rig.default_param_map();
    let mut behavior = BehaviorEngine::new(rig.behavior.clone(), 42);
    behavior.set_look_target(0.85, 0.40);

    // 静音 PCM
    let silence = vec![0.0f32; 512];
    let sil_lvl = behavior.drive_lip_sync_from_pcm_f32(&silence);
    assert_eq!(sil_lvl, 0.0);

    // 语流 PCM 振幅
    let speech: Vec<f32> = (0..512)
        .map(|i| (i as f32 * 0.25).sin() * 0.28)
        .collect();
    let speech_lvl = behavior.drive_lip_sync_from_pcm_f32(&speech);
    assert!(speech_lvl > 0.5, "expected speech RMS lip level > 0.5, got {speech_lvl}");

    let mut saw_blink_closed = false;
    let mut min_breath = 1.0f32;
    let mut max_breath = 0.0f32;
    for _ in 0..360 {
        // 每次把手动眼开度重置回 1.0，模拟主循环写入基础值后交由 BehaviorEngine 叠加眨眼
        params.insert(PARAM_EYE_L_OPEN.into(), 1.0);
        params.insert(PARAM_EYE_R_OPEN.into(), 1.0);
        behavior.update(&rig, &mut params, 1.0 / 60.0);
        if params.get(PARAM_EYE_L_OPEN).copied().unwrap_or(1.0) < 0.2 {
            saw_blink_closed = true;
        }
        let b = params.get(PARAM_BREATH).copied().unwrap_or(0.0);
        min_breath = min_breath.min(b);
        max_breath = max_breath.max(b);
    }

    assert!(saw_blink_closed, "expected at least one natural blink within 6 seconds");
    assert!(max_breath - min_breath > 0.8, "expected full breath oscillation");
    assert!(params.get(PARAM_EYE_BALL_X).copied().unwrap_or(0.0) > 0.7);
    assert!(params.get(PARAM_ANGLE_X).copied().unwrap_or(0.0) > 14.0);
    assert!(params.get(PARAM_MOUTH_OPEN_Y).copied().unwrap_or(0.0) > 0.45);
    assert!(behavior.is_lip_sync_active());

    // [Behavior H-2 回归] 语音结束设 0.0 并衰减收敛后自动交还控制权，不得永久锁死手动 ParamMouthOpenY
    behavior.set_lip_sync_level(0.0);
    for _ in 0..120 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!(
        !behavior.is_lip_sync_active(),
        "lip sync must deactivate automatically after decaying below 0.002"
    );
    assert_eq!(params.get(PARAM_MOUTH_OPEN_Y).copied().unwrap_or(-1.0), 0.0);

    // 用户手动拉滑块到 0.8 后继续运行 update，应稳定保持 0.8 不被覆写
    params.insert(PARAM_MOUTH_OPEN_Y.into(), 0.8);
    for _ in 0..30 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!(
        (params.get(PARAM_MOUTH_OPEN_Y).copied().unwrap_or(0.0) - 0.8).abs() < 1e-5,
        "manual ParamMouthOpenY=0.8 must remain effective after lip sync finishes"
    );

    // stop_lip_sync() 应立即释放活跃状态
    behavior.set_lip_sync_level(0.9);
    assert!(behavior.is_lip_sync_active());
    behavior.stop_lip_sync();
    assert!(!behavior.is_lip_sync_active());
    params.insert(PARAM_MOUTH_OPEN_Y.into(), 0.65);
    behavior.update(&rig, &mut params, 1.0 / 60.0);
    assert!((params.get(PARAM_MOUTH_OPEN_Y).copied().unwrap_or(0.0) - 0.65).abs() < 1e-5);
}

#[test]
fn test_soulrig_container_and_dir_roundtrip_with_crc_guard() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .expect("auto rig");

    let packed = write_soulrig_bytes(&rig).expect("pack soulrig binary");
    assert_eq!(&packed[0..8], SOULRIG_MAGIC);

    let unpacked = read_soulrig_bytes(&packed).expect("unpack soulrig binary");
    assert_eq!(unpacked.id, rig.id);
    assert_eq!(unpacked.meshes.len(), rig.meshes.len());
    assert_eq!(unpacked.deformers.len(), rig.deformers.len());
    assert_eq!(unpacked.textures.len(), rig.textures.len());
    for (a, b) in rig.textures.iter().zip(unpacked.textures.iter()) {
        assert_eq!(a.id, b.id);
        assert_eq!(a.png_bytes, b.png_bytes);
    }

    // 篡改载荷中 1 字节必须触发 CRC32 校验失败
    let mut tampered = packed.clone();
    let mid = tampered.len() - 16;
    tampered[mid] ^= 0xFF;
    assert!(
        read_soulrig_bytes(&tampered).is_err(),
        "tampered .soulrig must fail CRC32 check"
    );

    // 松散目录往返测试
    let tmp = make_temp_dir("dir_roundtrip");
    save_soulrig_dir(&rig, &tmp).expect("save dir");
    let from_dir = load_soulrig_dir(&tmp).expect("load dir");
    assert_eq!(from_dir.meshes.len(), rig.meshes.len());
    assert_eq!(from_dir.textures[0].png_bytes, rig.textures[0].png_bytes);
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_cpu_rasterizer_alpha_coverage_and_preview_gif_export() {
    let (demo_doc, _) = generate_demo_character_psd().expect("demo psd");
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .expect("auto rig");

    let rt = RigRuntime::from_document(&rig);
    let frame = rt.evaluate(&rig, vec![]);
    let rgba = render_frame_rgba(&rig, &frame, 256, 320).expect("render rgba");
    assert_eq!(rgba.len(), 256 * 320 * 4);
    let opaque_pixels = rgba.chunks_exact(4).filter(|px| px[3] > 20).count();
    assert!(
        opaque_pixels > 15_000,
        "rendered character should cover significant viewport area, got {opaque_pixels}"
    );

    let png_bytes = render_frame_png(&rig, &frame, 256, 320, None).expect("render png");
    assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");

    // 验证 invert_mask 行为差异（反转瞳孔遮罩应产生不同像素）
    let mut inv_rig = rig.clone();
    if let Some(iris) = inv_rig.meshes.iter_mut().find(|m| m.semantic == SemanticPart::EyeIris) {
        iris.invert_mask = true;
    }
    let inv_raster = CpuRasterizer::from_document(&inv_rig).expect("inv raster");
    let inv_frame = RigRuntime::from_document(&inv_rig).evaluate(&inv_rig, vec![]);
    let inv_rgba = inv_raster
        .render_rgba(&inv_rig, &inv_frame, 256, 320, None)
        .expect("render inverted mask");
    assert_ne!(rgba, inv_rgba, "invert_mask should visibly alter iris clipping");

    // 导出真实多帧循环动画 GIF 并真机解码校验动画帧差异
    let gif_bytes = export_preview_gif(&rig, MotionPreset::Showcase, 192, 240, 12, 60)
        .expect("export preview GIF");
    assert_eq!(&gif_bytes[0..6], b"GIF89a");

    let decoder = GifDecoder::new(Cursor::new(&gif_bytes)).expect("decode GIF header");
    let decoded_frames = decoder
        .into_frames()
        .collect_frames()
        .expect("decode all GIF frames");
    assert_eq!(decoded_frames.len(), 12);
    assert_eq!(decoded_frames[0].buffer().dimensions(), (192, 240));

    let f0 = decoded_frames[0].buffer().as_raw();
    let f4 = decoded_frames[4].buffer().as_raw();
    let diff_bytes = f0.iter().zip(f4.iter()).filter(|(a, b)| a != b).count();
    assert!(
        diff_bytes > 2000,
        "animated GIF frames must exhibit visible motion, diff_bytes={diff_bytes}"
    );
}

#[test]
fn test_hot_reload_plugins_lifecycle_preset_override_and_sandbox() {
    let tmp = make_temp_dir("plugins");
    let created = ensure_builtin_sample_plugins(&tmp).expect("create builtin plugins");
    assert_eq!(created.len(), 3);

    // 二次调用不得覆盖用户已修改内容
    let second = ensure_builtin_sample_plugins(&tmp).expect("idempotent builtin plugins");
    assert!(second.is_empty());

    let mut host = RigPluginHost::new(&tmp);
    let r1 = host.reload().expect("initial plugin load");
    assert_eq!(r1.added.len(), 3);
    assert_eq!(r1.total_loaded, 3);
    let decomposers = host.list_decomposers();
    assert_eq!(decomposers.len(), 1);
    assert_eq!(decomposers[0].id, "soulrig-hybrid-decomposer");

    // 运行时动态投放 semantic_pack 插件，不重建 host 零重启 reload
    let pack_dir = tmp.join("custom-hanfu-pack");
    fs::create_dir_all(&pack_dir).unwrap();
    fs::write(
        pack_dir.join("plugin.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": "custom-hanfu-pack",
            "name": "汉服词典扩展",
            "version": "1.0.0",
            "kind": "semantic_pack",
            "enabled": true,
            "description": "识别自定义汉服配饰名",
            "config": {
                "rules": [
                    {
                        "keywords": ["玄青玉佩"],
                        "part": "accessory",
                        "priority": 200
                    }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let r2 = host.reload().expect("hot reload after adding semantic pack");
    assert_eq!(r2.added, vec!["custom-hanfu-pack".to_string()]);
    let rules = host.semantic_rules();
    let custom_layer = PsdLayer {
        name: "玄青玉佩".into(),
        folder_path: vec![],
        left: 100,
        top: 100,
        width: 10,
        height: 10,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode: BlendMode::Normal,
        raw_blend_key: *b"norm",
        layer_id: None,
        rgba: vec![255u8; 400],
    };
    let sem = classify_layers(&[custom_layer], 512, &rules);
    assert_eq!(sem[0].part, SemanticPart::Accessory);

    // 验证 rig_preset 覆盖生效（对比默认无插件 vs 启用慢物理长发预设）
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig_default = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rig_preset = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        Some(&host),
    )
    .unwrap();
    let d_default = rig_default.physics_groups[2].damping;
    let d_preset = rig_preset.physics_groups[2].damping;
    assert!(
        d_preset < d_default,
        "yanqing-slow-hair-preset should lower hair damping ({d_preset} < {d_default})"
    );

    // 切换启用/禁用并测试导出器
    let export_out = tmp.join("exported_inochi.json");
    host.set_enabled("inochi-json-exporter", false).unwrap();
    assert!(host.run_exporter("inochi-json-exporter", &rig_preset, &export_out).is_err());

    host.set_enabled("inochi-json-exporter", true).unwrap();
    let outcome = host
        .run_exporter("inochi-json-exporter", &rig_preset, &export_out)
        .expect("run builtin inochi exporter");
    assert!(outcome.bytes_written > 1000);
    let exported_val: serde_json::Value =
        serde_json::from_slice(&fs::read(&export_out).unwrap()).unwrap();
    assert_eq!(exported_val["nodes"].as_array().unwrap().len(), 16);

    // 安全沙箱测试：禁止 shell (cmd.exe) 与路径穿越
    let evil_dir = tmp.join("evil-shell-exporter");
    fs::create_dir_all(&evil_dir).unwrap();
    fs::write(
        evil_dir.join("plugin.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": "evil-shell-exporter",
            "name": "Evil",
            "version": "1.0.0",
            "kind": "exporter",
            "enabled": true,
            "description": "forbidden shell test",
            "command": {
                "program": "cmd.exe",
                "args": ["/c", "echo", "bad"],
                "timeout_secs": 5
            }
        }))
        .unwrap(),
    )
    .unwrap();
    host.reload().unwrap();
    let evil_err = host
        .run_exporter("evil-shell-exporter", &rig_preset, tmp.join("evil.out"))
        .unwrap_err();
    assert!(
        evil_err.to_string().contains("forbidden"),
        "expected shell rejection error, got: {evil_err}"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[cfg(feature = "gl-renderer")]
#[test]
fn test_gl_canvas_mvp_projection_math() {
    use studio_rig::gl_renderer::build_canvas_mvp;
    let mvp = build_canvas_mvp(512.0, 640.0, 1024.0, 640.0, [0.0, 0.0], 1.0);
    let project = |x: f32, y: f32| -> [f32; 2] {
        [
            mvp[0] * x + mvp[4] * y + mvp[12],
            mvp[1] * x + mvp[5] * y + mvp[13],
        ]
    };
    let center = project(256.0, 320.0);
    assert!(center[0].abs() < 1e-5 && center[1].abs() < 1e-5);
    let top = project(256.0, 0.0);
    let bottom = project(256.0, 640.0);
    assert!((top[1] - 1.0).abs() < 1e-5);
    assert!((bottom[1] + 1.0).abs() < 1e-5);
}

#[test]
fn test_container_zip_bomb_toc_amplification_and_reserved_names() {
    fn build_raw_container(chunks: &[([u8; 4], u8, &str, u64, u64, u64, u32)], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut hdr24 = Vec::with_capacity(24);
        hdr24.extend_from_slice(SOULRIG_MAGIC);
        hdr24.extend_from_slice(&1u16.to_le_bytes());
        hdr24.extend_from_slice(&0u16.to_le_bytes());
        hdr24.extend_from_slice(&0u32.to_le_bytes());
        hdr24.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
        hdr24.extend_from_slice(&32u32.to_le_bytes());
        let mut h = Crc32::new();
        h.update(&hdr24);
        let hdr_crc = h.finalize();

        out.extend_from_slice(&hdr24);
        out.extend_from_slice(&hdr_crc.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());

        for &(kind, comp, name, off, stored, uncomp, crc) in chunks {
            out.extend_from_slice(&kind);
            out.push(comp);
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&off.to_le_bytes());
            out.extend_from_slice(&stored.to_le_bytes());
            out.extend_from_slice(&uncomp.to_le_bytes());
            out.extend_from_slice(&crc.to_le_bytes());
        }
        out.extend_from_slice(payload);
        out
    }

    // 1. Zlib 解压炸弹：压缩 1 MiB 零字节，但 TOC 声明 uncompressed_len = 16
    let bomb_raw = vec![0u8; 1024 * 1024];
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&bomb_raw).unwrap();
    let bomb_zlib = enc.finish().unwrap();
    let toc_size = 4 + 1 + 2 + "rig.json".len() + 28;
    let payload_off = (32 + toc_size) as u64;
    let bomb_container = build_raw_container(
        &[(*b"JSON", 1, "rig.json", payload_off, bomb_zlib.len() as u64, 16, 0)],
        &bomb_zlib,
    );
    let err = read_soulrig_bytes(&bomb_container).unwrap_err();
    assert!(
        err.to_string().contains("zip bomb") || err.to_string().contains("exceeded"),
        "expected zip bomb rejection, got: {err}"
    );

    // 2. TOC 放大攻击：3 个条目各宣称 50 MiB（合计 150 MiB > 128 MiB 总预算）
    let fifty_mb = 50u64 * 1024 * 1024;
    let amp_toc = vec![
        (*b"TEX0", 0, "t1", 0, 0, fifty_mb, 0),
        (*b"TEX0", 0, "t2", 0, 0, fifty_mb, 0),
        (*b"TEX0", 0, "t3", 0, 0, fifty_mb, 0),
    ];
    let amp_container = build_raw_container(&amp_toc, &[]);
    let amp_err = read_soulrig_bytes(&amp_container).unwrap_err();
    assert!(
        amp_err.to_string().contains("total decoded bytes"),
        "expected TOC amplification limit error, got: {amp_err}"
    );

    // 3. 单块超大 uncompressed_len > MAX_CHUNK_UNCOMPRESSED_BYTES
    let huge_container = build_raw_container(
        &[(
            *b"JSON",
            1,
            "rig.json",
            payload_off,
            bomb_zlib.len() as u64,
            (MAX_CHUNK_UNCOMPRESSED_BYTES as u64) + 1,
            0,
        )],
        &bomb_zlib,
    );
    assert!(read_soulrig_bytes(&huge_container).is_err());

    // 4. chunk_count 超限 > MAX_CHUNK_COUNT
    let mut hdr24 = Vec::with_capacity(24);
    hdr24.extend_from_slice(SOULRIG_MAGIC);
    hdr24.extend_from_slice(&1u16.to_le_bytes());
    hdr24.extend_from_slice(&0u16.to_le_bytes());
    hdr24.extend_from_slice(&0u32.to_le_bytes());
    hdr24.extend_from_slice(&((MAX_CHUNK_COUNT as u32) + 1).to_le_bytes());
    hdr24.extend_from_slice(&32u32.to_le_bytes());
    let mut h = Crc32::new();
    h.update(&hdr24);
    let mut too_many = hdr24;
    too_many.extend_from_slice(&h.finalize().to_le_bytes());
    too_many.extend_from_slice(&0u32.to_le_bytes());
    assert!(read_soulrig_bytes(&too_many).is_err());

    // 5. Windows 保留设备名与危险文件名字符拦截
    for bad in [
        "",
        ".",
        "..",
        "a..b",
        "foo.",
        "CON",
        "con.png",
        "PRN",
        "aux.json",
        "NUL",
        "COM1",
        "com9.txt",
        "LPT1",
        "lpt9.png",
        "bad:name",
        "bad*name",
        "bad?name",
        "dir/file",
        "dir\\file",
    ] {
        assert!(
            validate_safe_filename_id(bad).is_err(),
            "unsafe filename id '{bad}' must be rejected"
        );
    }
    for good in ["tex_01", "rig-v1.0", "yanqing_slow_hair", "CONX", "normal.id"] {
        assert!(
            validate_safe_filename_id(good).is_ok(),
            "safe filename id '{good}' should be accepted"
        );
    }
}

#[test]
fn test_psd_bounds_pixel_budget_and_i32_overflow_guards() {
    fn make_psd_header(channels: u16, height: u32, width: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"8BPS");
        b.extend_from_slice(&1u16.to_be_bytes());
        b.extend_from_slice(&[0u8; 6]);
        b.extend_from_slice(&channels.to_be_bytes());
        b.extend_from_slice(&height.to_be_bytes());
        b.extend_from_slice(&width.to_be_bytes());
        b.extend_from_slice(&8u16.to_be_bytes());
        b.extend_from_slice(&3u16.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes()); // color mode
        b.extend_from_slice(&0u32.to_be_bytes()); // image res
        b
    }

    // 1. 巨尺寸画布 > MAX_PSD_DIMENSION (16384)
    let mut huge_dim = make_psd_header(3, 20000, 20000);
    huge_dim.extend_from_slice(&0u32.to_be_bytes());
    assert!(read_psd(&huge_dim).is_err());

    // 2. 非法通道数 (1 或 20)
    let mut bad_ch1 = make_psd_header(1, 16, 16);
    bad_ch1.extend_from_slice(&0u32.to_be_bytes());
    assert!(read_psd(&bad_ch1).is_err());
    let mut bad_ch20 = make_psd_header(20, 16, 16);
    bad_ch20.extend_from_slice(&0u32.to_be_bytes());
    assert!(read_psd(&bad_ch20).is_err());

    // 3. 图层边界 i32 减法溢出：left = i32::MIN, right = i32::MAX
    let mut overflow_psd = make_psd_header(3, 64, 64);
    let mut layer_info = Vec::new();
    layer_info.extend_from_slice(&1i16.to_be_bytes()); // 1 layer
    layer_info.extend_from_slice(&0i32.to_be_bytes()); // top
    layer_info.extend_from_slice(&i32::MIN.to_be_bytes()); // left
    layer_info.extend_from_slice(&10i32.to_be_bytes()); // bottom
    layer_info.extend_from_slice(&i32::MAX.to_be_bytes()); // right -> right - left overflows i32!
    layer_info.extend_from_slice(&0u16.to_be_bytes()); // 0 channels
    layer_info.extend_from_slice(b"8BIMnorm");
    layer_info.extend_from_slice(&[255, 0, 0, 0]);
    layer_info.extend_from_slice(&12u32.to_be_bytes()); // extra len
    layer_info.extend_from_slice(&[0u8; 12]);
    let sec4_len = (4 + layer_info.len() + 4) as u32;
    overflow_psd.extend_from_slice(&sec4_len.to_be_bytes());
    overflow_psd.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
    overflow_psd.extend_from_slice(&layer_info);
    overflow_psd.extend_from_slice(&0u32.to_be_bytes());
    let ov_err = read_psd(&overflow_psd).unwrap_err();
    assert!(
        ov_err.to_string().contains("exceed limit"),
        "expected i64 dimension guard error, got: {ov_err}"
    );

    // 4. 累计图层像素超 MAX_PSD_TOTAL_PIXELS (3 * 6000 * 4000 = 72M > 64M)
    let mut budget_psd = make_psd_header(3, 64, 64);
    let mut li = Vec::new();
    li.extend_from_slice(&3i16.to_be_bytes());
    for _ in 0..3 {
        li.extend_from_slice(&0i32.to_be_bytes()); // top
        li.extend_from_slice(&0i32.to_be_bytes()); // left
        li.extend_from_slice(&4000i32.to_be_bytes()); // bottom
        li.extend_from_slice(&6000i32.to_be_bytes()); // right
        li.extend_from_slice(&0u16.to_be_bytes());
        li.extend_from_slice(b"8BIMnorm");
        li.extend_from_slice(&[255, 0, 0, 0]);
        li.extend_from_slice(&12u32.to_be_bytes());
        li.extend_from_slice(&[0u8; 12]);
    }
    let s4 = (4 + li.len() + 4) as u32;
    budget_psd.extend_from_slice(&s4.to_be_bytes());
    budget_psd.extend_from_slice(&(li.len() as u32).to_be_bytes());
    budget_psd.extend_from_slice(&li);
    budget_psd.extend_from_slice(&0u32.to_be_bytes());
    let bud_err = read_psd(&budget_psd).unwrap_err();
    assert!(
        bud_err.to_string().contains("exceeds budget"),
        "expected total pixel budget rejection, got: {bud_err}"
    );
}

#[test]
fn test_plugin_bat_rejection_schema_validation_and_large_stdout_no_deadlock() {
    let tmp = make_temp_dir("plugin_qa");
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    // 1. 禁止 .bat 隐式 shell 执行
    let bat_dir = tmp.join("evil-bat-exporter");
    fs::create_dir_all(&bat_dir).unwrap();
    fs::write(bat_dir.join("run.bat"), "@echo off\r\necho pwned\r\n").unwrap();
    fs::write(
        bat_dir.join("plugin.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": "evil-bat-exporter",
            "name": "Evil Bat",
            "version": "1.0.0",
            "kind": "exporter",
            "enabled": true,
            "description": "bat rejection test",
            "command": {
                "program": "run.bat",
                "args": ["{input}", "{output}"],
                "timeout_secs": 5
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 2. Schema 立即校验：坏 semantic_pack 与 id != 文件夹名必须在 reload 时报入 errors
    let bad_schema_dir = tmp.join("bad-semantic-pack");
    fs::create_dir_all(&bad_schema_dir).unwrap();
    fs::write(
        bad_schema_dir.join("plugin.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": "bad-semantic-pack",
            "name": "Broken Pack",
            "version": "1.0.0",
            "kind": "semantic_pack",
            "enabled": true,
            "config": { "rules": "not_an_array" }
        }))
        .unwrap(),
    )
    .unwrap();

    let mismatch_dir = tmp.join("folder-a");
    fs::create_dir_all(&mismatch_dir).unwrap();
    fs::write(
        mismatch_dir.join("plugin.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": "different-id",
            "name": "Mismatch",
            "version": "1.0.0",
            "kind": "rig_preset",
            "enabled": true,
            "config": {}
        }))
        .unwrap(),
    )
    .unwrap();

    let mut host = RigPluginHost::new(&tmp);
    let report = host.reload().unwrap();
    assert!(
        report.errors.len() >= 2,
        "broken schema & mismatched id must be reported in errors, got: {:?}",
        report.errors
    );
    assert!(host.get("bad-semantic-pack").is_none());
    assert!(host.get("different-id").is_none());

    let bat_err = host
        .run_exporter("evil-bat-exporter", &rig, tmp.join("bat.out"))
        .unwrap_err();
    assert!(
        bat_err.to_string().contains("forbidden") || bat_err.to_string().contains(".exe"),
        "expected .bat rejection error, got: {bat_err}"
    );

    // 3. >16 KiB stdout/stderr 并行排空零死锁验证 + run_loaded_exporter 独立无锁执行验证
    let runtime_choice: Option<(&str, &str, &str)> = if Command::new("python")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        Some((
            "python",
            "flood.py",
            "import sys\nsys.stdout.write('A' * 96000 + 'TAIL_OK')\nsys.stdout.flush()\nsys.stderr.write('E' * 32000)\nsys.stderr.flush()\nwith open(sys.argv[2], 'wb') as f:\n    f.write(b'{\"ok\":true}')\n",
        ))
    } else if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        Some((
            "node",
            "flood.js",
            "const fs = require('fs');\nprocess.stdout.write('A'.repeat(96000) + 'TAIL_OK');\nprocess.stderr.write('E'.repeat(32000));\nfs.writeFileSync(process.argv[3], '{\"ok\":true}');\n",
        ))
    } else {
        None
    };

    if let Some((prog, script_name, script_body)) = runtime_choice {
        let flood_dir = tmp.join("flood-exporter");
        fs::create_dir_all(&flood_dir).unwrap();
        fs::write(flood_dir.join(script_name), script_body).unwrap();
        fs::write(
            flood_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "id": "flood-exporter",
                "name": "Flood Stdout Test",
                "version": "1.0.0",
                "kind": "exporter",
                "enabled": true,
                "command": {
                    "program": prog,
                    "args": [script_name, "{input}", "{output}"],
                    "timeout_secs": 10
                }
            }))
            .unwrap(),
        )
        .unwrap();

        host.reload().unwrap();
        let loaded_clone = host.get("flood-exporter").expect("flood plugin loaded").clone();
        let flood_out = tmp.join("flood_result.json");
        // 通过无锁独立入口 run_loaded_exporter 直接执行
        let outcome = run_loaded_exporter(&loaded_clone, host.plugins_dir(), &rig, &flood_out)
            .expect("96 KiB stdout + 32 KiB stderr must complete without pipe deadlock");
        assert!(outcome.bytes_written > 0);
        assert!(flood_out.exists());

        // 运行时拒绝非白名单扩展名脚本 (.txt)
        let bad_ext_dir = tmp.join("bad-ext-exporter");
        fs::create_dir_all(&bad_ext_dir).unwrap();
        fs::write(bad_ext_dir.join("script.txt"), "print('no')").unwrap();
        fs::write(
            bad_ext_dir.join("plugin.json"),
            serde_json::to_vec_pretty(&serde_json::json!({
                "id": "bad-ext-exporter",
                "name": "Bad Ext",
                "version": "1.0.0",
                "kind": "exporter",
                "enabled": true,
                "command": {
                    "program": prog,
                    "args": ["script.txt", "{input}", "{output}"],
                    "timeout_secs": 5
                }
            }))
            .unwrap(),
        )
        .unwrap();
        host.reload().unwrap();
        assert!(
            host.run_exporter("bad-ext-exporter", &rig, tmp.join("bad_ext.out"))
                .is_err()
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn test_ir_validate_out_of_bounds_indices_nan_clamp_and_raster_defense() {
    // 1. ParameterDef::clamp 抵御 NaN / ±Inf
    let pdef = ParameterDef::new("ParamAngleX", "Angle X", -30.0, 2.5, 30.0, "Head");
    assert_eq!(pdef.clamp(f32::NAN), 2.5);
    assert_eq!(pdef.clamp(f32::INFINITY), 2.5);
    assert_eq!(pdef.clamp(f32::NEG_INFINITY), 2.5);

    // 2. 越界 indices：doc.validate() 与容器加载均拦截；直接喂给软光栅亦不 panic
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let mut rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    assert!(rig.validate().is_ok());

    let orig_len = rig.meshes[0].positions.len();
    rig.meshes[0].indices.extend_from_slice(&[0, 1, (orig_len + 500) as u32]);
    assert!(rig.validate().is_err(), "out-of-bounds mesh index must fail validate()");

    let packed = write_soulrig_bytes(&rig).unwrap();
    assert!(
        read_soulrig_bytes(&packed).is_err(),
        "container loader must reject document failing validate()"
    );

    // 软光栅安全防御越界索引与超大尺寸
    let raster = CpuRasterizer::from_document(&rig).unwrap();
    let eval = RigRuntime::from_document(&rig).evaluate(&rig, vec![]);
    let rendered = raster.render_rgba(&rig, &eval, 64, 80, None);
    assert!(rendered.is_ok(), "CPU rasterizer must skip out-of-bounds triangles safely");
    assert!(
        raster
            .render_rgba(&rig, &eval, MAX_RASTER_DIM + 1, 64, None)
            .is_err()
    );
    assert!(
        export_preview_gif(&rig, MotionPreset::IdleBreath, MAX_GIF_DIM + 1, 64, 4, 60).is_err()
    );

    #[cfg(feature = "gl-renderer")]
    {
        let mut clean = Vec::new();
        studio_rig::gl_renderer::sanitize_mesh_triangle_indices(
            &[0, 1, 2, 0, 999, 2, 2, 1, 0],
            3,
            &mut clean,
        );
        assert_eq!(clean, vec![0, 1, 2, 2, 1, 0]);
    }
}

#[test]
fn test_autorig_layer_overrides_propagate_to_masks_and_visibility() {
    let solid_40 = vec![255u8; 40 * 40 * 4];
    let layers = vec![
        PsdLayer {
            name: "Layer_A".into(),
            folder_path: vec![],
            left: 280,
            top: 220,
            width: 40,
            height: 40,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: Some(101),
            rgba: solid_40.clone(),
        },
        PsdLayer {
            name: "Layer_B".into(),
            folder_path: vec![],
            left: 285,
            top: 225,
            width: 40,
            height: 40,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: Some(102),
            rgba: solid_40.clone(),
        },
        PsdLayer {
            name: "Layer_C".into(),
            folder_path: vec![],
            left: 236,
            top: 310,
            width: 40,
            height: 40,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: Some(103),
            rgba: solid_40.clone(),
        },
        PsdLayer {
            name: "Layer_D".into(),
            folder_path: vec![],
            left: 236,
            top: 312,
            width: 40,
            height: 40,
            opacity: 255,
            visible: true,
            clipping: false,
            blend_mode: BlendMode::Normal,
            raw_blend_key: *b"norm",
            layer_id: Some(104),
            rgba: solid_40,
        },
    ];

    let mut overrides = HashMap::new();
    overrides.insert(
        "Layer_A".to_string(),
        LayerSemanticOverride {
            semantic: Some(SemanticPart::EyeWhite),
            side: Some(BodySide::Left),
            visible: None,
        },
    );
    overrides.insert(
        "102".to_string(), // 通过 PSD layer_id 覆盖
        LayerSemanticOverride {
            semantic: Some(SemanticPart::EyeIris),
            side: Some(BodySide::Left),
            visible: None,
        },
    );
    overrides.insert(
        "mesh_03".to_string(), // 通过 mesh_id 覆盖
        LayerSemanticOverride {
            semantic: Some(SemanticPart::MouthInterior),
            side: None,
            visible: None,
        },
    );
    overrides.insert(
        "Layer_D".to_string(),
        LayerSemanticOverride {
            semantic: Some(SemanticPart::Teeth),
            side: None,
            visible: Some(false),
        },
    );

    let opts = AutoRigOptions {
        layer_overrides: overrides,
        ..Default::default()
    };
    let rig = auto_rig_from_layers(&layers, 512, 640, &opts, None).expect("auto rig with overrides");

    let m_a = rig.meshes.iter().find(|m| m.name == "Layer_A").unwrap();
    let m_b = rig.meshes.iter().find(|m| m.name == "Layer_B").unwrap();
    let m_c = rig.meshes.iter().find(|m| m.name == "Layer_C").unwrap();
    let m_d = rig.meshes.iter().find(|m| m.name == "Layer_D").unwrap();

    assert_eq!(m_a.semantic, SemanticPart::EyeWhiteLeft);
    assert_eq!(m_b.semantic, SemanticPart::EyeIrisLeft);
    assert_eq!(m_c.semantic, SemanticPart::MouthInterior);
    assert_eq!(m_d.semantic, SemanticPart::Teeth);

    // 验证手工覆盖直通 Deformer 挂载与自动遮罩绑定
    assert_eq!(m_b.parent_deformer_id.as_deref(), Some("def_eye_gaze"));
    assert_eq!(m_b.mask_meshes, vec![m_a.id.clone()]);
    assert_eq!(m_d.mask_meshes, vec![m_c.id.clone()]);
    assert!(!m_d.visible);
    assert!(!rig.layers[3].visible);
}

#[test]
fn test_decompose_single_image_transparent_and_opaque_bg_full_pipeline() {
    // 1. 生成单张透明底与纯色不透明底测试角色单图
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rest = RigRuntime::from_document(&demo_rig).evaluate(&demo_rig, vec![]);
    let transparent_png = render_frame_png(&demo_rig, &rest, 384, 480, None).unwrap();
    let opaque_png = render_frame_png(&demo_rig, &rest, 384, 480, Some([225, 240, 232, 255])).unwrap();

    // 2. 透明底单图拆层
    let opts = DecomposeOptions {
        project_name: "Demo Single PNG".into(),
        mode: DecomposeMode::LocalFast,
        target_max_dim: 512,
        manual_landmarks: None,
        preset_id: None,
        ..Default::default()
    };
    let out_tr = decompose_image_with_inpaint(&transparent_png, &CloudInpaintSet::default(), &opts, None)
        .expect("decompose transparent single image");
    assert!(out_tr.report.had_transparent_bg);
    assert!(
        out_tr.psd_doc.layers.len() >= 16,
        "expected >= 16 decomposed layers, got {}",
        out_tr.psd_doc.layers.len()
    );
    assert!(out_tr.rig_doc.validate().is_ok());

    // 校验所有拆出图层 100% 语义命中（零 Unknown）
    let sem_matches = classify_layers(&out_tr.psd_doc.layers, out_tr.psd_doc.width, &[]);
    for (layer, m) in out_tr.psd_doc.layers.iter().zip(sem_matches.iter()) {
        assert!(
            m.part.is_known(),
            "decomposed layer '{}' classified as Unknown",
            layer.name
        );
    }

    // 校验左右眼独立 mask_meshes 与单眼 Wink 独立性
    let ew_l = out_tr.rig_doc.meshes.iter().find(|m| m.semantic == SemanticPart::EyeWhiteLeft).unwrap();
    let ew_r = out_tr.rig_doc.meshes.iter().find(|m| m.semantic == SemanticPart::EyeWhiteRight).unwrap();
    let iris_l = out_tr.rig_doc.meshes.iter().find(|m| m.semantic == SemanticPart::EyeIrisLeft).unwrap();
    let iris_r = out_tr.rig_doc.meshes.iter().find(|m| m.semantic == SemanticPart::EyeIrisRight).unwrap();
    assert_eq!(iris_l.mask_meshes, vec![ew_l.id.clone()]);
    assert_eq!(iris_r.mask_meshes, vec![ew_r.id.clone()]);

    let mut rt = RigRuntime::from_document(&out_tr.rig_doc);
    let f_default = rt.evaluate(&out_tr.rig_doc, vec![]);
    let mouth_default = f_default.meshes.iter().find(|m| m.name == "口腔").unwrap();
    assert!(
        mouth_default.opacity <= 0.01,
        "mouth interior should be hidden at default ParamMouthOpenY=0, got {}",
        mouth_default.opacity
    );

    // 左眼 Wink + 张嘴
    rt.set_param(&out_tr.rig_doc, PARAM_EYE_L_OPEN, 0.0);
    rt.set_param(&out_tr.rig_doc, PARAM_MOUTH_OPEN_Y, 1.0);
    let f_wink = rt.evaluate(&out_tr.rig_doc, vec![]);
    let m_ew_l = f_wink.meshes.iter().find(|m| m.mesh_id == ew_l.id).unwrap();
    let m_ew_r = f_wink.meshes.iter().find(|m| m.mesh_id == ew_r.id).unwrap();
    assert!(m_ew_l.opacity < 0.05, "left eye white should fade on wink");
    assert!(m_ew_r.opacity > 0.95, "right eye white should remain open on left-eye wink");
    let mouth_open = f_wink.meshes.iter().find(|m| m.name == "口腔").unwrap();
    let teeth_open = f_wink.meshes.iter().find(|m| m.name == "牙齿").unwrap();
    let tongue_open = f_wink.meshes.iter().find(|m| m.name == "舌头").unwrap();
    assert!(mouth_open.opacity > 0.95);
    assert!(teeth_open.opacity > 0.95);
    assert!(tongue_open.opacity > 0.95);

    // 默认态重建保真度检查（与原画对比前景区域 PSNR >= 20 dB，无错位重影）
    let orig_img = image::load_from_memory(&transparent_png).unwrap().to_rgba8();
    let recon_rgba = render_frame_rgba(&out_tr.rig_doc, &f_default, 384, 480).unwrap();
    let mut mse_sum = 0.0f64;
    let mut mse_cnt = 0usize;
    for (op, rp) in orig_img.as_raw().chunks_exact(4).zip(recon_rgba.chunks_exact(4)) {
        if op[3] > 200 {
            for c in 0..3 {
                let d = (op[c] as f64) - (rp[c] as f64);
                mse_sum += d * d;
            }
            mse_cnt += 3;
        }
    }
    let mse = (mse_sum / mse_cnt.max(1) as f64).max(1e-6);
    let psnr = 10.0 * ((255.0 * 255.0) / mse).log10();
    assert!(
        psnr >= 20.0,
        "default pose reconstruction fidelity too low: PSNR={psnr:.2} dB (MSE={mse:.1})"
    );

    // 导出的标准 PSD 可无损复读
    let reparsed = read_psd(&out_tr.psd_bytes).expect("re-read decomposed PSD");
    assert_eq!(reparsed.layers.len(), out_tr.psd_doc.layers.len());

    // 3. 纯色不透明底单图自动 Lab 去背 + 拆层
    let out_op = decompose_image_with_inpaint(&opaque_png, &CloudInpaintSet::default(), &opts, None)
        .expect("decompose opaque-background image");
    assert!(!out_op.report.had_transparent_bg);
    assert!(out_op.psd_doc.layers.len() >= 16);
    assert!(out_op.rig_doc.validate().is_ok());
}

#[test]
fn test_decompose_cloud_alignment_subpixel_recovery_and_noise_rejection() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rest = RigRuntime::from_document(&demo_rig).evaluate(&demo_rig, vec![]);
    let png = render_frame_png(&demo_rig, &rest, 384, 480, None).unwrap();

    let (std_png, _, _, _, lm) = prepare_standardized_source(&png, 512).unwrap();
    let src_img = image::load_from_memory(&std_png).unwrap().to_rgba8();

    // 模拟带 (dx=+7.0, dy=-5.0, scale=1.03) 漂移的云端补全图
    let shifted = apply_rigid_transform_for_test(&src_img, 7.0, -5.0, 1.03);
    let (aligned_opt, rep) = align_auxiliary_to_source(&src_img, &shifted, &lm, "face_clean");
    assert_eq!(rep.source, "cloud_aligned", "report: {:?}", rep);
    assert!(aligned_opt.is_some());
    assert!(
        rep.ncc_score > 0.70,
        "expected strong alignment NCC > 0.70, got {}",
        rep.ncc_score
    );
    assert!(
        (rep.dx - 7.0).abs() < 1.5,
        "dx recovery error too large: got {}, expected 7.0",
        rep.dx
    );
    assert!(
        (rep.dy - (-5.0)).abs() < 1.5,
        "dy recovery error too large: got {}, expected -5.0",
        rep.dy
    );
    assert!(
        (rep.scale - 1.03).abs() < 0.015,
        "scale recovery error too large: got {}, expected 1.03",
        rep.scale
    );

    // 纯伪随机噪声错构图必须触发 cloud_rejected_fallback 拒绝重影
    let (w, h) = src_img.dimensions();
    let mut noise = image::RgbaImage::new(w, h);
    let mut seed = 0xDEADBEEF_u64;
    for px in noise.as_mut().chunks_exact_mut(4) {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        px[0] = (seed >> 24) as u8;
        px[1] = (seed >> 32) as u8;
        px[2] = (seed >> 40) as u8;
        px[3] = 255;
    }
    let (rej_opt, rej_rep) = align_auxiliary_to_source(&src_img, &noise, &lm, "face_clean");
    assert!(rej_opt.is_none(), "random noise cloud image must be rejected");
    assert_eq!(rej_rep.source, "cloud_rejected_fallback");
    assert!(rej_rep.ncc_score < 0.25);
}

#[test]
fn test_decompose_real_portrait_base_png_end_to_end() {
    let real_path = std::env::var("SOULRIG_TEST_PORTRAIT")
        .ok()
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../src/web/avatars/default/base.png");
            p.is_file().then_some(p)
        });
    let Some(real_path) = real_path else {
        return;
    };
    let bytes = fs::read(&real_path).expect("read real portrait base.png");
    let (_std_png, w, h, had_tr, lm) =
        prepare_standardized_source(&bytes, 1024).expect("standardize real base.png");
    assert!(had_tr, "real base.png should be detected as transparent background");
    assert!(w <= 1024 && h <= 1024);

    let prompts = build_cloud_inpaint_prompts(&lm);
    assert_eq!(prompts.len(), 4);

    let face_cx = (lm.face_bbox[0] + lm.face_bbox[2]) * 0.5;
    let face_w = lm.face_bbox[2] - lm.face_bbox[0];
    let face_h = lm.face_bbox[3] - lm.face_bbox[1];

    // 打印真机精绘地标实测值（cargo test -- --nocapture 可直接审计）
    eprintln!(
        "[REAL base.png {}x{}] face={:?} r_pupil={:?} l_pupil={:?} mouth={:?} (w={:.1}) neck={:?} shoulder_y={:.1} acc={:?}",
        w, h, lm.face_bbox, lm.right_pupil, lm.left_pupil, lm.mouth_center, lm.mouth_width, lm.neck_box, lm.shoulder_y, lm.accessory_boxes
    );

    // 严苛解剖合理性校验：脸框绝不吞入露肩/躯干、双瞳左右对称、嘴在眼下与下巴之间、检出右上晶蝶发饰
    assert!(
        lm.face_bbox[3] < (h as f32) * 0.40,
        "face chin_y {:.1} must stay in head region (< 40% of height {}), not swallow shoulders/body",
        lm.face_bbox[3],
        h
    );
    let r_dx = (face_cx - lm.right_pupil[0]).abs();
    let l_dx = (lm.left_pupil[0] - face_cx).abs();
    assert!(
        (r_dx - l_dx).abs() < face_w * 0.14,
        "pupils should be horizontally symmetric around face_cx={face_cx:.1}: r={:?}, l={:?}",
        lm.right_pupil,
        lm.left_pupil
    );
    assert!(
        (lm.left_pupil[1] - lm.right_pupil[1]).abs() < face_h * 0.10,
        "pupils should be vertically aligned: r={:?}, l={:?}",
        lm.right_pupil,
        lm.left_pupil
    );
    let eye_mid_y = (lm.left_pupil[1] + lm.right_pupil[1]) * 0.5;
    assert!(
        lm.mouth_center[1] > eye_mid_y && lm.mouth_center[1] < lm.face_bbox[3],
        "mouth {:?} must sit between eyes ({eye_mid_y:.1}) and chin ({:.1})",
        lm.mouth_center,
        lm.face_bbox[3]
    );
    assert!(
        lm.accessory_boxes
            .iter()
            .any(|b| (b[0] + b[2]) * 0.5 > face_cx && b[1] < lm.face_bbox[3]),
        "expected upper-right crystal butterfly accessory detected, got {:?}",
        lm.accessory_boxes
    );

    // 端到端 LocalFast 拆层 + 自动绑定 + 软光栅多姿态零崩溃校验
    let opts = DecomposeOptions {
        project_name: "Real Portrait Base".into(),
        mode: DecomposeMode::LocalFast,
        target_max_dim: 1024,
        manual_landmarks: None,
        preset_id: None,
        ..Default::default()
    };
    let out = decompose_image_with_inpaint(&bytes, &CloudInpaintSet::default(), &opts, None)
        .expect("decompose real portrait base.png");
    assert!(
        out.psd_doc.layers.len() >= 16,
        "expected >= 16 layers on real base.png, got {}",
        out.psd_doc.layers.len()
    );
    assert!(out.rig_doc.validate().is_ok());

    let sample_layer_rgba = |layer: &PsdLayer, gx: i32, gy: i32| -> [u8; 4] {
        let lx = gx - layer.left;
        let ly = gy - layer.top;
        if lx < 0 || ly < 0 || (lx as u32) >= layer.width || (ly as u32) >= layer.height {
            return [0, 0, 0, 0];
        }
        let idx = (ly as usize * layer.width as usize + lx as usize) * 4;
        [
            layer.rgba[idx],
            layer.rgba[idx + 1],
            layer.rgba[idx + 2],
            layer.rgba[idx + 3],
        ]
    };

    // 视觉硬断言 1：layer_face 在左右瞳孔中心处已填平为低饱和偏暖眼皮肤色（绝不残留深紫睁眼瞳孔！）
    let face_layer = out
        .psd_doc
        .layers
        .iter()
        .find(|l| l.name == "脸")
        .expect("decomposed face layer present");
    for (tag, pupil) in [("right_pupil", lm.right_pupil), ("left_pupil", lm.left_pupil)] {
        let px = sample_layer_rgba(face_layer, pupil[0].round() as i32, pupil[1].round() as i32);
        let max_c = (px[0].max(px[1]).max(px[2])) as f32 / 255.0;
        let min_c = (px[0].min(px[1]).min(px[2])) as f32 / 255.0;
        let sat = if max_c > 1e-5 { (max_c - min_c) / max_c } else { 0.0 };
        eprintln!(
            "[VISUAL CHECK face@{tag} ({:.0},{:.0})] RGBA={px:?} sat={sat:.3} val={max_c:.3}",
            pupil[0], pupil[1]
        );
        assert!(
            px[3] > 200,
            "face layer at {tag} must be opaque eyelid skin, got RGBA={px:?}"
        );
        assert!(
            sat < 0.28 && max_c > 0.75 && px[0] >= px[1] && px[0] > px[2],
            "face layer at {tag} must be smooth warm low-saturation eyelid skin (not open purple pupil), got RGBA={px:?}, sat={sat:.3}, val={max_c:.3}"
        );
    }

    // 视觉硬断言 2：layer_body 完整保留躯干与服装核心区（中轴胸口/腰腹/裙摆均 alpha > 200，且非透明覆盖充分不穿洞）
    let body_layer = out
        .psd_doc
        .layers
        .iter()
        .find(|l| l.name == "躯干")
        .expect("decomposed body layer present");
    let torso_probes = [
        (
            "chest_center",
            face_cx.round() as i32,
            (lm.shoulder_y + face_h * 0.9).round() as i32,
        ),
        (
            "mid_torso",
            face_cx.round() as i32,
            (lm.shoulder_y + face_h * 1.8).round() as i32,
        ),
        (
            "lower_torso",
            face_cx.round() as i32,
            (lm.shoulder_y + face_h * 2.6).round() as i32,
        ),
    ];
    for (tag, sx, sy) in torso_probes {
        let px = sample_layer_rgba(body_layer, sx, sy);
        eprintln!("[VISUAL CHECK body@{tag} ({sx},{sy})] RGBA={px:?}");
        assert!(
            px[3] > 200,
            "body layer must retain solid torso/garment at {tag} ({sx},{sy}), got RGBA={px:?}"
        );
    }
    let opaque_body_pixels = body_layer.rgba.chunks_exact(4).filter(|p| p[3] > 200).count();
    assert!(
        opaque_body_pixels > 25_000,
        "body layer must retain substantial opaque silhouette, got {opaque_body_pixels} px"
    );

    // 视觉硬断言 3：HybridCloud 模式传入含睁眼原画的 face_clean 时，layer_face 眼眶同样已填平为纯净眼皮肤色
    let cloud_out = decompose_image_with_inpaint(
        &bytes,
        &CloudInpaintSet {
            face_clean: Some(bytes.clone()),
            hair_back_clean: Some(bytes.clone()),
            ..Default::default()
        },
        &DecomposeOptions {
            project_name: "Real Portrait Base Cloud".into(),
            mode: DecomposeMode::HybridCloud,
            target_max_dim: 1024,
            manual_landmarks: Some(lm.clone()),
            preset_id: None,
            ..Default::default()
        },
        None,
    )
    .expect("decompose real portrait base.png in HybridCloud mode");
    let cloud_face = cloud_out
        .psd_doc
        .layers
        .iter()
        .find(|l| l.name == "脸")
        .expect("cloud face layer present");
    for (tag, pupil) in [("right_pupil", lm.right_pupil), ("left_pupil", lm.left_pupil)] {
        let px = sample_layer_rgba(cloud_face, pupil[0].round() as i32, pupil[1].round() as i32);
        let max_c = (px[0].max(px[1]).max(px[2])) as f32 / 255.0;
        let min_c = (px[0].min(px[1]).min(px[2])) as f32 / 255.0;
        let sat = if max_c > 1e-5 { (max_c - min_c) / max_c } else { 0.0 };
        assert!(
            px[3] > 200 && sat < 0.28 && max_c > 0.75 && px[0] >= px[1] && px[0] > px[2],
            "HybridCloud face layer at {tag} must also fill eyelid skin cleanly, got RGBA={px:?}, sat={sat:.3}"
        );
    }

    let mut rt = RigRuntime::from_document(&out.rig_doc);
    let f_rest = rt.evaluate(&out.rig_doc, vec![]);
    let raster = CpuRasterizer::from_document(&out.rig_doc).unwrap();
    let img_rest = raster.render_rgba(&out.rig_doc, &f_rest, 384, 504, None).unwrap();
    assert!(img_rest.chunks_exact(4).filter(|p| p[3] > 20).count() > 20_000);

    rt.set_param(&out.rig_doc, PARAM_ANGLE_X, 24.0);
    rt.set_param(&out.rig_doc, PARAM_EYE_L_OPEN, 0.0);
    rt.set_param(&out.rig_doc, PARAM_MOUTH_OPEN_Y, 0.85);
    let f_pose = rt.evaluate(&out.rig_doc, vec![]);
    let img_pose = raster.render_rgba(&out.rig_doc, &f_pose, 384, 504, None).unwrap();
    assert_ne!(img_rest, img_pose);
}

fn encode_test_png(img: &image::RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    let enc = image::codecs::png::PngEncoder::new(Cursor::new(&mut out));
    image::ImageEncoder::write_image(
        enc,
        img.as_raw(),
        img.width(),
        img.height(),
        image::ColorType::Rgba8.into(),
    )
    .expect("encode test png");
    out
}

#[test]
fn test_decompose_closeup_chin_at_bottom_and_256px_tiny_face_no_panic() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rest = RigRuntime::from_document(&demo_rig).evaluate(&demo_rig, vec![]);
    let full_rgba = render_frame_rgba(&demo_rig, &rest, 512, 640).unwrap();
    let full_img = image::RgbaImage::from_raw(512, 640, full_rgba).unwrap();

    // 1. 大头特写裁剪图：下巴紧贴画布最底行（Demo 下巴位于 y ≈ 378）
    let closeup = image::imageops::crop_imm(&full_img, 100, 60, 312, 320).to_image();
    let closeup_png = encode_test_png(&closeup);
    let (_std_c, cw, ch, _, lm_closeup) =
        prepare_standardized_source(&closeup_png, 512).expect("closeup standardize must not panic");
    assert_eq!((cw, ch), (312, 320));
    assert!(lm_closeup.validate().is_ok());

    let out_closeup = decompose_image_with_inpaint(
        &closeup_png,
        &CloudInpaintSet::default(),
        &DecomposeOptions {
            project_name: "Closeup Chin Bottom".into(),
            mode: DecomposeMode::LocalFast,
            target_max_dim: 512,
            ..Default::default()
        },
        None,
    )
    .expect("closeup decompose must not panic");
    assert!(out_closeup.rig_doc.validate().is_ok());
    assert!(out_closeup.psd_doc.layers.len() >= 12);

    // 2. 256px 全身小脸（将角色缩至 64x80 置于 256x256 画布中，确保 face_w < 38px，触发原 bw∈[16,23]/mouth_width 边界）
    let mut tiny_canvas = image::RgbaImage::from_pixel(256, 256, image::Rgba([0, 0, 0, 0]));
    let small_char = image::imageops::resize(&full_img, 76, 95, image::imageops::FilterType::Lanczos3);
    image::imageops::overlay(&mut tiny_canvas, &small_char, 90, 20);
    // 在角色下方补画一段简约深色全身下摆，模拟真实全身小脸构图
    for y in 115..248 {
        for x in 108..148 {
            tiny_canvas.put_pixel(x, y, image::Rgba([38, 42, 68, 255]));
        }
    }
    let tiny_png = encode_test_png(&tiny_canvas);
    let (_std_t, tw, th, _, lm_tiny) =
        prepare_standardized_source(&tiny_png, 256).expect("256px tiny face standardize must not panic");
    assert_eq!((tw, th), (256, 256));
    assert!(lm_tiny.validate().is_ok());
    let tiny_face_w = lm_tiny.face_bbox[2] - lm_tiny.face_bbox[0];
    assert!(
        tiny_face_w < 38.0,
        "test fixture must exercise tiny face (< 38px), got face_w={tiny_face_w:.1}"
    );

    let out_tiny = decompose_image_with_inpaint(
        &tiny_png,
        &CloudInpaintSet::default(),
        &DecomposeOptions {
            project_name: "Tiny 256px Fullbody".into(),
            mode: DecomposeMode::LocalFast,
            target_max_dim: 256,
            ..Default::default()
        },
        None,
    )
    .expect("256px tiny face decompose must not panic");
    assert!(out_tiny.rig_doc.validate().is_ok());
    assert!(out_tiny.psd_doc.layers.len() >= 12);

    // 3. 零尺寸 / 1x1 图像传入公开配准 API 必须安全拒收，不得整数下溢 panic
    let zero_img = image::RgbaImage::new(0, 0);
    let one_img = image::RgbaImage::new(1, 1);
    let (res0, rep0) = align_auxiliary_to_source(&zero_img, &tiny_canvas, &lm_tiny, "face_clean");
    assert!(res0.is_none());
    assert_eq!(rep0.source, "cloud_rejected_fallback");
    let (res1, rep1) = align_auxiliary_to_source(&tiny_canvas, &one_img, &lm_tiny, "face_clean");
    assert!(res1.is_none());
    assert_eq!(rep1.source, "cloud_rejected_fallback");
}

#[test]
fn test_decompose_opaque_white_hair_back_clean_no_solid_box_and_options_passthrough() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rest = RigRuntime::from_document(&demo_rig).evaluate(&demo_rig, vec![]);
    let transparent_png = render_frame_png(&demo_rig, &rest, 384, 480, None).unwrap();
    let opaque_white_png =
        render_frame_png(&demo_rig, &rest, 384, 480, Some([255, 255, 255, 255])).unwrap();

    // Stage 1 标准化，再以 source_already_standardized=true 走 Stage 3，验证不重复去背
    let (std_png, w, h, had_tr, lm) = prepare_standardized_source(&transparent_png, 512).unwrap();
    assert!(had_tr);
    let src_img = image::load_from_memory(&std_png).unwrap().to_rgba8();

    let cloud = CloudInpaintSet {
        hair_back_clean: Some(opaque_white_png.clone()),
        ..Default::default()
    };
    let opts = DecomposeOptions {
        project_name: "Cloud Opaque HairBack".into(),
        mode: DecomposeMode::HybridCloud,
        target_max_dim: 512,
        manual_landmarks: Some(lm.clone()),
        preset_id: None,
        source_already_standardized: true,
        min_align_ncc: 0.25,
    };
    let out = decompose_image_with_inpaint(&std_png, &cloud, &opts, None)
        .expect("decompose with opaque white hair_back_clean");
    let hb_rep = out
        .report
        .aux_reports
        .iter()
        .find(|r| r.slot == "hair_back_clean")
        .expect("hair_back_clean report");
    assert_eq!(
        hb_rep.source, "cloud_aligned",
        "opaque white cloud hair_back_clean must align to actually test H1 path: {:?}",
        hb_rep
    );

    // 还原“后发”图层到全画布坐标，检查远离原画前景的透明画布背景区不得写入实心白色方块！
    let hair_back_layer = out
        .psd_doc
        .layers
        .iter()
        .find(|l| l.name == "后发")
        .expect("hair_back layer present");
    let mut hb_canvas = vec![0u8; (w as usize) * (h as usize) * 4];
    for ly in 0..hair_back_layer.height as usize {
        let gy = hair_back_layer.top as isize + ly as isize;
        if gy < 0 || gy >= h as isize {
            continue;
        }
        for lx in 0..hair_back_layer.width as usize {
            let gx = hair_back_layer.left as isize + lx as isize;
            if gx < 0 || gx >= w as isize {
                continue;
            }
            let sp = (ly * hair_back_layer.width as usize + lx) * 4;
            let dp = (gy as usize * w as usize + gx as usize) * 4;
            hb_canvas[dp..dp + 4].copy_from_slice(&hair_back_layer.rgba[sp..sp + 4]);
        }
    }

    // 遍历原画完全透明且距任何前景像素 > 6px 的区域（含头侧与肩侧原 ROI 覆盖带）
    let src_raw = src_img.as_raw();
    let mut leaked_bg_pixels = 0usize;
    let mut checked_bg_pixels = 0usize;
    let fb = lm.face_bbox;
    let fw = fb[2] - fb[0];
    let fh = fb[3] - fb[1];
    let roi_x0 = (fb[0] - fw * 0.35).floor().max(0.0) as usize;
    let roi_x1 = (fb[2] + fw * 0.35).ceil().min(w as f32) as usize;
    let roi_y0 = (lm.head_bbox[1] + fh * 0.06).floor().max(0.0) as usize;
    let roi_y1 = (lm.shoulder_y + fh * 0.55).ceil().min(h as f32) as usize;

    for y in roi_y0..roi_y1 {
        for x in roi_x0..roi_x1 {
            // 仅检查距离原画前景至少 7px 之外的纯透明背景点
            let mut near_fg = false;
            'nbr: for dy in -6i32..=6 {
                let ny = y as i32 + dy;
                if ny < 0 || ny >= h as i32 {
                    continue;
                }
                for dx in -6i32..=6 {
                    let nx = x as i32 + dx;
                    if nx < 0 || nx >= w as i32 {
                        continue;
                    }
                    if src_raw[((ny as usize) * (w as usize) + (nx as usize)) * 4 + 3] >= 16 {
                        near_fg = true;
                        break 'nbr;
                    }
                }
            }
            if !near_fg {
                checked_bg_pixels += 1;
                if hb_canvas[(y * w as usize + x) * 4 + 3] > 0 {
                    leaked_bg_pixels += 1;
                }
            }
        }
    }
    assert!(
        checked_bg_pixels > 50,
        "expected transparent canvas background inside hair_back ROI to verify H1"
    );
    assert_eq!(
        leaked_bg_pixels, 0,
        "opaque cloud hair_back_clean must not write solid box into transparent canvas background ({leaked_bg_pixels}/{checked_bg_pixels} leaked)"
    );

    // 验证 M4：即使云端 face_clean 抹平了嘴部线条，下脸非发区仍必须 100% 回填原画闭嘴微笑线，
    // 且脸内暗色嘴线绝不漏进“后发”图层产生转头暗影拖影！
    let mut wiped_face_clean = src_img.clone();
    let mcx = lm.mouth_center[0].round() as i32;
    let mcy = lm.mouth_center[1].round() as i32;
    let mut orig_darkest_mouth_px: Option<(usize, usize, u8)> = None;
    for dy in -6i32..=6 {
        for dx in -12i32..=12 {
            let x = (mcx + dx).clamp(0, w as i32 - 1) as usize;
            let y = (mcy + dy).clamp(0, h as i32 - 1) as usize;
            let p = src_img.get_pixel(x as u32, y as u32);
            if p[3] > 200 {
                let lum = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) as u8;
                if orig_darkest_mouth_px.is_none_or(|(_, _, best_l)| lum < best_l) {
                    orig_darkest_mouth_px = Some((x, y, lum));
                }
                // 将云端 face_clean 的嘴部强行刷成纯亮肤色
                wiped_face_clean.put_pixel(x as u32, y as u32, image::Rgba([252, 232, 224, 255]));
            }
        }
    }
    let wiped_face_png = encode_test_png(&wiped_face_clean);
    let out_m4 = decompose_image_with_inpaint(
        &std_png,
        &CloudInpaintSet {
            face_clean: Some(wiped_face_png),
            ..Default::default()
        },
        &opts,
        None,
    )
    .expect("decompose with wiped cloud face_clean");
    let fc_m4_rep = out_m4
        .report
        .aux_reports
        .iter()
        .find(|r| r.slot == "face_clean")
        .unwrap();
    assert_eq!(fc_m4_rep.source, "cloud_aligned");
    if let Some((mx, my, orig_lum)) = orig_darkest_mouth_px {
        // 确认原画闭嘴线像素保留在“脸”层
        let face_layer = out_m4.psd_doc.layers.iter().find(|l| l.name == "脸").unwrap();
        let lx = mx as i32 - face_layer.left;
        let ly = my as i32 - face_layer.top;
        assert!(
            lx >= 0 && ly >= 0 && (lx as u32) < face_layer.width && (ly as u32) < face_layer.height,
            "mouth pixel ({mx},{my}) must fall inside decomposed face layer"
        );
        let fp = (ly as usize * face_layer.width as usize + lx as usize) * 4;
        let face_lum = (0.299 * face_layer.rgba[fp] as f32
            + 0.587 * face_layer.rgba[fp + 1] as f32
            + 0.114 * face_layer.rgba[fp + 2] as f32) as u8;
        assert!(
            (face_lum as i32 - orig_lum as i32).abs() <= 4,
            "cloud face_clean branch must preserve source mouth line (orig_lum={orig_lum}, face_lum={face_lum})"
        );
        // 确认该暗色嘴线没有把深玫瑰嘴色漏进“后发”层（后发在此处应为纯柔和背影发色或透明，绝非嘴色原像素）
        let hb_layer = out_m4.psd_doc.layers.iter().find(|l| l.name == "后发").unwrap();
        let hlx = mx as i32 - hb_layer.left;
        let hly = my as i32 - hb_layer.top;
        if hlx >= 0 && hly >= 0 && (hlx as u32) < hb_layer.width && (hly as u32) < hb_layer.height {
            let hp = (hly as usize * hb_layer.width as usize + hlx as usize) * 4;
            let src_p = src_img.get_pixel(mx as u32, my as u32);
            if hb_layer.rgba[hp + 3] > 0 {
                let same_as_mouth_px = (hb_layer.rgba[hp] as i32 - src_p[0] as i32).abs() <= 3
                    && (hb_layer.rgba[hp + 1] as i32 - src_p[1] as i32).abs() <= 3
                    && (hb_layer.rgba[hp + 2] as i32 - src_p[2] as i32).abs() <= 3;
                assert!(
                    !same_as_mouth_px,
                    "dark mouth line pixel {:?} must not leak into hair_back layer",
                    src_p
                );
            }
        }
    }

    // 验证 DecomposeOptions.min_align_ncc 真实透传生效：对偏移辅助图设 0.999 阈值必须拒收
    let shifted = apply_rigid_transform_for_test(&src_img, 4.0, -3.0, 1.02);
    let shifted_png = encode_test_png(&shifted);
    let strict_opts = DecomposeOptions {
        project_name: "Strict NCC".into(),
        mode: DecomposeMode::HybridCloud,
        target_max_dim: 512,
        manual_landmarks: Some(lm),
        preset_id: None,
        source_already_standardized: true,
        min_align_ncc: 0.999,
    };
    let out_strict = decompose_image_with_inpaint(
        &std_png,
        &CloudInpaintSet {
            face_clean: Some(shifted_png),
            ..Default::default()
        },
        &strict_opts,
        None,
    )
    .expect("strict min_align_ncc decompose");
    let fc_rep = out_strict
        .report
        .aux_reports
        .iter()
        .find(|r| r.slot == "face_clean")
        .unwrap();
    assert_eq!(
        fc_rep.source, "cloud_rejected_fallback",
        "min_align_ncc=0.999 must reject slightly warped cloud image, got {:?}",
        fc_rep
    );
}

#[test]
fn test_autorig_demo_mouth_visible_mouth_lip_stays_visible_and_decomposed_mouth_hides_when_closed() {
    // 1. 内置 16 层 Demo 角色在默认态 ParamMouthOpenY = 0.0 嘴部仍可见（非无嘴）
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rt_demo = RigRuntime::from_document(&demo_rig);
    let f_demo = rt_demo.evaluate(&demo_rig, vec![]);
    let demo_mouth = f_demo.meshes.iter().find(|m| m.name == "口腔").unwrap();
    assert!(
        demo_mouth.opacity >= 0.75,
        "demo character mouth must stay visible at default ParamMouthOpenY=0, got opacity={}",
        demo_mouth.opacity
    );

    // 渲染对比：开启口腔 vs 隐藏口腔，验证默认态嘴部像素真实存在差异
    let rendered_with_mouth = render_frame_rgba(&demo_rig, &f_demo, 512, 640).unwrap();
    let mut no_mouth_rig = demo_rig.clone();
    if let Some(m) = no_mouth_rig.meshes.iter_mut().find(|m| m.name == "口腔") {
        m.visible = false;
    }
    let f_no_mouth = RigRuntime::from_document(&no_mouth_rig).evaluate(&no_mouth_rig, vec![]);
    let rendered_without_mouth = render_frame_rgba(&no_mouth_rig, &f_no_mouth, 512, 640).unwrap();
    let mouth_region_diffs = (308..342usize)
        .flat_map(|y| (225..287usize).map(move |x| (y * 512 + x) * 4))
        .filter(|&p| rendered_with_mouth[p..p + 3] != rendered_without_mouth[p..p + 3])
        .count();
    assert!(
        mouth_region_diffs >= 20,
        "demo character default pose must visibly render mouth pixels, got only {mouth_region_diffs} diff pixels"
    );

    // 2. SemanticPart::MouthLip 即使开启 hide_mouth_interior_when_closed=true 也绝不在闭嘴态被隐没
    let lip_layer = PsdLayer {
        name: "嘴唇".into(),
        folder_path: vec!["头部".into(), "嘴部".into()],
        left: 230,
        top: 318,
        width: 52,
        height: 16,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode: BlendMode::Normal,
        raw_blend_key: *b"norm",
        layer_id: Some(99),
        rgba: vec![210, 96, 118, 255].repeat(52 * 16),
    };
    let mut layers_with_lip = demo_doc.layers.clone();
    layers_with_lip.push(lip_layer);
    let rig_with_lip = auto_rig_from_layers(
        &layers_with_lip,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions {
            hide_mouth_interior_when_closed: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let lip_mesh = rig_with_lip
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::MouthLip)
        .expect("MouthLip mesh");
    assert!(
        lip_mesh.opacity_grid.is_none(),
        "MouthLip must not fade out via opacity_grid at closed mouth"
    );
    let mut rt_lip = RigRuntime::from_document(&rig_with_lip);
    rt_lip.set_param(&rig_with_lip, PARAM_MOUTH_OPEN_Y, 0.0);
    rt_lip.set_param(&rig_with_lip, PARAM_MOUTH_FORM, -1.0);
    let f_frown = rt_lip.evaluate(&rig_with_lip, vec![]);
    rt_lip.set_param(&rig_with_lip, PARAM_MOUTH_FORM, 1.0);
    let f_smile = rt_lip.evaluate(&rig_with_lip, vec![]);
    let lip_frown = f_frown.meshes.iter().find(|m| m.mesh_id == lip_mesh.id).unwrap();
    let lip_smile = f_smile.meshes.iter().find(|m| m.mesh_id == lip_mesh.id).unwrap();
    assert!((lip_smile.opacity - 1.0).abs() < 1e-4);
    assert_ne!(
        lip_frown.positions, lip_smile.positions,
        "MouthLip must deform with ParamMouthForm even when ParamMouthOpenY=0"
    );

    // 3. 单图拆层模型：ParamMouthOpenY=0.0 隐藏合成口腔，ParamMouthOpenY=0.8 显露口腔/牙齿/舌头
    let single_png = render_frame_png(&demo_rig, &f_demo, 384, 480, None).unwrap();
    let dec_out = decompose_image_with_inpaint(
        &single_png,
        &CloudInpaintSet::default(),
        &DecomposeOptions {
            project_name: "Mouth Toggle Check".into(),
            mode: DecomposeMode::LocalFast,
            target_max_dim: 512,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let mut rt_dec = RigRuntime::from_document(&dec_out.rig_doc);
    rt_dec.set_param(&dec_out.rig_doc, PARAM_MOUTH_OPEN_Y, 0.0);
    let f_closed = rt_dec.evaluate(&dec_out.rig_doc, vec![]);
    assert!(f_closed.meshes.iter().find(|m| m.name == "口腔").unwrap().opacity <= 0.01);
    assert!(f_closed.meshes.iter().find(|m| m.name == "牙齿").unwrap().opacity <= 0.01);
    assert!(f_closed.meshes.iter().find(|m| m.name == "舌头").unwrap().opacity <= 0.01);

    rt_dec.set_param(&dec_out.rig_doc, PARAM_MOUTH_OPEN_Y, 0.8);
    let f_open = rt_dec.evaluate(&dec_out.rig_doc, vec![]);
    assert!(f_open.meshes.iter().find(|m| m.name == "口腔").unwrap().opacity > 0.95);
    assert!(f_open.meshes.iter().find(|m| m.name == "牙齿").unwrap().opacity > 0.95);
    assert!(f_open.meshes.iter().find(|m| m.name == "舌头").unwrap().opacity > 0.95);
}

#[test]
fn test_decomposer_plugin_schema_strict_type_and_range_validation() {
    let tmp = make_temp_dir("decomposer_schema_qa");
    let bad_cases = [
        (
            "bad-mode-type",
            serde_json::json!({
                "id": "bad-mode-type",
                "name": "Bad Mode Type",
                "version": "1.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": { "default_mode": 123 }
            }),
        ),
        (
            "bad-max-dim-type",
            serde_json::json!({
                "id": "bad-max-dim-type",
                "name": "Bad Max Dim Type",
                "version": "1.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": { "max_dim": "1024" }
            }),
        ),
        (
            "bad-max-dim-range",
            serde_json::json!({
                "id": "bad-max-dim-range",
                "name": "Bad Max Dim Range",
                "version": "1.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": { "max_dim": 4096 }
            }),
        ),
        (
            "bad-ncc-range",
            serde_json::json!({
                "id": "bad-ncc-range",
                "name": "Bad NCC Range",
                "version": "1.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": { "min_align_ncc": 2.0 }
            }),
        ),
        (
            "bad-ncc-type",
            serde_json::json!({
                "id": "bad-ncc-type",
                "name": "Bad NCC Type",
                "version": "1.0.0",
                "kind": "decomposer",
                "enabled": true,
                "config": { "min_align_ncc": "0.25" }
            }),
        ),
    ];

    for (dir_name, manifest) in &bad_cases {
        let d = tmp.join(dir_name);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("plugin.json"), serde_json::to_vec_pretty(manifest).unwrap()).unwrap();
    }

    let ok_dir = tmp.join("good-decomposer");
    fs::create_dir_all(&ok_dir).unwrap();
    fs::write(
        ok_dir.join("plugin.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": "good-decomposer",
            "name": "Good Decomposer",
            "version": "1.0.0",
            "kind": "decomposer",
            "enabled": true,
            "config": {
                "default_mode": "hybrid_cloud",
                "max_dim": 1024,
                "min_align_ncc": 0.30,
                "cloud_slots": ["face_clean", "hair_back_clean"]
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let mut host = RigPluginHost::new(&tmp);
    let report = host.reload().expect("reload decomposer test plugins");
    assert_eq!(
        report.errors.len(),
        bad_cases.len(),
        "every malformed decomposer plugin must be rejected into errors, got: {:?}",
        report.errors
    );
    for (dir_name, _) in &bad_cases {
        assert!(
            host.get(dir_name).is_none(),
            "malformed decomposer '{dir_name}' must not be loaded"
        );
    }
    assert!(
        host.get("good-decomposer").is_some(),
        "valid decomposer plugin should load cleanly"
    );

    let _ = fs::remove_dir_all(&tmp);
}

// ============================================================================
// SoulRig v2 — 3D 级自由动作、多关节四肢、广角视差、微表情与编舞时间轴测试套件
// ============================================================================

fn make_solid_layer(
    name: &str,
    folder: &[&str],
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    rgba_pixel: [u8; 4],
) -> PsdLayer {
    PsdLayer {
        name: name.to_string(),
        folder_path: folder.iter().map(|s| s.to_string()).collect(),
        left,
        top,
        width,
        height,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode: BlendMode::Normal,
        raw_blend_key: *b"norm",
        layer_id: None,
        rgba: rgba_pixel.repeat((width * height) as usize),
    }
}

#[test]
fn test_v2_ir_params_semantic_helpers_and_backward_compat_deser() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    // 校验所有 v2..v5 标准参数与拓宽范围（v5 Yaw 拓宽至 ±50°）
    let expected_ranges = [
        (PARAM_ANGLE_X, -50.0, 0.0, 50.0),
        (PARAM_BODY_ANGLE_X, -15.0, 0.0, 15.0),
        (PARAM_BODY_ANGLE_Y, -15.0, 0.0, 15.0),
        (PARAM_BODY_ANGLE_Z, -15.0, 0.0, 15.0),
        (PARAM_BODY_POS_X, -1.0, 0.0, 1.0),
        (PARAM_BODY_POS_Y, -1.0, 0.0, 1.0),
        (PARAM_BODY_SCALE, 0.85, 1.0, 1.15),
        (PARAM_ARM_L_SHOULDER, -90.0, 0.0, 120.0),
        (PARAM_ARM_R_SHOULDER, -90.0, 0.0, 120.0),
        (PARAM_ARM_L_ELBOW, -110.0, 0.0, 110.0),
        (PARAM_ARM_R_ELBOW, -110.0, 0.0, 110.0),
        (PARAM_SKIRT_SWAY, -1.0, 0.0, 1.0),
        (PARAM_EYE_L_SMILE, 0.0, 0.0, 1.0),
        (PARAM_EYE_R_SMILE, 0.0, 0.0, 1.0),
        (PARAM_EYE_PUPIL_SCALE, -1.0, 0.0, 1.0),
        (PARAM_BROW_L_ANGLE, -1.0, 0.0, 1.0),
        (PARAM_BROW_R_ANGLE, -1.0, 0.0, 1.0),
        (PARAM_CHEEK_BLUSH, 0.0, 0.0, 1.0),
        (PARAM_MOUTH_PUCKER, -1.0, 0.0, 1.0),
    ];
    for (id, min, def, max) in expected_ranges {
        let p = rig
            .parameter_def(id)
            .unwrap_or_else(|| panic!("missing parameter {id}"));
        assert!((p.min - min).abs() < 1e-4, "{id} min mismatch: {}", p.min);
        assert!((p.default - def).abs() < 1e-4, "{id} default mismatch: {}", p.default);
        assert!((p.max - max).abs() < 1e-4, "{id} max mismatch: {}", p.max);
    }

    // 校验 SemanticPart 新增辅助方法与 with_side
    assert_eq!(SemanticPart::ArmUpper.with_side(BodySide::Left), SemanticPart::ArmUpperLeft);
    assert_eq!(SemanticPart::ArmUpper.with_side(BodySide::Right), SemanticPart::ArmUpperRight);
    assert_eq!(SemanticPart::ArmUpperLeft.with_side(BodySide::Center), SemanticPart::ArmUpper);
    assert_eq!(SemanticPart::ArmForearm.with_side(BodySide::Left), SemanticPart::ArmForearmLeft);
    assert_eq!(SemanticPart::ArmForearm.with_side(BodySide::Right), SemanticPart::ArmForearmRight);
    assert_eq!(SemanticPart::ArmForearmRight.with_side(BodySide::Center), SemanticPart::ArmForearm);
    assert!(SemanticPart::ArmUpperLeft.is_arm_upper());
    assert!(SemanticPart::ArmUpperLeft.is_arm());
    assert!(!SemanticPart::ArmUpperLeft.is_arm_forearm());
    assert!(SemanticPart::ArmForearmRight.is_arm_forearm());
    assert!(SemanticPart::ArmForearmRight.is_arm());
    assert!(SemanticPart::Skirt.is_skirt());
    assert!(!SemanticPart::Body.is_skirt());

    // 向后兼容：旧版精简 v1 JSON（省略可选字段且无 v2 参数）100% 零报错反序列化与求值
    let legacy_json = serde_json::json!({
        "id": "legacy_v1_rig",
        "name": "Legacy Model",
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "canvas": { "width": 512, "height": 512, "origin": [256.0, 256.0] },
        "parameters": [
            { "id": "ParamAngleX", "name": "Angle X", "min": -30.0, "default": 0.0, "max": 30.0 }
        ],
        "meshes": [
            {
                "id": "m1",
                "name": "Face",
                "texture_id": "t1",
                "positions": [[100.0, 100.0], [200.0, 100.0], [150.0, 200.0]],
                "uvs": [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
                "indices": [0, 1, 2],
                "draw_order": 10
            }
        ]
    });
    let parsed: SoulRigDocument =
        serde_json::from_value(legacy_json).expect("legacy v1 JSON must deserialize cleanly");
    assert!(parsed.validate().is_ok());
    let frame = RigRuntime::from_document(&parsed).evaluate(&parsed, vec![]);
    assert_eq!(frame.meshes.len(), 1);
}

#[test]
fn test_v2_semantic_multilingual_limbs_skirt_and_centroid_side() {
    let layers = vec![
        // 脸在中轴 x=200..300 (cx=250)
        make_solid_layer("Face", &[], 200, 80, 100, 100, [250, 220, 210, 255]),
        // 四语种上臂（显式与质心消歧混合）
        make_solid_layer("左上臂", &[], 310, 210, 36, 80, [200, 200, 240, 255]),
        make_solid_layer("upper arm", &[], 140, 210, 36, 80, [200, 200, 240, 255]), // 画面左侧 -> 角色右
        make_solid_layer("上腕", &[], 315, 210, 36, 80, [200, 200, 240, 255]),      // 画面右侧 -> 角色左
        make_solid_layer("윗팔_R", &[], 140, 210, 36, 80, [200, 200, 240, 255]),
        // 四语种前臂与手
        make_solid_layer("arm_forearm_l", &[], 330, 290, 32, 90, [250, 220, 210, 255]),
        make_solid_layer("forearm", &[], 120, 290, 32, 90, [250, 220, 210, 255]), // 画面左侧 -> 角色右
        make_solid_layer("前腕", &[], 335, 290, 32, 90, [250, 220, 210, 255]),    // 画面右侧 -> 角色左
        make_solid_layer("오른손", &[], 115, 360, 26, 26, [250, 220, 210, 255]),
        make_solid_layer("팔", &[], 340, 300, 28, 70, [250, 220, 210, 255]),
        // 四语种裙摆
        make_solid_layer("裙摆", &[], 180, 380, 140, 120, [50, 50, 90, 255]),
        make_solid_layer("dress hem", &[], 180, 380, 140, 120, [50, 50, 90, 255]),
        make_solid_layer("スカート", &[], 180, 380, 140, 120, [50, 50, 90, 255]),
        make_solid_layer("치마", &[], 180, 380, 140, 120, [50, 50, 90, 255]),
        // 不与 Body / Blush / Accessory 冲突
        make_solid_layer("躯干衣服", &[], 190, 200, 120, 180, [80, 90, 130, 255]),
        make_solid_layer("cheek_blush", &[], 210, 130, 80, 24, [245, 130, 150, 180]),
        make_solid_layer("手饰_发饰", &[], 310, 100, 30, 30, [90, 170, 250, 255]),
    ];

    let matches = classify_layers(&layers, 500, &[]);
    let expected = [
        SemanticPart::Face,
        SemanticPart::ArmUpperLeft,
        SemanticPart::ArmUpperRight,
        SemanticPart::ArmUpperLeft,
        SemanticPart::ArmUpperRight,
        SemanticPart::ArmForearmLeft,
        SemanticPart::ArmForearmRight,
        SemanticPart::ArmForearmLeft,
        SemanticPart::ArmForearmRight,
        SemanticPart::ArmForearmLeft,
        SemanticPart::Skirt,
        SemanticPart::Skirt,
        SemanticPart::Skirt,
        SemanticPart::Skirt,
        SemanticPart::Body,
        SemanticPart::Blush,
        SemanticPart::Accessory,
    ];
    for (i, (m, exp)) in matches.iter().zip(expected.iter()).enumerate() {
        assert_eq!(
            m.part, *exp,
            "layer #{} '{}' got {:?} (by {}), expected {:?}",
            i, layers[i].name, m.part, m.matched_by, exp
        );
    }
}

#[test]
fn test_v2_arm_kinematics_anatomy_direction_and_elbow_chain() {
    let layers = vec![
        make_solid_layer("脸", &["头部"], 206, 80, 100, 110, [252, 224, 212, 255]),
        make_solid_layer("躯干", &["身体"], 196, 200, 120, 200, [90, 100, 150, 255]),
        // 角色左臂（画面右侧 x=320..360）
        make_solid_layer("arm_upper_l", &["身体"], 320, 205, 40, 100, [150, 160, 210, 255]),
        make_solid_layer("arm_forearm_l", &["身体"], 322, 295, 36, 110, [252, 224, 212, 255]),
        // 角色右臂（画面左侧 x=152..192）
        make_solid_layer("arm_upper_r", &["身体"], 152, 205, 40, 100, [150, 160, 210, 255]),
        make_solid_layer("arm_forearm_r", &["身体"], 154, 295, 36, 110, [252, 224, 212, 255]),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 640, &AutoRigOptions::default(), None).unwrap();
    assert!(rig.validate().is_ok());

    // 校验四肢 Deformer 节点与拓扑排序
    let mut def_order: HashMap<&str, usize> = HashMap::new();
    for (idx, d) in rig.deformers.iter().enumerate() {
        if let Some(pid) = &d.parent_id {
            let p_idx = *def_order.get(pid.as_str()).expect("parent before child");
            assert!(p_idx < idx);
        }
        def_order.insert(d.id.as_str(), idx);
    }
    assert!(def_order.contains_key("deformer_arm_l_shoulder"));
    assert!(def_order.contains_key("deformer_arm_l_elbow"));
    assert!(def_order.contains_key("deformer_arm_r_shoulder"));
    assert!(def_order.contains_key("deformer_arm_r_elbow"));

    let tip_pos = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> Point2 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        let n = m.positions.len() as f32;
        [
            m.positions.iter().map(|p| p[0]).sum::<f32>() / n,
            m.positions.iter().map(|p| p[1]).sum::<f32>() / n,
        ]
    };
    let span_dist = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        let a = m.positions[0];
        let b = *m.positions.last().unwrap();
        (b[0] - a[0]).hypot(b[1] - a[1])
    };

    let mut rt = RigRuntime::from_document(&rig);
    let rest = rt.evaluate(&rig, vec![]);
    let rest_l_fore = tip_pos(&rest, "arm_forearm_l");
    let rest_r_fore = tip_pos(&rest, "arm_forearm_r");
    let rest_l_upper_d = span_dist(&rest, "arm_upper_l");
    let rest_l_fore_d = span_dist(&rest, "arm_forearm_l");

    // 1. ParamArmLShoulder = +90°：角色左臂（画面右侧）向外上方抬起 -> x 显著增大、y 显著减小
    rt.set_param(&rig, PARAM_ARM_L_SHOULDER, 90.0);
    let f_raise_l = rt.evaluate(&rig, vec![]);
    let raised_l = tip_pos(&f_raise_l, "arm_forearm_l");
    assert!(
        raised_l[0] > rest_l_fore[0] + 80.0 && raised_l[1] < rest_l_fore[1] - 80.0,
        "ParamArmLShoulder=+90 must raise left arm outward-upward (+x, -y): rest={rest_l_fore:?}, raised={raised_l:?}"
    );
    // 刚性旋转长度严格保持
    assert!((span_dist(&f_raise_l, "arm_upper_l") - rest_l_upper_d).abs() < 1e-3);
    assert!((span_dist(&f_raise_l, "arm_forearm_l") - rest_l_fore_d).abs() < 1e-3);

    // 2. ParamArmRShoulder = +90°：角色右臂（画面左侧）向外上方抬起 -> x 显著减小、y 显著减小
    rt.set_param(&rig, PARAM_ARM_L_SHOULDER, 0.0);
    rt.set_param(&rig, PARAM_ARM_R_SHOULDER, 90.0);
    let f_raise_r = rt.evaluate(&rig, vec![]);
    let raised_r = tip_pos(&f_raise_r, "arm_forearm_r");
    assert!(
        raised_r[0] < rest_r_fore[0] - 80.0 && raised_r[1] < rest_r_fore[1] - 80.0,
        "ParamArmRShoulder=+90 must raise right arm outward-upward (-x, -y): rest={rest_r_fore:?}, raised={raised_r:?}"
    );

    // 3. ParamArmLElbow = +90°（肩=0）：左前臂朝身体内侧（画面左，-x）收拢，左上臂保持原地不动
    rt.set_param(&rig, PARAM_ARM_R_SHOULDER, 0.0);
    rt.set_param(&rig, PARAM_ARM_L_ELBOW, 90.0);
    let f_bend_l = rt.evaluate(&rig, vec![]);
    let bent_l_fore = tip_pos(&f_bend_l, "arm_forearm_l");
    let bent_l_upper = tip_pos(&f_bend_l, "arm_upper_l");
    let rest_l_upper = tip_pos(&rest, "arm_upper_l");
    assert!(
        bent_l_fore[0] < rest_l_fore[0] - 35.0,
        "ParamArmLElbow=+90 must curl left forearm inward (-x): rest={rest_l_fore:?}, bent={bent_l_fore:?}"
    );
    assert!(
        (bent_l_upper[0] - rest_l_upper[0]).abs() < 1e-3
            && (bent_l_upper[1] - rest_l_upper[1]).abs() < 1e-3,
        "elbow rotation must not move upper arm"
    );

    // 4. ParamArmRElbow = +90°（肩=0）：右前臂朝身体内侧（画面右，+x）收拢
    rt.set_param(&rig, PARAM_ARM_L_ELBOW, 0.0);
    rt.set_param(&rig, PARAM_ARM_R_ELBOW, 90.0);
    let f_bend_r = rt.evaluate(&rig, vec![]);
    let bent_r_fore = tip_pos(&f_bend_r, "arm_forearm_r");
    assert!(
        bent_r_fore[0] > rest_r_fore[0] + 35.0,
        "ParamArmRElbow=+90 must curl right forearm inward (+x): rest={rest_r_fore:?}, bent={bent_r_fore:?}"
    );
}

#[test]
fn test_v2_body_pos_scale_root_deformer() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    assert_eq!(rig.deformers[0].id, "deformer_body_pos_scale");
    assert_eq!(rig.deformers[0].depth, 0);
    assert!(rig.deformers[0].parent_id.is_none());

    let face_bbox = |frame: &studio_rig::eval::EvaluatedFrame| -> (f32, f32, f32, f32) {
        let m = frame.meshes.iter().find(|m| m.name == "脸").unwrap();
        let min_x = m.positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let max_x = m.positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        let min_y = m.positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let max_y = m.positions.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        (min_x, min_y, max_x, max_y)
    };

    let mut rt = RigRuntime::from_document(&rig);
    let rest = face_bbox(&rt.evaluate(&rig, vec![]));

    // 向上轻跳 + 右移
    rt.set_param(&rig, PARAM_BODY_POS_X, 1.0);
    rt.set_param(&rig, PARAM_BODY_POS_Y, 1.0);
    let jumped = face_bbox(&rt.evaluate(&rig, vec![]));
    assert!(jumped.0 - rest.0 > 50.0, "BodyPosX=+1 should shift right");
    assert!(rest.1 - jumped.1 > 45.0, "BodyPosY=+1 should hop upward (-y)");

    // 整体缩放 1.15x
    rt.set_param(&rig, PARAM_BODY_POS_X, 0.0);
    rt.set_param(&rig, PARAM_BODY_POS_Y, 0.0);
    rt.set_param(&rig, PARAM_BODY_SCALE, 1.15);
    let scaled = face_bbox(&rt.evaluate(&rig, vec![]));
    let rest_w = rest.2 - rest.0;
    let scaled_w = scaled.2 - scaled.0;
    assert!(
        ((scaled_w / rest_w) - 1.15).abs() < 0.02,
        "BodyScale=1.15 should scale width ~1.15x, got {}",
        scaled_w / rest_w
    );
}

#[test]
fn test_v2_skirt_warp_pinned_waist_and_secondary_physics() {
    let (mut demo_doc, _) = generate_demo_character_psd().unwrap();
    demo_doc.layers.push(make_solid_layer(
        "skirt_hem",
        &["身体"],
        160,
        460,
        192,
        150,
        [52, 58, 96, 255],
    ));
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    assert!(rig.validate().is_ok());
    assert!(rig.deformers.iter().any(|d| d.id == "deformer_skirt_sway"));
    assert!(rig.physics_groups.len() >= 9);
    assert!(rig.physics_groups.iter().any(|g| g.id == "phys_skirt"));

    // 1. 验证腰线钉死不动、下摆随 ParamSkirtSway 大幅弧形摆动
    let mut rt = RigRuntime::from_document(&rig);
    let f_rest = rt.evaluate(&rig, vec![]);
    rt.set_param(&rig, PARAM_SKIRT_SWAY, 1.0);
    let f_sway = rt.evaluate(&rig, vec![]);

    let m_rest = f_rest.meshes.iter().find(|m| m.name == "skirt_hem").unwrap();
    let m_sway = f_sway.meshes.iter().find(|m| m.name == "skirt_hem").unwrap();
    let min_y = m_rest.positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_y = m_rest.positions.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);

    let mut top_dx_max = 0.0f32;
    let mut bot_dx_max = 0.0f32;
    for (a, b) in m_rest.positions.iter().zip(m_sway.positions.iter()) {
        let dx = (b[0] - a[0]).abs();
        if a[1] <= min_y + 6.0 {
            top_dx_max = top_dx_max.max(dx);
        }
        if a[1] >= max_y - 10.0 {
            bot_dx_max = bot_dx_max.max(dx);
        }
    }
    assert!(
        top_dx_max < 2.0,
        "skirt waist top must stay pinned, got max dx={top_dx_max}"
    );
    assert!(
        bot_dx_max > 22.0,
        "skirt hem bottom must sway substantially, got max dx={bot_dx_max}"
    );

    // 2. 验证物理摆锤在 BodyAngleX + BodyPosX 驱动下输出显著 ParamSkirtSway
    let mut params = rig.default_param_map();
    let mut solver = PhysicsSolver::from_document(&rig);
    solver.stabilize(&rig, &mut params);
    let mut peak_skirt = 0.0f32;
    let dt = 1.0 / 60.0;
    for step in 0..90 {
        let t = step as f32 * dt;
        params.insert(PARAM_BODY_ANGLE_X.into(), (t * 5.0).sin() * 14.0);
        params.insert(PARAM_BODY_POS_X.into(), (t * 5.0).sin() * 0.45);
        solver.step(&rig, &mut params, dt);
        peak_skirt = peak_skirt.max(params.get(PARAM_SKIRT_SWAY).copied().unwrap_or(0.0).abs());
    }
    assert!(
        peak_skirt > 0.15,
        "expected strong secondary physics ParamSkirtSway, got {peak_skirt}"
    );
}

#[test]
fn test_v2_wide_angle_40deg_head_turn_no_face_collapse() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    let mut rt = RigRuntime::from_document(&rig);
    let f0 = rt.evaluate(&rig, vec![]);
    rt.set_param(&rig, PARAM_ANGLE_X, 30.0);
    let f30 = rt.evaluate(&rig, vec![]);
    rt.set_param(&rig, PARAM_ANGLE_X, 40.0);
    let f40 = rt.evaluate(&rig, vec![]);
    rt.set_param(&rig, PARAM_ANGLE_X, -40.0);
    let fn40 = rt.evaluate(&rig, vec![]);

    let avg_x = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        m.positions.iter().map(|p| p[0]).sum::<f32>() / m.positions.len() as f32
    };
    let span_x = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        let lo = m.positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let hi = m.positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        hi - lo
    };

    let face_dx30 = avg_x(&f30, "脸") - avg_x(&f0, "脸");
    let face_dx40 = avg_x(&f40, "脸") - avg_x(&f0, "脸");
    let eyes_dx40 = avg_x(&f40, "眼白") - avg_x(&f0, "眼白");
    let back_dx40 = avg_x(&f40, "后发") - avg_x(&f0, "后发");
    assert!(face_dx40 > face_dx30, "40° turn should extend smoothly past 30°");
    assert!(eyes_dx40 > face_dx40, "eyes should maintain 3D forward parallax at +40°");
    assert!(back_dx40 < eyes_dx40 * 0.5, "back hair must counter-parallax at +40°");

    // 眼宽保护：±40° 下双眼宽度比例保留 >= 80%，绝不塌脸折叠
    let eye_w0 = span_x(&f0, "眼白");
    let eye_w40 = span_x(&f40, "眼白");
    let eye_wn40 = span_x(&fn40, "眼白");
    assert!(
        eye_w40 / eye_w0 > 0.80 && eye_wn40 / eye_w0 > 0.80,
        "eye span should stay plump without collapse at ±40°: ratio +40={}, -40={}",
        eye_w40 / eye_w0,
        eye_wn40 / eye_w0
    );

    // 广角极限姿态软光栅无报错
    let rgba = render_frame_rgba(&rig, &f40, 192, 240).expect("render +40deg wide turn");
    assert!(rgba.chunks_exact(4).filter(|p| p[3] > 20).count() > 5000);
}

#[test]
fn test_v2_micro_expressions_crescent_pupil_brow_blush_pucker() {
    let layers = vec![
        make_solid_layer("脸", &["头部"], 156, 80, 200, 220, [252, 224, 212, 255]),
        make_solid_layer("cheek_blush", &["头部"], 180, 210, 152, 30, [246, 128, 148, 180]),
        make_solid_layer("左眼白", &["头部", "眼睛"], 284, 160, 44, 34, [255, 255, 255, 255]),
        make_solid_layer("左瞳孔", &["头部", "眼睛"], 294, 165, 24, 24, [110, 80, 180, 255]),
        make_solid_layer("左睫毛", &["头部", "眼睛"], 282, 158, 48, 14, [45, 38, 60, 255]),
        make_solid_layer("左眉毛", &["头部", "眉毛"], 280, 134, 52, 10, [80, 70, 100, 255]),
        make_solid_layer("口腔", &["头部", "嘴部"], 236, 248, 40, 18, [180, 72, 92, 255]),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 512, &AutoRigOptions::default(), None).unwrap();
    let mut rt = RigRuntime::from_document(&rig);
    let f_rest = rt.evaluate(&rig, vec![]);

    // 1. 弯月笑眼 + 饱满 2.4px 闭眼残厚
    rt.set_param(&rig, PARAM_EYE_L_OPEN, 0.0);
    let f_closed = rt.evaluate(&rig, vec![]);
    let lash_closed = f_closed.meshes.iter().find(|m| m.name == "左睫毛").unwrap();
    let closed_min_y = lash_closed.positions.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let closed_max_y = lash_closed.positions.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
    assert!(
        closed_max_y - closed_min_y >= 2.2,
        "closed eyelash must maintain >= 2.2px residual thickness, got {}",
        closed_max_y - closed_min_y
    );

    rt.set_param(&rig, PARAM_EYE_L_SMILE, 1.0);
    let f_smile = rt.evaluate(&rig, vec![]);
    let lash_smile = f_smile.meshes.iter().find(|m| m.name == "左睫毛").unwrap();
    let avg_y_closed =
        lash_closed.positions.iter().map(|p| p[1]).sum::<f32>() / lash_closed.positions.len() as f32;
    let avg_y_smile =
        lash_smile.positions.iter().map(|p| p[1]).sum::<f32>() / lash_smile.positions.len() as f32;
    assert!(
        avg_y_smile < avg_y_closed - 2.5,
        "ParamEyeLSmile=1.0 should arch eyelid upward into a crescent (closed={avg_y_closed}, smile={avg_y_smile})"
    );

    // 2. 瞳孔等比缩放 (0.86x ~ 1.16x)
    let span_x = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        let lo = m.positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let hi = m.positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        hi - lo
    };
    let iris_w0 = span_x(&f_rest, "左瞳孔");
    rt.set_param(&rig, PARAM_EYE_PUPIL_SCALE, 1.0);
    let iris_w_big = span_x(&rt.evaluate(&rig, vec![]), "左瞳孔");
    rt.set_param(&rig, PARAM_EYE_PUPIL_SCALE, -1.0);
    let iris_w_small = span_x(&rt.evaluate(&rig, vec![]), "左瞳孔");
    assert!(
        ((iris_w_big / iris_w0) - 1.16).abs() < 0.03,
        "pupil scale +1.0 expected ~1.16x, got {}",
        iris_w_big / iris_w0
    );
    assert!(
        ((iris_w_small / iris_w0) - 0.86).abs() < 0.03,
        "pupil scale -1.0 expected ~0.86x, got {}",
        iris_w_small / iris_w0
    );

    // 3. 眉角旋转（+1.0 眉尾上扬 -y，-1.0 眉尾下垂 +y；在静息帧锁定最外侧眉尾顶点组避免旋转切角误选）
    let brow_rest_mesh = f_rest.meshes.iter().find(|m| m.name == "左眉毛").unwrap();
    let brow_max_x = brow_rest_mesh
        .positions
        .iter()
        .map(|p| p[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let brow_min_x = brow_rest_mesh
        .positions
        .iter()
        .map(|p| p[0])
        .fold(f32::INFINITY, f32::min);
    let outer_x_cut = brow_min_x + (brow_max_x - brow_min_x) * 0.78;
    let outer_indices: Vec<usize> = brow_rest_mesh
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| p[0] >= outer_x_cut)
        .map(|(i, _)| i)
        .collect();
    assert!(!outer_indices.is_empty());
    let brow_outer_y = |frame: &studio_rig::eval::EvaluatedFrame| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == "左眉毛").unwrap();
        let sum: f32 = outer_indices.iter().map(|&i| m.positions[i][1]).sum();
        sum / outer_indices.len() as f32
    };
    let y0 = brow_outer_y(&f_rest);
    rt.set_param(&rig, PARAM_BROW_L_ANGLE, 1.0);
    let y_up = brow_outer_y(&rt.evaluate(&rig, vec![]));
    rt.set_param(&rig, PARAM_BROW_L_ANGLE, -1.0);
    let y_down = brow_outer_y(&rt.evaluate(&rig, vec![]));
    assert!(y_up < y0 - 4.0, "BrowLAngle=+1 must lift outer brow tail ({y_up} < {y0})");
    assert!(y_down > y0 + 4.0, "BrowLAngle=-1 must droop outer brow tail ({y_down} > {y0})");

    // 4. 动态腮红不透明度 (0.0 -> 0.18, 1.0 -> 1.0)
    let blush_op_0 = f_rest.meshes.iter().find(|m| m.name == "cheek_blush").unwrap().opacity;
    rt.set_param(&rig, PARAM_CHEEK_BLUSH, 1.0);
    let blush_op_1 = rt
        .evaluate(&rig, vec![])
        .meshes
        .iter()
        .find(|m| m.name == "cheek_blush")
        .unwrap()
        .opacity;
    assert!((blush_op_0 - 0.18).abs() < 0.02, "default blush opacity should be ~0.18, got {blush_op_0}");
    assert!((blush_op_1 - 1.0).abs() < 0.02, "max blush opacity should be ~1.0, got {blush_op_1}");

    // 5. 嘟嘴变形：水平收敛
    let mouth_w0 = span_x(&f_rest, "口腔");
    rt.set_param(&rig, PARAM_MOUTH_PUCKER, 1.0);
    let mouth_w_puck = span_x(&rt.evaluate(&rig, vec![]), "口腔");
    assert!(
        mouth_w_puck < mouth_w0 * 0.78,
        "ParamMouthPucker=+1 should narrow mouth width (rest={mouth_w0}, pucker={mouth_w_puck})"
    );
}

#[test]
fn test_v2_ten_default_expressions_catalog_and_apply() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    assert_eq!(rig.expressions.len(), 10);
    let expected_ids = [
        "expr_smile",
        "expr_happy_crescent",
        "expr_wink",
        "expr_shy",
        "expr_surprised",
        "expr_pout",
        "expr_sad",
        "expr_focus",
        "expr_sleepy",
        "expr_starry",
    ];
    for id in expected_ids {
        let expr = rig
            .expressions
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("missing default expression {id}"));
        assert!(!expr.params.is_empty());
        for ep in &expr.params {
            assert!(
                rig.parameter_def(&ep.param_id).is_some(),
                "expression {id} references unknown param {}",
                ep.param_id
            );
        }
        let mut rt = RigRuntime::from_document(&rig);
        rt.apply_expression(&rig, expr, 1.0);
        assert!(rt.evaluate(&rig, vec![]).meshes.len() == rig.meshes.len());
    }
}

#[test]
fn test_v2_motion_catalog_10_clips_and_easing_modes() {
    let clips = builtin_motion_clips();
    assert_eq!(clips.len(), 13);

    let expected = [
        ("free_idle", true),
        ("wave_hello", false),
        ("think_chin", false),
        ("happy_cheer", false),
        ("wink_playful", false),
        ("shy_fidget", false),
        ("surprised_recoil", false),
        ("bow_greet", false),
        ("butterfly_twirl", false),
        ("sleepy_yawn", false),
    ];
    for (id, expect_loop) in expected {
        let clip = find_builtin_motion(id)
            .unwrap_or_else(|| panic!("missing builtin motion clip {id}"));
        assert_eq!(clip.looping, expect_loop);
        assert!(clip.duration_sec > 1.5);
        assert!(clip.tracks.len() >= 8, "clip {id} should coordinate rich multi-track motion");
    }

    // 验证 5 种 EasingMode 端点精确与 Spring 过冲特性
    for mode in [
        EasingMode::Linear,
        EasingMode::EaseInOut,
        EasingMode::EaseOutCubic,
        EasingMode::EaseInCubic,
        EasingMode::Spring,
    ] {
        assert!((mode.apply(0.0) - 0.0).abs() < 1e-5, "{mode:?}(0) != 0");
        assert!((mode.apply(1.0) - 1.0).abs() < 1e-5, "{mode:?}(1) != 1");
    }
    let spring_peak = (1..100)
        .map(|i| EasingMode::Spring.apply(i as f32 / 100.0))
        .fold(0.0f32, f32::max);
    assert!(
        spring_peak > 1.02,
        "Spring easing should exhibit subtle overshoot > 1.02, got {spring_peak}"
    );
}

#[test]
fn test_v2_motion_player_crossfade_zero_jump_and_release_control() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    let mut params = rig.default_param_map();
    params.insert(PARAM_ARM_L_SHOULDER.into(), 45.0);
    params.insert(PARAM_ANGLE_X.into(), 22.0);

    let mut player = MotionPlayer::new();
    let wave = find_builtin_motion("wave_hello").unwrap();
    player.play(wave, 0.30);
    assert!(player.is_playing());
    assert_eq!(player.active_clip_id(), Some("wave_hello"));

    // Cross-Fade 首帧微步进：参数必须从 45° / 22° 平滑过渡，绝不跳变到 0°
    assert!(player.update(&rig, &mut params, 1.0 / 60.0));
    let sh_step1 = params[PARAM_ARM_L_SHOULDER];
    let ax_step1 = params[PARAM_ANGLE_X];
    assert!(
        (sh_step1 - 45.0).abs() < 5.0 && (ax_step1 - 22.0).abs() < 3.0,
        "Cross-Fade must prevent initial jump: sh={sh_step1}, ax={ax_step1}"
    );

    // 推至挥手高潮 (~0.6s)，验证肩部高抬接近 95°~110°
    for _ in 0..36 {
        player.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!(
        params[PARAM_ARM_L_SHOULDER] > 85.0,
        "wave_hello should raise left shoulder high, got {}",
        params[PARAM_ARM_L_SHOULDER]
    );

    // 动作中途平滑切换至 wink_playful，再次验证零跳变且能完整执行至自动结束交还控制权
    let before_switch_sh = params[PARAM_ARM_L_SHOULDER];
    player.play(find_builtin_motion("wink_playful").unwrap(), 0.25);
    player.update(&rig, &mut params, 1.0 / 60.0);
    assert!(
        (params[PARAM_ARM_L_SHOULDER] - before_switch_sh).abs() < 6.0,
        "mid-clip Cross-Fade switch must not jump"
    );

    let mut saw_wink = false;
    let mut still_active = true;
    for _ in 0..240 {
        still_active = player.update(&rig, &mut params, 1.0 / 60.0);
        if params[PARAM_EYE_L_OPEN] < 0.05 && params[PARAM_ANGLE_Z] > 12.0 {
            saw_wink = true;
        }
        if !still_active {
            break;
        }
    }
    assert!(saw_wink, "wink_playful should close left eye and tilt head");
    assert!(!still_active && !player.is_playing(), "one-shot clip must stop automatically");

    // 结束后用户手动改写参数，继续调用 update 不得锁死或覆写手动滑块
    params.insert(PARAM_ARM_L_SHOULDER.into(), 72.0);
    for _ in 0..10 {
        assert!(!player.update(&rig, &mut params, 1.0 / 60.0));
    }
    assert!((params[PARAM_ARM_L_SHOULDER] - 72.0).abs() < 1e-5);

    // 测试 stop(fade_out) 平滑淡出
    player.play(find_builtin_motion("free_idle").unwrap(), 0.1);
    for _ in 0..20 {
        player.update(&rig, &mut params, 1.0 / 60.0);
    }
    player.stop(0.20);
    for _ in 0..20 {
        player.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!(!player.is_playing(), "stop(fade_out) must finish cleanly");
}

#[test]
fn test_v2_behavior_multivowel_zcr_lip_sync_and_release() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    let mut params = rig.default_param_map();
    params.insert(PARAM_MOUTH_FORM.into(), 0.32);
    params.insert(PARAM_MOUTH_PUCKER.into(), 0.0);

    let mut cfg = rig.behavior.clone();
    cfg.gaze_follow_enabled = false;
    let mut behavior = BehaviorEngine::new(cfg, 77);

    // 1. 低过零率圆润音 (O/U 感) -> 温和推动 ParamMouthPucker (0.0..=0.55)
    let low_zcr_pcm: Vec<f32> = (0..512).map(|i| (i as f32 * 0.055).sin() * 0.30).collect();
    let lvl_low = behavior.drive_lip_sync_from_pcm_f32(&low_zcr_pcm);
    assert!(lvl_low > 0.6);
    for _ in 0..30 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    let pucker_low = params[PARAM_MOUTH_PUCKER];
    assert!(
        (0.20..=0.56).contains(&pucker_low),
        "low-ZCR rounded vowel should drive ParamMouthPucker in [0.20..=0.55], got {pucker_low}"
    );

    // 2. 高过零率亮音 (E/I 感) -> 温和推动 ParamMouthForm 横展 (0.25..=0.75) 并回落 pucker
    let high_zcr_pcm: Vec<f32> = (0..512).map(|i| (i as f32 * 0.88).sin() * 0.30).collect();
    let lvl_high = behavior.drive_lip_sync_from_pcm_f32(&high_zcr_pcm);
    assert!(lvl_high > 0.6);
    for _ in 0..35 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    let form_high = params[PARAM_MOUTH_FORM];
    let pucker_high = params[PARAM_MOUTH_PUCKER];
    assert!(
        (0.50..=0.76).contains(&form_high),
        "high-ZCR bright vowel should widen ParamMouthForm in [0.50..=0.75], got {form_high}"
    );
    assert!(
        pucker_high < pucker_low * 0.45,
        "high-ZCR bright vowel should release pucker (low={pucker_low}, high={pucker_high})"
    );

    // 3. 静音归零释放：恢复说话前的 ParamMouthForm / ParamMouthPucker 并交还手动控制权
    behavior.drive_lip_sync_from_pcm_f32(&vec![0.0f32; 512]);
    for _ in 0..120 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!(!behavior.is_lip_sync_active());
    assert!((params[PARAM_MOUTH_FORM] - 0.32).abs() < 0.02);
    assert!(params[PARAM_MOUTH_PUCKER].abs() < 0.02);

    // 手动调节后继续 update 绝不覆写
    params.insert(PARAM_MOUTH_PUCKER.into(), 0.77);
    params.insert(PARAM_MOUTH_FORM.into(), -0.44);
    for _ in 0..20 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!((params[PARAM_MOUTH_PUCKER] - 0.77).abs() < 1e-5);
    assert!((params[PARAM_MOUTH_FORM] - (-0.44)).abs() < 1e-5);
}

#[test]
fn test_v2_decompose_apose_arms_skirt_and_cheek_blush() {
    // 合成一张 384x640 的清晰 A-Pose 全身二次元角色图：
    // - 头部 + 清晰双眼与微笑嘴（顶部 y=24..148，head_h ≈ 124）
    // - 躯干 + 明显与腰侧分离出透明腋下空隙的左右外展 A-Pose 长臂
    // - 总前景高度 ≈ 590px (> head_h * 2.4)，具备独立裙摆区
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rest = RigRuntime::from_document(&demo_rig).evaluate(&demo_rig, vec![]);
    let demo_rgba = render_frame_rgba(&demo_rig, &rest, 512, 640).unwrap();
    let demo_img = image::RgbaImage::from_raw(512, 640, demo_rgba).unwrap();

    // 截取清晰头部+颈部并缩放到全身图的头肩比例（150x145）
    let head_crop = image::imageops::crop_imm(&demo_img, 106, 20, 300, 365).to_image();
    let head_small =
        image::imageops::resize(&head_crop, 130, 158, image::imageops::FilterType::Lanczos3);

    let mut canvas = image::RgbaImage::from_pixel(384, 640, image::Rgba([0, 0, 0, 0]));
    let cx = 192i32;

    // 1. 躯干上衣（y=170..355，宽约 76px）与饱满长裙摆（y=355..612，下摆渐宽）
    for y in 170..612i32 {
        let half_w = if y < 355 {
            // 上衣在胸肩处略宽、腰处收窄
            let t = (y - 170) as f32 / 185.0;
            (40.0 - 8.0 * t).round() as i32
        } else {
            // 长裙摆从腰部柔和展开
            let t = (y - 355) as f32 / 257.0;
            (36.0 + 48.0 * t).round() as i32
        };
        let col = if y < 355 {
            image::Rgba([148, 128, 166, 255])
        } else {
            image::Rgba([38, 40, 56, 255])
        };
        for x in (cx - half_w)..=(cx + half_w) {
            canvas.put_pixel(x as u32, y as u32, col);
        }
    }

    // 2. A-Pose 左右外展长臂（肩部平滑连接躯干，y>=205 起斜向外展形成清晰透明腋下空隙！）
    for side in [-1.0f32, 1.0f32] {
        for y in 176..395i32 {
            let t = (y - 176) as f32 / 219.0;
            // 从肩峰 x = cx ± 38 斜向下外展至 x = cx ± 118
            let arm_cx = cx as f32 + side * (38.0 + 80.0 * t);
            let arm_hw = if y < 290 { 13.0 } else { 10.5 };
            let col = if y < 265 {
                image::Rgba([154, 134, 172, 255]) // 紫灰灯笼袖上臂（与真实月蝶正装一致）
            } else {
                image::Rgba([250, 222, 208, 255]) // 前臂与手肤色
            };
            let x0 = (arm_cx - arm_hw).floor().max(0.0) as i32;
            let x1 = (arm_cx + arm_hw).ceil().min(383.0) as i32;
            for x in x0..=x1 {
                canvas.put_pixel(x as u32, y as u32, col);
            }
        }
    }

    // 3. 叠放清晰的二次元头部+颈部（覆盖在肩顶之上）
    image::imageops::overlay(&mut canvas, &head_small, (cx - 65) as i64, 24);

    let apose_png = encode_test_png(&canvas);
    let out = decompose_image_with_inpaint(
        &apose_png,
        &CloudInpaintSet::default(),
        &DecomposeOptions {
            project_name: "APose Fullbody V2".into(),
            mode: DecomposeMode::LocalFast,
            target_max_dim: 640,
            ..Default::default()
        },
        None,
    )
    .expect("decompose A-Pose fullbody character");

    assert!(out.rig_doc.validate().is_ok());

    let names: Vec<&str> = out.psd_doc.layers.iter().map(|l| l.name.as_str()).collect();
    for required in [
        "arm_upper_l",
        "arm_forearm_l",
        "arm_upper_r",
        "arm_forearm_r",
        "skirt_hem",
        "cheek_blush",
    ] {
        assert!(
            names.contains(&required),
            "expected A-Pose decomposition to emit '{required}', got layers: {names:?}"
        );
    }

    // 所有拆出图层 100% 语义命中（零 Unknown）
    let sem_matches = classify_layers(&out.psd_doc.layers, out.psd_doc.width, &[]);
    for (layer, m) in out.psd_doc.layers.iter().zip(sem_matches.iter()) {
        assert!(
            m.part.is_known(),
            "decomposed v2 layer '{}' classified as Unknown",
            layer.name
        );
    }

    // 自动挂载四肢肩肘链、裙摆物理与腮红 opacity_grid
    assert!(out.rig_doc.deformers.iter().any(|d| d.id == "deformer_arm_l_shoulder"));
    assert!(out.rig_doc.deformers.iter().any(|d| d.id == "deformer_arm_l_elbow"));
    assert!(out.rig_doc.deformers.iter().any(|d| d.id == "deformer_arm_r_shoulder"));
    assert!(out.rig_doc.deformers.iter().any(|d| d.id == "deformer_arm_r_elbow"));
    assert!(out.rig_doc.deformers.iter().any(|d| d.id == "deformer_skirt_sway"));
    assert!(out.rig_doc.physics_groups.iter().any(|g| g.id == "phys_skirt"));

    // 大角度抬手 + 腮红满红 + 裙摆飘动端到端渲染无异常
    let mut rt = RigRuntime::from_document(&out.rig_doc);
    rt.set_param(&out.rig_doc, PARAM_ARM_L_SHOULDER, 100.0);
    rt.set_param(&out.rig_doc, PARAM_ARM_L_ELBOW, -40.0);
    rt.set_param(&out.rig_doc, PARAM_SKIRT_SWAY, 0.8);
    rt.set_param(&out.rig_doc, PARAM_CHEEK_BLUSH, 1.0);
    let eval = rt.evaluate(&out.rig_doc, vec![]);
    let rendered = render_frame_rgba(&out.rig_doc, &eval, 192, 320).expect("render posed A-Pose");
    assert!(rendered.chunks_exact(4).filter(|p| p[3] > 20).count() > 6000);
}

#[test]
fn test_v2_decompose_tight_arms_conservative_no_false_cut() {
    // 紧贴身体的 Demo 角色：不得误切四肢，但应自动合成 cheek_blush 腮红层
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let demo_rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let rest = RigRuntime::from_document(&demo_rig).evaluate(&demo_rig, vec![]);
    let png = render_frame_png(&demo_rig, &rest, 384, 480, None).unwrap();

    let out = decompose_image_with_inpaint(
        &png,
        &CloudInpaintSet::default(),
        &DecomposeOptions {
            project_name: "Tight Arms Check".into(),
            mode: DecomposeMode::LocalFast,
            target_max_dim: 512,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let names: Vec<&str> = out.psd_doc.layers.iter().map(|l| l.name.as_str()).collect();
    assert!(
        !names.contains(&"arm_upper_l") && !names.contains(&"arm_upper_r"),
        "tight-arm portrait must not trigger false arm cuts, got: {names:?}"
    );
    assert!(
        names.contains(&"cheek_blush"),
        "decomposed portrait should include synthesized cheek_blush layer"
    );
}

#[test]
fn test_v2_render_motion_gif_and_reel_gif() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    // 1. 单动作 GIF 渲染与解码验证
    let wave = find_builtin_motion("butterfly_twirl").unwrap();
    let gif_bytes = render_motion_gif(&rig, &wave, 128, 160, 8).expect("render motion gif");
    assert_eq!(&gif_bytes[0..6], b"GIF89a");
    let frames = GifDecoder::new(Cursor::new(&gif_bytes))
        .expect("decode motion GIF")
        .into_frames()
        .collect_frames()
        .expect("collect motion GIF frames");
    assert!(frames.len() >= 20, "expected >= 20 frames for 3.6s@8fps, got {}", frames.len());
    assert_eq!(frames[0].buffer().dimensions(), (128, 160));
    let diff = frames[0]
        .buffer()
        .as_raw()
        .iter()
        .zip(frames[frames.len() / 2].buffer().as_raw().iter())
        .filter(|(a, b)| a != b)
        .count();
    assert!(diff > 800, "motion GIF must exhibit visible animation, diff={diff}");

    // 2. 多动作 Cross-Fade 串烧 GIF（且验证空列表安全报错）
    assert!(render_motion_reel_gif(&rig, &[], 128, 160, 8).is_err());
    let short_a = MotionClip {
        id: "short_a".into(),
        name: "A".into(),
        description: String::new(),
        duration_sec: 0.6,
        looping: false,
        category: "test".into(),
        tracks: vec![MotionTrack::new(
            PARAM_ANGLE_X,
            vec![
                MotionKeyframe::new(0.0, 0.0, EasingMode::Linear),
                MotionKeyframe::new(0.6, 30.0, EasingMode::EaseInOut),
            ],
        )],
    };
    let short_b = MotionClip {
        id: "short_b".into(),
        name: "B".into(),
        description: String::new(),
        duration_sec: 0.6,
        looping: false,
        category: "test".into(),
        tracks: vec![MotionTrack::new(
            PARAM_ANGLE_X,
            vec![
                MotionKeyframe::new(0.0, -30.0, EasingMode::Linear),
                MotionKeyframe::new(0.6, 0.0, EasingMode::EaseInOut),
            ],
        )],
    };
    let reel_bytes =
        render_motion_reel_gif(&rig, &[short_a, short_b], 128, 160, 8).expect("render reel gif");
    assert_eq!(&reel_bytes[0..6], b"GIF89a");
    let reel_frames = GifDecoder::new(Cursor::new(&reel_bytes))
        .expect("decode reel GIF")
        .into_frames()
        .collect_frames()
        .expect("collect reel GIF frames");
    assert!(reel_frames.len() >= 8, "expected >= 8 frames in reel GIF, got {}", reel_frames.len());
}

#[test]
fn test_v3_unified_head_sphere_neck_follow_and_iris_no_escape() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    assert_eq!(
        rig.metadata.get("generator").and_then(|v| v.as_str()),
        Some("studio-rig.autorig.v5")
    );

    // 1. 存在独立 def_neck_follow 且 Neck 挂载其下，底部钉死、顶部随 AngleX 柔和跟随
    assert!(rig.deformers.iter().any(|d| d.id == "def_neck_follow"));
    let neck_mesh = rig.meshes.iter().find(|m| m.semantic == SemanticPart::Neck).unwrap();
    assert_eq!(neck_mesh.parent_deformer_id.as_deref(), Some("def_neck_follow"));

    let mut p0 = rig.default_param_map();
    let f0 = RigRuntime::evaluate_with_params(&rig, &p0, Vec::new());
    p0.insert(PARAM_ANGLE_X.into(), 35.0);
    let f35 = RigRuntime::evaluate_with_params(&rig, &p0, Vec::new());

    let n0 = &f0.meshes[f0.mesh_index_by_id[&neck_mesh.id]].positions;
    let n35 = &f35.meshes[f35.mesh_index_by_id[&neck_mesh.id]].positions;
    let (mut top_i, mut bot_i) = (0usize, 0usize);
    for (i, p) in n0.iter().enumerate() {
        if p[1] < n0[top_i][1] { top_i = i; }
        if p[1] > n0[bot_i][1] { bot_i = i; }
    }
    let top_dx = (n35[top_i][0] - n0[top_i][0]).abs();
    let bot_dx = (n35[bot_i][0] - n0[bot_i][0]).abs();
    assert!(top_dx > 1.0, "neck top must follow +35° head turn, got {top_dx}");
    assert!(bot_dx < 0.8, "neck bottom must stay pinned to clavicles, got {bot_dx}");

    // 2. +35° 广角转头时，瞳孔与眼白中心必须严丝合缝同步（杜绝旧版鼻梁外撑导致的脱框！）
    let ew = rig.meshes.iter().find(|m| m.semantic.is_eye_white()).unwrap();
    let ei = rig.meshes.iter().find(|m| m.semantic.is_eye_iris()).unwrap();
    let cx_of = |pts: &[[f32; 2]]| pts.iter().map(|p| p[0]).sum::<f32>() / pts.len().max(1) as f32;
    let ew0 = cx_of(&f0.meshes[f0.mesh_index_by_id[&ew.id]].positions);
    let ei0 = cx_of(&f0.meshes[f0.mesh_index_by_id[&ei.id]].positions);
    let ew35 = cx_of(&f35.meshes[f35.mesh_index_by_id[&ew.id]].positions);
    let ei35 = cx_of(&f35.meshes[f35.mesh_index_by_id[&ei.id]].positions);
    let drift = ((ei35 - ew35) - (ei0 - ew0)).abs();
    assert!(drift < 1.5, "iris must stay strictly locked inside eye_white at +35° turn, drift={drift}");
}

#[test]
fn test_v3_industrial_manifest_psd_path_traversal_guard() {
    let tmp = std::env::temp_dir().join(format!("soulrig_v3_sec_{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(tmp.join("layers")).unwrap();
    let bad_manifest = serde_json::json!({
        "width": 128,
        "height": 128,
        "layers": [{
            "index": 1,
            "name": "Face",
            "file": "../evil.png",
            "left": 0,
            "top": 0,
            "clipping": false
        }]
    });
    std::fs::write(tmp.join("layers_manifest.json"), serde_json::to_vec(&bad_manifest).unwrap()).unwrap();
    let res = studio_rig::psd::pack_industrial_layers_dir_to_psd(&tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(res.is_err(), "path traversal filename in layers_manifest.json must be rejected");
}

// ============================================================================
// SoulRig v4 商业级 Live2D 内核专项单元测试与集成验证（22 项）
// ============================================================================

fn make_solid_rect_layer(
    name: &str,
    left: i32,
    top: i32,
    w: u32,
    h: u32,
    rgba_col: [u8; 4],
    blend_mode: BlendMode,
) -> PsdLayer {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&rgba_col);
    }
    PsdLayer {
        name: name.into(),
        folder_path: Vec::new(),
        left,
        top,
        width: w,
        height: h,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode,
        raw_blend_key: match blend_mode {
            BlendMode::Normal => *b"norm",
            BlendMode::Add => *b"lddg",
            BlendMode::Multiply => *b"mul ",
            BlendMode::Screen => *b"scrn",
        },
        rgba,
        layer_id: None,
    }
}

#[test]
fn test_v4_mesh_hair_back_large_concave_no_fallback_and_laplacian_quality() {
    // 复现 1217x1486 大尺寸 Hair_Back 凹形剪影 + 孤立半透明边界碎像素：
    // 绝不可误杀打回 24x24 死矩格！
    let w = 1217u32;
    let h = 1486u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for y in 40..(h - 40) {
        let ny = y as f32 / h as f32;
        let half_w = (260.0 + 260.0 * ny) as i32;
        let cx = (w / 2) as i32;
        for x in (cx - half_w).max(20)..(cx + half_w).min(w as i32 - 20) {
            // 下方中部刻意挖出深凹双马尾分叉空槽
            let dx = (x - cx).abs();
            if y > 960 && dx < 140 {
                continue;
            }
            let idx = ((y * w + x as u32) * 4) as usize;
            rgba[idx] = 60;
            rgba[idx + 1] = 80;
            rgba[idx + 2] = 150;
            rgba[idx + 3] = 255;
        }
    }
    // 注入 2 处孤立半透明边界碎像素（过去正是此类碎点触发覆盖校验误杀退化）
    for &(sx, sy, alpha) in &[(100u32, 120u32, 120u8), (1110u32, 1380u32, 150u8)] {
        let idx = ((sy * w + sx) * 4) as usize;
        rgba[idx] = 80;
        rgba[idx + 1] = 100;
        rgba[idx + 2] = 180;
        rgba[idx + 3] = alpha;
    }

    let layer = PsdLayer {
        name: "Hair_Back".into(),
        folder_path: vec![],
        left: 200,
        top: 100,
        width: w,
        height: h,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode: BlendMode::Normal,
        raw_blend_key: *b"norm",
        rgba,
        layer_id: Some(1),
    };

    let mesh_out = generate_mesh_for_layer_with_semantic(
        &layer,
        &MeshGenOptions::default(),
        SemanticPart::HairBack,
    );
    assert!(
        !mesh_out.used_fallback,
        "1217x1486 Hair_Back with isolated edge specks must NOT degrade to fallback grid"
    );
    assert!(mesh_out.indices.len() >= 90, "expected rich contour-fitted triangulation");

    // 校验所有三角形非退化且最小角经 Laplacian 平滑保持健康
    let min_ang = mesh_min_triangle_angle_deg(&mesh_out);
    assert!(
        min_ang > 1.0,
        "Laplacian-smoothed Hair_Back mesh should avoid needle triangles, min_ang={min_ang}"
    );
}

#[test]
fn test_v4_mesh_fallback_cap_48_and_semantic_density_tuning() {
    let base = MeshGenOptions::default();
    let eye_opt = tune_mesh_options_for_semantic(&base, SemanticPart::EyelidSkinUpperLeft);
    let lip_opt = tune_mesh_options_for_semantic(&base, SemanticPart::MouthLip);
    let elbow_opt = tune_mesh_options_for_semantic(&base, SemanticPart::ArmForearmLeft);

    assert!(eye_opt.grid_step < base.grid_step, "eyelid grid_step should be denser");
    assert!(lip_opt.grid_step < base.grid_step, "lip grid_step should be denser");
    assert!(elbow_opt.grid_step < base.grid_step, "elbow/forearm grid_step should be denser");
    assert!(eye_opt.simplify_epsilon < base.simplify_epsilon);

    // 验证当构造极低透明孤立 1px 光点触发回退时，回退分辨率可超过旧版 24 上限（最高可达 48）
    let w = 640u32;
    let h = 640u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for &(px, py) in &[(4u32, 4u32), (635u32, 635u32), (4u32, 635u32), (635u32, 4u32)] {
        let idx = ((py * w + px) * 4) as usize;
        rgba[idx] = 255;
        rgba[idx + 1] = 255;
        rgba[idx + 2] = 255;
        rgba[idx + 3] = 6; // 极低透明孤立单像素：无法形成 area > 1 的轮廓，精准进入 fallback_grid_mesh
    }
    let scattered = PsdLayer {
        name: "Faint_Corner_Dust".into(),
        folder_path: vec![],
        left: 0,
        top: 0,
        width: w,
        height: h,
        opacity: 255,
        visible: true,
        clipping: false,
        blend_mode: BlendMode::Normal,
        raw_blend_key: *b"norm",
        rgba,
        layer_id: None,
    };
    let opt = MeshGenOptions {
        grid_step: 14.0,
        ..Default::default()
    };
    let mesh_out = generate_mesh_for_layer(&scattered, &opt);
    assert!(mesh_out.used_fallback, "faint 1px corner dust should trigger high-density fallback");
    // 旧版上限 24 -> 顶点数最多 25*25=625；新版上限 48 -> 顶点数达到 47*47=2209 (> 700)
    assert!(
        mesh_out.positions.len() > 700,
        "fallback resolution cap must be raised above 24 (up to 48), got {} verts",
        mesh_out.positions.len()
    );
}

#[test]
fn test_v4_physics_sway_symmetric_arc_length_dy_negative() {
    let (mut demo_doc, _) = generate_demo_character_psd().unwrap();
    // 追加独立裙摆层一起校验
    demo_doc.layers.push(make_solid_rect_layer(
        "Skirt",
        160,
        460,
        192,
        150,
        [60, 70, 120, 255],
        BlendMode::Normal,
    ));
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    // 针对 5 组摆动通道：HairFront, HairSide(L/R), HairBack, Skirt，全部断言 dy(w=-0.8) ≈ dy(w=+0.8) < 0 !
    let cases = [
        (SemanticPart::HairFront, PARAM_HAIR_FRONT),
        (SemanticPart::HairSide, PARAM_HAIR_SIDE_L),
        (SemanticPart::HairSide, PARAM_HAIR_SIDE_R),
        (SemanticPart::HairBack, PARAM_HAIR_BACK_C),
        (SemanticPart::Skirt, PARAM_SKIRT_SWAY),
    ];

    for (sem, param_id) in cases {
        let mesh = rig
            .meshes
            .iter()
            .find(|m| m.semantic == sem)
            .unwrap_or_else(|| panic!("missing mesh for {sem:?}"));

        let p_zero = rig.default_param_map();
        let mut p_pos = p_zero.clone();
        p_pos.insert(param_id.into(), 0.8);
        let mut p_neg = p_zero.clone();
        p_neg.insert(param_id.into(), -0.8);

        let f0 = RigRuntime::evaluate_with_params(&rig, &p_zero, vec![]);
        let fp = RigRuntime::evaluate_with_params(&rig, &p_pos, vec![]);
        let fn_ = RigRuntime::evaluate_with_params(&rig, &p_neg, vec![]);

        let pts0 = &f0.meshes[f0.mesh_index_by_id[&mesh.id]].positions;
        let ptsp = &fp.meshes[fp.mesh_index_by_id[&mesh.id]].positions;
        let ptsn = &fn_.meshes[fn_.mesh_index_by_id[&mesh.id]].positions;

        // 选取最底部 25% 发梢/裙摆下缘的平均位移，检验物理弧长收起对称性
        let max_y = pts0.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
        let min_y = pts0.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
        let tip_y = min_y + (max_y - min_y) * 0.75;
        let mut sum_dy_pos = 0.0f32;
        let mut sum_dy_neg = 0.0f32;
        let mut sum_dx_pos = 0.0f32;
        let mut sum_dx_neg = 0.0f32;
        let mut count = 0usize;
        for i in 0..pts0.len() {
            if pts0[i][1] >= tip_y {
                sum_dx_pos += ptsp[i][0] - pts0[i][0];
                sum_dx_neg += ptsn[i][0] - pts0[i][0];
                sum_dy_pos += ptsp[i][1] - pts0[i][1];
                sum_dy_neg += ptsn[i][1] - pts0[i][1];
                count += 1;
            }
        }
        assert!(count > 0);
        let dx_p = sum_dx_pos / count as f32;
        let dx_n = sum_dx_neg / count as f32;
        let dy_p = sum_dy_pos / count as f32;
        let dy_n = sum_dy_neg / count as f32;

        assert!(
            dx_p > 0.5 && dx_n < -0.5,
            "{sem:?} ({param_id}) must sway horizontally opposite: dx_p={dx_p}, dx_n={dx_n}"
        );
        assert!(
            dy_p < -0.05 && dy_n < -0.05,
            "{sem:?} ({param_id}) must curl UPWARD (dy < 0) on BOTH positive & negative sway! dy_p={dy_p}, dy_n={dy_n}"
        );
        assert!(
            (dy_p - dy_n).abs() < 0.25,
            "{sem:?} ({param_id}) upward arc-length compensation must be symmetric: dy_p={dy_p}, dy_n={dy_n}"
        );
    }
}

#[test]
fn test_v4_body_pos_scale_and_body_lean_bottom_pivot_anchor() {
    let layers = vec![
        make_solid_rect_layer("Body", 160, 220, 192, 140, [140, 120, 170, 255], BlendMode::Normal),
        make_solid_rect_layer("Skirt", 130, 355, 252, 265, [40, 48, 80, 255], BlendMode::Normal),
        make_solid_rect_layer("Face", 180, 60, 152, 160, [252, 228, 214, 255], BlendMode::Normal),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 640, &AutoRigOptions::default(), None).unwrap();

    let pos_scale = rig
        .deformers
        .iter()
        .find(|d| d.id == "deformer_body_pos_scale")
        .unwrap();
    let lean = rig.deformers.iter().find(|d| d.id == "def_body_lean").unwrap();

    let pivot_y_pos = match &pos_scale.kind {
        DeformerKind::Rotation { rest_origin, .. } => rest_origin[1],
        _ => panic!("expected Rotation"),
    };
    let pivot_y_lean = match &lean.kind {
        DeformerKind::Rotation { rest_origin, .. } => rest_origin[1],
        _ => panic!("expected Rotation"),
    };

    // Body 底缘仅在 y=360，而 Skirt 底缘在 y=620；枢轴必须落在 y≈620 而非 360！
    assert!(
        pivot_y_pos > 610.0 && pivot_y_lean > 610.0,
        "BodyPosScale ({pivot_y_pos}) and BodyLean ({pivot_y_lean}) pivot Y must anchor at Skirt bottom (~620), not torso waist (360)"
    );

    // 验证向右倾身 +15° 时，裙摆最底缘不会反向甩飞（水平偏移 < 3px）
    let mut p0 = rig.default_param_map();
    let f0 = RigRuntime::evaluate_with_params(&rig, &p0, vec![]);
    p0.insert(PARAM_BODY_ANGLE_Z.into(), 15.0);
    let f15 = RigRuntime::evaluate_with_params(&rig, &p0, vec![]);

    let skirt_mesh = rig.meshes.iter().find(|m| m.semantic == SemanticPart::Skirt).unwrap();
    let s0 = &f0.meshes[f0.mesh_index_by_id[&skirt_mesh.id]].positions;
    let s15 = &f15.meshes[f15.mesh_index_by_id[&skirt_mesh.id]].positions;
    let bot_idx = s0
        .iter()
        .enumerate()
        .max_by(|a, b| a.1[1].total_cmp(&b.1[1]))
        .unwrap()
        .0;
    let bot_dx = (s15[bot_idx][0] - s0[bot_idx][0]).abs();
    assert!(
        bot_dx < 3.0,
        "skirt bottom must stay anchored during BodyLean, not kick backward: bot_dx={bot_dx}"
    );
}

#[test]
fn test_v4_iris_preserve_active_and_zero_eye_escape() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    // 1. 验证 def_iris_preserve 不再是 3 份 rest.clone() 空转
    let iris_def = rig
        .deformers
        .iter()
        .find(|d| d.id == "def_iris_preserve")
        .unwrap();
    match &iris_def.kind {
        DeformerKind::Warp {
            rest_points,
            key_grid,
            ..
        } => {
            assert_eq!(key_grid.param_ids.len(), 2, "iris_preserve should react to AngleX & AngleY");
            let max_diff = key_grid
                .entries
                .iter()
                .flat_map(|e| e.value.iter().zip(rest_points.iter()))
                .map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
                .fold(0.0f32, f32::max);
            assert!(
                max_diff > 1.0,
                "def_iris_preserve must contain genuine non-identity perspective compensation, max_diff={max_diff}"
            );
        }
        _ => panic!("def_iris_preserve must be Warp"),
    }

    // 2. 验证 ±35° 转头时瞳孔中心相对眼白漂移严格 < 1.5px
    for deg in [-35.0f32, 35.0f32] {
        let mut p = rig.default_param_map();
        let f0 = RigRuntime::evaluate_with_params(&rig, &p, vec![]);
        p.insert(PARAM_ANGLE_X.into(), deg);
        let ft = RigRuntime::evaluate_with_params(&rig, &p, vec![]);
        let cx = |pts: &[[f32; 2]]| pts.iter().map(|v| v[0]).sum::<f32>() / pts.len().max(1) as f32;
        for (w_sem, i_sem) in [
            (SemanticPart::EyeWhiteLeft, SemanticPart::EyeIrisLeft),
            (SemanticPart::EyeWhiteRight, SemanticPart::EyeIrisRight),
        ] {
            if let (Some(wm), Some(im)) = (
                rig.meshes.iter().find(|m| m.semantic == w_sem),
                rig.meshes.iter().find(|m| m.semantic == i_sem),
            ) {
                let w0 = cx(&f0.meshes[f0.mesh_index_by_id[&wm.id]].positions);
                let i0 = cx(&f0.meshes[f0.mesh_index_by_id[&im.id]].positions);
                let wt = cx(&ft.meshes[ft.mesh_index_by_id[&wm.id]].positions);
                let it = cx(&ft.meshes[ft.mesh_index_by_id[&im.id]].positions);
                let drift = ((it - wt) - (i0 - w0)).abs();
                assert!(
                    drift < 1.5,
                    "iris {i_sem:?} drifted {drift}px from {w_sem:?} at AngleX={deg}°"
                );
            }
        }
    }
}

#[test]
fn test_v4_nose_ear_independent_depth_parallax_and_dynamic_draw_order() {
    let layers = vec![
        make_solid_rect_layer("Body", 140, 320, 230, 260, [130, 120, 170, 255], BlendMode::Normal),
        make_solid_rect_layer("Ear_Right", 136, 175, 32, 56, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Ear_Left", 344, 175, 32, 56, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Face", 160, 100, 192, 210, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Nose", 248, 195, 16, 28, [238, 198, 184, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Upper_L", 350, 330, 48, 110, [150, 130, 175, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Forearm_L", 360, 435, 44, 110, [250, 222, 206, 255], BlendMode::Normal),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 640, &AutoRigOptions::default(), None).unwrap();

    assert!(rig.deformers.iter().any(|d| d.id == "def_nose_parallax"));
    assert!(rig.deformers.iter().any(|d| d.id == "def_ear_left_parallax"));
    assert!(rig.deformers.iter().any(|d| d.id == "def_ear_right_parallax"));

    let face_m = rig.meshes.iter().find(|m| m.semantic == SemanticPart::Face).unwrap();
    let nose_m = rig.meshes.iter().find(|m| m.semantic == SemanticPart::Nose).unwrap();
    let ear_l = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EarLeft).unwrap();
    let ear_r = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EarRight).unwrap();
    let fore_l = rig.meshes.iter().find(|m| m.semantic == SemanticPart::ArmForearmLeft).unwrap();

    assert_eq!(nose_m.parent_deformer_id.as_deref(), Some("def_nose_parallax"));
    assert_eq!(ear_l.parent_deformer_id.as_deref(), Some("def_ear_left_parallax"));
    assert_eq!(ear_r.parent_deformer_id.as_deref(), Some("def_ear_right_parallax"));

    let p0 = rig.default_param_map();
    let mut p_pos = p0.clone();
    p_pos.insert(PARAM_ANGLE_X.into(), 30.0);
    let mut p_neg = p0.clone();
    p_neg.insert(PARAM_ANGLE_X.into(), -30.0);
    let mut p_arm = p0.clone();
    p_arm.insert(PARAM_ARM_L_SHOULDER.into(), 60.0);
    p_arm.insert(PARAM_ARM_L_ELBOW.into(), 65.0);

    let f0 = RigRuntime::evaluate_with_params(&rig, &p0, vec![]);
    let fp = RigRuntime::evaluate_with_params(&rig, &p_pos, vec![]);
    let fn_ = RigRuntime::evaluate_with_params(&rig, &p_neg, vec![]);
    let fa = RigRuntime::evaluate_with_params(&rig, &p_arm, vec![]);

    let mean_x = |f: &studio_rig::eval::EvaluatedFrame, id: &str| {
        let pts = &f.meshes[f.mesh_index_by_id[id]].positions;
        pts.iter().map(|v| v[0]).sum::<f32>() / pts.len().max(1) as f32
    };
    let face_dx = mean_x(&fp, &face_m.id) - mean_x(&f0, &face_m.id);
    let nose_dx = mean_x(&fp, &nose_m.id) - mean_x(&f0, &nose_m.id);
    let ear_l_dx = mean_x(&fp, &ear_l.id) - mean_x(&f0, &ear_l.id);

    // 鼻尖前凸视差 > 脸颊中心，脑后耳反向或显著小于脸颊中心
    assert!(
        nose_dx > face_dx + 2.0,
        "nose must exhibit stronger forward parallax than face: nose_dx={nose_dx}, face_dx={face_dx}"
    );
    assert!(
        ear_l_dx < face_dx - 2.0,
        "ear must exhibit rear-head counter-parallax relative to face: ear_l_dx={ear_l_dx}, face_dx={face_dx}"
    );

    // 动态 draw_order_grid 校验：转头左右耳层级翻转 + 抬臂前臂层级跃升
    let el_ord_pos = fp.meshes[fp.mesh_index_by_id[&ear_l.id]].draw_order;
    let el_ord_neg = fn_.meshes[fn_.mesh_index_by_id[&ear_l.id]].draw_order;
    let er_ord_pos = fp.meshes[fp.mesh_index_by_id[&ear_r.id]].draw_order;
    let er_ord_neg = fn_.meshes[fn_.mesh_index_by_id[&ear_r.id]].draw_order;
    assert!(
        el_ord_neg > el_ord_pos && er_ord_pos > er_ord_neg,
        "ears must dynamically swap draw_order on head turn: L=({el_ord_neg},{el_ord_pos}), R=({er_ord_pos},{er_ord_neg})"
    );

    let fore_ord_rest = f0.meshes[f0.mesh_index_by_id[&fore_l.id]].draw_order;
    let fore_ord_raised = fa.meshes[fa.mesh_index_by_id[&fore_l.id]].draw_order;
    assert!(
        fore_ord_raised >= fore_ord_rest + 70.0,
        "raised forearm must jump draw_order above torso: rest={fore_ord_rest}, raised={fore_ord_raised}"
    );
}

#[test]
fn test_v4_blend_mode_screen_psd_roundtrip_and_industrial_pack() {
    // 1. 直接 PSD 编解码校验 BlendMode::Screen (scrn) 与 BlendMode::Add (lddg) 不再混淆
    let doc = PsdDocument {
        width: 32,
        height: 32,
        layers: vec![
            make_solid_rect_layer("Base", 0, 0, 32, 32, [100, 100, 100, 255], BlendMode::Normal),
            make_solid_rect_layer("Glow_Screen", 4, 4, 24, 24, [120, 140, 200, 255], BlendMode::Screen),
            make_solid_rect_layer("Spark_Add", 8, 8, 16, 16, [80, 90, 110, 255], BlendMode::Add),
            make_solid_rect_layer("Shadow_Mul", 0, 0, 32, 32, [180, 160, 190, 255], BlendMode::Multiply),
        ],
    };
    let bytes = write_psd(&doc).unwrap();
    let parsed = read_psd(&bytes).unwrap();
    assert_eq!(parsed.layers[0].blend_mode, BlendMode::Normal);
    assert_eq!(parsed.layers[1].blend_mode, BlendMode::Screen);
    assert_eq!(parsed.layers[2].blend_mode, BlendMode::Add);
    assert_eq!(parsed.layers[3].blend_mode, BlendMode::Multiply);

    // 2. 工业目录打包自动识别阴影层 Multiply 与高光层 Screen，并支持 manifest 显式字段
    let tmp = make_temp_dir("industrial_blend");
    let layers_dir = tmp.join("layers");
    fs::create_dir_all(&layers_dir).unwrap();
    let solid = image::RgbaImage::from_pixel(32, 32, image::Rgba([160, 140, 200, 255]));
    for fname in ["face.png", "hair_shadow.png", "neck_shadow.png", "eye_highlight.png", "custom_add.png"] {
        solid.save(layers_dir.join(fname)).unwrap();
    }
    let manifest = serde_json::json!({
        "width": 32,
        "height": 32,
        "layers": [
            { "index": 1, "name": "Face", "file": "face.png", "left": 0, "top": 0, "clipping": false },
            { "index": 2, "name": "Hair_Shadow", "file": "hair_shadow.png", "left": 0, "top": 0, "clipping": true },
            { "index": 3, "name": "Neck_Shadow", "file": "neck_shadow.png", "left": 0, "top": 0, "clipping": false },
            { "index": 4, "name": "Eye_Highlight", "file": "eye_highlight.png", "left": 0, "top": 0, "clipping": false },
            { "index": 5, "name": "Custom_Glow", "file": "custom_add.png", "left": 0, "top": 0, "clipping": false, "blend_mode": "add", "opacity": 200 }
        ]
    });
    fs::write(tmp.join("layers_manifest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();

    let (packed_doc, packed_bytes) = pack_industrial_layers_dir_to_psd(&tmp).unwrap();
    let _ = fs::remove_dir_all(&tmp);
    let reparsed = read_psd(&packed_bytes).unwrap();
    assert_eq!(packed_doc.layers.len(), 5);
    assert_eq!(reparsed.layers[0].blend_mode, BlendMode::Normal);
    assert_eq!(reparsed.layers[1].blend_mode, BlendMode::Multiply);
    assert_eq!(reparsed.layers[2].blend_mode, BlendMode::Multiply);
    assert_eq!(reparsed.layers[3].blend_mode, BlendMode::Screen);
    assert_eq!(reparsed.layers[4].blend_mode, BlendMode::Add);
    assert_eq!(reparsed.layers[4].opacity, 200);
}

#[test]
fn test_v4_cpu_rasterizer_screen_and_transparent_safe_multiply() {
    // 验证：
    // 1) Screen: 128/255 (~0.502) screen 128/255 (~0.502) = 1 - (1-0.502)^2 ≈ 0.752 (~192)
    // 2) Multiply 在不透明底色上：200/255 * 128/255 ≈ 100
    // 3) Multiply 在透明区域 (dst_a=0) 上必须保持完全透明，绝不产生黑污！
    let layers = vec![
        make_solid_rect_layer("Base_Left", 0, 0, 32, 64, [128, 200, 128, 255], BlendMode::Normal),
        make_solid_rect_layer("Overlay_Screen", 0, 0, 16, 64, [128, 0, 0, 255], BlendMode::Screen),
        make_solid_rect_layer("Shadow_Mul", 16, 0, 48, 64, [128, 128, 128, 255], BlendMode::Multiply),
    ];
    let rig = auto_rig_from_layers(&layers, 64, 64, &AutoRigOptions::default(), None).unwrap();
    let eval = RigRuntime::from_document(&rig).evaluate(&rig, vec![]);
    let rgba = render_frame_rgba(&rig, &eval, 64, 64).unwrap();

    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 64 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };

    // Screen 区 (x=8, y=32): R = 1 - (1-0.502)*(1-0.502) ≈ 192
    let p_scr = px(8, 32);
    assert!(
        (p_scr[0] as i32 - 192).abs() <= 4 && p_scr[3] == 255,
        "Screen blend pixel mismatch: {p_scr:?}"
    );
    // Multiply 叠在有底色区 (x=24, y=32): G = 200 * 128 / 255 ≈ 100
    let p_mul_solid = px(24, 32);
    assert!(
        (p_mul_solid[1] as i32 - 100).abs() <= 4 && p_mul_solid[3] == 255,
        "Multiply on opaque base mismatch: {p_mul_solid:?}"
    );
    // Multiply 叠在透明底区 (x=48, y=32): 必须保持全透明 Alpha == 0
    let p_mul_trans = px(48, 32);
    assert_eq!(
        p_mul_trans[3], 0,
        "Multiply over transparent background must stay transparent (no dark stain), got {p_mul_trans:?}"
    );
}

#[test]
fn test_v4_ambient_light_config_tint_rim_and_bottom_fade() {
    let layers = vec![make_solid_rect_layer(
        "Card",
        8,
        0,
        48,
        64,
        [200, 200, 200, 255],
        BlendMode::Normal,
    )];
    let rig = auto_rig_from_layers(&layers, 64, 64, &AutoRigOptions::default(), None).unwrap();
    let eval = RigRuntime::from_document(&rig).evaluate(&rig, vec![]);
    let raster = CpuRasterizer::from_document(&rig).unwrap();

    let ambient = AmbientLightConfig {
        multiply: [0.5, 0.8, 1.0],
        screen: [0.0, 0.0, 0.2],
        bottom_fade_start: 0.65,
        bottom_fade_end: 0.95,
        rim_color: [0.4, 0.7, 1.0, 0.3],
    };
    let rgba = raster
        .render_rgba_with_ambient(&rig, &eval, 64, 64, None, ambient)
        .unwrap();

    let px = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 64 + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };

    // 顶部内部像素应受冷蓝环境光染色（B > G > R）且不透明
    let top = px(32, 12);
    assert_eq!(top[3], 255);
    assert!(
        top[2] > top[1] && top[1] > top[0],
        "cool ambient tint should yield B > G > R, got {top:?}"
    );
    // 底部羽化中段 (y=51, norm≈0.80) 半透明，最底端 (y=62, norm≈0.97) 羽化消失
    let mid_fade = px(32, 51);
    let end_fade = px(32, 62);
    assert!(
        mid_fade[3] > 20 && mid_fade[3] < 235,
        "bottom_fade mid should be smoothly feathered, got alpha={}",
        mid_fade[3]
    );
    assert_eq!(end_fade[3], 0, "bottom_fade end should fully fade out");
    // 背景透明区不被 ambient 污染
    assert_eq!(px(2, 12)[3], 0);
}

#[test]
fn test_v4_cotangent_harmonic_weights_bounds_and_concave_gap_isolation() {
    // 构造 U 形网格（底部横梁 + 左臂与右臂之间有真实凹缝，欧氏距离很近但网格拓扑不直连）：
    // 左臂 x ∈ [0..20], 右臂 x ∈ [26..46]（仅相隔 6px 凹缝！），仅在底部 y ∈ [80..100] 连通
    let mut positions: Vec<Point2> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let cols = 10usize; // x = 0,5,10,15,20 | 26,31,36,41,46
    let rows = 11usize; // y = 0,10,...,100
    let xs = [0.0f32, 5.0, 10.0, 15.0, 20.0, 26.0, 31.0, 36.0, 41.0, 46.0];
    for r in 0..rows {
        let y = r as f32 * 10.0;
        for &x in &xs {
            positions.push([x, y]);
        }
    }
    for r in 0..(rows - 1) {
        for c in 0..(cols - 1) {
            // 凹缝位于 c == 4 (x=20..26)，仅在最底部 2 行 (r >= 8) 桥接连通！
            if c == 4 && r < 8 {
                continue;
            }
            let a = (r * cols + c) as u32;
            let b = (r * cols + c + 1) as u32;
            let d = ((r + 1) * cols + c) as u32;
            let e = ((r + 1) * cols + c + 1) as u32;
            indices.extend_from_slice(&[a, b, e, a, e, d]);
        }
    }

    let bones = vec![
        BoneDef {
            id: "left_prong".into(),
            name: "Left".into(),
            parent_bone_index: None,
            head: [10.0, 85.0],
            tail: [10.0, 10.0],
            param_id: None,
            angle_scale: 1.0,
            deformer_id: None,
        },
        BoneDef {
            id: "right_prong".into(),
            name: "Right".into(),
            parent_bone_index: None,
            head: [36.0, 85.0],
            tail: [36.0, 10.0],
            param_id: None,
            angle_scale: 1.0,
            deformer_id: None,
        },
    ];

    let weights = compute_harmonic_weights(&positions, &indices, &bones);
    assert_eq!(weights.len(), positions.len());

    // 1. 全顶点非负性与严格归一化
    for (vi, w) in weights.iter().enumerate() {
        let sum: f32 = w.influences.iter().map(|(_, v)| *v).sum();
        assert!(
            (sum - 1.0).abs() < 1e-4,
            "vertex {vi} harmonic weights sum={sum} != 1.0"
        );
        for &(_, val) in &w.influences {
            assert!(
                (-1e-6..=1.0 + 1e-6).contains(&val),
                "vertex {vi} weight {val} out of [0, 1]"
            );
        }
    }

    // 2. 凹缝隔离校验：左臂顶部内缘 (x=20, y=10) 虽离右臂仅 6px，但对右臂骨骼权重必须极低 (< 0.10)！
    let left_gap_tip = 1 * cols + 4; // (20, 10)
    let right_gap_tip = 1 * cols + 5; // (26, 10)
    let w_of = |vi: usize, bi: u16| -> f32 {
        weights[vi]
            .influences
            .iter()
            .find(|(b, _)| *b == bi)
            .map(|(_, w)| *w)
            .unwrap_or(0.0)
    };
    assert!(
        w_of(left_gap_tip, 0) > 0.90 && w_of(left_gap_tip, 1) < 0.10,
        "harmonic weights must NOT bleed across concave slit onto left tip: {:?}",
        weights[left_gap_tip].influences
    );
    assert!(
        w_of(right_gap_tip, 1) > 0.90 && w_of(right_gap_tip, 0) < 0.10,
        "harmonic weights must NOT bleed across concave slit onto right tip: {:?}",
        weights[right_gap_tip].influences
    );
}

#[test]
fn test_v4_dual_complex_skinning_120deg_elbow_volume_preservation() {
    // 构造 2 节手臂管状网格（肩 (0,0) -> 肘 (0,100) -> 腕 (0,200)），肘部弯曲 120°
    let elbow = [0.0f32, 100.0];
    let outer_elbow_v = [20.0f32, 100.0]; // 距肘心 20px 的肘部外侧表皮顶点
    let positions = vec![[0.0, 0.0], outer_elbow_v, [0.0, 200.0]];
    let weights = vec![
        studio_rig::skinning::VertexSkinWeight { influences: vec![(0, 1.0)] },
        // 肘关节正中 50/50 权重：LBS 在 120° 弯曲时半径会塌缩到 cos(60°)=0.5 倍！
        studio_rig::skinning::VertexSkinWeight { influences: vec![(0, 0.5), (1, 0.5)] },
        studio_rig::skinning::VertexSkinWeight { influences: vec![(1, 1.0)] },
    ];
    let bones = vec![
        BoneDef {
            id: "upper".into(),
            name: "Upper".into(),
            parent_bone_index: None,
            head: [0.0, 0.0],
            tail: elbow,
            param_id: Some(PARAM_ARM_L_SHOULDER.into()),
            angle_scale: 1.0,
            deformer_id: None,
        },
        BoneDef {
            id: "forearm".into(),
            name: "Forearm".into(),
            parent_bone_index: Some(0),
            head: elbow,
            tail: [0.0, 200.0],
            param_id: Some(PARAM_ARM_L_ELBOW.into()),
            angle_scale: 1.0,
            deformer_id: None,
        },
    ];

    let binding_dcs = SkinBinding {
        bones: bones.clone(),
        weights: weights.clone(),
        use_dual_complex: true,
    };
    let binding_lbs = SkinBinding {
        bones,
        weights,
        use_dual_complex: false,
    };

    let q_upper = DualComplex2D::identity();
    let q_forearm = DualComplex2D::from_pivot_rotation(elbow, 120.0f32.to_radians(), [0.0, 0.0]);
    let world_dq = vec![q_upper, q_forearm];

    let out_dcs = deform_mesh_dcs(&positions, &binding_dcs, &world_dq);
    let out_lbs = deform_mesh_dcs(&positions, &binding_lbs, &world_dq);

    let r_rest = (outer_elbow_v[0] - elbow[0]).hypot(outer_elbow_v[1] - elbow[1]);
    let r_dcs = (out_dcs[1][0] - elbow[0]).hypot(out_dcs[1][1] - elbow[1]);
    let r_lbs = (out_lbs[1][0] - elbow[0]).hypot(out_lbs[1][1] - elbow[1]);

    // 120° 屈肘时 LBS 半径塌缩到 50% (10px)，而 2D Dual-Complex Skinning 保持 100% 体积 (20px)！
    assert!(
        (r_dcs - r_rest).abs() < 0.05,
        "2D Dual-Complex Skinning must preserve 100% elbow radius at 120° bend: rest={r_rest}, dcs={r_dcs}"
    );
    assert!(
        r_lbs < r_rest * 0.55,
        "LBS baseline should collapse around cos(60°)=0.5, got lbs={r_lbs}"
    );

    // 验证通过 attach_arm_dual_complex_skinning + eval.rs 端到端求值畅通无误
    let mut arm_mesh = ArtMesh {
        id: "arm_single".into(),
        name: "ArmSingle".into(),
        texture_id: "t".into(),
        parent_deformer_id: None,
        render_group_id: None,
        semantic: SemanticPart::ArmUpperLeft,
        positions: vec![
            [-16.0, 0.0], [16.0, 0.0],
            [-16.0, 100.0], [16.0, 100.0],
            [-16.0, 200.0], [16.0, 200.0],
        ],
        uvs: vec![[0.0, 0.0]; 6],
        indices: vec![0, 1, 3, 0, 3, 2, 2, 3, 5, 2, 5, 4],
        key_grid: KeyGrid::empty(),
        blend_bindings: vec![],
        draw_order: 10,
        draw_order_grid: None,
        opacity: 1.0,
        opacity_grid: None,
        multiply_color: [1.0; 4],
        screen_color: [0.0; 4],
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
    let chain = studio_rig::ik::IkChainDef {
        id: "ik_test".into(),
        name: "Test".into(),
        is_char_left: true,
        shoulder_deformer_id: "none_sh".into(),
        elbow_deformer_id: "none_el".into(),
        rest_shoulder: [0.0, 0.0],
        rest_elbow: [0.0, 100.0],
        rest_wrist: [0.0, 200.0],
        pole_sign: 1.0,
        soft_ratio: 0.92,
        target_x_param: PARAM_ARM_L_IK_X.into(),
        target_y_param: PARAM_ARM_L_IK_Y.into(),
        weight_param: PARAM_ARM_L_IK_WEIGHT.into(),
        shoulder_param: PARAM_ARM_L_SHOULDER.into(),
        elbow_param: PARAM_ARM_L_ELBOW.into(),
        workspace_radius: 190.0,
    };
    attach_arm_dual_complex_skinning(&mut arm_mesh, &chain);
    assert!(arm_mesh.skin_binding.is_some());
    let doc = SoulRigDocument {
        schema_version: SOULRIG_SCHEMA_VERSION.into(),
        id: "dcs_eval".into(),
        name: "DCS".into(),
        created_at: String::new(),
        updated_at: String::new(),
        canvas: CanvasMeta::new(256, 256),
        textures: vec![],
        parameters: vec![
            ParameterDef::new(PARAM_ARM_L_SHOULDER, "Sh", -90.0, 0.0, 120.0, "Limbs"),
            ParameterDef::new(PARAM_ARM_L_ELBOW, "El", -110.0, 0.0, 110.0, "Limbs"),
        ],
        deformers: vec![],
        meshes: vec![arm_mesh],
        render_groups: vec![],
        physics_groups: vec![],
        ik_chains: vec![],
        proxy_head_shell: None,
        colliders: vec![],
        glue_bindings: vec![],
        expressions: vec![],
        behavior: BehaviorConfig::default(),
        layers: vec![],
        metadata: Default::default(),
    };
    assert!(doc.validate().is_ok());
    let mut rt = RigRuntime::from_document(&doc);
    let rest_f = rt.evaluate(&doc, vec![]);
    rt.set_param(&doc, PARAM_ARM_L_ELBOW, 110.0);
    let bent_f = rt.evaluate(&doc, vec![]);
    let wrist_disp = (bent_f.meshes[0].positions[5][0] - rest_f.meshes[0].positions[5][0])
        .hypot(bent_f.meshes[0].positions[5][1] - rest_f.meshes[0].positions[5][1]);
    assert!(wrist_disp > 50.0, "SkinBinding in eval.rs must deform arm mesh, disp={wrist_disp}");
}

#[test]
fn test_v4_two_bone_soft_ik_accuracy_no_pop_and_pole_lock() {
    let l1 = 100.0f32;
    let l2 = 90.0f32;
    let max_reach = l1 + l2;

    // 1. 工作空间内部（d < 0.92*(L1+L2)）精确到达目标点
    let target_in = [75.0f32, 95.0f32];
    let sol = solve_two_bone_soft_ik(TwoBoneIkInput {
        root: [0.0, 0.0],
        target: target_in,
        l1,
        l2,
        pole_sign: 1.0,
        soft_ratio: 0.92,
    });
    let err = (sol.end_pos[0] - target_in[0]).hypot(sol.end_pos[1] - target_in[1]);
    assert!(err < 1e-2, "analytical Soft-IK reach error must be < 0.01px, got {err}");
    // 校验两段骨长精确守恒
    let e_len = sol.elbow_pos[0].hypot(sol.elbow_pos[1]);
    let w_len = (sol.end_pos[0] - sol.elbow_pos[0]).hypot(sol.end_pos[1] - sol.elbow_pos[1]);
    assert!((e_len - l1).abs() < 1e-2 && (w_len - l2).abs() < 1e-2);

    // 2. 跨越 0.92*(L1+L2) 到超伸 1.5*(L1+L2) 全程 C1 光滑无弹跳（无速度尖峰 Pop）+ pole_sign 恒定
    let mut prev_elbow_ang: Option<f32> = None;
    let mut max_step_deg = 0.0f32;
    for i in 0..=80 {
        let d = max_reach * (0.70 + 0.80 * (i as f32 / 80.0));
        let s = solve_two_bone_soft_ik(TwoBoneIkInput {
            root: [0.0, 0.0],
            target: [d, 0.0],
            l1,
            l2,
            pole_sign: 1.0,
            soft_ratio: 0.92,
        });
        assert!(s.elbow_local_rad >= 0.0, "pole_sign=+1 must keep elbow bend >= 0");
        assert!(s.effective_dist < max_reach, "soft clamp must asymptotically stay below L1+L2");
        if let Some(prev) = prev_elbow_ang {
            max_step_deg = max_step_deg.max((s.elbow_local_rad - prev).abs().to_degrees());
        }
        prev_elbow_ang = Some(s.elbow_local_rad);
    }
    assert!(
        max_step_deg < 6.5,
        "Soft-IK must eliminate straight-arm elbow pop, max step={max_step_deg}°"
    );

    // 3. 验证 eval.rs 中 ParamArmLIKWeight 驱动真实肩肘角度并平滑融合 FK/IK
    let layers = vec![
        make_solid_rect_layer("Body", 160, 200, 192, 220, [130, 120, 170, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Upper_L", 340, 220, 44, 100, [150, 130, 175, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Forearm_L", 344, 315, 40, 95, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Hand_L", 344, 405, 36, 36, [250, 222, 206, 255], BlendMode::Normal),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 640, &AutoRigOptions::default(), None).unwrap();
    assert!(!rig.ik_chains.is_empty(), "auto_rig must emit IkChainDef for arm");

    let hand_m = rig.meshes.iter().find(|m| m.semantic == SemanticPart::HandLeft).unwrap();
    let mut p_fk = rig.default_param_map();
    let f_fk = RigRuntime::evaluate_with_params(&rig, &p_fk, vec![]);

    p_fk.insert(PARAM_ARM_L_IK_X.into(), 0.75);
    p_fk.insert(PARAM_ARM_L_IK_Y.into(), 0.70);
    p_fk.insert(PARAM_ARM_L_IK_WEIGHT.into(), 0.5);
    let f_half = RigRuntime::evaluate_with_params(&rig, &p_fk, vec![]);

    p_fk.insert(PARAM_ARM_L_IK_WEIGHT.into(), 1.0);
    let f_ik = RigRuntime::evaluate_with_params(&rig, &p_fk, vec![]);

    let cy = |f: &studio_rig::eval::EvaluatedFrame| {
        let pts = &f.meshes[f.mesh_index_by_id[&hand_m.id]].positions;
        pts.iter().map(|v| v[1]).sum::<f32>() / pts.len().max(1) as f32
    };
    let y_fk = cy(&f_fk);
    let y_half = cy(&f_half);
    let y_ik = cy(&f_ik);
    assert!(
        y_ik < y_fk - 30.0 && y_half < y_fk && y_half > y_ik,
        "Soft-IK weight must smoothly lift hand toward IK target: fk={y_fk}, half={y_half}, ik={y_ik}"
    );
}

#[test]
fn test_v4_fabrik_multi_segment_chain_and_angle_limit() {
    let joints = vec![[0.0, 0.0], [0.0, 40.0], [0.0, 80.0], [0.0, 120.0], [0.0, 160.0]];
    let target = [95.0, 75.0];
    let out = solve_fabrik(&joints, target, true, None, 0.05, 24);
    assert_eq!(out.len(), joints.len());
    // 根节点严格锁定，末端精度达标，每节长度严格守恒
    assert!((out[0][0] - 0.0).abs() < 1e-4 && (out[0][1] - 0.0).abs() < 1e-4);
    let err = (out[4][0] - target[0]).hypot(out[4][1] - target[1]);
    assert!(err < 0.2, "FABRIK should converge within tolerance, err={err}");
    for i in 0..4 {
        let seg = (out[i + 1][0] - out[i][0]).hypot(out[i + 1][1] - out[i][1]);
        assert!((seg - 40.0).abs() < 0.1, "segment {i} length changed: {seg}");
    }

    // 带最大弯折角限位测试
    let limited = solve_fabrik(&joints, [80.0, 20.0], true, Some(0.45), 0.05, 24);
    for i in 1..4 {
        let a0 = (limited[i][1] - limited[i - 1][1]).atan2(limited[i][0] - limited[i - 1][0]);
        let a1 = (limited[i + 1][1] - limited[i][1]).atan2(limited[i + 1][0] - limited[i][0]);
        let mut diff = a1 - a0;
        while diff > std::f32::consts::PI {
            diff -= std::f32::consts::TAU;
        }
        while diff < -std::f32::consts::PI {
            diff += std::f32::consts::TAU;
        }
        assert!(
            diff.abs() <= 0.48,
            "FABRIK max_bend_rad limit violated at joint {i}: diff={diff}"
        );
    }
}

#[test]
fn test_v4_commercial_60_plus_layers_four_language_semantics() {
    // 覆盖 60+ 商业级分层（中/英/日/韩 4 语种 + 全部新语义部件 + 手势槽 0..=5）
    let specs: Vec<(&str, i32, SemanticPart)> = vec![
        ("Hair_Back_L", 350, SemanticPart::HairBackLeft),
        ("Hair_Back_C", 256, SemanticPart::HairBackCenter),
        ("Hair_Back_R", 140, SemanticPart::HairBackRight),
        ("後髪_左", 350, SemanticPart::HairBackLeft),
        ("Body", 256, SemanticPart::Body),
        ("Skirt", 256, SemanticPart::Skirt),
        ("Neck", 256, SemanticPart::Neck),
        ("Neck_Shadow", 256, SemanticPart::NeckShadow),
        ("脖子阴影", 256, SemanticPart::NeckShadow),
        ("Shoulder_Cap_L", 360, SemanticPart::ShoulderCapLeft),
        ("Shoulder_Cap_R", 140, SemanticPart::ShoulderCapRight),
        ("Arm_Upper_L", 360, SemanticPart::ArmUpperLeft),
        ("Arm_Upper_R", 140, SemanticPart::ArmUpperRight),
        ("Arm_Forearm_L", 360, SemanticPart::ArmForearmLeft),
        ("Arm_Forearm_R", 140, SemanticPart::ArmForearmRight),
        ("Sleeve_Cuff_L", 360, SemanticPart::SleeveCuffLeft),
        ("袖口_右", 140, SemanticPart::SleeveCuffRight),
        ("Arm_Wrist_L", 360, SemanticPart::ArmWristLeft),
        ("手腕_R", 140, SemanticPart::ArmWristRight),
        ("Hand_L", 360, SemanticPart::HandLeft),
        ("Hand_R", 140, SemanticPart::HandRight),
        ("Hand_Gesture_L_0", 360, SemanticPart::HandGestureSlot { side: BodySide::Left, slot_index: 0 }),
        ("Hand_Gesture_L_1", 360, SemanticPart::HandGestureSlot { side: BodySide::Left, slot_index: 1 }),
        ("Hand_Gesture_L_2", 360, SemanticPart::HandGestureSlot { side: BodySide::Left, slot_index: 2 }),
        ("Hand_Gesture_L_3", 360, SemanticPart::HandGestureSlot { side: BodySide::Left, slot_index: 3 }),
        ("Hand_Gesture_L_4", 360, SemanticPart::HandGestureSlot { side: BodySide::Left, slot_index: 4 }),
        ("Hand_Gesture_L_5", 360, SemanticPart::HandGestureSlot { side: BodySide::Left, slot_index: 5 }),
        ("手势_R_0", 140, SemanticPart::HandGestureSlot { side: BodySide::Right, slot_index: 0 }),
        ("手势_R_1", 140, SemanticPart::HandGestureSlot { side: BodySide::Right, slot_index: 1 }),
        ("手势_R_2", 140, SemanticPart::HandGestureSlot { side: BodySide::Right, slot_index: 2 }),
        ("Ear_L", 350, SemanticPart::EarLeft),
        ("Ear_R", 150, SemanticPart::EarRight),
        ("Face", 256, SemanticPart::Face),
        ("Hair_Shadow", 256, SemanticPart::HairShadow),
        ("刘海阴影", 256, SemanticPart::HairShadow),
        ("Blush", 256, SemanticPart::Blush),
        ("Nose", 256, SemanticPart::Nose),
        ("Eye_White_L", 300, SemanticPart::EyeWhiteLeft),
        ("Eye_White_R", 200, SemanticPart::EyeWhiteRight),
        ("Eye_Sclera_Shadow_L", 300, SemanticPart::EyeScleraShadowLeft),
        ("眼白阴影_R", 200, SemanticPart::EyeScleraShadowRight),
        ("Eye_Iris_L", 300, SemanticPart::EyeIrisLeft),
        ("Eye_Iris_R", 200, SemanticPart::EyeIrisRight),
        ("Eye_Pupil_L", 300, SemanticPart::EyePupilLeft),
        ("瞳仁_R", 200, SemanticPart::EyePupilRight),
        ("Eye_Highlight_L", 300, SemanticPart::EyeHighlightLeft),
        ("Eye_Highlight_R", 200, SemanticPart::EyeHighlightRight),
        ("Eye_Lash_L", 300, SemanticPart::EyeLashLeft),
        ("Eye_Lash_R", 200, SemanticPart::EyeLashRight),
        ("Eye_Lash_Lower_L", 300, SemanticPart::EyeLashLowerLeft),
        ("下睫毛_R", 200, SemanticPart::EyeLashLowerRight),
        ("Eyelid_Skin_Upper_L", 300, SemanticPart::EyelidSkinUpperLeft),
        ("上眼睑肉色_R", 200, SemanticPart::EyelidSkinUpperRight),
        ("Eyelid_Skin_Lower_L", 300, SemanticPart::EyelidSkinLowerLeft),
        ("下眼睑肉色_R", 200, SemanticPart::EyelidSkinLowerRight),
        ("Eyelid_Crease_L", 300, SemanticPart::EyelidCreaseLeft),
        ("双眼皮_R", 200, SemanticPart::EyelidCreaseRight),
        ("Mouth_Interior", 256, SemanticPart::MouthInterior),
        ("Teeth_Upper", 256, SemanticPart::TeethUpper),
        ("下牙", 256, SemanticPart::TeethLower),
        ("Tongue", 256, SemanticPart::Tongue),
        ("Mouth_Upper_Skin", 256, SemanticPart::MouthUpperSkin),
        ("下唇肉色", 256, SemanticPart::MouthLowerSkin),
        ("Eyebrow_L", 300, SemanticPart::EyebrowLeft),
        ("Eyebrow_R", 200, SemanticPart::EyebrowRight),
        ("Hair_Front_Center", 256, SemanticPart::HairFrontCenter),
        ("Hair_Front_L", 310, SemanticPart::HairFrontLeft),
        ("Hair_Front_R", 190, SemanticPart::HairFrontRight),
        ("Ahoge", 256, SemanticPart::Ahoge),
        ("呆毛", 256, SemanticPart::Ahoge),
        ("Hair_Side_Inner_L", 330, SemanticPart::HairSideInnerLeft),
        ("Hair_Side_Outer_R", 170, SemanticPart::HairSideOuterRight),
        ("Accessory_Butterfly", 320, SemanticPart::Accessory),
        ("Accessory_Chain", 320, SemanticPart::AccessoryChain),
        ("蝶翼银吊链", 320, SemanticPart::AccessoryChain),
    ];
    assert!(specs.len() >= 65, "commercial spec suite must cover 60+ layers");

    let layers: Vec<PsdLayer> = specs
        .iter()
        .map(|(name, x, _)| {
            make_solid_rect_layer(name, *x - 12, 120, 24, 24, [200, 200, 200, 255], BlendMode::Normal)
        })
        .collect();
    let matches = classify_layers(&layers, 512, &[]);
    for ((name, _, expected), m) in specs.iter().zip(matches.iter()) {
        assert_eq!(
            m.part, *expected,
            "layer '{name}' expected {expected:?}, got {:?} (matched_by={})",
            m.part, m.matched_by
        );
    }
}

#[test]
fn test_v4_commercial_autorig_hand_gestures_crossfade_eyelid_mouth_and_shadows() {
    let layers = vec![
        make_solid_rect_layer("Hair_Back_L", 280, 120, 120, 400, [50, 60, 120, 255], BlendMode::Normal),
        make_solid_rect_layer("Hair_Back_C", 196, 120, 120, 420, [50, 60, 120, 255], BlendMode::Normal),
        make_solid_rect_layer("Hair_Back_R", 112, 120, 120, 400, [50, 60, 120, 255], BlendMode::Normal),
        make_solid_rect_layer("Body", 170, 310, 172, 160, [130, 120, 170, 255], BlendMode::Normal),
        make_solid_rect_layer("Skirt", 140, 465, 232, 160, [40, 48, 84, 255], BlendMode::Normal),
        make_solid_rect_layer("Neck", 232, 265, 48, 60, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Neck_Shadow", 232, 265, 48, 28, [180, 140, 150, 200], BlendMode::Normal),
        make_solid_rect_layer("Shoulder_Cap_L", 336, 312, 34, 34, [150, 130, 180, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Upper_L", 342, 326, 38, 95, [150, 130, 180, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Forearm_L", 348, 415, 36, 90, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Sleeve_Cuff_L", 344, 480, 44, 32, [235, 238, 248, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Wrist_L", 352, 502, 26, 18, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Hand_Gesture_L_0", 348, 516, 34, 38, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Hand_Gesture_L_1", 348, 516, 34, 38, [250, 220, 204, 255], BlendMode::Normal),
        make_solid_rect_layer("Hand_Gesture_L_2", 348, 516, 34, 38, [250, 218, 202, 255], BlendMode::Normal),
        make_solid_rect_layer("Face", 172, 110, 168, 175, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Hair_Shadow", 178, 120, 156, 56, [185, 160, 178, 180], BlendMode::Normal),
        make_solid_rect_layer("Eye_White_L", 278, 175, 42, 32, [255, 255, 255, 255], BlendMode::Normal),
        make_solid_rect_layer("Eye_Sclera_Shadow_L", 278, 175, 42, 12, [190, 195, 215, 200], BlendMode::Normal),
        make_solid_rect_layer("Eye_Iris_L", 288, 178, 22, 24, [70, 100, 180, 255], BlendMode::Normal),
        make_solid_rect_layer("Eye_Pupil_L", 294, 184, 10, 10, [20, 30, 60, 255], BlendMode::Normal),
        make_solid_rect_layer("Eye_Highlight_L", 296, 180, 8, 8, [255, 255, 255, 255], BlendMode::Screen),
        make_solid_rect_layer("Eyelid_Skin_Upper_L", 274, 156, 50, 24, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Eyelid_Skin_Lower_L", 274, 205, 50, 16, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Eye_Lash_L", 276, 170, 46, 12, [30, 24, 34, 255], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Interior", 236, 236, 40, 22, [175, 72, 86, 255], BlendMode::Normal),
        make_solid_rect_layer("Teeth_Upper", 242, 238, 28, 8, [255, 255, 255, 255], BlendMode::Normal),
        make_solid_rect_layer("Teeth_Lower", 242, 250, 28, 8, [255, 255, 255, 255], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Upper_Skin", 232, 228, 48, 14, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Lower_Skin", 232, 244, 48, 18, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Hair_Front_Center", 180, 85, 152, 105, [48, 60, 118, 255], BlendMode::Normal),
        make_solid_rect_layer("Accessory_Chain", 320, 105, 24, 80, [210, 220, 240, 255], BlendMode::Normal),
    ];

    let rig = auto_rig_from_layers(&layers, 512, 640, &AutoRigOptions::default(), None).unwrap();
    assert!(rig.validate().is_ok());

    // 1. 阴影层自动 Multiply + 精准 Clipping Mask
    let hair_sh = rig.meshes.iter().find(|m| m.semantic == SemanticPart::HairShadow).unwrap();
    let neck_sh = rig.meshes.iter().find(|m| m.semantic == SemanticPart::NeckShadow).unwrap();
    let eye_sh = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EyeScleraShadowLeft).unwrap();
    let face_id = &rig.meshes.iter().find(|m| m.semantic == SemanticPart::Face).unwrap().id;
    let neck_id = &rig.meshes.iter().find(|m| m.semantic == SemanticPart::Neck).unwrap().id;
    let ew_id = &rig.meshes.iter().find(|m| m.semantic == SemanticPart::EyeWhiteLeft).unwrap().id;

    assert_eq!(hair_sh.blend_mode, BlendMode::Multiply);
    assert_eq!(hair_sh.mask_meshes, vec![face_id.clone()]);
    assert_eq!(neck_sh.blend_mode, BlendMode::Multiply);
    assert_eq!(neck_sh.mask_meshes, vec![neck_id.clone()]);
    assert_eq!(eye_sh.blend_mode, BlendMode::Multiply);
    assert_eq!(eye_sh.mask_meshes, vec![ew_id.clone()]);

    // 2. 手势槽互斥 + 平滑 Cross-Fade + 1.04x 挤压拉伸 + GestureCrossfader 80ms 时序
    let g0 = rig.meshes.iter().find(|m| m.name == "Hand_Gesture_L_0").unwrap();
    let g1 = rig.meshes.iter().find(|m| m.name == "Hand_Gesture_L_1").unwrap();
    let mut p = rig.default_param_map();
    let f_s0 = RigRuntime::evaluate_with_params(&rig, &p, vec![]);
    assert!((f_s0.meshes[f_s0.mesh_index_by_id[&g0.id]].opacity - 1.0).abs() < 1e-4);
    assert!(f_s0.meshes[f_s0.mesh_index_by_id[&g1.id]].opacity < 1e-4);

    // PR #47 将手势槽交叉淡化区扩展为 ±1.0，正中点为 0.50
    p.insert(PARAM_HAND_L_GESTURE.into(), 0.50);
    let f_mid = RigRuntime::evaluate_with_params(&rig, &p, vec![]);
    let h0 = |f: &studio_rig::eval::EvaluatedFrame, id: &str| {
        let pts = &f.meshes[f.mesh_index_by_id[id]].positions;
        let ymin = pts.iter().map(|v| v[1]).fold(f32::INFINITY, f32::min);
        let ymax = pts.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max);
        ymax - ymin
    };
    let stretch_ratio = h0(&f_mid, &g0.id) / h0(&f_s0, &g0.id);
    assert!(
        stretch_ratio > 1.025 && stretch_ratio < 1.055,
        "gesture crossfade midpoint should trigger ~1.04x squash/stretch, got {stretch_ratio}"
    );

    p.insert(PARAM_HAND_L_GESTURE.into(), 1.0);
    let f_s1 = RigRuntime::evaluate_with_params(&rig, &p, vec![]);
    assert!(f_s1.meshes[f_s1.mesh_index_by_id[&g0.id]].opacity < 1e-4);
    assert!((f_s1.meshes[f_s1.mesh_index_by_id[&g1.id]].opacity - 1.0).abs() < 1e-4);

    // 验证 80ms GestureCrossfader 状态机
    let mut cf = GestureCrossfader::new(0.0, 0.08);
    cf.set_target_slot(2.0);
    let (mid_val, squash_mid, twist_mid) = cf.update(0.04); // 40ms 正中点
    assert!(cf.is_transitioning());
    assert!((mid_val - 1.0).abs() < 0.05);
    assert!((squash_mid - 1.04).abs() < 0.01 && twist_mid.abs() > 3.5);
    let (end_val, squash_end, _) = cf.update(0.05); // 超过 80ms 完成切换
    assert!(!cf.is_transitioning());
    assert!((end_val - 2.0).abs() < 1e-5 && (squash_end - 1.0).abs() < 1e-5);

    // 3. 上眼睑/下唇物理皮肤遮罩位移验证
    let eyelid_u = rig.meshes.iter().find(|m| m.semantic == SemanticPart::EyelidSkinUpperLeft).unwrap();
    let mouth_lo = rig.meshes.iter().find(|m| m.semantic == SemanticPart::MouthLowerSkin).unwrap();
    let mut p_act = rig.default_param_map();
    p_act.insert(PARAM_EYE_L_OPEN.into(), 0.0);
    p_act.insert(PARAM_MOUTH_OPEN_Y.into(), 1.0);
    let f_act = RigRuntime::evaluate_with_params(&rig, &p_act, vec![]);
    let dy_lid = f_act.meshes[f_act.mesh_index_by_id[&eyelid_u.id]].positions[0][1]
        - f_s0.meshes[f_s0.mesh_index_by_id[&eyelid_u.id]].positions[0][1];
    let dy_lip = f_act.meshes[f_act.mesh_index_by_id[&mouth_lo.id]].positions[0][1]
        - f_s0.meshes[f_s0.mesh_index_by_id[&mouth_lo.id]].positions[0][1];
    assert!(dy_lid > 8.0, "upper eyelid skin must slide down on blink: dy={dy_lid}");
    assert!(dy_lip > 4.0, "lower mouth skin must drop down on mouth open: dy={dy_lip}");
}

#[test]
fn test_v4_cubism5_independent_physics_chains_arm_coupling_and_anti_explosion() {
    let layers = vec![
        make_solid_rect_layer("Hair_Back", 120, 80, 272, 420, [50, 60, 120, 255], BlendMode::Normal),
        make_solid_rect_layer("Body", 160, 280, 192, 180, [130, 120, 170, 255], BlendMode::Normal),
        make_solid_rect_layer("Skirt", 140, 455, 232, 165, [40, 48, 84, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Upper_L", 345, 290, 42, 95, [150, 130, 180, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Forearm_L", 352, 380, 38, 95, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Upper_R", 125, 290, 42, 95, [150, 130, 180, 255], BlendMode::Normal),
        make_solid_rect_layer("Arm_Forearm_R", 122, 380, 38, 95, [250, 222, 206, 255], BlendMode::Normal),
        make_solid_rect_layer("Face", 176, 100, 160, 170, [252, 228, 214, 255], BlendMode::Normal),
        make_solid_rect_layer("Accessory_Chain", 320, 100, 20, 75, [210, 220, 240, 255], BlendMode::Normal),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 640, &AutoRigOptions::default(), None).unwrap();

    // 1. 确认所有独立物理链全部拆分到位
    for expected_id in [
        "phys_hair_front",
        "phys_hair_side_l",
        "phys_hair_side_r",
        "phys_hair_back_l",
        "phys_hair_back_c",
        "phys_hair_back_r",
        "phys_eye_highlight_jelly",
        "phys_accessory",
        "phys_accessory_chain",
        "phys_sleeve_cuff_l",
        "phys_sleeve_cuff_r",
        "phys_skirt",
    ] {
        assert!(
            rig.physics_groups.iter().any(|g| g.id == expected_id),
            "missing independent Cubism 5 physics group '{expected_id}'"
        );
    }

    // 2. 单独挥动左臂（头与右臂静止）：左侧发、左后发、左袖口与裙摆响应，而右侧发/右袖口基本静止！
    let mut solver = PhysicsSolver::from_document(&rig);
    let mut params = rig.default_param_map();
    let mut max_side_l = 0.0f32;
    let mut max_side_r = 0.0f32;
    let mut max_cuff_l = 0.0f32;
    let mut max_cuff_r = 0.0f32;
    let mut max_skirt = 0.0f32;
    for step in 0..45 {
        let t = step as f32 / 60.0;
        params.insert(PARAM_ARM_L_SHOULDER.into(), (t * 9.0).sin() * 90.0);
        params.insert(PARAM_ARM_L_ELBOW.into(), (t * 9.0).cos() * 70.0);
        solver.step(&rig, &mut params, 1.0 / 60.0);
        max_side_l = max_side_l.max(params[PARAM_HAIR_SIDE_L].abs());
        max_side_r = max_side_r.max(params[PARAM_HAIR_SIDE_R].abs());
        max_cuff_l = max_cuff_l.max(params[PARAM_SLEEVE_CUFF_L].abs());
        max_cuff_r = max_cuff_r.max(params[PARAM_SLEEVE_CUFF_R].abs());
        max_skirt = max_skirt.max(params[PARAM_SKIRT_SWAY].abs());
    }
    assert!(
        max_side_l > 0.04 && max_side_l > max_side_r * 5.0 + 0.02,
        "left arm wave must independently drive left side hair: L={max_side_l}, R={max_side_r}"
    );
    assert!(
        max_cuff_l > 0.15 && max_cuff_r < 0.01,
        "left arm wave must independently drive left cuff only: L={max_cuff_l}, R={max_cuff_r}"
    );
    assert!(max_skirt > 0.02, "arm motion must softly couple into skirt sway: {max_skirt}");

    // 3. 果冻眼高光物理链对眼球扫视与眨眼有独立弹性输出
    let mut jelly_peak_x = 0.0f32;
    let mut jelly_peak_y = 0.0f32;
    for step in 0..30 {
        let s = if step % 10 < 5 { 1.0 } else { -1.0 };
        params.insert(PARAM_EYE_BALL_X.into(), s);
        params.insert(PARAM_EYE_L_OPEN.into(), if step == 6 { 0.0 } else { 1.0 });
        solver.step(&rig, &mut params, 1.0 / 60.0);
        jelly_peak_x = jelly_peak_x.max(params[PARAM_EYE_HIGHLIGHT_X].abs());
        jelly_peak_y = jelly_peak_y.max(params[PARAM_EYE_HIGHLIGHT_Y].abs());
    }
    assert!(
        jelly_peak_x > 0.03 && jelly_peak_y > 0.02,
        "jelly eye physics must bounce highlight X/Y: x={jelly_peak_x}, y={jelly_peak_y}"
    );

    // 4. 极端冲击 + 大 dt 下防爆与恒定节长
    for step in 0..40 {
        let sign = if step % 2 == 0 { 1.0 } else { -1.0 };
        params.insert(PARAM_ANGLE_X.into(), 40.0 * sign);
        params.insert(PARAM_BODY_POS_Y.into(), 1.0 * sign);
        solver.step(&rig, &mut params, 0.15);
    }
    for (k, &v) in &params {
        assert!(v.is_finite(), "param {k} became non-finite under extreme shock");
    }
    let debug_chains = solver.debug_chains(&rig);
    for (g, chain) in rig.physics_groups.iter().zip(debug_chains.iter()) {
        for i in 1..chain.points.len() {
            let dist = (chain.points[i][0] - chain.points[i - 1][0])
                .hypot(chain.points[i][1] - chain.points[i - 1][1]);
            let expected = g.particles[i].radius.max(1.0);
            assert!(
                (dist - expected).abs() < 1e-2,
                "group {} seg {} violated constant length: got {dist}, expected {expected}",
                g.id,
                i
            );
        }
    }
}

#[test]
fn test_v4_second_order_dynamics_stability_anticipation_and_overshoot() {
    // 1. 稳态夹紧：超高频率 f=8Hz + 超大步长 dt=0.25s 仍严格有限并收敛至目标
    let mut stable = SecondOrderDynamics::new(8.0, 0.65, 0.0, 0.0);
    for _ in 0..80 {
        let y = stable.update(0.25, 1.0, None);
        assert!(y.is_finite() && y.abs() < 10.0, "stability clamp failed: y={y}");
    }
    assert!((stable.value() - 1.0).abs() < 0.05, "failed to converge: {}", stable.value());

    // 2. 负 r 预备反冲 (Anticipation)：目标正向平滑起步时，系统先反向沉降 (< 0) 再起势！
    let mut ant = SecondOrderDynamics::new(2.2, 0.85, -1.6, 0.0);
    let mut min_dip = 0.0f32;
    for i in 1..=60 {
        let target = (i as f32 / 15.0).min(1.0);
        let y = ant.update(1.0 / 60.0, target, None);
        min_dip = min_dip.min(y);
    }
    assert!(
        min_dip < -0.02,
        "negative r must produce genuine anticipation dip < 0, got min_dip={min_dip}"
    );
    assert!((ant.value() - 1.0).abs() < 0.15);

    // 3. 欠阻尼过冲 (Overshoot)：zeta = 0.35 应冲过 1.0 再柔和回稳
    let mut over = SecondOrderDynamics::new(2.5, 0.35, 0.5, 0.0);
    let mut peak = 0.0f32;
    for _ in 0..180 {
        let y = over.update(1.0 / 60.0, 1.0, None);
        peak = peak.max(y);
    }
    assert!(peak > 1.15, "underdamped zeta=0.35 must overshoot > 1.15, got peak={peak}");
    assert!((over.value() - 1.0).abs() < 0.03);
}

#[test]
fn test_v4_simplex_fbm_and_behavior_life_naturalness() {
    // 1. 3-Octave 1D Simplex fBm 连续性与有界性
    let noise = SimplexNoise1D::new(2026);
    let mut prev = noise.fbm3(0.0);
    let mut min_v = prev;
    let mut max_v = prev;
    for i in 1..400 {
        let x = i as f32 * 0.05;
        let v = noise.fbm3(x);
        assert!(v.is_finite() && (-1.2..=1.2).contains(&v), "fbm3 out of bounds: {v}");
        assert!((v - prev).abs() < 0.35, "fbm3 discontinuous jump at x={x}");
        min_v = min_v.min(v);
        max_v = max_v.max(v);
        prev = v;
    }
    assert!(max_v - min_v > 0.35, "fbm3 should vary organically");

    // 2. BehaviorEngine：非对称呼吸 + Micro-Saccades + 快速转头前庭反射眨眼 + 60ms 前瞻 LipSync
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    let mut params = rig.default_param_map();
    let mut behavior = BehaviorEngine::new(rig.behavior.clone(), 42);

    // 静止凝视下，眼球应产生微扫视 (Micro-Saccades) 而不完全死板为 0
    behavior.set_look_target(0.0, 0.0);
    let mut eye_x_span = (f32::INFINITY, f32::NEG_INFINITY);
    let mut breath_vals = Vec::new();
    for _ in 0..300 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
        let ex = params[PARAM_EYE_BALL_X];
        eye_x_span.0 = eye_x_span.0.min(ex);
        eye_x_span.1 = eye_x_span.1.max(ex);
        breath_vals.push(params[PARAM_BREATH]);
    }
    assert!(
        eye_x_span.1 - eye_x_span.0 > 0.015,
        "micro-saccades should gently move eyes during steady fixation: span={eye_x_span:?}"
    );
    let b_min = breath_vals.iter().copied().fold(f32::INFINITY, f32::min);
    let b_max = breath_vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(b_max - b_min > 0.65, "asymmetric breath should span full cycle");

    // 快速转头前庭反射眨眼 (> 95°/s)：突然甩头触发瞬时眨眼
    params.insert(PARAM_EYE_L_OPEN.into(), 1.0);
    params.insert(PARAM_EYE_R_OPEN.into(), 1.0);
    params.insert(PARAM_ANGLE_X.into(), -25.0);
    behavior.update(&rig, &mut params, 1.0 / 60.0);
    params.insert(PARAM_ANGLE_X.into(), 25.0); // 1 帧 50° -> 3000°/s 远超前庭阈值
    let mut triggered_vestibular_blink = false;
    for _ in 0..16 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
        if params[PARAM_EYE_L_OPEN] < 0.25 {
            triggered_vestibular_blink = true;
            break;
        }
    }
    assert!(
        triggered_vestibular_blink,
        "rapid head turn (>95°/s) must trigger vestibulo-ocular reflex blink"
    );

    // 60ms 前瞻协同发音 LipSync
    behavior.push_lip_sync_lookahead(0.85, 0.06);
    for _ in 0..10 {
        behavior.update(&rig, &mut params, 1.0 / 60.0);
    }
    assert!(
        params[PARAM_MOUTH_OPEN_Y] > 0.15,
        "60ms lookahead lip-sync should anticipate opening mouth, got {}",
        params[PARAM_MOUTH_OPEN_Y]
    );
}

#[test]
fn test_v4_cubic_bezier_easing_and_3_flagship_arm_gesture_motions() {
    // 1. CubicBezier 常规 / 负预备反冲 (y1 < 0) / 过冲 (y2 > 1) 精确校验
    let std_curve = EasingMode::CubicBezier(0.25, 0.1, 0.25, 1.0);
    assert!((std_curve.apply(0.0) - 0.0).abs() < 1e-5);
    assert!((std_curve.apply(1.0) - 1.0).abs() < 1e-5);
    let mid = std_curve.apply(0.5);
    assert!((0.75..=0.85).contains(&mid), "CSS ease(0.5) should be ~0.80, got {mid}");

    let ant_curve = EasingMode::CubicBezier(0.55, -0.45, 0.35, 1.0);
    let min_ant = (1..40).map(|i| ant_curve.apply(i as f32 / 100.0)).fold(1.0f32, f32::min);
    assert!(min_ant < -0.02, "anticipation CubicBezier should dip < 0, got {min_ant}");

    let over_curve = EasingMode::CubicBezier(0.22, 1.0, 0.36, 1.28);
    let max_over = (40..99).map(|i| over_curve.apply(i as f32 / 100.0)).fold(0.0f32, f32::max);
    assert!(max_over > 1.02, "overshoot CubicBezier should exceed 1.0, got {max_over}");

    // 2. 验证 3 套全新自由双臂+手势旗舰动作
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    for clip_id in ["heart_hands", "point_explain", "gentle_stretch"] {
        let clip = find_builtin_motion(clip_id)
            .unwrap_or_else(|| panic!("missing v4 flagship motion '{clip_id}'"));
        assert!(clip.duration_sec >= 2.4);
        assert!(clip.tracks.len() >= 10, "flagship clip {clip_id} should have rich tracks");
        for track in &clip.tracks {
            assert!(
                rig.parameter_def(&track.param_id).is_some(),
                "clip {clip_id} references unknown param '{}'",
                track.param_id
            );
        }
        // 必须包含手势槽或手腕联动轨道
        let has_wrist_or_gesture = clip.tracks.iter().any(|t| {
            matches!(
                t.param_id.as_str(),
                PARAM_ARM_L_WRIST
                    | PARAM_ARM_R_WRIST
                    | PARAM_HAND_L_GESTURE
                    | PARAM_HAND_R_GESTURE
            )
        });
        assert!(has_wrist_or_gesture, "clip {clip_id} must drive wrist/hand gesture tracks");
    }
}

#[test]
fn test_v4_five_layer_motion_mixer_preserves_gaze_and_breath() {
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    let mut params = rig.default_param_map();
    let mut player = MotionPlayer::new();

    // 在 GestureAction 层以 GESTURE_PRESERVE_GAZE 遮罩播放 heart_hands（不吞噬鼠标追视与基础呼吸）
    let heart = find_builtin_motion("heart_hands").unwrap();
    player.play_on_layer(
        MotionLayerSlot::GestureAction,
        heart,
        0.15,
        ChannelMask::GESTURE_PRESERVE_GAZE,
        MotionBlendMode::Blend,
        1.0,
    );

    let mouse_gaze_x = -0.82f32;
    let mouse_gaze_y = 0.64f32;
    let live_breath = 0.73f32;

    let mut arm_moved = false;
    for _ in 0..90 {
        // 模拟实时鼠标追视与呼吸引擎写入底层参数
        params.insert(PARAM_EYE_BALL_X.into(), mouse_gaze_x);
        params.insert(PARAM_EYE_BALL_Y.into(), mouse_gaze_y);
        params.insert(PARAM_BREATH.into(), live_breath);

        player.update(&rig, &mut params, 1.0 / 60.0);

        // 严格断言：播放动作期间绝不覆盖鼠标追视与基础呼吸！
        assert!(
            (params[PARAM_EYE_BALL_X] - mouse_gaze_x).abs() < 1e-5
                && (params[PARAM_EYE_BALL_Y] - mouse_gaze_y).abs() < 1e-5,
            "5-layer mixer must NOT overwrite mouse gaze while playing gesture: ({}, {})",
            params[PARAM_EYE_BALL_X],
            params[PARAM_EYE_BALL_Y]
        );
        assert!(
            (params[PARAM_BREATH] - live_breath).abs() < 1e-5,
            "5-layer mixer must NOT overwrite live breath: {}",
            params[PARAM_BREATH]
        );
        if params[PARAM_ARM_L_SHOULDER] > 40.0
            && params[PARAM_ARM_R_SHOULDER] > 40.0
            && params[PARAM_ARM_L_ELBOW] < -85.0
            && params[PARAM_ARM_R_ELBOW] < -85.0
        {
            arm_moved = true;
        }
    }
    assert!(arm_moved, "heart_hands on Gesture layer must still raise both arms");

    // 验证 Additive 叠加层在已有角度上做增量叠加而非直接清零覆盖
    let mut player_add = MotionPlayer::new();
    let add_clip = MotionClip {
        id: "add_nod".into(),
        name: "AddNod".into(),
        description: String::new(),
        duration_sec: 0.4,
        looping: false,
        category: "test".into(),
        tracks: vec![MotionTrack::new(
            PARAM_ANGLE_Y,
            vec![
                MotionKeyframe::new(0.0, 10.0, EasingMode::Linear),
                MotionKeyframe::new(0.4, 10.0, EasingMode::Linear),
            ],
        )],
    };
    player_add.play_on_layer(
        MotionLayerSlot::ExpressionOverlay,
        add_clip,
        0.0,
        ChannelMask::HEAD,
        MotionBlendMode::Additive,
        0.5,
    );
    params.insert(PARAM_ANGLE_Y.into(), 12.0);
    player_add.update(&rig, &mut params, 0.05);
    assert!(
        (params[PARAM_ANGLE_Y] - 17.0).abs() < 0.1,
        "Additive layer with weight=0.5 should add +5 to base 12 -> 17, got {}",
        params[PARAM_ANGLE_Y]
    );
}

#[test]
fn test_v4_backward_compat_synthetic_v3_31_layer_document() {
    // 构造一份严格剥离全部 v4 新字段（ik_chains / skin_binding / quad_delta / max_angle_rad / y_bounce_*）的 v3 文档，
    // 验证 serde(default) 反序列化、校验、求值、物理与渲染 100% 兼容！
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();

    let mut v = serde_json::to_value(&rig).unwrap();
    let obj = v.as_object_mut().unwrap();
    obj.remove("ik_chains");
    if let Some(meshes) = obj.get_mut("meshes").and_then(|x| x.as_array_mut()) {
        for m in meshes {
            if let Some(mo) = m.as_object_mut() {
                mo.remove("skin_binding");
                if let Some(bbs) = mo.get_mut("blend_bindings").and_then(|x| x.as_array_mut()) {
                    for b in bbs {
                        if let Some(bo) = b.as_object_mut() {
                            bo.remove("quad_delta");
                        }
                    }
                }
            }
        }
    }
    if let Some(defs) = obj.get_mut("deformers").and_then(|x| x.as_array_mut()) {
        for d in defs {
            if let Some(bbs) = d
                .pointer_mut("/kind/blend_bindings")
                .and_then(|x| x.as_array_mut())
            {
                for b in bbs {
                    if let Some(bo) = b.as_object_mut() {
                        bo.remove("quad_delta");
                    }
                }
            }
        }
    }
    if let Some(pgs) = obj.get_mut("physics_groups").and_then(|x| x.as_array_mut()) {
        for g in pgs {
            if let Some(go) = g.as_object_mut() {
                go.remove("max_angle_rad");
                go.remove("y_bounce_stiffness");
                go.remove("y_bounce_damping");
            }
        }
    }

    let legacy_json = serde_json::to_string(&v).unwrap();
    let loaded: SoulRigDocument = serde_json::from_str(&legacy_json).expect("deserialize legacy v3 JSON");
    assert!(loaded.ik_chains.is_empty());
    assert!(loaded.validate().is_ok());

    let bytes = write_soulrig_bytes(&loaded).unwrap();
    let roundtripped = read_soulrig_bytes(&bytes).unwrap();
    assert!(roundtripped.validate().is_ok());

    let mut rt = RigRuntime::from_document(&roundtripped);
    let mut phys = PhysicsSolver::from_document(&roundtripped);
    let mut params = roundtripped.default_param_map();
    params.insert(PARAM_ANGLE_X.into(), 25.0);
    phys.step(&roundtripped, &mut params, 1.0 / 60.0);
    for (k, v) in &params {
        rt.set_param(&roundtripped, k, *v);
    }
    let eval = rt.evaluate(&roundtripped, phys.debug_chains(&roundtripped));
    let rgba = render_frame_rgba(&roundtripped, &eval, 128, 160).unwrap();
    assert!(rgba.chunks_exact(4).filter(|p| p[3] > 20).count() > 2000);
}

#[test]
fn test_v4_backward_compat_real_v3_soulrig_asset_if_provided() {
    // 遵循零硬编码本机私密路径红线：通过可选环境变量 SOULRIG_V3_COMPAT_FILE 注入真实 v3 31 层资产验证
    let Ok(path_str) = std::env::var("SOULRIG_V3_COMPAT_FILE") else {
        return;
    };
    let path = std::path::Path::new(&path_str);
    assert!(path.exists(), "SOULRIG_V3_COMPAT_FILE does not exist: {path_str}");

    let doc = read_soulrig_file(path).expect("load real v3 .soulrig container");
    assert!(doc.validate().is_ok(), "real v3 .soulrig must pass v4 IR validation");
    assert!(doc.meshes.len() >= 25, "expected 31-layer real asset, got {} meshes", doc.meshes.len());

    let mut params = doc.default_param_map();
    let mut phys = PhysicsSolver::from_document(&doc);
    let mut behavior = BehaviorEngine::new(doc.behavior.clone(), 99);
    let mut player = MotionPlayer::new();
    player.play_on_layer(
        MotionLayerSlot::GestureAction,
        find_builtin_motion("wave_hello").unwrap(),
        0.15,
        ChannelMask::GESTURE_PRESERVE_GAZE,
        MotionBlendMode::Blend,
        1.0,
    );

    for _ in 0..20 {
        behavior.update(&doc, &mut params, 1.0 / 60.0);
        player.update(&doc, &mut params, 1.0 / 60.0);
        phys.step(&doc, &mut params, 1.0 / 60.0);
    }
    let evaluated = RigRuntime::evaluate_with_params(&doc, &params, phys.debug_chains(&doc));
    assert_eq!(evaluated.meshes.len(), doc.meshes.len());
    let rgba = render_frame_rgba(&doc, &evaluated, 192, 256).expect("render real v3 asset");
    assert!(
        rgba.chunks_exact(4).filter(|p| p[3] > 20).count() > 4000,
        "rendered real v3 asset should have rich opaque pixels"
    );
}

// ============================================================================
// SoulRig v5 Phase 1A 核心算法单元测试
// ============================================================================

#[test]
fn test_v5_3d_proxy_head_shell_eye_perspective_ratio_and_evaluated_mesh_passthrough() {
    // 构造具备独立左右眼、脸部、后发的标准分层角色以精确量测近远眼透视缩放比
    let layers = vec![
        make_solid_layer("后发", &["头发"], 100, 60, 312, 380, [48, 52, 78, 255]),
        make_solid_layer("身体", &["身体"], 130, 300, 252, 200, [215, 220, 232, 255]),
        make_solid_layer("脸", &["头部"], 156, 90, 200, 210, [252, 224, 212, 255]),
        // 角色右眼（画面左侧 x ∈ [185, 235]）
        make_solid_layer("右眼白", &["眼睛"], 185, 165, 50, 32, [255, 255, 255, 255]),
        make_solid_layer("右瞳孔", &["眼睛"], 198, 170, 24, 24, [45, 90, 170, 255]),
        // 角色左眼（画面右侧 x ∈ [277, 327]）
        make_solid_layer("左眼白", &["眼睛"], 277, 165, 50, 32, [255, 255, 255, 255]),
        make_solid_layer("左瞳孔", &["眼睛"], 290, 170, 24, 24, [45, 90, 170, 255]),
        make_solid_layer("前发", &["头发"], 145, 70, 222, 110, [48, 52, 78, 255]),
    ];

    let rig = auto_rig_from_layers(&layers, 512, 512, &AutoRigOptions::default(), None)
        .expect("v5 autorig");
    assert!(rig.validate().is_ok());

    let shell = rig
        .proxy_head_shell
        .as_ref()
        .expect("v5 autorig must build ProxyHeadShell");
    assert!(shell.enabled);
    assert!((shell.max_yaw_deg - 50.0).abs() < 1e-4);
    assert!((shell.max_pitch_deg - 30.0).abs() < 1e-4);

    // 校验头部与眼部网格自动生成 vertex_z 与 depth_weight > 0
    let left_eye = rig
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::EyeWhiteLeft)
        .expect("left eye");
    let right_eye = rig
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::EyeWhiteRight)
        .expect("right eye");
    assert_eq!(left_eye.vertex_z.len(), left_eye.positions.len());
    assert_eq!(right_eye.vertex_z.len(), right_eye.positions.len());
    assert!(left_eye.depth_weight > 0.5);

    let mut rt = RigRuntime::from_document(&rig);
    let f0 = rt.evaluate(&rig, vec![]);

    // 静息态 EvaluatedMesh 透传字段检查
    let em_face0 = f0.meshes.iter().find(|m| m.name == "脸").unwrap();
    assert_eq!(em_face0.render_group_id.as_deref(), Some("rg_head"));
    assert_eq!(em_face0.render_group_mode, RenderGroupMode::PassThrough);
    assert!((em_face0.render_group_opacity - 1.0).abs() < 1e-5);
    assert_eq!(em_face0.head_angles, [0.0, 0.0, 0.0]);

    // +50° Yaw（向画面右转头：画面左侧的右眼是近眼，画面右侧的左眼是远眼）
    rt.set_param(&rig, PARAM_ANGLE_X, 50.0);
    rt.set_param(&rig, PARAM_ANGLE_Y, 12.0);
    rt.set_param(&rig, PARAM_ANGLE_Z, -8.0);
    let f50 = rt.evaluate(&rig, vec![]);

    let em_face50 = f50.meshes.iter().find(|m| m.name == "脸").unwrap();
    assert_eq!(em_face50.head_angles, [50.0, 12.0, -8.0]);

    let span_x = |frame: &studio_rig::eval::EvaluatedFrame, name: &str| -> f32 {
        let m = frame.meshes.iter().find(|m| m.name == name).unwrap();
        let lo = m.positions.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
        let hi = m.positions.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
        hi - lo
    };

    let near_w = span_x(&f50, "右眼白");
    let far_w = span_x(&f50, "左眼白");
    let ratio_pos = near_w / far_w.max(1e-3);
    assert!(
        ratio_pos >= 1.18,
        "at +50° Yaw near/far eye perspective width ratio must be >= 1.18, got {ratio_pos:.3} (near={near_w:.2}, far={far_w:.2})"
    );

    // 对称测试 -50° Yaw：画面右侧的左眼变成近眼，画面左侧的右眼变成远眼
    rt.set_param(&rig, PARAM_ANGLE_X, -50.0);
    rt.set_param(&rig, PARAM_ANGLE_Y, 0.0);
    rt.set_param(&rig, PARAM_ANGLE_Z, 0.0);
    let fn50 = rt.evaluate(&rig, vec![]);
    let near_w_neg = span_x(&fn50, "左眼白");
    let far_w_neg = span_x(&fn50, "右眼白");
    let ratio_neg = near_w_neg / far_w_neg.max(1e-3);
    assert!(
        ratio_neg >= 1.18,
        "at -50° Yaw near/far eye perspective width ratio must be >= 1.18, got {ratio_neg:.3} (near={near_w_neg:.2}, far={far_w_neg:.2})"
    );

    // 验证 Isolated RenderGroup 模式不重复预乘组不透明度并正确透传
    let mut iso_rig = rig.clone();
    if let Some(rg) = iso_rig.render_groups.iter_mut().find(|r| r.id == "rg_head") {
        rg.mode = RenderGroupMode::Isolated;
        rg.opacity = 0.6;
    }
    let f_iso = RigRuntime::from_document(&iso_rig).evaluate(&iso_rig, vec![]);
    let em_iso = f_iso.meshes.iter().find(|m| m.name == "脸").unwrap();
    assert_eq!(em_iso.render_group_mode, RenderGroupMode::Isolated);
    assert!((em_iso.render_group_opacity - 0.6).abs() < 1e-5);
    assert!(
        (em_iso.opacity - 1.0).abs() < 1e-5,
        "Isolated group member must retain local opacity without double-multiplying group opacity, got {}",
        em_iso.opacity
    );
}

#[test]
fn test_v5_spherical_arc_interpolation_zero_chord_shrinkage() {
    let pivot = [200.0f32, 200.0f32];
    let radius = 100.0f32;
    let p_start = vec![[pivot[0] + radius, pivot[1]]]; // 0°
    let p_end = vec![[pivot[0], pivot[1] + radius]]; // 90°

    let mut linear_grid = KeyGrid::new(vec!["P".into()], vec![vec![0.0, 1.0]]);
    linear_grid.insert(vec![0], p_start.clone());
    linear_grid.insert(vec![1], p_end.clone());

    let mut arc_grid = KeyGrid::new(vec!["P".into()], vec![vec![0.0, 1.0]])
        .with_interpolation(InterpolationMode::SphericalArc, Some(pivot));
    arc_grid.insert(vec![0], p_start.clone());
    arc_grid.insert(vec![1], p_end.clone());

    let mut params = HashMap::new();
    params.insert("P".into(), 0.5);
    let defaults = HashMap::new();

    let lin_mid = linear_grid.sample_points(&params, &defaults, &p_start)[0];
    let arc_mid = arc_grid.sample_points(&params, &defaults, &p_start)[0];

    let lin_r = (lin_mid[0] - pivot[0]).hypot(lin_mid[1] - pivot[1]);
    let arc_r = (arc_mid[0] - pivot[0]).hypot(arc_mid[1] - pivot[1]);

    // Linear 在 90° 中点弦长萎缩至 R * cos(45°) ≈ 70.71
    assert!(lin_r < 72.0, "Linear midpoint should suffer chord shrinkage, got {lin_r}");
    // SphericalArc 严格保持半径 R = 100.0，零弦长萎缩
    assert!(
        (arc_r - radius).abs() < 1e-3,
        "SphericalArc must preserve exact arc radius {radius}, got {arc_r}"
    );
    let expected_45 = radius * std::f32::consts::FRAC_1_SQRT_2;
    assert!((arc_mid[0] - (pivot[0] + expected_45)).abs() < 1e-3);
    assert!((arc_mid[1] - (pivot[1] + expected_45)).abs() < 1e-3);
}

#[test]
fn test_v5_draw_order_hysteresis_schmitt_trigger_no_flicker() {
    let layers = vec![
        make_solid_layer("左耳", &["头部"], 345, 160, 36, 56, [252, 220, 206, 255]),
        make_solid_layer("右耳", &["头部"], 131, 160, 36, 56, [252, 220, 206, 255]),
        make_solid_layer("脸", &["头部"], 156, 90, 200, 210, [252, 224, 212, 255]),
    ];
    let rig = auto_rig_from_layers(&layers, 512, 512, &AutoRigOptions::default(), None).unwrap();
    let ear_l = rig
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::EarLeft)
        .expect("EarLeft");
    assert!(
        (ear_l.draw_order_hysteresis - 1.5).abs() < 1e-4,
        "EarLeft should have ±1.5° hysteresis, got {}",
        ear_l.draw_order_hysteresis
    );

    let mut rt = RigRuntime::from_document(&rig);
    // 初始 0.0° 锁存
    rt.set_param(&rig, PARAM_ANGLE_X, 0.0);
    let order_0 = rt
        .evaluate(&rig, vec![])
        .meshes
        .iter()
        .find(|m| m.mesh_id == ear_l.id)
        .unwrap()
        .draw_order;

    // 在 ±1.2° 死区内高频正负抖动（< 1.5°），draw_order 必须严格锁存防闪烁
    for &jitter in &[0.8f32, -1.1, 1.4, -1.45, 0.3, -0.9] {
        rt.set_param(&rig, PARAM_ANGLE_X, jitter);
        let ord = rt
            .evaluate(&rig, vec![])
            .meshes
            .iter()
            .find(|m| m.mesh_id == ear_l.id)
            .unwrap()
            .draw_order;
        assert!(
            (ord - order_0).abs() < 1e-4,
            "jitter {jitter}° inside ±1.5° deadband must stay latched at {order_0}, got {ord}"
        );
    }

    // 越过 ±1.5° 阈值（+10°）后立即可靠更新
    rt.set_param(&rig, PARAM_ANGLE_X, 10.0);
    let order_10 = rt
        .evaluate(&rig, vec![])
        .meshes
        .iter()
        .find(|m| m.mesh_id == ear_l.id)
        .unwrap()
        .draw_order;
    assert!(
        (order_10 - order_0).abs() > 1.0,
        "crossing beyond ±1.5° must update draw_order: base={order_0}, at+10={order_10}"
    );
}

#[test]
fn test_v5_xpbd_bending_recovery_and_capsule_zero_penetration() {
    // 1. 验证 autorig 自动生成 6 个解剖学胶囊碰撞体（头、双颊、双肩、躯干）
    let (demo_doc, _) = generate_demo_character_psd().unwrap();
    let rig = auto_rig_from_layers(
        &demo_doc.layers,
        demo_doc.width,
        demo_doc.height,
        &AutoRigOptions::default(),
        None,
    )
    .unwrap();
    assert!(
        rig.colliders.len() >= 6,
        "expected >= 6 anatomy colliders (head/cheeks/shoulders/torso), got {}",
        rig.colliders.len()
    );
    for id in [
        "col_head_core",
        "col_cheek_l",
        "col_cheek_r",
        "col_shoulder_l",
        "col_shoulder_r",
        "col_torso",
    ] {
        assert!(
            rig.colliders.iter().any(|c| c.id == id),
            "missing anatomy collider {id}"
        );
    }

    // 2. 验证 XPBD 弯曲角度恢复约束 + 强风下 2.5D 胶囊体 0 穿模
    let collider = CapsuleCollider2D {
        id: "col_block".into(),
        name: "BlockCapsule".into(),
        p0: [280.0, 140.0],
        p1: [280.0, 260.0],
        radius: 36.0,
        layer_mask: COLLIDER_MASK_HEAD,
        z_depth: 0.0,
        follow: ColliderFollow::None,
    };
    let doc = SoulRigDocument {
        schema_version: SOULRIG_SCHEMA_VERSION.into(),
        id: "xpbd_capsule_test".into(),
        name: "XpbdCapsule".into(),
        created_at: String::new(),
        updated_at: String::new(),
        canvas: CanvasMeta::new(512, 512),
        textures: vec![],
        parameters: vec![
            ParameterDef::new(PARAM_TAIL_SWAY_1, "Tail1", -1.5, 0.0, 1.5, "Physics"),
        ],
        deformers: vec![],
        meshes: vec![],
        render_groups: vec![],
        physics_groups: vec![PhysicsGroup {
            id: "xpbd_chain".into(),
            name: "XpbdChain".into(),
            gravity: [0.0, 1.0],
            wind: [0.0, 0.0],
            damping: 4.5,
            anchor_canvas: [220.0, 120.0],
            inputs: vec![],
            outputs: vec![PhysicsOutput {
                param_id: PARAM_TAIL_SWAY_1.into(),
                vertex_index: 2,
                scale: 1.5,
                weight: 1.0,
                output_type: PhysicsOutputType::Angle,
                reflect: false,
            }],
            particles: vec![
                PhysicsParticle { mobility: 0.0, delay: 1.0, acceleration: 1.0, radius: 0.0 },
                PhysicsParticle { mobility: 1.0, delay: 0.85, acceleration: 1.3, radius: 36.0 },
                PhysicsParticle { mobility: 1.1, delay: 0.95, acceleration: 1.4, radius: 36.0 },
            ],
            max_angle_rad: 1.4,
            y_bounce_stiffness: 0.0,
            y_bounce_damping: 7.0,
            bending_compliance: 0.05,
            rest_angles: vec![0.0, -0.55, -0.35],
            collision_mask: COLLIDER_MASK_HEAD,
        }],
        ik_chains: vec![],
        proxy_head_shell: None,
        colliders: vec![collider.clone()],
        glue_bindings: vec![],
        expressions: vec![],
        behavior: BehaviorConfig::default(),
        layers: vec![],
        metadata: Default::default(),
    };

    let mut solver = PhysicsSolver::from_document(&doc);
    let mut params = doc.default_param_map();
    // 施加向右强风把摆锤链硬压向位于 x=280 的胶囊体
    solver.set_wind(3.2, 0.0);
    for _ in 0..90 {
        solver.step(&doc, &mut params, 1.0 / 60.0);
        let chains = solver.debug_chains(&doc);
        for pt in chains[0].points.iter().skip(1) {
            let closest =
                studio_rig::physics::closest_point_on_segment(*pt, collider.p0, collider.p1);
            let dist = (pt[0] - closest[0]).hypot(pt[1] - closest[1]);
            assert!(
                dist >= collider.radius - 1e-3,
                "capsule penetration detected! particle={pt:?}, dist={dist:.4} < radius={}",
                collider.radius
            );
        }
    }

    // 单独验证无碰撞时的 XPBD 弯曲角度恢复：撤风后应保持接近目标 rest_angles 偏角，而非被重力拉直回 0
    let mut no_col_doc = doc.clone();
    no_col_doc.colliders.clear();
    let mut bend_solver = PhysicsSolver::from_document(&no_col_doc);
    let mut bend_params = no_col_doc.default_param_map();
    bend_solver.stabilize(&no_col_doc, &mut bend_params);
    for _ in 0..90 {
        bend_solver.step(&no_col_doc, &mut bend_params, 1.0 / 60.0);
    }
    let ch = &bend_solver.debug_chains(&no_col_doc)[0];
    let v1 = [ch.points[1][0] - ch.points[0][0], ch.points[1][1] - ch.points[0][1]];
    let ang1 = (0.0f32 * v1[1] - 1.0 * v1[0]).atan2(0.0 * v1[0] + 1.0 * v1[1]);
    assert!(
        ang1 < -0.25,
        "XPBD bending constraint must hold chain near rest_angle (-0.55 rad) against gravity, got {ang1:.3}"
    );
}

#[test]
fn test_v5_cat_ear_tail_and_skirt_ruffle_semantic_autorig_physics() {
    let layers = vec![
        make_solid_layer("尾巴根", &["尾巴"], 230, 320, 50, 50, [90, 75, 115, 255]),
        make_solid_layer("尾巴中", &["尾巴"], 270, 340, 60, 55, [90, 75, 115, 255]),
        make_solid_layer("尾巴尖", &["尾巴"], 320, 325, 55, 50, [245, 240, 250, 255]),
        make_solid_layer("内荷叶边", &["裙摆"], 170, 385, 172, 70, [255, 250, 255, 255]),
        make_solid_layer("中荷叶边", &["裙摆"], 160, 365, 192, 75, [220, 200, 245, 255]),
        make_solid_layer("外荷叶边", &["裙摆"], 150, 345, 212, 80, [180, 155, 230, 255]),
        make_solid_layer("身体", &["身体"], 170, 260, 172, 120, [235, 225, 240, 255]),
        make_solid_layer("猫耳背_L", &["猫耳"], 292, 42, 54, 62, [75, 65, 95, 255]),
        make_solid_layer("猫耳背_R", &["猫耳"], 166, 42, 54, 62, [75, 65, 95, 255]),
        make_solid_layer("脸", &["头部"], 176, 95, 160, 170, [252, 224, 212, 255]),
        make_solid_layer("猫耳_L", &["猫耳"], 296, 46, 48, 56, [110, 95, 135, 255]),
        make_solid_layer("猫耳_R", &["猫耳"], 168, 46, 48, 56, [110, 95, 135, 255]),
        make_solid_layer("猫耳耳毛_L", &["猫耳"], 306, 62, 28, 30, [255, 245, 250, 255]),
        make_solid_layer("猫耳耳毛_R", &["猫耳"], 178, 62, 28, 30, [255, 245, 250, 255]),
    ];

    let matches = classify_layers(&layers, 512, &[]);
    let expected = [
        SemanticPart::TailRoot,
        SemanticPart::TailMid,
        SemanticPart::TailTip,
        SemanticPart::SkirtRuffleInner,
        SemanticPart::SkirtRuffleMid,
        SemanticPart::SkirtRuffleOuter,
        SemanticPart::Body,
        SemanticPart::CatEarBackLeft,
        SemanticPart::CatEarBackRight,
        SemanticPart::Face,
        SemanticPart::CatEarLeft,
        SemanticPart::CatEarRight,
        SemanticPart::CatEarTuftLeft,
        SemanticPart::CatEarTuftRight,
    ];
    for (i, exp) in expected.iter().enumerate() {
        assert_eq!(
            matches[i].part, *exp,
            "layer '{}' semantic mismatch: got {:?}, expected {:?}",
            layers[i].name, matches[i].part, exp
        );
    }

    let rig = auto_rig_from_layers(&layers, 512, 512, &AutoRigOptions::default(), None)
        .expect("cat/tail/ruffle autorig");
    assert!(rig.validate().is_ok());

    for def_id in [
        "def_cat_ear_l",
        "def_cat_ear_r",
        "def_tail_root",
        "def_tail_mid",
        "def_tail_tip",
        "deformer_skirt_ruffle_outer",
        "deformer_skirt_ruffle_mid",
        "deformer_skirt_ruffle_inner",
    ] {
        assert!(
            rig.deformers.iter().any(|d| d.id == def_id),
            "missing v5 deformer {def_id}"
        );
    }
    for phys_id in [
        "phys_cat_ear_l",
        "phys_cat_ear_r",
        "phys_tail",
        "phys_skirt_ruffle_outer",
        "phys_skirt_ruffle_mid",
        "phys_skirt_ruffle_inner",
    ] {
        assert!(
            rig.physics_groups.iter().any(|p| p.id == phys_id),
            "missing v5 physics group {phys_id}"
        );
    }

    let mut solver = PhysicsSolver::from_document(&rig);
    let mut params = rig.default_param_map();
    solver.stabilize(&rig, &mut params);

    let tracked = [
        PARAM_CAT_EAR_L,
        PARAM_CAT_EAR_R,
        PARAM_TAIL_SWAY_1,
        PARAM_TAIL_SWAY_2,
        PARAM_TAIL_SWAY_3,
        PARAM_SKIRT_RUFFLE_OUTER,
        PARAM_SKIRT_RUFFLE_MID,
        PARAM_SKIRT_RUFFLE_INNER,
    ];
    let mut peaks: HashMap<&str, f32> = tracked.iter().map(|&k| (k, 0.0f32)).collect();

    // 施加正弦连续转头与身体摇摆激励，验证猫耳/三段尾巴/三层荷叶边全部真实响应并输出有限值
    for step in 0..45 {
        let t = step as f32 / 60.0;
        params.insert(PARAM_ANGLE_X.into(), (t * 8.0).sin() * 35.0);
        params.insert(PARAM_BODY_POS_X.into(), (t * 7.0).sin() * 0.85);
        params.insert(PARAM_BODY_ANGLE_Z.into(), (t * 6.0).sin() * 12.0);
        solver.step(&rig, &mut params, 1.0 / 60.0);
        for &pid in &tracked {
            let v = params.get(pid).copied().unwrap_or(0.0);
            assert!(v.is_finite(), "param {pid} must be finite");
            let entry = peaks.get_mut(pid).unwrap();
            *entry = entry.max(v.abs());
        }
    }
    for &pid in &tracked {
        let pk = peaks[pid];
        assert!(pk > 1e-3, "param {pid} should respond to motion, peak={pk}");
    }
}

#[test]
fn test_v5_psd_layer_mask_channel_minus2_and_minus3_alpha_multiply() {
    fn raw_ch(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(2 + data.len());
        out.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(data);
        out
    }

    let mut psd = Vec::new();
    psd.extend_from_slice(b"8BPS");
    psd.extend_from_slice(&1u16.to_be_bytes());
    psd.extend_from_slice(&[0u8; 6]);
    psd.extend_from_slice(&3u16.to_be_bytes());
    psd.extend_from_slice(&8u32.to_be_bytes());
    psd.extend_from_slice(&8u32.to_be_bytes());
    psd.extend_from_slice(&8u16.to_be_bytes());
    psd.extend_from_slice(&3u16.to_be_bytes());
    psd.extend_from_slice(&0u32.to_be_bytes());
    psd.extend_from_slice(&0u32.to_be_bytes());

    let rgb_plane = raw_ch(&vec![255u8; 16]);
    let alpha_plane = raw_ch(&vec![200u8; 16]);
    let mask_m2_plane = raw_ch(&[255u8, 128, 0, 255]);
    let mask_m3_plane = raw_ch(&[0u8, 0, 0, 0]);

    let mut layer_info = Vec::new();
    layer_info.extend_from_slice(&3i16.to_be_bytes());

    let write_record = |buf: &mut Vec<u8>,
                        name: &str,
                        channels: &[(i16, usize)],
                        mask_data: &[u8]| {
        buf.extend_from_slice(&2i32.to_be_bytes());
        buf.extend_from_slice(&2i32.to_be_bytes());
        buf.extend_from_slice(&6i32.to_be_bytes());
        buf.extend_from_slice(&6i32.to_be_bytes());
        buf.extend_from_slice(&(channels.len() as u16).to_be_bytes());
        for &(cid, clen) in channels {
            buf.extend_from_slice(&cid.to_be_bytes());
            buf.extend_from_slice(&(clen as u32).to_be_bytes());
        }
        buf.extend_from_slice(b"8BIMnorm");
        buf.push(255);
        buf.push(0);
        buf.push(0);
        buf.push(0);

        let mut extra = Vec::new();
        extra.extend_from_slice(&(mask_data.len() as u32).to_be_bytes());
        extra.extend_from_slice(mask_data);
        extra.extend_from_slice(&0u32.to_be_bytes());
        let nb = name.as_bytes();
        extra.push(nb.len() as u8);
        extra.extend_from_slice(nb);
        let pad = (4 - ((1 + nb.len()) % 4)) % 4;
        extra.resize(extra.len() + pad, 0);

        buf.extend_from_slice(&(extra.len() as u32).to_be_bytes());
        buf.extend_from_slice(&extra);
    };

    let mut m0 = Vec::new();
    m0.extend_from_slice(&3i32.to_be_bytes());
    m0.extend_from_slice(&3i32.to_be_bytes());
    m0.extend_from_slice(&5i32.to_be_bytes());
    m0.extend_from_slice(&5i32.to_be_bytes());
    m0.push(0);
    m0.push(0);
    m0.extend_from_slice(&[0u8; 2]);
    write_record(
        &mut layer_info,
        "UserMaskLayer",
        &[
            (-1, alpha_plane.len()),
            (0, rgb_plane.len()),
            (1, rgb_plane.len()),
            (2, rgb_plane.len()),
            (-2, mask_m2_plane.len()),
        ],
        &m0,
    );

    let mut m1 = Vec::new();
    m1.extend_from_slice(&3i32.to_be_bytes());
    m1.extend_from_slice(&3i32.to_be_bytes());
    m1.extend_from_slice(&5i32.to_be_bytes());
    m1.extend_from_slice(&5i32.to_be_bytes());
    m1.push(255);
    m1.push(0);
    m1.push(0);
    m1.push(255);
    m1.extend_from_slice(&2i32.to_be_bytes());
    m1.extend_from_slice(&2i32.to_be_bytes());
    m1.extend_from_slice(&4i32.to_be_bytes());
    m1.extend_from_slice(&4i32.to_be_bytes());
    write_record(
        &mut layer_info,
        "RealMaskLayer",
        &[
            (-1, alpha_plane.len()),
            (0, rgb_plane.len()),
            (1, rgb_plane.len()),
            (2, rgb_plane.len()),
            (-2, mask_m2_plane.len()),
            (-3, mask_m3_plane.len()),
        ],
        &m1,
    );

    let mut m2 = Vec::new();
    m2.extend_from_slice(&3i32.to_be_bytes());
    m2.extend_from_slice(&3i32.to_be_bytes());
    m2.extend_from_slice(&5i32.to_be_bytes());
    m2.extend_from_slice(&5i32.to_be_bytes());
    m2.push(0);
    m2.push(0x02);
    m2.extend_from_slice(&[0u8; 2]);
    write_record(
        &mut layer_info,
        "DisabledMaskLayer",
        &[
            (-1, alpha_plane.len()),
            (0, rgb_plane.len()),
            (1, rgb_plane.len()),
            (2, rgb_plane.len()),
            (-2, mask_m2_plane.len()),
        ],
        &m2,
    );

    for ch in [&alpha_plane, &rgb_plane, &rgb_plane, &rgb_plane, &mask_m2_plane] {
        layer_info.extend_from_slice(ch);
    }
    for ch in [
        &alpha_plane,
        &rgb_plane,
        &rgb_plane,
        &rgb_plane,
        &mask_m2_plane,
        &mask_m3_plane,
    ] {
        layer_info.extend_from_slice(ch);
    }
    for ch in [&alpha_plane, &rgb_plane, &rgb_plane, &rgb_plane, &mask_m2_plane] {
        layer_info.extend_from_slice(ch);
    }
    if layer_info.len() % 2 == 1 {
        layer_info.push(0);
    }

    let section4_len = 4 + layer_info.len();
    psd.extend_from_slice(&(section4_len as u32).to_be_bytes());
    psd.extend_from_slice(&(layer_info.len() as u32).to_be_bytes());
    psd.extend_from_slice(&layer_info);
    psd.extend_from_slice(&0u16.to_be_bytes());
    psd.resize(psd.len() + 8 * 8 * 3, 255);

    let doc = read_psd(&psd).expect("read PSD with -2/-3 masks");
    assert_eq!(doc.layers.len(), 3);

    let l0 = &doc.layers[0];
    let alpha_at = |layer: &PsdLayer, lx: usize, ly: usize| layer.rgba[(ly * 4 + lx) * 4 + 3];
    assert_eq!(alpha_at(l0, 0, 0), 0);
    assert_eq!(alpha_at(l0, 1, 1), 200);
    assert_eq!(alpha_at(l0, 2, 1), 100);
    assert_eq!(alpha_at(l0, 1, 2), 0);
    assert_eq!(alpha_at(l0, 2, 2), 200);

    let l1 = &doc.layers[1];
    assert_eq!(alpha_at(l1, 0, 0), 0);
    assert_eq!(alpha_at(l1, 1, 1), 0);
    assert_eq!(alpha_at(l1, 2, 2), 200);
    assert_eq!(alpha_at(l1, 3, 3), 200);

    let l2 = &doc.layers[2];
    assert_eq!(alpha_at(l2, 0, 0), 200);
    assert_eq!(alpha_at(l2, 1, 2), 200);
}

fn fill_ellipse_rgb(
    img: &mut image::RgbaImage,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    col: [u8; 4],
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x0 = (cx - rx - 1.0).floor().clamp(0.0, (w - 1) as f32) as u32;
    let x1 = (cx + rx + 1.0).ceil().clamp(0.0, (w - 1) as f32) as u32;
    let y0 = (cy - ry - 1.0).floor().clamp(0.0, (h - 1) as f32) as u32;
    let y1 = (cy + ry + 1.0).ceil().clamp(0.0, (h - 1) as f32) as u32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = ((x as f32 - cx) / rx.max(1.0)).hypot((y as f32 - cy) / ry.max(1.0));
            if d <= 1.0 {
                img.put_pixel(x, y, image::Rgba(col));
            }
        }
    }
}

fn fill_triangle_rgb(
    img: &mut image::RgbaImage,
    a: [f32; 2],
    b: [f32; 2],
    c: [f32; 2],
    col: [u8; 4],
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let x0 = a[0].min(b[0]).min(c[0]).floor().clamp(0.0, (w - 1) as f32) as u32;
    let x1 = a[0].max(b[0]).max(c[0]).ceil().clamp(0.0, (w - 1) as f32) as u32;
    let y0 = a[1].min(b[1]).min(c[1]).floor().clamp(0.0, (h - 1) as f32) as u32;
    let y1 = a[1].max(b[1]).max(c[1]).ceil().clamp(0.0, (h - 1) as f32) as u32;
    let edge = |p0: [f32; 2], p1: [f32; 2], p: [f32; 2]| {
        (p[0] - p0[0]) * (p1[1] - p0[1]) - (p[1] - p0[1]) * (p1[0] - p0[0])
    };
    let area = edge(a, b, c);
    if area.abs() < 1e-4 {
        return;
    }
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let w0 = edge(b, c, p) / area;
            let w1 = edge(c, a, p) / area;
            let w2 = edge(a, b, p) / area;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                img.put_pixel(x, y, image::Rgba(col));
            }
        }
    }
}

/// 离线合成一张标准白底 3 视图猫娘设定图（正面异色瞳 / 左侧面含鼻突与尾弧 / 背面含完整后发与星空尾）。
fn synthesize_offline_turnaround_png() -> Vec<u8> {
    let w: u32 = 1140;
    let h: u32 = 640;
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255]));

    let hair_blue = [156, 168, 240, 255];
    let hair_pink = [226, 168, 232, 255];
    let skin = [252, 224, 212, 255];
    let dress_navy = [56, 68, 138, 255];
    let lace_white = [238, 238, 250, 255];
    let lace_pink = [242, 206, 238, 255];
    let tail_star = [72, 92, 208, 255];
    let tail_tip = [212, 142, 226, 255];

    // === Panel 1: Front View (cx = 190) ===
    let fx = 190.0f32;
    // 长后发
    fill_ellipse_rgb(&mut img, fx, 230.0, 96.0, 128.0, hair_blue);
    fill_ellipse_rgb(&mut img, fx - 55.0, 305.0, 42.0, 58.0, hair_pink);
    fill_ellipse_rgb(&mut img, fx + 55.0, 305.0, 42.0, 58.0, hair_pink);
    // 露出的大尾巴
    fill_ellipse_rgb(&mut img, fx + 45.0, 445.0, 32.0, 62.0, tail_star);
    fill_ellipse_rgb(&mut img, fx + 72.0, 495.0, 28.0, 32.0, tail_tip);
    // 双腿与鞋
    fill_ellipse_rgb(&mut img, fx - 24.0, 480.0, 16.0, 96.0, skin);
    fill_ellipse_rgb(&mut img, fx + 24.0, 480.0, 16.0, 96.0, skin);
    fill_ellipse_rgb(&mut img, fx - 24.0, 582.0, 18.0, 18.0, dress_navy);
    fill_ellipse_rgb(&mut img, fx + 24.0, 582.0, 18.0, 18.0, dress_navy);
    // 三层荷叶边短裙
    fill_ellipse_rgb(&mut img, fx, 376.0, 82.0, 32.0, lace_pink);
    fill_ellipse_rgb(&mut img, fx, 362.0, 78.0, 28.0, lace_white);
    fill_ellipse_rgb(&mut img, fx, 344.0, 72.0, 28.0, dress_navy);
    // 上身与双臂
    fill_ellipse_rgb(&mut img, fx, 268.0, 42.0, 54.0, dress_navy);
    fill_ellipse_rgb(&mut img, fx, 298.0, 30.0, 22.0, skin);
    fill_ellipse_rgb(&mut img, fx - 72.0, 290.0, 32.0, 48.0, lace_white);
    fill_ellipse_rgb(&mut img, fx + 72.0, 290.0, 32.0, 48.0, lace_white);
    fill_ellipse_rgb(&mut img, fx - 102.0, 338.0, 12.0, 14.0, skin);
    fill_ellipse_rgb(&mut img, fx + 102.0, 338.0, 12.0, 14.0, skin);
    // 脖子与脸
    fill_ellipse_rgb(&mut img, fx, 206.0, 14.0, 22.0, skin);
    fill_ellipse_rgb(&mut img, fx, 146.0, 50.0, 54.0, skin);
    // 猫耳与呆毛
    fill_triangle_rgb(&mut img, [fx - 48.0, 114.0], [fx - 14.0, 92.0], [fx - 54.0, 58.0], hair_blue);
    fill_triangle_rgb(&mut img, [fx + 48.0, 114.0], [fx + 14.0, 92.0], [fx + 54.0, 58.0], hair_blue);
    fill_triangle_rgb(&mut img, [fx - 42.0, 108.0], [fx - 22.0, 94.0], [fx - 48.0, 70.0], lace_pink);
    fill_triangle_rgb(&mut img, [fx + 42.0, 108.0], [fx + 22.0, 94.0], [fx + 48.0, 70.0], lace_pink);
    fill_ellipse_rgb(&mut img, fx, 54.0, 10.0, 18.0, hair_blue);
    // 异色瞳（画面左=右眼紫粉、画面右=左眼金黄）+ 眉毛 + 微笑嘴
    fill_ellipse_rgb(&mut img, fx - 21.0, 148.0, 12.0, 10.0, [252, 250, 255, 255]);
    fill_ellipse_rgb(&mut img, fx + 21.0, 148.0, 12.0, 10.0, [252, 250, 255, 255]);
    fill_ellipse_rgb(&mut img, fx - 21.0, 148.0, 8.0, 8.0, [198, 72, 168, 255]);
    fill_ellipse_rgb(&mut img, fx + 21.0, 148.0, 8.0, 8.0, [232, 168, 42, 255]);
    fill_ellipse_rgb(&mut img, fx - 21.0, 148.0, 3.0, 3.0, [36, 22, 48, 255]);
    fill_ellipse_rgb(&mut img, fx + 21.0, 148.0, 3.0, 3.0, [36, 22, 48, 255]);
    fill_ellipse_rgb(&mut img, fx - 24.0, 145.0, 2.2, 2.2, [255, 255, 255, 255]);
    fill_ellipse_rgb(&mut img, fx + 18.0, 145.0, 2.2, 2.2, [255, 255, 255, 255]);
    fill_ellipse_rgb(&mut img, fx, 174.0, 8.0, 2.2, [190, 112, 124, 255]);
    // 刘海
    fill_ellipse_rgb(&mut img, fx, 104.0, 48.0, 22.0, hair_blue);

    // === Panel 2: Left-Profile Side View (cx = 565, facing left) ===
    let sx = 565.0f32;
    // 后发深度体积（明显向右侧延伸）
    fill_ellipse_rgb(&mut img, sx + 38.0, 235.0, 62.0, 124.0, hair_blue);
    fill_ellipse_rgb(&mut img, sx + 56.0, 320.0, 40.0, 54.0, hair_pink);
    // 侧面尾巴弧线（从腰后向右下甩出）
    fill_ellipse_rgb(&mut img, sx + 48.0, 415.0, 26.0, 48.0, tail_star);
    fill_ellipse_rgb(&mut img, sx + 82.0, 472.0, 34.0, 42.0, tail_star);
    fill_ellipse_rgb(&mut img, sx + 108.0, 512.0, 26.0, 26.0, tail_tip);
    // 侧面身体/裙/腿
    fill_ellipse_rgb(&mut img, sx, 480.0, 22.0, 96.0, skin);
    fill_ellipse_rgb(&mut img, sx - 6.0, 582.0, 28.0, 18.0, dress_navy);
    fill_ellipse_rgb(&mut img, sx, 360.0, 64.0, 36.0, dress_navy);
    fill_ellipse_rgb(&mut img, sx, 268.0, 34.0, 52.0, dress_navy);
    // 侧面脸（朝左）+ 清晰鼻突
    fill_ellipse_rgb(&mut img, sx - 16.0, 146.0, 38.0, 52.0, skin);
    fill_triangle_rgb(&mut img, [sx - 50.0, 142.0], [sx - 66.0, 158.0], [sx - 48.0, 166.0], skin);
    // 侧面猫耳（具真实前后厚度）
    fill_triangle_rgb(&mut img, [sx - 12.0, 108.0], [sx + 24.0, 108.0], [sx + 4.0, 56.0], hair_blue);
    fill_ellipse_rgb(&mut img, sx - 4.0, 54.0, 10.0, 18.0, hair_blue);

    // === Panel 3: Back View (cx = 945) ===
    let bx = 945.0f32;
    // 完整无遮挡后发
    fill_ellipse_rgb(&mut img, bx, 215.0, 96.0, 134.0, hair_blue);
    fill_ellipse_rgb(&mut img, bx - 52.0, 305.0, 44.0, 58.0, hair_pink);
    fill_ellipse_rgb(&mut img, bx + 52.0, 305.0, 44.0, 58.0, hair_pink);
    // 背面猫耳（背毛无内耳粉绒毛）
    fill_triangle_rgb(&mut img, [bx - 48.0, 114.0], [bx - 14.0, 92.0], [bx - 54.0, 58.0], [132, 142, 218, 255]);
    fill_triangle_rgb(&mut img, [bx + 48.0, 114.0], [bx + 14.0, 92.0], [bx + 54.0, 58.0], [132, 142, 218, 255]);
    fill_ellipse_rgb(&mut img, bx, 54.0, 10.0, 18.0, hair_blue);
    // 背面双腿与三层裙摆
    fill_ellipse_rgb(&mut img, bx - 24.0, 480.0, 16.0, 96.0, skin);
    fill_ellipse_rgb(&mut img, bx + 24.0, 480.0, 16.0, 96.0, skin);
    fill_ellipse_rgb(&mut img, bx - 24.0, 582.0, 18.0, 18.0, dress_navy);
    fill_ellipse_rgb(&mut img, bx + 24.0, 582.0, 18.0, 18.0, dress_navy);
    fill_ellipse_rgb(&mut img, bx, 376.0, 82.0, 32.0, lace_pink);
    fill_ellipse_rgb(&mut img, bx, 362.0, 78.0, 28.0, lace_white);
    fill_ellipse_rgb(&mut img, bx, 344.0, 72.0, 28.0, dress_navy);
    // 背面完整无遮挡 3 段星空大尾巴（从腰中根部垂向左下，水平镜像后正好对应正面右下尾巴！）
    fill_ellipse_rgb(&mut img, bx - 6.0, 376.0, 22.0, 38.0, tail_star);
    fill_ellipse_rgb(&mut img, bx - 32.0, 442.0, 30.0, 54.0, tail_star);
    fill_ellipse_rgb(&mut img, bx - 68.0, 498.0, 30.0, 32.0, tail_tip);

    let mut out = Vec::new();
    let enc = image::codecs::png::PngEncoder::new(Cursor::new(&mut out));
    image::ImageEncoder::write_image(enc, img.as_raw(), w, h, image::ColorType::Rgba8.into())
        .expect("encode synthetic turnaround png");
    out
}

#[test]
fn test_soulrig_v5_phase2_multiview_turnaround_60_90_layers_e2e() {
    use studio_rig::multiview::*;

    let png_bytes = synthesize_offline_turnaround_png();

    // 1. 验证三视图自动切分、零白边去背与基线对齐
    let split_opts = TurnaroundSplitOptions {
        target_height: 512,
        ..Default::default()
    };
    let views = split_turnaround_sheet(&png_bytes, &split_opts).expect("split turnaround sheet");
    assert!(!views.metrics.had_native_alpha);
    assert_eq!(views.metrics.detected_bg_rgb, [255, 255, 255]);
    assert_eq!(views.front.dimensions(), views.side.dimensions());
    assert_eq!(views.front.dimensions(), views.back.dimensions());
    assert_eq!(views.front.height(), 512);
    // 四角必须完全透明（背景干净去除）
    assert_eq!(views.front.get_pixel(0, 0)[3], 0);
    assert_eq!(views.side.get_pixel(0, 0)[3], 0);
    assert_eq!(views.back.get_pixel(0, 0)[3], 0);

    // 2. 构造合成 2.5D normal & aux map 测试每层 UV 精准挂载
    let cw = views.front.width();
    let ch = views.front.height();
    let normal_img = image::RgbaImage::from_pixel(cw, ch, image::Rgba([138, 128, 250, 255]));
    let aux_img = image::RgbaImage::from_pixel(cw, ch, image::Rgba([180, 220, 160, 255]));
    let mut normal_png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(Cursor::new(&mut normal_png)),
        normal_img.as_raw(),
        cw,
        ch,
        image::ColorType::Rgba8.into(),
    )
    .unwrap();
    let mut aux_png = Vec::new();
    image::ImageEncoder::write_image(
        image::codecs::png::PngEncoder::new(Cursor::new(&mut aux_png)),
        aux_img.as_raw(),
        cw,
        ch,
        image::ColorType::Rgba8.into(),
    )
    .unwrap();

    // 3. 执行完整 decompose_turnaround_v5
    let build_opts = TurnaroundBuildOptions {
        project_name: "Offline Starcat Turnaround Test".into(),
        target_max_dim: 512,
        split: split_opts,
        normal_map_png: Some(normal_png),
        aux_depth_map_png: Some(aux_png),
        ..Default::default()
    };
    let out = decompose_turnaround_v5(&png_bytes, &build_opts, None)
        .expect("decompose_turnaround_v5 must succeed");

    // 4. 核验商业级 60–90 层、100% 语义识别率、无损 PSD 往返
    assert!(
        (60..=90).contains(&out.report.layer_count),
        "expected 60..=90 layers, got {}",
        out.report.layer_count
    );
    assert_eq!(
        out.report.recognized_layer_count,
        out.report.layer_count,
        "all commercial layers must be recognized (0 Unknown), inventory={:?}",
        out.report.part_inventory
    );
    assert!((out.report.semantic_recognition_rate - 1.0).abs() < 1e-5);

    let psd_roundtrip = read_psd(&out.psd_bytes).expect("PSD must roundtrip cleanly");
    assert_eq!(psd_roundtrip.layers.len(), out.report.layer_count);

    // 5. 核验侧面 3D 校准、背面融合、v5 物理/碰撞/弧线/迟滞与 2.5D 贴图挂载
    assert!(out.report.side_calibration.facing_left);
    assert!(out.report.side_calibration.nose_protrusion_px > 1.0);
    assert!(out.report.side_calibration.cat_ear_thickness_px > 2.0);
    assert!(out.report.side_calibration.tail_arc_depth_px > 10.0);
    assert!(out.report.back_hair_coverage_px > 500);
    assert!(out.report.tail_coverage_px > 200);
    assert!(out.report.validation_ok);
    assert!(out.rig_doc.validate().is_ok());

    let shell = out
        .rig_doc
        .proxy_head_shell
        .as_ref()
        .expect("calibrated ProxyHeadShell must be present");
    assert!(shell.enabled);
    assert!(shell.radii[2] > 15.0);
    assert_eq!(out.report.collider_count, 6);
    assert!(out.report.physics_chain_count >= 10);
    assert!(out.report.spherical_arc_grid_count >= 1);
    assert!(out.report.hysteresis_mesh_count >= 4);
    assert_eq!(out.report.attached_normal_meshes, out.report.mesh_count);
    assert_eq!(out.report.attached_aux_meshes, out.report.mesh_count);

    // 6. 核验 .soulrig 容器往返 + 多角度求值与 CPU 软光栅渲染无崩溃
    let sr_bytes = write_soulrig_bytes(&out.rig_doc).expect("write .soulrig");
    let reloaded = read_soulrig_bytes(&sr_bytes).expect("read .soulrig");
    assert!(reloaded.validate().is_ok());

    let mut rt = RigRuntime::from_document(&reloaded);
    rt.set_param(&reloaded, PARAM_ANGLE_X, 38.0);
    rt.set_param(&reloaded, PARAM_CAT_EAR_L, 0.8);
    rt.set_param(&reloaded, PARAM_TAIL_SWAY_1, 0.7);
    rt.set_param(&reloaded, PARAM_TAIL_SWAY_2, 0.85);
    rt.set_param(&reloaded, PARAM_TAIL_SWAY_3, 0.95);
    let eval = rt.evaluate(&reloaded, Vec::new());
    assert_eq!(eval.meshes.len(), reloaded.meshes.len());

    let rasterizer = CpuRasterizer::from_document(&reloaded).expect("build rasterizer");
    let frame_rgba = rasterizer
        .render_rgba(&reloaded, &eval, 256, 256, Some([18, 22, 36, 255]))
        .expect("render multiview rig");
    assert_eq!(frame_rgba.len(), 256 * 256 * 4);
}

#[test]
fn test_v6_glue_binding_eliminates_seam_gap_across_meshes() {
    let make_mesh = |id: &str, sem: SemanticPart, pts: Vec<Point2>, delta_x: f32| ArtMesh {
        id: id.into(),
        name: id.into(),
        texture_id: "t".into(),
        parent_deformer_id: None,
        render_group_id: None,
        semantic: sem,
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
        indices: vec![0, 1, 2],
        key_grid: KeyGrid::empty(),
        blend_bindings: vec![BlendBinding {
            id: format!("{id}_shift"),
            param_id: PARAM_ANGLE_X.into(),
            ref_value: 0.0,
            peak_value: 30.0,
            limit: BlendLimit::new(-1.0, 1.0),
            delta: vec![[delta_x, 0.0]; pts.len()],
            quad_delta: None,
        }],
        positions: pts,
        draw_order: 10,
        draw_order_grid: None,
        opacity: 1.0,
        opacity_grid: None,
        multiply_color: [1.0; 4],
        screen_color: [0.0; 4],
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

    // 两个网格在休息位共享接缝点 (100, 100)，但在 ParamAngleX=30 时本会各自反向漂移 +24px / -16px（40px 裂缝）
    let face = make_mesh("mesh_face", SemanticPart::Face, vec![[80.0, 60.0], [120.0, 60.0], [100.0, 100.0]], 24.0);
    let neck = make_mesh("mesh_neck", SemanticPart::Neck, vec![[100.0, 100.0], [85.0, 150.0], [115.0, 150.0]], -16.0);

    let mut doc = SoulRigDocument {
        schema_version: SOULRIG_SCHEMA_VERSION.into(),
        id: "v6_glue_test".into(),
        name: "V6 Glue Test".into(),
        created_at: String::new(),
        updated_at: String::new(),
        canvas: CanvasMeta::new(256, 256),
        textures: vec![],
        parameters: vec![ParameterDef::new(PARAM_ANGLE_X, "AngleX", -40.0, 0.0, 40.0, "Head")],
        deformers: vec![],
        meshes: vec![face, neck],
        render_groups: vec![],
        physics_groups: vec![],
        ik_chains: vec![],
        proxy_head_shell: None,
        colliders: vec![],
        glue_bindings: vec![GlueBinding {
            id: "glue_face_neck".into(),
            mesh_a: "mesh_face".into(),
            mesh_b: "mesh_neck".into(),
            intensity: 1.0,
            pairs: vec![GlueVertexPair {
                vertex_a: 2,
                vertex_b: 0,
                weight_a: 0.70,
            }],
        }],
        expressions: vec![],
        behavior: BehaviorConfig::default(),
        layers: vec![],
        metadata: Default::default(),
    };
    assert!(doc.validate().is_ok());

    // 1. 求值验证：原本 40px 的跨网格裂缝被精确焊合至 0 gap，目标坐标 = 124*0.7 + 84*0.3 = 112.0
    let mut params = doc.default_param_map();
    params.insert(PARAM_ANGLE_X.into(), 30.0);
    let eval = RigRuntime::evaluate_with_params(&doc, &params, vec![]);
    let pa = eval.meshes[eval.mesh_index_by_id["mesh_face"]].positions[2];
    let pb = eval.meshes[eval.mesh_index_by_id["mesh_neck"]].positions[0];
    let gap = (pa[0] - pb[0]).hypot(pa[1] - pb[1]);
    assert!(gap < 1e-4, "GlueBinding must weld seam vertices with 0 gap, got {gap}");
    assert!((pa[0] - 112.0).abs() < 1e-3 && (pa[1] - 100.0).abs() < 1e-3, "unexpected welded pos: {pa:?}");

    // 2. 向后兼容：缺少 glue_bindings 字段的旧版 JSON 必须反序列化成功
    let mut val = serde_json::to_value(&doc).unwrap();
    val.as_object_mut().unwrap().remove("glue_bindings");
    let legacy_doc: SoulRigDocument = serde_json::from_value(val).expect("legacy doc without glue_bindings must deserialize");
    assert!(legacy_doc.glue_bindings.is_empty());

    // 3. 验证 validate() 严格拦截 NaN / OOB / 未知 mesh，且运行时优雅跳过不 panic、不产出 NaN
    let mut bad_nan = doc.clone();
    bad_nan.glue_bindings[0].pairs[0].weight_a = f32::NAN;
    assert!(bad_nan.validate().is_err(), "NaN weight_a must fail validate()");
    let eval_nan = RigRuntime::evaluate_with_params(&bad_nan, &params, vec![]);
    for m in &eval_nan.meshes {
        for p in &m.positions {
            assert!(p[0].is_finite() && p[1].is_finite(), "NaN glue must not poison output");
        }
    }

    let mut bad_oob = doc.clone();
    bad_oob.glue_bindings[0].pairs[0].vertex_b = 999;
    assert!(bad_oob.validate().is_err(), "OOB vertex_b must fail validate()");
    let eval_oob = RigRuntime::evaluate_with_params(&bad_oob, &params, vec![]);
    assert_eq!(eval_oob.meshes.len(), 2);

    doc.glue_bindings[0].intensity = 1.5;
    assert!(doc.validate().is_err(), "intensity > 1.0 must fail validate()");
}

#[test]
fn test_v6_closed_mouth_hides_interior_and_arms_activate_dual_complex_skinning() {
    use studio_rig::multiview::*;

    let png_bytes = synthesize_offline_turnaround_png();
    let build_opts = TurnaroundBuildOptions {
        project_name: "V6 Mouth and DCS Arm Check".into(),
        target_max_dim: 512,
        split: TurnaroundSplitOptions {
            target_height: 512,
            ..Default::default()
        },
        ..Default::default()
    };
    let out = decompose_turnaround_v5(&png_bytes, &build_opts, None)
        .expect("decompose_turnaround_v5 v6 must succeed");
    let doc = &out.rig_doc;
    assert!(doc.validate().is_ok());

    // 1. 闭口态 ParamMouthOpenY = 0.0 时 Mouth_Interior 不透明度严格为 0.0（根除闭口鲜红杠！）
    let mouth_int = doc
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::MouthInterior)
        .expect("MouthInterior mesh must exist");
    let mut p_closed = doc.default_param_map();
    p_closed.insert(PARAM_MOUTH_OPEN_Y.into(), 0.0);
    let f_closed = RigRuntime::evaluate_with_params(doc, &p_closed, vec![]);
    let closed_op = f_closed.meshes[f_closed.mesh_index_by_id[&mouth_int.id]].opacity;
    assert!(
        closed_op <= 1e-5,
        "MouthInterior must have opacity 0.0 at ParamMouthOpenY=0, got {closed_op}"
    );

    let mut p_open = doc.default_param_map();
    p_open.insert(PARAM_MOUTH_OPEN_Y.into(), 1.0);
    let f_open = RigRuntime::evaluate_with_params(doc, &p_open, vec![]);
    let open_op = f_open.meshes[f_open.mesh_index_by_id[&mouth_int.id]].opacity;
    assert!(
        open_op >= 0.95,
        "MouthInterior must be visible at ParamMouthOpenY=1, got {open_op}"
    );

    // 2. 即使外部 PSD 同时提供 Mouth_Upper_Skin/Mouth_Lower_Skin，启用 industrial_dual_mouth + hide_mouth_interior_when_closed 也不得被短路
    let mouth_layers = vec![
        make_solid_rect_layer("Face", 160, 100, 192, 180, [252, 226, 212, 255], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Interior", 236, 224, 40, 26, [150, 56, 78, 255], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Upper_Skin", 232, 218, 48, 10, [252, 226, 212, 135], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Lower_Skin", 232, 244, 48, 10, [252, 226, 212, 135], BlendMode::Normal),
        make_solid_rect_layer("Mouth_Lip", 236, 232, 40, 6, [180, 96, 112, 255], BlendMode::Normal),
    ];
    let dual_opts = AutoRigOptions {
        project_name: "DualMouthNoShortCircuit".into(),
        hide_mouth_interior_when_closed: true,
        industrial_dual_mouth: true,
        ..Default::default()
    };
    let dual_rig = auto_rig_from_layers(&mouth_layers, 512, 512, &dual_opts, None).unwrap();
    let dm_int = dual_rig
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::MouthInterior)
        .unwrap();
    let mut dp = dual_rig.default_param_map();
    dp.insert(PARAM_MOUTH_OPEN_Y.into(), 0.0);
    let df = RigRuntime::evaluate_with_params(&dual_rig, &dp, vec![]);
    let dm_op = df.meshes[df.mesh_index_by_id[&dm_int.id]].opacity;
    assert!(
        dm_op <= 1e-5,
        "has_mouth_skin must not short-circuit hide_mouth_interior_when_closed, got opacity={dm_op}"
    );

    // 3. 左右手臂激活 2D Dual-Complex Harmonic Skinning (DCS) 且无 6 段碎臂
    let arm_l = doc
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::ArmUpperLeft)
        .expect("continuous ArmUpperLeft mesh must exist");
    let arm_r = doc
        .meshes
        .iter()
        .find(|m| m.semantic == SemanticPart::ArmUpperRight)
        .expect("continuous ArmUpperRight mesh must exist");
    let sb_l = arm_l
        .skin_binding
        .as_ref()
        .expect("ArmUpperLeft must have active Dual-Complex skin_binding");
    let sb_r = arm_r
        .skin_binding
        .as_ref()
        .expect("ArmUpperRight must have active Dual-Complex skin_binding");
    assert!(sb_l.use_dual_complex && sb_l.bones.len() == 2);
    assert!(sb_r.use_dual_complex && sb_r.bones.len() == 2);

    // 弯曲手臂验证 DCS 求值全有限且顶点真实移动
    let mut p_bend = doc.default_param_map();
    p_bend.insert(PARAM_ARM_L_SHOULDER.into(), 45.0);
    p_bend.insert(PARAM_ARM_L_ELBOW.into(), 65.0);
    p_bend.insert(PARAM_ARM_R_SHOULDER.into(), 45.0);
    p_bend.insert(PARAM_ARM_R_ELBOW.into(), 65.0);
    let f_rest = RigRuntime::evaluate_with_params(doc, &doc.default_param_map(), vec![]);
    let f_bend = RigRuntime::evaluate_with_params(doc, &p_bend, vec![]);
    let max_disp_l = f_rest.meshes[f_rest.mesh_index_by_id[&arm_l.id]]
        .positions
        .iter()
        .zip(f_bend.meshes[f_bend.mesh_index_by_id[&arm_l.id]].positions.iter())
        .map(|(a, b)| {
            assert!(b[0].is_finite() && b[1].is_finite());
            (b[0] - a[0]).hypot(b[1] - a[1])
        })
        .fold(0.0f32, f32::max);
    assert!(
        max_disp_l > 5.0,
        "DCS-skinned left arm must deform smoothly when shoulder/elbow bend, max_disp={max_disp_l}"
    );

    // 4. 自动生成的跨网格 GlueBinding 必须存在且有效
    assert!(
        !doc.glue_bindings.is_empty(),
        "autorig v6 must auto-generate cross-mesh glue_bindings"
    );
}
