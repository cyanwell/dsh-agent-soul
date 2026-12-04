// 提示音 · 事件流：SSE 推送、心跳、断开清理、按播放端路由、冷却、开关、轮询兜底、语音失败回退。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createNotifyService } from '../src/notify/service.mjs';
import { sanitizeLoaded } from '../src/notify/settings.mjs';
import { tmpDir, rmDir, fakeLocalTts, fakeKeyStore, openSse, request, startNotifyOnlyServer, sleep, NATIVE_HEADERS } from './notify-helpers.mjs';

function clock(start = 1_700_000_000_000) {
  let t = start;
  const now = () => t;
  now.advance = (ms) => { t += ms; };
  return now;
}

function makeService(dataDir, extra = {}) {
  return createNotifyService({
    dataDir,
    root: dataDir,
    keyStore: fakeKeyStore(),
    localTts: fakeLocalTts(),
    heartbeatMs: 15000,
    ...extra,
  });
}

test('SSE：连上先收到注释，推送事件字段齐全；心跳是「: ping」注释；断开后从名单里摘掉', async () => {
  const dir = tmpDir('ev-sse');
  const svc = makeService(dir, { heartbeatMs: 60 });
  const srv = await startNotifyOnlyServer(svc);
  try {
    const c = await openSse(srv.port, '/api/notify/stream?client=web');
    assert.equal(c.status, 200);
    assert.match(String(c.headers['content-type']), /text\/event-stream/);
    await c.waitFor((s) => s.comments.includes('connected'));
    assert.equal(svc.hub.counts().web, 1);
    await svc.attention({ sessionId: 's-1', title: '智能体在等你回答', text: '要不要继续？', source: 'ask_user' });
    await c.waitFor((s) => s.events.length === 1);
    const ev = c.events[0];
    assert.equal(ev.type, 'notify');
    assert.equal(ev.kind, 'attention');
    assert.equal(ev.seq, 1);
    assert.equal(ev.sessionId, 's-1');
    assert.equal(ev.title, '智能体在等你回答');
    assert.equal(ev.text, '要不要继续？');
    assert.deepEqual(ev.audio, { url: '/api/notify/chime/attention', volume: 70, mode: 'chime' });
    assert.equal(ev.sink, 'web', 'auto + 没有原生端 → 网页端放');
    assert.equal(ev.source, 'ask_user');
    assert.equal(typeof ev.ts, 'number');
    // 心跳
    await c.waitFor((s) => s.comments.includes('ping'), 2000);
    // 断开 → 摘掉
    c.close();
    for (let i = 0; i < 50 && svc.hub.counts().web; i++) await sleep(20);
    assert.equal(svc.hub.counts().web, 0, '断开的连接被清理');
  } finally { await srv.close(); await svc.dispose(); rmDir(dir); }
});

test('按播放端路由：auto 有原生端连着 → native；native / web / both 照字面；带 client=native 轮询也算在线', async () => {
  const dir = tmpDir('ev-sink');
  const now = clock();
  const svc = makeService(dir, { now });
  const srv = await startNotifyOnlyServer(svc);
  try {
    await svc.updateConfig({ cooldownSec: 0 });
    const web = await openSse(srv.port, '/api/notify/stream?client=web');
    await web.waitFor((s) => s.comments.includes('connected'));
    let r = await svc.test('done');
    assert.equal(r.event.sink, 'web');

    const native = await openSse(srv.port, '/api/notify/stream?client=native', { headers: NATIVE_HEADERS });
    await native.waitFor((s) => s.comments.includes('connected'));
    r = await svc.test('done');
    assert.equal(r.event.sink, 'native', 'auto：原生端连着就只给原生端');
    await web.waitFor((s) => s.events.some((e) => e.seq === r.event.seq));
    await native.waitFor((s) => s.events.some((e) => e.seq === r.event.seq));

    for (const [playOn, sink] of [['web', 'web'], ['native', 'native'], ['both', 'all']]) {
      await svc.updateConfig({ playOn });
      assert.equal((await svc.test('attention')).event.sink, sink, 'playOn=' + playOn);
    }
    await svc.updateConfig({ playOn: 'auto' });
    native.close();
    for (let i = 0; i < 50 && svc.hub.counts().native; i++) await sleep(20);
    assert.equal((await svc.test('done')).event.sink, 'web', '原生端断开后回到网页端');

    // 原生端只轮询不连流：20 秒内算在线
    const rr = await request(srv.port, 'GET', '/api/notify/recent?after=0&client=native', { headers: NATIVE_HEADERS });
    assert.equal(rr.status, 200);
    assert.equal((await svc.test('done')).event.sink, 'native');
    now.advance(25000);
    assert.equal((await svc.test('done')).event.sink, 'web', '轮询超过 20 秒没来 = 不在线');
    web.close();
  } finally { await srv.close(); await svc.dispose(); rmDir(dir); }
});

