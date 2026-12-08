//! SoulRig v5 Phase 2 三视图多视角融合 + 60–90 层商业级 Showcase 生成器。
//!
//! 用法（全部路径通过 CLI 参数传入，零硬编码路径）：
//! ```text
//! cargo run -p studio-rig --example build_turnaround_showcase --release -- \
//!   --input <turnaround.png> \
//!   --out-dir <output_dir> \
//!   --name "Gemini Starcat v5" \
//!   --python <python.exe> \
//!   --bake-script <tools/bake-normal-depth.py>
//! ```

use std::f32::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};
use studio_rig::container::{read_soulrig_file, write_soulrig_bytes};
use studio_rig::eval::RigRuntime;
use studio_rig::ir::*;
use studio_rig::multiview::{
    TurnaroundBuildOptions, TurnaroundSplitOptions, decompose_turnaround_v5, split_turnaround_sheet,
};
use studio_rig::physics::PhysicsSolver;
use studio_rig::psd::read_psd;
use studio_rig::raster::{Cpu25DPreviewConfig, CpuRasterizer};

struct CliArgs {
    input: PathBuf,
    out_dir: PathBuf,
    name: String,
    stem: String,
    target_height: u32,
    python: Option<PathBuf>,
    bake_script: Option<PathBuf>,
    normal_map: Option<PathBuf>,
    aux_map: Option<PathBuf>,
}

fn parse_args() -> Result<CliArgs, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut name = "Gemini Starcat v5".to_string();
    let mut stem = "gemini-starcat-v5".to_string();
    let mut target_height: u32 = 1280;
    let mut python: Option<PathBuf> = None;
    let mut bake_script: Option<PathBuf> = None;
    let mut normal_map: Option<PathBuf> = None;
    let mut aux_map: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" => {
                i += 1;
                input = args.get(i).map(PathBuf::from);
            }
            "--out-dir" => {
                i += 1;
                out_dir = args.get(i).map(PathBuf::from);
            }
            "--name" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    name = v.clone();
                }
            }
            "--stem" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    stem = v.clone();
                }
            }
            "--target-height" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    target_height = v.parse::<u32>().map_err(|e| format!("bad --target-height: {e}"))?;
                }
            }
            "--python" => {
                i += 1;
                python = args.get(i).map(PathBuf::from);
            }
            "--bake-script" => {
                i += 1;
                bake_script = args.get(i).map(PathBuf::from);
            }
            "--normal-map" => {
                i += 1;
                normal_map = args.get(i).map(PathBuf::from);
            }
            "--aux-map" => {
                i += 1;
                aux_map = args.get(i).map(PathBuf::from);
            }
            other => {
                return Err(format!("unknown argument: {other}"));
            }
        }
        i += 1;
    }

    let input = input.ok_or_else(|| "missing required --input <turnaround.png>".to_string())?;
    let out_dir = out_dir.ok_or_else(|| "missing required --out-dir <dir>".to_string())?;
    Ok(CliArgs {
        input,
        out_dir,
        name,
        stem,
        target_height,
        python,
        bake_script,
        normal_map,
        aux_map,
    })
}

fn draw_panel_frame(dst: &mut RgbaImage, cell: &RgbaImage, ox: u32, oy: u32) {
    let cw = cell.width();
    let ch = cell.height();
    for y in 0..ch {
        for x in 0..cw {
            let px = *cell.get_pixel(x, y);
            dst.put_pixel(ox + x, oy + y, px);
        }
    }
    // 细微边框便于 6 格视觉分辨
    let border = Rgba([62, 74, 108, 255]);
    for x in 0..cw {
        dst.put_pixel(ox + x, oy, border);
        dst.put_pixel(ox + x, oy + ch - 1, border);
    }
    for y in 0..ch {
        dst.put_pixel(ox, oy + y, border);
        dst.put_pixel(ox + cw - 1, oy + y, border);
    }
}

