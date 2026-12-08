//! Pure-Rust rolling-shard `.pack` + `.idx` implementation of `ToolLogStore`.
//!
//! Layout under `<data_dir>/tool-logs/`:
//! - `manifest.json`                   (atomic manifest of active, sealed, pruned & archived shards)
//! - `tool-logs-YYYYMM-pN.pack`        (append-only binary frames with CRC32 + optional deflate)
//! - `tool-logs-YYYYMM-pN.idx`         (append-only JSONL metadata index, rebuildable from `.pack`)

use crate::tool_store::codec::{
    count_text_lines, crc32_ieee, decode_payload, encode_payload, safe_truncate_utf8,
    sha256_file_hex, DecodeError, PayloadCodec, MAX_DECOMPRESS_BYTES,
};
use crate::tool_store::{
    is_valid_shard_id, is_valid_token_segment, EvictReport, GrepHit, GrepResult, PutReceipt,
    QuotaPolicy, SearchQuery, SearchResult, ShardSummary, SliceResult, ToolDigestRow, ToolLogStore,
    ToolPtr, ToolRecord, ToolRecordInput, ToolStoreError, ToolStoreStats, DEFAULT_MAX_SHARD_BYTES,
    DEFAULT_READ_LRU_SHARDS,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const FRAME_MAGIC: &[u8; 4] = b"ASTL";
const FRAME_VERSION: u8 = 1;
const FRAME_HEADER_LEN: usize = 16;
const MAX_FRAME_PAYLOAD_BYTES: usize = 64 * 1024 * 1024; // 64 MiB defensive cap

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShardMeta {
    shard_id: String,
    year_month: String,
    part: u32,
    pack_file: String,
    idx_file: String,
    sealed: bool,
    pack_bytes: u64,
    idx_bytes: u64,
    record_count: u64,
    created_at: String,
    created_epoch_ms: u64,
    #[serde(default)]
    sealed_at: Option<String>,
    #[serde(default)]
    sealed_epoch_ms: Option<u64>,
    #[serde(default)]
    sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvictedShardInfo {
    shard_id: String,
    evicted_at: String,
    #[serde(default)]
    archive_path: Option<String>,
    reason: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    #[serde(default)]
    active_shard_id: Option<String>,
    #[serde(default)]
    shards: Vec<ShardMeta>,
    #[serde(default)]
    pruned_shards: HashMap<String, EvictedShardInfo>,
    #[serde(default)]
    archived_shards: HashMap<String, EvictedShardInfo>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: 1,
            active_shard_id: None,
            shards: Vec::new(),
            pruned_shards: HashMap::new(),
            archived_shards: HashMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FrameMeta {
    ptr: String,
    shard_id: String,
    session_id: String,
    #[serde(default)]
    turn_id: Option<String>,
    call_id: String,
    #[serde(default)]
    parent_call_id: Option<String>,
    #[serde(default)]
    child_seq: Option<u32>,
    #[serde(default)]
    frame_seq: Option<u64>,
    tool_name: String,
    ok: bool,
    status: String,
    duration_ms: f64,
    created_at: String,
    target_args: String,
    digest_text: String,
    error_head: String,
    raw_args_bytes: usize,
    raw_out_bytes: usize,
    raw_out_lines: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdxEntry {
    ptr: String,
    shard_id: String,
    session_id: String,
    #[serde(default)]
    turn_id: Option<String>,
    call_id: String,
    #[serde(default)]
    parent_call_id: Option<String>,
    #[serde(default)]
    child_seq: Option<u32>,
    #[serde(default)]
    frame_seq: Option<u64>,
    tool_name: String,
    ok: bool,
    status: String,
    duration_ms: f64,
    created_at: String,
    target_args: String,
    digest_text: String,
    error_head: String,
    raw_args_bytes: usize,
    raw_out_bytes: usize,
    raw_out_lines: u32,
    pack_offset: u64,
    pack_len: u32,
}

impl IdxEntry {
    fn to_digest_row(&self) -> ToolDigestRow {
        ToolDigestRow {
            ptr: self.ptr.clone(),
            shard_id: self.shard_id.clone(),
            session_id: self.session_id.clone(),
            turn_id: self.turn_id.clone(),
            call_id: self.call_id.clone(),
            parent_call_id: self.parent_call_id.clone(),
            child_seq: self.child_seq,
            frame_seq: self.frame_seq,
            tool_name: self.tool_name.clone(),
            ok: self.ok,
            status: self.status.clone(),
            duration_ms: self.duration_ms,
            created_at: self.created_at.clone(),
            target_args: self.target_args.clone(),
            digest_text: self.digest_text.clone(),
            error_head: self.error_head.clone(),
            raw_args_bytes: self.raw_args_bytes,
            raw_out_bytes: self.raw_out_bytes,
            raw_out_lines: self.raw_out_lines,
        }
    }

    fn searchable_lower(&self) -> String {
        format!(
            "{} {} {} {}",
            self.tool_name, self.target_args, self.digest_text, self.error_head
        )
        .to_lowercase()
    }
}

struct LoadedShardIndex {
    entries: Vec<IdxEntry>,
    by_key: HashMap<(String, String), usize>,
    children_by_parent: HashMap<(String, String), Vec<usize>>,
    postings: HashMap<String, Vec<usize>>,
    last_access: u64,
}

impl LoadedShardIndex {
    fn new(tick: u64) -> Self {
        Self {
            entries: Vec::new(),
            by_key: HashMap::new(),
            children_by_parent: HashMap::new(),
            postings: HashMap::new(),
            last_access: tick,
        }
    }

    fn insert_entry(&mut self, entry: IdxEntry) {
        let idx = self.entries.len();
        let key = (entry.session_id.clone(), entry.call_id.clone());
        self.by_key.insert(key, idx);
        if let Some(parent) = &entry.parent_call_id {
            self.children_by_parent
                .entry((entry.session_id.clone(), parent.clone()))
                .or_default()
                .push(idx);
        }
        let lower = entry.searchable_lower();
        let grams = tokenize_2grams(&lower);
        for g in grams {
            self.postings.entry(g).or_default().push(idx);
        }
        self.entries.push(entry);
    }
}

struct InnerState {
    manifest: Manifest,
    /// In-memory index cache: active shard + up to `max_lru_shards` sealed shards.
    shard_cache: HashMap<String, LoadedShardIndex>,
    tick: u64,
}

/// Pure-Rust rolling-shard `ToolLogStore` backed by `.pack` + `.idx` files.
pub struct RollingPackToolStore {
    root_dir: PathBuf,
    max_shard_bytes: u64,
    max_lru_shards: usize,
    inner: Mutex<InnerState>,
}

impl RollingPackToolStore {
    pub fn open(root_dir: PathBuf) -> Result<Self, ToolStoreError> {
        Self::open_with_config(root_dir, DEFAULT_MAX_SHARD_BYTES, DEFAULT_READ_LRU_SHARDS)
    }

    pub fn open_with_config(
        root_dir: PathBuf,
        max_shard_bytes: u64,
        max_lru_shards: usize,
    ) -> Result<Self, ToolStoreError> {
        // Lazy directory creation: never mkdir on startup so read-only / idle
        // kernel processes leave dataDir untouched (honors g2a readonly invariant).
        let manifest_path = root_dir.join("manifest.json");
        let manifest = if manifest_path.exists() {
            let raw = fs::read_to_string(&manifest_path)
                .map_err(|e| ToolStoreError::Io(format!("read manifest.json failed: {}", e)))?;
            serde_json::from_str::<Manifest>(&raw).unwrap_or_default()
        } else {
            Manifest::default()
        };
        Ok(Self {
            root_dir,
            max_shard_bytes: max_shard_bytes.max(1024),
            max_lru_shards: max_lru_shards.max(1),
            inner: Mutex::new(InnerState {
                manifest,
                shard_cache: HashMap::new(),
                tick: 0,
            }),
        })
    }

    fn ensure_root_dir(&self) -> Result<(), ToolStoreError> {
        if !self.root_dir.exists() {
            fs::create_dir_all(&self.root_dir)
                .map_err(|e| ToolStoreError::Io(format!("create tool-logs dir failed: {}", e)))?;
        }
        Ok(())
    }

    fn manifest_path(&self) -> PathBuf {
        self.root_dir.join("manifest.json")
    }

    fn shard_files(shard_id: &str) -> Result<(String, String), ToolStoreError> {
        if !is_valid_shard_id(shard_id) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "invalid shard id: {}",
                shard_id
            )));
        }
        let ym = &shard_id[..6];
        let part = &shard_id[6..]; // e.g. "p1"
        Ok((
            format!("tool-logs-{}-{}.pack", ym, part),
            format!("tool-logs-{}-{}.idx", ym, part),
        ))
    }

    fn save_manifest(&self, manifest: &Manifest) -> Result<(), ToolStoreError> {
        self.ensure_root_dir()?;
        let bytes = serde_json::to_vec_pretty(manifest)
            .map_err(|e| ToolStoreError::Io(format!("serialize manifest failed: {}", e)))?;
        let tmp_path = self.root_dir.join("manifest.json.tmp");
        let final_path = self.manifest_path();
        {
            let mut f = File::create(&tmp_path)
                .map_err(|e| ToolStoreError::Io(format!("create manifest tmp failed: {}", e)))?;
            f.write_all(&bytes)
                .map_err(|e| ToolStoreError::Io(format!("write manifest tmp failed: {}", e)))?;
            let _ = f.sync_all();
        }
        // On Windows, rename over an existing file can fail; replace cleanly.
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&tmp_path, &final_path)
            .map_err(|e| ToolStoreError::Io(format!("commit manifest.json failed: {}", e)))?;
        Ok(())
    }

    fn ensure_shard_loaded<'a>(
        &self,
        st: &'a mut InnerState,
        shard_id: &str,
    ) -> Result<&'a mut LoadedShardIndex, ToolStoreError> {
        st.tick = st.tick.wrapping_add(1);
        let tick = st.tick;

        if st.shard_cache.contains_key(shard_id) {
            if let Some(entry) = st.shard_cache.get_mut(shard_id) {
                entry.last_access = tick;
            }
            return st.shard_cache.get_mut(shard_id).ok_or_else(|| {
                ToolStoreError::Io(format!("shard cache lookup failed: {}", shard_id))
            });
        }

        let (pack_name, idx_name) = Self::shard_files(shard_id)?;
        let pack_path = self.root_dir.join(&pack_name);
        let idx_path = self.root_dir.join(&idx_name);

        let mut loaded = LoadedShardIndex::new(tick);
        let mut need_rebuild = !idx_path.exists() && pack_path.exists();

        if idx_path.exists() {
            match File::open(&idx_path) {
                Ok(f) => {
                    let reader = BufReader::new(f);
                    for line_res in reader.lines() {
                        match line_res {
                            Ok(line) => {
                                let trimmed = line.trim();
                                if trimmed.is_empty() {
                                    continue;
                                }
                                match serde_json::from_str::<IdxEntry>(trimmed) {
                                    Ok(ent) => loaded.insert_entry(ent),
                                    Err(_) => {
                                        need_rebuild = true;
                                        break;
                                    }
                                }
                            }
                            Err(_) => {
                                need_rebuild = true;
                                break;
                            }
                        }
                    }
                }
                Err(_) => {
                    need_rebuild = true;
                }
            }
        }

        if need_rebuild && pack_path.exists() {
            loaded = self.rebuild_idx_from_pack(shard_id, &pack_path, &idx_path, tick)?;
        }

        // Evict LRU sealed shards if cache exceeds capacity (never evict active shard).
        let active_id = st.manifest.active_shard_id.clone();
        while st.shard_cache.len() > self.max_lru_shards {
            let victim = st
                .shard_cache
                .iter()
                .filter(|(k, _)| active_id.as_deref() != Some(k.as_str()))
                .min_by_key(|(_, v)| v.last_access)
                .map(|(k, _)| k.clone());
            if let Some(v) = victim {
                st.shard_cache.remove(&v);
            } else {
                break;
            }
        }

        st.shard_cache.insert(shard_id.to_string(), loaded);
        st.shard_cache
            .get_mut(shard_id)
            .ok_or_else(|| ToolStoreError::Io(format!("shard cache insert failed: {}", shard_id)))
    }

    fn rebuild_idx_from_pack(
        &self,
        shard_id: &str,
        pack_path: &Path,
        idx_path: &Path,
        tick: u64,
    ) -> Result<LoadedShardIndex, ToolStoreError> {
        let mut f = File::open(pack_path)
            .map_err(|e| ToolStoreError::Io(format!("open pack for rebuild failed: {}", e)))?;
        let file_len = f
            .metadata()
            .map_err(|e| ToolStoreError::Io(format!("stat pack failed: {}", e)))?
            .len();

        let mut loaded = LoadedShardIndex::new(tick);
        let mut rebuilt_lines = Vec::new();
        let mut offset = 0u64;

        while offset + (FRAME_HEADER_LEN as u64) <= file_len {
            f.seek(SeekFrom::Start(offset))
                .map_err(|e| ToolStoreError::Io(format!("seek pack failed: {}", e)))?;
            let mut hdr = [0u8; FRAME_HEADER_LEN];
            if f.read_exact(&mut hdr).is_err() {
                break;
            }
            if &hdr[0..4] != FRAME_MAGIC || hdr[4] != FRAME_VERSION {
                break;
            }
            let payload_len = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
            let expected_crc = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]);
            let payload_len_usize = payload_len as usize;
            let frame_total = (FRAME_HEADER_LEN as u64).saturating_add(u64::from(payload_len));
            if payload_len_usize > MAX_FRAME_PAYLOAD_BYTES || offset + frame_total > file_len {
                break;
            }
            let mut payload = vec![0u8; payload_len_usize];
            if f.read_exact(&mut payload).is_err() {
                break;
            }
            if crc32_ieee(&payload) != expected_crc {
                break;
            }
            if payload.len() < 4 {
                break;
            }
            let meta_len =
                u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
            if 4 + meta_len > payload.len() {
                break;
            }
            if let Ok(meta) = serde_json::from_slice::<FrameMeta>(&payload[4..4 + meta_len]) {
                let pack_len = u32::try_from(frame_total).unwrap_or(u32::MAX);
                let ent = IdxEntry {
                    ptr: meta.ptr,
                    shard_id: shard_id.to_string(),
                    session_id: meta.session_id,
                    turn_id: meta.turn_id,
                    call_id: meta.call_id,
                    parent_call_id: meta.parent_call_id,
                    child_seq: meta.child_seq,
                    frame_seq: meta.frame_seq,
                    tool_name: meta.tool_name,
                    ok: meta.ok,
                    status: meta.status,
                    duration_ms: meta.duration_ms,
                    created_at: meta.created_at,
                    target_args: meta.target_args,
                    digest_text: meta.digest_text,
                    error_head: meta.error_head,
                    raw_args_bytes: meta.raw_args_bytes,
                    raw_out_bytes: meta.raw_out_bytes,
                    raw_out_lines: meta.raw_out_lines,
                    pack_offset: offset,
                    pack_len,
                };
                if let Ok(line) = serde_json::to_string(&ent) {
                    rebuilt_lines.push(line);
                }
                loaded.insert_entry(ent);
            }
            offset = offset.saturating_add(frame_total);
        }

        // Persist rebuilt .idx cleanly
        let tmp_idx = idx_path.with_extension("idx.tmp");
        if let Ok(mut out) = File::create(&tmp_idx) {
            for line in &rebuilt_lines {
                let _ = writeln!(out, "{}", line);
            }
            let _ = out.sync_all();
            if idx_path.exists() {
                let _ = fs::remove_file(idx_path);
            }
            let _ = fs::rename(&tmp_idx, idx_path);
        }

        Ok(loaded)
    }

    fn read_record_from_pack(
        &self,
        shard_id: &str,
        offset: u64,
        pack_len: u32,
    ) -> Result<ToolRecord, ToolStoreError> {
        let (pack_name, _) = Self::shard_files(shard_id)?;
        let pack_path = self.root_dir.join(&pack_name);
        let mut f = File::open(&pack_path)
            .map_err(|e| ToolStoreError::Io(format!("open pack {} failed: {}", pack_name, e)))?;
        f.seek(SeekFrom::Start(offset))
            .map_err(|e| ToolStoreError::Io(format!("seek pack failed: {}", e)))?;

        let frame_len = pack_len as usize;
        if !(FRAME_HEADER_LEN..=MAX_FRAME_PAYLOAD_BYTES + FRAME_HEADER_LEN).contains(&frame_len) {
            return Err(ToolStoreError::CorruptFrame(format!(
                "invalid frame length {} at offset {}",
                frame_len, offset
            )));
        }

        let mut frame = vec![0u8; frame_len];
        f.read_exact(&mut frame)
            .map_err(|e| ToolStoreError::CorruptFrame(format!("short frame read: {}", e)))?;

        if &frame[0..4] != FRAME_MAGIC {
            return Err(ToolStoreError::CorruptFrame("bad frame magic".into()));
        }
        if frame[4] != FRAME_VERSION {
            return Err(ToolStoreError::CorruptFrame(format!(
                "unsupported frame version {}",
                frame[4]
            )));
        }
        let args_codec = PayloadCodec::from_u8(frame[5])
            .ok_or_else(|| ToolStoreError::CorruptFrame("unknown args codec".into()))?;
        let out_codec = PayloadCodec::from_u8(frame[6])
            .ok_or_else(|| ToolStoreError::CorruptFrame("unknown out codec".into()))?;

        let payload_len = u32::from_le_bytes([frame[8], frame[9], frame[10], frame[11]]) as usize;
        let expected_crc = u32::from_le_bytes([frame[12], frame[13], frame[14], frame[15]]);
        if FRAME_HEADER_LEN + payload_len > frame.len() {
            return Err(ToolStoreError::CorruptFrame(
                "payload length exceeds frame size".into(),
            ));
        }
        let payload = &frame[FRAME_HEADER_LEN..FRAME_HEADER_LEN + payload_len];
        let actual_crc = crc32_ieee(payload);
        if actual_crc != expected_crc {
            return Err(ToolStoreError::CorruptFrame(format!(
                "crc32 mismatch: expected {:08x}, got {:08x}",
                expected_crc, actual_crc
            )));
        }

        let mut cursor = 0usize;
        let read_chunk = |cur: &mut usize| -> Result<&[u8], ToolStoreError> {
            if *cur + 4 > payload.len() {
                return Err(ToolStoreError::CorruptFrame(
                    "truncated chunk length prefix".into(),
                ));
            }
            let len = u32::from_le_bytes([
                payload[*cur],
                payload[*cur + 1],
                payload[*cur + 2],
                payload[*cur + 3],
            ]) as usize;
            *cur += 4;
            if *cur + len > payload.len() {
                return Err(ToolStoreError::CorruptFrame("truncated chunk body".into()));
            }
            let slice = &payload[*cur..*cur + len];
            *cur += len;
            Ok(slice)
        };

        let meta_bytes = read_chunk(&mut cursor)?;
        let args_blob = read_chunk(&mut cursor)?;
        let out_blob = read_chunk(&mut cursor)?;

        let meta: FrameMeta = serde_json::from_slice(meta_bytes)
            .map_err(|e| ToolStoreError::CorruptFrame(format!("decode meta json failed: {}", e)))?;

        let args_raw = decode_payload(args_codec, args_blob, MAX_DECOMPRESS_BYTES)
            .map_err(map_decode_error)?;
        let out_raw =
            decode_payload(out_codec, out_blob, MAX_DECOMPRESS_BYTES).map_err(map_decode_error)?;

        let raw_args_json = String::from_utf8_lossy(&args_raw).into_owned();
        let raw_output = String::from_utf8_lossy(&out_raw).into_owned();

        Ok(ToolRecord {
            ptr: meta.ptr,
            shard_id: meta.shard_id,
            session_id: meta.session_id,
            turn_id: meta.turn_id,
            call_id: meta.call_id,
            parent_call_id: meta.parent_call_id,
            child_seq: meta.child_seq,
            frame_seq: meta.frame_seq,
            tool_name: meta.tool_name,
            ok: meta.ok,
            status: meta.status,
            duration_ms: meta.duration_ms,
            created_at: meta.created_at,
            target_args: meta.target_args,
            digest_text: meta.digest_text,
            error_head: meta.error_head,
            raw_args_json,
            raw_args_bytes: meta.raw_args_bytes,
            raw_output,
            raw_out_bytes: meta.raw_out_bytes,
            raw_out_lines: meta.raw_out_lines,
        })
    }

    fn check_shard_status(&self, st: &InnerState, shard_id: &str) -> Result<bool, ToolStoreError> {
        if let Some(pruned) = st.manifest.pruned_shards.get(shard_id) {
            return Err(ToolStoreError::ShardPruned {
                shard_id: pruned.shard_id.clone(),
                note: "该分卷已超期或超额清理，请以对话内折叠摘要为准".to_string(),
            });
        }
        if let Some(arch) = st.manifest.archived_shards.get(shard_id) {
            return Err(ToolStoreError::ShardArchived {
                shard_id: arch.shard_id.clone(),
                archive_path: arch.archive_path.clone(),
                note: "该分卷已迁移至冷备归档目录，请以对话内折叠摘要或冷备为准".to_string(),
            });
        }
        Ok(st.manifest.shards.iter().any(|s| s.shard_id == shard_id))
    }

    fn seal_shard(
        &self,
        meta: &mut ShardMeta,
        now_iso: &str,
        now_ms: u64,
    ) -> Result<(), ToolStoreError> {
        if meta.sealed {
            return Ok(());
        }
        let pack_path = self.root_dir.join(&meta.pack_file);
        if pack_path.exists() {
            if let Ok(f) = OpenOptions::new().read(true).open(&pack_path) {
                let _ = f.sync_all();
            }
            if let Ok(hash) = sha256_file_hex(&pack_path) {
                meta.sha256 = Some(hash);
            }
            if let Ok(m) = fs::metadata(&pack_path) {
                meta.pack_bytes = m.len();
            }
        }
        let idx_path = self.root_dir.join(&meta.idx_file);
        if let Ok(m) = fs::metadata(&idx_path) {
            meta.idx_bytes = m.len();
        }
        meta.sealed = true;
        meta.sealed_at = Some(now_iso.to_string());
        meta.sealed_epoch_ms = Some(now_ms);
        Ok(())
    }

    fn select_target_shard(
        &self,
        st: &mut InnerState,
        rec: &ToolRecordInput,
        ym: &str,
        now_iso: &str,
        now_ms: u64,
    ) -> Result<(String, bool), ToolStoreError> {
        // 1. Explicit pin (for PTC parent/child co-location)
        if let Some(pin) = rec.pin_shard_id.as_deref() {
            if is_valid_shard_id(pin) {
                if let Some(m) = st.manifest.shards.iter().find(|s| s.shard_id == pin) {
                    if !m.sealed {
                        return Ok((m.shard_id.clone(), false));
                    }
                }
            }
        }

        // 2. Implicit PTC parent co-location: locate parent in active or most recent unsealed shard
        if let Some(parent_id) = rec.parent_call_id.as_deref() {
            if let Some(active_id) = st.manifest.active_shard_id.clone() {
                let has_parent = {
                    let loaded = self.ensure_shard_loaded(st, &active_id)?;
                    loaded
                        .by_key
                        .contains_key(&(rec.session_id.clone(), parent_id.to_string()))
                };
                if has_parent {
                    // Gracefully allow child records into parent's active shard even if near cap
                    return Ok((active_id, false));
                }
            }
        }

        // 3. Normal rolling check on active shard
        let mut rolled = false;
        let need_new = match st.manifest.active_shard_id.clone() {
            None => true,
            Some(active_id) => {
                if let Some(idx) = st
                    .manifest
                    .shards
                    .iter()
                    .position(|s| s.shard_id == active_id)
                {
                    let should_seal = st.manifest.shards[idx].year_month != ym
                        || st.manifest.shards[idx].pack_bytes >= self.max_shard_bytes;
                    if should_seal {
                        self.seal_shard(&mut st.manifest.shards[idx], now_iso, now_ms)?;
                        rolled = true;
                        true
                    } else {
                        false
                    }
                } else {
                    true
                }
            }
        };

        if !need_new {
            if let Some(active_id) = st.manifest.active_shard_id.clone() {
                return Ok((active_id, false));
            }
        }

        // Allocate next part number for `ym`
        let max_part = st
            .manifest
            .shards
            .iter()
            .filter(|s| s.year_month == ym)
            .map(|s| s.part)
            .max()
            .unwrap_or(0);
        // Also avoid colliding with already pruned/archived shard ids in the same month
        let mut next_part = max_part.saturating_add(1);
        loop {
            let cand = format!("{}p{}", ym, next_part);
            let exists_anywhere = st.manifest.shards.iter().any(|s| s.shard_id == cand)
                || st.manifest.pruned_shards.contains_key(&cand)
                || st.manifest.archived_shards.contains_key(&cand);
            if !exists_anywhere {
                let (pack_file, idx_file) = Self::shard_files(&cand)?;
                let meta = ShardMeta {
                    shard_id: cand.clone(),
                    year_month: ym.to_string(),
                    part: next_part,
                    pack_file,
                    idx_file,
                    sealed: false,
                    pack_bytes: 0,
                    idx_bytes: 0,
                    record_count: 0,
                    created_at: now_iso.to_string(),
                    created_epoch_ms: now_ms,
                    sealed_at: None,
                    sealed_epoch_ms: None,
                    sha256: None,
                };
                st.manifest.shards.push(meta);
                st.manifest.active_shard_id = Some(cand.clone());
                return Ok((cand, rolled));
            }
            next_part = next_part.saturating_add(1);
        }
    }
}

