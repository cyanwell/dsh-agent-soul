// src/harness/worktrees.mjs
// Wave 6 Harness v4.0 —— 每任务隔离 Git Worktree 全生命周期管理（W6-D）。
// 支持 createTaskWorktree / bindWorkspace / diffWorktree / mergeBackWithGate /
// cleanupWorktree / reconcileOrphans 冷启动孤儿对账。
// 硬规则：主工作区保持原有未提交改动、独立整合工作区演练合并与验证、
// 冲突保留现场与证据并转 blocked、禁止无条件 reset --hard / clean -fd / 强删未知工作区。
// 零新增依赖，纯 Node.js ESM，UTF-8 无 BOM。

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { GitService, assertSafeRefName } from './git-service.mjs';

export const WORKTREE_STATUSES = Object.freeze([
  'allocated',
  'active',
  'integrating',
  'merged',
  'blocked',
  'orphaned',
  'cleaned',
]);

const DEFAULT_PROTECTED_BRANCHES = Object.freeze(['main', 'master', 'release']);

export function parseDiffHunks(patchText, { workspaceId = '', snapshotId = '' } = {}) {
  const text = String(patchText || '');
  const fileBlocks = text.split(/(?=^diff --git )/m).filter((block) => block.startsWith('diff --git '));
  const hunks = [];
  const patches = new Map();
  for (const block of fileBlocks) {
    const paths = /^diff --git a\/(.+?) b\/(.+)$/mu.exec(block);
    const file = paths?.[2] || '';
    if (!file) continue;
    const lines = block.split(/\r?\n/u);
    let index = 0;
    while (index < lines.length) {
      const headerIndex = lines.findIndex((line, at) => at >= index && /^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/u.test(line));
      if (headerIndex < 0) break;
      const header = lines[headerIndex];
      const match = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$/u.exec(header);
      const nextHeader = lines.findIndex((line, at) => at > headerIndex && /^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/u.test(line));
      const endIndex = nextHeader < 0 ? lines.length : nextHeader;
      const bodyLines = lines.slice(headerIndex + 1, endIndex).filter((line, at, all) => {
        if (at === all.length - 1 && line === '' && endIndex === lines.length) return false;
        return line.startsWith(' ') || line.startsWith('+') || line.startsWith('-') || line.startsWith('\\');
      });
      const oldStart = Number(match[1]);
      const oldCount = Number(match[2] ?? 1);
      const newStart = Number(match[3]);
      const newCount = Number(match[4] ?? 1);
      const reverseHeader = `@@ -${newStart},${newCount} +${oldStart},${oldCount} @@${match[5]}`;
      const reverseBody = bodyLines.map((line) => line.startsWith('+') ? `-${line.slice(1)}` : (line.startsWith('-') ? `+${line.slice(1)}` : line));
      const beforeText = [header, ...bodyLines].join('\n');
      const reverseBlock = [
        `diff --git a/${file} b/${file}`,
        `--- a/${file}`,
        `+++ b/${file}`,
        reverseHeader,
        ...reverseBody,
        '',
      ].join('\n');
      const hunkId = crypto.createHash('sha256').update(`${workspaceId}\0${file}\0${bodyLines.join('\n')}`).digest('hex').slice(0, 32);
      const reversePatchRef = `hunk:${snapshotId}:${hunkId}`;
      patches.set(reversePatchRef, reverseBlock);
      hunks.push(Object.freeze({
        hunkId, workspaceId, snapshotId, file, oldStart, oldCount, newStart, newCount,
        preHash: crypto.createHash('sha256').update(beforeText).digest('hex'),
        postHash: crypto.createHash('sha256').update([reverseHeader, ...reverseBody].join('\n')).digest('hex'),
        reversePatchRef, reversible: true,
      }));
      index = endIndex;
    }
  }
  return { hunks, patches };
}

export class WorktreeError extends Error {
  constructor(code, message, details = null) {
    super(message);
    this.name = 'WorktreeError';
    this.code = code;
    if (details !== null) this.details = details;
  }
}

function sanitizeSegment(raw, fallback = 'item') {
  const s = String(raw || '').trim().replace(/[^A-Za-z0-9._-]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40);
  return s || fallback;
}

function normPathKey(p) {
  let abs = path.resolve(p);
  try { abs = fs.realpathSync(abs); } catch { /* ignore */ }
  return process.platform === 'win32' ? abs.toLowerCase() : abs;
}

function shortBranchName(fullRef) {
  if (!fullRef) return null;
  return fullRef.startsWith('refs/heads/') ? fullRef.slice('refs/heads/'.length) : fullRef;
}

function ensureDir(dirPath) {
  fs.mkdirSync(dirPath, { recursive: true });
}

function removeDirQuiet(dirPath) {
  try {
    if (dirPath && fs.existsSync(dirPath)) {
      fs.rmSync(dirPath, { recursive: true, force: true });
    }
  } catch {
    // ignore
  }
}

export class WorktreeManager {
  constructor(opts = {}) {
    this._git = opts.gitService || new GitService({ gitBin: opts.gitBin });
    this._ownership = opts.ownership || null;
    this._worktreesRoot = opts.worktreesRoot ? path.resolve(opts.worktreesRoot) : null;
    this._registryPath = opts.registryPath ? path.resolve(opts.registryPath) : null;
    this._branchPrefix = opts.branchPrefix || 'harness';
    this._protectedBranches = new Set(opts.protectedBranches || DEFAULT_PROTECTED_BRANCHES);
    this._records = new Map(); // workspaceId -> record

    if (this._registryPath && fs.existsSync(this._registryPath)) {
      this._loadRegistry(this._registryPath);
    }
  }

  _resolveRegistryPath(gitCommonDir) {
    if (this._registryPath) return this._registryPath;
    return path.join(gitCommonDir, 'harness-worktrees', 'registry.json');
  }

