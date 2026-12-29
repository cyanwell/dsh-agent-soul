// src/memory/v4-self-echo-sync.mjs —— 原生 v4-self 会话回合自动增量同步至 ECHO 索引
// ============================================================================
// 设计原则：
//   1. 严格幂等：按 (echo_source_id, session) 取已入库最大 seq，仅增量写入 seq > maxSeq 的新帧；
//      叠加 INSERT OR IGNORE + changes > 0 门控，杜绝重复写入 echo_words / echo_words_fts。
//   2. 严格安全边界：readonly、缺失库、非标准 SQLite 头或缺少 echo_* 表时零副作用安全跳过，
//      绝不擅自建空库、绝不触碰 reasoning/thinking 帧、绝不抛出未捕获异常拖垮主循环。
//   3. 按 dbPath 串行单飞队列：防止高频并发回合撞 SQLite 写锁。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { openDatabase, configureConnection } from '../db/engine.mjs';
import { echoSourceIdFor } from '../db/schema.mjs';
import { auditNativeEchoSource } from '../db/echo-integrity.mjs';
import { buildSearchText } from '../db/search.mjs';
import { isMachineUser } from './huanqi/history-archive.mjs';
import { classifyEchoWordContent } from '../db/echo-injection-guard.mjs';

const SQLITE_HEADER_PREFIX = 'SQLite format 3\0';
export const V4_SELF_SOURCE_VERSION = 'v4-self-live';
export const V4_SELF_NAMESPACE = 'v4log';

const dbSerialQueues = new Map();

function isValidSqliteFile(filePath) {
  if (!filePath || typeof filePath !== 'string') return false;
  let fd = null;
  try {
    if (!fs.existsSync(filePath)) return false;
    const st = fs.statSync(filePath);
    if (!st.isFile() || st.size < 16) return false;
    fd = fs.openSync(filePath, 'r');
    const buf = Buffer.alloc(16);
    const n = fs.readSync(fd, buf, 0, 16, 0);
    return n === 16 && buf.toString('utf8') === SQLITE_HEADER_PREFIX;
  } catch {
    return false;
  } finally {
    if (fd !== null) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }
}

function tableExists(db, name) {
  try {
    const row = db.prepare("SELECT 1 FROM sqlite_master WHERE type IN ('table', 'view') AND name = ?").get(name);
    return Boolean(row);
  } catch {
    return false;
  }
}

function hasColumn(db, tableName, colName) {
  try {
    const cols = db.prepare(`PRAGMA table_info(${tableName})`).all();
    return Array.isArray(cols) && cols.some((c) => c && c.name === colName);
  } catch {
    return false;
  }
}

