// test/v4-w6-developer-coding-http.test.mjs
// AgentSoul v4 Wave 6.5 — Coding 控制面、统一开发者账号 RFC 8628 状态机与前端零硬编码色值守卫单测

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { fileURLToPath } from 'node:url';

import {
  createCodingController,
  handleCodingApi,
  isCodingApiPath,
} from '../src/harness/coding-http.mjs';

import {
  DEVICE_FLOW_STATES,
  createMemorySecretStore,
  createDevAccountService,
  handleDevAccountApi,
  isDevAccountPath,
} from '../src/web/dev-account-http.mjs';

import {
  SUBMISSION_KINDS,
  WORKBENCH_STEPS,
  formatIsotropyView,
  buildContributionPreview,
  mountDeveloperWorkbench,
} from '../src/web/shared/developer-workbench.js';

import {
  CODING_PANEL_TABS,
  normalizeCodingConfig,
  mountCodingPanel,
} from '../src/web/shared/coding-panel.js';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeReq({ method = 'GET', url = '/', body = null, headers = {}, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.url = url;
  req.headers = { ...headers };
  req.socket = { remoteAddress };
  req.destroy = () => {};
  process.nextTick(() => {
    if (body !== null && body !== undefined) {
      const raw = typeof body === 'string' ? body : JSON.stringify(body);
      req.emit('data', Buffer.from(raw, 'utf8'));
    }
    req.emit('end');
  });
  return req;
}

function makeRes() {
  let statusCode = 0;
  let headers = {};
  let rawBody = '';
  return {
    writableEnded: false,
    headersSent: false,
    writeHead(code, hdrs = {}) {
      statusCode = code;
      headers = hdrs;
      this.headersSent = true;
    },
    end(chunk = '') {
      rawBody += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk || '');
      this.writableEnded = true;
    },
    get status() { return statusCode; },
    get headers() { return headers; },
    get text() { return rawBody; },
    json() { return rawBody ? JSON.parse(rawBody) : null; },
  };
}

async function invokeCoding(controller, opts = {}, deps = {}) {
  const req = makeReq(opts);
  const res = makeRes();
  const url = new URL(opts.url || '/', 'http://127.0.0.1');
  const handled = await handleCodingApi(req, res, url, {
    controller,
    checkAuth: (r) => r.headers['x-soul-token'] === 'mock-soul-token-valid',
    isReadonly: () => false,
    ...deps,
  });
  return { handled, status: res.status, body: res.json(), text: res.text };
}

async function invokeDevAccount(service, opts = {}, deps = {}) {
  const req = makeReq(opts);
  const res = makeRes();
  const url = new URL(opts.url || '/', 'http://127.0.0.1');
  const handled = await handleDevAccountApi(req, res, url, {
    service,
    checkAuth: (r) => r.headers['x-soul-token'] === 'mock-soul-token-valid',
    isReadonly: () => false,
    ...deps,
  });
  return { handled, status: res.status, body: res.json(), text: res.text };
}

// ============================================================================
// 1. Coding HTTP 路由测试（鉴权 / 只读拦截 / 参数校验 / 完整功能闭环）
// ============================================================================

test('Coding HTTP: 路径匹配、回环限制、写鉴权与只读拦截', async () => {
  assert.equal(isCodingApiPath('/api/coding/config'), true);
  assert.equal(isCodingApiPath('/api/coding/worktrees/wt-1/cleanup'), true);
  assert.equal(isCodingApiPath('/api/other'), false);

  const ctrl = createCodingController();

  // 非回环访问拒绝
  const remoteRes = await invokeCoding(ctrl, {
    method: 'GET',
    url: '/api/coding/config',
    remoteAddress: '10.0.0.8',
  });
  assert.equal(remoteRes.handled, true);
  assert.equal(remoteRes.status, 403);
  assert.equal(remoteRes.body.code, 'LOOPBACK_ONLY');

  // 只读 GET 放行
  const getRes = await invokeCoding(ctrl, { method: 'GET', url: '/api/coding/config' });
  assert.equal(getRes.status, 200);
  assert.equal(getRes.body.ok, true);
  assert.equal(getRes.body.config.review.autoReview, true);

  // 写操作无 token -> 401
  const noAuth = await invokeCoding(ctrl, {
    method: 'PUT',
    url: '/api/coding/config',
    body: { review: { autoReview: false } },
  });
  assert.equal(noAuth.status, 401);
  assert.equal(noAuth.body.code, 'UNAUTHORIZED');

  // 未注入鉴权器时 fail-closed 401
  const failClosed = await invokeCoding(
    ctrl,
    {
      method: 'PUT',
      url: '/api/coding/config',
      headers: { 'x-soul-token': 'mock-soul-token-valid' },
      body: { review: { autoReview: false } },
    },
    { checkAuth: undefined },
  );
  assert.equal(failClosed.status, 401);

  // 只读模式拦截全部写路由 -> 403 SOUL_READONLY
  const roPaths = [
    { method: 'PUT', url: '/api/coding/config', body: { review: { autoReview: false } } },
    { method: 'POST', url: '/api/coding/hooks/test', body: { id: 'privacy-preflight' } },
    { method: 'POST', url: '/api/coding/review/trigger', body: { trigger: 'manual' } },
    { method: 'POST', url: '/api/coding/worktrees', body: { branch: 'feat/test' } },
    { method: 'POST', url: '/api/coding/runs', body: { title: 'Test Run' } },
  ];
  for (const item of roPaths) {
    const r = await invokeCoding(
      ctrl,
      { ...item, headers: { 'x-soul-token': 'mock-soul-token-valid' } },
      { isReadonly: () => true },
    );
    assert.equal(r.status, 403);
    assert.equal(r.body.code, 'SOUL_READONLY');
    assert.equal(r.body.status, 'rejected');
    assert.equal(r.body.reason, 'UNAVAILABLE');
  }
});

