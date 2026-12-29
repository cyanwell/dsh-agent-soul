// src/agent/checkpoint-timeline.mjs —— 「线索 × 时间」两段式会话检查点生成器、校验器、分级合并与渲染器（Design §§3, 6, 7）
//
// 七条铁律落点：
//   1. 时间（tStart/tEnd）与门牌（v4log:<sid>#seq=...）100% 由代码写入，绝不交由模型推算；
//   2. 检查点内只存绝对时间（默认 UTC+8），禁用裸相对时间词；
//   3. 原帧与检查点均只追加；
//   4. 旧检查点事件直接继承，超预算仅做 L0→L1→L2 确定性合并，绝不让模型重概括旧层；
//   5. 每条事件锚定真实代表帧（medoidSeq）；
//   6. 模型 JSON 产物逐字段严格校验，任何越界/禁词/编造引用即该字段退回规则版；
//   7. renderTimelineCheckpoint 仅依赖自身数据，重复渲染 100% 逐字节稳定（保护 Prefix Cache）。

import { FRAME } from '../session/frame.mjs';
import { estimateTokensBreakdown, tokensFromSegmentCounts } from '../llm/token-estimate.mjs';
import { frameTokens } from './context-budget.mjs';
import {
  THREAD_DEFAULTS,
  cleanDialogFrameText,
  createEmptyThreadState,
  ingestFramesIntoThreadStateSync,
  flushCandidatesForCompaction,
  recordThreadMilestoneState,
  buildRuleThreadTitle,
} from './session-threads.mjs';

export const CHECKPOINT_TIMELINE_FORMAT = 'thread-timeline-v1';
const CHECKPOINT_CONTROL_KIND = 'checkpoint_control';
const CHECKPOINT_REWIND_KIND = 'checkpoint_rewind';
const SUMMARY_FRAME_TYPE = FRAME.SUMMARY || 'summary';

export const TIME_AWARENESS_MANUAL_NOTE =
  '【时间连续性协议】会话检查点中的历史事件时间均为绝对时间；回答“多久以前”“谁先谁后”或需要表达相对时间时，' +
  '务必以本轮包尾中的当前时间为基准换算，严禁凭空编造或沿用过时的相对时间词。';

export const EVENT_KINDS = Object.freeze([
  '决定',
  '否决/翻转',
  '约定',
  '完成',
  '发现',
  '互动/情绪',
  '问题',
]);

export const EVENT_PRIORITY = Object.freeze({
  '决定': 7,
  '否决/翻转': 6,
  '约定': 5,
  '完成': 4,
  '发现': 3,
  '互动/情绪': 2,
  '问题': 1,
});

export const DEFAULT_TIMELINE_OPTS = Object.freeze({
  tzOffsetMinutes: 480,           // UTC+8
  gapMs: 2 * 60 * 60 * 1000,      // 2 小时插入「—— 间隔约 N 小时 ——」
  keepRelational: true,
  modelFill: true,
  timeoutMs: 25_000,
  timelineTokenBudget: 2000,
  summaryTokenBudget: 1200,
  maxInactiveThreads: 8,
  maxFactChars: 40,
  maxRelationChars: 30,
  maxStateChars: 60,
  maxTitleChars: 14,
});

// ── 绝对时间格式化（零 Date.now() 副作用） ─────────────────────────────

function shiftedParts(epochMs, tzOffsetMinutes = 480) {
  const ms = Number.isFinite(Number(epochMs)) && Number(epochMs) > 0 ? Number(epochMs) : 0;
  const shifted = new Date(ms + tzOffsetMinutes * 60_000);
  const pad = (n) => (n < 10 ? '0' + n : String(n));
  return {
    y: shifted.getUTCFullYear(),
    m: shifted.getUTCMonth() + 1,
    d: shifted.getUTCDate(),
    hh: shifted.getUTCHours(),
    mm: shifted.getUTCMinutes(),
    ymd: `${shifted.getUTCFullYear()}-${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())}`,
    md: `${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())}`,
    hm: `${pad(shifted.getUTCHours())}:${pad(shifted.getUTCMinutes())}`,
    hourKey: `${shifted.getUTCFullYear()}-${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())} ${pad(shifted.getUTCHours())}`,
    dayIndex: Math.floor((ms + tzOffsetMinutes * 60_000) / 86_400_000),
  };
}

export function formatAbsFull(epochMs, tzOffsetMinutes = 480) {
  const p = shiftedParts(epochMs, tzOffsetMinutes);
  return `${p.ymd} ${p.hm}`;
}

export function formatAbsSpan(tStart, tEnd, tzOffsetMinutes = 480) {
  const a = shiftedParts(tStart, tzOffsetMinutes);
  const b = shiftedParts(tEnd || tStart, tzOffsetMinutes);
  if (a.ymd === b.ymd && a.hm === b.hm) {
    return `${a.md} ${a.hm}`;
  }
  if (a.ymd === b.ymd) {
    return `${a.md} ${a.hm}–${b.hm}`;
  }
  if (b.dayIndex === a.dayIndex + 1) {
    return `${a.md} ${a.hm}–次日 ${b.hm}`;
  }
  return `${a.md} ${a.hm}–${b.md} ${b.hm}`;
}

export function formatGapLabel(gapMs) {
  const mins = Math.max(1, Math.round(gapMs / 60_000));
  if (mins < 90) return `—— 间隔约 ${mins} 分钟 ——`;
  const hours = Math.round(mins / 60);
  if (hours < 36) return `—— 间隔约 ${hours} 小时 ——`;
  const days = Math.round(hours / 24);
  return `—— 间隔约 ${days} 天 ——`;
}

/**
 * 为包尾（runtimeTail）生成“最近检查点覆盖到 HH:MM，距今约 N 分钟”提示（Design §7）。
 */
export function formatCheckpointTailAge(checkpointFrame, nowDate = new Date(), tzOffsetMinutes = 480) {
  if (!checkpointFrame || typeof checkpointFrame !== 'object') return '';
  const ts = checkpointFrame.timelineState;
  const endMs = Number(
    (ts && ts.coveredEndMs)
    || checkpointFrame.coveredEndMs
    || checkpointFrame.t
    || 0
  );
  if (!Number.isFinite(endMs) || endMs <= 0) return '';

  const nowMs = nowDate instanceof Date ? nowDate.getTime() : Number(nowDate) || Date.now();
  const diffMs = Math.max(0, nowMs - endMs);
  const p = shiftedParts(endMs, tzOffsetMinutes);
  const mins = Math.round(diffMs / 60_000);
  let ago;
  if (mins < 1) ago = '不足 1 分钟';
  else if (mins < 90) ago = `约 ${mins} 分钟`;
  else if (mins < 36 * 60) ago = `约 ${Math.round(mins / 60)} 小时`;
  else ago = `约 ${Math.round(mins / 1440)} 天`;

  return `最近检查点覆盖到 ${p.md} ${p.hm}，距今${ago}`;
}

// ── 规则初判与禁词检测（Design §6.3） ─────────────────────────────────

// 模型自拟绝对时间检测（代码负责写时间，模型正文里不得出现）
const MODEL_INVENTED_TIME_RE = /(?:\b20\d{2}[-/年]\d{1,2}(?:[-/月]\d{1,2})?|\d{1,2}月\d{1,2}[日号]|\b(?:[01]?\d|2[0-3]):[0-5]\d\b|(?:凌晨|早上|上午|中午|下午|傍晚|晚上|深夜)\s*\d{1,2}\s*[点时])/;

// 裸相对时间词检测（除非紧跟参照时刻）
const BARE_RELATIVE_TIME_RE = /(?:刚才|刚刚才?|此前|之前|以前|昨天|前天|昨晚|今早|今天|明天|上次|上回|稍早|前不久|不久前|一会儿前|几分钟前|几小时前|刚刚)/;

export function detectForbiddenTimeInModelText(text) {
  const s = String(text || '').trim();
  if (!s) return null;
  const mAbs = MODEL_INVENTED_TIME_RE.exec(s);
  if (mAbs) return { reason: 'invented-time', match: mAbs[0] };
  const mRel = BARE_RELATIVE_TIME_RE.exec(s);
  if (mRel) return { reason: 'bare-relative-time', match: mRel[0] };
  return null;
}

/** 规则版正文清洗：压单行并替换裸相对时间词，确保规则兜底也遵守铁律 2。 */
function sanitizeRuleText(text, maxChars) {
  let s = String(text || '').replace(/\s+/g, ' ').trim();
  // 折叠连续重复句段（防止噪声刷屏占满 40 字预算）
  s = s.replace(/(.{4,32}?)\1{1,}/g, '$1');
  // 去掉开头的寒暄/请求壳，让有限的 40 字更有信息量
  s = s.replace(/^(?:好的[，,。！!]?|明白[，,。！!]?|收到[，,。！!]?|请问[，, ]?|帮我)/, '').trim();
  // 规则版也要去掉原话里的裸相对时间词
  s = s.replace(new RegExp(BARE_RELATIVE_TIME_RE.source, 'g'), '某次');
  if (s.length > maxChars) s = s.slice(0, Math.max(1, maxChars - 1)) + '…';
  return s;
}

