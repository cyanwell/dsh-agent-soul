/**
 * 既视感 3.0 核心引擎：
 *   1. FilterV2 输入去噪过滤（拦截系统注入、唤醒、读文件、短确认句、UUID）
 *   2. 本地 BGE-small-zh CLS 池化 + 官方查询前缀常驻向量召回 + z-score 显著度判据
 *   3. 双重去重（同回合工具循环去重 + 同会话同卡冷却）
 *   4. G7 实测参数量化冲突状态机（纯函数，含 Anti-Drift 守卫、向量同向校验、时间半衰期、半满预警）
 */

import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { createRequire } from 'node:module';
import { openSqlite } from './db.mjs';
import {
  VEC_DIM,
  ensureDejaVuSchema,
  listCards,
  touchCardRecalled,
} from './store.mjs';

export const QUERY_PREFIX = '为这个句子生成表示以用于检索相关文章：';

export const DEJAVU_DEFAULTS = Object.freeze({
  // 召回层（均衡档参数）
  minHan: 10,
  shortHanThresh: 20,
  s1Min: 0.58,
  shortS1Min: 0.64,
  zMin: 3.1,
  maxInputChars: 512,
  maxUserChars: 900,
  // 冲突状态机（G7 档）
  delta: Object.freeze({
    drift_casual: 0.5,
    drift_stated: 1.0,
    drift_committed: 2.2,
    contradict_casual: 0.8,
    contradict_stated: 2.0,
    contradict_committed: 3.5,
  }),
  t0: 2.0,
  alpha: 1.4,
  tMaxStatus: 3.5,
  tMaxBelief: 4.5,
  halfLifeDays: 21,
  antiDriftStatus: 0.48,
  antiDriftBelief: 0.60,
  dirCos: 0.55,
  reinforceDecay: 0.4,
  warnRatio: 0.5,
  // 种子孵化与归档（实测中文跨会话 BGE 余弦通常落在 0.58–0.65，初筛 0.56 后由内置 LLM 二审 same_topic 防误孵）
  seedRouteMinSim: 0.50,
  seedMatchCos: 0.56,
  sameSessionIncubateMinGapMs: 4 * 3600 * 1000,
  seedExpireDays: 30,
  staleArchiveDays: 45,
});

export const NON_HUMAN_PREFIXES = Object.freeze([
  'Current runtime context',
  'This snapshot supersedes',
  'Time sampled while preparing',
  '[Plugin context',
  'Background subagent ',
  'Agent ',
  'Team message from ',
  'background job ',
  '[WAKE]',
  '【此刻】',
  '【水位】',
  '【压缩摘要必须带门牌】',
  '<compacted-summary>',
  '<system-reminder>',
  '<runtime_tail>',
  '</runtime_tail>',
  '【系统公告',
  '【面对面',
  '【会话接续',
  '[既视感]',
  '读文件 ',
  '<!-- memory-system',
  '你是器官',
  '你是独立',
  '你是智能体委员会',
  '你是这个工作区的一个',
  '你在审计',
  '在本机执行一个很小的文件任务',
  '执行单',
]);

const ACK_SHORT_RE = /^(?:(?:已经|我刚|刚|现在|好的|嗯|行|可以|好|那)?(?:重启好了|重启了|改好了|好了|知道了|收到|可以了|没问题|按你想的来做|就这样|开始吧|继续吧|看看|查一下|你查一下|你检查一下|你看下|看一下|确认一下|没看到)[，。！？、,.!? ]*){1,3}$/;

export function countHan(text) {
  return (String(text || '').match(/[\u4e00-\u9fa5]/g) || []).length;
}

function collectPrefixes(extraPrefixes) {
  if (!Array.isArray(extraPrefixes) || !extraPrefixes.length) return NON_HUMAN_PREFIXES;
  return [...NON_HUMAN_PREFIXES, ...extraPrefixes.map((x) => String(x || '').trim()).filter(Boolean)];
}

