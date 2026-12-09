//! Fail-closed atomic JSON persistence with SHA-256 envelope verification,
//! pre-validated `.bak` preservation, Windows EPERM/EBUSY exponential backoff,
//! safe numeric clamping (panic="abort" safe), and append-only rotating JSONL log.

use crate::sha256::sha256_hex;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Safe f64 clamp that never panics on NaN or inverted bounds (`panic="abort"` discipline).
pub fn safe_clamp_f64(val: f64, lo: f64, hi: f64, fallback: f64) -> f64 {
    if !val.is_finite() {
        return fallback;
    }
    let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    if val < min_v {
        min_v
    } else if val > max_v {
        max_v
    } else {
        val
    }
}

/// Safe i64 clamp that never panics on inverted bounds.
pub fn safe_clamp_i64(val: i64, lo: i64, hi: i64) -> i64 {
    let (min_v, max_v) = if lo <= hi { (lo, hi) } else { (hi, lo) };
    if val < min_v {
        min_v
    } else if val > max_v {
        max_v
    } else {
        val
    }
}

/// Safe UTF-8 character-boundary string truncation (never slices mid-codepoint).
pub fn safe_truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    s.chars().take(max_chars).collect()
}

pub fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChecksumEnvelope {
    envelope: String,
    sha256: String,
    payload: String,
}

#[derive(Debug)]
pub enum StorageError {
    Io(String),
    CorruptedBoth(String),
    Serialize(String),
    LockBusy(String),
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StorageError::Io(m) => write!(f, "IO_ERROR: {m}"),
            StorageError::CorruptedBoth(m) => write!(f, "CORRUPTED_FAIL_CLOSED: {m}"),
            StorageError::Serialize(m) => write!(f, "SERIALIZE_ERROR: {m}"),
            StorageError::LockBusy(m) => write!(f, "LOCK_BUSY: {m}"),
        }
    }
}

impl std::error::Error for StorageError {}

/// OS-level exclusive single-writer file lock (mirroring `soul-core::fsx::SingleWriterLock`).
pub struct SingleWriterLock {
    _file: File,
    path: PathBuf,
}

impl SingleWriterLock {
    pub fn acquire(lock_path: &Path) -> Result<Self, StorageError> {
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent).map_err(|e| StorageError::Io(e.to_string()))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|e| StorageError::Io(e.to_string()))?;

        // Rust 1.89+ standard File::try_lock provides OS-level advisory/mandatory exclusive lock
        // automatically released by the OS kernel upon process exit or crash.
        file.try_lock().map_err(|e| {
            StorageError::LockBusy(format!(
                "single-writer lock held on {}: {e}",
                lock_path.display()
            ))
        })?;
        let _ = file.set_len(0);
        let _ = writeln!(file, "pid={} at_ms={}", std::process::id(), now_epoch_ms());
        let _ = file.sync_all();
        Ok(Self {
            _file: file,
            path: lock_path.to_path_buf(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn bak_path_of(path: &Path) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(".bak");
    PathBuf::from(os)
}

fn tmp_path_of(path: &Path, tag: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(format!(".tmp.{}.{tag}", std::process::id()));
    PathBuf::from(os)
}

/// Rename with Windows EPERM/EBUSY exponential backoff (5 retries). Never falls back to raw writeFileSync.
pub fn rename_with_backoff(src: &Path, dst: &Path) -> io::Result<()> {
    let delays_ms = [15u64, 40, 100, 220, 450];
    for (idx, delay) in delays_ms.iter().enumerate() {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let kind = e.kind();
                let retryable = kind == io::ErrorKind::PermissionDenied
                    || kind == io::ErrorKind::WouldBlock
                    || e.raw_os_error() == Some(5)
                    || e.raw_os_error() == Some(32);
                if !retryable || idx + 1 == delays_ms.len() {
                    return Err(e);
                }
                thread::sleep(Duration::from_millis(*delay));
            }
        }
    }
    Err(io::Error::other("rename backoff exhausted"))
}

fn verify_envelope_file(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let env: ChecksumEnvelope = serde_json::from_str(&raw).ok()?;
    if env.envelope != "always-on/sha256/v1" {
        return None;
    }
    let actual = sha256_hex(env.payload.as_bytes());
    if actual != env.sha256 {
        return None;
    }
    Some(env.payload)
}

/// Write JSON atomically with SHA-256 checksum envelope.
/// Critical v2.1 invariant: ONLY updates `.bak` if the existing primary file passes SHA-256 verification,
/// preventing a silently corrupted primary from overwriting the last known-good `.bak`.
pub fn write_verified_json<T: Serialize>(path: &Path, value: &T) -> Result<String, StorageError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| StorageError::Io(e.to_string()))?;
    }

    let payload =
        serde_json::to_string_pretty(value).map_err(|e| StorageError::Serialize(e.to_string()))?;
    let digest = sha256_hex(payload.as_bytes());
    let env = ChecksumEnvelope {
        envelope: "always-on/sha256/v1".to_string(),
        sha256: digest.clone(),
        payload,
    };
    let encoded =
        serde_json::to_string(&env).map_err(|e| StorageError::Serialize(e.to_string()))?;

    // Step 1: If primary exists and verifies clean, atomically promote it to `.bak` before replacing.
    if path.exists() && verify_envelope_file(path).is_some() {
        let bak = bak_path_of(path);
        let bak_tmp = tmp_path_of(path, "bak");
        if let Ok(primary_bytes) = fs::read(path) {
            if let Ok(mut bf) = File::create(&bak_tmp) {
                if bf.write_all(&primary_bytes).is_ok() && bf.sync_all().is_ok() {
                    drop(bf);
                    let _ = rename_with_backoff(&bak_tmp, &bak);
                }
            }
            let _ = fs::remove_file(&bak_tmp);
        }
    }

    // Step 2: Write new primary to tmp, fsync, then rename with backoff. Never raw-overwrite primary.
    let tmp = tmp_path_of(path, "main");
    let mut f = File::create(&tmp).map_err(|e| StorageError::Io(e.to_string()))?;
    f.write_all(encoded.as_bytes())
        .map_err(|e| StorageError::Io(e.to_string()))?;
    f.sync_all().map_err(|e| StorageError::Io(e.to_string()))?;
    drop(f);

    if let Err(e) = rename_with_backoff(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(StorageError::Io(format!(
            "atomic rename failed for {}: {e}",
            path.display()
        )));
    }

    Ok(digest)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadOutcome<T> {
    Missing,
    Loaded(T),
    RecoveredFromBak(T),
}

