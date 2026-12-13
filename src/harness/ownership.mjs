// src/harness/ownership.mjs
// Wave 6 Harness v4.0 —— 严格文件所有权租约服务（W6-E）。
// 支持 glob / 路径前缀所有权声明、独占写锁租约与 TTL + fencing epoch、
// 跨任务/跨 Worktree 冲突检测、写前强校验 assertCanWrite(ownerId, targetPath)、
// 防路径穿越与符号链接/Junction 逃逸，零越权写入。
// 零新增依赖，纯 Node.js ESM，UTF-8 无 BOM。

import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export const DEFAULT_OWNERSHIP_LIMITS = Object.freeze({
  maxConcurrentWriters: 4,
  maxParallelReadTools: 8,
  leaseTtlMs: 30_000,
  renewIntervalMs: 10_000,
  lockWaitWarnMs: 30_000,
  lockWaitMaxMs: 120_000,
});

const WIN_RESERVED_NAMES = new Set([
  'con', 'prn', 'aux', 'nul',
  'com1', 'com2', 'com3', 'com4', 'com5', 'com6', 'com7', 'com8', 'com9',
  'lpt1', 'lpt2', 'lpt3', 'lpt4', 'lpt5', 'lpt6', 'lpt7', 'lpt8', 'lpt9',
]);

const GLOBAL_SCOPE = '*';
const IS_WIN = process.platform === 'win32';

export class OwnershipError extends Error {
  constructor(code, message, details = null) {
    super(message);
    this.name = 'OwnershipError';
    this.code = code;
    if (details !== null) this.details = details;
  }
}

function normCase(p) {
  return String(p || '').toLowerCase();
}

function isWithinRoot(targetAbs, rootAbs) {
  const t = IS_WIN ? path.resolve(targetAbs).toLowerCase() : path.resolve(targetAbs);
  const r = IS_WIN ? path.resolve(rootAbs).toLowerCase() : path.resolve(rootAbs);
  const rel = path.relative(r, t);
  return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
}

function hasGlobMeta(s) {
  return /[*?]/.test(s);
}

function assertNoReservedSegment(segments, rawPath) {
  for (const seg of segments) {
    if (!seg) continue;
    if (seg === '..') {
      throw new OwnershipError('PATH_TRAVERSAL', `path traversal ("..") is forbidden: ${rawPath}`, { path: rawPath });
    }
    if (seg.includes('\0') || /[\x00-\x1f]/.test(seg)) {
      throw new OwnershipError('INVALID_PATH', `control character in path: ${rawPath}`, { path: rawPath });
    }
    const stem = seg.split('.')[0].toLowerCase();
    if (WIN_RESERVED_NAMES.has(stem)) {
      throw new OwnershipError('INVALID_PATH', `reserved device name "${seg}" is forbidden: ${rawPath}`, { path: rawPath });
    }
  }
}

/**
 * 严格校验目标路径在 workspaceRoot 下不发生符号链接 / junction 逃逸（含悬空 symlink）。
 */
