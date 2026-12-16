// AgentSoul 统一工具协议、三协议同轮思考透传、Domain 5 与 6 项记忆/UI 对拍回归测试（Design v1.5 §§4-11）
//
// 隐私红线：全部测试夹具仅使用虚拟路径（/mock/ws/...）与脱敏标识，严禁出现本机真实路径或真实凭证。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';

import { ToolRegistry } from '../src/tools/registry.mjs';
import {
  validateDigestSpec,
  extractToolDigest,
  renderToolPointer,
  shouldFoldToolOutput,
  foldToolCallArgs,
  detectFoldedArgSentinel,
  createInMemoryToolLogStub,
  createToolLogClient,
  setActiveToolLogClient,
  TOOL_DIGEST_CONTRACT_ERROR,
} from '../src/tools/digest-protocol.mjs';
import { registerToolLogReadTool, TOOL_LOG_READ_MANUAL_NOTE, tryParseV4LogPtr } from '../src/tools/tool-log-read.mjs';
import { migrateLegacyToolLogs, rollbackLegacyToolLogs } from '../tools/migrate-legacy-tool-logs.mjs';
import { makeToolPtr, parseToolPtr, tryParseToolPtr, isToolPtr } from '../src/db/ptr.mjs';
import { LlmClient, fromAnthropicMessage, toAnthropicMessages, toGeminiRequest } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  prepareHarnessContext,
  compactNativeSession,
  frameToolText,
  isToolFrameFailed,
} from '../src/agent/context-manager.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME, extractText } from '../src/session/frame.mjs';
import { isPlaceholderFrame, isPurgeableFrame } from '../src/organs/huanqi-targets.mjs';
import { createServer } from '../src/web/server.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { createKernelClient, findKernelBinary } from '../src/native/kernel-client.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { runV4EchoSync } from '../tools/echo-v4-sync.mjs';
import { searchEcho, echoStatsFor } from '../src/db/echo.mjs';
import { callTool as callMcpTool } from '../src/adapters/mcp-tools.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

function startMockHttpServer(handler) {
  return new Promise((resolve) => {
    const bodies = [];
    const srv = http.createServer((req, res) => {
      const chunks = [];
      req.on('data', (c) => chunks.push(c));
      req.on('end', () => {
        const raw = Buffer.concat(chunks).toString('utf8');
        let parsed = null;
        try { parsed = raw ? JSON.parse(raw) : null; } catch { parsed = raw; }
        bodies.push({ method: req.method, url: req.url, body: parsed });
        handler(req, res, parsed, bodies.length);
      });
    });
    srv.listen(0, '127.0.0.1', () => {
      const { port } = srv.address();
      resolve({
        url: `http://127.0.0.1:${port}`,
        bodies,
        close: () => new Promise((r) => srv.close(() => r())),
      });
    });
  });
}

function httpJson(port, method, reqPath, headers = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({ host: '127.0.0.1', port, method, path: reqPath, headers }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch { /* ignore */ }
        resolve({ status: res.statusCode, json, text });
      });
    });
    req.on('error', reject);
    req.end();
  });
}

// ─── 1. Phase 1 & 5: Rust Domain 5 真实内核端到端 + tool: 门牌编解码 ─────────

test('1. tool: 门牌编解码严格校验防穿越 + 真实 Rust Kernel Domain 5 全接口端到端', async () => {
  const ptr = makeToolPtr('202612p1', 's_demo_01', 'call_42');
  assert.equal(ptr, 'tool:202612p1:s_demo_01#call=call_42');
  assert.equal(isToolPtr(ptr), true);
  assert.deepEqual(parseToolPtr(ptr), {
    raw: ptr,
    basePtr: ptr,
    namespace: 'tool',
    shardId: '202612p1',
    sessionId: 's_demo_01',
    callId: 'call_42',
    argKey: null,
    childSeq: null,
  });

  const argPtr = makeToolPtr('202612p1', 's_demo_01', 'call_42', { argKey: 'content' });
  assert.equal(parseToolPtr(argPtr)?.argKey, 'content');
  const childPtr = makeToolPtr('202612p1', 's_demo_01', 'call_42', { childSeq: 3 });
  assert.equal(parseToolPtr(childPtr)?.childSeq, 3);

  // 非法门牌与路径穿越硬拒
  assert.equal(tryParseToolPtr('tool:../evil:s1#call=c1'), null);
  assert.equal(tryParseToolPtr('tool:202612p0:s1#call=c1'), null);
  assert.equal(tryParseToolPtr('v4log:s1#seq=1'), null);
  assert.throws(() => parseToolPtr('tool:../evil:s1#call=c1'));

  // 若本机已编译 agent-soul-kernel.exe，启动真内核跑全套 HTTP Domain 5 端到端
  const bin = findKernelBinary();
  if (!bin) return;

  const dir = makeTmpDir('as-tcp-kernel-');
  const kernel = createKernelClient({ dataDir: dir, binPath: bin });
  try {
    const started = await kernel.start(8000);
    assert.equal(started, true, 'Rust agent-soul-kernel 应成功拉起');

    // 写入 >4KB 中文长日志验证纯 Rust deflate 压缩 + UTF-8 安全切片
    const longCjk = Array.from({ length: 120 }, (_, i) => `第${i + 1}行：中文内容校验模块_核心路径_${i}`).join('\n');
    const put1 = await kernel.toolLogsPut({
      sessionId: 's_native_1',
      turnId: 'turn_1',
      callId: 'call_big',
      toolName: 'read_file',
      ok: true,
      durationMs: 12.5,
      targetArgs: 'path="/mock/ws/app.mjs"',
      digestText: '中文核心路径读取校验 120L',
      rawArgsJson: JSON.stringify({ path: '/mock/ws/app.mjs' }),
      rawOutput: longCjk,
    });
    assert.equal(put1.ok, true);
    assert.equal(put1.outCodec, 'deflate');
    assert.ok(isToolPtr(put1.ptr));

    // PTC 子调用强制同卷落库
    const putChild = await kernel.toolLogsPut({
      sessionId: 's_native_1',
      turnId: 'turn_1',
      callId: 'call_big_c1',
      parentCallId: 'call_big',
      childSeq: 1,
      pinShardId: put1.shardId,
      toolName: 'run_shell',
      ok: false,
      errorHead: 'AssertionError: expected 1 to equal 2',
      digestText: 'PTC child test failed',
      rawArgsJson: JSON.stringify({ command: 'node --test' }),
      rawOutput: 'FAIL test_case_1\nAssertionError: expected 1 to equal 2',
    });
    assert.equal(putChild.ok, true);
    assert.equal(putChild.shardId, put1.shardId);

    const got = await kernel.toolLogsGet({ ptr: put1.ptr });
    assert.equal(got.ok, true);
    assert.equal(got.record.rawOutput, longCjk);

    // 中文 UTF-8 严苛字节上限切片：不能出现乱码替换字符 U+FFFD
    const sl = await kernel.toolLogsSlice(put1.ptr, { startLine: 10, limit: 15, maxBytes: 120 });
    assert.equal(sl.ok, true);
    assert.equal(sl.text.includes('\uFFFD'), false);
    assert.equal(sl.truncated, true);

    const gr = await kernel.toolLogsGrep(put1.ptr, { pattern: '核心路径_55', contextLines: 1 });
    assert.equal(gr.ok, true);
    assert.equal(gr.totalHits, 1);

    const kids = await kernel.toolLogsChildren(put1.ptr, { onlyFailed: true });
    assert.equal(kids.ok, true);
    assert.equal(kids.count, 1);
    assert.equal(kids.children[0].callId, 'call_big_c1');

    const sr = await kernel.toolLogsSearch({ query: '中文核心路径', limit: 5 });
    assert.equal(sr.ok, true);
    assert.equal(sr.hits.length, 1);
    assert.equal(sr.hits[0].ptr, put1.ptr);

    const stats = await kernel.toolLogsStats();
    assert.equal(stats.ok, true);
    assert.equal(stats.backend, 'pure-rust-rolling-pack');
    assert.ok(stats.totalRecords >= 2);
  } finally {
    await kernel.stop();
    rmDir(dir);
  }
});

// ─── 2. Phase 2: 强校验、11 模板、动态长度阈值、入参折叠与单调哨兵守卫 ─────

