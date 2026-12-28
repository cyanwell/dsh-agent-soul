// src/harness/heavy-dev-tools.mjs
// AgentSoul v4.3.2 重型开发工作区与工程原语（Heavy-Dev Workspace & Engineering Primitives）
//
// 提供对齐 Codex / Antigravity / DSH 重载开发体验的四根核心支柱：
//   1. 工作区安全探测与校验（inspectWorkspace / validateWorkspacePath / readGitOverviewSync）：
//      自动发现真实 Git 根目录（含 Windows 缺 PATH 兜底寻址 git.exe）、分支、脏文件统计、最近提交与项目测试脚本；
//   2. 内置安全测试门（runTestGate / harness_run_test_gate）：
//      零 shell 拼接白名单执行器（node --test / npm test / cargo test / pytest / go test），带超时强杀与结构化 PASS/FAIL 解析；
//   3. 安全 Git 本地检查点与回滚助手（runGitCheckpoint / harness_git_checkpoint）：
//      支持只读 status/diff/list、无副作用本地检查点 create（不改动工作区、不污染暂存区），以及显式 confirm=true 的安全回滚（回滚前自动留备份，绝不 force-push）；
//   4. 核心重启就绪度与排空自检（checkCoreRestartReadiness / harness_core_readiness）：
//      聚合活跃回合排空状态、插件健康度、peer-watchdog（dualcore_heal_now）看护可用性与工作区基线。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawn, execFileSync } from 'node:child_process';
import { resolveGitBin, createGitService, parsePorcelainV2Z } from './git-service.mjs';
import { readonlyEnabled, rejection } from '../security/write-manifest.mjs';
import { decodeOutput } from '../util/decode.mjs';

export const HEAVY_DEV_TOOL_NAMES = Object.freeze([
  'harness_run_test_gate',
  'harness_git_checkpoint',
  'harness_core_readiness',
]);

const DEFAULT_TEST_TIMEOUT_MS = 120_000;
const MAX_TEST_TIMEOUT_MS = 600_000;
const DEFAULT_OUTPUT_TAIL_CHARS = 6000;
const MAX_OUTPUT_TAIL_CHARS = 32_000;
const MAX_CAPTURE_BYTES = 2 * 1024 * 1024;
const CHECKPOINT_REF_PREFIX = 'refs/agentsoul/checkpoints/';

const ALLOWED_TEST_BINARIES = new Set([
  'node',
  'npm',
  'pnpm',
  'yarn',
  'cargo',
  'pytest',
  'python',
  'python3',
  'go',
]);

