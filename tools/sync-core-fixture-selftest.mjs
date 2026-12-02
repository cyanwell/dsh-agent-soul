import assert from 'node:assert/strict';
import path from 'node:path';
import { createSyncRuntime } from '../src/sync/core.mjs';
import { main } from './soul-sync.mjs';

const root = path.join('\\synthetic', 'sessions');
const dataRoot = path.join('\\synthetic', 'data');
const statePath = path.join(dataRoot, 'sync-state.json');
const nowBase = Date.parse('2026-11-19T12:00:00.000Z');
const makeFrames = (id, seqs, mtime = nowBase, bytes = 100, source = root) => ({
  id, p: path.join(source, id, 'session.v4.jsonl.zstd'), mtime, size: bytes,
  records: [{ type: 'session', cwd: '/fixture', agentPreset: 'fixture' }, ...seqs.map(seq => ({ type: 'user', seq, text: id + ':' + seq }))],
});
function fixtureFs(initial = []) {
  const files = new Map(initial.map(f => [path.normalize(f.p), f]));
  const state = new Map();
  const dirs = new Set([path.normalize(root), path.normalize(dataRoot)]);
  for (const f of initial) f.p = path.normalize(f.p);
  const addParents = p => { let d = path.dirname(p); while (d !== '.' && d !== '/' && d !== '\\') { dirs.add(d); const parent = path.dirname(d); if (parent === d) break; d = parent; } };
  for (const f of initial) addParents(f.p);
  const fs = {
    readFileSync(p) { if (!state.has(p)) throw new Error('ENOENT'); return state.get(p); },
    writeFileSync(p, value) { state.set(p, String(value)); },
    mkdirSync(p) { dirs.add(p); },
    readdirSync(p) {
      p = path.normalize(p);
      if (!dirs.has(p)) throw new Error('ENOENT');
      const names = new Map();
      for (const d of dirs) if (path.dirname(d) === p) names.set(path.basename(d), true);
      for (const f of files.values()) if (path.dirname(f.p) === p) names.set(path.basename(f.p), false);
      return [...names].map(([name, dir]) => ({ name, isDirectory: () => dir }));
    },
    statSync(p) { const f = files.get(p); if (!f) throw new Error('ENOENT'); return { mtimeMs: f.mtime, size: f.size }; },
    promises: {
      async readdir(p) { return fs.readdirSync(p); },
      async stat(p) {
        const f = files.get(p);
        if (f) return { mtimeMs: f.mtime, size: f.size };
        if (p.endsWith('frames.jsonl')) { const s = storeRows.get(path.basename(path.dirname(p))); if (s?.frames.length) return { size: 1 }; }
        throw new Error('ENOENT');
      },
    },
    _state: state,
    _files: files,
  };
  const storeRows = new Map();
  return { fs, state, storeRows };
}
function makeStore(rows = new Map()) {
  return {
    root: dataRoot,
    load(id) { return rows.get(id) || null; },
    create(cwd, preset, opts) { rows.set(opts.id, { frames: [{ type: 'session', meta: {} }] }); },
    append(id, type, payload) { const row = rows.get(id) || { frames: [] }; row.frames.push({ type, ...payload }); rows.set(id, row); },
  };
}
function makeReader(fs) {
  return {
    read(p) { const f = fs._files.get(p); if (!f) throw new Error('missing synthetic input'); return { records: f.records, endOffset: f.size }; },
    async readAsync(p) { const f = fs._files.get(p); if (!f) throw new Error('missing synthetic input'); return { records: f.records, endOffset: f.size, yields: 0, maxBlockMs: 0 }; },
    async readTail(p, { fromOffset }) { const f = fs._files.get(p); if (!f) throw new Error('missing synthetic input'); return { records: f.records.filter(r => r.type !== 'session' && r.seq >= fromOffset), endOffset: f.size, yields: 0, maxBlockMs: 0 }; },
    toFrames(records) { return { frames: records.filter(r => r.type !== 'session').map(r => ({ type: r.type, t: '2026-11-19T12:00:00.000Z', text: r.text, meta: { seq: r.seq } })) }; },
  };
}
function makeClock() {
  let n = nowBase + 1_000_000;
  return { now: () => n++, parse: v => Date.parse(v), create: v => new Date(v === undefined ? n++ : v) };
}
function runtime({ fs, store, reader, logger, ...opts }) {
  return createSyncRuntime({ fs, path, store, reader: reader || makeReader(fs), logger: logger || { log() {}, error() {} }, sourceRoot: root, statePath, clock: makeClock(), ...opts });
}
const tests = [];
const test = (name, fn) => tests.push([name, fn]);

