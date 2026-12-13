// test/v4-w7-end-to-end-mount.test.mjs
// AgentSoul v4 Wave 7 — Core / HTTP & Web Thin Mount 端到端集成与红队 P1 回归测试
// 覆盖：
//   1. write-manifest.mjs 完整覆盖全部 Wave 7 读写路由；
//   2. GET /api/harnesses 保持旧版 5 宿主契约，?apiVersion=2 返回 5+2 严格四态投影；
//   3. GET /api/harnesses/codex/onboarding-prompt 严格回环 + no-store + 零明文令牌；
//   4. POST /api/harnesses/codex/pair 强执 401/403 门禁、完整端口级 Origin 守卫、UI confirmationToken 及完整 Ed25519 begin -> confirm；
//   5. POST/GET /api/federation/jobs + POST /api/federation/coordination/pause 强执鉴权、只读、防伪造身份头、默认 fail-closed（P1-6）及注入受控 runner 端到端闭环；
//   6. /shared/host-onboarding.js (200 JS)、/settings、/setup 挂载钩子，以及 /control 仅限本机回环（P1-4）+ control-v2 子协议协商。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';

import { createServer } from '../src/web/server.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { ControlHub, CONTROL_V2_SUBPROTOCOL } from '../src/control/hub.mjs';
import { createPairingRegistry } from '../src/federation/pairing.mjs';
import { createCoordinationEngine, COORDINATION_PROTOCOL_VERSION } from '../src/federation/coordination.mjs';
import { createVerificationEngine } from '../src/federation/verification.mjs';
import {
  HTTP_GET_READ_ROUTES,
  classifyHttp,
} from '../src/security/write-manifest.mjs';

function makeTmpDir(prefix = 'as-w7-mount-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function genEd25519Keypair() {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
  const publicKeyPem = String(publicKey.export({ type: 'spki', format: 'pem' })).trim() + '\n';
  return { publicKey, privateKey, publicKeyPem };
}

function signEd25519(privateKey, message) {
  const buf = Buffer.isBuffer(message) ? message : Buffer.from(String(message), 'utf8');
  return crypto.sign(null, buf, privateKey).toString('base64');
}

function httpReq(port, method, reqPath, body = null, { token = '', headers: extraHeaders = {} } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body !== null && body !== undefined
      ? (typeof body === 'string' ? body : JSON.stringify(body))
      : null;
    const headers = {
      Host: `127.0.0.1:${port}`,
      ...extraHeaders,
    };
    if (token) headers['X-Soul-Token'] = token;
    if (payload !== null) {
      headers['Content-Type'] = 'application/json; charset=utf-8';
      headers['Content-Length'] = Buffer.byteLength(payload);
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      method,
      path: reqPath,
      headers,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* non-json */ }
        resolve({
          status: res.statusCode,
          headers: res.headers,
          text,
          json,
        });
      });
    });
    req.on('error', reject);
    if (payload !== null) req.write(payload);
    req.end();
  });
}

function resolveConfirmationToken(ctx, beginJson) {
  if (beginJson && typeof beginJson.confirmationToken === 'string' && beginJson.confirmationToken) {
    return beginJson.confirmationToken;
  }
  if (ctx.pairingRegistry && typeof ctx.pairingRegistry.issueUiConfirmationToken === 'function') {
    const issued = ctx.pairingRegistry.issueUiConfirmationToken(beginJson.challengeId, { trustedLocalUi: true });
    if (issued && issued.ok && issued.confirmationToken) return issued.confirmationToken;
  }
  return undefined;
}

