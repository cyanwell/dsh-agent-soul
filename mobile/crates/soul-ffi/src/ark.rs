//! 导出与还原（FFI 17，UI-CONTRACT §1.17 E）：`arkVerify`、`arkRestore`；打开引擎时换上暂存的还原。
//!
//! - 认文件一律按内容，不看扩展名；路径不限目录，读得到就行；内核不删调用方给的文件（由 App 自己清理）。
//! - 校验、暂存、换根的规则见 `soul_core::restore`。
//!
//! **换根的时机**：`SoulEngine::open` 里，登记进 OPEN_ROOTS 之后、本引擎拿单写锁之前（[`apply_pending_restore`]）。
//! - 在 OPEN_ROOTS 之后：同一进程里不会有第二个引擎同时打开这个数据根。
//! - 在拿锁之前：锁文件在数据根里。拿着本引擎的锁去改名，Unix 上锁会跟着旧目录进备份、新根没人锁着；
//!   Windows 上目录里有打开的文件干脆不让改名。所以先换，换完马上照常拿新根的锁。
//! - 跨进程：换之前先拿一次旧根的单写锁，拿不到（别的进程开着）就暂缓到下次打开；拿到了就拿着去改名
//!   （Unix 上锁跟着 inode 走，换的过程中没人能挤进旧根）。平台不让带锁改名就放锁再试一次：
//!   中间只有几微秒的空当，而且被人抢先的话改名会失败、什么都不动。

use std::path::{Path, PathBuf};

use soul_core::export::zeroize_free::Secret;
use soul_core::paths::Paths;
use soul_core::restore::{self, Kind, Swap, Verified};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::types::SecretFinding;