test('Coding HTTP: 参数校验、原型污染拦截、乐观锁与响应脱敏', async () => {
  const fakeWinPath = ['C:', 'Users', 'demo_dev', 'repo', 'src', 'index.mjs'].join('\\');
  const ctrl = createCodingController({
    reviewExecutor: async () => ({
      status: 'changes_requested',
      round: 2,
      counts: { P0: 0, P1: 1, P2: 2, P3: 0 },
      findings: [
        { id: 'f-1', severity: 'P1', file: fakeWinPath, line: 42, title: `Path leak ${fakeWinPath}`, status: 'open' },
      ],
    }),
    gitProvider: async () => ({
      available: true,
      branch: 'v4-dev',
      headShort: 'abc1234',
      ahead: 2,
      behind: 0,
      stagedCount: 1,
      unstagedCount: 0,
      untrackedCount: 0,
      clean: false,
    }),
  });
  const authHeaders = { 'x-soul-token': 'mock-soul-token-valid' };

  // 原型污染拦截
  const protoRes = await invokeCoding(ctrl, {
    method: 'PUT',
    url: '/api/coding/config',
    headers: authHeaders,
    body: '{"__proto__":{"polluted":true}}',
  });
  assert.equal(protoRes.status, 400);
  assert.equal(protoRes.body.code, 'FORBIDDEN_KEY');

  // 非法参数校验
  const badRounds = await invokeCoding(ctrl, {
    method: 'PUT',
    url: '/api/coding/config',
    headers: authHeaders,
    body: { review: { maxFixRounds: 99 } },
  });
  assert.equal(badRounds.status, 400);

  const badTrigger = await invokeCoding(ctrl, {
    method: 'PUT',
    url: '/api/coding/config',
    headers: authHeaders,
    body: { review: { triggers: { unknownTrigger: true } } },
  });
  assert.equal(badTrigger.status, 400);

  // 正常更新 + 乐观锁冲突验证
  const okUpdate = await invokeCoding(ctrl, {
    method: 'PUT',
    url: '/api/coding/config',
    headers: authHeaders,
    body: {
      expectedRevision: 1,
      review: {
        autoReview: true,
        reviewUntilClean: true,
        triggers: { onPrUpdate: true, beforeGitCommit: false, afterWaveComplete: true },
        blockingSeverities: ['P0', 'P1'],
        maxFixRounds: 7,
      },
    },
  });
  assert.equal(okUpdate.status, 200);
  assert.equal(okUpdate.body.config.revision, 2);
  assert.equal(okUpdate.body.config.review.reviewUntilClean, true);
  assert.equal(okUpdate.body.config.review.maxFixRounds, 7);

  const conflict = await invokeCoding(ctrl, {
    method: 'PUT',
    url: '/api/coding/config',
    headers: authHeaders,
    body: { expectedRevision: 1, review: { maxFixRounds: 3 } },
  });
  assert.equal(conflict.status, 409);
  assert.equal(conflict.body.code, 'REVISION_CONFLICT');

  // 触发审查 + 脱敏校验 + 幂等校验
  const rev1 = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/review/trigger',
    headers: authHeaders,
    body: { trigger: 'afterWaveComplete', idempotencyKey: 'idem-rev-1' },
  });
  assert.equal(rev1.status, 200);
  assert.equal(rev1.body.idempotent, false);
  assert.equal(rev1.body.run.blocking, true);
  assert.equal(rev1.text.includes('demo_dev'), false);
  assert.equal(rev1.body.run.findings[0].file, '<PATH>');

  const revDup = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/review/trigger',
    headers: authHeaders,
    body: { trigger: 'afterWaveComplete', idempotencyKey: 'idem-rev-1' },
  });
  assert.equal(revDup.status, 200);
  assert.equal(revDup.body.idempotent, true);
  assert.equal(revDup.body.run.id, rev1.body.run.id);

  // 查询审查历史与 Git 状态
  const listRev = await invokeCoding(ctrl, { method: 'GET', url: '/api/coding/review/runs' });
  assert.equal(listRev.status, 200);
  assert.equal(listRev.body.count, 1);
  assert.equal(listRev.body.latestSummary.P1, 1);

  const gitRes = await invokeCoding(ctrl, { method: 'GET', url: '/api/coding/git/status' });
  assert.equal(gitRes.status, 200);
  assert.equal(gitRes.body.branch, 'v4-dev');
  assert.equal(gitRes.body.stagedCount, 1);
});

