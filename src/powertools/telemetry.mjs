// src/powertools/telemetry.mjs —— 模型请求遥测：每一次经 LlmClient.chat() 发出的调用记一条
//
// ★ 挂钩只有一处：src/llm/client.mjs 的 chat() 开头取一个 tap，成功调 tap.ok()，失败 / 中止调 tap.fail()。
//   chatRetry() 每次重试都会再进一次 chat()，所以每次重试各记一条。
//   客户端内部「网关不认扩展字段 → 剥掉重发一次」的那次协商并入同一条记录（对调用方是同一次调用）。
//   进 chat() 时信号**已经**中止的不记：fetch 会立刻拒绝，根本没有请求发出去
//   （chatRetry 对中止也会退避重试，不拦的话一次中止会记成 3 条）。
//   发出前就失败的（没配 key、协议不认）照记一条 error，但标 preflight —— 聚合时不算「模型不健康」。
//
// ★ 只观察，不改行为：
//   · onDelta 只是被包一层记首包时间，原样转发（换气掐断 HuanqiBreak 照样从回调里抛出去）；
//   · 遥测任何一步出错都吞掉，绝不让一次记账失败变成一次对话失败。
//
// ★ 隐私：不记录提示词和回复内容。错误摘要只留服务商报错的第一行、≤200 字，
//   长引号片段（可能是回显的提示词）折叠成「…」，再过一遍密钥脱敏。
//
// ★ 来源 / 会话：调用方用 withRequestContext({ source, sessionId }, fn) 包住调用，
//   AsyncLocalStorage 会把上下文带进 fn 里所有异步分支（回合里的每一步、每次重试）。
//   也可以在 callOpts.telemetry 里显式给，优先级更高。

import { AsyncLocalStorage } from 'node:async_hooks';
import { createRequestStore, PREFLIGHT_ERROR_RE } from './store.mjs';

export const SOURCES = Object.freeze(['harness', 'chat', 'huanqi', 'autonomy', 'other']);
export const THINKING_LEVELS = Object.freeze(['off', 'low', 'medium', 'high', 'max']);
export const STATUSES = Object.freeze(['ok', 'error', 'aborted']);

const als = new AsyncLocalStorage();

function cleanCtx(ctx) {
  const out = {};
  if (!ctx || typeof ctx !== 'object') return out;
  if (typeof ctx.source === 'string' && SOURCES.includes(ctx.source)) out.source = ctx.source;
  if (ctx.sessionId != null && String(ctx.sessionId).trim()) out.sessionId = String(ctx.sessionId).trim().slice(0, 200);
  return out;
}

/** 在请求上下文里执行 fn：fn 里（含所有异步分支）发出的模型调用都带上 source / sessionId。 */
export function withRequestContext(ctx, fn) {
  const next = { ...(als.getStore() || {}), ...cleanCtx(ctx) };
  return als.run(next, fn);
}

/** 当前异步链上的请求上下文；没有返回 null。 */
export function currentRequestContext() {
  return als.getStore() || null;
}

// ── 默认存储（进程内单例）。未绑定数据目录前只在内存里，绑定后补写并开始落盘。 ──
let defaultStore = createRequestStore();

export function getRequestStore() { return defaultStore; }

/** 测试用：换掉默认存储，返回旧的。 */
export function setRequestStore(store) {
  const prev = defaultStore;
  defaultStore = store || createRequestStore();
  return prev;
}

/** 启动时调用一次：绑定 dataDir（落盘 + 后台回填历史）。persist=false 时只回填不写盘（只读模式）。 */
export function configureTelemetry({ dataDir, persist = true } = {}) {
  if (!dataDir) return defaultStore.ready();
  return defaultStore.attachDir(dataDir, { persist });
}

// ── 进行中的请求（侧栏「等待模型」靠它判断） ──
const inflight = new Map();

export function inflightRequests(sessionId) {
  const out = [];
  for (const e of inflight.values()) {
    if (sessionId && e.sessionId !== sessionId) continue;
    out.push({ ...e });
  }
  return out.sort((a, b) => a.startedAt - b.startedAt);
}

