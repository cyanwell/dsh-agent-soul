/**
 * AgentSoul v4.0 (Wave 6 / W6-H) — Project Hooks Engine
 *
 * Implements deny-first project lifecycle hooks:
 *   - Supported events: pre-tool, post-tool, pre-commit, pre-review, post-wave
 *   - Project config loading (.agentsoul/harness.json) with camelCase / kebab-case mapping
 *   - Allowlist & trusted-registration enforcement for repository scripts
 *   - Hard timeout termination (with process-tree cleanup on Windows)
 *   - Built-in hooks: privacy-guard, scope-check, audit-receipt, review-gate
 *   - Recursion guard, minimized/sanitized JSON payloads, monotonic permission safety
 *   - Structured audit logging
 */

import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync, spawn } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { decodeOutput } from '../util/decode.mjs';
import {
  loadLocalPrivacyRules as fallbackLoadLocalPrivacyRules,
  scanAndSanitizeText as fallbackScanAndSanitizeText,
} from '../web/privacy-sanitizer.mjs';

export const HOOK_EVENTS = Object.freeze([
  'pre-tool',
  'post-tool',
  'pre-commit',
  'pre-review',
  'post-wave',
]);

const EVENT_ALIASES = Object.freeze({
  'pre-tool': 'pre-tool',
  preTool: 'pre-tool',
  pre_tool: 'pre-tool',
  'post-tool': 'post-tool',
  postTool: 'post-tool',
  post_tool: 'post-tool',
  'pre-commit': 'pre-commit',
  preCommit: 'pre-commit',
  pre_commit: 'pre-commit',
  'pre-review': 'pre-review',
  preReview: 'pre-review',
  pre_review: 'pre-review',
  'post-wave': 'post-wave',
  postWave: 'post-wave',
  post_wave: 'post-wave',
});

export const DEFAULT_HOOK_TIMEOUT_MS = 10_000;
export const MAX_HOOK_TIMEOUT_MS = 120_000;
export const DEFAULT_AUDIT_LIMIT = 500;
const HOOK_DEPTH_ENV = 'AGENT_SOUL_HOOK_DEPTH';
const MAX_PAYLOAD_STRING_LEN = 4096;

const SENSITIVE_KEY_RE = /(?:api[_-]?key|secret|token|password|passwd|authorization|cookie|private[_-]?key|credential)/i;

const FALLBACK_DEV_RESIDUAL_RE = /(?:\.bak.*$|^_?tmp[-_.].*$|^_(?:bloomtest|t3d)\.html$|\.log$|^config\.json$|^token\.txt$|\.tmp$|\.orig$|\.rej$|^~\$|^\._|\.swp$|\.swo$|\.DS_Store$|Thumbs\.db$)/i;

let _privacyGuardCache = null;

/**
 * Dynamically load `.githooks/privacy-guard.mjs` when available (dev repository),
 * falling back cleanly to `src/web/privacy-sanitizer.mjs` in packaged builds.
 */
export async function loadPrivacyScanner() {
  if (_privacyGuardCache) return _privacyGuardCache;

  const here = path.dirname(fileURLToPath(import.meta.url));
  const candidate = path.resolve(here, '..', '..', '.githooks', 'privacy-guard.mjs');
  if (fs.existsSync(candidate)) {
    try {
      const mod = await import(pathToFileURL(candidate).href);
      if (typeof mod.scanAndSanitizeText === 'function' && typeof mod.loadLocalPrivacyRules === 'function') {
        _privacyGuardCache = {
          source: 'privacy-guard',
          loadLocalPrivacyRules: mod.loadLocalPrivacyRules,
          scanAndSanitizeText: mod.scanAndSanitizeText,
          isForbiddenRepoPath: typeof mod.isForbiddenRepoPath === 'function'
            ? mod.isForbiddenRepoPath
            : fallbackIsForbiddenRepoPath,
          decodeForScan: typeof mod.decodeForScan === 'function'
            ? mod.decodeForScan
            : fallbackDecodeForScan,
          checkSelfTemplateContract: typeof mod.checkSelfTemplateContract === 'function'
            ? mod.checkSelfTemplateContract
            : () => [],
        };
        return _privacyGuardCache;
      }
    } catch {
      // Fallback below when dev hook module cannot be loaded in packaged runtime.
    }
  }

  _privacyGuardCache = {
    source: 'privacy-sanitizer',
    loadLocalPrivacyRules: fallbackLoadLocalPrivacyRules,
    scanAndSanitizeText: fallbackScanAndSanitizeText,
    isForbiddenRepoPath: fallbackIsForbiddenRepoPath,
    decodeForScan: fallbackDecodeForScan,
    checkSelfTemplateContract: () => [],
  };
  return _privacyGuardCache;
}