  _resolveWorktreesBase(gitCommonDir, repoId) {
    if (this._worktreesRoot) return path.join(this._worktreesRoot, repoId);
    return path.join(gitCommonDir, 'harness-worktrees', 'tasks');
  }

  _loadRegistry(regPath) {
    if (!regPath || !fs.existsSync(regPath)) return;
    try {
      const raw = JSON.parse(fs.readFileSync(regPath, 'utf8').replace(/^\uFEFF/, ''));
      if (raw && typeof raw === 'object' && raw.workspaces && typeof raw.workspaces === 'object') {
        for (const [id, rec] of Object.entries(raw.workspaces)) {
          if (!this._records.has(id)) {
            this._records.set(id, rec);
          }
        }
      }
    } catch {
      // 损坏的登记文件不阻塞后续显式对账
    }
  }

  _persistRegistry(gitCommonDir) {
    const regPath = this._resolveRegistryPath(gitCommonDir);
    ensureDir(path.dirname(regPath));
    const payload = {
      version: 1,
      updatedAt: new Date().toISOString(),
      workspaces: Object.fromEntries(this._records.entries()),
    };
    const tmp = `${regPath}.tmp.${process.pid}.${Date.now()}`;
    fs.writeFileSync(tmp, JSON.stringify(payload, null, 2) + '\n', 'utf8');
    fs.renameSync(tmp, regPath);
  }

  _getRecordOrThrow(workspaceId) {
    const rec = this._records.get(workspaceId);
    if (!rec) {
      throw new WorktreeError('UNKNOWN_WORKTREE', `unregistered workspaceId: ${workspaceId}`, { workspaceId });
    }
    return rec;
  }

  getRecord(workspaceId) {
    const rec = this._records.get(workspaceId);
    return rec ? JSON.parse(JSON.stringify(rec)) : null;
  }

  listManaged({ repoId = null, runId = null, status = null } = {}) {
    const out = [];
    for (const rec of this._records.values()) {
      if (repoId && rec.repoId !== repoId) continue;
      if (runId && rec.runId !== runId) continue;
      if (status && rec.status !== status) continue;
      out.push(JSON.parse(JSON.stringify(rec)));
    }
    return out;
  }

  /**
   * 为任务创建隔离 Git Worktree（绝不切换或污染用户主工作区）。
   */
  async createTaskWorktree(params) {
    if (!params || typeof params !== 'object') {
      throw new WorktreeError('INVALID_INPUT', 'createTaskWorktree requires parameters');
    }
    const repoRootInput = params.repoRoot || params.cwd;
    if (!repoRootInput) {
      throw new WorktreeError('INVALID_INPUT', 'repoRoot is required');
    }

    const info = await this._git.inspect(repoRootInput);
    this._loadRegistry(this._resolveRegistryPath(info.gitCommonDir));

    const runId = sanitizeSegment(params.runId, 'run');
    const agentId = sanitizeSegment(params.agentId || params.ownerId, 'agent');
    const taskId = params.taskId ? sanitizeSegment(params.taskId, 'task') : null;
    const baseSha = params.baseSha
      ? await this._git.revParse(info.topLevel, params.baseSha)
      : info.headSha;
    if (!baseSha) {
      throw new WorktreeError('EMPTY_REPOSITORY', 'cannot create task worktree before initial commit exists');
    }

    const rand = crypto.randomBytes(4).toString('hex');
    const workspaceId = params.workspaceId || `wt_${runId}_${agentId}_${rand}`;
    if (this._records.has(workspaceId)) {
      throw new WorktreeError('DUPLICATE_WORKSPACE_ID', `workspaceId already exists: ${workspaceId}`);
    }

    const branch = params.branchName
      ? assertSafeRefName(params.branchName, 'branchName')
      : assertSafeRefName(`${this._branchPrefix}/${runId}/${agentId}-${rand}`, 'branch');

    const baseDir = this._resolveWorktreesBase(info.gitCommonDir, info.repoId);
    ensureDir(baseDir);
    const worktreePath = path.join(baseDir, workspaceId);
    if (fs.existsSync(worktreePath)) {
      throw new WorktreeError('WORKTREE_PATH_EXISTS', `target worktree directory already exists: ${worktreePath}`);
    }

    const addRes = await this._git.exec(info.topLevel, [
      'worktree', 'add', '-b', branch, worktreePath, baseSha,
    ]);
    if (!addRes.ok) {
      throw new WorktreeError(
        'WORKTREE_CREATE_FAILED',
        `git worktree add failed: ${addRes.stderr.trim() || addRes.stdout.trim()}`,
        { branch, worktreePath, baseSha, stderr: addRes.stderr },
      );
    }

    // 若绑定了所有权服务且声明了 writeScopes，原子申请所有权租约（冲突则立即回滚 worktree）
    let lease = null;
    if (this._ownership && Array.isArray(params.writeScopes) && params.writeScopes.length > 0) {
      const acq = this._ownership.acquire({
        repoId: info.repoId,
        runId: params.runId || runId,
        agentId: params.agentId || agentId,
        ownerId: params.ownerId || params.agentId || agentId,
        workspaceId,
        writeScopes: params.writeScopes,
        ttlMs: params.ttlMs,
      });
      if (!acq.ok) {
        await this._git.exec(info.topLevel, ['worktree', 'remove', '--force', worktreePath]);
        await this._git.exec(info.topLevel, ['branch', '-D', branch]);
        removeDirQuiet(worktreePath);
        throw new WorktreeError(acq.code || 'OWNERSHIP_CONFLICT', acq.message, {
          conflicts: acq.conflicts || null,
          workspaceId,
        });
      }
      lease = acq.lease;
    }

    const nowIso = new Date().toISOString();
    const record = {
      workspaceId,
      repoId: info.repoId,
      repoRoot: info.topLevel,
      gitCommonDir: info.gitCommonDir,
      runId: String(params.runId || runId),
      agentId: String(params.agentId || params.ownerId || agentId),
      taskId,
      branch,
      worktreePath: fs.existsSync(worktreePath) ? fs.realpathSync(worktreePath) : path.resolve(worktreePath),
      baseSha,
      headSha: baseSha,
      status: 'allocated',
      writeScopes: lease ? [...lease.writeScopes] : (Array.isArray(params.writeScopes) ? [...params.writeScopes] : []),
      leaseId: lease ? lease.leaseId : null,
      leaseEpoch: lease ? lease.leaseEpoch : null,
      mergedSha: null,
      mergedTreeSha: null,
      conflictEvidence: null,
      createdAt: nowIso,
      updatedAt: nowIso,
    };

    this._records.set(workspaceId, record);
    this._persistRegistry(info.gitCommonDir);
    return { ...JSON.parse(JSON.stringify(record)), lease };
  }

