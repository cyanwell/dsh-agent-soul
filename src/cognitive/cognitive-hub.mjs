// src/cognitive/cognitive-hub.mjs —— 原生一等「认知哨兵内核」（DejaVu 3.0 × HMM 观察窗双引擎融合）
//
// 核心能力：
//   1. 发行包 100% 自包含（0 静态 import plugins/，全部 SQLite 访问走 src/db/engine.mjs 唯一入口）；
//   2. 单实例无缝共享：优先复用 pluginHost 已激活的 'dejavu' 服务与 Core 全局 hmmTracker / hmmDispatcher，
//      同时保留 /api/p/dejavu/*、/api/dejavu/* 与 /api/echo/hmm/* 100% 向后兼容；
//   3. HMM 隐马尔可夫观察窗认知状态解码：基于真实 turn / windowState / topicShifts / ephemeralWeight /
//      activeChain 特征解码 5 态认知状态（idle / exploring / focused / transitioning / recall_ready）及
//      归一化概率分布与近期跃迁轨迹；
//   4. 双引擎加权融合召回：将当前 HMM 认知状态、活跃词袋与推理链上下文自动加权融入 DejaVu 既视感
//      打分（返回 baseScore / hmmContextBoost / finalScore / matchedState / matchedTerms / riskHints）；
//   5. 统一时间线与采纳/忽略反馈闭环：持久化写入 DejaVu belief_events 并联动 HMM 图节点 ack。

import fs from 'node:fs';
import path from 'node:path';
import { openDatabase, openExternalReadonly, configureConnection } from '../db/engine.mjs';
import { openMetaStore } from '../db/index.mjs';
import { resolveMetaDbPath as resolveCoreMetaDbPath } from '../db/meta-path.mjs';
import { createEchoGraphHmmTracker, extractTopicTerms } from '../db/echo-graph-hmm.mjs';

export const COGNITIVE_STATES = Object.freeze([
  'idle',
  'exploring',
  'focused',
  'transitioning',
  'recall_ready',
]);

const VEC_DIM = 512;
const DEJAVU_THRESH_DEFAULTS = Object.freeze({
  t0: 2.0,
  alpha: 1.4,
  tMaxStatus: 3.5,
  tMaxBelief: 4.5,
  halfLifeDays: 21,
  warnRatio: 0.5,
});

const RISK_PATTERN = /(?:踩坑|避坑|注意|警告|禁止|不要|失败|报错|崩溃|异常|回退|死锁|超时|谨慎|红线|漏洞|污染|误杀|风险|隐患|pitfall|warning|error|avoid|regression|forbid)/i;
const MAX_LOCAL_EVENTS = 160;
const MAX_HMM_BOOST = 0.25;

function nowIso() {
  return new Date().toISOString();
}

function round4(n) {
  return Math.round((Number(n) || 0) * 10000) / 10000;
}

function sanitizePathLabel(p) {
  const s = String(p || '').trim();
  if (!s) return null;
  return path.basename(s);
}

