// test/pr45-hardened-backend.test.mjs
// PR #45 安全加固后端端到端与安全红线回归测试：
//   1. 鉴权 + write-manifest + DejaVu 双路径对齐（无 token 401 / 只读模式 403）
//   2. POST /api/llm/probe-models：反 SSRF（云元数据 / 0.0.0.0 / userinfo / 自端口 / 重定向）、
//      严禁泄露全局 config.llm.apiKey、严格 origin 匹配注入、Gemini 仅走 x-goog-api-key 头且响应零回显
//   3. POST /api/llm/custom-providers & /api/llm/provider-models：
//      providerId 白名单防原型污染、内置预设全量保护、models 数量/长度硬顶、DPAPI 零明文落盘 + 原子写 + reconfigure 热生效
//   4. GET /api/config HOT_RELOAD_GROUPS：llm.* 准确标记 restart: false
//   5. 会话 archive / restore / delete / listArchived：
//      路径穿越与符号链接拦截、活跃回合 409 保护、活跃区+归档箱双区删除、缓存失效与句柄释放
//   6. POST /api/turn 图片对话 + context-manager：
//      PNG/JPEG/GIF/WEBP 魔数校验、伪造 MIME/超张数/超单张 4MB/超总量 12MB 显式 400、
//      harnessRuntime 与 loop.turn 双分支透传 latestImages、
//      context-manager 按数组下标 lastImgIndex 仅留最新图、image+image_url 去重、
//      buildCheckpointSummaryText 记录 [附带 N 张图片]、computePrefixFingerprint 摘要大 base64

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { createServer, parseImages } from '../src/web/server.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { classifyHttp } from '../src/security/write-manifest.mjs';
import {
  framesToDialogWithMeta,
  buildCheckpointSummaryText,
  computePrefixFingerprint,
} from '../src/agent/context-manager.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function startMockHttp(handler) {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(handler);
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      resolve({
        server: srv,
        port,
        url: `http://127.0.0.1:${port}`,
        close: () => {
          srv.closeAllConnections?.();
          return new Promise((r) => srv.close(() => r()));
        },
      });
    });
  });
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

// 合法 4 种最小图片魔数字节
const PNG_B64 = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d]).toString('base64');
const JPEG_B64 = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46]).toString('base64');
const GIF_B64 = Buffer.from('GIF89a\x01\x00\x01\x00\x00\x00\x00;', 'binary').toString('base64');
const WEBP_B64 = Buffer.from('RIFF\x10\x00\x00\x00WEBPVP8 ', 'binary').toString('base64');
const TEXT_FAKE_B64 = Buffer.from('not-an-image-payload-just-plain-text', 'utf8').toString('base64');

