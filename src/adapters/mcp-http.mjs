#!/usr/bin/env node
// MCP over HTTP —— 第二条腿
//
// ★ 为什么还要一个 HTTP 传输：
//   stdio 那条要求宿主能 spawn 子进程。有些宿主（网页版、远程、沙箱）不能，
//   它们只认 HTTP。判据是「换一个宿主，改动量应该是填一个地址」。
//
// ★ 这条腿也是「不依赖任何宿主」的硬证据：
//   它可以用 curl 直接调 —— 没有 Node 客户端、没有 SDK、没有任何我的代码在中间。
//
// 启动：node src/adapters/mcp-http.mjs   或   node src/index.mjs --mcp-http
// 端点：POST http://127.0.0.1:<port>/mcp   （body = JSON-RPC，一次一条）
//       GET  http://127.0.0.1:<port>/mcp   （返回服务信息）

import http from 'node:http';
import nodePath from 'node:path';
import { fileURLToPath } from 'node:url';
import { TOOLS, getAllTools, callTool, SERVER_INFO, closeStore, closeEchoReaders, setStoreMode } from './mcp-tools.mjs';
import { readonlyEnabled, classifyMcpCall, rejection, MANIFEST_ID } from '../security/write-manifest.mjs';

export function createMcpHttpHandler({ path = '/mcp' } = {}) {
  return async function handler(req, res) {
    const url = (req.url || '').split('?')[0];
    if (url !== path) return false;

    if (req.method === 'GET') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        server: SERVER_INFO.name,
        version: SERVER_INFO.version,
        transport: 'http',
        tools: getAllTools().map(t => t.name),
        // ★ 2026-11-10（G2a）：把**姿态**摆出来，别让人靠试才知道能不能写。
        readonly: readonlyEnabled(),
        writeManifest: MANIFEST_ID,
        writePolicy: readonlyEnabled() ? 'write-actions-rejected（reason=UNAVAILABLE, code=SOUL_READONLY）' : 'open',
        usage: 'POST 这个路径，body 是一条 JSON-RPC（initialize / tools/list / tools/call）',
      }));
      return true;
    }

    if (req.method !== 'POST') {
      res.writeHead(405, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ jsonrpc: '2.0', id: null, error: { code: -32600, message: '只支持 POST' } }));
      return true;
    }

    let body = '';
    for await (const chunk of req) body += chunk;

    let msg;
    try { msg = JSON.parse(body); }
    catch {
      res.writeHead(400, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'JSON 解析失败' } }));
      return true;
    }

    const out = await handleRpc(msg);
    res.writeHead(out ? 200 : 202, { 'Content-Type': 'application/json' });
    res.end(out ? JSON.stringify(out) : '');
    return true;
  };
}

export async function handleRpc(msg) {
  const { id, method, params } = msg || {};

  if (method === 'initialize') {
    return { jsonrpc: '2.0', id, result: {
      protocolVersion: (params && params.protocolVersion) || '2024-11-05',
      capabilities: { tools: {} },
      serverInfo: SERVER_INFO,
    } };
  }
  if (method === 'notifications/initialized' || method === 'initialized') return null;
  if (method === 'ping') return { jsonrpc: '2.0', id, result: {} };

  if (method === 'tools/list') {
    return { jsonrpc: '2.0', id, result: { tools: getAllTools().map(t => ({
      name: t.name, description: t.description, inputSchema: t.inputSchema,
    })) } };
  }

  if (method === 'tools/call') {
    const name = params && params.name;
    const args = (params && params.arguments) || {};

    // ★★ 2026-11-10（G2a）：**逐调用**问 manifest —— 这条腿原先直接 callTool，一条判据都没有。
    //   三件事按这个顺序，顺序本身是判据：
    //   ① 显式只读模式命中写 action → 回 rejected（服务在线，reason=UNAVAILABLE）；
    //      ★ 不抛异常、不回 500、不静默成功 —— 三种都会让上游误判成别的东西。
    //   ② 读 action → 先把 store 压成 'ro'（结构上挡住 create/append/closeAll/saveIndexCache），
    //      再做 I/O。**先压模式再读**是关键：反过来的话第一次读就已经把写句柄建出来了。
    //   ③ 其余（非只读模式）→ 原样 callTool，生产默认行为不变。
    // ★ 先分「根本没有这个工具」和「有这个工具但不许写」—— 与 stdio 腿同一条规矩：
    //   打错一个名字却拿到「只读拒绝」，人会去查只读模式而不是查拼写。
    if (!getAllTools().some((t) => t.name === name)) {
      return { jsonrpc: '2.0', id, error: { code: -32601, message: '没有这个工具: ' + name } };
    }

    if (readonlyEnabled()) {
      const c = classifyMcpCall(name, args);
      if (c.verdict !== 'read') {
        return { jsonrpc: '2.0', id, result: {
          isError: true,
          content: [{ type: 'text', text: JSON.stringify(rejection('mcp', c, { transport: 'http' }), null, 2) }],
        } };
      }
      try { setStoreMode('ro'); } catch { /* 模式设不上也不放行写：下面还有 store 的写方法挡着 */ }
    }

    try {
      const text = await callTool(name, args);
      return { jsonrpc: '2.0', id, result: { content: [{ type: 'text', text }] } };
    } catch (e) {
      const code = e && e.code === 'NO_TOOL' ? -32601 : -32603;
      return { jsonrpc: '2.0', id, error: { code, message: String((e && e.message) || e) } };
    }
  }

  if (id === undefined) return null;
  return { jsonrpc: '2.0', id, error: { code: -32601, message: '不认识的方法: ' + method } };
}

