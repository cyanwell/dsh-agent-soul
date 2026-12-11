// src/memory/echo-kernel.mjs —— AgentSoul v3.0 统一记忆神经总线（EchoMemoryKernel）
// ============================================================================
// 将 ECHO v3.0 全栈子引擎收编为唯一中枢，彻底消除孤立模块与重复查库：
//   1. L0 脊髓反射弧 (<5ms) + L1 四路混合直觉 (FTS5/Vector/Ledger/Bridge-2Hop + CRAG) + L2 海马体深潜 (ONNX Reranker)；
//   2. 与换气 v3.0 双向契约：自动避让当前热工作集 activePtrs（零重复灌入），优先回页刚被换出的 pagedOutPtrs；
//   3. 微观适应度真实闭环：每轮对话结束后 observeOutcome() 自动判定采纳/无视，驱动晋升 L0 或沉降 L2_dormant（原话永不删）；
//   4. 宏观 Darwin-ECHO 权重竞争进化 + LLM 判官双序盲评（默认关闭自动烧额度，仅手动触发或用户显式开启每周开关，强脱敏、单轮 ≤ 20 题、20 代一键回滚）；
//   5. 统一 echo_trace 实时遥测环形缓冲，供桌面端与 Web 端「ECHO 神经观测台」毫秒级可视化。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { openMetaStore } from '../db/index.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import {
  echoHybridSearch,
  setDefaultEchoGenome,
  getDefaultEchoGenome,
} from '../db/echo-hybrid-search.mjs';
import { createReflexArcEngine, REFLEX_MODES } from '../db/echo-reflex.mjs';
import { createMemoryFitnessStore, FITNESS_TIERS } from '../db/echo-fitness.mjs';
import {
  DEFAULT_ECHO_GENOME,
  HARD_LLM_JUDGE_MAX_CASES,
  loadActiveGenome,
  rollbackGenome,
  runEvolutionCycle,
  createOpenAiCompatibleLlmJudge,
  getGenomeFilePath,
} from '../db/echo-evolution.mjs';
import { getDefaultRerankerManager, createOnnxReranker } from '../db/echo-reranker.mjs';
import { createDefaultDarwinEvaluator } from './darwin-evaluator.mjs';

const MAX_RECENT_TRACES = 60;
const MAX_PENDING_TRACES = 128;
const WEEKLY_INTERVAL_MS = 7 * 24 * 60 * 60 * 1000;

function nowIso() {
  return new Date().toISOString();
}

function safeId(prefix = 'etr') {
  return `${prefix}_${Date.now().toString(36)}_${crypto.randomBytes(4).toString('hex')}`;
}

function normalizePtr(ptr) {
  return String(ptr || '').trim();
}

function canonicalPtrKey(ptr) {
  const s = normalizePtr(ptr);
  if (!s) return '';
  return s.replace(/^(?:v4log|log):/i, 'log:');
}

