//! Wave 10-A: Explicit `.soulrig` v5 Binary Container (`SOULRIG5`, version `5.0`)
//! with executable publish trust boundary and legacy `SOULRIG1` compatibility.
//!
//! Hardened per Wave 10 R1 Red-Team Audit (P1 #13, #14 & P2 #5):
//! - Bounded file reading (`MAX_CONTAINER_FILE_BYTES`) + zero-copy streaming `Sha256Hasher`;
//! - Symmetric read/write chunk & total decoded size limits, strict minor version & flags check,
//!   duplicate chunk rejection, and non-overlapping payload range verification;
//! - Secondary texture header decode bounds (`MAX_V5_TEXTURE_DIM`, per-texture & total pixel caps,
//!   and exact match against declared IR texture dimensions);
//! - Executable publish trust boundary: `write_soulrig_v5_bytes` independently re-verifies layer
//!   `pixel_sha256`, `QaGateReport.asset_digest_sha256`, and all 5 blocking QA gate categories;
//!   `read_soulrig_v5_bytes` rejects contradictory draft/publishable flags and tampered pixels;
//! - Dedicated strict production loader `load_publishable_soulrig` / `load_publishable_soulrig_file`
//!   rejecting drafts, legacy v1 without QA evidence, or mismatched digests, while preserving
//!   `load_any_soulrig` for explicit editor draft/legacy loading.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::Path;

use chrono::Utc;
use crc32fast::Hasher as Crc32;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use image::ImageReader;
use serde::{Deserialize, Serialize};

use crate::container::{
    MAX_CHUNK_COUNT, MAX_CHUNK_UNCOMPRESSED_BYTES, MAX_CONTAINER_TOTAL_BYTES, SOULRIG_MAGIC,
    read_soulrig_bytes, reject_existing_symlink,
};
use crate::decomposer_v5::{LayerSemanticManifestV5, Sha256Hasher, sha256_hex};
use crate::ir::{SOULRIG_SCHEMA_VERSION, SoulRigDocument};
use crate::qa_gate::{QaGateReport, RgbaLayerData, compute_qa_asset_digest};
use crate::{Result, RigError};

pub const SOULRIG5_MAGIC: &[u8; 8] = b"SOULRIG5";
pub const CONTAINER_V5_VERSION_MAJOR: u16 = 5;
pub const CONTAINER_V5_VERSION_MINOR: u16 = 0;
pub const CONTAINER_V5_FORMAT_VERSION: &str = "5.0";
const HEADER_V5_LEN: usize = 64;

/// Maximum on-disk container file size allowed before reading (128 MiB).
pub const MAX_CONTAINER_FILE_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum decoded single texture dimension (pixels).
pub const MAX_V5_TEXTURE_DIM: u32 = 8192;
/// Maximum decoded pixels for a single `TEX0` texture (16M px = 64 MiB RGBA).
pub const MAX_V5_SINGLE_TEXTURE_PIXELS: usize = 16_000_000;
/// Maximum cumulative decoded pixels across all `TEX0` textures in one container (64M px = 256 MiB RGBA).
pub const MAX_V5_TOTAL_DECODED_TEXTURE_PIXELS: usize = 64_000_000;

pub const FLAG_DRAFT_UNVERIFIED: u32 = 1 << 0;
pub const FLAG_HAS_PSD_INTEROP: u32 = 1 << 1;
pub const FLAG_HAS_INOCHI2D_INTEROP: u32 = 1 << 2;
const KNOWN_V5_FLAGS: u32 =
    FLAG_DRAFT_UNVERIFIED | FLAG_HAS_PSD_INTEROP | FLAG_HAS_INOCHI2D_INTEROP;

const CHUNK_HDR5: [u8; 4] = *b"HDR5";
const CHUNK_IR01: [u8; 4] = *b"IR01";
const CHUNK_TEX0: [u8; 4] = *b"TEX0";
const CHUNK_LAY5: [u8; 4] = *b"LAY5";
const CHUNK_PSD0: [u8; 4] = *b"PSD0";

const COMP_RAW: u8 = 0;
const COMP_ZLIB: u8 = 1;

/// Interoperability metadata for PSD / Inochi2D / Live2D exchange targets.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InteropMetadataV5 {
    #[serde(default)]
    pub psd_embedded: bool,
    #[serde(default)]
    pub psd_layer_count: usize,
    /// Defaults to `false` until an explicit Inochi2D target/export mapping is declared.
    #[serde(default)]
    pub inochi2d_compatible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inochi2d_schema_target: Option<String>,
    /// Explicitly documented unsupported features when exporting to external runtimes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_features: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for InteropMetadataV5 {
    fn default() -> Self {
        Self {
            psd_embedded: false,
            psd_layer_count: 0,
            inochi2d_compatible: false,
            inochi2d_schema_target: None,
            unsupported_features: Vec::new(),
            extra: BTreeMap::new(),
        }
    }
}

/// Canonical JSON header embedded inside `.soulrig` v5 (`HDR5` chunk).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SoulRigV5Header {
    pub format_version: String,
    pub ir_schema: String,
    pub draft_unverified: bool,
    pub packed_at: String,
    pub manifest_v5: LayerSemanticManifestV5,
    pub qa_report: QaGateReport,
    pub interop_meta: InteropMetadataV5,
}