const RE_FLIP = /(?:改[为成]采用|改[为成]只|推翻|否决|放弃原|取消原|回滚至|原计划.{0,12}改|改弦更张|撤回方案|改为先|不走.{0,8}方案)/;
const RE_DECIDE = /(?:决定|拍板|定下来|就这么定|按这个|确认(?:采用|方案|使用)|选[择定]|定在|就用)/;
const RE_DONE = /(?:已完成|做完了|修好了|已修复|已落地|已提交|全部通过|跑通|已定稿|已创建|已归档|搞定了|pass\b|已解决)/i;
const RE_AGREE = /(?:约定|记得|以后|下次|答应|别忘了|按规范|务必|严禁|不能|铁律|红线)/;
const RE_FIND = /(?:发现|核实|查明|根因|定位|排查|原因[是在]|实测|测出|确认是|不兼容|报错|结论)/;
const RE_RELATIONAL = /(?:好累|有点累|太累|烦心|开心|高兴|难过|郁闷|谢谢|感谢|辛苦|分享|聊聊|陪我|心情|压力大|睡不着|早点休息|哈哈|抱抱|委屈|兴奋|想你)/;
const RE_PROBLEM = /(?:[？?]|报错|失败|卡住|问题|bug|error|异常|怎么|为何|为什么|崩溃|超时)/i;

function classifyEpisodeByRules(epFrames, medoidText, toolNames = []) {
  const combined = epFrames.map((f) => f.cleanText).join(' ');
  const userText = epFrames.filter((f) => f.role === FRAME.USER).map((f) => f.cleanText).join(' ');
  let kind = '发现';
  let decider = null;

  if (RE_FLIP.test(combined)) {
    kind = '否决/翻转';
  } else if (RE_DECIDE.test(combined)) {
    kind = '决定';
    decider = RE_DECIDE.test(userText) ? '用户' : '助手';
  } else if (RE_DONE.test(combined)) {
    kind = '完成';
  } else if (RE_AGREE.test(combined)) {
    kind = '约定';
  } else if (RE_RELATIONAL.test(userText) && !toolNames.length && !RE_FIND.test(combined)) {
    kind = '互动/情绪';
  } else if (RE_FIND.test(combined)) {
    kind = '发现';
  } else if (RE_PROBLEM.test(combined)) {
    kind = '问题';
  } else if (RE_RELATIONAL.test(combined)) {
    kind = '互动/情绪';
  }

  let relation = '';
  if (RE_RELATIONAL.test(userText)) {
    const relFrame = epFrames.find((f) => f.role === FRAME.USER && RE_RELATIONAL.test(f.cleanText));
    if (relFrame) {
      relation = sanitizeRuleText(relFrame.cleanText, DEFAULT_TIMELINE_OPTS.maxRelationChars);
    }
  }

  const fact = sanitizeRuleText(medoidText || (epFrames[0] && epFrames[0].cleanText) || '对话推进', DEFAULT_TIMELINE_OPTS.maxFactChars);
  return { kind, decider, fact, relation };
}

function isToolResultFailed(f) {
  if (!f || typeof f !== 'object') return false;
  if (f.ok === false) return true;
  const s = String(f.inlineContent ?? f.pointerText ?? f.content ?? '');
  return s.startsWith('[失败]');
}

function summarizeToolStats(frames) {
  const stats = new Map();
  let total = 0;
  for (const f of frames) {
    if (!f) continue;
    if (f.type === FRAME.TOOL_CALL) {
      const name = String(f.name || 'unknown');
      const cur = stats.get(name) || { calls: 0, ok: 0, fail: 0 };
      cur.calls += 1;
      stats.set(name, cur);
      total += 1;
    } else if (f.type === FRAME.TOOL_RESULT) {
      const name = String(f.name || 'unknown');
      const cur = stats.get(name) || { calls: 0, ok: 0, fail: 0 };
      if (isToolResultFailed(f)) cur.fail += 1;
      else cur.ok += 1;
      stats.set(name, cur);
    }
  }
  const list = [...stats.entries()]
    .sort((a, b) => b[1].calls - a[1].calls || (a[0] < b[0] ? -1 : 1))
    .slice(0, 12)
    .map(([name, c]) => ({ name, calls: c.calls, ok: c.ok, fail: c.fail }));
  return { totalCalls: total, byTool: list };
}

// ── Stage 1：确定性骨架生成（不调模型） ────────────────────────────────

