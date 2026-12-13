// src/memory/echo-hygiene.mjs —— ECHO v3.1 可逆记忆自净与历史脏库治理引擎
// ============================================================================
// 核心哲学红线（ECHO 第一性原理）：
//   1. 零 DELETE：绝不删除或改写 echo_words / mo_ledger 中的任何一行原始记忆；
//   2. 旁路隔离：所有隔离记录写入幂等旁路表 echo_hygiene_quarantine，支持按 ptr 或全量一键可逆恢复（restored_at）；
//   3. 只读安全：只读数据库连接绝不尝试建表，表缺失时优雅返回空集/零计数；
//   4. 隐私脱敏：所有扫描样例强制截断并脱敏潜在号码、邮箱与本机路径。

import { classifyEchoText } from '../db/echo-injection-guard.mjs';
import { makePtr } from '../db/ptr.mjs';

const MAX_SAMPLES = 24;
const MAX_SAMPLE_CHARS = 120;

function nowIso() {
  return new Date().toISOString();
}

function unwrapDb(dbOrStore) {
  if (!dbOrStore) throw new TypeError('dbOrStore is required');
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  throw new TypeError('expected SQLite database handle or MetaStore instance');
}

function tableExists(db, tableName) {
  if (!db) return false;
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

export function hasHygieneTable(dbOrStore) {
  return tableExists(unwrapDb(dbOrStore), 'echo_hygiene_quarantine');
}

export function ensureHygieneTable(dbOrStore) {
  const db = unwrapDb(dbOrStore);
  db.exec([
    'CREATE TABLE IF NOT EXISTS echo_hygiene_quarantine (',
    '  ptr TEXT PRIMARY KEY,',
    '  kind TEXT NOT NULL,',
    '  reason TEXT NOT NULL,',
    '  pattern TEXT,',
    '  source_session TEXT,',
    '  quarantined_at TEXT NOT NULL,',
    '  restored_at TEXT',
    ');',
    'CREATE INDEX IF NOT EXISTS idx_echo_hygiene_active ON echo_hygiene_quarantine(restored_at, kind);',
  ].join('\n'));
}

function sanitizeSamplePreview(text, maxChars = MAX_SAMPLE_CHARS) {
  const cleaned = String(text || '')
    .replace(/\s+/g, ' ')
    .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<path>')
    .replace(/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g, '<email>')
    .replace(/\b\d{7,15}\b/g, '<id>')
    .trim();
  return cleaned.length > maxChars ? cleaned.slice(0, maxChars) + '…' : cleaned;
}

function normalizeForDuplicate(text) {
  return String(text || '')
    .toLowerCase()
    .replace(/[\s\u3000.,!?;:，。！？；：、\-—_()（）[\]【】""''`~]/g, '')
    .trim();
}

function loadSourceNamespaceMap(db) {
  const map = new Map();
  if (!tableExists(db, 'echo_index_sources')) return map;
  try {
    const rows = db.prepare('SELECT echo_source_id, namespace FROM echo_index_sources').all();
    for (const r of rows) {
      map.set(String(r.echo_source_id), String(r.namespace || 'log'));
    }
  } catch { /* ignore */ }
  return map;
}

/**
 * 毫秒级加载所有当前处于活跃隔离状态（restored_at IS NULL）的门牌集合。
 * 只读库无表时优雅返回空 Set，绝不抛错。
 */
export function loadActiveQuarantinedSet(dbOrStore) {
  if (!dbOrStore) return new Set();
  const db = unwrapDb(dbOrStore);
  if (!tableExists(db, 'echo_hygiene_quarantine')) return new Set();
  try {
    const rows = db
      .prepare('SELECT ptr FROM echo_hygiene_quarantine WHERE restored_at IS NULL')
      .all();
    const out = new Set();
    for (const r of rows) {
      if (r && r.ptr) out.add(String(r.ptr));
    }
    return out;
  } catch {
    return new Set();
  }
}

/**
 * 只读读取隔离表统计摘要（供 /api/echo/v31/overview 使用）。
 */
export function getHygieneSummary(dbOrStore) {
  const empty = {
    quarantinedCount: 0,
    byKind: { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 },
  };
  if (!dbOrStore) return empty;
  const db = unwrapDb(dbOrStore);
  if (!tableExists(db, 'echo_hygiene_quarantine')) return empty;
  try {
    const rows = db
      .prepare('SELECT kind, COUNT(*) AS n FROM echo_hygiene_quarantine WHERE restored_at IS NULL GROUP BY kind')
      .all();
    const byKind = { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 };
    let total = 0;
    for (const r of rows) {
      const k = String(r.kind || '');
      const n = Number(r.n) || 0;
      total += n;
      if (Object.prototype.hasOwnProperty.call(byKind, k)) {
        byKind[k] = n;
      }
    }
    return { quarantinedCount: total, byKind };
  } catch {
    return empty;
  }
}

function normalizeBeforeRowId(raw) {
  if (raw === undefined || raw === null || raw === '') return null;
  const n = Number(raw);
  if (!Number.isSafeInteger(n) || n <= 0) return null;
  return n;
}

function collectDirtyCandidates(db, { sampleLimit = 5000, maxCandidates = Infinity, beforeRowId = null } = {}) {
  const safeSampleLimit = Math.max(1, Math.min(20000, Number.isFinite(Number(sampleLimit)) ? Math.trunc(Number(sampleLimit)) : 5000));
  const cursorBefore = normalizeBeforeRowId(beforeRowId);
  const nsMap = loadSourceNamespaceMap(db);
  const findings = {
    injection: 0,
    secondhand_transcript: 0,
    duplicate_mo: 0,
  };
  const candidates = [];
  const samples = [];
  const sampleCountByKind = { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 };
  let scannedRows = 0;
  let scannedWordRows = 0;
  let totalWords = 0;
  let hasMore = false;
  let nextCursorRowId = null;

  // 1. 扫描 echo_words（支持 beforeRowId 增量游标分页，突破单批 20,000 行上限，可遍历全库）
  if (tableExists(db, 'echo_words')) {
    try {
      const cnt = db.prepare('SELECT COUNT(*) AS n FROM echo_words').get();
      totalWords = Number(cnt && cnt.n) || 0;
    } catch { /* ignore */ }
    const rawRows = cursorBefore !== null
      ? db
          .prepare('SELECT rowid, echo_source_id, word_ord, session, seq, text FROM echo_words WHERE rowid < ? ORDER BY rowid DESC LIMIT ?')
          .all(cursorBefore, safeSampleLimit + 1)
      : db
          .prepare('SELECT rowid, echo_source_id, word_ord, session, seq, text FROM echo_words ORDER BY rowid DESC LIMIT ?')
          .all(safeSampleLimit + 1);
    hasMore = rawRows.length > safeSampleLimit;
    const rows = hasMore ? rawRows.slice(0, safeSampleLimit) : rawRows;
    if (hasMore && rows.length > 0) {
      nextCursorRowId = Number(rows[rows.length - 1].rowid);
    }
    scannedWordRows = rows.length;
    scannedRows += rows.length;
    for (const r of rows) {
      const cls = classifyEchoText(r.text);
      if (cls.kind === 'dialogue') continue;
      findings[cls.kind] += 1;
      const ns = nsMap.get(String(r.echo_source_id)) || 'log';
      const ptr = makePtr(ns, r.session, Number(r.seq));
      const reason = cls.kind === 'injection'
        ? '系统注入/记忆回灌/回复说明书，非人类真实经历'
        : '跨会话群聊/私聊合帧二手转录';
      if (candidates.length < maxCandidates) {
        candidates.push({
          ptr,
          kind: cls.kind,
          reason,
          pattern: cls.pattern,
          sourceSession: r.session ? String(r.session) : null,
        });
      }
      if (samples.length < MAX_SAMPLES && sampleCountByKind[cls.kind] < 8) {
        sampleCountByKind[cls.kind] += 1;
        samples.push({
          ptr,
          kind: cls.kind,
          pattern: cls.pattern,
          preview: sanitizeSamplePreview(r.text),
        });
      }
    }
  }

  // 2. 扫描 mo_ledger 归一化正文重复（仅首页扫描一次，保留最新行，仅标记旧重复副本，零修改原表）
  if (cursorBefore === null && tableExists(db, 'mo_ledger')) {
    try {
      const moRows = db
        .prepare('SELECT row_id, type, text, t FROM mo_ledger ORDER BY row_id DESC LIMIT 5000')
        .all();
      scannedRows += moRows.length;
      const seenNorm = new Map();
      for (const r of moRows) {
        const norm = normalizeForDuplicate(r.text);
        if (norm.length < 10) continue;
        const rowId = Number(r.row_id);
        if (seenNorm.has(norm)) {
          const keptId = seenNorm.get(norm);
          findings.duplicate_mo += 1;
          const ptr = '墨:' + rowId;
          const reason = `与较新《墨》条目 墨:${keptId} 正文重复（仅隔离旧副本，原话保留）`;
          if (candidates.length < maxCandidates) {
            candidates.push({
              ptr,
              kind: 'duplicate_mo',
              reason,
              pattern: 'duplicate_of:墨:' + keptId,
              sourceSession: null,
            });
          }
          if (samples.length < MAX_SAMPLES && sampleCountByKind.duplicate_mo < 8) {
            sampleCountByKind.duplicate_mo += 1;
            samples.push({
              ptr,
              kind: 'duplicate_mo',
              pattern: 'duplicate_of:墨:' + keptId,
              preview: sanitizeSamplePreview(r.text),
            });
          }
        } else {
          seenNorm.set(norm, rowId);
        }
      }
    } catch { /* ignore */ }
  }

  return {
    scannedRows,
    findings,
    candidates,
    samples,
    nextCursorRowId,
    hasMore,
    cursor: {
      beforeRowId: cursorBefore,
      nextCursorRowId,
      hasMore,
      totalWords,
      scannedWordRows,
    },
  };
}

/**
 * 扫描历史脏库污染（只读安全，零写盘，支持 beforeRowId 游标分页）。
 */
export function scanEchoHygiene(dbOrStore, { sampleLimit = 5000, beforeRowId = null } = {}) {
  const db = unwrapDb(dbOrStore);
  const { scannedRows, findings, samples, nextCursorRowId, hasMore, cursor } = collectDirtyCandidates(db, {
    sampleLimit,
    maxCandidates: 0,
    beforeRowId,
  });
  const summary = getHygieneSummary(db);
  return {
    ok: true,
    scannedRows,
    findings,
    quarantinedCount: summary.quarantinedCount,
    byKind: summary.byKind,
    samples,
    nextCursorRowId,
    hasMore,
    cursor,
  };
}

function demotePtrInFitnessStore(fitnessStore, ptr, kind, verifiedHumanAction) {
  if (verifiedHumanAction !== true || fitnessStore?.isDormant?.(ptr)) return false;
  if (!fitnessStore || typeof fitnessStore.recordPenalty !== 'function') return false;
  let demoted = false;
  for (let i = 0; i < 4; i += 1) {
    if (typeof fitnessStore.isDormant === 'function' && fitnessStore.isDormant(ptr)) {
      demoted = true;
      break;
    }
    const rec = fitnessStore.recordPenalty(ptr, {
      source: 'dismissed',
      meta: { hygieneQuarantined: true, hygieneKind: kind },
    });
    if (rec && rec.tier === 'L2_dormant') {
      demoted = true;
      break;
    }
  }
  return demoted;
}

/**
 * 可逆自净：零 DELETE！仅将检出的污染条目写入 echo_hygiene_quarantine 旁路表，
 * 返回待审的沉降候选。经人工确认后才能写入 L2_dormant。
 */
export function purifyEchoHygiene(
  dbOrStore,
  { dryRun = false, limit = 500, sampleLimit = 5000, beforeRowId = null, fitnessStore = null, verifiedHumanAction = false } = {},
) {
  const db = unwrapDb(dbOrStore);
  const safeLimit = Math.max(1, Math.min(5000, Number.isFinite(Number(limit)) ? Math.trunc(Number(limit)) : 500));
  const activeSet = loadActiveQuarantinedSet(db);
  const { scannedRows, findings, candidates, nextCursorRowId, hasMore, cursor } = collectDirtyCandidates(db, {
    sampleLimit: Math.max(sampleLimit, safeLimit * 2),
    maxCandidates: safeLimit * 3,
    beforeRowId,
  });

  const distinctCandidates = [...new Map(candidates.filter((item) => item.ptr).map((item) => [item.ptr, item])).values()];
  const toAdd = distinctCandidates.filter((item) => !activeSet.has(item.ptr)).slice(0, safeLimit);
  const demotionCandidates = [...toAdd, ...distinctCandidates.filter((item) => activeSet.has(item.ptr))]
    .filter((item) => !fitnessStore?.isDormant?.(item.ptr)).slice(0, safeLimit);

  if (dryRun) {
    return {
      ok: true,
      dryRun: true,
      scannedRows,
      findings,
      quarantinedAdded: toAdd.length,
      totalQuarantined: activeSet.size,
      demotedCount: 0,
      demotionCandidates,
      nextCursorRowId,
      hasMore,
      cursor,
    };
  }

  ensureHygieneTable(db);
  const ts = nowIso();
  const upsert = db.prepare([
    'INSERT INTO echo_hygiene_quarantine (ptr, kind, reason, pattern, source_session, quarantined_at, restored_at)',
    'VALUES (?, ?, ?, ?, ?, ?, NULL)',
    'ON CONFLICT(ptr) DO UPDATE SET',
    '  kind = excluded.kind,',
    '  reason = excluded.reason,',
    '  pattern = excluded.pattern,',
    '  source_session = excluded.source_session,',
    '  quarantined_at = excluded.quarantined_at,',
    '  restored_at = NULL',
  ].join(' '));

  let quarantinedAdded = 0;
  let demotedCount = 0;

  db.exec('BEGIN IMMEDIATE');
  try {
    for (const item of toAdd) {
      upsert.run(item.ptr, item.kind, item.reason, item.pattern || null, item.sourceSession || null, ts);
      quarantinedAdded += 1;
    }
    db.exec('COMMIT');
  } catch (err) {
    try { db.exec('ROLLBACK'); } catch { /* ignore */ }
    throw err;
  }

  if (verifiedHumanAction === true && fitnessStore && demotionCandidates.length > 0) {
    const applyDemotions = () => {
      for (const item of demotionCandidates) {
        if (demotePtrInFitnessStore(fitnessStore, item.ptr, item.kind, verifiedHumanAction)) {
          demotedCount += 1;
        }
      }
    };
    if (typeof fitnessStore.batch === 'function') {
      fitnessStore.batch(applyDemotions);
    } else {
      applyDemotions();
    }
  }

  const summary = getHygieneSummary(db);
  return {
    ok: true,
    dryRun: false,
    scannedRows,
    findings,
    quarantinedAdded,
    totalQuarantined: summary.quarantinedCount,
    byKind: summary.byKind,
    demotedCount,
    demotionCandidates,
    nextCursorRowId,
    hasMore,
    cursor,
  };
}

/**
 * 可逆恢复已隔离条目（把 restored_at 置为当前时间戳，原隔离记录留痕不删）。
 */
export function restoreEchoHygiene(dbOrStore, { ptrs = [], all = false } = {}) {
  const db = unwrapDb(dbOrStore);
  if (!tableExists(db, 'echo_hygiene_quarantine')) {
    return { ok: true, restoredCount: 0, totalQuarantined: 0 };
  }

  const ts = nowIso();
  let restoredCount = 0;

  if (all === true) {
    const res = db
      .prepare('UPDATE echo_hygiene_quarantine SET restored_at = ? WHERE restored_at IS NULL')
      .run(ts);
    restoredCount = Number(res.changes || 0);
  } else {
    const cleanPtrs = Array.isArray(ptrs)
      ? Array.from(new Set(ptrs.map((p) => String(p || '').trim()).filter(Boolean)))
      : [];
    if (cleanPtrs.length > 0) {
      const CHUNK_SIZE = 500;
      db.exec('BEGIN IMMEDIATE');
      try {
        for (let i = 0; i < cleanPtrs.length; i += CHUNK_SIZE) {
          const chunk = cleanPtrs.slice(i, i + CHUNK_SIZE);
          const ph = chunk.map(() => '?').join(',');
          const res = db
            .prepare(`UPDATE echo_hygiene_quarantine SET restored_at = ? WHERE restored_at IS NULL AND ptr IN (${ph})`)
            .run(ts, ...chunk);
          restoredCount += Number(res.changes || 0);
        }
        db.exec('COMMIT');
      } catch (err) {
        try { db.exec('ROLLBACK'); } catch { /* ignore */ }
        throw err;
      }
    }
  }

  const summary = getHygieneSummary(db);
  return {
    ok: true,
    restoredCount,
    totalQuarantined: summary.quarantinedCount,
    byKind: summary.byKind,
  };
}

export default {
  hasHygieneTable,
  ensureHygieneTable,
  loadActiveQuarantinedSet,
  getHygieneSummary,
  scanEchoHygiene,
  purifyEchoHygiene,
  restoreEchoHygiene,
};
