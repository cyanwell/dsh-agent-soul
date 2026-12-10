#!/usr/bin/env node
// tools/echo-window-vectorize.mjs —— 句子级窗口向量（第二套）。
//
// ★ 护栏：写生产库要 --yes-production（记忆里那条「测量脚本必须先拒绝写生产路径」）。
// ★ 注入块默认跳过（实测占 90.5% 字符，建它们的窗口 = 烧算力造噪声）。
//   --include-injected 可显式收录。
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { openMetaStore } from '../src/db/index.mjs';
import { registerEchoVectorModel } from '../src/db/echo-vectors.mjs';
import { windowsOf, isInjectedText, windowIncrementalCompletion, putWindowVectors, readWindowVectorState, beginWindowRebuild, clearWindowVectors, finishWindowRebuild } from '../src/db/echo-windows.mjs';
import { openVectorsStoreForMetaDb } from '../src/db/vectors-store.mjs';
import { createBgeEmbedder, buildModelFingerprint, DEFAULT_MODEL_DIR } from './echo-embed.mjs';
import { acquireEchoWindowLock, releaseEchoWindowLock, verifyEchoWindowLock } from '../src/organs/echo-window-vectorize-lock.mjs';

const sha256 = (s) => crypto.createHash('sha256').update(s).digest('hex');
const args = process.argv.slice(2);
const getArg = (name, dflt) => { const i = args.indexOf(name); return i < 0 ? dflt : args[i + 1]; };
// 2026-11-27 fix: the old default '<RepoRoot>/data/meta.sqlite' is a DEAD path —
// that DB was archived on 2026-11-26 and the library moved to 00-记忆库. Worse, the old
// guard compared against the same dead literal, so it protected nothing: a run without
// --db silently created an empty DB next to the archive (this actually happened).
// Now the default and the production guard both come from config, so they cannot drift.
// 2026-11-27 fix: `new URL(import.meta.url).pathname` keeps percent-escapes. For
// this install path ("deepseek harness/agent soul") that turns every space into
// %20, so every candidate config.json 'did not exist' and the script refused to
// run at all. fileURLToPath decodes properly. Verified: pathname keeps %20.
const SELF_DIR = path.dirname(fileURLToPath(import.meta.url));
// Candidate configs, most-specific first. The source checkout's config.json has NO
// memory section (verified 2026-11-27), so resolving through it lands on
// <source>/data/meta.sqlite — a DB that was archived on 2026-11-26. That is exactly
// how a run without --db created an empty library next to the archive. So: only a
// config that actually declares memory.libraryDir counts; otherwise refuse.
function prodDbPath() {
  const override = String(process.env.AGENT_SOUL_META_DB || '').trim();
  if (override) return path.resolve(override);
  const candidates = [
    path.join(SELF_DIR, '..', 'config.json'),        // source checkout / install root
    path.join(SELF_DIR, '..', '..', 'config.json'),  // app/<version>/tools -> install root
    path.join(SELF_DIR, '..', '..', '..', 'config.json'),
  ];
  for (const cfgPath of candidates) {
    let c;
    try { c = JSON.parse(fs.readFileSync(cfgPath, 'utf8')); } catch { continue; }
    const m = c.memory || {};
    if (m.libraryDir) return path.resolve(m.libraryDir, m.indexFile || 'meta.sqlite');
  }
  return null;
}
const PROD = prodDbPath();
const DB = getArg('--db', PROD || '');
if (!DB) { console.error('REFUSE: cannot resolve a database path (no --db and config has none)'); process.exit(3); }
const isProd = PROD ? path.resolve(DB) === PROD : /data\\meta\.sqlite$/.test(DB);
if (isProd && !args.includes('--yes-production')) { console.error('REFUSE: 写生产库必须显式传 --yes-production'); process.exit(3); }
const inheritedNonce = String(process.env.AGENT_SOUL_ECHO_WINDOW_LOCK_NONCE || '');
const inheritedOwnerPid = Number(process.env.AGENT_SOUL_ECHO_WINDOW_LOCK_OWNER_PID || 0);
if (inheritedNonce || inheritedOwnerPid) {
  const inherited = verifyEchoWindowLock(DB, inheritedNonce, inheritedOwnerPid);
  if (!inherited.ok) {
    console.error(JSON.stringify({ ok: false, code: 'WINDOW_VECTORIZE_LOCK_INVALID', error: inherited.reason }));
    process.exit(4);
  }
} else {
  const ownLock = acquireEchoWindowLock(DB);
  if (!ownLock.ok) {
    console.log(JSON.stringify({ ok: true, code: 'WINDOW_VECTORIZE_LOCKED', skipped: 'busy' }));
    process.exit(0);
  }
  process.once('exit', () => { releaseEchoWindowLock(ownLock); });
}
const includeInjected = args.includes('--include-injected');
// ★ 2026-11-18：去重默认开。实测 211,640 个窗口里只有 130,441 个唯一文本（重复 38.37%），
//   ★ 这行原先写的是「211,643 / 47.58%」—— 那是按**修 bug 之前**的 windowsOf 算的：
//     旧实现会把纯空白切成窗口，多出 3 个假窗口；而 47.58% 是把
//     1-130441/211643 与另一个分母混算的结果。修完空白过滤后正确数是
//     211,640 个窗口、重复率 38.37%。写在这里免得以后又对不上。
//   而这些重复**不是**注入块漏网（那已被 isInjectedText 剔掉），是同一段话在多个会话里反复出现 ——
//   比如同一份 MEMORY.md 被每个会话的 system prompt 各带一遍。同一文本 → 同一向量，不必重算。
//   --no-dedup 只用于验证「去重前后向量是否一致」，正常跑不要关。
const dedup = !args.includes('--no-dedup');
const targetChars = Number(getArg('--target-chars', 192));
const maxChars = Number(getArg('--max-chars', 512));
// 调试用：只处理前 N 个词就停（0 = 跑全量）。先验逻辑再上全量。
const maxWords = Number(getArg('--max-words', 0)) || 0;
// ★★★ 2026-11-27：--incremental = 给实时增量链用的模式。
//   与手工重建的区别三条：
//     1 隐含 --resume：从已覆盖的 MAX(word_ord) 往后接，绝不重扫历史
//     2 隐含 --no-clear：增量只追加，不删已有窗口（删了就是重建）
//     3 批次有上限（--max-words 由调用方给），单轮不许把常驻循环拖住
const incremental = args.includes('--incremental');
const doClear = !args.includes('--no-clear') && !incremental;
// ★ 2026-11-18：--resume = 从已完成的 MAX(word_ord) 续跑，不重扫前面的词。
//   原来只能从头扫（靠 upsert 覆盖），6,268 个已完成词白算一遍。
const resume = args.includes('--resume') || incremental;

