//! Domain 5: Pure-Rust rolling-shard tool log store (`data/tool-logs/`).
//!
//! Zero C/C++ native dependencies. Exposes the backend-agnostic `ToolLogStore` trait
//! alongside its default pure-Rust `RollingPackToolStore` implementation and axum HTTP routes.

pub mod codec;
pub mod http;
pub mod rolling;

use serde::{Deserialize, Serialize};
use std::fmt;

pub const DEFAULT_MAX_SHARD_BYTES: u64 = 256 * 1024 * 1024; // 256 MiB
pub const DEFAULT_MAX_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB
pub const DEFAULT_MAX_RETENTION_DAYS: u32 = 180;
pub const DEFAULT_READ_LRU_SHARDS: usize = 8;

/// Parsed Domain 5 tool pointer: `tool:<shardId>:<sessionId>#call=<callId>[:args.<key>|#child=<n>]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolPtr {
    pub raw: String,
    pub base_ptr: String,
    pub shard_id: String,
    pub session_id: String,
    pub call_id: String,
    pub arg_key: Option<String>,
    pub child_seq: Option<u32>,
}

pub fn is_valid_shard_id(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 8 || bytes.len() > 24 {
        return false;
    }
    let (Some(ym), Some(sep), Some(part)) = (bytes.get(..6), bytes.get(6), bytes.get(7..)) else {
        return false;
    };
    if !ym.iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    if *sep != b'p' {
        return false;
    }
    if part.is_empty() || part.first() == Some(&b'0') {
        return false;
    }
    part.iter().all(|b| b.is_ascii_digit())
}

pub fn is_valid_token_segment(s: &str, allow_colon: bool) -> bool {
    if s.is_empty() || s.len() > 128 || s.contains("..") {
        return false;
    }
    s.bytes().all(|b| {
        b.is_ascii_alphanumeric()
            || matches!(b, b'.' | b'_' | b'~' | b'-')
            || (allow_colon && b == b':')
    })
}

impl ToolPtr {
    pub fn make(
        shard_id: &str,
        session_id: &str,
        call_id: &str,
        arg_key: Option<&str>,
        child_seq: Option<u32>,
    ) -> Result<Self, ToolStoreError> {
        if !is_valid_shard_id(shard_id) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "invalid shardId: {}",
                shard_id
            )));
        }
        if !is_valid_token_segment(session_id, false) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "invalid sessionId: {}",
                session_id
            )));
        }
        if !is_valid_token_segment(call_id, true) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "invalid callId: {}",
                call_id
            )));
        }
        if arg_key.is_some() && child_seq.is_some() {
            return Err(ToolStoreError::InvalidPtr(
                "tool ptr cannot have both argKey and childSeq".into(),
            ));
        }
        let base_ptr = format!("tool:{}:{}#call={}", shard_id, session_id, call_id);
        let raw = if let Some(k) = arg_key {
            if !is_valid_token_segment(k, false) {
                return Err(ToolStoreError::InvalidPtr(format!("invalid argKey: {}", k)));
            }
            format!("{}:args.{}", base_ptr, k)
        } else if let Some(n) = child_seq {
            format!("{}#child={}", base_ptr, n)
        } else {
            base_ptr.clone()
        };
        Ok(Self {
            raw,
            base_ptr,
            shard_id: shard_id.to_string(),
            session_id: session_id.to_string(),
            call_id: call_id.to_string(),
            arg_key: arg_key.map(ToString::to_string),
            child_seq,
        })
    }

    pub fn parse(raw: &str) -> Result<Self, ToolStoreError> {
        let rest = raw
            .strip_prefix("tool:")
            .ok_or_else(|| ToolStoreError::InvalidPtr(format!("missing tool: prefix: {}", raw)))?;
        let (shard_id, after_shard) = rest.split_once(':').ok_or_else(|| {
            ToolStoreError::InvalidPtr(format!("missing shard delimiter: {}", raw))
        })?;
        if !is_valid_shard_id(shard_id) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "malformed shardId in ptr: {}",
                raw
            )));
        }
        let (session_id, after_call) = after_shard.split_once("#call=").ok_or_else(|| {
            ToolStoreError::InvalidPtr(format!("missing #call= segment: {}", raw))
        })?;
        if !is_valid_token_segment(session_id, false) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "malformed sessionId in ptr: {}",
                raw
            )));
        }

        let (call_id, arg_key, child_seq) = if let Some((c, k)) = after_call.split_once(":args.") {
            if !is_valid_token_segment(k, false) {
                return Err(ToolStoreError::InvalidPtr(format!(
                    "malformed argKey in ptr: {}",
                    raw
                )));
            }
            (c, Some(k.to_string()), None)
        } else if let Some((c, n_str)) = after_call.split_once("#child=") {
            if n_str.is_empty() || (n_str.len() > 1 && n_str.starts_with('0')) {
                return Err(ToolStoreError::InvalidPtr(format!(
                    "malformed childSeq in ptr: {}",
                    raw
                )));
            }
            let n = n_str.parse::<u32>().map_err(|_| {
                ToolStoreError::InvalidPtr(format!("invalid childSeq integer in ptr: {}", raw))
            })?;
            (c, None, Some(n))
        } else {
            (after_call, None, None)
        };

        if !is_valid_token_segment(call_id, true) {
            return Err(ToolStoreError::InvalidPtr(format!(
                "malformed callId in ptr: {}",
                raw
            )));
        }

        let base_ptr = format!("tool:{}:{}#call={}", shard_id, session_id, call_id);
        Ok(Self {
            raw: raw.to_string(),
            base_ptr,
            shard_id: shard_id.to_string(),
            session_id: session_id.to_string(),
            call_id: call_id.to_string(),
            arg_key,
            child_seq,
        })
    }
}