  /**
   * 绑定任务与隔离 Worktree（校验物理目录与 Git worktree 注册一致，并激活/续租所有权）。
   */
  async bindWorkspace(runId, workspaceId, opts = {}) {
    const rec = this._getRecordOrThrow(workspaceId);
    if (rec.status === 'cleaned') {
      throw new WorktreeError('WORKTREE_ALREADY_CLEANED', `workspace ${workspaceId} has already been cleaned`);
    }
    if (runId && rec.runId !== String(runId)) {
      throw new WorktreeError(
        'WORKTREE_RUN_MISMATCH',
        `workspace ${workspaceId} belongs to run "${rec.runId}", not "${runId}"`,
      );
    }
    if (!fs.existsSync(rec.worktreePath)) {
      throw new WorktreeError('WORKTREE_MISSING', `worktree directory missing on disk: ${rec.worktreePath}`);
    }

    const registered = await this._git.listWorktrees(rec.repoRoot);
    const targetKey = normPathKey(rec.worktreePath);
    const found = registered.find((w) => normPathKey(w.path) === targetKey);
    if (!found) {
      throw new WorktreeError('WORKTREE_NOT_REGISTERED', `worktree not present in git worktree list: ${rec.worktreePath}`);
    }

    let lease = null;
    if (this._ownership) {
      if (rec.leaseId && (!opts.writeScopes || opts.writeScopes.length === 0)) {
        const ren = this._ownership.renew(rec.leaseId, rec.leaseEpoch, { ttlMs: opts.ttlMs });
        if (ren.ok) lease = ren.lease;
      }
      if (!lease && Array.isArray(opts.writeScopes) && opts.writeScopes.length > 0) {
        const acq = this._ownership.acquire({
          repoId: rec.repoId,
          runId: rec.runId,
          agentId: opts.agentId || rec.agentId,
          ownerId: opts.ownerId || opts.agentId || rec.agentId,
          workspaceId,
          writeScopes: opts.writeScopes,
          ttlMs: opts.ttlMs,
        });
        if (!acq.ok) {
          throw new WorktreeError(acq.code || 'OWNERSHIP_CONFLICT', acq.message, { conflicts: acq.conflicts || null });
        }
        lease = acq.lease;
        rec.leaseId = lease.leaseId;
        rec.leaseEpoch = lease.leaseEpoch;
        rec.writeScopes = [...lease.writeScopes];
      }
    }

    rec.headSha = found.head || rec.headSha;
    rec.status = 'active';
    rec.updatedAt = new Date().toISOString();
    this._persistRegistry(rec.gitCommonDir);

    return {
      workspaceId: rec.workspaceId,
      repoId: rec.repoId,
      repoRoot: rec.repoRoot,
      worktreePath: rec.worktreePath,
      runId: rec.runId,
      agentId: rec.agentId,
      branch: rec.branch,
      baseSha: rec.baseSha,
      headSha: rec.headSha,
      status: rec.status,
      writeScopes: [...rec.writeScopes],
      lease,
    };
  }

  /**
   * 计算隔离 Worktree 相对 baseSha 的差异与快照（含未跟踪文件，不污染暂存区）。
   */
  async diffWorktree(workspaceId, opts = {}) {
    const rec = this._getRecordOrThrow(workspaceId);
    if (!fs.existsSync(rec.worktreePath)) {
      throw new WorktreeError('WORKTREE_MISSING', `worktree missing: ${rec.worktreePath}`);
    }
    const mode = opts.includeUntracked === false ? 'tracked' : 'worktree';
    const [snap, st] = await Promise.all([
      this._git.snapshot(rec.worktreePath, { mode, baseRef: rec.baseSha }),
      this._git.status(rec.worktreePath),
    ]);
    const headSha = snap.headSha || await this._git.revParse(rec.worktreePath, 'HEAD');
    const parsedHunks = parseDiffHunks(snap.patchText, { workspaceId, snapshotId: snap.snapshotId });

    // 若绑定所有权且存在活跃租约，附带越权检查摘要
    const ownershipViolations = [];
    if (this._ownership && rec.writeScopes.length > 0 && snap.changedPaths.length > 0) {
      for (const rel of snap.changedPaths) {
        const chk = this._ownership.canWrite(rec.agentId, rel, {
          repoId: rec.repoId,
          workspaceId: rec.workspaceId,
          workspaceRoot: rec.worktreePath,
        });
        if (!chk.ok) {
          ownershipViolations.push({ path: rel, code: chk.code, message: chk.message });
        }
      }
    }

    rec.headSha = headSha;
    rec.updatedAt = new Date().toISOString();
    this._persistRegistry(rec.gitCommonDir);

    return {
      workspaceId: rec.workspaceId,
      branch: rec.branch,
      baseSha: rec.baseSha,
      headSha,
      snapshotId: snap.snapshotId,
      treeSha: snap.treeSha,
      clean: st.clean,
      files: snap.files,
      changedPaths: snap.changedPaths,
      patchBuffer: snap.patchBuffer,
      patchText: snap.patchText,
      hunks: parsedHunks.hunks,
      ownershipViolations,
    };
  }

