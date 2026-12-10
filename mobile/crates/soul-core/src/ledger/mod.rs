//! 《墨》账本（DESIGN.md v0.2 §2.4）：唯一权威源，只追加。
//!
//! 闸门的校验顺序与错误码逐条照搬 v4（`organs/ledger-service.mjs` 的 `append` 加上 `db/store.mjs`
//! 的 `appendLedger`，以及 `db/schema.mjs` v6–v8 迁移里的触发器）：
//!
//! 1. `READONLY`
//! 2. `INVALID_AUDIENCE` / `INVALID_SCENE`
//! 3. `BAD_TYPE`
//! 4. `EMPTY`（正文去空白后为空）
//! 5. 写前脱敏
//! 6. `INVALID_REF`（传了就校验）/ `MO_LEAD_REF_REQUIRED`（lead 没带）
//! 7. `LEDGER_IDENTITY_REQUIRED` / `INVALID_SESSION_ID`
//! 8. `PROMISE_HUMAN_REQUIRED`
//! 9. 触发器等价规则：lead 的 `MO_LEAD_GENERATION_REQUIRED`；promise 依次 `MO_NO_LEAD`、`MO_ACTOR_REQUIRED`、
//!    `MO_NOT_CURRENT_LEAD`、`MO_PROMISE_DELEGATED`；导入行的 `MO_IMPORT_*`
//! 10. `STORE_WRITE_FAILED`
//!
//! 手机端有意偏离的地方（§0.5）：受众标签和账本行写在一起、进哈希链（仓库是旁表）；
//! 每行带 crc 和上一行的哈希（仓库靠 SQLite 触发器保证只追加）。

mod store;
mod sync;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::audience::{self, VisibilityContext};
use crate::clock::local_iso_seconds;
use crate::fsx::atomic_write;
use crate::ptr;
use crate::redact::redact_before_persist;

pub use store::{SEGMENT_SEAL_BYTES, ZERO_HASH, sha256_hex};
use store::{Manifest, SegmentStore};
pub use sync::{SyncPlan, parse_sync_page};

/// 八种类型（与 SQLite 的 CHECK 约束一致）。
pub const TYPES: [&str; 8] = ["lead", "promise", "fact", "shelved", "gain", "loss", "persona", "container"];
/// 首装种子的写入者（仓库 `SYSTEM_SEED_SESSION_ID`）。
pub const SYSTEM_SEED_SESSION_ID: &str = "00000000-0000-4000-8000-000000000001";

static CANONICAL_UUID_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:session-)?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$").unwrap()
});

/// 规范 UUID（可带 `session-` 前缀）。
pub fn is_canonical_uuid(s: &str) -> bool {
    CANONICAL_UUID_RE.is_match(s)
}

/// 账本的一行（字段名与仓库 SQLite 列名一致）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LedgerEntry {
    pub row_id: u64,
    pub t: String,
    #[serde(rename = "type")]
    pub entry_type: String,
    pub text: String,
    pub by: String,
    pub actor_session: Option<String>,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub feel: Option<String>,
    /// 落盘语义是「代写」：promise 必须为 false。
    pub by_user: bool,
    pub audience: String,
    pub scene: String,
    pub import_batch_id: Option<u64>,
    pub legacy_line: Option<u64>,
    pub legacy_raw: Option<String>,
}

impl LedgerEntry {
    pub fn is_local(&self) -> bool {
        self.import_batch_id.is_none()
    }
}

/// 追加请求（字段与仓库 `append()` 的参数一一对应）。
#[derive(Debug, Clone, Default)]
pub struct AppendRequest {
    pub entry_type: String,
    pub text: String,
    /// 写入者身份：规范 UUID，可带 `session-` 前缀。
    pub session_id: Option<String>,
    pub reference: Option<String>,
    pub feel: Option<String>,
    /// 人已确认。
    pub by_user: bool,
    /// 显式许可写 promise。与 `by_user` 一起构成 promise 的人签闸。
    pub allow_promise: bool,
    /// 代写。promise 落盘时 `by_user` 取这个值。
    pub delegated: bool,
    pub t: Option<String>,
    pub audience: Option<String>,
    pub scene: Option<String>,
    pub group_id: Option<String>,
    pub peer_id: Option<String>,
    pub source: Option<String>,
}

