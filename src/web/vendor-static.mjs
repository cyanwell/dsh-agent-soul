// /vendor/* 静态资源（核心自己的，2026-12-02）
// ============================================================================
// ★ 为什么要有：首页星系（galaxy.html / lumen.html / galaxy-lab.html）用的 three.js、OrbitControls、
//   postprocessing，以及 Aurabot 面板用的 React，都放在 src/web/vendor/。
//   以前 /vendor/* 只由 src/aurabot/adapter/static.mjs 顺带提供 —— Aurabot 一拆出去（或挂载失败），
//   **首页的 3D 星系就会加载不出来**。核心页面的资源不能挂在可选扩展身上。
//
// ★ 仍然是白名单式，不是「按 URL 拼磁盘路径」：
//   /vendor/<文件名>            → src/web/vendor/<文件名>
//   /vendor/<子目录>/<文件名>   → 只认 SUBDIRS 里的子目录
//   文件名只许 [A-Za-z0-9._-]，不许 .. —— 一个 .. 都拼不进去。
// ============================================================================
import fs from 'node:fs';
import path from 'node:path';

const MIME = {
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.txt': 'text/plain; charset=utf-8',
};
const SUBDIRS = new Set(['postprocessing', 'shaders']);
const SAFE_NAME = /^[A-Za-z0-9][A-Za-z0-9._-]*$/;

/** 命中 /vendor/* 就处理并返回 true；否则 false。 */
export function handleVendorStatic(req, res, { webDir } = {}) {
  if (req.method !== 'GET' && req.method !== 'HEAD') return false;
  let p = '';
  try { p = new URL(req.url, 'http://x').pathname; } catch { return false; }
  if (!p.startsWith('/vendor/')) return false;
  const parts = p.slice('/vendor/'.length).split('/');
  let rel = null;
  if (parts.length === 1 && SAFE_NAME.test(parts[0]) && !parts[0].includes('..')) rel = parts[0];
  else if (parts.length === 2 && SUBDIRS.has(parts[0]) && SAFE_NAME.test(parts[1]) && !parts[1].includes('..')) rel = parts[0] + '/' + parts[1];
  const send = (code, body, type) => {
    res.writeHead(code, { 'Content-Type': type, 'Content-Length': Buffer.byteLength(body), 'Cache-Control': 'no-store', 'X-Content-Type-Options': 'nosniff' });
    res.end(req.method === 'HEAD' ? undefined : body);
    return true;
  };
  if (!rel || !webDir) return send(404, JSON.stringify({ ok: false, error: '不在白名单里的 vendor 路径' }), 'application/json; charset=utf-8');
  const file = path.join(webDir, 'vendor', ...rel.split('/'));
  try {
    if (!fs.existsSync(file) || !fs.statSync(file).isFile()) {
      return send(404, JSON.stringify({ ok: false, error: '文件不存在', file: rel }), 'application/json; charset=utf-8');
    }
    const buf = fs.readFileSync(file);
    res.writeHead(200, {
      'Content-Type': MIME[path.extname(file).toLowerCase()] || 'application/octet-stream',
      'Content-Length': buf.length,
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
    });
    res.end(req.method === 'HEAD' ? undefined : buf);
    return true;
  } catch (e) {
    return send(500, JSON.stringify({ ok: false, error: String((e && e.message) || e).slice(0, 200) }), 'application/json; charset=utf-8');
  }
}
