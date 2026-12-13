//! Wave 10-A integration & red-team adversarial tests:
//! - Dual-engine decomposer (`NanoBanana3Backend` + `SeeThroughLocalBackend`)
//! - Bounded QA-driven targeted single-layer repair loop & malicious out-of-ticket rejection (P1 #6)
//! - Cloud batch integrity, lock-region, non-fakeable NCC & retry-loop verification (P1 #7, P2 #4)
//! - Real alpha-mask anchor & bilateral merged-eye validation (P1 #8)
//! - Dangling ref rejection & exact Tarjan SCC cycle ticketing (P1 #9)
//! - Corrupt RGBA buffer, independent P95 color bleed, and multi-pixel cavity seam checks (P1 #10)
//! - Mandatory Rig + non-empty head-turn poses, spatial collinear overlap & collapse checks (P1 #11)
//! - Real PNG header dimension verification & accurate VRAM ticket attribution (P1 #12)
//! - `.soulrig` v5 executable publish trust boundary, `load_publishable_soulrig`, streaming SHA-256,
//!   symmetric bounds, duplicate/overlap TOC rejection, and legacy `SOULRIG1` compat (P1 #13, #14, P2 #1-#5)

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use image::codecs::png::PngEncoder;
use image::{ColorType, ImageEncoder, Rgba, RgbaImage};
use studio_rig::autorig::{AutoRigOptions, auto_rig_from_layers};
use studio_rig::container::write_soulrig_bytes;
use studio_rig::container_v5::{
    InteropMetadataV5, PackV5Options, SOULRIG5_MAGIC, load_any_soulrig, load_publishable_soulrig,
    read_soulrig_v5_bytes, write_soulrig_v5_bytes,
};
use studio_rig::decompose::AnimeFaceLandmarks;
use studio_rig::decomposer_v5::{
    BackendPolicy, BackendProvenance, DecomposeInputV5, DecomposeJobStatus, DecomposedLayerOutput,
    DecomposerBackend, DecomposerError, DecomposerOrchestrator, FaceAnchorSetV5,
    LayerRepairRequest, LayerRepairTarget, LayerSemanticManifestV5, LayerSpecV5,
    MANIFEST_V5_SCHEMA, MAX_AUTO_REPAIR_ROUNDS, NanoBanana3Backend, NanoBanana3Config,
    NanoBananaBatchGroup, NanoBananaBatchPlan, NanoBananaBatchResponse, NanoBananaLayerPayload,
    NanoBananaTransport, SeeThroughLocalBackend, SeeThroughLocalConfig, Sha256Hasher,
    compute_alpha_coverage, compute_layer_source_alignment_ncc, sha256_hex,
};
use studio_rig::ir::{
    BlendMode, BodySide, PARAM_ANGLE_X, SemanticPart, SoulRigDocument,
};
use studio_rig::psd::{
    PsdDocument, PsdLayer, generate_demo_character_psd, psd_key_from_blend_mode, write_psd,
};
use studio_rig::qa_gate::{
    MODEL_VRAM_TICKET_ID, QaFailureCode, QaGateBudget, QaGateCategory, RgbaLayerData, run_qa_gates,
};

// ============================================================================
// Synthetic Character Helpers (100% deterministic, offline)
// ============================================================================

fn build_synthetic_character_source(w: u32, h: u32) -> (Vec<u8>, AnimeFaceLandmarks) {
    let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));

    let fill_rect = |img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, col: [u8; 4]| {
        for y in y0.min(h)..y1.min(h) {
            for x in x0.min(w)..x1.min(w) {
                img.put_pixel(x, y, Rgba(col));
            }
        }
    };

    // Back hair
    fill_rect(&mut img, 50, 24, 206, 224, [38, 48, 82, 255]);
    // Torso / body
    fill_rect(&mut img, 74, 152, 182, 248, [56, 74, 128, 255]);
    // Neck
    fill_rect(&mut img, 114, 134, 142, 162, [242, 212, 194, 255]);
    // Face
    fill_rect(&mut img, 78, 48, 178, 142, [248, 222, 204, 255]);
    // Right eye (image left) & Left eye (image right)
    fill_rect(&mut img, 92, 82, 116, 100, [245, 245, 250, 255]);
    fill_rect(&mut img, 98, 85, 110, 97, [48, 72, 150, 255]);
    fill_rect(&mut img, 140, 82, 164, 100, [245, 245, 250, 255]);
    fill_rect(&mut img, 146, 85, 158, 97, [48, 72, 150, 255]);
    // Mouth
    fill_rect(&mut img, 116, 116, 140, 126, [188, 92, 104, 255]);
    // Front bangs
    fill_rect(&mut img, 72, 34, 184, 72, [44, 56, 96, 255]);

    let mut png = Vec::new();
    let enc = PngEncoder::new(Cursor::new(&mut png));
    enc.write_image(img.as_raw(), w, h, ColorType::Rgba8.into())
        .expect("encode synthetic png");

    let landmarks = AnimeFaceLandmarks {
        canvas_width: w,
        canvas_height: h,
        fg_bbox: [50.0, 24.0, 206.0, 248.0],
        head_bbox: [50.0, 24.0, 206.0, 148.0],
        face_bbox: [78.0, 48.0, 178.0, 142.0],
        right_eye_box: [92.0, 82.0, 116.0, 100.0],
        left_eye_box: [140.0, 82.0, 164.0, 100.0],
        right_pupil: [104.0, 91.0],
        left_pupil: [152.0, 91.0],
        mouth_center: [128.0, 121.0],
        mouth_width: 24.0,
        neck_box: [114.0, 134.0, 142.0, 162.0],
        shoulder_y: 156.0,
        accessory_boxes: Vec::new(),
    };

    (png, landmarks)
}

fn solid_rgba_rect(w: u32, h: u32, col: [u8; 4]) -> Vec<u8> {
    let mut buf = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        buf.extend_from_slice(&col);
    }
    buf
}

fn dark_rect_with_white_halo(w: u32, h: u32, core_col: [u8; 3]) -> Vec<u8> {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let border = x < 2 || y < 2 || x + 2 >= w || y + 2 >= h;
            if border {
                buf[idx] = 255;
                buf[idx + 1] = 255;
                buf[idx + 2] = 255;
                buf[idx + 3] = 128;
            } else {
                buf[idx] = core_col[0];
                buf[idx + 1] = core_col[1];
                buf[idx + 2] = core_col[2];
                buf[idx + 3] = 255;
            }
        }
    }
    buf
}

