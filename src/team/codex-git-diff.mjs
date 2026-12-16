// src/team/codex-git-diff.mjs —— Git 工作区 Diff 摘要与安全防穿越单文件 Diff 预览（纯零依赖）

import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { execFile } from 'node:child_process';

const MAX_DIFF_BYTES = 180 * 1024;
const MAX_UNTRACKED_PREVIEW_BYTES = 32 * 1024;
const MAX_UNTRACKED_PREVIEW_LINES = 260;
const GIT_MAX_BUFFER_BYTES = 2 * 1024 * 1024;
const GIT_TIMEOUT_MS = 8000;

let cachedGitExe = null;

export function resolveGitExe() {
  if (cachedGitExe !== null) return cachedGitExe;
  const home = os.homedir();
  const candidates = [
    path.join(home, 'AppData', 'Local', 'Programs', 'Git', 'cmd', 'git.exe'),
    'C:\\Program Files\\Git\\cmd\\git.exe',
    path.join(home, '.workbuddy', 'binaries', 'PortableGit', 'cmd', 'git.exe'),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) {
      cachedGitExe = c;
      return c;
    }
  }
  cachedGitExe = 'git';
  return cachedGitExe;
}

function runGit(cwd, args, { timeoutMs = GIT_TIMEOUT_MS } = {}) {
  return new Promise((resolve, reject) => {
    execFile(
      resolveGitExe(),
      ['-c', 'core.quotepath=false', ...args],
      {
        cwd,
        windowsHide: true,
        timeout: timeoutMs,
        maxBuffer: GIT_MAX_BUFFER_BYTES,
        encoding: 'utf8',
      },
      (err, stdout, stderr) => {
        if (err) {
          const e = new Error((stderr || err.message || 'git failed').trim());
          e.code = err.code;
          e.isMaxBuffer = err.code === 'ERR_CHILD_PROCESS_STDIO_MAXBUFFER';
          reject(e);
          return;
        }
        resolve(stdout || '');
      }
    );
  });
}

function isInsideRoot(realRoot, realTarget) {
  const normRoot = process.platform === 'win32' ? realRoot.toLowerCase() : realRoot;
  const normTarget = process.platform === 'win32' ? realTarget.toLowerCase() : realTarget;
  const rel = path.relative(normRoot, normTarget);
  return Boolean(rel) && !rel.startsWith('..') && !path.isAbsolute(rel);
}

function isDangerousRelPath(relPath) {
  if (typeof relPath !== 'string') return true;
  if (!relPath || relPath.includes('\0')) return true;
  if (relPath.startsWith('-')) return true;
  if (path.isAbsolute(relPath)) return true;
  if (/^[A-Za-z]:/.test(relPath)) return true;
  if (relPath.startsWith('\\\\') || relPath.startsWith('//')) return true;
  const segs = relPath.split(/[\\/]+/);
  if (segs.some((s) => s === '..')) return true;
  return false;
}

function readHeadBytesSafe(filePath, maxBytes = MAX_UNTRACKED_PREVIEW_BYTES) {
  const fd = fs.openSync(filePath, 'r');
  try {
    const buf = Buffer.allocUnsafe(maxBytes);
    const n = fs.readSync(fd, buf, 0, maxBytes, 0);
    return buf.subarray(0, Math.max(0, n));
  } finally {
    fs.closeSync(fd);
  }
}

/**
 * 检查从 realRoot 到 absTarget 路径上的每一级目录/文件，确保不存在越界符号链接。
 */
function hasSymlinkOrEscape(resolvedRoot, realRoot, cleanRel) {
  const segs = cleanRel.split(/[\\/]+/).filter(Boolean);
  let cursor = resolvedRoot;
  for (const seg of segs) {
    cursor = path.join(cursor, seg);
    if (!fs.existsSync(cursor)) break;
    const lst = fs.lstatSync(cursor);
    if (lst.isSymbolicLink()) {
      return { blocked: true, reason: '符号链接目标已拒绝读取' };
    }
    const realCursor = fs.realpathSync(cursor);
    if (!isInsideRoot(realRoot, realCursor)) {
      return { blocked: true, reason: '真实路径越界，已拒绝读取' };
    }
  }
  return { blocked: false, reason: null };
}

