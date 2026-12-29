/**
 * ECHO 真实派生索引检索 + 图记忆 v2 跨平台链网拓扑 + HMM 临时权重 & 候选《墨》HTTP 处理器。
 *
 * 彻底解决「拿 /api/search 帧库冒充 ECHO 统一库」的检索断层，并提供 Stage 1 跨平台图记忆 API：
 *   GET  /api/echo/search               真实调用 metaStore.echoSearch()（echo_words_fts / echo_summaries_fts）
 *   GET  /api/echo/graph                真实调用 echoGraphSearch()（叠加可选 HMM 会话临时权重）
 *   GET  /api/echo/graph/topology       只读采样 3D 记忆星河拓扑（节点/异构边/跨平台统计/脉冲）
 *   POST /api/echo/graph/enrich         （需鉴权、拒只读）增量构建三类跨平台拓扑桥边（mo_anchor/semantic_bridge/co_entity）
 *   GET  /api/echo/open                 真实调用 metaStore.echoOpen() 回取一手原文与上下相邻词句上下文
 *   GET  /api/echo/hmm/state            只读查看当前或全部会话的 HMM 临时权重场与 Top-1 推送溯源
 *   POST /api/echo/hmm/observe          （需鉴权）推进一轮会话图记忆临时权重计算，达标时返回 Top-1 推送
 *   POST /api/echo/hmm/ack              （需鉴权、拒只读）显式采纳确认某条推送记忆（写入 gn.calls + 1）
 *   POST /api/echo/hmm/reset            （需鉴权）立即清空/回收指定会话临时权重
 *   GET  /api/echo/hmm/candidates       只读查看待审核候选《墨》列表（fact/gain/loss）
 *   POST /api/echo/hmm/candidates/decide （需鉴权、拒只读）审核决定候选《墨》（accept 写入 SQLite mo_ledger 或 dismiss 忽略，promise 硬拒）
 *
 * 铁律：
 *   1. 默认打开 meta.sqlite / echo-graph.db 均为只读，用完即关，绝不阻塞主线程或残留文件锁；
 *   2. 绝不向响应泄漏系统私钥、API Key / Token / Cookie 或本机绝对路径；
 *   3. 无库 / 缺表 / FTS 未对齐时诚实返回结构化降级 JSON，绝不静默退回 frame_fts 或抛 500 崩溃。
 */

import fs from 'node:fs';
import path from 'node:path';
import { openMetaStore } from '../db/index.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import { parseV4LogFallbackPtr, resolveV4LogFallback } from '../db/echo.mjs';
import { ECHO_ROUTES } from '../memory/echo-evidence-policy.mjs';
import { queryFtsInWorker } from '../db/echo-query-worker.mjs';
import {
  allowed,
  isPrivilegedViewer,
  redactForViewer,
  resolveViewerOrDefault,
  inferAudienceFromStorageRow,
} from '../security/audience-policy.mjs';
import {
  MO_GRAPH_SID,
  echoGraphSearch,
  inspectGraphHealth,
  ensureGraphSchema,
  getGraphTopologySample,
} from '../db/echo-graph.mjs';
import { buildEchoGraphBridges } from '../db/echo-graph-builder.mjs';
import { createEchoGraphHmmTracker } from '../db/echo-graph-hmm.mjs';
import { echoHybridSearch } from '../db/echo-hybrid-search.mjs';
import {
  scanEchoHygiene,
  purifyEchoHygiene,
  restoreEchoHygiene,
  getHygieneSummary,
} from '../memory/echo-hygiene.mjs';
import {
  listLedgerConditions,
  setLedgerCondition,
} from '../memory/echo-conditions.mjs';
import { createBlindspotStore } from '../memory/echo-blindspot.mjs';
import {
  getDefaultEmbedderManager,
  hasWindowVectorsForTier,
} from '../memory/echo-embedder-manager.mjs';
import { createEchoEmbedder } from '../../tools/echo-embed.mjs';
import { createHmmActiveDispatcher } from '../organs/hmm-active-dispatcher.mjs';
import { createLedgerService, SYSTEM_SEED_SESSION_ID } from '../organs/ledger-service.mjs';
import { readonlyEnabled } from '../security/write-manifest.mjs';
import { diagnoseEventSidecar } from '../memory/echo-event-sidecar.mjs';
import { buildTopicCardFromLedger } from '../memory/echo-topic-card.mjs';
import { getLastTurnEchoReceipt } from '../memory/echo-kernel.mjs';
import { readGenesisReport, runGenesisReport } from '../memory/genesis-report.mjs';
import { createResearch } from '../memory/genesis-research.mjs';
import { notePresence } from '../memory/genesis-scheduler.mjs';

const MAX_BODY_BYTES = 256 * 1024;
const DEFAULT_SNIPPET_CHARS = 280;
const ECHO_WORKER_TIMEOUT_MS = 8000;
export const ECHO_FTS_DEFAULT_TIMEOUT_MS = 10_000;
export const ECHO_FTS_MIN_TIMEOUT_MS = 50;
export const ECHO_FTS_MAX_TIMEOUT_MS = 30_000;

export function resolveFtsSearchTimeoutMs(url, deps) {
  const baseTimeoutMs = clampInt(deps && deps.workerTimeoutMs, ECHO_FTS_DEFAULT_TIMEOUT_MS, 1, ECHO_FTS_MAX_TIMEOUT_MS);
  const rawTimeoutParam = url && url.searchParams ? url.searchParams.get('timeoutMs') : null;
  if (rawTimeoutParam !== null && String(rawTimeoutParam).trim() !== '') {
    return clampInt(rawTimeoutParam, baseTimeoutMs, ECHO_FTS_MIN_TIMEOUT_MS, ECHO_FTS_MAX_TIMEOUT_MS);
  }
  return baseTimeoutMs;
}
const MAX_HYBRID_HTTP_WORKERS = 8;
let activeHybridHttpWorkers = 0;

export const ECHO_QUERY_READ_ROUTES = Object.freeze([
  '/api/echo/search',
  '/api/echo/hybrid-search',
  '/api/echo/graph',
  '/api/echo/graph/topology',
  '/api/echo/open',
  '/api/echo/hmm/state',
  '/api/echo/hmm/candidates',
  '/api/echo/kernel/status',
  '/api/echo/pulse-review',
  '/api/echo/cold-review',
  '/api/echo/kernel/traces',
  '/api/echo/kernel/fitness',
  '/api/echo/darwin/status',
  '/api/echo/genesis/report',
  '/api/echo/genesis/state',
  '/api/echo/vault/status',
  '/api/echo/vault/history',
  '/api/echo/vault/proposals',
  '/api/echo/isotropy/status',
  '/api/echo/v31/overview',
  '/api/echo/v31/conditions',
  '/api/echo/v31/blindspots',
  '/api/echo/embedder/status',
  '/api/echo/last-turn-receipt',
  '/api/echo/topic-card',
]);

export const ECHO_QUERY_WRITE_ROUTES = Object.freeze({
  'POST /api/echo/pulse-review': '图脉冲约定复核与用户确认',
  'POST /api/echo/graph/enrich': '增量构建 echo-graph.db 三类跨平台拓扑桥边（mo_anchor / semantic_bridge / co_entity）',
  'POST /api/echo/hmm/observe': '向会话级 HMM 图脉冲推进一轮观测（返回 Top-1 主动推送与推理链）',
  'POST /api/echo/hmm/ack': '确认采纳推送记忆，记入 echo-graph.db gn.calls + 1',
  'POST /api/echo/hmm/reset': '强制回收指定会话的临时图记忆权重',
  'POST /api/echo/hmm/candidates/decide': '审核决定候选《墨》（accept 写入 SQLite mo_ledger 或 dismiss 忽略，promise 硬拒）',
  'POST /api/echo/kernel/recall': '交互式触发 ECHO v3 神经反射弧透视召回（L0/L1/L2）',
  'POST /api/echo/kernel/fitness/action': '人工生态位干预：置顶 L0 金牌 (pin) / 唤醒 L2 休眠 (wake) / 手动降噪休眠 (dormant)',
  'POST /api/echo/darwin/evolve': '手动启动一轮 Darwin-ECHO 权重竞争进化（可选双序 LLM 判官盲评，强制脱敏且单轮 ≤ 20 题）',
  'POST /api/echo/genesis/run': '手动运行内置开发集并保存最近一次检索对照实验报告',
  'POST /api/echo/genesis/action': '管理本地会话纠偏授权、研究与试用',
  'POST /api/echo/genesis/presence': '更新桌面端托盘和电源状态（仅内存）',
  'POST /api/echo/darwin/rollback': '将 Darwin-ECHO 参数基因组一键原子回滚至历史任意一代',
  'POST /api/echo/darwin/policy': '更新 Darwin-ECHO 每周空闲自动进化开关与单轮判官题数上限（默认关闭）',
  'POST /api/echo/vault/approve': '受发布票与主体签认保护的 GeneVault 事务化激活（支持 expectedActiveEpoch CAS）',
  'POST /api/echo/vault/rollback': '携带目标兼容版本与预期活跃代的 GeneVault 只追加原子回滚',
  'POST /api/echo/v31/hygiene/scan': '只读扫描 ECHO 历史脏库污染（injection / secondhand_transcript / duplicate_mo）',
  'POST /api/echo/v31/hygiene/purify': '零删除可逆记忆自净：写入 echo_hygiene_quarantine 旁路表并沉降噪声生态位',
  'POST /api/echo/v31/hygiene/restore': '一键可逆恢复 echo_hygiene_quarantine 已隔离条目（按 ptrs 或全量）',
  'POST /api/echo/v31/conditions': '向旁路表 mo_ledger_conditions 登记《墨》条件级负路由规则（notApplicableWhen / applicableWhen）',
  'POST /api/echo/v31/blindspots/resolve': '将元认知盲区地图中的指定主题标记为已解盲（resolved）',
  'POST /api/echo/embedder/install': '从白名单源按需下载旗舰向量底座（Qwen3-Embedding-0.6B ONNX INT8）',
  'POST /api/echo/embedder/activate': '激活指定向量底座偏好并按需启动后台句窗构建（绝不覆盖旧模型向量）',
  'POST /api/echo/embedder/build-windows': '后台非阻塞启动指定向量底座的增量句窗构建任务',
  'POST /api/echo/event-diagnose': 'ECHO 4.5 只读事件世界与因果边界诊断（纯内存零落盘，不影响召回排序）',
});

export const ECHO_QUERY_POST_READ_ROUTES = Object.freeze(['/api/echo/evidence-review']);
export const ECHO_QUERY_ROUTES = Object.freeze([
  ...ECHO_QUERY_READ_ROUTES.map((r) => 'GET ' + r),
  ...ECHO_QUERY_POST_READ_ROUTES.map((r) => 'POST ' + r),
  ...Object.keys(ECHO_QUERY_WRITE_ROUTES),
]);

const ECHO_QUERY_PATH_SET = new Set([
  ...ECHO_QUERY_READ_ROUTES,
  ...ECHO_QUERY_POST_READ_ROUTES,
  ...Object.keys(ECHO_QUERY_WRITE_ROUTES).map((k) => k.replace(/^[A-Z]+\s+/, '')),
]);

let _defaultTracker = null;
const _fallbackDispatcherByTracker = new WeakMap();
const _fallbackBlindspotByKey = new Map();
let _fallbackLastHygieneScan = null;
const _httpEmbedderPromiseByKey = new Map();
const TOPOLOGY_CACHE_TTL_MS = 30_000;
const TOPOLOGY_CACHE_MAX_ENTRIES = 16;
const _topologyCache = new Map();

export function clearHttpEmbedderCache() {
  _httpEmbedderPromiseByKey.clear();
}

export function clearTopologyCache() {
  _topologyCache.clear();
}

function topologyCacheGet(key) {
  const hit = _topologyCache.get(key);
  if (!hit) return null;
  if (Date.now() - hit.at > TOPOLOGY_CACHE_TTL_MS) {
    _topologyCache.delete(key);
    return null;
  }
  return hit.payload;
}

function topologyCacheSet(key, payload) {
  if (_topologyCache.size >= TOPOLOGY_CACHE_MAX_ENTRIES) {
    const oldestKey = _topologyCache.keys().next().value;
    if (oldestKey !== undefined) _topologyCache.delete(oldestKey);
  }
  _topologyCache.set(key, { at: Date.now(), payload });
}

function getTracker(deps) {
  if (deps && deps.hmmDispatcher && deps.hmmDispatcher.tracker) return deps.hmmDispatcher.tracker;
  if (deps && deps.hmmTracker) return deps.hmmTracker;
  if (!_defaultTracker) _defaultTracker = createEchoGraphHmmTracker();
  return _defaultTracker;
}

function getDispatcher(deps, tracker) {
  if (deps && deps.hmmDispatcher) return deps.hmmDispatcher;
  const g = globalThis.__hmmActiveDispatcher;
  if (g && g.tracker === tracker) return g;
  return _fallbackDispatcherByTracker.get(tracker) || null;
}

function getOrCreateDispatcher(deps, tracker) {
  const existing = getDispatcher(deps, tracker);
  if (existing) return existing;
  const created = createHmmActiveDispatcher({
    tracker,
    sessionRouter: (deps && deps.sessionRouter) || globalThis.__sessionRouter || null,
    config: (deps && deps.config) || {},
  });
  _fallbackDispatcherByTracker.set(tracker, created);
  return created;
}

export function isEchoQueryPath(pathname) {
  return ECHO_QUERY_PATH_SET.has(String(pathname || ''));
}

