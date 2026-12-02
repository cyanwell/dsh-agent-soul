// 自检 —— 不起后台，进程内跑完整链路再退出
import path from 'node:path';
import fs from 'node:fs';
import os from 'node:os';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { createServer, echoHealthSummary } from '../src/web/server.mjs';
import { registerBuiltins } from '../src/tools/builtin.mjs';
import { loadConfig, ROOT } from '../src/config.mjs';

const ok = []; const bad = [];
async function check(name, fn) {
  try { const v = await fn(); ok.push('✓ ' + name + (v !== undefined ? '  → ' + v : '')); }
  catch (e) { bad.push('✗ ' + name + '  → ' + ((e && e.stack) || (e && e.message) || String(e))); }
}

const cfg = loadConfig();
cfg.dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'agent-soul-selftest-'));
// ★ 2026-11-11：这个自检下面有一条「没配 key 时回合报错但不崩」。
//   它以前跑得通，是因为当时 config 里确实没有 key；现在 config 有 key 了，
//   于是它真的连去 LLM，报的是 400（tool_calls 没配对），不是「未配置」。
//   测「无 key 路径」就必须把 key 打掉 —— 否则测的是另一个场景。
//   ★ 这不是「让测试变绿」：断言一个字没改，改的是**输入**。
cfg.llm = Object.assign({}, cfg.llm, { apiKey: '', apiKeyRef: null });
const store = new SessionStore(cfg.dataDir);
// /api/health is liveness-only: it never opens or queries MetaStore.
// Detailed ECHO views receive a distinct read-only store getter when explicitly requested.

const missingEchoHealth = echoHealthSummary(null);
if (missingEchoHealth.available !== false || missingEchoHealth.aligned !== null || missingEchoHealth.counts !== null) throw new Error('ECHO missing-store fallback invalid');
const unavailableEchoHealth = echoHealthSummary({ echoStats: () => ({ available: false, why: 'secret path D:/private' }) });
if (unavailableEchoHealth.reason !== 'ECHO index unavailable' || JSON.stringify(unavailableEchoHealth).includes('secret')) throw new Error('ECHO unavailable fallback leaked detail');
const thrownEchoHealth = echoHealthSummary({ echoStats: () => { throw new Error('secret path D:/private'); } });
if (thrownEchoHealth.reason !== 'ECHO stats read failed' || JSON.stringify(thrownEchoHealth).includes('secret')) throw new Error('ECHO exception fallback leaked detail');
const tools = new ToolRegistry();
const llm = new LlmClient(cfg.llm);
const loop = new AgentLoop({ store, llm, tools, config: cfg });
registerBuiltins(tools, { workspace: ROOT });
let sid = null;

await check('建会话', () => { const h = store.create(ROOT, null); sid = h.id; if (!h.id) throw new Error('没有 id'); return h.id; });

await check('写帧 → 同时写索引', () => {
  store.append(sid, 'user', { text: '第一条测试：写入即索引' });
  store.append(sid, 'assistant', { text: '回应：索引应该已经出现了' });
  store.append(sid, 'tool_call', { callId: 'c1', name: 'read_file', args: { path: 'package.json' } });
  const d = path.join(cfg.dataDir, 'sessions', sid);
  const fN = fs.readFileSync(path.join(d, 'frames.jsonl'), 'utf8').split('\n').filter(Boolean).length;
  const iN = fs.readFileSync(path.join(d, 'index.jsonl'), 'utf8').split('\n').filter(Boolean).length;
  if (fN !== 4) throw new Error('帧数应为 4（含帧0），实际 ' + fN);
  if (iN < 3) throw new Error('索引应 3 条，实际 ' + iN);
  return fN + ' 帧 / ' + iN + ' 索引';
});

await check('检索命中', () => {
  const hits = store.search(sid, '索引');
  if (!hits.length) throw new Error('搜「索引」没命中');
  return hits.length + ' 条，首条 #' + hits[0].seq;
});

