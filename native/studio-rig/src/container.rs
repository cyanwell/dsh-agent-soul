//! `*.soulrig` 开放二进制容器格式（`SOULRIG1`）与松散目录格式读写器。
//!
//! 二进制布局（Little-Endian）：
//! - 32B Header：`b"SOULRIG1"` + version_major(u16) + version_minor(u16) + flags(u32)
//!   + chunk_count(u32) + toc_offset(u32) + header_crc32(u32) + reserved(u32)
//! - TOC：每条包含 `kind[4]`, `compression(u8: 0=Raw, 1=Zlib)`, `name_len(u16)`,
//!   `name(utf8)`, `offset(u64)`, `stored_len(u64)`, `uncompressed_len(u64)`, `crc32(u32)`
//! - Chunks：`b"JSON"` (Zlib 压缩 `RIG_JSON`) + `b"META"` (元信息摘要) + `b"TEX0"` (PNG 纹理块)

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use crc32fast::Hasher as Crc32;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};

use crate::ir::SoulRigDocument;
use crate::{Result, RigError};

pub const SOULRIG_MAGIC: &[u8; 8] = b"SOULRIG1";
pub const CONTAINER_VERSION_MAJOR: u16 = 1;
pub const CONTAINER_VERSION_MINOR: u16 = 0;

/// 单个容器允许的最大块数量，抵御 TOC 放大 DoS
pub const MAX_CHUNK_COUNT: usize = 4096;
/// 单个块解压后最大字节数（64 MiB），抵御 Zlib 解压炸弹
pub const MAX_CHUNK_UNCOMPRESSED_BYTES: usize = 64 * 1024 * 1024;
/// 单个容器全部块累计最大解压字节数（128 MiB），抵御多 TOC 条目重复引用放大 OOM
pub const MAX_CONTAINER_TOTAL_BYTES: usize = 128 * 1024 * 1024;

const CHUNK_JSON: [u8; 4] = *b"JSON";
const CHUNK_META: [u8; 4] = *b"META";
const CHUNK_TEX0: [u8; 4] = *b"TEX0";