/// 账本错误：`code` 与仓库的错误码名完全一致。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{code}：{message}")]
pub struct LedgerError {
    pub code: &'static str,
    pub message: String,
}

fn err(code: &'static str, message: impl Into<String>) -> LedgerError {
    LedgerError { code, message: message.into() }
}

/// 首装种子用到的设备信息。
#[derive(Debug, Clone)]
pub struct SeedInfo {
    pub device_model: String,
    pub platform: String,
    pub android_api: u32,
    pub app_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedOutcome {
    pub seeded: bool,
    pub reason: Option<&'static str>,
    pub rows: Vec<u64>,
}

/// 导入批次凭据（对应 v8 的 `mo_import_batches`），存在 `ledger/import-batches.jsonl`，只追加。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportBatch {
    pub batch_id: u64,
    /// pending → done / abandoned（两阶段：先记 pending，再写行，最后记 done）。
    pub state: String,
    pub source_path: String,
    pub source_sha256: String,
    pub source_bytes: u64,
    pub physical_lines: u64,
    pub blank_lines: u64,
    pub rows_imported: u64,
    pub imported_at: String,
    pub importer: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub batch_id: u64,
    pub already_migrated: bool,
    pub rows_imported: u64,
    pub physical_lines: u64,
    pub blank_lines: u64,
    /// 跳过的行：(物理行号, 原因)。
    pub skipped: Vec<(u64, String)>,
}

/// 校验或打开时的状态，给 doctor 和界面用。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerHealth {
    pub rows: u64,
    pub segments: usize,
    pub read_only: Option<String>,
    pub recovered: Vec<String>,
}

pub struct Ledger {
    store: SegmentStore,
    batches_path: PathBuf,
    manifest: Manifest,
    entries: Vec<LedgerEntry>,
    active_bytes: Vec<u8>,
    last_hash: String,
    read_only: Option<String>,
    recovered: Vec<String>,
    batches: Vec<ImportBatch>,
}

impl Ledger {
    /// 打开账本：逐行校验；内容损坏时转为只读（不改动任何文件），IO 错误直接返回。
    pub fn open(dir: &Path, batches_path: &Path) -> io::Result<Self> {
        Self::open_with(dir, batches_path, true)
    }

    /// 整体只读时打开（引擎拿不到单写锁）：只读校验，不做任何写盘动作。
    pub fn open_read_only(dir: &Path, batches_path: &Path, reason: &str) -> io::Result<Self> {
        let mut l = Self::open_with(dir, batches_path, false)?;
        if l.read_only.is_none() {
            l.read_only = Some(reason.to_string());
        }
        Ok(l)
    }

    fn open_with(dir: &Path, batches_path: &Path, writable: bool) -> io::Result<Self> {
        let store = SegmentStore::new(dir);
        let loaded = store.load(writable)?;
        let mut ledger = Self {
            store,
            batches_path: batches_path.to_path_buf(),
            manifest: loaded.manifest,
            entries: loaded.entries,
            active_bytes: loaded.active_bytes,
            last_hash: loaded.last_hash,
            read_only: loaded.corruption,
            recovered: loaded.recovered,
            batches: Vec::new(),
        };
        if writable && ledger.read_only.is_none() {
            // 上次被杀在「写完活动段、还没封存」之间：补封存
            if ledger.active_bytes.len() >= SEGMENT_SEAL_BYTES {
                ledger.seal()?;
                ledger.recovered.push("活动段超过 64KB 但未封存，已补封存".into());
            }
            ledger.load_batches()?;
        } else if !writable && ledger.read_only.is_none() {
            // 整体只读：批次凭据只读进内存（导入行的来源标签、同步预演的去重要用），不补终态、不写盘
            ledger.batches = ledger.read_batches_lenient();
        }
        Ok(ledger)
    }

    // —— 读 ——

