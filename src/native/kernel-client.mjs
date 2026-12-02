// Native Rust Kernel Client (src/native/kernel-client.mjs)
//
// ★ 职责：
//   1. 按优先级寻找并拉起 agent-soul-kernel.exe（127.0.0.1 ephemeral port，stdin 跟随退出）；
//   2. 用 Keep-Alive HTTP pool 为 /api/overview、/api/organs、/api/diagnose、/api/search、
//      /api/sessions、书房扫描 提供亚毫秒~十毫秒级原生读路径，不再让 174MB _index.cache
//      或 347MB store.load(frames.jsonl) 阻塞 Node 事件循环、撑爆 V8 堆；
//   3. 二进制缺失或未就绪时，调用方透明回退到 JS 逻辑，保证开发/测试零破坏。

import fs from 'node:fs';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';

export function findKernelBinary(opts = {}) {
  const roots = [
    opts.appRoot,
    opts.root,
    process.cwd(),
  ].filter((x) => typeof x === 'string' && x.trim());

  const cands = [];
  if (process.env.AGENT_SOUL_KERNEL_BIN) cands.push(process.env.AGENT_SOUL_KERNEL_BIN);
  for (const r of roots) {
    cands.push(
      path.join(r, 'bin', 'agent-soul-kernel.exe'),
      path.join(r, 'agent-soul-kernel.exe'),
      path.join(r, 'native', 'agent-soul-kernel', 'target', 'x86_64-pc-windows-gnu', 'release', 'agent-soul-kernel.exe'),
      path.join(r, 'native', 'agent-soul-kernel', 'target', 'release', 'agent-soul-kernel.exe'),
    );
  }
  for (const c of cands) {
    try { if (c && fs.statSync(c).isFile()) return c; } catch {}
  }
  return null;
}

