//! 记忆同步与独立（FFI 15）。契约见 `UI-CONTRACT.md` §1.15，协议见 `MEMSYNC-PROTOCOL.md`。
//!
//! 手机和电脑各是一个灵魂，只交换账本里本机写的 `fact` / `gain` / `loss` / `shelved`；收到的一律落成导入行。
//! 传输走 §1.13 的配对通道（`soul_llm::link::DesktopLink` 的 `memory_*`），手机永远是发起方。
//!
//! - 本地状态 `config/memsync.json`（`soul_core::memsync::MemsyncState`）：模式、按电脑实例 ID 分的拉取游标、
//!   第一次见到的首行指纹、电脑名、累计数、最近一次的时间和错误。`config/` 不进导出包。
//! - 拉：每拉一页先落库、再推进游标，所以能断点续传；电脑的实例 ID 或首行指纹变了就停下报 `MEMSYNC_ORIGIN_CHANGED`，
//!   一个字都不写，等用户确认后调 `memory_sync_reset_peer`。
//! - 推：先问电脑端收到哪了（`received.lastRow`），从那里逐页 POST。一行都没有的页不发（被过滤的行下次会再扫一遍，只在本机）。
//! - 两端都允许的方向才走；一个方向都走不了报 `MEMSYNC_DESKTOP_DISABLED`。预演不报这个，把 `desktopAccept` 交给界面。
//! - 整体只读：改模式、重置、执行报 `ReadOnly`；预演照常（不写任何东西）。

use std::sync::Arc;

use serde_json::Value;
use soul_core::ledger::parse_sync_page;
use soul_core::memsync::{self as ms, MemsyncState, SyncOrigin, SyncPage};
use soul_llm::link::DesktopLink;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::engine::{Inner, SoulEngine, ledger_error};
use crate::error::SoulError;
use crate::link::{connect, map_err, note};

/// `memory_sync_run` 每个方向最多走几页。
pub const MAX_PAGES: u32 = 50;
/// 预演最多给几条样例。
pub const SAMPLES: usize = 5;
/// 样例正文截到多少个字。
pub const SAMPLE_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MemorySyncMode {
    Off,
    /// 手机从电脑拉（电脑导出）。
    Pull,
    /// 手机推给电脑（电脑导入）。
    Push,
    Both,
}