export function fallbackIsForbiddenRepoPath(relPath) {
  const norm = String(relPath || '').replace(/\\/g, '/');
  const parts = norm.split('/');
  const base = parts[parts.length - 1] || '';
  if (FALLBACK_DEV_RESIDUAL_RE.test(base)) return 'development residual / temporary file';
  if (/^(?:data|dist|node_modules|_deploy|_runtime|_verify|_selftest_logs|_forensics)\//.test(norm)) {
    return 'local runtime/build directory';
  }
  if (/^native\/_tc_/i.test(norm)) return 'temporary Rust toolchain copy';
  if (/^tools\/_?tmp/i.test(norm)) return 'temporary tools script';
  return null;
}

export function fallbackDecodeForScan(buf) {
  if (!Buffer.isBuffer(buf)) return { text: String(buf == null ? '' : buf), encoding: 'utf8' };
  if (buf.length >= 2 && buf[0] === 0xff && buf[1] === 0xfe) {
    return { text: buf.subarray(2).toString('utf16le'), encoding: 'utf16le' };
  }
  if (!buf.includes(0)) return { text: buf.toString('utf8'), encoding: 'utf8' };
  return null;
}

export function normalizeHookEvent(event) {
  if (typeof event !== 'string') return null;
  const key = event.trim();
  return EVENT_ALIASES[key] || null;
}

function clampTimeout(ms) {
  const n = Number(ms);
  if (!Number.isFinite(n) || n <= 0) return DEFAULT_HOOK_TIMEOUT_MS;
  return Math.min(Math.max(Math.floor(n), 50), MAX_HOOK_TIMEOUT_MS);
}

