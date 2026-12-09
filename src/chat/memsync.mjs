// src/chat/memsync.mjs —— 记忆同步 agent-soul-memsync/v1 的电脑端实现（导出一页 / 导入一页 / 同步状态）
// ============================================================================
// 协议定稿：mobile/MEMSYNC-PROTOCOL.md（手机端仓库）。这里逐条照做，偏离处都在注释里写明。
//
// ★ 两边各是一个灵魂：只交换账本《墨》里**本机写的** fact / gain / loss / shelved 四类条目，
//   且受众 ∈ {self, owner, public}、场景 ∈ {direct, system}。导入行一律不出站（防回声）。
// ★ 收到的行一律作为**导入行**落库（一页 = 一个 mo_import_batches 批次，actor_session 为空）：
//   触发器 mo_ledger_import_no_actor / mo_ledger_import_rows_complete 在库层兜底，
//   导入行不参与 lead / promise 判定（mo_ledger_promise_gate 与 currentLead 只认 import_batch_id IS NULL）。
// ★ 本文件只放纯逻辑（拿一个 db 句柄干活）；锁、只读判定在 ledger-service 的 syncRead / syncWrite 里，
//   HTTP 在 mobile.mjs，状态文件 <dataDir>/memsync-state.json 也在这里读写。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { redactBeforePersist, isValidAudience, isValidScene } from '../security/audience-policy.mjs';
import { scanArkContentForCredentials } from '../organs/soul-ark.mjs';
import { INSTANCE_ID_RE } from '../util/instance-id.mjs';
import { SYSTEM_SEED_SESSION_ID, FIRST_INSTALL_SEED_FACT_PREFIX } from '../organs/ledger-service.mjs';

export const MEMSYNC_FORMAT = 'agent-soul-memsync/v1';
export const MEMSYNC_IMPORTER = 'memsync/1';
export const SYNC_SOURCE_PREFIX = 'sync:';
export const SYNC_TYPES = Object.freeze(['fact', 'gain', 'loss', 'shelved']);
export const SYNC_AUDIENCES = Object.freeze(['self', 'owner', 'public']);
export const SYNC_SCENES = Object.freeze(['direct', 'system']);
export const ACCEPT_MODES = Object.freeze(['off', 'pull', 'push', 'both']);
export const PAGE_MAX_BYTES = 48 * 1024;
export const IMPORT_MAX_BODY_BYTES = 64 * 1024;
export const LIMIT_DEFAULT = 200;
export const LIMIT_MAX = 500;
export const STATE_FILE = 'memsync-state.json';

const MO_REF_RE = /^墨:([1-9]\d{0,11})$/;
const ROW_HASH_RE = /^[0-9a-f]{64}$/;
export const EPOCH_HEX_LEN = 12;

/**
 * 导入批次的 source_path：sync:<对端 instanceId>#<对端 firstRowHash 前 12 位>（12-10 协议修订）。
 * ★ 带纪元：对端从备份还原账本时实例 ID 不变（不进方舟）但首行指纹会变，
 *   去重键 (source_path, 行号) 和 墨:<k> 改写都只在同一纪元内生效；跨纪元的真重复交给 DUP_CONTENT。
 */
export function syncSourcePath(instanceId, firstRowHash) {
  return SYNC_SOURCE_PREFIX + String(instanceId) + '#' + String(firstRowHash || '').slice(0, EPOCH_HEX_LEN);
}

// ═══════════════════════════════════════════════════════════════════════════
// 指纹
// ═══════════════════════════════════════════════════════════════════════════

export function sha256Hex(bufOrStr) {
  const buf = Buffer.isBuffer(bufOrStr) ? bufOrStr : Buffer.from(String(bufOrStr == null ? '' : bufOrStr), 'utf8');
  return crypto.createHash('sha256').update(buf).digest('hex');
}

/** 键按字母序、不带空格的 JSON（与手机端 serde 的输出逐字节一致：只含字符串 / null / 整数）。 */
export function canonicalJson(val) {
  if (val === null || val === undefined || typeof val !== 'object') return JSON.stringify(val === undefined ? null : val);
  if (Array.isArray(val)) return '[' + val.map((v) => canonicalJson(v)).join(',') + ']';
  const keys = Object.keys(val).sort();
  return '{' + keys.map((k) => JSON.stringify(k) + ':' + canonicalJson(val[k])).join(',') + '}';
}

