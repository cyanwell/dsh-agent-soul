// sse.mjs —— 委员会监控 SSE 单一订阅扇出枢纽。
//
// 硬约束（C2/C5/C6）：
//   - 全插件只开一个 ctx.on('committee:*') 订阅，收到事件后按 200ms 合并，只扇出「最新快照」；
//   - 只发送服务端白名单投影（phase/round/submittedCount/pendingMembers/时间戳），绝不透传事件原始 payload；
//   - 全局连接上限 16、单 IP 上限 6，超限 429；
//   - 15s 注释心跳 + X-Accel-Buffering:no + Cache-Control:no-store；
//   - req/res close/error 必须解绑订阅并清理心跳；onDispose 主动 end 全部连接（零泄漏）；
//   - res.write 返回 false（背压）时丢弃旧增量、只保留最新快照，drain 后合并补发；慢客户端超阈值断开；
//   - 事件带 id 支持 Last-Event-ID，重连即拿全量最新快照（幂等）。
//
// 零外部依赖：仅 Node 内置能力与 redact 模块的回环判定。

import crypto from 'node:crypto';
import { isLoopbackRequest } from './redact.mjs';

export const SSE_WHITELIST_KEYS = Object.freeze([
  'ok',
  'committeeId',
  'rev',
  'phase',
  'round',
  'discussionRound',
  'submittedCount',
  'totalMembers',
  'pendingMembers',
  'sealed',
  'updatedAt',
  'generatedAt',
]);

function nowMs() {
  return Date.now();
}

/** 事件原始载荷 → 白名单快照（唯一允许出网的事件内容来源）。 */
export function projectStreamSnapshot(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const out = {};
  for (const key of SSE_WHITELIST_KEYS) {
    if (!Object.prototype.hasOwnProperty.call(raw, key)) continue;
    const v = raw[key];
    if (key === 'pendingMembers') {
      out[key] = Array.isArray(v) ? v.slice(0, 64).map((x) => String(x)) : [];
    } else if (key === 'submittedCount' || key === 'totalMembers' || key === 'round' || key === 'discussionRound') {
      out[key] = Number.isFinite(Number(v)) ? Number(v) : null;
    } else if (key === 'ok' || key === 'sealed') {
      out[key] = Boolean(v);
    } else {
      out[key] = v === null || v === undefined ? null : String(v);
    }
  }
  return out;
}

/**
 * 创建 SSE 扇出枢纽。
 * @param {{
 *   snapshotFor: (committeeId: string|null) => (object|null),
 *   coalesceMs?: number, heartbeatMs?: number,
 *   maxGlobal?: number, maxPerIp?: number, slowClientMs?: number
 * }} opts
 */