function normalizePosixRelPath(p) {
  return String(p || '').replace(/\\/g, '/').replace(/^\.\//, '');
}

function isPathInsideRoot(rootDir, targetPath) {
  if (!rootDir || !targetPath) return false;
  const resolvedRoot = path.resolve(rootDir);
  const resolvedTarget = path.resolve(rootDir, targetPath);
  const rel = path.relative(resolvedRoot, resolvedTarget);
  if (!rel || rel === '') return true;
  return !rel.startsWith('..') && !path.isAbsolute(rel);
}

/**
 * Minimize and redact payload sent to hook handlers / subprocesses.
 */
export function sanitizeHookPayload(value, depth = 0) {
  if (depth > 6) return '[truncated]';
  if (value === null || value === undefined) return value;
  if (typeof value === 'string') {
    if (value.length > MAX_PAYLOAD_STRING_LEN) {
      return value.slice(0, MAX_PAYLOAD_STRING_LEN) + `...[truncated:${value.length}]`;
    }
    return value;
  }
  if (typeof value === 'number' || typeof value === 'boolean') return value;
  if (Buffer.isBuffer(value)) return `[Buffer:${value.length}]`;
  if (Array.isArray(value)) {
    return value.slice(0, 100).map((item) => sanitizeHookPayload(item, depth + 1));
  }
  if (typeof value === 'object') {
    const out = {};
    const keys = Object.keys(value).slice(0, 100);
    for (const k of keys) {
      if (SENSITIVE_KEY_RE.test(k)) {
        out[k] = '[REDACTED]';
      } else {
        out[k] = sanitizeHookPayload(value[k], depth + 1);
      }
    }
    return out;
  }
  return String(value);
}

/**
 * Terminate a spawned child process (and its process tree on Windows) safely.
 */
function hardTerminateChild(child) {
  if (!child || child.exitCode !== null || child.killed) return;
  const pid = child.pid;
  if (process.platform === 'win32' && Number.isInteger(pid) && pid > 0) {
    try {
      execFileSync('taskkill', ['/PID', String(pid), '/T', '/F'], {
        stdio: 'ignore',
        windowsHide: true,
        timeout: 3000,
      });
      return;
    } catch {
      // Fallback to direct Node kill if taskkill failed or process already exited.
    }
  }
  try {
    child.kill('SIGKILL');
  } catch {
    try {
      child.kill();
    } catch {
      // Process already exited.
    }
  }
}

/**
 * Built-in privacy-guard hook.
 * Inspects provided text entries, inline files, or relative paths inside repoRoot.
 */
async function runBuiltinPrivacyGuard(context) {
  const scanner = await loadPrivacyScanner();
  const localRules = context.localRules || scanner.loadLocalPrivacyRules();
  const autoFix = Boolean(context.autoFix);
  const blockers = [];
  const fixedFiles = [];
  const repoRoot = context.repoRoot || null;

  const entries = [];
  if (Array.isArray(context.files)) {
    for (const item of context.files) {
      if (typeof item === 'string') {
        entries.push({ relPath: item, content: null });
      } else if (item && typeof item === 'object') {
        entries.push({
          relPath: String(item.path || item.relPath || 'unnamed'),
          content: item.content !== undefined ? item.content : null,
        });
      }
    }
  }
  if (typeof context.text === 'string') {
    entries.push({ relPath: String(context.file || 'inline-input'), content: context.text });
  }
  if (context.toolArgs && typeof context.toolArgs === 'object') {
    const serialized = JSON.stringify(context.toolArgs);
    if (serialized && serialized.length > 2) {
      entries.push({ relPath: `tool-args:${context.toolName || 'unknown'}`, content: serialized });
    }
  }

  for (const entry of entries) {
    const rel = normalizePosixRelPath(entry.relPath);
    const forbidden = scanner.isForbiddenRepoPath(rel);
    if (forbidden) {
      blockers.push({ file: rel, line: 0, kind: `Forbidden path (${forbidden})` });
      continue;
    }

    let text = null;
    let absPath = null;
    if (entry.content !== null && entry.content !== undefined) {
      if (Buffer.isBuffer(entry.content)) {
        const decoded = scanner.decodeForScan(entry.content);
        if (!decoded) continue;
        text = decoded.text;
      } else {
        text = String(entry.content);
      }
    } else if (repoRoot) {
      if (!isPathInsideRoot(repoRoot, rel)) {
        blockers.push({ file: rel, line: 0, kind: 'Path escapes repository root' });
        continue;
      }
      absPath = path.resolve(repoRoot, rel);
      if (!fs.existsSync(absPath)) continue;
      let st;
      try {
        st = fs.lstatSync(absPath);
      } catch (err) {
        blockers.push({ file: rel, line: 0, kind: `Stat failed: ${err.message}` });
        continue;
      }
      if (st.isSymbolicLink()) {
        blockers.push({ file: rel, line: 0, kind: 'Symlink not allowed in privacy check' });
        continue;
      }
      if (st.isDirectory()) continue;
      const buf = fs.readFileSync(absPath);
      const decoded = scanner.decodeForScan(buf);
      if (!decoded) continue;
      text = decoded.text;
    }

    if (text === null) continue;
    const res = scanner.scanAndSanitizeText(rel, text, localRules, {
      autoFix,
      skipUnknownQqCheck: Boolean(context.skipUnknownQqCheck),
    });

    for (const h of res.secretHits || []) blockers.push(h);
    for (const c of res.contractErrors || []) blockers.push({ file: rel, line: 1, kind: c });
    for (const u of res.unknownIdHits || []) blockers.push(u);

    if ((res.privacyHits || []).length > 0) {
      if (autoFix && res.changed && absPath) {
        const recheck = scanner.scanAndSanitizeText(rel, res.sanitized, localRules, {
          autoFix: false,
          skipUnknownQqCheck: Boolean(context.skipUnknownQqCheck),
        });
        if (recheck.privacyHits.length === 0 && recheck.secretHits.length === 0) {
          fs.writeFileSync(absPath, res.sanitized, 'utf8');
          fixedFiles.push(rel);
          continue;
        }
      }
      for (const h of res.privacyHits) blockers.push(h);
    }
  }

  if (blockers.length > 0) {
    return {
      decision: 'block',
      reason: `privacy-guard blocked with ${blockers.length} finding(s)`,
      details: {
        scanner: scanner.source,
        blockerCount: blockers.length,
        blockers: blockers.slice(0, 50),
      },
      mutatedSnapshot: fixedFiles.length > 0,
    };
  }

  return {
    decision: 'allow',
    reason: fixedFiles.length > 0
      ? `privacy-guard auto-sanitized ${fixedFiles.length} file(s); snapshot must be recomputed`
      : 'privacy-guard passed',
    details: {
      scanner: scanner.source,
      inspectedCount: entries.length,
      fixedFiles,
    },
    mutatedSnapshot: fixedFiles.length > 0,
  };
}

/**
 * Built-in scope-check hook: enforces monotonic write boundary.
 */
function runBuiltinScopeCheck(context) {
  const targets = [];
  if (typeof context.targetPath === 'string' && context.targetPath) targets.push(context.targetPath);
  if (Array.isArray(context.targetPaths)) {
    for (const p of context.targetPaths) {
      if (typeof p === 'string' && p) targets.push(p);
    }
  }
  if (!targets.length) {
    return { decision: 'allow', reason: 'no target paths to validate' };
  }

  const repoRoot = context.repoRoot || null;
  const allowedPaths = Array.isArray(context.allowedPaths)
    ? context.allowedPaths.map((p) => normalizePosixRelPath(p))
    : null;

  const violations = [];
  for (const t of targets) {
    const norm = normalizePosixRelPath(t);
    if (path.isAbsolute(t) && repoRoot && !isPathInsideRoot(repoRoot, t)) {
      violations.push({ path: t, reason: 'absolute path outside repository root' });
      continue;
    }
    if (norm.split('/').includes('..')) {
      violations.push({ path: t, reason: 'path traversal segment detected' });
      continue;
    }
    if (repoRoot && !isPathInsideRoot(repoRoot, norm)) {
      violations.push({ path: t, reason: 'escapes repository root' });
      continue;
    }
    if (allowedPaths && !allowedPaths.some((prefix) => norm === prefix || norm.startsWith(prefix.endsWith('/') ? prefix : `${prefix}/`))) {
      violations.push({ path: norm, reason: 'outside authorized write lease' });
    }
  }

  if (violations.length > 0) {
    return {
      decision: 'block',
      reason: `scope-check rejected ${violations.length} unauthorized path(s)`,
      details: { violations },
    };
  }
  return { decision: 'allow', reason: 'scope-check passed' };
}

/**
 * Built-in audit-receipt hook for post-tool observation (never retries original tool).
 */
function runBuiltinAuditReceipt(context) {
  const receiptDigest = crypto
    .createHash('sha256')
    .update(JSON.stringify(sanitizeHookPayload({
      toolName: context.toolName || null,
      callId: context.callId || null,
      ok: context.ok ?? null,
    })))
    .digest('hex')
    .slice(0, 16);

  return {
    decision: 'allow',
    reason: 'receipt recorded',
    details: { receiptDigest },
  };
}

/**
 * Built-in review-gate hook for pre-commit: verifies matching snapshot review receipt.
 */
function runBuiltinReviewGate(context) {
  const snapshotHash = context.snapshotHash || context.currentSnapshot || null;
  const receipt = context.reviewReceipt || null;
  if (!snapshotHash) {
    return {
      decision: 'block',
      reason: 'review-gate requires current snapshotHash',
      details: { action: 'compute_snapshot' },
    };
  }
  if (!receipt || receipt.passed !== true || receipt.snapshotHash !== snapshotHash) {
    return {
      decision: 'block',
      reason: 'missing or stale review receipt for current snapshot',
      details: {
        expectedSnapshot: snapshotHash,
        receiptSnapshot: receipt?.snapshotHash || null,
        action: 'queue_background_review',
      },
    };
  }
  if ((receipt.openP0 ?? 0) > 0 || (receipt.openP1 ?? 0) > 0) {
    return {
      decision: 'block',
      reason: 'review receipt still has open P0/P1 findings',
      details: { openP0: receipt.openP0 ?? 0, openP1: receipt.openP1 ?? 0 },
    };
  }
  return {
    decision: 'allow',
    reason: 'review-gate passed with matching snapshot receipt',
    details: { snapshotHash, receiptId: receipt.receiptId || null },
  };
}

export const BUILTIN_HOOKS = Object.freeze({
  'privacy-guard': Object.freeze({
    id: 'privacy-guard',
    kind: 'builtin',
    trusted: true,
    onFailure: 'block',
    timeoutMs: 15_000,
    handler: runBuiltinPrivacyGuard,
  }),
  'scope-check': Object.freeze({
    id: 'scope-check',
    kind: 'builtin',
    trusted: true,
    onFailure: 'block',
    timeoutMs: 5_000,
    handler: runBuiltinScopeCheck,
  }),
  'audit-receipt': Object.freeze({
    id: 'audit-receipt',
    kind: 'builtin',
    trusted: true,
    onFailure: 'warn',
    timeoutMs: 5_000,
    handler: runBuiltinAuditReceipt,
  }),
  'review-gate': Object.freeze({
    id: 'review-gate',
    kind: 'builtin',
    trusted: true,
    onFailure: 'block',
    timeoutMs: 5_000,
    handler: runBuiltinReviewGate,
  }),
});

/**
 * Load `.agentsoul/harness.json` configuration from a repository root.
 */
export function loadProjectHooksConfig(repoRoot, options = {}) {
  const configPath = options.configPath
    || (repoRoot ? path.join(repoRoot, '.agentsoul', 'harness.json') : null);

  const empty = {
    exists: false,
    configPath,
    version: 1,
    events: {
      'pre-tool': [],
      'post-tool': [],
      'pre-commit': [],
      'pre-review': [],
      'post-wave': [],
    },
    definitions: {},
    allowlist: null,
  };

  if (!configPath || !fs.existsSync(configPath)) return empty;

  const rawText = fs.readFileSync(configPath, 'utf8').replace(/^\uFEFF/, '');
  const parsed = JSON.parse(rawText);
  const coding = parsed?.coding || {};
  const hooksCfg = coding.hooks || parsed?.hooks || {};

  const events = {
    'pre-tool': [],
    'post-tool': [],
    'pre-commit': [],
    'pre-review': [],
    'post-wave': [],
  };

  for (const [k, v] of Object.entries(hooksCfg)) {
    const canonical = normalizeHookEvent(k);
    if (!canonical || !Array.isArray(v)) continue;
    for (const item of v) {
      if (typeof item === 'string' && item.trim()) {
        events[canonical].push(item.trim());
      } else if (item && typeof item === 'object' && typeof item.id === 'string') {
        events[canonical].push(item.id.trim());
        empty.definitions[item.id.trim()] = { ...item, id: item.id.trim(), event: canonical };
      }
    }
  }

  const extraDefs = coding.hookDefinitions || parsed?.hookDefinitions || {};
  if (extraDefs && typeof extraDefs === 'object') {
    for (const [id, def] of Object.entries(extraDefs)) {
      if (def && typeof def === 'object') {
        empty.definitions[id] = { ...def, id };
      }
    }
  }

  const allowlist = Array.isArray(coding.hookAllowlist)
    ? [...coding.hookAllowlist]
    : (Array.isArray(parsed?.hookAllowlist) ? [...parsed.hookAllowlist] : null);

  return {
    exists: true,
    configPath,
    version: parsed?.version ?? 1,
    events,
    definitions: empty.definitions,
    allowlist,
  };
}

/**
 * Execute an external script/command hook with strict timeout & process-tree cleanup.
 */
async function executeScriptHook(hookDef, payload, { repoRoot, timeoutMs, hookDepth }) {
  const effectiveTimeout = clampTimeout(timeoutMs ?? hookDef.timeoutMs);
  let command = hookDef.command;
  let args = Array.isArray(hookDef.args) ? [...hookDef.args] : [];

  if (hookDef.scriptPath) {
    if (!repoRoot) {
      return {
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut: false,
        reason: 'scriptPath requires repoRoot for containment verification',
      };
    }
    if (!isPathInsideRoot(repoRoot, hookDef.scriptPath)) {
      return {
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut: false,
        reason: `untrusted scriptPath escapes repoRoot: ${hookDef.scriptPath}`,
      };
    }
    const absScript = path.resolve(repoRoot, hookDef.scriptPath);
    if (!fs.existsSync(absScript)) {
      return {
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut: false,
        reason: `hook script not found: ${hookDef.scriptPath}`,
      };
    }
    let st;
    try {
      st = fs.lstatSync(absScript);
    } catch (err) {
      return {
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut: false,
        reason: `hook script stat failed: ${err.message}`,
      };
    }
    if (st.isSymbolicLink()) {
      return {
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut: false,
        reason: `symlink hook scripts are forbidden: ${hookDef.scriptPath}`,
      };
    }
    command = command || process.execPath;
    args = [absScript, ...args];
  }

  if (!command) {
    return {
      ok: false,
      decision: 'block',
      exitCode: -1,
      timedOut: false,
      reason: 'hook missing command or scriptPath',
    };
  }

  return new Promise((resolve) => {
    let settled = false;
    let timedOut = false;
    const stdoutChunks = [];
    const stderrChunks = [];
    const startedAt = Date.now();

    const childEnv = {
      ...process.env,
      [HOOK_DEPTH_ENV]: String(hookDepth + 1),
    };

    let child;
    try {
      child = spawn(command, args, {
        cwd: repoRoot || process.cwd(),
        env: childEnv,
        stdio: ['pipe', 'pipe', 'pipe'],
        shell: false,
        windowsHide: true,
      });
    } catch (err) {
      resolve({
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut: false,
        durationMs: Date.now() - startedAt,
        reason: `failed to spawn hook: ${err.message}`,
      });
      return;
    }

    const finish = (res) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      resolve({
        ...res,
        durationMs: Date.now() - startedAt,
      });
    };

    const timer = setTimeout(() => {
      timedOut = true;
      hardTerminateChild(child);
      finish({
        ok: false,
        decision: 'block',
        exitCode: null,
        timedOut: true,
        stdout: decodeOutput(Buffer.concat(stdoutChunks)).slice(0, 2048),
        stderr: decodeOutput(Buffer.concat(stderrChunks)).slice(0, 2048),
        reason: `hook timed out after ${effectiveTimeout}ms and was terminated`,
      });
    }, effectiveTimeout);

    child.stdout?.on('data', (chunk) => {
      if (stdoutChunks.length < 64) stdoutChunks.push(chunk);
    });
    child.stderr?.on('data', (chunk) => {
      if (stderrChunks.length < 64) stderrChunks.push(chunk);
    });

    child.on('error', (err) => {
      finish({
        ok: false,
        decision: 'block',
        exitCode: -1,
        timedOut,
        reason: `hook process error: ${err.message}`,
      });
    });

    child.on('close', (code) => {
      const stdout = decodeOutput(Buffer.concat(stdoutChunks)).trim();
      const stderr = decodeOutput(Buffer.concat(stderrChunks)).trim();

      let parsed = null;
      if (stdout) {
        try {
          parsed = JSON.parse(stdout);
        } catch {
          parsed = null;
        }
      }

      if (parsed && typeof parsed === 'object') {
        const d = parsed.decision === 'allow' || parsed.decision === 'warn' || parsed.decision === 'block'
          ? parsed.decision
          : (code === 0 ? 'allow' : 'block');
        finish({
          ok: code === 0 && d !== 'block',
          decision: d,
          exitCode: code,
          timedOut: false,
          reason: typeof parsed.reason === 'string' ? parsed.reason : (stderr || `exit ${code}`),
          details: parsed.details && typeof parsed.details === 'object' ? sanitizeHookPayload(parsed.details) : undefined,
          mutatedSnapshot: Boolean(parsed.mutatedSnapshot),
          stdout: stdout.slice(0, 2048),
          stderr: stderr.slice(0, 2048),
        });
        return;
      }

      const decision = code === 0 ? 'allow' : 'block';
      finish({
        ok: code === 0,
        decision,
        exitCode: code,
        timedOut: false,
        reason: code === 0 ? 'hook exited 0' : (stderr || stdout || `hook exited with code ${code}`),
        stdout: stdout.slice(0, 2048),
        stderr: stderr.slice(0, 2048),
      });
    });

    try {
      child.stdin?.end(JSON.stringify(payload));
    } catch {
      // Ignore EPIPE if process exited immediately.
    }
  });
}

