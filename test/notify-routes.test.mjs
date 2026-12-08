// 提示音 · 路由：走真的 createServer（Host 白名单 → needsAuth 鉴权 → /api/notify/* 那一块），
// 测鉴权、参数校验、密钥只写不读、声音接口、常用语音库，以及两个网页脚本。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { createServer, injectPage } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { needsAuth } from '../src/web/auth.mjs';
import { installNotify, uninstallNotify } from '../src/notify/index.mjs';
import { registerAskTools } from '../src/tools/ask.mjs';
import { tmpDir, rmDir, fakeLocalTts, fakeKeyStore, request, openSse } from './notify-helpers.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const WEB = path.join(HERE, '..', 'src', 'web');
const SECRET = 'mock-route-key-abcdef123456';

async function boot() {
  const dir = tmpDir('routes');
  const config = {
    host: '127.0.0.1', port: 0, dataDir: dir, quiet: true, __managedTemp: true,
    llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'mock' },
    context: { maxFrames: 20, windowTokens: 128000 },
  };
  // ★ 先按同一个 dataDir 装好带假引擎 / 假密钥库的服务；路由第一次访问时拿到的就是它
  const keys = fakeKeyStore();
  const tts = fakeLocalTts();
  const svc = installNotify({ config, keyStore: keys, localTts: tts });
  const store = new SessionStore(dir);
  const tools = new ToolRegistry();
  const loop = new AgentLoop({ store, llm: new LlmClient(config.llm), tools, config });
  const srv = createServer({ store, loop, tools, config });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
  const auth = { 'X-Soul-Token': token };
  const close = async () => {
    srv.closeAllConnections?.();
    await new Promise((r) => srv.close(r));
    await uninstallNotify(config);
    rmDir(dir);
  };
  return { dir, config, svc, keys, tts, port, auth, close };
}

test('鉴权判据：/api/notify 的读不要 token，写（POST / DELETE / PUT）要 token', () => {
  for (const p of ['/api/notify/config', '/api/notify/stream', '/api/notify/recent', '/api/notify/chime/done', '/api/notify/audio/0123456789abcdef', '/api/notify/voices', '/api/notify/phrases', '/api/notify/status']) {
    assert.equal(needsAuth(p, 'GET'), false, 'GET ' + p);
    assert.equal(needsAuth(p, 'HEAD'), false, 'HEAD ' + p);
  }
  for (const [m, p] of [['POST', '/api/notify/config'], ['POST', '/api/notify/tts'], ['POST', '/api/notify/test'], ['POST', '/api/notify/phrases'], ['POST', '/api/notify/phrases/0123456789abcdef'], ['DELETE', '/api/notify/phrases/0123456789abcdef'], ['PUT', '/api/notify/config'], ['POST', '/api/notify']]) {
    assert.equal(needsAuth(p, m), true, m + ' ' + p);
  }
  assert.equal(needsAuth('/api/notifyx', 'POST'), false, '前缀匹配不误伤别的路径');
});