test('冒充原生端：没带对令牌的 client=native（连流 / 轮询）照样收事件，但不算在线、改不了 auto 的路由', async () => {
  const dir = tmpDir('ev-spoof');
  const logs = [];
  const svc = makeService(dir, { log: (m) => logs.push(m) });
  const srv = await startNotifyOnlyServer(svc);
  try {
    await svc.updateConfig({ cooldownSec: 0 });
    const fake = await openSse(srv.port, '/api/notify/stream?client=native');
    await fake.waitFor((s) => s.comments.includes('connected'));
    const wrong = await openSse(srv.port, '/api/notify/stream?client=native', { headers: { 'X-Soul-Token': 'wrong-token' } });
    await wrong.waitFor((s) => s.comments.includes('connected'));
    assert.deepEqual(svc.hub.counts(), { web: 0, native: 0, nativeUnverified: 2 });
    let r = await svc.test('done');
    assert.equal(r.event.sink, 'web', '没带对令牌的「原生端」不让 auto 改由它放');
    await fake.waitFor((s) => s.events.some((e) => e.seq === r.event.seq));   // 但事件照样收得到（只读接口不要令牌）
    // 跨站页面用 <img> / no-cors fetch 就能发出的 GET 轮询，也不算「原生端在轮询」
    assert.equal((await request(srv.port, 'GET', '/api/notify/recent?after=0&client=native')).status, 200);
    r = await svc.test('done');
    assert.equal(r.event.sink, 'web');
    assert.equal(svc.status().nativePolling, false);
    assert.equal(svc.status().clients.nativeUnverified, 2, '状态里单独数出来，设置页能提示');
    assert.equal(logs.filter((m) => /没带对令牌/.test(m)).length, 1, '日志限流：一分钟内只记一行');
    // 带对令牌的才算
    const real = await openSse(srv.port, '/api/notify/stream?client=native', { headers: NATIVE_HEADERS });
    await real.waitFor((s) => s.comments.includes('connected'));
    assert.equal((await svc.test('done')).event.sink, 'native');
    fake.close(); wrong.close(); real.close();
  } finally { await srv.close(); await svc.dispose(); rmDir(dir); }
});

test('冷却：同类事件在 cooldownSec 内只发一次；两类互不影响；测试事件不受冷却约束', async () => {
  const dir = tmpDir('ev-cool');
  const now = clock();
  const svc = makeService(dir, { now });
  try {
    await svc.updateConfig({ cooldownSec: 3 });
    const a1 = await svc.attention({ sessionId: 'a', text: '一' });
    assert.equal(a1.emitted, true);
    now.advance(1000);
    const a2 = await svc.attention({ sessionId: 'b', text: '二' });
    assert.deepEqual(a2, { emitted: false, why: 'cooldown' });
    const d1 = await svc.hub.emit({ kind: 'done', title: '任务完成' });
    assert.equal(d1.emitted, true, 'done 不受 attention 的冷却影响');
    const t1 = await svc.test('attention');
    assert.equal(t1.emitted, true, '测试事件不受冷却');
    now.advance(2500);
    const a3 = await svc.attention({ sessionId: 'c', text: '三' });
    assert.equal(a3.emitted, true, '过了冷却期又能发');
    assert.equal(a3.event.seq, 4, '被冷却挡掉的不占 seq');
    assert.equal(svc.status().stats.suppressed.cooldown, 1);
  } finally { await svc.dispose(); rmDir(dir); }
});

