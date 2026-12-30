// AgentSoul v4 零依赖 ESM 热加载插件微内核（PluginHost）
//
// 设计原则：
//   1. 原生 ESM 热重载（pathToFileURL + 递增版本查询串穿透模块缓存），零外部依赖。
//   2. 每次 activate(ctx) 分配独立作用域 PluginContext，卸载/热重载时 LIFO 逆序 100% 清理（零泄漏）。
//   3. 故障隔离与熔断回滚：加载或激活抛错绝不拖垮宿主，自动回收半激活资源，并可恢复上一健康实例。
//   4. 灵魂时光机快照（<dataDir>/plugins/snapshots.json，保留最近 20 条）与启停状态持久化（state.json）。
//   5. 观测视图严格脱敏：不暴露本机绝对用户路径或密钥。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { pathToFileURL } from 'node:url';
import { ToolRegistry } from '../tools/registry.mjs';
import { EventBus } from '../events/bus.mjs';
import { redactHome } from '../util/redact-home.mjs';
import {
  runWasmPureCompute,
  DEFAULT_WASM_TIMEOUT_MS,
  DEFAULT_WASM_MAX_MEMORY_PAGES,
} from './wasm-sandbox.mjs';

export const PLUGIN_ID_RE = /^[a-z0-9][a-z0-9_-]{0,47}$/;
const MAX_PLUGIN_LOGS = 50;
const MAX_SNAPSHOTS = 20;
const MAX_BODY_BYTES = 4 * 1024 * 1024;
const ALLOWED_ENTRY_EXTS = new Set(['.mjs', '.js']);
const ALLOWED_SANDBOX_MODES = new Set(['none', 'wasm']);
const EMPTY_FROZEN_OBJECT = Object.freeze({});
const LOOPBACK_REMOTE_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);
const LOOPBACK_ORIGIN_RE = /^https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d{1,5})?$/i;
const MAX_HTML_INJECT_BYTES = 4 * 1024 * 1024;
const STATIC_ASSET_EXT_RE = /\.(?:js|mjs|cjs|css|json|png|jpe?g|gif|webp|svg|ico|woff2?|map|wasm)$/i;
const RELOAD_CACHE_DIR_NAME = '.reload-cache';
const MAX_STAGE_FILE_BYTES = 8 * 1024 * 1024;
const SKIP_STAGE_DIRS = new Set(['data', 'node_modules', '.git', RELOAD_CACHE_DIR_NAME]);
const REWRITE_MODULE_EXTS = new Set(['.mjs', '.js']);

function isSameOrSubPath(rootDir, targetPath) {
  const rootAbs = path.resolve(rootDir);
  const targetAbs = path.resolve(targetPath);
  const rel = path.relative(rootAbs, targetAbs);
  if (!rel) return true;
  return !rel.startsWith('..') && !path.isAbsolute(rel);
}