const SELF_INJECTION_MARKER_RE = /\[ECHO\s+L[012]\s+(?:神经召回|脊髓反射|弱相关门牌线索)/;
const GROUP_WRAPPER_INSTRUCTION_RE = /(?:把这一段当成整体来回[:：]|大多数时候直接说就行。只有想专门接其中某一条|才在那句话开头写\s*<reply:编号>|要\s*@\s*某个人（对方会收到提醒），写\s*<at:QQ号>|<runtime_tail>)/;
const GROUP_WRAPPER_HEADER_RE = /^\s*【(?:群聊|私聊)[^】]{1,80}】(?:刚才新说的|之前在聊|新消息)[^\n]*$/gm;

/**
 * 剥离 AuraBot 群聊合帧包装头与尾部系统说明书，还原纯粹的人类语义（原话落盘永不删，仅用于检索与防污染展示）。
 */
export function stripPromptWrappers(text, { forQuery = false } = {}) {
  let s = String(text || '').trim();
  if (!s) return '';

  // 1. 截断尾部系统说明书（从首个指令句起往后均为合帧包装模板）
  const cutMatch = s.match(GROUP_WRAPPER_INSTRUCTION_RE);
  if (cutMatch && Number.isInteger(cutMatch.index)) {
    s = s.slice(0, cutMatch.index).trim();
  }

  // 2. 剥离群聊/私聊合帧标头行
  s = s.replace(GROUP_WRAPPER_HEADER_RE, '').trim();

  // 3. 查询语义提纯：去掉行首 "[1] 昵称(123456)@了你：" 之类的群聊转写前缀，避免模板共振
  if (forQuery && s) {
    const cleanedLines = s
      .split(/\r?\n/)
      .map((ln) => ln
        .replace(/^\s*(?:\[\d+\]\s*)?[^:\n：]{1,40}\(\d{5,13}\)(?:@了你)?\s*[:：]\s*/, '')
        .replace(/^\s*@[^\s，,：:]{1,24}\s+/, '')
        .trim())
      .filter(Boolean);
    if (cleanedLines.length > 0) {
      s = cleanedLines.join('\n');
    }
  }
  return s.trim();
}

function compactForOverlap(text) {
  return String(text || '')
    .toLowerCase()
    .replace(/[\s\u3000`*_~>#|[\]()（）「」『』【】""''.,!?;:，。！？；：、\-—]/g, '');
}

/**
 * 判定召回条目是否属于「自我引用回声室 / 系统合帧包装污染（Self-Echo / Wrapper Pollution）」：
 *   1. 包含本系统生成的 ECHO 注入块头（禁止把上一轮注入文本再次作为证据喂回）；
 *   2. 属于普通对话日志（非权威《墨》）且带有群聊合帧系统说明书包装（防跨会话模板共振污染）；
 *   3. 属于普通对话日志且与本轮 query 正文高度重合（如刚贴入/刚复述的同一段话）。
 */
export function isSelfEchoMemory(item, queryText) {
  if (!item) return false;
  const raw = String(item.snippet || item.text || '').trim();
  if (!raw) return false;
  if (SELF_INJECTION_MARKER_RE.test(raw)) return true;

  const ptr = normalizePtr(item.ptr || item.key);
  // 权威《墨》规则与台账永不按字面复述或包装特征误杀
  if (/^(?:墨:|mo:|ledger:)/i.test(ptr) || item.source === 'ledger') return false;

  // 拦截带有 AuraBot 群聊合帧系统说明书外壳的历史转录帧（避免把「把这一段当成整体来回」等系统指令再喂进模型）
  if (GROUP_WRAPPER_INSTRUCTION_RE.test(raw) || /^\s*【(?:群聊|私聊)[^】]{1,80}】(?:刚才新说的|之前在聊)/.test(raw)) {
    return true;
  }

  const qNorm = compactForOverlap(stripPromptWrappers(queryText, { forQuery: true }));
  const sNorm = compactForOverlap(stripPromptWrappers(raw));
  if (qNorm.length < 24 || sNorm.length < 18) return false;

  // 若摘录的连续核心段直接被当前 query 包含，或 query 绝大部分直接落在该日志条内
  const probeLen = Math.min(32, sNorm.length);
  if (probeLen >= 20 && qNorm.includes(sNorm.slice(0, probeLen))) return true;
  if (qNorm.length <= 240 && sNorm.includes(qNorm)) return true;

  // 4-gram Jaccard / containment 判定（专抓粘贴半段分析或刚复述文本）
  const qGrams = new Set();
  for (let i = 0; i <= qNorm.length - 4; i += 1) qGrams.add(qNorm.slice(i, i + 4));
  if (qGrams.size < 8) return false;
  let hits = 0;
  const sGramsCount = Math.max(1, sNorm.length - 3);
  const sampleStep = sGramsCount > 120 ? Math.floor(sGramsCount / 120) : 1;
  let sampled = 0;
  for (let i = 0; i <= sNorm.length - 4; i += sampleStep) {
    sampled += 1;
    if (qGrams.has(sNorm.slice(i, i + 4))) hits += 1;
  }
  return sampled >= 8 && (hits / sampled) >= 0.6;
}

function extractReplyTokens(text) {
  const s = String(text || '').toLowerCase();
  const out = new Set();
  for (const m of s.matchAll(/[a-z0-9_./:-]{3,}/g)) out.add(m[0]);
  return out;
}

/**
 * 判定一条记忆在助手回复中是否被实际采纳引用（纯本地快速判定，零 LLM 成本）：
 *   - 显式包含门牌 ptr，或
 *   - 命中该记忆中的精确符号 / 至少 2 个高区分度实词，或
 *   - 命中 6 字以上非空连续摘录子串。
 */
export function isMemoryCitedInReply(item, replyText, replyTokens = null) {
  const reply = String(replyText || '');
  if (!reply || !item) return false;
  const replyLow = reply.toLowerCase();
  const ptr = normalizePtr(item.ptr);
  if (ptr && reply.includes(ptr)) return true;

  const syms = Array.isArray(item.exactSymbolsMatched) ? item.exactSymbolsMatched : [];
  for (const sym of syms) {
    const clean = String(sym || '').replace(/~$/, '').toLowerCase();
    if (clean.length >= 3 && replyLow.includes(clean)) return true;
  }

  const snippet = String(item.snippet || item.text || '').trim();
  if (!snippet) return false;
  const rToks = replyTokens || extractReplyTokens(reply);
  const itemToks = extractReplyTokens(snippet);
  let sharedTech = 0;
  for (const t of itemToks) {
    if (t.length >= 4 && rToks.has(t)) {
      sharedTech += 1;
      if (sharedTech >= 2) return true;
    }
  }

  // 中文实词片段检查：切出 >= 4 连续汉字短语，命中 2 段即判采纳
  const zhChunks = snippet.match(/[\u4e00-\u9fff]{4,10}/g) || [];
  let zhHits = 0;
  for (const ch of zhChunks.slice(0, 8)) {
    const probe = ch.slice(0, 4);
    if (reply.includes(probe)) {
      zhHits += 1;
      if (zhHits >= 2) return true;
    }
  }
  return false;
}

/**
 * 渲染注入 <runtime_tail> 的紧凑 ECHO 反射弧记忆段（不污损前缀缓存）。
 */
export function formatReflexTailSection(recallResult) {
  if (!recallResult || recallResult.abstained || !Array.isArray(recallResult.results) || recallResult.results.length === 0) {
    return null;
  }
  const stage = recallResult.stage || 'L1';
  const verdict = recallResult.verdict || 'high';
  const topItems = recallResult.results.slice(0, verdict === 'ambiguous' ? 2 : 3);

  const lines = [];
  if (stage === 'L0') {
    lines.push(`[ECHO L0 脊髓反射 · ${recallResult.ms}ms] 以下高确定性约束/记忆已自动短路唤起：`);
  } else if (verdict === 'ambiguous') {
    lines.push(`[ECHO ${stage} 弱相关门牌线索 · ${recallResult.ms}ms] 仅附门牌不灌正文，如需核实请调用 soul_echo_open：`);
  } else {
    lines.push(`[ECHO ${stage} 神经召回 · ${recallResult.ms}ms · conf=${Number(recallResult.confidence || 0).toFixed(2)}]`);
  }

  for (let i = 0; i < topItems.length; i += 1) {
    const it = topItems[i];
    const flags = [];
    if (it.pagedInFromCold) flags.push('冷库回页');
    if (it.superseded) flags.push('已废止旧结论');
    if (it.bridgedVia && it.bridgedVia.length) flags.push('2-hop:' + it.bridgedVia[0]);
    if (it.fitnessTier === FITNESS_TIERS.L0) flags.push('L0金牌');
    const tag = flags.length ? ` [${flags.join(' · ')}]` : '';
    if (verdict === 'ambiguous' && stage !== 'L0') {
      lines.push(`  ${i + 1}. 门牌 ${it.ptr || it.key}${tag}（score=${Number(it.score || 0).toFixed(4)}）`);
    } else {
      const cleanedSnip = stripPromptWrappers(it.snippet || it.text || '');
      const snip = String(cleanedSnip || it.snippet || it.text || '').replace(/\s+/g, ' ').slice(0, 220);
      lines.push(`  ${i + 1}. ${it.ptr || it.key}${tag}: ${snip}`);
    }
  }

  if (Array.isArray(recallResult.supersededWarnings) && recallResult.supersededWarnings.length > 0) {
    lines.push('  ⚠ 废止告警：' + recallResult.supersededWarnings.slice(0, 2).join('；'));
  }

  return {
    id: 'echo-reflex-kernel',
    title: 'ECHO v3 神经记忆反射',
    text: lines.join('\n'),
  };
}

/**
 * 创建统一记忆神经总线实例（EchoMemoryKernel）。
 */
export function createEchoMemoryKernel(options = {}) {
  const dataDir = options.dataDir || null;
  const config = options.config || {};
  const metaPathResolver = typeof options.resolveMetaPath === 'function'
    ? options.resolveMetaPath
    : () => options.metaDbPath || resolveMetaDbPath(config);
  const fitnessPath = options.fitnessPath || (dataDir ? path.join(dataDir, 'echo-fitness.json') : null);
  const genomeDir = options.genomeDir || dataDir || null;
  const modelsRoot = options.modelsRoot || (dataDir ? path.join(path.dirname(dataDir), 'models') : null);

  // 1. 初始化微观适应度持久化仓库
  const fitnessStore = options.fitnessStore || createMemoryFitnessStore({
    filePath: fitnessPath,
  });

  // 2. 加载并热注入活跃 Darwin 基因组（若有历史优胜基因则立刻生效）
  let activeGenomeState = {
    genome: { ...DEFAULT_ECHO_GENOME },
    generation: 0,
    history: [],
    source: 'default',
  };
  if (genomeDir) {
    try {
      const loaded = loadActiveGenome(genomeDir);
      if (loaded && loaded.genome) {
        activeGenomeState = { ...loaded, source: loaded.exists ? 'disk' : 'default' };
        setDefaultEchoGenome(loaded.genome);
      }
    } catch { /* 保持默认基因 */ }
  }

  // 3. 初始化 L0/L1/L2 反射弧引擎（不持久化短暂打开随后关闭的 readonly db 句柄）
  let reflexEngine = null;
  let lastDbPath = null;
  let lastRefreshAt = 0;
  let cachedOnnxReranker = null;
  let cachedOnnxTier = null;

  // 4. 实时可观测统计与追踪缓冲
  const recentTraces = [];
  const pendingTraces = new Map(); // traceId -> { traceId, sessionId, query, items, at }
  const counters = {
    totalRecalls: 0,
    l0ShortCircuits: 0,
    l1Recalls: 0,
    l2DeepRecalls: 0,
    cragHigh: 0,
    cragAmbiguous: 0,
    cragAbstain: 0,
    dedupedByActivePtrs: 0,
    selfEchoFiltered: 0,
    coldPageIns: 0,
    rerankerApplied: 0,
    outcomesObserved: 0,
    citationsRecorded: 0,
    ignoresRecorded: 0,
    promotionsToL0: 0,
    demotionsToDormant: 0,
  };

  // Darwin-ECHO 策略配置（严格默认关闭自动烧额度，遵循用户拍板的选项 A）
  const darwinPolicy = {
    autoWeeklyEnabled: Boolean(config?.echo?.darwin?.autoWeeklyEnabled === true),
    maxJudgeCases: Math.min(
      HARD_LLM_JUDGE_MAX_CASES,
      Math.max(1, Number(config?.echo?.darwin?.maxJudgeCases) || HARD_LLM_JUDGE_MAX_CASES),
    ),
    lastEvolutionAt: null,
    lastEvolutionSummary: null,
    running: false,
  };

  let weeklyTimer = null;
  let cachedReadonlyStore = null;
  let cachedReadonlyDbPath = null;

  function closeCachedReadonlyStore() {
    if (cachedReadonlyStore) {
      try { cachedReadonlyStore.close(); } catch {}
      cachedReadonlyStore = null;
      cachedReadonlyDbPath = null;
    }
  }

  function withReadonlyDb(fn) {
    if (options.db) return fn(options.db);
    const dbPath = metaPathResolver();
    if (!dbPath || !fs.existsSync(dbPath)) {
      closeCachedReadonlyStore();
      return null;
    }
    if (cachedReadonlyStore && cachedReadonlyDbPath !== dbPath) {
      closeCachedReadonlyStore();
    }
    if (!cachedReadonlyStore) {
      cachedReadonlyStore = openMetaStore({ path: dbPath, mode: 'readonly' });
      cachedReadonlyDbPath = dbPath;
    }
    try {
      return fn(cachedReadonlyStore.db, dbPath);
    } catch (err) {
      // 若底层连接异常（如外部重建替换文件导致句柄失效），关闭后重试一次新鲜连接
      closeCachedReadonlyStore();
      if (fs.existsSync(dbPath)) {
        cachedReadonlyStore = openMetaStore({ path: dbPath, mode: 'readonly' });
        cachedReadonlyDbPath = dbPath;
        return fn(cachedReadonlyStore.db, dbPath);
      }
      throw err;
    }
  }

  function ensureReflexEngine(db, dbPath) {
    const retainDb = Boolean(options.db);
    const needInit = !reflexEngine || (dbPath && dbPath !== lastDbPath);
    if (needInit) {
      if (reflexEngine && typeof reflexEngine.dispose === 'function') {
        try { reflexEngine.dispose(); } catch {}
      }
      reflexEngine = createReflexArcEngine({
        db: retainDb ? db : null,
        fitnessStore,
        defaultSearchOptions: {
          genome: activeGenomeState.genome || getDefaultEchoGenome() || DEFAULT_ECHO_GENOME,
        },
      });
      if (!retainDb && db && typeof reflexEngine.refreshL0Index === 'function') {
        reflexEngine.refreshL0Index(db, undefined, { retainDb: false });
      }
      lastDbPath = dbPath || lastDbPath;
      lastRefreshAt = Date.now();
    } else if (Date.now() - lastRefreshAt > 60_000) {
      try {
        if (typeof reflexEngine.refreshL0Index === 'function') {
          reflexEngine.refreshL0Index(db, undefined, { retainDb });
        }
        lastRefreshAt = Date.now();
      } catch {}
    }
    return reflexEngine;
  }

  async function resolveOptionalRerankerFn(stage, verdict) {
    if (typeof options.rerankerFn === 'function') return options.rerankerFn;
    if (stage !== 'L2' && verdict !== 'ambiguous') return null;
    try {
      const rerankDataDir = dataDir || (modelsRoot ? path.dirname(modelsRoot) : null);
      if (!options.rerankerManager && !rerankDataDir) return null;
      const mgr = options.rerankerManager || getDefaultRerankerManager(rerankDataDir);
      const status = await mgr.getStatus({ forceRefreshHardware: false });
      const installedTier = status && status.activeInstalledTier && status.activeInstalledTier !== 'off'
        ? status.activeInstalledTier
        : null;
      if (!installedTier) return null;
      if (!cachedOnnxReranker || cachedOnnxTier !== installedTier) {
        if (cachedOnnxReranker && typeof cachedOnnxReranker.dispose === 'function') {
          try { await cachedOnnxReranker.dispose(); } catch {}
        }
        cachedOnnxReranker = createOnnxReranker({
          dataDir: rerankDataDir || mgr.dataDir,
          preferredTier: installedTier,
        });
        cachedOnnxTier = installedTier;
      }
      const onnx = cachedOnnxReranker;
      if (!onnx || typeof onnx.rerank !== 'function') return null;
      return async (q, cands) => {
        const rr = await onnx.rerank(q, cands);
        if (!rr || !rr.reranked || !Array.isArray(rr.items)) return [];
        return rr.items.map((it) => ({
          index: Number.isInteger(it.index)
            ? it.index
            : (Number.isInteger(it.originalRank) ? it.originalRank - 1 : undefined),
          key: it.key,
          ptr: it.ptr,
          score: Number(it.rerankScore !== undefined ? it.rerankScore : it.score),
        }));
      };
    } catch {
      return null;
    }
  }

  function recordTrace(trace) {
    recentTraces.unshift(trace);
    if (recentTraces.length > MAX_RECENT_TRACES) recentTraces.length = MAX_RECENT_TRACES;
  }

  /**
   * 统一神经召回入口：L0 (<5ms) -> L1 (四路 RRF + CRAG) -> (按需 L2 + P1 Reranker)
   * 同时执行换气 v3 双向契约（过滤已在热窗的 activePtrs、标记刚换出的 pagedOutPtrs）。
   */
  async function recall({
    sessionId = 'default',
    query = '',
    stage = 'auto',
    limit = 6,
    activePtrs = [],
    pagedOutPtrs = [],
    embedder = options.embedder || null,
    vectorDb = options.vectorDb || null,
    viewer = undefined,
    forceDeep = false,
  } = {}) {
    const rawQ = String(query || '').trim();
    const q = stripPromptWrappers(rawQ, { forQuery: true }) || rawQ;
    const t0 = Date.now();
    const traceId = safeId('etr');

    if (!q) {
      return {
        ok: true,
        traceId,
        stage: 'NONE',
        verdict: 'abstain',
        abstained: true,
        abstainReason: 'empty_query',
        confidence: 0,
        results: [],
        supersededWarnings: [],
        ms: 0,
      };
    }

    counters.totalRecalls += 1;
    const activeSet = new Set((Array.isArray(activePtrs) ? activePtrs : []).map(canonicalPtrKey).filter(Boolean));
    const pagedOutSet = new Set((Array.isArray(pagedOutPtrs) ? pagedOutPtrs : []).map(canonicalPtrKey).filter(Boolean));
    const genome = activeGenomeState.genome || getDefaultEchoGenome() || DEFAULT_ECHO_GENOME;

    let out = null;
    const execRecall = async (db, dbPath) => {
      const engine = ensureReflexEngine(db, dbPath);
      const effectiveMode = forceDeep || stage === 'L2'
        ? REFLEX_MODES.DEEP
        : (stage === 'L0' ? REFLEX_MODES.REFLEX_ONLY : REFLEX_MODES.AUTO);

      const rerankerFn = await resolveOptionalRerankerFn(
        effectiveMode === REFLEX_MODES.DEEP ? 'L2' : 'L1',
        null,
      );

      let res;
      if (typeof engine.evokeMemory === 'function') {
        res = await engine.evokeMemory(q, {
          db,
          mode: effectiveMode,
          limit: Math.max(limit + activeSet.size, limit),
          embedder,
          vectorDb,
          rerankerFn,
          viewer,
          genome,
        });
      } else {
        res = await echoHybridSearch(db, q, {
          limit: Math.max(limit + activeSet.size, limit),
          embedder,
          vectorDb,
          rerankerFn,
          viewer,
          genome,
        });
      }

      const rawItems = Array.isArray(res?.results)
        ? res.results
        : (Array.isArray(res?.items) ? res.items : []);
      let deduped = 0;
      let selfEchoDropped = 0;
      let coldIns = 0;
      const filtered = [];
      for (const item of rawItems) {
        const p = canonicalPtrKey(item.ptr);
        if (p && activeSet.has(p)) {
          deduped += 1;
          continue;
        }
        if (isSelfEchoMemory(item, q)) {
          selfEchoDropped += 1;
          continue;
        }
        const pagedInFromCold = Boolean(p && pagedOutSet.has(p));
        if (pagedInFromCold) coldIns += 1;
        const fitEntry = typeof fitnessStore.get === 'function' ? fitnessStore.get(item.ptr || item.key) : null;
        filtered.push({
          ...item,
          pagedInFromCold,
          fitnessScore: fitEntry ? fitEntry.fitness : (item.fitness?.score ?? item.fitnessScore ?? 0.5),
          fitnessTier: fitEntry ? fitEntry.tier : (item.fitness?.tier || item.fitnessTier || FITNESS_TIERS.L1),
        });
        if (filtered.length >= limit) break;
      }

      counters.dedupedByActivePtrs += deduped;
      counters.selfEchoFiltered += selfEchoDropped;
      counters.coldPageIns += coldIns;

      const resolvedStage = String(res?.levelUsed || res?.level || res?.stage || (effectiveMode === REFLEX_MODES.DEEP ? 'L2' : 'L1')).toUpperCase();
      if (resolvedStage.startsWith('L0')) counters.l0ShortCircuits += 1;
      else if (resolvedStage.startsWith('L2')) counters.l2DeepRecalls += 1;
      else counters.l1Recalls += 1;

      const verdict = res?.verdict || res?.crag?.verdict || (filtered.length > 0 ? 'high' : 'abstain');
      const abstained = Boolean(res?.abstained || verdict === 'abstain' || filtered.length === 0);
      if (abstained) counters.cragAbstain += 1;
      else if (verdict === 'ambiguous') counters.cragAmbiguous += 1;
      else counters.cragHigh += 1;

      const resolvedReranker = res?.reranker || res?.l2?.reranker || null;
      if (resolvedReranker?.applied || res?.trace?.reranked) counters.rerankerApplied += 1;

      const resolvedChannels = res?.channels || res?.l1?.hybridMeta?.channels || res?.l2?.hybridMeta?.channels || null;
      const resolvedConfidence = Number(
        res?.confidence
        ?? res?.l1?.confidence
        ?? res?.l2?.confidence
        ?? res?.crag?.confidence
        ?? (resolvedStage.startsWith('L0') && !abstained ? Math.min(1, Number(res?.l0?.hits?.[0]?.score) || 0.95) : 0),
      );
      const resolvedAbstainReason = res?.abstainReason
        || res?.l1?.abstainReason
        || res?.l2?.abstainReason
        || res?.crag?.abstainReason
        || null;

      const ms = Date.now() - t0;
      const supersededWarnings = Array.isArray(res?.supersededWarnings)
        ? res.supersededWarnings
        : (res?.supersededWarning && res.supersededWarning.message ? [res.supersededWarning.message] : []);
      const trace = {
        traceId,
        at: nowIso(),
        sessionId: String(sessionId),
        queryPreview: q.length > 96 ? q.slice(0, 96) + '…' : q,
        stage: resolvedStage,
        verdict: abstained ? 'abstain' : verdict,
        confidence: resolvedConfidence,
        abstained,
        abstainReason: resolvedAbstainReason,
        returnedCount: abstained ? 0 : filtered.length,
        dedupedByActivePtrs: deduped,
        coldPageIns: coldIns,
        rerankerApplied: Boolean(resolvedReranker?.applied || res?.trace?.reranked),
        channels: resolvedChannels ? {
          fts: resolvedChannels.fts?.count || 0,
          vector: resolvedChannels.vector?.count || 0,
          ledger: resolvedChannels.ledger?.count || 0,
          bridge: resolvedChannels.bridge?.count || 0,
        } : null,
        returnedPtrs: abstained ? [] : filtered.map((x) => x.ptr || x.key),
        supersededWarnings,
        ms,
      };
      recordTrace(trace);

      if (!abstained && filtered.length > 0) {
        pendingTraces.set(traceId, {
          traceId,
          sessionId: String(sessionId),
          query: q,
          items: filtered,
          at: Date.now(),
        });
        if (pendingTraces.size > MAX_PENDING_TRACES) {
          const oldestKey = pendingTraces.keys().next().value;
          if (oldestKey) pendingTraces.delete(oldestKey);
        }
      }

      return {
        ok: true,
        traceId,
        stage: resolvedStage,
        verdict: abstained ? 'abstain' : verdict,
        confidence: trace.confidence,
        abstained,
        abstainReason: trace.abstainReason,
        dedupedByActivePtrs: deduped,
        coldPageIns: coldIns,
        supersededWarnings,
        channels: resolvedChannels,
        reranker: resolvedReranker,
        results: abstained ? [] : filtered,
        trace,
        ms,
      };
    };

    try {
      if (options.db) {
        out = await execRecall(options.db, lastDbPath);
      } else {
        const dbPath = metaPathResolver();
        if (!dbPath || !fs.existsSync(dbPath)) {
          return {
            ok: true,
            traceId,
            stage: 'DEGRADED',
            verdict: 'abstain',
            abstained: true,
            abstainReason: 'meta_db_unavailable',
            confidence: 0,
            results: [],
            supersededWarnings: [],
            ms: Date.now() - t0,
          };
        }
        const store = openMetaStore({ path: dbPath, mode: 'readonly' });
        try {
          out = await execRecall(store.db, dbPath);
        } finally {
          try { store.close(); } catch {}
        }
      }
    } catch (err) {
      return {
        ok: false,
        traceId,
        stage: 'ERROR',
        verdict: 'abstain',
        abstained: true,
        abstainReason: String((err && err.message) || err).slice(0, 160),
        confidence: 0,
        results: [],
        supersededWarnings: [],
        ms: Date.now() - t0,
      };
    }

    return out;
  }

  /**
   * 回合终态反馈闭环：把实际采纳/无视结果写回微观适应度生态位（晋升 L0 / 沉降 L2_dormant）。
   */
  function observeOutcome({
    traceId = null,
    sessionId = null,
    replyText = '',
    usedIds = null,
    ignoredIds = null,
  } = {}) {
    let pending = traceId ? pendingTraces.get(traceId) : null;
    if (!pending && sessionId) {
      // 取该会话最近一条未结算 trace
      for (const [k, v] of pendingTraces.entries()) {
        if (v.sessionId === String(sessionId)) pending = v;
      }
    }
    if (!pending) {
      return { ok: true, observed: false, reason: 'no_pending_trace' };
    }
    pendingTraces.delete(pending.traceId);
    counters.outcomesObserved += 1;

    const explicitUsed = Array.isArray(usedIds) ? new Set(usedIds.map(String)) : null;
    const explicitIgnored = Array.isArray(ignoredIds) ? new Set(ignoredIds.map(String)) : null;
    const replyTokens = replyText ? extractReplyTokens(replyText) : null;

    const shifts = [];
    for (const item of pending.items) {
      const memId = String(item.ptr || item.key || '');
      if (!memId) continue;
      const beforeTier = typeof fitnessStore.get === 'function' ? (fitnessStore.get(memId)?.tier || FITNESS_TIERS.L1) : FITNESS_TIERS.L1;

      let cited = false;
      if (explicitUsed) cited = explicitUsed.has(memId);
      else if (explicitIgnored && explicitIgnored.has(memId)) cited = false;
      else cited = isMemoryCitedInReply(item, replyText, replyTokens);

      let updated = null;
      if (cited) {
        counters.citationsRecorded += 1;
        if (typeof fitnessStore.recordReward === 'function') {
          updated = fitnessStore.recordReward(memId, {
            source: 'adopted',
            weight: 1.5,
            meta: { ptr: item.ptr, kind: item.kind, snippet: String(item.snippet || '').slice(0, 120) },
          });
        }
      } else {
        counters.ignoresRecorded += 1;
        if (typeof fitnessStore.recordPenalty === 'function') {
          updated = fitnessStore.recordPenalty(memId, {
            source: 'ignored',
            meta: { ptr: item.ptr, kind: item.kind },
          });
        }
      }

      const afterTier = updated?.tier || beforeTier;
      if (afterTier !== beforeTier) {
        if (afterTier === FITNESS_TIERS.L0) counters.promotionsToL0 += 1;
        if (afterTier === FITNESS_TIERS.L2) counters.demotionsToDormant += 1;
        shifts.push({ id: memId, from: beforeTier, to: afterTier, fitness: updated?.fitness ?? null });
      }
    }

    if (shifts.length > 0 && reflexEngine && typeof reflexEngine.refreshL0Index === 'function') {
      try {
        withReadonlyDb((db) => reflexEngine.refreshL0Index(db, undefined, { retainDb: Boolean(options.db) }));
      } catch {}
    }

    return {
      ok: true,
      observed: true,
      traceId: pending.traceId,
      itemCount: pending.items.length,
      shifts,
    };
  }

  /**
   * 人工生态位干预：置顶至 L0 金牌、唤醒 L2_dormant 或手动沉降降噪（原话永不删）。
   */
  function applyFitnessAction({ id, action, note = '' } = {}) {
    const memId = String(id || '').trim();
    if (!memId) throw Object.assign(new Error('id is required'), { code: 'INVALID_INPUT' });
    let rec = null;
    if (action === 'pin') {
      // 显式置顶：赋予高适应度并直接锁定到 L0_reflex
      for (let i = 0; i < 4; i += 1) {
        rec = fitnessStore.recordReward(memId, {
          source: 'adopted',
          weight: 2.0,
          pinnedHardRule: true,
          meta: { pinned: true, note: String(note || '').slice(0, 120) },
        });
      }
    } else if (action === 'wake') {
      rec = fitnessStore.recordReward(memId, {
        source: 'adopted',
        weight: 2.0,
        allowResurrectSuperseded: true,
        meta: { woke: true },
      });
    } else if (action === 'dormant') {
      for (let i = 0; i < 4; i += 1) {
        rec = fitnessStore.recordPenalty(memId, {
          source: 'dismissed',
          meta: { manualDormant: true },
        });
      }
    } else {
      throw Object.assign(new Error('action must be pin | wake | dormant'), { code: 'INVALID_INPUT' });
    }

    if (reflexEngine && typeof reflexEngine.refreshL0Index === 'function') {
      try { withReadonlyDb((db) => reflexEngine.refreshL0Index(db, undefined, { retainDb: Boolean(options.db) })); } catch {}
    }
    return { ok: true, id: memId, action, record: rec };
  }

  /**
   * Darwin-ECHO 权重竞争进化（支持离线客观分或双闸门 LLM 判官盲评）。
   * 严格执行：默认不自动烧额度；强脱敏；单轮 maxJudgeCases 硬封顶 <= 20 题；20 代原子回滚。
   */
  async function evolveNow({
    generations = 6,
    populationSize = 8,
    seed = Date.now() & 0xffff,
    withLlmJudge = false,
    maxJudgeCases = darwinPolicy.maxJudgeCases,
    llmJudgeFn = null,
    llmEndpoint = null,
    evaluateGenomeFn = null,
    selectJudgeCasesFn = null,
    dryRun = false,
  } = {}) {
    if (darwinPolicy.running) {
      return { ok: false, code: 'EVOLUTION_BUSY', error: 'Darwin-ECHO 进化任务正在运行中，请稍候' };
    }
    darwinPolicy.running = true;
    let defaultEvaluator = null;
    try {
      const cappedCases = Math.min(HARD_LLM_JUDGE_MAX_CASES, Math.max(1, Number(maxJudgeCases) || HARD_LLM_JUDGE_MAX_CASES));
      let judgeFn = llmJudgeFn;
      if (withLlmJudge && !judgeFn && llmEndpoint && llmEndpoint.baseUrl && llmEndpoint.apiKey && llmEndpoint.model) {
        judgeFn = createOpenAiCompatibleLlmJudge(llmEndpoint);
      }

      let evalFn = evaluateGenomeFn;
      let pickJudgeCases = selectJudgeCasesFn;
      if (typeof evalFn !== 'function') {
        defaultEvaluator = await createDefaultDarwinEvaluator();
        evalFn = defaultEvaluator.evaluateGenome;
        if (typeof pickJudgeCases !== 'function') {
          pickJudgeCases = defaultEvaluator.selectJudgeCases;
        }
      }

      const effectiveJudgeFn = (withLlmJudge && typeof judgeFn === 'function') ? judgeFn : null;
      const res = await runEvolutionCycle({
        generations: Math.max(1, Math.min(20, Number(generations) || 6)),
        populationSize: Math.max(4, Math.min(16, Number(populationSize) || 8)),
        seed,
        dataDir: genomeDir,
        dryRun: Boolean(dryRun),
        llmJudgeFn: effectiveJudgeFn,
        llmJudgeMaxCases: cappedCases,
        evaluateGenomeFn: evalFn,
        selectJudgeCasesFn: pickJudgeCases || null,
        baselineGenome: activeGenomeState.genome || DEFAULT_ECHO_GENOME,
      });

      darwinPolicy.lastEvolutionAt = nowIso();
      darwinPolicy.lastEvolutionSummary = {
        promoted: Boolean(res.promoted),
        baselineScore: res.baseline?.objectiveScore ?? null,
        championScore: res.champion?.objectiveScore ?? null,
        delta: res.objectiveDelta ?? 0,
        usedLlmJudge: Boolean(effectiveJudgeFn),
        dryRun: Boolean(dryRun),
      };

      if (!dryRun && res.promoted && res.champion?.genome) {
        if (genomeDir) {
          const reloaded = loadActiveGenome(genomeDir);
          activeGenomeState = { ...reloaded, source: reloaded.exists ? 'disk' : 'default' };
        } else {
          activeGenomeState = {
            genome: res.champion.genome,
            generation: (activeGenomeState.generation || 0) + 1,
            history: activeGenomeState.history || [],
            source: 'memory',
          };
        }
        setDefaultEchoGenome(activeGenomeState.genome);
      }

      return {
        ok: true,
        ...res,
        evaluatorSource: defaultEvaluator ? defaultEvaluator.source : 'custom',
        queryCount: defaultEvaluator ? defaultEvaluator.queryCount : null,
      };
    } finally {
      if (defaultEvaluator) {
        try { defaultEvaluator.cleanup(); } catch {}
      }
      darwinPolicy.running = false;
    }
  }

  function rollbackEvolution(targetGeneration = null) {
    if (!genomeDir) {
      return { ok: false, code: 'NO_GENOME_DIR', error: '未配置基因组落盘目录' };
    }
    const rollbackOpts = Number.isInteger(targetGeneration) ? { targetGeneration } : {};
    const res = rollbackGenome(genomeDir, rollbackOpts);
    if (res && res.ok && res.genome) {
      const reloaded = loadActiveGenome(genomeDir);
      activeGenomeState = { ...reloaded, source: reloaded.exists ? 'disk' : 'default' };
      setDefaultEchoGenome(activeGenomeState.genome);
    }
    return res;
  }

  function setAutoWeeklyPolicy({ enabled, maxJudgeCases } = {}) {
    if (typeof enabled === 'boolean') darwinPolicy.autoWeeklyEnabled = enabled;
    if (Number.isFinite(Number(maxJudgeCases))) {
      darwinPolicy.maxJudgeCases = Math.min(HARD_LLM_JUDGE_MAX_CASES, Math.max(1, Math.trunc(Number(maxJudgeCases))));
    }
    if (darwinPolicy.autoWeeklyEnabled && !weeklyTimer) {
      weeklyTimer = setInterval(() => {
        if (!darwinPolicy.autoWeeklyEnabled || darwinPolicy.running) return;
        evolveNow({ generations: 4, withLlmJudge: false }).catch(() => {});
      }, WEEKLY_INTERVAL_MS);
      if (typeof weeklyTimer.unref === 'function') weeklyTimer.unref();
    } else if (!darwinPolicy.autoWeeklyEnabled && weeklyTimer) {
      clearInterval(weeklyTimer);
      weeklyTimer = null;
    }
    return { ...darwinPolicy };
  }

  function getFitnessSnapshot(limit = 50) {
    const l0 = typeof fitnessStore.listByTier === 'function' ? fitnessStore.listByTier(FITNESS_TIERS.L0) : [];
    const active = typeof fitnessStore.listByTier === 'function' ? fitnessStore.listByTier(FITNESS_TIERS.L1) : [];
    const dormant = typeof fitnessStore.listByTier === 'function' ? fitnessStore.listByTier(FITNESS_TIERS.L2) : [];
    l0.sort((a, b) => (b.fitness || 0) - (a.fitness || 0));
    dormant.sort((a, b) => (a.fitness || 0) - (b.fitness || 0));
    return {
      total: l0.length + active.length + dormant.length,
      counts: {
        l0Reflex: l0.length,
        l1Active: active.length,
        l2Dormant: dormant.length,
      },
      l0Reflex: l0.slice(0, limit),
      l2Dormant: dormant.slice(0, limit),
    };
  }

  function getDarwinSnapshot() {
    let loaded = activeGenomeState;
    if (genomeDir) {
      try {
        const fresh = loadActiveGenome(genomeDir);
        if (fresh && fresh.genome) {
          loaded = { ...fresh, source: fresh.exists ? 'disk' : 'default' };
        }
      } catch {}
    }
    return {
      ok: true,
      generation: loaded.generation || 0,
      source: loaded.source || 'default',
      genomePath: genomeDir ? getGenomeFilePath(genomeDir) : null,
      activeGenome: loaded.genome || DEFAULT_ECHO_GENOME,
      history: Array.isArray(loaded.history) ? loaded.history.slice(-20) : [],
      policy: { ...darwinPolicy },
    };
  }

  function getObservabilitySnapshot() {
    const fit = getFitnessSnapshot(20);
    return {
      ok: true,
      version: 'echo-kernel/3.0',
      counters: { ...counters },
      fitness: fit.counts,
      darwin: {
        generation: activeGenomeState.generation || 0,
        autoWeeklyEnabled: darwinPolicy.autoWeeklyEnabled,
        maxJudgeCases: darwinPolicy.maxJudgeCases,
        running: darwinPolicy.running,
        lastEvolutionAt: darwinPolicy.lastEvolutionAt,
        lastEvolutionSummary: darwinPolicy.lastEvolutionSummary,
      },
      recentTracesCount: recentTraces.length,
      latestTrace: recentTraces[0] || null,
    };
  }

  function getRecentTraces(limit = 30) {
    return recentTraces.slice(0, Math.max(1, Math.min(MAX_RECENT_TRACES, Number(limit) || 30)));
  }

  function close() {
    if (weeklyTimer) {
      clearInterval(weeklyTimer);
      weeklyTimer = null;
    }
    if (reflexEngine && typeof reflexEngine.dispose === 'function') {
      try { reflexEngine.dispose(); } catch {}
    }
    if (cachedOnnxReranker && typeof cachedOnnxReranker.dispose === 'function') {
      cachedOnnxReranker.dispose().catch(() => {});
      cachedOnnxReranker = null;
      cachedOnnxTier = null;
    }
    closeCachedReadonlyStore();
  }

  return {
    recall,
    observeOutcome,
    applyFitnessAction,
    evolveNow,
    rollbackEvolution,
    setAutoWeeklyPolicy,
    getFitnessSnapshot,
    getDarwinSnapshot,
    getObservabilitySnapshot,
    getRecentTraces,
    fitnessStore,
    close,
  };
}

export default {
  createEchoMemoryKernel,
  formatReflexTailSection,
  isMemoryCitedInReply,
};