export function createSseHub({
  snapshotFor = () => null,
  coalesceMs = 200,
  heartbeatMs = 15000,
  maxGlobal = 16,
  maxPerIp = 6,
  slowClientMs = 30000,
} = {}) {
  const clients = new Map();
  const ipCounts = new Map();
  let seq = 0;
  let heartbeatTimer = null;
  let flushTimer = null;
  let pendingCommitteeId = null;
  let pendingDirty = false;
  let disposed = false;
  let droppedFrames = 0;

  const stats = () => ({
    clients: clients.size,
    maxGlobal,
    maxPerIp,
    seq,
    droppedFrames,
    ipCounts: Object.fromEntries(ipCounts.entries()),
    disposed,
  });

  function ipOf(req) {
    try {
      const socket = req && (req.socket || req.connection);
      return String((socket && socket.remoteAddress) || 'unknown');
    } catch {
      return 'unknown';
    }
  }

  function clearClient(client) {
    if (!client || client.closed) return;
    client.closed = true;
    clients.delete(client.id);
    const ip = client.ip;
    const next = (ipCounts.get(ip) || 0) - 1;
    if (next <= 0) ipCounts.delete(ip);
    else ipCounts.set(ip, next);
    try { client.detach?.(); } catch {}
    if (clients.size === 0 && heartbeatTimer) {
      clearInterval(heartbeatTimer);
      heartbeatTimer = null;
    }
    try { client.resolveClose?.(); } catch {}
  }

  function writeFrame(client, frame, { isSnapshot = false } = {}) {
    if (!client || client.closed) return false;
    const res = client.res;
    if (!res || res.writableEnded) {
      clearClient(client);
      return false;
    }
    // 处于背压态时不再继续调用 res.write 堆积缓冲：直接丢弃旧增量，仅保留最新快照等待 drain 补发，
    // 且绝不重置 lastBackpressureAt（防止慢客户端断连计时被持续刷新）。
    if (client.backpressure) {
      if (isSnapshot) {
        client.pendingFrame = frame;
        droppedFrames += 1;
      }
      return false;
    }
    if (isSnapshot) client.lastFrame = frame;
    let ok = true;
    try {
      ok = res.write(frame) !== false;
    } catch {
      ok = false;
    }
    if (!ok) {
      client.backpressure = true;
      if (!client.lastBackpressureAt) client.lastBackpressureAt = nowMs();
      if (isSnapshot) client.pendingFrame = frame;
      droppedFrames += 1;
    } else {
      client.backpressure = false;
      client.lastBackpressureAt = null;
      if (isSnapshot) client.pendingFrame = null;
    }
    return ok;
  }

  function frameFor(client, snapshot) {
    const id = ++seq;
    client.lastSeq = id;
    const data = JSON.stringify({ ...snapshot, lastEventId: id });
    return `id: ${id}\nevent: snapshot\ndata: ${data}\n\n`;
  }

  function broadcast(snapshot) {
    if (!snapshot) return 0;
    let sent = 0;
    for (const client of clients.values()) {
      if (client.closed) continue;
      writeFrame(client, frameFor(client, snapshot), { isSnapshot: true });
      sent += 1;
    }
    return sent;
  }

  function flush() {
    flushTimer = null;
    if (disposed || !pendingDirty) return;
    pendingDirty = false;
    const cid = pendingCommitteeId;
    pendingCommitteeId = null;
    let raw = null;
    try {
      raw = snapshotFor(cid);
    } catch {
      raw = null;
    }
    const snapshot = projectStreamSnapshot(raw);
    if (!snapshot) return;
    broadcast(snapshot);
  }

  /** 单一 ctx.on('committee:*') 订阅的唯一入口。 */
  function onEvent(ev) {
    if (disposed) return;
    const type = String((ev && ev.type) || '');
    if (!type.startsWith('committee:')) return;
    const payload = (ev && ev.payload) || {};
    const cid = payload.committeeId ? String(payload.committeeId) : null;
    if (!cid) return; // 无委员会归属的事件不扇出，避免泄露全局载荷
    if (clients.size === 0) return; // 无人监听时不计算快照，省 CPU
    pendingCommitteeId = cid;
    pendingDirty = true;
    if (!flushTimer) {
      flushTimer = setTimeout(flush, Math.max(0, Number(coalesceMs) || 0));
      flushTimer.unref?.();
    }
  }

  function startHeartbeat() {
    if (heartbeatTimer || disposed) return;
    heartbeatTimer = setInterval(() => {
      if (disposed) return;
      const now = nowMs();
      for (const client of [...clients.values()]) {
        if (client.closed) continue;
        // 慢客户端：背压持续达到/超过阈值直接断开，避免拖垮事件循环
        if (client.backpressure && client.lastBackpressureAt && (now - client.lastBackpressureAt) >= slowClientMs) {
          try { client.res.destroy?.(); } catch {}
          clearClient(client);
          continue;
        }
        if (client.backpressure) continue;
        writeFrame(client, ': ping\n\n', { isSnapshot: false });
      }
    }, Math.max(50, Number(heartbeatMs) || 15000));
    heartbeatTimer.unref?.();
  }

  /**
   * 接入一个 SSE 客户端。成功时返回 { ok:true, id, closedPromise }；
   * 失败（超限/无快照）返回 { ok:false, status, code, message }，由路由层写 429/404。
   */
  function serve(req, res, { committeeId = null } = {}) {
    if (disposed) {
      return { ok: false, status: 503, code: 'HUB_DISPOSED', message: 'SSE 枢纽已释放' };
    }
    const ip = ipOf(req);
    if (clients.size >= maxGlobal) {
      return {
        ok: false,
        status: 429,
        code: 'TOO_MANY_CONNECTIONS',
        message: `SSE 全局连接已达上限 ${maxGlobal}`,
        retryAfterSec: 5,
      };
    }
    if ((ipCounts.get(ip) || 0) >= maxPerIp) {
      return {
        ok: false,
        status: 429,
        code: 'TOO_MANY_CONNECTIONS_PER_IP',
        message: `单 IP SSE 连接已达上限 ${maxPerIp}`,
        retryAfterSec: 5,
      };
    }

    let raw = null;
    try { raw = snapshotFor(committeeId); } catch { raw = null; }
    const snapshot = projectStreamSnapshot(raw);
    if (!snapshot) {
      return { ok: false, status: 404, code: 'NO_SNAPSHOT', message: '当前没有可推送的委员会快照' };
    }

    if (!res || res.headersSent || res.writableEnded) {
      return { ok: false, status: 500, code: 'STREAM_UNAVAILABLE', message: '响应流不可用' };
    }

    const id = 'sse_' + nowMs().toString(36) + '_' + crypto.randomBytes(3).toString('hex');
    const client = {
      id,
      ip,
      req,
      res,
      closed: false,
      backpressure: false,
      lastBackpressureAt: null,
      lastFrame: null,
      pendingFrame: null,
      lastSeq: 0,
      openedAt: nowMs(),
    };
    clients.set(id, client);
    ipCounts.set(ip, (ipCounts.get(ip) || 0) + 1);

    let resolveClose;
    client.closedPromise = new Promise((resolve) => { resolveClose = resolve; });
    client.resolveClose = resolveClose;

    res.writeHead(200, {
      'Content-Type': 'text/event-stream; charset=utf-8',
      'Cache-Control': 'no-store',
      Connection: 'keep-alive',
      'X-Accel-Buffering': 'no',
      'X-Content-Type-Options': 'nosniff',
    });
    res.write(': connected\n\n');
    res.write('retry: 5000\n\n');
    writeFrame(client, frameFor(client, snapshot), { isSnapshot: true });

    const detach = () => clearClient(client);
    const onDrain = () => {
      if (client.closed) return;
      client.backpressure = false;
      client.lastBackpressureAt = null;
      const pending = client.pendingFrame;
      client.pendingFrame = null;
      if (pending) writeFrame(client, pending, { isSnapshot: true });
    };
    client.detach = () => {
      try { req?.off?.('close', detach); } catch {}
      try { req?.removeListener?.('close', detach); } catch {}
      try { res?.off?.('close', detach); } catch {}
      try { res?.removeListener?.('close', detach); } catch {}
      try { res?.off?.('error', detach); } catch {}
      try { req?.off?.('error', detach); } catch {}
      try { res?.off?.('drain', onDrain); } catch {}
      try { res?.removeListener?.('drain', onDrain); } catch {}
    };
    try { req?.on?.('close', detach); } catch {}
    try { req?.on?.('error', detach); } catch {}
    try { res?.on?.('close', detach); } catch {}
    try { res?.on?.('error', detach); } catch {}
    try { res?.on?.('drain', onDrain); } catch {}

    startHeartbeat();
    return { ok: true, id, closedPromise: client.closedPromise, client };
  }

  /** 插件 onDispose：结束全部连接、清定时器、解订阅位。 */
  function dispose() {
    disposed = true;
    if (flushTimer) {
      clearTimeout(flushTimer);
      flushTimer = null;
    }
    if (heartbeatTimer) {
      clearInterval(heartbeatTimer);
      heartbeatTimer = null;
    }
    for (const client of [...clients.values()]) {
      client.closed = true;
      try { client.detach?.(); } catch {}
      try { client.resolveClose?.(); } catch {}
      try { client.res.end(); } catch {}
    }
    clients.clear();
    ipCounts.clear();
  }

  return { onEvent, serve, flush, dispose, stats, broadcast };
}

function sendJson(res, status, payload, extraHeaders = {}) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
    ...extraHeaders,
  });
  res.end(body);
}

/**
 * GET /api/p/agent-committee/stream 处理器（回环闸门 + 429 + 长连不 end）。
 * 返回在客户端 close 时 resolve 的 Promise（宿主 await 挂住不影响其它请求）。
 */
export function createSseRouteHandler({ hub }) {
  return async function sseRouteHandler(req, res, ctxInfo = {}) {
    if (!isLoopbackRequest(req)) {
      sendJson(res, 403, {
        ok: false,
        code: 'LOOPBACK_ONLY',
        message: '/stream 仅允许本机回环访问（LAN 配对场景下请经 token 通道读取）',
      });
      return;
    }
    const params = ctxInfo.params || {};
    const query = ctxInfo.query || req?.query || {};
    const committeeId = String(params.id || query.committeeId || query.committee || '').trim() || null;
    const result = hub.serve(req, res, { committeeId });
    if (!result.ok) {
      sendJson(res, result.status, {
        ok: false,
        code: result.code,
        message: result.message,
      }, result.retryAfterSec ? { 'Retry-After': String(result.retryAfterSec) } : {});
      return;
    }
    return result.closedPromise;
  };
}
