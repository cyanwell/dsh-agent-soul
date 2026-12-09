//! 导出（DESIGN.md §7.1 第 2 条「导出严禁含密钥」）。
//!
//! - **白名单**：只打包 `soul/`、`ledger/`、`sessions/`、`sessions-archive/`、`hub/`、`events/`。
//!   `config/`（`secrets.bin`、`providers.json` 里的 key 引用都在里面）**整个不出包**；锁、临时文件、工作区、回收站也不出。
//! - **内容扫描**：每个要导出的文件都扫一遍常见 key 格式（`sk-…`、`Bearer …`、GitHub、AWS、Google 的令牌格式），
//!   再逐个比对**当前已配置的每一个 key 的原文**（调用方在内存里解出来传进来，比完立即清零）。
//! - **命中就中止导出**：列出命中的位置（会话帧给门牌 `v4log:<sid>#seq=<n>`，账本给 `墨:<行>`，其余给 `路径:行`），
//!   一个字节都不写，**不自动改写权威源**。
//! - 包格式：不压缩的 tar（ustar），写到缓存目录 `exports/`，由 App 经 SAF 复制到用户选的位置后删掉。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use zeroize_free::Secret;

use crate::paths::Paths;

/// 进包的顶层目录。
pub const WHITELIST: [&str; 6] = ["soul", "ledger", "sessions", "sessions-archive", "hub", "events"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretFinding {
    pub location: String,
    /// 命中的种类（不含任何密钥内容）。
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportReport {
    /// 导出包的路径；被拦下时为空。
    pub path: Option<PathBuf>,
    pub files: u32,
    pub bytes: u64,
    /// 没进包的（不在白名单里的顶层项）。
    pub excluded: Vec<String>,
    pub blocked: Vec<SecretFinding>,
}

static PATTERNS: LazyLock<Vec<(&'static str, Regex)>> = LazyLock::new(|| {
    [
        ("sk- 形式的 API Key", r"\bsk-[A-Za-z0-9_\-]{16,}"),
        ("Bearer 令牌", r"(?i)\bBearer\s+[A-Za-z0-9._\-]{16,}"),
        ("GitHub 令牌", r"\b(?:ghp|gho|ghs|ghu|github_pat)_[A-Za-z0-9_]{20,}"),
        ("AWS 访问密钥", r"\bAKIA[0-9A-Z]{16}\b"),
        ("Google API Key", r"\bAIza[0-9A-Za-z_\-]{30,}"),
    ]
    .into_iter()
    .map(|(k, re)| (k, Regex::new(re).expect("合法正则")))
    .collect()
});

/// 一个不会被打印出来的密钥原文（导出比对用）。
pub mod zeroize_free {
    /// 只在内存里比对用的秘密；Debug 不打印内容。调用方负责清零（soul-ffi 传进来的是 `Zeroizing` 的借用）。
    pub struct Secret<'a>(pub &'a str);

    impl std::fmt::Debug for Secret<'_> {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Secret(***)")
        }
    }
}

/// 一段文字里有没有密钥：常见 key 格式，或逐字出现已配置 key 的原文（长度 ≥ 8）。
/// 记忆同步逐行用它（`MEMSYNC-PROTOCOL.md` 第 3、4 节）。
pub fn secret_hit(text: &str, secrets: &[&str]) -> bool {
    PATTERNS.iter().any(|(_, re)| re.is_match(text)) || secrets.iter().filter(|s| s.len() >= 8).any(|s| text.contains(*s))
}

fn list(root: &Path) -> io::Result<(Vec<String>, Vec<String>)> {
    let mut files = Vec::new();
    let mut excluded = Vec::new();
    for rel in crate::authority::list_files(root)? {
        let top = rel.split('/').next().unwrap_or("");
        if WHITELIST.contains(&top) && !rel.contains(".tmp-") && !rel.contains(".corrupt-") {
            files.push(rel);
        } else {
            let label = if rel.contains('/') { format!("{top}/") } else { rel.clone() };
            if !excluded.contains(&label) {
                excluded.push(label);
            }
        }
    }
    Ok((files, excluded))
}

/// 命中位置：会话帧给门牌，账本给 `墨:<行>`，其余给 `路径:行`。
fn location(rel: &str, line_no: usize, line: &str) -> String {
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() == 3
        && (parts[0] == "sessions" || parts[0] == "sessions-archive")
        && parts[2] == "frames.jsonl"
        && let Some(seq) = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v["seq"].as_u64())
    {
        return format!("v4log:{}#seq={seq}", parts[1]);
    }
    if parts.first() == Some(&"ledger")
        && let Some(row) = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v["e"]["row_id"].as_u64())
    {
        return format!("墨:{row}");
    }
    format!("{rel}:{}", line_no + 1)
}

