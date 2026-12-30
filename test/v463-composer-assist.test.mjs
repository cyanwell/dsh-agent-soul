import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';

import { DEFAULTS, loadConfig } from '../src/config.mjs';
import { createServer } from '../src/web/server.mjs';
import {
  isComposerAssistRoutePath,
  resolveComposerModel,
  cleanPredictSuggestion,
  handleComposerAssistRoutes,
} from '../src/web/routes/composer-assist-routes.mjs';

function makeMockReq({ method = 'POST', body = null, remoteAddress = '127.0.0.1' } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = { host: '127.0.0.1:7310', 'content-type': 'application/json' };
  req.socket = { remoteAddress };
  req.aborted = false;
  if (body !== null) {
    const raw = typeof body === 'string' ? body : JSON.stringify(body);
    queueMicrotask(() => {
      req.emit('data', Buffer.from(raw, 'utf8'));
      req.emit('end');
    });
  }
  return req;
}

function makeMockRes() {
  const res = new EventEmitter();
  res.statusCode = 0;
  res.headers = {};
  res.bodyText = '';
  res.writableEnded = false;
  res.writeHead = (status, headers = {}) => {
    res.statusCode = status;
    res.headers = headers;
  };
  res.end = (chunk = '') => {
    res.bodyText += String(chunk || '');
    res.writableEnded = true;
    res.emit('finish');
  };
  res.json = () => JSON.parse(res.bodyText || '{}');
  return res;
}

