//! Wave 10-A: Industrial Automated Visual & Geometric QA Gate Engine (`qa_gate.rs`).
//!
//! Hardened per Wave 10 R1 Red-Team Audit (P1 #8-#13 & P2 #3):
//! 1. **Required Part & Anchor Completeness**: strict bilateral eye sclera/iris checks (even on merged
//!    layers via face midline split), real RGBA alpha-mask anchor containment, valid mouth width,
//!    and manifest-to-rig cross-validation;
//! 2. **Z-Order Topology Check**: semantic draw-order inversions, dangling `occlusion_behind`/`mask_target`
//!    rejection, exact Tarjan SCC cycle membership (ancestors outside cycles never falsely ticketed),
//!    and `rig_doc` draw-order/mask verification;
//! 3. **Alpha Seam Gap & White-Halo Fringe Spill Metric**: exact `w*h*4` buffer validation on ALL layers,
//!    independent P95 edge RGB color delta blocking (catching non-white color bleed too), and BFS multi-pixel
//!    enclosed seam cavity detection;
//! 4. **Mesh & UV Integrity + 2.5D Head-Turn Tear Bounds**: `rig_doc` and non-empty head-turn angles are
//!    MANDATORY for publishing, IR validation runs first, unbounded spatial-grid edge self-intersection
//!    (including collinear overlap/containment), and triangle collapse-to-zero-area + winding flips fail hard;
//! 5. **Texture & VRAM Budget Gate**: checked arithmetic, real PNG header dimension verification on Rig
//!    textures, and accurate resource-attributed tickets (layer vs rig_texture vs whole-model budget).
//!
//! Also computes a deterministic `asset_digest_sha256` binding the QA report to the exact manifest,
//! RGBA layer pixels, and Rig IR/textures so `.soulrig` v5 packaging enforces an executable trust boundary.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Cursor;

use chrono::Utc;
use image::ImageReader;
use serde::{Deserialize, Serialize};

use crate::decompose::MAX_DECOMPOSE_INPUT_DIM;
use crate::decomposer_v5::{LayerSemanticManifestV5, LayerSpecV5, Sha256Hasher};
use crate::eval::RigRuntime;
use crate::ir::{
    ArtMesh, BodySide, PARAM_ANGLE_X, PARAM_ANGLE_Y, PARAM_ANGLE_Z, Point2, SemanticPart,
    SoulRigDocument,
};
use crate::psd::PsdLayer;