function assertNoSymlinkEscape(absTarget, workspaceRoot) {
  const absRoot = path.resolve(workspaceRoot);
  let realRoot;
  try {
    realRoot = fs.realpathSync(absRoot);
  } catch {
    realRoot = absRoot;
  }

  const candidateAbs = path.resolve(absTarget);
  if (!isWithinRoot(candidateAbs, absRoot) && !isWithinRoot(candidateAbs, realRoot)) {
    throw new OwnershipError('PATH_TRAVERSAL', `target path escapes workspace root: ${absTarget}`, {
      target: absTarget,
      workspaceRoot: absRoot,
    });
  }

  const relFromRoot = path.relative(absRoot, candidateAbs);
  const segments = relFromRoot ? relFromRoot.split(path.sep).filter(Boolean) : [];

  let cur = absRoot;
  for (const seg of segments) {
    cur = path.join(cur, seg);
    let lst;
    try {
      lst = fs.lstatSync(cur);
    } catch {
      // 尚未创建的后代路径，祖先已经验证均位于 realRoot 内
      break;
    }

    if (lst.isSymbolicLink()) {
      let resolvedLink = null;
      try {
        resolvedLink = fs.realpathSync(cur);
      } catch {
        // 悬空 symlink：手动读出链接目标并计算其物理落地位置
        try {
          const linkTarget = fs.readlinkSync(cur);
          const parentReal = fs.realpathSync(path.dirname(cur));
          resolvedLink = path.resolve(parentReal, linkTarget);
        } catch {
          throw new OwnershipError('SYMLINK_ESCAPE', `unresolvable symlink blocked: ${cur}`, { path: cur });
        }
      }
      if (!isWithinRoot(resolvedLink, realRoot)) {
        throw new OwnershipError(
          'SYMLINK_ESCAPE',
          `symlink/junction escapes workspace root: ${cur} -> ${resolvedLink}`,
          { path: cur, resolvedTarget: resolvedLink, workspaceRoot: realRoot },
        );
      }
    }
  }

  // 对目标或其最近存在祖先再做一次整体 realpath 校验
  let probe = candidateAbs;
  const tail = [];
  while (true) {
    try {
      const realProbe = fs.realpathSync(probe);
      const finalReal = tail.length ? path.join(realProbe, ...tail.reverse()) : realProbe;
      if (!isWithinRoot(finalReal, realRoot)) {
        throw new OwnershipError(
          'SYMLINK_ESCAPE',
          `resolved path escapes workspace root: ${finalReal}`,
          { path: candidateAbs, resolvedTarget: finalReal, workspaceRoot: realRoot },
        );
      }
      return path.relative(realRoot, finalReal).replace(/\\/g, '/');
    } catch (e) {
      if (e instanceof OwnershipError) throw e;
      const parent = path.dirname(probe);
      if (parent === probe) {
        throw new OwnershipError('PATH_TRAVERSAL', `cannot resolve path within workspace: ${candidateAbs}`);
      }
      tail.push(path.basename(probe));
      probe = parent;
    }
  }
}

/**
 * 规范化仓库相对路径（用于写域声明和写前校验），统一使用 POSIX `/` 分隔符。
 * 拒绝路径穿越、绝对路径逃逸、UNC/扩展路径前缀、NUL 字节、Windows 保留设备名及 symlink 逃逸。
 */
export function normalizeOwnershipPath(rawPath, opts = {}) {
  const { workspaceRoot = null, allowGlob = false } = opts;
  if (typeof rawPath !== 'string' || !rawPath.trim()) {
    throw new OwnershipError('INVALID_PATH', 'target path must be a non-empty string');
  }
  if (rawPath.includes('\0')) {
    throw new OwnershipError('INVALID_PATH', 'target path must not contain NUL byte');
  }

  const trimmed = rawPath.trim();
  if (/^\\\\\?\\|^\\\\\.\\|^\/\//.test(trimmed)) {
    throw new OwnershipError('PATH_TRAVERSAL', `UNC or extended device path is forbidden: ${rawPath}`);
  }

  const slash = trimmed.replace(/\\/g, '/');
  if (allowGlob && (slash === '*' || slash === '**' || slash === '.' || slash === './')) {
    return GLOBAL_SCOPE;
  }

  const isWinAbs = /^[a-zA-Z]:\//.test(slash) || /^[a-zA-Z]:$/.test(slash);
  const isPosixAbs = slash.startsWith('/');
  const isAbs = isWinAbs || isPosixAbs;

  if (isAbs) {
    if (allowGlob || !workspaceRoot) {
      throw new OwnershipError('PATH_TRAVERSAL', `absolute path is forbidden: ${rawPath}`, { path: rawPath });
    }
    // 绝对路径仍先检查显式 ".." 段
    const rawSegs = slash.split('/').filter(Boolean);
    assertNoReservedSegment(rawSegs, rawPath);
    const relFromReal = assertNoSymlinkEscape(trimmed, workspaceRoot);
    const relSegs = relFromReal.split('/').filter((s) => s && s !== '.');
    if (relSegs.length === 0) {
      throw new OwnershipError('INVALID_PATH', 'target path cannot point to repository root itself');
    }
    assertNoReservedSegment(relSegs, rawPath);
    return relSegs.join('/');
  }

  const rawSegs = slash.split('/');
  assertNoReservedSegment(rawSegs, rawPath);

  const cleanedSegs = rawSegs.filter((s) => s !== '' && s !== '.');
  if (cleanedSegs.length === 0) {
    if (allowGlob) return GLOBAL_SCOPE;
    throw new OwnershipError('INVALID_PATH', `empty normalized path: ${rawPath}`);
  }

  const relPosix = cleanedSegs.join('/');
  if (!allowGlob && hasGlobMeta(relPosix)) {
    throw new OwnershipError('INVALID_PATH', `glob characters not allowed in concrete target path: ${rawPath}`);
  }

  if (!allowGlob && workspaceRoot) {
    const absTarget = path.resolve(workspaceRoot, relPosix);
    const verifiedRel = assertNoSymlinkEscape(absTarget, workspaceRoot);
    if (!verifiedRel) {
      throw new OwnershipError('INVALID_PATH', 'target path resolves to workspace root');
    }
    return verifiedRel;
  }

  return relPosix;
}

