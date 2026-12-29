// src/agent/session-threads.mjs —— 会话内增量线索归类与 HMM 式活跃权重引擎（Design §§4-5）
//
// 职责：
//   - 在不改动 ECHO / 图记忆 / HMM 存储结构的前提下，纯只读复用 HMM 的 extractTopicTerms /
//     computeTopicSimilarity 与图构建器的 extractStrongEntities、echo-windows 的 isInjectedText；
//   - 维护会话内多条话题线索（Thread）、时间片段（Episode）、质心（Centroid）与代表帧（Medoid）；
//   - 严格贯彻「双判据一致才开新线索」「候选转正防闲聊漂移」「A→B→A 回归同线索」「HMM 衰减权重与里程碑版本链」；
//   - sidecar 持久化至 <dataDir>/sessions/<sid>/threads.json（不碰 frames.jsonl，丢失可无损重建）。

import { isMachineUser } from '../memory/huanqi/history-archive.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { FRAME } from '../session/frame.mjs';
import { extractTopicTerms, computeTopicSimilarity } from '../db/echo-graph-hmm.mjs';
import { extractStrongEntities } from '../db/echo-graph-builder.mjs';
import { isInjectedText } from '../db/echo-windows.mjs';
import { stripInject } from '../organs/compaction.mjs';

export const THREAD_SIDECAR_VERSION = 1;
export const THREAD_SIDECAR_FILENAME = 'threads.json';
const SUMMARY_FRAME_TYPE = FRAME.SUMMARY || 'summary';

export const THREAD_DEFAULTS = Object.freeze({
  vecWeight: 0.60,
  termWeight: 0.25,
  entityWeight: 0.15,
  tauVec: 0.55,
  tauTerm: 0.14,
  gapMs: 2 * 60 * 60 * 1000,   // 2 小时，与既视感 episode 切分口径一致
  candidateMinFrames: 3,
  candidateMinTurns: 2,
  seedBoost: 0.36,
  maxTurnBoost: 0.56,
  stayDecay: 0.82,
  shiftReclaim: 0.12,
  evictFloor: 0.06,
  maxWeight: 1.50,
  milestoneDelta: 0.22,
  maxTopicTerms: 36,
  maxEntities: 32,
});

function round4(n) {
  return Math.round((Number(n) || 0) * 10000) / 10000;
}

function cosineSim(a, b) {
  if (!Array.isArray(a) || !Array.isArray(b) || !a.length || a.length !== b.length) return null;
  let dot = 0;
  let na = 0;
  let nb = 0;
  for (let i = 0; i < a.length; i++) {
    const x = Number(a[i]) || 0;
    const y = Number(b[i]) || 0;
    dot += x * y;
    na += x * x;
    nb += y * y;
  }
  if (na <= 0 || nb <= 0) return 0;
  return dot / (Math.sqrt(na) * Math.sqrt(nb));
}

function updateMeanVector(centroid, count, vec) {
  if (!Array.isArray(vec) || !vec.length) return centroid || null;
  if (!Array.isArray(centroid) || centroid.length !== vec.length || count <= 0) {
    return vec.map((v) => Number(v) || 0);
  }
  const n = count + 1;
  const out = new Array(vec.length);
  for (let i = 0; i < vec.length; i++) {
    out[i] = ((Number(centroid[i]) || 0) * count + (Number(vec[i]) || 0)) / n;
  }
  return out;
}

function jaccardSet(a, b) {
  const sa = a instanceof Set ? a : new Set(Array.isArray(a) ? a : []);
  const sb = b instanceof Set ? b : new Set(Array.isArray(b) ? b : []);
  if (!sa.size || !sb.size) return { score: 0, shared: [] };
  const shared = [];
  for (const x of sa) {
    if (sb.has(x)) shared.push(x);
  }
  if (!shared.length) return { score: 0, shared };
  const union = sa.size + sb.size - shared.length;
  return { score: union > 0 ? shared.length / union : 0, shared };
}

/** 清理对话正文，去除注入块与宿主 XML 包裹标签、保留纯图提示。 */
export function cleanDialogFrameText(frame) {
  if (isMachineUser(frame)) return '';
  if (!frame || typeof frame !== 'object') return '';
  const type = String(frame.type || '');
  if (type === FRAME.USER || type === FRAME.ASSISTANT) {
    let raw = String(frame.text ?? frame.content ?? '');
    raw = raw
      .replace(/<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>/gi, '')
      .replace(/<\/?(?:USER_REQUEST|CONTEXT_SUMMARY|SYSTEM_MESSAGE)>/gi, '')
      .trim();
    const cleaned = stripInject(raw).trim();
    if (cleaned) {
      if (isInjectedText(cleaned)) return '';
      return cleaned;
    }
    if (type === FRAME.USER && Array.isArray(frame.images) && frame.images.length > 0) {
      return `[附带 ${frame.images.length} 张图片]`;
    }
    return '';
  }
  // 既视感首轮会话接续帧视作对话背景（不丢弃）
  if ((type === FRAME.SYSTEM || type === SUMMARY_FRAME_TYPE) && frame.kind === 'dejavu-continuity') {
    return String(frame.text || '').trim();
  }
  return '';
}