test('路由：配置读写、鉴权、校验失败 400 且一个字都不写、密钥只写不读', async () => {
  const b = await boot();
  try {
    let r = await request(b.port, 'GET', '/api/notify/config');
    assert.equal(r.status, 200);
    for (const k of ['enabled', 'volume', 'playOn', 'cooldownSec', 'events', 'tts', 'cache']) assert.ok(k in r.json, '配置里有 ' + k);
    assert.equal(r.json.volume, 70);
    assert.equal(r.json.playOn, 'auto');
    assert.equal(r.json.events.done.minTurnSec, 5);
    assert.equal(r.json.events.attention.minTurnSec, 3, '第二轮新增：停下待处理的最短时长，默认 3');
    assert.equal(r.json.events.done.includeFederation, false, '第二轮新增：联邦投递的回合做完默认不响');
    assert.deepEqual(r.json.events.attention.sound, { mode: 'chime', text: '需要你来处理一下', phraseId: null });
    assert.equal(r.json.tts.engine, 'local');
    assert.deepEqual(r.json.tts.local, { voice: '', rate: 0, volume: 100 });
    assert.equal(r.json.tts.api.model, 'tts-1');
    assert.equal(r.json.tts.api.voice, 'alloy');
    assert.equal(r.json.tts.api.format, 'wav');
    assert.equal(r.json.tts.api.hasKey, false);
    assert.ok(!('key' in r.json.tts.api));
    assert.deepEqual(r.json.cache, { maxEntries: 200, maxMB: 50 });

    // 没 token → 401（被内核的鉴权层挡下，根本到不了提示音模块）
    r = await request(b.port, 'POST', '/api/notify/config', { body: { volume: 40 } });
    assert.equal(r.status, 401);
    // 有 token → 200，返回完整配置，磁盘上跟着变
    r = await request(b.port, 'POST', '/api/notify/config', { body: { volume: 40, events: { done: { minTurnSec: 8, includeFederation: true }, attention: { minTurnSec: 0 } } }, headers: b.auth });
    assert.equal(r.status, 200);
    assert.equal(r.json.volume, 40);
    assert.equal(r.json.events.done.minTurnSec, 8);
    assert.equal(r.json.events.done.includeFederation, true);
    assert.equal(r.json.events.attention.minTurnSec, 0);
    assert.equal(r.json.playOn, 'auto', '没提的项不动');
    const file = path.join(b.dir, 'notify', 'settings.json');
    const disk1 = fs.readFileSync(file, 'utf8');
    assert.equal(JSON.parse(disk1).volume, 40);

    // 校验失败：400 + 中文说明，一个字都不写（同一请求里合法的 playOn 也不生效）
    for (const [body, re] of [
      [{ volume: 101 }, /音量要是 0 到 100/],
      [{ volume: 50.5 }, /整数/],
      [{ playOn: 'phone' }, /播放端只能是/],
      [{ events: { done: { sound: { mode: 'beep' } } } }, /提示内容只能是/],
      [{ events: { done: { sound: { mode: 'tts', text: '   ' } } } }, /播报文字是空的/],
      [{ events: { attention: { sound: { mode: 'phrase' } } } }, /还没指定是哪一条/],
      [{ events: { attention: { sound: { mode: 'phrase', phraseId: '0123456789abcdef' } } } }, /常用语音库里没有这一条/],
      [{ events: { attention: { includeFederation: true } } }, /没有这个配置项/],
      [{ events: { attention: { minTurnSec: -1 } } }, /停下待处理.*0 到 86400/],
      [{ events: { attention: { minTurnSec: 86401 } } }, /0 到 86400/],
      [{ events: { attention: { minTurnSec: 2.5 } } }, /整数/],
      [{ events: { done: { includeFederation: 'yes' } } }, /true 或 false/],
      [{ events: { done: { includeFederation: 1 } } }, /true 或 false/],
      [{ tts: { engine: 'cloud' } }, /local（本机）、edge（Edge 神经语音）、breezeblue（BreezeBlue）或 api（在线接口）/],
      [{ tts: { local: { rate: 11 } } }, /语速/],
      [{ tts: { api: { baseUrl: 'ftp://x.example.com' } } }, /http/],
      [{ tts: { api: { baseUrl: 'https://user:pass@api.example.com' } } }, /不要带账号密码/],
      [{ tts: { api: { format: 'midi' } } }, /wav、mp3 或 auto（自动兼容）/],
      [{ tts: { api: { key: 'has space inside' } } }, /不能有空格/],
      [{ nope: 1, playOn: 'web' }, /没有这个配置项：nope/],
      [[1, 2], /JSON 对象/],
    ]) {
      r = await request(b.port, 'POST', '/api/notify/config', { body, headers: b.auth });
      assert.equal(r.status, 400, JSON.stringify(body));
      assert.equal(r.json.ok, false);
      assert.match(r.json.error, re, JSON.stringify(body) + ' → ' + r.json.error);
      assert.ok(Array.isArray(r.json.errors) && r.json.errors.length >= 1);
    }
    assert.equal(fs.readFileSync(file, 'utf8'), disk1, '校验失败时磁盘一个字都没变');
    r = await request(b.port, 'POST', '/api/notify/config', { body: '{坏的 json', headers: b.auth });
    assert.equal(r.status, 400);
    assert.match(r.json.error, /不是合法的 JSON/);

    // 密钥：只写不读
    r = await request(b.port, 'POST', '/api/notify/config', { body: { tts: { api: { key: SECRET, baseUrl: 'https://api.example.com/v1' } } }, headers: b.auth });
    assert.equal(r.status, 200);
    assert.equal(r.json.tts.api.hasKey, true);
    assert.equal(r.json.tts.api.keySource, 'dpapi');
    assert.ok(!r.text.includes(SECRET), '响应里没有密钥');
    assert.equal(b.keys.value, SECRET, '交给了密钥库');
    assert.ok(!fs.readFileSync(file, 'utf8').includes(SECRET), 'settings.json 里没有密钥');
    r = await request(b.port, 'GET', '/api/notify/config');
    assert.ok(!r.text.includes(SECRET));
    assert.equal(r.json.tts.api.hasKey, true);
    // 客户端把整份配置（带只读的 hasKey / keySource）原样 POST 回来也不报错
    r = await request(b.port, 'POST', '/api/notify/config', { body: r.json, headers: b.auth });
    assert.equal(r.status, 200);
    assert.equal(b.keys.value, SECRET, '原样回传不会动到密钥');
    r = await request(b.port, 'POST', '/api/notify/config', { body: { tts: { api: { key: '' } } }, headers: b.auth });
    assert.equal(r.status, 200);
    assert.equal(r.json.tts.api.hasKey, false, '空字符串 = 清除');
    assert.equal(b.keys.value, '');
  } finally { await b.close(); }
});