await check('工具注册与清单', () => {
  const names = [...tools.tools.keys()];
  // ★ 2026-11-11：不再写死「4 个」。工具数会随功能涨（现在 7 个），
  //   这条要证的是「注册表和 specs 一致」+「四个核心工具都在」，不是一个常数。
  const CORE = ['read_file', 'write_file', 'list_dir', 'run_shell'];
  const missing = CORE.filter((n) => !names.includes(n));
  if (missing.length) throw new Error('缺核心工具: ' + missing.join(','));
  if (tools.specs().length !== names.length) throw new Error('specs 与注册数不一致: ' + tools.specs().length + ' vs ' + names.length);
  return names.join(', ');
});

await check('执行 read_file', async () => {
  const r = await tools.execute('read_file', { path: 'package.json' });
  if (!r.ok) throw new Error('失败: ' + r.error);
  if (!r.content.includes('agent-soul')) throw new Error('内容里没有包名');
  return r.content.length + ' 字节';
});

await check('路径越界被拒', async () => {
  const r = await tools.execute('read_file', { path: '../../../windows/win.ini' });
  if (r.ok) throw new Error('越界竟然成功');
  return r.error.slice(0, 40);
});

await check('单调守卫能否决', async () => {
  const dispose = tools.guard(() => '测试守卫：一律否决');
  const r = await tools.execute('read_file', { path: 'package.json' });
  dispose();
  if (r.ok || !r.denied) throw new Error('守卫没生效');
  const after = await tools.execute('read_file', { path: 'package.json' });
  if (!after.ok) throw new Error('移除后仍被拒');
  return '否决 → 移除后放行';
});