    pub fn len(&self) -> u64 {
        self.entries.len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[LedgerEntry] {
        &self.entries
    }

    /// `after_row` 之后的最多 `limit` 条（按行号升序）。
    pub fn page(&self, after_row: u64, limit: usize) -> &[LedgerEntry] {
        let start = (after_row as usize).min(self.entries.len());
        let end = start.saturating_add(limit).min(self.entries.len());
        &self.entries[start..end]
    }

    pub fn get(&self, row_id: u64) -> Option<&LedgerEntry> {
        self.entries.get((row_id as usize).checked_sub(1)?)
    }

    /// 当前主导：最后一条**本机**写入的 lead（导入的历史 lead 永远不参与，v8 口径）。
    pub fn current_lead(&self) -> Option<&LedgerEntry> {
        self.entries.iter().rev().find(|e| e.entry_type == "lead" && e.is_local())
    }

    /// 回取 `墨:<n>`：先按行号，找不到再按导入时的原始行号（与仓库 traceRef 一致）。
    pub fn resolve_mo(&self, n: u64) -> Option<&LedgerEntry> {
        self.get(n).or_else(|| self.entries.iter().find(|e| e.legacy_line == Some(n)))
    }

    pub fn health(&self) -> LedgerHealth {
        LedgerHealth {
            rows: self.len(),
            segments: self.manifest.segments.len(),
            read_only: self.read_only.clone(),
            recovered: self.recovered.clone(),
        }
    }

    pub fn read_only(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    /// 存储不足等原因把账本切成只读（账本只读这一级，§2.12）。
    pub fn set_read_only(&mut self, reason: impl Into<String>) {
        self.read_only = Some(reason.into());
    }

    pub fn batches(&self) -> &[ImportBatch] {
        &self.batches
    }

    /// 导入行如果来自记忆同步，返回来源的实例 ID（批次 `source_path = sync:<实例 ID>#<纪元>`，取 `#` 之前）；
    /// 本机行和其他导入行返回 `None`。
    pub fn sync_source(&self, e: &LedgerEntry) -> Option<&str> {
        let id = e.import_batch_id?;
        crate::memsync::source_instance(&self.batches.iter().find(|b| b.batch_id == id)?.source_path)
    }

    // —— 写 ——

    /// 追加一条（闸门顺序见模块文档）。
    pub fn append(&mut self, req: AppendRequest) -> Result<LedgerEntry, LedgerError> {
        let entry = self.check_append(&req)?;
        self.write_entries(vec![entry]).map(|mut v| v.remove(0))
    }

    fn check_append(&self, req: &AppendRequest) -> Result<LedgerEntry, LedgerError> {
        // ① 只读最先拦
        if let Some(reason) = &self.read_only {
            return Err(err("READONLY", format!("账本处于只读模式，拒绝写入：{reason}")));
        }
        // ①b 显式受众 / 场景标签严格校验
        if let Some(a) = &req.audience
            && !audience::is_valid_audience(a)
        {
            return Err(err("INVALID_AUDIENCE", format!("非法受众标签 audience: {a:?}")));
        }
        if let Some(s) = &req.scene
            && !audience::is_valid_scene(s)
        {
            return Err(err("INVALID_SCENE", format!("非法场景标签 scene: {s:?}")));
        }
        let vis = audience::infer_from_context(VisibilityContext {
            source: req.source.as_deref(),
            scene: req.scene.as_deref(),
            group_id: req.group_id.as_deref(),
            peer_id: req.peer_id.as_deref(),
            audience: req.audience.as_deref(),
        });
        // ② 类型与正文
        if !TYPES.contains(&req.entry_type.as_str()) {
            return Err(err(
                "BAD_TYPE",
                format!("未知账本类型 {:?}，允许：{}", req.entry_type, TYPES.join(" / ")),
            ));
        }
        let raw_body = req.text.trim();
        if raw_body.is_empty() {
            return Err(err("EMPTY", "账本正文 text 不能为空"));
        }
        let body = redact_before_persist(raw_body);
        // ③ ref：传了就严审；lead 必填
        let reference = match &req.reference {
            Some(r) => {
                ptr::validate_ledger_ref(r).map_err(|reason| err("INVALID_REF", reason))?;
                Some(r.clone())
            }
            None if req.entry_type == "lead" => {
                return Err(err("MO_LEAD_REF_REQUIRED", "lead 记录必须提供合法的 ref 门牌"));
            }
            None => None,
        };
        // ④ 写入者身份
        let sid = req.session_id.as_deref().map(str::trim).unwrap_or("");
        if sid.is_empty() {
            return Err(err("LEDGER_IDENTITY_REQUIRED", "写入账本必须提供完整 canonical UUID sessionId"));
        }
        if !is_canonical_uuid(sid) {
            return Err(err(
                "INVALID_SESSION_ID",
                "sessionId 必须是规范 UUID（如 session-xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx）",
            ));
        }
        // ⑤ promise 人签闸
        if req.entry_type == "promise" && !(req.by_user && req.allow_promise) {
            return Err(err(
                "PROMISE_HUMAN_REQUIRED",
                "写入 promise 必须同时具备人工确认（byUser）与显式许可（allowPromise），未授权承诺已拦截",
            ));
        }
        let feel = req.feel.as_deref().map(redact_before_persist);
        let t = req.t.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(local_iso_seconds);
        let store_by_user = if req.entry_type == "promise" { req.delegated } else { req.by_user };
        let actor = sid.strip_prefix("session-").unwrap_or(sid).to_lowercase();
        let by: String = actor.chars().take(8).collect();

        let entry = LedgerEntry {
            row_id: self.len() + 1,
            t,
            entry_type: req.entry_type.clone(),
            text: body,
            by,
            actor_session: Some(actor),
            reference,
            feel,
            by_user: store_by_user,
            audience: vis.audience,
            scene: vis.scene,
            import_batch_id: None,
            legacy_line: None,
            legacy_raw: None,
        };
        self.check_triggers(&entry)?;
        Ok(entry)
    }

    /// 对应 schema v6–v8 的触发器与 CHECK 约束。
    fn check_triggers(&self, e: &LedgerEntry) -> Result<(), LedgerError> {
        if !TYPES.contains(&e.entry_type.as_str()) {
            return Err(err("BAD_TYPE", "类型不在约束范围内"));
        }
        if e.text.trim().is_empty() {
            return Err(err("EMPTY", "text 不能为空"));
        }
        if e.by.trim().is_empty() {
            return Err(err("STORE_WRITE_FAILED", "by 不能为空"));
        }
        if e.is_local() {
            if e.legacy_line.is_some() {
                return Err(err("MO_IMPORT_BATCH_REQUIRED", "带 legacy_line 的写入必须挂导入批次"));
            }
            if e.entry_type == "lead" {
                if e.reference.as_deref().is_none_or(|r| r.trim().is_empty()) {
                    return Err(err("MO_LEAD_REF_REQUIRED", "lead 记录必须提供合法的 ref 门牌"));
                }
                if !mentions_generation(&e.text) {
                    return Err(err("MO_LEAD_GENERATION_REQUIRED", "lead 正文必须自述世代（第 N 代）"));
                }
            }
            if e.entry_type == "promise" {
                let lead = self.current_lead().ok_or_else(|| err("MO_NO_LEAD", "还没有任何本机 lead，不能写 promise"))?;
                let actor = e.actor_session.as_deref().unwrap_or("");
                if actor.trim().is_empty() {
                    return Err(err("MO_ACTOR_REQUIRED", "promise 必须带写入者 actor_session"));
                }
                if Some(actor) != lead.actor_session.as_deref() {
                    return Err(err("MO_NOT_CURRENT_LEAD", "写 promise 的会话不是当前主导"));
                }
                if e.by_user {
                    return Err(err("MO_PROMISE_DELEGATED", "promise 不能代写"));
                }
            }
        } else {
            if e.actor_session.is_some() {
                return Err(err("MO_IMPORT_ACTOR_FORBIDDEN", "导入行不许带 actor_session（绝不从 8 字符 by 反推）"));
            }
            if e.legacy_line.is_none() || e.legacy_raw.is_none() {
                return Err(err("MO_IMPORT_ROW_INCOMPLETE", "导入行必须同时带批次、legacy_line 和 legacy_raw"));
            }
        }
        Ok(())
    }

    /// 把若干条记录一次性原子写进活动段（要么全部落盘，要么一条都没有）。
    fn write_entries(&mut self, entries: Vec<LedgerEntry>) -> Result<Vec<LedgerEntry>, LedgerError> {
        let mut bytes = self.active_bytes.clone();
        let mut prev = self.last_hash.clone();
        for e in &entries {
            let (line, hash) = store::encode_line(e, &prev);
            bytes.extend_from_slice(line.as_bytes());
            bytes.push(b'\n');
            prev = hash;
        }
        self.store
            .write_active(&self.manifest, &bytes)
            .map_err(|e| err("STORE_WRITE_FAILED", format!("写入活动段失败：{e}")))?;
        self.active_bytes = bytes;
        self.last_hash = prev;
        self.entries.extend(entries.iter().cloned());
        if self.active_bytes.len() >= SEGMENT_SEAL_BYTES {
            // 封存中断时，已经落盘的记录不受影响（下次打开时会补封存）；但这一实例的内存状态可能与
            // MANIFEST 错位，所以立刻转为只读，绝不在错位的状态上继续写。
            if let Err(e) = self.seal() {
                tracing::warn!("封存活动段中断（重启后自动补完）：{e}");
                self.read_only = Some(format!("封存活动段时中断（{e}），重启后会自动补完"));
            }
        }
        Ok(entries)
    }

    fn seal(&mut self) -> io::Result<()> {
        self.store.seal(&mut self.manifest, &self.active_bytes, &self.entries, &self.last_hash)?;
        self.active_bytes.clear();
        Ok(())
    }

    /// 首装种子：账本为空时，一次原子写入 container 和 fact 两条（ref 指向 container）。幂等。
    pub fn ensure_first_install_seed(&mut self, info: &SeedInfo) -> Result<SeedOutcome, LedgerError> {
        if let Some(reason) = &self.read_only {
            return Err(err("READONLY", format!("账本处于只读模式，不写入首装种子：{reason}")));
        }
        if !self.entries.is_empty() {
            return Ok(SeedOutcome { seeded: false, reason: Some("LEDGER_NOT_EMPTY"), rows: vec![] });
        }
        let t = local_iso_seconds();
        let actor = SYSTEM_SEED_SESSION_ID.to_string();
        let by: String = actor.chars().take(8).collect();
        let base = |row_id: u64, entry_type: &str, text: String, reference: Option<String>| LedgerEntry {
            row_id,
            t: t.clone(),
            entry_type: entry_type.into(),
            text,
            by: by.clone(),
            actor_session: Some(actor.clone()),
            reference,
            feel: None,
            by_user: false,
            audience: audience::DEFAULT_AUDIENCE.into(),
            scene: audience::DEFAULT_SCENE.into(),
            import_batch_id: None,
            legacy_line: None,
            legacy_raw: None,
        };
        // android_api 为 0 表示不是安卓（iOS、鸿蒙 NEXT）：不写「android=0」，平台名已经在 platform 里。安卓上文字不变
        let android = if info.android_api > 0 { format!(" · android={}", info.android_api) } else { String::new() };
        let container = base(
            1,
            "container",
            format!(
                "首装容器登记：host={} · platform={}{android} · AgentSoul={}",
                non_empty(&info.device_model, "unknown-device"),
                non_empty(&info.platform, "android"),
                non_empty(&info.app_version, "unknown"),
            ),
            None,
        );
        let fact = base(
            2,
            "fact",
            // 不写账本的名字：首装时用户还没起名，名字以后也能改，而账本只追加、写下就不能改。
            // 底层文件名（ledger/02-墨）和门牌（墨:<行号>）是协议，照旧。
            format!("账本（分段 JSONL）初始化完成，ECHO 与账本双轨记忆体系已就绪（AgentSoul {}）", non_empty(&info.app_version, "unknown")),
            Some("墨:1".into()),
        );
        self.check_triggers(&container)?;
        self.check_triggers(&fact)?;
        let rows = self.write_entries(vec![container, fact])?.iter().map(|e| e.row_id).collect();
        Ok(SeedOutcome { seeded: true, reason: None, rows })
    }

    // —— 导入（桌面导出的 JSONL）——

    fn load_batches(&mut self) -> io::Result<()> {
        let text = match fs::read_to_string(&self.batches_path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e),
        };
        let mut records = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            match serde_json::from_str::<ImportBatch>(line) {
                Ok(b) => records.push(b),
                Err(e) => {
                    self.read_only = Some(format!("import-batches.jsonl 有坏行：{e}"));
                    return Ok(());
                }
            }
        }
        // 两阶段回执的恢复：只有 pending、没有终态的批次，按账本里实际有没有这批行来补终态
        let mut finals = Vec::new();
        for b in &records {
            if b.state != "pending" {
                continue;
            }
            let done = records.iter().any(|x| x.batch_id == b.batch_id && x.state != "pending");
            if done {
                continue;
            }
            let rows = self.entries.iter().filter(|e| e.import_batch_id == Some(b.batch_id)).count() as u64;
            let state = if rows == b.rows_imported {
                "done"
            } else if rows == 0 {
                "abandoned"
            } else {
                self.read_only = Some(format!("导入批次 {} 只写进了 {rows}/{} 行", b.batch_id, b.rows_imported));
                return Ok(());
            };
            finals.push(ImportBatch { state: state.into(), ..b.clone() });
            self.recovered.push(format!("导入批次 {} 补记为 {state}", b.batch_id));
        }
        records.extend(finals.iter().cloned());
        if !finals.is_empty() {
            self.write_batches(&records)?;
        }
        self.batches = records;
        Ok(())
    }

