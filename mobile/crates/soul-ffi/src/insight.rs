//! 账本与洞察（FFI 17，UI-CONTRACT §1.17 F）：`ledgerStats`、日记、续接预览与记录、自主状态、待办、六层、SELF 预算、存储占用、会话诊断。
//!
//! 薄桥：统计、续接、自主判定、SELF 分块、占用统计的语义都在 soul-core（`ledger`、`continuity`、`autonomy`、
//! `echo::self_asm`、`storage`）；这里只做类型映射。日记只是按名字列目录、读文件，防穿越的规则照电脑端 `web/diary.mjs`。
//! `sessionDiagnose` 包 `soul_core::diagnose::diagnose`（dshgo 移植的判据库，和模型工具 `soul_diagnose` 共用）。

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::Value;
use soul_core::diagnose as diag;
use soul_core::{autonomy, continuity, layers, storage};
use soul_core::echo::self_asm;

use crate::engine::{Inner, SoulEngine};
use crate::error::SoulError;
use crate::types::{CheckStatus, ContinuityArm, ContinuityMode, DoctorReport};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn io_err(e: impl std::fmt::Display) -> SoulError {
    SoulError::Io { detail: e.to_string() }
}

// —— 记录 ——

/// 会话诊断的候选类型（FFI 17 `sessionDiagnose`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum DiagKind {
    /// 绕圈：同一个工具调用连续失败 ≥ 3 次，中间没换办法。
    Spin,
    /// 空转：连续 ≥ 4 条几乎没有内容的助手输出。
    Empty,
    /// 重复：同一大段文字（≥ 400 字）出现 ≥ 3 次。
    Repeat,
    /// 重影：同一个 seq 被写了多次（存储层的疤）。
    Dup,
}

impl From<DiagKind> for diag::DiagKind {
    fn from(k: DiagKind) -> Self {
        match k {
            DiagKind::Spin => diag::DiagKind::Spin,
            DiagKind::Empty => diag::DiagKind::Empty,
            DiagKind::Repeat => diag::DiagKind::Repeat,
            DiagKind::Dup => diag::DiagKind::Dup,
        }
    }
}

impl From<diag::DiagKind> for DiagKind {
    fn from(k: diag::DiagKind) -> Self {
        match k {
            diag::DiagKind::Spin => DiagKind::Spin,
            diag::DiagKind::Empty => DiagKind::Empty,
            diag::DiagKind::Repeat => DiagKind::Repeat,
            diag::DiagKind::Dup => DiagKind::Dup,
        }
    }
}

/// 一条诊断候选（「值得看一眼的段落」，不是判决）。
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DiagFinding {
    pub session_id: String,
    pub kind: DiagKind,
    pub from_seq: u64,
    pub to_seq: u64,
    /// 门牌：跨多帧是范围门牌 `v4log:<会话>#seq=<起>-<止>`，用 `echoOpen` 打开。
    pub ptr: String,
    /// 为什么可疑（中文一句话）。
    pub summary: String,
    /// 影响大小，排序用（等于 `count`）。
    pub score: f64,
    /// 涉及几次：绕圈 / 空转 / 重复的条数，重影多写的帧数。
    pub count: u32,
    /// 样本：绕圈是调用指纹，重复是文本指纹（截短）；别的类型为 null。
    pub sample: Option<String>,
    /// 只有 `Dup` 有：最近 30 分钟内还在发生。别的类型为 null。
    pub alive: Option<bool>,
}

impl From<diag::Finding> for DiagFinding {
    fn from(f: diag::Finding) -> Self {
        Self {
            session_id: f.session_id,
            kind: f.kind.into(),
            from_seq: f.from_seq,
            to_seq: f.to_seq,
            ptr: f.ptr,
            summary: f.summary,
            score: f.score,
            count: f.count,
            sample: f.sample,
            alive: f.alive,
        }
    }
}

