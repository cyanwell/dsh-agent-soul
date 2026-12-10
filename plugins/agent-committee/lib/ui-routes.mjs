// ui-routes.mjs —— 委员会监控 UI 静态资产白名单路由。
//
// 硬约束（C4）：
//   - 只服务插件目录 ui/ 下的只读资产；非 HTML 静态资产（JS/CSS/SVG 等）及非回环请求绝不内联 __SOUL_TOKEN；
//   - 仅当显式开启 injectLoopbackToken 且请求来自本机回环（127.0.0.1 / ::1）访问 HTML 页面时，
//     参照 dejavu/lib/http.mjs 同源回环口径从 <dataDir>/token.txt 安全注入 window.__SOUL_TOKEN；
//   - 路径规范化，拒绝 ../ 穿越、绝对路径、盘符、空字节与控制字符；
//   - 扩展名白名单 + 显式文件名白名单（allowedNames）+ 正确 MIME + X-Content-Type-Options:nosniff；
//   - 文件不存在返回 404 JSON，绝不回退到目录列表。

import fs from 'node:fs/promises';
import fsSync from 'node:fs';
import path from 'node:path';

function isLoopbackReq(req) {
  const ip = String(req?.socket?.remoteAddress || '');
  return ip === '127.0.0.1' || ip === '::1' || ip === '::ffff:127.0.0.1' || ip === '::ffff:7f00:1';
}

function readDiskToken(dataDir) {
  if (!dataDir) return '';
  try {
    const file = path.join(String(dataDir), 'token.txt');
    if (!fsSync.existsSync(file)) return '';
    return String(fsSync.readFileSync(file, 'utf8') || '').trim();
  } catch {
    return '';
  }
}

export const ASSET_MIME = Object.freeze({
  '.html': 'text/html; charset=utf-8',
  '.htm': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.map': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.webp': 'image/webp',
  '.ico': 'image/x-icon',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
  '.webmanifest': 'application/manifest+json; charset=utf-8',
});

export const ALLOWED_ASSET_EXTENSIONS = Object.freeze(Object.keys(ASSET_MIME));

function normalizeAllowedNames(allowedNames) {
  if (!allowedNames) return null;
  const list = Array.isArray(allowedNames) ? allowedNames : [allowedNames];
  return new Set(list.map((x) => String(x || '').trim().toLowerCase()).filter(Boolean));
}

/**
 * 纯函数：解析并校验一个静态资产请求。
 * @returns {{ok:true, absPath:string, relPath:string, mime:string, ext:string} | {ok:false, status:number, code:string, message:string}}
 */
export function resolveAssetPath({ rootDir, requested, allowedNames = null } = {}) {
  const root = path.resolve(String(rootDir || '.'));
  let rel = String(requested || '').trim();
  if (!rel) {
    return { ok: false, status: 400, code: 'EMPTY_ASSET_PATH', message: '缺少静态资产路径' };
  }
  try {
    // 先解码再规范化：既拦住 %2e%2e%2f 这类编码穿越，也避免重复解码绕过
    rel = decodeURIComponent(rel);
  } catch {
    return { ok: false, status: 400, code: 'BAD_ENCODING', message: '静态资产路径编码非法' };
  }
  rel = rel.replace(/\\/g, '/');
  if (rel.includes('\0') || /[\u0000-\u001f\u007f]/.test(rel)) {
    return { ok: false, status: 400, code: 'BAD_ASSET_PATH', message: '静态资产路径含非法字符' };
  }
  if (rel.startsWith('/') || /^[a-zA-Z]:/.test(rel) || rel.startsWith('..')) {
    return { ok: false, status: 403, code: 'ABSOLUTE_OR_TRAVERSAL', message: '静态资产路径不允许绝对路径或穿越' };
  }
  const segments = rel.split('/');
  if (segments.some((s) => !s || s === '.' || s === '..')) {
    return { ok: false, status: 403, code: 'PATH_TRAVERSAL', message: '静态资产路径含非法目录段（..）' };
  }
  if (segments.length > 3) {
    return { ok: false, status: 403, code: 'TOO_DEEP', message: '静态资产路径层级过深' };
  }
  const ext = path.posix.extname(rel).toLowerCase();
  if (!ASSET_MIME[ext]) {
    return { ok: false, status: 404, code: 'EXT_NOT_ALLOWED', message: `扩展名不在白名单: ${ext || '(无)'}` };
  }
  const allowed = normalizeAllowedNames(allowedNames);
  if (allowed) {
    const lower = rel.toLowerCase();
    if (!allowed.has(lower)) {
      return { ok: false, status: 404, code: 'ASSET_NOT_ALLOWED', message: `文件名不在白名单: ${rel}` };
    }
  }
  const absPath = path.resolve(root, rel);
  if (absPath !== root && !absPath.startsWith(root + path.sep)) {
    return { ok: false, status: 403, code: 'OUTSIDE_ROOT', message: '静态资产路径越出插件目录' };
  }
  return { ok: true, absPath, relPath: rel, ext, mime: ASSET_MIME[ext] };
}

