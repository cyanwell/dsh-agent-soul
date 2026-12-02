use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};
use tokio::task::JoinSet;

pub const MAX_SWEEP_DIRS: usize = 32;
pub const DEFAULT_MAX_FILES: usize = 50_000;
pub const HARD_MAX_FILES: usize = 200_000;
pub const DEFAULT_TOP_RECENT: usize = 64;
pub const HARD_MAX_TOP_RECENT: usize = 512;
const DEFAULT_MAX_DEPTH: usize = 4;
const HARD_MAX_DEPTH: usize = 12;

#[derive(Deserialize)]
pub struct FsSweepRequest {
    pub dirs: Vec<String>,
    #[serde(rename = "maxFiles")]
    pub max_files: Option<usize>,
    pub extensions: Option<Vec<String>>,
    #[serde(rename = "maxTopRecent")]
    pub max_top_recent: Option<usize>,
    pub recursive: Option<bool>,
    #[serde(rename = "maxDepth")]
    pub max_depth: Option<usize>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RecentFileStat {
    pub name: String,
    #[serde(rename = "relPath", skip_serializing_if = "Option::is_none")]
    pub rel_path: Option<String>,
    #[serde(rename = "dirIndex")]
    pub dir_index: usize,
    pub size: u64,
    #[serde(rename = "mtimeMs")]
    pub mtime_ms: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct DirSweepSummary {
    #[serde(rename = "dirIndex")]
    pub dir_index: usize,
    pub exists: bool,
    pub count: usize,
    #[serde(rename = "totalBytes")]
    pub total_bytes: u64,
    #[serde(rename = "newestMtimeMs")]
    pub newest_mtime_ms: Option<f64>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct FsSweepResponse {
    pub ok: bool,
    pub engine: &'static str,
    pub count: usize,
    #[serde(rename = "totalBytes")]
    pub total_bytes: u64,
    #[serde(rename = "newestMtimeMs")]
    pub newest_mtime_ms: Option<f64>,
    #[serde(rename = "topRecent")]
    pub top_recent: Vec<RecentFileStat>,
    pub dirs: Vec<DirSweepSummary>,
    #[serde(rename = "tookMs")]
    pub took_ms: u64,
}

#[derive(Clone, Debug)]
struct SingleDirSweep {
    summary: DirSweepSummary,
    recent: Vec<RecentFileStat>,
}

fn meta_mtime_ms(m: &fs::Metadata) -> f64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0)
}

/// Validates and normalizes a requested directory path to prevent traversal, UNC network hangs,
/// NUL injection, and malformed relative paths.
pub fn validate_dir_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("invalid dir path: empty".to_string());
    }
    if trimmed.len() > 1024 {
        return Err("invalid dir path: exceeds 1024 chars".to_string());
    }
    if trimmed.bytes().any(|b| b == 0 || b < 0x20) {
        return Err("invalid dir path: control or NUL byte forbidden".to_string());
    }
    // Block UNC shares (`\\server\share` / `//server/share`) and Win32 device namespaces (`\\.\`, `\\?\`).
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        return Err("invalid dir path: UNC and device paths are not allowed".to_string());
    }

    let p = Path::new(trimmed);
    if !p.is_absolute() {
        return Err("invalid dir path: absolute path required".to_string());
    }

    for comp in p.components() {
        if matches!(comp, Component::ParentDir) {
            return Err("invalid dir path: parent traversal '..' is forbidden".to_string());
        }
    }

    match fs::canonicalize(p) {
        Ok(canon) => Ok(canon),
        Err(_) => Ok(p.to_path_buf()),
    }
}

fn normalize_extensions(exts: Option<&[String]>) -> Option<HashSet<String>> {
    let list = exts?;
    let mut set = HashSet::new();
    for raw in list {
        let cleaned = raw.trim().trim_start_matches('.').to_ascii_lowercase();
        if !cleaned.is_empty() && cleaned.len() <= 32 {
            set.insert(cleaned);
        }
    }
    if set.is_empty() {
        None
    } else {
        Some(set)
    }
}

fn matches_extension(path: &Path, filter: Option<&HashSet<String>>) -> bool {
    let Some(allowed) = filter else {
        return true;
    };
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    allowed.contains(&ext.to_ascii_lowercase())
}

fn push_top_recent(top: &mut Vec<RecentFileStat>, item: RecentFileStat, limit: usize) {
    if limit == 0 {
        return;
    }
    if top.len() < limit {
        top.push(item);
        return;
    }
    // Find current oldest entry in top; replace only if new item is strictly newer.
    if let Some((min_idx, min_mtime)) = top
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.mtime_ms.total_cmp(&b.mtime_ms))
        .map(|(i, v)| (i, v.mtime_ms))
    {
        if item.mtime_ms > min_mtime {
            top[min_idx] = item;
        }
    }
}

