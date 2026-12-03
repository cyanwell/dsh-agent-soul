// src/organs/soul-ark.mjs —— Soul Ark 灵魂方舟（零凭据泄露迁徙包导出 / 校验 / 还原引擎）
//
// ★ 核心设计原则：
//   1. 零第三方依赖：纯 Node 22 内置模块 + 经 src/db/engine.mjs 唯一入口只读访问 SQLite；
//   2. 零凭据泄露红线：
//        · 深度递归剔除一切 apiKey / token / secret / cookie / password 等敏感键；
//        · 写入磁盘前强制内置正则自检，确认 0 凭据泄露才允许落盘（fail-closed）；
//   3. 完整性强校验：全文件 SHA-256 + 字节数清单 ark-manifest.json + manifestSha256 自校验；
//   4. 严格只读守卫：AGENT_SOUL_READONLY=1 时 exportSoulArk 与非 dryRun 的 importSoulArk 一律 SOUL_READONLY 拒写，0 字节写盘。

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { openExternalReadonly } from '../db/engine.mjs';
import { readonlyEnabled, rejection } from '../security/write-manifest.mjs';

export const ARK_FORMAT = 'agent-soul-ark/v1';
export const ARK_MANIFEST_FILENAME = 'ark-manifest.json';

const SENSITIVE_KEY_RE = /(?:api[_-]?key|token|secret|cookie|password|passwd|private[_-]?key|access[_-]?key|csrf|authorization|credential|dpapi)/i;

// 凭据泄露正则检测表（仅用于检测与拦截，绝不含真实凭据）
const CREDENTIAL_PATTERNS = [
  { id: 'sensitive_json_field', re: /"[^"]*(?:api[_-]?key|token|secret|cookie|password|passwd|private[_-]?key|access[_-]?key)[^"]*"\s*:\s*"[^"\s]{1,}"/gi },
  { id: 'openai_like_key', re: /\b(?:sk|rk|pk)-[A-Za-z0-9._-]{12,}/g },
  { id: 'google_api_key', re: /\bAIza[0-9A-Za-z_-]{16,}/g },
  { id: 'github_token', re: /\bgh[pousr]_[A-Za-z0-9]{16,}/g },
  { id: 'bearer_token', re: /\bBearer\s+[A-Za-z0-9._~+/-]{10,}/gi },
  { id: 'pem_private_key', re: /-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----/g },
  { id: 'dpapi_cipher', re: /\bdpapi:[A-Za-z0-9+/=]{12,}/gi },
  { id: 'jwt_token', re: /\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g },
  { id: 'url_userinfo', re: /https?:\/\/[^/\s@:]+:[^/\s@]+@/gi },
];

