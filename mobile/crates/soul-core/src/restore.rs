//! 导出包与电脑端方舟 `mo-ledger.jsonl` 的校验与还原（FFI 17，UI-CONTRACT §1.17 E，完整性审计 R-38 / R-08）。
//!
//! **认文件**（[`verify`]，只读，一个字节都不写）：一律按内容，不看扩展名。
//! - `MobileExport`：本 App 导出的 tar（[`crate::export`]）。条目都在 `agentsoul/` 下；有 `agentsoul/manifest.json`
//!   就逐个文件核对字节数和 sha256（`manifest_ok`），没有清单的老包是 `None`。
//! - `DesktopLedgerJsonl`：电脑端方舟里的 `mo-ledger.jsonl`（`soul-ark.mjs` 里 `SELECT * FROM mo_ledger` 逐行 JSON）：
//!   开头每一条完整的非空行都是带 `row_id`、`type`、`text` 的 JSON 对象。
//! - 其余一律 `Unknown`。
//!
//! **校验**：
//! - 路径：只收导出白名单（[`crate::export::WHITELIST`]）下的普通文件；拒绝绝对路径、盘符、反斜杠、NUL、`.`、`..`、
//!   空段，拒绝符号链接、硬链接、设备文件；同一路径出现两次也拒。
//! - 大小上限：单个文件 [`MAX_ENTRY_BYTES`]（1 GiB：帧里照仓库内联 base64 图片，长会话的 frames.jsonl 上百 MB 是正常的）；
//!   扫描时一行 [`MAX_LINE_BYTES`]（64 MiB，按行读，内存有上限）；条目数 [`MAX_ENTRIES`]；
//!   方舟 jsonl 整个读进内存交给导入器，[`MAX_JSONL_BYTES`]（64 MiB）。
//! - 密钥：每一行都过导出用的同一套规则（常见格式 + 已配置 key 的原文），命中就列进 `blocked`，不准还原。
//! - 方舟 jsonl 里不是 JSON 对象的行算坏行（电脑端方舟自己的校验也这么判），不准还原；类型不对、正文为空的行导入器会跳过。
//!
//! **还原**：
//! - 方舟 jsonl：先补一个字段（[`crate::ledger::desktop_ark_to_legacy`]），再按导入批次并进账本
//!   （[`crate::ledger::Ledger::import_legacy_jsonl`]：只追加、按 sha256 幂等、导入行不参与主导和承诺）。不用重启。
//! - 导出包：解到数据根旁边的暂存区 `<数据根>.restore-pending/`（和数据根在同一个文件系统上，才能整个改名），
//!   解包时逐个文件再核一遍 sha256，包里的账本先只读打开校验一遍，最后写完成标记 [`MARKER`]。
//!   真正换根在下次打开引擎时（[`apply_pending`]）。
//!
//! **换根**（[`apply_pending`]，引擎打开时、拿单写锁之前调用）：
//! 1. 拿一次旧根的单写锁，确认没有别的打开者；拿不到就暂缓，下次打开再换；
//! 2. 标记里记下「开始换了」和备份名，旧根整个改名为 `<数据根>.before-restore-<时间>`；
//! 3. 暂存区改名为数据根（完成标记跟着进来）；
//! 4. 旧根的 `config/`（供应商、密钥柜、实例 ID、连接电脑）和 `install.json` 拷回新根：跟设备走，不跟包走；
//! 5. 删掉完成标记。
//!
//! 出错（不是被杀）就倒着退：新根改回暂存区、备份改回数据根，再作废暂存区。退不回去就返回 `Err`，让这次打开失败：
//! 数据都还在，标记也在，下次打开接着处理，绝不在空数据根上照常开张。
//! 中途被杀（没有机会回滚）：下次打开按标记所在的位置接着往前换完。

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::export::{self, BUNDLE_DIR, ExportManifest, MANIFEST_FORMAT, MANIFEST_NAME, ManifestFile, SecretFinding, WHITELIST, zeroize_free::Secret};
use crate::fsx::failpoint::{hit, is_simulated_crash};
use crate::fsx::{self, LockError, SingleWriterLock};
use crate::ledger::{self, ImportReport, Ledger, LedgerError};
use crate::paths::Paths;

/// 单个文件的上限：1 GiB。
pub const MAX_ENTRY_BYTES: u64 = 1 << 30;
/// 扫描密钥时一行的上限：64 MiB（一帧最多 12 MB 图片，base64 后约 16 MB）。超了不准还原。
pub const MAX_LINE_BYTES: u64 = 64 << 20;
/// 包里最多多少个条目。
pub const MAX_ENTRIES: usize = 200_000;
/// 方舟 jsonl 的上限：64 MiB（电脑端一行通常几百字节，够几十万行）。
pub const MAX_JSONL_BYTES: u64 = 64 << 20;
/// 清单的上限（20 万个条目，每条约 200 字节）。
const MAX_MANIFEST_BYTES: u64 = 64 << 20;
/// PAX 扩展头的上限。
const MAX_PAX_BYTES: u64 = 1 << 20;
/// 认文件时读开头多少字节。
const HEAD_BYTES: u64 = 64 * 1024;
/// 报告里最多列多少条问题，多了只记条数。
const MAX_PROBLEMS: usize = 100;
/// 账本分段文件（数行数用）。
const SEGMENT_PATTERN: &str = "ledger/02-墨/seg-*.jsonl";

/// 完成标记：暂存区解完最后写它；换根时它跟着暂存区进数据根，换完才删（authority 里登记为运行时文件）。
pub const MARKER: &str = ".restore-ready";
const MARKER_FORMAT: &str = "agentsoul-restore/1";
const PHASE_READY: &str = "ready";
const PHASE_SWAPPING: &str = "swapping";
/// 暂存区：`<数据根>.restore-pending`。
pub const PENDING_SUFFIX: &str = ".restore-pending";
/// 备份：`<数据根>.before-restore-<时间>`。
pub const BACKUP_INFIX: &str = ".before-restore-";
/// 跟设备走、换根时从旧根拷回来的目录和文件。
const DEVICE_DIR: &str = "config";
const DEVICE_FILES: [&str; 1] = ["install.json"];

/// 认出来的文件种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    MobileExport,
    DesktopLedgerJsonl,
    #[default]
    Unknown,
}