/**
 * 汇总仓库 staged / unstaged / untracked 变更与增删行数（支持中文路径）。
 */
export async function getRepoDiffSummary(cwd) {
  if (!cwd || !fs.existsSync(cwd)) {
    return {
      isRepo: false,
      error: '工作目录不存在',
      changedFiles: 0,
      insertions: 0,
      deletions: 0,
      totalFiles: 0,
      totalAdded: 0,
      totalDeleted: 0,
      files: [],
    };
  }
  let repoRoot = '';
  try {
    repoRoot = (await runGit(cwd, ['rev-parse', '--show-toplevel'])).trim();
  } catch {
    return {
      isRepo: false,
      error: '当前工作区不是 Git 仓库',
      changedFiles: 0,
      insertions: 0,
      deletions: 0,
      totalFiles: 0,
      totalAdded: 0,
      totalDeleted: 0,
      files: [],
    };
  }

  let branch = '';
  try {
    branch = (await runGit(repoRoot, ['rev-parse', '--abbrev-ref', 'HEAD'])).trim();
  } catch {}

  const [statusOut, numstatOut, cachedNumstatOut] = await Promise.all([
    runGit(repoRoot, ['status', '--porcelain=v1', '-uall']).catch(() => ''),
    runGit(repoRoot, ['diff', '--numstat']).catch(() => ''),
    runGit(repoRoot, ['diff', '--cached', '--numstat']).catch(() => ''),
  ]);

  const statsMap = new Map();
  const ingestNumstat = (raw) => {
    for (const line of raw.split(/\r?\n/)) {
      if (!line.trim()) continue;
      const parts = line.split('\t');
      if (parts.length < 3) continue;
      const added = parts[0] === '-' ? 0 : parseInt(parts[0], 10) || 0;
      const deleted = parts[1] === '-' ? 0 : parseInt(parts[1], 10) || 0;
      const filePath = parts.slice(2).join('\t').trim();
      const prev = statsMap.get(filePath) || { added: 0, deleted: 0, binary: false };
      prev.added += added;
      prev.deleted += deleted;
      if (parts[0] === '-' || parts[1] === '-') prev.binary = true;
      statsMap.set(filePath, prev);
    }
  };
  ingestNumstat(numstatOut);
  ingestNumstat(cachedNumstatOut);

  const files = [];
  for (const line of statusOut.split(/\r?\n/)) {
    if (!line || line.length < 4) continue;
    const code = line.slice(0, 2);
    let rawPath = line.slice(3).trim();
    if (rawPath.includes(' -> ')) {
      rawPath = rawPath.split(' -> ').pop().trim();
    }
    if (rawPath.startsWith('"') && rawPath.endsWith('"')) {
      rawPath = rawPath.slice(1, -1);
    }
    const st = statsMap.get(rawPath) || { added: 0, deleted: 0, binary: false };
    files.push({
      path: rawPath,
      status: code.trim() || 'M',
      insertions: st.added,
      deletions: st.deleted,
      added: st.added,
      deleted: st.deleted,
      binary: st.binary,
    });
  }

  let insertions = 0;
  let deletions = 0;
  for (const f of files) {
    insertions += f.insertions;
    deletions += f.deletions;
  }

  return {
    isRepo: true,
    repoRoot,
    branch,
    changedFiles: files.length,
    insertions,
    deletions,
    totalFiles: files.length,
    totalAdded: insertions,
    totalDeleted: deletions,
    files: files.slice(0, 120),
  };
}

/**
 * 读取单文件 Diff（严格防路径穿越 / 绝对路径 / 符号链接越界，2MB buffer 保护，未跟踪文件 32KB/260 行预览，全量脱敏）。
 */