fn build_rig_from_manifest(
    manifest: &LayerSemanticManifestV5,
    rgba_map: &HashMap<String, RgbaLayerData>,
) -> (SoulRigDocument, Vec<u8>) {
    let mut sorted = manifest.layers.clone();
    sorted.sort_by_key(|l| l.z_order);

    let mut psd_layers = Vec::with_capacity(sorted.len());
    for (idx, l) in sorted.iter().enumerate() {
        let img = &rgba_map[&l.id];
        psd_layers.push(PsdLayer {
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
        });
    }
    let psd_doc = PsdDocument {
        width: manifest.canvas_width,
        height: manifest.canvas_height,
        layers: psd_layers,
    };
    let psd_bytes = write_psd(&psd_doc).expect("write fixture psd");
    let opts = AutoRigOptions {
        project_name: "wave10-fixture".to_string(),
        hide_mouth_interior_when_closed: true,
        ..Default::default()
    };
    let rig_doc = auto_rig_from_layers(
        &psd_doc.layers,
        manifest.canvas_width,
        manifest.canvas_height,
        &opts,
        None,
    )
    .expect("auto_rig fixture");
    (rig_doc, psd_bytes)
}

fn build_clean_manifest_rgba_and_rig() -> (
    LayerSemanticManifestV5,
    HashMap<String, RgbaLayerData>,
    SoulRigDocument,
    Vec<u8>,
) {
    let mut layers = Vec::new();
    let mut rgba_map = HashMap::new();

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
        ("hair_back", SemanticPart::HairBack, BodySide::Center, 10, 50, 24, 156, 200, [38, 48, 82, 255], None),
        ("body", SemanticPart::Body, BodySide::Center, 20, 74, 152, 108, 96, [56, 74, 128, 255], None),
        ("neck", SemanticPart::Neck, BodySide::Center, 30, 114, 134, 28, 28, [242, 212, 194, 255], None),
        ("face", SemanticPart::Face, BodySide::Center, 40, 78, 48, 100, 94, [248, 222, 204, 255], None),
        ("mouth_interior", SemanticPart::MouthInterior, BodySide::Center, 46, 116, 116, 24, 10, [148, 56, 72, 255], Some([128.0, 121.0])),
        ("mouth_lip", SemanticPart::MouthLip, BodySide::Center, 50, 116, 118, 24, 6, [188, 92, 104, 255], Some([128.0, 121.0])),
        ("eye_white_left", SemanticPart::EyeWhiteLeft, BodySide::Left, 52, 140, 82, 24, 18, [245, 245, 250, 255], Some([152.0, 91.0])),
        ("eye_white_right", SemanticPart::EyeWhiteRight, BodySide::Right, 53, 92, 82, 24, 18, [245, 245, 250, 255], Some([104.0, 91.0])),
        ("eye_iris_left", SemanticPart::EyeIrisLeft, BodySide::Left, 56, 146, 85, 12, 12, [48, 72, 150, 255], Some([152.0, 91.0])),
        ("eye_iris_right", SemanticPart::EyeIrisRight, BodySide::Right, 57, 98, 85, 12, 12, [48, 72, 150, 255], Some([104.0, 91.0])),
        ("eye_lash_left", SemanticPart::EyeLashLeft, BodySide::Left, 62, 138, 80, 28, 6, [30, 34, 48, 255], None),
        ("eye_lash_right", SemanticPart::EyeLashRight, BodySide::Right, 63, 90, 80, 28, 6, [30, 34, 48, 255], None),
        ("hair_front", SemanticPart::HairFront, BodySide::Center, 76, 72, 34, 112, 38, [44, 56, 96, 255], None),
    ];

    for (id, sem, side, z, l, t, w, h, col, anchor) in defs {
        let rgba = solid_rgba_rect(w, h, col);
        let bbox = [l, t, l + w as i32, t + h as i32];
        let spec = LayerSpecV5 {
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
        };
        layers.push(spec);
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
        source_sha256: sha256_hex(b"synthetic_source_fixture"),
        source_transform: None,
        backend: BackendProvenance {
            backend_id: "nano_banana_3".to_string(),
            model_version: "nano-banana-3-test".to_string(),
            device: "cloud_api".to_string(),
            mode: "batched".to_string(),
            batch_count: 6,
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

    let (rig_doc, psd_bytes) = build_rig_from_manifest(&manifest, &rgba_map);
    (manifest, rgba_map, rig_doc, psd_bytes)
}

// ============================================================================
// Mock Nano Banana 3 Transports (Compliant + Adversarial)
// ============================================================================

struct MockRepairingTransport {
    eyes_attempts: AtomicU32,
    mouth_attempts: AtomicU32,
    repaired_layers: Mutex<Vec<String>>,
    inject_halo_on_hair_front: bool,
    drop_mouth_on_first_attempt: bool,
    spoof_out_of_ticket_layer: Option<String>,
}

impl MockRepairingTransport {
    fn new(inject_halo_on_hair_front: bool) -> Self {
        Self {
            eyes_attempts: AtomicU32::new(0),
            mouth_attempts: AtomicU32::new(0),
            repaired_layers: Mutex::new(Vec::new()),
            inject_halo_on_hair_front,
            drop_mouth_on_first_attempt: false,
            spoof_out_of_ticket_layer: None,
        }
    }

    fn make_payload(
        id: &str,
        sem: SemanticPart,
        side: BodySide,
        z: i32,
        left: i32,
        top: i32,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
        anchor: Option<[f32; 2]>,
    ) -> NanoBananaLayerPayload {
        let bbox = [left, top, left + w as i32, top + h as i32];
        NanoBananaLayerPayload {
            id: id.to_string(),
            name: id.to_string(),
            semantic: sem,
            side,
            z_order: z,
            left,
            top,
            width: w,
            height: h,
            rgba,
            mask_target: None,
            required_anchor: anchor,
            occlusion_inpainted: true,
            inpaint_region_bbox: Some(bbox),
            confidence: 0.96,
            blend_mode: BlendMode::Normal,
            clipping: false,
            folder_path: Vec::new(),
        }
    }
}

impl NanoBananaTransport for MockRepairingTransport {
    fn execute_batch(
        &self,
        _source_rgba: &RgbaImage,
        _source_sha256: &str,
        plan: &NanoBananaBatchPlan,
    ) -> Result<NanoBananaBatchResponse, DecomposerError> {
        let layers = match plan.group {
            NanoBananaBatchGroup::BaseHead => vec![
                Self::make_payload("neck", SemanticPart::Neck, BodySide::Center, 30, 114, 134, 28, 28, solid_rgba_rect(28, 28, [242, 212, 194, 255]), None),
                Self::make_payload("face", SemanticPart::Face, BodySide::Center, 40, 78, 48, 100, 94, solid_rgba_rect(100, 94, [248, 222, 204, 255]), None),
            ],
            NanoBananaBatchGroup::Eyes => {
                let prev = self.eyes_attempts.fetch_add(1, Ordering::SeqCst);
                if prev == 0 {
                    return Err(DecomposerError::RateLimited {
                        retry_after_ms: 100,
                        message: "simulated transient 429".into(),
                    });
                }
                vec![
                    Self::make_payload("eye_white_left", SemanticPart::EyeWhiteLeft, BodySide::Left, 52, 140, 82, 24, 18, solid_rgba_rect(24, 18, [245, 245, 250, 255]), Some([152.0, 91.0])),
                    Self::make_payload("eye_white_right", SemanticPart::EyeWhiteRight, BodySide::Right, 53, 92, 82, 24, 18, solid_rgba_rect(24, 18, [245, 245, 250, 255]), Some([104.0, 91.0])),
                    Self::make_payload("eye_iris_left", SemanticPart::EyeIrisLeft, BodySide::Left, 56, 146, 85, 12, 12, solid_rgba_rect(12, 12, [48, 72, 150, 255]), Some([152.0, 91.0])),
                    Self::make_payload("eye_iris_right", SemanticPart::EyeIrisRight, BodySide::Right, 57, 98, 85, 12, 12, solid_rgba_rect(12, 12, [48, 72, 150, 255]), Some([104.0, 91.0])),
                    Self::make_payload("eye_lash_left", SemanticPart::EyeLashLeft, BodySide::Left, 62, 138, 80, 28, 6, solid_rgba_rect(28, 6, [30, 34, 48, 255]), None),
                    Self::make_payload("eye_lash_right", SemanticPart::EyeLashRight, BodySide::Right, 63, 90, 80, 28, 6, solid_rgba_rect(28, 6, [30, 34, 48, 255]), None),
                ]
            }
            NanoBananaBatchGroup::Mouth => {
                let prev = self.mouth_attempts.fetch_add(1, Ordering::SeqCst);
                if self.drop_mouth_on_first_attempt && prev == 0 {
                    // Omit `mouth_lip` to trigger `IncompleteBatchOutput` inside the retry loop!
                    vec![Self::make_payload(
                        "mouth_interior",
                        SemanticPart::MouthInterior,
                        BodySide::Center,
                        46,
                        116,
                        116,
                        24,
                        10,
                        solid_rgba_rect(24, 10, [148, 56, 72, 255]),
                        Some([128.0, 121.0]),
                    )]
                } else {
                    vec![
                        Self::make_payload("mouth_interior", SemanticPart::MouthInterior, BodySide::Center, 46, 116, 116, 24, 10, solid_rgba_rect(24, 10, [148, 56, 72, 255]), Some([128.0, 121.0])),
                        Self::make_payload("mouth_lip", SemanticPart::MouthLip, BodySide::Center, 50, 116, 118, 24, 6, solid_rgba_rect(24, 6, [188, 92, 104, 255]), Some([128.0, 121.0])),
                    ]
                }
            }
            NanoBananaBatchGroup::HairFrontSide => {
                let rgba = if self.inject_halo_on_hair_front {
                    dark_rect_with_white_halo(112, 38, [44, 56, 96])
                } else {
                    solid_rgba_rect(112, 38, [44, 56, 96, 255])
                };
                vec![Self::make_payload("hair_front", SemanticPart::HairFront, BodySide::Center, 76, 72, 34, 112, 38, rgba, None)]
            }
            NanoBananaBatchGroup::HairBack => vec![
                Self::make_payload("hair_back", SemanticPart::HairBack, BodySide::Center, 10, 50, 24, 156, 200, solid_rgba_rect(156, 200, [38, 48, 82, 255]), None),
            ],
            NanoBananaBatchGroup::TorsoLimbsAccessories => vec![
                Self::make_payload("body", SemanticPart::Body, BodySide::Center, 20, 74, 152, 108, 96, solid_rgba_rect(108, 96, [56, 74, 128, 255]), None),
            ],
        };

        Ok(NanoBananaBatchResponse {
            group: plan.group,
            layers,
            warnings: Vec::new(),
        })
    }

    fn execute_layer_repair(
        &self,
        _source_rgba: &RgbaImage,
        _source_sha256: &str,
        target: &LayerRepairTarget,
        _round: u32,
    ) -> Result<NanoBananaLayerPayload, DecomposerError> {
        self.repaired_layers
            .lock()
            .unwrap()
            .push(target.layer_id.clone());

        let returned_id = self
            .spoof_out_of_ticket_layer
            .as_deref()
            .unwrap_or(&target.layer_id);

        Ok(Self::make_payload(
            returned_id,
            target.semantic,
            target.side,
            target.current_spec.z_order,
            target.current_rgba.left,
            target.current_rgba.top,
            target.current_rgba.width,
            target.current_rgba.height,
            solid_rgba_rect(
                target.current_rgba.width,
                target.current_rgba.height,
                [44, 56, 96, 255],
            ),
            target.current_spec.required_anchor,
        ))
    }
}

struct ArcTransport(Arc<MockRepairingTransport>);
impl NanoBananaTransport for ArcTransport {
    fn execute_batch(
        &self,
        s: &RgbaImage,
        h: &str,
        p: &NanoBananaBatchPlan,
    ) -> Result<NanoBananaBatchResponse, DecomposerError> {
        self.0.execute_batch(s, h, p)
    }
    fn execute_layer_repair(
        &self,
        s: &RgbaImage,
        h: &str,
        t: &LayerRepairTarget,
        r: u32,
    ) -> Result<NanoBananaLayerPayload, DecomposerError> {
        self.0.execute_layer_repair(s, h, t, r)
    }
}

struct FailingCloudTransport;

impl NanoBananaTransport for FailingCloudTransport {
    fn execute_batch(
        &self,
        _source_rgba: &RgbaImage,
        _source_sha256: &str,
        _plan: &NanoBananaBatchPlan,
    ) -> Result<NanoBananaBatchResponse, DecomposerError> {
        Err(DecomposerError::BackendUnavailable(
            "simulated offline cloud outage".into(),
        ))
    }

    fn execute_layer_repair(
        &self,
        _source_rgba: &RgbaImage,
        _source_sha256: &str,
        _target: &LayerRepairTarget,
        _round: u32,
    ) -> Result<NanoBananaLayerPayload, DecomposerError> {
        Err(DecomposerError::BackendUnavailable(
            "simulated offline cloud outage".into(),
        ))
    }
}

// ============================================================================
// Core & Adversarial Red-Team Tests
// ============================================================================

#[test]
fn sha256_streaming_and_oneshot_match_nist_fips_180_4_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // Streaming chunked update across block boundaries must match one-shot digest identically.
    let payload: Vec<u8> = (0..1027).map(|i| (i % 251) as u8).collect();
    let mut h = Sha256Hasher::new();
    h.update(&payload[..13]);
    h.update(&payload[13..197]);
    h.update(&payload[197..]);
    assert_eq!(h.finalize_hex(), sha256_hex(&payload));
}