impl ToolLogStore for RollingPackToolStore {
    fn put(&self, rec: ToolRecordInput) -> Result<PutReceipt, ToolStoreError> {
        if !is_valid_token_segment(&rec.session_id, false) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "invalid sessionId: {}",
                rec.session_id
            )));
        }
        if !is_valid_token_segment(&rec.call_id, true) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "invalid callId: {}",
                rec.call_id
            )));
        }

        let now_ms = current_epoch_ms();
        let created_at = rec
            .created_at
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| format_iso_utc(now_ms));
        let ym = extract_year_month(&created_at).unwrap_or_else(|| year_month_utc(now_ms));

        let raw_args_bytes = rec.raw_args_json.len();
        let raw_out_bytes = rec.raw_output.len();
        let raw_out_lines = count_text_lines(&rec.raw_output);
        let (args_codec, args_blob) =
            encode_payload(rec.raw_args_json.as_bytes()).map_err(ToolStoreError::Io)?;
        let (out_codec, out_blob) =
            encode_payload(rec.raw_output.as_bytes()).map_err(ToolStoreError::Io)?;

        let mut st = self.inner.lock();
        let (shard_id, rolled_new_shard) =
            self.select_target_shard(&mut st, &rec, &ym, &created_at, now_ms)?;

        let ptr = ToolPtr::make(&shard_id, &rec.session_id, &rec.call_id, None, None)?.base_ptr;
        let status = if rec.status.trim().is_empty() {
            if rec.ok {
                "ok".to_string()
            } else {
                "error".to_string()
            }
        } else {
            rec.status.trim().to_string()
        };
        let duration_ms = if rec.duration_ms.is_finite() && rec.duration_ms >= 0.0 {
            rec.duration_ms
        } else {
            0.0
        };

        let meta = FrameMeta {
            ptr: ptr.clone(),
            shard_id: shard_id.clone(),
            session_id: rec.session_id.clone(),
            turn_id: rec.turn_id.clone(),
            call_id: rec.call_id.clone(),
            parent_call_id: rec.parent_call_id.clone(),
            child_seq: rec.child_seq,
            frame_seq: rec.frame_seq,
            tool_name: rec.tool_name.clone(),
            ok: rec.ok,
            status,
            duration_ms,
            created_at: created_at.clone(),
            target_args: rec.target_args.clone(),
            digest_text: rec.digest_text.clone(),
            error_head: rec.error_head.clone(),
            raw_args_bytes,
            raw_out_bytes,
            raw_out_lines,
        };

        let meta_bytes = serde_json::to_vec(&meta)
            .map_err(|e| ToolStoreError::Io(format!("serialize frame meta failed: {}", e)))?;
        let payload_len = 4usize
            .saturating_add(meta_bytes.len())
            .saturating_add(4)
            .saturating_add(args_blob.len())
            .saturating_add(4)
            .saturating_add(out_blob.len());
        if payload_len > MAX_FRAME_PAYLOAD_BYTES {
            return Err(ToolStoreError::Io(format!(
                "tool record payload {} exceeds safety cap {}",
                payload_len, MAX_FRAME_PAYLOAD_BYTES
            )));
        }

        let mut payload = Vec::with_capacity(payload_len);
        payload.extend_from_slice(&(meta_bytes.len() as u32).to_le_bytes());
        payload.extend_from_slice(&meta_bytes);
        payload.extend_from_slice(&(args_blob.len() as u32).to_le_bytes());
        payload.extend_from_slice(&args_blob);
        payload.extend_from_slice(&(out_blob.len() as u32).to_le_bytes());
        payload.extend_from_slice(&out_blob);

        let crc = crc32_ieee(&payload);
        let mut header = [0u8; FRAME_HEADER_LEN];
        header[0..4].copy_from_slice(FRAME_MAGIC);
        header[4] = FRAME_VERSION;
        header[5] = args_codec as u8;
        header[6] = out_codec as u8;
        header[7] = 0;
        header[8..12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        header[12..16].copy_from_slice(&crc.to_le_bytes());

        self.ensure_root_dir()?;
        let (pack_file, idx_file) = Self::shard_files(&shard_id)?;
        let pack_path = self.root_dir.join(&pack_file);
        let idx_path = self.root_dir.join(&idx_file);

        let mut pf = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&pack_path)
            .map_err(|e| ToolStoreError::Io(format!("open pack for append failed: {}", e)))?;
        let pack_offset = pf
            .seek(SeekFrom::End(0))
            .map_err(|e| ToolStoreError::Io(format!("seek pack end failed: {}", e)))?;
        pf.write_all(&header)
            .and_then(|_| pf.write_all(&payload))
            .map_err(|e| ToolStoreError::Io(format!("append pack failed: {}", e)))?;
        let frame_total_len = (FRAME_HEADER_LEN + payload.len()) as u32;
        let new_pack_bytes = pack_offset.saturating_add(u64::from(frame_total_len));

        let idx_entry = IdxEntry {
            ptr: meta.ptr,
            shard_id: meta.shard_id,
            session_id: meta.session_id,
            turn_id: meta.turn_id,
            call_id: meta.call_id,
            parent_call_id: meta.parent_call_id,
            child_seq: meta.child_seq,
            frame_seq: meta.frame_seq,
            tool_name: meta.tool_name,
            ok: meta.ok,
            status: meta.status,
            duration_ms: meta.duration_ms,
            created_at: meta.created_at,
            target_args: meta.target_args,
            digest_text: meta.digest_text,
            error_head: meta.error_head,
            raw_args_bytes: meta.raw_args_bytes,
            raw_out_bytes: meta.raw_out_bytes,
            raw_out_lines: meta.raw_out_lines,
            pack_offset,
            pack_len: frame_total_len,
        };

        let idx_line = serde_json::to_string(&idx_entry)
            .map_err(|e| ToolStoreError::Io(format!("serialize idx entry failed: {}", e)))?;
        let mut idxf = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&idx_path)
            .map_err(|e| ToolStoreError::Io(format!("open idx for append failed: {}", e)))?;
        writeln!(idxf, "{}", idx_line)
            .map_err(|e| ToolStoreError::Io(format!("append idx failed: {}", e)))?;
        let new_idx_bytes = idxf.metadata().map(|m| m.len()).unwrap_or(0);

        {
            let loaded = self.ensure_shard_loaded(&mut st, &shard_id)?;
            loaded.insert_entry(idx_entry);
        }

        if let Some(sm) = st
            .manifest
            .shards
            .iter_mut()
            .find(|s| s.shard_id == shard_id)
        {
            sm.pack_bytes = new_pack_bytes;
            sm.idx_bytes = new_idx_bytes;
            sm.record_count = sm.record_count.saturating_add(1);
        }
        self.save_manifest(&st.manifest)?;

        Ok(PutReceipt {
            ok: true,
            ptr,
            shard_id,
            session_id: rec.session_id,
            call_id: rec.call_id,
            raw_args_bytes,
            raw_out_bytes,
            raw_out_lines,
            args_codec: args_codec.as_str().to_string(),
            out_codec: out_codec.as_str().to_string(),
            rolled_new_shard,
        })
    }

    fn get_by_ptr(&self, ptr: &ToolPtr) -> Result<Option<ToolRecord>, ToolStoreError> {
        let loc = {
            let mut st = self.inner.lock();
            if !self.check_shard_status(&st, &ptr.shard_id)? {
                return Ok(None);
            }
            let loaded = self.ensure_shard_loaded(&mut st, &ptr.shard_id)?;
            // If childSeq is requested on a parent ptr, locate that child inside the same shard
            let entry_opt = if let Some(cseq) = ptr.child_seq {
                loaded
                    .children_by_parent
                    .get(&(ptr.session_id.clone(), ptr.call_id.clone()))
                    .and_then(|indices| {
                        indices.iter().copied().find_map(|i| {
                            loaded.entries.get(i).filter(|e| e.child_seq == Some(cseq))
                        })
                    })
            } else {
                loaded
                    .by_key
                    .get(&(ptr.session_id.clone(), ptr.call_id.clone()))
                    .and_then(|&i| loaded.entries.get(i))
            };
            entry_opt.map(|e| (e.shard_id.clone(), e.pack_offset, e.pack_len))
        };

        let Some((sid, offset, len)) = loc else {
            return Ok(None);
        };
        let record = self.read_record_from_pack(&sid, offset, len)?;
        Ok(Some(record))
    }

    fn get_by_session_call(
        &self,
        session_id: &str,
        call_id: &str,
    ) -> Result<Option<ToolRecord>, ToolStoreError> {
        if !is_valid_token_segment(session_id, false) || !is_valid_token_segment(call_id, true) {
            return Ok(None);
        }
        let loc = {
            let mut st = self.inner.lock();
            let shard_ids: Vec<String> = st
                .manifest
                .shards
                .iter()
                .rev()
                .map(|s| s.shard_id.clone())
                .collect();
            let mut found = None;
            for sid in shard_ids {
                let loaded = self.ensure_shard_loaded(&mut st, &sid)?;
                if let Some(&i) = loaded
                    .by_key
                    .get(&(session_id.to_string(), call_id.to_string()))
                {
                    if let Some(e) = loaded.entries.get(i) {
                        found = Some((e.shard_id.clone(), e.pack_offset, e.pack_len));
                        break;
                    }
                }
            }
            found
        };
        let Some((sid, offset, len)) = loc else {
            return Ok(None);
        };
        Ok(Some(self.read_record_from_pack(&sid, offset, len)?))
    }

    fn read_slice(
        &self,
        ptr: &ToolPtr,
        start_line: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<SliceResult, ToolStoreError> {
        let Some(rec) = self.get_by_ptr(ptr)? else {
            return Ok(SliceResult {
                ok: false,
                ptr: ptr.raw.clone(),
                tool_name: String::new(),
                start_line: start_line.max(1),
                end_line: 0,
                total_lines: 0,
                total_bytes: 0,
                truncated: false,
                text: String::new(),
            });
        };

        let target_text = if let Some(arg_key) = ptr.arg_key.as_deref() {
            extract_arg_field_text(&rec.raw_args_json, arg_key)
        } else {
            rec.raw_output.clone()
        };

        let all_lines: Vec<&str> = target_text.lines().collect();
        let total_lines = all_lines.len();
        let total_bytes = target_text.len();

        let safe_start = start_line.max(1);
        let safe_limit = limit.clamp(1, 200);
        let safe_max_bytes = max_bytes.clamp(256, 64 * 1024);

        if safe_start > total_lines {
            return Ok(SliceResult {
                ok: true,
                ptr: ptr.raw.clone(),
                tool_name: rec.tool_name,
                start_line: safe_start,
                end_line: total_lines,
                total_lines,
                total_bytes,
                truncated: false,
                text: String::new(),
            });
        }

        let start_idx = safe_start - 1;
        let end_idx = start_idx.saturating_add(safe_limit).min(total_lines);
        let mut out = String::new();
        let mut actual_end = start_idx;
        let mut truncated = end_idx < total_lines;

        for (offset, line) in all_lines[start_idx..end_idx].iter().enumerate() {
            let line_no = start_idx + offset + 1;
            let prefix = format!("{}: ", line_no);
            let need = prefix.len() + line.len() + if out.is_empty() { 0 } else { 1 };
            if !out.is_empty() && out.len().saturating_add(need) > safe_max_bytes {
                truncated = true;
                break;
            }
            if !out.is_empty() {
                out.push('\n');
            }
            if out.len().saturating_add(prefix.len() + line.len()) > safe_max_bytes {
                let remain = safe_max_bytes.saturating_sub(out.len().saturating_add(prefix.len()));
                out.push_str(&prefix);
                out.push_str(safe_truncate_utf8(line, remain));
                actual_end = line_no;
                truncated = true;
                break;
            }
            out.push_str(&prefix);
            out.push_str(line);
            actual_end = line_no;
        }

        Ok(SliceResult {
            ok: true,
            ptr: ptr.raw.clone(),
            tool_name: rec.tool_name,
            start_line: safe_start,
            end_line: actual_end,
            total_lines,
            total_bytes,
            truncated,
            text: out,
        })
    }

    fn grep_record(
        &self,
        ptr: &ToolPtr,
        pattern: &str,
        ctx_lines: usize,
        max_hits: usize,
    ) -> Result<GrepResult, ToolStoreError> {
        let Some(rec) = self.get_by_ptr(ptr)? else {
            return Ok(GrepResult {
                ok: false,
                ptr: ptr.raw.clone(),
                tool_name: String::new(),
                pattern: pattern.to_string(),
                total_lines: 0,
                total_hits: 0,
                truncated: false,
                hits: Vec::new(),
            });
        };

        let target_text = if let Some(arg_key) = ptr.arg_key.as_deref() {
            extract_arg_field_text(&rec.raw_args_json, arg_key)
        } else {
            rec.raw_output.clone()
        };

        let all_lines: Vec<&str> = target_text.lines().collect();
        let total_lines = all_lines.len();
        let needle = pattern.trim().to_lowercase();
        if needle.is_empty() {
            return Ok(GrepResult {
                ok: true,
                ptr: ptr.raw.clone(),
                tool_name: rec.tool_name,
                pattern: pattern.to_string(),
                total_lines,
                total_hits: 0,
                truncated: false,
                hits: Vec::new(),
            });
        }

        let safe_ctx = ctx_lines.min(10);
        let safe_max_hits = max_hits.clamp(1, 200);
        let mut hits = Vec::new();
        let mut total_hits = 0usize;

        for (i, line) in all_lines.iter().enumerate() {
            if line.to_lowercase().contains(&needle) {
                total_hits += 1;
                if hits.len() < safe_max_hits {
                    let b_start = i.saturating_sub(safe_ctx);
                    let a_end = i
                        .saturating_add(1)
                        .saturating_add(safe_ctx)
                        .min(total_lines);
                    let before = all_lines[b_start..i]
                        .iter()
                        .map(|s| safe_truncate_utf8(s, 400).to_string())
                        .collect();
                    let after = all_lines[(i + 1).min(total_lines)..a_end]
                        .iter()
                        .map(|s| safe_truncate_utf8(s, 400).to_string())
                        .collect();
                    hits.push(GrepHit {
                        line: i + 1,
                        text: safe_truncate_utf8(line, 600).to_string(),
                        before,
                        after,
                    });
                }
            }
        }

        Ok(GrepResult {
            ok: true,
            ptr: ptr.raw.clone(),
            tool_name: rec.tool_name,
            pattern: pattern.to_string(),
            total_lines,
            total_hits,
            truncated: total_hits > hits.len(),
            hits,
        })
    }

    fn list_children(
        &self,
        parent_ptr: &ToolPtr,
        only_failed: bool,
    ) -> Result<Vec<ToolDigestRow>, ToolStoreError> {
        let mut st = self.inner.lock();
        if !self.check_shard_status(&st, &parent_ptr.shard_id)? {
            return Ok(Vec::new());
        }
        let loaded = self.ensure_shard_loaded(&mut st, &parent_ptr.shard_id)?;
        let Some(indices) = loaded
            .children_by_parent
            .get(&(parent_ptr.session_id.clone(), parent_ptr.call_id.clone()))
        else {
            return Ok(Vec::new());
        };
        let mut rows: Vec<ToolDigestRow> = indices
            .iter()
            .filter_map(|&i| loaded.entries.get(i))
            .filter(|e| !only_failed || !e.ok)
            .map(IdxEntry::to_digest_row)
            .collect();
        rows.sort_by_key(|r| r.child_seq.unwrap_or(u32::MAX));
        Ok(rows)
    }

    fn search_digests(&self, query: &SearchQuery) -> Result<SearchResult, ToolStoreError> {
        let t0 = Instant::now();
        let q_raw = query.query.trim();
        let q_lower = q_raw.to_lowercase();
        let limit = query.limit.clamp(1, 200);
        let terms: Vec<String> = q_lower
            .split_whitespace()
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        let query_grams = tokenize_2grams(&q_lower);

        let mut st = self.inner.lock();
        let shard_ids: Vec<String> = st
            .manifest
            .shards
            .iter()
            .rev()
            .map(|s| s.shard_id.clone())
            .collect();

        let mut hits = Vec::new();
        let mut shards_scanned = 0usize;

        for sid in shard_ids {
            if hits.len() >= limit {
                break;
            }
            shards_scanned += 1;
            let loaded = self.ensure_shard_loaded(&mut st, &sid)?;

            // Use 2-gram inverted index when query has >=1 gram, else scan newest entries first
            let candidate_indices: Vec<usize> = if !query_grams.is_empty() {
                let mut counts: HashMap<usize, usize> = HashMap::new();
                for g in &query_grams {
                    if let Some(list) = loaded.postings.get(g) {
                        for &idx in list {
                            *counts.entry(idx).or_insert(0) += 1;
                        }
                    }
                }
                let mut scored: Vec<(usize, usize)> = counts.into_iter().collect();
                // Higher gram overlap first, then newest entry first
                scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
                scored.into_iter().map(|(idx, _)| idx).collect()
            } else {
                (0..loaded.entries.len()).rev().collect()
            };

            let mut seen_calls: HashSet<(&str, &str)> = HashSet::new();
            for idx in candidate_indices {
                if hits.len() >= limit {
                    break;
                }
                let Some(e) = loaded.entries.get(idx) else {
                    continue;
                };
                if !seen_calls.insert((e.session_id.as_str(), e.call_id.as_str())) {
                    continue;
                }
                if let Some(ref want_sess) = query.session_id {
                    if !want_sess.is_empty() && e.session_id != *want_sess {
                        continue;
                    }
                }
                if let Some(ref want_tool) = query.tool_name {
                    if !want_tool.is_empty() && e.tool_name != *want_tool {
                        continue;
                    }
                }
                if query.only_failed && e.ok {
                    continue;
                }
                if !terms.is_empty() {
                    let hay = e.searchable_lower();
                    if !terms.iter().all(|t| hay.contains(t.as_str())) {
                        continue;
                    }
                }
                hits.push(e.to_digest_row());
            }
        }

        Ok(SearchResult {
            ok: true,
            query: q_raw.to_string(),
            shards_scanned,
            hits,
            took_ms: t0.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn enforce_quota(&self, policy: &QuotaPolicy) -> Result<EvictReport, ToolStoreError> {
        let t0 = Instant::now();
        let now_ms = policy.now_epoch_ms.unwrap_or_else(current_epoch_ms);
        let now_iso = format_iso_utc(now_ms);
        let retention_ms = u64::from(policy.max_retention_days).saturating_mul(86_400_000);
        let mode = if policy.evict_mode.eq_ignore_ascii_case("archive") {
            "archive"
        } else {
            "prune"
        };

        let mut st = self.inner.lock();
        let active_id = st.manifest.active_shard_id.clone();

        let mut total_bytes: u64 = st
            .manifest
            .shards
            .iter()
            .map(|s| s.pack_bytes.saturating_add(s.idx_bytes))
            .sum();

        let mut evicted_shards = Vec::new();
        let mut freed_bytes = 0u64;
        let mut keep_shards = Vec::with_capacity(st.manifest.shards.len());

        // Shards are ordered oldest -> newest in manifest. Never touch the active shard.
        let existing_shards = std::mem::take(&mut st.manifest.shards);
        for sm in existing_shards {
            let is_active = active_id.as_deref() == Some(sm.shard_id.as_str()) || !sm.sealed;
            let shard_bytes = sm.pack_bytes.saturating_add(sm.idx_bytes);
            let ref_ms = sm.sealed_epoch_ms.unwrap_or(sm.created_epoch_ms);
            let expired = retention_ms > 0 && now_ms.saturating_sub(ref_ms) > retention_ms;
            let over_bytes = policy.max_total_bytes > 0 && total_bytes > policy.max_total_bytes;

            if !is_active && (expired || over_bytes) {
                let pack_src = self.root_dir.join(&sm.pack_file);
                let idx_src = self.root_dir.join(&sm.idx_file);
                let reason = if expired {
                    "retention-expired"
                } else {
                    "quota-bytes"
                };

                if mode == "archive" {
                    let arch_dir = policy
                        .archive_dir
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(PathBuf::from)
                        .unwrap_or_else(|| self.root_dir.join("archived"));
                    fs::create_dir_all(&arch_dir).map_err(|e| {
                        ToolStoreError::Io(format!("create archive dir failed: {}", e))
                    })?;
                    let pack_dst = arch_dir.join(&sm.pack_file);
                    let idx_dst = arch_dir.join(&sm.idx_file);
                    move_file_safe(&pack_src, &pack_dst)?;
                    if idx_src.exists() {
                        move_file_safe(&idx_src, &idx_dst)?;
                    }
                    st.manifest.archived_shards.insert(
                        sm.shard_id.clone(),
                        EvictedShardInfo {
                            shard_id: sm.shard_id.clone(),
                            evicted_at: now_iso.clone(),
                            archive_path: Some(pack_dst.to_string_lossy().to_string()),
                            reason: reason.to_string(),
                        },
                    );
                } else {
                    if pack_src.exists() {
                        let _ = fs::remove_file(&pack_src);
                    }
                    if idx_src.exists() {
                        let _ = fs::remove_file(&idx_src);
                    }
                    st.manifest.pruned_shards.insert(
                        sm.shard_id.clone(),
                        EvictedShardInfo {
                            shard_id: sm.shard_id.clone(),
                            evicted_at: now_iso.clone(),
                            archive_path: None,
                            reason: reason.to_string(),
                        },
                    );
                }

                st.shard_cache.remove(&sm.shard_id);
                total_bytes = total_bytes.saturating_sub(shard_bytes);
                freed_bytes = freed_bytes.saturating_add(shard_bytes);
                evicted_shards.push(sm.shard_id);
            } else {
                keep_shards.push(sm);
            }
        }

        st.manifest.shards = keep_shards;
        if !evicted_shards.is_empty() {
            self.save_manifest(&st.manifest)?;
        }

        Ok(EvictReport {
            ok: true,
            mode: mode.to_string(),
            evicted_shards,
            freed_bytes,
            remaining_total_bytes: total_bytes,
            remaining_shards: st.manifest.shards.len(),
            took_ms: t0.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn stats(&self) -> Result<ToolStoreStats, ToolStoreError> {
        let st = self.inner.lock();
        let total_records = st
            .manifest
            .shards
            .iter()
            .fold(0u64, |a, s| a.saturating_add(s.record_count));
        let total_bytes = st.manifest.shards.iter().fold(0u64, |a, s| {
            a.saturating_add(s.pack_bytes).saturating_add(s.idx_bytes)
        });
        let sealed_shards = st.manifest.shards.iter().filter(|s| s.sealed).count();
        let shards = st
            .manifest
            .shards
            .iter()
            .map(|s| ShardSummary {
                shard_id: s.shard_id.clone(),
                sealed: s.sealed,
                pack_bytes: s.pack_bytes,
                idx_bytes: s.idx_bytes,
                record_count: s.record_count,
                created_at: s.created_at.clone(),
                sealed_at: s.sealed_at.clone(),
                sha256: s.sha256.clone(),
            })
            .collect();

        Ok(ToolStoreStats {
            ok: true,
            backend: "pure-rust-rolling-pack".to_string(),
            root_dir: self.root_dir.to_string_lossy().to_string(),
            active_shard_id: st.manifest.active_shard_id.clone(),
            total_shards: st.manifest.shards.len(),
            sealed_shards,
            total_records,
            total_bytes,
            max_shard_bytes: self.max_shard_bytes,
            pruned_shards_count: st.manifest.pruned_shards.len(),
            archived_shards_count: st.manifest.archived_shards.len(),
            shards,
        })
    }
}

fn map_decode_error(e: DecodeError) -> ToolStoreError {
    match e {
        DecodeError::LimitExceeded { limit } => ToolStoreError::DecompressLimitExceeded { limit },
        DecodeError::Corrupt(m) => ToolStoreError::CorruptFrame(m),
    }
}

fn move_file_safe(src: &Path, dst: &Path) -> Result<(), ToolStoreError> {
    if !src.exists() {
        return Ok(());
    }
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    fs::copy(src, dst)
        .map_err(|e| ToolStoreError::Io(format!("copy during archive failed: {}", e)))?;
    let _ = fs::remove_file(src);
    Ok(())
}

fn extract_arg_field_text(raw_args_json: &str, arg_key: &str) -> String {
    if let Ok(serde_json::Value::Object(map)) =
        serde_json::from_str::<serde_json::Value>(raw_args_json)
    {
        if let Some(val) = map.get(arg_key) {
            return match val {
                serde_json::Value::String(s) => s.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
            };
        }
    }
    raw_args_json.to_string()
}

/// Tokenizes lowercase text into unique CJK 2-grams and ASCII/alphanumeric 2-grams/tokens.
fn tokenize_2grams(lower: &str) -> Vec<String> {
    let mut set: HashSet<String> = HashSet::new();
    let chars: Vec<char> = lower.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_alphanumeric() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '_' || chars[i] == '-')
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            if word.len() >= 2 {
                set.insert(word.clone());
                let wbytes = word.as_bytes();
                for win in wbytes.windows(2) {
                    if let Ok(g) = std::str::from_utf8(win) {
                        set.insert(g.to_string());
                    }
                }
            }
        } else if !c.is_whitespace() && !c.is_ascii_punctuation() {
            let start = i;
            while i < chars.len()
                && !chars[i].is_ascii_alphanumeric()
                && !chars[i].is_whitespace()
                && !chars[i].is_ascii_punctuation()
            {
                i += 1;
            }
            let run = &chars[start..i];
            if run.len() == 1 {
                set.insert(run[0].to_string());
            } else {
                for win in run.windows(2) {
                    let mut g = String::with_capacity(6);
                    g.push(win[0]);
                    g.push(win[1]);
                    set.insert(g);
                }
            }
        } else {
            i += 1;
        }
    }
    set.into_iter().collect()
}

fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Zero-dependency UTC civil date from Unix days (Howard Hinnant's algorithm).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

fn format_iso_utc(epoch_ms: u64) -> String {
    let secs = epoch_ms / 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, hh, mm, ss)
}

fn year_month_utc(epoch_ms: u64) -> String {
    let days = ((epoch_ms / 1000) / 86_400) as i64;
    let (y, m, _) = civil_from_days(days);
    format!("{:04}{:02}", y, m)
}

fn extract_year_month(iso: &str) -> Option<String> {
    let b = iso.as_bytes();
    if b.len() >= 7
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b'-'
        && b[5..7].iter().all(|c| c.is_ascii_digit())
    {
        return Some(format!("{}{}", &iso[0..4], &iso[5..7]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "as-tool-store-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ))
    }

    fn sample_rec(session: &str, call: &str, tool: &str, out: &str) -> ToolRecordInput {
        ToolRecordInput {
            session_id: session.into(),
            turn_id: Some("turn-1".into()),
            call_id: call.into(),
            parent_call_id: None,
            child_seq: None,
            pin_shard_id: None,
            frame_seq: Some(10),
            tool_name: tool.into(),
            ok: true,
            status: "ok".into(),
            duration_ms: 12.5,
            created_at: Some("2026-12-08T10:00:00Z".into()),
            target_args: "path=/mock/ws/app.mjs".into(),
            digest_text: format!("读取 /mock/ws/app.mjs 成功，{}", tool),
            error_head: String::new(),
            raw_args_json: r#"{"path":"/mock/ws/app.mjs","content":"第一行\n第二行中文内容"}"#
                .into(),
            raw_output: out.into(),
        }
    }

    #[test]
    fn test_put_get_slice_grep_and_args_extract() {
        let dir = temp_store_dir("basic");
        let store = RollingPackToolStore::open(dir.clone()).expect("open");

        let big_out = (1..=300)
            .map(|i| {
                if i == 142 {
                    "Line 142: ERROR 关键中文报错信息 thoughtSignature mismatch".to_string()
                } else {
                    format!("Line {}: normal log payload segment {}", i, i * 7)
                }
            })
            .collect::<Vec<_>>()
            .join("\n");

        let receipt = store
            .put(sample_rec("s_alpha", "call_1", "run_shell", &big_out))
            .expect("put");
        assert!(receipt.ok);
        assert_eq!(receipt.out_codec, "deflate");
        assert_eq!(receipt.raw_out_lines, 300);

        let ptr = ToolPtr::parse(&receipt.ptr).expect("parse ptr");
        let fetched = store.get_by_ptr(&ptr).expect("get").expect("some");
        assert_eq!(fetched.raw_output, big_out);

        let by_sc = store
            .get_by_session_call("s_alpha", "call_1")
            .expect("get_by_sc")
            .expect("some");
        assert_eq!(by_sc.ptr, receipt.ptr);

        // Slice lines 140..144
        let sl = store.read_slice(&ptr, 140, 5, 16 * 1024).expect("slice");
        assert!(sl.ok);
        assert_eq!(sl.start_line, 140);
        assert_eq!(sl.end_line, 144);
        assert!(sl.text.contains("142: Line 142: ERROR"));

        // Slice specific arg field via `:args.content`
        let arg_ptr = ToolPtr::parse(&format!("{}:args.content", receipt.ptr)).expect("arg ptr");
        let arg_sl = store.read_slice(&arg_ptr, 1, 10, 4096).expect("arg slice");
        assert!(arg_sl.text.contains("第二行中文内容"));

        // Grep with context
        let gr = store
            .grep_record(&ptr, "thoughtSignature", 1, 10)
            .expect("grep");
        assert_eq!(gr.total_hits, 1);
        assert_eq!(gr.hits[0].line, 142);
        assert_eq!(gr.hits[0].before.len(), 1);
        assert_eq!(gr.hits[0].after.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_rolling_shards_ptc_colocation_and_quota_eviction() {
        let dir = temp_store_dir("rolling");
        // Small shard cap (2 KiB) to force multiple shards quickly
        let store = RollingPackToolStore::open_with_config(dir.clone(), 2048, 2).expect("open");

        let filler = "a".repeat(2500);
        let r1 = store
            .put(sample_rec("s_roll", "call_parent", "ptc_run", &filler))
            .expect("put parent");
        assert_eq!(r1.shard_id, "202612p1");

        // Child must co-locate in parent's shard 202612p1 even though parent exceeded 2 KiB
        let mut child_fail = sample_rec("s_roll", "call_c1", "read_file", "boom error");
        child_fail.parent_call_id = Some("call_parent".into());
        child_fail.child_seq = Some(0);
        child_fail.ok = false;
        child_fail.error_head = "ENOENT mock file".into();
        let rc1 = store.put(child_fail).expect("put child");
        assert_eq!(rc1.shard_id, "202612p1");

        // Next unrelated call rolls to 202612p2 and seals 202612p1
        let r2 = store
            .put(sample_rec("s_roll", "call_2", "grep_files", &filler))
            .expect("put r2");
        assert_eq!(r2.shard_id, "202612p2");
        assert!(r2.rolled_new_shard);

        // Next call rolls to 202612p3
        let r3 = store
            .put(sample_rec("s_roll", "call_3", "read_file", "short"))
            .expect("put r3");
        assert_eq!(r3.shard_id, "202612p3");

        // Verify PTC child query (only_failed = true)
        let parent_ptr = ToolPtr::parse(&r1.ptr).expect("parent ptr");
        let failed_children = store
            .list_children(&parent_ptr, true)
            .expect("list children");
        assert_eq!(failed_children.len(), 1);
        assert_eq!(failed_children[0].call_id, "call_c1");

        // Verify 2-gram digest search across shards (newest first)
        let sr = store
            .search_digests(&SearchQuery {
                query: "ENOENT".into(),
                session_id: Some("s_roll".into()),
                tool_name: None,
                only_failed: true,
                limit: 10,
            })
            .expect("search");
        assert_eq!(sr.hits.len(), 1);
        assert_eq!(sr.hits[0].call_id, "call_c1");

        // Enforce tight byte quota -> prunes sealed shards (p1, p2) while keeping active p3
        let ev = store
            .enforce_quota(&QuotaPolicy {
                max_total_bytes: 1024,
                max_retention_days: 180,
                evict_mode: "prune".into(),
                archive_dir: None,
                now_epoch_ms: None,
            })
            .expect("quota");
        assert!(ev.evicted_shards.contains(&"202612p1".to_string()));
        assert!(!ev.evicted_shards.contains(&"202612p3".to_string()));

        // Reading pruned ptr returns structured TOOL_SHARD_PRUNED error
        let err = store.get_by_ptr(&parent_ptr).unwrap_err();
        assert_eq!(err.code(), "TOOL_SHARD_PRUNED");

        // Active shard p3 remains intact
        let p3_ptr = ToolPtr::parse(&r3.ptr).expect("p3 ptr");
        assert!(store.get_by_ptr(&p3_ptr).expect("p3 ok").is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_archive_mode_and_idx_rebuild_recovery() {
        let dir = temp_store_dir("recover");
        let archive_dir = dir.join("cold-archive");
        let store = RollingPackToolStore::open_with_config(dir.clone(), 1500, 4).expect("open");

        let r1 = store
            .put(sample_rec("s_rec", "c1", "read_file", &"x".repeat(2000)))
            .expect("put 1");
        let r2 = store
            .put(sample_rec("s_rec", "c2", "read_file", "active record"))
            .expect("put 2");
        assert_eq!(r1.shard_id, "202612p1");
        assert_eq!(r2.shard_id, "202612p2");

        // Delete .idx of p2 and re-open store -> must transparently rebuild from .pack
        drop(store);
        let idx_p2 = dir.join("tool-logs-202612-p2.idx");
        assert!(idx_p2.exists());
        fs::remove_file(&idx_p2).expect("rm idx");

        let reopened =
            RollingPackToolStore::open_with_config(dir.clone(), 1500, 4).expect("reopen");
        let p2_ptr = ToolPtr::parse(&r2.ptr).expect("ptr");
        let got = reopened.get_by_ptr(&p2_ptr).expect("get").expect("some");
        assert_eq!(got.raw_output, "active record");
        assert!(idx_p2.exists());

        // Archive p1 and check TOOL_SHARD_ARCHIVED
        let ev = reopened
            .enforce_quota(&QuotaPolicy {
                max_total_bytes: 100,
                max_retention_days: 180,
                evict_mode: "archive".into(),
                archive_dir: Some(archive_dir.to_string_lossy().to_string()),
                now_epoch_ms: None,
            })
            .expect("archive");
        assert_eq!(ev.evicted_shards, vec!["202612p1".to_string()]);
        let p1_ptr = ToolPtr::parse(&r1.ptr).expect("p1");
        let err = reopened.get_by_ptr(&p1_ptr).unwrap_err();
        assert_eq!(err.code(), "TOOL_SHARD_ARCHIVED");
        assert!(archive_dir.join("tool-logs-202612-p1.pack").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
