// DSH Turbo Proxy & Native Peer Probe Client (src/native/dsh-turbo.mjs)
//
// Thin Node.js control client communicating over loopback HTTP with
// agent-soul-kernel v0.3.0+ endpoints:
//   - POST /kernel/dsh-proxy/start
//   - POST /kernel/dsh-proxy/stop
//   - GET  /kernel/dsh-proxy/status
//   - POST /kernel/dsh-proxy/purge
//   - POST /kernel/peer/probe
//   - GET  /kernel/peer/status

import http from 'node:http';

const DEFAULT_UPSTREAM_URL = 'http://127.0.0.1:3080';
const DEFAULT_SOUL_URL = 'http://127.0.0.1:7310';

export function requestKernelJson(port, method, reqPath, body = null, opts = {}) {
  const numPort = Number(port);
  if (!Number.isInteger(numPort) || numPort <= 0 || numPort > 65535) {
    return Promise.resolve({ ok: false, unavailable: true, httpStatus: 0, error: 'kernel port unavailable' });
  }
  const timeoutMs = Number(opts.timeoutMs) > 0 ? Number(opts.timeoutMs) : 4000;
  const agent = opts.agent;

  return new Promise((resolve) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = payload
      ? { 'Content-Type': 'application/json', 'Content-Length': payload.length }
      : undefined;

    let settled = false;
    const finish = (val) => {
      if (settled) return;
      settled = true;
      resolve(val);
    };

    const req = http.request({
      hostname: '127.0.0.1',
      port: numPort,
      path: reqPath,
      method,
      agent,
      headers,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('error', (err) => {
        finish({ ok: false, httpStatus: res.statusCode || 0, error: String((err && err.message) || err) });
      });
      res.on('end', () => {
        const raw = Buffer.concat(chunks).toString('utf8');
        const httpStatus = res.statusCode || 0;
        try {
          const parsed = raw ? JSON.parse(raw) : null;
          if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
            finish({ ...parsed, httpStatus });
          } else {
            finish({ ok: httpStatus >= 200 && httpStatus < 300, httpStatus, data: parsed });
          }
        } catch {
          finish({ ok: false, httpStatus, error: 'invalid json response', raw: raw.slice(0, 240) });
        }
      });
    });

    req.setTimeout(timeoutMs, () => {
      try { req.destroy(); } catch {}
      finish({ ok: false, httpStatus: 0, timeout: true, error: `kernel request timeout (${timeoutMs}ms)` });
    });
    req.on('error', (err) => {
      finish({ ok: false, httpStatus: 0, error: String((err && err.message) || err) });
    });

    if (payload) req.write(payload);
    req.end();
  });
}