test('DEFAULTS.composer & loadConfig 提供完整默认值并支持局部覆盖', () => {
  assert.deepEqual(DEFAULTS.composer, {
    intentPredict: {
      enabled: true,
      provider: '',
      model: '',
      idleDelayMs: 650,
    },
    promptEnhance: {
      enabled: false,
      provider: '',
      model: '',
    },
  });

  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v463-cfg-'));
  try {
    const cfgFile = path.join(tmpDir, 'config.json');
    fs.writeFileSync(cfgFile, JSON.stringify({
      composer: {
        intentPredict: { enabled: false, idleDelayMs: 900 },
        promptEnhance: { model: 'openai/gpt-4o-mini' },
      },
    }), 'utf8');
    const cfg = loadConfig(cfgFile);
    assert.equal(cfg.composer.intentPredict.enabled, false);
    assert.equal(cfg.composer.intentPredict.idleDelayMs, 900);
    assert.equal(cfg.composer.intentPredict.provider, '');
    assert.equal(cfg.composer.promptEnhance.enabled, false);
    assert.equal(cfg.composer.promptEnhance.model, 'openai/gpt-4o-mini');
  } finally {
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

test('resolveComposerModel 严格遵守优先级并自动拆分 provider/modelId', () => {
  const cfg = {
    llm: { provider: 'deepseek-official', model: 'deepseek-chat' },
    composer: {
      intentPredict: { provider: '', model: 'openai/gpt-4o-mini' },
      promptEnhance: { provider: 'anthropic', model: 'claude-sonnet-4-5' },
    },
  };

  assert.deepEqual(resolveComposerModel({}, cfg, 'intentPredict'), {
    provider: 'openai',
    model: 'gpt-4o-mini',
  });
  assert.deepEqual(resolveComposerModel({}, cfg, 'promptEnhance'), {
    provider: 'anthropic',
    model: 'claude-sonnet-4-5',
  });
  assert.deepEqual(
    resolveComposerModel({ model: 'gemini/gemini-2.5-flash' }, cfg, 'promptEnhance'),
    { provider: 'gemini', model: 'gemini-2.5-flash' },
  );
  assert.deepEqual(
    resolveComposerModel({}, { llm: cfg.llm, composer: {} }, 'intentPredict'),
    { provider: 'deepseek-official', model: 'deepseek-chat' },
  );
});

test('cleanPredictSuggestion 清洗代码块、前缀、引号并截断至 120 字以内', () => {
  assert.equal(
    cleanPredictSuggestion('```text\n建议：「继续补充边界条件单测」\n第二行忽略\n```'),
    '继续补充边界条件单测',
  );
  const longText = '建议：' + '测试'.repeat(80);
  const cleaned = cleanPredictSuggestion(longText);
  assert.equal(cleaned.length, 120);
  assert.ok(!cleaned.startsWith('建议：'));
});

test('composer-assist 路由强制回环 (403) 与 Token 鉴权 (401)', async () => {
  assert.equal(isComposerAssistRoutePath('/api/composer/predict'), true);
  assert.equal(isComposerAssistRoutePath('/api/composer/enhance'), true);
  assert.equal(isComposerAssistRoutePath('/api/other'), false);

  const url = new URL('http://127.0.0.1:7310/api/composer/predict');

  // 非回环 -> 403
  const req403 = makeMockReq({ body: {}, remoteAddress: '192.168.1.50' });
  const res403 = makeMockRes();
  await handleComposerAssistRoutes(req403, res403, url, {
    isLoopbackReq: () => false,
    auth: { ok: () => true },
  });
  assert.equal(res403.statusCode, 403);
  assert.equal(res403.json().ok, false);

  // 未鉴权 -> 401
  const req401 = makeMockReq({ body: {} });
  const res401 = makeMockRes();
  await handleComposerAssistRoutes(req401, res401, url, {
    isLoopbackReq: () => true,
    auth: { ok: () => false },
  });
  assert.equal(res401.statusCode, 401);
  assert.equal(res401.json().ok, false);
});

test('POST /api/composer/predict 空会话短路与正常预测清洗', async () => {
  const url = new URL('http://127.0.0.1:7310/api/composer/predict');
  let llmCalls = 0;
  let lastCallOpts = null;

  const ctx = {
    config: {
      workspace: 'C:\\fixtures\\demo-project',
      llm: { provider: 'deepseek-official', model: 'deepseek-chat' },
      composer: { intentPredict: { enabled: true, provider: '', model: 'openai/gpt-4o-mini', idleDelayMs: 650 } },
    },
    store: {
      tailFrames(sid) {
        if (sid === 'empty-s') return { frames: [] };
        return {
          frames: [
            { type: 'user', text: '帮我检查路由鉴权' },
            { type: 'assistant', text: '已确认回环与 token 校验都已生效。' },
          ],
        };
      },
    },
    loop: {
      llm: {
        async chat(_msgs, _tools, _onDelta, opts) {
          llmCalls++;
          lastCallOpts = opts;
          return { text: '```md\n建议：“再补一条 403 非回环单测”\n```' };
        },
      },
    },
    auth: { ok: () => true },
    isLoopbackReq: () => true,
  };

  // 1) 无 sessionId -> 直接返回空建议，不调 LLM
  const resEmptyId = makeMockRes();
  await handleComposerAssistRoutes(makeMockReq({ body: {} }), resEmptyId, url, ctx);
  assert.equal(resEmptyId.statusCode, 200);
  assert.deepEqual(resEmptyId.json(), {
    ok: true,
    suggestion: '',
    provider: 'openai',
    model: 'gpt-4o-mini',
    tookMs: 0,
  });
  assert.equal(llmCalls, 0);

  // 2) 空会话无历史 -> 直接返回空建议，不调 LLM
  const resEmptySess = makeMockRes();
  await handleComposerAssistRoutes(makeMockReq({ body: { sessionId: 'empty-s' } }), resEmptySess, url, ctx);
  assert.equal(resEmptySess.statusCode, 200);
  assert.equal(resEmptySess.json().suggestion, '');
  assert.equal(resEmptySess.json().tookMs, 0);
  assert.equal(llmCalls, 0);

  // 3) 正常会话 -> 调 LLM 并清洗输出
  const resOk = makeMockRes();
  await handleComposerAssistRoutes(makeMockReq({ body: { sessionId: 's-1' } }), resOk, url, ctx);
  assert.equal(resOk.statusCode, 200);
  const body = resOk.json();
  assert.equal(body.ok, true);
  assert.equal(body.suggestion, '再补一条 403 非回环单测');
  assert.equal(body.provider, 'openai');
  assert.equal(body.model, 'gpt-4o-mini');
  assert.equal(llmCalls, 1);
  assert.equal(lastCallOpts.reasoningEffort, 'off');
  assert.equal(lastCallOpts.maxTokens, 96);
  assert.ok(lastCallOpts.signal instanceof AbortSignal);
});

test('POST /api/composer/enhance 校验 400、正常返回与客户端取消保护', async () => {
  const url = new URL('http://127.0.0.1:7310/api/composer/enhance');

  const baseCtx = {
    config: {
      workspace: 'C:\\fixtures\\demo-project',
      llm: { provider: 'deepseek-official', model: 'deepseek-chat' },
      composer: { promptEnhance: { enabled: true, provider: '', model: '' } },
    },
    store: { tailFrames: () => ({ frames: [] }) },
    auth: { ok: () => true },
    isLoopbackReq: () => true,
  };

  // 1) 空文本 -> 400
  const res400Empty = makeMockRes();
  await handleComposerAssistRoutes(
    makeMockReq({ body: { text: '   ' } }),
    res400Empty,
    url,
    { ...baseCtx, loop: { llm: { chat: async () => ({ text: 'x' }) } } },
  );
  assert.equal(res400Empty.statusCode, 400);

  // 2) 超长文本 (> 8000) -> 400
  const res400Long = makeMockRes();
  await handleComposerAssistRoutes(
    makeMockReq({ body: { text: 'a'.repeat(8001) } }),
    res400Long,
    url,
    { ...baseCtx, loop: { llm: { chat: async () => ({ text: 'x' }) } } },
  );
  assert.equal(res400Long.statusCode, 400);

  // 3) 正常增强返回
  const resOk = makeMockRes();
  await handleComposerAssistRoutes(
    makeMockReq({ body: { text: '优化一下登录页', sessionId: 's-1' } }),
    resOk,
    url,
    {
      ...baseCtx,
      loop: {
        llm: {
          async chat(_msgs, _tools, _onDelta, opts) {
            assert.equal(opts.reasoningEffort, 'off');
            assert.equal(opts.maxTokens, 1024);
            return { text: '请优化登录页的表单校验与错误提示，保持现有接口契约不变。' };
          },
        },
      },
    },
  );
  assert.equal(resOk.statusCode, 200);
  const okJson = resOk.json();
  assert.equal(okJson.ok, true);
  assert.equal(okJson.original, '优化一下登录页');
  assert.equal(okJson.enhanced, '请优化登录页的表单校验与错误提示，保持现有接口契约不变。');

  // 4) 客户端取消 -> 传播 AbortSignal 且不崩溃
  let observedAbort = false;
  const reqAbort = makeMockReq({ body: { text: '帮我重构状态管理' } });
  const resAbort = makeMockRes();
  await handleComposerAssistRoutes(reqAbort, resAbort, url, {
    ...baseCtx,
    loop: {
      llm: {
        chat(_msgs, _tools, _onDelta, opts) {
          return new Promise((_resolve, reject) => {
            opts.signal.addEventListener('abort', () => {
              observedAbort = true;
              reject(new Error('ABORTED'));
            }, { once: true });
            queueMicrotask(() => {
              reqAbort.aborted = true;
              reqAbort.emit('aborted');
            });
          });
        },
      },
    },
  });
  assert.equal(observedAbort, true);
  assert.equal(resAbort.writableEnded, false);
});

test('server.mjs 集成：config.composer 热重载 + 换气诊断降级路径零同步阻塞', async () => {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v463-srv-'));
  const cfgFile = path.join(tmpDir, 'config.json');
  fs.writeFileSync(cfgFile, JSON.stringify({ dataDir: tmpDir, quiet: true }), 'utf8');

  let listSyncCalled = 0;
  let listAsyncCalled = 0;
  const mockStore = {
    listCache: null,
    list() {
      listSyncCalled++;
      throw new Error('sync store.list() must not be called in diagnose fallback');
    },
    async listAsync() {
      listAsyncCalled++;
      this.listCache = [{ id: 'sess-bg', mtime: Date.now(), bytes: 1024 }];
      return this.listCache;
    },
    load() {
      return { frames: [] };
    },
    listArchived: () => [],
  };

  const config = loadConfig(cfgFile);
  config.dataDir = tmpDir;
  config.quiet = true;
  config.configFile = cfgFile;

  const mockLlm = {
    ready: () => true,
    chat: async () => ({ text: '增强后的测试提示词' }),
    reconfigure: () => {},
  };

  // 清空全局诊断缓存以验证冷启动非阻塞降级分支
  const prevDiagCache = globalThis.__diagCache;
  const prevOrgansCache = globalThis.__organsCache;
  globalThis.__diagCache = null;
  globalThis.__organsCache = null;

  const srv = createServer({
    store: mockStore,
    loop: { llm: mockLlm },
    tools: { list: () => [] },
    config,
    bus: null,
    sched: null,
    persona: null,
    autonomy: null,
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const { port } = srv.address();
  const baseUrl = `http://127.0.0.1:${port}`;
  const token = fs.readFileSync(path.join(tmpDir, 'token.txt'), 'utf8').trim();

  try {
    // 1. GET /api/config 包含 composer 分组且全部 restart: false
    const cfgRes = await fetch(`${baseUrl}/api/config`, {
      headers: { 'X-Soul-Token': token },
    });
    assert.equal(cfgRes.status, 200);
    const cfgJson = await cfgRes.json();
    const compGrp = (cfgJson.groups || []).find((g) => g.id === 'composer');
    assert.ok(compGrp, 'CFG_GROUPS 应包含 composer 分组');
    assert.equal(compGrp.fields.length, 7);
    for (const f of compGrp.fields) {
      assert.equal(f.restart, false, `${f.key} 应支持热生效`);
    }

    // 2. POST /api/config 热更新 config.composer 并落盘
    const patchRes = await fetch(`${baseUrl}/api/config`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Soul-Token': token },
      body: JSON.stringify({
        patch: {
          'composer.intentPredict.enabled': true,
          'composer.intentPredict.idleDelayMs': 800,
          'composer.promptEnhance.enabled': true,
          'composer.promptEnhance.model': 'openai/gpt-4o-mini',
        },
      }),
    });
    assert.equal(patchRes.status, 200);
    const patchJson = await patchRes.json();
    assert.equal(patchJson.ok, true);
    assert.equal((patchJson.restartRequired || []).length, 0);
    assert.equal(config.composer.intentPredict.enabled, true);
    assert.equal(config.composer.intentPredict.idleDelayMs, 800);
    assert.equal(config.composer.promptEnhance.enabled, true);
    assert.equal(config.composer.promptEnhance.model, 'openai/gpt-4o-mini');

    // 3. /api/composer/enhance 挂载端到端校验（无 token -> 401，有 token -> 200）
    const unauthRes = await fetch(`${baseUrl}/api/composer/enhance`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ text: '测试' }),
    });
    assert.equal(unauthRes.status, 401);

    const authEnhRes = await fetch(`${baseUrl}/api/composer/enhance`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Soul-Token': token },
      body: JSON.stringify({ text: '测试' }),
    });
    assert.equal(authEnhRes.status, 200);
    const authEnhJson = await authEnhRes.json();
    assert.equal(authEnhJson.ok, true);
    assert.equal(authEnhJson.enhanced, '增强后的测试提示词');

    // 4. /api/organs 换气诊断降级分支：不调用同步 store.list()，后台触发 store.listAsync() 并返回「扫描中…」
    const orgRes = await fetch(`${baseUrl}/api/organs`, {
      headers: { 'X-Soul-Token': token },
    });
    assert.equal(orgRes.status, 200);
    const orgJson = await orgRes.json();
    const diagCard = (orgJson.organs || []).find((o) => o && o.key === 'diagnose');
    assert.ok(diagCard, '应返回 diagnose 器官卡');
    assert.equal(diagCard.value, '扫描中…');
    assert.equal(listSyncCalled, 0, '换气诊断降级分支严禁调用同步 store.list()');
    assert.ok(listAsyncCalled >= 1, 'listCache 为空时应后台触发 store.listAsync()');
  } finally {
    await new Promise((resolve) => srv.close(resolve));
    globalThis.__diagCache = prevDiagCache;
    globalThis.__organsCache = prevOrgansCache;
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
test('万我智库 respects original scope, local data boundaries and never dispatches a model call',async()=>{
  let calls=0;
  const base={isLoopbackReq:()=>true,auth:{ok:()=>true},config:{},
    loop:{llm:{chat(){calls++;throw Error('must not be called');}}},
    store:{tailFrames:()=>({frames:[{type:'user',text:'检查 ECHO 记忆证据'},
      {type:'user',synthetic:true,text:'制作一段壁纸视频'},
      {type:'user',revoked:true,text:'制作一段壁纸视频'},
      {type:'user',private:true,text:'制作一段壁纸视频'}]})}};
  async function call(path,body){
    const res=makeMockRes(),req=makeMockReq({body:{...body,localOnly:true}});
    await handleComposerAssistRoutes(req,res,new URL('http://127.0.0.1/api/composer/'+path),base);
    assert.equal(res.statusCode,200);
    return res.json();
  }
  const raw='  只分析界面布局和性能，不要改代码。   ';
  const a=await call('enhance',{text:raw});
  assert.equal(a.source,'wanwo-local');assert.equal(a.grantsPermission,false);
  assert.equal(a.original,raw);assert.ok(a.enhanced.startsWith(raw));assert.equal(a.planOnly,true);
  assert.deepEqual(a.domains.map(d=>d.id),['ui_design','ops_perf']);
  assert.equal((await call('enhance',{text:a.enhanced})).enhanced,a.enhanced);
  assert.equal((await call('enhance',{text:'晚安喵'})).enhanced,'晚安喵');
  const pred=await call('predict',{sessionId:'s_123'});
  assert.match(pred.suggestion,/原话/);assert.equal(calls,0);
});