function createTestCoreEnv(prefix, { harnessRuntime = null, loopOverride = null, secretStoreRunner = null } = {}) {
  const homeDir = makeTmpDir(prefix);
  const dataDir = path.join(homeDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const cfgFile = path.join(homeDir, 'config.json');
  const mainSecret = ['mock', 'main', 'key', '999888'].join('-');
  fs.writeFileSync(cfgFile, JSON.stringify({
    host: '127.0.0.1',
    port: 0,
    dataDir,
    llm: {
      protocol: 'openai',
      provider: 'deepseek-official',
      baseUrl: 'https://api.deepseek.com',
      apiKey: mainSecret,
      model: 'deepseek-chat',
      maxTokens: 4096,
      temperature: 0.7,
      providers: {},
    },
  }, null, 2) + '\n', 'utf8');

  const store = new SessionStore(dataDir);
  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.quiet = true;
  config.port = 0;
  config.llm = {
    ...config.llm,
    protocol: 'openai',
    provider: 'deepseek-official',
    baseUrl: 'https://api.deepseek.com',
    apiKey: mainSecret,
    model: 'deepseek-chat',
    providers: {},
  };
  const llm = new LlmClient(config.llm);
  const tools = new ToolRegistry();
  const loop = loopOverride || {
    llm,
    async turn() { return { text: 'ok', steps: 1 }; },
  };
  const srv = createServer({
    store,
    loop,
    tools,
    config,
    llm,
    harnessRuntime,
    secretStoreRunner,
  });

  return { homeDir, dataDir, cfgFile, mainSecret, store, config, llm, loop, srv };
}

test('1. 鉴权 + Write-Manifest + DejaVu 双路径对齐（无 token 401，只读模式 403）', async () => {
  // 纯函数口径核对
  assert.equal(needsAuth('/api/sessions', 'GET'), false);
  assert.equal(needsAuth('/api/sessions', 'POST'), true);
  assert.equal(needsAuth('/api/sessions/s1/archive', 'POST'), true);
  assert.equal(needsAuth('/api/sessions/s1/restore', 'POST'), true);
  assert.equal(needsAuth('/api/sessions/s1', 'DELETE'), true);

  assert.equal(needsAuth('/api/llm/providers', 'GET'), false);
  assert.equal(needsAuth('/api/llm/models', 'GET'), false);
  assert.equal(needsAuth('/api/llm/probe-models', 'POST'), true);
  assert.equal(needsAuth('/api/llm/custom-providers', 'POST'), true);
  assert.equal(needsAuth('/api/llm/provider-models', 'POST'), true);

  // /api/dejavu/* 与 /api/p/dejavu/* 行为完全一致
  assert.equal(needsAuth('/api/dejavu/status', 'GET'), false);
  assert.equal(needsAuth('/api/p/dejavu/status', 'GET'), false);
  assert.equal(needsAuth('/api/dejavu/recall', 'POST'), true);
  assert.equal(needsAuth('/api/p/dejavu/recall', 'POST'), true);
  assert.equal(needsAuth('/api/dejavu/config', 'POST'), true);
  assert.equal(needsAuth('/api/p/dejavu/config', 'POST'), true);

  // write-manifest 分类校验
  assert.equal(classifyHttp('POST', '/api/llm/probe-models').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/llm/custom-providers').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/llm/provider-models').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/sessions/abc_1/archive').verdict, 'write');
  assert.equal(classifyHttp('POST', '/api/sessions/abc_1/restore').verdict, 'write');
  assert.equal(classifyHttp('DELETE', '/api/sessions/abc_1').verdict, 'write');
  assert.equal(classifyHttp('GET', '/api/sessions').verdict, 'read');

  // 真实 HTTP 验证：全部新写口无 token 必回 401，只读模式带 token 必回 403 SOUL_READONLY
  const prevHome = process.env.AGENT_SOUL_HOME;
  const prevRo = process.env.AGENT_SOUL_READONLY;
  const env = createTestCoreEnv('as-pr45-auth-');
  process.env.AGENT_SOUL_HOME = env.homeDir;
  delete process.env.AGENT_SOUL_READONLY;

  try {
    await new Promise((r) => env.srv.listen(0, '127.0.0.1', r));
    const port = env.srv.address().port;
    const token = fs.readFileSync(path.join(env.dataDir, 'token.txt'), 'utf8').trim();
    const sid = env.store.create(env.homeDir, null, { id: 'sess_auth_1' }).id;

    const endpoints = [
      ['POST', `/api/sessions/${sid}/archive`, {}],
      ['POST', `/api/sessions/${sid}/restore`, {}],
      ['DELETE', `/api/sessions/${sid}`, null],
      ['POST', '/api/llm/probe-models', { baseUrl: 'http://127.0.0.1:11434/v1', protocol: 'openai' }],
      ['POST', '/api/llm/custom-providers', { action: 'save', spec: { id: 'my-p', name: 'P', protocol: 'openai', baseUrl: 'https://example.test/v1' } }],
      ['POST', '/api/llm/provider-models', { provider: 'openai', models: ['gpt-4.1'] }],
    ];
    for (const [m, ep, b] of endpoints) {
      const rNoTok = await httpReq(port, m, ep, b, '');
      assert.equal(rNoTok.status, 401, `${m} ${ep} 无 token 必须 401`);
    }

    // 只读模式下带合法 token 也必须 403 SOUL_READONLY
    process.env.AGENT_SOUL_READONLY = '1';
    for (const [m, ep, b] of endpoints) {
      const rRo = await httpReq(port, m, ep, b, token);
      assert.equal(rRo.status, 403, `${m} ${ep} 只读模式必须 403`);
      assert.equal(rRo.json && rRo.json.code, 'SOUL_READONLY');
    }
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME; else process.env.AGENT_SOUL_HOME = prevHome;
    if (prevRo === undefined) delete process.env.AGENT_SOUL_READONLY; else process.env.AGENT_SOUL_READONLY = prevRo;
    env.srv.closeAllConnections?.();
    await new Promise((r) => env.srv.close(r));
    rmDir(env.homeDir);
  }
});

test('2. POST /api/llm/probe-models: 反 SSRF、严禁泄露全局主 Key、同源精准注入、Gemini Header-only 鉴权', async () => {
  const seenRequests = [];
  const mockUpstream = await startMockHttp((req, res) => {
    seenRequests.push({
      url: req.url,
      headers: { ...req.headers },
    });
    if (req.url === '/redirect/models') {
      res.writeHead(302, { Location: 'http://169.254.169.254/latest/meta-data/' });
      res.end();
      return;
    }
    if (req.url === '/err/v1beta/models') {
      const hdrKey = String(req.headers['x-goog-api-key'] || '');
      const fakeLeakSk = ['sk', 'leaktest123456'].join('-');
      res.writeHead(401, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ error: `bad key ${hdrKey} Authorization: Bearer ${fakeLeakSk}` }));
      return;
    }
    if (req.url === '/v1beta/models') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ models: [{ name: 'models/gemini-2.5-pro' }, { name: 'models/gemini-2.5-flash' }] }));
      return;
    }
    if (req.url === '/v1/models') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ data: [{ id: 'claude-sonnet-4-6' }] }));
      return;
    }
    if (req.url === '/models') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ data: [{ id: 'local-qwen-3' }, { id: 'local-deepseek' }] }));
      return;
    }
    res.writeHead(404);
    res.end('not found');
  });

  const prevHome = process.env.AGENT_SOUL_HOME;
  const env = createTestCoreEnv('as-pr45-probe-');
  process.env.AGENT_SOUL_HOME = env.homeDir;
  const savedRelaySecret = ['mock', 'relay', 'only', '777'].join('-');
  env.config.llm.providers['local-relay'] = {
    provider: 'local-relay',
    providerName: 'Local Relay',
    protocol: 'openai',
    baseUrl: mockUpstream.url,
    apiKey: savedRelaySecret,
    enabled: true,
    custom: true,
  };
  env.llm.reconfigure(env.config.llm);

  try {
    await new Promise((r) => env.srv.listen(0, '127.0.0.1', r));
    const port = env.srv.address().port;
    const token = fs.readFileSync(path.join(env.dataDir, 'token.txt'), 'utf8').trim();

    // A) 反 SSRF 拦截矩阵
    const ssrfUrls = [
      'http://169.254.169.254/latest/meta-data',
      'http://[::ffff:169.254.169.254]/latest',
      'http://0.0.0.0:8080',
      'http://100.100.100.200/latest/meta-data',
      'http://[fe80::1]/v1',
      'http://user:pass@127.0.0.1:' + mockUpstream.port,
      mockUpstream.url + '?key=abc',
      mockUpstream.url + '#frag',
      'file:///etc/passwd',
      `http://127.0.0.1:${port}`, // 自身端口禁止回环探测
      `http://localhost:${port}`,
    ];
    for (const badUrl of ssrfUrls) {
      const r = await httpReq(port, 'POST', '/api/llm/probe-models', { baseUrl: badUrl, protocol: 'openai' }, token);
      assert.equal(r.status, 400, `SSRF URL 必须被 400 拒绝: ${badUrl} -> got ${r.status} ${r.raw}`);
    }

    // B) redirect: 'error' 阻止重定向至云元数据
    const rRedir = await httpReq(port, 'POST', '/api/llm/probe-models', {
      baseUrl: mockUpstream.url + '/redirect',
      protocol: 'openai',
    }, token);
    assert.equal(rRedir.status, 200);
    assert.equal(rRedir.json.ok, false, '重定向必须被 redirect: error 拦断');

    // C) 绝不泄露全局 config.llm.apiKey（未指定 provider 或 provider origin 不匹配时）
    seenRequests.length = 0;
    const rNoProv = await httpReq(port, 'POST', '/api/llm/probe-models', {
      baseUrl: mockUpstream.url,
      protocol: 'openai',
    }, token);
    assert.equal(rNoProv.status, 200);
    assert.equal(rNoProv.json.ok, true);
    assert.deepEqual(rNoProv.json.models, ['local-deepseek', 'local-qwen-3']);
    assert.equal(seenRequests[0].headers.authorization, undefined, '未指定 provider 时绝不能注入全局 config.llm.apiKey');

    seenRequests.length = 0;
    const rOriginMismatch = await httpReq(port, 'POST', '/api/llm/probe-models', {
      baseUrl: mockUpstream.url,
      protocol: 'openai',
      provider: 'deepseek-official', // 已配置 origin 为 https://api.deepseek.com，与 mockUpstream 不同源
    }, token);
    assert.equal(rOriginMismatch.status, 200);
    assert.equal(seenRequests[0].headers.authorization, undefined, 'origin 不匹配时绝不能注入其他供应商或全局密钥');

    // D) 显式指定 provider 且 origin 严格匹配 → 安全注入该供应商已存密钥
    seenRequests.length = 0;
    const rMatched = await httpReq(port, 'POST', '/api/llm/probe-models', {
      baseUrl: mockUpstream.url,
      protocol: 'openai',
      provider: 'local-relay',
    }, token);
    assert.equal(rMatched.status, 200);
    assert.equal(rMatched.json.ok, true);
    assert.equal(seenRequests[0].headers.authorization, 'Bearer ' + savedRelaySecret);

    // E) Gemini 协议：密钥仅通过 x-goog-api-key 请求头发送，绝不进 URL ?key=，且响应 endpoint 与 detail 零密钥回显
    seenRequests.length = 0;
    const gemKey = ['AIza', 'MockGeminiSecretKey987654321'].join('');
    const rGem = await httpReq(port, 'POST', '/api/llm/probe-models', {
      baseUrl: mockUpstream.url,
      protocol: 'gemini',
      apiKey: gemKey,
    }, token);
    assert.equal(rGem.status, 200);
    assert.equal(rGem.json.ok, true);
    assert.deepEqual(rGem.json.models, ['gemini-2.5-flash', 'gemini-2.5-pro']);
    assert.equal(seenRequests[0].url, '/v1beta/models', 'Gemini URL 绝不能带 ?key=');
    assert.equal(seenRequests[0].headers['x-goog-api-key'], gemKey, 'Gemini 必须走 x-goog-api-key 请求头');
    assert.equal(rGem.raw.includes(gemKey), false, '响应中绝不能出现 Gemini API Key');
    assert.equal(rGem.json.endpoint.includes('?'), false, '返回 endpoint 必须不含查询串');

    // Gemini 401 错误响应中的 detail 同样必须脱敏
    const rGemErr = await httpReq(port, 'POST', '/api/llm/probe-models', {
      baseUrl: mockUpstream.url + '/err',
      protocol: 'gemini',
      apiKey: gemKey,
    }, token);
    assert.equal(rGemErr.status, 200);
    assert.equal(rGemErr.json.ok, false);
    assert.equal(rGemErr.raw.includes(gemKey), false, '错误 detail 绝不能回显 Gemini Key');
    assert.equal(rGemErr.raw.includes(['sk', 'leaktest123456'].join('-')), false, '错误 detail 必须经 safeErrorText 脱敏');
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME; else process.env.AGENT_SOUL_HOME = prevHome;
    env.srv.closeAllConnections?.();
    await new Promise((r) => env.srv.close(r));
    await mockUpstream.close();
    rmDir(env.homeDir);
  }
});