async function bootWave7Server({
  allowedHosts = [],
  bindHost = '127.0.0.1',
  useDefaultRunners = false,
  wave7DraftRunner = null,
  wave7ExecutionRunner = null,
  resolveWave7HostContext = null,
} = {}) {
  const homeDir = makeTmpDir('as-w7-http-');
  const dataDir = path.join(homeDir, 'data');
  const wsDir = path.join(homeDir, 'workspace');
  fs.mkdirSync(dataDir, { recursive: true });
  fs.mkdirSync(wsDir, { recursive: true });

  const store = new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.quiet = true;
  config.port = 0;
  config.host = bindHost;
  config.web = { ...(config.web || {}), allowedHosts };

  const llm = new LlmClient(config.llm);
  const tools = new ToolRegistry();
  const loop = { llm, async turn() { return { text: 'ok', steps: 1 }; } };
  const control = new ControlHub({ coreInstanceId: 'core-w7-e2e-test' });
  const pairingRegistry = createPairingRegistry({
    dataDir,
    coreInstanceId: control.coreInstanceId,
  });

  let coordinationEngine = null;
  let verificationEngine = null;
  if (!useDefaultRunners) {
    const testDraftRunner = wave7DraftRunner || (async ({ job }) => ({
      ok: true,
      plan: {
        workspace: job.execution.workspace,
        operations: job.execution.operations,
        paths: job.execution.scope.paths,
        mode: 'test-injected-readonly-draft',
      },
      draft: {
        summary: `Verified read-only draft for ${job.title}`,
        targetPaths: job.execution.scope.paths,
        readOnlyVerified: true,
      },
    }));
    const testExecRunner = wave7ExecutionRunner || (async () => ({
      ok: true,
      artifacts: [],
    }));
    coordinationEngine = createCoordinationEngine({
      pairingRegistry,
      dataDir,
      coreInstanceId: control.coreInstanceId,
      draftRunner: testDraftRunner,
      executionRunner: testExecRunner,
    });
    verificationEngine = createVerificationEngine({
      pairingRegistry,
      coordination: coordinationEngine,
    });
  }

  const srv = createServer({
    store,
    loop,
    tools,
    config,
    llm,
    control,
    pairingRegistry,
    coordinationEngine,
    verificationEngine,
    resolveWave7HostContext,
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  return {
    srv,
    port,
    token,
    homeDir,
    dataDir,
    wsDir,
    control,
    pairingRegistry,
    coordinationEngine,
    verificationEngine,
    async close() {
      try { if (typeof control.closeAll === 'function') control.closeAll(); } catch {}
      try { if (typeof srv.closeAllConnections === 'function') srv.closeAllConnections(); } catch {}
      await new Promise((resolve) => srv.close(resolve));
      rmDir(homeDir);
    },
  };
}

// ============================================================================
// 1. write-manifest.mjs 完整覆盖全部 Wave 7 读写路由
// ============================================================================
test('1. write-manifest.mjs covers all Wave 7 write patterns and read routes', () => {
  const expectedWrites = [
    ['POST', '/api/harnesses/codex/pair'],
    ['POST', '/api/harnesses/claude-code/verify-loop'],
    ['POST', '/api/federation/jobs'],
    ['POST', '/api/federation/jobs/job_demo_1/decision'],
    ['POST', '/api/federation/jobs/job_demo_1/cancel'],
    ['POST', '/api/federation/coordination/pause'],
  ];
  for (const [method, routePath] of expectedWrites) {
    const res = classifyHttp(method, routePath);
    assert.equal(res.verdict, 'write', `Expected write verdict for ${method} ${routePath}, got ${res.verdict}`);
  }

  const expectedReads = [
    '/api/harnesses/:id/onboarding-prompt',
    '/api/harnesses/:id/verify-loop/:vid',
    '/api/federation/jobs',
    '/api/federation/jobs/:jobId',
  ];
  for (const route of expectedReads) {
    assert.ok(
      HTTP_GET_READ_ROUTES.includes(route),
      `HTTP_GET_READ_ROUTES missing Wave 7 read route: ${route}`,
    );
  }
  assert.equal(classifyHttp('GET', '/api/harnesses/codex/onboarding-prompt').verdict, 'read');
  assert.equal(classifyHttp('GET', '/api/harnesses/codex/verify-loop/v_123').verdict, 'read');
  assert.equal(classifyHttp('GET', '/api/federation/jobs').verdict, 'read');
  assert.equal(classifyHttp('GET', '/api/federation/jobs/job_123').verdict, 'read');
});

// ============================================================================
// 2. GET /api/harnesses 保持旧版 5 宿主契约，?apiVersion=2 返回 5+2 严格四态
// ============================================================================
test('2. GET /api/harnesses preserves legacy 5-host contract and ?apiVersion=2 returns 5 primary + 2 legacy 4-state projection', async () => {
  const ctx = await bootWave7Server();
  try {
    // Legacy v1 contract (no apiVersion param)
    const legacyRes = await httpReq(ctx.port, 'GET', '/api/harnesses');
    assert.equal(legacyRes.status, 200);
    assert.equal(legacyRes.json.ok, true);
    assert.equal(legacyRes.json.total, 5);
    assert.equal(Array.isArray(legacyRes.json.harnesses), true);
    assert.equal(legacyRes.json.harnesses.length, 5);
    assert.equal(legacyRes.json.apiVersion, undefined);

    // Wave 7 v2 contract
    const v2Res = await httpReq(ctx.port, 'GET', '/api/harnesses?apiVersion=2');
    assert.equal(v2Res.status, 200);
    assert.match(String(v2Res.headers['cache-control'] || ''), /no-store/i);
    assert.equal(v2Res.json.ok, true);
    assert.equal(v2Res.json.apiVersion, 2);
    assert.equal(v2Res.json.coreInstanceId, ctx.control.coreInstanceId);
    assert.equal(Array.isArray(v2Res.json.primary), true);
    assert.equal(Array.isArray(v2Res.json.legacy), true);
    assert.equal(v2Res.json.primary.length, 5);
    assert.equal(v2Res.json.legacy.length, 2);
    assert.deepEqual(
      v2Res.json.primary.map((h) => h.platformId),
      ['codex', 'claude-code', 'antigravity', 'opencode', 'generic-mcp'],
    );
    assert.deepEqual(
      v2Res.json.legacy.map((h) => h.platformId),
      ['dsh', 'zcode'],
    );

    const allowedStates = new Set(['not_installed', 'installed_unlinked', 'mcp_only', 'full_linked']);
    for (const h of [...v2Res.json.primary, ...v2Res.json.legacy]) {
      assert.ok(allowedStates.has(h.linkState), `Invalid linkState for ${h.platformId}: ${h.linkState}`);
      assert.notEqual(h.linkState, 'full_linked', `Fresh server must never fake full_linked for ${h.platformId}`);
      assert.equal(typeof h.verifiedCapabilities, 'object');
      assert.equal(Array.isArray(h.instances), true);
      assert.equal(Array.isArray(h.reasonCodes), true);
    }

    // P1-1: Non-loopback GET /api/harnesses?apiVersion=2 must be rejected with 403 FORBIDDEN_NON_LOOPBACK
    const nonLoopbackRes = await new Promise((resolve) => {
      const fakeReq = Object.assign(new EventEmitter(), {
        method: 'GET',
        url: '/api/harnesses?apiVersion=2',
        headers: { host: `127.0.0.1:${ctx.port}` },
        socket: { remoteAddress: '192.168.1.42' },
      });
      let statusCode = 0;
      const chunks = [];
      const fakeRes = {
        setHeader() {},
        writeHead(code) { statusCode = code; return this; },
        write(chunk) { if (chunk) chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk))); },
        end(chunk) {
          if (chunk) chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(String(chunk)));
          const bodyText = Buffer.concat(chunks).toString('utf8');
          let bodyJson = null;
          try { bodyJson = JSON.parse(bodyText); } catch {}
          resolve({ status: statusCode, json: bodyJson, text: bodyText });
        },
      };
      ctx.srv.emit('request', fakeReq, fakeRes);
    });
    assert.equal(nonLoopbackRes.status, 403);
    assert.equal(nonLoopbackRes.json.code, 'FORBIDDEN_NON_LOOPBACK');
  } finally {
    await ctx.close();
  }
});

