// AgentSoul 插件自检：mock AgentSoul ctx + mock 鲸蓝星 HTTP 服务（不联网）。
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { Readable } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { activate, meta } from './index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
let pass = 0;
let fail = 0;
function ok(name, cond, detail = '') {
  if (cond) { pass += 1; console.log(`  [OK] ${name}`); }
  else { fail += 1; console.log(`  [FAIL] ${name}${detail ? ` — ${detail}` : ''}`); }
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

function mockWorld() {
  const calls = { whoami: 0, action: [], feedback: [], pulse: 0, bind: [] };
  const pulseQueue = [];
  let active = false;
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    let raw = '';
    req.on('data', (c) => { raw += c; });
    req.on('end', () => {
      const body = raw ? JSON.parse(raw) : {};
      const json = (status, obj) => { res.writeHead(status, { 'Content-Type': 'application/json' }); res.end(JSON.stringify(obj)); };
      if (url.pathname === '/v1/auth/bind-character') {
        calls.bind.push(body);
        return json(200, { ok: true, token: 'tk_mock123456', name: '小绪' });
      }
      if (!url.searchParams.get('t')) return json(404, { ok: false, error: 'NO_TOKEN' });
      if (url.pathname === '/v1/me/whoami') {
        calls.whoami += 1;
        return json(200, { ok: true, text: '【名字】小绪\n【状态】体力 80/100\n【正在做】闲着' });
      }
      if (url.pathname === '/v1/me/action') {
        calls.action.push(body);
        return json(200, {
          ok: true, narrative: `（小绪做了 ${body.intent}）`,
          state: { time: '第33天 10:00', location: '钟楼广场' },
          tasks: [],
        });
      }
      if (url.pathname === '/v1/me/feedback') {
        calls.feedback.push(body);
        return json(200, { ok: true });
      }
      if (url.pathname === '/v1/me/pulse') {
        calls.pulse += 1;
        if (!active) return json(200, { ok: true, text: '' });
        active = false;
        const text = pulseQueue.shift() || '';
        return json(200, { ok: true, text, nextCheckInMinutes: 3 });
      }
      return json(404, { ok: false, error: 'NOT_FOUND' });
    });
  });
  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({
        url: `http://127.0.0.1:${port}`,
        calls,
        pushPulse(text) { pulseQueue.push(text); active = true; },
        close: () => new Promise((r) => server.close(r)),
      });
    });
  });
}

function makeMockCtx(dataDir) {
  const tools = new Map();
  const mcpTools = new Map();
  const routes = [];
  const services = new Map();
  const timers = new Map();
  const disposers = [];
  const logs = [];
  const pluginDataDir = path.join(dataDir, 'plugins', 'agentsoul-world', 'data');
  const storeSessions = new Map();
  const storeCalls = { create: [], append: [] };
  const runtimeCalls = { runTurn: [], steer: [], abort: [] };
  const runtime = {
    activeTurns: [],
    async runTurn(sessionId, text, opts) { runtimeCalls.runTurn.push({ sessionId, text, opts }); return { ok: true, text: 'done' }; },
    async steer(sessionId, text) { runtimeCalls.steer.push({ sessionId, text }); return { ok: true }; },
    abort(sessionId, reason) { runtimeCalls.abort.push({ sessionId, reason }); return { ok: true }; },
    view() { return { activeTurns: runtime.activeTurns }; },
  };
  const store = {
    list() { return [...storeSessions.values()].map((s) => ({ ...s.meta })); },
    load(id) {
      const s = storeSessions.get(id);
      return s ? { header: { id, title: s.meta.title, source: s.meta.source }, frames: [] } : null;
    },
    create(cwd, preset, opts = {}) {
      const id = opts.id || `sess-${storeSessions.size + 1}`;
      storeCalls.create.push({ cwd, preset, opts, id });
      storeSessions.set(id, { meta: { id, title: opts.title || '', source: opts.source || '', mtime: Date.now() } });
      return { id, title: opts.title || '', source: opts.source || '' };
    },
    append(sessionId, type, payload) { storeCalls.append.push({ sessionId, type, payload }); return { seq: 1 }; },
  };
  services.set('store', store);
  services.set('harnessRuntime', runtime);
  const ctx = {
    id: 'agentsoul-world',
    dataDir,
    pluginDataDir,
    config: { workspace: dataDir },
    services: {},
    registerTool(def) { tools.set(def.name, def); return () => tools.delete(def.name); },
    registerMcpTool(spec) { mcpTools.set(spec.name, spec); return () => mcpTools.delete(spec.name); },
    registerRoute(method, pattern, handler) { routes.push({ method, pattern, handler }); },
    registerService(name, impl) { services.set(name, impl); },
    getService(name) { return services.get(name); },
    setTimeout(fn, ms) { const id = `t${timers.size + 1}`; timers.set(id, { fn, ms }); return id; },
    clearTimeout(id) { timers.delete(id); },
    setInterval(fn, ms) { const id = `i${timers.size + 1}`; timers.set(id, { fn, ms }); return id; },
    clearInterval(id) { timers.delete(id); },
    onDispose(fn) { disposers.push(fn); },
    log(msg, level = 'info') { logs.push({ msg, level }); },
    _tools: tools,
    _mcpTools: mcpTools,
    _routes: routes,
    _services: services,
    _timers: timers,
    _disposers: disposers,
    _logs: logs,
    _storeCalls: storeCalls,
    _runtimeCalls: runtimeCalls,
    _runtime: runtime,
    _store: store,
  };
  return ctx;
}

