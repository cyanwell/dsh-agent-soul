// 提示音 · 语音缓存与常用语音库：缓存键、并发只合成一次、LRU 淘汰、固定 / 被引用的永不淘汰、落盘与恢复。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { createAudioCache, cacheKey, cacheKeyString, cacheIdOf, phraseView, defaultPhraseName } from '../src/notify/cache.mjs';
import { parseWav } from '../src/notify/wav.mjs';
import { tmpDir, rmDir, toneWav, sleep } from './notify-helpers.mjs';

const parts = (text, extra = {}) => ({ engine: 'local', voice: '', rate: '0', model: '', host: '', text, ...extra });

function clock(start = 1_700_000_000_000) {
  let t = start;
  const now = () => t;
  now.advance = (ms) => { t += ms; };
  return now;
}

test('缓存键 = sha256(engine|voice|rate|model|host|text)，id 取前 16 位十六进制', () => {
  const p = { engine: 'api', voice: 'alloy', rate: '', model: 'tts-1', host: 'api.example.com', text: '任务完成了' };
  assert.equal(cacheKeyString(p), 'api|alloy||tts-1|api.example.com|任务完成了');
  const expect = crypto.createHash('sha256').update('api|alloy||tts-1|api.example.com|任务完成了', 'utf8').digest('hex');
  assert.equal(cacheKey(p), expect);
  assert.equal(cacheIdOf(p), expect.slice(0, 16));
  assert.match(cacheIdOf(p), /^[0-9a-f]{16}$/);
  // 任何一段不同，键就不同
  for (const k of ['engine', 'voice', 'rate', 'model', 'host', 'text']) {
    assert.notEqual(cacheIdOf({ ...p, [k]: p[k] + 'x' }), cacheIdOf(p), k + ' 参与缓存键');
  }
  const nm = defaultPhraseName('  一句  很长很长很长很长很长很长很长很长很长很长的话  ');
  assert.equal(Array.from(nm).length, 25, '超过 24 字截断并加省略号');
  assert.ok(nm.startsWith('一句 很长') && nm.endsWith('…'), nm);
  assert.equal(defaultPhraseName('短句'), '短句');
});

test('命中缓存不再合成；文件、时长、索引都落盘', async () => {
  const dir = tmpDir('cache-hit');
  try {
    let n = 0;
    const cache = createAudioCache({ dir });
    const synth = async () => { n += 1; return toneWav({ ms: 250 }); };
    const r1 = await cache.getOrCreate(parts('你好'), synth);
    assert.equal(r1.cached, false);
    assert.equal(n, 1);
    assert.match(r1.entry.id, /^[0-9a-f]{16}$/);
    assert.ok(fs.existsSync(path.join(dir, r1.entry.id + '.wav')));
    assert.equal(r1.entry.durationMs, 250);
    assert.equal(r1.entry.bytes, fs.statSync(path.join(dir, r1.entry.id + '.wav')).size);
    const r2 = await cache.getOrCreate(parts('你好'), synth);
    assert.equal(r2.cached, true);
    assert.equal(n, 1, '第二次命中，不再合成');
    assert.equal(r2.entry.id, r1.entry.id);
    const idx = JSON.parse(fs.readFileSync(path.join(dir, 'index.json'), 'utf8'));
    assert.equal(idx.items[r1.entry.id].text, '你好');
    assert.ok(parseWav(cache.read(r1.entry.id)).durationMs === 250);
    const v = phraseView(r1.entry);
    for (const k of ['id', 'name', 'text', 'engine', 'voice', 'bytes', 'durationMs', 'createdAt', 'lastUsedAt', 'uses', 'pinned']) assert.ok(k in v, '条目有字段 ' + k);
    assert.match(v.createdAt, /^\d{4}-\d{2}-\d{2}T/);
  } finally { rmDir(dir); }
});

