// test/v302-harness-sidebar-autotitle.test.mjs
// AgentSoul v3.0.2 Harness 侧边栏会话源分类、自动起标题、PATCH /api/sessions/:id 与 SSE 推送回归测试

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  classifySessionSource,
  isPlaceholderTitle,
  deriveHeuristicTitle,
  sanitizeTitleCandidate,
  scheduleLlmTitleRefinement,
} from '../src/session/auto-title.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { createServer } from '../src/web/server.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function httpReq(port, method, reqPath, body = null, token = '') {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {};
    if (token) headers['X-Soul-Token'] = token;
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
      timeout: 12000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { raw += c; });
      res.on('end', () => {
        let json = null;
        try { json = JSON.parse(raw); } catch {}
        resolve({ status: res.statusCode, raw, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('HTTP timeout')); });
    if (payload) req.write(payload);
    req.end();
  });
}

test('1. 会话来源分类：严格区分原生会话与跨端外部平台会话', () => {
  // 外部平台
  assert.deepEqual(classifySessionSource('agy-1588a9'), { source: 'agy', isNative: false });
  assert.deepEqual(classifySessionSource('ab-rust-pr'), { source: 'aurabot', isNative: false });
  assert.deepEqual(classifySessionSource('aurabot-group-1001'), { source: 'aurabot', isNative: false });
  assert.deepEqual(classifySessionSource('qq-private-99'), { source: 'aurabot', isNative: false });
  assert.deepEqual(classifySessionSource('dsh-main-01'), { source: 'dsh', isNative: false });
  assert.deepEqual(classifySessionSource('wb-session-42'), { source: 'wb', isNative: false });
  assert.deepEqual(classifySessionSource('claude-code-88'), { source: 'claude', isNative: false });
  assert.deepEqual(classifySessionSource('codex-run-9'), { source: 'codex', isNative: false });
  assert.deepEqual(classifySessionSource('cursor-tab-3'), { source: 'cursor', isNative: false });
  assert.deepEqual(classifySessionSource({ id: 'custom-1', external: true }), { source: 'external', isNative: false });
  assert.deepEqual(classifySessionSource({ id: 'custom-2', source: 'dsh' }), { source: 'dsh', isNative: false });

  // 原生会话
  assert.deepEqual(classifySessionSource('s_1a2b3c4d5e6f7a8b'), { source: 'native', isNative: true });
  assert.deepEqual(classifySessionSource('soul-2026-main'), { source: 'native', isNative: true });
  assert.deepEqual(classifySessionSource('chat-001'), { source: 'native', isNative: true });
  assert.deepEqual(classifySessionSource('v4-local'), { source: 'native', isNative: true });
  assert.deepEqual(classifySessionSource('default'), { source: 'native', isNative: true });
  assert.deepEqual(classifySessionSource('550e8400-e29b-41d4-a716-446655440000'), { source: 'native', isNative: true });
  assert.deepEqual(classifySessionSource({ id: 's_abc', source: 'desktop' }), { source: 'native', isNative: true });
});

test('2. 启发式自动起标题 & 占位标题识别（绝不返回裸 ID 或“会话 xxx”）', () => {
  assert.equal(isPlaceholderTitle('', 's_123'), true);
  assert.equal(isPlaceholderTitle('新会话', 's_123'), true);
  assert.equal(isPlaceholderTitle('Untitled', 's_123'), true);
  assert.equal(isPlaceholderTitle('会话 agy-1588a9', 'agy-1588a9'), true);
  assert.equal(isPlaceholderTitle('agy-1588a9', 'agy-1588a9'), true);
  assert.equal(isPlaceholderTitle('排查侧边栏滚动抖动', 's_123'), false);

  const t1 = deriveHeuristicTitle('你好，请帮我排查一下 Rust 桌面端左侧会话栏被外部同步会话刷屏的问题。最好参考 Antigravity 的体验。');
  assert.ok(t1 && t1.includes('排查') && !t1.startsWith('会话 '));
  assert.ok(Array.from(t1).length <= 22);

  const t2 = deriveHeuristicTitle('```js\nconst x = 1;\n```\n帮我重构 PATCH /api/sessions/:id 路由，支持置顶与重命名');
  assert.ok(t2 && t2.includes('重构'));
  assert.ok(!t2.includes('```'));

  const t3 = deriveHeuristicTitle('Refactor sidebar sticky auto scroll behavior in web and desktop');
  assert.ok(t3 && t3.includes('Refactor sidebar'));

  const t4 = deriveHeuristicTitle('[SYSTEM] <meta> https://example.com/docs/a/b\n设计一套自动起标题方案');
  assert.ok(t4 && t4.includes('设计一套自动起标题方案'));

  // 清洗 LLM 返回的冗余包裹
  assert.equal(sanitizeTitleCandidate('<think>思考中</think>标题：「对话侧边栏优化。」'), '对话侧边栏优化');
});