function isDialogueLikeFrame(frame) {
  if (!frame || typeof frame !== 'object') return false;
  if (frame.type === FRAME.USER || frame.type === FRAME.ASSISTANT) return true;
  if ((frame.type === FRAME.SYSTEM || frame.type === SUMMARY_FRAME_TYPE) && frame.kind === 'dejavu-continuity') return true;
  return false;
}

const TITLE_NOISE_TOKENS = new Set([
  'is', 'to', 'in', 'of', 'on', 'at', 'by', 'or', 'as', 'an', 'be', 'do', 'no', 'ok', 'id',
  'file', 'files', 'txt', 'json', 'jsonl', 'mjs', 'js', 'ts', 'rs', 'md', 'http', 'https',
  'user', 'request', 'assistant', 'system', 'output', 'error', 'true', 'false', 'null',
]);

/** 根据词频表和强实体生成 <= 14 字的确定性规则标题。 */
export function buildRuleThreadTitle(topicBagObj = {}, entities = [], fallbackText = '') {
  const rankedTerms = Object.entries(topicBagObj || {})
    .filter(([k]) => k && k.length >= 2 && !TITLE_NOISE_TOKENS.has(k.toLowerCase()))
    .sort((a, b) => (b[1] - a[1]) || (b[0].length - a[0].length));

  const pieces = [];
  let len = 0;

  // 优先挑出高区分度的文件名/模块实体（排除无意义的临时文件名如 output.txt）
  for (const ent of (Array.isArray(entities) ? entities : [])) {
    const clean = String(ent || '').replace(/^(?:file|sym|tech|id|pkg|mod|dom):/, '').split('/').pop() || '';
    if (!clean || clean.length > 14 || /^(?:output|input|temp|tmp|index|main)\.[a-z0-9]+$/i.test(clean)) continue;
    if (TITLE_NOISE_TOKENS.has(clean.toLowerCase())) continue;
    if (pieces.some((p) => p.toLowerCase() === clean.toLowerCase())) continue;
    if (len + clean.length + (pieces.length ? 1 : 0) <= 14) {
      pieces.push(clean);
      len += clean.length + (pieces.length > 1 ? 1 : 0);
      if (pieces.length >= 1) break;
    }
  }

  for (const [term] of rankedTerms) {
    if (pieces.some((p) => p.toLowerCase().includes(term.toLowerCase()) || term.toLowerCase().includes(p.toLowerCase()))) {
      continue;
    }
    const addLen = term.length + (pieces.length ? 1 : 0);
    if (len + addLen > 14) continue;
    pieces.push(term);
    len += addLen;
    if (pieces.length >= 3 || len >= 10) break;
  }

  if (pieces.length) return pieces.join('·').slice(0, 14);
  const fb = String(fallbackText || '').replace(/\s+/g, ' ').trim();
  return fb ? fb.slice(0, 14) : '对话主题';
}

function updateTopicBag(bagObj, terms, maxTerms) {
  const next = { ...(bagObj || {}) };
  for (const t of (Array.isArray(terms) ? terms : [])) {
    if (!t) continue;
    next[t] = (Number(next[t]) || 0) + 1;
  }
  const entries = Object.entries(next);
  if (entries.length <= maxTerms) return next;
  entries.sort((a, b) => b[1] - a[1]);
  const trimmed = {};
  for (const [k, v] of entries.slice(0, maxTerms)) trimmed[k] = v;
  return trimmed;
}

function mergeEntities(existing, incoming, maxEntities) {
  const out = [];
  const seen = new Set();
  for (const x of [...(Array.isArray(existing) ? existing : []), ...(Array.isArray(incoming) ? incoming : [])]) {
    if (!x || seen.has(x)) continue;
    seen.add(x);
    out.push(x);
    if (out.length >= maxEntities) break;
  }
  return out;
}

/** 计算片段内哪条真实帧离线索质心最近（优先用户帧，无向量时用词项覆盖度做质心代理）。 */
function pickMedoidFrame(epFrames, threadCentroid, threadTopicBag) {
  if (!Array.isArray(epFrames) || !epFrames.length) return null;
  const candidates = epFrames.filter((f) => f && f.cleanText && f.cleanText.length >= 2);
  if (!candidates.length) return epFrames[0];

  const userCands = candidates.filter((f) => f.role === FRAME.USER);
  const pool = userCands.length ? userCands : candidates;
  const bagKeys = Object.keys(threadTopicBag || {});

  let best = pool[0];
  let bestScore = -1;

  for (const item of pool) {
    let score = 0;
    const vs = (threadCentroid && item.vector) ? cosineSim(item.vector, threadCentroid) : null;
    if (vs !== null) {
      score = vs;
    } else if (bagKeys.length && item.terms && item.terms.length) {
      const sim = computeTopicSimilarity(item.terms, bagKeys);
      score = sim.similarity;
    }
    // 信息量微调：避免选中过短的「好的」「嗯」
    const lenBonus = Math.min(0.08, Math.min(item.cleanText.length, 80) / 1000);
    const total = score + lenBonus;
    if (total > bestScore) {
      bestScore = total;
      best = item;
    }
  }
  return best;
}