test('CLI --dry with synthetic --src reports paths but writes neither store nor state', async () => {
  const source = path.join('\\synthetic', 'cli-dry'); const f = makeFrames('dry-one', [1, 2], nowBase, 100, source);
  const fx = fixtureFs([f]); const logs = [];
  await main(['--src', source, '--dry'], { config: { dataDir: dataRoot }, store: makeStore(fx.storeRows), fs: fx.fs, reader: makeReader(fx.fs), clock: makeClock(), logger: { log: x => logs.push(x), error() {} } });
  assert.equal(fx.storeRows.size, 0); assert.equal(fx.state.has(statePath), false);
  assert(logs.some(x => x.includes('写了 2 帧')), JSON.stringify(logs)); assert(logs.some(x => x.includes('--dry：没有真的写')));
  assert(logs.some(x => x.includes(statePath)));
});

test('CLI --src and --since select only matching synthetic mtime', async () => {
  const source = path.join('\\synthetic', 'cli-since'); const a = makeFrames('src-old', [1], nowBase - 100_000, 100, source); const b = makeFrames('src-new', [1], nowBase + 100_000, 100, source);
  const fx = fixtureFs([a, b]); const logs = [];
  await main(['--src', source, '--since', new Date(nowBase).toISOString()], { config: { dataDir: dataRoot }, store: makeStore(fx.storeRows), fs: fx.fs, reader: makeReader(fx.fs), clock: makeClock(), logger: { log: x => logs.push(x), error() {} } });
  assert.equal(fx.storeRows.get('src-new')?.frames.length, 2); assert.equal(fx.storeRows.has('src-old'), false);
  assert.equal(fx.storeRows.has('src-old'), false);
});

test('container seq dedupe bootstraps missing state watermark', () => {
  const f = makeFrames('dedupe', [1, 2, 3]); const fx = fixtureFs([f]);
  fx.storeRows.set('dedupe', { frames: [{ type: 'session' }, { type: 'user', meta: { seq: 2 } }] });
  const result = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) }).round();
  assert.equal(result.wrote, 1); assert.deepEqual(fx.storeRows.get('dedupe').frames.map(x => x.meta?.seq).filter(Boolean), [2, 3]);
  assert.equal(JSON.parse(fx.state.get(statePath)).sessions.dedupe, 3);
});

test('async default batch is 40 and notes cap at 12', async () => {
  const files = Array.from({ length: 45 }, (_, i) => makeFrames('batch-' + String(i).padStart(2, '0'), [1], nowBase + i * 1000));
  const fx = fixtureFs(files); const logs = [];
  const result = await runtime({ fs: fx.fs, store: makeStore(fx.storeRows), logger: { log: x => logs.push(x) } }).roundAsync({ yieldMs: 1 });
  assert.equal(result.files, 40); assert.equal(result.wrote, 40); assert.equal(fx.storeRows.size, 40); assert(result.yields > 0);
  assert(logs[0].includes('还剩 5 个排队')); assert.equal(logs.filter(x => x.startsWith('  + ')).length, 12);
});

test('async incremental offset tail reads from checkpoint and advances offset', async () => {
  const f = makeFrames('offset', [1, 2, 3], nowBase, 300); const fx = fixtureFs([f]);
  fx.state.set(statePath, JSON.stringify({ sessions: { offset: 1 }, offsets: { offset: 100 }, at: null }));
  fx.storeRows.set('offset', { frames: [{ type: 'session' }, { type: 'user', meta: { seq: 1 } }] });
  const calls = []; const reader = makeReader(fx.fs); reader.readTail = async (p, o) => { calls.push(o.fromOffset); return { records: [{ type: 'user', seq: 2, text: 'offset:2' }, { type: 'user', seq: 3, text: 'offset:3' }], endOffset: 300, yields: 0 }; };
  const result = await runtime({ fs: fx.fs, store: makeStore(fx.storeRows), reader }).roundAsync({ yieldMs: 999999 });
  assert.deepEqual(calls, [100]); assert.equal(result.wrote, 2);
  const saved = JSON.parse(fx.state.get(statePath)); assert.equal(saved.sessions.offset, 3); assert.equal(saved.offsets.offset, 300);
});