#[test]
fn nano_banana_3_batch_retry_incomplete_recovery_and_targeted_single_layer_repair() {
    let (png, landmarks) = build_synthetic_character_source(256, 256);

    let mut raw = MockRepairingTransport::new(true);
    raw.drop_mouth_on_first_attempt = true; // P1 #7: incomplete batch must trigger retry inside loop!
    let transport = Arc::new(raw);

    let primary = NanoBanana3Backend::new(
        ArcTransport(transport.clone()),
        NanoBanana3Config {
            enable_fringe_cleanup: false,
            max_batch_retries: 2,
            ..Default::default()
        },
    );
    let fallback = SeeThroughLocalBackend::new(SeeThroughLocalConfig::default());
    let orch = DecomposerOrchestrator::new(Some(Box::new(primary)), Box::new(fallback));

    let mut input = DecomposeInputV5::new("wave10-cloud-repair", png);
    input.manual_landmarks = Some(landmarks);
    input.backend_policy = BackendPolicy::CloudFirstWithFallback;
    input.max_repair_rounds = 2;

    let res = orch.run(&input, None).expect("orchestrated cloud pipeline");

    assert!(!res.used_fallback);
    assert_eq!(transport.eyes_attempts.load(Ordering::SeqCst), 2, "Eyes batch should retry after 429");
    assert_eq!(transport.mouth_attempts.load(Ordering::SeqCst), 2, "Mouth batch should retry after IncompleteBatchOutput");
    assert_eq!(res.repair_rounds_executed, 1);
    assert!(res.qa_report.publishable, "tickets={:?}", res.qa_report.repair_tickets);
    assert_eq!(res.status, DecomposeJobStatus::Completed { publishable: true });

    let repaired_ids = transport.repaired_layers.lock().unwrap().clone();
    assert_eq!(repaired_ids, vec!["hair_front".to_string()]);
    assert_eq!(res.manifest.repair_history.len(), 1);
    assert_eq!(res.manifest.repair_history[0].layer_id, "hair_front");
    assert_ne!(
        res.manifest.repair_history[0].previous_sha256,
        res.manifest.repair_history[0].new_sha256
    );
    for layer in &res.manifest.layers {
        if layer.id == "hair_front" {
            assert_eq!(layer.revision, 2);
        } else {
            assert_eq!(layer.revision, 1, "untouched layer '{}' must stay at revision 1", layer.id);
        }
    }
}