#[derive(Debug, Clone)]
pub struct PackV5Options {
    /// When `false` (default), packing refuses any asset that fails independent QA/digest verification.
    /// When `true`, allows packing a draft while stamping `draft_unverified: true` in both header flags and JSON.
    pub allow_draft_unverified: bool,
    /// Compress `LAY5` RGBA layer atlas chunks with Zlib (default `true`).
    pub compress_layers: bool,
    /// Optional embedded Adobe PSD exchange bytes (`PSD0` chunk).
    pub include_psd_bytes: Option<Vec<u8>>,
    /// PSD / Inochi2D interoperability metadata.
    pub interop_meta: InteropMetadataV5,
}

impl Default for PackV5Options {
    fn default() -> Self {
        Self {
            allow_draft_unverified: false,
            compress_layers: true,
            include_psd_bytes: None,
            interop_meta: InteropMetadataV5::default(),
        }
    }
}

/// Decoded `.soulrig` v5 package.
#[derive(Debug, Clone)]
pub struct SoulRigV5Package {
    pub header: SoulRigV5Header,
    pub document: SoulRigDocument,
    pub layers_rgba: HashMap<String, RgbaLayerData>,
    pub psd_bytes: Option<Vec<u8>>,
    pub header_flags: u32,
}

/// Unified container loader output supporting BOTH `SOULRIG5` v5 and legacy `SOULRIG1` v1.
#[derive(Debug, Clone)]
pub struct LoadedSoulRig {
    pub format_version: String,
    pub legacy_v1: bool,
    pub draft_unverified: bool,
    pub document: SoulRigDocument,
    pub v5_header: Option<SoulRigV5Header>,
    pub layers_rgba: HashMap<String, RgbaLayerData>,
    pub psd_bytes: Option<Vec<u8>>,
}

struct PendingChunk {
    kind: [u8; 4],
    compression: u8,
    name: String,
    stored: Vec<u8>,
    uncompressed_len: u64,
    crc32: u32,
}

fn crc32_of(bytes: &[u8]) -> u32 {
    let mut h = Crc32::new();
    h.update(bytes);
    h.finalize()
}

fn zlib_compress(raw: &[u8]) -> Result<Vec<u8>> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(raw)
        .map_err(|e| RigError::Container(format!("v5 zlib compress failed: {e}")))?;
    enc.finish()
        .map_err(|e| RigError::Container(format!("v5 zlib finish failed: {e}")))
}

fn zlib_decompress(data: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    if expected_len > MAX_CHUNK_UNCOMPRESSED_BYTES {
        return Err(RigError::Container(format!(
            "v5 chunk uncompressed length {expected_len} exceeds limit {MAX_CHUNK_UNCOMPRESSED_BYTES}"
        )));
    }
    let dec = ZlibDecoder::new(data);
    let mut limited = dec.take((expected_len as u64).saturating_add(1));
    let mut out = Vec::with_capacity(expected_len.min(1024 * 1024));
    limited
        .read_to_end(&mut out)
        .map_err(|e| RigError::Container(format!("v5 zlib decompress failed: {e}")))?;
    if out.len() > expected_len {
        return Err(RigError::Container(format!(
            "v5 zlib decompression exceeded declared length {expected_len} (possible zip bomb)"
        )));
    }
    if out.len() != expected_len {
        return Err(RigError::Container(format!(
            "v5 decompressed length mismatch: got {}, expected {expected_len}",
            out.len()
        )));
    }
    Ok(out)
}

fn encode_layer_chunk(layer: &RgbaLayerData) -> Result<Vec<u8>> {
    let Some((_, _, px)) = layer.validated_dims() else {
        return Err(RigError::Container(format!(
            "layer RGBA invalid dims {}x{} or byte len {}",
            layer.width,
            layer.height,
            layer.rgba.len()
        )));
    };
    let expected = px
        .checked_mul(4)
        .ok_or_else(|| RigError::Container("layer RGBA byte len overflow".into()))?;
    if layer.rgba.len() != expected {
        return Err(RigError::Container(format!(
            "layer RGBA byte len {} != {expected}",
            layer.rgba.len()
        )));
    }
    let mut raw = Vec::with_capacity(16 + layer.rgba.len());
    raw.extend_from_slice(&layer.left.to_le_bytes());
    raw.extend_from_slice(&layer.top.to_le_bytes());
    raw.extend_from_slice(&layer.width.to_le_bytes());
    raw.extend_from_slice(&layer.height.to_le_bytes());
    raw.extend_from_slice(&layer.rgba);
    Ok(raw)
}

fn decode_layer_chunk(raw: &[u8], name: &str) -> Result<RgbaLayerData> {
    if raw.len() < 16 {
        return Err(RigError::Container(format!(
            "v5 layer chunk '{name}' truncated (< 16B header)"
        )));
    }
    let left = i32::from_le_bytes(raw[0..4].try_into().unwrap());
    let top = i32::from_le_bytes(raw[4..8].try_into().unwrap());
    let width = u32::from_le_bytes(raw[8..12].try_into().unwrap());
    let height = u32::from_le_bytes(raw[12..16].try_into().unwrap());
    if width == 0 || height == 0 || width > MAX_V5_TEXTURE_DIM || height > MAX_V5_TEXTURE_DIM {
        return Err(RigError::Container(format!(
            "v5 layer '{name}' dims {width}x{height} out of allowed range 1..={MAX_V5_TEXTURE_DIM}"
        )));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| RigError::Container(format!("layer '{name}' dims overflow")))?;
    if raw.len() - 16 != expected {
        return Err(RigError::Container(format!(
            "layer '{name}' RGBA payload len {} != expected {}",
            raw.len() - 16,
            expected
        )));
    }
    Ok(RgbaLayerData {
        left,
        top,
        width,
        height,
        rgba: raw[16..].to_vec(),
    })
}

