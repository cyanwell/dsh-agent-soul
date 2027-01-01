// src/memory/v4-self-echo-sync.mjs —— 原生 v4-self 会话回合自动增量同步至 ECHO 索引
// ============================================================================
// 设计原则：
//   1. 严格幂等：支持分页/流式 readFrames(sessionId, { startOffset, limit })，覆盖 501+ 帧与
//      工具密集会话；区分 tail-synced 与 full-covered，并以无内容的 coveredRanges/gap 追踪
//      记录覆盖区间，绝不因 maxSeq >= 某帧就静默跳过未同步空洞。
//   2. 严格安全边界：readonly、缺失库、非标准 SQLite 头或缺少 echo_* 表时零副作用安全跳过，
//      绝不擅自建空库、绝不触碰 reasoning/thinking 帧、绝不抛出未捕获异常拖垮主循环。
//   3. 跨进程文件锁 + 按 dbPath 串行单飞队列：通过 meta-lock.mjs 跨进程串行化写阶段，
//      分片读取间让出事件循环，避免主线程同步阻塞与 SQLite 写锁争用。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { openDatabase, configureConnection } from '../db/engine.mjs';
import { withMetaWriteLock } from '../db/meta-lock.mjs';
import { echoSourceIdFor } from '../db/schema.mjs';
import { auditNativeEchoSource } from '../db/echo-integrity.mjs';
import { buildSearchText } from '../db/search.mjs';
import { isMachineUser } from './huanqi/history-archive.mjs';
import { classifyEchoWordContent } from '../db/echo-injection-guard.mjs';

const SQLITE_HEADER_PREFIX = 'SQLite format 3\0';
export const V4_SELF_SOURCE_VERSION = 'v4-self-live';
export const V4_SELF_NAMESPACE = 'v4log';

const DEFAULT_PAGE_LIMIT = 500;
const MAX_COVERED_RANGES = 128;
const DEFAULT_META_LOCK_WAIT_MS = 5000;

const dbSerialQueues = new Map();
const yieldEventLoop = () => new Promise((resolve) => setImmediate(resolve));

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

/** Merge integer seq intervals into sorted, disjoint `[lo, hi]` ranges (content-free). */
export function mergeCoveredRanges(ranges) {
  const valid = [];
  if (Array.isArray(ranges)) {
    for (const r of ranges) {
      if (!Array.isArray(r) || r.length < 2) continue;
      const lo = Number(r[0]);
      const hi = Number(r[1]);
      if (Number.isInteger(lo) && Number.isInteger(hi) && lo >= 0 && hi >= lo) {
        valid.push([lo, hi]);
      }
    }
  }
  if (valid.length === 0) return [];
  valid.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const merged = [valid[0]];
  for (let i = 1; i < valid.length; i += 1) {
    const last = merged[merged.length - 1];
    const cur = valid[i];
    if (cur[0] <= last[1] + 1) {
      if (cur[1] > last[1]) last[1] = cur[1];
    } else {
      merged.push(cur);
    }
  }
  // Keep metadata bounded while preserving earliest/latest frontier visibility.
  if (merged.length > MAX_COVERED_RANGES) {
    return merged.slice(merged.length - MAX_COVERED_RANGES);
  }
  return merged;
}

function isSeqCovered(ranges, seq) {
  if (!Array.isArray(ranges) || ranges.length === 0) return false;
  for (const [lo, hi] of ranges) {
    if (seq >= lo && seq <= hi) return true;
  }
  return false;
}

function computeGaps(ranges) {
  const merged = mergeCoveredRanges(ranges);
  const gaps = [];
  for (let i = 1; i < merged.length; i += 1) {
    const lo = merged[i - 1][1] + 1;
    const hi = merged[i][0] - 1;
    if (lo <= hi) gaps.push([lo, hi]);
  }
  return gaps;
}