export function buildTimelineSkeleton({
  sessionId,
  toCompact,
  coveredFromSeq,
  coveredToSeq,
  tailStartSeq = null,
  reason = 'watermark',
  threadState = null,
  generatedAtMs = Date.now(),
  opts = {},
}) {
  const cfg = { ...DEFAULT_TIMELINE_OPTS, ...(opts || {}) };
  const sid = String(sessionId || 'unknown');
  const list = Array.isArray(toCompact) ? toCompact : [];

  // 1. 识别前序检查点（新格式继承 timelineState；旧格式折算为 1 条 L2 行）
  const firstFrame = list[0];
  let prevState = null;
  let inheritedEvents = [];
  let inheritedThreads = [];
  let inheritedFlips = [];
  let freshFrames = list;

  if (firstFrame && firstFrame.type === SUMMARY_FRAME_TYPE && firstFrame.kind !== 'dejavu-continuity') {
    freshFrames = list.slice(1);
    if (firstFrame.format === CHECKPOINT_TIMELINE_FORMAT && firstFrame.timelineState && typeof firstFrame.timelineState === 'object') {
      prevState = firstFrame.timelineState;
      inheritedEvents = Array.isArray(prevState.events) ? prevState.events.map((e) => ({ ...e })) : [];
      inheritedThreads = Array.isArray(prevState.threads) ? prevState.threads.map((t) => ({ ...t })) : [];
      inheritedFlips = Array.isArray(prevState.flips) ? prevState.flips.map((fl) => ({ ...fl })) : [];
    } else {
      // 旧格式检查点折算为一条 L2 历史承接行（Design §6.6）
      const pFrom = Number.isFinite(Number(firstFrame.coveredFromSeq)) ? Number(firstFrame.coveredFromSeq) : coveredFromSeq;
      const pTo = Number.isFinite(Number(firstFrame.coveredToSeq)) ? Number(firstFrame.coveredToSeq) : (Number(firstFrame.seq) || coveredFromSeq);
      const pTime = Number(firstFrame.t) || (freshFrames[0] && Number(freshFrames[0].t)) || generatedAtMs;
      inheritedEvents.push({
        episodeId: `LEGACY_${pFrom}_${pTo}`,
        threadId: 'T0',
        threadTitle: '历史承接',
        tier: 'L2',
        tStart: pTime,
        tEnd: pTime,
        seqFrom: pFrom,
        seqTo: pTo,
        medoidSeq: pFrom,
        kind: '发现',
        decider: null,
        fact: '前序旧格式检查点承接（原文见门牌）',
        relation: '',
        mergedCount: 0,
        inherited: true,
      });
    }
  }

  // 2. 用传入的 threadState 或在本次 freshFrames 上同步追平（深拷贝避免污染调用方内存）
  const workingThreadState = threadState
    ? JSON.parse(JSON.stringify(threadState))
    : createEmptyThreadState(sid);
  ingestFramesIntoThreadStateSync(workingThreadState, freshFrames, { gapMs: cfg.gapMs });
  flushCandidatesForCompaction(workingThreadState, { gapMs: cfg.gapMs });

  // 索引本段 freshFrames 以便收集每片段完整原文供规则/模型提炼
  const dialogFrames = [];
  for (const f of freshFrames) {
    if (!f) continue;
    const cleanText = cleanDialogFrameText(f);
    if (!cleanText) continue;
    dialogFrames.push({
      seq: Number(f.seq) || 0,
      t: Number(f.t) || generatedAtMs,
      role: f.type === FRAME.USER ? FRAME.USER : FRAME.ASSISTANT,
      isContinuity: f.kind === 'dejavu-continuity',
      cleanText,
    });
  }

  const prevCoveredTo = firstFrame && Number.isFinite(Number(firstFrame.coveredToSeq))
    ? Number(firstFrame.coveredToSeq)
    : -1;
  const freshMinSeq = freshFrames.reduce((m, f) => (f && Number.isFinite(Number(f.seq)) ? Math.min(m, Number(f.seq)) : m), Infinity);
  const freshMaxSeq = freshFrames.reduce((m, f) => (f && Number.isFinite(Number(f.seq)) ? Math.max(m, Number(f.seq)) : m), -1);

  // 3. 取出落在本次被压区间内的新片段（按 tStart/seqFrom 排序）
  const threadMetaMap = new Map();
  for (const it of inheritedThreads) {
    threadMetaMap.set(it.threadId, { ...it });
  }

  const inheritedEpisodeIds = new Set(inheritedEvents.map((e) => String(e.episodeId || '')));
  const newEpisodes = [];
  for (const th of (workingThreadState.threads || [])) {
    const prevTh = threadMetaMap.get(th.threadId);
    const mergedTh = {
      threadId: th.threadId,
      title: (prevTh && prevTh.titleLockedByModel) ? prevTh.title : th.title,
      titleLockedByModel: Boolean((prevTh && prevTh.titleLockedByModel) || th.titleLockedByModel),
      status: th.status || 'active',
      weight: Number(th.weight) || 0,
      lastMilestoneWeight: Number(prevTh ? prevTh.lastMilestoneWeight : th.lastMilestoneWeight) || 0,
      state: (prevTh && prevTh.state) || th.state || '',
      stateUpdatedAt: (prevTh && prevTh.stateUpdatedAt) || th.stateUpdatedAt || th.lastActivityAt || generatedAtMs,
      stateHistory: Array.isArray(prevTh && prevTh.stateHistory) ? prevTh.stateHistory.slice() : (Array.isArray(th.stateHistory) ? th.stateHistory.slice() : []),
      lastActivityAt: Math.max(Number(prevTh && prevTh.lastActivityAt) || 0, Number(th.lastActivityAt) || 0),
    };
    threadMetaMap.set(th.threadId, mergedTh);

    for (const ep of (th.episodes || [])) {
      // 仅收集落在本次压缩新区间内的片段（避免重复拉入上一次已压缩片段）
      if (ep.seqTo <= prevCoveredTo) continue;
      if (freshMaxSeq >= 0 && ep.seqFrom > freshMaxSeq) continue;

      const clampedFrom = Math.max(ep.seqFrom, Number.isFinite(freshMinSeq) ? freshMinSeq : ep.seqFrom);
      const clampedTo = freshMaxSeq >= 0 ? Math.min(ep.seqTo, freshMaxSeq) : ep.seqTo;
      const epDialog = dialogFrames.filter((d) => d.seq >= clampedFrom && d.seq <= clampedTo);
      if (!epDialog.length) continue;

      const tStart = epDialog[0].t;
      const tEnd = epDialog[epDialog.length - 1].t;
      const continuityFrame = epDialog.find((d) => d.isContinuity);
      const medoidFrame = continuityFrame || epDialog.find((d) => d.seq === ep.medoidSeq) || epDialog[0];
      const rule = classifyEpisodeByRules(epDialog, medoidFrame.cleanText, ep.toolNames || []);
      const uniqueEpId = inheritedEpisodeIds.has(ep.episodeId)
        ? `${ep.episodeId}_c${clampedFrom}`
        : ep.episodeId;

      newEpisodes.push({
        episodeId: uniqueEpId,
        threadId: th.threadId,
        threadTitle: mergedTh.title,
        tier: 'L0',
        tStart,
        tEnd,
        seqFrom: clampedFrom,
        seqTo: clampedTo,
        medoidSeq: medoidFrame.seq,
        medoidText: medoidFrame.cleanText.slice(0, 220),
        snippets: epDialog.slice(0, 6).map((d) => ({
          seq: d.seq,
          role: d.role === FRAME.USER ? '用户' : '助手',
          text: d.cleanText.slice(0, 180),
        })),
        toolNames: ep.toolNames || [],
        kind: rule.kind,
        decider: rule.decider,
        fact: rule.fact,
        relation: cfg.keepRelational ? rule.relation : '',
        mergedCount: 0,
        inherited: false,
      });
    }
  }

  // 兜底：若本段无归类片段但有对话帧（例如仅单条纯图/极短帧），构造 1 个保底片段
  if (newEpisodes.length === 0 && dialogFrames.length > 0) {
    const tStart = dialogFrames[0].t;
    const tEnd = dialogFrames[dialogFrames.length - 1].t;
    const rule = classifyEpisodeByRules(dialogFrames, dialogFrames[0].cleanText, []);
    const fallbackTid = (workingThreadState.threads && workingThreadState.threads[0] && workingThreadState.threads[0].threadId) || 'T1';
    if (!threadMetaMap.has(fallbackTid)) {
      threadMetaMap.set(fallbackTid, {
        threadId: fallbackTid,
        title: buildRuleThreadTitle({}, [], dialogFrames[0].cleanText),
        titleLockedByModel: false,
        status: 'active',
        weight: THREAD_DEFAULTS.seedBoost,
        lastMilestoneWeight: THREAD_DEFAULTS.seedBoost,
        state: rule.fact,
        stateUpdatedAt: tEnd,
        stateHistory: [],
        lastActivityAt: tEnd,
      });
    }
    const fTh = threadMetaMap.get(fallbackTid);
    newEpisodes.push({
      episodeId: `E_FALLBACK_${dialogFrames[0].seq}`,
      threadId: fallbackTid,
      threadTitle: fTh.title,
      tier: 'L0',
      tStart,
      tEnd,
      seqFrom: dialogFrames[0].seq,
      seqTo: dialogFrames[dialogFrames.length - 1].seq,
      medoidSeq: dialogFrames[0].seq,
      medoidText: dialogFrames[0].cleanText.slice(0, 220),
      snippets: dialogFrames.slice(0, 6).map((d) => ({
        seq: d.seq,
        role: d.role === FRAME.USER ? '用户' : '助手',
        text: d.cleanText.slice(0, 180),
      })),
      toolNames: [],
      kind: rule.kind,
      decider: rule.decider,
      fact: rule.fact,
      relation: cfg.keepRelational ? rule.relation : '',
      mergedCount: 0,
      inherited: false,
    });
  }

  newEpisodes.sort((a, b) => (a.tStart - b.tStart) || (a.seqFrom - b.seqFrom));

  // 更新线索的规则兜底状态与里程碑版本
  for (const ep of newEpisodes) {
    const th = threadMetaMap.get(ep.threadId);
    if (!th) continue;
    const isMilestoneKind = ep.kind === '决定' || ep.kind === '完成' || ep.kind === '否决/翻转';
    if (ep.kind === '完成') th.status = 'closed';
    recordThreadMilestoneState(th, {
      text: ep.fact,
      atMs: ep.tEnd,
      reason: isMilestoneKind ? ep.kind : 'weight-milestone',
      ptr: `v4log:${sid}#seq=${ep.medoidSeq}`,
      force: isMilestoneKind,
      milestoneDelta: THREAD_DEFAULTS.milestoneDelta,
    });
    th.lastActivityAt = Math.max(Number(th.lastActivityAt) || 0, ep.tEnd);
  }

  // 规则版未决项（仅从本段新用户诉求中提取）
  const openItems = [];
  const userPending = dialogFrames
    .filter((d) => d.role === FRAME.USER && (RE_PROBLEM.test(d.cleanText) || /请|需要|帮|计划|待|下一步/.test(d.cleanText)))
    .slice(-3);
  for (const u of userPending) {
    const matchedEp = newEpisodes.find((e) => u.seq >= e.seqFrom && u.seq <= e.seqTo);
    openItems.push({
      threadId: matchedEp ? matchedEp.threadId : (workingThreadState.activeThreadId || 'T1'),
      text: sanitizeRuleText(u.cleanText, 60),
      seq: u.seq,
    });
  }

  // 规则版决策翻转（捕捉含否决/翻转类新片段）
  const newFlips = [];
  for (const ep of newEpisodes) {
    if (ep.kind === '否决/翻转') {
      newFlips.push({
        threadId: ep.threadId,
        episodeId: ep.episodeId,
        atMs: ep.tEnd,
        seq: ep.medoidSeq,
        summary: ep.fact,
      });
    }
  }

  const toolStats = summarizeToolStats(freshFrames);
  const coveredStartMs = (() => {
    if (prevState && Number(prevState.coveredStartMs) > 0) return Number(prevState.coveredStartMs);
    const firstT = list.find((f) => f && Number(f.t) > 0);
    return firstT ? Number(firstT.t) : generatedAtMs;
  })();
  const coveredEndMs = (() => {
    for (let i = list.length - 1; i >= 0; i--) {
      if (list[i] && Number(list[i].t) > 0) return Number(list[i].t);
    }
    return generatedAtMs;
  })();

  return {
    version: 1,
    format: CHECKPOINT_TIMELINE_FORMAT,
    sessionId: sid,
    reason,
    generatedAtMs,
    tzOffsetMinutes: cfg.tzOffsetMinutes,
    gapMs: cfg.gapMs,
    keepRelational: Boolean(cfg.keepRelational),
    coveredFromSeq,
    coveredToSeq,
    tailStartSeq,
    coveredStartMs,
    coveredEndMs,
    activeThreadId: workingThreadState.activeThreadId || (newEpisodes.length ? newEpisodes[newEpisodes.length - 1].threadId : 'T1'),
    threads: [...threadMetaMap.values()],
    inheritedEvents,
    newEpisodes,
    flips: [...inheritedFlips, ...newFlips].slice(-8),
    openItems,
    nextSteps: [],
    toolStats,
    workingThreadState,
    modelFillMeta: {
      usedModel: false,
      degraded: false,
      degradeReason: null,
      rejectedFields: 0,
      rejectedDetails: [],
    },
  };
}

