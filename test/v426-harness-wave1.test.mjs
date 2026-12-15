import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { Readable } from 'node:stream';
import { RunStore } from '../src/harness/run-store.mjs';
import { ToolExecutor } from '../src/harness/tool-executor.mjs';
import { createRunContextV1 } from '../src/harness/run-context.mjs';
import { runPtcScript } from '../src/harness/ptc-runtime.mjs';
import { reconcileRunForResume } from '../src/harness/resume-reconciliation.mjs';
import { createSessionBranchStore } from '../src/harness/session-branches.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { createPromptTraceStore } from '../src/harness/prompt-trace.mjs';
import { ReviewEngine } from '../src/harness/review-engine.mjs';
import { createWorktreeManager } from '../src/harness/worktrees.mjs';
import { createCodingController, handleCodingApi } from '../src/harness/coding-http.mjs';
import { createCuaApprovalQueue } from '../src/harness/cua-approval-queue.mjs';
import { createComputerUse, createPermissionGate } from '../src/computer-use/index.mjs';
import { handleHarnessApi } from '../src/harness/http.mjs';

function temporaryDirectory(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeContext(overrides = {}) {
  return createRunContextV1({
    runId: 'run-one', sessionId: 'session-one', turnId: 'turn-one', stepId: 'step-one',
    workspaceId: 'workspace-one', leaseEpoch: 1, execKey: '', domain: 'owner_private', ...overrides,
  });
}

function httpRequest({ method = 'GET', url = '/', headers = {}, body = null, remoteAddress = '127.0.0.1' } = {}) {
  const chunks = body === null ? [] : [Buffer.from(JSON.stringify(body))];
  const request = new Readable({ read() { while (chunks.length) this.push(chunks.shift()); this.push(null); } });
  request.method = method;
  request.url = url;
  request.headers = headers;
  request.socket = { remoteAddress };
  return request;
}

function httpResponse() {
  return {
    statusCode: 0, headers: {}, body: '', writableEnded: false, headersSent: false,
    writeHead(code, headers) { this.statusCode = code; this.headers = headers; this.headersSent = true; },
    end(body = '') { this.body = String(body); this.writableEnded = true; },
  };
}

test('1. ordinary and durable write calls return the shared ToolReceiptV1 contract', async () => {
  const store = new RunStore();
  store.createRun({ runId: 'durable', sessionId: 's', workspaceId: 'w', status: 'running' });
  const executor = new ToolExecutor({ runStore: store });
  executor.register({ name: 'write_file', effect: 'write', handler: async () => ({ ok: true, value: 'saved' }) });
  const ordinary = await executor.execute('write_file', { path: 'a.txt' }, {
    ...makeContext({ runId: 'ephemeral' }), callId: 'call-a', approved: true,
  });
  const durable = await executor.execute('write_file', { path: 'b.txt' }, {
    ...makeContext({ runId: 'durable' }), callId: 'call-b', approved: true,
  });
  for (const result of [ordinary, durable]) {
    assert.equal(result.ok, true);
    assert.deepEqual(Object.keys(result.toolReceipt).sort(), [
      'durationMs', 'effect', 'execKey', 'ok', 'phase', 'runId', 'stepId', 'toolName', 'turnId',
    ]);
    assert.equal(result.toolReceipt.effect, 'write');
    assert.equal(result.toolReceipt.phase, 'completed');
  }
  assert.notEqual(ordinary.toolReceipt.execKey, durable.toolReceipt.execKey);
  store.close();

  let observedRunId = '';
  const runtime = createHarnessRuntime({ loop: { config: {}, async turn(_sessionId, _onEvent, options) {
    observedRunId = options.runId;
    assert.match(observedRunId, /^ephemeral_[a-f0-9]{20}$/u);
    assert.equal(options.runContext.runId, observedRunId);
    assert.equal(options.taskRunManager.store.getRun(observedRunId).status, 'running');
    return { text: 'done', steps: 1 };
  } } });
  const ordinaryTurn = await runtime.runTurn('ordinary-session', 'hello');
  assert.equal(ordinaryTurn.ok, true);
  assert.equal(ordinaryTurn.runId, observedRunId);
  assert.equal(runtime.taskRunManager.store.getRun(observedRunId).status, 'completed');
  runtime.dispose();
});

test('2. timed out tool settlement cannot change its terminal RunStore receipt', async () => {
  const store = new RunStore();
  store.createRun({ runId: 'timeout-run', sessionId: 's', workspaceId: 'w', status: 'running' });
  const executor = new ToolExecutor({ runStore: store });
  executor.register({ name: 'slow_read', effect: 'read', timeoutMs: 10, handler: async () => new Promise((resolve) => setTimeout(() => resolve('late'), 50)) });
  const result = await executor.execute('slow_read', {}, {
    ...makeContext({ runId: 'timeout-run' }), callId: 'late-call', approved: true,
  });
  assert.equal(result.phase, 'timed_out');
  assert.equal(result.toolReceipt.phase, 'timed_out');
  await new Promise((resolve) => setTimeout(resolve, 65));
  assert.equal(store.getToolExecution(result.execKey).phase, 'timed_out');
  assert.equal(executor.lateSettlements.length, 1);
  store.close();
});

test('3. PTC records stable child keys and resumes at the first failed child', async () => {
  const executor = new ToolExecutor({ defaultTimeoutMs: 15 });
  let calls = 0;
  executor.register({ name: 'child_step', effect: 'read', timeoutMs: 15, handler: async () => {
    calls += 1;
    if (calls === 3) return new Promise((resolve) => setTimeout(() => resolve('late'), 80));
    return `done-${calls}`;
  } });
  const result = await runPtcScript({
    activeTools: executor,
    ctx: { ...makeContext({ runId: 'ptc-run', execKey: 'parent-key' }), callId: 'parent-call' },
    timeoutMs: 1000, computeMs: 80, maxToolCalls: 5,
    code: `await tools.child_step({ n: 1 }); await tools.child_step({ n: 2 }); await tools.child_step({ n: 3 }); return 'finished';`,
  });
  assert.equal(result.ok, false);
  assert.equal(result.ptcResumeReceipt.fallback, 'single_step');
  assert.equal(result.ptcResumeReceipt.completedChildren.length, 2);
  assert.deepEqual(result.ptcResumeReceipt.pendingChildren.map((child) => child.ordinal), [3]);
  assert.equal(result.ptcResumeReceipt.resumeFromOrdinal, 3);
  assert.notEqual(result.ptcResumeReceipt.completedChildren[0].execKey, result.ptcResumeReceipt.completedChildren[1].execKey);
});

test('4. RunStore restart restores steps, budget, and unresolved execution intent', () => {
  const dir = temporaryDirectory('agent-soul-run-');
  const dbPath = path.join(dir, 'runs.sqlite');
  let store = new RunStore({ dbPath });
  store.createRun({
    runId: 'restart-run', sessionId: 's', workspaceId: 'w', status: 'running',
    budget: { maxSteps: 8, maxToolCalls: 12 }, steps: [{ stepId: 'step-1', title: 'inspect', status: 'running' }],
  });
  store.recordToolIntent({ execKey: 'pending-key', runId: 'restart-run', turnId: 't', stepId: 'step-1', callId: 'c', toolName: 'remote_call', effect: 'network' });
  store.markToolRunning('pending-key');
  store.close();
  store = new RunStore({ dbPath });
  assert.deepEqual(store.getRun('restart-run').budget, { maxSteps: 8, maxToolCalls: 12 });
  assert.equal(store.getSteps('restart-run')[0].status, 'running');
  assert.equal(store.getToolExecution('pending-key').phase, 'running');
  store.close();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('5. /side session copies only frames through the selected sequence and grants no source authority', async () => {
  const sessions = new Map();
  const sessionStore = {
    load(id) { return sessions.get(id) || null; },
    create(_cwd, _preset, options) { const header = { id: 'side-session', cwd: '', type: 'session' }; sessions.set(header.id, { header, frames: [header] }); return header; },
    append(id, type, payload) { sessions.get(id).frames.push({ seq: sessions.get(id).frames.length, type, ...payload }); },
  };
  sessions.set('source-session', { header: { id: 'source-session', cwd: 'work' }, frames: [
    { seq: 0, type: 'session' }, { seq: 1, type: 'user', text: 'first' }, { seq: 2, type: 'event', kind: 'steer' }, { seq: 3, type: 'user', text: 'later' },
  ] });
  const branchStore = createSessionBranchStore({ sessionStore });
  const branch = branchStore.createSide({ sourceSessionId: 'source-session', sourceSeq: 2 });
  assert.equal(branch.permissionMode, 'plan');
  assert.equal(branch.readonly, true);
  assert.equal(branch.inheritPendingSteers, false);
  assert.equal(branch.inheritToolGrants, false);
  assert.equal(branch.inheritCuaGrant, false);
  assert.equal(branch.inheritWorkspaceLease, false);
  assert.deepEqual(sessions.get(branch.sessionId).frames.filter((frame) => frame.type === 'user').map((frame) => frame.text), ['first']);
  const sideResponse = httpResponse();
  await handleHarnessApi(httpRequest({ method: 'POST', url: '/api/harness/session/side', body: { sourceSessionId: 'source-session', sourceSeq: 2 } }), sideResponse, '/api/harness/session/side', {
    harnessRuntime: { createSideSession: () => branch },
  });
  assert.equal(sideResponse.statusCode, 201);
  assert.equal(JSON.parse(sideResponse.body).branch.permissionMode, 'plan');
});

test('6. Prompt Section Trace persists redacted source, hash, byte count, and pointer without prompt text', async () => {
  const dir = temporaryDirectory('agent-soul-trace-');
  const filePath = path.join(dir, 'trace.jsonl');
  const first = createPromptTraceStore({ filePath });
  first.record({ sessionId: 's', runId: 'r', turnId: 't', step: 2, sections: [
    { id: 'focus-state', text: 'Authorization: sample-redaction-text\nhello', pointer: 'prompt://section/1' },
    { id: 'runtime-note', text: '汉字' },
  ] });
  const restored = createPromptTraceStore({ filePath });
  const [row, unicodeRow] = restored.query('s');
  assert.equal(row.source, 'focus');
  assert.match(row.contentHash, /^[a-f0-9]{64}$/u);
  assert.ok(row.bytes > 0);
  assert.equal(row.pointer, 'prompt://section/1');
  assert.equal('text' in row, false);
  assert.equal(unicodeRow.chars, 2);
  assert.equal(unicodeRow.bytes, Buffer.byteLength('汉字'));
  assert.equal(fs.readFileSync(filePath, 'utf8').includes('sample-redaction-text'), false);
  const traceResponse = httpResponse();
  await handleHarnessApi(httpRequest({ url: '/api/harness/trace/s' }), traceResponse, '/api/harness/trace/s', {
    harnessRuntime: { getPromptTrace: (sessionId, options) => restored.query(sessionId, options) },
  });
  assert.equal(traceResponse.statusCode, 200);
  assert.equal(JSON.parse(traceResponse.body).traces.length, 2);
  fs.rmSync(dir, { recursive: true, force: true });
});

test('7. snapshot-bound hunk rollback changes only its selected hunk', async () => {
  const dir = temporaryDirectory('agent-soul-hunks-');
  const worktree = path.join(dir, 'worktree');
  fs.mkdirSync(worktree, { recursive: true });
  const file = path.join(worktree, 'sample.txt');
  let content = Array.from({ length: 16 }, (_, index) => `line-${index + 1}`).join('\n') + '\n';
  content = content.replace('line-2\n', 'changed-two\n').replace('line-14\n', 'changed-fourteen\n');
  fs.writeFileSync(file, content);
  const patchText = () => [
    'diff --git a/sample.txt b/sample.txt', '--- a/sample.txt', '+++ b/sample.txt',
    ...(content.includes('changed-two') ? ['@@ -1,5 +1,5 @@', ' line-1', '-line-2', '+changed-two', ' line-3', ' line-4', ' line-5'] : []),
    ...(content.includes('changed-fourteen') ? ['@@ -12,5 +12,5 @@', ' line-12', ' line-13', '-line-14', '+changed-fourteen', ' line-15', ' line-16'] : []),
    '',
  ].join('\n');
  const gitService = {
    async snapshot() {
      const patch = patchText();
      return { snapshotId: createHash('sha256').update(content).digest('hex'), treeSha: 'tree', headSha: 'head', patchText: patch, patchBuffer: Buffer.from(patch), changedPaths: ['sample.txt'], files: [{ path: 'sample.txt' }] };
    },
    async status() { return { clean: false }; },
    async checkPatch(_cwd, reversePatch) { return { ok: content.includes(reversePatch.includes('changed-two') ? 'changed-two' : 'changed-fourteen') }; },
    async applyPatch(_cwd, reversePatch) {
      if (reversePatch.includes('-changed-two')) content = content.replace('changed-two\n', 'line-2\n');
      else if (reversePatch.includes('-changed-fourteen')) content = content.replace('changed-fourteen\n', 'line-14\n');
      else return { ok: false, code: 'PATCH_TARGET_MISSING' };
      fs.writeFileSync(file, content);
      return { ok: true, applied: true };
    },
  };
  const workspaceId = 'workspace-hunk-test';
  const manager = createWorktreeManager({ gitService, registryPath: path.join(dir, 'registry.json') });
  manager._records.set(workspaceId, {
    workspaceId, repoId: 'repo', repoRoot: dir, gitCommonDir: dir, worktreePath: worktree,
    runId: 'hunk-run', agentId: 'coder', branch: 'harness/test', baseSha: 'head',
    status: 'active', writeScopes: [],
  });
  const diff = await manager.diffWorktree(workspaceId);
  assert.equal(diff.hunks.length, 2);
  const controller = createCodingController({ repoRoot: dir, dataDir: dir, worktreeManager: manager, persist: false, readonly: false });
  const hunksResponse = httpResponse();
  await handleCodingApi(httpRequest({ url: `/api/coding/worktrees/${workspaceId}/hunks` }), hunksResponse, new URL(`http://127.0.0.1/api/coding/worktrees/${workspaceId}/hunks`), {
    controller, isLoopbackReq: () => true, isReadonly: () => false,
  });
  assert.equal(hunksResponse.statusCode, 200);
  assert.equal(JSON.parse(hunksResponse.body).hunks.length, 2);
  const afterFirstRollback = diff.hunks[1];
  const revertResponse = httpResponse();
  await handleCodingApi(httpRequest({
    method: 'POST', url: `/api/coding/worktrees/${workspaceId}/hunks/${diff.hunks[0].hunkId}/revert`,
    body: { snapshotHash: diff.snapshotId },
  }), revertResponse, new URL(`http://127.0.0.1/api/coding/worktrees/${workspaceId}/hunks/${diff.hunks[0].hunkId}/revert`), {
    controller, isLoopbackReq: () => true, isReadonly: () => false, checkAuth: () => true,
  });
  assert.equal(revertResponse.statusCode, 200);
  const reverted = JSON.parse(revertResponse.body);
  assert.equal(reverted.ok, true, JSON.stringify(reverted));
  const finalText = fs.readFileSync(file, 'utf8').replace(/\r\n/gu, '\n');
  assert.equal(finalText.includes('line-2\n'), true);
  assert.equal(finalText.includes('changed-fourteen'), true);
  assert.ok(afterFirstRollback.hunkId);
  const stalePath = `/api/coding/worktrees/${workspaceId}/hunks/${afterFirstRollback.hunkId}/revert`;
  const staleResponse = httpResponse();
  await handleCodingApi(httpRequest({ method: 'POST', url: stalePath, body: { snapshotHash: diff.snapshotId } }), staleResponse, new URL(`http://127.0.0.1${stalePath}`), {
    controller, isLoopbackReq: () => true, isReadonly: () => false, checkAuth: () => true,
  });
  assert.equal(staleResponse.statusCode, 409);
  assert.equal(JSON.parse(staleResponse.body).code, 'SNAPSHOT_MISMATCH');
  fs.rmSync(dir, { recursive: true, force: true });
});

test('8. Computer Use stays closed without human approval and its HTTP control requires token and loopback', async () => {
  const queue = createCuaApprovalQueue({ timeoutMs: 30_000 });
  const auth = { ok: (req) => req.headers['x-soul-token'] === 'valid-token' };
  const target = { hwnd: '101', pid: 4, processName: 'editor', title: 'Editor', elevation: 'standard' };
  const provider = {
    name: 'test-provider', async listWindows() { return [target]; }, async inspectUiTree() { return { nodes: [] }; },
    async captureWindow() { return { contentType: 'image/png', data: '' }; }, async focusWindow() {}, async clickPoint() {},
    async typeText() {}, async pressHotkey() {}, async scroll() {}, async releaseInputs() {},
  };
  const runtime = createComputerUse({ provider, permissionGate: createPermissionGate({ confirmGrant: (details) => queue.request(details) }) });
  const context = { sessionId: 'owner-session', identityDomain: 'owner_private', channel: 'primary', sourceTrust: 'trusted' };
  const grantPromise = runtime.grantWindow(context, target.hwnd);
  await new Promise((resolve) => setImmediate(resolve));
  const requestId = queue.list()[0].requestId;
  const approvalPath = `/api/harness/computer-use/approvals/${requestId}/approve`;
  const weakApproval = httpResponse();
  await handleHarnessApi(httpRequest({ method: 'POST', url: approvalPath, headers: { 'x-soul-token': 'valid-token' }, body: { humanApproved: false } }), weakApproval, approvalPath, {
    computerUse: runtime, cuaApprovalQueue: queue, auth,
  });
  assert.equal(weakApproval.statusCode, 403);
  const humanApproval = httpResponse();
  await handleHarnessApi(httpRequest({ method: 'POST', url: approvalPath, headers: { 'x-soul-token': 'valid-token' }, body: { humanApproved: true } }), humanApproval, approvalPath, {
    computerUse: runtime, cuaApprovalQueue: queue, auth,
  });
  assert.equal(humanApproval.statusCode, 200);
  assert.equal((await grantPromise).ok, true);
  await assert.rejects(runtime.listWindows({ sessionId: 'social', identityDomain: 'social_isolated', channel: 'QQ', sourceTrust: 'trusted' }), (error) => error.code === 'CUA_SOCIAL_DOMAIN_DENIED');
  const stopRequest = httpRequest({ method: 'POST', url: '/api/harness/computer-use/emergency-stop', headers: { 'x-soul-token': 'valid-token' }, body: { ...context, reason: 'test-stop' } });
  const stopResponse = httpResponse();
  await handleHarnessApi(stopRequest, stopResponse, '/api/harness/computer-use/emergency-stop', { computerUse: runtime, cuaApprovalQueue: queue, auth });
  assert.equal(stopResponse.statusCode, 200);
  await runtime.dispose();

  const deps = { computerUse: runtime, cuaApprovalQueue: queue, auth };
  const deniedResponse = httpResponse();
  await handleHarnessApi(httpRequest({ url: '/api/harness/computer-use/approvals' }), deniedResponse, '/api/harness/computer-use/approvals', deps);
  assert.equal(deniedResponse.statusCode, 401);
  const remoteResponse = httpResponse();
  await handleHarnessApi(httpRequest({ url: '/api/harness/computer-use/approvals', headers: { 'x-soul-token': 'valid-token' }, remoteAddress: '203.0.113.9' }), remoteResponse, '/api/harness/computer-use/approvals', deps);
  assert.equal(remoteResponse.statusCode, 403);
});

test('9. ReviewEngine blocks when an independent Verifier was not supplied', async () => {
  const engine = new ReviewEngine();
  const result = await engine.run({
    snapshot: { files: [{ path: 'file.js', content: 'ok' }] },
    reviewer: async ({ snapshotHash }) => ({ complete: true, snapshotHash, findings: [], verificationPassed: true }),
  });
  assert.equal(result.status, 'blocked');
  assert.equal(result.passed, false);
  assert.ok(result.terminationReason.includes('verificationPassed'));
});

test('10. Resume reconciles unknown network effects as blocked and increments leaseEpoch', async () => {
  const store = new RunStore();
  store.createRun({ runId: 'resume-run', sessionId: 's', workspaceId: 'w', status: 'running', leaseEpoch: 1 });
  store.recordToolIntent({ execKey: 'external-key', runId: 'resume-run', turnId: 't', stepId: 'step-1', toolName: 'fetch_url', effect: 'network' });
  store.markToolRunning('external-key');
  const result = await reconcileRunForResume(store, 'resume-run');
  assert.equal(result.ok, false);
  assert.equal(result.status, 'blocked');
  assert.equal(result.leaseEpoch, 2);
  assert.equal(store.getRun('resume-run').leaseEpoch, 2);
  assert.equal(store.getToolExecution('external-key').phase, 'outcome_unknown');
  const sessionResumeResponse = httpResponse();
  await handleHarnessApi(httpRequest({ method: 'POST', url: '/api/harness/session/resume', body: { runId: 'resume-run' } }), sessionResumeResponse, '/api/harness/session/resume', {
    harnessRuntime: { resumeSession: async () => result },
  });
  assert.equal(sessionResumeResponse.statusCode, 409);
  assert.equal(JSON.parse(sessionResumeResponse.body).leaseEpoch, 2);
  const runResponse = httpResponse();
  await handleHarnessApi(httpRequest({ url: '/api/harness/runs/resume-run' }), runResponse, '/api/harness/runs/resume-run', {
    harnessRuntime: { taskRunManager: { store, getRunSnapshot: (id) => ({ runId: id }) } },
  });
  assert.equal(runResponse.statusCode, 200);
  assert.equal(JSON.parse(runResponse.body).run.runId, 'resume-run');
  store.close();
});