const nullIfEmpty = (v) => (v === undefined || v === null || v === '' ? null : String(v));

/** 协议第 2 节：canonical 只含 {audience, feel, ref, scene, t, text, type}，feel / ref 为空写 null。 */
export function canonicalRow(r) {
  return canonicalJson({
    audience: String(r.audience),
    feel: nullIfEmpty(r.feel),
    ref: nullIfEmpty(r.ref),
    scene: String(r.scene),
    t: String(r.t),
    text: String(r.text),
    type: String(r.type),
  });
}

export function rowHash(r) { return sha256Hex(canonicalRow(r)); }

/** 协议第 1 节：row 最小的那一行（不管是不是本机写的）；空账本是空串。 */
export function firstRowHashOf(db) {
  const r = db.prepare('SELECT t, type, text FROM mo_ledger ORDER BY row_id ASC LIMIT 1').get();
  if (!r) return '';
  return sha256Hex(String(r.t) + '\n' + String(r.type) + '\n' + String(r.text));
}

// ═══════════════════════════════════════════════════════════════════════════
// 开关：memorySync.accept
// ═══════════════════════════════════════════════════════════════════════════

export function normalizeAccept(v) {
  const s = String(v == null ? '' : v).trim().toLowerCase();
  return ACCEPT_MODES.includes(s) ? s : null;
}

/** pull = 手机从电脑拉（电脑导出）；push = 手机推给电脑（电脑导入）。 */
export function acceptAllows(mode, dir) {
  return mode === 'both' || mode === dir;
}

/**
 * 有效的 accept。优先级：memsync-state.json 的 accept（配对页写的）→ config.json 的 chat.memorySync.accept → 'off'。
 * ★ 为什么页面写进 state 而不是写回 config.json：写回 config.json 的唯一入口在 server.mjs（POST /api/config），
 *   这一版不改它；config.json 里的值只当初始默认。写错的值一律按 off（宁可多关一道门）。
 */
export function effectiveAccept(config, state) {
  const c = config && config.chat && config.chat.memorySync;
  const fromConfig = normalizeAccept(c && c.accept);
  const fromState = normalizeAccept(state && state.accept);
  if (fromState) return { accept: fromState, source: 'pairing-page', configDefault: fromConfig || 'off' };
  if (fromConfig) return { accept: fromConfig, source: 'config', configDefault: fromConfig };
  return { accept: 'off', source: 'default', configDefault: 'off' };
}

/** 电脑在页里的显示名：config.chat.memorySync.label，没有就用「电脑 <主机名>」。 */
export function desktopLabel(config, hostname) {
  const c = config && config.chat && config.chat.memorySync;
  return cleanLabel((c && c.label) || ('电脑 ' + String(hostname || '').trim())) || '电脑';
}

export function cleanLabel(v) {
  return Array.from(String(v == null ? '' : v).replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u2028-\u202e\u2060-\u206f\ufeff]/g, ' ').replace(/\s+/g, ' ').trim()).slice(0, 60).join('');
}

// ═══════════════════════════════════════════════════════════════════════════
// 状态文件 <dataDir>/memsync-state.json（与 chat-devices.json 同目录）
//   { version:1, accept?, acceptSetAt?,
//     bindings: { <配对设备 id>: <手机 instanceId> },
//     origins:  { <instanceId>: { label, kind, deviceId, firstRowHash?, epochSetAt?, lastRow, firstSeenAt, lastSeenAt } } }
// ═══════════════════════════════════════════════════════════════════════════

export function statePath(dataDir) { return path.join(String(dataDir || ''), STATE_FILE); }

function emptyState() { return { version: 1, bindings: {}, origins: {} }; }