fn run_baker_if_requested(
    front_canonical_path: &Path,
    out_dir: &Path,
    python: &Path,
    bake_script: &Path,
) -> Result<(PathBuf, PathBuf), String> {
    let normal_out = out_dir.join("normal.png");
    let aux_out = out_dir.join("aux_depth.png");
    let status = Command::new(python)
        .arg(bake_script)
        .arg(front_canonical_path)
        .arg("--out-dir")
        .arg(out_dir)
        .arg("--normal-out")
        .arg(&normal_out)
        .arg("--aux-out")
        .arg(&aux_out)
        .arg("--backend")
        .arg("auto")
        .arg("--max-dim")
        .arg("0")
        .status()
        .map_err(|e| format!("failed to launch bake-normal-depth.py: {e}"))?;
    if !status.success() {
        return Err(format!("bake-normal-depth.py exited with status {status}"));
    }
    Ok((normal_out, aux_out))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = parse_args().map_err(|e| format!("CLI error: {e}"))?;
    fs::create_dir_all(&cli.out_dir)?;

    let turnaround_bytes = fs::read(&cli.input)?;
    println!(
        "[showcase] Loaded turnaround sheet {:?} ({} bytes)",
        cli.input,
        turnaround_bytes.len()
    );

    // 1. 先切分标准三视图并保存 front_canonical.png（供 2.5D 法线/深度烘焙与 UV 1:1 对齐）
    let split_opts = TurnaroundSplitOptions {
        target_height: cli.target_height,
        ..Default::default()
    };
    let preview_views = split_turnaround_sheet(&turnaround_bytes, &split_opts)?;
    let front_canonical_path = cli.out_dir.join("front_canonical.png");
    preview_views.front.save(&front_canonical_path)?;
    preview_views
        .side
        .save(cli.out_dir.join("side_canonical.png"))?;
    preview_views
        .back
        .save(cli.out_dir.join("back_canonical.png"))?;

    // 2. 烘焙或加载 2.5D 法线/深度贴图
    let (normal_path_opt, aux_path_opt) = if let (Some(py), Some(script)) =
        (cli.python.as_deref(), cli.bake_script.as_deref())
    {
        let (n, a) = run_baker_if_requested(&front_canonical_path, &cli.out_dir, py, script)?;
        (Some(n), Some(a))
    } else {
        (cli.normal_map.clone(), cli.aux_map.clone())
    };

    let normal_map_png = match normal_path_opt.as_deref() {
        Some(p) if p.is_file() => Some(fs::read(p)?),
        _ => None,
    };
    let aux_depth_map_png = match aux_path_opt.as_deref() {
        Some(p) if p.is_file() => Some(fs::read(p)?),
        _ => None,
    };

    // 3. 运行 SoulRig v5 Phase 2 全流程多视角融合 + 60–90 层自动拆层与绑定
    let build_opts = TurnaroundBuildOptions {
        project_name: cli.name.clone(),
        target_max_dim: cli.target_height,
        split: split_opts,
        normal_map_png,
        aux_depth_map_png,
        ..Default::default()
    };
    let output = decompose_turnaround_v5(&turnaround_bytes, &build_opts, None)?;

    // 4. 写出 PSD 与 .soulrig 并做往返自校验
    let psd_path = cli.out_dir.join(format!("{}-layers.psd", cli.stem));
    fs::write(&psd_path, &output.psd_bytes)?;
    let parsed_psd = read_psd(&output.psd_bytes)?;
    assert_eq!(
        parsed_psd.layers.len(),
        output.psd_doc.layers.len(),
        "PSD roundtrip layer count mismatch"
    );

    let soulrig_path = cli.out_dir.join(format!("{}.soulrig", cli.stem));
    let soulrig_bytes = write_soulrig_bytes(&output.rig_doc)?;
    fs::write(&soulrig_path, &soulrig_bytes)?;
    let reloaded_doc = read_soulrig_file(&soulrig_path)?;
    reloaded_doc.validate()?;

    let report_path = cli.out_dir.join("showcase_report.json");
    fs::write(&report_path, serde_json::to_string_pretty(&output.report)?)?;

    println!(
        "[showcase] Built {} | canvas={}x{} | layers={} (rec={:.1}%) | meshes={} | deformers={} | physics={} | colliders={} | spherical_arc={} | hysteresis={} | normal_meshes={} | aux_meshes={}",
        reloaded_doc.name,
        output.report.width,
        output.report.height,
        output.report.layer_count,
        output.report.semantic_recognition_rate * 100.0,
        output.report.mesh_count,
        output.report.deformer_count,
        output.report.physics_chain_count,
        output.report.collider_count,
        output.report.spherical_arc_grid_count,
        output.report.hysteresis_mesh_count,
        output.report.attached_normal_meshes,
        output.report.attached_aux_meshes
    );

    // 5. 渲染 6 角度多态高清 Contact Sheet (3x2 = 1620x1440)
    let rasterizer = CpuRasterizer::from_document(&reloaded_doc)?;
    let cell_w: u32 = 540;
    let cell_h: u32 = 720;
    let bg_dark: [u8; 4] = [18, 22, 36, 255];

    struct AngleShot {
        title: &'static str,
        yaw: f32,
        pitch: f32,
        roll: f32,
        body_x: f32,
        eye_l: f32,
        eye_r: f32,
        eye_smile: f32,
        gaze_x: f32,
        mouth_open: f32,
        mouth_form: f32,
        blush: f32,
        cat_ear_l: f32,
        cat_ear_r: f32,
        tail_1: f32,
        tail_2: f32,
        tail_3: f32,
        skirt_o: f32,
        skirt_m: f32,
        skirt_i: f32,
        enable_25d: bool,
        light_az: f32,
    }

    let shots = [
        AngleShot {
            title: "-40 deg Yaw",
            yaw: -40.0,
            pitch: 0.0,
            roll: -5.0,
            body_x: -9.0,
            eye_l: 1.0,
            eye_r: 1.0,
            eye_smile: 0.1,
            gaze_x: -0.55,
            mouth_open: 0.0,
            mouth_form: 0.35,
            blush: 0.15,
            cat_ear_l: -0.35,
            cat_ear_r: 0.45,
            tail_1: -0.65,
            tail_2: -0.82,
            tail_3: -0.92,
            skirt_o: -0.45,
            skirt_m: -0.35,
            skirt_i: -0.25,
            enable_25d: true,
            light_az: -42.0,
        },
        AngleShot {
            title: "-20 deg Yaw",
            yaw: -20.0,
            pitch: 4.0,
            roll: -3.0,
            body_x: -4.5,
            eye_l: 1.0,
            eye_r: 1.0,
            eye_smile: 0.2,
            gaze_x: -0.25,
            mouth_open: 0.0,
            mouth_form: 0.55,
            blush: 0.2,
            cat_ear_l: 0.25,
            cat_ear_r: -0.20,
            tail_1: -0.30,
            tail_2: -0.45,
            tail_3: -0.58,
            skirt_o: -0.22,
            skirt_m: -0.18,
            skirt_i: -0.12,
            enable_25d: true,
            light_az: -30.0,
        },
        AngleShot {
            title: "0 deg Front + 2.5D Rim",
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            body_x: 0.0,
            eye_l: 1.0,
            eye_r: 1.0,
            eye_smile: 0.0,
            gaze_x: 0.0,
            mouth_open: 0.0,
            mouth_form: 0.30,
            blush: 0.15,
            cat_ear_l: 0.0,
            cat_ear_r: 0.0,
            tail_1: 0.0,
            tail_2: 0.0,
            tail_3: 0.0,
            skirt_o: 0.0,
            skirt_m: 0.0,
            skirt_i: 0.0,
            enable_25d: true,
            light_az: -34.0,
        },
        AngleShot {
            title: "+20 deg Yaw + CatEar + Tail",
            yaw: 20.0,
            pitch: -3.0,
            roll: 5.0,
            body_x: 5.0,
            eye_l: 1.0,
            eye_r: 1.0,
            eye_smile: 0.35,
            gaze_x: 0.35,
            mouth_open: 0.25,
            mouth_form: 0.80,
            blush: 0.35,
            cat_ear_l: 0.92,
            cat_ear_r: -0.68,
            tail_1: 0.72,
            tail_2: 0.88,
            tail_3: 0.96,
            skirt_o: 0.55,
            skirt_m: 0.44,
            skirt_i: 0.32,
            enable_25d: true,
            light_az: 36.0,
        },
        AngleShot {
            title: "+40 deg Yaw",
            yaw: 40.0,
            pitch: 0.0,
            roll: 6.0,
            body_x: 9.0,
            eye_l: 1.0,
            eye_r: 1.0,
            eye_smile: 0.15,
            gaze_x: 0.55,
            mouth_open: 0.0,
            mouth_form: 0.40,
            blush: 0.20,
            cat_ear_l: 0.50,
            cat_ear_r: -0.45,
            tail_1: 0.58,
            tail_2: 0.78,
            tail_3: 0.90,
            skirt_o: 0.42,
            skirt_m: 0.35,
            skirt_i: 0.26,
            enable_25d: true,
            light_az: 44.0,
        },
        AngleShot {
            title: "Pitch +20 deg / Smile",
            yaw: 6.0,
            pitch: 20.0,
            roll: 8.0,
            body_x: 2.0,
            eye_l: 0.22,
            eye_r: 1.0,
            eye_smile: 0.85,
            gaze_x: 0.12,
            mouth_open: 0.62,
            mouth_form: 0.95,
            blush: 0.75,
            cat_ear_l: 0.65,
            cat_ear_r: 0.55,
            tail_1: 0.42,
            tail_2: 0.62,
            tail_3: 0.78,
            skirt_o: 0.32,
            skirt_m: 0.28,
            skirt_i: 0.20,
            enable_25d: true,
            light_az: -22.0,
        },
    ];

    let mut sheet = RgbaImage::from_pixel(cell_w * 3, cell_h * 2, Rgba(bg_dark));
    for (idx, shot) in shots.iter().enumerate() {
        let mut runtime = RigRuntime::from_document(&reloaded_doc);
        runtime.set_param(&reloaded_doc, PARAM_ANGLE_X, shot.yaw);
        runtime.set_param(&reloaded_doc, PARAM_ANGLE_Y, shot.pitch);
        runtime.set_param(&reloaded_doc, PARAM_ANGLE_Z, shot.roll);
        runtime.set_param(&reloaded_doc, PARAM_BODY_ANGLE_X, shot.body_x);
        runtime.set_param(&reloaded_doc, PARAM_EYE_L_OPEN, shot.eye_l);
        runtime.set_param(&reloaded_doc, PARAM_EYE_R_OPEN, shot.eye_r);
        runtime.set_param(&reloaded_doc, PARAM_EYE_L_SMILE, shot.eye_smile);
        runtime.set_param(&reloaded_doc, PARAM_EYE_R_SMILE, shot.eye_smile);
        runtime.set_param(&reloaded_doc, PARAM_EYE_BALL_X, shot.gaze_x);
        runtime.set_param(&reloaded_doc, PARAM_MOUTH_OPEN_Y, shot.mouth_open);
        runtime.set_param(&reloaded_doc, PARAM_MOUTH_FORM, shot.mouth_form);
        runtime.set_param(&reloaded_doc, PARAM_CHEEK_BLUSH, shot.blush);
        runtime.set_param(&reloaded_doc, PARAM_CAT_EAR_L, shot.cat_ear_l);
        runtime.set_param(&reloaded_doc, PARAM_CAT_EAR_R, shot.cat_ear_r);
        runtime.set_param(&reloaded_doc, PARAM_TAIL_SWAY_1, shot.tail_1);
        runtime.set_param(&reloaded_doc, PARAM_TAIL_SWAY_2, shot.tail_2);
        runtime.set_param(&reloaded_doc, PARAM_TAIL_SWAY_3, shot.tail_3);
        runtime.set_param(&reloaded_doc, PARAM_SKIRT_RUFFLE_OUTER, shot.skirt_o);
        runtime.set_param(&reloaded_doc, PARAM_SKIRT_RUFFLE_MID, shot.skirt_m);
        runtime.set_param(&reloaded_doc, PARAM_SKIRT_RUFFLE_INNER, shot.skirt_i);
        runtime.set_param(&reloaded_doc, PARAM_SKIRT_SWAY, shot.skirt_o * 0.8);

        let frame = runtime.evaluate(&reloaded_doc, Vec::new());
        let cfg_25d = Cpu25DPreviewConfig {
            enabled: shot.enable_25d,
            light_azimuth_deg: shot.light_az,
            light_elevation_deg: 32.0,
            toon_strength: 0.28,
            toon_softness: 0.22,
            shadow_tint: [0.85, 0.84, 0.96],
            rim_strength: 0.56,
            rim_color_rgb: [0.88, 0.94, 1.0],
            rim_radius_px: 2.2,
            hair_angel_ring_strength: 0.42,
            iris_cornea_gloss: 0.48,
            isolated_groups_enabled: true,
            head_angles_deg: [shot.yaw, shot.pitch, shot.roll],
            ..Cpu25DPreviewConfig::default()
        };
        let rgba = rasterizer.render_rgba_with_25d(
            &reloaded_doc,
            &frame,
            cell_w,
            cell_h,
            Some(bg_dark),
            AmbientLightConfig::default(),
            cfg_25d,
        )?;
        let cell = RgbaImage::from_raw(cell_w, cell_h, rgba)
            .ok_or("failed to build cell RGBA image")?;
        let col = (idx % 3) as u32;
        let row = (idx / 3) as u32;
        draw_panel_frame(&mut sheet, &cell, col * cell_w, row * cell_h);
        println!("[showcase] Rendered contact sheet panel {}: {}", idx + 1, shot.title);
    }

    let sheet_path = cli.out_dir.join("showcase_turnaround_angles.png");
    sheet.save(&sheet_path)?;

    // 6. 渲染 32 帧动态循环 Live2D GIF（含真实 XPBD 物理链驱动、±38° 转头、眨眼、猫耳、尾巴与裙摆！）
    let gif_w: u32 = 420;
    let gif_h: u32 = 560;
    let total_frames: usize = 32;
    let fps: f32 = 16.0;
    let dt = 1.0 / fps;

    let mut gif_runtime = RigRuntime::from_document(&reloaded_doc);
    let mut physics = PhysicsSolver::from_document(&reloaded_doc);

    // 预热半个周期使循环首尾物理衔接更丝滑
    for pre in 0..16 {
        let phase = (pre as f32 / total_frames as f32) * TAU;
        apply_motion_phase(&reloaded_doc, &mut gif_runtime, phase);
        physics.step(&reloaded_doc, &mut gif_runtime.params, dt);
    }

    let gif_path = cli.out_dir.join("showcase_live2d_motion.gif");
    let mut gif_buf = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut gif_buf, 10);
        encoder.set_repeat(Repeat::Infinite)?;
        let delay = Delay::from_numer_denom_ms(1000, fps as u32);

        for fidx in 0..total_frames {
            let t = fidx as f32 / total_frames as f32;
            let phase = t * TAU;
            apply_motion_phase(&reloaded_doc, &mut gif_runtime, phase);
            physics.step(&reloaded_doc, &mut gif_runtime.params, dt);

            let yaw = gif_runtime.get_param(&reloaded_doc, PARAM_ANGLE_X);
            let pitch = gif_runtime.get_param(&reloaded_doc, PARAM_ANGLE_Y);
            let roll = gif_runtime.get_param(&reloaded_doc, PARAM_ANGLE_Z);
            let eval = gif_runtime.evaluate(&reloaded_doc, physics.debug_chains(&reloaded_doc));
            let cfg_25d = Cpu25DPreviewConfig {
                enabled: true,
                light_azimuth_deg: -30.0 + (phase).sin() * 28.0,
                light_elevation_deg: 32.0,
                toon_strength: 0.26,
                toon_softness: 0.22,
                shadow_tint: [0.85, 0.84, 0.96],
                rim_strength: 0.52,
                rim_color_rgb: [0.88, 0.95, 1.0],
                rim_radius_px: 2.0,
                hair_angel_ring_strength: 0.40,
                iris_cornea_gloss: 0.46,
                isolated_groups_enabled: true,
                head_angles_deg: [yaw, pitch, roll],
                ..Cpu25DPreviewConfig::default()
            };
            let rgba = rasterizer.render_rgba_with_25d(
                &reloaded_doc,
                &eval,
                gif_w,
                gif_h,
                Some(bg_dark),
                AmbientLightConfig::default(),
                cfg_25d,
            )?;
            let img = RgbaImage::from_raw(gif_w, gif_h, rgba)
                .ok_or("failed to build GIF frame image")?;
            encoder.encode_frame(Frame::from_parts(img, 0, 0, delay))?;
        }
    }
    fs::write(&gif_path, &gif_buf)?;

    println!("[showcase] DONE!");
    println!("  soulrig       -> {}", soulrig_path.display());
    println!("  psd           -> {}", psd_path.display());
    println!("  contact_sheet -> {}", sheet_path.display());
    println!("  motion_gif    -> {} ({} bytes, {} frames)", gif_path.display(), gif_buf.len(), total_frames);
    println!("  report_json   -> {}", report_path.display());
    Ok(())
}

