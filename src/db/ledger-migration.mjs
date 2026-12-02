// src/db/ledger-migration.mjs —— 《墨》账本无损迁移（JSONL → SQLite mo_ledger）与安全退役引擎
// ============================================================================
// 职责：
//   1. inspectLedgerMigration({ dbPath, jsonlPaths })
//      只读探测 SQLite mo_ledger 行数、导入批次与各 JSONL 档案状态/退役凭据；绝不写盘。
//   2. migrateLedgerJsonlToSqlite({ dbPath, sourceFile, retire = true, dryRun = false, importer })
//      在 withMetaWriteLock 跨进程互斥保护下，把 JSONL 无损、幂等导入 mo_ledger + mo_import_batches：
//        · 兼容 UTF-8 BOM、CRLF/LF、末尾有无换行、新旧正文字段（概要 / text）、ref / feel / byUser / by_user；
//        · 按源文件原始字节 SHA-256 幂等去重（重复执行返回 alreadyMigrated: true，0 重复行）；
//        · 单 SQLite 事务内先写批次凭据、再逐行写 mo_ledger（actor_session 恒 NULL，符合 v8 触发器约束）；
//        · 事务提交后复核条数 100% 匹配，落盘伴生退役凭据 <sourceFile>.retired.json 并将原档案设为只读（绝不物理删除）。
//   3. isJsonlRetired(sourceFile) / readRetiredReceipt(sourceFile) / retiredReceiptPathFor(sourceFile)

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { openDatabase, configureConnection } from './engine.mjs';
import { openMetaStore } from './store.mjs';
import { withMetaWriteLock } from './meta-lock.mjs';

export const LEDGER_MIGRATION_TYPES = Object.freeze([
  'lead', 'promise', 'fact', 'shelved', 'gain', 'loss', 'persona', 'container',
]);

export const RETIRED_STATUS = 'retired-readonly';
export const DEFAULT_IMPORTER = 'ledger-migration/1';

const UTF8_BOM = Buffer.from([0xef, 0xbb, 0xbf]);

/** 伴生退役凭据路径：<sourceFile>.retired.json */
export function retiredReceiptPathFor(sourceFile) {
  const s = String(sourceFile || '').trim();
  if (!s) return '';
  return path.resolve(s) + '.retired.json';
}

/** 读取伴生退役凭据；不存在或非合法 JSON 返回 null。 */
export function readRetiredReceipt(sourceFile) {
  const receiptPath = retiredReceiptPathFor(sourceFile);
  if (!receiptPath) return null;
  try {
    if (!fs.existsSync(receiptPath)) return null;
    const raw = fs.readFileSync(receiptPath, 'utf8').replace(/^\uFEFF/, '');
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return parsed;
    return null;
  } catch {
    return null;
  }
}

/** 判断指定 JSONL 是否已退役为只读归档（存在 .retired.json 且 status === 'retired-readonly'）。 */
export function isJsonlRetired(sourceFile) {
  const receipt = readRetiredReceipt(sourceFile);
  return Boolean(receipt && receipt.status === RETIRED_STATUS);
}

function sha256OfBuffer(buf) {
  return createHash('sha256').update(buf).digest('hex');
}

function hasUtf8Bom(buf) {
  return Boolean(buf && buf.length >= 3 && buf[0] === UTF8_BOM[0] && buf[1] === UTF8_BOM[1] && buf[2] === UTF8_BOM[2]);
}

function parseByUserField(record, lineNo) {
  const hasCamel = Object.prototype.hasOwnProperty.call(record, 'byUser');
  const hasSnake = Object.prototype.hasOwnProperty.call(record, 'by_user');
  if (!hasCamel && !hasSnake) return { ok: true, value: 0 };
  const raw = hasCamel && record.byUser !== undefined ? record.byUser : record.by_user;
  if (raw === null || raw === undefined) return { ok: true, value: 0 };
  if (raw === true || raw === 1 || raw === '1') return { ok: true, value: 1 };
  if (raw === false || raw === 0 || raw === '0') return { ok: true, value: 0 };
  return {
    ok: false,
    error: { line: lineNo, code: 'ROW_FIELD_INVALID', field: hasCamel ? 'byUser' : 'by_user', message: 'byUser/by_user must be boolean or 0/1' },
  };
}