let seq = 0;
function newId(ts) {
  seq = (seq + 1) % 1679616;
  return 'pt_' + ts.toString(36) + '_' + seq.toString(36).padStart(4, '0') + Math.random().toString(36).slice(2, 5);
}

const REDACT_RULES = [
  [/bearer\s+[A-Za-z0-9._\-]{6,}/gi, 'Bearer ***'],
  [/\b(?:sk|rk|pk)-[A-Za-z0-9._\-]{6,}/g, 'key-***'],
  [/\bAIza[0-9A-Za-z\-_]{12,}/g, 'key-***'],
  [/\b(api[_-]?key|token|secret|password|passwd|key)\s*[=:]\s*[^\s,;'"}]+/gi, '$1=***'],
  [/([?&](?:key|api_key|access_token|token)=)[^&\s"']+/gi, '$1***'],
  [/https?:\/\/[^/\s@]+@/g, 'http://***@'],
];

const QUOTED = [
  // 服务商回显了包尾（运行时附注）的：信封开头之后一律折叠
  [/<runtime_tail>[\s\S]*/g, '<runtime_tail>…'],
  [/"[^"\n]{24,}"/g, '"…"'],
  [/'[^'\n]{24,}'/g, "'…'"],
  [/“[^”\n]{24,}”/g, '“…”'],
  [/「[^」\n]{24,}」/g, '「…」'],
  [/`[^`\n]{24,}`/g, '`…`'],
];

function providerMessage(body) {
  const s = String(body || '').trim();
  if (!s) return '';
  try {
    const j = JSON.parse(s);
    const e = (j && (j.error || j)) || {};
    const msg = typeof e === 'string' ? e : (e.message || j.message || '');
    const kind = typeof e === 'object' ? (e.type || e.code || e.status || '') : '';
    const parts = [msg, kind && String(kind) !== String(msg) ? '(' + kind + ')' : ''].filter(Boolean);
    if (parts.length) return parts.join(' ');
  } catch { /* 报文可能被截断，退回正则 */ }
  const m = /"message"\s*:\s*"((?:[^"\\]|\\.){1,300})"/.exec(s);
  if (m) return m[1].replace(/\\"/g, '"');
  return s;
}

function scrub(msg) {
  let s = String(msg || '');
  for (const [re, rep] of QUOTED) s = s.replace(re, rep);
  for (const [re, rep] of REDACT_RULES) s = s.replace(re, rep);
  s = s.replace(/\s+/g, ' ').trim();
  return s.length > 200 ? s.slice(0, 199) + '…' : s;
}

/**
 * 错误 → ≤200 字的摘要：不含提示词与密钥。
 * ★ abort(reason) 时 fetch 抛出的就是 reason 本身（可能只是个字符串，如 'client_disconnected'），
 *   所以中止要看 status，不能只看 err.name。
 */
export function summarizeError(err, status) {
  if (!err) return null;
  if (err.__huanqiBreak) return '换气掐断（推理在收敛，主动截断）';
  let msg = String((typeof err === 'object' && err.message) || err || '').split(/\r?\n/)[0];
  if (status === 'aborted' || err.name === 'AbortError' || err.__turnAborted) {
    const reason = msg && !/\babort(ed)?\b/i.test(msg) ? scrub(msg).slice(0, 80) : '';
    return '已中止' + (reason ? '：' + reason : '');
  }
  const m = /^LLM HTTP (\d{3}):\s*([\s\S]*)$/.exec(String(err.message || ''));
  if (m) {
    const detail = providerMessage(m[2]).split(/\r?\n/)[0];
    msg = 'HTTP ' + m[1] + (detail ? '：' + detail : '');
  }
  return scrub(msg) || '未知错误';
}

function httpStatusOf(err) {
  const m = /\bHTTP (\d{3})\b/.exec(String((err && err.message) || ''));
  return m ? Number(m[1]) : null;
}

function classify(err, signal) {
  if (!err) return 'ok';
  if (err.__huanqiBreak || err.__turnAborted || err.name === 'AbortError') return 'aborted';
  if (signal && signal.aborted) return 'aborted';
  return 'error';
}

/** 发出前就失败（请求没到服务商）：没配 key / baseUrl、协议不认。 */
export function isPreflightError(err) {
  if (!err) return false;
  if (err.__preflight === true) return true;
  return PREFLIGHT_ERROR_RE.test(String((typeof err === 'object' && err.message) || err || ''));
}

const nn = (v) => (Number.isFinite(v) && v >= 0 ? Math.round(v) : null);

/** 规整一条记录（recordRequest 的入口也走这里，测试可以直接喂半成品）。 */
export function normalizeRecord(raw) {
  const r = raw || {};
  const ts = Number.isFinite(r.ts) ? Math.round(r.ts) : Date.now();
  const status = STATUSES.includes(r.status) ? r.status : 'error';
  const input = nn(r.inputTokens);
  const output = nn(r.outputTokens);
  const cacheRead = nn(r.cacheReadTokens);
  const cacheWrite = nn(r.cacheWriteTokens);
  let ratio = null;
  if (input > 0 && cacheRead != null) ratio = Math.max(0, Math.min(1, cacheRead / input));
  else if (Number.isFinite(r.cacheHitRatio) && r.cacheHitRatio >= 0 && r.cacheHitRatio <= 1 && input != null) ratio = r.cacheHitRatio;
  const latency = nn(r.latencyMs);
  const duration = nn(r.durationMs);
  let tps = Number.isFinite(r.tokensPerSec) && r.tokensPerSec >= 0 ? r.tokensPerSec : null;
  if (tps == null && output > 0 && duration > 0) {
    const genMs = latency != null && duration - latency >= 200 ? duration - latency : duration;
    tps = output / (genMs / 1000);
  }
  const shortStr = (v, n) => (v == null || v === '' ? null : String(v).slice(0, n));
  const httpStatus = Number.isInteger(r.httpStatus) && r.httpStatus >= 100 && r.httpStatus <= 599 ? r.httpStatus : null;
  return {
    id: typeof r.id === 'string' && r.id ? r.id.slice(0, 64) : newId(ts),
    ts,
    sessionId: shortStr(r.sessionId, 200),
    source: SOURCES.includes(r.source) ? r.source : 'other',
    provider: shortStr(r.provider, 80),
    model: shortStr(r.model, 120),
    thinking: THINKING_LEVELS.includes(r.thinking) ? r.thinking : null,
    status,
    httpStatus,
    error: status === 'ok' ? null : (r.error ? String(r.error).slice(0, 200) : null),
    // 发出前就失败：只对 error 且拿不到 HTTP 码的记录成立
    preflight: status === 'error' && httpStatus == null && r.preflight === true,
    inputTokens: input,
    outputTokens: output,
    cacheReadTokens: cacheRead,
    cacheWriteTokens: cacheWrite,
    cacheHitRatio: ratio == null ? null : Math.round(ratio * 10000) / 10000,
    latencyMs: latency,
    durationMs: duration,
    tokensPerSec: tps == null ? null : Math.round(tps * 10) / 10,
    stream: typeof r.stream === 'boolean' ? r.stream : null,
    cacheDrop: false,
  };
}

/** 记一条（规整后入库）。返回入库的记录。 */
export function recordRequest(raw, store = defaultStore) {
  const rec = normalizeRecord(raw);
  return (store || defaultStore).add(rec);
}

function usageFrom(u) {
  if (!u || typeof u !== 'object') return null;
  return {
    inputTokens: u.inputTokens,
    outputTokens: u.outputTokens,
    cacheReadTokens: u.cacheReadTokens,
    cacheWriteTokens: u.cacheWriteTokens,
  };
}

const NOOP_TAP = (onDelta) => ({ onDelta, ok() {}, fail() {} });

/**
 * client.mjs 的挂钩：chat() 一开头调用。
 * @returns {{ onDelta: Function|undefined, ok(usage?): void, fail(err): void }}
 */
export function tapLlmRequest(client, callOpts, onDelta) {
  try {
    const signal = callOpts && typeof callOpts === 'object' && callOpts.signal ? callOpts.signal : null;
    // ★ 进来时就已中止：fetch 立刻拒绝，没有请求发出去 —— 不记（见文件头）
    if (signal && signal.aborted) return NOOP_TAP(onDelta);
    const t0 = Date.now();
    const ctx = currentRequestContext() || {};
    const explicit = callOpts && typeof callOpts === 'object' && callOpts.telemetry && typeof callOpts.telemetry === 'object'
      ? cleanCtx(callOpts.telemetry)
      : {};
    // ★ 只为取供应商 / 模型 / 思考深度：包尾不带进来（不碰内容，也省一次包尾归一）
    const probeOpts = callOpts && typeof callOpts === 'object' && callOpts.runtimeTail ? { ...callOpts, runtimeTail: null } : callOpts;
    let prof = null;
    try { prof = client && typeof client.resolveProfile === 'function' ? client.resolveProfile(probeOpts) : null; } catch { prof = null; }
    const callSeq = client && client.stat ? client.stat.callSeq : null;
    const store = defaultStore;
    const entry = {
      id: newId(t0),
      startedAt: t0,
      sessionId: explicit.sessionId || ctx.sessionId || null,
      source: explicit.source || ctx.source || 'other',
      provider: prof ? prof.id || null : null,
      model: prof ? prof.model || null : null,
      thinking: prof && THINKING_LEVELS.includes(prof.reasoningEffort) ? prof.reasoningEffort : null,
      firstDeltaAt: null,
      lastDeltaAt: null,
      lastDeltaType: null,
    };
    inflight.set(entry.id, entry);
    let done = false;
    const stream = client ? client.stream !== false : null;

    const finish = (status, err, usage) => {
      if (done) return;
      done = true;
      inflight.delete(entry.id);
      const t1 = Date.now();
      let u = usageFrom(usage);
      if (!u && client && client.stat && client.stat.usage && client.stat.usageSeq === callSeq) u = usageFrom(client.stat.usage);
      const latencyMs = stream && entry.firstDeltaAt != null ? entry.firstDeltaAt - t0 : null;
      const preflight = status === 'error' && entry.firstDeltaAt == null && isPreflightError(err);
      recordRequest({
        id: entry.id,
        ts: t0,
        sessionId: entry.sessionId,
        source: entry.source,
        provider: entry.provider,
        model: entry.model,
        thinking: entry.thinking,
        status,
        // ★ 成功 = 响应已是 2xx（各家对话接口都回 200）；失败时从「LLM HTTP 4xx」里取；
        //   已经收到过增量 / 流内报错 = 响应头早已是 200；网络错误、发出前中止拿不到 → null。
        httpStatus: status === 'ok'
          ? 200
          : preflight ? null
            : (httpStatusOf(err) || (entry.firstDeltaAt != null || /流错误/.test(String((err && err.message) || '')) ? 200 : null)),
        error: status === 'ok' ? null : summarizeError(err, status),
        preflight,
        ...(u || {}),
        latencyMs,
        durationMs: t1 - t0,
        stream,
      }, store);
    };

    return {
      onDelta(chunk) {
        const t = Date.now();
        if (entry.firstDeltaAt == null) entry.firstDeltaAt = t;
        entry.lastDeltaAt = t;
        entry.lastDeltaType = chunk && chunk.type ? String(chunk.type) : null;
        if (typeof onDelta === 'function') return onDelta(chunk);
        return undefined;
      },
      ok(usage) { try { finish('ok', null, usage); } catch { /* 遥测失败不影响调用 */ } },
      fail(err) { try { finish(classify(err, signal), err, null); } catch { /* 同上 */ } },
    };
  } catch {
    return NOOP_TAP(onDelta);
  }
}