test('路由：Host 白名单照旧生效；未知子路径 404；方法不对 405', async () => {
  const b = await boot();
  try {
    let r = await request(b.port, 'GET', '/api/notify/config', { host: 'evil.example.com' });
    assert.equal(r.status, 421, 'DNS 重绑定的 Host 被挡');
    r = await request(b.port, 'GET', '/api/notify/nope');
    assert.equal(r.status, 404);
    assert.match(r.json.error, /没有这个提示音接口/);
    r = await request(b.port, 'PUT', '/api/notify/config', { body: {} });
    assert.equal(r.status, 401, '写方法先过鉴权');
    r = await request(b.port, 'PUT', '/api/notify/config', { body: {}, headers: b.auth });
    assert.equal(r.status, 405);
    assert.match(String(r.headers.allow), /POST/);
    r = await request(b.port, 'GET', '/api/notify/tts');
    assert.equal(r.status, 405);
    r = await request(b.port, 'GET', '/api/notify/status');
    assert.equal(r.status, 200);
    assert.equal(r.json.ok, true);
    assert.equal(r.json.tts.localAvailable, true);
  } finally { await b.close(); }
});

test('路由：默认提示音与缓存音频（audio/wav、HEAD 不带体、编号校验）', async () => {
  const b = await boot();
  try {
    for (const kind of ['attention', 'done']) {
      const r = await request(b.port, 'GET', '/api/notify/chime/' + kind);
      assert.equal(r.status, 200);
      assert.equal(r.headers['content-type'], 'audio/wav');
      assert.equal(r.buf.toString('ascii', 0, 4), 'RIFF');
      assert.equal(Number(r.headers['content-length']), r.buf.length);
      const h = await request(b.port, 'HEAD', '/api/notify/chime/' + kind);
      assert.equal(h.status, 200);
      assert.equal(h.buf.length, 0);
      assert.equal(h.headers['content-length'], r.headers['content-length']);
    }
    assert.equal((await request(b.port, 'GET', '/api/notify/chime/beep')).status, 404);
    assert.equal((await request(b.port, 'GET', '/api/notify/audio/../../token')).status, 404);
    let r = await request(b.port, 'GET', '/api/notify/audio/not-an-id');
    assert.equal(r.status, 400);
    assert.match(r.json.error, /格式不对/);
    r = await request(b.port, 'GET', '/api/notify/audio/0123456789abcdef');
    assert.equal(r.status, 404);
  } finally { await b.close(); }
});