#[test]
fn p1_6_malicious_repair_returning_out_of_ticket_layer_is_rejected_and_preserves_passing_layers() {
    let (png, landmarks) = build_synthetic_character_source(256, 256);

    // Malicious backend attempts to overwrite passing `face` layer when only `hair_front` was ticketed!
    let mut raw = MockRepairingTransport::new(true);
    raw.spoof_out_of_ticket_layer = Some("face".to_string());
    let transport = Arc::new(raw);

    let primary = NanoBanana3Backend::new(
        ArcTransport(transport),
        NanoBanana3Config {
            enable_fringe_cleanup: false,
            ..Default::default()
        },
    );
    let fallback = SeeThroughLocalBackend::new(SeeThroughLocalConfig::default());
    let orch = DecomposerOrchestrator::new(Some(Box::new(primary)), Box::new(fallback));

    let mut input = DecomposeInputV5::new("wave10-malicious-repair", png);
    input.manual_landmarks = Some(landmarks);
    input.max_repair_rounds = 99; // Must be clamped to MAX_AUTO_REPAIR_ROUNDS (2)!

    let res = orch.run(&input, None).expect("must preserve last valid snapshot and escalate");
    assert!(!res.qa_report.publishable);
    assert!(matches!(res.status, DecomposeJobStatus::ManualReviewRequired { .. }));
    assert!(res.repair_rounds_executed <= MAX_AUTO_REPAIR_ROUNDS);

    // Passing `face` layer MUST retain original pixel SHA-256 and revision 1!
    let face_spec = res.manifest.layer_by_id("face").expect("face layer present");
    let expected_face_sha = sha256_hex(&solid_rgba_rect(100, 94, [248, 222, 204, 255]));
    assert_eq!(face_spec.revision, 1, "face revision must NOT change");
    assert_eq!(face_spec.pixel_sha256, expected_face_sha, "face pixels must NOT be overwritten");
    assert!(
        res.manifest
            .warnings
            .iter()
            .any(|w| w.contains("non-ticketed layer 'face'")),
        "diagnostic warning must record rejected overwrite: {:?}",
        res.manifest.warnings
    );
}

