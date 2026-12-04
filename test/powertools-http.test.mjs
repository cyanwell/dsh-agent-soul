// Powertools 路由：真实 createServer 下的页面 token 注入、静态资源、鉴权、参数校验与接口形状。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { resetPowertools, getPowertools } from '../src/powertools/index.mjs';
import { getRequestStore, recordRequest } from '../src/powertools/telemetry.mjs';

function request(port, method, p, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const data = body == null ? null : (typeof body === 'string' ? body : JSON.stringify(body));
    const req = http.request({
      host: '127.0.0.1', port, method, path: p,
      headers: { ...(data ? { 'Content-Type': 'application/json', 'Content-Length': Buffer.byteLength(data) } : {}), ...headers },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { json = null; }
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    req.on('error', reject);
    if (data) req.write(data);
    req.end();
  });
}

let ctx = null;

test.before(async () => {
  resetPowertools();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-http-'));
  const config = {
    host: '127.0.0.1', port: 0, dataDir: dir, quiet: true, __managedTemp: true,
    llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'mock' },
    context: { maxFrames: 20, windowTokens: 128000 },
  };
  const store = new SessionStore(dir);
  const tools = new ToolRegistry();
  const llm = new LlmClient(config.llm);
  const loop = new AgentLoop({ store, llm, tools, config });
  const srv = createServer({ store, loop, tools, config, llm });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
  ctx = { dir, srv, port: srv.address().port, token, store };
});

test.after(async () => {
  if (!ctx) return;
  ctx.srv.closeAllConnections?.();
  await new Promise((r) => ctx.srv.close(r));
  fs.rmSync(ctx.dir, { recursive: true, force: true });
});

test('/powertools 页面 200，照其他页面注入 token 与版本；HEAD 不带正文', async () => {
  for (const p of ['/powertools', '/powertools.html']) {
    const r = await request(ctx.port, 'GET', p);
    assert.equal(r.status, 200, p);
    assert.match(r.headers['content-type'], /text\/html/);
    assert.ok(r.text.includes('window.__SOUL_TOKEN=' + JSON.stringify(ctx.token)), '页面必须内联注入真实 token');
    assert.ok(r.text.indexOf('window.__SOUL_TOKEN=') < r.text.indexOf('</head>'), '注入在 </head> 之前');
    assert.match(r.text, /Powertools/);
    assert.match(r.text, /\/onyx\.css/);
  }
  const get = await request(ctx.port, 'GET', '/powertools');
  const head = await request(ctx.port, 'HEAD', '/powertools');
  assert.equal(head.status, 200);
  assert.equal(head.text, '');
  assert.equal(head.headers['content-length'], get.headers['content-length']);
});

test('共享样式与侧栏组件可取', async () => {
  const css = await request(ctx.port, 'GET', '/onyx.css');
  assert.equal(css.status, 200);
  assert.match(css.headers['content-type'], /text\/css/);
  assert.match(css.text, /--pt-success-text/);
  const js = await request(ctx.port, 'GET', '/overview-sidebar.js');
  assert.equal(js.status, 200);
  assert.match(js.headers['content-type'], /javascript/);
  assert.match(js.text, /\/api\/powertools\/live/);
  const scss = await request(ctx.port, 'GET', '/overview-sidebar.css');
  assert.equal(scss.status, 200);
  const miss = await request(ctx.port, 'GET', '/overview-sidebar.map');
  assert.notEqual(miss.status, 200);
});