await check('HTTP 服务 + 接口 + 五槽位', async () => {
  let echoStoreOpens = 0;
  let echoStoreCloses = 0;
  let echoStoreFailure = false;
  const server = createServer({ store, loop, tools, config: cfg, echoStore: () => {
    echoStoreOpens++;
    if (echoStoreFailure) throw new Error('synthetic private db path');
    return {
      echoSourceStatus: () => ({ available: true, aligned: true, truncated: false, rows: [{ sourceId: 'synthetic', namespace: 'log', sourceVersion: 'v3', generation: 1, state: 'committed', cursorSeq: 1, counts: { words: 1, wordsFts: 1, summaries: 0, summariesFts: 0, srcSeqs: 0, declaredSrcSeqs: 0 }, aligned: true }]}),
      close: () => { echoStoreCloses++; },
    };
  } });
  await new Promise(r => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  const base = 'http://127.0.0.1:' + port;
  const token = fs.readFileSync(path.join(cfg.dataDir, 'token.txt'), 'utf8').trim();
  try {
    const h = await (await fetch(base + '/api/health')).json();
    if (!h.ok) throw new Error('health 不对');
    if (!h.echoIndex || h.echoIndex.available !== false || h.echoIndex.aligned !== null || h.echoIndex.reason !== 'not sampled by liveness probe') throw new Error('health must not query the ECHO store');
    if (JSON.stringify(h.echoIndex).match(/source|pointer|session-|path|token/i)) throw new Error('ECHO liveness status leaked detail');
    if (echoStoreOpens !== 0) throw new Error('/api/health opened ECHO MetaStore');
    const authorityResponse = await fetch(base + '/api/echo/authority-view', { headers: { 'X-Soul-Token': token } });
    const authority = await authorityResponse.json();
    if (!authorityResponse.ok || authority.sources.available !== true || authority.sources.aligned !== true) throw new Error('authority-view did not use explicit ECHO snapshot');
    if (echoStoreOpens !== 1 || echoStoreCloses !== 1) throw new Error('authority-view must open/close exactly one ECHO snapshot');
    echoStoreFailure = true;
    const missingAuthorityResponse = await fetch(base + '/api/echo/authority-view', { headers: { 'X-Soul-Token': token } });
    const missingAuthority = await missingAuthorityResponse.json();
    echoStoreFailure = false;
    if (missingAuthorityResponse.status !== 503 || missingAuthority.code !== 'ECHO_STORE_UNAVAILABLE') throw new Error('authority-view must report unavailable store, never fallback to SessionStore');
    if (JSON.stringify(missingAuthority).includes('private db path')) throw new Error('authority-view store failure leaked details');
    const list = await (await fetch(base + '/api/sessions')).json();
    if (!list.sessions.length) throw new Error('会话列表空');
    const frResponse = await fetch(base + '/api/session/' + sid + '/frames', { headers: { 'X-Soul-Token': token } });
    const fr = await frResponse.json();
    if (!frResponse.ok || !Array.isArray(fr.frames)) throw new Error('frames HTTP ' + frResponse.status + ': ' + JSON.stringify(fr));
    if (fr.frames.length !== 4) throw new Error('帧数不对 ' + fr.frames.length);
    const se = await (await fetch(base + '/api/search?q=' + encodeURIComponent('索引') + '&session=' + encodeURIComponent(sid), { headers: { 'X-Soul-Token': token } })).json();
    if (!se.hits.length) throw new Error('检索没命中');
    // ★ 2026-11-07 改：/ 现在是仪表盘（数据 + 器官 + 环境），五槽位搬到 /chat 去了。
    //   这不是放宽，是判据跟着设计走：**每一条检查它该检查的那个页**。
    // ★ 2026-11-11：dashboard 已挪到 /dashboard（server.mjs:780 写着「/ 给对话，dashboard 挪到 /dashboard」）。
    //   旧断言还在查 /，而 / 现在是 shell.html —— 于是它永远找不到 cards。
    const dashResponse = await fetch(base + '/dashboard', { redirect: 'manual' });
    if (dashResponse.status !== 302 || dashResponse.headers.get('location') !== '/') throw new Error('/dashboard 应重定向到星系首页');
    const dash = await (await fetch(base + '/', { headers: { 'X-Soul-Token': token } })).text();
    if (!dash.includes('<canvas id="galaxy-canvas"></canvas>') && !dash.includes('<canvas id="c"></canvas>')) {
      throw new Error('星系首页缺画布 (<canvas id="galaxy-canvas"> 或 <canvas id="c">)');
    }
    for (const need of ['/api/status', '/api/overview']) {
      if (!dash.includes(need)) throw new Error('星系首页缺: ' + need);
    }
    if (dash.length < 3000) throw new Error('星系首页太小: ' + dash.length + ' 字节');
    const chat = await (await fetch(base + '/chat')).text();
    const slotsV4 = ['id="paneLeft"', 'id="paneMain"', 'id="msgsView"', 'id="inp"'];
    const slotsLegacy = ['id="main"', 'id="sidebar"', 'id="msgs"', 'id="overlay"', 'settings.section'];
    const missV4 = slotsV4.filter(s => !chat.includes(s));
    const missLegacy = slotsLegacy.filter(s => !chat.includes(s));
    if (missV4.length && missLegacy.length) throw new Error('/chat 槽位缺: ' + missV4.join(','));
    return 'health/sessions/frames/search 全通 · 仪表盘 ' + dash.length + 'B · /chat 工作台槽位齐（端口 ' + port + '）';
  } finally { await new Promise(r => server.close(r)); }
});

await check('没配 key 时回合报错但不崩', async () => {
  const r = await loop.turn(sid, () => {});
  if (!r.error) throw new Error('应该报错');
  if (!/未配置/.test(r.error)) throw new Error('错误信息不对: ' + r.error);
  return '按预期拒绝：' + r.error.slice(0, 34);
});

try { fs.rmSync(cfg.dataDir, { recursive: true, force: true }); } catch {}
console.log(''); console.log('=== agent-soul 自检 ==='); console.log('');
console.log(ok.join('\n'));
if (bad.length) { console.log(''); console.log('--- 失败 ---'); console.log(bad.join('\n')); }
console.log(''); console.log(ok.length + ' 通过 / ' + bad.length + ' 失败'); console.log('');
process.exit(bad.length ? 1 : 0);