const COMP_RAW: u8 = 0;
const COMP_ZLIB: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContainerSummaryMeta {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub texture_count: usize,
    pub mesh_count: usize,
    pub deformer_count: usize,
    pub parameter_count: usize,
    pub physics_group_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

impl ContainerSummaryMeta {
    pub fn from_doc(doc: &SoulRigDocument) -> Self {
        Self {
            schema_version: doc.schema_version.clone(),
            id: doc.id.clone(),
            name: doc.name.clone(),
            canvas_width: doc.canvas.width,
            canvas_height: doc.canvas.height,
            texture_count: doc.textures.len(),
            mesh_count: doc.meshes.len(),
            deformer_count: doc.deformers.len(),
            parameter_count: doc.parameters.len(),
            physics_group_count: doc.physics_groups.len(),
            created_at: doc.created_at.clone(),
            updated_at: doc.updated_at.clone(),
        }
    }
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
        .map_err(|e| RigError::Container(format!("zlib compress failed: {e}")))?;
    enc.finish()
        .map_err(|e| RigError::Container(format!("zlib finish failed: {e}")))
}

fn zlib_decompress(data: &[u8], expected_len: usize) -> Result<Vec<u8>> {
    if expected_len > MAX_CHUNK_UNCOMPRESSED_BYTES {
        return Err(RigError::Container(format!(
            "chunk uncompressed length {expected_len} exceeds limit {MAX_CHUNK_UNCOMPRESSED_BYTES}"
        )));
    }
    let dec = ZlibDecoder::new(data);
    let mut limited = dec.take((expected_len as u64).saturating_add(1));
    let mut out = Vec::with_capacity(expected_len.min(1024 * 1024));
    limited
        .read_to_end(&mut out)
        .map_err(|e| RigError::Container(format!("zlib decompress failed: {e}")))?;
    if out.len() > expected_len {
        return Err(RigError::Container(format!(
            "zlib decompression exceeded declared length {expected_len} (possible zip bomb)"
        )));
    }
    if out.len() != expected_len {
        return Err(RigError::Container(format!(
            "decompressed length mismatch: got {}, expected {expected_len}",
            out.len()
        )));
    }
    Ok(out)
}

/// 将 `SoulRigDocument` 打包为紧凑自校验 `.soulrig` 字节流。
pub fn write_soulrig_bytes(doc: &SoulRigDocument) -> Result<Vec<u8>> {
    // 克隆文档并剥离纹理 PNG 字节，使 RIG_JSON 保持轻巧
    let mut stripped = doc.clone();
    for tex in &mut stripped.textures {
        tex.png_bytes.clear();
    }

    let rig_json_raw = serde_json::to_vec(&stripped)
        .map_err(|e| RigError::Container(format!("serialize RIG_JSON failed: {e}")))?;
    let rig_json_crc = crc32_of(&rig_json_raw);
    let rig_json_comp = zlib_compress(&rig_json_raw)?;

    let meta = ContainerSummaryMeta::from_doc(doc);
    let meta_raw = serde_json::to_vec_pretty(&meta)
        .map_err(|e| RigError::Container(format!("serialize META failed: {e}")))?;
    let meta_crc = crc32_of(&meta_raw);

    let mut chunks = Vec::with_capacity(2 + doc.textures.len());
    chunks.push(PendingChunk {
        kind: CHUNK_META,
        compression: COMP_RAW,
        name: "meta.json".to_string(),
        uncompressed_len: meta_raw.len() as u64,
        crc32: meta_crc,
        stored: meta_raw,
    });
    chunks.push(PendingChunk {
        kind: CHUNK_JSON,
        compression: COMP_ZLIB,
        name: "rig.json".to_string(),
        uncompressed_len: rig_json_raw.len() as u64,
        crc32: rig_json_crc,
        stored: rig_json_comp,
    });
    for tex in &doc.textures {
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

    // 计算 TOC 大小以确定每个 chunk 的绝对偏移
    let toc_offset: u32 = 32;
    let mut toc_size: u64 = 0;
    for ch in &chunks {
        let name_len = ch.name.len();
        if name_len > u16::MAX as usize {
            return Err(RigError::Container("chunk name too long".into()));
        }
        // kind(4) + comp(1) + name_len(2) + name + offset(8) + stored_len(8) + uncomp_len(8) + crc(4)
        toc_size += (4 + 1 + 2 + name_len + 8 + 8 + 8 + 4) as u64;
    }

    let mut next_offset = (toc_offset as u64) + toc_size;
    let total_payload: u64 = chunks.iter().map(|c| c.stored.len() as u64).sum();
    let mut out = Vec::with_capacity((next_offset + total_payload) as usize);

    // 写入 32 字节 Header
    let mut hdr24 = Vec::with_capacity(24);
    hdr24.extend_from_slice(SOULRIG_MAGIC);
    hdr24.extend_from_slice(&CONTAINER_VERSION_MAJOR.to_le_bytes());
    hdr24.extend_from_slice(&CONTAINER_VERSION_MINOR.to_le_bytes());
    hdr24.extend_from_slice(&0u32.to_le_bytes()); // flags
    hdr24.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    hdr24.extend_from_slice(&toc_offset.to_le_bytes());
    let hdr_crc = crc32_of(&hdr24);

    out.extend_from_slice(&hdr24);
    out.extend_from_slice(&hdr_crc.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved

    // 写入 TOC
    for ch in &chunks {
        out.extend_from_slice(&ch.kind);
        out.push(ch.compression);
        out.extend_from_slice(&(ch.name.len() as u16).to_le_bytes());
        out.extend_from_slice(ch.name.as_bytes());
        out.extend_from_slice(&next_offset.to_le_bytes());
        out.extend_from_slice(&(ch.stored.len() as u64).to_le_bytes());
        out.extend_from_slice(&ch.uncompressed_len.to_le_bytes());
        out.extend_from_slice(&ch.crc32.to_le_bytes());
        next_offset += ch.stored.len() as u64;
    }

    // 写入 Payloads
    for ch in &chunks {
        out.extend_from_slice(&ch.stored);
    }

    Ok(out)
}

/// 从 `.soulrig` 二进制字节流校验并解码还原 `SoulRigDocument`。
pub fn read_soulrig_bytes(bytes: &[u8]) -> Result<SoulRigDocument> {
    if bytes.len() < 32 {
        return Err(RigError::Container("file shorter than 32-byte header".into()));
    }
    if &bytes[0..8] != SOULRIG_MAGIC {
        return Err(RigError::Container("invalid SOULRIG1 magic header".into()));
    }

    let ver_major = u16::from_le_bytes([bytes[8], bytes[9]]);
    let _ver_minor = u16::from_le_bytes([bytes[10], bytes[11]]);
    if ver_major != CONTAINER_VERSION_MAJOR {
        return Err(RigError::Container(format!(
            "unsupported container major version {ver_major}"
        )));
    }
    let chunk_count = usize::try_from(u32::from_le_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19],
    ]))
    .map_err(|_| RigError::Container("chunk_count overflows usize".into()))?;
    if chunk_count > MAX_CHUNK_COUNT {
        return Err(RigError::Container(format!(
            "chunk count {chunk_count} exceeds limit {MAX_CHUNK_COUNT}"
        )));
    }
    let toc_offset = usize::try_from(u32::from_le_bytes([
        bytes[20], bytes[21], bytes[22], bytes[23],
    ]))
    .map_err(|_| RigError::Container("toc_offset overflows usize".into()))?;
    let expected_hdr_crc = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let actual_hdr_crc = crc32_of(&bytes[0..24]);
    if actual_hdr_crc != expected_hdr_crc {
        return Err(RigError::Container(format!(
            "header CRC32 mismatch: expected {expected_hdr_crc:#010x}, got {actual_hdr_crc:#010x}"
        )));
    }

    if toc_offset < 32 || toc_offset > bytes.len() {
        return Err(RigError::Container("invalid TOC offset".into()));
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

    // 阶段 1：先完整解析并预检全部 TOC 元数据、偏移边界与总解压预算（零载荷分配防御 TOC 放大攻击）
    let mut pos = toc_offset;
    let mut toc_entries = Vec::with_capacity(chunk_count.min(bytes.len() / 35));
    let mut total_decoded: usize = 0;

    for idx in 0..chunk_count {
        let hdr_end = pos
            .checked_add(7)
            .ok_or_else(|| RigError::Container("TOC cursor overflow".into()))?;
        if hdr_end > bytes.len() {
            return Err(RigError::Container(format!("truncated TOC entry {idx}")));
        }
        let kind = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let comp = bytes[pos + 4];
        let name_len = u16::from_le_bytes([bytes[pos + 5], bytes[pos + 6]]) as usize;
        pos = hdr_end;

        let meta_end = pos
            .checked_add(name_len)
            .and_then(|v| v.checked_add(28))
            .ok_or_else(|| RigError::Container("TOC entry size overflow".into()))?;
        if meta_end > bytes.len() {
            return Err(RigError::Container(format!(
                "truncated TOC metadata for entry {idx}"
            )));
        }
        let name = std::str::from_utf8(&bytes[pos..pos + name_len])
            .map_err(|e| RigError::Container(format!("invalid UTF-8 chunk name: {e}")))?
            .to_string();
        pos += name_len;

        let offset = usize::try_from(u64::from_le_bytes(bytes[pos..pos + 8].try_into().unwrap()))
            .map_err(|_| RigError::Container(format!("chunk '{name}' offset overflows usize")))?;
        let stored_len =
            usize::try_from(u64::from_le_bytes(bytes[pos + 8..pos + 16].try_into().unwrap()))
                .map_err(|_| {
                    RigError::Container(format!("chunk '{name}' stored_len overflows usize"))
                })?;
        let uncomp_len = usize::try_from(u64::from_le_bytes(
            bytes[pos + 16..pos + 24].try_into().unwrap(),
        ))
        .map_err(|_| {
            RigError::Container(format!("chunk '{name}' uncompressed_len overflows usize"))
        })?;
        let expected_crc = u32::from_le_bytes(bytes[pos + 24..pos + 28].try_into().unwrap());
        pos += 28;

        if uncomp_len > MAX_CHUNK_UNCOMPRESSED_BYTES {
            return Err(RigError::Container(format!(
                "chunk '{name}' uncompressed length {uncomp_len} exceeds limit {MAX_CHUNK_UNCOMPRESSED_BYTES}"
            )));
        }
        total_decoded = total_decoded
            .checked_add(uncomp_len)
            .ok_or_else(|| RigError::Container("container total decoded size overflow".into()))?;
        if total_decoded > MAX_CONTAINER_TOTAL_BYTES {
            return Err(RigError::Container(format!(
                "container total decoded bytes {total_decoded} exceeds limit {MAX_CONTAINER_TOTAL_BYTES}"
            )));
        }

        let end = offset
            .checked_add(stored_len)
            .ok_or_else(|| RigError::Container("chunk offset overflow".into()))?;
        if end > bytes.len() {
            return Err(RigError::Container(format!(
                "chunk '{name}' payload out of bounds"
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

    // 阶段 2：按已验证的 TOC 解码并校验各块 CRC32
    let mut rig_json_bytes: Option<Vec<u8>> = None;
    let mut tex_map: HashMap<String, Vec<u8>> = HashMap::new();

    for entry in toc_entries {
        let slice = &bytes[entry.offset..entry.offset + entry.stored_len];
        let payload = match entry.comp {
            COMP_RAW => {
                if slice.len() != entry.uncomp_len {
                    return Err(RigError::Container(format!(
                        "raw chunk '{}' length mismatch",
                        entry.name
                    )));
                }
                slice.to_vec()
            }
            COMP_ZLIB => zlib_decompress(slice, entry.uncomp_len)?,
            other => {
                return Err(RigError::Container(format!(
                    "unsupported compression codec {other} in chunk '{}'",
                    entry.name
                )));
            }
        };

        let actual_crc = crc32_of(&payload);
        if actual_crc != entry.expected_crc {
            return Err(RigError::Container(format!(
                "chunk '{}' CRC32 mismatch: expected {:#010x}, got {:#010x}",
                entry.name, entry.expected_crc, actual_crc
            )));
        }

        match entry.kind {
            CHUNK_JSON => rig_json_bytes = Some(payload),
            CHUNK_TEX0 => {
                tex_map.insert(entry.name, payload);
            }
            CHUNK_META => {}
            _ => {} // 向前兼容未知扩展块
        }
    }

    let raw_json = rig_json_bytes
        .ok_or_else(|| RigError::Container("missing required RIG_JSON chunk".into()))?;
    let mut doc: SoulRigDocument = serde_json::from_slice(&raw_json)
        .map_err(|e| RigError::Container(format!("invalid RIG_JSON payload: {e}")))?;

    for tex in &mut doc.textures {
        if let Some(png) = tex_map.remove(&tex.id) {
            tex.png_bytes = png;
        }
    }

    doc.validate()?;
    Ok(doc)
}

pub fn write_soulrig_file(doc: &SoulRigDocument, path: impl AsRef<Path>) -> Result<()> {
    let path = path.as_ref();
    reject_existing_symlink(path)?;
    let bytes = write_soulrig_bytes(doc)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, bytes)?;
    Ok(())
}

pub fn read_soulrig_file(path: impl AsRef<Path>) -> Result<SoulRigDocument> {
    let bytes = fs::read(path)?;
    read_soulrig_bytes(&bytes)
}

pub(crate) fn is_windows_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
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

pub(crate) fn reject_existing_symlink(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(RigError::Container(format!(
                    "refusing to write through symlink '{}'",
                    path.display()
                )));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(RigError::Io(e)),
    }
}

pub fn validate_safe_filename_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 128
        || id == "."
        || id == ".."
        || id.contains("..")
        || id.ends_with('.')
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        || is_windows_reserved_device_name(id)
    {
        return Err(RigError::Container(format!(
            "unsafe texture/asset identifier: '{id}'"
        )));
    }
    Ok(())
}

/// 以松散开放目录格式导出工程（`rig.json` + `meta.json` + `textures/<id>.png`）。
pub fn save_soulrig_dir(doc: &SoulRigDocument, dir: impl AsRef<Path>) -> Result<()> {
    let dir = dir.as_ref();
    reject_existing_symlink(dir)?;
    let tex_dir = dir.join("textures");
    reject_existing_symlink(&tex_dir)?;
    fs::create_dir_all(&tex_dir)?;

    let mut stripped = doc.clone();
    for tex in &mut stripped.textures {
        validate_safe_filename_id(&tex.id)?;
        let tex_path = tex_dir.join(format!("{}.png", tex.id));
        reject_existing_symlink(&tex_path)?;
        fs::write(&tex_path, &tex.png_bytes)?;
        tex.png_bytes.clear();
    }

    let meta = ContainerSummaryMeta::from_doc(doc);
    let meta_path = dir.join("meta.json");
    reject_existing_symlink(&meta_path)?;
    fs::write(
        &meta_path,
        serde_json::to_vec_pretty(&meta)
            .map_err(|e| RigError::Container(format!("serialize meta.json failed: {e}")))?,
    )?;
    let rig_path = dir.join("rig.json");
    reject_existing_symlink(&rig_path)?;
    fs::write(
        &rig_path,
        serde_json::to_vec_pretty(&stripped)
            .map_err(|e| RigError::Container(format!("serialize rig.json failed: {e}")))?,
    )?;
    Ok(())
}

/// 从松散目录加载 `SoulRigDocument`。
pub fn load_soulrig_dir(dir: impl AsRef<Path>) -> Result<SoulRigDocument> {
    let dir = dir.as_ref();
    let rig_bytes = fs::read(dir.join("rig.json"))?;
    let mut doc: SoulRigDocument = serde_json::from_slice(&rig_bytes)
        .map_err(|e| RigError::Container(format!("parse rig.json failed: {e}")))?;

    let tex_dir = dir.join("textures");
    for tex in &mut doc.textures {
        validate_safe_filename_id(&tex.id)?;
        let tex_path = tex_dir.join(format!("{}.png", tex.id));
        if tex_path.exists() {
            tex.png_bytes = fs::read(&tex_path)?;
        }
    }
    doc.validate()?;
    Ok(doc)
}
