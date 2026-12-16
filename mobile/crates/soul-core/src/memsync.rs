//! 记忆同步 `agent-soul-memsync/v1`（`MEMSYNC-PROTOCOL.md`，契约 `UI-CONTRACT.md` §1.15）。
//!
//! 这里放两端共用的「纸面」部分：
//! - 实例 ID：`<数据根>/config/instance.json`，32 位小写十六进制，第一次用到时生成、之后不改；
//!   `config/` 整个不进导出包（`export::WHITELIST`），所以还原到别的机器上不会冒充原实例；
//! - 一页的格式（[`SyncPage`]）、`canonical` 与 `hash`、首行指纹；
//! - 本地状态 `config/memsync.json`（模式、按电脑实例 ID 分的拉取游标、首行指纹、电脑名、累计数）；
//! - 来源标签：导入行显示成「来自 <电脑名>」、原始门牌 `墨@<电脑名>:<row>`。
//!
//! 账本这一侧的导出页 / 导入页在 `ledger/sync.rs`（[`crate::ledger::Ledger::export_sync_page`]、
//! [`crate::ledger::Ledger::import_sync_page`]）。

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fsx::atomic_write;
use crate::ledger::sha256_hex;
use crate::paths::Paths;

/// 页格式名。
pub const FORMAT: &str = "agent-soul-memsync/v1";
/// 导入批次的 `importer`。
pub const IMPORTER: &str = "memsync/1";
/// 导入批次 `source_path` 的前缀：`sync:<对端实例 ID>#<对端首行指纹前 12 位>`（见 [`source_path`]）。
pub const SOURCE_PREFIX: &str = "sync:";
/// `source_path` 里纪元取首行指纹的前几位。
pub const EPOCH_HEX: usize = 12;
/// 只交换这四类条目。
pub const SYNC_TYPES: [&str; 4] = ["fact", "gain", "loss", "shelved"];
/// 受众白名单。
pub const SYNC_AUDIENCES: [&str; 3] = ["self", "owner", "public"];
/// 场景白名单。
pub const SYNC_SCENES: [&str; 2] = ["direct", "system"];
/// 一页默认扫描多少行。
pub const LIMIT_DEFAULT: usize = 200;
/// 一页最多扫描多少行。
pub const LIMIT_MAX: usize = 500;
/// 序列化后的整页上限（电脑端手机通道的请求体上限是 64 KB）。
pub const PAGE_MAX_BYTES: usize = 48 * 1024;
/// 本机在页头里的 `origin.kind`。
pub const KIND_MOBILE: &str = "mobile";

fn lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// 32 位小写十六进制。
pub fn is_instance_id(s: &str) -> bool {
    lower_hex(s, 32)
}

/// 首行指纹：64 位小写十六进制（空串另算，表示对端账本是空的）。
pub fn is_row_hash(s: &str) -> bool {
    lower_hex(s, 64)
}

/// 导入批次的来源：`sync:<对端实例 ID>#<对端首行指纹前 12 位>`。
///
/// 带上纪元，是因为对端从备份还原账本后实例 ID 不变、首行指纹会变：只按 (实例 ID, 行号) 去重的话，
/// 重置之后「行号相同、内容不同」的行会被误判为 DUP，`墨:<k>` 也会改写到旧纪元的行上。
/// 首行指纹是空串（对端账本为空）时没有纪元可带，就是 `sync:<实例 ID>`——这种页里没有行，不会落成批次。
pub fn source_path(instance_id: &str, first_row_hash: &str) -> String {
    let epoch: String = first_row_hash.chars().take(EPOCH_HEX).collect();
    if epoch.is_empty() { format!("{SOURCE_PREFIX}{instance_id}") } else { format!("{SOURCE_PREFIX}{instance_id}#{epoch}") }
}

/// 从导入批次的 `source_path` 取对端实例 ID：去掉 `sync:` 前缀和 `#纪元` 后缀。不是同步来源返回 `None`。
pub fn source_instance(source_path: &str) -> Option<&str> {
    let rest = source_path.strip_prefix(SOURCE_PREFIX)?;
    Some(rest.split_once('#').map_or(rest, |(id, _)| id))
}