// ── Stage 2：同步模型填写 Prompt 构建与严格字段校验（Design §§6.2-6.3） ───

export function buildModelFillPrompt(skeleton) {
  const tz = skeleton.tzOffsetMinutes || 480;
  const keepRel = skeleton.keepRelational !== false;

  // 若单次压缩新片段超过 16 条，仅把最近 16 条送给模型填写，保证小模型/Flash 响应稳定控制在 10 秒内
  const modelEpisodes = (skeleton.newEpisodes || []).slice(-16);
  const epPayload = modelEpisodes.map((ep) => ({
    episodeId: ep.episodeId,
    threadId: ep.threadId,
    absTime: formatAbsSpan(ep.tStart, ep.tEnd, tz),
    ruleKind: ep.kind,
    medoid: ep.medoidText.slice(0, 140),
    snippets: (ep.snippets || []).slice(0, 4).map((s) => ({ role: s.role, text: String(s.text || '').slice(0, 110) })),
    tools: (ep.toolNames || []).slice(0, 6),
  }));

  const threadPayload = (skeleton.threads || []).map((th) => ({
    threadId: th.threadId,
    currentTitle: th.title,
    status: th.status,
    prevState: th.state || '',
    isActive: th.threadId === skeleton.activeThreadId,
  }));

  const instruction = [
    '你正在执行会话检查点语义提炼。请严格基于下方给出的骨架片段（不要参考未给出的内容），输出一个合法 JSON 对象，禁止输出任何 Markdown 代码块以外的解释文字。',
    '',
    '【硬性铁律（违者该字段将被系统自动驳回）】',
    '1. 严禁在任何文本字段中写出日期、时刻（如 2026-12-08、10:30、12月8日）或相对时间词（如 刚才、之前、昨天、今天、上次、稍早、刚刚）；时间完全由系统代码自动拼接。',
    '2. episodeId 必须原样取自下方骨架，严禁编造新的 episodeId。',
    '3. kind 只能取以下 7 个值之一：决定、否决/翻转、约定、完成、发现、互动/情绪、问题。若 kind="决定"，必须填写 decider（"用户" 或 "助手"）。',
    '4. 严格字数上限：fact ≤ 40 字；relation ≤ 30 字；thread.title ≤ 14 字（若 currentTitle 为文件名或词频拼接，请改写为清晰的主题名）；thread.state ≤ 60 字；每条 openItem / nextStep ≤ 50 字。',
    keepRel
      ? '5. 若某片段含用户情绪、分享、闲聊或陪伴互动，请如实填写 relation（≤30字），纯技术片段则 relation 填 ""。'
      : '5. 用户已关闭关系面记录，请把所有 relation 固定填 ""，不要总结情绪或私人互动细节。',
    '6. 仅当确实发生方案推翻/改弦更张时才填写 flips；没有则填 []。',
    '',
    '【严格输出 JSON 结构】',
    '{',
    '  "threads": [{"threadId":"T1","title":"<=14字短标题","status":"active|dormant|closed","state":"<=60字当前状态"}],',
    '  "episodes": [{"episodeId":"E1","kind":"发现","decider":null,"fact":"<=40字核心事实","relation":""}],',
    '  "flips": [{"threadId":"T1","episodeId":"E2","summary":"<=55字：原方案 -> 原因 -> 新方案"}],',
    '  "openItems": [{"threadId":"T1","text":"<=50字未决事项"}],',
    '  "nextSteps": ["<=50字建议下一步"]',
    '}',
    '',
    '【线索清单】',
    JSON.stringify(threadPayload),
    '',
    '【本次待提炼新片段】',
    JSON.stringify(epPayload),
  ].join('\n');

  return instruction;
}

function extractFirstJsonObject(rawText) {
  const s = String(rawText || '').trim();
  if (!s) return null;
  // 去掉 ```json ... ``` 围栏
  const fenced = s.match(/```(?:json)?\s*([\s\S]*?)```/i);
  const body = fenced ? fenced[1].trim() : s;
  try {
    const parsed = JSON.parse(body);
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : null;
  } catch { /* 尝试括号配对截取最外层 JSON 对象 */ }

  const start = body.indexOf('{');
  const end = body.lastIndexOf('}');
  if (start >= 0 && end > start) {
    try {
      const parsed = JSON.parse(body.slice(start, end + 1));
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed : null;
    } catch { /* fall through */ }
  }
  return null;
}

/**
 * 逐字段校验模型 JSON 产物并合入骨架；任何不合格字段退回规则版（Design §6.3 & 铁律 6）。
 */