/// 校验结果。`ok` 为真才能还原。
#[derive(Debug, Clone, Default)]
pub struct Verified {
    pub kind: Kind,
    pub ok: bool,
    pub label: Option<String>,
    pub created_at: Option<String>,
    /// 导出包：数据文件数和字节数（不含清单）；方舟 jsonl：1 个文件和它的字节数。
    pub files: u32,
    pub bytes: u64,
    /// 导出包：账本分段里的行数；方舟 jsonl：能导入的行数。
    pub ledger_rows: u64,
    /// 导出包里的会话数（活动区加归档区）。
    pub sessions: u32,
    /// 有清单时逐个文件核对的结果；没有清单（老包、方舟 jsonl）为 `None`。
    pub manifest_ok: Option<bool>,
    pub problems: Vec<String>,
    pub blocked: Vec<SecretFinding>,
    /// 方舟 jsonl：导入器会跳过的行（类型不在八种里、正文为空）。
    pub skipped_rows: u64,
    /// 导出包：校验时每个数据文件的 (字节数, sha256)；解包时逐个再核一遍。
    digests: BTreeMap<String, (u64, String)>,
    /// 方舟 jsonl：转换好、交给导入器的字节（校验和导入用同一份，不再读第二次）。
    ledger_jsonl: Option<Vec<u8>>,
    /// 问题太多没列出来的条数。
    more_problems: usize,
}

impl Verified {
    fn problem(&mut self, msg: impl Into<String>) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(msg.into());
        } else {
            self.more_problems += 1;
        }
    }

    fn finish(mut self) -> Self {
        if self.more_problems > 0 {
            self.problems.push(format!("……还有 {} 条问题没列出", self.more_problems));
        }
        self.blocked.dedup();
        self.ok = self.kind != Kind::Unknown && self.problems.is_empty() && self.blocked.is_empty() && self.manifest_ok != Some(false);
        self
    }
}

/// 包内容本身的问题（而不是读文件出错）。
fn bad(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

fn is_format_error(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof) && !is_simulated_crash(e)
}

/// 报告里引用包里的路径时截短、去掉控制字符。
fn short(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| !c.is_control()).take(200).collect();
    if s.chars().count() > 200 {
        out.push('…');
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 边写边算 sha256。
struct Tee<'a, W> {
    hasher: &'a mut Sha256,
    out: W,
}

impl<W: Write> Write for Tee<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.out.write(buf)?;
        self.hasher.update(&buf[..n]);
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

// —— tar（只读 [`crate::export`] 写出来的 ustar + PAX 长路径；不认的条目类型如实报出来）——

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EntryKind {
    File,
    Dir,
    Link,
    Other(u8),
}

struct Header {
    path: String,
    size: u64,
    kind: EntryKind,
}

