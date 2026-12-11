// src/db/echo-ternary-client.mjs —— ECHO-T0 Rust 三进制内核二进制帧客户端与透明降级断路器
// ============================================================================
// 严格架构铁律（RFC v3.3 第 6.1 节）：
//   1. 禁止直接引入 SQLite 引擎（守住 src/db/engine.mjs 唯一入口铁律）；
//   2. 禁止 src/db/ 反向 import tools/；
//   3. Kernel 离线、超时、ECONNREFUSED、5xx 降级时严禁向 stderr 输出任何内容
//      （守住 tools/run-selftests-gate.mjs:125 红线）；
//   4. 100ms 硬超时（可经 AGENT_SOUL_ECHO_TERNARY_TIMEOUT_MS 覆盖）+ 3 次连续传输失败进 15s OPEN 断路器 + strictMode() 自动旁路；
//   5. 二进制帧协议：[meta_len: u32 LE][meta_json UTF-8][pad to 4B][query_f32: dim * 4B LE]。

import http from 'node:http';
import { getActiveKernel } from '../native/kernel-client.mjs';

const DEFAULT_TIMEOUT_MS = 100;
const DEFAULT_SYNC_TIMEOUT_MS = 30000;
const DEFAULT_INVALIDATE_TIMEOUT_MS = 500;
const CIRCUIT_FAILURE_THRESHOLD = 3;
const CIRCUIT_OPEN_MS = 15000;

let sharedAgent = null;
function getKeepAliveAgent() {
  if (!sharedAgent) {
    sharedAgent = new http.Agent({
      keepAlive: true,
      maxSockets: 8,
      keepAliveMsecs: 30000,
    });
  }
  return sharedAgent;
}

// 可选测试/独立运行直连覆盖（生产默认走 getActiveKernel()）
let overrideEndpoint = null;

// 断路器状态（CLOSED -> OPEN -> HALF_OPEN）
const circuit = {
  consecutiveFailures: 0,
  openUntilMs: 0,
  halfOpenProbing: false,
  lastReason: null,
};

// 内存态诊断指标（零 stderr 输出）
const stats = {
  requests: 0,
  hits: 0,
  warming: 0,
  fallbacks: 0,
  timeouts: 0,
  circuitSkips: 0,
  errors: 0,
};

/**
 * 读取灰度开关 `AGENT_SOUL_ECHO_TERNARY`（off | auto | on，默认 auto）。
 */
export function getTernaryMode() {
  const raw = String(process.env.AGENT_SOUL_ECHO_TERNARY || 'auto').trim().toLowerCase();
  if (raw === 'off' || raw === '0' || raw === 'false' || raw === 'disabled') return 'off';
  if (raw === 'on' || raw === '1' || raw === 'true' || raw === 'force') return 'on';
  return 'auto';
}

export function isTernaryEnabled() {
  return getTernaryMode() !== 'off';
}

function resolveTimeoutMs(overrideMs) {
  if (Number.isFinite(Number(overrideMs)) && Number(overrideMs) > 0) {
    return Math.floor(Number(overrideMs));
  }
  const envRaw = Number(process.env.AGENT_SOUL_ECHO_TERNARY_TIMEOUT_MS);
  if (Number.isFinite(envRaw) && envRaw > 0) return Math.floor(envRaw);
  return DEFAULT_TIMEOUT_MS;
}

/**
 * 解析目标 Rust Kernel 端点（优先显式参数/测试注入，其次复用 `getActiveKernel()`，最后可选环境变量端口）。
 */
