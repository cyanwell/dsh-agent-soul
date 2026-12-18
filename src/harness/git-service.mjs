// src/harness/git-service.mjs
// Wave 6 Harness v4.0 —— 纯 node:child_process execFile/spawn 封装 Git 子进程（W6-C）。
// 严禁 shell 拼接防命令注入，兼容 Windows PowerShell 5.1 / Git for Windows 路径，
// 优先采用机器可读 NUL 分隔输出，使用独立临时索引生成候选快照，绝不污染用户真实暂存区。
// 零新增依赖，纯 Node.js ESM，UTF-8 无 BOM。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFile, execFileSync, spawn } from 'node:child_process';
import { decodeOutput } from '../util/decode.mjs';

export const EMPTY_TREE_SHA = '4b825dc642cb6eb9a060e54bf8d69288fbee4904';

const DEFAULT_TIMEOUT_MS = 30_000;
const DEFAULT_MAX_BUFFER = 32 * 1024 * 1024;

export class GitServiceError extends Error {
  constructor(code, message, details = null) {
    super(message);
    this.name = 'GitServiceError';
    this.code = code;
    if (details !== null) this.details = details;
  }
}

let _cachedGitBin = null;

export function resetGitBinCache() {
  _cachedGitBin = null;
}

/**
 * 探测可用的 Git 可执行文件路径（兼容 Windows 用户态安装、Scoop/Choco 与缺 PATH 环境，不硬编码个人绝对路径）。
 */
export function resolveGitBin(overrideBin = null) {
  if (overrideBin && typeof overrideBin === 'string') return overrideBin;
  if (_cachedGitBin) return _cachedGitBin;

  const candidates = [];
  const pushUnique = (p) => {
    if (!p || typeof p !== 'string') return;
    if (!candidates.includes(p)) candidates.push(p);
  };

  if (process.env.GIT_BIN) pushUnique(process.env.GIT_BIN);
  pushUnique('git');

  if (process.platform === 'win32') {
    const pfList = [
      process.env.ProgramW6432,
      process.env.ProgramFiles,
      process.env['ProgramFiles(x86)'],
      'C:\\Program Files',
      'C:\\Program Files (x86)',
    ];
    for (const pf of pfList) {
      if (!pf) continue;
      pushUnique(path.join(pf, 'Git', 'cmd', 'git.exe'));
      pushUnique(path.join(pf, 'Git', 'bin', 'git.exe'));
      pushUnique(path.join(pf, 'Git', 'mingw64', 'bin', 'git.exe'));
    }
    if (process.env.LOCALAPPDATA) {
      pushUnique(path.join(process.env.LOCALAPPDATA, 'Programs', 'Git', 'cmd', 'git.exe'));
      pushUnique(path.join(process.env.LOCALAPPDATA, 'Programs', 'Git', 'bin', 'git.exe'));
    }
    if (process.env.ProgramData) {
      pushUnique(path.join(process.env.ProgramData, 'chocolatey', 'bin', 'git.exe'));
    }
    try {
      const home = os.homedir();
      if (home) {
        pushUnique(path.join(home, 'AppData', 'Local', 'Programs', 'Git', 'cmd', 'git.exe'));
        pushUnique(path.join(home, 'scoop', 'shims', 'git.exe'));
        pushUnique(path.join(home, 'scoop', 'apps', 'git', 'current', 'cmd', 'git.exe'));
      }
    } catch {
      // ignore
    }
  }

  for (const cand of candidates) {
    if (!cand) continue;
    if (cand === 'git') {
      try {
        execFileSync('git', ['--version'], { stdio: 'ignore', windowsHide: true, timeout: 5000 });
        _cachedGitBin = 'git';
        return _cachedGitBin;
      } catch {
        continue;
      }
    }
    if (fs.existsSync(cand)) {
      try {
        execFileSync(cand, ['--version'], { stdio: 'ignore', windowsHide: true, timeout: 5000 });
        _cachedGitBin = cand;
        return _cachedGitBin;
      } catch {
        continue;
      }
    }
  }

  return 'git';
}

function assertSafeArgs(args) {
  if (!Array.isArray(args)) {
    throw new GitServiceError('INVALID_GIT_ARGS', 'git arguments must be an array');
  }
  for (let i = 0; i < args.length; i++) {
    const a = args[i];
    if (typeof a !== 'string') {
      throw new GitServiceError('INVALID_GIT_ARGS', `git argument[${i}] must be a string`);
    }
    if (a.includes('\0')) {
      throw new GitServiceError('INVALID_GIT_ARGS', `git argument[${i}] must not contain NUL byte`);
    }
  }
}

