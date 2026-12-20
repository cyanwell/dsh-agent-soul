import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { AgentLoop } from '../src/agent/loop.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  createInMemoryToolLogStub, setActiveToolLogClient,
} from '../src/tools/digest-protocol.mjs';

const TURNS = 10;
const TOOL_NAMES = ['read_module', 'read_test_log'];

function commonPrefixBytes(a, b) {
  let i = 0;
  while (i < a.length && i < b.length && a[i] === b[i]) i += 1;
  return i;
}

function toolOutput(name, turn) {
  return Array.from({ length: 45 }, (_, i) => name === 'read_module'
    ? `export const record_${turn}_${i} = { module: "索引", priority: ${i}, status: "ready" };`
    : `[PASS] workspace/ledger-${turn}.test.mjs (${i}) 事务提交与原始日志校验完成`).join('\n');
}

async function replay(mode) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'huanqi-prefix-bench-'));
  const stub = createInMemoryToolLogStub();
  const put = stub.put.bind(stub);
  stub.put = (record) => put({ ...record, pinShardId: '202612p1', createdAt: '2026-12-12T00:00:00.000Z' });
  // Exercise real persistence: the volatile fallback correctly refuses
  // folding. A receipt is durable here only after a synced write and readback.
  const records = new Map();
  const client = {
    durable: true,
    async put(rec) {
      const receipt = await stub.put(rec);
      if (!receipt.ok) return receipt;
      const stored = await stub.get({ptr: receipt.ptr});
      assert.ok(stored.ok);
      const file = path.join(dir, 'tool-' + records.size + '.json');
      fs.writeFileSync(file, JSON.stringify(stored), {flag: 'wx', flush: true});
      const read = JSON.parse(fs.readFileSync(file, 'utf8'));
      assert.equal(read.record.rawOutput, rec.rawOutput);
      records.set(receipt.ptr, file);
      return {...receipt, durable: true};
    },
    async get({ptr}) {
      const file = records.get(ptr);
      return file ? JSON.parse(fs.readFileSync(file, 'utf8')) : {ok:false, code:'NOT_FOUND'};
    },
  };
  const previousClient = setActiveToolLogClient(client);
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_prefix_replay' }).id;
    const tools = new ToolRegistry();
    for (const name of TOOL_NAMES) {
      tools.register({
        name,
        description: `Read a deterministic ${name} fixture`,
        parameters: { type: 'object', properties: { turn: { type: 'integer' } } },
        digest: { kind: 'text', targetArgs: ['turn'], foldPolicy: 'turn-end' },
        handler: ({ turn }) => toolOutput(name, turn),
      });
    }

    let turn, step;
    const requests = [];
    const expected = new Map();
    const llm = {
      provider: 'deepseek-official',
      protocol: 'openai',
      model: 'deepseek-chat',
      async chatRetry(messages, specs, _onDelta, _tries, opts) {
        step += 1;
        // Wall-clock latency is outside this replay. Remove only the timing suffix of tool refs.
        const dialog = JSON.stringify(messages || []).replace(/(\[TOOL_REF [^\]\r\n]*?) \| \d+ms\]/gu, '$1]');
        requests.push({
          turn, step,
          wire: Buffer.from(`[${JSON.stringify(specs || [])},${dialog},${JSON.stringify(opts?.runtimeTail?.text || '')}]`, 'utf8'),
          messages: dialog,
        });
        if (step <= TOOL_NAMES.length) {
          const name = TOOL_NAMES[step - 1];
          const id = `call_${turn}_${step}`;
          expected.set(id, toolOutput(name, turn));
          return { text: '', toolCalls: [{ id, name, args: { turn } }] };
        }
        return { text: `第 ${turn} 轮完成，已核对模块和测试日志。`, toolCalls: [] };
      },
    };
    const loop = new AgentLoop({
      store, llm, tools,
      config: {
        persona: { files: [] }, huanqi: { processGuard: false },
        context: { prefixCacheMode: mode, maxTokens: 120000, compactWatermarkRatio: 0.95 },
      },
    });
    loop.__selfLayer = {
      skeletonText: () => '核对模块和日志。保留测试证据与原始门牌。'.repeat(85),
      liveText: () => '',
    };
    for (turn = 1; turn <= TURNS; turn += 1) {
      step = 0;
      store.append(sid, FRAME.USER, { text: `第 ${turn} 轮：读取模块并复核该轮的测试日志。` });
      const result = await loop.turn(sid, () => {}, { maxSteps: 5, approvedTools: TOOL_NAMES });
      assert.equal(result.error, undefined);
      assert.equal(step, TOOL_NAMES.length + 1);
    }

    const results = store.load(sid).frames.filter((frame) => frame.type === FRAME.TOOL_RESULT);
    assert.equal(results.length, expected.size);
    const pointers = new Map();
    let verified = 0;
    for (const frame of results) {
      assert.ok(frame.toolPtr && expected.has(frame.callId));
      const got = await client.get({ ptr: frame.toolPtr });
      assert.ok(got.ok);
      assert.deepEqual(Buffer.from(got.record.rawOutput, 'utf8'), Buffer.from(expected.get(frame.callId), 'utf8'));
      assert.ok(!pointers.has(frame.toolPtr), 'Tool results must have distinct pointers');
      pointers.set(frame.toolPtr, frame);
      verified += 1;
    }

    const folded = new Set();
    const rows = requests.map((request, i) => {
      const previous = i ? requests[i - 1] : null;
      const lcp = previous ? commonPrefixBytes(previous.wire, request.wire) : 0;
      let projectedFolds = 0;
      let newFolds = 0;
      for (const ptr of pointers.keys()) {
        if (!request.messages.includes(`[TOOL_REF ${ptr}`)) continue;
        projectedFolds += 1;
        if (!folded.has(ptr)) {
          folded.add(ptr);
          newFolds += 1;
        }
      }
      return {
        turn: request.turn, step: request.step,
        crossTurn: previous ? previous.turn !== request.turn : false,
        prefixBytes: lcp, previousRequestBytes: previous?.wire.length || 0, requestBytes: request.wire.length,
        prefixReuseRatio: previous ? lcp / previous.wire.length : null,
        estimatedCacheHitRatio: lcp / request.wire.length,
        projectedFolds, newFolds,
      };
    });
    const mean = (rows, key) => rows.reduce((a, r) => a + r[key], 0) / rows.length;
    const crossTurn = rows.filter((r) => r.crossTurn);
    return {
      mode, turns: TURNS, requests: rows.length, foldCount: folded.size,
      ptrRoundTrip: { verified, total: expected.size, retentionRate: verified / expected.size },
      crossTurnPrefixReuseRatio: mean(crossTurn, 'prefixReuseRatio'),
      prefixReuseRatio: mean(rows.slice(1), 'prefixReuseRatio'),
      estimatedCacheHitRatio: rows.reduce((a, r) => a + r.prefixBytes, 0) / rows.reduce((a, r) => a + r.requestBytes, 0),
      rows,
    };
  } finally {
    setActiveToolLogClient(previousClient || null);
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

export async function runPrefixReuseBenchmark() {
  const modes = [];
  for (const mode of ['turn-fold', 'cache-aware-turn-fold']) modes.push(await replay(mode));
  return {
    schema: 'huanqi-prefix-reuse/1',
    measurement: 'UTF-8 JSON of ordered tool specs, compiled messages and runtime tail with tool timing suffixes removed. Cache hits estimate reusable bytes before provider alignment or tokenization.',
    modes,
  };
}

export async function prefixReuseCli(args, { log = console.log } = {}) {
  let jsonOut;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === '--help') {
      log('Usage: node tools/bench-huanqi-prefix-reuse.mjs [--json-out <file>]');
      return null;
    }
    if (arg === '--json-out' || arg.startsWith('--json-out=')) {
      jsonOut = arg === '--json-out' ? args[++i] : arg.slice(11);
      if (!jsonOut || jsonOut.startsWith('--')) throw new Error('Missing --json-out path');
    } else throw new Error(`Unknown option ${arg}`);
  }
  const report = await runPrefixReuseBenchmark();
  const pct = (v) => (v * 100).toFixed(2) + '%';
  log('Mode                   | Requests | Cross-turn prefix | All prefixes | Estimated cache | Folds | Ptr verified');
  for (const m of report.modes) {
    log(`${m.mode.padEnd(22)} | ${m.requests} | ${pct(m.crossTurnPrefixReuseRatio)} | ${pct(m.prefixReuseRatio)} | ${pct(m.estimatedCacheHitRatio)} | ${m.foldCount} | ${m.ptrRoundTrip.verified}/${m.ptrRoundTrip.total}`);
  }
  if (jsonOut) fs.writeFileSync(jsonOut, JSON.stringify(report, null, 2) + '\n', 'utf8');
  return report;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try { await prefixReuseCli(process.argv.slice(2)); }
  catch (error) { console.error(error); process.exitCode = 1; }
}