#[test]
fn p1_7_unverifiable_ncc_never_returns_one_and_self_reported_inpaint_without_region_cannot_bypass() {
    let src = RgbaImage::from_pixel(64, 64, Rgba([0, 0, 0, 0])); // empty transparent source
    let patch = solid_rgba_rect(16, 16, [200, 100, 50, 255]);
    // Zero overlapping opaque pixels -> MUST return 0.0 (unverifiable), NEVER 1.0!
    let ncc = compute_layer_source_alignment_ncc(&src, &patch, 0, 0, 16, 16);
    assert_eq!(ncc, 0.0, "insufficient overlap must never report fake 1.0 NCC");

    // Self-reported `occlusion_inpainted = true` WITHOUT an explicit `inpaint_region_bbox`
    // and mismatched dark/bright pattern must be rejected by NanoBanana3Backend.
    struct SpoofedInpaintTransport;
    impl NanoBananaTransport for SpoofedInpaintTransport {
        fn execute_batch(
            &self,
            _s: &RgbaImage,
            _h: &str,
            plan: &NanoBananaBatchPlan,
        ) -> Result<NanoBananaBatchResponse, DecomposerError> {
            let mut bad_layers = Vec::new();
            for id in &plan.expected_layer_ids {
                bad_layers.push(NanoBananaLayerPayload {
                    id: id.clone(),
                    name: id.clone(),
                    semantic: SemanticPart::Face,
                    side: BodySide::Center,
                    z_order: 40,
                    left: 0,
                    top: 0,
                    width: 16,
                    height: 16,
                    rgba: solid_rgba_rect(16, 16, [255, 0, 255, 255]), // sits in transparent corner -> 0 overlap!
                    mask_target: None,
                    required_anchor: None,
                    occlusion_inpainted: true,
                    inpaint_region_bbox: None, // NO explicit valid region!
                    confidence: 0.99,
                    blend_mode: BlendMode::Normal,
                    clipping: false,
                    folder_path: Vec::new(),
                });
            }
            Ok(NanoBananaBatchResponse {
                group: plan.group,
                layers: bad_layers,
                warnings: Vec::new(),
            })
        }
        fn execute_layer_repair(
            &self,
            _s: &RgbaImage,
            _h: &str,
            _t: &LayerRepairTarget,
            _r: u32,
        ) -> Result<NanoBananaLayerPayload, DecomposerError> {
            unreachable!()
        }
    }

    let (png, landmarks) = build_synthetic_character_source(256, 256);
    let primary = NanoBanana3Backend::new(
        SpoofedInpaintTransport,
        NanoBanana3Config {
            max_batch_retries: 1,
            ..Default::default()
        },
    );
    let fallback = SeeThroughLocalBackend::default();
    let orch = DecomposerOrchestrator::new(Some(Box::new(primary)), Box::new(fallback));
    let mut input = DecomposeInputV5::new("p1-7-cloud-only", png);
    input.manual_landmarks = Some(landmarks);
    input.backend_policy = BackendPolicy::CloudOnly;

    let err = orch
        .run(&input, None)
        .expect_err("self-reported inpaint without valid region and 0 overlap must be rejected");
    assert!(
        matches!(err, DecomposerError::LowAlignmentConfidence { .. }),
        "expected LowAlignmentConfidence, got {err:?}"
    );
}

#[test]
fn seethrough_local_fallback_psd_import_and_p2_2_attribute_preservation() {
    let (png, landmarks) = build_synthetic_character_source(256, 256);
    let primary = NanoBanana3Backend::new(FailingCloudTransport, NanoBanana3Config::default());
    let fallback = SeeThroughLocalBackend::new(SeeThroughLocalConfig::default());
    let orch = DecomposerOrchestrator::new(Some(Box::new(primary)), Box::new(fallback));

    let mut input = DecomposeInputV5::new("wave10-offline-fallback", png);
    input.manual_landmarks = Some(landmarks.clone());
    input.backend_policy = BackendPolicy::CloudFirstWithFallback;
    input.max_repair_rounds = 1;

    let res = orch.run(&input, None).expect("offline fallback must succeed");
    assert!(res.used_fallback);
    assert_eq!(res.manifest.backend.backend_id, "seethrough_local");
    assert_eq!(res.manifest.schema, MANIFEST_V5_SCHEMA);
    assert!(res.manifest.source_transform.is_some());

    // Direct See-Through PSD import contract
    let (_demo_psd, demo_psd_bytes) = generate_demo_character_psd().expect("demo psd");
    let local = SeeThroughLocalBackend::default();
    let (manifest, rgba_map, psd_doc) = local
        .import_seethrough_psd(&demo_psd_bytes, None)
        .expect("import See-Through PSD");
    assert_eq!(manifest.schema, MANIFEST_V5_SCHEMA);
    assert_eq!(manifest.layers.len(), psd_doc.layers.len());
    assert_eq!(rgba_map.len(), manifest.layers.len());
    manifest.validate().expect("imported manifest must validate");

    // P2 #2: local repair preserves blend_mode / clipping / folder_path & rejects unsupported codes.
    let target_rgba = dark_rect_with_white_halo(32, 32, [40, 50, 80]);
    let spec = LayerSpecV5 {
        id: "hair_shadow".into(),
        name: "HairShadow".into(),
        semantic: SemanticPart::HairShadow,
        side: BodySide::Center,
        z_order: 68,
        bbox: [0, 0, 32, 32],
        pixel_sha256: sha256_hex(&target_rgba),
        alpha_coverage: 1.0,
        mask_target: None,
        required_anchor: None,
        occlusion_inpainted: false,
        inpaint_region_bbox: None,
        confidence: 0.9,
        batch_group: "local".into(),
        alignment_ncc: 1.0,
        alignment_offset: [0.0, 0.0],
        fringe_cleaned_ratio: 0.0,
        revision: 1,
        occlusion_behind: Vec::new(),
    };
    let ok_req = LayerRepairRequest {
        source_rgba: RgbaImage::new(256, 256),
        source_sha256: sha256_hex(b"src"),
        landmarks: landmarks.clone(),
        targets: vec![LayerRepairTarget {
            layer_id: "hair_shadow".into(),
            semantic: SemanticPart::HairShadow,
            side: BodySide::Center,
            failure_codes: vec![QaFailureCode::WhiteHaloFringe],
            repair_prompt: "clean halo".into(),
            current_spec: spec.clone(),
            current_rgba: RgbaLayerData {
                left: 0,
                top: 0,
                width: 32,
                height: 32,
                rgba: target_rgba.clone(),
            },
            blend_mode: BlendMode::Multiply,
            opacity: 180,
            visible: true,
            clipping: true,
            folder_path: vec!["Hair".into(), "Shadows".into()],
        }],
        round: 1,
    };
    let repaired: Vec<DecomposedLayerOutput> = local.repair_layers(&ok_req).expect("local halo repair");
    assert_eq!(repaired[0].blend_mode, BlendMode::Multiply);
    assert_eq!(repaired[0].opacity, 180);
    assert!(repaired[0].clipping);
    assert_eq!(repaired[0].folder_path, vec!["Hair", "Shadows"]);

    // Unsupported local repair code must return Err rather than silently bumping revision.
    let mut bad_req = ok_req;
    bad_req.targets[0].failure_codes = vec![QaFailureCode::HeadTurnTear];
    assert!(local.repair_layers(&bad_req).is_err());
}

