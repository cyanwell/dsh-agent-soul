// test/v4-w6-git-worktrees-ownership.test.mjs
// Wave 6 Harness v4.0 DS5 端到端实测：
//   - project-config.mjs（Schema 校验、可信版本快照、防未授权覆盖与篡改检测）
//   - ownership.mjs（glob/前缀所有权租约、跨任务冲突、写前强校验、路径穿越与 symlink/junction 逃逸拦截）
//   - git-service.mjs（真实临时 Git 仓库、机器可读状态、独立临时索引快照不污暂存区、patch 应用与注入防护）
//   - worktrees.mjs（每任务隔离 Worktree、并发隔离写入、门禁合并、冲突/验证失败回滚不污主工作区、冷启动孤儿对账）
// 所有临时仓库创建在 os.tmpdir()，测试结束自动清理。

import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';

import {
  DEFAULT_PROJECT_CONFIG,
  PROJECT_CONFIG_REL_PATH,
  ProjectConfigError,
  computeConfigFingerprint,
  createProjectConfigManager,
  loadProjectConfig,
  validateProjectConfig,
} from '../src/harness/project-config.mjs';

import {
  DEFAULT_OWNERSHIP_LIMITS,
  OwnershipError,
  createOwnershipService,
  normalizeOwnershipPath,
  scopeCoversPath,
  scopesOverlap,
} from '../src/harness/ownership.mjs';

import {
  GitServiceError,
  assertSafeRefName,
  createGitService,
  extractPathsFromPatch,
} from '../src/harness/git-service.mjs';

import {
  WorktreeError,
  createWorktreeManager,
} from '../src/harness/worktrees.mjs';

function makeTmpDir(t, prefix = 'v4-w6-ds5-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => {
    try {
      fs.rmSync(dir, { recursive: true, force: true });
    } catch {
      // Windows 短暂句柄延迟时二次尝试
      try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
    }
  });
  return dir;
}

async function initTempGitRepo(t, gitService, prefix = 'v4-w6-repo-') {
  const root = makeTmpDir(t, prefix);
  const repoDir = path.join(root, 'repo');
  const worktreesRoot = path.join(root, 'worktrees');
  const registryPath = path.join(root, 'worktree-registry.json');
  fs.mkdirSync(repoDir, { recursive: true });
  fs.mkdirSync(worktreesRoot, { recursive: true });

  const initRes = await gitService.exec(repoDir, ['init', '-b', 'main']);
  assert.equal(initRes.ok, true, `git init failed: ${initRes.stderr}`);
  await gitService.exec(repoDir, ['config', 'user.name', 'Test Harness']);
  await gitService.exec(repoDir, ['config', 'user.email', 'test-harness@example.local']);
  await gitService.exec(repoDir, ['config', 'core.autocrlf', 'false']);

  fs.mkdirSync(path.join(repoDir, 'src'), { recursive: true });
  fs.writeFileSync(path.join(repoDir, 'README.md'), '# Sample Repo\n', 'utf8');
  fs.writeFileSync(path.join(repoDir, 'src', 'shared.mjs'), 'export const version = 1;\nexport const label = "base";\n', 'utf8');
  fs.writeFileSync(path.join(repoDir, 'src', 'keep.mjs'), 'export const keep = true;\n', 'utf8');

  const addRes = await gitService.exec(repoDir, ['add', '-A']);
  assert.equal(addRes.ok, true, `git add failed: ${addRes.stderr}`);
  const commitRes = await gitService.commit(repoDir, { message: 'chore: initial commit' });
  assert.equal(commitRes.ok, true);

  return {
    root,
    repoDir,
    worktreesRoot,
    registryPath,
    initialSha: commitRes.sha,
  };
}

// ============================================================================
// 1. project-config.mjs 测试
// ============================================================================

test('1.1 project-config: 默认配置加载与严格 Schema 校验', (t) => {
  const repoDir = makeTmpDir(t, 'v4-w6-cfg-');

  // 缺省文件时返回默认配置
  const defRes = loadProjectConfig(repoDir);
  assert.equal(defRes.ok, true);
  assert.equal(defRes.source, 'default');
  assert.equal(defRes.config.coding.ownership.strict, true);
  assert.equal(defRes.config.coding.ownership.maxConcurrentWriters, 4);
  assert.equal(defRes.config.coding.worktrees.isolation, 'per-task');

  // 合法配置通过校验
  const valid = validateProjectConfig({
    version: 1,
    coding: {
      worktrees: { enabled: true, isolation: 'per-task', cleanup: 'merged-clean-only', branchPrefix: 'harness' },
      review: { enabled: true, blockSeverities: ['P0', 'P1'], maxRounds: 5 },
      hooks: {
        preTool: ['scope-check'],
        postTool: ['audit-receipt'],
        preCommit: ['privacy-guard'],
        trustedScripts: {
          'scope-check': {
            path: 'scripts/scope-check.mjs',
            sha256: 'a'.repeat(64),
            timeoutMs: 5000,
          },
        },
      },
    },
  });
  assert.equal(valid.ok, true, `unexpected errors: ${valid.errors.join('; ')}`);

  // 非法配置必须拒绝（未知顶层键、路径穿越脚本、非法 branchPrefix、越界值）
  const invalid = validateProjectConfig({
    version: 1,
    unexpectedRoot: true,
    coding: {
      worktrees: { isolation: 'magic-mode', branchPrefix: '../evil' },
      ownership: { maxConcurrentWriters: 999, leaseTtlMs: 5000, renewIntervalMs: 6000 },
      hooks: {
        trustedScripts: {
          evil: { path: '../outside.mjs', sha256: 'not-a-sha256' },
        },
      },
    },
  });
  assert.equal(invalid.ok, false);
  assert.ok(invalid.errors.length >= 5, `expected >= 5 schema errors, got ${invalid.errors.length}`);
});