test('路由：/api/notify/tts 合成、缓存命中、参数校验；/voices 列表', async () => {
  const b = await boot();
  try {
    let r = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '任务完成了' } });
    assert.equal(r.status, 401);
    r = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '任务完成了' }, headers: b.auth });
    assert.equal(r.status, 200, r.text);
    assert.match(r.json.id, /^[0-9a-f]{16}$/);
    assert.equal(r.json.cached, false);
    assert.ok(r.json.bytes > 44);
    assert.ok(r.json.durationMs > 0);
    assert.equal(r.json.url, '/api/notify/audio/' + r.json.id);
    const again = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '任务完成了' }, headers: b.auth });
    assert.equal(again.json.cached, true);
    assert.equal(again.json.id, r.json.id);
    assert.equal(b.tts.calls.length, 1, '同一句只合成一次');
    const a = await request(b.port, 'GET', r.json.url);
    assert.equal(a.status, 200);
    assert.equal(a.headers['content-type'], 'audio/wav');

    for (const [body, code] of [
      [{ text: '' }, 400], [{ text: '   ' }, 400], [{ text: 'x'.repeat(501) }, 400], [{ text: 123 }, 400],
      [{ text: 'ok', engine: 'cloud' }, 400], [{ text: 'ok', voice: 'a\nb' }, 400], [{}, 400],
    ]) {
      const e = await request(b.port, 'POST', '/api/notify/tts', { body, headers: b.auth });
      assert.equal(e.status, code, JSON.stringify(body));
      assert.equal(e.json.ok, false);
      assert.ok(/[\u4e00-\u9fff]/.test(e.json.error), '中文错误：' + e.json.error);
    }
    assert.equal((await request(b.port, 'POST', '/api/notify/tts', { body: { text: '五百字以内' + 'x'.repeat(490) }, headers: b.auth })).status, 200, '500 字以内可以');
    // 增补 rate：原生端设置页先改草稿再保存，试听要能带上草稿里的语速；语速不同 = 不同的缓存条目
    const fast = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '任务完成了', rate: 5 }, headers: b.auth });
    assert.equal(fast.status, 200, fast.text);
    assert.notEqual(fast.json.id, r.json.id);
    assert.equal(b.tts.calls.at(-1).rate, 5);
    for (const rate of [11, -11, 1.5, '3']) {
      const e = await request(b.port, 'POST', '/api/notify/tts', { body: { text: 'ok', rate }, headers: b.auth });
      assert.equal(e.status, 400, 'rate=' + JSON.stringify(rate));
      assert.match(e.json.error, /语速/);
    }
    // voice 的三种写法（原生端试听草稿时，语音选「系统默认」会明确传 "voice": ""）：
    //   不传 / null = 用设置里存的；"" = 本机引擎的系统默认（不是「用存的」）；接口引擎传 "" 是 400
    assert.equal((await request(b.port, 'POST', '/api/notify/config', { body: { tts: { local: { voice: 'Fake Huihui' } } }, headers: b.auth })).status, 200);
    const saved = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '用哪个声音' }, headers: b.auth });
    assert.equal(saved.status, 200, saved.text);
    assert.equal(b.tts.calls.at(-1).voice, 'Fake Huihui', '不传 voice → 用设置里存的');
    const sysDefault = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '用哪个声音', voice: '', rate: 2 }, headers: b.auth });
    assert.equal(sysDefault.status, 200, sysDefault.text);
    assert.equal(b.tts.calls.at(-1).voice, '', 'voice:"" → 系统默认，不是设置里存的 Fake Huihui');
    assert.equal(b.tts.calls.at(-1).rate, 2);
    assert.notEqual(sysDefault.json.id, saved.json.id, '系统默认与指定语音是两条缓存');
    const nul = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '用哪个声音', voice: null }, headers: b.auth });
    assert.equal(nul.json.id, saved.json.id, 'voice:null 与不传相同');
    const ph = await request(b.port, 'POST', '/api/notify/phrases', { body: { text: '常用语也一样', voice: '' }, headers: b.auth });
    assert.equal(ph.status, 200, ph.text);
    assert.equal(ph.json.voice, '', '常用语音库：voice:"" 同样是系统默认');
    const apiEmpty = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '你好', engine: 'api', voice: '' }, headers: b.auth });
    assert.equal(apiEmpty.status, 400);
    assert.match(apiEmpty.json.error, /接口引擎要指定音色/);
    // 接口引擎没配地址 → 400 说清楚
    const ne = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '你好', engine: 'api' }, headers: b.auth });
    assert.equal(ne.status, 400);
    assert.match(ne.json.error, /还没填语音接口地址/);

    const v = await request(b.port, 'GET', '/api/notify/voices');
    assert.equal(v.status, 200);
    assert.equal(v.json.available, true);
    assert.deepEqual(v.json.local[0], { name: 'Fake Huihui', culture: 'zh-CN', gender: 'Female' });
  } finally { await b.close(); }
});

