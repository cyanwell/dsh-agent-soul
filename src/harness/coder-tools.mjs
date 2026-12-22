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
import { spawn } from 'node:child_process';
import { summarizeEditDeltaArg } from '../tools/digest-protocol.mjs';
import { readGitOverviewSync, detectProjectProfile } from './heavy-dev-tools.mjs';
import { isBlockedExternalPath } from '../security/granted-read-paths.mjs';

export const DEFAULT_SKIP_DIRS = new Set([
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
  'data',
  'models',
  'wallpapers',
  'assets',
  'backups',
  'runtime',
  '_verify',
]);
const SKIP_DIRS = DEFAULT_SKIP_DIRS;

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
export const DEFAULT_SCAN_TIMEOUT_MS = 12_000;
const MAX_SCAN_TIMEOUT_MS = 60_000;
const SCAN_YIELD_EVERY = 24;

const IS_WIN = process.platform === 'win32';
const yieldEventLoop = () => new Promise((resolve) => setImmediate(resolve));

let _rgAvailablePromise = null;
function detectRgAvailable() {
  if (_rgAvailablePromise) return _rgAvailablePromise;
  _rgAvailablePromise = new Promise((resolve) => {
    let settled = false;
    const done = (ok) => {
      if (settled) return;
      settled = true;
      resolve(ok);
    };
    try {
      const child = spawn('rg', ['--version'], { stdio: 'ignore', windowsHide: true });
      const timer = setTimeout(() => {
        try { child.kill(); } catch { /* ignore */ }
        done(false);
      }, 1500);
      if (typeof timer.unref === 'function') timer.unref();
      child.once('error', () => { clearTimeout(timer); done(false); });
      child.once('exit', (code) => { clearTimeout(timer); done(code === 0); });
    } catch {
      done(false);
    }
  });
  return _rgAvailablePromise;
}

function normalizeScanTimeoutMs(raw) {
  if (raw === undefined || raw === null || raw === '') return DEFAULT_SCAN_TIMEOUT_MS;
  const n = Number(raw);
  if (!Number.isFinite(n) || n <= 0) return DEFAULT_SCAN_TIMEOUT_MS;
  return Math.max(1, Math.min(Math.floor(n), MAX_SCAN_TIMEOUT_MS));
}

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