#[derive(Debug, Clone)]
pub enum ToolStoreError {
    InvalidPtr(String),
    AmbiguousCallId {
        session_id: String,
        provider_call_id: String,
        candidates: Vec<String>,
    },
    ShardPruned {
        shard_id: String,
        note: String,
    },
    ShardArchived {
        shard_id: String,
        archive_path: Option<String>,
        note: String,
    },
    DecompressLimitExceeded {
        limit: usize,
    },
    CorruptFrame(String),
    Io(String),
}

impl ToolStoreError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidPtr(_) => "INVALID_TOOL_PTR",
            Self::AmbiguousCallId { .. } => "AMBIGUOUS_CALL_ID",
            Self::ShardPruned { .. } => "TOOL_SHARD_PRUNED",
            Self::ShardArchived { .. } => "TOOL_SHARD_ARCHIVED",
            Self::DecompressLimitExceeded { .. } => "DECOMPRESS_LIMIT_EXCEEDED",
            Self::CorruptFrame(_) => "TOOL_FRAME_CORRUPT",
            Self::Io(_) => "TOOL_STORE_IO_ERROR",
        }
    }
}

impl fmt::Display for ToolStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPtr(m) => write!(f, "invalid tool ptr: {}", m),
            Self::AmbiguousCallId {
                session_id,
                provider_call_id,
                candidates,
            } => write!(
                f,
                "ambiguous call_id '{}' in session '{}': {} candidates ({})",
                provider_call_id,
                session_id,
                candidates.len(),
                candidates.join(", ")
            ),
            Self::ShardPruned { shard_id, note } => {
                write!(f, "shard {} pruned: {}", shard_id, note)
            }
            Self::ShardArchived { shard_id, note, .. } => {
                write!(f, "shard {} archived: {}", shard_id, note)
            }
            Self::DecompressLimitExceeded { limit } => {
                write!(
                    f,
                    "decompressed payload exceeds safety limit ({} bytes)",
                    limit
                )
            }
            Self::CorruptFrame(m) => write!(f, "corrupt tool frame: {}", m),
            Self::Io(m) => write!(f, "tool store io error: {}", m),
        }
    }
}

impl std::error::Error for ToolStoreError {}