export function assertSafeRefName(ref, label = 'ref') {
  if (typeof ref !== 'string' || !ref.trim()) {
    throw new GitServiceError('INVALID_GIT_REF', `${label} must be a non-empty string`);
  }
  const s = ref.trim();
  if (
    s.startsWith('-')
    || s.includes('\0')
    || /[\x00-\x1f\x7f~^:?*[\]\\]/.test(s)
    || /\s/.test(s)
    || s.includes('..')
    || s.includes('@{')
    || s.endsWith('.')
    || s.endsWith('/')
    || s.endsWith('.lock')
  ) {
    throw new GitServiceError('INVALID_GIT_REF', `unsafe git ${label}: ${JSON.stringify(ref)}`);
  }
  return s;
}

/**
 * 执行 Git 命令（默认 execFile；带 stdin 输入时使用 spawn 传输二进制 Buffer）。
 * 强制 shell:false 与 windowsHide:true，绝不拼接 shell 命令。
 */
function runGitRaw(gitBin, cwd, args, opts = {}) {
  assertSafeArgs(args);
  const fullArgs = opts.noQuotePathOverride ? args : ['-c', 'core.quotepath=false', ...args];
  const timeoutMs = Number.isInteger(opts.timeoutMs) && opts.timeoutMs > 0 ? opts.timeoutMs : DEFAULT_TIMEOUT_MS;
  const maxBuffer = Number.isInteger(opts.maxBuffer) && opts.maxBuffer > 0 ? opts.maxBuffer : DEFAULT_MAX_BUFFER;
  const env = opts.env ? { ...process.env, ...opts.env } : process.env;
  const binary = opts.binary === true;

  if (opts.input !== undefined && opts.input !== null) {
    const inputBuf = Buffer.isBuffer(opts.input) ? opts.input : Buffer.from(String(opts.input), 'utf8');
    return new Promise((resolve) => {
      let stdoutLen = 0;
      let stderrLen = 0;
      const stdoutChunks = [];
      const stderrChunks = [];
      let settled = false;
      let timedOut = false;

      const child = spawn(gitBin, fullArgs, {
        cwd,
        env,
        shell: false,
        windowsHide: true,
        stdio: ['pipe', 'pipe', 'pipe'],
      });

      const timer = setTimeout(() => {
        timedOut = true;
        try { child.kill(); } catch { /* ignore */ }
      }, timeoutMs);

      const finish = (res) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        resolve(res);
      };

      child.stdout.on('data', (chunk) => {
        stdoutLen += chunk.length;
        if (stdoutLen <= maxBuffer) stdoutChunks.push(chunk);
      });
      child.stderr.on('data', (chunk) => {
        stderrLen += chunk.length;
        if (stderrLen <= maxBuffer) stderrChunks.push(chunk);
      });

      child.on('error', (err) => {
        finish({
          ok: false,
          exitCode: -1,
          code: err.code || 'GIT_SPAWN_ERROR',
          stdoutBuf: Buffer.concat(stdoutChunks),
          stderrBuf: Buffer.concat(stderrChunks),
          stdout: decodeOutput(Buffer.concat(stdoutChunks)),
          stderr: err.message,
          args: fullArgs,
        });
      });

      child.on('close', (code) => {
        const stdoutBuf = Buffer.concat(stdoutChunks);
        const stderrBuf = Buffer.concat(stderrChunks);
        const stdout = binary ? stdoutBuf.toString('utf8') : decodeOutput(stdoutBuf);
        const stderr = decodeOutput(stderrBuf);
        if (timedOut) {
          finish({
            ok: false,
            exitCode: code ?? -1,
            code: 'GIT_TIMEOUT',
            stdoutBuf,
            stderrBuf,
            stdout,
            stderr: stderr || `git timed out after ${timeoutMs}ms`,
            args: fullArgs,
          });
          return;
        }
        finish({
          ok: code === 0,
          exitCode: code ?? -1,
          code: code === 0 ? 'OK' : 'GIT_EXIT_NONZERO',
          stdoutBuf,
          stderrBuf,
          stdout,
          stderr,
          args: fullArgs,
        });
      });

      child.stdin.on('error', () => {
        // 进程提前退出可能触发 EPIPE，交由 close 回调汇总 stderr
      });
      child.stdin.end(inputBuf);
    });
  }

  return new Promise((resolve) => {
    execFile(
      gitBin,
      fullArgs,
      {
        cwd,
        env,
        encoding: 'buffer',
        maxBuffer,
        timeout: timeoutMs,
        windowsHide: true,
      },
      (err, stdoutBuf, stderrBuf) => {
        const sOut = Buffer.isBuffer(stdoutBuf) ? stdoutBuf : Buffer.from(String(stdoutBuf || ''), 'utf8');
        const sErr = Buffer.isBuffer(stderrBuf) ? stderrBuf : Buffer.from(String(stderrBuf || ''), 'utf8');
        const stdout = binary ? sOut.toString('utf8') : decodeOutput(sOut);
        const stderr = decodeOutput(sErr);
        if (err) {
          resolve({
            ok: false,
            exitCode: typeof err.code === 'number' ? err.code : -1,
            code: err.killed ? 'GIT_TIMEOUT' : (typeof err.code === 'string' ? err.code : 'GIT_EXIT_NONZERO'),
            stdoutBuf: sOut,
            stderrBuf: sErr,
            stdout,
            stderr: stderr || err.message,
            args: fullArgs,
          });
          return;
        }
        resolve({
          ok: true,
          exitCode: 0,
          code: 'OK',
          stdoutBuf: sOut,
          stderrBuf: sErr,
          stdout,
          stderr,
          args: fullArgs,
        });
      },
    );
  });
}