test('3. 后台异步 LLM 精炼标题：成功回调 & 异常/未配置静默降级', async () => {
  let updated = null;
  const mockLlmOk = {
    ready: () => true,
    async chat() {
      return { text: '“侧边栏原生会话隔离”' };
    },
  };
  const r1 = await scheduleLlmTitleRefinement({
    sessionId: 's_llm_ok',
    userText: '帮我改造对话栏默认只显示原生会话',
    llm: mockLlmOk,
    onTitle: (t) => { updated = t; },
  });
  assert.equal(r1, '侧边栏原生会话隔离');
  assert.equal(updated, '侧边栏原生会话隔离');

  // 未配置 LLM：静默返回 null
  const r2 = await scheduleLlmTitleRefinement({
    sessionId: 's_llm_unconf',
    userText: '测试未配置',
    llm: { ready: () => false, async chat() { throw new Error('should not call'); } },
  });
  assert.equal(r2, null);

  // LLM 抛错：静默返回 null，绝不打断调用方
  const r3 = await scheduleLlmTitleRefinement({
    sessionId: 's_llm_err',
    userText: '测试抛错降级',
    llm: { ready: () => true, async chat() { throw new Error('upstream 503'); } },
  });
  assert.equal(r3, null);
});

test('4. 端到端 HTTP：GET /api/sessions 分类+兜底标题、PATCH /api/sessions/:id、POST /api/turn 自动标题 SSE', async () => {
  // 鉴权与写面 manifest 校验
  assert.equal(needsAuth('/api/sessions/s_1', 'PATCH'), true);
  assert.equal(classifyHttp('PATCH', '/api/sessions/s_1').verdict, 'write');

  const tmp = makeTmpDir('as-v302-sidebar-');
  const dataDir = path.join(tmp, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const store = new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.quiet = true;
  config.port = 0;

  // 预置 1 个已有无标题原生会话 + 2 个外部同步会话
  const oldNative = store.create(tmp, null, { id: 's_legacy001' });
  store.append(oldNative.id, FRAME.USER, { text: '帮我分析一下为什么桌面端流式滚动会抢滚动条？' });
  store.create(tmp, null, { id: 'agy-1588a9' });
  store.create(tmp, null, { id: 'ab-rust-pr' });

  let llmTitleCalls = 0;
  const mockLlm = {
    ready: () => true,
    async chat() {
      llmTitleCalls += 1;
      await new Promise((r) => setTimeout(r, 25));
      return { text: '修复侧边栏自动标题' };
    },
  };
  const loop = {
    llm: mockLlm,
    async turn(sid, onEvent) {
      onEvent({ kind: 'delta', type: 'text', delta: '收到，已完成分析。' });
      await new Promise((r) => setTimeout(r, 60));
      return { text: '收到，已完成分析。', steps: 1 };
    },
  };
  const srv = createServer({
    store,
    loop,
    tools: new ToolRegistry(),
    config,
    llm: mockLlm,
  });

  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();

  try {
    // 4.1 GET /api/sessions：原生与外部准确分类，旧无标题原生会话自动从首条用户消息兜底生成可读标题
    const listRes = await httpReq(port, 'GET', '/api/sessions');
    assert.equal(listRes.status, 200);
    assert.equal(listRes.json.nativeCount, 1);
    assert.equal(listRes.json.externalCount, 2);
    const legacy = listRes.json.sessions.find((s) => s.id === 's_legacy001');
    assert.ok(legacy);
    assert.equal(legacy.isNative, true);
    assert.equal(legacy.source, 'native');
    assert.ok(legacy.title && legacy.title.includes('桌面端流式滚动'));
    const agy = listRes.json.sessions.find((s) => s.id === 'agy-1588a9');
    assert.equal(agy.isNative, false);
    assert.equal(agy.source, 'agy');

    // 支持 ?scope=native 过滤
    const nativeOnly = await httpReq(port, 'GET', '/api/sessions?scope=native');
    assert.equal(nativeOnly.status, 200);
    assert.equal(nativeOnly.json.sessions.length, 1);
    assert.equal(nativeOnly.json.sessions[0].id, 's_legacy001');

    // 4.2 新建原生会话 + 发送首条消息：立即落盘启发式标题 + SSE 推 session_title + 异步 LLM 精炼
    const created = await httpReq(port, 'POST', '/api/sessions', {}, token);
    assert.equal(created.status, 200);
    const newSid = created.json.session.id;

    const turnRes = await httpReq(port, 'POST', '/api/turn', {
      sessionId: newSid,
      text: '请帮我给 AgentSoul 加上像 Antigravity 一样的自动起标题与原生侧边栏隔离功能',
    }, token);
    assert.equal(turnRes.status, 200);
    assert.ok(turnRes.raw.includes('"kind":"session_title"'), 'SSE 必须推送 session_title 实时更新事件');
    assert.ok(llmTitleCalls >= 1, '后台 LLM 标题精炼应异步触发');

    // 等待异步落盘生效
    const listAfterTurn = await httpReq(port, 'GET', '/api/sessions');
    const newItem = listAfterTurn.json.sessions.find((s) => s.id === newSid);
    assert.ok(newItem && newItem.title === '修复侧边栏自动标题', `期望 LLM 精炼标题生效，实际: ${newItem && newItem.title}`);
    assert.equal(newItem.autoTitled, true);

    // 4.3 PATCH /api/sessions/:id 无 token 必须 401
    const unauthPatch = await httpReq(port, 'PATCH', `/api/sessions/${newSid}`, { title: '非法改名' });
    assert.equal(unauthPatch.status, 401);

    // 4.4 PATCH /api/sessions/:id 手动重命名 + 置顶（置 titleLocked=true 且排序排第一）
    const patchRes = await httpReq(port, 'PATCH', `/api/sessions/${newSid}`, {
      title: '我的自定义重要会话',
      pinned: true,
    }, token);
    assert.equal(patchRes.status, 200);
    assert.equal(patchRes.json.ok, true);
    assert.equal(patchRes.json.session.title, '我的自定义重要会话');
    assert.equal(patchRes.json.session.pinned, true);
    assert.equal(patchRes.json.session.titleLocked, true);

    const listPinned = await httpReq(port, 'GET', '/api/sessions');
    assert.equal(listPinned.json.sessions[0].id, newSid, '置顶会话必须排在最前面');
    assert.equal(listPinned.json.sessions[0].title, '我的自定义重要会话');

    // 4.5 PATCH archived=true 归档 + archived=false 恢复
    const archPatch = await httpReq(port, 'PATCH', `/api/sessions/${newSid}`, { archived: true }, token);
    assert.equal(archPatch.status, 200);
    const listArch = await httpReq(port, 'GET', '/api/sessions?archived=1');
    assert.ok(listArch.json.sessions.some((s) => s.id === newSid));

    const restorePatch = await httpReq(port, 'PATCH', `/api/sessions/${newSid}`, { archived: false }, token);
    assert.equal(restorePatch.status, 200);
    const listRestored = await httpReq(port, 'GET', '/api/sessions');
    assert.ok(listRestored.json.sessions.some((s) => s.id === newSid));
  } finally {
    try { srv.closeAllConnections?.(); } catch {}
    await new Promise((r) => srv.close(() => r()));
    store.closeAll();
    rmDir(tmp);
  }
});