function parseBodyField(record, lineNo) {
  const hasK = Object.prototype.hasOwnProperty.call(record, '概要') && record['概要'] !== undefined && record['概要'] !== null;
  const hasT = Object.prototype.hasOwnProperty.call(record, 'text') && record.text !== undefined && record.text !== null;
  if (hasK) {
    if (typeof record['概要'] !== 'string') {
      return { ok: false, error: { line: lineNo, code: 'ROW_FIELD_INVALID', field: '概要', message: '概要 must be a string' } };
    }
    if (record['概要'].trim() === '') {
      if (hasT && typeof record.text === 'string' && record.text.trim() !== '') {
        return { ok: true, text: record.text, field: 'text' };
      }
      return { ok: false, error: { line: lineNo, code: 'ROW_BODY_BLANK', field: '概要', message: '概要 is blank' } };
    }
    return { ok: true, text: record['概要'], field: '概要' };
  }
  if (hasT) {
    if (typeof record.text !== 'string') {
      return { ok: false, error: { line: lineNo, code: 'ROW_FIELD_INVALID', field: 'text', message: 'text must be a string' } };
    }
    if (record.text.trim() === '') {
      return { ok: false, error: { line: lineNo, code: 'ROW_BODY_BLANK', field: 'text', message: 'text is blank' } };
    }
    return { ok: true, text: record.text, field: 'text' };
  }
  return { ok: false, error: { line: lineNo, code: 'ROW_BODY_MISSING', field: 'text', message: 'missing body field (概要 or text)' } };
}

function parseOptionalString(record, key, lineNo, { emptyToNull = false } = {}) {
  if (!Object.prototype.hasOwnProperty.call(record, key)) return { ok: true, value: null };
  const v = record[key];
  if (v === null || v === undefined) return { ok: true, value: null };
  if (typeof v !== 'string') {
    return { ok: false, error: { line: lineNo, code: 'ROW_FIELD_INVALID', field: key, message: key + ' must be a string or null' } };
  }
  if (emptyToNull && v.trim() === '') return { ok: true, value: null };
  return { ok: true, value: v };
}

/**
 * 解析整份 JSONL 字节流（纯函数，不碰库）。
 * 兼容 UTF-8 BOM、CRLF/LF、末尾有无 LF、新旧正文字段（概要 / text）、ref / feel / byUser / by_user。
 */