test('1.2 project-config: 可信版本快照、乐观并发防覆盖与未授权篡改检出', (t) => {
  const baseDir = makeTmpDir(t, 'v4-w6-cfg-trust-');
  const repoDir = path.join(baseDir, 'repo');
  const trustStorePath = path.join(baseDir, 'trust-store.json');
  fs.mkdirSync(repoDir, { recursive: true });

  const mgr = createProjectConfigManager({ trustStorePath });

  // 未授权角色（agent）禁止写入项目配置
  assert.throws(
    () => mgr.save(repoDir, DEFAULT_PROJECT_CONFIG, { actorRole: 'agent', approvedBy: 'worker-1' }),
    (err) => err instanceof ProjectConfigError && err.code === 'UNAUTHORIZED_CONFIG_WRITE',
  );

  // 合法用户保存配置并签发 revision 1 可信快照
  const saved1 = mgr.save(repoDir, {
    version: 1,
    coding: {
      worktrees: { enabled: true, isolation: 'per-task', cleanup: 'merged-clean-only' },
      ownership: { strict: true, maxConcurrentWriters: 4 },
      review: { enabled: true, blockSeverities: ['P0', 'P1'], maxRounds: 5 },
    },
  }, { expectedRevision: 0, actorRole: 'user', approvedBy: 'maintainer-1' });
  assert.equal(saved1.ok, true);
  assert.equal(saved1.snapshot.revision, 1);

  // 乐观锁：使用过期的 expectedRevision=0 再次覆盖必须失败
  assert.throws(
    () => mgr.save(repoDir, DEFAULT_PROJECT_CONFIG, { expectedRevision: 0, actorRole: 'user' }),
    (err) => err instanceof ProjectConfigError && err.code === 'CONFIG_REVISION_CONFLICT',
  );

  // 重启后从持久 trustStore 加载校验通过
  const mgrReloaded = createProjectConfigManager({ trustStorePath });
  const verified = mgrReloaded.verifyTrusted(repoDir);
  assert.equal(verified.ok, true);
  assert.equal(verified.revision, 1);
  assert.equal(verified.fingerprint, computeConfigFingerprint(saved1.snapshot.config));

  // 模拟磁盘配置遭未授权篡改（偷偷关闭 ownership.strict 并移除了 P0 审查阻断）
  const cfgPath = path.join(repoDir, PROJECT_CONFIG_REL_PATH);
  const tampered = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
  tampered.coding.ownership.strict = false;
  tampered.coding.review.blockSeverities = ['P2'];
  fs.writeFileSync(cfgPath, JSON.stringify(tampered, null, 2), 'utf8');

  const loadAfterTamper = mgrReloaded.load(repoDir);
  assert.equal(loadAfterTamper.ok, false);
  assert.equal(loadAfterTamper.code, 'UNTRUSTED_CONFIG_TAMPERED');
  assert.ok(loadAfterTamper.relaxations.some((r) => r.includes('ownership.strict')));
  assert.ok(loadAfterTamper.relaxations.some((r) => r.includes('P0')));
});

// ============================================================================
// 2. ownership.mjs 测试
// ============================================================================

test('2.1 ownership: 写域声明、跨 Worktree 冲突检测与目录/Glob 边界精度', () => {
  let fakeNow = 1_700_000_000_000;
  const ownership = createOwnershipService({ now: () => fakeNow });

  assert.equal(DEFAULT_OWNERSHIP_LIMITS.maxConcurrentWriters, 4);
  assert.equal(scopesOverlap('src/a', 'src/ab'), false, 'src/a must not conflict with src/ab');
  assert.equal(scopesOverlap('src/*.mjs', 'src/*.md'), false, 'disjoint extension globs must not conflict');
  assert.equal(scopesOverlap('src/**/*.mjs', 'src/harness/ownership.mjs'), true);
  assert.equal(scopeCoversPath('src/harness/*.mjs', 'src/harness/ownership.mjs'), true);
  assert.equal(scopeCoversPath('src/harness/*.mjs', 'src/harness/nested/a.mjs'), false);

  // Agent A 在 wt-1 获取 src/alpha 与 src/docs/*.md 写锁
  const leaseA = ownership.acquire({
    repoId: 'repo_demo',
    runId: 'run-1',
    agentId: 'agent-a',
    workspaceId: 'wt-1',
    writeScopes: ['src/alpha', 'src/docs/*.md'],
    ttlMs: 30_000,
  });
  assert.equal(leaseA.ok, true);

  // Agent B 在不同 Worktree (wt-2) 尝试申请重叠路径 src/alpha/core.mjs -> 跨 Worktree 冲突拦截！
  const conflictB = ownership.acquire({
    repoId: 'repo_demo',
    runId: 'run-1',
    agentId: 'agent-b',
    workspaceId: 'wt-2',
    writeScopes: ['src/alpha/core.mjs'],
  });
  assert.equal(conflictB.ok, false);
  assert.equal(conflictB.code, 'OWNERSHIP_CONFLICT');
  assert.equal(conflictB.conflicts[0].holderOwnerId, 'agent-a');

  // Agent B 申请不重叠的同前缀目录 src/alpha-extra 与不同扩展名 src/docs/*.mjs -> 允许！
  const leaseB = ownership.acquire({
    repoId: 'repo_demo',
    runId: 'run-1',
    agentId: 'agent-b',
    workspaceId: 'wt-2',
    writeScopes: ['src/alpha-extra', 'src/docs/*.mjs'],
  });
  assert.equal(leaseB.ok, true);

  // 正常写前校验放行（含大小写差异兼容）
  const okWrite = ownership.assertCanWrite('agent-a', 'SRC/Alpha/file.mjs', {
    repoId: 'repo_demo',
    workspaceId: 'wt-1',
    leaseEpoch: leaseA.lease.leaseEpoch,
  });
  assert.equal(okWrite.ok, true);

  // 越权写入必须抛出 OwnershipError
  assert.throws(
    () => ownership.assertCanWrite('agent-a', 'src/alpha-extra/x.mjs', { repoId: 'repo_demo' }),
    (err) => err instanceof OwnershipError && err.code === 'WRITE_SCOPE_VIOLATION',
  );

  // 重命名越权（源合法、目标越界）必须拦截
  assert.throws(
    () => ownership.assertCanRename('agent-a', 'src/alpha/a.mjs', 'src/beta/a.mjs', { repoId: 'repo_demo' }),
    (err) => err instanceof OwnershipError && err.code === 'WRITE_SCOPE_VIOLATION',
  );

  // TTL 过期 + 租约转移后，旧 Agent 持过期 leaseEpoch 迟到写入必须拦截
  const oldEpoch = leaseA.lease.leaseEpoch;
  fakeNow += 31_000;
  const leaseC = ownership.acquire({
    repoId: 'repo_demo',
    runId: 'run-2',
    agentId: 'agent-c',
    workspaceId: 'wt-3',
    writeScopes: ['src/alpha'],
  });
  assert.equal(leaseC.ok, true);
  assert.ok(leaseC.lease.leaseEpoch > oldEpoch);

  assert.throws(
    () => ownership.assertWrite({
      repoId: 'repo_demo',
      workspaceId: 'wt-1',
      agentId: 'agent-a',
      leaseEpoch: oldEpoch,
      paths: ['src/alpha/file.mjs'],
    }),
    (err) => err instanceof OwnershipError && err.code === 'NO_ACTIVE_LEASE',
  );

  // 并发写者上限（默认 4）校验
  ownership.releaseByOwner('agent-c');
  for (let i = 1; i <= 4; i++) {
    const r = ownership.acquire({
      repoId: 'repo_limit',
      runId: 'run-lim',
      agentId: `w-${i}`,
      workspaceId: `ws-${i}`,
      writeScopes: [`pkg/m${i}`],
    });
    assert.equal(r.ok, true);
  }
  const fifth = ownership.acquire({
    repoId: 'repo_limit',
    runId: 'run-lim',
    agentId: 'w-5',
    workspaceId: 'ws-5',
    writeScopes: ['pkg/m5'],
  });
  assert.equal(fifth.ok, false);
  assert.equal(fifth.code, 'WRITER_LIMIT_REACHED');
});