function sanitizeErrorText(err) {
  return String((err && err.message) || err || 'unknown error')
    .replace(/[A-Za-z]:\\[^\s"',;)]+/g, '<path>')
    .replace(/\/(?:Users|home)\/[^\s"',;)]+/g, '<path>')
    .slice(0, 220);
}

function blobToVec(blob) {
  if (!blob) return null;
  const u8 = blob instanceof Uint8Array ? blob : new Uint8Array(blob);
  if (u8.byteLength !== VEC_DIM * 4) return null;
  const copy = new ArrayBuffer(VEC_DIM * 4);
  new Uint8Array(copy).set(u8);
  return new Float32Array(copy);
}

function dotVec(a, b) {
  if (!a || !b || a.length !== b.length) return 0;
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i] * b[i];
  return s;
}

function computeThreshold(cardKind, confirmCount, cfg = DEJAVU_THRESH_DEFAULTS) {
  const c = cfg || DEJAVU_THRESH_DEFAULTS;
  const tMax = cardKind === 'belief' ? (c.tMaxBelief ?? 4.5) : (c.tMaxStatus ?? 3.5);
  const raw = (c.t0 ?? 2.0) + (c.alpha ?? 1.4) * Math.log(1 + Math.max(0, Number(confirmCount) || 0));
  return Number(Math.min(tMax, raw).toFixed(4));
}

function formatDejaVuHint(card, score, cfg = DEJAVU_THRESH_DEFAULTS) {
  const c = cfg || DEJAVU_THRESH_DEFAULTS;
  const sc = Number(score || 0).toFixed(2);
  const dateTag = String(card.updatedAt || '').slice(0, 10) || '近期';
  const ptr = Array.isArray(card.evidencePtrs) && card.evidencePtrs[0] ? ` [${card.evidencePtrs[0]}]` : '';
  const T = computeThreshold(card.cardKind, card.confirmCount, c);

  let effConflict = Number(card.conflictScore) || 0;
  if (effConflict > 0 && card.lastConflictAt) {
    const days = Math.max(0, (Date.now() - Date.parse(card.lastConflictAt)) / 86400_000);
    if (Number.isFinite(days)) {
      effConflict = effConflict * Math.pow(0.5, days / (c.halfLifeDays || 21));
    }
  }
  const hasWarn = Boolean(card.pendingText) && effConflict >= (c.warnRatio || 0.5) * T;
  if (hasWarn) {
    const pPtr = card.pendingPtr ? ` [${card.pendingPtr}]` : ptr;
    return `[既视感] ${sc} · ${card.topic}（${dateTag}）：${card.currentText}｜待核(${effConflict.toFixed(1)}/${T.toFixed(1)})：${card.pendingText}${pPtr}`;
  }
  return `[既视感] ${sc} · ${card.topic}（${dateTag}）：${card.currentText}${ptr}`;
}

function ensureNativeDejaVuTables(db) {
  db.exec(`
    CREATE TABLE IF NOT EXISTS belief_cards (
      card_id           TEXT PRIMARY KEY,
      topic             TEXT NOT NULL,
      scope             TEXT NOT NULL,
      card_kind         TEXT NOT NULL DEFAULT 'status',
      status            TEXT NOT NULL DEFAULT 'active',
      current_text      TEXT NOT NULL,
      updated_at        TEXT NOT NULL,
      confirm_count     INTEGER NOT NULL DEFAULT 1,
      conflict_score    REAL NOT NULL DEFAULT 0.0,
      last_conflict_at  TEXT,
      pending_text      TEXT NOT NULL DEFAULT '',
      pending_ptr       TEXT NOT NULL DEFAULT '',
      evidence_ptrs     TEXT NOT NULL DEFAULT '[]',
      last_session_id   TEXT NOT NULL DEFAULT '',
      last_recalled_at  TEXT,
      cls_vec           BLOB
    );
    CREATE INDEX IF NOT EXISTS bc_status ON belief_cards (status);
    CREATE TABLE IF NOT EXISTS belief_events (
      id           INTEGER PRIMARY KEY AUTOINCREMENT,
      at           TEXT NOT NULL,
      session_id   TEXT NOT NULL,
      card_id      TEXT NOT NULL,
      raw_relation TEXT NOT NULL,
      eff_relation TEXT NOT NULL,
      hardness     TEXT NOT NULL,
      delta_score  REAL NOT NULL,
      score_after  REAL NOT NULL,
      threshold    REAL NOT NULL,
      action       TEXT NOT NULL,
      candidate    TEXT NOT NULL DEFAULT '',
      trigger_ptr  TEXT NOT NULL DEFAULT ''
    );
    CREATE INDEX IF NOT EXISTS be_at ON belief_events (id DESC);
  `);
}

function parsePtrs(raw) {
  if (Array.isArray(raw)) return raw.map(String).filter(Boolean).slice(0, 5);
  try {
    const arr = JSON.parse(String(raw || '[]'));
    return Array.isArray(arr) ? arr.map(String).filter(Boolean).slice(0, 5) : [];
  } catch {
    return [];
  }
}

function hydrateCardRow(row, includeVec = false) {
  if (!row) return null;
  const out = {
    cardId: row.card_id,
    topic: row.topic,
    scope: row.scope,
    cardKind: row.card_kind === 'belief' ? 'belief' : 'status',
    status: row.status === 'archived' ? 'archived' : 'active',
    currentText: row.current_text,
    updatedAt: row.updated_at,
    confirmCount: Number(row.confirm_count) || 1,
    conflictScore: Number(row.conflict_score) || 0,
    lastConflictAt: row.last_conflict_at || null,
    pendingText: row.pending_text || '',
    pendingPtr: row.pending_ptr || '',
    evidencePtrs: parsePtrs(row.evidence_ptrs),
    lastSessionId: row.last_session_id || '',
    lastRecalledAt: row.last_recalled_at || null,
    hasVec: Boolean(row.cls_vec && row.cls_vec.byteLength === VEC_DIM * 4),
  };
  if (includeVec) out.vec = blobToVec(row.cls_vec);
  return out;
}

function queryActiveCards(db, includeVec = false) {
  const cols = 'card_id, topic, scope, card_kind, status, current_text, updated_at, confirm_count, conflict_score, last_conflict_at, pending_text, pending_ptr, evidence_ptrs, last_session_id, last_recalled_at, cls_vec';
  const rows = db.prepare(`SELECT ${cols} FROM belief_cards WHERE status = 'active' ORDER BY updated_at DESC, card_id ASC`).all();
  return rows.map((r) => hydrateCardRow(r, includeVec));
}

function querySingleCard(db, cardId) {
  const row = db.prepare('SELECT * FROM belief_cards WHERE card_id = ?').get(String(cardId || ''));
  return hydrateCardRow(row, false);
}

function queryBeliefEvents(db, limit = 80) {
  const lim = Math.max(1, Math.min(300, Number(limit) || 80));
  return db.prepare('SELECT * FROM belief_events ORDER BY id DESC LIMIT ?').all(lim).map((r) => ({
    id: Number(r.id),
    at: r.at,
    sessionId: r.session_id,
    cardId: r.card_id,
    rawRelation: r.raw_relation,
    effRelation: r.eff_relation,
    hardness: r.hardness,
    deltaScore: Number(r.delta_score),
    scoreAfter: Number(r.score_after),
    threshold: Number(r.threshold),
    action: r.action,
    candidate: r.candidate,
    triggerPtr: r.trigger_ptr,
  }));
}

function insertBeliefEvent(db, ev) {
  db.prepare(`
    INSERT INTO belief_events (
      at, session_id, card_id, raw_relation, eff_relation, hardness,
      delta_score, score_after, threshold, action, candidate, trigger_ptr
    ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
  `).run(
    String(ev.at || nowIso()),
    String(ev.sessionId || '').slice(0, 120),
    String(ev.cardId || '').slice(0, 80),
    String(ev.rawRelation || 'none'),
    String(ev.effRelation || 'none'),
    String(ev.hardness || 'stated'),
    Number(ev.deltaScore ?? 0) || 0,
    Number(ev.scoreAfter ?? 0) || 0,
    Number(ev.threshold ?? 0) || 0,
    String(ev.action || 'skip'),
    String(ev.candidate || '').slice(0, 100),
    String(ev.triggerPtr || '').slice(0, 120),
  );
}

function safeReadJsonFile(file) {
  try {
    if (!file || !fs.existsSync(file)) return null;
    const raw = fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '');
    const obj = JSON.parse(raw);
    return obj && typeof obj === 'object' && !Array.isArray(obj) ? obj : null;
  } catch {
    return null;
  }
}

function dbHasBeliefCards(filePath) {
  if (!filePath || !fs.existsSync(filePath)) return false;
  let db = null;
  try {
    db = openExternalReadonly(filePath);
    const row = db.prepare("SELECT 1 AS ok FROM sqlite_master WHERE type='table' AND name='belief_cards' LIMIT 1").get();
    return Boolean(row && row.ok);
  } catch {
    return false;
  } finally {
    try { if (db) db.close(); } catch {}
  }
}

function resolveDefaultDejaVuDbPath({ pluginDataDir, graphPath }) {
  const cfg = pluginDataDir ? safeReadJsonFile(path.join(pluginDataDir, 'config.json')) : null;
  if (cfg && cfg.dbPath && String(cfg.dbPath).trim()) {
    return path.resolve(String(cfg.dbPath).trim());
  }
  if (graphPath && dbHasBeliefCards(graphPath)) {
    return graphPath;
  }
  const dir = pluginDataDir || (graphPath ? path.dirname(graphPath) : '');
  return dir ? path.resolve(dir, 'dejavu.db') : '';
}

/**
 * 轻量中英混合词元提取（用于无本地 BGE 模型时的词面回退打分与 HMM 主题共振匹配）。
 */
function tokenizeForFusion(text) {
  const s = String(text || '').toLowerCase();
  const tokens = new Set();

  const latin = s.match(/[a-z0-9][a-z0-9_.:/-]{1,31}/g) || [];
  for (const w of latin) {
    if (w.length >= 2) tokens.add(w);
  }

  const hanRuns = s.match(/[\u4e00-\u9fa5]{2,}/g) || [];
  for (const run of hanRuns) {
    if (run.length <= 4) tokens.add(run);
    for (let i = 0; i < run.length - 1; i++) {
      tokens.add(run.slice(i, i + 2));
    }
    for (let i = 0; i < run.length - 2 && i < 24; i++) {
      tokens.add(run.slice(i, i + 3));
    }
  }

  try {
    for (const t of extractTopicTerms(s, { maxTerms: 32 })) {
      if (t) tokens.add(String(t).toLowerCase());
    }
  } catch {}

  return tokens;
}

function lexicalScoreCard(queryTokens, card) {
  if (!queryTokens || queryTokens.size === 0 || !card) return 0;
  const topicToks = tokenizeForFusion(card.topic || '');
  const textToks = tokenizeForFusion(card.currentText || '');
  const scopeToks = tokenizeForFusion(card.scope || '');
  const pendingToks = tokenizeForFusion(card.pendingText || '');

  let weightedHits = 0;
  for (const qt of queryTokens) {
    if (topicToks.has(qt)) weightedHits += 1.5;
    else if (textToks.has(qt)) weightedHits += 1.0;
    else if (scopeToks.has(qt)) weightedHits += 0.7;
    else if (pendingToks.has(qt)) weightedHits += 0.5;
  }
  if (weightedHits <= 0) return 0;

  const unionSize = Math.max(4, Math.min(queryTokens.size, 18));
  const rawCoverage = weightedHits / unionSize;
  const score = 0.88 * (1 - Math.exp(-1.15 * rawCoverage));
  return round4(Math.max(0, Math.min(0.88, score)));
}

function normalizeDistribution(rawScores) {
  const exps = {};
  let maxV = -Infinity;
  for (const k of COGNITIVE_STATES) {
    const v = Number(rawScores[k] ?? 0);
    if (v > maxV) maxV = v;
  }
  let sum = 0;
  for (const k of COGNITIVE_STATES) {
    const e = Math.exp((Number(rawScores[k] ?? 0) - maxV));
    exps[k] = e;
    sum += e;
  }
  const dist = {};
  let running = 0;
  for (let i = 0; i < COGNITIVE_STATES.length; i++) {
    const k = COGNITIVE_STATES[i];
    if (i === COGNITIVE_STATES.length - 1) {
      dist[k] = round4(Math.max(0, 1 - running));
    } else {
      const p = round4(exps[k] / (sum || 1));
      dist[k] = p;
      running += p;
    }
  }
  return dist;
}

function decodeHmmCognitiveState(sessionState) {
  if (!sessionState || !sessionState.exists || (Number(sessionState.turn) || 0) === 0) {
    const dist = {
      idle: 0.82,
      exploring: 0.08,
      focused: 0.04,
      transitioning: 0.03,
      recall_ready: 0.03,
    };
    return {
      state: 'idle',
      confidence: dist.idle,
      distribution: dist,
    };
  }

  const ws = String(sessionState.windowState || 'observing');
  const turn = Math.max(0, Number(sessionState.turn) || 0);
  const topicShifts = Math.max(0, Number(sessionState.topicShifts) || 0);
  const activeNodeCount = Math.max(0, Number(sessionState.activeNodeCount) || 0);
  const activeChain = sessionState.activeChain || null;
  const hotNodes = Array.isArray(sessionState.hotNodes) ? sessionState.hotNodes : [];
  const topWeight = hotNodes.length > 0 ? Math.max(0, Number(hotNodes[0].ephemeralWeight || hotNodes[0].totalScore || 0)) : 0;

  const logits = {
    idle: -1.8,
    exploring: 0.2,
    focused: 0.1,
    transitioning: -0.4,
    recall_ready: -0.2,
  };

  if (ws === 'loaded') {
    logits.recall_ready += 2.1;
    logits.focused += 0.9;
  } else if (ws === 'held') {
    logits.focused += 2.2;
    logits.recall_ready += 0.6;
    if (activeChain && Number(activeChain.turnsHeld || 0) >= 2) {
      logits.focused += 0.5;
    }
  } else if (ws === 'updated' || ws === 'unloaded') {
    logits.transitioning += 2.2;
    logits.exploring += 0.7;
    if (ws === 'updated') logits.recall_ready += 0.8;
  } else {
    logits.exploring += 1.6;
    if (turn >= 2 && activeNodeCount > 0) logits.focused += 0.6;
    if (topWeight >= 0.45) logits.recall_ready += 0.9;
  }

  if (topicShifts > 0) {
    logits.transitioning += Math.min(0.9, 0.35 * topicShifts);
  }
  if (activeChain) {
    logits.focused += 0.45;
    logits.recall_ready += 0.35;
    logits.idle -= 0.8;
  }
  if (activeNodeCount >= 3) {
    logits.focused += 0.25;
  }

  const distribution = normalizeDistribution(logits);
  let bestState = 'exploring';
  let bestProb = -1;
  for (const k of COGNITIVE_STATES) {
    if (distribution[k] > bestProb) {
      bestProb = distribution[k];
      bestState = k;
    }
  }

  return {
    state: bestState,
    confidence: bestProb,
    distribution,
  };
}

function mapActionToState(action) {
  const a = String(action || '').toLowerCase();
  if (a === 'loaded') return 'recall_ready';
  if (a === 'held') return 'focused';
  if (a === 'updated' || a === 'unloaded') return 'transitioning';
  if (a === 'observing') return 'exploring';
  return 'exploring';
}

function extractTransitionsFromSession(sessionState, limit = 20) {
  if (!sessionState || !sessionState.exists) return [];
  const sid = sessionState.sessionId;
  const list = [];

  if (Array.isArray(sessionState.pushHistory)) {
    let prevState = 'exploring';
    for (const p of sessionState.pushHistory) {
      if (!p) continue;
      const toState = mapActionToState(p.chainAction || 'loaded');
      list.push({
        id: `hmm:push:${sid}:${p.pushedAt || p.turn || list.length}`,
        at: p.pushedAt || sessionState.lastActiveAt || nowIso(),
        sessionId: sid,
        fromState: prevState,
        toState,
        chainAction: p.chainAction || 'loaded',
        stageVersion: p.stageVersion || 1,
        topicEpoch: sessionState.topicEpoch || 1,
        reason: p.chainAction === 'updated' ? 'stage-milestone-update' : 'threshold-reached',
        ptr: p.ptr || null,
        nodeId: p.nodeId || null,
        snippet: p.snippet ? String(p.snippet).slice(0, 140) : null,
        acknowledged: Boolean(p.acknowledged),
      });
      prevState = toState === 'recall_ready' ? 'focused' : toState;
    }
  }

  if (sessionState.lastUnloadedChain && sessionState.lastUnloadedChain.unloadedAt) {
    const u = sessionState.lastUnloadedChain;
    list.push({
      id: `hmm:unload:${sid}:${u.unloadedAt}`,
      at: u.unloadedAt,
      sessionId: sid,
      fromState: 'focused',
      toState: 'transitioning',
      chainAction: 'unloaded',
      stageVersion: u.stageVersion || 1,
      topicEpoch: sessionState.topicEpoch || 1,
      reason: u.reason || 'topic-shift-unload',
      ptr: u.primaryPtr || null,
      nodeId: u.primaryNodeId || null,
      snippet: null,
      acknowledged: false,
    });
  }

  if (Array.isArray(sessionState.deliveryHistory)) {
    for (const d of sessionState.deliveryHistory) {
      if (!d) continue;
      list.push({
        id: `hmm:deliv:${sid}:${d.at || d.recordedAt || list.length}`,
        at: d.at || d.recordedAt || sessionState.lastActiveAt || nowIso(),
        sessionId: sid,
        fromState: 'recall_ready',
        toState: d.delivered ? 'focused' : mapActionToState(d.chainAction),
        chainAction: d.chainAction || (d.delivered ? 'delivered' : 'suppressed'),
        stageVersion: d.stageVersion || 1,
        topicEpoch: sessionState.topicEpoch || 1,
        reason: d.reason || (d.delivered ? 'delivered' : 'skipped'),
        ptr: d.primaryPtr || null,
        nodeId: null,
        snippet: null,
        delivered: Boolean(d.delivered),
        host: d.host || sessionState.host || null,
      });
    }
  }

  list.sort((a, b) => String(b.at || '').localeCompare(String(a.at || '')));
  return list.slice(0, limit);
}

function normalizeFeedbackAction(raw) {
  const s = String(raw || '').trim().toLowerCase();
  if (s === 'adopt' || s === 'accept' || s === 'accepted' || s === 'useful' || s === 'confirm') return 'adopt';
  if (s === 'dismiss' || s === 'ignore' || s === 'ignored' || s === 'noise' || s === 'reject') return 'dismiss';
  return null;
}

/**
 * 创建原生一等「认知哨兵内核」（DejaVu 3.0 × HMM 观察窗融合门面）。
 */
export function createCognitiveHub(deps = {}) {
  const {
    dataDir = null,
    config = {},
    pluginHost = null,
    hmmTracker = null,
    hmmDispatcher = null,
    dejavu = null,
    metaDbPath = null,
    graphDbPath = null,
    readonly = false,
    bus = null,
    log = () => {},
  } = deps;

  let fallbackTracker = null;
  let ownedDejaVu = null;
  const localEvents = [];
  const fusionStats = {
    totalFusionQueries: 0,
    totalBoostedHits: 0,
    adoptedCount: 0,
    dismissedCount: 0,
  };

  function resolvePluginDejaVu() {
    if (!pluginHost || typeof pluginHost.getService !== 'function') return null;
    try { return pluginHost.getService('dejavu') || null; } catch { return null; }
  }

  function getHmmDispatcher() {
    if (hmmDispatcher) return hmmDispatcher;
    if (globalThis.__hmmActiveDispatcher) return globalThis.__hmmActiveDispatcher;
    return null;
  }

  function getHmmTracker() {
    const disp = getHmmDispatcher();
    if (disp && disp.tracker) return disp.tracker;
    if (hmmTracker) return hmmTracker;
    if (globalThis.__echoHmmTracker) return globalThis.__echoHmmTracker;
    if (!fallbackTracker) fallbackTracker = createEchoGraphHmmTracker();
    return fallbackTracker;
  }

  function resolvePaths() {
    let resolvedMeta = metaDbPath ? path.resolve(String(metaDbPath)) : null;
    if (!resolvedMeta) {
      try {
        const info = resolveCoreMetaDbPath(config || {});
        resolvedMeta = typeof info === 'string' ? info : (info && info.path ? info.path : null);
      } catch {
        resolvedMeta = null;
      }
      if (!resolvedMeta && (dataDir || (config && config.dataDir))) {
        resolvedMeta = path.resolve(String(dataDir || config.dataDir), 'meta.sqlite');
      }
    }
    let resolvedGraph = graphDbPath ? path.resolve(String(graphDbPath)) : null;
    if (!resolvedGraph) {
      const envGraph = String(process.env.SOUL_ECHO_GRAPH || '').trim();
      if (envGraph) resolvedGraph = path.resolve(envGraph);
      else if (config?.echoLive?.graphPath) resolvedGraph = path.resolve(String(config.echoLive.graphPath));
      else if (resolvedMeta) resolvedGraph = path.join(path.dirname(resolvedMeta), 'echo-graph.db');
    }
    return { metaPath: resolvedMeta || '', graphPath: resolvedGraph || '' };
  }

  function getDejaVu() {
    if (dejavu) return dejavu;
    const fromPlugin = resolvePluginDejaVu();
    if (fromPlugin) return fromPlugin;
    if (ownedDejaVu) return ownedDejaVu;

    const baseDataDir = dataDir || (config && config.dataDir) || '';
    const pluginDataDir = baseDataDir ? path.join(baseDataDir, 'plugins', 'dejavu', 'data') : '';
    const { metaPath, graphPath } = resolvePaths();
    const dbPath = resolveDefaultDejaVuDbPath({ pluginDataDir, graphPath });

    ownedDejaVu = { engine: null, worker: null, continuity: null, dbPath, metaPath };
    return ownedDejaVu;
  }

  function openDejaVuDb(dbPath, mode = 'readonly') {
    if (!dbPath) return null;
    const isReadonly = mode !== 'readwrite';
    if (isReadonly && !fs.existsSync(dbPath)) return null;
    try {
      if (!isReadonly) {
        fs.mkdirSync(path.dirname(dbPath), { recursive: true });
      }
      const db = isReadonly ? openExternalReadonly(dbPath) : openDatabase(dbPath, { readOnly: false });
      configureConnection(db, { readOnly: isReadonly });
      if (!isReadonly) ensureNativeDejaVuTables(db);
      return db;
    } catch (e) {
      try { log('[cognitive] 打开既视感数据库跳过：' + sanitizeErrorText(e), 'warn'); } catch {}
      return null;
    }
  }

  function hasTable(db, name) {
    try {
      const r = db.prepare("SELECT 1 AS ok FROM sqlite_master WHERE type='table' AND name=? LIMIT 1").get(String(name));
      return Boolean(r && r.ok);
    } catch {
      return false;
    }
  }

  function pushLocalEvent(ev) {
    const rec = {
      id: `cog:${Date.now().toString(36)}:${localEvents.length + 1}`,
      at: nowIso(),
      ...ev,
    };
    localEvents.push(rec);
    if (localEvents.length > MAX_LOCAL_EVENTS) {
      localEvents.splice(0, localEvents.length - MAX_LOCAL_EVENTS);
    }
    return rec;
  }

  function buildHmmSnapshot(sessionId = null) {
    const tracker = getHmmTracker();
    const allListed = tracker && typeof tracker.listSessions === 'function'
      ? (tracker.listSessions() || { count: 0, sessions: [] })
      : { count: 0, sessions: [] };
    const sessionsList = Array.isArray(allListed.sessions) ? allListed.sessions : [];

    let targetSid = sessionId ? String(sessionId).trim() : '';
    let sessionState = null;
    if (targetSid && tracker && typeof tracker.getSessionState === 'function') {
      sessionState = tracker.getSessionState(targetSid);
      if (!sessionState.exists && sessionsList.length > 0 && !sessionId) {
        targetSid = sessionsList[0].sessionId;
        sessionState = tracker.getSessionState(targetSid);
      }
    } else if (sessionsList.length > 0 && tracker && typeof tracker.getSessionState === 'function') {
      targetSid = sessionsList[0].sessionId;
      sessionState = tracker.getSessionState(targetSid);
    }

    const decoded = decodeHmmCognitiveState(sessionState);
    const transitions = extractTransitionsFromSession(sessionState, 20);

    let totalPushes = 0;
    let totalAcks = 0;
    let totalTopicShifts = 0;
    const activeSessions = sessionsList.slice(0, 16).map((s) => {
      totalPushes += Number(s.totalPushes) || 0;
      totalAcks += Number(s.totalAcks) || 0;
      totalTopicShifts += Number(s.topicShifts) || 0;
      const stFull = tracker.getSessionState(s.sessionId);
      const dec = decodeHmmCognitiveState(stFull);
      return {
        sessionId: s.sessionId,
        host: s.host || 'native',
        state: dec.state,
        confidence: dec.confidence,
        windowState: s.windowState || 'observing',
        turn: Number(s.turn) || 0,
        topicEpoch: Number(s.topicEpoch) || 0,
        topicShifts: Number(s.topicShifts) || 0,
        activeNodeCount: Number(s.activeNodeCount) || 0,
        activeTopicTerms: Array.isArray(s.activeTopicTerms) ? s.activeTopicTerms.slice(0, 8) : [],
        hasActiveChain: Boolean(s.activeChain),
        lastActiveAt: s.lastActiveAt || null,
      };
    });

    return {
      sessionId: (sessionState && sessionState.exists) ? sessionState.sessionId : (targetSid || null),
      state: decoded.state,
      windowState: (sessionState && sessionState.windowState) || 'observing',
      confidence: decoded.confidence,
      distribution: decoded.distribution,
      turn: (sessionState && Number(sessionState.turn)) || 0,
      topicEpoch: (sessionState && Number(sessionState.topicEpoch)) || 0,
      topicShifts: (sessionState && Number(sessionState.topicShifts)) || 0,
      activeTopicTerms: (sessionState && Array.isArray(sessionState.activeTopicTerms)) ? sessionState.activeTopicTerms.slice(0, 20) : [],
      activeNodeCount: (sessionState && Number(sessionState.activeNodeCount)) || 0,
      activeChain: (sessionState && sessionState.activeChain) || null,
      hotNodes: (sessionState && Array.isArray(sessionState.hotNodes)) ? sessionState.hotNodes.slice(0, 10) : [],
      transitions,
      activeSessions,
      totals: {
        sessions: sessionsList.length,
        totalPushes,
        totalAcks,
        totalTopicShifts,
      },
    };
  }

  function readDejaVuSnapshot(limit = 12) {
    const dv = getDejaVu();
    const engine = dv && dv.engine ? dv.engine : null;
    const dbPath = dv && dv.dbPath ? dv.dbPath : '';
    const counts = { active: 0, archived: 0, seeds: 0, events: 0, feedbacks: 0 };
    let recentCards = [];

    const db = openDejaVuDb(dbPath, 'readonly');
    if (db) {
      try {
        if (hasTable(db, 'belief_cards')) {
          counts.active = Number(db.prepare("SELECT COUNT(*) n FROM belief_cards WHERE status='active'").get()?.n) || 0;
          counts.archived = Number(db.prepare("SELECT COUNT(*) n FROM belief_cards WHERE status='archived'").get()?.n) || 0;
          const allActive = queryActiveCards(db, false);
          recentCards = allActive.slice(0, Math.max(1, Math.min(40, Number(limit) || 12))).map((c) => ({
            ...c,
            threshold: computeThreshold(c.cardKind, c.confirmCount, engine?.cfg),
            isRisk: Boolean(c.pendingText || c.conflictScore > 0 || RISK_PATTERN.test(`${c.topic} ${c.currentText} ${c.scope}`)),
          }));
        }
        if (hasTable(db, 'topic_seeds')) {
          counts.seeds = Number(db.prepare('SELECT COUNT(*) n FROM topic_seeds').get()?.n) || 0;
        }
        if (hasTable(db, 'belief_events')) {
          counts.events = Number(db.prepare('SELECT COUNT(*) n FROM belief_events').get()?.n) || 0;
          counts.feedbacks = Number(db.prepare("SELECT COUNT(*) n FROM belief_events WHERE action IN ('feedback_adopt', 'feedback_dismiss')").get()?.n) || 0;
        }
      } finally {
        try { db.close(); } catch {}
      }
    }

    const engStatus = engine && typeof engine.status === 'function' ? engine.status() : null;
    const safeEngineStatus = engStatus
      ? {
        ready: Boolean(engStatus.ready),
        device: engStatus.device || 'unloaded',
        dbFile: sanitizePathLabel(engStatus.dbPath || dbPath),
        activeCardsLoaded: Number(engStatus.activeCardsLoaded) || 0,
        params: engStatus.params || null,
      }
      : {
        ready: false,
        device: 'lexical-native',
        dbFile: sanitizePathLabel(dbPath),
        activeCardsLoaded: counts.active,
        params: null,
      };

    return {
      ready: Boolean((engStatus && engStatus.ready) || counts.active > 0),
      sharedWithPluginHost: Boolean(dv && resolvePluginDejaVu() === dv),
      engine: safeEngineStatus,
      counts,
      stats: (engStatus && engStatus.stats) || {
        totalQueries: fusionStats.totalFusionQueries,
        totalHits: fusionStats.totalBoostedHits,
        totalFiltered: 0,
        totalCooled: 0,
        lastMs: null,
      },
      recentCards,
    };
  }

  async function overview({ sessionId = null, limit = 12 } = {}) {
    const hmm = buildHmmSnapshot(sessionId);
    const dvSnap = readDejaVuSnapshot(limit);
    const scoringMode = dvSnap.engine && dvSnap.engine.ready ? 'vector+hmm' : 'lexical+hmm';

    return {
      ok: true,
      generatedAt: nowIso(),
      hmm,
      dejavu: dvSnap,
      fusion: {
        enabled: true,
        scoringMode,
        maxContextBoost: MAX_HMM_BOOST,
        totalFusionQueries: fusionStats.totalFusionQueries,
        totalBoostedHits: fusionStats.totalBoostedHits,
        feedbackStats: {
          adopted: fusionStats.adoptedCount,
          dismissed: fusionStats.dismissedCount,
        },
      },
    };
  }

  async function query({ text = '', sessionId = null, topK = 5, dryRun = true } = {}) {
    const t0 = Date.now();
    const rawText = String(text ?? '').trim();
    if (!rawText) {
      return { ok: false, status: 400, code: 'EMPTY_TEXT', message: '查询文本 text 不能为空' };
    }
    const k = Math.max(1, Math.min(20, Math.floor(Number(topK) || 5)));
    fusionStats.totalFusionQueries += 1;

    const hmm = buildHmmSnapshot(sessionId);
    const dv = getDejaVu();
    const engine = dv && dv.engine ? dv.engine : null;
    const dbPath = dv && dv.dbPath ? dv.dbPath : '';

    let activeCards = [];
    const db = openDejaVuDb(dbPath, 'readonly');
    if (db) {
      try {
        if (hasTable(db, 'belief_cards')) {
          activeCards = queryActiveCards(db, true);
        }
      } finally {
        try { db.close(); } catch {}
      }
    }

    let queryVec = null;
    let scoringMode = 'lexical+hmm';
    const hasVectorCards = activeCards.some((c) => c.vec && c.vec.length === VEC_DIM);
    if (engine && hasVectorCards && typeof engine.embedCls === 'function') {
      const engSt = typeof engine.status === 'function' ? engine.status() : null;
      if (engSt && engSt.ready) {
        try {
          const vecs = await engine.embedCls([rawText.slice(0, 512)], true);
          if (Array.isArray(vecs) && vecs[0] && vecs[0].length === VEC_DIM) {
            queryVec = vecs[0];
            scoringMode = 'vector+hmm';
          }
        } catch {
          queryVec = null;
          scoringMode = 'lexical+hmm';
        }
      }
    }

    const hmmTermSet = new Set();
    for (const term of (hmm.activeTopicTerms || [])) {
      const clean = String(term || '').trim().toLowerCase();
      if (clean.length >= 2) hmmTermSet.add(clean);
    }
    if (hmm.activeChain && Array.isArray(hmm.activeChain.sourceTerms)) {
      for (const term of hmm.activeChain.sourceTerms) {
        const clean = String(term || '').trim().toLowerCase();
        if (clean.length >= 2) hmmTermSet.add(clean);
      }
    }
    if (hmm.activeChain && hmm.activeChain.snippet) {
      for (const term of tokenizeForFusion(hmm.activeChain.snippet)) {
        if (term.length >= 2) hmmTermSet.add(term);
      }
    }

    const queryTokens = tokenizeForFusion(rawText);
    const scored = [];

    for (const card of activeCards) {
      const cardCorpus = `${card.topic} ${card.currentText} ${card.scope} ${card.pendingText || ''}`;
      const cardCorpusLower = cardCorpus.toLowerCase();
      const cardTokens = tokenizeForFusion(cardCorpus);
      const isRisk = Boolean(card.pendingText || (Number(card.conflictScore) || 0) > 0 || RISK_PATTERN.test(cardCorpus));

      let baseScore = 0;
      if (queryVec && card.vec && card.vec.length === VEC_DIM) {
        baseScore = round4(Math.max(0, dotVec(queryVec, card.vec)));
      } else {
        baseScore = lexicalScoreCard(queryTokens, card);
      }

      const matchedTerms = [];
      for (const ht of hmmTermSet) {
        if (cardTokens.has(ht) || cardCorpusLower.includes(ht)) {
          matchedTerms.push(ht);
          if (matchedTerms.length >= 8) break;
        }
      }

      let boost = 0;
      const boostReasons = [];

      if (matchedTerms.length > 0) {
        const termBoost = Math.min(0.14, 0.05 + 0.03 * matchedTerms.length);
        boost += termBoost;
        boostReasons.push('hmm_topic_resonance');
      }

      const st = hmm.state;
      if (st !== 'idle') {
        const relevantEnough = baseScore >= 0.14 || matchedTerms.length > 0;
        if (relevantEnough && (st === 'transitioning' || st === 'exploring')) {
          if (isRisk) {
            boost += 0.07;
            boostReasons.push(`state_${st}_risk_guard`);
          } else if (card.cardKind === 'belief') {
            boost += 0.04;
            boostReasons.push(`state_${st}_belief_prior`);
          }
        } else if (relevantEnough && (st === 'focused' || st === 'recall_ready')) {
          if (matchedTerms.length > 0 || Number(card.confirmCount || 0) >= 2) {
            boost += 0.05;
            boostReasons.push(`state_${st}_alignment`);
          }
          if (hmm.activeChain && hmm.activeChain.primaryPtr && Array.isArray(card.evidencePtrs) && card.evidencePtrs.includes(hmm.activeChain.primaryPtr)) {
            boost += 0.06;
            boostReasons.push('active_chain_ptr_match');
          }
        }
      }

      const hmmContextBoost = round4(Math.min(MAX_HMM_BOOST, boost));
      const finalScore = round4(Math.min(1.0, baseScore + hmmContextBoost));
      if (finalScore < 0.05) continue;

      const matchedState = hmmContextBoost > 0 ? hmm.state : null;
      const hint = formatDejaVuHint(card, finalScore, engine?.cfg);
      scored.push({
        cardId: card.cardId,
        topic: card.topic,
        scope: card.scope,
        cardKind: card.cardKind,
        currentText: card.currentText,
        pendingText: card.pendingText || '',
        conflictScore: Number(card.conflictScore) || 0,
        threshold: computeThreshold(card.cardKind, card.confirmCount, engine?.cfg),
        confirmCount: Number(card.confirmCount) || 1,
        evidencePtrs: Array.isArray(card.evidencePtrs) ? card.evidencePtrs : [],
        baseScore,
        hmmContextBoost,
        finalScore,
        matchedState,
        matchedTerms,
        boostReasons,
        isRisk,
        hint,
        updatedAt: card.updatedAt || null,
      });
    }

    scored.sort((a, b) => (b.finalScore - a.finalScore) || (b.hmmContextBoost - a.hmmContextBoost) || (b.baseScore - a.baseScore));
    const matches = scored.slice(0, k);
    const boostedMatches = matches.filter((m) => m.hmmContextBoost > 0);
    if (boostedMatches.length > 0) fusionStats.totalBoostedHits += 1;

    const riskHints = matches
      .filter((m) => m.isRisk)
      .slice(0, 4)
      .map((m) => ({
        cardId: m.cardId,
        topic: m.topic,
        severity: (m.pendingText && m.conflictScore >= 0.5 * m.threshold) ? 'high' : 'medium',
        matchedState: m.matchedState,
        summary: m.pendingText
          ? `${m.topic}：${m.currentText}（待核冲突：${m.pendingText}）`
          : `${m.topic}：${m.currentText}`,
        hint: m.hint,
      }));

    const experienceHints = matches.slice(0, 4).map((m) => ({
      cardId: m.cardId,
      topic: m.topic,
      finalScore: m.finalScore,
      hmmContextBoost: m.hmmContextBoost,
      matchedState: m.matchedState,
      hint: m.hint,
    }));

    if (!dryRun && !readonly && dbPath && matches.length > 0) {
      const rwDb = openDejaVuDb(dbPath, 'readwrite');
      if (rwDb) {
        try {
          rwDb.prepare('UPDATE belief_cards SET last_recalled_at = ? WHERE card_id = ?').run(nowIso(), String(matches[0].cardId));
        } finally {
          try { rwDb.close(); } catch {}
        }
      }
    }

    if (matches.length > 0) {
      const top = matches[0];
      pushLocalEvent({
        source: 'cognitive',
        eventType: top.hmmContextBoost > 0 ? 'fusion_recall_boosted' : 'fusion_recall',
        sessionId: sessionId || hmm.sessionId || null,
        state: hmm.state,
        title: `既视感融合命中 · ${top.topic}`,
        summary: top.hint,
        cardId: top.cardId,
        ptr: top.evidencePtrs[0] || null,
        metadata: {
          scoringMode,
          baseScore: top.baseScore,
          hmmContextBoost: top.hmmContextBoost,
          finalScore: top.finalScore,
          matchedState: top.matchedState,
          matchedTerms: top.matchedTerms,
          matchCount: matches.length,
        },
      });
    }

    return {
      ok: true,
      query: rawText.slice(0, 400),
      sessionId: sessionId || hmm.sessionId || null,
      scoringMode,
      hmmContext: {
        sessionId: hmm.sessionId,
        state: hmm.state,
        windowState: hmm.windowState,
        confidence: hmm.confidence,
        distribution: hmm.distribution,
        activeTopicTerms: hmm.activeTopicTerms,
        hasActiveChain: Boolean(hmm.activeChain),
      },
      totalCandidates: activeCards.length,
      matches,
      riskHints,
      experienceHints,
      ms: Date.now() - t0,
    };
  }

  async function timeline({ sessionId = null, source = null, limit = 50 } = {}) {
    const lim = Math.max(1, Math.min(200, Math.floor(Number(limit) || 50)));
    const wantSource = source ? String(source).trim().toLowerCase() : null;
    const filterSid = sessionId ? String(sessionId).trim() : null;
    const events = [];

    if (!wantSource || wantSource === 'hmm') {
      const tracker = getHmmTracker();
      if (tracker) {
        const sids = filterSid
          ? [filterSid]
          : (tracker.listSessions?.()?.sessions || []).slice(0, 12).map((s) => s.sessionId);
        for (const sid of sids) {
          const st = tracker.getSessionState(sid);
          const trs = extractTransitionsFromSession(st, lim);
          for (const tr of trs) {
            events.push({
              id: tr.id,
              at: tr.at,
              source: 'hmm',
              eventType: `hmm:${tr.chainAction || 'transition'}`,
              sessionId: tr.sessionId,
              state: tr.toState,
              fromState: tr.fromState,
              title: `HMM 状态跃迁 ${tr.fromState} → ${tr.toState}`,
              summary: tr.snippet || `${tr.chainAction} (${tr.reason || 'observe'})`,
              cardId: null,
              ptr: tr.ptr || null,
              metadata: {
                chainAction: tr.chainAction,
                stageVersion: tr.stageVersion,
                topicEpoch: tr.topicEpoch,
                reason: tr.reason,
                acknowledged: Boolean(tr.acknowledged),
              },
            });
          }
        }
      }
    }

    if (!wantSource || wantSource === 'dejavu') {
      const dv = getDejaVu();
      const db = openDejaVuDb(dv && dv.dbPath, 'readonly');
      if (db) {
        try {
          if (hasTable(db, 'belief_events')) {
            const rows = queryBeliefEvents(db, lim * 2);
            for (const r of rows) {
              if (filterSid && r.sessionId && r.sessionId !== filterSid) continue;
              const isFb = r.action === 'feedback_adopt' || r.action === 'feedback_dismiss';
              events.push({
                id: `dejavu:ev:${r.id}`,
                at: r.at,
                source: 'dejavu',
                eventType: isFb ? r.action : `dejavu:${r.action || 'event'}`,
                sessionId: r.sessionId || null,
                state: null,
                title: isFb
                  ? `既视感反馈 · ${r.action === 'feedback_adopt' ? '已采纳' : '已忽略'}`
                  : `既视感演进 · ${r.action || 'event'}`,
                summary: r.candidate || `${r.cardId} (${r.effRelation || r.rawRelation})`,
                cardId: r.cardId || null,
                ptr: r.triggerPtr || null,
                metadata: {
                  rawRelation: r.rawRelation,
                  effRelation: r.effRelation,
                  hardness: r.hardness,
                  deltaScore: r.deltaScore,
                  scoreAfter: r.scoreAfter,
                  threshold: r.threshold,
                },
              });
            }
          }
        } finally {
          try { db.close(); } catch {}
        }
      }
    }

    if (!wantSource || wantSource === 'cognitive') {
      for (const ev of localEvents) {
        if (filterSid && ev.sessionId && ev.sessionId !== filterSid) continue;
        events.push(ev);
      }
    }

    events.sort((a, b) => String(b.at || '').localeCompare(String(a.at || '')));
    const sliced = events.slice(0, lim);
    return {
      ok: true,
      count: sliced.length,
      events: sliced,
    };
  }

  async function recordFeedback(body = {}) {
    if (readonly) {
      return { ok: false, status: 403, code: 'SOUL_READONLY', message: '只读模式下禁止记录认知反馈' };
    }
    const action = normalizeFeedbackAction(body.action ?? body.decision);
    if (!action) {
      return {
        ok: false,
        status: 400,
        code: 'INVALID_ACTION',
        message: 'action 必须为 adopt / accept / useful / dismiss / ignore / noise 之一',
      };
    }

    const cardId = String(body.cardId || body.card_id || '').trim();
    const ptr = String(body.ptr || '').trim();
    const sessionId = String(body.sessionId || '').trim();
    const matchedState = body.matchedState ? String(body.matchedState).trim() : null;
    const note = String(body.note || body.reason || '').trim().slice(0, 240);

    if (!cardId && !ptr) {
      return { ok: false, status: 400, code: 'MISSING_TARGET', message: '反馈至少需要提供 cardId 或 ptr 之一' };
    }

    const at = nowIso();
    let cardUpdated = null;
    let persistedDejaVuEvent = false;
    let hmmAckResult = null;

    const dv = getDejaVu();
    if (dv && dv.dbPath) {
      const db = openDejaVuDb(dv.dbPath, 'readwrite');
      if (db) {
        try {
          const existingCard = cardId ? querySingleCard(db, cardId) : null;
          if (cardId && existingCard && action === 'adopt') {
            db.prepare('UPDATE belief_cards SET confirm_count = confirm_count + 1, last_recalled_at = ? WHERE card_id = ?')
              .run(at, cardId);
            cardUpdated = querySingleCard(db, cardId);
          } else if (cardId && existingCard) {
            db.prepare('UPDATE belief_cards SET last_recalled_at = ? WHERE card_id = ?').run(at, cardId);
            cardUpdated = querySingleCard(db, cardId);
          }

          insertBeliefEvent(db, {
            at,
            sessionId: sessionId || 'cognitive-sentinel',
            cardId: cardId || '(hmm-ptr)',
            rawRelation: 'feedback',
            effRelation: action,
            hardness: 'stated',
            deltaScore: action === 'adopt' ? 1 : -0.5,
            scoreAfter: cardUpdated ? Number(cardUpdated.confirmCount || 1) : 0,
            threshold: cardUpdated ? computeThreshold(cardUpdated.cardKind, cardUpdated.confirmCount, dv.engine?.cfg) : 0,
            action: action === 'adopt' ? 'feedback_adopt' : 'feedback_dismiss',
            candidate: note || (matchedState ? `state:${matchedState}` : action),
            triggerPtr: ptr || (existingCard && existingCard.evidencePtrs[0]) || '',
          });
          persistedDejaVuEvent = true;
          if (dv.engine && typeof dv.engine.reload === 'function') {
            try { dv.engine.reload(true); } catch {}
          }
        } finally {
          try { db.close(); } catch {}
        }
      }
    }

    if (action === 'adopt' && ptr) {
      const tracker = getHmmTracker();
      if (tracker && typeof tracker.acknowledgePush === 'function') {
        const { metaPath, graphPath } = resolvePaths();
        let metaSt = null;
        let graphSt = null;
        try {
          if (metaPath && fs.existsSync(metaPath)) {
            metaSt = openMetaStore({ path: metaPath, mode: 'readonly' });
          }
          if (graphPath && fs.existsSync(graphPath)) {
            graphSt = openMetaStore({ path: graphPath, mode: 'readwrite' });
          }
          if (graphSt) {
            hmmAckResult = tracker.acknowledgePush({
              sessionId: sessionId || null,
              ptr,
              graphDb: graphSt.db,
              metaDb: metaSt ? metaSt.db : null,
            });
          }
        } catch (e) {
          hmmAckResult = { ok: false, error: sanitizeErrorText(e) };
        } finally {
          try { if (graphSt) graphSt.close(); } catch {}
          try { if (metaSt) metaSt.close(); } catch {}
        }
      }
    }

    if (action === 'adopt') fusionStats.adoptedCount += 1;
    else fusionStats.dismissedCount += 1;

    const eventRecord = pushLocalEvent({
      source: 'cognitive',
      eventType: action === 'adopt' ? 'feedback_adopt' : 'feedback_dismiss',
      sessionId: sessionId || null,
      state: matchedState,
      title: action === 'adopt' ? '认知建议已采纳' : '认知建议已忽略',
      summary: note || `${cardId || ptr} (${action})`,
      cardId: cardId || null,
      ptr: ptr || null,
      metadata: {
        action,
        matchedState,
        persistedDejaVuEvent,
        hmmAcknowledged: Boolean(hmmAckResult && hmmAckResult.acknowledged),
      },
    });

    if (bus && typeof bus.emit === 'function') {
      try {
        bus.emit('cognitive:feedback', {
          action,
          cardId: cardId || null,
          ptr: ptr || null,
          sessionId: sessionId || null,
          matchedState,
          at,
        })?.catch?.(() => {});
      } catch {}
    }

    return {
      ok: true,
      action,
      cardId: cardId || null,
      ptr: ptr || null,
      sessionId: sessionId || null,
      matchedState,
      note,
      persistedDejaVuEvent,
      card: cardUpdated,
      hmmAck: hmmAckResult,
      event: eventRecord,
      feedbackStats: {
        adopted: fusionStats.adoptedCount,
        dismissed: fusionStats.dismissedCount,
      },
      at,
    };
  }

  function dispose() {
    localEvents.length = 0;
    ownedDejaVu = null;
  }

  return {
    getHmmTracker,
    getDejaVu,
    overview,
    query,
    timeline,
    recordFeedback,
    dispose,
  };
}
