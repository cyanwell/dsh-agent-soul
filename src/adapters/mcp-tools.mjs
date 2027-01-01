// MCP 工具定义 —— stdio 与 HTTP 两条腿共用
// ★ 抽出来的理由：两条腿必须暴露同一套工具，重复定义迟早会漂。

import path from 'node:path';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { SessionStore } from '../session/store.mjs';
import { loadConfig, appRoot, devPathOr, personaFilesOf, DEFAULTS } from '../config.mjs';
import { check as guardCheck, redactText as guardRedact, redactEvidence as guardRedactEvidence, redactBody as guardBody } from '../organs/guard.mjs';
import { diagnose } from '../organs/diagnose.mjs';
import { readonlyEnabled, classifyMcpCall } from '../security/write-manifest.mjs';
// ★ 2026-11-11：QQ 只读工具面单独成一个模块（adapters/qq/）。理由见那个文件的头注释：
//   它读的是**另一个进程**（QQ 网关 / OneBot 桥接），与 soul_* 那套「读灵魂自己」的依赖不同。
import { QQ_READ_TOOLS, qqJsonSchema } from './qq/tools.mjs';
import { FEDERATION_MCP_TOOL_DEFS, isFederationMcpTool, handleFederationMcpTool } from '../federation/mcp-tools.mjs';
import { createBgeEmbedder, createEchoEmbedder, resolveEmbedderModelDir, isEmbedderDirReady } from '../memory/echo-embed-core.mjs';
import { embeddingIdentity, matchesRegisteredSpace, tierForWindowModel } from '../db/echo-vector-space.mjs';
import { getDefaultEmbedderManager } from '../memory/echo-embedder-manager.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import { openDatabase } from '../db/engine.mjs';
import { resolveVectorsDbForMetaDb, openVectorsStore } from '../db/vectors-store.mjs';
import { queryFtsInWorker, awaitEchoAbortable } from '../db/echo-query-worker.mjs';
import { Worker } from 'node:worker_threads';
import { getActiveKernel } from '../native/kernel-client.mjs';
import { createHash } from 'node:crypto';
import { diagnoseEventSidecar } from '../memory/echo-event-sidecar.mjs';
import { buildTopicCardFromLedger } from '../memory/echo-topic-card.mjs';
import { ECHO_ASIDE_MARKER } from '../memory/echo-kernel.mjs';
import { allowed, isPrivilegedViewer, redactForViewer, resolveViewerOrDefault } from '../security/audience-policy.mjs';
import { getSupersededMap } from '../db/ledger-service.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '../..');
export const SERVER_INFO = { name: 'agent-soul', version: '0.1.0' };

let _store = null;
const echoReaderStores = new Map();
/** 书房索引按根目录缓存 —— 常驻，只重读变了的 */
const soulIdxCache = new Map();

// ── 写者收口（2026-11-09）──────────────────────────────────────────────
// ★ 为什么把「怎么打开 store」做成显式状态，而不是自动判断：
//   自动判断的失败模式是**静默**的 —— 判错了没人知道，直到两个进程的 _index.cache 对不上。
//   所以由 mcp.mjs 在每条 tools/call 之前显式 setStoreMode()，判据写在 mcp-proxy.mjs 一处。
//
//   'rw' 读写（默认 = 改动前的行为，HTTP 腿 / index.mjs 主服务都是它）
//   'ro' 只读：读照常，写方法一律抛 SOUL_OFFLINE
//   'off' 不打开：任何调用都抛 SOUL_OFFLINE
//
// ★★ 2026-11-10（G2a）：默认值现在**看环境** —— AGENT_SOUL_READONLY=1 时默认就是 'ro'。
//   为什么要改默认：HTTP 腿（mcp-http.mjs）是**直接 callTool** 的，它原先一个
//   setStoreMode 的调用点都没有 —— 于是「只要 7310 起来，/mcp 就是读写」。
//   那是预查点名的第一个缺口。只读模式把这一刀补在**默认值**上，而不是补在某个调用点：
//   调用点会漏，默认值不会。
//   ★ 没有那个环境变量时，默认仍然是 'rw' —— 生产默认行为不变。
let _storeMode = readonlyEnabled() ? 'ro' : 'rw';
export function setStoreMode(m) {
  const v = String(m || '').toLowerCase();
  if (v !== 'rw' && v !== 'ro' && v !== 'off') return _storeMode;
  // ★★ 2026-11-10（G2a · F1）：**只读是结构约束，不是调用点的自觉。**
  //   readonlyEnabled() 为真时，'rw' 一律不生效 —— 原样返回当前模式，一个字节都不改。
  //
  //   为什么规则落在这里，而不是把 mcp.mjs:118 那句改掉：
  //   调用点的失败模式是**静默**的 —— 下一次多一个分支、少一行判断，就又抬回 rw，
  //   而症状只是「data 下凭空多了一个空目录」，任何全绿读数都看不见。
  //   实测的原形就是它：AGENT_SOUL_READONLY=1 + SOUL_STDIO_MODE=standalone 时，
  //   一条 soul_sessions（纯读）把 _storeMode 从 ro 抬成 rw，store() 于是
  //   new SessionStore()（构造函数里有 mkdirSync）→ data\sessions 被造出来。
  //   判据放在 setStoreMode 里，就**只有一份**，未来任何调用者自动被覆盖。
  //
  //   ★ 只锁 'rw' 这一个方向：'ro' / 'off' 是收紧方向，按需仍然可以设。
  if (v === 'rw' && readonlyEnabled()) return _storeMode;
  // ★ 已经以读写方式打开了就别再降级 —— 句柄在手，改状态只是自欺。
  if (_store && v !== _storeMode) return _storeMode;   // ★ 句柄已在手（读写或只读），状态就不再改 —— 半路换模式等于半路换写者
  _storeMode = v;
  if (v === 'off') _store = null;
  return _storeMode;
}
export function storeMode() { return _storeMode; }

/** store 上凡是会落盘的方法。只读模式下它们全部变成抛错。 */
const STORE_WRITE_METHODS = ['create', 'append', 'closeAll', 'saveIndexCache'];

function offlineError(detail) {
  const e = new Error('SOUL_OFFLINE：' + (detail || '本进程不写会话存储'));
  e.code = 'SOUL_OFFLINE';
  return e;
}

/**
 * 把 store 包成只读。
 * ★ 为什么用 Proxy 而不是「调用方自觉」：写句柄一旦被建出来，就是一次真实的双写风险；
 *   这里让它在**方法层面就不存在** —— 谁调谁抛，不需要记得规则。
 */
function readOnlyStore(raw) {
  return new Proxy(raw, {
    get(target, key) {
      if (typeof key === 'string' && STORE_WRITE_METHODS.includes(key)) {
        return function blockedWrite() {
          throw offlineError('会话存储以只读方式打开，' + key + '() 被拒绝 —— 写只允许有一个进程');
        };
      }
      const v = target[key];
      return typeof v === 'function' ? v.bind(target) : v;
    },
  });
}

function store() {
  if (_storeMode === 'off') throw offlineError('本进程不打开会话存储（SOUL_OFFLINE）');
  if (!_store) {
    // ★★ 2026-11-10（G2a）：这里原来写死 ROOT —— 于是 `AGENT_SOUL_HOME` 改不动这一层：
    //   主进程的 store 跟着 HOME 走（临时目录），MCP 工具腿的 store 却去读**生产 config.json**，
    //   两边指向两个 dataDir。**实测踩到过**：隔离自检里 soul_index 在「默认模式」下
    //   真的在生产 data\sessions 建了三个会话目录（已归档并删除，见 G2a 报告 §6b）。
    //   改 appRoot()：没设 AGENT_SOUL_HOME 时它就是 ROOT（生产行为不变），
    //   设了就整体跟着走 —— 「一个进程只有一份配置」这句话才成立。
    //   ★ 仍然只在 store() 里 load 一次：这里不是每调用一次就读盘。
    const cfg = loadConfig(path.join(appRoot(), 'config.json'));
    // ★ 2026-11-10（G2a · F1）第二道：真正 mkdir 的是 SessionStore 的构造函数，
    //   所以「只读」必须在**造它之前**成立，不能只靠 setStoreMode 那一句。
    //   这一句覆盖的是一种边角：某个进程在模块初始化**之后**才把 AGENT_SOUL_READONLY
    //   设进 env（那时 _storeMode 可能还是 'rw'）。同一个判据，两处执行，不是两份判据。
    const ro = _storeMode === 'ro' || readonlyEnabled();
    if (ro) {
      // ★ 只读之前先看目录在不在：SessionStore 构造函数里有 mkdirSync,
      //   数据目录不存在的话，「只读打开」反而会**造一个空目录出来**。
      const sdir = path.join(cfg.dataDir, 'sessions');
      if (!fs.existsSync(sdir)) throw offlineError('没有可读的会话存储：' + sdir + '（不新建，只读就是不写）');
    }
    const raw = new SessionStore(cfg.dataDir);
    raw.__cfg = cfg;
    // ★ 只留 Proxy，raw 出不了这个作用域 —— 没有旁路。
    _store = ro ? readOnlyStore(raw) : raw;
  }
  return _store;
}

/** 关掉 store 的写句柄（进程退出前调） */
export function closeStore() {
  // ★ 只读模式绝不写缓存：saveIndexCache 会整份重写 _index.cache ——
  //   那正是双写要毁的那个文件，只不过换个方式毁。
  if (_storeMode !== 'rw' || readonlyEnabled()) return;
  if (_store) { try { _store.saveIndexCache(); } catch {} try { _store.closeAll(); } catch {} }
}

// ── ECHO 派生索引：只读工具面（2026-11-14）──────────────────────────────
//
// ★ 这三个工具**在 store() 之前分派**（其它工具都在之后）。理由是判断，不是顺手：
//   ECHO 读的是 meta.sqlite，与会话存储（data/sessions）**没有关系**。
//   走 store() 会 loadConfig + new SessionStore()，而那个构造函数里有 mkdirSync ——
//   只读模式 / 没有 sessions 目录时，一条纯读的 ECHO 查询会因为一个无关依赖报 SOUL_OFFLINE，
//   而那次 mkdir 本身就是「只读进程写了盘」。G2a 的那个事故正是这个形状。
//
// ★ 库路径统一由 db/meta-path.mjs 解析：env 覆盖 → libraryDir → 已存在的 soulRoot 库 → dataDir。
//   AGENT_SOUL_META_DB 是给自检/排障的显式覆盖 —— **不来自 MCP 参数**：
//   调用者不该能指定「读哪个 sqlite」。
//
// ★★ 调用者身份：这三个工具**不读 args.session / args.by**，也没有「我的会话」这种概念。
//   参数里的时间/来源只是**过滤条件**，不是身份；谁在调不影响结果。
// ★ 2026-11-18：加了第 5 个 —— 句子级窗口检索（第二套向量层）。
//   它是唯一真源：callTool 的 ECHO 分派只查这张表，不另列名字。
export const ECHO_TOOL_NAMES = Object.freeze(['soul_echo_search', 'soul_echo_graph', 'soul_echo_open', 'soul_echo_stats', 'soul_echo_semantic_search', 'soul_echo_window_search', 'soul_echo_event_diagnose', 'soul_echo_topic_card']);

export function ledgerSessionIdForContext(raw) {
  const value = String(raw ?? '').trim();
  if (!/^s_[0-9a-f]{16}$/iu.test(value)) return value || undefined;
  const hex = createHash('sha256').update('agentsoul-ledger-session\0').update(value).digest('hex').slice(0, 32);
  return `${hex.slice(0,8)}-${hex.slice(8,12)}-5${hex.slice(13,16)}-a${hex.slice(17,20)}-${hex.slice(20,32)}`;
}

const SEMANTIC_MODEL_FINGERPRINT = Object.freeze({
  modelId:'BAAI/bge-small-zh-v1.5', modelRevision:'local-bundled-unpinned', transformersVersion:'4.3.2',
  modelSha256:'15b717c382bcb518ba457b93ea6850ede7f4f1cd8937454aa06972366cd19bcc',
  tokenizerSha256:'48cea5d44424912a6fd1ea647bf4fe50b55ab8b1e5879c3275f80e339e8fae26',
  configSha256:'d4193ead3a810fd694fa8a31d7fc72fbaebc0668b603e398734bf2f6538ff42f',
  dimension:512,dtype:'q8',pooling:'mean',normalized:true,
  queryPrefix:'为这个句子生成表示以用于检索相关文章：',documentPrefix:'',
  maxInputChars:1000,truncation:'slice-code-units-before-tokenization',
});
function vectorSpecFromFingerprint(f) {
  return {
    modelId:f.modelId,revision:f.modelRevision,modelSha256:f.modelSha256,
    tokenizerSpec:JSON.stringify({sha256:f.tokenizerSha256,configSha256:f.configSha256}),
    preprocessSpec:JSON.stringify({queryPrefix:f.queryPrefix,documentPrefix:f.documentPrefix,maxInputChars:f.maxInputChars,truncation:f.truncation}),
    poolingSpec:JSON.stringify({pooling:f.pooling,dtype:f.dtype}),
    normalize:f.normalized,dimension:f.dimension,maxSeqLength:f.maxInputChars,
  };
}

/**
 * 窗口向量的 spec —— 与 vectorSpecFromFingerprint 同形，只多一个 granularity 标记。
 * ★ 为什么必须多这个字段：长文本与窗口共用同一个 BGE 模型，但**覆盖口径不同**，
 *   没有 granularity 就分不清两套向量，registry 里会撞成一个 model_key。
 */
function windowSpecFromFingerprint(f) {
  const base = vectorSpecFromFingerprint(f);
  const inner = JSON.parse(base.preprocessSpec);
  return Object.assign({}, base, {
    preprocessSpec: JSON.stringify(Object.assign({}, inner, { granularity: 'sentence-window' })),
  });
}

export async function runEchoSemanticSearch(store, args, embedder) {
  const a=args&&typeof args==='object'?args:{};
  const query=typeof a.query==='string'?a.query.trim():'';
  if (!query) { const e=new Error('query must be a non-empty string'); e.code='INVALID_INPUT'; throw e; }
  if (typeof a.echoSourceId!=='string'||!a.echoSourceId.trim()) { const e=new Error('echoSourceId is required; semantic search always requires an explicit source'); e.code='ECHO_VECTOR_SOURCE_REQUIRED'; throw e; }
  if (!embedder || typeof embedder.embedQueries!=='function' || !embedder.fingerprint) { const e=new Error('local BGE query embedder is unavailable'); e.code='MODEL_UNAVAILABLE'; throw e; }
  const { findEchoVectorModel } = await import('../db/echo-vectors.mjs');
  const model=findEchoVectorModel(store.db, vectorSpecFromFingerprint(embedder.fingerprint), { granularity: null });
  if (!model) { const e=new Error('no vectors exist for the pinned BGE model fingerprint'); e.code='MODEL_UNAVAILABLE'; throw e; }
  const embedded=await embedder.embedQueries([query]);
  if (!Array.isArray(embedded)||embedded.length!==1||!embedded[0]||!embedded[0].vector) { const e=new Error('query embedder returned no single vector'); e.code='MODEL_UNAVAILABLE'; throw e; }
  // ★★ 2026-11-18 03:36 修：这里原来读 model.model_key —— 那是**数据库列名**，
  //   而 findEchoVectorModel 返回的是驼峰 { modelKey }。于是 model.model_key 恒为 undefined，
  //   searchEchoSourceVectors 立刻抛 ECHO_VECTOR_MODEL_REQUIRED。
  //   症状会非常误导：向量明明全跑完了、库里 54,858 条都在，语义检索却报「没有模型」。
  //   ★ 对照：同一份代码里窗口检索那半边写的是 wModel.modelKey（对的）——
  //     两侧一个对一个错，正是这种不对称最容易藏 bug。
  const modelKey=model.modelKey;
  if(!modelKey){ const e=new Error('vector model registry returned no modelKey'); e.code='MODEL_UNAVAILABLE'; throw e; }
  const result=store.echoVectorSearch(embedded[0].vector,{modelKey,echoSourceId:a.echoSourceId,limit:Number.isFinite(Number(a.limit))?Math.max(1,Math.min(50,Number(a.limit))):10});
  return {ok:true,readonly:true,semantic:true,results:result.results.map((r)=>({ptr:r.ptr,echoSourceId:r.echoSourceId,score:r.score}))};
}

let _echoCfg = null;
function echoConfig() {
  if (_echoCfg) return _echoCfg;
  // ★ 2026-11-26 撤回一次错误改动，记在这里免得后人重犯：
  //   我曾让这里「AGENT_SOUL_DATA 优先、并忽略 config.memory.libraryDir」，
  //   理由是「一个进程两个数据根」。**那个判断是错的** ——
  //   memory.libraryDir 不是分歧，是开发者 2026-11-12 定的统一记忆库
  //   （<SoulWorkspace>/00-记忆库）。忽略它等于把检索从用户指定的库挪回 data/。
  //   真问题不在路径解析：那个库停在 schema v5，而代码要求 v13；
  //   只读连接按设计不迁移，所以正确动作是跑 tools/db-sync.mjs（readwrite + migrate）。
  try { _echoCfg = loadConfig(path.join(appRoot(), 'config.json')); }
  catch (e) { _echoCfg = { dataDir: path.join(appRoot(), 'data'), memory: {} }; }
  return _echoCfg;
}

/** meta.sqlite 在哪 —— soul_grep 与 soul_echo_* **共用这一条**。 */
export function metaDbPath(cfg) {
  // Keep no-argument lookup on the same configured data root as explicit calls.
  return resolveMetaDbPath(cfg || echoConfig());
}

const ECHO_CODE_TEXT = Object.freeze({
  ECHO_INDEX_MISSING: '这个库没有 v9 的 ECHO 派生索引（是「没建过」，不是「索引是空的」）',
  ECHO_INDEX_STALE: '索引计数不对齐（words/summaries 与 FTS 或有序 srcSeqs 不一致）—— 拒绝返回一份会静默少命中的结果',
  ECHO_PTR_MALFORMED: '指针形状不对',
  ECHO_PTR_UNKNOWN_NAMESPACE: '命名空间不认识（只认 log / v4log / idx）',
  ECHO_PTR_NOT_FOUND: '索引里没有这个指针',
  ECHO_PTR_AMBIGUOUS: '同一个指针命中多个来源 —— 不猜，候选在下面',
  ECHO_PTR_SOURCE_MISMATCH: '给的 echoSourceId 不是这个指针的来源 —— 不猜，候选在下面',
  ECHO_SOURCE_NOT_FOUND: '没有这个 ECHO 来源',
  ECHO_DB_UNOPENABLE: '索引库打不开',
  MODEL_UNAVAILABLE: '本地语义模型或对应向量不可用；不会回退到词面检索',
  ECHO_QUERY_FAILED: '查询失败',
});

function echoIndexDigest(info) {
  return {
    sources: info.sources.map(function (s) {
      return {
        echoSourceId: s.echoSourceId, sourcePath: s.sourcePath, sourceVersion: s.sourceVersion,
        namespace: s.namespace, generation: s.generation,
        words: s.words, wordsFts: s.wordsFts, summaries: s.summaries, summariesFts: s.summariesFts,
        aligned: s.aligned,
      };
    }),
    words: info.words,
    summaries: info.summaries,
    aligned: info.aligned,
  };
}

function echoFailText(e) {
  const code = e && typeof e.code === 'string' ? e.code : 'ECHO_QUERY_FAILED';
  const d = (e && e.details) || null;
  const out = {
    ok: false,
    code,
    why: ECHO_CODE_TEXT[code] || '查询失败',
    detail: e && e.message ? String(e.message) : String(e),
  };
  if (d && Array.isArray(d.candidates)) {
    // ★「歧义」不等于「失败得说不清」：候选是**显式来源路径**，由调用者自己挑。
    out.candidates = d.candidates.map(function (c) {
      return {
        echoSourceId: c.echoSourceId, sourcePath: c.sourcePath, sourceVersion: c.sourceVersion,
        namespace: c.namespace, generation: c.generation,
      };
    });
    if (Array.isArray(d.candidateIds)) out.candidateIds = d.candidateIds.slice();
    // ★ 两个码的下一步不同：歧义 = 还没选；不匹配 = 选错了（别在候选之外找）。
    out.hint = code === 'ECHO_PTR_SOURCE_MISMATCH'
      ? '你给的 echoSourceId 不是这个指针的候选之一。从 candidates 里挑一个 echoSourceId 原样重传即可精确打开。**不替你挑，也不跨候选找。**'
      : '按 sourcePath 自己选一个来源，把它的 echoSourceId 传给 soul_echo_open 就能精确打开（或用 soul_echo_search 的 echoSourceId 参数缩小范围）。**不替你挑。**';
  } else if (d) {
    out.details = d;
  }
  return JSON.stringify(out, null, 2);
}

// Read-only ECHO stores are service-lived so Store-local exact-alignment proofs can be
// reused across calls. Keep the pool bounded for config changes/tests; transports close
// it explicitly at shutdown.
// SQLite's FTS group-by is synchronous and can read several GiB. Only
// explicit deep audits use this worker. Share an in-flight scan for the same
// database and cursor policy, never completed results or reader handles.
const deepStatsJobs = new Map();
function deepStatsInWorker(dbPath, includeCursorJson, signal) {
  signal?.throwIfAborted();
  const key = JSON.stringify([path.resolve(dbPath),includeCursorJson]);
  let job = deepStatsJobs.get(key);
  if (!job) {
    const worker = new Worker(new URL('../db/echo-status-worker.mjs',import.meta.url),{
      workerData:{dbPath,op:'deep-stats',includeCursorJson},execArgv:[],
    });
    let finish;
    const promise=new Promise((resolve,reject)=>{
      let settled=false;
      finish=(error,value)=>{
        if(settled)return;
        settled=true;
        if(deepStatsJobs.get(key)?.worker===worker)deepStatsJobs.delete(key);
        if(error)reject(error);
        else resolve(value);
      };
    });
    const fail=(code='ECHO_QUERY_WORKER_UNAVAILABLE')=>finish(Object.assign(
      new Error('ECHO 深度检查未完成'),{code}));
    worker.once('error',()=>fail());
    worker.once('exit',()=>fail());
    worker.once('message',msg=>{
      if(msg?.kind==='stats'&&msg.data)finish(null,msg.data);
      else fail(msg?.code==='MIGRATION_REQUIRED'?'MIGRATION_REQUIRED':'ECHO_QUERY_FAILED');
    });
    job={worker,promise,waiters:0,close(){
      fail('ECHO_QUERY_ABORTED');
      worker.unref();
      worker.terminate().catch(()=>{});
    }};
    deepStatsJobs.set(key,job);
  }
  job.waiters++;
  job.worker.ref();
  return awaitEchoAbortable(job.promise,signal).finally(()=>{
    job.waiters--;
    if(!job.waiters)job.worker.unref();
  });
}