#[test]
fn p1_8_qa_gate_verifies_real_alpha_mask_anchors_and_bilateral_merged_eyes() {
    let (mut manifest, mut rgba_map, rig_doc, _psd) = build_clean_manifest_rgba_and_rig();
    let budget = QaGateBudget::default();

    // Clean baseline with REAL rig_doc passes all 5 gates!
    let clean = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &budget);
    assert!(clean.publishable, "clean fixture with real rig must pass: {:?}", clean.repair_tickets);

    // 1. Punch a transparent hole right under the left eye iris anchor -> real alpha mask MUST fail!
    let iris_l = rgba_map.get_mut("eye_iris_left").unwrap();
    for px in iris_l.rgba.chunks_exact_mut(4) {
        px[3] = 0; // transparent where anchor sits
    }
    // Keep 1 opaque pixel in top-left corner so non-empty check passes, proving anchor alpha check catches it!
    iris_l.rgba[3] = 255;
    let rep_alpha = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &budget);
    assert!(!rep_alpha.publishable);
    assert!(
        rep_alpha
            .repair_tickets
            .iter()
            .any(|t| t.layer_id == "eye_iris_left"
                && t.failure_codes.contains(&QaFailureCode::AnchorOutOfBounds)),
        "anchor landing on transparent pixels must fail real alpha check: {:?}",
        rep_alpha.repair_tickets
    );

    // 2. Merged EyeWhite layer with pixels ONLY on one side of face midline must fail bilateral check!
    let (mut manifest2, mut rgba_map2, rig_doc2, _) = build_clean_manifest_rgba_and_rig();
    manifest2
        .layers
        .retain(|l| l.id != "eye_white_left" && l.id != "eye_white_right");
    let one_sided_rgba = solid_rgba_rect(24, 18, [245, 245, 250, 255]);
    manifest2.layers.push(LayerSpecV5 {
        id: "eye_white".into(),
        name: "eye_white".into(),
        semantic: SemanticPart::EyeWhite,
        side: BodySide::Center,
        z_order: 52,
        bbox: [92, 82, 116, 100], // only right eye side (< midline 128)!
        pixel_sha256: sha256_hex(&one_sided_rgba),
        alpha_coverage: 1.0,
        mask_target: None,
        required_anchor: Some([104.0, 91.0]),
        occlusion_inpainted: true,
        inpaint_region_bbox: Some([92, 82, 116, 100]),
        confidence: 0.9,
        batch_group: "eyes".into(),
        alignment_ncc: 1.0,
        alignment_offset: [0.0, 0.0],
        fringe_cleaned_ratio: 0.0,
        revision: 1,
        occlusion_behind: Vec::new(),
    });
    rgba_map2.insert(
        "eye_white".into(),
        RgbaLayerData {
            left: 92,
            top: 82,
            width: 24,
            height: 18,
            rgba: one_sided_rgba,
        },
    );
    let rep_merged = run_qa_gates(&manifest2, &rgba_map2, Some(&rig_doc2), &budget);
    assert!(!rep_merged.publishable);
    assert!(
        rep_merged
            .repair_tickets
            .iter()
            .any(|t| t.layer_id == "eye_white" && t.failure_codes.contains(&QaFailureCode::EmptyLayerAlpha)),
        "one-sided merged eye layer must be caught: {:?}",
        rep_merged.repair_tickets
    );

    // 3. Invalid mouth_width <= 1.0 must fail.
    manifest.face_anchors.as_mut().unwrap().mouth_width = 0.5;
    let rep_mouth = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &budget);
    assert!(!rep_mouth.publishable);
}

#[test]
fn p1_9_z_order_rejects_dangling_refs_and_tarjan_scc_tickets_only_cycle_members() {
    let (mut manifest, rgba_map, rig_doc, _) = build_clean_manifest_rgba_and_rig();
    let budget = QaGateBudget::default();

    // Graph: hair_front -> face -> body -> face
    // `hair_front` points INTO the cycle but is NOT part of the SCC cycle!
    manifest
        .layer_by_id_mut("hair_front")
        .unwrap()
        .occlusion_behind
        .push("face".into());
    manifest
        .layer_by_id_mut("face")
        .unwrap()
        .occlusion_behind
        .push("body".into());
    manifest
        .layer_by_id_mut("body")
        .unwrap()
        .occlusion_behind
        .push("face".into());
    // Also add a dangling occlusion_behind and dangling mask_target on `neck`.
    manifest
        .layer_by_id_mut("neck")
        .unwrap()
        .occlusion_behind
        .push("nonexistent_layer".into());
    manifest.layer_by_id_mut("neck").unwrap().mask_target = Some("ghost_mask".into());

    let rep = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &budget);
    assert!(!rep.publishable);

    let cycle_ticketed: Vec<&str> = rep
        .repair_tickets
        .iter()
        .filter(|t| t.failure_codes.contains(&QaFailureCode::ZOrderCycle))
        .map(|t| t.layer_id.as_str())
        .collect();
    assert!(cycle_ticketed.contains(&"face"));
    assert!(cycle_ticketed.contains(&"body"));
    assert!(
        !cycle_ticketed.contains(&"hair_front"),
        "ancestor 'hair_front' outside SCC must NOT receive ZOrderCycle ticket: {cycle_ticketed:?}"
    );
    assert!(
        rep.repair_tickets
            .iter()
            .any(|t| t.layer_id == "neck" && t.failure_codes.contains(&QaFailureCode::DanglingReference)),
        "dangling occlusion/mask references must trigger DanglingReference"
    );
}