// ============================================================================
// 3. GET /api/harnesses/codex/onboarding-prompt 严格回环 + no-store + 零明文令牌
// ============================================================================
test('3. GET /api/harnesses/codex/onboarding-prompt enforces no-store, loopback endpoint ignoring forged Host/query, and zero plaintext token', async () => {
  const ctx = await bootWave7Server({ allowedHosts: ['forged-tunnel.example.com'] });
  try {
    const res = await httpReq(
      ctx.port,
      'GET',
      '/api/harnesses/codex/onboarding-prompt?baseUrl=http://evil.example.com:9999&host=evil.example.com',
      null,
      { headers: { Host: 'forged-tunnel.example.com' } },
    );
    assert.equal(res.status, 200);
    assert.match(String(res.headers['cache-control'] || ''), /no-store/i);
    assert.equal(res.json.ok, true);
    assert.equal(res.json.harnessId, 'codex');
    assert.equal(res.json.endpoints.baseUrl, `http://127.0.0.1:${ctx.port}`);
    assert.equal(res.json.endpoints.mcpUrl, `http://127.0.0.1:${ctx.port}/mcp`);
    assert.equal(res.json.endpoints.controlUrl, `ws://127.0.0.1:${ctx.port}/control`);
    assert.doesNotMatch(res.text, /forged-tunnel\.example\.com/i);
    assert.doesNotMatch(res.text, /evil\.example\.com/i);
    assert.equal(res.text.includes(ctx.token), false, 'Prompt must never leak plaintext session token');
    assert.match(res.json.promptMarkdown, /AGENT_SOUL_TOKEN/);

    const unknownRes = await httpReq(ctx.port, 'GET', '/api/harnesses/nonexistent-host/onboarding-prompt');
    assert.equal(unknownRes.status, 404);
    assert.equal(unknownRes.json.code, 'UNKNOWN_HARNESS');
  } finally {
    await ctx.close();
  }
});