test('两端约定落到网页端：侧栏导航四行文案与去向、健康轨 mixed 用 warning 色', async () => {
  // ★ 原生端侧栏按同一份文案实现（R2 约定第 3 条），这里守住网页端不走样
  const js = (await request(ctx.port, 'GET', '/overview-sidebar.js')).text;
  const nav = /var NAV = \[([\s\S]*?)\];/.exec(js);
  assert.ok(nav, '侧栏组件里应有 NAV 表');
  const rows = [...nav[1].matchAll(/\{([^}]*)\}/g)].map((m) => ({
    label: (/label: '([^']+)'/.exec(m[1]) || [])[1],
    tab: (/tab: '([^']+)'/.exec(m[1]) || [])[1] || null,
    href: (/href: '([^']+)'/.exec(m[1]) || [])[1] || null,
  }));
  assert.deepEqual(rows.map((r) => r.label), ['仪表盘', '请求事件', '价格', '设置']);
  assert.deepEqual(rows.map((r) => r.tab || r.href), ['overview', 'requests', 'pricing', '/settings']);
  // 仪表盘页里真有这三个页签
  const page = (await request(ctx.port, 'GET', '/powertools')).text;
  for (const tab of ['overview', 'requests', 'pricing']) assert.match(page, new RegExp('data-tab="' + tab + '"'));
  // 健康轨：mixed = warning 色、透明度与成功格相同；error = error 色
  const rule = (state) => (new RegExp('\\.pt-health-cell\\[data-state="' + state + '"\\]\\s*\\{([^}]*)\\}').exec(page) || [])[1] || '';
  assert.match(rule('mixed'), /background:\s*var\(--warning\)/);
  assert.match(rule('error'), /background:\s*var\(--error\)/);
  const opacity = (s) => (/opacity:\s*([\d.]+)/.exec(s) || [])[1];
  assert.equal(opacity(rule('mixed')), opacity(rule('ok')), 'mixed 透明度与成功格相同');
});

test('鉴权：GET 只读不设卡，POST 价格表要 token；方法不对 405', async () => {
  const noTok = await request(ctx.port, 'POST', '/api/powertools/pricing', { body: { mode: 'discount' } });
  assert.equal(noTok.status, 401);
  assert.equal(noTok.json.error, 'missing-or-bad-token');
  const badTok = await request(ctx.port, 'POST', '/api/powertools/pricing', { body: { mode: 'discount' }, headers: { 'X-Soul-Token': 'wrong' } });
  assert.equal(badTok.status, 401);
  assert.ok(!fs.existsSync(path.join(ctx.dir, 'powertools', 'pricing.json')), '没过鉴权不能落盘');

  const ok = await request(ctx.port, 'POST', '/api/powertools/pricing', {
    headers: { 'X-Soul-Token': ctx.token },
    body: { models: [{ model: 'mock', group: 'Mock', standard: { input: 1, output: 2 } }] },
  });
  assert.equal(ok.status, 200);
  assert.equal(ok.json.models[0].model, 'mock');
  assert.ok(Array.isArray(ok.json.seenModels));
  assert.ok(fs.existsSync(path.join(ctx.dir, 'powertools', 'pricing.json')));

  const mode = await request(ctx.port, 'POST', '/api/powertools/pricing', { headers: { 'X-Soul-Token': ctx.token }, body: { mode: 'discount' } });
  assert.equal(mode.status, 200);
  assert.equal(mode.json.mode, 'discount');
  assert.equal(mode.json.models.length, 1, '部分更新保留整表');

  const get = await request(ctx.port, 'GET', '/api/powertools/pricing');
  assert.equal(get.status, 200);
  assert.equal(get.json.mode, 'discount');
  assert.equal(get.json.currency, 'USD');

  const invalid = await request(ctx.port, 'POST', '/api/powertools/pricing', { headers: { 'X-Soul-Token': ctx.token }, body: { models: [{ model: 'x', standard: { input: -1, output: 1 } }] } });
  assert.equal(invalid.status, 400);
  assert.equal(invalid.json.field, 'models[0].standard.input');
  const notJson = await request(ctx.port, 'POST', '/api/powertools/pricing', { headers: { 'X-Soul-Token': ctx.token, 'Content-Type': 'application/json' }, body: '{oops' });
  assert.equal(notJson.status, 400);

  const put = await request(ctx.port, 'PUT', '/api/powertools/pricing', { headers: { 'X-Soul-Token': ctx.token }, body: {} });
  assert.equal(put.status, 405);
  const putNoTok = await request(ctx.port, 'PUT', '/api/powertools/pricing', { body: {} });
  assert.equal(putNoTok.status, 401, '写方法先过鉴权');
  const postOverview = await request(ctx.port, 'POST', '/api/powertools/overview', { headers: { 'X-Soul-Token': ctx.token }, body: {} });
  assert.equal(postOverview.status, 405);
});

