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
const MAX_HIT_AREA_TEXT_LEN = 64;
const MAX_HIT_AREAS = 64;
const MIN_HIT_AREA_POLYGON_VERTICES = 3;
const MAX_HIT_AREA_POLYGON_VERTICES = 32;
const VALID_ZONE_KINDS = new Set(['head', 'hairpin', 'face', 'body', 'skirt', 'custom']);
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

function cleanHitAreaText(raw, maxLen = MAX_HIT_AREA_TEXT_LEN) {
  if (typeof raw !== 'string') return null;
  const cleaned = raw.replace(/[\u0000-\u001F\u007F]/g, '').trim().slice(0, maxLen).trim();
  return cleaned || null;
}

function fallbackHitAreaId(name) {
  const slug = name
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, MAX_HIT_AREA_TEXT_LEN);
  return slug || name.slice(0, MAX_HIT_AREA_TEXT_LEN);
}

function clampUnit(n) {
  const clamped = Math.min(1, Math.max(0, n));
  return Object.is(clamped, -0) ? 0 : clamped;
}

function inferZoneKind(id, name) {
  const raw = `${id || ''} ${name || ''}`;
  const spaced = raw
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2')
    .replace(/hitarea(?=[a-z])/gi, 'hitarea ')
    .toLowerCase();
  const tokens = new Set(spaced.split(/[^a-z0-9]+/).filter(Boolean));
  const hasToken = (...words) => words.some((w) => tokens.has(w));
  const hasCjk = (re) => re.test(raw);

  if (
    hasToken('hairpin', 'butterfly', 'ornament', 'ribbon', 'hairclip', 'clip', 'bow', 'brooch')
    || hasCjk(/发饰|发卡|蝴蝶|头饰/)
  ) {
    return 'hairpin';
  }
  if (
    hasToken('face', 'cheek', 'cheeks', 'eye', 'eyes', 'mouth', 'lip', 'lips', 'nose', 'brow', 'eyebrow')
    || hasCjk(/脸|面颊|腮|眼|嘴/)
  ) {
    return 'face';
  }
  if (
    hasToken('head', 'hair', 'ear', 'ears', 'crown', 'bang', 'bangs', 'ahoge')
    || hasCjk(/头|发/)
  ) {
    return 'head';
  }
  if (
    hasToken('skirt', 'tail', 'hem', 'dress', 'leg', 'legs', 'foot', 'feet', 'shoe', 'shoes')
    || hasCjk(/裙|尾|下摆/)
  ) {
    return 'skirt';
  }
  if (
    hasToken('body', 'torso', 'chest', 'bust', 'waist', 'arm', 'arms', 'hand', 'hands', 'shoulder', 'shoulders', 'sleeve', 'sleeves')
    || hasCjk(/身|躯干|胸|腰|手|肩/)
  ) {
    return 'body';
  }
  return 'custom';
}

function sanitizeZoneKind(raw, id, name) {
  const cleaned = cleanHitAreaText(raw, 24);
  if (cleaned) {
    const lower = cleaned.toLowerCase();
    if (VALID_ZONE_KINDS.has(lower)) return lower;
  }
  return inferZoneKind(id, name);
}

function sanitizePriority(raw) {
  if (typeof raw !== 'number' || !Number.isFinite(raw)) return undefined;
  const clamped = Math.max(-100, Math.min(100, Math.round(raw)));
  return Object.is(clamped, -0) ? 0 : clamped;
}

function sanitizePolygon(raw) {
  if (!Array.isArray(raw)) return null;
  if (raw.length < MIN_HIT_AREA_POLYGON_VERTICES || raw.length > MAX_HIT_AREA_POLYGON_VERTICES) {
    return null;
  }
  const out = [];
  for (const pt of raw) {
    if (!Array.isArray(pt) || pt.length !== 2) return null;
    const x = pt[0];
    const y = pt[1];
    if (typeof x !== 'number' || !Number.isFinite(x) || typeof y !== 'number' || !Number.isFinite(y)) {
      return null;
    }
    out.push([clampUnit(x), clampUnit(y)]);
  }
  return out;
}

function sanitizeRect(raw) {
  if (!Array.isArray(raw) || raw.length !== 4) return null;
  for (const v of raw) {
    if (typeof v !== 'number' || !Number.isFinite(v)) return null;
  }
  const a = clampUnit(raw[0]);
  const b = clampUnit(raw[1]);
  const c = clampUnit(raw[2]);
  const d = clampUnit(raw[3]);
  const x0 = Math.min(a, c);
  const x1 = Math.max(a, c);
  const y0 = Math.min(b, d);
  const y1 = Math.max(b, d);
  if (!(x0 < x1 && y0 < y1)) return null;
  return [x0, y0, x1, y1];
}

function sanitizeCeremonyCues(raw) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const enterFocus = cleanHitAreaText(
    raw.enterFocus ?? raw.EnterFocus ?? raw.enter_focus,
    MAX_HIT_AREA_TEXT_LEN,
  );
  const leaveFocus = cleanHitAreaText(
    raw.leaveFocus ?? raw.LeaveFocus ?? raw.leave_focus,
    MAX_HIT_AREA_TEXT_LEN,
  );
  if (!enterFocus && !leaveFocus) return null;
  return { enterFocus, leaveFocus };
}

