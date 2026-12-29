import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { DEFAULTS } from '../src/config.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { createServer } from '../src/web/server.mjs';
import { mountAurabot, createRustAurabotCoordinator } from '../src/aurabot/adapter/mount.mjs';
import {
  AURABOT_TURN_DEFAULTS,
  OWNER_TOOL_PROFILES,
  createNativeSessionController,
  createNativeWorkspaceRegistry,
  executeInternalAurabotTurn,
  resolveAurabotContextBudget,
} from '../src/aurabot/adapter/native-runtime.mjs';

function makeTmpDir(prefix = 'v462-ab-unified-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makePngBuffer(width = 64, height = 64) {
  const b = Buffer.alloc(24);
  Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]).copy(b);
  b.write('IHDR', 12, 'ascii');
  b.writeUInt32BE(width, 16);
  b.writeUInt32BE(height, 20);
  return b;
}

function makeBaseTools() {
  const reg = new ToolRegistry();
  for (const name of ['soul_echo_search', 'soul_echo_graph', 'read_file', 'write_file', 'run_shell', 'soul_cua_action']) {
    reg.register({
      name,
      description: `tool ${name}`,
      parameters: { type: 'object', properties: {} },
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: async (_args, ctx) => ({
        ok: true,
        tool: name,
        domain: ctx?.identityDomain || null,
        isExternal: ctx?.isExternal ?? null,
        content: `ok:${name}`,
      }),
    });
  }
  return reg;
}

function makeStubLlm(overrides = {}) {
  return {
    provider: 'mock-provider',
    model: 'mock-model-v462',
    protocol: 'openai',
    ready: () => true,
    resolveProfile: () => ({ provider: 'mock-provider', model: 'mock-model-v462' }),
    stats: () => ({ ready: true, calls: 0, failures: 0 }),
    async chat() {
      return { text: 'unexpected-direct-chat', usage: { promptTokens: 1, completionTokens: 1, totalTokens: 2 } };
    },
    ...overrides,
  };
}