// ============================================================================
// 4. POST /api/harnesses/codex/pair 鉴权、严格 Origin/只读门禁与完整 Ed25519 begin -> confirm
// ============================================================================
test('4. POST /api/harnesses/codex/pair enforces 401 auth, strict port-bound Origin & readonly guards, confirmationToken, and Ed25519 begin -> confirm', async () => {
  const ctx = await bootWave7Server();
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    // 4A. Missing token -> 401
    const unauth = await httpReq(ctx.port, 'POST', '/api/harnesses/codex/pair', { action: 'begin' });
    assert.equal(unauth.status, 401);

    // 4B. Forged external Origin -> 403 FORBIDDEN_ORIGIN
    const badOrigin = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      { action: 'begin' },
      { token: ctx.token, headers: { Origin: 'https://attacker.example.com' } },
    );
    assert.equal(badOrigin.status, 403);
    assert.equal(badOrigin.json.code, 'FORBIDDEN_ORIGIN');

    // 4C. P1-1: Missing Origin, mismatched loopback alias (localhost vs 127.0.0.1), wrong port, or wrong scheme -> 403 FORBIDDEN_ORIGIN
    const missingOrigin = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      { action: 'begin' },
      { token: ctx.token },
    );
    assert.equal(missingOrigin.status, 403);
    assert.equal(missingOrigin.json.code, 'FORBIDDEN_ORIGIN');

    const mismatchedLoopbackHostOrigin = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      { action: 'begin' },
      { token: ctx.token, headers: { Origin: `http://localhost:${ctx.port}` } },
    );
    assert.equal(mismatchedLoopbackHostOrigin.status, 403);
    assert.equal(mismatchedLoopbackHostOrigin.json.code, 'FORBIDDEN_ORIGIN');

    const wrongPortOrigin = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      { action: 'begin' },
      { token: ctx.token, headers: { Origin: `http://127.0.0.1:${ctx.port === 65535 ? 65534 : ctx.port + 1}` } },
    );
    assert.equal(wrongPortOrigin.status, 403);
    assert.equal(wrongPortOrigin.json.code, 'FORBIDDEN_ORIGIN');

    const wrongSchemeOrigin = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      { action: 'begin' },
      { token: ctx.token, headers: { Origin: `https://127.0.0.1:${ctx.port}` } },
    );
    assert.equal(wrongSchemeOrigin.status, 403);
    assert.equal(wrongSchemeOrigin.json.code, 'FORBIDDEN_ORIGIN');

    // 4D. Readonly mode -> 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    const roRes = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      { action: 'begin' },
      { token: ctx.token, headers: { Origin: `http://127.0.0.1:${ctx.port}` } },
    );
    assert.equal(roRes.status, 403);
    assert.equal(roRes.json.code, 'SOUL_READONLY');
    delete process.env.AGENT_SOUL_READONLY;

    // 4E. Full Ed25519 begin -> confirm lifecycle (with matching Origin & confirmationToken)
    const kp = genEd25519Keypair();
    const beg = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      {
        action: 'begin',
        publicKey: kp.publicKeyPem,
        label: 'Codex E2E Host',
      },
      { token: ctx.token, headers: { Origin: `http://127.0.0.1:${ctx.port}` } },
    );
    assert.equal(beg.status, 200);
    assert.equal(beg.json.ok, true);
    assert.ok(beg.json.challengeId);
    assert.ok(beg.json.challengePayload);

    const sig = signEd25519(kp.privateKey, beg.json.challengePayload);

    // Confirm without confirmationToken must fail closed (403 UI_CONFIRMATION_REQUIRED)
    const noTokenConf = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      {
        action: 'confirm',
        challengeId: beg.json.challengeId,
        signature: sig,
        localUserConfirmed: true,
      },
      { token: ctx.token, headers: { Origin: `http://127.0.0.1:${ctx.port}` } },
    );
    assert.equal(noTokenConf.status, 403);
    assert.equal(noTokenConf.json.code, 'UI_CONFIRMATION_REQUIRED');

    const confirmationToken = resolveConfirmationToken(ctx, beg.json);
    assert.ok(confirmationToken, 'Trusted local UI must be able to obtain one-time confirmationToken');

    const conf = await httpReq(
      ctx.port,
      'POST',
      '/api/harnesses/codex/pair',
      {
        action: 'confirm',
        challengeId: beg.json.challengeId,
        signature: sig,
        confirmationToken,
        localUserConfirmed: true,
      },
      { token: ctx.token, headers: { Origin: `http://127.0.0.1:${ctx.port}` } },
    );
    assert.equal(conf.status, 200);
    assert.equal(conf.json.ok, true);
    assert.equal(conf.json.status, 'active');
    assert.equal(conf.json.trusted, true);
    assert.ok(conf.json.hostInstanceId);
    assert.ok(conf.json.keyId);

    // 4F. Paired instance is projected in GET /api/harnesses?apiVersion=2 with verified pairing evidence
    const v2After = await httpReq(ctx.port, 'GET', '/api/harnesses?apiVersion=2');
    assert.equal(v2After.status, 200);
    const codexView = v2After.json.primary.find((h) => h.platformId === 'codex');
    assert.ok(codexView);
    const inst = codexView.instances.find((x) => x.hostInstanceId === conf.json.hostInstanceId);
    assert.ok(inst, 'Paired codex instance should appear in v2 projection');
    assert.equal(inst.verifiedCapabilities.pairing, true);
    assert.equal(inst.linkState, 'installed_unlinked', 'Pairing alone must not fabricate mcp_only or full_linked');
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    await ctx.close();
  }
});

