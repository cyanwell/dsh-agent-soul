#!/usr/bin/env node
// tools/echo-window-vectorize.mjs —— 句子级窗口向量（第二套）。
//
// ★ 护栏：写生产库要 --yes-production（记忆里那条「测量脚本必须先拒绝写生产路径」）。
// ★ 注入块默认跳过（实测占 90.5% 字符，建它们的窗口 = 烧算力造噪声）。
//   --include-injected 可显式收录。
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { openMetaStore } from '../src/db/index.mjs';
import { registerEchoVectorModel } from '../src/db/echo-vectors.mjs';
import {
  DEFAULT_WINDOW_TARGET_CHARS,
  DEFAULT_WINDOW_OVERLAP_CHARS,
  DEFAULT_WINDOW_MAX_CHARS,
  windowsOf,
  windowIncrementalCompletion,
  putWindowVectors,
  readWindowVectorState,
  beginWindowRebuild,
  clearWindowVectors,
  finishWindowRebuild,
} from '../src/db/echo-windows.mjs';
import { isInjectedText } from '../src/db/echo-injection-guard.mjs';
import { isToolFrame, indexToolFrames, detectBatchTemplates } from '../src/db/echo-tool-compact.mjs';
import { openVectorsStoreForMetaDb } from '../src/db/vectors-store.mjs';
import * as echoEmbedMod from './echo-embed.mjs';
import { acquireEchoWindowLock, releaseEchoWindowLock, verifyEchoWindowLock } from '../src/organs/echo-window-vectorize-lock.mjs';

const {
  createBgeEmbedder,
  buildModelFingerprint,
  DEFAULT_MODEL_DIR,
  EMBEDDER_PROFILES = null,
  resolveEmbedderModelDir = null,
  buildEmbedderFingerprint = null,
  createEchoEmbedder = null,
} = echoEmbedMod;

const sha256 = (s) => crypto.createHash('sha256').update(s).digest('hex');
const args = process.argv.slice(2);
const getArg = (name, dflt) => {
  const eqPrefix = name + '=';
  for (let i = 0; i < args.length; i += 1) {
    if (args[i] === name) return args[i + 1];
    if (args[i].startsWith(eqPrefix)) return args[i].slice(eqPrefix.length);
  }
  return dflt;
};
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
const includeNonDialogue = includeInjected || args.includes('--include-non-dialogue');
const backfillGaps = args.includes('--backfill-gaps');
// ★ 2026-11-18：去重默认开。实测 211,640 个窗口里只有 130,441 个唯一文本（重复 38.37%），
//   ★ 这行原先写的是「211,643 / 47.58%」—— 那是按**修 bug 之前**的 windowsOf 算的：
//     旧实现会把纯空白切成窗口，多出 3 个假窗口；而 47.58% 是把
//     1-130441/211643 与另一个分母混算的结果。修完空白过滤后正确数是
//     211,640 个窗口、重复率 38.37%。写在这里免得以后又对不上。
//   而这些重复**不是**注入块漏网（那已被 isInjectedText 剔掉），是同一段话在多个会话里反复出现 ——
//   比如同一份 MEMORY.md 被每个会话的 system prompt 各带一遍。同一文本 → 同一向量，不必重算。
//   --no-dedup 只用于验证「去重前后向量是否一致」，正常跑不要关。
const dedup = !args.includes('--no-dedup');
const targetChars = Number(getArg('--target-chars', DEFAULT_WINDOW_TARGET_CHARS));
const overlapChars = Number(getArg('--overlap-chars', DEFAULT_WINDOW_OVERLAP_CHARS));
const maxChars = Number(getArg('--max-chars', DEFAULT_WINDOW_MAX_CHARS));
const skipTools = !args.includes('--include-tools');
// 调试用：只处理前 N 个词就停（0 = 跑全量）。先验逻辑再上全量。
const maxWords = Number(getArg('--max-words', 0)) || 0;
// ★★★ 2026-11-27：--incremental = 给实时增量链用的模式。
//   与手工重建的区别三条：
//     1 隐含 --resume：从已覆盖的 MAX(word_ord) 往后接，绝不重扫历史
//     2 隐含 --no-clear：增量只追加，不删已有窗口（删了就是重建）
//     3 批次有上限（--max-words 由调用方给），单轮不许把常驻循环拖住
const incremental = args.includes('--incremental');
const newestFirst = args.includes('--newest-first');
const tier = String(getArg('--tier', process.env.ECHO_EMBED_TIER || 'bge-small-zh')).trim() || 'bge-small-zh';
const elastic = tier === 'echo-qwen3-elastic';
if (tier !== 'bge-small-zh' && tier !== 'qwen3-0.6b' && !elastic) {
  console.error('REFUSE: unsupported --tier=' + tier + ' (expected bge-small-zh | qwen3-0.6b | echo-qwen3-elastic)');
  process.exit(3);
}
const doClear = !args.includes('--no-clear') && !incremental && !newestFirst && !backfillGaps;
// ★ 2026-11-18：--resume = 从已完成的 MAX(word_ord) 续跑，不重扫前面的词。
//   原来只能从头扫（靠 upsert 覆盖），6,268 个已完成词白算一遍。
const resume = args.includes('--resume') || incremental || backfillGaps;