test('2. ToolRegistry 一步到位强校验 + 11 类模板 + 动态长度阈值 + 单调哨兵守卫 + tool_log_read', async () => {
  const reg = new ToolRegistry();

  // 显式非法 digest / 非法 kind / custom 缺 extract / lifecycle 缺 key / targetArgs 非数组均硬报错；
  // 未声明 digest（undefined）时 ToolRegistry.register 自动兜底为安全默认 auto 摘要契约（兼容传统/HPA 插件）
  assert.throws(
    () => reg.register({ name: 'bad_null', handler: () => 'x', digest: null }),
    (e) => e.code === TOOL_DIGEST_CONTRACT_ERROR
  );
  assert.throws(
    () => validateDigestSpec('bad_missing', undefined),
    (e) => e.code === TOOL_DIGEST_CONTRACT_ERROR
  );
  const disposeLegacy = reg.register({ name: 'legacy_auto_fallback', handler: () => 'x' });
  assert.equal(reg.tools.get('legacy_auto_fallback')?.digest?.kind, 'auto');
  assert.equal(reg.tools.get('legacy_auto_fallback')?.digest?.foldPolicy, 'turn-end');
  disposeLegacy();
  assert.throws(
    () => validateDigestSpec('bad_kind', { kind: 'magic', targetArgs: [] }),
    (e) => e.code === TOOL_DIGEST_CONTRACT_ERROR
  );
  assert.throws(
    () => validateDigestSpec('bad_custom', { kind: 'custom', targetArgs: [] }),
    (e) => e.code === TOOL_DIGEST_CONTRACT_ERROR
  );
  assert.throws(
    () => validateDigestSpec('bad_lc', { kind: 'json', targetArgs: [], foldPolicy: 'lifecycle' }),
    (e) => e.code === TOOL_DIGEST_CONTRACT_ERROR
  );
  assert.throws(
    () => validateDigestSpec('bad_args', { kind: 'text', targetArgs: 'path' }),
    (e) => e.code === TOOL_DIGEST_CONTRACT_ERROR
  );

  // batch-result 模板强制把失败项和 null 项置顶
  const batchDigest = extractToolDigest(
    { name: 'ptc_batch', digest: { kind: 'batch-result', targetArgs: [], foldPolicy: 'turn-end' } },
    {},
    { results: [{ id: 't1', ok: true }, null, { id: 't3', ok: false, error: 'disk full' }, { id: 't4', ok: true }] },
    null,
    { ok: true }
  );
  assert.ok(batchDigest.summary.startsWith('FAILED 2/4'), '失败/null 项必须强制置顶: ' + batchDigest.summary);
  assert.ok(batchDigest.highlights.some((h) => h.includes('disk full')));

  // ptc-script 模板静态提取工具与报错行上下文
  const ptcDigest = extractToolDigest(
    { name: 'ptc_run', digest: { kind: 'ptc-script', targetArgs: [], foldPolicy: 'turn-end' } },
    { script: "const a = call_tool('read_file');\nconst b = agent('sub');\nphase('verify');\nbroken_line();\nconst c = 1;" },
    null,
    'ReferenceError at line 4: broken_line is not defined',
    { ok: false, error: 'ReferenceError at line 4: broken_line is not defined' }
  );
  assert.ok(ptcDigest.summary.includes('PTC failed'));
  assert.ok(ptcDigest.highlights[0].includes('L4: broken_line()'));

  // 动态指针长度判定（无魔法阈值）
  const ptrSample = renderToolPointer({
    ptr: 'tool:202612p1:s1#call=c1',
    toolName: 'read_file',
    ok: true,
    origBytes: 24,
    origLines: 1,
    targetLine: 'path="/mock/ws/a.mjs"',
    summary: 'a.mjs L1-1',
  });
  assert.equal(shouldFoldToolOutput('short output', ptrSample, { batchSize: 1 }), false);
  assert.equal(shouldFoldToolOutput('A'.repeat(ptrSample.length + 50), ptrSample, { batchSize: 1 }), true);
  assert.equal(shouldFoldToolOutput('A'.repeat(ptrSample.length + 5), ptrSample, { batchSize: 3 }), true);
  assert.equal(shouldFoldToolOutput('A'.repeat(5000), ptrSample, { foldPolicy: 'never' }), false);

  // 字段级原地入参折叠：大字段折、短字段原样保留、外层合法 JSON Object
  const foldedArgsRes = foldToolCallArgs(
    {
      path: '/mock/ws/big.mjs',
      content: 'export function alpha() {}\n' + 'const x = 1;\n'.repeat(400),
      edits: Array.from({ length: 20 }, (_, i) => ({ target: 'a' + i, replacement: 'b'.repeat(40) })),
      payload: { messages: Array.from({ length: 10 }, () => 'm'.repeat(60)), options: { a: 1 }, schema: { b: 2 } },
      dryRun: false,
    },
    { digest: { kind: 'file-edit', targetArgs: ['path'] } },
    'tool:202612p1:s1#call=c9'
  );
  assert.equal(foldedArgsRes.didFold, true);
  assert.equal(foldedArgsRes.foldedArgs.path, '/mock/ws/big.mjs');
  assert.equal(foldedArgsRes.foldedArgs.dryRun, false);
  assert.ok(foldedArgsRes.foldedArgs.content.startsWith('[FOLDED_ARG:'));
  assert.ok(foldedArgsRes.foldedArgs.edits.startsWith('[FOLDED_ARG_ARRAY:'));
  assert.ok(foldedArgsRes.foldedArgs.payload.startsWith('[FOLDED_ARG_OBJECT:'));
  assert.equal(detectFoldedArgSentinel(foldedArgsRes.foldedArgs).found, true);

  // 单调哨兵守卫拦截误传占位符，但白名单放行 tool_log_read
  reg.register({
    name: 'mock_write',
    digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' },
    handler: () => 'should not run',
  });
  const denied = await reg.execute('mock_write', {
    path: '/mock/ws/x.mjs',
    content: '[FOLDED_ARG: 9,000 chars / 200 lines | ref=tool:202612p1:s1#call=c9:args.content]',
  });
  assert.equal(denied.ok, false);
  assert.equal(denied.denied, true);
  assert.ok(denied.reason.includes('折叠占位符'));

  // tool_log_read 全 5 种模式 + TOOL_SHARD_PRUNED 优雅降级
  const stub = createInMemoryToolLogStub();
  const client = createToolLogClient({ getKernel: () => null, fallbackStub: stub });
  registerToolLogReadTool(reg, { getClient: () => client });

  const p1 = await client.put({
    sessionId: 's_read',
    callId: 'c_parent',
    toolName: 'write_file',
    ok: true,
    digestText: 'wrote big module alpha_search_token',
    rawArgsJson: JSON.stringify({ path: '/mock/ws/mod.mjs', content: 'lineA\nlineB_secret_needle\nlineC' }),
    rawOutput: 'out1\nout2_needle_match\nout3\n',
  });
  await client.put({
    sessionId: 's_read',
    callId: 'c_child_fail',
    parentCallId: 'c_parent',
    childSeq: 1,
    pinShardId: p1.shardId,
    toolName: 'run_shell',
    ok: false,
    errorHead: 'boom',
    digestText: 'failed child',
    rawArgsJson: '{}',
    rawOutput: 'boom',
  });

  const rSlice = JSON.parse((await reg.execute('tool_log_read', { ptr: p1.ptr, mode: 'slice', startLine: 2, limit: 1 })).content);
  assert.equal(rSlice.ok, true);
  assert.ok(rSlice.text.includes('out2_needle_match'));

  const rGrep = JSON.parse((await reg.execute('tool_log_read', { ptr: p1.ptr, mode: 'grep', pattern: 'needle_match' })).content);
  assert.equal(rGrep.totalHits, 1);

  const rArgs = JSON.parse((await reg.execute('tool_log_read', { ptr: `${p1.ptr}:args.content`, mode: 'args' })).content);
  assert.equal(rArgs.ok, true);
  assert.ok(rArgs.text.includes('lineB_secret_needle'));

  const rKids = JSON.parse((await reg.execute('tool_log_read', { ptr: p1.ptr, mode: 'children', onlyFailed: true })).content);
  assert.equal(rKids.count, 1);

  const rSearch = JSON.parse((await reg.execute('tool_log_read', { mode: 'search', pattern: 'alpha_search_token' })).content);
  assert.equal(rSearch.hits.length, 1);

  // 模拟分卷被配额清理后优雅返回 TOOL_SHARD_PRUNED
  stub._markShardPruned(p1.shardId);
  const rPruned = JSON.parse((await reg.execute('tool_log_read', { ptr: p1.ptr, mode: 'slice' })).content);
  assert.equal(rPruned.ok, false);
  assert.equal(rPruned.code, 'TOOL_SHARD_PRUNED');
});

// ─── 3. Phase 3: 三协议同轮思考透传、400 降级、切模型清零与跨轮 0 残留 ──────