function sanitizeHitAreaItem(raw, extraPolySource = null) {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const rawName = cleanHitAreaText(raw.name ?? raw.Name, MAX_HIT_AREA_TEXT_LEN);
  const rawId = cleanHitAreaText(raw.id ?? raw.Id, MAX_HIT_AREA_TEXT_LEN);
  const id = rawId || (rawName ? fallbackHitAreaId(rawName) : null);
  const name = rawName || id;
  if (!id || !name) return null;

  const extraObj = (extraPolySource && typeof extraPolySource === 'object' && !Array.isArray(extraPolySource))
    ? extraPolySource
    : null;
  const polyCandidate = raw.polygon !== undefined
    ? raw.polygon
    : (raw.Polygon !== undefined
      ? raw.Polygon
      : (Array.isArray(extraPolySource)
        ? extraPolySource
        : (extraObj ? (extraObj.polygon ?? extraObj.Polygon) : undefined)));
  const rectCandidate = raw.rect !== undefined
    ? raw.rect
    : (raw.Rect !== undefined
      ? raw.Rect
      : (extraObj ? (extraObj.rect ?? extraObj.Rect) : undefined));

  const polygonSupplied = polyCandidate !== undefined && polyCandidate !== null;
  const rectSupplied = rectCandidate !== undefined && rectCandidate !== null;
  const polygon = polygonSupplied ? sanitizePolygon(polyCandidate) : null;
  const rect = rectSupplied ? sanitizeRect(rectCandidate) : null;

  // 若显式提供了几何体（polygon/rect）但全部非法，按畸形条目安全丢弃；
  // 若均未提供（例如标准 Cubism model3.json 的 ArtMesh HitAreas），保留合法元数据条目。
  const fromInlineGeom = (raw.polygon !== undefined && raw.polygon !== null)
    || (raw.Polygon !== undefined && raw.Polygon !== null)
    || (raw.rect !== undefined && raw.rect !== null)
    || (raw.Rect !== undefined && raw.Rect !== null);
  if (fromInlineGeom && !polygon && !rect) {
    return null;
  }

  const zoneKind = sanitizeZoneKind(
    raw.zoneKind ?? raw.zone_kind ?? raw.ZoneKind ?? raw.zone ?? extraObj?.zoneKind ?? extraObj?.ZoneKind,
    id,
    name,
  );
  const priority = sanitizePriority(
    raw.priority ?? raw.Priority ?? extraObj?.priority ?? extraObj?.Priority,
  );
  const actionCue = cleanHitAreaText(
    raw.actionCue ?? raw.action_cue ?? raw.ActionCue ?? extraObj?.actionCue ?? extraObj?.ActionCue,
    MAX_HIT_AREA_TEXT_LEN,
  );

  const out = {
    id,
    name,
    zoneKind,
  };
  if (priority !== undefined) out.priority = priority;
  if (polygon) out.polygon = polygon;
  if (rect) out.rect = rect;
  if (actionCue) out.actionCue = actionCue;
  return out;
}

function buildModel3PolygonLookup(model3Raw) {
  const lookup = new Map();
  if (!model3Raw || typeof model3Raw !== 'object') return lookup;
  const src = model3Raw.HitAreaPolygons ?? model3Raw.hitAreaPolygons;
  if (!src) return lookup;
  if (Array.isArray(src)) {
    for (const entry of src) {
      if (!entry || typeof entry !== 'object' || Array.isArray(entry)) continue;
      const keyId = cleanHitAreaText(entry.id ?? entry.Id, MAX_HIT_AREA_TEXT_LEN);
      const keyName = cleanHitAreaText(entry.name ?? entry.Name, MAX_HIT_AREA_TEXT_LEN);
      if (keyId && !lookup.has(keyId)) lookup.set(keyId, entry);
      if (keyName && !lookup.has(keyName)) lookup.set(keyName, entry);
    }
  } else if (typeof src === 'object') {
    for (const [k, v] of Object.entries(src)) {
      const cleanKey = cleanHitAreaText(k, MAX_HIT_AREA_TEXT_LEN);
      if (cleanKey && !lookup.has(cleanKey)) lookup.set(cleanKey, v);
    }
  }
  return lookup;
}

function sanitizeHitAreasList(list, polyLookup = null) {
  if (!Array.isArray(list)) return [];
  const out = [];
  const seen = new Set();
  for (const item of list) {
    if (out.length >= MAX_HIT_AREAS) break;
    let extra = null;
    if (polyLookup && item && typeof item === 'object' && !Array.isArray(item)) {
      const kId = cleanHitAreaText(item.id ?? item.Id, MAX_HIT_AREA_TEXT_LEN);
      const kName = cleanHitAreaText(item.name ?? item.Name, MAX_HIT_AREA_TEXT_LEN);
      if (kId && polyLookup.has(kId)) extra = polyLookup.get(kId);
      else if (kName && polyLookup.has(kName)) extra = polyLookup.get(kName);
    }
    const clean = sanitizeHitAreaItem(item, extra);
    if (!clean || seen.has(clean.id)) continue;
    seen.add(clean.id);
    out.push(clean);
  }
  return out;
}