/// 待还原文件的种类（按内容认，不看扩展名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum BundleKind {
    /// 本 App 导出的包（tar，`exportBundle` 的产物）。
    MobileExport,
    /// 电脑端方舟里的 `mo-ledger.jsonl`。
    DesktopLedgerJsonl,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArkVerifyReport {
    pub kind: BundleKind,
    /// 能不能还原：认得出、没有问题、没扫到密钥、清单（有的话）对得上。
    pub ok: bool,
    /// 导出包清单里的标签。
    pub label: Option<String>,
    /// 导出包清单里的导出时间（RFC 3339）。
    pub created_at: Option<String>,
    /// 导出包：数据文件数（不含清单）；方舟 jsonl：1。
    pub files: u32,
    pub bytes: u64,
    /// 导出包：账本行数；方舟 jsonl：能导入的行数。
    pub ledger_rows: u64,
    /// 导出包里的会话数（含归档）。
    pub sessions: u32,
    /// 清单逐个文件核对的结果；没有清单（老包、方舟 jsonl）为 null。
    pub manifest_ok: Option<bool>,
    pub problems: Vec<String>,
    /// 扫到的疑似密钥（只有位置和种类，不含内容）；非空就不准还原。
    pub blocked: Vec<SecretFinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArkRestoreReport {
    pub kind: BundleKind,
    pub dry_run: bool,
    /// 方舟 jsonl：并进账本的行数（预演时是「会导入多少」；导过的文件为 0）。导出包恒为 0：账本整个换掉，不是导入。
    pub imported_rows: u64,
    /// 方舟 jsonl：导入器跳过的行（类型不对、正文为空）。
    pub skipped_rows: u64,
    /// 导出包：解到暂存区的文件数（预演时是「会还原多少」）。
    pub restored_files: u32,
    /// 导出包暂存好了，要关掉引擎再打开才换上。
    pub restart_required: bool,
    /// 换上时原来的数据要挪去的目录（数据根旁边的 `<数据根>.before-restore-<时间>`）。只有暂存好了才有。
    pub backup_path: Option<String>,
    /// 校验没过的原因；非空表示什么都没写。
    pub problems: Vec<String>,
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

fn kind_view(k: Kind) -> BundleKind {
    match k {
        Kind::MobileExport => BundleKind::MobileExport,
        Kind::DesktopLedgerJsonl => BundleKind::DesktopLedgerJsonl,
        Kind::Unknown => BundleKind::Unknown,
    }
}

/// 调用方给的路径：读得到的一个文件就行，不限目录（目录不行）。
fn bundle_path(path: &str) -> Result<PathBuf, SoulError> {
    if path.trim().is_empty() {
        return Err(SoulError::invalid("INVALID_INPUT", "path", "没给要还原的文件"));
    }
    let p = PathBuf::from(path);
    match std::fs::metadata(&p) {
        Ok(m) if m.is_file() => Ok(p),
        Ok(_) => Err(SoulError::invalid("INVALID_INPUT", "path", "要还原的必须是一个文件")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(SoulError::NotFound { what: "要还原的文件".into() }),
        Err(e) => Err(io_err(e)),
    }
}

/// 校验：已配置 key 的原文只在这里解出来比对，出了作用域就清零。
fn verify_with_keys(inner: &Inner, p: &Path) -> Result<Verified, SoulError> {
    let keys = inner.llm.vault.reveal_all();
    let secrets: Vec<Secret<'_>> = keys.iter().map(|k| Secret(k.as_str())).collect();
    restore::verify(p, &secrets).map_err(io_err)
}

fn verify_view(v: Verified) -> ArkVerifyReport {
    ArkVerifyReport {
        kind: kind_view(v.kind),
        ok: v.ok,
        label: v.label,
        created_at: v.created_at,
        files: v.files,
        bytes: v.bytes,
        ledger_rows: v.ledger_rows,
        sessions: v.sessions,
        manifest_ok: v.manifest_ok,
        problems: v.problems,
        blocked: v.blocked.into_iter().map(|b| SecretFinding { location: b.location, kind: b.kind }).collect(),
    }
}

fn restore_blocking(inner: &Inner, path: &str, dry_run: bool) -> Result<ArkRestoreReport, SoulError> {
    let p = bundle_path(path)?;
    let v = verify_with_keys(inner, &p)?;
    let mut report = ArkRestoreReport {
        kind: kind_view(v.kind),
        dry_run,
        imported_rows: 0,
        skipped_rows: 0,
        restored_files: 0,
        restart_required: false,
        backup_path: None,
        problems: v.problems.clone(),
    };
    if !v.ok {
        if !v.blocked.is_empty() {
            report.problems.push(format!("扫到 {} 处疑似密钥，不能还原（位置见 arkVerify 的 blocked）", v.blocked.len()));
        }
        if report.problems.is_empty() {
            report.problems.push("校验没通过，不能还原".into());
        }
        return Ok(report);
    }
    match v.kind {
        Kind::DesktopLedgerJsonl => {
            let mut ledger = inner.ledger();
            if dry_run {
                (report.imported_rows, report.skipped_rows) = restore::desktop_preview(&ledger, &v);
            } else {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "mo-ledger.jsonl".into());
                let r = restore::import_desktop(&mut ledger, &v, &format!("ark:{name}"), "arkRestore").map_err(crate::engine::ledger_error)?;
                if !r.already_migrated {
                    report.imported_rows = r.rows_imported;
                    report.skipped_rows = r.skipped.len() as u64;
                }
                log::info!("方舟账本并进来了：批次 {}，{} 行（已导过：{}）", r.batch_id, report.imported_rows, r.already_migrated);
            }
        }
        Kind::MobileExport => {
            if dry_run {
                report.restored_files = v.files;
            } else {
                let s = restore::stage(inner.paths.root(), &p, &v, chrono::Local::now()).map_err(io_err)?;
                report.restored_files = s.files;
                report.restart_required = true;
                report.backup_path = Some(s.backup.to_string_lossy().into_owned());
                log::info!("还原已暂存：{} 个文件，{} 字节，重新打开引擎时换上", s.files, s.bytes);
            }
        }
        Kind::Unknown => report.problems.push("认不出这个文件".into()),
    }
    Ok(report)
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 只读检查一个待还原的文件（导出包，或电脑端方舟的 `mo-ledger.jsonl`），一个字节都不写。
    pub async fn ark_verify(&self, path: String) -> Result<ArkVerifyReport, SoulError> {
        self.inner.alive()?;
        let inner = self.inner.clone();
        let task = self
            .inner
            .rt()
            .spawn_blocking(move || -> Result<ArkVerifyReport, SoulError> { Ok(verify_view(verify_with_keys(&inner, &bundle_path(&path)?)?)) });
        task.await.map_err(|e| SoulError::internal(format!("校验任务异常结束：{e}")))?
    }

    /// 还原。先校验（同 `ark_verify`），没过就在 `problems` 里说明、什么都不写。
    /// - 方舟 jsonl：当场按导入批次并进账本（只追加；同一个文件第二次什么都不写）。不用重启。
    /// - 导出包：解到暂存区，返回 `restart_required = true`；关掉引擎再打开时换上（见模块文档）。
    /// - `dry_run`：只校验、只统计，一个字节都不写（整体只读时也能用）。
    /// - 整体只读时（非预演）报 `ReadOnly`。
    pub async fn ark_restore(&self, path: String, dry_run: bool) -> Result<ArkRestoreReport, SoulError> {
        self.inner.alive()?;
        if !dry_run {
            self.inner.writable()?;
        }
        let inner = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || restore_blocking(&inner, &path, dry_run));
        task.await.map_err(|e| SoulError::internal(format!("还原任务异常结束：{e}")))?
    }
}

/// 换根结果给人看的一句话（进 `BootstrapReport.restore_note`）。只写备份的目录名，不写完整路径。
fn swap_note(s: &Swap) -> String {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match s {
        Swap::Done { backup: Some(b), resumed, label } => {
            let label = label.as_deref().map(|l| format!("「{l}」")).unwrap_or_default();
            let head = if *resumed { "上次换到一半被打断，这次接着换完了" } else { "已换上还原的数据" };
            format!("{head}{label}；原来的数据挪到了旁边的 {}；本机的供应商、密钥和设置照旧", name(b))
        }
        Swap::Done { backup: None, .. } => "已换上还原的数据，但还原标记坏了，本机设置没能拷回：供应商和 API Key 要重新配置".into(),
        Swap::Postponed => "数据目录正被别的打开者占用，还原暂缓到下次打开".into(),
        Swap::RolledBack { reason } => format!("还原没有换上，已退回原来的数据：{reason}"),
    }
}

/// 打开引擎时调用（`engine.rs` 的 `open`，本引擎拿单写锁之前）：有暂存好的还原就换根。
/// 返回给 `BootstrapReport.restore_note` 的一句话；没有待换的返回 `None`。
/// 换到一半出错又退不回去时返回错误，让这次打开失败（数据都还在，下次打开接着处理），绝不在空数据根上开张。
pub(crate) fn apply_pending_restore(paths: &Paths) -> Result<Option<String>, SoulError> {
    let now = soul_core::clock::now_local_iso();
    match restore::apply_pending(paths.root(), &now) {
        Ok(None) => Ok(None),
        Ok(Some(s)) => {
            let note = swap_note(&s);
            match s {
                Swap::RolledBack { .. } => log::error!("{note}"),
                Swap::Postponed => log::warn!("{note}"),
                Swap::Done { .. } => log::info!("{note}"),
            }
            Ok(Some(note))
        }
        Err(e) => {
            log::error!("换上还原的数据时中断：{e}");
            Err(SoulError::Io { detail: format!("换上还原的数据时中断：{e}。数据都还在，重新打开会接着处理") })
        }
    }
}