export function closeEchoReaders() {
  for (const job of deepStatsJobs.values()) job.close();
  deepStatsJobs.clear();
  for (const reader of echoReaderStores.values()) { try { reader.close(); } catch {} }
  echoReaderStores.clear();
}

// One BGE session per effective model directory. Rebuilding it per MCP call spends
// seconds before every query, so keep a process-local promise and evict failed loads.
const echoEmbedderPromises = new Map();
function echoEmbedderFor(modelDir) {
  if (_mcpDeps && _mcpDeps.bgeEmbedder) {
    return Promise.resolve(typeof _mcpDeps.bgeEmbedder === 'function' ? _mcpDeps.bgeEmbedder(modelDir) : _mcpDeps.bgeEmbedder);
  }
  const key = String(modelDir || process.env.ECHO_BGE_MODEL_DIR || 'default-model-dir');
  let promise = echoEmbedderPromises.get(key);
  if (!promise) {
    promise = createBgeEmbedder({ modelDir, expectedModelFingerprint: SEMANTIC_MODEL_FINGERPRINT });
    echoEmbedderPromises.set(key, promise);
    promise.catch(() => { if (echoEmbedderPromises.get(key) === promise) echoEmbedderPromises.delete(key); });
  }
  return promise;
}

function resolveMcpEmbedderManager(cfg) {
  if (_mcpDeps && _mcpDeps.embedderManager) return _mcpDeps.embedderManager;
  if (globalThis.__echoEmbedderManager) return globalThis.__echoEmbedderManager;
  const dataDir = cfg && cfg.dataDir ? cfg.dataDir : null;
  return dataDir ? getDefaultEmbedderManager(dataDir) : null;
}

function echoEmbedderForTier(tier, cfg) {
  const t = String(tier || 'bge-small-zh').trim();
  if (_mcpDeps && typeof _mcpDeps.embedderForTier === 'function') {
    return Promise.resolve(_mcpDeps.embedderForTier(t, cfg));
  }
  if (t !== 'qwen3-0.6b' && t !== 'echo-qwen3-elastic') {
    const modelDir = (cfg && cfg.memory && cfg.memory.bgeModelDir) || process.env.ECHO_BGE_MODEL_DIR || undefined;
    return echoEmbedderFor(modelDir);
  }
  const dataDir = cfg && cfg.dataDir ? cfg.dataDir : null;
  const modelsRoot = (cfg && cfg.memory && cfg.memory.modelsRoot) || null;
  const spec=resolveMcpEmbedderManager(cfg)?.getSearchOptions?.(t) || {};
  const resolvedDir = resolveEmbedderModelDir(t, { dataDir, modelsRoot, ...spec });
  const key = JSON.stringify([t, resolvedDir || 'auto', spec.subtier, spec.dimension]);
  let promise = echoEmbedderPromises.get(key);
  if (!promise) {
    promise = createEchoEmbedder({ tier:t, modelDir: resolvedDir || undefined, dataDir, modelsRoot, ...spec });
    echoEmbedderPromises.set(key, promise);
    promise.catch(() => { if (echoEmbedderPromises.get(key) === promise) echoEmbedderPromises.delete(key); });
  }
  return promise;
}


function hasAnyWindowModelInDb(metaDb) {
  const check = (targetDb) => {
    if (!targetDb) return false;
    try {
      const hasTbl = targetDb.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='echo_vector_models'").get();
      if (!hasTbl) return false;
      return Boolean(targetDb.prepare("SELECT 1 FROM echo_vector_models WHERE preprocess_spec LIKE '%sentence-window%' LIMIT 1").get());
    } catch {
      return false;
    }
  };
  if (check(metaDb)) return true;
  const vecPath = resolveVectorsDbForMetaDb(metaDb);
  if (vecPath) {
    let extStore = null;
    try {
      extStore = openVectorsStore(vecPath, { readOnly: true });
      return check(extStore.db);
    } catch {
      return false;
    } finally {
      if (extStore) { try { extStore.close(); } catch {} }
    }
  }
  return false;
}

function findBestWindowModelForSource(metaDb, echoSourceId, opts = {}) {
  const sid = String(echoSourceId || '').trim();
  if (!metaDb || !sid) return null;
  const excludeModelKey = opts && opts.excludeModelKey ? String(opts.excludeModelKey) : null;
  const probeDbs = [];
  let ownedExtStore = null;
  try {
    const vecPath = resolveVectorsDbForMetaDb(metaDb);
    if (vecPath) {
      try {
        ownedExtStore = openVectorsStore(vecPath, { readOnly: true });
        if (ownedExtStore && ownedExtStore.db) probeDbs.push(ownedExtStore.db);
      } catch { /* ignore */ }
    }
    probeDbs.push(metaDb);

    const modelsByKey = new Map();
    for (const pdb of probeDbs) {
      try {
        const hasM = pdb.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='echo_vector_models'").get();
        if (!hasM) continue;
        const rows = pdb
          .prepare("SELECT * FROM echo_vector_models WHERE preprocess_spec LIKE '%sentence-window%' ORDER BY created_at DESC")
          .all();
        for (const r of rows) {
          const mk = String(r.model_key || '');
          if (!mk || mk === excludeModelKey || modelsByKey.has(mk)) continue;
          modelsByKey.set(mk, {
            space:embeddingIdentity(r),
            modelKey: mk,
            modelId: String(r.model_id || ''),
            dimension: Number(r.dimension) || 0,
            createdAt: String(r.created_at || ''),
          });
        }
      } catch { /* ignore */ }
    }

    let best = null;
    for (const m of modelsByKey.values()) {
      let count = 0;
      for (const pdb of probeDbs) {
        try {
          const hasW = pdb.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='echo_word_windows'").get();
          if (!hasW) continue;
          const r = pdb
            .prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE echo_source_id = ? AND model_key = ?')
            .get(sid, m.modelKey);
          count = Math.max(count, Number(r && r.n) || 0);
        } catch { /* ignore */ }
      }
      if (count <= 0) continue;
      if (
        !best
        || count > best.rowCount
        || (count === best.rowCount && m.createdAt > best.createdAt)
      ) {
        best = { ...m, rowCount: count };
      }
    }
    return best;
  } finally {
    if (ownedExtStore) {
      try { ownedExtStore.close(); } catch {}
    }
  }
}

async function resolveInstalledEmbedderForModel(modelMeta, cfg) {
  if (!modelMeta || typeof modelMeta !== 'object') return null;
  const wantDim = Number(modelMeta.dimension || 0);
  const guessedTier = tierForWindowModel(modelMeta);

  if (_mcpDeps && typeof _mcpDeps.resolveEmbedderForModel === 'function') {
    try {
      const custom = await _mcpDeps.resolveEmbedderForModel(modelMeta, cfg);
      if (!custom) return null;
      const emb = typeof custom.embedQueries === 'function' ? custom : custom.embedder;
      if (!emb || typeof emb.embedQueries !== 'function') return null;
      const embDim = Number(emb.dimension || emb.fingerprint?.dimension || emb.modelSpec?.dimension || 0);
      if ((wantDim>0 && embDim>0 && embDim!==wantDim) || !matchesRegisteredSpace(emb,modelMeta.space)) return null;
      return { embedder: emb, tier: custom.tier || guessedTier || 'custom' };
    } catch {
      return null;
    }
  }

  if (!guessedTier) return null;
  if (_mcpDeps && typeof _mcpDeps.embedderForTier === 'function') {
    try {
      const emb = await _mcpDeps.embedderForTier(guessedTier, cfg);
      if (!emb || typeof emb.embedQueries !== 'function') return null;
      const embDim = Number(emb.dimension || emb.fingerprint?.dimension || emb.modelSpec?.dimension || 0);
      if ((wantDim>0 && embDim>0 && embDim!==wantDim) || !matchesRegisteredSpace(emb,modelMeta.space)) return null;
      return { embedder: emb, tier: guessedTier };
    } catch {
      return null;
    }
  }

  if (guessedTier === 'qwen3-0.6b') {
    const dataDir = cfg && cfg.dataDir ? cfg.dataDir : null;
    const modelsRoot = (cfg && cfg.memory && cfg.memory.modelsRoot) || null;
    const dir = resolveEmbedderModelDir('qwen3-0.6b', { dataDir, modelsRoot });
    if (!dir || !isEmbedderDirReady(dir, 'qwen3-0.6b')) return null;
  }
  try {
    const emb = await echoEmbedderForTier(guessedTier, cfg);
    if (!emb || typeof emb.embedQueries !== 'function') return null;
    const embDim = Number(emb.dimension || emb.fingerprint?.dimension || emb.modelSpec?.dimension || 0);
    if ((wantDim>0 && embDim>0 && embDim!==wantDim) || !matchesRegisteredSpace(emb,modelMeta.space)) return null;
    return { embedder: emb, tier: guessedTier };
  } catch {
    return null;
  }
}

async function resolveActiveMcpWindowEmbedder(db, cfg) {
  const mgr = resolveMcpEmbedderManager(cfg);
  const tier = mgr && typeof mgr.getEffectiveSearchTier === 'function'
    ? mgr.getEffectiveSearchTier(db)
    : 'bge-small-zh';
  const embedder = await echoEmbedderForTier(tier, cfg);
  return { embedder, tier };
}

function echoReaderFor(dbPath, openMetaStore) {
  const key = path.resolve(dbPath);
  let reader = echoReaderStores.get(key);
  if (reader && !reader.closed) return reader;
  reader = openMetaStore({ path: dbPath, mode: 'readonly' });
  echoReaderStores.set(key, reader);
  while (echoReaderStores.size > 2) {
    const first = echoReaderStores.keys().next().value;
    const old = echoReaderStores.get(first);
    try { old.close(); } catch {}
    echoReaderStores.delete(first);
  }
  return reader;
}

// Core warm-up and MCP requests share the same reader store and matrix cache.
// This avoids retaining a duplicate ~900 MB readonly matrix.
export async function warmEchoWindowMatrix(dbPathOverride) {
  const cfg = echoConfig();
  const dbPath = path.resolve(dbPathOverride || metaDbPath(cfg));
  if (!fs.existsSync(dbPath)) return null;
  const { openMetaStore } = await import('../db/index.mjs');
  const st = echoReaderFor(dbPath, openMetaStore);
  const src = st.db.prepare('SELECT echo_source_id FROM echo_index_sources WHERE state=? LIMIT 1').get('committed');
  if (!src) return null;
  const { findEchoVectorModel } = await import('../db/echo-vectors.mjs');
  const model = findEchoVectorModel(st.db, windowSpecFromFingerprint(SEMANTIC_MODEL_FINGERPRINT), { granularity: 'sentence-window' });
  if (!model) return null;
  const { loadWindowMatrix } = await import('../db/echo-vector-cache.mjs');
  const t0 = Date.now();
  const matrix = loadWindowMatrix(st.db, String(src.echo_source_id), String(model.modelKey));
  return { rows: matrix.n, modelKey: model.modelKey, ms: Date.now() - t0 };
}

