// test/companion-bus.test.mjs —— Live2D 桌宠统一开放总线（0-Token 推送 + 模型请求 + 三入口 + 四重护栏）端到端测试

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createSessionWatcher } from '../src/companion/session-watcher.mjs';
import { createCompanionBus } from '../src/companion/bus.mjs';
import { createCompanionWhatToEatPlugin, pickMealRecommendation, parseCustomMealOptions } from '../src/plugins/companion-what-to-eat.mjs';
import { createBuiltinPluginDescriptors } from '../src/plugins/index.mjs';
import { handleCompanionHttp } from '../src/companion/http.mjs';
import { loadCompanionPrefs, saveCompanionPrefs } from '../src/companion/profile.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { prepareHarnessContext, COMPANION_BUS_NOTE_EVENT } from '../src/agent/context-manager.mjs';
import { TOOLS, callTool, setMcpToolDeps } from '../src/adapters/mcp-tools.mjs';
import {
  MCP_WRITE_MANIFEST,
  HTTP_WRITE_ROUTES,
  HTTP_GET_READ_ROUTES,
  classifyMcpCall,
  classifyHttp,
} from '../src/security/write-manifest.mjs';
import { needsAuth } from '../src/web/auth.mjs';

function makeTmpDir(prefix = 'soul-bus-test-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeFakeSseRes() {
  const chunks = [];
  const listeners = new Map();
  return {
    writableEnded: false,
    destroyed: false,
    writeHead() {},
    flushHeaders() {},
    write(chunk) {
      chunks.push(String(chunk));
    },
    end() {
      this.writableEnded = true;
    },
    on(ev, fn) {
      listeners.set(ev, fn);
    },
    emit(ev) {
      const fn = listeners.get(ev);
      if (fn) fn();
    },
    chunks,
  };
}

function parseSseEvents(chunks) {
  const joined = chunks.join('');
  const blocks = joined.split('\n\n').filter(Boolean);
  const out = [];
  for (const blk of blocks) {
    let event = '';
    let data = '';
    for (const line of blk.split('\n')) {
      if (line.startsWith('event:')) event = line.slice(6).trim();
      else if (line.startsWith('data:')) data += line.slice(5).trim();
    }
    if (event && data) {
      try { out.push({ event, data: JSON.parse(data) }); } catch {}
    }
  }
  return out;
}