#[test]
fn p1_10_alpha_gate_catches_corrupt_buffer_nonwhite_p95_bleed_and_multipixel_cavity() {
    let (manifest, mut rgba_map, rig_doc, _) = build_clean_manifest_rgba_and_rig();
    let budget = QaGateBudget::default();

    // 1. Short/corrupt RGBA buffer on an optional extra layer MUST block!
    let mut bad_buf_map = rgba_map.clone();
    bad_buf_map.insert(
        "optional_ribbon".into(),
        RgbaLayerData {
            left: 0,
            top: 0,
            width: 32,
            height: 32,
            rgba: vec![255; 100], // corrupt short buffer!
        },
    );
    let rep_corrupt = run_qa_gates(&manifest, &bad_buf_map, Some(&rig_doc), &budget);
    assert!(!rep_corrupt.publishable);
    assert!(rep_corrupt
        .repair_tickets
        .iter()
        .any(|t| t.layer_id == "optional_ribbon"
            && t.failure_codes.contains(&QaFailureCode::CorruptPixelBuffer)));

    // 2. Non-white dark-purple color bleed on bright face edge (luma < 232, so white-halo stays 0,
    //    but P95 RGB delta > 12 must STILL independently block!).
    let face_img = rgba_map.get_mut("face").unwrap();
    for x in 0..face_img.width {
        let idx = (x * 4) as usize;
        face_img.rgba[idx] = 20;
        face_img.rgba[idx + 1] = 10;
        face_img.rgba[idx + 2] = 60;
        face_img.rgba[idx + 3] = 128; // semi-transparent dark color bleed
    }
    // 3. Punch a 2x2 multi-pixel interior cavity inside `eye_white_left` (not a 1px pinhole!).
    let ew = rgba_map.get_mut("eye_white_left").unwrap();
    for dy in 0..2 {
        for dx in 0..2 {
            let p = (((ew.height / 2 + dy) * ew.width + (ew.width / 2 + dx)) * 4) as usize;
            ew.rgba[p + 3] = 0;
        }
    }

    let rep = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &budget);
    assert!(!rep.publishable);
    assert!(
        rep.repair_tickets
            .iter()
            .any(|t| t.layer_id == "face" && t.failure_codes.contains(&QaFailureCode::WhiteHaloFringe)),
        "independent P95 dark color bleed must block 'face'"
    );
    assert!(
        rep.repair_tickets
            .iter()
            .any(|t| t.layer_id == "eye_white_left" && t.failure_codes.contains(&QaFailureCode::AlphaSeamGap)),
        "2x2 multi-pixel interior cavity must trigger AlphaSeamGap"
    );
}

#[test]
fn p1_11_missing_rig_blocks_publish_and_detects_collinear_overlap_and_collapsed_head_turn() {
    let (manifest, rgba_map, mut rig_doc, _) = build_clean_manifest_rgba_and_rig();
    let budget = QaGateBudget::default();

    // 1. Passing `rig_doc = None` MUST fail Gate 4 and set `publishable = false`!
    let rep_no_rig = run_qa_gates(&manifest, &rgba_map, None, &budget);
    assert!(!rep_no_rig.publishable, "missing rig_doc must block publishing");
    let mesh_gate = rep_no_rig
        .gates
        .iter()
        .find(|g| g.category == QaGateCategory::MeshUvAndHeadTurn)
        .unwrap();
    assert!(!mesh_gate.passed);

    // 2. Empty head-turn angles MUST fail Gate 4!
    let mut empty_angles = budget.clone();
    empty_angles.head_turn_sample_angles.clear();
    let rep_no_angles = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &empty_angles);
    assert!(!rep_no_angles.publishable);

    // 3. Inject UV OOB, collinear overlapping edge, and head-turn collapse to zero area!
    let m0 = &mut rig_doc.meshes[0];
    m0.uvs[0] = [1.3, 0.0];
    let bv = m0.positions.len() as u32;
    // Two non-adjacent overlapping collinear edges: (10,10)-(30,10) and (20,10)-(40,10)
    m0.positions.extend_from_slice(&[
        [10.0, 10.0],
        [30.0, 10.0],
        [20.0, 25.0],
        [20.0, 10.0],
        [40.0, 10.0],
        [30.0, 0.0],
    ]);
    m0.uvs.extend_from_slice(&[[0.2, 0.2]; 6]);
    m0.indices
        .extend_from_slice(&[bv, bv + 1, bv + 2, bv + 3, bv + 4, bv + 5]);

    // Collapse a mesh directly at Yaw = ±30° to exact zero area so we prove collapsed_triangles > 0!
    rig_doc.proxy_head_shell = None;
    let face_mesh = rig_doc
        .meshes
        .iter_mut()
        .find(|m| m.semantic == SemanticPart::Face)
        .expect("face mesh");
    face_mesh.parent_deformer_id = None;
    face_mesh.blend_bindings.clear();
    let vcnt = face_mesh.positions.len();
    let mut collapse_grid = studio_rig::ir::KeyGrid::new(
        vec![PARAM_ANGLE_X.to_string()],
        vec![vec![-30.0, 0.0, 30.0]],
    );
    collapse_grid.insert(vec![0], vec![[128.0, 128.0]; vcnt]);
    collapse_grid.insert(vec![1], face_mesh.positions.clone());
    collapse_grid.insert(vec![2], vec![[128.0, 128.0]; vcnt]);
    face_mesh.key_grid = collapse_grid;

    let rep = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &budget);
    assert!(!rep.publishable);
    let codes: Vec<QaFailureCode> = rep
        .repair_tickets
        .iter()
        .flat_map(|t| t.failure_codes.iter().copied())
        .collect();
    assert!(codes.contains(&QaFailureCode::UvOutOfBounds));
    assert!(codes.contains(&QaFailureCode::MeshSelfIntersection), "collinear overlap must be detected");
    assert!(codes.contains(&QaFailureCode::HeadTurnTear), "triangle collapse to zero area must trigger HeadTurnTear");
    assert!(rep.head_turn_checks.iter().any(|c| c.collapsed_triangles > 0));
}