    /// 只读打开时用：能解析的批次凭据都读进来，坏行跳过（不改只读原因，也不补终态）。
    fn read_batches_lenient(&self) -> Vec<ImportBatch> {
        let text = fs::read_to_string(&self.batches_path).unwrap_or_default();
        text.lines().filter_map(|l| serde_json::from_str::<ImportBatch>(l).ok()).collect()
    }

    /// 两阶段落一个导入批次：先记 pending，再原子写行，最后记 done。`rows` 已经过触发器校验。
    fn commit_batch(&mut self, batch: ImportBatch, rows: Vec<LedgerEntry>) -> Result<Vec<LedgerEntry>, LedgerError> {
        let mut records = self.batches.clone();
        records.push(batch.clone());
        self.write_batches(&records).map_err(|e| err("STORE_WRITE_FAILED", e.to_string()))?;
        self.batches = records.clone();
        let written = self.write_entries(rows)?;
        records.push(ImportBatch { state: "done".into(), ..batch });
        self.write_batches(&records).map_err(|e| err("STORE_WRITE_FAILED", e.to_string()))?;
        self.batches = records;
        Ok(written)
    }

    fn write_batches(&self, records: &[ImportBatch]) -> io::Result<()> {
        let mut out = String::new();
        for r in records {
            out.push_str(&serde_json::to_string(r).map_err(io::Error::other)?);
            out.push('\n');
        }
        if let Some(dir) = self.batches_path.parent() {
            fs::create_dir_all(dir)?;
        }
        atomic_write(&self.batches_path, out.as_bytes())
    }

