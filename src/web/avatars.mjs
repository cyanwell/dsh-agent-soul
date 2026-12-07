// Live2D / 2.5D 角色立绘管理与导入导出后端（支持内置默认形象、单图自动骨骼、分层图包与标准 model3.json 热插拔）
//
// 路径隔离：
//   · 内置默认角色：src/web/avatars/<id>/   （随程序只读分发）
//   · 用户导入角色：<dataDir>/avatars/<id>/ （升级完全保留，不污染程序目录）
//   · 激活偏好记录：<dataDir>/avatars/state.json
//
// 路由：
//   GET    /api/avatars                     列出内置 + 用户角色与当前偏好（只读）
//   GET    /api/avatars/asset/:id/:file     读取角色静态资源（只读，严格防路径穿越）
//   POST   /api/avatars/active              切换当前角色 / 默认舞台模式（需 token）
//   POST   /api/avatars/import              导入单图 / 分层包 / model3 元数据（需 token）
//   DELETE /api/avatars/:id                 删除用户导入角色（需 token，禁删内置）

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const BUILTIN_DIR = path.join(HERE, 'avatars');

const ID_RE = /^[a-zA-Z0-9_-]{1,48}$/;
const FILE_RE = /^[a-zA-Z0-9._-]{1,96}$/;
const MAX_ASSET_BYTES = 10 * 1024 * 1024;
const MIME = {
  '.png': 'image/png',
  '.webp': 'image/webp',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.svg': 'image/svg+xml; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.moc3': 'application/octet-stream',
  '.motion3.json': 'application/json; charset=utf-8',
  '.physics3.json': 'application/json; charset=utf-8',
};

function safeJson(file) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, '')); } catch { return null; }
}

function sendJson(res, code, obj, isHead = false) {
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function readJsonBody(req, maxBytes = 24 * 1024 * 1024) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on('data', (c) => {
      total += c.length;
      if (total > maxBytes) { reject(new Error('请求体过大（超过 24MB 上限）')); req.destroy(); return; }
      chunks.push(c);
    });
    req.on('end', () => {
      if (!total) return resolve({});
      try { resolve(JSON.parse(Buffer.concat(chunks).toString('utf8'))); }
      catch { reject(new Error('JSON 解析失败')); }
    });
    req.on('error', reject);
  });
}

function userAvatarsDir(dataDir) {
  return path.join(dataDir || '.', 'avatars');
}

function stateFile(dataDir) {
  return path.join(userAvatarsDir(dataDir), 'state.json');
}

function readState(dataDir) {
  const st = safeJson(stateFile(dataDir)) || {};
  return {
    activeId: typeof st.activeId === 'string' && ID_RE.test(st.activeId) ? st.activeId : 'default',
    stageMode: st.stageMode === 'live2d' ? 'live2d' : 'galaxy',
  };
}

function writeState(dataDir, next) {
  const dir = userAvatarsDir(dataDir);
  fs.mkdirSync(dir, { recursive: true });
  const file = stateFile(dataDir);
  const tmp = file + '.tmp-' + process.pid;
  fs.writeFileSync(tmp, JSON.stringify({
    activeId: next.activeId || 'default',
    stageMode: next.stageMode === 'live2d' ? 'live2d' : 'galaxy',
    updatedAt: new Date().toISOString(),
  }, null, 2) + '\n', 'utf8');
  fs.renameSync(tmp, file);
}

