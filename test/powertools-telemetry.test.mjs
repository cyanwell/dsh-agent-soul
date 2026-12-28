// Powertools 请求遥测：client.mjs 挂钩的成功 / 失败 / 中止 / 重试 / 换气掐断各记一条，且记录里没有提示词与回复。
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { LlmClient, HuanqiBreak } from '../src/llm/client.mjs';
import {
  withRequestContext, currentRequestContext, setRequestStore, getRequestStore,
  recordRequest, summarizeError, normalizeRecord, inflightRequests,
} from '../src/powertools/telemetry.mjs';
import { createRequestStore, monthFileName } from '../src/powertools/store.mjs';

const PROMPT_MARK = 'PROMPT-MARKER-7f3a';
const REPLY_MARK = 'REPLY-MARKER-91c2';

function sse(res, frames, delayMs = 0) {
  res.writeHead(200, { 'Content-Type': 'text/event-stream' });
  let i = 0;
  const next = () => {
    if (i >= frames.length) { res.end(); return; }
    res.write('data: ' + frames[i++] + '\n\n');
    setTimeout(next, 5);
  };
  setTimeout(next, delayMs);
}

const OK_FRAMES = [
  JSON.stringify({ choices: [{ delta: { reasoning_content: '想一想' } }] }),
  JSON.stringify({ choices: [{ delta: { content: REPLY_MARK } }] }),
  JSON.stringify({ choices: [], usage: { prompt_tokens: 2000, completion_tokens: 50, prompt_cache_hit_tokens: 1500, prompt_cache_miss_tokens: 500 } }),
  '[DONE]',
];

async function withMockServer(handler, fn) {
  const srv = http.createServer(handler);
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const base = 'http://127.0.0.1:' + srv.address().port + '/v1';
  try {
    return await fn(base);
  } finally {
    srv.closeAllConnections?.();
    await new Promise((r) => srv.close(r));
  }
}

function client(base, extra = {}) {
  return new LlmClient({ protocol: 'openai', provider: 'mockp', baseUrl: base, apiKey: 'k', model: 'mock-model', ...extra });
}

function freshStore() {
  const s = createRequestStore();
  const prev = setRequestStore(s);
  return { store: s, restore: () => setRequestStore(prev) };
}

test('成功：流式调用记一条 ok，带上下文、思考深度、用量、首包延迟与速度', async () => {
  const { store, restore } = freshStore();
  try {
    await withMockServer((req, res) => { req.resume(); req.on('end', () => sse(res, OK_FRAMES, 40)); }, async (base) => {
      const llm = client(base);
      const r = await withRequestContext({ source: 'harness', sessionId: 's-ok' }, () =>
        llm.chat([{ role: 'user', content: PROMPT_MARK }], [], () => {}, { reasoningEffort: 'high' }));
      assert.equal(r.text, REPLY_MARK);
    });
    const recs = store.records();
    assert.equal(recs.length, 1);
    const rec = recs[0];
    assert.equal(rec.status, 'ok');
    assert.equal(rec.httpStatus, 200);
    assert.equal(rec.error, null);
    assert.equal(rec.source, 'harness');
    assert.equal(rec.sessionId, 's-ok');
    assert.equal(rec.provider, 'mockp');
    assert.equal(rec.model, 'mock-model');
    assert.equal(rec.thinking, 'high');
    assert.equal(rec.inputTokens, 2000);
    assert.equal(rec.outputTokens, 50);
    assert.equal(rec.cacheReadTokens, 1500);
    assert.equal(rec.cacheHitRatio, 0.75);
    assert.ok(rec.latencyMs >= 25, 'latencyMs 应是首包时间，实际 ' + rec.latencyMs);
    assert.ok(rec.durationMs >= rec.latencyMs);
    assert.ok(rec.tokensPerSec > 0);
    assert.equal(rec.stream, true);
    assert.equal(inflightRequests().length, 0, '结束后不应还挂在进行中列表里');
  } finally { restore(); }
});