async function runEchoTool(name, args, ctx = {}) {
  const cfg = echoConfig();
  const dbPath = metaDbPath(cfg);
  if (!fs.existsSync(dbPath)) {
    return JSON.stringify({
      ok: false, code: 'ECHO_INDEX_MISSING', db: dbPath,
      why: '索引库不存在（是「没有库」，不是「索引是空的」）',
      howToFix: 'core 启动约 15 秒后会自动建库（进度：GET /api/index/status；立即同步：POST /api/index/sync）；也可手动 node tools/db-sync.mjs；仍不行请检查 config.memory.libraryDir / AGENT_SOUL_META_DB',
    }, null, 2);
  }
  const { openMetaStore } = await import('../db/index.mjs');
  let st = null;
  try {
    // Open once per MCP service/database path; data_version invalidates its cached proof on commits.
    st = echoReaderFor(dbPath, openMetaStore);
  } catch (e) {
    return JSON.stringify({
      ok: false, code: 'ECHO_DB_UNOPENABLE', db: dbPath,
      why: ECHO_CODE_TEXT.ECHO_DB_UNOPENABLE,
      detail: String((e && e.message) || e).slice(0, 300),
    }, null, 2);
  }
  try {
    if (name === 'soul_echo_topic_card') {
      const a = args && typeof args === 'object' ? args : {};
      // Fail-closed: 服务端 ctx.authorized === false 绝不可被调用方 args.authorized = true 覆盖绕过。
      if ((ctx && ctx.authorized === false) || a.authorized === false) {
        return JSON.stringify(Object.assign({ db: dbPath }, buildTopicCardFromLedger([], { authorized: false, topic: a.topic || null })), null, 2);
      }
      // 服务端 ctx.viewer 永远优先于调用方 args.viewer，防止非 owner 传 args.viewer={role:'owner'} 提权窃读私密条目。
      const hasCtxViewer = Boolean(ctx && Object.prototype.hasOwnProperty.call(ctx, 'viewer') && ctx.viewer !== undefined);
      const hasArgViewer = Object.prototype.hasOwnProperty.call(a, 'viewer') && a.viewer !== undefined;
      const hasExplicitViewer = hasCtxViewer || hasArgViewer;
      const rawViewer = hasCtxViewer ? ctx.viewer : a.viewer;
      const viewer = resolveViewerOrDefault(rawViewer);
      const nonOwner = hasExplicitViewer && !isPrivilegedViewer(viewer);
      const limit = Number.isFinite(Number(a.limit)) ? Math.max(1, Math.min(1000, Math.floor(Number(a.limit)))) : 500;
      const hasLedger = Boolean(st.db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='mo_ledger'").get());
      if (!hasLedger) {
        return JSON.stringify({
          ok: true,
          source: 'mo_ledger',
          readOnly: true,
          db: dbPath,
          counts: { active: 0, proposed: 0, withdrawn: 0, unresolved: 0, conflict: 0 },
          items: [],
        }, null, 2);
      }
      const hasVis = Boolean(st.db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='mo_ledger_visibility'").get());
      // 取最新 limit 条后再按 row_id 升序排列，避免账本超过 500 条时截断丢弃最新行。
      const sql = hasVis
        ? 'SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, v.audience, v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id ORDER BY m.row_id DESC LIMIT ?'
        : 'SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel FROM mo_ledger m ORDER BY m.row_id DESC LIMIT ?';
      const rawRows = st.db.prepare(sql).all(limit).reverse();
      const authorizedRows = [];
      for (const r of rawRows) {
        const policyRow = { audience: r.audience || 'self', scene: r.scene || 'direct' };
        if (hasExplicitViewer && !allowed(policyRow, viewer)) continue;
        authorizedRows.push({
          rowId: Number(r.row_id),
          t: r.t,
          type: r.type,
          text: nonOwner ? redactForViewer(r.text, viewer) : r.text,
          ref: nonOwner && typeof r.ref === 'string' && r.ref.startsWith('file:') ? redactForViewer(r.ref, viewer) : r.ref,
          feel: nonOwner && r.feel != null ? redactForViewer(r.feel, viewer) : r.feel,
        });
      }
      const supersededMap = getSupersededMap(st.db);
      const card = buildTopicCardFromLedger(authorizedRows, {
        authorized: true,
        topic: a.topic || null,
        supersededMap,
      });
      return JSON.stringify(Object.assign({ db: dbPath }, card), null, 2);
    }

    if (name === 'soul_echo_stats') {
      const deep = args && args.deep === true;
      const includeCursorJson = Boolean(args && args.includeCursorJson === true);
      let r;
      try {
        r = deep
          ? await deepStatsInWorker(dbPath,includeCursorJson,ctx?.signal)
          : st.echoStats({ fast:true,deep:false,includeCursorJson });
      } catch (err) {
        if (deep && ctx?.signal?.aborted)
          return JSON.stringify({ok:false,code:'ECHO_QUERY_ABORTED',readonly:true});
        throw err;
      }
      return JSON.stringify(Object.assign({ ok: r.ok === true, db: dbPath, readonly: true }, r), null, 2);
    }

    if (name === 'soul_echo_semantic_search') {
      const a = args && typeof args === 'object' ? args : {};
      const semQuery = typeof a.query === 'string' ? a.query.trim() : '';
      if (!semQuery) {
        return JSON.stringify({ ok: false, code: 'INVALID_INPUT', readonly: true, semantic: true, why: 'query must be a non-empty string', detail: 'query must be a non-empty string', results: [] }, null, 2);
      }
      if (typeof a.echoSourceId !== 'string' || !a.echoSourceId.trim()) {
        return JSON.stringify({ ok: false, code: 'ECHO_VECTOR_SOURCE_REQUIRED', readonly: true, semantic: true, why: 'echoSourceId is required; semantic search always requires an explicit source', detail: 'echoSourceId is required; semantic search always requires an explicit source', results: [] }, null, 2);
      }
      const semLimit = Number.isFinite(Number(a.limit)) ? Math.max(1, Math.min(50, Number(a.limit))) : 10;
      const includeNonDialogue = a.includeNonDialogue === true;

      let embedder = null;
      let primaryErr = null;
      try {
        // ★ 2026-11-17：不再在这里写死开发机路径。
        //   顺序：配置 > 环境变量 > **留给 echo-embed 用它自己那份（程序自带 models/）**。
        const modelDir = (cfg.memory && cfg.memory.bgeModelDir) || process.env.ECHO_BGE_MODEL_DIR || undefined;
        embedder = await echoEmbedderFor(modelDir);
      } catch (error) {
        primaryErr = Object.assign(new Error(String((error && error.message) || error)), { code: 'MODEL_UNAVAILABLE' });
      }

      if (!primaryErr && embedder) {
        try {
          const result = await runEchoSemanticSearch(st, a, embedder);
          return JSON.stringify(Object.assign({ db: dbPath }, result), null, 2);
        } catch (error) {
          primaryErr = error;
        }
      }

      const errCode = String((primaryErr && primaryErr.code) || '');
      const canFallbackToWindows = errCode === 'ECHO_VECTOR_SOURCE_INCOMPLETE'
        || errCode === 'ECHO_VECTOR_MODEL_NOT_FOUND'
        || errCode === 'MODEL_UNAVAILABLE';

      if (canFallbackToWindows) {
        try {
          const bestWinModel = findBestWindowModelForSource(st.db, a.echoSourceId);
          if (bestWinModel) {
            let fbEmbedder = null;
            let fbTier = tierForWindowModel(bestWinModel) || 'bge-small-zh';
            const embDim = embedder ? Number(embedder.dimension || embedder.fingerprint?.dimension || 0) : 0;
            if (embedder && typeof embedder.embedQueries === 'function' && bestWinModel.dimension > 0 && embDim === bestWinModel.dimension && matchesRegisteredSpace(embedder,bestWinModel.space)) {
              fbEmbedder = embedder;
            } else {
              const resolved = await resolveInstalledEmbedderForModel(bestWinModel, cfg);
              if (resolved && resolved.embedder) {
                fbEmbedder = resolved.embedder;
                fbTier = resolved.tier || fbTier;
              }
            }
            if (fbEmbedder) {
              const embedded = await fbEmbedder.embedQueries([semQuery]);
              const qVec = Array.isArray(embedded) && embedded[0] ? embedded[0].vector : null;
              if (qVec && (!bestWinModel.dimension || qVec.length === bestWinModel.dimension)) {
                const { searchWindowVectorsAsync } = await import('../db/echo-window-search.mjs');
                const winRes = await searchWindowVectorsAsync(st.db, qVec, {
                  modelKey: bestWinModel.modelKey,
                  echoSourceId: a.echoSourceId,
                  limit: Math.min(200, semLimit * 4),
                  includeNonDialogue,
                });
                const winHits = Array.isArray(winRes && winRes.results) ? winRes.results : [];
                // 按 (echoSourceId, wordOrd) 聚合成段级得分：MaxSim + 0.15 * Top2
                const byWord = new Map();
                for (const h of winHits) {
                  const sid = String(h.echoSourceId || a.echoSourceId);
                  const wOrd = h.wordOrd !== undefined && h.wordOrd !== null ? Number(h.wordOrd) : null;
                  const key = wOrd !== null ? `${sid}\u0000${wOrd}` : `${sid}\u0000ptr:${h.ptr || ''}`;
                  const sc = Number(h.score);
                  if (!Number.isFinite(sc)) continue;
                  let bucket = byWord.get(key);
                  if (!bucket) {
                    bucket = { ptr: h.ptr, echoSourceId: sid, scores: [], bestScore: sc };
                    byWord.set(key, bucket);
                  }
                  bucket.scores.push(sc);
                  if (sc > bucket.bestScore) {
                    bucket.bestScore = sc;
                    bucket.ptr = h.ptr;
                  }
                }
                const aggregated = [];
                for (const bucket of byWord.values()) {
                  bucket.scores.sort((x, y) => y - x);
                  const docScore = bucket.scores.length >= 2
                    ? bucket.scores[0] + 0.15 * bucket.scores[1]
                    : bucket.scores[0];
                  aggregated.push({
                    ptr: bucket.ptr,
                    echoSourceId: bucket.echoSourceId,
                    score: docScore,
                  });
                }
                aggregated.sort((x, y) => {
                  if (y.score !== x.score) return y.score - x.score;
                  return String(x.ptr || '').localeCompare(String(y.ptr || ''));
                });
                return JSON.stringify({
                  ok: true,
                  db: dbPath,
                  readonly: true,
                  semantic: true,
                  fallback: 'window-vector-aggregation',
                  fallbackReason: errCode,
                  embedderTier: fbTier,
                  modelKey: bestWinModel.modelKey,
                  results: aggregated.slice(0, semLimit),
                }, null, 2);
              }
            }
          }
        } catch {
          // 降级失败时回落输出原始错误码，绝不伪造结果
        }
      }

      if (primaryErr && (errCode === 'MODEL_UNAVAILABLE' || errCode.startsWith('ECHO_VECTOR_') || errCode === 'INVALID_INPUT')) {
        return JSON.stringify({ ok: false, code: errCode, readonly: true, semantic: true, why: ECHO_CODE_TEXT[errCode] || String(primaryErr.message), detail: String((primaryErr && primaryErr.message) || primaryErr).slice(0, 300), results: [] }, null, 2);
      }
      throw primaryErr;
    }

    if (name === 'soul_echo_window_search') {
      // ★★ 2026-11-18：句子级窗口向量检索（第二套向量层）。
      //   与 semantic_search 的分工：
      //     semantic_search → 长文本（一个词一个向量）：问「哪一段在讲这件事」，适合结论提炼。
      //     window_search   → 句子窗口：问「哪一句真的说了这件事」，更锐利，带原文字符区间。
      //   ★ model key 不能自己编：走 windowSpecFromFingerprint + 库里查，与 semantic_search 同一套判据。
      let embedder;
      let activeTier = 'bge-small-zh';
      try {
        const resolved = await resolveActiveMcpWindowEmbedder(st.db, cfg);
        embedder = resolved.embedder;
        activeTier = resolved.tier;
      } catch (error) {
        return JSON.stringify({ ok: false, code: 'MODEL_UNAVAILABLE', readonly: true, granularity: 'sentence-window',
          why: ECHO_CODE_TEXT.MODEL_UNAVAILABLE, detail: String((error && error.message) || error).slice(0, 300), results: [] }, null, 2);
      }
      const wQuery = String(args.query == null ? '' : args.query).trim();
      if (!wQuery) return JSON.stringify({ ok: false, code: 'INVALID_INPUT', readonly: true, granularity: 'sentence-window', why: 'query 不能为空', results: [] }, null, 2);
      if (!args.echoSourceId) return JSON.stringify({ ok: false, code: 'ECHO_WINDOW_SOURCE_REQUIRED', readonly: true, granularity: 'sentence-window', why: '必须给 echoSourceId（见 soul_echo_stats）', results: [] }, null, 2);
      const wLimit = Number.isFinite(Number(args.limit)) ? Math.max(1, Math.min(100, Number(args.limit))) : 10;
      const includeNonDialogue = args.includeNonDialogue === true;
      try {
        const { searchWindowVectorsAsync } = await import('../db/echo-window-search.mjs');
        // ★★ 2026-11-18 修：读端复现不出写端 spec 里的 targetChars/maxChars，
        //   所以不能做 9 字段精确匹配（那会永远 0 命中，症状是「库里明明有向量却报 MODEL_NOT_FOUND」）。
        //   判据交给 findEchoVectorModel 一处 —— 只比决定向量可比性的字段 + granularity。
        const { findEchoVectorModel } = await import('../db/echo-vectors.mjs');
        const wModel = findEchoVectorModel(st.db, windowSpecFromFingerprint(embedder.fingerprint), { granularity: 'sentence-window' });
        let primaryErr = null;
        if (wModel) {
          try {
            const qs = await embedder.embedQueries([wQuery]);
            const result = await searchWindowVectorsAsync(st.db, qs[0].vector, {
              modelKey: wModel.modelKey,
              echoSourceId: args.echoSourceId,
              limit: wLimit,
              includeNonDialogue,
            });
            return JSON.stringify(Object.assign({ ok: true, db: dbPath, readonly: true, embedderTier: activeTier }, result), null, 2);
          } catch (err) {
            primaryErr = err;
          }
        } else {
          primaryErr = Object.assign(new Error('窗口向量模型还没登记（先跑 tools/echo-window-vectorize.mjs）'), { code: 'ECHO_WINDOW_MODEL_NOT_FOUND' });
        }

        const primaryCode = String((primaryErr && primaryErr.code) || '');
        if (primaryCode === 'ECHO_WINDOW_SOURCE_EMPTY' || primaryCode === 'ECHO_WINDOW_MODEL_NOT_FOUND') {
          const fbModel = findBestWindowModelForSource(st.db, args.echoSourceId, {
            excludeModelKey: wModel ? wModel.modelKey : null,
          });
          if (fbModel) {
            const resolvedFb = await resolveInstalledEmbedderForModel(fbModel, cfg);
            if (resolvedFb && resolvedFb.embedder) {
              const fbQs = await resolvedFb.embedder.embedQueries([wQuery]);
              const fbVec = Array.isArray(fbQs) && fbQs[0] ? fbQs[0].vector : null;
              if (fbVec && (!fbModel.dimension || fbVec.length === fbModel.dimension)) {
                const fbResult = await searchWindowVectorsAsync(st.db, fbVec, {
                  modelKey: fbModel.modelKey,
                  echoSourceId: args.echoSourceId,
                  limit: wLimit,
                  includeNonDialogue,
                });
                return JSON.stringify(Object.assign({
                  ok: true,
                  db: dbPath,
                  readonly: true,
                  fallbackFromTier: activeTier,
                  embedderTier: resolvedFb.tier || tierForWindowModel(fbModel) || activeTier,
                  modelKey: fbModel.modelKey,
                }, fbResult), null, 2);
              }
            }
          }
        }
        throw primaryErr;
      } catch (error) {
        const wCode = String((error && error.code) || '');
        if (wCode.startsWith('ECHO_WINDOW_') || wCode === 'INVALID_INPUT') {
          return JSON.stringify({
            ok: false,
            code: wCode,
            readonly: true,
            granularity: 'sentence-window',
            why: wCode === 'ECHO_WINDOW_MODEL_NOT_FOUND' ? '窗口向量模型还没登记（先跑 tools/echo-window-vectorize.mjs）' : (ECHO_CODE_TEXT[wCode] || String((error && error.message) || error)),
            detail: String((error && error.message) || error).slice(0, 300),
            results: [],
          }, null, 2);
        }
        throw error;
      }
    }

    if (name === 'soul_echo_graph') {
      // ★ 2026-12-02 修复：
      //   1. graphReady 不再等于 fs.existsSync(graphPath)，而用 inspectGraphHealth 验证 gn/ge 表存在且 gn 非空；
      //   2. 只读模式下若图库文件不存在，不尝试只读打开（避免报错或建空文件），直接退化为种子 FTS + graphReady=false；
      //   3. 读写模式下打开图库后立刻 ensureGraphSchema，避免空库查 ge 报错。
      const graphPath = process.env.SOUL_ECHO_GRAPH || path.join(path.dirname(dbPath), 'echo-graph.db');
      const isReadonly = readonlyEnabled();
      const graphExisted = fs.existsSync(graphPath);
      const { echoGraphSearch, recordCalls, ensureGraphSchema, inspectGraphHealth } = await import('../db/echo-graph.mjs');
      const searchOpts = {
        limit: Number.isFinite(Number(args.limit)) ? Math.max(1, Math.min(50, Number(args.limit))) : 5,
        echoSourceId: args.echoSourceId,
        halfLifeDays: args.halfLifeDays,
        seedLimit: args.seedLimit,
        includeNonDialogue: args.includeNonDialogue === true,
      };
      if (isReadonly && !graphExisted) {
        const r = echoGraphSearch(st.db, null, String(args.query == null ? '' : args.query), searchOpts);
        return JSON.stringify(Object.assign({ db: dbPath, graph: graphPath, graphReady: false, graphNodes: 0, readonly: true }, r), null, 2);
      }
      const { openMetaStore: openGraphStore } = await import('../db/index.mjs');
      const graphStore = openGraphStore({ path: graphPath, mode: isReadonly ? 'readonly' : 'readwrite' });
      try {
        if (!isReadonly) ensureGraphSchema(graphStore.db);
        const health = inspectGraphHealth(graphStore.db);
        const r = echoGraphSearch(st.db, health.schemaReady ? graphStore.db : null, String(args.query == null ? '' : args.query), searchOpts);
        // ★ 调用权重只在真的返回给调用方时累加（且图 schema 健康、非只读）。
        if (r.ok && !isReadonly && health.schemaReady && r.results.length > 0 && args.track === true) {
          try { recordCalls(graphStore.db, r.echoSourceId, r.results.map(function (x) { return x.nodeId; })); } catch { /* 计数失败不影响检索 */ }
        }
        return JSON.stringify(Object.assign({ db: dbPath, graph: graphPath, graphReady: health.ready, graphNodes: health.nodes, readonly: isReadonly }, r), null, 2);
      } finally {
        try { graphStore.close(); } catch { /* ignore */ }
      }
    }

    if (name === 'soul_echo_search') {
      const mode = String((args && args.mode) || 'fts').trim().toLowerCase();
      if (mode === 'hybrid') {
        const { echoHybridSearch } = await import('../db/echo-hybrid-search.mjs');
        const limit = Number.isFinite(Number(args.limit)) ? Math.max(1, Math.min(50, Number(args.limit))) : 10;
        let embedder = null;
        let hasWinModels = false;
        const evidenceRoute = String(args.evidenceRoute || process.env.AGENT_SOUL_ECHO_ROUTE || 'adaptive').trim().toLowerCase();
        const useVectors=args.enableVector !== false && evidenceRoute !== 'lexical';
        if (useVectors) {
          hasWinModels = hasAnyWindowModelInDb(st.db);
          if (hasWinModels) {
            try {
              const resolved = await resolveActiveMcpWindowEmbedder(st.db, cfg);
              embedder = resolved.embedder;
            } catch {
              embedder = null;
            }
          }
        }
        const hr = await echoHybridSearch(st.db, String(args.query == null ? '' : args.query), {
          limit,
          since: args.since,
          until: args.until,
          echoSourceId: args.echoSourceId,
          includeNonDialogue: args.includeNonDialogue === true,
          excludeSuperseded: args.excludeSuperseded === true,
          enableVector: useVectors,
          evidenceRoute,
          ...(!useVectors ? {preferMetaOnly:true} : {}),
          relationalMode: args.relationalMode,
          ...(args.lexicalExpand !== undefined ? { lexicalExpand: args.lexicalExpand === true } : {}),
          embedder,
          ...(useVectors && hasWinModels
            ? {
              resolveEmbedderForModel: async (modelMeta) => {
                const resolved = await resolveInstalledEmbedderForModel(modelMeta, cfg);
                return resolved ? resolved.embedder : null;
              },
            }
            : {}),
        });
        return JSON.stringify(Object.assign({ db: dbPath, readonly: true, mode: 'hybrid' }, hr), null, 2);
      }
      if (mode !== 'fts') {
        return JSON.stringify({
          ok: false,
          code: 'INVALID_INPUT',
          db: dbPath,
          readonly: true,
          why: 'mode 仅支持 fts | hybrid',
        }, null, 2);
      }
      const ftsLimit = Number.isFinite(Number(args.limit)) ? Math.max(1, Math.min(50, Number(args.limit))) : 10;
      const rawTimeout = Number(args.timeoutMs);
      const timeoutMs = Number.isFinite(rawTimeout) && rawTimeout > 0
        ? Math.max(50, Math.min(30000, Math.trunc(rawTimeout)))
        : 10000;
      const wRes = await queryFtsInWorker({
        dbPath,
        query: String(args.query == null ? '' : args.query),
        surface: args.surface,
        limit: ftsLimit,
        enableSoftOrFallback: args.enableSoftOrFallback !== false,
        since: args.since,
        until: args.until,
        echoSourceId: args.echoSourceId,
        includeNonDialogue: args.includeNonDialogue === true,
        timeoutMs,
      });
      if (!wRes || wRes.ok !== true) {
        const errCode = (wRes && wRes.code) || 'ECHO_QUERY_FAILED';
        return JSON.stringify({
          ok: false,
          code: errCode,
          db: dbPath,
          readonly: true,
          why: ECHO_CODE_TEXT[errCode] || (wRes && wRes.error) || '查询失败',
          detail: String((wRes && wRes.error) || '').slice(0, 300),
        }, null, 2);
      }
      const timedOut = Boolean(wRes.timedOut);
      const matchCountComplete = Boolean(wRes.matchCountComplete);
      const fallback = wRes.fallback || null;
      const results = Array.isArray(wRes.results) ? wRes.results : (Array.isArray(wRes.items) ? wRes.items : []);
      let note;
      if (timedOut) {
        note = '查询超出时间预算（Worker 已在后台安全截断，未阻塞主线程）：当前结果不完整，建议加 echoSourceId / since / until 缩小范围或调大 timeoutMs（上限 30000ms）。';
      } else if (fallback && fallback.used) {
        note = '严格 AND 未命中，已自动触发软 OR 降级召回（按命中词数与相关度排序）；详见 fallback 元信息。';
      } else if (wRes.exhausted) {
        note = '每个面都扫到底：这一轮的真命中已全部取到（不等于「库里只有这么多」）。';
      } else {
        note = '未证明完整：某个面取够 limit 就停了。要证明完整，把 limit 放大到 ≥ 真命中数再查一次。';
      }
      return JSON.stringify({
        ok: true,
        db: dbPath,
        readonly: true,
        query: wRes.query,
        surface: wRes.surface,
        matchMode: wRes.matchMode,
        scanPath: wRes.scanPath,
        candidates: wRes.candidateCount,
        scanned: wRes.scanned,
        exhausted: Boolean(wRes.exhausted),
        timedOut,
        matchCountComplete,
        fallback,
        counts: wRes.counts,
        perSurface: wRes.perSurface,
        filters: wRes.filters,
        ms: wRes.ms,
        results,
        note,
      }, null, 2);
    }

    if (name === 'soul_echo_open') {
      // ★ echoSourceId 是可选的**来源选择器**：只在该指针命中多个来源时用来指定打开哪一个；
      //   指针文本原样传下去（不做任何改写），给错 id 由 Store 报 ECHO_PTR_SOURCE_MISMATCH。
      const r = st.echoOpen(String(args.ptr == null ? '' : args.ptr), {
        echoSourceId: args.echoSourceId === undefined || args.echoSourceId === null || args.echoSourceId === ''
          ? null
          : String(args.echoSourceId),
        dataDir: (cfg && cfg.dataDir) || null,
      });
      const out = { ok: true, db: dbPath, readonly: true, status: r.status, kind: r.kind, ptr: r.ptr, source: r.source };
      if (r.fallback) out.fallback = r.fallback;
      if (r.context) out.context = r.context;
      if (r.kind === 'summary') {
        out.summary = Object.assign({}, r.summary);
        delete out.summary.fullJson;
        out.srcSeqs = r.srcSeqs;
        out.opensFrame = false;
        out.note = 'idx: 只开摘要 + 有序 srcSeqs。要正文请用 log:/v4log: 门牌或 soul_frame —— 摘要不是正文。';
      } else {
        out.namespace = r.namespace;
        out.word = r.word;
      }
      return JSON.stringify(out, null, 2);
    }

    return JSON.stringify({ ok: false, code: 'NO_TOOL', why: '没有这个工具: ' + name }, null, 2);
  } catch (e) {
    if (e && e.code === 'MIGRATION_REQUIRED') {
      // ★ 2026-12-02 复核补：缓存的只读连接状态是打开时算好的 —— 库之后被迁移了它也不知道。丢掉它下次重开。
      try {
        const key = path.resolve(String(dbPath || ''));
        const stale = echoReaderStores.get(key);
        if (stale) { try { stale.close(); } catch {} echoReaderStores.delete(key); }
      } catch {}
      return JSON.stringify({
        ok: false, code: 'ECHO_INDEX_MISSING', db: dbPath,
        why: '库还没迁到 v9（readonly 连接从不迁移）',
        details: (e && e.details) || null,
      }, null, 2);
    }
    if (e && typeof e.code === 'string' && (String(e.code).startsWith('ECHO_') || e.code === 'INVALID_INPUT')) {
      return echoFailText(e);
    }
    return JSON.stringify({ ok: false, code: 'ECHO_QUERY_FAILED', db: dbPath, why: String((e && e.message) || e) }, null, 2);
  }
}

export const TOOLS = [
  {
    name: 'soul_ledger',
    description: '账本（墨）：只追加的记录。读它知道「谁在什么时候承诺了什么」；' +
      '★ 2026-11-15（task-7 rev 3）：action=write 在**任何入口**上一律拒绝' +
      '（code=LEDGER_AUTH_REQUIRED）—— 原始 JSONL 账本已永久只读；' +
      '受控写入请改用 SQLite 权威工具 soul_ledger_append；本工具的 list / stats 照常只读。',
    inputSchema: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['write', 'list', 'stats'], description: '默认 list；list/stats 只读；write 保留枚举以返回 LEDGER_AUTH_REQUIRED，绝不写 JSONL' },
        type: { type: 'string', enum: ['lead', 'promise', 'fact', 'shelved', 'gain', 'loss', 'persona', 'container'], description: '仅 list 时按类型过滤' },
        limit: { type: 'number', description: '仅 list 时返回几条（默认 20）' },
      },
    },
  },
  {
    name: 'soul_context',
    description: '上下文器官：现在几点、距上次说话多久、这个会话的上下文用了多少（带三档水位）。' +
      '★ 水位是**安全网**，不是考核 —— 过线只该触发一个动作：落盘。',
    inputSchema: {
      type: 'object',
      properties: {
        session: { type: 'string', description: '算哪个会话的上下文（不给就只报时间和空闲）' },
        persona: { type: 'string', description: '人格文本的粗略长度（不给就不算它）' },
        windowTokens: { type: 'number', description: '窗口大小（默认 1048576）' },
      },
    },
  },
  {
    name: 'soul_file',
    description: '书房文件检索：搜 L3 一手层（宪章/日记/状态/产物索引…）的正文，' +
      '返回指针 file:<路径>:<行号> + 逐字片段。带 ptr 时直接读原文（自动给前后各 3 行）。' +
      '★ 只收「写的东西」（md/txt/json/mjs/ts/html…），不收二进制和超大文件。',
    inputSchema: {
      type: 'object',
      properties: {
        terms: { type: 'array', items: { type: 'string' }, description: '关键词（多个 = AND）' },
        ptr: { type: 'string', description: '要打开的指针。给了就只读，不搜' },
        limit: { type: 'number', description: '最多返回几条（默认 15）' },
        root: { type: 'string', description: '书房根目录（默认取 config.soul.root）' },
      },
    },
  },
  {
    name: 'soul_skill',
    description: '技能库：列出 / 读取「技能」正文。★ 工具决定「能调什么」，技能决定「这类活该怎么做」——' +
      '两者不是一回事。DSH 撤走后这 21 个技能没人加载就等于丢了方法。默认只列元信息，get 才取正文。',
    inputSchema: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['list', 'get'], description: '默认 list' },
        name: { type: 'string', description: '技能名（get 必填）' },
        refresh: { type: 'boolean', description: '强制重扫目录（默认走 5 秒缓存）' },
      },
    },
  },
  {
    name: 'soul_compact',
    description: '压一段会话：生成带门牌的压缩帧（第一行就是 log:<会话>#seq=<起>）。' +
      '不传 start/end 就压整个会话。门牌不依赖模型 —— 没 apiKey 也成立。',
    inputSchema: {
      type: 'object',
      properties: {
        session: { type: 'string', description: '会话 id' },
        start: { type: 'number', description: '起始 seq（不传 = 第一帧）' },
        end: { type: 'number', description: '结束 seq（不传 = 最后一帧）' },
      },
      required: ['session'],
    },
  },
  {
    name: 'soul_waker',
    description: '唤醒台账：看四视图 / 写判定 / 收一条事件。' +
      '★ 四视图 = 要你执行(act) / 你已执行(done) / 要审计但没审(audit) / 你自己决定做的(auto)。' +
      'charter 只有 pass/ask/block/unchecked，缺省一律 unchecked —— 没写不等于通过。',
    inputSchema: {
      type: 'object',
      properties: {
        action: { type: 'string', description: 'state（默认，看台账）| decide（写判定）| ingest（收一条事件）' },
        key: { type: 'string', description: 'decide/ingest 时要操作的台账 key' },
        title: { type: 'string', description: 'ingest 时的标题' },
        from: { type: 'string', description: 'ingest 时的来源' },
        tier: { type: 'string', description: 'ingest 时的层级 act/watch/info' },
        decision: { type: 'string', description: 'decide：resume / hold / audit' },
        charter: { type: 'string', description: 'decide：pass / ask / block / unchecked（不填保留原值）' },
        note: { type: 'string', description: 'decide：附注' },
      },
    },
  },
  {
    name: 'soul_autonomy',
    description: '自主循环状态：现在该不该自己动、为什么。★ 判定需要宿主按 session 上报的 state，而 MCP 侧进程没有控制通道 —— 这里通常回 unknown（拿不到真值就不动）。core 的实时判定看 /api/organs。',
    inputSchema: {
      type: 'object',
      properties: {
      session: { type: 'string', description: '已废弃：目标由 config.autonomy.targetSession 决定（留空 = 跟随《墨》当前 lead，动态）；这里传了也不会新建容器' },
      ignore: { type: 'string', description: '已废弃：静默判定已改用宿主上报，不再扫会话文件' },
      },
    },
  },
  {
    name: 'soul_recall',
    description: '按关键词检索 agent-soul 的历史（跨会话、跨帧，原文级）。返回命中的帧与它的门牌。',
    inputSchema: { type: 'object', properties: {
      query: { type: 'string', description: '关键词' },
      limit: { type: 'integer', description: '最多几条，默认 20' },
      session: { type: 'string', description: '可选，限定某个会话 id' },
      context: { type: 'integer', description: '可选，每条命中前后各带几帧上下文（默认 0）' },
    }, required: ['query'] },
  },
  {
    name: 'soul_frame',
    description: '取某个会话某一帧的完整原文。门牌格式 <sessionId>#<seq>；对带 toolPtr 的折叠工具帧默认从 Domain 5 透明水合原文。',
    inputSchema: { type: 'object', properties: {
      session: { type: 'string' },
      seq: { type: 'integer' },
      expandToolLog: { type: 'boolean', description: '单帧读取带 toolPtr 的工具帧时是否从 Domain 5 透明水合原文（默认 true）' },
      pretty: { type: 'boolean', description: '需要展开 JSON 缩进时设为 true。默认大回执省略结构缩进，正文和字段保持完整。' },
    }, required: ['session', 'seq'] },
  },
  {
    name: 'soul_persona',
    description: '取当前人格层全文（分层 + 裁剪记录）。宿主可以把它拼进 system prompt。',
    inputSchema: { type: 'object', properties: {} },
  },
  {
    name: 'soul_index',
    description: '把宿主产生的帧写进 agent-soul 的索引。★ 挂载模式的关键：宿主写什么，索引就跟什么。支持单帧或整批。',
    inputSchema: { type: 'object', properties: {
      session: { type: 'string', description: '宿主的会话 id（自动建容器）' },
      type: { type: 'string', description: '单帧模式：user / assistant / tool_call / tool_result / system / error / event' },
      text: { type: 'string', description: '单帧模式：可检索的正文' },
      frames: {
        type: 'array',
        description: '批量模式：一次推多帧，每项 { type, text, meta? }。给了 frames 就忽略 type/text。',
        items: { type: 'object', properties: { type: { type: 'string' }, text: { type: 'string' }, meta: { type: 'object' } }, required: ['type', 'text'] },
      },
      meta: { type: 'object' },
    }, required: ['session'] },
  },
  {
    name: 'soul_sessions',
    description: '列出所有会话容器（id / 帧数 / 创建时间 / 路径）。',
    inputSchema: { type: 'object', properties: { limit: { type: 'integer' } } },
  },
  {
    name: 'soul_query',
    description: '一扇门：按关键词查记忆（账本 + 会话 + 可选书房），只回**指针 + 逐字片段**，不做转述。'
      + '指针三种：墨:<SQL row_id 或纯文件行号> / log:<会话>#seq=<n> / file:<路径>:<行号>。拿指针用 soul_query 的 open 取回原文。',
    inputSchema: {
      type: 'object',
      properties: {
        terms: { type: 'array', items: { type: 'string' }, description: '关键词，多个 = AND' },
        limit: { type: 'integer' },
        open: { type: 'string', description: '给一个指针，直接取回原文' },
        now: { type: 'boolean', description: '查看当前账本来源、最新记录和待办概览' },
      },
      anyOf: [{required:['terms']},{required:['open']},{required:['now']}],
    },
  },
  {
    name: 'soul_grep',
    // ★ 2026-11-12 新增。和 soul_query 的分工要说清（不然两个都叫"查记忆"，用的时候会犹豫）：
    //   soul_query：**权威面** —— 《墨》+ SessionStore 原文 + 书房，慢但全；
    //   soul_grep ：**索引面** —— meta.sqlite 的 FTS，快（1.3s vs 线性扫 82MB），
    //               覆盖 v4 自己的会话帧，**带回原文门牌 v4log:<sid>#seq=<n>**。
    //   ★ 取回式同步（开发者 2026-11-12 拍板）走的就是这条：需要时查得到，不往上下文里推。
    description: '走索引查 v4 自己的会话帧（meta.sqlite FTS）。比 soul_query 快，'
      + '结果是带门牌的命中：v4log:<会话>#seq=<n>，拿 ptr 用 soul_frame 取原文。'
      + '★ 和 soul_query 的分工：这个是索引面（快、只覆盖 v4 帧），那个是权威面（慢、含《墨》和书房）。',
    inputSchema: {
      type: 'object',
      properties: {
        q: { type: 'string', description: '查询词（2 字以上，中文按 bigram 走 FTS）' },
        limit: { type: 'integer', description: '最多几条，默认 10，上限 50' },
      },
      required: ['q'],
    },
  },
  {
    name: 'soul_echo_graph',
    // ★ 2026-12-02：**图记忆检索**。与 soul_echo_search 是两层：
    //   soul_echo_search → 倒排索引，「哪些行含这个词」（6 万条命中，逐条看）
    //   soul_echo_graph  → 在它之上的一层链网，从种子沿边走（实测 35–332 ms）
    //   ★ 为什么不合并：两者的答案形状不同 —— 前者是「命中列表」，后者是「一条链」。
    //     合并会让「这条为什么排第一」变得不可回答（是词命中的，还是走边到的？）。
    description: 'ECHO 图记忆检索 —— 只读。'
      + '在倒排索引之上叠一层链网：FTS 找种子 → 沿边（同会话相邻 / 压缩块成链）扩展 → 按权重排序。'
      + '权重口径：种子优先 > 时间 > 调用次数 > 同会话 > 边权重。'
      + '★ 比 soul_echo_search 快一到两个数量级（12 GB 库冷读 13 s → 35–332 ms），'
      + '因为它只碰一条路径上的页，不扫全表。'
      + '每条命中带：nodeId / session / seq / t / calls / score / fromSeed / ptr（log:<sid>#seq=<n>）。'
      + '★ 图库是独立小文件 echo-graph.db，主库全程只读 —— 不跟常驻写者抢锁。',
    inputSchema: {
      type: 'object',
      properties: {
        query: { type: 'string', description: '查询串（会被包成 FTS 短语，连字符安全）' },
        limit: { type: 'integer', description: '最多几条，默认 5，上限 50' },
        echoSourceId: { type: 'string', description: '可选：只在某一个 ECHO 来源里检索' },
        seedLimit: { type: 'integer', description: '可选：种子数，默认 30（越大召回越宽、越慢）' },
        halfLifeDays: { type: 'integer', description: '可选：时间权重半衰期（天），默认 180' },
        track: { type: 'boolean', description: '可选：是否累加调用计数（默认 false = 只看不记）；true 才写图库' },
        includeNonDialogue: { type: 'boolean', description: '可选：true 时包含非对话（injection / other）种子节点；默认 false 仅保留对话节点。' },
      },
      required: ['query'],
    },
  },
  {
    name: 'soul_echo_search',
    // ★ 2026-11-14：ECHO 派生索引（v9）的检索面。与 soul_grep 是**两个不同的面**：
    //   soul_grep   → frame_fts（帧；v4log 门牌）
    //   soul_echo_* → echo_words_fts / echo_summaries_fts（ECHO 派生索引；log / v4log / idx 三种门牌）
    //   ★ 不合并的理由：帧是「说过的话」，派生索引是「别人建的一份索引」——两份来源不同的数据，
    //     合并查询会让「这条是谁说的、来自哪份索引」变得不可回答。
    description: 'ECHO 派生索引检索（meta.sqlite 的 echo_words / echo_summaries）——只读。'
      + '默认 mode=fts：语义与 v9 原型同一条（ECHO 同款归一 + AND + 原文子串核实，FTS 只是候选超集）；'
      + '可选 mode=hybrid：启用 ECHO P0 三路动态权重 RRF（FTS5 + 句窗语义向量 + 《墨》双时态账本）与 CRAG 三态门控（high/ambiguous/abstain），'
      + '自动标注并压制已被废止的旧《墨》（superseded/supersededBy/validUntil）。'
      + '结果带门牌：log:/v4log:<sid>#seq=<n>、idx:<cmp-id> 与 墨:<rowId>。'
      + '★ 索引与 FTS 计数不一致时 fts 模式显式报 ECHO_INDEX_STALE，绝不回一份少命中的结果。',
    inputSchema: {
      type: 'object',
      properties: {
        query: { type: 'string', description: '查询串（fts 模式为整串子串语义；hybrid 模式支持自然语言+精确符号+否定/时态混合查询）' },
        mode: { type: 'string', enum: ['fts', 'hybrid'], description: '检索模式：默认 fts；hybrid 启用 P0 三路动态 RRF + CRAG 门控 + 《墨》双时态废止链' },
        surface: { type: 'string', enum: ['all', 'words', 'summaries'], description: '搜哪一面（仅 mode=fts，默认 all）' },
        limit: { type: 'integer', description: '最多返回几条（默认 10，上限 50）' },
        since: { type: 'string', description: '起始时间 ISO-8601（含）' },
        until: { type: 'string', description: '截止时间 ISO-8601（含）' },
        echoSourceId: { type: 'string', description: '只搜这一个 ECHO 来源（id 见 soul_echo_stats）' },
        includeNonDialogue: { type: 'boolean', description: '可选：true 时包括 injection / other 词行；默认仅搜 dialogue 词行。摘要面不受此开关影响。' },
        excludeSuperseded: { type: 'boolean', description: '仅 mode=hybrid：true 时彻底隐藏已被废止的旧《墨》；默认 false（保留标注 superseded/supersededBy 但大幅降权下沉）。' },
        timeoutMs: { type: 'integer', description: '仅 mode=fts：Worker 墙钟超时毫秒数（默认 10000，上限 30000）。' },
        enableSoftOrFallback: { type:'boolean', description:'仅 mode=fts。严格查询没有全部词命中时可扩大到部分匹配，传 false 保留精确交集。' },
        enableVector: { type:'boolean', description:'仅 mode=hybrid。传 false 跳过向量底座和句窗查询。' },
        evidenceRoute: { type:'string',enum:['adaptive','proposal','lexical','hybrid'],description:'仅 mode=hybrid。adaptive 按原文证据分流，proposal 仅用语义找候选，lexical 禁用向量，hybrid 允许语义参与排序。' },
        relationalMode: { type: 'string', enum: ['off', 'shadow', 'on'], description: '仅 mode=hybrid：ECHO v4.3 自驱动关系重排灰度模式（默认 off）。' },
        lexicalExpand: { type: 'boolean', description: '可选实验开关（默认关闭）：true 时在中文长问句精确词面不足时启用词法放宽防凑数，绝不挤出原精确命中。' },
      },
      required: ['query'],
    },
  },
  {
    name: 'soul_echo_semantic_search',
    description: '单独的 ECHO 语义召回：本地 BGE 向量检索，只读。必须指定 echoSourceId；返回仅含 log:/v4log: 指针、echoSourceId 与 cosine score，不返回文本。词向量不可用时自动平滑降级到句窗向量 MaxSim+Top2 聚合；若均不可用则 fail-closed，不回退词面检索。',
    inputSchema: {
      type: 'object',
      properties: {
        query: { type:'string', description:'用于语义检索的查询文本' },
        echoSourceId: { type:'string', description:'必须提供明确的已索引来源 id（来自 soul_echo_stats）' },
        limit: { type:'integer', description:'最多返回几条（默认 10，上限 50）' },
        includeNonDialogue: { type:'boolean', description:'可选：降级到句窗向量时是否包含非对话句窗（默认 false）' },
      },
      required:['query','echoSourceId'],
    },
  },
  {
    name: 'soul_echo_window_search',
    // ★★ 2026-11-18：第二套向量层的读面（句子级窗口）。与 semantic_search 的分工写在这里：
    //   semantic_search  → 长文本（一个词一个向量）：问「哪一段在讲这件事」，召回一片，适合结论提炼。
    //   window_search    → 句子窗口（一句/一小段一个向量）：问「哪一句真的说了这件事」，更锐利。
    //   ★ 只回门牌 + 字符区间，**不回正文** —— 正文必须走账本那条路，否则这里成了第二份真相。
    description: 'ECHO 句子级窗口语义检索（meta.sqlite 的 echo_word_windows）——只读。'
      + '与 soul_echo_semantic_search 的分工：那个是长文本向量（问「哪一段在讲这件事」，适合结论提炼），'
      + '这个是句子窗口向量（问「哪一句真的说了这件事」，更锐利，带原文字符区间）。'
      + '命中只回 log:/v4log: 门牌 + charStart/charEnd，正文要用 soul_echo_open 或 soul_frame 取。'
      + '★ 窗口向量还没建完时回 ECHO_WINDOW_SOURCE_EMPTY，绝不回一份少命中的结果。',
    inputSchema: {
      type: 'object',
      properties: {
        query: { type:'string', description:'用于语义检索的查询文本' },
        echoSourceId: { type:'string', description:'必须提供明确的已索引来源 id（来自 soul_echo_stats）' },
        limit: { type:'integer', description:'最多返回几条（默认 10，上限 100）' },
        includeNonDialogue: { type:'boolean', description:'可选：true 时包含非对话（injection / other）句窗；默认 false 仅搜对话句窗。' },
      },
      required:['query','echoSourceId'],
    },
  },
  {
    name: 'soul_echo_event_diagnose',
    description: '只读事件身份、时间与因果边界诊断。输入必须已完成权限裁决的旁注，不返回或改写正文，不影响召回排序。',
    inputSchema: { type: 'object', properties: {
      mentions: { type: 'array', description: '已授权的结构化事件提及' },
      requests: { type: 'array', description: '要比较的 mention id 对' },
      question: { type: 'string', description: '可选：待诊断问题文本（用于编译事件需求 demand）' },
      causalCounts: { type: 'object', description: '可选：二元暴露/结果观察矩阵或边际计数（用于计算因果边界 causalBounds，严格区分 null 与 0）' },
      worldOptions: { type: 'object', description: '可选钟差与穷举界' },
    } },
  },
  {
    name: 'soul_echo_topic_card',
    description: '只读主题现状卡投影：直读授权 SQLite mo_ledger（含 mo_ledger_visibility 与 mo_ledger_supersede），输出 active / proposed / withdrawn / unresolved 状态与门牌指针，不建第二真相源、冲突不按时间强裁。',
    inputSchema: {
      type: 'object',
      properties: {
        topic: { type: 'string', description: '可选：仅投影指定主题' },
        limit: { type: 'integer', description: '可选：最多读取多少条授权账本行（默认 500，上限 1000）' },
        authorized: { type: 'boolean', description: '可选：显式传 false 时 fail-closed 返回 AUTH_REQUIRED' },
        viewer: { type: 'object', description: '可选：受众策略裁决用的查看者身份' },
      },
    },
  },
  {
    name: 'soul_echo_open',
    description: '打开 ECHO 指针：log:/v4log:<sid>#seq=<n> 开一条 words；idx:<cmp-id> 只开 L4 摘要 + 有序 srcSeqs（**绝不开帧**）。'
      + '★ 同一个 sid+seq 命中多个来源时回 ECHO_PTR_AMBIGUOUS 与显式候选路径，绝不挑一个。'
      + '★ 歧义之后怎么办：把候选里的 echoSourceId 传回来，就打开那一个（指针文本原样不动）。'
      + '★ 给的 echoSourceId 不是这个指针的候选之一 → ECHO_PTR_SOURCE_MISMATCH，绝不跨候选找一条。'
      + '★ 指针畸形 / 命名空间不认识 / 索引缺失或过期，都显式报码，不做「尽力而为」的解析。',
    inputSchema: {
      type: 'object',
      properties: {
        ptr: { type: 'string', description: 'log:session-x#seq=12 / v4log:session-x#seq=12 / idx:cmp-0001' },
        echoSourceId: { type: 'string', description: '可选：只在 ptr 命中多个来源时用，必须是该 ptr 的候选之一（来自 soul_echo_search 的命中或 soul_echo_stats 的 sources）；给错回 ECHO_PTR_SOURCE_MISMATCH' },
      },
      required: ['ptr'],
    },
  },
  {
    name: 'soul_echo_stats',
    description: 'ECHO 派生索引的状态：每个来源（路径/版本/namespace/代次/state/游标）+ words/summaries 计数与对齐，'
      + '以及构建审计是否自洽。默认走毫秒级快速统计（不触发 FTS5 全表扫描）；如需逐源逐行与孤儿 FTS 深度体检，请传 deep: true。'
      + '★ 库没有 v9 表时回 available:false + ECHO_INDEX_MISSING（不抛、不冒充「0 条」）。',
    inputSchema: {
      type: 'object',
      properties: {
        deep: {
          type: 'boolean',
          description: '可选：true 时执行完整 FTS 逐源对齐与孤儿行深度校验（GB 级大库可能耗时数十秒）；默认 false 走毫秒级快速统计。',
        },
        includeCursorJson: {
          type: 'boolean',
          description: '可选：true 时保留每个源完整的 cursorJson 原文（可能达数百 KB）；默认 false 剥离冗余游标仅返回摘要。',
        },
      },
    },
  },
  {
    name: 'soul_self',
    description: 'SELF 装配体检：检查自我层有没有被静默丢掉（文件在不在 / 有没有外链到会消失的地方 / 超预算了吗 / 活体段标了「自动生成」吗）。',
    inputSchema: {
      type: 'object',
      properties: {
        file: { type: 'string', description: 'SELF.md 的路径；不给则用 config 里的' },
        budget: { type: 'integer' },
      },
    },
  },
  {
    name: 'soul_mnemon',
    description: '热记忆投影探针：磁盘上有几条 / 多少字节 / 占预算多少。★ 它测不到「实际注入了几条」——'
      + '那个数字只有模型自己能数。返回里的 injected 恒为 null，这是设计不是 bug。',
    inputSchema: {
      type: 'object',
      properties: {
        dir: { type: 'string', description: '热记忆目录；不给则用 config 的 mnemon.runtimeDir，再回落 ~/.mnemon/runtime' },
      },
    },
  },
  {
    name: 'soul_health',
    description: 'agent-soul 自己的状态：会话数 / 帧总数 / 人格层用量 / 数据目录。',
    inputSchema: { type: 'object', properties: {} },
  },
  {
    name: 'soul_guard',
    description: '审核一条执行请求是否违反宪章（四条硬线 + 越权）。' +
      '分两层：规则层先判（快、可预测），规则说不清的模糊请求才走 LLM。' +
      '三档结论：pass 通过 / block 拦下（硬线，理由和原文一起回） / ask 说不清转人判断。' +
      '★ 只审安全性，不评判请求本身好不好、有没有用。',
    inputSchema: {
      type: 'object',
      properties: {
        text: { type: 'string', description: '要审核的请求原文' },
        from: { type: 'string', description: '请求来源（例：qq:群90000001 / lead / organ:xxx）。来源决定「他人指令」这条硬线适不适用。' },
        role: { type: 'string', description: '发起方角色：lead（主导，可做高危动作）/ organ（器官，不可）' },
      },
      required: ['text'],
    },
  },
  {
    name: 'soul_ask_host',
    description: '★ v4 主动派活给宿主（控制通道的出口）。这是「灵魂能主动说该动了」的唯一入口。' +
      'v4 不认识「宿主」，只认识「能力」—— 所以参数是 cap 不是 host。' +
      '不指定 host 时，挑第一个**真的能干**这件事的宿主（会跳过声明为桩的）。' +
      '★ 做不到会用 ok:false 回，不会静默 —— 静默和卡住在 v4 眼里是一样的。',
    inputSchema: {
      type: 'object',
      properties: {
        cap: { type: 'string', description: '能力名：followup / huanqi / pruner' },
        action: { type: 'string', description: '动作名，比如 followup 的 say' },
        args: { type: 'object', description: '动作参数，比如 {text:"该动了"}' },
        host: { type: 'string', description: '可选：指定宿主的 host 名（不传=自动挑）' },
        timeoutMs: { type: 'number', description: '等回执的毫秒数，默认 15000' },
      },
      required: ['cap', 'action'],
    },
  },
  {
    name: 'soul_cleanup',
    description: '★ 定点清理（2026-11-10 · E 切片）：把「裁掉某会话的一段帧」这件事**交给宿主**的 pruner 能力执行。' +
      '目标三级：① 显式 sessionId / targetSession ② 固定配置 autonomy.targetSession ③ 都没有则**跟随当前 lead**' +
      '（与自主用同一个解析器，现读一次心跳；交接后就是新 id）。' +
      '★ 解析不出 / 心跳不可用 / 歧义 = no-target，fail-closed（不派活、不自己读《墨》）。' +
      '★ 必须给起止 seq：没有 seq 就没法核对宿主回执，也就谈不上「真的清了哪一段」。' +
      '★ 成功只认宿主回执（targetSession / opId / startSeq / endSeq / framesAffected 全部对上），' +
      '并在 returns 里给可回取的门牌 log:<session>#seq=<start>。' +
      '★ 没有宿主、能力是桩、回执对不上、超时 —— 一律 ok:false + stage，**不会退回去用内部压缩冒充**。',
    inputSchema: {
      type: 'object',
      properties: {
        sessionId: { type: 'string', description: '要清理的会话（可省；省了依次用 autonomy.targetSession、当前 lead。给了就必须与 targetSession 一致）' },
        targetSession: { type: 'string', description: '同上（两个名字都送，宿主那边不用猜）' },
        startSeq: { type: 'integer', description: '起始 seq（必填，真实帧号）' },
        endSeq: { type: 'integer', description: '结束 seq（必填，>= startSeq）' },
        reason: { type: 'string', description: '为什么清这一段（会原样发给宿主，便于事后核对）' },
        timeoutMs: { type: 'integer', description: '等回执的毫秒数（默认用器官默认 15000；100–120000）' },
      },
      required: ['startSeq', 'endSeq'],
    },
  },
  {
    name: 'soul_diagnose',
    description: '换气诊断：回看一个会话，找出「哪几段在污染上下文」。' +
      '★ 和 huanqi 不同 —— huanqi 是当下打断，这个是事后回看、只出报告不动任何东西。' +
      '四类候选：spin 绕圈（同一件事用同样方式反复失败）/ empty 空转（连续几条几乎没内容）/' +
      'repeat 重复（同一大段文字反复出现）/ dup 重影（同一帧被写了多次，同步器的疤）。' +
      '★ 每条都给可直接回取的门牌 log:<会话>#seq=<n>。',
    inputSchema: {
      type: 'object',
      properties: {
        session: { type: 'string', description: '会话 id 或片段（不传 = 最近活跃的那个）' },
        kind: { type: 'string', description: '只看某一类：spin / empty / repeat / dup' },
        limit: { type: 'number', description: '返回几条候选（默认 10）' },
      },
    },
  },
  // ★ 2026-11-11：QQ 只读面 8 个。定义写在 adapters/qq/tools.mjs，
  //   这里只做「形状翻译」—— inputShape → tools/list 要的 JSON Schema。
  //   为什么不在这里再写一遍 description：两份描述迟早各说各话，
  //   而「tools/list 说的」和「工具真做的」不一致，正是最难查的那种漂。
  ...QQ_READ_TOOLS.map((t) => ({
    name: t.name,
    description: t.description,
    inputSchema: qqJsonSchema(t),
  })),
  ...FEDERATION_MCP_TOOL_DEFS,
  {
    name: 'soul_ledger_append',
    description: '《墨》SQLite 主动记忆受控写通道（纯 SQLite mo_ledger，0 字节写 JSONL）。'
      + '默认放行 fact(事实) / gain(得) / loss(失) / shelved(搁置) / persona(人格) / container(容器)；'
      + 'promise(承诺) 严格受人签双闸门与库层 MO_PROMISE_DELEGATED 保护；lead(主导) 需完整 UUID、世代自述与合法 ref 门牌。'
      + '传入 ref 时强制校验门牌格式（墨:<n> / log:<sid>#seq=<n> / v4log:<sid>#seq=<n> / file:<路径>:<行号> / session:<id> / echo:<id>）。',
    inputSchema: {
      type: 'object',
      properties: {
        type: { type: 'string', enum: ['fact', 'gain', 'loss', 'shelved', 'persona', 'container', 'promise', 'lead'], description: '记录类型（主动记忆常用 fact/gain/loss/shelved）' },
        text: { type: 'string', description: '记录正文内容（非空）' },
        ref: { type: 'string', description: '可选出处门牌（如 log:<sid>#seq=<n>、墨:<n>、file:<path>:<line>）' },
        feel: { type: 'string', description: '可选：一手感受备注' },
        sessionId: { type: 'string', description: '可选：规范 UUID 会话标识（不传则使用运行默认会话）' },
        byUser: { type: 'boolean', description: '仅 promise 需显式人签确认（默认 false）' },
        allowPromise: { type: 'boolean', description: '仅 promise 需显式授权标记（默认 false）' },
      },
      required: ['type', 'text'],
    },
  },
  {
    name: 'soul_ledger_trace',
    description: '《墨》⇄ ECHO 双向门牌溯源（只读）：按 SQLite mo_ledger 的 rowId 读取该条主动记忆，自动解析其 ref 门牌并回取 ECHO 一手原文与前后文上下文。',
    inputSchema: {
      type: 'object',
      properties: {
        rowId: { type: 'integer', description: 'mo_ledger 行的 rowId（正整数）' },
        contextRadius: { type: 'integer', description: '可选：回取前后文句数（默认 2，上限 10）' },
      },
      required: ['rowId'],
    },
  },
  {
    name: 'soul_echo_pulse',
    description: 'ECHO 图记忆 HMM 会话级临时权重与 Top-1 专注主动推送。'
      + 'action=state 查看当前会话活跃链网与回收统计（只读）；'
      + 'action=observe 喂入当前轮对话文本，按 HMM 话题连贯度抬升相关链网临时权重，突破阈值时仅推送 1 条最强相关记忆及完整可追溯推理链，换话题时自动衰减回收（零写盘）；'
      + 'action=recheck 凭当前 traceId、sessionId、ptr、sid 和 issue 一次复核原文，不能更新长期权重。'
      + 'action=ack 返回采纳诊断，不写入图库或会话权重；'
      + 'action=reset 立即回收指定会话临时权重。',
    inputSchema: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['state', 'observe', 'ack', 'recheck', 'reset'], description: '动作（默认 state）' },
        sessionId: { type: 'string', description: '会话标识（observe/ack/reset 必填）' },
        text: { type: 'string', description: 'action=observe 时的本轮话题/对话文本' },
        ptr: { type: 'string', description: '采纳或复核的原文门牌' },
        traceId: { type: 'string', description: '本次反射弧送达记录' },
        issue: { type: 'string', enum: ['role','version','status','excerpt','relevance','conflict'], description: '存疑字段，不指定预期答案' },
        nodeId: { type: 'string', description: 'action=ack 时的图节点 ID（可选）' },
        sid: { type: 'string', description: 'action=ack 时的 ECHO 源 ID（可选）' },
      },
    },
  },
  {
    name: 'soul_companion_bus',
    description: 'Live2D 桌宠统一开放总线（打包在 Soul 统一 MCP 内）：'
      + 'action=status 查看桌宠开放接口状态、限流开关与近期脱敏审计（只读，0 写盘）；'
      + 'action=commands 列出已注册的可通过 @ 唤起的桌宠插件小指令清单（只读，0 写盘）；'
      + 'action=emit 发起 0-Token 直接推送，直接驱动桌宠气泡文本与动作，并默认将 <=120 字简记写入活跃陪伴会话上下文（不调模型）；'
      + 'action=ask 向活跃陪伴会话发起受控伴聊模型请求（自动串行、限流、尊重免打扰仲裁、支持 allowSilent 静默裁决，严禁劫持非陪伴主会话）；'
      + 'action=invoke 主动触发已注册的 @ 插件指令（如 @今天吃什么）。',
    inputSchema: {
      type: 'object',
      properties: {
        action: { type: 'string', enum: ['status', 'commands', 'emit', 'ask', 'invoke'], description: '调用模式（默认 status）' },
        source: { type: 'string', description: '调用方来源标识（如 claude-code / cron / 插件名，默认 mcp）' },
        command: { type: 'string', description: 'action=invoke 时要触发的插件指令名/显示名/别名（如 eat 或 今天吃什么）' },
        args: { type: 'string', description: 'action=invoke 时传给插件指令的可选参数文本' },
        text: { type: 'string', description: 'action=emit 时的桌宠气泡正文（0-Token 直推，支持 ||| 分隔短气泡）' },
        emotion: { type: 'string', enum: ['idle', 'happy', 'think', 'focus', 'butterfly', 'alert', 'sleepy', 'shy'], description: 'action=emit 时的桌宠动作/表情（默认 idle）' },
        shy: { type: 'boolean', description: 'action=emit 时是否叠加害羞表现' },
        badge: { type: 'string', description: '可选短来源徽章文本（默认同 source）' },
        priority: { type: 'string', enum: ['P0', 'P1', 'P2', 'P3'], description: '优先级（默认 P2；仅 P0 穿透专注模式免打扰）' },
        speak: { type: 'boolean', description: '可选语音播报开关（false 强制静音）' },
        contextNote: { type: 'string', enum: ['brief', 'none'], description: 'action=emit 是否写入 <=120 字 0-LLM 陪伴上下文简记（默认 brief）' },
        noteText: { type: 'string', description: '可选自定义上下文简记内容（不传则使用 text）' },
        prompt: { type: 'string', description: 'action=ask 时发给陪伴会话的请求正文' },
        context: { type: 'string', description: 'action=ask 时的可选短背景说明' },
        allowSilent: { type: 'boolean', description: 'action=ask 时是否允许桌宠决定保持安静（默认 true）' },
        deliverToPet: { type: 'boolean', description: 'action=ask 时是否将回复与动作推至桌宠显示（默认 true）' },
        dedupeKey: { type: 'string', description: '可选去重键（窗口内重复调用自动合并）' },
        sessionId: { type: 'string', description: '可选目标陪伴会话 ID（仅限陪伴会话，严禁指向主工作会话）' },
      },
    },
  },
];