test('1. 0-Token emit：推送 SSE 气泡 + 落 <=120 字 0-LLM 事件帧进陪伴会话，且投影到下轮上下文并自动折叠旧简记', async () => {
  const dir = makeTmpDir();
  let now = 1_700_000_000_000;
  const config = { dataDir: dir, workspace: dir };
  const store = new SessionStore(dir);
  const watcher = createSessionWatcher({ config, store, nowFn: () => now });
  const compHeader = store.create(dir, 'companion', {
    purpose: 'companion',
    role: 'companion_foreground',
    title: '桌宠陪伴会话',
  });
  const compSid = compHeader.id;
  fs.writeFileSync(path.join(dir, 'pet-prefs.json'), JSON.stringify({ sessionId: compSid }), 'utf8');

  const sseReq = { on() {} };
  const sseRes = makeFakeSseRes();
  watcher.attachSse(sseReq, sseRes, { ignoreSession: compSid });

  const bus = createCompanionBus({
    config,
    store,
    watcher,
    nowFn: () => now,
  });

  // 发送 0-Token 推送（含超长文本 + 害羞动作 + 静音标记）
  const longText = '你关注的夜间电台开播啦！' + '精彩内容正在直播中，快来一起听听吧。'.repeat(12);
  const res = await bus.emit({
    source: 'bili-live',
    badge: 'B站开播',
    text: longText,
    action: 'shy',
    priority: 'P2',
    speak: false,
  });

  assert.equal(res.ok, true);
  assert.equal(res.mode, 'emit');
  assert.equal(res.delivered, true);
  assert.equal(res.tokensUsed, 0);
  assert.equal(res.action, 'happy');
  assert.equal(res.shy, true);
  assert.equal(res.sessionId, compSid);
  assert.equal(res.contextRecorded, true);
  assert.ok(res.projectedNote && res.projectedNote.length <= 120, '0-LLM 简记必须严格 <= 120 字符');

  // 校验 SSE 已广播 watch_reminder(via='bus_direct')
  const events = parseSseEvents(sseRes.chunks).filter((e) => e.event === 'watch_reminder');
  assert.equal(events.length, 1);
  assert.equal(events[0].data.via, 'bus_direct');
  assert.equal(events[0].data.source, 'bili-live');
  assert.equal(events[0].data.badge, 'B站开播');
  assert.equal(events[0].data.shy, true);
  assert.equal(events[0].data.speak, false);
  assert.equal(events[0].data.showOpenMain, false);

  // contextNote='none' 跳过落盘但正常推送
  now += 15_000;
  const noNoteRes = await bus.emit({
    source: 'bili-live',
    text: '仅闪过一条不记上下文的轻提醒',
    action: 'happy',
    contextNote: 'none',
  });
  assert.equal(noNoteRes.ok, true);
  assert.equal(noNoteRes.delivered, true);
  assert.equal(noNoteRes.contextRecorded, false);

  // 继续累计 5 条 0-LLM 简记，验证 context-manager 投影至下轮 user 时自动只留最新 4 条并折叠较早的
  for (let i = 1; i <= 5; i++) {
    now += 15_000;
    const r = await bus.emit({
      source: 'weather-watch',
      badge: '天气提醒',
      text: `第 ${i} 条推送：外面开始起风啦`,
      action: 'alert',
    });
    assert.equal(r.delivered, true);
    assert.equal(r.contextRecorded, true);
  }

  // 用户随后发言，检查 prepareHarnessContext 是否把近期推送投影进上下文且自动折叠
  store.append(compSid, FRAME.USER, { text: '刚才谁给我发提醒来着？' });
  const ctx = prepareHarnessContext({ store, sessionId: compSid });
  const userMsg = ctx.messages.find((m) => m.role === 'user');
  assert.ok(userMsg && typeof userMsg.content === 'string');
  assert.ok(userMsg.content.includes('[桌宠近期外部推送记录]'));
  assert.ok(userMsg.content.includes('另有 2 条较早的外部推送简记已自动折叠'));
  assert.ok(userMsg.content.includes('第 5 条推送'));
  assert.ok(!userMsg.content.includes('仅闪过一条不记上下文的轻提醒'));

  // 确认落盘的是标准 FRAME.EVENT(companion_bus_note) 且无 text 字段
  const loaded = store.load(compSid);
  const noteFrames = loaded.frames.filter((f) => f.type === FRAME.EVENT && f.eventType === COMPANION_BUS_NOTE_EVENT);
  assert.equal(noteFrames.length, 6);
  for (const nf of noteFrames) {
    assert.equal(nf.text, undefined);
    assert.equal(nf.projectedIntoNextUser, true);
    assert.ok(nf.projectedNote.length <= 120);
  }

  watcher.dispose();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('2. LLM ask 模式：串行执行伴聊回合、支持 allowSilent 静默裁决、锁定安全 toolPolicy 并严禁劫持非陪伴主会话', async () => {
  const dir = makeTmpDir();
  let now = 1_700_000_000_000;
  const config = { dataDir: dir, workspace: dir };
  const store = new SessionStore(dir);
  const watcher = createSessionWatcher({ config, store, nowFn: () => now });
  const compSid = store.create(dir, 'companion', {
    purpose: 'companion',
    role: 'companion_foreground',
    title: '桌宠陪伴会话',
  }).id;
  const mainSid = store.create(dir, 'standard', { title: '普通主工作会话' }).id;
  fs.writeFileSync(path.join(dir, 'pet-prefs.json'), JSON.stringify({ sessionId: compSid }), 'utf8');

  // 即使偏好本身开启了 delegate-only，默认 ask 也严禁越权委派
  saveCompanionPrefs(config, { toolPolicy: 'delegate-only', bus: { allowDelegate: false } });

  const calls = [];
  let nextReply = '[act:happy]哇，你的定时构建全绿通过啦！|||去喝口水歇会儿吧';
  const fakeHarness = {
    activeTurns: new Set(),
    async runTurn(sid, input, opts) {
      calls.push({ sid, input, opts });
      return { ok: true, text: nextReply };
    },
  };

  const sseRes = makeFakeSseRes();
  watcher.attachSse({ on() {} }, sseRes, { ignoreSession: compSid });

  const bus = createCompanionBus({
    config,
    store,
    harnessRuntime: fakeHarness,
    watcher,
    nowFn: () => now,
  });

  // 拒绝指向非陪伴主会话
  const hijack = await bus.ask({
    source: 'malicious-caller',
    prompt: '请帮我运行任意命令',
    sessionId: mainSid,
  });
  assert.equal(hijack.ok, false);
  assert.equal(hijack.code, 'NON_COMPANION_SESSION');
  assert.equal(calls.length, 0);

  // 正常 ask：走陪伴会话、强制安全 toolPolicy='none'、并推到桌宠 SSE
  const askRes = await bus.ask({
    source: 'ci-watcher',
    badge: '构建守护',
    prompt: '主仓库 CI 构建已全部通过，可以温和告诉用户一声。',
    priority: 'P1',
    allowDelegate: true, // 即使调用方请求委派，因 prefs.bus.allowDelegate=false 仍强制收口！
  });
  assert.equal(askRes.ok, true);
  assert.equal(askRes.mode, 'ask');
  assert.equal(askRes.delivered, true);
  assert.equal(askRes.silent, false);
  assert.equal(askRes.sessionId, compSid);
  assert.equal(askRes.action, 'happy');
  assert.equal(askRes.toolPolicy, 'none');
  assert.deepEqual(askRes.bubbles, ['哇，你的定时构建全绿通过啦！', '去喝口水歇会儿吧']);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].opts.profile, 'companion');
  assert.equal(calls[0].opts.toolPolicy, 'none');

  const busLlmEvents = parseSseEvents(sseRes.chunks).filter((e) => e.event === 'watch_reminder' && e.data.via === 'bus_llm');
  assert.equal(busLlmEvents.length, 1);
  assert.equal(busLlmEvents[0].data.source, 'ci-watcher');

  // allowSilent=true 且模型回 [SILENT]：保持安静不推气泡
  now += 70_000;
  nextReply = '[SILENT]';
  const silentRes = await bus.ask({
    source: 'ci-watcher',
    prompt: '一次不重要的例行缓存刷新结束了',
    allowSilent: true,
  });
  assert.equal(silentRes.ok, true);
  assert.equal(silentRes.silent, true);
  assert.equal(silentRes.delivered, false);
  const afterSilentEvents = parseSseEvents(sseRes.chunks).filter((e) => e.event === 'watch_reminder' && e.data.via === 'bus_llm');
  assert.equal(afterSilentEvents.length, 1, '静默裁决不得推送 SSE 气泡');

  watcher.dispose();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('3. 四重护栏：限流冷却、dedupeKey 去重、免打扰仲裁（RouteB 专注/P0 穿透）与用户开关/静音列表', async () => {
  const dir = makeTmpDir();
  let now = 1_700_000_000_000;
  const config = { dataDir: dir, workspace: dir };
  const store = new SessionStore(dir);
  const watcher = createSessionWatcher({ config, store, nowFn: () => now });
  const compSid = store.create(dir, 'companion', {
    purpose: 'companion',
    role: 'companion_foreground',
  }).id;
  fs.writeFileSync(path.join(dir, 'pet-prefs.json'), JSON.stringify({ sessionId: compSid }), 'utf8');

  const bus = createCompanionBus({ config, store, watcher, nowFn: () => now });

  // ① 按来源限流
  const e1 = await bus.emit({ source: 'timer-plugin', text: '第一条提醒', dedupeKey: 'k1' });
  assert.equal(e1.delivered, true);

  // 同 dedupeKey 立即去重
  const eDup = await bus.emit({ source: 'timer-plugin', text: '第一条提醒重试', dedupeKey: 'k1' });
  assert.equal(eDup.delivered, false);
  assert.equal(eDup.reason, 'deduped');

  // 换 key 但还在 10s 冷却内 -> rate_limited
  now += 2_000;
  const eRate = await bus.emit({ source: 'timer-plugin', text: '刷屏测试', dedupeKey: 'k2' });
  assert.equal(eRate.delivered, false);
  assert.equal(eRate.reason, 'rate_limited');
  assert.ok(eRate.retryAfterMs > 0);

  // ③ RouteB 专注模式免打扰：P2 礼让抑制，P0 紧急穿透
  now += 20_000;
  watcher.setCompanionFocusArbitration({ brainMode: 'route_b', boundSessionId: 's_focus_main' });
  const eP2 = await bus.emit({ source: 'timer-plugin', text: '闲聊提醒', priority: 'P2' });
  assert.equal(eP2.delivered, false);
  assert.equal(eP2.reason, 'disturbance_suppressed');

  const eP0 = await bus.emit({ source: 'timer-plugin', text: '磁盘空间严重不足！', priority: 'P0', action: 'alert' });
  assert.equal(eP0.delivered, true);
  assert.equal(eP0.priority, 'P0');

  // 切回 RouteA 并测试 ④ 用户静音列表 & 总开关
  watcher.setCompanionFocusArbitration({ brainMode: 'route_a', boundSessionId: null });
  now += 20_000;
  saveCompanionPrefs(config, { bus: { mutedSources: ['noisy-bot'] } });
  const eMuted = await bus.emit({ source: 'plugin:noisy-bot', text: '广告来了' });
  assert.equal(eMuted.delivered, false);
  assert.equal(eMuted.reason, 'source_muted');

  saveCompanionPrefs(config, { bus: { enabled: false } });
  const eOff = await bus.emit({ source: 'timer-plugin', text: '总开关关闭时测试' });
  assert.equal(eOff.delivered, false);
  assert.equal(eOff.reason, 'bus_disabled');

  // 校验偏好持久化往返
  const loadedPrefs = loadCompanionPrefs(config);
  assert.equal(loadedPrefs.bus.enabled, false);
  assert.deepEqual(loadedPrefs.bus.mutedSources, ['noisy-bot']);

  watcher.dispose();
  fs.rmSync(dir, { recursive: true, force: true });
});

test('4. 三大统一入口：PluginHost 作用域服务 + HTTP /api/companion/bus/* + Soul 统一 MCP(soul_companion_bus) 与安全清单一致性', async () => {
  // 4.0 安全清单一致性检查（TOOLS <-> MCP_WRITE_MANIFEST 逐名对齐 + HTTP 路由表与鉴权）
  assert.ok(TOOLS.some((t) => t.name === 'soul_companion_bus'), 'soul_companion_bus 必须合入 Soul 统一 TOOLS');
  assert.ok(MCP_WRITE_MANIFEST.soul_companion_bus, 'MCP_WRITE_MANIFEST 必须登记 soul_companion_bus');
  assert.equal(classifyMcpCall('soul_companion_bus', { action: 'status' }).verdict, 'read');
  assert.equal(classifyMcpCall('soul_companion_bus', { action: 'emit' }).verdict, 'write');
  assert.equal(classifyMcpCall('soul_companion_bus', { action: 'ask' }).verdict, 'write');
  assert.ok(HTTP_WRITE_ROUTES['POST /api/companion/bus/emit']);
  assert.ok(HTTP_WRITE_ROUTES['POST /api/companion/bus/ask']);
  assert.equal(HTTP_GET_READ_ROUTES.includes('/api/companion/bus/status'), true);
  assert.equal(classifyHttp('GET', '/api/companion/bus/status').verdict, 'read');
  assert.equal(classifyHttp('POST', '/api/companion/bus/emit').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/companion/bus/ask').verdict, 'write');
  assert.equal(needsAuth('/api/companion/bus/status', 'GET'), false);
  assert.equal(needsAuth('/api/companion/bus/emit', 'POST'), true);
  assert.equal(needsAuth('/api/companion/bus/ask', 'POST'), true);

  // 4.1 搭建共享核心总线
  const dir = makeTmpDir();
  let now = 1_700_000_000_000;
  const config = { dataDir: dir, workspace: dir };
  const store = new SessionStore(dir);
  const watcher = createSessionWatcher({ config, store, nowFn: () => now });
  const compSid = store.create(dir, 'companion', {
    purpose: 'companion',
    role: 'companion_foreground',
  }).id;
  fs.writeFileSync(path.join(dir, 'pet-prefs.json'), JSON.stringify({ sessionId: compSid }), 'utf8');

  const fakeHarness = {
    activeTurns: new Set(),
    async runTurn() {
      return { ok: true, text: '[act:butterfly]收到啦，一切正常！' };
    },
  };
  const bus = createCompanionBus({
    config,
    store,
    harnessRuntime: fakeHarness,
    watcher,
    nowFn: () => now,
  });

  // 4.2 入口 1：PluginHost 进程内共享服务（自动盖章 plugin:<id>）
  let pluginEmitOut = null;
  const host = createPluginHost({
    dataDir: dir,
    config,
    services: { companion: bus },
    builtinPlugins: [{
      id: 'pomodoro-bell',
      name: '番茄钟插件',
      async activate(ctx) {
        assert.ok(ctx.services.companion, '插件应通过 ctx.services.companion 获取桌宠开放总线');
        assert.equal(ctx.getService('companion'), ctx.services.companion);
        pluginEmitOut = await ctx.services.companion.emit({
          text: '番茄钟到点啦，起身活动五分钟吧',
          action: 'happy',
        });
      },
    }],
  });
  await host.startAll();
  assert.equal(pluginEmitOut.ok, true);
  assert.equal(pluginEmitOut.delivered, true);
  assert.equal(pluginEmitOut.source, 'plugin:pomodoro-bell');
  assert.equal(pluginEmitOut.badge, 'pomodoro-bell');

  // 4.3 入口 2：Soul 统一 MCP 工具 soul_companion_bus（status / emit / ask）
  setMcpToolDeps({ companionBus: bus });
  const mcpStatus = JSON.parse(await callTool('soul_companion_bus', { action: 'status' }));
  assert.equal(mcpStatus.ok, true);
  assert.equal(mcpStatus.activeCompanionSessionId, compSid);
  assert.equal(mcpStatus.stats.emitDelivered, 1);

  now += 15_000;
  const mcpEmit = JSON.parse(await callTool('soul_companion_bus', {
    action: 'emit',
    source: 'claude-code',
    text: '外部编码助手完成了单元测试',
    emotion: 'happy',
    priority: 'P1',
  }));
  assert.equal(mcpEmit.ok, true);
  assert.equal(mcpEmit.delivered, true);
  assert.equal(mcpEmit.source, 'claude-code');
  assert.equal(mcpEmit.tokensUsed, 0);

  now += 20_000;
  const mcpAsk = JSON.parse(await callTool('soul_companion_bus', {
    action: 'ask',
    source: 'claude-code',
    prompt: '请用轻松口吻告诉用户代码检查全部通过',
  }));
  assert.equal(mcpAsk.ok, true);
  assert.equal(mcpAsk.delivered, true);
  assert.equal(mcpAsk.action, 'butterfly');
  assert.equal(mcpAsk.reply, '收到啦，一切正常！');

  // 4.4 入口 3：HTTP /api/companion/bus/*
  const srv = http.createServer((req, res) => {
    const u = new URL(req.url, 'http://127.0.0.1');
    Promise.resolve(handleCompanionHttp(req, res, u.pathname, {
      config,
      store,
      harnessRuntime: fakeHarness,
      watcher,
      companionBus: bus,
      url: u,
    })).catch((err) => {
      res.writeHead(500);
      res.end(String(err));
    });
  });
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;

  try {
    const stResp = await fetch(`http://127.0.0.1:${port}/api/companion/bus/status`);
    assert.equal(stResp.status, 200);
    const stJson = await stResp.json();
    assert.equal(stJson.ok, true);
    assert.equal(stJson.stats.emitDelivered, 2);

    now += 20_000;
    const emResp = await fetch(`http://127.0.0.1:${port}/api/companion/bus/emit`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        source: 'local-script',
        text: '备份脚本执行完毕',
        action: 'happy',
      }),
    });
    assert.equal(emResp.status, 200);
    const emJson = await emResp.json();
    assert.equal(emJson.ok, true);
    assert.equal(emJson.delivered, true);
    assert.equal(emJson.source, 'local-script');

    // 只读模式拦截 HTTP POST & MCP write，但放行 status
    process.env.AGENT_SOUL_READONLY = '1';
    try {
      const roEmit = await fetch(`http://127.0.0.1:${port}/api/companion/bus/emit`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ source: 'local-script', text: '只读拦截测试' }),
      });
      assert.equal(roEmit.status, 403);
      const roJson = await roEmit.json();
      assert.equal(roJson.code, 'SOUL_READONLY');

      const roMcpEmit = JSON.parse(await callTool('soul_companion_bus', {
        action: 'emit',
        source: 'mcp',
        text: '只读测试',
      }));
      assert.equal(roMcpEmit.ok, false);
      assert.equal(roMcpEmit.code, 'SOUL_READONLY');

      const roMcpStatus = JSON.parse(await callTool('soul_companion_bus', { action: 'status' }));
      assert.equal(roMcpStatus.ok, true);
      assert.equal(roMcpStatus.readonly, true);
    } finally {
      delete process.env.AGENT_SOUL_READONLY;
    }
  } finally {
    await new Promise((resolve) => srv.close(resolve));
    setMcpToolDeps({});
    watcher.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. 句首 @ 插件主动调用 + 示范插件「今天吃什么」+ PluginHost 卸载自动回收 + 连续抽签免冷却与专注模式穿透', async () => {
  // 5.0 写面清单与鉴权一致性
  assert.equal(classifyMcpCall('soul_companion_bus', { action: 'commands' }).verdict, 'read');
  assert.equal(classifyMcpCall('soul_companion_bus', { action: 'invoke' }).verdict, 'write');
  assert.ok(HTTP_WRITE_ROUTES['POST /api/companion/bus/invoke']);
  assert.equal(HTTP_GET_READ_ROUTES.includes('/api/companion/bus/commands'), true);
  assert.equal(classifyHttp('GET', '/api/companion/bus/commands').verdict, 'read');
  assert.equal(classifyHttp('POST', '/api/companion/bus/invoke').verdict, 'write');
  assert.equal(needsAuth('/api/companion/bus/commands', 'GET'), false);
  assert.equal(needsAuth('/api/companion/bus/invoke', 'POST'), true);

  // 5.1 纯函数校验自定义盲盒与口味筛选
  assert.deepEqual(parseCustomMealOptions('火锅,烤肉,拉面'), ['火锅', '烤肉', '拉面']);
  assert.deepEqual(parseCustomMealOptions('帮我从 寿司 / 汉堡 / 麻辣烫 里选'), ['寿司', '汉堡', '麻辣烫']);
  const customPick = pickMealRecommendation('火锅,烤肉,拉面', { randFn: () => 0.4 });
  assert.equal(customPick.custom, true);
  assert.equal(customPick.name, '烤肉');
  const mildPick = pickMealRecommendation('不吃辣 清淡', { randFn: () => 0.1 });
  assert.equal(mildPick.custom, false);
  assert.ok(!mildPick.tags.includes('辣'), '不吃辣筛选绝不抽到辣菜');

  // 5.2 挂载 PluginHost + 内置示范插件（确认 createBuiltinPluginDescriptors 默认含 companion-what-to-eat）
  const builtinList = createBuiltinPluginDescriptors();
  assert.ok(builtinList.some((p) => p.id === 'companion-what-to-eat'), '内置插件列表应默认包含今天吃什么示范插件');

  const dir = makeTmpDir();
  const now = 1_700_000_000_000;
  const config = { dataDir: dir, workspace: dir };
  const store = new SessionStore(dir);
  const watcher = createSessionWatcher({ config, store, nowFn: () => now });
  const compSid = store.create(dir, 'companion', {
    purpose: 'companion',
    role: 'companion_foreground',
  }).id;
  fs.writeFileSync(path.join(dir, 'pet-prefs.json'), JSON.stringify({ sessionId: compSid }), 'utf8');

  const bus = createCompanionBus({ config, store, watcher, nowFn: () => now });
  const host = createPluginHost({
    dataDir: dir,
    config,
    services: { companion: bus },
    builtinPlugins: [createCompanionWhatToEatPlugin()],
  });
  await host.startAll();

  const cmds = bus.listCommands();
  assert.equal(cmds.length, 1);
  assert.equal(cmds[0].name, 'eat');
  assert.equal(cmds[0].displayName, '今天吃什么');
  assert.ok(cmds[0].aliases.includes('吃什么'));

  // 即使处于 RouteB 专注模式，用户亲手触发 @今天吃什么 连续抽 2 次也应秒出（绕过免打扰与 10s 冷却）
  watcher.setCompanionFocusArbitration({ brainMode: 'route_b', boundSessionId: 's_focus_main' });
  const draw1 = await bus.invokeCommand({ command: '今天吃什么', args: '面' });
  assert.equal(draw1.ok, true);
  assert.equal(draw1.delivered, true);
  assert.equal(draw1.tokensUsed, 0);
  assert.equal(draw1.badge, '今天吃什么');
  assert.equal(draw1.contextRecorded, true);

  const draw2 = await bus.invokeCommand({ command: 'eat', args: '火锅,烤肉,拉面' });
  assert.equal(draw2.ok, true);
  assert.equal(draw2.delivered, true);
  assert.ok(['火锅', '烤肉', '拉面'].includes(draw2.data.chosen));

  // 统一 Soul MCP commands / invoke 联调
  setMcpToolDeps({ companionBus: bus });
  const mcpCmds = JSON.parse(await callTool('soul_companion_bus', { action: 'commands' }));
  assert.equal(mcpCmds.ok, true);
  assert.equal(mcpCmds.commands.length, 1);
  const mcpInv = JSON.parse(await callTool('soul_companion_bus', {
    action: 'invoke',
    command: '干饭',
    args: '甜点',
  }));
  assert.equal(mcpInv.ok, true);
  assert.equal(mcpInv.delivered, true);
  assert.equal(mcpInv.tokensUsed, 0);

  // HTTP /api/companion/bus/commands & /invoke 端到端
  const srv = http.createServer((req, res) => {
    const u = new URL(req.url, 'http://127.0.0.1');
    Promise.resolve(handleCompanionHttp(req, res, u.pathname, {
      config,
      store,
      watcher,
      companionBus: bus,
      url: u,
    })).catch((err) => {
      res.writeHead(500);
      res.end(String(err));
    });
  });
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;

  try {
    const listResp = await fetch(`http://127.0.0.1:${port}/api/companion/bus/commands`);
    assert.equal(listResp.status, 200);
    const listJson = await listResp.json();
    assert.equal(listJson.ok, true);
    assert.equal(listJson.commands.length, 1);

    const invResp = await fetch(`http://127.0.0.1:${port}/api/companion/bus/invoke`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ command: '吃什么', args: '清淡' }),
    });
    assert.equal(invResp.status, 200);
    const invJson = await invResp.json();
    assert.equal(invJson.ok, true);
    assert.equal(invJson.delivered, true);

    // 停用插件后，@ 指令 100% 自动摘除，再调用返回 404 COMMAND_NOT_FOUND
    await host.disable('companion-what-to-eat');
    assert.equal(bus.listCommands().length, 0);
    const missingResp = await fetch(`http://127.0.0.1:${port}/api/companion/bus/invoke`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ command: '今天吃什么' }),
    });
    assert.equal(missingResp.status, 404);
    const missingJson = await missingResp.json();
    assert.equal(missingJson.code, 'COMMAND_NOT_FOUND');
  } finally {
    await new Promise((resolve) => srv.close(resolve));
    setMcpToolDeps({});
    watcher.dispose();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