  async revertHunk(workspaceId, hunkId, { snapshotHash = '' } = {}) {
    const rec = this._getRecordOrThrow(workspaceId);
    const blocked = (result) => {
      rec.status = 'blocked';
      rec.updatedAt = new Date().toISOString();
      try { this._persistRegistry(rec.gitCommonDir || path.resolve(rec.repoRoot, '.git')); } catch { /* registry persistence is best effort on a blocked receipt */ }
      return result;
    };
    const current = await this.diffWorktree(workspaceId);
    const hunk = current.hunks.find((item) => item.hunkId === String(hunkId));
    if (!hunk || !snapshotHash || snapshotHash !== current.snapshotId) {
      return blocked({ ok: false, status: 'blocked', code: 'SNAPSHOT_MISMATCH', workspaceId, expectedSnapshotHash: snapshotHash || null, actualSnapshotHash: current.snapshotId });
    }
    const absolute = path.resolve(rec.worktreePath, hunk.file);
    const rel = path.relative(rec.worktreePath, absolute);
    if (!rel || rel.startsWith('..') || path.isAbsolute(rel)) return blocked({ ok: false, status: 'blocked', code: 'HUNK_PATH_INVALID' });
    if (this._ownership && rec.writeScopes.length > 0) {
      const ownership = this._ownership.canWrite(rec.agentId, hunk.file, {
        repoId: rec.repoId, workspaceId: rec.workspaceId, workspaceRoot: rec.worktreePath,
      });
      if (!ownership.ok) return blocked({ ok: false, status: 'blocked', code: ownership.code || 'OWNERSHIP_CONFLICT', file: hunk.file });
    }
    let before;
    try { before = fs.readFileSync(absolute); } catch { return blocked({ ok: false, status: 'blocked', code: 'HUNK_FILE_MISSING' }); }
    const beforeHash = crypto.createHash('sha256').update(before).digest('hex');
    const parserResult = parseDiffHunks(current.patchText, { workspaceId, snapshotId: current.snapshotId });
    const reversePatch = parserResult.patches.get(hunk.reversePatchRef);
    if (!reversePatch || !hunk.reversible) return blocked({ ok: false, status: 'blocked', code: 'HUNK_NOT_REVERSIBLE' });
    const check = await this._git.checkPatch(rec.worktreePath, reversePatch, { index: false });
    if (!check.ok) return blocked({ ok: false, status: 'blocked', code: 'HUNK_REVERSE_CHECK_FAILED', file: hunk.file });
    const beforeApply = fs.readFileSync(absolute);
    if (crypto.createHash('sha256').update(beforeApply).digest('hex') !== beforeHash) {
      return blocked({ ok: false, status: 'blocked', code: 'FILE_HASH_CHANGED', file: hunk.file });
    }
    const applied = await this._git.applyPatch(rec.worktreePath, reversePatch, { index: false });
    if (!applied.ok) return blocked({ ok: false, status: 'blocked', code: applied.code || 'HUNK_REVERT_FAILED', file: hunk.file });
    const after = fs.readFileSync(absolute);
    const afterHash = crypto.createHash('sha256').update(after).digest('hex');
    if (afterHash === beforeHash) return blocked({ ok: false, status: 'blocked', code: 'HUNK_REVERT_NO_CHANGE', file: hunk.file, preHash: beforeHash, actualPostHash: afterHash });
    const verifiedAfterHash = crypto.createHash('sha256').update(fs.readFileSync(absolute)).digest('hex');
    if (verifiedAfterHash !== afterHash) return blocked({ ok: false, status: 'blocked', code: 'POST_HASH_CHANGED', file: hunk.file, preHash: beforeHash, expectedPostHash: afterHash, actualPostHash: verifiedAfterHash });
    const postDiff = await this.diffWorktree(workspaceId);
    const unchangedOtherHunksRemain = current.hunks
      .filter((item) => item.file === hunk.file && item.hunkId !== hunk.hunkId)
      .every((item) => postDiff.hunks.some((next) => next.hunkId === item.hunkId));
    if (postDiff.hunks.some((item) => item.hunkId === hunk.hunkId) || !unchangedOtherHunksRemain) {
      return blocked({ ok: false, status: 'blocked', code: 'HUNK_SCOPE_VALIDATION_FAILED', file: hunk.file, preHash: beforeHash, expectedPostHash: afterHash, actualPostHash: verifiedAfterHash });
    }
    return { ok: true, status: 'reverted', workspaceId, hunkId: hunk.hunkId, file: hunk.file, snapshotHash, preHash: beforeHash, expectedPostHash: afterHash, actualPostHash: verifiedAfterHash, changedPaths: [hunk.file] };
  }