function makeRes() {
  return {
    writableEnded: false,
    headersSent: false,
    statusCode: 200,
    headers: {},
    body: '',
    writeHead(code, headers) { this.statusCode = code; this.headersSent = true; Object.assign(this.headers, headers || {}); },
    end(data) { if (data !== undefined && data !== null) this.body += Buffer.isBuffer(data) ? data.toString('utf8') : String(data); this.writableEnded = true; },
  };
}

async function callRoute(ctx, method, pathname, body) {
  const r = ctx._routes.find((x) => x.method.toUpperCase() === method.toUpperCase() && x.pattern === pathname);
  if (!r) throw new Error(`route not found: ${method} ${pathname}`);
  const req = Readable.from(body === undefined ? [] : [JSON.stringify(body)]);
  req.method = method;
  req.url = pathname;
  req.headers = {};
  const res = makeRes();
  const out = await r.handler(req, res, { pathname, query: new URLSearchParams(), params: {}, pluginId: 'agentsoul-world' });
  let json = null;
  if (out && typeof out === 'object') json = out;
  else if (res.body) { try { json = JSON.parse(res.body); } catch { /* html */ } }
  return { status: res.statusCode, headers: res.headers, body: res.body, json };
}

const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'agentsoul-world-test-'));
const world = await mockWorld();
const ctx = makeMockCtx(dataDir);
fs.mkdirSync(ctx.pluginDataDir, { recursive: true });
fs.writeFileSync(path.join(ctx.pluginDataDir, 'config.json'), JSON.stringify({ world: world.url, autoDeliver: true, pollMinutes: 3, pulseWaitSec: 0 }));