function filterDialogueFrames(frames, { maxSeq = -1, coveredRanges = null, fillGaps = false, turnState = { count: 0 } } = {}) {
  const out = [];
  let minSeq = null;
  let maxSeqSeen = null;
  for (let i = 0; i < frames.length; i += 1) {
    const f = frames[i];
    if (!f || typeof f !== 'object') continue;
    const seqNum = Number(f.seq);
    if (Number.isInteger(seqNum) && seqNum >= 0) {
      if (minSeq === null || seqNum < minSeq) minSeq = seqNum;
      if (maxSeqSeen === null || seqNum > maxSeqSeen) maxSeqSeen = seqNum;
    }
    const rawType = String(f.type || f.role || '').toLowerCase();
    if (rawType === 'reasoning' || rawType === 'thinking') continue;
    if (rawType !== 'user' && rawType !== 'assistant') continue;
    if (rawType === 'user') {
      turnState.count += 1;
      if (isMachineUser(f.type === 'user' ? f : { ...f, type: 'user' })) continue;
    }
    if (f.deleted || f.revoked || f.redacted || f.accessDenied || f.readable === false || f.truncated) continue;

    const kind = String(f.kind || 'say').toLowerCase();
    if (kind === 'reasoning' || kind === 'thinking') continue;

    const text = typeof f.text === 'string' ? f.text.trim() : '';
    if (!text) continue;

    if (!Number.isInteger(seqNum) || seqNum < 0) continue;
    if (fillGaps && Array.isArray(coveredRanges) && coveredRanges.length > 0) {
      if (isSeqCovered(coveredRanges, seqNum)) continue;
    } else if (seqNum <= maxSeq) {
      continue;
    }

    out.push({
      seq: seqNum,
      role: rawType,
      kind: 'say',
      text,
      t: f.t,
      turn: Number.isInteger(Number(f.turn)) && Number(f.turn) > 0 ? Number(f.turn) : Math.max(1, turnState.count),
      ws: typeof f.ws === 'string' ? f.ws : (typeof f.workspace === 'string' ? f.workspace : null),
      log: typeof f.log === 'string' ? f.log : '',
    });
  }
  return { out, minSeq, maxSeqSeen };
}

/**
 * Stream/paginate session frames without truncating at 500 frames.
 * Supports:
 *   - paginated `store.readFrames(sessionId, { startOffset, limit })` returning `{ frames, nextOffset, hasMore, ... }`
 *   - legacy/mock `store.readFrames(sessionId)` returning `Array`
 *   - fallback `store.load(sessionId)` (only when `readFrames` is absent)
 *   - last-resort `store.recent(sessionId, limit)` (explicitly marked `tailOnly: true`)
 */