test('3a. OpenAI/DeepSeek 同轮 reasoning_content 透传合并、400 自动剥离降级与跨轮 0 残留', async () => {
  const dir = makeTmpDir('as-tcp-think-oai-');
  let callIdx = 0;
  const srv = await startMockHttpServer((_req, res, body) => {
    callIdx++;
    if (callIdx === 1) {
      // Turn 1 Step 1: 返回 reasoning_content + tool_calls
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        choices: [{
          message: {
            role: 'assistant',
            content: '',
            reasoning_content: 'DEEPSEEK_STEP1_THOUGHT',
            tool_calls: [{ id: 'tc_oai_1', type: 'function', function: { name: 'ping_tool', arguments: '{"k":"v"}' } }],
          },
        }],
      }));
      return;
    }
    if (callIdx === 2) {
      // Turn 1 Step 2: 正常收尾
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: 'Turn 1 完成' } }] }));
      return;
    }
    // Turn 2 Step 1: 跨轮核查
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: 'Turn 2 完成' } }] }));
  });

  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_think_oai' }).id;
    const tools = new ToolRegistry();
    tools.register({
      name: 'ping_tool',
      digest: { kind: 'text', targetArgs: ['k'], foldPolicy: 'turn-end' },
      handler: () => 'pong',
    });
    const llm = new LlmClient({
      provider: 'deepseek-official',
      protocol: 'openai',
      baseUrl: srv.url,
      apiKey: 'mock-test-key',
      model: 'deepseek-reasoner',
      stream: false,
    });
    const loop = new AgentLoop({ store, llm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });

    store.append(sid, FRAME.USER, { text: '第一轮请调工具' });
    const r1 = await loop.turn(sid, () => {});
    assert.equal(r1.text, 'Turn 1 完成');

    // Step 2 报文中：不应出现两条连续 assistant，且唯一 assistant(tool_calls) 携带 reasoning_content
    const step2Msgs = srv.bodies[1].body.messages;
    const assistantMsgsStep2 = step2Msgs.filter((m) => m.role === 'assistant');
    assert.equal(assistantMsgsStep2.length, 1, '同一步思考+工具调用必须合并为单条 assistant，不得拆成两条');
    assert.equal(assistantMsgsStep2[0].reasoning_content, 'DEEPSEEK_STEP1_THOUGHT');
    assert.equal(assistantMsgsStep2[0].tool_calls.length, 1);

    // 下一轮（Turn 2）：跨轮请求体中 100% 零 reasoning_content 残留
    store.append(sid, FRAME.USER, { text: '第二轮继续聊' });
    const r2 = await loop.turn(sid, () => {});
    assert.equal(r2.text, 'Turn 2 完成');
    const turn2Wire = JSON.stringify(srv.bodies[2].body.messages);
    assert.equal(turn2Wire.includes('reasoning_content'), false, '跨轮请求体严禁残留 reasoning_content');
    assert.equal(turn2Wire.includes('DEEPSEEK_STEP1_THOUGHT'), false, '跨轮请求体严禁残留上轮思考文本');

    // 400 自动剥离降级测试（第三方兼容网关拒收输入 reasoning_content）
    let rejectHit = 0;
    const srv400 = await startMockHttpServer((_req, res, body) => {
      const hasRc = (body.messages || []).some((m) => m.reasoning_content !== undefined);
      if (hasRc) {
        rejectHit++;
        res.writeHead(400, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: { message: 'unknown field: reasoning_content on message' } }));
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ choices: [{ message: { role: 'assistant', content: 'stripped-ok' } }] }));
    });
    try {
      const cli400 = new LlmClient({
        provider: 'custom-gw',
        protocol: 'openai',
        baseUrl: srv400.url,
        apiKey: 'mock-key',
        model: 'gw-model',
        stream: false,
      });
      const inMsgs = [
        { role: 'user', content: 'hi' },
        { role: 'assistant', content: '', reasoning_content: 'secret_thought', tool_calls: [{ id: 'c1', type: 'function', function: { name: 'a', arguments: '{}' } }] },
        { role: 'tool', tool_call_id: 'c1', content: 'ok' },
      ];
      const out1 = await cli400.chat(inMsgs, []);
      assert.equal(out1.text, 'stripped-ok');
      assert.equal(rejectHit, 1, '首次遇 400 剥离重发');
      // 第二次调用记住该端点，不再先吃 400
      const out2 = await cli400.chat(inMsgs, []);
      assert.equal(out2.text, 'stripped-ok');
      assert.equal(rejectHit, 1, '记住该端点后后续直接剥离不再吃 400');
    } finally {
      await srv400.close();
    }
  } finally {
    await srv.close();
    rmDir(dir);
  }
});

test('3b. Anthropic signature_delta / redacted_thinking 原序回传、Gemini thoughtSignature 透传与切模型清零', async () => {
  // 1) Anthropic 流式 signature_delta + redacted_thinking 采集 + 同轮回传 + 跨轮 0 残留
  const dir = makeTmpDir('as-tcp-think-ag-');
  let antCall = 0;
  const antSrv = await startMockHttpServer((_req, res) => {
    antCall++;
    if (antCall === 1) {
      res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
      const evs = [
        ['content_block_start', { index: 0, content_block: { type: 'thinking', thinking: '' } }],
        ['content_block_delta', { index: 0, delta: { type: 'thinking_delta', thinking: 'CLAUDE_THINK_1' } }],
        ['content_block_delta', { index: 0, delta: { type: 'signature_delta', signature: 'SIG_PART_A_' } }],
        ['content_block_delta', { index: 0, delta: { type: 'signature_delta', signature: 'PART_B' } }],
        ['content_block_start', { index: 1, content_block: { type: 'redacted_thinking', data: 'REDACTED_BLOB_XYZ' } }],
        ['content_block_start', { index: 2, content_block: { type: 'tool_use', id: 'toolu_ant_1', name: 'echo_x', input: {} } }],
        ['content_block_delta', { index: 2, delta: { type: 'input_json_delta', partial_json: '{"q":"1"}' } }],
        ['message_stop', {}],
      ];
      for (const [ev, d] of evs) res.write(`event: ${ev}\ndata: ${JSON.stringify(d)}\n\n`);
      res.end();
      return;
    }
    res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
    res.write(`event: content_block_start\ndata: ${JSON.stringify({ index: 0, content_block: { type: 'text', text: 'ant-done-' + antCall } })}\n\n`);
    res.end();
  });

  // 2) Gemini thoughtSignature（挂在 thought part 与 functionCall part）采集 + 原样回传 + 跨轮 0 残留
  let gemCall = 0;
  const gemSrv = await startMockHttpServer((_req, res) => {
    gemCall++;
    if (gemCall === 1) {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        candidates: [{
          content: {
            parts: [
              { thought: true, text: 'GEM_THOUGHT_1', thoughtSignature: 'BASE64_THOUGHT_SIG_01==' },
              { functionCall: { name: 'echo_x', args: { q: 'gem' } }, thoughtSignature: 'BASE64_FC_SIG_02==' },
            ],
          },
        }],
      }));
      return;
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ candidates: [{ content: { parts: [{ text: 'gem-done-' + gemCall }] } }] }));
  });

  try {
    const store = new SessionStore(dir);
    const tools = new ToolRegistry();
    tools.register({
      name: 'echo_x',
      digest: { kind: 'text', targetArgs: ['q'], foldPolicy: 'turn-end' },
      handler: ({ q }) => 'res:' + q,
    });

    // Anthropic 闭环
    const sidAnt = store.create(dir, null, { id: 's_ant' }).id;
    const antLlm = new LlmClient({
      provider: 'anthropic',
      protocol: 'anthropic',
      baseUrl: antSrv.url,
      apiKey: 'mock-ant-key',
      model: 'claude-sonnet-4-5',
      reasoningEffort: 'medium',
      stream: true,
    });
    const antLoop = new AgentLoop({ store, llm: antLlm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    store.append(sidAnt, FRAME.USER, { text: 'Anthropic 第一轮' });
    await antLoop.turn(sidAnt, () => {});

    const antStep2Assist = antSrv.bodies[1].body.messages.find((m) => m.role === 'assistant');
    assert.ok(antStep2Assist);
    assert.deepEqual(
      antStep2Assist.content.map((b) => b.type),
      ['thinking', 'redacted_thinking', 'tool_use'],
      'Anthropic 同轮 thinking + redacted_thinking 必须原序置于 tool_use 之前'
    );
    assert.equal(antStep2Assist.content[0].signature, 'SIG_PART_A_PART_B');
    assert.equal(antStep2Assist.content[1].data, 'REDACTED_BLOB_XYZ');

    // 下一轮 0 残留
    store.append(sidAnt, FRAME.USER, { text: 'Anthropic 第二轮' });
    await antLoop.turn(sidAnt, () => {});
    const antTurn2Json = JSON.stringify(antSrv.bodies[2].body.messages);
    assert.equal(antTurn2Json.includes('SIG_PART_A_PART_B'), false);
    assert.equal(antTurn2Json.includes('REDACTED_BLOB_XYZ'), false);
    assert.equal(antTurn2Json.includes('"thinking"'), false);

    // 无签名绝不伪造
    const unsigned = fromAnthropicMessage({ content: [{ type: 'thinking', thinking: 'no-sig' }, { type: 'text', text: 'hi' }] });
    assert.equal(unsigned.thinkingPayload, undefined);
    const antWireUnsigned = toAnthropicMessages([{ role: 'assistant', content: 'hi', __thinking: { protocol: 'anthropic', blocks: [{ type: 'thinking', thinking: 'x' }] } }]);
    assert.equal(antWireUnsigned.messages[0].content.some((b) => b.type === 'thinking'), false);

    // Gemini 闭环
    const sidGem = store.create(dir, null, { id: 's_gem' }).id;
    const gemLlm = new LlmClient({
      provider: 'gemini',
      protocol: 'gemini',
      baseUrl: gemSrv.url,
      apiKey: 'mock-gem-key',
      model: 'gemini-2.5-pro',
      reasoningEffort: 'medium',
      stream: false,
    });
    const gemLoop = new AgentLoop({ store, llm: gemLlm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    store.append(sidGem, FRAME.USER, { text: 'Gemini 第一轮' });
    await gemLoop.turn(sidGem, () => {});

    const gemStep2Model = gemSrv.bodies[1].body.contents.find((c) => c.role === 'model');
    assert.ok(gemStep2Model);
    assert.equal(gemStep2Model.parts[0].thoughtSignature, 'BASE64_THOUGHT_SIG_01==');
    assert.equal(gemStep2Model.parts[1].thoughtSignature, 'BASE64_FC_SIG_02==');

    // 下一轮 0 残留
    store.append(sidGem, FRAME.USER, { text: 'Gemini 第二轮' });
    await gemLoop.turn(sidGem, () => {});
    const gemTurn2Json = JSON.stringify(gemSrv.bodies[2].body.contents);
    assert.equal(gemTurn2Json.includes('thoughtSignature'), false, 'Gemini 跨轮严禁残留 thoughtSignature');

    // 中途切模型自动清零（兜底红线 1）
    const sidSwitch = store.create(dir, null, { id: 's_switch' }).id;
    const seenSwitchMsgs = [];
    let swStep = 0;
    const switchLlm = {
      protocol: 'openai',
      resolveProfile(opts) {
        return { id: 'p', protocol: 'openai', model: (opts && opts.model) || 'model-a', reasoningEffort: 'high' };
      },
      async chatRetry(msgs) {
        swStep++;
        seenSwitchMsgs.push(structuredClone(msgs));
        if (swStep === 1) {
          // 在步 1 返回后立即把会话切换到 model-b
          switchLoop.setSessionModelConfig(sidSwitch, { model: 'model-b' });
          return {
            text: '',
            reasoning: 'MODEL_A_THOUGHT',
            thinkingPayload: { protocol: 'openai', reasoningContent: 'MODEL_A_THOUGHT' },
            toolCalls: [{ id: 'sw_c1', name: 'echo_x', args: { q: '1' } }],
          };
        }
        return { text: 'switched-ok', reasoning: '', toolCalls: [] };
      },
    };
    const switchLoop = new AgentLoop({ store, llm: switchLlm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] } } });
    store.append(sidSwitch, FRAME.USER, { text: '中途切模型' });
    await switchLoop.turn(sidSwitch, () => {});
    assert.equal(JSON.stringify(seenSwitchMsgs[1]).includes('MODEL_A_THOUGHT'), false, '中途切模型后必须清空旧模型临时思考缓存');
    // 额外核查 toGeminiRequest 不发跨协议思考
    const gemCross = toGeminiRequest([{ role: 'assistant', content: 'ok', __thinking: { protocol: 'openai', reasoningContent: 'x' } }], []);
    assert.equal(JSON.stringify(gemCross).includes('thoughtSignature'), false);
  } finally {
    await antSrv.close();
    await gemSrv.close();
    rmDir(dir);
  }
});