test('3. Custom Providers + Provider Models + GET /api/config 热重载标注（DPAPI 零明文落盘 + 原型污染防护 + 内置全保护 + reconfigure 热生效）', async () => {
  const dpapiVault = new Map();
  const fakeSecretStore = async (argv, stdinText) => {
    const idx = argv.indexOf('--provider');
    const prov = idx >= 0 ? argv[idx + 1] : '';
    if (argv[0] === 'set') {
      dpapiVault.set(prov, stdinText);
      return { ok: true, out: 'ok' };
    }
    if (argv[0] === 'get') {
      return dpapiVault.has(prov) ? { ok: true, out: dpapiVault.get(prov) } : { ok: false, error: 'not found' };
    }
    if (argv[0] === 'delete') {
      dpapiVault.delete(prov);
      return { ok: true, out: 'ok' };
    }
    return { ok: false, error: 'unsupported' };
  };

  const prevHome = process.env.AGENT_SOUL_HOME;
  const env = createTestCoreEnv('as-pr45-custom-', { secretStoreRunner: fakeSecretStore });
  process.env.AGENT_SOUL_HOME = env.homeDir;

  try {
    await new Promise((r) => env.srv.listen(0, '127.0.0.1', r));
    const port = env.srv.address().port;
    const token = fs.readFileSync(path.join(env.dataDir, 'token.txt'), 'utf8').trim();

    // A) GET /api/config 中 llm.* 全部准确标注 restart: false（HOT_RELOAD_GROUPS）
    const rCfg = await httpReq(port, 'GET', '/api/config');
    assert.equal(rCfg.status, 200);
    const llmGroup = rCfg.json.groups.find((g) => g.id === 'llm');
    assert.ok(llmGroup && llmGroup.fields.length > 0);
    for (const f of llmGroup.fields) {
      assert.equal(f.restart, false, `llm 字段 ${f.key} 应标注 restart: false`);
    }
    const srvGroup = rCfg.json.groups.find((g) => g.id === 'server');
    assert.ok(srvGroup && srvGroup.fields.every((f) => f.restart === true), '非热重载组仍应标注 restart: true');

    // B) 拒绝原型污染键、非法 ID 与全部内置供应商（含别名与超出旧 5 项列表的 openrouter/ollama/dashscope 等）
    for (const badId of ['__proto__', 'constructor', 'prototype', 'BadUpper', '../escape', 'openrouter', 'ollama', 'siliconflow', 'dashscope', 'claude']) {
      const rBad = await httpReq(port, 'POST', '/api/llm/custom-providers', {
        action: 'save',
        spec: { id: badId, name: 'Test', protocol: 'openai', baseUrl: 'https://relay.example.test/v1' },
      }, token);
      assert.equal(rBad.status, 400, `非法或内置 id 必须拒绝: ${badId}`);
    }

    // C) models 超上限（>200 项或单条 >160 字符）必须拒绝
    const tooMany = Array.from({ length: 201 }, (_, i) => 'm-' + i);
    const rMany = await httpReq(port, 'POST', '/api/llm/provider-models', { provider: 'openai', models: tooMany }, token);
    assert.equal(rMany.status, 400);
    const rLong = await httpReq(port, 'POST', '/api/llm/provider-models', { provider: 'openai', models: ['x'.repeat(161)] }, token);
    assert.equal(rLong.status, 400);

    // D) 新增自定义供应商：apiKey 走 DPAPI 存密（config.json 零明文！），原子写盘 + reconfigure 热生效
    const customSecret = ['mock', 'custom', 'dpapi', '45678'].join('-');
    const rSave = await httpReq(port, 'POST', '/api/llm/custom-providers', {
      action: 'save',
      spec: {
        id: 'my-relay',
        name: '自建中转',
        protocol: 'openai',
        baseUrl: 'https://relay.example.test/v1/',
        model: 'relay-pro',
        models: ['relay-pro', 'relay-lite'],
        apiKey: customSecret,
      },
    }, token);
    assert.equal(rSave.status, 200, rSave.raw);
    assert.equal(rSave.json.ok, true);
    assert.equal(rSave.json.hotReloaded, true);
    assert.equal(rSave.json.restartRequired, false);
    assert.equal(rSave.raw.includes(customSecret), false, '响应绝不能回显明文 Key');

    // 验证磁盘 config.json 零明文，只存 dpapi:my-relay 引用
    const diskRaw = fs.readFileSync(env.cfgFile, 'utf8');
    assert.equal(diskRaw.includes(customSecret), false, 'config.json 绝不能含明文 custom API Key');
    const diskObj = JSON.parse(diskRaw);
    assert.equal(diskObj.llm.providers['my-relay'].apiKey, '');
    assert.equal(diskObj.llm.providers['my-relay'].apiKeyRef, 'dpapi:my-relay');
    assert.equal(dpapiVault.get('my-relay'), customSecret);

    // 验证 LlmClient.listProviders 立即暴露 custom: true & createdAt > 0，且已解析密钥生效
    const provs = env.llm.listProviders();
    const myRelay = provs.find((p) => p.id === 'my-relay');
    assert.ok(myRelay, '热重载后 listProviders 必须立即可见 my-relay');
    assert.equal(myRelay.custom, true);
    assert.ok(myRelay.createdAt > 0);
    assert.equal(myRelay.configured, true);
    assert.equal(env.llm.providers.get('my-relay').apiKey, customSecret);
    assert.equal(env.llm.reload, undefined, 'LlmClient 不应存在重复 reload 方法');

    // E) POST /api/llm/provider-models 更新模型清单后，绝不抹掉 my-relay 的 DPAPI 密钥！
    const rModels = await httpReq(port, 'POST', '/api/llm/provider-models', {
      provider: 'my-relay',
      models: ['relay-pro', 'relay-ultra'],
    }, token);
    assert.equal(rModels.status, 200, rModels.raw);
    assert.equal(rModels.json.ok, true);
    assert.deepEqual(rModels.json.models, ['relay-pro', 'relay-ultra']);
    assert.equal(env.llm.providers.get('my-relay').apiKey, customSecret, '更新模型清单绝不能抹掉 DPAPI 密钥');
    assert.deepEqual(env.llm.providers.get('my-relay').models, ['relay-pro', 'relay-ultra']);

    // F) 删除自定义供应商：拒绝删内置预设；删除 my-relay 同步清 DPAPI 与内存
    const rDelBuiltin = await httpReq(port, 'POST', '/api/llm/custom-providers', { action: 'remove', id: 'openai' }, token);
    assert.equal(rDelBuiltin.status, 400);
    const rDel = await httpReq(port, 'POST', '/api/llm/custom-providers', { action: 'remove', id: 'my-relay' }, token);
    assert.equal(rDel.status, 200, rDel.raw);
    assert.equal(env.llm.providers.has('my-relay'), false);
    assert.equal(dpapiVault.has('my-relay'), false);
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME; else process.env.AGENT_SOUL_HOME = prevHome;
    env.srv.closeAllConnections?.();
    await new Promise((r) => env.srv.close(r));
    rmDir(env.homeDir);
  }
});