test('失败：HTTP 429 记一条 error，摘要不含回显的提示词与密钥', async () => {
  const { store, restore } = freshStore();
  try {
    const echoed = 'Rate limited for prompt "' + PROMPT_MARK + ' aaaaaaaaaaaaaaaaaaaaaaaa" with sk-abcdefgh12';
    await withMockServer((req, res) => {
      req.resume();
      req.on('end', () => {
        res.writeHead(429, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: { message: echoed, type: 'rate_limit_error' } }));
      });
    }, async (base) => {
      const llm = client(base);
      await assert.rejects(() => withRequestContext({ source: 'chat', sessionId: 's-err' }, () =>
        llm.chat([{ role: 'user', content: PROMPT_MARK }], [], null)), /HTTP 429/);
    });
    const [rec] = store.records();
    assert.equal(rec.status, 'error');
    assert.equal(rec.httpStatus, 429);
    assert.equal(rec.source, 'chat');
    assert.ok(rec.error.length <= 200);
    assert.match(rec.error, /^HTTP 429：/);
    assert.ok(!rec.error.includes(PROMPT_MARK), '错误摘要不能带出提示词：' + rec.error);
    assert.ok(!/sk-abcdefgh12/.test(rec.error), '错误摘要不能带出密钥：' + rec.error);
    assert.equal(rec.inputTokens, null);
    assert.equal(rec.cacheHitRatio, null);
  } finally { restore(); }
});

test('中止：调用方 abort 记一条 aborted，httpStatus 为 null', async () => {
  const { store, restore } = freshStore();
  try {
    await withMockServer((req, res) => { req.resume(); setTimeout(() => { try { sse(res, OK_FRAMES); } catch {} }, 1500); }, async (base) => {
      const llm = client(base);
      const ac = new AbortController();
      setTimeout(() => ac.abort('user_aborted'), 60);
      await assert.rejects(() => llm.chat([{ role: 'user', content: PROMPT_MARK }], [], null, { signal: ac.signal }));
    });
    const [rec] = store.records();
    assert.equal(rec.status, 'aborted');
    assert.equal(rec.httpStatus, null);
    assert.ok(rec.error && rec.error.startsWith('已中止'));
  } finally { restore(); }
});

test('重试：chatRetry 第一次 500、第二次成功 → 各记一条', async () => {
  const { store, restore } = freshStore();
  try {
    let n = 0;
    await withMockServer((req, res) => {
      req.resume();
      req.on('end', () => {
        n++;
        if (n === 1) { res.writeHead(500, { 'Content-Type': 'text/plain' }); res.end('upstream exploded'); return; }
        sse(res, OK_FRAMES);
      });
    }, async (base) => {
      const llm = client(base);
      const r = await withRequestContext({ source: 'harness', sessionId: 's-retry' }, () =>
        llm.chatRetry([{ role: 'user', content: PROMPT_MARK }], [], null, 3));
      assert.equal(r.text, REPLY_MARK);
    });
    const recs = store.records();
    assert.equal(recs.length, 2);
    assert.deepEqual(recs.map((r) => r.status), ['error', 'ok']);
    assert.equal(recs[0].httpStatus, 500);
    assert.ok(recs.every((r) => r.sessionId === 's-retry'));
    assert.notEqual(recs[0].id, recs[1].id);
  } finally { restore(); }
});