/// Validate decoded header dimensions of every `TEX0` PNG texture against safety limits
/// and declared `SoulRigDocument` dimensions before full pixel decoding.
fn validate_doc_textures_secondary_bounds(doc: &SoulRigDocument) -> Result<()> {
    let mut total_pixels: usize = 0;
    for tex in &doc.textures {
        if tex.width == 0
            || tex.height == 0
            || tex.width > MAX_V5_TEXTURE_DIM
            || tex.height > MAX_V5_TEXTURE_DIM
        {
            return Err(RigError::Container(format!(
                "texture '{}' declared dimensions {}x{} out of bounds 1..={MAX_V5_TEXTURE_DIM}",
                tex.id, tex.width, tex.height
            )));
        }
        let (eff_w, eff_h) = if !tex.png_bytes.is_empty() {
            let (dw, dh) = ImageReader::new(Cursor::new(&tex.png_bytes))
                .with_guessed_format()
                .map_err(|e| {
                    RigError::Container(format!("texture '{}' format guess failed: {e}", tex.id))
                })?
                .into_dimensions()
                .map_err(|e| {
                    RigError::Container(format!(
                        "texture '{}' header dimension parse failed: {e}",
                        tex.id
                    ))
                })?;
            if dw != tex.width || dh != tex.height {
                return Err(RigError::Container(format!(
                    "texture '{}' header dimensions {}x{} mismatch declared {}x{}",
                    tex.id, dw, dh, tex.width, tex.height
                )));
            }
            (dw, dh)
        } else {
            (tex.width, tex.height)
        };

        let px = (eff_w as usize)
            .checked_mul(eff_h as usize)
            .ok_or_else(|| RigError::Container(format!("texture '{}' pixel overflow", tex.id)))?;
        if px > MAX_V5_SINGLE_TEXTURE_PIXELS {
            return Err(RigError::Container(format!(
                "texture '{}' decoded pixel count {px} exceeds per-texture limit {MAX_V5_SINGLE_TEXTURE_PIXELS}",
                tex.id
            )));
        }
        total_pixels = total_pixels.checked_add(px).ok_or_else(|| {
            RigError::Container("cumulative texture pixel count overflow".into())
        })?;
        if total_pixels > MAX_V5_TOTAL_DECODED_TEXTURE_PIXELS {
            return Err(RigError::Container(format!(
                "cumulative decoded texture pixels {total_pixels} exceeds container limit {MAX_V5_TOTAL_DECODED_TEXTURE_PIXELS}"
            )));
        }
    }
    Ok(())
}

/// Verify that every manifest layer's `pixel_sha256` matches the actual RGBA bytes in `layers_rgba`.
fn verify_manifest_layer_hashes(
    manifest: &LayerSemanticManifestV5,
    layers_rgba: &HashMap<String, RgbaLayerData>,
) -> Result<()> {
    for spec in &manifest.layers {
        let Some(img) = layers_rgba.get(&spec.id) else {
            return Err(RigError::Container(format!(
                "manifest layer '{}' is missing its RGBA payload",
                spec.id
            )));
        };
        if img.validated_dims().is_none() {
            return Err(RigError::Container(format!(
                "manifest layer '{}' has corrupt RGBA buffer ({}x{}, {} bytes)",
                spec.id,
                img.width,
                img.height,
                img.rgba.len()
            )));
        }
        let actual_sha = sha256_hex(&img.rgba);
        if actual_sha != spec.pixel_sha256 {
            return Err(RigError::Container(format!(
                "manifest layer '{}' pixel_sha256 mismatch: manifest={} actual={}",
                spec.id, spec.pixel_sha256, actual_sha
            )));
        }
    }
    Ok(())
}

/// Independently check whether `(doc, manifest, qa_report, layers_rgba)` satisfies the strict
/// publish trust boundary. Returns `Ok(())` if publishable, or `Err(reason)` explaining why not.
fn verify_publish_trust_boundary(
    doc: &SoulRigDocument,
    manifest: &LayerSemanticManifestV5,
    qa_report: &QaGateReport,
    layers_rgba: &HashMap<String, RgbaLayerData>,
) -> std::result::Result<(), String> {
    if !qa_report.has_all_blocking_gates_passed() {
        return Err(format!(
            "QA gate failed or incomplete ({} blocking failure(s), {} repair ticket(s))",
            qa_report.blocking_failure_count(),
            qa_report.repair_tickets.len()
        ));
    }
    if let Err(err) = verify_manifest_layer_hashes(manifest, layers_rgba) {
        return Err(format!("layer pixel hash verification failed: {err}"));
    }
    let expected_digest = compute_qa_asset_digest(manifest, layers_rgba, Some(doc));
    if qa_report.asset_digest_sha256 != expected_digest {
        return Err(format!(
            "QA report asset_digest_sha256 mismatch (report='{}', actual='{}'); report does not match packed asset",
            qa_report.asset_digest_sha256, expected_digest
        ));
    }
    Ok(())
}

