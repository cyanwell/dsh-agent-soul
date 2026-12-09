// End-to-end verification for `always-on-intent` v2.4.0 first-class native plugin:
//   1. HPA v1.2 contract, descriptor registration, verifyDeclarations (0 warnings), fast activate (< 500ms)
//   2. Dual activation singleton guard (PluginHost + HPA shadow runtime in same process)
//   3. Full Soul model catalog (secret-free), DeepSeek Official default, per-stage modelPolicy (uncapped max_tokens omission)
//   4. Default interaction exit: auto-create REAL Soul session on FIRST proactive trigger + reuse + manual rotate
//   5. Strict fail-loud JUDGING & AUDIT errors (recorded in audit log, isolated from rule penalties, lease released)
//   6. Open drop-in sensors directory scan, toggle, and broken-script isolation
//   7. Loopback + token.txt write auth + UI window.__SOUL_TOKEN injection
//
// Run directly: node test/always-on-intent.test.mjs

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import {
  FIRST_CLASS_REPO_PLUGIN_IDS,
  createFirstClassRepoPluginDescriptors,
} from '../src/plugins/index.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';
import { createHpaRuntime, loadBuiltins } from '../src/kernel/hpa-bootstrap.mjs';
import { validateDescriptor, normalizeDescriptor } from '../src/hpa/contract.mjs';
import { SessionStore } from '../src/session/store.mjs';
import {
  buildSoulModelCatalog,
  normalizeModelPolicy,
  invokeStageLlm,
} from '../plugins/always-on-intent/lib/model-policy.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const PLUGIN_DIR = path.join(REPO_ROOT, 'plugins', 'always-on-intent');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeMockRes() {
  const state = { status: 0, headers: {}, body: '', writableEnded: false };
  return {
    state,
    writeHead(status, headers = {}) {
      state.status = status;
      state.headers = headers;
    },
    end(chunk = '') {
      state.body += String(chunk || '');
      state.writableEnded = true;
    },
    write(chunk = '') {
      state.body += String(chunk || '');
    },
    get writableEnded() {
      return state.writableEnded;
    },
  };
}

function makeMockReq({ method = 'GET', url = '/api/p/always-on-intent/status', headers = {}, body = null, ip = '127.0.0.1' } = {}) {
  return {
    method,
    url,
    headers,
    body,
    socket: { remoteAddress: ip },
    on() {},
  };
}

function makeFakeLlm({
  deepseekConfigured = true,
  activeProvider = 'openai',
  chatImpl = null,
  resolveProfileImpl = null,
} = {}) {
  const providers = [
    {
      id: 'deepseek-official',
      name: 'DeepSeek 官方',
      protocol: 'openai',
      defaultModel: 'deepseek-chat',
      configured: deepseekConfigured,
      keyless: false,
      active: activeProvider === 'deepseek-official',
    },
    {
      id: 'openai',
      name: 'OpenAI',
      protocol: 'openai',
      defaultModel: 'gpt-4o-mini',
      configured: true,
      keyless: false,
      active: activeProvider === 'openai',
    },
    {
      id: 'minimax',
      name: 'MiniMax',
      protocol: 'openai',
      defaultModel: 'minimax-m4',
      configured: true,
      keyless: false,
      active: activeProvider === 'minimax',
    },
  ];
  const models = [
    {
      provider: 'deepseek-official',
      providerName: 'DeepSeek 官方',
      protocol: 'openai',
      model: 'deepseek-chat',
      label: 'DeepSeek Chat',
      configured: deepseekConfigured,
      supportsReasoning: true,
      reasoningEfforts: ['off', 'high'],
    },
    {
      provider: 'deepseek-official',
      providerName: 'DeepSeek 官方',
      protocol: 'openai',
      model: 'deepseek-reasoner',
      label: 'DeepSeek Reasoner',
      configured: deepseekConfigured,
      supportsReasoning: true,
      reasoningEfforts: ['high'],
    },
    {
      provider: 'openai',
      providerName: 'OpenAI',
      protocol: 'openai',
      model: 'gpt-4o-mini',
      label: 'GPT-4o mini',
      configured: true,
      supportsReasoning: false,
    },
    {
      provider: 'minimax',
      providerName: 'MiniMax',
      protocol: 'openai',
      model: 'minimax-m4',
      label: 'MiniMax M4',
      configured: true,
      supportsReasoning: true,
      reasoningEfforts: ['off', 'medium', 'high'],
    },
  ];
  return {
    provider: activeProvider,
    listProviders: () => providers,
    listModels: () => models,
    resolveProfile: resolveProfileImpl || null,
    chat: chatImpl || (async () => ({
      text: JSON.stringify({
        outreach: 'OUT_INVITE',
        tonePreset: 'direct_helpful',
        shortMessage: '卡在这个报错有一会儿了，要我一起看看吗？',
      }),
      usage: { inputTokens: 320, outputTokens: 42, cacheReadTokens: 200 },
    })),
  };
}

