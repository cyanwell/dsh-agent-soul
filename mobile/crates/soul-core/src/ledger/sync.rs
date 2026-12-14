//! 记忆同步的账本这一侧（`MEMSYNC-PROTOCOL.md` 第 2–4 节）：导出页 [`Ledger::export_sync_page`]、
//! 导入页 [`Ledger::import_sync_page`]（与 `import_legacy_jsonl` 并列，复用同一套导入批次和触发器规则）。
//!
//! - 导出只发**本机行**（`is_local()`）里的 `fact` / `gain` / `loss` / `shelved`，受众 `self|owner|public`、
//!   场景 `direct|system`；导入行永不出站，这样 A→B→A 的回声在结构上就不会发生。
//! - 导入一律落成导入行：一页一个批次（`source_path = sync:<对端实例 ID>#<对端首行指纹前 12 位>`，`importer = memsync/1`），
//!   `legacy_line = 对端 row`，不带 `actor_session`，不参与 lead / promise 判定。
//! - 纪元（`firstRowHash` 变了报 `MEMSYNC_ORIGIN_CHANGED`）由调用方（soul-ffi 的状态文件）判定，这里不记。
//!
//! 与协议的两处补充（协议没规定、又必须有个去处的情况）：
//! - 导出时单独一行序列化后就超过页上限（48 KB）的，放进 `skipped`，原因 `TOO_LARGE`，否则游标会永远卡在这一行；
//! - 导入时正文为空的行，原因 `EMPTY`（账本不收空正文）。

use std::collections::{HashMap, HashSet};

use super::{ImportBatch, Ledger, LedgerEntry, LedgerError, SYSTEM_SEED_SESSION_ID, err, sha256_hex};
use crate::clock::local_iso_seconds;
use crate::export::secret_hit;
use crate::memsync::{
    FORMAT, IMPORTER, LIMIT_MAX, PAGE_MAX_BYTES, SOURCE_PREFIX, SYNC_AUDIENCES, SYNC_SCENES, SYNC_TYPES, SyncImportReport, SyncOrigin, SyncPage,
    SyncRow, SyncSkip, first_row_hash, is_instance_id, is_row_hash, source_path,
};
use crate::redact::redact_before_persist;

/// 解析收到的一页：不是 JSON、缺字段、`format` 不对、`origin.instanceId` 不是 32 位十六进制，一律 `MEMSYNC_BAD_PAGE`。
pub fn parse_sync_page(raw: &[u8]) -> Result<SyncPage, LedgerError> {
    let page: SyncPage = serde_json::from_slice(raw).map_err(|e| err("MEMSYNC_BAD_PAGE", format!("页解析不了：{e}")))?;
    check_page_header(&page)?;
    Ok(page)
}

fn check_page_header(page: &SyncPage) -> Result<(), LedgerError> {
    if page.format != FORMAT {
        return Err(err("MEMSYNC_BAD_PAGE", format!("format 应为 {FORMAT}，收到 {:?}", page.format)));
    }
    if !is_instance_id(&page.origin.instance_id) {
        return Err(err("MEMSYNC_BAD_PAGE", "origin.instanceId 不是 32 位小写十六进制"));
    }
    let frh = &page.origin.first_row_hash;
    if !frh.is_empty() && !is_row_hash(frh) {
        return Err(err("MEMSYNC_BAD_PAGE", "origin.firstRowHash 应为空串或 64 位小写十六进制"));
    }
    if frh.is_empty() && !page.rows.is_empty() {
        // 空串表示对端账本是空的；有行却没有纪元，导入批次就没法带上纪元
        return Err(err("MEMSYNC_BAD_PAGE", "页里有行，origin.firstRowHash 却是空串"));
    }
    if page.next < page.after {
        return Err(err("MEMSYNC_BAD_PAGE", "next 比 after 还小"));
    }
    Ok(())
}