/**
 * ProjectHooksEngine: manages registration, allowlist, execution, recursion protection, and audit logs.
 */
export class ProjectHooksEngine {
  constructor(options = {}) {
    this.repoRoot = options.repoRoot ? path.resolve(options.repoRoot) : null;
    this.defaultTimeoutMs = clampTimeout(options.defaultTimeoutMs ?? DEFAULT_HOOK_TIMEOUT_MS);
    this.auditLimit = Number.isInteger(options.auditLimit) && options.auditLimit > 0
      ? options.auditLimit
      : DEFAULT_AUDIT_LIMIT;
    this.auditFilePath = options.auditFilePath || null;

    this._definitions = new Map();
    this._eventBindings = new Map(HOOK_EVENTS.map((e) => [e, []]));
    this._allowlist = options.allowlist ? new Set(options.allowlist) : null;
    this._activeStack = new Set();
    this._auditLog = [];

    // Register built-in hooks by default
    for (const builtin of Object.values(BUILTIN_HOOKS)) {
      this._definitions.set(builtin.id, { ...builtin, enabled: true });
    }

    if (options.loadConfig !== false && this.repoRoot) {
      this.loadFromProjectConfig({ configPath: options.configPath });
    }
  }

  loadFromProjectConfig(options = {}) {
    const cfg = loadProjectHooksConfig(this.repoRoot, options);
    if (!cfg.exists) return cfg;

    if (Array.isArray(cfg.allowlist)) {
      this._allowlist = new Set([...cfg.allowlist, ...Object.keys(BUILTIN_HOOKS)]);
    }

    for (const [id, def] of Object.entries(cfg.definitions)) {
      this.registerHook({ ...def, id });
    }

    for (const event of HOOK_EVENTS) {
      const ids = cfg.events[event] || [];
      for (const id of ids) {
        this.bindHookToEvent(event, id);
      }
    }

    return cfg;
  }