export function createKernelClient(opts = {}) {
  const binPath = opts.binPath === null ? null : (opts.binPath || findKernelBinary(opts));
  const dataDir = opts.dataDir || 'data';
  const soulRoot = opts.soulRoot || '';
  const log = typeof opts.log === 'function' ? opts.log : () => {};

  let child = null;
  let port = 0;
  let pid = 0;
  let ready = false;
  let stopping = false;
  let startPromise = null;
  let lastError = null;
  const agent = new http.Agent({ keepAlive: true, maxSockets: 8 });

  function requestJson(method, reqPath, body = null, timeoutMs = 4000) {
    if (!ready || !port) return Promise.resolve(null);
    return new Promise((resolve) => {
      const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
      const headers = payload
        ? { 'Content-Type': 'application/json', 'Content-Length': payload.length }
        : undefined;
      const req = http.request({
        hostname: '127.0.0.1',
        port,
        path: reqPath,
        method,
        agent,
        headers,
      }, (res) => {
        const chunks = [];
        res.on('data', (c) => chunks.push(c));
        res.on('end', () => {
          try {
            const raw = Buffer.concat(chunks).toString('utf8');
            resolve(raw ? JSON.parse(raw) : null);
          } catch {
            resolve(null);
          }
        });
      });
      req.setTimeout(timeoutMs, () => {
        try { req.destroy(); } catch {}
        resolve(null);
      });
      req.on('error', (e) => {
        lastError = String((e && e.message) || e);
        resolve(null);
      });
      if (payload) req.write(payload);
      req.end();
    });
  }

  async function start(startupTimeoutMs = 5000) {
    if (ready && child) return true;
    if (startPromise) return startPromise;
    if (!binPath || process.env.AGENT_SOUL_NO_KERNEL === '1') return false;

    startPromise = new Promise((resolve) => {
      stopping = false;
      const args = ['--data-dir', String(dataDir), '--port', '0'];
      if (soulRoot) args.push('--soul-root', String(soulRoot));
      try {
        child = spawn(binPath, args, {
          windowsHide: true,
          stdio: ['pipe', 'pipe', 'pipe'],
        });
      } catch (e) {
        lastError = String((e && e.message) || e);
        log('[rust-kernel] 启动失败：' + lastError);
        startPromise = null;
        return resolve(false);
      }

      let resolved = false;
      let buf = '';
      const timer = setTimeout(() => {
        if (resolved) return;
        resolved = true;
        lastError = 'startup timeout';
        startPromise = null;
        resolve(false);
      }, startupTimeoutMs);
      timer.unref?.();

      child.stdout.on('data', (chunk) => {
        if (resolved) return;
        buf += chunk.toString('utf8');
        const nl = buf.indexOf('\n');
        if (nl < 0) return;
        const line = buf.slice(0, nl).trim();
        try {
          const info = JSON.parse(line);
          if (info && info.ready && Number(info.port) > 0) {
            port = Number(info.port);
            pid = Number(info.pid || child.pid || 0);
            ready = true;
            resolved = true;
            clearTimeout(timer);
            log('[rust-kernel] 已就绪 pid=' + pid + ' port=' + port);
            resolve(true);
          }
        } catch {}
      });

      child.stderr.on('data', (d) => {
        const s = d.toString('utf8').trim();
        if (s) {
          lastError = s.slice(0, 240);
          if (!resolved) log('[rust-kernel] stderr: ' + lastError);
        }
      });

      child.on('exit', (code) => {
        const wasReady = ready;
        ready = false;
        port = 0;
        child = null;
        startPromise = null;
        if (!stopping && !resolved) {
          resolved = true;
          clearTimeout(timer);
          lastError = 'exit ' + code;
          resolve(false);
        } else if (!stopping && wasReady) {
          log('[rust-kernel] 意外退出 code=' + code);
        }
      });
    });

    return startPromise;
  }

  async function stop() {
    stopping = true;
    const c = child;
    if (ready && port) {
      await requestJson('POST', '/kernel/shutdown', {}, 800).catch(() => null);
    }
    ready = false;
    port = 0;
    try { agent.destroy(); } catch {}
    if (c) {
      try { c.stdin.end(); } catch {}
      await new Promise((r) => {
        let done = false;
        const t = setTimeout(() => { if (!done) { done = true; try { c.kill('SIGKILL'); } catch {} r(); } }, 800);
        t.unref?.();
        c.once('exit', () => { if (!done) { done = true; clearTimeout(t); r(); } });
      });
    }
    child = null;
  }

  return {
    get binPath() { return binPath; },
    isAvailable() { return Boolean(binPath && process.env.AGENT_SOUL_NO_KERNEL !== '1'); },
    isReady() { return ready; },
    status() { return { available: Boolean(binPath), ready, port, pid, binPath, lastError }; },
    start,
    stop,
    health: (ms = 1500) => requestJson('GET', '/kernel/health', null, ms),
    overview: (fresh = false, ms = 4000) => requestJson('GET', '/kernel/overview?fresh=' + (fresh ? '1' : '0'), null, ms),
    search: ({ q, session, limit = 100 }, ms = 3000) => {
      const qs = new URLSearchParams({ q: String(q || ''), limit: String(limit) });
      if (session) qs.set('session', String(session));
      return requestJson('GET', '/kernel/search?' + qs.toString(), null, ms);
    },
    diagnose: ({ session, kind, limit = 30, cached = false }, ms = 4000) => {
      const qs = new URLSearchParams({ limit: String(limit), cached: cached ? '1' : '0' });
      if (session) qs.set('session', String(session));
      if (kind) qs.set('kind', String(kind));
      return requestJson('GET', '/kernel/diagnose?' + qs.toString(), null, ms);
    },
    sessions: (fresh = false, ms = 3000) => requestJson('GET', '/kernel/sessions?fresh=' + (fresh ? '1' : '0'), null, ms),
    recent: (sid, limit = 60, ms = 3000) => requestJson('GET', '/kernel/sessions/' + encodeURIComponent(String(sid)) + '/recent?limit=' + limit, null, ms),
    soulScan: ({ root, ttl = 5000 } = {}, ms = 3000) => {
      const qs = new URLSearchParams({ ttl: String(ttl) });
      if (root) qs.set('root', String(root));
      return requestJson('GET', '/kernel/soul-scan?' + qs.toString(), null, ms);
    },
    pushRow: (sessionId, row) => {
      if (!ready || !port) return;
      requestJson('POST', '/kernel/push', { sessionId, row }, 800).catch(() => null);
    },
  };
}