test('路由：常用语音库 增 / 查 / 改名 / 取消固定 / 删；写操作要 token', async () => {
  const b = await boot();
  try {
    let r = await request(b.port, 'POST', '/api/notify/phrases', { body: { text: '老板，活干完了', name: '收工' }, headers: b.auth });
    assert.equal(r.status, 200, r.text);
    const id = r.json.id;
    assert.equal(r.json.pinned, true, '新增即固定');
    assert.equal(r.json.name, '收工');
    for (const k of ['id', 'name', 'text', 'engine', 'voice', 'bytes', 'durationMs', 'createdAt', 'lastUsedAt', 'uses', 'pinned']) assert.ok(k in r.json, k);
    r = await request(b.port, 'GET', '/api/notify/phrases');
    assert.equal(r.json.items.length, 1);
    assert.equal(r.json.items[0].id, id);
    // /api/notify/tts save:true 也进库并固定
    const s = await request(b.port, 'POST', '/api/notify/tts', { body: { text: '开工了', save: true, name: '开工' }, headers: b.auth });
    assert.equal(s.json.pinned, true);
    r = await request(b.port, 'GET', '/api/notify/phrases');
    assert.equal(r.json.items.length, 2);

    assert.equal((await request(b.port, 'POST', '/api/notify/phrases/' + id, { body: { pinned: false } })).status, 401);
    assert.equal((await request(b.port, 'DELETE', '/api/notify/phrases/' + id)).status, 401);
    r = await request(b.port, 'POST', '/api/notify/phrases/' + id, { body: { pinned: false, name: '下班' }, headers: b.auth });
    assert.equal(r.status, 200);
    assert.equal(r.json.pinned, false);
    assert.equal(r.json.name, '下班');
    for (const [body, re] of [[{ pinned: 'yes' }, /pinned/], [{ color: 'red' }, /没有这个字段/], [{}, /没有要改的/], [{ name: 'x'.repeat(61) }, /最多 60 字/]]) {
      const e = await request(b.port, 'POST', '/api/notify/phrases/' + id, { body, headers: b.auth });
      assert.equal(e.status, 400, JSON.stringify(body));
      assert.match(e.json.error, re);
    }
    assert.equal((await request(b.port, 'POST', '/api/notify/phrases/fedcba9876543210', { body: { pinned: true }, headers: b.auth })).status, 404);
    assert.equal((await request(b.port, 'POST', '/api/notify/phrases/bad-id', { body: { pinned: true }, headers: b.auth })).status, 400);
    assert.equal((await request(b.port, 'POST', '/api/notify/phrases', { body: { text: '' }, headers: b.auth })).status, 400);

    // 被事件用着的常用语音，删除时说明被谁用着
    r = await request(b.port, 'POST', '/api/notify/config', { body: { events: { done: { sound: { mode: 'phrase', phraseId: id } } } }, headers: b.auth });
    assert.equal(r.status, 200);
    r = await request(b.port, 'DELETE', '/api/notify/phrases/' + id, { headers: b.auth });
    assert.equal(r.status, 200);
    assert.deepEqual(r.json, { ok: true, id, referencedBy: ['done'] });
    assert.equal((await request(b.port, 'DELETE', '/api/notify/phrases/' + id, { headers: b.auth })).status, 404);
  } finally { await b.close(); }
});

test('路由：测试事件要 token、kind 校验；事件流与轮询都是只读、不要 token', async () => {
  const b = await boot();
  try {
    const c = await openSse(b.port, '/api/notify/stream?client=web');
    assert.equal(c.status, 200, '事件流不要 token');
    await c.waitFor((s) => s.comments.includes('connected'));
    assert.equal((await request(b.port, 'POST', '/api/notify/test', { body: { kind: 'done' } })).status, 401);
    let r = await request(b.port, 'POST', '/api/notify/test', { body: { kind: 'beep' }, headers: b.auth });
    assert.equal(r.status, 400);
    assert.match(r.json.error, /attention|done/);
    r = await request(b.port, 'POST', '/api/notify/test', { body: { kind: 'done' }, headers: b.auth });
    assert.equal(r.status, 200);
    assert.equal(r.json.event.title, '测试提示音');
    assert.equal(r.json.event.test, true);
    await c.waitFor((s) => s.events.some((e) => e.seq === r.json.event.seq));
    const ev = c.events.find((e) => e.seq === r.json.event.seq);
    assert.equal(ev.kind, 'done');
    assert.equal(ev.audio.url, '/api/notify/chime/done');
    c.close();
    r = await request(b.port, 'GET', '/api/notify/recent?after=0');
    assert.equal(r.status, 200);
    assert.ok(r.json.items.some((e) => e.test === true));
    assert.equal(typeof r.json.seq, 'number');
  } finally { await b.close(); }
});

