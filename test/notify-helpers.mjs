// 提示音测试共用的小工具：假的合成引擎 / 密钥库、HTTP 请求、SSE 客户端。
// ★ 不连任何外部服务：接口合成一律打本地 mock，本机 SAPI 用假的（真跑 SAPI 的用例单独判跳过）。

import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { encodePcm16Wav } from '../src/notify/wav.mjs';

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export function tmpDir(tag) {
  return fs.mkdtempSync(path.join(os.tmpdir(), 'as-notify-' + tag + '-'));
}

export function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

/** 一小段正弦波 WAV（16 kHz、16-bit、单声道）。 */
export function toneWav({ ms = 300, freq = 440, sampleRate = 16000, amp = 0.3 } = {}) {
  const n = Math.round(sampleRate * ms / 1000);
  const s = new Float32Array(n);
  for (let i = 0; i < n; i++) s[i] = amp * Math.sin(2 * Math.PI * freq * i / sampleRate);
  return encodePcm16Wav(s, { sampleRate, channels: 1 });
}

/** 假的本机合成：记录每次调用；可设为不可用 / 失败 / 慢。 */
export function fakeLocalTts({ available = true, fail = null, delayMs = 0, ms = 300 } = {}) {
  const calls = [];
  return {
    calls,
    available: () => available,
    async synth({ text, voice, rate }) {
      calls.push({ text, voice, rate });
      if (delayMs) await sleep(delayMs);
      if (fail) { const e = new Error(fail); e.code = 'TTS_FAILED'; throw e; }
      return toneWav({ ms });
    },
    async voices() {
      return available
        ? { available: true, local: [{ name: 'Fake Huihui', culture: 'zh-CN', gender: 'Female' }] }
        : { available: false, local: [], error: '本机语音合成只支持 Windows' };
    },
  };
}

/** 假的密钥库：只在内存里。 */
export function fakeKeyStore(initial = '') {
  let v = initial;
  return {
    get value() { return v; },
    has: () => Boolean(v),
    source: () => (v ? 'dpapi' : 'none'),
    backend: () => 'fake',
    get: async () => v,
    set: async (x) => { v = String(x); },
    clear: async () => { v = ''; },
  };
}

/** 发一个 HTTP 请求，收完整个响应。 */
export function request(port, method, p, { body, headers = {}, host } = {}) {
  return new Promise((resolve, reject) => {
    const data = body === undefined ? null : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body));
    const h = { ...headers };
    if (data) { h['Content-Type'] = h['Content-Type'] || 'application/json'; h['Content-Length'] = data.length; }
    if (host) h.Host = host;
    const req = http.request({ host: '127.0.0.1', port, method, path: p, headers: h }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const buf = Buffer.concat(chunks);
        const text = buf.toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { json = null; }
        resolve({ status: res.statusCode, headers: res.headers, buf, text, json });
      });
    });
    req.on('error', reject);
    if (data) req.write(data);
    req.end();
  });
}

/** 打开一个 SSE 连接，边收边解析：events（data 行的 JSON）与 comments（: 开头的注释行）。 */
export function openSse(port, p, { headers = {} } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.get({ host: '127.0.0.1', port, path: p, headers }, (res) => {
      const st = { status: res.statusCode, headers: res.headers, events: [], comments: [], raw: '' };
      const waiters = [];
      let buf = '';
      const check = () => {
        for (const w of [...waiters]) if (w.pred(st)) { waiters.splice(waiters.indexOf(w), 1); w.done(); }
      };
      res.setEncoding('utf8');
      res.on('data', (d) => {
        st.raw += d;
        buf += d;
        let i;
        while ((i = buf.indexOf('\n\n')) >= 0) {
          const block = buf.slice(0, i);
          buf = buf.slice(i + 2);
          for (const line of block.split('\n')) {
            if (line.startsWith(':')) st.comments.push(line.slice(1).trim());
            else if (line.startsWith('data:')) { try { st.events.push(JSON.parse(line.slice(5).trim())); } catch { /* ignore */ } }
          }
        }
        check();
      });
      st.waitFor = (pred, ms = 3000) => new Promise((ok, no) => {
        if (pred(st)) { ok(st); return; }
        const w = { pred, done: () => { clearTimeout(t); ok(st); } };
        const t = setTimeout(() => { const k = waiters.indexOf(w); if (k >= 0) waiters.splice(k, 1); no(new Error('等 SSE 超时：' + st.raw.slice(-300))); }, ms);
        waiters.push(w);
      });
      st.close = () => { try { req.destroy(); } catch { /* ignore */ } };
      resolve(st);
    });
    req.on('error', reject);
  });
}

/** 只挂提示音路由的小服务器认的令牌（模仿 server.mjs 传进来的 auth.ok）。 */
export const NOTIFY_TEST_TOKEN = 'notify-test-token-0123456789';
export const NATIVE_HEADERS = Object.freeze({ 'X-Soul-Token': NOTIFY_TEST_TOKEN });

/** 起一个只挂提示音路由的小服务器（不经过内核的鉴权层，专测提示音自己的行为）。 */
export async function startNotifyOnlyServer(service) {
  const { handleNotifyHttp } = await import('../src/notify/http.mjs');
  const server = http.createServer((req, res) => {
    handleNotifyHttp(req, res, new URL(req.url, 'http://127.0.0.1'), {
      service,
      tokenOk: () => req.headers['x-soul-token'] === NOTIFY_TEST_TOKEN,
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  return {
    server,
    port: server.address().port,
    close: () => new Promise((r) => { server.closeAllConnections?.(); server.close(() => r()); }),
  };
}