async function extractDialogueFramesAsync(store, sessionId, { maxSeq = -1, coveredRanges = null, fillGaps = false, pageLimit = DEFAULT_PAGE_LIMIT } = {}) {
  const out = [];
  const turnState = { count: 0 };
  const scannedRanges = [];
  let tailOnly = false;
  let fullCovered = false;

  if (typeof store.readFrames === 'function') {
    let startOffset = 0;
    let pageCount = 0;
    const maxPages = 1000;
    while (pageCount < maxPages) {
      const page = store.readFrames(sessionId, { startOffset, limit: pageLimit });
      pageCount += 1;
      if (Array.isArray(page)) {
        const res = filterDialogueFrames(page, { maxSeq, coveredRanges, fillGaps, turnState });
        out.push(...res.out);
        if (res.minSeq !== null && res.maxSeqSeen !== null) scannedRanges.push([res.minSeq, res.maxSeqSeen]);
        fullCovered = true;
        break;
      }
      if (!page || !Array.isArray(page.frames)) {
        fullCovered = pageCount > 1;
        break;
      }
      const res = filterDialogueFrames(page.frames, { maxSeq, coveredRanges, fillGaps, turnState });
      out.push(...res.out);
      const pMin = Number.isInteger(page.minSeqSeen) ? page.minSeqSeen : res.minSeq;
      const pMax = Number.isInteger(page.maxSeqSeen) ? page.maxSeqSeen : res.maxSeqSeen;
      if (pMin !== null && pMax !== null) scannedRanges.push([pMin, pMax]);
      if (!page.hasMore || !Number.isFinite(Number(page.nextOffset)) || Number(page.nextOffset) <= startOffset) {
        fullCovered = !page.hasMore;
        break;
      }
      startOffset = Number(page.nextOffset);
      // Yield between pages so large/tool-heavy sessions never stall the event loop.
      await yieldEventLoop();
    }
    if (!fullCovered) tailOnly = true;
  } else if (typeof store.load === 'function') {
    const loaded = store.load(sessionId);
    const frames = loaded && Array.isArray(loaded.frames) ? loaded.frames : [];
    const res = filterDialogueFrames(frames, { maxSeq, coveredRanges, fillGaps, turnState });
    out.push(...res.out);
    if (res.minSeq !== null && res.maxSeqSeen !== null) scannedRanges.push([res.minSeq, res.maxSeqSeen]);
    fullCovered = true;
  } else if (typeof store.recent === 'function') {
    const frames = store.recent(sessionId, pageLimit);
    if (Array.isArray(frames)) {
      const res = filterDialogueFrames(frames, { maxSeq, coveredRanges, fillGaps, turnState });
      out.push(...res.out);
      if (res.minSeq !== null && res.maxSeqSeen !== null) scannedRanges.push([res.minSeq, res.maxSeqSeen]);
      tailOnly = frames.length >= pageLimit;
      fullCovered = !tailOnly;
    }
  }

  out.sort((a, b) => a.seq - b.seq);
  return {
    frames: out,
    scannedRanges: mergeCoveredRanges(scannedRanges),
    tailOnly,
    fullCovered,
  };
}

function coverageSidecarPath(dbPath) {
  return dbPath + '.v4-self-coverage.json';
}

function readExistingCursorCoverage(dbPath, sid) {
  const filePath = coverageSidecarPath(dbPath);
  try {
    if (!fs.existsSync(filePath)) return { coveredRanges: [], tailOnly: false };
    const parsed = JSON.parse(fs.readFileSync(filePath, 'utf8'));
    const perSession = parsed && parsed.sessions && typeof parsed.sessions === 'object' ? parsed.sessions[sid] : null;
    if (perSession && typeof perSession === 'object') {
      return {
        coveredRanges: mergeCoveredRanges(perSession.ranges),
        tailOnly: perSession.tailOnly === true,
      };
    }
  } catch { /* ignore malformed sidecar; rebuild safely */ }
  return { coveredRanges: [], tailOnly: false };
}

function writeCoverageSidecar(dbPath, sid, { scannedRanges, tailOnly, fullCovered }) {
  if (!sid || !scannedRanges || scannedRanges.length === 0) return [];
  const filePath = coverageSidecarPath(dbPath);
  let doc = { version: 1, sessions: {} };
  try {
    if (fs.existsSync(filePath)) {
      const parsed = JSON.parse(fs.readFileSync(filePath, 'utf8'));
      if (parsed && parsed.sessions && typeof parsed.sessions === 'object') {
        doc = { version: 1, sessions: { ...parsed.sessions } };
      }
    }
  } catch { /* start clean */ }
  const existing = doc.sessions[sid] && Array.isArray(doc.sessions[sid].ranges) ? doc.sessions[sid].ranges : [];
  const mergedRanges = mergeCoveredRanges([...existing, ...scannedRanges]);
  const gaps = computeGaps(mergedRanges);
  const keys = Object.keys(doc.sessions);
  if (keys.length >= 256 && !Object.hasOwn(doc.sessions, sid)) {
    delete doc.sessions[keys[0]];
  }
  // Strictly content-free: integer seq intervals + flags only.
  doc.sessions[sid] = {
    ranges: mergedRanges,
    tailOnly: Boolean(tailOnly),
    fullCovered: Boolean(fullCovered && gaps.length === 0),
    gaps,
    updatedAt: new Date().toISOString(),
  };
  const tmp = filePath + '.tmp-' + process.pid;
  fs.writeFileSync(tmp, JSON.stringify(doc), 'utf8');
  fs.renameSync(tmp, filePath);
  return gaps;
}

