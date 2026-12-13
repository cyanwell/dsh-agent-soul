// src/harness/coding-http.mjs
// AgentSoul v4 Wave 6.5 — Codex-style Coding Control Plane & Engineering Runs HTTP Routes
//
// 路由清单（仅允许本机回环；写操作强制 fail-closed 鉴权与只读门禁；默认仅返回脱敏聚合信息）：
//   GET  /api/coding/config                   查询 Codex 风格编码与自动审查配置
//   PUT  /api/coding/config                   更新编码与自动审查配置（支持 expectedRevision 乐观锁）
//   POST /api/coding/config                   同 PUT（兼容部分客户端）
//   GET  /api/coding/hooks                    查询生命周期钩子清单（仅脱敏元数据）
//   POST /api/coding/hooks                    更新钩子启用态或超时配置
//   POST /api/coding/hooks/test               受控测试运行指定钩子
//   GET  /api/coding/review/runs              查询代码审查历史摘要列表
//   GET  /api/coding/review/runs/:id          查询单次审查脱敏报告
//   POST /api/coding/review/trigger           触发代码审查（支持幂等键）
//   GET  /api/coding/git/status               查询脱敏 Git 仓库状态与提交策略
//   GET  /api/coding/worktrees                查询隔离 Worktree 状态卡片列表（脱敏相对标识）
//   POST /api/coding/worktrees                按受控参数创建隔离 Worktree
//   POST /api/coding/worktrees/:id/cleanup    安全回收 Worktree（锁定保护）
//   POST /api/coding/worktrees/:id/integrate  受控整合 Worktree
//   DELETE /api/coding/worktrees/:id          安全回收 Worktree 别名
//   GET  /api/coding/runs                     查询工程任务列表
//   POST /api/coding/runs                     创建工程任务（含 DS9 RunStep 结构）
//   GET  /api/coding/runs/:id                 查询单个工程任务快照
//   POST /api/coding/runs/:id/pause           暂停工程任务
//   POST /api/coding/runs/:id/resume          恢复工程任务
//   POST /api/coding/runs/:id/abort           中止工程任务

import crypto from 'node:crypto';
import { readonlyEnabled } from '../security/write-manifest.mjs';

const MAX_BODY_BYTES = 256 * 1024;
const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1', '::ffff:7f00:1', 'localhost']);
const FORBIDDEN_KEYS = new Set(['__proto__', 'constructor', 'prototype']);
const SAFE_ID_RE = /^[A-Za-z0-9][A-Za-z0-9._-]{0,79}$/;
const SAFE_BRANCH_RE = /^[A-Za-z0-9][A-Za-z0-9._/-]{0,119}$/;
const VALID_SEVERITIES = new Set(['P0', 'P1', 'P2', 'P3']);
const VALID_TRIGGERS = new Set(['onPrUpdate', 'beforeGitCommit', 'afterWaveComplete']);
const VALID_HOOK_LIFECYCLES = new Set(['pre-commit', 'post-edit', 'pre-review', 'post-wave', 'pre-push']);
const VALID_WORKTREE_POLICIES = new Set(['isolated', 'shared', 'ask']);
const VALID_RUN_STEP_STATUSES = new Set([
  'pending',
  'running',
  'waiting_lock',
  'verifying',
  'blocked',
  'done',
  'failed',
]);

export const CODING_READ_ROUTES = Object.freeze([
  '/api/coding/config',
  '/api/coding/hooks',
  '/api/coding/review/runs',
  '/api/coding/git/status',
  '/api/coding/worktrees',
  '/api/coding/runs',
]);

export const CODING_WRITE_ROUTES = Object.freeze({
  'PUT /api/coding/config': '更新 Codex 风格编码与自动审查配置',
  'POST /api/coding/config': '更新 Codex 风格编码与自动审查配置',
  'POST /api/coding/hooks': '更新编码生命周期钩子配置',
  'POST /api/coding/hooks/test': '受控测试运行编码生命周期钩子',
  'POST /api/coding/review/trigger': '触发独立代码审查任务',
  'POST /api/coding/worktrees': '创建隔离工程 Worktree',
  'POST /api/coding/worktrees/:id/cleanup': '安全回收工程 Worktree',
  'POST /api/coding/worktrees/:id/integrate': '整合工程 Worktree 变更',
  'DELETE /api/coding/worktrees/:id': '安全回收工程 Worktree',
  'POST /api/coding/runs': '创建持久工程运行任务',
  'POST /api/coding/runs/:id/pause': '暂停工程运行任务',
  'POST /api/coding/runs/:id/resume': '恢复工程运行任务',
  'POST /api/coding/runs/:id/abort': '级联中止工程运行任务',
});

export const DEFAULT_CODING_CONFIG = Object.freeze({
  revision: 1,
  preferences: {
    worktreePolicy: 'isolated',
    autoSaveCheckpoint: true,
    maxConcurrentSubtasks: 4,
    commandTimeoutMs: 60000,
    compactFindingsView: false,
    gitCommitTemplate: 'feat(scope): summary',
    requireCleanTreeBeforeMerge: true,
  },
  review: {
    autoReview: true,
    reviewModel: 'independent-default',
    reviewPreset: 'Engineering Reviewer',
    triggers: {
      onPrUpdate: true,
      beforeGitCommit: true,
      afterWaveComplete: true,
    },
    reviewUntilClean: false,
    blockingSeverities: ['P0', 'P1'],
    maxFixRounds: 5,
  },
});

const DEFAULT_HOOKS = Object.freeze([
  {
    id: 'privacy-preflight',
    name: 'Privacy & Secret Preflight',
    lifecycle: 'pre-commit',
    enabled: true,
    trusted: true,
    timeoutMs: 15000,
    lastRunAt: null,
    lastStatus: 'idle',
    summary: '检查暂存变更是否含密钥、本机路径或个人标识',
  },
  {
    id: 'syntax-verify',
    name: 'Module Syntax Check',
    lifecycle: 'post-edit',
    enabled: true,
    trusted: true,
    timeoutMs: 10000,
    lastRunAt: null,
    lastStatus: 'idle',
    summary: '编辑后执行轻量语法完整性校验',
  },
  {
    id: 'independent-review-gate',
    name: 'Independent Review Gate',
    lifecycle: 'post-wave',
    enabled: true,
    trusted: true,
    timeoutMs: 120000,
    lastRunAt: null,
    lastStatus: 'idle',
    summary: 'Wave 完成后触发独立代码审查门禁',
  },
]);