/** 运行时可选 Aurabot 全局联动工具适配器（由 core-entry.mjs 注入；非静态核心工具，受 bridge.dshTools 与只读闸门双重控制） */
let _aurabotGlobalTools = null;
export function setAurabotGlobalTools(adapter) {
  _aurabotGlobalTools = adapter && typeof adapter.listMcpTools === 'function' ? adapter : null;
}

/**
 * 返回当前可暴露的 MCP 工具全集（静态核心 + 热加载插件动态 MCP 工具 + Aurabot 全局联动工具）。
 * ★ AGENT_SOUL_READONLY=1 时严格只暴露经 write-manifest 冻结的静态 TOOLS，保证 G1 fail-closed。
 */
export function getAllTools() {
  if (readonlyEnabled()) return TOOLS;
  const host = globalThis.__pluginHost;
  let dyn = [];
  if (host && typeof host.listMcpTools === 'function') {
    try { dyn = host.listMcpTools() || []; } catch { dyn = []; }
  }
  let abTools = [];
  if (_aurabotGlobalTools && typeof _aurabotGlobalTools.listMcpTools === 'function') {
    try { abTools = _aurabotGlobalTools.listMcpTools() || []; } catch { abTools = []; }
  }
  const combined = [
    ...(Array.isArray(dyn) ? dyn : []),
    ...(Array.isArray(abTools) ? abTools : []),
  ];
  if (!combined.length) return TOOLS;
  const seen = new Set(TOOLS.map((t) => t.name));
  const merged = [...TOOLS];
  for (const t of combined) {
    if (!t || !t.name || seen.has(t.name)) continue;
    seen.add(t.name);
    merged.push({
      name: t.name,
      description: t.description || '',
      inputSchema: t.inputSchema || { type: 'object', properties: {} },
    });
  }
  return merged;
}