// 2026-11-27 fix: this used to be <self>/../models. In an installed tree that is
// app/<version>/models — which does NOT exist (the pack ships models at <root>/models,
// shared across versions). So the installed window vectorizer could never load the
// model: it worked from the source checkout only, and nobody would notice until the
// realtime stage silently failed. echo-embed already solved exactly this (three
// candidates + expected error text); reuse it rather than re-deriving the path.
const modelDir = DEFAULT_MODEL_DIR;
// 2026-11-27 perf: the fingerprint hashes a 24 MB ONNX file on every call.
// The realtime loop runs every 120s, so it re-hashed the same bytes 720 times
// a day for a value that only changes when the model files change.
// Cache it keyed by (rel, size, mtimeMs) of the three inputs. A stale cache is
// impossible to misread: any file change changes the key and forces a recompute.
const fpCacheFile = path.join(modelDir, '.window-fingerprint-cache.json');
const fpInputs = ['onnx/model_quantized.onnx', 'tokenizer.json', 'config.json'].map((rel) => {
  const st = fs.statSync(path.join(modelDir, rel));
  return rel + ':' + st.size + ':' + st.mtimeMs;
}).join('|');
let fp = null;
try {
  const cached = JSON.parse(fs.readFileSync(fpCacheFile, 'utf8'));
  if (cached && cached.inputs === fpInputs && cached.fp && cached.transformersVersion === '4.3.2') {
    fp = cached.fp;
    console.log('fingerprint: cache hit (skipped 24MB rehash)');
  }
} catch { /* no cache yet or unreadable: fall through and compute */ }
if (!fp) {
  fp = buildModelFingerprint({
    modelDir,
    modelBytes: fs.readFileSync(path.join(modelDir, 'onnx', 'model_quantized.onnx')),
    tokenizerBytes: fs.readFileSync(path.join(modelDir, 'tokenizer.json')),
    configBytes: fs.readFileSync(path.join(modelDir, 'config.json')),
    transformersVersion: '4.3.2',
  });
  try {
    fs.writeFileSync(fpCacheFile, JSON.stringify({ inputs: fpInputs, transformersVersion: '4.3.2', fp }), 'utf8');
    console.log('fingerprint: computed and cached');
  } catch { /* cache is an optimisation, never a requirement */ }
}
const spec = {
  modelId: fp.modelId, revision: fp.modelRevision, modelSha256: fp.modelSha256,
  tokenizerSpec: JSON.stringify({ sha256: fp.tokenizerSha256, configSha256: fp.configSha256 }),
  preprocessSpec: JSON.stringify({ queryPrefix: fp.queryPrefix, documentPrefix: fp.documentPrefix, maxInputChars: fp.maxInputChars, truncation: fp.truncation, granularity: 'sentence-window', targetChars, maxChars, includeInjected }),
  poolingSpec: JSON.stringify({ pooling: fp.pooling, dtype: fp.dtype }),
  normalize: fp.normalized, dimension: fp.dimension, maxSeqLength: fp.maxInputChars,
};