test('路由：client=native 要带对内核令牌（X-Soul-Token 头或 ?token=）才算原生端在线；不带照样能连', async () => {
  const b = await boot();
  try {
    const fake = await openSse(b.port, '/api/notify/stream?client=native');
    assert.equal(fake.status, 200, '只读接口照旧不要令牌');
    await fake.waitFor((s) => s.comments.includes('connected'));
    let st = (await request(b.port, 'GET', '/api/notify/status')).json;
    assert.deepEqual(st.clients, { web: 0, native: 0, nativeUnverified: 1 });
    assert.equal(st.sinkNow, 'web');
    const real = await openSse(b.port, '/api/notify/stream?client=native', { headers: b.auth });
    await real.waitFor((s) => s.comments.includes('connected'));
    st = (await request(b.port, 'GET', '/api/notify/status')).json;
    assert.equal(st.clients.native, 1);
    assert.equal(st.sinkNow, 'native');
    real.close();
    fake.close();
    for (let i = 0; i < 50 && b.svc.hub.counts().native; i++) await new Promise((r) => setTimeout(r, 20));
    // 轮询：?token= 也认（与内核其它接口同一个判据）
    assert.equal((await request(b.port, 'GET', '/api/notify/recent?client=native')).status, 200);
    assert.equal((await request(b.port, 'GET', '/api/notify/status')).json.nativePolling, false);
    const tok = encodeURIComponent(b.auth['X-Soul-Token']);
    assert.equal((await request(b.port, 'GET', '/api/notify/recent?client=native&token=' + tok)).status, 200);
    assert.equal((await request(b.port, 'GET', '/api/notify/status')).json.nativePolling, true);
  } finally { await b.close(); }
});

/** 极简假 DOM：够 ask.html 的内联脚本跑起来（建卡片、找按钮、禁用按钮、开合「自己写…」框）。 */
class FakeEl {
  constructor(tag) {
    this.tagName = String(tag).toUpperCase();
    this.children = [];
    this.stubs = new Map();   // innerHTML 里的子元素：按选择器按需造
    this._cls = new Set();
    this.textContent = '';
    this.disabled = false;
    this.value = '';
    this._html = '';
    this.classList = { add: (c) => this._cls.add(c), remove: (c) => this._cls.delete(c), contains: (c) => this._cls.has(c) };
  }
  set className(v) { this._cls = new Set(String(v).split(/\s+/).filter(Boolean)); }
  get className() { return [...this._cls].join(' '); }
  set innerHTML(v) { this._html = String(v); this.children = []; this.stubs = new Map(); }
  get innerHTML() { return this._html; }
  appendChild(c) { this.children.push(c); return c; }
  querySelector(sel) {
    // 「.a.b」这种按状态找的：只在真挂上的子元素里找，找不到就是 null
    const want = sel.startsWith('.') ? sel.split('.').filter(Boolean) : null;
    if (want) {
      const walk = (e) => { for (const c of e.children) { if (want.every((w) => c._cls.has(w))) return c; const r = walk(c); if (r) return r; } return null; };
      const hit = walk(this);
      if (hit || want.length > 1) return hit;
    }
    if (!this.stubs.has(sel)) this.stubs.set(sel, new FakeEl(sel === 'textarea' ? 'textarea' : 'button'));
    return this.stubs.get(sel);
  }
  querySelectorAll(tag) {
    const out = [];
    const walk = (e) => {
      for (const c of [...e.children, ...e.stubs.values()]) { if (c.tagName === tag.toUpperCase()) out.push(c); walk(c); }
    };
    walk(this);
    return out;
  }
  focus() {}
}

