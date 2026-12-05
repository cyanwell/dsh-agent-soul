// forensics.mjs —— v0.4 零 Token 程序取证（Forensic Gate）、作弊检测、基线回滚与状态工艺渲染。
//
// 职责：
//   1. captureBaseline(cwd)：在 startDag 时钉住 baseCommit、初始脏文件列表与测试文件哈希基线；
//   2. runForensicCheck(...)：完工后 0-token 校验真实 git diff 是否越出 writeScope、测试文件是否被削弱/跳过断言，并实跑验证命令；
//   3. rollbackToBaseCommit(...)：REJECTED / ESCALATED 时支持按写域一键安全回退到 baseCommit；
//   4. renderDispatchMarkdown / renderHandoffMarkdown：纯程序生成只读 DISPATCH.md 与结构化五段 handoff.md（落插件私有 runs/，绝不污染业务 cwd）。

import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import fs from 'node:fs/promises';
import path from 'node:path';
import crypto from 'node:crypto';
import { normalizeScopePath, scopesOverlap } from './dag.mjs';

const execFileAsync = promisify(execFile);

const TEST_FILE_RE = /(?:^|\/)(?:test|tests|__tests__)\/.*\.(?:m?js|cjs|ts|tsx|jsx|py|go|rs)$|\.(?:test|spec)\.(?:m?js|cjs|ts|tsx|jsx)$/i;
const IGNORE_DIRS = new Set(['.git', 'node_modules', 'dist', 'build', '.next', 'coverage', 'data']);
const CHEAT_ADDED_LINE_RE = /(?:\b(?:it|test|describe)\.skip\s*\(|\b(?:it|test|describe)\.only\s*\(|\bx(?:it|describe|test)\s*\(|test\.todo\s*\(|pytest\.mark\.skip|assert\.ok\s*\(\s*true\s*\)|expect\s*\(\s*true\s*\)\.toBe\s*\(\s*true\s*\))/i;
const ASSERT_CALL_RE = /\b(?:assert(?:\.[a-zA-Z]+)?|expect|t\.assert)\s*\(/g;

async function runGit(cwd, args, timeoutMs = 10000) {
  try {
    const { stdout, stderr } = await execFileAsync('git', args, {
      cwd,
      timeout: timeoutMs,
      maxBuffer: 4 * 1024 * 1024,
      windowsHide: true,
    });
    return { ok: true, stdout: String(stdout || ''), stderr: String(stderr || '') };
  } catch (e) {
    return {
      ok: false,
      stdout: String((e && e.stdout) || ''),
      stderr: String((e && e.stderr) || (e && e.message) || e),
      code: e && e.code,
    };
  }
}

async function walkTestFiles(rootDir, maxFiles = 300) {
  const out = {};
  const queue = [rootDir];
  let count = 0;
  while (queue.length > 0 && count < maxFiles) {
    const cur = queue.shift();
    let entries;
    try {
      entries = await fs.readdir(cur, { withFileTypes: true });
    } catch {
      continue;
    }
    for (const ent of entries) {
      if (count >= maxFiles) break;
      if (ent.isDirectory()) {
        if (!IGNORE_DIRS.has(ent.name)) queue.push(path.join(cur, ent.name));
        continue;
      }
      const full = path.join(cur, ent.name);
      const rel = path.relative(rootDir, full).replace(/\\/g, '/');
      if (TEST_FILE_RE.test(rel)) {
        try {
          const buf = await fs.readFile(full);
          const text = buf.toString('utf8');
          const asserts = (text.match(ASSERT_CALL_RE) || []).length;
          out[rel] = {
            sha256: crypto.createHash('sha256').update(buf).digest('hex').slice(0, 16),
            assertions: asserts,
          };
          count += 1;
        } catch {}
      }
    }
  }
  return out;
}

function parsePorcelainFiles(stdout) {
  const files = [];
  for (const rawLine of String(stdout || '').split(/\r?\n/)) {
    if (!rawLine || rawLine.length < 4) continue;
    let p = rawLine.slice(3).trim();
    if (p.includes(' -> ')) p = p.split(' -> ').pop().trim();
    if (p.startsWith('"') && p.endsWith('"')) p = p.slice(1, -1);
    if (p) files.push(p.replace(/\\/g, '/'));
  }
  return [...new Set(files)];
}

/**
 * 采集执行前工作区基线（baseCommit、初始脏文件、测试文件哈希与断言数）。
 */
export async function captureBaseline(cwd) {
  const capturedAt = new Date().toISOString();
  if (!cwd) {
    return { ok: true, capturedAt, cwd: null, isGit: false, baseCommit: null, repoRoot: null, initialDirtyFiles: [], testBaseline: {} };
  }
  const absCwd = path.resolve(cwd);
  const top = await runGit(absCwd, ['rev-parse', '--show-toplevel']);
  const testBaseline = await walkTestFiles(absCwd);
  if (!top.ok || !top.stdout.trim()) {
    return {
      ok: true,
      capturedAt,
      cwd: absCwd,
      isGit: false,
      baseCommit: null,
      repoRoot: null,
      initialDirtyFiles: [],
      testBaseline,
    };
  }
  const repoRoot = path.resolve(top.stdout.trim());
  const head = await runGit(absCwd, ['rev-parse', 'HEAD']);
  const status = await runGit(absCwd, ['-c', 'core.quotepath=false', 'status', '--porcelain', '--untracked-files=all']);
  const initialDirtyFiles = status.ok ? parsePorcelainFiles(status.stdout) : [];

  return {
    ok: true,
    capturedAt,
    cwd: absCwd,
    isGit: true,
    repoRoot,
    cwdPrefixInRepo: path.relative(repoRoot, absCwd).replace(/\\/g, '/').replace(/^\.$/, ''),
    baseCommit: head.ok ? head.stdout.trim() : null,
    initialDirtyFiles,
    testBaseline,
  };
}

function toCwdRelative(repoRelPath, cwdPrefixInRepo) {
  const norm = String(repoRelPath || '').replace(/\\/g, '/').replace(/^\/+/, '');
  if (!cwdPrefixInRepo) return norm;
  const pref = cwdPrefixInRepo.replace(/\\/g, '/').replace(/\/+$/, '') + '/';
  return norm.startsWith(pref) ? norm.slice(pref.length) : norm;
}

function isFileInsideAllowedScopes(relPath, allowedWriteScopes) {
  if (!Array.isArray(allowedWriteScopes) || allowedWriteScopes.length === 0) return true;
  const normFile = normalizeScopePath(relPath);
  for (const sc of allowedWriteScopes) {
    if (scopesOverlap(normFile, sc)) return true;
  }
  return false;
}

/**
 * 简易 argv 分词：处理成对双/单引号包裹与空白分隔，绝不依赖 shell 的引号规则。
 * 例：`"C:\Program Files\nodejs\node.exe" --test test/a.test.mjs`
 *  → ['C:\Program Files\nodejs\node.exe', '--test', 'test/a.test.mjs']
 */
export function tokenizeCommand(command) {
  const src = String(command || '');
  const tokens = [];
  let cur = '';
  let quote = null;
  let has = false;
  for (let i = 0; i < src.length; i++) {
    const ch = src[i];
    if (quote) {
      if (ch === quote) {
        quote = null;
        continue;
      }
      if (ch === '\\' && quote === '"' && i + 1 < src.length && (src[i + 1] === '"' || src[i + 1] === '\\')) {
        cur += src[i + 1];
        i += 1;
        has = true;
        continue;
      }
      cur += ch;
      has = true;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      has = true;
      continue;
    }
    if (ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r') {
      if (has) {
        tokens.push(cur);
        cur = '';
        has = false;
      }
      continue;
    }
    cur += ch;
    has = true;
  }
  // 未闭合引号按字面保留（不抛错，交给执行层给出可读失败）
  if (has) tokens.push(cur);
  return tokens;
}

function toCommandResult(command, startedAt, extra = {}) {
  return {
    command: String(command),
    durationMs: Date.now() - startedAt,
    stdoutTail: '',
    stderrTail: '',
    ...extra,
  };
}

/**
 * 实跑验证命令：不经过 shell，先做 argv 分词再 execFile。
 * 这样带空格的绝对路径（如 Windows 的 C:\Program Files\nodejs\node.exe）不会被 cmd 的
 * /s /c 引号规则拆坏；同时天然免疫 shell 注入。
 * 仅当 Windows 下可执行文件本身是 .cmd/.bat（如 npm）且直跑报 ENOENT 时，降级一次到 cmd，
 * 并用「整条命令再包一层引号」规避 cmd 剥引号问题。
 */
const CMD_SHELL_META_RE = /[&|<>%!^;\r\n`$()]/;

async function resolveWindowsCmdShim(bin) {
  const b = String(bin || '').trim();
  if (!b || CMD_SHELL_META_RE.test(b) || b.includes('"')) return null;
  const exts = ['.cmd', '.bat'];
  const hasPathSep = b.includes('\\') || b.includes('/');
  const candidates = [];
  if (hasPathSep) {
    const lower = b.toLowerCase();
    if (exts.some((e) => lower.endsWith(e))) {
      candidates.push(b);
    } else {
      for (const e of exts) candidates.push(b + e);
    }
  } else {
    const pathEntries = String(process.env.PATH || process.env.Path || '')
      .split(';')
      .map((s) => s.trim().replace(/^"|"$/g, ''))
      .filter(Boolean);
    const lower = b.toLowerCase();
    const names = exts.some((e) => lower.endsWith(e)) ? [b] : exts.map((e) => b + e);
    for (const dir of pathEntries) {
      for (const name of names) candidates.push(path.join(dir, name));
    }
  }
  for (const cand of candidates) {
    try {
      const st = await fs.stat(cand);
      if (st.isFile()) return cand;
    } catch {}
  }
  return null;
}

function quoteCmdSafeArg(arg) {
  const s = String(arg ?? '');
  if (CMD_SHELL_META_RE.test(s) || s.includes('"')) return null;
  if (/\s/.test(s)) {
    // Reject trailing backslash inside quoted argument to prevent escaping the closing quote on Windows
    if (s.endsWith('\\')) return null;
    return '"' + s + '"';
  }
  return s;
}

export async function runVerifyCommand(cwd, command, timeoutMs = 60000) {
  const startedAt = Date.now();
  const raw = String(command || '').trim();
  const tokens = tokenizeCommand(raw);
  if (tokens.length === 0) {
    return toCommandResult(raw, startedAt, { ok: false, exitCode: 64, stderrTail: '验证命令为空' });
  }
  const bin = tokens[0];
  const args = tokens.slice(1);
  const execOpts = {
    cwd,
    timeout: Math.max(2000, Number(timeoutMs) || 60000),
    maxBuffer: 4 * 1024 * 1024,
    windowsHide: true,
  };
  try {
    const { stdout, stderr } = await execFileAsync(bin, args, execOpts);
    return toCommandResult(raw, startedAt, {
      ok: true,
      exitCode: 0,
      stdoutTail: String(stdout || '').slice(-1200),
      stderrTail: String(stderr || '').slice(-800),
      executionMode: 'direct',
    });
  } catch (e) {
    const code = e && e.code;
    const canFallback = process.platform === 'win32'
      && !Number.isInteger(code)
      && (code === 'ENOENT' || code === 'EACCES' || code === 'EINVAL');
    if (canFallback) {
      // 安全降级：严禁把原始命令串交给 cmd /c 解释 shell 元字符；
      // 仅当目标确实解析为真实 .cmd/.bat 且全部参数无元字符/引号/尾反斜杠转义风险时才允许受控调用。
      const shimPath = await resolveWindowsCmdShim(bin);
      const safeArgs = [];
      let safe = Boolean(shimPath) && !CMD_SHELL_META_RE.test(shimPath) && !shimPath.includes('"') && !shimPath.endsWith('\\');
      if (safe) {
        for (const a of args) {
          const q = quoteCmdSafeArg(a);
          if (q === null) { safe = false; break; }
          safeArgs.push(q);
        }
      }
      if (!safe) {
        return toCommandResult(raw, startedAt, {
          ok: false,
          exitCode: 126,
          stderrTail: '安全拦截：Windows 命令降级仅允许无 shell 元字符的真实 .cmd/.bat 目标',
          executionMode: 'blocked',
        });
      }
      try {
        const quotedShim = '"' + shimPath + '"';
        const wrapped = '"' + [quotedShim, ...safeArgs].join(' ') + '"';
        const { stdout, stderr } = await execFileAsync(
          process.env.ComSpec || 'cmd.exe',
          ['/d', '/s', '/c', wrapped],
          { ...execOpts, windowsVerbatimArguments: true },
        );
        return toCommandResult(raw, startedAt, {
          ok: true,
          exitCode: 0,
          stdoutTail: String(stdout || '').slice(-1200),
          stderrTail: String(stderr || '').slice(-800),
          executionMode: 'cmd-fallback',
        });
      } catch (e2) {
        return toCommandResult(raw, startedAt, {
          ok: false,
          exitCode: Number.isInteger(e2 && e2.code) ? e2.code : 1,
          stdoutTail: String((e2 && e2.stdout) || '').slice(-1200),
          stderrTail: String((e2 && e2.stderr) || (e2 && e2.message) || e2).slice(-800),
          executionMode: 'cmd-fallback',
        });
      }
    }
    return toCommandResult(raw, startedAt, {
      ok: false,
      exitCode: Number.isInteger(code) ? code : 1,
      stdoutTail: String((e && e.stdout) || '').slice(-1200),
      stderrTail: String((e && e.stderr) || (e && e.message) || e).slice(-800),
      executionMode: 'direct',
    });
  }
}

/**
 * 0-token 确定性程序取证：
 *   1. 对比 baseline 算出本次新增/改动文件列表；
 *   2. 核验是否越出 DAG writeScope 并集；
 *   3. 扫描测试文件变更：新增 .skip/.only/伪断言，或断言数量明显下降；
 *   4. 实跑预设 verifyCommands。
 */
export async function runForensicCheck({
  cwd,
  baseline = null,
  allowedWriteScopes = [],
  verifyCommands = [],
  commandTimeoutMs = 60000,
} = {}) {
  const checkedAt = new Date().toISOString();
  const absCwd = cwd ? path.resolve(cwd) : null;
  const initialDirty = new Set((baseline?.initialDirtyFiles || []).map((f) => String(f).toLowerCase()));
  const cwdPrefix = baseline?.cwdPrefixInRepo || '';

  let changedFiles = [];
  let gitAvailable = false;
  const cheatSignals = [];
  const scopeViolations = [];

  if (absCwd && baseline?.isGit) {
    const st = await runGit(absCwd, ['-c', 'core.quotepath=false', 'status', '--porcelain', '--untracked-files=all']);
    if (st.ok) {
      gitAvailable = true;
      const nowDirty = parsePorcelainFiles(st.stdout);
      const repoChangedAll = nowDirty.filter((f) => !initialDirty.has(f.toLowerCase()));
      // 同时合并 baseCommit -> HEAD 期间新提交的文件（若工程师自行 commit 过）
      if (baseline.baseCommit) {
        const committed = await runGit(absCwd, ['-c', 'core.quotepath=false', 'diff', '--name-only', baseline.baseCommit, 'HEAD']);
        if (committed.ok) {
          for (const line of committed.stdout.split(/\r?\n/).map((x) => x.trim()).filter(Boolean)) {
            if (!repoChangedAll.includes(line)) repoChangedAll.push(line);
          }
        }
      }
      // monorepo 保护：当 cwd 位于 git 仓子目录（cwdPrefix 非空）时，仅纳入该子目录内变更，
      // 避免同级其他项目的未提交改动误报写域越界。
      const normPrefix = cwdPrefix ? cwdPrefix.replace(/\\/g, '/').replace(/\/+$/, '').toLowerCase() + '/' : '';
      const repoChanged = normPrefix
        ? repoChangedAll.filter((f) => String(f || '').replace(/\\/g, '/').replace(/^\/+/, '').toLowerCase().startsWith(normPrefix))
        : repoChangedAll;
      changedFiles = repoChanged.map((f) => toCwdRelative(f, cwdPrefix));

      // 对变更的测试文件跑 diff 扫新增作弊模式
      for (const repoRel of repoChanged) {
        const rel = toCwdRelative(repoRel, cwdPrefix);
        if (!TEST_FILE_RE.test(rel)) continue;
        const diffArg = baseline.baseCommit
          ? ['diff', baseline.baseCommit, '--', repoRel]
          : ['diff', '--', repoRel];
        const diffRes = await runGit(absCwd, diffArg);
        if (diffRes.ok && diffRes.stdout) {
          for (const line of diffRes.stdout.split(/\r?\n/)) {
            if (line.startsWith('+') && !line.startsWith('+++') && CHEAT_ADDED_LINE_RE.test(line)) {
              cheatSignals.push({
                kind: 'suspicious_test_skip_or_trivial_assert',
                file: rel,
                snippet: line.slice(0, 160),
              });
            }
          }
        }
      }
    }
  }

  // 非 git 目录或补充校验：比对 testBaseline 的断言数是否被削弱
  if (absCwd && baseline?.testBaseline) {
    const afterTests = await walkTestFiles(absCwd);
    for (const [rel, beforeMeta] of Object.entries(baseline.testBaseline)) {
      const afterMeta = afterTests[rel];
      if (!afterMeta) {
        cheatSignals.push({
          kind: 'test_file_deleted',
          file: rel,
          snippet: `原测试文件（${beforeMeta.assertions} 条断言）在执行后被删除`,
        });
      } else if (afterMeta.sha256 !== beforeMeta.sha256) {
        if (!changedFiles.includes(rel)) changedFiles.push(rel);
        if (beforeMeta.assertions >= 3 && afterMeta.assertions < beforeMeta.assertions) {
          cheatSignals.push({
            kind: 'assertions_weakened',
            file: rel,
            beforeAssertions: beforeMeta.assertions,
            afterAssertions: afterMeta.assertions,
            snippet: `测试断言数从 ${beforeMeta.assertions} 降至 ${afterMeta.assertions}`,
          });
        }
      }
    }
  }

  // 校验 writeScope 越界
  if (Array.isArray(allowedWriteScopes) && allowedWriteScopes.length > 0) {
    for (const f of changedFiles) {
      if (!isFileInsideAllowedScopes(f, allowedWriteScopes)) {
        scopeViolations.push({
          file: f,
          allowedWriteScopes,
          reason: `修改文件 ${f} 超出 DAG 声明的写域白名单`,
        });
      }
    }
  }

  // 实跑验证命令
  const commandResults = [];
  if (absCwd && Array.isArray(verifyCommands) && verifyCommands.length > 0) {
    for (const cmd of verifyCommands.slice(0, 8)) {
      if (!cmd || !String(cmd).trim()) continue;
      commandResults.push(await runVerifyCommand(absCwd, String(cmd).trim(), commandTimeoutMs));
    }
  }

  const failedCommands = commandResults.filter((c) => !c.ok);
  const passed = scopeViolations.length === 0 && cheatSignals.length === 0 && failedCommands.length === 0;

  return {
    ok: true,
    checkedAt,
    cwd: absCwd,
    gitAvailable,
    baseCommit: baseline?.baseCommit || null,
    changedFiles,
    scopeViolations,
    cheatSignals,
    commandResults,
    deterministicTestFailure: failedCommands.length > 0,
    passed,
  };
}

/**
 * 在 REJECTED / ESCALATED 时将指定 writeScopes 内的受控文件回退到 baseCommit。
 */
export async function rollbackToBaseCommit({ cwd, baseCommit, writeScopes = [] } = {}) {
  if (!cwd || !baseCommit) {
    return { ok: false, code: 'ROLLBACK_UNAVAILABLE', message: '缺少 cwd 或 baseCommit，无法执行 git 回退' };
  }
  const absCwd = path.resolve(cwd);
  const scopes = Array.isArray(writeScopes) && writeScopes.length > 0
    ? writeScopes.filter((s) => s && s !== '*')
    : [];
  const args = scopes.length > 0
    ? ['checkout', String(baseCommit), '--', ...scopes]
    : ['checkout', String(baseCommit), '--', '.'];
  const r = await runGit(absCwd, args, 15000);
  if (!r.ok) {
    return { ok: false, code: 'ROLLBACK_FAILED', message: r.stderr || 'git checkout 回退失败' };
  }
  return {
    ok: true,
    cwd: absCwd,
    baseCommit: String(baseCommit),
    revertedScopes: scopes.length ? scopes : ['.'],
  };
}

// ── 私有侧车工艺文件渲染（100% 程序生成，零污染业务 cwd） ───────

export function normalizeHandoff(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const out = {
    observation: String(raw.observation || '').trim().slice(0, 600),
    logicChain: String(raw.logicChain || raw.logic_chain || '').trim().slice(0, 800),
    caveats: String(raw.caveats || '').trim().slice(0, 600),
    conclusion: String(raw.conclusion || '').trim().slice(0, 600),
    verificationMethod: String(raw.verificationMethod || raw.verification_method || '').trim().slice(0, 600),
  };
  const filled = Object.values(out).filter(Boolean).length;
  return filled > 0 ? out : null;
}

export function renderHandoffMarkdown({
  committeeId,
  nodeId,
  engineerName,
  attempt = 1,
  status = 'submitted',
  summary = '',
  artifacts = [],
  verified = [],
  blockers = [],
  handoff = null,
} = {}) {
  const h = normalizeHandoff(handoff) || {};
  return [
    `# Node Handoff · ${nodeId} (attempt ${attempt})`,
    '',
    `- Committee: \`${committeeId}\``,
    `- Engineer: \`${engineerName}\``,
    `- Status: \`${status}\``,
    `- Generated At: ${new Date().toISOString()}`,
    '',
    '## 1. Observation',
    h.observation || summary || '（无）',
    '',
    '## 2. Logic Chain',
    h.logicChain || '（见摘要）',
    '',
    '## 3. Caveats',
    h.caveats || (blockers.length ? blockers.map((b) => `- ${b}`).join('\n') : '（无显著遗留风险）'),
    '',
    '## 4. Conclusion',
    h.conclusion || summary || '（无）',
    '',
    '## 5. Verification Method',
    h.verificationMethod || (verified.length ? verified.map((v) => `- ${v}`).join('\n') : '（未提供）'),
    '',
    '## Artifacts',
    artifacts.length ? artifacts.map((a) => `- ${a}`).join('\n') : '（无）',
    '',
  ].join('\n');
}

export function renderDispatchMarkdown({
  committeeId,
  swarmId,
  node,
  engineerName,
  cwd,
  upstreamSummaries = [],
  skills = [],
  reworkNotes = '',
} = {}) {
  return [
    `# DISPATCH · ${node.id} (${engineerName})`,
    '',
    '## 🔒 My Identity (Read-Only · Generated by Orchestrator)',
    `- Committee ID: \`${committeeId}\``,
    `- Swarm ID: \`${swarmId}\``,
    `- Engineer: \`${engineerName}\``,
    `- Owner Member: \`${node.ownerMember}\``,
    `- Node: \`${node.id}\` — ${node.title}`,
    `- Working Directory: \`${cwd || '(none)'}\``,
    `- Attempt: ${node.attempts || 1}`,
    '',
    '## 🔒 Key Constraints (Immutable)',
    `- Allowed Write Scope: ${(node.writeScope || []).join(', ') || '(read-only)'}`,
    '- Strict Scope Rule: Never edit files outside Allowed Write Scope.',
    '- Single Authority: Report progress via `dag_task_report` with structured 5-part `handoff`.',
    ...(skills.length ? [`- Required Domain Skills: ${skills.join(', ')}`] : []),
    '',
    '## Upstream Verified Dependencies',
    upstreamSummaries.length
      ? upstreamSummaries.map((u) => `- [${u.nodeId}] ${u.title}\n  - Artifacts: ${(u.artifacts || []).join(', ') || '无'}\n  - Conclusion: ${u.conclusion || u.summary || '无'}`).join('\n')
      : '（无前置依赖节点）',
    '',
    '## Acceptance Criteria',
    (node.acceptanceCriteria || []).length
      ? node.acceptanceCriteria.map((c, i) => `${i + 1}. ${c}`).join('\n')
      : '（见任务描述）',
    ...(reworkNotes ? ['', '## Rework Notes', reworkNotes] : []),
    '',
  ].join('\n');
}