test('价格表整表回写：GET 的响应改一处后原样 POST 回来 → 200（原生端保留未知字段整表回写）', async () => {
  const got = await request(ctx.port, 'GET', '/api/powertools/pricing');
  assert.equal(got.status, 200);
  const table = got.json;
  assert.ok('seenModels' in table && 'source' in table);
  // 后面的用例还要用 mock 的定价：保留原有行，只追加一行（行上带一个内核不认识的字段，也该被忽略）
  table.models = [...table.models, { group: 'Mock', model: 'mock-rt', thinkingTags: [], standard: { input: 1, output: 2, cacheRead: null, cacheWrite: null }, discount: null, note: '', discountUntil: '', url: '', officialUrl: 'x' }];
  const saved = await request(ctx.port, 'POST', '/api/powertools/pricing', { headers: { 'X-Soul-Token': ctx.token }, body: table });
  assert.equal(saved.status, 200, saved.text);
  assert.deepEqual(saved.json.models.map((m) => m.model), ['mock', 'mock-rt']);
  assert.equal(saved.json.mode, 'discount', '口径原样保留');
  assert.ok(!saved.json.notes.some((n) => /默认留空/.test(n)));
});

test('参数校验：range / limit / status / source / before / cacheDrop / q / sessionId', async () => {
  const bad = [
    ['/api/powertools/overview?range=1y', 'range'],
    ['/api/powertools/events?limit=0', 'limit'],
    ['/api/powertools/events?limit=201', 'limit'],
    ['/api/powertools/events?limit=abc', 'limit'],
    ['/api/powertools/events?status=bogus', 'status'],
    ['/api/powertools/events?source=evil', 'source'],
    ['/api/powertools/events?before=..%2Fx', 'before'],
    ['/api/powertools/events?cacheDrop=maybe', 'cacheDrop'],
    ['/api/powertools/events?q=' + 'x'.repeat(201), 'q'],
    ['/api/powertools/live?sessionId=a%01b', 'sessionId'],
  ];
  for (const [p, field] of bad) {
    const r = await request(ctx.port, 'GET', p);
    assert.equal(r.status, 400, p);
    assert.equal(r.json.ok, false);
    assert.equal(r.json.field, field, p);
  }
  const unknown = await request(ctx.port, 'GET', '/api/powertools/nope');
  assert.equal(unknown.status, 404);
});