export function createEmptyThreadState(sessionId) {
  return {
    version: THREAD_SIDECAR_VERSION,
    sessionId: String(sessionId || ''),
    lastSeq: 0,
    nextThreadNum: 1,
    nextEpisodeNum: 1,
    nextTurnOrdinal: 1,
    activeThreadId: null,
    lastRoutedThreadId: null,
    threads: [],
    candidates: [],
    updatedAt: Date.now(),
  };
}

/** 轻量级单步归类（供同步/异步复用）。 */
function createThreadObj(state, seedItem, opts) {
  const threadId = `T${state.nextThreadNum++}`;
  const topicBag = updateTopicBag({}, seedItem.terms, opts.maxTopicTerms);
  const entities = mergeEntities([], seedItem.entities, opts.maxEntities);
  const title = buildRuleThreadTitle(topicBag, entities, seedItem.cleanText);
  return {
    threadId,
    title,
    titleLockedByModel: false,
    status: 'active',
    weight: round4(opts.seedBoost),
    lastMilestoneWeight: round4(opts.seedBoost),
    state: '',
    stateUpdatedAt: seedItem.t,
    stateHistory: [],
    centroid: seedItem.vector ? seedItem.vector.slice() : null,
    centroidCount: seedItem.vector ? 1 : 0,
    topicBag,
    entities,
    lastActivityAt: seedItem.t,
    lastSeq: seedItem.seq,
    episodes: [],
  };
}

function appendItemToThreadEpisode(state, thread, item, opts, { forceNewEpisode = false } = {}) {
  const prevEp = thread.episodes.length ? thread.episodes[thread.episodes.length - 1] : null;
  const timeGap = prevEp ? (item.t - prevEp.tEnd) : 0;
  const needNewEp = !prevEp || forceNewEpisode || timeGap >= opts.gapMs;

  if (needNewEp) {
    const ep = {
      episodeId: `E${state.nextEpisodeNum++}`,
      threadId: thread.threadId,
      tStart: item.t,
      tEnd: item.t,
      seqFrom: item.seq,
      seqTo: item.seq,
      medoidSeq: item.seq,
      medoidText: item.cleanText.slice(0, 180),
      medoidRole: item.role,
      frameCount: 1,
      toolNames: item.toolNames ? item.toolNames.slice() : [],
      _samples: [{
        seq: item.seq,
        t: item.t,
        role: item.role,
        cleanText: item.cleanText.slice(0, 220),
        terms: item.terms.slice(0, 16),
        vector: item.vector || null,
      }],
    };
    thread.episodes.push(ep);
  } else {
    prevEp.tEnd = Math.max(prevEp.tEnd, item.t);
    prevEp.seqTo = Math.max(prevEp.seqTo, item.seq);
    prevEp.frameCount += 1;
    if (item.toolNames && item.toolNames.length) {
      const s = new Set(prevEp.toolNames || []);
      for (const tn of item.toolNames) s.add(tn);
      prevEp.toolNames = [...s];
    }
    if (!Array.isArray(prevEp._samples)) prevEp._samples = [];
    if (prevEp._samples.length < 24) {
      prevEp._samples.push({
        seq: item.seq,
        t: item.t,
        role: item.role,
        cleanText: item.cleanText.slice(0, 220),
        terms: item.terms.slice(0, 16),
        vector: item.vector || null,
      });
    }
  }

  // 更新线索质心、词包、实体与代表帧
  if (item.vector) {
    thread.centroid = updateMeanVector(thread.centroid, thread.centroidCount || 0, item.vector);
    thread.centroidCount = (thread.centroidCount || 0) + 1;
  }
  thread.topicBag = updateTopicBag(thread.topicBag, item.terms, opts.maxTopicTerms);
  thread.entities = mergeEntities(thread.entities, item.entities, opts.maxEntities);
  thread.lastActivityAt = Math.max(Number(thread.lastActivityAt) || 0, item.t);
  thread.lastSeq = Math.max(Number(thread.lastSeq) || 0, item.seq);
  if (!thread.titleLockedByModel) {
    thread.title = buildRuleThreadTitle(thread.topicBag, thread.entities, item.cleanText);
  }

  const curEp = thread.episodes[thread.episodes.length - 1];
  const medoid = pickMedoidFrame(curEp._samples, thread.centroid, thread.topicBag);
  if (medoid) {
    curEp.medoidSeq = medoid.seq;
    curEp.medoidText = String(medoid.cleanText || '').slice(0, 180);
    curEp.medoidRole = medoid.role;
  }
}