const store = openMetaStore({ path: DB, mode: 'readwrite' });
store.migrate();
const db = store.db;
const vecStore = openVectorsStoreForMetaDb(db, { readOnly: false });
const vecDb = vecStore ? vecStore.db : db;
const vecOpts = vecStore ? { vectorDb: vecDb } : {};
const closeAllStores = () => {
  try { if (vecStore) vecStore.close(); } catch {}
  try { store.close(); } catch {}
};
const reg = registerEchoVectorModel(db, spec, vecOpts);
console.log('windowModelKey=' + reg.modelKey + ' store=' + (vecStore ? 'vectors.sqlite' : 'meta.sqlite'));

const srcRow = db.prepare('SELECT echo_source_id, words_count FROM echo_index_sources').get();
const sid = srcRow.echo_source_id;
const windowState = readWindowVectorState(db, sid, reg.modelKey, vecOpts);
let resumeRebuild = windowState.rebuilding;
let rebuildMarkerStarted = resumeRebuild;
// Incremental no-op / interrupted-tail recovery, shared with the SQL injection classifier.
if (incremental) {
  const completion = windowIncrementalCompletion(db, sid, reg.modelKey, { includeInjected, targetChars, maxChars, ...vecOpts });
  if (completion.complete) {
    if (resumeRebuild) finishWindowRebuild(db, sid, reg.modelKey, vecOpts);
    console.log(JSON.stringify({ ms: 0, incremental: true, skipped: 'up-to-date', store: vecStore ? 'vectors.sqlite' : 'meta.sqlite', repairedInterruptedRebuild: resumeRebuild, lastVectorized: completion.lastVectorized, head: completion.head, windowsWritten: 0 }));
    closeAllStores();
    process.exit(0);
  }
  if (completion.pendingWordOrd !== null && completion.pendingWordOrd <= completion.lastVectorized) {
    // The last vectorized word has a partial set: mark and repair that word atomically.
    const repairWordOrd = completion.pendingWordOrd;
    beginWindowRebuild(db, sid, reg.modelKey, vecOpts);
    resumeRebuild = true; rebuildMarkerStarted = true;
    vecDb.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord=?').run(sid, reg.modelKey, repairWordOrd);
    console.log('incremental: repairing incomplete wordOrd=' + repairWordOrd);
  }
}
const emb = await createBgeEmbedder({ expectedModelFingerprint: fp });
console.log('device=' + emb.device());

const WINDOW_MODEL_KEY = reg.modelKey;
// 文本 sha256 → 向量。命中就复用，跳过 embed。
// ★ 存的是 Float32Array 本体，不是 blob —— putWindowVectors 内部才做序列化。
//   130441 个 × 512 × 4B ≈ 267 MB 常驻；本机内存够。
const vecCache = dedup ? new Map() : null;
const have = vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).n;
console.log('existingWindows=' + have);
// ★ 开跑前清空本 (source, model) 的旧窗口 —— 重跑就是要完整重建。
//   原来靠「第一批 mode:'replace'」来清，但若第一批词恰好全是被跳过的注入块，旧数据就永远不清。
// ★★ 2026-11-18 03:22 修：--resume 与 --clear 互相拆台。
//   原来的顺序是「先 DELETE 全部，再读 MAX(word_ord) 当游标」——
//   删完必然读到 -1，于是 resume 等于摆设，每次都从第一个词重算。
//   实测代价：已经跑完的 20,590 条窗口被清掉重来（GPU 上约 15 分钟，CPU 上是几小时）。
//   改法：resume 时**不清**，让 MAX(word_ord) 真的成为断点；只有明确要重建才清。
if (resume && have > 0) {
  console.log('resume mode: keep ' + have + ' existing windows, do NOT clear');
} else if (doClear) {
  const cleared = clearWindowVectors(db, sid, WINDOW_MODEL_KEY, vecOpts);
  rebuildMarkerStarted = true;
  console.log('cleared ' + cleared + ' stale windows; full rebuild revision started');
}