test('Coding HTTP: Hooks、Worktrees 锁定保护与 Engineering Runs 全流程', async () => {
  const ctrl = createCodingController({
    initialWorktrees: [
      {
        id: 'wt-locked-1',
        taskId: 'task-alpha',
        branch: 'feat/locked',
        baseRef: 'v4-dev',
        workspaceRel: 'worktrees/wt-locked-1',
        dirty: false,
        locked: true,
        lockReason: 'active-agent',
        diskBytes: 4096,
        status: 'active',
        createdAt: 1000,
        updatedAt: 1000,
      },
    ],
  });
  const authHeaders = { 'x-soul-token': 'mock-soul-token-valid' };

  // Hooks 查询、开关与受控测试
  const hList = await invokeCoding(ctrl, { method: 'GET', url: '/api/coding/hooks' });
  assert.equal(hList.status, 200);
  assert.ok(hList.body.count >= 3);

  const hTest = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/hooks/test',
    headers: authHeaders,
    body: { id: 'privacy-preflight' },
  });
  assert.equal(hTest.status, 200);
  assert.equal(hTest.body.passed, true);
  assert.equal(hTest.body.dryRun, true);

  // 锁定 worktree 清理被拦截 (409)
  const lockClean = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/worktrees/wt-locked-1/cleanup',
    headers: authHeaders,
    body: {},
  });
  assert.equal(lockClean.status, 409);
  assert.equal(lockClean.body.code, 'WORKTREE_LOCKED');

  // 新建并一键清理未锁定 worktree
  const wtNew = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/worktrees',
    headers: authHeaders,
    body: { branch: 'feat/wave65-ui', baseRef: 'v4-dev', taskId: 'task-65' },
  });
  assert.equal(wtNew.status, 201);
  const wtId = wtNew.body.worktree.id;

  const wtClean = await invokeCoding(ctrl, {
    method: 'POST',
    url: `/api/coding/worktrees/${wtId}/cleanup`,
    headers: authHeaders,
    body: {},
  });
  assert.equal(wtClean.status, 200);
  assert.equal(wtClean.body.cleaned, true);

  // 路径穿越 worktree id 被拒
  const badWt = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/worktrees/..%2Fetc/cleanup',
    headers: authHeaders,
    body: {},
  });
  assert.equal(badWt.status, 400);

  // Runs 创建 -> 暂停 -> 恢复 -> 中止
  const runCreate = await invokeCoding(ctrl, {
    method: 'POST',
    url: '/api/coding/runs',
    headers: authHeaders,
    body: { title: 'Wave 6.5 Delivery', branch: 'v4-dev' },
  });
  assert.equal(runCreate.status, 201);
  const runId = runCreate.body.run.id;
  assert.ok(Array.isArray(runCreate.body.run.steps) && runCreate.body.run.steps.length >= 4);

  const paused = await invokeCoding(ctrl, {
    method: 'POST',
    url: `/api/coding/runs/${runId}/pause`,
    headers: authHeaders,
    body: {},
  });
  assert.equal(paused.status, 200);
  assert.equal(paused.body.run.status, 'paused');

  const resumed = await invokeCoding(ctrl, {
    method: 'POST',
    url: `/api/coding/runs/${runId}/resume`,
    headers: authHeaders,
    body: {},
  });
  assert.equal(resumed.status, 200);
  assert.equal(resumed.body.run.status, 'running');

  const aborted = await invokeCoding(ctrl, {
    method: 'POST',
    url: `/api/coding/runs/${runId}/abort`,
    headers: authHeaders,
    body: {},
  });
  assert.equal(aborted.status, 200);
  assert.equal(aborted.body.run.status, 'aborted');
});

// ============================================================================
// 2. 统一开发者账号与 RFC 8628 Device Code 状态机全测试
// ============================================================================