/// Pack a `.soulrig` v5 (`SOULRIG5`) binary container.
///
/// Enforces an executable publish trust boundary: independently verifies all 5 blocking QA gates,
/// layer pixel SHA-256 hashes, and `qa_report.asset_digest_sha256` against the actual asset.
/// Refuses to pack when verification fails unless `options.allow_draft_unverified == true`, in
/// which case `draft_unverified: true` is stamped into both binary flags and JSON header.
pub fn write_soulrig_v5_bytes(
    doc: &SoulRigDocument,
    manifest: &LayerSemanticManifestV5,
    qa_report: &QaGateReport,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    options: &PackV5Options,
) -> Result<Vec<u8>> {
    doc.validate()?;
    manifest.validate()?;
    validate_doc_textures_secondary_bounds(doc)?;

    let trust_check = verify_publish_trust_boundary(doc, manifest, qa_report, layers_rgba);
    let draft_unverified = match trust_check {
        Ok(()) => false,
        Err(reason) => {
            if !options.allow_draft_unverified {
                return Err(RigError::Container(format!(
                    "refusing to pack .soulrig v5: {reason}; set allow_draft_unverified=true to export an unverified draft"
                )));
            }
            true
        }
    };

    let mut interop = options.interop_meta.clone();
    interop.psd_embedded = options.include_psd_bytes.is_some();
    if interop.psd_layer_count == 0 {
        interop.psd_layer_count = manifest.layers.len();
    }
    // Never advertise Inochi2D compatibility without an explicit target schema declaration.
    if interop.inochi2d_compatible && interop.inochi2d_schema_target.is_none() {
        return Err(RigError::Container(
            "interop_meta.inochi2d_compatible=true requires an explicit inochi2d_schema_target"
                .into(),
        ));
    }

    let mut stored_qa_report = qa_report.clone();
    if draft_unverified {
        // Ensure a draft container can NEVER carry a contradictory `publishable: true` flag.
        stored_qa_report.publishable = false;
    }

    let header = SoulRigV5Header {
        format_version: CONTAINER_V5_FORMAT_VERSION.to_string(),
        ir_schema: if doc.schema_version.is_empty() {
            SOULRIG_SCHEMA_VERSION.to_string()
        } else {
            doc.schema_version.clone()
        },
        draft_unverified,
        packed_at: Utc::now().to_rfc3339(),
        manifest_v5: manifest.clone(),
        qa_report: stored_qa_report,
        interop_meta: interop.clone(),
    };

    let header_raw = serde_json::to_vec(&header)
        .map_err(|e| RigError::Container(format!("serialize HDR5 failed: {e}")))?;
    let header_crc = crc32_of(&header_raw);
    let header_comp = zlib_compress(&header_raw)?;

    let mut stripped = doc.clone();
    for tex in &mut stripped.textures {
        tex.png_bytes.clear();
    }
    let ir_raw = serde_json::to_vec(&stripped)
        .map_err(|e| RigError::Container(format!("serialize IR01 failed: {e}")))?;
    let ir_crc = crc32_of(&ir_raw);
    let ir_comp = zlib_compress(&ir_raw)?;

    let mut chunks = Vec::with_capacity(3 + doc.textures.len() + layers_rgba.len());
    chunks.push(PendingChunk {
        kind: CHUNK_HDR5,
        compression: COMP_ZLIB,
        name: "header.v5.json".to_string(),
        uncompressed_len: header_raw.len() as u64,
        crc32: header_crc,
        stored: header_comp,
    });
    chunks.push(PendingChunk {
        kind: CHUNK_IR01,
        compression: COMP_ZLIB,
        name: "rig.ir.v1.json".to_string(),
        uncompressed_len: ir_raw.len() as u64,
        crc32: ir_crc,
        stored: ir_comp,
    });

    let mut seen_tex_ids = HashSet::with_capacity(doc.textures.len());
    for tex in &doc.textures {
        if !seen_tex_ids.insert(tex.id.as_str()) {
            return Err(RigError::Container(format!(
                "duplicate texture id '{}' in SoulRigDocument",
                tex.id
            )));
        }
        let crc = crc32_of(&tex.png_bytes);
        chunks.push(PendingChunk {
            kind: CHUNK_TEX0,
            compression: COMP_RAW,
            name: tex.id.clone(),
            uncompressed_len: tex.png_bytes.len() as u64,
            crc32: crc,
            stored: tex.png_bytes.clone(),
        });
    }

    let mut layer_ids: Vec<&String> = layers_rgba.keys().collect();
    layer_ids.sort();
    for lid in layer_ids {
        let layer_data = &layers_rgba[lid];
        let raw = encode_layer_chunk(layer_data)?;
        let crc = crc32_of(&raw);
        let (comp, stored) = if options.compress_layers {
            (COMP_ZLIB, zlib_compress(&raw)?)
        } else {
            (COMP_RAW, raw.clone())
        };
        chunks.push(PendingChunk {
            kind: CHUNK_LAY5,
            compression: comp,
            name: lid.clone(),
            uncompressed_len: raw.len() as u64,
            crc32: crc,
            stored,
        });
    }

    if let Some(psd) = &options.include_psd_bytes {
        let crc = crc32_of(psd);
        let comp = zlib_compress(psd)?;
        chunks.push(PendingChunk {
            kind: CHUNK_PSD0,
            compression: COMP_ZLIB,
            name: "character.psd".to_string(),
            uncompressed_len: psd.len() as u64,
            crc32: crc,
            stored: comp,
        });
    }

    // Symmetric write-side enforcement matching reader decode budgets!
    if chunks.len() > MAX_CHUNK_COUNT {
        return Err(RigError::Container(format!(
            "v5 chunk count {} exceeds limit {MAX_CHUNK_COUNT}",
            chunks.len()
        )));
    }
    let mut total_uncompressed: usize = 0;
    for ch in &chunks {
        let ulen = usize::try_from(ch.uncompressed_len)
            .map_err(|_| RigError::Container("v5 chunk uncompressed_len overflow".into()))?;
        if ulen > MAX_CHUNK_UNCOMPRESSED_BYTES {
            return Err(RigError::Container(format!(
                "v5 chunk '{}' uncompressed length {ulen} exceeds limit {MAX_CHUNK_UNCOMPRESSED_BYTES}",
                ch.name
            )));
        }
        total_uncompressed = total_uncompressed
            .checked_add(ulen)
            .ok_or_else(|| RigError::Container("v5 total uncompressed bytes overflow".into()))?;
        if total_uncompressed > MAX_CONTAINER_TOTAL_BYTES {
            return Err(RigError::Container(format!(
                "v5 total uncompressed bytes {total_uncompressed} exceeds limit {MAX_CONTAINER_TOTAL_BYTES}"
            )));
        }
    }

    let toc_offset: u32 = HEADER_V5_LEN as u32;
    let mut toc_size: u64 = 0;
    for ch in &chunks {
        if ch.name.len() > u16::MAX as usize {
            return Err(RigError::Container("v5 chunk name too long".into()));
        }
        toc_size = toc_size
            .checked_add((4 + 1 + 2 + ch.name.len() + 8 + 8 + 8 + 4) as u64)
            .ok_or_else(|| RigError::Container("v5 TOC size overflow".into()))?;
    }

    let mut next_offset = (toc_offset as u64)
        .checked_add(toc_size)
        .ok_or_else(|| RigError::Container("v5 offset overflow".into()))?;
    let total_payload: u64 = chunks.iter().map(|c| c.stored.len() as u64).sum();
    let total_container_len = next_offset
        .checked_add(total_payload)
        .ok_or_else(|| RigError::Container("v5 container total length overflow".into()))?;
    if total_container_len > MAX_CONTAINER_FILE_BYTES {
        return Err(RigError::Container(format!(
            "v5 container file size {total_container_len} exceeds limit {MAX_CONTAINER_FILE_BYTES}"
        )));
    }

    let mut body = Vec::with_capacity((toc_size + total_payload) as usize);
    for ch in &chunks {
        body.extend_from_slice(&ch.kind);
        body.push(ch.compression);
        body.extend_from_slice(&(ch.name.len() as u16).to_le_bytes());
        body.extend_from_slice(ch.name.as_bytes());
        body.extend_from_slice(&next_offset.to_le_bytes());
        body.extend_from_slice(&(ch.stored.len() as u64).to_le_bytes());
        body.extend_from_slice(&ch.uncompressed_len.to_le_bytes());
        body.extend_from_slice(&ch.crc32.to_le_bytes());
        next_offset += ch.stored.len() as u64;
    }
    for ch in &chunks {
        body.extend_from_slice(&ch.stored);
    }

    // Stream SHA-256 directly over `body` without allocating a padded copy.
    let mut hasher = Sha256Hasher::new();
    hasher.update(&body);
    let payload_sha256 = hasher.finalize();

    let mut flags: u32 = 0;
    if draft_unverified {
        flags |= FLAG_DRAFT_UNVERIFIED;
    }
    if interop.psd_embedded {
        flags |= FLAG_HAS_PSD_INTEROP;
    }
    if interop.inochi2d_compatible {
        flags |= FLAG_HAS_INOCHI2D_INTEROP;
    }

    let mut hdr24 = Vec::with_capacity(24);
    hdr24.extend_from_slice(SOULRIG5_MAGIC);
    hdr24.extend_from_slice(&CONTAINER_V5_VERSION_MAJOR.to_le_bytes());
    hdr24.extend_from_slice(&CONTAINER_V5_VERSION_MINOR.to_le_bytes());
    hdr24.extend_from_slice(&flags.to_le_bytes());
    hdr24.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    hdr24.extend_from_slice(&toc_offset.to_le_bytes());
    let hdr_crc = crc32_of(&hdr24);

    let mut out = Vec::with_capacity(HEADER_V5_LEN + body.len());
    out.extend_from_slice(&hdr24);
    out.extend_from_slice(&hdr_crc.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved
    out.extend_from_slice(&payload_sha256);
    out.extend_from_slice(&body);
    Ok(out)
}

/// Strictly decode and verify a `.soulrig` v5 (`SOULRIG5`) binary container.
pub fn read_soulrig_v5_bytes(bytes: &[u8]) -> Result<SoulRigV5Package> {
    if (bytes.len() as u64) > MAX_CONTAINER_FILE_BYTES {
        return Err(RigError::Container(format!(
            "v5 container buffer size {} exceeds limit {MAX_CONTAINER_FILE_BYTES}",
            bytes.len()
        )));
    }
    if bytes.len() < HEADER_V5_LEN {
        return Err(RigError::Container(
            "v5 container shorter than 64-byte header".into(),
        ));
    }
    if &bytes[0..8] != SOULRIG5_MAGIC {
        return Err(RigError::Container("invalid SOULRIG5 magic header".into()));
    }

    let ver_major = u16::from_le_bytes([bytes[8], bytes[9]]);
    let ver_minor = u16::from_le_bytes([bytes[10], bytes[11]]);
    if ver_major != CONTAINER_V5_VERSION_MAJOR || ver_minor != CONTAINER_V5_VERSION_MINOR {
        return Err(RigError::Container(format!(
            "unsupported v5 container version {ver_major}.{ver_minor} (expected {CONTAINER_V5_VERSION_MAJOR}.{CONTAINER_V5_VERSION_MINOR})"
        )));
    }

    let flags = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    if (flags & !KNOWN_V5_FLAGS) != 0 {
        return Err(RigError::Container(format!(
            "v5 container has unknown reserved header flags {flags:#010x}"
        )));
    }

    let chunk_count = usize::try_from(u32::from_le_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19],
    ]))
    .map_err(|_| RigError::Container("v5 chunk_count overflows usize".into()))?;
    if chunk_count > MAX_CHUNK_COUNT {
        return Err(RigError::Container(format!(
            "v5 chunk count {chunk_count} exceeds limit {MAX_CHUNK_COUNT}"
        )));
    }
    let toc_offset = usize::try_from(u32::from_le_bytes([
        bytes[20], bytes[21], bytes[22], bytes[23],
    ]))
    .map_err(|_| RigError::Container("v5 toc_offset overflows usize".into()))?;

    let expected_hdr_crc = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let actual_hdr_crc = crc32_of(&bytes[0..24]);
    if actual_hdr_crc != expected_hdr_crc {
        return Err(RigError::Container(format!(
            "v5 header CRC32 mismatch: expected {expected_hdr_crc:#010x}, got {actual_hdr_crc:#010x}"
        )));
    }

    if toc_offset != HEADER_V5_LEN || toc_offset > bytes.len() {
        return Err(RigError::Container("invalid v5 TOC offset".into()));
    }

    // Incremental O(1)-memory SHA-256 check over full payload before decompressing any chunk.
    let expected_sha = &bytes[32..64];
    let mut hasher = Sha256Hasher::new();
    hasher.update(&bytes[HEADER_V5_LEN..]);
    let actual_sha = hasher.finalize();
    if actual_sha.as_slice() != expected_sha {
        return Err(RigError::Container(
            "v5 container SHA-256 integrity checksum mismatch".into(),
        ));
    }

    struct TocEntry {
        kind: [u8; 4],
        comp: u8,
        name: String,
        offset: usize,
        stored_len: usize,
        uncomp_len: usize,
        expected_crc: u32,
    }

    let mut pos = toc_offset;
    let mut toc_entries = Vec::with_capacity(chunk_count.min(bytes.len() / 35));
    let mut total_decoded: usize = 0;
    let mut seen_kind_name: HashSet<([u8; 4], String)> = HashSet::with_capacity(chunk_count);
    let mut hdr5_count = 0usize;
    let mut ir01_count = 0usize;
    let mut psd0_count = 0usize;

    for idx in 0..chunk_count {
        let hdr_end = pos
            .checked_add(7)
            .ok_or_else(|| RigError::Container("v5 TOC cursor overflow".into()))?;
        if hdr_end > bytes.len() {
            return Err(RigError::Container(format!("truncated v5 TOC entry {idx}")));
        }
        let kind = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let comp = bytes[pos + 4];
        let name_len = u16::from_le_bytes([bytes[pos + 5], bytes[pos + 6]]) as usize;
        pos = hdr_end;

        let meta_end = pos
            .checked_add(name_len)
            .and_then(|v| v.checked_add(28))
            .ok_or_else(|| RigError::Container("v5 TOC metadata overflow".into()))?;
        if meta_end > bytes.len() {
            return Err(RigError::Container(format!(
                "truncated v5 TOC metadata for entry {idx}"
            )));
        }
        let name = std::str::from_utf8(&bytes[pos..pos + name_len])
            .map_err(|e| RigError::Container(format!("invalid UTF-8 v5 chunk name: {e}")))?
            .to_string();
        pos += name_len;

        // Reject duplicate singleton chunks and duplicate (kind, name) entries.
        match kind {
            CHUNK_HDR5 => {
                hdr5_count += 1;
                if hdr5_count > 1 {
                    return Err(RigError::Container("duplicate HDR5 chunk in TOC".into()));
                }
            }
            CHUNK_IR01 => {
                ir01_count += 1;
                if ir01_count > 1 {
                    return Err(RigError::Container("duplicate IR01 chunk in TOC".into()));
                }
            }
            CHUNK_PSD0 => {
                psd0_count += 1;
                if psd0_count > 1 {
                    return Err(RigError::Container("duplicate PSD0 chunk in TOC".into()));
                }
            }
            _ => {}
        }
        if !seen_kind_name.insert((kind, name.clone())) {
            return Err(RigError::Container(format!(
                "duplicate TOC entry for chunk '{}'",
                name
            )));
        }

        let offset = usize::try_from(u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap()))
            .map_err(|_| RigError::Container(format!("v5 chunk '{name}' offset overflow")))?;
        let stored_len =
            usize::try_from(u64::from_le_bytes(bytes[pos + 8..pos + 16].try_into().unwrap()))
                .map_err(|_| RigError::Container(format!("v5 chunk '{name}' stored_len overflow")))?;
        let uncomp_len = usize::try_from(u64::from_le_bytes(
            bytes[pos + 16..pos + 24].try_into().unwrap(),
        ))
        .map_err(|_| RigError::Container(format!("v5 chunk '{name}' uncomp_len overflow")))?;
        let expected_crc = u32::from_le_bytes(bytes[pos + 24..pos + 28].try_into().unwrap());
        pos += 28;

        if uncomp_len > MAX_CHUNK_UNCOMPRESSED_BYTES {
            return Err(RigError::Container(format!(
                "v5 chunk '{name}' uncompressed length {uncomp_len} exceeds limit {MAX_CHUNK_UNCOMPRESSED_BYTES}"
            )));
        }
        total_decoded = total_decoded
            .checked_add(uncomp_len)
            .ok_or_else(|| RigError::Container("v5 total decoded bytes overflow".into()))?;
        if total_decoded > MAX_CONTAINER_TOTAL_BYTES {
            return Err(RigError::Container(format!(
                "v5 total decoded bytes {total_decoded} exceeds limit {MAX_CONTAINER_TOTAL_BYTES}"
            )));
        }

        let end = offset
            .checked_add(stored_len)
            .ok_or_else(|| RigError::Container("v5 chunk payload end overflow".into()))?;
        if end > bytes.len() {
            return Err(RigError::Container(format!(
                "v5 chunk '{name}' payload out of bounds"
            )));
        }

        toc_entries.push(TocEntry {
            kind,
            comp,
            name,
            offset,
            stored_len,
            uncomp_len,
            expected_crc,
        });
    }

    // Verify every payload sits strictly after TOC and NO two chunks overlap!
    let toc_end = pos;
    let mut ranges: Vec<(usize, usize, &str)> = toc_entries
        .iter()
        .map(|e| (e.offset, e.offset + e.stored_len, e.name.as_str()))
        .collect();
    ranges.sort_by_key(|&(start, end, _)| (start, end));
    let mut prev_end = toc_end;
    for (start, end, name) in ranges {
        if start < toc_end {
            return Err(RigError::Container(format!(
                "v5 chunk '{name}' payload overlaps TOC (start={start} < toc_end={toc_end})"
            )));
        }
        if start < prev_end {
            return Err(RigError::Container(format!(
                "v5 chunk '{name}' payload overlaps previous chunk (start={start} < prev_end={prev_end})"
            )));
        }
        prev_end = end;
    }

    let mut hdr5_bytes: Option<Vec<u8>> = None;
    let mut ir01_bytes: Option<Vec<u8>> = None;
    let mut tex_map: HashMap<String, Vec<u8>> = HashMap::new();
    let mut layers_rgba: HashMap<String, RgbaLayerData> = HashMap::new();
    let mut psd_bytes: Option<Vec<u8>> = None;

    for entry in toc_entries {
        let slice = &bytes[entry.offset..entry.offset + entry.stored_len];
        let payload = match entry.comp {
            COMP_RAW => {
                if slice.len() != entry.uncomp_len {
                    return Err(RigError::Container(format!(
                        "v5 raw chunk '{}' length mismatch",
                        entry.name
                    )));
                }
                slice.to_vec()
            }
            COMP_ZLIB => zlib_decompress(slice, entry.uncomp_len)?,
            other => {
                return Err(RigError::Container(format!(
                    "unsupported compression codec {other} in v5 chunk '{}'",
                    entry.name
                )));
            }
        };

        let actual_crc = crc32_of(&payload);
        if actual_crc != entry.expected_crc {
            return Err(RigError::Container(format!(
                "v5 chunk '{}' CRC32 mismatch: expected {:#010x}, got {actual_crc:#010x}",
                entry.name, entry.expected_crc
            )));
        }

        match entry.kind {
            CHUNK_HDR5 => hdr5_bytes = Some(payload),
            CHUNK_IR01 => ir01_bytes = Some(payload),
            CHUNK_TEX0 => {
                tex_map.insert(entry.name, payload);
            }
            CHUNK_LAY5 => {
                let decoded = decode_layer_chunk(&payload, &entry.name)?;
                layers_rgba.insert(entry.name, decoded);
            }
            CHUNK_PSD0 => psd_bytes = Some(payload),
            _ => {} // Forward-compatible unknown chunks
        }
    }

    let raw_hdr = hdr5_bytes
        .ok_or_else(|| RigError::Container("missing required HDR5 header chunk".into()))?;
    let header: SoulRigV5Header = serde_json::from_slice(&raw_hdr)
        .map_err(|e| RigError::Container(format!("invalid HDR5 JSON payload: {e}")))?;

    let raw_ir = ir01_bytes
        .ok_or_else(|| RigError::Container("missing required IR01 rig chunk".into()))?;
    let mut doc: SoulRigDocument = serde_json::from_slice(&raw_ir)
        .map_err(|e| RigError::Container(format!("invalid IR01 payload: {e}")))?;

    for tex in &mut doc.textures {
        if let Some(png) = tex_map.remove(&tex.id) {
            tex.png_bytes = png;
        }
    }

    header.manifest_v5.validate()?;
    doc.validate()?;
    validate_doc_textures_secondary_bounds(&doc)?;

    // Check flag / header consistency (never silently tolerate contradictory trust states!).
    let flag_draft = (flags & FLAG_DRAFT_UNVERIFIED) != 0;
    if flag_draft != header.draft_unverified {
        return Err(RigError::Container(format!(
            "contradictory draft state: header flag FLAG_DRAFT_UNVERIFIED={flag_draft} != HDR5 draft_unverified={}",
            header.draft_unverified
        )));
    }
    let flag_psd = (flags & FLAG_HAS_PSD_INTEROP) != 0;
    if flag_psd != psd_bytes.is_some() || header.interop_meta.psd_embedded != psd_bytes.is_some() {
        return Err(RigError::Container(
            "contradictory PSD interop flags vs PSD0 chunk presence".into(),
        ));
    }
    let flag_inochi = (flags & FLAG_HAS_INOCHI2D_INTEROP) != 0;
    if flag_inochi != header.interop_meta.inochi2d_compatible {
        return Err(RigError::Container(
            "contradictory Inochi2D interop flag vs HDR5 metadata".into(),
        ));
    }
    if header.draft_unverified && header.qa_report.publishable {
        return Err(RigError::Container(
            "contradictory HDR5 state: draft_unverified=true cannot claim qa_report.publishable=true"
                .into(),
        ));
    }

    // For non-draft (publishable) containers, enforce full cryptographic QA asset digest & layer hashes!
    if !header.draft_unverified {
        verify_publish_trust_boundary(&doc, &header.manifest_v5, &header.qa_report, &layers_rgba)
            .map_err(|reason| {
                RigError::Container(format!(
                    "non-draft .soulrig v5 failed publish trust verification: {reason}"
                ))
            })?;
    }

    Ok(SoulRigV5Package {
        header,
        document: doc,
        layers_rgba,
        psd_bytes,
        header_flags: flags,
    })
}