test('2.2 ownership: 路径穿越、非法路径与真实符号链接/Junction 逃逸拦截', (t) => {
  const baseDir = makeTmpDir(t, 'v4-w6-own-sec-');
  const wsDir = path.join(baseDir, 'workspace');
  const outsideDir = path.join(baseDir, 'outside-secret');
  fs.mkdirSync(path.join(wsDir, 'src'), { recursive: true });
  fs.mkdirSync(outsideDir, { recursive: true });
  fs.writeFileSync(path.join(outsideDir, 'vault.txt'), 'secret-data\n', 'utf8');

  const ownership = createOwnershipService();
  const lease = ownership.acquire({
    repoId: 'repo_sec',
    runId: 'run-sec',
    agentId: 'agent-sec',
    workspaceId: 'ws-sec',
    writeScopes: ['*'],
  });
  assert.equal(lease.ok, true);

  // 各类路径穿越与非法路径全部硬拒绝
  const badPaths = [
    '../outside-secret/vault.txt',
    'src/../../outside-secret/vault.txt',
    path.join(outsideDir, 'vault.txt'),
    'src/bad\0name.mjs',
    'src/CON.txt',
    'src/NUL',
    '\\\\?\\C:\\Windows\\System32\\drivers\\etc\\hosts',
  ];
  for (const p of badPaths) {
    assert.throws(
      () => ownership.assertCanWrite('agent-sec', p, { repoId: 'repo_sec', workspaceRoot: wsDir }),
      (err) => err instanceof OwnershipError && (err.code === 'PATH_TRAVERSAL' || err.code === 'INVALID_PATH'),
      `expected traversal/invalid error for: ${p}`,
    );
  }

  // 禁止在写域声明中使用 ..
  assert.throws(
    () => normalizeOwnershipPath('src/../outside', { allowGlob: true }),
    (err) => err instanceof OwnershipError && err.code === 'PATH_TRAVERSAL',
  );

  // 创建真实目录链接（Windows 使用无需管理员权限的 junction，POSIX 使用 dir symlink）指向工作区外部
  const escapeLink = path.join(wsDir, 'src', 'escape-link');
  const linkType = process.platform === 'win32' ? 'junction' : 'dir';
  fs.symlinkSync(outsideDir, escapeLink, linkType);

  // 即使 owner 持有全仓 '*' 租约，通过 symlink/junction 逃逸到工作区外的文件写入仍必须被拦截！
  assert.throws(
    () => ownership.assertCanWrite('agent-sec', 'src/escape-link/vault.txt', {
      repoId: 'repo_sec',
      workspaceRoot: wsDir,
    }),
    (err) => err instanceof OwnershipError && err.code === 'SYMLINK_ESCAPE',
  );
  assert.throws(
    () => ownership.assertCanWrite('agent-sec', 'src/escape-link/new-escaped-file.txt', {
      repoId: 'repo_sec',
      workspaceRoot: wsDir,
    }),
    (err) => err instanceof OwnershipError && err.code === 'SYMLINK_ESCAPE',
  );

  // 指向工作区内部合法目录的链接仍受所有权与路径验证（指向内部合法路径时不应误判逃逸）
  const internalTarget = path.join(wsDir, 'src', 'real-sub');
  fs.mkdirSync(internalTarget, { recursive: true });
  const internalLink = path.join(wsDir, 'src', 'safe-alias');
  fs.symlinkSync(internalTarget, internalLink, linkType);
  const safeRes = ownership.assertCanWrite('agent-sec', 'src/safe-alias/ok.mjs', {
    repoId: 'repo_sec',
    workspaceRoot: wsDir,
  });
  assert.equal(safeRes.ok, true);
  assert.equal(safeRes.paths[0], 'src/real-sub/ok.mjs');
});