function sendJson(res, code, obj, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体过大（上限 256KB）'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

function sanitizeErrorText(err) {
  const raw = String((err && err.message) || err || 'unknown error').slice(0, 260);
  // 屏蔽任何可能出现在底层报错里的本机盘符或用户目录路径
  return raw
    .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<db-path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<db-path>');
}

function resolveDbPaths(deps) {
  const d = deps || {};
  let metaDbPath = d.metaDbPath ? path.resolve(String(d.metaDbPath)) : null;
  if (!metaDbPath) {
    try { metaDbPath = resolveMetaDbPath(d.config || {}); } catch { metaDbPath = null; }
  }
  let graphDbPath = d.graphDbPath ? path.resolve(String(d.graphDbPath)) : null;
  if (!graphDbPath) {
    const envGraph = String(process.env.SOUL_ECHO_GRAPH || '').trim();
    if (envGraph) graphDbPath = path.resolve(envGraph);
    else if (metaDbPath) graphDbPath = path.join(path.dirname(metaDbPath), 'echo-graph.db');
  }
  return { metaDbPath, graphDbPath };
}

function openReadonlyMeta(deps, metaDbPath) {
  if (deps && deps.metaStore && !deps.metaStore.closed) {
    return { store: deps.metaStore, owned: false, error: null, code: null };
  }
  if (!metaDbPath || !fs.existsSync(metaDbPath)) {
    return { store: null, owned: false, code: 'ECHO_INDEX_MISSING', error: 'ECHO 索引库尚未建立（meta.sqlite 不存在）' };
  }
  try {
    const store = openMetaStore({ path: metaDbPath, mode: 'readonly' });
    return { store, owned: true, error: null, code: null };
  } catch (e) {
    return { store: null, owned: false, code: 'ECHO_DB_UNOPENABLE', error: sanitizeErrorText(e) };
  }
}

function openReadwriteMeta(deps, metaDbPath) {
  if (metaDbPath && fs.existsSync(metaDbPath)) {
    try {
      const store = openMetaStore({ path: metaDbPath, mode: 'readwrite' });
      return { store, owned: true, error: null, code: null };
    } catch (e) {
      return { store: null, owned: false, code: 'ECHO_DB_UNOPENABLE', error: sanitizeErrorText(e) };
    }
  }
  if (deps && deps.metaStore && !deps.metaStore.closed) {
    return { store: deps.metaStore, owned: false, error: null, code: null };
  }
  return { store: null, owned: false, code: 'ECHO_INDEX_MISSING', error: 'ECHO 索引库尚未建立（meta.sqlite 不存在）' };
}

function getFallbackBlindspotStore(deps, metaDbPath) {
  if (deps && deps.blindspotStore) return deps.blindspotStore;
  if (isReadonlyMode(deps)) {
    let st = _fallbackBlindspotByKey.get('__readonly_memory__');
    if (!st) {
      st = createBlindspotStore({ dataDir: null });
      _fallbackBlindspotByKey.set('__readonly_memory__', st);
    }
    return st;
  }
  const dataDir = (deps && deps.dataDir) || (deps && deps.config && deps.config.dataDir) || (metaDbPath ? path.dirname(metaDbPath) : null);
  const key = dataDir ? path.resolve(String(dataDir)) : '__memory__';
  let st = _fallbackBlindspotByKey.get(key);
  if (!st) {
    st = createBlindspotStore({ dataDir: dataDir || null });
    _fallbackBlindspotByKey.set(key, st);
  }
  return st;
}

function openGraphHandle(deps, graphDbPath, mode = 'readonly') {
  if (mode === 'readonly' && deps && deps.graphDb) {
    return { db: deps.graphDb, store: null, owned: false };
  }
  if (!graphDbPath || !fs.existsSync(graphDbPath)) {
    return { db: null, store: null, owned: false };
  }
  try {
    const store = openMetaStore({ path: graphDbPath, mode });
    return { db: store.db, store, owned: true };
  } catch {
    return { db: null, store: null, owned: false };
  }
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.readonly === 'boolean') return deps.readonly;
  return readonlyEnabled();
}

function checkAuth(req, res, url, deps, { requireAuth = false } = {}) {
  const authObj = deps && deps.auth;
  const verifier = authObj
    ? (typeof authObj.ok === 'function'
        ? (r, u) => authObj.ok(r, u)
        : (typeof authObj.check === 'function' ? (r, u) => authObj.check(r, u) : null))
    : null;
  if (!verifier) {
    if (!requireAuth && deps && deps.allowLocalUnauthenticatedReadOnly === true) {
      return true;
    }
    sendJson(res, 401, {
      ok: false,
      code: 'AUTH_VERIFIER_REQUIRED',
      error: 'ECHO 接口未配置有效鉴权校验器，已按 fail-closed 原则拒绝访问',
    });
    return false;
  }
  let ok = false;
  try {
    ok = Boolean(verifier(req, url));
  } catch {
    ok = false;
  }
  if (ok) return true;
  sendJson(res, 401, {
    ok: false,
    code: 'AUTH_REQUIRED',
    error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
  });
  return false;
}

function rejectMethod(res, allowedLabel) {
  sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 ' + allowedLabel });
  return true;
}

function rejectReadonly(res, errorMsg, extra = {}) {
  sendJson(res, 403, Object.assign({
    ok: false,
    status: 'rejected',
    reason: 'UNAVAILABLE',
    code: 'SOUL_READONLY',
    service: 'online',
    error: errorMsg,
  }, extra));
  return true;
}

async function readBodyOr400(req, res) {
  try {
    return { ok: true, body: await readJsonBody(req) };
  } catch (e) {
    sendJson(res, 400, { ok: false, code: 'INVALID_BODY', error: sanitizeErrorText(e) });
    return { ok: false, body: null };
  }
}

async function guardPost(req, res, url, deps, {
  method,
  readonlyMsg = null,
  readonlyExtra = null,
  echoKernel = null,
  requireKernel = false,
  parseBody = true,
} = {}) {
  if (method !== 'POST') { rejectMethod(res, 'POST'); return null; }
  if (!checkAuth(req, res, url, deps, { requireAuth: true })) return null;
  if (readonlyMsg && isReadonlyMode(deps)) {
    rejectReadonly(res, readonlyMsg, readonlyExtra || {});
    return null;
  }
  if (requireKernel && !echoKernel) {
    sendJson(res, 503, { ok: false, code: 'KERNEL_UNAVAILABLE', error: 'ECHO v3 神经总线未挂载' });
    return null;
  }
  if (!parseBody) return {};
  const parsed = await readBodyOr400(req, res);
  return parsed.ok ? parsed.body : null;
}

function resolveEmbedderManagerHelper(deps, echoKernel, metaDbPath) {
  if (deps && deps.embedderManager) return deps.embedderManager;
  if (echoKernel && echoKernel.embedderManager) return echoKernel.embedderManager;
  if (globalThis.__echoEmbedderManager) return globalThis.__echoEmbedderManager;
  const resolvedDataDir = (deps && deps.dataDir)
    || (deps && deps.config && deps.config.dataDir)
    || (metaDbPath ? path.dirname(metaDbPath) : '.');
  const resolvedModelsRoot = (deps && deps.modelsRoot)
    || (deps && deps.config && deps.config.memory && deps.config.memory.modelsRoot)
    || null;
  return getDefaultEmbedderManager(resolvedDataDir, {
    modelsRoot: resolvedModelsRoot,
    resolveDbPath: () => metaDbPath,
  });
}

async function resolveHybridLocalEmbedder(db, echoKernel, deps, metaDbPath) {
  if (deps && deps.embedder) return deps.embedder;
  if (!db) return null;
  const isValidEmbedder = (e) => Boolean(e && (typeof e.embedQueries === 'function' || typeof e.embed === 'function'));
  if (echoKernel && typeof echoKernel.getActiveEmbedder === 'function') {
    try {
      const active = await echoKernel.getActiveEmbedder(db);
      if (isValidEmbedder(active)) return active;
    } catch {}
  }
  try {
    const mgr = resolveEmbedderManagerHelper(deps, echoKernel, metaDbPath);
    if (!mgr || typeof mgr.getEffectiveSearchTier !== 'function') return null;
    const effectiveTier = mgr.getEffectiveSearchTier(db);
    const spec=mgr.getSearchOptions?.(effectiveTier) || {};
    const hasVecs = effectiveTier === 'qwen3-0.6b' || effectiveTier === 'echo-qwen3-elastic'
      ? true
      : hasWindowVectorsForTier(db, effectiveTier, spec);
    if (!hasVecs) return null;
    const inst = typeof mgr.inspectTier === 'function' ? mgr.inspectTier(effectiveTier,spec) : null;
    if (inst && !inst.installed && !(deps && typeof deps.embedderFactory === 'function')) return null;

    if (deps && typeof deps.embedderFactory === 'function') {
      const created = await deps.embedderFactory(effectiveTier, { dataDir: mgr.dataDir, modelsRoot: mgr.modelsRoot, ...spec });
      return isValidEmbedder(created) ? created : null;
    }
    const cacheKey = JSON.stringify([effectiveTier,mgr.dataDir,mgr.modelsRoot,spec.subtier,spec.dimension]);
    let promise = _httpEmbedderPromiseByKey.get(cacheKey);
    if (!promise) {
      promise = Promise.resolve().then(() => createEchoEmbedder({
        tier: effectiveTier,
        ...spec,
        dataDir: mgr.dataDir,
        modelsRoot: mgr.modelsRoot,
      }));
      _httpEmbedderPromiseByKey.set(cacheKey, promise);
      promise.catch(() => {
        if (_httpEmbedderPromiseByKey.get(cacheKey) === promise) {
          _httpEmbedderPromiseByKey.delete(cacheKey);
        }
      });
    }
    const loaded = await promise;
    return isValidEmbedder(loaded) ? loaded : null;
  } catch {
    return null;
  }
}

async function withMetaFallback(deps, metaDbPath, mode, res, t0, failCode, fn) {
  const opened = mode === 'readwrite' ? openReadwriteMeta(deps, metaDbPath) : openReadonlyMeta(deps, metaDbPath);
  if (!opened.store) {
    sendJson(res, 503, { ok: false, code: opened.code || 'ECHO_INDEX_MISSING', error: opened.error || 'ECHO 索引库不可用', ms: Date.now() - t0 });
    return true;
  }
  try {
    const result = await fn(opened.store.db);
    sendJson(res, 200, Object.assign({}, result, { ms: Date.now() - t0 }));
    return true;
  } catch (e) {
    const status = e && e.code === 'INVALID_INPUT' ? 400 : 500;
    sendJson(res, status, { ok: false, code: (e && e.code) || failCode, error: sanitizeErrorText(e), ms: Date.now() - t0 });
    return true;
  } finally {
    if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
  }
}

export function clampInt(raw, fallback, min, max) {
  if (raw === null || raw === undefined || String(raw).trim() === '') return fallback;
  const n = Number(raw);
  if (!Number.isFinite(n)) return fallback;
  if (min >= 1 && n <= 0) return fallback;
  return Math.max(min, Math.min(max, Math.floor(n)));
}

function parseBoolParam(raw) {
  const s = String(raw == null ? '' : raw).trim().toLowerCase();
  return s === '1' || s === 'true' || s === 'yes' || s === 'on';
}

function safeSourceSummary(src) {
  if (!src || typeof src !== 'object') return null;
  return {
    echoSourceId: src.echoSourceId || null,
    sourceVersion: src.sourceVersion || null,
    namespace: src.namespace || null,
    generation: src.generation != null ? Number(src.generation) : null,
    state: src.state || null,
  };
}

function hydrateGraphSnippets(metaDb, results, maxChars = 240) {
  if (!metaDb || typeof metaDb.prepare !== 'function' || !Array.isArray(results) || results.length === 0) return results;
  const wordsBySid = new Map();
  const sumsBySid = new Map();
  const moRowIds = new Set();
  for (const r of results) {
    const sid = r.echoSourceId;
    const nid = String(r.nodeId || '');
    if (!sid || !nid) continue;
    if (nid.startsWith('mo:')) {
      const rowId = Number(nid.slice(3));
      if (Number.isInteger(rowId) && rowId > 0) moRowIds.add(rowId);
    } else if (nid.startsWith('w:')) {
      const ord = Number(nid.slice(2));
      if (Number.isInteger(ord) && ord >= 0) {
        if (!wordsBySid.has(sid)) wordsBySid.set(sid, new Set());
        wordsBySid.get(sid).add(ord);
      }
    } else if (nid.startsWith('s:')) {
      const cmpId = nid.slice(2);
      if (cmpId) {
        if (!sumsBySid.has(sid)) sumsBySid.set(sid, new Set());
        sumsBySid.get(sid).add(cmpId);
      }
    }
  }

  const snippetMap = new Map();
  if (moRowIds.size > 0) {
    const arr = Array.from(moRowIds);
    const ph = arr.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare('SELECT row_id, type, text FROM mo_ledger WHERE row_id IN (' + ph + ')');
      for (const row of stmt.all.apply(stmt, arr)) {
        const prefix = row.type ? '[' + String(row.type) + '] ' : '';
        const txt = (prefix + String(row.text || '')).trim();
        snippetMap.set(MO_GRAPH_SID + '\u0000mo:' + Number(row.row_id), txt.length > maxChars ? txt.slice(0, maxChars) + '…' : txt);
      }
    } catch {}
  }
  for (const [sid, ordSet] of wordsBySid) {
    const ords = Array.from(ordSet);
    const ph = ords.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare(
        'SELECT word_ord, text FROM echo_words WHERE echo_source_id = ? AND word_ord IN (' + ph + ')'
      );
      for (const row of stmt.all.apply(stmt, [sid].concat(ords))) {
        const txt = String(row.text || '').trim();
        snippetMap.set(sid + '\u0000w:' + Number(row.word_ord), txt.length > maxChars ? txt.slice(0, maxChars) + '…' : txt);
      }
    } catch {}
  }
  for (const [sid, cmpSet] of sumsBySid) {
    const cmps = Array.from(cmpSet);
    const ph = cmps.map(() => '?').join(',');
    try {
      const stmt = metaDb.prepare(
        'SELECT cmp_id, summary FROM echo_summaries WHERE echo_source_id = ? AND cmp_id IN (' + ph + ')'
      );
      for (const row of stmt.all.apply(stmt, [sid].concat(cmps))) {
        const txt = String(row.summary || '').trim();
        snippetMap.set(sid + '\u0000s:' + String(row.cmp_id), txt.length > maxChars ? txt.slice(0, maxChars) + '…' : txt);
      }
    } catch {}
  }

  return results.map((r) => {
    const snip = snippetMap.get(r.echoSourceId + '\u0000' + r.nodeId);
    return snip !== undefined ? Object.assign({}, r, { snippet: snip }) : Object.assign({}, r, { snippet: null });
  });
}