test('abort checkpoints appended frame and preserves global at', async () => {
  const f = makeFrames('abort', [1, 2, 3]); const fx = fixtureFs([f]);
  fx.state.set(statePath, JSON.stringify({ sessions: {}, at: '2026-11-18T00:00:00.000Z' }));
  let stop = false; const store = makeStore(fx.storeRows); const append = store.append;
  store.append = (...args) => { append(...args); if (!fx.storeRows.get('abort').frames.some(x => x.type === 'session')) stop = true; };
  // create() materializes a session header; stop after the first content append instead.
  store.append = (...args) => { append(...args); if (++store.appendCount === 1) stop = true; }; store.appendCount = 0;
  const result = await runtime({ fs: fx.fs, store }).roundAsync({ yieldMs: 999999, shouldStop: () => stop });
  assert.equal(result.aborted, true); assert.equal(fx.storeRows.get('abort').frames.length, 2);
  const checkpoint = JSON.parse(fx.state.get(statePath)); assert.equal(checkpoint.sessions.abort, 1); assert.equal(checkpoint.at, '2026-11-18T00:00:00.000Z');
});

test('busy round rejects overlap; cancel and quiesce settle', async () => {
  const f = makeFrames('busy', [1]); const fx = fixtureFs([f]); let release;
  const gate = new Promise(resolve => { release = resolve; }); const reader = makeReader(fx.fs);
  reader.readAsync = async p => { await gate; return makeReader(fx.fs).readAsync(p); };
  const rt = runtime({ fs: fx.fs, store: makeStore(fx.storeRows), reader }); const first = rt.roundAsync({ yieldMs: 999999 });
  assert.equal((await rt.roundAsync()).busy, true); rt.cancelSync(); release();
  assert.equal((await first).aborted, true); assert.equal(await rt.syncQuiesce(50), true);
});

test('watch immediately runs, registers 5000ms timer, and stop clears it', async () => {
  const f = makeFrames('watch', [1]); const fx = fixtureFs([f]); const logs = []; let timerFn; let intervalMs; let cleared;
  const handle = await main(['--src', root, '--watch'], { config: { dataDir: dataRoot }, store: makeStore(fx.storeRows), fs: fx.fs, reader: makeReader(fx.fs), clock: makeClock(), logger: { log: x => logs.push(x), error() {} }, setInterval(fn, ms) { timerFn = fn; intervalMs = ms; return 73; }, clearInterval(id) { cleared = id; } });
  assert(fx.storeRows.has('watch')); assert(logs.some(x => x.includes('每 5 秒'))); assert(logs.some(x => x.includes(statePath)));
  assert.equal(intervalMs, 5000); assert.equal(handle.timer, 73); handle.stop(); assert.equal(cleared, 73);
  timerFn(); assert.equal(fx.storeRows.get('watch').frames.length, 2);
});