fn parse_octal(field: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(field).ok()?.trim_matches(|c: char| c == '\0' || c == ' ');
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

fn checksum_ok(h: &[u8]) -> bool {
    let sum: u64 = h.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
    parse_octal(&h[148..156]) == Some(sum)
}

/// 一个合法的 ustar 条目头（魔数加校验和）。
fn is_tar_header(h: &[u8]) -> bool {
    h.len() == 512 && &h[257..262] == b"ustar" && checksum_ok(h)
}

fn cstr(field: &[u8]) -> io::Result<String> {
    let end = field.iter().position(|b| *b == 0).unwrap_or(field.len());
    String::from_utf8(field[..end].to_vec()).map_err(|_| bad("条目路径不是 UTF-8"))
}

/// PAX 扩展头里的 `path`（记录格式 `<长度> <键>=<值>\n`，长度含自身）。
fn pax_path(body: &[u8]) -> io::Result<Option<String>> {
    let mut rest = body;
    let mut path = None;
    while rest.first().is_some_and(|b| *b != 0) {
        let malformed = || bad("扩展头格式不对");
        let sp = rest.iter().position(|b| *b == b' ').ok_or_else(malformed)?;
        let len: usize = std::str::from_utf8(&rest[..sp]).ok().and_then(|s| s.parse().ok()).ok_or_else(malformed)?;
        if len <= sp + 1 || len > rest.len() {
            return Err(malformed());
        }
        let record = &rest[sp + 1..len];
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(v) = record.strip_prefix(b"path=") {
            path = Some(String::from_utf8(v.to_vec()).map_err(|_| bad("条目路径不是 UTF-8"))?);
        }
        rest = &rest[len..];
    }
    Ok(path)
}

fn read_full(r: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

struct TarReader<R> {
    r: R,
}

impl<R: BufRead> TarReader<R> {
    /// 下一个条目；读到结尾的全零块（或干净的文件尾）返回 `None`。PAX 扩展头里的 `path` 合进后面那个条目。
    fn next(&mut self) -> io::Result<Option<Header>> {
        let mut long_path: Option<String> = None;
        loop {
            let mut block = [0u8; 512];
            let n = read_full(&mut self.r, &mut block)?;
            if n == 0 {
                return Ok(None);
            }
            if n < 512 {
                return Err(bad("包在条目头中间断了"));
            }
            if block.iter().all(|b| *b == 0) {
                return Ok(None);
            }
            if !is_tar_header(&block) {
                return Err(bad("条目头校验不过"));
            }
            let size = parse_octal(&block[124..136]).ok_or_else(|| bad("条目大小解析不了"))?;
            let flag = block[156];
            if flag == b'x' || flag == b'g' {
                if size > MAX_PAX_BYTES {
                    return Err(bad("扩展头太大"));
                }
                let body = self.read_small(size)?;
                if flag == b'x'
                    && let Some(p) = pax_path(&body)?
                {
                    long_path = Some(p);
                }
                continue;
            }
            let name = cstr(&block[0..100])?;
            let prefix = cstr(&block[345..500])?;
            let path = match long_path.take() {
                Some(p) => p,
                None if prefix.is_empty() => name,
                None => format!("{prefix}/{name}"),
            };
            let kind = match flag {
                b'0' | 0 | b'7' => EntryKind::File,
                b'5' => EntryKind::Dir,
                b'1' | b'2' => EntryKind::Link,
                other => EntryKind::Other(other),
            };
            return Ok(Some(Header { path, size, kind }));
        }
    }

    /// 读一个条目的正文：`f` 读多少都行，没读完的跳过，再跳过补齐到 512 的填充。
    fn body<T>(&mut self, size: u64, f: impl FnOnce(&mut io::Take<&mut R>) -> io::Result<T>) -> io::Result<T> {
        let mut take = (&mut self.r).take(size);
        let out = f(&mut take)?;
        io::copy(&mut take, &mut io::sink())?;
        if take.limit() != 0 {
            return Err(bad("包在条目正文中间断了"));
        }
        let pad = (512 - size % 512) % 512;
        if io::copy(&mut (&mut self.r).take(pad), &mut io::sink())? != pad {
            return Err(bad("包在条目填充中间断了"));
        }
        Ok(out)
    }

    fn skip(&mut self, size: u64) -> io::Result<()> {
        self.body(size, |_| Ok(()))
    }

    fn read_small(&mut self, size: u64) -> io::Result<Vec<u8>> {
        self.body(size, |r| {
            let mut v = Vec::new();
            r.read_to_end(&mut v)?;
            Ok(v)
        })
    }
}

/// 包里的路径 → 相对数据根的路径。必须在 `agentsoul/` 下；拒绝绝对路径、盘符、反斜杠、NUL、`.`、`..` 和空段。
/// `agentsoul/` 本身（目录条目）得到空串。
fn bundle_rel(raw: &str) -> Result<String, String> {
    let p = raw.strip_suffix('/').unwrap_or(raw);
    let drive = p.len() >= 2 && p.as_bytes()[1] == b':';
    if p.is_empty() || p.starts_with('/') || p.contains('\\') || p.contains('\0') || drive {
        return Err(format!("不允许的路径（绝对路径、盘符或反斜杠）：{}", short(raw)));
    }
    let segs: Vec<&str> = p.split('/').collect();
    if segs.iter().any(|s| s.is_empty() || *s == "." || *s == "..") {
        return Err(format!("路径里不能有 .、.. 或空段：{}", short(raw)));
    }
    if segs[0] != BUNDLE_DIR {
        return Err(format!("包里有 {BUNDLE_DIR}/ 以外的条目：{}", short(raw)));
    }
    Ok(segs[1..].join("/"))
}

/// 数据文件只收导出白名单下的（和 [`export`] 打包时的规则一致：临时文件、损坏副本不算）。
fn check_whitelisted(rel: &str) -> Result<(), String> {
    let top = rel.split('/').next().unwrap_or("");
    if !rel.contains('/') || !WHITELIST.contains(&top) || rel.contains(fsx::TMP_MARK) || rel.contains(".corrupt-") {
        return Err(format!("不在导出白名单里：{}", short(rel)));
    }
    Ok(())
}

/// 按行读一个条目：每行过密钥规则、交给 `on_line`，同时算整个条目的 sha256。
/// 超长的行不再按行扫（只算哈希），`long` 置位。
fn scan_body(
    body: &mut impl BufRead,
    rel: &str,
    secrets: &[Secret<'_>],
    found: &mut Vec<SecretFinding>,
    long: &mut bool,
    mut on_line: impl FnMut(&str),
) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut line = Vec::new();
    let mut line_no = 0usize;
    loop {
        line.clear();
        let n = (&mut *body).take(MAX_LINE_BYTES + 1).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        hasher.update(&line);
        if line.len() as u64 > MAX_LINE_BYTES {
            *long = true;
            io::copy(body, &mut Tee { hasher: &mut hasher, out: io::sink() })?;
            break;
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.strip_suffix('\n').unwrap_or(&text);
        let text = text.strip_suffix('\r').unwrap_or(text);
        export::scan_line(rel, line_no, text, secrets, found);
        on_line(text);
        line_no += 1;
    }
    Ok(hex(&hasher.finalize()))
}

/// 扫 tar 时跨条目的状态。
#[derive(Default)]
struct TarScan {
    manifest: Option<Vec<u8>>,
    in_bundle: usize,
    sessions: BTreeSet<String>,
}

fn verify_entry<R: BufRead>(tar: &mut TarReader<R>, h: &Header, secrets: &[Secret<'_>], v: &mut Verified, st: &mut TarScan) -> io::Result<()> {
    let rel = match bundle_rel(&h.path) {
        Ok(r) => r,
        Err(msg) => {
            v.problem(msg);
            return tar.skip(h.size);
        }
    };
    st.in_bundle += 1;
    match h.kind {
        EntryKind::File => {}
        // 目录条目：路径已经验过，别的不用管
        EntryKind::Dir => return tar.skip(h.size),
        EntryKind::Link => {
            v.problem(format!("不允许链接：{}", short(&h.path)));
            return tar.skip(h.size);
        }
        EntryKind::Other(t) => {
            v.problem(format!("不支持的条目类型 {:?}：{}", t as char, short(&h.path)));
            return tar.skip(h.size);
        }
    }
    if rel == MANIFEST_NAME {
        if st.manifest.is_some() {
            v.problem("清单出现了不止一次");
            return tar.skip(h.size);
        }
        if h.size > MAX_MANIFEST_BYTES {
            v.problem(format!("清单超过上限 {} MiB", MAX_MANIFEST_BYTES >> 20));
            return tar.skip(h.size);
        }
        st.manifest = Some(tar.read_small(h.size)?);
        return Ok(());
    }
    if let Err(msg) = check_whitelisted(&rel) {
        v.problem(msg);
        return tar.skip(h.size);
    }
    if v.digests.contains_key(&rel) {
        v.problem(format!("同一个路径出现了两次：{}", short(&rel)));
        return tar.skip(h.size);
    }
    if h.size > MAX_ENTRY_BYTES {
        v.problem(format!("文件超过上限 {} MiB：{}", MAX_ENTRY_BYTES >> 20, short(&rel)));
        return tar.skip(h.size);
    }
    let is_segment = crate::authority::pattern_matches(SEGMENT_PATTERN, &rel);
    let mut rows = 0u64;
    let mut long = false;
    let blocked = &mut v.blocked;
    let sha = tar.body(h.size, |body| {
        scan_body(body, &rel, secrets, blocked, &mut long, |line| {
            if is_segment && !line.trim().is_empty() {
                rows += 1;
            }
        })
    })?;
    if long {
        v.problem(format!("有一行超过 {} MiB：{}", MAX_LINE_BYTES >> 20, short(&rel)));
    }
    v.ledger_rows += rows;
    v.files += 1;
    v.bytes += h.size;
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() == 3 && (parts[0] == "sessions" || parts[0] == "sessions-archive") && parts[2] == "frames.jsonl" {
        st.sessions.insert(format!("{}/{}", parts[0], parts[1]));
    }
    v.digests.insert(rel, (h.size, sha));
    Ok(())
}

fn verify_tar(path: &Path, secrets: &[Secret<'_>], v: &mut Verified) -> io::Result<()> {
    let mut tar = TarReader { r: BufReader::new(File::open(path)?) };
    let mut st = TarScan::default();
    let mut entries = 0usize;
    loop {
        let h = match tar.next() {
            Ok(Some(h)) => h,
            Ok(None) => break,
            Err(e) if is_format_error(&e) => {
                v.problem(format!("包损坏：{e}"));
                break;
            }
            Err(e) => return Err(e),
        };
        entries += 1;
        if entries > MAX_ENTRIES {
            v.problem(format!("条目超过 {MAX_ENTRIES} 个，不像本 App 导出的包"));
            break;
        }
        match verify_entry(&mut tar, &h, secrets, v, &mut st) {
            Ok(()) => {}
            Err(e) if is_format_error(&e) => {
                v.problem(format!("包损坏：{e}"));
                break;
            }
            Err(e) => return Err(e),
        }
    }
    if st.in_bundle == 0 {
        v.problem(format!("这个 tar 不是本 App 导出的包（没有 {BUNDLE_DIR}/ 下的条目）"));
        return Ok(());
    }
    v.kind = Kind::MobileExport;
    v.sessions = st.sessions.len() as u32;
    if let Some(bytes) = st.manifest {
        check_manifest(&bytes, v);
    }
    Ok(())
}

/// 清单逐个文件核对：包里每个数据文件都要在清单里、字节数和 sha256 都对；清单里的每个文件包里都要有。
fn check_manifest(bytes: &[u8], v: &mut Verified) {
    let m: ExportManifest = match serde_json::from_slice(bytes) {
        Ok(m) => m,
        Err(e) => {
            v.problem(format!("清单解析不了：{e}"));
            v.manifest_ok = Some(false);
            return;
        }
    };
    let mut ok = true;
    if m.format != MANIFEST_FORMAT {
        v.problem(format!("清单格式不认识：{}", short(&m.format)));
        ok = false;
    }
    v.label = m.label.as_deref().map(short);
    v.created_at = Some(short(&m.created_at));
    let mut listed: BTreeMap<&str, &ManifestFile> = BTreeMap::new();
    for f in &m.files {
        if listed.insert(f.path.as_str(), f).is_some() {
            v.problem(format!("清单里同一个文件列了两次：{}", short(&f.path)));
            ok = false;
        }
    }
    let digests = std::mem::take(&mut v.digests);
    for (path, (size, sha)) in &digests {
        match listed.remove(path.as_str()) {
            None => {
                v.problem(format!("清单里没有这个文件：{}", short(path)));
                ok = false;
            }
            Some(f) if f.bytes != *size || !f.sha256.eq_ignore_ascii_case(sha) => {
                v.problem(format!("和清单对不上（大小或 sha256 不同）：{}", short(path)));
                ok = false;
            }
            Some(_) => {}
        }
    }
    v.digests = digests;
    for path in listed.keys() {
        v.problem(format!("清单里有、包里没有：{}", short(path)));
        ok = false;
    }
    v.manifest_ok = Some(ok);
}

// —— 电脑端方舟的 mo-ledger.jsonl ——

fn is_desktop_row(line: &[u8]) -> bool {
    matches!(
        serde_json::from_slice::<Value>(line),
        Ok(Value::Object(o)) if o.get("row_id").is_some_and(Value::is_u64) && o.get("type").is_some_and(Value::is_string) && o.contains_key("text")
    )
}

/// 开头这一段里每一条完整的非空行都是电脑端账本行（至少一条）。`complete` 为假时最后一行可能被截断，不算。
fn looks_like_desktop_ledger(head: &[u8], complete: bool) -> bool {
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    let mut lines: Vec<&[u8]> = head.split(|b| *b == b'\n').collect();
    if !complete {
        lines.pop();
    }
    let mut seen = 0usize;
    for line in lines {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        if !is_desktop_row(line) {
            return false;
        }
        seen += 1;
    }
    seen > 0
}

enum Row {
    Ok,
    Skip,
    Bad(&'static str),
}

/// 和 [`Ledger::import_legacy_jsonl`] 的取舍一致（先类型、再正文、再受众和场景）：类型不在八种里、正文为空的导入器跳过；
/// 受众、场景标签非法会让整个导入失败，这里先报出来。不是 JSON 对象的行导入器也是跳过，但这里按坏行算（见模块文档）。
fn check_row(raw: &str) -> Row {
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw) else {
        return Row::Bad("不是 JSON 对象");
    };
    let s = |k: &str| obj.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    if !s("type").is_some_and(|t| ledger::TYPES.contains(&t)) {
        return Row::Skip;
    }
    if s("text").or_else(|| s("概要")).or_else(|| s("summary")).is_none() {
        return Row::Skip;
    }
    if obj.get("audience").and_then(Value::as_str).is_some_and(|a| !crate::audience::is_valid_audience(a)) {
        return Row::Bad("受众标签非法");
    }
    if obj.get("scene").and_then(Value::as_str).is_some_and(|sc| !crate::audience::is_valid_scene(sc)) {
        return Row::Bad("场景标签非法");
    }
    Row::Ok
}

fn verify_jsonl(bytes: &[u8], name: &str, secrets: &[Secret<'_>], v: &mut Verified) {
    v.files = 1;
    v.bytes = bytes.len() as u64;
    if std::str::from_utf8(bytes).is_err() {
        v.problem("账本文件不是 UTF-8");
        return;
    }
    let converted = ledger::desktop_ark_to_legacy(bytes);
    {
        let Ok(text) = std::str::from_utf8(&converted) else {
            v.problem("账本文件不是 UTF-8");
            return;
        };
        // 和导入器一样按 \n 分行，行号从 1 起
        let mut lines: Vec<&str> = text.split('\n').collect();
        if text.ends_with('\n') {
            lines.pop();
        }
        for (i, raw) in lines.iter().enumerate() {
            if raw.trim().is_empty() {
                continue;
            }
            export::scan_line(name, i, raw, secrets, &mut v.blocked);
            match check_row(raw) {
                Row::Ok => v.ledger_rows += 1,
                Row::Skip => v.skipped_rows += 1,
                Row::Bad(why) => v.problem(format!("第 {} 行{why}", i + 1)),
            }
        }
    }
    if v.ledger_rows == 0 {
        v.problem("账本文件里没有可导入的行");
    }
    v.ledger_jsonl = Some(converted);
}

/// 认文件并校验（只读，一个字节都不写）。`secrets` 是已配置 key 的原文（比完由调用方清零）。
/// 只有读文件本身出错才返回 `Err`；文件内容的问题都在 `problems` / `blocked` 里。
pub fn verify(path: &Path, secrets: &[Secret<'_>]) -> io::Result<Verified> {
    let mut v = Verified::default();
    let size = fs::metadata(path)?.len();
    let mut head = Vec::new();
    File::open(path)?.take(HEAD_BYTES).read_to_end(&mut head)?;
    if head.is_empty() {
        v.problem("文件是空的");
    } else if head.len() >= 512 && is_tar_header(&head[..512]) {
        verify_tar(path, secrets, &mut v)?;
    } else if looks_like_desktop_ledger(&head, size <= HEAD_BYTES) {
        v.kind = Kind::DesktopLedgerJsonl;
        if size > MAX_JSONL_BYTES {
            v.problem(format!("账本文件超过上限 {} MiB", MAX_JSONL_BYTES >> 20));
        } else {
            let bytes = fs::read(path)?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "mo-ledger.jsonl".into());
            verify_jsonl(&bytes, &name, secrets, &mut v);
        }
    } else {
        v.problem("认不出这个文件：既不是本 App 导出的包，也不是电脑端方舟的 mo-ledger.jsonl");
    }
    Ok(v.finish())
}

/// 方舟 jsonl 预演：这个文件导没导过（按转换后字节的 sha256 比对已完成的导入批次），会导入多少行、跳过多少行。
pub fn desktop_preview(ledger: &Ledger, v: &Verified) -> (u64, u64) {
    let Some(bytes) = &v.ledger_jsonl else { return (0, 0) };
    let sha = ledger::sha256_hex(bytes);
    if ledger.batches().iter().any(|b| b.source_sha256 == sha && b.state == "done") {
        (0, 0)
    } else {
        (v.ledger_rows, v.skipped_rows)
    }
}

/// 方舟 jsonl 并进账本：一个导入批次，只追加；同一个文件第二次什么都不写（`already_migrated`）。
pub fn import_desktop(ledger: &mut Ledger, v: &Verified, source: &str, importer: &str) -> Result<ImportReport, LedgerError> {
    let bytes = v
        .ledger_jsonl
        .as_deref()
        .filter(|_| v.kind == Kind::DesktopLedgerJsonl && v.ok)
        .ok_or_else(|| LedgerError { code: "INVALID_INPUT", message: "只有校验通过的方舟账本文件才能导入".into() })?;
    ledger.import_legacy_jsonl(source, bytes, importer)
}

// —— 暂存 ——

/// 暂存区和完成标记里记的东西。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Marker {
    format: String,
    phase: String,
    /// 备份目录名（和数据根同级）。
    backup: String,
    label: Option<String>,
    created_at: Option<String>,
    staged_at: String,
    files: u32,
    bytes: u64,
    ledger_rows: u64,
}

fn root_name(root: &Path) -> Option<&str> {
    root.file_name()?.to_str()
}

/// 暂存区：数据根旁边的 `<数据根>.restore-pending`。数据根没有目录名（或不是 UTF-8）时为 `None`。
pub fn pending_dir(root: &Path) -> Option<PathBuf> {
    Some(root.with_file_name(format!("{}{PENDING_SUFFIX}", root_name(root)?)))
}

/// 标记里的备份名 → 路径。只收 `<数据根名>.before-restore-…` 这种同级目录名。
fn backup_from_name(root: &Path, name: &str) -> Option<PathBuf> {
    let base = root_name(root)?;
    let ok = name.starts_with(&format!("{base}{BACKUP_INFIX}")) && !name.contains(['/', '\\']) && !name.contains("..");
    ok.then(|| root.with_file_name(name))
}

/// 暂存好的还原。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staged {
    pub files: u32,
    pub bytes: u64,
    pub pending: PathBuf,
    /// 换根时旧数据要挪去的地方（真正换时这个名字被占了会加 `-1`、`-2`……）。
    pub backup: PathBuf,
}

fn no_name() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "数据根没有目录名（或不是 UTF-8），没法在旁边建暂存区")
}

fn remove_tree(p: &Path) -> io::Result<()> {
    match fs::remove_dir_all(p) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// 把校验通过的导出包解到暂存区，最后写完成标记。之前暂存的（不管完没完成）先清掉。
/// 解包时逐个文件再核一遍字节数和 sha256：校验之后文件被换掉就整个作废。出错时删掉暂存区（模拟被杀除外）。
pub fn stage(root: &Path, bundle: &Path, v: &Verified, now: chrono::DateTime<chrono::Local>) -> io::Result<Staged> {
    if v.kind != Kind::MobileExport || !v.ok {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "只有校验通过的导出包才能暂存"));
    }
    let pending = pending_dir(root).ok_or_else(no_name)?;
    let base = root_name(root).ok_or_else(no_name)?;
    let backup = root.with_file_name(format!("{base}{BACKUP_INFIX}{}", now.format("%Y%m%d-%H%M%S")));
    remove_tree(&pending)?;
    match extract(&pending, bundle, v, &backup, now) {
        Ok(()) => Ok(Staged { files: v.files, bytes: v.bytes, pending, backup }),
        Err(e) => {
            if !is_simulated_crash(&e) {
                let _ = fs::remove_dir_all(&pending);
            }
            Err(e)
        }
    }
}

fn extract(pending: &Path, bundle: &Path, v: &Verified, backup: &Path, now: chrono::DateTime<chrono::Local>) -> io::Result<()> {
    let changed = || bad("包在校验之后被改过，这次还原作废，请重新选择文件");
    fs::create_dir_all(pending)?;
    let mut tar = TarReader { r: BufReader::new(File::open(bundle)?) };
    let mut written = 0usize;
    while let Some(h) = tar.next()? {
        let rel = bundle_rel(&h.path).map_err(|_| changed())?;
        if h.kind != EntryKind::File || rel == MANIFEST_NAME {
            tar.skip(h.size)?;
            continue;
        }
        let Some((size, sha)) = v.digests.get(&rel) else { return Err(changed()) };
        if *size != h.size {
            return Err(changed());
        }
        let dst = crate::paths::resolve_inside(pending, &rel).map_err(|e| bad(e.to_string()))?;
        if let Some(dir) = dst.parent() {
            fs::create_dir_all(dir)?;
        }
        let mut file = OpenOptions::new().write(true).create_new(true).open(&dst)?;
        let got = tar.body(h.size, |body| {
            let mut hasher = Sha256::new();
            io::copy(body, &mut Tee { hasher: &mut hasher, out: &mut file })?;
            Ok(hex(&hasher.finalize()))
        })?;
        file.sync_all()?;
        if got != *sha {
            return Err(changed());
        }
        written += 1;
    }
    if written != v.digests.len() {
        return Err(changed());
    }
    // 包里的账本先只读打开一遍：链断了、CRC 不对，现在就作废，不要等换上去才发现账本只读
    let staged = Paths::existing(pending, pending);
    let reason = "还原前只读校验";
    let ledger = Ledger::open_read_only(&staged.ledger_dir(), &staged.import_batches(), reason)?;
    if let Some(r) = ledger.read_only().filter(|r| *r != reason) {
        return Err(bad(format!("包里的账本校验不过：{r}")));
    }
    hit("restore.before_marker")?;
    let marker = Marker {
        format: MARKER_FORMAT.into(),
        phase: PHASE_READY.into(),
        backup: backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        label: v.label.clone(),
        created_at: v.created_at.clone(),
        staged_at: now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        files: v.files,
        bytes: v.bytes,
        ledger_rows: ledger.len(),
    };
    write_marker(&pending.join(MARKER), &marker)?;
    sync_parent(pending);
    Ok(())
}

fn write_marker(path: &Path, m: &Marker) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(m).map_err(io::Error::other)?;
    bytes.push(b'\n');
    fsx::atomic_write(path, &bytes)
}