function scanAvatarDir(rootDir, builtin) {
  const out = [];
  if (!rootDir || !fs.existsSync(rootDir)) return out;
  let entries;
  try { entries = fs.readdirSync(rootDir, { withFileTypes: true }); } catch { return out; }
  for (const e of entries) {
    if (!e.isDirectory() || !ID_RE.test(e.name)) continue;
    const dir = path.join(rootDir, e.name);
    const mf = safeJson(path.join(dir, 'manifest.json'));
    if (!mf || typeof mf !== 'object') continue;
    const id = e.name;
    const base = '/api/avatars/asset/' + encodeURIComponent(id) + '/';
    const layers = {};
    if (mf.layers && typeof mf.layers === 'object') {
      for (const [k, v] of Object.entries(mf.layers)) {
        if (typeof v === 'string' && FILE_RE.test(v) && fs.existsSync(path.join(dir, v))) {
          layers[k] = base + encodeURIComponent(v);
        }
      }
    }
    const previewFile = (typeof mf.preview === 'string' && FILE_RE.test(mf.preview) && fs.existsSync(path.join(dir, mf.preview)))
      ? mf.preview
      : (mf.layers && typeof mf.layers.base === 'string' ? mf.layers.base : null);
    const model3File = (typeof mf.model3 === 'string' && FILE_RE.test(mf.model3) && fs.existsSync(path.join(dir, mf.model3)))
      ? mf.model3 : null;
    out.push({
      id,
      name: String(mf.name || id).slice(0, 48),
      subtitle: String(mf.subtitle || '').slice(0, 80),
      kind: model3File ? 'cubism-model3' : (Object.keys(layers).length > 1 ? 'layered-2d' : (layers.base ? 'portrait-2d' : 'procedural-rig')),
      builtin,
      previewUrl: previewFile ? (base + encodeURIComponent(previewFile)) : null,
      model3Url: model3File ? (base + encodeURIComponent(model3File)) : null,
      layers,
      rig: mf.rig && typeof mf.rig === 'object' ? mf.rig : null,
      palette: mf.palette && typeof mf.palette === 'object' ? mf.palette : null,
      createdAt: mf.createdAt || null,
    });
  }
  return out;
}

export function listAvatars({ dataDir }) {
  const builtins = scanAvatarDir(BUILTIN_DIR, true);
  const userList = scanAvatarDir(userAvatarsDir(dataDir), false);
  const byId = new Map();
  for (const a of builtins) byId.set(a.id, a);
  for (const a of userList) byId.set(a.id, a);
  // 兜底：若磁盘内置目录尚未准备任何贴图，仍保留一个纯程序化矢量全动形象，保证零故障
  if (!byId.has('procedural-ink')) {
    byId.set('procedural-ink', {
      id: 'procedural-ink',
      name: '青瓷星灵 · 矢量全动',
      subtitle: '内置零依赖 Live2D 骨骼引擎（无须贴图即可全动交互）',
      kind: 'procedural-rig',
      builtin: true,
      previewUrl: null,
      model3Url: null,
      layers: {},
      rig: { eyeY: 0.34, mouthY: 0.44, headPivotY: 0.46, breathAmp: 0.018 },
      palette: { accent: '#3DD9B3', secondary: '#76A9FA', aura: '#C8A86B' },
      createdAt: null,
    });
  }
  const items = [...byId.values()];
  const st = readState(dataDir);
  const activeId = byId.has(st.activeId) ? st.activeId : (byId.has('default') ? 'default' : items[0].id);
  return {
    ok: true,
    activeId,
    stageMode: st.stageMode,
    avatars: items,
  };
}

function decodeDataUrl(raw) {
  const s = String(raw || '').trim();
  const m = s.match(/^data:image\/(png|webp|jpeg|jpg|svg\+xml);base64,([A-Za-z0-9+/=\s]+)$/i);
  if (!m) return null;
  const extMap = { png: '.png', webp: '.webp', jpeg: '.jpg', jpg: '.jpg', 'svg+xml': '.svg' };
  const ext = extMap[m[1].toLowerCase()] || '.png';
  const buf = Buffer.from(m[2].replace(/\s+/g, ''), 'base64');
  if (!buf.length || buf.length > MAX_ASSET_BYTES) return null;
  return { ext, buf };
}

function slugifyId(name) {
  const clean = String(name || '')
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 28);
  const suffix = crypto.randomBytes(3).toString('hex');
  return (clean || 'avatar') + '-' + suffix;
}

export function isAvatarsPath(pathname) {
  return pathname === '/api/avatars' || pathname.startsWith('/api/avatars/');
}