test('待回答页 /ask：页面拿到注入的令牌，点「是」后 /api/answer 带着令牌送达（以前没带，一律 401）', async () => {
  const b = await boot();
  const prevStore = globalThis.__questionStore;
  try {
    const tools = new Map();
    const store = registerAskTools({ register: (s) => tools.set(s.name, s) }, { dataDir: b.dir });
    const q = store.add('sess-ask-page', { question: '要不要先备份？', urgency: 'block', delivered: true, stage: 'delivered' });
    globalThis.__questionStore = store;

    const page = await request(b.port, 'GET', '/ask');
    assert.equal(page.status, 200);
    const scripts = [...page.text.matchAll(/<script(?![^>]*\bsrc=)[^>]*>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
    assert.ok(scripts.some((s) => /window\.__SOUL_TOKEN=/.test(s)), '页面注入了令牌');

    /** 在假 DOM 里跑一遍页面脚本。tokenOverride：模拟「页面打开之后内核的令牌换了」（页面手里是旧的）。 */
    const runPage = (tokenOverride) => {
      const env = { sent: [], alerts: [], tick: null, els: { nopen: new FakeEl('b'), openBox: new FakeEl('div'), doneBox: new FakeEl('div') } };
      const ctx = {
        document: { getElementById: (id) => env.els[id] || null, createElement: (t) => new FakeEl(t) },
        location: { pathname: '/ask' },
        setInterval: (fn) => { env.tick = fn; return 0; },
        alert: (m) => env.alerts.push(String(m)),
        // 页面自己的 fetch 原样打到真内核（走真的鉴权）
        fetch: async (p, opt = {}) => {
          env.sent.push({ path: p, method: opt.method || 'GET', headers: { ...(opt.headers || {}) } });
          const r = await request(b.port, opt.method || 'GET', p, { body: opt.body, headers: opt.headers || {} });
          return { status: r.status, ok: r.status >= 200 && r.status < 300, json: async () => r.json, text: async () => r.text };
        },
      };
      ctx.window = ctx;
      vm.createContext(ctx);
      for (const s of scripts) {
        vm.runInContext(tokenOverride ? s.replace(/(window\.__SOUL_TOKEN=)"[^"]*"/, '$1' + JSON.stringify(tokenOverride)) : s, ctx);
      }
      return env;
    };
    const waitUntil = async (pred, env, ms = 3000) => {
      const t0 = Date.now();
      while (!pred()) { if (Date.now() - t0 > ms) throw new Error('等待超时：' + JSON.stringify({ sent: env.sent, alerts: env.alerts })); await new Promise((r) => setTimeout(r, 10)); }
    };
    const buttonOf = (env, text) => env.els.openBox.querySelectorAll('button').find((x) => x.textContent === text);

    const p1 = runPage();
    await waitUntil(() => p1.els.openBox.children.length === 1, p1);
    assert.equal(p1.els.nopen.textContent, '1');
    const yes = buttonOf(p1, '是');
    assert.ok(yes, '卡片上有「是」按钮');
    yes.onclick();
    await waitUntil(() => store.digestAll().answered.length === 1 || p1.alerts.length > 0, p1);
    assert.deepEqual(p1.alerts, [], '没有弹「没送出去」');
    const post = p1.sent.find((x) => x.path === '/api/answer');
    assert.equal(post.headers['X-Soul-Token'], b.auth['X-Soul-Token'], '回答带着页面注入的令牌');
    const ans = store.digestAll().answered[0];
    assert.equal(ans.id, q.id);
    assert.equal(ans.answer, '是');
    // 反证：不带令牌确实会被挡（证明上面那一下是令牌起的作用）
    const bare = await request(b.port, 'POST', '/api/answer', { body: { questionId: q.id, text: '否' } });
    assert.equal(bare.status, 401);

    // 页面开着的时候令牌换了：401 → 重新取一次本页拿新令牌 → 再送一次，写好的回答不用重打
    const q2 = store.add('sess-ask-page', { question: '换个目录？', delivered: true, stage: 'delivered' });
    const p2 = runPage('stale-token-0123456789abcdefghij');
    await waitUntil(() => p2.els.openBox.children.length === 1, p2);
    buttonOf(p2, '否').onclick();
    await waitUntil(() => store.digestAll().answered.some((x) => x.id === q2.id) || p2.alerts.length > 0, p2);
    assert.deepEqual(p2.alerts, [], '令牌换过也送达了');
    const posts = p2.sent.filter((x) => x.path === '/api/answer');
    assert.equal(posts.length, 2, '先用旧令牌被挡，再用新令牌送一次');
    assert.equal(posts[0].headers['X-Soul-Token'], 'stale-token-0123456789abcdefghij');
    assert.equal(posts[1].headers['X-Soul-Token'], b.auth['X-Soul-Token']);
    assert.ok(p2.sent.some((x) => x.path === '/ask' && x.method === 'GET'), '新令牌取自本页（同源 GET），没有新开口子');

    // 「自己写…」框开着时，10 秒一次的自动刷新不许把写了一半的回答冲掉
    store.add('sess-ask-page', { question: '用哪个端口？', delivered: true, stage: 'delivered' });
    const p3 = runPage();
    await waitUntil(() => p3.els.openBox.children.length === 1, p3);
    const card = p3.els.openBox.children[0];
    buttonOf(p3, '自己写…').onclick();
    const box = card.querySelector('.custom.open');
    assert.ok(box, '框打开了');
    box.querySelector('textarea').value = '27520，别占 7310';
    store.add('sess-ask-page', { question: '又来一个问题', delivered: true, stage: 'delivered' });
    const before = p3.sent.length;
    p3.tick();
    await waitUntil(() => p3.els.nopen.textContent === '2', p3);
    assert.ok(p3.sent.length > before, '自动刷新照常取数');
    assert.equal(p3.els.openBox.children[0], card, '卡片没被重建');
    assert.equal(card.querySelector('.custom.open').querySelector('textarea').value, '27520，别占 7310', '写了一半的回答还在');
    card.querySelector('.custom.open').querySelector('.b-cancel').onclick();   // 收起后恢复刷新
    await waitUntil(() => p3.els.openBox.children.length === 2, p3);
  } finally {
    globalThis.__questionStore = prevStore;
    await b.close();
  }
});

test('injectPage()：只把「给令牌赋值」当成页面自带令牌；== / === 这类比较不算，照样注入；注入一次之后不再重复', () => {
  const snip = '<script>window.__SOUL_TOKEN="t0ken";</script>';
  const wrap = (js) => '<html><head></head><body><script>' + js + '</script></body></html>';
  for (const js of [
    "if (typeof window.__SOUL_TOKEN === 'string') go()",
    'if (window.__SOUL_TOKEN == null) go()',
    'if (window.__SOUL_TOKEN===x) go()',
    'if (window.__SOUL_TOKEN !== undefined) go()',
    'var t = window.__SOUL_TOKEN || ""',
  ]) {
    const out = injectPage(wrap(js), snip);
    assert.ok(out.includes(snip), '比较 / 读取不算赋值，要注入：' + js);
    assert.equal(injectPage(out, snip), out, '注入过一次就不再注入：' + js);
  }
  for (const js of ["window.__SOUL_TOKEN = 'mine'", "window.__SOUL_TOKEN='mine'", "window.__SOUL_TOKEN\n  = 'mine'"]) {
    assert.equal(injectPage(wrap(js), snip), wrap(js), '页面自己赋过值就不注入：' + JSON.stringify(js));
  }
  assert.equal(injectPage('<p>没有 head</p>', snip), snip + '<p>没有 head</p>');
  assert.equal(injectPage(null, snip), null);
});

test('网页脚本：/notify-client.js 与 /notify-settings.js 由内核提供；语法无误；设置页的 import 都对得上', async () => {
  const b = await boot();
  try {
    for (const name of ['notify-client.js', 'notify-settings.js']) {
      const r = await request(b.port, 'GET', '/' + name);
      assert.equal(r.status, 200, name);
      assert.match(String(r.headers['content-type']), /javascript/);
      assert.equal(r.text, fs.readFileSync(path.join(WEB, name), 'utf8'));
      assert.equal((await request(b.port, 'POST', '/' + name, { headers: b.auth })).status, 405);
    }
  } finally { await b.close(); }
  // 播放器：经典脚本（零依赖）
  const client = fs.readFileSync(path.join(WEB, 'notify-client.js'), 'utf8');
  assert.doesNotThrow(() => new vm.Script(client, { filename: 'notify-client.js' }));
  assert.doesNotMatch(client, /^\s*import\s/m, '播放器零依赖，不 import 任何东西');
  assert.match(client, /\/api\/notify\/stream\?client=web/);
  assert.match(client, /__SOUL_TOKEN/);
  // 设置页模块：node --check（ESM）+ 命名导入都存在
  const settings = fs.readFileSync(path.join(WEB, 'notify-settings.js'), 'utf8');
  const tmp = tmpDir('websyntax');
  try {
    const f = path.join(tmp, 'check.mjs');
    fs.writeFileSync(f, settings, 'utf8');
    execFileSync(process.execPath, ['--check', f], { stdio: 'pipe' });
  } finally { rmDir(tmp); }
  const api = fs.readFileSync(path.join(WEB, 'shared', 'api.js'), 'utf8');
  const shell = fs.readFileSync(path.join(WEB, 'shared', 'shell.js'), 'utf8');
  for (const m of settings.matchAll(/import\s*\{([^}]+)\}\s*from\s*'([^']+)'/g)) {
    const src = m[2] === '/shared/api.js' ? api : (m[2] === '/shared/shell.js' ? shell : null);
    assert.ok(src, '只从 api.js / shell.js 导入：' + m[2]);
    for (const name of m[1].split(',').map((s) => s.trim()).filter(Boolean)) {
      assert.match(src, new RegExp('export\\s+(?:async\\s+)?function\\s+' + name + '\\b'), m[2] + ' 导出 ' + name);
    }
  }
  // 页面引入
  for (const page of ['galaxy.html', 'shell.html', 'settings.html', 'ask.html']) {
    const html = fs.readFileSync(path.join(WEB, page), 'utf8');
    assert.match(html, /<script src="\/notify-client\.js" defer><\/script>/, page + ' 引入了播放器');
  }
  const set = fs.readFileSync(path.join(WEB, 'settings.html'), 'utf8');
  assert.match(set, /id="sec-notify"/);
  assert.match(set, /<script type="module" src="\/notify-settings\.js"><\/script>/);
  assert.match(set, /href="#sec-notify"/);
});