/// Transparently load EITHER a `.soulrig` v5 (`SOULRIG5`, including explicit drafts) OR a legacy
/// `.soulrig` v1 (`SOULRIG1`) container. Intended for editors and inspection tools; production
/// publishing/runtime activation MUST use `load_publishable_soulrig`.
pub fn load_any_soulrig(bytes: &[u8]) -> Result<LoadedSoulRig> {
    if (bytes.len() as u64) > MAX_CONTAINER_FILE_BYTES {
        return Err(RigError::Container(format!(
            "soulrig buffer size {} exceeds limit {MAX_CONTAINER_FILE_BYTES}",
            bytes.len()
        )));
    }
    if bytes.len() < 8 {
        return Err(RigError::Container(
            "soulrig buffer shorter than 8-byte magic".into(),
        ));
    }
    match &bytes[0..8] {
        magic if magic == SOULRIG5_MAGIC => {
            let pkg = read_soulrig_v5_bytes(bytes)?;
            let draft = pkg.header.draft_unverified;
            let version = pkg.header.format_version.clone();
            Ok(LoadedSoulRig {
                format_version: version,
                legacy_v1: false,
                draft_unverified: draft,
                document: pkg.document,
                v5_header: Some(pkg.header),
                layers_rgba: pkg.layers_rgba,
                psd_bytes: pkg.psd_bytes,
            })
        }
        magic if magic == SOULRIG_MAGIC => {
            let doc = read_soulrig_bytes(bytes)?;
            validate_doc_textures_secondary_bounds(&doc)?;
            Ok(LoadedSoulRig {
                format_version: "1.0".to_string(),
                legacy_v1: true,
                draft_unverified: false,
                document: doc,
                v5_header: None,
                layers_rgba: HashMap::new(),
                psd_bytes: None,
            })
        }
        other => Err(RigError::Container(format!(
            "unrecognized soulrig magic bytes: {:02x?}",
            other
        ))),
    }
}