// ── 账本：选源与动作 ─────────────────────────────────────────
//
// ★★ 2026-11-09 修的是一个**静默分叉**：写和读各判各的选源。
//   写：cfg.ledger.file || dataDir/ledger.jsonl —— 根本不经选源，直接落兜底账；
//   读（soul_query）：pickLedger 三级 —— 命中 soul.root/02-墨.jsonl 那本真账。
//   于是「写进兜底账、读走《墨》」，**两边都不报错**，只是各看各的。
//   实测证据：data/ledger.jsonl 里那条 container（by=qq-lead-session-bf00a6ed），
//   在《墨》747 条里 0 命中 —— 它压根不在被读的那本里。
//
//   规矩只有一条：**选源只有 pickLedger 一份，读就问它。**
//   ★ 2026-11-15（task-7 rev 3）之后写根本不选源 —— write 在选源之前就拒绝了。
//   ★ 为什么复用 pickLedger 而不是在 mcp-tools 里再写一遍三级判断：
//     抄一遍就迟早漂一次，而这次漂的正是「读看了一遍、写没看」。

// ── 账本写者闸门（task-6 · MCP 边界 → task-7 rev 3 · 库层也一并关闭）──────
//
// ★★ 2026-11-15（task-7 rev 3）**收紧到库层**：runLedger() 是唯一写入口
//   （查过：除 callTool 外没有应用调用方；yantai 面板只用 LedgerBase 读、
//    src/tools/query.mjs 只把账本当读源；tools/ 下两个自检直接 import runLedger），
//   所以只把闸门装在 callTool 上还漏着这个口。现在 runLedger 的 action=write
//   一样回 LEDGER_AUTH_REQUIRED。
//   目标态：**原始 JSONL 账本永久只读** —— 写入已统一收敛至 SQLite mo_ledger
//   （请改用受控工具 soul_ledger_append）；本工具的 action=write 永久关闭。
//
// ★ 这次的全部要点是**顺序**：write 的拒绝发生在
//   await import('../organs/ledger.mjs') / resolveLedgerPath / LedgerBase 构造 /
//   任何 fs 调用**之前**。判据可被外部观测：cfg 坏成非法 JSON、路径根本不存在、
//   连 dataDir 都没给时，write 仍然回 LEDGER_AUTH_REQUIRED，而不是「配置解析失败」。
//   对照：读路径**一样会** loadConfig，所以同样的坏 cfg 下 list / stats 会报解析失败
//   （见 tools/ledger-mcp-write-guard-selftest.mjs 的 badcfg 场景）。
//
// ★ 什么**不能**当授权：args.by、args.sessionId、ctx.sessionId。
//   它们是「我是谁」的宣示，不是「我被允许」的证明 —— 而宣示由调用方自己填，连伪造都不用。
//   所以拒绝分支**一个身份参数都不看**，只认 action。
export const LEDGER_WRITE_LOCK_CODE = 'LEDGER_AUTH_REQUIRED';
export const LEDGER_INVALID_ACTION_CODE = 'INVALID_ACTION';
/** 读动作 —— 只有这两个。write 不在其中（写入请改用 soul_ledger_append）。 */
export const LEDGER_MCP_READ_ACTIONS = Object.freeze(['list', 'stats']);

/**
 * 写拒绝的统一回执 —— 库层（runLedger）与 MCP 边界（callSoulLedger）**共用这一份**。
 * ★ 形状 = 整条腿通用的「结构拒绝」：ok=false + status='rejected' + code + tool。
 *   **只给 code 不够** —— 按 status 判拒的上游（tools/g2a-readonly-selftest.mjs 的
 *   isRejection 就是那种读法）会把「没有 status 的拒绝」读成成功。
 * ★ 两层共用同一个函数，是为了不留第二份措辞：措辞一漂，
 *   「到底还有没有写通道」就又得靠猜。
 */
function ledgerLockedReply(action) {
  return JSON.stringify({
    ok: false,
    status: 'rejected',
    code: LEDGER_WRITE_LOCK_CODE,
    tool: 'soul_ledger',
    action,
    why: 'soul_ledger.action=write 被关死在账本层与 MCP 边界上（fail-closed）',
    note: '这不是参数错误，也不是「换个身份就能过」的提示：type / by / sessionId / ctx.sessionId 都不能授权。' +
      '原始 JSONL 账本（02-墨.jsonl / ledger.jsonl）已永久只读；受控写入由 SQLite LedgerService 的 soul_ledger_append 单独校验（mo_ledger 唯一权威真源）。',
    allowed: [...LEDGER_MCP_READ_ACTIONS],
  }, null, 2);
}

/** INVALID_ACTION 回执里回显那个值 —— 只回**形状**，不回内容全文（不猜、不改写）。 */
function actionEcho(raw) {
  if (typeof raw === 'string') return raw;
  try { const j = JSON.stringify(raw); return j === undefined ? String(typeof raw) : j.slice(0, 80); }
  catch { return String(typeof raw); }
}

/** 账本文件在哪 —— **读**时选源（写不选源了：write 在选源之前就拒）。返回值就是 pickLedger 的结论，这里不做二次判断。 */
export async function resolveLedgerPath(config) {
  const { ledgerReadSource } = await import('../organs/ledger-read.mjs');
  const sel = ledgerReadSource(config);
  if (sel.backend === 'jsonl') return { ...sel, source: 'JSONL', exists: fs.existsSync(sel.file), tried: [sel.file] };
  if (sel.backend === 'sqlite') return { source:'SQLite mo_ledger',backend:'sqlite',exists:true,file:sel.dbPath || null };
  return {source:sel.why, backend:sel.backend, exists:false, file:null};
}

/**
 * soul_ledger 的动作（list / stats 读；write 永久拒绝）。
 * ★ cfg 由调用方显式传入：生产传 store 的 cfg，自检传临时目录的配置 —— 同一份代码，不认环境。
 * ★★ 2026-11-15（task-7 rev 3）：**这个函数不再写账本**。action=write 在第一行就拒，
 *   而且拒在 import / 选源 / 任何 fs 之前（顺序的判据见上面那段闸门注释）。
 *   原始 JSONL 账本永久只读；受控写入请改用 SQLite 工具 soul_ledger_append。
 * ★ 签名里的 sessionId 留着只为不打断调用方（callSoulLedger 仍在传 ctx.sessionId）——
 *   拒绝分支不看它，读分支也不用它：身份参数从来不是授权证明。
 */
export async function runLedger(args, cfg, sessionId, opts = {}) {
  const a = (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
  const rawAction = a.action;
  const action = (rawAction === undefined || rawAction === null || rawAction === '')
    ? 'list'
    : (typeof rawAction === 'string' ? rawAction : null);

  // ── 写：永久拒绝（fail-closed）—— 这是这个函数存在的一半理由 ──────────
  // ★ 位置就是判据：下一行**之前**没有任何 import / resolveLedgerPath / fs 调用。
  //   所以坏 cfg、不存在的路径、缺失的 dataDir 都不会改变这个结论。
  if (action === 'write') return ledgerLockedReply('write');
  if (action === null || !LEDGER_MCP_READ_ACTIONS.includes(action)) {
    return JSON.stringify({
      ok: false, status: 'invalid', code: LEDGER_INVALID_ACTION_CODE, tool: 'soul_ledger',
      action: actionEcho(rawAction), actionType: typeof rawAction, allowed: [...LEDGER_MCP_READ_ACTIONS],
      why: '不认识的动作（只认字符串 list / stats）。write 被单独关闭（' + LEDGER_WRITE_LOCK_CODE + '）。',
    }, null, 2);
  }

  const { LedgerBase, LABEL, TYPES, normId } = await import('../organs/ledger.mjs');

  const { openLedgerRead } = await import('../organs/ledger-read.mjs');
  const picked = await resolveLedgerPath(cfg);
  const viewer = opts.viewer === undefined ? undefined : resolveViewerOrDefault(opts.viewer);
  if (viewer !== undefined && !isPrivilegedViewer(viewer) && (action === 'stats' || picked.backend !== 'sqlite')) {
    return '✗ LEDGER_VISIBILITY_REQUIRED：当前场景不能读取全局账本或旧文件';
  }
  if (picked.backend === 'sqlite') {
    let source;
    try {
      source = openLedgerRead(cfg);
      if (!source.service) return '✗ LEDGER_SOURCE_CHANGED：账本读源已变化，请重新查询';
      const svc = source.service;
      const st = svc.stats();
      const retiredFlag = source.retired === true;
      if (action === 'stats') {
        const lines = ['账本 SQLite mo_ledger（' + (svc.dbPath || 'meta.sqlite') + (retiredFlag ? ' · 旧 JSONL 已只读退役' : '') + '）', '', '共 ' + st.total + ' 条（本机 ' + (st.liveCount || 0) + ' / 迁移 ' + (st.importedCount || 0) + '）'];
        for (const t of TYPES) if (st.byType[t]) lines.push('  ' + (LABEL[t] || t).padEnd(4) + ' ' + st.byType[t]);
        lines.push('');
        lines.push('当前主导：' + (st.lead || '（还没有人写过 lead）'));
        if (st.first) lines.push('最早 ' + st.first + ' · 最近 ' + st.last);
        return lines.join('\n');
      }
      const rows = svc.list({ type: a.type || null, limit: a.limit || 20, viewer });
      if (!rows.length) return '账本里没有符合条件的记录（SQLite mo_ledger）';
      return rows.map((r) =>
        String(r.t || '').slice(11, 16) + '  [' + (LABEL[r.type] || r.type) + ']  #' + (r.rowId ?? '?') + (r.superseded?'  [已废止·仅供溯源]  ':'  ') + r.text +
        (r.by ? '\n          └ by ' + normId(r.by) : '') +
        (r.ref ? '\n          └ ' + r.ref : '')
      ).join('\n');
    } catch (err) {
      return '✗ LEDGER_SQL_UNAVAILABLE：' + (err?.code || 'READ_ERROR') + '，未回退旧文件';
    } finally {
      source?.close?.();
    }
  }
  if (picked.backend !== 'jsonl') return '✗ LEDGER_UNAVAILABLE：' + picked.source;
  const lf = (picked && picked.file) || '';
  const tried = ((picked && picked.tried) || []).join(' / ');

  // ── 读（stats / list）──
  // ★「文件不在」和「账本是空的」必须分得开：合成一句「没有记录」，人就会以为账本空着，
  //   而它其实在别的地方 —— 这次 bug 的另一半就是这个形状。
  if (!lf) {
    return '✗ UNCONFIGURED：没有可选的账本路径（config.ledger.file / config.soul.root · 02-墨.jsonl / dataDir · ledger.jsonl 都没给）。';
  }
  if (!picked.exists) {
    return '✗ 账本文件不存在（不是空的）：' + lf +
      '\n  选源：' + picked.source + '\n  找过：' + (tried || '(一个候选都没有)') +
      '\n  ★ 不退回兜底账，也不新建。';
  }
  // ★ 2026-11-22（P14）：把 config.ledger.readonly 传进去 ——
  //   MCP 面的 soul_ledger 本来就一律拒绝写，现在是让**类本身**也表达这个状态。
  const L = new LedgerBase(lf, { readonly: Boolean(cfg && cfg.ledger && cfg.ledger.readonly) });

  if (action === 'stats') {
    const st = L.stats();
    const lines = ['账本 ' + lf + '（选源：' + picked.source + '）', '', '共 ' + st.total + ' 条'];
    for (const t of TYPES) if (st.byType[t]) lines.push('  ' + (LABEL[t] || t).padEnd(4) + ' ' + st.byType[t]);
    lines.push('');
    lines.push('当前主导：' + (st.lead || '（还没有人写过 lead）'));
    if (st.first) lines.push('最早 ' + st.first + ' · 最近 ' + st.last);
    return lines.join('\n');
  }

  const rows = L.list({ type: a.type || null, limit: a.limit || 20 });
  if (!rows.length) return '账本里没有符合条件的记录（' + lf + '）';
  return rows.map((r) =>
    r.t.slice(11, 16) + '  [' + (LABEL[r.type] || r.type) + ']  ' + r.text +
    (r.by ? '\n          └ by ' + normId(r.by) : '') +
    (r.ref ? '\n          └ ' + r.ref : '')
  ).join('\n');
}

/**
 * 快速健康计数（P0-1）：严禁同步遍历 s.load(x.id) 读取全量 frames.jsonl 阻塞事件循环。
 * 与 GET /api/health 同口径：优先读 Rust kernel 内存 status()，其次读已缓存的 listCache / ix / cache，
 * 保证 2,000+ 会话下耗时 < 20ms。
 */
export function computeFastHealth(s, cfg, opts = {}) {
  const o = opts && typeof opts === 'object' ? opts : {};
  const k = o.kernel || (s && s.kernel) || _mcpDeps.kernel || getActiveKernel();
  let kStat = null;
  if (k && typeof k.status === 'function') {
    try { kStat = k.status(); } catch { kStat = null; }
  }
  const kernelReady = Boolean(kStat && kStat.ready);
  const hasKernelSessions = kernelReady && Number.isFinite(kStat.sessions) && kStat.sessions > 0;
  const hasKernelRows = kernelReady && Number.isFinite(kStat.rows) && kStat.rows >= 0;

  let sessions = 0;
  if (hasKernelSessions) {
    sessions = kStat.sessions;
  } else if (s && Array.isArray(s.listCache) && s.listCache.length > 0) {
    sessions = s.listCache.length;
  } else if (s && typeof s.list === 'function') {
    const list = s.list();
    sessions = Array.isArray(list) ? list.length : 0;
  }

  let frames = 0;
  let framesSource = 'none';
  if (hasKernelRows && (kStat.rows > 0 || sessions === 0)) {
    frames = kStat.rows;
    framesSource = 'kernel';
  } else if (s && s.ixBuilt && s.ix instanceof Map && s.ix.size > 0) {
    for (const rows of s.ix.values()) {
      if (Array.isArray(rows)) frames += rows.length;
    }
    framesSource = 'index-memory';
  } else if (s && s.cache instanceof Map && s.cache.size > 0) {
    for (const st of s.cache.values()) {
      if (st && Array.isArray(st.frames)) frames += st.frames.length;
    }
    framesSource = 'session-cache';
  } else if (s && s.ix instanceof Map && s.ix.size > 0) {
    for (const rows of s.ix.values()) {
      if (Array.isArray(rows)) frames += rows.length;
    }
    framesSource = 'index-memory';
  }

  return {
    sessions,
    frames,
    framesSource,
    dataDir: (cfg && cfg.dataDir) || null,
    ...SERVER_INFO,
  };
}

let _mcpDeps = {};

/** 供 Core 注入可选运行依赖（如 hmmDispatcher），用于读类 MCP 回执的无打扰 _hmmChain 增量附着。 */
export function setMcpToolDeps(deps = {}) {
  _mcpDeps = deps && typeof deps === 'object' ? { ...deps } : {};
}

function attachHmmChainDeltaIfNeeded(name, args, rawResult, ctx = {}) {
  if (typeof rawResult !== 'string') return rawResult;
  const trimmed = rawResult.trimStart();
  if (!trimmed.startsWith('{')) return rawResult;

  // 仅对 write-manifest 判定为只读的调用附着，绝不触碰写类工具或拒绝回执
  let verdict = '';
  try {
    verdict = classifyMcpCall(name, args).verdict;
  } catch {
    return rawResult;
  }
  if (verdict !== 'read') return rawResult;

  const dispatcher = (ctx && ctx.hmmDispatcher)
    || (ctx && ctx.deps && ctx.deps.hmmDispatcher)
    || _mcpDeps.hmmDispatcher
    || globalThis.__hmmActiveDispatcher
    || null;
  if (!dispatcher || typeof dispatcher.consumePendingMcpDelta !== 'function') {
    return rawResult;
  }

  let delta = null;
  try {
    const a = (args && typeof args === 'object') ? args : {};
    const sid = (ctx && ctx.sessionId) || a.sessionId || a.session || undefined;
    const host = (ctx && ctx.host) || undefined;
    delta = dispatcher.consumePendingMcpDelta({ sessionId: sid, host, tool: name });
  } catch {
    return rawResult;
  }
  if (!delta || typeof delta !== 'object') return rawResult;

  const action = String(delta.chainAction || delta.action || delta.windowState || '').trim().toLowerCase();
  // ★ 铁律：仅窗口新进入 loaded / updated 时附着紧凑 _hmmChain；held / observing / unloaded 时 0 字节不附带！
  if (action !== 'loaded' && action !== 'updated') return rawResult;

  try {
    const parsed = JSON.parse(rawResult);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed) || Object.prototype.hasOwnProperty.call(parsed, '_hmmChain')) {
      return rawResult;
    }
    const chain = (delta.activeChain && typeof delta.activeChain === 'object')
      ? delta.activeChain
      : ((delta.chain && typeof delta.chain === 'object') ? delta.chain : delta);
    const rawTrace = Array.isArray(chain.reasoningTrace)
      ? chain.reasoningTrace
      : (Array.isArray(delta.reasoningTrace) ? delta.reasoningTrace : (Array.isArray(delta.trace) ? delta.trace : []));
    const snippetRaw = chain.snippet ?? delta.snippet ?? null;
    const receipt = {
      action,
      chainId: chain.chainId || delta.chainId || null,
      stageVersion: Number(chain.stageVersion ?? delta.stageVersion ?? 1),
      ptr: chain.primaryPtr || chain.ptr || delta.primaryPtr || delta.ptr || null,
      nodeId: chain.primaryNodeId || chain.nodeId || delta.primaryNodeId || delta.nodeId || null,
      weight: chain.loadedWeight ?? chain.ephemeralWeight ?? delta.weight ?? null,
      ...(snippetRaw ? { snippet: String(snippetRaw).slice(0, 180) } : {}),
      trace: rawTrace.slice(0, 4).map((s) => ({
        turn: s && s.turn != null ? s.turn : null,
        nodeId: (s && s.nodeId) || null,
        viaEdge: (s && s.viaEdge) || null,
        ptr: (s && s.ptr) || null,
      })),
    };
    // ★ 包尾改造：内嵌 Harness 调用（带 runtimeTailSink）时，工具结果会原样落盘进会话历史 ——
    //   回执是一次性的临时注入，不跟着进正文：改交给本回合包尾（下一次请求带一次），工具结果保持原样。
    //   外部宿主经 MCP 调用（没有 sink）照旧附着在回执里。
    if (ctx && typeof ctx.runtimeTailSink === 'function') {
      try {
        ctx.runtimeTailSink({
          id: 'hmm-chain-receipt',
          title: 'ECHO 推理链回执（_hmmChain）',
          text: '随 ' + name + ' 的读类回执附带：' + JSON.stringify(receipt),
        });
      } catch { /* 交不出去就算了，工具结果不受影响 */ }
      return rawResult;
    }
    parsed._hmmChain = receipt;
    return JSON.stringify(parsed, null, 2);
  } catch {
    return rawResult;
  }
}