    /// 导入一份桌面导出的 JSONL：批次凭据只追加、`source_sha256` 不许重复（重复即 alreadyMigrated）；
    /// 导入行不带 actor_session，必须带 legacy_line / legacy_raw，不参与 lead 与 promise 闸门。
    pub fn import_legacy_jsonl(&mut self, source_path: &str, bytes: &[u8], importer: &str) -> Result<ImportReport, LedgerError> {
        if let Some(reason) = &self.read_only {
            return Err(err("READONLY", format!("账本处于只读模式，拒绝导入：{reason}")));
        }
        if source_path.trim().is_empty() || importer.trim().is_empty() {
            return Err(err("INVALID_INPUT", "source_path 与 importer 都不能为空"));
        }
        let sha = sha256_hex(bytes);
        if let Some(b) = self.batches.iter().find(|b| b.source_sha256 == sha && b.state == "done") {
            return Ok(ImportReport {
                batch_id: b.batch_id,
                already_migrated: true,
                rows_imported: b.rows_imported,
                physical_lines: b.physical_lines,
                blank_lines: b.blank_lines,
                skipped: vec![],
            });
        }
        let text = std::str::from_utf8(bytes).map_err(|_| err("IMPORT_NOT_UTF8", "源文件不是 UTF-8"))?;
        let batch_id = self.batches.iter().map(|b| b.batch_id).max().unwrap_or(0) + 1;
        let mut lines: Vec<&str> = text.split('\n').collect();
        if text.ends_with('\n') {
            lines.pop();
        }
        let physical_lines = lines.len() as u64;
        let mut blank_lines = 0;
        let mut skipped = Vec::new();
        let mut rows = Vec::new();
        for (i, raw) in lines.iter().enumerate() {
            let line_no = i as u64 + 1;
            if raw.trim().is_empty() {
                blank_lines += 1;
                continue;
            }
            let obj: serde_json::Value = match serde_json::from_str(raw) {
                Ok(v @ serde_json::Value::Object(_)) => v,
                _ => {
                    skipped.push((line_no, "不是 JSON 对象".into()));
                    continue;
                }
            };
            let s = |k: &str| obj.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
            let Some(entry_type) = s("type").filter(|t| TYPES.contains(&t.as_str())) else {
                skipped.push((line_no, "type 缺失或不在八种类型内".into()));
                continue;
            };
            let Some(text) = s("text").or_else(|| s("概要")).or_else(|| s("summary")) else {
                skipped.push((line_no, "正文（text / 概要 / summary）为空".into()));
                continue;
            };
            let audience = match obj.get("audience").and_then(|v| v.as_str()) {
                Some(a) if !audience::is_valid_audience(a) => return Err(err("INVALID_AUDIENCE", format!("第 {line_no} 行受众标签非法"))),
                Some(a) => a.to_string(),
                None => audience::DEFAULT_AUDIENCE.into(),
            };
            let scene = match obj.get("scene").and_then(|v| v.as_str()) {
                Some(sc) if !audience::is_valid_scene(sc) => return Err(err("INVALID_SCENE", format!("第 {line_no} 行场景标签非法"))),
                Some(sc) => sc.to_string(),
                None => audience::DEFAULT_SCENE.into(),
            };
            rows.push(LedgerEntry {
                row_id: 0,
                t: s("t").unwrap_or_default(),
                entry_type,
                text,
                by: s("by").unwrap_or_else(|| "legacy".into()),
                actor_session: None,
                reference: s("ref"),
                feel: s("feel"),
                by_user: obj.get("byUser").and_then(|v| v.as_bool()).unwrap_or(false),
                audience,
                scene,
                import_batch_id: Some(batch_id),
                legacy_line: Some(line_no),
                legacy_raw: Some((*raw).to_string()),
            });
        }
        if rows.is_empty() {
            return Err(err("IMPORT_EMPTY", "源文件里没有可导入的行"));
        }
        let first_row = self.len() + 1;
        for (i, r) in rows.iter_mut().enumerate() {
            r.row_id = first_row + i as u64;
            self.check_triggers(r)?;
        }
        let batch = ImportBatch {
            batch_id,
            state: "pending".into(),
            source_path: source_path.trim().into(),
            source_sha256: sha,
            source_bytes: bytes.len() as u64,
            physical_lines,
            blank_lines,
            rows_imported: rows.len() as u64,
            imported_at: local_iso_seconds(),
            importer: importer.trim().into(),
        };
        // 两阶段：pending → 行 → done
        let written = self.commit_batch(batch, rows)?;
        Ok(ImportReport {
            batch_id,
            already_migrated: false,
            rows_imported: written.len() as u64,
            physical_lines,
            blank_lines,
            skipped,
        })
    }