// ─── 4. Phase 4 & 5: turn-fold、Swarm 生命周期锁、supersedeKey、PTC 与遥测 ───

test('4. turn-fold 上下文投影、Swarm 生命周期锁加锁/解锁、supersedeKey 轮询折叠与遥测', async () => {
  const dir = makeTmpDir('as-tcp-turnfold-');
  const rawStub = createInMemoryToolLogStub();
  const stub = {
    ...rawStub,
    async put(rec) {
      const receipt = await rawStub.put(rec);
      return receipt && typeof receipt === 'object' ? { ...receipt, durable: true } : receipt;
    },
  };
  const toolLogClient = createToolLogClient({ getKernel: () => null, fallbackStub: stub });
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_turnfold' }).id;
    const tools = new ToolRegistry();
    registerToolLogReadTool(tools, { getClient: () => toolLogClient });

    const bigFileBody = Array.from({ length: 120 }, (_, i) => `export const line_${i} = ${i};`).join('\n');
    tools.register({
      name: 'read_file',
      digest: { kind: 'file-read', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: () => bigFileBody,
    });
    tools.register({
      name: 'write_file',
      digest: { kind: 'file-edit', targetArgs: ['path'], foldPolicy: 'turn-end' },
      handler: ({ path: p }) => `wrote ${p}`,
    });
    tools.register({
      name: 'swarm_add',
      digest: {
        kind: 'swarm-dispatch',
        targetArgs: ['swarmId', 'name'],
        foldPolicy: 'lifecycle',
        lifecycle: {
          scope: 'both',
          key: (args) => `swarm:${args.swarmId}`,
          lockedArgKeys: ['brief', 'title'],
        },
      },
      handler: (args) => ({ ok: true, swarmId: args.swarmId, member: args.name, status: 'working' }),
    });
    tools.register({
      name: 'swarm_status',
      digest: {
        kind: 'json',
        targetArgs: ['swarmId'],
        foldPolicy: 'turn-end',
        supersedeKey: (args) => `swarm_status:${args.swarmId}`,
      },
      handler: ({ swarmId, poll }) => ({ ok: true, swarmId, poll, workers: [{ name: 'w1', status: 'working' }], detail: 'S'.repeat(600) }),
    });

    // 模拟 SwarmManager 状态机（先 active 后 terminated）
    let swarmStatus = 'active';
    const mockSwarmManager = {
      getSwarm(id) {
        if (id !== 'sw_live_1') return null;
        return {
          id,
          meta: { status: swarmStatus },
          spawnQueue: [],
          roster: { list: () => [{ name: 'worker-1', role: 'engineer', killed: swarmStatus === 'terminated' }] },
        };
      },
    };

    const captured = [];
    const telemetries = [];
    let reqN = 0;
    const mockLlm = {
      protocol: 'openai',
      async chatRetry(messages) {
        reqN++;
        captured.push(structuredClone(messages));
        if (reqN === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [
              { id: 'c_rf', name: 'read_file', args: { path: '/mock/ws/huge.mjs' } },
              { id: 'c_wf', name: 'write_file', args: { path: '/mock/ws/out.mjs', content: bigFileBody } },
              { id: 'c_sw', name: 'swarm_add', args: { swarmId: 'sw_live_1', name: 'worker-1', brief: 'CONTRACT_BRIEF_MUST_STAY_LOCKED_' + 'B'.repeat(400) } },
              { id: 'c_st1', name: 'swarm_status', args: { swarmId: 'sw_live_1', poll: 1 } },
            ],
          };
        }
        if (reqN === 2) {
          // Turn 1 Step 2: 再轮询一次 swarm_status
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: 'c_st2', name: 'swarm_status', args: { swarmId: 'sw_live_1', poll: 2 } }],
          };
        }
        if (reqN === 3) return { text: 'Turn 1 结束', reasoning: '', toolCalls: [] };
        if (reqN === 4) return { text: 'Turn 2 结束（Swarm 仍活跃）', reasoning: '', toolCalls: [] };
        return { text: 'Turn 3 结束（Swarm 已终态解锁）', reasoning: '', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: { huanqi: { processGuard: false }, persona: { files: [] }, context: { prefixCacheMode: 'turn-fold' } } });
    loop.__swarmManager = mockSwarmManager;
    loop.__toolLogClient = toolLogClient;

    // Turn 1
    store.append(sid, FRAME.USER, { text: '第一轮：读大文件并派发 Swarm' });
    await loop.turn(sid, (ev) => { if (ev.kind === 'cache_telemetry') telemetries.push(ev); });

    // Slot ② manual 包含一次全局 tool_log_read 回查协议说明
    assert.ok(captured[0][0].content.includes(TOOL_LOG_READ_MANUAL_NOTE));

    // Turn 1 Step 2（当轮进行中）：大文件输出展开原文，未折成指针
    const step2ReadTool = captured[1].find((m) => m.role === 'tool' && m.tool_call_id === 'c_rf');
    assert.ok(step2ReadTool.content.includes('export const line_119 = 119;'), '当轮内工具结果必须保持展开原文');

    // Turn 2（Swarm 仍为 active）
    store.append(sid, FRAME.USER, { text: '第二轮：继续推进' });
    await loop.turn(sid, (ev) => { if (ev.kind === 'cache_telemetry') telemetries.push(ev); });

    const turn2Msgs = captured[3];
    // 1) Turn 1 大文件输出已折成 TOOL_REF 指针
    const t2Read = turn2Msgs.find((m) => m.role === 'tool' && m.tool_call_id === 'c_rf');
    assert.ok(t2Read.content.startsWith('[TOOL_REF tool:'), '过往回合大输出必须折成 TOOL_REF 指针');
    assert.equal(t2Read.content.includes('line_119'), false);
    // 2) Turn 1 write_file 大入参已字段级原地折叠，且外层仍是合法 JSON Object
    const t2WriteCall = turn2Msgs
      .filter((m) => m.role === 'assistant' && Array.isArray(m.tool_calls))
      .flatMap((m) => m.tool_calls)
      .find((tc) => tc.id === 'c_wf');
    const parsedWfArgs = JSON.parse(t2WriteCall.function.arguments);
    assert.equal(parsedWfArgs.path, '/mock/ws/out.mjs');
    assert.ok(parsedWfArgs.content.startsWith('[FOLDED_ARG:'));
    // 3) Swarm active 期间，swarm_add 的 brief 契约字段被生命周期锁 100% 锁定不折
    const t2SwarmCall = turn2Msgs
      .filter((m) => m.role === 'assistant' && Array.isArray(m.tool_calls))
      .flatMap((m) => m.tool_calls)
      .find((tc) => tc.id === 'c_sw');
    assert.ok(JSON.parse(t2SwarmCall.function.arguments).brief.includes('CONTRACT_BRIEF_MUST_STAY_LOCKED_'));
    // 4) 旧 swarm_status (c_st1) 被新快照 (c_st2) 覆盖压成单行 TOOL_SUPERSEDED
    const t2St1 = turn2Msgs.find((m) => m.role === 'tool' && m.tool_call_id === 'c_st1');
    assert.ok(t2St1.content.startsWith('[TOOL_SUPERSEDED by=c_st2 |'), '旧轮询快照应折叠为 TOOL_SUPERSEDED: ' + t2St1.content);
    // 5) 遥测字段检查
    const t2Tele = telemetries[telemetries.length - 1];
    assert.equal(t2Tele.prefixCacheMode, 'turn-fold');
    assert.ok(t2Tele.foldedTools.count >= 2);
    assert.ok(t2Tele.foldedTools.savedChars > 1000);
    assert.equal(t2Tele.foldedTools.activeLifecycleLocks, 1);
    assert.equal(t2Tele.foldedTools.supersededCount, 1);

    // Turn 3（Swarm 进入 terminated 终态 → 生命周期锁自动一次性解锁折叠！）
    swarmStatus = 'terminated';
    store.append(sid, FRAME.USER, { text: '第三轮：Swarm 已结束' });
    await loop.turn(sid, (ev) => { if (ev.kind === 'cache_telemetry') telemetries.push(ev); });
    const turn3Msgs = captured[4];
    const t3SwarmCall = turn3Msgs
      .filter((m) => m.role === 'assistant' && Array.isArray(m.tool_calls))
      .flatMap((m) => m.tool_calls)
      .find((tc) => tc.id === 'c_sw');
    assert.ok(JSON.parse(t3SwarmCall.function.arguments).brief.startsWith('[FOLDED_ARG:'), 'Swarm 终态后 brief 契约必须自动解锁折叠');
    const t3Tele = telemetries[telemetries.length - 1];
    assert.equal(t3Tele.foldedTools.activeLifecycleLocks, 0);
  } finally {
    rmDir(dir);
  }
});

