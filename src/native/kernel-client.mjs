// Native Rust Kernel Client (src/native/kernel-client.mjs)
//
// Responsibilities:
//   1. Cross-platform discovery and lifecycle management of agent-soul-kernel
//      (127.0.0.1 ephemeral port, explicit --watch-stdin lifecycle coupling);
//   2. Keep-Alive HTTP proxy for overview, sessions, frames, search, diagnose,
//      incremental index pushes, and soul directory scanning;
//   3. Graceful fallback when the native binary is absent, disabled, or unavailable
//      without crashing the host Node process.

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';

/**
 * 解析 AuraBot 唯一真相源目录，确立一经落盘永不漂移的 4 级确定性优先级：
 *   1. 显式环境变量 `AURABOT_DATA_DIR`
 *   2. 若便携目录 `<dataDir>/aurabot/config.json` 已存在，优先锁定之（绝不因外部冒出旧文件而跳槽）
 *   3. 否则若 `DSH_HOME/plugins-data/aurabot/config.json`（或 `~/.dsh/plugins-data/aurabot/config.json`）已存在，沿用之
 *   4. 否则默认使用当前 AgentSoul 的便携目录 `<dataDir>/aurabot`
 */
export function resolveAurabotDataDir(dataDir) {
  const explicit = String(process.env.AURABOT_DATA_DIR || '').trim();
  if (explicit) return path.resolve(explicit);
  const portableDir = path.resolve(path.join(String(dataDir), 'aurabot'));
  try {
    if (fs.existsSync(path.join(portableDir, 'config.json'))) {
      return portableDir;
    }
  } catch { /* ignore */ }
  const dshHome = String(process.env.DSH_HOME || '').trim() || path.join(os.homedir(), '.dsh');
  const dshAurabotDir = path.resolve(path.join(dshHome, 'plugins-data', 'aurabot'));
  try {
    if (fs.existsSync(path.join(dshAurabotDir, 'config.json'))) {
      return dshAurabotDir;
    }
  } catch { /* ignore */ }
  return portableDir;
}

export const BATCH_OPEN_MAX_ITEMS = 128;
export const BATCH_OPEN_DEFAULT_MAX_BYTES = 2 * 1024 * 1024;
export const BATCH_OPEN_HARD_MAX_BYTES = 8 * 1024 * 1024;

let activeKernelClient = null;

export function getActiveKernel() {
  if (activeKernelClient && typeof activeKernelClient.isReady === 'function' && activeKernelClient.isReady()) {
    return activeKernelClient;
  }
  return null;
}