// —— 实例 ID ——

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceFile {
    pub instance_id: String,
    pub created_at: String,
}

pub fn instance_path(paths: &Paths) -> PathBuf {
    paths.config().join("instance.json")
}

/// 读本机实例 ID（不写盘）。没有或不合法返回 `None`。
pub fn read_instance_id(paths: &Paths) -> Option<String> {
    let bytes = std::fs::read(instance_path(paths)).ok()?;
    let f: InstanceFile = serde_json::from_slice(&bytes).ok()?;
    is_instance_id(&f.instance_id).then_some(f.instance_id)
}

/// 新的随机实例 ID（不落盘）。整体只读又还没生成过实例 ID 时，预演用它当临时的页头（不发送、不记下）。
pub fn ephemeral_instance_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// 取本机实例 ID，没有就生成一个（随机 128 位，原子写）。只在可写时调用：整体只读时用 [`read_instance_id`]，
/// 取不到就是还没生成过，调用方按「暂无」处理，不在只读状态下落盘。
/// 文件坏了先另存一份 `instance.json.corrupt-<毫秒>` 再重新生成，不静默覆盖。
pub fn ensure_instance_id(paths: &Paths, now: &str) -> io::Result<String> {
    if let Some(id) = read_instance_id(paths) {
        return Ok(id);
    }
    let path = instance_path(paths);
    if path.exists() {
        let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
        std::fs::copy(&path, paths.config().join(format!("instance.json.corrupt-{ms}")))?;
    }
    let id = ephemeral_instance_id();
    let f = InstanceFile { instance_id: id.clone(), created_at: now.to_string() };
    let mut bytes = serde_json::to_vec_pretty(&f).map_err(io::Error::other)?;
    bytes.push(b'\n');
    std::fs::create_dir_all(paths.config())?;
    atomic_write(&path, &bytes)?;
    Ok(id)
}

// —— 一页的格式 ——

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncOrigin {
    pub instance_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub first_row_hash: String,
}

fn default_audience() -> String {
    crate::audience::DEFAULT_AUDIENCE.into()
}

fn default_scene() -> String {
    crate::audience::DEFAULT_SCENE.into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRow {
    /// 发送方的 row_id（原始门牌 `墨:<row>`）。
    pub row: u64,
    pub t: String,
    #[serde(rename = "type")]
    pub entry_type: String,
    pub text: String,
    #[serde(rename = "ref", default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub feel: Option<String>,
    /// 发送方的写入者短 id，可以为空。
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default = "default_audience")]
    pub audience: String,
    #[serde(default = "default_scene")]
    pub scene: String,
    pub hash: String,
}

/// `canonical`：键按字母序、不带空格，只含这七个键；`feel` / `ref` 为空写 `null`。
#[derive(Serialize)]
struct Canonical<'a> {
    audience: &'a str,
    feel: Option<&'a str>,
    #[serde(rename = "ref")]
    reference: Option<&'a str>,
    scene: &'a str,
    t: &'a str,
    text: &'a str,
    #[serde(rename = "type")]
    entry_type: &'a str,
}

/// 导入行的 `legacy_raw`：canonical 再加上 `by` 和 `hash`（仍按字母序）。
#[derive(Serialize)]
struct LegacyRaw<'a> {
    audience: &'a str,
    by: Option<&'a str>,
    feel: Option<&'a str>,
    hash: &'a str,
    #[serde(rename = "ref")]
    reference: Option<&'a str>,
    scene: &'a str,
    t: &'a str,
    text: &'a str,
    #[serde(rename = "type")]
    entry_type: &'a str,
}

impl SyncRow {
    pub fn canonical(&self) -> String {
        serde_json::to_string(&Canonical {
            audience: &self.audience,
            feel: self.feel.as_deref(),
            reference: self.reference.as_deref(),
            scene: &self.scene,
            t: &self.t,
            text: &self.text,
            entry_type: &self.entry_type,
        })
        .expect("可序列化")
    }

    /// `sha256(canonical)` 的十六进制。
    pub fn computed_hash(&self) -> String {
        sha256_hex(self.canonical().as_bytes())
    }