export function resolveTernaryKernelEndpoint(explicitEndpoint = null) {
  const cand = explicitEndpoint || overrideEndpoint;
  if (cand && Number(cand.port) > 0) {
    return {
      host: String(cand.host || '127.0.0.1'),
      port: Number(cand.port),
    };
  }
  try {
    const active = getActiveKernel();
    if (active && typeof active.isReady === 'function' && active.isReady()) {
      const st = typeof active.status === 'function' ? active.status() : null;
      if (st && st.ready && Number(st.port) > 0) {
        return { host: '127.0.0.1', port: Number(st.port) };
      }
    }
  } catch {
    // 静默忽略，零 stderr
  }
  const envPort = Number(process.env.AGENT_SOUL_ECHO_TERNARY_PORT);
  if (Number.isFinite(envPort) && envPort > 0) {
    return { host: '127.0.0.1', port: Math.floor(envPort) };
  }
  return null;
}

export function setTernaryKernelEndpointForTest(endpoint) {
  if (!endpoint) {
    overrideEndpoint = null;
    return;
  }
  overrideEndpoint = {
    host: String(endpoint.host || '127.0.0.1'),
    port: Number(endpoint.port),
  };
}

export function resetTernaryCircuitBreaker() {
  circuit.consecutiveFailures = 0;
  circuit.openUntilMs = 0;
  circuit.halfOpenProbing = false;
  circuit.lastReason = null;
}

export function getTernaryClientStats() {
  const now = Date.now();
  return {
    ...stats,
    mode: getTernaryMode(),
    circuitState: circuit.openUntilMs > now
      ? 'OPEN'
      : (circuit.halfOpenProbing ? 'HALF_OPEN' : 'CLOSED'),
    consecutiveFailures: circuit.consecutiveFailures,
    openRemainingMs: Math.max(0, circuit.openUntilMs - now),
    lastReason: circuit.lastReason,
  };
}

function acquireCircuitSlot() {
  const now = Date.now();
  if (circuit.openUntilMs > now) {
    return { allowed: false, halfOpen: false };
  }
  if (circuit.openUntilMs > 0) {
    if (circuit.halfOpenProbing) return { allowed: false, halfOpen: false };
    circuit.halfOpenProbing = true;
    return { allowed: true, halfOpen: true };
  }
  return { allowed: true, halfOpen: false };
}

function recordCircuitSuccess() {
  circuit.consecutiveFailures = 0;
  circuit.openUntilMs = 0;
  circuit.halfOpenProbing = false;
  circuit.lastReason = null;
}

function recordCircuitFailure(reason) {
  circuit.halfOpenProbing = false;
  circuit.consecutiveFailures += 1;
  circuit.lastReason = String(reason || 'transport_error');
  if (circuit.consecutiveFailures >= CIRCUIT_FAILURE_THRESHOLD) {
    circuit.openUntilMs = Date.now() + CIRCUIT_OPEN_MS;
  }
}

/**
 * 编码 `/kernel/echo/ternary/search` 二进制帧：
 *   `[meta_len: u32 LE][meta_json UTF-8][pad to 4B][query_f32: dim * 4B LE]`
 * 零浮点文本序列化与舍入误差。
 */
export function encodeTernarySearchFrame(metaObj, queryVector) {
  const dim = queryVector ? queryVector.length : 0;
  const metaBuf = Buffer.from(JSON.stringify(metaObj), 'utf8');
  const paddedMetaLen = (metaBuf.length + 3) & ~3;
  const totalBytes = 4 + paddedMetaLen + dim * 4;
  const frame = Buffer.allocUnsafe(totalBytes);
  frame.writeUInt32LE(metaBuf.length, 0);
  metaBuf.copy(frame, 4);
  if (paddedMetaLen > metaBuf.length) {
    frame.fill(0, 4 + metaBuf.length, 4 + paddedMetaLen);
  }
  let off = 4 + paddedMetaLen;
  for (let i = 0; i < dim; i += 1) {
    frame.writeFloatLE(Number(queryVector[i]), off);
    off += 4;
  }
  return frame;
}