/// Read verified JSON. Falls back to verified `.bak` if primary is missing/corrupt;
/// returns `Err(StorageError::CorruptedBoth)` (fail-closed!) if both are corrupt.
pub fn read_verified_json<T: DeserializeOwned>(path: &Path) -> Result<LoadOutcome<T>, StorageError> {
    let bak = bak_path_of(path);
    let primary_exists = path.exists();
    let bak_exists = bak.exists();
    if !primary_exists && !bak_exists {
        return Ok(LoadOutcome::Missing);
    }

    if primary_exists {
        if let Some(payload) = verify_envelope_file(path) {
            if let Ok(parsed) = serde_json::from_str::<T>(&payload) {
                return Ok(LoadOutcome::Loaded(parsed));
            }
        }
    }

    if bak_exists {
        if let Some(payload) = verify_envelope_file(&bak) {
            if let Ok(parsed) = serde_json::from_str::<T>(&payload) {
                return Ok(LoadOutcome::RecoveredFromBak(parsed));
            }
        }
    }

    Err(StorageError::CorruptedBoth(format!(
        "both primary and .bak failed SHA-256 verification for {}",
        path.display()
    )))
}

/// Strict append-only JSONL log with torn-tail repair and size-based rotation.
pub struct AppendLog {
    path: PathBuf,
    max_bytes: u64,
}

impl AppendLog {
    pub fn new(path: PathBuf, max_bytes: u64) -> Self {
        Self {
            path,
            max_bytes: max_bytes.max(4096),
        }
    }

    /// Truncate an incomplete torn tail line (e.g. from power loss mid-append) before appending.
    pub fn repair_torn_tail(&self) -> Result<bool, StorageError> {
        if !self.path.exists() {
            return Ok(false);
        }
        let mut buf = Vec::new();
        File::open(&self.path)
            .map_err(|e| StorageError::Io(e.to_string()))?
            .read_to_end(&mut buf)
            .map_err(|e| StorageError::Io(e.to_string()))?;
        if buf.is_empty() || buf.last() == Some(&b'\n') {
            return Ok(false);
        }
        let cut = buf
            .iter()
            .rposition(|&b| b == b'\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let f = OpenOptions::new()
            .write(true)
            .open(&self.path)
            .map_err(|e| StorageError::Io(e.to_string()))?;
        f.set_len(cut as u64)
            .map_err(|e| StorageError::Io(e.to_string()))?;
        f.sync_all().map_err(|e| StorageError::Io(e.to_string()))?;
        Ok(true)
    }

    pub fn append_json_line<T: Serialize>(&self, record: &T) -> Result<(), StorageError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| StorageError::Io(e.to_string()))?;
        }
        self.repair_torn_tail()?;

        if let Ok(meta) = fs::metadata(&self.path) {
            if meta.len() >= self.max_bytes {
                let rotated = self.rotated_path(now_epoch_ms());
                let _ = rename_with_backoff(&self.path, &rotated);
            }
        }

        let line =
            serde_json::to_string(record).map_err(|e| StorageError::Serialize(e.to_string()))?;
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| StorageError::Io(e.to_string()))?;
        f.write_all(line.as_bytes())
            .and_then(|_| f.write_all(b"\n"))
            .and_then(|_| f.sync_all())
            .map_err(|e| StorageError::Io(e.to_string()))?;
        Ok(())
    }

    fn rotated_path(&self, ts_ms: i64) -> PathBuf {
        let stem = self
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("audit-log");
        let ext = self
            .path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("jsonl");
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        dir.join(format!("{stem}.{ts_ms}.{ext}"))
    }

    /// Stream-read all valid JSONL lines across rotated archives (oldest -> newest) plus active file.
    pub fn read_all_lines<T: DeserializeOwned>(&self) -> Result<Vec<T>, StorageError> {
        let dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let stem = self
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("audit-log");
        let ext = self
            .path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("jsonl");

        let mut files: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(dir) {
            let prefix = format!("{stem}.");
            let suffix = format!(".{ext}");
            for ent in entries.flatten() {
                let p = ent.path();
                if p == self.path {
                    continue;
                }
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with(&prefix) && name.ends_with(&suffix) {
                        files.push(p);
                    }
                }
            }
        }
        files.sort();
        if self.path.exists() {
            files.push(self.path.clone());
        }

        let mut out = Vec::new();
        for fpath in files {
            let content = match fs::read_to_string(&fpath) {
                Ok(c) => c,
                Err(_) => continue,
            };
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(item) = serde_json::from_str::<T>(trimmed) {
                    out.push(item);
                }
            }
        }
        Ok(out)
    }
}
