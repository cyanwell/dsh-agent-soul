// src/db/ledger-service.mjs —— 《墨》只追加旁路双时态废止链服务（ECHO P0）
// ============================================================================
// 核心红线：
//   1. 100% 遵守 mo_ledger 的 MO_APPEND_ONLY 触发器契约：绝不 UPDATE 或 DELETE 任何旧《墨》行；
//   2. 通过只追加旁路表 mo_ledger_supersede 记录双时态废止链（old_mo_id -> new_mo_id + valid_until + reason）；
//   3. 兼容旧库（尚未运行 v15 迁移的只读库）：读接口优雅返回空 Map，绝不崩溃；
//   4. 透传 organs/ledger-service.mjs 的核心导出，保持上下游一致。

export {
  createLedgerService,
  validateLedgerRef,
  parseLedgerRef,
  setSyncOriginLabelResolver,
  syncOriginFor,
  SYSTEM_SEED_SESSION_ID,
  FIRST_INSTALL_SEED_FACT_PREFIX,
  STANDARD_WRITE_TYPES,
  TYPES,
  LABEL,
  normId,
} from '../organs/ledger-service.mjs';

function unwrapDb(dbOrStore) {
  if (!dbOrStore) throw new TypeError('dbOrStore is required');
  if (typeof dbOrStore.prepare === 'function') return dbOrStore;
  if (dbOrStore.db && typeof dbOrStore.db.prepare === 'function') return dbOrStore.db;
  throw new TypeError('expected SQLite database handle or MetaStore instance');
}

function tableExists(db, tableName) {
  try {
    const row = db
      .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?")
      .get(tableName);
    return Boolean(row && row.name === tableName);
  } catch {
    return false;
  }
}

export function hasSupersedeTable(dbOrStore) {
  const db = unwrapDb(dbOrStore);
  return tableExists(db, 'mo_ledger_supersede');
}

export function ensureSupersedeTable(dbOrStore) {
  const db = unwrapDb(dbOrStore);
  db.exec([
    'CREATE TABLE IF NOT EXISTS mo_ledger_supersede (',
    '  id INTEGER PRIMARY KEY AUTOINCREMENT,',
    '  old_mo_id INTEGER NOT NULL,',
    '  new_mo_id INTEGER,',
    "  reason TEXT NOT NULL DEFAULT '',",
    '  valid_until TEXT NOT NULL,',
    '  created_at TEXT NOT NULL',
    ');',
    'CREATE INDEX IF NOT EXISTS idx_mo_supersede_old ON mo_ledger_supersede(old_mo_id);',
    'CREATE INDEX IF NOT EXISTS idx_mo_supersede_new ON mo_ledger_supersede(new_mo_id);',
    "CREATE TRIGGER IF NOT EXISTS mo_ledger_supersede_no_update BEFORE UPDATE ON mo_ledger_supersede BEGIN SELECT RAISE(ABORT, 'MO_SUPERSEDE_APPEND_ONLY'); END;",
    "CREATE TRIGGER IF NOT EXISTS mo_ledger_supersede_no_delete BEFORE DELETE ON mo_ledger_supersede BEGIN SELECT RAISE(ABORT, 'MO_SUPERSEDE_APPEND_ONLY'); END;",
  ].join('\n'));
}

/**
 * 向只追加旁路表 mo_ledger_supersede 追加一条废止记录，宣告旧《墨》行已被推翻/替代。
 * 绝不修改或删除 mo_ledger 中的任何历史行（MO_APPEND_ONLY 完整保留）。
 *
 * @param {object} dbOrStore  SQLite db 句柄或 MetaStore 实例
 * @param {object} params
 * @param {number} params.oldMoId      被废止的旧 mo_ledger.row_id（正整数）
 * @param {number|null} [params.newMoId=null] 替代它的新 mo_ledger.row_id（可选；null 表示单纯作废）
 * @param {string} [params.reason='']  废止理由
 * @param {string} [params.validUntil] 旧结论失效时间（ISO-8601，默认当前 UTC ISO）
 * @param {string} [params.createdAt]  记录创建时间（ISO-8601，默认当前 UTC ISO）
 */