/// Derives canonical `provider_call_id`: prefers explicit non-empty value, otherwise falls back
/// to the non-empty prefix before the first `~` in `call_id` (e.g. `call_abc~hash` -> `call_abc`).
pub fn derive_provider_call_id(explicit: Option<&str>, call_id: &str) -> Option<String> {
    if let Some(raw) = explicit {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some((prefix, _)) = call_id.split_once('~') {
        let trimmed = prefix.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    None
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRecordInput {
    pub session_id: String,
    #[serde(default)]
    pub turn_id: Option<String>,
    pub call_id: String,
    #[serde(default, alias = "provider_call_id")]
    pub provider_call_id: Option<String>,
    #[serde(default)]
    pub parent_call_id: Option<String>,
    #[serde(default)]
    pub child_seq: Option<u32>,
    #[serde(default)]
    pub pin_shard_id: Option<String>,
    #[serde(default)]
    pub frame_seq: Option<u64>,
    pub tool_name: String,
    #[serde(default = "default_true")]
    pub ok: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub duration_ms: f64,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub target_args: String,
    #[serde(default)]
    pub digest_text: String,
    #[serde(default)]
    pub error_head: String,
    #[serde(default)]
    pub raw_args_json: String,
    #[serde(default)]
    pub raw_output: String,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PutReceipt {
    pub ok: bool,
    pub ptr: String,
    pub shard_id: String,
    pub session_id: String,
    pub call_id: String,
    pub raw_args_bytes: usize,
    pub raw_out_bytes: usize,
    pub raw_out_lines: u32,
    pub args_codec: String,
    pub out_codec: String,
    pub rolled_new_shard: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolRecord {
    pub ptr: String,
    pub shard_id: String,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_call_id: Option<String>,
    pub parent_call_id: Option<String>,
    pub child_seq: Option<u32>,
    pub frame_seq: Option<u64>,
    pub tool_name: String,
    pub ok: bool,
    pub status: String,
    pub duration_ms: f64,
    pub created_at: String,
    pub target_args: String,
    pub digest_text: String,
    pub error_head: String,
    pub raw_args_json: String,
    pub raw_args_bytes: usize,
    pub raw_output: String,
    pub raw_out_bytes: usize,
    pub raw_out_lines: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDigestRow {
    pub ptr: String,
    pub shard_id: String,
    pub session_id: String,
    pub turn_id: Option<String>,
    pub call_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_call_id: Option<String>,
    pub parent_call_id: Option<String>,
    pub child_seq: Option<u32>,
    pub frame_seq: Option<u64>,
    pub tool_name: String,
    pub ok: bool,
    pub status: String,
    pub duration_ms: f64,
    pub created_at: String,
    pub target_args: String,
    pub digest_text: String,
    pub error_head: String,
    pub raw_args_bytes: usize,
    pub raw_out_bytes: usize,
    pub raw_out_lines: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SliceResult {
    pub ok: bool,
    pub ptr: String,
    pub tool_name: String,
    pub start_line: usize,
    pub end_line: usize,
    pub total_lines: usize,
    pub total_bytes: usize,
    pub truncated: bool,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepHit {
    pub line: usize,
    pub text: String,
    pub before: Vec<String>,
    pub after: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrepResult {
    pub ok: bool,
    pub ptr: String,
    pub tool_name: String,
    pub pattern: String,
    pub total_lines: usize,
    pub total_hits: usize,
    pub truncated: bool,
    pub hits: Vec<GrepHit>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    pub query: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub only_failed: bool,
    #[serde(default = "default_search_limit")]
    pub limit: usize,
}

fn default_search_limit() -> usize {
    20
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub ok: bool,
    pub query: String,
    pub shards_scanned: usize,
    pub hits: Vec<ToolDigestRow>,
    pub took_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaPolicy {
    #[serde(default = "default_max_total_bytes")]
    pub max_total_bytes: u64,
    #[serde(default = "default_max_retention_days")]
    pub max_retention_days: u32,
    #[serde(default = "default_evict_mode")]
    pub evict_mode: String, // "prune" | "archive"
    #[serde(default)]
    pub archive_dir: Option<String>,
    #[serde(default)]
    pub now_epoch_ms: Option<u64>,
}

fn default_max_total_bytes() -> u64 {
    DEFAULT_MAX_TOTAL_BYTES
}
fn default_max_retention_days() -> u32 {
    DEFAULT_MAX_RETENTION_DAYS
}
fn default_evict_mode() -> String {
    "prune".to_string()
}

impl Default for QuotaPolicy {
    fn default() -> Self {
        Self {
            max_total_bytes: DEFAULT_MAX_TOTAL_BYTES,
            max_retention_days: DEFAULT_MAX_RETENTION_DAYS,
            evict_mode: "prune".to_string(),
            archive_dir: None,
            now_epoch_ms: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvictReport {
    pub ok: bool,
    pub mode: String,
    pub evicted_shards: Vec<String>,
    pub freed_bytes: u64,
    pub remaining_total_bytes: u64,
    pub remaining_shards: usize,
    pub took_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShardSummary {
    pub shard_id: String,
    pub sealed: bool,
    pub pack_bytes: u64,
    pub idx_bytes: u64,
    pub record_count: u64,
    pub created_at: String,
    pub sealed_at: Option<String>,
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStoreStats {
    pub ok: bool,
    pub backend: String,
    pub root_dir: String,
    pub active_shard_id: Option<String>,
    pub total_shards: usize,
    pub sealed_shards: usize,
    pub total_records: u64,
    pub total_bytes: u64,
    pub max_shard_bytes: u64,
    pub pruned_shards_count: usize,
    pub archived_shards_count: usize,
    pub shards: Vec<ShardSummary>,
}

/// Backend-agnostic Domain 5 storage abstraction (Design §7.1).
pub trait ToolLogStore: Send + Sync {
    fn put(&self, rec: ToolRecordInput) -> Result<PutReceipt, ToolStoreError>;
    fn get_by_ptr(&self, ptr: &ToolPtr) -> Result<Option<ToolRecord>, ToolStoreError>;
    fn get_by_session_call(
        &self,
        session_id: &str,
        call_id: &str,
    ) -> Result<Option<ToolRecord>, ToolStoreError>;
    fn read_slice(
        &self,
        ptr: &ToolPtr,
        start_line: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<SliceResult, ToolStoreError>;
    fn grep_record(
        &self,
        ptr: &ToolPtr,
        pattern: &str,
        ctx_lines: usize,
        max_hits: usize,
    ) -> Result<GrepResult, ToolStoreError>;
    fn list_children(
        &self,
        parent_ptr: &ToolPtr,
        only_failed: bool,
    ) -> Result<Vec<ToolDigestRow>, ToolStoreError>;
    fn search_digests(&self, query: &SearchQuery) -> Result<SearchResult, ToolStoreError>;
    fn enforce_quota(&self, policy: &QuotaPolicy) -> Result<EvictReport, ToolStoreError>;
    fn stats(&self) -> Result<ToolStoreStats, ToolStoreError>;
}