// ============================================================================
// 5. /api/federation/jobs 与 /api/federation/coordination/pause 端到端 + P1-1 防伪造 + P1-6 默认诚实拒绝
// ============================================================================
test('5. /api/federation/jobs & /pause enforce auth, reject spoofed peer headers (P1-1), fail-closed when unconfigured (P1-6), and run end-to-end with injected adapters', async () => {
  // 5.0 P1-6: Default server without injected runners must NOT synthesize fake draft / fake success
  const defaultCtx = await bootWave7Server({ useDefaultRunners: true });
  try {
    const defOriginHdr = { Origin: `http://127.0.0.1:${defaultCtx.port}` };
    async function pairDefault(platformId, label) {
      const kp = genEd25519Keypair();
      const beg = await httpReq(
        defaultCtx.port,
        'POST',
        `/api/harnesses/${platformId}/pair`,
        { action: 'begin', publicKey: kp.publicKeyPem, label },
        { token: defaultCtx.token, headers: defOriginHdr },
      );
      assert.equal(beg.status, 200);
      const confirmationToken = resolveConfirmationToken(defaultCtx, beg.json);
      const conf = await httpReq(
        defaultCtx.port,
        'POST',
        `/api/harnesses/${platformId}/pair`,
        {
          action: 'confirm',
          challengeId: beg.json.challengeId,
          signature: signEd25519(kp.privateKey, beg.json.challengePayload),
          confirmationToken,
          localUserConfirmed: true,
        },
        { token: defaultCtx.token, headers: defOriginHdr },
      );
      assert.equal(conf.status, 200);
      return { ...kp, hostInstanceId: conf.json.hostInstanceId, keyId: conf.json.keyId };
    }
    const origDef = await pairDefault('claude-code', 'Default Origin');
    const tgtDef = await pairDefault('codex', 'Default Target');

    // Triggering verify-loop on default unconfigured server must fail honestly with not_probed (never fake green)
    const verStart = await httpReq(
      defaultCtx.port,
      'POST',
      '/api/harnesses/codex/verify-loop',
      { originInstanceId: origDef.hostInstanceId, targetInstanceId: tgtDef.hostInstanceId },
      { token: defaultCtx.token, headers: defOriginHdr },
    );
    assert.equal(verStart.status, 202);
    let verState = null;
    for (let i = 0; i < 40; i += 1) {
      const poll = await httpReq(
        defaultCtx.port,
        'GET',
        `/api/harnesses/codex/verify-loop/${encodeURIComponent(verStart.json.verificationId)}`,
        null,
        { token: defaultCtx.token },
      );
      assert.equal(poll.status, 200);
      verState = poll.json;
      if (verState.status === 'failed' || verState.status === 'passed') break;
      await new Promise((r) => setTimeout(r, 20));
    }
    assert.equal(verState.status, 'failed', 'Unconfigured verification engine must never report passed');
    assert.equal(verState.failureCode, 'CAPABILITY_NOT_PROBED');
  } finally {
    await defaultCtx.close();
  }

  // 5.1 Configured test adapters end-to-end + P1-1 spoofed header & unauthenticated origin rejection
  let activeVerifiedHostId = null;
  const ctx = await bootWave7Server({
    resolveWave7HostContext: (req) => {
      // 模拟服务端已通过 control-v2 / 受控本地通道核验的活跃会话上下文（绝不读取客户端自报的 x-host-instance-id 头）
      if (activeVerifiedHostId && req.headers['x-test-verified-session'] === 'server-bound-session-1') {
        return { authenticatedHostInstanceId: activeVerifiedHostId };
      }
      return null;
    },
  });
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    // 5A. Auth fail-closed on GET/POST jobs and POST pause
    assert.equal((await httpReq(ctx.port, 'GET', '/api/federation/jobs')).status, 401);
    assert.equal((await httpReq(ctx.port, 'POST', '/api/federation/jobs', {})).status, 401);
    assert.equal((await httpReq(ctx.port, 'POST', '/api/federation/coordination/pause', { paused: true })).status, 401);

    // 5B. P1-1: Caller-spoofed x-host-instance-id header or requesterInstanceId query must be rejected (403)
    const spoofHeaderGet = await httpReq(ctx.port, 'GET', '/api/federation/jobs', null, {
      token: ctx.token,
      headers: { 'x-host-instance-id': 'spoofed-peer-instance' },
    });
    assert.equal(spoofHeaderGet.status, 403);
    assert.equal(spoofHeaderGet.json.code, 'UNVERIFIED_HOST_IDENTITY');

    const spoofQueryGet = await httpReq(ctx.port, 'GET', '/api/federation/jobs?requesterInstanceId=spoofed-peer', null, {
      token: ctx.token,
    });
    assert.equal(spoofQueryGet.status, 403);
    assert.equal(spoofQueryGet.json.code, 'UNVERIFIED_HOST_IDENTITY');

    // 5C. Readonly blocks POST jobs and POST pause
    const exactOriginHdr = { Origin: `http://127.0.0.1:${ctx.port}` };
    process.env.AGENT_SOUL_READONLY = '1';
    const roJob = await httpReq(ctx.port, 'POST', '/api/federation/jobs', {}, { token: ctx.token, headers: exactOriginHdr });
    assert.equal(roJob.status, 403);
    assert.equal(roJob.json.code, 'SOUL_READONLY');
    const roPause = await httpReq(ctx.port, 'POST', '/api/federation/coordination/pause', { paused: true }, { token: ctx.token, headers: exactOriginHdr });
    assert.equal(roPause.status, 403);
    assert.equal(roPause.json.code, 'SOUL_READONLY');
    delete process.env.AGENT_SOUL_READONLY;

    async function pairViaHttp(platformId, label) {
      const kp = genEd25519Keypair();
      const beg = await httpReq(
        ctx.port,
        'POST',
        `/api/harnesses/${platformId}/pair`,
        { action: 'begin', publicKey: kp.publicKeyPem, label },
        { token: ctx.token, headers: exactOriginHdr },
      );
      assert.equal(beg.status, 200);
      const confirmationToken = resolveConfirmationToken(ctx, beg.json);
      const conf = await httpReq(
        ctx.port,
        'POST',
        `/api/harnesses/${platformId}/pair`,
        {
          action: 'confirm',
          challengeId: beg.json.challengeId,
          signature: signEd25519(kp.privateKey, beg.json.challengePayload),
          confirmationToken,
          localUserConfirmed: true,
        },
        { token: ctx.token, headers: exactOriginHdr },
      );
      assert.equal(conf.status, 200);
      return { ...kp, hostInstanceId: conf.json.hostInstanceId, keyId: conf.json.keyId };
    }

    const origin = await pairViaHttp('claude-code', 'Origin Claude');
    const target = await pairViaHttp('codex', 'Target Codex');
    assert.equal(ctx.coordinationEngine.registerWorkspace({ workspaceId: 'ws_e2e', rootPath: ctx.wsDir }).ok, true);

    // 5D. Unauthenticated origin without verified server-side host context must fail closed (401 ORIGIN_AUTH_REQUIRED)
    const unverifiedOriginPost = await httpReq(
      ctx.port,
      'POST',
      '/api/federation/jobs',
      {
        coordinationVersion: COORDINATION_PROTOCOL_VERSION,
        kind: 'task',
        originInstanceId: origin.hostInstanceId,
        targetInstanceId: target.hostInstanceId,
        title: 'Unverified Origin Attempt',
        body: 'Must fail closed without server-verified host context',
        payload: {
          execution: {
            workspace: 'ws_e2e',
            operations: ['create_file'],
            scope: { paths: ['receipt.txt'] },
          },
        },
      },
      { token: ctx.token, headers: exactOriginHdr },
    );
    assert.equal(unverifiedOriginPost.status, 401);
    assert.equal(unverifiedOriginPost.json.code, 'ORIGIN_AUTH_REQUIRED');

    // 5E. POST /api/federation/jobs via server-verified host context succeeds (201)
    activeVerifiedHostId = origin.hostInstanceId;
    const created = await httpReq(
      ctx.port,
      'POST',
      '/api/federation/jobs',
      {
        coordinationVersion: COORDINATION_PROTOCOL_VERSION,
        kind: 'task',
        originInstanceId: origin.hostInstanceId,
        targetInstanceId: target.hostInstanceId,
        title: 'Wave 7 E2E Draft Task',
        body: 'Generate an isolated read-only draft for receipt.txt',
        payload: {
          execution: {
            workspace: 'ws_e2e',
            operations: ['create_file'],
            scope: { paths: ['receipt.txt'] },
          },
        },
      },
      {
        token: ctx.token,
        headers: { ...exactOriginHdr, 'x-test-verified-session': 'server-bound-session-1' },
      },
    );
    assert.equal(created.status, 201, `Expected 201, got ${created.status}: ${created.text}`);
    assert.equal(created.json.ok, true);
    assert.ok(created.json.jobId);
    activeVerifiedHostId = null;

    // 5E. GET /api/federation/jobs & GET /api/federation/jobs/:jobId for trusted local UI
    const listLocal = await httpReq(ctx.port, 'GET', '/api/federation/jobs', null, { token: ctx.token });
    assert.equal(listLocal.status, 200);
    assert.equal(listLocal.json.ok, true);
    assert.equal(listLocal.json.paused, false);
    assert.ok(listLocal.json.jobs.some((j) => j.jobId === created.json.jobId));

    const itemRes = await httpReq(
      ctx.port,
      'GET',
      `/api/federation/jobs/${encodeURIComponent(created.json.jobId)}`,
      null,
      { token: ctx.token },
    );
    assert.equal(itemRes.status, 200);
    assert.equal(itemRes.json.job.jobId, created.json.jobId);

    // 5F. POST /api/federation/coordination/pause -> pause & resume with zero auto-replay
    const paused = await httpReq(
      ctx.port,
      'POST',
      '/api/federation/coordination/pause',
      { paused: true, reason: 'e2e-emergency-stop' },
      { token: ctx.token, headers: exactOriginHdr },
    );
    assert.equal(paused.status, 200);
    assert.equal(paused.json.ok, true);
    assert.equal(paused.json.paused, true);

    const listPaused = await httpReq(ctx.port, 'GET', '/api/federation/jobs', null, { token: ctx.token });
    assert.equal(listPaused.status, 200);
    assert.equal(listPaused.json.paused, true);

    const resumed = await httpReq(
      ctx.port,
      'POST',
      '/api/federation/coordination/pause',
      { paused: false, reason: 'e2e-resume' },
      { token: ctx.token, headers: exactOriginHdr },
    );
    assert.equal(resumed.status, 200);
    assert.equal(resumed.json.ok, true);
    assert.equal(resumed.json.paused, false);
    assert.equal(resumed.json.autoReplayedApprovals, 0);
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    await ctx.close();
  }
});