export async function handleAvatarsApi(req, res, pathname, { dataDir }) {
  const isHead = req.method === 'HEAD';
  const isGetOrHead = req.method === 'GET' || isHead;

  if (isGetOrHead && pathname === '/api/avatars') {
    sendJson(res, 200, listAvatars({ dataDir }), isHead);
    return true;
  }

  if (isGetOrHead && pathname.startsWith('/api/avatars/asset/')) {
    const rest = pathname.slice('/api/avatars/asset/'.length);
    const parts = rest.split('/').map((x) => {
      try { return decodeURIComponent(x); } catch { return ''; }
    });
    if (parts.length !== 2) { sendJson(res, 400, { ok: false, error: '非法资产路径' }, isHead); return true; }
    const [id, file] = parts;
    if (!ID_RE.test(id) || !FILE_RE.test(file) || file.includes('..')) {
      sendJson(res, 400, { ok: false, error: '非法角色或文件名' }, isHead);
      return true;
    }
    const candidates = [
      path.join(userAvatarsDir(dataDir), id, file),
      path.join(BUILTIN_DIR, id, file),
    ];
    const hit = candidates.find((p) => {
      try { return fs.existsSync(p) && fs.statSync(p).isFile(); } catch { return false; }
    });
    if (!hit) { sendJson(res, 404, { ok: false, error: '资产不存在' }, isHead); return true; }
    const ext = path.extname(file).toLowerCase();
    const mime = MIME[ext] || 'application/octet-stream';
    const buf = fs.readFileSync(hit);
    // 用户导入的 SVG 可以带 <script>。直接打开资源链接时，它和面板同源，脚本能调用本机接口。
    // 所以资产响应一律禁嗅探、加 CSP sandbox；SVG 再以附件形式返回，不在同源页面里执行。
    // 用 <img> 显示不受影响（<img> 里的 SVG 本来就不执行脚本）。file 已经过 FILE_RE 校验，只含 [a-zA-Z0-9._-]。
    const headers = {
      'Content-Type': mime,
      'Content-Length': buf.length,
      'Cache-Control': 'public, max-age=3600',
      'X-Content-Type-Options': 'nosniff',
      'Content-Security-Policy': "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'",
    };
    if (ext === '.svg') headers['Content-Disposition'] = 'attachment; filename="' + file + '"';
    res.writeHead(200, headers);
    if (isHead || res.__isHead) res.end();
    else res.end(buf);
    return true;
  }

  if (req.method === 'POST' && pathname === '/api/avatars/active') {
    let body = {};
    try { body = await readJsonBody(req, 64 * 1024); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }
    const cur = listAvatars({ dataDir });
    const nextId = typeof body.activeId === 'string' && ID_RE.test(body.activeId)
      ? body.activeId
      : cur.activeId;
    if (!cur.avatars.some((a) => a.id === nextId)) {
      sendJson(res, 404, { ok: false, error: '角色不存在：' + nextId });
      return true;
    }
    const nextMode = (body.stageMode === 'galaxy' || body.stageMode === 'live2d')
      ? body.stageMode
      : cur.stageMode;
    writeState(dataDir, { activeId: nextId, stageMode: nextMode });
    sendJson(res, 200, listAvatars({ dataDir }));
    return true;
  }

  if (req.method === 'POST' && pathname === '/api/avatars/import') {
    let body = {};
    try { body = await readJsonBody(req); }
    catch (e) { sendJson(res, 400, { ok: false, error: String((e && e.message) || e) }); return true; }

    const name = String(body.name || '自定义角色').trim().slice(0, 48) || '自定义角色';
    const subtitle = String(body.subtitle || '用户导入角色 · 2.5D 全动驱动').trim().slice(0, 80);
    const requestedId = typeof body.id === 'string' && ID_RE.test(body.id) && body.id !== 'default' && body.id !== 'procedural-ink'
      ? body.id
      : slugifyId(name);

    const layerInputs = {};
    if (body.dataUrl) layerInputs.base = body.dataUrl;
    if (body.layers && typeof body.layers === 'object') {
      for (const key of [
        'base', 'body', 'head', 'eyesOpen', 'eyesClosed', 'mouthOpen', 'alert',
        'happy', 'think', 'focus', 'butterfly', 'sleepy',
        'hairBack', 'hairFront', 'aura',
      ]) {
        if (body.layers[key]) layerInputs[key] = body.layers[key];
      }
    }
    if (body.actions && typeof body.actions === 'object') {
      for (const key of ['happy', 'think', 'focus', 'butterfly', 'sleepy', 'alert']) {
        if (body.actions[key] && !layerInputs[key]) layerInputs[key] = body.actions[key];
      }
    }
    const keys = Object.keys(layerInputs);
    if (!keys.length) {
      sendJson(res, 400, { ok: false, error: '请提供立绘图片（PNG / WebP / JPG / SVG）' });
      return true;
    }

    const decoded = {};
    for (const k of keys) {
      const d = decodeDataUrl(layerInputs[k]);
      if (!d) {
        sendJson(res, 400, { ok: false, error: '图片格式不支持或超过 10MB：' + k });
        return true;
      }
      decoded[k] = d;
    }

    const targetDir = path.join(userAvatarsDir(dataDir), requestedId);
    fs.mkdirSync(targetDir, { recursive: true });
    const manifestLayers = {};
    for (const [k, d] of Object.entries(decoded)) {
      const fname = k + d.ext;
      fs.writeFileSync(path.join(targetDir, fname), d.buf);
      manifestLayers[k] = fname;
    }
    const preview = manifestLayers.base || manifestLayers.body || Object.values(manifestLayers)[0];
    const rig = (body.rig && typeof body.rig === 'object')
      ? {
          eyeY: Number.isFinite(Number(body.rig.eyeY)) ? Number(body.rig.eyeY) : 0.28,
          mouthY: Number.isFinite(Number(body.rig.mouthY)) ? Number(body.rig.mouthY) : 0.36,
          headPivotY: Number.isFinite(Number(body.rig.headPivotY)) ? Number(body.rig.headPivotY) : 0.42,
          breathAmp: Number.isFinite(Number(body.rig.breathAmp)) ? Number(body.rig.breathAmp) : 0.015,
        }
      : { eyeY: 0.28, mouthY: 0.36, headPivotY: 0.42, breathAmp: 0.015 };

    const manifest = {
      id: requestedId,
      name,
      subtitle,
      preview,
      layers: manifestLayers,
      rig,
      palette: (body.palette && typeof body.palette === 'object') ? body.palette : { accent: '#3DD9B3', secondary: '#76A9FA', aura: '#C8A86B' },
      createdAt: new Date().toISOString(),
    };
    fs.writeFileSync(path.join(targetDir, 'manifest.json'), JSON.stringify(manifest, null, 2) + '\n', 'utf8');

    if (body.activate !== false) {
      const cur = readState(dataDir);
      writeState(dataDir, { activeId: requestedId, stageMode: body.stageMode || cur.stageMode || 'live2d' });
    }
    sendJson(res, 200, { ok: true, id: requestedId, ...listAvatars({ dataDir }) });
    return true;
  }

  if (req.method === 'DELETE' && pathname.startsWith('/api/avatars/')) {
    const id = pathname.slice('/api/avatars/'.length);
    if (!ID_RE.test(id)) { sendJson(res, 400, { ok: false, error: '非法角色 id' }); return true; }
    if (id === 'default' || id === 'procedural-ink') {
      sendJson(res, 400, { ok: false, error: '内置默认角色不可删除' });
      return true;
    }
    const targetDir = path.join(userAvatarsDir(dataDir), id);
    if (!fs.existsSync(targetDir)) { sendJson(res, 404, { ok: false, error: '角色不存在' }); return true; }
    fs.rmSync(targetDir, { recursive: true, force: true });
    const cur = readState(dataDir);
    if (cur.activeId === id) writeState(dataDir, { activeId: 'default', stageMode: cur.stageMode });
    sendJson(res, 200, listAvatars({ dataDir }));
    return true;
  }

  sendJson(res, 405, { ok: false, error: '不支持的方法' });
  return true;
}