/** 读状态；文件不存在返回空状态。解析失败抛错（不能把坏文件当空的覆盖掉——绑定会丢）。 */
export function readMemsyncState(dataDir) {
  if (!dataDir) return emptyState();
  let text;
  try { text = fs.readFileSync(statePath(dataDir), 'utf8'); }
  catch (e) {
    if (e && e.code === 'ENOENT') return emptyState();
    throw Object.assign(new Error('memsync-state.json 读不出：' + String((e && e.code) || e)), { code: 'MEMSYNC_STATE_UNREADABLE' });
  }
  try {
    const j = JSON.parse(text.replace(/^\ufeff/, ''));
    return {
      ...j,
      version: 1,
      bindings: j && typeof j.bindings === 'object' && j.bindings ? j.bindings : {},
      origins: j && typeof j.origins === 'object' && j.origins ? j.origins : {},
    };
  } catch (e) {
    throw Object.assign(new Error('memsync-state.json 解析失败：' + String((e && e.message) || e).slice(0, 120)), { code: 'MEMSYNC_STATE_UNREADABLE' });
  }
}

/** 读-改-写（同步、原子 rename）。mutate 返回 false 表示不写。 */
export function updateMemsyncState(dataDir, mutate) {
  if (!dataDir) throw Object.assign(new Error('没有 dataDir，记忆同步状态无处可存'), { code: 'NO_DATADIR' });
  const st = readMemsyncState(dataDir);
  const keep = mutate(st);
  if (keep === false) return st;
  const file = statePath(dataDir);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = file + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  try {
    fs.writeFileSync(tmp, JSON.stringify(st, null, 2) + '\n', { mode: 0o600 });
    let lastErr = null;
    for (let i = 0; i < 3; i++) {
      try { fs.renameSync(tmp, file); lastErr = null; break; } catch (e) {
        lastErr = e;
        if (!e || (e.code !== 'EPERM' && e.code !== 'EBUSY' && e.code !== 'EACCES')) break;
        const until = Date.now() + 50; while (Date.now() < until) { /* 短等 */ }
      }
    }
    if (lastErr) throw lastErr;
  } catch (e) {
    try { fs.unlinkSync(tmp); } catch {}
    throw Object.assign(new Error('memsync-state.json 写不进去：' + String((e && e.message) || e)), { code: 'MEMSYNC_STATE_WRITE_FAILED' });
  }
  labelCache.delete(path.resolve(file));
  return st;
}

// 召回时的来源标签：按文件 mtime 缓存，避免每次 list 都读盘
const labelCache = new Map();

/** 来源显示名：memsync-state.json 里记下的手机名；取不到用 sync:<前 8 位>。 */
export function syncOriginLabel(dataDir, instanceId) {
  const id = String(instanceId || '');
  const fallback = 'sync:' + id.slice(0, 8);
  if (!dataDir) return fallback;
  const file = path.resolve(statePath(dataDir));
  let mtime = -1;
  try { mtime = fs.statSync(file).mtimeMs; } catch { return fallback; }
  let hit = labelCache.get(file);
  if (!hit || hit.mtime !== mtime) {
    let origins = {};
    try { origins = readMemsyncState(dataDir).origins || {}; } catch { origins = {}; }
    hit = { mtime, origins };
    labelCache.set(file, hit);
  }
  const o = hit.origins[id];
  const label = o && typeof o.label === 'string' ? cleanLabel(o.label) : '';
  return label || fallback;
}

// ═══════════════════════════════════════════════════════════════════════════
// 导出一页（协议第 2、3 节）
// ═══════════════════════════════════════════════════════════════════════════

