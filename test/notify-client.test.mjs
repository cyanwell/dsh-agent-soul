// 提示音 · 网页播放器（src/web/notify-client.js）的行为：在 node:vm 里模拟同一个浏览器的几个同源页面。
//
// ★ 模拟了这些（只够这个脚本用，不是通用浏览器）：
//   · Web Locks：同名锁排队，拿锁的回调返回的 Promise 不完成就一直攥着；页面关掉 / 崩掉自动放锁；
//     ifAvailable：锁被占着（或有人在排队）时回调立刻收到 null；
//   · BroadcastChannel：同名频道发给别的页面（异步）；localStorage：同一个浏览器共用一份
//     （storageLag:true 时按真浏览器的样子：每个页面各有一份缓存，别的页面的改动过一会儿才同步过来）；
//   · 定时器走虚拟时钟；后台页面的定时器按浏览器的做法对齐到整秒（约 1 秒一次）；
//   · EventSource / fetch / AudioContext 都是假的：AudioContext 只有在页面被点过（有用户手势）之后才能 resume。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const SRC = fs.readFileSync(path.join(HERE, '..', 'src', 'web', 'notify-client.js'), 'utf8');

const settle = async (n = 12) => { for (let i = 0; i < n; i++) await new Promise((r) => setImmediate(r)); };