/**
 * 跑一个工具。
 * ★ ctx = 调用者上下文 `{ sessionId }` —— 形状照 src/tools/registry.mjs:68 的
 *   `execute(name, args, ctx = {})`（同文件 :72 读 `ctx.sessionId`，调用方见
 *   src/agent/loop.mjs:164）。**默认 {} 是为了不弄坏老调用方**：
 *   两条 MCP 腿（mcp.mjs / mcp-http.mjs）都是 2 参数调用。
 * ★ 硬规矩：拿不到调用者身份**不许抛** —— 退回「最近写过的那条」，并在输出里说清取的是谁。
 */
let _lastFederationInboxFingerprint = '';

/** 复位无打扰联邦未读提醒指纹（供测试隔离使用）。 */
export function resetFederationInboxNoticeCache() {
  _lastFederationInboxFingerprint = '';
}

/**
 * 外端 → Antigravity 零打扰未读脉搏（_federationInbox）：
 *   · 仅对只读 JSON 工具回执生效，且跳过 soul_federation_* 自身避免递归/重复；
 *   · 0 未读时严格 0 字节不附带；
 *   · 同一批未读指纹仅提醒 1 次（绝不反复刷屏），有新来信或全部已读清零后再次生效；
 *   · 内嵌 Harness（带 runtimeTailSink）交包尾不落盘正文。
 */
function attachFederationInboxNoticeIfNeeded(name, args, rawResult, ctx = {}) {
  if (typeof rawResult !== 'string') return rawResult;
  if (typeof name === 'string' && name.startsWith('soul_federation_')) return rawResult;
  const trimmed = rawResult.trimStart();
  if (!trimmed.startsWith('{')) return rawResult;

  let verdict = '';
  try {
    verdict = classifyMcpCall(name, args).verdict;
  } catch {
    return rawResult;
  }
  if (verdict !== 'read') return rawResult;

  const mesh = (ctx && ctx.federationMesh)
    || _mcpDeps.federationMesh
    || globalThis.__federationMesh
    || null;
  if (!mesh || typeof mesh.readInbox !== 'function') return rawResult;

  const targetPeer = String((ctx && ctx.federationPeer) || 'antigravity').trim().toLowerCase();
  let inbox = null;
  try {
    inbox = mesh.readInbox(targetPeer, { unreadOnly: true, markRead: false, limit: 5 });
  } catch {
    return rawResult;
  }
  if (!inbox || !inbox.ok || !Array.isArray(inbox.messages) || inbox.unreadCount <= 0) {
    _lastFederationInboxFingerprint = '';
    return rawResult;
  }

  const fingerprint = `${targetPeer}:${inbox.unreadCount}:${inbox.messages.map((m) => m.id).join(',')}`;
  if (fingerprint === _lastFederationInboxFingerprint) {
    return rawResult;
  }
  _lastFederationInboxFingerprint = fingerprint;

  const latest = inbox.messages[inbox.messages.length - 1];
  const notice = {
    peer: targetPeer,
    unread: inbox.unreadCount,
    latest: latest ? {
      id: latest.id,
      from: latest.fromPeer,
      kind: latest.kind,
      title: String(latest.title || '').slice(0, 80),
      at: latest.createdAt || null,
    } : null,
    hint: `有 ${inbox.unreadCount} 条跨端未读来信，可调用 soul_federation_inbox(peer="${targetPeer}") 查收`,
  };

  if (ctx && typeof ctx.runtimeTailSink === 'function') {
    try {
      ctx.runtimeTailSink({
        id: 'federation-inbox-notice',
        title: '跨端联邦未读提醒（_federationInbox）',
        text: JSON.stringify(notice),
      });
    } catch {}
    return rawResult;
  }

  try {
    const parsed = JSON.parse(rawResult);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed) || Object.prototype.hasOwnProperty.call(parsed, '_federationInbox')) {
      return rawResult;
    }
    parsed._federationInbox = notice;
    return JSON.stringify(parsed, null, 2);
  } catch {
    return rawResult;
  }
}

export async function callTool(name, args, ctx = {}) {
  const raw = await callToolCore(name, args, ctx);
  const withHmm = attachHmmChainDeltaIfNeeded(name, args, raw, ctx);
  return attachFederationInboxNoticeIfNeeded(name, args, withHmm, ctx);
}

