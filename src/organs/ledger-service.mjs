// src/organs/ledger-service.mjs —— SQLite-Only《墨》账本服务（彻底告别 JSONL 双写分叉）
// ============================================================================
// 核心设计：
//   1. 100% 读写走 SQLite mo_ledger，永不创建、打开或追加任何 JSONL 账本文件；
//   2. ref 门牌强校验与结构化解析（validateLedgerRef / parseLedgerRef）；
//   3. 受控写通道 append()：
//        · readonly 硬拒；
//        · ref 门牌格式硬校验（INVALID_REF）；
//        · fact / gain / loss / shelved / persona / container 默认放行；
//        · promise 双闸门死守：须同时满足 byUser===true && allowPromise===true，
//          且通过 SQLite mo_ledger_promise_gate（当前 live lead 全量 UUID 校验）；
//        · lead 须带完整 canonical UUID sessionId + 非空合法 ref + 世代自述（第 N 代）；
//        · 真实落盘库写入受 withMetaWriteLock 跨进程互斥保护；
//   4. 墨 ⇄ ECHO 双向追溯 traceRef(rowId, { echoStore }) & findByRef(ptr)；
//   5. 首装防空种子 ensureFirstInstallSeed({ version, hostName })，幂等可重复调用。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { openMetaStore, parsePtr } from '../db/index.mjs';
import { clampInt } from '../util/clamp-int.mjs';
import { withMetaWriteLock } from '../db/meta-lock.mjs';
import { ledgerSupersededSql } from '../db/ledger-validity.mjs';
import { inspectLedgerMigration, isJsonlRetired, readRetiredReceipt, retiredReceiptPathFor } from '../db/ledger-migration.mjs';
import { TYPES, LABEL, normId, localIso } from './ledger.mjs';
import {
  allowed,
  isPrivilegedViewer,
  isValidAudience,
  isValidScene,
  redactBeforePersist,
  redactForViewer,
  inferAudienceFromContext,
  inferAudienceFromStorageRow,
  DEFAULT_AUDIENCE,
  DEFAULT_SCENE,
} from '../security/audience-policy.mjs';

export { TYPES, LABEL, normId };

/** 首装种子默认系统初始化 UUID（RFC 4122 v4 规范形状，不冒充任意真实会话）。 */
export const SYSTEM_SEED_SESSION_ID = '00000000-0000-4000-8000-000000000001';

/**
 * 首装种子那条 fact 的正文开头（ensureFirstInstallSeed 写的）。记忆同步导出时据此排除种子：
 * ★ 不能只看写入者 —— SYSTEM_SEED_SESSION_ID 同时是 defaultSessionId，MCP 工具、hmm 调度器没有会话时也用它写正常记忆。
 */
export const FIRST_INSTALL_SEED_FACT_PREFIX = '《墨》账本 SQLite（mo_ledger）初始化完成';

/** 默认放行的非特权记忆类型。 */
export const STANDARD_WRITE_TYPES = Object.freeze(['fact', 'gain', 'loss', 'shelved', 'persona', 'container']);