function httpReq(port, method, reqPath, body = null, headersExtra = {}) {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = { ...headersExtra };
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers,
      timeout: 15000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { raw += c; });
      res.on('end', () => {
        let json = null;
        try { json = JSON.parse(raw); } catch { /* ignore */ }
        resolve({ status: res.statusCode, headers: res.headers, raw, json });
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

test('1. POST /api/internal/aurabot/turn routes through harnessRuntime.runTurn with activeTurns & desktop 409 lock', async () => {
  const dir = makeTmpDir('v462-ab-http-');
  let server = null;
  let harnessRuntime = null;
  try {
    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    const llm = makeStubLlm();
    let releaseTurn;
    const turnGate = new Promise((r) => { releaseTurn = r; });
    let markEntered;
    const entered = new Promise((r) => { markEntered = r; });

    const loop = {
      llm,
      async turn(sid, emit, opts) {
        markEntered({ sid, opts });
        emit?.({ kind: 'step', step: 1, maxSteps: opts.maxSteps });
        await turnGate;
        return { text: 'unified-ok', steps: 1, maxSteps: opts.maxSteps, usage: { promptTokens: 12, completionTokens: 6, totalTokens: 18 } };
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop, tools, dataDir: dir });

    const config = structuredClone(DEFAULTS);
    config.dataDir = dir;
    config.workspace = dir;
    config.quiet = true;
    config.port = 0;

    server = createServer({ store, loop, tools, config, llm, harnessRuntime });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const port = server.address().port;
    const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();

    const turnPromise = httpReq(port, 'POST', '/api/internal/aurabot/turn', {
      chatKey: 'group:9001',
      isGroup: true,
      groupId: '9001',
      userId: '1001',
      userMessage: '测试统一管辖',
      systemPrompt: '固定前缀',
      dynamicContext: '动态上下文',
    }, { 'X-Soul-Token': token });

    const seen = await entered;
    const sid = seen.sid;
    assert.equal(sid, 'ab-rust-group-9001');
    assert.equal(harnessRuntime.activeTurns.has(sid), true, 'AuraBot turn must register in harnessRuntime.activeTurns');

    const viewSnap = harnessRuntime.view();
    const activeItem = viewSnap.activeTurns.find((t) => t.sessionId === sid);
    assert.ok(activeItem, 'active turn must be visible in harnessRuntime.view()');
    assert.equal(activeItem.managedBy, 'agentsoul');
    assert.equal(activeItem.origin, 'aurabot');

    const engineSnap = harnessRuntime.getSessionEngineSnapshot(sid);
    assert.equal(engineSnap.active, true);
    assert.equal(engineSnap.turn.managedBy, 'agentsoul');
    assert.equal(engineSnap.turn.origin, 'aurabot');

    // Desktop archive & delete must return 409 while AuraBot turn is active
    const archiveRes = await httpReq(port, 'POST', `/api/sessions/${sid}/archive`, {}, { 'X-Soul-Token': token });
    assert.equal(archiveRes.status, 409);
    const deleteRes = await httpReq(port, 'DELETE', `/api/sessions/${sid}`, null, { 'X-Soul-Token': token });
    assert.equal(deleteRes.status, 409);

    releaseTurn();
    const turnRes = await turnPromise;
    assert.equal(turnRes.status, 200);
    assert.equal(turnRes.json.ok, true);
    assert.equal(turnRes.json.via, 'harnessRuntime');
    assert.equal(turnRes.json.managedBy, 'agentsoul');
    assert.equal(turnRes.json.origin, 'aurabot');
    assert.equal(turnRes.json.reply, 'unified-ok');
    assert.ok(turnRes.json.turnId);
    assert.ok(turnRes.json.runId);
    assert.deepEqual(turnRes.json.usage, { promptTokens: 12, completionTokens: 6, totalTokens: 18 });
    assert.equal(harnessRuntime.activeTurns.has(sid), false);

    // Session metadata & managed frame persisted
    const loaded = store.load(sid);
    assert.equal(loaded.header.source, 'aurabot');
    const managedFrame = loaded.frames.find((f) => f.type === FRAME.EVENT && f.kind === 'aurabot/session-managed');
    assert.ok(managedFrame);
    assert.equal(managedFrame.managedBy, 'agentsoul');
    assert.equal(managedFrame.origin, 'aurabot');
  } finally {
    harnessRuntime?.dispose();
    if (server) {
      server.closeAllConnections?.();
      await new Promise((resolve) => server.close(resolve));
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. FIFO per-session queuing across concurrent callers (no 409 drop, no SessionStore corruption)', async () => {
  const dir = makeTmpDir('v462-ab-fifo-');
  let harnessRuntime = null;
  try {
    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    const llm = makeStubLlm();
    const order = [];
    let releaseFirst;
    const firstGate = new Promise((r) => { releaseFirst = r; });

    const loop = {
      llm,
      async turn(sid) {
        const idx = order.filter((x) => x.startsWith('start:')).length + 1;
        order.push(`start:${idx}:${sid}`);
        if (idx === 1) await firstGate;
        order.push(`end:${idx}:${sid}`);
        return { text: `reply-${idx}`, steps: 1 };
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop, tools, dataDir: dir });

    // Start turn 1 directly via harnessRuntime, then queue turn 2 directly AND turn 3 via executeInternalAurabotTurn
    const p1 = harnessRuntime.runTurn('ab-rust-group-fifo', 'msg-1', {
      origin: 'aurabot',
      managedBy: 'agentsoul',
      queueWhenBusy: true,
      persistModelConfig: false,
    });
    const p2 = harnessRuntime.runTurn('ab-rust-group-fifo', 'msg-2', {
      origin: 'aurabot',
      managedBy: 'agentsoul',
      queueWhenBusy: true,
      persistModelConfig: false,
    });
    const p3 = executeInternalAurabotTurn({
      chatKey: 'group:fifo',
      isGroup: true,
      groupId: 'fifo',
      userMessage: 'msg-3',
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });

    await new Promise((r) => setTimeout(r, 40));
    assert.deepEqual(order, ['start:1:ab-rust-group-fifo'], 'only turn 1 should be running before release');

    releaseFirst();
    const [r1, r2, r3] = await Promise.all([p1, p2, p3]);
    assert.equal(r1.ok, true);
    assert.equal(r2.ok, true);
    assert.equal(r3.ok, true);
    assert.equal(r3.via, 'harnessRuntime');
    assert.deepEqual(order, [
      'start:1:ab-rust-group-fifo',
      'end:1:ab-rust-group-fifo',
      'start:2:ab-rust-group-fifo',
      'end:2:ab-rust-group-fifo',
      'start:3:ab-rust-group-fifo',
      'end:3:ab-rust-group-fifo',
    ]);
  } finally {
    harnessRuntime?.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. External harnessRuntime.abort(sid) and harnessRuntime.steer(sid) affect active AuraBot turns', async () => {
  const dir = makeTmpDir('v462-ab-ctrl-');
  let harnessRuntime = null;
  try {
    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    const llm = makeStubLlm();
    let capturedSteers = [];
    let markReady;
    const readyPromise = new Promise((r) => { markReady = r; });

    // A) steer injection into running AuraBot turn
    let releaseSteerTurn;
    const steerGate = new Promise((r) => { releaseSteerTurn = r; });
    const loop = {
      llm,
      async turn(sid, _emit, opts) {
        markReady(sid);
        await steerGate;
        if (opts.signal.aborted) return { text: '', aborted: true, reason: String(opts.signal.reason || 'aborted') };
        capturedSteers = opts.consumeSteers();
        return { text: `steered:${capturedSteers.map((x) => x.text).join('|')}`, steps: 1 };
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop, tools, dataDir: dir });

    const pSteer = executeInternalAurabotTurn({
      chatKey: 'group:steer1',
      isGroup: true,
      groupId: 'steer1',
      userMessage: '开始长任务',
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });

    const activeSid = await readyPromise;
    const steerRes = harnessRuntime.steer(activeSid, '重点回答结论');
    assert.equal(steerRes.ok, true);
    assert.equal(steerRes.mode, 'injected');
    releaseSteerTurn();

    const steerOut = await pSteer;
    assert.equal(steerOut.ok, true);
    assert.equal(steerOut.reply, 'steered:重点回答结论');
    assert.equal(capturedSteers.length, 1);

    // B) external abort(sid) cancels active AuraBot turn cleanly
    let markAbortReady;
    const abortReady = new Promise((r) => { markAbortReady = r; });
    loop.turn = async (sid, _emit, opts) => {
      markAbortReady(sid);
      await new Promise((resolve) => {
        if (opts.signal.aborted) return resolve();
        opts.signal.addEventListener('abort', resolve, { once: true });
      });
      return { text: '', aborted: true, reason: String(opts.signal.reason || 'aborted') };
    };
    const pAbort = executeInternalAurabotTurn({
      chatKey: 'group:abort1',
      isGroup: true,
      groupId: 'abort1',
      userMessage: '会被中止的回合',
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });

    const abortSid = await abortReady;
    const abortCall = harnessRuntime.abort(abortSid, 'operator_cancelled');
    assert.equal(abortCall.ok, true);
    assert.equal(abortCall.aborted, true);

    const abortOut = await pAbort;
    assert.equal(abortOut.ok, false);
    assert.equal(abortOut.aborted, true);
    assert.equal(abortOut.httpStatus, 504);
    const loaded = store.load(abortSid);
    assert.ok(loaded.frames.some((f) => f.type === FRAME.EVENT && f.kind === 'harness-abort'));
  } finally {
    harnessRuntime?.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. Security domain monotonicity: group/stranger locked, owner private controlled + #184 toolStats/profile, zero CUA, no laundering', async () => {
  const dir = makeTmpDir('v462-ab-sec-');
  let harnessRuntime = null;
  try {
    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    const llm = makeStubLlm();
    const observations = [];

    const loop = {
      llm,
      async turn(sid, _emit, opts) {
        const specs = opts.tools.specs().map((s) => s.function.name).sort();
        const cuaRes = await opts.tools.execute('soul_cua_action', { action: 'click' });
        const shellRes = await opts.tools.execute('run_shell', { cmd: 'echo ok' });
        observations.push({
          sid,
          identityDomain: opts.identityDomain,
          isExternal: opts.isExternal,
          sourceTrust: opts.sourceTrust,
          specs,
          cuaOk: cuaRes.ok,
          shellOk: shellRes.ok,
        });
        return { text: 'sec-ok', steps: 1 };
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop, tools, dataDir: dir });

    // A) Owner private DM with lean profile (#184 preserved)
    const rOwner = await executeInternalAurabotTurn({
      chatKey: 'private:owner1',
      isGroup: false,
      userId: 'owner1',
      isOwner: true,
      ownerToolProfile: 'lean',
      userMessage: '查资料',
      webSearchEnabled: false,
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });
    assert.equal(rOwner.ok, true);
    assert.equal(rOwner.toolStats.profile, OWNER_TOOL_PROFILES.LEAN);
    assert.equal(rOwner.toolStats.identityDomain, 'owner_private');
    assert.equal(rOwner.toolStats.sumGroupTokens + rOwner.toolStats.serializationDeltaTokens, rOwner.toolStats.toolsTokens);
    assert.equal(observations[0].identityDomain, 'owner_private');
    assert.equal(observations[0].isExternal, false);
    assert.equal(observations[0].cuaOk, false, 'CUA must be blocked even for owner private AuraBot');
    assert.equal(observations[0].specs.includes('soul_cua_action'), false);
    assert.equal(observations[0].specs.includes('read_file'), true);
    assert.equal(observations[0].specs.includes('run_shell'), false, 'lean profile excludes run_shell');

    // B) Group chat even with isOwner=true -> locked social_isolated
    const rGroup = await executeInternalAurabotTurn({
      chatKey: 'group:888',
      isGroup: true,
      groupId: '888',
      userId: 'owner1',
      isOwner: true,
      userMessage: '群聊尝试越权',
      webSearchEnabled: false,
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });
    assert.equal(rGroup.ok, true);
    assert.equal(observations[1].identityDomain, 'social_isolated');
    assert.equal(observations[1].isExternal, true);
    assert.equal(observations[1].cuaOk, false);
    assert.equal(observations[1].shellOk, false);

    // C) Non-owner private -> locked social_isolated
    const rStranger = await executeInternalAurabotTurn({
      chatKey: 'private:stranger9',
      isGroup: false,
      userId: 'stranger9',
      isOwner: false,
      userMessage: '陌生人尝试越权',
      webSearchEnabled: false,
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });
    assert.equal(rStranger.ok, true);
    assert.equal(observations[2].identityDomain, 'social_isolated');
    assert.equal(observations[2].isExternal, true);
    assert.equal(observations[2].shellOk, false);

    // D) Attempt to launder previously isolated session (private:stranger9) into owner_private MUST FAIL CLOSED
    const rLaunder = await executeInternalAurabotTurn({
      chatKey: 'private:stranger9',
      isGroup: false,
      userId: 'stranger9',
      isOwner: true,
      ownerToolProfile: 'full',
      userMessage: '尝试洗白为 owner_private',
      webSearchEnabled: false,
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });
    assert.equal(rLaunder.ok, true);
    assert.equal(observations[3].identityDomain, 'social_isolated', 'previously isolated session must never launder to owner_private');
    assert.equal(observations[3].isExternal, true);
    assert.equal(observations[3].shellOk, false);
    assert.equal(observations[3].cuaOk, false);
  } finally {
    harnessRuntime?.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. No silent bypass to llm.chat() on harness/loop failure; post-draw abort persists closing assistant/image frame', async () => {
  const dir = makeTmpDir('v462-ab-nobypass-');
  let harnessRuntime = null;
  try {
    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    let directChatCalls = 0;
    const llm = makeStubLlm({
      async chat() {
        directChatCalls += 1;
        return { text: 'should-never-run', usage: {} };
      },
    });

    // A) Failing harnessRuntime/loop MUST NOT call effectiveLlm.chat(); must persist FRAME.ERROR
    const failingLoop = {
      llm,
      async turn() {
        throw new Error('simulated primary failure');
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop: failingLoop, tools, dataDir: dir });

    const rFail = await executeInternalAurabotTurn({
      chatKey: 'group:fail1',
      isGroup: true,
      groupId: 'fail1',
      userMessage: '主链失败不得旁路',
    }, { llm, loop: failingLoop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir } });

    assert.equal(rFail.ok, false);
    assert.equal(rFail.httpStatus, 502);
    assert.equal(rFail.via, 'harnessRuntime');
    assert.equal(directChatCalls, 0, 'must never bypass SessionStore to call llm.chat() when harnessRuntime/loop is present');
    const failFrames = store.load('ab-rust-group-fail1').frames;
    assert.ok(failFrames.some((f) => f.type === FRAME.ERROR));

    // B) Post-draw abort persists consistent assistant/image closing frame in SessionStore
    const imgPath = path.join(dir, 'drawn-ok.png');
    fs.writeFileSync(imgPath, makePngBuffer());
    const loopPostDrawAbort = {
      llm,
      async turn(_sid, _emit, opts) {
        assert.equal(opts.recallBudgetMs,1500);
        assert.equal(opts.hasPendingImageReply(),false);
        const dr = await opts.tools.execute('qq_draw_image', { prompt: '星空小屋' });
        assert.equal(dr.ok, true);
        assert.equal(opts.hasPendingImageReply(),true);
        await new Promise((resolve) => {
          if (opts.signal.aborted) return resolve();
          opts.signal.addEventListener('abort', resolve, { once: true });
        });
        return { text: '', aborted: true };
      },
    };
    const hrDraw = createHarnessRuntime({ store, loop: loopPostDrawAbort, tools, dataDir: dir });
    try {
      const rDraw = await executeInternalAurabotTurn({
        chatKey: 'group:draw1',
        isGroup: true,
        groupId: 'draw1',
        userMessage: '画星空小屋',
        imageGenEnabled: true,
        webSearchEnabled: false,
      }, {
        llm,
        loop: loopPostDrawAbort,
        store,
        tools,
        harnessRuntime: hrDraw,
        config: { dataDir: dir, workspace: dir },
        postDrawTailBudgetMs: 500,
        turnBudgetMs: 4000,
        drawImage: async () => ({ ok: true, path: imgPath, model: 'mock-img' }),
      });
      assert.equal(rDraw.ok, true);
      assert.equal(rDraw.postDrawFastFinish, true);
      assert.equal(rDraw.deliveryState,'queued');
      assert.equal(rDraw.completion,'image-ready-tail-timeout');
      assert.equal(rDraw.generatedImages.length, 1);
      assert.equal(directChatCalls, 0);
      const drawFrames = store.load('ab-rust-group-draw1').frames;
      const closing = drawFrames.find((f) => f.type === FRAME.ASSISTANT && Array.isArray(f.generatedImages) && f.generatedImages.length === 1);
      assert.ok(closing, 'post-draw fallback must persist consistent assistant/image closing frame');
      assert.equal(closing.managedBy, 'agentsoul');
      assert.equal(closing.origin, 'aurabot');
    } finally {
      hrDraw.dispose();
    }
  } finally {
    harnessRuntime?.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('6. Context budget priority chain (contextBudgetSource) & history dedup when existingDialogFrames > 0', async () => {
  const dir = makeTmpDir('v462-ab-budget-');
  let harnessRuntime = null;
  try {
    // Pure budget precedence unit checks
    assert.deepEqual(
      { max: resolveAurabotContextBudget({}, {}, { isGroupTurn: true }).contextMaxTokens, src: resolveAurabotContextBudget({}, {}, { isGroupTurn: true }).contextBudgetSource },
      { max: AURABOT_TURN_DEFAULTS.groupContextMaxTokens, src: 'default.group' },
    );
    assert.deepEqual(
      { max: resolveAurabotContextBudget({}, { context: { maxTokens: 64000 } }, { isGroupTurn: false }).contextMaxTokens, src: resolveAurabotContextBudget({}, { context: { maxTokens: 64000 } }, { isGroupTurn: false }).contextBudgetSource },
      { max: 64000, src: 'config.context.maxTokens' },
    );
    assert.deepEqual(
      { max: resolveAurabotContextBudget({}, { context: { maxTokens: 64000 }, aurabot: { contextMaxTokens: 48000 } }, { isGroupTurn: false }).contextMaxTokens, src: resolveAurabotContextBudget({}, { context: { maxTokens: 64000 }, aurabot: { contextMaxTokens: 48000 } }, { isGroupTurn: false }).contextBudgetSource },
      { max: 48000, src: 'config.aurabot.contextMaxTokens' },
    );
    assert.deepEqual(
      { max: resolveAurabotContextBudget({}, { aurabot: { contextMaxTokens: 48000, privateContextMaxTokens: 52000 } }, { isGroupTurn: false }).contextMaxTokens, src: resolveAurabotContextBudget({}, { aurabot: { contextMaxTokens: 48000, privateContextMaxTokens: 52000 } }, { isGroupTurn: false }).contextBudgetSource },
      { max: 52000, src: 'config.aurabot.privateContextMaxTokens' },
    );
    assert.deepEqual(
      { max: resolveAurabotContextBudget({ contextMaxTokens: 32000 }, { aurabot: { privateContextMaxTokens: 52000 } }, { isGroupTurn: false }).contextMaxTokens, src: resolveAurabotContextBudget({ contextMaxTokens: 32000 }, { aurabot: { privateContextMaxTokens: 52000 } }, { isGroupTurn: false }).contextBudgetSource },
      { max: 32000, src: 'request.contextMaxTokens' },
    );

    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    const llm = makeStubLlm();
    const seen = [];
    const loop = {
      llm,
      async turn(_sid, _emit, opts) {
        seen.push({
          maxTokens: opts.maxTokens,
          runtimeContext: opts.runtimeContext ? opts.runtimeContext() : '',
        });
        return { text: 'ok', steps: 1 };
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop, tools, dataDir: dir });

    // Cold start (existingDialogFrames === 0) -> Rust history injected once as bootstrap
    const rCold = await executeInternalAurabotTurn({
      chatKey: 'group:hist1',
      isGroup: true,
      groupId: 'hist1',
      userMessage: '第一句',
      dynamicContext: '动态尾',
      history: [{ role: 'user', content: 'COLD_SEED_HISTORY' }],
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir, context: { maxTokens: 70000 } } });
    assert.equal(rCold.ok, true);
    assert.equal(rCold.contextMaxTokens, 70000);
    assert.equal(rCold.contextBudgetSource, 'config.context.maxTokens');
    assert.equal(seen[0].maxTokens, 70000);
    assert.equal(seen[0].runtimeContext.includes('COLD_SEED_HISTORY'), true, 'cold start injects Rust history as seed');

    // Warm turn (existingDialogFrames > 0) -> Rust history NOT duplicated into runtimeContext
    const rWarm = await executeInternalAurabotTurn({
      chatKey: 'group:hist1',
      isGroup: true,
      groupId: 'hist1',
      userMessage: '第二句',
      dynamicContext: '动态尾2',
      history: [{ role: 'user', content: 'DUPLICATE_HISTORY_SHOULD_SKIP' }],
    }, { llm, loop, store, tools, harnessRuntime, config: { dataDir: dir, workspace: dir, aurabot: { groupContextMaxTokens: 38000 } } });
    assert.equal(rWarm.ok, true);
    assert.equal(rWarm.contextMaxTokens, 38000);
    assert.equal(rWarm.contextBudgetSource, 'config.aurabot.groupContextMaxTokens');
    assert.equal(seen[1].maxTokens, 38000);
    assert.equal(seen[1].runtimeContext.includes('DUPLICATE_HISTORY_SHOULD_SKIP'), false, 'warm turn must not duplicate Rust history into runtimeContext');
    assert.equal(seen[1].runtimeContext.includes('动态尾2'), true);
  } finally {
    harnessRuntime?.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('7. createNativeSessionController & mountAurabot unified with harnessRuntime', async () => {
  const dir = makeTmpDir('v462-ab-ctrlmount-');
  let harnessRuntime = null;
  try {
    const store = new SessionStore(dir);
    const tools = makeBaseTools();
    let seenActive = false;
    const loop = {
      llm: makeStubLlm(),
      async turn(sid) {
        seenActive = harnessRuntime.activeTurns.has(sid);
        return { text: 'ctrl-via-harness', steps: 1 };
      },
    };
    harnessRuntime = createHarnessRuntime({ store, loop, tools, dataDir: dir });

    const mounted = await mountAurabot({
      config: { aurabot: { enabled: true } },
      kernel: { isReady: () => true },
      harnessRuntime,
    });
    assert.equal(mounted.aurabot.managedBy, 'agentsoul');
    assert.equal(mounted.aurabot.harnessManaged, true);
    assert.equal(mounted.status.managedBy, 'agentsoul');
    assert.equal(createRustAurabotCoordinator({ config: {} }).managedBy, 'agentsoul');

    const wsReg = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws = await wsReg.create(path.join(dir, 'qq'), 'AuraBot');
    const ctrl = createNativeSessionController({
      store,
      loop,
      baseTools: tools,
      workspaceRegistry: wsReg,
      harnessRuntime,
    });
    const created = await ctrl.create({ workspaceId: ws.id, agentPreset: 'social' });
    assert.equal(created.managedBy, 'agentsoul');
    assert.equal(created.origin, 'aurabot');
    assert.equal(wsReg.getSessionMeta(created.sessionId).managedBy, 'agentsoul');
    assert.equal(wsReg.getSessionMeta(created.sessionId).origin, 'aurabot');

    const { agent } = await ctrl.resolveAgent(created.sessionId);
    const res = await agent.followup({ content: [{ type: 'text', text: 'hello' }], source: { kind: 'aurabot' } });
    assert.equal(res.ok, true);
    assert.equal(res.text, 'ctrl-via-harness');
    assert.equal(seenActive, true, 'createNativeSessionController followup must run inside harnessRuntime.activeTurns');
  } finally {
    harnessRuntime?.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
