//! 《墨》的分段存储（DESIGN.md §6.1）。
//!
//! 目录 `ledger/02-墨/`：
//! - `seg-000001.jsonl …`：每行 `{"crc":<u32>,"prev":"<64 位十六进制>","e":{…}}`；
//!   `crc` 是 `e` 原始字节的 crc32，`prev` 是上一行整行字节的 sha256（第一行全 0），
//!   哈希链跨段连续。被改一个字节、删一行、调换顺序都能在打开时发现。
//! - `MANIFEST.json`：已封存的段（带 sha256、行号范围、末行哈希）和当前活动段的名字。
//!
//! 写入：每次追加都把**整个活动段**原子替换一次（临时文件 → sync_all → rename → 目录 sync），
//! 所以文件只会是旧版或新版，不会出现写了一半的行。活动段满 64KB 就封存；封存以原子写 MANIFEST
//! 为提交点，被杀在任何一步，重新打开时都能补完。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use super::LedgerEntry;
use crate::fsx::{atomic_write, cleanup_orphans, failpoint::hit};

/// 活动段达到这个大小就封存。
pub const SEGMENT_SEAL_BYTES: usize = 64 * 1024;
pub const ZERO_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const MANIFEST: &str = "MANIFEST.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SegmentMeta {
    pub name: String,
    pub sealed: bool,
    pub first_row: Option<u64>,
    pub last_row: Option<u64>,
    pub bytes: u64,
    pub sha256: Option<String>,
    pub last_hash: Option<String>,
}

impl SegmentMeta {
    fn active(name: String) -> Self {
        Self { name, sealed: false, first_row: None, last_row: None, bytes: 0, sha256: None, last_hash: None }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub format: u32,
    pub segments: Vec<SegmentMeta>,
}

#[derive(Deserialize)]
struct RawLine<'a> {
    crc: u32,
    prev: String,
    #[serde(borrow)]
    e: &'a RawValue,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn segment_name(n: u32) -> String {
    format!("seg-{n:06}.jsonl")
}

fn segment_number(name: &str) -> Option<u32> {
    name.strip_prefix("seg-")?.strip_suffix(".jsonl")?.parse().ok()
}