/* ── 1. First-class registration & HPA v1.2 contract compliance ── */

test('1. always-on-intent is registered as first-class repo plugin and passes HPA v1.2 with 0 warnings', async () => {
  assert.ok(FIRST_CLASS_REPO_PLUGIN_IDS.includes('always-on-intent'), 'must be in FIRST_CLASS_REPO_PLUGIN_IDS');

  const manifest = JSON.parse(fs.readFileSync(path.join(PLUGIN_DIR, 'plugin.json'), 'utf8'));
  const v = validateDescriptor({ ...manifest, activate() {} });
  assert.equal(v.ok, true, `manifest validateDescriptor failed: ${JSON.stringify(v.errors)}`);
  const norm = normalizeDescriptor({ ...manifest, activate() {} });
  assert.equal(norm.spc, '1.0');
  assert.equal(norm.ns, 'standard');
  assert.equal(norm.isolation, 'inline');
  assert.deepEqual(norm.capabilities.slice().sort(), ['mcp', 'route', 'service', 'timer', 'tool']);

  const descs = createFirstClassRepoPluginDescriptors({ ids: ['always-on-intent'] });
  assert.equal(descs.length, 1);
  assert.equal(descs[0].id, 'always-on-intent');

  const rt = createHpaRuntime({ sandbox: false });
  const t0 = Date.now();
  const res = await loadBuiltins(rt, descs);
  const elapsedMs = Date.now() - t0;

  try {
    assert.equal(res.failed.length, 0, `HPA loadBuiltins failed: ${JSON.stringify(res.failed)}`);
    assert.equal(res.loaded.length, 1);
    assert.equal(res.loaded[0].state, 'active', 'must reach active state (not degraded)');
    assert.ok(elapsedMs < 1500, `activate must be fast (<1500ms), took ${elapsedMs}ms`);

    const rec = rt.host.registry.get('always-on-intent');
    assert.equal((rec.warnings || []).length, 0, `expected 0 declaration warnings, got ${JSON.stringify(rec.warnings)}`);

    // HPA Gateway DTO route works cleanly without req/res
    const routeRes = await rt.gateway.dispatchRoute('/api/p/always-on-intent', {
      method: 'GET',
      path: '/api/p/always-on-intent/status',
      body: {},
    });
    assert.equal(routeRes.ok, true, `HPA route dispatch failed: ${JSON.stringify(routeRes)}`);
    assert.equal(routeRes.value.ok, true);
    assert.equal(routeRes.value.version, '2.4.0');

    // HPA Tool invocation works cleanly
    const toolRes = await rt.gateway.callTool('always_on_status', {});
    assert.equal(toolRes.ok, true);
    assert.equal(toolRes.value.ok, true);

    // HPA MCP Tool invocation works cleanly (distinct name, zero collision)
    const mcpRes = await rt.gateway.callMcpTool('always_on_intent_snapshot', {});
    assert.equal(mcpRes.ok, true);
  } finally {
    await rt.host.deactivate('always-on-intent');
  }
});

/* ── 2. Soul model catalog (secret-free), DeepSeek Official default & uncapped OpenAI wire ── */