// ─── 5. 强制验收：Design §9.2 全部 6 项记忆召回与前端 UI 对拍回归测试 ───────

test('5. 记忆系统召回与前端 UI 6 项对拍回归（ECHO 词面/向量/图/既视感 0 漂移 + soul_frame 水合 + 换气 + UI 重启展开）', async () => {
  const root = makeTmpDir('as-tcp-parity-');
  const oldDir = path.join(root, 'old');
  const newDir = path.join(root, 'new');
  fs.mkdirSync(oldDir, { recursive: true });
  fs.mkdirSync(newDir, { recursive: true });

  const stub = createInMemoryToolLogStub();
  const toolClient = createToolLogClient({ getKernel: () => null, fallbackStub: stub });
  const prevActiveClient = setActiveToolLogClient(toolClient);
  const prevDataDir = process.env.AGENT_SOUL_DATA;

  let uiServer = null;
  try {
    const oldStore = new SessionStore(oldDir);
    const newStore = new SessionStore(newDir);
    const sid = 's_parity_01';
    oldStore.create(oldDir, null, { id: sid });
    newStore.create(newDir, null, { id: sid });

    const bigCode = Array.from({ length: 140 }, (_, i) => `const parityRow_${i} = "模块逻辑_${i}";`).join('\n');
    const bigErr = 'FAIL src/demo.test.mjs\nError: E_PARITY_BOOM expected ok\n' + 'stack line detail\n'.repeat(60) + '[exit 1]';

    // 构建同一份仿真语料：多轮中英文对话 + 大文件读取 + 失败命令排查
    const seedOld = () => {
      oldStore.append(sid, FRAME.USER, { text: '请帮我排查量子缓存模块的内存泄漏问题' });
      oldStore.append(sid, FRAME.ASSISTANT, { text: '好的，我先读取源码并运行测试定位。' });
      oldStore.append(sid, FRAME.TOOL_CALL, { callId: 'c1', name: 'read_file', args: { path: '/mock/ws/quantum-cache.mjs' } });
      oldStore.append(sid, FRAME.TOOL_RESULT, { callId: 'c1', name: 'read_file', ok: true, content: bigCode });
      oldStore.append(sid, FRAME.TOOL_CALL, { callId: 'c2', name: 'run_shell', args: { command: 'node --test /mock/ws/demo.test.mjs' } });
      oldStore.append(sid, FRAME.TOOL_RESULT, { callId: 'c2', name: 'run_shell', ok: false, content: '[失败] ' + bigErr });
      oldStore.append(sid, FRAME.ASSISTANT, { text: '根因是量子缓存模块没有清理过期槽位，已制定修复方案。' });
      oldStore.append(sid, FRAME.USER, { text: '很好，另外下周发布计划定在周五下午。' });
      oldStore.append(sid, FRAME.ASSISTANT, { text: '已记下，周五下午按验收清单执行发布计划。' });
    };
    seedOld();

    // 新模式：通过真实 Domain 5 + turn-fold 写入轻量主帧
    const p1 = await toolClient.put({
      sessionId: sid,
      turnId: 'turn_1',
      callId: 'c1',
      toolName: 'read_file',
      ok: true,
      targetArgs: 'path="/mock/ws/quantum-cache.mjs"',
      digestText: '/mock/ws/quantum-cache.mjs L1-140',
      rawArgsJson: JSON.stringify({ path: '/mock/ws/quantum-cache.mjs' }),
      rawOutput: bigCode,
    });
    const ptrText1 = renderToolPointer({
      ptr: p1.ptr,
      toolName: 'read_file',
      ok: true,
      origBytes: Buffer.byteLength(bigCode, 'utf8'),
      origLines: 140,
      targetLine: 'path="/mock/ws/quantum-cache.mjs"',
      summary: '/mock/ws/quantum-cache.mjs L1-140',
    });

    const p2 = await toolClient.put({
      sessionId: sid,
      turnId: 'turn_1',
      callId: 'c2',
      toolName: 'run_shell',
      ok: false,
      targetArgs: 'command="node --test /mock/ws/demo.test.mjs"',
      digestText: 'exit=1 Error: E_PARITY_BOOM expected ok',
      errorHead: 'Error: E_PARITY_BOOM expected ok',
      rawArgsJson: JSON.stringify({ command: 'node --test /mock/ws/demo.test.mjs' }),
      rawOutput: '[失败] ' + bigErr,
    });
    const ptrText2 = renderToolPointer({
      ptr: p2.ptr,
      toolName: 'run_shell',
      ok: false,
      origBytes: Buffer.byteLength(bigErr, 'utf8'),
      origLines: 63,
      targetLine: 'command="node --test /mock/ws/demo.test.mjs"',
      summary: 'exit=1 Error: E_PARITY_BOOM expected ok',
    });

    newStore.append(sid, FRAME.USER, { text: '请帮我排查量子缓存模块的内存泄漏问题' });
    newStore.append(sid, FRAME.ASSISTANT, { text: '好的，我先读取源码并运行测试定位。' });
    newStore.append(sid, FRAME.TOOL_CALL, { callId: 'c1', name: 'read_file', turnId: 'turn_1', toolPtr: p1.ptr, args: { path: '/mock/ws/quantum-cache.mjs' } });
    const fRes1 = newStore.append(sid, FRAME.TOOL_RESULT, { callId: 'c1', name: 'read_file', turnId: 'turn_1', ok: true, toolPtr: p1.ptr, folded: true, pointerText: ptrText1, content: ptrText1, fullLength: bigCode.length });
    newStore.append(sid, FRAME.TOOL_CALL, { callId: 'c2', name: 'run_shell', turnId: 'turn_1', toolPtr: p2.ptr, args: { command: 'node --test /mock/ws/demo.test.mjs' } });
    const fRes2 = newStore.append(sid, FRAME.TOOL_RESULT, { callId: 'c2', name: 'run_shell', turnId: 'turn_1', ok: false, toolPtr: p2.ptr, folded: true, pointerText: ptrText2, content: ptrText2, fullLength: bigErr.length });
    newStore.append(sid, FRAME.ASSISTANT, { text: '根因是量子缓存模块没有清理过期槽位，已制定修复方案。' });
    newStore.append(sid, FRAME.USER, { text: '很好，另外下周发布计划定在周五下午。' });
    newStore.append(sid, FRAME.ASSISTANT, { text: '已记下，周五下午按验收清单执行发布计划。' });

    // ── 对拍 1：ECHO 对话词面召回 0 漂移 + 对齐校验 aligned===true + 非对话行字节数大幅下降 ──
    const oldDbPath = path.join(oldDir, 'meta.sqlite');
    const newDbPath = path.join(newDir, 'meta.sqlite');
    const initOld = openMetaStore({ path: oldDbPath, mode: 'readwrite', migrateOnOpen: true });
    initOld.close();
    const initNew = openMetaStore({ path: newDbPath, mode: 'readwrite', migrateOnOpen: true });
    initNew.close();

    const syncOld = runV4EchoSync({ db: oldDbPath, sessionsRoot: path.join(oldDir, 'sessions'), prefix: 's_parity_' });
    const syncNew = runV4EchoSync({ db: newDbPath, sessionsRoot: path.join(newDir, 'sessions'), prefix: 's_parity_' });
    assert.equal(syncOld.ok, true, '旧模式 ECHO 同步失败: ' + JSON.stringify(syncOld));
    assert.equal(syncNew.ok, true, '新模式 ECHO 同步失败: ' + JSON.stringify(syncNew));

    const oldMeta = openMetaStore({ path: oldDbPath, mode: 'readonly' });
    const newMeta = openMetaStore({ path: newDbPath, mode: 'readonly' });
    try {
      const newStats = echoStatsFor(newMeta.db);
      assert.equal(newStats.ok, true, '新模式 ECHO 完整性校验必须 ok === true');
      assert.equal(newStats.index.aligned, true, '新模式 ECHO 对齐校验必须 aligned === true');

      for (const q of [['量子缓存'], ['内存泄漏'], ['发布计划', '周五']]) {
        const oldHits = searchEcho(oldMeta.db, { terms: q, surface: 'words', includeNonDialogue: false, limit: 10 });
        const newHits = searchEcho(newMeta.db, { terms: q, surface: 'words', includeNonDialogue: false, limit: 10 });
        assert.ok(oldHits.words.results.length >= 1, `查询 "${q.join(' ')}" 应至少命中 1 条对话`);
        assert.deepEqual(
          newHits.words.results.map((h) => ({ ptr: h.ptr, text: h.text })),
          oldHits.words.results.map((h) => ({ ptr: h.ptr, text: h.text })),
          `对拍 1 失败：查询 "${q.join(' ')}" 的 ECHO 对话召回必须 0 漂移`
        );
      }

      const oldOtherBytes = oldMeta.db.prepare("SELECT SUM(LENGTH(text)) AS n FROM echo_words WHERE content_class != 'dialogue'").get().n || 0;
      const newOtherBytes = newMeta.db.prepare("SELECT SUM(LENGTH(text)) AS n FROM echo_words WHERE content_class != 'dialogue'").get().n || 0;
      assert.ok(newOtherBytes < oldOtherBytes * 0.4, `非对话行字节数应显著下降 (old=${oldOtherBytes}, new=${newOtherBytes})`);

      // ── 对拍 2 & 3：ECHO 向量/图记忆 & 既视感数据源（WHERE content_class='dialogue'）100% 0 漂移 ──
      // 注：content_hash 含帧写入毫秒时间戳 t，两套独立临时会话写入存在 ~2ms 差异，故逐字段比对 session/seq/role/content_class/text。
      const oldDialogueRows = oldMeta.db.prepare("SELECT session, seq, role, content_class, text FROM echo_words WHERE content_class = 'dialogue' ORDER BY word_ord").all();
      const newDialogueRows = newMeta.db.prepare("SELECT session, seq, role, content_class, text FROM echo_words WHERE content_class = 'dialogue' ORDER BY word_ord").all();
      assert.ok(oldDialogueRows.length >= 4, '对话面源数据应有完整问答行');
      assert.deepEqual(newDialogueRows, oldDialogueRows, '对拍 2 & 3 失败：对话面源数据必须与旧模式逐字节 100% 一致');
    } finally {
      oldMeta.close();
      newMeta.close();
    }

    // ── 对拍 4：会话级检索兼容 + soul_frame 单帧透明水合 + 淘汰优雅降级 ──
    const oldDialogSearch = oldStore.search(sid, '发布计划');
    const newDialogSearch = newStore.search(sid, '发布计划');
    assert.deepEqual(newDialogSearch.map((x) => x.seq), oldDialogSearch.map((x) => x.seq));
    assert.ok(newStore.search(sid, 'quantum-cache.mjs').length >= 1, '新帧索引应照常命中工具目标路径');
    assert.ok(newStore.search(sid, 'E_PARITY_BOOM').length >= 1, '新帧索引应照常命中失败报错首行');
    assert.ok(extractText(fRes1).includes('quantum-cache.mjs'));

    process.env.AGENT_SOUL_DATA = newDir;
    const hydratedRaw = await callMcpTool('soul_frame', { session: sid, seq: fRes1.seq });
    const hydratedObj = JSON.parse(hydratedRaw);
    assert.equal(hydratedObj._hydratedFromToolStore, true);
    assert.equal(hydratedObj.content, bigCode, 'soul_frame 单帧读取必须透明水合回与旧模式逐字节一致的完整原文');

    // ── 对拍 5：换气器官不误伤已折叠 TOOL_REF + 检查点压缩成败统计 100% 一致 ──
    assert.equal(isPlaceholderFrame(fRes1), true, '换气必须识别 [TOOL_REF] 为已折占位');
    assert.equal(isPurgeableFrame(fRes1), false, '换气不得重复清理已折叠工具帧');
    assert.equal(isToolFrameFailed(fRes1), false);
    assert.equal(isToolFrameFailed(fRes2), true);

    const oldCompact = compactNativeSession({ store: oldStore, sessionId: sid, keepTailFrames: 2, ratio: 0.8, force: true, dryRun: true });
    const newCompact = compactNativeSession({ store: newStore, sessionId: sid, keepTailFrames: 2, ratio: 0.8, force: true, dryRun: true });
    assert.equal(oldCompact.ok, true);
    assert.equal(newCompact.ok, true);
    assert.ok(oldCompact.preview.includes('read_file ×1（成功 1 / 失败 0）'), '旧模式检查点成功计数参考: ' + oldCompact.preview);
    assert.ok(newCompact.preview.includes('read_file ×1（成功 1 / 失败 0）'), '新模式检查点成功计数必须一致: ' + newCompact.preview);
    assert.ok(oldCompact.preview.includes('run_shell ×1（成功 0 / 失败 1）'), '旧模式检查点失败计数参考: ' + oldCompact.preview);
    assert.ok(newCompact.preview.includes('run_shell ×1（成功 0 / 失败 1）'), '新模式检查点失败计数必须一致: ' + newCompact.preview);

    // ── 对拍 6：前端 GET /api/session/:id/frames 与重启后 GET /api/sessions/:id/tool-outputs/:callId ──
    const cfg = structuredClone(DEFAULTS);
    cfg.dataDir = newDir;
    cfg.host = '127.0.0.1';
    cfg.port = 0;
    cfg.quiet = true;
    const tools = new ToolRegistry();
    const mockLlm = { ready: () => true, stats: () => ({ ready: true, calls: 0, failures: 0 }) };
    const loop = new AgentLoop({ store: newStore, llm: mockLlm, tools, config: cfg });
    loop.__toolLogClient = toolClient;
    const bus = new EventBus();
    const harnessRuntime = createHarnessRuntime({ store: newStore, loop, tools });
    uiServer = createServer({ store: newStore, loop, tools, config: cfg, bus, llm: mockLlm, harnessRuntime });
    const port = await new Promise((resolve) => {
      uiServer.listen(0, '127.0.0.1', () => resolve(uiServer.address().port));
    });

    const authToken = fs.readFileSync(path.join(newDir, 'token.txt'), 'utf8').trim();
    const authHeaders = { 'x-soul-token': authToken };

    // 列表接口：所有工具帧均有可读 content，无空白
    const framesRes = await httpJson(port, 'GET', `/api/session/${sid}/frames`, authHeaders);
    assert.equal(framesRes.status, 200);
    const uiRes1 = framesRes.json.frames.find((f) => f.callId === 'c1' && f.type === FRAME.TOOL_RESULT);
    assert.ok(uiRes1 && uiRes1.content.startsWith('[TOOL_REF tool:'));
    assert.equal(uiRes1.folded, true);

    // 清空进程 LRU（模拟服务重启），从 Domain 5 分卷库完整展开原始 args + output
    loop.__toolOutputs.clear();
    const expandRes = await httpJson(port, 'GET', `/api/sessions/${sid}/tool-outputs/c1`, authHeaders);
    assert.equal(expandRes.status, 200);
    assert.equal(expandRes.json.source, 'tool-store');
    assert.equal(expandRes.json.output, bigCode);
    assert.equal(expandRes.json.args.path, '/mock/ws/quantum-cache.mjs');

    // 分卷超期淘汰后：soul_frame 与 /api/sessions/:id/tool-outputs/:callId 均优雅返回 TOOL_SHARD_PRUNED 不崩溃
    stub._markShardPruned(p1.shardId);
    const prunedFrame = JSON.parse(await callMcpTool('soul_frame', { session: sid, seq: fRes1.seq }));
    assert.equal(prunedFrame._toolLogUnavailable?.code, 'TOOL_SHARD_PRUNED');

    const prunedHttp = await httpJson(port, 'GET', `/api/sessions/${sid}/tool-outputs/c1`, authHeaders);
    assert.equal(prunedHttp.status, 410);
    assert.equal(prunedHttp.json.code, 'TOOL_SHARD_PRUNED');
    assert.ok(prunedHttp.json.fallbackSummary.includes('[TOOL_REF'));
  } finally {
    if (uiServer) await new Promise((r) => uiServer.close(() => r()));
    setActiveToolLogClient(prevActiveClient || null);
    if (prevDataDir === undefined) delete process.env.AGENT_SOUL_DATA;
    else process.env.AGENT_SOUL_DATA = prevDataDir;
    rmDir(root);
  }
});