export function parseAvatarHitAreasPayload(raw, model3Raw = null) {
  let rawList = null;
  let rawCues = null;

  if (Array.isArray(raw)) {
    rawList = raw;
  } else if (raw && typeof raw === 'object') {
    if (Array.isArray(raw.hitAreas)) rawList = raw.hitAreas;
    else if (Array.isArray(raw.HitAreas)) rawList = raw.HitAreas;
    rawCues = raw.ceremonyCues ?? raw.CeremonyCues ?? null;
  }

  const m3 = (model3Raw && typeof model3Raw === 'object' && !Array.isArray(model3Raw))
    ? model3Raw
    : null;

  let hitAreas = [];
  if (rawList !== null && rawList.length > 0) {
    hitAreas = sanitizeHitAreasList(rawList);
  } else if (m3) {
    const m3List = Array.isArray(m3.HitAreas)
      ? m3.HitAreas
      : (Array.isArray(m3.hitAreas) ? m3.hitAreas : null);
    if (m3List && m3List.length > 0) {
      hitAreas = sanitizeHitAreasList(m3List, buildModel3PolygonLookup(m3));
    }
  }

  const ceremonyCues = sanitizeCeremonyCues(rawCues)
    || sanitizeCeremonyCues(m3 ? (m3.CeremonyCues ?? m3.ceremonyCues) : null);

  return { hitAreas, ceremonyCues };
}

function resolveSafeAvatarChildFile(dir, filename) {
  if (typeof filename !== 'string' || !FILE_RE.test(filename) || filename.includes('..')) {
    return null;
  }
  const full = path.join(dir, filename);
  try {
    const st = fs.statSync(full);
    if (!st.isFile()) return null;
    const realDir = fs.realpathSync(dir);
    const realFile = fs.realpathSync(full);
    const dirPrefix = realDir.endsWith(path.sep) ? realDir : realDir + path.sep;
    const cmpDir = process.platform === 'win32' ? dirPrefix.toLowerCase() : dirPrefix;
    const cmpFile = process.platform === 'win32' ? realFile.toLowerCase() : realFile;
    if (!cmpFile.startsWith(cmpDir)) return null;
    return realFile;
  } catch {
    return null;
  }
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
        if (resolveSafeAvatarChildFile(dir, v)) {
          layers[k] = base + encodeURIComponent(v);
        }
      }
    }
    const previewFile = resolveSafeAvatarChildFile(dir, mf.preview)
      ? mf.preview
      : (mf.layers && resolveSafeAvatarChildFile(dir, mf.layers.base) ? mf.layers.base : null);
    const model3Real = resolveSafeAvatarChildFile(dir, mf.model3);
    const model3File = model3Real ? mf.model3 : null;
    const siblingHitAreasReal = resolveSafeAvatarChildFile(dir, 'hit_areas.json');
    const siblingHitAreas = siblingHitAreasReal ? safeJson(siblingHitAreasReal) : null;
    const model3Raw = model3Real ? safeJson(model3Real) : null;

    const primaryHitAreas = (Array.isArray(mf.hitAreas) && mf.hitAreas.length > 0)
      ? mf.hitAreas
      : (Array.isArray(siblingHitAreas)
        ? siblingHitAreas
        : (siblingHitAreas && typeof siblingHitAreas === 'object'
          ? (siblingHitAreas.hitAreas ?? siblingHitAreas.HitAreas)
          : undefined));
    const primaryCeremonyCues = mf.ceremonyCues
      ?? mf.CeremonyCues
      ?? (siblingHitAreas && typeof siblingHitAreas === 'object' && !Array.isArray(siblingHitAreas)
        ? (siblingHitAreas.ceremonyCues ?? siblingHitAreas.CeremonyCues)
        : undefined);
    const { hitAreas, ceremonyCues } = parseAvatarHitAreasPayload(
      { hitAreas: primaryHitAreas, ceremonyCues: primaryCeremonyCues },
      model3Raw,
    );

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
      hitAreas,
      ceremonyCues,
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
      hitAreas: [],
      ceremonyCues: null,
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

    const importedRigPayload = parseAvatarHitAreasPayload({
      hitAreas: body.hitAreas,
      ceremonyCues: body.ceremonyCues,
    });
    const manifest = {
      id: requestedId,
      name,
      subtitle,
      preview,
      layers: manifestLayers,
      rig,
      palette: (body.palette && typeof body.palette === 'object') ? body.palette : { accent: '#3DD9B3', secondary: '#76A9FA', aura: '#C8A86B' },
      ...(importedRigPayload.hitAreas.length ? { hitAreas: importedRigPayload.hitAreas } : {}),
      ...(importedRigPayload.ceremonyCues ? { ceremonyCues: importedRigPayload.ceremonyCues } : {}),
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