function createBrowser({ start = 1_700_000_000_400, storage = true, storageLag = false } = {}) {
  const b = {
    now: start,
    timers: [],
    nextTimer: 1,
    storage: new Map(),
    locks: new Map(),
    channels: [],
    streams: [],
    pages: [],
    recent: [],          // /api/notify/recent 返回的事件
  };

  const lockOf = (name) => {
    if (!b.locks.has(name)) b.locks.set(name, { holder: null, queue: [] });
    return b.locks.get(name);
  };
  function pump(name) {
    const L = lockOf(name);
    while (!L.holder && L.queue.length) {
      const req = L.queue.shift();
      if (req.page.closed) continue;
      L.holder = req;
      let p;
      try { p = Promise.resolve(req.cb({ name })); } catch (e) { p = Promise.reject(e); }
      p.then((v) => { release(name, req); req.resolve(v); }, (e) => { release(name, req); req.reject(e); });
    }
  }
  function release(name, req) {
    const L = lockOf(name);
    if (L.holder !== req) return;
    L.holder = null;
    queueMicrotask(() => pump(name));
  }

  function addTimer(page, fn, ms, every) {
    let delay = Math.max(0, Number(ms) || 0);
    if (page.hidden) delay = Math.ceil((b.now + delay) / 1000) * 1000 - b.now;   // 后台页：对齐到整秒
    const t = { id: b.nextTimer++, at: b.now + delay, fn, page, every: every ? Math.max(1, delay) : 0 };
    b.timers.push(t);
    return t.id;
  }
  const clearTimer = (id) => { b.timers = b.timers.filter((t) => t.id !== id); };

  /** 虚拟时钟往前走 ms：按时间顺序跑到期的定时器，每跑一个都把微任务 / 广播清空。 */
  b.advance = async (ms) => {
    const target = b.now + ms;
    await settle();
    for (;;) {
      const due = b.timers.filter((t) => t.at <= target && !t.page.closed).sort((x, y) => x.at - y.at || x.id - y.id)[0];
      if (!due) break;
      b.now = Math.max(b.now, due.at);
      if (due.every) due.at += due.every; else clearTimer(due.id);
      try { due.fn(); } catch { /* 页面脚本的错不影响别的页面 */ }
      await settle();
    }
    b.now = target;
    await settle();
  };

  // locksDenied：有 navigator.locks，但一请求就 SecurityError（浏览器阻止本站 Cookie 时的样子，Edge 实测）
  b.openPage = async (name, { locks = true, visible = true, locksDenied = false } = {}) => {
    const page = { name, closed: false, hidden: !visible, activated: false, played: [], hints: [], fetches: [], winListeners: {}, docListeners: {}, ctx: null };
    class FakeDate extends Date { static now() { return b.now; } }
    class FakeES {
      constructor(url) { this.url = url; this.readyState = 0; this.page = page; this.onopen = null; this.onmessage = null; this.onerror = null; b.streams.push(this); }
      close() { this.readyState = 2; }
      open() { this.readyState = 1; if (this.onopen) this.onopen({}); }
      send(ev) { if (this.readyState !== 2 && this.onmessage) this.onmessage({ data: JSON.stringify(ev) }); }
      fail() { if (this.onerror) this.onerror({}); }
    }
    class FakeBC {
      constructor(chName) { this.name = chName; this.onmessage = null; b.channels.push({ page, inst: this }); }
      postMessage(data) {
        const copy = JSON.parse(JSON.stringify(data));
        for (const ch of b.channels) {
          if (ch.inst === this || ch.inst.name !== this.name || ch.page.closed) continue;
          setImmediate(() => { if (!ch.page.closed && ch.inst.onmessage) ch.inst.onmessage({ data: copy }); });
        }
      }
      close() {}
    }
    class FakeAC {
      constructor() { this.state = page.activated ? 'running' : 'suspended'; this.destination = {}; page.ctx = this; }
      resume() { if (page.activated) { this.state = 'running'; return Promise.resolve(); } return new Promise(() => {}); }
      decodeAudioData(ab, ok) { const buf = { url: ab.url }; if (ok) ok(buf); return Promise.resolve(buf); }
      createGain() { return { gain: { value: 1 }, connect() {} }; }
      createBufferSource() { const s = { buffer: null, connect() {}, start: () => page.played.push(s.buffer.url) }; return s; }
    }
    const doc = {
      get visibilityState() { return page.hidden ? 'hidden' : 'visible'; },
      body: { appendChild(el) { el.parentNode = { removeChild() { el.removed = true; } }; page.hints.push(el); } },
      createElement(tag) { return { tag, style: {}, textContent: '', setAttribute() {}, addEventListener() {} }; },
      addEventListener(t, fn) { (page.docListeners[t] ||= []).push(fn); },
    };
    const ctx = {
      Date: FakeDate,
      document: doc,
      navigator: locksDenied ? { locks: { request: () => Promise.reject(Object.assign(new Error('The request was denied.'), { name: 'SecurityError' })) } }
        : locks ? { locks: { request: (lockName, a, c) => new Promise((resolve, reject) => {
        const cb = typeof a === 'function' ? a : c;
        const opt = typeof a === 'function' ? {} : (a || {});
        const L = lockOf(lockName);
        if (opt.ifAvailable && (L.holder || L.queue.length)) {
          let p;
          try { p = Promise.resolve(cb(null)); } catch (e) { p = Promise.reject(e); }
          p.then(resolve, reject);
          return;
        }
        L.queue.push({ page, cb, resolve, reject });
        pump(lockName);
      }) } } : {},
      BroadcastChannel: FakeBC,
      EventSource: FakeES,
      AudioContext: FakeAC,
      fetch: (url) => {
        page.fetches.push(String(url));
        const u = String(url);
        if (u.startsWith('/api/notify/recent')) {
          const after = Number(new URL(u, 'http://x').searchParams.get('after')) || 0;
          const seq = b.recent.reduce((m, e) => Math.max(m, e.seq), 0);
          return Promise.resolve({ ok: true, status: 200, json: async () => ({ items: b.recent.filter((e) => e.seq > after), seq }) });
        }
        return Promise.resolve({ ok: true, status: 200, arrayBuffer: async () => ({ url: u }) });
      },
      setTimeout: (fn, ms) => addTimer(page, fn, ms, false),
      clearTimeout: clearTimer,
      setInterval: (fn, ms) => addTimer(page, fn, ms, true),
      clearInterval: clearTimer,
      addEventListener: (t, fn) => { (page.winListeners[t] ||= []).push(fn); },
      removeEventListener: (t, fn) => { page.winListeners[t] = (page.winListeners[t] || []).filter((f) => f !== fn); },
    };
    // storageLag：这个页面自己的缓存（打开时拷一份）；写入先进自己的缓存，过两轮事件循环才同步给别的页面
    page.cache = new Map(b.storage);
    const syncOthers = (k, v) => {
      setImmediate(() => setImmediate(() => {
        for (const o of b.pages) if (o !== page && o.cache) { if (v === null) o.cache.delete(k); else o.cache.set(k, v); }
      }));
    };
    const ls = storageLag ? {
      getItem: (k) => (page.cache.has(k) ? page.cache.get(k) : null),
      setItem: (k, v) => { page.cache.set(k, String(v)); b.storage.set(k, String(v)); syncOthers(k, String(v)); },
      removeItem: (k) => { page.cache.delete(k); b.storage.delete(k); syncOthers(k, null); },
    } : {
      getItem: (k) => (b.storage.has(k) ? b.storage.get(k) : null),
      setItem: (k, v) => { b.storage.set(k, String(v)); },
      removeItem: (k) => { b.storage.delete(k); },
    };
    // storage:false = 浏览器禁了本站的存储（例如「阻止所有 Cookie」）：一碰 localStorage 就抛错
    Object.defineProperty(ctx, 'localStorage', { get() { if (!storage) throw new Error('SecurityError: Access is denied for this document.'); return ls; } });
    ctx.window = ctx;
    vm.createContext(ctx);
    vm.runInContext(SRC, ctx, { filename: 'notify-client.js' });
    page.api = ctx.AgentSoulNotify;
    /** 用户在这个页面上点了一下（浏览器给了用户手势，AudioContext 才能 resume）。 */
    page.click = async () => {
      page.activated = true;
      for (const fn of [...(page.winListeners.pointerdown || [])]) fn({});
      await settle();
    };
    page.hide = () => { page.hidden = true; };
    page.close = async () => {
      page.closed = true;
      for (const [lockName, L] of b.locks) {
        L.queue = L.queue.filter((r) => r.page !== page);
        if (L.holder && L.holder.page === page) { L.holder = null; queueMicrotask(() => pump(lockName)); }
      }
      b.timers = b.timers.filter((t) => t.page !== page);
      for (const s of b.streams) if (s.page === page) s.readyState = 2;
      await settle();
    };
    b.pages.push(page);
    await settle();
    return page;
  };

  /** 当前开着的事件流（领头页的那一条）。 */
  b.liveStreams = () => b.streams.filter((s) => s.readyState !== 2 && !s.page.closed);
  b.ev = (seq, extra = {}) => ({
    type: 'notify', seq, kind: 'done', sessionId: 's', title: '任务完成', text: 'x',
    audio: { url: '/api/notify/chime/done', volume: 70, mode: 'chime' }, sink: 'web', ts: b.now, source: 'turn', ...extra,
  });
  return b;
}