// ============================================================================
// 3. git-service.mjs 真实临时 Git 仓库测试
// ============================================================================

test('3.1 git-service: inspect / status(Unicode) / 独立临时索引快照不污暂存区 / patch 应用与注入防护', async (t) => {
  const git = createGitService();
  const caps = await git.detectCapabilities();
  assert.ok(caps.version.major >= 2, `unexpected git version: ${caps.version.raw}`);

  const { repoDir, initialSha } = await initTempGitRepo(t, git, 'v4-w6-git-');

  const info = await git.inspect(repoDir);
  assert.equal(info.branch, 'main');
  assert.equal(info.headSha, initialSha);
  assert.ok(info.repoId.startsWith('repo_'));
  assert.equal(await git.revParse(repoDir, 'HEAD'), initialSha);

  // 注入防护：拒绝危险 ref 名称
  for (const badRef of ['-c', '--exec=evil', 'HEAD; echo pwned', 'main..evil', 'branch\0x']) {
    assert.throws(
      () => assertSafeRefName(badRef),
      (err) => err instanceof GitServiceError && err.code === 'INVALID_GIT_REF',
    );
  }

  // 在真实暂存区暂存一个文件，同时工作区有未暂存修改 + 中文 Unicode 未跟踪文件
  fs.writeFileSync(path.join(repoDir, 'staged-only.txt'), 'staged content\n', 'utf8');
  await git.exec(repoDir, ['add', 'staged-only.txt']);
  fs.writeFileSync(path.join(repoDir, 'src', 'shared.mjs'), 'export const version = 2;\nexport const label = "updated";\n', 'utf8');
  fs.writeFileSync(path.join(repoDir, 'src', '中文模块.mjs'), 'export const cn = "测试";\n', 'utf8');

  const stBefore = await git.status(repoDir);
  assert.equal(stBefore.clean, false);
  assert.deepEqual(stBefore.staged, ['staged-only.txt']);
  assert.deepEqual(stBefore.unstaged, ['src/shared.mjs']);
  assert.deepEqual(stBefore.untracked, ['src/中文模块.mjs']);

  // 生成候选快照（纳入未跟踪文件）——验证真实暂存区绝不被改写！
  const snap = await git.snapshot(repoDir, { mode: 'worktree' });
  assert.ok(snap.treeSha && snap.treeSha.length >= 40);
  assert.ok(snap.snapshotId && snap.snapshotId.length === 64);
  assert.ok(snap.changedPaths.includes('src/中文模块.mjs'));
  assert.ok(snap.changedPaths.includes('src/shared.mjs'));
  assert.ok(snap.patchBuffer.length > 0);

  const stAfter = await git.status(repoDir);
  assert.deepEqual(stAfter.staged, ['staged-only.txt'], 'snapshot must not mutate real git index');
  assert.deepEqual(stAfter.untracked, ['src/中文模块.mjs'], 'untracked file must remain untracked in real index');

  // 将该 patch 应用到另一个干净克隆（测试 checkPatch + applyPatch + ownership 联动拦截）
  const cloneDir = path.join(makeTmpDir(t, 'v4-w6-clone-'), 'clone');
  const cloneRes = await git.exec(path.dirname(cloneDir), ['clone', '-c', 'core.autocrlf=false', repoDir, cloneDir]);
  assert.equal(cloneRes.ok, true);

  const checkOk = await git.checkPatch(cloneDir, snap.patchBuffer);
  assert.equal(checkOk.ok, true);
  assert.ok(extractPathsFromPatch(snap.patchBuffer).includes('src/shared.mjs'));

  // 所有权仅授权 src/shared.mjs，尝试 apply 含 staged-only.txt 的 patch 必须被拦截且工作区保持干净
  const ownership = createOwnershipService();
  const limitedLease = ownership.acquire({
    repoId: info.repoId,
    runId: 'run-patch',
    agentId: 'patch-agent',
    workspaceId: 'ws-clone',
    writeScopes: ['src/shared.mjs'],
  });
  assert.equal(limitedLease.ok, true);

  await assert.rejects(
    () => git.applyPatch(cloneDir, snap.patchBuffer, {
      ownership,
      ownerId: 'patch-agent',
      repoId: info.repoId,
      workspaceId: 'ws-clone',
      leaseEpoch: limitedLease.lease.leaseEpoch,
    }),
    (err) => err instanceof OwnershipError && err.code === 'WRITE_SCOPE_VIOLATION',
  );
  assert.equal((await git.checkClean(cloneDir)).clean, true, 'failed ownership check must leave target clean');

  // 授予完整写域后成功应用 patch
  ownership.release(limitedLease.lease.leaseId);
  const fullLease = ownership.acquire({
    repoId: info.repoId,
    runId: 'run-patch',
    agentId: 'patch-agent',
    workspaceId: 'ws-clone',
    writeScopes: ['*'],
  });
  const applied = await git.applyPatch(cloneDir, snap.patchBuffer, {
    ownership,
    ownerId: 'patch-agent',
    repoId: info.repoId,
    workspaceId: 'ws-clone',
    leaseEpoch: fullLease.lease.leaseEpoch,
  });
  assert.equal(applied.ok, true);
  assert.equal(applied.applied, true);
  assert.equal(fs.readFileSync(path.join(cloneDir, 'src', '中文模块.mjs'), 'utf8'), 'export const cn = "测试";\n');
});

// ============================================================================
// 4. worktrees.mjs 端到端全生命周期、并发隔离、回滚不污主工作区与冷启动孤儿对账
// ============================================================================