export function parseLedgerJsonlBuffer(bytes) {
  const buf = Buffer.isBuffer(bytes) ? bytes : Buffer.from(bytes || '');
  const sha256 = sha256OfBuffer(buf);
  const bom = hasUtf8Bom(buf);
  const payload = bom ? buf.subarray(3) : buf;

  let text = '';
  try {
    const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
    text = decoder.decode(payload);
  } catch (err) {
    return {
      ok: false,
      code: 'SOURCE_INVALID_UTF8',
      message: 'source is not valid UTF-8: ' + String((err && err.message) || err),
      sha256,
      bytes: buf.length,
      hasBom: bom,
      physicalLines: 0,
      blankLines: 0,
      rows: [],
      errors: [{ line: 0, code: 'SOURCE_INVALID_UTF8', message: String((err && err.message) || err) }],
    };
  }

  if (text.length === 0) {
    return {
      ok: true,
      sha256,
      bytes: buf.length,
      hasBom: bom,
      physicalLines: 0,
      blankLines: 0,
      rows: [],
      errors: [],
      rowsByType: {},
    };
  }

  const parts = text.split('\n');
  if (text.endsWith('\n')) parts.pop();

  const rows = [];
  const errors = [];
  const rowsByType = {};
  let blankLines = 0;

  for (let i = 0; i < parts.length; i += 1) {
    const rawLine = parts[i];
    const lineNo = i + 1;
    if (rawLine.trim() === '') {
      blankLines += 1;
      continue;
    }
    const jsonText = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine;
    let record;
    try {
      record = JSON.parse(jsonText);
    } catch (err) {
      errors.push({ line: lineNo, code: 'ROW_JSON_INVALID', message: 'malformed JSON: ' + String((err && err.message) || err) });
      continue;
    }
    if (!record || typeof record !== 'object' || Array.isArray(record)) {
      errors.push({ line: lineNo, code: 'ROW_NOT_OBJECT', message: 'expected JSON object' });
      continue;
    }

    const rawT = record.t !== undefined ? record.t : (record.time !== undefined ? record.time : record.timestamp);
    if (typeof rawT !== 'string' || rawT.trim() === '') {
      errors.push({ line: lineNo, code: 'ROW_FIELD_INVALID', field: 't', message: 't must be a non-empty string' });
      continue;
    }

    if (typeof record.type !== 'string' || !LEDGER_MIGRATION_TYPES.includes(record.type)) {
      errors.push({
        line: lineNo,
        code: 'ROW_UNKNOWN_TYPE',
        field: 'type',
        message: 'unknown type ' + JSON.stringify(record.type) + ' (allowed: ' + LEDGER_MIGRATION_TYPES.join('|') + ')',
      });
      continue;
    }

    if (typeof record.by !== 'string' || record.by.trim() === '') {
      errors.push({ line: lineNo, code: 'ROW_FIELD_INVALID', field: 'by', message: 'by must be a non-empty string' });
      continue;
    }

    const body = parseBodyField(record, lineNo);
    if (!body.ok) { errors.push(body.error); continue; }

    const ref = parseOptionalString(record, 'ref', lineNo, { emptyToNull: true });
    if (!ref.ok) { errors.push(ref.error); continue; }

    const feel = parseOptionalString(record, 'feel', lineNo, { emptyToNull: false });
    if (!feel.ok) { errors.push(feel.error); continue; }

    const byUser = parseByUserField(record, lineNo);
    if (!byUser.ok) { errors.push(byUser.error); continue; }

    rowsByType[record.type] = (rowsByType[record.type] || 0) + 1;
    rows.push({
      legacy_line: lineNo,
      legacy_raw: rawLine,
      t: rawT,
      type: record.type,
      text: body.text,
      by: record.by,
      ref: ref.value,
      feel: feel.value,
      by_user: byUser.value,
    });
  }

  if (errors.length > 0) {
    return {
      ok: false,
      code: 'PARSE_FAILED',
      message: 'found ' + errors.length + ' invalid row(s) while parsing JSONL (first at line ' + errors[0].line + ': ' + errors[0].message + ')',
      sha256,
      bytes: buf.length,
      hasBom: bom,
      physicalLines: parts.length,
      blankLines,
      rows: [],
      errors: errors.slice(0, 50),
      totalErrors: errors.length,
      rowsByType,
    };
  }

  return {
    ok: true,
    sha256,
    bytes: buf.length,
    hasBom: bom,
    physicalLines: parts.length,
    blankLines,
    rows,
    errors: [],
    rowsByType,
  };
}