const totalPlayed = (b) => b.pages.reduce((n, p) => n + p.played.length, 0);

test('多标签页：三个页面只连一条事件流；事件转给其它页面；同一条只由一个能出声的页面放一次', async () => {
  const b = createBrowser();
  const A = await b.openPage('A');
  const B = await b.openPage('B');
  const C = await b.openPage('C');
  assert.equal(b.liveStreams().length, 1, '一个浏览器只占一条长连接');
  assert.equal(b.liveStreams()[0].page, A);
  assert.deepEqual([A, B, C].map((p) => p.api.status().role), ['leader', 'follower', 'follower']);
  assert.match(b.liveStreams()[0].url, /^\/api\/notify\/stream\?client=web$/);

  await B.click();   // 只有 B 被点过（能出声）
  const es = b.liveStreams()[0];
  es.open();
  es.send(b.ev(1));
  await b.advance(3000);
  assert.deepEqual(B.played, ['/api/notify/chime/done'], '能出声的 B 放了');
  assert.equal(totalPlayed(b), 1, '只响一次');
  assert.deepEqual([A, C].map((p) => p.hints.length), [0, 0], '别的页面也不弹「点一下」的提示');
  assert.deepEqual([A, B, C].map((p) => p.api.status().lastSeq), [1, 1, 1], '事件转给了所有页面');

  // sink 不是 web / all 的不放（auto 交给原生端那种）
  es.send(b.ev(2, { sink: 'native' }));
  await b.advance(3000);
  assert.equal(totalPlayed(b), 1);
});

