// src/web/artifacts-http.mjs —— AgentSoul v2.2 Artifact 审阅账本 HTTP 接口与 Proceed 门禁闭环
//
// 路由清单：
//   GET  /api/artifacts              筛选列举已登记产物 + 只读合并扫描会话托管产物（0 写盘）
//   GET  /api/artifacts/:id          获取完整元数据、权威正文/图片/diff、批注列表、校验态与事件史
//   POST /api/artifacts              登记新 Artifact（支持 plan | report | diff | image | code 等；支持内联正文落盘或安全磁盘路径）
//   POST /api/artifacts/:id/review   提交审阅决策（proceed | comment | reject）与行内批注，落库并将结构化反馈回注关联会话队列

import fs from 'node:fs';
import path from 'node:path';
import { appRoot } from '../config.mjs';
import { FRAME } from '../session/frame.mjs';
import { openMetaStore } from '../db/index.mjs';
import { resolveMetaDbPath } from '../db/meta-path.mjs';
import {
  artifactIdFor,
  registerArtifact,
  getArtifact,
  listArtifacts,
  verifyArtifact,
  listArtifactEvents,
  reviewArtifact,
  ensureArtifactReviewColumns,
  ARTIFACT_REVIEW_DECISIONS,
} from '../db/artifacts.mjs';
import { isSensitivePath } from '../harness/coder-tools.mjs';
import { redactHome } from '../util/redact-home.mjs';

const MAX_TEXT_ARTIFACT_BYTES = 2 * 1024 * 1024;
const MAX_READ_TEXT_BYTES = 512 * 1024;
const MAX_IMAGE_ARTIFACT_BYTES = 4 * 1024 * 1024;
const MAX_DISK_ARTIFACT_BYTES = 64 * 1024 * 1024;
const MAX_SCAN_FILES = 120;
const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1']);

const RESUME_PATH_RE = /简历|resume|curriculum[\s_-]?vitae/i;
const DENIED_BASENAME_RE = /^(?:config(?:\.[^/\\]+)?\.json|chat-devices\.json|shutdown\.log)$/i;

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim();
  return LOOPBACK_ADDRS.has(addr);
}

/** 统一产物路径黑名单：合并敏感密钥路径 + 个人简历 + 核心配置/设备/运行敏感文件。 */
export function isDeniedArtifactPath(targetPath) {
  const raw = String(targetPath || '').trim();
  if (!raw) return false;
  if (isSensitivePath(raw)) return true;
  const norm = raw.replace(/\\/g, '/');
  const segments = norm.split('/').filter(Boolean);
  for (const seg of segments) {
    if (RESUME_PATH_RE.test(seg)) return true;
  }
  const base = segments.length ? segments[segments.length - 1] : '';
  if (DENIED_BASENAME_RE.test(base)) return true;
  return false;
}

function tryRealpath(p) {
  if (!p) return null;
  try { return fs.realpathSync(p); } catch { return null; }
}

function resolveRealPathBestEffort(absPath) {
  const parts = [];
  let cur = path.resolve(absPath);
  while (true) {
    try {
      const real = fs.realpathSync(cur);
      return parts.length ? path.join(real, ...parts.reverse()) : real;
    } catch {
      const parent = path.dirname(cur);
      if (parent === cur) return path.resolve(absPath);
      parts.push(path.basename(cur));
      cur = parent;
    }
  }
}

const IMAGE_MIME_BY_EXT = Object.freeze({
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.jpeg': 'image/jpeg',
  '.gif': 'image/gif',
  '.webp': 'image/webp',
  '.svg': 'image/svg+xml',
});

const EXT_BY_KIND = Object.freeze({
  plan: '.md',
  report: '.md',
  diff: '.diff',
  code: '.txt',
  image: '.png',
  doc: '.md',
  note: '.md',
  file: '.txt',
});

const EXT_BY_IMAGE_MIME = Object.freeze({
  'image/png': '.png',
  'image/jpeg': '.jpg',
  'image/gif': '.gif',
  'image/webp': '.webp',
  'image/svg+xml': '.svg',
});

const KIND_BY_EXT = Object.freeze({
  '.diff': 'diff',
  '.patch': 'diff',
  '.png': 'image',
  '.jpg': 'image',
  '.jpeg': 'image',
  '.gif': 'image',
  '.webp': 'image',
  '.svg': 'image',
  '.rs': 'code',
  '.mjs': 'code',
  '.js': 'code',
  '.ts': 'code',
  '.tsx': 'code',
  '.jsx': 'code',
  '.py': 'code',
  '.go': 'code',
  '.json': 'code',
  '.toml': 'code',
  '.yaml': 'code',
  '.yml': 'code',
});

function sendJson(res, code, obj) {
  if (!res || res.writableEnded || res.headersSent) return true;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (res.__isHead) res.end();
  else res.end(body);
  return true;
}

