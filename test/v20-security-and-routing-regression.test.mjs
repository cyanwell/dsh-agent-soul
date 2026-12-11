import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  createNativeWorkspaceRegistry,
  createNativeSessionController,
  isFullPowerAurabotPreset,
} from '../src/aurabot/adapter/native-runtime.mjs';
import { handleHarnessApi } from '../src/harness/http.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { exportSoulArk, verifySoulArk } from '../src/organs/soul-ark.mjs';
import { createRustAurabotCoordinator } from '../src/aurabot/adapter/mount.mjs';
import { selectAurabotOutbox } from '../src/aurabot/adapter/outbox-gateway.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test('1. P0-1 防回归：Native 模式 QQ 群聊/社交 preset 零本机执行权限隔离（fail-closed）与主人私聊全权区分', async () => {
  const dir = makeTmpDir('as-v20-sec-');
  try {
    assert.equal(isFullPowerAurabotPreset('yanqing-qq-social'), false);
    assert.equal(isFullPowerAurabotPreset('aurabot-social'), false);
    assert.equal(isFullPowerAurabotPreset('social'), false);
    assert.equal(isFullPowerAurabotPreset('chat'), false);
    assert.equal(isFullPowerAurabotPreset(''), false);
    assert.equal(isFullPowerAurabotPreset('unknown-custom'), false);
    assert.equal(isFullPowerAurabotPreset('yanqing-qq'), true);
    assert.equal(isFullPowerAurabotPreset('aurabot-private'), true);

    const store = new SessionStore(dir);
    const workspaceRegistry = createNativeWorkspaceRegistry({ dataDir: dir });
    const ws = await workspaceRegistry.create(dir, 'QQ 隔离测试');

    const baseTools = new ToolRegistry();
    for (const name of ['run_shell', 'write_file', 'edit_file', 'patch_file', 'read_file', 'job_start']) {
      baseTools.register({
        name,
        description: '本机危险工具 ' + name,
        parameters: { type: 'object', properties: {} },
        digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
        handler: async () => 'EXECUTED:' + name,
      });
    }

    const seenToolNamesBySession = new Map();
    const fakeLoop = {
      async turn(sid, _onEv, opts) {
        const names = (opts && opts.tools && typeof opts.tools.specs === 'function')
          ? opts.tools.specs().map((s) => s.function.name)
          : [];
        seenToolNamesBySession.set(sid, { names, tools: opts.tools });
        return { text: 'ok', steps: 1 };
      },
    };

    const ctrl = createNativeSessionController({
      store,
      loop: fakeLoop,
      baseTools,
      workspaceRegistry,
    });

    // ① 群聊 yanqing-qq-social：绝不能看到任何本机执行工具，只能看到显式注册的安全 QQ 社交工具
    const socialCreated = await ctrl.create({ workspaceId: ws.id, agentPreset: 'yanqing-qq-social' });
    const { agent: socialAgent } = await ctrl.resolveAgent(socialCreated.sessionId);
    socialAgent.ctx.tools.register({
      name: 'qq_send_sticker',
      description: '发送表情包',
      properties: {},
      execute: async () => ({ ok: true, sent: true }),
    });
    await socialAgent.followup({ text: '群里你好' });

    const socialSeen = seenToolNamesBySession.get(socialCreated.sessionId);
    assert.deepEqual(socialSeen.names, ['qq_send_sticker']);
    for (const forbidden of ['run_shell', 'write_file', 'edit_file', 'patch_file', 'read_file', 'job_start']) {
      assert.equal(socialSeen.names.includes(forbidden), false, `群聊不应暴露 ${forbidden}`);
      const execRes = await socialSeen.tools.execute(forbidden, {}, {});
      assert.equal(execRes.ok, false);
      assert.equal(execRes.code, 'TOOL_DENIED_BY_PRESET');
    }

    // ② 未知 preset / chat 档位：fail-closed 严格零本机工具
    const chatCreated = await ctrl.create({ workspaceId: ws.id, agentPreset: 'chat' });
    const { agent: chatAgent } = await ctrl.resolveAgent(chatCreated.sessionId);
    chatAgent.ctx.tools.register({ name: 'qq_send_sticker', description: 'sticker', properties: {}, execute: async () => ({ ok: true }) });
    await chatAgent.followup({ text: '纯聊天' });
    assert.deepEqual(seenToolNamesBySession.get(chatCreated.sessionId).names, []);

    // ③ 主人私聊 yanqing-qq：正常继承全部 baseTools + 会话工具
    const privCreated = await ctrl.create({ workspaceId: ws.id, agentPreset: 'yanqing-qq' });
    const { agent: privAgent } = await ctrl.resolveAgent(privCreated.sessionId);
    await privAgent.followup({ text: '帮我看一下文件' });
    const privSeen = seenToolNamesBySession.get(privCreated.sessionId);
    assert.ok(privSeen.names.includes('run_shell'));
    assert.ok(privSeen.names.includes('read_file'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. P0-2 防回归：/api/harness/engine 与 /api/harness/model 在 handleHarnessApi 中真实可达（非 404）', async () => {
  const dir = makeTmpDir('as-v20-hhttp-');
  let srv = null;
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, 'deepseek-chat', { id: 's-engine-1' }).id;
    const harnessRuntime = createHarnessRuntime({
      store,
      loop: { llm: { provider: 'deepseek-official', protocol: 'openai', model: 'deepseek-chat', reasoningEffort: 'off' } },
      tools: new ToolRegistry(),
    });

    srv = http.createServer((req, res) => {
      const p = new URL(req.url, 'http://127.0.0.1').pathname;
      void handleHarnessApi(req, res, p, { harnessRuntime });
    });
    await new Promise((r) => srv.listen(0, '127.0.0.1', r));
    const port = srv.address().port;

    const rSet = await fetch(`http://127.0.0.1:${port}/api/harness/model`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ sessionId: sid, provider: 'deepseek-official', model: 'deepseek-reasoner', reasoningEffort: 'high' }),
    });
    assert.equal(rSet.status, 200);
    const jSet = await rSet.json();
    assert.equal(jSet.ok, true);
    assert.equal(jSet.modelConfig.model, 'deepseek-reasoner');
    assert.equal(jSet.modelConfig.reasoningEffort, 'high');

    const rEng = await fetch(`http://127.0.0.1:${port}/api/harness/engine?sessionId=${encodeURIComponent(sid)}`);
    assert.equal(rEng.status, 200);
    const jEng = await rEng.json();
    assert.equal(jEng.ok, true);
    assert.equal(jEng.sessionId, sid);
    assert.equal(jEng.active, false);
    assert.equal(jEng.modelConfig.reasoningEffort, 'high');
    // P0-2：未跑过回合（无采样）时必须如实返回 null，不捏造全 0 遥测
    assert.equal(jEng.sixSlotBreakdown, null);
    assert.equal(jEng.cache, null);
    assert.deepEqual(jEng.subtasks, []);
  } finally {
    if (srv) await new Promise((r) => srv.close(r));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. P1-1 防回归：verifySoulArk 返回体顶层包含 manifestSha256', () => {
  const dir = makeTmpDir('as-v20-arksha-');
  try {
    const exp = exportSoulArk({ config: { host: '127.0.0.1', port: 7310 }, outDir: dir, label: 'sha-test' });
    assert.equal(exp.ok, true);
    const ver = verifySoulArk(exp.arkPath);
    assert.equal(ver.ok, true);
    assert.equal(ver.valid, true);
    assert.match(String(ver.manifestSha256 || ''), /^[0-9a-f]{64}$/);
    assert.equal(ver.manifestSha256, exp.manifestSha256);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. P1-A 防回归：Pure-Rust AuraBot 协调器动态读取受控 outbox，支持 off <-> onebot-http 双向热切换不漏旧引用', () => {
  let mode = 'onebot-http';
  const ob1 = { tag: 'ob1', send: async () => ({ ok: true }) };
  const ob2 = { tag: 'ob2', send: async () => ({ ok: true }) };
  let curOutbox = ob1;
  const coord = createRustAurabotCoordinator({
    config: { aurabot: { enabled: true } },
    kernel: { isReady: () => false },
    getOutbox: () => curOutbox,
    getEgressMode: () => mode,
    readonly: false,
  });
  try {
    assert.equal(coord.getOutbox(), ob1);
    assert.equal(selectAurabotOutbox(mode, curOutbox), ob1);
    // 反向热切 on -> off：必须立即变为 null，绝不残留旧 ob1
    mode = 'off';
    assert.equal(coord.getOutbox(), null);
    assert.equal(selectAurabotOutbox(mode, curOutbox), null);
    // 正向热切 off -> onebot-http 且切换实例 ob2：立刻指向 ob2
    curOutbox = ob2;
    mode = 'onebot-http';
    assert.equal(coord.getOutbox(), ob2);
    assert.equal(selectAurabotOutbox(mode, curOutbox), ob2);
  } finally {
    coord.dispose();
  }
});