    pub fn legacy_raw(&self) -> String {
        serde_json::to_string(&LegacyRaw {
            audience: &self.audience,
            by: self.by.as_deref(),
            feel: self.feel.as_deref(),
            hash: &self.hash,
            reference: self.reference.as_deref(),
            scene: &self.scene,
            t: &self.t,
            text: &self.text,
            entry_type: &self.entry_type,
        })
        .expect("可序列化")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSkip {
    pub row: u64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPage {
    pub format: String,
    pub origin: SyncOrigin,
    pub after: u64,
    pub next: u64,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub rows: Vec<SyncRow>,
    #[serde(default)]
    pub skipped: Vec<SyncSkip>,
    #[serde(default)]
    pub filtered: u64,
}

/// 接收方处理完一页的结果（也是电脑端 `POST /api/memory/import` 的响应形状）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncImportReport {
    pub ok: bool,
    pub imported: u64,
    #[serde(default)]
    pub skipped: Vec<SyncSkip>,
    /// 这一页最大的 row；页里一行都没有时取页的 `next`（接收方据此续传不会倒退）。
    pub last_row: u64,
    #[serde(default)]
    pub replayed: bool,
}

/// 首行指纹：`sha256(t + "\n" + type + "\n" + text)` 的十六进制。
pub fn first_row_hash(t: &str, entry_type: &str, text: &str) -> String {
    sha256_hex(format!("{t}\n{entry_type}\n{text}").as_bytes())
}

/// 纪元有没有变：只有记下的指纹**非空**、且和这次的不同才算变（这次是空串也算：对端账本被清空了）。
/// 记下的为空或缺失时不算变——对端账本原来是空的，写了第一条之后指纹必然变化，那不是重装。
pub fn epoch_changed(recorded: Option<&str>, current: &str) -> bool {
    recorded.is_some_and(|r| !r.is_empty() && r != current)
}

/// 钉住纪元：记下的为空或缺失、这次非空，才记下这次的；这次是空串就不记（保持空 / 缺失）。
pub fn pin_epoch(recorded: &mut Option<String>, current: &str) {
    if recorded.as_deref().is_none_or(str::is_empty) && !current.is_empty() {
        *recorded = Some(current.to_string());
    }
}

// —— 本地状态 `config/memsync.json` ——

/// 某一台电脑（按它的实例 ID 分）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerState {
    /// 拉取游标：电脑端的 row。`None` 表示从头拉。只属于 `first_row_hash` 记下的那个纪元：纪元一变就报
    /// `MEMSYNC_ORIGIN_CHANGED`，重置时和指纹一起清掉，从 0 重新扫（重复的行由 DUP_CONTENT 兜住）。
    pub pull_after: Option<u64>,
    /// 第一次见到的首行指纹；之后对不上就报 `MEMSYNC_ORIGIN_CHANGED`。
    pub first_row_hash: Option<String>,
    /// 电脑名（`origin.label`），召回和账本页显示「来自 <电脑名>」。重置后也保留，老的导入行照样能标出来源。
    pub label: Option<String>,
    pub last_seen_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MemsyncState {
    /// `off` / `pull` / `push` / `both`；其余一律当 `off`。
    pub mode: String,
    /// 当前对齐的那台电脑（拉取过的）。换了实例 ID 就报 `MEMSYNC_ORIGIN_CHANGED`。
    pub peer: Option<String>,
    pub peers: BTreeMap<String, PeerState>,
    pub pulled_total: u64,
    pub pushed_total: u64,
    pub last_run_at: Option<String>,
    pub last_error: Option<String>,
}

impl MemsyncState {
    /// 规范化的模式。
    pub fn mode(&self) -> &'static str {
        match self.mode.as_str() {
            "pull" => "pull",
            "push" => "push",
            "both" => "both",
            _ => "off",
        }
    }

    /// 来源的显示名：记下的电脑名；没有就是 `sync:<实例 ID 前 8 位>`。
    pub fn peer_name(&self, instance_id: &str) -> String {
        self.peers
            .get(instance_id)
            .and_then(|p| p.label.as_deref())
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{SOURCE_PREFIX}{}", instance_id.chars().take(8).collect::<String>()))
    }

    /// 清掉记下的电脑实例 ID、首行指纹和拉取游标（电脑名保留）。
    pub fn reset_peer(&mut self) {
        self.peer = None;
        for p in self.peers.values_mut() {
            p.pull_after = None;
            p.first_row_hash = None;
        }
    }
}

pub fn state_path(paths: &Paths) -> PathBuf {
    paths.config().join("memsync.json")
}

/// 读 `config/memsync.json`；没有或坏了当作默认（模式 off）。
pub fn load_state(paths: &Paths) -> MemsyncState {
    std::fs::read(state_path(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// 原子写 `config/memsync.json`。
pub fn save_state(paths: &Paths, s: &MemsyncState) -> io::Result<()> {
    let mut bytes = serde_json::to_vec_pretty(s).map_err(io::Error::other)?;
    bytes.push(b'\n');
    std::fs::create_dir_all(paths.config())?;
    atomic_write(&state_path(paths), &bytes)
}

/// 「来自 <电脑名>」。
pub fn origin_text(name: &str) -> String {
    format!("来自 {name}")
}

/// 原始门牌 `墨@<电脑名>:<row>`。
pub fn origin_ptr(name: &str, row: u64) -> String {
    format!("墨@{name}:{row}")
}

// —— v4.3 定时静默单向上行同步（以电脑端记忆为主） ——

/// 静默自动上行同步结果状态码（供 Rust Core、FFI 19 与 Android WorkManager 共用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoPushStatus {
    /// 成功上行推送了新增条目到电脑主库。
    Pushed,
    /// 本机账本无新增可同步条目，快速短路返回。
    NoChanges,
    /// 电脑端返回纪元变更（MEMSYNC_DESKTOP_EPOCH / MEMSYNC_ORIGIN_CHANGED），已安全停手绝不强推。
    EpochChanged,
    /// 电脑端未开启接收手机上行（accept 不含 push）。
    DesktopDisabled,
    /// 当前离线或无法连通电脑（不影响手机独立运行）。
    Offline,
    /// 本机只读状态，不写游标与实例 ID。
    ReadOnly,
}

impl AutoPushStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pushed => "pushed",
            Self::NoChanges => "no_changes",
            Self::EpochChanged => "epoch_changed",
            Self::DesktopDisabled => "desktop_disabled",
            Self::Offline => "offline",
            Self::ReadOnly => "readonly",
        }
    }
}