function scoreItemAgainstThread(item, thread, opts) {
  const bagKeys = Object.keys(thread.topicBag || {});
  const termRes = computeTopicSimilarity(item.terms, bagKeys);
  const entRes = jaccardSet(item.entities, thread.entities);
  const vecSim = (item.vector && thread.centroid) ? cosineSim(item.vector, thread.centroid) : null;

  let score;
  if (vecSim !== null) {
    score = opts.vecWeight * vecSim + opts.termWeight * termRes.similarity + opts.entityWeight * entRes.score;
  } else {
    // 向量模型不可用时的确定性降级（Design §5.8）：词项 0.65 + 实体 0.35
    score = 0.65 * termRes.similarity + 0.35 * entRes.score;
  }

  return {
    score: round4(score),
    vecSim: vecSim !== null ? round4(vecSim) : null,
    termSim: round4(termRes.similarity),
    entitySim: round4(entRes.score),
    sharedTerms: termRes.sharedTerms,
    sharedEntities: entRes.shared,
  };
}

/**
 * 增量将一批原始会话帧（通常为自 lastSeq 之后的新帧）归入线索状态。
 * 纯函数式演进（原地修改并返回 state），同时支持同步（无向量）与异步（带 embedder）。
 */
export function ingestFramesIntoThreadStateSync(state, frames, optsInput = {}) {
  const opts = { ...THREAD_DEFAULTS, ...(optsInput || {}) };
  const list = Array.isArray(frames) ? frames : [];
  if (!list.length) return state;

  // 收集按 seq 递增的新帧，同时顺手归拢伴随的工具名
  const ordered = list
    .filter((f) => f && typeof f === 'object' && f.type !== FRAME.SESSION && Number(f.seq) > Number(state.lastSeq || 0))
    .sort((a, b) => (Number(a.seq) || 0) - (Number(b.seq) || 0));

  if (!ordered.length) return state;

  // 按 USER 帧切分回合批次，使 HMM 衰减权重按「回合」而不是按单条助手回复过度衰减
  const turns = [];
  let curTurn = { items: [], toolNames: [] };
  for (const f of ordered) {
    if (f.type === FRAME.TOOL_CALL && f.name) {
      curTurn.toolNames.push(String(f.name));
      state.lastSeq = Math.max(Number(state.lastSeq) || 0, Number(f.seq) || 0);
      continue;
    }
    if (!isDialogueLikeFrame(f)) {
      state.lastSeq = Math.max(Number(state.lastSeq) || 0, Number(f.seq) || 0);
      continue;
    }
    const cleanText = cleanDialogFrameText(f);
    state.lastSeq = Math.max(Number(state.lastSeq) || 0, Number(f.seq) || 0);
    if (!cleanText) continue;

    if (f.type === FRAME.USER && curTurn.items.length > 0) {
      turns.push(curTurn);
      curTurn = { items: [], toolNames: [] };
    }
    const terms = extractTopicTerms(cleanText, { maxTerms: 24 });
    const entities = extractStrongEntities(cleanText, { maxEntities: 16 });
    const t = Number(f.t) || Date.now();
    curTurn.items.push({
      seq: Number(f.seq) || 0,
      t,
      role: f.type === FRAME.USER ? FRAME.USER : FRAME.ASSISTANT,
      cleanText,
      terms,
      entities,
      vector: Array.isArray(f.__vector) ? f.__vector : null,
      toolNames: [],
    });
  }
  if (curTurn.items.length > 0) turns.push(curTurn);
  if (!turns.length) {
    state.updatedAt = Date.now();
    return state;
  }

  for (const turn of turns) {
    const turnOrd = (state.nextTurnOrdinal = (Number(state.nextTurnOrdinal) || 0) + 1);
    for (const it of turn.items) it.turnOrdinal = turnOrd;
    if (turn.toolNames.length && turn.items.length) {
      turn.items[turn.items.length - 1].toolNames = [...new Set(turn.toolNames)];
    }

    // ★ 按「完整回合（USER + 对应 ASSISTANT 回复）」作为原子语义单元路由，
    //   根治「用户说中文进 T1、助手引代码名进 T3」的轮内乒乓裂片问题！
    const turnTermsSet = new Set();
    const turnEntitiesSet = new Set();
    let turnMeanVec = null;
    let turnVecCount = 0;
    for (const it of turn.items) {
      for (const tm of it.terms) turnTermsSet.add(tm);
      for (const en of it.entities) turnEntitiesSet.add(en);
      if (it.vector) {
        turnMeanVec = updateMeanVector(turnMeanVec, turnVecCount, it.vector);
        turnVecCount++;
      }
    }
    const turnProbe = {
      seq: turn.items[0].seq,
      t: turn.items[0].t,
      role: turn.items[0].role,
      cleanText: turn.items.map((x) => x.cleanText).join(' ').slice(0, 400),
      terms: [...turnTermsSet].slice(0, 32),
      entities: [...turnEntitiesSet].slice(0, 20),
      vector: turnMeanVec,
    };

    const touchedThreadCounts = new Map();
    const prevActiveId = state.activeThreadId;
    let turnTargetThreadId = prevActiveId;

    // 极短追问 / 寒暄（整轮都几乎无词项也无实体）：直接归入当前活跃线索，绝不开新线（Design §9.3）
    const isShortFollowup = turnProbe.terms.length < 2 && turnProbe.entities.length === 0;

    if (state.threads.length === 0) {
      const th = createThreadObj(state, turnProbe, opts);
      state.threads.push(th);
      for (let ti = 0; ti < turn.items.length; ti++) {
        appendItemToThreadEpisode(state, th, turn.items[ti], opts, { forceNewEpisode: ti === 0 });
      }
      state.activeThreadId = th.threadId;
      state.lastRoutedThreadId = th.threadId;
      touchedThreadCounts.set(th.threadId, turn.items.length);
      turnTargetThreadId = th.threadId;
    } else if (isShortFollowup) {
      const active = state.threads.find((x) => x.threadId === (state.lastRoutedThreadId || state.activeThreadId)) || state.threads[0];
      for (const it of turn.items) {
        appendItemToThreadEpisode(state, active, it, opts, { forceNewEpisode: false });
      }
      touchedThreadCounts.set(active.threadId, turn.items.length);
      turnTargetThreadId = active.threadId;
    } else {
      // 对所有现存线索打分，找出整轮最佳归宿
      let bestThread = null;
      let bestEval = null;
      for (const th of state.threads) {
        const ev = scoreItemAgainstThread(turnProbe, th, opts);
        if (!bestEval || ev.score > bestEval.score) {
          bestThread = th;
          bestEval = ev;
        }
      }

      // 保守双判据（Design §5.3）：向量、词项、强实体全部说「不是这条线」才判定离开现存线索
      const vecSaysDiff = bestEval.vecSim === null ? true : bestEval.vecSim < opts.tauVec;
      const termSaysDiff = bestEval.termSim < opts.tauTerm;
      const entitySaysDiff = bestEval.sharedEntities.length === 0;
      const allSayDifferent = vecSaysDiff && termSaysDiff && entitySaysDiff;

      if (!allSayDifferent && bestThread) {
        const returnedFromOther = Boolean(state.lastRoutedThreadId && state.lastRoutedThreadId !== bestThread.threadId);
        for (let ti = 0; ti < turn.items.length; ti++) {
          appendItemToThreadEpisode(state, bestThread, turn.items[ti], opts, { forceNewEpisode: ti === 0 && returnedFromOther });
        }
        state.lastRoutedThreadId = bestThread.threadId;
        touchedThreadCounts.set(bestThread.threadId, turn.items.length);
        turnTargetThreadId = bestThread.threadId;
      } else {
        // 所有信号均不同 → 整轮进入候选线索池（累计 ≥3 帧或跨 ≥2 回合才转正，防单句闲聊开新线）
        let bestCand = null;
        let bestCandSim = -1;
        for (const cand of state.candidates) {
          const ev = scoreItemAgainstThread(turnProbe, cand, opts);
          if (ev.score > bestCandSim && (ev.termSim >= opts.tauTerm || ev.sharedEntities.length > 0 || (ev.vecSim !== null && ev.vecSim >= opts.tauVec))) {
            bestCand = cand;
            bestCandSim = ev.score;
          }
        }

        const turnTag = turn.items[0].seq;
        if (!bestCand) {
          bestCand = {
            items: turn.items.slice(),
            turnTags: [turnTag],
            centroid: turnProbe.vector ? turnProbe.vector.slice() : null,
            centroidCount: turnProbe.vector ? 1 : 0,
            topicBag: updateTopicBag({}, turnProbe.terms, opts.maxTopicTerms),
            entities: mergeEntities([], turnProbe.entities, opts.maxEntities),
            lastActivityAt: turn.items[turn.items.length - 1].t,
          };
          state.candidates.push(bestCand);
          if (state.candidates.length > 8) state.candidates.shift();
        } else {
          for (const it of turn.items) bestCand.items.push(it);
          if (!bestCand.turnTags.includes(turnTag)) bestCand.turnTags.push(turnTag);
          if (turnProbe.vector) {
            bestCand.centroid = updateMeanVector(bestCand.centroid, bestCand.centroidCount || 0, turnProbe.vector);
            bestCand.centroidCount = (bestCand.centroidCount || 0) + 1;
          }
          bestCand.topicBag = updateTopicBag(bestCand.topicBag, turnProbe.terms, opts.maxTopicTerms);
          bestCand.entities = mergeEntities(bestCand.entities, turnProbe.entities, opts.maxEntities);
          bestCand.lastActivityAt = turn.items[turn.items.length - 1].t;
        }

        // 达到转正门槛（≥3 帧或跨 ≥2 回合，且若只有 1 轮必须至少有 2 条实质对话帧防单句闲聊）
        if (bestCand.items.length >= opts.candidateMinFrames || bestCand.turnTags.length >= opts.candidateMinTurns) {
          const idx = state.candidates.indexOf(bestCand);
          if (idx >= 0) state.candidates.splice(idx, 1);
          const sortedItems = bestCand.items.slice().sort((a, b) => (a.seq - b.seq) || (a.t - b.t));
          const th = createThreadObj(state, sortedItems[0], opts);
          state.threads.push(th);
          for (let ci = 0; ci < sortedItems.length; ci++) {
            const prevIt = ci > 0 ? sortedItems[ci - 1] : null;
            const curIt = sortedItems[ci];
            const interleavedOtherTurn = Boolean(
              prevIt && curIt.turnOrdinal != null && prevIt.turnOrdinal != null && curIt.turnOrdinal > prevIt.turnOrdinal + 1
            );
            appendItemToThreadEpisode(state, th, curIt, opts, { forceNewEpisode: ci === 0 || interleavedOtherTurn });
          }
          state.lastRoutedThreadId = th.threadId;
          touchedThreadCounts.set(th.threadId, sortedItems.length);
          turnTargetThreadId = th.threadId;
        } else {
          // 候选轮未转正：标记路由已短暂离开原线索，避免原线索下轮回归时把区间拉成包住候选帧的重叠大区间
          state.lastRoutedThreadId = '__candidate__';
        }
      }
    }

    // ── 回合级 HMM 式活跃度权重更新（Design §5.4）──
    const shifted = Boolean(prevActiveId && turnTargetThreadId && prevActiveId !== turnTargetThreadId && touchedThreadCounts.has(turnTargetThreadId));
    for (const th of state.threads) {
      const hitCount = touchedThreadCounts.get(th.threadId) || 0;
      if (hitCount > 0) {
        const boost = Math.min(opts.maxTurnBoost, opts.seedBoost + 0.05 * Math.max(0, hitCount - 1));
        th.weight = round4(Math.min(opts.maxWeight, (Number(th.weight) || 0) + boost));
        if (th.status === 'dormant') th.status = 'active';
      } else if (shifted && th.threadId === prevActiveId) {
        th.weight = round4((Number(th.weight) || 0) * opts.shiftReclaim);
      } else {
        th.weight = round4((Number(th.weight) || 0) * opts.stayDecay);
      }
      if (th.status !== 'closed' && th.weight < opts.evictFloor) {
        th.status = 'dormant';
      }
    }

    // 选出权重最高的活跃线索
    let topThread = null;
    for (const th of state.threads) {
      if (!topThread || th.weight > topThread.weight || (th.weight === topThread.weight && th.lastActivityAt > topThread.lastActivityAt)) {
        topThread = th;
      }
    }
    if (topThread) {
      state.activeThreadId = topThread.threadId;
      if (topThread.status === 'dormant') topThread.status = 'active';
    }
  }

  state.updatedAt = Date.now();
  return state;
}