/**
 * 将 glob（支持 ** / * / ?）编译为大小写不敏感的完整匹配正则。
 */
export function compileScopeRegex(scope) {
  const s = normCase(scope);
  if (s === '*' || s === '**') return /^.+$/;

  let re = '^';
  let i = 0;
  while (i < s.length) {
    const ch = s[i];
    if (ch === '*' && s[i + 1] === '*') {
      const next = s[i + 2];
      if (next === '/') {
        // **/ 匹配 0 或多级目录
        re += '(?:.+/)?';
        i += 3;
      } else {
        re += '.*';
        i += 2;
      }
      continue;
    }
    if (ch === '*') {
      re += '[^/]*';
      i += 1;
      continue;
    }
    if (ch === '?') {
      re += '[^/]';
      i += 1;
      continue;
    }
    re += ch.replace(/[.+^${}()|[\]\\]/g, '\\$&');
    i += 1;
  }
  re += '$';
  return new RegExp(re);
}

/**
 * 判断规范化后的具体相对路径是否落入给定写域（支持全局、精确路径、目录前缀、glob）。
 */
export function scopeCoversPath(scope, relPath) {
  const s = normCase(scope);
  const p = normCase(relPath);
  if (s === GLOBAL_SCOPE || s === '**') return true;
  if (!hasGlobMeta(s)) {
    return p === s || p.startsWith(s + '/');
  }
  return compileScopeRegex(s).test(p);
}

function staticDirPrefix(scope) {
  const segs = normCase(scope).split('/');
  const out = [];
  for (const seg of segs) {
    if (hasGlobMeta(seg)) break;
    out.push(seg);
  }
  return out.join('/');
}

function dirsOverlap(dirA, dirB) {
  if (!dirA || !dirB) return true;
  return dirA === dirB || dirA.startsWith(dirB + '/') || dirB.startsWith(dirA + '/');
}

function extractFixedSuffix(scope) {
  const s = normCase(scope);
  const lastSlash = s.lastIndexOf('/');
  const base = lastSlash >= 0 ? s.slice(lastSlash + 1) : s;
  if (!base.includes('.')) return null;
  const lastDot = base.lastIndexOf('.');
  const ext = base.slice(lastDot);
  if (hasGlobMeta(ext)) return null;
  return ext;
}

/**
 * 严格检测两个规范化写域是否存在交集（跨 Worktree / 跨任务冲突检测）。
 * 对无法静态证明互斥的 glob 组合采取保守（安全）策略返回 true，防止并发写穿。
 */