function isExecutableFile(filePath) {
  if (!filePath || typeof filePath !== 'string') return false;
  try {
    if (!fs.statSync(filePath).isFile()) return false;
    if (process.platform !== 'win32') {
      fs.accessSync(filePath, fs.constants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

export function findKernelBinary(opts = {}) {
  const binName = process.platform === 'win32'
    ? 'agent-soul-kernel.exe'
    : 'agent-soul-kernel';

  const roots = [];
  for (const r of [opts.appRoot, opts.root, process.cwd()]) {
    if (typeof r === 'string' && r.trim() && !roots.includes(r)) {
      roots.push(r);
    }
  }

  const cands = [];
  if (typeof opts.binPath === 'string' && opts.binPath.trim()) {
    cands.push(opts.binPath.trim());
  }
  if (process.env.AGENT_SOUL_KERNEL_BIN && process.env.AGENT_SOUL_KERNEL_BIN.trim()) {
    cands.push(process.env.AGENT_SOUL_KERNEL_BIN.trim());
  }
  for (const r of roots) {
    cands.push(
      path.join(r, 'bin', binName),
      path.join(r, binName),
    );
    if (process.platform === 'win32') {
      cands.push(
        path.join(r, 'native', 'agent-soul-kernel', 'target', 'x86_64-pc-windows-gnu', 'release', binName),
      );
    }
    cands.push(
      path.join(r, 'native', 'agent-soul-kernel', 'target', 'release', binName),
    );
  }

  for (const c of cands) {
    if (isExecutableFile(c)) return c;
  }
  return null;
}

export function createKernelClient(opts = {}) {
  const binPath = opts.binPath === null
    ? null
    : (typeof opts.binPath === 'string' && opts.binPath.trim()
      ? opts.binPath.trim()
      : findKernelBinary(opts));
  const dataDir = opts.dataDir || 'data';
  const soulRoot = opts.soulRoot || '';
  const log = typeof opts.log === 'function' ? opts.log : () => {};
  const spawnFn = typeof opts.spawnFn === 'function' ? opts.spawnFn : spawn;
  const fastPollMs = Number(opts.fastPollMs) > 0 ? Math.floor(Number(opts.fastPollMs)) : 2000;
  const keepalivePollMs = Number(opts.keepalivePollMs) > 0 ? Math.floor(Number(opts.keepalivePollMs)) : 30000;
  const maxBuildingPollMs = Number(opts.maxBuildingPollMs) > 0 ? Math.floor(Number(opts.maxBuildingPollMs)) : 10 * 60 * 1000;
  const statusRefreshGapMs = Number(opts.statusRefreshGapMs) > 0 ? Math.floor(Number(opts.statusRefreshGapMs)) : 1500;
  const healthTimeoutMs = Number(opts.healthTimeoutMs) > 0 ? Math.floor(Number(opts.healthTimeoutMs)) : 1200;

  let child = null;
  let port = 0;
  let pid = 0;
  let ready = false;
  let stopping = false;
  let startPromise = null;
  let lastError = null;
  let lastErrorKind = null; // 'timeout' | 'socket_hang_up' | 'network' | null
  let lastSuccessAt = 0;
  let lastPingMs = null;
  let lastTimeoutAt = 0;
  let timeoutCount = 0;
  let agent = null;
  let pollTimer = null;
  let pollMode = null; // 'fast' | 'keepalive' | null
  let buildingPollStartedAt = 0;
  let lastHealthAt = 0;
  let refreshInflight = null;
  let metrics = {
    rssMb: 0,
    built: false,
    building: false,
    sessions: 0,
    rows: 0,
  };

  function resetMetrics() {
    lastPingMs = null;
    metrics = {
      rssMb: 0,
      built: false,
      building: false,
      sessions: 0,
      rows: 0,
    };
  }

  function recordPingMs(startedAt) {
    const elapsed = performance.now() - startedAt;
    if (Number.isFinite(elapsed) && elapsed >= 0) {
      lastPingMs = Math.round(elapsed * 100) / 100;
    }
  }

  function stopPolling() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
    pollMode = null;
    buildingPollStartedAt = 0;
  }

  function ensurePolling() {
    if (!ready || !port || stopping) {
      stopPolling();
      return;
    }
    const needsFast = !metrics.built || metrics.building;
    const now = Date.now();
    if (needsFast && !buildingPollStartedAt) {
      buildingPollStartedAt = now;
    } else if (!needsFast) {
      buildingPollStartedAt = 0;
    }
    const fastExpired = needsFast && buildingPollStartedAt > 0 && (now - buildingPollStartedAt) >= maxBuildingPollMs;
    const wantMode = (needsFast && !fastExpired) ? 'fast' : 'keepalive';
    if (pollMode === wantMode && pollTimer) return;

    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
    pollMode = wantMode;
    const intervalMs = wantMode === 'fast' ? fastPollMs : keepalivePollMs;
    pollTimer = setInterval(() => {
      if (!ready || !port || stopping) {
        stopPolling();
        return;
      }
      if (refreshInflight) return;
      refreshStatus(healthTimeoutMs).catch(() => null);
    }, intervalMs);
    pollTimer.unref?.();
  }

  function clearErrorState({ markSuccess = false } = {}) {
    lastError = null;
    lastErrorKind = null;
    if (markSuccess) {
      lastSuccessAt = Date.now();
    }
  }

  function recordSocketError(err) {
    const msg = String((err && err.message) || err);
    lastError = msg;
    lastErrorKind = /hang up|econnreset|epipe|aborted/i.test(msg) ? 'socket_hang_up' : 'network';
    return msg;
  }

  function recordTimeoutError(reqPath, timeoutMs) {
    const msg = `request timeout (${timeoutMs}ms): ${reqPath}`;
    lastError = msg;
    lastErrorKind = 'timeout';
    lastTimeoutAt = Date.now();
    timeoutCount += 1;
    return msg;
  }

  function syncMetrics(payload) {
    if (!payload || typeof payload !== 'object' || !payload.ok) return;
    clearErrorState({ markSuccess: true });
    if (typeof payload.rssMB === 'number' && Number.isFinite(payload.rssMB)) {
      metrics.rssMb = payload.rssMB;
    } else if (typeof payload.rssMb === 'number' && Number.isFinite(payload.rssMb)) {
      metrics.rssMb = payload.rssMb;
    }
    if (typeof payload.indexBuilt === 'boolean') {
      metrics.built = payload.indexBuilt;
    }
    if (typeof payload.indexBuilding === 'boolean') {
      metrics.building = payload.indexBuilding;
    }
    if (typeof payload.sessions === 'number' && Number.isFinite(payload.sessions)) {
      metrics.sessions = payload.sessions;
    }
    if (typeof payload.indexRows === 'number' && Number.isFinite(payload.indexRows)) {
      metrics.rows = payload.indexRows;
    }
  }

  function ensureAgent() {
    if (!agent) {
      agent = new http.Agent({ keepAlive: true, maxSockets: 16 });
    }
    return agent;
  }

  function computeAvailable() {
    return Boolean(binPath && process.env.AGENT_SOUL_NO_KERNEL !== '1');
  }

  function terminateChild(proc) {
    if (!proc) return;
    try { proc.stdin?.end(); } catch {}
    try { proc.kill(); } catch {}
    const killer = setTimeout(() => {
      try {
        if (proc.exitCode === null && proc.signalCode === null) {
          proc.kill('SIGKILL');
        }
      } catch {}
    }, 500);
    killer.unref?.();
    proc.once('exit', () => clearTimeout(killer));
  }

  function requestJsonWithStatus(method, reqPath, body = null, timeoutMs = 4000) {
    if (!ready || !port) {
      return Promise.resolve({ ok: false, statusCode: 0, body: null, error: 'kernel not ready' });
    }
    return new Promise((resolve) => {
      const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
      const headers = payload
        ? { 'Content-Type': 'application/json', 'Content-Length': payload.length }
        : undefined;
      let done = false;
      let timedOut = false;
      const t0 = performance.now();
      const finish = (val) => {
        if (done) return;
        done = true;
        resolve(val);
      };

      const req = http.request({
        hostname: '127.0.0.1',
        port,
        path: reqPath,
        method,
        agent: ensureAgent(),
        headers,
      }, (res) => {
        const statusCode = Number(res.statusCode) || 0;
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('error', (e) => {
          if (timedOut) return;
          const msg = recordSocketError(e);
          finish({ ok: false, statusCode: 0, body: null, error: msg, errorKind: lastErrorKind });
        });
        res.on('end', () => {
          if (timedOut) return;
          const raw = Buffer.concat(chunks).toString('utf8');
          let parsed = null;
          try {
            parsed = raw ? JSON.parse(raw) : null;
          } catch {
            parsed = { ok: false, error: raw ? raw.slice(0, 240) : `HTTP ${statusCode}` };
          }
          const ok = statusCode >= 200 && statusCode < 300;
          const bodyOk = !(parsed && typeof parsed === 'object' && parsed.ok === false);
          if (ok && bodyOk) {
            clearErrorState({ markSuccess: true });
            recordPingMs(t0);
          }
          finish({
            ok,
            statusCode,
            body: parsed,
            error: statusCode >= 400
              ? String((parsed && (parsed.error || parsed.message)) || `HTTP ${statusCode}`)
              : null,
          });
        });
      });

      req.setTimeout(timeoutMs, () => {
        if (done) return;
        timedOut = true;
        const msg = recordTimeoutError(reqPath, timeoutMs);
        try { req.destroy(); } catch {}
        finish({ ok: false, statusCode: 0, body: null, error: 'timeout', errorKind: 'timeout', timedOut: true, detail: msg });
      });
      req.on('error', (e) => {
        // 忽略本地超时主动 req.destroy() 触发的继发 socket hang up，防止粘滞红错
        if (timedOut) return;
        const msg = recordSocketError(e);
        finish({ ok: false, statusCode: 0, body: null, error: msg, errorKind: lastErrorKind });
      });
      if (payload) req.write(payload);
      req.end();
    });
  }

  function requestJson(method, reqPath, body = null, timeoutMs = 4000) {
    if (!ready || !port) return Promise.resolve(null);
    return new Promise((resolve) => {
      const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
      const headers = payload
        ? { 'Content-Type': 'application/json', 'Content-Length': payload.length }
        : undefined;
      let done = false;
      let timedOut = false;
      const t0 = performance.now();
      const finish = (val) => {
        if (done) return;
        done = true;
        resolve(val);
      };

      const req = http.request({
        hostname: '127.0.0.1',
        port,
        path: reqPath,
        method,
        agent: ensureAgent(),
        headers,
      }, (res) => {
        const statusCode = Number(res.statusCode) || 0;
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('error', (e) => {
          if (timedOut) return;
          recordSocketError(e);
          finish(null);
        });
        res.on('end', () => {
          if (timedOut) return;
          try {
            const raw = Buffer.concat(chunks).toString('utf8');
            const parsed = raw ? JSON.parse(raw) : null;
            const httpOk = statusCode >= 200 && statusCode < 300;
            const bodyOk = !(parsed && typeof parsed === 'object' && parsed.ok === false);
            if (httpOk && bodyOk) {
              clearErrorState({ markSuccess: true });
              recordPingMs(t0);
            }
            finish(parsed);
          } catch {
            finish(null);
          }
        });
      });

      req.setTimeout(timeoutMs, () => {
        if (done) return;
        timedOut = true;
        recordTimeoutError(reqPath, timeoutMs);
        try { req.destroy(); } catch {}
        finish(null);
      });
      req.on('error', (e) => {
        if (timedOut) return;
        recordSocketError(e);
        finish(null);
      });
      if (payload) req.write(payload);
      req.end();
    });
  }

  async function health(ms = 1500) {
    lastHealthAt = Date.now();
    const t0 = performance.now();
    const res = await requestJson('GET', '/kernel/health', null, ms);
    lastHealthAt = Date.now();
    if (res && res.ok) {
      clearErrorState({ markSuccess: true });
      recordPingMs(t0);
    }
    syncMetrics(res);
    if (ready && port && !stopping) {
      ensurePolling();
    }
    return res;
  }

  async function start(startupTimeoutMs = 5000) {
    if (ready && child) return true;
    if (startPromise) return startPromise;
    if (!computeAvailable()) return false;

    startPromise = new Promise((resolve) => {
      stopping = false;
      clearErrorState();
      resetMetrics();

      const args = ['--data-dir', String(dataDir), '--port', '0', '--watch-stdin'];
      if (soulRoot) args.push('--soul-root', String(soulRoot));
      const aurabotDataDir = resolveAurabotDataDir(dataDir);

      let spawned;
      try {
        spawned = spawnFn(binPath, args, {
          windowsHide: true,
          stdio: ['pipe', 'pipe', 'pipe'],
          env: {
            ...process.env,
            AURABOT_DATA_DIR: aurabotDataDir,
          },
        });
      } catch (e) {
        lastError = String((e && e.message) || e);
        log('[rust-kernel] 启动失败：' + lastError);
        startPromise = null;
        return resolve(false);
      }

      child = spawned;
      let resolved = false;
      let buf = '';

      const settle = (ok) => {
        if (resolved) return;
        resolved = true;
        clearTimeout(timer);
        if (!ok) {
          startPromise = null;
        }
        resolve(ok);
      };

      // Attach error handlers immediately after spawn to prevent uncaught ENOENT/EACCES/EPIPE.
      spawned.on('error', (e) => {
        lastError = String((e && e.message) || e);
        log('[rust-kernel] 进程错误：' + lastError);
        if (child === spawned) {
          stopPolling();
          ready = false;
          port = 0;
          pid = 0;
          child = null;
          lastHealthAt = 0;
          refreshInflight = null;
          resetMetrics();
        }
        settle(false);
      });
      spawned.stdin?.on('error', () => {});

      const timer = setTimeout(() => {
        if (resolved) return;
        lastError = 'startup timeout';
        log('[rust-kernel] 启动超时，清理残留子进程');
        if (child === spawned) {
          ready = false;
          port = 0;
          pid = 0;
          child = null;
          resetMetrics();
        }
        terminateChild(spawned);
        settle(false);
      }, startupTimeoutMs);
      timer.unref?.();

      spawned.stdout?.on('data', (chunk) => {
        if (resolved) return;
        buf += chunk.toString('utf8');
        let nl;
        while ((nl = buf.indexOf('\n')) >= 0) {
          const line = buf.slice(0, nl).trim();
          buf = buf.slice(nl + 1);
          if (!line) continue;
          try {
            const info = JSON.parse(line);
            if (info && info.ready && Number(info.port) > 0) {
              port = Number(info.port);
              pid = Number(info.pid || spawned.pid || 0);
              ready = true;
              ensureAgent();
              activeKernelClient = api;
              log('[rust-kernel] 已就绪 pid=' + pid + ' port=' + port);
              settle(true);
              return;
            }
          } catch {}
        }
      });

      spawned.stderr?.on('data', (d) => {
        const s = d.toString('utf8').trim();
        if (s) {
          lastError = s.slice(0, 240);
          if (!resolved) log('[rust-kernel] stderr: ' + lastError);
        }
      });

      spawned.on('exit', (code, signal) => {
        const wasReady = ready && child === spawned;
        if (child === spawned) {
          stopPolling();
          ready = false;
          port = 0;
          pid = 0;
          child = null;
          startPromise = null;
          lastHealthAt = 0;
          refreshInflight = null;
          if (activeKernelClient === api) activeKernelClient = null;
          resetMetrics();
        }
        if (!stopping && !resolved) {
          lastError = signal ? ('signal ' + signal) : ('exit ' + code);
          settle(false);
        } else if (!stopping && wasReady) {
          log('[rust-kernel] 意外退出 code=' + code + (signal ? ' signal=' + signal : ''));
        }
      });
    });

    const ok = await startPromise;
    if (ok) {
      await health(400).catch(() => null);
      if (ready && port && !stopping) {
        ensurePolling();
      }
    }
    return ok;
  }

  async function stop(timeoutMs = 1500) {
    stopping = true;
    stopPolling();
    const c = child;
    const wasReady = ready && port > 0;
    if (wasReady) {
      await requestJson('POST', '/kernel/shutdown', {}, Math.min(800, timeoutMs)).catch(() => null);
    }
    ready = false;
    port = 0;
    pid = 0;
    child = null;
    startPromise = null;
    lastHealthAt = 0;
    refreshInflight = null;
    if (activeKernelClient === api) activeKernelClient = null;
    resetMetrics();
    if (agent) {
      try { agent.destroy(); } catch {}
      agent = null;
    }
    if (c) {
      try { c.stdin?.end(); } catch {}
      if (c.exitCode === null && c.signalCode === null) {
        await new Promise((r) => {
          let done = false;
          const finish = () => {
            if (done) return;
            done = true;
            clearTimeout(softTimer);
            clearTimeout(hardTimer);
            r();
          };
          const softTimer = setTimeout(() => {
            try {
              if (c.exitCode === null && c.signalCode === null) c.kill();
            } catch {}
          }, Math.max(100, Math.floor(timeoutMs * 0.5)));
          const hardTimer = setTimeout(() => {
            try {
              if (c.exitCode === null && c.signalCode === null) c.kill('SIGKILL');
            } catch {}
            finish();
          }, Math.max(200, timeoutMs));
          softTimer.unref?.();
          hardTimer.unref?.();
          c.once('exit', finish);
        });
      }
    }
  }

  function buildStatusSnapshot() {
    return {
      available: computeAvailable(),
      ready,
      pid,
      port,
      rssMb: metrics.rssMb,
      built: metrics.built,
      building: metrics.building,
      sessions: metrics.sessions,
      rows: metrics.rows,
      binPath,
      lastError,
      lastErrorKind,
      lastSuccessAt,
      lastPingMs,
      lastTimeoutAt,
      timeoutCount,
    };
  }

  function status() {
    if (
      ready &&
      port > 0 &&
      !stopping &&
      (!metrics.built || metrics.building) &&
      !refreshInflight &&
      (Date.now() - lastHealthAt) >= statusRefreshGapMs
    ) {
      lastHealthAt = Date.now();
      refreshStatus(healthTimeoutMs).catch(() => null);
    }
    return buildStatusSnapshot();
  }

  async function refreshStatus(ms = 1500) {
    if (!ready || !port || stopping) return buildStatusSnapshot();
    if (refreshInflight) return refreshInflight;
    refreshInflight = (async () => {
      try {
        await health(ms).catch(() => null);
        return buildStatusSnapshot();
      } finally {
        refreshInflight = null;
      }
    })();
    return refreshInflight;
  }

  async function getOverview(optsOrFresh = false, timeoutMs = 4000) {
    let fresh = false;
    let ms = timeoutMs;
    if (typeof optsOrFresh === 'object' && optsOrFresh !== null) {
      fresh = Boolean(optsOrFresh.fresh);
      if (Number(optsOrFresh.timeoutMs) > 0) ms = Number(optsOrFresh.timeoutMs);
    } else {
      fresh = Boolean(optsOrFresh);
    }
    const res = await requestJson('GET', '/kernel/overview?fresh=' + (fresh ? '1' : '0'), null, ms);
    if (res && res.ok) {
      lastHealthAt = Date.now();
      syncMetrics(res);
      if (ready && port && !stopping) ensurePolling();
    }
    return res;
  }

  async function listSessions(optsOrFresh = false, timeoutMs = 3000) {
    const qs = new URLSearchParams();
    let ms = timeoutMs;
    if (typeof optsOrFresh === 'object' && optsOrFresh !== null) {
      qs.set('fresh', optsOrFresh.fresh ? '1' : '0');
      if (Number.isFinite(Number(optsOrFresh.limit))) {
        qs.set('limit', String(Math.max(0, Math.floor(Number(optsOrFresh.limit)))));
      }
      if (Number.isFinite(Number(optsOrFresh.offset))) {
        qs.set('offset', String(Math.max(0, Math.floor(Number(optsOrFresh.offset)))));
      }
      if (Number(optsOrFresh.timeoutMs) > 0) ms = Number(optsOrFresh.timeoutMs);
    } else {
      qs.set('fresh', optsOrFresh ? '1' : '0');
    }
    return requestJson('GET', '/kernel/sessions?' + qs.toString(), null, ms);
  }

  async function searchAll(queryOrOpts, limit = 100, timeoutMs = 3000) {
    let q = '';
    let lim = limit;
    let ms = timeoutMs;
    if (typeof queryOrOpts === 'object' && queryOrOpts !== null) {
      q = String(queryOrOpts.q || '');
      if (queryOrOpts.limit != null) lim = Number(queryOrOpts.limit) || 100;
      if (Number(queryOrOpts.timeoutMs) > 0) ms = Number(queryOrOpts.timeoutMs);
    } else {
      q = String(queryOrOpts || '');
    }
    const qs = new URLSearchParams({ q, limit: String(lim) });
    return requestJson('GET', '/kernel/search?' + qs.toString(), null, ms);
  }

  async function searchSession(sessionId, query, limit = 100, timeoutMs = 3000) {
    let sid = sessionId;
    let q = query;
    let lim = limit;
    let ms = timeoutMs;
    if (typeof sessionId === 'object' && sessionId !== null) {
      sid = sessionId.sessionId || sessionId.session || '';
      q = sessionId.q || sessionId.query || '';
      if (sessionId.limit != null) lim = Number(sessionId.limit) || 100;
      if (Number(sessionId.timeoutMs) > 0) ms = Number(sessionId.timeoutMs);
    }
    const qs = new URLSearchParams({ q: String(q || ''), limit: String(lim) });
    return requestJson(
      'GET',
      '/kernel/sessions/' + encodeURIComponent(String(sid || '')) + '/search?' + qs.toString(),
      null,
      ms,
    );
  }

  async function readRecentFrames(sessionId, optsOrLimit = 60, timeoutMs = 3000) {
    let limit = 60;
    let tail = true;
    let ms = timeoutMs;
    if (typeof optsOrLimit === 'object' && optsOrLimit !== null) {
      if (optsOrLimit.limit != null) limit = Number(optsOrLimit.limit) || 60;
      if (optsOrLimit.tail !== undefined) tail = optsOrLimit.tail;
      if (Number(optsOrLimit.timeoutMs) > 0) ms = Number(optsOrLimit.timeoutMs);
    } else if (optsOrLimit != null) {
      limit = Number(optsOrLimit) || 60;
    }
    const qs = new URLSearchParams({ limit: String(limit) });
    if (tail === false || tail === 0 || tail === '0') {
      qs.set('tail', '0');
    } else if (typeof tail === 'number' && tail > 0) {
      qs.set('tail', String(tail));
    } else {
      qs.set('tail', '1');
    }
    return requestJson(
      'GET',
      '/kernel/sessions/' + encodeURIComponent(String(sessionId || '')) + '/frames?' + qs.toString(),
      null,
      ms,
    );
  }

  async function diagnoseSession(sessionIdOrOpts, optsArg = {}, timeoutMs = 4000) {
    let sid = '';
    let kind = '';
    let limit = 30;
    let cached = false;
    let ms = timeoutMs;

    if (typeof sessionIdOrOpts === 'object' && sessionIdOrOpts !== null) {
      sid = String(sessionIdOrOpts.session || sessionIdOrOpts.sessionId || '');
      kind = String(sessionIdOrOpts.kind || '');
      if (sessionIdOrOpts.limit != null) limit = Number(sessionIdOrOpts.limit) || 30;
      cached = Boolean(sessionIdOrOpts.cached);
      if (Number(sessionIdOrOpts.timeoutMs) > 0) ms = Number(sessionIdOrOpts.timeoutMs);
      else if (typeof optsArg === 'number' && optsArg > 0) ms = optsArg;
    } else {
      sid = String(sessionIdOrOpts || '');
      const o = optsArg && typeof optsArg === 'object' ? optsArg : {};
      kind = String(o.kind || '');
      if (o.limit != null) limit = Number(o.limit) || 30;
      cached = Boolean(o.cached);
      if (Number(o.timeoutMs) > 0) ms = Number(o.timeoutMs);
    }

    const qs = new URLSearchParams({ limit: String(limit), cached: cached ? '1' : '0' });
    if (kind) qs.set('kind', kind);

    if (sid) {
      return requestJson(
        'GET',
        '/kernel/diagnose/' + encodeURIComponent(sid) + '?' + qs.toString(),
        null,
        ms,
      );
    }
    return requestJson('GET', '/kernel/diagnose?' + qs.toString(), null, ms);
  }

  function pushIndexRow(sessionId, row, timeoutMs = 1500) {
    if (!ready || !port) return Promise.resolve(null);
    return requestJson('POST', '/kernel/push', { sessionId, row }, timeoutMs).catch(() => null);
  }

  /**
   * 3FS-style batched frame open via POST /kernel/batch_open.
   * Strictly enforces <= 128 items and maxBytes cap; returns null when offline/unavailable.
   */
  async function batchOpenFrames(items, { maxBytes = BATCH_OPEN_DEFAULT_MAX_BYTES, timeoutMs = 4000 } = {}) {
    if (!ready || !port || !Array.isArray(items) || items.length === 0) {
      return null;
    }
    const clientTruncated = items.length > BATCH_OPEN_MAX_ITEMS;
    const cappedItems = items.slice(0, BATCH_OPEN_MAX_ITEMS);
    const normalized = [];
    for (const raw of cappedItems) {
      if (typeof raw === 'string') {
        const s = raw.trim();
        const mV4 = /^v4log:([A-Za-z0-9._~-]{1,256})#seq=(\d{1,12})(?::args\.[A-Za-z0-9_.-]{1,128})?$/.exec(s);
        if (mV4) {
          normalized.push({ session_id: mV4[1], seq: Number(mV4[2]) });
        } else {
          normalized.push({ ptr: s });
        }
      } else if (raw && typeof raw === 'object') {
        const sid = raw.sessionId ?? raw.session_id;
        const seq = Number(raw.seq);
        if (sid && Number.isInteger(seq) && seq >= 0) {
          normalized.push({ session_id: String(sid), seq });
        } else if (typeof raw.ptr === 'string' && raw.ptr.trim()) {
          normalized.push({ ptr: raw.ptr.trim() });
        }
      }
    }
    if (normalized.length === 0) return null;
    const rawMaxBytes = Number(maxBytes);
    const effMaxBytes = Number.isFinite(rawMaxBytes) && rawMaxBytes > 0
      ? Math.max(1, Math.min(BATCH_OPEN_HARD_MAX_BYTES, Math.floor(rawMaxBytes)))
      : BATCH_OPEN_DEFAULT_MAX_BYTES;
    const ms = Number(timeoutMs) > 0 ? Math.floor(Number(timeoutMs)) : 4000;
    const res = await requestJson('POST', '/kernel/batch_open', {
      items: normalized,
      max_bytes: effMaxBytes,
    }, ms);
    if (!res || typeof res !== 'object') return null;
    if (clientTruncated) {
      return {
        ...res,
        truncated: true,
        clientTruncated: true,
        requestedTotal: items.length,
        maxItems: BATCH_OPEN_MAX_ITEMS,
      };
    }
    return res;
  }

  function soulScan({ root, ttl = 5000 } = {}, ms = 3000) {
    const qs = new URLSearchParams({ ttl: String(ttl) });
    if (root) qs.set('root', String(root));
    return requestJson('GET', '/kernel/soul-scan?' + qs.toString(), null, ms);
  }

  function fsSweepStats({ dirs, maxFiles, extensions, maxTopRecent, recursive, maxDepth } = {}, ms = 3000) {
    if (!ready || !port || !Array.isArray(dirs) || dirs.length === 0) {
      return Promise.resolve(null);
    }
    const body = { dirs: dirs.map((d) => String(d)) };
    if (Number.isFinite(Number(maxFiles)) && Number(maxFiles) > 0) body.maxFiles = Math.floor(Number(maxFiles));
    if (Array.isArray(extensions) && extensions.length > 0) body.extensions = extensions.map((e) => String(e));
    if (Number.isFinite(Number(maxTopRecent)) && Number(maxTopRecent) > 0) body.maxTopRecent = Math.floor(Number(maxTopRecent));
    if (typeof recursive === 'boolean') body.recursive = recursive;
    if (Number.isFinite(Number(maxDepth)) && Number(maxDepth) >= 0) body.maxDepth = Math.floor(Number(maxDepth));
    return requestJson('POST', '/kernel/fs/sweep-stats', body, ms);
  }

  function aurabotStatus(ms = 2000) {
    if (!ready || !port) return Promise.resolve(null);
    return requestJson('GET', '/kernel/aurabot/status', null, ms);
  }

  function aurabotApi(method, subPath, body = null, ms = 4000) {
    if (!ready || !port) return Promise.resolve(null);
    const cleanSub = String(subPath || '').replace(/^\/+/, '');
    return requestJson(method, '/kernel/aurabot/api/' + cleanSub, body, ms);
  }

  function aurabotApiWithStatus(method, subPath, body = null, ms = 4000) {
    if (!ready || !port) {
      return Promise.resolve({ ok: false, statusCode: 0, body: null, error: 'Rust 微内核尚未就绪' });
    }
    const cleanSub = String(subPath || '').replace(/^\/+/, '');
    return requestJsonWithStatus(method, '/kernel/aurabot/api/' + cleanSub, body, ms);
  }

  function aurabotDraw(payload, ms = 130000) {
    if (!ready || !port) {
      return Promise.resolve({ ok: false, statusCode: 0, body: null, error: 'Rust 微内核尚未就绪' });
    }
    return requestJsonWithStatus('POST', '/kernel/aurabot/draw', payload && typeof payload === 'object' ? payload : {}, ms);
  }

  // Domain 5: Pure-Rust rolling-shard tool logs proxy
  function toolLogsPut(rec, ms = 4000) {
    if (!ready || !port || !rec || typeof rec !== 'object') return Promise.resolve(null);
    return requestJson('POST', '/kernel/tool-logs/put', rec, ms);
  }

  function toolLogsGet({ ptr, sessionId, callId } = {}, ms = 4000) {
    if (!ready || !port) return Promise.resolve(null);
    const qs = new URLSearchParams();
    if (ptr) qs.set('ptr', String(ptr));
    if (sessionId) qs.set('sessionId', String(sessionId));
    if (callId) qs.set('callId', String(callId));
    return requestJson('GET', '/kernel/tool-logs/get?' + qs.toString(), null, ms);
  }

  function toolLogsSlice(ptrOrOpts = {}, optsOrMs = 4000, msArg = 4000) {
    const isStr = typeof ptrOrOpts === 'string';
    const o = isStr ? { ptr: ptrOrOpts, ...(optsOrMs && typeof optsOrMs === 'object' ? optsOrMs : {}) } : (ptrOrOpts || {});
    const ms = isStr ? msArg : (typeof optsOrMs === 'number' ? optsOrMs : 4000);
    const { ptr, startLine = 1, limit = 100, maxBytes = 16384 } = o;
    if (!ready || !port || !ptr) return Promise.resolve(null);
    const qs = new URLSearchParams({
      ptr: String(ptr),
      startLine: String(Math.max(1, Math.floor(Number(startLine) || 1))),
      limit: String(Math.max(1, Math.floor(Number(limit) || 100))),
      maxBytes: String(Math.max(64, Math.floor(Number(maxBytes) || 16384))),
    });
    return requestJson('GET', '/kernel/tool-logs/slice?' + qs.toString(), null, ms);
  }

  function toolLogsGrep(ptrOrOpts = {}, optsOrMs = 4000, msArg = 4000) {
    const isStr = typeof ptrOrOpts === 'string';
    const o = isStr ? { ptr: ptrOrOpts, ...(optsOrMs && typeof optsOrMs === 'object' ? optsOrMs : {}) } : (ptrOrOpts || {});
    const ms = isStr ? msArg : (typeof optsOrMs === 'number' ? optsOrMs : 4000);
    const { ptr, pattern = '', contextLines = 2, maxHits = 50 } = o;
    if (!ready || !port || !ptr) return Promise.resolve(null);
    const qs = new URLSearchParams({
      ptr: String(ptr),
      pattern: String(pattern || ''),
      contextLines: String(Math.max(0, Math.floor(Number(contextLines) || 0))),
      maxHits: String(Math.max(1, Math.floor(Number(maxHits) || 50))),
    });
    return requestJson('GET', '/kernel/tool-logs/grep?' + qs.toString(), null, ms);
  }

  function toolLogsChildren(ptrOrOpts = {}, optsOrMs = 4000, msArg = 4000) {
    const isStr = typeof ptrOrOpts === 'string';
    const o = isStr ? { ptr: ptrOrOpts, ...(optsOrMs && typeof optsOrMs === 'object' ? optsOrMs : {}) } : (ptrOrOpts || {});
    const ms = isStr ? msArg : (typeof optsOrMs === 'number' ? optsOrMs : 4000);
    const { ptr, onlyFailed = false } = o;
    if (!ready || !port || !ptr) return Promise.resolve(null);
    const qs = new URLSearchParams({
      ptr: String(ptr),
      onlyFailed: onlyFailed ? 'true' : 'false',
    });
    return requestJson('GET', '/kernel/tool-logs/children?' + qs.toString(), null, ms);
  }

  function toolLogsSearch({ query = '', sessionId, toolName, onlyFailed = false, limit = 20 } = {}, ms = 5000) {
    if (!ready || !port) return Promise.resolve(null);
    const body = {
      query: String(query || ''),
      onlyFailed: Boolean(onlyFailed),
      limit: Math.max(1, Math.floor(Number(limit) || 20)),
    };
    if (sessionId) body.sessionId = String(sessionId);
    if (toolName) body.toolName = String(toolName);
    return requestJson('POST', '/kernel/tool-logs/search', body, ms);
  }

  function toolLogsQuota(policy = {}, ms = 5000) {
    if (!ready || !port) return Promise.resolve(null);
    return requestJson('POST', '/kernel/tool-logs/quota', policy || {}, ms);
  }

  function toolLogsStats(ms = 3000) {
    if (!ready || !port) return Promise.resolve(null);
    return requestJson('GET', '/kernel/tool-logs/stats', null, ms);
  }

  const api = {
    get binPath() { return binPath; },
    isAvailable: computeAvailable,
    isReady() { return ready; },
    status,
    refreshStatus,
    start,
    stop,
    health,

    // Canonical hardened proxy API
    getOverview,
    listSessions,
    searchAll,
    searchSession,
    readRecentFrames,
    batchOpenFrames,
    diagnoseSession,
    pushIndexRow,
    soulScan,
    fsSweepStats,
    aurabotStatus,
    aurabotApi,
    aurabotApiWithStatus,
    aurabotDraw,
    requestJsonWithStatus,
    toolLogsPut,
    toolLogsGet,
    toolLogsSlice,
    toolLogsGrep,
    toolLogsChildren,
    toolLogsSearch,
    toolLogsQuota,
    toolLogsStats,

    // Backwards-compatible aliases used by existing web/store callers
    overview: (fresh = false, ms = 4000) => getOverview(fresh, ms),
    sessions: (fresh = false, ms = 3000) => listSessions(fresh, ms),
    search: ({ q, session, limit = 100 } = {}, ms = 3000) => (
      session
        ? searchSession(session, q, limit, ms)
        : searchAll({ q, limit, timeoutMs: ms })
    ),
    recent: (sid, limit = 60, ms = 3000) => readRecentFrames(sid, { limit, tail: true, timeoutMs: ms }),
    diagnose: (params = {}, ms = 4000) => diagnoseSession(params, ms),
    pushRow: (sessionId, row) => pushIndexRow(sessionId, row, 1000),
    fsSweep: (params = {}, ms = 3000) => fsSweepStats(params, ms),
  };

  return api;
}