function postRaw(endpoint, reqPath, payloadBuf, contentType, timeoutMs) {
  return new Promise((resolve) => {
    let settled = false;
    const finish = (val) => {
      if (settled) return;
      settled = true;
      resolve(val);
    };

    const req = http.request({
      hostname: endpoint.host,
      port: endpoint.port,
      path: reqPath,
      method: 'POST',
      agent: getKeepAliveAgent(),
      headers: {
        'Content-Type': contentType,
        'Content-Length': payloadBuf.length,
      },
    }, (res) => {
      const statusCode = Number(res.statusCode) || 0;
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('error', () => finish({ ok: false, statusCode: 0, body: null, reason: 'response_error' }));
      res.on('end', () => {
        try {
          const text = Buffer.concat(chunks).toString('utf8');
          const parsed = text ? JSON.parse(text) : null;
          finish({
            ok: statusCode >= 200 && statusCode < 300,
            statusCode,
            body: parsed,
            reason: statusCode >= 200 && statusCode < 300 ? null : `http_${statusCode}`,
          });
        } catch {
          finish({ ok: false, statusCode, body: null, reason: 'json_parse_error' });
        }
      });
    });

    req.setTimeout(timeoutMs, () => {
      try { req.destroy(); } catch { /* ignore */ }
      finish({ ok: false, statusCode: 0, body: null, reason: 'timeout' });
    });
    req.on('error', () => {
      // 严禁向 stderr 打 ECONNREFUSED / error
      finish({ ok: false, statusCode: 0, body: null, reason: 'connection_error' });
    });
    req.write(payloadBuf);
    req.end();
  });
}

function getJson(endpoint, reqPath, timeoutMs) {
  return new Promise((resolve) => {
    let settled = false;
    const finish = (val) => {
      if (settled) return;
      settled = true;
      resolve(val);
    };

    const req = http.request({
      hostname: endpoint.host,
      port: endpoint.port,
      path: reqPath,
      method: 'GET',
      agent: getKeepAliveAgent(),
    }, (res) => {
      const statusCode = Number(res.statusCode) || 0;
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('error', () => finish({ ok: false, statusCode: 0, body: null, reason: 'response_error' }));
      res.on('end', () => {
        try {
          const text = Buffer.concat(chunks).toString('utf8');
          const parsed = text ? JSON.parse(text) : null;
          finish({ ok: statusCode >= 200 && statusCode < 300, statusCode, body: parsed });
        } catch {
          finish({ ok: false, statusCode, body: null, reason: 'json_parse_error' });
        }
      });
    });

    req.setTimeout(timeoutMs, () => {
      try { req.destroy(); } catch { /* ignore */ }
      finish({ ok: false, statusCode: 0, body: null, reason: 'timeout' });
    });
    req.on('error', () => finish({ ok: false, statusCode: 0, body: null, reason: 'connection_error' }));
    req.end();
  });
}

/**
 * 调用 Rust Kernel `/kernel/echo/ternary/search`（二进制帧 + 100ms 硬超时 + 断路器 + 零 stderr）。
 *
 * 返回：
 *   - `{ ok: true, ready: true, ... }`：命中 Rust 加速结果
 *   - `{ ok: false, fallback: true, warming?: boolean, reason: string }`：任意不可用/未就绪/超时场景，调用方无感回落同步路径
 */