pub const QA_REPORT_V5_SCHEMA: &str = "soulrig.qa_report.v5";
/// Default texture + FBO + alpha-mask VRAM budget (64 MiB).
pub const DEFAULT_QA_VRAM_BUDGET_BYTES: u64 = 64 * 1024 * 1024;
/// Synthetic ticket target ID for whole-model VRAM / FBO budget exhaustion.
pub const MODEL_VRAM_TICKET_ID: &str = "__model_vram_budget__";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RgbaLayerData {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl From<&PsdLayer> for RgbaLayerData {
    fn from(layer: &PsdLayer) -> Self {
        Self {
            left: layer.left,
            top: layer.top,
            width: layer.width,
            height: layer.height,
            rgba: layer.rgba.clone(),
        }
    }
}

impl RgbaLayerData {
    /// Strict checked validation that width/height are within bounds and `rgba.len() == width * height * 4`.
    pub fn validated_dims(&self) -> Option<(usize, usize, usize)> {
        if self.width == 0
            || self.height == 0
            || self.width > MAX_DECOMPOSE_INPUT_DIM
            || self.height > MAX_DECOMPOSE_INPUT_DIM
        {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let px = w.checked_mul(h)?;
        let bytes = px.checked_mul(4)?;
        if self.rgba.len() != bytes {
            return None;
        }
        Some((w, h, px))
    }

    pub fn non_empty_pixel_count(&self) -> usize {
        let Some((_, _, px)) = self.validated_dims() else {
            return 0;
        };
        self.rgba
            .chunks_exact(4)
            .take(px)
            .filter(|p| p[3] > 0)
            .count()
    }

    /// Check whether a canvas-space point `(cx, cy)` falls on an opaque/visible pixel (alpha >= 32)
    /// within a small anti-aliasing radius `radius_px` inside this layer's real alpha mask.
    pub fn alpha_hits_canvas_point(&self, cx: f32, cy: f32, radius_px: i32) -> bool {
        let Some((w, h, _)) = self.validated_dims() else {
            return false;
        };
        if !cx.is_finite() || !cy.is_finite() {
            return false;
        }
        let lx = (cx.floor() as i64) - (self.left as i64);
        let ly = (cy.floor() as i64) - (self.top as i64);
        let r = radius_px.max(0) as i64;
        if lx < -r || ly < -r || lx >= (w as i64) + r || ly >= (h as i64) + r {
            return false;
        }
        for dy in -r..=r {
            let py = ly + dy;
            if py < 0 || py >= h as i64 {
                continue;
            }
            for dx in -r..=r {
                let px = lx + dx;
                if px < 0 || px >= w as i64 {
                    continue;
                }
                let idx = ((py as usize) * w + (px as usize)) * 4;
                if self.rgba[idx + 3] >= 32 {
                    return true;
                }
            }
        }
        false
    }

    /// Check whether non-empty pixels exist on BOTH the left (`x < midline`) and right (`x > midline`)
    /// sides of a merged bilateral layer (canvas coordinates).
    pub fn has_bilateral_alpha_around(&self, midline_x: f32) -> (bool, bool) {
        let Some((w, h, _)) = self.validated_dims() else {
            return (false, false);
        };
        let mut has_right_side_of_char = false; // image left: x < midline
        let mut has_left_side_of_char = false; // image right: x > midline
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                if self.rgba[(row + x) * 4 + 3] >= 32 {
                    let gx = self.left as f32 + x as f32 + 0.5;
                    if gx < midline_x - 2.0 {
                        has_right_side_of_char = true;
                    } else if gx > midline_x + 2.0 {
                        has_left_side_of_char = true;
                    }
                    if has_left_side_of_char && has_right_side_of_char {
                        return (true, true);
                    }
                }
            }
        }
        (has_left_side_of_char, has_right_side_of_char)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QaGateBudget {
    /// Maximum estimated VRAM in bytes (default 64 MiB).
    pub max_vram_bytes: u64,
    /// Include 1/3 mipmap chain overhead in texture VRAM calculation (default true).
    pub include_mipmaps: bool,
    /// Multiplier for multi-viewport deployments (1 for single viewport, 2 for dual viewport).
    pub dual_viewport_multiplier: u32,
    /// Number of offscreen color + R8 alpha-mask FBO pairs (default 2).
    pub fbo_count: u32,
    /// Maximum allowed white-halo fringe pixel ratio on a layer (default 0.002 = 0.2%).
    pub max_halo_fringe_ratio: f32,
    /// Maximum allowed P95 edge RGB color delta (0..255 scale, default 12.0).
    pub max_halo_color_delta_p95: f32,
    /// Maximum allowed seam cavity gap ratio for non-eye/mouth layers (default 0.001 = 0.1%).
    pub max_seam_gap_ratio: f32,
    /// Maximum allowed anchor drift ratio relative to canvas dimensions (default 0.03 = 3%).
    pub max_anchor_drift_ratio: f32,
    /// UV bounds tolerance around `[0.0, 1.0]` (default 1e-4).
    pub uv_tolerance: f32,
    /// Minimum acceptable 2x triangle signed area (in px^2) before flagging degenerate geometry.
    pub min_triangle_double_area: f32,
    /// Sample `[yaw_deg, pitch_deg, roll_deg]` poses for 2.5D head-turn tear verification.
    pub head_turn_sample_angles: Vec<[f32; 3]>,
    /// Maximum ratio of triangles allowed to flip/collapse during head-turn poses (default 0.02 = 2%).
    pub max_head_turn_flipped_ratio: f32,
    /// Explicitly exempted missing semantic parts (recorded as advisories instead of hard fails).
    #[serde(default)]
    pub exempt_parts: Vec<SemanticPart>,
}

impl Default for QaGateBudget {
    fn default() -> Self {
        Self {
            max_vram_bytes: DEFAULT_QA_VRAM_BUDGET_BYTES,
            include_mipmaps: true,
            dual_viewport_multiplier: 1,
            fbo_count: 2,
            max_halo_fringe_ratio: 0.002,
            max_halo_color_delta_p95: 12.0,
            max_seam_gap_ratio: 0.001,
            max_anchor_drift_ratio: 0.03,
            uv_tolerance: 1e-4,
            min_triangle_double_area: 1e-3,
            head_turn_sample_angles: vec![
                [0.0, 0.0, 0.0],
                [-30.0, 0.0, 0.0],
                [30.0, 0.0, 0.0],
                [0.0, -20.0, 0.0],
                [0.0, 20.0, 0.0],
                [-30.0, 20.0, 0.0],
                [30.0, -20.0, 0.0],
            ],
            max_head_turn_flipped_ratio: 0.02,
            exempt_parts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaSeverity {
    Blocking,
    Advisory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaGateCategory {
    RequiredPartsAndAnchors,
    ZOrderTopology,
    AlphaFringeAndSeam,
    MeshUvAndHeadTurn,
    VramBudget,
}

pub const ALL_BLOCKING_QA_CATEGORIES: &[QaGateCategory] = &[
    QaGateCategory::RequiredPartsAndAnchors,
    QaGateCategory::ZOrderTopology,
    QaGateCategory::AlphaFringeAndSeam,
    QaGateCategory::MeshUvAndHeadTurn,
    QaGateCategory::VramBudget,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QaFailureCode {
    MissingRequiredPart,
    EmptyLayerAlpha,
    CorruptPixelBuffer,
    MissingAnchor,
    AnchorOutOfBounds,
    ZOrderInversion,
    ZOrderCycle,
    DanglingReference,
    WhiteHaloFringe,
    AlphaSeamGap,
    MissingRigDocument,
    UvOutOfBounds,
    NonFiniteGeometry,
    DegenerateTriangle,
    InvertedWinding,
    MeshSelfIntersection,
    HeadTurnTear,
    TextureDimensionMismatch,
    VramBudgetExceeded,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QaGateResult {
    pub category: QaGateCategory,
    pub name: String,
    pub severity: QaSeverity,
    pub passed: bool,
    pub measured: String,
    pub threshold: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LayerQaMetrics {
    pub layer_id: String,
    pub semantic: SemanticPart,
    pub alpha_coverage: f32,
    pub fg_pixels: usize,
    pub halo_fringe_pixels: usize,
    pub halo_fringe_ratio: f32,
    pub edge_color_delta_p95: f32,
    pub seam_gap_pixels: usize,
    pub seam_gap_ratio: f32,
    pub estimated_vram_bytes: u64,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VramBudgetBreakdown {
    pub texture_rgba_bytes: u64,
    pub mipmap_bytes: u64,
    pub fbo_color_bytes: u64,
    pub alpha_mask_fbo_bytes: u64,
    pub total_estimated_bytes: u64,
    pub budget_limit_bytes: u64,
    pub within_budget: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HeadTurnSampleResult {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub roll_deg: f32,
    pub checked_meshes: usize,
    pub flipped_triangles: usize,
    pub collapsed_triangles: usize,
    pub non_finite_vertices: usize,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LayerRepairTicket {
    pub layer_id: String,
    pub semantic: SemanticPart,
    pub failure_codes: Vec<QaFailureCode>,
    pub reason: String,
    pub suggested_action: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependent_layer_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QaGateReport {
    pub schema: String,
    pub publishable: bool,
    pub evaluated_at: String,
    /// Cryptographic SHA-256 digest binding this QA report to the exact manifest, layer RGBA pixels,
    /// and Rig IR/textures evaluated. Verified on `.soulrig` v5 pack and strict publishable load.
    #[serde(default)]
    pub asset_digest_sha256: String,
    pub gates: Vec<QaGateResult>,
    pub layer_metrics: Vec<LayerQaMetrics>,
    pub vram_breakdown: VramBudgetBreakdown,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub head_turn_checks: Vec<HeadTurnSampleResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repair_tickets: Vec<LayerRepairTicket>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advisories: Vec<String>,
}

impl QaGateReport {
    pub fn blocking_failure_count(&self) -> usize {
        self.gates
            .iter()
            .filter(|g| g.severity == QaSeverity::Blocking && !g.passed)
            .count()
    }

    /// Independently verify that all 5 required blocking QA gate categories are present and passed.
    pub fn has_all_blocking_gates_passed(&self) -> bool {
        if self.schema != QA_REPORT_V5_SCHEMA || !self.publishable {
            return false;
        }
        for &cat in ALL_BLOCKING_QA_CATEGORIES {
            let matching: Vec<&QaGateResult> =
                self.gates.iter().filter(|g| g.category == cat).collect();
            if matching.is_empty() {
                return false;
            }
            if !matching
                .iter()
                .all(|g| g.severity == QaSeverity::Blocking && g.passed)
            {
                return false;
            }
        }
        self.gates
            .iter()
            .all(|g| g.severity != QaSeverity::Blocking || g.passed)
    }
}

/// Deterministically compute the SHA-256 asset digest binding manifest, actual RGBA pixel payloads,
/// and optional `SoulRigDocument` (IR geometry + texture assets).
pub fn compute_qa_asset_digest(
    manifest: &LayerSemanticManifestV5,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    rig_doc_opt: Option<&SoulRigDocument>,
) -> String {
    let mut h = Sha256Hasher::new();
    h.update(b"SOULRIG_QA_ASSET_DIGEST_V5\0");
    h.update(manifest.schema.as_bytes());
    h.update(&manifest.canvas_width.to_le_bytes());
    h.update(&manifest.canvas_height.to_le_bytes());
    h.update(manifest.color_space.as_bytes());
    h.update(manifest.source_sha256.as_bytes());

    let mut sorted_layers: Vec<&LayerSpecV5> = manifest.layers.iter().collect();
    sorted_layers.sort_by(|a, b| a.id.cmp(&b.id));
    h.update(&(sorted_layers.len() as u64).to_le_bytes());
    for l in sorted_layers {
        h.update(l.id.as_bytes());
        h.update(b"\0");
        h.update(&l.z_order.to_le_bytes());
        for coord in l.bbox {
            h.update(&coord.to_le_bytes());
        }
        h.update(l.pixel_sha256.as_bytes());
        if let Some(mt) = &l.mask_target {
            h.update(b"M:");
            h.update(mt.as_bytes());
        }
        for beh in &l.occlusion_behind {
            h.update(b"B:");
            h.update(beh.as_bytes());
        }
        if let Some(rgba) = layers_rgba.get(&l.id) {
            h.update(&rgba.left.to_le_bytes());
            h.update(&rgba.top.to_le_bytes());
            h.update(&rgba.width.to_le_bytes());
            h.update(&rgba.height.to_le_bytes());
            h.update(&(rgba.rgba.len() as u64).to_le_bytes());
            h.update(&rgba.rgba);
        } else {
            h.update(b"MISSING_RGBA");
        }
    }

    match rig_doc_opt {
        Some(doc) => {
            h.update(b"RIG_PRESENT\0");
            h.update(doc.schema_version.as_bytes());
            h.update(doc.id.as_bytes());
            h.update(&doc.canvas.width.to_le_bytes());
            h.update(&doc.canvas.height.to_le_bytes());
            h.update(&(doc.meshes.len() as u64).to_le_bytes());
            for m in &doc.meshes {
                h.update(m.id.as_bytes());
                h.update(&m.draw_order.to_le_bytes());
                h.update(&(m.positions.len() as u64).to_le_bytes());
                for p in &m.positions {
                    h.update(&p[0].to_bits().to_le_bytes());
                    h.update(&p[1].to_bits().to_le_bytes());
                }
                for uv in &m.uvs {
                    h.update(&uv[0].to_bits().to_le_bytes());
                    h.update(&uv[1].to_bits().to_le_bytes());
                }
                for &idx in &m.indices {
                    h.update(&idx.to_le_bytes());
                }
            }
            h.update(&(doc.textures.len() as u64).to_le_bytes());
            for tex in &doc.textures {
                h.update(tex.id.as_bytes());
                h.update(&tex.width.to_le_bytes());
                h.update(&tex.height.to_le_bytes());
                h.update(&(tex.png_bytes.len() as u64).to_le_bytes());
                h.update(&tex.png_bytes);
            }
        }
        None => {
            h.update(b"RIG_ABSENT\0");
        }
    }

    h.finalize_hex()
}

/// Internal accumulator to merge multiple failure reasons for the same layer deterministically.
struct TicketAccumulator {
    by_layer: BTreeMap<
        String,
        (
            SemanticPart,
            BTreeSet<QaFailureCode>,
            Vec<String>,
            Vec<String>,
            BTreeSet<String>,
        ),
    >,
}

impl TicketAccumulator {
    fn new() -> Self {
        Self {
            by_layer: BTreeMap::new(),
        }
    }

    fn push(
        &mut self,
        layer_id: impl Into<String>,
        semantic: SemanticPart,
        code: QaFailureCode,
        reason: impl Into<String>,
        action: impl Into<String>,
        deps: &[String],
    ) {
        let key = layer_id.into();
        let entry = self.by_layer.entry(key).or_insert_with(|| {
            (
                semantic,
                BTreeSet::new(),
                Vec::new(),
                Vec::new(),
                BTreeSet::new(),
            )
        });
        entry.1.insert(code);
        entry.2.push(reason.into());
        let act = action.into();
        if !entry.3.contains(&act) {
            entry.3.push(act);
        }
        for d in deps {
            entry.4.insert(d.clone());
        }
    }

    fn into_tickets(self) -> Vec<LayerRepairTicket> {
        self.by_layer
            .into_iter()
            .map(|(layer_id, (semantic, codes, reasons, actions, deps))| LayerRepairTicket {
                layer_id,
                semantic,
                failure_codes: codes.into_iter().collect(),
                reason: reasons.join("; "),
                suggested_action: actions.join("; "),
                dependent_layer_ids: deps.into_iter().collect(),
            })
            .collect()
    }
}

// ============================================================================
// Main Entry Point
// ============================================================================

/// Run all 5 industrial visual & geometric QA gates on a decomposed manifest, layer RGBA map,
/// and `SoulRigDocument`. Passing `rig_doc_opt = None` forces Gate 4 to fail (`publishable = false`).
pub fn run_qa_gates(
    manifest: &LayerSemanticManifestV5,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    rig_doc_opt: Option<&SoulRigDocument>,
    budget: &QaGateBudget,
) -> QaGateReport {
    let mut gates = Vec::with_capacity(5);
    let mut tickets = TicketAccumulator::new();
    let mut advisories = Vec::new();

    // Gate 1: Required Part & Anchor Completeness
    gates.push(check_required_parts_and_anchors(
        manifest,
        layers_rgba,
        rig_doc_opt,
        budget,
        &mut tickets,
        &mut advisories,
    ));

    // Gate 2: Z-Order Topology Check
    gates.push(check_z_order_topology(manifest, rig_doc_opt, &mut tickets));

    // Gate 3: Alpha Seam Gap & White-Halo Fringe Spill Metric
    let (alpha_gate, mut layer_metrics) =
        check_alpha_fringe_and_seams(manifest, layers_rgba, budget, &mut tickets);
    gates.push(alpha_gate);

    // Gate 4: Mesh & UV Integrity + 2.5D Head-Turn Tear Bounds
    let (mesh_gate, head_turn_checks) =
        check_mesh_uv_and_head_turn(manifest, rig_doc_opt, budget, &mut tickets);
    gates.push(mesh_gate);

    // Gate 5: Texture & VRAM Budget Gate
    let (vram_gate, vram_breakdown) = check_vram_budget(
        manifest,
        layers_rgba,
        rig_doc_opt,
        budget,
        &mut layer_metrics,
        &mut tickets,
    );
    gates.push(vram_gate);

    for layer in &manifest.layers {
        if layer.confidence < 0.65 {
            advisories.push(format!(
                "layer '{}' ({:?}) has low semantic confidence {:.2}; recommend human spot-check",
                layer.id, layer.semantic, layer.confidence
            ));
        }
    }

    let publishable = gates
        .iter()
        .all(|g| g.severity != QaSeverity::Blocking || g.passed);

    let asset_digest_sha256 = compute_qa_asset_digest(manifest, layers_rgba, rig_doc_opt);

    QaGateReport {
        schema: QA_REPORT_V5_SCHEMA.to_string(),
        publishable,
        evaluated_at: Utc::now().to_rfc3339(),
        asset_digest_sha256,
        gates,
        layer_metrics,
        vram_breakdown,
        head_turn_checks,
        repair_tickets: tickets.into_tickets(),
        advisories,
    }
}

// ============================================================================
// Gate 1: Required Part & Anchor Completeness (Real Alpha Mask Verification)
// ============================================================================

fn check_required_parts_and_anchors(
    manifest: &LayerSemanticManifestV5,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    rig_doc_opt: Option<&SoulRigDocument>,
    budget: &QaGateBudget,
    tickets: &mut TicketAccumulator,
    advisories: &mut Vec<String>,
) -> QaGateResult {
    let mut failures = Vec::new();
    let is_exempt = |p: SemanticPart| budget.exempt_parts.contains(&p);

    let has_non_empty = |layer: &LayerSpecV5| -> bool {
        if layer.alpha_coverage <= 0.0 {
            return false;
        }
        layers_rgba
            .get(&layer.id)
            .is_some_and(|img| img.non_empty_pixel_count() > 0)
    };

    // Determine face midline for bilateral validation of merged eye layers.
    let face_layer = manifest
        .layers
        .iter()
        .find(|l| l.semantic == SemanticPart::Face);
    let face_cx = face_layer
        .map(|f| (f.bbox[0] + f.bbox[2]) as f32 * 0.5)
        .unwrap_or(manifest.canvas_width as f32 * 0.5);

    // 1a. Mandatory single parts: Face, HairFront, Body, Mouth
    let check_group = |label: &str,
                       synthetic_id: &str,
                       rep_part: SemanticPart,
                       pred: &dyn Fn(&LayerSpecV5) -> bool,
                       failures: &mut Vec<String>,
                       tickets: &mut TicketAccumulator,
                       advisories: &mut Vec<String>| {
        let matches: Vec<&LayerSpecV5> = manifest.layers.iter().filter(|l| pred(l)).collect();
        if matches.is_empty() {
            if is_exempt(rep_part) {
                advisories.push(format!("exempted missing required part '{label}'"));
            } else {
                let msg = format!("missing required semantic part '{label}'");
                failures.push(msg.clone());
                tickets.push(
                    synthetic_id,
                    rep_part,
                    QaFailureCode::MissingRequiredPart,
                    msg,
                    format!("regenerate or supply non-empty '{label}' layer"),
                    &[],
                );
            }
            return;
        }
        if !matches.iter().any(|l| has_non_empty(l)) {
            let target = matches[0];
            let msg = format!(
                "required part '{label}' layer '{}' has empty or invalid alpha",
                target.id
            );
            failures.push(msg.clone());
            tickets.push(
                target.id.clone(),
                target.semantic,
                QaFailureCode::EmptyLayerAlpha,
                msg,
                format!("re-extract '{}' with non-empty RGBA foreground", target.id),
                &[],
            );
        }
    };

    check_group(
        "face",
        "face",
        SemanticPart::Face,
        &|l| l.semantic == SemanticPart::Face,
        &mut failures,
        tickets,
        advisories,
    );
    check_group(
        "hair_front",
        "hair_front",
        SemanticPart::HairFront,
        &|l| l.semantic.is_hair_front(),
        &mut failures,
        tickets,
        advisories,
    );
    check_group(
        "body",
        "body",
        SemanticPart::Body,
        &|l| l.semantic == SemanticPart::Body,
        &mut failures,
        tickets,
        advisories,
    );
    check_group(
        "mouth",
        "mouth_lip",
        SemanticPart::MouthLip,
        &|l| matches!(l.semantic, SemanticPart::MouthLip | SemanticPart::MouthInterior),
        &mut failures,
        tickets,
        advisories,
    );

    // 1b. Strict bilateral eye checks: BOTH left and right sclera/iris must have actual alpha pixels!
    let check_bilateral_eye = |base_label: &str,
                               combined_part: SemanticPart,
                               left_part: SemanticPart,
                               right_part: SemanticPart,
                               failures: &mut Vec<String>,
                               tickets: &mut TicketAccumulator,
                               advisories: &mut Vec<String>| {
        let combined: Vec<&LayerSpecV5> = manifest
            .layers
            .iter()
            .filter(|l| l.semantic == combined_part && l.side == BodySide::Center)
            .collect();
        let left: Vec<&LayerSpecV5> = manifest
            .layers
            .iter()
            .filter(|l| {
                l.semantic == left_part
                    || (l.semantic == combined_part && l.side == BodySide::Left)
            })
            .collect();
        let right: Vec<&LayerSpecV5> = manifest
            .layers
            .iter()
            .filter(|l| {
                l.semantic == right_part
                    || (l.semantic == combined_part && l.side == BodySide::Right)
            })
            .collect();

        if !combined.is_empty() && left.is_empty() && right.is_empty() {
            // Merged eye layer MUST actually have non-empty alpha on BOTH sides of face midline!
            let mut has_l = false;
            let mut has_r = false;
            for l in &combined {
                if let Some(img) = layers_rgba.get(&l.id) {
                    let (hl, hr) = img.has_bilateral_alpha_around(face_cx);
                    has_l |= hl;
                    has_r |= hr;
                }
            }
            if !has_l || !has_r {
                let target = combined[0];
                let missing_side = match (has_l, has_r) {
                    (false, false) => "left and right",
                    (false, true) => "left",
                    (true, false) => "right",
                    (true, true) => "",
                };
                let msg = format!(
                    "merged {base_label} layer '{}' is missing opaque alpha on {missing_side} side of face midline ({face_cx:.1})",
                    target.id
                );
                failures.push(msg.clone());
                tickets.push(
                    target.id.clone(),
                    target.semantic,
                    QaFailureCode::EmptyLayerAlpha,
                    msg,
                    format!("split or re-extract {base_label} with both left and right eye regions"),
                    &[],
                );
            }
            return;
        }

        for (side_name, part, group) in [("left", left_part, left), ("right", right_part, right)] {
            if group.is_empty() {
                if is_exempt(part) || is_exempt(combined_part) {
                    advisories.push(format!("exempted missing {base_label}_{side_name}"));
                } else {
                    let id = format!("{base_label}_{side_name}");
                    let msg = format!("missing required bilateral eye part '{id}'");
                    failures.push(msg.clone());
                    tickets.push(
                        id,
                        part,
                        QaFailureCode::MissingRequiredPart,
                        msg,
                        format!("generate missing {side_name} eye layer"),
                        &[],
                    );
                }
            } else if !group.iter().any(|l| has_non_empty(l)) {
                let target = group[0];
                let msg = format!("eye layer '{}' has empty alpha", target.id);
                failures.push(msg.clone());
                tickets.push(
                    target.id.clone(),
                    target.semantic,
                    QaFailureCode::EmptyLayerAlpha,
                    msg,
                    "re-extract eye layer with visible alpha pixels",
                    &[],
                );
            }
        }
    };

    check_bilateral_eye(
        "eye_white",
        SemanticPart::EyeWhite,
        SemanticPart::EyeWhiteLeft,
        SemanticPart::EyeWhiteRight,
        &mut failures,
        tickets,
        advisories,
    );
    check_bilateral_eye(
        "eye_iris",
        SemanticPart::EyeIris,
        SemanticPart::EyeIrisLeft,
        SemanticPart::EyeIrisRight,
        &mut failures,
        tickets,
        advisories,
    );

    // 1c. Facial anchor completeness + REAL ALPHA MASK hit verification.
    let cw = manifest.canvas_width.max(1) as f32;
    let ch = manifest.canvas_height.max(1) as f32;
    let tol_x = cw * budget.max_anchor_drift_ratio;
    let tol_y = ch * budget.max_anchor_drift_ratio;

    // Validate mouth width & bilateral eye order when face_anchors is declared.
    if let Some(fa) = &manifest.face_anchors {
        if !fa.mouth_width.is_finite() || fa.mouth_width <= 1.0 || fa.mouth_width > cw * 0.8 {
            let msg = format!(
                "manifest face_anchors.mouth_width ({:.2}) is invalid for canvas width {cw}",
                fa.mouth_width
            );
            failures.push(msg.clone());
            tickets.push(
                "mouth_lip",
                SemanticPart::MouthLip,
                QaFailureCode::AnchorOutOfBounds,
                msg,
                "measure valid mouth width within face contour",
                &[],
            );
        }
        if fa.left_eye_center[0] <= fa.right_eye_center[0] {
            let msg = format!(
                "invalid eye anchor order: left_eye_center ({:?}) must be right of right_eye_center ({:?}) in image space",
                fa.left_eye_center, fa.right_eye_center
            );
            failures.push(msg.clone());
            tickets.push(
                "eye_iris_left",
                SemanticPart::EyeIrisLeft,
                QaFailureCode::AnchorOutOfBounds,
                msg,
                "correct left/right eye anchor assignment",
                &[],
            );
        }
    }

    let check_anchor_strict = |label: &str,
                               rep_part: SemanticPart,
                               pred: &dyn Fn(&LayerSpecV5) -> bool,
                               fallback_anchor: Option<[f32; 2]>,
                               failures: &mut Vec<String>,
                               tickets: &mut TicketAccumulator| {
        let matching: Vec<&LayerSpecV5> = manifest.layers.iter().filter(|l| pred(l)).collect();
        if matching.is_empty() {
            return; // already reported as missing part
        }

        // Verify EVERY matching layer (or fallback anchor if merged) against its real alpha mask.
        let anchored_layer = matching.iter().copied().find(|l| l.required_anchor.is_some());
        let (target_layer, anchor_opt) = match anchored_layer {
            Some(l) => (l, l.required_anchor),
            None => (matching[0], fallback_anchor),
        };
        let Some(anchor) = anchor_opt else {
            let msg = format!(
                "missing required facial anchor for '{label}' (layer '{}')",
                target_layer.id
            );
            failures.push(msg.clone());
            tickets.push(
                target_layer.id.clone(),
                target_layer.semantic,
                QaFailureCode::MissingAnchor,
                msg,
                format!("detect or annotate facial anchor for '{label}'"),
                &[],
            );
            return;
        };

        if !anchor[0].is_finite()
            || !anchor[1].is_finite()
            || anchor[0] < 0.0
            || anchor[0] > cw
            || anchor[1] < 0.0
            || anchor[1] > ch
        {
            let msg = format!("anchor for '{label}' ({anchor:?}) is outside canvas {cw}x{ch}");
            failures.push(msg.clone());
            tickets.push(
                target_layer.id.clone(),
                rep_part,
                QaFailureCode::AnchorOutOfBounds,
                msg,
                format!("re-localize anchor for '{label}' within canvas and layer alpha"),
                &[],
            );
            return;
        }

        let b = target_layer.bbox;
        let in_bbox = anchor[0] >= b[0] as f32 - tol_x
            && anchor[0] <= b[2] as f32 + tol_x
            && anchor[1] >= b[1] as f32 - tol_y
            && anchor[1] <= b[3] as f32 + tol_y;
        if !in_bbox {
            let msg = format!(
                "anchor for '{label}' ({:.1},{:.1}) drifts beyond {:.1}% tolerance of layer '{}' bbox {:?}",
                anchor[0],
                anchor[1],
                budget.max_anchor_drift_ratio * 100.0,
                target_layer.id,
                b
            );
            failures.push(msg.clone());
            tickets.push(
                target_layer.id.clone(),
                target_layer.semantic,
                QaFailureCode::AnchorOutOfBounds,
                msg,
                format!("re-align '{label}' anchor to layer pixel centroid"),
                &[],
            );
            return;
        }

        // Real RGBA alpha mask hit check (2px anti-aliasing radius): anchor MUST NOT sit in transparent void!
        let alpha_hit = matching.iter().any(|l| {
            layers_rgba
                .get(&l.id)
                .is_some_and(|img| img.alpha_hits_canvas_point(anchor[0], anchor[1], 2))
        });
        if !alpha_hit {
            let msg = format!(
                "anchor for '{label}' ({:.1},{:.1}) falls on transparent pixels outside layer '{}' real alpha mask",
                anchor[0], anchor[1], target_layer.id
            );
            failures.push(msg.clone());
            tickets.push(
                target_layer.id.clone(),
                target_layer.semantic,
                QaFailureCode::AnchorOutOfBounds,
                msg,
                format!("relocate '{label}' anchor onto opaque foreground alpha pixels"),
                &[],
            );
        }
    };

    // Check left/right sclera, left/right iris, and mouth anchors independently!
    check_anchor_strict(
        "left_eye_sclera",
        SemanticPart::EyeWhiteLeft,
        &|l| matches!(l.semantic, SemanticPart::EyeWhiteLeft | SemanticPart::EyeWhite),
        manifest.face_anchors.as_ref().map(|a| a.left_eye_center),
        &mut failures,
        tickets,
    );
    check_anchor_strict(
        "right_eye_sclera",
        SemanticPart::EyeWhiteRight,
        &|l| matches!(l.semantic, SemanticPart::EyeWhiteRight | SemanticPart::EyeWhite),
        manifest.face_anchors.as_ref().map(|a| a.right_eye_center),
        &mut failures,
        tickets,
    );
    check_anchor_strict(
        "left_eye_iris",
        SemanticPart::EyeIrisLeft,
        &|l| matches!(l.semantic, SemanticPart::EyeIrisLeft | SemanticPart::EyeIris),
        manifest.face_anchors.as_ref().map(|a| a.left_eye_center),
        &mut failures,
        tickets,
    );
    check_anchor_strict(
        "right_eye_iris",
        SemanticPart::EyeIrisRight,
        &|l| matches!(l.semantic, SemanticPart::EyeIrisRight | SemanticPart::EyeIris),
        manifest.face_anchors.as_ref().map(|a| a.right_eye_center),
        &mut failures,
        tickets,
    );
    check_anchor_strict(
        "mouth",
        SemanticPart::MouthLip,
        &|l| matches!(l.semantic, SemanticPart::MouthLip | SemanticPart::MouthInterior),
        manifest.face_anchors.as_ref().map(|a| a.mouth_center),
        &mut failures,
        tickets,
    );

    // 1d. Cross-validate manifest required parts against rig_doc meshes when Rig is present.
    if let Some(doc) = rig_doc_opt {
        let rig_semantics: HashSet<SemanticPart> = doc.meshes.iter().map(|m| m.semantic).collect();
        let has_face_mesh = rig_semantics.contains(&SemanticPart::Face);
        let has_body_mesh = rig_semantics.contains(&SemanticPart::Body);
        let has_hair_front_mesh = rig_semantics.iter().any(|s| s.is_hair_front());
        let has_mouth_mesh = rig_semantics.contains(&SemanticPart::MouthLip)
            || rig_semantics.contains(&SemanticPart::MouthInterior);
        let has_eye_mesh = rig_semantics.iter().any(|s| s.is_eye_white() || s.is_eye_iris());

        for (ok, id, part, label) in [
            (has_face_mesh, "face", SemanticPart::Face, "face"),
            (has_body_mesh, "body", SemanticPart::Body, "body"),
            (has_hair_front_mesh, "hair_front", SemanticPart::HairFront, "hair_front"),
            (has_mouth_mesh, "mouth_lip", SemanticPart::MouthLip, "mouth"),
            (has_eye_mesh, "eye_iris_left", SemanticPart::EyeIrisLeft, "eyes"),
        ] {
            if !ok && !is_exempt(part) {
                let msg = format!(
                    "manifest/rig mismatch: rig_doc has no ArtMesh for required part '{label}'"
                );
                failures.push(msg.clone());
                tickets.push(
                    id,
                    part,
                    QaFailureCode::MissingRequiredPart,
                    msg,
                    format!("rebuild rig_doc so '{label}' layer produces a valid ArtMesh"),
                    &[],
                );
            }
        }
    }

    QaGateResult {
        category: QaGateCategory::RequiredPartsAndAnchors,
        name: "Required Parts & Facial Anchors".to_string(),
        severity: QaSeverity::Blocking,
        passed: failures.is_empty(),
        measured: format!("{} issue(s) across {} layers", failures.len(), manifest.layers.len()),
        threshold: "all required bilateral eye/mouth/body layers non-empty & anchors hit real alpha mask"
            .to_string(),
        details: failures,
    }
}

// ============================================================================
// Gate 2: Z-Order Topology Check (Dangling Ref Rejection + Exact Tarjan SCC)
// ============================================================================

fn sides_compatible(a: BodySide, b: BodySide) -> bool {
    a == b || a == BodySide::Center || b == BodySide::Center
}

fn check_z_order_topology(
    manifest: &LayerSemanticManifestV5,
    rig_doc_opt: Option<&SoulRigDocument>,
    tickets: &mut TicketAccumulator,
) -> QaGateResult {
    let mut violations = Vec::new();
    let layers = &manifest.layers;

    // 2a. Pairwise semantic ordering constraints (back_layer must have strictly lower z_order than front_layer).
    for i in 0..layers.len() {
        for j in 0..layers.len() {
            if i == j {
                continue;
            }
            let a = &layers[i];
            let b = &layers[j];

            let must_be_behind = (a.semantic.is_hair_back()
                && (b.semantic == SemanticPart::Face || b.semantic.is_hair_front()))
                || (matches!(a.semantic, SemanticPart::Body | SemanticPart::Neck)
                    && b.semantic == SemanticPart::Face)
                || (a.semantic == SemanticPart::Face
                    && (b.semantic.is_eye_white()
                        || b.semantic.is_eye_iris()
                        || b.semantic.is_eye_lash()
                        || b.semantic.is_eyebrow()
                        || matches!(b.semantic, SemanticPart::MouthInterior | SemanticPart::MouthLip)
                        || b.semantic.is_hair_front()))
                || (a.semantic.is_eye_white()
                    && (b.semantic.is_eye_iris()
                        || b.semantic.is_eye_pupil()
                        || b.semantic.is_eye_highlight()
                        || b.semantic.is_eye_lash())
                    && sides_compatible(a.side, b.side))
                || (a.semantic.is_eye_iris()
                    && b.semantic.is_eye_lash()
                    && sides_compatible(a.side, b.side))
                || (a.semantic == SemanticPart::MouthInterior
                    && (b.semantic.is_teeth() || b.semantic == SemanticPart::Tongue));

            if must_be_behind && a.z_order >= b.z_order {
                let msg = format!(
                    "z-order inversion: '{}' ({:?}, z={}) must be behind '{}' ({:?}, z={})",
                    a.id, a.semantic, a.z_order, b.id, b.semantic, b.z_order
                );
                violations.push(msg.clone());
                tickets.push(
                    a.id.clone(),
                    a.semantic,
                    QaFailureCode::ZOrderInversion,
                    msg,
                    format!("lower z_order of '{}' below '{}'", a.id, b.id),
                    &[b.id.clone()],
                );
            }
        }
    }

    // 2b. Validate `mask_target` and `occlusion_behind` references — reject dangling IDs!
    let id_set: HashMap<&str, &LayerSpecV5> = layers.iter().map(|l| (l.id.as_str(), l)).collect();
    let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();

    for layer in layers {
        if let Some(mt) = &layer.mask_target {
            if mt == &layer.id || !id_set.contains_key(mt.as_str()) {
                let msg = format!(
                    "dangling or self-referencing mask_target '{}' on layer '{}'",
                    mt, layer.id
                );
                violations.push(msg.clone());
                tickets.push(
                    layer.id.clone(),
                    layer.semantic,
                    QaFailureCode::DanglingReference,
                    msg,
                    "point mask_target to an existing distinct mask layer or clear it",
                    &[],
                );
            }
        }

        for behind_id in &layer.occlusion_behind {
            match id_set.get(behind_id.as_str()) {
                None => {
                    let msg = format!(
                        "dangling occlusion_behind reference '{}' on layer '{}'",
                        behind_id, layer.id
                    );
                    violations.push(msg.clone());
                    tickets.push(
                        layer.id.clone(),
                        layer.semantic,
                        QaFailureCode::DanglingReference,
                        msg,
                        "remove or fix dangling occlusion_behind layer reference",
                        &[],
                    );
                }
                Some(behind_spec) => {
                    adj.entry(layer.id.as_str())
                        .or_default()
                        .push(behind_spec.id.as_str());
                    if behind_spec.id != layer.id && behind_spec.z_order >= layer.z_order {
                        let msg = format!(
                            "explicit occlusion violation: '{}' (z={}) must be in front of '{}' (z={})",
                            layer.id, layer.z_order, behind_spec.id, behind_spec.z_order
                        );
                        violations.push(msg.clone());
                        tickets.push(
                            layer.id.clone(),
                            layer.semantic,
                            QaFailureCode::ZOrderInversion,
                            msg,
                            format!("adjust z_order so '{}' > '{}'", layer.id, behind_spec.id),
                            &[behind_spec.id.clone()],
                        );
                    }
                }
            }
        }
    }

    // 2c. Exact Tarjan Strongly Connected Components (SCC) cycle detection:
    // ONLY nodes inside an SCC of size > 1 or with a self-loop receive `ZOrderCycle` tickets.
    // Upstream ancestors pointing into a cycle are NEVER falsely flagged as cycle members!
    let nodes: Vec<&str> = layers.iter().map(|l| l.id.as_str()).collect();
    let cycle_nodes = tarjan_cycle_members(&nodes, &adj);
    for cid in cycle_nodes {
        if let Some(spec) = id_set.get(cid.as_str()) {
            let msg = format!("occlusion dependency cycle detected involving layer '{cid}'");
            violations.push(msg.clone());
            tickets.push(
                cid,
                spec.semantic,
                QaFailureCode::ZOrderCycle,
                msg,
                "break cyclic occlusion_behind constraint and assign acyclic z_order",
                &[],
            );
        }
    }

    // 2d. Verify `rig_doc` mask_meshes references are not dangling when Rig is supplied.
    if let Some(doc) = rig_doc_opt {
        let mesh_ids: HashSet<&str> = doc.meshes.iter().map(|m| m.id.as_str()).collect();
        for mesh in &doc.meshes {
            for mask_id in &mesh.mask_meshes {
                if !mesh_ids.contains(mask_id.as_str()) {
                    let msg = format!(
                        "rig mesh '{}' references unknown mask mesh '{}'",
                        mesh.id, mask_id
                    );
                    violations.push(msg.clone());
                    tickets.push(
                        mesh.id.clone(),
                        mesh.semantic,
                        QaFailureCode::DanglingReference,
                        msg,
                        "repair mask_meshes reference in rig_doc",
                        &[],
                    );
                }
            }
        }
    }

    QaGateResult {
        category: QaGateCategory::ZOrderTopology,
        name: "Z-Order & Occlusion Topology".to_string(),
        severity: QaSeverity::Blocking,
        passed: violations.is_empty(),
        measured: format!("{} topology violation(s)", violations.len()),
        threshold: "0 z-order inversions, 0 dangling references, and 0 SCC occlusion cycles"
            .to_string(),
        details: violations,
    }
}

/// Standard Tarjan SCC algorithm returning ONLY nodes that belong to a directed cycle
/// (either an SCC with `len > 1`, or a node with a self-edge `u -> u`).
fn tarjan_cycle_members<'a>(
    nodes: &[&'a str],
    adj: &HashMap<&'a str, Vec<&'a str>>,
) -> BTreeSet<String> {
    struct State<'a> {
        index: usize,
        indices: HashMap<&'a str, usize>,
        lowlink: HashMap<&'a str, usize>,
        stack: Vec<&'a str>,
        on_stack: HashSet<&'a str>,
        cycles: BTreeSet<String>,
    }

    fn strongconnect<'a>(
        v: &'a str,
        adj: &HashMap<&'a str, Vec<&'a str>>,
        st: &mut State<'a>,
    ) {
        let cur_idx = st.index;
        st.index += 1;
        st.indices.insert(v, cur_idx);
        st.lowlink.insert(v, cur_idx);
        st.stack.push(v);
        st.on_stack.insert(v);

        if let Some(neighbors) = adj.get(v) {
            for &w in neighbors {
                if !st.indices.contains_key(w) {
                    strongconnect(w, adj, st);
                    let lw = st.lowlink[w];
                    if let Some(lv) = st.lowlink.get_mut(v) {
                        *lv = (*lv).min(lw);
                    }
                } else if st.on_stack.contains(w) {
                    let iw = st.indices[w];
                    if let Some(lv) = st.lowlink.get_mut(v) {
                        *lv = (*lv).min(iw);
                    }
                }
            }
        }

        if st.lowlink[v] == st.indices[v] {
            let mut scc = Vec::new();
            while let Some(w) = st.stack.pop() {
                st.on_stack.remove(w);
                scc.push(w);
                if w == v {
                    break;
                }
            }
            if scc.len() > 1 {
                for node in scc {
                    st.cycles.insert(node.to_string());
                }
            } else if let Some(&single) = scc.first() {
                // Check self-loop `single -> single`.
                if adj
                    .get(single)
                    .is_some_and(|nbrs| nbrs.contains(&single))
                {
                    st.cycles.insert(single.to_string());
                }
            }
        }
    }

    let mut st = State {
        index: 0,
        indices: HashMap::with_capacity(nodes.len()),
        lowlink: HashMap::with_capacity(nodes.len()),
        stack: Vec::with_capacity(nodes.len()),
        on_stack: HashSet::with_capacity(nodes.len()),
        cycles: BTreeSet::new(),
    };

    for &n in nodes {
        if !st.indices.contains_key(n) {
            strongconnect(n, adj, &mut st);
        }
    }
    st.cycles
}

// ============================================================================
// Gate 3: Alpha Seam Gap & White-Halo Fringe Spill Metric
// ============================================================================

fn check_alpha_fringe_and_seams(
    manifest: &LayerSemanticManifestV5,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    budget: &QaGateBudget,
    tickets: &mut TicketAccumulator,
) -> (QaGateResult, Vec<LayerQaMetrics>) {
    let mut violations = Vec::new();
    let mut metrics = Vec::with_capacity(manifest.layers.len());

    // First validate ALL layers in `layers_rgba` (even optional ones not referenced elsewhere)
    // so short/corrupt RGBA buffers NEVER slip through with zero metrics!
    for (id, img) in layers_rgba {
        if img.validated_dims().is_none() {
            let sem = manifest
                .layer_by_id(id)
                .map(|l| l.semantic)
                .unwrap_or(SemanticPart::Unknown);
            let msg = format!(
                "corrupt RGBA buffer for layer '{}': declared {}x{} but byte len is {}",
                id,
                img.width,
                img.height,
                img.rgba.len()
            );
            violations.push(msg.clone());
            tickets.push(
                id.clone(),
                sem,
                QaFailureCode::CorruptPixelBuffer,
                msg,
                "supply valid RGBA buffer matching exact width * height * 4 bytes",
                &[],
            );
        }
    }

    for spec in &manifest.layers {
        let Some(img) = layers_rgba.get(&spec.id) else {
            metrics.push(LayerQaMetrics {
                layer_id: spec.id.clone(),
                semantic: spec.semantic,
                alpha_coverage: spec.alpha_coverage,
                fg_pixels: 0,
                halo_fringe_pixels: 0,
                halo_fringe_ratio: 0.0,
                edge_color_delta_p95: 0.0,
                seam_gap_pixels: 0,
                seam_gap_ratio: 0.0,
                estimated_vram_bytes: 0,
                passed: false,
            });
            let msg = format!("missing RGBA pixel buffer for layer '{}'", spec.id);
            violations.push(msg.clone());
            tickets.push(
                spec.id.clone(),
                spec.semantic,
                QaFailureCode::EmptyLayerAlpha,
                msg,
                "supply valid RGBA buffer matching manifest layer",
                &[],
            );
            continue;
        };

        if img.validated_dims().is_none() {
            metrics.push(LayerQaMetrics {
                layer_id: spec.id.clone(),
                semantic: spec.semantic,
                alpha_coverage: 0.0,
                fg_pixels: 0,
                halo_fringe_pixels: 0,
                halo_fringe_ratio: 0.0,
                edge_color_delta_p95: 0.0,
                seam_gap_pixels: 0,
                seam_gap_ratio: 0.0,
                estimated_vram_bytes: 0,
                passed: false,
            });
            continue; // already recorded CorruptPixelBuffer above
        }

        let (fg_pixels, halo_pixels, edge_samples, delta_p95, seam_pixels) =
            measure_layer_fringe_and_seams(img);
        let denom = fg_pixels.max(1) as f32;
        let halo_ratio = halo_pixels as f32 / denom;
        let seam_ratio = seam_pixels as f32 / denom;

        let is_eye_or_mouth = spec.semantic.is_eye_white()
            || spec.semantic.is_eye_iris()
            || spec.semantic.is_eye_lash()
            || matches!(
                spec.semantic,
                SemanticPart::MouthInterior | SemanticPart::MouthLip
            );
        let seam_limit = if is_eye_or_mouth {
            0.0
        } else {
            budget.max_seam_gap_ratio
        };

        let mut layer_ok = true;
        // Independent P95 edge RGB color delta check (catches dark/colored fringe bleed even if not white!).
        let halo_failed = halo_ratio > budget.max_halo_fringe_ratio;
        let color_delta_failed =
            edge_samples > 0 && delta_p95 > budget.max_halo_color_delta_p95;
        if halo_failed || color_delta_failed {
            layer_ok = false;
            let msg = format!(
                "layer '{}' fringe/color bleed exceeded threshold: white_halo={:.4} (limit {:.4}), edge_rgb_delta_p95={:.1} (limit {:.1}, samples={})",
                spec.id,
                halo_ratio,
                budget.max_halo_fringe_ratio,
                delta_p95,
                budget.max_halo_color_delta_p95,
                edge_samples
            );
            violations.push(msg.clone());
            tickets.push(
                spec.id.clone(),
                spec.semantic,
                QaFailureCode::WhiteHaloFringe,
                msg,
                "run foreground RGB bleed / alpha fringe decontamination on this layer only",
                &[],
            );
        }

        if seam_ratio > seam_limit {
            layer_ok = false;
            let msg = format!(
                "layer '{}' alpha seam cavity gap ratio {:.4} exceeds limit {:.4} ({} px)",
                spec.id, seam_ratio, seam_limit, seam_pixels
            );
            violations.push(msg.clone());
            tickets.push(
                spec.id.clone(),
                spec.semantic,
                QaFailureCode::AlphaSeamGap,
                msg,
                "close interior alpha seam cavities and re-extract layer boundary",
                &[],
            );
        }

        metrics.push(LayerQaMetrics {
            layer_id: spec.id.clone(),
            semantic: spec.semantic,
            alpha_coverage: spec.alpha_coverage,
            fg_pixels,
            halo_fringe_pixels: halo_pixels,
            halo_fringe_ratio: halo_ratio,
            edge_color_delta_p95: delta_p95,
            seam_gap_pixels: seam_pixels,
            seam_gap_ratio: seam_ratio,
            estimated_vram_bytes: 0, // filled in Gate 5
            passed: layer_ok,
        });
    }

    let max_halo = metrics
        .iter()
        .map(|m| m.halo_fringe_ratio)
        .fold(0.0f32, f32::max);
    let max_seam = metrics
        .iter()
        .map(|m| m.seam_gap_ratio)
        .fold(0.0f32, f32::max);
    let max_delta = metrics
        .iter()
        .map(|m| m.edge_color_delta_p95)
        .fold(0.0f32, f32::max);

    let gate = QaGateResult {
        category: QaGateCategory::AlphaFringeAndSeam,
        name: "Alpha Seam Gap & White-Halo Fringe".to_string(),
        severity: QaSeverity::Blocking,
        passed: violations.is_empty(),
        measured: format!(
            "max_halo={:.4}, max_delta_p95={:.1}, max_seam={:.4}",
            max_halo, max_delta, max_seam
        ),
        threshold: format!(
            "exact w*h*4 buffers, halo <= {:.4}, edge_delta_p95 <= {:.1}, seam <= {:.4} (eye/mouth=0)",
            budget.max_halo_fringe_ratio,
            budget.max_halo_color_delta_p95,
            budget.max_seam_gap_ratio
        ),
        details: violations,
    };

    (gate, metrics)
}

/// Measure foreground count, white-halo fringe pixels, edge sample count, P95 edge RGB color delta,
/// and enclosed interior seam cavity pixels (catching BOTH 1px pinholes AND multi-pixel holes/cracks).
fn measure_layer_fringe_and_seams(img: &RgbaLayerData) -> (usize, usize, usize, f32, usize) {
    let Some((w, h, total)) = img.validated_dims() else {
        return (0, 0, 0, 0.0, 0);
    };

    // 1. Flood-fill exterior transparent region from image border so ANY enclosed interior cavity
    //    (1px pinhole, 2px crack, or multi-pixel tear) is accurately detected.
    let mut exterior = vec![false; total];
    let mut queue = VecDeque::new();
    let mut seed = |x: usize, y: usize| {
        let p = y * w + x;
        if !exterior[p] && img.rgba[p * 4 + 3] <= 16 {
            exterior[p] = true;
            queue.push_back((x, y));
        }
    };
    for x in 0..w {
        seed(x, 0);
        seed(x, h - 1);
    }
    for y in 0..h {
        seed(0, y);
        seed(w - 1, y);
    }
    while let Some((x, y)) = queue.pop_front() {
        for (nx, ny) in [
            (x.wrapping_sub(1), y),
            (x + 1, y),
            (x, y.wrapping_sub(1)),
            (x, y + 1),
        ] {
            if nx < w && ny < h {
                let p = ny * w + nx;
                if !exterior[p] && img.rgba[p * 4 + 3] <= 16 {
                    exterior[p] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
    }

    let mut fg_pixels = 0usize;
    let mut halo_pixels = 0usize;
    let mut seam_pixels = 0usize;
    let mut edge_deltas: Vec<f32> = Vec::new();

    for y in 0..h {
        for x in 0..w {
            let p = y * w + x;
            let idx = p * 4;
            let a = img.rgba[idx + 3];
            if a > 0 {
                fg_pixels += 1;
            }

            if a <= 16 {
                if !exterior[p] {
                    seam_pixels += 1;
                }
                continue;
            }

            // Semi-transparent fringe ring: 17 <= a <= 240
            if a > 240 {
                continue;
            }

            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut opaque_n = 0u32;

            let y0 = y.saturating_sub(2);
            let y1 = (y + 2).min(h - 1);
            let x0 = x.saturating_sub(2);
            let x1 = (x + 2).min(w - 1);
            for ny in y0..=y1 {
                for nx in x0..=x1 {
                    let nidx = (ny * w + nx) * 4;
                    if img.rgba[nidx + 3] >= 240 {
                        sum_r += img.rgba[nidx] as f32;
                        sum_g += img.rgba[nidx + 1] as f32;
                        sum_b += img.rgba[nidx + 2] as f32;
                        opaque_n += 1;
                    }
                }
            }

            if opaque_n == 0 {
                continue;
            }

            let fg_r = sum_r / opaque_n as f32;
            let fg_g = sum_g / opaque_n as f32;
            let fg_b = sum_b / opaque_n as f32;
            let pr = img.rgba[idx] as f32;
            let pg = img.rgba[idx + 1] as f32;
            let pb = img.rgba[idx + 2] as f32;

            let delta = (pr - fg_r)
                .abs()
                .max((pg - fg_g).abs())
                .max((pb - fg_b).abs());
            edge_deltas.push(delta);

            let p_luma = 0.299 * pr + 0.587 * pg + 0.114 * pb;
            let fg_luma = 0.299 * fg_r + 0.587 * fg_g + 0.114 * fg_b;

            let is_white_halo = (p_luma >= 232.0 && (p_luma - fg_luma) >= 25.0)
                || (delta >= 36.0 && (p_luma - fg_luma) >= 20.0);
            if is_white_halo {
                halo_pixels += 1;
            }
        }
    }

    let edge_samples = edge_deltas.len();
    let delta_p95 = if edge_deltas.is_empty() {
        0.0
    } else {
        edge_deltas.sort_by(|a, b| a.total_cmp(b));
        let idx = (((edge_deltas.len() as f32) * 0.95).floor() as usize).min(edge_deltas.len() - 1);
        edge_deltas[idx]
    };

    (fg_pixels, halo_pixels, edge_samples, delta_p95, seam_pixels)
}

// ============================================================================
// Gate 4: Mesh & UV Integrity + 2.5D Head-Turn Tear Bounds (Mandatory for Publish)
// ============================================================================

fn check_mesh_uv_and_head_turn(
    manifest: &LayerSemanticManifestV5,
    rig_doc_opt: Option<&SoulRigDocument>,
    budget: &QaGateBudget,
    tickets: &mut TicketAccumulator,
) -> (QaGateResult, Vec<HeadTurnSampleResult>) {
    let Some(doc) = rig_doc_opt else {
        let msg = "rig_doc is required to verify Mesh/UV integrity and 2.5D head-turn bounds before publishing".to_string();
        tickets.push(
            "__rig_document__",
            SemanticPart::Unknown,
            QaFailureCode::MissingRigDocument,
            msg.clone(),
            "build SoulRigDocument via auto_rig_from_layers and re-run QA gate",
            &[],
        );
        return (
            QaGateResult {
                category: QaGateCategory::MeshUvAndHeadTurn,
                name: "Mesh, UV & 2.5D Head-Turn Integrity".to_string(),
                severity: QaSeverity::Blocking,
                passed: false,
                measured: "missing rig_doc".to_string(),
                threshold: "valid rig_doc, UV in [0,1], 0 degenerate/flipped/self-intersecting tris, non-empty head-turn poses".to_string(),
                details: vec![msg],
            },
            Vec::new(),
        );
    };

    let mut violations = Vec::new();

    // 4.0 Validate IR document structure first.
    if let Err(err) = doc.validate() {
        let msg = format!("rig_doc IR validation failed: {err}");
        violations.push(msg.clone());
        tickets.push(
            "__rig_document__",
            SemanticPart::Unknown,
            QaFailureCode::NonFiniteGeometry,
            msg,
            "fix invalid IR indices/limits/bindings in SoulRigDocument",
            &[],
        );
    }

    // Require a non-empty head-turn pose set containing at least one non-zero turn angle.
    let has_nonzero_pose = budget
        .head_turn_sample_angles
        .iter()
        .any(|a| a[0].abs() > 1.0 || a[1].abs() > 1.0 || a[2].abs() > 1.0);
    if budget.head_turn_sample_angles.is_empty() || !has_nonzero_pose {
        let msg = "head_turn_sample_angles must include at least one non-zero yaw/pitch/roll angle pose".to_string();
        violations.push(msg.clone());
        tickets.push(
            "__rig_document__",
            SemanticPart::Unknown,
            QaFailureCode::HeadTurnTear,
            msg,
            "supply non-empty head_turn_sample_angles (e.g. Yaw ±30°, Pitch ±20°)",
            &[],
        );
    }

    let mut rest_winding_signs: HashMap<String, Vec<i8>> = HashMap::with_capacity(doc.meshes.len());

    let resolve_layer_id = |mesh: &ArtMesh| -> String {
        if let Some(l) = manifest
            .layers
            .iter()
            .find(|l| l.id == mesh.id || l.name == mesh.name)
        {
            return l.id.clone();
        }
        if let Some(l) = manifest.layers.iter().find(|l| l.semantic == mesh.semantic) {
            return l.id.clone();
        }
        mesh.id.clone()
    };

    // 4a. Static mesh & UV integrity checks.
    for mesh in &doc.meshes {
        let layer_id = resolve_layer_id(mesh);
        let vlen = mesh.positions.len();

        let mut non_finite_count = 0usize;
        let mut uv_oob_count = 0usize;
        let uv_lo = -budget.uv_tolerance;
        let uv_hi = 1.0 + budget.uv_tolerance;

        for p in &mesh.positions {
            if !p[0].is_finite() || !p[1].is_finite() {
                non_finite_count += 1;
            }
        }
        for uv in &mesh.uvs {
            if !uv[0].is_finite() || !uv[1].is_finite() {
                non_finite_count += 1;
            } else if uv[0] < uv_lo || uv[0] > uv_hi || uv[1] < uv_lo || uv[1] > uv_hi {
                uv_oob_count += 1;
            }
        }

        if non_finite_count > 0 {
            let msg = format!(
                "mesh '{}' has {} non-finite position/UV value(s)",
                mesh.id, non_finite_count
            );
            violations.push(msg.clone());
            tickets.push(
                layer_id.clone(),
                mesh.semantic,
                QaFailureCode::NonFiniteGeometry,
                msg,
                "rebuild triangle mesh with sanitized finite coordinates",
                &[],
            );
        }

        if uv_oob_count > 0 {
            let msg = format!(
                "mesh '{}' has {} UV coordinate(s) out of [0, 1] bounds",
                mesh.id, uv_oob_count
            );
            violations.push(msg.clone());
            tickets.push(
                layer_id.clone(),
                mesh.semantic,
                QaFailureCode::UvOutOfBounds,
                msg,
                "clamp or re-project mesh UVs inside [0.0, 1.0]",
                &[],
            );
        }

        let mut degenerate_count = 0usize;
        let mut pos_winding = 0usize;
        let mut neg_winding = 0usize;
        let mut tri_signs = Vec::with_capacity(mesh.indices.len() / 3);

        for tri in mesh.indices.chunks_exact(3) {
            let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if ia >= vlen || ib >= vlen || ic >= vlen {
                degenerate_count += 1;
                tri_signs.push(0);
                continue;
            }
            let a = mesh.positions[ia];
            let b = mesh.positions[ib];
            let c = mesh.positions[ic];
            let area2 = signed_double_area(a, b, c);
            if !area2.is_finite() || area2.abs() < budget.min_triangle_double_area {
                degenerate_count += 1;
                tri_signs.push(0);
            } else if area2 > 0.0 {
                pos_winding += 1;
                tri_signs.push(1);
            } else {
                neg_winding += 1;
                tri_signs.push(-1);
            }
        }

        if degenerate_count > 0 {
            let msg = format!(
                "mesh '{}' contains {} degenerate/zero-area triangle(s)",
                mesh.id, degenerate_count
            );
            violations.push(msg.clone());
            tickets.push(
                layer_id.clone(),
                mesh.semantic,
                QaFailureCode::DegenerateTriangle,
                msg,
                "retriangulate layer alpha contour and purge degenerate triangles",
                &[],
            );
        }

        if pos_winding > 0 && neg_winding > 0 {
            let flipped = pos_winding.min(neg_winding);
            let msg = format!(
                "mesh '{}' has inverted winding ({} positive vs {} negative triangles)",
                mesh.id, pos_winding, neg_winding
            );
            violations.push(msg.clone());
            tickets.push(
                layer_id.clone(),
                mesh.semantic,
                QaFailureCode::InvertedWinding,
                format!("{msg} ({flipped} inverted)"),
                "unify triangle winding orientation and regenerate mesh",
                &[],
            );
        }

        // Spatial-grid indexed edge self-intersection scan over ALL edges (no 600-edge cap!),
        // detecting both proper crossings AND collinear overlaps / mutual containment.
        let intersections = count_mesh_edge_self_intersections_spatial(&mesh.positions, &mesh.indices);
        if intersections > 0 {
            let msg = format!(
                "mesh '{}' has {} non-adjacent edge self-intersection/overlap(s)",
                mesh.id, intersections
            );
            violations.push(msg.clone());
            tickets.push(
                layer_id.clone(),
                mesh.semantic,
                QaFailureCode::MeshSelfIntersection,
                msg,
                "retriangulate non-overlapping Delaunay mesh for layer",
                &[],
            );
        }

        rest_winding_signs.insert(mesh.id.clone(), tri_signs);
    }

    // 4b. 2.5D Head-Turn Tear Bounds across sample Yaw/Pitch/Roll angles (e.g. ±30° / ±20°).
    // Check BOTH winding flips AND triangle collapse-to-zero-area on neutral and turned poses!
    let mut head_turn_checks = Vec::with_capacity(budget.head_turn_sample_angles.len());
    let base_params = doc.default_param_map();
    let neutral_frame = RigRuntime::evaluate_with_params(doc, &base_params, Vec::new());
    let mut neutral_winding_signs: HashMap<String, Vec<i8>> =
        HashMap::with_capacity(neutral_frame.meshes.len());
    for eval_mesh in &neutral_frame.meshes {
        let vlen = eval_mesh.positions.len();
        let mut signs = Vec::with_capacity(eval_mesh.indices.len() / 3);
        let mut neutral_collapsed = 0usize;
        let rest_opt = rest_winding_signs.get(&eval_mesh.mesh_id);

        for (ti, tri) in eval_mesh.indices.chunks_exact(3).enumerate() {
            let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if ia >= vlen || ib >= vlen || ic >= vlen {
                signs.push(0);
                continue;
            }
            let area2 = signed_double_area(
                eval_mesh.positions[ia],
                eval_mesh.positions[ib],
                eval_mesh.positions[ic],
            );
            if !area2.is_finite() || area2.abs() < budget.min_triangle_double_area {
                if rest_opt.and_then(|r| r.get(ti)).copied().unwrap_or(0) != 0 {
                    neutral_collapsed += 1;
                }
                signs.push(0);
            } else if area2 > 0.0 {
                signs.push(1);
            } else {
                signs.push(-1);
            }
        }
        let valid_rest = rest_opt
            .map(|r| r.iter().filter(|&&s| s != 0).count())
            .unwrap_or(0);
        if valid_rest > 0
            && (neutral_collapsed as f32 / valid_rest as f32) > budget.max_head_turn_flipped_ratio
        {
            let semantic = doc
                .mesh_by_id(&eval_mesh.mesh_id)
                .map(|m| m.semantic)
                .unwrap_or(SemanticPart::Unknown);
            let layer_id = doc
                .mesh_by_id(&eval_mesh.mesh_id)
                .map(resolve_layer_id)
                .unwrap_or_else(|| eval_mesh.mesh_id.clone());
            let msg = format!(
                "neutral pose collapse on mesh '{}': {neutral_collapsed}/{valid_rest} triangles flattened to zero area",
                eval_mesh.mesh_id
            );
            violations.push(msg.clone());
            tickets.push(
                layer_id,
                semantic,
                QaFailureCode::HeadTurnTear,
                msg,
                "fix neutral pose deformer/glue weights so triangles retain positive area",
                &[],
            );
        }
        neutral_winding_signs.insert(eval_mesh.mesh_id.clone(), signs);
    }

    for &[yaw, pitch, roll] in &budget.head_turn_sample_angles {
        let mut params = base_params.clone();
        params.insert(PARAM_ANGLE_X.to_string(), yaw);
        params.insert(PARAM_ANGLE_Y.to_string(), pitch);
        params.insert(PARAM_ANGLE_Z.to_string(), roll);

        let frame = RigRuntime::evaluate_with_params(doc, &params, Vec::new());
        let mut flipped_total = 0usize;
        let mut collapsed_total = 0usize;
        let mut non_finite_total = 0usize;
        let mut checked_meshes = 0usize;
        let mut pose_had_tear = false;

        for eval_mesh in &frame.meshes {
            if !eval_mesh.visible || eval_mesh.indices.len() < 3 {
                continue;
            }
            checked_meshes += 1;
            let Some(rest_signs) = neutral_winding_signs
                .get(&eval_mesh.mesh_id)
                .or_else(|| rest_winding_signs.get(&eval_mesh.mesh_id))
            else {
                continue;
            };
            let vlen = eval_mesh.positions.len();
            let mut mesh_non_finite = 0usize;
            for p in &eval_mesh.positions {
                if !p[0].is_finite() || !p[1].is_finite() {
                    mesh_non_finite += 1;
                }
            }
            non_finite_total += mesh_non_finite;

            let mut mesh_flipped = 0usize;
            let mut mesh_collapsed = 0usize;
            let mut valid_tris = 0usize;
            for (ti, tri) in eval_mesh.indices.chunks_exact(3).enumerate() {
                let Some(&rest_sign) = rest_signs.get(ti) else {
                    break;
                };
                if rest_sign == 0 {
                    continue;
                }
                let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if ia >= vlen || ib >= vlen || ic >= vlen {
                    continue;
                }
                valid_tris += 1;
                let area2 = signed_double_area(
                    eval_mesh.positions[ia],
                    eval_mesh.positions[ib],
                    eval_mesh.positions[ic],
                );
                if !area2.is_finite() {
                    mesh_non_finite += 1;
                } else if area2.abs() < budget.min_triangle_double_area {
                    // Triangle flattened/collapsed to zero area under head turn!
                    mesh_collapsed += 1;
                } else {
                    let cur_sign: i8 = if area2 > 0.0 { 1 } else { -1 };
                    if cur_sign != rest_sign {
                        mesh_flipped += 1;
                    }
                }
            }
            flipped_total += mesh_flipped;
            collapsed_total += mesh_collapsed;

            let bad_ratio = if valid_tris == 0 {
                0.0
            } else {
                (mesh_flipped + mesh_collapsed) as f32 / valid_tris as f32
            };
            if mesh_non_finite > 0 || bad_ratio > budget.max_head_turn_flipped_ratio {
                pose_had_tear = true;
                let semantic = doc
                    .mesh_by_id(&eval_mesh.mesh_id)
                    .map(|m| m.semantic)
                    .unwrap_or(SemanticPart::Unknown);
                let layer_id = doc
                    .mesh_by_id(&eval_mesh.mesh_id)
                    .map(resolve_layer_id)
                    .unwrap_or_else(|| eval_mesh.mesh_id.clone());
                let msg = format!(
                    "2.5D head-turn tear on mesh '{}' at yaw={yaw:.0} pitch={pitch:.0}: flipped={mesh_flipped}, collapsed={mesh_collapsed}/{valid_tris}, non_finite={mesh_non_finite}",
                    eval_mesh.mesh_id
                );
                violations.push(msg.clone());
                tickets.push(
                    layer_id,
                    semantic,
                    QaFailureCode::HeadTurnTear,
                    msg,
                    "clamp warp deformer displacement or refine mesh density for extreme head angles",
                    &[],
                );
            }
        }

        head_turn_checks.push(HeadTurnSampleResult {
            yaw_deg: yaw,
            pitch_deg: pitch,
            roll_deg: roll,
            checked_meshes,
            flipped_triangles: flipped_total,
            collapsed_triangles: collapsed_total,
            non_finite_vertices: non_finite_total,
            passed: !pose_had_tear && non_finite_total == 0,
        });
    }

    let gate = QaGateResult {
        category: QaGateCategory::MeshUvAndHeadTurn,
        name: "Mesh, UV & 2.5D Head-Turn Integrity".to_string(),
        severity: QaSeverity::Blocking,
        passed: violations.is_empty(),
        measured: format!(
            "{} mesh(es), {} angle pose(s), {} issue(s)",
            doc.meshes.len(),
            head_turn_checks.len(),
            violations.len()
        ),
        threshold: "valid rig_doc, UV in [0,1], 0 degenerate/inverted/self-intersecting tris, 0 head-turn tears/collapses"
            .to_string(),
        details: violations,
    };

    (gate, head_turn_checks)
}

#[inline]
fn signed_double_area(a: Point2, b: Point2, c: Point2) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Spatial-grid accelerated 2D edge self-intersection detector covering ALL unique edges of a mesh.
/// Detects both proper edge crossings AND collinear overlapping / mutually contained edges.
fn count_mesh_edge_self_intersections_spatial(positions: &[Point2], indices: &[u32]) -> usize {
    let mut edge_set: BTreeSet<(u32, u32)> = BTreeSet::new();
    let vlen = positions.len() as u32;
    for tri in indices.chunks_exact(3) {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        if a >= vlen || b >= vlen || c >= vlen {
            continue;
        }
        for (u, v) in [(a, b), (b, c), (c, a)] {
            if u != v {
                edge_set.insert(if u < v { (u, v) } else { (v, u) });
            }
        }
    }

    let edges: Vec<(u32, u32)> = edge_set.into_iter().collect();
    if edges.len() < 2 {
        return 0;
    }

    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut aabbs = Vec::with_capacity(edges.len());

    for &(u, v) in &edges {
        let p = positions[u as usize];
        let q = positions[v as usize];
        if !p[0].is_finite() || !p[1].is_finite() || !q[0].is_finite() || !q[1].is_finite() {
            aabbs.push([0.0; 4]);
            continue;
        }
        let bx0 = p[0].min(q[0]);
        let by0 = p[1].min(q[1]);
        let bx1 = p[0].max(q[0]);
        let by1 = p[1].max(q[1]);
        min_x = min_x.min(bx0);
        min_y = min_y.min(by0);
        max_x = max_x.max(bx1);
        max_y = max_y.max(by1);
        aabbs.push([bx0, by0, bx1, by1]);
    }

    let span_x = (max_x - min_x).max(1.0);
    let span_y = (max_y - min_y).max(1.0);
    let grid_dim = ((edges.len() as f32).sqrt().ceil() as i32).clamp(4, 64);
    let cell_w = span_x / grid_dim as f32;
    let cell_h = span_y / grid_dim as f32;

    let mut buckets: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (ei, aabb) in aabbs.iter().enumerate() {
        let cx0 = (((aabb[0] - min_x) / cell_w).floor() as i32).clamp(0, grid_dim - 1);
        let cy0 = (((aabb[1] - min_y) / cell_h).floor() as i32).clamp(0, grid_dim - 1);
        let cx1 = (((aabb[2] - min_x) / cell_w).floor() as i32).clamp(0, grid_dim - 1);
        let cy1 = (((aabb[3] - min_y) / cell_h).floor() as i32).clamp(0, grid_dim - 1);
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                buckets.entry((cx, cy)).or_default().push(ei);
            }
        }
    }

    let mut checked_pairs: HashSet<(usize, usize)> = HashSet::new();
    let mut hits = 0usize;

    for bucket in buckets.values() {
        if bucket.len() < 2 {
            continue;
        }
        for bi in 0..bucket.len() {
            let i = bucket[bi];
            let (u1, v1) = edges[i];
            let a1 = aabbs[i];
            let p1 = positions[u1 as usize];
            let p2 = positions[v1 as usize];
            for &j in &bucket[(bi + 1)..] {
                let pair = if i < j { (i, j) } else { (j, i) };
                if !checked_pairs.insert(pair) {
                    continue;
                }
                let (u2, v2) = edges[j];
                // Adjacent edges sharing a vertex: only flag if they are collinear and overlap!
                let shared_vertex = u1 == u2 || u1 == v2 || v1 == u2 || v1 == v2;
                let a2 = aabbs[j];
                if a1[2] < a2[0] - 1e-4
                    || a2[2] < a1[0] - 1e-4
                    || a1[3] < a2[1] - 1e-4
                    || a2[3] < a1[1] - 1e-4
                {
                    continue;
                }
                let q1 = positions[u2 as usize];
                let q2 = positions[v2 as usize];
                if shared_vertex {
                    if adjacent_edges_collinear_overlap(p1, p2, q1, q2, u1, v1, u2, v2) {
                        hits += 1;
                    }
                } else if segments_intersect_or_collinear_overlap(p1, p2, q1, q2) {
                    hits += 1;
                }
            }
        }
    }
    hits
}

fn adjacent_edges_collinear_overlap(
    p1: Point2,
    p2: Point2,
    q1: Point2,
    q2: Point2,
    u1: u32,
    v1: u32,
    u2: u32,
    v2: u32,
) -> bool {
    // Identify shared endpoint S and two other endpoints A, B.
    let (s, a, b) = if u1 == u2 {
        (p1, p2, q2)
    } else if u1 == v2 {
        (p1, p2, q1)
    } else if v1 == u2 {
        (p2, p1, q2)
    } else {
        (p2, p1, q1)
    };
    let va = [a[0] - s[0], a[1] - s[1]];
    let vb = [b[0] - s[0], b[1] - s[1]];
    let cross = (va[0] * vb[1] - va[1] * vb[0]).abs();
    let dot = va[0] * vb[0] + va[1] * vb[1];
    // Collinear AND pointing in the same direction (positive dot) means one overlaps the other!
    cross < 1e-3 && dot > 1e-3
}

fn segments_intersect_or_collinear_overlap(a: Point2, b: Point2, c: Point2, d: Point2) -> bool {
    let eps = 1e-4;
    let d1 = signed_double_area(c, d, a);
    let d2 = signed_double_area(c, d, b);
    let d3 = signed_double_area(a, b, c);
    let d4 = signed_double_area(a, b, d);

    // Proper crossing
    if ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
    {
        return true;
    }

    // Collinear overlap or endpoint-on-segment containment
    let on_seg = |p: Point2, q: Point2, r: Point2| -> bool {
        r[0] >= p[0].min(q[0]) - eps
            && r[0] <= p[0].max(q[0]) + eps
            && r[1] >= p[1].min(q[1]) - eps
            && r[1] <= p[1].max(q[1]) + eps
    };
    if d1.abs() <= eps && on_seg(c, d, a) {
        return true;
    }
    if d2.abs() <= eps && on_seg(c, d, b) {
        return true;
    }
    if d3.abs() <= eps && on_seg(a, b, c) {
        return true;
    }
    if d4.abs() <= eps && on_seg(a, b, d) {
        return true;
    }
    false
}

// ============================================================================
// Gate 5: Texture & VRAM Budget Gate (Real Decoded Dimensions & Accurate Attribution)
// ============================================================================

fn checked_mip_overhead(base_bytes: u64, include_mipmaps: bool) -> Option<u64> {
    if !include_mipmaps {
        return Some(0);
    }
    base_bytes.checked_add(2).map(|v| v / 3)
}

fn check_vram_budget(
    manifest: &LayerSemanticManifestV5,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    rig_doc_opt: Option<&SoulRigDocument>,
    budget: &QaGateBudget,
    layer_metrics: &mut [LayerQaMetrics],
    tickets: &mut TicketAccumulator,
) -> (QaGateResult, VramBudgetBreakdown) {
    let vp_mult = budget.dual_viewport_multiplier.max(1) as u64;
    let mut layer_tex_base_bytes: u64 = 0;
    let mut overflowed_arithmetic = false;
    let mut per_layer_vram: Vec<(String, SemanticPart, u64)> = Vec::new();
    let mut details = Vec::new();

    for spec in &manifest.layers {
        let (w, h) = if let Some(img) = layers_rgba.get(&spec.id) {
            (img.width as u64, img.height as u64)
        } else {
            let bw = ((spec.bbox[2] as i64) - (spec.bbox[0] as i64)).max(0) as u64;
            let bh = ((spec.bbox[3] as i64) - (spec.bbox[1] as i64)).max(0) as u64;
            (bw, bh)
        };

        let base_opt = w
            .checked_mul(h)
            .and_then(|px| px.checked_mul(4))
            .and_then(|b| b.checked_mul(vp_mult));
        let Some(base_bytes) = base_opt else {
            overflowed_arithmetic = true;
            continue;
        };
        let Some(mip_extra) = checked_mip_overhead(base_bytes, budget.include_mipmaps) else {
            overflowed_arithmetic = true;
            continue;
        };
        let Some(layer_total) = base_bytes.checked_add(mip_extra) else {
            overflowed_arithmetic = true;
            continue;
        };

        if let Some(acc) = layer_tex_base_bytes.checked_add(base_bytes) {
            layer_tex_base_bytes = acc;
        } else {
            overflowed_arithmetic = true;
        }
        per_layer_vram.push((spec.id.clone(), spec.semantic, layer_total));

        if let Some(m) = layer_metrics.iter_mut().find(|m| m.layer_id == spec.id) {
            m.estimated_vram_bytes = layer_total;
        }
    }

    // Verify REAL PNG header decoded dimensions for Rig textures (catching IR dimension spoofing).
    let mut rig_tex_base_bytes: u64 = 0;
    let mut per_rig_tex_vram: Vec<(String, u64)> = Vec::new();
    let mut dim_mismatch_detected = false;

    if let Some(doc) = rig_doc_opt {
        for tex in &doc.textures {
            let (real_w, real_h) = if !tex.png_bytes.is_empty() {
                match ImageReader::new(Cursor::new(&tex.png_bytes))
                    .with_guessed_format()
                    .and_then(|r| r.into_dimensions().map_err(std::io::Error::other))
                {
                    Ok((dw, dh)) => {
                        if dw != tex.width || dh != tex.height {
                            dim_mismatch_detected = true;
                            let msg = format!(
                                "rig texture '{}' declared {}x{} but PNG header decodes to {}x{}",
                                tex.id, tex.width, tex.height, dw, dh
                            );
                            details.push(msg.clone());
                            tickets.push(
                                format!("rig_texture:{}", tex.id),
                                SemanticPart::Unknown,
                                QaFailureCode::TextureDimensionMismatch,
                                msg,
                                "re-sync TextureAsset width/height with actual PNG dimensions",
                                &[],
                            );
                        }
                        (dw as u64, dh as u64)
                    }
                    Err(err) => {
                        dim_mismatch_detected = true;
                        let msg = format!(
                            "rig texture '{}' PNG header unreadable: {err}",
                            tex.id
                        );
                        details.push(msg.clone());
                        tickets.push(
                            format!("rig_texture:{}", tex.id),
                            SemanticPart::Unknown,
                            QaFailureCode::TextureDimensionMismatch,
                            msg,
                            "re-encode valid PNG bytes for rig texture",
                            &[],
                        );
                        (tex.width as u64, tex.height as u64)
                    }
                }
            } else {
                (tex.width as u64, tex.height as u64)
            };

            let base_opt = real_w
                .checked_mul(real_h)
                .and_then(|px| px.checked_mul(4))
                .and_then(|b| b.checked_mul(vp_mult));
            let Some(base_bytes) = base_opt else {
                overflowed_arithmetic = true;
                continue;
            };
            let Some(mip) = checked_mip_overhead(base_bytes, budget.include_mipmaps) else {
                overflowed_arithmetic = true;
                continue;
            };
            let Some(total_tex) = base_bytes.checked_add(mip) else {
                overflowed_arithmetic = true;
                continue;
            };
            if let Some(acc) = rig_tex_base_bytes.checked_add(base_bytes) {
                rig_tex_base_bytes = acc;
            } else {
                overflowed_arithmetic = true;
            }
            per_rig_tex_vram.push((tex.id.clone(), total_tex));
        }
    }

    let rig_textures_dominate = rig_tex_base_bytes > layer_tex_base_bytes;
    let texture_rgba_bytes = layer_tex_base_bytes.max(rig_tex_base_bytes);
    let mipmap_bytes = match checked_mip_overhead(texture_rgba_bytes, budget.include_mipmaps) {
        Some(v) => v,
        None => {
            overflowed_arithmetic = true;
            u64::MAX
        }
    };

    let fbos = budget.fbo_count.max(1) as u64;
    let fbo_color_bytes = (manifest.canvas_width as u64)
        .checked_mul(manifest.canvas_height as u64)
        .and_then(|px| px.checked_mul(4))
        .and_then(|b| b.checked_mul(fbos))
        .and_then(|b| b.checked_mul(vp_mult))
        .unwrap_or_else(|| {
            overflowed_arithmetic = true;
            u64::MAX
        });
    let alpha_mask_fbo_bytes = (manifest.canvas_width as u64)
        .checked_mul(manifest.canvas_height as u64)
        .and_then(|b| b.checked_mul(fbos))
        .and_then(|b| b.checked_mul(vp_mult))
        .unwrap_or_else(|| {
            overflowed_arithmetic = true;
            u64::MAX
        });

    let total_estimated_bytes = texture_rgba_bytes
        .checked_add(mipmap_bytes)
        .and_then(|v| v.checked_add(fbo_color_bytes))
        .and_then(|v| v.checked_add(alpha_mask_fbo_bytes))
        .unwrap_or_else(|| {
            overflowed_arithmetic = true;
            u64::MAX
        });

    let within_budget = !overflowed_arithmetic && total_estimated_bytes <= budget.max_vram_bytes;

    if !within_budget {
        let msg = format!(
            "estimated VRAM {:.2} MiB ({} B) exceeds budget {:.2} MiB ({} B)",
            total_estimated_bytes as f64 / (1024.0 * 1024.0),
            total_estimated_bytes,
            budget.max_vram_bytes as f64 / (1024.0 * 1024.0),
            budget.max_vram_bytes
        );
        details.push(msg.clone());

        let fbo_total = fbo_color_bytes.saturating_add(alpha_mask_fbo_bytes);
        let tex_total = texture_rgba_bytes.saturating_add(mipmap_bytes);

        if fbo_total >= budget.max_vram_bytes || fbo_total > tex_total {
            // Whole-model / FBO dominated overflow -> emit whole-model budget ticket, NOT random layers.
            tickets.push(
                MODEL_VRAM_TICKET_ID,
                SemanticPart::Unknown,
                QaFailureCode::VramBudgetExceeded,
                format!(
                    "{msg}; offscreen FBO + alpha-mask buffers ({:.2} MiB) dominate VRAM usage",
                    fbo_total as f64 / (1024.0 * 1024.0)
                ),
                "reduce canvas resolution, FBO count, or viewport multiplier to fit VRAM budget",
                &[],
            );
        } else if rig_textures_dominate {
            // Extra Rig textures dominate -> attribute directly to heaviest rig textures.
            per_rig_tex_vram.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            let overflow = total_estimated_bytes.saturating_sub(budget.max_vram_bytes);
            let mut acc = 0u64;
            for (tex_id, bytes) in per_rig_tex_vram {
                if bytes == 0 {
                    continue;
                }
                tickets.push(
                    format!("rig_texture:{tex_id}"),
                    SemanticPart::Unknown,
                    QaFailureCode::VramBudgetExceeded,
                    format!(
                        "{msg}; rig texture '{tex_id}' uses {:.2} MiB",
                        bytes as f64 / (1024.0 * 1024.0)
                    ),
                    "downscale or crop rig texture to fit VRAM budget",
                    &[],
                );
                acc = acc.saturating_add(bytes / 2);
                if acc >= overflow {
                    break;
                }
            }
        } else {
            // Layer textures dominate -> attribute to heaviest manifest layers, plus whole-model summary if needed.
            per_layer_vram.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
            let overflow = total_estimated_bytes.saturating_sub(budget.max_vram_bytes);
            let mut acc = 0u64;
            for (layer_id, semantic, bytes) in per_layer_vram {
                if bytes == 0 {
                    continue;
                }
                tickets.push(
                    layer_id.clone(),
                    semantic,
                    QaFailureCode::VramBudgetExceeded,
                    format!(
                        "{msg}; layer '{layer_id}' uses {:.2} MiB",
                        bytes as f64 / (1024.0 * 1024.0)
                    ),
                    "tight-crop layer bbox or downscale texture resolution to fit VRAM budget",
                    &[],
                );
                acc = acc.saturating_add(bytes / 2);
                if acc >= overflow {
                    break;
                }
            }
            if acc < overflow {
                tickets.push(
                    MODEL_VRAM_TICKET_ID,
                    SemanticPart::Unknown,
                    QaFailureCode::VramBudgetExceeded,
                    format!("{msg}; combined model textures and FBOs exceed budget"),
                    "lower overall model canvas resolution or texture budget tier",
                    &[],
                );
            }
        }
    }

    let breakdown = VramBudgetBreakdown {
        texture_rgba_bytes,
        mipmap_bytes,
        fbo_color_bytes,
        alpha_mask_fbo_bytes,
        total_estimated_bytes,
        budget_limit_bytes: budget.max_vram_bytes,
        within_budget,
    };

    let gate = QaGateResult {
        category: QaGateCategory::VramBudget,
        name: "Texture & VRAM Budget".to_string(),
        severity: QaSeverity::Blocking,
        passed: within_budget && !dim_mismatch_detected,
        measured: format!(
            "{:.2} MiB (tex={:.2}, mip={:.2}, fbo={:.2}, mask={:.2})",
            total_estimated_bytes as f64 / (1024.0 * 1024.0),
            texture_rgba_bytes as f64 / (1024.0 * 1024.0),
            mipmap_bytes as f64 / (1024.0 * 1024.0),
            fbo_color_bytes as f64 / (1024.0 * 1024.0),
            alpha_mask_fbo_bytes as f64 / (1024.0 * 1024.0),
        ),
        threshold: format!(
            "<= {:.2} MiB & decoded texture dims match IR",
            budget.max_vram_bytes as f64 / (1024.0 * 1024.0)
        ),
        details,
    };

    (gate, breakdown)
}