test('多标签页：领头页关掉（或崩掉）→ 排队的下一个接手，带 after=<最后的 seq> 重连；补发的旧事件不重复响', async () => {
  const b = createBrowser();
  const A = await b.openPage('A');
  const B = await b.openPage('B');
  const C = await b.openPage('C');
  await B.click();
  const es1 = b.liveStreams()[0];
  es1.open();
  es1.send(b.ev(1));
  await b.advance(3000);
  assert.equal(B.played.length, 1);
  const replayed = b.ev(1, { ts: b.now - 3000 });   // 同一条（seq、ts 都相同）

  await A.close();
  assert.equal(B.api.status().role, 'leader', '排在第二的 B 接手');
  assert.equal(C.api.status().role, 'follower');
  const live = b.liveStreams();
  assert.equal(live.length, 1, '接手后仍只有一条');
  assert.equal(live[0].page, B);
  assert.match(live[0].url, /after=1\b/, '带上最后收到的 seq，内核补发断档期间的事件');
  live[0].open();
  live[0].send(replayed);
  await b.advance(3000);
  assert.equal(totalPlayed(b), 1, '补发的旧事件不重复响');
  live[0].send(b.ev(2));
  await b.advance(3000);
  assert.equal(B.played.length, 2, '新事件照常响');
  assert.equal(C.api.status().lastSeq, 2, '新领头页照样转发');
});

test('内核 seq 倒退（只读模式不落盘 / state.json 丢了）：ts 更新的新事件照样响；同一条重放不响', async () => {
  const b = createBrowser();
  const A = await b.openPage('A');
  await A.click();
  const es = b.liveStreams()[0];
  es.open();
  es.send(b.ev(50));
  await b.advance(5000);
  assert.equal(A.played.length, 1);
  const fresh = b.ev(1);     // 内核重启后从 1 数起，但时间更新
  es.send(fresh);
  await b.advance(5000);
  assert.equal(A.played.length, 2, '倒退后的新事件没被当成旧的');
  es.send(fresh);            // 原样重放
  await b.advance(5000);
  assert.equal(A.played.length, 2, '完全相同的那条不再响');
  es.send(b.ev(2));
  await b.advance(5000);
  assert.equal(A.played.length, 3, '之后按新的 seq 往上数');
});

test('认领顺序：后台但已解锁的页面先于前台但没解锁的页面（后台定时器被压到约 1 秒一次也不会输）', async () => {
  const b = createBrowser();
  const A = await b.openPage('A');           // 前台、没点过 → 出不了声
  const B = await b.openPage('B');
  await B.click();
  B.hide();                                  // 点过之后切到后台
  const es = b.liveStreams()[0];
  es.open();
  es.send(b.ev(1));
  await b.advance(5000);
  assert.deepEqual(B.played, ['/api/notify/chime/done'], '能出声的后台页放了');
  assert.equal(A.played.length, 0);
  assert.equal(A.hints.length, 0, '前台页没有被错误地认领、也没弹「被拦下」的提示');
});

test('都没解锁：只有一个页面弹「点一下即可开启声音」；点一下后补放那一条（15 秒内）', async () => {
  const b = createBrowser();
  const A = await b.openPage('A');
  const B = await b.openPage('B');
  const es = b.liveStreams()[0];
  es.open();
  es.send(b.ev(1));
  await b.advance(3000);
  assert.equal(totalPlayed(b), 0, '浏览器不让出声');
  const hinted = [A, B].filter((p) => p.hints.length);
  assert.equal(hinted.length, 1, '只有一个页面弹提示');
  assert.equal(hinted[0].api.status().blocked, 1);
  await hinted[0].click();
  await b.advance(100);
  assert.deepEqual(hinted[0].played, ['/api/notify/chime/done'], '点一下后补放');
  assert.equal(totalPlayed(b), 1);
});

test('领头页的事件流断了：自己重连（带 after）；连续失败先用 /recent 轮询顶着，重连上就停轮询', async () => {
  const b = createBrowser();
  const A = await b.openPage('A');
  await A.click();
  let es = b.liveStreams()[0];
  es.open();
  es.send(b.ev(1));
  await b.advance(1000);
  for (let i = 0; i < 3; i++) {
    es.fail();
    await b.advance(40000);
    es = b.liveStreams().at(-1);
  }
  assert.ok(A.api.status().polling, '连续失败三次后开始轮询');
  assert.ok(A.fetches.some((u) => /^\/api\/notify\/recent\?client=web&after=1$/.test(u)), '轮询带 client=web 与最后的 seq');
  assert.match(es.url, /after=1\b/);
  // 轮询期间来的事件照样响
  b.recent.push(b.ev(2));
  await b.advance(4500);
  assert.equal(A.played.length, 2);
  es.open();
  assert.equal(A.api.status().polling, false, '事件流恢复后停掉轮询');
});