function normalizePosixPath(rawPath) {
  const abs = path.resolve(String(rawPath || '.')).replace(/\\/g, '/');
  if (abs.startsWith('/') || /^[A-Za-z]:\//.test(abs)) return abs;
  return '/' + abs.replace(/^\/+/, '');
}

function toIsoTimestamp(rawTime, fallbackIso) {
  if (typeof rawTime === 'string' && rawTime.trim().length > 0) {
    const ms = Date.parse(rawTime);
    if (Number.isFinite(ms)) return new Date(ms).toISOString();
    return rawTime.trim();
  }
  if (typeof rawTime === 'number' && Number.isFinite(rawTime) && rawTime > 0) {
    return new Date(rawTime).toISOString();
  }
  return fallbackIso;
}

function extractDialogueFrames(store, sessionId, maxSeq = -1) {
  let frames = null;
  if (typeof store.readFrames === 'function') {
    frames = store.readFrames(sessionId);
  } else if (typeof store.recent === 'function') {
    frames = store.recent(sessionId, 500);
  } else if (typeof store.load === 'function') {
    const loaded = store.load(sessionId);
    frames = loaded && Array.isArray(loaded.frames) ? loaded.frames : null;
  }
  if (!Array.isArray(frames) || frames.length === 0) return [];

  const out = [];
  let turnCounter = 0;
  for (let i = 0; i < frames.length; i += 1) {
    const f = frames[i];
    if (!f || typeof f !== 'object') continue;
    const rawType = String(f.type || f.role || '').toLowerCase();
    if (rawType === 'reasoning' || rawType === 'thinking') continue;
    if (rawType !== 'user' && rawType !== 'assistant') continue;
    if (rawType === 'user') {
      turnCounter += 1;
      if (isMachineUser(f.type==='user'?f:{...f,type:'user'})) continue;
    }
    if (f.deleted || f.revoked || f.redacted || f.accessDenied || f.readable===false || f.truncated) continue;

    const kind = String(f.kind || 'say').toLowerCase();
    if (kind === 'reasoning' || kind === 'thinking') continue;

    const text = typeof f.text === 'string' ? f.text.trim() : '';
    if (!text) continue;

    const seq = Number(f.seq);
    if (!Number.isInteger(seq) || seq < 0) continue;
    if (seq <= maxSeq) continue;

    out.push({
      seq,
      role: rawType,
      kind: 'say',
      text,
      t: f.t,
      turn: Number.isInteger(Number(f.turn)) && Number(f.turn) > 0 ? Number(f.turn) : Math.max(1, turnCounter),
      ws: typeof f.ws === 'string' ? f.ws : (typeof f.workspace === 'string' ? f.workspace : null),
      log: typeof f.log === 'string' ? f.log : '',
    });
  }
  out.sort((a, b) => a.seq - b.seq);
  return out;
}

function runSyncOnce({ dbPath, sessionsRoot, sessionId, store, readonly = false }) {
  if (readonly) return { ok: true, skipped: 'readonly', inserted: 0 };
  const sid = String(sessionId || '').trim();
  if (!sid || !store) return { ok: true, skipped: 'missing-session', inserted: 0 };
  if (!dbPath || !isValidSqliteFile(dbPath)) {
    return { ok: true, skipped: 'db-unavailable', inserted: 0 };
  }

  let db = null;
  let inTx = false;
  try {
    db = openDatabase(dbPath, { readOnly: false });
    configureConnection(db, { readOnly: false, timeoutMs: 3000 });

    if (
      !tableExists(db, 'echo_index_sources')
      || !tableExists(db, 'echo_words')
      || !tableExists(db, 'echo_words_fts')
      || !tableExists(db, 'echo_source_builds')
    ) {
      return { ok: true, skipped: 'tables-missing', inserted: 0 };
    }

    const withContentClass = hasColumn(db, 'echo_words', 'content_class');
    const resolvedRoot = sessionsRoot || store.root || path.dirname(dbPath);
    const normRoot = normalizePosixPath(resolvedRoot);
    const echoSourceId = echoSourceIdFor(normRoot, V4_SELF_SOURCE_VERSION);

    const maxSeqRow = db.prepare(
      'SELECT COALESCE(MAX(seq), -1) AS m FROM echo_words WHERE echo_source_id = ? AND session = ?'
    ).get(echoSourceId, sid);
    const maxSeq = Number(maxSeqRow?.m ?? -1);

    const pendingFrames = extractDialogueFrames(store, sid, maxSeq);
    if (pendingFrames.length === 0) {
      return { ok: true, skipped: 'up-to-date', echoSourceId, inserted: 0 };
    }

    const nowIso = new Date().toISOString();
    db.exec('BEGIN IMMEDIATE');
    inTx = true;

    const srcExists = db.prepare('SELECT state,source_version,namespace FROM echo_index_sources WHERE echo_source_id = ?').get(echoSourceId);
    if (srcExists && (srcExists.state !== 'committed' || srcExists.source_version !== V4_SELF_SOURCE_VERSION ||
        srcExists.namespace !== V4_SELF_NAMESPACE)) throw new Error('source state changed');
    const previous = srcExists ? auditNativeEchoSource(db, echoSourceId) : null;
    if (srcExists && !previous?.valid) throw new Error('native live source receipt mismatch');
    if (!srcExists) {
      db.prepare(
        'INSERT INTO echo_index_sources ('
        + 'echo_source_id, source_path, source_version, namespace, generation, state, '
        + 'cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, '
        + 'source_sha256, source_bytes, built_at, imported_at, importer'
        + ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
      ).run(
        echoSourceId,
        normRoot,
        V4_SELF_SOURCE_VERSION,
        V4_SELF_NAMESPACE,
        1,
        'committed',
        0,
        '{}',
        0,
        0,
        0,
        '0'.repeat(64),
        0,
        nowIso,
        nowIso,
        V4_SELF_SOURCE_VERSION,
      );
    }

    const maxOrdRow = db.prepare(
      'SELECT COALESCE(MAX(word_ord), -1) AS m FROM echo_words WHERE echo_source_id = ?'
    ).get(echoSourceId);
    let nextOrd = Number(maxOrdRow?.m ?? -1) + 1;

    const insWord = withContentClass
      ? db.prepare(
          'INSERT OR IGNORE INTO echo_words ('
          + 'echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class'
          + ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
        )
      : db.prepare(
          'INSERT OR IGNORE INTO echo_words ('
          + 'echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash'
          + ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)'
        );
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?,?,?,?,?,?)'
    );

    // A different host may have filled the gap while this process loaded
    // the session. Re-check the frontier under the writer lease.
    const lockedMax = Number(db.prepare(
      'SELECT COALESCE(MAX(seq), -1) AS m FROM echo_words WHERE echo_source_id=? AND session=?'
    ).get(echoSourceId,sid)?.m ?? -1);
    if (lockedMax < maxSeq) throw new Error('source was replaced during sync');
    let inserted = 0;
    // A newly started session often has lower seq than earlier conversations.
    // Retain a witness for the cross-session maximum without invalidating an
    // in-progress cold sweep on a pure append.
    let highestSeq = previous?.seq ?? -1;
    let witnessOrd = previous?.at ?? -1;
    const staged=new Set();
    for (const item of pendingFrames) {
      if(item.seq<=lockedMax || staged.has(item.seq))continue;
      staged.add(item.seq);
      const hash = crypto.createHash('sha256')
        .update(`${echoSourceId}:${sid}:${item.seq}:${item.text}`, 'utf8')
        .digest('hex');
      const ts = toIsoTimestamp(item.t, nowIso);
      const args = [
        echoSourceId,
        nextOrd,
        nextOrd + 1,
        ts,
        sid,
        item.ws,
        item.seq,
        item.turn,
        item.log,
        item.role,
        item.kind,
        item.text.length,
        0,
        item.text,
        hash,
      ];
      if (withContentClass) {
        args.push(classifyEchoWordContent({ text: item.text, role: item.role, truncated: 0 }));
      }
      const res = insWord.run(...args);
      if (res && Number(res.changes) > 0) {
        const built = buildSearchText(item.text);
        const searchStr = typeof built === 'string'
          ? built
          : String(built?.searchText ?? built?.text ?? item.text);
        insFts.run(searchStr, item.text, echoSourceId, nextOrd, sid, item.seq);
        if (item.seq > highestSeq) {
          highestSeq = item.seq;
          witnessOrd = nextOrd;
        }
        nextOrd += 1;
        inserted += 1;
      }
    }

    if (inserted > 0) {
      // The source and both tables are updated atomically. Count only
      // successful INSERTs, without recounting the entire history per turn.
      const words = (previous?.words ?? 0) + inserted;
      if (nextOrd !== words || witnessOrd < 0 || !Number.isSafeInteger(highestSeq)) {
        throw new Error('invalid native live frontier');
      }
      const receipt = JSON.stringify({kind:V4_SELF_SOURCE_VERSION, seq:highestSeq, words, at:witnessOrd});
      const write = db.prepare(
        'UPDATE echo_index_sources SET words_count = ?, cursor_seq = ?, cursor_json = ?, imported_at = ? WHERE echo_source_id = ?'
      ).run(words, highestSeq, receipt, nowIso, echoSourceId);
      if (Number(write.changes) !== 1) throw new Error('native source disappeared');
    }

    db.exec('COMMIT');
    inTx = false;
    return { ok: true, echoSourceId, inserted, cursorSeq: highestSeq };
  } catch (err) {
    if (db && inTx) {
      try { db.exec('ROLLBACK'); } catch { /* ignore */ }
    }
    return { ok: false, inserted: 0, error: String((err && err.message) || err) };
  } finally {
    if (db) {
      try { db.close(); } catch { /* ignore */ }
    }
  }
}

/**
 * 将单个原生 v4-self 会话的新增对话帧（USER/ASSISTANT）幂等同步到 meta.sqlite 的 echo_words / echo_words_fts。
 * 同一 dbPath 串行单飞执行，避免并发回合撞锁。
 */
export function syncNativeSessionToEcho(opts = {}) {
  const dbPath = opts?.dbPath ? path.resolve(String(opts.dbPath)) : '';
  if (!dbPath || opts?.readonly) {
    return Promise.resolve({ ok: true, skipped: opts?.readonly ? 'readonly' : 'db-unavailable', inserted: 0 });
  }
  const prev = dbSerialQueues.get(dbPath) || Promise.resolve();
  const next = prev
    .catch(() => {})
    .then(() => runSyncOnce({ ...opts, dbPath }));
  dbSerialQueues.set(dbPath, next);
  next.finally(() => {
    if (dbSerialQueues.get(dbPath) === next) {
      dbSerialQueues.delete(dbPath);
    }
  });
  return next;
}

export default {
  V4_SELF_SOURCE_VERSION,
  V4_SELF_NAMESPACE,
  syncNativeSessionToEcho,
};