test('中止 + chatRetry：一次中止只记一条；进 chat() 时信号已中止的调用不记（没有请求发出去）', async () => {
  const { store, restore } = freshStore();
  try {
    let hits = 0;
    const ac = new AbortController();
    // Abort on observed receipt. A timer starting before DNS/socket setup
    // can otherwise exercise the pre-aborted case twice on busy machines.
    await withMockServer((req, res) => {
      hits++;
      req.resume();
      setImmediate(()=>ac.abort('user_aborted'));
      const guard=setTimeout(()=>{try{sse(res,OK_FRAMES)}catch{}},3000);
      res.once('close',()=>clearTimeout(guard));
    }, async (base) => {
      const llm = client(base);
      // chatRetry 对中止也会退避重试（上游行为）：重试时信号已中止，fetch 立刻拒绝，不该再记
      await assert.rejects(() => llm.chatRetry([{ role: 'user', content: PROMPT_MARK }], [], null, 3, { signal: ac.signal }));
      const pre = new AbortController();
      pre.abort('gone');
      await assert.rejects(() => llm.chat([{ role: 'user', content: 'x' }], [], null, { signal: pre.signal }));
    });
    assert.equal(hits, 1, '服务商只收到一次请求');
    const recs = store.records();
    assert.equal(recs.length, 1, '一次中止只记一条：' + JSON.stringify(recs.map((r) => r.status)));
    assert.equal(recs[0].status, 'aborted');
    assert.equal(inflightRequests().length, 0);
  } finally { restore(); }
});

test('400 降级重发：网关不认扩展字段 → 剥掉重发，两次 HTTP 并入一条 ok 记录', async () => {
  const { store, restore } = freshStore();
  try {
    const bodies = [];
    await withMockServer((req, res) => {
      let b = '';
      req.on('data', (c) => { b += c; });
      req.on('end', () => {
        bodies.push(JSON.parse(b));
        if (bodies.length === 1) {
          res.writeHead(400, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ error: { message: 'unknown field: stream_options' } }));
          return;
        }
        sse(res, OK_FRAMES);
      });
    }, async (base) => {
      const llm = client(base);
      const r = await llm.chatRetry([{ role: 'user', content: 'x' }], [], null, 3);
      assert.equal(r.text, REPLY_MARK);
    });
    assert.equal(bodies.length, 2);
    assert.ok(bodies[0].stream_options && !bodies[1].stream_options, '第二次剥掉了 stream_options');
    const recs = store.records();
    assert.equal(recs.length, 1, '协商重发对调用方是同一次调用');
    assert.equal(recs[0].status, 'ok');
    assert.equal(recs[0].httpStatus, 200);
  } finally { restore(); }
});

test('发出前就失败（没配 key）：记 error、httpStatus=null、preflight=true；服务商错误 preflight=false', async () => {
  const { store, restore } = freshStore();
  try {
    const llm = new LlmClient({ protocol: 'openai', provider: 'deepseek', baseUrl: 'https://api.deepseek.com/v1', apiKey: '', model: 'deepseek-chat' });
    await assert.rejects(() => llm.chat([{ role: 'user', content: PROMPT_MARK }], [], null), /LLM 未配置/);
    await withMockServer((req, res) => { req.resume(); req.on('end', () => { res.writeHead(503); res.end('busy'); }); }, async (base) => {
      await assert.rejects(() => client(base).chat([{ role: 'user', content: 'x' }], [], null), /HTTP 503/);
    });
    const [pre, real] = store.records();
    assert.equal(pre.status, 'error');
    assert.equal(pre.httpStatus, null);
    assert.equal(pre.preflight, true);
    assert.match(pre.error, /^LLM 未配置/);
    assert.equal(pre.model, 'deepseek-chat');
    assert.equal(real.preflight, false);
    assert.equal(real.httpStatus, 503);
    assert.equal(normalizeRecord({ status: 'ok', preflight: true }).preflight, false, '只有 error 才可能是 preflight');
  } finally { restore(); }
});