export function supersedeLedgerEntry(
  dbOrStore,
  { oldMoId, newMoId = null, reason = '', validUntil = null, createdAt = null } = {},
) {
  const db = unwrapDb(dbOrStore);
  const oldId = Number(oldMoId);
  if (!Number.isSafeInteger(oldId) || oldId < 1) {
    throw Object.assign(new TypeError('oldMoId must be a positive integer'), { code: 'INVALID_INPUT' });
  }

  let newId = null;
  if (newMoId !== undefined && newMoId !== null && newMoId !== '') {
    newId = Number(newMoId);
    if (!Number.isSafeInteger(newId) || newId < 1) {
      throw Object.assign(new TypeError('newMoId must be a positive integer or null'), { code: 'INVALID_INPUT' });
    }
    if (newId === oldId) {
      throw Object.assign(new Error('oldMoId and newMoId cannot be the same row'), {
        code: 'MO_SUPERSEDE_SELF',
        oldMoId: oldId,
      });
    }
  }

  if (!tableExists(db, 'mo_ledger')) {
    throw Object.assign(new Error('mo_ledger table does not exist'), { code: 'MO_TABLE_MISSING' });
  }

  const oldExists = db.prepare('SELECT row_id FROM mo_ledger WHERE row_id = ?').get(oldId);
  if (!oldExists) {
    throw Object.assign(new Error('old mo_ledger entry not found: ' + oldId), {
      code: 'MO_ENTRY_NOT_FOUND',
      oldMoId: oldId,
    });
  }

  if (newId !== null) {
    const newExists = db.prepare('SELECT row_id FROM mo_ledger WHERE row_id = ?').get(newId);
    if (!newExists) {
      throw Object.assign(new Error('new mo_ledger entry not found: ' + newId), {
        code: 'MO_ENTRY_NOT_FOUND',
        newMoId: newId,
      });
    }
  }

  ensureSupersedeTable(db);

  const nowIso = new Date().toISOString();
  const validUntilStr = typeof validUntil === 'string' && validUntil.trim() ? validUntil.trim() : nowIso;
  const createdAtStr = typeof createdAt === 'string' && createdAt.trim() ? createdAt.trim() : nowIso;
  const reasonStr = reason == null ? '' : String(reason).trim();

  const res = db.prepare(
    'INSERT INTO mo_ledger_supersede (old_mo_id, new_mo_id, reason, valid_until, created_at) VALUES (?, ?, ?, ?, ?)',
  ).run(oldId, newId, reasonStr, validUntilStr, createdAtStr);

  return {
    ok: true,
    id: Number(res.lastInsertRowid),
    oldMoId: oldId,
    newMoId: newId,
    reason: reasonStr,
    validUntil: validUntilStr,
    createdAt: createdAtStr,
  };
}

/**
 * 毫秒级读取全库废止映射：Map<oldMoId, { id, oldMoId, newMoId, reason, validUntil, createdAt }>。
 * 若库尚未迁移至 v15（无 mo_ledger_supersede 表），优雅返回空 Map。
 */
export function getSupersededMap(dbOrStore) {
  const db = unwrapDb(dbOrStore);
  const map = new Map();
  if (!tableExists(db, 'mo_ledger_supersede')) return map;

  const rows = db
    .prepare('SELECT id, old_mo_id, new_mo_id, reason, valid_until, created_at FROM mo_ledger_supersede ORDER BY id ASC')
    .all();

  for (const r of rows) {
    const oldMoId = Number(r.old_mo_id);
    const newMoId = r.new_mo_id === null || r.new_mo_id === undefined ? null : Number(r.new_mo_id);
    map.set(oldMoId, {
      id: Number(r.id),
      oldMoId,
      newMoId,
      reason: String(r.reason || ''),
      validUntil: String(r.valid_until || ''),
      createdAt: String(r.created_at || ''),
    });
  }
  return map;
}

