#!/usr/bin/env node
/**
 * tools/echo-v4-sync.mjs —— 把 v4 会话容器（如 agy-*）增量同步到 meta.sqlite（namespace=v4log）
 *
 * 与 echo-live-sync.mjs（DSH session.v4.jsonl.zstd → namespace=log）并列：
 *   1. 扫描 <sessionsRoot>/<prefix><cid>/frames.jsonl
 *   2. 预检 echo_index_sources.cursor_json.tail（mtimeMs:size 未变 → UNCHANGED 跳过）
 *   3. 首代走全量 import，后续走 --append --delta-words 增量追加
 *   4. 由调用方（echo-live.mjs 或 CLI）紧接调 syncGraph() 同步进 echo-graph.db
 *
 * 用法：
 *   node tools/echo-v4-sync.mjs --db <meta.sqlite> --sessions-root <data/sessions> [--prefix agy-] [--json]
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { peekPriorTail, compareToPrior } from './echo-live-sync.mjs';
import { runImport, charLen } from './echo-index-import.mjs';
import { SESSION_TAIL_VERSION, ECHO_INDEX_VERSION } from './echo-source-build.mjs';
import { extractText } from '../src/session/frame.mjs';
import { isMachineUser } from '../src/memory/huanqi/history-archive.mjs';
import { openDatabase, configureConnection } from '../src/db/engine.mjs';

const ROLE_KIND_MAP = Object.freeze({
  user: { role: 'user', kind: 'human' },
  assistant: { role: 'assistant', kind: '结论' },
  system: { role: 'system', kind: 'system' },
  event: { role: 'tool', kind: 'event' },
  tool_call: { role: 'tool', kind: 'tool_call' },
  tool_result: { role: 'tool', kind: 'tool_result' },
  error: { role: 'system', kind: 'error' },
});

function toPosix(p) {
  return String(p || '').replace(/\\/g, '/');
}

function sha256File(file) {
  return createHash('sha256').update(fs.readFileSync(file)).digest('hex');
}

function parseArgs(argv) {
  const out = { db: null, sessionsRoot: null, prefix: 'agy-', json: false, sourcePath: null, fullRebuild: false };
  for (let i = 0; i < argv.length; i++) {
    const a = String(argv[i]);
    if (a === '--db' && argv[i + 1]) out.db = String(argv[++i]);
    else if (a === '--sessions-root' && argv[i + 1]) out.sessionsRoot = String(argv[++i]);
    else if (a === '--prefix' && argv[i + 1]) out.prefix = String(argv[++i]);
    else if (a === '--source-path' && argv[i + 1]) out.sourcePath = String(argv[++i]);
    else if (a === '--full-rebuild') out.fullRebuild = true;
    else if (a === '--json') out.json = true;
  }
  return out;
}

function isAppendMismatchError(err) {
  const code = String((err && err.code) || '').trim().toUpperCase();
  if (['APPEND_COUNT_MISMATCH','APPEND_GAP','APPEND_WITHOUT_BASE'].includes(code)) return true;
  return /APPEND_COUNT_MISMATCH|APPEND_GAP|APPEND_WITHOUT_BASE|append mode needs an already-committed generation/i.test(String((err && err.message) || ''));
}

export function listV4SessionFiles(sessionsRoot, prefix = 'agy-') {
  const abs = path.resolve(sessionsRoot);
  if (!fs.existsSync(abs) || !fs.statSync(abs).isDirectory()) return [];
  const out = [];
  for (const ent of fs.readdirSync(abs, { withFileTypes: true })) {
    if (!ent.isDirectory()) continue;
    if (prefix && !ent.name.startsWith(prefix)) continue;
    const f = path.join(abs, ent.name, 'frames.jsonl');
    if (fs.existsSync(f)) out.push({ file: f, sid: ent.name, ws: null });
  }
  out.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : 0));
  return out;
}

function isSummaryFrame(frame) {
  if (!frame || typeof frame !== 'object') return false;
  if (frame.type === 'summary') return true;
  return frame.type === 'event' && Boolean(frame.meta && frame.meta.kind === 'compaction.summary');
}

function sanitizeCmpId(raw, fallback) {
  const cleaned = String(raw == null ? '' : raw).replace(/[^A-Za-z0-9._~-]/g, '-').slice(0, 128);
  return cleaned || fallback;
}

function disambiguateCmpId(rawCmpId, seq, seenCmpIds) {
  const base = sanitizeCmpId(rawCmpId, 'v4cmp-' + seq);
  if (!seenCmpIds.has(base)) return base;
  const seqSuffix = '-' + String(seq);
  const withSeq = sanitizeCmpId(base.slice(0, Math.max(1, 128 - seqSuffix.length)) + seqSuffix, 'v4cmp-' + seq);
  if (!seenCmpIds.has(withSeq)) return withSeq;
  let n = 2;
  while (true) {
    const ext = seqSuffix + '-' + String(n);
    const candidate = sanitizeCmpId(base.slice(0, Math.max(1, 128 - ext.length)) + ext, 'v4cmp-' + seq + '-' + n);
    if (!seenCmpIds.has(candidate)) return candidate;
    n += 1;
  }
}

function toOptionalString(val) {
  if (val === null || val === undefined) return null;
  const s = String(val);
  return s.length > 0 ? s : null;
}

function toNonNegInt(val, fallback = 0) {
  const n = Number(val);
  if (!Number.isFinite(n) || n < 0) return fallback;
  return Math.trunc(n);
}

function resolveSummarySrcSeqs(frame, seq, fileSeqList, fileSeqSet) {
  const meta = (frame && frame.meta && typeof frame.meta === 'object') ? frame.meta : {};
  const rawArr = Array.isArray(frame.shadowedSeqs)
    ? frame.shadowedSeqs
    : (Array.isArray(meta.shadowedSeqs) ? meta.shadowedSeqs : (Array.isArray(frame.srcSeqs) ? frame.srcSeqs : null));
  if (rawArr) {
    const filtered = [];
    for (const v of rawArr) {
      const n = Number(v);
      if (Number.isInteger(n) && n >= 0 && fileSeqSet.has(n)) {
        filtered.push(n);
      }
    }
    if (filtered.length > 0) return filtered;
  }

  const rangePairs = [
    [frame.coveredFromSeq, frame.coveredToSeq],
    [meta.coveredFromSeq, meta.coveredToSeq],
    [meta.start, meta.end],
    [frame.start, frame.end],
  ];
  for (const [rawFrom, rawTo] of rangePairs) {
    const from = Number(rawFrom);
    const to = Number(rawTo);
    if (Number.isInteger(from) && Number.isInteger(to) && from >= 0 && to >= from) {
      const ranged = fileSeqList.filter((s) => s >= from && s <= to && s !== seq);
      if (ranged.length > 0) return ranged;
    }
  }
  return [seq];
}

function readNewFramesFromFile(file, sid, sinceSeq) {
  const raw = fs.readFileSync(file, 'utf8');
  const parsedFrames = [];
  const fileSeqList = [];
  const fileSeqSet = new Set();
  const seqCharLenMap = new Map();

  for (const line of raw.split('\n')) {
    const s = line.trim();
    if (!s) continue;
    let frame;
    try { frame = JSON.parse(s); } catch { continue; }
    if (!frame || frame.type === 'session') continue;
    const seq = Number(frame.seq);
    if (!Number.isInteger(seq) || seq < 0) continue;
    parsedFrames.push({ frame, seq });
    if (!fileSeqSet.has(seq)) {
      fileSeqSet.add(seq);
      fileSeqList.push(seq);
    }
    const tStr = String(frame.text != null ? frame.text : extractText(frame) || '');
    if (tStr) seqCharLenMap.set(seq, charLen(tStr));
  }

  const words = [];
  const summaries = [];
  let srcSeqsCount = 0;
  let maxSeq = sinceSeq;
  const posixFile = toPosix(file);

  for (const { frame, seq } of parsedFrames) {
    if (seq <= sinceSeq) continue;
    if (seq > maxSeq) maxSeq = seq;

    const meta = (frame.meta && typeof frame.meta === 'object') ? frame.meta : {};
    const isoT = (meta.t && !Number.isNaN(Date.parse(meta.t)))
      ? new Date(Date.parse(meta.t)).toISOString()
      : new Date(Number(frame.t) || Date.now()).toISOString();

    if (isSummaryFrame(frame)) {
      const rawSummary = String(
        frame.summary != null
          ? frame.summary
          : (frame.text != null ? frame.text : extractText(frame) || '')
      ).trim();
      if (!rawSummary) continue;

      const cmpId = sanitizeCmpId(
        frame.cmpId || meta.cmpId || ('v4cmp-' + sid + '-' + seq),
        'v4cmp-' + seq,
      );
      const srcSeqs = resolveSummarySrcSeqs(frame, seq, fileSeqList, fileSeqSet);
      const inferredChars = srcSeqs.reduce((acc, q) => acc + (seqCharLenMap.get(q) || 0), 0);
      const explicitChars = frame.shadowedChars !== undefined ? frame.shadowedChars : meta.shadowedChars;
      const explicitTokens = frame.shadowedTokens !== undefined ? frame.shadowedTokens : meta.shadowedTokens;

      summaries.push({
        _seq: seq,
        cmpId,
        t: isoT,
        session: sid,
        ws: toOptionalString(frame.ws !== undefined ? frame.ws : meta.ws),
        log: posixFile,
        srcSeqs,
        shadowedTokens: toNonNegInt(explicitTokens, 0),
        shadowedChars: explicitChars !== undefined ? toNonNegInt(explicitChars, 0) : inferredChars,
        provider: toOptionalString(frame.provider !== undefined ? frame.provider : meta.provider),
        model: toOptionalString(frame.model !== undefined ? frame.model : meta.model),
        status: 'active',
        summary: rawSummary,
      });
      srcSeqsCount += srcSeqs.length;
      continue;
    }

    const rawText = String(frame.text != null ? frame.text : extractText(frame) || '').trim();
    if (!rawText) continue;

    if (frame.deleted || frame.revoked || frame.redacted || frame.accessDenied || frame.readable === false) continue;
    const rk = isMachineUser(frame) ? {role:'system',kind:'automation'}
      : ROLE_KIND_MAP[frame.type] || { role: 'tool', kind: String(frame.type || 'event') };
    const fullLen = charLen(rawText);
    const MAX_LEN = 16000;
    const truncated = fullLen > MAX_LEN || frame.truncated===true;
    const text = truncated ? Array.from(rawText).slice(0, MAX_LEN).join('') : rawText;

    words.push({
      t: isoT,
      session: sid,
      ws: toOptionalString(frame.ws !== undefined ? frame.ws : meta.ws),
      seq,
      turn: Number.isInteger(meta.stepIndex) ? meta.stepIndex : null,
      log: posixFile,
      role: rk.role,
      kind: rk.kind,
      len: fullLen,
      truncated,
      text,
    });
  }
  return { words, summaries, srcSeqsCount, maxSeq };
}

export function runV4EchoSync(options) {
  const o = options || {};
  const startedAt = Date.now();
  if (!o.db) return { ok: false, code: 'E_USAGE', message: 'db is required' };
  if (!o.sessionsRoot) return { ok: false, code: 'E_USAGE', message: 'sessionsRoot is required' };

  const dbPath = path.resolve(o.db);
  const sessionsRoot = path.resolve(o.sessionsRoot);
  const prefix = o.prefix === undefined ? 'agy-' : String(o.prefix);
  const sourcePathPosix = toPosix(o.sourcePath || path.join(sessionsRoot, prefix.replace(/-$/, '') || 'v4'));

  if (!fs.existsSync(dbPath)) return { ok: false, code: 'E_DB_MISSING', message: 'db missing: ' + dbPath };

  const files = listV4SessionFiles(sessionsRoot, prefix);
  if (!files.length) {
    return {
      ok: true, code: 'UNCHANGED', wrote: false, sourcePath: sourcePathPosix,
      namespace: 'v4log', counts: null, tail: { skippedUnchanged: 0, appended: 0, words: 0 },
      ms: Date.now() - startedAt,
    };
  }

  const prior = peekPriorTail(dbPath, sourcePathPosix);
  const fullRebuild = Boolean(o.fullRebuild);
  const cmp = fullRebuild ? { unchanged: false, reason: 'full-rebuild-requested' } : compareToPrior(prior, files);
  if (cmp.unchanged) {
    return {
      ok: true, code: 'UNCHANGED', wrote: false, generation: prior.generation,
      sourcePath: sourcePathPosix, namespace: 'v4log',
      counts: null, tail: { skippedUnchanged: files.length, appended: 0, words: 0 },
      ms: Date.now() - startedAt,
    };
  }

  const prevFiles = (prior.exists && prior.files) || {};
  // ★ v4.3.2 自愈前置检测：如果上游删除了历史会话，纯 --append 会导致库内行数与磁盘声明漂移
  //   （并在本轮或下一轮触发 APPEND_COUNT_MISMATCH）。检测到已索引会话被删除时自动对该单源执行干净全量重导。
  //   注意：不以单文件字节数变小触发（离线瘦身折叠会减小 frames.jsonl 字节但保持 1:1 seq 不变，必须维持 UNCHANGED）。
  if (prior.exists && !fullRebuild && !o._recoveryRetry) {
    const currentPosixSet = new Set(files.map((f) => toPosix(f.file)));
    const deletedPrevFiles = Object.keys(prevFiles).filter((k) => !currentPosixSet.has(toPosix(k)));
    if (deletedPrevFiles.length > 0) {
      return runV4EchoSync(Object.assign({}, o, {
        fullRebuild: true,
        _recoveryRetry: true,
        _recoveryReason: 'SESSION_DELETED',
      }));
    }
  }

  const useAppend = prior.exists && !fullRebuild;
  const nextTailFiles = {};
  const deltaWords = [];
  const deltaSummaries = [];
  const seenCmpIds = new Set();
  if (useAppend && prior.echoSourceId && fs.existsSync(dbPath)) {
    let roDb;
    try {
      roDb = openDatabase(dbPath, { readOnly: true });
      configureConnection(roDb, { readOnly: true });
      const existingRows = roDb
        .prepare('SELECT cmp_id FROM echo_summaries WHERE echo_source_id = ?')
        .all(prior.echoSourceId);
      for (const row of existingRows) {
        if (row && row.cmp_id) seenCmpIds.add(String(row.cmp_id));
      }
    } catch {
      // 兼容旧库缺表或临时不可读，绝不阻断主流程
    } finally {
      try { roDb?.close(); } catch {}
    }
  }
  let prevTotalWords = 0;
  let prevTotalSummaries = 0;
  let prevTotalSrcSeqs = 0;
  let deltaSrcSeqs = 0;
  let globalMaxSeq = 0;
  let skippedUnchanged = 0;
  let changedFiles = 0;

  if (useAppend) {
    for (const k of Object.keys(prevFiles)) {
      prevTotalWords += Number(prevFiles[k].words || 0);
      prevTotalSummaries += Number(prevFiles[k].summaries || 0);
      prevTotalSrcSeqs += Number(prevFiles[k].srcSeqs || 0);
    }
  }

  for (const f of files) {
    const posixFile = toPosix(f.file);
    const st = fs.statSync(f.file);
    const key = st.mtimeMs + ':' + st.size;
    const prev = useAppend ? prevFiles[posixFile] : null;
    if (prev && prev.key === key) {
      nextTailFiles[posixFile] = prev;
      if (Number(prev.lastSeq) > globalMaxSeq) globalMaxSeq = Number(prev.lastSeq);
      skippedUnchanged++;
      continue;
    }
    const sinceSeq = prev ? Number(prev.lastSeq || -1) : -1;
    const parsed = readNewFramesFromFile(f.file, f.sid, sinceSeq);
    changedFiles++;
    for (const w of parsed.words) deltaWords.push(w);
    let fileAddedSummaries = 0;
    let fileAddedSrcSeqs = 0;
    for (const s of parsed.summaries) {
      const { _seq, ...summaryRow } = s;
      const resolvedCmpId = disambiguateCmpId(summaryRow.cmpId, _seq ?? 0, seenCmpIds);
      seenCmpIds.add(resolvedCmpId);
      summaryRow.cmpId = resolvedCmpId;
      deltaSummaries.push(summaryRow);
      fileAddedSummaries++;
      fileAddedSrcSeqs += summaryRow.srcSeqs.length;
      deltaSrcSeqs += summaryRow.srcSeqs.length;
    }
    const totalFileWords = (prev ? Number(prev.words || 0) : 0) + parsed.words.length;
    const totalFileSummaries = (prev ? Number(prev.summaries || 0) : 0) + fileAddedSummaries;
    const totalFileSrcSeqs = (prev ? Number(prev.srcSeqs || 0) : 0) + fileAddedSrcSeqs;
    nextTailFiles[posixFile] = {
      key,
      lastSeq: parsed.maxSeq,
      words: totalFileWords,
      summaries: totalFileSummaries,
      srcSeqs: totalFileSrcSeqs,
    };
    if (parsed.maxSeq > globalMaxSeq) globalMaxSeq = parsed.maxSeq;
  }

  if ((!deltaWords.length && !deltaSummaries.length) || (!useAppend && !deltaWords.length)) {
    if (fullRebuild && !deltaWords.length) {
      return {
        ok: false, code: 'ZERO_ROWS', wrote: false, generation: prior.exists ? prior.generation : null,
        sourcePath: sourcePathPosix, namespace: 'v4log',
        message: 'no indexable words found during full rebuild',
        recoveryAttempted: Boolean(o._recoveryRetry),
        ms: Date.now() - startedAt,
      };
    }
    return {
      ok: true, code: 'UNCHANGED', wrote: false, generation: prior.exists ? prior.generation : null,
      sourcePath: sourcePathPosix, namespace: 'v4log',
      counts: null, tail: { skippedUnchanged: files.length, appended: 0, words: 0, summaries: 0 },
      ms: Date.now() - startedAt,
    };
  }

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v4-sync-'));
  let appendMismatchErr = null;
  try {
    const wordsPath = path.join(tmpDir, 'words.jsonl');
    const summariesPath = path.join(tmpDir, 'summaries.jsonl');
    const deltaWordsPath = path.join(tmpDir, 'new-words.jsonl');
    const deltaSummariesPath = path.join(tmpDir, 'new-summaries.jsonl');
    const manifestPath = path.join(tmpDir, 'manifest.json');

    const wordsLinesText = deltaWords.length > 0 ? deltaWords.map((w) => JSON.stringify(w)).join('\n') + '\n' : '';
    const summariesLinesText = deltaSummaries.length > 0 ? deltaSummaries.map((s) => JSON.stringify(s)).join('\n') + '\n' : '';
    fs.writeFileSync(wordsPath, wordsLinesText || '\n', 'utf8');
    fs.writeFileSync(deltaWordsPath, wordsLinesText, 'utf8');
    fs.writeFileSync(summariesPath, summariesLinesText || '\n', 'utf8');
    fs.writeFileSync(deltaSummariesPath, summariesLinesText, 'utf8');

    const totalWords = (useAppend ? prevTotalWords : 0) + deltaWords.length;
    const totalSummaries = (useAppend ? prevTotalSummaries : 0) + deltaSummaries.length;
    const totalSrcSeqs = (useAppend ? prevTotalSrcSeqs : 0) + deltaSrcSeqs;
    const nextGeneration = prior.exists ? prior.generation + 1 : 1;
    const wordsSha = sha256File(wordsPath);
    const wordsBytes = fs.statSync(wordsPath).size;
    const sumSha = sha256File(summariesPath);
    const sumBytes = fs.statSync(summariesPath).size;

    const manifest = {
      echoIndexVersion: ECHO_INDEX_VERSION,
      sourcePath: sourcePathPosix,
      namespace: 'v4log',
      generation: nextGeneration,
      builtAt: new Date().toISOString(),
      cursor: {
        seq: globalMaxSeq,
        tail: {
          version: SESSION_TAIL_VERSION,
          files: nextTailFiles,
        },
      },
      words: {
        path: 'words.jsonl',
        sha256: wordsSha,
        bytes: wordsBytes,
        rows: totalWords,
      },
      summaries: {
        path: 'summaries.jsonl',
        sha256: sumSha,
        bytes: sumBytes,
        rows: totalSummaries,
      },
      counts: {
        words: totalWords,
        summaries: totalSummaries,
        srcSeqs: totalSrcSeqs,
        excludedReasoning: 0,
        ...(useAppend ? { newWords: deltaWords.length, newSummaries: deltaSummaries.length } : {}),
      },
    };

    fs.writeFileSync(manifestPath, JSON.stringify(manifest, null, 2), 'utf8');
    const manifestSha = sha256File(manifestPath);

    const importArgs = [
      '--manifest', manifestPath,
      '--sha256', manifestSha,
      '--generation', String(nextGeneration),
      '--db', dbPath,
      '--json',
    ];
    if (useAppend) {
      importArgs.push('--append', '--delta-words', deltaWordsPath, '--delta-summaries', deltaSummariesPath);
    }

    let receipt;
    try {
      receipt = runImport(importArgs);
    } catch (err) {
      if (useAppend && isAppendMismatchError(err) && !o._recoveryRetry) {
        appendMismatchErr = err;
      } else {
        throw err;
      }
    }

    if (!appendMismatchErr) {
      return {
        ok: true,
        code: receipt.code || 'IMPORTED',
        wrote: receipt.wrote !== false,
        mode: o._recoveryRetry ? 'full-recovery' : (useAppend ? 'append' : 'full'),
        recovered: Boolean(o._recoveryRetry),
        recoveryReason: o._recoveryReason || null,
        generation: receipt.generation,
        sourcePath: sourcePathPosix,
        namespace: 'v4log',
        echoSourceId: receipt.source?.echoSourceId || null,
        counts: {
          words: totalWords,
          newWords: deltaWords.length,
          summaries: totalSummaries,
          newSummaries: deltaSummaries.length,
          srcSeqs: totalSrcSeqs,
        },
        tail: {
          skippedUnchanged,
          appended: changedFiles,
          words: deltaWords.length,
          summaries: deltaSummaries.length,
        },
        ms: Date.now() - startedAt,
      };
    }
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
  }

  // ★ 兜底自愈：针对历史旧版本已产生库内/游标偏差触发 APPEND_COUNT_MISMATCH 的情况，
  //   安全降级为该单源一次干净全量重导（_recoveryRetry 防止任何无限递归）。
  try {
    return runV4EchoSync({ ...o, fullRebuild: true, _recoveryRetry: true,
      _recoveryReason: appendMismatchErr?.code || 'APPEND_COUNT_MISMATCH' });
  } catch (error) {
    error.recoveryAttempted = true;
    throw error;
  }
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  const args = parseArgs(process.argv.slice(2));
  try {
    const res = runV4EchoSync(args);
    if (args.json) console.log(JSON.stringify(res));
    else console.log(`[echo-v4-sync] ${res.code} words=${res.tail?.words || 0} ms=${res.ms}`);
    process.exit(res.ok ? 0 : 1);
  } catch (e) {
    const errObj = { ok: false, code: e?.code || 'E_UNEXPECTED', message: e?.message || String(e), recoveryAttempted: e?.recoveryAttempted === true };
    if (args.json) console.log(JSON.stringify(errObj));
    else console.error('[echo-v4-sync]', errObj.message);
    process.exit(1);
  }
}