/** 增强版实时输入过滤（FilterV2）。 */
export function filterInputV2(text, cfg = DEJAVU_DEFAULTS) {
  const s = String(text || '').trim();
  if (!s) return { ok: false, reason: 'empty', han: 0 };
  if (s.length > (cfg.maxUserChars || 900)) return { ok: false, reason: 'too_long', han: countHan(s) };
  const head = s.slice(0, 200);
  const prefixes = collectPrefixes(cfg.extraNonHumanPrefixes);
  for (const p of prefixes) {
    if (s.startsWith(p) || head.includes(p)) return { ok: false, reason: 'sys_prefix', han: 0 };
  }
  if (/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i.test(s)) {
    return { ok: false, reason: 'uuid', han: 0 };
  }
  const han = countHan(s);
  if (han < (cfg.minHan || 10)) return { ok: false, reason: 'too_short_han', han };
  if (ACK_SHORT_RE.test(s) || (s.length <= 24 && /(重启|查一下|检查一下|生效没|按你想的|确认是否|没看到|清了吧|吃掉吧|别浪费)/.test(s))) {
    return { ok: false, reason: 'ack_noise', han };
  }
  if (/[A-Za-z]:[\\/]/.test(s) && han < 20) return { ok: false, reason: 'path_cmd', han };
  return { ok: true, reason: 'ok', han };
}

/** 用于异步提炼扫描 meta.sqlite 时的伪对话剥离规则。 */
export function isPollutedDialogueRow(row, extraPrefixes = []) {
  if (!row) return true;
  if (/^(execution-|committee-|aa_|swarm-|subagent-)/.test(String(row.session || ''))) return true;
  const s = String(row.text || '').trim();
  if (!s) return true;
  if (row.role === 'user') {
    const prefixes = collectPrefixes(extraPrefixes);
    for (const p of prefixes) {
      if (s.startsWith(p)) return true;
    }
    if (/^[0-9a-f]{8}-[0-9a-f]{4}-/i.test(s)) return true;
    if (s.includes('作业规范：') || s.includes('一单一容器')) return true;
  }
  return false;
}

export function dotVec(a, b) {
  if (!a || !b || a.length !== b.length) return 0;
  let s = 0;
  for (let i = 0; i < a.length; i++) s += a[i] * b[i];
  return s;
}

/** 计算动态翻转阈值 T。 */
export function computeThreshold(cardKind, confirmCount, cfg = DEJAVU_DEFAULTS) {
  const tMax = cardKind === 'belief' ? cfg.tMaxBelief : cfg.tMaxStatus;
  const raw = cfg.t0 + cfg.alpha * Math.log(1 + Math.max(0, Number(confirmCount) || 0));
  return Number(Math.min(tMax, raw).toFixed(4));
}

/** 用于生成认识卡向量文本的统一格式。 */
export function cardEmbedText(card) {
  const topic = String(card.topic || '').trim();
  const cur = String(card.currentText ?? card.current_text ?? '').trim();
  const scope = String(card.scope || '').trim();
  return [topic, cur, scope ? `（范围：${scope.slice(0, 48)}）` : ''].filter(Boolean).join('：');
}

/** 构造注入给主模型的极简 1 行既视感提示。 */
export function formatDejaVuHint(card, score, cfg = DEJAVU_DEFAULTS) {
  const sc = Number(score || 0).toFixed(2);
  const dateTag = String(card.updatedAt || '').slice(0, 10) || '近期';
  const ptr = Array.isArray(card.evidencePtrs) && card.evidencePtrs[0] ? ` [${card.evidencePtrs[0]}]` : '';
  const T = computeThreshold(card.cardKind, card.confirmCount, cfg);

  let effConflict = Number(card.conflictScore) || 0;
  if (effConflict > 0 && card.lastConflictAt) {
    const days = Math.max(0, (Date.now() - Date.parse(card.lastConflictAt)) / 86400_000);
    if (Number.isFinite(days)) {
      effConflict = effConflict * Math.pow(0.5, days / (cfg.halfLifeDays || 21));
    }
  }
  const hasWarn = Boolean(card.pendingText) && effConflict >= (cfg.warnRatio || 0.5) * T;
  if (hasWarn) {
    const pPtr = card.pendingPtr ? ` [${card.pendingPtr}]` : ptr;
    return `[既视感] ${sc} · ${card.topic}（${dateTag}）：${card.currentText}｜待核(${effConflict.toFixed(1)}/${T.toFixed(1)})：${card.pendingText}${pPtr}`;
  }
  return `[既视感] ${sc} · ${card.topic}（${dateTag}）：${card.currentText}${ptr}`;
}