export function createDshTurboController({ kernel = null, config = null, log = () => {}, kernelPort = 0 } = {}) {
  const logger = typeof log === 'function' ? log : () => {};
  const turboCfg = (config && (config.dshTurbo || config.turboProxy)) || {};

  const defaultListenPort = Number(turboCfg.listenPort ?? config?.dshProxyPort ?? 0) || 0;
  const defaultUpstreamUrl = String(turboCfg.upstreamUrl || config?.dshUpstream || DEFAULT_UPSTREAM_URL);
  const defaultSoulUrl = String(
    turboCfg.soulUrl
    || config?.soulUrl
    || (Number(config?.port) > 0 ? `http://127.0.0.1:${Number(config.port)}` : DEFAULT_SOUL_URL),
  );

  let agent = null;
  let lastProxyPort = 0;

  function ensureAgent() {
    if (!agent) {
      agent = new http.Agent({ keepAlive: true, maxSockets: 8 });
    }
    return agent;
  }

  function resolveKernelPort() {
    if (kernel && typeof kernel.status === 'function') {
      const st = kernel.status();
      if (st && st.ready && Number(st.port) > 0) {
        return Number(st.port);
      }
      return 0;
    }
    return Number(kernelPort) > 0 ? Number(kernelPort) : 0;
  }

  function isAvailable() {
    return resolveKernelPort() > 0;
  }

  async function callKernel(method, reqPath, body = null, timeoutMs = 4000) {
    const port = resolveKernelPort();
    if (!port) {
      return { ok: false, unavailable: true, httpStatus: 0, error: 'kernel not ready' };
    }
    return requestKernelJson(port, method, reqPath, body, { timeoutMs, agent: ensureAgent() });
  }

  async function startProxy(opts = {}, timeoutMs = 4000) {
    const listenPort = opts.listenPort !== undefined ? Number(opts.listenPort) : defaultListenPort;
    const upstreamUrl = opts.upstreamUrl !== undefined ? String(opts.upstreamUrl) : defaultUpstreamUrl;
    const soulUrl = opts.soulUrl !== undefined ? String(opts.soulUrl) : defaultSoulUrl;

    const res = await callKernel('POST', '/kernel/dsh-proxy/start', {
      listenPort: Number.isFinite(listenPort) ? listenPort : 0,
      upstreamUrl,
      soulUrl,
    }, timeoutMs);

    if (res && res.ok && Number(res.listenPort) > 0) {
      lastProxyPort = Number(res.listenPort);
      logger(`[dsh-turbo] listening on http://127.0.0.1:${lastProxyPort} -> ${res.upstreamUrl}`);
    } else if (res && res.error) {
      logger(`[dsh-turbo] start failed: ${res.error}`);
    }
    return res;
  }

  async function stopProxy(timeoutMs = 3000) {
    const res = await callKernel('POST', '/kernel/dsh-proxy/stop', {}, timeoutMs);
    if (res && res.ok) {
      lastProxyPort = 0;
      logger('[dsh-turbo] stopped');
    }
    return res;
  }

  async function getProxyStatus(timeoutMs = 2000) {
    const res = await callKernel('GET', '/kernel/dsh-proxy/status', null, timeoutMs);
    if (res && res.ok) {
      lastProxyPort = res.running ? Number(res.listenPort || 0) : 0;
    }
    return res;
  }

  async function purgeCache(timeoutMs = 2000) {
    return callKernel('POST', '/kernel/dsh-proxy/purge', {}, timeoutMs);
  }

  async function probePeer(targetOrOpts, optsOrTimeout = {}) {
    let id;
    let url = '';
    let probeTimeoutMs;
    let reqTimeoutMs = 4000;

    if (typeof targetOrOpts === 'string') {
      url = targetOrOpts;
      if (typeof optsOrTimeout === 'number') {
        probeTimeoutMs = optsOrTimeout;
      } else if (optsOrTimeout && typeof optsOrTimeout === 'object') {
        id = optsOrTimeout.id;
        probeTimeoutMs = optsOrTimeout.timeoutMs;
      }
    } else if (targetOrOpts && typeof targetOrOpts === 'object') {
      id = targetOrOpts.id;
      url = String(targetOrOpts.url || '');
      probeTimeoutMs = targetOrOpts.timeoutMs;
      if (typeof optsOrTimeout === 'number' && optsOrTimeout > 0) {
        reqTimeoutMs = optsOrTimeout;
      }
    }

    const payload = { url };
    if (id !== undefined && id !== null && String(id).trim()) {
      payload.id = String(id).trim();
    }
    if (Number(probeTimeoutMs) > 0) {
      payload.timeoutMs = Math.floor(Number(probeTimeoutMs));
      reqTimeoutMs = Math.max(reqTimeoutMs, payload.timeoutMs + 1200);
    }

    return callKernel('POST', '/kernel/peer/probe', payload, reqTimeoutMs);
  }

  async function getPeerStatus(timeoutMs = 2000) {
    return callKernel('GET', '/kernel/peer/status', null, timeoutMs);
  }

  async function getTurboHealth(proxyPort = 0, timeoutMs = 1500) {
    let targetPort = Number(proxyPort) || lastProxyPort;
    if (!targetPort) {
      const st = await getProxyStatus(timeoutMs);
      if (st && st.ok && st.running && Number(st.listenPort) > 0) {
        targetPort = Number(st.listenPort);
      }
    }
    if (!targetPort) {
      return { ok: false, unavailable: true, httpStatus: 0, error: 'dsh turbo proxy not running' };
    }
    return requestKernelJson(targetPort, 'GET', '/__turbo/health', null, { timeoutMs, agent: ensureAgent() });
  }

  function dispose() {
    lastProxyPort = 0;
    if (agent) {
      try { agent.destroy(); } catch {}
      agent = null;
    }
  }

  return {
    isAvailable,
    startProxy,
    stopProxy,
    getProxyStatus,
    purgeCache,
    probePeer,
    getPeerStatus,
    getTurboHealth,
    dispose,

    // Short aliases matching kernel endpoint verbs
    start: startProxy,
    stop: stopProxy,
    status: getProxyStatus,
    purge: purgeCache,
    peerProbe: probePeer,
    peerStatus: getPeerStatus,
    close: dispose,
  };
}