  /**
   * 带完整门禁与独立整合工作区演练的安全合并回目标分支。
   * 保证：任一门禁失败、验证失败或发生冲突时，主工作区毫发无损，原任务 Worktree 与冲突证据完整保留。
   */
  async mergeBackWithGate(workspaceId, opts = {}) {
    const rec = this._getRecordOrThrow(workspaceId);
    if (rec.status === 'cleaned') {
      throw new WorktreeError('WORKTREE_ALREADY_CLEANED', `workspace ${workspaceId} is already cleaned`);
    }
    if (!fs.existsSync(rec.worktreePath)) {
      throw new WorktreeError('WORKTREE_MISSING', `worktree directory missing: ${rec.worktreePath}`);
    }

    // Bind the authority before any asynchronous Git work. A later lease
    // with the same owner is not the authorization for this review.
    const authority = this._ownership && rec.writeScopes.length > 0 ? Object.freeze({
      owner:rec.agentId, repoId:rec.repoId, workspaceId:rec.workspaceId,
      workspaceRoot:rec.worktreePath, leaseId:rec.leaseId,
      leaseEpoch:opts.leaseEpoch ?? rec.leaseEpoch,
    }) : null;
    const mainInfo = await this._git.inspect(rec.repoRoot);
    const targetBranch = opts.targetBranch
      ? assertSafeRefName(opts.targetBranch, 'targetBranch')
      : mainInfo.branch;
    if (!targetBranch) {
      throw new WorktreeError('NO_TARGET_BRANCH', 'targetBranch is required when main repository is detached');
    }

    // 1. 受保护分支门禁：用户未明确授权时不得合并到受保护分支
    if (this._protectedBranches.has(targetBranch) && opts.approved !== true && opts.allowProtectedBranch !== true) {
      return {
        ok: false,
        status: 'blocked',
        code: 'PROTECTED_BRANCH_DENIED',
        message: `merging into protected branch "${targetBranch}" requires explicit approval`,
        targetBranch,
      };
    }

    const targetRef = `refs/heads/${targetBranch}`;
    const targetHead = await this._git.revParse(rec.repoRoot, targetRef);

    // 2. 基底 HEAD 核对（防目标分支在审查后发生意外漂移）
    if (opts.expectedBase && targetHead !== opts.expectedBase) {
      return {
        ok: false,
        status: 'blocked',
        code: 'TARGET_HEAD_DRIFT',
        message: `target branch "${targetBranch}" HEAD drifted: expected ${opts.expectedBase}, actual ${targetHead}`,
        expectedBase: opts.expectedBase,
        actualHead: targetHead,
      };
    }

    // 3. 重新采集当前 Worktree 快照，校验审查快照一致性
    const diffInfo = await this.diffWorktree(workspaceId, { includeUntracked: opts.includeUntracked !== false });
    if (opts.expectedSnapshotId && diffInfo.snapshotId !== opts.expectedSnapshotId) {
      return {
        ok: false,
        status: 'blocked',
        code: 'SNAPSHOT_MISMATCH',
        message: `worktree changed after review: expected snapshot ${opts.expectedSnapshotId}, actual ${diffInfo.snapshotId}`,
        expectedSnapshotId: opts.expectedSnapshotId,
        actualSnapshotId: diffInfo.snapshotId,
      };
    }

    if (diffInfo.changedPaths.length === 0) {
      rec.status = 'merged';
      rec.mergedSha = targetHead;
      rec.updatedAt = new Date().toISOString();
      this._persistRegistry(rec.gitCommonDir);
      return {
        ok: true,
        status: 'merged',
        noOp: true,
        targetBranch,
        mergedSha: targetHead,
        changedPaths: [],
      };
    }

    // 4. 所有权越权硬门禁：所有实际变更文件必须位于已授权写域内
    const reviewedPaths = [...diffInfo.changedPaths];
    const enforceOwnership = () => {
      if (!authority) return null;
      try {
        if (!authority.leaseId || authority.leaseEpoch == null) {
          throw new WorktreeError('NO_ACTIVE_LEASE','missing task write lease');
        }
        if (rec.leaseId !== authority.leaseId || rec.leaseEpoch !== authority.leaseEpoch ||
            rec.repoId !== authority.repoId || rec.agentId !== authority.owner ||
            rec.workspaceId !== authority.workspaceId || rec.worktreePath !== authority.workspaceRoot) {
          throw new WorktreeError('STALE_LEASE_EPOCH','task authority changed during verification');
        }
        this._ownership.assertCanWrite(authority.owner,reviewedPaths,authority);
        return null;
      } catch (err) {
        rec.status = 'blocked';
        rec.conflictEvidence = {
          kind: 'ownership_violation',
          code: err.code || 'WRITE_SCOPE_VIOLATION',
          message: err.message,
          changedPaths: reviewedPaths,
          recordedAt: new Date().toISOString(),
        };
        rec.updatedAt = new Date().toISOString();
        this._persistRegistry(rec.gitCommonDir);
        return {
          ok: false,
          status: 'blocked',
          code: err.code || 'WRITE_SCOPE_VIOLATION',
          message: err.message,
          conflictEvidence: rec.conflictEvidence,
        };
      }
    };
    const denied = enforceOwnership();
    if (denied) return denied;

    // 5. 在独立临时整合 Worktree 上演练合并与最终验证（绝不触碰主工作区！）
    const integDir = path.join(
      os.tmpdir(),
      `agentsoul-integ-${rec.repoId}-${Date.now()}-${crypto.randomBytes(4).toString('hex')}`,
    );

    const prevStatus = rec.status;
    rec.status = 'integrating';
    rec.updatedAt = new Date().toISOString();
    this._persistRegistry(rec.gitCommonDir);

    let integCreated = false;
    try {
      const addInteg = await this._git.exec(rec.repoRoot, [
        'worktree', 'add', '--detach', integDir, targetHead,
      ]);
      if (!addInteg.ok) {
        throw new WorktreeError('INTEGRATION_WORKTREE_FAILED', `failed to create integration worktree: ${addInteg.stderr}`);
      }
      integCreated = true;

      // 在独立整合工作区上应用任务变更：
      // - 若任务分支相对 baseSha 有已提交历史且工作区干净，采用真实三方合并 (merge --no-ff --no-commit)
      // - 若包含未提交的工作区更改，采用二进制 patch 三方应用 (apply --3way --index)
      const wtClean = diffInfo.clean && diffInfo.headSha !== rec.baseSha;
      let conflictResult = null;

      if (wtClean) {
        const mergeRes = await this._git.exec(integDir, [
          'merge', '--no-ff', '--no-commit', diffInfo.headSha,
        ]);
        if (!mergeRes.ok) {
          const st = await this._git.status(integDir);
          conflictResult = {
            kind: 'git_merge_conflict',
            stderr: (mergeRes.stderr || mergeRes.stdout || '').trim(),
            conflictFiles: st.unmerged.length ? st.unmerged : diffInfo.changedPaths,
          };
        }
      } else {
        const applyRes = await this._git.applyPatch(integDir, diffInfo.patchBuffer, {
          index: true,
          threeWay: true,
        });
        if (!applyRes.ok) {
          const st = await this._git.status(integDir);
          conflictResult = {
            kind: 'patch_conflict',
            stderr: (applyRes.stderr || '').trim(),
            conflictFiles: st.unmerged.length ? st.unmerged : applyRes.affectedPaths,
          };
        }
      }

      if (conflictResult) {
        rec.status = 'blocked';
        rec.conflictEvidence = {
          ...conflictResult,
          targetBranch,
          targetHead,
          baseSha: rec.baseSha,
          snapshotId: diffInfo.snapshotId,
          recordedAt: new Date().toISOString(),
        };
        rec.updatedAt = new Date().toISOString();
        this._persistRegistry(rec.gitCommonDir);
        return {
          ok: false,
          status: 'blocked',
          code: 'MERGE_CONFLICT',
          message: `integration conflict merging "${rec.branch}" into "${targetBranch}"`,
          conflictEvidence: rec.conflictEvidence,
        };
      }

      // 6. 在独立整合工作区上执行最终验证回调（测试 / 审查门禁）
      if (typeof opts.verifyFn === 'function') {
        let verifyOut;
        try {
          verifyOut = await opts.verifyFn({
            integrationPath: integDir,
            workspaceId: rec.workspaceId,
            branch: rec.branch,
            targetBranch,
            targetHead,
            changedPaths: [...reviewedPaths],
            files: diffInfo.files,
            snapshotId: diffInfo.snapshotId,
          });
        } catch (err) {
          verifyOut = { ok: false, error: err.message };
        }
        const passed = verifyOut === true || (verifyOut && typeof verifyOut === 'object' && verifyOut.ok === true);
        if (!passed) {
          rec.status = 'blocked';
          rec.conflictEvidence = {
            kind: 'verification_failed',
            targetBranch,
            targetHead,
            snapshotId: diffInfo.snapshotId,
            detail: verifyOut && typeof verifyOut === 'object' ? verifyOut : { passed: false },
            recordedAt: new Date().toISOString(),
          };
          rec.updatedAt = new Date().toISOString();
          this._persistRegistry(rec.gitCommonDir);
          return {
            ok: false,
            status: 'blocked',
            code: 'VERIFICATION_FAILED',
            message: 'integration verification gate failed; main worktree untouched',
            verification: verifyOut,
            conflictEvidence: rec.conflictEvidence,
          };
        }
      }

      // 7. 门禁全部通过，在独立整合工作区生成最终提交并获取树指纹
      const commitMsg = opts.commitMessage
        || `harness: integrate ${rec.branch} (${rec.workspaceId})`;
      const committed = await this._git.commit(integDir, {
        message: commitMsg,
        authorName: opts.authorName || 'AgentSoul Harness',
        authorEmail: opts.authorEmail || 'harness@agentsoul.local',
      });

      // 8. 再次确认目标分支 HEAD 未发生竞态漂移
      const [latestTargetHead, changed] = await Promise.all([
        this._git.revParse(rec.repoRoot,targetRef),
        this._git.exec(integDir,['diff','--name-only','-z','--no-renames',targetHead,committed.sha,'--']),
      ]);
      const allowedPaths=new Set(reviewedPaths);
      if (!changed.ok || typeof changed.stdout!=='string' ||
          changed.stdout.split('\0').some(name=>name&&!allowedPaths.has(name))) {
        rec.status='blocked';
        rec.conflictEvidence={kind:'unreviewed_integration',recordedAt:new Date().toISOString()};
        this._persistRegistry(rec.gitCommonDir);
        return {ok:false,status:'blocked',code:'INTEGRATION_SCOPE_CHANGED',
          message:'integration changed paths outside the reviewed snapshot'};
      }
      if (latestTargetHead !== targetHead) {
        rec.status = 'blocked';
        rec.conflictEvidence = {
          kind: 'target_head_race',
          expectedHead: targetHead,
          actualHead: latestTargetHead,
          recordedAt: new Date().toISOString(),
        };
        rec.updatedAt = new Date().toISOString();
        this._persistRegistry(rec.gitCommonDir);
        return {
          ok: false,
          status: 'blocked',
          code: 'TARGET_HEAD_DRIFT',
          message: `target branch "${targetBranch}" moved during integration`,
          conflictEvidence: rec.conflictEvidence,
        };
      }

      // 9. 判断目标分支是否为用户主工作区当前检出分支
      const mainCheckedOutTarget = mainInfo.branch === targetBranch;
      if (mainCheckedOutTarget) {
        const mainClean = await this._git.checkClean(rec.repoRoot);
        if (!mainClean.clean) {
          // 硬规则：用户主工作区有未提交改动时，绝不覆盖主工作区！
          rec.status = 'blocked';
          rec.conflictEvidence = {
            kind: 'main_worktree_dirty',
            targetBranch,
            dirtyFiles: mainClean.dirtyFiles,
            candidateCommitSha: committed.sha,
            recordedAt: new Date().toISOString(),
          };
          rec.updatedAt = new Date().toISOString();
          this._persistRegistry(rec.gitCommonDir);
          return {
            ok: false,
            status: 'blocked',
            code: 'MAIN_WORKTREE_DIRTY',
            message: `refusing to mutate dirty main worktree on branch "${targetBranch}"`,
            dirtyFiles: mainClean.dirtyFiles,
            candidateCommitSha: committed.sha,
          };
        }

        // 主工作区干净：仅执行严格 fast-forward，绝不用 reset --hard
        if(mainClean.branch?.head!==targetBranch || mainClean.branch?.oid!==targetHead) {
          rec.status='blocked';
          rec.conflictEvidence={kind:'checkout_changed',recordedAt:new Date().toISOString()};
          this._persistRegistry(rec.gitCommonDir);
          return {ok:false,status:'blocked',code:'TARGET_HEAD_DRIFT',message:'checkout changed during verification'};
        }
        const leaseError=enforceOwnership();
        if(leaseError)return leaseError;
        const ffRes = await this._git.exec(rec.repoRoot, ['merge', '--ff-only', committed.sha]);
        if (!ffRes.ok) {
          rec.status = 'blocked';
          rec.conflictEvidence = {
            kind: 'ff_failed',
            stderr: ffRes.stderr,
            recordedAt: new Date().toISOString(),
          };
          rec.updatedAt = new Date().toISOString();
          this._persistRegistry(rec.gitCommonDir);
          return {
            ok: false,
            status: 'blocked',
            code: 'FAST_FORWARD_FAILED',
            message: `fast-forward update on "${targetBranch}" failed: ${ffRes.stderr}`,
          };
        }
      } else {
        // 目标不是主工作区检出分支：使用 CAS update-ref 原子推进，完全不触碰主工作区
        const leaseError=enforceOwnership();
        if(leaseError)return leaseError;
        const updRes = await this._git.exec(rec.repoRoot, [
          'update-ref', targetRef, committed.sha, targetHead,
        ]);
        if (!updRes.ok) {
          rec.status = 'blocked';
          rec.conflictEvidence = {
            kind: 'update_ref_failed',
            stderr: updRes.stderr,
            recordedAt: new Date().toISOString(),
          };
          rec.updatedAt = new Date().toISOString();
          this._persistRegistry(rec.gitCommonDir);
          return {
            ok: false,
            status: 'blocked',
            code: 'UPDATE_REF_FAILED',
            message: `atomic update-ref for "${targetBranch}" failed: ${updRes.stderr}`,
          };
        }
      }

      rec.status = 'merged';
      rec.mergedSha = committed.sha;
      rec.mergedTreeSha = committed.treeSha;
      rec.conflictEvidence = null;
      rec.updatedAt = new Date().toISOString();
      this._persistRegistry(rec.gitCommonDir);

      return {
        ok: true,
        status: 'merged',
        workspaceId: rec.workspaceId,
        targetBranch,
        baseSha: rec.baseSha,
        targetHeadBefore: targetHead,
        mergedSha: committed.sha,
        mergedTreeSha: committed.treeSha,
        snapshotId: diffInfo.snapshotId,
        changedPaths: diffInfo.changedPaths,
      };
    } catch (err) {
      if (rec.status === 'integrating') {
        rec.status = prevStatus;
        rec.updatedAt = new Date().toISOString();
        this._persistRegistry(rec.gitCommonDir);
      }
      throw err;
    } finally {
      if (integCreated) {
        await this._git.exec(rec.repoRoot, ['worktree', 'remove', '--force', integDir]);
        await this._git.exec(rec.repoRoot, ['worktree', 'prune']);
      }
      removeDirQuiet(integDir);
    }
  }