function inspectSqliteReadonly(dbPath) {
  const abs = dbPath ? path.resolve(String(dbPath)) : '';
  const out = {
    path: abs,
    exists: false,
    schemaVersion: null,
    hasMoLedger: false,
    hasImportBatches: false,
    sqliteRows: 0,
    liveRows: 0,
    importedRows: 0,
    byType: {},
    batches: [],
    importedShaMap: new Map(),
    error: null,
  };
  if (!abs || !fs.existsSync(abs)) return out;
  try {
    if (!fs.statSync(abs).isFile()) {
      out.error = 'dbPath is not a regular file';
      return out;
    }
  } catch (err) {
    out.error = String((err && err.message) || err);
    return out;
  }
  out.exists = true;

  let db = null;
  try {
    db = openDatabase(abs, { readOnly: true });
    configureConnection(db, { readOnly: true, timeoutMs: 3000 });
    const tables = new Set(db.prepare("SELECT name FROM sqlite_master WHERE type='table'").all().map((r) => r.name));
    if (tables.has('schema_migrations')) {
      const sv = db.prepare('SELECT MAX(version) AS v FROM schema_migrations').get();
      out.schemaVersion = sv && sv.v != null ? Number(sv.v) : null;
    }
    out.hasMoLedger = tables.has('mo_ledger');
    out.hasImportBatches = tables.has('mo_import_batches');

    if (out.hasMoLedger) {
      out.sqliteRows = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
      const cols = new Set(db.prepare('PRAGMA table_info(mo_ledger)').all().map((c) => c.name));
      if (cols.has('import_batch_id')) {
        out.liveRows = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger WHERE import_batch_id IS NULL').get().n);
        out.importedRows = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger WHERE import_batch_id IS NOT NULL').get().n);
      } else {
        out.liveRows = out.sqliteRows;
        out.importedRows = 0;
      }
      for (const r of db.prepare('SELECT type, COUNT(*) AS n FROM mo_ledger GROUP BY type ORDER BY type').all()) {
        out.byType[r.type] = Number(r.n);
      }
    }

    if (out.hasImportBatches) {
      const batches = db.prepare([
        'SELECT batch_id, source_path, source_sha256, source_bytes, physical_lines, blank_lines, rows_imported, imported_at, importer',
        'FROM mo_import_batches ORDER BY batch_id ASC',
      ].join(' ')).all();
      out.batches = batches.map((b) => ({
        batchId: Number(b.batch_id),
        sourcePath: b.source_path,
        sourceSha256: b.source_sha256,
        sourceBytes: Number(b.source_bytes),
        physicalLines: Number(b.physical_lines),
        blankLines: Number(b.blank_lines),
        rowsImported: Number(b.rows_imported),
        importedAt: b.imported_at,
        importer: b.importer,
      }));
      for (const b of out.batches) out.importedShaMap.set(b.sourceSha256, b);
    }
  } catch (err) {
    out.error = String((err && err.message) || err);
  } finally {
    if (db) {
      try { db.close(); } catch { /* ignore */ }
    }
  }
  return out;
}

function inspectOneJsonl(filePath, importedShaMap) {
  const abs = path.resolve(String(filePath));
  const receiptPath = retiredReceiptPathFor(abs);
  const receipt = readRetiredReceipt(abs);
  const retired = Boolean(receipt && receipt.status === RETIRED_STATUS);

  const base = {
    path: abs,
    exists: false,
    bytes: 0,
    sha256: null,
    hasBom: false,
    physicalLines: 0,
    blankLines: 0,
    nonEmptyLines: 0,
    retired,
    retiredReceiptPath: receiptPath,
    retiredReceipt: receipt,
    alreadyMigrated: false,
    batchId: null,
    needsMigration: false,
    readonlyFile: false,
  };

  if (!fs.existsSync(abs)) return base;
  try {
    const st = fs.statSync(abs);
    if (!st.isFile()) return { ...base, error: 'not a regular file' };
    base.exists = true;
    base.bytes = st.size;
    // 只读权限位探测（Windows 与 POSIX 均通过 0o222 位表达只读属性）
    base.readonlyFile = (st.mode & 0o222) === 0;
  } catch (err) {
    return { ...base, error: String((err && err.message) || err) };
  }

  try {
    const buf = fs.readFileSync(abs);
    base.sha256 = sha256OfBuffer(buf);
    base.hasBom = hasUtf8Bom(buf);
    const payload = base.hasBom ? buf.subarray(3) : buf;
    const text = payload.toString('utf8');
    if (text.length > 0) {
      const parts = text.split('\n');
      if (text.endsWith('\n')) parts.pop();
      base.physicalLines = parts.length;
      let blanks = 0;
      for (const line of parts) if (line.trim() === '') blanks += 1;
      base.blankLines = blanks;
      base.nonEmptyLines = parts.length - blanks;
    }
    const matchedBatch = importedShaMap && base.sha256 ? importedShaMap.get(base.sha256) : null;
    if (matchedBatch) {
      base.alreadyMigrated = true;
      base.batchId = matchedBatch.batchId;
    }
    base.needsMigration = base.nonEmptyLines > 0 && !base.alreadyMigrated;
  } catch (err) {
    base.error = String((err && err.message) || err);
  }
  return base;
}