test('4. 会话归档 / 恢复 / 彻底删除 E2E：活跃回合 409 拦截、路径穿越/符号链接拒绝、双区删除与缓存失效', async () => {
  const prevHome = process.env.AGENT_SOUL_HOME;
  const activeTurns = new Map();
  const env = createTestCoreEnv('as-pr45-sess-', {
    harnessRuntime: { activeTurns },
  });
  process.env.AGENT_SOUL_HOME = env.homeDir;

  try {
    await new Promise((r) => env.srv.listen(0, '127.0.0.1', r));
    const port = env.srv.address().port;
    const token = fs.readFileSync(path.join(env.dataDir, 'token.txt'), 'utf8').trim();

    // 1) SessionStore 路径穿越与非法 ID 防护
    assert.throws(() => env.store.archive('../outside'), (e) => e && e.code === 'INVALID_SESSION_ID');
    assert.throws(() => env.store.restore('a/b'), (e) => e && e.code === 'INVALID_SESSION_ID');
    assert.throws(() => env.store.remove('..'), (e) => e && e.code === 'INVALID_SESSION_ID');

    // 符号链接防护（在支持的平台/权限下创建目录 junction/symlink；若权限受限则跳过 symlink 子断言但不影响其余断言）
    const outsideDir = makeTmpDir('as-pr45-outside-');
    fs.writeFileSync(path.join(outsideDir, 'keep.txt'), 'precious', 'utf8');
    const linkDir = path.join(env.store.root, 'sess_symlink_trap');
    let symlinkCreated = false;
    try {
      fs.symlinkSync(outsideDir, linkDir, process.platform === 'win32' ? 'junction' : 'dir');
      symlinkCreated = true;
    } catch { symlinkCreated = false; }
    if (symlinkCreated) {
      assert.throws(() => env.store.archive('sess_symlink_trap'), (e) => e && e.code === 'SYMLINK_FORBIDDEN');
      assert.throws(() => env.store.remove('sess_symlink_trap'), (e) => e && e.code === 'SYMLINK_FORBIDDEN');
      assert.equal(fs.existsSync(path.join(outsideDir, 'keep.txt')), true, '符号链接目标目录绝不可被删改');
      fs.unlinkSync(linkDir);
    }
    rmDir(outsideDir);

    // 2) 创建两个会话并写入帧（确保打开写句柄，验证 closeSession 防 Windows EBUSY）
    const s1 = env.store.create(env.homeDir, null, { id: 'sess_life_1' }).id;
    const s2 = env.store.create(env.homeDir, null, { id: 'sess_life_2' }).id;
    env.store.append(s1, FRAME.USER, { text: '会话一消息' });
    env.store.append(s2, FRAME.USER, { text: '会话二消息' });

    // 先拉一次活跃列表填热 globalThis.__sessCache
    const list0 = await httpReq(port, 'GET', '/api/sessions');
    assert.equal(list0.status, 200);
    assert.ok(list0.json.sessions.some((x) => x.id === s1));

    // 3) 活跃回合运行中 → 归档与删除必须回 409！
    activeTurns.set(s1, { startedAt: Date.now() });
    const rBusyArc = await httpReq(port, 'POST', `/api/sessions/${s1}/archive`, {}, token);
    assert.equal(rBusyArc.status, 409);
    assert.equal(rBusyArc.json.busy, true);
    const rBusyDel = await httpReq(port, 'DELETE', `/api/sessions/${s1}`, null, token);
    assert.equal(rBusyDel.status, 409);
    assert.equal(rBusyDel.json.busy, true);
    activeTurns.delete(s1);

    // 4) 归档 s1 → 活跃列表立即可见失效，?archived=1 可见且带有效 createdAt/mtime
    const rArc = await httpReq(port, 'POST', `/api/sessions/${s1}/archive`, {}, token);
    assert.equal(rArc.status, 200, rArc.raw);
    assert.equal(rArc.json.ok, true);
    assert.equal(rArc.json.archived, s1);

    const listAfterArc = await httpReq(port, 'GET', '/api/sessions');
    assert.equal(listAfterArc.json.sessions.some((x) => x.id === s1), false, '归档后 __sessCache 必须已失效');

    const arcList = await httpReq(port, 'GET', '/api/sessions?archived=1');
    assert.equal(arcList.status, 200);
    assert.equal(arcList.json.archived, true);
    const arcItem = arcList.json.sessions.find((x) => x.id === s1);
    assert.ok(arcItem, '归档箱列表必须包含 s1');
    assert.ok(arcItem.createdAt > 0, 'listArchived 必须从 header.t 解析出非 0 createdAt');
    assert.ok(arcItem.mtime > 0, 'listArchived 必须返回 mtime');
    assert.equal(arcItem.archived, true);

    // 5) 恢复 s1 → 回到活跃列表，归档箱清空
    const rRest = await httpReq(port, 'POST', `/api/sessions/${s1}/restore`, {}, token);
    assert.equal(rRest.status, 200, rRest.raw);
    assert.equal(rRest.json.restored, s1);
    const listAfterRest = await httpReq(port, 'GET', '/api/sessions');
    assert.equal(listAfterRest.json.sessions.some((x) => x.id === s1), true);

    // 6) 删除活跃区 s1（from: 'live'）与归档区 s2（先归档再删，from: 'archive'）
    const rDelLive = await httpReq(port, 'DELETE', `/api/sessions/${s1}`, null, token);
    assert.equal(rDelLive.status, 200);
    assert.equal(rDelLive.json.from, 'live');
    assert.equal(rDelLive.json.deleted, s1);

    assert.equal((await httpReq(port, 'POST', `/api/sessions/${s2}/archive`, {}, token)).status, 200);
    const rDelArc = await httpReq(port, 'DELETE', `/api/sessions/${s2}`, null, token);
    assert.equal(rDelArc.status, 200);
    assert.equal(rDelArc.json.from, 'archive');
    assert.equal(rDelArc.json.deleted, s2);
    assert.equal((await httpReq(port, 'GET', '/api/sessions?archived=1')).json.sessions.length, 0);
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME; else process.env.AGENT_SOUL_HOME = prevHome;
    env.srv.closeAllConnections?.();
    await new Promise((r) => env.srv.close(r));
    rmDir(env.homeDir);
  }
});