export function validateAndMergeModelFill(skeleton, rawModelOutput, opts = {}) {
  const cfg = { ...DEFAULT_TIMELINE_OPTS, ...(opts || {}) };
  const keepRel = skeleton.keepRelational !== false;
  const rejected = [];

  const reject = (field, reason, sample = '') => {
    rejected.push({ field, reason, sample: String(sample || '').slice(0, 48) });
  };

  const parsed = typeof rawModelOutput === 'string'
    ? extractFirstJsonObject(rawModelOutput)
    : (rawModelOutput && typeof rawModelOutput === 'object' && !Array.isArray(rawModelOutput) ? rawModelOutput : null);

  if (!parsed) {
    skeleton.modelFillMeta = {
      usedModel: false,
      degraded: true,
      degradeReason: 'invalid-json',
      rejectedFields: 1,
      rejectedDetails: [{ field: 'root', reason: 'invalid-json', sample: String(rawModelOutput || '').slice(0, 60) }],
    };
    return skeleton;
  }

  const validEpMap = new Map((skeleton.newEpisodes || []).map((e) => [e.episodeId, e]));
  const validThMap = new Map((skeleton.threads || []).map((t) => [t.threadId, t]));
  const validKindSet = new Set(EVENT_KINDS);

  // 按视觉等价字数计量（ASCII 符号/英文标识 2 字符折 1 字，避免 PowerShell / Live2D 等英文标识符触发误杀）
  const effectiveCharUnits = (str) => {
    let units = 0;
    for (let i = 0; i < str.length; i++) {
      units += str.charCodeAt(i) <= 0x7f ? 0.5 : 1;
    }
    return Math.ceil(units);
  };

  const checkCleanText = (val, maxLen, fieldName) => {
    if (typeof val !== 'string') return null;
    const trimmed = val.replace(/\s+/g, ' ').trim();
    if (!trimmed) return null;
    const forbidden = detectForbiddenTimeInModelText(trimmed);
    if (forbidden) {
      reject(fieldName, forbidden.reason, `${forbidden.match} in ${trimmed}`);
      return null;
    }
    const units = effectiveCharUnits(trimmed);
    const hardLimit = Math.ceil(maxLen * 1.4);
    if (units > hardLimit) {
      reject(fieldName, `exceeds-max-len(${units}>${hardLimit})`, trimmed);
      return null;
    }
    return trimmed;
  };

  // 1. 校验并合入 episodes
  if (Array.isArray(parsed.episodes)) {
    for (const mEp of parsed.episodes) {
      if (!mEp || typeof mEp !== 'object') continue;
      const eid = String(mEp.episodeId || '').trim();
      const target = validEpMap.get(eid);
      if (!target) {
        reject(`episode:${eid || '?'}`, 'unknown-episode-id', eid);
        continue;
      }

      if (typeof mEp.kind === 'string' && validKindSet.has(mEp.kind.trim())) {
        const k = mEp.kind.trim();
        if (k === '决定') {
          const dec = String(mEp.decider || '').trim();
          if (dec === '用户' || dec === '助手') {
            target.kind = k;
            target.decider = dec;
          } else {
            reject(`episode:${eid}.decider`, 'missing-decider-for-decision', dec);
            // 保留规则 decider
            target.kind = k;
            if (!target.decider) target.decider = '用户';
          }
        } else {
          target.kind = k;
          target.decider = null;
        }
      } else if (mEp.kind != null) {
        reject(`episode:${eid}.kind`, 'invalid-kind', mEp.kind);
      }

      const cleanFact = checkCleanText(mEp.fact, cfg.maxFactChars, `episode:${eid}.fact`);
      if (cleanFact) target.fact = cleanFact;

      if (!keepRel) {
        target.relation = '';
      } else if (typeof mEp.relation === 'string' && mEp.relation.trim()) {
        const cleanRel = checkCleanText(mEp.relation, cfg.maxRelationChars, `episode:${eid}.relation`);
        if (cleanRel) target.relation = cleanRel;
      } else if (mEp.relation === '') {
        target.relation = '';
      }
    }
  }

  // 2. 校验并合入 threads（标题 + 里程碑状态）
  if (Array.isArray(parsed.threads)) {
    for (const mTh of parsed.threads) {
      if (!mTh || typeof mTh !== 'object') continue;
      const tid = String(mTh.threadId || '').trim();
      const target = validThMap.get(tid);
      if (!target) {
        reject(`thread:${tid || '?'}`, 'unknown-thread-id', tid);
        continue;
      }
      const cleanTitle = checkCleanText(mTh.title, cfg.maxTitleChars, `thread:${tid}.title`);
      if (cleanTitle) {
        target.title = cleanTitle;
        target.titleLockedByModel = true;
        // 同步刷新本段新片段的标题
        for (const ep of skeleton.newEpisodes) {
          if (ep.threadId === tid) ep.threadTitle = cleanTitle;
        }
        // 同步到 workingThreadState
        if (skeleton.workingThreadState && Array.isArray(skeleton.workingThreadState.threads)) {
          const wt = skeleton.workingThreadState.threads.find((x) => x.threadId === tid);
          if (wt) { wt.title = cleanTitle; wt.titleLockedByModel = true; }
        }
      }
      if (mTh.status === 'active' || mTh.status === 'dormant' || mTh.status === 'closed') {
        target.status = mTh.status;
      }
      const cleanState = checkCleanText(mTh.state, cfg.maxStateChars, `thread:${tid}.state`);
      if (cleanState) {
        const hasMilestoneEp = skeleton.newEpisodes.some(
          (e) => e.threadId === tid && (e.kind === '决定' || e.kind === '完成' || e.kind === '否决/翻转')
        );
        recordThreadMilestoneState(target, {
          text: cleanState,
          atMs: skeleton.coveredEndMs || skeleton.generatedAtMs,
          reason: hasMilestoneEp ? 'model-milestone' : 'weight-milestone',
          ptr: `v4log:${skeleton.sessionId}#seq=${skeleton.coveredToSeq}`,
          force: hasMilestoneEp || !target.state || tid === skeleton.activeThreadId,
          milestoneDelta: THREAD_DEFAULTS.milestoneDelta,
        });
      }
    }
  }

  // 3. 校验 flips（必须引用骨架内真实 episodeId，时间由代码填）
  if (Array.isArray(parsed.flips) && parsed.flips.length > 0) {
    const validatedFlips = [];
    for (const fl of parsed.flips) {
      if (!fl || typeof fl !== 'object') continue;
      const eid = String(fl.episodeId || '').trim();
      const ep = validEpMap.get(eid);
      if (!ep) {
        reject(`flip:${eid || '?'}`, 'unknown-episode-id', eid);
        continue;
      }
      const cleanSum = checkCleanText(fl.summary, 60, `flip:${eid}.summary`);
      if (!cleanSum) continue;
      validatedFlips.push({
        threadId: ep.threadId,
        episodeId: eid,
        atMs: ep.tEnd,
        seq: ep.medoidSeq,
        summary: cleanSum,
      });
    }
    if (validatedFlips.length) {
      const inherited = (skeleton.flips || []).filter((x) => !validEpMap.has(x.episodeId));
      skeleton.flips = [...inherited, ...validatedFlips].slice(-8);
    }
  }

  // 4. 校验 openItems 与 nextSteps
  if (Array.isArray(parsed.openItems)) {
    const validOpens = [];
    for (const oi of parsed.openItems.slice(0, 6)) {
      if (!oi || typeof oi !== 'object') continue;
      const tid = String(oi.threadId || skeleton.activeThreadId || 'T1').trim();
      const cleanTxt = checkCleanText(oi.text, 55, `openItem:${tid}`);
      if (cleanTxt) validOpens.push({ threadId: validThMap.has(tid) ? tid : (skeleton.activeThreadId || 'T1'), text: cleanTxt });
    }
    if (validOpens.length || parsed.openItems.length === 0) {
      skeleton.openItems = validOpens;
    }
  }

  if (Array.isArray(parsed.nextSteps)) {
    const validNext = [];
    for (const ns of parsed.nextSteps.slice(0, 4)) {
      const cleanTxt = checkCleanText(typeof ns === 'string' ? ns : (ns && ns.text), 55, 'nextStep');
      if (cleanTxt) validNext.push(cleanTxt);
    }
    if (validNext.length) skeleton.nextSteps = validNext;
  }

  skeleton.modelFillMeta = {
    usedModel: true,
    degraded: false,
    degradeReason: null,
    rejectedFields: rejected.length,
    rejectedDetails: rejected.slice(0, 12),
  };
  return skeleton;
}

/**
 * 同步调用模型填写检查点（带硬超时与前缀缓存复用，超时/出错自动退回规则版）。
 */
export async function fillTimelineWithModel(skeleton, {
  llm = null,
  cachedMessages = null,
  callOpts = {},
  timeoutMs = DEFAULT_TIMELINE_OPTS.timeoutMs,
  opts = {},
} = {}) {
  if (!llm || typeof llm.chat !== 'function' || (typeof llm.ready === 'function' && !llm.ready())) {
    skeleton.modelFillMeta = {
      usedModel: false,
      degraded: true,
      degradeReason: 'llm-unavailable',
      rejectedFields: 0,
      rejectedDetails: [],
    };
    return skeleton;
  }
  if (!skeleton.newEpisodes || skeleton.newEpisodes.length === 0) {
    return skeleton;
  }

  const prompt = buildModelFillPrompt(skeleton);
  const messages = Array.isArray(cachedMessages) && cachedMessages.length > 0
    ? [...cachedMessages, { role: 'user', content: prompt }]
    : [
        { role: 'system', content: '你是严格遵守 JSON 契约的会话时间轴检查点提炼器，只输出合法 JSON，不编造时间。' },
        { role: 'user', content: prompt },
      ];

  const hardTimeout = Math.max(1000, Number(timeoutMs) || DEFAULT_TIMELINE_OPTS.timeoutMs);
  const ac = new AbortController();
  const outer = callOpts?.signal;
  let cancelled = false;
  let stopFromParent = null;
  let timer = null;
  let timedOut = false;

  // 若当前会话模型是强制思考模型（无法通过参数关闭思考），适当放宽输出上限避免思考吃光正文导致 JSON 截断
  const activeModelName = String((callOpts && callOpts.model) || (llm && llm.model) || '').toLowerCase();
  const isForcedReasoner = /(?:reasoner|\br1\b|\bo1\b|\bo3\b|\bo4|gemini-2\.5-pro)/i.test(activeModelName);
  const defaultMaxOut = isForcedReasoner ? 6144 : 3200;

  try {
    // ★ 注意 LlmClient.chat(messages, tools, onDelta, callOpts) 为四参签名：第 3 参为 onDelta，第 4 参才是 callOpts
    if (outer?.aborted) {
      cancelled = true;
      throw new Error('CHECKPOINT_CANCELLED');
    }
    const stopped=new Promise((_,reject)=>{
      stopFromParent=()=>{
        cancelled=true;
        ac.abort();
        reject(new Error('CHECKPOINT_CANCELLED'));
      };
      outer?.addEventListener?.('abort',stopFromParent,{once:true});
    });
    const chatPromise = Promise.resolve().then(()=>{
      if(ac.signal.aborted)throw new Error('CHECKPOINT_CANCELLED');
      return llm.chat(messages, [], null, {
      temperature: 0.1,
      maxTokens: Math.min(8192, Number(callOpts.maxTokens) || defaultMaxOut),
      reasoningEffort: 'off',
      strictNoThinking: true,
      ...callOpts,
      signal: ac.signal,
      });
    });
    const timeoutPromise = new Promise((_, reject) => {
      timer = setTimeout(() => {
        timedOut = true;
        try { ac.abort(); } catch { /* ignore */ }
        reject(new Error('CHECKPOINT_MODEL_TIMEOUT'));
      }, hardTimeout);
      if (timer.unref) timer.unref();
    });

    const resp = await Promise.race([chatPromise, timeoutPromise, stopped]);
    const text = String((resp && (resp.text ?? resp.content)) || '').trim();
    validateAndMergeModelFill(skeleton, text, opts);
    if (resp && resp.usage) {
      skeleton.modelFillMeta.usage = resp.usage;
    }
    return skeleton;
  } catch (err) {
    skeleton.modelFillMeta = {
      usedModel: false,
      degraded: true,
      degradeReason: cancelled ? 'cancelled' : timedOut ? 'timeout' : String((err && err.message) || err || 'llm-error').slice(0, 120),
      rejectedFields: 0,
      rejectedDetails: [],
    };
    return skeleton;
  } finally {
    if (timer) clearTimeout(timer);
    if(stopFromParent)outer?.removeEventListener?.('abort',stopFromParent);
  }
}