function hasTable(db, name) {
  try { return Boolean(db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name=?").get(name)); }
  catch { return false; }
}

function hasColumn(db, table, col) {
  try { return db.prepare('PRAGMA table_info(' + table + ')').all().some((c) => c.name === col); }
  catch { return false; }
}

/**
 * 首装种子 fact：写入者是 SYSTEM_SEED_SESSION_ID、正文以种子开头。
 * ★ 两个条件都要：SYSTEM_SEED_SESSION_ID 也是 defaultSessionId，没有会话时写的正常记忆同样带着它。
 */
export function isFirstInstallSeedFact(r) {
  return r && r.type === 'fact'
    && String(r.actor_session == null ? '' : r.actor_session) === SYSTEM_SEED_SESSION_ID
    && String(r.text || '').startsWith(FIRST_INSTALL_SEED_FACT_PREFIX);
}

export function clampLimit(v) {
  const n = v === undefined || v === null || String(v).trim() === '' ? NaN : Number(v);
  if (!Number.isFinite(n)) return LIMIT_DEFAULT;
  return Math.max(1, Math.min(LIMIT_MAX, Math.trunc(n)));
}

/**
 * 从账本生成一页。
 * @param db  SQLite 句柄（只读即可）
 * @param {{ after:number, limit?:number, origin:{instanceId,kind,label,firstRowHash} }} opts
 */
export function buildExportPage(db, { after = 0, limit = LIMIT_DEFAULT, origin, maxBytes = PAGE_MAX_BYTES } = {}) {
  const from = Number.isSafeInteger(Number(after)) && Number(after) > 0 ? Number(after) : 0;
  const cap = clampLimit(limit);
  const vis = hasTable(db, 'mo_ledger_visibility');
  const batchCol = hasColumn(db, 'mo_ledger', 'import_batch_id');
  const sql = 'SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, m.legacy_line, m.actor_session'
    + (batchCol ? ', m.import_batch_id' : ', NULL AS import_batch_id')
    + (vis ? ', v.audience AS audience, v.scene AS scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id'
      : ', NULL AS audience, NULL AS scene FROM mo_ledger m')
    + ' WHERE m.row_id > ? ORDER BY m.row_id ASC LIMIT ?';
  const scanned = db.prepare(sql).all(from, cap);

  const rows = [];
  const skipped = [];
  let filtered = 0;
  let next = from;
  let rowsBytes = 0;

  // 整页字节估算：骨架（含 skipped，next / filtered 按最大位数占位）+ 已放进去的每一行
  const skeletonBytes = (sk) => Buffer.byteLength(JSON.stringify({
    format: MEMSYNC_FORMAT, origin, after: from, next: Number.MAX_SAFE_INTEGER, hasMore: false,
    rows: [], skipped: sk, filtered: Number.MAX_SAFE_INTEGER,
  }));
  const fits = (extraRowBytes, sk) => skeletonBytes(sk) + rowsBytes + extraRowBytes <= maxBytes;

  for (const r of scanned) {
    const rowId = Number(r.row_id);
    // ① 导入行不出站（import_batch_id 或 legacy_line 任一非空都算导入，与 ledger-service mapRow.imported 同口径）
    if (r.import_batch_id != null || r.legacy_line != null) { filtered++; next = rowId; continue; }
    // ② 四类 type
    if (!SYNC_TYPES.includes(r.type)) { filtered++; next = rowId; continue; }
    // ②' 首装种子那条 fact（「账本初始化完成…」）是本机的安装记录，推到对端只是噪音（12-10 协议补）
    if (isFirstInstallSeedFact(r)) { filtered++; next = rowId; continue; }
    // ③ 受众 / 场景白名单（没有 visibility 记录 = self / direct）
    const audience = r.audience != null && String(r.audience).trim() !== '' ? String(r.audience) : 'self';
    const scene = r.scene != null && String(r.scene).trim() !== '' ? String(r.scene) : 'direct';
    if (!SYNC_AUDIENCES.includes(audience) || !SYNC_SCENES.includes(scene)) { filtered++; next = rowId; continue; }
    // ④ 写前脱敏（历史导入器没脱敏过；本机行这里再过一遍不改语义）
    const text = redactBeforePersist(r.text);
    const feel = r.feel == null || r.feel === '' ? null : redactBeforePersist(r.feel);
    // ⑤ 密钥扫描：命中进 skipped，不发
    const scan = scanArkContentForCredentials(text + '\n' + (feel || ''), '墨:' + rowId);
    if (!scan.ok) {
      const sk = [...skipped, { row: rowId, reason: 'SECRET' }];
      if (!fits(0, sk)) break;
      skipped.push({ row: rowId, reason: 'SECRET' });
      next = rowId;
      continue;
    }
    // ⑥ ref：墨:<k> 原样，其他前缀一律 null
    const ref = typeof r.ref === 'string' && MO_REF_RE.test(r.ref) ? r.ref : null;
    const out = { row: rowId, t: String(r.t), type: r.type, text, ref, feel, by: r.by ? String(r.by) : null, audience, scene };
    out.hash = rowHash(out);
    const bytes = Buffer.byteLength(JSON.stringify(out)) + 1;
    if (!fits(bytes, skipped)) {
      // ★ 一页一行都还没放、这一行自己就超了 48KB：不跳过它整页就永远卡在这里。
      //   协议第 2 节只给 SECRET 一个原因；这里加一个 TOO_LARGE（偏离，见 README「记忆同步」）。
      if (rows.length === 0) {
        const sk = [...skipped, { row: rowId, reason: 'TOO_LARGE' }];
        if (fits(0, sk)) { skipped.push({ row: rowId, reason: 'TOO_LARGE' }); next = rowId; continue; }
      }
      break;
    }
    rows.push(out);
    rowsBytes += bytes;
    next = rowId;
  }

  const more = db.prepare('SELECT 1 AS x FROM mo_ledger WHERE row_id > ? LIMIT 1').get(next);
  return {
    format: MEMSYNC_FORMAT,
    origin,
    after: from,
    next,
    hasMore: Boolean(more),
    rows,
    skipped,
    filtered,
  };
}

// ═══════════════════════════════════════════════════════════════════════════
// 导入一页（协议第 4 节）
// ═══════════════════════════════════════════════════════════════════════════

export class MemsyncError extends Error {
  constructor(code, status, hint) {
    super(hint || code);
    this.code = code;
    this.status = status;
    this.hint = hint || '';
  }
}

const isStrOrNull = (v) => v === undefined || v === null || typeof v === 'string';

/**
 * 结构校验（不碰库）。坏了抛 MemsyncError(MEMSYNC_BAD_PAGE, 400)。
 * ★ 单行结构坏（row 不是正整数、t / text / type / hash 不是字符串）按整页 BAD_PAGE 处理，
 *   不逐行给原因 —— 那说明发送方实现有毛病，不是内容问题。
 */
export function validatePage(page) {
  const bad = (hint) => { throw new MemsyncError('MEMSYNC_BAD_PAGE', 400, hint); };
  if (!page || typeof page !== 'object' || Array.isArray(page)) bad('请求体不是一个对象');
  if (page.format !== MEMSYNC_FORMAT) bad('format 必须是 ' + MEMSYNC_FORMAT);
  const o = page.origin;
  if (!o || typeof o !== 'object') bad('缺 origin');
  if (typeof o.instanceId !== 'string' || !INSTANCE_ID_RE.test(o.instanceId)) bad('origin.instanceId 必须是 32 位小写十六进制');
  if (!isStrOrNull(o.firstRowHash) || !isStrOrNull(o.label) || !isStrOrNull(o.kind)) bad('origin 字段类型不对');
  const frh = typeof o.firstRowHash === 'string' ? o.firstRowHash : '';
  if (frh !== '' && !ROW_HASH_RE.test(frh)) bad('origin.firstRowHash 必须是空串或 64 位小写十六进制');
  if (!Array.isArray(page.rows)) bad('rows 必须是数组');
  // 有行就一定有首行：空指纹配非空 rows 说明发送方算错了，纪元也无从标起
  if (page.rows.length > 0 && frh === '') bad('rows 非空时 origin.firstRowHash 不能是空串');
  if (page.rows.length > LIMIT_MAX) bad('一页最多 ' + LIMIT_MAX + ' 行');
  for (const r of page.rows) {
    if (!r || typeof r !== 'object') bad('rows 里有非对象');
    if (!Number.isSafeInteger(r.row) || r.row < 1) bad('row 必须是正整数');
    for (const k of ['t', 'type', 'text', 'hash']) if (typeof r[k] !== 'string') bad('第 ' + r.row + ' 行的 ' + k + ' 必须是字符串');
    for (const k of ['ref', 'feel', 'by', 'audience', 'scene']) if (!isStrOrNull(r[k])) bad('第 ' + r.row + ' 行的 ' + k + ' 类型不对');
  }
  return {
    instanceId: o.instanceId,
    firstRowHash: frh,
    label: cleanLabel(o.label || ''),
    kind: cleanLabel(o.kind || 'mobile') || 'mobile',
  };
}

function lookupImported(db, sourcePath, legacyLine) {
  const r = db.prepare(
    'SELECT m.row_id FROM mo_ledger m JOIN mo_import_batches b ON m.import_batch_id = b.batch_id'
    + ' WHERE b.source_path = ? AND m.legacy_line = ? ORDER BY m.row_id ASC LIMIT 1',
  ).get(sourcePath, legacyLine);
  return r ? Number(r.row_id) : null;
}

/** DUP_CONTENT（12-10 协议修订）：跨来源 —— 任意一条 sync:* 导入行 type 与 text 完全相同就跳过。 */
function hasSyncedContent(db, type, text) {
  return Boolean(db.prepare(
    'SELECT 1 AS x FROM mo_ledger m JOIN mo_import_batches b ON m.import_batch_id = b.batch_id'
    + " WHERE substr(b.source_path, 1, 5) = 'sync:' AND m.type = ? AND m.text = ? LIMIT 1",
  ).get(type, text));
}

/**
 * 在**已持写锁**的 db 上导入一页（一页一个事务）。调用前 validatePage / SELF_LOOP / 纪元 / 绑定都已过。
 * @returns {{ ok:true, imported, skipped, lastRow, replayed, batchId? }}
 */
export function importPageRows(db, { page, origin, rawBytes }) {
  // 带纪元：DUP（来源, row）与 墨:<k> 改写都只在这一纪元内查
  const sourcePath = syncSourcePath(origin.instanceId, origin.firstRowHash);
  const sourceSha = sha256Hex(rawBytes);
  const maxRow = page.rows.reduce((m, r) => Math.max(m, r.row), 0);
  const lastRow = maxRow || (Number.isSafeInteger(page.next) ? page.next : null);

  // ③ 整页幂等
  const prior = db.prepare('SELECT batch_id FROM mo_import_batches WHERE source_sha256 = ?').get(sourceSha);
  if (prior) return { ok: true, imported: 0, skipped: [], lastRow, replayed: true, batchId: Number(prior.batch_id) };

  // ④ 逐行分类（先不写，批次要先知道 rows_imported）
  const skipped = [];
  const accepted = [];
  const seenRows = new Set();
  const seenContent = new Set();
  for (const r of [...page.rows].sort((a, b) => a.row - b.row)) {
    const skip = (reason) => skipped.push({ row: r.row, reason });
    if (!SYNC_TYPES.includes(r.type)) { skip('TYPE'); continue; }
    const audience = r.audience == null || r.audience === '' ? 'self' : r.audience;
    const scene = r.scene == null || r.scene === '' ? 'direct' : r.scene;
    if (!isValidAudience(audience) || !isValidScene(scene) || !SYNC_AUDIENCES.includes(audience) || !SYNC_SCENES.includes(scene)) { skip('AUDIENCE'); continue; }
    const feel = nullIfEmpty(r.feel);
    const ref = nullIfEmpty(r.ref);
    const canon = { audience, feel, ref, scene, t: r.t, text: r.text, type: r.type };
    if (rowHash(canon) !== String(r.hash).toLowerCase()) { skip('HASH_MISMATCH'); continue; }
    if (!String(r.text).trim()) { skip('EMPTY'); continue; }
    // 接收方再做一遍写前脱敏 + 扫描：脱敏会改动任何一个字，或扫描命中，都说明带着密钥 —— 整行不收
    if (redactBeforePersist(r.text) !== r.text
      || (feel !== null && redactBeforePersist(feel) !== feel)
      || !scanArkContentForCredentials(r.text + '\n' + (feel || ''), 'sync').ok) { skip('SECRET'); continue; }
    if (seenRows.has(r.row) || lookupImported(db, sourcePath, r.row) !== null) { skip('DUP'); continue; }
    const ck = r.type + '\0' + r.text;
    if (seenContent.has(ck) || hasSyncedContent(db, r.type, r.text)) { skip('DUP_CONTENT'); continue; }
    seenRows.add(r.row);
    seenContent.add(ck);
    accepted.push({ src: r, canon, audience, scene, feel, ref });
  }

  if (!accepted.length) return { ok: true, imported: 0, skipped, lastRow, replayed: false };

  // ⑥ 落库：一页一个事务
  const insertBatch = db.prepare(
    'INSERT INTO mo_import_batches (source_path, source_sha256, source_bytes, physical_lines, blank_lines, rows_imported, imported_at, importer)'
    + ' VALUES (?,?,?,?,?,?,?,?)',
  );
  const insertRow = db.prepare(
    'INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user, legacy_line, legacy_raw, import_batch_id)'
    + ' VALUES (?,?,?,?,NULL,?,?,0,?,?,?)',
  );
  const insertVis = db.prepare('INSERT OR REPLACE INTO mo_ledger_visibility (row_id, audience, scene) VALUES (?, ?, ?)');

  let batchId = null;
  db.exec('BEGIN IMMEDIATE');
  try {
    const b = insertBatch.run(sourcePath, sourceSha, Buffer.byteLength(rawBytes), page.rows.length, 0, accepted.length,
      new Date().toISOString(), MEMSYNC_IMPORTER);
    batchId = Number(b.lastInsertRowid);
    for (const a of accepted) {
      // ⑤ ref 改写：墨:<k> 对应 (来源, k) 已导入本机 → 本机 墨:<row>；否则 null。原值留在 legacy_raw。
      let localRef = null;
      const m = a.ref ? MO_REF_RE.exec(a.ref) : null;
      if (m) {
        const hit = lookupImported(db, sourcePath, Number(m[1]));
        if (hit !== null) localRef = '墨:' + hit;
      }
      const by = cleanLabel(a.src.by || '').slice(0, 32) || 'memsync';
      // legacy_raw = canonical + by + hash（协议第 4 节）；电脑端另加 originLabel：没注册状态文件解析器的进程
      // （MCP 子进程、Worker、另起进程读库）召回时也能标出「来自 <手机名>」，见 ledger-service syncOriginFor
      const legacyRaw = canonicalJson({
        ...a.canon,
        by: a.src.by == null ? null : String(a.src.by),
        hash: String(a.src.hash).toLowerCase(),
        originLabel: origin.label || null,
      });
      const ins = insertRow.run(a.src.t, a.src.type, a.src.text, by, localRef, a.feel, a.src.row, legacyRaw, batchId);
      insertVis.run(Number(ins.lastInsertRowid), a.audience, a.scene);
    }
    const verify = db.prepare(
      'SELECT COUNT(*) AS n, SUM(CASE WHEN actor_session IS NOT NULL THEN 1 ELSE 0 END) AS with_actor FROM mo_ledger WHERE import_batch_id = ?',
    ).get(batchId);
    if (Number(verify.n) !== accepted.length || Number(verify.with_actor || 0) !== 0) {
      throw new Error('事务内核验不一致：' + JSON.stringify(verify));
    }
    db.exec('COMMIT');
  } catch (err) {
    try { db.exec('ROLLBACK'); } catch { /* ignore */ }
    throw new MemsyncError('MEMSYNC_WRITE_FAILED', 500, '导入失败并已回滚：' + String((err && err.message) || err));
  }
  return { ok: true, imported: accepted.length, skipped, lastRow, replayed: false, batchId };
}

/**
 * 某来源已经收到的进度（status 用）：游标以电脑端为准。
 * ★ 游标按纪元：只算当前记下的纪元（origins.<id>.firstRowHash）那个 source_path 的行。
 *   没记下纪元（从没收到过有内容的页，或刚重置过纪元）→ lastRow = 0，手机从头推，重复的由 DUP / DUP_CONTENT 挡住。
 */
export function receivedFrom(db, state, instanceId) {
  if (!INSTANCE_ID_RE.test(String(instanceId || ''))) return null;
  const o = state && state.origins ? state.origins[instanceId] : null;
  if (!o) return null;
  const epoch = typeof o.firstRowHash === 'string' && o.firstRowHash !== '' ? o.firstRowHash : null;
  let rows = 0;
  let maxLine = 0;
  if (epoch && hasTable(db, 'mo_import_batches')) {
    const r = db.prepare(
      'SELECT COUNT(*) AS n, MAX(m.legacy_line) AS mx FROM mo_ledger m JOIN mo_import_batches b ON m.import_batch_id = b.batch_id WHERE b.source_path = ?',
    ).get(syncSourcePath(instanceId, epoch));
    rows = Number((r && r.n) || 0);
    maxLine = Number((r && r.mx) || 0);
  }
  const stateLast = Number.isSafeInteger(o.lastRow) ? o.lastRow : 0;
  return {
    lastRow: Math.max(stateLast, maxLine),
    rows,
    firstRowHash: epoch,
  };
}