/// 读会话、跑判据（在阻塞线程上）。给了完整 id 而会话在归档区，就用归档区的存储（`diagnose` 只在传进去的那一区里挑会话）。
fn run_diagnose(inner: &Inner, session_id: Option<String>, kind: Option<DiagKind>, limit: u32) -> Result<Vec<DiagFinding>, SoulError> {
    let sid = session_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let store = match sid.as_deref() {
        Some(s) if !inner.sessions.exists(s) && inner.archive.exists(s) => &inner.archive,
        _ => &inner.sessions,
    };
    let found = diag::diagnose(store, sid.as_deref(), kind.map(Into::into), limit as usize).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => SoulError::NotFound { what: e.to_string() },
        io::ErrorKind::InvalidInput => SoulError::invalid("INVALID_INPUT", "sessionId", e.to_string()),
        _ => io_err(e),
    })?;
    Ok(found.into_iter().map(DiagFinding::from).collect())
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TypeCount {
    pub entry_type: String,
    pub count: u64,
}

/// 账本统计和未结事项。「未结」照电脑端砚台：每一条 promise、shelved 都算（账本只追加，没有「已结」标记）。
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LedgerStats {
    pub total: u64,
    pub local: u64,
    pub imported: u64,
    /// 八种类型都列出，没有的记 0。
    pub by_type: Vec<TypeCount>,
    pub first_t: Option<String>,
    pub last_t: Option<String>,
    pub open_promises: u32,
    pub open_shelved: u32,
    /// 放了 7 天以上（严格大于 7×24 小时）的 promise 和 shelved。
    pub stale_open: u32,
    pub current_lead_row: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiaryEntry {
    /// 文件名（带 `.md`），`diaryRead` 用它。
    pub name: String,
    /// 前 2KB 里的第一个一级标题；没有就取第一个非空行；再没有就是去掉 `.md` 的文件名。
    pub title: String,
    /// 修改时间，本地 ISO 8601。
    pub modified_at: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContinuityPreview {
    /// `latest_tail` / `session`，同 `ContinuityStatus.mode`。
    pub mode: String,
    /// 取材的会话；热尾模式加自定义文本时为空。
    pub session_id: Option<String>,
    pub text: String,
    pub chars: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContinuityRecord {
    pub at: String,
    /// `armed` / `consumed` / `disarmed` / `expired`。
    pub action: String,
    pub mode: Option<String>,
    /// 消费时注入进去的会话；装填、撤销、过期为空。
    pub session_id: Option<String>,
    pub chars: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AutonomyStatus {
    pub enabled: bool,
    /// 判定码：`READY`、`DISABLED`、`NO_CHANNEL`、`NO_TARGET`、`NO_ACTIVITY`、`USER_PRESENT`、`WARMUP`、
    /// `BUDGET_EXHAUSTED`、`QUIET_HOURS`、`BACKOFF`，以及 `READ_ONLY`（整体只读）、`TARGET_BUSY`（目标会话正有回合或在换气）。
    pub decision: String,
    /// 给人看的一句话。
    pub reason: String,
    /// 今天（按 UTC 换日，同预算口径）已经动了几次。
    pub runs_today: u32,
    pub daily_budget: u32,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub target_session: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TodoItem {
    pub content: String,
    /// `pending` / `in_progress` / `completed`。
    pub status: String,
    pub active_form: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LayerStatus {
    /// `echo` / `vital` / `capability` / `archive` / `ops` / `event`。
    pub id: String,
    pub name: String,
    /// 最近一次体检里这一层各检查项的综合：口径同体检总判定（有 error 即 error，否则有 warn 即 warn，否则有 ok 即 ok；
    /// pending、info 不算通过也不算失败）。各项都没真正跑过是 `Pending`；这个引擎还没体检过也是 `Pending`。
    pub health: CheckStatus,
    /// 这一层管的稀缺资源，加上最近一次体检的各状态计数。
    pub summary: String,
    /// 对应的体检项 id。
    pub checks: Vec<String>,
    /// 唯一权威源（数据根下的路径模式）。能力层不进权威源，为空。
    pub authority: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BudgetPart {
    /// `SELF.src.md` / `USER.md` / `MEMORY.md` / `分隔`。
    pub name: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SelfBudget {
    pub limit_bytes: u64,
    pub total_bytes: u64,
    /// 超了上限：心跳 S3 判 error、不写新的 SELF.md。
    pub over: bool,
    pub parts: Vec<BudgetPart>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StoragePart {
    /// `sessions` / `sessions-archive` / `ledger` / `hub/index` / `hub`（hub 下除 index 以外）/ `soul` / `events` /
    /// `config` / `workspace` / `cache` / `other`。
    pub name: String,
    pub bytes: u64,
    pub files: u64,
    /// 每部分最多数 20 万个文件，超了（或有目录读不了）为 false。
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StorageUsage {
    pub total_bytes: u64,
    pub free_bytes: Option<u64>,
    pub parts: Vec<StoragePart>,
}

// —— 最近一次体检的逐项状态 ——

/// 引擎的 `last_doctor` 只记了时间和计数；六层要逐项状态，这里另记一份。按数据根存，带上引擎打开的时刻：
/// 同一进程里关掉引擎再打开（比如还原之后），新引擎不会拿到上一个引擎的结果。
struct DoctorSnapshot {
    root: PathBuf,
    opened_at: Instant,
    at: String,
    checks: Vec<(String, CheckStatus)>,
}

static LAST_CHECKS: Mutex<Vec<DoctorSnapshot>> = Mutex::new(Vec::new());

/// `run_doctor` 出了报告就记一次。
pub(crate) fn note_doctor(inner: &Inner, report: &DoctorReport) {
    let root = inner.paths.root().to_path_buf();
    let mut all = lock(&LAST_CHECKS);
    all.retain(|s| s.root != root);
    all.push(DoctorSnapshot {
        root,
        opened_at: inner.opened_at,
        at: report.at.clone(),
        checks: report.checks.iter().map(|c| (c.id.clone(), c.status)).collect(),
    });
}

fn last_checks(inner: &Inner) -> Option<(String, Vec<(String, CheckStatus)>)> {
    lock(&LAST_CHECKS)
        .iter()
        .find(|s| s.root == inner.paths.root() && s.opened_at == inner.opened_at)
        .map(|s| (s.at.clone(), s.checks.clone()))
}

fn layer_id(id: layers::LayerId) -> &'static str {
    match id {
        layers::LayerId::Echo => "echo",
        layers::LayerId::Vital => "vital",
        layers::LayerId::Capability => "capability",
        layers::LayerId::Archive => "archive",
        layers::LayerId::Ops => "ops",
        layers::LayerId::Event => "event",
    }
}

/// 一层的综合状态（口径见 [`LayerStatus::health`]）。
fn layer_health(statuses: &[CheckStatus]) -> CheckStatus {
    [CheckStatus::Error, CheckStatus::Warn, CheckStatus::Ok, CheckStatus::Info]
        .into_iter()
        .find(|s| statuses.contains(s))
        .unwrap_or(CheckStatus::Pending)
}

fn tally(statuses: &[CheckStatus]) -> String {
    let n = |s: CheckStatus| statuses.iter().filter(|x| **x == s).count();
    [(CheckStatus::Ok, "正常"), (CheckStatus::Warn, "警告"), (CheckStatus::Error, "错误"), (CheckStatus::Pending, "待定"), (CheckStatus::Info, "说明")]
        .into_iter()
        .filter(|(s, _)| n(*s) > 0)
        .map(|(s, label)| format!("{label} {}", n(s)))
        .collect::<Vec<_>>()
        .join("、")
}

// —— 日记 ——

/// 标题只看文件开头这么多字节（照电脑端：一篇几十 KB 的日记不必为了标题整篇读）。
const DIARY_HEAD_BYTES: u64 = 2048;
const DIARY_TITLE_MAX_CHARS: usize = 120;

fn diary_dir(inner: &Inner) -> PathBuf {
    inner.paths.soul().join("50-日记")
}

/// 只收「纯文件名 + .md」（照电脑端 `safeName`，防目录穿越）：去掉首尾空白后不能为空，不能带 `/`、`\`、`..`，
/// 不能带 `: * ? " < > |` 和控制字符，`.md` 前面还得有名字。
fn safe_diary_name(raw: &str) -> Option<&str> {
    let s = raw.trim();
    if s.is_empty() || s.contains(['/', '\\']) || s.contains("..") {
        return None;
    }
    if s.chars().any(|c| c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return None;
    }
    let stem = s.len().checked_sub(3)?;
    (stem > 0 && s.get(stem..).is_some_and(|ext| ext.eq_ignore_ascii_case(".md"))).then_some(s)
}

fn clip_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max { s.to_string() } else { s.chars().take(max.saturating_sub(1)).collect::<String>() + "…" }
}

/// 从文件开头取标题：第一个一级标题（`# 标题`，同电脑端）；没有就取第一个非空行（去掉开头的 `#`）。
fn title_from_head(head: &str) -> Option<String> {
    let head = head.trim_start_matches('\u{feff}');
    let h1 = head.lines().find_map(|l| {
        let rest = l.trim_start_matches([' ', '\t']).strip_prefix('#')?;
        if !rest.starts_with([' ', '\t']) {
            return None;
        }
        let t = rest.trim();
        (!t.is_empty()).then_some(t)
    });
    let first = || head.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty());
    h1.or_else(first).map(|t| clip_chars(t, DIARY_TITLE_MAX_CHARS))
}

fn diary_title(path: &Path, name: &str) -> String {
    let mut buf = Vec::new();
    if let Ok(f) = fs::File::open(path) {
        let _ = f.take(DIARY_HEAD_BYTES).read_to_end(&mut buf);
    }
    // 2KB 可能切在一个字的中间：只用前面完整的部分
    let head = match std::str::from_utf8(&buf) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&buf[..e.valid_up_to()]).unwrap_or_default(),
    };
    title_from_head(head).unwrap_or_else(|| name[..name.len() - 3].to_string())
}

fn local_iso(t: std::time::SystemTime) -> String {
    chrono::DateTime::<chrono::Local>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

// —— 自主 ——

fn autonomy_status_of(inner: &Inner) -> AutonomyStatus {
    let settings = crate::p4::autonomy_settings_of(inner);
    let state = autonomy::load(&inner.paths);
    let now = soul_core::session::frame::now_ms();
    let local_hour = {
        use chrono::Timelike;
        chrono::Local::now().hour()
    };
    let target = autonomy::resolve_target(&settings, &inner.sessions, &inner.ledger());
    let readiness = inner.llm.readiness();
    let channel = if readiness.ready { Ok(()) } else { Err(readiness.reason.unwrap_or_else(|| "当前供应商还没配好".into())) };
    let activity = target.session_id.as_deref().and_then(|sid| lock(&inner.activity).get(sid).map(|t| now.saturating_sub(*t) as f64 / 60_000.0));
    // 干跑一次判定：只读状态、不落盘（S8 真跑时才 record_attempt / record_run）。
    // 不看 App 在不在前台：界面来问的时候 App 一定在前台，这里回答的是「退到后台以后，下一次 S8 会不会动」。
    let d = autonomy::decide(now, local_hour, &state, &settings, channel, &target, activity);
    let mut decision = autonomy::decision_code(&d, &settings, local_hour);
    let mut reason = d.reason.clone();
    if let Some(w) = &inner.whole_read_only {
        // S8 最先看的就是整体只读
        decision = "READ_ONLY";
        reason = format!("整体只读（{}），心跳和自主都不跑", w.reason);
    } else if decision == "READY"
        && let Some(sid) = d.target.as_deref()
    {
        let busy = lock(&inner.turns).values().any(|t| t.session_id == sid) || lock(&inner.s8_busy).contains_key(sid) || lock(&inner.compacting).contains(sid);
        if busy {
            decision = "TARGET_BUSY";
            reason = "目标会话正有回合在跑或正在换气，这一次不动".into();
        }
    }
    let today = autonomy::utc_date(now);
    AutonomyStatus {
        enabled: settings.enabled,
        decision: decision.into(),
        reason,
        runs_today: if state.runs_today_date.as_deref() == Some(today.as_str()) { state.runs_today } else { 0 },
        daily_budget: settings.max_runs_per_day,
        last_attempt_at: state.last_attempt.map(|a| a.at),
        last_success_at: state.last_autonomous_at,
        target_session: target.session_id,
    }
}

#[uniffi::export]
impl SoulEngine {
    /// 账本统计和未结事项。
    pub fn ledger_stats(&self) -> LedgerStats {
        let s = self.inner.ledger().stats(chrono::Utc::now().timestamp_millis());
        let small = |n: u64| u32::try_from(n).unwrap_or(u32::MAX);
        LedgerStats {
            total: s.total,
            local: s.local,
            imported: s.imported,
            by_type: s.by_type.into_iter().map(|(entry_type, count)| TypeCount { entry_type, count }).collect(),
            first_t: s.first_t,
            last_t: s.last_t,
            open_promises: small(s.open_promises),
            open_shelved: small(s.open_shelved),
            stale_open: small(s.stale_open),
            current_lead_row: s.current_lead_row,
        }
    }

    /// 书房 `50-日记/` 下的 `.md`，新改的在前。目录不存在就是空表。不跟符号链接。
    pub fn diary_list(&self) -> Vec<DiaryEntry> {
        let dir = diary_dir(&self.inner);
        let Ok(rd) = fs::read_dir(&dir) else { return vec![] };
        let mut out: Vec<(Option<std::time::SystemTime>, DiaryEntry)> = Vec::new();
        for ent in rd.flatten() {
            if !ent.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            // 列出来的名字都要能原样交给 diaryRead
            let Some(name) = ent.file_name().to_str().filter(|n| safe_diary_name(n) == Some(*n)).map(str::to_string) else { continue };
            let Ok(meta) = ent.metadata() else { continue };
            let mtime = meta.modified().ok();
            out.push((
                mtime,
                DiaryEntry { title: diary_title(&ent.path(), &name), modified_at: mtime.map(local_iso).unwrap_or_default(), bytes: meta.len(), name },
            ));
        }
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        out.into_iter().map(|(_, e)| e).collect()
    }

    /// 读一篇日记的全文。名字不合规报 `Invalid(BAD_NAME, field = name)`，不存在报 `NotFound`。
    pub fn diary_read(&self, name: String) -> Result<String, SoulError> {
        self.inner.alive()?;
        let bad = || SoulError::invalid("BAD_NAME", "name", "文件名不合法：只收「纯文件名 + .md」，不许带路径分隔符或 ..");
        let clean = safe_diary_name(&name).ok_or_else(bad)?;
        // 纵深防御：再走一遍沙盒解析（拒绝途经符号链接）
        let path = soul_core::paths::resolve_inside(self.inner.paths.root(), &format!("soul/50-日记/{clean}")).map_err(|_| bad())?;
        let not_found = || SoulError::NotFound { what: format!("日记 {clean}") };
        match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err(not_found()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(not_found()),
            Err(e) => return Err(io_err(e)),
        }
        let bytes = fs::read(&path).map_err(|e| if e.kind() == io::ErrorKind::NotFound { not_found() } else { io_err(e) })?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// 装填前先看看会续上什么：和 `continuityArm` 同一套取材与校验，一个字节都不写。
    pub fn continuity_preview(&self, arm: ContinuityArm) -> Result<ContinuityPreview, SoulError> {
        self.inner.alive()?;
        let mode = match arm.mode {
            ContinuityMode::RecentTail => continuity::Mode::RecentTail,
            ContinuityMode::Session { session_id } => continuity::Mode::Session(session_id),
            ContinuityMode::Card => return Err(SoulError::invalid("CARD_NOT_YET", "mode", "认识卡续接在 P7（依赖语义召回）")),
        };
        let spec = continuity::ArmSpec { mode, rounds: arm.rounds, max_chars: arm.max_chars, ttl_minutes: arm.ttl_minutes, custom_text: arm.custom_text };
        match continuity::plan(&self.inner.paths, &self.inner.sessions, &spec) {
            Ok(p) => Ok(ContinuityPreview { chars: u32::try_from(p.text.chars().count()).unwrap_or(u32::MAX), mode: p.mode, session_id: p.session_id, text: p.text }),
            Err(continuity::ContinuityError::Invalid(m)) => Err(SoulError::invalid("CONTINUITY_INVALID", "arm", m)),
            Err(continuity::ContinuityError::Io(e)) => Err(io_err(e)),
        }
    }

    /// 装填、消费、撤销、过期的记录，新的在前。`limit` 取 1..=500。读不到日志就是空表。
    pub fn continuity_history(&self, limit: u32) -> Vec<ContinuityRecord> {
        continuity::history(&self.inner.paths, limit.clamp(1, 500) as usize)
            .unwrap_or_default()
            .into_iter()
            .map(|r| ContinuityRecord { at: r.at, action: r.action.into(), mode: r.mode, session_id: r.session_id, chars: r.chars })
            .collect()
    }

    /// 现在会不会主动找你、为什么（`autonomy::decide` 干跑一次，不落盘）。
    pub fn autonomy_status(&self) -> AutonomyStatus {
        autonomy_status_of(&self.inner)
    }

    /// 这个会话的待办（模型用 `todo_write` 写的 `sessions/<会话>/todo.json`）。活动区、归档区都找；
    /// 会话不存在报 `NotFound`；还没写过待办是空表；文件坏了报 `Io`。
    pub fn todos(&self, session_id: String) -> Result<Vec<TodoItem>, SoulError> {
        self.inner.alive()?;
        let Some((store, _)) = crate::p5::store_for(&self.inner, &session_id) else {
            return Err(SoulError::NotFound { what: format!("会话 {session_id}") });
        };
        let path = store.dir(&session_id).map_err(io_err)?.join(soul_core::tools::todo::TODO_FILE);
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(io_err(e)),
        };
        let v: Value = serde_json::from_str(&text).map_err(|e| io_err(format!("待办文件坏了：{e}")))?;
        let s = |t: &Value, k: &str| t.get(k).and_then(Value::as_str).map(str::to_string);
        Ok(v["todos"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|t| TodoItem {
                        content: s(t, "content").unwrap_or_default(),
                        status: s(t, "status").unwrap_or_else(|| "pending".into()),
                        active_form: s(t, "activeForm").or_else(|| s(t, "active_form")).filter(|a| !a.trim().is_empty()),
                    })
                    .collect()
            })
            .unwrap_or_default())
    }

    /// 六层的健康状况，取自这个引擎最近一次 `runDoctor`。
    pub fn layers_status(&self) -> Vec<LayerStatus> {
        let last = last_checks(&self.inner);
        layers::LAYERS
            .iter()
            .map(|l| {
                let checks: Vec<String> = l.failure_modes.iter().map(|f| f.check_id.to_string()).collect();
                let (health, tail) = match &last {
                    None => (CheckStatus::Pending, "还没体检过".to_string()),
                    Some((at, items)) => {
                        let statuses: Vec<CheckStatus> = checks
                            .iter()
                            .map(|id| items.iter().find(|(x, _)| x == id).map(|(_, s)| *s).unwrap_or(CheckStatus::Pending))
                            .collect();
                        (layer_health(&statuses), format!("最近一次体检（{at}）：{}", tally(&statuses)))
                    }
                };
                LayerStatus {
                    id: layer_id(l.id).into(),
                    name: format!("{} {}", l.id.roman(), l.name),
                    health,
                    summary: format!("{}。{tail}", l.resource),
                    checks,
                    authority: match l.authority {
                        layers::Authority::Decls(d) => d.iter().map(|s| s.to_string()).collect(),
                        layers::Authority::NotApplicable { .. } => vec![],
                    },
                }
            })
            .collect()
    }

    /// SELF 各块用了多少字节（上限 12288，超了心跳 S3 判 error、不截断）。
    pub fn self_budget(&self) -> SelfBudget {
        let paths = &self.inner.paths;
        let total = self_asm::render(paths).len() as u64;
        let limit = self_asm::SELF_BUDGET_BYTES as u64;
        SelfBudget {
            limit_bytes: limit,
            total_bytes: total,
            over: total > limit,
            parts: self_asm::parts(paths).into_iter().map(|(name, bytes)| BudgetPart { name: name.into(), bytes: bytes as u64 }).collect(),
        }
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl SoulEngine {
    /// 数据目录各部分占用。遍历磁盘放在阻塞线程上；每部分最多数 20 万个文件。
    pub async fn storage_usage(&self) -> StorageUsage {
        let paths = self.inner.paths.clone();
        match self.inner.rt().spawn_blocking(move || storage::usage(&paths, storage::FILE_LIMIT)).await {
            Ok(u) => StorageUsage {
                total_bytes: u.total_bytes,
                free_bytes: u.free_bytes,
                parts: u.parts.into_iter().map(|p| StoragePart { name: p.name.into(), bytes: p.bytes, files: p.files, complete: p.complete }).collect(),
            },
            Err(e) => {
                log::warn!("存储占用统计任务异常结束：{e}");
                StorageUsage { total_bytes: 0, free_bytes: None, parts: vec![] }
            }
        }
    }

    /// 回看会话，找绕圈、空转、重复、重影（只读，不动任何东西）。和模型工具 `soul_diagnose` 同一套判据。
    /// - `session_id` 为空：取最近更新的会话；给了：先按完整 id 找（活动区、归档区都行），再按片段找（只认唯一的一个）；
    /// - `kind` 为空表示全部类型；`limit` 夹在 1..=100；结果按影响大小排。
    /// 找不到会话报 `NotFound`（片段对上好几个时，错误信息里带候选）。
    pub async fn session_diagnose(&self, session_id: Option<String>, kind: Option<DiagKind>, limit: u32) -> Result<Vec<DiagFinding>, SoulError> {
        self.inner.alive()?;
        let inner: Arc<Inner> = self.inner.clone();
        let task = self.inner.rt().spawn_blocking(move || run_diagnose(&inner, session_id, kind, limit));
        task.await.map_err(|e| SoulError::internal(format!("诊断任务异常结束：{e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diary_names_are_plain_md_only() {
        for ok in ["2026-12-01.md", "随笔.MD", " 带空格.md ", "a.b.md"] {
            assert!(safe_diary_name(ok).is_some(), "应接受 {ok:?}");
        }
        for bad in ["", "   ", ".md", "a.txt", "a.md.txt", "../a.md", "a/b.md", "a\\b.md", "..md", "a..md", "C:a.md", "a?.md", "a\0.md", "a\n.md", "日记"] {
            assert!(safe_diary_name(bad).is_none(), "应拒绝 {bad:?}");
        }
    }

    #[test]
    fn diary_title_rules() {
        assert_eq!(title_from_head("\u{feff}\n\n# 十二月一日 \n正文").as_deref(), Some("十二月一日"));
        assert_eq!(title_from_head("前言一句\n# 标题在后面").as_deref(), Some("标题在后面"), "一级标题优先");
        assert_eq!(title_from_head("## 二级标题\n正文").as_deref(), Some("二级标题"), "没有一级标题取第一个非空行");
        assert_eq!(title_from_head("\n  \n第一行正文\n").as_deref(), Some("第一行正文"));
        assert_eq!(title_from_head("#\n#   \n"), None);
        assert_eq!(title_from_head(&"长".repeat(300)).unwrap().chars().count(), DIARY_TITLE_MAX_CHARS);
    }

    #[test]
    fn layer_health_follows_doctor_overall() {
        use CheckStatus::*;
        assert_eq!(layer_health(&[Ok, Pending, Info]), Ok, "跳过和说明不拉低");
        assert_eq!(layer_health(&[Ok, Warn, Pending]), Warn);
        assert_eq!(layer_health(&[Warn, Error]), Error);
        assert_eq!(layer_health(&[Pending, Pending]), Pending, "都没真正跑过");
        assert_eq!(layer_health(&[Info]), Info);
        assert_eq!(tally(&[Ok, Ok, Pending]), "正常 2、待定 1");
    }
}