function sendJson(res, status, payload) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
    'X-Content-Type-Options': 'nosniff',
  });
  res.end(body);
}

/**
 * 创建静态资产处理器。
 * @param {{ rootDir:string, allowedNames?:string[], defaultAsset?:string, maxBytes?:number, dataDir?:string, injectLoopbackToken?:boolean }} opts
 */
export function createUiRouteHandler({
  rootDir,
  allowedNames = null,
  defaultAsset = 'committee.html',
  maxBytes = 4 * 1024 * 1024,
  dataDir = '',
  injectLoopbackToken = false,
} = {}) {
  return async function uiRouteHandler(req, res, ctxInfo = {}) {
    const method = String((req && req.method) || 'GET').toUpperCase();
    if (method !== 'GET' && method !== 'HEAD') {
      sendJson(res, 405, { ok: false, code: 'METHOD_NOT_ALLOWED', message: '静态资产仅支持 GET/HEAD' });
      return;
    }
    const params = ctxInfo.params || {};
    const requested = String(params['*'] ?? params.asset ?? '').trim() || defaultAsset;
    const resolved = resolveAssetPath({ rootDir, requested, allowedNames });
    if (!resolved.ok) {
      sendJson(res, resolved.status, { ok: false, code: resolved.code, message: resolved.message });
      return;
    }
    let stat;
    try {
      stat = await fs.stat(resolved.absPath);
    } catch {
      sendJson(res, 404, { ok: false, code: 'ASSET_NOT_FOUND', message: `静态资产不存在: ${resolved.relPath}` });
      return;
    }
    if (!stat.isFile()) {
      sendJson(res, 404, { ok: false, code: 'ASSET_NOT_FILE', message: `静态资产不是普通文件: ${resolved.relPath}` });
      return;
    }
    if (stat.size > maxBytes) {
      sendJson(res, 413, { ok: false, code: 'ASSET_TOO_LARGE', message: `静态资产超过 ${maxBytes} 字节上限` });
      return;
    }
    let body;
    try {
      body = await fs.readFile(resolved.absPath);
    } catch {
      sendJson(res, 404, { ok: false, code: 'ASSET_NOT_FOUND', message: `静态资产读取失败: ${resolved.relPath}` });
      return;
    }
    if (
      injectLoopbackToken === true
      && (resolved.ext === '.html' || resolved.ext === '.htm')
      && isLoopbackReq(req)
    ) {
      const tok = readDiskToken(dataDir);
      if (tok) {
        let html = body.toString('utf8');
        if (!/window\.__SOUL_TOKEN\s*=(?!=)/.test(html)) {
          const inject = `<script>window.__SOUL_TOKEN=${JSON.stringify(tok)};</script>`;
          html = html.includes('</head>') ? html.replace('</head>', inject + '\n</head>') : (inject + html);
          body = Buffer.from(html, 'utf8');
        }
      }
    }
    if (res.headersSent || res.writableEnded) return;
    res.writeHead(200, {
      'Content-Type': resolved.mime,
      'Content-Length': body.length,
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
    });
    if (method === 'HEAD') res.end();
    else res.end(body);
  };
}