test('网络层失败（连接被拒、连接中途断开）不是 preflight：请求确实尝试发出了，记普通 error、照常进健康轨', async () => {
  const { store, restore } = freshStore();
  try {
    // ① 连接被拒：先占一个端口再关掉，保证那里没人监听
    const probe = http.createServer();
    await new Promise((r) => probe.listen(0, '127.0.0.1', r));
    const deadPort = probe.address().port;
    await new Promise((r) => probe.close(r));
    await assert.rejects(() => client('http://127.0.0.1:' + deadPort + '/v1').chat([{ role: 'user', content: PROMPT_MARK }], [], null));
    // ② 服务商收到请求后直接断开连接（网关崩溃 / 中途掉线）
    let hits = 0;
    await withMockServer((req, res) => { hits++; req.socket.destroy(); }, async (base) => {
      await assert.rejects(() => client(base).chat([{ role: 'user', content: PROMPT_MARK }], [], null));
    });
    assert.equal(hits, 1, '第二种情况服务商确实收到了请求');
    const recs = store.records();
    assert.equal(recs.length, 2);
    for (const r of recs) {
      assert.equal(r.status, 'error');
      assert.equal(r.httpStatus, null);
      assert.equal(r.preflight, false, '网络错误不能被当成「没发出去」：' + r.error);
      assert.ok(r.error && !r.error.includes(PROMPT_MARK));
    }
    // 聚合：两条都算错误，进成功率与健康轨
    const { computeOverview } = await import('../src/powertools/aggregate.mjs');
    const ov = computeOverview({ store, pricing: null, range: '24h', now: Date.now() + 1000 });
    assert.equal(ov.kpis[0].value, 2);
    assert.equal(ov.kpis[0].error, 2);
    assert.equal(ov.kpis[0].preflight, 0);
    assert.equal(ov.health[0].buckets.reduce((n, b) => n + b.error, 0), 2);
    assert.ok(ov.health[0].buckets.some((b) => b.state === 'error'));
  } finally { restore(); }
});