test('开关：总开关关着一条都不发；单类关着只挡那一类；测试事件照发', async () => {
  const dir = tmpDir('ev-switch');
  const svc = makeService(dir);
  try {
    await svc.updateConfig({ enabled: false, cooldownSec: 0 });
    assert.deepEqual(await svc.attention({ text: 'x' }), { emitted: false, why: 'disabled' });
    assert.deepEqual(await svc.hub.emit({ kind: 'done' }), { emitted: false, why: 'disabled' });
    assert.equal((await svc.test('done')).emitted, true, '测试按钮照样响');
    await svc.updateConfig({ enabled: true, events: { attention: { enabled: false } } });
    assert.deepEqual(await svc.attention({ text: 'x' }), { emitted: false, why: 'kind-disabled' });
    assert.equal((await svc.hub.emit({ kind: 'done', title: '任务完成' })).emitted, true);
  } finally { await svc.dispose(); rmDir(dir); }
});

test('轮询兜底：recent?after= 只给更新的；seq 落盘，重启后接着数；after 比当前还大按 0 算', async () => {
  const dir = tmpDir('ev-recent');
  const svc = makeService(dir);
  const srv = await startNotifyOnlyServer(svc);
  try {
    await svc.updateConfig({ cooldownSec: 0 });
    for (let i = 0; i < 3; i++) await svc.test('done');
    let r = await request(srv.port, 'GET', '/api/notify/recent?after=1');
    assert.equal(r.status, 200);
    assert.deepEqual(r.json.items.map((e) => e.seq), [2, 3]);
    assert.equal(r.json.seq, 3);
    r = await request(srv.port, 'GET', '/api/notify/recent');
    assert.equal(r.json.items.length, 3, '不带 after = 从头给');
    r = await request(srv.port, 'GET', '/api/notify/recent?after=999');
    assert.equal(r.json.items.length, 3, 'after 比当前 seq 大（内核状态丢过）按 0 算');
    for (const bad of ['-1', 'abc', '1.5', '1e3']) {
      const b = await request(srv.port, 'GET', '/api/notify/recent?after=' + encodeURIComponent(bad));
      assert.equal(b.status, 400, 'after=' + bad);
      assert.match(b.json.error, /非负整数/);
    }
    assert.equal((await request(srv.port, 'GET', '/api/notify/recent?client=phone')).status, 400);
    await svc.dispose();
    // 重启：seq 从磁盘接着往上数
    const svc2 = makeService(dir);
    await svc2.updateConfig({ cooldownSec: 0 });
    const ev = (await svc2.test('attention')).event;
    assert.equal(ev.seq, 4);
    await svc2.dispose();
    assert.equal(JSON.parse(fs.readFileSync(path.join(dir, 'notify', 'state.json'), 'utf8')).seq, 4);
  } finally { await srv.close(); rmDir(dir); }
});

test('断线重连：stream?after=<seq> 补发错过的（60 秒内）事件；参数不对给 400', async () => {
  const dir = tmpDir('ev-replay');
  const svc = makeService(dir);
  const srv = await startNotifyOnlyServer(svc);
  try {
    await svc.updateConfig({ cooldownSec: 0 });
    await svc.test('done');
    await svc.test('attention');
    const c = await openSse(srv.port, '/api/notify/stream?client=web&after=1');
    await c.waitFor((s) => s.events.length === 1);
    assert.equal(c.events[0].seq, 2);
    c.close();
    const plain = await openSse(srv.port, '/api/notify/stream');
    await plain.waitFor((s) => s.comments.includes('connected'));
    await sleep(50);
    assert.equal(plain.events.length, 0, '不带 after 不补发旧事件');
    plain.close();
    const bad = await request(srv.port, 'GET', '/api/notify/stream?client=phone');
    assert.equal(bad.status, 400);
    assert.match(bad.json.error, /client 只能是 web 或 native/);
    assert.equal((await request(srv.port, 'GET', '/api/notify/stream?after=x')).status, 400);
  } finally { await srv.close(); await svc.dispose(); rmDir(dir); }
});

