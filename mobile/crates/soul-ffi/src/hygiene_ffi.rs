//! 可逆自净（FFI 21 A 节，内核 K-15 `soul_core::echo::hygiene`）。界面：记忆页「整理记忆」。
//!
//! 参数名一律叫 `pointers`（不叫 `ptr` / `ptrs`：UniFFI 保留名守卫，见 tests/p17_ffi_names.rs）。

use std::sync::Arc;

use soul_core::echo::hygiene::{self, Counts, Entry, Finding};

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;

pub const HYGIENE_SCAN_DEFAULT: u32 = 5000;
pub const HYGIENE_SCAN_MAX: u32 = 20_000;
pub const HYGIENE_PURIFY_MAX: u32 = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct HygieneCounts {
    pub injection: u32,
    pub secondhand_transcript: u32,
    pub duplicate_ledger: u32,
    /// 手动隔离的（手机独有）。
    pub manual: u32,
}

impl From<Counts> for HygieneCounts {
    fn from(c: Counts) -> Self {
        Self { injection: c.injection, secondhand_transcript: c.secondhand, duplicate_ledger: c.duplicate_ledger, manual: c.manual }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HygieneSample {
    pub pointer: String,
    /// `injection` / `secondhand_transcript` / `duplicate_ledger`。
    pub kind: String,
    /// 中文说明，原样显示。
    pub reason: String,
    /// 已脱敏，≤ 120 字。
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HygieneScan {
    pub scanned_units: u32,
    /// 这一页扫出来的。
    pub findings: HygieneCounts,
    /// 当前已隔离的。
    pub quarantined: HygieneCounts,
    /// 每类最多 8 条，合计 ≤ 24。
    pub samples: Vec<HygieneSample>,
    /// null 表示扫完了。
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HygienePurifyResult {
    pub dry_run: bool,
    /// 这一次实际新隔离的条数（已隔离的不重复算）。
    pub added: u32,
    pub quarantined: HygieneCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HygieneEntry {
    pub pointer: String,
    /// `injection` / `secondhand_transcript` / `duplicate_ledger` / `manual`。
    pub kind: String,
    pub reason: String,
    pub quarantined_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HygieneRestoreResult {
    pub restored: u32,
    pub quarantined: HygieneCounts,
}

fn sample(f: Finding) -> HygieneSample {
    HygieneSample { pointer: f.ptr, kind: f.kind, reason: f.reason, preview: f.preview }
}

fn entry(e: Entry) -> HygieneEntry {
    HygieneEntry { pointer: e.ptr, kind: e.kind, reason: e.reason, quarantined_at: e.quarantined_at }
}

fn io_err(e: std::io::Error) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

fn writable_flag(inner: &Inner) -> bool {
    inner.writable().is_ok()
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 只读扫描一页（会话单元按索引顺序，账本重复只在第一页）；`limit` 夹到 1..=20000。
    #[uniffi::method(default(limit = 5000, cursor = None))]
    pub async fn hygiene_scan(&self, limit: u32, cursor: Option<String>) -> Result<HygieneScan, SoulError> {
        self.inner.alive()?;
        let inner: Arc<Inner> = self.inner.clone();
        let n = limit.clamp(1, HYGIENE_SCAN_MAX) as usize;
        let task = self.inner.rt().spawn_blocking(move || {
            let page = hygiene::scan(&inner.paths, n, cursor.as_deref());
            HygieneScan {
                scanned_units: page.scanned,
                findings: page.findings.into(),
                quarantined: hygiene::counts(&inner.paths).into(),
                samples: page.samples.into_iter().map(sample).collect(),
                next_cursor: page.next_cursor,
            }
        });
        task.await.map_err(|e| SoulError::internal(format!("扫描任务异常结束：{e}")))
    }

    /// 净化：把扫出来的脏东西记进隔离（最多 `limit` 条，夹到 1..=5000），零删除、可恢复。`dry_run` 只报会隔离多少。
    /// 整体只读报 `ReadOnly`（dry_run 也一样，免得界面以为能净化）。
    #[uniffi::method(default(dry_run = false, limit = 500))]
    pub async fn hygiene_purify(&self, dry_run: bool, limit: u32) -> Result<HygienePurifyResult, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let inner: Arc<Inner> = self.inner.clone();
        let n = limit.clamp(1, HYGIENE_PURIFY_MAX) as usize;
        let task = self.inner.rt().spawn_blocking(move || -> Result<HygienePurifyResult, SoulError> {
            let added = hygiene::purify(&inner.paths, n, dry_run, writable_flag(&inner), &soul_core::clock::now_local_iso()).map_err(io_err)?;
            Ok(HygienePurifyResult { dry_run, added, quarantined: hygiene::counts(&inner.paths).into() })
        });
        task.await.map_err(|e| SoulError::internal(format!("净化任务异常结束：{e}")))?
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 当前隔离的条目，新的在前（`limit` 夹到 1..=1000，默认 100）。
    #[uniffi::method(default(limit = 100))]
    pub fn hygiene_quarantined(&self, limit: u32) -> Vec<HygieneEntry> {
        let mut all: Vec<Entry> = hygiene::active(&self.inner.paths).into_values().collect();
        all.sort_by(|a, b| b.quarantined_at.cmp(&a.quarantined_at).then(a.ptr.cmp(&b.ptr)));
        all.into_iter().take(limit.clamp(1, 1000) as usize).map(entry).collect()
    }

    /// 手动隔离（**手机独有，电脑端没有**）：检索结果上长按「别再用这条」。只收会话帧（`v4log:`）和账本（`墨:`）门牌，
    /// 书房文件报 `Invalid(field = pointers)`。`reason` 不给时记「用户手动隔离」。可以恢复。整体只读报 `ReadOnly`。
    #[uniffi::method(default(reason = None))]
    pub fn hygiene_quarantine(&self, pointers: Vec<String>, reason: Option<String>) -> Result<HygienePurifyResult, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if pointers.is_empty() {
            return Err(SoulError::invalid("INVALID_INPUT", "pointers", "要给至少一个门牌"));
        }
        if let Some(bad) = pointers.iter().find(|p| !hygiene::manual_allowed(p)) {
            return Err(SoulError::invalid("INVALID_INPUT", "pointers", format!("只能隔离会话帧和账本的门牌：{bad}")));
        }
        let added = hygiene::quarantine_manual(&self.inner.paths, &pointers, reason.as_deref(), &soul_core::clock::now_local_iso()).map_err(io_err)?;
        Ok(HygienePurifyResult { dry_run: false, added, quarantined: hygiene::counts(&self.inner.paths).into() })
    }

    /// 恢复：按门牌，或者 `all = true` 全量。只追加恢复记录，隔离记录留痕。整体只读报 `ReadOnly`。
    #[uniffi::method(default(all = false))]
    pub fn hygiene_restore(&self, pointers: Vec<String>, all: bool) -> Result<HygieneRestoreResult, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        let restored = hygiene::restore(&self.inner.paths, &pointers, all, &soul_core::clock::now_local_iso()).map_err(io_err)?;
        Ok(HygieneRestoreResult { restored, quarantined: hygiene::counts(&self.inner.paths).into() })
    }
}