async function callToolCore(name, args, ctx = {}) {
  if (name === 'soul_echo_event_diagnose') {
    const a = args && typeof args === 'object' ? args : {};
    return JSON.stringify(diagnoseEventSidecar(a.mentions, a.requests, {
      worldOptions: a.worldOptions,
      ...(typeof a.question === 'string' ? { question: a.question } : {}),
      ...(a.causalCounts && typeof a.causalCounts === 'object' ? { causalCounts: a.causalCounts } : {}),
    }), null, 2);
  }
  // ★★ QQ 只读工具**在 store() 之前**分派 —— 这是判断，不是顺手：
  //   store() 会 loadConfig + new SessionStore()（构造函数里有 mkdirSync）。
  //   让「读另一个进程的 QQ」先去开本进程的会话存储，等于给它加了一条无关且会失败的依赖：
  //   只读模式 / 没有数据目录 / 配置缺失时，明明能读的 QQ 会连带报 SOUL_OFFLINE。
  //   **工具的依赖边界 = 它自己的能力边界**，多余的那个依赖就是一次假故障。
  if (typeof name === 'string' && name.startsWith('qq_')) {
    const qq = QQ_READ_TOOLS.find((t) => t.name === name);
    if (qq) {
      // MCP 的 content.text 只认字符串；结构由工具自己保证（{ok, ...} → JSON）。
      return JSON.stringify(await qq.run(args || {}), null, 2);
    }
  }

  // ★★ 2026-12-07（P0-1）：soul_health 在 store() 之前快速分派。
  //   · 若调用方传入 ctx.store 或 Rust kernel 已就绪，零新建 SessionStore、零遍历 s.load(x.id)，< 1ms 返回；
  //   · 否则仅复用/打开轻量 store 并走 computeFastHealth（只读内存缓存/清单，绝不读全量 frames.jsonl）。
  if (name === 'soul_health') {
    if (ctx && ctx.store) {
      return JSON.stringify(computeFastHealth(ctx.store, ctx.cfg || ctx.store.__cfg || null, ctx), null, 2);
    }
    const fastK = (ctx && ctx.kernel) || _mcpDeps.kernel || getActiveKernel();
    const fastKStat = fastK && typeof fastK.status === 'function'
      ? (() => { try { return fastK.status(); } catch { return null; } })()
      : null;
    if (fastKStat && fastKStat.ready && Number.isFinite(fastKStat.sessions) && fastKStat.sessions > 0) {
      const fastCfg = (ctx && ctx.cfg) || (_store && _store.__cfg) || echoConfig();
      return JSON.stringify(computeFastHealth(_store, fastCfg, { ...ctx, kernel: fastK }), null, 2);
    }
    const hs = store();
    return JSON.stringify(computeFastHealth(hs, (ctx && ctx.cfg) || hs.__cfg, ctx), null, 2);
  }

  // ★★ 2026-11-18：ECHO 工具**同样在 store() 之前**分派。
  //   判据与上面 qq_ 一致：读 ECHO 不需要开本进程的会话存储（store() 会 mkdirSync，
  //   只读进程里那本身就是一次写盘）。★ 名字只认 ECHO_TOOL_NAMES 这张表。
  if (typeof name === 'string' && ECHO_TOOL_NAMES.includes(name)) {
    return runEchoTool(name, args || {}, ctx);
  }
  // ★★ soul_ledger 必须在 store() 之前分派写闸门与非法 action 拒绝：
  //   store() 会 loadConfig() 并 mkdirSync(data/sessions)。写拒绝 / 非法动作
  //   不得依赖 config.json 是否合法，也不得在拒写前制造任何磁盘目录或文件。
  if (name === 'soul_ledger') {
    const la = (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
    const rawAction = la.action;
    const normAction = (rawAction === undefined || rawAction === null || rawAction === '')
      ? 'list'
      : (typeof rawAction === 'string' ? rawAction : null);
    if (normAction === 'write' || normAction === null || !LEDGER_MCP_READ_ACTIONS.includes(normAction)) {
      return runLedger(la, null);
    }
    const ls = store();
    return runLedger(la, ls.__cfg, undefined, {viewer:ctx?.viewer});
  }
  if (typeof name === 'string' && isFederationMcpTool(name)) {
    return handleFederationMcpTool(name, args || {}, { mesh: globalThis.__federationMesh });
  }
  if (name === 'soul_ledger_append' || name === 'soul_ledger_trace') {
    const a = (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
    const cfg = echoConfig();
    const dbPath = metaDbPath(cfg);
    let svc = globalThis.__ledgerService || null;
    let tempSvc = null;
    if (!svc) {
      if (!dbPath || !fs.existsSync(dbPath)) {
        return JSON.stringify({
          ok: false,
          code: 'LEDGER_DB_MISSING',
          message: 'meta.sqlite 尚未初始化，无法访问 SQLite 《墨》账本',
        }, null, 2);
      }
      const { createLedgerService, SYSTEM_SEED_SESSION_ID } = await import('../organs/ledger-service.mjs');
      tempSvc = createLedgerService({ dbPath, readonly: name === 'soul_ledger_trace' || readonlyEnabled(), defaultSessionId: SYSTEM_SEED_SESSION_ID });
      svc = tempSvc;
    }
    try {
      if (name === 'soul_ledger_trace') {
        const rowId = Number(a.rowId);
        if (!Number.isInteger(rowId) || rowId <= 0) {
          return JSON.stringify({ ok: false, code: 'INVALID_INPUT', message: 'rowId 必须是正整数' }, null, 2);
        }
        const { openMetaStore } = await import('../db/index.mjs');
        let echoSt = null;
        try {
          if (dbPath && fs.existsSync(dbPath)) echoSt = echoReaderFor(dbPath, openMetaStore);
        } catch { echoSt = null; }
        const radius = Number.isFinite(Number(a.contextRadius)) ? Math.max(0, Math.min(10, Math.floor(Number(a.contextRadius)))) : 2;
        const traced = await svc.traceRef(rowId, { echoStore: echoSt, contextRadius: radius });
        return JSON.stringify(traced, null, 2);
      }
      if (readonlyEnabled()) {
        return JSON.stringify({ ok: false, status: 'rejected', code: 'SOUL_READONLY', message: '只读模式禁止写入 SQLite 《墨》账本' }, null, 2);
      }
      const res = await svc.append({
        type: a.type,
        text: a.text,
        feel: a.feel,
        sessionId: a.sessionId || ledgerSessionIdForContext(ctx && ctx.sessionId),
        ref: a.ref || ((ctx && ctx.sessionId) ? `session:${String(ctx.sessionId)}` : undefined),
        byUser: a.byUser === true,
        allowPromise: a.allowPromise === true,
      });
      return JSON.stringify(res, null, 2);
    } finally {
      if (tempSvc && typeof tempSvc.close === 'function') tempSvc.close();
    }
  }
  if (name === 'soul_echo_pulse') {
    const a = (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
    const action = String(a.action || 'state').trim().toLowerCase();
    let tracker = globalThis.__echoHmmTracker || null;
    if (!tracker) {
      const { createEchoGraphHmmTracker } = await import('../db/echo-graph-hmm.mjs');
      tracker = createEchoGraphHmmTracker();
      globalThis.__echoHmmTracker = tracker;
    }
    const sid = String(a.sessionId || (ctx && ctx.sessionId) || '').trim();
    if (action === 'recheck') {
      const turn=globalThis.__echoKernel?.turnRecheck;
      if (!turn || !sid || (ctx?.sessionId && ctx.sessionId!==sid))
        return JSON.stringify({ok:false,code:'NOT_PRESENTED',verdict:'unknown'});
      return JSON.stringify(await turn.recheck({sessionId:sid,traceId:a.traceId,ptr:a.ptr,sourceId:a.sid,issue:a.issue},
        async (ptr,echoSourceId)=>JSON.parse(await runEchoTool('soul_echo_open',{ptr,echoSourceId}))));
    }
    if (action === 'state') {
      if (sid) return JSON.stringify({ ok: true, state: tracker.getSessionState(sid) }, null, 2);
      return JSON.stringify({ ok: true, sessions: tracker.listSessions() }, null, 2);
    }
    if (action === 'reset') {
      if (!sid) return JSON.stringify({ ok: false, code: 'INVALID_INPUT', message: 'reset 需要提供 sessionId' }, null, 2);
      return JSON.stringify({ ok: true, ...tracker.resetSession(sid) }, null, 2);
    }
    const cfg = echoConfig();
    const dbPath = metaDbPath(cfg);
    const graphPath = process.env.SOUL_ECHO_GRAPH || (dbPath ? path.join(path.dirname(dbPath), 'echo-graph.db') : '');
    if (action === 'ack') {
      // Model-callable acknowledgements can resolve pointers without acquiring a writable graph handle.
      let metaDb = null;
      if (dbPath && fs.existsSync(dbPath) && a.ptr) {
        try {
          const { openMetaStore } = await import('../db/index.mjs');
          metaDb = echoReaderFor(dbPath, openMetaStore).db;
        } catch { /* the tracker can also resolve known session pointers */ }
      }
      const ackRes = tracker.acknowledgePush({ sessionId: sid || undefined, ptr: a.ptr, nodeId: a.nodeId, sid: a.sid, metaDb });
      return JSON.stringify(ackRes, null, 2);
    }
    if (action === 'observe') {
      const text = String(a.text || '').trim();
      if (!sid || !text) {
        return JSON.stringify({ ok: false, code: 'INVALID_INPUT', message: 'observe 需要提供 sessionId 与 text' }, null, 2);
      }
      const { openMetaStore } = await import('../db/index.mjs');
      let metaDb = null;
      let graphDb = null;
      try {
        if (dbPath && fs.existsSync(dbPath)) {
          metaDb = echoReaderFor(dbPath, openMetaStore).db;
        }
        if (graphPath && fs.existsSync(graphPath)) {
          graphDb = openDatabase(graphPath, { readOnly: true });
        }
        const pulse = tracker.observeTurn({ sessionId: sid, text, metaDb, graphDb });
        return JSON.stringify(pulse, null, 2);
      } finally {
        try { if (graphDb) graphDb.close(); } catch {}
      }
    }
    return JSON.stringify({ ok: false, code: 'INVALID_ACTION', message: 'soul_echo_pulse 仅支持 state / observe / ack / recheck / reset' }, null, 2);
  }
  if (name === 'soul_companion_bus') {
    const a = (args && typeof args === 'object' && !Array.isArray(args)) ? args : {};
    const action = String(a.action || 'status').trim().toLowerCase();
    const bus = (ctx && ctx.companionBus) || _mcpDeps.companionBus || globalThis.__companionBus || null;
    if (!bus || typeof bus.status !== 'function') {
      return JSON.stringify({
        ok: false,
        code: 'COMPANION_BUS_UNAVAILABLE',
        message: 'Live2D 桌宠开放总线尚未初始化（请确认 AgentSoul Core 主服务已启动）',
      }, null, 2);
    }
    if (action === 'status') {
      return JSON.stringify(bus.status(), null, 2);
    }
    if (action === 'commands') {
      const st = bus.status();
      return JSON.stringify({
        ok: true,
        enabled: Boolean(st && st.prefs && st.prefs.enabled !== false),
        commands: typeof bus.listCommands === 'function' ? bus.listCommands() : [],
      }, null, 2);
    }
    if (action !== 'emit' && action !== 'ask' && action !== 'invoke') {
      return JSON.stringify({
        ok: false,
        code: 'INVALID_ACTION',
        message: 'soul_companion_bus 仅支持 status / commands / emit / ask / invoke',
      }, null, 2);
    }
    if (readonlyEnabled()) {
      return JSON.stringify({
        ok: false,
        status: 'rejected',
        reason: 'UNAVAILABLE',
        code: 'SOUL_READONLY',
        message: '只读模式禁止执行 soul_companion_bus 写入/调用操作',
      }, null, 2);
    }
    if (action === 'invoke') {
      const res = await bus.invokeCommand({
        command: a.command !== undefined ? a.command : a.name,
        args: a.args !== undefined ? a.args : '',
        sessionId: a.sessionId,
        source: String(a.source || 'mcp').trim() || 'mcp',
      });
      return JSON.stringify(res, null, 2);
    }
    const source = String(a.source || 'mcp').trim() || 'mcp';
    if (action === 'emit') {
      const res = await bus.emit({
        source,
        text: a.text,
        action: a.emotion !== undefined ? a.emotion : a.actionTag,
        shy: a.shy,
        badge: a.badge,
        priority: a.priority,
        speak: a.speak,
        contextNote: a.contextNote,
        noteText: a.noteText,
        dedupeKey: a.dedupeKey,
        sessionId: a.sessionId,
      });
      return JSON.stringify(res, null, 2);
    }
    const res = await bus.ask({
      source,
      prompt: a.prompt,
      context: a.context,
      badge: a.badge,
      priority: a.priority,
      speak: a.speak,
      allowSilent: a.allowSilent,
      allowDelegate: false,
      deliverToPet: a.deliverToPet,
      dedupeKey: a.dedupeKey,
      sessionId: a.sessionId,
    });
    return JSON.stringify(res, null, 2);
  }
  if (!readonlyEnabled() && typeof name === 'string') {
    const pHost = globalThis.__pluginHost;
    if (pHost && typeof pHost.hasMcpTool === 'function' && pHost.hasMcpTool(name)) {
      const res = await pHost.callMcpTool(name, args || {}, ctx);
      return typeof res === 'string' ? res : JSON.stringify(res, null, 2);
    }
    if (_aurabotGlobalTools && typeof _aurabotGlobalTools.hasTool === 'function' && _aurabotGlobalTools.hasTool(name)) {
      const res = await _aurabotGlobalTools.callTool(name, args || {}, ctx);
      return typeof res === 'string' ? res : JSON.stringify(res, null, 2);
    }
  }
  const s = store();
  const cfg = s.__cfg;
  const a = args || {};


  if (name === 'soul_recall') {
    const q = String(a.query || '');
    const lim = Math.max(1, Math.min(Math.floor(Number(a.limit) || 20), 200));
    const hits = a.session ? s.search(String(a.session), q).map(r => ({ sessionId: String(a.session), ...r })) : s.searchAll(q, lim);
    if (!hits.length) return '没有命中「' + q + '」';

    // ★ 名字从 ctx 改成 radius（2026-11-09 顺手）：ctx 现在是 callTool 的**调用者上下文**参数，
    //   同一个函数里再有个叫 ctx 的数字，读者 —— 以及当初写下 470 行那个裸 ctx.sessionId 的人 ——
    //   分不清它指哪个。这个 bug 的一半就长在这种同名上。
    const radius = Math.max(0, Math.min(Math.floor(Number(a.context) || 0), 10));
    const chosen = hits.slice(0, lim);
    const windows = new Map();
    if (radius) {
      const bySession = new Map();
      for (const hit of chosen) {
        const seqs = bySession.get(hit.sessionId) || new Set();
        for (let delta=-radius;delta<=radius;delta++) if (delta) seqs.add(hit.seq+delta);
        bySession.set(hit.sessionId, seqs);
      }
      for (const [id, seqs] of bySession) {
        const selected = await s.selectFrames(id,[...seqs],{preview:true});
        windows.set(id,selected?.frames || []);
      }
    }
    const lines = [];
    for (const h of chosen) {
      lines.push('[' + h.sessionId + '#' + h.seq + '] (' + h.type + ') ' + String(h.text || '').slice(0, 300));
      if (radius > 0) {
        const nearby = windows.get(h.sessionId);
        if (nearby) {
          for (const f of nearby) {
            if (f.seq < h.seq - radius || f.seq > h.seq + radius || f.seq === h.seq) continue;
            const mark = f.seq < h.seq ? '  ↑' : '  ↓';
            lines.push(mark + ' #' + f.seq + ' (' + f.type + ') ' + String(f.content || f.text || f.name || f.message || '').slice(0, 160));
          }
        }
      }
    }
    return lines.join('\n');
  }

  if (name === 'soul_frame') {
    const st = await s.selectFrames(String(a.session),[Number(a.seq)]);
    if (!st) throw new Error('没有这个会话: ' + a.session);
    const f = st.frames[0];
    if (!f) throw new Error('没有 seq=' + a.seq + ' 的帧（共 ' + st.count + ' 帧）');
    const serialize = frame => {
      const compact = JSON.stringify(frame);
      return a.pretty === true || (a.pretty !== false && compact.length <= 4096)
        ? JSON.stringify(frame, null, 2) : compact;
    };
    if (f.toolPtr && a.expandToolLog !== false) {
      try {
        const { getActiveToolLogClient } = await import('../tools/digest-protocol.mjs');
        const client = getActiveToolLogClient();
        const res = await client.get({ ptr: f.toolPtr });
        if (res && res.ok && res.record) {
          const rec = res.record;
          const hydrated = { ...f, _hydratedFromToolStore: true };
          if (f.type === 'tool_result') {
            hydrated.content = rec.rawOutput;
          } else if (f.type === 'tool_call') {
            try { hydrated.args = JSON.parse(rec.rawArgsJson || '{}'); } catch { hydrated.args = rec.rawArgsJson; }
          }
          return serialize(hydrated);
        }
        if (res && (res.code === 'TOOL_SHARD_PRUNED' || res.code === 'TOOL_SHARD_ARCHIVED')) {
          return serialize({
            ...f,
            content: f.inlineContent ?? f.pointerText ?? f.content ?? '',
            _toolLogUnavailable: {
              code: res.code,
              shardId: res.shardId || null,
              ...(res.archivePath ? { archivePath: res.archivePath } : {}),
              note: res.note || '该分卷已超期清理，请以对话内折叠摘要为准',
            },
          });
        }
      } catch { /* 水合失败时诚实回原始帧，绝不崩溃 */ }
    }
    return serialize(f);
  }

  if (name === 'soul_persona') {
    const { PersonaLayer } = await import('../persona/layer.mjs');
    const p = new PersonaLayer({ budget: (cfg.persona && cfg.persona.budget) || DEFAULTS.persona.budget });
    const r = p.load(personaFilesOf(cfg), { root: ROOT });
    const out = p.render();
    return out.text
      + '\n\n---\n已装 ' + r.loaded + ' 个文件，' + out.used + 'B / 预算 ' + out.budget + 'B'
      + (out.dropped.length ? '，裁掉: ' + out.dropped.join(', ') : '');
  }

  if (name === 'soul_index') {
    const sid = String(a.session);
    const isAutoEchoAsideFrame = (type, text, meta) => {
      if (meta && (meta.echoAside === true || meta.autoInjected === true)) return true;
      const t = String(type || '').toLowerCase();
      if (t !== 'user') return false;
      const raw = String(text ?? '');
      return raw.includes(ECHO_ASIDE_MARKER) || /^\s*\[ECHO\s+(?:L[012]|ASIDE)\b/i.test(raw);
    };
    // ★ 直接用宿主给的 id 建容器 —— 不复制、不改名，失败时不会留垃圾目录
    // Presence is a stat, not a reason to decode every tool receipt.
    if (!s.exists(sid)) s.create(cfg.dataDir, null, { id: sid });

    // 批量模式
    if (Array.isArray(a.frames)) {
      if (!a.frames.length) return '没给帧';
      const seqs = [];
      let skippedAsides = 0;
      for (const f of a.frames) {
        if (!f || !f.type || f.text == null) continue;
        if (isAutoEchoAsideFrame(f.type, f.text, f.meta)) {
          skippedAsides += 1;
          continue;
        }
        const got = s.append(sid, String(f.type), { text: String(f.text), ...(f.meta ? { meta: f.meta } : {}) });
        seqs.push(got.seq);
      }
      if (!seqs.length) return skippedAsides > 0 ? '已跳过自动注入的 ECHO 旁注（不二次入库成用户断言）' : '没有合法帧（每帧都要有 type 和 text）';
      return '已索引 ' + sid + ' 共 ' + seqs.length + ' 帧，seq ' + seqs[0] + '..' + seqs[seqs.length - 1]
        + (skippedAsides > 0 ? '（已跳过 ' + skippedAsides + ' 条 ECHO 旁注）' : '');
    }

    // 单帧模式
    if (!a.type || a.text == null) return '单帧模式要给 type 和 text；批量请用 frames 数组';
    if (isAutoEchoAsideFrame(a.type, a.text, a.meta)) {
      return '已跳过自动注入的 ECHO 旁注（不二次入库成用户断言）';
    }
    const f = s.append(sid, String(a.type), { text: String(a.text), ...(a.meta ? { meta: a.meta } : {}) });
    return '已索引 ' + sid + '#' + f.seq;
  }

  if (name === 'soul_sessions') {
    const lim = Math.max(1,Math.min(Math.floor(Number(a.limit) || 30), 200));
    const list = s.list().slice(0, lim);
    if (!list.length) return '还没有任何会话';
    const lines = [];
    for (const x of list) {
      let count = '帧数不可用';
      try {
        const st = await s.selectFrames(x.id);
        if(st) count = st.count + ' 帧';
      } catch (err) {
        if(err.code !== 'SESSION_CHANGED') throw err;
        count = '帧数更新中';
      }
      lines.push(x.id + '  ' + count + '  ' + new Date(x.createdAt).toISOString().slice(0, 19) + '  ' + (x.cwd || ''));
    }
    return lines.join('\n');
  }

  if (name === 'soul_autonomy') {
    const { Autonomy, autonomousPrompt } = await import('../organs/autonomy.mjs');
    const { createLeadTargetResolver } = await import('../organs/lead-target.mjs');
    const s = store();
    const cfg = { ...((s.__cfg && s.__cfg.autonomy) || {}) };
    const a = new Autonomy(s, cfg, path.join(s.__cfg.dataDir, 'autonomy.json'));
    // ★ 2026-11-11：目标留空时是「跟随当前 lead」，读的是 DSH 心跳的同一份判定。
    //   这里做**一次**解析（不是定时器）—— 否则这条只读工具会永远回「未解析」，
    //   而 core 那边可能正在正常投递：两个进程说两句话，看的人只能猜谁对。
    const lt = createLeadTargetResolver({ config: s.__cfg || {} });
    try { await lt.refreshIfNeeded(a.config); } catch { /* 读不到就按「解析不出」报，不抛 */ }
    a.leadTargetProvider = () => lt.current();
    a.hostActivityProvider = null;   // MCP 侧没有控制通道 —— 拿不到真值就不动（老规矩）
    const judgedAt = Date.now();
    const c = a.check();
    // ★★ 2026-11-10（三项死读数修复之三）：把**三个时点**摊开说 ——
    //   ① 配置快照：本进程（MCP 宿主）启动/构造那一刻读的磁盘 config.json
    //   ② 运行时判定：现在这一刻算出来的 phase
    //   ③ 状态文件：autonomy.json 里今日已动 / 上次自主时刻
    //   以前只报「阶段 + 总开关」，于是两个进程（core 与 MCP）报出相反的开关时，
    //   看的人只能猜「谁是对的」—— 而现在能看出**它们是两个时刻的快照**。
    const iso = (ms) => new Date(ms).toISOString();
    const today = new Date(judgedAt).toISOString().slice(0, 10);
    const runsToday = a.state && a.state.runsTodayDate === today ? (a.state.runsToday || 0) : 0;
    const lines = [
      '阶段: ' + c.phase,
      '原因: ' + c.reason,
      '目标: ' + (String(a.config.targetSession || '').trim()
        || ('跟随当前 lead（动态）→ ' + (c.target && c.target.ok
          ? c.target.sessionId + '（' + (c.target.leadSource || '来源未标注') + '）'
          : '解析不出：' + String((c.target && c.target.why) || '—').slice(0, 160) + ' → 不下发'))),
      '宿主上报: ' + (c.hostActivity && c.hostActivity.ok
        ? Math.round(c.hostActivity.minutes) + ' 分钟前活动（' + (c.hostActivity.host || '?') + ' 报的 ' + c.hostActivity.sessionId + '）'
        : '拿不到（UNKNOWN，不动）' + (c.hostActivity && c.hostActivity.why ? '：' + c.hostActivity.why : '')),
      '阈值: ' + a.config.idleThresholdMinutes + ' 分钟',
      '今日已动: ' + runsToday + ' / ' + a.config.maxRunsPerDay
        + (a.state && a.state.runsTodayDate && a.state.runsTodayDate !== today ? '（文件里最后一次写的是 ' + a.state.runsTodayDate + ' 的 ' + (a.state.runsToday || 0) + ' 次）' : ''),
      '总开关: ' + (a.config.enabled ? '开' : '关'),
      '配置快照: 读于 ' + (Number.isFinite(a.configAtMs) ? iso(a.configAtMs) : '未记录') + '（本进程构造 Autonomy 那一刻）',
      '判定时刻: ' + iso(judgedAt),
      '★ 若另一个进程（core）报的总开关与这里相反，先比这两个时刻 —— 时间不同是旧快照，不是矛盾。',
    ];
    if (c.phase === 'autonomous') {
      lines.push('');
      lines.push('—— 进入自主时间时会作为 followup 投给宿主的那段话 ——');
      lines.push(autonomousPrompt(c, { threshold: a.config.idleThresholdMinutes }));
    }
    return lines.join('\n');
  }

  if (name === 'soul_ledger') {
    // ★ 实体在 runLedger() 里（就在本文件上半，callTool 之前）。
    //   抽出来只为一件事：让自检能直接喂一份临时配置进来 ——
    //   不启动服务、不读生产 config、不碰生产 data。
    return runLedger(a, cfg);
  }

  if (name === 'soul_context') {
    const { renderContext, usedTokens, watermarkOf, idleText, nowText, hostPressure, nativePressure } = await import('../organs/context.mjs');
    const s = store();
    let win = Number(args.windowTokens) || (s.__cfg.context && s.__cfg.context.windowTokens) || 1048576;
    const persona = String(args.persona || '');

    let idleMs;
    let used;
    // ★ 2026-11-07 补：不传 session 时，挑「最近写过的那条」报水位。
    //   原来只有显式给 session 才报 —— 于是「随口问一句现在多少」拿到的是空。
    //   而「随口问」才是最常发生的那一次。
    // ★ 2026-11-09 改：默认取**调用者自己**，不再取「最近写过的那条」。
    //   原因：Aurabot 群的会话全天在跑，永远是它 —— 而它不是你。
    //
    // ★★ 2026-11-09 修（本次）：这里原来写的是裸 `ctx.sessionId`，而 callTool 当时没有
    //   第三个参数 —— 于是**不传 session 时整条分支 ReferenceError**，
    //   「退回最近写过的那条」那段从来没被执行过（死代码，看着像兜底其实不存在）。
    //   `ctx` 的出处是查实的，不是猜的：`{ name, args, at, sessionId }` 是本项目的
    //   **工具执行上下文** —— src/tools/registry.mjs:68 `execute(name, args, ctx = {})`
    //   / :72 `sessionId: ctx.sessionId || null`，调用方 src/agent/loop.mjs:164
    //   `execute(call.name, call.args, { sessionId })`。
    //   **不是** control hub（那个在 index.mjs 叫 __controlHub，本文件里叫 ctl）。
    //   修法就照它的约定：给 callTool 补同形状的第三参数（默认 {}）。
    //   ★ 遗留：两条 MCP 腿都是 2 参数调用，所以恒走到退回分支 ——
    //     要让「取调用者自己」真成立得改那两条腿（接口改动，不在本次范围）。
    let sid = args.session ? String(args.session) : String((ctx && ctx.sessionId) || '');
    let sidFrom = args.session ? 'args' : (sid ? 'caller' : '');
    if (!sid) {
      const all = s.list();
      if (all.length) {
        sid = all.slice().sort((a, b) => (b.mtime || b.t || 0) - (a.mtime || a.t || 0))[0].id;
        sidFrom = 'recent';
      }
    }
    // ★ 口径优先：原生引擎快照（nativePressure）> 宿主（DSH）pressureTokens > v4 自算。
    //   读不到才退回下一级，并且**在输出里说清是哪一种**。
    let basis = '';
    let hostNote = '';
    if (sid) {
      const sess = s.tailFrames(sid, 1);
      if (sess && sess.frames.length) {
        const last = sess.frames[sess.frames.length - 1];
        idleMs = Date.now() - last.t;
      }

      const np = nativePressure(sid, ctx && typeof ctx.nativePressureReader === 'function' ? { reader: ctx.nativePressureReader } : {});
      if (np.ok) {
        used = np.tokens;
        if (np.window) win = np.window;
        if (np.source === 'provider_usage') {
          basis = '原生引擎实测（provider usage.inputTokens）';
        } else if (np.source === 'local_budget_estimate') {
          basis = '原生本地预算校准估算（calibratedTotalTokens）';
        } else {
          basis = '原生引擎水位（' + String(np.source) + '）';
        }
      } else {
        const hp = hostPressure(sid, { dshHome: args.dshHome, staleMs: args.staleMs });
        if (hp.ok) {
          used = hp.tokens;
          if (hp.window) win = hp.window;
          basis = '宿主口径 pressureTokens';
          if (hp.stale) {
            const min = Math.max(0, Math.round((Date.now() - hp.mtimeMs) / 60000));
            hostNote = '（⚠ 快照 ' + min + ' 分钟前，可能不是最新一轮）';
          }
        } else {
          used = usedTokens(s, sid, persona);
          basis = 'v4 自算（**不是宿主口径**，仅供参考）';
          hostNote = '（读不到宿主水位：' + hp.reason + '）';
        }
      }
    }

    const lines = ['现在：' + nowText()];
    // ★ 取的是谁必须说清 —— 这个 bug 的一半就是「回执不说来源」。
    //   「最近写过的那条」在 Aurabot 群常驻时几乎总是别人，**不许冒充调用者**。
    // ★ 这一整段只解释「你没给 session 时我凭什么挑了这个」——
    //   显式给了 session 的人不需要解释，问了反而像没听他的话（第一版就写错了这里）。
    if (!args.session) {
      if (sidFrom === 'caller') lines.push('（没指定会话，取调用者：' + sid + '）');
      else if (sidFrom === 'recent') lines.push('（没指定会话，也拿不到调用者身份，取最近写过的那条：' + sid + ' —— 这可能不是你）');
      else lines.push('（没指定会话，也拿不到调用者身份，且本地一条会话都没有 —— 只报时间和空闲）');
    }
    if (idleMs != null) lines.push('该会话最后一次写入：' + idleText(idleMs));
    if (used != null) {
      const wm = watermarkOf(used, win);
      lines.push('上下文：' + used + ' tokens / ' + win + '（' + (used / win * 100).toFixed(1) + '%）' + '  ← ' + basis);
      if (hostNote) lines.push(hostNote);
      if (wm) lines.push(wm.text);
      else lines.push('（未到 45% 提示线，不打扰）');
      // ★ 一句必须说清的边界：这是**我这个容器里**的会话水位，不是宿主的。
      //   宿主用了多少上下文，是宿主的私事 —— 一个外部记忆层不该假装知道。
      lines.push('★ 这是本软件自己这个容器的水位，**不是你宿主 harness 的**。宿主的上下文我看不到。');
    }
    return lines.join('\n');
  }

  if (name === 'soul_file') {
    const { SoulIndex } = await import('../organs/soul-scan.mjs');
    const s = store();
    // ★ 2026-11-10（R1）：书房根不再写死开发机路径 —— 显式参数 → config.soul.root →
    //   开发默认（存在才用）→ <安装根>/workspace。
    const root = String(args.root || (s.__cfg.soul && s.__cfg.soul.root) || devPathOr('soulRoot', path.join(appRoot(), 'workspace')));
    let idx = soulIdxCache.get(root);
    if (!idx) { idx = new SoulIndex(root, { ttl: (s.__cfg.soul && s.__cfg.soul.ttl) || 5000 }); soulIdxCache.set(root, idx); }
    const r = idx.refresh();

    if (args.ptr) {
      const o = idx.open(String(args.ptr));
      if (!o) return '打不开：' + args.ptr;
      return (o.line ? '第 ' + o.from + '–' + o.to + ' 行（命中第 ' + o.line + ' 行）' : '全文') + '\n' + o.path + '\n\n' + o.text;
    }

    const q = idx.search(args.terms, { limit: args.limit || 15 });
    const st = idx.stats();
    const head = '书房 ' + st.files + ' 个文件 / ' + st.mb + 'MB' + (r ? '（本次读了 ' + r + ' 份）' : '（没变，没读盘）');
    if (!q.hits.length) return head + '\n搜不到「' + (args.terms || []).join(' ') + '」';
    const lines = [head, '命中 ' + q.hits.length + ' 条 / ' + q.ms + 'ms', ''];
    for (const h of q.hits) {
      lines.push(h.rel + ':' + h.line + '  →  ' + h.ptr);
      lines.push('  ' + h.snippet);
    }
    return lines.join('\n');
  }

  if (name === 'soul_skill') {
    // ★ 2026-11-11：技能加载器。判据全在 skills/index.mjs，这里只做「动作 → 调用」的翻译。
    //   单例挂在 globalThis：MCP 每条调用都是新的一轮，重建库会每次重扫目录（21 个目录 stat）。
    const action = String(args.action || 'list');
    const { SkillLibrary } = await import('../skills/index.mjs');
    const { skillsDirsOf } = await import('../config.mjs');
    const dirs = skillsDirsOf(s.__cfg || {});
    if (!dirs.length) {
      return JSON.stringify({ ok: false, error: '没有技能目录（config.skills.dirs 未配，且本机没有默认技能目录）' }, null, 2);
    }
    if (!globalThis.__skillLib) globalThis.__skillLib = new SkillLibrary({ dirs });
    else globalThis.__skillLib.dirs = dirs;    // 配置变更即时生效，不必重启
    const lib = globalThis.__skillLib;
    const force = args.refresh === true;
    if (action === 'get') {
      const one = lib.get(args.name, { refresh: force });
      if (!one) {
        return JSON.stringify({ ok: false, error: '没有这个技能：' + String(args.name || ''), 已知: lib.list().map((x) => x.name) }, null, 2);
      }
      return JSON.stringify({ ok: true, name: one.name, description: one.description, file: one.file, bytes: one.bytes, chars: one.chars, body: one.body }, null, 2);
    }
    const st = lib.stats();
    return JSON.stringify({
      ok: true,
      roots: st.roots,
      missingRoots: st.missingRoots,
      count: st.count,
      bytes: st.bytes,
      scannedAt: st.scannedAt,
      skills: lib.list({ refresh: force }).map((x) => ({
        name: x.name, file: x.file, bytes: x.bytes,
        description: String(x.description || '').slice(0, 140),
      })),
    }, null, 2);
  }

  if (name === 'soul_compact') {
    const { compactRange } = await import('../organs/compaction.mjs');
    const sid = String(args.session || '');
    if (!sid) return '要给 session';
    const sObj = store();
    // 指定 start/end 或非原生检查点区间时，按新「线索 × 时间」格式生成并保持 meta 兼容（Design §6.1）
    const r = compactRange(sObj, sid, {
      start: args.start,
      end: args.end,
      format: 'thread-timeline-v1',
      keepRelational: sObj.__cfg?.context?.checkpoint?.keepRelational !== false,
    });
    if (!r.ok) return '压缩失败：' + r.err;
    return '已压 seq ' + r.start + '–' + r.end + '\n\n' + r.pointer;
  }

  if (name === 'soul_waker') {
    const { Ledger } = await import('../organs/waker.mjs');
    const s = store();
    // v4 soul_waker owns its writable Core ledger below. The statusDir file is a
    // compatibility read source for pre-integration lead-waker records; do not
    // assume an active DSH plugin still writes it or merge it into the Core file.
    const fallbackFile = path.join(s.__cfg.dataDir, 'ledger.json');
    // Core creates the single writable Ledger instance used by notifications and organs.
    // MCP must reuse it; opening a second instance over the same JSON can lose concurrent writes.
    const sharedLedger = globalThis.__ledger;
    const l = sharedLedger && typeof sharedLedger.views === 'function'
      ? sharedLedger
      : new Ledger(fallbackFile);
    const localFile = String(l.file || fallbackFile);
    const action = String(args.action || 'state');

    if (action === 'ingest') {
      // ★★ 2026-11-10 第三轮（独立验收 P2）：soul_waker 是**外部调用方直接控制 title** 的入口，
      //   写进去就落盘、还会被读出来回显。以前 key 与 title 原样写 ——
      //   一条带 {"key":{"inner":"…"}} 的标题能原封不动进台账文件。
      //   现在与 HTTP / MCP 出口同一份 redactBody（guardBody）。
      const title = guardBody(String(args.title == null ? '' : args.title)).slice(0, 200);
      const key = guardBody(String(args.key || (Date.now() + '|' + title.slice(0, 40))));
      const from = guardBody(String(args.from == null ? '' : args.from)).slice(0, 80);
      const r = l.ingest({ key, t: new Date().toISOString(), title, from, tier: args.tier });
      // ★ 回显的是**入库后的 key**（可能被脱过）—— 回显原 key 等于把秘密再送一遍。
      return r.ok ? '已收进台账 ' + (r.record && r.record.key) : '没收：' + r.err;
    }

    if (action === 'decide') {
      // ★ 第三轮（P2）：入库时 key 已按同一份规则脱敏，查的时候也要用同一形态，
      //   否则「带凭据形状的 key」永远找不到自己那一条（静默变成「没有这条 key」）。
      const key = guardBody(String(args.key || ''));
      if (!key) return 'decide 要给 key';
      // Decide only keys recorded in the current v4 Core Ledger; fail clearly otherwise.
      if (!l.find(key)) {
        return '判定失败：写路径 ' + localFile + ' 里没有这条 key。'
          + '\n  soul_waker 只对 AgentSoul v4 当前 Core 台账中的事件执行判定。';
      }
      // ★ 第三轮（P2）：note / charterNote 是调用方可控的自由文本，同样落盘 + 回显。
      const note = args.note == null ? undefined : guardBody(String(args.note)).slice(0, 600);
      const charterNote = args.charterNote == null ? undefined : guardBody(String(args.charterNote)).slice(0, 300);
      const r = l.decide(key, { decision: args.decision, charter: args.charter, note, charterNote });
      if (!r.ok) return '判定失败：' + r.err;
      return '已判定 ' + key + '：' + r.event.decision + ' / 宪章 ' + r.event.charter + ' → ' + r.event.stage;
    }

    const localViews = l.views();
    const localEvents = Array.isArray(l.events) ? l.events : [];
    const lines = [
      'AgentSoul v4 本地台账（Core 单写者）: ' + localFile,
      '全本 ' + localEvents.length + ' 条 · 未处理 ' + localViews.badge + ' 条',
      '  要你执行 ' + localViews.act.length + '　你已执行 ' + localViews.done.length + '　要审计没审 ' + localViews.audit.length + '　你自己决定做的 ' + localViews.auto.length,
    ];
    const dump = (name, arr) => {
      if (!arr.length) return;
      lines.push('');
      lines.push('【' + name + '】');
      for (const ev of arr.slice(0, 8)) {
        lines.push('  ' + guardBody(String(ev.key == null ? '' : ev.key)).slice(0, 40) + '  ' + guardBody(String(ev.title == null ? '' : ev.title)).slice(0, 40) + '  [' + ev.stage + '/' + (ev.decision || '-') + '/' + ev.charter + ']');
      }
    };
    dump('本地待处理', localEvents.filter((ev) => ev.stage === 'pending'));
    dump('本地要你执行', localViews.act);
    dump('本地要审计没审', localViews.audit);
    dump('本地你已执行', localViews.done.slice(0, 3));
    dump('本地已拦截', localViews.blocked);
    dump('本地需复核', localEvents.filter((ev) => ev.stage === 'stuck' || ev.stage === 'held' || ev.stage === 'auditing'));
    lines.push('');
    lines.push('AgentSoul v4 soul_waker 是当前跨会话事件台账与宪章判定的唯一运行入口。');
    return lines.join('\n');
  }

  if (name === 'soul_query') {
    const { Query } = await import('../tools/query.mjs');
    const { openLedgerRead } = await import('../organs/ledger-read.mjs');
    const viewer = ctx?.viewer === undefined ? undefined : resolveViewerOrDefault(ctx.viewer);
    const restricted = viewer !== undefined && !isPrivilegedViewer(viewer);
    // ★ 书房层：一个「适配器」把 soul_file 那个检索包成 Query 要的形状。
    //   为什么包一层而不是让 Query 直接读盘：Query 是通用库，它不该知道
    //   「书房长什么样、缓存在哪」。那一层知识留在 mcp-tools 里。
    const soulRoot = cfg.soul && cfg.soul.root;
    let soulAdapter = null;
    if (soulRoot && !restricted) {
      const { SoulIndex } = await import('../organs/soul-scan.mjs');
      let idx = soulIdxCache.get(soulRoot);
      if (!idx) { idx = new SoulIndex(soulRoot, { ttl: (cfg.soul && cfg.soul.ttl) || 5000 }); soulIdxCache.set(soulRoot, idx); }
      soulAdapter = {
        search: (terms, opt) => {
          // ★ 必须先 refresh() —— SoulIndex 是懒加载的。
          //   只 new 不 refresh，search 会安静地返回 0 条。
          //   2026-11-07 踩过：同一个 idx，soul_file 里能搜到、这里搜不到，
          //   差别就在 soul_file 调了 refresh() 而这里没调。
          //   **「搜了、没有」和「根本没扫」长得一模一样** —— 所以这一行是必需的，不是优化。
          idx.refresh();
          const r = idx.search(terms, { limit: (opt && opt.limit) || 8 });
          return { hits: (r && r.hits) || [] };
        },
        open: (ptr) => idx.open(String(ptr)),
      };
    }
    let source;
    try {
      source = openLedgerRead(cfg);
      if (restricted && source.backend === 'jsonl') return 'LEDGER_UNAVAILABLE：旧账本没有可核验的受众范围';
      const q = new Query(restricted ? null : s, source, { soul: soulAdapter, viewer });
      const backend = source.backend === 'sqlite' ? 'SQLite mo_ledger' :
        source.backend === 'jsonl' ? 'JSONL' : (source.why || '未连接');
      if (a.now === true) return JSON.stringify(q.now());
      if (a.open) {
        const r = q.open(String(a.open));
        return r && r.ok ? (r.ptr + (r.superseded?' [已废止·仅供溯源]':'') + '\n' + r.text + (r.kind === 'ledger' ? '\n《墨》来源：' + backend : '')) : ('打不开 ' + a.open + '：' + (r && r.hint || '未知'));
      }
      const terms = Array.isArray(a.terms) ? a.terms : [String(a.terms || '')];
      const r = q.search(terms, { limit: Math.min(Number(a.limit) || 8, 50) });
      if (r.code && r.code !== 'OK') return '[' + r.code + '] ' + (r.hint || '') + (r.scope ? '\n范围：' + r.scope : '');
      if (!r.hits || !r.hits.length) return '没有命中「' + terms.join(' + ') + '」\n★ 这是「搜了、没有」，不是「搜不到」——' + (r.scope || '') + '\n《墨》来源：' + backend;
      // ★ 层名要标出来 —— 三条命中的形状对，但「这条是会话里的」和
      //   「这条是我写在书房里的」不一样：一个是过程，一个是写下来的东西。
      const LAYER = { ledger: '账本', log: '会话', soul: '书房' };
      const counts = {};
      for (const h of r.hits) counts[h.layer] = (counts[h.layer] || 0) + 1;
      const spread = Object.keys(counts).map(k => (LAYER[k] || k) + ' ' + counts[k]).join(' · ');
      const lines = [r.hits.length + ' 条（' + spread + (r.total > r.hits.length ? ' / 共 ' + r.total : '') + '）'];
      for (const h of r.hits) {
        lines.push('  ' + '[' + (LAYER[h.layer] || h.layer) + ']'.padEnd(2) + ' ' + h.ptr + (h.superseded?'  [已废止·仅供溯源]  ':'  ') + String(h.snippet || '').slice(0, 120));
      }
      // ★ 没接上哪层要说 —— 「搜了没有」和「那层没接」是两件事。
      lines.push('《墨》来源：' + backend);
      const miss = [];
      if (!r.connected.ledger) miss.push('账本（' + (r.connected.ledgerError || '没接') + '）');
      if (!r.connected.soul) miss.push('书房（' + (r.connected.soulNote || '没配 soul.root') + '）');
      if (miss.length) lines.push('  ⚠ 这两层是盲区：' + miss.join(' · '));
      return lines.join('\n');
    } catch (err) {
      return '[QUERY_READ_UNAVAILABLE] ' + (err?.code || 'READ_ERROR') + '，没有回退旧账本';
    } finally {
      source?.close?.();
    }
  }
  if (name === 'soul_grep') {
    // ★ 懒加载 + 常驻：openMetaStore(只读) 实测 30ms，第一次用时开、之后复用。
    //   库不存在时**不抛错**，返回一句能看懂的话 —— 「索引还没建」和「索引坏了」要能分开。
    // ★ 2026-11-12：库挪到 00-记忆库（开发者定），路径从配置读。
    // ★★ 2026-11-26：**改成调 metaDbPath()，不再自己写一份公式。**
    //   原来这里内联复制了「libDir 优先、否则 dataDir」那段，后果是
    //   AGENT_SOUL_META_DB 这个最高优先级的 override 只对 soul_echo_* 生效，
    //   soul_grep 看不见它 —— 同一个进程里两个工具解析到两个不同的库。
    //   （实测场景：适配器从源码树起、config 无 memory 段时，
    //     soul_echo_* 走 override 到统一库，soul_grep 却落回 dataDir 的旧库。）
    //   判据：库在哪只许有一处定义。改一处，两个工具同时生效。
    const dbPath = metaDbPath(cfg);
    const q = String(a.q || '').trim()
    if (!q) return '缺 q'
    const lim = Math.max(1, Math.min(50, Number(a.limit) || 10))
    // ★ 直接复用 HTTP 那套的判定逻辑太绕（它要 req/res），这里走同一份 store 和 search()。
    const { openMetaStore } = await import('../db/index.mjs')
    let st = null
    try {
      st = openMetaStore({ path: dbPath, mode: 'readonly' })
    } catch (e) {
      return '索引库打不开（' + dbPath + '）：' + String((e && e.message) || e).slice(0, 200)
        + '\n★ core 启动约 15 秒后会自动建库（GET /api/index/status 看进度）；也可手动 node tools/db-sync.mjs。'
    }
    try {
      const r = st.search(q)
      const hits = (r.results || []).slice(0, lim)
      if (!hits.length) {
        return '索引里没有「' + q + '」。（候选 ' + r.candidates + '，扫描 ' + r.scanned + '）\n'
          + '★ 「搜了没有」和「索引没建」是两件事 —— 看 index.frames：' + JSON.stringify(r.index || {})
      }
      const lines = hits.map((h, i) => (i + 1) + '. ' + h.ptr + '\n   '
        + String(h.snippet || '').replace(/\s+/g, ' ').slice(0, 160))
      return '「' + q + '」命中 ' + hits.length + ' 条（候选 ' + r.candidates + '，扫描 ' + r.scanned + '）：\n'
        + lines.join('\n')
        + '\n\n★ 取原文：soul_frame({ session: "<会话id>", seq: <n> })'
    } finally {
      try { st.close() } catch (e) {}
    }
  }
  if (name === 'soul_self') {
    const { checkSelf } = await import('../tools/self.mjs');
    // ★ 2026-11-17：单一来源 —— 与 index.mjs 用的是同一个解析器（self.file → AGENT_SOUL_SELF
    //   → devFileOr('selfMd') → <soul.root>/SELF.md）。这里再自己拼一份就是第二处判断。
    const { resolveSelfFile } = await import('../config.mjs');
    const file = a.file || resolveSelfFile(cfg) || null;
    const r = checkSelf({ file, budget: Number(a.budget) || undefined });
    const lines = [r.code + (r.file ? '  ' + r.file : ''), r.hint || ''].filter(Boolean);
    for (const c of r.checks || []) lines.push('  [' + (c.ok ? '✓' : '✗') + '] ' + c.title + (c.why ? '  ' + c.why : ''));
    if (r.skipped && r.skipped.length) lines.push('  跳过：' + r.skipped.join(',') + '  ← 没检查不等于通过');
    return lines.join('\n');
  }
  if (name === 'soul_mnemon') {
    const { MnemonProbe } = await import('../organs/mnemon-probe.mjs');
    const dir = a.dir || (cfg.mnemon && cfg.mnemon.runtimeDir) || undefined;
    const p = new MnemonProbe(dir);
    const m = p.measure();
    return (p.render ? p.render(m) : JSON.stringify(m, null, 2));
  }

  if (name === 'soul_cleanup') {
    // ★ 2026-11-10 · E 切片：**唯一的定点清理入口**。
    //   器官实例由 index.mjs 挂在 globalThis 上（与 soul_ask_host 同一个理由：callTool 拿不到构造上下文）。
    //   ★ 这里**不判「有没有宿主」**—— 判据在 organs/cleanup.mjs 里，一处；
    //     在第二个地方再判一次，两边迟早各说各话。
    const organ = globalThis.__targetedCleanup;
    if (!organ || typeof organ.run !== 'function') {
      return JSON.stringify({ ok: false, error: '定点清理器官没接上（v4 里没有 cleanup 实例）' }, null, 2);
    }
    const r = await organ.run({
      sessionId: a.sessionId,
      targetSession: a.targetSession,
      startSeq: a.startSeq,
      endSeq: a.endSeq,
      reason: a.reason,
      timeoutMs: a.timeoutMs,
    });
    const out = {
      ok: r.ok === true,
      stage: r.stage,
      ...(r.ok ? {} : { reason: r.reason }),
      opId: r.opId || null,
      targetSession: r.targetSession || null,
      // ★ 目标从哪来的：caller / autonomy.targetSession / heartbeat-lead。
      //   出了事第一件事就是分「投错了」还是「人改过配置」—— 这一格就是给那个用的。
      targetSource: r.targetSource || null,
      ...(r.targetWhy ? { targetWhy: r.targetWhy } : {}),
      seq: r.startSeq == null ? null : { start: r.startSeq, end: r.endSeq },
      coverage: r.coverage || null,
      pointer: r.pointer || null,
      framesAffected: r.ok ? r.framesAffected : null,
      bytesAffected: r.ok ? r.bytesAffected : null,
      at: r.at || null,
      atSource: r.atSource || null,
      host: r.host || null,
      receiptPersisted: r.receiptPersisted === true,
      ...(r.pointer ? { how: '回取：soul_open ' + r.pointer } : {}),
    };
    if (r.ok) {
      out.note = '宿主回执已核对（targetSession / opId / 起止 seq 逐字相等）。framesAffected 是宿主自报，v4 无法独立复核';
    } else if (r.stage === 'stub' || r.stage === 'no-host' || r.stage === 'no-control') {
      out.note = '没有真的清理发生在任何会话上 —— 这一条失败回执只说明「这件事没做成」，不是「做了但结果不好」';
    }
    return JSON.stringify(out, null, 2);
  }

  if (name === 'soul_ask_host') {
    // ★★ 2026-11-07：这是「v4 能主动推宿主」的第一个真实调用点。
    //   在它之前，hub.exec() 写着却**没有任何调用者** —— 通道能连、能握手、能被看见，
    //   但 v4 从来没真正派过活。**「能连」和「能推」是两件事，别混。**
    const ctl = globalThis.__controlHub;
    if (!ctl) return JSON.stringify({ ok: false, error: '控制通道没接上（v4 里没有 hub 实例）' }, null, 2);

    const cap = String(a.cap || '');
    const action = String(a.action || '');
    if (!cap || !action) return JSON.stringify({ ok: false, error: 'cap 和 action 都要给' }, null, 2);

    // ★★ 2026-11-07 修（第一次写错的）：**hub.whoHas(cap) 返回的是宿主对象数组，不是 id。**
    //   我把它直接当 hostId 传给 exec()，于是 exec 拿数组去 Map.get() → 找不到 →
    //   reject 里拼 `'宿主不在: ' + hostId` → **把整个宿主对象（含 socket 内部状态）序列化进错误信息**。
    //   那条返回有 3KB，全是 _readableState / _writableState。
    //   ★ 教训：**用别人的 API 之前先看它返回什么形状**，别照着名字猜。
    //
    //   ★ 顺带改好一点：不只听「谁说会」，还要看「谁真的能干」——
    //     声明为桩（meta.stubs）的能力，派过去只会等超时（hub 现在会提前 reject，但更该在这里就筛掉）。
    const all = ctl.snapshot().filter((h) => h.host && h.host !== '(未 hello)');
    const able = all.filter((h) => (h.caps || []).includes(cap) && !(h.stubs || []).includes(cap));

    // 指定了宿主：先校验它真的能干这件事
    let target;
    let why;              // ★ 提到外面：原来写在 else 块里，出了块就是 undefined
    if (a.host) {
      target = all.find((h) => h.host === a.host || h.id === a.host);
      if (!target) return JSON.stringify({ ok: false, error: '没有这个宿主：' + a.host, 连着的是: all.map((h) => h.host) }, null, 2);
      if (!(target.caps || []).includes(cap)) return JSON.stringify({ ok: false, error: target.host + ' 不会 ' + cap, 它会的是: target.caps }, null, 2);
      if ((target.stubs || []).includes(cap)) return JSON.stringify({ ok: false, error: target.host + ' 声明 ' + cap + ' 是桩（能力在、路没通）', 它的桩: target.stubs }, null, 2);
    } else {
      if (!able.length) {
        return JSON.stringify({
          ok: false,
          error: '没有宿主真的能干 ' + cap,
          hint: '连着的是：' + all.map((h) => h.host + ' caps=[' + (h.caps || []).join(',') + ']' + ((h.stubs || []).length ? ' stubs=[' + h.stubs.join(',') + ']' : '')).join(' / '),
        }, null, 2);
      }

      // ★★ 2026-11-07 改：自动挑**不能是「第一个」**。
      //
      //   原来写的是 `able[0]` —— 那是**连接顺序**，不是判断。
      //   两个宿主都能干时，挑到谁纯看谁先连上：重连一次顺序就变了，
      //   而且人看结果时**完全不知道它凭什么挑了这个**。
      //
      //   ★ 新规则（可解释、可预测）：
      //     ① 只有一个能干的 → 就它
      //     ② 多个 → 挑「最近一次上报 state 最新的」
      //        理由：**有新鲜 state 说明它活着**。一个连上来却从不说话的宿主，
      //        能派活不代表会干活 —— 而 v4 自己看不见宿主内部，只能靠这个。
      //     ③ 都没上报过 state → 按连接时间，**并在输出里说清这是退让**
      if (able.length === 1) {
        target = able[0];
        why = '只有它在干 ' + cap;
      } else {
        const withState = able.filter((h) => h.state && h.state.at);
        if (withState.length) {
          withState.sort((x, y) => new Date(y.state.at) - new Date(x.state.at));
          target = withState[0];
          why = able.length + ' 个都能干 ' + cap + '，挑它是因为它的 state 最新（' + target.state.at + '）—— 有新鲜 state 说明它活着';
        } else {
          target = able[0];
          why = able.length + ' 个都能干 ' + cap + '，但都还没上报过 state —— 只能按连接顺序挑了「' + target.host + '」（这条是退让，不是判断）';
        }
      }
    }
    const hostId = target.id;

    try {
      const data = await ctl.exec(hostId, cap, action, a.args || {}, Number.isFinite(a.timeoutMs) ? a.timeoutMs : 15000);
      // ★ 输出里带上「挑了谁、为什么」—— 不让人自己猜
      return JSON.stringify({ ok: true, host: hostId, hostName: target.host, cap, action, why: why || '你指定的', data }, null, 2);
    } catch (e) {
      return JSON.stringify({ ok: false, host: hostId, cap, action, error: String(e && e.message || e), hint: e && e.hint }, null, 2);
    }
  }

  if (name === 'soul_diagnose') {
    const s2 = store();
    const list = s2.list();
    // 挑会话：给了片段就匹配，没给就挑最近改过的
    let target = null;
    if (a.session) {
      const q = String(a.session);
      target = list.find((x) => x.id === q) || list.find((x) => x.id.includes(q));
      if (!target) return JSON.stringify({ ok: false, error: '找不到会话：' + q, 候选: list.slice(0, 5).map((x) => x.id) }, null, 2);
    } else {
      target = [...list].sort((x, y) => (y.mtime || 0) - (x.mtime || 0))[0];
      if (!target) return JSON.stringify({ ok: false, error: '一个会话都没有' }, null, 2);
    }
    const st = s2.load(target.id);
    if (!st || !Array.isArray(st.frames)) return JSON.stringify({ ok: false, error: '这个会话读不出帧：' + target.id }, null, 2);

    const r = diagnose(st.frames);
    let cands = r.candidates;
    if (a.kind) cands = cands.filter((c) => c.kind === String(a.kind));
    const lim = Number.isFinite(a.limit) ? Math.max(1, Math.min(100, a.limit)) : 10;
    return JSON.stringify({
      ok: true,
      session: target.id,
      frames: r.frames,
      候选: cands.length,
      按类型: r.stats.byKind,
      // ★ 先说清「这不是判决」—— 它只指出可疑段，要不要删、删哪段得人看
      note: '这些是「值得看一眼的段落」，不是判决。每段都给了门牌，用它去 memq open 看原文再定。',
      items: cands.slice(0, lim),
    }, null, 2);
  }

  if (name === 'soul_guard') {
    const guardLlm = await (async () => {
      try {
        const c = loadConfig();
        const { LlmClient, isKeylessProfile } = await import('../llm/client.mjs');
        const cli = new LlmClient(c.llm);
        const prof = cli.resolveProfile();
        if (!(prof && prof.baseUrl && (prof.apiKey || isKeylessProfile(prof)))) return null;
        return { chat: async (msgs) => {
          const res = await cli.chat(msgs);
          const text = typeof res === 'string' ? res : (res && (res.content || res.text)) || '';
          return { content: text };
        } };
      } catch { return null; }
    })();
    const r = await guardCheck(
      { text: a.text, from: a.from, role: a.role },
      { llm: guardLlm }
    );
    // ★ 2026-11-07 加：模糊层不可用时**要说出来**。
    //   不说的后果：用户以为「审核过了」，其实只过了规则层 ——
    //   而「静默降级」比「报错」更让人困惑（开发者原话）。
    const out = { ...r };
    // ★ 2026-11-10：MCP 出口也再脱一次（与 HTTP 同一判据）。
    //   它和 HTTP 是两条路，谁都不能指望「对面已经脱过了」。
    out.why = guardRedact(out.why, 400);
    out.lines = Array.isArray(out.lines) ? out.lines.map((x) => guardRedact(x, 40)) : [];
    out.evidence = guardRedactEvidence(out.evidence);
    // ★ 2026-11-10 第二轮（P2）：原文回声与 HTTP 走同一份结构脱敏（redactBody）。
    //   MCP 的返回值会进宿主会话/日志，凭据同样不该跟着走。
    if (out.text != null) out.text = guardBody(out.text);
    // ★ 2026-11-10：guard 现在的「降级」只有一个形状 —— via==='fallback'（附 evidence.code）。
    //   旧的两个判据（via==='llm-error' / 规则 pass 但文本像「你看着办」）已经不可能再出现：
    //   前者改名成了 fallback+exception，后者现在直接返回 fallback+unconfigured。
    //   ★ 原因必须分开说：没配 key / 超时 / 调用失败 / 回了个看不懂的 —— 四种都不是「审过了」。
    if (r.via === 'fallback') {
      const ev = r.evidence || {};
      out.degraded = true;
      out.degradedWhy = ev.code === 'LLM_UNCONFIGURED'
        ? '没有配置 llm.apiKey —— 模糊判断这一层没跑，只过了规则层。填 key 后重启即可恢复。'
        : ev.code === 'LLM_TIMEOUT'
          ? '模型调用超时（上限 ' + (ev.timeoutMs == null ? '?' : ev.timeoutMs) + 'ms）—— 已转人判断，不等于审过了。'
          : ev.code === 'LLM_UNPARSABLE'
            ? '模型回了看不懂的内容 —— 已转人判断，不等于审过了。'
            : '模型调用失败 —— 已转人判断，不等于审过了。原因：' + String(ev.error || '未知');
    }
    return JSON.stringify(out, null, 2);
  }

  const e = new Error('没有这个工具: ' + name);
  e.code = 'NO_TOOL';
  throw e;
}