fn apply_motion_phase(doc: &SoulRigDocument, rt: &mut RigRuntime, phase: f32) {
    let yaw = 38.0 * phase.sin();
    let pitch = 14.0 * (phase * 2.0).sin();
    let roll = 8.0 * (phase + 0.4).sin();
    let body_x = 8.5 * phase.sin();
    let body_z = 5.0 * (phase + 0.3).sin();
    let breath = 0.5 + 0.5 * (phase * 2.0).sin();

    // 在 phase ≈ 1.4π 处执行一次自然眨眼
    let blink_dist = ((phase - 4.35).abs()).min((phase + TAU - 4.35).abs());
    let eye_open = if blink_dist < 0.34 {
        let u = (blink_dist / 0.34).clamp(0.0, 1.0);
        u * u
    } else {
        1.0
    };

    // 猫耳轻巧错相抖动 + 尾巴连续波浪推动（叠合物理求解器形成丝滑甩尾）
    let ear_l = 0.65 * (phase * 2.0 + 0.5).sin();
    let ear_r = 0.65 * (phase * 2.0 + 1.4).sin();
    let smile = 0.42 + 0.38 * (phase).cos().max(0.0);
    let mouth_open = 0.35 * (phase - 0.6).sin().max(0.0);

    rt.set_param(doc, PARAM_ANGLE_X, yaw);
    rt.set_param(doc, PARAM_ANGLE_Y, pitch);
    rt.set_param(doc, PARAM_ANGLE_Z, roll);
    rt.set_param(doc, PARAM_BODY_ANGLE_X, body_x);
    rt.set_param(doc, PARAM_BODY_ANGLE_Z, body_z);
    rt.set_param(doc, PARAM_BREATH, breath);
    rt.set_param(doc, PARAM_EYE_L_OPEN, eye_open);
    rt.set_param(doc, PARAM_EYE_R_OPEN, eye_open);
    rt.set_param(doc, PARAM_EYE_L_SMILE, smile * 0.45);
    rt.set_param(doc, PARAM_EYE_R_SMILE, smile * 0.45);
    rt.set_param(doc, PARAM_EYE_BALL_X, 0.55 * phase.sin());
    rt.set_param(doc, PARAM_EYE_BALL_Y, 0.30 * (phase * 2.0).sin());
    rt.set_param(doc, PARAM_MOUTH_FORM, smile);
    rt.set_param(doc, PARAM_MOUTH_OPEN_Y, mouth_open);
    rt.set_param(doc, PARAM_CHEEK_BLUSH, 0.22 + 0.25 * smile);
    rt.set_param(doc, PARAM_CAT_EAR_L, ear_l);
    rt.set_param(doc, PARAM_CAT_EAR_R, ear_r);
}