  /**
   * 安全清理隔离 Worktree。
   * 硬规则：仅自动回收已登记、无活跃租约、无未保存变更、非 blocked 且已整合的工作区；
   * 禁止无条件 reset --hard、clean -fd 或强制删除未知工作区。
   */
  async cleanupWorktree(workspaceId, opts = {}) {
    const rec = this._getRecordOrThrow(workspaceId);
    if (rec.status === 'cleaned') {
      return { ok: true, alreadyCleaned: true, workspaceId };
    }

    const force = opts.force === true;
    const deleteBranch = opts.deleteBranch !== false;

    // 1. 活跃租约检查
    if (!force && this._ownership && this._ownership.hasActiveLease({ workspaceId })) {
      return {
        ok: false,
        code: 'ACTIVE_LEASE',
        message: `refusing to clean worktree ${workspaceId} while ownership lease is active`,
      };
    }

    // 2. blocked 状态保留现场与冲突证据
    if (!force && rec.status === 'blocked') {
      return {
        ok: false,
        code: 'BLOCKED_WORKTREE',
        message: `refusing to auto-clean blocked worktree ${workspaceId} (conflict evidence preserved)`,
      };
    }

    const existsOnDisk = fs.existsSync(rec.worktreePath);
    if (existsOnDisk) {
      const curHead = await this._git.revParse(rec.worktreePath, 'HEAD');
      if (opts.expectedHead && curHead !== opts.expectedHead) {
        return {
          ok: false,
          code: 'EXPECTED_HEAD_MISMATCH',
          message: `expected HEAD ${opts.expectedHead}, actual ${curHead}`,
          expectedHead: opts.expectedHead,
          actualHead: curHead,
        };
      }

      if (!force) {
        const cleanCheck = await this._git.checkClean(rec.worktreePath);
        if (!cleanCheck.clean) {
          return {
            ok: false,
            code: 'DIRTY_WORKTREE',
            message: `refusing to clean dirty worktree ${workspaceId}`,
            dirtyFiles: cleanCheck.dirtyFiles,
          };
        }
        const hasUnmergedCommits = curHead !== rec.baseSha && rec.status !== 'merged';
        if (hasUnmergedCommits) {
          return {
            ok: false,
            code: 'UNMERGED_COMMITS',
            message: `refusing to clean worktree ${workspaceId} with unmerged commits`,
            headSha: curHead,
            baseSha: rec.baseSha,
          };
        }
      }

      const removeArgs = ['worktree', 'remove'];
      if (force) removeArgs.push('--force');
      removeArgs.push(rec.worktreePath);
      const rmRes = await this._git.exec(rec.repoRoot, removeArgs);
      if (!rmRes.ok) {
        return {
          ok: false,
          code: 'WORKTREE_REMOVE_FAILED',
          message: `git worktree remove failed: ${rmRes.stderr.trim()}`,
          stderr: rmRes.stderr,
        };
      }
    }

    await this._git.exec(rec.repoRoot, ['worktree', 'prune']);

    // 释放租约（force 场景）
    if (this._ownership && rec.leaseId) {
      this._ownership.release(rec.leaseId);
    }

    let branchDeleted = false;
    if (deleteBranch && rec.branch && rec.branch.startsWith(`${this._branchPrefix}/`)) {
      // 安全删除：已合并或相对 baseSha 无新提交时用 -d；已通过 patch 整合到目标分支时分支提交可能未被直接 merge，允许 -D 删除仅属于 harness 前缀的已合并分支
      const flag = (force || rec.status === 'merged') ? '-D' : '-d';
      const brRes = await this._git.exec(rec.repoRoot, ['branch', flag, rec.branch]);
      branchDeleted = brRes.ok;
    }

    rec.status = 'cleaned';
    rec.cleanedAt = new Date().toISOString();
    rec.updatedAt = rec.cleanedAt;
    this._persistRegistry(rec.gitCommonDir);

    return {
      ok: true,
      workspaceId,
      branchDeleted,
      cleanedAt: rec.cleanedAt,
    };
  }