/**
 * 只读探测 SQLite mo_ledger 状态及指定 JSONL 档案状态/退役凭据。
 * 绝不建库、绝不写库、绝不修改任何文件。
 */
export function inspectLedgerMigration({ dbPath, jsonlPaths = [] } = {}) {
  const sqlite = inspectSqliteReadonly(dbPath);
  const rawList = Array.isArray(jsonlPaths) ? jsonlPaths : (jsonlPaths ? [jsonlPaths] : []);
  const seen = new Set();
  const files = [];
  for (const item of rawList) {
    const s = String(item || '').trim();
    if (!s) continue;
    const abs = path.resolve(s);
    const key = process.platform === 'win32' ? abs.toLowerCase() : abs;
    if (seen.has(key)) continue;
    seen.add(key);
    files.push(inspectOneJsonl(abs, sqlite.importedShaMap));
  }

  const { importedShaMap, ...sqliteSummary } = sqlite;
  return {
    ok: sqlite.error === null,
    sqlite: sqliteSummary,
    jsonl: files,
    summary: {
      sqliteRows: sqlite.sqliteRows,
      liveRows: sqlite.liveRows,
      importedRows: sqlite.importedRows,
      batches: sqlite.batches.length,
      jsonlChecked: files.length,
      jsonlExisting: files.filter((f) => f.exists).length,
      jsonlRetired: files.filter((f) => f.retired).length,
      jsonlPendingMigration: files.filter((f) => f.needsMigration).length,
    },
  };
}

function writeRetiredReceiptAtomic(sourceAbs, payload) {
  const receiptPath = retiredReceiptPathFor(sourceAbs);
  const tmpPath = receiptPath + '.tmp-' + process.pid + '-' + Date.now();
  const body = JSON.stringify(payload, null, 2) + '\n';
  try {
    fs.writeFileSync(tmpPath, body, 'utf8');
    fs.renameSync(tmpPath, receiptPath);
  } catch (err) {
    try { fs.rmSync(tmpPath, { force: true }); } catch { /* ignore */ }
    throw err;
  }
  return receiptPath;
}

function trySetReadonly(filePath) {
  try {
    fs.chmodSync(filePath, 0o444);
    return true;
  } catch {
    return false;
  }
}

/**
 * 生产级无损、幂等 JSONL → SQLite (mo_ledger + mo_import_batches) 迁移与退役引擎。
 *
 * @param {object} opts
 * @param {string} opts.dbPath       目标 SQLite 路径（禁止 :memory:）
 * @param {string} opts.sourceFile   源 JSONL 文件路径
 * @param {boolean} [opts.retire=true]   迁移后是否写入 .retired.json 并将原文件置只读（绝不删除原文件）
 * @param {boolean} [opts.dryRun=false]  仅演练核验，不写库、不落退役凭据
 * @param {string} [opts.importer='ledger-migration/1']
 * @param {number} [opts.lockWaitMs]     withMetaWriteLock 等待上限（毫秒）
 */