/// 一行在导出端的去向。
enum Outgoing {
    /// 导入行、类型或受众 / 场景不在白名单：只计数。
    Filtered,
    /// 密钥命中：进 `skipped`。
    Secret,
    Row(Box<SyncRow>),
}

fn outgoing(e: &LedgerEntry, secrets: &[&str]) -> Outgoing {
    if !e.is_local()
        // 首装种子（「账本初始化完成…」）是本机的安装记录，推到对端只是噪音（协议第 3 节，12-10 补）。
        // 手机端只有首装种子用这个写入者，按写入者排除即可（电脑端不行：那边它也是没有会话时的默认写入者）
        || e.actor_session.as_deref() == Some(SYSTEM_SEED_SESSION_ID)
        || !SYNC_TYPES.contains(&e.entry_type.as_str())
        || !SYNC_AUDIENCES.contains(&e.audience.as_str())
        || !SYNC_SCENES.contains(&e.scene.as_str())
    {
        return Outgoing::Filtered;
    }
    // 写前脱敏（本机行落盘前已经过一遍；这里再过一遍，规则以后变严时老行也不会漏）
    let text = redact_before_persist(&e.text);
    let feel = e.feel.as_deref().map(redact_before_persist);
    if secret_hit(&text, secrets) || feel.as_deref().is_some_and(|f| secret_hit(f, secrets)) {
        return Outgoing::Secret;
    }
    let mut row = SyncRow {
        row: e.row_id,
        t: e.t.clone(),
        entry_type: e.entry_type.clone(),
        text,
        // 墨:<k> 原样保留（由接收方改写），其他前缀一律置空（file: 含本机路径，log:/session: 对端解析不到）
        reference: e.reference.clone().filter(|r| r.starts_with("墨:")),
        feel,
        by: Some(e.by.clone()).filter(|b| !b.trim().is_empty()),
        audience: e.audience.clone(),
        scene: e.scene.clone(),
        hash: String::new(),
    };
    row.hash = row.computed_hash();
    Outgoing::Row(Box::new(row))
}

fn json_len<T: serde::Serialize>(v: &T) -> usize {
    serde_json::to_vec(v).map(|b| b.len()).unwrap_or(usize::MAX / 4)
}

/// 导入前算好的计划（不写盘）：预演和真正落库共用。
#[derive(Debug, Clone)]
pub struct SyncPlan {
    pub source_path: String,
    pub source_sha256: String,
    /// 这一页（按原始字节）已经导入过。
    pub replayed: bool,
    /// 要落库的行（`row_id` 已按落库顺序编好）。
    pub rows: Vec<LedgerEntry>,
    pub skipped: Vec<SyncSkip>,
    pub last_row: u64,
}

impl Ledger {
    /// 首行指纹：row 最小的那一行（不管是不是本机写的）；账本为空是空串。
    pub fn first_row_hash(&self) -> String {
        self.entries.first().map(|e| first_row_hash(&e.t, &e.entry_type, &e.text)).unwrap_or_default()
    }

