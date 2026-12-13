// src/harness/project-config.mjs
// Wave 6 Harness v4.0 —— 项目级 Coding 配置加载、Schema 校验、可信版本快照与防未授权覆盖。
// 零新增依赖，纯 Node.js ESM，UTF-8 无 BOM。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const PROJECT_CONFIG_REL_PATH = '.agentsoul/harness.json';

export const VALID_ISOLATION_MODES = Object.freeze(['per-task', 'per-wave', 'disabled']);
export const VALID_CLEANUP_POLICIES = Object.freeze(['merged-clean-only', 'manual']);
export const VALID_REVIEW_SEVERITIES = Object.freeze(['P0', 'P1', 'P2', 'P3']);
export const VALID_PTC_MODES = Object.freeze(['off', 'auto', 'prefer']);
export const AUTHORIZED_CONFIG_ACTORS = Object.freeze(['user', 'maintainer', 'system']);

export const DEFAULT_PROJECT_CONFIG = Object.freeze({
  version: 1,
  coding: Object.freeze({
    worktrees: Object.freeze({
      enabled: true,
      isolation: 'per-task',
      cleanup: 'merged-clean-only',
      branchPrefix: 'harness',
      protectedBranches: Object.freeze(['main', 'master', 'release']),
    }),
    ownership: Object.freeze({
      strict: true,
      maxConcurrentWriters: 4,
      maxParallelReadTools: 8,
      leaseTtlMs: 30_000,
      renewIntervalMs: 10_000,
      lockWaitWarnMs: 30_000,
      lockWaitMaxMs: 120_000,
    }),
    review: Object.freeze({
      enabled: true,
      onPR: true,
      preCommit: true,
      onWaveComplete: true,
      blockSeverities: Object.freeze(['P0', 'P1']),
      maxRounds: 5,
    }),
    hooks: Object.freeze({
      preTool: Object.freeze([]),
      postTool: Object.freeze([]),
      preCommit: Object.freeze([]),
      trustedScripts: Object.freeze({}),
    }),
    ptc: Object.freeze({
      mode: 'auto',
    }),
  }),
});

export class ProjectConfigError extends Error {
  constructor(code, message, details = null) {
    super(message);
    this.name = 'ProjectConfigError';
    this.code = code;
    if (details !== null) this.details = details;
  }
}

function isPlainObject(val) {
  return val !== null && typeof val === 'object' && !Array.isArray(val);
}

function deepClone(val) {
  return JSON.parse(JSON.stringify(val));
}

function canonicalize(val) {
  if (Array.isArray(val)) return val.map(canonicalize);
  if (isPlainObject(val)) {
    const out = {};
    for (const k of Object.keys(val).sort()) {
      if (val[k] !== undefined) out[k] = canonicalize(val[k]);
    }
    return out;
  }
  return val;
}

export function computeConfigFingerprint(config) {
  const canonical = JSON.stringify(canonicalize(config));
  return crypto.createHash('sha256').update(canonical, 'utf8').digest('hex');
}

function isSafeRepoRelPath(raw) {
  if (typeof raw !== 'string' || !raw.trim()) return false;
  if (raw.includes('\0')) return false;
  const s = raw.replace(/\\/g, '/').trim();
  if (/^[a-zA-Z]:/.test(s) || s.startsWith('/')) return false;
  const segs = s.split('/');
  if (segs.some((seg) => seg === '..')) return false;
  return true;
}

function isSafeBranchPrefix(raw) {
  if (typeof raw !== 'string') return false;
  const s = raw.trim();
  if (!s || s.length > 64) return false;
  if (s.startsWith('/') || s.endsWith('/') || s.startsWith('-') || s.includes('..') || s.includes('//')) return false;
  return /^[A-Za-z0-9][A-Za-z0-9/_-]*$/.test(s);
}

function isSafeHookName(raw) {
  return typeof raw === 'string' && /^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$/.test(raw);
}

function validateStringArray(arr, fieldPath, validator, errors, { maxLen = 32 } = {}) {
  if (!Array.isArray(arr)) {
    errors.push(`${fieldPath} must be an array`);
    return [];
  }
  if (arr.length > maxLen) {
    errors.push(`${fieldPath} exceeds max length ${maxLen}`);
    return [];
  }
  const out = [];
  for (let i = 0; i < arr.length; i++) {
    const item = arr[i];
    if (!validator(item)) {
      errors.push(`${fieldPath}[${i}] is invalid: ${JSON.stringify(item)}`);
    } else if (!out.includes(item)) {
      out.push(item);
    }
  }
  return out;
}