export async function getFileDiff(cwd, relPath, redactFnOrOpts = (s) => s) {
  const redactFn =
    typeof redactFnOrOpts === 'function'
      ? redactFnOrOpts
      : typeof redactFnOrOpts?.redactFn === 'function'
      ? redactFnOrOpts.redactFn
      : (s) => s;

  if (!cwd || !relPath) {
    return { ok: false, code: 'BAD_PATH', error: '缺少目录或文件路径', diff: '' };
  }
  let repoRoot = '';
  try {
    repoRoot = (await runGit(cwd, ['rev-parse', '--show-toplevel'])).trim();
  } catch {
    return { ok: false, code: 'NOT_A_REPO', error: '当前目录不是 Git 仓库', diff: '' };
  }

  const cleanRel = String(relPath).replace(/^["']|["']$/g, '').trim();
  if (isDangerousRelPath(cleanRel)) {
    return { ok: false, code: 'PATH_TRAVERSAL_DENIED', error: '非法文件路径或路径越界，已拒绝读取', diff: '' };
  }

  const resolvedRoot = path.resolve(repoRoot);
  const absTarget = path.resolve(resolvedRoot, cleanRel);
  if (!isInsideRoot(resolvedRoot, absTarget)) {
    return { ok: false, code: 'PATH_TRAVERSAL_DENIED', error: '路径越界，已拒绝读取', diff: '' };
  }

  let realRoot = resolvedRoot;
  try {
    realRoot = fs.realpathSync(resolvedRoot);
  } catch {}

  try {
    const check = hasSymlinkOrEscape(resolvedRoot, realRoot, cleanRel);
    if (check.blocked) {
      return { ok: false, code: 'SYMLINK_ESCAPE_DENIED', error: check.reason, diff: '' };
    }
  } catch {
    return { ok: false, code: 'PATH_VERIFY_FAILED', error: '无法验证目标文件边界', diff: '' };
  }

  let diff = '';
  let maxBufExceeded = false;
  try {
    diff = await runGit(repoRoot, ['diff', 'HEAD', '--', cleanRel]);
  } catch (err) {
    if (err?.isMaxBuffer) {
      maxBufExceeded = true;
    } else {
      try {
        diff = await runGit(repoRoot, ['diff', '--', cleanRel]);
      } catch (err2) {
        if (err2?.isMaxBuffer) maxBufExceeded = true;
      }
    }
  }

  if (maxBufExceeded) {
    return {
      ok: true,
      repoRoot,
      file: cleanRel,
      diff: '(该文件 Diff 超过 2MB 上限，已跳过全文展示以避免内存溢出)',
      truncated: true,
    };
  }

  // 仅对 git status 确认为未跟踪(??)的普通非符号链接文件提供前 32KB / 260 行预览
  if (!diff.trim() && fs.existsSync(absTarget)) {
    try {
      const statusSingle = (await runGit(repoRoot, ['status', '--porcelain=v1', '--', cleanRel])).trim();
      const isUntracked = statusSingle.startsWith('?? ');
      if (isUntracked) {
        const st = fs.lstatSync(absTarget);
        if (st.isFile() && !st.isSymbolicLink()) {
          const buf = readHeadBytesSafe(absTarget, MAX_UNTRACKED_PREVIEW_BYTES);
          if (buf.includes(0x00)) {
            diff = '(二进制新文件，跳过文本 Diff 预览)';
          } else {
            const text = buf.toString('utf8');
            const allLines = text.split(/\r?\n/);
            const lines = allLines.slice(0, MAX_UNTRACKED_PREVIEW_LINES);
            const wasClipped = st.size > MAX_UNTRACKED_PREVIEW_BYTES || allLines.length > MAX_UNTRACKED_PREVIEW_LINES;
            diff =
              `--- /dev/null\n+++ b/${cleanRel}\n@@ -0,0 +1,${lines.length} @@\n` +
              lines.map((l) => `+${l}`).join('\n') +
              (wasClipped ? '\n... [新文件超过 32KB / 260 行已截断]' : '');
          }
        }
      }
    } catch {}
  }

  let safeDiff = redactFn(diff || '(无文本差异)');
  let truncated = false;
  if (Buffer.byteLength(safeDiff, 'utf8') > MAX_DIFF_BYTES) {
    safeDiff = safeDiff.slice(0, MAX_DIFF_BYTES) + '\n\n... [Diff 过长已截断]';
    truncated = true;
  }
  return { ok: true, repoRoot, file: cleanRel, diff: safeDiff, truncated };
}