  /**
   * 冷启动孤儿对账：
   * - 对比持久化登记表、git worktree list 与磁盘目录；
   * - 仅自动回收「已登记 + 非活跃 run + 无活跃租约 + 干净 + 已整合/无未整合提交」的孤儿；
   * - 脏或未整合孤儿回收其过期租约但保留现场并标记 preserved；
   * - 目录已缺失的残留元数据自动 prune；
   * - 未知外部 worktree 标记为 unmanaged，绝不触碰或删除！
   */
  async reconcileOrphans(repoRoot, opts = {}) {
    const info = await this._git.inspect(repoRoot);
    const regPath = this._resolveRegistryPath(info.gitCommonDir);
    this._loadRegistry(regPath);

    const activeRunSet = new Set((opts.activeRunIds || []).map(String));
    const gitWorktrees = await this._git.listWorktrees(info.topLevel);
    const mainKey = normPathKey(info.topLevel);

    const managedByPath = new Map();
    for (const rec of this._records.values()) {
      if (rec.repoId !== info.repoId) continue;
      managedByPath.set(normPathKey(rec.worktreePath), rec);
    }

    const report = {
      repoId: info.repoId,
      cleaned: [],
      preserved: [],
      pruned: [],
      unmanaged: [],
      active: [],
    };

    let needPrune = false;

    // 1. 遍历已登记记录
    for (const rec of this._records.values()) {
      if (rec.repoId !== info.repoId) continue;
      if (rec.status === 'cleaned') continue;

      if (activeRunSet.has(rec.runId)) {
        report.active.push({ workspaceId: rec.workspaceId, runId: rec.runId, path: rec.worktreePath });
        continue;
      }

      const existsOnDisk = fs.existsSync(rec.worktreePath);
      if (!existsOnDisk) {
        needPrune = true;
        if (this._ownership && rec.leaseId) this._ownership.release(rec.leaseId);
        rec.status = 'cleaned';
        rec.updatedAt = new Date().toISOString();
        report.pruned.push({ workspaceId: rec.workspaceId, branch: rec.branch, reason: 'directory_missing' });
        continue;
      }

      // 若该 run 已不在活跃列表且租约过期/已退出，先检查是否安全可回收
      const hasLease = this._ownership ? this._ownership.hasActiveLease({ workspaceId: rec.workspaceId }) : false;
      if (hasLease) {
        report.preserved.push({
          workspaceId: rec.workspaceId,
          path: rec.worktreePath,
          reason: 'active_lease',
        });
        continue;
      }

      if (rec.status === 'blocked') {
        report.preserved.push({
          workspaceId: rec.workspaceId,
          path: rec.worktreePath,
          reason: 'blocked_with_evidence',
        });
        continue;
      }

      const cleanCheck = await this._git.checkClean(rec.worktreePath);
      const curHead = await this._git.revParse(rec.worktreePath, 'HEAD');
      const hasUnmerged = curHead !== rec.baseSha && rec.status !== 'merged';

      if (cleanCheck.clean && !hasUnmerged) {
        const res = await this.cleanupWorktree(rec.workspaceId, { deleteBranch: true });
        if (res.ok) {
          report.cleaned.push({ workspaceId: rec.workspaceId, branch: rec.branch, reason: 'orphan_clean' });
        } else {
          rec.status = 'orphaned';
          rec.updatedAt = new Date().toISOString();
          report.preserved.push({ workspaceId: rec.workspaceId, path: rec.worktreePath, reason: res.code });
        }
      } else {
        // 绝不强删脏工作区或未整合提交，标记为 orphaned 并保留现场
        rec.status = 'orphaned';
        rec.headSha = curHead;
        rec.updatedAt = new Date().toISOString();
        report.preserved.push({
          workspaceId: rec.workspaceId,
          path: rec.worktreePath,
          reason: !cleanCheck.clean ? 'dirty_worktree' : 'unmerged_commits',
          dirtyFiles: cleanCheck.dirtyFiles,
        });
      }
    }

    // 2. 遍历 Git 实际 worktree 列表，识别未知外部 worktree 与 prunable 条目
    for (const wt of gitWorktrees) {
      const key = normPathKey(wt.path);
      if (key === mainKey) continue;
      if (wt.prunable) {
        needPrune = true;
        if (!managedByPath.has(key)) {
          report.pruned.push({ path: wt.path, branch: shortBranchName(wt.branch), reason: 'git_prunable' });
        }
        continue;
      }
      if (!managedByPath.has(key)) {
        // 硬规则：绝不删除未知工作区
        report.unmanaged.push({
          path: wt.path,
          branch: shortBranchName(wt.branch),
          head: wt.head,
        });
      }
    }

    if (needPrune) {
      await this._git.exec(info.topLevel, ['worktree', 'prune']);
    }

    this._persistRegistry(info.gitCommonDir);
    return report;
  }
}

// 提供 DS5 规格对齐别名方法
WorktreeManager.prototype.create = WorktreeManager.prototype.createTaskWorktree;
WorktreeManager.prototype.bind = WorktreeManager.prototype.bindWorkspace;
WorktreeManager.prototype.integrate = WorktreeManager.prototype.mergeBackWithGate;
WorktreeManager.prototype.cleanup = WorktreeManager.prototype.cleanupWorktree;
WorktreeManager.prototype.reconcile = WorktreeManager.prototype.reconcileOrphans;

export function createWorktreeManager(opts = {}) {
  return new WorktreeManager(opts);
}