test('worktree metadata and unavailable Git cannot be reported as an integration', async t=>{
 const {createCodingController}=await import('../src/harness/coding-http.mjs');
 const plain=createCodingController({persist:false,isReadonly:()=>false});
 const created=await plain.createWorktree({branch:'feature-only',realWorktree:false});
 assert.equal(created.ok,true);assert.equal(created.worktree.metadataOnly,true);
 const id=created.worktree.id;
 const denied=await plain.integrateWorktree(id,{approved:true});
 assert.equal(denied.ok,false);assert.equal(denied.code,'WORKTREE_METADATA_ONLY');assert.equal(denied.integrated,false);
 assert.equal((await plain.listWorktrees()).worktrees[0].status,'active');
 const gone=await plain.cleanupWorktree(id);
 assert.equal(gone.metadataOnly,true);assert.equal(gone.reclaimedBytes,0);
 assert.equal((await plain.listWorktrees()).count,0);
 const unavailable=await plain.createWorktree({branch:'must-be-real',realWorktree:true});
 assert.equal(unavailable.ok,false);assert.equal(unavailable.code,'WORKTREE_UNAVAILABLE');
 assert.equal((await plain.listWorktrees()).count,0);
 const root=fs.mkdtempSync(path.join(os.tmpdir(),'controller-wt-base-'));
 t.after(()=>fs.rmSync(root,{recursive:true,force:true,maxRetries:3}));
 let calls=0;
 const manager={getRecord:()=>null,listManaged:()=>[],createTaskWorktree:async()=>{calls++;throw Error('should not create')}};
 const ctl=createCodingController({persist:false,isReadonly:()=>false,repoRoot:root,worktreeManager:manager,
    gitService:{inspect:async()=>({topLevel:root,headSha:'a'.repeat(40)}),revParse:async()=>{throw Error('unknown ref')}}});
 const badBase=await ctl.createWorktree({branch:'must-be-real',realWorktree:true,baseRef:'missing'});
 assert.equal(badBase.code,'WORKTREE_BASE_UNAVAILABLE');assert.equal(calls,0);
});

test('integration revalidates the original lease, exact branch and authorized paths immediately before publishing',async t=>{
 const base=fs.mkdtempSync(path.join(os.tmpdir(),'as-merge-fence-'));
 t.after(()=>fs.rmSync(base,{recursive:true,force:true,maxRetries:3}));
 for(const mode of ['expired','released','rebound','changed-branch','extended-path','allowed-main','allowed-ref']){
  let now=1000;
  const authority=createOwnershipService({now:()=>now,defaultTtlMs:200});
  const writer={ownerId:'unit',repoId:'unit-repo',workspaceId:'unit-wt',runId:'unit-run',writeScopes:['src/**']};
  const grant=authority.acquire(writer);
  assert.equal(grant.ok,true);
  const head='a'.repeat(40),source='b'.repeat(40),candidate='c'.repeat(40);
  const target=mode==='allowed-ref'||mode==='released'?'other':'feature-a';
  const calls=[];
  const git={
    inspect:async()=>({branch:'feature-a',headSha:head}),
    revParse:async()=>head,
    checkClean:async()=>({clean:true,branch:{head:mode==='changed-branch'?'drift':'feature-a',oid:head}}),
    exec:async(_,args)=>{
      calls.push(args);
      if(args[0]==='diff')return {ok:true,stdout:'src/a.txt\0'+(mode==='extended-path'?'other.txt\0':'')};
      return {ok:true,stdout:'',stderr:''};
    },
    commit:async()=>({ok:true,sha:candidate,treeSha:'d'.repeat(40)})
  };
  const manager=createWorktreeManager({gitService:git,ownership:authority,
    worktreesRoot:base,registryPath:path.join(base,mode+'.json')});
  const record={...writer,status:'allocated',branch:'topic',agentId:'unit',repoRoot:base,
    gitCommonDir:base,worktreePath:base,baseSha:head,leaseId:grant.lease.leaseId,leaseEpoch:grant.lease.leaseEpoch};
  manager._records.set(writer.workspaceId,record);
  manager.diffWorktree=async()=>({clean:true,headSha:source,snapshotId:'selected',files:[],changedPaths:['src/a.txt']});
  const answer=await manager.mergeBackWithGate(writer.workspaceId,{
    expectedSnapshotId:'selected',targetBranch:target,leaseEpoch:grant.lease.leaseEpoch,
    verifyFn:async ({changedPaths})=>{
      changedPaths.push('other.txt');
      if(mode==='expired') now+=501;
      if(mode==='released'||mode==='rebound') authority.release(grant.lease.leaseId,grant.lease.leaseEpoch);
      if(mode==='rebound'){
        const next=authority.acquire(writer);
        assert.ok(next.ok);record.leaseId=next.lease.leaseId;record.leaseEpoch=next.lease.leaseEpoch;
      }
      return {ok:true};
    }
  });
  assert.ok(calls.some(args=>args[0]==='merge'&&args.at(-1)===source),'use the verified head, not a moving branch');
  const publish=calls.filter(args=>args[0]==='update-ref'||(args[0]==='merge'&&args[1]==='--ff-only'));
  assert.equal(publish.length,mode.startsWith('allowed')?1:0,mode);
  assert.equal(answer.ok,mode.startsWith('allowed'),mode);
  const expected={expired:'NO_ACTIVE_LEASE',released:'NO_ACTIVE_LEASE',rebound:'STALE_LEASE_EPOCH',
    'changed-branch':'TARGET_HEAD_DRIFT','extended-path':'INTEGRATION_SCOPE_CHANGED'};
  if(expected[mode])assert.equal(answer.code,expected[mode],mode);
 }
});