function readWordNeighbors(metaDb, echoSourceId, namespace, session, seq, radius) {
  if (!metaDb || !radius || radius <= 0) return { before: [], after: [] };
  const mapRow = (r) => {
    const txt = String(r.text || '');
    return {
      ptr: (namespace || 'log') + ':' + String(r.session) + '#seq=' + Number(r.seq),
      wordOrd: Number(r.word_ord),
      seq: Number(r.seq),
      t: r.t,
      role: r.role,
      kind: r.kind,
      snippet: txt.length > DEFAULT_SNIPPET_CHARS ? txt.slice(0, DEFAULT_SNIPPET_CHARS) + '…' : txt,
    };
  };
  try {
    const beforeRows = metaDb.prepare(
      'SELECT word_ord, session, seq, t, role, kind, text FROM echo_words' +
      ' WHERE echo_source_id = ? AND session = ? AND seq < ?' +
      ' ORDER BY seq DESC LIMIT ?'
    ).all(echoSourceId, session, seq, radius).reverse();
    const afterRows = metaDb.prepare(
      'SELECT word_ord, session, seq, t, role, kind, text FROM echo_words' +
      ' WHERE echo_source_id = ? AND session = ? AND seq > ?' +
      ' ORDER BY seq ASC LIMIT ?'
    ).all(echoSourceId, session, seq, radius);
    return {
      before: beforeRows.map(mapRow),
      after: afterRows.map(mapRow),
    };
  } catch {
    return { before: [], after: [] };
  }
}

import { pulseReply, buildPulseAtlasProjection } from '../memory/echo-pulse-review.mjs';
import { resolveDurabilityOverlay } from '../memory/echo-durability-handles.mjs';
import { ledgerSupersededSql } from '../db/ledger-validity.mjs';
import { reviewEvidenceWindow } from '../memory/echo-scoped-review.mjs';
import { reviewColdOrigins } from '../memory/echo-cold-review.mjs';

function readColdSnapshot(store,options){
  store.db.exec('BEGIN');
  try {return reviewColdOrigins(store,options);}
  finally {store.db.exec('ROLLBACK');}
}