/**
 * 沿着废止链追踪一个旧《墨》最终被哪条现行《墨》替代（防环保护，最多跳 16 步）。
 * 若单纯作废（newMoId === null）或本身未废止，返回 null。
 */
export function resolveSupersedeTarget(supersededMap, moId, maxHops = 16) {
  if (!(supersededMap instanceof Map)) return null;
  let cur = Number(moId);
  if (!supersededMap.has(cur)) return null;
  const visited = new Set([cur]);
  let target = null;
  for (let i = 0; i < maxHops; i += 1) {
    const rec = supersededMap.get(cur);
    if (!rec) break;
    if (rec.newMoId === null || rec.newMoId === undefined) return null;
    if (visited.has(rec.newMoId)) return null;
    visited.add(rec.newMoId);
    target = rec.newMoId;
    cur = rec.newMoId;
    if (!supersededMap.has(cur)) return target;
  }
  // A cycle or hop limit is not a verified terminal replacement.
  return null;
}

function mapLedgerRow(r, supRec) {
  const rowId = Number(r.row_id);
  const superseded = Boolean(supRec);
  return {
    rowId,
    t: r.t,
    type: r.type,
    text: r.text,
    by: r.by,
    actorSession: r.actor_session == null ? null : String(r.actor_session),
    ref: r.ref == null ? null : String(r.ref),
    feel: r.feel == null ? null : String(r.feel),
    byUser: Boolean(r.by_user),
    legacyLine: r.legacy_line == null ? null : Number(r.legacy_line),
    importBatchId: r.import_batch_id == null ? null : Number(r.import_batch_id),
    superseded,
    supersededBy: supRec ? supRec.newMoId : null,
    validUntil: supRec ? supRec.validUntil : null,
    supersedeReason: supRec ? supRec.reason : null,
  };
}

/**
 * 列出当前有效（未废止）的《墨》条目；可选 includeSuperseded=true 时一并返回并打上双时态标注。
 */
export function listActiveLedgerEntries(
  dbOrStore,
  { type = null, limit = 100, since = null, until = null, q = null, includeSuperseded = false } = {},
) {
  const db = unwrapDb(dbOrStore);
  if (!tableExists(db, 'mo_ledger')) return [];

  const cap = Math.max(1, Math.min(100000, Number.isFinite(Number(limit)) ? Math.trunc(Number(limit)) : 100));
  const supersededMap = getSupersededMap(db);
  const cols = new Set(db.prepare('PRAGMA table_info(mo_ledger)').all().map((c) => c.name));
  const hasBatch = cols.has('import_batch_id');

  const where = [];
  const params = [];
  if (type !== undefined && type !== null && String(type).trim() !== '') {
    where.push('type = ?');
    params.push(String(type).trim());
  }
  if (since !== undefined && since !== null && String(since).trim() !== '') {
    where.push('t >= ?');
    params.push(String(since).trim());
  }
  if (until !== undefined && until !== null && String(until).trim() !== '') {
    where.push('t <= ?');
    params.push(String(until).trim());
  }
  const needle = typeof q === 'string' && q.trim() !== '' ? q.trim().toLowerCase() : null;
  if (needle !== null) {
    where.push("(instr(lower(text), ?) > 0 OR instr(lower(coalesce(feel, '')), ?) > 0 OR instr(lower(coalesce(ref, '')), ?) > 0)");
    params.push(needle, needle, needle);
  }

  const selectCols = 'row_id, t, type, text, by, actor_session, ref, feel, by_user, legacy_line'
    + (hasBatch ? ', import_batch_id' : '');
  const sql = 'SELECT ' + selectCols + ' FROM mo_ledger'
    + (where.length ? ' WHERE ' + where.join(' AND ') : '')
    + ' ORDER BY row_id DESC';

  const rows = db.prepare(sql).all(...params);
  const out = [];
  for (const r of rows) {
    const rowId = Number(r.row_id);
    const sup = supersededMap.get(rowId) || null;
    if (!includeSuperseded && sup) continue;
    out.push(mapLedgerRow(r, sup));
    if (out.length >= cap) break;
  }
  return out;
}