/**
 * 异步增量归类（支持可选本地句向量 embedder；embedder 不可用或抛错时无损降级到词项+实体）。
 */
export async function ingestFramesIntoThreadState(state, frames, opts = {}) {
  const list = Array.isArray(frames) ? frames : [];
  if (!list.length) return state;

  const embedder = typeof opts.embedder === 'function' ? opts.embedder : null;
  if (!embedder) {
    return ingestFramesIntoThreadStateSync(state, list, opts);
  }

  // 仅对新增且有效的对话帧批量算向量
  const targets = [];
  const texts = [];
  for (const f of list) {
    if (!f || Number(f.seq) <= Number(state.lastSeq || 0) || !isDialogueLikeFrame(f)) continue;
    const cleaned = cleanDialogFrameText(f);
    if (!cleaned) continue;
    targets.push(f);
    texts.push(cleaned.slice(0, 512));
  }

  let vectors = null;
  if (texts.length) {
    try {
      const out = await embedder(texts);
      if (Array.isArray(out) && out.length === texts.length) vectors = out;
    } catch {
      vectors = null;
    }
  }

  if (!vectors) {
    return ingestFramesIntoThreadStateSync(state, list, opts);
  }

  const vecMap = new Map();
  for (let i = 0; i < targets.length; i++) {
    const v = vectors[i];
    if (v && (Array.isArray(v) || ArrayBuffer.isView(v))) {
      vecMap.set(targets[i], Array.from(v));
    }
  }
  const annotated = list.map((f) => (vecMap.has(f) ? { ...f, __vector: vecMap.get(f) } : f));
  return ingestFramesIntoThreadStateSync(state, annotated, opts);
}

