//! Wave 10-A: Industrial Dual-Engine Live2D Semantic Decomposer & Versioned Manifest (`soulrig.manifest.v5`).
//!
//! Hardened per Wave 10 R1 Red-Team Audit (P1 #6, #7, #9, #14 & P2 #1-#4):
//! - Incremental streaming FIPS 180-4 SHA-256 (`Sha256Hasher`) with zero whole-buffer copy;
//! - Versioned semantic layer manifest (`LayerSemanticManifestV5`, `LayerSpecV5`) with source-to-canvas transform;
//! - Unified `DecomposerBackend` trait with bounded retry/timeout/cancellation and retryable/fatal error classification;
//! - `NanoBanana3Backend`: full batch-integrity & lock-region verification inside retry loop, non-fakeable NCC
//!   alignment (insufficient overlap returns unverifiable instead of 1.0), explicit inpaint-region validation,
//!   alpha fringe cleanup, and targeted single-layer repair re-runs;
//! - `SeeThroughLocalBackend`: local offline fallback targeting the 23-layer anime contract, preserving PSD layer
//!   attributes during repair and rejecting unsupported repair codes cleanly;
//! - `DecomposerOrchestrator`: atomic repair-target whitelist validation, orchestrator-owned SHA-256 & revision
//!   advancement, hard 2-round repair cap, and last-valid-snapshot preservation on repair/rebuild failures.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use chrono::Utc;
use image::{ImageReader, RgbaImage};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::autorig::{AutoRigOptions, auto_rig_from_layers};
use crate::decompose::{
    AnimeFaceLandmarks, CloudInpaintSet, DecomposeMode, DecomposeOptions,
    MAX_DECOMPOSE_INPUT_DIM, MAX_DECOMPOSE_INPUT_PIXELS, MIN_CLOUD_ALIGN_NCC,
    decompose_image_with_inpaint, prepare_standardized_source,
};
use crate::ir::{BlendMode, BodySide, SemanticPart, SoulRigDocument};
use crate::plugins::RigPluginHost;
use crate::psd::{PsdDocument, PsdLayer, psd_key_from_blend_mode, read_psd, write_psd};
use crate::qa_gate::{
    QaFailureCode, QaGateBudget, QaGateReport, RgbaLayerData, run_qa_gates,
};
use crate::semantic::classify_layers;
use crate::{Result, RigError};

pub const MANIFEST_V5_SCHEMA: &str = "soulrig.manifest.v5";
pub const DEFAULT_COLOR_SPACE: &str = "sRGB";
/// Hard RFC limit on automatic targeted repair rounds before escalating to manual review.
pub const MAX_AUTO_REPAIR_ROUNDS: u32 = 2;
/// Hard ceiling on per-batch retry attempts to prevent runaway retry loops.
pub const MAX_ALLOWED_BATCH_RETRIES: u32 = 5;

/// Standard 23-layer anime decomposition contract targeted by `SeeThroughLocalBackend`.
pub const SEETHROUGH_23_LAYER_CONTRACT: &[(&str, SemanticPart, BodySide, i32)] = &[
    ("hair_back_center", SemanticPart::HairBackCenter, BodySide::Center, 10),
    ("hair_back_left", SemanticPart::HairBackLeft, BodySide::Left, 12),
    ("hair_back_right", SemanticPart::HairBackRight, BodySide::Right, 14),
    ("body", SemanticPart::Body, BodySide::Center, 20),
    ("arm_left", SemanticPart::ArmUpperLeft, BodySide::Left, 22),
    ("arm_right", SemanticPart::ArmUpperRight, BodySide::Right, 24),
    ("neck", SemanticPart::Neck, BodySide::Center, 30),
    ("ear_left", SemanticPart::EarLeft, BodySide::Left, 34),
    ("ear_right", SemanticPart::EarRight, BodySide::Right, 35),
    ("face", SemanticPart::Face, BodySide::Center, 40),
    ("blush", SemanticPart::Blush, BodySide::Center, 42),
    ("nose", SemanticPart::Nose, BodySide::Center, 44),
    ("mouth_interior", SemanticPart::MouthInterior, BodySide::Center, 46),
    ("teeth", SemanticPart::Teeth, BodySide::Center, 47),
    ("tongue", SemanticPart::Tongue, BodySide::Center, 48),
    ("mouth_lip", SemanticPart::MouthLip, BodySide::Center, 50),
    ("eye_white_left", SemanticPart::EyeWhiteLeft, BodySide::Left, 52),
    ("eye_white_right", SemanticPart::EyeWhiteRight, BodySide::Right, 53),
    ("eye_iris_left", SemanticPart::EyeIrisLeft, BodySide::Left, 56),
    ("eye_iris_right", SemanticPart::EyeIrisRight, BodySide::Right, 57),
    ("eye_lash_left", SemanticPart::EyeLashLeft, BodySide::Left, 60),
    ("eye_lash_right", SemanticPart::EyeLashRight, BodySide::Right, 61),
    ("hair_front", SemanticPart::HairFront, BodySide::Center, 75),
];

// ============================================================================
// Incremental Streaming FIPS 180-4 SHA-256 (zero external crate dependencies)
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Streaming FIPS 180-4 SHA-256 hasher using constant O(1) memory (never clones input buffers).
#[derive(Debug, Clone)]
pub struct Sha256Hasher {
    state: [u32; 8],
    block: [u8; 64],
    block_len: usize,
    total_len: u64,
}