function validateIntRange(val, fieldPath, min, max, errors, fallback) {
  if (typeof val !== 'number' || !Number.isInteger(val) || val < min || val > max) {
    errors.push(`${fieldPath} must be an integer between ${min} and ${max}`);
    return fallback;
  }
  return val;
}

/**
 * 校验并归一化项目级 Harness 配置对象（严格 Schema，拒绝未知顶层键与越界值）。
 */
export function validateProjectConfig(raw) {
  const errors = [];
  if (!isPlainObject(raw)) {
    return { ok: false, errors: ['config root must be a JSON object'], normalized: null };
  }

  const allowedRootKeys = new Set(['version', 'coding']);
  for (const k of Object.keys(raw)) {
    if (!allowedRootKeys.has(k)) errors.push(`unknown top-level key: ${k}`);
  }

  const version = raw.version === undefined ? 1 : raw.version;
  if (version !== 1) {
    errors.push(`unsupported config version: ${JSON.stringify(version)} (expected 1)`);
  }

  const base = deepClone(DEFAULT_PROJECT_CONFIG);
  const rawCoding = raw.coding === undefined ? {} : raw.coding;
  if (!isPlainObject(rawCoding)) {
    errors.push('coding must be an object');
    return { ok: false, errors, normalized: null };
  }

  const allowedCodingKeys = new Set(['worktrees', 'ownership', 'review', 'hooks', 'ptc']);
  for (const k of Object.keys(rawCoding)) {
    if (!allowedCodingKeys.has(k)) errors.push(`unknown coding key: coding.${k}`);
  }

  // 1. coding.worktrees
  if (rawCoding.worktrees !== undefined) {
    if (!isPlainObject(rawCoding.worktrees)) {
      errors.push('coding.worktrees must be an object');
    } else {
      const w = rawCoding.worktrees;
      const allowed = new Set(['enabled', 'isolation', 'cleanup', 'branchPrefix', 'protectedBranches']);
      for (const k of Object.keys(w)) {
        if (!allowed.has(k)) errors.push(`unknown key: coding.worktrees.${k}`);
      }
      if (w.enabled !== undefined) {
        if (typeof w.enabled !== 'boolean') errors.push('coding.worktrees.enabled must be boolean');
        else base.coding.worktrees.enabled = w.enabled;
      }
      if (w.isolation !== undefined) {
        if (!VALID_ISOLATION_MODES.includes(w.isolation)) {
          errors.push(`coding.worktrees.isolation must be one of ${VALID_ISOLATION_MODES.join(', ')}`);
        } else {
          base.coding.worktrees.isolation = w.isolation;
        }
      }
      if (w.cleanup !== undefined) {
        if (!VALID_CLEANUP_POLICIES.includes(w.cleanup)) {
          errors.push(`coding.worktrees.cleanup must be one of ${VALID_CLEANUP_POLICIES.join(', ')}`);
        } else {
          base.coding.worktrees.cleanup = w.cleanup;
        }
      }
      if (w.branchPrefix !== undefined) {
        if (!isSafeBranchPrefix(w.branchPrefix)) {
          errors.push('coding.worktrees.branchPrefix contains unsafe git ref characters');
        } else {
          base.coding.worktrees.branchPrefix = w.branchPrefix.trim();
        }
      }
      if (w.protectedBranches !== undefined) {
        base.coding.worktrees.protectedBranches = validateStringArray(
          w.protectedBranches,
          'coding.worktrees.protectedBranches',
          (b) => typeof b === 'string' && b.trim().length > 0 && !b.includes('..') && !b.startsWith('-'),
          errors,
        );
      }
    }
  }

  // 2. coding.ownership
  if (rawCoding.ownership !== undefined) {
    if (!isPlainObject(rawCoding.ownership)) {
      errors.push('coding.ownership must be an object');
    } else {
      const o = rawCoding.ownership;
      const allowed = new Set([
        'strict',
        'maxConcurrentWriters',
        'maxParallelReadTools',
        'leaseTtlMs',
        'renewIntervalMs',
        'lockWaitWarnMs',
        'lockWaitMaxMs',
      ]);
      for (const k of Object.keys(o)) {
        if (!allowed.has(k)) errors.push(`unknown key: coding.ownership.${k}`);
      }
      if (o.strict !== undefined) {
        if (typeof o.strict !== 'boolean') errors.push('coding.ownership.strict must be boolean');
        else base.coding.ownership.strict = o.strict;
      }
      if (o.maxConcurrentWriters !== undefined) {
        base.coding.ownership.maxConcurrentWriters = validateIntRange(
          o.maxConcurrentWriters, 'coding.ownership.maxConcurrentWriters', 1, 32, errors, base.coding.ownership.maxConcurrentWriters,
        );
      }
      if (o.maxParallelReadTools !== undefined) {
        base.coding.ownership.maxParallelReadTools = validateIntRange(
          o.maxParallelReadTools, 'coding.ownership.maxParallelReadTools', 1, 64, errors, base.coding.ownership.maxParallelReadTools,
        );
      }
      if (o.leaseTtlMs !== undefined) {
        base.coding.ownership.leaseTtlMs = validateIntRange(
          o.leaseTtlMs, 'coding.ownership.leaseTtlMs', 1000, 600_000, errors, base.coding.ownership.leaseTtlMs,
        );
      }
      if (o.renewIntervalMs !== undefined) {
        base.coding.ownership.renewIntervalMs = validateIntRange(
          o.renewIntervalMs, 'coding.ownership.renewIntervalMs', 500, 300_000, errors, base.coding.ownership.renewIntervalMs,
        );
      }
      if (o.lockWaitWarnMs !== undefined) {
        base.coding.ownership.lockWaitWarnMs = validateIntRange(
          o.lockWaitWarnMs, 'coding.ownership.lockWaitWarnMs', 500, 600_000, errors, base.coding.ownership.lockWaitWarnMs,
        );
      }
      if (o.lockWaitMaxMs !== undefined) {
        base.coding.ownership.lockWaitMaxMs = validateIntRange(
          o.lockWaitMaxMs, 'coding.ownership.lockWaitMaxMs', 1000, 900_000, errors, base.coding.ownership.lockWaitMaxMs,
        );
      }
      if (base.coding.ownership.renewIntervalMs >= base.coding.ownership.leaseTtlMs) {
        errors.push('coding.ownership.renewIntervalMs must be less than leaseTtlMs');
      }
    }
  }

  // 3. coding.review
  if (rawCoding.review !== undefined) {
    if (!isPlainObject(rawCoding.review)) {
      errors.push('coding.review must be an object');
    } else {
      const r = rawCoding.review;
      const allowed = new Set(['enabled', 'onPR', 'preCommit', 'onWaveComplete', 'blockSeverities', 'maxRounds']);
      for (const k of Object.keys(r)) {
        if (!allowed.has(k)) errors.push(`unknown key: coding.review.${k}`);
      }
      for (const boolKey of ['enabled', 'onPR', 'preCommit', 'onWaveComplete']) {
        if (r[boolKey] !== undefined) {
          if (typeof r[boolKey] !== 'boolean') errors.push(`coding.review.${boolKey} must be boolean`);
          else base.coding.review[boolKey] = r[boolKey];
        }
      }
      if (r.blockSeverities !== undefined) {
        base.coding.review.blockSeverities = validateStringArray(
          r.blockSeverities,
          'coding.review.blockSeverities',
          (s) => VALID_REVIEW_SEVERITIES.includes(s),
          errors,
          { maxLen: 4 },
        );
      }
      if (r.maxRounds !== undefined) {
        base.coding.review.maxRounds = validateIntRange(
          r.maxRounds, 'coding.review.maxRounds', 1, 20, errors, base.coding.review.maxRounds,
        );
      }
    }
  }

  // 4. coding.hooks
  if (rawCoding.hooks !== undefined) {
    if (!isPlainObject(rawCoding.hooks)) {
      errors.push('coding.hooks must be an object');
    } else {
      const h = rawCoding.hooks;
      const allowed = new Set(['preTool', 'postTool', 'preCommit', 'trustedScripts']);
      for (const k of Object.keys(h)) {
        if (!allowed.has(k)) errors.push(`unknown key: coding.hooks.${k}`);
      }
      for (const hookListKey of ['preTool', 'postTool', 'preCommit']) {
        if (h[hookListKey] !== undefined) {
          base.coding.hooks[hookListKey] = validateStringArray(
            h[hookListKey],
            `coding.hooks.${hookListKey}`,
            isSafeHookName,
            errors,
          );
        }
      }
      if (h.trustedScripts !== undefined) {
        if (!isPlainObject(h.trustedScripts)) {
          errors.push('coding.hooks.trustedScripts must be an object');
        } else {
          const outScripts = {};
          for (const [scriptId, entry] of Object.entries(h.trustedScripts)) {
            if (!isSafeHookName(scriptId)) {
              errors.push(`coding.hooks.trustedScripts key invalid: ${scriptId}`);
              continue;
            }
            if (!isPlainObject(entry)) {
              errors.push(`coding.hooks.trustedScripts.${scriptId} must be an object`);
              continue;
            }
            if (!isSafeRepoRelPath(entry.path)) {
              errors.push(`coding.hooks.trustedScripts.${scriptId}.path must be a safe repo-relative path`);
              continue;
            }
            if (typeof entry.sha256 !== 'string' || !/^[a-fA-F0-9]{64}$/.test(entry.sha256)) {
              errors.push(`coding.hooks.trustedScripts.${scriptId}.sha256 must be a 64-hex SHA-256 digest`);
              continue;
            }
            const timeoutMs = entry.timeoutMs === undefined
              ? 15_000
              : validateIntRange(entry.timeoutMs, `coding.hooks.trustedScripts.${scriptId}.timeoutMs`, 500, 120_000, errors, 15_000);
            outScripts[scriptId] = {
              path: entry.path.replace(/\\/g, '/').trim(),
              sha256: entry.sha256.toLowerCase(),
              timeoutMs,
            };
          }
          base.coding.hooks.trustedScripts = outScripts;
        }
      }
    }
  }

  // 5. coding.ptc
  if (rawCoding.ptc !== undefined) {
    if (!isPlainObject(rawCoding.ptc)) {
      errors.push('coding.ptc must be an object');
    } else {
      const p = rawCoding.ptc;
      for (const k of Object.keys(p)) {
        if (k !== 'mode') errors.push(`unknown key: coding.ptc.${k}`);
      }
      if (p.mode !== undefined) {
        if (!VALID_PTC_MODES.includes(p.mode)) {
          errors.push(`coding.ptc.mode must be one of ${VALID_PTC_MODES.join(', ')}`);
        } else {
          base.coding.ptc.mode = p.mode;
        }
      }
    }
  }

  if (errors.length > 0) {
    return { ok: false, errors, normalized: null };
  }
  return { ok: true, errors: [], normalized: base };
}