test('同一个键并发合成只合成一次', async () => {
  const dir = tmpDir('cache-inflight');
  try {
    let n = 0;
    const cache = createAudioCache({ dir });
    const synth = async () => { n += 1; await sleep(60); return toneWav(); };
    const rs = await Promise.all(Array.from({ length: 6 }, () => cache.getOrCreate(parts('并发'), synth)));
    assert.equal(n, 1, '6 个并发请求只合成一次');
    assert.equal(new Set(rs.map((r) => r.entry.id)).size, 1);
    // 合成失败：在途的一起失败，下一次重新合成
    let m = 0;
    const bad = async () => { m += 1; await sleep(20); throw new Error('坏了'); };
    const out = await Promise.allSettled([cache.getOrCreate(parts('失败'), bad), cache.getOrCreate(parts('失败'), bad)]);
    assert.ok(out.every((x) => x.status === 'rejected'));
    assert.equal(m, 1);
    await assert.rejects(cache.getOrCreate(parts('失败'), bad));
    assert.equal(m, 2, '失败不进缓存，下一次重新合成');
  } finally { rmDir(dir); }
});

test('淘汰：超过 maxEntries 按最近使用时间淘汰，刚用过的留下', async () => {
  const dir = tmpDir('cache-lru');
  try {
    const now = clock();
    const cache = createAudioCache({ dir, now, getLimits: () => ({ maxEntries: 3, maxMB: 50 }) });
    const ids = [];
    for (const t of ['一', '二', '三']) { ids.push((await cache.getOrCreate(parts(t), async () => toneWav())).entry.id); now.advance(1000); }
    // 用一下「一」：它变成最近使用的
    await cache.getOrCreate(parts('一'), async () => { throw new Error('不该合成'); });
    now.advance(1000);
    const four = (await cache.getOrCreate(parts('四'), async () => toneWav())).entry.id;
    const left = cache.list().map((e) => e.text).sort();
    assert.deepEqual(left, ['一', '三', '四'].sort(), '淘汰的是最久没用的「二」');
    assert.ok(!fs.existsSync(path.join(dir, ids[1] + '.wav')), '被淘汰的音频文件也删了');
    assert.ok(fs.existsSync(path.join(dir, four + '.wav')));
    // markUsed 也算「用过」
    cache.markUsed(ids[2]);
    now.advance(1000);
    await cache.getOrCreate(parts('五'), async () => toneWav());
    assert.deepEqual(cache.list().map((e) => e.text).sort(), ['三', '四', '五'].sort());
    assert.equal(cache.get(ids[2]).uses, 1);
  } finally { rmDir(dir); }
});

test('淘汰：固定的永不淘汰、也不占名额；被事件配置引用的同样保护', async () => {
  const dir = tmpDir('cache-pin');
  try {
    const now = clock();
    let protectedIds = new Set();
    const cache = createAudioCache({ dir, now, getLimits: () => ({ maxEntries: 2, maxMB: 1 }), getProtected: () => protectedIds });
    const pinned = (await cache.getOrCreate(parts('固定的'), async () => toneWav(), { pin: true, name: '我的常用' })).entry;
    assert.equal(pinned.pinned, true);
    assert.equal(pinned.name, '我的常用');
    now.advance(1000);
    const ref = (await cache.getOrCreate(parts('被引用的'), async () => toneWav())).entry;
    protectedIds = new Set([ref.id]);
    for (let i = 0; i < 6; i++) { now.advance(1000); await cache.getOrCreate(parts('临时' + i), async () => toneWav()); }
    const texts = cache.list().map((e) => e.text);
    assert.ok(texts.includes('固定的'), '固定的永不淘汰');
    assert.ok(texts.includes('被引用的'), '正被事件配置用着的不淘汰');
    assert.equal(texts.filter((t) => t.startsWith('临时')).length, 2, '未固定的只留 maxEntries 条（固定 / 被引用的不占名额）');
    assert.deepEqual(texts.filter((t) => t.startsWith('临时')).sort(), ['临时4', '临时5']);
    assert.equal(cache.list()[0].text, '固定的', '列表里固定的排前面');

    assert.ok(cache.has(pinned.id) && cache.has(ref.id));
  } finally { rmDir(dir); }
});