test('包尾：报文里有，遥测记录与落盘文件里都没有；服务商回显的包尾在错误摘要里折叠', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-tail-'));
  const store = createRequestStore();
  const prev = setRequestStore(store);
  const TAIL = 'TAIL-MARKER-5d1e';
  try {
    store.attachDir(dir);
    let wire = '';
    await withMockServer((req, res) => { req.on('data', (c) => { wire += c; }); req.on('end', () => sse(res, OK_FRAMES)); }, async (base) => {
      await withRequestContext({ source: 'harness', sessionId: 's-tail' }, () =>
        client(base).chat([{ role: 'user', content: PROMPT_MARK }], [], null, { runtimeTail: [{ id: 'clock', title: '时间', text: TAIL }] }));
    });
    assert.ok(wire.includes(TAIL), '包尾确实发出去了');
    const mem = JSON.stringify(store.records());
    const disk = fs.readFileSync(path.join(dir, 'powertools', monthFileName(Date.now())), 'utf8');
    for (const s of [mem, disk]) {
      assert.ok(!s.includes(TAIL) && !s.includes(PROMPT_MARK), '记录里不能有包尾或提示词');
    }
    const echoed = summarizeError(new Error('LLM HTTP 400: ' + JSON.stringify({ error: { message: 'bad input near <runtime_tail> ' + TAIL + ' more' } })));
    assert.ok(!echoed.includes(TAIL), echoed);
    assert.match(echoed, /<runtime_tail>…/);
  } finally {
    setRequestStore(prev);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('换气掐断：onDelta 抛 HuanqiBreak → 记 aborted，响应已开始所以 httpStatus=200', async () => {
  const { store, restore } = freshStore();
  try {
    await withMockServer((req, res) => { req.resume(); req.on('end', () => sse(res, OK_FRAMES)); }, async (base) => {
      const llm = client(base);
      const onDelta = (c) => { if (c.type === 'reasoning') throw new HuanqiBreak({ reason: '收敛', chars: 3 }); };
      await assert.rejects(() => llm.chat([{ role: 'user', content: 'x' }], [], onDelta), (e) => e && e.__huanqiBreak === true);
    });
    const [rec] = store.records();
    assert.equal(rec.status, 'aborted');
    assert.equal(rec.httpStatus, 200);
    assert.match(rec.error, /换气掐断/);
  } finally { restore(); }
});

test('记录与落盘文件里都没有提示词和回复内容；costUsd 不落盘', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-pt-tele-'));
  const store = createRequestStore();
  const prev = setRequestStore(store);
  try {
    store.attachDir(dir);
    await withMockServer((req, res) => { req.resume(); req.on('end', () => sse(res, OK_FRAMES)); }, async (base) => {
      const llm = client(base);
      await withRequestContext({ source: 'harness', sessionId: 's-priv' }, () =>
        llm.chat([{ role: 'system', content: 'SYS ' + PROMPT_MARK }, { role: 'user', content: PROMPT_MARK }], [], () => {}));
    });
    const mem = JSON.stringify(store.records());
    assert.ok(!mem.includes(PROMPT_MARK) && !mem.includes(REPLY_MARK) && !mem.includes('想一想'));
    const file = path.join(dir, 'powertools', monthFileName(Date.now()));
    const disk = fs.readFileSync(file, 'utf8');
    assert.equal(disk.trim().split('\n').length, 1);
    assert.ok(!disk.includes(PROMPT_MARK) && !disk.includes(REPLY_MARK));
    assert.ok(!('costUsd' in JSON.parse(disk)), 'costUsd 读取时现算，不落盘');
    // 回填：新的存储读到同一条
    const store2 = createRequestStore();
    await store2.attachDir(dir);
    assert.equal(store2.records().length, 1);
    assert.equal(store2.records()[0].sessionId, 's-priv');
  } finally {
    setRequestStore(prev);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('上下文：callOpts.telemetry 显式值优先，嵌套上下文合并；没有上下文时 source=other', async () => {
  const { store, restore } = freshStore();
  try {
    await withMockServer((req, res) => { req.resume(); req.on('end', () => sse(res, OK_FRAMES)); }, async (base) => {
      const llm = client(base);
      await llm.chat([{ role: 'user', content: 'a' }], [], null);
      await withRequestContext({ source: 'harness', sessionId: 's-outer' }, () =>
        withRequestContext({ source: 'huanqi' }, async () => {
          assert.deepEqual(currentRequestContext(), { source: 'huanqi', sessionId: 's-outer' });
          await llm.chat([{ role: 'user', content: 'b' }], [], null);
          await llm.chat([{ role: 'user', content: 'c' }], [], null, { telemetry: { source: 'autonomy', sessionId: 's-explicit' } });
        }));
    });
    const recs = store.records();
    assert.deepEqual(recs.map((r) => [r.source, r.sessionId]), [['other', null], ['huanqi', 's-outer'], ['autonomy', 's-explicit']]);
    assert.equal(currentRequestContext(), null);
  } finally { restore(); }
});

test('规整与摘要：非法值收敛、来源白名单、错误摘要 ≤200 字并脱敏', () => {
  const r = normalizeRecord({ ts: 1, status: 'weird', source: 'nope', thinking: 'ultra', inputTokens: -5, outputTokens: 10, durationMs: 1000 });
  assert.equal(r.status, 'error');
  assert.equal(r.source, 'other');
  assert.equal(r.thinking, null);
  assert.equal(r.inputTokens, null);
  assert.equal(r.tokensPerSec, 10);
  const long = new Error('LLM HTTP 400: ' + JSON.stringify({ error: { message: 'bad '.repeat(200) + 'api_key=abcdef1234567890' } }));
  const s = summarizeError(long);
  assert.ok(s.length <= 200);
  assert.match(s, /^HTTP 400：/);
  const keyed = summarizeError(new Error('fetch failed Bearer abcdefghijkl api_key=zzzzzzzzzz'));
  assert.ok(!keyed.includes('abcdefghijkl') && !keyed.includes('zzzzzzzzzz'), keyed);
  const ab = summarizeError(Object.assign(new Error('This operation was aborted'), { name: 'AbortError' }));
  assert.equal(ab, '已中止');
});

test('recordRequest 直接入库：默认存储是进程单例', () => {
  const { store, restore } = freshStore();
  try {
    assert.equal(getRequestStore(), store);
    const rec = recordRequest({ ts: Date.now(), status: 'ok', model: 'm', source: 'harness', inputTokens: 10, outputTokens: 2 });
    assert.equal(store.records().at(-1), rec);
    assert.match(rec.id, /^pt_[0-9a-z]+_/);
  } finally { restore(); }
});