impl MemorySyncMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Pull => "pull",
            Self::Push => "push",
            Self::Both => "both",
        }
    }

    fn parse(s: &str) -> Self {
        match s.trim() {
            "pull" => Self::Pull,
            "push" => Self::Push,
            "both" => Self::Both,
            _ => Self::Off,
        }
    }

    fn pull(self) -> bool {
        matches!(self, Self::Pull | Self::Both)
    }

    fn push(self) -> bool {
        matches!(self, Self::Push | Self::Both)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MemorySyncStatus {
    pub mode: MemorySyncMode,
    /// 本机实例 ID（32 位十六进制）。整体只读且还没生成过时为空串（只读时不落盘生成）。
    pub instance_id: String,
    /// 拉取过的那台电脑。
    pub peer_instance_id: Option<String>,
    pub peer_label: Option<String>,
    /// 拉取游标：电脑端的 row。
    pub pull_after: Option<u64>,
    pub pulled_total: u64,
    pub pushed_total: u64,
    pub last_run_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncSample {
    /// 发送方的 row。
    pub row: u64,
    pub entry_type: String,
    /// 截到 200 字。
    pub text: String,
    pub t: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncSkip {
    pub row: u64,
    /// `SECRET`、`DUP`、`DUP_CONTENT`、`HASH_MISMATCH`、`TYPE`、`AUDIENCE`（另有极少见的 `TOO_LARGE`、`EMPTY`）。
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncSide {
    /// 这一页能导入或能发出的条数。
    pub rows: u32,
    pub samples: Vec<SyncSample>,
    pub skipped: Vec<SyncSkip>,
    pub filtered: u32,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MemorySyncPreview {
    /// 电脑端允许的方向。
    pub desktop_accept: MemorySyncMode,
    /// 本次会走的方向才有。
    pub pull: Option<SyncSide>,
    pub push: Option<SyncSide>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MemorySyncReport {
    pub pulled: u32,
    pub pushed: u32,
    pub skipped: Vec<SyncSkip>,
    /// 这个方向是否已经追平（这次不走的方向为 true）。没追平就再调一次。
    pub pull_done: bool,
    pub push_done: bool,
    pub desktop_accept: MemorySyncMode,
}

/// FFI 19：静默单向上行同步报告（以电脑端为主，仅增量上行 push，绝不从电脑全量 pull 覆盖手机）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AutoPushReport {
    /// `"pushed"` | `"no_changes"` | `"epoch_changed"` | `"desktop_disabled"` | `"offline"` | `"not_paired"` | `"readonly"`
    pub status: String,
    pub pushed: u32,
    pub skipped: u32,
    pub pending_more: bool,
    pub detail: Option<String>,
    pub synced_at: Option<String>,
}

fn gate(code: &str, detail: impl Into<String>) -> SoulError {
    SoulError::Gate { code: code.into(), detail: detail.into() }
}

/// 传输层错误 → FFI 错误：大多同 §1.13；电脑端忙（503 `MEMSYNC_BUSY`）报可重试的 `Busy`，
/// 413 是这一页太大（字段 `page`，不是 `text`）。其余（`MEMSYNC_READONLY`、`MEMSYNC_NO_INSTANCE` 等）原样透传成 `Gate`。
fn link_err(e: soul_llm::link::LinkError) -> SoulError {
    match map_err(e) {
        SoulError::Gate { code, detail } if code == "MEMSYNC_BUSY" => SoulError::Busy { code, detail },
        SoulError::Invalid { code, detail, .. } if code == "BODY_TOO_LARGE" => SoulError::Invalid { code, field: "page".into(), detail },
        other => other,
    }
}

/// 推送时电脑端回的 409 `MEMSYNC_ORIGIN_CHANGED`（电脑认为这台手机的账本换了）改报 `MEMSYNC_DESKTOP_EPOCH`：
/// 处理方式和拉取时手机自己发现的相反——要到电脑的网页面板「手机配对」页重置纪元，手机上 `memorySyncResetPeer` 没用。
/// 措辞和三端界面统一（F36）：开关只在网页面板 `/pairing` 上，原生桌面版的设置里没有。
/// 电脑端回来的 hint 不再拼进来：旧版电脑端的说法会把人指到桌面版设置里。
fn push_err(e: soul_llm::link::LinkError) -> SoulError {
    match link_err(e) {
        SoulError::Gate { code, .. } if code == "MEMSYNC_ORIGIN_CHANGED" || code == "MEMSYNC_DESKTOP_EPOCH" => gate(
            "MEMSYNC_DESKTOP_EPOCH",
            "电脑端认为这台手机的账本换了：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里点「重置这台手机的同步纪元」，手机上「从头对一遍」没用",
        ),
        other => other,
    }
}

fn now_iso() -> String {
    soul_core::clock::now_local_iso()
}

fn skips(v: &[ms::SyncSkip]) -> impl Iterator<Item = SyncSkip> + '_ {
    v.iter().map(|s| SyncSkip { row: s.row, reason: s.reason.clone() })
}

fn sample(row: u64, entry_type: &str, text: &str, t: &str) -> SyncSample {
    SyncSample { row, entry_type: entry_type.into(), text: text.chars().take(SAMPLE_CHARS).collect(), t: t.into() }
}

fn u32_of(n: u64) -> u32 {
    n.min(u32::MAX as u64) as u32
}

/// `config/memsync.json` 的读-改-写（进程内串行，原子替换）。
fn update_state(inner: &Inner, f: impl FnOnce(&mut MemsyncState)) -> Result<MemsyncState, SoulError> {
    let _g = inner.memsync_file.lock().unwrap_or_else(|p| p.into_inner());
    let mut s = ms::load_state(&inner.paths);
    f(&mut s);
    ms::save_state(&inner.paths, &s)?;
    Ok(s)
}

/// 本机实例 ID：可写时没有就生成；整体只读时只读，没有就是 `None`。
fn instance_id(inner: &Inner) -> Result<Option<String>, SoulError> {
    if inner.writable().is_ok() {
        Ok(Some(ms::ensure_instance_id(&inner.paths, &now_iso())?))
    } else {
        Ok(ms::read_instance_id(&inner.paths))
    }
}

fn status_of(inner: &Inner) -> MemorySyncStatus {
    let me = instance_id(inner).unwrap_or_else(|e| {
        log::warn!("实例 ID 取不到：{e}");
        None
    });
    let s = ms::load_state(&inner.paths);
    let peer = s.peers.get(s.peer.as_deref().unwrap_or(""));
    MemorySyncStatus {
        mode: MemorySyncMode::parse(s.mode()),
        instance_id: me.unwrap_or_default(),
        peer_instance_id: s.peer.clone(),
        peer_label: peer.and_then(|p| p.label.clone()),
        pull_after: peer.and_then(|p| p.pull_after),
        pulled_total: s.pulled_total,
        pushed_total: s.pushed_total,
        last_run_at: s.last_run_at.clone(),
        last_error: s.last_error.clone(),
    }
}

/// 电脑端 `/api/memory/status` 的要点。
struct Desk {
    instance_id: String,
    label: Option<String>,
    accept: MemorySyncMode,
    first_row_hash: String,
    received_last_row: Option<u64>,
}

fn desk_of(v: &Value, me: &str) -> Result<Desk, SoulError> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    if let Some(f) = s("format")
        && f != ms::FORMAT
    {
        return Err(gate("MEMSYNC_BAD_PAGE", format!("电脑端的同步格式是 {f}，这台手机只认 {}", ms::FORMAT)));
    }
    let id = s("instanceId").unwrap_or_default();
    if !ms::is_instance_id(&id) {
        return Err(gate("MEMSYNC_BAD_PAGE", "电脑端没有给出合法的实例 ID（电脑端版本太旧？）"));
    }
    if id == me {
        return Err(gate("MEMSYNC_SELF_LOOP", "电脑端的实例 ID 和这台手机一样：不能和自己同步"));
    }
    Ok(Desk {
        instance_id: id,
        label: s("label").filter(|l| !l.trim().is_empty()),
        accept: MemorySyncMode::parse(&s("accept").unwrap_or_default()),
        first_row_hash: s("firstRowHash").unwrap_or_default(),
        received_last_row: v.pointer("/received/lastRow").and_then(Value::as_u64),
    })
}

/// 纪元：记下的电脑换了实例 ID，或同一台电脑的首行指纹变了（重装、还原、清空），就停下。
/// 空的首行指纹不算纪元（对端账本原来是空的，写了第一条以后指纹必然变化），见 `memsync::epoch_changed`。
fn check_epoch(state: &MemsyncState, desk_id: &str, first_row_hash: &str) -> Result<(), SoulError> {
    let changed = || {
        gate(
            "MEMSYNC_ORIGIN_CHANGED",
            "电脑的实例 ID 或账本首行变了（重装或还原过）。没有写入任何东西；确认要从头对一遍后，调 memorySyncResetPeer 再同步",
        )
    };
    if state.peer.as_deref().is_some_and(|p| p != desk_id) {
        return Err(changed());
    }
    if ms::epoch_changed(state.peers.get(desk_id).and_then(|p| p.first_row_hash.as_deref()), first_row_hash) {
        return Err(changed());
    }
    Ok(())
}

/// 拉来的页要和 status 报的是同一台电脑、同一个纪元，游标也要对得上。
/// status 报的首行指纹是空串时（电脑账本当时是空的），页头带上非空指纹不算变。
fn check_pulled(page: &SyncPage, desk: &Desk, after: u64) -> Result<(), SoulError> {
    if page.origin.instance_id != desk.instance_id || ms::epoch_changed(Some(&desk.first_row_hash), &page.origin.first_row_hash) {
        return Err(gate("MEMSYNC_ORIGIN_CHANGED", "拉到的页和电脑端报的实例 ID 或首行指纹对不上：没有写入任何东西"));
    }
    if page.after != after || (page.has_more && page.next <= after) {
        return Err(gate("MEMSYNC_BAD_PAGE", "电脑端的页游标对不上"));
    }
    Ok(())
}

fn my_origin(inner: &Inner, me: &str) -> SyncOrigin {
    SyncOrigin {
        instance_id: me.into(),
        kind: ms::KIND_MOBILE.into(),
        label: Some(format!("AgentSoul 手机 · {}", inner.config.device_model)),
        first_row_hash: String::new(),
    }
}

/// 一次预演或执行要用到的东西。
struct Job {
    inner: Arc<Inner>,
    link: Box<dyn DesktopLink>,
    token: Zeroizing<String>,
    me: String,
    mode: MemorySyncMode,
}

impl Job {
    fn secrets(&self) -> Vec<Zeroizing<String>> {
        // 密钥柜里的全部明文（供应商 key、TTS key、连接电脑的凭证）：只在内存里比对，Zeroizing 负责清零
        self.inner.llm.vault.reveal_all()
    }

    async fn desk(&self, cancel: &CancellationToken) -> Result<Desk, SoulError> {
        let v = self.link.memory_status(&self.token, &self.me, cancel).await.map_err(link_err)?;
        desk_of(&v, &self.me)
    }

    async fn preview(self, cancel: CancellationToken) -> Result<MemorySyncPreview, SoulError> {
        let desk = self.desk(&cancel).await?;
        let keys = self.secrets();
        let secrets: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
        let mut out = MemorySyncPreview { desktop_accept: desk.accept, pull: None, push: None };
        if self.mode.pull() && desk.accept.pull() {
            let state = ms::load_state(&self.inner.paths);
            check_epoch(&state, &desk.instance_id, &desk.first_row_hash)?;
            let after = state.peers.get(&desk.instance_id).and_then(|p| p.pull_after).unwrap_or(0);
            let raw = self.link.memory_export(&self.token, after, ms::LIMIT_DEFAULT as u32, &cancel).await.map_err(link_err)?;
            let page = parse_sync_page(&raw).map_err(ledger_error)?;
            check_pulled(&page, &desk, after)?;
            let plan = self.inner.ledger().plan_sync_import(&raw, &page, &self.me, &secrets).map_err(ledger_error)?;
            out.pull = Some(SyncSide {
                rows: plan.rows.len() as u32,
                samples: plan.rows.iter().take(SAMPLES).map(|e| sample(e.legacy_line.unwrap_or(0), &e.entry_type, &e.text, &e.t)).collect(),
                skipped: skips(&page.skipped).chain(skips(&plan.skipped)).collect(),
                filtered: u32_of(page.filtered),
                has_more: page.has_more,
            });
        }
        if self.mode.push() && desk.accept.push() {
            // 和执行一样越过一行都没有的页，给出第一张真正会发出去的页
            let origin = my_origin(&self.inner, &self.me);
            let mut after = desk.received_last_row.unwrap_or(0);
            let mut side = SyncSide { rows: 0, samples: vec![], skipped: vec![], filtered: 0, has_more: false };
            loop {
                let page = self.inner.ledger().export_sync_page(after, ms::LIMIT_DEFAULT, ms::PAGE_MAX_BYTES, &secrets, &origin);
                side.skipped.extend(skips(&page.skipped));
                side.filtered = side.filtered.saturating_add(u32_of(page.filtered));
                side.has_more = page.has_more;
                if !page.rows.is_empty() || !page.has_more {
                    side.rows = page.rows.len() as u32;
                    side.samples = page.rows.iter().take(SAMPLES).map(|r| sample(r.row, &r.entry_type, &r.text, &r.t)).collect();
                    break;
                }
                after = page.next;
            }
            out.push = Some(side);
        }
        Ok(out)
    }

    async fn run(self, max_pages: u32, cancel: CancellationToken) -> Result<MemorySyncReport, SoulError> {
        let desk = self.desk(&cancel).await?;
        let do_pull = self.mode.pull() && desk.accept.pull();
        let do_push = self.mode.push() && desk.accept.push();
        if !do_pull && !do_push {
            return Err(gate(
                "MEMSYNC_DESKTOP_DISABLED",
                format!(
                    "电脑端没有打开记忆同步，或不允许这个方向（电脑端允许：{}）：用电脑浏览器打开 AgentSoul 网页面板的「手机配对」页（/pairing），在「记忆同步」里打开（桌面版的设置里没有这个开关）",
                    desk.accept.as_str()
                ),
            ));
        }
        let keys = self.secrets();
        let secrets: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
        let mut report = MemorySyncReport { pulled: 0, pushed: 0, skipped: vec![], pull_done: !do_pull, push_done: !do_push, desktop_accept: desk.accept };
        let inner = &self.inner;
        let id = desk.instance_id.clone();

        if do_pull {
            let state = ms::load_state(&inner.paths);
            check_epoch(&state, &id, &desk.first_row_hash)?;
            // 钉住这台电脑：第一次见到的非空首行指纹记下来，之后对不上就停（空的不记，等对端写了第一条再记）
            update_state(inner, |s| {
                s.peer = Some(id.clone());
                let p = s.peers.entry(id.clone()).or_default();
                ms::pin_epoch(&mut p.first_row_hash, &desk.first_row_hash);
                if desk.label.is_some() {
                    p.label = desk.label.clone();
                }
                p.last_seen_at = Some(now_iso());
            })?;
            let mut after = state.peers.get(&id).and_then(|p| p.pull_after).unwrap_or(0);
            for _ in 0..max_pages {
                let raw = self.link.memory_export(&self.token, after, ms::LIMIT_DEFAULT as u32, &cancel).await.map_err(link_err)?;
                let page = parse_sync_page(&raw).map_err(ledger_error)?;
                check_pulled(&page, &desk, after)?;
                // 先落库……
                let rep = inner.ledger().import_sync_page(&raw, &page, &self.me, &secrets).map_err(ledger_error)?;
                report.pulled = report.pulled.saturating_add(u32_of(rep.imported));
                report.skipped.extend(skips(&page.skipped).chain(skips(&rep.skipped)));
                // ……再推进游标
                update_state(inner, |s| {
                    let p = s.peers.entry(id.clone()).or_default();
                    p.pull_after = Some(page.next);
                    ms::pin_epoch(&mut p.first_row_hash, &page.origin.first_row_hash);
                    if let Some(l) = page.origin.label.as_deref().filter(|l| !l.trim().is_empty()) {
                        p.label = Some(l.to_string());
                    }
                    s.pulled_total = s.pulled_total.saturating_add(rep.imported);
                })?;
                after = page.next;
                if !page.has_more {
                    report.pull_done = true;
                    break;
                }
            }
        }

        if do_push {
            // 推送的游标以电脑端为准：手机本地丢了也能续上
            let origin = my_origin(inner, &self.me);
            let mut after = desk.received_last_row.unwrap_or(0);
            let mut posted = 0;
            while posted < max_pages {
                let page = inner.ledger().export_sync_page(after, ms::LIMIT_DEFAULT, ms::PAGE_MAX_BYTES, &secrets, &origin);
                report.skipped.extend(skips(&page.skipped));
                if !page.rows.is_empty() {
                    let body = serde_json::to_vec(&page).map_err(|e| SoulError::internal(e.to_string()))?;
                    let v = self.link.memory_import(&self.token, body, &cancel).await.map_err(push_err)?;
                    let imported = v.get("imported").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(sk) = v.get("skipped").and_then(|x| serde_json::from_value::<Vec<ms::SyncSkip>>(x.clone()).ok()) {
                        report.skipped.extend(skips(&sk));
                    }
                    report.pushed = report.pushed.saturating_add(u32_of(imported));
                    update_state(inner, |s| s.pushed_total = s.pushed_total.saturating_add(imported))?;
                    posted += 1;
                }
                after = page.next;
                if !page.has_more {
                    report.push_done = true;
                    break;
                }
            }
        }
        Ok(report)
    }
}

impl SoulEngine {
    /// 准备一次预演或执行：模式 off 报 `MEMSYNC_DISABLED`；没配对报 `LINK_NOT_PAIRED`。
    fn memsync_job(&self, writable: bool) -> Result<Job, SoulError> {
        let inner = &self.inner;
        let mode = MemorySyncMode::parse(ms::load_state(&inner.paths).mode());
        if mode == MemorySyncMode::Off {
            return Err(gate("MEMSYNC_DISABLED", "记忆同步是关着的：先在设置里选拉取、推送或双向"));
        }
        let (link, token) = connect(inner)?;
        let me = if writable {
            ms::ensure_instance_id(&inner.paths, &now_iso())?
        } else {
            // 预演不写盘：还没生成过实例 ID 就用一个临时的（只当页头，不发送、不记下）
            ms::read_instance_id(&inner.paths).unwrap_or_else(ms::ephemeral_instance_id)
        };
        Ok(Job { inner: inner.clone(), link, token, me, mode })
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 本地记录（不联网）。
    pub fn memory_sync_status(&self) -> MemorySyncStatus {
        status_of(&self.inner)
    }

    /// 设模式（默认 `Off`）。整体只读时报 `ReadOnly`。
    pub fn set_memory_sync_mode(&self, mode: MemorySyncMode) -> Result<MemorySyncStatus, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        ms::ensure_instance_id(&self.inner.paths, &now_iso())?;
        update_state(&self.inner, |s| s.mode = mode.as_str().into())?;
        Ok(status_of(&self.inner))
    }

    /// 遇到 `MEMSYNC_ORIGIN_CHANGED`、用户确认「从头对一遍」后调用：清掉记下的电脑实例 ID、首行指纹和拉取游标，
    /// 下次从头拉，重复的行由 `DUP_CONTENT`（跨来源比较）跳过。电脑名保留，老的导入行照样标得出来源。
    pub fn memory_sync_reset_peer(&self) -> Result<MemorySyncStatus, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        update_state(&self.inner, |s| {
            s.reset_peer();
            s.last_error = None;
        })?;
        Ok(status_of(&self.inner))
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 预演一次，不写入任何东西：拉取方向只取电脑端的第一页、不落库；推送方向只生成本机的第一页、不发送。
    pub async fn memory_sync_preview(&self) -> Result<MemorySyncPreview, SoulError> {
        self.inner.alive()?;
        let job = self.memsync_job(false)?;
        let guard = self.inner.memsync_run.clone().try_lock_owned().map_err(|_| SoulError::busy("MEMSYNC_BUSY", "记忆同步正在进行"))?;
        self.inner
            .run_cancellable(move |cancel| async move {
                let _guard = guard;
                job.preview(cancel).await
            })
            .await
    }

    /// 真正执行。每个方向最多走 `max_pages` 页（1..=50）。账本只能追加，同步进来的条目撤不掉：界面要先展示预览。
    pub async fn memory_sync_run(&self, max_pages: u32) -> Result<MemorySyncReport, SoulError> {
        self.inner.alive()?;
        self.inner.writable()?;
        if !(1..=MAX_PAGES).contains(&max_pages) {
            return Err(SoulError::invalid("INVALID_INPUT", "maxPages", format!("maxPages 取 1..={MAX_PAGES}")));
        }
        let job = self.memsync_job(true)?;
        let guard = self.inner.memsync_run.clone().try_lock_owned().map_err(|_| SoulError::busy("MEMSYNC_BUSY", "记忆同步正在进行"))?;
        let r = self
            .inner
            .run_cancellable(move |cancel| async move {
                let _guard = guard;
                job.run(max_pages, cancel).await
            })
            .await;
        note(&self.inner, &r);
        let at = now_iso();
        let last_error = r.as_ref().err().map(|e| e.to_string());
        if let Err(e) = update_state(&self.inner, |s| {
            s.last_run_at = Some(at);
            s.last_error = last_error;
        }) {
            log::warn!("记不下这次同步的结果：{e}");
        }
        r
    }

    /// FFI 19：定时静默单向上行同步（以电脑端记忆为主，仅推手机新增条目到电脑，绝不从电脑全量拉取覆盖手机）。
    /// - 无新增条目时快速短路返回 `status = "no_changes"`；
    /// - 遇 `MEMSYNC_DESKTOP_EPOCH` / `MEMSYNC_ORIGIN_CHANGED` 纪元变更安全停手返回 `status = "epoch_changed"` 供 UI 提示，绝不强推；
    /// - 未配对、只读或离线时优雅返回对应状态，绝不报错打断后台 Worker 或本机对话。
    pub async fn memory_sync_auto_push(&self, max_pages: u32) -> Result<AutoPushReport, SoulError> {
        self.inner.alive()?;
        if self.inner.writable().is_err() {
            return Ok(AutoPushReport {
                status: "readonly".into(),
                pushed: 0,
                skipped: 0,
                pending_more: false,
                detail: Some("当前处于只读模式，跳过自动上行同步".into()),
                synced_at: None,
            });
        }
        let Ok((link, token)) = connect(&self.inner) else {
            return Ok(AutoPushReport {
                status: "not_paired".into(),
                pushed: 0,
                skipped: 0,
                pending_more: false,
                detail: Some("未配对电脑，手机以离线独立模式运行".into()),
                synced_at: None,
            });
        };
        let Ok(guard) = self.inner.memsync_run.clone().try_lock_owned() else {
            return Ok(AutoPushReport {
                status: "no_changes".into(),
                pushed: 0,
                skipped: 0,
                pending_more: false,
                detail: Some("已有同步任务正在运行，跳过本轮自动上行".into()),
                synced_at: None,
            });
        };
        let me = ms::ensure_instance_id(&self.inner.paths, &now_iso())?;
        let inner = self.inner.clone();
        let pages = max_pages.clamp(1, MAX_PAGES) as usize;
        let report = self
            .inner
            .run_cancellable(move |cancel| async move {
                let _guard = guard;
                let keys = inner.llm.vault.reveal_all();
                let secrets: Vec<&str> = keys.iter().map(|k| k.as_str()).collect();
                let origin = my_origin(&inner, &me);
                let map_transport = |e: soul_llm::link::LinkError| -> ms::AutoPushTransportError {
                    match push_err(e) {
                        SoulError::Gate { code, detail } if code == "MEMSYNC_DESKTOP_EPOCH" || code == "MEMSYNC_ORIGIN_CHANGED" => {
                            ms::AutoPushTransportError::EpochChanged(detail)
                        }
                        SoulError::Gate { code, detail } if code == "MEMSYNC_DESKTOP_DISABLED" || code == "MEMSYNC_READONLY" => {
                            ms::AutoPushTransportError::DesktopDisabled(detail)
                        }
                        other => ms::AutoPushTransportError::Offline(other.to_string()),
                    }
                };
                // 1) 先问电脑端状态（收到哪了、允不允许 push）
                let status_val = match link.memory_status(&token, &me, &cancel).await {
                    Ok(v) => v,
                    Err(e) => {
                        let te = map_transport(e);
                        let (st, det) = match te {
                            ms::AutoPushTransportError::EpochChanged(d) => ("epoch_changed", d),
                            ms::AutoPushTransportError::DesktopDisabled(d) => ("desktop_disabled", d),
                            ms::AutoPushTransportError::Offline(d) | ms::AutoPushTransportError::Other(d) => ("offline", d),
                        };
                        return Ok(AutoPushReport { status: st.into(), pushed: 0, skipped: 0, pending_more: false, detail: Some(det), synced_at: None });
                    }
                };
                let desk = match desk_of(&status_val, &me) {
                    Ok(d) => d,
                    Err(e) => {
                        return Ok(AutoPushReport {
                            status: "offline".into(),
                            pushed: 0,
                            skipped: 0,
                            pending_more: false,
                            detail: Some(e.to_string()),
                            synced_at: None,
                        });
                    }
                };
                // 2) 不在 .await 跨越期间持有账本 Mutex：先生成最多 `pages` 页增量包
                let mut queued_pages: Vec<(Vec<u8>, u64)> = Vec::new();
                let mut skipped_local = 0u64;
                let mut pending_more = false;
                if desk.accept.push() {
                    let ledger = inner.ledger();
                    let mut after = desk.received_last_row.unwrap_or(0);
                    while queued_pages.len() < pages {
                        let page = ledger.export_sync_page(after, ms::LIMIT_DEFAULT, ms::PAGE_MAX_BYTES, &secrets, &origin);
                        skipped_local = skipped_local.saturating_add(page.skipped.len() as u64);
                        if !page.rows.is_empty() {
                            let body = serde_json::to_vec(&page).map_err(|e| SoulError::internal(e.to_string()))?;
                            queued_pages.push((body, page.next));
                        }
                        after = page.next;
                        if !page.has_more {
                            pending_more = false;
                            break;
                        }
                        pending_more = true;
                    }
                } else {
                    return Ok(AutoPushReport {
                        status: "desktop_disabled".into(),
                        pushed: 0,
                        skipped: 0,
                        pending_more: false,
                        detail: Some("电脑端未开启接收手机推送（请在电脑端 /pairing 选 push 或 both）".into()),
                        synced_at: None,
                    });
                }

                // 无待上行新增条目：快速短路返回 no_changes
                if queued_pages.is_empty() {
                    let at = now_iso();
                    let _ = update_state(&inner, |s| {
                        s.last_run_at = Some(at.clone());
                        s.last_error = None;
                    });
                    return Ok(AutoPushReport {
                        status: "no_changes".into(),
                        pushed: 0,
                        skipped: u32_of(skipped_local),
                        pending_more,
                        detail: None,
                        synced_at: Some(at),
                    });
                }

                // 3) 逐页静默 POST /api/memory/import，遇纪元变更立刻安全停手绝不强推
                let mut pushed = 0u64;
                let mut skipped = skipped_local;
                for (body, _next) in queued_pages {
                    match link.memory_import(&token, body, &cancel).await {
                        Ok(v) => {
                            let imp = v.get("imported").and_then(Value::as_u64).unwrap_or(0);
                            if let Some(sk) = v.get("skipped").and_then(|x| serde_json::from_value::<Vec<ms::SyncSkip>>(x.clone()).ok()) {
                                skipped = skipped.saturating_add(sk.len() as u64);
                            }
                            pushed = pushed.saturating_add(imp);
                        }
                        Err(e) => {
                            let te = map_transport(e);
                            let at = now_iso();
                            let (st, det) = match te {
                                ms::AutoPushTransportError::EpochChanged(d) => ("epoch_changed", d),
                                ms::AutoPushTransportError::DesktopDisabled(d) => ("desktop_disabled", d),
                                ms::AutoPushTransportError::Offline(d) | ms::AutoPushTransportError::Other(d) => ("offline", d),
                            };
                            let _ = update_state(&inner, |s| {
                                s.pushed_total = s.pushed_total.saturating_add(pushed);
                                s.last_run_at = Some(at.clone());
                                s.last_error = Some(det.clone());
                            });
                            return Ok(AutoPushReport {
                                status: st.into(),
                                pushed: u32_of(pushed),
                                skipped: u32_of(skipped),
                                pending_more: true,
                                detail: Some(det),
                                synced_at: Some(at),
                            });
                        }
                    }
                }
                let at = now_iso();
                let _ = update_state(&inner, |s| {
                    s.pushed_total = s.pushed_total.saturating_add(pushed);
                    s.last_run_at = Some(at.clone());
                    s.last_error = None;
                });
                Ok(AutoPushReport {
                    status: if pushed > 0 { "pushed" } else { "no_changes" }.into(),
                    pushed: u32_of(pushed),
                    skipped: u32_of(skipped),
                    pending_more,
                    detail: None,
                    synced_at: Some(at),
                })
            })
            .await?;
        Ok(report)
    }
}