/**
 * 纯函数：G7 量化冲突状态机单步演进。
 *
 * @param {object} card    当前认识卡
 * @param {object} verdict 小模型输出 { in_scope, relation, hardness, candidate, reason }
 * @param {object} ctx     { nowIso, sessionId, triggerPtr, curCos, pendCos, cfg }
 */
export function applyConflictTransition(card, verdict, ctx = {}) {
  const cfg = ctx.cfg || DEJAVU_DEFAULTS;
  const nowIso = String(ctx.nowIso || new Date().toISOString());
  const sessionId = String(ctx.sessionId || '');
  const triggerPtr = String(ctx.triggerPtr || '');

  // 一会话一笔账：同一 session 对同一张卡绝不重复入账
  if (sessionId && card.lastSessionId && card.lastSessionId === sessionId) {
    const T = computeThreshold(card.cardKind, card.confirmCount, cfg);
    return {
      changed: false,
      action: 'skip_same_session',
      rawRelation: String(verdict?.relation || 'none'),
      effRelation: 'none',
      hardness: String(verdict?.hardness || 'casual'),
      deltaScore: 0,
      threshold: T,
      nextCard: { ...card },
      historyRecord: null,
    };
  }

  const next = {
    ...card,
    evidencePtrs: Array.isArray(card.evidencePtrs) ? [...card.evidencePtrs] : [],
  };

  // ① 时间半衰期衰减
  if (next.lastConflictAt && next.conflictScore > 0) {
    const days = Math.max(0, (Date.parse(nowIso) - Date.parse(next.lastConflictAt)) / 86400_000);
    if (Number.isFinite(days)) {
      next.conflictScore = Number((next.conflictScore * Math.pow(0.5, days / cfg.halfLifeDays)).toFixed(4));
      if (next.conflictScore < 0.05) {
        next.conflictScore = 0;
        next.pendingText = '';
        next.pendingPtr = '';
        next.lastConflictAt = null;
      }
    }
  }

  const T = computeThreshold(next.cardKind, next.confirmCount, cfg);
  const inScope = verdict && (verdict.in_scope === true || verdict.relevant === true);
  const rawRel = inScope ? String(verdict.relation || 'none') : 'none';
  let effRel = rawRel;
  const hard = ['casual', 'stated', 'committed'].includes(verdict?.hardness) ? verdict.hardness : 'casual';
  const cand = String(verdict?.candidate || '').trim().slice(0, 80);

  if (!inScope || rawRel === 'none') {
    return {
      changed: false,
      action: 'skip',
      rawRelation: rawRel,
      effRelation: 'none',
      hardness: hard,
      deltaScore: 0,
      threshold: T,
      nextCard: next,
      historyRecord: null,
    };
  }

  let action = 'skip';
  let deltaScore = 0;
  let historyRecord = null;
  let changed = false;

  const pushPtr = (ptr) => {
    if (!ptr) return;
    next.evidencePtrs = [ptr, ...next.evidencePtrs.filter((x) => x !== ptr)].slice(0, 3);
  };

  // ② Anti-Drift 静默漂移守卫：标 reinforce 但语义大幅偏离旧主干 → 强制降级为 drift
  const antiCos = next.cardKind === 'belief' ? cfg.antiDriftBelief : cfg.antiDriftStatus;
  if (effRel === 'reinforce' && cand && typeof ctx.curCos === 'number' && ctx.curCos < antiCos) {
    effRel = 'drift';
  }

  if (effRel === 'reinforce') {
    next.confirmCount += 1;
    next.conflictScore = Number((next.conflictScore * cfg.reinforceDecay).toFixed(4));
    if (next.conflictScore < 0.05) {
      next.conflictScore = 0;
      next.pendingText = '';
      next.pendingPtr = '';
      next.lastConflictAt = null;
    }
    if (sessionId) next.lastSessionId = sessionId;
    pushPtr(triggerPtr);
    changed = true;
    if (hard === 'committed' && cand && cand !== next.currentText) {
      historyRecord = {
        cardId: next.cardId,
        text: next.currentText,
        validFrom: next.updatedAt,
        validUntil: nowIso,
        reason: 'reinforce_update',
        triggerPtr,
      };
      next.currentText = cand;
      next.updatedAt = nowIso;
      action = 'reinforce_update';
    } else {
      action = 'reinforce_keep';
    }
  } else if ((effRel === 'drift' || effRel === 'contradict') && cand) {
    deltaScore = Number(cfg.delta[`${effRel}_${hard}`] ?? 0.5);
    const hasPending = Boolean(next.pendingText) && next.conflictScore > 0;
    const sameDir = !hasPending || typeof ctx.pendCos !== 'number' || ctx.pendCos >= cfg.dirCos;

    if (sameDir) {
      next.conflictScore = Number((next.conflictScore + deltaScore).toFixed(4));
      next.pendingText = cand;
      next.pendingPtr = triggerPtr || next.pendingPtr;
      next.lastConflictAt = nowIso;
    } else if (deltaScore >= next.conflictScore) {
      // 方向不一致且新冲突更强：替换但不叠加
      next.conflictScore = deltaScore;
      next.pendingText = cand;
      next.pendingPtr = triggerPtr;
      next.lastConflictAt = nowIso;
    } else {
      // 方向不一致且更弱：忽略该次散点噪声
      return {
        changed: false,
        action: 'ignore_diff_dir',
        rawRelation: rawRel,
        effRelation: effRel,
        hardness: hard,
        deltaScore: 0,
        threshold: T,
        nextCard: next,
        historyRecord: null,
      };
    }

    if (sessionId) next.lastSessionId = sessionId;
    changed = true;

    if (next.conflictScore >= T) {
      historyRecord = {
        cardId: next.cardId,
        text: next.currentText,
        validFrom: next.updatedAt,
        validUntil: nowIso,
        reason: 'flip',
        triggerPtr,
      };
      next.currentText = next.pendingText;
      next.updatedAt = nowIso;
      next.confirmCount = 1;
      next.conflictScore = 0;
      next.lastConflictAt = null;
      next.pendingText = '';
      next.pendingPtr = '';
      pushPtr(triggerPtr);
      action = 'flip';
    } else if (next.conflictScore >= cfg.warnRatio * T) {
      action = 'warn';
    } else {
      action = 'accumulate';
    }
  }

  return {
    changed,
    action,
    rawRelation: rawRel,
    effRelation: effRel,
    hardness: hard,
    deltaScore,
    threshold: T,
    nextCard: next,
    historyRecord,
  };
}