// ★ 第二轮复核修：旧状态文件里的时间水位不再参与挑文件 —— 1.2.6 在目录读不出时照样把它推到当前时间，
//   信它就会把「升级前同步过、之后又改过」的会话一直跳过（实测）。没记过账的文件一律处理（按 seq 去重，不重复写）。
test('legacy state: the old time watermark is not trusted; unrecorded files are all processed (no duplicates)', () => {
  const recentAt = new Date(nowBase).toISOString();
  const changedAfterSync = makeFrames('legacy-changed', [1, 2, 3, 4, 5, 6, 7, 8, 9, 10], nowBase - 86_400_000);
  const neverSynced = makeFrames('legacy-never', [1], nowBase - 86_400_000);
  const fx = fixtureFs([changedAfterSync, neverSynced]);
  fx.storeRows.set('legacy-changed', { frames: [{ type: 'session' }, ...[1, 2, 3, 4, 5].map((s) => ({ type: 'user', meta: { seq: s } }))] });
  fx.state.set(statePath, JSON.stringify({ sessions: { 'legacy-changed': 5 }, at: recentAt }));
  const rt = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) });
  const result = rt.round();
  assert.equal(result.files, 2);
  assert.equal(fx.storeRows.get('legacy-changed').frames.length, 11, '补上 seq 6..10，没有重复写 1..5');
  assert.equal(fx.storeRows.has('legacy-never'), true);
  assert.equal(rt.round().files, 0, '记账之后不再重读');
});

test('an aborted full read does not leave the tail offset at the end (the remaining frames are not lost)', async () => {
  // 按「字节偏移」工作的假读取器：第 i 条记录在偏移 i*10；整份读的 endOffset 是最后一条的偏移
  const seqs = Array.from({ length: 200 }, (_, i) => i + 1);
  const f = makeFrames('abort-tail', seqs, nowBase - 86_400_000, 2010);
  const fx = fixtureFs([f]);
  const reader = {
    read() { return { records: f.records, endOffset: (f.records.length - 1) * 10 }; },
    async readAsync() { return { records: f.records, endOffset: (f.records.length - 1) * 10, yields: 0, maxBlockMs: 0 }; },
    async readTail(p, { fromOffset }) { return { records: f.records.filter((r, i) => i * 10 >= fromOffset && r.type !== 'session'), endOffset: (f.records.length - 1) * 10, yields: 0 }; },
    toFrames: makeReader(fx.fs).toFrames,
  };
  let stop = false;
  const store = makeStore(fx.storeRows);
  const append = store.append;
  let n = 0;
  store.append = (...a) => { append(...a); if (++n === 50) stop = true; };
  const r1 = await runtime({ fs: fx.fs, store, reader }).roundAsync({ yieldMs: 0, shouldStop: () => stop });
  assert.equal(r1.aborted, true);
  const saved = JSON.parse(fx.state.get(statePath));
  assert.equal((saved.offsets || {})['abort-tail'], undefined, '中止时不能留下指向文件末尾的偏移');
  stop = false;
  const r2 = await runtime({ fs: fx.fs, store, reader }).roundAsync({ yieldMs: 999999 });
  assert.equal(r2.aborted, false);
  const got = fx.storeRows.get('abort-tail').frames.map((x) => x.meta && x.meta.seq).filter(Boolean);
  assert.equal(got.length, 200, '200 帧一帧不少');
  assert.equal(new Set(got).size, 200, '也没有重复');
});

test('a transient I/O error is retried next round instead of being booked as done', () => {
  const f = makeFrames('io-flaky', [1, 2], nowBase - 86_400_000);
  const fx = fixtureFs([f]);
  const reader = makeReader(fx.fs);
  let busy = true;
  const read = reader.read;
  reader.read = (p) => { if (busy) { const e = new Error('EBUSY: simulated'); e.code = 'EBUSY'; throw e; } return read(p); };
  const logs = [];
  const rt = runtime({ fs: fx.fs, store: makeStore(fx.storeRows), reader, logger: { log: (x) => logs.push(x) } });
  assert.equal(rt.round().skipped, 1);
  assert.equal((JSON.parse(fx.state.get(statePath)).mtimes || {})['io-flaky'], undefined, 'I/O 错误不记账');
  assert.ok(logs.some((x) => x.includes('io-flaky')), '日志里写明是哪个会话读不出');
  busy = false;
  assert.equal(rt.round().wrote, 2, '下一轮重试成功');
});