/**
 * 解析 git status --porcelain=v2 -z --branch 的 NUL 分隔机器可读输出。
 */
export function parsePorcelainV2Z(rawText) {
  const tokens = String(rawText || '').split('\0');
  const branch = { oid: null, head: null, upstream: null, ahead: 0, behind: 0 };
  const staged = [];
  const unstaged = [];
  const untracked = [];
  const unmerged = [];
  const renamed = [];
  const entries = [];

  for (let i = 0; i < tokens.length; i++) {
    const tok = tokens[i];
    if (!tok) continue;

    if (tok.startsWith('# ')) {
      const rest = tok.slice(2);
      if (rest.startsWith('branch.oid ')) branch.oid = rest.slice('branch.oid '.length).trim();
      else if (rest.startsWith('branch.head ')) branch.head = rest.slice('branch.head '.length).trim();
      else if (rest.startsWith('branch.upstream ')) branch.upstream = rest.slice('branch.upstream '.length).trim();
      else if (rest.startsWith('branch.ab ')) {
        const m = rest.slice('branch.ab '.length).trim().match(/^\+(\d+)\s+-(\d+)$/);
        if (m) {
          branch.ahead = Number(m[1]);
          branch.behind = Number(m[2]);
        }
      }
      continue;
    }

    const kind = tok[0];
    if (kind === '?') {
      const p = tok.slice(2).replace(/\\/g, '/');
      untracked.push(p);
      entries.push({ kind: 'untracked', xy: '??', path: p });
      continue;
    }
    if (kind === '!') {
      continue;
    }

    if (kind === '1') {
      // 1 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <path>
      let spaceCount = 0;
      let pathIdx = -1;
      for (let j = 0; j < tok.length; j++) {
        if (tok[j] === ' ') {
          spaceCount += 1;
          if (spaceCount === 8) {
            pathIdx = j + 1;
            break;
          }
        }
      }
      if (pathIdx < 0) continue;
      const header = tok.slice(0, pathIdx - 1).split(' ');
      const xy = header[1] || '..';
      const p = tok.slice(pathIdx).replace(/\\/g, '/');
      if (xy[0] !== '.') staged.push(p);
      if (xy[1] !== '.') unstaged.push(p);
      entries.push({ kind: 'changed', xy, stagedCode: xy[0], unstagedCode: xy[1], path: p });
      continue;
    }

    if (kind === '2') {
      // 2 <XY> <sub> <mH> <mI> <mW> <hH> <hI> <X><score> <path>\0<origPath>\0
      let spaceCount = 0;
      let pathIdx = -1;
      for (let j = 0; j < tok.length; j++) {
        if (tok[j] === ' ') {
          spaceCount += 1;
          if (spaceCount === 9) {
            pathIdx = j + 1;
            break;
          }
        }
      }
      if (pathIdx < 0) continue;
      const header = tok.slice(0, pathIdx - 1).split(' ');
      const xy = header[1] || '..';
      const p = tok.slice(pathIdx).replace(/\\/g, '/');
      const origPath = (tokens[i + 1] || '').replace(/\\/g, '/');
      i += 1;
      if (xy[0] !== '.') staged.push(p);
      if (xy[1] !== '.') unstaged.push(p);
      renamed.push({ from: origPath, to: p, xy });
      entries.push({ kind: 'renamed', xy, stagedCode: xy[0], unstagedCode: xy[1], path: p, origPath });
      continue;
    }

    if (kind === 'u') {
      // u <XY> <sub> <m1> <m2> <m3> <mW> <h1> <h2> <h3> <path>
      let spaceCount = 0;
      let pathIdx = -1;
      for (let j = 0; j < tok.length; j++) {
        if (tok[j] === ' ') {
          spaceCount += 1;
          if (spaceCount === 10) {
            pathIdx = j + 1;
            break;
          }
        }
      }
      if (pathIdx < 0) continue;
      const header = tok.slice(0, pathIdx - 1).split(' ');
      const xy = header[1] || 'UU';
      const p = tok.slice(pathIdx).replace(/\\/g, '/');
      unmerged.push(p);
      entries.push({ kind: 'unmerged', xy, path: p });
    }
  }

  const clean = staged.length === 0 && unstaged.length === 0 && untracked.length === 0 && unmerged.length === 0;
  return {
    branch,
    staged,
    unstaged,
    untracked,
    unmerged,
    renamed,
    entries,
    clean,
  };
}