function isWithinRoot(targetAbs, rootAbs) {
  const norm = (p) => (process.platform === 'win32' ? path.resolve(p).toLowerCase() : path.resolve(p));
  const rel = path.relative(norm(rootAbs), norm(targetAbs));
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

function resolveSafeConfigPath(repoRoot, relPath = PROJECT_CONFIG_REL_PATH) {
  if (!repoRoot || typeof repoRoot !== 'string') {
    throw new ProjectConfigError('INVALID_REPO_ROOT', 'repoRoot must be a non-empty path');
  }
  if (!isSafeRepoRelPath(relPath)) {
    throw new ProjectConfigError('INVALID_CONFIG_PATH', `unsafe config relative path: ${relPath}`);
  }
  const absRoot = path.resolve(repoRoot);
  const realRoot = fs.existsSync(absRoot) ? fs.realpathSync(absRoot) : absRoot;
  const targetAbs = path.resolve(realRoot, relPath);
  if (!isWithinRoot(targetAbs, realRoot)) {
    throw new ProjectConfigError('CONFIG_PATH_ESCAPE', 'config path escapes repository root');
  }
  // 检查目录与文件是否存在 symlink 逃逸
  const relSegs = relPath.replace(/\\/g, '/').split('/').filter(Boolean);
  let cur = realRoot;
  for (const seg of relSegs) {
    cur = path.join(cur, seg);
    if (!fs.existsSync(cur)) {
      try {
        const lst = fs.lstatSync(cur);
        if (lst.isSymbolicLink()) {
          throw new ProjectConfigError('CONFIG_SYMLINK_ESCAPE', 'config path traverses a dangling symlink');
        }
      } catch (e) {
        if (e instanceof ProjectConfigError) throw e;
      }
      break;
    }
    const realCur = fs.realpathSync(cur);
    if (!isWithinRoot(realCur, realRoot)) {
      throw new ProjectConfigError('CONFIG_SYMLINK_ESCAPE', 'config path resolves outside repository root');
    }
  }
  return { realRoot, configPath: targetAbs };
}

/**
 * 检测新配置相对可信配置是否存在放宽安全边界的行为。
 */
export function detectSecurityRelaxations(trustedConfig, candidateConfig) {
  const relaxations = [];
  if (!trustedConfig || !candidateConfig) return relaxations;

  if (trustedConfig.coding?.ownership?.strict === true && candidateConfig.coding?.ownership?.strict === false) {
    relaxations.push('ownership.strict weakened from true to false');
  }
  if (trustedConfig.coding?.worktrees?.enabled === true && candidateConfig.coding?.worktrees?.enabled === false) {
    relaxations.push('worktrees.enabled disabled');
  }
  const oldBlocks = new Set(trustedConfig.coding?.review?.blockSeverities || []);
  const newBlocks = new Set(candidateConfig.coding?.review?.blockSeverities || []);
  for (const sev of oldBlocks) {
    if (!newBlocks.has(sev)) relaxations.push(`review.blockSeverities removed ${sev}`);
  }
  const oldScripts = trustedConfig.coding?.hooks?.trustedScripts || {};
  const newScripts = candidateConfig.coding?.hooks?.trustedScripts || {};
  for (const [id, spec] of Object.entries(newScripts)) {
    if (!oldScripts[id]) {
      relaxations.push(`hooks.trustedScripts added unapproved script: ${id}`);
    } else if (oldScripts[id].sha256 !== spec.sha256 || oldScripts[id].path !== spec.path) {
      relaxations.push(`hooks.trustedScripts modified script digest/path: ${id}`);
    }
  }
  return relaxations;
}

/**
 * 独立读取并校验项目配置文件（无状态函数入口）。
 */
export function loadProjectConfig(repoRoot, opts = {}) {
  const { relPath = PROJECT_CONFIG_REL_PATH, requireFile = false, trustedSnapshot = null } = opts;
  const { realRoot, configPath } = resolveSafeConfigPath(repoRoot, relPath);

  if (!fs.existsSync(configPath)) {
    if (requireFile) {
      return {
        ok: false,
        code: 'CONFIG_NOT_FOUND',
        message: `project config not found: ${relPath}`,
        config: null,
      };
    }
    const defaults = deepClone(DEFAULT_PROJECT_CONFIG);
    const fingerprint = computeConfigFingerprint(defaults);
    if (trustedSnapshot && trustedSnapshot.fingerprint && trustedSnapshot.fingerprint !== fingerprint) {
      return {
        ok: false,
        code: 'UNTRUSTED_CONFIG_TAMPERED',
        message: 'trusted project config file was removed without authorization',
        trustedHash: trustedSnapshot.fingerprint,
        currentHash: fingerprint,
        trustedConfig: deepClone(trustedSnapshot.config),
        config: null,
      };
    }
    return {
      ok: true,
      source: 'default',
      repoRoot: realRoot,
      configPath,
      fingerprint,
      trusted: trustedSnapshot ? trustedSnapshot.fingerprint === fingerprint : true,
      config: defaults,
    };
  }

  let parsed;
  try {
    const rawText = fs.readFileSync(configPath, 'utf8').replace(/^\uFEFF/, '');
    parsed = JSON.parse(rawText);
  } catch (err) {
    return {
      ok: false,
      code: 'CONFIG_PARSE_ERROR',
      message: `failed to parse ${relPath}: ${err.message}`,
      config: null,
    };
  }

  const validated = validateProjectConfig(parsed);
  if (!validated.ok) {
    return {
      ok: false,
      code: 'CONFIG_SCHEMA_INVALID',
      message: `invalid project config: ${validated.errors.join('; ')}`,
      errors: validated.errors,
      config: null,
    };
  }

  const fingerprint = computeConfigFingerprint(validated.normalized);
  if (trustedSnapshot && trustedSnapshot.fingerprint && trustedSnapshot.fingerprint !== fingerprint) {
    const relaxations = detectSecurityRelaxations(trustedSnapshot.config, validated.normalized);
    return {
      ok: false,
      code: 'UNTRUSTED_CONFIG_TAMPERED',
      message: 'project config on disk does not match trusted snapshot fingerprint',
      repoRoot: realRoot,
      configPath,
      trustedHash: trustedSnapshot.fingerprint,
      currentHash: fingerprint,
      revision: trustedSnapshot.revision,
      relaxations,
      trustedConfig: deepClone(trustedSnapshot.config),
      candidateConfig: validated.normalized,
      config: null,
    };
  }

  return {
    ok: true,
    source: 'file',
    repoRoot: realRoot,
    configPath,
    fingerprint,
    trusted: Boolean(!trustedSnapshot || trustedSnapshot.fingerprint === fingerprint),
    revision: trustedSnapshot ? trustedSnapshot.revision : 0,
    config: validated.normalized,
  };
}

/**
 * 项目级配置与可信快照管理器（支持持久信任存储、版本快照、乐观并发防覆盖与角色门禁）。
 */
export class ProjectConfigManager {
  constructor(opts = {}) {
    this._trustStorePath = opts.trustStorePath ? path.resolve(opts.trustStorePath) : null;
    this._relPath = opts.relPath || PROJECT_CONFIG_REL_PATH;
    this._records = new Map();
    if (this._trustStorePath && fs.existsSync(this._trustStorePath)) {
      this._loadTrustStore();
    }
  }

  _repoKey(repoRoot) {
    const abs = path.resolve(repoRoot);
    const real = fs.existsSync(abs) ? fs.realpathSync(abs) : abs;
    return process.platform === 'win32' ? real.toLowerCase() : real;
  }

  _loadTrustStore() {
    try {
      const raw = JSON.parse(fs.readFileSync(this._trustStorePath, 'utf8').replace(/^\uFEFF/, ''));
      if (isPlainObject(raw) && isPlainObject(raw.repos)) {
        for (const [k, v] of Object.entries(raw.repos)) {
          this._records.set(k, v);
        }
      }
    } catch {
      // 忽略损坏的可信存储，交由后续重新显式信任
    }
  }

  _persistTrustStore() {
    if (!this._trustStorePath) return;
    const dir = path.dirname(this._trustStorePath);
    fs.mkdirSync(dir, { recursive: true });
    const payload = { version: 1, repos: Object.fromEntries(this._records.entries()) };
    const tmp = `${this._trustStorePath}.tmp.${process.pid}.${Date.now()}`;
    fs.writeFileSync(tmp, JSON.stringify(payload, null, 2) + '\n', 'utf8');
    fs.renameSync(tmp, this._trustStorePath);
  }

  getTrustedSnapshot(repoRoot) {
    const rec = this._records.get(this._repoKey(repoRoot));
    if (!rec || !rec.current) return null;
    return deepClone(rec.current);
  }

  listRevisions(repoRoot) {
    const rec = this._records.get(this._repoKey(repoRoot));
    if (!rec || !Array.isArray(rec.history)) return [];
    return deepClone(rec.history);
  }

  /**
   * 显式批准当前磁盘或指定配置为可信版本快照。
   */
  trust(repoRoot, opts = {}) {
    const {
      config = null,
      approvedBy = 'user',
      actorRole = 'user',
      expectedRevision = null,
    } = opts;

    if (!AUTHORIZED_CONFIG_ACTORS.includes(actorRole)) {
      throw new ProjectConfigError(
        'UNAUTHORIZED_CONFIG_ACTOR',
        `actorRole "${actorRole}" is not authorized to trust project config`,
      );
    }

    const key = this._repoKey(repoRoot);
    const rec = this._records.get(key) || { current: null, history: [] };
    const currentRev = rec.current ? rec.current.revision : 0;

    if (expectedRevision !== null && expectedRevision !== currentRev) {
      throw new ProjectConfigError(
        'CONFIG_REVISION_CONFLICT',
        `expected revision ${expectedRevision}, actual revision ${currentRev}`,
        { expectedRevision, actualRevision: currentRev },
      );
    }

    let normalized;
    if (config !== null) {
      const v = validateProjectConfig(config);
      if (!v.ok) {
        throw new ProjectConfigError('CONFIG_SCHEMA_INVALID', v.errors.join('; '), { errors: v.errors });
      }
      normalized = v.normalized;
    } else {
      const loaded = loadProjectConfig(repoRoot, { relPath: this._relPath });
      if (!loaded.ok) {
        throw new ProjectConfigError(loaded.code || 'CONFIG_LOAD_FAILED', loaded.message, loaded);
      }
      normalized = loaded.config;
    }

    const snapshot = {
      revision: currentRev + 1,
      fingerprint: computeConfigFingerprint(normalized),
      approvedBy: String(approvedBy || 'user'),
      actorRole,
      approvedAt: new Date().toISOString(),
      config: deepClone(normalized),
    };
    rec.current = snapshot;
    rec.history.push(deepClone(snapshot));
    if (rec.history.length > 20) rec.history = rec.history.slice(-20);
    this._records.set(key, rec);
    this._persistTrustStore();
    return deepClone(snapshot);
  }

  /**
   * 加载项目配置；若已登记可信快照则严格校验指纹，阻断未授权篡改。
   */
  load(repoRoot, opts = {}) {
    const trustedSnapshot = this.getTrustedSnapshot(repoRoot);
    return loadProjectConfig(repoRoot, {
      relPath: this._relPath,
      requireFile: Boolean(opts.requireFile),
      trustedSnapshot,
    });
  }

  /**
   * 验证当前磁盘配置与可信快照是否一致。
   */
  verifyTrusted(repoRoot) {
    const trustedSnapshot = this.getTrustedSnapshot(repoRoot);
    if (!trustedSnapshot) {
      return { ok: false, code: 'NO_TRUSTED_SNAPSHOT', message: 'no trusted snapshot registered for repository' };
    }
    const res = loadProjectConfig(repoRoot, { relPath: this._relPath, trustedSnapshot });
    if (!res.ok) return res;
    return {
      ok: true,
      revision: trustedSnapshot.revision,
      fingerprint: res.fingerprint,
      trustedAt: trustedSnapshot.approvedAt,
    };
  }

  /**
   * 原子写入项目配置并同步签发可信快照（强制校验 actorRole、expectedRevision 与 Schema）。
   */
  save(repoRoot, nextConfig, opts = {}) {
    const {
      expectedRevision = null,
      approvedBy = 'user',
      actorRole = 'user',
    } = opts;

    if (!AUTHORIZED_CONFIG_ACTORS.includes(actorRole)) {
      throw new ProjectConfigError(
        'UNAUTHORIZED_CONFIG_WRITE',
        `actorRole "${actorRole}" is forbidden from overwriting project config`,
      );
    }

    const validated = validateProjectConfig(nextConfig);
    if (!validated.ok) {
      throw new ProjectConfigError('CONFIG_SCHEMA_INVALID', validated.errors.join('; '), { errors: validated.errors });
    }

    const key = this._repoKey(repoRoot);
    const rec = this._records.get(key) || { current: null, history: [] };
    const currentRev = rec.current ? rec.current.revision : 0;
    if (expectedRevision !== null && expectedRevision !== currentRev) {
      throw new ProjectConfigError(
        'CONFIG_REVISION_CONFLICT',
        `expected revision ${expectedRevision}, actual revision ${currentRev}`,
        { expectedRevision, actualRevision: currentRev },
      );
    }

    const { configPath } = resolveSafeConfigPath(repoRoot, this._relPath);
    fs.mkdirSync(path.dirname(configPath), { recursive: true });
    const tmpPath = `${configPath}.tmp.${process.pid}.${Date.now()}`;
    fs.writeFileSync(tmpPath, JSON.stringify(validated.normalized, null, 2) + '\n', 'utf8');
    fs.renameSync(tmpPath, configPath);

    const snapshot = this.trust(repoRoot, {
      config: validated.normalized,
      approvedBy,
      actorRole,
      expectedRevision: currentRev,
    });

    return {
      ok: true,
      configPath,
      snapshot,
    };
  }
}

export function createProjectConfigManager(opts = {}) {
  return new ProjectConfigManager(opts);
}