// 2026-11-27 fix: this used to be <self>/../models. In an installed tree that is
// app/<version>/models — which does NOT exist (the pack ships models at <root>/models,
// shared across versions). So the installed window vectorizer could never load the
// model: it worked from the source checkout only, and nobody would notice until the
// realtime stage silently failed. echo-embed already solved exactly this (three
// candidates + expected error text); reuse it rather than re-deriving the path.
// Check an existing empty index before loading the encoder or opening
// a writable vector store. The production path and lock guards above still
// apply. Re-read sources under the normal path when there is work.
if (fs.existsSync(DB)) {
  const checked=openMetaStore({path:DB,mode:'readonly'});
  let empty=false;
  try {
    if (checked.state.ready) {
      empty=!checked.db.prepare("SELECT 1 FROM echo_index_sources WHERE state='committed' LIMIT 1").get();
    }
  } finally { checked.close(); }
  if (empty) {
    console.log(JSON.stringify({ok:true,ms:0,tier,dimension:null,modelKey:null,
      skipped:'no-committed-sources',sourcesProcessed:0,wordsScanned:0,windowsWritten:0,inDb:0}));
    process.exit(0);
  }
}

const explicitModelDir = getArg('--model-dir', null);
const encoderOptions = {
  tier, modelDir:explicitModelDir, dataDir:process.env.AGENT_SOUL_DATA || null,
  modelsRoot:process.env.ECHO_MODELS_ROOT || null,
  ...(elastic ? {subtier:getArg('--subtier', null),dimension:getArg('--dimension', null)} : {}),
};
const elasticSpec = elastic ? echoEmbedMod.resolveQwenEncoder(encoderOptions) : null;
const modelDir = elastic ? elasticSpec.resolvedDir : tier === 'qwen3-0.6b'
  ? (explicitModelDir || (typeof resolveEmbedderModelDir === 'function'
      ? resolveEmbedderModelDir('qwen3-0.6b', {
          dataDir: process.env.AGENT_SOUL_DATA || null,
          modelsRoot: process.env.ECHO_MODELS_ROOT || null,
        })
      : null))
  : (explicitModelDir || DEFAULT_MODEL_DIR);