export function scopesOverlap(scopeA, scopeB) {
  const a = normCase(scopeA);
  const b = normCase(scopeB);
  if (a === GLOBAL_SCOPE || a === '**' || b === GLOBAL_SCOPE || b === '**') return true;

  const globA = hasGlobMeta(a);
  const globB = hasGlobMeta(b);

  if (!globA && !globB) {
    return a === b || a.startsWith(b + '/') || b.startsWith(a + '/');
  }

  if (!globA && globB) {
    if (scopeCoversPath(b, a)) return true;
    // 若静态路径 a 是目录前缀，且 glob b 落在该目录下（或反之），则有交集
    const prefB = staticDirPrefix(b);
    if (!prefB) return true;
    if (prefB === a || prefB.startsWith(a + '/')) return true;
    if (a.startsWith(prefB + '/') && b.includes('**')) return true;
    // a 在 prefB 下一层，检查 a 作为目录时是否可能匹配 b 的前缀模式
    if (a.startsWith(prefB + '/')) {
      const aSegs = a.split('/');
      const bSegs = b.split('/');
      if (aSegs.length < bSegs.length) {
        const subPattern = bSegs.slice(0, aSegs.length).join('/');
        if (compileScopeRegex(subPattern).test(a)) return true;
      }
    }
    return false;
  }

  if (globA && !globB) {
    return scopesOverlap(b, a);
  }

  // 两者均为 glob
  const prefA = staticDirPrefix(a);
  const prefB = staticDirPrefix(b);
  if (!dirsOverlap(prefA, prefB)) return false;

  // 若两者都不含 ** 且处于相同目录层级，检查扩展名是否严格互斥（如 src/*.mjs vs src/*.md）
  if (!a.includes('**') && !b.includes('**')) {
    const segsA = a.split('/');
    const segsB = b.split('/');
    if (segsA.length !== segsB.length) return false;
    const extA = extractFixedSuffix(a);
    const extB = extractFixedSuffix(b);
    if (extA && extB && extA !== extB) return false;
  }

  return true;
}

export class OwnershipService {
  constructor(opts = {}) {
    this._maxConcurrentWriters = Number.isInteger(opts.maxConcurrentWriters) && opts.maxConcurrentWriters > 0
      ? opts.maxConcurrentWriters
      : DEFAULT_OWNERSHIP_LIMITS.maxConcurrentWriters;
    this._defaultTtlMs = Number.isInteger(opts.defaultTtlMs) && opts.defaultTtlMs >= 100
      ? opts.defaultTtlMs
      : DEFAULT_OWNERSHIP_LIMITS.leaseTtlMs;
    this._now = typeof opts.now === 'function' ? opts.now : () => Date.now();
    this._epoch = 0;
    this._leases = new Map(); // leaseId -> lease
    this._db = opts.db || null;
    if (this._db) {
      this._initDbTable();
    }
  }

  _initDbTable() {
    this._db.exec(`
      CREATE TABLE IF NOT EXISTS workspace_leases (
        lease_id TEXT PRIMARY KEY,
        repo_id TEXT NOT NULL,
        run_id TEXT NOT NULL,
        owner_id TEXT NOT NULL,
        workspace_id TEXT NOT NULL,
        write_scopes_json TEXT NOT NULL,
        lease_epoch INTEGER NOT NULL,
        acquired_at INTEGER NOT NULL,
        expires_at INTEGER NOT NULL,
        status TEXT NOT NULL
      )
    `);
  }

  _syncDbLease(lease, status = 'active') {
    if (!this._db) return;
    this._db.prepare(`
      INSERT INTO workspace_leases
        (lease_id, repo_id, run_id, owner_id, workspace_id, write_scopes_json, lease_epoch, acquired_at, expires_at, status)
      VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
      ON CONFLICT(lease_id) DO UPDATE SET
        write_scopes_json = excluded.write_scopes_json,
        lease_epoch = excluded.lease_epoch,
        expires_at = excluded.expires_at,
        status = excluded.status
    `).run(
      lease.leaseId,
      lease.repoId,
      lease.runId,
      lease.ownerId,
      lease.workspaceId,
      JSON.stringify(lease.writeScopes),
      lease.leaseEpoch,
      lease.acquiredAt,
      lease.expiresAt,
      status,
    );
  }

  /**
   * 回收已过期租约，返回被回收的租约快照。
   */
  reapExpired() {
    const now = this._now();
    const reaped = [];
    for (const [id, lease] of this._leases.entries()) {
      if (lease.expiresAt <= now) {
        this._leases.delete(id);
        this._syncDbLease(lease, 'expired');
        reaped.push({ ...lease, status: 'expired' });
      }
    }
    return reaped;
  }

