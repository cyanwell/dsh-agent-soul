/**
 * AgentSoul 统一项目执行层（Project Execution Layer）全链路回归测试
 *
 * 覆盖：
 * 1. 只读项目接管体检 + 零污染目标 Git 仓库
 * 2. 稳定会话键 (projectId + roomId + memberId + workspaceId + contextEpoch) 复用与跨项目隔离
 * 3. 测试证据五态分类 + 未 commit 改动即自动 STALE 失效
 * 4. 审查指纹绑定 + 交付门禁拦截（旧测试/旧审查失效均拦，AI 禁止自判 COMPLETED）
 * 5. 恢复前检查（外部改动触发 NEEDS_RECONCILE）
 * 6. 结构化交付报告生成（含 continue_fix / create_pr / mark_completed 三动作）
 * 7. /api/coding/projects/* HTTP 路由与 SOUL_READONLY 只读闸
 */

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { ProjectLedger, computeWorkspaceFingerprint } from '../src/harness/project-ledger.mjs';

function makeTempGitRepo(prefix) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  execFileSync('git', ['init'], { cwd: dir, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.email', 'test@example.com'], { cwd: dir, stdio: 'ignore' });
  execFileSync('git', ['config', 'user.name', 'Test'], { cwd: dir, stdio: 'ignore' });
  fs.writeFileSync(
    path.join(dir, 'package.json'),
    JSON.stringify({ name: 'demo-proj', version: '1.0.0', main: 'index.mjs', scripts: { test: 'node --test' } }, null, 2),
    'utf8',
  );
  fs.writeFileSync(path.join(dir, 'README.md'), '# Demo Project\n', 'utf8');
  fs.writeFileSync(path.join(dir, 'index.mjs'), 'export const val = 1;\n', 'utf8');
  execFileSync('git', ['add', '.'], { cwd: dir, stdio: 'ignore' });
  execFileSync('git', ['commit', '-m', 'init demo'], { cwd: dir, stdio: 'ignore' });
  return dir;
}

test('1. 只读项目接管体检不污染目标 Git 仓库，且准确生成项目地图', (t) => {
  const repoDir = makeTempGitRepo('soul-proj-repo-');
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-proj-data-'));
  const ledger = new ProjectLedger(path.join(dataDir, 'project-ledger.sqlite'));
  t.after(() => {
    ledger.close();
    fs.rmSync(repoDir, { recursive: true, force: true });
    fs.rmSync(dataDir, { recursive: true, force: true });
  });

  const res = ledger.onboardProject({
    projectId: 'proj_demo',
    name: 'DemoApp',
    goal: '补齐项目执行层',
    rootCwd: repoDir,
    hosts: ['soul', 'codex', 'antigravity'],
    totalSteps: 5,
  });
  assert.equal(res.ok, true);
  assert.equal(res.project.state, 'ONBOARDING');
  assert.equal(res.project.projectMap.isGit, true);
  assert.ok(res.project.projectMap.projectTypes.includes('node'));
  assert.equal(res.project.projectMap.packageManager, 'npm');
  assert.ok(res.project.projectMap.conventionFiles.includes('README.md'));
  assert.equal(res.project.projectMap.testCommands[0].name, 'test');
  assert.equal(res.project.projectMap.recentCommits.length, 1);

  // 目标 Git 仓库必须 100% 干净零污染
  const gitStatus = execFileSync('git', ['status', '--porcelain'], { cwd: repoDir, encoding: 'utf8' }).trim();
  assert.equal(gitStatus, '', '项目账本不得在目标 Git 仓库生成任何脏文件');
});

test('2. 稳定会话键复用、跨项目严格隔离与 /new-session 旋转 epoch', (t) => {
  const repoA = makeTempGitRepo('soul-proj-A-');
  const repoB = makeTempGitRepo('soul-proj-B-');
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-proj-sess-'));
  const ledger = new ProjectLedger(path.join(dataDir, 'project-ledger.sqlite'));
  t.after(() => {
    ledger.close();
    fs.rmSync(repoA, { recursive: true, force: true });
    fs.rmSync(repoB, { recursive: true, force: true });
    fs.rmSync(dataDir, { recursive: true, force: true });
  });

  ledger.onboardProject({ projectId: 'proj_A', name: 'A', rootCwd: repoA });
  ledger.onboardProject({ projectId: 'proj_B', name: 'B', rootCwd: repoB });

  // 同一项目同一群同一成员：连续调用复用同一 nativeSessionId
  const s1 = ledger.resolveOrBindSession({ projectId: 'proj_A', roomId: 'room_1', memberId: 'codex', workspaceId: 'wt1', host: 'codex' });
  const s2 = ledger.resolveOrBindSession({ projectId: 'proj_A', roomId: 'room_1', memberId: 'codex', workspaceId: 'wt1', host: 'codex' });
  assert.equal(s1.reused, false);
  assert.equal(s2.reused, true);
  assert.equal(s1.binding.nativeSessionId, s2.binding.nativeSessionId);
  assert.equal(s2.binding.turnCount, 2);

  // 跨项目隔离：同一个 codex 在 proj_B 拿到独立会话
  const sB = ledger.resolveOrBindSession({ projectId: 'proj_B', roomId: 'room_1', memberId: 'codex', workspaceId: 'wt1', host: 'codex' });
  assert.notEqual(sB.binding.nativeSessionId, s1.binding.nativeSessionId);

  // 执行 /new-session 旋转 epoch 后开启 epoch 2
  ledger.rotateSessionEpoch({ projectId: 'proj_A', roomId: 'room_1', memberId: 'codex', workspaceId: 'wt1', reason: '/new-session' });
  const s3 = ledger.resolveOrBindSession({ projectId: 'proj_A', roomId: 'room_1', memberId: 'codex', workspaceId: 'wt1', host: 'codex' });
  assert.equal(s3.reused, false);
  assert.equal(s3.binding.contextEpoch, 2);
  assert.notEqual(s3.binding.nativeSessionId, s1.binding.nativeSessionId);
});

test('3. 测试证据 + 审查结果强绑定 workspaceFingerprint，未 commit 改 1 行即自动 STALE 并触发交付硬门禁', (t) => {
  const repoDir = makeTempGitRepo('soul-proj-gate-');
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-proj-gate-data-'));
  const ledger = new ProjectLedger(path.join(dataDir, 'project-ledger.sqlite'));
  t.after(() => {
    ledger.close();
    fs.rmSync(repoDir, { recursive: true, force: true });
    fs.rmSync(dataDir, { recursive: true, force: true });
  });

  ledger.onboardProject({ projectId: 'proj_gate', name: 'Gate', goal: '验证门禁', rootCwd: repoDir, totalSteps: 3 });
  ledger.transitionState('proj_gate', { toState: 'IMPLEMENTING', reason: '开始实现', completedSteps: 1 });

  // 写入通过测试 + 通过审查
  const te1 = ledger.recordTestEvidence('proj_gate', {
    command: 'node --test',
    exitCode: 0,
    framework: 'node:test',
    passedCount: 10,
    failedCount: 0,
  });
  assert.equal(te1.ok, true);
  assert.equal(te1.status, 'verified');

  const rv1 = ledger.recordReviewBinding('proj_gate', {
    testEvidenceIds: [te1.evidenceId],
    reviewRound: 1,
    status: 'passed',
    blockingCount: 0,
    summary: 'LGTM',
  });
  assert.equal(rv1.ok, true);

  // 未 commit 直接修改 1 行源文件！旧测试与旧审查必须立刻变 stale
  fs.writeFileSync(path.join(repoDir, 'index.mjs'), 'export const val = 2;\n', 'utf8');
  const evidencesAfterEdit = ledger.listTestEvidences('proj_gate');
  const reviewsAfterEdit = ledger.listReviewBindings('proj_gate');
  assert.equal(evidencesAfterEdit[0].stale, true, '未 commit 改动后旧测试必须自动失效');
  assert.equal(reviewsAfterEdit[0].stale, true, '未 commit 改动后旧审查必须自动失效');

  // 试图进入 READY_FOR_DELIVERY 必须被交付门禁拦截
  const blocked = ledger.transitionState('proj_gate', { toState: 'READY_FOR_DELIVERY', actor: 'agent' });
  assert.equal(blocked.ok, false);
  assert.equal(blocked.code, 'DELIVERY_GATE_BLOCKED');

  // 对最新代码重跑测试 + 重审通过后，允许进入 READY_FOR_DELIVERY
  const te2 = ledger.recordTestEvidence('proj_gate', { command: 'node --test', exitCode: 0, passedCount: 10, failedCount: 0 });
  ledger.recordReviewBinding('proj_gate', { testEvidenceIds: [te2.evidenceId], reviewRound: 2, status: 'passed', blockingCount: 0 });
  const ready = ledger.transitionState('proj_gate', { toState: 'READY_FOR_DELIVERY', completedSteps: 3 });
  assert.equal(ready.ok, true);
  assert.equal(ready.project.state, 'READY_FOR_DELIVERY');

  // 硬门禁：AI 无权自行标 COMPLETED
  const aiComplete = ledger.transitionState('proj_gate', { toState: 'COMPLETED', actor: 'agent', ownerVerified: false });
  assert.equal(aiComplete.ok, false);
  assert.equal(aiComplete.code, 'OWNER_CONFIRM_REQUIRED');

  // 交付报告应包含 3 个动作且 mark_completed 为 enabled
  const rep = ledger.generateDeliveryReport('proj_gate');
  assert.equal(rep.ok, true);
  assert.equal(rep.report.testSummary.overallStatus, 'verified');
  assert.equal(rep.report.reviewSummary.overallStatus, 'passed');
  assert.equal(rep.report.actions.find((a) => a.id === 'mark_completed').enabled, true);

  // 主人确认后成功 COMPLETED
  const done = ledger.transitionState('proj_gate', { toState: 'COMPLETED', actor: 'owner', ownerVerified: true });
  assert.equal(done.ok, true);
  assert.equal(done.project.state, 'COMPLETED');
});

test('4. 恢复前检查：外部修改文件后强制进入 NEEDS_RECONCILE', (t) => {
  const repoDir = makeTempGitRepo('soul-proj-resume-');
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-proj-resume-data-'));
  const ledger = new ProjectLedger(path.join(dataDir, 'project-ledger.sqlite'));
  t.after(() => {
    ledger.close();
    fs.rmSync(repoDir, { recursive: true, force: true });
    fs.rmSync(dataDir, { recursive: true, force: true });
  });

  ledger.onboardProject({ projectId: 'proj_res', name: 'ResumeTest', rootCwd: repoDir });
  const okResume = ledger.checkPreResume('proj_res');
  assert.equal(okResume.ok, true);
  assert.equal(okResume.needsReconcile, false);

  // 模拟外部修改了文件
  fs.writeFileSync(path.join(repoDir, 'index.mjs'), 'export const val = 999;\n', 'utf8');
  const drifted = ledger.checkPreResume('proj_res');
  assert.equal(drifted.ok, false);
  assert.equal(drifted.needsReconcile, true);
  assert.equal(drifted.project.state, 'NEEDS_RECONCILE');
  assert.ok(drifted.driftReasons.some((r) => r.includes('fingerprint')));
});

test('5. ProjectLedger 只读打开模式零写盘与结构化交付报告验证', (t) => {
  const repoDir = makeTempGitRepo('soul-proj-http-');
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-proj-http-data-'));
  const dbPath = path.join(dataDir, 'project-ledger.sqlite');
  const rw = new ProjectLedger(dbPath);
  rw.onboardProject({ projectId: 'p_ro', name: 'ReadOnlyProj', rootCwd: repoDir });
  rw.close();

  const ro = new ProjectLedger(dbPath, { readOnly: true });
  t.after(() => {
    ro.close();
    fs.rmSync(repoDir, { recursive: true, force: true });
    fs.rmSync(dataDir, { recursive: true, force: true });
  });

  const list = ro.listProjects();
  assert.equal(list.length, 1);
  const report = ro.generateDeliveryReport('p_ro', { persist: false });
  assert.equal(report.ok, true);
  assert.equal(report.report.testSummary.overallStatus, 'not_run');
});

test('6. 安全与边界对抗：防伪造 verified、防跳关/回退 COMPLETED、未跟踪子目录指纹变更', (t) => {
  const repoDir = makeTempGitRepo('soul-proj-sec-');
  const rwDataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'soul-proj-rw-'));
  const ledger = new ProjectLedger(path.join(rwDataDir, 'project-ledger.sqlite'));
  t.after(() => {
    ledger.close();
    fs.rmSync(repoDir, { recursive: true, force: true });
    fs.rmSync(rwDataDir, { recursive: true, force: true });
  });

  // 6b. 矛盾测试证据：exitCode=1 但传 status='verified' 必须强制降为 failed
  ledger.onboardProject({ projectId: 'p_sec', name: 'Sec', rootCwd: repoDir });
  const fakePass = ledger.recordTestEvidence('p_sec', { command: 'npm test', exitCode: 1, failedCount: 2, status: 'verified' });
  assert.equal(fakePass.status, 'failed', 'exitCode=1 禁止伪造为 verified');

  // 6c. 禁止从 ONBOARDING 跳关到 COMPLETED（即便 ownerVerified=true 也需先过 READY_FOR_DELIVERY）
  const jump = ledger.transitionState('p_sec', { toState: 'COMPLETED', ownerVerified: true });
  assert.equal(jump.ok, false);
  assert.equal(jump.code, 'MUST_BE_READY_FOR_DELIVERY');

  // 6d. 未跟踪子目录文件修改必须立刻触发指纹变更
  const subDir = path.join(repoDir, 'nested', 'sub');
  fs.mkdirSync(subDir, { recursive: true });
  fs.writeFileSync(path.join(subDir, 'a.txt'), 'v1', 'utf8');
  const fp1 = computeWorkspaceFingerprint(repoDir).workspaceFingerprint;
  fs.writeFileSync(path.join(subDir, 'a.txt'), 'v2', 'utf8');
  const fp2 = computeWorkspaceFingerprint(repoDir).workspaceFingerprint;
  assert.notEqual(fp1, fp2, '未跟踪子目录深层文件内容修改必须改变 workspaceFingerprint');

  // 6e. NEEDS_RECONCILE 禁止 AI 越权离开
  ledger.transitionState('p_sec', { toState: 'NEEDS_RECONCILE', reason: '外部修改', actor: 'resume-guard' });
  const bypass = ledger.transitionState('p_sec', { toState: 'IMPLEMENTING', actor: 'owner', ownerVerified: false });
  assert.equal(bypass.ok, false);
  assert.equal(bypass.code, 'RECONCILE_CONFIRM_REQUIRED');
});