    /// 生成一页导出（第 2、3 节）。只读，不写任何东西。
    ///
    /// - 从 `after` 之后最多扫描 `limit` 行（1..=500）；序列化后的整页不超过 `max_bytes`（最多 48 KB，传 0 取 48 KB）。
    /// - `next` = 扫描到的最后一行（被过滤的也算）；放不下的行不算扫描过，留给下一页。
    /// - `origin.firstRowHash` 按本账本重算，调用方给的值不用。
    pub fn export_sync_page(&self, after: u64, limit: usize, max_bytes: usize, secrets: &[&str], origin: &SyncOrigin) -> SyncPage {
        let limit = limit.clamp(1, LIMIT_MAX);
        let max_bytes = if max_bytes == 0 { PAGE_MAX_BYTES } else { max_bytes.min(PAGE_MAX_BYTES) };
        let mut page = SyncPage {
            format: FORMAT.into(),
            origin: SyncOrigin { first_row_hash: self.first_row_hash(), ..origin.clone() },
            after,
            next: after,
            has_more: false,
            rows: Vec::new(),
            skipped: Vec::new(),
            filtered: 0,
        };
        // 页头本身的字节数，再留出 next / filtered / hasMore 变长的余量；之后每加一项加上它的字节数和一个逗号
        let mut size = json_len(&page) + 48;
        for e in self.page(after, limit) {
            let (item_len, item) = match outgoing(e, secrets) {
                Outgoing::Filtered => {
                    page.filtered += 1;
                    page.next = e.row_id;
                    continue;
                }
                Outgoing::Secret => {
                    let s = SyncSkip { row: e.row_id, reason: "SECRET".into() };
                    (json_len(&s) + 1, Err(s))
                }
                Outgoing::Row(r) => (json_len(&*r) + 1, Ok(r)),
            };
            if size + item_len > max_bytes {
                if page.rows.is_empty() && page.skipped.is_empty() {
                    // 单独一行就放不下：报出来并越过它，否则游标永远卡在这里
                    page.skipped.push(SyncSkip { row: e.row_id, reason: "TOO_LARGE".into() });
                    page.next = e.row_id;
                    continue;
                }
                break;
            }
            size += item_len;
            match item {
                Ok(r) => page.rows.push(*r),
                Err(s) => page.skipped.push(s),
            }
            page.next = e.row_id;
        }
        page.has_more = page.next < self.len();
        page
    }

    /// 算出一页导入的计划（第 4 节第 1、3–5 步），不写盘。整体只读时预演用它。
    pub fn plan_sync_import(&self, raw: &[u8], page: &SyncPage, self_instance_id: &str, secrets: &[&str]) -> Result<SyncPlan, LedgerError> {
        check_page_header(page)?;
        if page.origin.instance_id == self_instance_id {
            return Err(err("MEMSYNC_SELF_LOOP", "收到的是本机自己发出的页"));
        }
        // 来源带纪元：DUP 和 墨:<k> 改写只在同一个 (实例 ID, 纪元) 里找；跨纪元的真重复由 DUP_CONTENT 挡住
        let source_path = source_path(&page.origin.instance_id, &page.origin.first_row_hash);
        let source_sha256 = sha256_hex(raw);
        let last_row = page.rows.iter().map(|r| r.row).max().unwrap_or(page.next);
        if self.batches.iter().any(|b| b.source_sha256 == source_sha256 && b.state == "done") {
            return Ok(SyncPlan { source_path, source_sha256, replayed: true, rows: vec![], skipped: vec![], last_row });
        }
        // 已导入的索引：本来源本纪元的 (对端 row → 本机 row)；任意同步来源的 (type, text)（跨来源、跨纪元比，重置后从头拉也不重复）
        let source_of: HashMap<u64, &str> = self.batches.iter().map(|b| (b.batch_id, b.source_path.as_str())).collect();
        let mut known: HashMap<u64, u64> = HashMap::new();
        let mut contents: HashSet<(String, String)> = HashSet::new();
        for e in self.entries.iter().filter(|e| !e.is_local()) {
            let Some(src) = e.import_batch_id.and_then(|id| source_of.get(&id)) else { continue };
            if !src.starts_with(SOURCE_PREFIX) {
                continue;
            }
            if *src == source_path
                && let Some(line) = e.legacy_line
            {
                known.entry(line).or_insert(e.row_id);
            }
            contents.insert((e.entry_type.clone(), e.text.clone()));
        }
        let batch_id = self.batches.iter().map(|b| b.batch_id).max().unwrap_or(0) + 1;
        let first_row = self.len() + 1;
        let mut rows: Vec<LedgerEntry> = Vec::new();
        let mut skipped = Vec::new();
        for r in &page.rows {
            let skip = |reason: &str| SyncSkip { row: r.row, reason: reason.into() };
            if !SYNC_TYPES.contains(&r.entry_type.as_str()) {
                skipped.push(skip("TYPE"));
                continue;
            }
            if !SYNC_AUDIENCES.contains(&r.audience.as_str()) || !SYNC_SCENES.contains(&r.scene.as_str()) {
                skipped.push(skip("AUDIENCE"));
                continue;
            }
            if !r.hash.eq_ignore_ascii_case(&r.computed_hash()) {
                skipped.push(skip("HASH_MISMATCH"));
                continue;
            }
            // 不信对端：再做一遍写前脱敏和密钥扫描。脱敏改动了内容也算命中——原文会进 legacy_raw，不能落盘
            let text = redact_before_persist(&r.text);
            let feel = r.feel.as_deref().map(redact_before_persist);
            if text != r.text || feel != r.feel || secret_hit(&text, secrets) || feel.as_deref().is_some_and(|f| secret_hit(f, secrets)) {
                skipped.push(skip("SECRET"));
                continue;
            }
            if text.trim().is_empty() {
                skipped.push(skip("EMPTY"));
                continue;
            }
            if known.contains_key(&r.row) {
                skipped.push(skip("DUP"));
                continue;
            }
            if contents.contains(&(r.entry_type.clone(), text.clone())) {
                skipped.push(skip("DUP_CONTENT"));
                continue;
            }
            // ref：墨:<k> 若 (来源, k) 已导入本机，改写成本机门牌；否则置空。原值在 legacy_raw 里
            let reference = r
                .reference
                .as_deref()
                .and_then(|x| x.strip_prefix("墨:"))
                .and_then(|k| k.parse::<u64>().ok())
                .and_then(|k| known.get(&k))
                .map(|local| format!("墨:{local}"));
            let row_id = first_row + rows.len() as u64;
            let entry = LedgerEntry {
                row_id,
                t: r.t.clone(),
                entry_type: r.entry_type.clone(),
                text: text.clone(),
                by: r.by.clone().filter(|b| !b.trim().is_empty()).unwrap_or_else(|| "sync".into()),
                actor_session: None,
                reference,
                feel,
                by_user: false,
                audience: r.audience.clone(),
                scene: r.scene.clone(),
                import_batch_id: Some(batch_id),
                legacy_line: Some(r.row),
                legacy_raw: Some(r.legacy_raw()),
            };
            self.check_triggers(&entry)?;
            known.insert(r.row, row_id);
            contents.insert((entry.entry_type.clone(), text));
            rows.push(entry);
        }
        Ok(SyncPlan { source_path, source_sha256, replayed: false, rows, skipped, last_row })
    }