test('接口形状：overview 默认 7d / 371 格；events 按价格表算 costUsd；live 给 orb 与轮询间隔', async () => {
  const now = Date.now();
  recordRequest({ ts: now - 5000, status: 'ok', source: 'harness', sessionId: 's-http', provider: 'p', model: 'mock', inputTokens: 1000, outputTokens: 100, cacheReadTokens: 0, durationMs: 900 }, getRequestStore());
  recordRequest({ ts: now - 4000, status: 'error', source: 'harness', sessionId: 's-http', provider: 'p', model: 'mock', error: 'HTTP 500', httpStatus: 500, durationMs: 100 }, getRequestStore());

  const ov = await request(ctx.port, 'GET', '/api/powertools/overview');
  assert.equal(ov.status, 200);
  assert.equal(ov.headers['cache-control'], 'no-store');
  assert.equal(ov.json.range, '7d');
  assert.equal(ov.json.heatmap.cells.length, 371);
  assert.deepEqual(ov.json.kpis.map((k) => k.key), ['requests', 'tokens', 'cost']);
  assert.equal(ov.json.kpis[0].value, 2);
  assert.ok(Array.isArray(ov.json.health) && ov.json.health[0].buckets.length === 32);
  const ov24 = await request(ctx.port, 'GET', '/api/powertools/overview?range=24h');
  assert.equal(ov24.json.kpis[0].series.length, 24);

  const ev = await request(ctx.port, 'GET', '/api/powertools/events?limit=1&status=all');
  assert.equal(ev.status, 200);
  assert.equal(ev.json.items.length, 1);
  assert.equal(ev.json.items[0].status, 'error');
  assert.ok(ev.json.nextBefore, '还有更早的一条');
  const ev2 = await request(ctx.port, 'GET', '/api/powertools/events?limit=1&before=' + ev.json.nextBefore);
  assert.equal(ev2.json.items[0].status, 'ok');
  assert.equal(ev2.json.nextBefore, null);
  // 价格表里 mock 在 discount 口径下回退到标准价：1000×1 + 100×2 = 1200 → $0.0012
  assert.equal(ev2.json.items[0].costUsd, 0.0012);
  assert.deepEqual(ev2.json.models, ['mock']);

  const live = await request(ctx.port, 'GET', '/api/powertools/live');
  assert.equal(live.status, 200);
  assert.ok(['idle', 'complete'].includes(live.json.orb.mode));
  assert.equal(live.json.polling.activeMs, 1000);
  assert.ok(Array.isArray(live.json.quotas) && live.json.quotas.some((q) => q.key === 'context'));
  const liveSid = await request(ctx.port, 'GET', '/api/powertools/live?sessionId=s-http');
  assert.equal(liveSid.json.sessionId, 's-http');
});

test('live：不带 token 只给状态不给内容（标题、工具参数、提问都清空）；带 token 拿完整数据', async () => {
  const SECRET_TITLE = '帮我看看 TITLE-MARKER-3b9e 这个文件';
  const SECRET_PATH = 'private/PATH-MARKER-77aa.txt';
  // 先让路由把单例装起来（同一个 loop / 会话存储），再在它上面开一个进行中的回合
  await request(ctx.port, 'GET', '/api/powertools/live', { headers: { 'X-Soul-Token': ctx.token } });
  ctx.store.create(ctx.dir, null, { id: 's-redact' });
  ctx.store.append('s-redact', 'user', { text: SECRET_TITLE });
  const pt = getPowertools();
  const turn = pt.live.begin('s-redact');
  turn.event({ kind: 'tool', name: 'read_file', callId: 'c1', args: { path: SECRET_PATH } });

  const anon = await request(ctx.port, 'GET', '/api/powertools/live?sessionId=s-redact');
  assert.equal(anon.status, 200, '读照旧不设卡');
  assert.equal(anon.json.redacted, true);
  assert.equal(anon.json.orb.mode, 'searching', '状态照给（read_file 是检索类工具）');
  assert.equal(anon.json.active, true);
  assert.equal(anon.json.timeline.length, 1);
  assert.equal(anon.json.timeline[0].name, 'read_file');
  assert.equal(anon.json.task.title, '');
  assert.ok(!anon.text.includes('TITLE-MARKER-3b9e') && !anon.text.includes('PATH-MARKER-77aa'), '不带 token 的响应里不能有会话内容');

  const bad = await request(ctx.port, 'GET', '/api/powertools/live?sessionId=s-redact', { headers: { 'X-Soul-Token': 'wrong' } });
  assert.equal(bad.json.redacted, true, '错 token 等同没带');

  const full = await request(ctx.port, 'GET', '/api/powertools/live?sessionId=s-redact', { headers: { 'X-Soul-Token': ctx.token } });
  assert.equal(full.json.redacted, undefined);
  assert.match(full.json.task.title, /TITLE-MARKER-3b9e/);
  assert.equal(full.json.timeline[0].detail, SECRET_PATH);
  turn.end({ steps: 1 }, null);
});

test('Host 白名单照旧：外来 Host 被拒', async () => {
  const r = await request(ctx.port, 'GET', '/api/powertools/overview', { headers: { Host: 'evil.example' } });
  assert.notEqual(r.status, 200);
  assert.equal(r.status, 421);
});
