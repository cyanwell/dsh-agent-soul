// Host 头白名单 —— 挡 DNS 重绑定（2026-12-02 复核补）
// ============================================================================
// ★ 为什么要有：两个监听（7310 主服务、8898 手机通道）以前都不看 Host 头。
//   DNS 重绑定时，浏览器里一个恶意网页的域名会被解析到 127.0.0.1 / 本机局域网 IP：
//   对浏览器来说那是「同源」，Origin 与 Host 都是攻击者的域名、彼此一致，同源检查形同虚设 ——
//   主服务的页面会把内联的本机 token 交给它，手机通道（auth=off 时）会让它直接叫醒 agent。
//   挡法很老：只接受「我知道自己叫什么」的 Host —— 回环名字，或（绑在局域网地址时）本机网卡地址与主机名。
//   浏览器一定会带 Host；不带 Host 的只可能是非浏览器客户端（curl / 本机脚本），它们不是这条攻击的载体。
// ★ 端口也要对：Host 里的端口必须等于真正在听的端口。
// ★ 反向代理 / 隧道这类合法的外部名字：config.allowedHosts（主服务）或 config.chat.allowedHosts（手机通道）。
//   写名字即可（不校验端口）；写成 "name:port" 则只认那个端口。
import os from 'node:os';

const LOOPBACK_NAMES = new Set(['localhost', '127.0.0.1', '::1']);

export function isLoopbackName(name) {
  const n = String(name || '').trim().toLowerCase().replace(/^\[|\]$/g, '').replace(/\.$/, '');
  return LOOPBACK_NAMES.has(n) || /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(n) || n === '::ffff:127.0.0.1';
}

/** "host:port" / "[v6]:port" / "host" → { host, port|null }；不合法返回 null。 */
export function parseHostHeader(value) {
  const v = String(value || '').trim();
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
    if (parts.length > 2) return null;          // 裸 IPv6 不带方括号：不是合法的 Host
    host = parts[0];
    if (parts.length === 2) { if (!/^\d{1,5}$/.test(parts[1])) return null; port = Number(parts[1]); }
  }
  // IPv6 区域号（[fe80::1%25eth0]）：网卡地址表里存的是去掉区域号的形式
  host = host.toLowerCase().replace(/%.*$/, '').replace(/\.$/, '');
  if (!host || (port !== null && (port < 1 || port > 65535))) return null;
  return { host, port };
}

let lanCache = { at: 0, names: new Set() };
/** 本机网卡地址 + 主机名（30 秒缓存：DHCP 换了地址也跟得上）。 */
export function localLanNames(now = Date.now()) {
  if (now - lanCache.at < 30000) return lanCache.names;
  const names = new Set();
  try {
    for (const list of Object.values(os.networkInterfaces())) {
      for (const a of list || []) {
        if (a && a.address) names.add(String(a.address).toLowerCase().replace(/%.*$/, ''));
      }
    }
  } catch {}
  try {
    const h = os.hostname().toLowerCase();
    if (h) { names.add(h); names.add(h + '.local'); }
  } catch {}
  lanCache = { at: now, names };
  return names;
}

/**
 * @param {string|undefined} hostHeader  req.headers.host
 * @param {{ port: number, includeLan?: boolean, extra?: string[] }} o
 */
export function hostAllowed(hostHeader, { port, includeLan = false, extra = [] } = {}) {
  if (hostHeader === undefined || hostHeader === null || hostHeader === '') return true;
  const h = parseHostHeader(Array.isArray(hostHeader) ? hostHeader[0] : hostHeader);
  if (!h) return false;
  // allowedHosts 里的名字先判、且不校验端口（除非条目自己写了 name:port）—— 反向代理 / 隧道场景
  for (const x of (Array.isArray(extra) ? extra : [])) {
    const e = parseHostHeader(String(x).trim());
    if (!e || e.host !== h.host) continue;
    if (e.port === null || h.port === e.port) return true;
    if (h.port === null && (e.port === 80 || e.port === 443)) return true;
  }
  if ((h.port === null ? 80 : h.port) !== Number(port)) return false;
  if (isLoopbackName(h.host)) return true;
  return Boolean(includeLan) && localLanNames().has(h.host);
}

/**
 * WebSocket 握手的 Origin：没带 → 放行（非浏览器自家客户端）；带了 → 必须是同样被允许的本机/代理地址。
 */
export function originAllowed(origin, opts) {
  if (origin === undefined || origin === null || origin === '') return true;
  let u;
  try { u = new URL(String(Array.isArray(origin) ? origin[0] : origin)); } catch { return false; }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return false;
  return hostAllowed(u.host, opts);
}

/** 升级请求（WebSocket）被拒时：写一个最小的 421 再断开。 */
export function rejectUpgrade(socket) {
  try { socket.end('HTTP/1.1 421 Misdirected Request\r\nConnection: close\r\nContent-Length: 0\r\n\r\n'); } catch {}
  try { setTimeout(() => { try { socket.destroy(); } catch {} }, 100).unref(); } catch {}
  return true;
}

/** 统一的拒绝响应（421 Misdirected Request）。 */
export function rejectHost(res) {
  const body = JSON.stringify({ ok: false, error: 'HOST_NOT_ALLOWED', hint: '只接受用本机地址访问（防 DNS 重绑定）。反向代理 / 隧道的名字请加进 allowedHosts。' });
  try {
    res.writeHead(421, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(body), 'Connection': 'close' });
    res.end(body);
  } catch {}
  return true;
}