if (!modelDir || !fs.existsSync(modelDir)) {
  console.error('MODEL_NOT_INSTALLED: embedder model dir not found for tier=' + tier);
  process.exit(2);
}
const profile = EMBEDDER_PROFILES && EMBEDDER_PROFILES[tier] ? EMBEDDER_PROFILES[tier] : null;
const onnxRel = elastic ? elasticSpec.resolvedOnnxRel : profile ? profile.onnxFile : (tier === 'qwen3-0.6b' ? 'onnx/model_int8.onnx' : 'onnx/model_quantized.onnx');
// 2026-11-27 perf: the fingerprint hashes a 24 MB ONNX file on every call.
// The realtime loop runs every 120s, so it re-hashed the same bytes 720 times
// a day for a value that only changes when the model files change.
// Cache it keyed by (rel, size, mtimeMs) of the three inputs. A stale cache is
// impossible to misread: any file change changes the key and forces a recompute.
function resolveTransformersVersion(candidateDirs) {
  for (const dir of candidateDirs) {
    if (!dir) continue;
    const pkgPath = path.join(dir, 'package.json');
    if (!fs.existsSync(pkgPath)) continue;
    try {
      const req = createRequire(pkgPath);
      const entry = req.resolve('@huggingface/transformers');
      let pkgDir = path.dirname(entry);
      while (path.basename(pkgDir) !== 'transformers') {
        const parent = path.dirname(pkgDir);
        if (parent === pkgDir) break;
        pkgDir = parent;
      }
      const ver = JSON.parse(fs.readFileSync(path.join(pkgDir, 'package.json'), 'utf8')).version;
      if (ver) return String(ver);
    } catch { /* try next */ }
  }
  return 'runtime-unknown';
}
const transformersVersion = resolveTransformersVersion([modelDir, DEFAULT_MODEL_DIR]);
let fp = null;
if (elasticSpec) {
  fp = echoEmbedMod.loadOrComputeEmbedderFingerprint({
    tier, modelDir, transformersVersion, onnxFile: onnxRel,
    dimension: elasticSpec.dimExpected, dtype: elasticSpec.resolvedDtype,
    modelId: elasticSpec.resolvedModelId, queryPrefix: elasticSpec.resolvedQueryPrefix,
    elasticSubtier: elasticSpec.elasticSubtier,
  });
} else {
  const fpCacheFile = path.join(modelDir, tier === 'bge-small-zh' ? '.window-fingerprint-cache.json' : ('.window-fingerprint-cache.' + tier + '.json'));
  const fpInputs = [onnxRel, 'tokenizer.json', 'config.json'].map((rel) => {
    const st = fs.statSync(path.join(modelDir, rel));
    return rel + ':' + st.size + ':' + st.mtimeMs;
  }).join('|');
  try {
    const cached = JSON.parse(fs.readFileSync(fpCacheFile, 'utf8'));
    if (cached && cached.inputs === fpInputs && cached.fp && cached.transformersVersion === transformersVersion && (!cached.tier || cached.tier === tier)) {
      fp = cached.fp;
      console.log('fingerprint: cache hit (skipped model rehash) tier=' + tier + ' tf=' + transformersVersion);
    }
  } catch { /* no cache yet or unreadable: fall through and compute */ }
  if (!fp) {
    const fpArgs = {
      tier,
      modelDir,
      modelBytes: fs.readFileSync(path.join(modelDir, onnxRel)),
      tokenizerBytes: fs.readFileSync(path.join(modelDir, 'tokenizer.json')),
      configBytes: fs.readFileSync(path.join(modelDir, 'config.json')),
      transformersVersion,
    };
    fp = (tier === 'qwen3-0.6b' && typeof buildEmbedderFingerprint === 'function')
      ? buildEmbedderFingerprint(fpArgs)
      : buildModelFingerprint(fpArgs);
    try {
      fs.writeFileSync(fpCacheFile, JSON.stringify({ tier, inputs: fpInputs, transformersVersion, fp }), 'utf8');
      console.log('fingerprint: computed and cached tier=' + tier + ' tf=' + transformersVersion);
    } catch { /* cache is an optimisation, never a requirement */ }
  }
}
const spec = {
  modelId: fp.modelId, revision: fp.modelRevision, modelSha256: fp.modelSha256,
  tokenizerSpec: JSON.stringify({ sha256: fp.tokenizerSha256, configSha256: fp.configSha256 }),
  preprocessSpec: JSON.stringify({ queryPrefix: fp.queryPrefix, documentPrefix: fp.documentPrefix, maxInputChars: fp.maxInputChars, truncation: fp.truncation, granularity: 'sentence-window', targetChars, overlapChars, maxChars, includeInjected, pureBody: tier === 'bge-small-zh' }),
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
console.log('windowModelKey=' + reg.modelKey + ' tier=' + tier + ' dim=' + fp.dimension + ' store=' + (vecStore ? 'vectors.sqlite' : 'meta.sqlite'));

// v4.2.9：检测 content_class 列并按源窗口覆盖率升序排列（优先覆盖率最低的源，防高 generation 大源独占饿死 ab/dsh）
const hasContentClassCol = (() => {
  try {
    return db.prepare('PRAGMA table_info(echo_words)').all().some((c) => c.name === 'content_class');
  } catch {
    return false;
  }
})();
const wordSelectCols = hasContentClassCol
  ? 'word_ord, session, seq, t, role, kind, content_class, content_hash, text'
  : 'word_ord, session, seq, t, role, kind, content_hash, text';

const rawCommittedSources = db
  .prepare("SELECT echo_source_id, namespace, generation, words_count FROM echo_index_sources WHERE state='committed' ORDER BY generation DESC, echo_source_id ASC")
  .all();
if (!rawCommittedSources || rawCommittedSources.length === 0) {
  console.log(JSON.stringify({
    ok: true,
    ms: 0,
    tier,
    dimension: fp.dimension,
    modelKey: reg.modelKey,
    skipped: 'no-committed-sources',
    sourcesProcessed: 0,
    wordsScanned: 0,
    windowsWritten: 0,
    inDb: 0,
  }));
  closeAllStores();
  process.exit(0);
}

const committedSources = rawCommittedSources.map((srcRow) => {
  const sid = srcRow.echo_source_id;
  const covRow = vecDb
    .prepare('SELECT COUNT(DISTINCT word_ord) AS covered, MIN(word_ord) AS min_ord, MAX(word_ord) AS max_ord FROM echo_word_windows WHERE echo_source_id=? AND model_key=?')
    .get(sid, reg.modelKey);
  const coveredWords = Number(covRow && covRow.covered) || 0;
  const totalWords = Math.max(1, Number(srcRow.words_count) || 0);
  const minCoveredWordOrd = covRow && covRow.min_ord != null ? Number(covRow.min_ord) : null;
  const maxCoveredWordOrd = covRow && covRow.max_ord != null ? Number(covRow.max_ord) : -1;
  return {
    ...srcRow,
    coveredWords,
    coverageRatio: coveredWords / totalWords,
    minCoveredWordOrd,
    maxCoveredWordOrd,
  };
}).sort((a, b) => (
  (a.coverageRatio - b.coverageRatio)
  || (Number(b.generation || 0) - Number(a.generation || 0))
  || String(a.echo_source_id).localeCompare(String(b.echo_source_id))
));

const WINDOW_MODEL_KEY = reg.modelKey;
const vecCache = dedup ? new Map() : null;
let emb = null;
const ensureEmbedder = async () => {
  if (!emb) {
    emb = (tier !== 'bge-small-zh' && typeof createEchoEmbedder === 'function')
      ? await createEchoEmbedder({ ...encoderOptions, modelDir: elastic ? explicitModelDir : modelDir, expectedModelFingerprint:fp })
      : await createBgeEmbedder({ modelDir, expectedModelFingerprint:fp });
    console.log('device=' + emb.device());
  }
  return emb;
};

let totalDone = 0;
let totalSkippedInjected = 0;
let totalSkippedNonDialogue = 0;
let totalSkippedTools = 0;
let totalToolSymbolsIndexed = 0;
let totalSkippedExisting = 0;
let totalWindowsWritten = 0;
let totalEmbedCalls = 0;
let totalCacheHits = 0;
let totalInDb = 0;
let anyRebuildStarted = false;
let allRebuildsFinished = true;
const perSourceSummary = [];
const t0 = Date.now();
const CHUNK = 24;
const WORDSCAN = 200;

for (let srcIdx = 0; srcIdx < committedSources.length; srcIdx += 1) {
  const srcRow = committedSources[srcIdx];
  const sid = srcRow.echo_source_id;
  const ns = srcRow.namespace || 'log';
  const remainingSources = committedSources.length - srcIdx;
  const remainingGlobalBudget = maxWords ? Math.max(0, maxWords - totalDone) : 0;
  if (maxWords && remainingGlobalBudget <= 0) {
    const existingCnt = vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).n;
    totalInDb += Number(existingCnt) || 0;
    perSourceSummary.push({ sid, skipped: 'quota-exhausted', coverageRatio: Number(srcRow.coverageRatio.toFixed(4)), inDb: Number(existingCnt) || 0, windowsWritten: 0 });
    continue;
  }
  // 按源轮转配额：优先覆盖率最低的源，每源分配 ceil(remainingGlobalBudget / remainingSources)，未用完余额滚动给后续源
  const sourceMaxWords = maxWords ? Math.max(1, Math.ceil(remainingGlobalBudget / remainingSources)) : 0;

  const windowState = readWindowVectorState(db, sid, WINDOW_MODEL_KEY, vecOpts);
  const existingWindowCount = Number(vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).n) || 0;
  let resumeRebuild = windowState.rebuilding;
  let rebuildMarkerStarted = !incremental && resumeRebuild;
  let staleRebuildToRecover = incremental && !doClear && resumeRebuild && existingWindowCount > 0;
  let didRecoverStaleRebuild = false;
  let incrementalRepairOrd = null;
  let incrementalRepairCursor = null;

  const hasLeadingGap = backfillGaps && srcRow.minCoveredWordOrd !== null && srcRow.minCoveredWordOrd > 0;

  if (incremental && !newestFirst && !hasLeadingGap) {
    const completion = windowIncrementalCompletion(db, sid, WINDOW_MODEL_KEY, { includeInjected, targetChars, overlapChars, maxChars, ...vecOpts });
    if (completion.complete) {
      if (resumeRebuild) {
        finishWindowRebuild(db, sid, WINDOW_MODEL_KEY, vecOpts);
        console.log('incremental: recovered and cleared stale rebuilding=1 (up-to-date) sid=' + sid);
      }
      const existingCnt = existingWindowCount;
      totalInDb += existingCnt;
      perSourceSummary.push({ sid, skipped: 'up-to-date', coverageRatio: Number(srcRow.coverageRatio.toFixed(4)), minCoveredWordOrd: srcRow.minCoveredWordOrd, inDb: existingCnt, windowsWritten: 0, staleRebuildRecovered: resumeRebuild });
      continue;
    }
    if (completion.pendingWordOrd !== null && completion.pendingWordOrd <= completion.lastVectorized) {
      // 增量单尾词修复绝不调用 beginWindowRebuild()，避免将活跃源死锁在 fail-closed rebuilding=1
      const repairWordOrd = completion.pendingWordOrd;
      incrementalRepairOrd = repairWordOrd;
      incrementalRepairCursor = repairWordOrd - 1;
      vecDb.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord=?').run(sid, WINDOW_MODEL_KEY, repairWordOrd);
      console.log('incremental: repairing incomplete wordOrd=' + repairWordOrd + ' without rebuilding=1 lock sid=' + sid);
    } else if (staleRebuildToRecover) {
      // 已有窗口尾部完整，立即安全清除遗留的 rebuilding=1 脏标记
      finishWindowRebuild(db, sid, WINDOW_MODEL_KEY, vecOpts);
      staleRebuildToRecover = false;
      didRecoverStaleRebuild = true;
      resumeRebuild = false;
      console.log('incremental: cleared stale rebuilding=1 after intact tail check sid=' + sid);
    }
  }

  const have = vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).n;
  console.log('source=' + sid + ' existingWindows=' + have + ' coverage=' + (srcRow.coverageRatio * 100).toFixed(1) + '%' + (sourceMaxWords ? ' quota=' + sourceMaxWords : ''));
  if (resume && have > 0) {
    console.log('resume mode: keep ' + have + ' existing windows, do NOT clear');
  } else if (doClear) {
    const cleared = clearWindowVectors(db, sid, WINDOW_MODEL_KEY, vecOpts);
    rebuildMarkerStarted = true;
    console.log('cleared ' + cleared + ' stale windows; full rebuild revision started');
  }
  if (incremental && !doClear && windowState.rebuilding && existingWindowCount === 0) {
    // 真正被 full rebuild 清空到 0 窗口的源保持 fail-closed，直到 fullPassComplete
    rebuildMarkerStarted = true;
  }
  if (rebuildMarkerStarted) anyRebuildStarted = true;

  let done = 0, skippedInjected = 0, skippedNonDialogue = 0, skippedTools = 0, skippedExisting = 0, windowsWritten = 0;
  let cursor = -1;
  let upperBoundWordOrd = null;
  let descCursor = Number.MAX_SAFE_INTEGER;
  if (hasLeadingGap) {
    // --backfill-gaps：先补齐 [0 .. minCoveredWordOrd - 1] 历史空洞
    cursor = -1;
    upperBoundWordOrd = srcRow.minCoveredWordOrd;
    console.log('backfill-gaps: scanning leading gap word_ord in [0, ' + upperBoundWordOrd + ') for sid=' + sid);
  } else if (!newestFirst && resume) {
    if (incrementalRepairCursor !== null) {
      cursor = incrementalRepairCursor;
      console.log('incremental repair: restart from word_ord > ' + cursor);
    } else if (resumeRebuild) {
      const completion = windowIncrementalCompletion(db, sid, WINDOW_MODEL_KEY, { includeInjected, targetChars, overlapChars, maxChars, ...vecOpts });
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
    if (sourceMaxWords && done >= sourceMaxWords) break;
    const remainingBudget = sourceMaxWords ? Math.max(0, sourceMaxWords - done) : WORDSCAN;
    const fetchLimit = newestFirst ? WORDSCAN : Math.min(WORDSCAN, remainingBudget);
    const words = hasLeadingGap
      ? db.prepare('SELECT ' + wordSelectCols + ' FROM echo_words WHERE echo_source_id=? AND word_ord > ? AND word_ord < ? ORDER BY word_ord LIMIT ?').all(sid, cursor, upperBoundWordOrd, fetchLimit)
      : (newestFirst
          ? db.prepare('SELECT ' + wordSelectCols + ' FROM echo_words WHERE echo_source_id=? AND word_ord < ? ORDER BY word_ord DESC LIMIT ?').all(sid, descCursor, fetchLimit)
          : db.prepare('SELECT ' + wordSelectCols + ' FROM echo_words WHERE echo_source_id=? AND word_ord > ? ORDER BY word_ord LIMIT ?').all(sid, cursor, fetchLimit));
    if (!words.length) break;

    let existingWordSet = null;
    if ((newestFirst || hasLeadingGap) && resume && words.length > 0) {
      const ords = words.map((w) => Number(w.word_ord));
      const ph = ords.map(() => '?').join(',');
      const existingRows = vecDb
        .prepare('SELECT DISTINCT word_ord FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord IN (' + ph + ')')
        .all(sid, WINDOW_MODEL_KEY, ...ords);
      existingWordSet = new Set(existingRows.map((r) => Number(r.word_ord)));
    }

    const pending = [];
    const toolFramesBatch = [];
    let processedInBatch = 0;
    let lastConsumedWordOrd = words[words.length - 1].word_ord;
    for (const w of words) {
      if (sourceMaxWords && (done + processedInBatch) >= sourceMaxWords) break;
      lastConsumedWordOrd = w.word_ord;
      if (existingWordSet && existingWordSet.has(Number(w.word_ord))) {
        skippedExisting += 1;
        continue;
      }
      processedInBatch += 1;
      if (!includeNonDialogue && w.content_class && w.content_class !== 'dialogue') {
        skippedNonDialogue += 1;
        continue;
      }
      if (!includeInjected && isInjectedText(w.text)) { skippedInjected += 1; continue; }
      // Layer 0 减法：跳过工具帧不建对话向量，改为写入 tool_symbol_index 轻量强符号副表
      if (skipTools && isToolFrame(w)) {
        skippedTools += 1;
        toolFramesBatch.push(w);
        continue;
      }
      // 512d 默认严禁拼头，纯正文细窗（targetChars=225, overlapChars=35）
      const wins = windowsOf(w.text, { targetChars, overlapChars, maxChars });
      for (const win of wins) {
        if (!String(win.text).trim()) continue;
        pending.push({ wordOrd: w.word_ord, contentHash: w.content_hash, win, textSha: sha256(win.text) });
      }
    }

    if (toolFramesBatch.length > 0) {
      const idxRes = indexToolFrames(db, sid, ns, toolFramesBatch);
      totalToolSymbolsIndexed += idxRes.symbolsWritten;
    }

    if (pending.length > 0) {
      const activeEmb = await ensureEmbedder();
      for (let i = 0; i < pending.length; i += CHUNK) {
        const batch = pending.slice(i, i + CHUNK);
        const miss = vecCache ? batch.filter((b) => !vecCache.has(b.textSha)) : batch;
        if (vecCache) totalCacheHits += batch.length - miss.length;
        if (miss.length) {
          const vecs = await activeEmb.embedDocuments(miss.map((b) => b.win.text));
          totalEmbedCalls += miss.length;
          if (vecCache) miss.forEach((b, k) => vecCache.set(b.textSha, vecs[k].vector));
          else miss.forEach((b, k) => { b.vec = vecs[k].vector; });
        }
        const rows = batch.map((b) => ({
          wordOrd: b.wordOrd,
          windowOrd: b.win.index,
          charStart: b.win.start,
          charEnd: b.win.end,
          text: b.win.text,
          sourceContentHash: b.contentHash,
          vector: vecCache ? vecCache.get(b.textSha) : b.vec,
        }));
        putWindowVectors(db, sid, WINDOW_MODEL_KEY, fp.dimension, rows, { mode: 'upsert', ...vecOpts });
        windowsWritten += rows.length;
      }
    }
    done += processedInBatch;
    if (newestFirst && !hasLeadingGap) descCursor = lastConsumedWordOrd;
    else cursor = lastConsumedWordOrd;
    if (done > 0 && (done % 2000 === 0 || done === processedInBatch)) {
      const el = (Date.now() - t0) / 1000;
      console.log('  source=' + sid + '  words=' + done + '  windows=' + windowsWritten + '  skippedNonDialogue=' + skippedNonDialogue + '  skippedInjected=' + skippedInjected + '  skippedTools=' + skippedTools + '  ' + el.toFixed(0) + 's');
    }
  }

  const srcTotal = vecDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id=? AND model_key=?').get(sid, WINDOW_MODEL_KEY).n;
  const hasRemainingWords = hasLeadingGap
    ? Boolean(db.prepare('SELECT 1 FROM echo_words WHERE echo_source_id=? AND word_ord>? AND word_ord<? LIMIT 1').get(sid, cursor, upperBoundWordOrd))
    : (newestFirst
        ? Boolean(db.prepare('SELECT 1 FROM echo_words WHERE echo_source_id=? AND word_ord<? LIMIT 1').get(sid, descCursor))
        : Boolean(db.prepare('SELECT 1 FROM echo_words WHERE echo_source_id=? AND word_ord>? LIMIT 1').get(sid, cursor)));
  const fullPassComplete = !hasRemainingWords;
  let rebuildFinished = false;
  let staleRebuildRecovered = didRecoverStaleRebuild;
  if (staleRebuildToRecover && !doClear && (incrementalRepairOrd === null || cursor >= incrementalRepairOrd)) {
    finishWindowRebuild(db, sid, WINDOW_MODEL_KEY, vecOpts);
    rebuildFinished = true;
    staleRebuildRecovered = true;
    console.log('incremental: recovered and cleared stale rebuilding=1 for source=' + sid);
  } else if (didRecoverStaleRebuild) {
    rebuildFinished = true;
  } else if (rebuildMarkerStarted && fullPassComplete) {
    finishWindowRebuild(db, sid, WINDOW_MODEL_KEY, vecOpts);
    rebuildFinished = true;
  } else if (rebuildMarkerStarted && !fullPassComplete) {
    allRebuildsFinished = false;
    console.log('rebuild remains fail-closed for source=' + sid + ': words still remain; rerun --incremental to resume');
  }

  totalDone += done;
  totalSkippedInjected += skippedInjected;
  totalSkippedNonDialogue += skippedNonDialogue;
  totalSkippedTools += skippedTools;
  totalSkippedExisting += skippedExisting;
  totalWindowsWritten += windowsWritten;
  totalInDb += Number(srcTotal) || 0;
  perSourceSummary.push({
    sid,
    coverageRatio: Number(srcRow.coverageRatio.toFixed(4)),
    minCoveredWordOrd: srcRow.minCoveredWordOrd,
    backfillGapScanned: hasLeadingGap,
    wordsScanned: done,
    skippedNonDialogue,
    skippedInjected,
    skippedTools,
    skippedExisting,
    windowsWritten,
    inDb: Number(srcTotal) || 0,
    rebuildFinished,
    staleRebuildRecovered,
  });
}