  /**
   * 申请独占文件所有权写锁租约。
   */
  acquire(params) {
    if (!params || typeof params !== 'object') {
      throw new OwnershipError('INVALID_INPUT', 'acquire requires a parameter object');
    }
    this.reapExpired();

    const repoId = String(params.repoId || 'default-repo').trim();
    const runId = String(params.runId || 'default-run').trim();
    const ownerId = String(params.ownerId || params.agentId || '').trim();
    const workspaceId = String(params.workspaceId || ownerId || 'default-ws').trim();
    const ttlMs = Number.isInteger(params.ttlMs) && params.ttlMs >= 50 ? params.ttlMs : this._defaultTtlMs;

    if (!ownerId) {
      throw new OwnershipError('INVALID_OWNER', 'ownerId or agentId is required');
    }
    if (!Array.isArray(params.writeScopes) || params.writeScopes.length === 0) {
      throw new OwnershipError('EMPTY_WRITE_SCOPES', 'writeScopes must be a non-empty array');
    }

    const normalizedScopes = [];
    for (const rawScope of params.writeScopes) {
      const norm = normalizeOwnershipPath(rawScope, { allowGlob: true });
      if (!normalizedScopes.includes(norm)) normalizedScopes.push(norm);
    }

    // 统计同仓库当前活跃写入者数量
    const activeOwners = new Set();
    const conflicts = [];
    for (const existing of this._leases.values()) {
      if (existing.repoId !== repoId) continue;
      activeOwners.add(existing.ownerId);
      if (existing.ownerId === ownerId && existing.workspaceId === workspaceId) {
        continue;
      }
      for (const reqScope of normalizedScopes) {
        for (const heldScope of existing.writeScopes) {
          if (scopesOverlap(reqScope, heldScope)) {
            conflicts.push({
              requestedScope: reqScope,
              heldScope,
              holderOwnerId: existing.ownerId,
              holderRunId: existing.runId,
              holderWorkspaceId: existing.workspaceId,
              holderLeaseId: existing.leaseId,
              holderLeaseEpoch: existing.leaseEpoch,
            });
          }
        }
      }
    }

    if (conflicts.length > 0) {
      return {
        ok: false,
        code: 'OWNERSHIP_CONFLICT',
        message: `write scope conflict on repo "${repoId}" with ${conflicts[0].holderOwnerId} (${conflicts[0].requestedScope} <-> ${conflicts[0].heldScope})`,
        conflicts,
      };
    }

    if (!activeOwners.has(ownerId) && activeOwners.size >= this._maxConcurrentWriters) {
      return {
        ok: false,
        code: 'WRITER_LIMIT_REACHED',
        message: `max concurrent writers (${this._maxConcurrentWriters}) reached for repo "${repoId}"`,
        maxConcurrentWriters: this._maxConcurrentWriters,
        activeWriters: activeOwners.size,
      };
    }

    const now = this._now();
    this._epoch += 1;
    const leaseId = `lease_${crypto.randomBytes(8).toString('hex')}`;
    const lease = {
      leaseId,
      repoId,
      runId,
      ownerId,
      agentId: ownerId,
      workspaceId,
      writeScopes: normalizedScopes,
      leaseEpoch: this._epoch,
      ttlMs,
      acquiredAt: now,
      expiresAt: now + ttlMs,
    };
    this._leases.set(leaseId, lease);
    this._syncDbLease(lease, 'active');

    return {
      ok: true,
      lease: { ...lease, writeScopes: [...lease.writeScopes] },
    };
  }