function isPlainObject(v) {
  return Boolean(v) && typeof v === 'object' && !Array.isArray(v);
}

function hasDangerousKey(obj, depth = 0) {
  if (!obj || typeof obj !== 'object' || depth > 8) return false;
  if (Array.isArray(obj)) return obj.some((x) => hasDangerousKey(x, depth + 1));
  for (const k of Object.keys(obj)) {
    if (FORBIDDEN_KEYS.has(k)) return true;
    if (hasDangerousKey(obj[k], depth + 1)) return true;
  }
  return false;
}

function cloneJson(v) {
  return JSON.parse(JSON.stringify(v));
}

function sanitizeDisplayText(val, maxLen = 240) {
  if (val == null) return '';
  let s = String(val);
  // 抹除潜在绝对路径与凭据片段，确保默认只返脱敏聚合信息
  s = s.replace(/[A-Za-z]:[\\/][^\s"'`<>|]+/g, '<PATH>');
  s = s.replace(/(?:^|[\s"'`(=:])(\/(?:Users|home|root|etc|var|opt|mnt)\/[^\s"'`<>|]+)/g, ' <PATH>');
  s = s.replace(/\b(?:sk-[A-Za-z0-9_-]{12,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[0-9A-Z]{16})\b/g, '[REDACTED]');
  s = s.replace(/https?:\/\/[^/\s:@]+:[^/\s@]+@/gi, 'https://[REDACTED]@');
  if (s.length > maxLen) s = s.slice(0, maxLen) + '…';
  return s;
}

function sanitizeRelPath(p) {
  const raw = String(p || '').trim().replace(/\\/g, '/');
  if (!raw) return '';
  if (/^[A-Za-z]:\//.test(raw) || raw.startsWith('/')) return '<PATH>';
  const parts = raw.split('/').filter((seg) => seg && seg !== '.');
  if (parts.some((seg) => seg === '..')) return '<PATH>';
  return parts.join('/');
}

function defaultIsLoopbackReq(req) {
  const addr = String((req && req.socket && req.socket.remoteAddress) || '').trim().toLowerCase();
  if (!addr) return true;
  return LOOPBACK_ADDRS.has(addr) || addr.startsWith('127.');
}

function checkWriteAuth(req, url, deps) {
  if (!deps || typeof deps !== 'object') return false;
  if (typeof deps.checkAuth === 'function') return Boolean(deps.checkAuth(req, url));
  if (typeof deps.requireAuth === 'function') return Boolean(deps.requireAuth(req, url));
  if (deps.auth && typeof deps.auth.ok === 'function') return Boolean(deps.auth.ok(req, url));
  return false;
}

function isReadonlyMode(deps) {
  if (deps && typeof deps.isReadonly === 'function') return Boolean(deps.isReadonly());
  return readonlyEnabled();
}

function sendJson(res, code, obj, isHead = false) {
  if (!res || res.writableEnded || res.headersSent) return;
  const body = JSON.stringify(obj);
  res.writeHead(code, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(body),
    'Cache-Control': 'no-store',
  });
  if (isHead || res.__isHead) res.end();
  else res.end(body);
}

function sendReadonlyRejection(res, action) {
  sendJson(res, 403, {
    ok: false,
    status: 'rejected',
    reason: 'UNAVAILABLE',
    code: 'SOUL_READONLY',
    action,
    error: '只读模式禁止执行编码写操作',
  });
}

function readJsonBody(req, maxBytes = MAX_BODY_BYTES) {
  return new Promise((resolve, reject) => {
    if (req && isPlainObject(req._parsedBody)) {
      return resolve(req._parsedBody);
    }
    const chunks = [];
    let total = 0;
    let settled = false;
    req.on('data', (chunk) => {
      if (settled) return;
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk));
      total += buf.length;
      if (total > maxBytes) {
        settled = true;
        const err = new Error('请求体超过上限（256KB）');
        err.statusCode = 413;
        reject(err);
        try { req.destroy(); } catch {}
        return;
      }
      chunks.push(buf);
    });
    req.on('end', () => {
      if (settled) return;
      settled = true;
      if (!total) return resolve({});
      try {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        if (!isPlainObject(parsed)) {
          const err = new Error('请求体必须是 JSON 对象');
          err.statusCode = 400;
          return reject(err);
        }
        resolve(parsed);
      } catch {
        const err = new Error('JSON 解析失败');
        err.statusCode = 400;
        reject(err);
      }
    });
    req.on('error', (err) => {
      if (!settled) {
        settled = true;
        reject(err);
      }
    });
  });
}

export function isCodingApiPath(pathname) {
  const p = String(pathname || '').split('?')[0];
  return p === '/api/coding' || p.startsWith('/api/coding/');
}

function validateConfigPatch(patch, currentConfig) {
  if (!isPlainObject(patch)) {
    return { ok: false, error: '配置补丁必须是 JSON 对象' };
  }
  const next = cloneJson(currentConfig);

  if (patch.expectedRevision !== undefined) {
    const exp = Number(patch.expectedRevision);
    if (!Number.isInteger(exp) || exp < 1) {
      return { ok: false, status: 400, error: 'expectedRevision 必须为正整数' };
    }
    if (exp !== currentConfig.revision) {
      return {
        ok: false,
        status: 409,
        code: 'REVISION_CONFLICT',
        error: `配置版本冲突：期望 ${exp}，当前 ${currentConfig.revision}`,
      };
    }
  }

  if (patch.preferences !== undefined) {
    if (!isPlainObject(patch.preferences)) {
      return { ok: false, status: 400, error: 'preferences 必须是对象' };
    }
    const p = patch.preferences;
    if (p.worktreePolicy !== undefined) {
      const wp = String(p.worktreePolicy).trim();
      if (!VALID_WORKTREE_POLICIES.has(wp)) {
        return { ok: false, status: 400, error: 'worktreePolicy 仅支持 isolated / shared / ask' };
      }
      next.preferences.worktreePolicy = wp;
    }
    if (p.autoSaveCheckpoint !== undefined) {
      if (typeof p.autoSaveCheckpoint !== 'boolean') {
        return { ok: false, status: 400, error: 'autoSaveCheckpoint 必须是布尔值' };
      }
      next.preferences.autoSaveCheckpoint = p.autoSaveCheckpoint;
    }
    if (p.maxConcurrentSubtasks !== undefined) {
      const n = Number(p.maxConcurrentSubtasks);
      if (!Number.isInteger(n) || n < 1 || n > 16) {
        return { ok: false, status: 400, error: 'maxConcurrentSubtasks 必须为 1–16 的整数' };
      }
      next.preferences.maxConcurrentSubtasks = n;
    }
    if (p.commandTimeoutMs !== undefined) {
      const t = Number(p.commandTimeoutMs);
      if (!Number.isInteger(t) || t < 1000 || t > 600000) {
        return { ok: false, status: 400, error: 'commandTimeoutMs 必须为 1000–600000 的整数' };
      }
      next.preferences.commandTimeoutMs = t;
    }
    if (p.compactFindingsView !== undefined) {
      if (typeof p.compactFindingsView !== 'boolean') {
        return { ok: false, status: 400, error: 'compactFindingsView 必须是布尔值' };
      }
      next.preferences.compactFindingsView = p.compactFindingsView;
    }
    if (p.gitCommitTemplate !== undefined) {
      if (typeof p.gitCommitTemplate !== 'string' || p.gitCommitTemplate.length > 200) {
        return { ok: false, status: 400, error: 'gitCommitTemplate 必须为不超过 200 字符的字符串' };
      }
      next.preferences.gitCommitTemplate = sanitizeDisplayText(p.gitCommitTemplate, 200);
    }
    if (p.requireCleanTreeBeforeMerge !== undefined) {
      if (typeof p.requireCleanTreeBeforeMerge !== 'boolean') {
        return { ok: false, status: 400, error: 'requireCleanTreeBeforeMerge 必须是布尔值' };
      }
      next.preferences.requireCleanTreeBeforeMerge = p.requireCleanTreeBeforeMerge;
    }
  }

  if (patch.review !== undefined) {
    if (!isPlainObject(patch.review)) {
      return { ok: false, status: 400, error: 'review 必须是对象' };
    }
    const r = patch.review;
    if (r.autoReview !== undefined) {
      if (typeof r.autoReview !== 'boolean') {
        return { ok: false, status: 400, error: 'review.autoReview 必须是布尔值' };
      }
      next.review.autoReview = r.autoReview;
    }
    if (r.reviewModel !== undefined) {
      const m = String(r.reviewModel || '').trim();
      if (!m || m.length > 100) {
        return { ok: false, status: 400, error: 'review.reviewModel 不能为空且不超过 100 字符' };
      }
      next.review.reviewModel = sanitizeDisplayText(m, 100);
    }
    if (r.reviewPreset !== undefined) {
      const pr = String(r.reviewPreset || '').trim();
      if (!pr || pr.length > 100) {
        return { ok: false, status: 400, error: 'review.reviewPreset 不能为空且不超过 100 字符' };
      }
      next.review.reviewPreset = sanitizeDisplayText(pr, 100);
    }
    if (r.triggers !== undefined) {
      if (!isPlainObject(r.triggers)) {
        return { ok: false, status: 400, error: 'review.triggers 必须是对象' };
      }
      for (const [k, v] of Object.entries(r.triggers)) {
        if (!VALID_TRIGGERS.has(k)) {
          return { ok: false, status: 400, error: `不支持的审查触发条件: ${k}` };
        }
        if (typeof v !== 'boolean') {
          return { ok: false, status: 400, error: `review.triggers.${k} 必须是布尔值` };
        }
        next.review.triggers[k] = v;
      }
    }
    if (r.reviewUntilClean !== undefined) {
      if (typeof r.reviewUntilClean !== 'boolean') {
        return { ok: false, status: 400, error: 'review.reviewUntilClean 必须是布尔值' };
      }
      next.review.reviewUntilClean = r.reviewUntilClean;
    }
    if (r.blockingSeverities !== undefined) {
      if (!Array.isArray(r.blockingSeverities)) {
        return { ok: false, status: 400, error: 'review.blockingSeverities 必须是数组' };
      }
      const dedup = [];
      for (const sev of r.blockingSeverities) {
        const s = String(sev || '').trim().toUpperCase();
        if (!VALID_SEVERITIES.has(s)) {
          return { ok: false, status: 400, error: `非法阻断级别: ${sev}` };
        }
        if (!dedup.includes(s)) dedup.push(s);
      }
      next.review.blockingSeverities = dedup;
    }
    if (r.maxFixRounds !== undefined) {
      const rounds = Number(r.maxFixRounds);
      if (!Number.isInteger(rounds) || rounds < 1 || rounds > 20) {
        return { ok: false, status: 400, error: 'review.maxFixRounds 必须为 1–20 的整数' };
      }
      next.review.maxFixRounds = rounds;
    }
  }

  next.revision = currentConfig.revision + 1;
  return { ok: true, config: next };
}

function sanitizeWorktreeView(wt) {
  return {
    id: String(wt.id || ''),
    taskId: wt.taskId ? String(wt.taskId) : null,
    branch: sanitizeDisplayText(wt.branch || 'detached', 120),
    baseRef: sanitizeDisplayText(wt.baseRef || 'main', 120),
    workspaceRel: sanitizeRelPath(wt.workspaceRel || `worktrees/${wt.id || 'unknown'}`),
    dirty: Boolean(wt.dirty),
    locked: Boolean(wt.locked),
    lockReason: wt.lockReason ? sanitizeDisplayText(wt.lockReason, 120) : null,
    diskBytes: Number.isFinite(Number(wt.diskBytes)) && Number(wt.diskBytes) >= 0 ? Number(wt.diskBytes) : 0,
    status: String(wt.status || 'active'),
    createdAt: Number(wt.createdAt) || 0,
    updatedAt: Number(wt.updatedAt) || 0,
  };
}

function sanitizeReviewRunView(run) {
  const counts = run.counts || {};
  const findings = Array.isArray(run.findings)
    ? run.findings.slice(0, 50).map((f) => ({
      id: String(f.id || ''),
      severity: VALID_SEVERITIES.has(String(f.severity || '').toUpperCase())
        ? String(f.severity).toUpperCase()
        : 'P2',
      file: sanitizeRelPath(f.file || ''),
      line: Number.isInteger(Number(f.line)) ? Number(f.line) : null,
      title: sanitizeDisplayText(f.title || '', 160),
      status: String(f.status || 'open'),
    }))
    : [];
  return {
    id: String(run.id || ''),
    trigger: String(run.trigger || 'manual'),
    preset: sanitizeDisplayText(run.preset || 'Engineering Reviewer', 100),
    model: sanitizeDisplayText(run.model || 'independent-default', 100),
    targetRef: sanitizeDisplayText(run.targetRef || 'HEAD', 120),
    status: String(run.status || 'completed'),
    round: Number(run.round) || 1,
    maxRounds: Number(run.maxRounds) || 5,
    reviewUntilClean: Boolean(run.reviewUntilClean),
    counts: {
      P0: Number(counts.P0) || 0,
      P1: Number(counts.P1) || 0,
      P2: Number(counts.P2) || 0,
      P3: Number(counts.P3) || 0,
    },
    blocking: Boolean(run.blocking),
    findingsCount: findings.length,
    findings,
    startedAt: Number(run.startedAt) || 0,
    finishedAt: run.finishedAt ? Number(run.finishedAt) : null,
  };
}

function sanitizeRunStep(step, idx) {
  const status = VALID_RUN_STEP_STATUSES.has(step.status) ? step.status : 'pending';
  return {
    stepId: String(step.stepId || `step-${idx + 1}`),
    title: sanitizeDisplayText(step.title || `步骤 ${idx + 1}`, 120),
    ownerAgentId: sanitizeDisplayText(step.ownerAgentId || 'lead', 64),
    dependsOn: Array.isArray(step.dependsOn) ? step.dependsOn.map((d) => String(d)).slice(0, 16) : [],
    status,
    evidenceRefs: Array.isArray(step.evidenceRefs)
      ? step.evidenceRefs.map((e) => sanitizeDisplayText(e, 120)).slice(0, 16)
      : [],
    updatedSeq: Number(step.updatedSeq) || 0,
  };
}

function sanitizeEngineeringRunView(run) {
  const steps = Array.isArray(run.steps) ? run.steps.map(sanitizeRunStep) : [];
  return {
    id: String(run.id || ''),
    title: sanitizeDisplayText(run.title || 'Engineering Run', 140),
    status: String(run.status || 'running'),
    branch: sanitizeDisplayText(run.branch || 'HEAD', 120),
    worktreeId: run.worktreeId ? String(run.worktreeId) : null,
    activeAgents: Number(run.activeAgents) || 0,
    maxAgents: Number(run.maxAgents) || 4,
    contextPct: Math.min(100, Math.max(0, Number(run.contextPct) || 0)),
    checkpointSeq: Number(run.checkpointSeq) || 0,
    locksCount: Number(run.locksCount) || 0,
    reviewSummary: run.reviewSummary || { P0: 0, P1: 0, P2: 0, round: 0, maxRounds: 5 },
    steps,
    createdAt: Number(run.createdAt) || 0,
    updatedAt: Number(run.updatedAt) || 0,
  };
}

export function createCodingController(opts = {}) {
  const nowFn = typeof opts.nowFn === 'function' ? opts.nowFn : () => Date.now();
  let config = cloneJson(opts.initialConfig || DEFAULT_CODING_CONFIG);
  const hooks = new Map();
  for (const h of (Array.isArray(opts.initialHooks) ? opts.initialHooks : DEFAULT_HOOKS)) {
    hooks.set(h.id, cloneJson(h));
  }
  const reviewRuns = new Map();
  const reviewIdempotency = new Map();
  const worktrees = new Map();
  if (Array.isArray(opts.initialWorktrees)) {
    for (const wt of opts.initialWorktrees) {
      if (wt && wt.id) worktrees.set(wt.id, cloneJson(wt));
    }
  }
  const runs = new Map();
  if (Array.isArray(opts.initialRuns)) {
    for (const r of opts.initialRuns) {
      if (r && r.id) runs.set(r.id, cloneJson(r));
    }
  }

  const gitProvider = typeof opts.gitProvider === 'function' ? opts.gitProvider : null;
  const reviewExecutor = typeof opts.reviewExecutor === 'function' ? opts.reviewExecutor : null;
  const hookRunner = typeof opts.hookRunner === 'function' ? opts.hookRunner : null;
  const worktreeAdapter = isPlainObject(opts.worktreeAdapter) ? opts.worktreeAdapter : null;

  function getConfig() {
    return cloneJson(config);
  }

  function updateConfig(patch) {
    const res = validateConfigPatch(patch, config);
    if (!res.ok) return res;
    config = res.config;
    return { ok: true, config: getConfig() };
  }

  function listHooks() {
    return Array.from(hooks.values()).map((h) => ({
      id: h.id,
      name: sanitizeDisplayText(h.name, 100),
      lifecycle: h.lifecycle,
      enabled: Boolean(h.enabled),
      trusted: Boolean(h.trusted),
      timeoutMs: Number(h.timeoutMs) || 15000,
      lastRunAt: h.lastRunAt || null,
      lastStatus: String(h.lastStatus || 'idle'),
      summary: sanitizeDisplayText(h.summary || '', 180),
    }));
  }

  function updateHook(body) {
    const id = String(body.id || '').trim();
    if (!SAFE_ID_RE.test(id)) {
      return { ok: false, status: 400, error: '非法的 hook id' };
    }
    const existing = hooks.get(id);
    if (!existing) {
      return { ok: false, status: 404, code: 'HOOK_NOT_FOUND', error: `未找到钩子: ${id}` };
    }
    if (body.enabled !== undefined) {
      if (typeof body.enabled !== 'boolean') {
        return { ok: false, status: 400, error: 'enabled 必须是布尔值' };
      }
      existing.enabled = body.enabled;
    }
    if (body.timeoutMs !== undefined) {
      const t = Number(body.timeoutMs);
      if (!Number.isInteger(t) || t < 500 || t > 300000) {
        return { ok: false, status: 400, error: 'timeoutMs 必须为 500–300000 的整数' };
      }
      existing.timeoutMs = t;
    }
    if (body.lifecycle !== undefined) {
      const lc = String(body.lifecycle).trim();
      if (!VALID_HOOK_LIFECYCLES.has(lc)) {
        return { ok: false, status: 400, error: `不支持的生命周期: ${lc}` };
      }
      existing.lifecycle = lc;
    }
    return { ok: true, hook: listHooks().find((x) => x.id === id) };
  }

  async function testHook(body) {
    const id = String(body.id || '').trim();
    if (!SAFE_ID_RE.test(id)) {
      return { ok: false, status: 400, error: '非法的 hook id' };
    }
    const existing = hooks.get(id);
    if (!existing) {
      return { ok: false, status: 404, code: 'HOOK_NOT_FOUND', error: `未找到钩子: ${id}` };
    }
    if (!existing.trusted) {
      return { ok: false, status: 403, code: 'HOOK_UNTRUSTED', error: '未受信任的钩子禁止直接测试执行' };
    }
    const started = nowFn();
    let result = { passed: true, durationMs: 12, message: '受控演练通过（未产生外部副作用）' };
    if (hookRunner) {
      const raw = await hookRunner({ id: existing.id, lifecycle: existing.lifecycle, timeoutMs: existing.timeoutMs });
      result = {
        passed: Boolean(raw && raw.passed !== false),
        durationMs: Math.max(0, Number(raw && raw.durationMs) || (nowFn() - started)),
        message: sanitizeDisplayText((raw && raw.message) || '执行完成', 200),
      };
    }
    existing.lastRunAt = nowFn();
    existing.lastStatus = result.passed ? 'passed' : 'failed';
    return {
      ok: true,
      hookId: id,
      lifecycle: existing.lifecycle,
      dryRun: true,
      ...result,
    };
  }

  function listReviewRuns(limit = 20) {
    const safeLimit = Math.min(100, Math.max(1, Number(limit) || 20));
    const list = Array.from(reviewRuns.values())
      .sort((a, b) => (b.startedAt || 0) - (a.startedAt || 0))
      .slice(0, safeLimit)
      .map(sanitizeReviewRunView);
    const latest = list[0] || null;
    return {
      ok: true,
      count: list.length,
      latestSummary: latest ? latest.counts : { P0: 0, P1: 0, P2: 0, P3: 0 },
      runs: list,
    };
  }

  function getReviewRun(id) {
    if (!SAFE_ID_RE.test(String(id || ''))) {
      return { ok: false, status: 400, error: '非法的 review run id' };
    }
    const found = reviewRuns.get(id);
    if (!found) {
      return { ok: false, status: 404, code: 'REVIEW_RUN_NOT_FOUND', error: `未找到审查记录: ${id}` };
    }
    return { ok: true, run: sanitizeReviewRunView(found) };
  }

  async function triggerReview(body) {
    const trigger = String(body.trigger || 'manual').trim();
    if (trigger !== 'manual' && !VALID_TRIGGERS.has(trigger)) {
      return { ok: false, status: 400, error: `非法审查触发源: ${trigger}` };
    }
    const targetRef = body.targetRef !== undefined ? String(body.targetRef).trim() : 'HEAD';
    if (!targetRef || targetRef.length > 120 || !/^[A-Za-z0-9._/@~^-]+$/.test(targetRef)) {
      return { ok: false, status: 400, error: 'targetRef 格式非法' };
    }
    const maxRounds = body.maxRounds !== undefined ? Number(body.maxRounds) : config.review.maxFixRounds;
    if (!Number.isInteger(maxRounds) || maxRounds < 1 || maxRounds > 20) {
      return { ok: false, status: 400, error: 'maxRounds 必须为 1–20 的整数' };
    }
    const reviewUntilClean = body.reviewUntilClean !== undefined
      ? Boolean(body.reviewUntilClean)
      : Boolean(config.review.reviewUntilClean);

    const idemKey = typeof body.idempotencyKey === 'string' && body.idempotencyKey.trim()
      ? body.idempotencyKey.trim().slice(0, 128)
      : '';
    if (idemKey && reviewIdempotency.has(idemKey)) {
      const priorId = reviewIdempotency.get(idemKey);
      const prior = reviewRuns.get(priorId);
      if (prior) {
        return { ok: true, idempotent: true, run: sanitizeReviewRunView(prior) };
      }
    }

    const startedAt = nowFn();
    const id = `rev-${crypto.randomBytes(6).toString('hex')}`;
    let execRes = null;
    if (reviewExecutor) {
      execRes = await reviewExecutor({
        id,
        trigger,
        targetRef,
        preset: body.preset || config.review.reviewPreset,
        model: body.model || config.review.reviewModel,
        reviewUntilClean,
        maxRounds,
        blockingSeverities: config.review.blockingSeverities,
      });
    }

    const counts = (execRes && execRes.counts) || { P0: 0, P1: 0, P2: 0, P3: 0 };
    const blockingSet = new Set(config.review.blockingSeverities || ['P0', 'P1']);
    const blocking = Array.from(blockingSet).some((sev) => (Number(counts[sev]) || 0) > 0);
    const run = {
      id,
      trigger,
      preset: sanitizeDisplayText(body.preset || config.review.reviewPreset, 100),
      model: sanitizeDisplayText(body.model || config.review.reviewModel, 100),
      targetRef,
      status: (execRes && execRes.status) || (blocking ? 'changes_requested' : 'clean'),
      round: (execRes && Number(execRes.round)) || 1,
      maxRounds,
      reviewUntilClean,
      counts,
      blocking,
      findings: (execRes && Array.isArray(execRes.findings)) ? execRes.findings : [],
      startedAt,
      finishedAt: nowFn(),
    };
    reviewRuns.set(id, run);
    if (idemKey) reviewIdempotency.set(idemKey, id);
    return { ok: true, idempotent: false, run: sanitizeReviewRunView(run) };
  }

  async function getGitStatus() {
    if (gitProvider) {
      const raw = await gitProvider();
      return {
        ok: true,
        available: Boolean(raw && raw.available !== false),
        branch: sanitizeDisplayText((raw && raw.branch) || 'HEAD', 120),
        headShort: sanitizeDisplayText((raw && raw.headShort) || '', 24),
        ahead: Math.max(0, Number(raw && raw.ahead) || 0),
        behind: Math.max(0, Number(raw && raw.behind) || 0),
        stagedCount: Math.max(0, Number(raw && raw.stagedCount) || 0),
        unstagedCount: Math.max(0, Number(raw && raw.unstagedCount) || 0),
        untrackedCount: Math.max(0, Number(raw && raw.untrackedCount) || 0),
        clean: Boolean(raw && raw.clean),
        commitTemplate: config.preferences.gitCommitTemplate,
        requireCleanTreeBeforeMerge: config.preferences.requireCleanTreeBeforeMerge,
      };
    }
    return {
      ok: true,
      available: true,
      branch: 'v4-dev',
      headShort: 'local',
      ahead: 0,
      behind: 0,
      stagedCount: 0,
      unstagedCount: 0,
      untrackedCount: 0,
      clean: true,
      commitTemplate: config.preferences.gitCommitTemplate,
      requireCleanTreeBeforeMerge: config.preferences.requireCleanTreeBeforeMerge,
    };
  }

  async function listWorktrees() {
    if (worktreeAdapter && typeof worktreeAdapter.list === 'function') {
      const external = await worktreeAdapter.list();
      const items = (Array.isArray(external) ? external : []).map(sanitizeWorktreeView);
      const totalDiskBytes = items.reduce((acc, w) => acc + w.diskBytes, 0);
      return { ok: true, count: items.length, totalDiskBytes, worktrees: items };
    }
    const items = Array.from(worktrees.values()).map(sanitizeWorktreeView);
    const totalDiskBytes = items.reduce((acc, w) => acc + w.diskBytes, 0);
    return { ok: true, count: items.length, totalDiskBytes, worktrees: items };
  }

  async function createWorktree(body) {
    const branch = String(body.branch || '').trim();
    if (!SAFE_BRANCH_RE.test(branch) || branch.includes('..')) {
      return { ok: false, status: 400, error: 'branch 名称非法' };
    }
    const baseRef = String(body.baseRef || 'v4-dev').trim();
    if (!SAFE_BRANCH_RE.test(baseRef) || baseRef.includes('..')) {
      return { ok: false, status: 400, error: 'baseRef 名称非法' };
    }
    const taskId = body.taskId !== undefined && body.taskId !== null ? String(body.taskId).trim() : null;
    if (taskId && !SAFE_ID_RE.test(taskId)) {
      return { ok: false, status: 400, error: 'taskId 格式非法' };
    }
    const id = `wt-${crypto.randomBytes(5).toString('hex')}`;
    const now = nowFn();
    let wt = {
      id,
      taskId,
      branch,
      baseRef,
      workspaceRel: `worktrees/${id}`,
      dirty: false,
      locked: false,
      lockReason: null,
      diskBytes: 0,
      status: 'active',
      createdAt: now,
      updatedAt: now,
    };
    if (worktreeAdapter && typeof worktreeAdapter.create === 'function') {
      const created = await worktreeAdapter.create({ id, branch, baseRef, taskId });
      if (created && created.ok === false) return created;
      wt = { ...wt, ...(created && created.worktree ? created.worktree : created) };
    } else {
      worktrees.set(id, wt);
    }
    return { ok: true, worktree: sanitizeWorktreeView(wt) };
  }

  async function cleanupWorktree(id, body = {}) {
    if (!SAFE_ID_RE.test(String(id || ''))) {
      return { ok: false, status: 400, error: '非法的 worktree id' };
    }
    const force = body && body.force === true;
    if (worktreeAdapter && typeof worktreeAdapter.cleanup === 'function') {
      return await worktreeAdapter.cleanup(id, { force });
    }
    const found = worktrees.get(id);
    if (!found) {
      return { ok: false, status: 404, code: 'WORKTREE_NOT_FOUND', error: `未找到 Worktree: ${id}` };
    }
    if (found.locked && !force) {
      return {
        ok: false,
        status: 409,
        code: 'WORKTREE_LOCKED',
        error: 'Worktree 处于锁定状态，请先解锁或显式确认强制回收',
      };
    }
    worktrees.delete(id);
    return { ok: true, cleaned: true, worktreeId: id, reclaimedBytes: Number(found.diskBytes) || 0 };
  }

  async function integrateWorktree(id, body = {}) {
    if (!SAFE_ID_RE.test(String(id || ''))) {
      return { ok: false, status: 400, error: '非法的 worktree id' };
    }
    if (worktreeAdapter && typeof worktreeAdapter.integrate === 'function') {
      return await worktreeAdapter.integrate(id, body);
    }
    const found = worktrees.get(id);
    if (!found) {
      return { ok: false, status: 404, code: 'WORKTREE_NOT_FOUND', error: `未找到 Worktree: ${id}` };
    }
    if (found.dirty && config.preferences.requireCleanTreeBeforeMerge) {
      return {
        ok: false,
        status: 409,
        code: 'WORKTREE_DIRTY',
        error: '存在未提交变更，按当前策略禁止直接整合',
      };
    }
    found.status = 'integrated';
    found.updatedAt = nowFn();
    return { ok: true, integrated: true, worktree: sanitizeWorktreeView(found) };
  }

  function listRuns(limit = 20) {
    const safeLimit = Math.min(100, Math.max(1, Number(limit) || 20));
    const list = Array.from(runs.values())
      .sort((a, b) => (b.updatedAt || 0) - (a.updatedAt || 0))
      .slice(0, safeLimit)
      .map(sanitizeEngineeringRunView);
    return { ok: true, count: list.length, runs: list };
  }

  function getRun(id) {
    if (!SAFE_ID_RE.test(String(id || ''))) {
      return { ok: false, status: 400, error: '非法的 run id' };
    }
    const found = runs.get(id);
    if (!found) {
      return { ok: false, status: 404, code: 'RUN_NOT_FOUND', error: `未找到工程任务: ${id}` };
    }
    return { ok: true, run: sanitizeEngineeringRunView(found) };
  }

  function createRun(body) {
    const title = sanitizeDisplayText(body.title || '', 140).trim();
    if (!title) {
      return { ok: false, status: 400, error: '缺少工程任务标题 title' };
    }
    const branch = body.branch ? String(body.branch).trim() : 'v4-dev';
    if (!SAFE_BRANCH_RE.test(branch) || branch.includes('..')) {
      return { ok: false, status: 400, error: 'branch 名称非法' };
    }
    const id = `run-${crypto.randomBytes(6).toString('hex')}`;
    const now = nowFn();
    const rawSteps = Array.isArray(body.steps) && body.steps.length
      ? body.steps
      : [
        { stepId: 'analyze', title: '需求分析', ownerAgentId: 'lead', dependsOn: [], status: 'running', evidenceRefs: [], updatedSeq: 1 },
        { stepId: 'implement', title: '实现服务', ownerAgentId: 'worker-1', dependsOn: ['analyze'], status: 'pending', evidenceRefs: [], updatedSeq: 1 },
        { stepId: 'verify', title: '并行测试', ownerAgentId: 'qa', dependsOn: ['implement'], status: 'pending', evidenceRefs: [], updatedSeq: 1 },
        { stepId: 'review', title: '独立审查', ownerAgentId: 'reviewer', dependsOn: ['verify'], status: 'pending', evidenceRefs: [], updatedSeq: 1 },
      ];
    const run = {
      id,
      title,
      status: 'running',
      branch,
      worktreeId: body.worktreeId && SAFE_ID_RE.test(String(body.worktreeId)) ? String(body.worktreeId) : null,
      activeAgents: 1,
      maxAgents: config.preferences.maxConcurrentSubtasks,
      contextPct: 0,
      checkpointSeq: 1,
      locksCount: 0,
      reviewSummary: { P0: 0, P1: 0, P2: 0, round: 0, maxRounds: config.review.maxFixRounds },
      steps: rawSteps.slice(0, 32).map(sanitizeRunStep),
      createdAt: now,
      updatedAt: now,
    };
    runs.set(id, run);
    return { ok: true, run: sanitizeEngineeringRunView(run) };
  }

  function transitionRun(id, action) {
    if (!SAFE_ID_RE.test(String(id || ''))) {
      return { ok: false, status: 400, error: '非法的 run id' };
    }
    const found = runs.get(id);
    if (!found) {
      return { ok: false, status: 404, code: 'RUN_NOT_FOUND', error: `未找到工程任务: ${id}` };
    }
    if (action === 'pause') {
      if (found.status === 'aborted' || found.status === 'completed') {
        return { ok: false, status: 409, code: 'INVALID_RUN_STATE', error: `当前状态 ${found.status} 不可暂停` };
      }
      found.status = 'paused';
      found.activeAgents = 0;
    } else if (action === 'resume') {
      if (found.status !== 'paused') {
        return { ok: false, status: 409, code: 'INVALID_RUN_STATE', error: `仅暂停中的任务可恢复（当前: ${found.status}）` };
      }
      found.status = 'running';
      found.activeAgents = 1;
      found.checkpointSeq += 1;
    } else if (action === 'abort') {
      found.status = 'aborted';
      found.activeAgents = 0;
      found.locksCount = 0;
    }
    found.updatedAt = nowFn();
    return { ok: true, run: sanitizeEngineeringRunView(found) };
  }

  return {
    getConfig,
    updateConfig,
    listHooks,
    updateHook,
    testHook,
    listReviewRuns,
    getReviewRun,
    triggerReview,
    getGitStatus,
    listWorktrees,
    createWorktree,
    cleanupWorktree,
    integrateWorktree,
    listRuns,
    getRun,
    createRun,
    transitionRun,
  };
}

let defaultController = null;

function resolveController(deps) {
  if (deps && deps.controller) return deps.controller;
  if (!defaultController) defaultController = createCodingController();
  return defaultController;
}

export async function handleCodingApi(req, res, urlOrPathname, deps = {}) {
  const url = typeof urlOrPathname === 'string'
    ? new URL((req && req.url) || urlOrPathname, 'http://127.0.0.1')
    : (urlOrPathname || new URL((req && req.url) || '/', 'http://127.0.0.1'));
  const pathname = (url && url.pathname) ? url.pathname.replace(/\/+$/, '') || '/' : '/';
  if (!isCodingApiPath(pathname)) return false;

  const method = String((req && req.method) || 'GET').toUpperCase();
  const isHead = method === 'HEAD';
  const isRead = method === 'GET' || isHead;

  const isLoopback = (deps && typeof deps.isLoopbackReq === 'function')
    ? deps.isLoopbackReq(req)
    : defaultIsLoopbackReq(req);
  if (!isLoopback) {
    sendJson(res, 403, { ok: false, code: 'LOOPBACK_ONLY', error: 'Coding 控制面仅允许本机回环访问' }, isHead);
    return true;
  }

  if (!isRead) {
    if (!checkWriteAuth(req, url, deps)) {
      sendJson(res, 401, { ok: false, code: 'UNAUTHORIZED', error: '缺少有效鉴权 token（X-Soul-Token）' });
      return true;
    }
    if (isReadonlyMode(deps)) {
      sendReadonlyRejection(res, `${method} ${pathname}`);
      return true;
    }
  }

  const ctrl = resolveController(deps);

  let body = {};
  if (!isRead && method !== 'DELETE') {
    try {
      body = await readJsonBody(req);
    } catch (err) {
      sendJson(res, err.statusCode || 400, { ok: false, error: String((err && err.message) || err) });
      return true;
    }
    if (hasDangerousKey(body)) {
      sendJson(res, 400, { ok: false, code: 'FORBIDDEN_KEY', error: '请求体包含非法原型键' });
      return true;
    }
  }

  try {
    // 1) /api/coding/config
    if (pathname === '/api/coding/config') {
      if (isRead) {
        sendJson(res, 200, { ok: true, config: ctrl.getConfig() }, isHead);
        return true;
      }
      if (method === 'PUT' || method === 'POST') {
        const out = ctrl.updateConfig(body);
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '仅支持 GET / PUT / POST' });
      return true;
    }

    // 2) /api/coding/hooks & /api/coding/hooks/test
    if (pathname === '/api/coding/hooks') {
      if (isRead) {
        const list = ctrl.listHooks();
        sendJson(res, 200, { ok: true, count: list.length, hooks: list }, isHead);
        return true;
      }
      if (method === 'POST' || method === 'PUT') {
        const out = ctrl.updateHook(body);
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '仅支持 GET / POST / PUT' });
      return true;
    }

    if (pathname === '/api/coding/hooks/test') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '仅支持 POST' });
        return true;
      }
      const out = await ctrl.testHook(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    // 3) /api/coding/review/runs & /api/coding/review/runs/:id & /api/coding/review/trigger
    if (pathname === '/api/coding/review/runs') {
      if (!isRead) {
        sendJson(res, 405, { ok: false, error: '仅支持 GET' });
        return true;
      }
      const limit = Number(url.searchParams.get('limit') || 20);
      sendJson(res, 200, ctrl.listReviewRuns(limit), isHead);
      return true;
    }

    if (pathname.startsWith('/api/coding/review/runs/')) {
      if (!isRead) {
        sendJson(res, 405, { ok: false, error: '仅支持 GET' });
        return true;
      }
      const id = decodeURIComponent(pathname.slice('/api/coding/review/runs/'.length));
      const out = ctrl.getReviewRun(id);
      sendJson(res, out.ok ? 200 : (out.status || 400), out, isHead);
      return true;
    }

    if (pathname === '/api/coding/review/trigger') {
      if (method !== 'POST') {
        sendJson(res, 405, { ok: false, error: '仅支持 POST' });
        return true;
      }
      const out = await ctrl.triggerReview(body);
      sendJson(res, out.ok ? 200 : (out.status || 400), out);
      return true;
    }

    // 4) /api/coding/git/status
    if (pathname === '/api/coding/git/status') {
      if (!isRead) {
        sendJson(res, 405, { ok: false, error: '仅支持 GET' });
        return true;
      }
      const out = await ctrl.getGitStatus();
      sendJson(res, 200, out, isHead);
      return true;
    }

    // 5) /api/coding/worktrees & sub-actions
    if (pathname === '/api/coding/worktrees') {
      if (isRead) {
        const out = await ctrl.listWorktrees();
        sendJson(res, 200, out, isHead);
        return true;
      }
      if (method === 'POST') {
        const out = await ctrl.createWorktree(body);
        sendJson(res, out.ok ? 201 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '仅支持 GET / POST' });
      return true;
    }

    if (pathname.startsWith('/api/coding/worktrees/')) {
      const rest = pathname.slice('/api/coding/worktrees/'.length);
      const segs = rest.split('/');
      const id = decodeURIComponent(segs[0] || '');
      const sub = segs[1] || '';

      if (segs.length === 1 && method === 'DELETE') {
        const out = await ctrl.cleanupWorktree(id, { force: url.searchParams.get('force') === '1' });
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      if (segs.length === 2 && sub === 'cleanup' && method === 'POST') {
        const out = await ctrl.cleanupWorktree(id, body);
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      if (segs.length === 2 && sub === 'integrate' && method === 'POST') {
        const out = await ctrl.integrateWorktree(id, body);
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 404, { ok: false, error: '未知 Worktree 子路由' });
      return true;
    }

    // 6) /api/coding/runs & sub-actions
    if (pathname === '/api/coding/runs') {
      if (isRead) {
        const limit = Number(url.searchParams.get('limit') || 20);
        sendJson(res, 200, ctrl.listRuns(limit), isHead);
        return true;
      }
      if (method === 'POST') {
        const out = ctrl.createRun(body);
        sendJson(res, out.ok ? 201 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 405, { ok: false, error: '仅支持 GET / POST' });
      return true;
    }

    if (pathname.startsWith('/api/coding/runs/')) {
      const rest = pathname.slice('/api/coding/runs/'.length);
      const segs = rest.split('/');
      const id = decodeURIComponent(segs[0] || '');
      const sub = segs[1] || '';
      if (segs.length === 1 && isRead) {
        const out = ctrl.getRun(id);
        sendJson(res, out.ok ? 200 : (out.status || 400), out, isHead);
        return true;
      }
      if (segs.length === 2 && method === 'POST' && (sub === 'pause' || sub === 'resume' || sub === 'abort')) {
        const out = ctrl.transitionRun(id, sub);
        sendJson(res, out.ok ? 200 : (out.status || 400), out);
        return true;
      }
      sendJson(res, 404, { ok: false, error: '未知工程任务子路由' });
      return true;
    }

    sendJson(res, 404, { ok: false, error: `未知 Coding 路由: ${pathname}` });
    return true;
  } catch (err) {
    sendJson(res, 500, {
      ok: false,
      code: 'CODING_INTERNAL_ERROR',
      error: sanitizeDisplayText((err && err.message) || err || '内部错误', 200),
    });
    return true;
  }
}