test('backlog drains across rounds; the time watermark only advances once caught up', async () => {
  const files = Array.from({ length: 45 }, (_, i) => makeFrames('drain-' + String(i).padStart(2, '0'), [1], nowBase + i * 1000));
  const fx = fixtureFs(files);
  const rt = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) });
  const r1 = await rt.roundAsync({ yieldMs: 999999 });
  assert.equal(r1.files, 40); assert.equal(r1.backlog, 5);
  assert.equal(JSON.parse(fx.state.get(statePath)).at ?? null, null, '还有积压：不推进 at');
  const r2 = await rt.roundAsync({ yieldMs: 999999 });
  assert.equal(r2.files, 5, '第二轮只处理剩下的 5 个（处理过的不再重读）'); assert.equal(r2.backlog, 0);
  assert.equal(fx.storeRows.size, 45);
  assert.ok(JSON.parse(fx.state.get(statePath)).at, '追平之后才推进 at');
  const r3 = rt.round();
  assert.equal(r3.files, 0, '都没变：一个都不读');
});

test('a changed file is re-read even if it is older than the watermark', () => {
  const f = makeFrames('changed', [1], nowBase); const fx = fixtureFs([f]);
  const rt = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) });
  assert.equal(rt.round().wrote, 1);
  f.records.push({ type: 'user', seq: 2, text: 'changed:2' }); f.size += 10;   // mtime 没动，大小变了
  assert.equal(rt.round().wrote, 1);
  assert.equal(fx.storeRows.get('changed').frames.length, 3);
});

test('unreadable source root: nothing is saved and the watermark does not move', async () => {
  const fx = fixtureFs([]);
  fx.state.set(statePath, JSON.stringify({ sessions: { x: 1 }, at: '2026-11-18T00:00:00.000Z' }));
  const before = fx.state.get(statePath);
  const logs = [];
  const rt = createSyncRuntime({ fs: fx.fs, path, store: makeStore(fx.storeRows), reader: makeReader(fx.fs), logger: { log: (x) => logs.push(x), error() {} }, sourceRoot: path.join('\\synthetic', 'unplugged'), statePath, clock: makeClock() });
  const a = rt.round(); const b = await rt.roundAsync({ yieldMs: 999999 });
  assert.equal(a.unreadable, true); assert.equal(b.unreadable, true);
  assert.equal(fx.state.get(statePath), before, '水位文件一个字没变');
  assert.equal(logs.filter((x) => x.includes('读不出')).length, 1, '只说一次，不刷屏');
});

test('switching the source root resets per-file marks and the time watermark (seq watermarks stay)', () => {
  const f = makeFrames('moved', [1, 2], nowBase); const fx = fixtureFs([f]);
  fx.state.set(statePath, JSON.stringify({ sessions: { moved: 1 }, at: new Date(nowBase + 10_000_000).toISOString(), sourceRoot: path.join('\\synthetic', 'old-root'), mtimes: { moved: Math.round(nowBase) + ':' + f.size } }));
  const result = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) }).round();
  assert.equal(result.files, 1, '换了目录：不信旧目录的逐文件记录');
  assert.equal(result.wrote, 1, 'seq 水位仍然有效：只写 seq 2');
  const saved = JSON.parse(fx.state.get(statePath));
  assert.equal(saved.sourceRoot, root);
});

test('a permanently unreadable file is not retried every round once it is stable', () => {
  const stable = makeFrames('broken-old', [1], nowBase - 86_400_000); stable.records = [];   // 没有 session 头
  const fresh = makeFrames('broken-new', [1], nowBase + 2_000_000); fresh.records = [];
  const fx = fixtureFs([stable, fresh]);
  const rt = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) });
  const r1 = rt.round();
  assert.equal(r1.skipped, 2);
  const marks = JSON.parse(fx.state.get(statePath)).mtimes || {};
  assert.ok(marks['broken-old'], '稳定的坏文件记账（等它变了再试）');
  assert.equal(marks['broken-new'], undefined, '还在写的不记账（下一轮再看）');
  assert.equal(JSON.parse(fx.state.get(statePath)).at ?? null, null, '有还在写的：不推进 at');
});

test('corrupt state JSON falls back to empty sessions and null at', () => {
  const f = makeFrames('bad-state', [1], nowBase - 86_400_000); const fx = fixtureFs([f]);
  fx.state.set(statePath, '{not-json');
  const result = runtime({ fs: fx.fs, store: makeStore(fx.storeRows) }).round();
  assert.equal(result.wrote, 1);
  assert.equal(JSON.parse(fx.state.get(statePath)).sessions['bad-state'], 1);
});