test('5. /api/turn 图片魔数校验 + 双分支透传 latestImages + context-manager 最新图保留/去重/检查点摘要/指纹加速', async () => {
  // 5a. parseImages 纯函数校验：4 种合法魔数（含空白换行与 data: 前缀）放行；伪造 MIME / 超张数 / 超单张 4MB / 超总量 12MB 显式拒
  const ok4 = parseImages([
    { mediaType: 'image/png', data: '  ' + PNG_B64.slice(0, 8) + '\n' + PNG_B64.slice(8) + '  ' },
    { mediaType: 'image/jpeg', data: 'data:image/jpeg;base64,' + JPEG_B64 },
    { mediaType: 'image/gif', data: GIF_B64 },
    { mediaType: 'image/webp', data: WEBP_B64 },
  ]);
  assert.equal(ok4.ok, true);
  assert.equal(ok4.images.length, 4);

  // 伪造 MIME（文本冒充 PNG、JPEG 冒充 PNG）→ 显式拒
  assert.equal(parseImages([{ mediaType: 'image/png', data: TEXT_FAKE_B64 }]).ok, false);
  assert.equal(parseImages([{ mediaType: 'image/png', data: JPEG_B64 }]).ok, false);
  // 超过 6 张 → 显式拒
  assert.equal(parseImages(Array.from({ length: 7 }, () => ({ mediaType: 'image/png', data: PNG_B64 }))).ok, false);
  // 单张超过 4MB 解码 → 显式拒
  const bigPng = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.alloc(4 * 1024 * 1024)]);
  assert.equal(parseImages([{ mediaType: 'image/png', data: bigPng.toString('base64') }]).ok, false);
  // 总解码超过 12MB（4 张 × 3.5MB = 14MB > 12MB）→ 显式拒
  const medPng = Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), Buffer.alloc(3.5 * 1024 * 1024)]).toString('base64');
  assert.equal(parseImages([
    { mediaType: 'image/png', data: medPng },
    { mediaType: 'image/png', data: medPng },
    { mediaType: 'image/png', data: medPng },
    { mediaType: 'image/png', data: medPng },
  ]).ok, false);

  // 5b. HTTP /api/turn：坏图回 400；好图在 harnessRuntime 与 loop.turn 双分支都透传 latestImages
  const seenFallbackOpts = [];
  const prevHome = process.env.AGENT_SOUL_HOME;
  const envFallback = createTestCoreEnv('as-pr45-img-fb-', {
    harnessRuntime: null,
    loopOverride: {
      llm: new LlmClient({ protocol: 'openai', provider: 'deepseek-official', apiKey: 'mock-k' }),
      async turn(_sid, _onEv, opts) {
        seenFallbackOpts.push(opts);
        return { text: 'saw image', steps: 1 };
      },
    },
  });
  process.env.AGENT_SOUL_HOME = envFallback.homeDir;
  try {
    await new Promise((r) => envFallback.srv.listen(0, '127.0.0.1', r));
    const port = envFallback.srv.address().port;
    const token = fs.readFileSync(path.join(envFallback.dataDir, 'token.txt'), 'utf8').trim();
    const sid = envFallback.store.create(envFallback.homeDir, null, { id: 'sess_img_fb' }).id;

    // 伪造图片 → 400（绝不静默丢弃！）
    const rBad = await httpReq(port, 'POST', '/api/turn', {
      sessionId: sid,
      text: '看看图',
      images: [{ mediaType: 'image/png', data: TEXT_FAKE_B64 }],
    }, token);
    assert.equal(rBad.status, 400);
    assert.equal(rBad.json.ok, false);

    // 合法图片 → loop.turn fallback 分支必须收到 latestImages，且帧里落盘 images
    const rGood = await httpReq(port, 'POST', '/api/turn', {
      sessionId: sid,
      text: '',
      images: [{ mediaType: 'image/png', data: PNG_B64 }],
    }, token);
    assert.equal(rGood.status, 200);
    assert.equal(seenFallbackOpts.length, 1);
    assert.equal(seenFallbackOpts[0].latestImages.length, 1);
    assert.equal(seenFallbackOpts[0].latestImages[0].mediaType, 'image/png');
    const savedFrames = envFallback.store.load(sid).frames;
    const userFr = savedFrames.find((f) => f.type === FRAME.USER);
    assert.ok(userFr && Array.isArray(userFr.images) && userFr.images.length === 1);
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME; else process.env.AGENT_SOUL_HOME = prevHome;
    envFallback.srv.closeAllConnections?.();
    await new Promise((r) => envFallback.srv.close(r));
    rmDir(envFallback.homeDir);
  }

  // harnessRuntime 分支同样验证透传 turnOpts.latestImages
  const seenHarnessOpts = [];
  const envHarness = createTestCoreEnv('as-pr45-img-hr-', {
    harnessRuntime: {
      activeTurns: new Map(),
      async runTurn(_sid, _input, opts) {
        seenHarnessOpts.push(opts);
        return { text: 'ok', steps: 1 };
      },
    },
  });
  process.env.AGENT_SOUL_HOME = envHarness.homeDir;
  try {
    await new Promise((r) => envHarness.srv.listen(0, '127.0.0.1', r));
    const port = envHarness.srv.address().port;
    const token = fs.readFileSync(path.join(envHarness.dataDir, 'token.txt'), 'utf8').trim();
    const sid = envHarness.store.create(envHarness.homeDir, null, { id: 'sess_img_hr' }).id;
    const rHr = await httpReq(port, 'POST', '/api/turn', {
      sessionId: sid,
      text: '图二',
      images: [{ mediaType: 'image/jpeg', data: JPEG_B64 }],
    }, token);
    assert.equal(rHr.status, 200);
    assert.equal(seenHarnessOpts.length, 1);
    assert.equal(seenHarnessOpts[0].turnOpts.latestImages.length, 1);
    assert.equal(seenHarnessOpts[0].turnOpts.latestImages[0].mediaType, 'image/jpeg');
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME; else process.env.AGENT_SOUL_HOME = prevHome;
    envHarness.srv.closeAllConnections?.();
    await new Promise((r) => envHarness.srv.close(r));
    rmDir(envHarness.homeDir);
  }

  // 5c. context-manager：无 seq 时按数组下标仅保留最近一条带图帧、传 latestImages 丢弃旧图、image+image_url 去重、摘要与指纹加速
  const framesNoSeq = [
    { type: FRAME.USER, text: '第一轮老图', images: [{ mediaType: 'image/png', data: 'OLD_IMG_A' }] },
    { type: FRAME.ASSISTANT, text: '收到老图' },
    { type: FRAME.USER, text: '第二轮两张图', images: [{ mediaType: 'image/png', data: 'NEW_IMG_1' }, { mediaType: 'image/jpeg', data: 'NEW_IMG_2' }] },
    { type: FRAME.ASSISTANT, text: '收到新图' },
    { type: FRAME.USER, text: '第三轮纯文字追问' },
  ];
  const dHist = framesToDialogWithMeta(framesNoSeq, { stickyImagesUntilEpoch: false }).messages;
  assert.equal(dHist[0].content, '第一轮老图', '关闭图片粘滞时旧帧仅保留原文字');
  assert.equal(Array.isArray(dHist[2].content), true, '最新带图帧（无 seq 时按数组下标）必须保留全部图片');
  const keptImgs = dHist[2].content.filter((b) => b.type === 'image');
  assert.equal(keptImgs.length, 2);
  assert.equal(keptImgs[0].data, 'NEW_IMG_1');
  assert.equal(keptImgs[1].data, 'NEW_IMG_2');

  // 当本轮显式传 latestImages 时：丢弃历史帧旧图，只在最新用户消息挂载本轮 latestImages
  const dLatest = framesToDialogWithMeta(framesNoSeq, {
    stickyImagesUntilEpoch: false,
    latestImages: [{ type: 'image', mediaType: 'image/webp', data: 'CURRENT_IMG' }],
  }).messages;
  assert.equal(dLatest[0].content, '第一轮老图');
  assert.equal(dLatest[2].content, '第二轮两张图', '关闭图片粘滞并传入 latestImages 时旧帧仅保留原文字');
  assert.equal(Array.isArray(dLatest[4].content), true);
  assert.deepEqual(
    dLatest[4].content.filter((b) => b.type === 'image').map((b) => b.data),
    ['CURRENT_IMG'],
  );
  const sticky = framesToDialogWithMeta(framesNoSeq, {
    latestImages: [{ type: 'image', mediaType: 'image/webp', data: 'CURRENT_IMG' }],
  }).messages;
  assert.deepEqual([sticky[0], sticky[2], sticky[4]].map((m) => m.content), [
    [{ type: 'text', text: '第一轮老图' }, { type: 'image', mediaType: 'image/png', data: 'OLD_IMG_A' }],
    [{ type: 'text', text: '第二轮两张图' }, { type: 'image', mediaType: 'image/png', data: 'NEW_IMG_1' }, { type: 'image', mediaType: 'image/jpeg', data: 'NEW_IMG_2' }],
    [{ type: 'text', text: '第三轮纯文字追问' }, { type: 'image', mediaType: 'image/webp', data: 'CURRENT_IMG' }],
  ]);

  // image_url 去重校验
  const framesImgUrl = [
    { type: FRAME.USER, seq: 1, text: '看这张链接图', images: [{ type: 'image_url', image_url: { url: 'data:image/png;base64,' + PNG_B64 } }] },
  ];
  const dUrlOnly = framesToDialogWithMeta(framesImgUrl).messages;
  assert.equal(dUrlOnly[0].content.filter((b) => b.type === 'image_url').length, 1);

  // buildCheckpointSummaryText 对纯图片用户帧记录 [附带 N 张图片]
  const summaryText = buildCheckpointSummaryText({
    sessionId: 'sess_img_sum',
    frames: [
      { seq: 1, type: FRAME.USER, text: '', images: [{ mediaType: 'image/png', data: PNG_B64 }, { mediaType: 'image/jpeg', data: JPEG_B64 }] },
      { seq: 2, type: FRAME.ASSISTANT, text: '已分析两张图' },
    ],
  });
  assert.ok(summaryText.includes('[附带 2 张图片]'), '检查点摘要必须记录纯图片帧数量');

  // computePrefixFingerprint：大 base64 确定性哈希且能精确感知 1 字节变化
  const hugeA = 'A'.repeat(200_000);
  const hugeB = 'A'.repeat(199_999) + 'B';
  const fpA1 = computePrefixFingerprint([{ role: 'user', content: [{ type: 'text', text: 'hi' }, { type: 'image', mediaType: 'image/png', data: hugeA }] }]);
  const fpA2 = computePrefixFingerprint([{ role: 'user', content: [{ type: 'text', text: 'hi' }, { type: 'image', mediaType: 'image/png', data: hugeA }] }]);
  const fpB = computePrefixFingerprint([{ role: 'user', content: [{ type: 'text', text: 'hi' }, { type: 'image', mediaType: 'image/png', data: hugeB }] }]);
  assert.equal(fpA1.fullHash, fpA2.fullHash, '相同大图的指纹必须逐字节一致');
  assert.notEqual(fpA1.fullHash, fpB.fullHash, '大图改动 1 字节必须改变指纹');
});