/** 轻量敏感信息脱敏：遮蔽明显密钥、JWT、凭据头、kv 密码与本机用户主目录，不破坏普通代码与 Diff 原文。 */
export function redactArtifactText(input) {
  let s = redactHome(String(input == null ? '' : input));
  s = s.replace(/\b(sk-[A-Za-z0-9_-]{16,})\b/g, 'sk-<REDACTED>');
  s = s.replace(/\b(sk-ant-[A-Za-z0-9_-]{16,})\b/g, 'sk-ant-<REDACTED>');
  s = s.replace(/\b(gh[pousr]_[A-Za-z0-9]{24,})\b/g, 'gh_<REDACTED>');
  s = s.replace(/\b(AKIA[0-9A-Z]{16})\b/g, 'AKIA<REDACTED>');
  s = s.replace(/\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g, '<JWT_REDACTED>');
  s = s.replace(/\b(Bearer\s+)[A-Za-z0-9._~+/=-]{12,}/gi, '$1<REDACTED>');
  s = s.replace(/((?:^|[\r\n])\s*(?:Cookie|Set-Cookie|X-Soul-Token|Authorization)\s*:\s*)([^\r\n]+)/gi, '$1<REDACTED>');
  s = s.replace(/(\b(?:api[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token|session[_-]?token|token|secret|client[_-]?secret|password|passwd|credential)\s*[:=]\s*["']?)([^\s"',;}\r\n]{4,})(["']?)/gi, '$1<REDACTED>$3');
  s = s.replace(/-----BEGIN (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----[\s\S]*?-----END (?:RSA |EC |OPENSSH |PGP )?PRIVATE KEY-----/g, '<PRIVATE_KEY_REDACTED>');
  return s;
}

function managedArtifactsRootOf(config) {
  const dataDir = (config && config.dataDir) || path.join(appRoot(), 'data');
  return path.resolve(dataDir, 'artifacts');
}

function metaDbPathOf(config) {
  const info = resolveMetaDbPath(config);
  return typeof info === 'string' ? info.trim() : (info && typeof info.path === 'string' ? info.path.trim() : '');
}

function isWithinDir(rootDir, targetPath) {
  const r = path.resolve(rootDir);
  const t = path.resolve(targetPath);
  const a = process.platform === 'win32' ? r.toLowerCase() : r;
  const b = process.platform === 'win32' ? t.toLowerCase() : t;
  return b === a || b.startsWith(a + path.sep);
}

function safeSlug(raw, fallback = 'artifact', maxLen = 64) {
  const cleaned = String(raw || '')
    .trim()
    .replace(/[\\/:*?"<>|\x00-\x1f]/g, '-')
    .replace(/\s+/g, '-')
    .replace(/-+/g, '-')
    .replace(/^\.+|\.+$/g, '')
    .replace(/^-+|-+$/g, '')
    .slice(0, maxLen);
  return cleaned || fallback;
}

function safeSessionDirName(sessionId) {
  const s = String(sessionId || '').trim();
  if (!s) return '_shared';
  if (/^[\w-]{1,96}$/.test(s)) return s;
  return safeSlug(s, '_shared', 64);
}

function ensureManagedSource(db, { sourceId, namespace, rawPath }) {
  const normRoot = path.resolve(rawPath);
  fs.mkdirSync(normRoot, { recursive: true });
  const existing = db.prepare('select source_id, raw_path from sources where source_id = ?').get(sourceId);
  if (existing) return existing;
  const now = new Date().toISOString();
  db.prepare([
    'insert or ignore into sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at, meta_json)',
    "values (?, 'v4-mirror', ?, 'mirror', ?, 'dir', ?, ?, ?)",
  ].join(' ')).run(
    sourceId,
    namespace,
    normRoot,
    now,
    now,
    JSON.stringify({ managedBy: 'artifacts-http' }),
  );
  return db.prepare('select source_id, raw_path from sources where source_id = ?').get(sourceId);
}

function openWritableMetaStore(config) {
  const dbPath = metaDbPathOf(config);
  if (!dbPath) {
    const err = new Error('无法解析 meta.sqlite 路径');
    err.statusCode = 503;
    throw err;
  }
  fs.mkdirSync(path.dirname(dbPath), { recursive: true });
  return openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
}

function openReadonlyMetaStoreIfExists(config) {
  const dbPath = metaDbPathOf(config);
  if (!dbPath || !fs.existsSync(dbPath)) return null;
  try {
    return openMetaStore({ path: dbPath, mode: 'readonly' });
  } catch {
    return null;
  }
}

function decorateArtifact(art, extra = {}) {
  if (!art) return null;
  return {
    ...art,
    id: art.artifactId,
    sessionId: art.producerSession || null,
    registered: extra.registered !== undefined ? Boolean(extra.registered) : true,
    ...(extra.absPath ? { pathTail: redactHome(extra.absPath) } : {}),
  };
}

function inferKindFromRelPath(relPath) {
  const ext = path.extname(String(relPath || '')).toLowerCase();
  if (KIND_BY_EXT[ext]) return KIND_BY_EXT[ext];
  const base = path.basename(String(relPath || '')).toLowerCase();
  if (base.includes('plan')) return 'plan';
  if (base.includes('report') || base.includes('summary') || base.includes('walkthrough')) return 'report';
  return 'file';
}

function scanManagedArtifactsReadonly(config, { sessionId = null, kind = null } = {}) {
  const root = managedArtifactsRootOf(config);
  if (!fs.existsSync(root)) return [];
  const rootReal = tryRealpath(root) || path.resolve(root);
  const results = [];
  const pushFile = (absFile, relPosix, inferredSession) => {
    if (results.length >= MAX_SCAN_FILES) return;
    if (isDeniedArtifactPath(absFile)) return;
    const realFile = tryRealpath(absFile);
    if (!realFile || !isWithinDir(rootReal, realFile) || isDeniedArtifactPath(realFile)) return;
    let st;
    try { st = fs.statSync(realFile); } catch { return; }
    if (!st.isFile()) return;
    const inferredKind = inferKindFromRelPath(relPosix);
    if (kind && inferredKind !== kind) return;
    const id = artifactIdFor('v4-artifacts', relPosix);
    const iso = st.mtime.toISOString();
    results.push({
      artifactId: id,
      id,
      sourceId: 'v4-artifacts',
      relPath: relPosix,
      kind: inferredKind,
      title: path.basename(relPosix),
      producerSession: inferredSession || null,
      sessionId: inferredSession || null,
      producerTask: null,
      createdAt: st.birthtime ? st.birthtime.toISOString() : iso,
      updatedAt: iso,
      status: 'present',
      reviewStatus: 'pending',
      comments: [],
      commentsCount: 0,
      bytes: st.size,
      sha256: null,
      metadata: { discoveredFromDisk: true },
      metadataJson: null,
      lastSeenAt: iso,
      registered: false,
      _absPath: realFile,
    });
  };

  if (sessionId) {
    const dirName = safeSessionDirName(sessionId);
    const subDir = path.join(root, dirName);
    const subReal = tryRealpath(subDir);
    if (subReal && isWithinDir(rootReal, subReal) && fs.existsSync(subReal)) {
      let entries = [];
      try { entries = fs.readdirSync(subDir, { withFileTypes: true }); } catch { entries = []; }
      for (const ent of entries) {
        if ((!ent.isFile() && !ent.isSymbolicLink()) || ent.name.startsWith('.')) continue;
        const abs = path.join(subDir, ent.name);
        pushFile(abs, `${dirName}/${ent.name}`, sessionId);
      }
    }
    return results;
  }

  let top = [];
  try { top = fs.readdirSync(root, { withFileTypes: true }); } catch { top = []; }
  for (const ent of top) {
    if (results.length >= MAX_SCAN_FILES) break;
    if (ent.name.startsWith('.')) continue;
    const full = path.join(root, ent.name);
    if (ent.isFile() || ent.isSymbolicLink()) {
      pushFile(full, ent.name, null);
    } else if (ent.isDirectory()) {
      const subReal = tryRealpath(full);
      if (!subReal || !isWithinDir(rootReal, subReal)) continue;
      let sub = [];
      try { sub = fs.readdirSync(full, { withFileTypes: true }); } catch { sub = []; }
      const inferredSession = ent.name === '_shared' ? null : ent.name;
      for (const child of sub) {
        if (results.length >= MAX_SCAN_FILES) break;
        if ((!child.isFile() && !child.isSymbolicLink()) || child.name.startsWith('.')) continue;
        pushFile(path.join(full, child.name), `${ent.name}/${child.name}`, inferredSession);
      }
    }
  }
  return results;
}

function readArtifactContentFromDisk(absPath, kind) {
  if (!absPath || !fs.existsSync(absPath)) {
    return { content: null, contentEncoding: null, contentTruncated: false, mimeType: null, contentError: 'file-missing' };
  }
  const ext = path.extname(absPath).toLowerCase();
  const imgMime = IMAGE_MIME_BY_EXT[ext] || null;

  if (imgMime && imgMime !== 'image/svg+xml') {
    const st = fs.statSync(absPath);
    if (st.size > MAX_IMAGE_ARTIFACT_BYTES) {
      return {
        content: null,
        contentEncoding: 'base64',
        contentTruncated: true,
        mimeType: imgMime,
        contentError: 'image-exceeds-4mb-limit',
      };
    }
    const buf = fs.readFileSync(absPath);
    return {
      content: buf.toString('base64'),
      contentEncoding: 'base64',
      contentTruncated: false,
      mimeType: imgMime,
      contentError: null,
    };
  }

  const st = fs.statSync(absPath);
  const readBytes = Math.min(st.size, MAX_READ_TEXT_BYTES);
  const fd = fs.openSync(absPath, 'r');
  try {
    const buf = Buffer.alloc(readBytes);
    const actual = fs.readSync(fd, buf, 0, readBytes, 0);
    const rawText = buf.subarray(0, actual).toString('utf8');
    const mimeType = imgMime || (ext === '.md' ? 'text/markdown; charset=utf-8'
      : (ext === '.diff' || ext === '.patch' || kind === 'diff' ? 'text/x-diff; charset=utf-8'
        : (ext === '.json' ? 'application/json; charset=utf-8' : 'text/plain; charset=utf-8')));
    return {
      content: redactArtifactText(rawText),
      contentEncoding: 'utf8',
      contentTruncated: st.size > MAX_READ_TEXT_BYTES,
      mimeType,
      contentError: null,
    };
  } finally {
    try { fs.closeSync(fd); } catch {}
  }
}

function decodeImageInput(rawContent, explicitMime) {
  let mime = String(explicitMime || '').trim().toLowerCase();
  let b64 = String(rawContent || '').trim();
  if (b64.startsWith('data:')) {
    const m = /^data:([^;,\s]+);base64,([\s\S]+)$/i.exec(b64);
    if (!m) return { ok: false, error: '图片 data URI 格式无效（仅支持 base64）' };
    if (!mime) mime = String(m[1] || '').trim().toLowerCase();
    b64 = m[2];
  }
  if (!mime) mime = 'image/png';
  if (mime === 'image/jpg') mime = 'image/jpeg';
  if (!EXT_BY_IMAGE_MIME[mime]) {
    return { ok: false, error: '不支持的图片类型: ' + mime };
  }
  b64 = b64.replace(/\s+/g, '');
  if (!b64 || b64.length % 4 === 1 || !/^[A-Za-z0-9+/]+={0,2}$/.test(b64)) {
    return { ok: false, error: '图片 base64 编码无效' };
  }
  const buf = Buffer.from(b64, 'base64');
  if (buf.length === 0 || buf.length > MAX_IMAGE_ARTIFACT_BYTES) {
    return { ok: false, error: '图片体积为空或超过 4MB 安全上限' };
  }
  return { ok: true, buf, mime, ext: EXT_BY_IMAGE_MIME[mime] };
}

function writeFileAtomicSync(absPath, contentOrBuf) {
  fs.mkdirSync(path.dirname(absPath), { recursive: true });
  const tmp = absPath + '.' + process.pid + '.' + Date.now() + '.tmp';
  try {
    if (Buffer.isBuffer(contentOrBuf)) fs.writeFileSync(tmp, contentOrBuf);
    else fs.writeFileSync(tmp, String(contentOrBuf), 'utf8');
    fs.renameSync(tmp, absPath);
  } catch (err) {
    try { if (fs.existsSync(tmp)) fs.unlinkSync(tmp); } catch {}
    throw err;
  }
}

function formatReviewFeedback({ artifact, decision, reviewStatus, addedComments, author }) {
  const decisionLabel = decision === 'proceed'
    ? 'Proceed（已批准放行，可继续下一步执行）'
    : (decision === 'reject'
      ? 'Reject（已退回修改，请先按批注修正方案/代码后再推进）'
      : 'Comment（已附审阅批注，请先消化反馈并调整方案）');
  const lines = [
    '[Artifact 审阅反馈]',
    `- 产物：${artifact.title || artifact.relPath}（id=${artifact.artifactId}，kind=${artifact.kind}）`,
    `- 审阅人：${author || 'user'}`,
    `- 决策：${decisionLabel}`,
    `- 当前审阅状态：${reviewStatus}`,
  ];
  if (Array.isArray(addedComments) && addedComments.length > 0) {
    lines.push(`- 本次新增批注（${addedComments.length} 条）：`);
    for (let i = 0; i < addedComments.length; i++) {
      const c = addedComments[i];
      const loc = c.line ? `[L${c.line}] ` : '';
      const q = c.quote ? `「${String(c.quote).slice(0, 160)}」→ ` : '';
      lines.push(`  ${i + 1}. ${loc}${q}${c.text}`);
    }
  }
  return lines.join('\n');
}

export function isArtifactsPath(pathname) {
  const p = String(pathname || '');
  return p === '/api/artifacts' || p.startsWith('/api/artifacts/');
}

/**
 * 处理 /api/artifacts 全套 REST 接口。
 * @returns {Promise<boolean>} true = 已处理；false = 非 Artifact 路径
 */
export async function handleArtifactsHttp(req, res, url, deps = {}) {
  const p = url.pathname;
  if (!isArtifactsPath(p)) return false;

  const {
    config = {},
    store = null,
    harnessRuntime = null,
    bus = null,
    isLoopbackReq = defaultIsLoopbackReq,
    readBody = null,
    readonly = false,
  } = deps;
  const method = String(req.method || 'GET').toUpperCase();
  const isGetOrHead = method === 'GET' || method === 'HEAD';

  // H1 硬守卫：全部 Artifact 路由（含 GET 列举与详情读取）仅允许本机回环访问
  if (!isLoopbackReq(req)) {
    return sendJson(res, 403, {
      ok: false,
      code: 'LOOPBACK_ONLY',
      error: 'Artifact 审阅账本接口仅允许本机回环访问',
    });
  }

  // ── GET /api/artifacts ────────────────────────────────────────────────
  if (p === '/api/artifacts' && isGetOrHead) {
    const sessionId = String(url.searchParams.get('sessionId') || '').trim() || null;
    const kind = String(url.searchParams.get('kind') || '').trim().toLowerCase() || null;
    const status = String(url.searchParams.get('status') || '').trim().toLowerCase() || null;
    const reviewStatus = String(url.searchParams.get('reviewStatus') || '').trim().toLowerCase() || null;
    const scan = url.searchParams.get('scan') !== '0';
    const rawLimit = Number(url.searchParams.get('limit'));
    const limit = Number.isFinite(rawLimit) && rawLimit > 0 ? Math.min(500, Math.floor(rawLimit)) : 100;
    const rawOffset = Number(url.searchParams.get('offset'));
    const offset = Number.isFinite(rawOffset) && rawOffset >= 0 ? Math.floor(rawOffset) : 0;

    let dbItems = [];
    let dbTotal = 0;
    const meta = openReadonlyMetaStoreIfExists(config);
    if (meta) {
      try {
        const listed = listArtifacts(meta.db, {
          sessionId,
          kind,
          status,
          reviewStatus,
          limit,
          offset,
          orderBy: 'updated',
        });
        dbItems = listed.items.map((a) => decorateArtifact(a, { registered: true }));
        dbTotal = listed.total;
      } catch (err) {
        if (err && (err.code === 'INVALID_INPUT' || err.code === 'ARTIFACT_STATUS_INVALID')) {
          return sendJson(res, 400, { ok: false, code: err.code, error: err.message });
        }
        // 库尚未迁移到 v5 等情况不炸掉只读列表，退回磁盘扫描
        dbItems = [];
        dbTotal = 0;
      } finally {
        try { meta.close(); } catch {}
      }
    }

    const seenIds = new Set(dbItems.map((x) => x.artifactId));
    let merged = dbItems.slice();
    let scannedCount = 0;
    if (scan && offset === 0 && (!status || status === 'present') && (!reviewStatus || reviewStatus === 'pending')) {
      const scanned = scanManagedArtifactsReadonly(config, { sessionId, kind });
      for (const item of scanned) {
        if (seenIds.has(item.artifactId)) continue;
        seenIds.add(item.artifactId);
        const { _absPath, ...clean } = item;
        merged.push(clean);
        scannedCount += 1;
      }
      if (scannedCount > 0) {
        merged.sort((a, b) => String(b.updatedAt || '').localeCompare(String(a.updatedAt || '')));
        if (merged.length > limit) merged = merged.slice(0, limit);
      }
    }

    return sendJson(res, 200, {
      ok: true,
      total: dbTotal + scannedCount,
      registeredTotal: dbTotal,
      scannedUnregistered: scannedCount,
      limit,
      offset,
      items: merged,
    });
  }

  // ── POST /api/artifacts ───────────────────────────────────────────────
  if (p === '/api/artifacts' && method === 'POST') {
    if (!isLoopbackReq(req)) {
      return sendJson(res, 403, { ok: false, error: '只接受本机回环操作' });
    }
    if (readonly) {
      return sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式禁止注册产物' });
    }
    let body = {};
    try { body = readBody ? await readBody(req, 8 * 1024 * 1024) : (req.body || {}); }
    catch (err) {
      return sendJson(res, err.statusCode || 400, { ok: false, error: String((err && err.message) || err) });
    }
    if (!body || typeof body !== 'object' || Array.isArray(body)) {
      return sendJson(res, 400, { ok: false, error: '请求体必须是 JSON 对象' });
    }

    const kind = String(body.kind || 'report').trim().toLowerCase();
    if (!/^[a-z][a-z0-9-]{0,31}$/.test(kind)) {
      return sendJson(res, 400, { ok: false, error: '非法 kind（需匹配 /^[a-z][a-z0-9-]{0,31}$/，推荐 plan | report | diff | image | code）' });
    }
    const sessionId = String(body.sessionId || body.producerSession || '').trim() || null;
    const producerTask = body.producerTask ? String(body.producerTask).trim().slice(0, 256) : null;
    const title = body.title ? String(body.title).trim().slice(0, 512) : null;
    const metadata = (body.metadata && typeof body.metadata === 'object' && !Array.isArray(body.metadata))
      ? body.metadata
      : undefined;

    const hasInlineContent = body.content !== undefined && body.content !== null;
    const rawInputPath = typeof body.path === 'string' && body.path.trim() ? body.path.trim() : null;
    if (!hasInlineContent && !rawInputPath) {
      return sendJson(res, 400, { ok: false, error: '必须提供 content（内联正文）或 path（磁盘路径）之一' });
    }

    let meta = null;
    try {
      meta = openWritableMetaStore(config);
      ensureArtifactReviewColumns(meta.db);

      let targetSourceId = body.sourceId ? String(body.sourceId).trim() : '';
      let registerPath = '';
      let absFile = '';

      if (hasInlineContent) {
        const managedRoot = managedArtifactsRootOf(config);
        ensureManagedSource(meta.db, {
          sourceId: 'v4-artifacts',
          namespace: 'v4art',
          rawPath: managedRoot,
        });
        targetSourceId = 'v4-artifacts';

        let fileData;
        let inferredExt = EXT_BY_KIND[kind] || '.txt';
        if (kind === 'image' && (body.encoding === 'base64' || String(body.content).trim().startsWith('data:'))) {
          const decoded = decodeImageInput(body.content, body.mimeType);
          if (!decoded.ok) {
            return sendJson(res, 400, { ok: false, error: decoded.error });
          }
          fileData = decoded.buf;
          inferredExt = decoded.ext;
        } else {
          const text = String(body.content);
          if (Buffer.byteLength(text, 'utf8') > MAX_TEXT_ARTIFACT_BYTES) {
            return sendJson(res, 400, { ok: false, error: '文本产物超过 2MB 上限' });
          }
          fileData = text;
        }

        const dirName = safeSessionDirName(sessionId);
        let baseName;
        if (typeof body.filename === 'string' && body.filename.trim()) {
          const rawFn = body.filename.trim().replace(/\\/g, '/').split('/').pop();
          const parsed = path.parse(rawFn || '');
          const ext = parsed.ext && /^\.[a-z0-9]{1,12}$/i.test(parsed.ext) ? parsed.ext.toLowerCase() : inferredExt;
          baseName = safeSlug(parsed.name, kind, 72) + ext;
        } else {
          const stem = safeSlug(title || kind, kind, 48);
          baseName = `${stem}-${Date.now().toString(36)}${inferredExt}`;
        }

        registerPath = `${dirName}/${baseName}`;
        absFile = path.resolve(managedRoot, dirName, baseName);
        const managedRootReal = resolveRealPathBestEffort(managedRoot);
        const absRealTarget = resolveRealPathBestEffort(absFile);
        if (!isWithinDir(managedRoot, absFile) || !isWithinDir(managedRootReal, absRealTarget) || isDeniedArtifactPath(absFile) || isDeniedArtifactPath(absRealTarget)) {
          return sendJson(res, 403, { ok: false, code: 'SENSITIVE_FILE_DENIED', error: '非法或敏感产物文件名/路径' });
        }
        writeFileAtomicSync(absFile, fileData);
      } else {
        // 注册磁盘已有文件：严格校验词法 + realpath 物理边界与敏感黑名单，且限制 64MB 单文件体积
        const managedRoot = managedArtifactsRootOf(config);
        const workspaceRoot = config && config.workspace ? path.resolve(config.workspace) : null;
        const soulRoot = config && config.soul && config.soul.root ? path.resolve(config.soul.root) : null;
        const allowedRoots = [managedRoot, workspaceRoot, soulRoot].filter(Boolean);
        const realAllowedRoots = allowedRoots.map((r) => resolveRealPathBestEffort(r));
        const isInAllowedRealRoot = (cand) => realAllowedRoots.some((r) => isWithinDir(r, cand));

        const checkDiskFileSafety = (lexPath, expectedRootReal) => {
          if (isDeniedArtifactPath(lexPath)) {
            return { ok: false, status: 403, code: 'SENSITIVE_FILE_DENIED', error: '拒绝注册敏感凭证、配置或个人简历文件为产物' };
          }
          const realPath = tryRealpath(lexPath);
          if (realPath) {
            if (isDeniedArtifactPath(realPath)) {
              return { ok: false, status: 403, code: 'SENSITIVE_FILE_DENIED', error: '拒绝注册指向敏感凭证、配置或个人简历文件的符号链接产物' };
            }
            if (expectedRootReal && !isWithinDir(expectedRootReal, realPath)) {
              return { ok: false, status: 403, code: 'ARTIFACT_PATH_ESCAPE', error: '符号链接或物理路径逃逸出允许根目录' };
            }
            try {
              const st = fs.statSync(realPath);
              if (st.isFile() && st.size > MAX_DISK_ARTIFACT_BYTES) {
                return { ok: false, status: 413, code: 'ARTIFACT_TOO_LARGE', error: '磁盘产物超过 64MB 安全体积上限' };
              }
            } catch {}
          }
          return { ok: true, realPath };
        };

        if (targetSourceId) {
          const srcRow = meta.db.prepare('select source_id, raw_path from sources where source_id = ?').get(targetSourceId);
          if (!srcRow) {
            return sendJson(res, 404, { ok: false, code: 'SOURCE_NOT_FOUND', error: '未找到指定 sourceId: ' + targetSourceId });
          }
          const srcReal = resolveRealPathBestEffort(srcRow.raw_path);
          if (!isInAllowedRealRoot(srcReal)) {
            return sendJson(res, 403, {
              ok: false,
              code: 'PATH_OUTSIDE_ALLOWED_ROOTS',
              error: '指定 sourceId 的根目录不在允许的托管 artifacts / 工作区 / 书房目录内',
            });
          }
          absFile = path.isAbsolute(rawInputPath) ? path.resolve(rawInputPath) : path.resolve(srcRow.raw_path, rawInputPath);
          const safety = checkDiskFileSafety(absFile, srcReal);
          if (!safety.ok) {
            return sendJson(res, safety.status, { ok: false, code: safety.code, error: safety.error });
          }
          registerPath = rawInputPath;
        } else {
          const resolvedAbs = path.isAbsolute(rawInputPath)
            ? path.resolve(rawInputPath)
            : path.resolve(workspaceRoot || managedRoot, rawInputPath);

          let matchedRoot = null;
          let matchedSourceSpec = null;
          if (isWithinDir(managedRoot, resolvedAbs)) {
            matchedRoot = managedRoot;
            matchedSourceSpec = { sourceId: 'v4-artifacts', namespace: 'v4art', rawPath: managedRoot };
          } else if (workspaceRoot && isWithinDir(workspaceRoot, resolvedAbs)) {
            matchedRoot = workspaceRoot;
            matchedSourceSpec = { sourceId: 'v4-workspace', namespace: 'v4ws', rawPath: workspaceRoot };
          } else if (soulRoot && isWithinDir(soulRoot, resolvedAbs)) {
            matchedRoot = soulRoot;
            matchedSourceSpec = { sourceId: 'v4-soul', namespace: 'v4soul', rawPath: soulRoot };
          }

          if (!matchedRoot) {
            // 先检查敏感路径（防止未授权探测同时给准确错误码），若非敏感则报越界
            if (isDeniedArtifactPath(resolvedAbs)) {
              return sendJson(res, 403, { ok: false, code: 'SENSITIVE_FILE_DENIED', error: '拒绝注册敏感凭证、配置或个人简历文件为产物' });
            }
            return sendJson(res, 403, {
              ok: false,
              code: 'PATH_OUTSIDE_ALLOWED_ROOTS',
              error: '产物路径必须位于托管 artifacts 目录、工作区或书房根目录内',
            });
          }

          const matchedRootReal = resolveRealPathBestEffort(matchedRoot);
          const safety = checkDiskFileSafety(resolvedAbs, matchedRootReal);
          if (!safety.ok) {
            return sendJson(res, safety.status, { ok: false, code: safety.code, error: safety.error });
          }
          ensureManagedSource(meta.db, matchedSourceSpec);
          targetSourceId = matchedSourceSpec.sourceId;
          absFile = resolvedAbs;
          registerPath = resolvedAbs;
        }
      }

      const reg = registerArtifact(meta.db, {
        sourceId: targetSourceId,
        path: registerPath,
        kind,
        title: title || path.basename(absFile || registerPath),
        producerSession: sessionId,
        producerTask,
        metadata,
      });

      const decorated = decorateArtifact(reg.artifact, { registered: true, absPath: reg.path });
      const action = reg.outcome === 'inserted' ? 'registered' : reg.outcome;
      if (bus && typeof bus.emit === 'function') {
        try {
          bus.emit('artifact:event', {
            action,
            sessionId: decorated.producerSession || null,
            artifact: decorated,
          })?.catch?.(() => {});
        } catch {}
      }

      return sendJson(res, reg.outcome === 'inserted' ? 201 : 200, {
        ok: true,
        outcome: reg.outcome,
        action,
        artifact: decorated,
        eventsAppended: reg.eventsAppended,
      });
    } catch (err) {
      const code = (err && err.code) || 'ARTIFACT_REGISTER_ERROR';
      const status = (code === 'INVALID_INPUT' || code === 'ARTIFACT_NOT_A_FILE')
        ? 400
        : (code === 'ARTIFACT_PATH_ESCAPE' || code === 'PATH_OUTSIDE_SOURCE_ROOT' || code === 'SENSITIVE_FILE_DENIED'
          ? 403
          : (code === 'ARTIFACT_FILE_MISSING' || code === 'SOURCE_NOT_FOUND' ? 404 : (err.statusCode || 500)));
      return sendJson(res, status, { ok: false, code, error: redactHome(String((err && err.message) || err)) });
    } finally {
      if (meta) try { meta.close(); } catch {}
    }
  }

  // ── POST /api/artifacts/:id/review ────────────────────────────────────
  const mReview = p.match(/^\/api\/artifacts\/([^/]+)\/review$/);
  if (mReview) {
    if (method !== 'POST') {
      return sendJson(res, 405, { ok: false, error: '只支持 POST' });
    }
    if (!isLoopbackReq(req)) {
      return sendJson(res, 403, { ok: false, error: '只接受本机回环操作' });
    }
    if (readonly) {
      return sendJson(res, 403, { ok: false, code: 'SOUL_READONLY', error: '只读模式禁止提交产物审阅' });
    }
    let artifactId = '';
    try { artifactId = decodeURIComponent(mReview[1]).trim(); }
    catch { return sendJson(res, 400, { ok: false, error: '非法 artifactId 编码' }); }
    if (!artifactId || artifactId.length > 128 || /[\\/\0]/.test(artifactId)) {
      return sendJson(res, 400, { ok: false, error: '非法 artifactId' });
    }

    let body = {};
    try { body = readBody ? await readBody(req, 2 * 1024 * 1024) : (req.body || {}); }
    catch (err) {
      return sendJson(res, err.statusCode || 400, { ok: false, error: String((err && err.message) || err) });
    }
    const decision = String((body && body.decision) || '').trim().toLowerCase();
    if (!ARTIFACT_REVIEW_DECISIONS.includes(decision)) {
      return sendJson(res, 400, {
        ok: false,
        code: 'INVALID_INPUT',
        error: 'decision 必须是 ' + ARTIFACT_REVIEW_DECISIONS.join(' | '),
      });
    }

    let meta = null;
    try {
      meta = openWritableMetaStore(config);
      const rev = reviewArtifact(meta.db, { artifactId }, {
        decision,
        comments: body.comments,
        author: body.author,
        reviewStatus: body.reviewStatus,
      });

      const decorated = decorateArtifact(rev.artifact, { registered: true });
      const targetSessionId = String((body && body.sessionId) || decorated.producerSession || '').trim() || null;
      const author = String((body && body.author) || 'user').trim() || 'user';
      const feedbackText = formatReviewFeedback({
        artifact: decorated,
        decision: rev.decision,
        reviewStatus: rev.reviewStatus,
        addedComments: rev.addedComments,
        author,
      });

      let sessionFeedback = { injected: false, sessionId: targetSessionId, reason: 'no_target_session' };
      if (targetSessionId) {
        if (harnessRuntime && typeof harnessRuntime.steer === 'function') {
          const steerRes = harnessRuntime.steer(targetSessionId, feedbackText, {
            source: 'artifact-review',
            artifactId: decorated.artifactId,
            decision: rev.decision,
          });
          sessionFeedback = {
            injected: Boolean(steerRes && steerRes.ok),
            sessionId: targetSessionId,
            mode: (steerRes && steerRes.mode) || 'steer',
            steerId: (steerRes && steerRes.steerId) || null,
            queueDepth: (steerRes && steerRes.queueDepth) ?? null,
          };
          // 同步在已存在的会话帧中写入审计事件（不新建空会话）
          try {
            if (store && typeof store.load === 'function' && store.load(targetSessionId)) {
              store.append(targetSessionId, FRAME.EVENT, {
                kind: 'artifact-review',
                artifactId: decorated.artifactId,
                decision: rev.decision,
                reviewStatus: rev.reviewStatus,
                commentsCount: rev.addedComments.length,
                steerId: sessionFeedback.steerId,
                feedback: feedbackText,
              });
            }
          } catch { /* 审计帧失败不阻断审阅闭环 */ }
        } else if (store && typeof store.load === 'function' && store.load(targetSessionId)) {
          store.append(targetSessionId, FRAME.EVENT, {
            kind: 'artifact-review',
            artifactId: decorated.artifactId,
            decision: rev.decision,
            reviewStatus: rev.reviewStatus,
            commentsCount: rev.addedComments.length,
            feedback: feedbackText,
          });
          sessionFeedback = {
            injected: true,
            sessionId: targetSessionId,
            mode: 'event-frame',
          };
        } else {
          sessionFeedback = {
            injected: false,
            sessionId: targetSessionId,
            reason: 'session_queue_unavailable',
          };
        }
      }

      if (bus && typeof bus.emit === 'function') {
        try {
          bus.emit('artifact:event', {
            action: 'reviewed',
            decision: rev.decision,
            reviewStatus: rev.reviewStatus,
            sessionId: targetSessionId,
            artifact: decorated,
          })?.catch?.(() => {});
        } catch {}
      }

      return sendJson(res, 200, {
        ok: true,
        artifact: decorated,
        decision: rev.decision,
        fromReviewStatus: rev.fromReviewStatus,
        reviewStatus: rev.reviewStatus,
        addedComments: rev.addedComments,
        eventId: rev.eventId,
        feedbackText,
        sessionFeedback,
      });
    } catch (err) {
      const code = (err && err.code) || 'ARTIFACT_REVIEW_ERROR';
      const status = code === 'ARTIFACT_NOT_FOUND'
        ? 404
        : (code === 'INVALID_INPUT' ? 400 : (code === 'READONLY' ? 403 : (err.statusCode || 500)));
      return sendJson(res, status, { ok: false, code, error: redactHome(String((err && err.message) || err)) });
    } finally {
      if (meta) try { meta.close(); } catch {}
    }
  }

  // ── GET /api/artifacts/:id ────────────────────────────────────────────
  const mOne = p.match(/^\/api\/artifacts\/([^/]+)$/);
  if (mOne) {
    if (!isGetOrHead) {
      return sendJson(res, 405, { ok: false, error: '只支持 GET / HEAD' });
    }
    let artifactId = '';
    try { artifactId = decodeURIComponent(mOne[1]).trim(); }
    catch { return sendJson(res, 400, { ok: false, error: '非法 artifactId 编码' }); }
    if (!artifactId || artifactId.length > 128 || /[\\/\0]/.test(artifactId)) {
      return sendJson(res, 400, { ok: false, error: '非法 artifactId' });
    }

    const meta = openReadonlyMetaStoreIfExists(config);
    if (meta) {
      try {
        const art = getArtifact(meta.db, { artifactId });
        if (art) {
          const verified = verifyArtifact(meta.db, { artifactId });
          // H2 防 TOCTOU / 同根 symlink：读取前强制对物理路径与词法路径复检敏感黑名单
          if (isDeniedArtifactPath(verified && verified.realPath) || isDeniedArtifactPath(verified && verified.path) || isDeniedArtifactPath(art.relPath)) {
            return sendJson(res, 403, {
              ok: false,
              code: 'SENSITIVE_FILE_DENIED',
              error: '拒绝读取敏感凭证、配置或个人简历文件内容',
            });
          }
          const evs = listArtifactEvents(meta.db, { artifactId }, { limit: 50 });
          const diskRead = verified && verified.checks && verified.checks.exists && verified.checks.pathSafe && verified.realPath
            ? readArtifactContentFromDisk(verified.realPath, art.kind)
            : { content: null, contentEncoding: null, contentTruncated: false, mimeType: null, contentError: (verified && verified.reason) || 'missing' };

          const decorated = decorateArtifact(art, { registered: true, absPath: verified && verified.path });
          return sendJson(res, 200, {
            ok: true,
            artifact: decorated,
            content: diskRead.content,
            contentEncoding: diskRead.contentEncoding,
            contentTruncated: diskRead.contentTruncated,
            mimeType: diskRead.mimeType,
            contentError: diskRead.contentError,
            comments: decorated.comments,
            verify: {
              state: verified.state,
              checks: verified.checks,
              disk: verified.disk,
              needsReregister: verified.needsReregister,
              reason: verified.reason,
            },
            events: evs.items,
          });
        }
      } catch (err) {
        if (err && err.code && err.code !== 'ARTIFACT_NOT_FOUND') {
          return sendJson(res, 500, { ok: false, code: err.code, error: redactHome(String((err && err.message) || err)) });
        }
      } finally {
        try { meta.close(); } catch {}
      }
    }

    // 兜底：若该 id 对应磁盘托管目录下尚未登记的文件，也允许只读预览（同步校验物理敏感黑名单）
    const scanned = scanManagedArtifactsReadonly(config, {});
    const found = scanned.find((x) => x.artifactId === artifactId);
    if (found) {
      if (isDeniedArtifactPath(found._absPath) || isDeniedArtifactPath(found.relPath)) {
        return sendJson(res, 403, { ok: false, code: 'SENSITIVE_FILE_DENIED', error: '拒绝读取敏感文件内容' });
      }
      const diskRead = readArtifactContentFromDisk(found._absPath, found.kind);
      const { _absPath, ...clean } = found;
      return sendJson(res, 200, {
        ok: true,
        artifact: clean,
        content: diskRead.content,
        contentEncoding: diskRead.contentEncoding,
        contentTruncated: diskRead.contentTruncated,
        mimeType: diskRead.mimeType,
        contentError: diskRead.contentError,
        comments: [],
        verify: { state: 'present', checks: { pathSafe: true, exists: true, isFile: true, bytesMatch: true, sha256Match: false }, needsReregister: true, reason: 'unregistered-on-disk' },
        events: [],
      });
    }

    return sendJson(res, 404, { ok: false, code: 'ARTIFACT_NOT_FOUND', error: '找不到产物: ' + artifactId });
  }

  return sendJson(res, 404, { ok: false, error: '没有这个 Artifact 路由: ' + p });
}