  setAllowlist(ids) {
    this._allowlist = ids === null ? null : new Set(ids);
  }

  registerHook(def) {
    if (!def || typeof def.id !== 'string' || !def.id.trim()) {
      throw new Error('Hook definition requires a non-empty string id');
    }
    const id = def.id.trim();
    const kind = def.kind || (typeof def.handler === 'function' ? 'handler' : (def.scriptPath || def.command ? 'script' : 'builtin'));
    const normalized = {
      id,
      kind,
      trusted: Boolean(def.trusted),
      enabled: def.enabled !== false,
      onFailure: def.onFailure === 'warn' ? 'warn' : 'block',
      timeoutMs: clampTimeout(def.timeoutMs ?? this.defaultTimeoutMs),
      command: def.command || null,
      args: Array.isArray(def.args) ? [...def.args] : [],
      scriptPath: def.scriptPath || null,
      handler: typeof def.handler === 'function' ? def.handler : null,
      description: typeof def.description === 'string' ? def.description : '',
    };

    this._definitions.set(id, normalized);

    if (def.event) {
      this.bindHookToEvent(def.event, id);
    }
    if (Array.isArray(def.events)) {
      for (const ev of def.events) this.bindHookToEvent(ev, id);
    }
    return normalized;
  }

  unregisterHook(id) {
    this._definitions.delete(id);
    for (const list of this._eventBindings.values()) {
      const idx = list.indexOf(id);
      if (idx >= 0) list.splice(idx, 1);
    }
  }