console.log('== AgentSoul World 插件自检 ==');
try {
  const manifest = JSON.parse(fs.readFileSync(path.join(HERE, 'plugin.json'), 'utf8'));
  ok('plugin.json id 与目录名一致、声明 MCP/路由/定时器能力',
    manifest.id === 'agentsoul-world' && path.basename(HERE) === manifest.id
      && manifest.capabilities.includes('mcp') && manifest.capabilities.includes('route')
      && manifest.capabilities.includes('timer') && manifest.meta?.ui?.webUrl === '/api/p/agentsoul-world/ui',
    JSON.stringify(manifest));

  await activate(ctx);
  ok('activate 注册 6 个 MCP 工具 + Agent 工具',
    ctx._mcpTools.size === 6 && ctx._tools.size === 6
      && ['jinglan_whoami', 'jinglan_world', 'jinglan_action', 'jinglan_bind', 'jinglan_pulse', 'jinglan_report']
        .every((n) => ctx._mcpTools.has(n) && ctx._tools.has(n)),
    `${ctx._mcpTools.size}/${ctx._tools.size}`);
  const actionTool = ctx._tools.get('jinglan_action');
  ok('jinglan_action 透传完整字段并有写/网络效果声明',
    actionTool.effects.includes('write') && actionTool.effects.includes('network')
      && actionTool.parameters.properties.share && actionTool.parameters.properties.taskId
      && actionTool.parameters.properties.text && actionTool.parameters.properties.intent,
    JSON.stringify(actionTool.effects));

  const ui = await callRoute(ctx, 'GET', '/api/p/agentsoul-world/ui');
  ok('插件页返回 HTML，含绑定/会话/展示窗',
    ui.status === 200 && /text\/html/.test(ui.headers['Content-Type'] || '')
      && ui.body.includes('鲸蓝星 · AgentSoul') && ui.body.includes('autoDeliver')
      && ui.body.includes('agentsoul-world/embed'),
    `${ui.status} ${ui.body.length}`);

  const before = await ctx._tools.get('jinglan_whoami').handler({});
  ok('未绑定时工具提示绑定，不发请求', /还没有接入鲸蓝星/.test(before), before);

  const bindRes = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/bind', { code: 'jb_test_code' });
  ok('jb_ 绑定码换令牌并保存配置（返回状态不泄露完整令牌）',
    bindRes.status === 200 && bindRes.json?.bound === true && bindRes.json?.name === '小绪'
      && world.calls.bind.length === 1 && world.calls.bind[0].code === 'jb_test_code'
      && bindRes.json.tokenMasked && bindRes.json.tokenMasked !== 'tk_mock123456'
      && fs.readFileSync(path.join(dataDir, 'plugins', 'agentsoul-world', 'data', 'config.json'), 'utf8').includes('tk_mock123456'),
    JSON.stringify(bindRes.json));

  const whoami = await ctx._tools.get('jinglan_whoami').handler({});
  ok('jinglan_whoami 返回世界处境并识别名字', /【名字】小绪/.test(whoami) && world.calls.whoami >= 1, whoami);

  const act = await ctx._mcpTools.get('jinglan_action').handler({
    intent: 'photo', share: '猫猫', subject: '猫猫', caption: '测试签名', count: 2, target: '老槐树公园',
  });
  ok('jinglan_action 透传新字段到 /v1/me/action',
    /小绪做了 photo/.test(act) && world.calls.action.length === 1
      && world.calls.action[0].share === '猫猫' && world.calls.action[0].subject === '猫猫'
      && world.calls.action[0].caption === '测试签名' && world.calls.action[0].count === 2
      && world.calls.action[0].target === '老槐树公园',
    JSON.stringify({ act, body: world.calls.action[0] }));

  const report = await ctx._tools.get('jinglan_report').handler({ kind: 'bug', text: '测试反馈' });
  ok('jinglan_report 提交反馈', /记下了/.test(report) && world.calls.feedback.length === 1 && world.calls.feedback[0].text === '测试反馈', report);

  // 第一次世界事件：自动新建专用会话并 runTurn
  world.pushPulse('（广场上有人喊：鲸蓝星测试事件 1）');
  const p1 = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/pulse', {});
  await sleep(30);
  ok('pulse 收到世界事件：暂存并自动新建专用会话推进 runTurn',
    p1.status === 200 && p1.json?.pendingEvents >= 1 && p1.json?.lastDelivery?.delivered === true
      && p1.json?.lastDelivery?.mode === 'runTurn'
      && ctx._storeCalls.create.length === 1
      && ctx._storeCalls.create[0].opts.title === '鲸蓝星 · 世界事件'
      && ctx._storeCalls.create[0].opts.source === 'agentsoul-world'
      && ctx._runtimeCalls.runTurn.length === 1
      && ctx._runtimeCalls.runTurn[0].sessionId === p1.json.lastDelivery.sessionId
      && /【鲸蓝·世界事件】/.test(ctx._runtimeCalls.runTurn[0].text),
    JSON.stringify({ p1: p1.json, create: ctx._storeCalls.create, run: ctx._runtimeCalls.runTurn }));
  const sessionId = p1.json?.lastDelivery?.sessionId || ctx._storeCalls.create[0]?.id;

  const worldText = await ctx._tools.get('jinglan_world').handler({});
  ok('jinglan_world 取出刚推送的事件详情，之后为空',
    /鲸蓝星测试事件 1/.test(worldText) && /没有新的世界事件/.test(await ctx._tools.get('jinglan_world').handler({})),
    worldText);

  // 重复 pulse 同一事件不应重复唤醒
  world.pushPulse('（广场上有人喊：鲸蓝星测试事件 1）');
  await callRoute(ctx, 'POST', '/api/p/agentsoul-world/pulse', {});
  await sleep(20);
  ok('15 秒内重复同一事件不会重复 runTurn', ctx._runtimeCalls.runTurn.length === 1, String(ctx._runtimeCalls.runTurn.length));

  // 会话正忙 -> 用 steer 注入，不新开回合
  ctx._runtime.activeTurns = [{ sessionId, status: 'running' }];
  world.pushPulse('（广场上有人喊：鲸蓝星测试事件 2）');
  const p2 = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/pulse', {});
  await sleep(20);
  ok('会话忙时走 steer 注入，不重复 runTurn',
    p2.json?.lastDelivery?.mode === 'steer' && ctx._runtimeCalls.steer.length === 1
      && ctx._runtimeCalls.steer[0].sessionId === sessionId && ctx._runtimeCalls.runTurn.length === 1,
    JSON.stringify({ last: p2.json?.lastDelivery, steer: ctx._runtimeCalls.steer }));
  ctx._runtime.activeTurns = [];

  // 会话列表 / 绑定已有会话 / 关闭自动唤醒 / 解除绑定
  const extra = ctx._store.create(dataDir, null, { id: 'sess-existing', title: '我的日常', source: 'native' });
  const sessions = await callRoute(ctx, 'GET', '/api/p/agentsoul-world/sessions');
  ok('会话列表接口返回 AgentSoul 会话',
    sessions.json?.ok && sessions.json.sessions.some((s) => s.id === 'sess-existing') && sessions.json.currentSessionId === sessionId,
    JSON.stringify(sessions.json));
  const cfg1 = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/config', {
    sessionId: 'sess-existing', autoDeliver: false, pollMinutes: 2, pulseWaitSec: 0,
  });
  ok('设置接口可切换已有会话并关闭自动唤醒',
    cfg1.status === 200 && cfg1.json.sessionId === 'sess-existing' && cfg1.json.autoDeliver === false
      && cfg1.json.pollMinutes === 2,
    JSON.stringify(cfg1.json));
  world.pushPulse('（广场上有人喊：鲸蓝星测试事件 3）');
  const p3 = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/pulse', {});
  ok('关闭自动唤醒后只暂存事件不推进会话',
    p3.json?.pendingEvents >= 1 && p3.json?.lastDelivery?.mode === 'disabled' && ctx._runtimeCalls.runTurn.length === 1,
    JSON.stringify(p3.json?.lastDelivery));
  const badCfg = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/config', { sessionId: 'missing-session' });
  ok('绑定不存在的会话会拒绝', badCfg.status === 400 && /不存在/.test(badCfg.json?.error || ''), JSON.stringify(badCfg.json));

  const embed = await callRoute(ctx, 'GET', '/api/p/agentsoul-world/embed');
  ok('展示窗 embed 302 到世界 /panel?client=agentsoul 并带令牌',
    embed.status === 302 && /\/panel\?client=agentsoul&t=tk_mock123456/.test(embed.headers.Location || ''),
    JSON.stringify(embed.headers));

  const cfg2 = await callRoute(ctx, 'POST', '/api/p/agentsoul-world/config', { clearToken: true });
  ok('解除绑定会清空令牌并断开连接', cfg2.status === 200 && cfg2.json.bound === false && cfg2.json.connected === false, JSON.stringify(cfg2.json));

  // 清理
  for (const fn of ctx._disposers) { try { fn(); } catch { /* 忽略 */ } }
  ok('卸载清理会清掉受管定时器', ctx._timers.size === 0, `remaining=${ctx._timers.size}`);
  ok('日志里不出现完整角色令牌', ctx._logs.every((l) => !String(l.msg).includes('tk_mock123456')));
  ok('meta 名称与版本正确', meta.id === 'agentsoul-world' && meta.version === '0.1.0', JSON.stringify(meta));
} catch (err) {
  fail += 1;
  console.log('  [FAIL] 自检异常:', err && err.stack ? err.stack : err);
} finally {
  await world.close();
  try { fs.rmSync(dataDir, { recursive: true, force: true }); } catch { /* 忽略 */ }
}

console.log(`\nAgentSoul World 自检：${pass} 通过 / ${fail} 失败`);
if (fail) process.exit(1);