test('淘汰：条数没超、但总大小超过 maxMB 时也按最近使用淘汰', async () => {
  const dir = tmpDir('cache-mb');
  try {
    const now = clock();
    const cache = createAudioCache({ dir, now, getLimits: () => ({ maxEntries: 100, maxMB: 1 }) });
    const big = () => toneWav({ ms: 13000 });   // 16kHz × 2B × 13s ≈ 416KB：1MB 只放得下两条
    const pinned = (await cache.getOrCreate(parts('固定的大段'), async () => big(), { pin: true })).entry;
    for (let i = 0; i < 4; i++) { now.advance(1000); await cache.getOrCreate(parts('大' + i), async () => big()); }
    const unpinned = cache.list().filter((e) => !e.pinned);
    assert.deepEqual(unpinned.map((e) => e.text).sort(), ['大2', '大3'], '留下最近的两条');
    assert.ok(unpinned.reduce((a, e) => a + e.bytes, 0) <= 1048576);
    assert.ok(cache.has(pinned.id), '固定的那条不算进 maxMB，也不淘汰');
  } finally { rmDir(dir); }
});

test('单条就超过上限：刚合成的那条这一轮不淘汰（不会把要返回的文件删掉）', async () => {
  const dir = tmpDir('cache-keep');
  try {
    const cache = createAudioCache({ dir, getLimits: () => ({ maxEntries: 1, maxMB: 1 }) });
    const r = await cache.getOrCreate(parts('超大'), async () => toneWav({ ms: 40000 }));   // ≈1.28MB
    assert.ok(cache.has(r.entry.id));
    assert.ok(cache.read(r.entry.id).length > 1048576);
  } finally { rmDir(dir); }
});

test('改名 / 固定 / 取消固定 / 删除；重新打开读回同样的库', async () => {
  const dir = tmpDir('cache-persist');
  try {
    const cache = createAudioCache({ dir });
    const e = (await cache.getOrCreate(parts('常用一句'), async () => toneWav())).entry;
    const e2 = (await cache.getOrCreate(parts('另一句'), async () => toneWav())).entry;
    await cache.update(e.id, { name: '开工', pinned: true });
    assert.equal(cache.get(e.id).name, '开工');
    assert.equal(cache.get(e.id).pinned, true);
    await cache.update(e.id, { pinned: false });
    assert.equal(cache.get(e.id).pinned, false, '取消固定后仍在库里（不当场淘汰）');
    await cache.update(e.id, { pinned: true });
    assert.equal(await cache.remove(e2.id), true);
    assert.equal(await cache.remove(e2.id), false);
    assert.ok(!fs.existsSync(path.join(dir, e2.id + '.wav')));
    assert.equal(await cache.update('0123456789abcdef', { name: 'x' }), null);
    cache.markUsed(e.id);
    await cache.flush();

    const again = createAudioCache({ dir });
    const got = again.get(e.id);
    assert.equal(got.name, '开工');
    assert.equal(got.pinned, true);
    assert.equal(got.uses, 1);
    assert.equal(got.text, '常用一句');
    assert.equal(again.list().length, 1);
  } finally { rmDir(dir); }
});

test('索引坏了不删音频：没登记的 wav 作为「恢复的语音」挂回来；中断留下的 .tmp 清掉', async () => {
  const dir = tmpDir('cache-recover');
  try {
    const cache = createAudioCache({ dir });
    const e = (await cache.getOrCreate(parts('还在'), async () => toneWav({ ms: 500 }), { pin: true })).entry;
    fs.writeFileSync(path.join(dir, 'index.json'), '{ 坏掉的 json');
    fs.writeFileSync(path.join(dir, 'abc.wav.123.tmp'), 'half');
    const again = createAudioCache({ dir });
    const got = again.get(e.id);
    assert.ok(got, '音频没被删');
    assert.equal(got.name, '（恢复的语音）');
    assert.equal(got.durationMs, 500);
    assert.equal(got.pinned, false);
    assert.ok(!fs.existsSync(path.join(dir, 'abc.wav.123.tmp')));
    // 只读模式：不合成新的、也不删 .tmp
    fs.writeFileSync(path.join(dir, 'x.tmp'), 'half');
    const ro = createAudioCache({ dir, readonly: true });
    await assert.rejects(ro.getOrCreate(parts('新的'), async () => toneWav()), /只读/);
    assert.ok(fs.existsSync(path.join(dir, 'x.tmp')));
  } finally { rmDir(dir); }
});