  bindHookToEvent(event, hookId) {
    const canonical = normalizeHookEvent(event);
    if (!canonical) throw new Error(`Unsupported hook event: ${event}`);
    const list = this._eventBindings.get(canonical);
    if (!list.includes(hookId)) list.push(hookId);
  }

  listHooks(event = null) {
    if (event) {
      const canonical = normalizeHookEvent(event);
      if (!canonical) return [];
      return (this._eventBindings.get(canonical) || [])
        .map((id) => this._definitions.get(id))
        .filter(Boolean)
        .map((d) => ({ ...d, handler: undefined }));
    }
    return Array.from(this._definitions.values()).map((d) => ({ ...d, handler: undefined }));
  }

  _isAllowed(hookDef) {
    if (hookDef.kind === 'builtin') return true;
    if (this._allowlist && !this._allowlist.has(hookDef.id)) {
      return false;
    }
    if (hookDef.kind === 'script' && !hookDef.trusted) {
      return false;
    }
    return true;
  }

  _recordAudit(entry) {
    this._auditLog.push(entry);
    if (this._auditLog.length > this.auditLimit) {
      this._auditLog.splice(0, this._auditLog.length - this.auditLimit);
    }
    if (this.auditFilePath) {
      try {
        fs.mkdirSync(path.dirname(this.auditFilePath), { recursive: true });
        fs.appendFileSync(this.auditFilePath, JSON.stringify(entry) + '\n', 'utf8');
      } catch {
        // Audit file persistence failure should not mask primary decision.
      }
    }
  }