test('事件声音：语音播报合成成功 → audio 指向缓存；失败 → 回退默认提示音并带 fallback:"chime"；常用语音被删 → 同样回退', async () => {
  const dir = tmpDir('ev-audio');
  const tts = fakeLocalTts();
  const svc = makeService(dir, { localTts: tts });
  try {
    let r = await svc.updateConfig({ cooldownSec: 0, events: { done: { sound: { mode: 'tts', text: '活干完了' } } } });
    assert.equal(r.status, 200);
    const ev = (await svc.hub.emit({ kind: 'done', title: '任务完成' })).event;
    assert.equal(ev.audio.mode, 'tts');
    assert.match(ev.audio.url, /^\/api\/notify\/audio\/[0-9a-f]{16}$/);
    assert.equal(ev.fallback, undefined);
    const id = ev.audio.url.split('/').pop();
    assert.ok(svc.audio(id).length > 44);
    assert.ok(tts.calls.some((c) => c.text === '活干完了'));

    // 合成失败 → 回退
    const broken = makeService(tmpDir('ev-audio-bad'), { localTts: fakeLocalTts({ fail: '本机语音合成失败：没有语音' }) });
    await broken.updateConfig({ cooldownSec: 0, events: { attention: { sound: { mode: 'tts', text: '来一下' } } } });
    const ev2 = (await broken.attention({ text: 'x' })).event;
    assert.equal(ev2.audio.url, '/api/notify/chime/attention');
    assert.equal(ev2.audio.mode, 'chime');
    assert.equal(ev2.fallback, 'chime');
    assert.match(ev2.fallbackReason, /没有语音/);
    await broken.dispose();
    rmDir(broken.dir.replace(/[\\/]notify$/, ''));

    // 合成太慢 → 超时回退（合成本身继续，做完进缓存）
    const slow = makeService(tmpDir('ev-audio-slow'), { localTts: fakeLocalTts({ delayMs: 400 }), eventTtsTimeoutMs: 100 });
    await slow.updateConfig({ cooldownSec: 0, events: { done: { sound: { mode: 'tts', text: '慢慢来' } } } });
    await sleep(600);   // 改配置会预先合成；等它做完再清掉，制造「缓存里没有」的场景
    for (const e of slow.cache.list()) await slow.cache.remove(e.id);
    const ev3 = (await slow.hub.emit({ kind: 'done' })).event;
    assert.equal(ev3.fallback, 'chime');
    assert.match(ev3.fallbackReason, /超过/);
    await sleep(500);
    assert.equal(slow.cache.list().length, 1, '超时后合成仍在后台完成并进了缓存');
    const ev4 = (await slow.hub.emit({ kind: 'done' })).event;
    assert.equal(ev4.audio.mode, 'tts', '下一次直接命中缓存');
    await slow.dispose();
    rmDir(slow.dir.replace(/[\\/]notify$/, ''));

    // 常用语音：存在 → 用它；删掉 → 回退
    const ph = await svc.addPhrase({ text: '老板，好了', name: '收工' });
    r = await svc.updateConfig({ events: { done: { sound: { mode: 'phrase', phraseId: ph.id } } } });
    assert.equal(r.status, 200);
    const ev5 = (await svc.hub.emit({ kind: 'done' })).event;
    assert.equal(ev5.audio.url, '/api/notify/audio/' + ph.id);
    assert.equal(ev5.audio.mode, 'phrase');
    const del = await svc.removePhrase(ph.id);
    assert.deepEqual(del.referencedBy, ['done'], '删除时告诉调用方它正被哪一类用着');
    const ev6 = (await svc.hub.emit({ kind: 'done' })).event;
    assert.equal(ev6.fallback, 'chime');
    assert.match(ev6.fallbackReason, /找不到/);
  } finally { await svc.dispose(); rmDir(dir); }
});

test('回退原因的日志说得准：常用语音被删不记成「语音失败」；合成失败、合成超时各说各的', async () => {
  const dirs = [];
  const mk = (extra) => { const d = tmpDir('ev-fblog'); dirs.push(d); const logs = []; return { logs, svc: makeService(d, { log: (m) => logs.push(m), ...extra }) }; };
  const line = (logs, kind) => logs.filter((m) => m.startsWith(kind + ' → ')).at(-1) || '';
  const a = mk({});
  const b = mk({ localTts: fakeLocalTts({ fail: '本机语音合成失败：没有语音' }) });
  const c = mk({ localTts: fakeLocalTts({ delayMs: 400 }), eventTtsTimeoutMs: 100 });
  try {
    await a.svc.updateConfig({ cooldownSec: 0 });
    const ph = await a.svc.addPhrase({ text: '收工了' });
    await a.svc.updateConfig({ events: { done: { sound: { mode: 'phrase', phraseId: ph.id } } } });
    await a.svc.hub.emit({ kind: 'done' });
    assert.doesNotMatch(line(a.logs, 'done'), /改用默认提示音/, '常用语音在的时候不回退');
    await a.svc.removePhrase(ph.id);
    await a.svc.hub.emit({ kind: 'done' });
    assert.match(line(a.logs, 'done'), /常用语音找不到了.*改用默认提示音/);
    assert.doesNotMatch(line(a.logs, 'done'), /合成/, '被删的常用语音不是「语音合成失败」');

    await b.svc.updateConfig({ cooldownSec: 0, events: { attention: { sound: { mode: 'tts', text: '来一下' } } } });
    await b.svc.hub.emit({ kind: 'attention' });
    assert.match(line(b.logs, 'attention'), /语音合成失败，改用默认提示音/);

    await c.svc.updateConfig({ cooldownSec: 0, events: { done: { sound: { mode: 'tts', text: '慢慢念' } } } });
    await c.svc.hub.emit({ kind: 'done' });   // 预先合成还在路上（400 ms），事件只等 100 ms
    assert.match(line(c.logs, 'done'), /语音合成超时，改用默认提示音/);
    await sleep(450);
  } finally {
    for (const x of [a, b, c]) await x.svc.dispose();
    for (const d of dirs) rmDir(d);
  }
});

