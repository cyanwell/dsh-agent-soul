// 原生 Coding Harness 工业级编程执行工具包（纯 Node 内置零依赖）
//
// ★ 工具清单（全部严守工作区沙箱，返回统一 disposer 支持热卸载）：
//   1. patch_file       — 精确块替换 + 唯一性校验 + 统一行号 diff 摘要 + 原子写盘
//   2. grep_files       — 正则/字面量高速检索（跳大目录/二进制/敏感文件）
//   3. glob_files       — 递归通配符匹配（* / ** / ?，跳大目录/工作区外 symlink）
//   4. read_file_range  — 按 1-based 行号分页读取（带行号 + 字节上限防撑爆上下文）
//   5. workspace_status — 快速只读工作区概览（目录摘要 / git 状态 / 扩展名统计）
//
// ★ 硬安全守卫：
//   assertSafeWorkspacePath(p, workspace, extraAllowedRoots)
//   · path.resolve + fs.realpathSync 双重校验（防 .. 穿越 + 防 symlink 逃逸）
//   · 敏感凭证路径硬拒绝（.env / .env.* / token.txt / *.pem / *.key / id_rsa 等）

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { isBlockedExternalPath } from '../security/granted-read-paths.mjs';
import { summarizeEditDeltaArg } from '../tools/digest-protocol.mjs';

const SKIP_DIRS = new Set([
  '.git',
  'node_modules',
  'target',
  'dist',
  'build',
  '.next',
  '.nuxt',
  '.cache',
  '__pycache__',
  '.venv',
  'venv',
  'coverage',
]);

const BINARY_EXTS = new Set([
  '.png', '.jpg', '.jpeg', '.gif', '.webp', '.ico', '.bmp', '.tiff',
  '.pdf', '.zip', '.gz', '.bz2', '.xz', '.zst', '.zstd', '.tar', '.7z', '.rar',
  '.exe', '.dll', '.so', '.dylib', '.bin', '.obj', '.o', '.a', '.lib', '.wasm',
  '.sqlite', '.sqlite3', '.db', '.mdb',
  '.mp3', '.mp4', '.wav', '.flac', '.ogg', '.avi', '.mov', '.mkv',
  '.woff', '.woff2', '.ttf', '.otf', '.eot',
  '.pyc', '.class', '.jar',
]);

const SENSITIVE_DIR_NAMES = new Set(['.ssh', '.gnupg', '.aws']);

const SENSITIVE_FILE_NAMES = new Set([
  'token.txt',
  'auth-token.txt',
  'credentials.json',
  'secrets.json',
  '.npmrc',
  '.pypirc',
  '.netrc',
  'id_rsa',
  'id_ed25519',
  'id_ecdsa',
  'id_dsa',
  'known_hosts',
]);

const SENSITIVE_EXTS = new Set([
  '.pem',
  '.key',
  '.p12',
  '.pfx',
  '.jks',
  '.keystore',
  '.ppk',
  '.secret',
]);

const MAX_GREP_FILE_BYTES = 2 * 1024 * 1024;
const MAX_READ_BYTES_DEFAULT = 32 * 1024;
const MAX_READ_BYTES_HARD = 128 * 1024;
const MAX_SCAN_ENTRIES = 30000;
const MAX_DIFF_LINES = 120;

const IS_WIN = process.platform === 'win32';

function normCmp(p) {
  const r = path.resolve(p);
  return IS_WIN ? r.toLowerCase() : r;
}

