// sse-client.mjs —— 委员会监控实时通道（零依赖）
//
// 契约（对应硬约束 C5 / 任务书）：
//   - EventSource('/api/p/agent-committee/stream')，只消费服务端白名单快照事件；
//   - hello / pulse / snapshot / message 一律 200ms 合并防抖，只刷新一次 /graph；
//   - /graph 响应按 rev 单调校验，rev < lastRev 直接丢弃（防乱序覆盖）；
//   - 连续 SSE 错误 >= 2 次才启动 5000ms 降级轮询；document.hidden 时暂停轮询；
//   - SSE 一旦恢复（open / 收到事件）立即停止轮询并全量 resync；
//   - 路由可能尚未接线（404/403），错误只上报、不抛异常。

const DEFAULT_BASE_URL = '/api/p/agent-committee';

/** 委员会 rev 是 'updatedAt|sourceSeq|boardSeq|queued|sessionCount' 复合串，逐段比较。 */
export function compareRev(a, b) {
  if (a === b) return 0;
  const left = a == null ? null : String(a);
  const right = b == null ? null : String(b);
  if (left == null) return -1;
  if (right == null) return 1;
  const as = left.split('|');
  const bs = right.split('|');
  const n = Math.max(as.length, bs.length);
  for (let i = 0; i < n; i += 1) {
    const x = as[i] == null ? '' : as[i];
    const y = bs[i] == null ? '' : bs[i];
    if (x === y) continue;
    const nx = Number(x);
    const ny = Number(y);
    if (x !== '' && y !== '' && Number.isFinite(nx) && Number.isFinite(ny)) {
      return nx < ny ? -1 : 1;
    }
    return x < y ? -1 : 1;
  }
  return 0;
}

function isHidden() {
  try {
    return typeof document !== 'undefined' && document.visibilityState === 'hidden';
  } catch {
    return false;
  }
}

/**
 * @param {{
 *   baseUrl?: string,
 *   committeeId?: string|null,
 *   coalesceMs?: number,
 *   pollMs?: number,
 *   sseErrorThreshold?: number,
 *   onGraph?: (graph: object, meta: object) => void,
 *   onStatus?: (status: string, meta: object) => void,
 *   onError?: (error: Error, meta: object) => void,
 *   fetchImpl?: Function,
 *   EventSourceImpl?: Function,
 * }} options
 */