/** 将未转正的候选缓冲帧在压缩时刻无损收口进最近/活跃线索（绝不丢任何一帧）。 */
export function flushCandidatesForCompaction(state, optsInput = {}) {
  const opts = { ...THREAD_DEFAULTS, ...(optsInput || {}) };
  if (!state || !Array.isArray(state.candidates) || !state.candidates.length) return state;

  const pending = state.candidates.splice(0, state.candidates.length);
  for (const cand of pending) {
    if (!cand || !Array.isArray(cand.items) || !cand.items.length) continue;
    // 若候选自己跨了 >=2 帧且无任何线索，或时间上独立，优先挂到活跃线索的新片段避免丢失
    let target = state.threads.find((t) => t.threadId === state.activeThreadId) || state.threads[0] || null;
    if (!target) {
      target = createThreadObj(state, cand.items[0], opts);
      state.threads.push(target);
      state.activeThreadId = target.threadId;
    }
    const sortedItems = cand.items.slice().sort((a, b) => (a.seq - b.seq) || (a.t - b.t));
    for (let i = 0; i < sortedItems.length; i++) {
      const prevIt = i > 0 ? sortedItems[i - 1] : null;
      const curIt = sortedItems[i];
      const interleavedOtherTurn = Boolean(
        prevIt && curIt.turnOrdinal != null && prevIt.turnOrdinal != null && curIt.turnOrdinal > prevIt.turnOrdinal + 1
      );
      appendItemToThreadEpisode(state, target, curIt, opts, { forceNewEpisode: i === 0 || interleavedOtherTurn });
    }
    target.episodes.sort((a, b) => (a.seqFrom - b.seqFrom) || (a.tStart - b.tStart));
  }
  return state;
}