// Layer 0 批量子智能体模板零硬编码检测落盘（seq <= 25 前 65 字归一化跨 >= 3 会话碰撞）
let batchTemplatesDetected = 0;
try {
  const tplRes = detectBatchTemplates(db, { persist: true });
  batchTemplatesDetected = tplRes.templates.length;
} catch { /* non-fatal */ }

console.log(JSON.stringify({
  ok: true,
  ms: Date.now() - t0,
  tier,
  dimension: fp.dimension,
  modelKey: WINDOW_MODEL_KEY,
  transformersVersion,
  newestFirst,
  backfillGaps,
  includeNonDialogue,
  store: vecStore ? 'vectors.sqlite' : 'meta.sqlite',
  sourcesProcessed: committedSources.length,
  sources: perSourceSummary,
  wordsScanned: totalDone,
  skippedNonDialogue: totalSkippedNonDialogue,
  skippedInjected: totalSkippedInjected,
  skippedTools: totalSkippedTools,
  toolSymbolsIndexed: totalToolSymbolsIndexed,
  batchTemplatesDetected,
  skippedExisting: totalSkippedExisting,
  windowsWritten: totalWindowsWritten,
  inDb: totalInDb,
  includeInjected,
  dedup,
  embedCalls: totalEmbedCalls,
  cacheHits: totalCacheHits,
  uniqueCached: vecCache ? vecCache.size : null,
  rebuildFinished: anyRebuildStarted ? allRebuildsFinished : false,
  rebuilding: anyRebuildStarted && !allRebuildsFinished,
}));
closeAllStores();
