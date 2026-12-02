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
  const out = { db: null, sessionsRoot: null, prefix: 'agy-', json: false, sourcePath: null };
  for (let i = 0; i < argv.length; i++) {
    const a = String(argv[i]);
    if (a === '--db' && argv[i + 1]) out.db = String(argv[++i]);
    else if (a === '--sessions-root' && argv[i + 1]) out.sessionsRoot = String(argv[++i]);
    else if (a === '--prefix' && argv[i + 1]) out.prefix = String(argv[++i]);
    else if (a === '--source-path' && argv[i + 1]) out.sourcePath = String(argv[++i]);
    else if (a === '--json') out.json = true;
  }
  return out;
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

function readNewFramesFromFile(file, sid, sinceSeq) {
  const raw = fs.readFileSync(file, 'utf8');
  const words = [];
  let maxSeq = sinceSeq;
  for (const line of raw.split('\n')) {
    const s = line.trim();
    if (!s) continue;
    let frame;
    try { frame = JSON.parse(s); } catch { continue; }
    if (!frame || frame.type === 'session') continue;
    const seq = Number(frame.seq);
    if (!Number.isInteger(seq) || seq < 0 || seq <= sinceSeq) continue;
    if (seq > maxSeq) maxSeq = seq;

    const rawText = String(frame.text != null ? frame.text : extractText(frame) || '').trim();
    if (!rawText) continue;

    const rk = ROLE_KIND_MAP[frame.type] || { role: 'tool', kind: String(frame.type || 'event') };
    const fullLen = charLen(rawText);
    const MAX_LEN = 16000;
    const truncated = fullLen > MAX_LEN;
    const text = truncated ? Array.from(rawText).slice(0, MAX_LEN).join('') : rawText;
    const isoT = (frame.meta && frame.meta.t && !Number.isNaN(Date.parse(frame.meta.t)))
      ? new Date(Date.parse(frame.meta.t)).toISOString()
      : new Date(Number(frame.t) || Date.now()).toISOString();

    words.push({
      t: isoT,
      session: sid,
      ws: null,
      seq,
      turn: (frame.meta && Number.isInteger(frame.meta.stepIndex)) ? frame.meta.stepIndex : null,
      log: toPosix(file),
      role: rk.role,
      kind: rk.kind,
      len: fullLen,
      truncated,
      text,
    });
  }
  return { words, maxSeq };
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
  const cmp = compareToPrior(prior, files);
  if (cmp.unchanged) {
    return {
      ok: true, code: 'UNCHANGED', wrote: false, generation: prior.generation,
      sourcePath: sourcePathPosix, namespace: 'v4log',
      counts: null, tail: { skippedUnchanged: files.length, appended: 0, words: 0 },
      ms: Date.now() - startedAt,
    };
  }

  const prevFiles = (prior.exists && prior.files) || {};
  const nextTailFiles = {};
  const deltaWords = [];
  let prevTotalWords = 0;
  let globalMaxSeq = 0;
  let skippedUnchanged = 0;
  let changedFiles = 0;

  for (const k of Object.keys(prevFiles)) {
    prevTotalWords += Number(prevFiles[k].words || 0);
  }

  for (const f of files) {
    const posixFile = toPosix(f.file);
    const st = fs.statSync(f.file);
    const key = st.mtimeMs + ':' + st.size;
    const prev = prevFiles[posixFile];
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
    const totalFileWords = (prev ? Number(prev.words || 0) : 0) + parsed.words.length;
    nextTailFiles[posixFile] = { key, lastSeq: parsed.maxSeq, words: totalFileWords };
    if (parsed.maxSeq > globalMaxSeq) globalMaxSeq = parsed.maxSeq;
  }

  if (!deltaWords.length) {
    return {
      ok: true, code: 'UNCHANGED', wrote: false, generation: prior.exists ? prior.generation : null,
      sourcePath: sourcePathPosix, namespace: 'v4log',
      counts: null, tail: { skippedUnchanged: files.length, appended: 0, words: 0 },
      ms: Date.now() - startedAt,
    };
  }

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v4-sync-'));
  try {
    const wordsPath = path.join(tmpDir, 'words.jsonl');
    const summariesPath = path.join(tmpDir, 'summaries.jsonl');
    const deltaWordsPath = path.join(tmpDir, 'new-words.jsonl');
    const deltaSummariesPath = path.join(tmpDir, 'new-summaries.jsonl');
    const manifestPath = path.join(tmpDir, 'manifest.json');

    const linesText = deltaWords.map((w) => JSON.stringify(w)).join('\n') + '\n';
    fs.writeFileSync(wordsPath, linesText, 'utf8');
    fs.writeFileSync(deltaWordsPath, linesText, 'utf8');
    fs.writeFileSync(summariesPath, '\n', 'utf8');
    fs.writeFileSync(deltaSummariesPath, '', 'utf8');

    const totalWords = (prior.exists ? prevTotalWords : 0) + deltaWords.length;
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
        rows: 0,
      },
      counts: {
        words: totalWords,
        summaries: 0,
        srcSeqs: 0,
        excludedReasoning: 0,
        ...(prior.exists ? { newWords: deltaWords.length, newSummaries: 0 } : {}),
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
    if (prior.exists) {
      importArgs.push('--append', '--delta-words', deltaWordsPath, '--delta-summaries', deltaSummariesPath);
    }

    const receipt = runImport(importArgs);
    return {
      ok: true,
      code: receipt.code || 'IMPORTED',
      wrote: receipt.wrote !== false,
      generation: receipt.generation,
      sourcePath: sourcePathPosix,
      namespace: 'v4log',
      echoSourceId: receipt.source?.echoSourceId || null,
      counts: { words: totalWords, newWords: deltaWords.length, summaries: 0 },
      tail: { skippedUnchanged, appended: changedFiles, words: deltaWords.length },
      ms: Date.now() - startedAt,
    };
  } finally {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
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
    const errObj = { ok: false, code: e?.code || 'E_UNEXPECTED', message: e?.message || String(e) };
    if (args.json) console.log(JSON.stringify(errObj));
    else console.error('[echo-v4-sync]', errObj.message);
    process.exit(1);
  }
}