fn read_marker(path: &Path) -> io::Result<Marker> {
    let m: Marker = serde_json::from_slice(&fs::read(path)?).map_err(|e| bad(e.to_string()))?;
    if m.format != MARKER_FORMAT {
        return Err(bad(format!("标记格式不认识：{}", short(&m.format))));
    }
    Ok(m)
}

fn sync_parent(p: &Path) {
    if let Some(parent) = p.parent() {
        let _ = fsx::sync_dir(parent);
    }
}

// —— 换根 ——

/// 打开引擎时换根的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Swap {
    /// 换好了。`backup` 是旧数据现在的位置（标记坏了、备份找不到时为 `None`：本机设置没能拷回）；
    /// `resumed`：上次换到一半进程被杀，这次接着换完。
    Done { backup: Option<PathBuf>, resumed: bool, label: Option<String> },
    /// 旧根正被别的打开者占用（拿不到单写锁）：这次不换，暂存区原样留着，下次打开再换。
    Postponed,
    /// 出错，已经退回旧根，暂存区作废（用户手里的包还在，重新导入即可）。
    RolledBack { reason: String },
}

fn is_empty_or_missing(dir: &Path) -> io::Result<bool> {
    match fs::read_dir(dir) {
        Ok(mut rd) => Ok(rd.next().is_none()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// 名字被占了就加 `-1`、`-2`……
fn free_name(preferred: &Path) -> PathBuf {
    let base = preferred.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut p = preferred.to_path_buf();
    let mut n = 1;
    while fs::symlink_metadata(&p).is_ok() {
        p = preferred.with_file_name(format!("{base}-{n}"));
        n += 1;
    }
    p
}

/// 作废暂存区：先删标记（最要紧：没有标记就不会再被换上去），再删整个目录。都是尽力而为。
fn discard(pending: &Path) {
    let _ = fs::remove_file(pending.join(MARKER));
    if let Err(e) = fs::remove_dir_all(pending)
        && e.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("作废暂存区没删干净：{e}");
    }
}

fn copy_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    OpenOptions::new().write(true).open(to)?.sync_all()
}

/// 递归拷目录（只拷普通文件和目录；`config/` 里不会有符号链接，有也不跟）。
fn copy_tree(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for e in fs::read_dir(src)? {
        let e = e?;
        let t = e.file_type()?;
        let to = dst.join(e.file_name());
        if t.is_dir() {
            copy_tree(&e.path(), &to)?;
        } else if t.is_file() {
            copy_file(&e.path(), &to)?;
        }
    }
    fsx::sync_dir(dst)
}

/// ④⑤：把旧根里跟设备走的东西拷回新根，再删完成标记。可以重复执行（上次在这一步中途被杀，再来一遍）。
fn finish(root: &Path, backup: &Path) -> io::Result<()> {
    let dst = root.join(DEVICE_DIR);
    match fs::symlink_metadata(&dst) {
        // 只可能是上次在这一步中途被杀留下的半截拷贝（包里的 config/ 在校验时就拒了）
        Ok(m) if m.is_dir() => fs::remove_dir_all(&dst)?,
        Ok(_) => return Err(bad("新数据里有一个不是目录的 config")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let src = backup.join(DEVICE_DIR);
    if src.is_dir() {
        copy_tree(&src, &dst)?;
    }
    hit("restore.after_config")?;
    for name in DEVICE_FILES {
        let from = backup.join(name);
        if from.is_file() {
            copy_file(&from, &root.join(name))?;
        }
    }
    fsx::sync_dir(root)?;
    fs::remove_file(root.join(MARKER))?;
    let _ = fsx::sync_dir(root);
    Ok(())
}

/// 退回旧根。`new_in_root`：暂存区已经换进了数据根，要先挪回暂存区。退成了就作废暂存区；退不回去返回 `Err`。
fn rollback(root: &Path, pending: &Path, backup: &Path, new_in_root: bool, reason: String) -> io::Result<Option<Swap>> {
    if new_in_root && let Err(e) = fs::rename(root, pending) {
        return Err(io::Error::other(format!("{reason}；想退回原来的数据，但新数据挪不开（{e}）")));
    }
    if let Err(e) = fs::rename(backup, root) {
        return Err(io::Error::other(format!("{reason}；想退回原来的数据，但挪不回来（{e}）")));
    }
    sync_parent(root);
    discard(pending);
    Ok(Some(Swap::RolledBack { reason }))
}

fn finish_or_rollback(root: &Path, pending: &Path, backup: &Path, resumed: bool, label: Option<String>) -> io::Result<Option<Swap>> {
    match finish(root, backup) {
        Ok(()) => Ok(Some(Swap::Done { backup: Some(backup.to_path_buf()), resumed, label })),
        Err(e) if is_simulated_crash(&e) => Err(e),
        Err(e) => rollback(root, pending, backup, true, format!("拷回本机设置失败：{e}")),
    }
}

/// ④⑤之间被杀：标记已经跟着暂存区进了数据根，接着拷本机设置。
fn resume_in_root(root: &Path, pending: &Path, in_root: &Path) -> io::Result<Option<Swap>> {
    let marker = read_marker(in_root).ok();
    let backup = marker.as_ref().and_then(|m| backup_from_name(root, &m.backup)).filter(|b| b.is_dir());
    match backup {
        Some(b) => finish_or_rollback(root, pending, &b, true, marker.and_then(|m| m.label)),
        None => {
            // 标记坏了或者备份不见了：没法拷回本机设置，只删标记、照常打开（供应商要重新配）
            tracing::error!("还原标记损坏或备份不见了，本机设置没能拷回");
            fs::remove_file(in_root)?;
            Ok(Some(Swap::Done { backup: None, resumed: true, label: None }))
        }
    }
}

/// 打开引擎时调用，**在本引擎拿单写锁之前**（时机的论证见 soul-ffi 的 `ark.rs`）。没有待换的还原返回 `None`。
/// `now` 只写进锁文件（供显示）。
///
/// 返回 `Err` 只有两种情况：模拟被杀（failpoints），或者换到一半出错、又退不回去——这时数据都还在
/// （旧数据在备份名下，新数据在暂存区或数据根），标记也在，调用方应当让这次打开失败，下次打开会接着处理。
pub fn apply_pending(root: &Path, now: &str) -> io::Result<Option<Swap>> {
    let Some(pending) = pending_dir(root) else { return Ok(None) };
    let in_root = root.join(MARKER);
    if in_root.is_file() {
        return resume_in_root(root, &pending, &in_root);
    }
    let marker_path = pending.join(MARKER);
    if !marker_path.is_file() {
        // 没有待换的（暂存到一半的不算，下次 arkRestore 会先清掉）
        return Ok(None);
    }
    let mut marker = match read_marker(&marker_path) {
        Ok(m) => m,
        Err(e) => {
            discard(&pending);
            return Ok(Some(Swap::RolledBack { reason: format!("暂存区的完成标记坏了（{e}），这次还原作废") }));
        }
    };
    let Some(preferred) = backup_from_name(root, &marker.backup) else {
        discard(&pending);
        return Ok(Some(Swap::RolledBack { reason: "暂存区的完成标记里备份名不对，这次还原作废".into() }));
    };
    // ②③之间被杀：旧根已经挪成备份，暂存区还没挪进来（数据根这会儿不存在，或者是打开时刚建的空目录）
    if marker.phase == PHASE_SWAPPING && preferred.is_dir() && is_empty_or_missing(root)? {
        if root.exists() {
            fs::remove_dir(root)?;
        }
        if let Err(e) = fs::rename(&pending, root) {
            return rollback(root, &pending, &preferred, false, format!("暂存区换不进来：{e}"));
        }
        return finish_or_rollback(root, &pending, &preferred, true, marker.label);
    }
    // ① 头一次换（或者上次在挪走旧根之前被杀）：先确认旧根没有别的打开者
    let mut lock = match SingleWriterLock::acquire(&root.join(".lock"), "soul-restore", now) {
        Ok(l) => Some(l),
        Err(LockError::Busy) => return Ok(Some(Swap::Postponed)),
        Err(LockError::Io(e)) => {
            tracing::warn!("换根前拿单写锁出错，这次先不换：{e}");
            return Ok(Some(Swap::Postponed));
        }
    };
    // ② 标记里记下「开始换了」和真正用的备份名，再挪走旧根
    let backup = free_name(&preferred);
    marker.phase = PHASE_SWAPPING.into();
    marker.backup = backup.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Err(e) = write_marker(&marker_path, &marker) {
        if is_simulated_crash(&e) {
            return Err(e);
        }
        drop(lock.take());
        discard(&pending);
        return Ok(Some(Swap::RolledBack { reason: format!("写不了还原标记（{e}），这次还原作废") }));
    }
    hit("restore.before_move_old")?;
    if let Err(first) = fs::rename(root, &backup) {
        // 有的平台（Windows）目录里有打开着的文件（就是这把锁）就不让改名：放锁再试一次
        drop(lock.take());
        if let Err(e) = fs::rename(root, &backup) {
            discard(&pending);
            return Ok(Some(Swap::RolledBack { reason: format!("原来的数据挪不走（{first}；{e}），什么都没动") }));
        }
    }
    sync_parent(root);
    hit("restore.after_move_old")?;
    // ③ 暂存区换进来（完成标记跟着进数据根）
    if let Err(e) = fs::rename(&pending, root) {
        return rollback(root, &pending, &backup, false, format!("暂存区换不进来：{e}"));
    }
    sync_parent(root);
    hit("restore.after_move_new")?;
    // ④⑤ 拷回本机的 config/、install.json，删标记
    let out = finish_or_rollback(root, &pending, &backup, false, marker.label);
    drop(lock);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{AppendRequest, SeedInfo};
    use crate::session::SessionStore;

    fn world(dir: &Path) -> (Paths, Ledger) {
        let p = Paths::new(dir.join("agentsoul"), dir.join("cache")).unwrap();
        let mut ledger = Ledger::open(&p.ledger_dir(), &p.import_batches()).unwrap();
        let seed = SeedInfo { device_model: "t".into(), platform: "t".into(), android_api: 35, app_version: "0".into() };
        crate::ops::ensure(&p, &mut ledger, &seed, "0", "t").unwrap();
        (p, ledger)
    }

    /// 电脑端方舟的一行（SQLite `SELECT *` 的列名）。
    fn desktop_row(row: u64, ty: &str, text: &str, by_user: u8) -> String {
        format!(
            r#"{{"row_id":{row},"t":"2026-01-0{row}T10:00:00+08:00","type":"{ty}","text":"{text}","by":"aaaaaaaa","actor_session":"aaaaaaaa-1111-4111-8111-111111111111","ref":null,"feel":null,"by_user":{by_user},"legacy_line":null,"legacy_raw":null,"import_batch_id":null}}"#
        )
    }

    /// 转换只动人签行：在 `{` 后面插 `"byUser":true,`，别的字节一个不动；去 BOM；结果确定。
    #[test]
    fn desktop_conversion_is_minimal_and_deterministic() {
        let plain = format!("{}\n\n{}\n", desktop_row(1, "fact", "甲", 0), desktop_row(2, "fact", "乙", 1));
        let out = ledger::desktop_ark_to_legacy(plain.as_bytes());
        let text = String::from_utf8(out.clone()).unwrap();
        let lines: Vec<&str> = text.split('\n').collect();
        assert_eq!(lines[0], desktop_row(1, "fact", "甲", 0), "非人签行原样");
        assert_eq!(lines[1], "", "空行原样");
        assert_eq!(lines[2], format!("{{\"byUser\":true,{}", &desktop_row(2, "fact", "乙", 1)[1..]));
        assert!(text.ends_with('\n'));
        assert_eq!(ledger::desktop_ark_to_legacy(plain.as_bytes()), out, "转两次一样");
        let bom = [b"\xEF\xBB\xBF".as_slice(), plain.as_bytes()].concat();
        assert_eq!(ledger::desktop_ark_to_legacy(&bom), out, "BOM 去掉");
        // 已经有 byUser 的不重复插
        let already = r#"{"byUser":false,"by_user":1,"type":"fact","text":"x"}"#;
        assert_eq!(ledger::desktop_ark_to_legacy(already.as_bytes()), already.as_bytes());
    }

    /// 方舟 jsonl：认得出、能导入，人签带过来，导入两次第二次什么都不写，导入的 lead 不算当前主导。
    #[test]
    fn desktop_jsonl_imports_once() {
        let d = tempfile::tempdir().unwrap();
        let (p, mut ledger) = world(d.path());
        let rows = [desktop_row(1, "lead", "第 3 代主导", 0), desktop_row(2, "promise", "答应的事", 0), desktop_row(3, "fact", "人确认过", 1), desktop_row(4, "nope", "类型不对", 0)];
        let file = d.path().join("mo-ledger.jsonl");
        fs::write(&file, rows.join("\n") + "\n").unwrap();
        let v = verify(&file, &[]).unwrap();
        assert_eq!((v.kind, v.ok, v.ledger_rows, v.skipped_rows, v.manifest_ok), (Kind::DesktopLedgerJsonl, true, 3, 1, None), "{:?}", v.problems);
        assert_eq!(desktop_preview(&ledger, &v), (3, 1));
        let before = ledger.len();
        let r = import_desktop(&mut ledger, &v, "ark:mo-ledger.jsonl", "test").unwrap();
        assert_eq!((r.already_migrated, r.rows_imported, r.skipped.len()), (false, 3, 1));
        assert_eq!(ledger.len(), before + 3);
        let signed = ledger.entries().iter().find(|e| e.text == "人确认过").unwrap();
        assert!(signed.by_user && !signed.is_local());
        assert!(signed.legacy_raw.as_deref().unwrap().contains("\"row_id\":3"), "原行整行留着");
        assert!(ledger.current_lead().is_none(), "导入的 lead 不算当前主导");
        let snap = crate::authority::list_files(p.root()).unwrap();
        let bytes: Vec<Vec<u8>> = snap.iter().map(|f| fs::read(p.root().join(f)).unwrap()).collect();
        assert_eq!(desktop_preview(&ledger, &v), (0, 0));
        let again = import_desktop(&mut ledger, &v, "ark:mo-ledger.jsonl", "test").unwrap();
        assert!(again.already_migrated);
        assert_eq!(ledger.len(), before + 3);
        let after: Vec<Vec<u8>> = snap.iter().map(|f| fs::read(p.root().join(f)).unwrap()).collect();
        assert_eq!(bytes, after, "第二次一个字节都不写");
        // 本机写一条 lead 后，它才是当前主导
        ledger
            .append(AppendRequest {
                entry_type: "lead".into(),
                text: "第 1 代".into(),
                reference: Some("墨:1".into()),
                session_id: Some("22222222-2222-4222-8222-222222222222".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(ledger.current_lead().map(|e| e.text.as_str()), Some("第 1 代"));
    }

    /// 按内容认，不看扩展名：开头每一行都得是电脑端账本行，夹着坏行就认不出；开头认出来了、后面才有坏行的，
    /// 认作方舟 jsonl 但不准还原。
    #[test]
    fn desktop_jsonl_bad_line_and_unknown() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.zip");
        fs::write(&file, format!("{}\n{{坏的\n", desktop_row(1, "fact", "甲", 0))).unwrap();
        assert_eq!(verify(&file, &[]).unwrap().kind, Kind::Unknown);
        // 开头 64 KiB 以内都是好行，坏行在后面
        let mut text = String::new();
        let mut n = 0;
        while text.len() as u64 <= HEAD_BYTES {
            n += 1;
            text.push_str(&desktop_row(n, "fact", "填充", 0));
            text.push('\n');
        }
        text.push_str("{坏的\n");
        fs::write(&file, &text).unwrap();
        let v = verify(&file, &[]).unwrap();
        assert_eq!((v.kind, v.ok, v.ledger_rows), (Kind::DesktopLedgerJsonl, false, n));
        assert!(v.problems.iter().any(|p| p.contains(&format!("第 {} 行", n + 1))), "{:?}", v.problems);
        let other = d.path().join("b.jsonl");
        fs::write(&other, "{\"hello\":1}\n").unwrap();
        let v = verify(&other, &[]).unwrap();
        assert_eq!((v.kind, v.ok), (Kind::Unknown, false));
    }

    fn staged_world(d: &Path) -> (Paths, PathBuf) {
        // 源：一个会话，导出成包
        let src = d.join("src");
        let (sp, _l) = world(&src);
        SessionStore::new(sp.clone()).create(Some("源会话")).unwrap();
        let tar = export::export(&sp, &[], chrono::Local::now()).unwrap().path.unwrap();
        // 目标：本机自己的 config/ 和一个会话
        let (p, _l) = world(&d.join("dst"));
        fs::create_dir_all(p.config()).unwrap();
        fs::write(p.config().join("providers.json"), "本机的供应商").unwrap();
        SessionStore::new(p.clone()).create(Some("本机会话")).unwrap();
        let v = verify(&tar, &[]).unwrap();
        assert!(v.ok && v.manifest_ok == Some(true), "{:?}", v.problems);
        stage(p.root(), &tar, &v, chrono::Local::now()).unwrap();
        (p, tar)
    }

    fn titles(p: &Paths) -> Vec<String> {
        SessionStore::new(p.clone()).list().unwrap().into_iter().filter_map(|m| m.title).collect()
    }

    /// 完整走一遍：暂存 → 换根；本机 config/ 拷回，旧根在备份里，标记和暂存区都不见了。
    #[test]
    fn stage_then_swap() {
        let d = tempfile::tempdir().unwrap();
        let (p, _tar) = staged_world(d.path());
        let pending = pending_dir(p.root()).unwrap();
        assert!(pending.join(MARKER).is_file());
        let Some(Swap::Done { backup: Some(backup), resumed: false, .. }) = apply_pending(p.root(), "t").unwrap() else { panic!("应换好") };
        assert_eq!(titles(&p), ["源会话"]);
        assert_eq!(fs::read_to_string(p.config().join("providers.json")).unwrap(), "本机的供应商");
        assert!(backup.join("sessions").is_dir() && !pending.exists() && !p.root().join(MARKER).exists());
        assert_eq!(apply_pending(p.root(), "t").unwrap(), None, "换完就没有待换的了");
    }

    /// 换根中途被杀（每一步都试一遍）：下次打开接着往前换完，结果和一次换成一样。
    #[cfg(feature = "failpoints")]
    #[test]
    fn swap_resumes_after_crash() {
        use crate::fsx::failpoint;
        for step in ["restore.before_move_old", "restore.after_move_old", "restore.after_move_new", "restore.after_config"] {
            let d = tempfile::tempdir().unwrap();
            let (p, _tar) = staged_world(d.path());
            failpoint::arm(step);
            let err = apply_pending(p.root(), "t").unwrap_err();
            failpoint::disarm();
            assert!(failpoint::is_simulated_crash(&err), "{step}: {err}");
            // 重新打开：Paths::new 会把不存在的数据根建成空目录
            let p = Paths::new(p.root(), p.cache()).unwrap();
            let Some(Swap::Done { backup: Some(backup), .. }) = apply_pending(p.root(), "t").unwrap() else { panic!("{step}: 应接着换完") };
            assert_eq!(titles(&p), ["源会话"], "{step}");
            assert_eq!(fs::read_to_string(p.config().join("providers.json")).unwrap(), "本机的供应商", "{step}");
            assert!(backup.join("config").is_dir(), "{step}");
            assert!(!p.root().join(MARKER).exists() && !pending_dir(p.root()).unwrap().exists(), "{step}");
        }
        // 暂存时在写标记之前被杀：没有标记就不换，旧根原样
        let d = tempfile::tempdir().unwrap();
        let (sp, _l) = world(&d.path().join("src"));
        let tar = export::export(&sp, &[], chrono::Local::now()).unwrap().path.unwrap();
        let (p, _l) = world(&d.path().join("dst"));
        let v = verify(&tar, &[]).unwrap();
        failpoint::arm("restore.before_marker");
        assert!(failpoint::is_simulated_crash(&stage(p.root(), &tar, &v, chrono::Local::now()).unwrap_err()));
        failpoint::disarm();
        assert_eq!(apply_pending(p.root(), "t").unwrap(), None);
    }

    /// 包里的路径规则。
    #[test]
    fn bundle_paths() {
        assert_eq!(bundle_rel("agentsoul/soul/a.md").unwrap(), "soul/a.md");
        assert_eq!(bundle_rel("agentsoul/").unwrap(), "");
        for bad in ["/agentsoul/x", "agentsoul/../x", "agentsoul/./x", "agentsoul//x", "C:/x", "agentsoul\\x", "other/x"] {
            assert!(bundle_rel(bad).is_err(), "应拒绝：{bad}");
        }
        assert!(check_whitelisted("config/providers.json").is_err());
        assert!(check_whitelisted("soul").is_err());
        assert!(check_whitelisted("hub/a.md.tmp-1-2").is_err());
        assert!(check_whitelisted("sessions/s_1/frames.jsonl").is_ok());
    }
}