impl Default for Sha256Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256Hasher {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0u8; 64],
            block_len: 0,
            total_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total_len = self.total_len.wrapping_add(data.len() as u64);

        if self.block_len > 0 {
            let take = (64 - self.block_len).min(data.len());
            self.block[self.block_len..self.block_len + take].copy_from_slice(&data[..take]);
            self.block_len += take;
            data = &data[take..];
            if self.block_len == 64 {
                let blk = self.block;
                Self::compress(&mut self.state, &blk);
                self.block_len = 0;
            }
        }

        let mut chunks = data.chunks_exact(64);
        for chunk in &mut chunks {
            let mut blk = [0u8; 64];
            blk.copy_from_slice(chunk);
            Self::compress(&mut self.state, &blk);
        }

        let rem = chunks.remainder();
        if !rem.is_empty() {
            self.block[..rem.len()].copy_from_slice(rem);
            self.block_len = rem.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let bit_len = self.total_len.wrapping_mul(8);
        self.block[self.block_len] = 0x80;
        self.block_len += 1;

        if self.block_len > 56 {
            self.block[self.block_len..64].fill(0);
            let blk = self.block;
            Self::compress(&mut self.state, &blk);
            self.block.fill(0);
        } else {
            self.block[self.block_len..56].fill(0);
        }
        self.block[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let blk = self.block;
        Self::compress(&mut self.state, &blk);

        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        bytes_to_hex(&self.finalize())
    }

    fn compress(h: &mut [u32; 8], chunk: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

/// Compute deterministic SHA-256 digest (FIPS 180-4) using O(1) memory streaming hasher.
pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256Hasher::new();
    hasher.update(data);
    hasher.finalize()
}

/// Compute lowercase hex-encoded SHA-256 digest.
pub fn sha256_hex(data: &[u8]) -> String {
    bytes_to_hex(&sha256_bytes(data))
}

// ============================================================================
// Versioned Semantic Manifest (`soulrig.manifest.v5`)
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceCanvasTransform {
    pub source_width: u32,
    pub source_height: u32,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub scale_x: f32,
    pub scale_y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BackendProvenance {
    pub backend_id: String,
    pub model_version: String,
    pub device: String,
    pub mode: String,
    #[serde(default)]
    pub batch_count: usize,
    #[serde(default)]
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FaceAnchorSetV5 {
    pub left_eye_center: [f32; 2],
    pub right_eye_center: [f32; 2],
    pub left_eye_box: [f32; 4],
    pub right_eye_box: [f32; 4],
    pub mouth_center: [f32; 2],
    pub mouth_width: f32,
}

impl FaceAnchorSetV5 {
    pub fn from_landmarks(lm: &AnimeFaceLandmarks) -> Self {
        Self {
            left_eye_center: lm.left_pupil,
            right_eye_center: lm.right_pupil,
            left_eye_box: lm.left_eye_box,
            right_eye_box: lm.right_eye_box,
            mouth_center: lm.mouth_center,
            mouth_width: lm.mouth_width,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LayerSpecV5 {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub semantic: SemanticPart,
    pub side: BodySide,
    pub z_order: i32,
    /// `[left, top, right, bottom]` in standardized canvas pixel coordinates.
    pub bbox: [i32; 4],
    pub pixel_sha256: String,
    /// Ratio of non-transparent pixels (`alpha > 0`) relative to layer bounding area `[0.0..=1.0]`.
    pub alpha_coverage: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask_target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_anchor: Option<[f32; 2]>,
    #[serde(default)]
    pub occlusion_inpainted: bool,
    /// Explicit canvas region where occlusion inpainting was performed (required to claim inpainted verification).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inpaint_region_bbox: Option<[i32; 4]>,
    #[serde(default = "default_confidence")]
    pub confidence: f32,
    #[serde(default)]
    pub batch_group: String,
    #[serde(default = "default_one_f32")]
    pub alignment_ncc: f32,
    #[serde(default)]
    pub alignment_offset: [f32; 2],
    #[serde(default)]
    pub fringe_cleaned_ratio: f32,
    #[serde(default = "default_revision")]
    pub revision: u32,
    /// Explicit layer IDs that must render behind this layer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occlusion_behind: Vec<String>,
}

fn default_confidence() -> f32 {
    1.0
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_revision() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LayerRepairRecord {
    pub round: u32,
    pub layer_id: String,
    pub failure_codes: Vec<QaFailureCode>,
    pub repair_prompt: String,
    pub previous_sha256: String,
    pub new_sha256: String,
    pub previous_revision: u32,
    pub new_revision: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LayerSemanticManifestV5 {
    pub schema: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub color_space: String,
    pub source_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_transform: Option<SourceCanvasTransform>,
    pub backend: BackendProvenance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face_anchors: Option<FaceAnchorSetV5>,
    pub layers: Vec<LayerSpecV5>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repair_history: Vec<LayerRepairRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl LayerSemanticManifestV5 {
    pub fn validate(&self) -> Result<()> {
        if self.schema != MANIFEST_V5_SCHEMA {
            return Err(RigError::Container(format!(
                "unsupported manifest schema '{}', expected '{}'",
                self.schema, MANIFEST_V5_SCHEMA
            )));
        }
        if self.canvas_width == 0
            || self.canvas_height == 0
            || self.canvas_width > MAX_DECOMPOSE_INPUT_DIM
            || self.canvas_height > MAX_DECOMPOSE_INPUT_DIM
        {
            return Err(RigError::Container(format!(
                "invalid manifest canvas dimensions {}x{}",
                self.canvas_width, self.canvas_height
            )));
        }
        if !is_valid_sha256_hex(&self.source_sha256) {
            return Err(RigError::Container(
                "manifest source_sha256 must be a 64-char lowercase hex digest".into(),
            ));
        }
        let mut seen = HashSet::with_capacity(self.layers.len());
        for layer in &self.layers {
            if layer.id.is_empty() {
                return Err(RigError::Container("manifest layer has empty id".into()));
            }
            if !seen.insert(layer.id.as_str()) {
                return Err(RigError::Container(format!(
                    "duplicate manifest layer id '{}'",
                    layer.id
                )));
            }
            if !is_valid_sha256_hex(&layer.pixel_sha256) {
                return Err(RigError::Container(format!(
                    "layer '{}' pixel_sha256 must be a 64-char lowercase hex digest",
                    layer.id
                )));
            }
            if !layer.alpha_coverage.is_finite()
                || layer.alpha_coverage < 0.0
                || layer.alpha_coverage > 1.0
            {
                return Err(RigError::Container(format!(
                    "layer '{}' has invalid alpha_coverage {}",
                    layer.id, layer.alpha_coverage
                )));
            }
            if layer.bbox[2] <= layer.bbox[0] || layer.bbox[3] <= layer.bbox[1] {
                return Err(RigError::Container(format!(
                    "layer '{}' has degenerate bbox {:?}",
                    layer.id, layer.bbox
                )));
            }
        }
        Ok(())
    }

    pub fn layer_by_id(&self, id: &str) -> Option<&LayerSpecV5> {
        self.layers.iter().find(|l| l.id == id)
    }

    pub fn layer_by_id_mut(&mut self, id: &str) -> Option<&mut LayerSpecV5> {
        self.layers.iter_mut().find(|l| l.id == id)
    }
}

pub fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

// ============================================================================
// Job Lifecycle & Provider Error Classification
// ============================================================================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DecomposeJobStatus {
    Queued,
    PlanningBatches,
    RunningPrimary,
    RunningFallback,
    RunningQaGate,
    RepairingLayers {
        round: u32,
        target_layers: Vec<String>,
    },
    Completed {
        publishable: bool,
    },
    ManualReviewRequired {
        reason: String,
    },
    Failed {
        error: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendPolicy {
    /// Try primary (Nano Banana 3) first; fall back to local See-Through on provider failure.
    CloudFirstWithFallback,
    /// Require primary cloud backend; fail without falling back.
    CloudOnly,
    /// Strictly offline mode using local See-Through backend only.
    LocalOfflineOnly,
}

impl Default for BackendPolicy {
    fn default() -> Self {
        Self::CloudFirstWithFallback
    }
}

#[derive(Debug, Clone, Error, PartialEq)]
pub enum DecomposerError {
    #[error("provider timeout in batch '{batch}': {message}")]
    Timeout { batch: String, message: String },

    #[error("provider rate limited (retry after {retry_after_ms}ms): {message}")]
    RateLimited {
        retry_after_ms: u64,
        message: String,
    },

    #[error("transient provider network error: {0}")]
    TransientNetwork(String),

    #[error("incomplete batch output for '{batch}': missing {missing:?}")]
    IncompleteBatchOutput {
        batch: String,
        missing: Vec<String>,
    },

    #[error("low pixel alignment confidence for layer '{layer_id}': ncc={ncc:.3} < min={min_required:.3}")]
    LowAlignmentConfidence {
        layer_id: String,
        ncc: f32,
        min_required: f32,
    },

    #[error("provider authentication failed: {0}")]
    AuthenticationFailed(String),

    #[error("provider content policy rejected request: {0}")]
    ContentPolicyRejected(String),

    #[error("invalid decomposer input: {0}")]
    InvalidInput(String),

    #[error("unsupported canvas geometry: {0}")]
    UnsupportedCanvas(String),

    #[error("backend unavailable: {0}")]
    BackendUnavailable(String),

    #[error("operation cancelled: {0}")]
    Cancelled(String),

    #[error("internal decomposer error: {0}")]
    Internal(String),
}

impl DecomposerError {
    /// True if the caller may retry the same backend operation with bounded attempts.
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            Self::Timeout { .. }
                | Self::RateLimited { .. }
                | Self::TransientNetwork(_)
                | Self::IncompleteBatchOutput { .. }
                | Self::LowAlignmentConfidence { .. }
        )
    }

    /// True if a `CloudFirstWithFallback` policy should fall back to local offline decomposition.
    pub fn should_fallback_to_local(&self) -> bool {
        !matches!(
            self,
            Self::InvalidInput(_) | Self::UnsupportedCanvas(_) | Self::Cancelled(_)
        )
    }
}

// ============================================================================
// Unified Decomposer Backend Trait & Data Transfer Contracts
// ============================================================================

#[derive(Debug, Clone)]
pub struct DecomposeBackendRequest {
    pub project_name: String,
    pub source_rgba: RgbaImage,
    pub source_png_bytes: Vec<u8>,
    pub source_sha256: String,
    pub color_space: String,
    pub landmarks: AnimeFaceLandmarks,
    pub user_prompt_hint: Option<String>,
    pub occlusion_constraints: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct DecomposedLayerOutput {
    pub spec: LayerSpecV5,
    pub rgba: RgbaLayerData,
    pub blend_mode: BlendMode,
    pub opacity: u8,
    pub visible: bool,
    pub clipping: bool,
    pub folder_path: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DecomposedLayerSet {
    pub provenance: BackendProvenance,
    pub layers: Vec<DecomposedLayerOutput>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LayerRepairTarget {
    pub layer_id: String,
    pub semantic: SemanticPart,
    pub side: BodySide,
    pub failure_codes: Vec<QaFailureCode>,
    pub repair_prompt: String,
    pub current_spec: LayerSpecV5,
    pub current_rgba: RgbaLayerData,
    pub blend_mode: BlendMode,
    pub opacity: u8,
    pub visible: bool,
    pub clipping: bool,
    pub folder_path: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LayerRepairRequest {
    pub source_rgba: RgbaImage,
    pub source_sha256: String,
    pub landmarks: AnimeFaceLandmarks,
    pub targets: Vec<LayerRepairTarget>,
    pub round: u32,
}

/// Unified dual-engine backend trait implemented by `NanoBanana3Backend` and `SeeThroughLocalBackend`.
pub trait DecomposerBackend: Send + Sync {
    fn backend_id(&self) -> &'static str;
    fn model_version(&self) -> &str;
    fn is_offline_capable(&self) -> bool;

    fn decompose_full(
        &self,
        req: &DecomposeBackendRequest,
    ) -> std::result::Result<DecomposedLayerSet, DecomposerError>;

    fn repair_layers(
        &self,
        req: &LayerRepairRequest,
    ) -> std::result::Result<Vec<DecomposedLayerOutput>, DecomposerError>;
}

// ============================================================================
// Nano Banana 3 Structured Cloud Batch Backend
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NanoBananaBatchGroup {
    BaseHead,
    Eyes,
    Mouth,
    HairFrontSide,
    HairBack,
    TorsoLimbsAccessories,
}

impl NanoBananaBatchGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BaseHead => "base_head",
            Self::Eyes => "eyes",
            Self::Mouth => "mouth",
            Self::HairFrontSide => "hair_front_side",
            Self::HairBack => "hair_back",
            Self::TorsoLimbsAccessories => "torso_limbs_accessories",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NanoBananaBatchPlan {
    pub group: NanoBananaBatchGroup,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub lock_bbox: [f32; 4],
    pub expected_layer_ids: Vec<String>,
    pub prompt: String,
    pub occlusion_inpaint_required: bool,
}

#[derive(Debug, Clone)]
pub struct NanoBananaLayerPayload {
    pub id: String,
    pub name: String,
    pub semantic: SemanticPart,
    pub side: BodySide,
    pub z_order: i32,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub mask_target: Option<String>,
    pub required_anchor: Option<[f32; 2]>,
    pub occlusion_inpainted: bool,
    /// Explicit canvas region where occlusion inpainting occurred (`[left, top, right, bottom]`).
    pub inpaint_region_bbox: Option<[i32; 4]>,
    pub confidence: f32,
    pub blend_mode: BlendMode,
    pub clipping: bool,
    pub folder_path: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct NanoBananaBatchResponse {
    pub group: NanoBananaBatchGroup,
    pub layers: Vec<NanoBananaLayerPayload>,
    pub warnings: Vec<String>,
}

/// Injectable transport trait for Nano Banana 3 API calls.
/// Production Creative Studio injects an authenticated HTTP client; unit tests inject a deterministic mock.
pub trait NanoBananaTransport: Send + Sync {
    fn execute_batch(
        &self,
        source_rgba: &RgbaImage,
        source_sha256: &str,
        plan: &NanoBananaBatchPlan,
    ) -> std::result::Result<NanoBananaBatchResponse, DecomposerError>;

    fn execute_layer_repair(
        &self,
        source_rgba: &RgbaImage,
        source_sha256: &str,
        target: &LayerRepairTarget,
        round: u32,
    ) -> std::result::Result<NanoBananaLayerPayload, DecomposerError>;
}

#[derive(Debug, Clone)]
pub struct NanoBanana3Config {
    pub model_version: String,
    pub min_alignment_ncc: f32,
    pub max_batch_retries: u32,
    pub enable_fringe_cleanup: bool,
    /// Total time budget across all batches & retries (default 120s).
    pub total_timeout_ms: u64,
    /// Base backoff delay between transient retries in ms (clamped <= 2000ms; 0 for fast unit tests).
    pub retry_backoff_ms: u64,
    /// Optional cooperative cancellation flag checked before every attempt and retry.
    pub cancelled: Option<Arc<AtomicBool>>,
}

impl Default for NanoBanana3Config {
    fn default() -> Self {
        Self {
            model_version: "nano-banana-3-industrial-v5".to_string(),
            min_alignment_ncc: MIN_CLOUD_ALIGN_NCC,
            max_batch_retries: 2,
            enable_fringe_cleanup: true,
            total_timeout_ms: 120_000,
            retry_backoff_ms: 0,
            cancelled: None,
        }
    }
}

pub struct NanoBanana3Backend<T: NanoBananaTransport> {
    transport: T,
    config: NanoBanana3Config,
}

impl<T: NanoBananaTransport> NanoBanana3Backend<T> {
    pub fn new(transport: T, config: NanoBanana3Config) -> Self {
        Self { transport, config }
    }

    fn check_budget(&self, started: Instant, batch_name: &str) -> std::result::Result<(), DecomposerError> {
        if let Some(flag) = &self.config.cancelled {
            if flag.load(Ordering::SeqCst) {
                return Err(DecomposerError::Cancelled(format!(
                    "cancelled during batch '{batch_name}'"
                )));
            }
        }
        let max_ms = self.config.total_timeout_ms.max(100);
        if started.elapsed() > Duration::from_millis(max_ms) {
            return Err(DecomposerError::Timeout {
                batch: batch_name.to_string(),
                message: format!("exceeded total batch time budget {max_ms}ms"),
            });
        }
        Ok(())
    }

    fn effective_max_retries(&self) -> u32 {
        self.config.max_batch_retries.min(MAX_ALLOWED_BATCH_RETRIES)
    }

    fn maybe_backoff(&self, attempt: u32, err: &DecomposerError) {
        let base = self.config.retry_backoff_ms.min(2_000);
        if base == 0 {
            return;
        }
        let hint_ms = match err {
            DecomposerError::RateLimited { retry_after_ms, .. } => (*retry_after_ms).min(2_000),
            _ => base.saturating_mul(1u64 << attempt.min(3)).min(2_000),
        };
        if hint_ms > 0 {
            std::thread::sleep(Duration::from_millis(hint_ms));
        }
    }

    /// Build deterministic semantic batch plans locked to the source canvas coordinate frame.
    pub fn plan_semantic_batches(&self, req: &DecomposeBackendRequest) -> Vec<NanoBananaBatchPlan> {
        let cw = req.source_rgba.width();
        let ch = req.source_rgba.height();
        let lm = &req.landmarks;
        let hint = req
            .user_prompt_hint
            .as_deref()
            .unwrap_or("anime Live2D clean layer separation");
        let full_canvas = [0.0, 0.0, cw as f32, ch as f32];
        let eyes_box = [
            lm.right_eye_box[0].min(lm.left_eye_box[0]),
            lm.right_eye_box[1].min(lm.left_eye_box[1]),
            lm.right_eye_box[2].max(lm.left_eye_box[2]),
            lm.right_eye_box[3].max(lm.left_eye_box[3]),
        ];
        let mouth_box = [
            (lm.mouth_center[0] - lm.mouth_width).max(0.0),
            (lm.mouth_center[1] - lm.mouth_width * 0.7).max(0.0),
            (lm.mouth_center[0] + lm.mouth_width).min(cw as f32),
            (lm.mouth_center[1] + lm.mouth_width * 0.8).min(ch as f32),
        ];

        vec![
            NanoBananaBatchPlan {
                group: NanoBananaBatchGroup::BaseHead,
                canvas_width: cw,
                canvas_height: ch,
                lock_bbox: lm.face_bbox,
                expected_layer_ids: vec!["face".into(), "neck".into()],
                prompt: format!(
                    "[{hint}] Batch base_head: clean hairless face contour, ears, neck, nose, blush locked to {cw}x{ch} canvas with occlusion inpainting."
                ),
                occlusion_inpaint_required: true,
            },
            NanoBananaBatchPlan {
                group: NanoBananaBatchGroup::Eyes,
                canvas_width: cw,
                canvas_height: ch,
                lock_bbox: eyes_box,
                expected_layer_ids: vec![
                    "eye_white_left".into(),
                    "eye_white_right".into(),
                    "eye_iris_left".into(),
                    "eye_iris_right".into(),
                    "eye_lash_left".into(),
                    "eye_lash_right".into(),
                ],
                prompt: format!(
                    "[{hint}] Batch eyes: left/right sclera, iris, pupil, highlight, eyelashes and eyebrows with exact eye anchors."
                ),
                occlusion_inpaint_required: true,
            },
            NanoBananaBatchPlan {
                group: NanoBananaBatchGroup::Mouth,
                canvas_width: cw,
                canvas_height: ch,
                lock_bbox: mouth_box,
                expected_layer_ids: vec!["mouth_interior".into(), "mouth_lip".into()],
                prompt: format!(
                    "[{hint}] Batch mouth: open-mouth oral cavity, teeth, tongue and closed lip line locked to mouth center."
                ),
                occlusion_inpaint_required: true,
            },
            NanoBananaBatchPlan {
                group: NanoBananaBatchGroup::HairFrontSide,
                canvas_width: cw,
                canvas_height: ch,
                lock_bbox: lm.head_bbox,
                expected_layer_ids: vec!["hair_front".into()],
                prompt: format!(
                    "[{hint}] Batch hair_front_side: front bangs, cheek side-locks, ahoge and hair shadow with clean tapered alpha tips."
                ),
                occlusion_inpaint_required: false,
            },
            NanoBananaBatchPlan {
                group: NanoBananaBatchGroup::HairBack,
                canvas_width: cw,
                canvas_height: ch,
                lock_bbox: full_canvas,
                expected_layer_ids: vec!["hair_back".into()],
                prompt: format!(
                    "[{hint}] Batch hair_back: complete back hair sheet behind head and shoulders with full occlusion inpainting."
                ),
                occlusion_inpaint_required: true,
            },
            NanoBananaBatchPlan {
                group: NanoBananaBatchGroup::TorsoLimbsAccessories,
                canvas_width: cw,
                canvas_height: ch,
                lock_bbox: lm.fg_bbox,
                expected_layer_ids: vec!["body".into()],
                prompt: format!(
                    "[{hint}] Batch torso_limbs_accessories: hairless torso, arms, hands, clothing and accessories aligned to source silhouette."
                ),
                occlusion_inpaint_required: true,
            },
        ]
    }

    fn process_payload(
        &self,
        source_rgba: &RgbaImage,
        group_name: &str,
        lock_bbox: Option<[f32; 4]>,
        mut payload: NanoBananaLayerPayload,
        revision: u32,
    ) -> std::result::Result<DecomposedLayerOutput, DecomposerError> {
        let cw = source_rgba.width();
        let ch = source_rgba.height();
        if payload.width == 0
            || payload.height == 0
            || payload.width > MAX_DECOMPOSE_INPUT_DIM
            || payload.height > MAX_DECOMPOSE_INPUT_DIM
        {
            return Err(DecomposerError::UnsupportedCanvas(format!(
                "layer '{}' dimensions {}x{} out of allowed range",
                payload.id, payload.width, payload.height
            )));
        }
        let expected_len = (payload.width as usize)
            .checked_mul(payload.height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| {
                DecomposerError::UnsupportedCanvas(format!(
                    "layer '{}' dimensions {}x{} overflow",
                    payload.id, payload.width, payload.height
                ))
            })?;

        if payload.rgba.len() != expected_len {
            return Err(DecomposerError::InvalidInput(format!(
                "layer '{}' RGBA buffer len {} != {}x{}*4",
                payload.id,
                payload.rgba.len(),
                payload.width,
                payload.height
            )));
        }

        // Reject outputs that cannot map back into source canvas coordinates.
        let right = payload
            .left
            .checked_add_unsigned(payload.width)
            .ok_or_else(|| DecomposerError::UnsupportedCanvas("layer right coord overflow".into()))?;
        let bottom = payload
            .top
            .checked_add_unsigned(payload.height)
            .ok_or_else(|| DecomposerError::UnsupportedCanvas("layer bottom coord overflow".into()))?;
        if payload.left < 0
            || payload.top < 0
            || right > cw as i32
            || bottom > ch as i32
        {
            return Err(DecomposerError::UnsupportedCanvas(format!(
                "layer '{}' bbox [{},{},{},{}] falls outside {}x{} canvas frame",
                payload.id, payload.left, payload.top, right, bottom, cw, ch
            )));
        }

        // Verify layer intersects the batch lock region (when provided) with generous margin for hair/neck.
        if let Some(lock) = lock_bbox {
            let pad_x = (cw as f32) * 0.25;
            let pad_y = (ch as f32) * 0.25;
            let lx0 = lock[0] - pad_x;
            let ly0 = lock[1] - pad_y;
            let lx1 = lock[2] + pad_x;
            let ly1 = lock[3] + pad_y;
            if (right as f32) < lx0
                || (payload.left as f32) > lx1
                || (bottom as f32) < ly0
                || (payload.top as f32) > ly1
            {
                return Err(DecomposerError::LowAlignmentConfidence {
                    layer_id: payload.id.clone(),
                    ncc: 0.0,
                    min_required: self.config.min_alignment_ncc,
                });
            }
        }

        // Validate explicit inpaint region if claimed (never allow self-reported `occlusion_inpainted=true`
        // to silently bypass alignment checks!).
        let validated_inpaint_region = if let Some(region) = payload.inpaint_region_bbox {
            if region[2] <= region[0]
                || region[3] <= region[1]
                || region[0] < 0
                || region[1] < 0
                || region[2] > cw as i32
                || region[3] > ch as i32
            {
                return Err(DecomposerError::UnsupportedCanvas(format!(
                    "layer '{}' declared invalid inpaint_region_bbox {:?}",
                    payload.id, region
                )));
            }
            Some(region)
        } else {
            None
        };

        // Compute alignment NCC strictly over pixels OUTSIDE any explicitly verified inpaint region.
        let ncc_opt = compute_layer_source_alignment_ncc_excluding(
            source_rgba,
            &payload.rgba,
            payload.left,
            payload.top,
            payload.width,
            payload.height,
            validated_inpaint_region,
        );

        let ncc = match ncc_opt {
            Some(score) => {
                if score < self.config.min_alignment_ncc {
                    return Err(DecomposerError::LowAlignmentConfidence {
                        layer_id: payload.id.clone(),
                        ncc: score,
                        min_required: self.config.min_alignment_ncc,
                    });
                }
                score
            }
            None => {
                // Insufficient verifiable overlap samples outside inpaint region:
                // only accepted if an explicit valid `inpaint_region_bbox` covers the layer AND
                // the layer actually overlaps foreground pixels in the source image or non-empty alpha.
                let covers_layer = validated_inpaint_region.is_some_and(|r| {
                    r[0] <= payload.left
                        && r[1] <= payload.top
                        && r[2] >= right
                        && r[3] >= bottom
                });
                let non_empty_alpha = compute_alpha_coverage(&payload.rgba, payload.width, payload.height) > 0.0;
                if payload.occlusion_inpainted && covers_layer && non_empty_alpha {
                    // Explicit full-region inpaint: mark neutral verifiable confidence floor.
                    self.config.min_alignment_ncc
                } else {
                    return Err(DecomposerError::LowAlignmentConfidence {
                        layer_id: payload.id.clone(),
                        ncc: 0.0,
                        min_required: self.config.min_alignment_ncc,
                    });
                }
            }
        };

        let fringe_cleaned_ratio = if self.config.enable_fringe_cleanup {
            clean_alpha_fringe_v5(&mut payload.rgba, payload.width, payload.height)
        } else {
            0.0
        };

        let alpha_coverage = compute_alpha_coverage(&payload.rgba, payload.width, payload.height);
        let pixel_sha256 = sha256_hex(&payload.rgba);
        let spec = LayerSpecV5 {
            id: payload.id.clone(),
            name: if payload.name.is_empty() {
                payload.id.clone()
            } else {
                payload.name.clone()
            },
            semantic: payload.semantic,
            side: payload.side,
            z_order: payload.z_order,
            bbox: [payload.left, payload.top, right, bottom],
            pixel_sha256,
            alpha_coverage,
            mask_target: payload.mask_target,
            required_anchor: payload.required_anchor,
            occlusion_inpainted: payload.occlusion_inpainted,
            inpaint_region_bbox: validated_inpaint_region,
            confidence: payload.confidence.clamp(0.0, 1.0),
            batch_group: group_name.to_string(),
            alignment_ncc: ncc,
            alignment_offset: [0.0, 0.0],
            fringe_cleaned_ratio,
            revision,
            occlusion_behind: Vec::new(),
        };

        Ok(DecomposedLayerOutput {
            spec,
            rgba: RgbaLayerData {
                left: payload.left,
                top: payload.top,
                width: payload.width,
                height: payload.height,
                rgba: payload.rgba,
            },
            blend_mode: payload.blend_mode,
            opacity: 255,
            visible: true,
            clipping: payload.clipping,
            folder_path: payload.folder_path,
        })
    }

    fn validate_and_process_batch(
        &self,
        source_rgba: &RgbaImage,
        plan: &NanoBananaBatchPlan,
        resp: NanoBananaBatchResponse,
        global_seen_ids: &HashSet<String>,
    ) -> std::result::Result<(Vec<DecomposedLayerOutput>, Vec<String>), DecomposerError> {
        if resp.group != plan.group {
            return Err(DecomposerError::IncompleteBatchOutput {
                batch: plan.group.as_str().to_string(),
                missing: plan.expected_layer_ids.clone(),
            });
        }

        let mut batch_seen = HashSet::with_capacity(resp.layers.len());
        let mut processed_layers = Vec::with_capacity(resp.layers.len());

        for payload in resp.layers {
            if payload.id.is_empty() {
                return Err(DecomposerError::InvalidInput(format!(
                    "batch '{}' returned layer with empty id",
                    plan.group.as_str()
                )));
            }
            if !batch_seen.insert(payload.id.clone()) || global_seen_ids.contains(&payload.id) {
                return Err(DecomposerError::IncompleteBatchOutput {
                    batch: plan.group.as_str().to_string(),
                    missing: vec![format!("duplicate_layer_id:{}", payload.id)],
                });
            }
            let processed = self.process_payload(
                source_rgba,
                plan.group.as_str(),
                Some(plan.lock_bbox),
                payload,
                1,
            )?;
            processed_layers.push(processed);
        }

        // Enforce complete delivery of every `expected_layer_ids` declared in the batch plan.
        let missing: Vec<String> = plan
            .expected_layer_ids
            .iter()
            .filter(|expected| !batch_seen.contains(expected.as_str()))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(DecomposerError::IncompleteBatchOutput {
                batch: plan.group.as_str().to_string(),
                missing,
            });
        }

        Ok((processed_layers, resp.warnings))
    }
}

impl<T: NanoBananaTransport> DecomposerBackend for NanoBanana3Backend<T> {
    fn backend_id(&self) -> &'static str {
        "nano_banana_3"
    }

    fn model_version(&self) -> &str {
        &self.config.model_version
    }

    fn is_offline_capable(&self) -> bool {
        false
    }

    fn decompose_full(
        &self,
        req: &DecomposeBackendRequest,
    ) -> std::result::Result<DecomposedLayerSet, DecomposerError> {
        let plans = self.plan_semantic_batches(req);
        let mut all_layers = Vec::new();
        let mut global_seen_ids = HashSet::new();
        let mut warnings = Vec::new();
        let started = Instant::now();
        let max_retries = self.effective_max_retries();

        for plan in &plans {
            let mut attempt = 0u32;
            let (batch_layers, batch_warnings) = loop {
                self.check_budget(started, plan.group.as_str())?;
                let attempt_res = self
                    .transport
                    .execute_batch(&req.source_rgba, &req.source_sha256, plan)
                    .and_then(|resp| {
                        self.validate_and_process_batch(
                            &req.source_rgba,
                            plan,
                            resp,
                            &global_seen_ids,
                        )
                    });

                match attempt_res {
                    Ok(ok) => break ok,
                    Err(err) if err.is_retryable() && attempt < max_retries => {
                        attempt += 1;
                        warnings.push(format!(
                            "batch '{}' retry {}/{}: {}",
                            plan.group.as_str(),
                            attempt,
                            max_retries,
                            err
                        ));
                        self.maybe_backoff(attempt, &err);
                    }
                    Err(err) => return Err(err),
                }
            };
            warnings.extend(batch_warnings);
            for layer in batch_layers {
                global_seen_ids.insert(layer.spec.id.clone());
                all_layers.push(layer);
            }
        }

        all_layers.sort_by_key(|l| l.spec.z_order);

        Ok(DecomposedLayerSet {
            provenance: BackendProvenance {
                backend_id: self.backend_id().to_string(),
                model_version: self.model_version().to_string(),
                device: "cloud_api".to_string(),
                mode: "nano_banana_3_batched".to_string(),
                batch_count: plans.len(),
                limitations: Vec::new(),
            },
            layers: all_layers,
            warnings,
        })
    }

    fn repair_layers(
        &self,
        req: &LayerRepairRequest,
    ) -> std::result::Result<Vec<DecomposedLayerOutput>, DecomposerError> {
        let mut repaired = Vec::with_capacity(req.targets.len());
        let started = Instant::now();
        let max_retries = self.effective_max_retries();

        for target in &req.targets {
            let mut attempt = 0u32;
            let processed = loop {
                self.check_budget(started, &target.layer_id)?;
                let next_rev = target.current_spec.revision.saturating_add(1);
                let attempt_res = self
                    .transport
                    .execute_layer_repair(&req.source_rgba, &req.source_sha256, target, req.round)
                    .and_then(|payload| {
                        // Preserve payload.id so orchestrator can strictly audit unauthorized IDs!
                        self.process_payload(
                            &req.source_rgba,
                            &target.current_spec.batch_group,
                            None,
                            payload,
                            next_rev,
                        )
                    });

                match attempt_res {
                    Ok(out) => break out,
                    Err(err) if err.is_retryable() && attempt < max_retries => {
                        attempt += 1;
                        self.maybe_backoff(attempt, &err);
                    }
                    Err(err) => return Err(err),
                }
            };
            repaired.push(processed);
        }
        Ok(repaired)
    }
}

// ============================================================================
// See-Through Local Offline Fallback Backend (23-Layer Anime Contract)
// ============================================================================

#[derive(Debug, Clone)]
pub struct SeeThroughLocalConfig {
    pub model_version: String,
    pub device: String,
    pub enable_fringe_cleanup: bool,
}

impl Default for SeeThroughLocalConfig {
    fn default() -> Self {
        Self {
            model_version: "seethrough-local-23layer-v5".to_string(),
            device: "cpu_local".to_string(),
            enable_fringe_cleanup: true,
        }
    }
}

/// Offline fallback adapter wrapping `decompose.rs` local pipeline & See-Through PSD import.
#[derive(Debug, Clone, Default)]
pub struct SeeThroughLocalBackend {
    config: SeeThroughLocalConfig,
}

impl SeeThroughLocalBackend {
    pub fn new(config: SeeThroughLocalConfig) -> Self {
        Self { config }
    }

    /// Import an existing See-Through 23-layer PSD into the unified `LayerSemanticManifestV5` contract.
    pub fn import_seethrough_psd(
        &self,
        psd_bytes: &[u8],
        source_sha256: Option<String>,
    ) -> std::result::Result<
        (LayerSemanticManifestV5, HashMap<String, RgbaLayerData>, PsdDocument),
        DecomposerError,
    > {
        let psd_doc = read_psd(psd_bytes).map_err(|e| {
            DecomposerError::InvalidInput(format!("See-Through PSD parse failed: {e}"))
        })?;
        let matches = classify_layers(&psd_doc.layers, psd_doc.width, &[]);
        let src_hash = source_sha256.unwrap_or_else(|| sha256_hex(psd_bytes));

        let mut layers_spec = Vec::with_capacity(psd_doc.layers.len());
        let mut rgba_map = HashMap::with_capacity(psd_doc.layers.len());
        let mut id_counts: HashMap<String, usize> = HashMap::new();

        for (idx, (layer, sem)) in psd_doc.layers.iter().zip(matches.iter()).enumerate() {
            let mut rgba = layer.rgba.clone();
            let cleaned = if self.config.enable_fringe_cleanup {
                clean_alpha_fringe_v5(&mut rgba, layer.width, layer.height)
            } else {
                0.0
            };
            let side = infer_side_from_semantic(sem.part);
            let base_id = canonical_layer_id(sem.part, &layer.name, idx);
            let count = id_counts.entry(base_id.clone()).or_insert(0);
            *count += 1;
            let id = if *count == 1 {
                base_id
            } else {
                format!("{base_id}_{count}")
            };

            let alpha_coverage = compute_alpha_coverage(&rgba, layer.width, layer.height);
            let anchor = layer
                .alpha_stats()
                .map(|(_, _, _, _, cx, cy, _)| [cx, cy])
                .filter(|_| requires_facial_anchor(sem.part));

            let mask_target = infer_default_mask_target(sem.part, side);
            let pixel_sha256 = sha256_hex(&rgba);
            let z_order = canonical_z_order(sem.part, (idx as i32 + 1) * 10);

            layers_spec.push(LayerSpecV5 {
                id: id.clone(),
                name: layer.name.clone(),
                semantic: sem.part,
                side,
                z_order,
                bbox: layer.bounds(),
                pixel_sha256,
                alpha_coverage,
                mask_target,
                required_anchor: anchor,
                occlusion_inpainted: false,
                inpaint_region_bbox: None,
                confidence: sem.confidence,
                batch_group: "seethrough_psd_import".to_string(),
                alignment_ncc: 1.0,
                alignment_offset: [0.0, 0.0],
                fringe_cleaned_ratio: cleaned,
                revision: 1,
                occlusion_behind: Vec::new(),
            });

            rgba_map.insert(
                id,
                RgbaLayerData {
                    left: layer.left,
                    top: layer.top,
                    width: layer.width,
                    height: layer.height,
                    rgba,
                },
            );
        }

        // Prune auto-inferred mask_target references that do not exist in this PSD.
        let valid_ids: HashSet<String> = layers_spec.iter().map(|l| l.id.clone()).collect();
        for layer in &mut layers_spec {
            if let Some(mt) = &layer.mask_target {
                if !valid_ids.contains(mt) {
                    layer.mask_target = None;
                }
            }
        }

        let face_anchors = derive_face_anchors_from_layers(&layers_spec);
        let manifest = LayerSemanticManifestV5 {
            schema: MANIFEST_V5_SCHEMA.to_string(),
            canvas_width: psd_doc.width,
            canvas_height: psd_doc.height,
            color_space: DEFAULT_COLOR_SPACE.to_string(),
            source_sha256: src_hash,
            source_transform: Some(SourceCanvasTransform {
                source_width: psd_doc.width,
                source_height: psd_doc.height,
                canvas_width: psd_doc.width,
                canvas_height: psd_doc.height,
                scale_x: 1.0,
                scale_y: 1.0,
            }),
            backend: BackendProvenance {
                backend_id: self.backend_id().to_string(),
                model_version: self.model_version().to_string(),
                device: self.config.device.clone(),
                mode: "seethrough_psd_import".to_string(),
                batch_count: 1,
                limitations: vec![
                    "imported from external See-Through PSD without cloud occlusion inpainting"
                        .to_string(),
                ],
            },
            face_anchors,
            layers: layers_spec,
            repair_history: Vec::new(),
            warnings: Vec::new(),
        };

        Ok((manifest, rgba_map, psd_doc))
    }
}

impl DecomposerBackend for SeeThroughLocalBackend {
    fn backend_id(&self) -> &'static str {
        "seethrough_local"
    }

    fn model_version(&self) -> &str {
        &self.config.model_version
    }

    fn is_offline_capable(&self) -> bool {
        true
    }

    fn decompose_full(
        &self,
        req: &DecomposeBackendRequest,
    ) -> std::result::Result<DecomposedLayerSet, DecomposerError> {
        let opts = DecomposeOptions {
            project_name: req.project_name.clone(),
            mode: DecomposeMode::LocalFast,
            target_max_dim: req
                .source_rgba
                .width()
                .max(req.source_rgba.height())
                .clamp(128, 2048),
            manual_landmarks: Some(req.landmarks.clone()),
            preset_id: None,
            source_already_standardized: true,
            min_align_ncc: MIN_CLOUD_ALIGN_NCC,
        };
        let empty_cloud = CloudInpaintSet::default();
        let decomposed = decompose_image_with_inpaint(&req.source_png_bytes, &empty_cloud, &opts, None)
            .map_err(|e| DecomposerError::Internal(format!("local decompose failed: {e}")))?;

        let matches = classify_layers(&decomposed.psd_doc.layers, decomposed.psd_doc.width, &[]);
        let mut out_layers = Vec::with_capacity(decomposed.psd_doc.layers.len());
        let mut id_counts: HashMap<String, usize> = HashMap::new();

        for (idx, (layer, sem)) in decomposed
            .psd_doc
            .layers
            .iter()
            .zip(matches.iter())
            .enumerate()
        {
            let mut rgba = layer.rgba.clone();
            let cleaned = if self.config.enable_fringe_cleanup {
                clean_alpha_fringe_v5(&mut rgba, layer.width, layer.height)
            } else {
                0.0
            };
            let side = infer_side_from_semantic(sem.part);
            let base_id = canonical_layer_id(sem.part, &layer.name, idx);
            let count = id_counts.entry(base_id.clone()).or_insert(0);
            *count += 1;
            let id = if *count == 1 {
                base_id
            } else {
                format!("{base_id}_{count}")
            };

            let alpha_coverage = compute_alpha_coverage(&rgba, layer.width, layer.height);
            let required_anchor = anchor_for_semantic(sem.part, side, &req.landmarks).or_else(|| {
                if requires_facial_anchor(sem.part) {
                    layer
                        .alpha_stats()
                        .map(|(_, _, _, _, cx, cy, _)| [cx, cy])
                } else {
                    None
                }
            });
            let z_order = canonical_z_order(sem.part, (idx as i32 + 1) * 10);
            let mask_target = infer_default_mask_target(sem.part, side);
            let inpainted = matches!(
                sem.part,
                SemanticPart::Face
                    | SemanticPart::HairBack
                    | SemanticPart::HairBackCenter
                    | SemanticPart::EyeWhiteLeft
                    | SemanticPart::EyeWhiteRight
                    | SemanticPart::MouthInterior
            );

            let spec = LayerSpecV5 {
                id: id.clone(),
                name: layer.name.clone(),
                semantic: sem.part,
                side,
                z_order,
                bbox: layer.bounds(),
                pixel_sha256: sha256_hex(&rgba),
                alpha_coverage,
                mask_target,
                required_anchor,
                occlusion_inpainted: inpainted,
                inpaint_region_bbox: if inpainted { Some(layer.bounds()) } else { None },
                confidence: (sem.confidence * 0.88).clamp(0.1, 0.95),
                batch_group: "seethrough_local_23_contract".to_string(),
                alignment_ncc: 1.0,
                alignment_offset: [0.0, 0.0],
                fringe_cleaned_ratio: cleaned,
                revision: 1,
                occlusion_behind: Vec::new(),
            };

            out_layers.push(DecomposedLayerOutput {
                spec,
                rgba: RgbaLayerData {
                    left: layer.left,
                    top: layer.top,
                    width: layer.width,
                    height: layer.height,
                    rgba,
                },
                blend_mode: layer.blend_mode,
                opacity: layer.opacity,
                visible: layer.visible,
                clipping: layer.clipping,
                folder_path: layer.folder_path.clone(),
            });
        }

        // Remove auto-inferred mask targets pointing at layers not present in this local run.
        let valid_ids: HashSet<String> = out_layers.iter().map(|l| l.spec.id.clone()).collect();
        for layer in &mut out_layers {
            if let Some(mt) = &layer.spec.mask_target {
                if !valid_ids.contains(mt) {
                    layer.spec.mask_target = None;
                }
            }
        }

        out_layers.sort_by_key(|l| l.spec.z_order);

        let mut warnings = decomposed.report.warnings;
        if out_layers.len() < SEETHROUGH_23_LAYER_CONTRACT.len() {
            warnings.push(format!(
                "local See-Through fallback emitted {} layers (23-layer full contract has optional limb/sub-hair layers)",
                out_layers.len()
            ));
        }

        Ok(DecomposedLayerSet {
            provenance: BackendProvenance {
                backend_id: self.backend_id().to_string(),
                model_version: self.model_version().to_string(),
                device: self.config.device.clone(),
                mode: "local_offline_fallback".to_string(),
                batch_count: 1,
                limitations: vec![
                    "offline local heuristic segmentation; occluded hair/face details use local inpainting"
                        .to_string(),
                    "low-confidence layers require QA verification or manual review".to_string(),
                ],
            },
            layers: out_layers,
            warnings,
        })
    }

    fn repair_layers(
        &self,
        req: &LayerRepairRequest,
    ) -> std::result::Result<Vec<DecomposedLayerOutput>, DecomposerError> {
        let mut repaired = Vec::with_capacity(req.targets.len());
        for target in &req.targets {
            // Check every failure code is actually supported by local repair; refuse unsupported codes
            // instead of blindly re-cleaning and bumping revision.
            for code in &target.failure_codes {
                match code {
                    QaFailureCode::WhiteHaloFringe
                    | QaFailureCode::AlphaSeamGap
                    | QaFailureCode::ZOrderInversion
                    | QaFailureCode::MissingAnchor
                    | QaFailureCode::AnchorOutOfBounds => {}
                    unsupported => {
                        return Err(DecomposerError::Internal(format!(
                            "local backend cannot automatically repair {:?} on layer '{}'",
                            unsupported, target.layer_id
                        )));
                    }
                }
            }

            let mut rgba = target.current_rgba.rgba.clone();
            let w = target.current_rgba.width;
            let h = target.current_rgba.height;
            let mut cleaned = 0.0f32;
            let mut new_z = target.current_spec.z_order;
            let mut new_anchor = target.current_spec.required_anchor;

            for code in &target.failure_codes {
                match code {
                    QaFailureCode::WhiteHaloFringe => {
                        cleaned += clean_alpha_fringe_v5(&mut rgba, w, h);
                        cleaned += clean_alpha_fringe_v5(&mut rgba, w, h);
                    }
                    QaFailureCode::AlphaSeamGap => {
                        fill_interior_alpha_cavities(&mut rgba, w, h);
                    }
                    QaFailureCode::ZOrderInversion => {
                        new_z = canonical_z_order(target.semantic, target.current_spec.z_order);
                    }
                    QaFailureCode::MissingAnchor | QaFailureCode::AnchorOutOfBounds => {
                        new_anchor = anchor_for_semantic(target.semantic, target.side, &req.landmarks);
                    }
                    _ => {}
                }
            }

            let mut spec = target.current_spec.clone();
            spec.z_order = new_z;
            spec.required_anchor = new_anchor;
            spec.alpha_coverage = compute_alpha_coverage(&rgba, w, h);
            spec.pixel_sha256 = sha256_hex(&rgba);
            spec.fringe_cleaned_ratio = cleaned.min(1.0);
            spec.revision = spec.revision.saturating_add(1);

            // Preserve original PSD layer attributes (blend_mode, opacity, visible, clipping, folder_path).
            repaired.push(DecomposedLayerOutput {
                spec,
                rgba: RgbaLayerData {
                    left: target.current_rgba.left,
                    top: target.current_rgba.top,
                    width: w,
                    height: h,
                    rgba,
                },
                blend_mode: target.blend_mode,
                opacity: target.opacity,
                visible: target.visible,
                clipping: target.clipping,
                folder_path: target.folder_path.clone(),
            });
        }
        Ok(repaired)
    }
}

// ============================================================================
// Dual-Engine Orchestrator with Bounded QA-Driven Single-Layer Repair Loop
// ============================================================================

#[derive(Debug, Clone)]
pub struct DecomposeInputV5 {
    pub project_name: String,
    pub source_image_bytes: Vec<u8>,
    pub color_space: String,
    pub target_max_dim: u32,
    pub manual_landmarks: Option<AnimeFaceLandmarks>,
    pub occlusion_constraints: Vec<(String, String)>,
    pub user_prompt_hint: Option<String>,
    pub backend_policy: BackendPolicy,
    /// Clamped to `MAX_AUTO_REPAIR_ROUNDS` (2) per Wave 10 RFC.
    pub max_repair_rounds: u32,
    pub qa_budget: QaGateBudget,
}

impl DecomposeInputV5 {
    pub fn new(project_name: impl Into<String>, source_image_bytes: Vec<u8>) -> Self {
        Self {
            project_name: project_name.into(),
            source_image_bytes,
            color_space: DEFAULT_COLOR_SPACE.to_string(),
            target_max_dim: 1024,
            manual_landmarks: None,
            occlusion_constraints: Vec::new(),
            user_prompt_hint: None,
            backend_policy: BackendPolicy::CloudFirstWithFallback,
            max_repair_rounds: MAX_AUTO_REPAIR_ROUNDS,
            qa_budget: QaGateBudget::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct OrchestratedDecomposeResult {
    pub job_id: String,
    pub status: DecomposeJobStatus,
    pub status_history: Vec<DecomposeJobStatus>,
    pub manifest: LayerSemanticManifestV5,
    pub layers_rgba: HashMap<String, RgbaLayerData>,
    pub psd_doc: PsdDocument,
    pub psd_bytes: Vec<u8>,
    pub rig_doc: SoulRigDocument,
    pub qa_report: QaGateReport,
    pub used_fallback: bool,
    pub repair_rounds_executed: u32,
    pub completed_at: String,
}

pub struct DecomposerOrchestrator {
    primary: Option<Box<dyn DecomposerBackend>>,
    fallback: Box<dyn DecomposerBackend>,
}

impl DecomposerOrchestrator {
    pub fn new(
        primary: Option<Box<dyn DecomposerBackend>>,
        fallback: Box<dyn DecomposerBackend>,
    ) -> Self {
        Self { primary, fallback }
    }

    pub fn run(
        &self,
        input: &DecomposeInputV5,
        plugins: Option<&RigPluginHost>,
    ) -> std::result::Result<OrchestratedDecomposeResult, DecomposerError> {
        let job_id = Uuid::new_v4().to_string();
        let mut status_history = vec![DecomposeJobStatus::Queued];

        // 0. Inspect original source dimensions before standardization so we can record exact
        // source->canvas transform and uniformly rescale manual landmarks.
        let (orig_w, orig_h) = ImageReader::new(Cursor::new(&input.source_image_bytes))
            .with_guessed_format()
            .map_err(|e| DecomposerError::InvalidInput(format!("guess image format failed: {e}")))?
            .into_dimensions()
            .map_err(|e| DecomposerError::InvalidInput(format!("read image dimensions failed: {e}")))?;

        // 1. Validate & standardize input source image.
        let (std_png, w, h, _had_tr, detected_lm) =
            prepare_standardized_source(&input.source_image_bytes, input.target_max_dim).map_err(
                |e| DecomposerError::InvalidInput(format!("source image preparation failed: {e}")),
            )?;
        if w == 0 || h == 0 || w > MAX_DECOMPOSE_INPUT_DIM || h > MAX_DECOMPOSE_INPUT_DIM {
            return Err(DecomposerError::UnsupportedCanvas(format!(
                "canvas {}x{} exceeds limit {}",
                w, h, MAX_DECOMPOSE_INPUT_DIM
            )));
        }
        let canvas_px = (w as usize)
            .checked_mul(h as usize)
            .ok_or_else(|| DecomposerError::UnsupportedCanvas("canvas pixel count overflow".into()))?;
        if canvas_px > MAX_DECOMPOSE_INPUT_PIXELS {
            return Err(DecomposerError::UnsupportedCanvas(
                "canvas pixel count exceeds safety limit".into(),
            ));
        }

        let source_transform = SourceCanvasTransform {
            source_width: orig_w,
            source_height: orig_h,
            canvas_width: w,
            canvas_height: h,
            scale_x: if orig_w > 0 { w as f32 / orig_w as f32 } else { 1.0 },
            scale_y: if orig_h > 0 { h as f32 / orig_h as f32 } else { 1.0 },
        };

        let source_rgba = ImageReader::new(Cursor::new(&std_png))
            .with_guessed_format()
            .map_err(|e| DecomposerError::InvalidInput(format!("read standardized PNG failed: {e}")))?
            .decode()
            .map_err(|e| DecomposerError::InvalidInput(format!("decode standardized PNG failed: {e}")))?
            .to_rgba8();

        // Rescale manual landmarks into standardized canvas coordinates once for BOTH cloud and local backends.
        let landmarks = match &input.manual_landmarks {
            Some(lm) => {
                lm.validate().map_err(|e| {
                    DecomposerError::InvalidInput(format!("manual landmarks invalid: {e}"))
                })?;
                if lm.canvas_width != w || lm.canvas_height != h {
                    rescale_landmarks_v5(lm, w, h)
                } else {
                    lm.clone()
                }
            }
            None => detected_lm,
        };
        let source_sha256 = sha256_hex(&input.source_image_bytes);

        let backend_req = DecomposeBackendRequest {
            project_name: input.project_name.clone(),
            source_rgba: source_rgba.clone(),
            source_png_bytes: std_png,
            source_sha256: source_sha256.clone(),
            color_space: input.color_space.clone(),
            landmarks: landmarks.clone(),
            user_prompt_hint: input.user_prompt_hint.clone(),
            occlusion_constraints: input.occlusion_constraints.clone(),
        };

        // 2. Run primary or fallback backend according to BackendPolicy.
        status_history.push(DecomposeJobStatus::PlanningBatches);
        let mut used_fallback = false;
        let mut orchestrator_warnings = Vec::new();

        let mut layer_set = match input.backend_policy {
            BackendPolicy::LocalOfflineOnly => {
                status_history.push(DecomposeJobStatus::RunningFallback);
                used_fallback = true;
                self.fallback.decompose_full(&backend_req)?
            }
            BackendPolicy::CloudOnly => {
                let primary = self.primary.as_deref().ok_or_else(|| {
                    DecomposerError::BackendUnavailable("no primary cloud backend configured".into())
                })?;
                status_history.push(DecomposeJobStatus::RunningPrimary);
                primary.decompose_full(&backend_req)?
            }
            BackendPolicy::CloudFirstWithFallback => {
                if let Some(primary) = self.primary.as_deref() {
                    status_history.push(DecomposeJobStatus::RunningPrimary);
                    match primary.decompose_full(&backend_req) {
                        Ok(set) => set,
                        Err(err) if err.should_fallback_to_local() => {
                            orchestrator_warnings.push(format!(
                                "primary backend '{}' failed ({}), falling back to '{}'",
                                primary.backend_id(),
                                err,
                                self.fallback.backend_id()
                            ));
                            status_history.push(DecomposeJobStatus::RunningFallback);
                            used_fallback = true;
                            self.fallback.decompose_full(&backend_req)?
                        }
                        Err(err) => return Err(err),
                    }
                } else {
                    status_history.push(DecomposeJobStatus::RunningFallback);
                    used_fallback = true;
                    self.fallback.decompose_full(&backend_req)?
                }
            }
        };

        let active_backend: &dyn DecomposerBackend = if used_fallback {
            self.fallback.as_ref()
        } else {
            self.primary
                .as_deref()
                .unwrap_or_else(|| self.fallback.as_ref())
        };

        // 3. Apply explicit occlusion constraints strictly — reject dangling front or behind IDs!
        let existing_ids: HashSet<String> = layer_set
            .layers
            .iter()
            .map(|l| l.spec.id.clone())
            .collect();
        for (front_id, behind_id) in &input.occlusion_constraints {
            if !existing_ids.contains(front_id) {
                return Err(DecomposerError::InvalidInput(format!(
                    "occlusion constraint references unknown front layer '{front_id}'"
                )));
            }
            if !existing_ids.contains(behind_id) {
                return Err(DecomposerError::InvalidInput(format!(
                    "occlusion constraint references unknown behind layer '{behind_id}'"
                )));
            }
            if let Some(layer) = layer_set.layers.iter_mut().find(|l| l.spec.id == *front_id) {
                if !layer.spec.occlusion_behind.contains(behind_id) {
                    layer.spec.occlusion_behind.push(behind_id.clone());
                }
            }
        }

        let mut repair_history = Vec::new();
        let mut repair_rounds_executed = 0u32;
        // Hard RFC clamp: at most 2 automatic repair rounds.
        let max_rounds = input.max_repair_rounds.min(MAX_AUTO_REPAIR_ROUNDS);
        if input.max_repair_rounds > MAX_AUTO_REPAIR_ROUNDS {
            orchestrator_warnings.push(format!(
                "requested max_repair_rounds {} clamped to RFC ceiling {}",
                input.max_repair_rounds, MAX_AUTO_REPAIR_ROUNDS
            ));
        }

        let build_snapshot = |layers: &[DecomposedLayerOutput],
                                  extra_warnings: &[String],
                                  history: &[LayerRepairRecord]|
         -> std::result::Result<
            (
                LayerSemanticManifestV5,
                HashMap<String, RgbaLayerData>,
                PsdDocument,
                Vec<u8>,
                SoulRigDocument,
                QaGateReport,
            ),
            DecomposerError,
        > {
            let mut sorted_layers = layers.to_vec();
            sorted_layers.sort_by_key(|l| l.spec.z_order);

            let mut layers_rgba: HashMap<String, RgbaLayerData> =
                HashMap::with_capacity(sorted_layers.len());
            let mut specs = Vec::with_capacity(sorted_layers.len());
            for item in &sorted_layers {
                specs.push(item.spec.clone());
                layers_rgba.insert(item.spec.id.clone(), item.rgba.clone());
            }

            let mut warnings = extra_warnings.to_vec();
            warnings.extend(layer_set.warnings.clone());

            let manifest = LayerSemanticManifestV5 {
                schema: MANIFEST_V5_SCHEMA.to_string(),
                canvas_width: w,
                canvas_height: h,
                color_space: input.color_space.clone(),
                source_sha256: source_sha256.clone(),
                source_transform: Some(source_transform.clone()),
                backend: layer_set.provenance.clone(),
                face_anchors: Some(FaceAnchorSetV5::from_landmarks(&landmarks)),
                layers: specs,
                repair_history: history.to_vec(),
                warnings,
            };

            let (psd_doc, psd_bytes, rig_doc) =
                build_psd_and_rig(&input.project_name, w, h, &sorted_layers, plugins)?;

            let qa_report = run_qa_gates(&manifest, &layers_rgba, Some(&rig_doc), &input.qa_budget);
            Ok((manifest, layers_rgba, psd_doc, psd_bytes, rig_doc, qa_report))
        };

        // Initial snapshot must succeed (no prior snapshot exists yet).
        status_history.push(DecomposeJobStatus::RunningQaGate);
        let (mut manifest, mut layers_rgba, mut psd_doc, mut psd_bytes, mut rig_doc, mut qa_report) =
            build_snapshot(&layer_set.layers, &orchestrator_warnings, &repair_history)?;
        let mut escalation_reason: Option<String> = None;

        while !qa_report.publishable && repair_rounds_executed < max_rounds {
            let repair_targets = build_repair_targets(&qa_report, &layer_set.layers);
            if repair_targets.is_empty() {
                break;
            }

            repair_rounds_executed += 1;
            let target_ids: Vec<String> = repair_targets
                .iter()
                .map(|t| t.layer_id.clone())
                .collect();
            status_history.push(DecomposeJobStatus::RepairingLayers {
                round: repair_rounds_executed,
                target_layers: target_ids.clone(),
            });

            let repair_req = LayerRepairRequest {
                source_rgba: source_rgba.clone(),
                source_sha256: source_sha256.clone(),
                landmarks: landmarks.clone(),
                targets: repair_targets.clone(),
                round: repair_rounds_executed,
            };

            let repaired_outputs = match active_backend.repair_layers(&repair_req) {
                Ok(outputs) => outputs,
                Err(err) => {
                    let diag = format!(
                        "repair round {} failed on '{}': {}",
                        repair_rounds_executed,
                        active_backend.backend_id(),
                        err
                    );
                    orchestrator_warnings.push(diag.clone());
                    manifest.warnings.push(diag.clone());
                    escalation_reason = Some(diag);
                    break;
                }
            };

            // Atomic validation of returned repair batch BEFORE mutating any layer:
            // - strict subset of `repair_targets`
            // - no duplicate IDs
            // - valid RGBA dimensions/length & canvas bounds
            if let Err(err) = validate_repair_outputs_strict(&repair_targets, &repaired_outputs, w, h) {
                let diag = format!(
                    "repair round {} rejected unauthorized/malformed backend response: {}",
                    repair_rounds_executed, err
                );
                orchestrator_warnings.push(diag.clone());
                manifest.warnings.push(diag.clone());
                escalation_reason = Some(diag);
                break;
            }

            let target_meta: BTreeMap<String, &LayerRepairTarget> = repair_targets
                .iter()
                .map(|t| (t.layer_id.clone(), t))
                .collect();

            // Stage candidate layers & repair records against a copy so any rebuild error rolls back cleanly.
            let mut candidate_layers = layer_set.layers.clone();
            let mut candidate_history = repair_history.clone();

            for repaired in repaired_outputs {
                if let Some(existing) = candidate_layers
                    .iter_mut()
                    .find(|l| l.spec.id == repaired.spec.id)
                {
                    let prev_sha = existing.spec.pixel_sha256.clone();
                    let prev_rev = existing.spec.revision;
                    let (codes, prompt) = target_meta
                        .get(&repaired.spec.id)
                        .map(|t| (t.failure_codes.clone(), t.repair_prompt.clone()))
                        .unwrap_or_default();

                    // Orchestrator independently computes SHA-256, alpha coverage, bbox, and increments revision,
                    // while preserving protected PSD attributes & occlusion links.
                    let recomputed_sha = sha256_hex(&repaired.rgba.rgba);
                    let recomputed_cov = compute_alpha_coverage(
                        &repaired.rgba.rgba,
                        repaired.rgba.width,
                        repaired.rgba.height,
                    );
                    let next_rev = prev_rev.saturating_add(1);
                    let new_bbox = [
                        repaired.rgba.left,
                        repaired.rgba.top,
                        repaired.rgba.left.saturating_add_unsigned(repaired.rgba.width),
                        repaired.rgba.top.saturating_add_unsigned(repaired.rgba.height),
                    ];

                    candidate_history.push(LayerRepairRecord {
                        round: repair_rounds_executed,
                        layer_id: existing.spec.id.clone(),
                        failure_codes: codes,
                        repair_prompt: prompt,
                        previous_sha256: prev_sha,
                        new_sha256: recomputed_sha.clone(),
                        previous_revision: prev_rev,
                        new_revision: next_rev,
                    });

                    existing.rgba = repaired.rgba;
                    existing.spec.bbox = new_bbox;
                    existing.spec.pixel_sha256 = recomputed_sha;
                    existing.spec.alpha_coverage = recomputed_cov;
                    existing.spec.z_order = repaired.spec.z_order;
                    existing.spec.required_anchor = repaired.spec.required_anchor;
                    existing.spec.fringe_cleaned_ratio = repaired.spec.fringe_cleaned_ratio;
                    existing.spec.alignment_ncc = repaired.spec.alignment_ncc;
                    existing.spec.inpaint_region_bbox = repaired.spec.inpaint_region_bbox;
                    existing.spec.revision = next_rev;
                    // Protected attributes kept intact: id, name, semantic, side, occlusion_behind,
                    // blend_mode, opacity, visible, clipping, folder_path.
                }
            }

            status_history.push(DecomposeJobStatus::RunningQaGate);
            match build_snapshot(&candidate_layers, &orchestrator_warnings, &candidate_history) {
                Ok((m, r, pd, pb, rd, qr)) => {
                    layer_set.layers = candidate_layers;
                    repair_history = candidate_history;
                    manifest = m;
                    layers_rgba = r;
                    psd_doc = pd;
                    psd_bytes = pb;
                    rig_doc = rd;
                    qa_report = qr;
                }
                Err(err) => {
                    // Keep last valid snapshot intact and escalate to ManualReviewRequired.
                    let diag = format!(
                        "repair round {} post-merge PSD/Rig rebuild failed (preserved last valid snapshot): {}",
                        repair_rounds_executed, err
                    );
                    orchestrator_warnings.push(diag.clone());
                    manifest.warnings.push(diag.clone());
                    escalation_reason = Some(diag);
                    break;
                }
            }
        }

        let final_status = if qa_report.publishable {
            DecomposeJobStatus::Completed { publishable: true }
        } else {
            let reason = escalation_reason.unwrap_or_else(|| {
                format!(
                    "QA gate failed after {} repair round(s) with {} ticket(s)",
                    repair_rounds_executed,
                    qa_report.repair_tickets.len()
                )
            });
            DecomposeJobStatus::ManualReviewRequired { reason }
        };
        status_history.push(final_status.clone());

        Ok(OrchestratedDecomposeResult {
            job_id,
            status: final_status,
            status_history,
            manifest,
            layers_rgba,
            psd_doc,
            psd_bytes,
            rig_doc,
            qa_report,
            used_fallback,
            repair_rounds_executed,
            completed_at: Utc::now().to_rfc3339(),
        })
    }
}

fn validate_repair_outputs_strict(
    targets: &[LayerRepairTarget],
    outputs: &[DecomposedLayerOutput],
    canvas_w: u32,
    canvas_h: u32,
) -> std::result::Result<(), DecomposerError> {
    if outputs.is_empty() {
        return Err(DecomposerError::InvalidInput(
            "repair backend returned zero layers".into(),
        ));
    }
    let allowed: HashSet<&str> = targets.iter().map(|t| t.layer_id.as_str()).collect();
    let mut seen = HashSet::with_capacity(outputs.len());

    for out in outputs {
        let id = out.spec.id.as_str();
        if !allowed.contains(id) {
            return Err(DecomposerError::InvalidInput(format!(
                "repair backend attempted to overwrite non-ticketed layer '{id}'"
            )));
        }
        if !seen.insert(id) {
            return Err(DecomposerError::InvalidInput(format!(
                "repair backend returned duplicate layer id '{id}'"
            )));
        }
        let w = out.rgba.width;
        let h = out.rgba.height;
        if w == 0 || h == 0 || w > MAX_DECOMPOSE_INPUT_DIM || h > MAX_DECOMPOSE_INPUT_DIM {
            return Err(DecomposerError::UnsupportedCanvas(format!(
                "repaired layer '{id}' has invalid dimensions {w}x{h}"
            )));
        }
        let expected_len = (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| {
                DecomposerError::UnsupportedCanvas(format!("repaired layer '{id}' size overflow"))
            })?;
        if out.rgba.rgba.len() != expected_len {
            return Err(DecomposerError::InvalidInput(format!(
                "repaired layer '{id}' RGBA length {} != expected {expected_len}",
                out.rgba.rgba.len()
            )));
        }
        let right = out
            .rgba
            .left
            .checked_add_unsigned(w)
            .ok_or_else(|| DecomposerError::UnsupportedCanvas("repaired right overflow".into()))?;
        let bottom = out
            .rgba
            .top
            .checked_add_unsigned(h)
            .ok_or_else(|| DecomposerError::UnsupportedCanvas("repaired bottom overflow".into()))?;
        if out.rgba.left < 0
            || out.rgba.top < 0
            || right > canvas_w as i32
            || bottom > canvas_h as i32
        {
            return Err(DecomposerError::UnsupportedCanvas(format!(
                "repaired layer '{id}' bbox [{},{},{},{}] outside canvas {canvas_w}x{canvas_h}",
                out.rgba.left, out.rgba.top, right, bottom
            )));
        }
    }
    Ok(())
}

fn build_repair_targets(
    qa_report: &QaGateReport,
    layers: &[DecomposedLayerOutput],
) -> Vec<LayerRepairTarget> {
    let mut targets = Vec::new();
    for ticket in &qa_report.repair_tickets {
        let Some(layer) = layers.iter().find(|l| l.spec.id == ticket.layer_id) else {
            continue;
        };
        targets.push(LayerRepairTarget {
            layer_id: ticket.layer_id.clone(),
            semantic: layer.spec.semantic,
            side: layer.spec.side,
            failure_codes: ticket.failure_codes.clone(),
            repair_prompt: format!(
                "Targeted repair for layer '{}' ({:?}): {} — {}",
                ticket.layer_id, layer.spec.semantic, ticket.reason, ticket.suggested_action
            ),
            current_spec: layer.spec.clone(),
            current_rgba: layer.rgba.clone(),
            blend_mode: layer.blend_mode,
            opacity: layer.opacity,
            visible: layer.visible,
            clipping: layer.clipping,
            folder_path: layer.folder_path.clone(),
        });
    }
    targets
}

fn build_psd_and_rig(
    project_name: &str,
    canvas_w: u32,
    canvas_h: u32,
    layers: &[DecomposedLayerOutput],
    plugins: Option<&RigPluginHost>,
) -> std::result::Result<(PsdDocument, Vec<u8>, SoulRigDocument), DecomposerError> {
    let mut psd_layers = Vec::with_capacity(layers.len());
    for (idx, item) in layers.iter().enumerate() {
        psd_layers.push(PsdLayer {
            name: item.spec.name.clone(),
            folder_path: item.folder_path.clone(),
            left: item.rgba.left,
            top: item.rgba.top,
            width: item.rgba.width,
            height: item.rgba.height,
            opacity: item.opacity,
            visible: item.visible,
            clipping: item.clipping,
            blend_mode: item.blend_mode,
            raw_blend_key: psd_key_from_blend_mode(item.blend_mode),
            layer_id: Some((idx + 1) as u32),
            rgba: item.rgba.rgba.clone(),
        });
    }

    let psd_doc = PsdDocument {
        width: canvas_w,
        height: canvas_h,
        layers: psd_layers,
    };
    let psd_bytes = write_psd(&psd_doc)
        .map_err(|e| DecomposerError::Internal(format!("PSD export failed: {e}")))?;

    let rig_opts = AutoRigOptions {
        project_name: project_name.to_string(),
        hide_mouth_interior_when_closed: true,
        ..Default::default()
    };
    let rig_doc = auto_rig_from_layers(&psd_doc.layers, canvas_w, canvas_h, &rig_opts, plugins)
        .map_err(|e| DecomposerError::Internal(format!("auto_rig_from_layers failed: {e}")))?;

    Ok((psd_doc, psd_bytes, rig_doc))
}

fn rescale_landmarks_v5(lm: &AnimeFaceLandmarks, target_w: u32, target_h: u32) -> AnimeFaceLandmarks {
    let sx = target_w as f32 / lm.canvas_width.max(1) as f32;
    let sy = target_h as f32 / lm.canvas_height.max(1) as f32;
    let scale_box = |b: [f32; 4]| [b[0] * sx, b[1] * sy, b[2] * sx, b[3] * sy];
    let scale_pt = |p: [f32; 2]| [p[0] * sx, p[1] * sy];

    AnimeFaceLandmarks {
        canvas_width: target_w,
        canvas_height: target_h,
        fg_bbox: scale_box(lm.fg_bbox),
        head_bbox: scale_box(lm.head_bbox),
        face_bbox: scale_box(lm.face_bbox),
        left_eye_box: scale_box(lm.left_eye_box),
        right_eye_box: scale_box(lm.right_eye_box),
        left_pupil: scale_pt(lm.left_pupil),
        right_pupil: scale_pt(lm.right_pupil),
        mouth_center: scale_pt(lm.mouth_center),
        mouth_width: (lm.mouth_width * sx).max(2.0),
        neck_box: scale_box(lm.neck_box),
        shoulder_y: lm.shoulder_y * sy,
        accessory_boxes: lm.accessory_boxes.iter().copied().map(scale_box).collect(),
    }
}

// ============================================================================
// Pixel Alignment, Alpha Fringe Cleanup & Semantic Helpers (checked arithmetic)
// ============================================================================

fn checked_rgba_len(width: u32, height: u32) -> Option<(usize, usize, usize)> {
    if width == 0
        || height == 0
        || width > MAX_DECOMPOSE_INPUT_DIM
        || height > MAX_DECOMPOSE_INPUT_DIM
    {
        return None;
    }
    let w = width as usize;
    let h = height as usize;
    let total = w.checked_mul(h)?;
    let bytes = total.checked_mul(4)?;
    Some((w, h, bytes))
}

/// Compute alpha coverage ratio `[0.0..=1.0]` over layer bounds using checked arithmetic.
pub fn compute_alpha_coverage(rgba: &[u8], width: u32, height: u32) -> f32 {
    let Some((_, _, expected_bytes)) = checked_rgba_len(width, height) else {
        return 0.0;
    };
    if rgba.len() != expected_bytes {
        return 0.0;
    }
    let total = expected_bytes / 4;
    let non_empty = rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
    (non_empty as f32 / total as f32).clamp(0.0, 1.0)
}

/// Decontaminate semi-transparent alpha edges (`0 < alpha < 245`) by propagating foreground RGB
/// from nearby opaque neighbors while preserving exact alpha. Returns ratio of modified pixels.
pub fn clean_alpha_fringe_v5(rgba: &mut [u8], width: u32, height: u32) -> f32 {
    let Some((w, h, expected_bytes)) = checked_rgba_len(width, height) else {
        return 0.0;
    };
    if rgba.len() != expected_bytes {
        return 0.0;
    }
    let src = rgba.to_vec();
    let mut modified = 0usize;
    let mut fg_count = 0usize;

    for y in 0..h {
        let y0 = y.saturating_sub(2);
        let y1 = (y + 2).min(h - 1);
        for x in 0..w {
            let idx = (y * w + x) * 4;
            let a = src[idx + 3];
            if a == 0 {
                continue;
            }
            fg_count += 1;
            if a >= 245 {
                continue;
            }
            let x0 = x.saturating_sub(2);
            let x1 = (x + 2).min(w - 1);
            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_w = 0.0f32;
            for ny in y0..=y1 {
                let dy = ny as isize - y as isize;
                for nx in x0..=x1 {
                    let dx = nx as isize - x as isize;
                    let nidx = (ny * w + nx) * 4;
                    let na = src[nidx + 3];
                    if na >= 240 {
                        let d2 = (dx * dx + dy * dy) as f32;
                        let wt = (na as f32 / 255.0) / (1.0 + d2);
                        sum_r += src[nidx] as f32 * wt;
                        sum_g += src[nidx + 1] as f32 * wt;
                        sum_b += src[nidx + 2] as f32 * wt;
                        sum_w += wt;
                    }
                }
            }
            if sum_w > 1e-4 {
                let nr = (sum_r / sum_w).clamp(0.0, 255.0).round() as u8;
                let ng = (sum_g / sum_w).clamp(0.0, 255.0).round() as u8;
                let nb = (sum_b / sum_w).clamp(0.0, 255.0).round() as u8;
                if nr != rgba[idx] || ng != rgba[idx + 1] || nb != rgba[idx + 2] {
                    rgba[idx] = nr;
                    rgba[idx + 1] = ng;
                    rgba[idx + 2] = nb;
                    modified += 1;
                }
            }
        }
    }

    if fg_count == 0 {
        0.0
    } else {
        (modified as f32 / fg_count as f32).clamp(0.0, 1.0)
    }
}

/// Fill interior enclosed alpha cavities (1px or multi-pixel holes not touching image borders).
fn fill_interior_alpha_cavities(rgba: &mut [u8], width: u32, height: u32) {
    let Some((w, h, expected_bytes)) = checked_rgba_len(width, height) else {
        return;
    };
    if w < 3 || h < 3 || rgba.len() != expected_bytes {
        return;
    }

    let mut exterior = vec![false; w * h];
    let mut queue = std::collections::VecDeque::new();
    let mut seed = |x: usize, y: usize| {
        let p = y * w + x;
        if !exterior[p] && rgba[p * 4 + 3] <= 16 {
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
                if !exterior[p] && rgba[p * 4 + 3] <= 16 {
                    exterior[p] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
    }

    // Iteratively fill interior cavities from surrounding opaque neighbor colors.
    let src = rgba.to_vec();
    for y in 1..(h - 1) {
        for x in 1..(w - 1) {
            let p = y * w + x;
            if exterior[p] || src[p * 4 + 3] > 16 {
                continue;
            }
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut cnt = 0u32;
            for ny in y.saturating_sub(2)..=(y + 2).min(h - 1) {
                for nx in x.saturating_sub(2)..=(x + 2).min(w - 1) {
                    let ni = (ny * w + nx) * 4;
                    if src[ni + 3] >= 200 {
                        sr += src[ni] as u32;
                        sg += src[ni + 1] as u32;
                        sb += src[ni + 2] as u32;
                        cnt += 1;
                    }
                }
            }
            if cnt > 0 {
                rgba[p * 4] = (sr / cnt) as u8;
                rgba[p * 4 + 1] = (sg / cnt) as u8;
                rgba[p * 4 + 2] = (sb / cnt) as u8;
                rgba[p * 4 + 3] = 255;
            }
        }
    }
}

/// Compute normalized cross-correlation (NCC) in `[0.0..=1.0]` between a layer's opaque luminance
/// and the corresponding region of the source canvas. Returns `None` when there are insufficient
/// verifiable overlapping samples (never returns a fake `1.0`).
pub fn compute_layer_source_alignment_ncc_excluding(
    source: &RgbaImage,
    layer_rgba: &[u8],
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    exclude_inpaint_bbox: Option<[i32; 4]>,
) -> Option<f32> {
    let (lw, lh, expected_bytes) = checked_rgba_len(width, height)?;
    if layer_rgba.len() != expected_bytes {
        return None;
    }
    let cw = source.width() as i64;
    let ch = source.height() as i64;

    let step = ((lw.max(lh)) / 64).max(1);
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut sum_abs_diff = 0.0f64;

    for ly in (0..lh).step_by(step) {
        let sy = (top as i64) + (ly as i64);
        if sy < 0 || sy >= ch {
            continue;
        }
        for lx in (0..lw).step_by(step) {
            let sx = (left as i64) + (lx as i64);
            if sx < 0 || sx >= cw {
                continue;
            }
            if let Some(ex) = exclude_inpaint_bbox {
                if sx >= ex[0] as i64
                    && sx < ex[2] as i64
                    && sy >= ex[1] as i64
                    && sy < ex[3] as i64
                {
                    continue;
                }
            }
            let idx = (ly * lw + lx) * 4;
            if layer_rgba[idx + 3] < 200 {
                continue;
            }
            let spx = source.get_pixel(sx as u32, sy as u32);
            if spx[3] < 40 {
                continue;
            }
            let llum = 0.299 * layer_rgba[idx] as f64
                + 0.587 * layer_rgba[idx + 1] as f64
                + 0.114 * layer_rgba[idx + 2] as f64;
            let slum = 0.299 * spx[0] as f64 + 0.587 * spx[1] as f64 + 0.114 * spx[2] as f64;
            xs.push(llum);
            ys.push(slum);
            sum_abs_diff += (llum - slum).abs();
        }
    }

    if xs.len() < 4 {
        return None;
    }

    let n = xs.len() as f64;
    let mean_x = xs.iter().sum::<f64>() / n;
    let mean_y = ys.iter().sum::<f64>() / n;
    let mut num = 0.0f64;
    let mut vx = 0.0f64;
    let mut vy = 0.0f64;
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let dx = x - mean_x;
        let dy = y - mean_y;
        num += dx * dy;
        vx += dx * dx;
        vy += dy * dy;
    }
    let denom = (vx * vy).sqrt();
    if denom < 1e-4 {
        let mae = (sum_abs_diff / n) / 255.0;
        return Some((1.0 - mae as f32).clamp(0.0, 1.0));
    }
    Some(((num / denom) as f32).clamp(0.0, 1.0))
}

/// Public convenience wrapper returning `0.0` (unverifiable) when overlap is insufficient.
pub fn compute_layer_source_alignment_ncc(
    source: &RgbaImage,
    layer_rgba: &[u8],
    left: i32,
    top: i32,
    width: u32,
    height: u32,
) -> f32 {
    compute_layer_source_alignment_ncc_excluding(
        source,
        layer_rgba,
        left,
        top,
        width,
        height,
        None,
    )
    .unwrap_or(0.0)
}

pub fn infer_side_from_semantic(part: SemanticPart) -> BodySide {
    use SemanticPart::*;
    match part {
        HairBackLeft
        | HairSideLeft
        | HairSideInnerLeft
        | HairSideOuterLeft
        | HairFrontLeft
        | ShoulderCapLeft
        | ArmUpperLeft
        | ArmForearmLeft
        | SleeveCuffLeft
        | ArmWristLeft
        | HandLeft
        | EarLeft
        | CatEarLeft
        | CatEarBackLeft
        | CatEarTuftLeft
        | EyebrowLeft
        | EyeWhiteLeft
        | EyeScleraShadowLeft
        | EyeIrisLeft
        | EyePupilLeft
        | EyeHighlightLeft
        | EyeLashLeft
        | EyeLashLowerLeft
        | EyelidSkinUpperLeft
        | EyelidSkinLowerLeft
        | EyelidCreaseLeft => BodySide::Left,
        HairBackRight
        | HairSideRight
        | HairSideInnerRight
        | HairSideOuterRight
        | HairFrontRight
        | ShoulderCapRight
        | ArmUpperRight
        | ArmForearmRight
        | SleeveCuffRight
        | ArmWristRight
        | HandRight
        | EarRight
        | CatEarRight
        | CatEarBackRight
        | CatEarTuftRight
        | EyebrowRight
        | EyeWhiteRight
        | EyeScleraShadowRight
        | EyeIrisRight
        | EyePupilRight
        | EyeHighlightRight
        | EyeLashRight
        | EyeLashLowerRight
        | EyelidSkinUpperRight
        | EyelidSkinLowerRight
        | EyelidCreaseRight => BodySide::Right,
        HandGestureSlot { side, .. } => side,
        _ => BodySide::Center,
    }
}

pub fn canonical_z_order(part: SemanticPart, fallback_z: i32) -> i32 {
    if part.is_hair_back() {
        10
    } else if part == SemanticPart::Body || part.is_skirt() || part.is_arm() {
        20
    } else if part == SemanticPart::Neck || part == SemanticPart::NeckShadow {
        30
    } else if part.is_ear() || part.is_cat_ear() {
        35
    } else if part == SemanticPart::Face {
        40
    } else if part == SemanticPart::Blush || part == SemanticPart::Nose {
        44
    } else if part == SemanticPart::MouthInterior {
        46
    } else if part.is_teeth() || part == SemanticPart::Tongue {
        48
    } else if part == SemanticPart::MouthLip || part.is_mouth_skin() {
        50
    } else if part.is_eye_white() {
        52
    } else if part.is_eye_sclera_shadow() {
        54
    } else if part.is_eye_iris() {
        56
    } else if part.is_eye_pupil() {
        58
    } else if part.is_eye_highlight() {
        59
    } else if part.is_eye_lash() || part.is_eyelid_skin() || part.is_eyelid_crease() {
        62
    } else if part.is_eyebrow() {
        66
    } else if part == SemanticPart::HairShadow {
        68
    } else if part.is_hair_side() {
        70
    } else if part.is_hair_front() {
        76
    } else if matches!(part, SemanticPart::Accessory | SemanticPart::AccessoryChain) {
        82
    } else {
        fallback_z
    }
}

fn canonical_layer_id(part: SemanticPart, raw_name: &str, idx: usize) -> String {
    let tag = match part {
        SemanticPart::Face => "face",
        SemanticPart::Body => "body",
        SemanticPart::Neck => "neck",
        SemanticPart::HairBack => "hair_back",
        SemanticPart::HairBackLeft => "hair_back_left",
        SemanticPart::HairBackCenter => "hair_back_center",
        SemanticPart::HairBackRight => "hair_back_right",
        SemanticPart::HairFront | SemanticPart::HairFrontCenter => "hair_front",
        SemanticPart::HairFrontLeft => "hair_front_left",
        SemanticPart::HairFrontRight => "hair_front_right",
        SemanticPart::HairSide => "hair_side",
        SemanticPart::HairSideLeft => "hair_side_left",
        SemanticPart::HairSideRight => "hair_side_right",
        SemanticPart::EyeWhite => "eye_white",
        SemanticPart::EyeWhiteLeft => "eye_white_left",
        SemanticPart::EyeWhiteRight => "eye_white_right",
        SemanticPart::EyeIris => "eye_iris",
        SemanticPart::EyeIrisLeft => "eye_iris_left",
        SemanticPart::EyeIrisRight => "eye_iris_right",
        SemanticPart::EyeLash => "eye_lash",
        SemanticPart::EyeLashLeft => "eye_lash_left",
        SemanticPart::EyeLashRight => "eye_lash_right",
        SemanticPart::Eyebrow => "eyebrow",
        SemanticPart::EyebrowLeft => "eyebrow_left",
        SemanticPart::EyebrowRight => "eyebrow_right",
        SemanticPart::MouthInterior => "mouth_interior",
        SemanticPart::MouthLip => "mouth_lip",
        SemanticPart::Teeth | SemanticPart::TeethUpper => "teeth",
        SemanticPart::Tongue => "tongue",
        SemanticPart::Nose => "nose",
        SemanticPart::Blush => "blush",
        _ => {
            let safe: String = raw_name
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '_'
                    }
                })
                .collect();
            let trimmed = safe.trim_matches('_');
            if trimmed.is_empty() {
                return format!("layer_{idx:02}");
            }
            return trimmed.to_string();
        }
    };
    tag.to_string()
}

fn requires_facial_anchor(part: SemanticPart) -> bool {
    part.is_eye_white()
        || part.is_eye_iris()
        || matches!(part, SemanticPart::MouthInterior | SemanticPart::MouthLip)
}

fn infer_default_mask_target(part: SemanticPart, side: BodySide) -> Option<String> {
    if part.is_eye_iris() || part.is_eye_pupil() || part.is_eye_highlight() {
        match side {
            BodySide::Left => Some("eye_white_left".into()),
            BodySide::Right => Some("eye_white_right".into()),
            BodySide::Center => Some("eye_white".into()),
        }
    } else if part.is_teeth() || part == SemanticPart::Tongue {
        Some("mouth_interior".into())
    } else {
        None
    }
}

fn anchor_for_semantic(
    part: SemanticPart,
    side: BodySide,
    lm: &AnimeFaceLandmarks,
) -> Option<[f32; 2]> {
    if part.is_eye_white() || part.is_eye_iris() || part.is_eye_pupil() {
        match side {
            BodySide::Left => Some(lm.left_pupil),
            BodySide::Right => Some(lm.right_pupil),
            BodySide::Center => Some([
                (lm.left_pupil[0] + lm.right_pupil[0]) * 0.5,
                (lm.left_pupil[1] + lm.right_pupil[1]) * 0.5,
            ]),
        }
    } else if matches!(part, SemanticPart::MouthInterior | SemanticPart::MouthLip) {
        Some(lm.mouth_center)
    } else {
        None
    }
}

fn derive_face_anchors_from_layers(layers: &[LayerSpecV5]) -> Option<FaceAnchorSetV5> {
    let left_eye = layers
        .iter()
        .find(|l| matches!(l.semantic, SemanticPart::EyeWhiteLeft | SemanticPart::EyeIrisLeft));
    let right_eye = layers
        .iter()
        .find(|l| matches!(l.semantic, SemanticPart::EyeWhiteRight | SemanticPart::EyeIrisRight));
    let mouth = layers
        .iter()
        .find(|l| matches!(l.semantic, SemanticPart::MouthLip | SemanticPart::MouthInterior));

    let (le, re, mo) = (left_eye?, right_eye?, mouth?);
    let box_to_f32 = |b: [i32; 4]| [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32];
    let center_of = |b: [i32; 4]| [(b[0] + b[2]) as f32 * 0.5, (b[1] + b[3]) as f32 * 0.5];

    Some(FaceAnchorSetV5 {
        left_eye_center: le.required_anchor.unwrap_or_else(|| center_of(le.bbox)),
        right_eye_center: re.required_anchor.unwrap_or_else(|| center_of(re.bbox)),
        left_eye_box: box_to_f32(le.bbox),
        right_eye_box: box_to_f32(re.bbox),
        mouth_center: mo.required_anchor.unwrap_or_else(|| center_of(mo.bbox)),
        mouth_width: (mo.bbox[2] - mo.bbox[0]).max(4) as f32,
    })
}