    // —— 导出（衍生物：给桌面导入用的单文件 JSONL，可删可重建）——

    pub fn export_jsonl(&self) -> Vec<u8> {
        #[derive(Serialize)]
        struct Exported<'a> {
            t: &'a str,
            by: &'a str,
            #[serde(rename = "type")]
            entry_type: &'a str,
            text: &'a str,
            #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
            reference: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            feel: Option<&'a str>,
            #[serde(rename = "byUser", skip_serializing_if = "std::ops::Not::not")]
            by_user: bool,
            audience: &'a str,
            scene: &'a str,
        }
        let mut out = Vec::new();
        for e in &self.entries {
            let x = Exported {
                t: &e.t,
                by: &e.by,
                entry_type: &e.entry_type,
                text: &e.text,
                reference: e.reference.as_deref(),
                feel: e.feel.as_deref(),
                by_user: e.by_user,
                audience: &e.audience,
                scene: &e.scene,
            };
            out.extend_from_slice(serde_json::to_string(&x).expect("可序列化").as_bytes());
            out.push(b'\n');
        }
        out
    }
}

/// 仓库的判定是 `text LIKE '%第%代%'`：出现「第」，并且在它后面出现「代」。
pub fn mentions_generation(text: &str) -> bool {
    text.find('第').is_some_and(|i| text[i + '第'.len_utf8()..].contains('代'))
}