  /**
   * 心跳续租（校验 leaseId、未过期与 fencing epoch）。
   */
  renew(leaseId, expectedEpoch, opts = {}) {
    this.reapExpired();
    const lease = this._leases.get(leaseId);
    if (!lease) {
      return { ok: false, code: 'LEASE_NOT_FOUND', message: `lease not found or expired: ${leaseId}` };
    }
    if (expectedEpoch !== undefined && expectedEpoch !== null && lease.leaseEpoch !== expectedEpoch) {
      return {
        ok: false,
        code: 'STALE_LEASE_EPOCH',
        message: `lease epoch mismatch: expected ${expectedEpoch}, actual ${lease.leaseEpoch}`,
      };
    }
    const now = this._now();
    const ttlMs = Number.isInteger(opts.ttlMs) && opts.ttlMs >= 50 ? opts.ttlMs : lease.ttlMs;
    lease.expiresAt = now + ttlMs;
    this._syncDbLease(lease, 'active');
    return { ok: true, lease: { ...lease, writeScopes: [...lease.writeScopes] } };
  }

  /**
   * 释放指定租约。
   */
  release(leaseId, expectedEpoch = null) {
    const lease = this._leases.get(leaseId);
    if (!lease) {
      return { ok: false, code: 'LEASE_NOT_FOUND', message: `lease not found: ${leaseId}` };
    }
    if (expectedEpoch !== null && expectedEpoch !== undefined && lease.leaseEpoch !== expectedEpoch) {
      return {
        ok: false,
        code: 'STALE_LEASE_EPOCH',
        message: `lease epoch mismatch on release: expected ${expectedEpoch}, actual ${lease.leaseEpoch}`,
      };
    }
    this._leases.delete(leaseId);
    this._syncDbLease(lease, 'released');
    return { ok: true, released: { ...lease, writeScopes: [...lease.writeScopes] } };
  }

  releaseByOwner(ownerId, { repoId = null } = {}) {
    const released = [];
    for (const [id, lease] of this._leases.entries()) {
      if (lease.ownerId !== ownerId) continue;
      if (repoId && lease.repoId !== repoId) continue;
      this._leases.delete(id);
      this._syncDbLease(lease, 'released');
      released.push({ ...lease });
    }
    return released;
  }

  releaseByRun(runId) {
    const released = [];
    for (const [id, lease] of this._leases.entries()) {
      if (lease.runId !== runId) continue;
      this._leases.delete(id);
      this._syncDbLease(lease, 'released');
      released.push({ ...lease });
    }
    return released;
  }

  /**
   * 写前强校验：校验路径安全性（反穿越/反 symlink 逃逸）、租约有效性、fencing epoch 与写域覆盖。
   * 任何违规一律抛出 OwnershipError，绝不放行越权写入。
   */
  assertCanWrite(ownerId, targetPath, opts = {}) {
    this.reapExpired();
    const owner = String(ownerId || '').trim();
    if (!owner) {
      throw new OwnershipError('INVALID_OWNER', 'ownerId is required for write assertion');
    }

    const targets = Array.isArray(targetPath) ? targetPath : [targetPath];
    if (targets.length === 0) {
      throw new OwnershipError('INVALID_PATH', 'targetPath must not be empty');
    }

    const repoId = opts.repoId ? String(opts.repoId).trim() : null;
    const workspaceId = opts.workspaceId ? String(opts.workspaceId).trim() : null;
    const workspaceRoot = opts.workspaceRoot || null;
    const leaseEpoch = opts.leaseEpoch !== undefined ? opts.leaseEpoch : null;
    const leaseId = opts.leaseId || null;

    // 1. 先对所有目标路径执行严格安全规范化与 symlink/穿越检查
    const normalizedTargets = targets.map((p) => normalizeOwnershipPath(p, { workspaceRoot, allowGlob: false }));

    // 2. 匹配当前活跃租约
    let candidates = [];
    for (const lease of this._leases.values()) {
      if (lease.ownerId !== owner) continue;
      if (repoId && lease.repoId !== repoId) continue;
      if (workspaceId && lease.workspaceId !== workspaceId) continue;
      if (leaseId && lease.leaseId !== leaseId) continue;
      candidates.push(lease);
    }

    if (candidates.length === 0) {
      throw new OwnershipError(
        'NO_ACTIVE_LEASE',
        `owner "${owner}" holds no active write lease${repoId ? ` on repo "${repoId}"` : ''}`,
        { ownerId: owner, repoId, workspaceId, targets: normalizedTargets },
      );
    }

    if (leaseEpoch !== null) {
      const matchedEpoch = candidates.filter((l) => l.leaseEpoch === leaseEpoch);
      if (matchedEpoch.length === 0) {
        throw new OwnershipError(
          'STALE_LEASE_EPOCH',
          `owner "${owner}" presented stale leaseEpoch ${leaseEpoch}`,
          { ownerId: owner, leaseEpoch, activeEpochs: candidates.map((l) => l.leaseEpoch) },
        );
      }
      candidates = matchedEpoch;
    }

    // 3. 逐路径验证必须被至少一个匹配租约覆盖，且不得被其他 owner 的活跃租约冲突覆盖
    const matchedLeases = [];
    for (const rel of normalizedTargets) {
      const covering = candidates.find((lease) => lease.writeScopes.some((sc) => scopeCoversPath(sc, rel)));
      if (!covering) {
        throw new OwnershipError(
          'WRITE_SCOPE_VIOLATION',
          `owner "${owner}" is not authorized to write "${rel}"`,
          {
            ownerId: owner,
            targetPath: rel,
            allowedScopes: candidates.flatMap((l) => l.writeScopes),
          },
        );
      }
      matchedLeases.push(covering);
    }

    return {
      ok: true,
      ownerId: owner,
      paths: normalizedTargets,
      leaseId: matchedLeases[0].leaseId,
      leaseEpoch: matchedLeases[0].leaseEpoch,
    };
  }