test('两个都已解锁的页面同时当场认领：localStorage 在页面之间不是强一致的（各有缓存、异步同步），也只响一次', async () => {
  const b = createBrowser({ storageLag: true });
  const A = await b.openPage('A');
  const B = await b.openPage('B');
  const C = await b.openPage('C');
  await A.click();
  await B.click();
  const es = b.liveStreams()[0];
  es.open();
  for (let seq = 1; seq <= 3; seq++) {
    es.send(b.ev(seq));
    await b.advance(3000);
    assert.equal(totalPlayed(b), seq, '第 ' + seq + ' 条只响一次：' + JSON.stringify([A.played.length, B.played.length, C.played.length]));
  }
  assert.equal(C.played.length, 0, '没解锁的页面不认领');
  assert.equal(C.hints.length, 0);
});

test('浏览器禁了 localStorage（Web Locks 还在）：认领不靠它，照样只响一次；领头页没被点过时由点过的跟随页出声', async () => {
  const b = createBrowser({ storage: false });
  const A = await b.openPage('A');
  const B = await b.openPage('B');
  const C = await b.openPage('C');
  for (const p of [A, B, C]) await p.click();
  const es = b.liveStreams()[0];
  es.open();
  es.send(b.ev(1));
  await b.advance(3000);
  assert.equal(totalPlayed(b), 1, '只响一次');
  assert.deepEqual([B, C].map((p) => p.api.status().lastSeq), [1, 1], '跟随页照样收到事件（设置页的状态行要用）');

  const b2 = createBrowser({ storage: false });
  const L = await b2.openPage('L');           // 领头页，没点过
  const F = await b2.openPage('F');
  await F.click();
  const es2 = b2.liveStreams()[0];
  es2.open();
  es2.send(b2.ev(1));
  await b2.advance(3000);
  assert.deepEqual(F.played, ['/api/notify/chime/done'], '点过的跟随页出声（以前只许领头页出声，这里就谁都不响）');
  assert.equal(L.played.length + L.hints.length, 0, '领头页不认领、不弹提示');
});

test('浏览器阻止本站 Cookie（Web Locks 与 localStorage 一起被拒，Edge 实测）：各页面短轮询，靠 BroadcastChannel 广播认领，同一条只响一次', async () => {
  const b = createBrowser({ storage: false });
  const pages = [];
  for (const n of ['A', 'B', 'C']) {
    const p = await b.openPage(n, { locksDenied: true });
    await p.click();
    pages.push(p);
    await b.advance(1300);   // 页面先后打开，各自轮询的时刻错开
  }
  assert.deepEqual(pages.map((p) => p.api.status().role), ['poll', 'poll', 'poll']);
  for (let seq = 1; seq <= 4; seq++) {
    b.recent.push(b.ev(seq));
    await b.advance(5000);
    assert.equal(totalPlayed(b), seq, '第 ' + seq + ' 条只响一次：' + JSON.stringify(pages.map((p) => p.played.length)));
  }
});

test('短轮询：页面打开之前（半分钟内）响过的事件，新开的页面不再补放一遍；之后的新事件照常响', async () => {
  for (const opts of [{ locks: false }, { locksDenied: true }]) {
    const b = createBrowser({ storage: !opts.locksDenied });
    b.recent.push(b.ev(1), b.ev(2));          // 页面打开前几秒刚响过的
    await b.advance(3000);
    const A = await b.openPage('A', opts);
    await A.click();
    await b.advance(9000);
    assert.equal(A.played.length, 0, '打开前的旧事件不补放：' + JSON.stringify(opts));
    assert.equal(A.api.status().lastSeq, 2, '但进度对上了');
    b.recent.push(b.ev(3));
    await b.advance(4500);
    assert.deepEqual(A.played, ['/api/notify/chime/done'], '新事件照常响：' + JSON.stringify(opts));
  }
});

test('没有 Web Locks（例如局域网地址、不是安全上下文）：各页面改成 4 秒一次的短轮询', async () => {
  const b = createBrowser();
  const A = await b.openPage('A', { locks: false });
  assert.equal(A.api.status().role, 'poll');
  assert.equal(b.liveStreams().length, 0);
  await A.click();
  b.recent.push(b.ev(1));
  await b.advance(4100);
  assert.equal(A.played.length, 1);
  await b.advance(8000);
  assert.equal(A.played.length, 1, '同一条不重复放');
  assert.ok(A.fetches.filter((u) => u.startsWith('/api/notify/recent')).length >= 3);
});