test('wrapper ignores unknown args and preserves missing/duplicate value semantics', async () => {
  const source = path.join('\\synthetic', 'args');
  // ★ 2026-12-02 复核修：默认来源以前是占位符 '<DshHome>/home/sessions'（这条测试原来测的就是它），
  //   现在取 config.sync.sourceRoot（与 core 同一条判据）
  const defaultRoot = path.join('\\synthetic', 'configured');
  const fallback = makeFrames('arg-default-src', [1], nowBase, 100, defaultRoot);
  const selected = makeFrames('arg-first-src', [1], nowBase, 100, source);
  const ignored = makeFrames('arg-second-src', [1], nowBase, 100, path.join('\\synthetic', 'second'));
  const fx = fixtureFs([fallback, selected, ignored]);
  const logger = { log() {}, error() {} };
  const cfg = { dataDir: dataRoot, sync: { sourceRoot: defaultRoot, enabled: false } };
  await main(['--unknown', '--src', '', '--since'], { config: cfg, store: makeStore(fx.storeRows), fs: fx.fs, reader: makeReader(fx.fs), clock: makeClock(), logger });
  assert.equal(fx.storeRows.has('arg-default-src'), true, '--src missing value uses config.sync.sourceRoot (CLI ignores sync.enabled); --since missing value uses null');
  assert.equal(fx.storeRows.has('arg-first-src'), false);
  const fx2 = fixtureFs([fallback, selected, ignored]);
  await main(['--src', source, '--src', path.join('\\synthetic', 'second'), '--unknown'], { config: { dataDir: dataRoot }, store: makeStore(fx2.storeRows), fs: fx2.fs, reader: makeReader(fx2.fs), clock: makeClock(), logger });
  assert.equal(fx2.storeRows.has('arg-first-src'), true, 'duplicate --src uses first occurrence');
  assert.equal(fx2.storeRows.has('arg-second-src'), false);
  const fx3 = fixtureFs([]);
  await assert.rejects(
    main([], { config: { dataDir: dataRoot }, configModule: {}, store: makeStore(fx3.storeRows), fs: fx3.fs, reader: makeReader(fx3.fs), clock: makeClock(), logger }),
    (e) => e.code === 'USAGE' || /DSH 会话目录/.test(e.message),
    'no --src and nothing configured → usage error, no state written',
  );
  assert.equal(fx3.state.has(statePath), false);
});

test('misaligned tail falls back to injected full reader', async () => {
  const f = makeFrames('misaligned', [1, 2], nowBase, 300); const fx = fixtureFs([f]);
  fx.state.set(statePath, JSON.stringify({ sessions: { misaligned: 0 }, offsets: { misaligned: 100 }, at: null }));
  fx.storeRows.set('misaligned', { frames: [{ type: 'session' }] });
  const reader = makeReader(fx.fs); let tailCalls = 0; let fullCalls = 0;
  reader.readTail = async () => { tailCalls++; return { records: [], endOffset: 300, misaligned: true, yields: 0 }; };
  reader.readAsync = async p => { fullCalls++; return makeReader(fx.fs).readAsync(p); };
  const result = await runtime({ fs: fx.fs, store: makeStore(fx.storeRows), reader }).roundAsync({ yieldMs: 999999 });
  assert.equal(tailCalls, 1); assert.equal(fullCalls, 1);
  assert.equal(result.wrote, 2);
  assert.equal(fx.storeRows.get('misaligned').frames.map(x => x.meta?.seq).filter(Boolean).join(','), '1,2');
});

let failures = 0;
for (const [name, fn] of tests) {
  if (process.env.SYNC_FIXTURE_ONLY && !name.includes(process.env.SYNC_FIXTURE_ONLY)) continue;
  console.log('RUN ' + name);
  try { await fn(); console.log('PASS ' + name); }
  catch (error) { failures++; console.error('FAIL ' + name + '\n' + (error?.stack || error)); }
}
console.log('RESULT ' + (tests.length - failures) + '/' + tests.length + ' passed');
if (failures) process.exitCode = 1;
