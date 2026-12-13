//! AuraBot 结构化、持久化、严脱敏运行日志与错误溯源模块。
//!
//! 职责：
//! - 内存环形缓冲（默认 500 条）+ JSONL 持久化（`<aurabotDir>/logs/aurabot-runtime.jsonl`）；
//! - 单文件达到阈值（默认 2 MB）自动轮转（保留 `.1` `.2` `.3` 历史副本）；
//! - 重启时自动回读最近 200 条历史日志，报错可跨进程溯源；
//! - 写入前强制双层脱敏（配置已知凭据 + 通用 `sk-` / `Bearer` / `access_token=` / `cookie=` 扫描），
//!   严禁任何明文密钥、Token 或 Cookie 落盘或回显前端。

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::config::redact_secrets;
use crate::onebot::now_millis;

pub const DEFAULT_RING_CAPACITY: usize = 500;
pub const DEFAULT_RELOAD_TAIL: usize = 200;
pub const DEFAULT_ROTATE_BYTES: u64 = 2 * 1024 * 1024;
pub const DEFAULT_ROTATE_KEEP: usize = 3;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeLogEntry {
    pub id: u64,
    pub ts: String,
    pub ts_ms: u64,
    pub level: String,
    pub module: String,
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl RuntimeLogEntry {
    /// 格式化为兼容旧版纯文本日志视图的单行摘要。
    pub fn to_compact_line(&self) -> String {
        let lvl = self.level.to_ascii_uppercase();
        if self.code.is_empty() {
            format!("[{}] [{}] [{}] {}", self.ts, lvl, self.module, self.message)
        } else {
            format!(
                "[{}] [{}] [{}:{}] {}",
                self.ts, lvl, self.module, self.code, self.message
            )
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogLevelCounts {
    pub info: usize,
    pub warn: usize,
    pub error: usize,
    pub debug: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeLogQueryResult {
    pub log_file: Option<String>,
    pub total: usize,
    pub counts: LogLevelCounts,
    pub entries: Vec<RuntimeLogEntry>,
    /// 向后兼容纯文本数组（按旧序：旧 → 新）。
    pub lines: Vec<String>,
}

pub struct RuntimeLogStore {
    entries: Mutex<VecDeque<RuntimeLogEntry>>,
    capacity: usize,
    log_path: Option<PathBuf>,
    rotate_bytes: u64,
    rotate_keep: usize,
    next_id: AtomicU64,
}

impl RuntimeLogStore {
    /// 纯内存模式（用于无路径的单元测试）。
    pub fn in_memory() -> Self {
        Self {
            entries: Mutex::new(VecDeque::with_capacity(DEFAULT_RING_CAPACITY)),
            capacity: DEFAULT_RING_CAPACITY,
            log_path: None,
            rotate_bytes: DEFAULT_ROTATE_BYTES,
            rotate_keep: DEFAULT_ROTATE_KEEP,
            next_id: AtomicU64::new(1),
        }
    }

    /// 持久化模式：绑定 `<aurabotDir>/logs/aurabot-runtime.jsonl` 并回读末尾 200 条历史记录。
    pub fn with_log_file(log_path: PathBuf) -> Self {
        Self::with_options(
            Some(log_path),
            DEFAULT_RING_CAPACITY,
            DEFAULT_ROTATE_BYTES,
            DEFAULT_ROTATE_KEEP,
        )
    }

    pub fn with_options(
        log_path: Option<PathBuf>,
        capacity: usize,
        rotate_bytes: u64,
        rotate_keep: usize,
    ) -> Self {
        let cap = capacity.max(16);
        let mut ring = VecDeque::with_capacity(cap);
        let mut max_id: u64 = 0;

        if let Some(ref p) = log_path {
            if let Ok(loaded) = load_tail_jsonl(p, DEFAULT_RELOAD_TAIL.min(cap)) {
                for entry in loaded {
                    if entry.id > max_id {
                        max_id = entry.id;
                    }
                    if ring.len() >= cap {
                        ring.pop_front();
                    }
                    ring.push_back(entry);
                }
            }
        }

        Self {
            entries: Mutex::new(ring),
            capacity: cap,
            log_path,
            rotate_bytes: rotate_bytes.max(1024),
            rotate_keep: rotate_keep.clamp(1, 10),
            next_id: AtomicU64::new(max_id.saturating_add(1)),
        }
    }

    pub fn log_file_path(&self) -> Option<&Path> {
        self.log_path.as_deref()
    }

    /// 写入一条结构化脱敏日志（内存 + JSONL 落盘）。
    pub fn record(
        &self,
        level: &str,
        module: &str,
        code: &str,
        message: &str,
        detail: Option<&str>,
        known_secrets: &[&str],
    ) -> RuntimeLogEntry {
        let norm_level = normalize_level(level);
        let norm_module = if module.trim().is_empty() {
            "core".to_string()
        } else {
            module.trim().to_ascii_lowercase()
        };
        let norm_code = code.trim().to_ascii_uppercase();
        let safe_msg = sanitize_log_text(message, known_secrets);
        let safe_detail = detail
            .map(|d| sanitize_log_text(d, known_secrets))
            .filter(|s| !s.trim().is_empty());

        let ts_ms = now_millis();
        let entry = RuntimeLogEntry {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            ts: format_ts_utc_ms(ts_ms),
            ts_ms,
            level: norm_level.to_string(),
            module: norm_module,
            code: norm_code,
            message: safe_msg,
            detail: safe_detail,
        };

        {
            let mut guard = self.entries.lock();
            if guard.len() >= self.capacity {
                guard.pop_front();
            }
            guard.push_back(entry.clone());
            // ★ 落盘也放在同一把锁里：多个 tokio 任务并发写时，否则两行会交错成 `{A}{B}\n\n`
            //   （重启回读时两条都解析失败丢掉），轮转「先查大小再改名」也会被并发重复执行、提前淘汰 .N。
            //   单条日志很小，串行写的代价可以忽略。
            if let Some(ref path) = self.log_path {
                let _ = append_jsonl_with_rotate(path, &entry, self.rotate_bytes, self.rotate_keep);
            }
        }

        entry
    }

    /// 兼容旧 `push_log(line)` 签名：自动从文本推断级别与模块。
    pub fn record_legacy_line(&self, line: &str, known_secrets: &[&str]) -> RuntimeLogEntry {
        let lower = line.to_ascii_lowercase();
        let level = if lower.contains("error")
            || lower.contains("失败")
            || lower.contains("异常")
            || lower.contains("econnrefused")
        {
            "error"
        } else if lower.contains("warn") || lower.contains("警告") || lower.contains("回退") {
            "warn"
        } else {
            "info"
        };
        let module =
            if lower.contains("ws") || lower.contains("onebot") || lower.contains("snowluma") {
                "gateway"
            } else if lower.contains("config") || lower.contains("配置") {
                "config"
            } else if lower.contains("persona") || lower.contains("人格") {
                "persona"
            } else if lower.contains("simulate") || lower.contains("chat") {
                "chat"
            } else {
                "boot"
            };
        self.record(level, module, "", line, None, known_secrets)
    }

    /// 按级别、模块、关键词筛选查询（`entries` 按最新在前，方便排查报错）。
    pub fn query(
        &self,
        level: Option<&str>,
        module: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> RuntimeLogQueryResult {
        let guard = self.entries.lock();
        let mut counts = LogLevelCounts::default();
        for e in guard.iter() {
            match e.level.as_str() {
                "error" => counts.error += 1,
                "warn" => counts.warn += 1,
                "debug" => counts.debug += 1,
                _ => counts.info += 1,
            }
        }
        let total = guard.len();

        let lvl_filter = level
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "all");
        let mod_filter = module
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty() && s != "all");
        let q_filter = q
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let cap = limit.clamp(1, 500);

        let mut matched: Vec<RuntimeLogEntry> = guard
            .iter()
            .rev()
            .filter(|e| {
                if let Some(ref lf) = lvl_filter {
                    if e.level != *lf {
                        return false;
                    }
                }
                if let Some(ref mf) = mod_filter {
                    if e.module != *mf {
                        return false;
                    }
                }
                if let Some(ref qf) = q_filter {
                    let hit = e.message.to_ascii_lowercase().contains(qf)
                        || e.code.to_ascii_lowercase().contains(qf)
                        || e.module.to_ascii_lowercase().contains(qf)
                        || e.detail
                            .as_deref()
                            .map(|d| d.to_ascii_lowercase().contains(qf))
                            .unwrap_or(false);
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .take(cap)
            .cloned()
            .collect();

        // 兼容纯文本行（保持旧序：旧 → 新）
        let lines: Vec<String> = matched.iter().rev().map(|e| e.to_compact_line()).collect();
        // entries 保持最新在前
        matched.shrink_to_fit();

        RuntimeLogQueryResult {
            log_file: self.log_path.as_ref().map(|p| p.display().to_string()),
            total,
            counts,
            entries: matched,
            lines,
        }
    }

    pub fn counts(&self) -> LogLevelCounts {
        let guard = self.entries.lock();
        let mut counts = LogLevelCounts::default();
        for e in guard.iter() {
            match e.level.as_str() {
                "error" => counts.error += 1,
                "warn" => counts.warn += 1,
                "debug" => counts.debug += 1,
                _ => counts.info += 1,
            }
        }
        counts
    }

    pub fn last_error(&self) -> Option<RuntimeLogEntry> {
        let guard = self.entries.lock();
        guard.iter().rev().find(|e| e.level == "error").cloned()
    }

    /// 清空内存缓冲并截断当前持久化日志文件。
    pub fn clear(&self) -> std::io::Result<()> {
        // 和 record 用同一把锁，清空时不会和并发写入交错
        let mut guard = self.entries.lock();
        guard.clear();
        if let Some(ref path) = self.log_path {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, b"")?;
            // 「清空」要连轮转出来的 .1 … .N 历史副本一起删，否则旧日志还留在磁盘上
            let base = path.display().to_string();
            for idx in 1..=self.rotate_keep.max(1) {
                let _ = fs::remove_file(PathBuf::from(format!("{base}.{idx}")));
            }
        }
        Ok(())
    }
}

fn normalize_level(level: &str) -> &'static str {
    match level.trim().to_ascii_lowercase().as_str() {
        "error" | "err" => "error",
        "warn" | "warning" => "warn",
        "debug" | "trace" => "debug",
        _ => "info",
    }
}

/// 严脱敏器：先替换已知配置密钥，再清洗常见 Bearer / sk- / query / header 凭据模式。
pub fn sanitize_log_text(input: &str, known_secrets: &[&str]) -> String {
    let mut s = redact_secrets(input, known_secrets);
    s = redact_prefix_tokens(&s, "sk-");
    s = redact_bearer_tokens(&s);
    for key in [
        "access_token=",
        "access_token:",
        "api_key=",
        "apikey=",
        "token=",
        "password=",
        "cookie=",
        "secret=",
        "\"apiKey\":",
        "\"accessToken\":",
        "\"httpToken\":",
        "\"wsToken\":",
        "\"cookie\":",
    ] {
        s = redact_kv_pattern(&s, key);
    }
    s
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')
}

fn redact_prefix_tokens(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + prefix.len()..];
        let mut len = 0;
        for &b in after.as_bytes() {
            if is_token_char(b) {
                len += 1;
            } else {
                break;
            }
        }
        if len >= 8 {
            out.push_str("[REDACTED]");
            rest = &after[len..];
        } else {
            out.push_str(prefix);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn redact_bearer_tokens(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find("bearer ") {
        let start = pos + rel;
        out.push_str(&input[pos..start + 7]);
        let mut cur = start + 7;
        while cur < bytes.len() && bytes[cur] == b' ' {
            out.push(' ');
            cur += 1;
        }
        let val_start = cur;
        while cur < bytes.len() && is_token_char(bytes[cur]) {
            cur += 1;
        }
        if cur > val_start {
            out.push_str("[REDACTED]");
            pos = cur;
        } else {
            pos = start + 7;
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn redact_kv_pattern(input: &str, key_pat: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let pat_lower = key_pat.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut pos = 0;

    while let Some(rel) = lower[pos..].find(&pat_lower) {
        let start = pos + rel;
        let key_end = start + key_pat.len();
        out.push_str(&input[pos..key_end]);
        let mut cur = key_end;
        while cur < bytes.len() && (bytes[cur] == b' ' || bytes[cur] == b'"' || bytes[cur] == b'\'')
        {
            out.push(bytes[cur] as char);
            cur += 1;
        }
        let val_start = cur;
        while cur < bytes.len()
            && !matches!(
                bytes[cur],
                b'&' | b' ' | b'\r' | b'\n' | b'"' | b'\'' | b',' | b'}' | b')' | b';'
            )
        {
            cur += 1;
        }
        if cur > val_start {
            let val = &input[val_start..cur];
            if val == "[REDACTED]" || val == "null" || val == "true" || val == "false" {
                out.push_str(val);
            } else {
                out.push_str("[REDACTED]");
            }
            pos = cur;
        } else {
            pos = key_end;
        }
    }
    out.push_str(&input[pos..]);
    out
}

fn append_jsonl_with_rotate(
    path: &Path,
    entry: &RuntimeLogEntry,
    rotate_bytes: u64,
    rotate_keep: usize,
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = fs::metadata(path) {
        if meta.len() >= rotate_bytes {
            rotate_log_files(path, rotate_keep);
        }
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    // 先拼好整行（含换行）再一次写出：writeln! 会把正文和换行分两次 write
    let mut line = serde_json::to_string(entry).unwrap_or_default();
    line.push('\n');
    f.write_all(line.as_bytes())?;
    Ok(())
}

fn rotate_log_files(path: &Path, keep: usize) {
    let base = path.display().to_string();
    for idx in (1..=keep).rev() {
        let src = if idx == 1 {
            PathBuf::from(&base)
        } else {
            PathBuf::from(format!("{base}.{}", idx - 1))
        };
        let dst = PathBuf::from(format!("{base}.{idx}"));
        if src.exists() {
            let _ = fs::remove_file(&dst);
            let _ = fs::rename(&src, &dst);
        }
    }
}

fn load_tail_jsonl(path: &Path, max_tail: usize) -> std::io::Result<Vec<RuntimeLogEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = fs::File::open(path)?;
    let reader = BufReader::new(file);
    let mut ring = VecDeque::with_capacity(max_tail.max(1));
    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(entry) = serde_json::from_str::<RuntimeLogEntry>(trimmed) {
            if ring.len() >= max_tail {
                ring.pop_front();
            }
            ring.push_back(entry);
        }
    }
    Ok(ring.into_iter().collect())
}

/// 零依赖将毫秒时间戳格式化为 `YYYY-MM-DD HH:MM:SS.mmm UTC`。
fn format_ts_utc_ms(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let millis = (ms % 1000) as u32;
    let days = secs.div_euclid(86_400);
    let sec_of_day = secs.rem_euclid(86_400) as u32;
    let hour = sec_of_day / 3600;
    let min = (sec_of_day % 3600) / 60;
    let sec = sec_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// Howard Hinnant civil-from-days algorithm (days since 1970-01-01).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_log_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("as-aurabot-log-test-{}-{}", name, now_millis()));
        let _ = fs::create_dir_all(&dir);
        dir.join("aurabot-runtime.jsonl")
    }

    #[test]
    fn test_sanitize_secrets_strictly() {
        let fake_sk = format!("{}{}", "sk-", "demo1234567890abcdef");
        let raw = format!(
            "Authorization: Bearer my-secret-jwt-999 url=http://127.0.0.1:3002?access_token=tok123456 key={fake_sk} custom=MY_PRIVATE_VAL"
        );
        let out = sanitize_log_text(&raw, &["MY_PRIVATE_VAL"]);
        assert!(!out.contains("my-secret-jwt-999"), "Bearer leaked: {out}");
        assert!(!out.contains("tok123456"), "access_token leaked: {out}");
        assert!(!out.contains(&fake_sk), "sk- key leaked: {out}");
        assert!(
            !out.contains("MY_PRIVATE_VAL"),
            "known secret leaked: {out}"
        );
        assert!(out.contains("[REDACTED]"));
    }

    #[test]
    fn test_persist_reload_query_and_clear() {
        let p = temp_log_path("persist");
        let store = RuntimeLogStore::with_log_file(p.clone());
        store.record("info", "boot", "BOOT_OK", "AuraBot initialized", None, &[]);
        store.record(
            "error",
            "gateway",
            "WS_CONNECT_ERR",
            "WS connect failed: ECONNREFUSED",
            Some("ws://127.0.0.1:3003/ access_token=secret999"),
            &[],
        );
        store.record(
            "warn",
            "config",
            "GATEWAY_URL_FALLBACK",
            "fallback to onebot",
            None,
            &[],
        );

        // 重启重载
        let reloaded = RuntimeLogStore::with_log_file(p.clone());
        let all = reloaded.query(None, None, None, 50);
        assert_eq!(all.total, 3);
        assert_eq!(all.counts.error, 1);
        assert_eq!(all.counts.warn, 1);
        assert_eq!(all.counts.info, 1);

        // 按级别与模块筛选
        let errs = reloaded.query(Some("error"), Some("gateway"), Some("econnrefused"), 50);
        assert_eq!(errs.entries.len(), 1);
        assert_eq!(errs.entries[0].code, "WS_CONNECT_ERR");
        assert!(!errs.entries[0]
            .detail
            .as_deref()
            .unwrap_or("")
            .contains("secret999"));

        // 清空
        reloaded.clear().unwrap();
        let after = reloaded.query(None, None, None, 50);
        assert_eq!(after.total, 0);
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn test_log_rotation() {
        let p = temp_log_path("rotate");
        let store = RuntimeLogStore::with_options(Some(p.clone()), 500, 1024, 3);
        for i in 0..30 {
            store.record(
                "info",
                "gateway",
                "TICK",
                &format!("payload-{i:02}-{}", "x".repeat(80)),
                None,
                &[],
            );
        }
        let rot1 = PathBuf::from(format!("{}.1", p.display()));
        assert!(rot1.exists(), "expected rotated .1 file to exist");
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }

    /// 并发写入：每一行都必须是完整的一条 JSON（不交错成 `{A}{B}\n\n`）；清空要连轮转副本一起删。
    #[test]
    fn test_concurrent_writes_stay_line_atomic_and_clear_removes_rotated() {
        let p = temp_log_path("concurrent");
        let store = std::sync::Arc::new(RuntimeLogStore::with_options(
            Some(p.clone()),
            5000,
            64 * 1024,
            3,
        ));
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let s = store.clone();
                std::thread::spawn(move || {
                    for i in 0..200 {
                        s.record(
                            "info",
                            "gateway",
                            "TICK",
                            &format!("t{t}-i{i}-{}", "y".repeat(60)),
                            None,
                            &[],
                        );
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let base = p.display().to_string();
        let mut files = vec![p.clone()];
        for idx in 1..=3 {
            files.push(PathBuf::from(format!("{base}.{idx}")));
        }
        let mut lines = 0usize;
        for f in &files {
            if let Ok(text) = fs::read_to_string(f) {
                for line in text.lines() {
                    assert!(
                        serde_json::from_str::<serde_json::Value>(line).is_ok(),
                        "日志行被并发写坏了：{line}"
                    );
                    lines += 1;
                }
            }
        }
        assert!(lines > 0);
        assert!(
            PathBuf::from(format!("{base}.1")).exists(),
            "这么多条应该已经轮转过"
        );
        store.clear().unwrap();
        for idx in 1..=3 {
            assert!(
                !PathBuf::from(format!("{base}.{idx}")).exists(),
                "清空后不该还留着 .{idx}"
            );
        }
        assert_eq!(fs::read_to_string(&p).unwrap_or_default(), "");
        let _ = fs::remove_dir_all(p.parent().unwrap());
    }
}