// 独立启动
// ★ 2026-12-02 复核补（PR #37 M3，保持完整全工具暴露，不引入 mode=memory 过滤）：
//   1. 独立监听（默认 7311）没有令牌，必须校验 Host 与 Origin 防止浏览器 DNS 重绑定/简单请求绕过；
//      优先加载 ../web/host-guard.mjs（与 core 共享同一白名单实现），若该模块尚未就绪则用内置回环兜底。
//   2. 入口路径判断改用 fileURLToPath(import.meta.url) + path.resolve，修复含空格/中文路径不启动问题。
async function loadHostGuard() {
  try {
    const mod = await import('../web/host-guard.mjs');
    if (mod && typeof mod.hostAllowed === 'function' && typeof mod.originAllowed === 'function') {
      return mod;
    }
  } catch { /* fallback below */ }
  const isLoopback = (h) => h === 'localhost' || h === '::1' || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(h) || h === '::ffff:127.0.0.1';
  const parseHost = (val) => {
    const v = String(val || '').trim();
    if (!v || /[\s/\\@?#]/.test(v)) return null;
    let host, port = null;
    if (v.startsWith('[')) {
      const end = v.indexOf(']');
      if (end < 0) return null;
      host = v.slice(1, end);
      const rest = v.slice(end + 1);
      if (rest) { if (!/^:\d{1,5}$/.test(rest)) return null; port = Number(rest.slice(1)); }
    } else {
      const parts = v.split(':');
      if (parts.length > 2) return null;
      host = parts[0];
      if (parts.length === 2) { if (!/^\d{1,5}$/.test(parts[1])) return null; port = Number(parts[1]); }
    }
    host = host.toLowerCase().replace(/%.*$/, '').replace(/\.$/, '');
    if (!host || (port !== null && (port < 1 || port > 65535))) return null;
    return { host, port };
  };
  const hostAllowed = (hostHeader, { port } = {}) => {
    if (hostHeader === undefined || hostHeader === null || hostHeader === '') return true;
    const h = parseHost(Array.isArray(hostHeader) ? hostHeader[0] : hostHeader);
    if (!h) return false;
    if ((h.port === null ? 80 : h.port) !== Number(port)) return false;
    return isLoopback(h.host);
  };
  const originAllowed = (origin, opts) => {
    if (origin === undefined || origin === null || origin === '') return true;
    let u;
    try { u = new URL(String(Array.isArray(origin) ? origin[0] : origin)); } catch { return false; }
    if (u.protocol !== 'http:' && u.protocol !== 'https:') return false;
    return hostAllowed(u.host, opts);
  };
  const rejectHost = (res) => {
    const body = JSON.stringify({ ok: false, error: 'HOST_NOT_ALLOWED', hint: '只接受用本机地址访问（防 DNS 重绑定）。' });
    try {
      res.writeHead(421, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Connection': 'close' });
      res.end(body);
    } catch {}
    return true;
  };
  return { hostAllowed, originAllowed, rejectHost };
}

const isDirectRun = (() => {
  if (!process.argv[1]) return false;
  try {
    const norm = (p) => { const r = nodePath.resolve(p); return process.platform === 'win32' ? r.toLowerCase() : r; };
    return norm(process.argv[1]) === norm(fileURLToPath(import.meta.url));
  } catch { return false; }
})();

if (isDirectRun) {
  const port = Number(process.env.AGENT_SOUL_MCP_PORT) || 7311;
  const { hostAllowed, originAllowed, rejectHost } = await loadHostGuard();
  const srv = http.createServer(async (req, res) => {
    const go = { port: (srv.address() || {}).port || port, includeLan: false, extra: [] };
    if (!hostAllowed(req.headers.host, go)) { rejectHost(res); return; }
    if (req.headers.origin && !originAllowed(req.headers.origin, go)) {
      res.writeHead(403, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ jsonrpc: '2.0', id: null, error: { code: -32600, message: '只接受本机客户端（不接受网页发来的请求）' } }));
      return;
    }
    const handled = await createMcpHttpHandler()(req, res);
    if (!handled) { res.writeHead(404); res.end('not found'); }
  });
  for (const sig of ['exit', 'SIGINT', 'SIGTERM']) {
    process.on(sig, () => { try { closeStore(); } catch {} try { closeEchoReaders(); } catch {} if (sig !== 'exit') process.exit(0); });
  }
  srv.listen(port, '127.0.0.1', () => {
    process.stderr.write('[agent-soul] MCP over HTTP ready: http://127.0.0.1:' + port + '/mcp\n');
  });
}