test('Dev Account RFC 8628: 完整授权链路、slow_down、防重放、零令牌泄露与登出', async () => {
  let now = 1_700_000_000_000;
  const secretStore = createMemorySecretStore();
  let pollStep = 0;
  const mockDeviceCode = 'mock_device_code_internal_only_9999';
  const mockAccessToken = 'mock_jwt_access_token_never_expose';
  const mockRefreshToken = 'mock_refresh_token_never_expose';

  const cloudClient = {
    async startDeviceAuth() {
      return {
        ok: true,
        status: 200,
        data: {
          device_code: mockDeviceCode,
          user_code: 'ABCD5678',
          verification_uri: 'https://agentsoul.ink/device',
          verification_uri_complete: 'https://agentsoul.ink/device?user_code=ABCD5678',
          expires_in: 600,
          interval: 5,
        },
      };
    },
    async pollDeviceAuth({ deviceCode }) {
      assert.equal(deviceCode, mockDeviceCode);
      pollStep += 1;
      if (pollStep === 1) return { ok: false, status: 400, data: { error: 'authorization_pending' } };
      if (pollStep === 2) return { ok: false, status: 400, data: { error: 'slow_down' } };
      return {
        ok: true,
        status: 200,
        data: {
          access_token: mockAccessToken,
          refresh_token: mockRefreshToken,
          expires_in: 900,
          user: {
            id: 'dev-001',
            display_name: 'SampleDev',
            github_handle: 'sample-dev',
            role: 'developer',
            status: 'active',
          },
        },
      };
    },
    async getMe({ accessToken }) {
      assert.equal(accessToken, mockAccessToken);
      return {
        ok: true,
        status: 200,
        data: {
          user: {
            id: 'dev-001',
            display_name: 'SampleDev',
            github_handle: 'sample-dev',
            role: 'developer',
            status: 'active',
          },
        },
      };
    },
    async logout() {
      return { ok: true, status: 200, data: { ok: true } };
    },
  };

  const svc = createDevAccountService({ secretStore, cloudClient, nowFn: () => now });
  const authHeaders = { 'x-soul-token': 'mock-soul-token-valid' };

  assert.equal(isDevAccountPath('/api/dev-account/device/start'), true);

  // 初始态为 idle
  const s0 = await invokeDevAccount(svc, { method: 'GET', url: '/api/dev-account/status' });
  assert.equal(s0.status, 200);
  assert.equal(s0.body.state, DEVICE_FLOW_STATES.IDLE);

  // 写鉴权与只读门禁验证
  const unauthStart = await invokeDevAccount(svc, { method: 'POST', url: '/api/dev-account/device/start', body: {} });
  assert.equal(unauthStart.status, 401);
  const roStart = await invokeDevAccount(
    svc,
    { method: 'POST', url: '/api/dev-account/device/start', headers: authHeaders, body: {} },
    { isReadonly: () => true },
  );
  assert.equal(roStart.status, 403);
  assert.equal(roStart.body.code, 'SOUL_READONLY');

  // 1) idle -> pending_user_code，且绝不泄露 device_code
  const startRes = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/device/start',
    headers: authHeaders,
    body: { client: 'webui' },
  });
  assert.equal(startRes.status, 200);
  assert.equal(startRes.body.state, DEVICE_FLOW_STATES.PENDING_USER_CODE);
  assert.equal(startRes.body.userCode, 'ABCD5678');
  assert.equal(startRes.body.interval, 5);
  assert.equal(startRes.text.includes(mockDeviceCode), false);
  const flowId = startRes.body.flowId;

  // 2) pending_user_code -> polling (authorization_pending)
  const p1 = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/device/poll',
    headers: authHeaders,
    body: { flowId },
  });
  assert.equal(p1.status, 200);
  assert.equal(p1.body.state, DEVICE_FLOW_STATES.POLLING);
  assert.equal(p1.body.code, 'authorization_pending');
  assert.equal(p1.body.interval, 5);

  // 3) slow_down -> interval 累加 +5s
  const p2 = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/device/poll',
    headers: authHeaders,
    body: { flowId },
  });
  assert.equal(p2.status, 200);
  assert.equal(p2.body.code, 'slow_down');
  assert.equal(p2.body.interval, 10);

  // 4) authorized：写入 secretStore，但响应绝不泄露 access/refresh token
  const p3 = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/device/poll',
    headers: authHeaders,
    body: { flowId },
  });
  assert.equal(p3.status, 200);
  assert.equal(p3.body.state, DEVICE_FLOW_STATES.AUTHORIZED);
  assert.equal(p3.body.authenticated, true);
  assert.equal(p3.body.user.role, 'developer');
  assert.equal(p3.text.includes(mockAccessToken), false);
  assert.equal(p3.text.includes(mockRefreshToken), false);

  // 5) 防重放：已消费 flowId 再次 poll -> 409 DEVICE_CODE_CONSUMED
  const replay = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/device/poll',
    headers: authHeaders,
    body: { flowId },
  });
  assert.equal(replay.status, 409);
  assert.equal(replay.body.code, 'DEVICE_CODE_CONSUMED');

  // 6) /me 返回身份且绝不泄露 token
  const meRes = await invokeDevAccount(svc, { method: 'GET', url: '/api/dev-account/me' });
  assert.equal(meRes.status, 200);
  assert.equal(meRes.body.user.githubHandle, 'sample-dev');
  assert.equal(meRes.text.includes(mockAccessToken), false);

  // 7) logout 清空 secretStore 并回到 idle
  const outRes = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/logout',
    headers: authHeaders,
    body: {},
  });
  assert.equal(outRes.status, 200);
  assert.equal(outRes.body.state, DEVICE_FLOW_STATES.IDLE);
  const storedAfterLogout = await secretStore.get('agentsoul:dev-account:session:v1');
  assert.equal(storedAfterLogout, null);
});