export async function migrateLedgerJsonlToSqlite(opts = {}) {
  const {
    dbPath,
    sourceFile,
    retire = true,
    dryRun = false,
    importer = DEFAULT_IMPORTER,
    lockWaitMs,
  } = opts || {};

  if (typeof sourceFile !== 'string' || !sourceFile.trim()) {
    return { ok: false, code: 'INVALID_INPUT', message: 'sourceFile is required' };
  }
  if (typeof dbPath !== 'string' || !dbPath.trim()) {
    return { ok: false, code: 'INVALID_INPUT', message: 'dbPath is required' };
  }
  if (dbPath === ':memory:' || String(dbPath).startsWith('file::memory:')) {
    return { ok: false, code: 'DB_IS_MEMORY', message: 'dbPath must be a real file path (refusing :memory:)' };
  }

  const importerName = String(importer || DEFAULT_IMPORTER).trim() || DEFAULT_IMPORTER;
  const sourceAbs = path.resolve(sourceFile);
  const dbAbs = path.resolve(dbPath);
  if (sourceAbs.toLowerCase() === dbAbs.toLowerCase()) {
    return { ok: false, code: 'DB_IS_SOURCE', message: 'dbPath cannot equal sourceFile', sourceFile: sourceAbs, dbPath: dbAbs };
  }
  if (!fs.existsSync(sourceAbs)) {
    return { ok: false, code: 'SOURCE_NOT_FOUND', message: 'source JSONL does not exist: ' + sourceAbs, sourceFile: sourceAbs };
  }
  if (!fs.statSync(sourceAbs).isFile()) {
    return { ok: false, code: 'SOURCE_NOT_FILE', message: 'source JSONL is not a regular file: ' + sourceAbs, sourceFile: sourceAbs };
  }

  // ① 只读一次原始字节，SHA-256 严格对应磁盘原文
  let rawBytes;
  try {
    rawBytes = fs.readFileSync(sourceAbs);
  } catch (err) {
    return { ok: false, code: 'SOURCE_READ_FAILED', message: String((err && err.message) || err), sourceFile: sourceAbs };
  }

  const parsed = parseLedgerJsonlBuffer(rawBytes);
  if (!parsed.ok) {
    return {
      ok: false,
      code: parsed.code,
      message: parsed.message,
      sourceFile: sourceAbs,
      dbPath: dbAbs,
      sourceSha256: parsed.sha256,
      sourceBytes: parsed.bytes,
      hasBom: parsed.hasBom,
      errors: parsed.errors,
    };
  }

  const receiptPath = retiredReceiptPathFor(sourceAbs);

  // 空源保护：mo_import_batches 要求 rows_imported > 0，绝不强行写空批次
  if (parsed.rows.length === 0) {
    return {
      ok: true,
      code: 'EMPTY_SOURCE',
      dryRun: Boolean(dryRun),
      alreadyMigrated: false,
      empty: true,
      sourceFile: sourceAbs,
      dbPath: dbAbs,
      sourceSha256: parsed.sha256,
      sourceBytes: parsed.bytes,
      hasBom: parsed.hasBom,
      physicalLines: parsed.physicalLines,
      blankLines: parsed.blankLines,
      rowsMigrated: 0,
      retired: isJsonlRetired(sourceAbs),
      retiredReceiptPath: receiptPath,
    };
  }

  // ② dryRun 模式：只读检查，绝不写库、不建库、不写凭据
  if (dryRun) {
    const sqlite = inspectSqliteReadonly(dbAbs);
    const existing = sqlite.importedShaMap.get(parsed.sha256) || null;
    return {
      ok: true,
      code: existing ? 'ALREADY_MIGRATED' : 'DRY_RUN',
      dryRun: true,
      alreadyMigrated: Boolean(existing),
      batchId: existing ? existing.batchId : null,
      sourceFile: sourceAbs,
      dbPath: dbAbs,
      sourceSha256: parsed.sha256,
      sourceBytes: parsed.bytes,
      hasBom: parsed.hasBom,
      physicalLines: parsed.physicalLines,
      blankLines: parsed.blankLines,
      rowsPlanned: parsed.rows.length,
      rowsMigrated: 0,
      rowsByType: parsed.rowsByType,
      totalRowsInSqlite: sqlite.sqliteRows,
      dbExists: sqlite.exists,
      retired: isJsonlRetired(sourceAbs),
      wouldRetire: Boolean(retire && !isJsonlRetired(sourceAbs)),
      retiredReceiptPath: receiptPath,
    };
  }

  // ③ 真实迁移：受跨进程写锁保护
  return await withMetaWriteLock(dbAbs, 'ledger-migration', async () => {
    fs.mkdirSync(path.dirname(dbAbs), { recursive: true });
    const store = openMetaStore({ path: dbAbs, mode: 'readwrite', migrateOnOpen: true });
    try {
      store.ensureReady();
      const db = store.db;

      // 幂等检查：相同 source_sha256 直接跳过，0 重复行
      const existing = db.prepare('SELECT batch_id, rows_imported, imported_at FROM mo_import_batches WHERE source_sha256 = ?').get(parsed.sha256);
      if (existing) {
        const totalRowsInSqlite = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
        const batchId = Number(existing.batch_id);
        const existingRowsImported = Number(existing.rows_imported);
        let retired = isJsonlRetired(sourceAbs);
        let chmodReadOnly = null;
        if (retire && !retired) {
          const receiptPayload = {
            status: RETIRED_STATUS,
            retiredAt: new Date().toISOString(),
            sourceFile: sourceAbs,
            sourceSha256: parsed.sha256,
            sourceBytes: parsed.bytes,
            batchId,
            rowsMigrated: existingRowsImported,
            totalRowsInSqlite,
            targetDb: dbAbs,
            importer: importerName,
            note: '原 JSONL 账本已无损迁移至 SQLite mo_ledger 并退役为只读归档，保留原始档案不删除。',
          };
          writeRetiredReceiptAtomic(sourceAbs, receiptPayload);
          chmodReadOnly = trySetReadonly(sourceAbs);
          retired = isJsonlRetired(sourceAbs);
        }
        return {
          ok: true,
          code: 'ALREADY_MIGRATED',
          dryRun: false,
          alreadyMigrated: true,
          batchId,
          rowsMigrated: 0,
          existingRowsImported,
          totalRowsInSqlite,
          sourceFile: sourceAbs,
          dbPath: dbAbs,
          sourceSha256: parsed.sha256,
          sourceBytes: parsed.bytes,
          hasBom: parsed.hasBom,
          physicalLines: parsed.physicalLines,
          blankLines: parsed.blankLines,
          rowsByType: parsed.rowsByType,
          retired,
          retiredReceiptPath: receiptPath,
          chmodReadOnly,
        };
      }

      const countBefore = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
      const importedAt = new Date().toISOString();

      const insertBatch = db.prepare([
        'INSERT INTO mo_import_batches',
        '(source_path, source_sha256, source_bytes, physical_lines, blank_lines, rows_imported, imported_at, importer)',
        'VALUES (?,?,?,?,?,?,?,?)',
      ].join(' '));
      const insertRow = db.prepare([
        'INSERT INTO mo_ledger',
        '(t, type, text, by, actor_session, ref, feel, by_user, legacy_line, legacy_raw, import_batch_id)',
        'VALUES (?,?,?,?,NULL,?,?,?,?,?,?)',
      ].join(' '));

      let batchId = null;
      let firstRowId = null;
      let lastRowId = null;

      db.exec('BEGIN IMMEDIATE');
      try {
        const bRes = insertBatch.run(
          sourceAbs,
          parsed.sha256,
          parsed.bytes,
          parsed.physicalLines,
          parsed.blankLines,
          parsed.rows.length,
          importedAt,
          importerName,
        );
        batchId = Number(bRes.lastInsertRowid);

        for (const r of parsed.rows) {
          const ins = insertRow.run(
            r.t,
            r.type,
            r.text,
            r.by,
            r.ref,
            r.feel,
            r.by_user,
            r.legacy_line,
            r.legacy_raw,
            batchId,
          );
          const rid = Number(ins.lastInsertRowid);
          if (firstRowId === null) firstRowId = rid;
          lastRowId = rid;
        }

        // 事务内核验：条数、唯一行号、actor_session 恒 NULL、legacy_raw 完整
        const verify = db.prepare([
          'SELECT COUNT(*) AS n, COUNT(DISTINCT legacy_line) AS d,',
          '  SUM(CASE WHEN actor_session IS NOT NULL THEN 1 ELSE 0 END) AS with_actor,',
          '  SUM(CASE WHEN legacy_raw IS NULL THEN 1 ELSE 0 END) AS missing_raw',
          'FROM mo_ledger WHERE import_batch_id = ?',
        ].join(' ')).get(batchId);

        if (
          Number(verify.n) !== parsed.rows.length
          || Number(verify.d) !== parsed.rows.length
          || Number(verify.with_actor || 0) !== 0
          || Number(verify.missing_raw || 0) !== 0
        ) {
          throw new Error('in-transaction verification mismatch: expected ' + parsed.rows.length + ', got ' + JSON.stringify(verify));
        }
        db.exec('COMMIT');
      } catch (err) {
        try { db.exec('ROLLBACK'); } catch { /* ignore */ }
        return {
          ok: false,
          code: 'MIGRATION_WRITE_FAILED',
          message: 'migration failed and rolled back: ' + String((err && err.message) || err),
          sourceFile: sourceAbs,
          dbPath: dbAbs,
          sourceSha256: parsed.sha256,
        };
      }

      // 事务提交后复核：总行数与批次行数 100% 匹配
      const verifiedBatchRows = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger WHERE import_batch_id = ?').get(batchId).n);
      const totalRowsInSqlite = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
      if (verifiedBatchRows !== parsed.rows.length || totalRowsInSqlite !== countBefore + parsed.rows.length) {
        return {
          ok: false,
          code: 'MIGRATION_VERIFY_FAILED',
          message: 'post-commit row count verification mismatch',
          expectedBatchRows: parsed.rows.length,
          verifiedBatchRows,
          countBefore,
          totalRowsInSqlite,
          batchId,
          sourceFile: sourceAbs,
          dbPath: dbAbs,
        };
      }

      // 退役原 JSONL：写伴生 .retired.json 凭据并尝试置只读（绝不删除原始档案）
      let retired = false;
      let retiredReceipt = null;
      let chmodReadOnly = null;
      if (retire) {
        retiredReceipt = {
          status: RETIRED_STATUS,
          retiredAt: new Date().toISOString(),
          sourceFile: sourceAbs,
          sourceSha256: parsed.sha256,
          sourceBytes: parsed.bytes,
          batchId,
          rowsMigrated: parsed.rows.length,
          totalRowsInSqlite,
          targetDb: dbAbs,
          importer: importerName,
          note: '原 JSONL 账本已无损迁移至 SQLite mo_ledger 并退役为只读归档，保留原始档案不删除。',
        };
        writeRetiredReceiptAtomic(sourceAbs, retiredReceipt);
        chmodReadOnly = trySetReadonly(sourceAbs);
        retired = isJsonlRetired(sourceAbs);
      }

      return {
        ok: true,
        code: 'MIGRATED',
        dryRun: false,
        alreadyMigrated: false,
        batchId,
        importedAt,
        sourceFile: sourceAbs,
        dbPath: dbAbs,
        sourceSha256: parsed.sha256,
        sourceBytes: parsed.bytes,
        hasBom: parsed.hasBom,
        physicalLines: parsed.physicalLines,
        blankLines: parsed.blankLines,
        rowsMigrated: parsed.rows.length,
        rowsByType: parsed.rowsByType,
        firstRowId,
        lastRowId,
        countBefore,
        totalRowsInSqlite,
        retired,
        retiredReceiptPath: retire ? receiptPath : null,
        retiredReceipt,
        chmodReadOnly,
      };
    } finally {
      try { if (!store.closed) store.close(); } catch { /* ignore */ }
    }
  }, lockWaitMs !== undefined ? { waitMs: lockWaitMs } : {});
}