// ── 确定性越老越粗分层合并（L0 → L1 → L2，Design §6.5） ──────────────────

function priorityOf(ev) {
  return EVENT_PRIORITY[ev && ev.kind] || 1;
}

function mergeEventBucket(bucket, targetTier) {
  const sorted = bucket.slice().sort((a, b) => (a.tStart - b.tStart) || (a.seqFrom - b.seqFrom));
  // 保留优先级最高的一条（同优先级取更晚的一条）
  let best = sorted[0];
  for (const e of sorted) {
    if (priorityOf(e) > priorityOf(best) || (priorityOf(e) === priorityOf(best) && e.tEnd >= best.tEnd)) {
      best = e;
    }
  }
  const extraCount = sorted.reduce((acc, e) => acc + 1 + (Number(e.mergedCount) || 0), 0) - 1;
  return {
    episodeId: best.episodeId,
    threadId: best.threadId,
    threadTitle: best.threadTitle,
    tier: targetTier,
    tStart: sorted[0].tStart,
    tEnd: Math.max(...sorted.map((e) => Number(e.tEnd) || Number(e.tStart) || 0)),
    seqFrom: Math.min(...sorted.map((e) => Number(e.seqFrom) || 0)),
    seqTo: Math.max(...sorted.map((e) => Number(e.seqTo) || 0)),
    medoidSeq: best.medoidSeq,
    kind: best.kind,
    decider: best.decider || null,
    fact: best.fact,
    relation: best.relation || '',
    mergedCount: extraCount,
    inherited: true,
  };
}

function formatEventLine(ev, sid, tz, keepRelational) {
  const span = formatAbsSpan(ev.tStart, ev.tEnd, tz);
  const tag = ev.kind === '决定' && ev.decider ? `[决定·${ev.decider}]` : `[${ev.kind || '发现'}]`;
  const ptr = ev.seqFrom === ev.seqTo
    ? `v4log:${sid}#seq=${ev.seqFrom}`
    : `v4log:${sid}#seq=${ev.seqFrom}-${ev.seqTo}`;

  const isRelationalOnly = ev.kind === '互动/情绪';
  const body = (!keepRelational && isRelationalOnly)
    ? '（互动内容已按设置省略）'
    : `${ev.fact}${ev.mergedCount > 0 ? `（另 ${ev.mergedCount} 件）` : ''}`;

  const mainLine = `  ${span.padEnd(20)} ${ev.threadId} ${ev.threadTitle}  ${tag} ${body}  ${ptr}`;
  if (keepRelational && ev.relation && !isRelationalOnly) {
    return `${mainLine}\n${' '.repeat(23)}· 互动：${ev.relation}`;
  }
  return mainLine;
}

function renderTimelineLines(events, { sessionId, tzOffsetMinutes, gapMs, keepRelational }) {
  const lines = [];
  for (let i = 0; i < events.length; i++) {
    const ev = events[i];
    if (i > 0) {
      const prev = events[i - 1];
      const gap = (Number(ev.tStart) || 0) - (Number(prev.tEnd) || Number(prev.tStart) || 0);
      if (gap >= gapMs) {
        lines.push(`  ${formatGapLabel(gap)}`);
      }
    }
    lines.push(formatEventLine(ev, sessionId, tzOffsetMinutes, keepRelational));
  }
  return lines;
}

/**
 * 按预算从最老事件逐步做确定性 L0→L1（同线索同小时）→L2（同线索同天）→L3（最早整段折叠）合并。
 * 绝不调用模型，不重写单条事件文本。
 */
export function applyTierBudget(allEvents, {
  sessionId,
  tzOffsetMinutes = 480,
  gapMs = DEFAULT_TIMELINE_OPTS.gapMs,
  keepRelational = true,
  maxTimelineTokens = DEFAULT_TIMELINE_OPTS.timelineTokenBudget,
} = {}) {
  let list = (Array.isArray(allEvents) ? allEvents : [])
    .map((e) => ({ ...e }))
    .sort((a, b) => (a.tStart - b.tStart) || (a.seqFrom - b.seqFrom));

  // An event merge changes just one span and its adjoining gaps. Track
  // integer segment counts, never a sum of individually rounded tokens.
  // No partial measure may change the old deterministic tier or cut order.
  const counts=estimateTokensBreakdown('');
  const lines=new WeakMap();
  const increment=(x,sign)=>{
    counts.cjk+=sign*x.cjk;
    counts.cjkPunct+=sign*x.cjkPunct;
    counts.asciiAlnum+=sign*x.asciiAlnum;
    counts.asciiSymbol+=sign*x.asciiSymbol;
    counts.whitespace+=sign*x.whitespace;
    counts.other+=sign*x.other;
  };
  const addLine=(e,sign)=>{
    let v=lines.get(e);
    if(!v) {
      v=estimateTokensBreakdown(formatEventLine(e,sessionId,tzOffsetMinutes,keepRelational));
      lines.set(e,v);
    }
    increment(v,sign);
  };
  const addBoundary=(prev,next,sign)=>{
    if(!prev||!next)return;
    counts.whitespace+=sign;
    const d=(Number(next.tStart)||0)-(Number(prev.tEnd)||Number(prev.tStart)||0);
    if(d>=gapMs)increment(estimateTokensBreakdown('  '+formatGapLabel(d)+'\n'),sign);
  };
  const replace=(left,old,next,merged)=>{
    let prev=left;
    for(const e of old) {
      addBoundary(prev,e,-1);addLine(e,-1);prev=e;
    }
    addBoundary(prev,next,-1);
    addBoundary(left,merged,1);addLine(merged,1);addBoundary(merged,next,1);
  };
  for(let i=0;i<list.length;i++){
    addBoundary(list[i-1],list[i],1);
    addLine(list[i],1);
  }
  const fits=()=>tokensFromSegmentCounts(counts)<=maxTimelineTokens;

  if (fits()) return list;

  // 第一档：把连续相邻的同线索同小时 L0 合并为 L1（从最老开始逐桶压，直到达标）
  const coarsenPass = (arr, targetTier, keyFn, eligibleFn) => {
    const out = [];
    let i = 0;
    while (i < arr.length) {
      const cur = arr[i];
      if (!eligibleFn(cur)) {
        out.push(cur);
        i++;
        continue;
      }
      const key = keyFn(cur);
      const bucket = [cur];
      let j = i + 1;
      while (j < arr.length && eligibleFn(arr[j]) && keyFn(arr[j]) === key) {
        bucket.push(arr[j]);
        j++;
      }
      if (bucket.length > 1) {
        const merged=mergeEventBucket(bucket,targetTier);
        replace(out.at(-1),bucket,arr[j],merged);
        out.push(merged);
        if (fits()) return out.concat(arr.slice(j));
      } else {
        out.push({ ...cur, tier: targetTier });
      }
      i = j;
    }
    return out;
  };

  // L0 → L1（同线索同小时）
  list = coarsenPass(
    list,
    'L1',
    (e) => `${e.threadId}|${shiftedParts(e.tStart, tzOffsetMinutes).hourKey}`,
    (e) => (e.tier || 'L0') === 'L0'
  );
  if (fits()) return list;

  // L1 → L2（同线索同天）
  list = coarsenPass(
    list,
    'L2',
    (e) => `${e.threadId}|${shiftedParts(e.tStart, tzOffsetMinutes).ymd}`,
    (e) => (e.tier || 'L0') !== 'L2'
  );
  if (fits()) return list;

  // Same pairwise prefix collapse, without shifting or re-rendering the tail.
  let offset=0;
  while (list.length-offset>6 && !fits()) {
    const head=[list[offset],list[offset+1]];
    const merged=mergeEventBucket(head,'L2');
    if(head[0].threadId!==head[1].threadId)merged.threadTitle='早期事件合集';
    replace(null,head,list[offset+2],merged);
    list[++offset]=merged;
  }
  return list.slice(offset);
}

// ── 最终固化与逐字节稳定渲染（Design §6.4 & 铁律 7） ─────────────────────

/**
 * 将已（可选）模型填写过的骨架固化为持久化 timelineState，供写入 summary 帧与无损继承。
 */