test('Dev Account RFC 8628: 拒绝(denied)、过期(expired)、吊销(revoked)、旧 flow 废止与单飞刷新', async () => {
  const authHeaders = { 'x-soul-token': 'mock-soul-token-valid' };

  // A. 拒绝分支 (access_denied -> denied)
  {
    const svc = createDevAccountService({
      cloudClient: {
        async startDeviceAuth() {
          return { ok: true, status: 200, data: { device_code: 'dc-deny', user_code: 'DENY1234', expires_in: 600, interval: 5 } };
        },
        async pollDeviceAuth() {
          return { ok: false, status: 403, data: { error: 'access_denied' } };
        },
      },
    });
    const st = await invokeDevAccount(svc, { method: 'POST', url: '/api/dev-account/device/start', headers: authHeaders, body: {} });
    const denied = await invokeDevAccount(svc, {
      method: 'POST',
      url: '/api/dev-account/device/poll',
      headers: authHeaders,
      body: { flowId: st.body.flowId },
    });
    assert.equal(denied.status, 403);
    assert.equal(denied.body.state, DEVICE_FLOW_STATES.DENIED);

    // 终态后再次 poll 被拦截
    const again = await invokeDevAccount(svc, {
      method: 'POST',
      url: '/api/dev-account/device/poll',
      headers: authHeaders,
      body: { flowId: st.body.flowId },
    });
    assert.equal(again.status, 409);
    assert.equal(again.body.state, DEVICE_FLOW_STATES.DENIED);
  }

  // B. 过期分支（本地时钟推进超过 expires_in -> expired）
  {
    let now = 1_700_000_000_000;
    const svc = createDevAccountService({
      nowFn: () => now,
      cloudClient: {
        async startDeviceAuth() {
          return { ok: true, status: 200, data: { device_code: 'dc-exp', user_code: 'EXPR1234', expires_in: 60, interval: 5 } };
        },
        async pollDeviceAuth() {
          throw new Error('should not call cloud after local expiry');
        },
      },
    });
    const st = await invokeDevAccount(svc, { method: 'POST', url: '/api/dev-account/device/start', headers: authHeaders, body: {} });
    now += 61 * 1000;
    const exp = await invokeDevAccount(svc, {
      method: 'POST',
      url: '/api/dev-account/device/poll',
      headers: authHeaders,
      body: { flowId: st.body.flowId },
    });
    assert.equal(exp.status, 410);
    assert.equal(exp.body.state, DEVICE_FLOW_STATES.EXPIRED);
    assert.equal(exp.body.code, 'expired_token');
  }

  // C. 新流程废止旧 flowId
  {
    let seq = 0;
    const svc = createDevAccountService({
      cloudClient: {
        async startDeviceAuth() {
          seq += 1;
          return { ok: true, status: 200, data: { device_code: `dc-${seq}`, user_code: `CODE000${seq}`, expires_in: 600, interval: 5 } };
        },
        async pollDeviceAuth() {
          return { ok: false, status: 400, data: { error: 'authorization_pending' } };
        },
      },
    });
    const f1 = await invokeDevAccount(svc, { method: 'POST', url: '/api/dev-account/device/start', headers: authHeaders, body: {} });
    const f2 = await invokeDevAccount(svc, { method: 'POST', url: '/api/dev-account/device/start', headers: authHeaders, body: {} });
    assert.notEqual(f1.body.flowId, f2.body.flowId);
    const stalePoll = await invokeDevAccount(svc, {
      method: 'POST',
      url: '/api/dev-account/device/poll',
      headers: authHeaders,
      body: { flowId: f1.body.flowId },
    });
    assert.equal(stalePoll.status, 409);
    assert.equal(stalePoll.body.code, 'FLOW_SUPERSEDED');
  }

  // D. 单飞刷新 + 吊销终态（revoked 冻结投稿并清空 secretStore）
  {
    let now = 1_700_000_000_000;
    const secretStore = createMemorySecretStore();
    await secretStore.set('agentsoul:dev-account:session:v1', JSON.stringify({
      accessToken: 'mock_expiring_access',
      refreshToken: 'mock_refresh_valid',
      expiresAt: now + 30_000, // 距离过期 < 90s，触发刷新
      user: { id: 'dev-2', displayName: 'DevTwo', role: 'developer', status: 'active' },
    }));

    let refreshCount = 0;
    let revokeOnMe = false;
    const svc = createDevAccountService({
      secretStore,
      nowFn: () => now,
      cloudClient: {
        async refreshSession() {
          refreshCount += 1;
          await new Promise((r) => setTimeout(r, 20));
          return {
            ok: true,
            status: 200,
            data: { access_token: 'mock_refreshed_access', refresh_token: 'mock_refresh_next', expires_in: 900 },
          };
        },
        async getMe() {
          if (revokeOnMe) {
            return { ok: false, status: 403, data: { code: 'account_revoked', error: 'revoked' } };
          }
          return { ok: true, status: 200, data: { user: { id: 'dev-2', display_name: 'DevTwo', role: 'developer', status: 'active' } } };
        },
      },
    });

    // 并发两次 /me 只触发一次 refresh
    const [r1, r2] = await Promise.all([
      invokeDevAccount(svc, { method: 'GET', url: '/api/dev-account/me' }),
      invokeDevAccount(svc, { method: 'GET', url: '/api/dev-account/me' }),
    ]);
    assert.equal(r1.status, 200);
    assert.equal(r2.status, 200);
    assert.equal(refreshCount, 1);

    // 触发吊销 -> 清空 secretStore 并冻结投稿
    revokeOnMe = true;
    const revokedRes = await invokeDevAccount(svc, { method: 'GET', url: '/api/dev-account/me' });
    assert.equal(revokedRes.status, 403);
    assert.equal(revokedRes.body.state, DEVICE_FLOW_STATES.REVOKED);
    assert.equal(await secretStore.get('agentsoul:dev-account:session:v1'), null);

    const frozenSubmit = await invokeDevAccount(svc, {
      method: 'POST',
      url: '/api/dev-account/submissions',
      headers: authHeaders,
      body: { preflightToken: 'pf-any' },
    });
    assert.equal(frozenSubmit.status, 403);
    assert.equal(frozenSubmit.body.code, 'ACCOUNT_REVOKED');
  }
});