let done = 0, skippedInjected = 0, windowsWritten = 0, embedCalls = 0, cacheHits = 0;
const t0 = Date.now();
const CHUNK = 24;   // 每批窗口数（窗口是短文本，CPU 实测 2.4ms/条）
const WORDSCAN = 200;
let cursor = -1;
if (resume) {
  if (resumeRebuild) {
    const completion = windowIncrementalCompletion(db, sid, WINDOW_MODEL_KEY, { includeInjected, targetChars, maxChars, ...vecOpts });
    if (completion.pendingWordOrd !== null && completion.pendingWordOrd <= completion.lastVectorized) {
      const repairWordOrd = completion.pendingWordOrd;
      vecDb.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord=?').run(sid, WINDOW_MODEL_KEY, repairWordOrd);
      cursor = repairWordOrd - 1;
      console.log('resume: removed incomplete word_ord=' + repairWordOrd + '; restart from word_ord > ' + cursor);
    } else {
      cursor = completion.lastVectorized;
      if (cursor >= 0) console.log('resume from word_ord > ' + cursor + ' after tail integrity check');
    }
  } else {
    const m = vecDb.prepare('SELECT COALESCE(MAX(word_ord), -1) AS v FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).v;
    if (Number(m) >= 0) { cursor = Number(m); console.log('resume from word_ord > ' + cursor); }
  }
}
for (;;) {
  if (maxWords && done >= maxWords) break;
  const words = db.prepare('SELECT word_ord, content_hash, text FROM echo_words WHERE echo_source_id=? AND word_ord > ? ORDER BY word_ord LIMIT ?').all(sid, cursor, maxWords ? Math.min(WORDSCAN, maxWords - done) : WORDSCAN);
  if (!words.length) break;
  const pending = [];
  for (const w of words) {
    if (!includeInjected && isInjectedText(w.text)) { skippedInjected += 1; continue; }
    const wins = windowsOf(w.text, { targetChars, maxChars });
    // ★ 防御：上游理论上已经丢掉空白窗口，这里再兜一层 —— 一个空字符串就能整批炸掉，
    //   而那时已经跑了几千个词（实测跑到 words=16000 才撞上）。
    for (const win of wins) { if (!String(win.text).trim()) continue; pending.push({ wordOrd: w.word_ord, contentHash: w.content_hash, win, textSha: sha256(win.text) }); }
  }
  for (let i = 0; i < pending.length; i += CHUNK) {
    const batch = pending.slice(i, i + CHUNK);
    // ★ 去重的落点：同一段文本在 N 个位置出现，embedding 只算一次。
    //   位置（wordOrd/windowOrd/char 区间）每个仍各存一份 —— 检索要能回到每一处原文。
    const miss = vecCache ? batch.filter((b) => !vecCache.has(b.textSha)) : batch;
    if (vecCache) cacheHits += batch.length - miss.length;
    if (miss.length) {
      const vecs = await emb.embedDocuments(miss.map((b) => b.win.text));
      embedCalls += miss.length;
      if (vecCache) miss.forEach((b, k) => vecCache.set(b.textSha, vecs[k].vector));
      else miss.forEach((b, k) => { b.vec = vecs[k].vector; });
    }
    const rows = batch.map((b) => ({ wordOrd: b.wordOrd, windowOrd: b.win.index, charStart: b.win.start, charEnd: b.win.end, text: b.win.text, sourceContentHash: b.contentHash, vector: vecCache ? vecCache.get(b.textSha) : b.vec }));
    // 先按 (source, model) 清空一次，之后按词 upsert（避免每个词都全量删）
    putWindowVectors(db, sid, WINDOW_MODEL_KEY, fp.dimension, rows, { mode: 'upsert', ...vecOpts });
    windowsWritten += rows.length;
  }
  done += words.length;
  cursor = words[words.length - 1].word_ord;
  if (done % 2000 === 0 || done === words.length) {
    const el = (Date.now() - t0) / 1000;
    console.log('  words=' + done + '  windows=' + windowsWritten + '  skippedInjected=' + skippedInjected + '  ' + el.toFixed(0) + 's');
  }
}
const total = vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).n;
const hasRemainingWords = Boolean(db.prepare('SELECT 1 FROM echo_words WHERE echo_source_id=? AND word_ord>? LIMIT 1').get(sid, cursor));
const fullPassComplete = !hasRemainingWords;
let rebuildFinished = false;
if (rebuildMarkerStarted && fullPassComplete) {
  finishWindowRebuild(db, sid, WINDOW_MODEL_KEY, vecOpts);
  rebuildFinished = true;
} else if (rebuildMarkerStarted && !fullPassComplete) {
  console.log('rebuild remains fail-closed: words still remain; rerun --incremental to resume');
}
console.log(JSON.stringify({ ms: Date.now() - t0, store: vecStore ? 'vectors.sqlite' : 'meta.sqlite', wordsScanned: done, skippedInjected, windowsWritten, inDb: total, includeInjected, dedup, embedCalls, cacheHits, uniqueCached: vecCache ? vecCache.size : null, rebuildFinished, rebuilding: !rebuildFinished && rebuildMarkerStarted }));
closeAllStores();