function isWithinRoot(targetPath, rootPath) {
  const rel = path.relative(normCmp(rootPath), normCmp(targetPath));
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

function tryRealpath(p) {
  try { return fs.realpathSync(p); } catch { return path.resolve(p); }
}

/** 向上寻找最近存在的祖先目录并解析其真实物理路径（用于反 symlink 逃逸） */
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

/** 判断某路径是否命中敏感凭证/密钥规则 */
export function isSensitivePath(targetPath) {
  const norm = String(targetPath || '').replace(/\\/g, '/');
  const segments = norm.split('/').filter(Boolean);
  if (!segments.length) return false;

  for (let i = 0; i < segments.length; i++) {
    const seg = segments[i].toLowerCase();
    if (i < segments.length - 1 && SENSITIVE_DIR_NAMES.has(seg)) return true;
  }

  const base = segments[segments.length - 1].toLowerCase();
  if (base === '.env' || base.startsWith('.env.')) return true;
  if (SENSITIVE_FILE_NAMES.has(base)) return true;
  if (SENSITIVE_DIR_NAMES.has(base)) return true;
  if (/^id_(rsa|ed25519|ecdsa|dsa)(\..+)?$/.test(base) && !base.endsWith('.pub')) return true;
  if (/^auth[-_]?token(\..+)?$/.test(base)) return true;
  if (/private[-_]?key/i.test(base)) return true;

  const ext = path.extname(base);
  if (ext && SENSITIVE_EXTS.has(ext)) return true;
  return false;
}

function normalizeAllowedRoots(workspace, extraAllowedRoots = []) {
  const wsAbs = path.resolve(String(workspace || process.cwd()));
  const rawList = [wsAbs, ...(Array.isArray(extraAllowedRoots) ? extraAllowedRoots : [])];
  const roots = [];
  const seen = new Set();
  for (const r of rawList) {
    if (!r) continue;
    const abs = path.resolve(String(r));
    const key = normCmp(abs);
    if (seen.has(key)) continue;
    seen.add(key);
    roots.push({ abs, real: tryRealpath(abs) });
  }
  return { wsAbs, roots };
}

/**
 * 硬安全路径守卫：
 *   1. 拒绝空字节注入；
 *   2. path.resolve 检查词法范围（防 .. 穿越与跨盘符逃逸）；
 *   3. fs.realpathSync 检查物理真实路径（防 symlink 逃逸）；
 *   4. 拒绝敏感凭证文件（.env / token.txt / 私钥等）。
 *
 * @param {string} p
 * @param {string} workspace
 * @param {string[]} [extraAllowedRoots]
 * @returns {string} 校验通过的规范化绝对路径
 */
export function assertSafeWorkspacePath(p, workspace, extraAllowedRoots = []) {
  const raw = String(p == null || p === '' ? '.' : p);
  if (raw.includes('\0')) {
    const err = new Error('非法路径（含空字节）');
    err.code = 'PATH_DENIED';
    throw err;
  }
  const { wsAbs, roots } = normalizeAllowedRoots(workspace, extraAllowedRoots);
  const resolved = path.resolve(wsAbs, raw);

  if (!roots.some((r) => isWithinRoot(resolved, r.abs))) {
    const err = new Error('路径越界（拒绝访问工作区之外路径）: ' + raw);
    err.code = 'PATH_DENIED';
    throw err;
  }

  const realResolved = resolveRealPathBestEffort(resolved);
  if (!roots.some((r) => isWithinRoot(realResolved, r.real))) {
    const err = new Error('符号链接路径越界（拒绝 symlink 逃逸）: ' + raw);
    err.code = 'PATH_DENIED';
    throw err;
  }

  if (isSensitivePath(resolved) || isSensitivePath(realResolved)) {
    const err = new Error('拒绝访问敏感凭证或密钥文件: ' + path.basename(resolved));
    err.code = 'SENSITIVE_FILE_DENIED';
    throw err;
  }

  return resolved;
}

/** 路径语义通配符 → 正则（支持 * ? **；Windows 大小写不敏感） */
export function globToRegex(pattern) {
  const p = String(pattern || '').replace(/\\/g, '/').replace(/^\.\//, '');
  let re = '';
  for (let i = 0; i < p.length; i++) {
    const c = p[i];
    if (c === '*') {
      if (p[i + 1] === '*') {
        i++;
        if (p[i + 1] === '/') {
          i++;
          re += '(?:.*/)?';
        } else {
          re += '.*';
        }
      } else {
        re += '[^/]*';
      }
    } else if (c === '?') {
      re += '[^/]';
    } else if ('\\^$.|+()[]{}'.indexOf(c) >= 0) {
      re += '\\' + c;
    } else {
      re += c;
    }
  }
  return new RegExp('^' + re + '$', IS_WIN ? 'i' : '');
}

function escapeRegexLiteral(s) {
  return String(s).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function isLikelyBinaryFile(absPath) {
  const ext = path.extname(absPath).toLowerCase();
  if (ext && BINARY_EXTS.has(ext)) return true;
  let fd;
  try {
    fd = fs.openSync(absPath, 'r');
    const buf = Buffer.alloc(8192);
    const n = fs.readSync(fd, buf, 0, buf.length, 0);
    for (let i = 0; i < n; i++) {
      if (buf[i] === 0) return true;
    }
    return false;
  } catch {
    return true;
  } finally {
    if (fd !== undefined) {
      try { fs.closeSync(fd); } catch { /* ignore */ }
    }
  }
}

/** 生成统一行号 diff 摘要（用于 patch_file 先算摘要再写盘） */
function buildUnifiedDiffSummary(relPath, beforeText, afterText, contextLines = 2) {
  const oldLines = beforeText.split(/\r?\n/);
  const newLines = afterText.split(/\r?\n/);

  let prefix = 0;
  const minLen = Math.min(oldLines.length, newLines.length);
  while (prefix < minLen && oldLines[prefix] === newLines[prefix]) prefix++;

  let suffix = 0;
  while (
    suffix < oldLines.length - prefix &&
    suffix < newLines.length - prefix &&
    oldLines[oldLines.length - 1 - suffix] === newLines[newLines.length - 1 - suffix]
  ) {
    suffix++;
  }

  const oldEnd = oldLines.length - suffix;
  const newEnd = newLines.length - suffix;

  const ctxStart = Math.max(0, prefix - contextLines);
  const oldCtxEnd = Math.min(oldLines.length, oldEnd + contextLines);
  const newCtxEnd = Math.min(newLines.length, newEnd + contextLines);

  const oldStartNum = ctxStart + 1;
  const oldCount = oldCtxEnd - ctxStart;
  const newStartNum = ctxStart + 1;
  const newCount = newCtxEnd - ctxStart;

  const diffLines = [
    '--- a/' + relPath,
    '+++ b/' + relPath,
    '@@ -' + oldStartNum + ',' + oldCount + ' +' + newStartNum + ',' + newCount + ' @@',
  ];

  for (let i = ctxStart; i < prefix; i++) diffLines.push(' ' + oldLines[i]);
  for (let i = prefix; i < oldEnd; i++) diffLines.push('-' + oldLines[i]);
  for (let i = prefix; i < newEnd; i++) diffLines.push('+' + newLines[i]);
  for (let i = oldEnd; i < oldCtxEnd; i++) diffLines.push(' ' + oldLines[i]);

  let truncated = false;
  let rendered = diffLines;
  if (diffLines.length > MAX_DIFF_LINES) {
    rendered = diffLines.slice(0, MAX_DIFF_LINES);
    rendered.push('... (diff truncated, total ' + diffLines.length + ' lines)');
    truncated = true;
  }

  return {
    diff: rendered.join('\n'),
    truncated,
    hunk: {
      oldStart: oldStartNum,
      oldCount,
      newStart: newStartNum,
      newCount,
      removedLines: oldEnd - prefix,
      addedLines: newEnd - prefix,
    },
  };
}

/** 同目录临时文件 + rename 原子写盘 */
function atomicWriteUtf8(absPath, content) {
  const dir = path.dirname(absPath);
  const base = path.basename(absPath);
  const tmpName = '.' + base + '.' + process.pid + '.' + crypto.randomBytes(6).toString('hex') + '.tmp';
  const tmpPath = path.join(dir, tmpName);
  try {
    fs.writeFileSync(tmpPath, content, 'utf8');
    fs.renameSync(tmpPath, absPath);
  } catch (err) {
    try { if (fs.existsSync(tmpPath)) fs.unlinkSync(tmpPath); } catch { /* ignore */ }
    throw err;
  }
}

/** 找出 needle 在 text 中出现的所有 1-based 行号（最多返回前 10 个） */
function findOccurrenceLines(text, needle, maxShow = 10) {
  const lines = [];
  let pos = 0;
  while (pos <= text.length) {
    const idx = text.indexOf(needle, pos);
    if (idx < 0) break;
    const lineNo = text.slice(0, idx).split(/\r?\n/).length;
    lines.push(lineNo);
    if (lines.length >= maxShow) break;
    pos = idx + needle.length;
  }
  return lines;
}

/** 安全递归遍历（自动跳过大目录、敏感文件、工作区/授权根外 symlink 与目录环） */
function walkSafeFiles(rootDir, { roots, onFile, maxEntries = MAX_SCAN_ENTRIES, shouldStop = () => false, externalGuard = null }) {
  const visitedDirs = new Set();
  const rootReal = tryRealpath(rootDir);
  if (!roots.some((r) => isWithinRoot(rootReal, r.real))) return { scanned: 0 };
  visitedDirs.add(normCmp(rootReal));

  const stack = [rootDir];
  let scanned = 0;

  while (stack.length && scanned < maxEntries && !shouldStop()) {
    const dir = stack.pop();
    let entries;
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch { continue; }
    for (const ent of entries) {
      if (scanned >= maxEntries || shouldStop()) break;
      const name = ent.name;
      if (SKIP_DIRS.has(name)) continue;
      const full = path.join(dir, name);
      if (isSensitivePath(full)) continue;
      if (externalGuard) {
        if (/\.lnk$/i.test(name)) continue;
        if (isBlockedExternalPath(full)) continue;
      }
      scanned++;

      let st;
      let isDir = false;
      let isFile = false;
      let realPathForRead = full;
      if (externalGuard || ent.isSymbolicLink()) {
        let realTarget;
        if (externalGuard) {
          try { realTarget = fs.realpathSync(full); } catch { continue; }
        } else {
          realTarget = resolveRealPathBestEffort(full);
        }
        if (!roots.some((r) => isWithinRoot(realTarget, r.real))) continue;
        if (isSensitivePath(realTarget)) continue;
        if (externalGuard) {
          if (isBlockedExternalPath(realTarget)) continue;
          if (!externalGuard(full, realTarget)) continue;
        }
        try { st = fs.statSync(realTarget); } catch { continue; }
        isDir = st.isDirectory();
        isFile = st.isFile();
        realPathForRead = realTarget;
        if (isDir) {
          const dk = normCmp(realTarget);
          if (visitedDirs.has(dk)) continue;
          visitedDirs.add(dk);
        }
      } else {
        isDir = ent.isDirectory();
        isFile = ent.isFile();
      }

      if (isDir) {
        if (!externalGuard && !ent.isSymbolicLink()) {
          const dk = normCmp(tryRealpath(full));
          if (visitedDirs.has(dk)) continue;
          visitedDirs.add(dk);
        }
        stack.push(full);
      } else if (isFile) {
        onFile(full, st || null, realPathForRead);
      }
    }
  }
  return { scanned };
}

/** 只读探测 Git 状态（零子进程，直接解析 .git/HEAD） */
function readGitOverview(wsAbs) {
  const dotGit = path.join(wsAbs, '.git');
  let st;
  try { st = fs.statSync(dotGit); } catch { return { isGitRepo: false, branch: null, head: null }; }

  let gitDir = dotGit;
  if (st.isFile()) {
    try {
      const txt = fs.readFileSync(dotGit, 'utf8').trim();
      const m = /^gitdir:\s*(.+)$/i.exec(txt);
      if (m && m[1]) gitDir = path.resolve(wsAbs, m[1].trim());
    } catch {
      return { isGitRepo: true, branch: null, head: null };
    }
  }

  try {
    const headRaw = fs.readFileSync(path.join(gitDir, 'HEAD'), 'utf8').trim();
    if (headRaw.startsWith('ref:')) {
      const ref = headRaw.slice(4).trim();
      const branch = ref.replace(/^refs\/heads\//, '');
      return { isGitRepo: true, branch, head: ref };
    }
    return { isGitRepo: true, branch: null, head: headRaw.slice(0, 12) };
  } catch {
    return { isGitRepo: true, branch: null, head: null };
  }
}

/**
 * 向 ToolRegistry 注册完整原生 Coding Harness 工具包。
 *
 * @param {object} toolRegistry
 * @param {object} opts
 * @param {string} opts.workspace
 * @param {Function} [opts.log]
 * @param {string[]} [opts.extraAllowedRoots]
 * @param {Function|null} [opts.checkGrantedReadPath]
 * @returns {() => void} 统一 disposer（热卸载全部 5 个工具）
 */
export function registerCoderTools(toolRegistry, { workspace, log = () => {}, extraAllowedRoots = [], checkGrantedReadPath = null } = {}) {
  if (!toolRegistry || typeof toolRegistry.register !== 'function') {
    throw new Error('registerCoderTools 需要有效的 toolRegistry');
  }
  const logger = typeof log === 'function' ? log : () => {};
  const { wsAbs, roots } = normalizeAllowedRoots(workspace, extraAllowedRoots);
  const disposers = [];

  /** 写工具（patch_file）及工作区默认守卫：绝不放行工作区外路径 */
  const safePath = (p) => assertSafeWorkspacePath(p, wsAbs, extraAllowedRoots);

  /** 只读工具路径守卫：先走 safePath(p)，仅当抛 PATH_DENIED 时尝试会话级外部只读授权 */
  const safeReadPath = (p, ctx) => {
    try {
      return { abs: safePath(p), external: false };
    } catch (err) {
      if (err && err.code === 'PATH_DENIED' && typeof checkGrantedReadPath === 'function' && ctx && ctx.sessionId) {
        const raw = String(p == null || p === '' ? '.' : p);
        const res = checkGrantedReadPath(ctx.sessionId, raw);
        if (res && res.allowed === true && typeof res.realPath === 'string' && res.realPath) {
          if (isSensitivePath(res.realPath) || isBlockedExternalPath(res.realPath)) {
            const se = new Error('拒绝访问敏感凭证或密钥文件: ' + path.basename(res.realPath));
            se.code = 'SENSITIVE_FILE_DENIED';
            throw se;
          }
          return { abs: res.realPath, external: true };
        }
      }
      throw err;
    }
  };

  const toRel = (absPath) => {
    const rel = path.relative(wsAbs, absPath).replace(/\\/g, '/');
    return rel || '.';
  };

  // 1. patch_file
  disposers.push(toolRegistry.register({
    name: 'patch_file',
    description: '精确块替换文件文本：严格校验 target 必须精确存在且唯一（除非显式 replaceAll=true），先生成统一行号 diff 摘要再原子写盘。',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string', description: '相对工作区的文件路径' },
        target: { type: 'string', description: '待替换的精确原文块（不能为空）' },
        replacement: { type: 'string', description: '替换后的文本（空字符串表示删除）' },
        replaceAll: { type: 'boolean', description: '是否替换所有匹配项，默认 false（要求唯一匹配）' },
      },
      required: ['path', 'target', 'replacement'],
    },
    digest: {
      kind: 'file-edit',
      targetArgs: ['path'],
      foldPolicy: 'turn-end',
      summarizeArg: summarizeEditDeltaArg('target', 'replacement'),
    },
    handler: ({ path: filePath, target, replacement, replaceAll = false }) => {
      const abs = safePath(filePath);
      let st;
      try { st = fs.statSync(abs); } catch { throw new Error('文件不存在: ' + filePath); }
      if (!st.isFile()) throw new Error('目标不是普通文件: ' + filePath);
      if (isLikelyBinaryFile(abs)) throw new Error('拒绝修改二进制文件: ' + filePath);

      const needle = typeof target === 'string' ? target : String(target ?? '');
      const repl = typeof replacement === 'string' ? replacement : String(replacement ?? '');
      if (!needle) throw new Error('target 不能为空字符串');

      const before = fs.readFileSync(abs, 'utf8');
      const parts = before.split(needle);
      const count = parts.length - 1;
      if (count === 0) {
        throw new Error('target 在 ' + toRel(abs) + ' 中未精确匹配到任何内容（文件未改动）');
      }
      if (count > 1 && replaceAll !== true) {
        const lines = findOccurrenceLines(before, needle);
        throw new Error(
          'target 在 ' + toRel(abs) + ' 中匹配到 ' + count + ' 处（行号: ' + lines.join(', ') +
          '），非唯一匹配已拒绝。请提供更多上下文或显式传 replaceAll: true。'
        );
      }

      const after = replaceAll === true ? parts.join(repl) : (parts[0] + repl + parts.slice(1).join(needle));
      const rel = toRel(abs);
      const diffInfo = buildUnifiedDiffSummary(rel, before, after);
      atomicWriteUtf8(abs, after);

      logger('[coder-tools] patch_file ' + rel + '（替换 ' + (replaceAll ? count : 1) + ' 处）');
      return {
        ok: true,
        path: rel,
        replaced: replaceAll === true ? count : 1,
        bytesBefore: Buffer.byteLength(before, 'utf8'),
        bytesAfter: Buffer.byteLength(after, 'utf8'),
        hunk: diffInfo.hunk,
        diffTruncated: diffInfo.truncated,
        diff: diffInfo.diff,
      };
    },
  }));

  // 2. grep_files
  disposers.push(toolRegistry.register({
    name: 'grep_files',
    description: '高速正则/字面量代码检索，自动跳过 .git / node_modules / target / dist / 二进制与敏感文件，返回精确 file:line:text 列表。',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: '正则表达式或字面量检索词' },
        dir: { type: 'string', description: '检索起始目录或单文件（相对工作区，默认 .）' },
        include: { type: 'string', description: '文件通配符过滤，例 *.mjs 或 src/**/*.js' },
        ignoreCase: { type: 'boolean', description: '忽略大小写，默认 false' },
        literal: { type: 'boolean', description: '按纯字面量匹配（不作为正则解析），默认 false' },
        maxMatches: { type: 'integer', description: '最大命中数，默认 50，上限 300' },
      },
      required: ['pattern'],
    },
    digest: {
      kind: 'search',
      targetArgs: ['pattern', 'dir'],
      foldPolicy: 'turn-end',
    },
    handler: ({ pattern, dir = '.', include, ignoreCase = false, literal = false, maxMatches = 50 }, ctx) => {
      const pat = String(pattern ?? '');
      if (!pat) throw new Error('pattern 不能为空');
      const { abs: targetAbs, external } = safeReadPath(dir || '.', ctx);
      const limit = Math.max(1, Math.min(Number(maxMatches) || 50, 300));

      let re;
      try {
        re = new RegExp(literal ? escapeRegexLiteral(pat) : pat, ignoreCase ? 'i' : '');
      } catch (e) {
        throw new Error('无效正则表达式: ' + (e && e.message));
      }

      const incStr = include ? String(include).trim() : '';
      const incRe = incStr ? globToRegex(incStr) : null;
      const incMatchBasename = incStr ? !incStr.replace(/\\/g, '/').includes('/') : false;

      let st0;
      try { st0 = fs.statSync(targetAbs); } catch { throw new Error('路径不存在: ' + (dir || '.')); }

      const matches = [];
      let scannedFiles = 0;
      let truncated = false;

      const scanOne = (absFile, stIn, readAbs = absFile) => {
        if (matches.length >= limit) { truncated = true; return; }
        const rel = external
          ? (st0.isFile() ? path.basename(absFile) : (path.relative(targetAbs, absFile).replace(/\\/g, '/') || path.basename(absFile)))
          : toRel(absFile);
        if (incRe) {
          const ok = incMatchBasename
            ? (incRe.test(path.basename(absFile)) || incRe.test(rel))
            : incRe.test(rel);
          if (!ok) return;
        }
        let st = stIn;
        if (!st) {
          try { st = fs.statSync(readAbs); } catch { return; }
        }
        if (!st.isFile() || st.size > MAX_GREP_FILE_BYTES) return;
        if (isLikelyBinaryFile(readAbs)) return;

        let text;
        try { text = fs.readFileSync(readAbs, 'utf8'); } catch { return; }
        scannedFiles++;
        const lines = text.split(/\r?\n/);
        for (let i = 0; i < lines.length; i++) {
          if (!re.test(lines[i])) continue;
          const snippet = lines[i].trim().slice(0, 240);
          matches.push({ file: rel, line: i + 1, text: snippet });
          if (matches.length >= limit) {
            truncated = true;
            return;
          }
        }
      };

      if (st0.isFile()) {
        scanOne(targetAbs, st0, targetAbs);
      } else {
        const extRealRoot = external ? tryRealpath(targetAbs) : null;
        const scanRoots = external ? [{ abs: targetAbs, real: extRealRoot }] : roots;
        const externalGuard = external
          ? (fullPath, realTarget) => {
              if (!isWithinRoot(realTarget, extRealRoot)) return false;
              const sub = checkGrantedReadPath(ctx.sessionId, fullPath);
              return Boolean(sub && sub.allowed === true && sub.realPath && isWithinRoot(sub.realPath, extRealRoot));
            }
          : null;
        walkSafeFiles(targetAbs, {
          roots: scanRoots,
          externalGuard,
          onFile: scanOne,
          shouldStop: () => matches.length >= limit,
        });
      }

      const formattedLines = matches.map((m) => m.file + ':' + m.line + ':' + m.text);
      return {
        ok: true,
        pattern: pat,
        dir: external ? targetAbs : toRel(targetAbs),
        totalMatches: matches.length,
        truncated,
        scannedFiles,
        lines: formattedLines,
        matches,
      };
    },
  }));

  // 3. glob_files
  disposers.push(toolRegistry.register({
    name: 'glob_files',
    description: '递归文件通配符匹配（支持 * / ** / ?），自动跳过 .git / node_modules / target / dist 与工作区外路径。',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: '通配符，例 **/*.mjs 或 src/*.js' },
        dir: { type: 'string', description: '起始目录（相对工作区或已授权只读外部目录，默认 .）' },
        maxResults: { type: 'integer', description: '最大返回数，默认 200，上限 1000' },
      },
      required: ['pattern'],
    },
    digest: {
      kind: 'search',
      targetArgs: ['pattern', 'dir'],
      foldPolicy: 'turn-end',
    },
    handler: ({ pattern, dir = '.', maxResults = 200 }, ctx) => {
      const pat = String(pattern || '').trim();
      if (!pat) throw new Error('pattern 不能为空');
      const { abs: rootAbs, external } = safeReadPath(dir || '.', ctx);
      let st0;
      try { st0 = fs.statSync(rootAbs); } catch { throw new Error('目录不存在: ' + (dir || '.')); }
      if (!st0.isDirectory()) throw new Error('dir 必须是目录: ' + (dir || '.'));

      const limit = Math.max(1, Math.min(Number(maxResults) || 200, 1000));
      const re = globToRegex(pat);
      const matchBasename = !pat.replace(/\\/g, '/').includes('/');
      const files = [];
      let truncated = false;

      const extRealRoot = external ? tryRealpath(rootAbs) : null;
      const scanRoots = external ? [{ abs: rootAbs, real: extRealRoot }] : roots;
      const externalGuard = external
        ? (fullPath, realTarget) => {
            if (!isWithinRoot(realTarget, extRealRoot)) return false;
            const sub = checkGrantedReadPath(ctx.sessionId, fullPath);
            return Boolean(sub && sub.allowed === true && sub.realPath && isWithinRoot(sub.realPath, extRealRoot));
          }
        : null;

      const { scanned } = walkSafeFiles(rootAbs, {
        roots: scanRoots,
        externalGuard,
        onFile: (full) => {
          const relFromSearch = path.relative(rootAbs, full).replace(/\\/g, '/');
          const relFromWs = external ? relFromSearch : toRel(full);
          const matched = re.test(relFromSearch) || (!external && re.test(relFromWs)) || (matchBasename && re.test(path.basename(full)));
          if (!matched) return;
          if (files.length >= limit) {
            truncated = true;
            return;
          }
          files.push(relFromWs);
        },
        shouldStop: () => truncated,
      });

      files.sort();
      return {
        ok: true,
        pattern: pat,
        dir: external ? rootAbs : toRel(rootAbs),
        count: files.length,
        truncated,
        scanned,
        files,
      };
    },
  }));

  // 4. read_file_range
  disposers.push(toolRegistry.register({
    name: 'read_file_range',
    description: '按 1-based 行号分页读取文件，附带行号输出与字节上限保护，防止撑爆模型上下文。',
    parameters: {
      type: 'object',
      properties: {
        path: { type: 'string', description: '相对工作区的文件路径，或当前会话已授权的只读外部绝对路径' },
        startLine: { type: 'integer', description: '起始行号（1-based，默认 1）' },
        endLine: { type: 'integer', description: '结束行号（含，默认 startLine + 199）' },
        maxBytes: { type: 'integer', description: '输出字节上限（默认 32768，最大 131072）' },
      },
      required: ['path'],
    },
    digest: {
      kind: 'file-read',
      targetArgs: ['path', 'startLine', 'endLine'],
      foldPolicy: 'turn-end',
    },
    handler: ({ path: filePath, startLine = 1, endLine, maxBytes = MAX_READ_BYTES_DEFAULT }, ctx) => {
      const { abs, external } = safeReadPath(filePath, ctx);
      const displayPath = external ? abs : toRel(abs);
      let st;
      try { st = fs.statSync(abs); } catch { throw new Error('文件不存在: ' + filePath); }
      if (!st.isFile()) throw new Error('目标不是普通文件: ' + filePath);
      if (isLikelyBinaryFile(abs)) throw new Error('拒绝以文本方式读取二进制文件: ' + filePath);

      const text = fs.readFileSync(abs, 'utf8');
      if (text.length === 0) {
        return {
          ok: true,
          path: displayPath,
          startLine: 1,
          endLine: 0,
          totalLines: 0,
          bytes: 0,
          truncated: false,
          truncatedByBytes: false,
          nextStartLine: null,
          content: '',
        };
      }
      const normalizedText = text.endsWith('\r\n')
        ? text.slice(0, -2)
        : (text.endsWith('\n') ? text.slice(0, -1) : text);
      const allLines = normalizedText.split(/\r?\n/);
      const totalLines = allLines.length;

      const sLine = Math.max(1, Math.floor(Number(startLine) || 1));
      const requestedEnd = endLine == null
        ? Math.min(totalLines, sLine + 199)
        : Math.max(sLine, Math.min(totalLines, Math.floor(Number(endLine) || sLine)));
      const byteCap = Math.max(256, Math.min(Number(maxBytes) || MAX_READ_BYTES_DEFAULT, MAX_READ_BYTES_HARD));

      const outLines = [];
      let usedBytes = 0;
      let actualEnd = sLine - 1;
      let truncatedByBytes = false;

      const numWidth = Math.max(4, String(requestedEnd).length);
      for (let ln = sLine; ln <= requestedEnd && ln <= totalLines; ln++) {
        const formatted = String(ln).padStart(numWidth, ' ') + ' | ' + allLines[ln - 1];
        const lineBytes = Buffer.byteLength(formatted + '\n', 'utf8');
        if (outLines.length > 0 && usedBytes + lineBytes > byteCap) {
          truncatedByBytes = true;
          break;
        }
        if (outLines.length === 0 && lineBytes > byteCap) {
          const sliced = formatted.slice(0, Math.max(64, Math.floor(byteCap / 2))) + ' ...(line truncated)';
          outLines.push(sliced);
          usedBytes = Buffer.byteLength(sliced, 'utf8');
          actualEnd = ln;
          truncatedByBytes = true;
          break;
        }
        outLines.push(formatted);
        usedBytes += lineBytes;
        actualEnd = ln;
      }

      const hasMore = actualEnd < totalLines;
      return {
        ok: true,
        path: displayPath,
        startLine: sLine,
        endLine: Math.max(sLine, actualEnd),
        totalLines,
        bytes: usedBytes,
        truncated: truncatedByBytes || hasMore,
        truncatedByBytes,
        nextStartLine: hasMore ? (actualEnd + 1) : null,
        content: outLines.join('\n'),
      };
    },
  }));

  // 5. workspace_status
  disposers.push(toolRegistry.register({
    name: 'workspace_status',
    description: '快速只读工作区概览：目录结构摘要、是否 Git 仓库、分支信息与文件/扩展名统计。',
    parameters: {
      type: 'object',
      properties: {
        dir: { type: 'string', description: '相对工作区目录，默认 .' },
        maxDepth: { type: 'integer', description: '目录摘要最大深度，默认 2（上限 4）' },
        maxEntries: { type: 'integer', description: '目录摘要最多列多少项，默认 80（上限 300）' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['dir'],
      foldPolicy: 'turn-end',
      supersedeKey: (args) => `workspace_status:${(args && args.dir) || '.'}`,
    },
    handler: ({ dir = '.', maxDepth = 2, maxEntries = 80 } = {}) => {
      const rootAbs = safePath(dir || '.');
      let st0;
      try { st0 = fs.statSync(rootAbs); } catch { throw new Error('目录不存在: ' + (dir || '.')); }
      if (!st0.isDirectory()) throw new Error('dir 必须是目录: ' + (dir || '.'));

      const depthCap = Math.max(1, Math.min(Number(maxDepth) || 2, 4));
      const entryCap = Math.max(10, Math.min(Number(maxEntries) || 80, 300));

      const tree = [];
      let totalDirs = 0;
      let totalFiles = 0;
      const extCounts = new Map();
      let scanCapped = false;
      let visitedCount = 0;
      const visitedDirs = new Set([normCmp(tryRealpath(rootAbs))]);

      const walk = (curDir, depth) => {
        if (visitedCount >= MAX_SCAN_ENTRIES) { scanCapped = true; return; }
        let ents;
        try { ents = fs.readdirSync(curDir, { withFileTypes: true }); } catch { return; }
        ents.sort((a, b) => {
          if (a.isDirectory() !== b.isDirectory()) return a.isDirectory() ? -1 : 1;
          return a.name.localeCompare(b.name);
        });
        for (const e of ents) {
          if (visitedCount >= MAX_SCAN_ENTRIES) { scanCapped = true; return; }
          if (SKIP_DIRS.has(e.name)) continue;
          const full = path.join(curDir, e.name);
          if (isSensitivePath(full)) continue;
          visitedCount++;

          let isDir = e.isDirectory();
          let isFile = e.isFile();
          if (e.isSymbolicLink()) {
            const realT = resolveRealPathBestEffort(full);
            if (!roots.some((r) => isWithinRoot(realT, r.real)) || isSensitivePath(realT)) continue;
            try {
              const st = fs.statSync(realT);
              isDir = st.isDirectory();
              isFile = st.isFile();
            } catch { continue; }
          }

          const rel = path.relative(rootAbs, full).replace(/\\/g, '/');
          if (isDir) {
            totalDirs++;
            if (depth <= depthCap && tree.length < entryCap) tree.push(rel + '/');
            const dk = normCmp(tryRealpath(full));
            if (!visitedDirs.has(dk)) {
              visitedDirs.add(dk);
              walk(full, depth + 1);
            }
          } else if (isFile) {
            totalFiles++;
            const ext = path.extname(e.name).toLowerCase() || '(no-ext)';
            extCounts.set(ext, (extCounts.get(ext) || 0) + 1);
            if (depth <= depthCap && tree.length < entryCap) tree.push(rel);
          }
        }
      };

      walk(rootAbs, 1);

      const topExtensions = [...extCounts.entries()]
        .sort((a, b) => b[1] - a[1])
        .slice(0, 10)
        .map(([ext, count]) => ({ ext, count }));

      const git = readGitOverview(rootAbs);
      return {
        ok: true,
        dir: toRel(rootAbs),
        git,
        stats: {
          totalFiles,
          totalDirs,
          scanCapped,
          topExtensions,
        },
        tree,
        treeTruncated: tree.length >= entryCap,
      };
    },
  }));

  logger('[coder-tools] 已注册 5 个原生编码工具（patch_file / grep_files / glob_files / read_file_range / workspace_status）');

  let disposed = false;
  return function disposeCoderTools() {
    if (disposed) return;
    disposed = true;
    for (const fn of disposers.splice(0)) {
      try { fn(); } catch { /* ignore */ }
    }
    logger('[coder-tools] 已热卸载全部原生编码工具');
  };
}

export default {
  registerCoderTools,
  assertSafeWorkspacePath,
  isSensitivePath,
  globToRegex,
};