test('Dev Account 投稿代理: 隐私预检阻断、脱敏副本复检、R2 外部无泄露头与幂等提交', async () => {
  const authHeaders = { 'x-soul-token': 'mock-soul-token-valid' };
  const secretStore = createMemorySecretStore();
  await secretStore.set('agentsoul:dev-account:session:v1', JSON.stringify({
    accessToken: 'mock_cloud_bearer',
    refreshToken: 'mock_cloud_refresh',
    expiresAt: Date.now() + 600_000,
    user: { id: 'dev-3', displayName: 'Creator', githubHandle: 'creator', role: 'developer', status: 'active' },
  }));

  let createCalls = 0;
  let capturedUploadHeaders = null;
  const fakeFetch = async (targetUrl, init = {}) => {
    const u = String(targetUrl);
    if (u.startsWith('https://r2.example.invalid/')) {
      capturedUploadHeaders = init.headers || {};
      return { ok: true, status: 200, async json() { return {}; } };
    }
    if (u.endsWith('/api/dev/submissions') && init.method === 'POST') {
      createCalls += 1;
      return {
        ok: true,
        status: 200,
        async json() {
          return { id: 'sub-2026-01', uploadUrl: 'https://r2.example.invalid/upload-signed' };
        },
      };
    }
    if (u.includes('/finalize') && init.method === 'POST') {
      return {
        ok: true,
        status: 200,
        async json() {
          return { status: 'pr_opened', prUrl: 'https://github.com/example/dev-repo/pull/42' };
        },
      };
    }
    if (u.endsWith('/api/dev/submissions') && init.method === 'GET') {
      return {
        ok: true,
        status: 200,
        async json() {
          return {
            submissions: [
              { id: 'sub-2026-01', kind: 'theme', project: 'theme-studio', title: 'Glass Theme', status: 'pr_opened', prUrl: 'https://github.com/example/dev-repo/pull/42' },
            ],
          };
        },
      };
    }
    return { ok: false, status: 404, async json() { return { error: 'not found' }; } };
  };

  const svc = createDevAccountService({ secretStore, fetchImpl: fakeFetch });

  // 1) 动态构造敏感本机路径，验证预检拦截且响应绝不含敏感原文
  const sensitivePath = ['C:', 'Users', 'alice_real_name', 'Desktop', 'notes.txt'].join('\\');
  const blockedPf = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/submissions/preflight',
    headers: authHeaders,
    body: {
      kind: 'theme',
      project: 'theme-studio',
      title: 'Glass Theme',
      declaration: { originality: 'original', license: 'MIT', description: 'Clean theme contribution' },
      files: [{ path: 'manifest.json', content: JSON.stringify({ note: sensitivePath }) }],
    },
  });
  assert.equal(blockedPf.status, 200);
  assert.equal(blockedPf.body.clean, false);
  assert.equal(blockedPf.body.blocked, true);
  assert.equal(blockedPf.text.includes('alice_real_name'), false);

  // 未通过预检时提交被 422 阻断
  const blockedSub = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/submissions',
    headers: authHeaders,
    body: { preflightToken: blockedPf.body.preflightToken },
  });
  assert.equal(blockedSub.status, 422);
  assert.equal(blockedSub.body.code, 'PRIVACY_SCAN_BLOCKED');

  // 2) 开启 autoSanitizeCopy 生成脱敏副本并通过复检
  const cleanPf = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/submissions/preflight',
    headers: authHeaders,
    body: {
      kind: 'theme',
      project: 'theme-studio',
      title: 'Glass Theme',
      declaration: { originality: 'original', license: 'MIT', description: 'Clean theme contribution' },
      files: [{ path: 'manifest.json', content: JSON.stringify({ note: sensitivePath }) }],
      autoSanitizeCopy: true,
    },
  });
  assert.equal(cleanPf.status, 200);
  assert.equal(cleanPf.body.clean, true);
  assert.equal(cleanPf.body.manifest.schemaVersion, 1);

  // 摘要不匹配 -> 422 PREFLIGHT_STALE
  const staleSub = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/submissions',
    headers: authHeaders,
    body: {
      preflightToken: cleanPf.body.preflightToken,
      expectedPackageSha256: '0'.repeat(64),
    },
  });
  assert.equal(staleSub.status, 422);
  assert.equal(staleSub.body.code, 'PREFLIGHT_STALE');

  // 3) 正式提交 + 验证外部预签名 PUT 绝不携带 X-Soul-Token / Authorization + 幂等去重
  const sub1 = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/submissions',
    headers: authHeaders,
    body: {
      preflightToken: cleanPf.body.preflightToken,
      expectedPackageSha256: cleanPf.body.manifest.packageSha256,
      idempotencyKey: 'idem-submit-001',
    },
  });
  assert.equal(sub1.status, 201);
  assert.equal(sub1.body.status, 'pr_opened');
  assert.equal(sub1.body.uploadStage, 'finalized');
  assert.ok(capturedUploadHeaders);
  assert.equal(capturedUploadHeaders['X-Soul-Token'], undefined);
  assert.equal(capturedUploadHeaders['x-soul-token'], undefined);
  assert.equal(capturedUploadHeaders.Authorization, undefined);
  assert.equal(capturedUploadHeaders.authorization, undefined);

  const sub2 = await invokeDevAccount(svc, {
    method: 'POST',
    url: '/api/dev-account/submissions',
    headers: authHeaders,
    body: {
      preflightToken: cleanPf.body.preflightToken,
      expectedPackageSha256: cleanPf.body.manifest.packageSha256,
      idempotencyKey: 'idem-submit-001',
    },
  });
  assert.equal(sub2.status, 201);
  assert.equal(sub2.body.idempotent, true);
  assert.equal(createCalls, 1);

  // 4) 查询历史
  const hist = await invokeDevAccount(svc, { method: 'GET', url: '/api/dev-account/submissions' });
  assert.equal(hist.status, 200);
  assert.equal(hist.body.count, 1);
  assert.equal(hist.body.submissions[0].id, 'sub-2026-01');
});