/// 扫描（不写任何东西）。
pub fn scan(paths: &Paths, secrets: &[Secret<'_>]) -> io::Result<(Vec<String>, Vec<String>, Vec<SecretFinding>)> {
    let (files, excluded) = list(paths.root())?;
    let mut found = Vec::new();
    for rel in &files {
        let bytes = fs::read(paths.root().join(rel))?;
        let text = String::from_utf8_lossy(&bytes);
        for (i, line) in text.lines().enumerate() {
            for (kind, re) in PATTERNS.iter() {
                if re.is_match(line) {
                    found.push(SecretFinding { location: location(rel, i, line), kind: kind.to_string() });
                }
            }
            for s in secrets.iter().filter(|s| s.0.len() >= 8) {
                if line.contains(s.0) {
                    found.push(SecretFinding { location: location(rel, i, line), kind: "已配置的 API Key 原文".into() });
                }
            }
        }
    }
    found.dedup();
    Ok((files, excluded, found))
}

fn octal(field: &mut [u8], v: u64) {
    let s = format!("{:0width$o}", v, width = field.len() - 1);
    field[..s.len()].copy_from_slice(s.as_bytes());
}

fn raw_header(base: &[u8], prefix: &[u8], size: u64, mtime: u64, typeflag: u8) -> [u8; 512] {
    let mut h = [0u8; 512];
    h[..base.len()].copy_from_slice(base);
    octal(&mut h[100..108], 0o644);
    octal(&mut h[108..116], 0);
    octal(&mut h[116..124], 0);
    octal(&mut h[124..136], size);
    octal(&mut h[136..148], mtime);
    h[156] = typeflag;
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    h[345..345 + prefix.len()].copy_from_slice(prefix);
    h[148..156].copy_from_slice(b"        ");
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    let s = format!("{sum:06o}\0 ");
    h[148..156].copy_from_slice(s.as_bytes());
    h
}

/// 一个条目的头。放得下就用 ustar 的 prefix（155 字节）+ name（100 字节）；放不下就先写一个 PAX 扩展头记完整路径。
fn tar_header(name: &str, size: u64, mtime: u64) -> io::Result<Vec<u8>> {
    let bytes = name.as_bytes();
    if bytes.len() <= 100 {
        return Ok(raw_header(bytes, &[], size, mtime, b'0').to_vec());
    }
    if let Some(cut) = (0..bytes.len()).rev().find(|&i| bytes[i] == b'/' && i <= 155 && bytes.len() - i - 1 <= 100) {
        return Ok(raw_header(&bytes[cut + 1..], &bytes[..cut], size, mtime, b'0').to_vec());
    }
    // PAX：记录长度含自身的位数，迭代到不动点
    let body = format!(" path={name}\n");
    let mut len = body.len() + 1;
    while format!("{len}{body}").len() != len {
        len = format!("{len}{body}").len();
    }
    let record = format!("{len}{body}");
    let mut out = raw_header(b"PaxHeader", &[], record.len() as u64, mtime, b'x').to_vec();
    out.extend_from_slice(record.as_bytes());
    out.extend(std::iter::repeat_n(0u8, (512 - record.len() % 512) % 512));
    // 后面的普通头里放一个截短的名字（读 PAX 的工具会用扩展头里的完整路径）
    let mut short = bytes[..100.min(bytes.len())].to_vec();
    while std::str::from_utf8(&short).is_err() {
        short.pop();
    }
    out.extend_from_slice(&raw_header(&short, &[], size, mtime, b'0'));
    Ok(out)
}

/// 扫描通过才打包；命中就中止，一个字节都不写。
pub fn export(paths: &Paths, secrets: &[Secret<'_>], now: chrono::DateTime<chrono::Local>) -> io::Result<ExportReport> {
    let (files, excluded, blocked) = scan(paths, secrets)?;
    if !blocked.is_empty() {
        return Ok(ExportReport { path: None, files: 0, bytes: 0, excluded, blocked });
    }
    let dir = paths.exports();
    fs::create_dir_all(&dir)?;
    let name = format!("agentsoul-{}.tar", now.format("%Y%m%d-%H%M%S"));
    let tmp = dir.join(format!("{name}.part"));
    let mut out = io::BufWriter::new(fs::File::create(&tmp)?);
    let mtime = now.timestamp().max(0) as u64;
    let mut total = 0u64;
    for rel in &files {
        let bytes = fs::read(paths.root().join(rel))?;
        out.write_all(&tar_header(&format!("agentsoul/{rel}"), bytes.len() as u64, mtime)?)?;
        out.write_all(&bytes)?;
        let pad = (512 - bytes.len() % 512) % 512;
        out.write_all(&vec![0u8; pad])?;
        total += bytes.len() as u64;
    }
    out.write_all(&[0u8; 1024])?;
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    let path = dir.join(name);
    fs::rename(&tmp, &path)?;
    Ok(ExportReport { path: Some(path), files: files.len() as u32, bytes: total, excluded, blocked: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{AppendRequest, Ledger, SeedInfo};
    use crate::session::{FrameType, SessionStore};
    use serde_json::{Map, json};

    // 假 key：一眼看得出是测试用的（仓库的隐私检查钩子只放行带 test / fake / EXAMPLE 的串）
    const FAKE: &str = "sk-test-FAKE-0123456789abcdefEXAMPLE";
    const CONFIGURED: &str = "fake-configured-key-EXAMPLE-42";

    fn world() -> (tempfile::TempDir, Paths, Ledger, SessionStore) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        let mut ledger = Ledger::open(&p.ledger_dir(), &p.import_batches()).unwrap();
        let seed = SeedInfo { device_model: "t".into(), platform: "t".into(), android_api: 35, app_version: "0".into() };
        crate::ops::ensure(&p, &mut ledger, &seed, "0", "t").unwrap();
        let s = SessionStore::new(p.clone());
        (d, p, ledger, s)
    }

    /// 干净的数据根能导出；config/ 整个不出包；命中假 key 或已配置 key 的原文就中止，位置一个不漏。
    #[test]
    fn never_contains_secrets() {
        let (_d, p, mut ledger, s) = world();
        // 配置里的 key（引用和密文都在 config/，本来就不出包）
        fs::create_dir_all(p.config()).unwrap();
        fs::write(p.config().join("providers.json"), format!("{{\"apiKey\":\"{FAKE}\"}}")).unwrap();
        fs::write(p.config().join("secrets.bin"), CONFIGURED).unwrap();
        let sid = s.create(Some("对话")).unwrap().id;
        let mut m = Map::new();
        m.insert("text".into(), json!("今天天气不错"));
        s.append(&sid, FrameType::User, m).unwrap();
        // 1. 干净：能导出，包里没有 config/
        let r = export(&p, &[Secret(CONFIGURED)], chrono::Local::now()).unwrap();
        let tar = fs::read(r.path.as_ref().expect("干净的应该导出成功")).unwrap();
        assert!(r.blocked.is_empty() && r.files > 10);
        assert!(r.excluded.contains(&"config/".to_string()), "{:?}", r.excluded);
        assert!(!tar.windows(FAKE.len()).any(|w| w == FAKE.as_bytes()));
        assert!(!tar.windows(CONFIGURED.len()).any(|w| w == CONFIGURED.as_bytes()));
        assert!(tar.windows(6).any(|w| w == b"ustar\0"));
        fs::remove_file(r.path.unwrap()).unwrap();
        // 2. 把假 key 埋进帧、账本、SELF、崩溃报告；已配置 key 的原文埋进事件层
        let mut m = Map::new();
        m.insert("text".into(), json!(format!("我的 key 是 {FAKE}")));
        let f = s.append(&sid, FrameType::User, m).unwrap();
        let e = ledger
            .append(AppendRequest {
                entry_type: "fact".into(),
                text: format!("记一下 Bearer {}", "abcdefghijklmnopqrstuvwxyzFAKE"),
                session_id: Some("11111111-1111-4111-8111-111111111111".into()),
                ..Default::default()
            })
            .unwrap();
        fs::write(p.hub().join("SELF.src.md"), format!("# 我\n口令：{FAKE}\n")).unwrap();
        fs::create_dir_all(p.hub().join("crash")).unwrap();
        fs::write(p.hub().join("crash/2026-12-06.txt"), format!("panic\nAuthorization: Bearer {FAKE}\n")).unwrap();
        fs::create_dir_all(p.events()).unwrap();
        fs::write(p.events().join("envelopes.jsonl"), format!("{{\"rec\":{{\"title\":\"{CONFIGURED}\"}}}}\n")).unwrap();
        let before = crate::authority::list_files(p.root()).unwrap();
        let r = export(&p, &[Secret(CONFIGURED)], chrono::Local::now()).unwrap();
        assert!(r.path.is_none(), "命中就中止");
        let locs: Vec<&str> = r.blocked.iter().map(|b| b.location.as_str()).collect();
        let expect_frame = format!("v4log:{sid}#seq={}", f.seq);
        // 账本行写前会脱敏：sk- / Bearer 这类在落盘前就被换掉了，所以账本那一处本来就不该命中
        let ledger_hit = locs.iter().any(|l| *l == format!("墨:{}", e.row_id));
        for want in [expect_frame.as_str(), "hub/SELF.src.md:2", "hub/crash/2026-12-06.txt:2", "events/envelopes.jsonl:1"] {
            assert!(locs.contains(&want), "漏了 {want}：{locs:?}");
        }
        assert!(!ledger_hit || e.text.contains("Bearer abc"), "账本命中只能是没被脱敏的情况");
        assert!(r.blocked.iter().any(|b| b.kind == "已配置的 API Key 原文"));
        assert!(!format!("{:?}", r.blocked).contains("0123456789abcdef"), "命中报告里不带 key 内容");
        assert_eq!(crate::authority::list_files(p.root()).unwrap(), before, "不自动改写权威源");
        assert!(fs::read_dir(p.exports()).map(|d| d.count()).unwrap_or(0) == 0, "被拦下时一个字节都不写");
    }

    /// 实例 ID（`config/instance.json`）和同步状态（`config/memsync.json`）永不进导出包：
    /// 否则还原到另一台机器上，就会冒充原来的实例（MEMSYNC-PROTOCOL.md 第 1 节）。
    #[test]
    fn instance_id_never_in_export() {
        let (_d, p, _ledger, _s) = world();
        let id = crate::memsync::ensure_instance_id(&p, "t").unwrap();
        crate::memsync::save_state(&p, &crate::memsync::MemsyncState { mode: "both".into(), ..Default::default() }).unwrap();
        let (files, excluded, _) = scan(&p, &[]).unwrap();
        assert!(!files.iter().any(|f| f.starts_with("config/")), "{files:?}");
        assert!(excluded.contains(&"config/".to_string()));
        let r = export(&p, &[], chrono::Local::now()).unwrap();
        let tar = fs::read(r.path.as_ref().unwrap()).unwrap();
        assert!(!tar.windows(id.len()).any(|w| w == id.as_bytes()), "包里不能有实例 ID");
        assert!(!tar.windows(13).any(|w| w == b"instance.json"));
        assert!(!tar.windows(12).any(|w| w == b"memsync.json"));
        // 两个文件都在权威源登记表里（不会被体检当成「未登记的落盘」）
        assert!(crate::authority::classify("config/instance.json").is_some());
        assert!(crate::authority::classify("config/memsync.json").is_some());
        assert!(secret_hit("fake-configured-key-EXAMPLE-42 在这", &[CONFIGURED]));
        assert!(!secret_hit("短的不比", &["short"]));
    }

    fn checksum_ok(h: &[u8]) -> bool {
        let sum: u32 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u32 }).sum();
        u32::from_str_radix(std::str::from_utf8(&h[148..154]).unwrap(), 8).unwrap() == sum
    }

    #[test]
    fn tar_header_long_path_and_checksum() {
        let short = tar_header("agentsoul/soul/10-宪章/01-我是谁.md", 5, 0).unwrap();
        assert_eq!(short.len(), 512);
        assert!(checksum_ok(&short));
        // 放不下 ustar 的超长路径：先一个 PAX 扩展头记完整路径
        let long = format!("agentsoul/{}/frames.jsonl", "目录".repeat(30));
        let h = tar_header(&long, 5, 0).unwrap();
        assert_eq!(h.len() % 512, 0);
        assert_eq!(h[156], b'x');
        assert!(checksum_ok(&h[..512]) && checksum_ok(&h[h.len() - 512..]));
        let rec = String::from_utf8_lossy(&h[512..1024]);
        let line = rec.trim_end_matches('\0');
        let (len, rest) = line.split_once(' ').unwrap();
        assert_eq!(len.parse::<usize>().unwrap(), line.len(), "PAX 记录长度含自身");
        assert_eq!(rest, format!("path={long}\n"));
    }
}