async function tryRealpathAsync(p) {
  try { return await fs.promises.realpath(p); } catch { return path.resolve(p); }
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

async function resolveRealPathBestEffortAsync(absPath) {
  const parts = [];
  let cur = path.resolve(absPath);
  while (true) {
    try {
      const real = await fs.promises.realpath(cur);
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

async function isLikelyBinaryFileAsync(absPath) {
  const ext = path.extname(absPath).toLowerCase();
  if (ext && BINARY_EXTS.has(ext)) return true;
  let fh;
  try {
    fh = await fs.promises.open(absPath, 'r');
    const buf = Buffer.alloc(8192);
    const { bytesRead } = await fh.read(buf, 0, buf.length, 0);
    for (let i = 0; i < bytesRead; i++) {
      if (buf[i] === 0) return true;
    }
    return false;
  } catch {
    return true;
  } finally {
    if (fh !== undefined) {
      try { await fh.close(); } catch { /* ignore */ }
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

/**
 * 异步无阻塞安全递归遍历（自动跳过重型子目录、敏感文件、工作区外 symlink 与目录环；
 * 每处理 24 项主动让出事件循环，支持墙钟 deadline 与 AbortSignal 优雅截断）。
 * 注：仅对遍历到的子目录名检查 SKIP_DIRS，因此显式传入位于 SKIP_DIRS 内的 rootDir（如 data/sessions）会自动放行。
 */
async function walkSafeFilesAsync(rootDir, {
  roots,
  onFile,
  maxEntries = MAX_SCAN_ENTRIES,
  shouldStop = () => false,
  deadline = Infinity,
  signal = null,
  yieldEvery = SCAN_YIELD_EVERY,
  externalGuard = null,
}) {
  const visitedDirs = new Set();
  const rootReal = await tryRealpathAsync(rootDir);
  if (!roots.some((r) => isWithinRoot(rootReal, r.real))) {
    return { scanned: 0, timedOut: false, aborted: false };
  }
  visitedDirs.add(normCmp(rootReal));

  const stack = [rootDir];
  let scanned = 0;
  let opsSinceYield = 0;
  let timedOut = false;
  let aborted = false;

  const checkStop = () => {
    if (signal && signal.aborted) { aborted = true; return true; }
    if (Date.now() >= deadline) { timedOut = true; return true; }
    return shouldStop();
  };

  while (stack.length && scanned < maxEntries && !checkStop()) {
    const dir = stack.pop();
    let entries;
    try {
      entries = await fs.promises.readdir(dir, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const ent of entries) {
      if (scanned >= maxEntries || checkStop()) break;
      const name = ent.name;
      const full = path.join(dir, name);
      if (isSensitivePath(full)) continue;
      if (externalGuard) {
        if (/\.lnk$/i.test(name)) continue;
        if (isBlockedExternalPath(full)) continue;
      }

      let st = null;
      let isDir = false;
      let isFile = false;
      let realPathForRead = full;
      if (externalGuard || ent.isSymbolicLink()) {
        let realTarget;
        if (externalGuard) {
          try { realTarget = await fs.promises.realpath(full); } catch { continue; }
        } else {
          realTarget = await resolveRealPathBestEffortAsync(full);
        }
        if (!roots.some((r) => isWithinRoot(realTarget, r.real))) continue;
        if (isSensitivePath(realTarget)) continue;
        if (externalGuard) {
          if (isBlockedExternalPath(realTarget)) continue;
          if (!externalGuard(full, realTarget)) continue;
        }
        try { st = await fs.promises.stat(realTarget); } catch { continue; }
        isDir = st.isDirectory();
        isFile = st.isFile();
        realPathForRead = realTarget;
        if (isDir) {
          if (SKIP_DIRS.has(name)) continue;
          const dk = normCmp(realTarget);
          if (visitedDirs.has(dk)) continue;
          visitedDirs.add(dk);
        }
      } else {
        isDir = ent.isDirectory();
        isFile = ent.isFile();
        if (isDir && SKIP_DIRS.has(name)) continue;
      }

      scanned++;
      opsSinceYield++;

      if (isDir) {
        if (!externalGuard && !ent.isSymbolicLink()) {
          const dk = normCmp(await tryRealpathAsync(full));
          if (visitedDirs.has(dk)) continue;
          visitedDirs.add(dk);
        }
        stack.push(full);
      } else if (isFile) {
        await onFile(full, st, realPathForRead);
      }

      if (opsSinceYield >= yieldEvery) {
        opsSinceYield = 0;
        await yieldEventLoop();
        if (checkStop()) break;
      }
    }
  }
  return { scanned, timedOut, aborted };
}

/** 优先使用系统 rg（纯参数数组零 shell 注入）加速目录检索；不可用或参数不兼容时返回 null 平滑回退。 */
async function tryGrepWithRg({
  targetAbs,
  roots,
  toRel,
  pattern,
  ignoreCase,
  literal,
  incRe,
  incMatchBasename,
  limit,
  timeoutMs,
  signal,
}) {
  if (timeoutMs < 150) return null;
  if (!literal && /\(\?[=!<]|\\[1-9]/.test(pattern)) return null;
  const hasRg = await detectRgAvailable();
  if (!hasRg) return null;

  const args = [
    '--no-heading',
    '--with-filename',
    '--line-number',
    '--color=never',
    '--no-ignore',
    '--hidden',
    '--max-filesize',
    String(MAX_GREP_FILE_BYTES),
  ];
  if (ignoreCase) args.push('-i');
  if (literal) args.push('-F');
  for (const dirName of SKIP_DIRS) {
    args.push('--glob', `!${dirName}/**`);
  }
  for (const sDir of SENSITIVE_DIR_NAMES) {
    args.push('--glob', `!${sDir}/**`);
  }
  args.push(
    '--glob', '!.env',
    '--glob', '!.env.*',
    '--glob', '!*.pem',
    '--glob', '!*.key',
    '--glob', '!token.txt',
    '--glob', '!credentials.json',
    '--glob', '!secrets.json',
    '--glob', '!*.secret',
    '--glob', '!config.local.json',
  );
  args.push('--', pattern, '.');

  return await new Promise((resolve) => {
    let child;
    try {
      child = spawn('rg', args, { cwd: targetAbs, windowsHide: true, stdio: ['ignore', 'pipe', 'pipe'] });
    } catch {
      resolve(null);
      return;
    }

    const matches = [];
    const seenFiles = new Set();
    let truncated = false;
    let timedOut = false;
    let settled = false;
    let stdoutBuf = '';
    let stderrLen = 0;

    const finish = (val) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (signal && onAbort) {
        try { signal.removeEventListener('abort', onAbort); } catch { /* ignore */ }
      }
      resolve(val);
    };

    const stopChild = () => {
      try { child.kill(); } catch { /* ignore */ }
    };

    const timer = setTimeout(() => {
      timedOut = true;
      truncated = true;
      stopChild();
      finish({ matches, truncated: true, timedOut: true, scannedFiles: seenFiles.size });
    }, timeoutMs);
    if (typeof timer.unref === 'function') timer.unref();

    let onAbort = null;
    if (signal) {
      if (signal.aborted) {
        stopChild();
        finish({ matches, truncated: true, timedOut: false, scannedFiles: seenFiles.size });
        return;
      }
      onAbort = () => {
        truncated = true;
        stopChild();
        finish({ matches, truncated: true, timedOut: false, scannedFiles: seenFiles.size });
      };
      signal.addEventListener('abort', onAbort, { once: true });
    }

    const processLine = (line) => {
      if (!line || matches.length >= limit) return;
      const firstColon = line.indexOf(':');
      if (firstColon <= 0) return;
      const secondColon = line.indexOf(':', firstColon + 1);
      if (secondColon <= firstColon + 1) return;
      const relPart = line.slice(0, firstColon).replace(/^\.[\\/]/, '');
      const lineNo = Number(line.slice(firstColon + 1, secondColon));
      if (!Number.isInteger(lineNo) || lineNo <= 0) return;
      const text = line.slice(secondColon + 1);
      const absFile = path.resolve(targetAbs, relPart);
      if (isSensitivePath(absFile)) return;
      const realAbs = resolveRealPathBestEffort(absFile);
      if (!roots.some((r) => isWithinRoot(realAbs, r.real)) || isSensitivePath(realAbs)) return;
      const rel = toRel(absFile);
      if (incRe) {
        const ok = incMatchBasename
          ? (incRe.test(path.basename(absFile)) || incRe.test(rel))
          : incRe.test(rel);
        if (!ok) return;
      }
      seenFiles.add(rel);
      matches.push({ file: rel, line: lineNo, text: text.trim().slice(0, 240) });
      if (matches.length >= limit) {
        truncated = true;
        stopChild();
      }
    };

    child.stdout.on('data', (chunk) => {
      if (settled) return;
      stdoutBuf += chunk.toString('utf8');
      let nl;
      while ((nl = stdoutBuf.indexOf('\n')) >= 0) {
        const line = stdoutBuf.slice(0, nl).replace(/\r$/, '');
        stdoutBuf = stdoutBuf.slice(nl + 1);
        processLine(line);
        if (matches.length >= limit) break;
      }
    });
    child.stderr.on('data', (chunk) => { stderrLen += chunk.length; });
    child.once('error', () => finish(null));
    child.once('close', (code) => {
      if (settled) return;
      if (stdoutBuf.trim()) processLine(stdoutBuf.replace(/\r$/, ''));
      // rg 退出码：0=有命中，1=无命中，>=2=语法/参数不兼容 → 平滑回退到异步 JS 遍历
      if (!truncated && !timedOut && code !== 0 && code !== 1) {
        finish(null);
        return;
      }
      if (!truncated && !timedOut && code === 1 && stderrLen > 0) {
        finish(null);
        return;
      }
      finish({ matches, truncated, timedOut, scannedFiles: seenFiles.size });
    });
  });
}

/** 只读探测 Git 状态（优先真实 git.exe 含 Windows 兜底寻址，支持子目录向上找 git root / 脏文件数 / 最近提交；失败平滑降级为静态 .git/HEAD 解析） */
function readGitOverview(wsAbs) {
  return readGitOverviewSync(wsAbs, { recentLimit: 5 });
}

/**
 * 向 ToolRegistry 注册完整原生 Coding Harness 工具包。
 *
 * @param {object} toolRegistry
 * @param {object} opts
 * @param {string} opts.workspace
 * @param {Function} [opts.log]
 * @param {string[]} [opts.extraAllowedRoots]
 * @returns {() => void} 统一 disposer（热卸载全部 5 个工具）
 */
export function registerCoderTools(toolRegistry, { workspace, log = () => {}, extraAllowedRoots = [], checkGrantedReadPath = null } = {}) {
  if (!toolRegistry || typeof toolRegistry.register !== 'function') {
    throw new Error('registerCoderTools 需要有效的 toolRegistry');
  }
  const logger = typeof log === 'function' ? log : () => {};
  const defaultScope = normalizeAllowedRoots(workspace, extraAllowedRoots);
  const disposers = [];

  const resolveScope = (ctx) => {
    const dynamicWs = ctx && typeof ctx.workspace === 'string' ? ctx.workspace.trim() : '';
    const scope = dynamicWs ? normalizeAllowedRoots(dynamicWs, extraAllowedRoots) : defaultScope;
    const { wsAbs, roots } = scope;
    /** 写工具（patch_file）及工作区默认守卫：绝不放行工作区外路径 */
    const safePath = (p) => assertSafeWorkspacePath(p, wsAbs, extraAllowedRoots);
    /** 只读工具路径守卫：先走 safePath(p)，仅当抛 PATH_DENIED 时尝试会话级外部只读授权 */
    const safeReadPath = (p) => {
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
    return { wsAbs, roots, safePath, safeReadPath, toRel };
  };

  // 1. patch_file
  disposers.push(toolRegistry.register({
    name: 'patch_file',
    effect: 'write',
    concurrentSafe: false,
    replaySafe: false,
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
    handler: ({ path: filePath, target, replacement, replaceAll = false }, ctx) => {
      const { safePath, toRel } = resolveScope(ctx);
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
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '异步高速正则/字面量代码检索，遍历父目录时自动跳过 .git / node_modules / target / dist / data / models / assets / backups / runtime / _verify 与二进制、敏感文件；显式传入跳过目录内部路径时放行；内置 12s 墙钟上限优雅截断。',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: '正则表达式或字面量检索词' },
        dir: { type: 'string', description: '检索起始目录或单文件（相对工作区或已授权只读外部路径，默认 .）' },
        include: { type: 'string', description: '文件通配符过滤，例 *.mjs 或 src/**/*.js' },
        ignoreCase: { type: 'boolean', description: '忽略大小写，默认 false' },
        literal: { type: 'boolean', description: '按纯字面量匹配（不作为正则解析），默认 false' },
        maxMatches: { type: 'integer', description: '最大命中数，默认 50，上限 300' },
        timeoutMs: { type: 'integer', description: '扫描墙钟上限（毫秒），默认 12000，上限 60000' },
      },
      required: ['pattern'],
    },
    digest: {
      kind: 'search',
      targetArgs: ['pattern', 'dir'],
      foldPolicy: 'turn-end',
    },
    handler: async ({ pattern, dir = '.', include, ignoreCase = false, literal = false, maxMatches = 50, timeoutMs }, ctx) => {
      const { roots, safeReadPath, toRel } = resolveScope(ctx);
      const pat = String(pattern ?? '');
      if (!pat) throw new Error('pattern 不能为空');
      const { abs: targetAbs, external } = safeReadPath(dir || '.');
      const limit = Math.max(1, Math.min(Number(maxMatches) || 50, 300));
      const effectiveTimeoutMs = normalizeScanTimeoutMs(timeoutMs);
      const deadline = Date.now() + effectiveTimeoutMs;
      const signal = (ctx && ctx.signal) || null;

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
      try { st0 = await fs.promises.stat(targetAbs); } catch { throw new Error('路径不存在: ' + (dir || '.')); }

      if (!external && st0.isDirectory()) {
        const rgRes = await tryGrepWithRg({
          targetAbs,
          roots,
          toRel,
          pattern: pat,
          ignoreCase: Boolean(ignoreCase),
          literal: Boolean(literal),
          incRe,
          incMatchBasename,
          limit,
          timeoutMs: Math.max(1, deadline - Date.now()),
          signal,
        });
        if (rgRes) {
          const formattedLines = rgRes.matches.map((m) => m.file + ':' + m.line + ':' + m.text);
          return {
            ok: true,
            pattern: pat,
            dir: toRel(targetAbs),
            totalMatches: rgRes.matches.length,
            truncated: Boolean(rgRes.truncated || rgRes.timedOut),
            timedOut: Boolean(rgRes.timedOut),
            scannedFiles: rgRes.scannedFiles,
            lines: formattedLines,
            matches: rgRes.matches,
          };
        }
      }

      const matches = [];
      let scannedFiles = 0;
      let truncated = false;
      let timedOut = false;

      const scanOne = async (absFile, stIn, readAbs = absFile) => {
        if (matches.length >= limit) { truncated = true; return; }
        if (Date.now() >= deadline) { timedOut = true; truncated = true; return; }
        if (signal && signal.aborted) { truncated = true; return; }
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
          try { st = await fs.promises.stat(readAbs); } catch { return; }
        }
        if (!st.isFile() || st.size > MAX_GREP_FILE_BYTES) return;
        if (await isLikelyBinaryFileAsync(readAbs)) return;
        if (Date.now() >= deadline) { timedOut = true; truncated = true; return; }

        let text;
        try { text = await fs.promises.readFile(readAbs, 'utf8'); } catch { return; }
        scannedFiles++;
        const lines = text.split(/\r?\n/);
        for (let i = 0; i < lines.length; i++) {
          if (i > 0 && (i & 2047) === 0) {
            await yieldEventLoop();
            if (Date.now() >= deadline) { timedOut = true; truncated = true; return; }
            if (signal && signal.aborted) { truncated = true; return; }
          }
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
        await scanOne(targetAbs, st0, targetAbs);
      } else {
        const extRealRoot = external ? await tryRealpathAsync(targetAbs) : null;
        const scanRoots = external ? [{ abs: targetAbs, real: extRealRoot }] : roots;
        const externalGuard = external
          ? (fullPath, realTarget) => {
              if (!isWithinRoot(realTarget, extRealRoot)) return false;
              const sub = checkGrantedReadPath(ctx.sessionId, fullPath);
              return Boolean(sub && sub.allowed === true && sub.realPath && isWithinRoot(sub.realPath, extRealRoot));
            }
          : null;
        const walkRes = await walkSafeFilesAsync(targetAbs, {
          roots: scanRoots,
          externalGuard,
          onFile: scanOne,
          shouldStop: () => matches.length >= limit || timedOut,
          deadline,
          signal,
        });
        if (walkRes.timedOut) {
          timedOut = true;
          truncated = true;
        }
      }

      const formattedLines = matches.map((m) => m.file + ':' + m.line + ':' + m.text);
      return {
        ok: true,
        pattern: pat,
        dir: external ? targetAbs : toRel(targetAbs),
        totalMatches: matches.length,
        truncated: Boolean(truncated || timedOut),
        timedOut,
        scannedFiles,
        lines: formattedLines,
        matches,
      };
    },
  }));

  // 3. glob_files
  disposers.push(toolRegistry.register({
    name: 'glob_files',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
    description: '异步递归文件通配符匹配（支持 * / ** / ?），遍历父目录时自动跳过重型目录与敏感/越界路径，显式传入跳过目录内路径时放行；内置 12s 墙钟上限优雅截断。',
    parameters: {
      type: 'object',
      properties: {
        pattern: { type: 'string', description: '通配符，例 **/*.mjs 或 src/*.js' },
        dir: { type: 'string', description: '起始目录（相对工作区或已授权只读外部目录，默认 .）' },
        maxResults: { type: 'integer', description: '最大返回数，默认 200，上限 1000' },
        timeoutMs: { type: 'integer', description: '扫描墙钟上限（毫秒），默认 12000，上限 60000' },
      },
      required: ['pattern'],
    },
    digest: {
      kind: 'search',
      targetArgs: ['pattern', 'dir'],
      foldPolicy: 'turn-end',
    },
    handler: async ({ pattern, dir = '.', maxResults = 200, timeoutMs }, ctx) => {
      const { roots, safeReadPath, toRel } = resolveScope(ctx);
      const pat = String(pattern || '').trim();
      if (!pat) throw new Error('pattern 不能为空');
      const { abs: rootAbs, external } = safeReadPath(dir || '.');
      let st0;
      try { st0 = await fs.promises.stat(rootAbs); } catch { throw new Error('目录不存在: ' + (dir || '.')); }
      if (!st0.isDirectory()) throw new Error('dir 必须是目录: ' + (dir || '.'));

      const limit = Math.max(1, Math.min(Number(maxResults) || 200, 1000));
      const effectiveTimeoutMs = normalizeScanTimeoutMs(timeoutMs);
      const deadline = Date.now() + effectiveTimeoutMs;
      const signal = (ctx && ctx.signal) || null;
      const re = globToRegex(pat);
      const matchBasename = !pat.replace(/\\/g, '/').includes('/');
      const files = [];
      let truncated = false;
      let scannedFiles = 0;

      const extRealRoot = external ? await tryRealpathAsync(rootAbs) : null;
      const scanRoots = external ? [{ abs: rootAbs, real: extRealRoot }] : roots;
      const externalGuard = external
        ? (fullPath, realTarget) => {
            if (!isWithinRoot(realTarget, extRealRoot)) return false;
            const sub = checkGrantedReadPath(ctx.sessionId, fullPath);
            return Boolean(sub && sub.allowed === true && sub.realPath && isWithinRoot(sub.realPath, extRealRoot));
          }
        : null;

      const walkRes = await walkSafeFilesAsync(rootAbs, {
        roots: scanRoots,
        externalGuard,
        onFile: (full) => {
          scannedFiles++;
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
        deadline,
        signal,
      });

      const timedOut = Boolean(walkRes.timedOut);
      if (timedOut) truncated = true;
      files.sort();
      return {
        ok: true,
        pattern: pat,
        dir: external ? rootAbs : toRel(rootAbs),
        count: files.length,
        truncated,
        timedOut,
        scanned: walkRes.scanned,
        scannedFiles,
        files,
      };
    },
  }));

  // 4. read_file_range
  disposers.push(toolRegistry.register({
    name: 'read_file_range',
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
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
      const { safeReadPath, toRel } = resolveScope(ctx);
      const { abs, external } = safeReadPath(filePath);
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
    effect: 'read',
    concurrentSafe: true,
    replaySafe: true,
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
    handler: ({ dir = '.', maxDepth = 2, maxEntries = 80 } = {}, ctx) => {
      const { roots, safePath, toRel } = resolveScope(ctx);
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
      const project = detectProjectProfile(rootAbs);
      return {
        ok: true,
        dir: toRel(rootAbs),
        workspacePath: rootAbs,
        git,
        project,
        heavyDevReady: {
          hasGitBaseline: Boolean(git.isGitRepo),
          hasTestGate: Boolean(project.recommendedTestPreset || project.testScripts.length > 0),
          canCheckpoint: Boolean(git.isGitRepo && git.source === 'git-cli'),
        },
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