test('4.1 worktrees: 并发隔离写入、主工作区未提交改动保护、门禁合并与安全回收', async (t) => {
  const git = createGitService();
  const ownership = createOwnershipService({ defaultTtlMs: 120_000 });
  const { repoDir, worktreesRoot, registryPath, initialSha } = await initTempGitRepo(t, git, 'v4-w6-wt-');

  // 创建目标开发分支 dev（指向初始提交）
  assert.equal((await git.exec(repoDir, ['branch', 'dev', initialSha])).ok, true);

  // 在主工作区故意留下用户未提交本地修改 + 未跟踪笔记，验证整个过程主工作区毫发无损！
  const userDraftPath = path.join(repoDir, 'user-local-draft.txt');
  fs.writeFileSync(userDraftPath, 'do not touch user work\n', 'utf8');
  fs.writeFileSync(path.join(repoDir, 'README.md'), '# Sample Repo (user editing)\n', 'utf8');

  const manager = createWorktreeManager({
    gitService: git,
    ownership,
    worktreesRoot,
    registryPath,
  });

  // 并发创建两个隔离 Worktree：Agent A (src/alpha.mjs) 与 Agent B (src/beta.mjs)
  const wtA = await manager.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-wave6',
    agentId: 'agent-alpha',
    baseSha: initialSha,
    writeScopes: ['src/alpha.mjs'],
  });
  const wtB = await manager.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-wave6',
    agentId: 'agent-beta',
    baseSha: initialSha,
    writeScopes: ['src/beta.mjs'],
  });

  // 试图再创建重叠写域的 Agent C -> 必须失败并自动回滚清理 Worktree，不留残骸
  await assert.rejects(
    () => manager.createTaskWorktree({
      repoRoot: repoDir,
      runId: 'run-wave6',
      agentId: 'agent-gamma',
      baseSha: initialSha,
      writeScopes: ['src/alpha.mjs'],
    }),
    (err) => err instanceof WorktreeError && err.code === 'OWNERSHIP_CONFLICT',
  );

  // 绑定工作区
  const boundA = await manager.bindWorkspace('run-wave6', wtA.workspaceId);
  const boundB = await manager.bindWorkspace('run-wave6', wtB.workspaceId);
  assert.equal(boundA.status, 'active');
  assert.equal(boundB.status, 'active');

  // 两个 Agent 在各自隔离 Worktree 并发写入（先过所有权强校验）
  ownership.assertCanWrite('agent-alpha', 'src/alpha.mjs', {
    repoId: wtA.repoId,
    workspaceId: wtA.workspaceId,
    workspaceRoot: wtA.worktreePath,
    leaseEpoch: wtA.lease.leaseEpoch,
  });
  fs.writeFileSync(path.join(wtA.worktreePath, 'src', 'alpha.mjs'), 'export const alpha = 42;\n', 'utf8');

  ownership.assertCanWrite('agent-beta', 'src/beta.mjs', {
    repoId: wtB.repoId,
    workspaceId: wtB.workspaceId,
    workspaceRoot: wtB.worktreePath,
    leaseEpoch: wtB.lease.leaseEpoch,
  });
  fs.writeFileSync(path.join(wtB.worktreePath, 'src', 'beta.mjs'), 'export const beta = 99;\n', 'utf8');
  await git.exec(wtB.worktreePath, ['add', 'src/beta.mjs']);
  await git.commit(wtB.worktreePath, { message: 'feat: add beta module' });

  // 验证隔离性：wtA 看不到 beta.mjs，wtB 看不到 alpha.mjs，主工作区两者皆无且用户草稿完好
  assert.equal(fs.existsSync(path.join(wtA.worktreePath, 'src', 'beta.mjs')), false);
  assert.equal(fs.existsSync(path.join(wtB.worktreePath, 'src', 'alpha.mjs')), false);
  assert.equal(fs.existsSync(path.join(repoDir, 'src', 'alpha.mjs')), false);
  assert.equal(fs.existsSync(path.join(repoDir, 'src', 'beta.mjs')), false);

  // diffWorktree 获取审查快照
  const diffA = await manager.diffWorktree(wtA.workspaceId);
  assert.deepEqual(diffA.changedPaths, ['src/alpha.mjs']);
  assert.equal(diffA.ownershipViolations.length, 0);

  // 受保护分支门禁：未经 approved 禁止直接合入 main
  const deniedMain = await manager.mergeBackWithGate(wtA.workspaceId, {
    targetBranch: 'main',
    expectedSnapshotId: diffA.snapshotId,
  });
  assert.equal(deniedMain.ok, false);
  assert.equal(deniedMain.code, 'PROTECTED_BRANCH_DENIED');

  // 即使批准合入 main，因主工作区有用户未提交改动，必须拒绝覆盖主工作区！
  const blockedDirtyMain = await manager.mergeBackWithGate(wtA.workspaceId, {
    targetBranch: 'main',
    approved: true,
    expectedSnapshotId: diffA.snapshotId,
  });
  assert.equal(blockedDirtyMain.ok, false);
  assert.equal(blockedDirtyMain.code, 'MAIN_WORKTREE_DIRTY');

  // 合并到开发分支 dev：验证回调先在独立整合工作区看到新文件并放行
  let verifySawAlpha = false;
  const mergedA = await manager.mergeBackWithGate(wtA.workspaceId, {
    targetBranch: 'dev',
    expectedBase: initialSha,
    expectedSnapshotId: diffA.snapshotId,
    verifyFn: async ({ integrationPath }) => {
      verifySawAlpha = fs.existsSync(path.join(integrationPath, 'src', 'alpha.mjs'));
      return { ok: verifySawAlpha };
    },
  });
  assert.equal(mergedA.ok, true, `merge A failed: ${JSON.stringify(mergedA)}`);
  assert.equal(verifySawAlpha, true);

  // 紧接着合并 Agent B 到 dev（此时 dev 已有 alpha.mjs），并测试心跳续租
  const renewedB = ownership.renew(wtB.lease.leaseId, wtB.lease.leaseEpoch, { ttlMs: 120_000 });
  assert.equal(renewedB.ok, true);
  const diffB = await manager.diffWorktree(wtB.workspaceId);
  const mergedB = await manager.mergeBackWithGate(wtB.workspaceId, {
    targetBranch: 'dev',
    expectedBase: mergedA.mergedSha,
    expectedSnapshotId: diffB.snapshotId,
    verifyFn: async ({ integrationPath }) => ({
      ok: fs.existsSync(path.join(integrationPath, 'src', 'alpha.mjs'))
        && fs.existsSync(path.join(integrationPath, 'src', 'beta.mjs')),
    }),
  });
  assert.equal(mergedB.ok, true, `merge B failed: ${JSON.stringify(mergedB)}`);

  // 核对 dev 分支最终 Git tree 精确包含 alpha.mjs 与 beta.mjs
  const devTreeFiles = (await git.exec(repoDir, ['ls-tree', '-r', '--name-only', 'dev'])).stdout.trim().split(/\r?\n/);
  assert.ok(devTreeFiles.includes('src/alpha.mjs'));
  assert.ok(devTreeFiles.includes('src/beta.mjs'));

  // 核对主工作区完全零污染：用户未提交草稿与 README 修改毫发无损，HEAD 仍在 initialSha
  assert.equal(await git.revParse(repoDir, 'HEAD'), initialSha);
  assert.equal(fs.readFileSync(userDraftPath, 'utf8'), 'do not touch user work\n');
  assert.equal(fs.readFileSync(path.join(repoDir, 'README.md'), 'utf8'), '# Sample Repo (user editing)\n');

  // 安全清理门禁：活跃租约未释放前禁止清理
  const denyCleanLease = await manager.cleanupWorktree(wtB.workspaceId);
  assert.equal(denyCleanLease.ok, false);
  assert.equal(denyCleanLease.code, 'ACTIVE_LEASE');

  // 释放租约后，已合并且干净的 wtB 可安全回收
  ownership.release(wtB.lease.leaseId);
  const cleanedB = await manager.cleanupWorktree(wtB.workspaceId);
  assert.equal(cleanedB.ok, true);
  assert.equal(fs.existsSync(wtB.worktreePath), false);

  // wtA 仍有未跟踪文件（未在 wtA 内提交，通过 patch 整合），释放租约后非 force 仍拒绝删除脏工作区
  ownership.release(wtA.lease.leaseId);
  const denyDirtyA = await manager.cleanupWorktree(wtA.workspaceId);
  assert.equal(denyDirtyA.ok, false);
  assert.equal(denyDirtyA.code, 'DIRTY_WORKTREE');
});