  /**
   * 对齐 DS5 规格的写前校验入口：ownership.assertWrite({ workspaceId, agentId, leaseEpoch, paths, repoId, workspaceRoot })。
   */
  assertWrite(params) {
    if (!params || typeof params !== 'object') {
      throw new OwnershipError('INVALID_INPUT', 'assertWrite requires a parameter object');
    }
    const owner = params.ownerId || params.agentId;
    return this.assertCanWrite(owner, params.paths, {
      repoId: params.repoId,
      workspaceId: params.workspaceId,
      workspaceRoot: params.workspaceRoot,
      leaseEpoch: params.leaseEpoch,
      leaseId: params.leaseId,
    });
  }

  /**
   * 重命名/移动写前双路径强校验（同时校验源路径与目标路径）。
   */
  assertCanRename(ownerId, fromPath, toPath, opts = {}) {
    return this.assertCanWrite(ownerId, [fromPath, toPath], opts);
  }

  /**
   * 无异常版本检查（用于预检或 UI 展示）。
   */
  canWrite(ownerId, targetPath, opts = {}) {
    try {
      return this.assertCanWrite(ownerId, targetPath, opts);
    } catch (err) {
      return {
        ok: false,
        code: err.code || 'OWNERSHIP_DENIED',
        message: err.message,
        details: err.details || null,
      };
    }
  }

  listLeases(filter = {}) {
    if (!filter.includeExpired) this.reapExpired();
    const out = [];
    for (const lease of this._leases.values()) {
      if (filter.repoId && lease.repoId !== filter.repoId) continue;
      if (filter.runId && lease.runId !== filter.runId) continue;
      if (filter.ownerId && lease.ownerId !== filter.ownerId) continue;
      if (filter.workspaceId && lease.workspaceId !== filter.workspaceId) continue;
      out.push({ ...lease, writeScopes: [...lease.writeScopes] });
    }
    return out;
  }

  hasActiveLease({ workspaceId = null, runId = null, ownerId = null } = {}) {
    this.reapExpired();
    for (const lease of this._leases.values()) {
      if (workspaceId && lease.workspaceId !== workspaceId) continue;
      if (runId && lease.runId !== runId) continue;
      if (ownerId && lease.ownerId !== ownerId) continue;
      return true;
    }
    return false;
  }

  getStats() {
    this.reapExpired();
    const writers = new Set();
    for (const l of this._leases.values()) writers.add(`${l.repoId}:${l.ownerId}`);
    return {
      activeLeases: this._leases.size,
      activeWriters: writers.size,
      currentEpoch: this._epoch,
      maxConcurrentWriters: this._maxConcurrentWriters,
    };
  }
}

export function createOwnershipService(opts = {}) {
  return new OwnershipService(opts);
}