/// 把一条记录编成一行（不含换行），返回 (行字节, 这一行的哈希)。
pub fn encode_line(entry: &LedgerEntry, prev: &str) -> (String, String) {
    let e = serde_json::to_string(entry).expect("LedgerEntry 一定能序列化");
    let crc = crc32fast::hash(e.as_bytes());
    let line = format!(r#"{{"crc":{crc},"prev":"{prev}","e":{e}}}"#);
    let hash = sha256_hex(line.as_bytes());
    (line, hash)
}

/// 校验一行：CRC、哈希链、行号连续。返回 (记录, 这一行的哈希)。
pub fn decode_line(line: &str, expected_prev: &str, expected_row: u64) -> Result<(LedgerEntry, String), String> {
    let raw: RawLine<'_> = serde_json::from_str(line).map_err(|e| format!("行结构解析不了：{e}"))?;
    let crc = crc32fast::hash(raw.e.get().as_bytes());
    if crc != raw.crc {
        return Err(format!("CRC 不符（记录 {}，实算 {crc}）", raw.crc));
    }
    if raw.prev != expected_prev {
        return Err("哈希链断了：prev 与上一行的哈希不符".into());
    }
    let entry: LedgerEntry = serde_json::from_str(raw.e.get()).map_err(|e| format!("记录字段解析不了：{e}"))?;
    if entry.row_id != expected_row {
        return Err(format!("行号不连续：期望 {expected_row}，实际 {}", entry.row_id));
    }
    Ok((entry, sha256_hex(line.as_bytes())))
}

/// 打开时读出来的全部内容。
pub struct Loaded {
    pub manifest: Manifest,
    pub entries: Vec<LedgerEntry>,
    pub active_bytes: Vec<u8>,
    pub last_hash: String,
    /// 校验失败时的原因（账本转为只读）。
    pub corruption: Option<String>,
    /// 恢复时做了什么（重建 MANIFEST、补封存等），给 doctor 看。
    pub recovered: Vec<String>,
}

pub struct SegmentStore {
    dir: PathBuf,
}

impl SegmentStore {
    pub fn new(dir: &Path) -> Self {
        Self { dir: dir.to_path_buf() }
    }

    fn manifest_path(&self) -> PathBuf {
        self.dir.join(MANIFEST)
    }

    pub fn write_manifest(&self, m: &Manifest) -> io::Result<()> {
        let mut bytes = serde_json::to_vec_pretty(m).map_err(io::Error::other)?;
        bytes.push(b'\n');
        atomic_write(&self.manifest_path(), &bytes)
    }

    /// 打开并逐行校验。IO 错误直接返回；内容损坏不改动任何文件，只在 `corruption` 里说明，并另存一份副本。
    /// `writable = false`（整体只读）时不做任何写盘动作：不清理临时文件、不补写 MANIFEST、不另存副本。
    pub fn load(&self, writable: bool) -> io::Result<Loaded> {
        if writable {
            fs::create_dir_all(&self.dir)?;
            cleanup_orphans(&self.dir)?;
        }
        let mut recovered = Vec::new();
        let write_manifest = |m: &Manifest| if writable { self.write_manifest(m) } else { Ok(()) };

        let mut manifest = match fs::read(self.manifest_path()) {
            Ok(bytes) => match serde_json::from_slice::<Manifest>(&bytes) {
                Ok(m) => m,
                Err(e) => {
                    return Ok(Loaded {
                        manifest: Manifest { format: 1, segments: vec![] },
                        entries: vec![],
                        active_bytes: vec![],
                        last_hash: ZERO_HASH.into(),
                        corruption: Some(format!("MANIFEST.json 解析不了：{e}")),
                        recovered,
                    });
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let mut names: Vec<String> = fs::read_dir(&self.dir)
                    .map(|rd| rd.flatten().collect::<Vec<_>>())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|n| segment_number(n).is_some())
                    .collect();
                names.sort();
                let m = if names.is_empty() {
                    Manifest { format: 1, segments: vec![SegmentMeta::active(segment_name(1))] }
                } else {
                    recovered.push(format!("MANIFEST.json 不见了，按 {} 个分段文件重建", names.len()));
                    let last = names.len() - 1;
                    Manifest {
                        format: 1,
                        segments: names
                            .into_iter()
                            .enumerate()
                            .map(|(i, n)| SegmentMeta { sealed: i < last, ..SegmentMeta::active(n) })
                            .collect(),
                    }
                };
                write_manifest(&m)?;
                m
            }
            Err(e) => return Err(e),
        };
        if manifest.segments.is_empty() {
            manifest.segments.push(SegmentMeta::active(segment_name(1)));
            write_manifest(&manifest)?;
        }

        let mut entries = Vec::new();
        let mut last_hash = ZERO_HASH.to_string();
        let mut active_bytes = Vec::new();
        let seg_count = manifest.segments.len();
        for (i, meta) in manifest.segments.clone().iter().enumerate() {
            let path = self.dir.join(&meta.name);
            let bytes = match fs::read(&path) {
                Ok(b) => b,
                Err(e) if e.kind() == io::ErrorKind::NotFound && !meta.sealed => Vec::new(),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Ok(self.corrupt(manifest, entries, last_hash, recovered, format!("已封存的分段 {} 不见了", meta.name), None, writable));
                }
                Err(e) => return Err(e),
            };
            if meta.sealed
                && let Some(want) = &meta.sha256
                && &sha256_hex(&bytes) != want
            {
                let reason = format!("已封存的分段 {} 的 sha256 与 MANIFEST 不符", meta.name);
                return Ok(self.corrupt(manifest, entries, last_hash, recovered, reason, Some(&path), writable));
            }
            let text = match std::str::from_utf8(&bytes) {
                Ok(t) => t,
                Err(_) => {
                    let reason = format!("分段 {} 不是合法 UTF-8", meta.name);
                    return Ok(self.corrupt(manifest, entries, last_hash, recovered, reason, Some(&path), writable));
                }
            };
            if !text.is_empty() && !text.ends_with('\n') {
                let reason = format!("分段 {} 的末尾不是完整的一行", meta.name);
                return Ok(self.corrupt(manifest, entries, last_hash, recovered, reason, Some(&path), writable));
            }
            for (ln, line) in text.lines().enumerate() {
                let expected_row = entries.len() as u64 + 1;
                match decode_line(line, &last_hash, expected_row) {
                    Ok((entry, hash)) => {
                        entries.push(entry);
                        last_hash = hash;
                    }
                    Err(reason) => {
                        let reason = format!("{} 第 {} 行：{reason}", meta.name, ln + 1);
                        return Ok(self.corrupt(manifest, entries, last_hash, recovered, reason, Some(&path), writable));
                    }
                }
            }
            if i + 1 == seg_count {
                active_bytes = bytes;
            }
        }

        // 最后一段必须是活动段；不是的话补一个
        if manifest.segments.last().is_some_and(|m| m.sealed) {
            let n = manifest.segments.last().and_then(|m| segment_number(&m.name)).unwrap_or(0) + 1;
            manifest.segments.push(SegmentMeta::active(segment_name(n)));
            write_manifest(&manifest)?;
            active_bytes.clear();
            recovered.push("最后一段已封存，补了一个新的活动段".into());
        }

        Ok(Loaded { manifest, entries, active_bytes, last_hash, corruption: None, recovered })
    }

    #[allow(clippy::too_many_arguments)]
    fn corrupt(
        &self,
        manifest: Manifest,
        entries: Vec<LedgerEntry>,
        last_hash: String,
        recovered: Vec<String>,
        reason: String,
        file: Option<&Path>,
        writable: bool,
    ) -> Loaded {
        // 原文件一个字节都不动；可写时另存一份副本给人工处理
        if let Some(f) = file.filter(|_| writable) {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            if let Some(name) = f.file_name() {
                let copy = f.with_file_name(format!("{}.corrupt-{stamp}", name.to_string_lossy()));
                let _ = fs::copy(f, copy);
            }
        }
        Loaded { manifest, entries, active_bytes: vec![], last_hash, corruption: Some(reason), recovered }
    }

    pub fn active_path(&self, manifest: &Manifest) -> PathBuf {
        self.dir.join(&manifest.segments.last().expect("至少有一个分段").name)
    }

    /// 原子替换活动段。
    pub fn write_active(&self, manifest: &Manifest, bytes: &[u8]) -> io::Result<()> {
        atomic_write(&self.active_path(manifest), bytes)
    }

    /// 封存活动段：在 MANIFEST 里记下它的 sha256 和行号范围，再开一个新的活动段。
    /// 原子写 MANIFEST 是唯一的提交点。
    pub fn seal(&self, manifest: &mut Manifest, active_bytes: &[u8], entries: &[LedgerEntry], last_hash: &str) -> io::Result<()> {
        hit("ledger.seal.before_manifest")?;
        let mut next = manifest.clone();
        let last = next.segments.last_mut().expect("至少有一个分段");
        let rows_in_active = active_bytes.iter().filter(|b| **b == b'\n').count() as u64;
        let last_row = entries.last().map(|e| e.row_id);
        last.sealed = true;
        last.bytes = active_bytes.len() as u64;
        last.sha256 = Some(sha256_hex(active_bytes));
        last.last_row = last_row;
        last.first_row = last_row.map(|r| r + 1 - rows_in_active);
        last.last_hash = Some(last_hash.to_string());
        let n = segment_number(&last.name).unwrap_or(0) + 1;
        next.segments.push(SegmentMeta::active(segment_name(n)));
        self.write_manifest(&next)?;
        *manifest = next;
        hit("ledger.seal.after_manifest")?;
        Ok(())
    }
}