// ============================================================================
// 3. 前端 JS 静态守卫（零硬编码色值 / 令牌使用 / 降低动效 / 无 localStorage）与纯函数/挂载校验
// ============================================================================

test('前端静态守卫: developer-workbench.js 与 coding-panel.js 严格零硬编码色值且支持三系主题与降低动效', () => {
  const files = [
    path.join(REPO_ROOT, 'src', 'web', 'shared', 'developer-workbench.js'),
    path.join(REPO_ROOT, 'src', 'web', 'shared', 'coding-panel.js'),
  ];
  const hexColorRe = /#(?:[0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b/g;
  const funcColorRe = /\b(?:rgba?|hsla?)\s*\(/gi;

  for (const fp of files) {
    const src = fs.readFileSync(fp, 'utf8');
    const hexHits = src.match(hexColorRe) || [];
    const funcHits = src.match(funcColorRe) || [];
    assert.deepEqual(hexHits, [], `${path.basename(fp)} 发现硬编码十六进制色值: ${hexHits.join(', ')}`);
    assert.deepEqual(funcHits, [], `${path.basename(fp)} 发现硬编码 RGB/HSL 色值: ${funcHits.join(', ')}`);

    assert.match(src, /var\(--bg-surface\)/, `${path.basename(fp)} 应使用 --bg-surface`);
    assert.match(src, /var\(--text-primary\)/, `${path.basename(fp)} 应使用 --text-primary`);
    assert.match(src, /var\(--accent-ice\)/, `${path.basename(fp)} 应使用 --accent-ice`);
    assert.match(src, /var\(--status-ok\)/, `${path.basename(fp)} 应使用 --status-ok`);
    assert.match(src, /prefers-reduced-motion:\s*reduce/, `${path.basename(fp)} 必须支持 prefers-reduced-motion`);
    assert.match(src, /\[data-motion="reduced"\]/, `${path.basename(fp)} 必须支持 data-motion="reduced"`);
    assert.match(src, /\[data-theme\^="p3r-"\]/, `${path.basename(fp)} 必须兼容 P3R 主题`);
  }

  const wbSrc = fs.readFileSync(files[0], 'utf8');
  assert.equal(/\blocalStorage\b/.test(wbSrc), false, 'developer-workbench.js 禁止将云端凭据写入 localStorage');
  assert.equal(/\bsessionStorage\b/.test(wbSrc), false, 'developer-workbench.js 禁止将云端凭据写入 sessionStorage');
});

test('前端逻辑与最小 DOM 挂载断言: Isotropy 视图规则、Contribution 预览与双组件挂载', async () => {
  // Isotropy 规则：unavailable 禁止空值画成 0；raw 下 Z 必须显示 "—"
  const unavail = formatIsotropyView(null);
  assert.equal(unavail.mode, 'unavailable');
  assert.equal(unavail.rawScore, '—');
  assert.equal(unavail.zScore, '—');

  const rawView = formatIsotropyView({ mode: 'raw', rawScore: 0.68, zScore: 2.1, frameId: 'f-1' });
  assert.equal(rawView.rawScore, '0.68');
  assert.equal(rawView.zScore, '—');

  const swView = formatIsotropyView({ mode: 'softwhite', rawScore: 0.68, vectorScore: 0.41, zScore: 3.27, frameId: '8c312f90' });
  assert.equal(swView.vectorScore, '0.41');
  assert.equal(swView.zScore, '3.27');

  const preview = buildContributionPreview(
    { kind: 'theme', project: 'theme-studio', title: 'T1', license: 'MIT', files: [{ path: 'a.json', content: '{}' }] },
    { displayName: 'Dev', githubHandle: 'dev-gh' },
  );
  assert.equal(preview.author, '@dev-gh');
  assert.equal(preview.fileCount, 1);

  const normCfg = normalizeCodingConfig({ review: { autoReview: false, reviewUntilClean: true, maxFixRounds: 99 } });
  assert.equal(normCfg.review.autoReview, false);
  assert.equal(normCfg.review.reviewUntilClean, true);
  assert.equal(normCfg.review.maxFixRounds, 20);

  assert.equal(SUBMISSION_KINDS.length, 5);
  assert.equal(WORKBENCH_STEPS.length, 4);
  assert.equal(CODING_PANEL_TABS.length, 4);

  // 最小 DOM 桩挂载验证
  const createStubRoot = () => ({
    innerHTML: '',
    listeners: {},
    addEventListener(type, fn) { this.listeners[type] = fn; },
    removeEventListener(type) { delete this.listeners[type]; },
    querySelector() { return null; },
  });

  const wbRoot = createStubRoot();
  const wb = mountDeveloperWorkbench(wbRoot, {
    apiGet: async (u) => (u === '/api/dev-account/status' ? { ok: true, authenticated: false, state: 'idle' } : { ok: true }),
    apiPost: async () => ({ ok: true }),
  });
  await new Promise((r) => setTimeout(r, 15));
  assert.match(wbRoot.innerHTML, /data-component="AccountStrip"/);
  assert.match(wbRoot.innerHTML, /data-component="DeviceAuthorizationPanel"/);
  assert.match(wbRoot.innerHTML, /data-component="SubmissionWizard"/);
  assert.match(wbRoot.innerHTML, /选择产物/);
  assert.match(wbRoot.innerHTML, /隐私预检/);
  wb.destroy();

  const cpRoot = createStubRoot();
  const cp = mountCodingPanel(cpRoot, {
    apiGet: async (u) => {
      if (u === '/api/coding/config') return { ok: true, config: normCfg };
      if (u === '/api/coding/hooks') return { ok: true, hooks: [] };
      if (u === '/api/coding/review/runs') return { ok: true, runs: [], latestSummary: { P0: 0, P1: 0, P2: 0 } };
      if (u === '/api/coding/git/status') return { ok: true, branch: 'v4-dev', ahead: 0, behind: 0 };
      if (u === '/api/coding/worktrees') return { ok: true, worktrees: [], totalDiskBytes: 0 };
      if (u === '/api/coding/runs') return { ok: true, runs: [] };
      return { ok: true };
    },
    apiPost: async () => ({ ok: true }),
    apiPut: async () => ({ ok: true, config: normCfg }),
  });
  await new Promise((r) => setTimeout(r, 15));
  assert.match(cpRoot.innerHTML, /偏好设置/);
  assert.match(cpRoot.innerHTML, /审查智能体/);
  assert.match(cpRoot.innerHTML, /钩子/);
  assert.match(cpRoot.innerHTML, /Git &amp; Worktrees/);
  assert.match(cpRoot.innerHTML, /全面审查直到无新问题/);
  cp.destroy();
});