/// Strict production/publishing loader: accepts ONLY verified non-draft `.soulrig` v5 packages
/// whose 5 blocking QA gates all passed and whose cryptographic `asset_digest_sha256` matches
/// the exact manifest, layer RGBA payloads, and Rig IR/textures inside the container.
///
/// Rejects drafts, legacy `SOULRIG1` containers lacking QA evidence, and any tampered/contradictory asset.
pub fn load_publishable_soulrig(bytes: &[u8]) -> Result<LoadedSoulRig> {
    if bytes.len() < 8 {
        return Err(RigError::Container(
            "publishable soulrig buffer shorter than 8-byte magic".into(),
        ));
    }
    if &bytes[0..8] != SOULRIG5_MAGIC {
        return Err(RigError::Container(
            "refusing non-v5 asset in strict publishable loader: legacy SOULRIG1 lacks verified v5 QA evidence"
                .into(),
        ));
    }
    let pkg = read_soulrig_v5_bytes(bytes)?;
    if pkg.header.draft_unverified || (pkg.header_flags & FLAG_DRAFT_UNVERIFIED) != 0 {
        return Err(RigError::Container(
            "refusing draft_unverified .soulrig v5 asset in strict publishable loader".into(),
        ));
    }
    // Redundant defense-in-depth verification of trust boundary.
    verify_publish_trust_boundary(
        &pkg.document,
        &pkg.header.manifest_v5,
        &pkg.header.qa_report,
        &pkg.layers_rgba,
    )
    .map_err(|reason| {
        RigError::Container(format!("publishable asset verification failed: {reason}"))
    })?;

    let version = pkg.header.format_version.clone();
    Ok(LoadedSoulRig {
        format_version: version,
        legacy_v1: false,
        draft_unverified: false,
        document: pkg.document,
        v5_header: Some(pkg.header),
        layers_rgba: pkg.layers_rgba,
        psd_bytes: pkg.psd_bytes,
    })
}