function splitSpecifierSuffix(spec) {
  const idx = spec.search(/[?#]/);
  if (idx < 0) return { base: spec, suffix: '' };
  return { base: spec.slice(0, idx), suffix: spec.slice(idx) };
}

function resolveExistingModuleTarget(baseDir, relSpec) {
  const rawAbs = path.resolve(baseDir, relSpec);
  if (fs.existsSync(rawAbs)) {
    try {
      const st = fs.statSync(rawAbs);
      if (st.isFile()) return rawAbs;
      if (st.isDirectory()) {
        for (const idxName of ['index.mjs', 'index.js', 'index.cjs']) {
          const idxFile = path.join(rawAbs, idxName);
          if (fs.existsSync(idxFile)) return idxFile;
        }
      }
    } catch {}
  }
  for (const ext of ['.mjs', '.js', '.cjs', '.json']) {
    if (fs.existsSync(rawAbs + ext)) return rawAbs + ext;
  }
  return rawAbs;
}

/**
 * 仅对逃出 stageRootAbs 边界的相对 import（如 `../../src/foo.mjs`）改写为原磁盘绝对 file:// URL；
 * 插件目录内部的 `./lib/*.mjs` 全部保持相对路径不变，由新 revision staging 目录自然接管，实现全子模块穿透热重载。
 */
function rewriteEscapingRelativeImports(sourceCode, srcFileAbs, stageRootAbs) {
  if (typeof sourceCode !== 'string' || !sourceCode.includes('.')) return sourceCode;
  const srcDir = path.dirname(srcFileAbs);
  const rewriteSpec = (spec) => {
    if (!spec.startsWith('./') && !spec.startsWith('../')) return spec;
    const { base, suffix } = splitSpecifierSuffix(spec);
    if (!base) return spec;
    const resolvedAbs = resolveExistingModuleTarget(srcDir, base);
    if (isSameOrSubPath(stageRootAbs, resolvedAbs)) {
      return spec;
    }
    return pathToFileURL(resolvedAbs).href + suffix;
  };

  let out = sourceCode.replace(
    /\b((?:import|export)\b[^;'"`]*?\bfrom\s*)(['"])(\.\.?\/[^'"]+)\2/g,
    (full, prefix, quote, spec) => {
      const next = rewriteSpec(spec);
      return next === spec ? full : `${prefix}${quote}${next}${quote}`;
    },
  );
  out = out.replace(
    /(^|[;\n\r{}]\s*)(import\s*)(['"])(\.\.?\/[^'"]+)\3/gm,
    (full, lead, kw, quote, spec) => {
      const next = rewriteSpec(spec);
      return next === spec ? full : `${lead}${kw}${quote}${next}${quote}`;
    },
  );
  out = out.replace(
    /\b(import\s*\(\s*)(['"])(\.\.?\/[^'"]+)\2(\s*\))/g,
    (full, prefix, quote, spec, tail) => {
      const next = rewriteSpec(spec);
      return next === spec ? full : `${prefix}${quote}${next}${quote}${tail}`;
    },
  );
  return out;
}

function extractRelativeImportSpecs(sourceCode) {
  const specs = new Set();
  if (typeof sourceCode !== 'string' || !sourceCode.includes('.')) return specs;
  const patterns = [
    /\b(?:import|export)\b[^;'"`]*?\bfrom\s*['"](\.\.?\/[^'"]+)['"]/g,
    /(?:^|[;\n\r{}]\s*)import\s*['"](\.\.?\/[^'"]+)['"]/gm,
    /\bimport\s*\(\s*['"](\.\.?\/[^'"]+)['"]\s*\)/g,
  ];
  for (const re of patterns) {
    let m;
    while ((m = re.exec(sourceCode)) !== null) {
      if (m[1]) specs.add(m[1]);
    }
  }
  return specs;
}

function findNearestPackageType(startDir) {
  let cur = path.resolve(startDir);
  for (let depth = 0; depth < 12; depth++) {
    const pkgPath = path.join(cur, 'package.json');
    if (fs.existsSync(pkgPath)) {
      const pkg = safeReadJson(pkgPath);
      if (pkg && typeof pkg.type === 'string') return pkg.type;
      return null;
    }
    const parent = path.dirname(cur);
    if (parent === cur) break;
    cur = parent;
  }
  return null;
}

function stageDirectoryTree(srcRootAbs, stageDirAbs) {
  let realSrcRoot = srcRootAbs;
  try { realSrcRoot = fs.realpathSync(srcRootAbs); } catch {}
  fs.mkdirSync(stageDirAbs, { recursive: true });
  const normDirKey = (p) => (process.platform === 'win32' ? path.resolve(p).toLowerCase() : path.resolve(p));
  const visitedDirs = new Set([normDirKey(realSrcRoot)]);

  // 若插件自带 node_modules，通过 junction/symlink 挂载，避免大体积复制且保持依赖解析可用
  const srcNodeModules = path.join(srcRootAbs, 'node_modules');
  if (fs.existsSync(srcNodeModules)) {
    try {
      const nmType = process.platform === 'win32' ? 'junction' : 'dir';
      fs.symlinkSync(srcNodeModules, path.join(stageDirAbs, 'node_modules'), nmType);
    } catch {}
  }

  const walk = (curSrc, curDst) => {
    let entries;
    try { entries = fs.readdirSync(curSrc, { withFileTypes: true }); } catch { return; }
    for (const ent of entries) {
      const name = ent.name;
      if (SKIP_STAGE_DIRS.has(name)) continue;
      const srcFull = path.join(curSrc, name);
      const dstFull = path.join(curDst, name);

      let isDir = ent.isDirectory();
      let isFile = ent.isFile();
      if (ent.isSymbolicLink()) {
        try {
          const realTarget = fs.realpathSync(srcFull);
          if (!isSameOrSubPath(realSrcRoot, realTarget)) continue;
          const st = fs.statSync(realTarget);
          isDir = st.isDirectory();
          isFile = st.isFile();
        } catch {
          continue;
        }
      }

      if (isDir) {
        let realDir;
        try {
          realDir = fs.realpathSync(srcFull);
        } catch {
          continue;
        }
        const dirKey = normDirKey(realDir);
        if (visitedDirs.has(dirKey)) continue;
        visitedDirs.add(dirKey);
        fs.mkdirSync(dstFull, { recursive: true });
        walk(srcFull, dstFull);
        continue;
      }
      if (!isFile) continue;

      let st;
      try { st = fs.statSync(srcFull); } catch { continue; }
      if (st.size > MAX_STAGE_FILE_BYTES) continue;

      const ext = path.extname(name).toLowerCase();
      if (REWRITE_MODULE_EXTS.has(ext)) {
        const raw = fs.readFileSync(srcFull, 'utf8');
        const rewritten = rewriteEscapingRelativeImports(raw, srcFull, srcRootAbs);
        fs.writeFileSync(dstFull, rewritten, 'utf8');
      } else {
        fs.copyFileSync(srcFull, dstFull);
      }
    }
  };

  walk(srcRootAbs, stageDirAbs);
}

function stageSingleEntryClosure(entryAbs, rootDirAbs, stageDirAbs) {
  fs.mkdirSync(stageDirAbs, { recursive: true });
  const visited = new Set();
  const queue = [path.resolve(entryAbs)];

  while (queue.length > 0) {
    const curFile = queue.shift();
    const key = process.platform === 'win32' ? curFile.toLowerCase() : curFile;
    if (visited.has(key)) continue;
    visited.add(key);
    if (!fs.existsSync(curFile)) continue;
    let st;
    try { st = fs.statSync(curFile); } catch { continue; }
    if (!st.isFile() || st.size > MAX_STAGE_FILE_BYTES) continue;

    const rel = path.relative(rootDirAbs, curFile);
    if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) continue;
    const dstFile = path.join(stageDirAbs, rel);
    fs.mkdirSync(path.dirname(dstFile), { recursive: true });

    const ext = path.extname(curFile).toLowerCase();
    if (REWRITE_MODULE_EXTS.has(ext)) {
      const raw = fs.readFileSync(curFile, 'utf8');
      for (const spec of extractRelativeImportSpecs(raw)) {
        const { base } = splitSpecifierSuffix(spec);
        if (!base) continue;
        const nextAbs = resolveExistingModuleTarget(path.dirname(curFile), base);
        if (isSameOrSubPath(rootDirAbs, nextAbs) && fs.existsSync(nextAbs)) {
          queue.push(nextAbs);
        }
      }
      const rewritten = rewriteEscapingRelativeImports(raw, curFile, rootDirAbs);
      fs.writeFileSync(dstFile, rewritten, 'utf8');
    } else {
      fs.copyFileSync(curFile, dstFile);
    }
  }
}

function sanitizeUiWebUrl(raw) {
  if (typeof raw !== 'string') return null;
  const s = raw.trim();
  if (!s || !s.startsWith('/') || s.startsWith('//') || /[\r\n]/.test(s)) return null;
  return s.slice(0, 160);
}

function normalizeDeclaredUi(metaObj, sourceObj = null) {
  const mUi = (metaObj && metaObj.ui && typeof metaObj.ui === 'object') ? metaObj.ui : null;
  const topUi = (sourceObj && sourceObj.ui && typeof sourceObj.ui === 'object') ? sourceObj.ui : null;
  const fallbackWebUrl = (sourceObj && (sourceObj.panelUrl || sourceObj.webUrl))
    || (metaObj && (metaObj.panelUrl || metaObj.webUrl))
    || null;

  const rawNative = (mUi && mUi.nativePanel) || (topUi && topUi.nativePanel) || null;
  const rawWeb = (mUi && (mUi.webUrl || mUi.panelUrl))
    || (topUi && (topUi.webUrl || topUi.panelUrl))
    || fallbackWebUrl
    || null;
  const rawLabel = (mUi && mUi.navLabel) || (topUi && topUi.navLabel) || null;

  const nativePanel = rawNative ? String(rawNative).trim().slice(0, 48) || null : null;
  const webUrl = sanitizeUiWebUrl(rawWeb);
  const navLabel = rawLabel ? String(rawLabel).trim().slice(0, 32) || null : null;

  if (!nativePanel && !webUrl && !navLabel) return null;
  return { nativePanel, webUrl, navLabel };
}

function resolvePluginManifestPath(pluginDir) {
  const primary = path.join(pluginDir, 'plugin.json');
  if (fs.existsSync(primary)) return { path: primary, name: 'plugin.json' };
  const fallback = path.join(pluginDir, 'manifest.json');
  if (fs.existsSync(fallback)) return { path: fallback, name: 'manifest.json' };
  return null;
}

function normalizeManifestContract(mf) {
  const obj = (mf && typeof mf === 'object') ? mf : {};
  const spc = obj.spc !== undefined && obj.spc !== null && String(obj.spc).trim() !== ''
    ? String(obj.spc).trim()
    : null;
  const ns = obj.ns !== undefined && obj.ns !== null && String(obj.ns).trim() !== ''
    ? String(obj.ns).trim()
    : null;
  const rawIsolation = obj.isolation !== undefined && obj.isolation !== null && String(obj.isolation).trim() !== ''
    ? String(obj.isolation).trim().toLowerCase()
    : 'inline';
  const isolationNote = rawIsolation === 'inline'
    ? '当前仅支持 inline 隔离'
    : `当前仅支持 inline 隔离（请求的 isolation="${rawIsolation}" 已透传记录，运行时仍按 inline 隔离执行）`;
  const optional = obj.optional === true;
  return { spc, ns, isolation: rawIsolation, isolationNote, optional };
}

function mergeManifestMeta(rawMeta, manifestOrDesc) {
  const base = (rawMeta && typeof rawMeta === 'object') ? { ...rawMeta } : {};
  const ui = normalizeDeclaredUi(base, manifestOrDesc);
  if (ui) base.ui = ui;
  if (manifestOrDesc && typeof manifestOrDesc === 'object') {
    const hasContract = manifestOrDesc.spc !== undefined
      || manifestOrDesc.ns !== undefined
      || manifestOrDesc.isolation !== undefined
      || manifestOrDesc.optional !== undefined;
    if (hasContract) {
      const c = normalizeManifestContract(manifestOrDesc);
      if (c.spc !== null) base.spc = c.spc;
      if (c.ns !== null) base.ns = c.ns;
      base.isolation = c.isolation;
      base.isolationNote = c.isolationNote;
      base.optional = c.optional;
    }
  }
  return base;
}

function inferUiWebUrlFromRoutes(pluginId, routeRecords) {
  if (!pluginId || !Array.isArray(routeRecords) || routeRecords.length === 0) return null;
  const exactTargets = [
    `/api/p/${pluginId}/ui`,
    `/${pluginId}/ui`,
    `/api/p/${pluginId}/panel`,
    `/${pluginId}/panel`,
  ];

  const candidates = [];
  for (const r of routeRecords) {
    if (!r || typeof r.pattern !== 'string') continue;
    const methodList = String(r.method || 'GET').toUpperCase().split('|');
    if (!methodList.includes('GET') && !methodList.includes('*')) continue;
    if (r.kind === 'regex') continue;
    let p = r.pattern.trim();
    if (!p.startsWith('/') || p.includes('/:')) continue;
    if (p.endsWith('/*')) {
      p = p.slice(0, -2);
      if (!p || p === '/') continue;
    }
    const clean = p.length > 1 ? p.replace(/\/+$/, '') : p;
    if (STATIC_ASSET_EXT_RE.test(clean)) continue;
    candidates.push(clean);
  }

  for (const target of exactTargets) {
    if (candidates.includes(target)) return target;
  }
  for (const c of candidates) {
    if (c.endsWith('/ui') || c.endsWith('/panel')) {
      return sanitizeUiWebUrl(c);
    }
  }
  return null;
}

function isSafeLoopbackHtmlReq(req) {
  const remote = String((req && req.socket && req.socket.remoteAddress) || '');
  if (!LOOPBACK_REMOTE_ADDRS.has(remote)) return false;
  const headers = (req && req.headers && typeof req.headers === 'object') ? req.headers : {};
  const fetchSite = String(headers['sec-fetch-site'] || '').trim().toLowerCase();
  if (fetchSite === 'cross-site') return false;
  const origin = String(headers.origin || '').trim();
  if (origin && origin !== 'null' && !LOOPBACK_ORIGIN_RE.test(origin)) return false;
  return true;
}

function findHeaderCI(headersObj, nameLower) {
  if (!headersObj || typeof headersObj !== 'object') return undefined;
  for (const [k, v] of Object.entries(headersObj)) {
    if (k.toLowerCase() === nameLower) return v;
  }
  return undefined;
}

function createHtmlInjectingResponseProxy(res, injectFn) {
  let decided = false;
  let buffering = false;
  let passthrough = false;
  let headCaptured = false;
  let capturedStatus = 200;
  let capturedMessage = undefined;
  const capturedHeaders = new Map(); // lowerKey -> { key, value }
  const chunks = [];
  let bufferedBytes = 0;

  const setLocalHeader = (k, v) => {
    if (v === undefined) return;
    capturedHeaders.set(String(k).toLowerCase(), { key: String(k), value: v });
  };

  const getLocalHeader = (k) => {
    const rec = capturedHeaders.get(String(k).toLowerCase());
    if (rec) return rec.value;
    if (typeof res.getHeader === 'function') return res.getHeader(k);
    return undefined;
  };

  const buildHeadersObj = () => {
    const out = {};
    if (typeof res.getHeaders === 'function') {
      for (const [k, v] of Object.entries(res.getHeaders())) {
        if (v !== undefined) out[k] = v;
      }
    }
    for (const rec of capturedHeaders.values()) {
      for (const existingKey of Object.keys(out)) {
        if (existingKey.toLowerCase() === rec.key.toLowerCase()) delete out[existingKey];
      }
      out[rec.key] = rec.value;
    }
    return out;
  };

  const switchToPassthrough = () => {
    if (passthrough) return;
    passthrough = true;
    buffering = false;
    decided = true;
    const hdrs = buildHeadersObj();
    if (headCaptured || Object.keys(hdrs).length > 0 || capturedStatus !== 200) {
      if (capturedMessage !== undefined) res.writeHead(capturedStatus, capturedMessage, hdrs);
      else res.writeHead(capturedStatus, hdrs);
    }
    if (chunks.length > 0) {
      for (const c of chunks.splice(0, chunks.length)) res.write(c);
    }
  };

  const decideMode = () => {
    if (decided) return;
    decided = true;
    const status = headCaptured ? capturedStatus : (Number(res.statusCode) || 200);
    const ct = String(getLocalHeader('content-type') || '');
    const ce = String(getLocalHeader('content-encoding') || '');
    if (status === 200 && /^text\/html\b/i.test(ct) && !ce) {
      buffering = true;
      passthrough = false;
    } else {
      switchToPassthrough();
    }
  };

  const toBuffer = (chunk, encoding) => {
    if (chunk === undefined || chunk === null) return null;
    if (Buffer.isBuffer(chunk)) return chunk;
    if (chunk instanceof Uint8Array) return Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength);
    return Buffer.from(String(chunk), typeof encoding === 'string' ? encoding : 'utf8');
  };

  const proxy = new Proxy(res, {
    get(target, prop) {
      if (prop === 'setHeader') {
        return (k, v) => {
          if (passthrough) return target.setHeader(k, v);
          setLocalHeader(k, v);
          return proxy;
        };
      }
      if (prop === 'getHeader') {
        return (k) => (passthrough ? target.getHeader(k) : getLocalHeader(k));
      }
      if (prop === 'removeHeader') {
        return (k) => {
          if (passthrough) return target.removeHeader(k);
          capturedHeaders.delete(String(k).toLowerCase());
          if (typeof target.removeHeader === 'function') target.removeHeader(k);
          return undefined;
        };
      }
      if (prop === 'writeHead') {
        return (statusCode, statusMessageOrHeaders, headersMaybe) => {
          if (passthrough) return target.writeHead(statusCode, statusMessageOrHeaders, headersMaybe);
          headCaptured = true;
          capturedStatus = Number(statusCode) || 200;
          let hdrs = headersMaybe;
          if (typeof statusMessageOrHeaders === 'string') {
            capturedMessage = statusMessageOrHeaders;
          } else {
            capturedMessage = undefined;
            hdrs = statusMessageOrHeaders;
          }
          if (hdrs && typeof hdrs === 'object') {
            if (Array.isArray(hdrs)) {
              for (let i = 0; i + 1 < hdrs.length; i += 2) setLocalHeader(hdrs[i], hdrs[i + 1]);
            } else {
              for (const [k, v] of Object.entries(hdrs)) setLocalHeader(k, v);
            }
          }
          decideMode();
          return proxy;
        };
      }
      if (prop === 'write') {
        return (chunk, encoding, cb) => {
          if (!decided) decideMode();
          if (passthrough) return target.write(chunk, encoding, cb);
          const buf = toBuffer(chunk, encoding);
          if (buf && buf.length > 0) {
            if (bufferedBytes + buf.length > MAX_HTML_INJECT_BYTES) {
              switchToPassthrough();
              return target.write(buf, cb);
            }
            chunks.push(buf);
            bufferedBytes += buf.length;
          }
          const fn = typeof encoding === 'function' ? encoding : cb;
          if (typeof fn === 'function') fn();
          return true;
        };
      }
      if (prop === 'end') {
        return (chunk, encoding, cb) => {
          const finalCb = typeof chunk === 'function'
            ? chunk
            : (typeof encoding === 'function' ? encoding : cb);
          const payload = typeof chunk === 'function' ? undefined : chunk;
          const enc = typeof encoding === 'string' ? encoding : 'utf8';
          if (!decided) decideMode();
          if (passthrough) return target.end(chunk, encoding, cb);
          const buf = toBuffer(payload, enc);
          if (buf && buf.length > 0) {
            if (bufferedBytes + buf.length > MAX_HTML_INJECT_BYTES) {
              switchToPassthrough();
              return target.end(buf, finalCb);
            }
            chunks.push(buf);
            bufferedBytes += buf.length;
          }
          const rawHtml = Buffer.concat(chunks).toString('utf8');
          let finalHtml = rawHtml;
          try {
            const out = injectFn(rawHtml);
            if (typeof out === 'string') finalHtml = out;
          } catch {}
          const finalBuf = Buffer.from(finalHtml, 'utf8');
          const hdrs = buildHeadersObj();
          for (const k of Object.keys(hdrs)) {
            if (k.toLowerCase() === 'content-length') delete hdrs[k];
          }
          hdrs['Content-Length'] = finalBuf.length;
          if (capturedMessage !== undefined) target.writeHead(capturedStatus, capturedMessage, hdrs);
          else target.writeHead(capturedStatus, hdrs);
          return target.end(finalBuf, finalCb);
        };
      }
      const val = target[prop];
      return typeof val === 'function' ? val.bind(target) : val;
    },
    set(target, prop, value) {
      if (prop === 'statusCode' && !passthrough) {
        capturedStatus = Number(value) || 200;
      }
      target[prop] = value;
      return true;
    },
  });

  return {
    proxy,
    getContentType() {
      return String(getLocalHeader('content-type') || findHeaderCI(buildHeadersObj(), 'content-type') || '');
    },
  };
}

function normalizeSandboxMode(raw) {
  const mode = String(raw == null ? 'none' : raw).trim().toLowerCase();
  return ALLOWED_SANDBOX_MODES.has(mode) ? mode : 'none';
}

function normalizeWasmConfig(raw) {
  const src = raw && typeof raw === 'object' ? raw : {};
  const timeoutMs = Number.isFinite(Number(src.timeoutMs))
    ? Math.max(10, Math.min(30000, Math.floor(Number(src.timeoutMs))))
    : DEFAULT_WASM_TIMEOUT_MS;
  const maxMemoryPages = Number.isFinite(Number(src.maxMemoryPages))
    ? Math.max(0, Math.min(4096, Math.floor(Number(src.maxMemoryPages))))
    : DEFAULT_WASM_MAX_MEMORY_PAGES;
  const allowPureMathImports = src.allowPureMathImports === true;
  const exportsList = Array.isArray(src.exports) ? src.exports.map(String).filter(Boolean) : [];
  return { timeoutMs, maxMemoryPages, allowPureMathImports, exports: exportsList };
}

/** 对外文本脱敏：替换用户目录、file:// 绝对路径和常见密钥模式 */
export function sanitizePluginText(input, maxLen = 600) {
  let text = redactHome(String(input == null ? '' : input));
  // 屏蔽任何残留的 Windows/Unix 绝对用户路径与 file:/// URL
  text = text.replace(/file:\/\/\/[A-Za-z]:\/[^\s)'"<>]+/gi, (m) => {
    const base = m.split('/').pop() || 'module.mjs';
    return '<plugin-url>/' + base.split('?')[0];
  });
  text = text.replace(/file:\/\/\/[^\s)'"<>]+/gi, (m) => {
    const base = m.split('/').pop() || 'module.mjs';
    return '<plugin-url>/' + base.split('?')[0];
  });
  text = text.replace(/[A-Za-z]:[\\/]+Users[\\/]+[^\\/\s:'"]+/gi, '<USER_HOME>');
  text = text.replace(/\/(?:Users|home)\/[^/\s:'"]+/g, '<USER_HOME>');
  // 屏蔽常见凭据样式
  text = text.replace(/\b(sk-[A-Za-z0-9_-]{12,})\b/g, 'sk-<REDACTED>');
  text = text.replace(/\b(Bearer\s+)[A-Za-z0-9._~+/=-]{8,}/gi, '$1<REDACTED>');
  text = text.replace(/((?:token|api[_-]?key|secret|password)\s*[:=]\s*['"]?)[^\s'",;}{]{6,}/gi, '$1<REDACTED>');
  if (text.length > maxLen) text = text.slice(0, maxLen) + '...';
  return text;
}

function sanitizeStack(err) {
  if (!err || !err.stack) return null;
  const lines = String(err.stack).split(/\r?\n/).slice(0, 6);
  return sanitizePluginText(lines.join('\n'), 800);
}

function safeReadJson(file) {
  try {
    if (!file || !fs.existsSync(file)) return null;
    const raw = fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '');
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

function writeJsonAtomic(file, obj) {
  if (!file) return false;
  const dir = path.dirname(file);
  fs.mkdirSync(dir, { recursive: true });
  const content = JSON.stringify(obj, null, 2) + '\n';
  const tmp = file + '.tmp-' + process.pid + '-' + crypto.randomBytes(3).toString('hex');
  try {
    fs.writeFileSync(tmp, content, 'utf8');
    try {
      fs.renameSync(tmp, file);
    } catch {
      fs.writeFileSync(file, content, 'utf8');
      try { fs.unlinkSync(tmp); } catch {}
    }
    return true;
  } catch (e) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch {}
    throw e;
  }
}

function isSubPath(rootDir, targetPath) {
  const rel = path.relative(rootDir, targetPath);
  if (!rel) return false;
  if (rel.startsWith('..') || path.isAbsolute(rel)) return false;
  return true;
}

/**
 * 校验用户插件入口路径：严禁绝对路径、严禁路径穿越、严禁通过符号链接逃逸插件目录。
 */
export function resolveSafeEntry(pluginDir, mainRel = 'index.mjs', opts = {}) {
  const rel = String(mainRel == null ? '' : mainRel).trim();
  if (!rel) throw new Error('插件 main 入口不能为空');
  if (path.isAbsolute(rel) || /^[A-Za-z]:/.test(rel)) {
    throw new Error('插件 main 禁止使用绝对路径');
  }
  const normalizedRel = rel.replace(/\\/g, '/');
  if (normalizedRel.split('/').includes('..')) {
    throw new Error('插件 main 禁止路径穿越（..）');
  }
  const rootAbs = path.resolve(pluginDir);
  const abs = path.resolve(rootAbs, rel);
  if (!isSubPath(rootAbs, abs)) {
    throw new Error('插件 main 路径逃逸出插件目录');
  }
  const ext = path.extname(abs).toLowerCase();
  const requireWasm = Boolean(opts && (opts.requireWasm === true || opts.sandbox === 'wasm'));
  if (requireWasm) {
    if (ext !== '.wasm') {
      const err = new Error('sandbox=wasm 插件入口必须是 .wasm 文件，禁止加载 JS/ESM 模块');
      err.code = 'SANDBOX_FORBIDDEN';
      throw err;
    }
  } else if (!ALLOWED_ENTRY_EXTS.has(ext)) {
    throw new Error('插件入口必须是 .mjs 或 .js 文件');
  }
  if (!fs.existsSync(abs) || !fs.statSync(abs).isFile()) {
    throw new Error('插件入口文件不存在: ' + normalizedRel);
  }
  // 若文件系统支持 realpath，再次防 symlink 逃逸
  try {
    const realRoot = fs.realpathSync(rootAbs);
    const realAbs = fs.realpathSync(abs);
    if (!isSubPath(realRoot, realAbs)) {
      throw new Error('插件入口符号链接逃逸出插件目录');
    }
    return realAbs;
  } catch (e) {
    if (e && String(e.message || '').includes('逃逸')) throw e;
    return abs;
  }
}

function normalizeMethodList(method) {
  if (!method) return ['GET'];
  const list = Array.isArray(method) ? method : [method];
  const out = [];
  for (const item of list) {
    const m = String(item || '').trim().toUpperCase();
    if (!m) continue;
    if (m === '*' || m === 'ALL') return ['*'];
    if (!out.includes(m)) out.push(m);
  }
  return out.length ? out : ['GET'];
}

function compileRoutePattern(pattern) {
  if (pattern instanceof RegExp) {
    return {
      kind: 'regex',
      display: pattern.toString(),
      priority: 1,
      match(pathname) {
        const m = pattern.exec(pathname);
        if (!m) return null;
        return { params: m.groups ? { ...m.groups } : {}, match: m };
      },
    };
  }
  const raw = String(pattern == null ? '' : pattern).trim();
  if (!raw || !raw.startsWith('/')) {
    throw new Error('路由 pattern 必须是以 / 开头的路径字符串或 RegExp');
  }
  // 前缀路由：/api/p/demo/*
  if (raw.endsWith('/*')) {
    const prefix = raw.slice(0, -2) || '/';
    return {
      kind: 'prefix',
      display: raw,
      priority: 2,
      prefixLen: prefix.length,
      match(pathname) {
        if (prefix === '/') return { params: { '*': pathname.slice(1) } };
        if (pathname === prefix) return { params: { '*': '' } };
        if (pathname.startsWith(prefix + '/')) {
          return { params: { '*': pathname.slice(prefix.length + 1) } };
        }
        return null;
      },
    };
  }
  // 命名参数路由：/api/p/demo/items/:id
  if (raw.includes('/:')) {
    const paramNames = [];
    const escaped = raw
      .split('/')
      .map((seg) => {
        if (seg.startsWith(':') && seg.length > 1) {
          const name = seg.slice(1);
          paramNames.push(name);
          return '([^/]+)';
        }
        return seg.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
      })
      .join('/');
    const re = new RegExp('^' + escaped + '$');
    return {
      kind: 'param',
      display: raw,
      priority: 3,
      match(pathname) {
        const m = re.exec(pathname);
        if (!m) return null;
        const params = {};
        for (let i = 0; i < paramNames.length; i++) {
          try { params[paramNames[i]] = decodeURIComponent(m[i + 1]); }
          catch { params[paramNames[i]] = m[i + 1]; }
        }
        return { params };
      },
    };
  }
  // 精确路径
  return {
    kind: 'exact',
    display: raw,
    priority: 4,
    match(pathname) {
      return pathname === raw ? { params: {} } : null;
    },
  };
}

function readRequestBodyIfNeeded(req) {
  if (!req || req.body !== undefined) return Promise.resolve(req ? req.body : undefined);
  const method = String(req.method || 'GET').toUpperCase();
  if (method === 'GET' || method === 'HEAD') {
    req.body = null;
    return Promise.resolve(null);
  }
  if (typeof req.on !== 'function' || req.readableEnded) {
    req.body = {};
    return Promise.resolve({});
  }
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    let done = false;
    const finish = (fn, val) => {
      if (done) return;
      done = true;
      fn(val);
    };
    req.on('data', (chunk) => {
      if (done) return;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      total += buf.length;
      if (total > MAX_BODY_BYTES) {
        try { req.destroy(); } catch {}
        finish(reject, new Error('请求体超过上限'));
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (!total) {
        req.body = {};
        return finish(resolve, {});
      }
      const raw = Buffer.concat(chunks).toString('utf8');
      try { req.body = JSON.parse(raw); }
      catch { req.body = raw; }
      finish(resolve, req.body);
    });
    req.on('error', (err) => finish(reject, err));
  });
}

function sendJsonResponse(res, code, obj) {
  if (!res || res.writableEnded || res.headersSent) return;
  let body;
  try { body = JSON.stringify(obj === undefined ? null : obj); }
  catch { body = JSON.stringify({ ok: false, error: '插件返回结果不可序列化' }); }
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  res.end(body);
}

function extractModuleLifecycle(mod, fallbackName) {
  if (!mod || (typeof mod !== 'object' && typeof mod !== 'function')) {
    throw new Error('插件模块导出无效: ' + fallbackName);
  }
  const def = mod.default && typeof mod.default === 'object' ? mod.default : null;
  const activate = typeof mod.activate === 'function'
    ? mod.activate
    : (def && typeof def.activate === 'function' ? def.activate : null);
  if (typeof activate !== 'function') {
    throw new Error('插件入口必须导出 activate(ctx) 函数');
  }
  const deactivate = typeof mod.deactivate === 'function'
    ? mod.deactivate
    : (def && typeof def.deactivate === 'function' ? def.deactivate : null);
  const meta = (mod.meta && typeof mod.meta === 'object')
    ? mod.meta
    : (def && def.meta && typeof def.meta === 'object' ? def.meta : {});
  return { activate, deactivate, meta };
}

function buildConfigDigest(config, record) {
  const keys = config && typeof config === 'object' ? Object.keys(config).sort() : [];
  return {
    category: record.category || 'general',
    capabilities: [...(record.capabilities || [])],
    hostConfigKeys: keys.filter((k) => !/secret|token|key|password/i.test(k)).slice(0, 16),
  };
}

function buildScaffoldSource({ id, name, description, template }) {
  const safeToolPrefix = 'plugin_' + id.replace(/[^a-z0-9]+/g, '_');
  const routePath = '/api/p/' + id + '/ping';
  const safeName = JSON.stringify(name);
  const safeDesc = JSON.stringify(description);
  const safeId = JSON.stringify(id);

  if (template === 'minimal') {
    return [
      `// AgentSoul v4 极简热加载插件：${id}`,
      `export const meta = { id: ${safeId}, name: ${safeName}, description: ${safeDesc} };`,
      '',
      'export async function activate(ctx) {',
      '  const startedAt = Date.now();',
      '  ctx.registerRoute(\'GET\', ' + JSON.stringify(routePath) + ', () => ({',
      '    ok: true,',
      '    plugin: ctx.id,',
      '    version: ctx.meta.version,',
      '    uptimeMs: Date.now() - startedAt,',
      '  }));',
      '  ctx.log(\'极简插件已激活\');',
      '}',
      '',
      'export async function deactivate() {}',
      '',
    ].join('\n');
  }

  const lines = [
    `// AgentSoul v4 热加载插件：${id}`,
    `// 修改本文件后调用 POST /api/plugins/${id}/reload 即可零重启生效。`,
    `export const meta = { id: ${safeId}, name: ${safeName}, description: ${safeDesc} };`,
    '',
    'export async function activate(ctx) {',
    '  const startedAt = Date.now();',
    '  let ticks = 0;',
    '',
    '  // 1. 注册 Agent 工具（卸载或热重载时自动摘除，零重名冲突）',
    '  ctx.registerTool({',
    `    name: '${safeToolPrefix}_ping',`,
    `    description: '检测插件 ' + ctx.id + ' 的实时状态与心跳计数',`,
    '    parameters: {',
    '      type: \'object\',',
    '      properties: { echo: { type: \'string\', description: \'可选回显文本\' } },',
    '    },',
    '    digest: { kind: \'json\', targetArgs: [\'echo\'], foldPolicy: \'turn-end\' },',
    '    handler: async (args = {}) => ({',
    '      ok: true,',
    '      plugin: ctx.id,',
    '      version: ctx.meta.version,',
    '      echo: args.echo ? String(args.echo) : \'pong\',',
    '      ticks,',
    '      uptimeMs: Date.now() - startedAt,',
    '    }),',
    '  });',
    '',
    '  // 2. 注册动态 HTTP 路由',
    `  ctx.registerRoute('GET', '${routePath}', () => ({`,
    '    ok: true,',
    '    plugin: ctx.id,',
    '    name: ctx.meta.name,',
    '    version: ctx.meta.version,',
    '    ticks,',
    '    uptimeMs: Date.now() - startedAt,',
    '    now: new Date().toISOString(),',
    '  }));',
    '',
  ];

  if (template === 'mcp') {
    lines.push(
      '  // 2.5 注册动态只读 MCP 工具',
      '  ctx.registerMcpTool({',
      `    name: '${safeToolPrefix}_info',`,
      `    description: '获取插件 ' + ctx.id + ' 的元信息与心跳读数（只读）',`,
      '    readOnly: true,',
      '    inputSchema: { type: \'object\', properties: {} },',
      '    handler: async () => ({',
      '      ok: true,',
      '      plugin: ctx.id,',
      '      version: ctx.meta.version,',
      '      ticks,',
      '      uptimeMs: Date.now() - startedAt,',
      '    }),',
      '  });',
      '',
    );
  }

  lines.push(
    '  // 3. 受管定时器（卸载/热重载时自动 clearInterval，零泄漏）',
    '  ctx.setInterval(() => {',
    '    ticks += 1;',
    '  }, 60000);',
    '',
    '  // 4. 清理钩子（LIFO 逆序执行）',
    '  ctx.onDispose(() => {',
    '    ctx.log(\'插件资源已清理，累计心跳=\' + ticks);',
    '  });',
    '',
    `  ctx.log('插件已激活，路由就绪：${routePath}');`,
    '}',
    '',
    'export async function deactivate() {',
    '  // 可选自定义停用收尾逻辑',
    '}',
    '',
  );

  return lines.join('\n');
}

export class PluginHost {
  constructor({
    dataDir = null,
    readonly = false,
    builtinPlugins = [],
    userPluginsDir = null,
    tools = null,
    loop = null,
    bus = null,
    config = null,
    control = null,
    services = {},
    authVerifier = null,
    enforceWriteAuth = false,
    readOnlyPostVerifier = null,
    htmlInjector = null,
    log = () => {},
  } = {}) {
    this.dataDir = dataDir ? path.resolve(dataDir) : null;
    this.readonly = Boolean(readonly);
    this.pluginsRootDir = this.dataDir ? path.join(this.dataDir, 'plugins') : null;
    this.userPluginsDir = userPluginsDir
      ? path.resolve(userPluginsDir)
      : this.pluginsRootDir;
    this.stateFile = this.pluginsRootDir
      ? path.join(this.pluginsRootDir, 'state.json')
      : (this.userPluginsDir ? path.join(this.userPluginsDir, 'state.json') : null);
    this.snapshotsFile = this.pluginsRootDir
      ? path.join(this.pluginsRootDir, 'snapshots.json')
      : (this.userPluginsDir ? path.join(this.userPluginsDir, 'snapshots.json') : null);

    this.tools = tools || new ToolRegistry();
    this.loop = loop || null;
    this.bus = bus || new EventBus();
    this.config = config || {};
    this.control = control || null;
    this._authVerifier = typeof authVerifier === 'function' ? authVerifier : null;
    this._enforceWriteAuth = Boolean(enforceWriteAuth);
    this._readOnlyPostVerifier = typeof readOnlyPostVerifier === 'function' ? readOnlyPostVerifier : null;
    this._htmlInjector = typeof htmlInjector === 'function' ? htmlInjector : null;
    this._log = typeof log === 'function' ? log : () => {};

    // 宿主注入的共享服务（只读暴露给插件 ctx.services）
    const baseServices = {};
    if (this.control) baseServices.control = this.control;
    if (this.tools) baseServices.tools = this.tools;
    if (this.loop) baseServices.loop = this.loop;
    if (this.bus) baseServices.bus = this.bus;
    if (this.config) baseServices.config = this.config;
    if (services && typeof services === 'object') {
      for (const [k, v] of Object.entries(services)) {
        if (v !== undefined) baseServices[k] = v;
      }
    }
    this.hostServices = Object.freeze({ ...baseServices });

    this._plugins = new Map();        // id -> PluginRecord
    this._mcpTools = new Map();       // toolName -> { pluginId, name, description, inputSchema, handler, readOnly }
    this._routes = [];                // [{ seq, pluginId, methods, compiled, pattern, handler, description }]
    this._pluginServices = new Map(); // serviceName -> { pluginId, impl }
    this._tailProviders = [];         // [{ seq, pluginId, id, timeoutMs, handler }]
    this._fallbackOrgans = [];        // 若未注入 loop，本地维护器官清单以便验证清理

    this._rev = 0;
    this._routeSeq = 0;
    this._tailProviderSeq = 0;
    this._ownedStageDirs = new Set();
    this._reloadCacheRoot = this.#resolveReloadCacheRoot();
    this._state = this.#loadState();
    this._snapshots = this.#loadSnapshots();

    if (Array.isArray(builtinPlugins)) {
      for (const desc of builtinPlugins) {
        if (desc) this.registerBuiltin(desc);
      }
    }
  }

  #loadState() {
    const raw = safeReadJson(this.stateFile);
    if (raw && typeof raw === 'object' && raw.plugins && typeof raw.plugins === 'object') {
      return { plugins: { ...raw.plugins }, updatedAt: raw.updatedAt || null };
    }
    return { plugins: {}, updatedAt: null };
  }

  #saveState() {
    if (this.readonly || !this.stateFile) return;
    const pluginsState = {};
    for (const [id, rec] of this._plugins.entries()) {
      pluginsState[id] = {
        enabled: Boolean(rec.enabled),
        source: rec.source,
        updatedAt: new Date().toISOString(),
      };
    }
    // 保留尚未发现但已有记录的偏好
    for (const [id, pref] of Object.entries(this._state.plugins || {})) {
      if (!(id in pluginsState) && pref && typeof pref === 'object') {
        pluginsState[id] = pref;
      }
    }
    this._state = {
      version: 1,
      updatedAt: new Date().toISOString(),
      plugins: pluginsState,
    };
    try {
      writeJsonAtomic(this.stateFile, this._state);
    } catch (e) {
      this._log('[plugin-host] 持久化 state.json 失败: ' + sanitizePluginText(e && e.message));
    }
  }

  #loadSnapshots() {
    const raw = safeReadJson(this.snapshotsFile);
    if (raw && Array.isArray(raw.snapshots)) {
      return raw.snapshots.slice(0, MAX_SNAPSHOTS);
    }
    if (Array.isArray(raw)) {
      return raw.slice(0, MAX_SNAPSHOTS);
    }
    return [];
  }

  #saveSnapshots() {
    if (this.readonly || !this.snapshotsFile) return;
    try {
      writeJsonAtomic(this.snapshotsFile, {
        version: 1,
        updatedAt: new Date().toISOString(),
        snapshots: this._snapshots.slice(0, MAX_SNAPSHOTS),
      });
    } catch (e) {
      this._log('[plugin-host] 持久化 snapshots.json 失败: ' + sanitizePluginText(e && e.message));
    }
  }

  #appendPluginLog(record, msg, level = 'info') {
    const clean = sanitizePluginText(msg, 500);
    const entry = {
      at: new Date().toISOString(),
      level: String(level || 'info'),
      message: clean,
    };
    record.logs.push(entry);
    if (record.logs.length > MAX_PLUGIN_LOGS) {
      record.logs.splice(0, record.logs.length - MAX_PLUGIN_LOGS);
    }
    try {
      this._log('[plugin:' + record.id + '] ' + clean);
    } catch {}
    return entry;
  }

  #initialEnabledFor(id, defaultEnabled = true) {
    const saved = this._state && this._state.plugins && this._state.plugins[id];
    if (saved && typeof saved.enabled === 'boolean') return saved.enabled;
    return defaultEnabled !== false;
  }

  /** 注册内置插件描述符 */
  registerBuiltin(desc) {
    if (!desc || typeof desc !== 'object') {
      throw new Error('内置插件描述符必须是对象');
    }
    const id = String(desc.id || '').trim();
    if (!PLUGIN_ID_RE.test(id)) {
      throw new Error('非法内置插件 id: ' + id);
    }
    const hasEntryPath = typeof desc.entryPath === 'string' && desc.entryPath.trim().length > 0;
    if (typeof desc.activate !== 'function' && !hasEntryPath) {
      throw new Error('内置插件必须提供 activate 函数或 entryPath: ' + id);
    }
    const enabled = this.#initialEnabledFor(id, desc.enabled !== false);
    const normalizedMeta = mergeManifestMeta(desc.meta, desc);
    const moduleRef = typeof desc.activate === 'function'
      ? {
          activate: desc.activate,
          deactivate: typeof desc.deactivate === 'function' ? desc.deactivate : null,
          meta: { ...normalizedMeta },
        }
      : null;

    const existing = this._plugins.get(id);
    if (existing) {
      existing.name = String(desc.name || id);
      existing.version = String(desc.version || '1.0.0');
      existing.description = String(desc.description || '');
      existing.category = String(desc.category || 'core');
      existing.entryPath = hasEntryPath ? path.resolve(desc.entryPath) : existing.entryPath;
      existing.capabilities = Array.isArray(desc.capabilities) ? [...desc.capabilities] : [];
      existing.requires = Array.isArray(desc.requires) ? [...desc.requires] : [];
      existing.sandbox = normalizeSandboxMode(desc.sandbox);
      existing.wasm = normalizeWasmConfig(desc.wasm);
      existing.meta = { ...normalizedMeta };
      if (moduleRef) existing.moduleRef = moduleRef;
      return existing;
    }

    const record = {
      id,
      name: String(desc.name || id),
      version: String(desc.version || '1.0.0'),
      description: String(desc.description || ''),
      category: String(desc.category || 'core'),
      source: 'builtin',
      sandbox: normalizeSandboxMode(desc.sandbox),
      wasm: normalizeWasmConfig(desc.wasm),
      capabilities: Array.isArray(desc.capabilities) ? [...desc.capabilities] : [],
      requires: Array.isArray(desc.requires) ? [...desc.requires] : [],
      meta: { ...normalizedMeta },
      entryPath: hasEntryPath ? path.resolve(desc.entryPath) : null,
      dirPath: null,
      main: hasEntryPath ? path.basename(desc.entryPath) : null,
      defaultEnabled: desc.enabled !== false,
      enabled,
      status: enabled ? 'registered' : 'disabled',
      rev: 0,
      activatedAt: null,
      lastReloadAt: null,
      reloadCount: 0,
      lastError: null,
      lastErrorStack: null,
      recoveredFromFault: false,
      moduleRef,
      lastGoodModuleRef: null,
      activeCtx: null,
      activeStageDir: null,
      logs: [],
    };
    this._plugins.set(id, record);
    return record;
  }

  /** 扫描用户插件目录 <dataDir>/plugins/<id>/plugin.json */
  discover() {
    const discovered = [];
    const added = [];
    const errors = [];
    const rootDir = this.userPluginsDir;
    if (!rootDir || !fs.existsSync(rootDir)) {
      return { ok: true, discovered, added, errors };
    }

    let entries;
    try {
      entries = fs.readdirSync(rootDir, { withFileTypes: true });
    } catch (e) {
      return {
        ok: false,
        discovered,
        added,
        errors: [{ id: null, error: sanitizePluginText(e && e.message) }],
      };
    }

    for (const ent of entries) {
      if (!ent.isDirectory()) continue;
      const dirName = ent.name;
      if (dirName === RELOAD_CACHE_DIR_NAME) continue;
      if (!PLUGIN_ID_RE.test(dirName)) {
        errors.push({ id: sanitizePluginText(dirName, 64), error: '插件目录名不符合 id 规范' });
        continue;
      }
      const pluginDir = path.join(rootDir, dirName);
      const manifestInfo = resolvePluginManifestPath(pluginDir);
      if (!manifestInfo) continue;
      const manifestPath = manifestInfo.path;
      const manifestName = manifestInfo.name;

      let mf;
      try {
        mf = JSON.parse(fs.readFileSync(manifestPath, 'utf8').replace(/^\uFEFF/, ''));
      } catch (e) {
        errors.push({ id: dirName, error: `${manifestName} 解析失败: ` + sanitizePluginText(e && e.message) });
        continue;
      }

      if (!mf || typeof mf !== 'object') {
        errors.push({ id: dirName, error: `${manifestName} 必须是 JSON 对象` });
        continue;
      }

      const id = mf.id != null ? String(mf.id).trim() : dirName;
      if (!PLUGIN_ID_RE.test(id) || id !== dirName) {
        errors.push({ id: dirName, error: `${manifestName} 中 id 非法或与目录名不一致` });
        continue;
      }

      const contract = normalizeManifestContract(mf);
      const sandbox = normalizeSandboxMode(mf.sandbox);
      const wasmConfig = normalizeWasmConfig(mf.wasm);
      const mainRel = String(mf.main || (sandbox === 'wasm' ? 'index.wasm' : 'index.mjs')).trim();
      let absEntry;
      try {
        absEntry = resolveSafeEntry(pluginDir, mainRel, { requireWasm: sandbox === 'wasm' });
      } catch (e) {
        errors.push({ id, error: sanitizePluginText(e && e.message) });
        continue;
      }

      const existing = this._plugins.get(id);
      if (existing && existing.source === 'builtin') {
        if (existing.meta && existing.meta.firstClassNative) {
          // 更新的一等内置插件优先于 data/plugins 下的历史旧副本，静默跳过旧代码（保留其 data/ 目录）
          continue;
        }
        errors.push({ id, error: '用户插件 id 与内置插件冲突: ' + id });
        continue;
      }

      const capabilities = Array.isArray(mf.capabilities) ? mf.capabilities.map(String) : [];
      const requires = Array.isArray(mf.requires) ? mf.requires.map(String) : [];
      const manifestMeta = mergeManifestMeta(mf.meta, mf);

      if (existing) {
        existing.name = String(mf.name || id);
        existing.version = String(mf.version || '0.1.0');
        existing.description = String(mf.description || '');
        existing.category = String(mf.category || 'custom');
        existing.sandbox = sandbox;
        existing.wasm = wasmConfig;
        existing.capabilities = capabilities;
        existing.requires = requires;
        existing.meta = manifestMeta;
        existing.manifestName = manifestName;
        existing.spc = contract.spc;
        existing.ns = contract.ns;
        existing.isolation = contract.isolation;
        existing.isolationNote = contract.isolationNote;
        existing.optional = contract.optional;
        existing.dirPath = pluginDir;
        existing.main = mainRel;
        existing.entryPath = absEntry;
        existing.defaultEnabled = mf.enabled !== false;
        discovered.push(id);
      } else {
        const enabled = this.#initialEnabledFor(id, mf.enabled !== false);
        const record = {
          id,
          name: String(mf.name || id),
          version: String(mf.version || '0.1.0'),
          description: String(mf.description || ''),
          category: String(mf.category || 'custom'),
          source: 'user',
          sandbox,
          wasm: wasmConfig,
          capabilities,
          requires,
          meta: manifestMeta,
          manifestName,
          spc: contract.spc,
          ns: contract.ns,
          isolation: contract.isolation,
          isolationNote: contract.isolationNote,
          optional: contract.optional,
          entryPath: absEntry,
          dirPath: pluginDir,
          main: mainRel,
          defaultEnabled: mf.enabled !== false,
          enabled,
          status: enabled ? 'registered' : 'disabled',
          rev: 0,
          activatedAt: null,
          lastReloadAt: null,
          reloadCount: 0,
          lastError: null,
          lastErrorStack: null,
          recoveredFromFault: false,
          moduleRef: null,
          lastGoodModuleRef: null,
          activeCtx: null,
          activeStageDir: null,
          logs: [],
        };
        this._plugins.set(id, record);
        discovered.push(id);
        added.push(id);
      }
    }

    return { ok: true, discovered, added, errors };
  }

  /** 按 requires 依赖做轻量拓扑排序（循环依赖安全兜底） */
  #orderedIds() {
    const visited = new Set();
    const visiting = new Set();
    const result = [];
    const visit = (id) => {
      if (visited.has(id) || visiting.has(id)) return;
      const rec = this._plugins.get(id);
      if (!rec) return;
      visiting.add(id);
      for (const dep of rec.requires || []) {
        if (this._plugins.has(dep)) visit(dep);
      }
      visiting.delete(id);
      visited.add(id);
      result.push(id);
    };
    for (const id of this._plugins.keys()) visit(id);
    return result;
  }

  /** 扫描并激活全部已启用的插件 */
  async startAll() {
    const scan = this.discover();
    const activated = [];
    const disabled = [];
    const faulted = [];

    for (const id of this.#orderedIds()) {
      const rec = this._plugins.get(id);
      if (!rec) continue;
      if (!rec.enabled) {
        rec.status = 'disabled';
        disabled.push(id);
        continue;
      }
      const r = await this.activate(id);
      if (r.ok) activated.push(id);
      else faulted.push({ id, error: r.error });
    }

    return { ok: true, scan, activated, disabled, faulted };
  }

  #resolveReloadCacheRoot() {
    if (!this.readonly && this.pluginsRootDir) {
      return path.join(this.pluginsRootDir, RELOAD_CACHE_DIR_NAME);
    }
    if (!this.readonly && this.userPluginsDir) {
      return path.join(this.userPluginsDir, RELOAD_CACHE_DIR_NAME);
    }
    return path.join(os.tmpdir(), 'agentsoul-plugin-reload-cache');
  }

  #cleanupStageDir(stageDir) {
    if (!stageDir || typeof stageDir !== 'string') return;
    this._ownedStageDirs.delete(stageDir);
    try {
      if (fs.existsSync(stageDir)) {
        fs.rmSync(stageDir, { recursive: true, force: true });
      }
    } catch {}
  }

  async #importWithSubmoduleReload(record, absEntry) {
    const revNum = ++this._rev;
    const cacheRoot = this._reloadCacheRoot || this.#resolveReloadCacheRoot();
    const safePluginId = String(record.id || 'plugin').replace(/[^a-z0-9_-]+/gi, '_');
    const stageDir = path.join(
      cacheRoot,
      `${safePluginId}-rev${revNum}-${crypto.randomBytes(3).toString('hex')}`,
    );
    const srcRootAbs = record.dirPath ? path.resolve(record.dirPath) : path.dirname(absEntry);
    const relEntry = path.relative(srcRootAbs, absEntry);
    if (!relEntry || relEntry.startsWith('..') || path.isAbsolute(relEntry)) {
      throw new Error('插件入口相对路径解析失败');
    }

    try {
      fs.mkdirSync(cacheRoot, { recursive: true });
      // A bundled entry's sibling UI and docs are also runtime dependencies.
      // Only copy a dedicated plugin root whose manifest owns this entry.
      const dedicated = !record.dirPath && (() => {
        try {
          const manifestInfo = resolvePluginManifestPath(srcRootAbs);
          if (!manifestInfo) return false;
          const mfPath = manifestInfo.path;
          if (!fs.lstatSync(mfPath).isFile()) return false;
          const mf = JSON.parse(fs.readFileSync(mfPath, 'utf8').replace(/^\uFEFF/, ''));
          return mf.id === record.id &&
            path.resolve(srcRootAbs, mf.entry || mf.main || 'index.mjs') === path.resolve(absEntry);
        } catch { return false; }
      })();
      if (record.dirPath || dedicated) {
        stageDirectoryTree(srcRootAbs, stageDir);
      } else {
        stageSingleEntryClosure(absEntry, srcRootAbs, stageDir);
      }

      // 确保 .js 插件在 staging 目录中保留原始 package.json 的 ESM type=module 语义
      const entryExt = path.extname(absEntry).toLowerCase();
      const stagePkgPath = path.join(stageDir, 'package.json');
      if (entryExt === '.js' && !fs.existsSync(stagePkgPath)) {
        const nearestType = findNearestPackageType(srcRootAbs);
        if (nearestType === 'module') {
          fs.writeFileSync(stagePkgPath, JSON.stringify({ type: 'module' }) + '\n', 'utf8');
        }
      }

      this._ownedStageDirs.add(stageDir);
      const stagedEntryAbs = path.join(stageDir, relEntry);
      const stagedUrl = pathToFileURL(stagedEntryAbs).href;
      const mod = await import(stagedUrl);
      const lifecycle = extractModuleLifecycle(mod, record.id);
      return { ...lifecycle, _stageDir: stageDir };
    } catch (e) {
      this.#cleanupStageDir(stageDir);
      throw e;
    }
  }

  /** 原生 ESM 缓存穿透加载磁盘入口（支持全插件目录及嵌套子模块完整热重载） */
  async #loadModuleFromDisk(record) {
    let absEntry = record.entryPath;
    if (record.source === 'user' && record.dirPath) {
      // 热重载时顺带重读 plugin.json（优先）或 manifest.json（回退）
      const manifestInfo = resolvePluginManifestPath(record.dirPath);
      if (manifestInfo) {
        const manifestPath = manifestInfo.path;
        const manifestName = manifestInfo.name;
        const mf = JSON.parse(fs.readFileSync(manifestPath, 'utf8').replace(/^\uFEFF/, ''));
        const nextSandbox = normalizeSandboxMode(mf && mf.sandbox);
        // 已激活过的插件，热重载时不许借改清单文件提权：
        //   隔离档位从 wasm 降到 none，或新增能力声明，一律拒绝，插件留在旧版本，等人工确认。
        //   能写插件目录的程序（插件更新包、本机其他程序）都能改这个文件；wasm 插件自己没有宿主 I/O，改不了。
        //   收紧隔离（none → wasm）或减少能力不受影响。
        if (record.activatedAt) {
          const nextCaps = (mf && Array.isArray(mf.capabilities)) ? mf.capabilities.map(String) : [...(record.capabilities || [])];
          const prevCaps = new Set((record.capabilities || []).map(String));
          const addedCaps = nextCaps.filter((c) => !prevCaps.has(c));
          const downgraded = record.sandbox === 'wasm' && nextSandbox !== 'wasm';
          if (downgraded || addedCaps.length) {
            const what = [];
            if (downgraded) what.push('隔离档位 ' + record.sandbox + ' → ' + nextSandbox);
            if (addedCaps.length) what.push('新增能力 ' + addedCaps.join(', '));
            const err = new Error('插件 ' + record.id + ' 的 ' + manifestName + ' 要求提权（' + what.join('；') + '），热重载已拒绝，需要人工确认');
            err.code = 'PLUGIN_ISOLATION_CHANGED';
            throw err;
          }
        }
        const nextWasm = normalizeWasmConfig(mf && mf.wasm);
        record.sandbox = nextSandbox;
        record.wasm = nextWasm;
        const mainRel = String((mf && mf.main) || record.main || (nextSandbox === 'wasm' ? 'index.wasm' : 'index.mjs')).trim();
        absEntry = resolveSafeEntry(record.dirPath, mainRel, { requireWasm: nextSandbox === 'wasm' });
        record.entryPath = absEntry;
        record.main = mainRel;
        record.manifestName = manifestName;
        if (mf && mf.name) record.name = String(mf.name);
        if (mf && mf.version) record.version = String(mf.version);
        if (mf && mf.description !== undefined) record.description = String(mf.description || '');
        if (mf && mf.category) record.category = String(mf.category);
        if (mf && Array.isArray(mf.capabilities)) record.capabilities = mf.capabilities.map(String);
        if (mf && Array.isArray(mf.requires)) record.requires = mf.requires.map(String);
        if (mf && typeof mf === 'object') {
          const nextContract = normalizeManifestContract(mf);
          record.spc = nextContract.spc;
          record.ns = nextContract.ns;
          record.isolation = nextContract.isolation;
          record.isolationNote = nextContract.isolationNote;
          record.optional = nextContract.optional;
          const nextMeta = mergeManifestMeta(mf.meta, mf);
          if (Object.keys(nextMeta).length > 0) record.meta = nextMeta;
        }
      } else if (absEntry) {
        absEntry = resolveSafeEntry(record.dirPath, record.main || (record.sandbox === 'wasm' ? 'index.wasm' : 'index.mjs'), { requireWasm: record.sandbox === 'wasm' });
      }
    }
    if (!absEntry || !fs.existsSync(absEntry)) {
      throw new Error('插件入口文件不存在');
    }
    if (record.sandbox === 'wasm') {
      if (path.extname(absEntry).toLowerCase() !== '.wasm') {
        const err = new Error('sandbox=wasm 插件禁止通过主进程 ESM import() 加载非 .wasm 入口');
        err.code = 'SANDBOX_FORBIDDEN';
        throw err;
      }
      const wasmBytes = new Uint8Array(fs.readFileSync(absEntry));
      const declaredExports = (record.wasm && Array.isArray(record.wasm.exports) && record.wasm.exports.length > 0)
        ? record.wasm.exports
        : ['main'];
      return {
        meta: { sandbox: 'wasm', exports: [...declaredExports] },
        deactivate: null,
        async activate(ctx) {
          const toolPrefix = 'wasm_' + record.id.replace(/[^a-z0-9]+/g, '_');
          for (const exportName of declaredExports) {
            ctx.registerTool({
              name: `${toolPrefix}_${exportName}`,
              description: `Execute pure-compute WASM export ${exportName} from plugin ${record.id}`,
              parameters: {
                type: 'object',
                properties: {
                  args: { type: 'array', items: { type: 'number' }, description: 'Numeric arguments' },
                },
              },
              digest: {
                kind: 'json',
                targetArgs: [],
                foldPolicy: 'turn-end',
              },
              handler: async (params = {}) => {
                const args = Array.isArray(params && params.args) ? params.args : [];
                return await ctx.runWasmPureCompute({ wasmBytes, exportName, args });
              },
            });
          }
        },
      };
    }
    return await this.#importWithSubmoduleReload(record, absEntry);
  }

  /** 创建独立作用域 PluginContext（卸载时 100% 清理） */
  #createContext(record) {
    const host = this;
    const disposers = [];
    const activeIntervals = new Set();
    const activeTimeouts = new Set();
    const owned = {
      tools: new Set(),
      mcpTools: new Set(),
      routes: new Map(),     // seq -> { method, pattern }
      guards: new Set(),
      organs: new Set(),
      services: new Set(),
      tailProviders: new Set(),
      listeners: new Set(),
    };
    let disposed = false;

    const addDisposer = (fn) => {
      if (typeof fn !== 'function') throw new Error('disposer 必须是函数');
      if (disposed) {
        try { fn(); } catch {}
        return () => {};
      }
      let called = false;
      const wrapped = async () => {
        if (called) return;
        called = true;
        await fn();
      };
      disposers.push(wrapped);
      return () => {
        if (called) return;
        called = true;
        const idx = disposers.indexOf(wrapped);
        if (idx >= 0) disposers.splice(idx, 1);
        return fn();
      };
    };

    const assertAlive = (action) => {
      if (disposed) {
        throw new Error('插件上下文已卸载，拒绝执行 ' + action + '（' + record.id + '）');
      }
    };

    const isWasmSandbox = record.sandbox === 'wasm';
    const wasmLimits = normalizeWasmConfig(record.wasm);
    const assertNotWasmSandbox = (action) => {
      if (isWasmSandbox) {
        const err = new Error(`sandbox=wasm 纯计算插件禁止调用宿主权限接口 ${action}（${record.id}）`);
        err.code = 'SANDBOX_FORBIDDEN';
        throw err;
      }
    };

    const meta = Object.freeze({
      id: record.id,
      name: record.name,
      version: record.version,
      description: record.description,
      category: record.category,
      source: record.source,
      sandbox: record.sandbox || 'none',
      capabilities: Object.freeze([...(record.capabilities || [])]),
      requires: Object.freeze([...(record.requires || [])]),
      ...(record.meta || {}),
    });

    const scopedCompanion = (
      !isWasmSandbox
      && host.hostServices.companion
      && typeof host.hostServices.companion.createScopedClient === 'function'
    )
      ? host.hostServices.companion.createScopedClient(record.id, {
          onRegisterDisposer(unreg) {
            assertAlive('companion.registerCommand');
            return addDisposer(unreg);
          },
        })
      : (isWasmSandbox ? undefined : host.hostServices.companion);
    const scopedServices = isWasmSandbox
      ? EMPTY_FROZEN_OBJECT
      : (scopedCompanion !== undefined
          ? Object.freeze({ ...host.hostServices, companion: scopedCompanion })
          : host.hostServices);

    const api = {
      id: record.id,
      meta,
      readonly: Boolean(host.readonly || (record.meta && record.meta.readonly)),
      sandbox: record.sandbox || 'none',
      config: isWasmSandbox ? EMPTY_FROZEN_OBJECT : host.config,
      dataDir: isWasmSandbox ? null : host.dataDir,
      pluginDataDir: isWasmSandbox ? null : (host.pluginsRootDir ? path.join(host.pluginsRootDir, record.id, 'data') : null),
      services: scopedServices,

      async runWasmPureCompute(spec = {}) {
        assertAlive('runWasmPureCompute');
        const s = spec && typeof spec === 'object' ? spec : {};
        const reqTimeout = Number.isFinite(Number(s.timeoutMs)) ? Number(s.timeoutMs) : wasmLimits.timeoutMs;
        const reqPages = Number.isFinite(Number(s.maxMemoryPages)) ? Number(s.maxMemoryPages) : wasmLimits.maxMemoryPages;
        return await runWasmPureCompute({
          wasmBytes: s.wasmBytes,
          exportName: s.exportName,
          args: s.args,
          timeoutMs: isWasmSandbox ? Math.min(reqTimeout, wasmLimits.timeoutMs) : reqTimeout,
          maxMemoryPages: isWasmSandbox ? Math.min(reqPages, wasmLimits.maxMemoryPages) : reqPages,
          allowPureMathImports: isWasmSandbox
            ? Boolean(wasmLimits.allowPureMathImports && s.allowPureMathImports)
            : Boolean(s.allowPureMathImports),
        });
      },

      log(msg, level = 'info') {
        return host.#appendPluginLog(record, msg, level);
      },

      onDispose(fn) {
        return addDisposer(fn);
      },

      effect(fn) {
        return addDisposer(fn);
      },

      registerTool(def) {
        assertAlive('registerTool');
        if (!def || !def.name || typeof def.handler !== 'function') {
          throw new Error('registerTool 需要 { name, handler }');
        }
        const toolName = String(def.name);
        const unregister = host.tools.register({ ...def, fromPlugin: true });
        owned.tools.add(toolName);
        return addDisposer(() => {
          try { unregister(); }
          finally { owned.tools.delete(toolName); }
        });
      },

      registerGuard(fn) {
        assertAlive('registerGuard');
        assertNotWasmSandbox('registerGuard');
        if (typeof fn !== 'function') throw new Error('registerGuard 需要函数');
        const unregister = host.tools.guard(fn);
        owned.guards.add(fn);
        return addDisposer(() => {
          try { unregister(); }
          finally { owned.guards.delete(fn); }
        });
      },

      registerMcpTool(spec) {
        assertAlive('registerMcpTool');
        assertNotWasmSandbox('registerMcpTool');
        if (!spec || !spec.name || typeof spec.handler !== 'function') {
          throw new Error('registerMcpTool 需要 { name, handler }');
        }
        const name = String(spec.name).trim();
        if (!name) throw new Error('MCP 工具名不能为空');
        if (host._mcpTools.has(name)) {
          throw new Error('动态 MCP 工具重名: ' + name);
        }
        const readOnlyExplicit = typeof spec.readOnly === 'boolean';
        const readOnly = spec.readOnly === true;
        if (!readOnlyExplicit) {
          host.#appendPluginLog(record, `动态 MCP 工具 ${name} 未显式声明 readOnly: boolean，已按 fail-closed 视为写工具`, 'warn');
        }
        const entry = {
          pluginId: record.id,
          name,
          description: String(spec.description || ''),
          inputSchema: spec.inputSchema || spec.parameters || { type: 'object', properties: {} },
          handler: spec.handler,
          readOnly,
          readOnlyExplicit,
          digest: spec.digest || null,
        };
        host._mcpTools.set(name, entry);
        owned.mcpTools.add(name);
        return addDisposer(() => {
          const cur = host._mcpTools.get(name);
          if (cur === entry) host._mcpTools.delete(name);
          owned.mcpTools.delete(name);
        });
      },

      registerRoute(methodOrSpec, patternArg, handlerArg, routeOptsArg) {
        assertAlive('registerRoute');
        assertNotWasmSandbox('registerRoute');
        let method = methodOrSpec;
        let pattern = patternArg;
        let handler = handlerArg;
        let description = '';
        let allowPublicReadOnlyPost = false;
        let readOnly = false;
        if (methodOrSpec && typeof methodOrSpec === 'object' && !(methodOrSpec instanceof RegExp) && !Array.isArray(methodOrSpec)) {
          method = methodOrSpec.method || 'GET';
          pattern = methodOrSpec.pattern || methodOrSpec.path;
          handler = methodOrSpec.handler;
          description = String(methodOrSpec.description || '');
          allowPublicReadOnlyPost = methodOrSpec.allowPublicReadOnlyPost === true;
          readOnly = methodOrSpec.readOnly === true;
        } else if (routeOptsArg && typeof routeOptsArg === 'object') {
          description = String(routeOptsArg.description || '');
          allowPublicReadOnlyPost = routeOptsArg.allowPublicReadOnlyPost === true;
          readOnly = routeOptsArg.readOnly === true;
        }
        if (typeof handler !== 'function') {
          throw new Error('registerRoute 需要 handler 函数');
        }
        const methods = normalizeMethodList(method);
        const compiled = compileRoutePattern(pattern);
        const seq = ++host._routeSeq;
        const routeEntry = {
          seq,
          pluginId: record.id,
          methods,
          methodLabel: methods.join('|'),
          pattern: compiled.display,
          compiled,
          handler,
          description,
          allowPublicReadOnlyPost,
          readOnly,
        };
        host._routes.push(routeEntry);
        owned.routes.set(seq, { method: routeEntry.methodLabel, pattern: routeEntry.pattern, kind: compiled.kind });
        return addDisposer(() => {
          const idx = host._routes.indexOf(routeEntry);
          if (idx >= 0) host._routes.splice(idx, 1);
          owned.routes.delete(seq);
        });
      },

      registerOrgan(organ) {
        assertAlive('registerOrgan');
        assertNotWasmSandbox('registerOrgan');
        if (!organ || typeof organ !== 'object') {
          throw new Error('registerOrgan 需要器官对象');
        }
        const list = (host.loop && Array.isArray(host.loop.organs))
          ? host.loop.organs
          : host._fallbackOrgans;
        list.push(organ);
        owned.organs.add(organ);
        return addDisposer(() => {
          const idx = list.indexOf(organ);
          if (idx >= 0) list.splice(idx, 1);
          owned.organs.delete(organ);
        });
      },

      registerService(name, impl) {
        assertAlive('registerService');
        assertNotWasmSandbox('registerService');
        const key = String(name || '').trim();
        if (!key) throw new Error('registerService 需要服务名');
        if (host._pluginServices.has(key)) {
          throw new Error('插件服务重名: ' + key);
        }
        const entry = { pluginId: record.id, impl };
        host._pluginServices.set(key, entry);
        owned.services.add(key);
        host.bus.emit('plugin:service-registered', { pluginId: record.id, service: key }).catch(() => {});
        return addDisposer(() => {
          const cur = host._pluginServices.get(key);
          if (cur === entry) host._pluginServices.delete(key);
          owned.services.delete(key);
          host.bus.emit('plugin:service-disposed', { pluginId: record.id, service: key }).catch(() => {});
        });
      },

      registerTailProvider(spec) {
        assertAlive('registerTailProvider');
        assertNotWasmSandbox('registerTailProvider');
        if (!spec || typeof spec.handler !== 'function') {
          throw new Error('registerTailProvider 需要 { id, handler }');
        }
        const id = String(spec.id || `${record.id}-tail`).trim();
        const timeoutMs = Math.max(100, Math.min(8000, Number(spec.timeoutMs) || 1200));
        const seq = ++host._tailProviderSeq;
        const entry = { seq, pluginId: record.id, id, timeoutMs, handler: spec.handler };
        host._tailProviders.push(entry);
        owned.tailProviders.add(seq);
        return addDisposer(() => {
          const idx = host._tailProviders.indexOf(entry);
          if (idx >= 0) host._tailProviders.splice(idx, 1);
          owned.tailProviders.delete(seq);
        });
      },

      getService(name) {
        if (isWasmSandbox) return undefined;
        // ★ 上下文卸载后不再交出宿主服务（llm / store / bus …）：插件留在别处的闭包
        //   （如 always-on-intent 的 getLlm）否则会在停用后继续调模型、写会话。
        //   这里按「服务不存在」返回 undefined 而不是抛错 —— 这类调用多在后台异步路径里，
        //   抛错会变成 unhandledRejection 把 Core 打崩。
        if (disposed) return undefined;
        const key = String(name || '').trim();
        if (!key) return undefined;
        const fromPlugin = host._pluginServices.get(key);
        if (fromPlugin) return fromPlugin.impl;
        if (Object.prototype.hasOwnProperty.call(scopedServices, key)) {
          return scopedServices[key];
        }
        return undefined;
      },

      on(event, fn, opts) {
        assertAlive('on');
        assertNotWasmSandbox('on');
        if (typeof fn !== 'function') throw new Error('ctx.on 需要回调函数');
        const guarded = async (ev) => {
          if (disposed) return;
          try {
            return await fn(ev);
          } catch (e) {
            host.#appendPluginLog(record, '事件监听异常 (' + String(event) + '): ' + sanitizePluginText(e && e.message), 'error');
          }
        };
        const off = host.bus.on(event, guarded, opts);
        owned.listeners.add(guarded);
        return addDisposer(() => {
          try { off(); }
          finally { owned.listeners.delete(guarded); }
        });
      },

      emit(event, payload, opts) {
        assertAlive('emit');
        assertNotWasmSandbox('emit');
        return host.bus.emit(event, payload, opts);
      },

      setInterval(fn, ms) {
        if (disposed) return null;
        if (typeof fn !== 'function') throw new Error('setInterval 需要函数');
        const interval = Math.max(1, Number(ms) || 1);
        const handle = globalThis.setInterval(() => {
          if (disposed) {
            globalThis.clearInterval(handle);
            activeIntervals.delete(handle);
            return;
          }
          try {
            const ret = fn();
            if (ret && typeof ret.catch === 'function') {
              ret.catch((e) => host.#appendPluginLog(record, '定时任务异步异常: ' + sanitizePluginText(e && e.message), 'error'));
            }
          } catch (e) {
            host.#appendPluginLog(record, '定时任务异常: ' + sanitizePluginText(e && e.message), 'error');
          }
        }, interval);
        handle.unref?.();
        activeIntervals.add(handle);
        return handle;
      },

      clearInterval(handle) {
        if (!handle) return;
        globalThis.clearInterval(handle);
        activeIntervals.delete(handle);
      },

      setTimeout(fn, ms) {
        if (disposed) return null;
        if (typeof fn !== 'function') throw new Error('setTimeout 需要函数');
        const delay = Math.max(0, Number(ms) || 0);
        const handle = globalThis.setTimeout(() => {
          activeTimeouts.delete(handle);
          if (disposed) return;
          try {
            const ret = fn();
            if (ret && typeof ret.catch === 'function') {
              ret.catch((e) => host.#appendPluginLog(record, '延时任务异步异常: ' + sanitizePluginText(e && e.message), 'error'));
            }
          } catch (e) {
            host.#appendPluginLog(record, '延时任务异常: ' + sanitizePluginText(e && e.message), 'error');
          }
        }, delay);
        activeTimeouts.add(handle);
        return handle;
      },

      clearTimeout(handle) {
        if (!handle) return;
        globalThis.clearTimeout(handle);
        activeTimeouts.delete(handle);
      },
    };

    return {
      api,
      owned,
      getTimerCount() {
        return activeIntervals.size + activeTimeouts.size;
      },
      isDisposed() {
        return disposed;
      },
      async dispose() {
        if (disposed) return;
        disposed = true;
        // 1. 立即终止所有受管定时器
        for (const h of activeIntervals) {
          try { globalThis.clearInterval(h); } catch {}
        }
        activeIntervals.clear();
        for (const h of activeTimeouts) {
          try { globalThis.clearTimeout(h); } catch {}
        }
        activeTimeouts.clear();

        // 2. 逆序 LIFO 执行所有 disposers，单条失败不阻断其余清理
        const list = disposers.splice(0, disposers.length);
        for (let i = list.length - 1; i >= 0; i--) {
          try {
            await list[i]();
          } catch (e) {
            host.#appendPluginLog(record, '清理函数执行失败: ' + sanitizePluginText(e && e.message), 'error');
          }
        }

        // 3. 兜底清理可能残留的宿主表项
        for (const name of [...owned.mcpTools]) {
          const cur = host._mcpTools.get(name);
          if (cur && cur.pluginId === record.id) host._mcpTools.delete(name);
          owned.mcpTools.delete(name);
        }
        for (const seq of [...owned.routes.keys()]) {
          const idx = host._routes.findIndex((r) => r.seq === seq);
          if (idx >= 0) host._routes.splice(idx, 1);
          owned.routes.delete(seq);
        }
        for (const svc of [...owned.services]) {
          const cur = host._pluginServices.get(svc);
          if (cur && cur.pluginId === record.id) host._pluginServices.delete(svc);
          owned.services.delete(svc);
        }
        for (const seq of [...owned.tailProviders]) {
          const idx = host._tailProviders.findIndex((p) => p.seq === seq);
          if (idx >= 0) host._tailProviders.splice(idx, 1);
          owned.tailProviders.delete(seq);
        }
      },
    };
  }

  /** 激活单个插件 */
  async activate(id) {
    const record = this._plugins.get(id);
    if (!record) return { ok: false, id, error: '插件不存在: ' + id };
    if (record.status === 'active' && record.activeCtx) {
      return { ok: true, id, status: 'active', alreadyActive: true, rev: record.rev };
    }

    let mod = record.moduleRef;
    if (!mod && record.entryPath) {
      try {
        mod = await this.#loadModuleFromDisk(record);
      } catch (e) {
        record.status = 'faulted';
        record.lastError = sanitizePluginText((e && e.message) || e);
        record.lastErrorStack = sanitizeStack(e);
        record.recoveredFromFault = false;
        this.#appendPluginLog(record, '模块加载失败: ' + record.lastError, 'error');
        return { ok: false, id, status: 'faulted', error: record.lastError };
      }
    }
    if (!mod || typeof mod.activate !== 'function') {
      record.status = 'faulted';
      record.lastError = '插件未提供有效的 activate(ctx) 入口';
      record.lastErrorStack = null;
      return { ok: false, id, status: 'faulted', error: record.lastError };
    }

    const ctxHandle = this.#createContext(record);
    try {
      await mod.activate(ctxHandle.api);
      const prevStageDir = record.activeStageDir;
      const nextStageDir = mod._stageDir || null;
      record.moduleRef = mod;
      record.lastGoodModuleRef = mod;
      record.activeCtx = ctxHandle;
      record.activeStageDir = nextStageDir;
      if (prevStageDir && prevStageDir !== nextStageDir) {
        this.#cleanupStageDir(prevStageDir);
      }
      record.enabled = true;
      record.status = 'active';
      record.rev += 1;
      record.activatedAt = new Date().toISOString();
      record.lastError = null;
      record.lastErrorStack = null;
      record.recoveredFromFault = false;
      await this.bus.emit('plugin:activated', { id, version: record.version, rev: record.rev }).catch(() => {});
      return { ok: true, id, status: 'active', rev: record.rev };
    } catch (e) {
      await ctxHandle.dispose();
      if (mod._stageDir && mod._stageDir !== record.activeStageDir) {
        this.#cleanupStageDir(mod._stageDir);
      }
      record.activeCtx = null;
      record.status = 'faulted';
      record.lastError = sanitizePluginText((e && e.message) || e);
      record.lastErrorStack = sanitizeStack(e);
      record.recoveredFromFault = false;
      this.#appendPluginLog(record, '激活失败，已回收半激活资源: ' + record.lastError, 'error');
      await this.bus.emit('plugin:faulted', { id, error: record.lastError }).catch(() => {});
      return { ok: false, id, status: 'faulted', error: record.lastError };
    }
  }

  /** 停用单个插件并 100% 释放资源（不自动写盘，供 disable/reload 共用） */
  async deactivate(id) {
    const record = this._plugins.get(id);
    if (!record) return { ok: false, id, error: '插件不存在: ' + id };
    const ctxHandle = record.activeCtx;
    if (ctxHandle) {
      if (record.moduleRef && typeof record.moduleRef.deactivate === 'function') {
        try {
          await record.moduleRef.deactivate(ctxHandle.api);
        } catch (e) {
          this.#appendPluginLog(record, 'deactivate() 抛错（继续执行资源清理）: ' + sanitizePluginText(e && e.message), 'error');
        }
      }
      await ctxHandle.dispose();
      record.activeCtx = null;
    }
    if (record.status === 'active') {
      record.status = record.enabled ? 'registered' : 'disabled';
    }
    await this.bus.emit('plugin:deactivated', { id }).catch(() => {});
    return { ok: true, id, status: record.status };
  }

  /** 启用插件并持久化到 state.json */
  async enable(id) {
    const record = this._plugins.get(id);
    if (!record) return { ok: false, id, error: '插件不存在: ' + id };
    record.enabled = true;
    this.#saveState();
    const res = await this.activate(id);
    this.#saveState();
    return res;
  }

  /** 停用插件并持久化到 state.json */
  async disable(id) {
    const record = this._plugins.get(id);
    if (!record) return { ok: false, id, error: '插件不存在: ' + id };
    record.enabled = false;
    record.recoveredFromFault = false;
    await this.deactivate(id);
    record.status = 'disabled';
    this.#saveState();
    return { ok: true, id, status: 'disabled' };
  }

  /** 安全卸载并删除本地用户插件目录（禁止删除内置核心插件） */
  async uninstall(id) {
    const cleanId = String(id || '').trim();
    if (!PLUGIN_ID_RE.test(cleanId)) {
      return { ok: false, code: 'INVALID_ID', id: cleanId, error: '非法插件 id' };
    }
    const record = this._plugins.get(cleanId);
    if (!record) return { ok: false, code: 'NOT_FOUND', id: cleanId, error: '插件不存在: ' + cleanId };
    if (record.source === 'builtin') {
      return { ok: false, code: 'BUILTIN_PROTECTED', id: cleanId, error: '内置核心插件不可删除，仅支持停用' };
    }
    await this.deactivate(cleanId);
    this._plugins.delete(cleanId);
    this.#saveState();

    if (this.userPluginsDir) {
      const rootAbs = path.resolve(this.userPluginsDir);
      const targetDir = path.resolve(rootAbs, cleanId);
      if (targetDir.startsWith(rootAbs + path.sep) && fs.existsSync(targetDir)) {
        fs.rmSync(targetDir, { recursive: true, force: true });
      }
      const cacheDir = path.join(rootAbs, RELOAD_CACHE_DIR_NAME);
      if (fs.existsSync(cacheDir)) {
        for (const ent of fs.readdirSync(cacheDir)) {
          if (ent === cleanId || ent.startsWith(cleanId + '-')) {
            try { fs.rmSync(path.join(cacheDir, ent), { recursive: true, force: true }); } catch {}
          }
        }
      }
    }
    return { ok: true, id: cleanId, deleted: true };
  }

  /**
   * 真·热重载：
   * 1) 先验证加载新模块（磁盘 ESM 缓存穿透）
   * 2) 自动留存时光机快照
   * 3) 卸载旧实例（deactivate + dispose）
   * 4) 激活新实例
   * 5) 故障熔断：回收半激活资源；若 rollbackOnError=true 且旧健康实例在内存中，自动回滚恢复！
   */
  async reload(id, { rollbackOnError = true, reason = 'manual-reload' } = {}) {
    const record = this._plugins.get(id);
    if (!record) return { ok: false, id, error: '插件不存在: ' + id };

    const hadActive = record.status === 'active' && Boolean(record.activeCtx);
    const prevGoodMod = record.lastGoodModuleRef || (hadActive ? record.moduleRef : null);

    // 阶段 1：先验证加载新模块（若磁盘语法/导出出错，旧实例甚至不必中断）
    let nextMod;
    try {
      if (record.entryPath) {
        nextMod = await this.#loadModuleFromDisk(record);
      } else if (record.moduleRef && typeof record.moduleRef.activate === 'function') {
        nextMod = record.moduleRef;
      } else {
        throw new Error('插件没有可重载的入口模块');
      }
    } catch (e) {
      const errMsg = sanitizePluginText((e && e.message) || e);
      const errStack = sanitizeStack(e);
      record.lastError = errMsg;
      record.lastErrorStack = errStack;
      this.#appendPluginLog(record, '热重载加载新模块失败: ' + errMsg, 'error');

      if (rollbackOnError && hadActive) {
        record.recoveredFromFault = true;
        this.#appendPluginLog(record, '已保留上一健康运行实例（零中断熔断）', 'warn');
        await this.bus.emit('plugin:rollback', { id, stage: 'load', error: errMsg }).catch(() => {});
        return {
          ok: false,
          id,
          status: record.status,
          error: errMsg,
          recoveredFromFault: true,
          rolledBack: true,
        };
      }
      if (!rollbackOnError && hadActive) {
        await this.deactivate(id);
      }
      record.status = 'faulted';
      record.recoveredFromFault = false;
      await this.bus.emit('plugin:faulted', { id, stage: 'load', error: errMsg }).catch(() => {});
      return {
        ok: false,
        id,
        status: 'faulted',
        error: errMsg,
        recoveredFromFault: false,
        rolledBack: false,
      };
    }

    // 阶段 2：自动留存时光机快照
    const snap = this.createSnapshot('pre-reload:' + id + (reason ? ':' + reason : ''));

    // 阶段 3：完整卸载旧实例（释放全部工具/路由/MCP/定时器/订阅）
    if (record.activeCtx) {
      await this.deactivate(id);
    }

    // 阶段 4：激活新实例
    const prevStageDir = record.activeStageDir;
    const newCtx = this.#createContext(record);
    try {
      await nextMod.activate(newCtx.api);
      const nextStageDir = nextMod._stageDir || null;
      record.moduleRef = nextMod;
      record.lastGoodModuleRef = nextMod;
      record.activeCtx = newCtx;
      record.activeStageDir = nextStageDir;
      if (prevStageDir && prevStageDir !== nextStageDir) {
        this.#cleanupStageDir(prevStageDir);
      }
      record.enabled = true;
      record.status = 'active';
      record.rev += 1;
      record.reloadCount += 1;
      const nowIso = new Date().toISOString();
      record.activatedAt = nowIso;
      record.lastReloadAt = nowIso;
      record.lastError = null;
      record.lastErrorStack = null;
      record.recoveredFromFault = false;
      this.#saveState();
      this.#appendPluginLog(record, '热重载成功（rev=' + record.rev + ', version=' + record.version + '）', 'info');
      await this.bus.emit('plugin:reloaded', { id, rev: record.rev, version: record.version, snapshotId: snap.id }).catch(() => {});
      return {
        ok: true,
        id,
        status: 'active',
        rev: record.rev,
        version: record.version,
        snapshotId: snap.id,
      };
    } catch (e) {
      // 阶段 5：故障隔离 —— 100% 回收半激活资源与失败 staging 目录
      await newCtx.dispose();
      if (nextMod && nextMod._stageDir && nextMod._stageDir !== prevStageDir) {
        this.#cleanupStageDir(nextMod._stageDir);
      }
      const errMsg = sanitizePluginText((e && e.message) || e);
      const errStack = sanitizeStack(e);
      record.lastError = errMsg;
      record.lastErrorStack = errStack;
      this.#appendPluginLog(record, '热重载激活失败，已回收全部半激活资源: ' + errMsg, 'error');

      // 尝试回滚至上一健康实例
      if (rollbackOnError && prevGoodMod && typeof prevGoodMod.activate === 'function') {
        const rbCtx = this.#createContext(record);
        try {
          await prevGoodMod.activate(rbCtx.api);
          record.moduleRef = prevGoodMod;
          record.activeCtx = rbCtx;
          record.status = 'active';
          record.recoveredFromFault = true;
          this.#appendPluginLog(record, '故障熔断自动回滚成功，上一健康实例已恢复', 'warn');
          await this.bus.emit('plugin:rollback', { id, stage: 'activate', error: errMsg, snapshotId: snap.id }).catch(() => {});
          return {
            ok: false,
            id,
            status: 'active',
            error: errMsg,
            recoveredFromFault: true,
            rolledBack: true,
            snapshotId: snap.id,
          };
        } catch (rbErr) {
          await rbCtx.dispose();
          const rbMsg = sanitizePluginText((rbErr && rbErr.message) || rbErr);
          record.activeCtx = null;
          record.status = 'faulted';
          record.recoveredFromFault = false;
          this.#appendPluginLog(record, '自动回滚亦失败: ' + rbMsg, 'error');
          await this.bus.emit('plugin:faulted', { id, stage: 'rollback', error: errMsg, rollbackError: rbMsg }).catch(() => {});
          return {
            ok: false,
            id,
            status: 'faulted',
            error: errMsg,
            rollbackError: rbMsg,
            recoveredFromFault: false,
            rolledBack: false,
            snapshotId: snap.id,
          };
        }
      }

      record.activeCtx = null;
      record.status = 'faulted';
      record.recoveredFromFault = false;
      await this.bus.emit('plugin:faulted', { id, stage: 'activate', error: errMsg }).catch(() => {});
      return {
        ok: false,
        id,
        status: 'faulted',
        error: errMsg,
        recoveredFromFault: false,
        rolledBack: false,
        snapshotId: snap.id,
      };
    }
  }

  /** 灵魂时光机：创建快照并落盘（保留最近 20 条） */
  createSnapshot(reason = 'manual') {
    const id = 'snap-' + Date.now() + '-' + crypto.randomBytes(3).toString('hex');
    const plugins = [];
    let active = 0;
    let disabled = 0;
    let faulted = 0;
    for (const rec of this._plugins.values()) {
      if (rec.status === 'active') active++;
      else if (rec.status === 'disabled') disabled++;
      else if (rec.status === 'faulted') faulted++;
      plugins.push({
        id: rec.id,
        name: rec.name,
        version: rec.version,
        source: rec.source,
        enabled: Boolean(rec.enabled),
        status: rec.status,
        rev: rec.rev,
        configDigest: buildConfigDigest(this.config, rec),
      });
    }
    const snap = {
      id,
      at: new Date().toISOString(),
      reason: sanitizePluginText(reason, 120),
      summary: {
        total: plugins.length,
        active,
        disabled,
        faulted,
      },
      plugins,
    };
    this._snapshots.unshift(snap);
    if (this._snapshots.length > MAX_SNAPSHOTS) {
      this._snapshots.length = MAX_SNAPSHOTS;
    }
    this.#saveSnapshots();
    return snap;
  }

  /** 列出时光机快照（最新在前） */
  listSnapshots() {
    return this._snapshots.map((s) => ({
      ...s,
      summary: s.summary ? { ...s.summary } : null,
      plugins: Array.isArray(s.plugins) ? s.plugins.map((p) => ({ ...p })) : [],
    }));
  }

  /** 回滚到指定时光机快照 */
  async rollbackSnapshot(snapshotId) {
    const sid = String(snapshotId || '').trim();
    if (!sid) return { ok: false, error: '缺少 snapshotId' };
    const snap = this._snapshots.find((s) => s.id === sid);
    if (!snap) return { ok: false, error: '快照不存在: ' + sid };

    const targetMap = new Map();
    for (const p of snap.plugins || []) {
      if (p && p.id) targetMap.set(p.id, p);
    }

    const enabledIds = [];
    const disabledIds = [];
    const failed = [];
    const missing = [];

    // 1. 先停用目标状态为 disabled 或快照后新增的插件，避免工具/路由/服务冲突
    for (const rec of this._plugins.values()) {
      const target = targetMap.get(rec.id);
      if (!target || !target.enabled) {
        if (rec.enabled || rec.status === 'active') {
          const r = await this.disable(rec.id);
          if (r.ok) disabledIds.push(rec.id);
          else failed.push({ id: rec.id, error: r.error });
        }
      }
    }

    // 2. 再按顺序恢复目标状态为 enabled 的插件
    for (const p of snap.plugins || []) {
      if (!p || !p.id || !p.enabled) continue;
      if (!this._plugins.has(p.id)) {
        missing.push(p.id);
        continue;
      }
      const rec = this._plugins.get(p.id);
      if (rec.status !== 'active' || !rec.enabled) {
        const r = await this.enable(p.id);
        if (r.ok) enabledIds.push(p.id);
        else failed.push({ id: p.id, error: r.error });
      } else {
        enabledIds.push(p.id);
      }
    }

    this.#saveState();
    await this.bus.emit('plugin:snapshot-restored', { snapshotId: sid, enabled: enabledIds, disabled: disabledIds }).catch(() => {});
    return {
      ok: failed.length === 0,
      snapshotId: sid,
      restoredAt: new Date().toISOString(),
      enabled: enabledIds,
      disabled: disabledIds,
      missing,
      failed,
    };
  }

  /** 一键插件脚手架生成器：生成 plugin.json + index.mjs，自动发现并可选立即激活 */
  async scaffoldPlugin({
    id,
    name = '',
    description = '',
    template = 'standard',
    activate = false,
  } = {}) {
    const cleanId = String(id || '').trim();
    if (!PLUGIN_ID_RE.test(cleanId)) {
      return { ok: false, code: 'INVALID_ID', error: '插件 id 必须匹配 /^[a-z0-9][a-z0-9_-]{0,47}$/' };
    }
    if (!this.userPluginsDir) {
      return { ok: false, code: 'NO_DATA_DIR', error: '未配置用户插件目录（dataDir / userPluginsDir）' };
    }
    if (this._plugins.has(cleanId)) {
      return { ok: false, code: 'ALREADY_EXISTS', error: '插件已存在: ' + cleanId };
    }
    const rootAbs = path.resolve(this.userPluginsDir);
    const targetDir = path.resolve(rootAbs, cleanId);
    if (!isSubPath(rootAbs, targetDir)) {
      return { ok: false, code: 'INVALID_PATH', error: '非法插件目标路径' };
    }
    if (fs.existsSync(targetDir)) {
      return { ok: false, code: 'ALREADY_EXISTS', error: '插件目录已存在: ' + cleanId };
    }

    const displayName = String(name || cleanId).trim().slice(0, 64) || cleanId;
    const descText = String(description || '由 AgentSoul 插件工坊生成的可热加载插件').trim().slice(0, 200);
    const tpl = ['standard', 'minimal', 'mcp'].includes(String(template || 'standard'))
      ? String(template || 'standard')
      : 'standard';

    const capabilities = tpl === 'minimal'
      ? ['route']
      : (tpl === 'mcp' ? ['tool', 'mcp', 'route', 'timer'] : ['tool', 'route', 'timer']);

    const manifest = {
      id: cleanId,
      name: displayName,
      version: '0.1.0',
      description: descText,
      category: 'custom',
      main: 'index.mjs',
      enabled: true,
      capabilities,
      requires: [],
    };

    try {
      fs.mkdirSync(targetDir, { recursive: true });
      fs.writeFileSync(path.join(targetDir, 'plugin.json'), JSON.stringify(manifest, null, 2) + '\n', 'utf8');
      fs.writeFileSync(
        path.join(targetDir, 'index.mjs'),
        buildScaffoldSource({ id: cleanId, name: displayName, description: descText, template: tpl }),
        'utf8',
      );
    } catch (e) {
      try { fs.rmSync(targetDir, { recursive: true, force: true }); } catch {}
      return { ok: false, code: 'WRITE_FAILED', error: sanitizePluginText((e && e.message) || e) };
    }

    const scan = this.discover();
    let activation = null;
    if (activate) {
      activation = await this.activate(cleanId);
      this.#saveState();
    }
    return {
      ok: activation ? activation.ok : true,
      id: cleanId,
      template: tpl,
      routeHint: '/api/p/' + cleanId + '/ping',
      discovered: scan.discovered.includes(cleanId),
      activated: Boolean(activation && activation.ok),
      ...(activation && !activation.ok ? { error: activation.error } : {}),
      plugin: this.getPluginView(cleanId),
    };
  }

  /** 对外导出动态 MCP 工具列表（供 Lead 接入 mcp-tools.mjs） */
  listMcpTools() {
    const out = [];
    for (const item of this._mcpTools.values()) {
      out.push({
        name: item.name,
        description: item.description,
        inputSchema: item.inputSchema,
        pluginId: item.pluginId,
        readOnly: item.readOnly,
        ...(item.digest ? { digest: item.digest } : {}),
      });
    }
    return out;
  }

  hasMcpTool(name) {
    return this._mcpTools.has(String(name || ''));
  }

  /** 调用动态 MCP 工具（只读模式下对非显式 readOnly: true 的插件工具强制 fail-closed 拒写） */
  async callMcpTool(name, args = {}, extraCtx = {}) {
    const key = String(name || '');
    const item = this._mcpTools.get(key);
    if (!item) {
      const err = new Error('没有这个动态 MCP 工具: ' + key);
      err.code = 'NO_TOOL';
      throw err;
    }
    const isReadonlyMode = Boolean(this.readonly || (extraCtx && extraCtx.readonly === true));
    if (isReadonlyMode && item.readOnly !== true) {
      const err = new Error(`只读模式（AGENT_SOUL_READONLY）下禁止调用未声明 readOnly: true 的插件 MCP 工具: ${key}`);
      err.code = 'SOUL_READONLY';
      err.status = 403;
      err.readonly = true;
      throw err;
    }
    return await item.handler(args == null ? {} : args, extraCtx);
  }

  /** 同步匹配动态 HTTP 路由（供外层同步判路由） */
  matchRoute(method, pathname) {
    const m = String(method || 'GET').toUpperCase();
    const p = String(pathname || '');
    let best = null;
    for (const route of this._routes) {
      if (!route.methods.includes('*') && !route.methods.includes(m)) continue;
      const matched = route.compiled.match(p);
      if (!matched) continue;
      if (!best) {
        best = { route, matched };
        continue;
      }
      const pCur = route.compiled.priority;
      const pBest = best.route.compiled.priority;
      if (pCur > pBest) {
        best = { route, matched };
      } else if (pCur === pBest && route.compiled.kind === 'prefix') {
        if ((route.compiled.prefixLen || 0) > (best.route.compiled.prefixLen || 0)) {
          best = { route, matched };
        }
      }
    }
    return best;
  }

  /** 配置内核级插件写路由鉴权函数与策略。 */
  setAuthVerifier(fn, { enforceWriteAuth, readOnlyPostVerifier } = {}) {
    this._authVerifier = typeof fn === 'function' ? fn : null;
    if (typeof enforceWriteAuth === 'boolean') this._enforceWriteAuth = enforceWriteAuth;
    if (readOnlyPostVerifier !== undefined) {
      this._readOnlyPostVerifier = typeof readOnlyPostVerifier === 'function' ? readOnlyPostVerifier : null;
    }
  }

  /** 配置本机同源插件 HTML 面板自动鉴权注入器（仅对 GET /api/p/* 的 200 text/html 生效）。 */
  setHtmlInjector(fn) {
    this._htmlInjector = typeof fn === 'function' ? fn : null;
  }

  /** 分发动态 HTTP 路由（含内核级非 GET/HEAD 写路由 fail-closed 鉴权；返回 true 表示命中并已处理；false 表示未命中） */
  async dispatchRoute(req, res, pathnameArg, dispatchOpts = {}) {
    const opts = dispatchOpts && typeof dispatchOpts === 'object' ? dispatchOpts : {};
    let u = null;
    let pathname = pathnameArg;
    if (pathnameArg instanceof URL) {
      u = pathnameArg;
      pathname = pathnameArg.pathname;
    } else {
      try {
        u = new URL(req && req.url ? req.url : (pathnameArg || '/'), 'http://localhost');
        if (!pathname) pathname = u.pathname;
        else if (typeof pathname === 'string' && pathname.includes('?')) {
          pathname = new URL(pathname, 'http://localhost').pathname;
        }
      } catch {
        if (!pathname) return false;
      }
    }

    const method = String((req && req.method) || 'GET').toUpperCase();
    const hit = this.matchRoute(method, pathname);
    if (!hit) return false;

    const { route, matched } = hit;
    const query = {};
    if (u) {
      for (const [k, v] of u.searchParams.entries()) query[k] = v;
    }
    try {
      req.pathname = pathname;
      req.query = query;
      req.params = matched.params || {};
    } catch {}

    // Kernel-enforced write-route auth gate: executes BEFORE body read and BEFORE route.handler
    const verifier = typeof opts.authVerifier === 'function' ? opts.authVerifier : this._authVerifier;
    const enforceWriteAuth = Boolean(opts.enforceWriteAuth === true || this._enforceWriteAuth || verifier);
    const isWriteMethod = method !== 'GET' && method !== 'HEAD';

    if (this.readonly && isWriteMethod) {
      sendJsonResponse(res, 403, {
        ok: false,
        code: 'SOUL_READONLY',
        pluginId: route.pluginId,
        error: '只读模式（AGENT_SOUL_READONLY）已开启，禁止执行插件写操作',
      });
      return true;
    }

    if (enforceWriteAuth && isWriteMethod) {
      const roVerifier = typeof opts.readOnlyPostVerifier === 'function'
        ? opts.readOnlyPostVerifier
        : this._readOnlyPostVerifier;
      let exemptReadOnlyPost = false;
      if (method === 'POST' && route.allowPublicReadOnlyPost === true && route.readOnly === true) {
        if (typeof roVerifier === 'function') {
          try {
            exemptReadOnlyPost = Boolean(await roVerifier({
              req, url: u, pathname, method, pluginId: route.pluginId, route,
            }));
          } catch {
            exemptReadOnlyPost = false;
          }
        } else {
          exemptReadOnlyPost = true;
        }
      }

      if (!exemptReadOnlyPost) {
        if (typeof verifier !== 'function') {
          sendJsonResponse(res, 401, {
            ok: false,
            code: 'AUTH_REQUIRED',
            pluginId: route.pluginId,
            error: '写路由鉴权未配置认证器（fail-closed）',
          });
          return true;
        }
        let authResult = false;
        try {
          authResult = await verifier({
            req,
            url: u,
            pathname,
            method,
            pluginId: route.pluginId,
            route,
          });
        } catch (authErr) {
          const rec = this._plugins.get(route.pluginId);
          if (rec) {
            this.#appendPluginLog(rec, '写路由鉴权异常（fail-closed 401）: ' + sanitizePluginText((authErr && authErr.message) || authErr), 'warn');
          }
          sendJsonResponse(res, 401, {
            ok: false,
            code: 'UNAUTHORIZED',
            pluginId: route.pluginId,
            error: '写路由鉴权异常，已按 fail-closed 拒绝',
          });
          return true;
        }
        const allowed = authResult === true || (authResult && typeof authResult === 'object' && authResult.ok === true);
        if (!allowed) {
          const reason = (authResult && typeof authResult === 'object' && authResult.error)
            ? sanitizePluginText(authResult.error)
            : '未通过写路由鉴权（401 Unauthorized）';
          sendJsonResponse(res, 401, {
            ok: false,
            code: 'UNAUTHORIZED',
            pluginId: route.pluginId,
            error: reason,
          });
          return true;
        }
      }
    }

    try {
      await readRequestBodyIfNeeded(req);
    } catch (e) {
      sendJsonResponse(res, 400, { ok: false, error: sanitizePluginText((e && e.message) || e) });
      return true;
    }

    try {
      const htmlInjector = typeof opts.htmlInjector === 'function' ? opts.htmlInjector : this._htmlInjector;
      const shouldWrapHtml = Boolean(
        htmlInjector
        && method === 'GET'
        && pathname.startsWith('/api/p/')
        && isSafeLoopbackHtmlReq(req)
      );
      const htmlProxy = shouldWrapHtml
        ? createHtmlInjectingResponseProxy(res, (html) => htmlInjector(html, { req, pathname, pluginId: route.pluginId }))
        : null;
      const handlerRes = htmlProxy ? htmlProxy.proxy : res;
      const result = await route.handler(req, handlerRes, {
        pathname,
        query,
        params: matched.params || {},
        pluginId: route.pluginId,
      });
      if (!res.writableEnded && !res.headersSent) {
        if (result === undefined) {
          res.writeHead(204, { 'Cache-Control': 'no-store' });
          res.end();
        } else if (typeof result === 'string') {
          const presetCt = htmlProxy ? htmlProxy.getContentType() : '';
          if (htmlProxy && /^text\/html\b/i.test(presetCt)) {
            let finalHtml = result;
            try {
              const injected = htmlInjector(result, { req, pathname, pluginId: route.pluginId });
              if (typeof injected === 'string') finalHtml = injected;
            } catch {}
            res.writeHead(200, {
              'Content-Type': presetCt,
              'Content-Length': Buffer.byteLength(finalHtml),
              'Cache-Control': 'no-store',
            });
            res.end(finalHtml);
          } else {
            res.writeHead(200, {
              'Content-Type': 'text/plain; charset=utf-8',
              'Content-Length': Buffer.byteLength(result),
              'Cache-Control': 'no-store',
            });
            res.end(result);
          }
        } else {
          sendJsonResponse(res, 200, result);
        }
      }
    } catch (e) {
      const rec = this._plugins.get(route.pluginId);
      const cleanErr = sanitizePluginText((e && e.message) || e);
      if (rec) this.#appendPluginLog(rec, '路由处理异常 (' + pathname + '): ' + cleanErr, 'error');
      sendJsonResponse(res, 500, {
        ok: false,
        pluginId: route.pluginId,
        error: cleanErr,
      });
    }
    return true;
  }

  /** dispatchHttp(req, res, url, opts) 便捷别名，统一走内核级路由分发与写路由鉴权。 */
  async dispatchHttp(req, res, urlOrPathname, opts = {}) {
    return await this.dispatchRoute(req, res, urlOrPathname, opts);
  }

  /** 读取跨插件共享服务或宿主服务 */
  getService(name) {
    const key = String(name || '').trim();
    if (!key) return undefined;
    const fromPlugin = this._pluginServices.get(key);
    if (fromPlugin) return fromPlugin.impl;
    if (Object.prototype.hasOwnProperty.call(this.hostServices, key)) {
      return this.hostServices[key];
    }
    return undefined;
  }

  /**
   * 并行采集所有已注册插件的 <runtime_tail> 包尾分段（独立超时熔断，永不拖垮主对话循环）。
   */
  async collectRuntimeTailSections(queryCtx = {}) {
    if (!Array.isArray(this._tailProviders) || this._tailProviders.length === 0) return [];
    const snapshot = this._tailProviders.slice();
    const settled = await Promise.all(snapshot.map(async (prov) => {
      let timer = null;
      const providerPromise = Promise.resolve()
        .then(() => prov.handler(queryCtx || {}))
        .catch((e) => {
          const rec = this._plugins.get(prov.pluginId);
          if (rec) {
            this.#appendPluginLog(rec, `tailProvider(${prov.id}) 异常: ` + sanitizePluginText((e && e.message) || e), 'warn');
          }
          return null;
        });
      try {
        const res = await Promise.race([
          providerPromise,
          new Promise((resolve) => {
            timer = setTimeout(() => resolve(null), prov.timeoutMs);
            if (timer && typeof timer.unref === 'function') timer.unref();
          }),
        ]);
        if (!res) return null;
        if (typeof res === 'string') {
          const text = res.trim();
          return text ? { id: prov.id, text } : null;
        }
        if (typeof res === 'object' && res.text != null) {
          const text = String(res.text).trim();
          if (!text) return null;
          return {
            id: String(res.id || prov.id),
            ...(res.title ? { title: String(res.title) } : {}),
            text,
          };
        }
        return null;
      } catch (e) {
        const rec = this._plugins.get(prov.pluginId);
        if (rec) {
          this.#appendPluginLog(rec, `tailProvider(${prov.id}) 异常: ` + sanitizePluginText((e && e.message) || e), 'warn');
        }
        return null;
      } finally {
        if (timer) clearTimeout(timer);
      }
    }));
    return settled.filter(Boolean);
  }

  /** 查看单个插件的隔离环形日志（已脱敏） */
  getLogs(id) {
    const rec = this._plugins.get(id);
    if (!rec) return null;
    return {
      ok: true,
      id: rec.id,
      name: rec.name,
      status: rec.status,
      logs: rec.logs.map((x) => ({ ...x })),
    };
  }

  /** 单个插件脱敏视图 */
  getPluginView(id) {
    const rec = this._plugins.get(id);
    if (!rec) return null;
    const owned = rec.activeCtx ? rec.activeCtx.owned : null;
    const tools = owned ? [...owned.tools] : [];
    const mcpTools = owned ? [...owned.mcpTools] : [];
    const rawRoutes = owned ? [...owned.routes.values()] : [];
    const routes = rawRoutes.map((r) => ({ method: r.method, pattern: r.pattern }));
    const services = owned ? [...owned.services] : [];
    const timers = rec.activeCtx ? rec.activeCtx.getTimerCount() : 0;

    const declaredUi = normalizeDeclaredUi(rec.meta, rec.moduleRef && rec.moduleRef.meta ? rec.moduleRef.meta : null);
    let nativePanel = declaredUi ? declaredUi.nativePanel : null;
    let webUrl = declaredUi ? declaredUi.webUrl : null;
    const navLabel = declaredUi ? declaredUi.navLabel : null;
    let inferred = false;

    if (!webUrl && rawRoutes.length > 0) {
      const detected = inferUiWebUrlFromRoutes(rec.id, rawRoutes);
      if (detected) {
        webUrl = detected;
        inferred = true;
      }
    }
    if (!nativePanel && String(rec.id || '').toLowerCase().includes('aurabot')) {
      nativePanel = 'aurabot';
      if (!declaredUi) inferred = true;
    }

    const ui = (nativePanel || webUrl || navLabel)
      ? {
          nativePanel: nativePanel || null,
          webUrl: webUrl || null,
          navLabel: navLabel || null,
          inferred,
        }
      : null;

    return {
      id: rec.id,
      name: rec.name,
      version: rec.version,
      description: rec.description,
      category: rec.category,
      source: rec.source,
      sandbox: rec.sandbox || 'none',
      enabled: Boolean(rec.enabled),
      status: rec.status,
      rev: rec.rev,
      reloadCount: rec.reloadCount,
      hotReloadable: Boolean(rec.entryPath || rec.source === 'builtin'),
      diskBacked: Boolean(rec.entryPath),
      capabilities: [...(rec.capabilities || [])],
      requires: [...(rec.requires || [])],
      manifestName: rec.manifestName || null,
      spc: rec.spc ?? null,
      ns: rec.ns ?? null,
      isolation: rec.isolation || 'inline',
      isolationNote: rec.isolationNote || '当前仅支持 inline 隔离',
      optional: Boolean(rec.optional),
      ui,
      activatedAt: rec.activatedAt,
      lastReloadAt: rec.lastReloadAt,
      lastError: rec.lastError,
      lastErrorStack: rec.lastErrorStack,
      recoveredFromFault: Boolean(rec.recoveredFromFault),
      counts: {
        tools: tools.length,
        mcpTools: mcpTools.length,
        routes: routes.length,
        guards: owned ? owned.guards.size : 0,
        organs: owned ? owned.organs.size : 0,
        services: services.length,
        listeners: owned ? owned.listeners.size : 0,
        timers,
      },
      tools,
      mcpTools,
      routes,
      services,
      logCount: rec.logs.length,
    };
  }

  /** 核心观测视图（严格脱敏，不含本机用户名路径或密钥） */
  view() {
    const plugins = [];
    let active = 0;
    let disabled = 0;
    let faulted = 0;
    let dynamicTools = 0;

    for (const rec of this._plugins.values()) {
      const pv = this.getPluginView(rec.id);
      plugins.push(pv);
      if (rec.status === 'active') active++;
      else if (rec.status === 'disabled') disabled++;
      else if (rec.status === 'faulted') faulted++;
      dynamicTools += pv.counts.tools;
    }

    return {
      ok: true,
      total: plugins.length,
      active,
      disabled,
      faulted,
      dynamicTools,
      dynamicMcpTools: this._mcpTools.size,
      dynamicRoutes: this._routes.length,
      dynamicServices: this._pluginServices.size,
      plugins,
      snapshots: this.listSnapshots(),
    };
  }

  /** 进程退出时逆序停用全部已激活插件，确保定时器、句柄与热重载暂存目录全部释放 */
  async disposeAll() {
    const ids = [...this._plugins.keys()].reverse();
    for (const id of ids) {
      const rec = this._plugins.get(id);
      if (rec && rec.activeCtx) {
        await this.deactivate(id);
      }
      if (rec && rec.activeStageDir) {
        this.#cleanupStageDir(rec.activeStageDir);
        rec.activeStageDir = null;
      }
    }
    for (const dir of [...this._ownedStageDirs]) {
      this.#cleanupStageDir(dir);
    }
    try {
      if (this._reloadCacheRoot && fs.existsSync(this._reloadCacheRoot)) {
        const left = fs.readdirSync(this._reloadCacheRoot);
        if (left.length === 0) fs.rmdirSync(this._reloadCacheRoot);
      }
    } catch {}
  }
}

export function createPluginHost(opts = {}) {
  return new PluginHost(opts);
}
