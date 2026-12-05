// src/powertools/live.mjs —— 概览侧栏的实时状态：Harness 回合 → ProgressOrb 10 态 + 时间线 + 额度胶囊
//
// ★ 数据从哪来（都只读，不改任何运行逻辑）：
//   · 回合事件：observeLoop(loop) 给 loop.turn 包一层观察者 —— 原样调用原方法、原样转发 onEvent，
//     顺手在请求上下文里带上 { source, sessionId }，回合里发出的每次模型调用都能归到这个会话；
//   · Harness 运行态：activeTurns（中止中）、listSubtasks（子代理）；
//   · 后台任务：jobs.mjs 的 jobManager.list()；
//   · 等待用户：ask.mjs 的 questionStore（open 状态的提问）；
//   · 任务进度：todo.mjs 的待办（completed / 总数）；
//   · 额度：最近一次请求的用量（上下文占用、前缀缓存命中）+ 按当前价格表算的近 5 小时 / 本周花费。
//
// ★ orb.mode 映射表写在 docs/powertools-api.md，下面 orbModeOf() 是唯一实现。

import { withRequestContext, currentRequestContext, getRequestStore, summarizeError } from './telemetry.mjs';
import { resolveRates, costOfTokens } from './pricing.mjs';
import { formatCompact, formatUsd } from './aggregate.mjs';
import { PROVIDER_PRESETS, resolveProviderPreset } from '../llm/providers.mjs';

export const ORB_MODES = Object.freeze(['complete', 'idle', 'stopped', 'error', 'solving', 'searching', 'working', 'composing', 'connecting', 'breathing']);
export const ORB_LABELS = Object.freeze({
  complete: '已完成', idle: '待命', stopped: '已停止', error: '报错', solving: '思考',
  searching: '检索', working: '执行工具', composing: '流式回复', connecting: '协作 / 等待模型', breathing: '等待确认',
});
export const TIMELINE_MAX = 50;
const SESSIONS_MAX = 64;
const POLL = Object.freeze({ activeMs: 1000, idleMs: 5000 });

const SUBAGENT_TOKENS = new Set(['subagent', 'subtask', 'delegate', 'spawn']);
const WORK_TOKENS = new Set(['write', 'edit', 'patch', 'create', 'delete', 'remove', 'move', 'rename', 'run', 'shell', 'exec', 'execute',
  'start', 'kill', 'install', 'build', 'apply', 'commit', 'push', 'send', 'notify', 'post', 'update', 'set', 'save', 'append', 'mkdir', 'compact', 'purge']);
const SEARCH_TOKENS = new Set(['search', 'grep', 'glob', 'find', 'query', 'recall', 'lookup', 'retrieve', 'fetch', 'browse', 'web', 'read',
  'list', 'ls', 'view', 'open', 'scan', 'inspect', 'cat', 'get', 'tail', 'head', 'stat', 'diff', 'echo', 'ledger', 'memory', 'hmm', 'index']);

/** 工具名 → subagent / work / search（先认委派，再认写，再认检索；都不像就当执行）。 */
export function toolKind(name) {
  const tokens = String(name || '').toLowerCase().split(/[^a-z0-9]+/).filter(Boolean);
  if (tokens.some((t) => SUBAGENT_TOKENS.has(t))) return 'subagent';
  if (tokens.some((t) => WORK_TOKENS.has(t))) return 'work';
  if (tokens.some((t) => SEARCH_TOKENS.has(t))) return 'search';
  return 'work';
}