// ─── 6. 老帧运行期虚拟折叠（零改盘）+ tool_log_read 支持 v4log: 回读 ─────────

test('6. 老会话帧运行期虚拟折叠（零改盘挂 v4log: 门牌）与 tool_log_read v4log 回查全路径', async () => {
  const dir = makeTmpDir('as-tcp-legacy-vfold-');
  try {
    const store = new SessionStore(dir);
    const sid = 's_legacy_vfold';
    store.create(dir, null, { id: sid });

    const legacyCode = Array.from({ length: 120 }, (_, i) => `export const legacyLine_${i + 1} = "中文历史源码行_${i + 1}";`).join('\n');
    const legacyWriteBody = Array.from({ length: 90 }, (_, i) => `// 新写入代码第 ${i + 1} 行\nfunction fn_${i + 1}() { return ${i + 1}; }`).join('\n');
    const askReply = '用户已确认：请保留旧会话原文件不变，直接走内存虚拟折叠即可。'.repeat(6);

    // 模拟升级前的老会话（无 turnId / 无 toolPtr / 无 pointerText）
    store.append(sid, FRAME.USER, { text: '请排查历史模块并修改配置' });
    const fCallRead = store.append(sid, FRAME.TOOL_CALL, { callId: 'lc1', name: 'read_file', args: { path: '/mock/ws/legacy-core.mjs' } });
    const fResRead = store.append(sid, FRAME.TOOL_RESULT, { callId: 'lc1', name: 'read_file', ok: true, content: legacyCode });
    const fCallWrite = store.append(sid, FRAME.TOOL_CALL, { callId: 'lc2', name: 'write_file', args: { path: '/mock/ws/legacy-out.mjs', content: legacyWriteBody } });
    store.append(sid, FRAME.TOOL_RESULT, { callId: 'lc2', name: 'write_file', ok: true, content: '已写入 /mock/ws/legacy-out.mjs' });
    store.append(sid, FRAME.TOOL_CALL, { callId: 'lc3', name: 'ask_user', args: { question: '是否允许修改？' } });
    store.append(sid, FRAME.TOOL_RESULT, { callId: 'lc3', name: 'ask_user', ok: true, content: askReply });
    store.append(sid, FRAME.TOOL_CALL, { callId: 'lc4', name: 'todo_write', args: { items: [{ text: '步骤1', done: false }] } });
    const fTodo1 = store.append(sid, FRAME.TOOL_RESULT, { callId: 'lc4', name: 'todo_write', ok: true, content: JSON.stringify({ ok: true, step: 1, detail: 'x'.repeat(300) }) });
    store.append(sid, FRAME.TOOL_CALL, { callId: 'lc5', name: 'todo_write', args: { items: [{ text: '步骤1', done: true }] } });
    store.append(sid, FRAME.TOOL_RESULT, { callId: 'lc5', name: 'todo_write', ok: true, content: JSON.stringify({ ok: true, step: 2, detail: 'y'.repeat(300) }) });
    store.append(sid, FRAME.ASSISTANT, { text: '已完成排查与更新。' });

    const framesPath = path.join(dir, 'sessions', sid, 'frames.jsonl');
    const diskHashBefore = crypto.createHash('sha256').update(fs.readFileSync(framesPath)).digest('hex');

    // 新回合续聊该老会话：显式选择 turn-fold，逐回合验证老帧的内存虚拟折叠。
    const prep1 = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: 'P',
      manual: 'M',
      input: '继续下一步核查',
      currentTurnId: 'turn_after_upgrade',
      prefixCacheMode: 'turn-fold',
    });
    const prep2 = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: 'P',
      manual: 'M',
      input: '继续下一步核查',
      currentTurnId: 'turn_after_upgrade',
      prefixCacheMode: 'turn-fold',
    });

    assert.equal(prep1.foldedTools.virtualFoldedCount >= 2, true, '老帧应触发运行期虚拟折叠');
    assert.equal(
      JSON.stringify(prep1.messages),
      JSON.stringify(prep2.messages),
      '老帧虚拟折叠跨步必须 100% 逐字节确定，不破坏前缀缓存'
    );

    const msgRead = prep1.messages.find((m) => m.role === 'tool' && m.tool_call_id === 'lc1');
    const expectedReadPtr = `v4log:${sid}#seq=${fResRead.seq}`;
    assert.ok(msgRead && msgRead.content.startsWith(`[TOOL_REF ${expectedReadPtr}`), '老 read_file 应虚拟折为 v4log 门牌: ' + msgRead?.content);
    assert.ok(msgRead.content.length < legacyCode.length * 0.15, '老 read_file 虚拟折叠应节省 >85% 字符');

    // 老 write_file 大入参字段级虚拟折叠
    const writeCallMsg = prep1.messages.find(
      (m) => m.role === 'assistant' && Array.isArray(m.tool_calls) && m.tool_calls.some((t) => t.id === 'lc2')
    );
    const writeTc = writeCallMsg.tool_calls.find((t) => t.id === 'lc2');
    const writeArgsObj = JSON.parse(writeTc.function.arguments);
    assert.equal(writeArgsObj.path, '/mock/ws/legacy-out.mjs');
    assert.ok(
      typeof writeArgsObj.content === 'string' &&
      writeArgsObj.content.startsWith('[FOLDED_ARG:') &&
      writeArgsObj.content.includes(`ref=v4log:${sid}#seq=${fCallWrite.seq}:args.content`),
      '老 write_file 大入参应字段级虚拟折叠并带 v4log:args.content 门牌'
    );

    // ask_user (foldPolicy=never) 绝不虚拟折叠
    const msgAsk = prep1.messages.find((m) => m.role === 'tool' && m.tool_call_id === 'lc3');
    assert.equal(msgAsk.content, askReply, 'ask_user (foldPolicy=never) 不得被虚拟折叠');

    // 老 todo_write 旧快照被 supersedeKey 压为单行 [TOOL_SUPERSEDED]
    const msgTodo1 = prep1.messages.find((m) => m.role === 'tool' && m.tool_call_id === 'lc4');
    assert.ok(
      msgTodo1 && msgTodo1.content.startsWith('[TOOL_SUPERSEDED by=lc5') && msgTodo1.content.includes(`v4log:${sid}#seq=${fTodo1.seq}`),
      '老 todo_write 历史快照应被 supersede 压成单行'
    );

    // 磁盘原文件 0 改动
    const diskHashAfter = crypto.createHash('sha256').update(fs.readFileSync(framesPath)).digest('hex');
    assert.equal(diskHashAfter, diskHashBefore, '运行期虚拟折叠绝不得改写磁盘 frames.jsonl');

    // tool_log_read 透明支持 v4log: 门牌（slice / grep / args + 路径穿越硬拒）
    assert.equal(tryParseV4LogPtr('v4log:../evil#seq=1'), null);
    const reg = new ToolRegistry();
    registerToolLogReadTool(reg, { store });

    const rSlice = await reg.execute('tool_log_read', { ptr: expectedReadPtr, mode: 'slice', startLine: 10, limit: 5, maxBytes: 400 });
    assert.equal(rSlice.ok, true);
    assert.equal(rSlice.rawResult.ok, true);
    assert.equal(rSlice.rawResult.source, 'v4log');
    assert.ok(rSlice.rawResult.text.includes('10: export const legacyLine_10'));
    assert.equal(rSlice.rawResult.text.includes('\uFFFD'), false);

    const rGrep = await reg.execute('tool_log_read', { ptr: expectedReadPtr, mode: 'grep', pattern: '中文历史源码行_77', contextLines: 1 });
    assert.equal(rGrep.rawResult.ok, true);
    assert.equal(rGrep.rawResult.totalHits, 1);
    assert.equal(rGrep.rawResult.matches[0].line, 77);

    // 直接传 ref=v4log:<sid>#seq=<callSeq>:args.content 且不填 mode，自动路由到 args 模式
    const rArgs = await reg.execute('tool_log_read', { ptr: `v4log:${sid}#seq=${fCallWrite.seq}:args.content`, startLine: 1, limit: 10 });
    assert.equal(rArgs.rawResult.ok, true);
    assert.equal(rArgs.rawResult.source, 'v4log');
    assert.equal(rArgs.rawResult.argKey, 'content');
    assert.ok(rArgs.rawResult.text.includes('function fn_1()'));
  } finally {
    rmDir(dir);
  }
});