function readDbStamp(filePath) {
  let stamp = '';
  try {
    const s = fs.statSync(filePath);
    stamp += `${s.mtimeMs}:${s.size}`;
  } catch {
    return '';
  }
  try {
    const w = fs.statSync(filePath + '-wal');
    stamp += `|${w.mtimeMs}:${w.size}`;
  } catch {}
  return stamp;
}

/**
 * 构造常驻内存的既视感 3.0 召回与向量引擎。
 */
export function createDejaVuEngine(options = {}) {
  const dbPath = String(options.dbPath || options.graphPath || '');
  const modelDir = options.modelDir
    ? path.resolve(options.modelDir)
    : (process.env.ECHO_BGE_MODEL_DIR ? path.resolve(process.env.ECHO_BGE_MODEL_DIR) : '');
  const customEmbedder = typeof options.embedder === 'function' ? options.embedder : null;
  const readonly = Boolean(options.readonly);
  const log = typeof options.log === 'function' ? options.log : () => {};
  const cfg = Object.assign({}, DEJAVU_DEFAULTS, options.config || {});
  if (Array.isArray(options.extraNonHumanPrefixes)) {
    cfg.extraNonHumanPrefixes = options.extraNonHumanPrefixes;
  }

  let pipePromise = null;
  let pipeDevice = customEmbedder ? 'custom' : 'unloaded';
  let cardsCache = []; // [{ ...card, vec: Float32Array }]
  let lastDbStamp = '';
  let totalQueries = 0;
  let totalHits = 0;
  let totalFiltered = 0;
  let totalCooled = 0;
  let lastMs = null;

  const turnCache = new Map();
  const sessionShown = new Map();

  function pruneMaps() {
    if (turnCache.size > 400) {
      const keys = [...turnCache.keys()].slice(0, 150);
      for (const k of keys) turnCache.delete(k);
    }
    if (sessionShown.size > 200) {
      const keys = [...sessionShown.keys()].slice(0, 80);
      for (const k of keys) sessionShown.delete(k);
    }
  }

  async function ensurePipe() {
    if (customEmbedder) return null;
    if (pipePromise) return pipePromise;
    pipePromise = (async () => {
      if (!modelDir || !fs.existsSync(modelDir)) {
        throw new Error('local BGE model directory not found: ' + (modelDir || '(empty)'));
      }
      const require = createRequire(path.join(modelDir, 'package.json'));
      const { pipeline, env } = require('@huggingface/transformers');
      env.allowRemoteModels = false;
      env.allowLocalModels = true;
      env.localModelPath = modelDir;
      env.useBrowserCache = false;
      const wantDevice = process.env.ECHO_EMBED_DEVICE || 'dml';
      if (wantDevice !== 'cpu') {
        try {
          const p = await pipeline('feature-extraction', modelDir, { dtype: 'q8', device: wantDevice });
          pipeDevice = wantDevice;
          return p;
        } catch (err) {
          pipeDevice = 'cpu(fallback:' + String(err?.message || err).slice(0, 60) + ')';
        }
      } else {
        pipeDevice = 'cpu';
      }
      return pipeline('feature-extraction', modelDir, { dtype: 'q8', device: 'cpu' });
    })().catch((err) => {
      pipePromise = null;
      throw err;
    });
    return pipePromise;
  }

  async function embedCls(texts, isQuery = false) {
    if (!Array.isArray(texts) || texts.length === 0) return [];
    if (customEmbedder) {
      return await customEmbedder(texts, Boolean(isQuery));
    }
    const pipe = await ensurePipe();
    const prefix = isQuery ? QUERY_PREFIX : '';
    const out = [];
    for (let i = 0; i < texts.length; i += 32) {
      const slice = texts.slice(i, i + 32).map((t) => (prefix + String(t || '')).slice(0, cfg.maxInputChars));
      const res = await pipe(slice, { pooling: 'cls', normalize: true });
      for (let j = 0; j < slice.length; j++) {
        out.push(Float32Array.from(res.data.slice(j * VEC_DIM, (j + 1) * VEC_DIM)));
      }
    }
    return out;
  }

  function reload(force = false) {
    if (!dbPath || !fs.existsSync(dbPath)) {
      cardsCache = [];
      lastDbStamp = '';
      return { loaded: 0 };
    }
    const stamp = readDbStamp(dbPath);
    if (!force && stamp && stamp === lastDbStamp && cardsCache.length > 0) {
      return { loaded: cardsCache.length, cached: true };
    }
    if (readonly) {
      let db = null;
      try {
        db = openSqlite(dbPath, { mode: 'readonly' });
        const list = listCards(db, { status: 'active', includeVec: true });
        cardsCache = list.filter((c) => c.vec && c.vec.length === VEC_DIM);
        lastDbStamp = readDbStamp(dbPath);
        return { loaded: cardsCache.length, totalActive: list.length };
      } catch {
        cardsCache = [];
        lastDbStamp = readDbStamp(dbPath);
        return { loaded: 0, totalActive: 0 };
      } finally {
        if (db) { try { db.close(); } catch {} }
      }
    }
    const db = openSqlite(dbPath, { mode: 'readwrite' });
    try {
      ensureDejaVuSchema(db);
      const list = listCards(db, { status: 'active', includeVec: true });
      cardsCache = list.filter((c) => c.vec && c.vec.length === VEC_DIM);
      lastDbStamp = readDbStamp(dbPath);
      return { loaded: cardsCache.length, totalActive: list.length };
    } finally {
      try { db.close(); } catch {}
    }
  }

  async function warm() {
    const t0 = Date.now();
    const r = reload(true);
    await embedCls(['预热测试句'], true);
    const ms = Date.now() - t0;
    log(`[dejavu] 就绪：${r.loaded} 张活跃认识卡 · 设备 ${pipeDevice} · 预热 ${ms}ms`);
    return { ok: true, loaded: r.loaded, device: pipeDevice, ms };
  }

  async function recall({ text, sessionId = '', dryRun = false, skipCooldown = false } = {}) {
    const t0 = Date.now();
    totalQueries += 1;
    const rawText = String(text || '').trim();
    const sid = String(sessionId || '').trim();

    const flt = filterInputV2(rawText, cfg);
    if (!flt.ok) {
      totalFiltered += 1;
      lastMs = Date.now() - t0;
      return { ok: true, hit: false, reason: 'filtered:' + flt.reason, ms: lastMs };
    }

    const turnKey = sid ? (sid + ':' + createHash('sha1').update(rawText).digest('hex').slice(0, 12)) : '';
    if (!dryRun && !skipCooldown && turnKey && turnCache.has(turnKey)) {
      lastMs = Date.now() - t0;
      return { ok: true, hit: false, reason: 'dedup_same_turn', ms: lastMs };
    }

    reload(false);
    if (cardsCache.length === 0) {
      lastMs = Date.now() - t0;
      return { ok: true, hit: false, reason: 'cards_insufficient', activeCards: 0, ms: lastMs };
    }

    const [qv] = await embedCls([rawText], true);
    const N = cardsCache.length;
    const scores = new Float32Array(N);
    let sum = 0;
    let bestIdx = 0;
    let bestS = -2;
    let secondS = -2;

    for (let i = 0; i < N; i++) {
      const s = dotVec(qv, cardsCache[i].vec);
      scores[i] = s;
      sum += s;
      if (s > bestS) { secondS = bestS; bestS = s; bestIdx = i; }
      else if (s > secondS) { secondS = s; }
    }
    const mean = sum / N;
    let varSum = 0;
    for (let i = 0; i < N; i++) {
      const d = scores[i] - mean;
      varSum += d * d;
    }
    const std = Math.sqrt(varSum / N) || 1e-6;
    const z = N >= 2 ? (bestS - mean) / std : 0;
    const gap12 = N >= 2 ? (bestS - secondS) : bestS;
    const topCard = cardsCache[bestIdx];
    const needS1 = flt.han < cfg.shortHanThresh ? cfg.shortS1Min : cfg.s1Min;

    // 根治 Samuelson 不等式数学死锁（N <= 10 时 z_max <= sqrt(N-1) <= 3.0 < 3.1 恒假）：
    //   - 1 <= N < 3：高绝对余弦门控 >= max(needS1, 0.72)
    //   - 3 <= N < 15：自适应 z-score 上限 + 高余弦 (>= max(needS1, 0.64)) + Top1-Top2 间隔 (>= 0.05) 双门控
    //   - N >= 15：保持原严格 z >= zMin (3.1) 门控
    let pass = false;
    let failReason = 'below_z';
    if (N < 3) {
      const smallNeedS1 = Math.max(needS1, 0.72);
      pass = bestS >= smallNeedS1;
      failReason = 'below_s1';
    } else if (N < 15) {
      const smallNeedS1 = Math.max(needS1, 0.64);
      const effectiveZMin = Math.min(cfg.zMin, Math.max(1.15, 0.72 * Math.sqrt(N - 1)));
      pass = bestS >= smallNeedS1 && z >= effectiveZMin && gap12 >= 0.05;
      failReason = bestS < smallNeedS1 ? 'below_s1' : (gap12 < 0.05 ? 'below_gap' : 'below_z');
    } else {
      pass = bestS >= needS1 && z >= cfg.zMin;
      failReason = bestS < needS1 ? 'below_s1' : 'below_z';
    }

    if (!dryRun && turnKey) {
      pruneMaps();
      turnCache.set(turnKey, { at: Date.now(), pass, cardId: topCard.cardId });
    }

    if (!pass) {
      lastMs = Date.now() - t0;
      return {
        ok: true,
        hit: false,
        reason: failReason,
        top: { cardId: topCard.cardId, topic: topCard.topic, s1: +bestS.toFixed(4), z: +z.toFixed(2), gap12: +gap12.toFixed(4) },
        ms: lastMs,
      };
    }

    if (!dryRun && !skipCooldown && sid) {
      let shown = sessionShown.get(sid);
      if (!shown) { shown = new Set(); sessionShown.set(sid, shown); }
      if (shown.has(topCard.cardId)) {
        totalCooled += 1;
        lastMs = Date.now() - t0;
        return {
          ok: true,
          hit: false,
          reason: 'cooldown_same_session',
          top: { cardId: topCard.cardId, topic: topCard.topic, s1: +bestS.toFixed(4), z: +z.toFixed(2) },
          ms: lastMs,
        };
      }
      shown.add(topCard.cardId);
    }

    totalHits += 1;
    const hint = formatDejaVuHint(topCard, bestS, cfg);

    if (!dryRun && !readonly && dbPath) {
      try {
        const db = openSqlite(dbPath, { mode: 'readwrite' });
        try { touchCardRecalled(db, topCard.cardId); } finally { try { db.close(); } catch {} }
      } catch {}
    }

    lastMs = Date.now() - t0;
    return {
      ok: true,
      hit: true,
      hint,
      cardId: topCard.cardId,
      topic: topCard.topic,
      cardKind: topCard.cardKind,
      score: +bestS.toFixed(4),
      z: +z.toFixed(2),
      gap12: +(bestS - secondS).toFixed(4),
      ms: lastMs,
    };
  }

  async function topCardsFor(text, k = 3) {
    reload(false);
    if (!cardsCache.length) return [];
    const [qv] = await embedCls([String(text || '').slice(0, cfg.maxInputChars)], true);
    const scored = cardsCache.map((c) => ({ card: c, score: dotVec(qv, c.vec) }));
    scored.sort((a, b) => b.score - a.score);
    return scored.slice(0, k);
  }

  function status() {
    return {
      ready: Boolean(pipePromise || customEmbedder),
      device: pipeDevice,
      dbPath,
      activeCardsLoaded: cardsCache.length,
      stats: { totalQueries, totalHits, totalFiltered, totalCooled, lastMs },
      params: {
        s1Min: cfg.s1Min,
        shortS1Min: cfg.shortS1Min,
        zMin: cfg.zMin,
        tMaxStatus: cfg.tMaxStatus,
        tMaxBelief: cfg.tMaxBelief,
        halfLifeDays: cfg.halfLifeDays,
      },
    };
  }

  return { warm, reload, embedCls, recall, topCardsFor, status, cfg };
}