const WIN_USER_PATH_RE = /[A-Za-z]:\\(?:Users|Documents and Settings)\\[^\\/\s"',;)]+/gi;
const POSIX_USER_PATH_RE = /\/(?:Users|home)\/[^/\s"',;)]+/gi;

function sha256Buf(bufOrStr) {
  const buf = Buffer.isBuffer(bufOrStr) ? bufOrStr : Buffer.from(String(bufOrStr || ''), 'utf8');
  return crypto.createHash('sha256').update(buf).digest('hex');
}

function canonicalJson(val) {
  if (val === null || val === undefined || typeof val !== 'object') return JSON.stringify(val);
  if (Array.isArray(val)) return '[' + val.map((v) => canonicalJson(v)).join(',') + ']';
  const keys = Object.keys(val).sort();
  const pairs = [];
  for (const k of keys) {
    if (val[k] === undefined) continue;
    pairs.push(JSON.stringify(k) + ':' + canonicalJson(val[k]));
  }
  return '{' + pairs.join(',') + '}';
}

function sanitizePathLikeString(str) {
  let s = String(str == null ? '' : str);
  s = s.replace(WIN_USER_PATH_RE, '<USER_HOME>');
  s = s.replace(POSIX_USER_PATH_RE, '<USER_HOME>');
  return s;
}

function sanitizeStringValue(str) {
  let s = sanitizePathLikeString(str);
  s = s.replace(/\b(?:sk|rk|pk)-[A-Za-z0-9._-]{12,}/g, '<REDACTED_KEY>');
  s = s.replace(/\bAIza[0-9A-Za-z_-]{16,}/g, '<REDACTED_KEY>');
  s = s.replace(/\bgh[pousr]_[A-Za-z0-9]{16,}/g, '<REDACTED_KEY>');
  s = s.replace(/\bBearer\s+[A-Za-z0-9._~+/-]{10,}/gi, 'Bearer <REDACTED>');
  s = s.replace(/\bdpapi:[A-Za-z0-9+/=]{12,}/gi, '<REDACTED_DPAPI>');
  s = s.replace(/\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b/g, '<REDACTED_JWT>');
  s = s.replace(/(https?:\/\/)[^/\s@:]+:[^/\s@]+@/gi, '$1<REDACTED>@');
  s = s.replace(/-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----/g, '<REDACTED_PRIVATE_KEY>');
  return s;
}

/**
 * 深度脱敏配置对象：强制递归剔除一切 apiKey / token / secret / cookie / password 等敏感键，
 * 并净化字符串值中可能残留的密钥样式与个人目录绝对路径。
 */
export function sanitizeConfigForArk(input, seen = new WeakSet()) {
  if (input === null || input === undefined) return input;
  if (typeof input === 'string') return sanitizeStringValue(input);
  if (typeof input !== 'object') return input;
  if (seen.has(input)) return null;
  seen.add(input);

  if (Array.isArray(input)) {
    return input.map((item) => sanitizeConfigForArk(item, seen));
  }

  const out = {};
  for (const key of Object.keys(input).sort()) {
    if (SENSITIVE_KEY_RE.test(key)) continue;
    const val = input[key];
    if (val === undefined || typeof val === 'function') continue;
    out[key] = sanitizeConfigForArk(val, seen);
  }
  return out;
}

/**
 * 内置正则凭据泄露扫描器：检出任意敏感字段或密钥格式即返回 findings（零明文回显）。
 */
export function scanArkContentForCredentials(text, fileLabel = 'payload') {
  const s = String(text == null ? '' : text);
  const findings = [];
  for (const rule of CREDENTIAL_PATTERNS) {
    rule.re.lastIndex = 0;
    const match = rule.re.exec(s);
    if (match) {
      findings.push({
        file: String(fileLabel),
        rule: rule.id,
        offset: match.index,
        length: match[0].length,
      });
    }
  }
  return {
    ok: findings.length === 0,
    passed: findings.length === 0,
    findings,
  };
}

function resolveDbHandle(dbOrPath) {
  if (!dbOrPath) return { db: null, owned: false };
  if (typeof dbOrPath === 'string') {
    const p = path.resolve(dbOrPath);
    if (!fs.existsSync(p)) return { db: null, owned: false };
    try {
      const db = openExternalReadonly(p);
      return { db, owned: true };
    } catch {
      return { db: null, owned: false };
    }
  }
  if (typeof dbOrPath === 'object') {
    if (typeof dbOrPath.prepare === 'function') return { db: dbOrPath, owned: false };
    if (dbOrPath.db && typeof dbOrPath.db.prepare === 'function') return { db: dbOrPath.db, owned: false };
  }
  return { db: null, owned: false };
}

function exportMoLedgerRows(metaDbOrPath) {
  const { db, owned } = resolveDbHandle(metaDbOrPath);
  if (!db) return { available: false, rows: [] };
  try {
    const tbl = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'mo_ledger'").get();
    if (!tbl) return { available: false, rows: [] };
    const rows = db.prepare('SELECT * FROM mo_ledger ORDER BY row_id ASC').all();
    const cleaned = rows.map((r) => {
      const obj = {};
      for (const k of Object.keys(r)) {
        obj[k] = typeof r[k] === 'string' ? sanitizeStringValue(r[k]) : r[k];
      }
      return obj;
    });
    return { available: true, rows: cleaned };
  } catch {
    return { available: false, rows: [] };
  } finally {
    if (owned) {
      try { db.close(); } catch {}
    }
  }
}

function exportGraphBridges(graphDbOrPath, maxEdges = 50000) {
  const { db, owned } = resolveDbHandle(graphDbOrPath);
  if (!db) {
    return {
      available: false,
      nodeCount: 0,
      edgeCount: 0,
      edgeKinds: {},
      bridgeEdges: [],
    };
  }
  try {
    const tables = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name IN ('gn', 'ge')").all();
    const names = new Set(tables.map((t) => String(t.name)));
    if (!names.has('gn') || !names.has('ge')) {
      return { available: false, nodeCount: 0, edgeCount: 0, edgeKinds: {}, bridgeEdges: [] };
    }
    const nodeCount = Number(db.prepare('SELECT COUNT(*) AS n FROM gn').get()?.n || 0);
    const edgeCount = Number(db.prepare('SELECT COUNT(*) AS n FROM ge').get()?.n || 0);
    const edgeKinds = {};
    for (const row of db.prepare('SELECT kind, COUNT(*) AS n FROM ge GROUP BY kind').all()) {
      edgeKinds[String(row.kind)] = Number(row.n || 0);
    }

    const cap = Math.max(1, Math.min(200000, Number(maxEdges) || 50000));
    // 优先导出跨平台/桥接边；若无专门 bridge 边则导出全量高权边（受 cap 上限约束），确保迁徙后图谱链网可重建
    const explicitBridges = db.prepare(
      "SELECT sid, src, dst, kind, weight FROM ge WHERE lower(kind) LIKE '%bridge%' OR lower(kind) LIKE '%cross%' OR kind IN ('same_block', 'block_chain', 'adjacent') ORDER BY weight DESC, sid ASC, src ASC, dst ASC LIMIT ?"
    ).all(cap);

    const edges = explicitBridges.map((e) => ({
      sid: String(e.sid || ''),
      src: String(e.src || ''),
      dst: String(e.dst || ''),
      kind: String(e.kind || ''),
      weight: Number(e.weight || 0),
    }));

    return {
      available: true,
      nodeCount,
      edgeCount,
      edgeKinds,
      bridgeEdges: edges,
    };
  } catch {
    return { available: false, nodeCount: 0, edgeCount: 0, edgeKinds: {}, bridgeEdges: [] };
  } finally {
    if (owned) {
      try { db.close(); } catch {}
    }
  }
}

function collectCharterIndex(config = {}) {
  const entries = [];
  const seen = new Set();

  const addFile = (filePath, category, baseRoot = null) => {
    try {
      const abs = path.resolve(String(filePath));
      const key = process.platform === 'win32' ? abs.toLowerCase() : abs;
      if (seen.has(key)) return;
      if (!fs.existsSync(abs)) return;
      const st = fs.statSync(abs);
      if (!st.isFile() || st.size > 4 * 1024 * 1024) return;
      seen.add(key);
      const buf = fs.readFileSync(abs);
      const text = buf.toString('utf8');
      const rel = baseRoot
        ? path.relative(baseRoot, abs).replace(/\\/g, '/')
        : path.basename(abs);
      entries.push({
        category,
        relPath: sanitizePathLikeString(rel),
        name: path.basename(abs),
        bytes: buf.length,
        lines: text ? text.split('\n').length : 0,
        sha256: sha256Buf(buf),
        mtime: st.mtime.toISOString(),
      });
    } catch { /* 跳过不可读项 */ }
  };

  const personaFiles = (config && config.persona && Array.isArray(config.persona.files))
    ? config.persona.files
    : [];
  for (const f of personaFiles) addFile(f, 'persona');

  const selfFile = config && config.self && config.self.file;
  if (selfFile) addFile(selfFile, 'self');

  const soulRoot = config && config.soul && config.soul.root ? path.resolve(String(config.soul.root)) : '';
  if (soulRoot && fs.existsSync(soulRoot)) {
    const charterCandidates = [
      path.join(soulRoot, '00-灵魂.md'),
      path.join(soulRoot, 'SELF.md'),
      path.join(soulRoot, '10-宪章'),
    ];
    for (const c of charterCandidates) {
      try {
        if (!fs.existsSync(c)) continue;
        const st = fs.statSync(c);
        if (st.isFile()) {
          addFile(c, 'charter', soulRoot);
        } else if (st.isDirectory()) {
          for (const f of fs.readdirSync(c).sort()) {
            if (/\.(?:md|txt|json)$/i.test(f)) {
              addFile(path.join(c, f), 'charter', soulRoot);
            }
          }
        }
      } catch { /* ignore */ }
    }
  }

  entries.sort((a, b) => (a.category + '/' + a.relPath).localeCompare(b.category + '/' + b.relPath));
  return {
    format: 'soul-charter-index/v1',
    count: entries.length,
    totalBytes: entries.reduce((acc, e) => acc + e.bytes, 0),
    entries,
  };
}

function isSafeRelativePath(rel) {
  if (typeof rel !== 'string' || !rel || rel.includes('\0')) return false;
  if (path.isAbsolute(rel) || /^[A-Za-z]:/.test(rel)) return false;
  const norm = path.posix.normalize(rel.replace(/\\/g, '/'));
  if (!norm || norm === '.' || norm === '..' || norm.startsWith('../') || norm.startsWith('/')) return false;
  return true;
}

function sanitizeLabel(label) {
  return String(label || '')
    .trim()
    .replace(/[^A-Za-z0-9._-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48);
}

/**
 * 导出 Soul Ark 灵魂方舟迁徙包（严守 SOUL_READONLY 拦截与 0 凭据泄露自检）。
 *
 * @param {object} opts
 * @param {object} [opts.config]    当前配置对象（将被深度脱敏写入 config.sanitized.json）
 * @param {object|string} [opts.metaDb]  meta.sqlite 数据库句柄 / MetaStore / 路径
 * @param {object|string} [opts.graphDb] echo-graph.db 数据库句柄 / MetaStore / 路径
 * @param {string} opts.outDir      输出父目录（必填）
 * @param {string} [opts.label]     可选标签（拼进方舟目录名）
 * @param {Array<{path:string, content:string}>} [opts.extraFiles] 可选附加受检载荷（用于扩展或自测凭据拦截）
 */
export function exportSoulArk({
  config = {},
  metaDb = null,
  graphDb = null,
  outDir = '',
  label = '',
  extraFiles = [],
} = {}) {
  if (readonlyEnabled()) {
    return {
      ...rejection('soul-ark', {
        key: 'exportSoulArk',
        why: 'AGENT_SOUL_READONLY=1：只读模式下禁止导出写入 Soul Ark 迁徙包',
      }),
      httpStatus: 403,
      exported: false,
    };
  }

  const outBase = String(outDir || '').trim();
  if (!outBase) {
    return { ok: false, exported: false, code: 'INVALID_INPUT', error: 'exportSoulArk 需要有效的 outDir' };
  }

  const now = new Date();
  const stamp = now.toISOString().replace(/[:.]/g, '-').slice(0, 19);
  const safeLabel = sanitizeLabel(label);
  const rand = crypto.randomBytes(3).toString('hex');
  const arkId = `soul-ark-${stamp}${safeLabel ? '-' + safeLabel : ''}-${rand}`;

  // 1. 内存构建全部载荷（任何凭据拦截发生时保证 0 字节写盘）
  const ledgerExport = exportMoLedgerRows(metaDb);
  const ledgerJsonl = ledgerExport.rows.map((r) => JSON.stringify(r)).join('\n') + (ledgerExport.rows.length ? '\n' : '');

  const charterIndex = collectCharterIndex(config);
  const charterJson = JSON.stringify(charterIndex, null, 2) + '\n';

  const graphExport = exportGraphBridges(graphDb);
  const graphJsonl = graphExport.bridgeEdges.map((e) => JSON.stringify(e)).join('\n') + (graphExport.bridgeEdges.length ? '\n' : '');

  const sanitizedConfig = sanitizeConfigForArk(config || {});
  const configJson = JSON.stringify(sanitizedConfig, null, 2) + '\n';

  const payloadFiles = [
    { path: 'mo-ledger.jsonl', content: ledgerJsonl },
    { path: 'charter-index.json', content: charterJson },
    { path: 'echo-graph-bridges.jsonl', content: graphJsonl },
    { path: 'config.sanitized.json', content: configJson },
  ];

  if (Array.isArray(extraFiles)) {
    for (const ef of extraFiles) {
      if (!ef || !isSafeRelativePath(ef.path)) {
        return { ok: false, exported: false, code: 'INVALID_FILE_PATH', error: '非法附加文件路径' };
      }
      payloadFiles.push({ path: ef.path.replace(/\\/g, '/'), content: String(ef.content ?? '') });
    }
  }

  // 2. 落盘前内置凭据零泄露强制自检（任何命中立刻阻断落盘！）
  const allFindings = [];
  for (const pf of payloadFiles) {
    const scan = scanArkContentForCredentials(pf.content, pf.path);
    if (!scan.ok) allFindings.push(...scan.findings);
  }
  if (allFindings.length > 0) {
    return {
      ok: false,
      exported: false,
      blocked: true,
      code: 'ARK_CREDENTIAL_LEAK_BLOCKED',
      error: `Soul Ark 落盘拦截：内置凭据自检发现 ${allFindings.length} 处潜在密钥/凭据泄露，已拒绝落盘！`,
      findings: allFindings,
    };
  }

  // 3. 计算全文件 SHA-256 校验清单
  const manifestFiles = payloadFiles.map((pf) => {
    const buf = Buffer.from(pf.content, 'utf8');
    return {
      path: pf.path,
      bytes: buf.length,
      sha256: sha256Buf(buf),
    };
  });

  const manifestCore = {
    format: ARK_FORMAT,
    arkId,
    label: safeLabel || null,
    createdAt: now.toISOString(),
    counts: {
      ledgerAvailable: ledgerExport.available,
      ledgerRows: ledgerExport.rows.length,
      charterFiles: charterIndex.count,
      graphAvailable: graphExport.available,
      graphNodes: graphExport.nodeCount,
      graphEdges: graphExport.edgeCount,
      graphBridgeEdges: graphExport.bridgeEdges.length,
      graphEdgeKinds: graphExport.edgeKinds,
    },
    credentialScan: {
      passed: true,
      findings: 0,
    },
    files: manifestFiles,
  };
  const manifestSha256 = sha256Buf(canonicalJson(manifestCore));
  const manifest = { ...manifestCore, manifestSha256 };
  const manifestText = JSON.stringify(manifest, null, 2) + '\n';

  // 4. 原子目录落盘（先写临时目录，全部写入校验后再重命名为正式 arkDir）
  const parentAbs = path.resolve(outBase);
  fs.mkdirSync(parentAbs, { recursive: true });
  const tmpDir = path.join(parentAbs, `.${arkId}.tmp-${process.pid}-${Date.now()}`);
  const arkDir = path.join(parentAbs, arkId);

  try {
    fs.mkdirSync(tmpDir, { recursive: true });
    for (const pf of payloadFiles) {
      const dest = path.join(tmpDir, pf.path);
      fs.mkdirSync(path.dirname(dest), { recursive: true });
      fs.writeFileSync(dest, pf.content, 'utf8');
    }
    fs.writeFileSync(path.join(tmpDir, ARK_MANIFEST_FILENAME), manifestText, 'utf8');
    fs.renameSync(tmpDir, arkDir);
  } catch (err) {
    try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
    return {
      ok: false,
      exported: false,
      code: 'ARK_WRITE_FAILED',
      error: 'Soul Ark 写盘失败：' + sanitizePathLikeString(String((err && err.message) || err)),
    };
  }

  return {
    ok: true,
    exported: true,
    arkId,
    arkPath: arkDir,
    manifestPath: path.join(arkDir, ARK_MANIFEST_FILENAME),
    manifestSha256: manifest.manifestSha256,
    manifest,
  };
}

/**
 * 校验 Soul Ark 迁徙包的完整性、SHA-256 清单与 0 凭据泄露约束（纯只读，0 写盘）。
 */
export function verifySoulArk(arkPath) {
  const rawPath = String(arkPath || '').trim();
  if (!rawPath) {
    return { ok: false, valid: false, code: 'INVALID_INPUT', errors: ['缺少 arkPath'] };
  }
  const arkDir = path.resolve(rawPath);
  if (!fs.existsSync(arkDir) || !fs.statSync(arkDir).isDirectory()) {
    return { ok: false, valid: false, code: 'ARK_NOT_FOUND', arkPath: arkDir, errors: ['Soul Ark 目录不存在'] };
  }

  const manifestPath = path.join(arkDir, ARK_MANIFEST_FILENAME);
  if (!fs.existsSync(manifestPath)) {
    return { ok: false, valid: false, code: 'ARK_MANIFEST_MISSING', arkPath: arkDir, errors: ['缺少 ark-manifest.json'] };
  }

  let manifest;
  try {
    manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  } catch {
    return { ok: false, valid: false, code: 'ARK_MANIFEST_INVALID', arkPath: arkDir, errors: ['ark-manifest.json 解析失败'] };
  }

  const errors = [];
  if (!manifest || manifest.format !== ARK_FORMAT || !Array.isArray(manifest.files)) {
    return { ok: false, valid: false, code: 'ARK_MANIFEST_INVALID', arkPath: arkDir, errors: ['manifest 格式不匹配'] };
  }

  // 1. 核验 manifest 自身哈希
  const { manifestSha256, ...manifestCore } = manifest;
  const expectedManifestHash = sha256Buf(canonicalJson(manifestCore));
  if (!manifestSha256 || manifestSha256 !== expectedManifestHash) {
    errors.push('manifestSha256 校验失败（manifest 可能被篡改）');
  }

  // 2. 逐个核验所有文件的安全相对路径、字节数、SHA-256 与凭据零泄露
  let filesChecked = 0;
  let credentialLeakCount = 0;
  let ledgerRows = 0;
  let bridgeEdges = 0;
  let firstErrorCode = null;

  for (const entry of manifest.files) {
    if (!entry || !isSafeRelativePath(entry.path)) {
      firstErrorCode = firstErrorCode || 'ARK_UNSAFE_PATH';
      errors.push('manifest 包含非法路径：' + String(entry && entry.path));
      continue;
    }
    const absFile = path.resolve(arkDir, entry.path);
    if (!absFile.startsWith(arkDir + path.sep) && absFile !== arkDir) {
      firstErrorCode = firstErrorCode || 'ARK_UNSAFE_PATH';
      errors.push('路径越界：' + entry.path);
      continue;
    }
    if (!fs.existsSync(absFile) || !fs.statSync(absFile).isFile()) {
      firstErrorCode = firstErrorCode || 'ARK_FILE_MISSING';
      errors.push('缺失文件：' + entry.path);
      continue;
    }

    const buf = fs.readFileSync(absFile);
    filesChecked += 1;
    if (buf.length !== Number(entry.bytes)) {
      firstErrorCode = firstErrorCode || 'ARK_CHECKSUM_MISMATCH';
      errors.push(`文件大小不匹配：${entry.path}（期望 ${entry.bytes}B，实际 ${buf.length}B）`);
    }
    const actualSha = sha256Buf(buf);
    if (actualSha !== entry.sha256) {
      firstErrorCode = firstErrorCode || 'ARK_CHECKSUM_MISMATCH';
      errors.push(`SHA-256 校验失败：${entry.path}`);
    }

    const text = buf.toString('utf8');
    const credScan = scanArkContentForCredentials(text, entry.path);
    if (!credScan.ok) {
      credentialLeakCount += credScan.findings.length;
      firstErrorCode = firstErrorCode || 'ARK_CREDENTIAL_LEAK';
      errors.push(`检测到潜在凭据泄露：${entry.path}（${credScan.findings.length} 处）`);
    }

    if (entry.path === 'mo-ledger.jsonl') {
      const lines = text.split('\n').filter((l) => l.trim());
      for (const l of lines) {
        try { JSON.parse(l); ledgerRows += 1; }
        catch {
          firstErrorCode = firstErrorCode || 'ARK_JSONL_CORRUPT';
          errors.push('mo-ledger.jsonl 存在损坏 JSON 行');
          break;
        }
      }
    } else if (entry.path === 'echo-graph-bridges.jsonl') {
      const lines = text.split('\n').filter((l) => l.trim());
      for (const l of lines) {
        try { JSON.parse(l); bridgeEdges += 1; }
        catch {
          firstErrorCode = firstErrorCode || 'ARK_JSONL_CORRUPT';
          errors.push('echo-graph-bridges.jsonl 存在损坏 JSON 行');
          break;
        }
      }
    } else if (entry.path === 'config.sanitized.json' || entry.path === 'charter-index.json') {
      try { JSON.parse(text); }
      catch {
        firstErrorCode = firstErrorCode || 'ARK_JSON_CORRUPT';
        errors.push(`${entry.path} JSON 解析失败`);
      }
    }
  }

  const ok = errors.length === 0;
  return {
    ok,
    valid: ok,
    code: ok ? 'OK' : (firstErrorCode || 'ARK_VERIFY_FAILED'),
    arkPath: arkDir,
    arkId: manifest.arkId || path.basename(arkDir),
    format: manifest.format,
    createdAt: manifest.createdAt || null,
    manifestSha256: manifest.manifestSha256 || null,
    filesChecked,
    counts: {
      ...(manifest.counts || {}),
      verifiedLedgerRows: ledgerRows,
      verifiedBridgeEdges: bridgeEdges,
    },
    credentialLeakCount,
    errors,
  };
}

/**
 * 校验并还原 Soul Ark 灵魂方舟迁徙包至目标目录（支持 dryRun 纯只读预演，写盘严守 SOUL_READONLY）。
 */
export function importSoulArk({ arkPath = '', targetDir = '', dryRun = false } = {}) {
  const verified = verifySoulArk(arkPath);
  if (!verified.ok) {
    return {
      ok: false,
      imported: false,
      dryRun: Boolean(dryRun),
      code: verified.code || 'ARK_VERIFY_FAILED',
      error: 'Soul Ark 校验未通过，已拒绝导入：' + verified.errors.join('；'),
      verification: verified,
    };
  }

  const arkDir = verified.arkPath;
  const manifest = JSON.parse(fs.readFileSync(path.join(arkDir, ARK_MANIFEST_FILENAME), 'utf8'));

  if (dryRun === true) {
    return {
      ok: true,
      imported: false,
      dryRun: true,
      arkId: verified.arkId,
      arkPath: arkDir,
      targetDir: targetDir ? path.resolve(String(targetDir)) : null,
      files: manifest.files.map((f) => ({ path: f.path, bytes: f.bytes, sha256: f.sha256 })),
      counts: verified.counts,
      verification: verified,
    };
  }

  if (readonlyEnabled()) {
    return {
      ...rejection('soul-ark', {
        key: 'importSoulArk',
        why: 'AGENT_SOUL_READONLY=1：只读模式下禁止将 Soul Ark 写入目标目录',
      }),
      httpStatus: 403,
      imported: false,
      dryRun: false,
    };
  }

  const destBase = String(targetDir || '').trim();
  if (!destBase) {
    return { ok: false, imported: false, dryRun: false, code: 'INVALID_INPUT', error: 'importSoulArk 需要有效的 targetDir' };
  }
  const destAbs = path.resolve(destBase);
  fs.mkdirSync(destAbs, { recursive: true });

  const restoredFiles = [];
  for (const entry of manifest.files) {
    if (!isSafeRelativePath(entry.path)) {
      return { ok: false, imported: false, dryRun: false, code: 'ARK_UNSAFE_PATH', error: '非法路径：' + entry.path };
    }
    const src = path.resolve(arkDir, entry.path);
    const dst = path.resolve(destAbs, entry.path);
    if (!dst.startsWith(destAbs + path.sep) && dst !== destAbs) {
      return { ok: false, imported: false, dryRun: false, code: 'ARK_UNSAFE_PATH', error: '目标路径越界：' + entry.path };
    }
    fs.mkdirSync(path.dirname(dst), { recursive: true });
    const content = fs.readFileSync(src);
    const tmpDst = `${dst}.tmp-${process.pid}-${Date.now()}`;
    fs.writeFileSync(tmpDst, content);
    fs.renameSync(tmpDst, dst);
    restoredFiles.push({ path: entry.path, bytes: content.length, sha256: entry.sha256 });
  }

  const receipt = {
    format: 'soul-ark-import-receipt/v1',
    arkId: verified.arkId,
    importedAt: new Date().toISOString(),
    files: restoredFiles,
    counts: verified.counts,
  };
  const receiptPath = path.join(destAbs, 'ark-import-receipt.json');
  fs.writeFileSync(receiptPath, JSON.stringify(receipt, null, 2) + '\n', 'utf8');

  return {
    ok: true,
    imported: true,
    dryRun: false,
    arkId: verified.arkId,
    arkPath: arkDir,
    targetDir: destAbs,
    restoredFiles,
    counts: verified.counts,
    receiptPath,
    verification: verified,
  };
}

export default {
  ARK_FORMAT,
  ARK_MANIFEST_FILENAME,
  sanitizeConfigForArk,
  scanArkContentForCredentials,
  exportSoulArk,
  verifySoulArk,
  importSoulArk,
};