export function finalizeTimelineState(skeleton, opts = {}) {
  const cfg = { ...DEFAULT_TIMELINE_OPTS, ...(opts || {}) };
  const combinedEvents = [
    ...(skeleton.inheritedEvents || []),
    ...(skeleton.newEpisodes || []).map((ep) => ({
      episodeId: ep.episodeId,
      threadId: ep.threadId,
      threadTitle: ep.threadTitle,
      tier: ep.tier || 'L0',
      tStart: ep.tStart,
      tEnd: ep.tEnd,
      seqFrom: ep.seqFrom,
      seqTo: ep.seqTo,
      medoidSeq: ep.medoidSeq,
      kind: ep.kind,
      decider: ep.decider || null,
      fact: ep.fact,
      relation: skeleton.keepRelational ? (ep.relation || '') : '',
      mergedCount: Number(ep.mergedCount) || 0,
      inherited: false,
    })),
  ];

  const budgetedEvents = applyTierBudget(combinedEvents, {
    sessionId: skeleton.sessionId,
    tzOffsetMinutes: skeleton.tzOffsetMinutes,
    gapMs: skeleton.gapMs,
    keepRelational: skeleton.keepRelational,
    maxTimelineTokens: cfg.timelineTokenBudget,
  });

  // 按活跃权重排定渲染顺序（活跃线索置顶详写，其余按最后活动时间倒序）
  const threadsClean = (skeleton.threads || []).map((t) => ({
    threadId: t.threadId,
    title: String(t.title || '').slice(0, cfg.maxTitleChars) || t.threadId,
    titleLockedByModel: Boolean(t.titleLockedByModel),
    status: t.status || 'active',
    weight: Number(t.weight) || 0,
    lastMilestoneWeight: Number(t.lastMilestoneWeight) || 0,
    state: String(t.state || '').slice(0, cfg.maxStateChars),
    stateUpdatedAt: Number(t.stateUpdatedAt) || Number(t.lastActivityAt) || skeleton.generatedAtMs,
    stateHistory: Array.isArray(t.stateHistory) ? t.stateHistory.slice(-8) : [],
    lastActivityAt: Number(t.lastActivityAt) || skeleton.generatedAtMs,
  }));

  return {
    version: 1,
    format: CHECKPOINT_TIMELINE_FORMAT,
    sessionId: skeleton.sessionId,
    reason: skeleton.reason,
    generatedAtMs: skeleton.generatedAtMs,
    tzOffsetMinutes: skeleton.tzOffsetMinutes,
    gapMs: skeleton.gapMs,
    keepRelational: Boolean(skeleton.keepRelational),
    coveredFromSeq: skeleton.coveredFromSeq,
    coveredToSeq: skeleton.coveredToSeq,
    tailStartSeq: skeleton.tailStartSeq,
    coveredStartMs: skeleton.coveredStartMs,
    coveredEndMs: skeleton.coveredEndMs,
    activeThreadId: skeleton.activeThreadId,
    threads: threadsClean,
    events: budgetedEvents,
    flips: (skeleton.flips || []).slice(-8),
    openItems: (skeleton.openItems || []).slice(-6),
    nextSteps: (skeleton.nextSteps || []).slice(0, 4),
    toolStats: skeleton.toolStats || { totalCalls: 0, byTool: [] },
    modelFillMeta: skeleton.modelFillMeta || { usedModel: false, degraded: false, degradeReason: null, rejectedFields: 0 },
  };
}

/**
 * 纯函数渲染检查点正文（100% 确定性、绝不调用 Date.now()，重复调用逐字节一致）。
 */
export function renderTimelineCheckpoint(state, opts = {}) {
  const cfg = { ...DEFAULT_TIMELINE_OPTS, ...(opts || {}) };
  const sid = state.sessionId || 'unknown';
  const tz = state.tzOffsetMinutes || 480;
  const keepRel = state.keepRelational !== false;
  const genTime = formatAbsFull(state.generatedAtMs, tz);
  const spanPtr = `v4log:${sid}#seq=${state.coveredFromSeq}-${state.coveredToSeq}`;

  const lines = [
    `> ⛬ 会话检查点（内嵌 Harness 检查点摘要 · 原因：${state.reason || 'watermark'} · 生成于 ${genTime} · 覆盖 ${spanPtr}）`,
    '> 时间均为绝对时间（UTC+8）；判断“多久以前”请以包尾里的当前时间换算。',
    '',
    '【时间-事件轴】',
  ];

  const evLines = renderTimelineLines(state.events || [], {
    sessionId: sid,
    tzOffsetMinutes: tz,
    gapMs: state.gapMs || cfg.gapMs,
    keepRelational: keepRel,
  });
  if (evLines.length) {
    lines.push(...evLines);
  } else {
    lines.push(`  ${formatAbsSpan(state.coveredStartMs, state.coveredEndMs, tz)}  （本段无对话事件）  ${spanPtr}`);
  }

  // 【线索现状】：权重最高者为活跃线索详写，其余最多 8 条单行，超出合并计总数（Design §5.4）
  const threads = Array.isArray(state.threads) ? state.threads : [];
  if (threads.length) {
    lines.push('', '【线索现状】');
    const active = threads.find((t) => t.threadId === state.activeThreadId) || threads[0];
    const others = threads
      .filter((t) => t !== active)
      .sort((a, b) => (b.lastActivityAt - a.lastActivityAt) || (b.weight - a.weight));

    const statusLabel = (st, isAct) => {
      if (isAct && st !== 'closed') return '活跃';
      if (st === 'closed') return '已结';
      if (st === 'dormant') return '搁置';
      return '活跃';
    };

    const fmtThreadLine = (th, isAct) => {
      const since = formatAbsSpan(th.stateUpdatedAt || th.lastActivityAt, th.stateUpdatedAt || th.lastActivityAt, tz);
      const body = th.state || th.title;
      return `  ${th.threadId}（${statusLabel(th.status, isAct)}）${th.title}：${body}  自 ${since} 起`;
    };

    lines.push(fmtThreadLine(active, true));
    const shownOthers = others.slice(0, cfg.maxInactiveThreads);
    for (const th of shownOthers) {
      lines.push(fmtThreadLine(th, false));
    }
    if (others.length > cfg.maxInactiveThreads) {
      const rest = others.length - cfg.maxInactiveThreads;
      lines.push(`  另有 ${rest} 条已搁置线索（原文均保留在 ${spanPtr}）`);
    }
  }

  // 【决策翻转】
  if (Array.isArray(state.flips) && state.flips.length > 0) {
    lines.push('', '【决策翻转】');
    for (const fl of state.flips) {
      const atStr = fl.atMs ? formatAbsSpan(fl.atMs, fl.atMs, tz) : '';
      const ptr = fl.seq != null ? ` v4log:${sid}#seq=${fl.seq}` : '';
      lines.push(`  ${fl.threadId}${atStr ? '（' + atStr + '）' : ''}：${fl.summary}${ptr}`);
    }
  }

  // 【工具与事实证据】（明确区分“做过”与“只讨论过”，保持与现有校验和习惯兼容）
  lines.push('', '【工具与事实证据】');
  const ts = state.toolStats || { totalCalls: 0, byTool: [] };
  if (ts.byTool && ts.byTool.length > 0) {
    for (const item of ts.byTool) {
      lines.push(`  · ${item.name} ×${item.calls}（成功 ${item.ok} / 失败 ${item.fail}）`);
    }
  } else {
    lines.push('  · 本段未执行工具调用（其中表述仅属讨论，未经工具实证）。');
  }

  // 【未决与下一步】
  const hasOpen = Array.isArray(state.openItems) && state.openItems.length > 0;
  const hasNext = Array.isArray(state.nextSteps) && state.nextSteps.length > 0;
  if (hasOpen || hasNext || state.tailStartSeq != null) {
    lines.push('', '【未决与下一步】');
    if (hasOpen) {
      for (const oi of state.openItems) {
        const seqTag = oi.seq != null ? ` (seq=${oi.seq})` : '';
        lines.push(`  · ${oi.threadId}${seqTag}：${oi.text}`);
      }
    }
    if (hasNext) {
      for (const ns of state.nextSteps) {
        lines.push(`  · 下一步：${ns}`);
      }
    }
    if (state.tailStartSeq != null) {
      lines.push(`  · 下方紧接未压缩热尾（自 seq=${state.tailStartSeq} 起），请无缝延续当前任务。`);
    }
  }

  lines.push('', `【回取】任一行可凭门牌用 soul_frame / soul_query / tool_log_read 回取原文（总范围 ${spanPtr}）。`);
  return lines.join('\n');
}

// Checkpoint controls live in frames.jsonl as ordinary append-only event frames.
// They move the active view while leaving every original conversation frame intact.
function checkpointFrames(store, sessionId) {
  if (store && typeof store.exists === 'function' && !store.exists(sessionId)) return null;
  const entry = store && typeof store.load === 'function' ? store.load(sessionId) : null;
  if (!entry || !Array.isArray(entry.frames)) return null;
  const frames = entry.frames;
  let rewind = null;
  for (const frame of frames) {
    if (frame && frame.type === FRAME.EVENT && frame.eventType === CHECKPOINT_REWIND_KIND) rewind = frame;
  }
  const visible = frames.filter((frame) => frame && frame.type !== FRAME.EVENT
    && !(frame.type === FRAME.SESSION)
    && (!rewind || (Number(frame.seq) > Number(rewind.seq)
      || (Number(frame.seq) <= Number(rewind.targetSeq)
        && (!rewind.branchStartSeq || Number(frame.seq) <= Number(rewind.branchBaseSeq) || Number(frame.seq) >= Number(rewind.branchStartSeq))))));
  return { frames, visible, rewind };
}