// ── Sidecar 持久化（<dataDir>/sessions/<sid>/threads.json） ──────────────

export function threadSidecarPath(store, sessionId) {
  if (!store || !sessionId) return null;
  if (typeof store.dir === 'function') {
    return path.join(store.dir(sessionId), THREAD_SIDECAR_FILENAME);
  }
  if (store.root) {
    return path.join(store.root, String(sessionId), THREAD_SIDECAR_FILENAME);
  }
  return null;
}

/** 序列化前剥除体积大的样本向量缓存，保持 sidecar 紧凑快速。 */
function serializeThreadState(state) {
  return {
    version: THREAD_SIDECAR_VERSION,
    sessionId: state.sessionId,
    lastSeq: state.lastSeq,
    nextThreadNum: state.nextThreadNum,
    nextEpisodeNum: state.nextEpisodeNum,
    activeThreadId: state.activeThreadId,
    lastRoutedThreadId: state.lastRoutedThreadId,
    updatedAt: state.updatedAt || Date.now(),
    threads: (state.threads || []).map((th) => ({
      ...th,
      episodes: (th.episodes || []).map((ep) => ({
        episodeId: ep.episodeId,
        threadId: ep.threadId,
        tStart: ep.tStart,
        tEnd: ep.tEnd,
        seqFrom: ep.seqFrom,
        seqTo: ep.seqTo,
        medoidSeq: ep.medoidSeq,
        medoidText: ep.medoidText,
        medoidRole: ep.medoidRole,
        frameCount: ep.frameCount,
        toolNames: ep.toolNames || [],
        // 只保留最近 6 条精简样本供增量更新 medoid，不存重向量
        _samples: Array.isArray(ep._samples)
          ? ep._samples.slice(-6).map((s) => ({
              seq: s.seq,
              t: s.t,
              role: s.role,
              cleanText: s.cleanText,
              terms: s.terms,
            }))
          : [],
      })),
    })),
    candidates: (state.candidates || []).map((c) => ({
      ...c,
      items: (c.items || []).map((it) => ({
        seq: it.seq,
        t: it.t,
        role: it.role,
        cleanText: it.cleanText,
        terms: it.terms,
        entities: it.entities,
        toolNames: it.toolNames || [],
      })),
    })),
  };
}

export function loadThreadSidecar(store, sessionId) {
  const fp = threadSidecarPath(store, sessionId);
  if (!fp || !fs.existsSync(fp)) return null;
  try {
    const raw = JSON.parse(fs.readFileSync(fp, 'utf8'));
    if (!raw || raw.version !== THREAD_SIDECAR_VERSION || !Array.isArray(raw.threads)) {
      return null;
    }
    return raw;
  } catch {
    return null;
  }
}

export function saveThreadSidecar(store, sessionId, state) {
  const fp = threadSidecarPath(store, sessionId);
  if (!fp) return false;
  try {
    fs.mkdirSync(path.dirname(fp), { recursive: true });
    const tmp = fp + '.tmp';
    fs.writeFileSync(tmp, JSON.stringify(serializeThreadState(state)), 'utf8');
    try {
      fs.renameSync(tmp, fp);
    } catch {
      if (fs.existsSync(fp)) fs.unlinkSync(fp);
      fs.renameSync(tmp, fp);
    }
    return true;
  } catch {
    return false;
  }
}