export async function handleEchoQueryHttp(req, res, deps = {}) {
  let url;
  try { url = new URL(req.url, 'http://localhost'); } catch { return false; }
  const p = url.pathname;
  if (!ECHO_QUERY_PATH_SET.has(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isGetOrHead = method === 'GET' || isHead;
  const t0 = Date.now();
  const tracker = getTracker(deps);
  const { metaDbPath, graphDbPath } = resolveDbPaths(deps);
  const echoKernel = (deps && deps.echoKernel) || globalThis.__echoKernel || null;

  // ── 1. GET /api/echo/search ──────────────────────────────────────────────
  if (p === '/api/echo/search') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    const q = String(url.searchParams.get('q') || '').trim();
    if (!q) {
      sendJson(res, 400, { ok: false, engine: 'echo-fts', code: 'INVALID_INPUT', error: '缺少检索关键词参数 q', results: [], ms: Date.now() - t0 }, isHead);
      return true;
    }
    const rawSurface = String(url.searchParams.get('surface') || 'both').trim().toLowerCase();
    const surfaceMap = { both: 'all', all: 'all', words: 'words', summaries: 'summaries' };
    if (!surfaceMap[rawSurface]) {
      sendJson(res, 400, { ok: false, engine: 'echo-fts', code: 'INVALID_INPUT', error: "surface 仅支持 both | words | summaries", results: [], ms: Date.now() - t0 }, isHead);
      return true;
    }
    const surfaceForStore = surfaceMap[rawSurface];
    const surfaceLabel = surfaceForStore === 'all' ? 'both' : surfaceForStore;
    const limit = clampInt(url.searchParams.get('limit'), 20, 1, 100);
    const includeNonDialogue = parseBoolParam(url.searchParams.get('includeNonDialogue'));
    const echoSourceId = String(url.searchParams.get('echoSourceId') || '').trim() || undefined;
    const since = String(url.searchParams.get('since') || '').trim() || undefined;
    const until = String(url.searchParams.get('until') || '').trim() || undefined;

    // 统一走常驻 FTS Worker 池（queryFtsInWorker）：零冷启、默认 10s 墙钟超时熔断（支持 ?timeoutMs= 最大 30s）、主线程 0ms 阻塞
    const useWorker = !(deps && deps.metaStore && !deps.metaStore.closed)
      && metaDbPath
      && fs.existsSync(metaDbPath);

    if (useWorker) {
      const effectiveTimeoutMs = resolveFtsSearchTimeoutMs(url, deps);
      const runFtsWorker = (deps && typeof deps.queryFtsInWorker === 'function')
        ? deps.queryFtsInWorker
        : queryFtsInWorker;
      const wr = await runFtsWorker({
        dbPath: metaDbPath,
        q,
        surface: surfaceLabel,
        limit,
        includeNonDialogue,
        echoSourceId: echoSourceId || null,
        since: since || null,
        until: until || null,
        timeoutMs: effectiveTimeoutMs,
      });
      const items = Array.isArray(wr?.results) ? wr.results : (Array.isArray(wr?.items) ? wr.items : []);
      const timedOut = Boolean(wr?.timedOut || wr?.timeout);
      if (timedOut && items.length === 0) {
        sendJson(res, 503, {
          ok: false, engine:'echo-fts', workerOffloaded:true, degraded:true,
          code:'ECHO_SEARCH_TIMEOUT', timeout:true, timedOut:true, exhausted:false,
          matchCountComplete:false, results:[], ms:Date.now()-t0,
          counts:{total:0,words:0,summaries:0,candidates:Number(wr?.candidateCount)||0,scanned:Number(wr?.scanned)||0},
          error:'检索超时，未能确认是否存在匹配项。请缩小检索范围或稍后再试。',
        }, isHead);
        return true;
      }
      if (wr && wr.ok) {
        sendJson(res, 200, {
          ok: true,
          engine: 'echo-fts',
          query: wr.query,
          surface: surfaceLabel,
          scanPath: wr.scanPath,
          matchMode: wr.matchMode,
          exhausted: Boolean(wr.exhausted),
          timedOut,
          matchCountComplete: wr.matchCountComplete !== undefined ? Boolean(wr.matchCountComplete) : (!timedOut && Boolean(wr.exhausted)),
          fallback: wr.fallback || {
            used: false,
            from: 'strict_and',
            to: null,
            reason: timedOut ? 'timeout' : null,
            matchedCount: items.length,
            complete: !timedOut,
          },
          aligned: Boolean(wr.aligned),
          perSurface:wr.perSurface,
          filters:wr.filters,
          counts: wr.counts || {
            total: items.length,
            words: 0,
            summaries: 0,
            candidates: Number(wr.candidateCount || 0),
            scanned: Number(wr.scanned || 0),
          },
          results: items,
          workerOffloaded: true,
          ms: Date.now() - t0,
        }, isHead);
        return true;
      }
      const code = (wr && wr.code) || 'ECHO_SEARCH_FAILED';
      const status = code === 'INVALID_INPUT'
        ? 400
        : (code === 'ECHO_SOURCE_NOT_FOUND' ? 404 : 503);
      const hint = wr && (wr.timeout || wr.timedOut)
        ? '单字或极宽泛扫描在十余 GB 超大库中耗时较长，建议输入 2 字及以上关键词或切换「ECHO 图记忆联想」'
        : (code === 'ECHO_INDEX_STALE'
          ? 'ECHO 派生索引与 FTS 计数未对齐，已拒绝返回不完整结果（请重新同步或修复索引）'
          : '请检查查询参数或索引状态');
      sendJson(res, status, {
        ok: false,
        engine: 'echo-fts',
        degraded: status === 503,
        timeout: Boolean(wr && (wr.timeout || wr.timedOut)),
        timedOut: Boolean(wr && (wr.timeout || wr.timedOut)),
        code,
        error: sanitizeErrorText((wr && wr.error) || 'ECHO 检索失败'),
        hint,
        results: [],
        counts: { total: 0, words: 0, summaries: 0, candidates: 0, scanned: 0 },
        workerOffloaded: true,
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    const opened = openReadonlyMeta(deps, metaDbPath);
    if (!opened.store) {
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-fts',
        degraded: true,
        code: opened.code || 'ECHO_INDEX_MISSING',
        error: opened.error || 'ECHO 索引库不可用',
        hint: '请先运行索引同步或导入 ECHO 派生索引（本接口不会用 frame_fts 帧库冒充 ECHO 统一库）',
        results: [],
        counts: { total: 0, words: 0, summaries: 0, candidates: 0, scanned: 0 },
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    try {
      const r = opened.store.echoSearch(q, {
        surface: surfaceForStore,
        limit,
        includeNonDialogue,
        echoSourceId,
        since,
        until,
      });
      const results = (r.results || []).map((h) => {
        const raw = String(h.rawText || h.snippet || '');
        const snippet = raw.length > DEFAULT_SNIPPET_CHARS ? raw.slice(0, DEFAULT_SNIPPET_CHARS) + '…' : raw;
        return {
          surface: h.surface,
          ptr: h.ptr,
          echoSourceId: h.echoSourceId,
          namespace: h.namespace,
          session: h.session,
          seq: h.seq !== undefined ? h.seq : null,
          wordOrd: h.wordOrd !== undefined ? h.wordOrd : null,
          cmpId: h.cmpId !== undefined ? h.cmpId : null,
          t: h.t,
          role: h.role !== undefined ? h.role : null,
          kind: h.kind !== undefined ? h.kind : null,
          status: h.status !== undefined ? h.status : null,
          truncated: Boolean(h.truncated),
          snippet,
          score: h.score,
          matchMode: h.matchMode,
        };
      });
      const wordsHits = r.surfaces && r.surfaces.words ? r.surfaces.words.results.length : 0;
      const summariesHits = r.surfaces && r.surfaces.summaries ? r.surfaces.summaries.results.length : 0;
      sendJson(res, 200, {
        ok: true,
        engine: 'echo-fts',
        query: r.query,
        surface: surfaceLabel,
        scanPath: r.scanPath,
        matchMode: r.matchMode,
        exhausted: r.exhausted,
        timedOut: false,
        matchCountComplete: Boolean(r.exhausted),
        fallback: {
          used: false,
          from: 'strict_and',
          to: null,
          reason: null,
          matchedCount: results.length,
          complete: Boolean(r.exhausted),
        },
        aligned: Boolean(r.index && r.index.aligned),
        counts: {
          total: results.length,
          words: wordsHits,
          summaries: summariesHits,
          candidates: r.candidates,
          scanned: r.scanned,
          batches: r.batches,
        },
        results,
        ms: Date.now() - t0,
      }, isHead);
      return true;
    } catch (e) {
      const code = (e && typeof e.code === 'string' && e.code) || 'ECHO_SEARCH_FAILED';
      const status = code === 'INVALID_INPUT'
        ? 400
        : (code === 'ECHO_SOURCE_NOT_FOUND' ? 404 : 503);
      const hint = code === 'ECHO_INDEX_STALE'
        ? 'ECHO 派生索引与 FTS 计数未对齐，已拒绝返回不完整结果（请重新同步或修复索引）'
        : (code === 'ECHO_INDEX_MISSING' || code === 'MIGRATION_REQUIRED'
          ? '当前库尚未建立 v9+ ECHO 派生索引表（本接口不会退回 frame_fts 冒充）'
          : '请检查查询参数或索引状态');
      sendJson(res, status, {
        ok: false,
        engine: 'echo-fts',
        degraded: status === 503,
        code,
        error: sanitizeErrorText(e),
        hint,
        results: [],
        counts: { total: 0, words: 0, summaries: 0, candidates: 0, scanned: 0 },
        ms: Date.now() - t0,
      }, isHead);
      return true;
    } finally {
      if (opened.owned) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 1b. GET /api/echo/hybrid-search（ECHO P0 三路动态 RRF + CRAG 三态门控 + 双时态《墨》）
  if (p === '/api/echo/hybrid-search') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    if (!checkAuth(req, res, url, deps)) return true;

    const q = String(url.searchParams.get('q') || url.searchParams.get('query') || '').trim();
    if (!q) {
      sendJson(res, 400, {
        ok: false,
        engine: 'echo-hybrid-p0',
        code: 'INVALID_INPUT',
        error: '缺少检索关键词参数 q',
        verdict: 'abstain',
        abstained: true,
        results: [],
        items: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    const limit = clampInt(url.searchParams.get('limit'), 10, 1, 50);
    const echoSourceId = String(url.searchParams.get('echoSourceId') || '').trim() || undefined;
    const since = String(url.searchParams.get('since') || '').trim() || undefined;
    const until = String(url.searchParams.get('until') || '').trim() || undefined;
    const includeNonDialogue = parseBoolParam(url.searchParams.get('includeNonDialogue'));
    const includeInjected = parseBoolParam(url.searchParams.get('includeInjected'));
    const includeTranscripts = parseBoolParam(url.searchParams.get('includeTranscripts'));
    const includeQuarantined = parseBoolParam(url.searchParams.get('includeQuarantined'));
    const excludeSuperseded = parseBoolParam(url.searchParams.get('excludeSuperseded'));
    const queryContext = String(url.searchParams.get('context') || '').trim() || undefined;
    const rawEnableVec = url.searchParams.get('enableVector');
    const evidenceRoute=String(url.searchParams.get('evidenceRoute') || process.env.AGENT_SOUL_ECHO_ROUTE || 'adaptive').trim().toLowerCase();
    if (!ECHO_ROUTES.includes(evidenceRoute)) {
      sendJson(res,400,{ok:false,code:'INVALID_INPUT',error:'不支持的证据检索方式'},isHead);
      return true;
    }
    const enableVector = evidenceRoute!=='lexical' && (rawEnableVec === null || !['0','false','no','off'].includes(String(rawEnableVec).trim().toLowerCase()));

    const opened = openReadonlyMeta(deps, metaDbPath);
    if (!opened.store) {
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-hybrid-p0',
        degraded: true,
        code: opened.code || 'ECHO_INDEX_MISSING',
        error: opened.error || 'ECHO 索引库不可用',
        verdict: 'abstain',
        abstained: true,
        results: [],
        items: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    if (activeHybridHttpWorkers >= MAX_HYBRID_HTTP_WORKERS) {
      if (opened.owned) { try { opened.store.close(); } catch {} }
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-hybrid-p0',
        degraded: true,
        code: 'ECHO_QUERY_BUSY',
        error: 'ECHO query worker capacity reached',
        verdict: 'abstain',
        abstained: true,
        results: [],
        items: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    activeHybridHttpWorkers += 1;
    try {
      const hasExplicitViewer = Boolean(deps && Object.prototype.hasOwnProperty.call(deps, 'viewer') && deps.viewer !== undefined);
      const vectorSearchFn = deps && typeof deps.vectorSearchFn === 'function' ? deps.vectorSearchFn : undefined;
      const resolvedEmbedder = (enableVector && !vectorSearchFn)
        ? await resolveHybridLocalEmbedder(opened.store.db, echoKernel, deps, metaDbPath)
        : (deps && deps.embedder ? deps.embedder : undefined);
      const hybridRes = await echoHybridSearch(opened.store.db, q, {
        limit,
        echoSourceId,
        since,
        until,
        includeNonDialogue,
        includeInjected,
        includeTranscripts,
        includeQuarantined,
        excludeSuperseded,
        context: queryContext,
        enableVector, evidenceRoute,
        ...(!enableVector ? {preferMetaOnly:true} : {}),
        vectorSearchFn,
        embedder: resolvedEmbedder || undefined,
        rerankerFn: deps && typeof deps.rerankerFn === 'function' ? deps.rerankerFn : undefined,
        offload: !(deps && (typeof deps.vectorSearchFn === 'function'
          || typeof deps.rerankerFn === 'function' || deps.embedder
          || (deps.metaStore && !deps.metaStore.closed))),
        timeoutMs: ECHO_WORKER_TIMEOUT_MS,
        ...(hasExplicitViewer ? { viewer: deps.viewer } : {}),
      });
      sendJson(res, 200, Object.assign({}, hybridRes, { ms: Date.now() - t0 }), isHead);
      return true;
    } catch (e) {
      const code = (e && typeof e.code === 'string' && e.code) || 'ECHO_HYBRID_SEARCH_FAILED';
      const status = code === 'INVALID_INPUT' ? 400 : 503;
      sendJson(res, status, {
        ok: false,
        engine: 'echo-hybrid-p0',
        degraded: status === 503,
        code,
        error: sanitizeErrorText(e),
        verdict: 'abstain',
        abstained: true,
        results: [],
        items: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    } finally {
      activeHybridHttpWorkers = Math.max(0, activeHybridHttpWorkers - 1);
      if (opened.owned) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 2. GET /api/echo/graph ───────────────────────────────────────────────
  if (p === '/api/echo/graph') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    const q = String(url.searchParams.get('q') || '').trim();
    if (!q) {
      sendJson(res, 400, { ok: false, engine: 'echo-graph', code: 'INVALID_INPUT', error: '缺少图检索关键词参数 q', results: [], ms: Date.now() - t0 }, isHead);
      return true;
    }
    const limit = clampInt(url.searchParams.get('limit'), 10, 1, 50);
    const hmmSession = String(url.searchParams.get('session') || '').trim() || null;
    const echoSourceId = String(url.searchParams.get('echoSourceId') || '').trim() || undefined;
    const echoSession = String(url.searchParams.get('echoSession') || '').trim() || undefined;
    const rawHalfLife = url.searchParams.get('halfLifeDays');
    const halfLifeDays = rawHalfLife !== null && rawHalfLife.trim() !== ''
      ? clampInt(rawHalfLife, 180, 1, 3650)
      : undefined;

    const opened = openReadonlyMeta(deps, metaDbPath);
    if (!opened.store) {
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-graph',
        degraded: true,
        code: opened.code || 'ECHO_INDEX_MISSING',
        error: opened.error || 'ECHO 索引库不可用',
        graphReady: false,
        graphNodes: 0,
        results: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    const graph = openGraphHandle(deps, graphDbPath, 'readonly');
    try {
      const health = graph.db ? inspectGraphHealth(graph.db) : { schemaReady: false, ready: false, nodes: 0 };
      const ewMap = hmmSession ? tracker.getEphemeralWeightsMap(hmmSession) : null;
      const useEw = ewMap && ewMap.size > 0 ? ewMap : undefined;
      const r = echoGraphSearch(opened.store.db, health.schemaReady ? graph.db : null, q, {
        limit,
        echoSourceId,
        echoSession,
        halfLifeDays,
        ephemeralWeights: useEw,
        useLegacyImplicitFitness: parseBoolParam(url.searchParams.get('useLegacyImplicitFitness')),
      });

      if (!r.ok) {
        sendJson(res, r.code === 'ECHO_GRAPH_BAD_QUERY' ? 400 : 503, {
          ok: false,
          engine: 'echo-graph',
          degraded: r.code !== 'ECHO_GRAPH_BAD_QUERY',
          code: r.code || 'ECHO_GRAPH_FAILED',
          error: sanitizeErrorText(r.error || '图记忆检索失败'),
          graphReady: health.ready,
          graphNodes: health.nodes,
          results: [],
          ms: Date.now() - t0,
        }, isHead);
        return true;
      }

      const hydrated = hydrateGraphSnippets(opened.store.db, r.results || [], 240);
      sendJson(res, 200, {
        ok: true,
        engine: 'echo-graph',
        query: q,
        session: hmmSession,
        hmmActiveNodes: ewMap ? ewMap.size : 0,
        graphReady: health.ready,
        graphNodes: health.nodes,
        seed: r.seed,
        expanded: r.expanded,
        candidates: r.candidates || 0,
        weights: r.weights,
        results: hydrated,
        timings: r.timings || {},
        ms: Date.now() - t0,
      }, isHead);
      return true;
    } finally {
      if (graph.owned && graph.store) { try { graph.store.close(); } catch {} }
      if (opened.owned) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 3. GET /api/echo/open ────────────────────────────────────────────────
  if (p === '/api/echo/open') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    const ptr = String(url.searchParams.get('ptr') || '').trim();
    if (!ptr) {
      sendJson(res, 400, { ok: false, engine: 'echo-open', code: 'ECHO_PTR_MALFORMED', error: '缺少门牌参数 ptr', ms: Date.now() - t0 }, isHead);
      return true;
    }
    const echoSourceId = String(url.searchParams.get('echoSourceId') || '').trim() || null;
    const contextRadius = clampInt(url.searchParams.get('context'), 3, 0, 10);
    const wantAck = parseBoolParam(url.searchParams.get('ack'));

    const v4Parsed = parseV4LogFallbackPtr(ptr);
    if (v4Parsed && v4Parsed.malformed) {
      sendJson(res, 400, {
        ok: false,
        engine: 'echo-open',
        code: 'ECHO_PTR_MALFORMED',
        error: '非法 v4log 门牌格式（' + v4Parsed.reason + '）',
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    const fallbackOpts = {
      sessionsDir: (deps && deps.sessionsDir) || (deps && deps.store && deps.store.root) || null,
      dataDir: (deps && deps.dataDir) || (deps && deps.config && deps.config.dataDir) || (metaDbPath ? path.dirname(metaDbPath) : null),
      sessionStore: (deps && deps.store) || null,
      echoSourceId,
      contextRadius,
    };

    const respondV4Fallback = (fb) => {
      if (!fb) return false;
      const hasExplicitViewer = Boolean(deps && Object.prototype.hasOwnProperty.call(deps, 'viewer') && deps.viewer !== undefined);
      let wordObj = Object.assign({}, fb.word);
      let ctxObj = fb.context && typeof fb.context === 'object'
        ? {
            before: Array.isArray(fb.context.before) ? fb.context.before.map((x) => Object.assign({}, x)) : [],
            after: Array.isArray(fb.context.after) ? fb.context.after.map((x) => Object.assign({}, x)) : [],
          }
        : { before: [], after: [] };

      if (hasExplicitViewer) {
        const viewer = resolveViewerOrDefault(deps.viewer);
        const policyRec = typeof deps.recordAudienceResolver === 'function'
          ? deps.recordAudienceResolver(wordObj, 'word')
          : inferAudienceFromStorageRow(wordObj);
        if (!allowed(policyRec, viewer)) {
          sendJson(res, 403, {
            ok: false,
            engine: 'echo-open',
            code: 'ECHO_ACCESS_DENIED',
            error: '当前访问者无权打开该 v4log 门牌',
            ms: Date.now() - t0,
          }, isHead);
          return true;
        }
        if (!isPrivilegedViewer(viewer)) {
          if (wordObj.text != null) wordObj.text = redactForViewer(wordObj.text, viewer);
          ctxObj.before = ctxObj.before.map((b) => Object.assign({}, b, b.snippet != null ? { snippet: redactForViewer(b.snippet, viewer) } : {}));
          ctxObj.after = ctxObj.after.map((a) => Object.assign({}, a, a.snippet != null ? { snippet: redactForViewer(a.snippet, viewer) } : {}));
        }
      }

      sendJson(res, 200, {
        ok: true,
        engine: 'echo-open',
        kind: 'word',
        ptr: fb.ptr,
        namespace: 'v4log',
        fallback: fb.fallback,
        source: safeSourceSummary(fb.source),
        word: wordObj,
        context: ctxObj,
        ms: Date.now() - t0,
      }, isHead);
      return true;
    };

    const opened = openReadonlyMeta(deps, metaDbPath);
    if (!opened.store) {
      if (v4Parsed && v4Parsed.ok) {
        const fb = resolveV4LogFallback(null, ptr, fallbackOpts);
        if (respondV4Fallback(fb)) return true;
      }
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-open',
        degraded: true,
        code: opened.code || 'ECHO_INDEX_MISSING',
        error: opened.error || 'ECHO 索引库不可用',
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }

    try {
      const lookupPtr = (v4Parsed && v4Parsed.ok && v4Parsed.shorthand) ? v4Parsed.canonicalPtr : ptr;
      const r = opened.store.echoOpen(lookupPtr, fallbackOpts);
      if (r && r.fallback && respondV4Fallback(r)) return true;
      const payload = {
        ok: true,
        engine: 'echo-open',
        kind: r.kind,
        ptr: r.ptr,
        ...(r.fallback !== undefined ? { fallback: r.fallback } : {}),
        source: safeSourceSummary(r.source),
        ms: 0,
      };
      const sidForAck = r.source ? r.source.echoSourceId : null;

      if (r.kind === 'word') {
        payload.namespace = r.namespace;
        payload.word = r.word;
        payload.context = readWordNeighbors(opened.store.db, sidForAck, r.namespace, r.word.session, r.word.seq, contextRadius);
      } else {
        const cleanSummary = Object.assign({}, r.summary);
        delete cleanSummary.fullJson;
        payload.summary = cleanSummary;
        payload.srcSeqs = r.srcSeqs;
        payload.opensFrame = false;
      }

      // GET always remains read-only, including legacy links with ack=1.
      if (wantAck && !isHead) {
        payload.acknowledged = false;
        payload.diagnosticOnly = true;
        payload.ackSkipped = 'human-confirmation-required';
      }

      payload.ms = Date.now() - t0;
      sendJson(res, 200, payload, isHead);
      return true;
    } catch (e) {
      const code = (e && typeof e.code === 'string' && e.code) || 'ECHO_OPEN_FAILED';
      if ((code === 'ECHO_PTR_NOT_FOUND' || code === 'ECHO_INDEX_MISSING') && v4Parsed && v4Parsed.ok) {
        const fb = resolveV4LogFallback(opened.store.db, ptr, fallbackOpts);
        if (respondV4Fallback(fb)) return true;
      }
      const status = (code === 'ECHO_PTR_MALFORMED' || code === 'ECHO_PTR_UNKNOWN_NAMESPACE' || code === 'INVALID_INPUT')
        ? 400
        : (code === 'ECHO_PTR_NOT_FOUND'
          ? 404
          : (code === 'ECHO_PTR_AMBIGUOUS' || code === 'ECHO_PTR_SOURCE_MISMATCH' ? 409 : 503));
      const out = {
        ok: false,
        engine: 'echo-open',
        code,
        error: sanitizeErrorText(e),
        ms: Date.now() - t0,
      };
      if (e && e.details && Array.isArray(e.details.candidates)) {
        out.candidates = e.details.candidates.map((c) => safeSourceSummary(c));
        if (Array.isArray(e.details.candidateIds)) out.candidateIds = e.details.candidateIds.slice();
      }
      sendJson(res, status, out, isHead);
      return true;
    } finally {
      if (opened.owned) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 4. GET /api/echo/hmm/state ───────────────────────────────────────────
  if (p === '/api/echo/hmm/state') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    if (!checkAuth(req, res, url, deps)) return true;
    const dispatcher = getDispatcher(deps, tracker);
    const session = String(url.searchParams.get('session') || '').trim();
    if (session) {
      const statePayload = dispatcher && typeof dispatcher.getWindowState === 'function'
        ? dispatcher.getWindowState(session)
        : tracker.getSessionState(session);
      sendJson(res, 200, {
        ok: true,
        engine: 'echo-graph-hmm',
        ...statePayload,
        config: tracker.config,
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }
    const listPayload = dispatcher && typeof dispatcher.listWindows === 'function'
      ? dispatcher.listWindows()
      : tracker.listSessions();
    sendJson(res, 200, {
      engine: 'echo-graph-hmm',
      ...listPayload,
      config: tracker.config,
      ms: Date.now() - t0,
    }, isHead);
    return true;
  }

  // ── 5. POST /api/echo/hmm/observe ────────────────────────────────────────
  if (p === '/api/echo/hmm/observe') {
    const body = await guardPost(req, res, url, deps, { method });
    if (!body) return true;

    const sessionId = String(body.sessionId || url.searchParams.get('session') || '').trim() || 'default';
    const text = String(body.text || '').trim();
    if (!text) {
      sendJson(res, 400, { ok: false, code: 'INVALID_INPUT', error: 'text 不能为空' });
      return true;
    }
    const echoSourceId = body.echoSourceId ? String(body.echoSourceId).trim() : null;
    const nowMs = body.nowMs !== undefined && Number.isFinite(Number(body.nowMs)) ? Number(body.nowMs) : Date.now();
    const milestone = body.milestone === true;
    const host = body.host ? String(body.host).trim() : null;
    const workspace = body.workspace ? String(body.workspace).trim() : null;
    const projectId = body.projectId ? String(body.projectId).trim() : null;
    const workspaceId = body.workspaceId ? String(body.workspaceId).trim() : null;
    const deliver = body.deliver !== undefined ? Boolean(body.deliver) : undefined;
    const autoHeal = body.autoHeal !== undefined ? Boolean(body.autoHeal) : true;
    const forceDeliver = body.forceDeliver === true;
    const extractCandidate = body.extractCandidate === true;
    const candidateType = body.candidateType ? String(body.candidateType).trim() : null;
    const candidateText = body.candidateText ? String(body.candidateText).trim() : null;
    const candidateRef = body.candidateRef ? String(body.candidateRef).trim() : null;
    const candidateFeel = body.candidateFeel !== undefined ? body.candidateFeel : null;

    if (deliver === true && isReadonlyMode(deps)) {
      return rejectReadonly(res, '只读模式下禁止向外部宿主会话触发真实投递', { engine: 'echo-graph-hmm' });
    }

    let dispatcher = getDispatcher(deps, tracker);
    if (!dispatcher && (extractCandidate || (deliver === true && (deps.sessionRouter || globalThis.__sessionRouter)))) {
      dispatcher = getOrCreateDispatcher(deps, tracker);
    }

    const opened = openReadonlyMeta(deps, metaDbPath);
    const graph = openGraphHandle(deps, graphDbPath, 'readonly');
    try {
      const receipt = dispatcher && typeof dispatcher.observeAndDeliver === 'function'
        ? await dispatcher.observeAndDeliver({
            sessionId,
            text,
            host,
            workspace,
            projectId,
            workspaceId,
            milestone,
            deliver,
            autoHeal,
            forceDeliver,
            extractCandidate,
            candidateType,
            candidateText,
            candidateRef,
            candidateFeel,
            metaDb: opened.store ? opened.store.db : null,
            graphDb: graph.db,
            nowMs,
            echoSourceId,
          })
        : tracker.observeTurn({
            sessionId,
            text,
            metaDb: opened.store ? opened.store.db : null,
            graphDb: graph.db,
            nowMs,
            echoSourceId,
            milestone,
            host,
            workspace,
          });
      sendJson(res, 200, Object.assign({ engine: 'echo-graph-hmm' }, receipt));
      return true;
    } finally {
      if (graph.owned && graph.store) { try { graph.store.close(); } catch {} }
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 6. POST /api/echo/hmm/ack ────────────────────────────────────────────
  if (p === '/api/echo/hmm/ack') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止写入图记忆采纳计数' });
    if (!body) return true;

    if (body.verifiedHumanAction !== true) {
      sendJson(res, 403, { ok: false, code: 'HUMAN_CONFIRMATION_REQUIRED', updated: 0 });
      return true;
    }

    const sessionId = body.sessionId ? String(body.sessionId).trim() : null;
    const ptr = body.ptr ? String(body.ptr).trim() : null;
    const nodeId = body.nodeId ? String(body.nodeId).trim() : null;
    const sid = (body.sid || body.echoSourceId) ? String(body.sid || body.echoSourceId).trim() : null;

    const opened = openReadonlyMeta(deps, metaDbPath);
    const graph = openGraphHandle(deps, graphDbPath, 'readwrite');
    try {
      if (!graph.db) {
        sendJson(res, 503, {
          ok: false,
          engine: 'echo-graph-hmm',
          code: 'GRAPH_UNAVAILABLE',
          error: '图记忆库（echo-graph.db）尚未建立或不可写',
          updated: 0,
          ms: Date.now() - t0,
        });
        return true;
      }
      const ackRes = tracker.acknowledgePush({
        sessionId,
        ptr,
        nodeId,
        sid,
        graphDb: graph.db,
        verifiedHumanAction: true,
        metaDb: opened.store ? opened.store.db : null,
      });
      if (ackRes && ackRes.ok) clearTopologyCache();
      const status = ackRes.ok
        ? 200
        : (ackRes.code === 'ACK_TARGET_NOT_FOUND' ? 404 : (ackRes.code === 'GRAPH_READONLY' ? 403 : 400));
      sendJson(res, status, Object.assign({ engine: 'echo-graph-hmm', ms: Date.now() - t0 }, ackRes));
      return true;
    } finally {
      if (graph.owned && graph.store) { try { graph.store.close(); } catch {} }
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 7. POST /api/echo/hmm/reset ──────────────────────────────────────────
  if (p === '/api/echo/hmm/reset') {
    const body = await guardPost(req, res, url, deps, { method });
    if (!body) return true;

    const resetAll = body.all === true;
    const sessionId = resetAll ? '*' : (String(body.sessionId || url.searchParams.get('session') || '').trim() || 'default');
    const dispatcher = getDispatcher(deps, tracker);
    const result = dispatcher && typeof dispatcher.resetWindow === 'function'
      ? dispatcher.resetWindow(sessionId)
      : tracker.resetSession(sessionId);
    sendJson(res, 200, Object.assign({ engine: 'echo-graph-hmm', ms: Date.now() - t0 }, result));
    return true;
  }

  // ── 8. GET /api/echo/graph/topology ──────────────────────────────────────
  if (p === '/api/echo/graph/topology') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    const limitNodes = clampInt(url.searchParams.get('limitNodes'), 240, 1, 1000);
    const limitEdges = clampInt(url.searchParams.get('limitEdges'), 480, 1, 3000);
    const activeSessionId = String(url.searchParams.get('session') || url.searchParams.get('activeSessionId') || '').trim() || null;
    const forceFresh = parseBoolParam(url.searchParams.get('fresh')) || parseBoolParam(url.searchParams.get('nocache'));
    const cacheKey = [graphDbPath || '', limitNodes, limitEdges, activeSessionId || ''].join('|');

    if (!forceFresh && !(deps && deps.graphDb)) {
      const cached = topologyCacheGet(cacheKey);
      if (cached) {
        sendJson(res, 200, Object.assign({ engine: 'echo-graph-v2' }, cached, { cached: true, ms: Date.now() - t0 }), isHead);
        return true;
      }
    }

    const opened = openReadonlyMeta(deps, metaDbPath);
    const graph = openGraphHandle(deps, graphDbPath, 'readonly');
    try {
      const sample = getGraphTopologySample(
        graph.db,
        opened.store ? opened.store.db : null,
        { limitNodes, limitEdges, activeSessionId, hmmTracker: tracker }
      );
      if (sample && sample.ok && !(deps && deps.graphDb)) {
        topologyCacheSet(cacheKey, sample);
      }
      sendJson(res, 200, Object.assign({ engine: 'echo-graph-v2' }, sample, { cached: false, ms: Date.now() - t0 }), isHead);
      return true;
    } catch (e) {
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-graph-v2',
        degraded: true,
        code: 'ECHO_TOPOLOGY_FAILED',
        error: sanitizeErrorText(e),
        nodes: [],
        edges: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    } finally {
      if (graph.owned && graph.store) { try { graph.store.close(); } catch {} }
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 9. POST /api/echo/graph/enrich ───────────────────────────────────────
  if (p === '/api/echo/graph/enrich') {
    const body = await guardPost(req, res, url, deps, {
      method,
      readonlyMsg: '只读模式下禁止写入 echo-graph.db 拓扑桥边（0 写盘）',
      readonlyExtra: { engine: 'echo-graph-v2' },
    });
    if (!body) return true;

    const dryRun = body.dryRun === true;
    const forceRebuild = body.forceRebuild === true;
    const maxSemanticNodes = body.maxSemanticNodes !== undefined
      ? clampInt(body.maxSemanticNodes, 4000, 2, 20000)
      : 4000;
    const maxCoEntityNodes = body.maxCoEntityNodes !== undefined
      ? clampInt(body.maxCoEntityNodes, 8000, 2, 30000)
      : 8000;
    const semanticThreshold = body.semanticThreshold !== undefined && Number.isFinite(Number(body.semanticThreshold))
      ? Math.max(0.3, Math.min(0.999, Number(body.semanticThreshold)))
      : 0.78;
    const semanticTopK = body.semanticTopK !== undefined
      ? clampInt(body.semanticTopK, 3, 1, 20)
      : 3;

    const opened = openReadonlyMeta(deps, metaDbPath);
    if (!opened.store) {
      sendJson(res, 503, {
        ok: false,
        engine: 'echo-graph-v2',
        degraded: true,
        code: opened.code || 'ECHO_INDEX_MISSING',
        error: opened.error || 'ECHO 索引库不可用',
        ms: Date.now() - t0,
      });
      return true;
    }

    let graph = { db: null, store: null, owned: false };
    try {
      if (dryRun) {
        graph = openGraphHandle(deps, graphDbPath, 'readonly');
      } else {
        if (!graphDbPath && deps && deps.graphDb) {
          graph = { db: deps.graphDb, store: null, owned: false };
        } else if (graphDbPath) {
          fs.mkdirSync(path.dirname(graphDbPath), { recursive: true });
          const st = openMetaStore({ path: graphDbPath, mode: 'readwrite' });
          ensureGraphSchema(st.db);
          graph = { db: st.db, store: st, owned: true };
        }
      }

      if (!dryRun && !graph.db) {
        sendJson(res, 503, {
          ok: false,
          engine: 'echo-graph-v2',
          code: 'GRAPH_UNAVAILABLE',
          error: '图记忆库（echo-graph.db）不可写',
          ms: Date.now() - t0,
        });
        return true;
      }

      const buildRes = buildEchoGraphBridges(opened.store.db, graph.db, {
        dryRun,
        readonly: false,
        forceRebuild,
        maxSemanticNodes,
        maxCoEntityNodes,
        semanticThreshold,
        semanticTopK,
        modelKey: body.modelKey ? String(body.modelKey).trim() : null,
        enableMo: body.enableMo !== false,
        enableSemantic: body.enableSemantic !== false,
        enableCoEntity: body.enableCoEntity !== false,
      });

      if (buildRes && buildRes.ok && !dryRun) clearTopologyCache();
      const status = buildRes.ok ? 200 : (buildRes.code === 'SOUL_READONLY' ? 403 : 503);
      sendJson(res, status, Object.assign({ engine: 'echo-graph-v2' }, buildRes, { ms: Date.now() - t0 }));
      return true;
    } catch (e) {
      sendJson(res, 500, {
        ok: false,
        engine: 'echo-graph-v2',
        code: 'GRAPH_ENRICH_FAILED',
        error: sanitizeErrorText(e),
        ms: Date.now() - t0,
      });
      return true;
    } finally {
      if (graph.owned && graph.store) { try { graph.store.close(); } catch {} }
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  // ── 10. GET /api/echo/hmm/candidates ─────────────────────────────────────
  if (p === '/api/echo/hmm/candidates') {
    if (!isGetOrHead) { sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', error: '只支持 GET' }); return true; }
    const statusParam = String(url.searchParams.get('status') || 'pending').trim().toLowerCase();
    if (!['pending', 'accepted', 'dismissed', 'all'].includes(statusParam)) {
      sendJson(res, 400, { ok: false, engine: 'echo-graph-hmm', code: 'INVALID_INPUT', error: 'status 仅支持 pending | accepted | dismissed | all', ms: Date.now() - t0 }, isHead);
      return true;
    }
    const sessionFilter = String(url.searchParams.get('session') || '').trim() || null;
    const limit = clampInt(url.searchParams.get('limit'), 50, 1, 200);
    const dispatcher = getDispatcher(deps, tracker);
    const listed = dispatcher && typeof dispatcher.listCandidates === 'function'
      ? dispatcher.listCandidates({ status: statusParam, sessionId: sessionFilter, limit })
      : { ok: true, count: 0, totalMatched: 0, pendingCount: 0, candidates: [] };
    sendJson(res, 200, Object.assign({ engine: 'echo-graph-hmm' }, listed, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  // ── 11. POST /api/echo/hmm/candidates/decide ─────────────────────────────
  if (p === '/api/echo/hmm/candidates/decide') {
    const body = await guardPost(req, res, url, deps, {
      method,
      readonlyMsg: '只读模式下禁止审核确认候选《墨》',
      readonlyExtra: { engine: 'echo-graph-hmm' },
    });
    if (!body) return true;

    const id = String(body.id || '').trim();
    const decision = String(body.decision || '').trim().toLowerCase();
    if (!id || !decision) {
      sendJson(res, 400, { ok: false, engine: 'echo-graph-hmm', code: 'INVALID_INPUT', error: '缺少必填字段 id 或 decision (accept | dismiss)', ms: Date.now() - t0 });
      return true;
    }
    if (String(body.type || '').trim().toLowerCase() === 'promise') {
      sendJson(res, 403, {
        ok: false,
        engine: 'echo-graph-hmm',
        code: 'PROMISE_HUMAN_REQUIRED',
        error: '候选《墨》决策接口硬拒 promise，承诺必须由人工主导走双闸门签署',
        ms: Date.now() - t0,
      });
      return true;
    }

    const dispatcher = getOrCreateDispatcher(deps, tracker);
    let ledgerSvc = (deps && deps.ledgerService) || globalThis.__ledgerService || null;
    let ownedLedger = false;
    try {
      if (!ledgerSvc && decision === 'accept' && metaDbPath && fs.existsSync(metaDbPath)) {
        ledgerSvc = createLedgerService({
          dbPath: metaDbPath,
          readonly: false,
          defaultSessionId: SYSTEM_SEED_SESSION_ID,
        });
        ownedLedger = true;
      }

      const result = await dispatcher.decideCandidate({
        id,
        decision,
        type: body.type !== undefined ? body.type : null,
        text: body.text !== undefined ? body.text : null,
        ref: body.ref !== undefined ? body.ref : null,
        feel: body.feel !== undefined ? body.feel : undefined,
        sessionId: body.sessionId ? String(body.sessionId).trim() : null,
        ledgerService: ledgerSvc,
        readonly: false,
      });

      const status = result.ok
        ? 200
        : (result.code === 'CANDIDATE_NOT_FOUND'
          ? 404
          : (result.code === 'PROMISE_HUMAN_REQUIRED' || result.code === 'SOUL_READONLY'
            ? 403
            : (result.code === 'CANDIDATE_ALREADY_DECIDED' ? 409 : (result.code === 'LEDGER_SERVICE_UNAVAILABLE' ? 503 : 400))));

      const safeRes = Object.assign({ engine: 'echo-graph-hmm', ms: Date.now() - t0 }, result);
      if (safeRes.error) safeRes.error = sanitizeErrorText(safeRes.error);
      sendJson(res, status, safeRes);
      return true;
    } catch (e) {
      sendJson(res, 500, {
        ok: false,
        engine: 'echo-graph-hmm',
        code: 'CANDIDATE_DECIDE_FAILED',
        error: sanitizeErrorText(e),
        ms: Date.now() - t0,
      });
      return true;
    } finally {
      if (ownedLedger && ledgerSvc && typeof ledgerSvc.close === 'function') {
        try { ledgerSvc.close(); } catch {}
      }
    }
  }

  // ── 12. ECHO v3.0 统一神经记忆总线与 Darwin-ECHO 观测/控制路由 ─────────────
  if(p==='/api/echo/evidence-review'){
    // POST keeps private search text out of request URLs. This handler is
    // read-only even when AGS is not in read-only mode.
    if(method!=='POST')return rejectMethod(res,'POST');
    if(!checkAuth(req,res,url,deps,{requireAuth:true}))return true;
    res.setHeader?.('Cache-Control','no-store');
    const viewer=Object.hasOwn(deps,'viewer') ? resolveViewerOrDefault(deps.viewer)
      : {role:'owner',scene:'direct'};
    if(!isPrivilegedViewer(viewer)||deps.authorized===false){
      sendJson(res,403,{ok:false,code:'SCOPE_FORBIDDEN',error:'此处需要有权核对原话的用户'});
      return true;
    }
    const parsed=await readBodyOr400(req,res);
    if(!parsed.ok)return true;
    const opened=openReadonlyMeta(deps,metaDbPath);
    if(!opened.store){sendJson(res,503,{ok:false,code:opened.code,error:'索引暂不可用'});return true;}
    try{
      const allow=word=>allowed(typeof deps.recordAudienceResolver==='function'
        ?deps.recordAudienceResolver(word,'word'):inferAudienceFromStorageRow(word),viewer);
      const result=reviewEvidenceWindow(opened.store,parsed.body,{viewer,allow});
      sendJson(res,200,result);
    }catch{
      sendJson(res,400,{ok:false,code:'SCOPE_UNAVAILABLE',error:'请重新选择可读原件并确认查询范围'});
    }finally{if(opened.owned)opened.store.close();}
    return true;
  }
  if(p==='/api/echo/cold-review'){
    if(!isGetOrHead)return rejectMethod(res,'GET');
    if(!checkAuth(req,res,url,deps))return true;
    if(deps.authorized===false||(Object.hasOwn(deps,'viewer')&&!isPrivilegedViewer(resolveViewerOrDefault(deps.viewer)))){
      sendJson(res,403,{ok:false,code:'SCOPE_FORBIDDEN',error:'当前访问者无权核对原话'},isHead);
      return true;
    }
    res.setHeader?.('Cache-Control','no-store');
    const opened=openReadonlyMeta(deps,metaDbPath);
    if(!opened.store){sendJson(res,503,{ok:false,code:opened.code,error:opened.error},isHead);return true;}
    try {
      const options=Object.fromEntries(url.searchParams);
      const value=opened.store.db.isTransaction
        ? reviewColdOrigins(opened.store,options)
        : readColdSnapshot(opened.store,options);
      sendJson(res,200,value,isHead);
    }catch(e){
      sendJson(res,400,{ok:false,code:e.code||'COLD_UNAVAILABLE',error:String(e.code||'').startsWith('COLD_')?e.message:'会话来源不可用，请重新核对原件'},isHead);
    }finally{if(opened.owned)opened.store.close();}
    return true;
  }
  if (p === '/api/echo/pulse-review') {
    let command=null;
    if(isGetOrHead) {
      if(!checkAuth(req,res,url,deps))return true;
    } else {
      command=await guardPost(req,res,url,deps,{method,echoKernel,requireKernel:true,readonlyMsg:'当前是只读模式'});
      if(!command)return true;
    }
    const reply=pulseReply(echoKernel?.pulseReview,command);
    if(isReadonlyMode(deps))reply.body.readOnly=true;
    if(reply.status===200 && reply.body && reply.body.ok){
      try{
        reply.body.atlasProjection=buildPulseAtlasProjection(reply.body.items||[]);
      }catch{
        reply.body.atlasProjection=null;
      }
    }
    res.setHeader?.('Cache-Control','no-store');
    sendJson(res,reply.status,reply.body,isHead);
    return true;
  }

  if (p === '/api/echo/kernel/status') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    if (!echoKernel) {
      sendJson(res, 200, { ok: true, version: 'echo-kernel/3.0', available: false, reason: 'kernel_not_mounted', ms: Date.now() - t0 }, isHead);
      return true;
    }
    sendJson(res, 200, Object.assign({ available: true }, echoKernel.getObservabilitySnapshot(), { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/kernel/traces') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    const limit = clampInt(url.searchParams.get('limit'), 30, 1, 60);
    const traces = echoKernel ? echoKernel.getRecentTraces(limit) : [];
    sendJson(res, 200, { ok: true, count: traces.length, traces, ms: Date.now() - t0 }, isHead);
    return true;
  }

  if (p === '/api/echo/kernel/fitness') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    const limit = clampInt(url.searchParams.get('limit'), 50, 1, 200);
    const snap = echoKernel ? echoKernel.getFitnessSnapshot(limit) : { total: 0, counts: { l0Reflex: 0, l1Active: 0, l2Dormant: 0 }, l0Reflex: [], l2Dormant: [] };
    sendJson(res, 200, Object.assign({ ok: true }, snap, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/kernel/recall') {
    const body = await guardPost(req, res, url, deps, { method, echoKernel, requireKernel: true });
    if (!body) return true;
    const q = String(body.query || '').trim();
    if (!q) { sendJson(res, 400, { ok: false, code: 'INVALID_INPUT', error: '缺少 query' }); return true; }
    if (body.evidenceRoute != null && !ECHO_ROUTES.includes(body.evidenceRoute)) {
      sendJson(res,400,{ok:false,code:'INVALID_INPUT',error:'不支持的证据检索方式'});
      return true;
    }
    const out = await echoKernel.recall({
      sessionId: String(body.sessionId || 'inspector'),
      evidenceRoute:body.evidenceRoute ?? undefined,
      ...(body.evidenceRoute==='lexical' ? {enableVector:false} : {}),
      query: q,
      stage: String(body.stage || 'auto'),
      limit: clampInt(body.limit, 6, 1, 30),
      activePtrs: Array.isArray(body.activePtrs) ? body.activePtrs : [],
      pagedOutPtrs: Array.isArray(body.pagedOutPtrs) ? body.pagedOutPtrs : [],
      forceDeep: Boolean(body.forceDeep),
      useLegacyImplicitFitness: body.useLegacyImplicitFitness === true,
    });
    sendJson(res, 200, out);
    return true;
  }

  if (p === '/api/echo/kernel/fitness/action') {
    const body = await guardPost(req, res, url, deps, {
      method,
      readonlyMsg: '只读模式下禁止修改适应度生态位',
      echoKernel,
      requireKernel: true,
    });
    if (!body) return true;
    if (body.verifiedHumanAction !== true) {
      sendJson(res, 403, { ok: false, code: 'HUMAN_CONFIRMATION_REQUIRED' });
      return true;
    }
    try {
      const result = echoKernel.applyFitnessAction({ id: body.id, action: body.action, note: body.note, verifiedHumanAction: true });
      sendJson(res, 200, Object.assign(result, { ms: Date.now() - t0 }));
    } catch (e) {
      sendJson(res, 400, { ok: false, code: e.code || 'FITNESS_ACTION_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
    }
    return true;
  }

  if (['/api/echo/genesis/state','/api/echo/genesis/action','/api/echo/genesis/presence'].includes(p)) {
    const dir = deps.dataDir || deps.config?.dataDir;
    if (!dir || typeof deps.auth?.ok !== 'function' || !deps.isLoopbackReq?.(req) || process.env.AGENT_SOUL_PREFLIGHT === '1') {
      sendJson(res, 403, { ok:false, error:'研究需要已鉴权的本机 Core' }, isHead);
      return true;
    }
    try {
      const lab = createResearch(dir);
      if (p.endsWith('/state')) {
        if (!isGetOrHead) return rejectMethod(res, 'GET');
        if (!checkAuth(req, res, url, deps)) return true;
        sendJson(res, 200, { ok:true, state:lab.state() }, isHead);
      } else {
        const body = await guardPost(req, res, url, deps, { method, readonlyMsg:'只读模式禁止研究' });
        if (!body) return true;
        if (p.endsWith('/presence')) {
          const ok = notePresence(dir, body);
          sendJson(res, ok ? 200 : 400, { ok });
        } else if (body.action === 'enable' && (typeof body.sessionId !== 'string' || !deps.liveSession?.(body.sessionId))) {
          sendJson(res, 400, { ok:false, error:'请填写本机未归档的会话 ID' });
        } else sendJson(res, 200, { ok:true, state:lab.action(body) });
      }
    } catch (e) {
      const invalid = e.code === 'GENESIS_INPUT';
      sendJson(res, invalid ? 400 : 503, { ok:false, error:invalid ? e.message : '研究状态不可用，请稍后刷新' }, isHead);
    }
    return true;
  }

  if (p === '/api/echo/genesis/run' || p === '/api/echo/genesis/report') {
    const run = p.endsWith('/run');
    if (run) {
      const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下无法运行检索对照实验' });
      if (!body) return true;
      if (Object.keys(body).length) {
        sendJson(res, 400, { ok: false, error: '检索对照实验仅支持内置开发题，不接受自定义参数' });
        return true;
      }
    } else {
      if (!isGetOrHead) return rejectMethod(res, 'GET');
      if (!checkAuth(req, res, url, deps)) return true;
    }
    const dir = deps.dataDir || deps.config?.dataDir;
    if (!dir) {
      sendJson(res, 503, { ok: false, error: '实验数据目录未配置' }, isHead);
      return true;
    }
    try {
      const report = await (run ? runGenesisReport(dir) : readGenesisReport(dir));
      sendJson(res, 200, { ok: true, report }, isHead);
    } catch (error) {
      const busy = error.code === 'GENESIS_BUSY';
      sendJson(res, busy ? 409 : 500, { ok: false,
        error: busy ? '实验正在运行，请稍后刷新报告' : run ? '检索对照实验未完成，请检查内置题库和数据目录' : '无法读取实验报告，请重新运行实验' }, isHead);
    }
    return true;
  }

  if (p === '/api/echo/darwin/status') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    if (!echoKernel) { sendJson(res, 200, { ok: true, available: false, generation: 0, history: [], ms: Date.now() - t0 }, isHead); return true; }
    sendJson(res, 200, Object.assign({ available: true }, echoKernel.getDarwinSnapshot(), { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/darwin/policy') {
    const body = await guardPost(req, res, url, deps, {
      method,
      readonlyMsg: '只读模式下禁止修改 Darwin 进化策略',
      echoKernel,
      requireKernel: true,
    });
    if (!body) return true;
    const enabledVal = typeof body.autoWeeklyEnabled === 'boolean'
      ? body.autoWeeklyEnabled
      : (typeof body.enabled === 'boolean' ? body.enabled : undefined);
    const policy = echoKernel.setAutoWeeklyPolicy({
      enabled: enabledVal,
      weeklyIntervalDays: body.weeklyIntervalDays,
      maxJudgeCases: body.maxJudgeCases,
    });
    sendJson(res, 200, { ok: true, policy, ms: Date.now() - t0 });
    return true;
  }

  if (p === '/api/echo/darwin/evolve') {
    const body = await guardPost(req, res, url, deps, {
      method,
      readonlyMsg: '只读模式下禁止落盘进化基因',
      echoKernel,
      requireKernel: true,
    });
    if (!body) return true;
    // The deployment selects the evaluation backend and verifies the actual candidate binding.
    const verifier = deps?.verifyDarwinApproval;
    const approvalRequested = body.promoteApproved === true && body.approvalTicket
      && typeof verifier === 'function';
    const out = await echoKernel.evolveNow({
      generations: clampInt(body.generations, 6, 1, 20),
      populationSize: clampInt(body.populationSize, 8, 4, 16),
      withLlmJudge: Boolean(body.withLlmJudge),
      maxJudgeCases: clampInt(body.maxJudgeCases, 20, 1, 20),
      dryRun: Boolean(body.dryRun),
      promoteApproved: Boolean(approvalRequested),
      approvalTicket: approvalRequested ? body.approvalTicket : null,
      verifyApprovalTicket: approvalRequested ? (ticket, binding) => verifier({ req, ticket, binding }) : undefined,
      fixturePath: approvalRequested ? deps.darwinReleaseEvaluation?.fixturePath : undefined,
      embedder: approvalRequested ? deps.darwinReleaseEvaluation?.embedder : undefined,
    });
    sendJson(res, out && out.ok === false && out.code === 'EVOLUTION_BUSY' ? 409 : 200, Object.assign({}, out, { ms: Date.now() - t0 }));
    return true;
  }

  if (p === '/api/echo/darwin/rollback') {
    const body = await guardPost(req, res, url, deps, {
      method,
      readonlyMsg: '只读模式下禁止回滚基因组',
      echoKernel,
      requireKernel: true,
    });
    if (!body) return true;
    const targetGen = body.generation !== undefined && body.generation !== null ? Number(body.generation) : null;
    const verifier = deps?.verifyDarwinApproval;
    const out = echoKernel.rollbackEvolution(Number.isFinite(targetGen) ? targetGen : null,
      typeof verifier === 'function' ? { verifyApprovalTicket: (ticket, binding) => verifier({ req, ticket, binding }) } : undefined);
    sendJson(res, out && out.ok ? 200 : 400, Object.assign({}, out, { ms: Date.now() - t0 }));
    return true;
  }

  // ── 12b. ECHO v4 GeneVault 只追加版本仓与 Isotropy 几何校准观测接口（P1-01/P1-02 Fail-Closed 鉴权与脱敏）──
  const checkVaultAuth = ({ isWrite = false } = {}) => {
    const hasAuth = Boolean(deps && deps.auth && typeof deps.auth.ok === 'function');
    if (!hasAuth) {
      if (!isWrite && deps && deps.allowLocalUnauthenticatedReadOnly === true) return true;
      sendJson(res, 401, {
        ok: false,
        code: 'AUTH_VERIFIER_REQUIRED',
        error: isWrite
          ? 'GeneVault 写操作接口强制要求配置本地鉴权校验器（fail-closed）'
          : 'GeneVault 观测接口默认要求配置本地鉴权校验器（fail-closed）',
      });
      return false;
    }
    if (deps.auth.ok(req, url) === true) return true;
    sendJson(res, 401, {
      ok: false,
      code: 'AUTH_REQUIRED',
      error: '该接口需要鉴权 token（请通过 x-soul-token 或 Authorization: Bearer 提供）',
    });
    return false;
  };

  if (p === '/api/echo/vault/status') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkVaultAuth({ isWrite: false })) return true;
    if (!echoKernel || typeof echoKernel.getVaultStatus !== 'function') {
      sendJson(res, 200, {
        ok: true,
        available: false,
        mode: 'unavailable',
        snapshot: null,
        compatibleFallbacks: [],
        permissions: { readonly: isReadonlyMode(deps), canApprove: false, canRollback: false },
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }
    const status = echoKernel.getVaultStatus();
    sendJson(res, 200, Object.assign({}, status, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/vault/history') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkVaultAuth({ isWrite: false })) return true;
    const limit = clampInt(url.searchParams.get('limit'), 20, 1, 100);
    const offset = clampInt(url.searchParams.get('offset'), 0, 0, 100000);
    if (!echoKernel || typeof echoKernel.getVaultHistory !== 'function') {
      sendJson(res, 200, { ok: true, available: false, totalVersions: 0, totalTransitions: 0, versions: [], transitions: [], ms: Date.now() - t0 }, isHead);
      return true;
    }
    const history = echoKernel.getVaultHistory({ limit, offset });
    sendJson(res, 200, Object.assign({}, history, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/vault/proposals') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkVaultAuth({ isWrite: false })) return true;
    const limit = clampInt(url.searchParams.get('limit'), 20, 1, 100);
    if (!echoKernel || typeof echoKernel.getVaultProposals !== 'function') {
      sendJson(res, 200, { ok: true, available: false, activeVersionId: null, total: 0, proposals: [], ms: Date.now() - t0 }, isHead);
      return true;
    }
    const proposals = echoKernel.getVaultProposals({ limit });
    sendJson(res, 200, Object.assign({}, proposals, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/isotropy/status') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkVaultAuth({ isWrite: false })) return true;
    const source = String(url.searchParams.get('source') || '').trim() || null;
    const modelKey = String(url.searchParams.get('modelKey') || '').trim() || null;
    const rawDim = url.searchParams.get('dim');
    const dim = rawDim !== null && rawDim !== '' ? clampInt(rawDim, 0, 1, 8192) : null;
    if (echoKernel && typeof echoKernel.getIsotropyStatus === 'function') {
      const status = echoKernel.getIsotropyStatus({ source, modelKey, dim });
      sendJson(res, 200, Object.assign({}, status, { ms: Date.now() - t0 }), isHead);
      return true;
    }
    sendJson(res, 200, { ok: true, state: 'unavailable', activeFrame: null, frameCount: 0, frames: [], ms: Date.now() - t0 }, isHead);
    return true;
  }

  if (p === '/api/echo/vault/approve') {
    if (method !== 'POST') return rejectMethod(res, 'POST');
    if (!checkVaultAuth({ isWrite: true })) return true;
    if (isReadonlyMode(deps)) return rejectReadonly(res, '只读模式下禁止签认并切换 GeneVault 活跃版本');
    if (!echoKernel || typeof echoKernel.approveVaultVersion !== 'function') {
      sendJson(res, 503, { ok: false, code: 'VAULT_UNAVAILABLE', error: 'GeneVault 未挂载', ms: Date.now() - t0 });
      return true;
    }
    const parsed = await readBodyOr400(req, res);
    if (!parsed.ok) return true;
    const body = parsed.body;
    if (body.verifiedHumanAction !== true) {
      sendJson(res, 403, { ok: false, code: 'HUMAN_CONFIRMATION_REQUIRED', error: '签认激活必须携带本地主体明确确认 verifiedHumanAction=true', ms: Date.now() - t0 });
      return true;
    }
    const expectedEpoch = body.expectedActiveEpoch;
    if (!Number.isInteger(expectedEpoch) || expectedEpoch < 1) {
      sendJson(res, 400, { ok: false, code: 'EXPECTED_ACTIVE_EPOCH_REQUIRED', reason: 'EXPECTED_ACTIVE_EPOCH_REQUIRED', error: '必须提供合法正整数 expectedActiveEpoch 执行 CAS 激活', ms: Date.now() - t0 });
      return true;
    }
    const verifier = typeof deps?.verifyVaultApproval === 'function'
      ? (ticket, digest) => deps.verifyVaultApproval({ req, ticket, digest, body })
      : null;
    const out = echoKernel.approveVaultVersion({
      versionId: body.versionId,
      releaseTicket: body.releaseTicket,
      approvalRecord: body.approvalRecord,
      expectedActiveEpoch: expectedEpoch,
      actor: body.actor || body.approvalRecord?.approver || null,
      reason: body.reason || 'http_local_approved_promotion',
      verifyTicketFn: verifier,
      ticketSecret: deps?.vaultTicketSecret || null,
    });
    let statusCode = 200;
    if (!out.ok) {
      if (out.reason === 'ACTIVE_EPOCH_CONFLICT' || out.reason === 'RELEASE_TICKET_ALREADY_CONSUMED' || out.reason === 'WRITER_LOCK_LOST') statusCode = 409;
      else if (out.reason === 'SYNTHETIC_NOT_ELIGIBLE' || out.reason === 'APPROVAL_REQUIRED' || out.reason === 'SOUL_READONLY' || out.reason === 'TICKET_VERIFIER_REQUIRED' || out.reason === 'UNVERIFIED_PROVENANCE') statusCode = 403;
      else statusCode = 400;
    }
    sendJson(res, statusCode, Object.assign({}, out, { ms: Date.now() - t0 }));
    return true;
  }

  if (p === '/api/echo/vault/rollback') {
    if (method !== 'POST') return rejectMethod(res, 'POST');
    if (!checkVaultAuth({ isWrite: true })) return true;
    if (isReadonlyMode(deps)) return rejectReadonly(res, '只读模式下禁止执行 GeneVault 回滚');
    if (!echoKernel || typeof echoKernel.rollbackVaultVersion !== 'function') {
      sendJson(res, 503, { ok: false, code: 'VAULT_UNAVAILABLE', error: 'GeneVault 未挂载', ms: Date.now() - t0 });
      return true;
    }
    const parsed = await readBodyOr400(req, res);
    if (!parsed.ok) return true;
    const body = parsed.body;
    if (body.confirmed !== true && body.verifiedHumanAction !== true) {
      sendJson(res, 403, { ok: false, code: 'HUMAN_CONFIRMATION_REQUIRED', error: 'GeneVault 回滚必须提供本地授权确认 confirmed=true', ms: Date.now() - t0 });
      return true;
    }
    const expectedEpoch = body.expectedActiveEpoch;
    if (!Number.isInteger(expectedEpoch) || expectedEpoch < 1) {
      sendJson(res, 400, { ok: false, code: 'EXPECTED_ACTIVE_EPOCH_REQUIRED', reason: 'EXPECTED_ACTIVE_EPOCH_REQUIRED', error: '必须提供合法正整数 expectedActiveEpoch 执行 CAS 回滚', ms: Date.now() - t0 });
      return true;
    }
    const out = echoKernel.rollbackVaultVersion({
      targetVersionId: body.targetVersionId || null,
      expectedActiveEpoch: expectedEpoch,
      revokeCurrent: body.revokeCurrent !== false,
      actor: body.actor || 'local-operator',
      reason: body.reason || 'http_local_authorized_rollback',
    });
    let statusCode = 200;
    if (!out.ok) {
      if (out.reason === 'ACTIVE_EPOCH_CONFLICT' || out.reason === 'WRITER_LOCK_LOST') statusCode = 409;
      else if (out.reason === 'ROLLBACK_TARGET_UNAPPROVED' || out.reason === 'ROLLBACK_TARGET_REVOKED') statusCode = 422;
      else if (out.reason === 'SOUL_READONLY') statusCode = 403;
      else statusCode = 400;
    }
    sendJson(res, statusCode, Object.assign({}, out, { ms: Date.now() - t0 }));
    return true;
  }

  // ── 13. ECHO v3.1 记忆卫生自净 / 条件级负路由 / 元认知盲区地图路由 ──────────
  if (p === '/api/echo/v31/overview') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    if (echoKernel && typeof echoKernel.getV31Overview === 'function') {
      sendJson(res, 200, Object.assign({}, echoKernel.getV31Overview(), { ms: Date.now() - t0 }), isHead);
      return true;
    }
    const opened = openReadonlyMeta(deps, metaDbPath);
    try {
      const hygieneSummary = opened.store
        ? getHygieneSummary(opened.store.db)
        : { quarantinedCount: 0, byKind: { injection: 0, secondhand_transcript: 0, duplicate_mo: 0 } };
      const condItems = opened.store ? listLedgerConditions(opened.store.db) : [];
      const bsOverview = getFallbackBlindspotStore(deps, metaDbPath).getBlindspotOverview(50);
      sendJson(res, 200, {
        ok: true,
        version: 'echo/3.1',
        hygiene: {
          quarantinedCount: hygieneSummary.quarantinedCount,
          byKind: hygieneSummary.byKind,
          lastScan: _fallbackLastHygieneScan,
        },
        conditions: { count: condItems.length, recentExcludedCount: 0, items: condItems },
        blindspots: { openCount: bsOverview.openCount, resolvedCount: bsOverview.resolvedCount, items: bsOverview.items },
        ms: Date.now() - t0,
      }, isHead);
      return true;
    } finally {
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  if (p === '/api/echo/v31/hygiene/scan') {
    const body = await guardPost(req, res, url, deps, { method });
    if (!body) return true;
    const sampleLimit = clampInt(body.sampleLimit, 5000, 1, 20000);
    const beforeRowId = Number.isSafeInteger(Number(body.beforeRowId)) && Number(body.beforeRowId) > 0
      ? Number(body.beforeRowId)
      : null;
    if (echoKernel && typeof echoKernel.scanHygiene === 'function') {
      sendJson(res, 200, Object.assign({}, echoKernel.scanHygiene({ sampleLimit, beforeRowId }), { ms: Date.now() - t0 }));
      return true;
    }
    return withMetaFallback(deps, metaDbPath, 'readonly', res, t0, 'HYGIENE_SCAN_FAILED', (db) => {
      const resScan = scanEchoHygiene(db, { sampleLimit, beforeRowId });
      _fallbackLastHygieneScan = {
        at: new Date().toISOString(),
        scannedRows: resScan.scannedRows,
        findings: resScan.findings,
        quarantinedCount: resScan.quarantinedCount,
      };
      return resScan;
    });
  }

  if (p === '/api/echo/v31/hygiene/purify') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止写入 echo_hygiene_quarantine 隔离表' });
    if (!body) return true;
    const verifiedHumanAction = body.verifiedHumanAction === true;
    const dryRun = body.dryRun === true;
    const limit = clampInt(body.limit, 500, 1, 5000);
    const sampleLimit = clampInt(body.sampleLimit, 5000, 1, 20000);
    const beforeRowId = Number.isSafeInteger(Number(body.beforeRowId)) && Number(body.beforeRowId) > 0
      ? Number(body.beforeRowId)
      : null;

    if (echoKernel && typeof echoKernel.purifyHygiene === 'function') {
      try {
        sendJson(res, 200, Object.assign({}, echoKernel.purifyHygiene({ dryRun, limit, sampleLimit, beforeRowId, verifiedHumanAction }), { ms: Date.now() - t0 }));
      } catch (e) {
        sendJson(res, e && e.code === 'ECHO_INDEX_MISSING' ? 503 : 500, { ok: false, code: (e && e.code) || 'HYGIENE_PURIFY_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
      }
      return true;
    }
    return withMetaFallback(deps, metaDbPath, dryRun ? 'readonly' : 'readwrite', res, t0, 'HYGIENE_PURIFY_FAILED', (db) =>
      purifyEchoHygiene(db, { dryRun, limit, sampleLimit, beforeRowId, verifiedHumanAction, fitnessStore: (deps && deps.fitnessStore) || null }),
    );
  }

  if (p === '/api/echo/v31/hygiene/restore') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止恢复 echo_hygiene_quarantine 隔离表' });
    if (!body) return true;
    const ptrs = Array.isArray(body.ptrs) ? body.ptrs : [];
    const all = body.all === true;

    if (echoKernel && typeof echoKernel.restoreHygiene === 'function') {
      try {
        sendJson(res, 200, Object.assign({}, echoKernel.restoreHygiene({ ptrs, all }), { ms: Date.now() - t0 }));
      } catch (e) {
        sendJson(res, e && e.code === 'ECHO_INDEX_MISSING' ? 503 : 500, { ok: false, code: (e && e.code) || 'HYGIENE_RESTORE_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
      }
      return true;
    }
    return withMetaFallback(deps, metaDbPath, 'readwrite', res, t0, 'HYGIENE_RESTORE_FAILED', (db) =>
      restoreEchoHygiene(db, { ptrs, all }),
    );
  }

  if (p === '/api/echo/v31/conditions') {
    if (isGetOrHead) {
      if (!checkAuth(req, res, url, deps)) return true;
      if (echoKernel && typeof echoKernel.listConditions === 'function') {
        const items = echoKernel.listConditions();
        sendJson(res, 200, { ok: true, count: items.length, items, ms: Date.now() - t0 }, isHead);
        return true;
      }
      const opened = openReadonlyMeta(deps, metaDbPath);
      try {
        const items = opened.store ? listLedgerConditions(opened.store.db) : [];
        sendJson(res, 200, { ok: true, count: items.length, items, ms: Date.now() - t0 }, isHead);
        return true;
      } finally {
        if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
      }
    }
    if (method !== 'POST') return rejectMethod(res, 'GET 或 POST');
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止写入 mo_ledger_conditions 负路由条件表' });
    if (!body) return true;
    const moId = Number(body.moId);
    if (!Number.isSafeInteger(moId) || moId < 1) {
      sendJson(res, 400, { ok: false, code: 'INVALID_INPUT', error: 'moId 必须为正整数', ms: Date.now() - t0 });
      return true;
    }
    const condPayload = { moId, notApplicableWhen: body.notApplicableWhen, applicableWhen: body.applicableWhen, note: body.note };
    if (echoKernel && typeof echoKernel.setCondition === 'function') {
      try {
        sendJson(res, 200, Object.assign({}, echoKernel.setCondition(condPayload), { ms: Date.now() - t0 }));
      } catch (e) {
        const status = e && e.code === 'INVALID_INPUT' ? 400 : (e && e.code === 'ECHO_INDEX_MISSING' ? 503 : 500);
        sendJson(res, status, { ok: false, code: (e && e.code) || 'CONDITION_SET_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
      }
      return true;
    }
    return withMetaFallback(deps, metaDbPath, 'readwrite', res, t0, 'CONDITION_SET_FAILED', (db) => setLedgerCondition(db, condPayload));
  }

  if (p === '/api/echo/v31/blindspots') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    const limit = clampInt(url.searchParams.get('limit'), 50, 1, 200);
    const overview = echoKernel && typeof echoKernel.listBlindspots === 'function'
      ? echoKernel.listBlindspots(limit)
      : getFallbackBlindspotStore(deps, metaDbPath).getBlindspotOverview(limit);
    sendJson(res, 200, Object.assign({ ok: true }, overview, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/v31/blindspots/resolve') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止修改元认知盲区地图' });
    if (!body) return true;
    const topic = String(body.topic || '').trim();
    if (!topic) {
      sendJson(res, 400, { ok: false, code: 'INVALID_INPUT', error: '缺少必填字段 topic', ms: Date.now() - t0 });
      return true;
    }
    const out = echoKernel && typeof echoKernel.resolveBlindspot === 'function'
      ? echoKernel.resolveBlindspot(topic)
      : getFallbackBlindspotStore(deps, metaDbPath).resolveBlindspot(topic);
    sendJson(res, out && out.ok ? 200 : 400, Object.assign({}, out, { ms: Date.now() - t0 }));
    return true;
  }

  // ── 14. ECHO v3.1.1 多底座 Embedding 升级体系路由 ─────────────────────────
  const resolveEmbedderManager = () => resolveEmbedderManagerHelper(deps, echoKernel, metaDbPath);

  if (p === '/api/echo/embedder/status') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    const mgr = resolveEmbedderManager();
    const forceRefreshHardware = parseBoolParam(url.searchParams.get('refreshHardware'));
    const opened = openReadonlyMeta(deps, metaDbPath);
    try {
      const status = await mgr.getStatus({ db: opened.store ? opened.store.db : null, dbPath: metaDbPath, forceRefreshHardware });
      sendJson(res, 200, Object.assign({}, status, { ms: Date.now() - t0 }), isHead);
      return true;
    } catch (e) {
      sendJson(res, 500, { ok: false, code: 'EMBEDDER_STATUS_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 }, isHead);
      return true;
    } finally {
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  if (p === '/api/echo/embedder/install') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止下载安装向量底座模型' });
    if (!body) return true;
    const tier = String(body.tier || 'qwen3-0.6b').trim();
    const subtier = body.subtier ? String(body.subtier).trim() : (body.elasticSubtier ? String(body.elasticSubtier).trim() : null);
    const useMirror = body.useMirror !== false;
    const force = body.force === true;
    try {
      const out = resolveEmbedderManager().startInstall({ tier, subtier, useMirror, force });
      sendJson(res, 200, Object.assign({}, out, { ms: Date.now() - t0 }));
    } catch (e) {
      const statusCode = e && (e.code === 'UNKNOWN_EMBEDDER_TIER' || e.code === 'UNKNOWN_ELASTIC_SUBTIER') ? 400 : 500;
      sendJson(res, statusCode, { ok: false, code: (e && e.code) || 'EMBEDDER_INSTALL_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
    }
    return true;
  }

  if (p === '/api/echo/embedder/activate') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止切换活跃向量底座' });
    if (!body) return true;
    const tier = String(body.tier || '').trim();
    const elasticSubtier = body.elasticSubtier ? String(body.elasticSubtier).trim() : null;
    const dimension = body.dimension !== undefined && body.dimension !== null ? Number(body.dimension) : null;
    const configureOnly = body.configureOnly === true;
    if (!tier && !elasticSubtier) {
      sendJson(res, 400, { ok: false, code: 'INVALID_INPUT', error: '缺少必填字段 tier (bge-small-zh | qwen3-0.6b | echo-qwen3-elastic)', ms: Date.now() - t0 });
      return true;
    }
    const startBuild = body.startBuild === true;
    const maxWords = clampInt(body.maxWords, 0, 0, 1000000);
    const newestFirst = body.newestFirst !== false;
    const opened = openReadonlyMeta(deps, metaDbPath);
    try {
      const mgr = resolveEmbedderManager();
      if (elasticSubtier || tier === 'echo-qwen3-elastic' || configureOnly) {
        const sub = elasticSubtier || (tier && tier.startsWith('tier-') ? tier : 'tier-balanced-q4');
        const out = mgr.configureElastic({
          subtier: sub,
          dimension,
          activate: !configureOnly,
          db: opened.store ? opened.store.db : null,
          dbPath: metaDbPath,
        });
        sendJson(res, 200, Object.assign({}, out, { ms: Date.now() - t0 }));
        return true;
      }
      const out = mgr.activateTier({
        tier,
        startBuild,
        db: opened.store ? opened.store.db : null,
        dbPath: metaDbPath,
        maxWords,
        newestFirst,
      });
      const statusCode = out && out.ok ? 200 : (out && out.code === 'MODEL_NOT_INSTALLED' ? 409 : 400);
      sendJson(res, statusCode, Object.assign({}, out, { ms: Date.now() - t0 }));
      return true;
    } catch (e) {
      const statusCode = e && (e.code === 'UNKNOWN_EMBEDDER_TIER' || e.code === 'UNKNOWN_ELASTIC_SUBTIER' || e.code === 'INVALID_MATRYOSHKA_DIM') ? 400 : 500;
      sendJson(res, statusCode, { ok: false, code: (e && e.code) || 'EMBEDDER_ACTIVATE_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
      return true;
    } finally {
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  if (p === '/api/echo/embedder/build-windows') {
    const body = await guardPost(req, res, url, deps, { method, readonlyMsg: '只读模式下禁止启动句窗向量构建任务' });
    if (!body) return true;
    const tier = body.tier ? String(body.tier).trim() : null;
    const maxWords = clampInt(body.maxWords, 0, 0, 1000000);
    const newestFirst = body.newestFirst !== false;
    try {
      const out = resolveEmbedderManager().startWindowBuild({ tier, dbPath: metaDbPath, maxWords, newestFirst });
      const statusCode = out && out.ok
        ? 200
        : (out && out.code === 'MODEL_NOT_INSTALLED' ? 409 : (out && out.code === 'ECHO_INDEX_MISSING' ? 503 : 400));
      sendJson(res, statusCode, Object.assign({}, out, { ms: Date.now() - t0 }));
    } catch (e) {
      const statusCode = e && e.code === 'UNKNOWN_EMBEDDER_TIER' ? 400 : 500;
      sendJson(res, statusCode, { ok: false, started: false, code: (e && e.code) || 'EMBEDDER_BUILD_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
    }
    return true;
  }

  // ── 15. ECHO 4.5 最近真实回合三段回执 / 事件世界诊断 / 主题现状卡只读接口 ──
  if (p === '/api/echo/last-turn-receipt') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    const sessionId = String(url.searchParams.get('sessionId') || '').trim() || undefined;
    const receipt = (echoKernel && typeof echoKernel.getLastTurnReceipt === 'function')
      ? echoKernel.getLastTurnReceipt({ sessionId })
      : getLastTurnEchoReceipt({ sessionId });
    if (!receipt || receipt.available !== true) {
      sendJson(res, 200, {
        ok: true,
        available: false,
        reason: (receipt && receipt.reason) || 'no_turn_recorded',
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }
    sendJson(res, 200, Object.assign({ ok: true }, receipt, { ms: Date.now() - t0 }), isHead);
    return true;
  }

  if (p === '/api/echo/event-diagnose') {
    const body = await guardPost(req, res, url, deps, { method });
    if (!body) return true;
    const mentions = Array.isArray(body.mentions) ? body.mentions : [];
    const requests = Array.isArray(body.requests) ? body.requests : [];
    const diagOpts = {};
    if (typeof body.question === 'string') diagOpts.question = body.question;
    if (body.causalCounts && typeof body.causalCounts === 'object' && !Array.isArray(body.causalCounts)) {
      diagOpts.causalCounts = body.causalCounts;
    }
    if (body.worldOptions && typeof body.worldOptions === 'object' && !Array.isArray(body.worldOptions)) {
      diagOpts.worldOptions = body.worldOptions;
    }
    try {
      const diag = diagnoseEventSidecar(mentions, requests, diagOpts);
      sendJson(res, 200, Object.assign({ ok: true }, diag, { ms: Date.now() - t0 }));
    } catch (e) {
      sendJson(res, 400, { ok: false, code: 'EVENT_DIAGNOSE_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 });
    }
    return true;
  }

  if (p === '/api/echo/topic-card') {
    if (!isGetOrHead) return rejectMethod(res, 'GET');
    if (!checkAuth(req, res, url, deps)) return true;
    if (deps && deps.authorized === false) {
      const denied = buildTopicCardFromLedger([], { authorized: false });
      sendJson(res, 401, Object.assign({}, denied, { ms: Date.now() - t0 }), isHead);
      return true;
    }
    const topic = String(url.searchParams.get('topic') || '').trim() || null;
    const limit = clampInt(url.searchParams.get('limit'), 500, 1, 1000);
    // 严格由服务端上下文决定 viewer，绝不信任调用方 query 提权。
    const hasServerViewer = Boolean(deps && Object.prototype.hasOwnProperty.call(deps, 'viewer'));
    const viewer = hasServerViewer
      ? resolveViewerOrDefault(deps.viewer)
      : (deps && deps.auth && typeof deps.auth.ok === 'function'
        ? { role: 'owner', scene: 'direct' }
        : resolveViewerOrDefault(null));

    const opened = openReadonlyMeta(deps, metaDbPath);
    if (!opened.store) {
      sendJson(res, 200, {
        ok: true,
        available: false,
        source: 'mo_ledger',
        readOnly: true,
        topic,
        code: opened.code || 'ECHO_INDEX_MISSING',
        counts: { active: 0, proposed: 0, withdrawn: 0, unresolved: 0, conflict: 0 },
        items: [],
        ms: Date.now() - t0,
      }, isHead);
      return true;
    }
    try {
      const db = opened.store.db;
      const hasLedger = Boolean(db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='mo_ledger'").get());
      if (!hasLedger) {
        sendJson(res, 200, {
          ok: true,
          available: false,
          source: 'mo_ledger',
          readOnly: true,
          topic,
          counts: { active: 0, proposed: 0, withdrawn: 0, unresolved: 0, conflict: 0 },
          items: [],
          ms: Date.now() - t0,
        }, isHead);
        return true;
      }
      const hasVis = Boolean(db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name='mo_ledger_visibility'").get());
      const sql = 'SELECT m.row_id, m.t, m.type, m.text, m.by, m.ref, m.feel, '+ledgerSupersededSql(db)+
        (hasVis ? ', v.audience, v.scene FROM mo_ledger m LEFT JOIN mo_ledger_visibility v ON v.row_id = m.row_id'
          : ' FROM mo_ledger m')+' ORDER BY m.row_id DESC LIMIT ?';
      const rawRows = db.prepare(sql).all(limit).reverse();
      const nonOwner = !isPrivilegedViewer(viewer);
      const authorizedRows = [];
      for (const r of rawRows) {
        const policyRow = { audience: r.audience || 'self', scene: r.scene || 'direct' };
        if (!allowed(policyRow, viewer)) continue;
        authorizedRows.push({
          rowId: Number(r.row_id),superseded:r.superseded===1,
          t: r.t,
          type: r.type,
          text: nonOwner ? redactForViewer(r.text, viewer) : r.text,
          ref: nonOwner && typeof r.ref === 'string' && r.ref.startsWith('file:') ? redactForViewer(r.ref, viewer) : r.ref,
          feel: nonOwner && r.feel != null ? redactForViewer(r.feel, viewer) : r.feel,
        });
      }
      const supersededMap=new Set(authorizedRows.filter(x=>x.superseded).map(x=>x.rowId));
      const card = buildTopicCardFromLedger(authorizedRows, {
        authorized: true,
        topic,
        supersededMap,
      });
      // P1-1: Attach read-only Durability Lattice overlay (strictly grantsPermission: false, never leaks denied IDs)
      let durabilityOverlay = null;
      try {
        const atParam = url.searchParams.has('at')?Number(url.searchParams.get('at')):NaN;
        const overlayAt = Number.isSafeInteger(atParam) && atParam>=0 ? atParam : Date.now();
        const resolvedTopic = topic || 'general';
        const overlayRecords = [];
        for (const r of authorizedRows) {
          const rid = `mo-${r.rowId}`;
          const isRetired = supersededMap.has(Number(r.rowId));
          if (isRetired) continue;
          const isStable = r.type === 'fact' || r.type === 'rule' || r.type === 'constraint';
          if (isStable) {
            overlayRecords.push({
              id: rid,
              topic: resolvedTopic,
              slice: 'default',
              durability: 'stable',
              action: 'assert',
              start: Number.isSafeInteger(Number(r.t)) ? Number(r.t) : (Date.parse(r.t)||0),
              end: null,
              value: { rowId: r.rowId, type: r.type || 'fact' },
            });
          }
        }
        if (overlayRecords.length > 0) {
          durabilityOverlay = resolveDurabilityOverlay(overlayRecords, {
            topic: resolvedTopic,
            at: overlayAt,
            slice: 'default',
          });
        } else {
          durabilityOverlay = resolveDurabilityOverlay([], {
            topic: resolvedTopic,
            at: overlayAt,
            slice: 'default',
          });
        }
      } catch {
        durabilityOverlay = null;
      }
      sendJson(res, 200, Object.assign({}, card, { available: true, ...(durabilityOverlay ? { durabilityOverlay } : {}), ms: Date.now() - t0 }), isHead);
      return true;
    } catch (e) {
      sendJson(res, 500, { ok: false, code: 'TOPIC_CARD_FAILED', error: sanitizeErrorText(e), ms: Date.now() - t0 }, isHead);
      return true;
    } finally {
      if (opened.owned && opened.store) { try { opened.store.close(); } catch {} }
    }
  }

  return false;
}