#[test]
fn p1_12_vram_gate_catches_spoofed_png_dims_and_attributes_fbo_overflow_to_whole_model() {
    let (manifest, rgba_map, mut rig_doc, _) = build_clean_manifest_rgba_and_rig();

    // 1. Spoof declared IR texture dimensions (claim 4x4 while real PNG header is larger).
    rig_doc.textures[0].width = 4;
    rig_doc.textures[0].height = 4;
    let rep_spoof = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &QaGateBudget::default());
    assert!(!rep_spoof.publishable);
    assert!(rep_spoof
        .repair_tickets
        .iter()
        .any(|t| t.failure_codes.contains(&QaFailureCode::TextureDimensionMismatch)));

    // 2. Restore clean rig and force FBO-dominated overflow (high fbo_count + tight budget) ->
    //    must emit whole-model ticket `__model_vram_budget__`, NOT blame random layers!
    let (manifest2, rgba_map2, rig_doc2, _) = build_clean_manifest_rgba_and_rig();
    let mut fbo_budget = QaGateBudget::default();
    fbo_budget.fbo_count = 8;
    fbo_budget.dual_viewport_multiplier = 2;
    fbo_budget.max_vram_bytes = 2 * 1024 * 1024; // FBOs alone ~ 256*256*5*8*2 = 5 MiB > 2 MiB
    let rep_fbo = run_qa_gates(&manifest2, &rgba_map2, Some(&rig_doc2), &fbo_budget);
    assert!(!rep_fbo.publishable);
    assert!(
        rep_fbo
            .repair_tickets
            .iter()
            .any(|t| t.layer_id == MODEL_VRAM_TICKET_ID
                && t.failure_codes.contains(&QaFailureCode::VramBudgetExceeded)),
        "FBO-dominated VRAM overflow must attribute to whole-model ticket: {:?}",
        rep_fbo.repair_tickets
    );
}

#[test]
fn p1_13_p1_14_p2_5_v5_trust_boundary_strict_loader_and_legacy_v1_compat() {
    let (manifest, rgba_map, rig_doc, psd_bytes) = build_clean_manifest_rgba_and_rig();
    let passing_qa = run_qa_gates(&manifest, &rgba_map, Some(&rig_doc), &QaGateBudget::default());
    assert!(passing_qa.publishable, "tickets={:?}", passing_qa.repair_tickets);
    assert_eq!(passing_qa.asset_digest_sha256.len(), 64);

    // P2 #5: InteropMetadataV5 default MUST NOT falsely claim Inochi2D compatibility!
    assert!(!InteropMetadataV5::default().inochi2d_compatible);

    // P1 #13: Bait-and-switch attack — reuse `passing_qa` with a modified layer pixel!
    let mut tampered_rgba = rgba_map.clone();
    let mut tampered_manifest = manifest.clone();
    tampered_rgba.get_mut("face").unwrap().rgba[0] ^= 0x11;
    tampered_manifest.layer_by_id_mut("face").unwrap().pixel_sha256 =
        sha256_hex(&tampered_rgba["face"].rgba);
    let bait_err = write_soulrig_v5_bytes(
        &rig_doc,
        &tampered_manifest,
        &passing_qa, // forged/stale QA report from original asset!
        &tampered_rgba,
        &PackV5Options::default(),
    )
    .expect_err("must reject stale/forged QA report whose asset_digest_sha256 mismatches");
    assert!(format!("{bait_err}").contains("asset_digest_sha256 mismatch"));

    // Explicit draft packing with stale report stamps draft_unverified=true & qa_report.publishable=false.
    let draft_bytes = write_soulrig_v5_bytes(
        &rig_doc,
        &tampered_manifest,
        &passing_qa,
        &tampered_rgba,
        &PackV5Options {
            allow_draft_unverified: true,
            ..Default::default()
        },
    )
    .expect("draft export permitted");

    // Editor loader opens draft with honest flags, while strict production loader REJECTS it!
    let editor_draft = load_any_soulrig(&draft_bytes).expect("editor can open draft");
    assert!(editor_draft.draft_unverified);
    assert!(!editor_draft.v5_header.as_ref().unwrap().qa_report.publishable);
    assert!(
        load_publishable_soulrig(&draft_bytes).is_err(),
        "strict publishable loader MUST reject draft_unverified container"
    );

    // Genuine verified v5 container passes BOTH `load_publishable_soulrig` and `load_any_soulrig`!
    let pack_opts = PackV5Options {
        allow_draft_unverified: false,
        compress_layers: true,
        include_psd_bytes: Some(psd_bytes.clone()),
        interop_meta: InteropMetadataV5 {
            psd_embedded: true,
            psd_layer_count: manifest.layers.len(),
            inochi2d_compatible: true,
            inochi2d_schema_target: Some("inochi2d.inx.v1".into()),
            unsupported_features: vec!["glue_bindings".into()],
            ..Default::default()
        },
    };
    let v5_bytes = write_soulrig_v5_bytes(&rig_doc, &manifest, &passing_qa, &rgba_map, &pack_opts)
        .expect("pack verified v5");
    assert_eq!(&v5_bytes[0..8], SOULRIG5_MAGIC);

    let prod_loaded = load_publishable_soulrig(&v5_bytes).expect("strict loader accepts verified v5");
    assert!(!prod_loaded.legacy_v1);
    assert!(!prod_loaded.draft_unverified);
    assert_eq!(prod_loaded.format_version, "5.0");
    assert_eq!(prod_loaded.psd_bytes.as_deref(), Some(psd_bytes.as_slice()));

    // P2 #5: Unsupported minor version (5.1) MUST be rejected!
    let mut bad_minor = v5_bytes.clone();
    bad_minor[10] = 1; // minor = 1
    assert!(read_soulrig_v5_bytes(&bad_minor).is_err());

    // SHA-256 bit-flip tamper rejection
    let mut flipped = v5_bytes.clone();
    let idx = flipped.len() - 11;
    flipped[idx] ^= 0x5A;
    assert!(format!("{}", load_any_soulrig(&flipped).unwrap_err()).contains("SHA-256"));

    // Legacy SOULRIG1 v1: `load_any_soulrig` reads cleanly (`legacy_v1: true`),
    // while strict `load_publishable_soulrig` rejects it for lacking v5 QA evidence!
    let v1_bytes = write_soulrig_bytes(&rig_doc).expect("write legacy SOULRIG1");
    let loaded_v1 = load_any_soulrig(&v1_bytes).expect("editor loads legacy v1");
    assert!(loaded_v1.legacy_v1);
    assert_eq!(loaded_v1.format_version, "1.0");
    assert!(load_publishable_soulrig(&v1_bytes).is_err());
}