/// 电脑端方舟的 `mo-ledger.jsonl`（`soul-ark.mjs` 里 `SELECT * FROM mo_ledger` 逐行 `JSON.stringify`）转成
/// [`Ledger::import_legacy_jsonl`] 认得的样子（FFI 17 `arkRestore`，完整性审计 R-08 / R-38）。导入器本身不改。
///
/// 两边只差一处：电脑端的人签是 SQLite 整数列 `by_user`（0 / 1），导入器读的是布尔 `byUser`。所以只做一件事：
/// `by_user` 为 1（或 true）、又没有 `byUser` 的行，在开头的 `{` 后面插入 `"byUser":true,`。别的字节一个不动：
/// `row_id`、`actor_session`、`legacy_line`、`import_batch_id` 这些列导入器本来就不读（导入行一律不带写入者），
/// 整行进 `legacy_raw`，电脑端的行号还查得到；受众旁表不进方舟，导入后按默认记为 `self`。
/// 开头的 UTF-8 BOM 去掉；空行、坏行原样留着，交给导入器按原来的规则跳过。
/// 结果逐字节确定：同一个文件转几次都一样，导入批次按 sha256 去重照样成立。
pub fn desktop_ark_to_legacy(bytes: &[u8]) -> Vec<u8> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut out = Vec::with_capacity(bytes.len() + 64);
    for (i, line) in bytes.split(|b| *b == b'\n').enumerate() {
        if i > 0 {
            out.push(b'\n');
        }
        let brace = if desktop_human_signed(line) { line.iter().position(|b| *b == b'{') } else { None };
        match brace {
            Some(at) => {
                out.extend_from_slice(&line[..=at]);
                out.extend_from_slice(br#""byUser":true,"#);
                out.extend_from_slice(&line[at + 1..]);
            }
            None => out.extend_from_slice(line),
        }
    }
    out
}

/// 电脑端的人签行：JSON 对象，`by_user` 为 1 或 true，而且还没有 `byUser`。
fn desktop_human_signed(line: &[u8]) -> bool {
    match serde_json::from_slice::<serde_json::Value>(line) {
        Ok(serde_json::Value::Object(o)) => {
            !o.contains_key("byUser")
                && match o.get("by_user") {
                    Some(serde_json::Value::Number(n)) => n.as_u64() == Some(1),
                    Some(serde_json::Value::Bool(b)) => *b,
                    _ => false,
                }
        }
        _ => false,
    }
}

fn non_empty<'a>(s: &'a str, fallback: &'a str) -> &'a str {
    let t = s.trim();
    if t.is_empty() { fallback } else { t }
}

#[cfg(test)]
mod tests;