fn read_bounded_file(path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
    let meta = fs::metadata(path)?;
    if meta.len() > max_bytes {
        return Err(RigError::Container(format!(
            "soulrig file size {} exceeds maximum allowed {} bytes",
            meta.len(),
            max_bytes
        )));
    }
    let file = File::open(path)?;
    let mut limited = file.take(max_bytes.saturating_add(1));
    let mut buf = Vec::with_capacity((meta.len() as usize).min(4 * 1024 * 1024));
    limited.read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_bytes {
        return Err(RigError::Container(format!(
            "soulrig file grew past maximum allowed {} bytes during read",
            max_bytes
        )));
    }
    Ok(buf)
}

pub fn write_soulrig_v5_file(
    doc: &SoulRigDocument,
    manifest: &LayerSemanticManifestV5,
    qa_report: &QaGateReport,
    layers_rgba: &HashMap<String, RgbaLayerData>,
    options: &PackV5Options,
    path: impl AsRef<Path>,
) -> Result<()> {
    let path = path.as_ref();
    reject_existing_symlink(path)?;
    let bytes = write_soulrig_v5_bytes(doc, manifest, qa_report, layers_rgba, options)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes)?;
    Ok(())
}

pub fn load_any_soulrig_file(path: impl AsRef<Path>) -> Result<LoadedSoulRig> {
    let bytes = read_bounded_file(path.as_ref(), MAX_CONTAINER_FILE_BYTES)?;
    load_any_soulrig(&bytes)
}

pub fn load_publishable_soulrig_file(path: impl AsRef<Path>) -> Result<LoadedSoulRig> {
    let bytes = read_bounded_file(path.as_ref(), MAX_CONTAINER_FILE_BYTES)?;
    load_publishable_soulrig(&bytes)
}