  getAuditLog(filter = {}) {
    return this._auditLog.filter((item) => {
      if (filter.event && item.event !== normalizeHookEvent(filter.event)) return false;
      if (filter.decision && item.decision !== filter.decision) return false;
      if (filter.hookId && !item.results.some((r) => r.hookId === filter.hookId)) return false;
      return true;
    });
  }

  clearAuditLog() {
    this._auditLog = [];
  }

  async _runSingleHook(hookDef, canonicalEvent, context, options = {}) {
    const startedAt = Date.now();
    const isPostTool = canonicalEvent === 'post-tool';
    const currentEnvDepth = Number(process.env[HOOK_DEPTH_ENV] || 0);

    // Recursion prevention (both in-process & cross-process)
    if (currentEnvDepth > 0 || this._activeStack.has(hookDef.id) || this._activeStack.size > 0) {
      return {
        hookId: hookDef.id,
        event: canonicalEvent,
        decision: 'block',
        timedOut: false,
        durationMs: Date.now() - startedAt,
        reason: 'recursive hook invocation is forbidden',
        recursiveBlocked: true,
        mutatedSnapshot: false,
      };
    }

    if (!hookDef.enabled) {
      return {
        hookId: hookDef.id,
        event: canonicalEvent,
        decision: 'allow',
        skipped: true,
        timedOut: false,
        durationMs: 0,
        reason: 'hook disabled',
        mutatedSnapshot: false,
      };
    }

    if (!this._isAllowed(hookDef)) {
      return {
        hookId: hookDef.id,
        event: canonicalEvent,
        decision: 'block',
        timedOut: false,
        durationMs: Date.now() - startedAt,
        reason: `hook "${hookDef.id}" rejected by allowlist or untrusted registration`,
        mutatedSnapshot: false,
      };
    }

    const sanitizedPayload = sanitizeHookPayload({
      event: canonicalEvent,
      hookId: hookDef.id,
      toolName: context.toolName || null,
      callId: context.callId || null,
      snapshotHash: context.snapshotHash || null,
      files: Array.isArray(context.files)
        ? context.files.map((f) => (typeof f === 'string' ? f : f?.path || 'unnamed'))
        : undefined,
      targetPath: context.targetPath || undefined,
      targetPaths: context.targetPaths || undefined,
      metadata: context.metadata || undefined,
    });

    this._activeStack.add(hookDef.id);
    try {
      let rawResult;
      const effectiveTimeout = clampTimeout(options.timeoutMs ?? hookDef.timeoutMs ?? this.defaultTimeoutMs);

      if (hookDef.kind === 'builtin' || hookDef.kind === 'handler') {
        if (typeof hookDef.handler !== 'function') {
          rawResult = { decision: 'block', reason: `hook "${hookDef.id}" missing handler` };
        } else {
          const handlerContext = {
            ...context,
            event: canonicalEvent,
            repoRoot: context.repoRoot || this.repoRoot,
            sanitizedPayload,
          };
          rawResult = await runWithTimeout(
            () => Promise.resolve(hookDef.handler(handlerContext)),
            effectiveTimeout,
          );
        }
      } else {
        rawResult = await executeScriptHook(hookDef, sanitizedPayload, {
          repoRoot: context.repoRoot || this.repoRoot,
          timeoutMs: effectiveTimeout,
          hookDepth: currentEnvDepth,
        });
      }

      // Enforce monotonic safety: extract only whitelisted decision fields,
      // never allow hooks to grant/widen permissions.
      let decision = rawResult?.decision;
      if (decision !== 'allow' && decision !== 'warn' && decision !== 'block') {
        decision = 'block';
      }

      const timedOut = Boolean(rawResult?.timedOut);
      // Pre-tool / pre-commit / pre-review timeouts are always hard blocks.
      if (timedOut && !isPostTool) {
        decision = 'block';
      } else if (decision === 'block' && hookDef.onFailure === 'warn' && !timedOut && !isMandatoryGuard(hookDef.id)) {
        decision = 'warn';
      }

      return {
        hookId: hookDef.id,
        event: canonicalEvent,
        decision,
        exitCode: rawResult?.exitCode ?? (decision === 'block' ? 1 : 0),
        timedOut,
        durationMs: rawResult?.durationMs ?? (Date.now() - startedAt),
        reason: typeof rawResult?.reason === 'string' ? rawResult.reason : '',
        details: rawResult?.details,
        mutatedSnapshot: Boolean(rawResult?.mutatedSnapshot),
      };
    } catch (err) {
      const isTimeout = Boolean(err && err.code === 'HOOK_TIMEOUT');
      const decision = (!isTimeout && hookDef.onFailure === 'warn' && !isMandatoryGuard(hookDef.id))
        ? 'warn'
        : 'block';
      return {
        hookId: hookDef.id,
        event: canonicalEvent,
        decision,
        exitCode: -1,
        timedOut: isTimeout,
        durationMs: Date.now() - startedAt,
        reason: err?.message || 'hook threw an unexpected error',
        mutatedSnapshot: false,
      };
    } finally {
      this._activeStack.delete(hookDef.id);
    }
  }