export function createSseClient(options = {}) {
  const baseUrl = String(options.baseUrl || DEFAULT_BASE_URL).replace(/\/+$/, '');
  const coalesceMs = Number.isFinite(Number(options.coalesceMs)) ? Math.max(0, Number(options.coalesceMs)) : 200;
  const pollMs = Number.isFinite(Number(options.pollMs)) ? Math.max(1000, Number(options.pollMs)) : 5000;
  const errorThreshold = Number.isFinite(Number(options.sseErrorThreshold))
    ? Math.max(1, Number(options.sseErrorThreshold))
    : 2;

  const onGraph = typeof options.onGraph === 'function' ? options.onGraph : () => {};
  const onStatus = typeof options.onStatus === 'function' ? options.onStatus : () => {};
  const onError = typeof options.onError === 'function' ? options.onError : () => {};

  const fetchImpl = options.fetchImpl
    || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);
  const EventSourceImpl = options.EventSourceImpl
    || (typeof EventSource === 'function' ? EventSource : null);

  let committeeId = options.committeeId || null;
  let es = null;
  let lastRev = null;
  let lastGraph = null;
  let lastError = null;
  let status = 'idle';
  let sseErrors = 0;
  let polling = false;
  let coalesceTimer = null;
  let pollTimer = null;
  let inFlight = false;
  let dirty = false;
  let destroyed = false;
  let lastUpdateAt = 0;
  let recoveryInFlight = false;

  function streamUrl() {
    const q = committeeId ? `?committeeId=${encodeURIComponent(committeeId)}` : '';
    return `${baseUrl}/stream${q}`;
  }

  function graphUrl() {
    const id = committeeId || 'latest';
    return `${baseUrl}/committees/${encodeURIComponent(id)}/graph`;
  }

  function emitStatus(next, extra = {}) {
    if (status !== next || extra.force) {
      status = next;
    }
    onStatus(status, {
      committeeId,
      polling,
      sseErrors,
      lastRev,
      lastUpdateAt,
      lastError,
      ...extra,
    });
  }

  function stopPolling() {
    polling = false;
    if (pollTimer) {
      clearTimeout(pollTimer);
      pollTimer = null;
    }
  }

  function schedulePoll(delay) {
    if (destroyed || !polling) return;
    if (pollTimer) clearTimeout(pollTimer);
    pollTimer = setTimeout(pollTick, Math.max(0, delay));
  }

  function pollTick() {
    pollTimer = null;
    if (destroyed || !polling) return;
    if (!isHidden()) pullGraph(false);
    schedulePoll(pollMs);
  }

  function startPolling() {
    if (destroyed || polling) {
      if (polling) schedulePoll(pollMs);
      return;
    }
    polling = true;
    emitStatus('polling', { force: true });
    schedulePoll(0);
  }

  function closeEs() {
    if (!es) return;
    try {
      es.onopen = null;
      es.onerror = null;
      es.onmessage = null;
      es.close();
    } catch {
      /* 忽略关闭异常 */
    }
    es = null;
  }

  function scheduleRefresh(delay = coalesceMs) {
    if (destroyed) return;
    if (coalesceTimer) clearTimeout(coalesceTimer);
    coalesceTimer = setTimeout(() => {
      coalesceTimer = null;
      if (destroyed) return;
      pullGraph(false);
    }, Math.max(0, delay));
  }

  async function pullGraph(force) {
    if (destroyed) return;
    if (!fetchImpl) {
      const err = new Error('当前环境不支持 fetch，无法读取 /graph');
      err.code = 'NO_FETCH';
      lastError = err;
      onError(err, { kind: 'graph', code: err.code });
      return;
    }
    if (inFlight) {
      dirty = true;
      return;
    }
    inFlight = true;
    try {
      const res = await fetchImpl(graphUrl(), {
        method: 'GET',
        headers: { Accept: 'application/json' },
        cache: 'no-store',
        credentials: 'same-origin',
      });
      if (!res || !res.ok) {
        const err = new Error(`/graph HTTP ${res ? res.status : 'N/A'}`);
        err.code = `HTTP_${res ? res.status : 'NA'}`;
        err.status = res ? res.status : 0;
        throw err;
      }
      let data;
      try {
        data = await res.json();
      } catch (e) {
        const err = new Error(' /graph 返回非 JSON');
        err.code = 'BAD_JSON';
        throw err;
      }
      if (!data || data.ok === false || !data.committee) {
        const err = new Error((data && data.message) || '委员会图数据不可用');
        err.code = (data && data.code) || 'GRAPH_UNAVAILABLE';
        err.payload = data || null;
        throw err;
      }
      const rev = data.rev == null ? null : String(data.rev);
      if (rev != null && lastRev != null && compareRev(rev, lastRev) < 0) {
        // 乱序/过期快照：直接丢弃，不覆盖较新视图
        lastError = null;
        return;
      }
      lastRev = rev;
      lastGraph = data;
      lastUpdateAt = Date.now();
      lastError = null;
      try {
        onGraph(data, { rev, force: Boolean(force) });
      } catch (e) {
        // 渲染异常不应打断实时通道
        onError(e instanceof Error ? e : new Error(String(e)), { kind: 'render' });
      }
      if (status === 'polling' || status === 'reconnecting' || status === 'offline') {
        // 轮询/降级期间拿到有效快照：若 SSE 已不可用，保持 POLLING 徽章；SSE 恢复由事件触发
        if (!es || es.readyState === 2 || es.readyState === 0) {
          if (polling) emitStatus('polling', { force: true });
        }
      }
    } catch (err) {
      lastError = err instanceof Error ? err : new Error(String(err));
      onError(lastError, { kind: 'graph', code: lastError.code || null });
    } finally {
      inFlight = false;
      if (dirty && !destroyed) {
        dirty = false;
        scheduleRefresh(0);
      }
    }
  }

  function onSseAlive() {
    if (destroyed) return;
    sseErrors = 0;
    if (polling) stopPolling();
    if (status !== 'live') emitStatus('live', { force: true, recovered: true });
    if (recoveryInFlight) return;
    recoveryInFlight = true;
    // 恢复即全量 resync
    pullGraph(true).finally(() => {
      recoveryInFlight = false;
    });
  }

  function handleOpen() {
    if (destroyed) return;
    onSseAlive();
  }

  function handleSseError() {
    if (destroyed) return;
    sseErrors += 1;
    const err = new Error('SSE 连接中断');
    err.code = 'SSE_ERROR';
    lastError = err;
    onError(err, { kind: 'sse', sseErrors });
    if (sseErrors >= errorThreshold) {
      startPolling();
    } else if (status !== 'polling') {
      emitStatus('reconnecting', { force: true });
    }
  }

  function handleSseEvent(event) {
    if (destroyed) return;
    let seqGap = false;
    if (event && event.data) {
      try {
        const parsed = JSON.parse(event.data);
        const rawId = parsed && parsed.lastEventId != null ? parsed.lastEventId : (event.lastEventId || null);
        if (rawId != null && rawId !== '') {
          const nextNum = Number(rawId);
          if (Number.isFinite(nextNum)) {
            if (typeof lastEventId === 'number' && nextNum > lastEventId + 1) {
              seqGap = true;
            }
            lastEventId = nextNum;
          } else {
            lastEventId = rawId;
          }
        }
      } catch {
        /* 心跳/非 JSON 注释帧直接忽略 */
      }
    }
    if (status !== 'live' || polling || sseErrors > 0) {
      onSseAlive();
    } else if (seqGap) {
      // 检测到事件序号缺口：跳过防抖，立刻全量 resync
      pullGraph(true);
    } else {
      scheduleRefresh(coalesceMs);
    }
  }

  let lastEventId = null;

  function connect() {
    if (destroyed) return;
    closeEs();
    if (!EventSourceImpl) {
      emitStatus('offline', { force: true, reason: 'no-eventsource' });
      startPolling();
      return;
    }
    emitStatus(status === 'live' ? 'reconnecting' : 'connecting', { force: true });
    try {
      es = new EventSourceImpl(streamUrl());
    } catch (e) {
      sseErrors += 1;
      const err = new Error(`EventSource 创建失败: ${(e && e.message) || e}`);
      err.code = 'SSE_CONSTRUCT';
      lastError = err;
      onError(err, { kind: 'sse' });
      if (sseErrors >= errorThreshold) startPolling();
      return;
    }
    es.onopen = handleOpen;
    es.onerror = handleSseError;
    es.onmessage = handleSseEvent;
    ['hello', 'pulse', 'snapshot'].forEach((type) => {
      try {
        es.addEventListener(type, handleSseEvent);
      } catch {
        /* 部分实现不支持 addEventListener */
      }
    });
  }

  function handleVisibility() {
    if (destroyed || isHidden()) return;
    if (polling) pullGraph(false);
    else if (status === 'reconnecting' || status === 'offline') pullGraph(false);
  }

  if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
    document.addEventListener('visibilitychange', handleVisibility);
  }

  // 启动：先拉一次全量，再开 SSE（避免首屏空等）
  pullGraph(true);
  connect();

  return {
    setCommittee(nextId) {
      const normalized = nextId ? String(nextId) : null;
      if (normalized === committeeId) return;
      committeeId = normalized;
      lastRev = null;
      lastGraph = null;
      lastError = null;
      sseErrors = 0;
      stopPolling();
      closeEs();
      connect();
      pullGraph(true);
    },
    refreshNow(force = true) {
      return pullGraph(force !== false);
    },
    getCommitteeId() {
      return committeeId;
    },
    getLastRev() {
      return lastRev;
    },
    getLastGraph() {
      return lastGraph;
    },
    getStatus() {
      return status;
    },
    getLastError() {
      return lastError;
    },
    isPolling() {
      return polling;
    },
    isSseOpen() {
      try {
        return Boolean(es && es.readyState === 1);
      } catch {
        return false;
      }
    },
    getLastEventId() {
      return lastEventId;
    },
    destroy() {
      if (destroyed) return;
      destroyed = true;
      stopPolling();
      if (coalesceTimer) {
        clearTimeout(coalesceTimer);
        coalesceTimer = null;
      }
      closeEs();
      if (typeof document !== 'undefined' && typeof document.removeEventListener === 'function') {
        document.removeEventListener('visibilitychange', handleVisibility);
      }
      status = 'idle';
      onStatus('idle', { committeeId });
    },
  };
}