fn sweep_single_dir(
    dir_index: usize,
    dir: &Path,
    max_files: usize,
    ext_filter: Option<&HashSet<String>>,
    top_limit: usize,
    recursive: bool,
    max_depth: usize,
) -> SingleDirSweep {
    let Ok(meta) = fs::metadata(dir) else {
        return SingleDirSweep {
            summary: DirSweepSummary {
                dir_index,
                exists: false,
                count: 0,
                total_bytes: 0,
                newest_mtime_ms: None,
                truncated: false,
            },
            recent: Vec::new(),
        };
    };
    if !meta.is_dir() {
        return SingleDirSweep {
            summary: DirSweepSummary {
                dir_index,
                exists: false,
                count: 0,
                total_bytes: 0,
                newest_mtime_ms: None,
                truncated: false,
            },
            recent: Vec::new(),
        };
    }

    let mut count = 0usize;
    let mut total_bytes = 0u64;
    let mut newest: Option<f64> = None;
    let mut truncated = false;
    let mut top = Vec::with_capacity(top_limit.min(128));
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(dir.to_path_buf(), String::new(), 0)];

    while let Some((cur_dir, rel_prefix, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&cur_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if count >= max_files {
                truncated = true;
                break;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                if recursive && depth < max_depth && name != "node_modules" && name != ".git" {
                    let next_rel = if rel_prefix.is_empty() {
                        name
                    } else {
                        format!("{}/{}", rel_prefix, name)
                    };
                    stack.push((entry.path(), next_rel, depth + 1));
                }
                continue;
            }
            if !ft.is_file() {
                continue;
            }
            let path = entry.path();
            if !matches_extension(&path, ext_filter) {
                continue;
            }
            let Ok(m) = entry.metadata() else {
                continue;
            };
            let size = m.len();
            let mt = meta_mtime_ms(&m);
            count += 1;
            total_bytes = total_bytes.saturating_add(size);
            newest = Some(match newest {
                Some(prev) if prev >= mt => prev,
                _ => mt,
            });
            let rel_path = if recursive && !rel_prefix.is_empty() {
                Some(format!("{}/{}", rel_prefix, name))
            } else {
                None
            };
            push_top_recent(
                &mut top,
                RecentFileStat {
                    name,
                    rel_path,
                    dir_index,
                    size,
                    mtime_ms: mt,
                },
                top_limit,
            );
        }
        if truncated {
            break;
        }
    }

    top.sort_by(|a, b| {
        b.mtime_ms
            .total_cmp(&a.mtime_ms)
            .then_with(|| a.name.cmp(&b.name))
    });

    SingleDirSweep {
        summary: DirSweepSummary {
            dir_index,
            exists: true,
            count,
            total_bytes,
            newest_mtime_ms: newest,
            truncated,
        },
        recent: top,
    }
}