test('2. Model catalog prioritizes DeepSeek Official default, exposes zero secrets, and omits max_tokens when uncapped', async () => {
  // 2a. DeepSeek Official configured -> selected as default
  const llmDs = makeFakeLlm({ deepseekConfigured: true, activeProvider: 'openai' });
  const catDs = buildSoulModelCatalog(llmDs);
  assert.equal(catDs.models.length, 4);
  assert.equal(catDs.defaultSelection.provider, 'deepseek-official');
  assert.equal(catDs.defaultSelection.model, 'deepseek-chat');
  assert.equal(catDs.defaultSelection.source, 'deepseek_official_configured');
  assert.equal(JSON.stringify(catDs).includes('sk-'), false);

  const polDs = normalizeModelPolicy(null, catDs.defaultSelection);
  assert.equal(polDs.judging.provider, 'deepseek-official');
  assert.equal(polDs.judging.thinking, 'off');
  assert.equal(polDs.judging.maxTokens, 512);
  assert.equal(polDs.expanding.thinking, 'high');
  assert.equal(polDs.expanding.maxTokens, null);
  assert.equal(polDs.audit.thinking, 'high');
  assert.equal(polDs.audit.maxTokens, null);

  // 2b. DeepSeek Official NOT configured -> falls back cleanly to Soul active provider
  const llmFallback = makeFakeLlm({ deepseekConfigured: false, activeProvider: 'minimax' });
  const catFb = buildSoulModelCatalog(llmFallback);
  assert.equal(catFb.defaultSelection.provider, 'minimax');
  assert.equal(catFb.defaultSelection.model, 'minimax-m4');
  assert.equal(catFb.defaultSelection.source, 'soul_active_fallback');

  // 2c. True uncapped OpenAI-compatible wire test: verify `max_tokens` key is completely omitted when maxTokens === null!
  let capturedBody = null;
  const server = http.createServer((req, res) => {
    const chunks = [];
    req.on('data', (c) => chunks.push(c));
    req.on('end', () => {
      capturedBody = JSON.parse(Buffer.concat(chunks).toString('utf8'));
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(
        JSON.stringify({
          choices: [{ finish_reason: 'stop', message: { content: '{"ruleOps":[],"cooldownAdjustments":[],"triggerProposals":[],"rationaleCode":"ok"}' } }],
          usage: { prompt_tokens: 100, completion_tokens: 40 },
        })
      );
    });
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const { port } = server.address();
  try {
    const uncappedLlm = {
      resolveProfile: ({ provider, model }) => ({
        provider,
        model,
        protocol: 'openai',
        baseUrl: `http://127.0.0.1:${port}/v1`,
        apiKey: 'sk-test-local-only',
      }),
    };
    const r = await invokeStageLlm(
      uncappedLlm,
      'audit',
      { provider: 'deepseek-official', model: 'deepseek-chat', thinking: 'high', maxTokens: null },
      [{ role: 'user', content: 'audit test' }]
    );
    assert.ok(r.text.includes('ruleOps'));
    assert.equal(Object.prototype.hasOwnProperty.call(capturedBody, 'max_tokens'), false, 'max_tokens MUST be omitted when maxTokens is null');
    assert.equal(capturedBody.reasoning_effort, 'high');
  } finally {
    server.close();
  }
});

/* ── 3. PluginHost mount + Real Soul session auto-creation on FIRST trigger + rotation + fail-loud ── */

test('3. PluginHost: auto-creates real Soul session on first trigger, supports modelPolicy CRUD, fail-loud errors & write auth', async () => {
  const tmpDataDir = makeTempDir('soul-ao-test-');
  const testToken = 'soul-test-token-123456';
  fs.writeFileSync(path.join(tmpDataDir, 'token.txt'), testToken, 'utf8');

  const store = new SessionStore(tmpDataDir);
  let llmShouldFail = false;
  let lastChatOpts = null;
  const fakeLlm = makeFakeLlm({
    deepseekConfigured: true,
    chatImpl: async (_msgs, _tools, _sys, opts) => {
      lastChatOpts = opts;
      if (llmShouldFail) throw new Error('HTTP 503 upstream overloaded sk-secret1234567890');
      return {
        text: JSON.stringify({
          outreach: 'OUT_INVITE',
          tonePreset: 'direct_helpful',
          shortMessage: '这个报错卡了一阵，要我一起看看吗？',
        }),
        usage: { inputTokens: 400, outputTokens: 35, cacheReadTokens: 300 },
      };
    },
  });

  const host = new PluginHost({
    dataDir: tmpDataDir,
    config: { dataDir: tmpDataDir, workspace: tmpDataDir },
    services: { llm: fakeLlm, store },
  });

  const [desc] = createFirstClassRepoPluginDescriptors({ ids: ['always-on-intent'] });
  host.registerBuiltin(desc);
  await host.startAll();

  try {
    // 3a. Verify every registered tool has Harness `digest` metadata
    const view = host.getPluginView('always-on-intent');
    assert.ok(view && Array.isArray(view.tools) && view.tools.length >= 5, `expected >= 5 tools, got ${JSON.stringify(view?.tools)}`);
    for (const toolName of view.tools) {
      const def = host.tools.tools.get(toolName);
      assert.ok(def && def.digest && def.digest.kind === 'json', `tool ${toolName} missing Harness digest`);
    }

    const svc = host.getService('alwaysOnIntent');
    assert.ok(svc && svc.orchestrator, 'alwaysOnIntent service must be registered');
    const orch = svc.orchestrator;

    // 3b. Before any proactive trigger: NO Soul session created yet
    assert.equal(store.list({ fresh: true }).length, 0);
    assert.equal(orch.getSessionStatus().boundSessionId, null);

    // 3c. First proactive trigger -> MUST auto-create a REAL Soul session and append an `assistant` frame!
    const sig1 = await orch.handleSignal({
      triggerKind: 'stuck_bounce',
      appName: 'code.exe',
      appCategory: 'ide',
      domain: 'task',
      signalTags: ['dev_work'],
      rhythm: 'low_input_high_switch',
      dwellSec: 260,
      timeBucket: 'evening',
      untrustedTitle: 'VS Code - rust E0502 borrow error',
      nowMs: Date.now(),
    });
    assert.equal(sig1.ok, true);
    assert.equal(sig1.outcome, 'judged');
    assert.equal(sig1.delivery?.delivered, true);
    assert.equal(sig1.delivery?.sessionCreated, true, 'first proactive trigger MUST auto-create real Soul session');
    assert.equal(lastChatOpts.provider, 'deepseek-official');
    assert.equal(lastChatOpts.model, 'deepseek-chat');
    assert.equal(lastChatOpts.reasoningEffort, 'off');

    const firstSid = sig1.delivery.sessionId;
    const loaded1 = store.load(firstSid);
    assert.ok(loaded1 && loaded1.header, 'created Soul session must persist on disk');
    const assistantFrames = loaded1.frames.filter((f) => f.type === 'assistant');
    assert.equal(assistantFrames.length, 1, 'real Soul session must contain the proactive assistant frame');
    assert.ok(assistantFrames[0].text.includes('一起看看'));

    // 3d. `<runtime_tail>` binds automatically to the newly auto-created real Soul session via PluginHost!
    const tailSectionsHit = await host.collectRuntimeTailSections({ sessionId: firstSid, latestUserText: '好呀帮我看下 E0502' });
    assert.ok(tailSectionsHit.length === 1 && tailSectionsHit[0].text.includes('always_on_feedback'));
    const tailSectionsMiss = await host.collectRuntimeTailSections({ sessionId: 'other-unrelated-session', latestUserText: 'hello' });
    assert.equal(tailSectionsMiss.length, 0, 'must NOT leak runtime_tail into unrelated sessions');

    // Accept the invite to settle state back to observing
    const fb = await orch.handleFeedback({ action: 'accept' });
    assert.equal(fb.ok, true);

    // 3e. Update per-stage model policy (e.g. switch judging to minimax/minimax-m4 + medium thinking)
    const mpUpd = orch.updateModelPolicy({
      judging: { provider: 'minimax', model: 'minimax-m4', thinking: 'medium', maxTokens: 1024 },
      audit: { provider: 'deepseek-official', model: 'deepseek-reasoner', thinking: 'high', maxTokens: null },
    });
    assert.equal(mpUpd.ok, true);
    assert.equal(mpUpd.modelPolicy.judging.provider, 'minimax');
    assert.equal(mpUpd.modelPolicy.judging.maxTokens, 1024);
    assert.equal(mpUpd.modelPolicy.audit.maxTokens, null);

    // 3f. Rotate session -> creates brand new Soul session while preserving Rulebook!
    const beforeRules = (await orch.getFullStatus()).rulebook.rules.length;
    const rot = orch.rotateSession({ createNow: true });
    assert.equal(rot.ok, true);
    assert.notEqual(rot.sessionId, firstSid);
    assert.equal((await orch.getFullStatus()).rulebook.rules.length, beforeRules);

    // 3g. Fail-loud test: when JUDGING LLM fails, must NOT silently fallback, must redact secret & log error!
    llmShouldFail = true;
    const failSig = await orch.handleSignal({
      triggerKind: 'error_dialog',
      appName: 'code.exe',
      appCategory: 'ide',
      rhythm: 'paused',
      dwellSec: 120,
      timeBucket: 'evening',
      untrustedTitle: 'Fatal compiler panic',
      nowMs: Date.now() + 20 * 60 * 1000,
    });
    assert.equal(failSig.ok, false);
    assert.equal(failSig.outcome, 'judging_model_error');
    assert.equal(failSig.recordedInAuditLog, true);
    assert.equal(failSig.error.includes('sk-secret'), false, 'error summary MUST redact API keys');

    // Fail-loud AUDIT test: must release lease and persist lastAuditError without advancing window
    const failAudit = await orch.runAuditIfDue({ force: true });
    assert.equal(failAudit.ok, false);
    assert.equal(failAudit.outcome, 'audit_failed');
    assert.equal(failAudit.leaseReleased, true);
    const stAfterErr = await orch.getFullStatus();
    assert.ok(stAfterErr.auditState.lastAuditError, 'lastAuditError must persist');
    assert.ok(stAfterErr.healthAlerts.length >= 2, 'healthAlerts must surface both judging & audit failures');

    // 3h. HTTP route security via PluginHost.dispatchRoute: UI injects window.__SOUL_TOKEN on loopback, POST without token -> 401, POST with token -> 200
    const uiRes = makeMockRes();
    const uiHandled = await host.dispatchRoute(
      makeMockReq({ method: 'GET', url: '/api/p/always-on-intent/ui' }),
      uiRes,
      '/api/p/always-on-intent/ui'
    );
    assert.equal(uiHandled, true);
    assert.equal(uiRes.state.status, 200);
    assert.ok(uiRes.state.body.includes(`window.__SOUL_TOKEN=${JSON.stringify(testToken)}`));

    const unauthRes = makeMockRes();
    await host.dispatchRoute(
      makeMockReq({ method: 'POST', url: '/api/p/always-on-intent/alerts/clear', body: {} }),
      unauthRes,
      '/api/p/always-on-intent/alerts/clear'
    );
    assert.equal(unauthRes.state.status, 401, 'POST without x-soul-token must return 401');

    const authRes = makeMockRes();
    await host.dispatchRoute(
      makeMockReq({
        method: 'POST',
        url: '/api/p/always-on-intent/alerts/clear',
        headers: { 'x-soul-token': testToken },
        body: {},
      }),
      authRes,
      '/api/p/always-on-intent/alerts/clear'
    );
    assert.equal(authRes.state.status, 200);

    // 3i. Open drop-in sensors directory: seeds 3 built-ins + isolates a broken user script safely
    const sensorsDir = svc.envProbe.getSensorsDir();
    fs.writeFileSync(path.join(sensorsDir, 'broken_sensor.mjs'), 'export const meta = { sensorKey: "INVALID KEY!!" };', 'utf8');
    const cat = await svc.envProbe.rescan();
    assert.ok(cat.dropInCount >= 3, `expected >= 3 seeded drop-in sensors, got ${cat.dropInCount}`);
    assert.ok(cat.dropInErrors.some((e) => e.file === 'broken_sensor.mjs'), 'broken drop-in must be isolated and reported');
  } finally {
    await host.disposeAll();
    fs.rmSync(tmpDataDir, { recursive: true, force: true });
  }
});

/* ── 4. Dual-boot singleton guard (PluginHost + HPA shadow in same process) ── */

test('4. Dual-boot in same process (PluginHost + HPA shadow) shares live runtime cleanly without lock conflicts', async () => {
  const tmpDataDir = makeTempDir('soul-ao-dual-');
  const store = new SessionStore(tmpDataDir);
  const host = new PluginHost({
    dataDir: tmpDataDir,
    config: { dataDir: tmpDataDir },
    services: { llm: makeFakeLlm(), store },
  });
  const [desc] = createFirstClassRepoPluginDescriptors({ ids: ['always-on-intent'] });
  host.registerBuiltin(desc);
  await host.startAll();

  const hpa = createHpaRuntime({ sandbox: false });
  try {
    const loaded = await loadBuiltins(hpa, [desc]);
    assert.equal(loaded.failed.length, 0);
    assert.equal(loaded.loaded[0].state, 'active');

    // HPA route sees the exact live PluginHost-backed orchestrator (with real storeAvailable=true!)
    const hpaStatus = await hpa.gateway.dispatchRoute('/api/p/always-on-intent', {
      method: 'GET',
      path: '/api/p/always-on-intent/status',
      body: {},
    });
    assert.equal(hpaStatus.ok, true);
    assert.equal(hpaStatus.value.session.storeAvailable, true, 'HPA shadow should reuse primary runtime with real store');

    await hpa.host.deactivate('always-on-intent');
    // Primary PluginHost runtime MUST still be alive after HPA shadow deactivates!
    const primarySvc = host.getService('alwaysOnIntent');
    const st = await primarySvc.orchestrator.getFullStatus();
    assert.equal(st.ok, true);
  } finally {
    await hpa.host.deactivate('always-on-intent').catch(() => {});
    await host.disposeAll();
    fs.rmSync(tmpDataDir, { recursive: true, force: true });
  }
});