const SHELL_METACHAR_RE = /[;&|`$<>!%^()\r\n]/;
const SAFE_SCRIPT_NAME_RE = /^[A-Za-z0-9:._-]{1,64}$/;
const NODE_FORBIDDEN_LONG_FLAGS = new Set([
  '--eval',
  '--print',
  '--require',
  '--import',
  '--loader',
  '--experimental-loader',
  '--check',
  '--inspect',
  '--inspect-brk',
  '--inspect-wait',
  '--env-file',
  '--env-file-if-exists',
  '--run',
]);
const NODE_FORBIDDEN_SHORT_CHARS = /[eprci]/;
const NPM_FORBIDDEN_FLAGS = new Set([
  '--scripts-prepend-node-path',
  '--script-shell',
  '--shell',
  '--node-options',
  '--prefix',
  '--userconfig',
  '--globalconfig',
  '--registry',
  '--before',
  '--eval',
]);
const PYTEST_FORBIDDEN_FLAGS = new Set([
  '-o',
  '--override-ini',
  '-c',
  '--rootdir',
  '--confcutdir',
  '-p',
]);
const GO_FORBIDDEN_FLAGS = new Set([
  '-exec',
  '--exec',
  '-toolexec',
  '--toolexec',
]);
const CARGO_FORBIDDEN_FLAGS = new Set([
  '--config',
]);
const SAFE_CHECKPOINT_REF_RE = /^(?:stash@\{\d+\}|refs\/agentsoul\/checkpoints\/[A-Za-z0-9._/-]{1,80}|[0-9a-f]{7,40})$/i;
const SENSITIVE_DIR_SEGMENTS = new Set(['.ssh', '.gnupg', '.aws', '.kube']);

function normForCmp(p) {
  const r = path.resolve(p);
  return process.platform === 'win32' ? r.toLowerCase() : r;
}

function isWithinOrEqual(targetPath, rootPath) {
  const rel = path.relative(normForCmp(rootPath), normForCmp(targetPath));
  if (!rel) return true;
  return !rel.startsWith('..') && !path.isAbsolute(rel);
}

function tryRealpath(p) {
  try { return fs.realpathSync(p); } catch { return path.resolve(p); }
}

/**
 * 校验并规范化工作区路径：确保目录存在、非敏感系统密钥目录，且满足可选根目录白名单。
 */
export function validateWorkspacePath(dirPath, { allowedRoots = null, fallbackDir = null } = {}) {
  const raw = dirPath != null && String(dirPath).trim()
    ? String(dirPath).trim()
    : (fallbackDir ? String(fallbackDir).trim() : process.cwd());
  if (!raw || raw.includes('\0')) {
    return { ok: false, code: 'INVALID_PATH', error: '工作区路径不能为空或包含非法空字符' };
  }
  const abs = path.resolve(raw);
  const segs = abs.split(/[\\/]+/).filter(Boolean).map((s) => s.toLowerCase());
  for (const seg of segs) {
    if (SENSITIVE_DIR_SEGMENTS.has(seg)) {
      return { ok: false, code: 'SENSITIVE_WORKSPACE', error: `禁止将敏感密钥目录设为工作区: ${seg}` };
    }
  }
  let st;
  try {
    st = fs.statSync(abs);
  } catch {
    return { ok: false, code: 'NOT_FOUND', error: `工作区目录不存在: ${abs}` };
  }
  if (!st.isDirectory()) {
    return { ok: false, code: 'NOT_DIRECTORY', error: `工作区路径必须是目录: ${abs}` };
  }
  const real = tryRealpath(abs);
  if (Array.isArray(allowedRoots) && allowedRoots.length > 0) {
    const allowed = allowedRoots.some((r) => isWithinOrEqual(real, tryRealpath(r)));
    if (!allowed) {
      return { ok: false, code: 'OUTSIDE_ALLOWED_ROOTS', error: '工作区路径超出允许根目录边界' };
    }
  }
  return { ok: true, path: abs, realPath: real };
}

/** 静态向上查找 .git 目录或 .git 指针文件并解析 HEAD（零子进程兜底，兼容单测伪 .git 夹具） */
function readStaticGitFallback(startAbs) {
  let cur = path.resolve(startAbs);
  for (let depth = 0; depth < 16; depth++) {
    const dotGit = path.join(cur, '.git');
    if (fs.existsSync(dotGit)) {
      let gitDir = dotGit;
      try {
        const st = fs.statSync(dotGit);
        if (st.isFile()) {
          const txt = fs.readFileSync(dotGit, 'utf8').trim();
          const m = /^gitdir:\s*(.+)$/i.exec(txt);
          if (m && m[1]) gitDir = path.resolve(cur, m[1].trim());
        }
      } catch {
        return {
          isGitRepo: true,
          gitRoot: cur,
          branch: null,
          head: null,
          dirty: false,
          dirtyCount: 0,
          stagedCount: 0,
          unstagedCount: 0,
          untrackedCount: 0,
          recentCommits: [],
          gitBin: null,
          source: 'static-head',
        };
      }
      try {
        const headRaw = fs.readFileSync(path.join(gitDir, 'HEAD'), 'utf8').trim();
        if (headRaw.startsWith('ref:')) {
          const ref = headRaw.slice(4).trim();
          const branch = ref.replace(/^refs\/heads\//, '');
          return {
            isGitRepo: true,
            gitRoot: cur,
            branch,
            head: ref,
            dirty: false,
            dirtyCount: 0,
            stagedCount: 0,
            unstagedCount: 0,
            untrackedCount: 0,
            recentCommits: [],
            gitBin: null,
            source: 'static-head',
          };
        }
        return {
          isGitRepo: true,
          gitRoot: cur,
          branch: null,
          head: headRaw.slice(0, 12),
          dirty: false,
          dirtyCount: 0,
          stagedCount: 0,
          unstagedCount: 0,
          untrackedCount: 0,
          recentCommits: [],
          gitBin: null,
          source: 'static-head',
        };
      } catch {
        return {
          isGitRepo: true,
          gitRoot: cur,
          branch: null,
          head: null,
          dirty: false,
          dirtyCount: 0,
          stagedCount: 0,
          unstagedCount: 0,
          untrackedCount: 0,
          recentCommits: [],
          gitBin: null,
          source: 'static-head',
        };
      }
    }
    const parent = path.dirname(cur);
    if (parent === cur) break;
    cur = parent;
  }
  return {
    isGitRepo: false,
    gitRoot: null,
    branch: null,
    head: null,
    dirty: false,
    dirtyCount: 0,
    stagedCount: 0,
    unstagedCount: 0,
    untrackedCount: 0,
    recentCommits: [],
    gitBin: null,
    source: 'none',
  };
}

function runGitSyncQuiet(gitBin, cwd, args, timeoutMs = 3000) {
  try {
    const out = execFileSync(gitBin, ['--no-optional-locks', '-c', 'core.quotepath=false', ...args], {
      cwd,
      encoding: 'buffer',
      timeout: timeoutMs,
      maxBuffer: 4 * 1024 * 1024,
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    return { ok: true, stdout: decodeOutput(out) };
  } catch {
    return { ok: false, stdout: '' };
  }
}

/**
 * 同步探测工作区 Git 概览（供 workspace_status 与 inspectWorkspace 共用）：
 * 优先调用真实 git.exe（含 Windows 缺 PATH 寻址兜底），获取真实 gitRoot、分支、脏文件计数与最近提交；
 * 若目录为伪 .git/HEAD 夹具或本机无 git，则无缝回退静态 .git/HEAD 解析。
 */
export function readGitOverviewSync(dirAbs, { recentLimit = 5, gitBin: overrideBin = null } = {}) {
  const abs = path.resolve(dirAbs);
  const gitBin = resolveGitBin(overrideBin);
  const topRes = runGitSyncQuiet(gitBin, abs, ['rev-parse', '--show-toplevel']);
  if (!topRes.ok || !topRes.stdout.trim()) {
    const fallback=readStaticGitFallback(abs);
    return fallback.isGitRepo?{...fallback,statusAvailable:false,dirty:null,dirtyCount:null,
      stagedCount:null,unstagedCount:null,untrackedCount:null}:fallback;
  }

  const gitRoot = path.resolve(topRes.stdout.trim());
  const statusRes = runGitSyncQuiet(gitBin, gitRoot, ['status', '--porcelain=v2', '-z', '--branch', '--untracked-files=normal']);
  const parsed = statusRes.ok ? parsePorcelainV2Z(statusRes.stdout) : null;

  let branch = parsed && parsed.branch && parsed.branch.head && parsed.branch.head !== '(detached)'
    ? parsed.branch.head
    : null;
  let head = parsed && parsed.branch && parsed.branch.oid && parsed.branch.oid !== '(initial)'
    ? parsed.branch.oid.slice(0, 12)
    : null;

  if (!branch && !head) {
    const fallback = readStaticGitFallback(gitRoot);
    branch = fallback.branch;
    head = fallback.head;
  }

  const stagedCount = parsed ? parsed.staged.length : 0;
  const unstagedCount = parsed ? parsed.unstaged.length : 0;
  const untrackedCount = parsed ? parsed.untracked.length : 0;
  const dirtyPaths = new Set([
    ...(parsed ? parsed.staged : []),
    ...(parsed ? parsed.unstaged : []),
    ...(parsed ? parsed.untracked : []),
    ...(parsed ? parsed.unmerged : []),
  ]);
  const dirtyCount = dirtyPaths.size;

  const recentCommits = [];
  const cap = Math.max(0, Math.min(Number(recentLimit) || 5, 20));
  if (cap > 0) {
    const logRes = runGitSyncQuiet(gitBin, gitRoot, [
      'log',
      `-${cap}`,
      '--pretty=format:%H%x1f%h%x1f%cI%x1f%s',
    ]);
    if (logRes.ok && logRes.stdout.trim()) {
      for (const line of logRes.stdout.split(/\r?\n/)) {
        if (!line.trim()) continue;
        const [hash, shortHash, date, subject] = line.split('\x1f');
        if (hash) {
          recentCommits.push({
            hash: hash.trim(),
            shortHash: (shortHash || hash.slice(0, 8)).trim(),
            date: (date || '').trim(),
            subject: (subject || '').trim().slice(0, 160),
          });
        }
      }
    }
  }

  return {
    isGitRepo: true,
    gitRoot,
    branch,
    head,
    // A timeout, unreadable index or missing git binary is not clean evidence.
    statusAvailable:Boolean(parsed),
    dirty: parsed ? dirtyCount > 0 : null,
    dirtyCount:parsed?dirtyCount:null,
    stagedCount:parsed?stagedCount:null,
    unstagedCount:parsed?unstagedCount:null,
    untrackedCount:parsed?untrackedCount:null,
    ahead: parsed && parsed.branch ? parsed.branch.ahead : 0,
    behind: parsed && parsed.branch ? parsed.branch.behind : 0,
    recentCommits,
    gitBin,
    source: 'git-cli',
  };
}

/** 探测项目生态、package.json / Cargo.toml / pytest / go.mod 及测试脚本 */
export function detectProjectProfile(dirAbs) {
  const abs = path.resolve(dirAbs);
  const ecosystems = [];
  const testScripts = [];
  let packageInfo = null;
  let hasTestDir = false;
  let testFileCount = 0;

  const testDirPath = path.join(abs, 'test');
  const testsDirPath = path.join(abs, 'tests');
  const activeTestDir = fs.existsSync(testDirPath) ? testDirPath : (fs.existsSync(testsDirPath) ? testsDirPath : null);
  if (activeTestDir) {
    try {
      if (fs.statSync(activeTestDir).isDirectory()) {
        hasTestDir = true;
        const ents = fs.readdirSync(activeTestDir, { withFileTypes: true });
        for (const e of ents) {
          if (e.isFile() && /\.(?:test|spec)\.(?:mjs|cjs|js|ts|tsx|py|rs)$/i.test(e.name)) {
            testFileCount++;
          } else if (e.isFile() && /^test_.*\.py$/i.test(e.name)) {
            testFileCount++;
          }
        }
      }
    } catch {}
  }

  const pkgPath = path.join(abs, 'package.json');
  if (fs.existsSync(pkgPath)) {
    ecosystems.push('node');
    try {
      const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8').replace(/^\uFEFF/, ''));
      const scripts = pkg && pkg.scripts && typeof pkg.scripts === 'object' ? pkg.scripts : {};
      packageInfo = {
        name: pkg.name ? String(pkg.name) : null,
        version: pkg.version ? String(pkg.version) : null,
        type: pkg.type ? String(pkg.type) : null,
        scripts: Object.keys(scripts).slice(0, 32),
      };
      for (const [k, v] of Object.entries(scripts)) {
        if (/test|check|lint|verify|gate|spec/i.test(k)) {
          testScripts.push({ runner: 'npm', name: k, command: String(v).slice(0, 200) });
        }
      }
    } catch {}
  }

  const cargoPath = path.join(abs, 'Cargo.toml');
  if (fs.existsSync(cargoPath)) {
    ecosystems.push('rust');
    testScripts.push({ runner: 'cargo', name: 'cargo-test', command: 'cargo test' });
  }

  const hasPytest = fs.existsSync(path.join(abs, 'pytest.ini'))
    || fs.existsSync(path.join(abs, 'pyproject.toml'))
    || fs.existsSync(path.join(abs, 'setup.py'));
  if (hasPytest) {
    ecosystems.push('python');
    testScripts.push({ runner: 'pytest', name: 'pytest', command: 'pytest' });
  }

  if (fs.existsSync(path.join(abs, 'go.mod'))) {
    ecosystems.push('go');
    testScripts.push({ runner: 'go', name: 'go-test', command: 'go test ./...' });
  }

  let recommendedTestPreset = null;
  let recommendedTestCommand = null;
  if (ecosystems.includes('node')) {
    const pkgTest = testScripts.find((s) => s.runner === 'npm' && s.name === 'test');
    if (hasTestDir && testFileCount > 0) {
      recommendedTestPreset = 'node-test';
      recommendedTestCommand = 'node --test';
    } else if (pkgTest) {
      recommendedTestPreset = 'npm-test';
      recommendedTestCommand = 'npm test';
    }
  } else if (ecosystems.includes('rust')) {
    recommendedTestPreset = 'cargo-test';
    recommendedTestCommand = 'cargo test';
  } else if (ecosystems.includes('python')) {
    recommendedTestPreset = 'pytest';
    recommendedTestCommand = 'pytest';
  } else if (ecosystems.includes('go')) {
    recommendedTestPreset = 'go-test';
    recommendedTestCommand = 'go test ./...';
  }

  return {
    ecosystems,
    package: packageInfo,
    hasTestDir,
    testFileCount,
    testScripts,
    recommendedTestPreset,
    recommendedTestCommand,
  };
}

/** 完整工作区检查器（路径校验 + Git 真实状态 + 项目生态与测试门检测） */
export function inspectWorkspace(dirPath, { allowedRoots = null, recentLimit = 5 } = {}) {
  const check = validateWorkspacePath(dirPath, { allowedRoots });
  if (!check.ok) return check;
  const git = readGitOverviewSync(check.path, { recentLimit });
  const project = detectProjectProfile(check.path);
  return {
    ok: true,
    workspace: check.path,
    realPath: check.realPath,
    git,
    project,
    heavyDevReady: {
      hasGitBaseline: Boolean(git.isGitRepo),
      hasTestGate: Boolean(project.recommendedTestPreset || project.testScripts.length > 0),
      canCheckpoint: Boolean(git.isGitRepo && git.source==='git-cli' && git.statusAvailable!==false),
    },
  };
}

function splitCommandTokens(cmdStr) {
  const s = String(cmdStr || '').trim();
  if (!s) return [];
  if (SHELL_METACHAR_RE.test(s) || s.includes('\0')) {
    throw new Error('命令包含不允许的 Shell / cmd.exe 元字符（禁止 && / || / ; / | / % / ^ / () / 重定向 / 命令替换）');
  }
  const tokens = [];
  let cur = '';
  let quote = null;
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (quote) {
      if (ch === quote) {
        quote = null;
      } else {
        cur += ch;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      continue;
    }
    if (/\s/.test(ch)) {
      if (cur) {
        tokens.push(cur);
        cur = '';
      }
      continue;
    }
    cur += ch;
  }
  if (quote) throw new Error('命令引号未闭合');
  if (cur) tokens.push(cur);
  return tokens;
}

function normalizeFlagName(token) {
  const eqIdx = token.indexOf('=');
  return (eqIdx >= 0 ? token.slice(0, eqIdx) : token).toLowerCase();
}

function assertSafePytestArgs(args) {
  for (const raw of args) {
    const tok = String(raw || '');
    const flag = normalizeFlagName(tok);
    if (
      PYTEST_FORBIDDEN_FLAGS.has(flag)
      || (tok.startsWith('-o') && tok.length > 2 && !tok.startsWith('--'))
      || (tok.startsWith('-c') && tok.length > 2 && !tok.startsWith('--'))
      || (tok.startsWith('-p') && tok.length > 2 && !tok.startsWith('--'))
    ) {
      throw new Error(`pytest 拒绝危险配置/插件覆盖参数: ${tok}`);
    }
  }
}

function validateTestCommandTokens(runner, args) {
  if (!Array.isArray(args)) {
    throw new Error('测试命令参数非法');
  }
  for (const raw of args) {
    const tok = String(raw ?? '');
    if (!tok || SHELL_METACHAR_RE.test(tok) || tok.includes('\0')) {
      throw new Error(`测试命令参数包含非法字符: ${tok}`);
    }
  }

  if (runner === 'node') {
    if (args.length < 1 || args[0] !== '--test') {
      throw new Error('node 测试命令首个参数必须为 --test（禁止执行任意脚本或内联代码）');
    }
    for (const tok of args) {
      const flag = normalizeFlagName(tok);
      if (NODE_FORBIDDEN_LONG_FLAGS.has(flag)) {
        throw new Error(`node --test 禁止危险参数: ${tok}`);
      }
      if (tok.startsWith('-') && !tok.startsWith('--')) {
        const shortBody = tok.slice(1).split('=')[0];
        if (NODE_FORBIDDEN_SHORT_CHARS.test(shortBody)) {
          throw new Error(`node --test 禁止危险短参数: ${tok}`);
        }
      }
    }
    return;
  }

  if (runner === 'npm' || runner === 'pnpm' || runner === 'yarn') {
    const sub = String(args[0] || '');
    if (sub === 'test') {
      // allowed
    } else if (sub === 'run') {
      const scriptName = String(args[1] || '');
      if (!SAFE_SCRIPT_NAME_RE.test(scriptName)) {
        throw new Error(`${runner} run 缺少或包含非法的脚本名: ${scriptName}`);
      }
    } else {
      throw new Error(`${runner} 仅允许 test 或 run <safe-script>，拒绝子命令: ${sub || '(empty)'}`);
    }
    for (const tok of args) {
      const flag = normalizeFlagName(tok);
      if (NPM_FORBIDDEN_FLAGS.has(flag) || flag === '-c' || flag === '--cwd' || flag === '--dir') {
        throw new Error(`${runner} 拒绝危险配置参数: ${tok}`);
      }
    }
    return;
  }

  if (runner === 'cargo') {
    const sub = String(args[0] || '');
    if (sub !== 'test' && sub !== 'check') {
      throw new Error(`cargo 仅允许 test 或 check，拒绝子命令: ${sub || '(empty)'}`);
    }
    for (const tok of args) {
      const flag = normalizeFlagName(tok);
      if (CARGO_FORBIDDEN_FLAGS.has(flag)) {
        throw new Error(`cargo 拒绝危险覆盖参数: ${tok}`);
      }
    }
    return;
  }

  if (runner === 'pytest') {
    assertSafePytestArgs(args);
    return;
  }

  if (runner === 'python' || runner === 'python3') {
    if (args.length < 2 || args[0] !== '-m' || (args[1] !== 'pytest' && args[1] !== 'unittest')) {
      throw new Error(`${runner} 仅允许 -m pytest 或 -m unittest（禁止 -c / -e / 任意脚本）`);
    }
    if (args[1] === 'pytest') {
      assertSafePytestArgs(args.slice(2));
    }
    return;
  }

  if (runner === 'go') {
    const sub = String(args[0] || '');
    if (sub !== 'test') {
      throw new Error(`go 仅允许 test，拒绝子命令: ${sub || '(empty)'}`);
    }
    for (const tok of args) {
      const flag = normalizeFlagName(tok);
      if (GO_FORBIDDEN_FLAGS.has(flag)) {
        throw new Error(`go test 拒绝危险执行钩子参数: ${tok}`);
      }
    }
    return;
  }

  throw new Error(`未受控的测试运行器: ${runner}`);
}

function resolveExecutableForPlatform(binName) {
  const clean = String(binName || '').trim();
  const base = path.basename(clean).toLowerCase().replace(/\.(?:exe|cmd|bat)$/i, '');
  if (!ALLOWED_TEST_BINARIES.has(base)) {
    throw new Error(`测试门仅允许白名单测试命令（${[...ALLOWED_TEST_BINARIES].join(', ')}），拒绝执行: ${clean}`);
  }
  if (base === 'node') {
    return { bin: process.execPath, prefixArgs: [], displayBin: 'node', runner: 'node' };
  }
  if (process.platform === 'win32' && base === 'npm') {
    const npmCliJs = path.join(path.dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js');
    if (fs.existsSync(npmCliJs)) {
      return { bin: process.execPath, prefixArgs: [npmCliJs], displayBin: 'npm', runner: 'npm' };
    }
    return { bin: 'npm.cmd', prefixArgs: [], displayBin: 'npm', runner: 'npm' };
  }
  if (process.platform === 'win32' && (base === 'pnpm' || base === 'yarn')) {
    return { bin: `${base}.cmd`, prefixArgs: [], displayBin: base, runner: base };
  }
  return { bin: base, prefixArgs: [], displayBin: base, runner: base };
}

function sanitizeSafeTargets(targets, wsAbs) {
  if (!targets) return [];
  const arr = Array.isArray(targets) ? targets : [targets];
  const out = [];
  for (const item of arr) {
    const s = String(item || '').trim();
    if (!s) continue;
    if (s.startsWith('-') || SHELL_METACHAR_RE.test(s) || s.includes('\0')) {
      throw new Error(`非法测试目标参数: ${s}`);
    }
    const resolved = path.resolve(wsAbs, s);
    if (!isWithinOrEqual(tryRealpath(resolved), tryRealpath(wsAbs))) {
      throw new Error(`测试目标越界出工作区: ${s}`);
    }
    out.push(s);
  }
  return out;
}

function parseTestSummary(stdout, stderr) {
  const combined = `${stdout || ''}\n${stderr || ''}`;
  // Node.js TAP (# tests N) 与 Node 20+/22+ 默认 spec reporter (ℹ tests N)
  const nodeTests = combined.match(/^\s*(?:#|ℹ|i)\s*tests\s+(\d+)/m);
  const nodePass = combined.match(/^\s*(?:#|ℹ|i)\s*pass\s+(\d+)/m);
  const nodeFail = combined.match(/^\s*(?:#|ℹ|i)\s*fail\s+(\d+)/m);
  const nodeSkip = combined.match(/^\s*(?:#|ℹ|i)\s*skipped\s+(\d+)/m);
  if (nodeTests || nodePass || nodeFail) {
    return {
      format: combined.includes('TAP version') ? 'node-tap' : 'node-spec',
      total: nodeTests ? Number(nodeTests[1]) : null,
      passed: nodePass ? Number(nodePass[1]) : 0,
      failed: nodeFail ? Number(nodeFail[1]) : 0,
      skipped: nodeSkip ? Number(nodeSkip[1]) : 0,
    };
  }
  // Cargo test 输出
  const cargoMatch = combined.match(/test result:\s*(?:ok|FAILED)\.\s*(\d+)\s+passed;\s*(\d+)\s+failed;\s*(\d+)\s+ignored/i);
  if (cargoMatch) {
    const passed = Number(cargoMatch[1]);
    const failed = Number(cargoMatch[2]);
    const skipped = Number(cargoMatch[3]);
    return { format: 'cargo', total: passed + failed + skipped, passed, failed, skipped };
  }
  // Pytest 输出
  const pyPass = combined.match(/(\d+)\s+passed/i);
  const pyFail = combined.match(/(\d+)\s+failed/i);
  const pySkip = combined.match(/(\d+)\s+skipped/i);
  if (pyPass || pyFail) {
    const passed = pyPass ? Number(pyPass[1]) : 0;
    const failed = pyFail ? Number(pyFail[1]) : 0;
    const skipped = pySkip ? Number(pySkip[1]) : 0;
    return { format: 'pytest', total: passed + failed + skipped, passed, failed, skipped };
  }
  return null;
}

function killProcessTreeBestEffort(child) {
  if (!child || child.killed) return;
  try {
    if (process.platform === 'win32' && child.pid) {
      execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], {
        stdio: 'ignore',
        windowsHide: true,
        timeout: 3000,
      });
      return;
    }
  } catch {}
  try { child.kill('SIGKILL'); } catch {}
}

/**
 * 内置安全测试门执行器（harness_run_test_gate）。
 * 严禁 shell 拼接；支持 preset 自动选择或白名单测试命令执行，带超时强杀与结构化结果解析。
 */
export async function runTestGate({
  cwd = process.cwd(),
  preset = 'auto',
  script = '',
  targets = [],
  command = '',
  timeoutMs = DEFAULT_TEST_TIMEOUT_MS,
  maxOutputChars = DEFAULT_OUTPUT_TAIL_CHARS,
  allowedRoots = null,
  signal = null,
} = {}) {
  const wsCheck = validateWorkspacePath(cwd, { allowedRoots });
  if (!wsCheck.ok) {
    return { ok: false, verdict: 'ERROR', code: wsCheck.code, error: wsCheck.error };
  }
  const wsAbs = wsCheck.path;
  const effectiveTimeout = Number.isFinite(Number(timeoutMs))
    ? Math.max(500, Math.min(Math.floor(Number(timeoutMs)), MAX_TEST_TIMEOUT_MS))
    : DEFAULT_TEST_TIMEOUT_MS;
  const tailCap = Number.isFinite(Number(maxOutputChars))
    ? Math.max(500, Math.min(Math.floor(Number(maxOutputChars)), MAX_OUTPUT_TAIL_CHARS))
    : DEFAULT_OUTPUT_TAIL_CHARS;

  let execBin;
  let execArgs;
  let runner;
  let displayCmd;

  try {
    const cleanCmd = String(command || '').trim();
    const safeTargets = sanitizeSafeTargets(targets, wsAbs);

    if (cleanCmd) {
      const tokens = splitCommandTokens(cleanCmd);
      if (tokens.length === 0) throw new Error('测试命令不能为空');
      const resolved = resolveExecutableForPlatform(tokens[0]);
      const userArgs = [...tokens.slice(1), ...safeTargets];
      validateTestCommandTokens(resolved.runner, userArgs);
      execBin = resolved.bin;
      execArgs = [...(resolved.prefixArgs || []), ...userArgs];
      runner = resolved.runner;
      displayCmd = [resolved.displayBin, ...userArgs].join(' ');
    } else {
      const profile = detectProjectProfile(wsAbs);
      const chosen = String(preset || 'auto').trim().toLowerCase() === 'auto'
        ? (profile.recommendedTestPreset || 'node-test')
        : String(preset).trim().toLowerCase();

      if (chosen === 'node-test') {
        execBin = process.execPath;
        execArgs = ['--test', ...safeTargets];
        runner = 'node-test';
        displayCmd = ['node', ...execArgs].join(' ');
      } else if (chosen === 'npm-test') {
        const r = resolveExecutableForPlatform('npm');
        const npmArgs = ['test', ...(safeTargets.length ? ['--', ...safeTargets] : [])];
        execBin = r.bin;
        execArgs = [...(r.prefixArgs || []), ...npmArgs];
        runner = 'npm-test';
        displayCmd = ['npm', ...npmArgs].join(' ');
      } else if (chosen === 'npm-script') {
        const sc = String(script || '').trim();
        if (!SAFE_SCRIPT_NAME_RE.test(sc)) {
          throw new Error(`非法的 npm script 名称: ${sc}`);
        }
        const r = resolveExecutableForPlatform('npm');
        const npmArgs = ['run', sc, ...(safeTargets.length ? ['--', ...safeTargets] : [])];
        execBin = r.bin;
        execArgs = [...(r.prefixArgs || []), ...npmArgs];
        runner = 'npm-script';
        displayCmd = ['npm', ...npmArgs].join(' ');
      } else if (chosen === 'cargo-test') {
        execBin = 'cargo';
        execArgs = ['test', ...safeTargets];
        runner = 'cargo-test';
        displayCmd = ['cargo', ...execArgs].join(' ');
      } else if (chosen === 'cargo-check') {
        execBin = 'cargo';
        execArgs = ['check', ...safeTargets];
        runner = 'cargo-check';
        displayCmd = ['cargo', ...execArgs].join(' ');
      } else if (chosen === 'pytest') {
        execBin = 'pytest';
        execArgs = [...safeTargets];
        runner = 'pytest';
        displayCmd = ['pytest', ...execArgs].join(' ');
      } else if (chosen === 'go-test') {
        execBin = 'go';
        execArgs = ['test', ...(safeTargets.length ? safeTargets : ['./...'])];
        runner = 'go-test';
        displayCmd = ['go', ...execArgs].join(' ');
      } else {
        throw new Error(`不支持的测试门预设: ${chosen}`);
      }
    }
  } catch (e) {
    return {
      ok: false,
      verdict: 'ERROR',
      code: 'INVALID_TEST_COMMAND',
      error: String((e && e.message) || e),
      cwd: wsAbs,
    };
  }

  const startedAt = Date.now();
  return await new Promise((resolve) => {
    let settled = false;
    let timedOut = false;
    let aborted = false;
    const stdoutChunks = [];
    const stderrChunks = [];
    let stdoutBytes = 0;
    let stderrBytes = 0;

    // Windows 上 .cmd 需要由 cmd.exe /d /s /c 还是直接 spawn？
    // Node >= 22 对 .cmd 文件直接 spawn(shell:false) 会抛 EINVAL，安全做法是对 .cmd 用 comspec 且已严格白名单 + 禁元字符。
    const isWinCmd = process.platform === 'win32' && /\.cmd$/i.test(execBin);
    const spawnFile = isWinCmd ? (process.env.ComSpec || 'cmd.exe') : execBin;
    const spawnArgs = isWinCmd ? ['/d', '/s', '/c', execBin, ...execArgs] : execArgs;

    const childEnv = { ...process.env, FORCE_COLOR: '0', NO_COLOR: '1' };
    // 防止在 node --test 嵌套调用时继承父进程 NODE_TEST_CONTEXT 导致摘要输出被抑制
    delete childEnv.NODE_TEST_CONTEXT;

    let child;
    try {
      child = spawn(spawnFile, spawnArgs, {
        cwd: wsAbs,
        env: childEnv,
        shell: false,
        windowsHide: true,
        stdio: ['ignore', 'pipe', 'pipe'],
      });
    } catch (e) {
      resolve({
        ok: false,
        verdict: 'ERROR',
        code: 'SPAWN_FAILED',
        error: String((e && e.message) || e),
        runner,
        command: displayCmd,
        cwd: wsAbs,
        durationMs: Date.now() - startedAt,
      });
      return;
    }

    const finish = (payload) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (signal && onAbort) {
        try { signal.removeEventListener('abort', onAbort); } catch {}
      }
      resolve(payload);
    };

    const timer = setTimeout(() => {
      timedOut = true;
      killProcessTreeBestEffort(child);
    }, effectiveTimeout);
    if (typeof timer.unref === 'function') timer.unref();

    let onAbort = null;
    if (signal) {
      if (signal.aborted) {
        aborted = true;
        killProcessTreeBestEffort(child);
      } else {
        onAbort = () => {
          aborted = true;
          killProcessTreeBestEffort(child);
        };
        signal.addEventListener('abort', onAbort, { once: true });
      }
    }

    const pushBounded = (chunks, currentBytes, chunk) => {
      if (currentBytes >= MAX_CAPTURE_BYTES) return currentBytes;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      chunks.push(buf);
      return currentBytes + buf.length;
    };

    child.stdout.on('data', (chunk) => { stdoutBytes = pushBounded(stdoutChunks, stdoutBytes, chunk); });
    child.stderr.on('data', (chunk) => { stderrBytes = pushBounded(stderrChunks, stderrBytes, chunk); });

    child.on('error', (err) => {
      finish({
        ok: false,
        verdict: 'ERROR',
        code: err.code || 'SPAWN_ERROR',
        error: String((err && err.message) || err),
        runner,
        command: displayCmd,
        cwd: wsAbs,
        durationMs: Date.now() - startedAt,
      });
    });

    child.on('close', (code) => {
      const durationMs = Date.now() - startedAt;
      const stdoutFull = decodeOutput(Buffer.concat(stdoutChunks));
      const stderrFull = decodeOutput(Buffer.concat(stderrChunks));
      const parsed = parseTestSummary(stdoutFull, stderrFull);
      const stdoutTail = stdoutFull.length > tailCap ? stdoutFull.slice(-tailCap) : stdoutFull;
      const stderrTail = stderrFull.length > tailCap ? stderrFull.slice(-tailCap) : stderrFull;

      let verdict = code === 0 ? 'PASS' : 'FAIL';
      if (timedOut) verdict = 'TIMEOUT';
      else if (aborted) verdict = 'ABORTED';

      finish({
        ok: verdict === 'PASS',
        verdict,
        exitCode: typeof code === 'number' ? code : -1,
        timedOut,
        aborted,
        durationMs,
        runner,
        command: displayCmd,
        cwd: wsAbs,
        parsed,
        stdoutTail,
        stderrTail,
        truncated: stdoutFull.length > tailCap || stderrFull.length > tailCap,
      });
    });
  });
}

function makeCheckpointId(label = '') {
  const slug = String(label || '')
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 24);
  const stamp = new Date().toISOString().replace(/[-:TZ.]/g, '').slice(0, 14);
  const rand = crypto.randomBytes(2).toString('hex');
  return slug ? `${stamp}-${slug}-${rand}` : `${stamp}-${rand}`;
}

/**
 * 安全 Git 检查点与回滚助手（harness_git_checkpoint）。
 * - status / diff / list：纯只读；
 * - create：无副作用本地快照（使用独立临时索引 snapshot + refs/agentsoul/checkpoints/<id>，并同步写入 stash store，绝不改动当前工作区）；
 * - restore：必须显式 confirm=true，恢复前自动打 pre-restore 备份，绝不 force-push。
 */
export async function runGitCheckpoint({
  action = 'status',
  cwd = process.cwd(),
  label = '',
  ref = '',
  staged = false,
  paths = [],
  confirm = false,
  includeUntracked = true,
  maxChars = 12_000,
  allowedRoots = null,
  readonly = false,
} = {}) {
  const act = String(action || 'status').trim().toLowerCase();
  const isWriteAction = act === 'create' || act === 'restore';
  if (isWriteAction && (readonly || readonlyEnabled())) {
    return {
      ok: false,
      code: 'SOUL_READONLY',
      error: `只读模式禁止执行 harness_git_checkpoint(${act})`,
    };
  }

  const wsCheck = validateWorkspacePath(cwd, { allowedRoots });
  if (!wsCheck.ok) return wsCheck;
  const wsAbs = wsCheck.path;

  const gitSvc = createGitService();
  const topRes = await gitSvc.exec(wsAbs, ['rev-parse', '--show-toplevel']);
  if (!topRes.ok || !topRes.stdout.trim()) {
    return {
      ok: false,
      code: 'NOT_A_GIT_REPO',
      isGitRepo: false,
      workspace: wsAbs,
      error: '当前工作区不是 Git 仓库（无法执行 Git diff / 检查点）',
    };
  }
  const gitRoot = path.resolve(topRes.stdout.trim());

  if (act === 'status') {
    const overview = readGitOverviewSync(gitRoot, { recentLimit: 8 });
    const statusParsed = await gitSvc.status(gitRoot);
    const actualPaths=new Set([...statusParsed.staged,...statusParsed.unstaged,
      ...statusParsed.untracked,...(statusParsed.unmerged||[])]);
    const statRes = await gitSvc.exec(gitRoot, ['diff', '--stat']);
    return {
      ok: true,
      action: 'status',
      gitRoot,
      branch: overview.branch,
      head: overview.head,
      dirty: actualPaths.size>0,
      dirtyCount: actualPaths.size,
      staged: statusParsed.staged,
      unstaged: statusParsed.unstaged,
      untracked: statusParsed.untracked,
      diffStat: statRes.ok ? statRes.stdout.trim().slice(0, 4000) : '',
      recentCommits: overview.recentCommits,
    };
  }

  if (act === 'diff') {
    const safePaths = [];
    for (const p of (Array.isArray(paths) ? paths : [])) {
      const s = String(p || '').trim();
      if (!s || s.startsWith('-') || s.includes('\0')) continue;
      safePaths.push(s);
    }
    const args = ['diff'];
    if (staged === true) args.push('--cached');
    if (safePaths.length > 0) args.push('--', ...safePaths);
    const diffRes = await gitSvc.exec(gitRoot, args);
    const cap = Math.max(500, Math.min(Number(maxChars) || 12_000, 64_000));
    const text = diffRes.stdout || '';
    return {
      ok: diffRes.ok,
      action: 'diff',
      gitRoot,
      staged: Boolean(staged),
      truncated: text.length > cap,
      totalChars: text.length,
      diff: text.length > cap ? text.slice(0, cap) + '\n…(truncated)' : text,
    };
  }

  if (act === 'list') {
    const refRes = await gitSvc.exec(gitRoot, [
      'for-each-ref',
      '--sort=-committerdate',
      '--format=%(refname)%09%(objectname:short)%09%(committerdate:iso-strict)%09%(subject)',
      CHECKPOINT_REF_PREFIX,
    ]);
    const checkpoints = [];
    if (refRes.ok && refRes.stdout.trim()) {
      for (const line of refRes.stdout.split(/\r?\n/)) {
        if (!line.trim()) continue;
        const [refName, shortSha, createdAt, subject] = line.split('\t');
        checkpoints.push({
          id: refName.replace(CHECKPOINT_REF_PREFIX, ''),
          ref: refName,
          shortSha,
          createdAt,
          label: subject || '',
        });
      }
    }
    const stashRes = await gitSvc.exec(gitRoot, ['stash', 'list', '-n', '20', '--format=%gd%x09%h%x09%cI%x09%gs']);
    const stashes = [];
    if (stashRes.ok && stashRes.stdout.trim()) {
      for (const line of stashRes.stdout.split(/\r?\n/)) {
        if (!line.trim()) continue;
        const [stashRef, shortSha, createdAt, message] = line.split('\t');
        stashes.push({ ref: stashRef, shortSha, createdAt, message });
      }
    }
    return {
      ok: true,
      action: 'list',
      gitRoot,
      checkpoints,
      stashes,
    };
  }

  if (act === 'create') {
    const checkpointId = makeCheckpointId(label);
    const cleanLabel = String(label || 'heavy-dev-checkpoint').trim().slice(0, 120);
    const statusBefore = await gitSvc.status(gitRoot);
    const dirtyCount = new Set([
      ...statusBefore.staged,
      ...statusBefore.unstaged,
      ...statusBefore.untracked,
      ...statusBefore.unmerged,
    ]).size;

    // 1. 使用独立临时索引生成完整工作区树快照（含 untracked，零污染用户暂存区与工作区！）
    const snap = await gitSvc.snapshot(gitRoot, {
      mode: 'worktree',
      includeUntracked: includeUntracked !== false,
    });
    const headSha = await gitSvc.revParse(gitRoot, 'HEAD').catch(() => null);
    const commitArgs = ['commit-tree', snap.treeSha];
    if (headSha) commitArgs.push('-p', headSha);
    const commitEnv = {
      GIT_AUTHOR_NAME: 'AgentSoul Checkpoint',
      GIT_AUTHOR_EMAIL: 'checkpoint@agentsoul.local',
      GIT_COMMITTER_NAME: 'AgentSoul Checkpoint',
      GIT_COMMITTER_EMAIL: 'checkpoint@agentsoul.local',
    };
    const commitRes = await gitSvc.exec(gitRoot, commitArgs, {
      input: `agentsoul-checkpoint: ${cleanLabel}\n`,
      env: commitEnv,
    });
    if (!commitRes.ok || !commitRes.stdout.trim()) {
      return {
        ok: false,
        code: 'CHECKPOINT_COMMIT_FAILED',
        error: commitRes.stderr || '创建检查点提交对象失败',
      };
    }
    const commitSha = commitRes.stdout.trim();
    const checkpointRef = `${CHECKPOINT_REF_PREFIX}${checkpointId}`;
    const updRes = await gitSvc.exec(gitRoot, ['update-ref', checkpointRef, commitSha]);
    if (!updRes.ok) {
      return {
        ok: false,
        code: 'CHECKPOINT_REF_FAILED',
        error: updRes.stderr || '写入检查点本地引用失败',
      };
    }

    // 2. 若存在已跟踪文件修改，额外创建一个标准 git stash 条目（不改动工作区！）
    let stashOid = null;
    if (statusBefore.staged.length > 0 || statusBefore.unstaged.length > 0) {
      const sc = await gitSvc.exec(gitRoot, ['stash', 'create', `agentsoul-checkpoint: ${cleanLabel}`]);
      const oid = sc.ok ? sc.stdout.trim() : '';
      if (oid) {
        const stored = await gitSvc.exec(gitRoot, ['stash', 'store', '-m', `agentsoul-checkpoint: ${cleanLabel}`, oid]);
        if (stored.ok) stashOid = oid;
      }
    }

    return {
      ok: true,
      action: 'create',
      gitRoot,
      checkpointId,
      ref: checkpointRef,
      commitSha,
      treeSha: snap.treeSha,
      stashOid,
      label: cleanLabel,
      dirtyCount,
      workingTreeUntouched: true,
    };
  }

  if (act === 'restore') {
    const rawRef = String(ref || '').trim();
    if (!rawRef) {
      return { ok: false, code: 'REF_REQUIRED', error: 'restore 操作必须指定检查点 ref（可通过 action="list" 查看）' };
    }
    const targetRef = rawRef.startsWith('refs/') || rawRef.startsWith('stash@{') || /^[0-9a-f]{7,40}$/i.test(rawRef)
      ? rawRef
      : `${CHECKPOINT_REF_PREFIX}${rawRef}`;
    if (!SAFE_CHECKPOINT_REF_RE.test(targetRef)) {
      return { ok: false, code: 'INVALID_CHECKPOINT_REF', error: `不允许或非法的检查点引用: ${rawRef}` };
    }
    const verified = await gitSvc.revParse(gitRoot, targetRef).catch(() => null);
    if (!verified) {
      return { ok: false, code: 'REF_NOT_FOUND', error: `找不到检查点引用: ${targetRef}` };
    }

    const previewDiff = await gitSvc.exec(gitRoot, ['diff', '--stat', targetRef]);
    if (confirm !== true) {
      return {
        ok: false,
        code: 'CONFIRMATION_REQUIRED',
        requiresConfirmation: true,
        action: 'restore',
        targetRef,
        resolvedSha: verified,
        previewDiffStat: previewDiff.ok ? previewDiff.stdout.trim().slice(0, 4000) : '',
        message: '恢复检查点将覆盖工作区对应文件内容；请确认 diff 预览后携带 confirm: true 再次调用（恢复前会自动留存一份 pre-restore 检查点）。',
      };
    }

    // 恢复前先自动保存一份 pre-restore 备份检查点，确保二次可回退
    const backup = await runGitCheckpoint({
      action: 'create',
      cwd: gitRoot,
      label: `pre-restore-${makeCheckpointId('').slice(0, 8)}`,
      includeUntracked: true,
      allowedRoots,
      readonly,
    });
    if (!backup.ok) {
      return {
        ok: false,
        code: 'PRE_RESTORE_BACKUP_FAILED',
        error: '恢复前自动备份失败，已中止恢复操作: ' + (backup.error || ''),
      };
    }

    const checkoutRes = await gitSvc.exec(gitRoot, ['checkout', verified, '--', '.']);
    if (!checkoutRes.ok) {
      return {
        ok: false,
        code: 'RESTORE_FAILED',
        error: checkoutRes.stderr || '从检查点恢复工作区文件失败',
        preRestoreCheckpoint: backup,
      };
    }

    return {
      ok: true,
      action: 'restore',
      gitRoot,
      restoredFromRef: targetRef,
      restoredFromSha: verified,
      preRestoreCheckpoint: {
        checkpointId: backup.checkpointId,
        ref: backup.ref,
        commitSha: backup.commitSha,
      },
    };
  }

  return {
    ok: false,
    code: 'UNSUPPORTED_ACTION',
    error: `不支持的 action: ${act}（支持 status / diff / list / create / restore）`,
  };
}

/**
 * 汇总核心重启就绪度：运行态排空状态 + 插件热重载状态 + peer-watchdog (dualcore_heal_now) 可用性 + 工作区基线。
 */
export function checkCoreRestartReadiness({
  harnessRuntime = null,
  pluginHost = null,
  workspace = null,
  peerWatchdog = null,
  toolRegistry = null,
} = {}) {
  const runtime = (harnessRuntime && typeof harnessRuntime.getDrainReadiness === 'function')
    ? harnessRuntime.getDrainReadiness()
    : {
        ok: true,
        ready: true,
        draining: false,
        activeTurnsCount: 0,
        activeTurns: [],
        runningSubtasksCount: 0,
        pendingSteerSessionsCount: 0,
        recommendation: '未挂载 harnessRuntime 排空检查器',
      };

  let pluginsSummary = null;
  if (pluginHost && typeof pluginHost.view === 'function') {
    const pv = pluginHost.view();
    pluginsSummary = {
      total: pv.total || 0,
      active: pv.active || 0,
      disabled: pv.disabled || 0,
      faulted: pv.faulted || 0,
      submoduleReloadSupported: true,
    };
  }

  const wdService = peerWatchdog
    || (pluginHost && typeof pluginHost.getService === 'function' ? pluginHost.getService('peer-watchdog') : null)
    || null;
  const hasHealTool = Boolean(
    (toolRegistry && toolRegistry.tools && toolRegistry.tools.has('dualcore_heal_now'))
    || (pluginHost && typeof pluginHost.hasMcpTool === 'function' && pluginHost.hasMcpTool('dualcore_heal_now'))
  );
  let watchdogStatus = null;
  if (wdService && typeof wdService.status === 'function') {
    try { watchdogStatus = wdService.status(); } catch {}
  }

  const wsSummary = workspace ? inspectWorkspace(workspace, { recentLimit: 3 }) : null;
  const safeToRestart = Boolean(runtime.ready) && (!pluginsSummary || pluginsSummary.faulted === 0);

  const steps = [];
  if (!runtime.ready) {
    steps.push('先等待活跃回合/子任务结束，或调用 POST /api/harness/drain 进入安全排空态');
  }
  if (wsSummary?.git?.statusAvailable===false) {
    steps.push('工作区状态暂时无法核实，请保留现有文件，稍后重新检查。');
  } else if (wsSummary && wsSummary.ok && wsSummary.git && wsSummary.git.dirty) {
    steps.push('当前工作区存在未提交改动，建议重启前先执行 harness_git_checkpoint(action="create") 留快照');
  }
  if (wsSummary && wsSummary.ok && wsSummary.project && wsSummary.project.recommendedTestPreset) {
    steps.push('重启前建议执行 harness_run_test_gate 验证测试门 100% PASS');
  }
  if (wdService || hasHealTool) {
    steps.push('已检测到 peer-watchdog / dualcore_heal_now 守护通道，可在重启或异常时自动拉回');
  }

  return {
    ok: true,
    safeToRestart,
    runtime,
    plugins: pluginsSummary,
    watchdog: {
      serviceAvailable: Boolean(wdService),
      dualcoreHealAvailable: Boolean(wdService && typeof wdService.healNow === 'function') || hasHealTool,
      status: watchdogStatus ? {
        enabled: watchdogStatus.enabled ?? true,
        peersCount: watchdogStatus.peers ? Object.keys(watchdogStatus.peers).length : 0,
      } : null,
    },
    workspace: wsSummary && wsSummary.ok
      ? {
          path: wsSummary.workspace,
          isGitRepo: wsSummary.git.isGitRepo,
          branch: wsSummary.git.branch,
          dirtyCount: wsSummary.git.dirtyCount,
          recommendedTestCommand: wsSummary.project.recommendedTestCommand,
        }
      : null,
    recommendedSteps: steps,
  };
}

/**
 * 向 ToolRegistry 注册 3 个重型开发工程原语工具：
 *   - harness_run_test_gate
 *   - harness_git_checkpoint
 *   - harness_core_readiness
 */
export function registerHeavyDevTools(toolRegistry, {
  workspace = null,
  harnessRuntime = null,
  pluginHost = null,
  readonly = null,
  extraAllowedRoots = [],
  log = () => {},
} = {}) {
  if (!toolRegistry || typeof toolRegistry.register !== 'function' || !toolRegistry.tools) {
    throw new Error('registerHeavyDevTools 需要有效的 ToolRegistry 实例');
  }

  const isReadonly = (ctx = null) => {
    if (ctx && (ctx.readonly === true || (ctx.preset && ctx.preset.readonly === true))) return true;
    if (typeof readonly === 'function') return Boolean(readonly()) || readonlyEnabled();
    return readonly === true || readonlyEnabled();
  };

  const resolveDefaultCwd = (ctx = null) => {
    const dyn = ctx && typeof ctx.workspace === 'string' && ctx.workspace.trim() ? ctx.workspace.trim() : '';
    return dyn || (workspace ? String(workspace) : process.cwd());
  };

  const resolveAllowedRoots = (ctx = null) => {
    const roots = [];
    const base = resolveDefaultCwd(ctx);
    if (base) roots.push(base);
    if (workspace && !roots.includes(workspace)) roots.push(workspace);
    for (const r of (Array.isArray(extraAllowedRoots) ? extraAllowedRoots : [])) {
      if (r && !roots.includes(r)) roots.push(r);
    }
    return roots.length > 0 ? roots : null;
  };

  const registered = [];
  const skipped = [];
  const disposers = [];

  const registerOne = (def) => {
    if (toolRegistry.tools.has(def.name)) {
      skipped.push(def.name);
      return;
    }
    disposers.push(toolRegistry.register(def));
    registered.push(def.name);
  };

  // 1. harness_run_test_gate
  registerOne({
    name: 'harness_run_test_gate',
    description: '在工作区内运行受控测试门（自动或指定 node --test / npm test / cargo test / pytest / go test），返回结构化 PASS/FAIL/耗时与尾部输出。',
    parameters: {
      type: 'object',
      properties: {
        cwd: { type: 'string', description: '目标工作区目录（默认当前工作区）' },
        preset: {
          type: 'string',
          enum: ['auto', 'node-test', 'npm-test', 'npm-script', 'cargo-test', 'cargo-check', 'pytest', 'go-test'],
          description: '测试运行器预设（默认 auto 自动识别）',
        },
        script: { type: 'string', description: '当 preset="npm-script" 时指定的 package.json scripts 名称' },
        targets: {
          type: 'array',
          items: { type: 'string' },
          description: '可选具体测试文件或子目录列表（相对工作区）',
        },
        command: { type: 'string', description: '可选显式测试命令（仅允许白名单测试二进制，禁止 Shell 元字符）' },
        timeoutMs: { type: 'integer', description: '超时毫秒数（默认 120000，上限 600000）' },
        maxOutputChars: { type: 'integer', description: 'stdout/stderr 尾部保留最大字符数（默认 6000）' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['preset', 'command', 'targets'],
      foldPolicy: 'turn-end',
    },
    timeoutMs: MAX_TEST_TIMEOUT_MS,
    handler: async (args = {}, ctx = {}) => {
      if (isReadonly(ctx)) {
        return JSON.stringify(
          rejection('heavy-dev-tools', { tool: 'harness_run_test_gate', write: true, verdict: 'write', why: '只读模式禁止执行测试门进程' }, { tool: 'harness_run_test_gate' }),
          null,
          2,
        );
      }
      const a = args && typeof args === 'object' ? args : {};
      const targetCwd = a.cwd ? String(a.cwd) : resolveDefaultCwd(ctx);
      return await runTestGate({
        cwd: targetCwd,
        preset: a.preset || 'auto',
        script: a.script || '',
        targets: Array.isArray(a.targets) ? a.targets : (a.target ? [a.target] : []),
        command: a.command || '',
        timeoutMs: a.timeoutMs,
        maxOutputChars: a.maxOutputChars,
        allowedRoots: resolveAllowedRoots(ctx),
        signal: ctx && ctx.signal ? ctx.signal : null,
      });
    },
  });

  // 2. harness_git_checkpoint
  registerOne({
    name: 'harness_git_checkpoint',
    description: '工作区安全 Git 检查点与回滚助手：支持只读 status/diff/list、无副作用本地快照 create（不改动工作区）、以及带 confirm=true 双重保护的安全 restore。',
    parameters: {
      type: 'object',
      properties: {
        action: {
          type: 'string',
          enum: ['status', 'diff', 'list', 'create', 'restore'],
          description: '操作类型（默认 status）',
        },
        cwd: { type: 'string', description: '工作区路径（默认当前工作区）' },
        label: { type: 'string', description: 'create 时的检查点标签说明' },
        ref: { type: 'string', description: 'restore 时的检查点 ref 或 ID' },
        staged: { type: 'boolean', description: 'diff 时是否查看暂存区 diff' },
        paths: { type: 'array', items: { type: 'string' }, description: 'diff 时可选限定路径列表' },
        includeUntracked: { type: 'boolean', description: 'create 时是否包含未跟踪文件（默认 true）' },
        confirm: { type: 'boolean', description: 'restore 时必须显式传 true 才真正写入工作区（未传返回 diff 预览）' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['action', 'label', 'ref'],
      foldPolicy: 'turn-end',
    },
    handler: async (args = {}, ctx = {}) => {
      const a = args && typeof args === 'object' ? args : {};
      const act = String(a.action || 'status').trim().toLowerCase();
      const ro = isReadonly(ctx);
      if ((act === 'create' || act === 'restore') && ro) {
        return JSON.stringify(
          rejection('heavy-dev-tools', { tool: 'harness_git_checkpoint', write: true, verdict: 'write', why: `只读模式禁止执行 harness_git_checkpoint(${act})` }, { tool: 'harness_git_checkpoint' }),
          null,
          2,
        );
      }
      const targetCwd = a.cwd ? String(a.cwd) : resolveDefaultCwd(ctx);
      return await runGitCheckpoint({
        action: act,
        cwd: targetCwd,
        label: a.label || '',
        ref: a.ref || '',
        staged: a.staged === true,
        paths: Array.isArray(a.paths) ? a.paths : [],
        confirm: a.confirm === true,
        includeUntracked: a.includeUntracked !== false,
        allowedRoots: resolveAllowedRoots(ctx),
        readonly: ro,
      });
    },
  });

  // 3. harness_core_readiness
  registerOne({
    name: 'harness_core_readiness',
    description: '只读检查核心健康与安全重启就绪度：活跃回合排空状态、插件热重载状态、peer-watchdog(dualcore_heal_now) 守护通道与工作区 Git/测试基线。',
    parameters: {
      type: 'object',
      properties: {
        cwd: { type: 'string', description: '可选：同时检测指定工作区的 Git 与测试门基线' },
      },
    },
    digest: {
      kind: 'json',
      targetArgs: ['cwd'],
      foldPolicy: 'turn-end',
      supersedeKey: 'harness_core_readiness',
    },
    handler: async (args = {}, ctx = {}) => {
      const a = args && typeof args === 'object' ? args : {};
      const ws = a.cwd ? String(a.cwd) : resolveDefaultCwd(ctx);
      return checkCoreRestartReadiness({
        harnessRuntime,
        pluginHost,
        workspace: ws,
        toolRegistry,
      });
    },
  });

  if (registered.length > 0 && typeof log === 'function') {
    log('[heavy-dev-tools] 已注册 ' + registered.length + ' 个重型开发工程工具（' + registered.join(' / ') + '）');
  }

  let disposed = false;
  return {
    registered,
    skipped,
    dispose() {
      if (disposed) return;
      disposed = true;
      for (let i = disposers.length - 1; i >= 0; i--) {
        try { disposers[i](); } catch {}
      }
      disposers.length = 0;
    },
  };
}

export default {
  HEAVY_DEV_TOOL_NAMES,
  validateWorkspacePath,
  readGitOverviewSync,
  detectProjectProfile,
  inspectWorkspace,
  runTestGate,
  runGitCheckpoint,
  checkCoreRestartReadiness,
  registerHeavyDevTools,
};