    /// 导入收到的一页（第 4 节）：`raw` 是这一页的原始字节（整页幂等按它的 sha256），`page` 是解析好的。
    /// 一页一个导入批次、一次原子写；一行都没有可导入的就不建批次。
    pub fn import_sync_page(&mut self, raw: &[u8], page: &SyncPage, self_instance_id: &str, secrets: &[&str]) -> Result<SyncImportReport, LedgerError> {
        if let Some(reason) = &self.read_only {
            return Err(err("READONLY", format!("账本处于只读模式，拒绝导入：{reason}")));
        }
        let plan = self.plan_sync_import(raw, page, self_instance_id, secrets)?;
        let mut report = SyncImportReport { ok: true, imported: 0, skipped: plan.skipped, last_row: plan.last_row, replayed: plan.replayed };
        if plan.replayed || plan.rows.is_empty() {
            return Ok(report);
        }
        let batch = ImportBatch {
            batch_id: plan.rows[0].import_batch_id.expect("计划里的行都挂了批次"),
            state: "pending".into(),
            source_path: plan.source_path,
            source_sha256: plan.source_sha256,
            source_bytes: raw.len() as u64,
            physical_lines: page.rows.len() as u64,
            blank_lines: 0,
            rows_imported: plan.rows.len() as u64,
            imported_at: local_iso_seconds(),
            importer: IMPORTER.into(),
        };
        report.imported = self.commit_batch(batch, plan.rows)?.len() as u64;
        Ok(report)
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
