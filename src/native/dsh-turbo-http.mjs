// AgentSoul v4 Rust DSH 极速代理与原生探针 HTTP 控制面
//
// 路由清单：
//   GET  /api/dsh-turbo/status       获取 Rust DSH 极速代理实时状态（缓存命中率 / WS 隧道 / 监听端口）
//   POST /api/dsh-turbo/start        启动 Rust 反向代理监听（仅允许回环上游地址）
//   POST /api/dsh-turbo/stop         停止 Rust 反向代理
//   POST /api/dsh-turbo/purge        清空 64MB 静态资源 LRU 缓存
//   POST /api/dsh-turbo/peer-probe   调用 Rust Tokio 原生回环对端探针
//   GET  /api/dsh-turbo/peer-status  查看 Rust 原生探针汇总状态

const MAX_BODY_BYTES = 256 * 1024;
const LOOPBACK_URL_RE = /^http:\/\/(?:127\.0\.0\.1|localhost)(?::\d{1,5})?(?:\/[^\s]*)?$/i;

function sendJson(res, code, obj) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      const buf = Buffer.isBuffer(c) ? c : Buffer.from(String(c));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        reject(new Error('请求体过大'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) return resolve(parsed);
        reject(new Error('请求体必须是 JSON 对象'));
      } catch {
        reject(new Error('JSON 解析失败'));
      }
    });
    req.on('error', reject);
  });
}

export function isDshTurboPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/dsh-turbo' || p.startsWith('/api/dsh-turbo/');
}

export async function handleDshTurboApi(req, res, pathname, { dshTurbo = null, kernel = null, config = null } = {}) {
  const p = String(pathname || '');
  if (!isDshTurboPath(p)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const kernelReady = Boolean(dshTurbo && typeof dshTurbo.isAvailable === 'function' && dshTurbo.isAvailable());

  try {
    if (p === '/api/dsh-turbo' || p === '/api/dsh-turbo/status') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      if (!dshTurbo || !kernelReady) {
        const cfg = (config && config.dshTurbo) || {};
        sendJson(res, 200, {
          ok: true,
          running: false,
          kernelReady: false,
          listenPort: Number(cfg.listenPort) || 3081,
          upstreamPort: Number(cfg.upstreamPort) || 3080,
          upstreamUrl: `http://127.0.0.1:${Number(cfg.upstreamPort) || 3080}`,
          note: 'Rust 原生内核未就绪或已禁用',
        });
        return true;
      }
      const st = await dshTurbo.getProxyStatus(2500);
      sendJson(res, 200, {
        ...st,
        kernelReady: true,
        proxyUrl: st && st.running && st.listenPort ? `http://127.0.0.1:${st.listenPort}` : null,
      });
      return true;
    }

    if (p === '/api/dsh-turbo/peer-status') {
      if (method !== 'GET' && method !== 'HEAD') {
        sendJson(res, 405, { ok: false, error: '只支持 GET' });
        return true;
      }
      if (!dshTurbo || !kernelReady) {
        sendJson(res, 200, { ok: true, kernelReady: false, peers: [] });
        return true;
      }
      const st = await dshTurbo.getPeerStatus(2500);
      sendJson(res, 200, { ...st, kernelReady: true });
      return true;
    }

    if (p === '/api/dsh-turbo/start') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!dshTurbo || !kernelReady) {
        sendJson(res, 503, { ok: false, kernelReady: false, error: 'Rust 原生内核未就绪，无法启动极速代理' });
        return true;
      }
      const body = await readJsonBody(req);
      const listenPort = body.listenPort !== undefined ? Number(body.listenPort) : Number((config && config.dshTurbo && config.dshTurbo.listenPort) || 3081);
      const upstreamPort = Number(body.upstreamPort) || Number((config && config.dshTurbo && config.dshTurbo.upstreamPort) || 3080);
      const upstreamUrl = body.upstreamUrl ? String(body.upstreamUrl).trim() : `http://127.0.0.1:${upstreamPort}`;
      if (!LOOPBACK_URL_RE.test(upstreamUrl)) {
        sendJson(res, 400, { ok: false, error: '安全限制：upstreamUrl 仅允许本机回环 http://127.0.0.1 或 http://localhost' });
        return true;
      }
      const soulUrl = body.soulUrl ? String(body.soulUrl).trim() : `http://127.0.0.1:${Number((config && config.port) || 7310)}`;
      const r = await dshTurbo.startProxy({ listenPort, upstreamUrl, soulUrl }, 4000);
      sendJson(res, r && r.ok ? 200 : 400, { ...r, kernelReady: true });
      return true;
    }

    if (p === '/api/dsh-turbo/stop') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!dshTurbo || !kernelReady) {
        sendJson(res, 200, { ok: true, stopped: true, kernelReady: false });
        return true;
      }
      const r = await dshTurbo.stopProxy(3000);
      sendJson(res, r && r.ok ? 200 : 400, { ...r, kernelReady: true });
      return true;
    }

    if (p === '/api/dsh-turbo/purge') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!dshTurbo || !kernelReady) {
        sendJson(res, 503, { ok: false, kernelReady: false, error: 'Rust 原生内核未就绪' });
        return true;
      }
      const r = await dshTurbo.purgeCache(2500);
      sendJson(res, r && r.ok ? 200 : 400, { ...r, kernelReady: true });
      return true;
    }

    if (p === '/api/dsh-turbo/peer-probe') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '只支持 POST' });
        return true;
      }
      if (!dshTurbo || !kernelReady) {
        sendJson(res, 503, { ok: false, kernelReady: false, error: 'Rust 原生内核未就绪' });
        return true;
      }
      const body = await readJsonBody(req);
      const url = String(body.url || '').trim();
      if (!LOOPBACK_URL_RE.test(url)) {
        sendJson(res, 400, { ok: false, error: '安全限制：peer-probe 仅允许本机回环 URL' });
        return true;
      }
      const r = await dshTurbo.probePeer({
        id: body.id || 'dsh',
        url,
        timeoutMs: Number(body.timeoutMs) || 2000,
      });
      const peer = (r && r.peer && typeof r.peer === 'object') ? r.peer : null;
      sendJson(res, r && r.ok !== false ? 200 : 502, {
        ...r,
        ...(peer ? {
          online: peer.online,
          statusCode: peer.statusCode,
          latencyMs: peer.latencyMs,
          circuitOpen: peer.circuitOpen,
          consecutiveFailures: peer.consecutiveFailures,
        } : {}),
        kernelReady: true,
      });
      return true;
    }

    sendJson(res, 404, { ok: false, error: '未知 DSH Turbo 路由: ' + p });
    return true;
  } catch (e) {
    sendJson(res, 400, { ok: false, error: String((e && e.message) || e).slice(0, 300) });
    return true;
  }
}