test('4.2 worktrees: 异常回滚（验证失败 / 快照漂移 / 越权修改 / 真实合并冲突）绝不污染主工作区', async (t) => {
  const git = createGitService();
  const ownership = createOwnershipService({ defaultTtlMs: 120_000 });
  const { repoDir, worktreesRoot, registryPath, initialSha } = await initTempGitRepo(t, git, 'v4-w6-wt-fail-');
  const manager = createWorktreeManager({ gitService: git, ownership, worktreesRoot, registryPath });

  // 1) 验证回调失败回滚
  const wtVerify = await manager.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-fail',
    agentId: 'agent-v',
    baseSha: initialSha,
    writeScopes: ['src/v.mjs'],
  });
  fs.writeFileSync(path.join(wtVerify.worktreePath, 'src', 'v.mjs'), 'export const broken = true;\n', 'utf8');
  const diffV = await manager.diffWorktree(wtVerify.workspaceId);

  const failedVerify = await manager.mergeBackWithGate(wtVerify.workspaceId, {
    targetBranch: 'main',
    approved: true,
    expectedSnapshotId: diffV.snapshotId,
    verifyFn: async () => ({ ok: false, reason: 'unit test failed' }),
  });
  assert.equal(failedVerify.ok, false);
  assert.equal(failedVerify.code, 'VERIFICATION_FAILED');
  assert.equal(failedVerify.status, 'blocked');
  assert.equal(await git.revParse(repoDir, 'HEAD'), initialSha);
  assert.equal((await git.checkClean(repoDir)).clean, true);

  // 2) 审查后文件被改动导致 snapshot 不匹配 -> 门禁拒绝
  fs.writeFileSync(path.join(wtVerify.worktreePath, 'src', 'v.mjs'), 'export const sneaked = 1;\n', 'utf8');
  const snapMismatch = await manager.mergeBackWithGate(wtVerify.workspaceId, {
    targetBranch: 'main',
    approved: true,
    expectedSnapshotId: diffV.snapshotId,
  });
  assert.equal(snapMismatch.ok, false);
  assert.equal(snapMismatch.code, 'SNAPSHOT_MISMATCH');

  // 3) 越权修改（在 worktree 偷偷改动了 writeScopes 以外的 src/keep.mjs）-> 门禁拒绝
  fs.writeFileSync(path.join(wtVerify.worktreePath, 'src', 'keep.mjs'), 'export const keep = false;\n', 'utf8');
  const diffEvil = await manager.diffWorktree(wtVerify.workspaceId);
  assert.ok(diffEvil.ownershipViolations.length > 0);
  const scopeBlocked = await manager.mergeBackWithGate(wtVerify.workspaceId, {
    targetBranch: 'main',
    approved: true,
    expectedSnapshotId: diffEvil.snapshotId,
  });
  assert.equal(scopeBlocked.ok, false);
  assert.equal(scopeBlocked.code, 'WRITE_SCOPE_VIOLATION');
  assert.equal(await git.revParse(repoDir, 'HEAD'), initialSha);

  // 4) 真实合并冲突：wtC1 与 wtC2 改写 src/shared.mjs 同一行
  // 先释放 wtVerify 租约不阻塞其他测试
  ownership.release(wtVerify.lease.leaseId);

  const wtC1 = await manager.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-conflict-1',
    agentId: 'agent-c1',
    baseSha: initialSha,
    writeScopes: ['src/shared.mjs'],
  });
  fs.writeFileSync(path.join(wtC1.worktreePath, 'src', 'shared.mjs'), 'export const version = 100;\nexport const label = "c1";\n', 'utf8');
  await git.exec(wtC1.worktreePath, ['add', 'src/shared.mjs']);
  await git.commit(wtC1.worktreePath, { message: 'feat: c1 change' });
  const mergedC1 = await manager.mergeBackWithGate(wtC1.workspaceId, {
    targetBranch: 'main',
    approved: true,
  });
  assert.equal(mergedC1.ok, true);
  ownership.release(wtC1.lease.leaseId);

  // wtC2 基于旧的 initialSha 修改同一行，制造真实三方冲突
  const wtC2 = await manager.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-conflict-2',
    agentId: 'agent-c2',
    baseSha: initialSha,
    writeScopes: ['src/shared.mjs'],
  });
  fs.writeFileSync(path.join(wtC2.worktreePath, 'src', 'shared.mjs'), 'export const version = 200;\nexport const label = "c2";\n', 'utf8');
  await git.exec(wtC2.worktreePath, ['add', 'src/shared.mjs']);
  await git.commit(wtC2.worktreePath, { message: 'feat: c2 conflicting change' });

  const conflictRes = await manager.mergeBackWithGate(wtC2.workspaceId, {
    targetBranch: 'main',
    approved: true,
  });
  assert.equal(conflictRes.ok, false);
  assert.equal(conflictRes.status, 'blocked');
  assert.equal(conflictRes.code, 'MERGE_CONFLICT');
  assert.ok(conflictRes.conflictEvidence);
  assert.ok(fs.existsSync(wtC2.worktreePath), 'conflicted worktree must be preserved');

  // 主工作区仍处于 mergedC1 干净状态，零冲突残留、零污染！
  assert.equal(await git.revParse(repoDir, 'HEAD'), mergedC1.mergedSha);
  assert.equal((await git.checkClean(repoDir)).clean, true);

  // blocked 状态的 worktree 禁止被非 force 自动清理
  ownership.release(wtC2.lease.leaseId);
  const denyBlockedClean = await manager.cleanupWorktree(wtC2.workspaceId);
  assert.equal(denyBlockedClean.ok, false);
  assert.equal(denyBlockedClean.code, 'BLOCKED_WORKTREE');
});