export async function searchTernaryKernel(meta, queryVector, options = {}) {
  if (!isTernaryEnabled()) {
    return { ok: false, fallback: true, reason: 'disabled' };
  }
  const endpoint = resolveTernaryKernelEndpoint(options.kernelEndpoint || null);
  if (!endpoint) {
    return { ok: false, fallback: true, reason: 'kernel_unavailable' };
  }
  const slot = acquireCircuitSlot();
  if (!slot.allowed) {
    stats.circuitSkips += 1;
    stats.fallbacks += 1;
    return { ok: false, fallback: true, reason: 'circuit_open' };
  }

  let circuitSettled = false;
  try {
    stats.requests += 1;
    const timeoutMs = resolveTimeoutMs(options.timeoutMs);
    let frame;
    try {
      frame = encodeTernarySearchFrame(meta, queryVector);
    } catch {
      stats.fallbacks += 1;
      return { ok: false, fallback: true, reason: 'encode_failed' };
    }

    const res = await postRaw(
      endpoint,
      '/kernel/echo/ternary/search',
      frame,
      'application/octet-stream',
      timeoutMs,
    );

    if (!res.ok || !res.body || typeof res.body !== 'object') {
      stats.errors += 1;
      if (res.reason === 'timeout') stats.timeouts += 1;
      stats.fallbacks += 1;
      recordCircuitFailure(res.reason || 'transport_error');
      circuitSettled = true;
      return { ok: false, fallback: true, reason: res.reason || 'transport_error' };
    }

    // 200 OK 通信正常即复位断路器（warming 属于正常状态，不计失败）
    recordCircuitSuccess();
    circuitSettled = true;

    if (res.body.ok === true && res.body.ready === true && Array.isArray(res.body.results)) {
      stats.hits += 1;
      return res.body;
    }

    if (res.body.warming === true) {
      stats.warming += 1;
      stats.fallbacks += 1;
      return { ok: false, fallback: true, warming: true, reason: res.body.reason || 'warming' };
    }

    stats.fallbacks += 1;
    return { ok: false, fallback: true, reason: res.body.error || 'not_ready' };
  } finally {
    if (slot.halfOpen && !circuitSettled) {
      circuit.halfOpenProbing = false;
    }
  }
}

/**
 * 显式同步/预热分片 `/kernel/echo/ternary/sync`。
 */
export async function syncTernaryKernel(payload, options = {}) {
  const endpoint = resolveTernaryKernelEndpoint(options.kernelEndpoint || null);
  if (!endpoint) return { ok: false, ready: false, reason: 'kernel_unavailable' };
  const timeoutMs = Number.isFinite(Number(options.timeoutMs)) && Number(options.timeoutMs) > 0
    ? Math.floor(Number(options.timeoutMs))
    : DEFAULT_SYNC_TIMEOUT_MS;
  const buf = Buffer.from(JSON.stringify(payload || {}), 'utf8');
  const res = await postRaw(endpoint, '/kernel/echo/ternary/sync', buf, 'application/json', timeoutMs);
  if (!res.ok || !res.body) {
    return { ok: false, ready: false, reason: res.reason || 'sync_failed' };
  }
  return res.body;
}

/**
 * 通知 Rust Kernel 失效分片 `/kernel/echo/ternary/invalidate`（默认静默、不抛错、零 stderr）。
 */
export async function invalidateTernaryKernel(payload = {}, options = {}) {
  const endpoint = resolveTernaryKernelEndpoint(options.kernelEndpoint || null);
  if (!endpoint) return { ok: false, invalidated: 0, reason: 'kernel_unavailable' };
  const timeoutMs = Number.isFinite(Number(options.timeoutMs)) && Number(options.timeoutMs) > 0
    ? Math.floor(Number(options.timeoutMs))
    : DEFAULT_INVALIDATE_TIMEOUT_MS;
  const buf = Buffer.from(JSON.stringify(payload || {}), 'utf8');
  const res = await postRaw(endpoint, '/kernel/echo/ternary/invalidate', buf, 'application/json', timeoutMs);
  if (!res.ok || !res.body) {
    return { ok: false, invalidated: 0, reason: res.reason || 'invalidate_failed' };
  }
  return res.body;
}

/**
 * 查询 Rust Kernel 三进制分片状态 `/kernel/echo/ternary/status`。
 */
export async function getTernaryKernelStatus(options = {}) {
  const endpoint = resolveTernaryKernelEndpoint(options.kernelEndpoint || null);
  if (!endpoint) return null;
  const timeoutMs = Number.isFinite(Number(options.timeoutMs)) && Number(options.timeoutMs) > 0
    ? Math.floor(Number(options.timeoutMs))
    : 500;
  const res = await getJson(endpoint, '/kernel/echo/ternary/status', timeoutMs);
  return res.ok ? res.body : null;
}