function loadFramesForThreadSync(store, sid, existingState) {
  if (!store || !sid) return [];
  if (typeof store.exists === 'function' && !store.exists(sid)) return [];

  const lastSeq = existingState ? Number(existingState.lastSeq || 0) : -1;
  if (existingState && typeof store.tailFrames === 'function') {
    for (const win of [200, 1000]) {
      const tailed = store.tailFrames(sid, win);
      if (!tailed || !Array.isArray(tailed.frames)) return [];
      const list = tailed.frames;
      const maxSeq = list.reduce((m, f) => Math.max(m, Number(f && f.seq) || 0), 0);
      if (lastSeq > maxSeq) {
        // sidecar lastSeq 超前（例如文件被回滚/截断），需要全量重建
        break;
      }
      if (!tailed.truncated) return list;
      const firstSeq = list.length ? Number(list[0] && list[0].seq) : NaN;
      if (Number.isFinite(firstSeq) && firstSeq <= lastSeq + 1) {
        return list;
      }
    }
  }

  if (typeof store.load === 'function') {
    const loaded = store.load(sid);
    return loaded && Array.isArray(loaded.frames) ? loaded.frames : [];
  }
  return [];
}

/**
 * 读取或从 frames.jsonl 自动重建线索状态，并追平到最新帧（可选落盘）。
 */
export async function syncSessionThreads({
  store,
  sessionId,
  frames = null,
  embedder = null,
  persist = true,
  readonly = false,
  opts = {},
} = {}) {
  const sid = String(sessionId || '').trim();
  if (!sid) return createEmptyThreadState('');

  let state = loadThreadSidecar(store, sid);
  let allFrames = Array.isArray(frames) ? frames : null;
  if (!allFrames) {
    allFrames = loadFramesForThreadSync(store, sid, state);
  }
  allFrames = allFrames || [];

  // sidecar 丢失、损坏，或记录的 lastSeq 超过当前帧最大 seq 时，无损从全量帧重建
  const maxFrameSeq = allFrames.reduce((m, f) => Math.max(m, Number(f && f.seq) || 0), 0);
  if (!state || Number(state.lastSeq || 0) > maxFrameSeq) {
    state = createEmptyThreadState(sid);
  }

  const prevLastSeq = Number(state.lastSeq || 0);
  await ingestFramesIntoThreadState(state, allFrames, { ...opts, embedder });

  if (persist && !readonly && (Number(state.lastSeq || 0) !== prevLastSeq || !loadThreadSidecar(store, sid))) {
    saveThreadSidecar(store, sid, state);
  }
  return state;
}

/** 同步版本（供同步 compactNativeSession 与单测直接调用）。 */
export function syncSessionThreadsSync({
  store,
  sessionId,
  frames = null,
  persist = false,
  readonly = false,
  opts = {},
} = {}) {
  const sid = String(sessionId || '').trim();
  if (!sid) return createEmptyThreadState('');

  let state = loadThreadSidecar(store, sid);
  let allFrames = Array.isArray(frames) ? frames : null;
  if (!allFrames) {
    allFrames = loadFramesForThreadSync(store, sid, state);
  }
  allFrames = allFrames || [];

  const maxFrameSeq = allFrames.reduce((m, f) => Math.max(m, Number(f && f.seq) || 0), 0);
  if (!state || Number(state.lastSeq || 0) > maxFrameSeq) {
    state = createEmptyThreadState(sid);
  }

  const prevLastSeq = Number(state.lastSeq || 0);
  ingestFramesIntoThreadStateSync(state, allFrames, opts);

  if (persist && !readonly && (Number(state.lastSeq || 0) !== prevLastSeq || !loadThreadSidecar(store, sid))) {
    saveThreadSidecar(store, sid, state);
  }
  return state;
}

/** 记录线索里程碑状态版本（仅在决定/完成/翻转或权重净增 >= milestoneDelta 时写新版本，Design §5.5）。 */
export function recordThreadMilestoneState(thread, {
  text,
  atMs,
  reason = 'milestone',
  ptr = '',
  force = false,
  milestoneDelta = THREAD_DEFAULTS.milestoneDelta,
} = {}) {
  if (!thread || !text) return false;
  const clean = String(text).replace(/\s+/g, ' ').trim().slice(0, 60);
  if (!clean) return false;

  const weightGain = (Number(thread.weight) || 0) - (Number(thread.lastMilestoneWeight) || 0);
  const isFirst = !thread.state;
  const shouldUpdate = force || isFirst || weightGain >= milestoneDelta;
  if (!shouldUpdate) return false;

  if (thread.state && thread.state !== clean) {
    if (!Array.isArray(thread.stateHistory)) thread.stateHistory = [];
    thread.stateHistory.push({
      text: thread.state,
      validFrom: Number(thread.stateUpdatedAt) || Number(thread.lastActivityAt) || atMs,
      validUntil: atMs,
      reason,
      ptr: ptr || null,
    });
    if (thread.stateHistory.length > 20) thread.stateHistory.shift();
  }
  thread.state = clean;
  thread.stateUpdatedAt = atMs;
  thread.lastMilestoneWeight = Number(thread.weight) || 0;
  return true;
}