function checkpointStats(frames) {
  const dialog = frames.filter((frame) => frame && frame.type !== FRAME.SESSION
    && !(frame.type === FRAME.EVENT && [CHECKPOINT_CONTROL_KIND, CHECKPOINT_REWIND_KIND].includes(frame.eventType)));
  return {
    frameCount: dialog.length,
    estimatedTokens: dialog.reduce((sum, frame) => sum + (Number(frameTokens(frame)) || 0), 0),
  };
}

function checkpointId() {
  return `cp_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 10)}`;
}

function checkpointControls(frames) {
  return frames.filter((frame) => frame && frame.type === FRAME.EVENT && frame.eventType === CHECKPOINT_CONTROL_KIND);
}

function checkpointFor(frames, id) {
  if (id === 'current') return null;
  const controls = checkpointControls(frames);
  const found = controls.find((frame) => frame.checkpointId === id);
  if (found) return { checkpointId: found.checkpointId, seq: Number(found.targetSeq) || 0, branchBaseSeq: Number(found.branchBaseSeq) || 0, branchStartSeq: Number(found.branchStartSeq) || 0, createdAt: new Date(found.t).toISOString(), reason: found.reason || 'manual', summary: found.label || found.reason || '' , isAutoSafetySnapshot: Boolean(found.isAutoSafetySnapshot) };
  const visible = checkpointFramesFromRaw(frames);
  if (id === 'base' && visible.length) return { checkpointId: 'base', seq: Number(visible[0].seq) || 0, createdAt: new Date(visible[0].t || Date.now()).toISOString(), reason: 'derived-base', summary: 'Session start', isAutoSafetySnapshot: false };
  return undefined;
}

function checkpointFramesFromRaw(frames) {
  return frames.filter((frame) => frame && frame.type !== FRAME.SESSION
    && !(frame.type === FRAME.EVENT && [CHECKPOINT_CONTROL_KIND, CHECKPOINT_REWIND_KIND].includes(frame.eventType)));
}

function viewAt(frames, targetSeq) {
  return checkpointFramesFromRaw(frames).filter((frame) => Number(frame.seq) <= targetSeq);
}

function viewAtCheckpoint(frames, checkpoint) {
  return checkpointFramesFromRaw(frames).filter((frame) => Number(frame.seq) <= checkpoint.seq
    && (!checkpoint.branchStartSeq || Number(frame.seq) <= checkpoint.branchBaseSeq || Number(frame.seq) >= checkpoint.branchStartSeq));
}

function redactCheckpointText(value, maxLength = 160) {
  return String(value || '')
    .replace(/(?:bearer\s+)[A-Za-z0-9._~+\/-]+=*/gi, 'Bearer [REDACTED]')
    .replace(/\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9_]{12,}|xox[baprs]-[A-Za-z0-9-]{10,})\b/g, '[REDACTED]')
    .replace(/\b(api[_-]?key|token|secret|password)\s*[:=]\s*[^\s,;]+/gi, '$1=[REDACTED]')
    .replace(/\s+/g, ' ').trim().slice(0, maxLength);
}

/** Return metadata only. Frame text is never exposed by checkpoint listing. */
export function listCheckpoints(store, sessionId) {
  const state = checkpointFrames(store, sessionId);
  if (!state) return null;
  const rows = checkpointControls(state.frames).map((frame) => {
    const cp = checkpointFor(state.frames, frame.checkpointId);
    const snapshotFrames = viewAtCheckpoint(state.frames, cp);
    return {
      checkpointId: frame.checkpointId,
      seq: Number(frame.targetSeq) || 0,
      createdAt: new Date(frame.t).toISOString(),
      reason: redactCheckpointText(frame.reason || 'manual', 64),
      ...checkpointStats(snapshotFrames),
      summary: redactCheckpointText(frame.label || frame.summary || frame.reason || '', 180),
      isAutoSafetySnapshot: Boolean(frame.isAutoSafetySnapshot),
    };
  });
  if (!rows.length && state.visible.length) {
    const baseSeq = Number(state.visible[0].seq) || 0;
    rows.push({ checkpointId: 'base', seq: baseSeq, createdAt: new Date(state.visible[0].t || Date.now()).toISOString(), reason: 'derived-base', ...checkpointStats(viewAt(state.frames, baseSeq)), summary: 'Session start', isAutoSafetySnapshot: false });
  }
  return rows.sort((a, b) => a.createdAt.localeCompare(b.createdAt) || a.seq - b.seq);
}

/** Append a durable checkpoint bookmark at the current active head. */
export function createCheckpoint(store, sessionId, { label = '', reason = 'manual', isAutoSafetySnapshot = false } = {}) {
  const state = checkpointFrames(store, sessionId);
  if (!state) return null;
  const head = state.visible.reduce((max, frame) => Math.max(max, Number(frame.seq) || 0), 0);
  const lastRewind = state.rewind;
  const id = checkpointId();
  store.append(sessionId, FRAME.EVENT, {
    eventType: CHECKPOINT_CONTROL_KIND,
    checkpointId: id,
    targetSeq: head,
    branchBaseSeq: lastRewind ? Number(lastRewind.targetSeq) || 0 : 0,
    branchStartSeq: lastRewind ? Number(lastRewind.seq) + 1 : 0,
    reason: redactCheckpointText(reason, 64) || 'manual',
    label: redactCheckpointText(label, 180),
    isAutoSafetySnapshot: Boolean(isAutoSafetySnapshot),
  });
  return listCheckpoints(store, sessionId)?.find((row) => row.checkpointId === id) || null;
}

/** Compare a checkpoint view with another checkpoint or the current active head. */
export function diffCheckpoints(store, sessionId, fromId, toId) {
  const state = checkpointFrames(store, sessionId);
  if (!state) return null;
  const fromCp = checkpointFor(state.frames, fromId);
  const toCp = toId === 'current' ? { checkpointId: 'current', seq: state.visible.reduce((m, f) => Math.max(m, Number(f.seq) || 0), 0) } : checkpointFor(state.frames, toId);
  if (!fromCp || !toCp) return undefined;
  const fromFrames = fromId === 'current' ? state.visible : viewAtCheckpoint(state.frames, fromCp);
  const toFrames = toId === 'current' ? state.visible : viewAtCheckpoint(state.frames, toCp);
  const fromKeys = new Set(fromFrames.map((f) => `${f.seq}:${f.type}`));
  const toKeys = new Set(toFrames.map((f) => `${f.seq}:${f.type}`));
  const added = toFrames.filter((f) => !fromKeys.has(`${f.seq}:${f.type}`));
  const removed = fromFrames.filter((f) => !toKeys.has(`${f.seq}:${f.type}`));
  const counts = (list) => list.reduce((out, frame) => { out[frame.type] = (out[frame.type] || 0) + 1; return out; }, {});
  const fs = checkpointStats(fromFrames);
  const ts = checkpointStats(toFrames);
  return {
    sessionId,
    from: { checkpointId: fromId, ...fs },
    to: { checkpointId: toId, ...ts },
    deltaFrames: ts.frameCount - fs.frameCount,
    deltaTokens: ts.estimatedTokens - fs.estimatedTokens,
    addedKinds: counts(added),
    removedKinds: counts(removed),
    addedPreviews: added.slice(0, 20).map((frame) => ({ seq: Number(frame.seq) || 0, kind: frame.type, preview: redactCheckpointText(frame.text || frame.inlineContent || frame.pointerText || frame.message || frame.name || '', 160) })),
  };
}

/** Rewind the active view by appending a safety bookmark and an audited control frame. */
export function rewindToCheckpoint(store, sessionId, id, { reason = 'manual-rewind' } = {}) {
  const state = checkpointFrames(store, sessionId);
  if (!state) return null;
  const target = checkpointFor(state.frames, id);
  if (!target) return undefined;
  const safety = createCheckpoint(store, sessionId, { reason: 'pre-rewind-safety', label: 'Automatic pre-rewind safety snapshot', isAutoSafetySnapshot: true });
  if (!safety) return null;
  store.append(sessionId, FRAME.EVENT, {
    eventType: CHECKPOINT_REWIND_KIND,
    targetCheckpointId: id,
    targetSeq: target.seq,
    branchBaseSeq: target.branchBaseSeq || 0,
    branchStartSeq: target.branchStartSeq || 0,
    safetyCheckpointId: safety.checkpointId,
    reason: redactCheckpointText(reason, 100) || 'manual-rewind',
    preservedOriginalFrames: true,
  });
  const after = checkpointFrames(store, sessionId);
  return { safetyCheckpointId: safety.checkpointId, activeFrameCount: checkpointStats(after.visible).frameCount };
}