/// 定时自动上行同步的返回摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoPushResult {
    pub status: AutoPushStatus,
    pub pushed: u64,
    pub skipped: u64,
    pub pending_more: bool,
    pub last_row: u64,
    pub detail: Option<String>,
}

/// 电脑端 `/api/memory/status` 的精简摘要（供 `auto_push_to_desktop` 判定上行起点与权限）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopPushTarget {
    pub instance_id: String,
    pub accept_push: bool,
    pub received_last_row: u64,
}

/// 单页上行时的错误分类（隔离网络实现，让 `soul-core` 零网络依赖即可完整单测）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoPushTransportError {
    EpochChanged(String),
    DesktopDisabled(String),
    Offline(String),
    Other(String),
}

/// v4.3 静默单向上行同步（**以电脑端记忆为主，只做 push，绝不从电脑全量 pull 覆盖手机**）：
///
/// 1. 问电脑端 `/api/memory/status` 拿到 `received.lastRow` 与是否允许 `push`；
/// 2. 逐页从本机账本导出增量页（自动脱敏 + 跳过导入行防回声）；
/// 3. **无待上行新增条目时快速短路返回 `AutoPushStatus::NoChanges`**（不发 `POST /api/memory/import`）；
/// 4. 如遇 `MEMSYNC_DESKTOP_EPOCH` / `MEMSYNC_ORIGIN_CHANGED`，立刻安全停手返回 `AutoPushStatus::EpochChanged`，绝不强推；
/// 5. 离线/网络失败安全返回 `AutoPushStatus::Offline`，不报错打断手机独立运行。
pub async fn auto_push_to_desktop<FStatus, FutStatus, FImport, FutImport>(
    ledger: &crate::ledger::Ledger,
    origin: &SyncOrigin,
    secrets: &[&str],
    max_pages: usize,
    fetch_status: FStatus,
    post_import: FImport,
) -> AutoPushResult
where
    FStatus: FnOnce() -> FutStatus,
    FutStatus: std::future::Future<Output = Result<DesktopPushTarget, AutoPushTransportError>>,
    FImport: Fn(Vec<u8>) -> FutImport,
    FutImport: std::future::Future<Output = Result<SyncImportReport, AutoPushTransportError>>,
{
    let target = match fetch_status().await {
        Ok(t) => t,
        Err(AutoPushTransportError::EpochChanged(d)) => {
            return AutoPushResult { status: AutoPushStatus::EpochChanged, pushed: 0, skipped: 0, pending_more: false, last_row: 0, detail: Some(d) };
        }
        Err(AutoPushTransportError::DesktopDisabled(d)) => {
            return AutoPushResult { status: AutoPushStatus::DesktopDisabled, pushed: 0, skipped: 0, pending_more: false, last_row: 0, detail: Some(d) };
        }
        Err(AutoPushTransportError::Offline(d)) | Err(AutoPushTransportError::Other(d)) => {
            return AutoPushResult { status: AutoPushStatus::Offline, pushed: 0, skipped: 0, pending_more: false, last_row: 0, detail: Some(d) };
        }
    };

    if !target.accept_push {
        return AutoPushResult {
            status: AutoPushStatus::DesktopDisabled,
            pushed: 0,
            skipped: 0,
            pending_more: false,
            last_row: target.received_last_row,
            detail: Some("电脑端未开启接收手机上行（accept 需为 push 或 both）".into()),
        };
    }

    let limit_pages = max_pages.clamp(1, 50);
    let mut after = target.received_last_row;
    let mut pushed = 0u64;
    let mut skipped = 0u64;
    let mut posted_pages = 0usize;
    let mut pending_more = false;

    while posted_pages < limit_pages {
        let page = ledger.export_sync_page(after, LIMIT_DEFAULT, PAGE_MAX_BYTES, secrets, origin);
        skipped = skipped.saturating_add(page.skipped.len() as u64);
        if !page.rows.is_empty() {
            let body = match serde_json::to_vec(&page) {
                Ok(b) => b,
                Err(e) => {
                    return AutoPushResult {
                        status: AutoPushStatus::Offline,
                        pushed,
                        skipped,
                        pending_more: true,
                        last_row: after,
                        detail: Some(format!("序列化同步页失败：{e}")),
                    };
                }
            };
            match post_import(body).await {
                Ok(rep) => {
                    pushed = pushed.saturating_add(rep.imported);
                    skipped = skipped.saturating_add(rep.skipped.len() as u64);
                    after = rep.last_row.max(page.next);
                    posted_pages += 1;
                }
                Err(AutoPushTransportError::EpochChanged(d)) => {
                    return AutoPushResult {
                        status: AutoPushStatus::EpochChanged,
                        pushed,
                        skipped,
                        pending_more: true,
                        last_row: after,
                        detail: Some(d),
                    };
                }
                Err(AutoPushTransportError::DesktopDisabled(d)) => {
                    return AutoPushResult {
                        status: AutoPushStatus::DesktopDisabled,
                        pushed,
                        skipped,
                        pending_more: true,
                        last_row: after,
                        detail: Some(d),
                    };
                }
                Err(AutoPushTransportError::Offline(d)) | Err(AutoPushTransportError::Other(d)) => {
                    return AutoPushResult {
                        status: AutoPushStatus::Offline,
                        pushed,
                        skipped,
                        pending_more: true,
                        last_row: after,
                        detail: Some(d),
                    };
                }
            }
        } else {
            after = page.next;
        }
        if !page.has_more {
            pending_more = false;
            break;
        }
        pending_more = true;
    }

    if posted_pages == 0 && pushed == 0 {
        AutoPushResult {
            status: AutoPushStatus::NoChanges,
            pushed: 0,
            skipped,
            pending_more,
            last_row: after,
            detail: None,
        }
    } else {
        AutoPushResult {
            status: AutoPushStatus::Pushed,
            pushed,
            skipped,
            pending_more,
            last_row: after,
            detail: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, Paths) {
        let d = tempfile::tempdir().unwrap();
        let p = Paths::new(d.path().join("data"), d.path().join("cache")).unwrap();
        (d, p)
    }

    /// 实例 ID：32 位小写十六进制，首次生成、之后不变；坏文件另存副本再重新生成。
    #[test]
    fn instance_id_is_stable_and_well_formed() {
        let (_d, p) = paths();
        assert_eq!(read_instance_id(&p), None, "只读路径不生成");
        assert!(!instance_path(&p).exists());
        let a = ensure_instance_id(&p, "t1").unwrap();
        assert!(is_instance_id(&a), "{a}");
        assert_eq!(ensure_instance_id(&p, "t2").unwrap(), a, "之后不再改");
        assert_eq!(read_instance_id(&p).as_deref(), Some(a.as_str()));
        let f: InstanceFile = serde_json::from_slice(&std::fs::read(instance_path(&p)).unwrap()).unwrap();
        assert_eq!(f.created_at, "t1");
        std::fs::write(instance_path(&p), b"{ broken").unwrap();
        let b = ensure_instance_id(&p, "t3").unwrap();
        assert!(is_instance_id(&b) && b != a);
        let kept = std::fs::read_dir(p.config()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("instance.json.corrupt-")).count();
        assert_eq!(kept, 1);
        let base = "abcdef".repeat(5);
        assert!(is_instance_id(&format!("{base}12")));
        for bad in [String::new(), format!("{}12", base.to_uppercase()), format!("{base}1"), format!("g{base}1")] {
            assert!(!is_instance_id(&bad), "{bad}");
        }
    }

    /// canonical 的键序、空值写 null、不带空格；hash 可复算。
    #[test]
    fn canonical_and_hash() {
        let r = SyncRow {
            row: 3,
            t: "2026-12-10T10:00:00+08:00".into(),
            entry_type: "fact".into(),
            text: "说\"好\"".into(),
            reference: None,
            feel: None,
            by: Some("1a2b3c4d".into()),
            audience: "self".into(),
            scene: "direct".into(),
            hash: String::new(),
        };
        assert_eq!(
            r.canonical(),
            r#"{"audience":"self","feel":null,"ref":null,"scene":"direct","t":"2026-12-10T10:00:00+08:00","text":"说\"好\"","type":"fact"}"#
        );
        assert_eq!(r.computed_hash(), sha256_hex(r.canonical().as_bytes()));
        assert_eq!(r.computed_hash().len(), 64);
        let raw: serde_json::Value = serde_json::from_str(&r.legacy_raw()).unwrap();
        assert_eq!(raw["by"], "1a2b3c4d");
        assert!(raw.get("hash").is_some() && raw.get("row").is_none());
        assert_eq!(first_row_hash("t", "fact", "x"), sha256_hex(b"t\nfact\nx"));
    }

    /// source_path 带纪元；解析来源时去掉 `#纪元`，老格式（没有后缀）也认。
    #[test]
    fn source_path_carries_epoch() {
        let (id, h) = ("d".repeat(32), first_row_hash("t", "fact", "x"));
        let sp = source_path(&id, &h);
        assert_eq!(sp, format!("sync:{id}#{}", &h[..12]));
        assert_eq!(source_instance(&sp), Some(id.as_str()));
        assert_eq!(source_instance(&format!("sync:{id}")), Some(id.as_str()));
        assert_eq!(source_path(&id, ""), format!("sync:{id}"));
        assert_eq!(source_instance("desktop/02-墨.jsonl"), None);
        assert!(is_row_hash(&h) && !is_row_hash(&h.to_uppercase()) && !is_row_hash(&h[..63]) && !is_row_hash(""));
    }

    #[test]
    fn state_defaults_names_and_reset() {
        let (_d, p) = paths();
        let mut s = load_state(&p);
        assert_eq!(s.mode(), "off");
        let id = &"abcdef".repeat(6)[..32];
        assert_eq!(s.peer_name(id), "sync:abcdefab");
        s.mode = "both".into();
        s.peer = Some(id.into());
        s.peers.insert(id.into(), PeerState { pull_after: Some(9), first_row_hash: Some("h".into()), label: Some("书房电脑".into()), last_seen_at: None });
        save_state(&p, &s).unwrap();
        let mut back = load_state(&p);
        assert_eq!(back, s);
        assert_eq!(back.peer_name(id), "书房电脑");
        assert_eq!(origin_text(&back.peer_name(id)), "来自 书房电脑");
        assert_eq!(origin_ptr("书房电脑", 12), "墨@书房电脑:12");
        // 纪元：空的不算纪元
        assert!(!epoch_changed(None, "h1") && !epoch_changed(Some(""), "h1") && !epoch_changed(Some("h1"), "h1"));
        assert!(epoch_changed(Some("h1"), "h2") && epoch_changed(Some("h1"), ""), "记下的非空、这次为空也算变（对端被清空）");
        let mut slot = None;
        pin_epoch(&mut slot, "");
        assert_eq!(slot, None, "这次是空串不记");
        pin_epoch(&mut slot, "h1");
        pin_epoch(&mut slot, "h2");
        assert_eq!(slot.as_deref(), Some("h1"), "只钉第一次见到的非空值");
        let mut empty = Some(String::new());
        pin_epoch(&mut empty, "h3");
        assert_eq!(empty.as_deref(), Some("h3"));
        back.reset_peer();
        assert_eq!(back.peer, None);
        assert_eq!((back.peers[id].pull_after, back.peers[id].first_row_hash.as_deref(), back.peers[id].label.as_deref()), (None, None, Some("书房电脑")));
    }

    #[tokio::test]
    async fn auto_push_to_desktop_short_circuits_pushes_and_stops_on_epoch() {
        use crate::ledger::{AppendRequest, Ledger};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (_d, p) = paths();
        let mut ledger = Ledger::open(&p.ledger_dir(), &p.import_batches()).unwrap();
        let origin = SyncOrigin { instance_id: "a".repeat(32), kind: KIND_MOBILE.into(), label: Some("Fold5".into()), first_row_hash: String::new() };

        // 1) 空账本：快速短路 no_changes，不调用 post_import
        let calls = AtomicUsize::new(0);
        let r0 = auto_push_to_desktop(
            &ledger,
            &origin,
            &[],
            5,
            || async { Ok(DesktopPushTarget { instance_id: "b".repeat(32), accept_push: true, received_last_row: 0 }) },
            |_body| {
                calls.fetch_add(1, Ordering::SeqCst);
                async { Ok(SyncImportReport { ok: true, imported: 0, skipped: vec![], last_row: 0, replayed: false }) }
            },
        )
        .await;
        assert_eq!(r0.status, AutoPushStatus::NoChanges);
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // 2) 新增条目：单向上行 push
        ledger
            .append(AppendRequest { entry_type: "fact".into(), text: "手机新增一条增量事实".into(), session_id: Some("11111111-1111-4111-8111-111111111111".into()), ..Default::default() })
            .unwrap();
        let r1 = auto_push_to_desktop(
            &ledger,
            &origin,
            &[],
            5,
            || async { Ok(DesktopPushTarget { instance_id: "b".repeat(32), accept_push: true, received_last_row: 0 }) },
            |_body| async { Ok(SyncImportReport { ok: true, imported: 1, skipped: vec![], last_row: 1, replayed: false }) },
        )
        .await;
        assert_eq!(r1.status, AutoPushStatus::Pushed);
        assert_eq!(r1.pushed, 1);

        // 3) 纪元变更安全停手
        let r2 = auto_push_to_desktop(
            &ledger,
            &origin,
            &[],
            5,
            || async { Ok(DesktopPushTarget { instance_id: "b".repeat(32), accept_push: true, received_last_row: 0 }) },
            |_body| async { Err(AutoPushTransportError::EpochChanged("纪元变了".into())) },
        )
        .await;
        assert_eq!(r2.status, AutoPushStatus::EpochChanged);
        assert_eq!(r2.pushed, 0);
    }
}