/// Validates request parameters and sweeps all requested directories concurrently via Tokio
/// `spawn_blocking` worker threads without blocking the async runtime or Node event loop.
pub async fn sweep_directories(req: FsSweepRequest) -> Result<FsSweepResponse, String> {
    let t0 = Instant::now();
    if req.dirs.is_empty() {
        return Err("invalid request: dirs must be a non-empty array".to_string());
    }
    if req.dirs.len() > MAX_SWEEP_DIRS {
        return Err(format!(
            "invalid request: too many dirs (max {})",
            MAX_SWEEP_DIRS
        ));
    }

    let mut validated_dirs = Vec::with_capacity(req.dirs.len());
    for raw in &req.dirs {
        validated_dirs.push(validate_dir_path(raw)?);
    }

    let max_files = req
        .max_files
        .unwrap_or(DEFAULT_MAX_FILES)
        .clamp(1, HARD_MAX_FILES);
    let top_limit = req
        .max_top_recent
        .unwrap_or(DEFAULT_TOP_RECENT)
        .clamp(1, HARD_MAX_TOP_RECENT);
    let recursive = req.recursive.unwrap_or(false);
    let max_depth = req
        .max_depth
        .unwrap_or(DEFAULT_MAX_DEPTH)
        .clamp(0, HARD_MAX_DEPTH);
    let ext_filter = normalize_extensions(req.extensions.as_deref());

    let mut join_set = JoinSet::new();
    for (idx, dir_path) in validated_dirs.into_iter().enumerate() {
        let ext_clone = ext_filter.clone();
        join_set.spawn_blocking(move || {
            sweep_single_dir(
                idx,
                &dir_path,
                max_files,
                ext_clone.as_ref(),
                top_limit,
                recursive,
                max_depth,
            )
        });
    }

    let mut per_dir_results: Vec<SingleDirSweep> = Vec::with_capacity(req.dirs.len());
    while let Some(joined) = join_set.join_next().await {
        if let Ok(res) = joined {
            per_dir_results.push(res);
        }
    }
    per_dir_results.sort_by_key(|r| r.summary.dir_index);

    let mut total_count = 0usize;
    let mut total_bytes = 0u64;
    let mut newest_mtime_ms: Option<f64> = None;
    let mut merged_recent: Vec<RecentFileStat> = Vec::new();
    let mut dir_summaries = Vec::with_capacity(per_dir_results.len());

    for r in per_dir_results {
        total_count = total_count.saturating_add(r.summary.count);
        total_bytes = total_bytes.saturating_add(r.summary.total_bytes);
        if let Some(mt) = r.summary.newest_mtime_ms {
            newest_mtime_ms = Some(match newest_mtime_ms {
                Some(prev) if prev >= mt => prev,
                _ => mt,
            });
        }
        merged_recent.extend(r.recent);
        dir_summaries.push(r.summary);
    }

    merged_recent.sort_by(|a, b| {
        b.mtime_ms
            .total_cmp(&a.mtime_ms)
            .then_with(|| a.dir_index.cmp(&b.dir_index))
            .then_with(|| a.name.cmp(&b.name))
    });
    merged_recent.truncate(top_limit);

    Ok(FsSweepResponse {
        ok: true,
        engine: "rust",
        count: total_count,
        total_bytes,
        newest_mtime_ms,
        top_recent: merged_recent,
        dirs: dir_summaries,
        took_ms: t0.elapsed().as_millis() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "as-kernel-fs-sweep-test-{}-{}-{}",
            tag,
            std::process::id(),
            nanos
        ));
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn test_validate_dir_path_security_rejections() {
        assert!(validate_dir_path("").is_err());
        assert!(validate_dir_path("relative/path").is_err());
        assert!(validate_dir_path("./local").is_err());
        assert!(validate_dir_path("\\\\evil-server\\share").is_err());
        assert!(validate_dir_path("//evil-server/share").is_err());
        assert!(validate_dir_path("\\\\?\\C:\\Windows").is_err());
        assert!(validate_dir_path("C:\\a\\b\\..\\secret").is_err());
        assert!(validate_dir_path("/tmp/a/../etc").is_err());
        assert!(validate_dir_path("C:\\tmp\\bad\0dir").is_err());

        let tmp = make_temp_dir("valid");
        let ok = validate_dir_path(tmp.to_str().expect("utf8"));
        assert!(ok.is_ok());
        let _ = fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_sweep_directories_concurrent_extensions_and_limits() {
        let root = make_temp_dir("multi");
        let d1 = root.join("d1");
        let d2 = root.join("d2");
        let missing = root.join("does_not_exist");
        fs::create_dir_all(&d1).expect("d1");
        fs::create_dir_all(&d2).expect("d2");

        fs::write(d1.join("a.json"), r#"{"a":1}"#).expect("a");
        fs::write(d1.join("b.json"), r#"{"b":2222}"#).expect("b");
        fs::write(d1.join("skip.txt"), "ignored").expect("skip");
        fs::write(d2.join("c.json"), r#"{"c":333333}"#).expect("c");

        let resp = sweep_directories(FsSweepRequest {
            dirs: vec![
                d1.to_string_lossy().to_string(),
                d2.to_string_lossy().to_string(),
                missing.to_string_lossy().to_string(),
            ],
            max_files: Some(100),
            extensions: Some(vec![".json".to_string()]),
            max_top_recent: Some(2),
            recursive: Some(false),
            max_depth: None,
        })
        .await
        .expect("sweep ok");

        assert!(resp.ok);
        assert_eq!(resp.engine, "rust");
        assert_eq!(resp.count, 3);
        assert_eq!(
            resp.total_bytes,
            (r#"{"a":1}"#.len() + r#"{"b":2222}"#.len() + r#"{"c":333333}"#.len()) as u64
        );
        assert!(resp.newest_mtime_ms.is_some());
        assert_eq!(resp.top_recent.len(), 2);
        assert_eq!(resp.dirs.len(), 3);
        assert!(resp.dirs[0].exists);
        assert_eq!(resp.dirs[0].count, 2);
        assert!(resp.dirs[1].exists);
        assert_eq!(resp.dirs[1].count, 1);
        assert!(!resp.dirs[2].exists);
        assert_eq!(resp.dirs[2].count, 0);

        let _ = fs::remove_dir_all(&root);
    }
}