/**
 * 解析 git diff --name-status -z 的输出。
 */
export function parseNameStatusZ(rawText) {
  const tokens = String(rawText || '').split('\0');
  const files = [];
  for (let i = 0; i < tokens.length; i++) {
    const code = tokens[i];
    if (!code) continue;
    const status = code[0];
    if (status === 'R' || status === 'C') {
      const oldPath = (tokens[i + 1] || '').replace(/\\/g, '/');
      const newPath = (tokens[i + 2] || '').replace(/\\/g, '/');
      i += 2;
      files.push({ status, rawStatus: code, oldPath, path: newPath });
    } else {
      const p = (tokens[i + 1] || '').replace(/\\/g, '/');
      i += 1;
      files.push({ status, rawStatus: code, path: p });
    }
  }
  return files;
}

/**
 * 从 unified / git diff patch 中提取受影响的文件路径（用于 applyPatch 前所有权强校验）。
 */
export function extractPathsFromPatch(patchInput) {
  const text = Buffer.isBuffer(patchInput) ? patchInput.toString('utf8') : String(patchInput || '');
  const paths = new Set();
  const lines = text.split(/\r?\n/);

  const unquote = (raw) => {
    let s = raw.trim();
    if (s.startsWith('"') && s.endsWith('"')) {
      s = s.slice(1, -1).replace(/\\"/g, '"').replace(/\\\\/g, '\\');
    }
    return s;
  };

  for (const line of lines) {
    if (line.startsWith('diff --git ')) {
      const m = line.match(/^diff --git (?:"a\/(.+?)"|a\/(.+?)) (?:"b\/(.+?)"|b\/(.+?))$/);
      if (m) {
        const a = (m[1] || m[2] || '').replace(/\\/g, '/');
        const b = (m[3] || m[4] || '').replace(/\\/g, '/');
        if (a) paths.add(a);
        if (b) paths.add(b);
      }
      continue;
    }
    if (line.startsWith('rename from ')) {
      paths.add(unquote(line.slice('rename from '.length)).replace(/\\/g, '/'));
      continue;
    }
    if (line.startsWith('rename to ')) {
      paths.add(unquote(line.slice('rename to '.length)).replace(/\\/g, '/'));
      continue;
    }
    if (line.startsWith('--- a/')) {
      paths.add(unquote(line.slice('--- a/'.length)).replace(/\\/g, '/'));
      continue;
    }
    if (line.startsWith('+++ b/')) {
      paths.add(unquote(line.slice('+++ b/'.length)).replace(/\\/g, '/'));
    }
  }
  return [...paths];
}

/**
 * 解析 git worktree list --porcelain -z 的输出。
 */
export function parseWorktreeListPorcelainZ(rawText) {
  const tokens = String(rawText || '').split('\0');
  const list = [];
  let cur = null;

  for (const tok of tokens) {
    if (!tok) {
      if (cur && cur.path) list.push(cur);
      cur = null;
      continue;
    }
    if (!cur) cur = { path: null, head: null, branch: null, detached: false, bare: false, locked: false, lockedReason: null, prunable: false, prunableReason: null };
    if (tok.startsWith('worktree ')) cur.path = path.resolve(tok.slice('worktree '.length));
    else if (tok.startsWith('HEAD ')) cur.head = tok.slice('HEAD '.length).trim();
    else if (tok.startsWith('branch ')) cur.branch = tok.slice('branch '.length).trim();
    else if (tok === 'detached') cur.detached = true;
    else if (tok === 'bare') cur.bare = true;
    else if (tok === 'locked' || tok.startsWith('locked ')) {
      cur.locked = true;
      cur.lockedReason = tok.length > 7 ? tok.slice(7).trim() : null;
    } else if (tok === 'prunable' || tok.startsWith('prunable ')) {
      cur.prunable = true;
      cur.prunableReason = tok.length > 9 ? tok.slice(9).trim() : null;
    }
  }
  if (cur && cur.path) list.push(cur);
  return list;
}

function parseGitVersion(text) {
  const m = String(text || '').match(/(\d+)\.(\d+)\.(\d+)/);
  if (!m) return { major: 0, minor: 0, patch: 0, raw: String(text || '').trim() };
  return { major: Number(m[1]), minor: Number(m[2]), patch: Number(m[3]), raw: String(text || '').trim() };
}

export class GitService {
  constructor(opts = {}) {
    this._gitBin = resolveGitBin(opts.gitBin || null);
    this._timeoutMs = opts.timeoutMs || DEFAULT_TIMEOUT_MS;
    this._capabilities = null;
  }

  get gitBin() {
    return this._gitBin;
  }

  /**
   * 底层安全执行入口（纯参数数组、shell:false、windowsHide:true）。
   */
  async exec(cwd, args, opts = {}) {
    return runGitRaw(this._gitBin, cwd, args, { timeoutMs: this._timeoutMs, ...opts });
  }

  async _execOrThrow(cwd, args, opts = {}) {
    const res = await this.exec(cwd, args, opts);
    if (!res.ok) {
      throw new GitServiceError(
        res.code || 'GIT_COMMAND_FAILED',
        `git ${args[0] || ''} failed: ${(res.stderr || res.stdout || '').trim() || `exit ${res.exitCode}`}`,
        { exitCode: res.exitCode, stderr: res.stderr, stdout: res.stdout, args },
      );
    }
    return res;
  }

  /**
   * 探测 Git 版本与可选特性（如 merge-tree --write-tree，要求 Git >= 2.38）。
   */
  async detectCapabilities(cwd = process.cwd()) {
    if (this._capabilities) return { ...this._capabilities };
    const verRes = await this.exec(cwd, ['--version'], { noQuotePathOverride: true });
    if (!verRes.ok) {
      throw new GitServiceError('GIT_UNAVAILABLE', `git binary not available: ${verRes.stderr}`);
    }
    const ver = parseGitVersion(verRes.stdout);
    const supportsMergeTreeWriteTree = ver.major > 2 || (ver.major === 2 && ver.minor >= 38);
    this._capabilities = {
      gitBin: this._gitBin,
      version: ver,
      supportsMergeTreeWriteTree,
      supportsPorcelainV2: ver.major > 2 || (ver.major === 2 && ver.minor >= 11),
    };
    return { ...this._capabilities };
  }

  /**
   * 仓库识别：解析 toplevel、git-dir、git-common-dir、HEAD 与稳定 repoId。
   */
  async inspect(cwd) {
    const absCwd = path.resolve(cwd);
    const [res, headRes, branchRes] = await Promise.all([
      this._execOrThrow(absCwd, [
        'rev-parse',
        '--show-toplevel',
        '--git-dir',
        '--git-common-dir',
        '--is-inside-work-tree',
      ]),
      this.exec(absCwd, ['rev-parse', '--verify', 'HEAD']),
      this.exec(absCwd, ['symbolic-ref', '--quiet', '--short', 'HEAD']),
    ]);
    const lines = res.stdout.trim().split(/\r?\n/);
    const topLevel = path.resolve(lines[0] || absCwd);
    const rawGitDir = lines[1] || '.git';
    const rawCommonDir = lines[2] || rawGitDir;
    const isInsideWorkTree = (lines[3] || '').trim() === 'true';

    const gitDir = path.isAbsolute(rawGitDir) ? path.resolve(rawGitDir) : path.resolve(absCwd, rawGitDir);
    const gitCommonDir = path.isAbsolute(rawCommonDir) ? path.resolve(rawCommonDir) : path.resolve(absCwd, rawCommonDir);
    const realCommon = fs.existsSync(gitCommonDir) ? fs.realpathSync(gitCommonDir) : gitCommonDir;
    const canonicalKey = process.platform === 'win32' ? realCommon.toLowerCase() : realCommon;
    const repoId = `repo_${crypto.createHash('sha256').update(canonicalKey, 'utf8').digest('hex').slice(0, 16)}`;

    const headSha = headRes.ok ? headRes.stdout.trim() : null;
    const branch = branchRes.ok ? branchRes.stdout.trim() : null;

    return {
      repoId,
      topLevel,
      gitDir,
      gitCommonDir: realCommon,
      isInsideWorkTree,
      headSha,
      branch,
      detached: headSha !== null && branch === null,
    };
  }

  /**
   * 安全解析引用（防止以 `-` 开头造成参数注入）。
   */
  async revParse(cwd, ref = 'HEAD', opts = {}) {
    const safeRef = assertSafeRefName(ref, 'ref');
    const args = ['rev-parse'];
    if (opts.verify !== false) args.push('--verify');
    if (opts.short) args.push('--short');
    args.push(safeRef);
    const res = await this._execOrThrow(cwd, args);
    return res.stdout.trim();
  }

  /**
   * 机器可读工作区状态（status --porcelain=v2 -z --untracked-files=all --branch）。
   */
  async status(cwd) {
    const res = await this._execOrThrow(cwd, [
      'status',
      '--porcelain=v2',
      '-z',
      '--untracked-files=all',
      '--branch',
    ]);
    return parsePorcelainV2Z(res.stdout);
  }

  /**
   * 检查工作区是否干净。
   */
  async checkClean(cwd, opts = {}) {
    const st = await this.status(cwd);
    const allowUntracked = opts.allowUntracked === true;
    const dirtyFiles = [
      ...st.staged,
      ...st.unstaged,
      ...st.unmerged,
      ...(allowUntracked ? [] : st.untracked),
    ];
    const uniqueDirty = [...new Set(dirtyFiles)];
    return {
      clean: uniqueDirty.length === 0,
      dirtyFiles: uniqueDirty,
      staged: st.staged,
      unstaged: st.unstaged,
      untracked: st.untracked,
      unmerged: st.unmerged,
      branch: st.branch,
    };
  }

  /**
   * 生成差异（diff --binary --full-index 与 diff --name-status -z）。
   */
  async diff(cwd, opts = {}) {
    const baseArgs = ['diff'];
    const nameArgs = ['diff'];

    if (opts.cached) {
      baseArgs.push('--cached');
      nameArgs.push('--cached');
    }
    if (opts.binary !== false) {
      baseArgs.push('--binary', '--full-index');
    }
    nameArgs.push('--name-status', '-z');

    if (opts.base) {
      const safeBase = assertSafeRefName(opts.base, 'base ref');
      baseArgs.push(safeBase);
      nameArgs.push(safeBase);
      if (opts.target) {
        const safeTarget = assertSafeRefName(opts.target, 'target ref');
        baseArgs.push(safeTarget);
        nameArgs.push(safeTarget);
      }
    }

    if (Array.isArray(opts.paths) && opts.paths.length > 0) {
      baseArgs.push('--', ...opts.paths);
      nameArgs.push('--', ...opts.paths);
    }

    const [patchRes, nameRes] = await Promise.all([
      this._execOrThrow(cwd, baseArgs, { binary: true, env: opts.env }),
      this._execOrThrow(cwd, nameArgs, { env: opts.env }),
    ]);

    const files = parseNameStatusZ(nameRes.stdout);
    return {
      patchBuffer: patchRes.stdoutBuf,
      patchText: patchRes.stdoutBuf.toString('utf8'),
      files,
      changedPaths: [...new Set(files.flatMap((f) => (f.oldPath ? [f.oldPath, f.path] : [f.path])))],
    };
  }

  /**
   * 生成候选提交快照指纹（write-tree）与完整 patch。
   * 关键保证：使用独立临时索引 GIT_INDEX_FILE 纳入未跟踪文件，绝不改写用户真实暂存区！
   */
  async snapshot(cwd, opts = {}) {
    const mode = opts.mode || 'worktree'; // 'worktree' | 'staged' | 'tracked'
    const baseRef = opts.baseRef ? assertSafeRefName(opts.baseRef, 'baseRef') : null;
    const info = await this.inspect(cwd);
    const effectiveBase = baseRef || info.headSha || EMPTY_TREE_SHA;

    if (mode === 'staged') {
      const treeRes = await this._execOrThrow(cwd, ['write-tree']);
      const treeSha = treeRes.stdout.trim();
      const diffRes = await this.diff(cwd, { cached: true, base: effectiveBase });
      const snapshotId = crypto
        .createHash('sha256')
        .update(`${info.repoId}\0${effectiveBase}\0${treeSha}\0staged`)
        .digest('hex');
      return {
        snapshotId,
        mode,
        repoId: info.repoId,
        headSha: info.headSha,
        baseRef: effectiveBase,
        treeSha,
        files: diffRes.files,
        changedPaths: diffRes.changedPaths,
        patchBuffer: diffRes.patchBuffer,
        patchText: diffRes.patchText,
      };
    }

    // 独立临时索引路径（放在 os.tmpdir，避免污染仓库）
    const tmpIndex = path.join(
      os.tmpdir(),
      `agentsoul-git-idx-${process.pid}-${Date.now()}-${crypto.randomBytes(6).toString('hex')}`,
    );
    const realIndex = path.join(info.gitDir, 'index');
    const env = { GIT_INDEX_FILE: tmpIndex };

    try {
      if (fs.existsSync(realIndex)) {
        fs.copyFileSync(realIndex, tmpIndex);
      } else if (info.headSha) {
        await this._execOrThrow(cwd, ['read-tree', info.headSha], { env });
      }

      if (mode === 'tracked') {
        await this._execOrThrow(cwd, ['add', '-u'], { env });
      } else {
        await this._execOrThrow(cwd, ['add', '-A'], { env });
      }

      const treeRes = await this._execOrThrow(cwd, ['write-tree'], { env });
      const treeSha = treeRes.stdout.trim();
      const diffRes = await this.diff(cwd, { cached: true, base: effectiveBase, env });
      const snapshotId = crypto
        .createHash('sha256')
        .update(`${info.repoId}\0${effectiveBase}\0${treeSha}\0${mode}`)
        .digest('hex');

      return {
        snapshotId,
        mode,
        repoId: info.repoId,
        headSha: info.headSha,
        baseRef: effectiveBase,
        treeSha,
        files: diffRes.files,
        changedPaths: diffRes.changedPaths,
        patchBuffer: diffRes.patchBuffer,
        patchText: diffRes.patchText,
      };
    } finally {
      for (const f of [tmpIndex, `${tmpIndex}.lock`]) {
        try { if (fs.existsSync(f)) fs.unlinkSync(f); } catch { /* ignore */ }
      }
    }
  }

  /**
   * 生成二进制 patch Buffer（默认包含工作区全部变更与未跟踪文件，不污染真实暂存区）。
   */
  async patch(cwd, opts = {}) {
    if (opts.base && opts.target) {
      const d = await this.diff(cwd, { base: opts.base, target: opts.target, binary: true, paths: opts.paths });
      return {
        patchBuffer: d.patchBuffer,
        patchText: d.patchText,
        files: d.files,
        changedPaths: d.changedPaths,
      };
    }
    const mode = opts.cached ? 'staged' : (opts.includeUntracked === false ? 'tracked' : 'worktree');
    const snap = await this.snapshot(cwd, { mode, baseRef: opts.base || null });
    return {
      snapshotId: snap.snapshotId,
      treeSha: snap.treeSha,
      patchBuffer: snap.patchBuffer,
      patchText: snap.patchText,
      files: snap.files,
      changedPaths: snap.changedPaths,
    };
  }

  /**
   * 预检 patch 能否干净应用（通过 stdin 传输二进制 Buffer，不修改工作区）。
   */
  async checkPatch(cwd, patchInput, opts = {}) {
    const patchBuf = Buffer.isBuffer(patchInput) ? patchInput : Buffer.from(String(patchInput || ''), 'utf8');
    if (patchBuf.length === 0) {
      return { ok: true, empty: true, stderr: '', affectedPaths: [] };
    }
    const args = ['apply', '--check'];
    if (opts.cached) args.push('--cached');
    else if (opts.index !== false) args.push('--index');
    if (opts.threeWay) args.push('--3way');
    args.push('-');

    const res = await this.exec(cwd, args, { input: patchBuf });
    return {
      ok: res.ok,
      empty: false,
      exitCode: res.exitCode,
      stderr: res.stderr,
      affectedPaths: extractPathsFromPatch(patchBuf),
    };
  }

  /**
   * 受控应用 patch（支持 expectedTree / expectedHead 防漂移、ownership 写前强校验与预检）。
   */
  async applyPatch(cwd, patchInput, opts = {}) {
    const patchBuf = Buffer.isBuffer(patchInput) ? patchInput : Buffer.from(String(patchInput || ''), 'utf8');
    const affectedPaths = extractPathsFromPatch(patchBuf);

    // 1. 若绑定了所有权服务，先在应用前逐文件执行强校验（零越权写入）
    if (opts.ownership && opts.ownerId && affectedPaths.length > 0) {
      opts.ownership.assertCanWrite(opts.ownerId, affectedPaths, {
        repoId: opts.repoId || null,
        workspaceId: opts.workspaceId || null,
        workspaceRoot: cwd,
        leaseEpoch: opts.leaseEpoch,
        leaseId: opts.leaseId,
      });
    }

    // 2. 校验预期 HEAD / 树指纹（防 TOCTOU）
    if (opts.expectedHead) {
      const curHead = await this.revParse(cwd, 'HEAD');
      if (curHead !== opts.expectedHead) {
        throw new GitServiceError(
          'EXPECTED_HEAD_MISMATCH',
          `expected HEAD ${opts.expectedHead}, actual ${curHead}`,
          { expectedHead: opts.expectedHead, actualHead: curHead },
        );
      }
    }
    if (opts.expectedTree) {
      const curSnap = await this.snapshot(cwd, { mode: opts.treeMode || 'worktree' });
      if (curSnap.treeSha !== opts.expectedTree) {
        throw new GitServiceError(
          'EXPECTED_TREE_MISMATCH',
          `expected tree ${opts.expectedTree}, actual ${curSnap.treeSha}`,
          { expectedTree: opts.expectedTree, actualTree: curSnap.treeSha },
        );
      }
    }

    if (patchBuf.length === 0) {
      return { ok: true, applied: false, empty: true, affectedPaths: [] };
    }

    // 3. 除非明确 threeWay 模式，否则先执行 --check 预检，不通过绝不修改工作区
    if (!opts.threeWay) {
      const check = await this.checkPatch(cwd, patchBuf, { cached: opts.cached, index: opts.index });
      if (!check.ok) {
        return {
          ok: false,
          code: 'PATCH_CHECK_FAILED',
          applied: false,
          stderr: check.stderr,
          affectedPaths,
        };
      }
    }

    const args = ['apply'];
    if (opts.cached) args.push('--cached');
    else if (opts.index !== false) args.push('--index');
    if (opts.threeWay) args.push('--3way');
    args.push('-');

    const res = await this.exec(cwd, args, { input: patchBuf });
    if (!res.ok) {
      return {
        ok: false,
        code: opts.threeWay ? 'PATCH_CONFLICT' : 'PATCH_APPLY_FAILED',
        applied: false,
        exitCode: res.exitCode,
        stderr: res.stderr,
        affectedPaths,
      };
    }

    return {
      ok: true,
      applied: true,
      affectedPaths,
      stderr: res.stderr,
    };
  }

  /**
   * 受控提交（支持 expectedTree 校验，通过 stdin 传递提交信息防止命令注入）。
   */
  async commit(cwd, opts = {}) {
    const message = String(opts.message || '').trim();
    if (!message) {
      throw new GitServiceError('EMPTY_COMMIT_MESSAGE', 'commit message must be non-empty');
    }

    if (opts.expectedTree) {
      const treeRes = await this._execOrThrow(cwd, ['write-tree']);
      const stagedTree = treeRes.stdout.trim();
      if (stagedTree !== opts.expectedTree) {
        throw new GitServiceError(
          'EXPECTED_TREE_MISMATCH',
          `staged tree ${stagedTree} does not match approved tree ${opts.expectedTree}`,
          { expectedTree: opts.expectedTree, actualTree: stagedTree },
        );
      }
    }

    const args = ['commit', '-F', '-'];
    if (opts.allowEmpty) args.push('--allow-empty');
    if (opts.noVerify) args.push('--no-verify');

    const env = {};
    if (opts.authorName) {
      env.GIT_AUTHOR_NAME = opts.authorName;
      env.GIT_COMMITTER_NAME = opts.committerName || opts.authorName;
    }
    if (opts.authorEmail) {
      env.GIT_AUTHOR_EMAIL = opts.authorEmail;
      env.GIT_COMMITTER_EMAIL = opts.committerEmail || opts.authorEmail;
    }

    await this._execOrThrow(cwd, args, { input: message + '\n', env: Object.keys(env).length ? env : undefined });
    const sha = await this.revParse(cwd, 'HEAD');
    const treeRes = await this._execOrThrow(cwd, ['rev-parse', '--verify', 'HEAD^{tree}']);
    const treeSha = treeRes.stdout.trim();
    return { ok: true, sha, treeSha, message };
  }

  /**
   * 列出仓库所有 Worktree（worktree list --porcelain -z）。
   */
  async listWorktrees(cwd) {
    const res = await this._execOrThrow(cwd, ['worktree', 'list', '--porcelain', '-z']);
    return parseWorktreeListPorcelainZ(res.stdout);
  }

  /**
   * 无工作区合并预检（Git >= 2.38 支持 merge-tree --write-tree；低版本明确降级）。
   */
  async mergeTreeCheck(cwd, baseRef, branchRef) {
    const caps = await this.detectCapabilities(cwd);
    if (!caps.supportsMergeTreeWriteTree) {
      return { ok: false, unsupported: true, clean: false, treeSha: null, conflicts: [] };
    }
    const safeBase = assertSafeRefName(baseRef, 'baseRef');
    const safeBranch = assertSafeRefName(branchRef, 'branchRef');
    const res = await this.exec(cwd, ['merge-tree', '--write-tree', '-z', safeBase, safeBranch]);
    const parts = res.stdout.split('\0').filter(Boolean);
    const treeSha = parts[0] && /^[0-9a-f]{40,64}$/i.test(parts[0]) ? parts[0] : null;
    if (res.ok) {
      return { ok: true, unsupported: false, clean: true, treeSha, conflicts: [] };
    }
    const conflicts = parts.slice(1).filter((p) => !p.startsWith('CONFLICT') && !p.includes('\n'));
    return {
      ok: true,
      unsupported: false,
      clean: false,
      treeSha,
      conflicts,
      detail: res.stdout || res.stderr,
    };
  }
}

export function createGitService(opts = {}) {
  return new GitService(opts);
}