// ─── 7. 可选离线存量日志瘦身 CLI（--dry-run / --apply / ECHO 0 漂移 / --rollback） ───

test('7. 可选离线瘦身迁移工具：--dry-run 0写盘、活跃保护、--apply 真实 Domain 5 回填与 ECHO 0 漂移、--rollback 逐字节还原', async () => {
  const dir = makeTmpDir('as-tcp-offline-mig-');
  const bin = findKernelBinary();
  let kernel = null;
  let prevClient = null;
  try {
    const store = new SessionStore(dir);
    const sid = 's_mig_01';
    store.create(dir, null, { id: sid });

    const aug2026Ms = Date.UTC(2026, 7, 15, 10, 0, 0); // 2026-08-15 -> 应按历史时间落入 202608p1 分卷
    const bigRead = Array.from({ length: 160 }, (_, i) => `const migratedRow_${i + 1} = "存量历史代码行_${i + 1}";`).join('\n');
    const bigWrite = Array.from({ length: 100 }, (_, i) => `export const outVal_${i + 1} = ${i + 1};`).join('\n');
    const askKeep = '用户明确要求不要折叠的问答内容。'.repeat(10);

    store.append(sid, FRAME.USER, { t: aug2026Ms, text: '帮我重构旧仓库模块' });
    const fCallR = store.append(sid, FRAME.TOOL_CALL, { t: aug2026Ms + 1000, callId: 'm_read_1', name: 'read_file', args: { path: '/mock/ws/old-mod.mjs' } });
    const fResR = store.append(sid, FRAME.TOOL_RESULT, { t: aug2026Ms + 2000, callId: 'm_read_1', name: 'read_file', ok: true, content: bigRead });
    const fCallW = store.append(sid, FRAME.TOOL_CALL, { t: aug2026Ms + 3000, callId: 'm_write_1', name: 'write_file', args: { path: '/mock/ws/new-mod.mjs', content: bigWrite } });
    store.append(sid, FRAME.TOOL_RESULT, { t: aug2026Ms + 4000, callId: 'm_write_1', name: 'write_file', ok: true, content: '已写入 /mock/ws/new-mod.mjs' });
    store.append(sid, FRAME.TOOL_CALL, { t: aug2026Ms + 5000, callId: 'm_ask_1', name: 'ask_user', args: { question: '确认方案？' } });
    const fResAsk = store.append(sid, FRAME.TOOL_RESULT, { t: aug2026Ms + 6000, callId: 'm_ask_1', name: 'ask_user', ok: true, content: askKeep });
    store.append(sid, FRAME.ASSISTANT, { text: '旧模块重构已完成。' });

    // 把磁盘上的历史帧时间戳改写为 2026-08-15（模拟真实历史旧会话文件，因 store.append 总是写当前时间）
    const framesPath = path.join(dir, 'sessions', sid, 'frames.jsonl');
    const backdated = fs.readFileSync(framesPath, 'utf8')
      .split('\n')
      .filter(Boolean)
      .map((line, i) => {
        const obj = JSON.parse(line);
        obj.t = aug2026Ms + i * 1000;
        return JSON.stringify(obj);
      })
      .join('\n') + '\n';
    fs.writeFileSync(framesPath, backdated, 'utf8');

    const origBytes = fs.readFileSync(framesPath);
    const origSha = crypto.createHash('sha256').update(origBytes).digest('hex');
    const origSeqs = store.load(sid).frames.map((f) => f.seq);

    // 迁移前先做一次 ECHO 增量同步（模拟老用户已有 meta.sqlite）
    const dbPath = path.join(dir, 'meta.sqlite');
    const initDb = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
    initDb.close();
    const syncBefore = runV4EchoSync({ db: dbPath, sessionsRoot: path.join(dir, 'sessions'), prefix: 's_mig_' });
    assert.equal(syncBefore.ok, true, '迁移前 ECHO 同步失败: ' + JSON.stringify(syncBefore));

    // 7a. 活跃会话保护：默认 60s 内刚写过的会话必须跳过
    const skipRes = await migrateLegacyToolLogs({ dataDir: dir, mode: 'dry-run', activeGraceMs: 60_000 });
    assert.equal(skipRes.ok, true);
    assert.equal(skipRes.sessionsSkippedActive, 1);

    // 7b. --dry-run：0 写盘，准确预估回收体积
    const dryRes = await migrateLegacyToolLogs({ dataDir: dir, mode: 'dry-run', activeGraceMs: 0 });
    assert.equal(dryRes.ok, true);
    assert.equal(dryRes.sessionsEligible, 1);
    assert.equal(dryRes.legacyToolPairs, 2); // read_file + write_file；ask_user 跳过
    assert.ok(dryRes.reclaimedBytes > 4000);
    assert.equal(crypto.createHash('sha256').update(fs.readFileSync(framesPath)).digest('hex'), origSha, 'dry-run 不得修改 frames.jsonl');
    assert.equal(fs.existsSync(path.join(dir, 'tool-logs')), false, 'dry-run 不得创建 tool-logs 目录');

    // 7c. --apply：优先走真实 Rust 内核，否则退化到内存桩
    let client;
    if (bin) {
      kernel = createKernelClient({ dataDir: dir, binPath: bin });
      assert.equal(await kernel.start(8000), true);
      client = createToolLogClient({ getKernel: () => kernel });
    } else {
      client = createToolLogClient({ getKernel: () => null, fallbackStub: createInMemoryToolLogStub() });
    }
    prevClient = setActiveToolLogClient(client);

    const applyRes = await migrateLegacyToolLogs({ dataDir: dir, mode: 'apply', activeGraceMs: 0, toolLogClient: client });
    assert.equal(applyRes.ok, true);
    assert.equal(applyRes.sessionsMigrated, 1);
    assert.ok(applyRes.newBytesTotal < applyRes.origBytesTotal * 0.4, `frames.jsonl 应显著瘦身 (${applyRes.origBytesTotal} -> ${applyRes.newBytesTotal})`);
    assert.ok(applyRes.receiptPath && fs.existsSync(applyRes.receiptPath));

    // 校验 100% seq 不变 + read_file/write_file 挂新门牌 + ask_user 保持原文
    const storeAfter = new SessionStore(dir);
    const loadedAfter = storeAfter.load(sid);
    assert.deepEqual(loadedAfter.frames.map((f) => f.seq), origSeqs, '迁移后所有帧 seq 必须 100% 保持不变');

    const migratedRead = loadedAfter.frames.find((f) => f.seq === fResR.seq);
    const migratedWriteCall = loadedAfter.frames.find((f) => f.seq === fCallW.seq);
    const untouchedAsk = loadedAfter.frames.find((f) => f.seq === fResAsk.seq);
    assert.ok(migratedRead.toolPtr && migratedRead.toolPtr.startsWith('tool:'));
    if (bin) {
      assert.ok(migratedRead.toolPtr.startsWith('tool:202608p1:'), '应按老帧原始时间戳落入对应年月分卷 202608p1: ' + migratedRead.toolPtr);
    }
    assert.equal(migratedRead.folded, true);
    assert.ok(migratedWriteCall.foldedArgs && String(migratedWriteCall.foldedArgs.content).startsWith('[FOLDED_ARG:'));
    assert.equal(untouchedAsk.content, askKeep, 'ask_user 在离线迁移中必须原样保留');

    // 通过 tool_log_read 从 Domain 5 逐字节回读迁移后的原文与大入参
    const reg = new ToolRegistry();
    registerToolLogReadTool(reg, { store: storeAfter });
    const gotRead = await client.get({ ptr: migratedRead.toolPtr });
    assert.equal(gotRead.ok, true);
    assert.equal(gotRead.record.rawOutput, bigRead);
    const readBackArgs = await reg.execute('tool_log_read', { ptr: `${migratedWriteCall.toolPtr}:args.content` });
    assert.equal(readBackArgs.rawResult.ok, true);
    assert.ok(readBackArgs.rawResult.text.includes('export const outVal_1 = 1;'));

    // 校验 ECHO 增量同步 0 漂移（因 seq 1:1 不变，lastSeq 无新增 → UNCHANGED，不重复入库）
    const syncAfter = runV4EchoSync({ db: dbPath, sessionsRoot: path.join(dir, 'sessions'), prefix: 's_mig_' });
    assert.equal(syncAfter.ok, true);
    assert.equal(syncAfter.code, 'UNCHANGED');
    assert.equal(syncAfter.wrote, false);

    // 7d. --rollback：校验备份 SHA-256 并逐字节还原原始 frames.jsonl
    const rbRes = rollbackLegacyToolLogs({ receiptPath: applyRes.receiptPath });
    assert.equal(rbRes.ok, true);
    assert.equal(rbRes.sessionsRestored, 1);
    const restoredSha = crypto.createHash('sha256').update(fs.readFileSync(framesPath)).digest('hex');
    assert.equal(restoredSha, origSha, 'rollback 后 frames.jsonl 必须与迁移前逐字节 100% 一致');
  } finally {
    if (prevClient !== null) setActiveToolLogClient(prevClient);
    if (kernel) {
      try { await kernel.stop(); } catch { /* ignore */ }
    }
    rmDir(dir);
  }
});