const CANONICAL_UUID_RE = /^(?:session-)?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const MO_REF_RE = /^墨:([1-9]\d{0,11})$/;
const FILE_REF_RE = /^file:([^\r\n]+):([1-9]\d{0,9})(?:-([1-9]\d{0,9}))?$/;
const SESSION_REF_RE = /^session:([A-Za-z0-9._~:-]{1,128})$/;
const ECHO_REF_RE = /^echo:([A-Za-z0-9._~:#/-]{1,160})$/;

const REF_HELP = '允许的门牌前缀：墨:<行号> | log:<sid>#seq=<n> | v4log:<sid>#seq=<n> | file:<路径>:<行号> | session:<id> | echo:<id>';

/**
 * 解析《墨》ref 门牌。
 * 合法时返回 { kind, ptr, session, seq, rowId, file, line, ... }，非法返回 null。
 */
export function parseLedgerRef(ref) {
  if (typeof ref !== 'string') return null;
  if (ref.length === 0 || ref !== ref.trim() || /[\r\n\t\0]/.test(ref)) return null;

  // 1. 墨:<行号>
  const mo = MO_REF_RE.exec(ref);
  if (mo) {
    const rowId = Number(mo[1]);
    if (!Number.isSafeInteger(rowId) || rowId < 1) return null;
    return {
      kind: 'mo',
      ptr: ref,
      session: null,
      seq: null,
      rowId,
      file: null,
      line: rowId,
      id: mo[1],
    };
  }

  // 2 & 3. log:<sid>#seq=<n> / v4log:<sid>#seq=<n>
  if (ref.startsWith('log:') || ref.startsWith('v4log:')) {
    try {
      const p = parsePtr(ref);
      if (p.namespace !== 'log' && p.namespace !== 'v4log') return null;
      return {
        kind: p.namespace,
        ptr: p.raw,
        namespace: p.namespace,
        session: p.sessionId,
        seq: p.seq,
        rowId: null,
        file: null,
        line: null,
        id: null,
      };
    } catch {
      return null;
    }
  }

  // 4. file:<路径>:<行号>（兼容可选行区间 :<起>-<止>）
  const fm = FILE_REF_RE.exec(ref);
  if (fm) {
    const filePath = fm[1];
    const line = Number(fm[2]);
    const endLine = fm[3] ? Number(fm[3]) : null;
    if (!filePath || filePath !== filePath.trim() || filePath.startsWith(':')) return null;
    if (!Number.isSafeInteger(line) || line < 1) return null;
    if (endLine !== null && (!Number.isSafeInteger(endLine) || endLine < line)) return null;
    return {
      kind: 'file',
      ptr: ref,
      session: null,
      seq: null,
      rowId: null,
      file: filePath,
      line,
      endLine,
      id: null,
    };
  }

  // 5. session:<id>
  const sm = SESSION_REF_RE.exec(ref);
  if (sm) {
    const id = sm[1];
    if (!/[A-Za-z0-9]/.test(id)) return null;
    return {
      kind: 'session',
      ptr: ref,
      session: id,
      seq: null,
      rowId: null,
      file: null,
      line: null,
      id,
    };
  }

  // 6. echo:<id>
  const em = ECHO_REF_RE.exec(ref);
  if (em) {
    const id = em[1];
    if (!/[A-Za-z0-9]/.test(id)) return null;
    return {
      kind: 'echo',
      ptr: ref,
      session: null,
      seq: null,
      rowId: null,
      file: null,
      line: null,
      id,
    };
  }

  return null;
}

/**
 * 强校验《墨》ref 门牌格式。
 * @returns {{ ok: boolean, valid: boolean, kind?: string, code?: 'INVALID_REF', reason?: string, parsed: object|null }}
 */
export function validateLedgerRef(ref) {
  if (typeof ref !== 'string') {
    return { ok: false, valid: false, code: 'INVALID_REF', reason: 'ref 必须是非空字符串；' + REF_HELP, parsed: null };
  }
  if (ref.trim().length === 0) {
    return { ok: false, valid: false, code: 'INVALID_REF', reason: 'ref 不能为空白字符串；' + REF_HELP, parsed: null };
  }
  if (ref !== ref.trim() || /[\r\n\t\0]/.test(ref)) {
    return { ok: false, valid: false, code: 'INVALID_REF', reason: 'ref 不能包含首尾空白或控制字符；' + REF_HELP, parsed: null };
  }
  const parsed = parseLedgerRef(ref);
  if (!parsed) {
    return { ok: false, valid: false, code: 'INVALID_REF', reason: '非法 ref 门牌格式「' + ref.slice(0, 80) + '」；' + REF_HELP, parsed: null };
  }
  return { ok: true, valid: true, kind: parsed.kind, parsed };
}

function mapRow(r) {
  if (!r) return null;
  const rowId = Number(r.row_id !== undefined ? r.row_id : r.rowId);
  const actorSession = r.actor_session !== undefined ? r.actor_session : (r.actorSession !== undefined ? r.actorSession : null);
  const legacyLineRaw = r.legacy_line !== undefined ? r.legacy_line : r.legacyLine;
  const batchRaw = r.import_batch_id !== undefined ? r.import_batch_id : r.importBatchId;
  const legacyLine = legacyLineRaw == null ? null : Number(legacyLineRaw);
  const importBatchId = batchRaw == null ? null : Number(batchRaw);
  const byUserVal = r.by_user !== undefined ? Boolean(r.by_user) : Boolean(r.byUser);
  const audience = r.audience != null && String(r.audience).trim() !== '' ? String(r.audience) : DEFAULT_AUDIENCE;
  const scene = r.scene != null && String(r.scene).trim() !== '' ? String(r.scene) : DEFAULT_SCENE;
  return {
    rowId,
    t: r.t,
    type: r.type,
    label: LABEL[r.type] || r.type,
    text: r.text,
    by: r.by,
    actorSession: actorSession == null ? null : String(actorSession),
    ref: r.ref == null ? null : String(r.ref),
    feel: r.feel == null ? null : String(r.feel),
    byUser: byUserVal,
    legacyLine,
    importBatchId,
    imported: importBatchId !== null || legacyLine !== null,
    ...(r.superseded===1||r.superseded===true?{superseded:true}:{}),
    audience,
    scene,
  };
}

// ── 记忆同步导入行的来源标签（agent-soul-memsync/v1 第 6 节）──────────────────
// 导入批次 source_path = 'sync:<对端 instanceId>' 的行，召回 / 检索时附上
//   origin      「来自 <label>」
//   originRef   原始门牌 墨@<label>:<对端 row>
//   originInstance 对端实例 ID
// label 由手机通道注册的解析器给（读 <dataDir>/memsync-state.json），取不到用 sync:<前 8 位>。
// ★ 用模块级解析器而不是 createLedgerService 的参数：本进程里还有好几处临时 new 的服务
//   （MCP 工具、ECHO 查询），它们都要带同一个标签，挨个改创建点不现实。
let syncOriginLabelResolver = null;

/** 手机通道启动时注册：(instanceId) => label|null。传 null 取消。 */
export function setSyncOriginLabelResolver(fn) {
  syncOriginLabelResolver = typeof fn === 'function' ? fn : null;
}

// sync:<instanceId>#<纪元 12 位>（12-10 协议修订带纪元）；不带纪元的老写法也认
const SYNC_SOURCE_RE = /^sync:([0-9a-f]{32})(?:#[0-9a-f]{12})?$/;

/**
 * 按导入批次的 source_path 算来源标签；不是 sync:* 来源返回 null。
 * label 优先级：本进程注册的解析器（状态文件里最新的名字）→ 导入时写进 legacy_raw 的 originLabel → sync:<前 8 位>。
 * ★ 第二档是给没注册解析器的进程用的（MCP 子进程、Worker、另起进程读库），它们读不到 memsync-state.json 也能标出名字。
 */
export function syncOriginFor(sourcePath, legacyLine, storedLabel = '') {
  const m = SYNC_SOURCE_RE.exec(String(sourcePath || ''));
  if (!m) return null;
  const id = m[1];
  let label = '';
  if (syncOriginLabelResolver) {
    try { label = String(syncOriginLabelResolver(id) || '').trim(); } catch { label = ''; }
  }
  if (!label || label === 'sync:' + id.slice(0, 8)) label = String(storedLabel || '').trim() || label;
  if (!label) label = 'sync:' + id.slice(0, 8);
  return {
    origin: '来自 ' + label,
    originRef: legacyLine == null ? null : '墨@' + label + ':' + legacyLine,
    originInstance: id,
  };
}

function redactRowForNonOwner(row, viewer) {
  if (!row) return null;
  if (isPrivilegedViewer(viewer)) return row;
  return {
    ...row,
    text: redactForViewer(row.text, viewer),
    feel: row.feel == null ? null : redactForViewer(row.feel, viewer),
    ref: row.ref && row.ref.startsWith('file:') ? redactForViewer(row.ref, viewer) : row.ref,
  };
}

function extractSqliteGateCode(err) {
  const msg = String((err && err.message) || err || '');
  const markers = [
    'MO_PROMISE_DELEGATED',
    'MO_NOT_CURRENT_LEAD',
    'MO_NO_LEAD',
    'MO_ACTOR_REQUIRED',
    'MO_LEAD_REF_REQUIRED',
    'MO_LEAD_GENERATION_REQUIRED',
    'MO_APPEND_ONLY',
  ];
  for (const m of markers) {
    if (msg.includes(m)) return m;
  }
  return (err && err.code) || 'STORE_WRITE_FAILED';
}

function normalizeRetiredList(retiredJsonlFiles) {
  const raw = Array.isArray(retiredJsonlFiles) ? retiredJsonlFiles : (retiredJsonlFiles ? [retiredJsonlFiles] : []);
  const seen = new Set();
  const out = [];
  for (const item of raw) {
    const s = String(item || '').trim();
    if (!s) continue;
    const abs = path.resolve(s);
    const key = process.platform === 'win32' ? abs.toLowerCase() : abs;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(abs);
  }
  return out;
}

/**
 * 创建 SQLite-Only《墨》账本服务（彻底告别 JSONL 双写分叉）。
 *
 * @param {object} opts
 * @param {string} [opts.dbPath]               SQLite meta.sqlite 路径
 * @param {object} [opts.store]                已打开的 MetaStore 实例（可选；与 dbPath 二选一或同时传入）
 * @param {string[]} [opts.retiredJsonlFiles]  仅用于只读观测的退役 JSONL 路径清单（永不写入）
 * @param {boolean} [opts.readonly=false]      是否只读模式（true 时所有写操作直接拒 READONLY）
 * @param {string|null} [opts.defaultSessionId=null] 默认写入者 canonical UUID
 */
export function createLedgerService({
  dbPath = null,
  store = null,
  retiredJsonlFiles = [],
  readonly = false,
  defaultSessionId = null,
} = {}) {
  const externalStore = store || null;
  const resolvedDbPath = dbPath
    ? (dbPath === ':memory:' ? ':memory:' : path.resolve(String(dbPath)))
    : (externalStore && externalStore.path ? externalStore.path : null);

  if (!externalStore && !resolvedDbPath) {
    throw new TypeError('createLedgerService requires either { store } or { dbPath }');
  }

  const effectiveReadonly = Boolean(readonly || (externalStore && externalStore.readOnly));
  const retiredFiles = normalizeRetiredList(retiredJsonlFiles);

  let ownedStore = null;
  let hasImportBatchCol = null;

  function ensureStore() {
    if (externalStore) {
      if (!effectiveReadonly && !externalStore.state.ready && !externalStore.state.tooNew && !externalStore.state.historyBroken) {
        externalStore.migrate();
      }
      externalStore.ensureReady();
      return externalStore;
    }
    if (!ownedStore || ownedStore.closed) {
      if (effectiveReadonly && resolvedDbPath !== ':memory:' && !fs.existsSync(resolvedDbPath)) {
        const err = new Error('ledger database does not exist in readonly mode: ' + resolvedDbPath);
        err.code = 'LEDGER_DB_NOT_FOUND';
        throw err;
      }
      if (!effectiveReadonly && resolvedDbPath !== ':memory:') {
        fs.mkdirSync(path.dirname(resolvedDbPath), { recursive: true });
      }
      ownedStore = openMetaStore({
        path: resolvedDbPath,
        mode: effectiveReadonly ? 'readonly' : 'readwrite',
        migrateOnOpen: !effectiveReadonly,
      });
    }
    ownedStore.ensureReady();
    return ownedStore;
  }

  function hasImportBatch(db) {
    if (hasImportBatchCol === null) {
      try {
        hasImportBatchCol = db.prepare('PRAGMA table_info(mo_ledger)').all().some((c) => c.name === 'import_batch_id');
      } catch {
        hasImportBatchCol = false;
      }
    }
    return hasImportBatchCol;
  }

  function hasVisibilityTable(db) {
    try {
      const row = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'mo_ledger_visibility'").get();
      return Boolean(row && row.name === 'mo_ledger_visibility');
    } catch {
      return false;
    }
  }

  function ensureVisibilityTable(db) {
    db.exec([
      'CREATE TABLE IF NOT EXISTS mo_ledger_visibility (',
      '  row_id INTEGER PRIMARY KEY,',
      "  audience TEXT NOT NULL DEFAULT 'self',",
      "  scene TEXT NOT NULL DEFAULT 'direct'",
      ')',
    ].join(' '));
  }

  function selectColumns(db, alias = '') {
    const p = alias ? alias + '.' : '';
    return p + 'row_id, ' + p + 't, ' + p + 'type, ' + p + 'text, ' + p + 'by, '
      + p + 'actor_session, ' + p + 'ref, ' + p + 'feel, ' + p + 'by_user, ' + p + 'legacy_line'
      + (hasImportBatch(db) ? ', ' + p + 'import_batch_id' : '');
  }

  function selectFromWithVisibility(db) {
    const fields=selectColumns(db,'m')+', '+ledgerSupersededSql(db);
    if (hasVisibilityTable(db)) {
      return 'SELECT ' + fields + ', v.audience AS audience, v.scene AS scene'
        + ' FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id';
    }
    return 'SELECT ' + fields + ' FROM mo_ledger m';
  }

  function loadVisibilityMap(db) {
    const map = new Map();
    if (!hasVisibilityTable(db)) return map;
    try {
      for (const r of db.prepare('SELECT row_id, audience, scene FROM mo_ledger_visibility').all()) {
        map.set(Number(r.row_id), {
          audience: r.audience || DEFAULT_AUDIENCE,
          scene: r.scene || DEFAULT_SCENE,
        });
      }
    } catch { /* ignore */ }
    return map;
  }

  function liveLeadSql(db) {
    return hasImportBatch(db) ? 'import_batch_id IS NULL' : '1 = 1';
  }

  async function runLockedWrite(owner, fn) {
    if (resolvedDbPath && resolvedDbPath !== ':memory:') {
      return await withMetaWriteLock(resolvedDbPath, owner, fn);
    }
    return await fn(null);
  }

  // 批次 → { source_path, 导入时记下的来源名 } 的缓存（批次表只追加，一个批次的行一起写入，缓存不会过期）
  const batchSourceCache = new Map();

  /** 同步批次的来源名：取这一批任意一行 legacy_raw 里的 originLabel（同一页同一个来源名）。 */
  function storedSyncLabel(db, batchId) {
    try {
      const r = db.prepare('SELECT legacy_raw FROM mo_ledger WHERE import_batch_id = ? LIMIT 1').get(batchId);
      const j = r && r.legacy_raw ? JSON.parse(String(r.legacy_raw)) : null;
      return j && typeof j.originLabel === 'string' ? j.originLabel : '';
    } catch { return ''; }
  }

  /** 给导入行附上记忆同步来源标签（就地改并返回同一个数组 / 对象）。 */
  function decorateOrigins(db, rowsOrRow) {
    const list = Array.isArray(rowsOrRow) ? rowsOrRow : (rowsOrRow ? [rowsOrRow] : []);
    const need = [];
    for (const r of list) {
      if (r && r.importBatchId != null && !batchSourceCache.has(r.importBatchId)) need.push(r.importBatchId);
    }
    if (need.length) {
      try {
        const uniq = [...new Set(need)];
        for (let i = 0; i < uniq.length; i += 500) {
          const chunk = uniq.slice(i, i + 500);
          const got = db.prepare('SELECT batch_id, source_path FROM mo_import_batches WHERE batch_id IN (' + chunk.map(() => '?').join(',') + ')').all(...chunk);
          for (const g of got) {
            const id = Number(g.batch_id);
            const sp = String(g.source_path || '');
            batchSourceCache.set(id, { sourcePath: sp, label: SYNC_SOURCE_RE.test(sp) ? storedSyncLabel(db, id) : '' });
          }
        }
      } catch { /* 老库没有批次表：没有来源可标 */ }
    }
    for (const r of list) {
      if (!r || r.importBatchId == null) continue;
      const b = batchSourceCache.get(r.importBatchId);
      const o = b ? syncOriginFor(b.sourcePath, r.legacyLine, b.label) : null;
      if (o) Object.assign(r, o);
    }
    return rowsOrRow;
  }

  const service = {
    backend: 'sqlite',
    readonly: effectiveReadonly,
    dbPath: resolvedDbPath,
    file: resolvedDbPath || '',
    retiredJsonlFiles: [...retiredFiles],

    /** 按条件列出账本条目（默认按 row_id 倒序，最新在前；100% 走 SQLite mo_ledger，支持可选 viewer/audience/scene 隔离）。 */
    list({ type = null, limit = 50, since = null, q = null, viewer = undefined, audience = null, scene = null } = {}) {
      const s = ensureStore();
      const db = s.db;
      const cap = clampInt(limit, 50, 1, 100000);
      const where = [];
      const params = [];
      if (type !== undefined && type !== null && String(type).trim() !== '') {
        where.push('m.type = ?');
        params.push(String(type));
      }
      if (since !== undefined && since !== null && String(since).trim() !== '') {
        where.push('m.t >= ?');
        params.push(String(since));
      }
      const needle = typeof q === 'string' && q.trim() !== '' ? q.trim() : null;
      if (needle !== null) {
        const lower = needle.toLowerCase();
        where.push("(instr(lower(m.text), ?) > 0 OR instr(lower(coalesce(m.feel, '')), ?) > 0 OR instr(lower(coalesce(m.ref, '')), ?) > 0 OR instr(lower(m.by), ?) > 0)");
        params.push(lower, lower, lower, lower);
      }
      const hasViewer = viewer !== undefined;
      const wantAudience = audience != null && String(audience).trim() !== '' ? String(audience).trim() : null;
      const wantScene = scene != null && String(scene).trim() !== '' ? String(scene).trim() : null;
      const needsPostFilter = hasViewer || wantAudience !== null || wantScene !== null;

      const sql = selectFromWithVisibility(db)
        + (where.length ? ' WHERE ' + where.join(' AND ') : '')
        + ' ORDER BY m.row_id DESC'
        + (needsPostFilter ? '' : ' LIMIT ?');
      const rows = needsPostFilter
        ? db.prepare(sql).all(...params)
        : db.prepare(sql).all(...params, cap);

      const mapped = decorateOrigins(db, rows.map(mapRow));
      if (!needsPostFilter) return mapped;

      const out = [];
      for (const row of mapped) {
        if (wantAudience !== null && row.audience !== wantAudience) continue;
        if (wantScene !== null && row.scene !== wantScene) continue;
        if (hasViewer && !allowed(row, viewer)) continue;
        out.push(hasViewer ? redactRowForNonOwner(row, viewer) : row);
        if (out.length >= cap) break;
      }
      return out;
    },

    /** Explicit paged view with count metadata. Existing list() remains array compatible. */
    listPage(options = {}) {
      const rows = service.list(options);
      const totalCount = service.list({ ...options, limit: 100000 }).length;
      return { items: rows, totalCount, returnedCount: rows.length, truncated: rows.length < totalCount };
    },

    /** Stream every visible row in stable row_id order. No list limit or legacy-line lookup. */
    *scanRows({ viewer } = {}) {
      const db = ensureStore().db;
      const stmt = db.prepare(selectFromWithVisibility(db) + ' ORDER BY m.row_id ASC');
      for (const raw of stmt.iterate()) {
        const row = mapRow(raw);
        if (viewer !== undefined && !allowed(row, viewer)) continue;
        yield viewer === undefined ? row : redactRowForNonOwner(row, viewer);
      }
    },

    /** 全量账本条目（按 row_id 升序；兼容 yantai 等全量消费者，支持可选 viewer 过滤与脱敏）。 */
    all(options = {}) {
      const s = ensureStore();
      const visMap = loadVisibilityMap(s.db);
      const hasViewer = options && Object.prototype.hasOwnProperty.call(options, 'viewer') && options.viewer !== undefined;
      const viewer = hasViewer ? options.viewer : undefined;
      const rows = s.listLedgerAll(options).map((r) => {
        const mapped = mapRow(r);
        const vis = visMap.get(mapped.rowId);
        if (vis) {
          mapped.audience = vis.audience;
          mapped.scene = vis.scene;
        }
        return mapped;
      });
      decorateOrigins(s.db, rows);
      if (!hasViewer) return rows;
      return rows.filter((r) => allowed(r, viewer)).map((r) => redactRowForNonOwner(r, viewer));
    },

    /** 按 row_id 精确读取单条《墨》记录（支持可选 viewer 隔离）。 */
    getByRowId(rowId, opts = {}) {
      const n = Number(rowId);
      if (!Number.isSafeInteger(n) || n < 1) return null;
      const s = ensureStore();
      const db = s.db;
      const row = db.prepare(selectFromWithVisibility(db) + ' WHERE m.row_id = ?').get(n);
      const mapped = decorateOrigins(db, mapRow(row));
      if (!mapped) return null;
      const hasViewer = opts && Object.prototype.hasOwnProperty.call(opts, 'viewer') && opts.viewer !== undefined;
      if (hasViewer) {
        if (!allowed(mapped, opts.viewer)) return null;
        return redactRowForNonOwner(mapped, opts.viewer);
      }
      return mapped;
    },

    /** 反向溯源：按 ref / ECHO 门牌查找所有引用该门牌的《墨》记录（支持可选 viewer 隔离）。 */
    findByRef(refOrPtr, { limit = 50, viewer = undefined } = {}) {
      const target = String(refOrPtr == null ? '' : refOrPtr).trim();
      if (!target) return [];
      const s = ensureStore();
      const db = s.db;
      const cap = Math.max(1, Math.min(1000, Number.isFinite(Number(limit)) ? Math.trunc(Number(limit)) : 50));
      const hasViewer = viewer !== undefined;
      const rows = hasViewer
        ? db.prepare(selectFromWithVisibility(db) + ' WHERE m.ref = ? ORDER BY m.row_id DESC').all(target)
        : db.prepare(selectFromWithVisibility(db) + ' WHERE m.ref = ? ORDER BY m.row_id DESC LIMIT ?').all(target, cap);
      const mapped = decorateOrigins(db, rows.map(mapRow));
      if (!hasViewer) return mapped;
      const out = [];
      for (const row of mapped) {
        if (!allowed(row, viewer)) continue;
        out.push(redactRowForNonOwner(row, viewer));
        if (out.length >= cap) break;
      }
      return out;
    },

    /** 当前 live 主导（仅认 import_batch_id IS NULL 的本机 lead，历史导入 lead 永不参与）。 */
    currentLead() {
      const s = ensureStore();
      const db = s.db;
      const row = db.prepare(
        'SELECT ' + selectColumns(db) + " FROM mo_ledger WHERE type = 'lead' AND " + liveLeadSql(db) + ' ORDER BY row_id DESC LIMIT 1',
      ).get();
      if (!row) return null;
      const mapped = mapRow(row);
      return {
        rowId: mapped.rowId,
        t: mapped.t,
        text: mapped.text,
        by: mapped.by,
        actorSession: mapped.actorSession,
        ref: mapped.ref,
      };
    },

    /** 统计概览（100% 走 SQLite mo_ledger）。 */
    stats() {
      const s = ensureStore();
      const db = s.db;
      const total = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
      const hasBatch = hasImportBatch(db);
      const liveCount = hasBatch
        ? Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger WHERE import_batch_id IS NULL').get().n)
        : total;
      const importedCount = total - liveCount;
      const byType = {};
      for (const ty of TYPES) byType[ty] = 0;
      for (const r of db.prepare('SELECT type, COUNT(*) AS n FROM mo_ledger GROUP BY type').all()) {
        byType[r.type] = Number(r.n);
      }
      const firstRow = db.prepare('SELECT t FROM mo_ledger ORDER BY row_id ASC LIMIT 1').get();
      const lastRow = db.prepare('SELECT t FROM mo_ledger ORDER BY row_id DESC LIMIT 1').get();
      const lead = service.currentLead();
      let batches = 0;
      try {
        const b = db.prepare('SELECT COUNT(*) AS n FROM mo_import_batches').get();
        batches = Number(b ? b.n : 0);
      } catch {
        batches = 0;
      }
      return {
        backend: 'sqlite',
        dbPath: resolvedDbPath,
        readonly: effectiveReadonly,
        total,
        liveCount,
        importedCount,
        byType,
        lead: lead ? lead.by : null,
        leadNorm: lead ? normId(lead.by) : null,
        leadActorSession: lead ? lead.actorSession : null,
        latestLead: lead,
        first: firstRow ? firstRow.t : null,
        last: lastRow ? lastRow.t : null,
        batches,
      };
    },

    /** 只读查看迁移与退役状态（不触碰写锁、不改文件）。 */
    migrationStatus() {
      if (resolvedDbPath && resolvedDbPath !== ':memory:') {
        const report = inspectLedgerMigration({ dbPath: resolvedDbPath, jsonlPaths: retiredFiles });
        return {
          backend: 'sqlite',
          dbPath: resolvedDbPath,
          readonly: effectiveReadonly,
          sqliteRows: report.sqlite.sqliteRows,
          liveRows: report.sqlite.liveRows,
          importedRows: report.sqlite.importedRows,
          batches: report.sqlite.batches,
          retiredJsonl: report.jsonl.map((item) => ({
            path: item.path,
            exists: item.exists,
            retired: item.retired,
            alreadyMigrated: item.alreadyMigrated,
            batchId: item.batchId,
            retiredReceiptPath: item.retiredReceiptPath,
            retiredReceipt: item.retiredReceipt,
          })),
        };
      }
      const st = service.stats();
      return {
        backend: 'sqlite',
        dbPath: resolvedDbPath,
        readonly: effectiveReadonly,
        sqliteRows: st.total,
        liveRows: st.liveCount,
        importedRows: st.importedCount,
        batches: [],
        retiredJsonl: retiredFiles.map((f) => ({
          path: f,
          exists: fs.existsSync(f),
          retired: isJsonlRetired(f),
          alreadyMigrated: false,
          batchId: null,
          retiredReceiptPath: retiredReceiptPathFor(f),
          retiredReceipt: readRetiredReceipt(f),
        })),
      };
    },

    /**
     * 受控主动记忆写通道（100% SQLite-Only，永不碰 JSONL）。
     */
    async append({
      type,
      text,
      sessionId = null,
      ref = undefined,
      feel = undefined,
      byUser = false,
      allowPromise = false,
      delegated = false,
      t = undefined,
      audience = undefined,
      scene = undefined,
      groupId = undefined,
      peerId = undefined,
      source = undefined,
    } = {}) {
      // ① 只读态最先拦截，绝不触碰锁与库
      if (effectiveReadonly) {
        return {
          ok: false,
          code: 'READONLY',
          message: 'LedgerService 处于只读模式（readonly: true），拒绝写入',
        };
      }

      // ①b 显式受众/场景标签严格校验（fail-closed）
      if (audience !== undefined && audience !== null && !isValidAudience(audience)) {
        return {
          ok: false,
          code: 'INVALID_AUDIENCE',
          message: '非法受众标签 audience: ' + JSON.stringify(audience),
        };
      }
      if (scene !== undefined && scene !== null && !isValidScene(scene)) {
        return {
          ok: false,
          code: 'INVALID_SCENE',
          message: '非法场景标签 scene: ' + JSON.stringify(scene),
        };
      }
      const vis = inferAudienceFromContext({ source, scene, groupId, peerId, audience });

      // ② 类型与正文校验
      if (typeof type !== 'string' || !TYPES.includes(type)) {
        return {
          ok: false,
          code: 'BAD_TYPE',
          message: '未知账本类型 ' + JSON.stringify(type) + '，允许：' + TYPES.join(' / '),
        };
      }
      const rawBody = String(text == null ? '' : text).trim();
      if (!rawBody) {
        return { ok: false, code: 'EMPTY', message: '账本正文 text 不能为空' };
      }
      // 写前脱敏：持久化前强制屏蔽凭据密钥（sk-... / Bearer / token= / 私钥块）
      const body = redactBeforePersist(rawBody);

      // ③ ref 门牌强校验（传入即严审；lead 必填）
      let normalizedRef = null;
      if (ref !== undefined && ref !== null) {
        const refCheck = validateLedgerRef(ref);
        if (!refCheck.ok) {
          return {
            ok: false,
            code: 'INVALID_REF',
            message: refCheck.reason,
            ref,
          };
        }
        normalizedRef = refCheck.parsed.ptr;
      } else if (type === 'lead') {
        return {
          ok: false,
          code: 'MO_LEAD_REF_REQUIRED',
          message: 'lead 记录必须提供合法的 ref 门牌',
        };
      }

      // ④ 会话身份校验（canonical UUID）
      const sid = String((sessionId != null ? sessionId : defaultSessionId) || '').trim();
      if (!sid) {
        return {
          ok: false,
          code: 'LEDGER_IDENTITY_REQUIRED',
          message: '写入 SQLite mo_ledger 必须提供完整 canonical UUID sessionId',
        };
      }
      if (!CANONICAL_UUID_RE.test(sid)) {
        return {
          ok: false,
          code: 'INVALID_SESSION_ID',
          message: 'sessionId 必须是规范 UUID（如 session-xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx）',
          sessionId: sid,
        };
      }

      // ⑤ promise 双闸门：第一道在应用层强制要求人工签批（byUser===true && allowPromise===true）
      if (type === 'promise') {
        if (byUser !== true || allowPromise !== true) {
          return {
            ok: false,
            code: 'PROMISE_HUMAN_REQUIRED',
            message: '写入 promise 必须同时具备人工确认（byUser: true）与显式许可（allowPromise: true），未授权承诺已拦截',
          };
        }
      }

      const normalizedFeel = feel === undefined || feel === null ? null : redactBeforePersist(String(feel));
      const timestamp = typeof t === 'string' && t.trim() ? t.trim() : localIso(new Date());

      // ⑥ 受跨进程写锁保护的 SQLite 写入（第二道闸门由 SQLite 触发器执行）
      // ★ 注意 SQLite mo_ledger_promise_gate 的列语义：
      //   库列 by_user=1 表示“外部委托代写”，会被触发器报 MO_PROMISE_DELEGATED 拒绝；
      //   通过人工双闸门且非委托代写（!delegated）的 promise 写入时，以 byUser:false 落库，
      //   从而由 mo_ledger_promise_gate 完整核验 live lead UUID（MO_NO_LEAD / MO_NOT_CURRENT_LEAD）。
      const storeByUser = type === 'promise' ? Boolean(delegated) : Boolean(byUser);

      try {
        const written = await runLockedWrite('ledger-service', () => {
          const s = ensureStore();
          const res = s.appendLedger(
            {
              type,
              text: body,
              t: timestamp,
              ref: normalizedRef,
              feel: normalizedFeel,
              byUser: storeByUser,
            },
            { sessionId: sid },
          );
          ensureVisibilityTable(s.db);
          s.db.prepare(
            'INSERT OR REPLACE INTO mo_ledger_visibility (row_id, audience, scene) VALUES (?, ?, ?)',
          ).run(res.rowId, vis.audience, vis.scene);
          return s.db.prepare(selectFromWithVisibility(s.db) + ' WHERE m.row_id = ?').get(res.rowId);
        });
        const row = mapRow(written);
        if (type === 'promise') row.humanApproved = true;
        return {
          ok: true,
          backend: 'sqlite',
          dbPath: resolvedDbPath,
          row,
        };
      } catch (err) {
        const gateCode = extractSqliteGateCode(err);
        return {
          ok: false,
          code: gateCode,
          sqliteCode: gateCode,
          message: String((err && err.message) || err),
        };
      }
    },

    /**
     * 墨 ⇄ ECHO 双向追溯：按 mo_ledger.row_id 解析 ref 门牌并回取一手原文与上下句上下文。
     * 未命中或无门牌时诚实返回 traced: false + reason，绝不编造；传入 viewer 时强制双向隔离与脱敏。
     */
    async traceRef(rowId, { echoStore = null, contextRadius = 2, viewer = undefined } = {}) {
      const hasViewer = viewer !== undefined;
      const nonOwner = hasViewer && !isPrivilegedViewer(viewer);
      const rawRow = service.getByRowId(rowId);
      if (!rawRow) {
        return {
          ok: false,
          code: 'ROW_NOT_FOUND',
          rowId: Number(rowId),
          traced: false,
          reason: 'mo_ledger 中不存在 row_id=' + String(rowId),
        };
      }
      if (hasViewer && !allowed(rawRow, viewer)) {
        return {
          ok: false,
          code: 'ACCESS_DENIED',
          rowId: Number(rowId),
          traced: false,
          reason: '当前视角无权访问该账本条目',
        };
      }
      const row = hasViewer ? redactRowForNonOwner(rawRow, viewer) : rawRow;
      if (!rawRow.ref || !rawRow.ref.trim()) {
        return {
          ok: true,
          row,
          ref: null,
          parsedRef: null,
          traced: false,
          reason: '该账本条目未记录 ref 门牌',
        };
      }

      const parsed = parseLedgerRef(rawRow.ref);
      if (!parsed) {
        return {
          ok: true,
          row,
          ref: row.ref,
          parsedRef: null,
          traced: false,
          reason: '该条目的 ref 不是可自动回溯的标准门牌格式',
        };
      }

      // 分支 A：log: / v4log: → 通过 echoStore.echoOpen(ptr) 回取一手原文与上下句上下文
      if (parsed.kind === 'log' || parsed.kind === 'v4log') {
        const targetStore = echoStore || ensureStore();
        if (!targetStore || typeof targetStore.echoOpen !== 'function') {
          return {
            ok: true,
            row,
            ref: row.ref,
            parsedRef: parsed,
            traced: false,
            reason: '未提供可用的 echoStore（缺少 echoOpen 方法）',
          };
        }
        try {
          const opened = hasViewer ? targetStore.echoOpen(parsed.ptr, { viewer }) : targetStore.echoOpen(parsed.ptr);
          let echoWordsVisCols = '';
          if (targetStore.db) {
            try {
              const cols = targetStore.db.prepare('PRAGMA table_info(echo_words)').all();
              const names = new Set(cols.map((c) => String(c.name || '').toLowerCase()));
              if (names.has('audience')) echoWordsVisCols += ', audience';
              if (names.has('scene')) echoWordsVisCols += ', scene';
            } catch {}
          }
          if (hasViewer && opened && opened.word) {
            let targetRowForPolicy = opened.word;
            if (echoWordsVisCols && targetRowForPolicy.audience === undefined && targetStore.db && opened.source && opened.source.echoSourceId && opened.word.wordOrd !== undefined) {
              try {
                const visRow = targetStore.db.prepare('SELECT ws, session' + echoWordsVisCols + ' FROM echo_words WHERE echo_source_id = ? AND word_ord = ?')
                  .get(opened.source.echoSourceId, Number(opened.word.wordOrd));
                if (visRow) targetRowForPolicy = { ...targetRowForPolicy, ...visRow };
              } catch {}
            }
            const targetPolicy = inferAudienceFromStorageRow(targetRowForPolicy);
            if (!allowed(targetPolicy, viewer)) {
              return {
                ok: true,
                row,
                ref: row.ref,
                parsedRef: parsed,
                traced: false,
                errorCode: 'ACCESS_DENIED',
                reason: '当前视角无权追溯该 ECHO 目标记录',
              };
            }
          }
          const radius = Math.max(0, Math.min(10, Number.isFinite(Number(contextRadius)) ? Math.trunc(Number(contextRadius)) : 2));
          let contextBefore = [];
          let contextAfter = [];

          if (radius > 0 && opened && opened.kind === 'word' && opened.source && opened.word && targetStore.db) {
            try {
              const sid = opened.source.echoSourceId;
              const sess = opened.word.session;
              const seq = Number(opened.word.seq);
              const beforeRows = targetStore.db.prepare([
                'SELECT seq, word_ord, t, role, kind, text, ws, session' + echoWordsVisCols,
                'FROM echo_words',
                'WHERE echo_source_id = ? AND session = ? AND seq < ?',
                'ORDER BY seq DESC LIMIT ?',
              ].join(' ')).all(sid, sess, seq, radius);
              const afterRows = targetStore.db.prepare([
                'SELECT seq, word_ord, t, role, kind, text, ws, session' + echoWordsVisCols,
                'FROM echo_words',
                'WHERE echo_source_id = ? AND session = ? AND seq > ?',
                'ORDER BY seq ASC LIMIT ?',
              ].join(' ')).all(sid, sess, seq, radius);
              const mapCtx = (w) => ({
                ptr: parsed.namespace + ':' + sess + '#seq=' + Number(w.seq),
                seq: Number(w.seq),
                wordOrd: Number(w.word_ord),
                t: w.t,
                role: w.role,
                kind: w.kind,
                text: nonOwner ? redactForViewer(w.text, viewer) : w.text,
              });
              const filterAllowed = (arr) => (hasViewer ? arr.filter((w) => allowed(inferAudienceFromStorageRow(w), viewer)) : arr);
              contextBefore = filterAllowed(beforeRows.reverse()).map(mapCtx);
              contextAfter = filterAllowed(afterRows).map(mapCtx);
            } catch {
              contextBefore = [];
              contextAfter = [];
            }
          }

          const safeWord = opened.word
            ? (nonOwner ? { ...opened.word, text: redactForViewer(opened.word.text, viewer) } : opened.word)
            : null;
          const safeSource = opened.source
            ? (nonOwner && opened.source.sourcePath
              ? { ...opened.source, sourcePath: redactForViewer(opened.source.sourcePath, viewer) }
              : opened.source)
            : null;

          return {
            ok: true,
            row,
            ref: row.ref,
            parsedRef: parsed,
            traced: true,
            targetKind: 'echo-word',
            ptr: parsed.ptr,
            source: safeSource,
            word: safeWord,
            text: safeWord ? safeWord.text : null,
            contextBefore,
            contextAfter,
          };
        } catch (err) {
          return {
            ok: true,
            row,
            ref: row.ref,
            parsedRef: parsed,
            traced: false,
            errorCode: (err && err.code) || 'ECHO_TRACE_FAILED',
            reason: String((err && err.message) || err),
            candidates: err && err.details && err.details.candidates ? err.details.candidates : null,
          };
        }
      }

      // 分支 B：墨:<n> → 回查 mo_ledger（优先按 row_id，未命中再按 legacy_line）
      if (parsed.kind === 'mo') {
        const s = ensureStore();
        const db = s.db;
        const byRowId = db.prepare(selectFromWithVisibility(db) + ' WHERE m.row_id = ?').get(parsed.rowId);
        if (byRowId) {
          const targetRow = decorateOrigins(db, mapRow(byRowId));
          if (hasViewer && !allowed(targetRow, viewer)) {
            return {
              ok: true,
              row,
              ref: row.ref,
              parsedRef: parsed,
              traced: false,
              errorCode: 'ACCESS_DENIED',
              reason: '当前视角无权追溯目标账本条目',
            };
          }
          const safeTarget = hasViewer ? redactRowForNonOwner(targetRow, viewer) : targetRow;
          return {
            ok: true,
            row,
            ref: row.ref,
            parsedRef: parsed,
            traced: true,
            targetKind: 'mo-ledger',
            matchBy: 'row_id',
            targetRow: safeTarget,
            text: safeTarget.text,
          };
        }
        const byLegacyLine = db.prepare(selectFromWithVisibility(db) + ' WHERE m.legacy_line = ? ORDER BY m.row_id ASC LIMIT 1').get(parsed.rowId);
        if (byLegacyLine) {
          const targetRow = decorateOrigins(db, mapRow(byLegacyLine));
          if (hasViewer && !allowed(targetRow, viewer)) {
            return {
              ok: true,
              row,
              ref: row.ref,
              parsedRef: parsed,
              traced: false,
              errorCode: 'ACCESS_DENIED',
              reason: '当前视角无权追溯目标历史账本条目',
            };
          }
          const safeTarget = hasViewer ? redactRowForNonOwner(targetRow, viewer) : targetRow;
          return {
            ok: true,
            row,
            ref: row.ref,
            parsedRef: parsed,
            traced: true,
            targetKind: 'mo-ledger',
            matchBy: 'legacy_line',
            targetRow: safeTarget,
            text: safeTarget.text,
          };
        }
        return {
          ok: true,
          row,
          ref: row.ref,
          parsedRef: parsed,
          traced: false,
          reason: '未在 mo_ledger 中找到 row_id 或 legacy_line 等于 ' + parsed.rowId + ' 的历史条目',
        };
      }

      // 分支 C：echo:<id> → 尝试通过 idx:<id> 回取 ECHO 压缩摘要
      if (parsed.kind === 'echo') {
        const targetStore = echoStore || ensureStore();
        if (targetStore && typeof targetStore.echoOpen === 'function') {
          try {
            const opened = hasViewer
              ? targetStore.echoOpen('idx:' + parsed.id, { viewer })
              : targetStore.echoOpen('idx:' + parsed.id);
            if (hasViewer && opened && opened.summary) {
              let targetSummaryForPolicy = opened.summary;
              if (targetSummaryForPolicy.audience === undefined && targetStore.db && opened.source && opened.source.echoSourceId && opened.summary.cmpId) {
                try {
                  const cols = targetStore.db.prepare('PRAGMA table_info(echo_summaries)').all();
                  const names = new Set(cols.map((c) => String(c.name || '').toLowerCase()));
                  let extraVis = '';
                  if (names.has('audience')) extraVis += ', audience';
                  if (names.has('scene')) extraVis += ', scene';
                  if (extraVis) {
                    const visRow = targetStore.db.prepare('SELECT ws, session' + extraVis + ' FROM echo_summaries WHERE echo_source_id = ? AND cmp_id = ?')
                      .get(opened.source.echoSourceId, String(opened.summary.cmpId));
                    if (visRow) targetSummaryForPolicy = { ...targetSummaryForPolicy, ...visRow };
                  }
                } catch {}
              }
              const targetPolicy = inferAudienceFromStorageRow(targetSummaryForPolicy);
              if (!allowed(targetPolicy, viewer)) {
                return {
                  ok: true,
                  row,
                  ref: row.ref,
                  parsedRef: parsed,
                  traced: false,
                  errorCode: 'ACCESS_DENIED',
                  reason: '当前视角无权追溯该 ECHO 摘要',
                };
              }
            }
            const redactJsonBlob = (raw) => {
              if (raw == null) return raw;
              const str = String(raw);
              try {
                const parsedObj = JSON.parse(str);
                const walk = (v, depth) => {
                  if (depth > 20 || v == null) return v;
                  if (typeof v === 'string') return redactForViewer(v, viewer);
                  if (Array.isArray(v)) return v.map((x) => walk(x, depth + 1));
                  if (typeof v === 'object') {
                    const out = {};
                    for (const [k, val] of Object.entries(v)) out[k] = walk(val, depth + 1);
                    return out;
                  }
                  return v;
                };
                return JSON.stringify(walk(parsedObj, 0));
              } catch {
                return redactForViewer(str, viewer);
              }
            };
            const safeSummary = opened.summary
              ? (nonOwner
                ? {
                    ...opened.summary,
                    ...(opened.summary.summary != null ? { summary: redactForViewer(opened.summary.summary, viewer) } : {}),
                    ...(opened.summary.fullJson != null ? { fullJson: redactJsonBlob(opened.summary.fullJson) } : {}),
                    ...(opened.summary.full_json != null ? { full_json: redactJsonBlob(opened.summary.full_json) } : {}),
                  }
                : opened.summary)
              : null;
            const safeSource = opened.source
              ? (nonOwner && opened.source.sourcePath
                ? { ...opened.source, sourcePath: redactForViewer(opened.source.sourcePath, viewer) }
                : opened.source)
              : null;
            return {
              ok: true,
              row,
              ref: row.ref,
              parsedRef: parsed,
              traced: true,
              targetKind: 'echo-summary',
              ptr: opened.ptr,
              source: safeSource,
              summary: safeSummary,
              srcSeqs: opened.srcSeqs || [],
              text: safeSummary ? safeSummary.summary : null,
            };
          } catch (err) {
            return {
              ok: true,
              row,
              ref: row.ref,
              parsedRef: parsed,
              traced: false,
              errorCode: (err && err.code) || 'ECHO_TRACE_FAILED',
              reason: String((err && err.message) || err),
            };
          }
        }
      }

      // 分支 D：file: / session: —— 只返回解析结果，不越权读任意文件、不编造内容
      return {
        ok: true,
        row,
        ref: row.ref,
        parsedRef: parsed,
        traced: false,
        reason: '门牌类型 ' + parsed.kind + ' 不在 SQLite/ECHO 直接回取范围内，已返回解析结果供对应读取器打开',
      };
    },

    /**
     * 首装防空种子：当 !readonly 且 mo_ledger 总数为 0 时，幂等写入 1 条 container + 1 条 fact。
     */
    async ensureFirstInstallSeed({
      version = 'unknown',
      hostName = os.hostname(),
      sessionId = SYSTEM_SEED_SESSION_ID,
    } = {}) {
      if (effectiveReadonly) {
        let totalRows = 0;
        try { totalRows = service.stats().total; } catch { totalRows = 0; }
        return {
          ok: false,
          code: 'READONLY',
          seeded: false,
          totalRows,
          rows: [],
          message: 'LedgerService 处于只读模式，不写入首装种子',
        };
      }

      const sid = String(sessionId || SYSTEM_SEED_SESSION_ID).trim();
      if (!CANONICAL_UUID_RE.test(sid)) {
        return {
          ok: false,
          code: 'INVALID_SESSION_ID',
          seeded: false,
          totalRows: 0,
          rows: [],
          message: '首装种子 sessionId 必须是规范 UUID',
        };
      }

      return await runLockedWrite('ledger-seed', () => {
        const s = ensureStore();
        const db = s.db;
        const countNow = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
        if (countNow > 0) {
          return {
            ok: true,
            seeded: false,
            reason: 'LEDGER_NOT_EMPTY',
            totalRows: countNow,
            rows: [],
          };
        }

        const safeHost = String(hostName || 'local-host').trim() || 'local-host';
        const safeVer = String(version || 'unknown').trim() || 'unknown';
        const nowIso = localIso(new Date());

        db.exec('BEGIN IMMEDIATE');
        let containerRow;
        let factRow;
        try {
          const cRes = s.appendLedger(
            {
              type: 'container',
              text: '首装容器登记：host=' + safeHost + ' · platform=' + process.platform + '/' + process.arch
                + ' · node=' + process.version + ' · AgentSoul=' + safeVer,
              t: nowIso,
              byUser: false,
            },
            { sessionId: sid },
          );
          const fRes = s.appendLedger(
            {
              type: 'fact',
              text: FIRST_INSTALL_SEED_FACT_PREFIX + '，ECHO 与《墨》双轨记忆体系已就绪（AgentSoul ' + safeVer + '）',
              t: nowIso,
              ref: '墨:' + cRes.rowId,
              byUser: false,
            },
            { sessionId: sid },
          );
          containerRow = mapRow(db.prepare('SELECT ' + selectColumns(db) + ' FROM mo_ledger WHERE row_id = ?').get(cRes.rowId));
          factRow = mapRow(db.prepare('SELECT ' + selectColumns(db) + ' FROM mo_ledger WHERE row_id = ?').get(fRes.rowId));
          db.exec('COMMIT');
        } catch (err) {
          try { db.exec('ROLLBACK'); } catch { /* ignore */ }
          return {
            ok: false,
            code: extractSqliteGateCode(err),
            seeded: false,
            totalRows: 0,
            rows: [],
            message: String((err && err.message) || err),
          };
        }

        const totalAfter = Number(db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n);
        return {
          ok: true,
          seeded: true,
          totalRows: totalAfter,
          rows: [containerRow, factRow],
        };
      });
    },

    /**
     * 记忆同步（src/chat/memsync.mjs）的只读入口：拿当前库句柄跑 fn(db)。
     * 只读部署照常可用（导出 / 同步状态）。
     */
    syncRead(fn) {
      const s = ensureStore();
      return fn(s.db);
    },

    /**
     * 记忆同步的写入口：只读服务直接拒；否则在跨进程写锁内跑 fn(db)（导入批次 + 行 + visibility 一个事务由 fn 自己开）。
     * ★ 写的是导入行（import_batch_id 非空、actor_session 为空），不走 append() 的本机写闸门 ——
     *   导入行的约束由 v8 触发器在库层强制（mo_ledger_import_no_actor / _rows_complete / _batch_required）。
     */
    async syncWrite(owner, fn) {
      if (effectiveReadonly) {
        return { ok: false, code: 'READONLY', message: 'LedgerService 处于只读模式（readonly: true），拒绝写入' };
      }
      return await runLockedWrite(owner || 'memsync', () => {
        const s = ensureStore();
        ensureVisibilityTable(s.db);
        return fn(s.db);
      });
    },

    /** 释放由本服务内部打开的 SQLite 连接（外部传入的 store 不由此方法强行关闭）。 */
    close() {
      if (ownedStore && !ownedStore.closed) {
        ownedStore.close();
        ownedStore = null;
        return true;
      }
      return false;
    },
  };

  return service;
}