  /**
   * Run all hooks bound to a lifecycle event with deny-first semantics.
   */
  async runEvent(event, context = {}, options = {}) {
    const canonical = normalizeHookEvent(event);
    if (!canonical) {
      throw new Error(`Unsupported hook event: ${event}`);
    }

    const hookIds = Array.isArray(options.hookIds)
      ? options.hookIds
      : [...(this._eventBindings.get(canonical) || [])];

    const isPostTool = canonical === 'post-tool';
    const results = [];
    const warnings = [];
    let finalDecision = 'allow';
    let blockedBy = null;
    let snapshotInvalidated = false;

    for (const id of hookIds) {
      const def = this._definitions.get(id);
      if (!def) {
        const missingResult = {
          hookId: id,
          event: canonical,
          decision: 'block',
          timedOut: false,
          durationMs: 0,
          reason: `hook "${id}" is not registered`,
          mutatedSnapshot: false,
        };
        results.push(missingResult);
        finalDecision = 'block';
        blockedBy = blockedBy || id;
        if (!isPostTool && options.failFast !== false) break;
        continue;
      }

      const res = await this._runSingleHook(def, canonical, context, options);
      results.push(res);

      if (res.mutatedSnapshot) {
        snapshotInvalidated = true;
      }

      if (res.decision === 'warn') {
        warnings.push({ hookId: id, reason: res.reason });
        if (finalDecision === 'allow') finalDecision = 'warn';
      } else if (res.decision === 'block') {
        finalDecision = 'block';
        blockedBy = blockedBy || id;
        if (!isPostTool && options.failFast !== false) break;
      }
    }

    const auditId = `hook_${crypto.randomUUID().slice(0, 12)}`;
    const outcome = {
      auditId,
      event: canonical,
      decision: finalDecision,
      allowed: finalDecision !== 'block',
      blockedBy,
      warnings,
      results,
      sideEffectPreserved: isPostTool,
      retryTool: false,
      snapshotInvalidated,
      timestamp: new Date().toISOString(),
    };

    this._recordAudit(outcome);
    return outcome;
  }

  /**
   * Controlled single-hook test execution (for settings / diagnostics UI).
   */
  async testHook(hookId, mockContext = {}, options = {}) {
    const def = this._definitions.get(hookId);
    if (!def) {
      return {
        ok: false,
        hookId,
        decision: 'block',
        reason: `hook "${hookId}" not found`,
      };
    }
    const event = normalizeHookEvent(options.event || 'pre-tool') || 'pre-tool';
    const res = await this._runSingleHook(def, event, mockContext, options);
    return {
      ok: res.decision !== 'block',
      ...res,
    };
  }
}

function isMandatoryGuard(hookId) {
  return hookId === 'privacy-guard' || hookId === 'scope-check' || hookId === 'review-gate';
}

function runWithTimeout(fn, timeoutMs) {
  return new Promise((resolve, reject) => {
    let settled = false;
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      const err = new Error(`hook handler timed out after ${timeoutMs}ms`);
      err.code = 'HOOK_TIMEOUT';
      reject(err);
    }, timeoutMs);

    Promise.resolve()
      .then(fn)
      .then(
        (val) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          resolve(val);
        },
        (err) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          reject(err);
        },
      );
  });
}

export function createProjectHooksEngine(options = {}) {
  return new ProjectHooksEngine(options);
}