const DETAIL_KEYS = ['path', 'file', 'file_path', 'filePath', 'filename', 'command', 'cmd', 'query', 'q', 'pattern', 'url', 'task', 'name', 'id', 'jobId', 'question'];
const REDACT = [
  [/bearer\s+[A-Za-z0-9._\-]{6,}/gi, 'Bearer ***'],
  [/\b(?:sk|rk|pk)-[A-Za-z0-9._\-]{6,}/g, 'key-***'],
  [/\b(api[_-]?key|token|secret|password|passwd)\s*[=:]\s*[^\s,;'"}]+/gi, '$1=***'],
];

function oneLine(s, n) {
  let t = String(s == null ? '' : s).replace(/\s+/g, ' ').trim();
  for (const [re, rep] of REDACT) t = t.replace(re, rep);
  return t.length > n ? t.slice(0, n - 1) + '…' : t;
}

/** 错误详情与遥测同一份脱敏：服务商报错体可能回显提示词，长引号片段折叠、密钥打码、≤n 字。 */
function errorText(msg, n) {
  const s = summarizeError({ message: String(msg == null ? '' : msg) }) || '';
  return s.length > n ? s.slice(0, n - 1) + '…' : s;
}

function toolDetail(args) {
  if (!args || typeof args !== 'object') return '';
  for (const k of DETAIL_KEYS) {
    const v = args[k];
    if (typeof v === 'string' && v.trim()) return oneLine(v, 80);
  }
  return '';
}

function knownContextWindow(provider, model) {
  if (!model) return null;
  const preset = provider ? resolveProviderPreset(provider) : null;
  let hit = preset ? preset.models.find((m) => m.id === model) : null;
  if (!hit) {
    for (const p of PROVIDER_PRESETS) {
      hit = p.models.find((m) => m.id === model);
      if (hit) break;
    }
  }
  return hit && hit.contextWindow > 0 ? hit.contextWindow : null;
}

function weekStart(now) {
  const d = new Date(now);
  const dow = (d.getDay() + 6) % 7;
  return new Date(d.getFullYear(), d.getMonth(), d.getDate() - dow, 0, 0, 0, 0).getTime();
}

function spendSince(store, pricing, since, now) {
  let usd = 0;
  let priced = 0;
  let unpriced = 0;
  for (const [slotStart, byModel] of store.slots()) {
    // 起点之前开始的那个 5 分钟桶不算（边界误差 ≤ 5 分钟，偏保守）
    if (slotStart < since || slotStart > now) continue;
    for (const [model, c] of byModel) {
      if (!c.usage) continue;
      const rates = resolveRates(pricing, model);
      if (!rates) { unpriced += c.usage; continue; }
      usd += costOfTokens(rates, { input: c.input, output: c.output, cacheRead: c.cacheRead, cacheWrite: c.cacheWrite });
      priced += c.usage;
    }
  }
  return { usd: Math.round(usd * 1e6) / 1e6, priced, unpriced };
}

function levelForOccupancy(pct) {
  if (pct == null) return 'ok';
  if (pct >= 0.9) return 'error';
  if (pct >= 0.75) return 'warn';
  return 'ok';
}

const SUB_STATUS = { running: 'running', done: 'done', aborted: 'stopped', failed: 'error' };
const TRACK_STATUS = { running: 'running', done: 'done', aborted: 'stopped', error: 'error' };

/**
 * @param {object} deps
 *   harnessRuntime / jobManager / questionStore / todoStore / sessionStore —— 都可缺省
 *   requestStore —— 遥测存储（默认取进程单例）
 *   getPricing() —— 返回当前价格表
 */
export function createLiveTracker({
  harnessRuntime = null,
  jobManager = null,
  questionStore = null,
  todoStore = null,
  sessionStore = null,
  requestStore = null,
  getPricing = () => null,
  now = () => Date.now(),
} = {}) {
  const trackers = new Map();
  let turnSeq = 0;
  const reqStore = () => requestStore || getRequestStore();

  function evict() {
    if (trackers.size <= SESSIONS_MAX) return;
    const ended = [...trackers.values()].filter((t) => t.status !== 'running').sort((a, b) => a.updatedAt - b.updatedAt);
    while (trackers.size > SESSIONS_MAX && ended.length) trackers.delete(ended.shift().sessionId);
  }

  function titleFor(sid, prev) {
    try {
      const frames = sessionStore && typeof sessionStore.recent === 'function' ? sessionStore.recent(sid, 30) : [];
      for (let i = frames.length - 1; i >= 0; i--) {
        const f = frames[i];
        if (!f || f.type !== 'user' || typeof f.text !== 'string' || !f.text.trim()) continue;
        if (f.continueTurn && prev) return prev;
        return oneLine(f.text, 60);
      }
    } catch { /* 读不到就用兜底标题 */ }
    if (prev) return prev;
    try {
      const sub = harnessRuntime && typeof harnessRuntime.getSubtask === 'function' ? harnessRuntime.getSubtask(sid) : null;
      if (sub && sub.task) return oneLine(sub.task, 60);
    } catch { /* ignore */ }
    return '会话 ' + String(sid).slice(0, 10);
  }

  function push(t, entry) {
    t.timeline.push(entry);
    if (t.timeline.length > TIMELINE_MAX) t.timeline.splice(0, t.timeline.length - TIMELINE_MAX);
    return entry;
  }

  function closeEntry(e, status, at) {
    if (!e || e.status !== 'running') return;
    e.status = status;
    e.durationMs = Math.max(0, at - e.startedAt);
  }

  function setPhase(t, phase, at) {
    if (t.phase === phase) return;
    if (t.phase === 'reasoning' || t.phase === 'text') closeEntry(t.streamEntry, 'ok', at);
    t.streamEntry = null;
    if (phase === 'reasoning') t.streamEntry = push(t, { id: 'think-' + (++t.seq), kind: 'think', name: '思考', status: 'running', startedAt: at, durationMs: null, detail: '' });
    else if (phase === 'text') t.streamEntry = push(t, { id: 'reply-' + (++t.seq), kind: 'reply', name: '生成回复', status: 'running', startedAt: at, durationMs: null, detail: '' });
    t.phase = phase;
    t.phaseAt = at;
  }

  /** 一个回合开始。返回 handle：event(ev) / aborting() / end(res, err)。 */
  function begin(sessionId, { source = 'harness', parentSessionId = null } = {}) {
    const sid = String(sessionId || '').trim();
    if (!sid) return { event() {}, aborting() {}, end() {} };
    const at = now();
    const prev = trackers.get(sid);
    const token = ++turnSeq;
    const t = {
      sessionId: sid,
      source,
      parentSessionId: parentSessionId || (prev && prev.parentSessionId) || null,
      token,
      status: 'running',
      aborting: false,
      startedAt: at,
      endedAt: null,
      updatedAt: at,
      steps: 0,
      maxSteps: null,
      toolCalls: 0,
      phase: 'model',
      phaseAt: at,
      activeTools: new Map(),
      streamEntry: null,
      timeline: [],
      seq: 0,
      title: titleFor(sid, prev && prev.title),
      lastError: null,
    };
    trackers.set(sid, t);
    evict();
    const live = () => trackers.get(sid) === t;

    return {
      event(ev) {
        if (!live() || !ev || typeof ev !== 'object') return;
        const kind = String(ev.kind || ev.type || '');
        const ts = now();
        t.updatedAt = ts;
        switch (kind) {
          case 'step':
            if (Number.isFinite(ev.step)) t.steps = ev.step;
            if (ev.maxSteps !== undefined && Number.isFinite(Number(ev.maxSteps))) t.maxSteps = Number(ev.maxSteps);
            if (!t.activeTools.size) setPhase(t, 'model', ts);
            break;
          case 'delta':
            if (!t.activeTools.size) setPhase(t, ev.type === 'reasoning' ? 'reasoning' : 'text', ts);
            break;
          case 'tool': {
            if (t.phase === 'reasoning' || t.phase === 'text') setPhase(t, 'tool', ts);
            t.phase = 'tool';
            t.phaseAt = ts;
            t.toolCalls++;
            const id = String(ev.callId || ('tool-' + (++t.seq)));
            const e = push(t, { id, kind: 'tool', name: oneLine(ev.name || '工具', 60), status: 'running', startedAt: ts, durationMs: null, detail: toolDetail(ev.args) });
            t.activeTools.set(id, e);
            break;
          }
          case 'tool_result': {
            const id = String(ev.callId || '');
            const e = t.activeTools.get(id) || [...t.activeTools.values()].find((x) => x.name === ev.name);
            if (e) {
              closeEntry(e, ev.ok === false ? 'error' : 'ok', ts);
              t.activeTools.delete(e.id);
            }
            if (!t.activeTools.size) setPhase(t, 'model', ts);
            break;
          }
          case 'context_compacted':
            push(t, { id: 'compact-' + (++t.seq), kind: 'compact', name: '上下文压缩', status: 'ok', startedAt: ts, durationMs: 0,
              detail: Number.isFinite(ev.savedTokens) ? '省下约 ' + formatCompact(ev.savedTokens) + ' token' : oneLine(ev.reason || '', 60) });
            break;
          case 'huanqi-break':
            push(t, { id: 'huanqi-' + (++t.seq), kind: 'think', name: '换气掐断', status: 'ok', startedAt: ts, durationMs: 0, detail: oneLine(ev.reason || '', 60) });
            break;
          case 'error':
            t.lastError = errorText(ev.message || '回合出错', 200);
            push(t, { id: 'error-' + (++t.seq), kind: 'error', name: '错误', status: 'error', startedAt: ts, durationMs: 0, detail: errorText(ev.message || '', 120) });
            break;
          case 'step_limit':
          case 'loop_guard':
            push(t, { id: kind + '-' + (++t.seq), kind: 'error', name: kind === 'step_limit' ? '达到步数上限' : '循环守卫拦截', status: 'error', startedAt: ts, durationMs: 0, detail: oneLine(ev.message || ev.reason || '', 120) });
            break;
          case 'aborted':
            t.aborting = true;
            break;
          default:
            break;
        }
      },
      aborting() {
        if (!live()) return;
        t.aborting = true;
        t.updatedAt = now();
        t.phaseAt = t.updatedAt;
      },
      end(res, err) {
        if (!live()) return;
        const ts = now();
        const aborted = Boolean((res && res.aborted) || t.aborting || (err && (err.name === 'AbortError' || err.__turnAborted)));
        const failed = !aborted && Boolean(err || (res && res.error));
        t.status = aborted ? 'aborted' : failed ? 'error' : 'done';
        if (failed && !t.lastError) t.lastError = errorText((res && res.error) || (err && err.message) || '回合出错', 200);
        const closeAs = aborted ? 'aborted' : failed ? 'error' : 'ok';
        for (const e of t.timeline) closeEntry(e, e.kind === 'tool' ? closeAs : 'ok', ts);
        t.activeTools.clear();
        t.streamEntry = null;
        t.phase = null;
        t.endedAt = ts;
        t.updatedAt = ts;
        if (res && Number.isFinite(Number(res.steps))) t.steps = Number(res.steps);
      },
    };
  }

  /**
   * 给 loop.turn 套观察者（幂等）。原方法照常调用，返回值 / 异常原样透传。
   */
  function observeLoop(loop) {
    if (!loop || typeof loop.turn !== 'function' || loop.__powertoolsObserved) return false;
    const orig = loop.turn;
    const observed = function observedTurn(sessionId, onEvent, turnOpts) {
      const outer = currentRequestContext();
      const sid = String(sessionId || '').trim();
      const source = (outer && outer.source) || 'harness';
      const parent = outer && outer.sessionId && outer.sessionId !== sid ? outer.sessionId : null;
      const handle = begin(sid, { source, parentSessionId: parent });
      const signal = turnOpts && (turnOpts.signal || (turnOpts.llmCall && turnOpts.llmCall.signal));
      if (signal && typeof signal.addEventListener === 'function') {
        if (signal.aborted) handle.aborting();
        else signal.addEventListener('abort', () => handle.aborting(), { once: true });
      }
      const wrapped = (ev) => {
        try { handle.event(ev); } catch { /* 观察失败不影响回合 */ }
        return typeof onEvent === 'function' ? onEvent(ev) : undefined;
      };
      return withRequestContext({ source, sessionId: sid }, () => {
        let p;
        try {
          p = orig.call(loop, sessionId, wrapped, turnOpts);
        } catch (e) {
          handle.end(null, e);
          throw e;
        }
        return Promise.resolve(p).then(
          (res) => { handle.end(res, null); return res; },
          (e) => { handle.end(null, e); throw e; },
        );
      });
    };
    loop.turn = observed;
    Object.defineProperty(loop, '__powertoolsObserved', { value: true, configurable: true });
    return true;
  }

  function runningChildren(sid) {
    let n = 0;
    try {
      if (harnessRuntime && typeof harnessRuntime.listSubtasks === 'function') {
        n += harnessRuntime.listSubtasks({ parentSessionId: sid, status: 'running' }).length;
      }
    } catch { /* ignore */ }
    for (const t of trackers.values()) {
      if (t.parentSessionId === sid && t.status === 'running') {
        let counted = false;
        try { counted = Boolean(harnessRuntime && harnessRuntime.getSubtask && harnessRuntime.getSubtask(t.sessionId)); } catch { counted = false; }
        if (!counted) n++;
      }
    }
    return n;
  }

  function openQuestionsFor(sid) {
    try {
      if (!questionStore || typeof questionStore.digestAll !== 'function') return [];
      const d = questionStore.digestAll({ answeredLimit: 0 });
      return (d && Array.isArray(d.open) ? d.open : []).filter((q) => q.sessionId === sid);
    } catch { return []; }
  }

  function isAbortingInRuntime(sid) {
    try {
      const a = harnessRuntime && harnessRuntime.activeTurns && typeof harnessRuntime.activeTurns.get === 'function'
        ? harnessRuntime.activeTurns.get(sid) : null;
      return Boolean(a && a.status === 'aborting');
    } catch { return false; }
  }

  /** orb.mode 的唯一实现（映射表见 docs/powertools-api.md）。 */
  function orbModeOf(t, { children = 0, questions = [] } = {}) {
    if (!t) return questions.length ? 'breathing' : 'idle';
    if (t.status === 'running') {
      if (t.aborting || isAbortingInRuntime(t.sessionId)) return 'stopped';
      if (children > 0) return 'connecting';
      if (t.phase === 'tool' && t.activeTools.size) {
        const kinds = [...t.activeTools.values()].map((e) => toolKind(e.name));
        if (kinds.includes('subagent')) return 'connecting';
        if (kinds.every((k) => k === 'search')) return 'searching';
        return 'working';
      }
      if (t.phase === 'reasoning') return 'solving';
      if (t.phase === 'text') return 'composing';
      return 'connecting';
    }
    if (questions.length) return 'breathing';
    if (t.status === 'error') return 'error';
    if (t.status === 'aborted') return 'stopped';
    return 'complete';
  }

  function headlineOf(mode, t, { children, questions }) {
    switch (mode) {
      case 'idle': return '待命';
      case 'complete': return '已完成';
      case 'stopped': return t && t.status === 'running' ? '正在停止' : '已停止';
      case 'error': return '执行出错';
      case 'breathing': return '等待你的回答';
      case 'solving': return '正在思考';
      case 'composing': return '正在生成回复';
      case 'searching':
      case 'working': {
        const names = t ? [...t.activeTools.values()].map((e) => e.name) : [];
        return '正在执行：' + (names[0] || '工具') + (names.length > 1 ? ' 等 ' + names.length + ' 个' : '');
      }
      case 'connecting':
        if (children > 0) return '子代理协作中（' + children + ' 个）';
        if (t && t.phase === 'tool') return '子代理协作中';
        return '等待模型响应';
      default:
        return ORB_LABELS[mode] || mode;
    }
  }

  function progressOf(sid) {
    try {
      if (!todoStore || typeof todoStore.read !== 'function') return null;
      const list = todoStore.read(sid) || [];
      if (!list.length) return null;
      const done = list.filter((x) => x.status === 'completed').length;
      const current = list.find((x) => x.status === 'in_progress');
      return { done, total: list.length, pct: Math.round((done / list.length) * 1000) / 1000, current: current ? oneLine(current.content, 60) : null };
    } catch { return null; }
  }

  function subagentsOf(sid, at) {
    const out = [];
    try {
      if (harnessRuntime && typeof harnessRuntime.listSubtasks === 'function') {
        for (const s of harnessRuntime.listSubtasks({ parentSessionId: sid }).slice(0, 20)) {
          out.push({
            id: s.id, sessionId: s.sessionId, title: oneLine(s.task || s.sessionId, 80),
            status: SUB_STATUS[s.status] || s.status, elapsedMs: Number(s.durationMs) || 0, steps: Number(s.steps) || 0,
          });
        }
      }
    } catch { /* ignore */ }
    for (const t of trackers.values()) {
      if (t.parentSessionId !== sid || out.some((x) => x.sessionId === t.sessionId)) continue;
      out.push({
        id: t.sessionId, sessionId: t.sessionId, title: t.title,
        status: TRACK_STATUS[t.status] || t.status, elapsedMs: (t.endedAt || at) - t.startedAt, steps: t.steps,
      });
    }
    return out.slice(0, 20);
  }

  function backgroundOf() {
    try {
      if (!jobManager || typeof jobManager.list !== 'function') return [];
      const map = { running: 'running', done: 'done', error: 'error', timeout: 'error', killed: 'stopped' };
      return jobManager.list()
        .map((j) => ({
          id: j.jobId, title: oneLine(j.command || j.jobId, 80),
          status: j.status === 'done' && j.exitCode && j.exitCode !== 0 ? 'error' : (map[j.status] || j.status),
          progress: null, elapsedMs: Number(j.elapsedMs) || 0, exitCode: j.exitCode == null ? null : j.exitCode,
        }))
        .sort((a, b) => (a.status === 'running' ? 0 : 1) - (b.status === 'running' ? 0 : 1) || a.elapsedMs - b.elapsedMs)
        .slice(0, 20);
    } catch { return []; }
  }

  function quotasOf(sid, at) {
    const store = reqStore();
    const recs = store.records();
    let last = null;
    let count = 0;
    if (sid) {
      for (let i = recs.length - 1; i >= 0 && count < 2000; i--) {
        const r = recs[i];
        if (r.sessionId !== sid || r.preflight) continue;   // 发出前就失败的不算这个会话的一次请求
        count++;
        if (!last && r.inputTokens != null) last = r;
        if (last && count >= 2) break;
      }
    }
    const quotas = [];
    // ① 上下文窗口占用：最近一次请求的输入 + 输出 ÷ 模型上下文窗口（只认内置目录里收录的模型，不猜）
    {
      const used = last ? (last.inputTokens || 0) + (last.outputTokens || 0) : null;
      const limit = last ? knownContextWindow(last.provider, last.model) : null;
      const pct = used != null && limit ? Math.min(1, Math.round((used / limit) * 10000) / 10000) : null;
      quotas.push({
        key: 'context', group: '上下文', label: '上下文', window: '', used, limit, pct,
        level: levelForOccupancy(pct),
        display: pct != null ? Math.round(pct * 100) + '%' : (used != null ? formatCompact(used) : '—'),
        model: last ? last.model : null,
      });
    }
    // ② 前缀缓存命中：最近一次请求的 cacheRead ÷ input；骤降 = error，会话里第 2 条起低于 40% = warn
    {
      const ratio = last ? last.cacheHitRatio : null;
      let level = 'ok';
      if (last && last.cacheDrop) level = 'error';
      else if (ratio != null && ratio < 0.4 && count >= 2) level = 'warn';
      quotas.push({
        key: 'cache', group: '缓存', label: '缓存', window: '', used: last ? last.cacheReadTokens : null,
        limit: last ? last.inputTokens : null, pct: ratio, level,
        display: ratio != null ? Math.round(ratio * 100) + '%' : '—',
      });
    }
    // ③ 花费：价格表里有定价才给（近 5 小时 / 本周，按当前口径现算，全局不分会话）
    // ★ label 是行名（= group）：按 label 分行的客户端（原生端）也会把 5h / 周 两个胶囊并排放进同一行「花费」，
    //   与设计稿「组名 + 5h / 周 胶囊」一致；两个胶囊靠 window 区分。
    const pricing = getPricing();
    if (pricing && Array.isArray(pricing.models) && pricing.models.length) {
      const s5 = spendSince(store, pricing, at - 5 * 3600 * 1000, at);
      const sw = spendSince(store, pricing, weekStart(at), at);
      quotas.push({ key: 'spend5h', group: '花费', label: '花费', window: '5h', used: s5.usd, limit: null, pct: null, level: 'ok', display: formatUsd(s5.usd), unpriced: s5.unpriced });
      quotas.push({ key: 'spendWeek', group: '花费', label: '花费', window: '周', used: sw.usd, limit: null, pct: null, level: 'ok', display: formatUsd(sw.usd), unpriced: sw.unpriced });
    }
    return quotas;
  }

  function isTopLevel(t) {
    if (t.parentSessionId) return false;
    try { return !(harnessRuntime && harnessRuntime.getSubtask && harnessRuntime.getSubtask(t.sessionId)); } catch { return true; }
  }

  /** 省略 sessionId 时：最近活跃的 Harness 会话（顶层、不是子代理）。 */
  function defaultSessionId() {
    const tops = [...trackers.values()].filter((t) => t.source === 'harness' && isTopLevel(t));
    const running = tops.filter((t) => t.status === 'running').sort((a, b) => b.updatedAt - a.updatedAt);
    if (running.length) return running[0].sessionId;
    try {
      if (harnessRuntime && harnessRuntime.activeTurns && typeof harnessRuntime.activeTurns.values === 'function') {
        const act = [...harnessRuntime.activeTurns.values()].filter((x) => !x.parentSessionId).sort((a, b) => (b.updatedAt || 0) - (a.updatedAt || 0));
        if (act.length) return act[0].sessionId;
      }
    } catch { /* ignore */ }
    const recent = tops.sort((a, b) => b.updatedAt - a.updatedAt);
    if (recent.length) return recent[0].sessionId;
    const recs = reqStore().records();
    for (let i = recs.length - 1; i >= 0; i--) {
      if (recs[i].source === 'harness' && recs[i].sessionId) return recs[i].sessionId;
    }
    return null;
  }

  /** GET /api/powertools/live 的主体。 */
  function snapshot(sessionIdIn) {
    const at = now();
    const sid = sessionIdIn ? String(sessionIdIn).trim() : defaultSessionId();
    const t = sid ? trackers.get(sid) || null : null;
    const children = sid ? runningChildren(sid) : 0;
    const questions = sid ? openQuestionsFor(sid) : [];
    const mode = orbModeOf(t, { children, questions });
    let since = null;
    if (mode === 'breathing') since = Date.parse(questions[0] && questions[0].askedAt) || (t && t.endedAt) || null;
    else if (t) since = t.status === 'running' ? (t.phaseAt || t.startedAt) : (t.endedAt || t.startedAt);
    const taskStatus = !t ? (mode === 'breathing' ? 'waiting' : 'idle')
      : t.status === 'running' ? 'running'
        : mode === 'breathing' ? 'waiting'
          : t.status;
    // ★ task 永远是对象（原生端按约定并行反序列化，不给它 null 的整块）；没有回合信息时 status = idle
    const task = {
      title: t ? t.title : (mode === 'breathing' ? '等待你的回答' : ''),
      status: taskStatus,
      headline: headlineOf(mode, t, { children, questions }),
      detail: mode === 'breathing' && questions[0] ? oneLine(questions[0].question, 120)
        : (t && t.status === 'error' ? t.lastError : null),
      startedAt: t ? t.startedAt : null,
      endedAt: t ? t.endedAt : null,
      elapsedMs: t ? (t.endedAt || at) - t.startedAt : 0,
      steps: t ? t.steps : 0,
      maxSteps: t ? t.maxSteps : null,
      toolCalls: t ? t.toolCalls : 0,
      progress: sid ? progressOf(sid) : null,
    };
    return {
      sessionId: sid || null,
      source: t ? t.source : null,
      parentSessionId: t ? t.parentSessionId : null,
      active: Boolean(t && t.status === 'running'),
      orb: { mode, since, label: ORB_LABELS[mode] },
      task,
      timeline: t ? t.timeline.slice(-TIMELINE_MAX).map((e) => ({
        id: e.id, kind: e.kind, name: e.name, status: e.status, startedAt: e.startedAt,
        durationMs: e.status === 'running' ? at - e.startedAt : e.durationMs, detail: e.detail,
      })) : [],
      subagents: sid ? subagentsOf(sid, at) : [],
      background: backgroundOf(),
      quotas: quotasOf(sid, at),
      questions: questions.slice(0, 5).map((q) => ({ id: q.id, question: oneLine(q.question, 120), urgency: q.urgency, askedAt: q.askedAt })),
      polling: POLL,
      generatedAt: at,
    };
  }

  return { begin, observeLoop, snapshot, defaultSessionId, orbModeOf, trackers };
}