// ============================================================================
// 6. 静态共享模块 /shared/host-onboarding.js、/settings、/setup 与 /control 回环门禁 (P1-4) + control-v2
// ============================================================================
test('6. /shared/host-onboarding.js (200 JS), /settings & /setup mount hooks, /control loopback-only (P1-4) & control-v2 upgrade', async () => {
  // Even when config.host is 0.0.0.0, /control upgrade must reject non-loopback remote sockets with 403!
  const ctx = await bootWave7Server({ bindHost: '0.0.0.0' });
  try {
    // 6A. Static JS module
    const jsRes = await httpReq(ctx.port, 'GET', '/shared/host-onboarding.js');
    assert.equal(jsRes.status, 200);
    assert.match(String(jsRes.headers['content-type'] || ''), /javascript/i);
    assert.match(jsRes.text, /export function mountHostOnboardingCenter/);
    assert.match(jsRes.text, /export function mountCoordinationQueue/);

    // 6B. /settings includes Wave 7 mount hooks
    const settingsRes = await httpReq(ctx.port, 'GET', '/settings');
    assert.equal(settingsRes.status, 200);
    assert.match(settingsRes.text, /id="hostOnboardingCenterMount"/);
    assert.match(settingsRes.text, /id="coordinationQueueMount"/);
    assert.match(settingsRes.text, /\/shared\/host-onboarding\.js/);
    assert.match(settingsRes.text, /mountHostOnboardingCenter/);
    assert.match(settingsRes.text, /mountCoordinationQueue/);

    // 6C. /setup includes Wave 7 mount hook
    const setupRes = await httpReq(ctx.port, 'GET', '/setup');
    assert.equal(setupRes.status, 200);
    assert.match(setupRes.text, /id="setupHostOnboardingMount"/);
    assert.match(setupRes.text, /\/shared\/host-onboarding\.js/);
    assert.match(setupRes.text, /mountHostOnboardingCenter/);

    // 6D. P1-4: Non-loopback /control upgrade is immediately rejected with 403 before wsAccept/attach
    const fakeChunks = [];
    let destroyed = false;
    const fakeSocket = Object.assign(new EventEmitter(), {
      remoteAddress: '192.168.1.42',
      end(data) { if (data) fakeChunks.push(String(data)); },
      write(data) { if (data) fakeChunks.push(String(data)); },
      destroy() { destroyed = true; },
      setNoDelay() {},
    });
    const fakeReq = {
      url: '/control',
      headers: {
        host: `127.0.0.1:${ctx.port}`,
        upgrade: 'websocket',
        connection: 'Upgrade',
        'sec-websocket-key': crypto.randomBytes(16).toString('base64'),
        'sec-websocket-protocol': CONTROL_V2_SUBPROTOCOL,
      },
      socket: fakeSocket,
    };
    ctx.srv.emit('upgrade', fakeReq, fakeSocket, Buffer.alloc(0));
    assert.match(fakeChunks.join(''), /^HTTP\/1\.1 403 Forbidden\r\n/);
    assert.equal(ctx.control.snapshot().length, 0, 'Non-loopback upgrade must never attach to ControlHub');
    assert.equal(destroyed, false);

    // 6E. Loopback /control WebSocket upgrade negotiates agent-soul.control.v2 subprotocol cleanly
    const wsKey = crypto.randomBytes(16).toString('base64');
    const upgradeRes = await new Promise((resolve, reject) => {
      const req = http.request({
        hostname: '127.0.0.1',
        port: ctx.port,
        path: '/control',
        method: 'GET',
        headers: {
          Host: `127.0.0.1:${ctx.port}`,
          Connection: 'Upgrade',
          Upgrade: 'websocket',
          'Sec-WebSocket-Version': '13',
          'Sec-WebSocket-Key': wsKey,
          'Sec-WebSocket-Protocol': CONTROL_V2_SUBPROTOCOL,
        },
      });
      req.on('upgrade', (res, socket) => {
        const subproto = res.headers['sec-websocket-protocol'];
        socket.destroy();
        resolve({ statusCode: res.statusCode, subproto });
      });
      req.on('response', (res) => {
        res.resume();
        resolve({ statusCode: res.statusCode, subproto: null });
      });
      req.on('error', reject);
      req.end();
    });
    assert.equal(upgradeRes.statusCode, 101);
    assert.equal(upgradeRes.subproto, CONTROL_V2_SUBPROTOCOL);
  } finally {
    await ctx.close();
  }
});