function buildUpdatedCursorJson({ highestSeq, words, witnessOrd }) {
  return JSON.stringify({
    kind: V4_SELF_SOURCE_VERSION,
    seq: highestSeq,
    words,
    at: witnessOrd,
  });
}

async function runSyncOnce({ dbPath, sessionsRoot, sessionId, store, readonly = false, lockWaitMs = DEFAULT_META_LOCK_WAIT_MS }) {
  if (readonly) return { ok: true, skipped: 'readonly', inserted: 0 };
  const sid = String(sessionId || '').trim();
  if (!sid || !store) return { ok: true, skipped: 'missing-session', inserted: 0 };
  if (!dbPath || !isValidSqliteFile(dbPath)) {
    return { ok: true, skipped: 'db-unavailable', inserted: 0 };
  }

  // Phase 1: read current frontier/coverage without holding any write lock.
  let resolvedRoot;
  let normRoot;
  let echoSourceId;
  let maxSeq = -1;
  let prevCoverage = { coveredRanges: [], tailOnly: false };
  let preDb = null;
  try {
    preDb = openDatabase(dbPath, { readOnly: true });
    configureConnection(preDb, { readOnly: true, timeoutMs: 300 });
    if (
      !tableExists(preDb, 'echo_index_sources')
      || !tableExists(preDb, 'echo_words')
      || !tableExists(preDb, 'echo_words_fts')
      || !tableExists(preDb, 'echo_source_builds')
    ) {
      return { ok: true, skipped: 'tables-missing', inserted: 0 };
    }
    resolvedRoot = sessionsRoot || store.root || path.dirname(dbPath);
    normRoot = normalizePosixPath(resolvedRoot);
    echoSourceId = echoSourceIdFor(normRoot, V4_SELF_SOURCE_VERSION);

    const maxSeqRow = preDb.prepare(
      'SELECT COALESCE(MAX(seq), -1) AS m FROM echo_words WHERE echo_source_id = ? AND session = ?'
    ).get(echoSourceId, sid);
    maxSeq = Number(maxSeqRow?.m ?? -1);

    prevCoverage = readExistingCursorCoverage(dbPath, sid);
  } catch (err) {
    return { ok: false, inserted: 0, code: err?.code || 'PRE_READ_FAILED', error: String((err && err.message) || err) };
  } finally {
    if (preDb) {
      try { preDb.close(); } catch { /* ignore */ }
    }
  }

  // Phase 2: paginated, event-loop-yielding frame extraction off any DB lock.
  const hasGaps = prevCoverage.tailOnly || computeGaps(prevCoverage.coveredRanges).length > 0;
  const extraction = await extractDialogueFramesAsync(store, sid, {
    maxSeq,
    coveredRanges: prevCoverage.coveredRanges,
    fillGaps: hasGaps,
  });
  const pendingFrames = extraction.frames;
  if (pendingFrames.length === 0) {
    return {
      ok: true,
      skipped: extraction.tailOnly ? 'tail-synced-only' : 'up-to-date',
      echoSourceId,
      inserted: 0,
      tailOnly: extraction.tailOnly,
      fullCovered: extraction.fullCovered,
      gaps: computeGaps(mergeCoveredRanges([...prevCoverage.coveredRanges, ...extraction.scannedRanges])),
    };
  }

  // Phase 3: acquire cross-process meta.sqlite write lock for the commit phase.
  try {
    return await withMetaWriteLock(dbPath, 'v4-self-echo-sync', async () => {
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
        const nowIso = new Date().toISOString();
        db.exec('BEGIN IMMEDIATE');
        inTx = true;

        const srcExists = db.prepare(
          'SELECT state,source_version,namespace,cursor_json FROM echo_index_sources WHERE echo_source_id = ?'
        ).get(echoSourceId);
        if (srcExists && (srcExists.state !== 'committed' || srcExists.source_version !== V4_SELF_SOURCE_VERSION ||
            srcExists.namespace !== V4_SELF_NAMESPACE)) {
          throw new Error('source state changed');
        }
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

        const lockedMax = Number(db.prepare(
          'SELECT COALESCE(MAX(seq), -1) AS m FROM echo_words WHERE echo_source_id=? AND session=?'
        ).get(echoSourceId, sid)?.m ?? -1);
        if (lockedMax < maxSeq) throw new Error('source was replaced during sync');
        const lockedCoverage = readExistingCursorCoverage(dbPath, sid);
        const lockedHasGaps = hasGaps || lockedCoverage.tailOnly || computeGaps(lockedCoverage.coveredRanges).length > 0;

        let inserted = 0;
        let highestSeq = previous?.seq ?? -1;
        let witnessOrd = previous?.at ?? -1;
        const staged = new Set();
        const existingSeqCheck = lockedHasGaps
          ? db.prepare('SELECT 1 FROM echo_words WHERE echo_source_id = ? AND session = ? AND seq = ? LIMIT 1')
          : null;

        for (const item of pendingFrames) {
          if (staged.has(item.seq)) continue;
          if (!lockedHasGaps && item.seq <= lockedMax) continue;
          if (lockedHasGaps && item.seq <= lockedMax && existingSeqCheck.get(echoSourceId, sid, item.seq)) continue;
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
          const words = (previous?.words ?? 0) + inserted;
          if (nextOrd !== words || witnessOrd < 0 || !Number.isSafeInteger(highestSeq)) {
            throw new Error('invalid native live frontier');
          }
          const receipt = buildUpdatedCursorJson({
            highestSeq,
            words,
            witnessOrd,
          });
          const write = db.prepare(
            'UPDATE echo_index_sources SET words_count = ?, cursor_seq = ?, cursor_json = ?, imported_at = ? WHERE echo_source_id = ?'
          ).run(words, highestSeq, receipt, nowIso, echoSourceId);
          if (Number(write.changes) !== 1) throw new Error('native source disappeared');
        }

        db.exec('COMMIT');
        inTx = false;
        let finalGaps = [];
        try {
          finalGaps = writeCoverageSidecar(dbPath, sid, {
            scannedRanges: extraction.scannedRanges,
            tailOnly: extraction.tailOnly,
            fullCovered: extraction.fullCovered,
          });
        } catch {
          finalGaps = computeGaps(mergeCoveredRanges([...lockedCoverage.coveredRanges, ...extraction.scannedRanges]));
        }
        return {
          ok: true,
          echoSourceId,
          inserted,
          cursorSeq: highestSeq,
          tailOnly: extraction.tailOnly,
          fullCovered: extraction.fullCovered,
          gaps: finalGaps,
        };
      } catch (err) {
        if (db && inTx) {
          try { db.exec('ROLLBACK'); } catch { /* ignore */ }
        }
        return { ok: false, inserted: 0, code: err?.code || 'SYNC_WRITE_FAILED', error: String((err && err.message) || err) };
      } finally {
        if (db) {
          try { db.close(); } catch { /* ignore */ }
        }
      }
    }, { waitMs: lockWaitMs });
  } catch (err) {
    return {
      ok: false,
      inserted: 0,
      code: err?.code || 'META_LOCK_ERROR',
      error: String((err && err.message) || err),
    };
  }
}

/**
 * 将单个原生 v4-self 会话的新增对话帧（USER/ASSISTANT）幂等同步到 meta.sqlite 的 echo_words / echo_words_fts。
 * 同一 dbPath 串行单飞执行，并受跨进程 meta-lock.mjs 互斥保护。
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
  mergeCoveredRanges,
  syncNativeSessionToEcho,
};