test('4.3 worktrees: reconcileOrphans 冷启动孤儿对账（回收干净孤儿、保留脏孤儿、prune 缺失目录、保护未知外部工作区）', async (t) => {
  const git = createGitService();
  const { root, repoDir, worktreesRoot, registryPath, initialSha } = await initTempGitRepo(t, git, 'v4-w6-wt-rec-');

  const manager1 = createWorktreeManager({ gitService: git, worktreesRoot, registryPath });

  // 1. 干净孤儿（所属 run 已退出、无改动）-> 应自动回收
  const wtCleanOrphan = await manager1.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-dead-clean',
    agentId: 'agent-1',
    baseSha: initialSha,
  });

  // 2. 脏孤儿（所属 run 已退出，但有未保存改动）-> 必须保留现场，绝不强删！
  const wtDirtyOrphan = await manager1.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-dead-dirty',
    agentId: 'agent-2',
    baseSha: initialSha,
  });
  fs.writeFileSync(path.join(wtDirtyOrphan.worktreePath, 'unsaved-work.txt'), 'precious draft\n', 'utf8');

  // 3. 物理目录已被删除的孤儿 -> 应自动 prune
  const wtVanished = await manager1.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-dead-vanished',
    agentId: 'agent-3',
    baseSha: initialSha,
  });
  fs.rmSync(wtVanished.worktreePath, { recursive: true, force: true });

  // 4. 活跃 run 的 worktree -> 应保留为 active
  const wtActive = await manager1.createTaskWorktree({
    repoRoot: repoDir,
    runId: 'run-still-alive',
    agentId: 'agent-4',
    baseSha: initialSha,
  });

  // 5. 用户自己手动建的未知外部 worktree（不在登记表）-> 必须报告为 unmanaged 且毫发无损！
  const userExtWt = path.join(root, 'user-manual-worktree');
  const extRes = await git.exec(repoDir, ['worktree', 'add', '-b', 'user/manual-exp', userExtWt, initialSha]);
  assert.equal(extRes.ok, true);

  // 模拟进程冷启动重启：新建全新 WorktreeManager 实例执行对账
  const managerAfterRestart = createWorktreeManager({ gitService: git, worktreesRoot, registryPath });
  const report = await managerAfterRestart.reconcileOrphans(repoDir, {
    activeRunIds: ['run-still-alive'],
  });

  assert.ok(report.cleaned.some((x) => x.workspaceId === wtCleanOrphan.workspaceId), 'clean orphan should be cleaned');
  assert.equal(fs.existsSync(wtCleanOrphan.worktreePath), false);

  assert.ok(report.preserved.some((x) => x.workspaceId === wtDirtyOrphan.workspaceId && x.reason === 'dirty_worktree'));
  assert.equal(fs.existsSync(path.join(wtDirtyOrphan.worktreePath, 'unsaved-work.txt')), true, 'dirty orphan must be preserved');

  assert.ok(report.pruned.some((x) => x.workspaceId === wtVanished.workspaceId), 'vanished orphan should be pruned');
  assert.ok(report.active.some((x) => x.workspaceId === wtActive.workspaceId), 'active run worktree should stay active');

  assert.equal(report.unmanaged.length, 1);
  assert.equal(report.unmanaged[0].branch, 'user/manual-exp');
  assert.equal(fs.existsSync(userExtWt), true, 'unknown external worktree must never be deleted');
});