test('旧版 settings.json（没有第二轮新增的两项）读进来补默认值；手改坏的值退回默认', () => {
  const s = sanitizeLoaded({ events: { done: { minTurnSec: 9 }, attention: { enabled: false } } });
  assert.equal(s.events.attention.minTurnSec, 3);
  assert.equal(s.events.attention.enabled, false);
  assert.equal(s.events.done.minTurnSec, 9);
  assert.equal(s.events.done.includeFederation, false);
  const bad = sanitizeLoaded({ events: { attention: { minTurnSec: 'x' }, done: { includeFederation: 'yes' } } });
  assert.equal(bad.events.attention.minTurnSec, 3);
  assert.equal(bad.events.done.includeFederation, false);
  const kept = sanitizeLoaded({ events: { attention: { minTurnSec: 0 }, done: { includeFederation: true } } });
  assert.equal(kept.events.attention.minTurnSec, 0);
  assert.equal(kept.events.done.includeFederation, true);
});

test('配置更新串行：几乎同时的两次部分更新都生效，不互相冲掉', async () => {
  const dir = tmpDir('ev-cfg');
  const svc = makeService(dir);
  try {
    const [a, b, c] = await Promise.all([
      svc.updateConfig({ volume: 30 }),
      svc.updateConfig({ playOn: 'web' }),
      svc.updateConfig({ events: { done: { minTurnSec: 9 } } }),
    ]);
    assert.deepEqual([a.status, b.status, c.status], [200, 200, 200]);
    const cfg = svc.getConfig();
    assert.equal(cfg.volume, 30);
    assert.equal(cfg.playOn, 'web');
    assert.equal(cfg.events.done.minTurnSec, 9);
    const disk = JSON.parse(fs.readFileSync(path.join(dir, 'notify', 'settings.json'), 'utf8'));
    assert.equal(disk.volume, 30);
    assert.equal(disk.playOn, 'web');
    assert.equal(disk.events.done.minTurnSec, 9);
    // 配置文件坏了：按默认值运行、状态里说清楚，下一次保存覆盖它
    fs.writeFileSync(path.join(dir, 'notify', 'settings.json'), '{ 坏了');
    const svc2 = makeService(dir);
    assert.equal(svc2.getConfig().volume, 70);
    assert.match(svc2.status().settingsError, /不是合法 JSON/);
    assert.equal((await svc2.updateConfig({ volume: 55 })).status, 200);
    assert.equal(svc2.status().settingsError, null);
    await svc2.dispose();
  } finally { await svc.dispose(); rmDir(dir); }
});

test('音量与播放端以发出那一刻的配置为准；事件里的文字被截短、不带换行', async () => {
  const dir = tmpDir('ev-vol');
  const svc = makeService(dir);
  try {
    await svc.updateConfig({ volume: 35, playOn: 'both', cooldownSec: 0 });
    const ev = (await svc.attention({ title: 't', text: '很长'.repeat(200) + '\n第二行' })).event;
    assert.equal(ev.audio.volume, 35);
    assert.equal(ev.sink, 'all');
    assert.ok(Array.from(ev.text).length <= 161);
    assert.ok(!ev.text.includes('\n'));
  } finally { await svc.dispose(); rmDir(dir); }
});
