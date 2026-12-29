import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop, TOOL_RESULT_PREVIEW_CHARS } from '../src/agent/loop.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { EventBus } from '../src/events/bus.mjs';
import { createServer, RESTART_EXIT_CODE } from '../src/web/server.mjs';
import { createPluginHost } from '../src/kernel/plugin-host.mjs';
import { openMetaStore, ensureArtifactReviewColumns, reviewArtifact, registerArtifact } from '../src/db/index.mjs';
import { relToSource } from '../src/db/locator.mjs';
import { handleArtifactsHttp, isDeniedArtifactPath, redactArtifactText } from '../src/web/artifacts-http.mjs';
import { readArchiveLayer, clearStatusDataCaches } from '../src/web/status-data.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function makeConfig(dataDir, extra = {}) {
  const cfg = structuredClone(DEFAULTS);
  cfg.dataDir = dataDir;
  cfg.workspace = dataDir;
  cfg.port = 0;
  cfg.quiet = true;
  cfg.huanqi = { processGuard: false };
  cfg.memory = { libraryDir: dataDir, indexFile: 'meta.sqlite' };
  return { ...cfg, ...extra };
}

function readToken(dataDir) {
  return fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
}

function httpJson(port, method, reqPath, { body = null, token = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body !== null ? Buffer.from(JSON.stringify(body), 'utf8') : null;
    const headers = {};
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    if (token) headers['X-Soul-Token'] = token;

    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers,
      timeout: 15000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { raw += c; });
      res.on('end', () => {
        let json = null;
        try { json = raw ? JSON.parse(raw) : null; } catch {}
        resolve({ status: res.statusCode, headers: res.headers, raw, json });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('HTTP timeout')); });
    if (payload) req.write(payload);
    req.end();
  });
}

function postSse(port, reqPath, body, token) {
  return new Promise((resolve, reject) => {
    const payload = Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {
      'Content-Type': 'application/json',
      'Content-Length': payload.length,
    };
    if (token) headers['X-Soul-Token'] = token;
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method: 'POST',
      headers,
      timeout: 15000,
    }, (res) => {
      let raw = '';
      res.setEncoding('utf8');
      res.on('data', (c) => { raw += c; });
      res.on('end', () => {
        const events = [];
        for (const block of raw.split('\n\n')) {
          for (const line of block.split('\n')) {
            if (line.startsWith('data: ')) {
              try { events.push(JSON.parse(line.slice(6))); } catch {}
            }
          }
        }
        resolve({ status: res.statusCode, headers: res.headers, raw, events });
      });
    });
    req.on('error', reject);
    req.on('timeout', () => { try { req.destroy(); } catch {} reject(new Error('SSE timeout')); });
    req.write(payload);
    req.end();
  });
}

async function listen(server) {
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  return server.address().port;
}

async function closeServer(server) {
  if (!server) return;
  await new Promise((resolve) => {
    try {
      server.close(() => resolve());
      server.closeAllConnections?.();
    } catch {
      resolve();
    }
  });
}

// 1x1 合法 PNG base64
const TINY_PNG_B64 = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+X2dIAAAAASUVORK5CYII=';

test('1. Tool outputs: 完整按需拉取、durationMs、800字 preview、LRU+帧回退、跨 session 隔离、256KB 上限与脱敏', async () => {
  const dir = makeTmpDir('as-v22-toolout-');
  let server = null;
  try {
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const sidA = store.create(dir, null, { id: 'sess_tool_a' }).id;
    const sidB = store.create(dir, null, { id: 'sess_tool_b' }).id;

    const tools = new ToolRegistry();
    const longDiffLines = [];
    for (let i = 1; i <= 40; i++) {
      longDiffLines.push(`+${String(i).padStart(3, '0')}: const line_${i} = "full-diff-payload-segment-${i}";`);
    }
    const fullDiffOutput = [
      '--- a/src/demo.mjs',
      '+++ b/src/demo.mjs',
      '@@ -1,2 +1,40 @@',
      ...longDiffLines,
      'secret_sample=sk-mocktestplaceholder1234567890abcdef',
    ].join('\n');

    tools.register({
      name: 'patch_file',
      description: '模拟文件 diff 修改',
      parameters: { type: 'object', properties: { path: { type: 'string' } } },
      handler: async () => {
        await new Promise((r) => setTimeout(r, 25));
        return fullDiffOutput;
      },
    });
    tools.register({
      name: 'read_file',
      description: '并发只读 1',
      parameters: { type: 'object', properties: { path: { type: 'string' } } },
      handler: async ({ path: p }) => {
        await new Promise((r) => setTimeout(r, 15));
        return 'FILE_CONTENT:' + p;
      },
    });
    tools.register({
      name: 'grep_files',
      description: '并发只读 2',
      parameters: { type: 'object', properties: { pattern: { type: 'string' } } },
      handler: async ({ pattern }) => {
        await new Promise((r) => setTimeout(r, 15));
        return 'GREP_HITS:' + pattern;
      },
    });

    let stepCall = 0;
    const mockLlm = {
      ready: () => true,
      protocol: 'openai',
      model: 'mock-v22',
      baseUrl: 'http://127.0.0.1',
      endpoint: () => 'http://127.0.0.1/v1',
      stats: () => ({ ready: true, calls: stepCall, failures: 0 }),
      async chatRetry() {
        stepCall += 1;
        if (stepCall === 1) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [
              { id: 'call_read_1', name: 'read_file', args: { path: 'src/a.mjs' } },
              { id: 'call_grep_2', name: 'grep_files', args: { pattern: 'foo' } },
            ],
          };
        }
        if (stepCall === 2) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [
              {
                id: 'call_diff_3',
                name: 'patch_file',
                args: { path: 'src/demo.mjs', apiKey: 'sk-mocktestplaceholder999999999999' },
              },
            ],
          };
        }
        return { text: '全部修改已完成。', reasoning: '', toolCalls: [] };
      },
    };

    const bus = new EventBus();
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });
    server = createServer({ store, loop, tools, config, bus, llm: mockLlm, harnessRuntime });
    const port = await listen(server);
    const token = readToken(dir);

    const sse = await postSse(port, '/api/turn', { sessionId: sidA, text: '读取并修改 demo.mjs' }, token);
    assert.equal(sse.status, 200);

    const toolResults = sse.events.filter((e) => e.kind === 'tool_result');
    assert.equal(toolResults.length, 3);

    // 并发只读两个工具均含 durationMs 与 outputRef
    const rRead = toolResults.find((e) => e.callId === 'call_read_1');
    const rGrep = toolResults.find((e) => e.callId === 'call_grep_2');
    assert.equal(rRead.parallel, true);
    assert.equal(rGrep.parallel, true);
    assert.ok(Number.isInteger(rRead.durationMs) && rRead.durationMs >= 10, 'read_file 应记录真实耗时');
    assert.equal(rRead.truncated, false);
    assert.equal(rRead.outputRef, `/api/sessions/${sidA}/tool-outputs/call_read_1`);

    // 超长 diff 工具：preview ~800 字，向后兼容 content === preview，附带 fullLength / truncated / durationMs / outputRef
    const rDiff = toolResults.find((e) => e.callId === 'call_diff_3');
    assert.ok(rDiff, '应包含 call_diff_3 的 tool_result 事件');
    assert.equal(rDiff.preview.length, TOOL_RESULT_PREVIEW_CHARS);
    assert.equal(rDiff.content, rDiff.preview);
    assert.equal(rDiff.truncated, true);
    assert.equal(rDiff.fullLength, fullDiffOutput.length);
    assert.ok(rDiff.durationMs >= 15, 'patch_file 应记录真实耗时: ' + rDiff.durationMs);
    assert.equal(rDiff.outputRef, `/api/sessions/${sidA}/tool-outputs/call_diff_3`);

    // 1. 按需拉取完整原始输出（命中 LRU）
    const fullRes = await httpJson(port, 'GET', rDiff.outputRef);
    assert.equal(fullRes.status, 200);
    assert.equal(fullRes.json.ok, true);
    assert.equal(fullRes.json.source, 'lru');
    assert.equal(fullRes.json.tool, 'patch_file');
    assert.equal(fullRes.json.okResult, true);
    assert.equal(fullRes.json.durationMs, rDiff.durationMs);
    assert.ok(fullRes.json.output.includes('+040: const line_40'), '应包含完整 Diff 末尾行');
    assert.equal(fullRes.json.truncated, false);
    // 凭据脱敏验证
    assert.equal(fullRes.json.args.apiKey, '<REDACTED>');
    assert.ok(!fullRes.json.output.includes('sk-mocktestplaceholder1234567890abcdef'), '输出中的 sk- 凭据应脱敏');
    assert.ok(fullRes.json.output.includes('sk-<REDACTED>'));

    // 2. 超大输出安全上限裁剪测试 (?maxBytes=1024)
    const capRes = await httpJson(port, 'GET', rDiff.outputRef + '?maxBytes=1024');
    assert.equal(capRes.status, 200);
    assert.equal(capRes.json.truncated, true);
    assert.ok(capRes.json.returnedBytes <= 1024);
    assert.ok(capRes.json.totalBytes > 1024);

    // 3. 严格 session 隔离：用 sidB 拉取 sidA 的 callId 必须返回 404
    const crossRes = await httpJson(port, 'GET', `/api/sessions/${sidB}/tool-outputs/call_diff_3`);
    assert.equal(crossRes.status, 404);
    assert.equal(crossRes.json.code, 'TOOL_OUTPUT_NOT_FOUND');

    // 不存在的 session 返回 404
    const noSessRes = await httpJson(port, 'GET', '/api/sessions/nonexistent_sess/tool-outputs/call_diff_3');
    assert.equal(noSessRes.status, 404);
    assert.equal(noSessRes.json.code, 'SESSION_NOT_FOUND');

    // 4. 清空进程 LRU（模拟重启），回退磁盘 frames.jsonl 依然可读完整输入与输出
    loop.__toolOutputs.clear();
    const diskRes = await httpJson(port, 'GET', rDiff.outputRef);
    assert.equal(diskRes.status, 200);
    assert.ok(
      diskRes.json.source === 'tool-store' || diskRes.json.source === 'frames',
      `expected disk persistence source (tool-store or frames), got ${diskRes.json.source}`,
    );
    assert.ok(diskRes.json.output.includes('+040: const line_40'));
    assert.equal(diskRes.json.args.apiKey, '<REDACTED>');
    assert.equal(diskRes.json.durationMs, rDiff.durationMs);
  } finally {
    await closeServer(server);
    rmDir(dir);
  }
});

test('2. Antigravity 结构化 SSE 协议事件：focus_update / steps_update / artifact_event / huanqi-decl-*', async () => {
  const dir = makeTmpDir('as-v22-sse-');
  let server = null;
  try {
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 'sess_sse_v22' }).id;
    const tools = new ToolRegistry();
    tools.register({
      name: 'run_shell',
      description: '执行测试命令',
      parameters: { type: 'object', properties: { command: { type: 'string' } } },
      handler: async () => ({
        ok: true,
        content: 'all 12 tests passed',
        artifact: {
          artifactId: 'art_inline_test_01',
          kind: 'report',
          title: '测试报告',
          status: 'present',
          reviewStatus: 'pending',
        },
        artifactAction: 'registered',
      }),
    });

    const bus = new EventBus();
    let calls = 0;
    const mockLlm = {
      ready: () => true,
      protocol: 'openai',
      model: 'mock-v22',
      baseUrl: 'http://127.0.0.1',
      endpoint: () => 'http://127.0.0.1/v1',
      stats: () => ({ ready: true, calls, failures: 0 }),
      async chatRetry() {
        calls += 1;
        if (calls === 1) {
          return {
            text: '',
            reasoning: 'let me run unit tests now',
            toolCalls: [{ id: 'c_test_1', name: 'run_shell', args: { command: 'node --test test/demo.test.mjs' } }],
          };
        }
        // 在回合期间通过 bus 广播一条外部注册 Artifact 事件，验证 SSE 实时转发
        bus.emit('artifact:event', {
          action: 'registered',
          sessionId: sid,
          artifact: { artifactId: 'art_bus_live_02', kind: 'plan', title: '实时计划产物' },
        }).catch(() => {});
        return { text: '测试全部通过并产出报告。', reasoning: '', toolCalls: [] };
      },
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });
    // 强制推一条 huanqi-decl-warn 事件验证格式规整
    loop.declWindow = {
      push() {
        if (calls === 1) {
          return { shouldReport: true, level: 'warn', median: 0.42, window: [0.41, 0.42, 0.43], chars: 180, escalated: false, top: [] };
        }
        return null;
      },
    };
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });
    server = createServer({ store, loop, tools, config, bus, llm: mockLlm, harnessRuntime });
    const port = await listen(server);
    const token = readToken(dir);

    const sse = await postSse(port, '/api/turn', { sessionId: sid, text: '跑测试并生成报告' }, token);
    assert.equal(sse.status, 200);

    const focusEvents = sse.events.filter((e) => e.kind === 'focus_update');
    assert.ok(focusEvents.some((e) => e.phase === 'thinking' && typeof e.elapsedMs === 'number'));
    assert.ok(focusEvents.some((e) => e.phase === 'testing' && e.tool === 'run_shell'));
    assert.ok(focusEvents.some((e) => e.phase === 'idle'));

    const stepsEvents = sse.events.filter((e) => e.kind === 'steps_update');
    assert.ok(stepsEvents.length >= 2, '应至少发射 running 与 done 两次 steps_update');
    assert.ok(stepsEvents.some((e) => Array.isArray(e.steps) && e.steps.some((s) => s.status === 'running' && s.toolCount === 1)));
    const lastSteps = stepsEvents[stepsEvents.length - 1].steps;
    assert.ok(lastSteps.every((s) => s.status === 'done'), '最终所有步进应收敛为 done');

    const artEvents = sse.events.filter((e) => e.kind === 'artifact_event');
    assert.ok(artEvents.some((e) => e.artifact && e.artifact.artifactId === 'art_inline_test_01'), '工具返回 artifact 应发射 artifact_event');
    assert.ok(artEvents.some((e) => e.artifact && e.artifact.artifactId === 'art_bus_live_02'), 'bus artifact:event 应实时转发到 SSE');

    const declEvent = sse.events.find((e) => e.kind === 'huanqi-decl-warn');
    assert.ok(declEvent, '应发射规整的 huanqi-decl-warn');
    assert.equal(declEvent.type, 'huanqi-decl-warn');
    assert.equal(declEvent.sessionId, sid);
    assert.equal(declEvent.level, 'warn');
    assert.equal(declEvent.step, 1);
  } finally {
    await closeServer(server);
    rmDir(dir);
  }
});

test('3. Artifact 账本：旧库自动 ALTER TABLE 迁移 + CRUD + 行内批注 + Proceed 门禁闭环 + 会话回注 + 只读闸 + status-data 读数', async () => {
  const dir = makeTmpDir('as-v22-artifacts-');
  let server = null;
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    // 3a. 验证旧库（只有 v5 列，无 review_status / comments_json）自动安全迁移且不丢数据
    const metaPath = path.join(dir, 'meta.sqlite');
    const legacyMeta = openMetaStore({ path: metaPath, mode: 'readwrite', migrateOnOpen: true });
    const legacyDir = path.join(dir, 'legacy-src');
    fs.mkdirSync(legacyDir, { recursive: true });
    fs.writeFileSync(path.join(legacyDir, 'old-plan.md'), '# Legacy Plan\n', 'utf8');
    legacyMeta.db.prepare(
      "insert into sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at) values ('legacy-src', 'v4-mirror', 'legacy', 'mirror', ?, 'dir', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z')"
    ).run(legacyDir);
    const legacyArt = legacyMeta.registerArtifact({
      sourceId: 'legacy-src',
      path: 'old-plan.md',
      kind: 'plan',
      title: '旧库计划',
      producerSession: 'sess_legacy_1',
    });
    assert.equal(legacyArt.artifact.reviewStatus, 'pending');
    assert.deepEqual(legacyArt.artifact.comments, []);
    const migRes = ensureArtifactReviewColumns(legacyMeta.db);
    assert.equal(migRes.hasReviewStatus, true);
    assert.equal(migRes.hasCommentsJson, true);
    const revLegacy = reviewArtifact(legacyMeta.db, legacyArt.artifact.artifactId, {
      decision: 'proceed',
      comments: [{ line: 1, text: '迁移兼容确认' }],
    });
    assert.equal(revLegacy.reviewStatus, 'approved');
    assert.equal(revLegacy.artifact.commentsCount, 1);
    legacyMeta.close();

    // 3b. 启动完整 HTTP 服务测 CRUD + Proceed 闭环
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 'sess_art_review' }).id;
    const tools = new ToolRegistry();
    const bus = new EventBus();
    const mockLlm = { ready: () => false, protocol: 'openai', model: 'mock', baseUrl: '', endpoint: () => '', stats: () => ({ ready: false }) };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });
    const harnessRuntime = createHarnessRuntime({ store, loop, tools });
    server = createServer({ store, loop, tools, config, bus, llm: mockLlm, harnessRuntime });
    const port = await listen(server);
    const token = readToken(dir);

    // 写接口无 token 严格 401
    const unauthPost = await httpJson(port, 'POST', '/api/artifacts', {
      body: { kind: 'plan', title: '未鉴权', content: 'test' },
    });
    assert.equal(unauthPost.status, 401);

    // 监听 bus artifact:event（EventBus 传给监听器的是 { type, at, payload }）
    const busEvents = [];
    bus.on('artifact:event', (ev) => busEvents.push(ev && ev.payload ? ev.payload : ev));

    // 注册 plan / diff / image 三类产物
    const planContent = '# 实施计划\n1. 修复 tool_result 截断\n2. 接入 Artifact 账本\n3. 跑通全量测试\n';
    const regPlan = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: {
        sessionId: sid,
        kind: 'plan',
        title: 'v2.2 后端升级计划',
        filename: 'v22-plan.md',
        content: planContent,
        metadata: { wave: 1 },
      },
    });
    assert.equal(regPlan.status, 201);
    assert.equal(regPlan.json.ok, true);
    const planId = regPlan.json.artifact.artifactId;
    assert.equal(regPlan.json.artifact.reviewStatus, 'pending');

    const regDiff = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: {
        sessionId: sid,
        kind: 'diff',
        title: 'loop.mjs 补丁',
        content: '--- a/loop.mjs\n+++ b/loop.mjs\n@@ -1 +1 @@\n-old\n+new\n',
      },
    });
    assert.equal(regDiff.status, 201);

    const regImg = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: {
        sessionId: sid,
        kind: 'image',
        title: '验收截图',
        encoding: 'base64',
        mimeType: 'image/png',
        content: TINY_PNG_B64,
      },
    });
    assert.equal(regImg.status, 201);
    const imgId = regImg.json.artifact.artifactId;

    // 敏感路径禁止注册
    const envFile = path.join(dir, '.env');
    fs.writeFileSync(envFile, 'SECRET=placeholder\n', 'utf8');
    const badSens = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: { path: envFile, kind: 'code' },
    });
    assert.equal(badSens.status, 403);
    assert.equal(badSens.json.code, 'SENSITIVE_FILE_DENIED');

    // 在会话托管目录放一个未入库文件，验证 GET /api/artifacts 只读合并扫描
    const unmanagedFile = path.join(dir, 'artifacts', sid, 'extra-report.md');
    fs.writeFileSync(unmanagedFile, '# Unregistered Report\n', 'utf8');

    const listAll = await httpJson(port, 'GET', `/api/artifacts?sessionId=${sid}&limit=20`);
    assert.equal(listAll.status, 200);
    assert.equal(listAll.json.registeredTotal, 3);
    assert.equal(listAll.json.scannedUnregistered, 1);
    assert.equal(listAll.json.items.length, 4);
    assert.ok(listAll.json.items.some((x) => x.registered === false && x.relPath.endsWith('extra-report.md')));

    const listPlanOnly = await httpJson(port, 'GET', `/api/artifacts?sessionId=${sid}&kind=plan`);
    assert.equal(listPlanOnly.status, 200);
    assert.equal(listPlanOnly.json.items.length, 1);
    assert.equal(listPlanOnly.json.items[0].artifactId, planId);

    // GET /api/artifacts/:id 正文 + 图片 base64
    const getPlan = await httpJson(port, 'GET', `/api/artifacts/${planId}`);
    assert.equal(getPlan.status, 200);
    assert.equal(getPlan.json.content, planContent);
    assert.equal(getPlan.json.contentEncoding, 'utf8');
    assert.equal(getPlan.json.verify.state, 'present');

    const getImg = await httpJson(port, 'GET', `/api/artifacts/${imgId}`);
    assert.equal(getImg.status, 200);
    assert.equal(getImg.json.contentEncoding, 'base64');
    assert.equal(getImg.json.mimeType, 'image/png');
    assert.equal(getImg.json.content, TINY_PNG_B64);

    // 3c. Review 闭环：先 comment（带行内批注），再 proceed 放行
    const commentRes = await httpJson(port, 'POST', `/api/artifacts/${planId}/review`, {
      token,
      body: {
        decision: 'comment',
        comments: [{ line: 2, quote: '修复 tool_result 截断', text: '请同时补齐 durationMs 与 256KB 上限' }],
      },
    });
    assert.equal(commentRes.status, 200);
    assert.equal(commentRes.json.reviewStatus, 'changes_requested');
    assert.equal(commentRes.json.artifact.commentsCount, 1);
    assert.equal(commentRes.json.sessionFeedback.injected, true);
    assert.equal(commentRes.json.sessionFeedback.sessionId, sid);

    const proceedRes = await httpJson(port, 'POST', `/api/artifacts/${planId}/review`, {
      token,
      body: {
        decision: 'proceed',
        comments: [{ line: 3, text: '方案清晰，准予执行' }],
      },
    });
    assert.equal(proceedRes.status, 200);
    assert.equal(proceedRes.json.reviewStatus, 'approved');
    assert.equal(proceedRes.json.artifact.commentsCount, 2);
    assert.equal(proceedRes.json.sessionFeedback.injected, true);

    // 核实审阅反馈已真实进入会话 steer 上下文队列！
    const steers = harnessRuntime.consumeSteers(sid);
    assert.equal(steers.length, 2);
    assert.ok(steers[0].text.includes('[L2]') && steers[0].text.includes('请同时补齐 durationMs'));
    assert.ok(steers[1].text.includes('Proceed') && steers[1].text.includes('方案清晰，准予执行'));

    // 核实再次读取详情包含全部 2 条批注与只追加审计事件
    const afterReview = await httpJson(port, 'GET', `/api/artifacts/${planId}`);
    assert.equal(afterReview.json.artifact.reviewStatus, 'approved');
    assert.equal(afterReview.json.comments.length, 2);
    assert.ok(afterReview.json.events.length >= 3, '应包含 registered + 两次 review 审计事件');
    assert.ok(busEvents.some((e) => e.action === 'reviewed' && e.decision === 'proceed'));

    // 3d. status-data.mjs 如实反映已接入 Artifact 数量（共 4 条：1 legacy + 3 new）
    clearStatusDataCaches();
    const archiveLayer = await readArchiveLayer({
      config,
      persona: null,
      opts: { core: { pid: process.pid, startedAt: new Date().toISOString() }, fresh: true },
    });
    const artTableRow = archiveLayer.items.find((x) => x.label === '产物表');
    assert.ok(artTableRow, '应存在产物表条目');
    assert.equal(artTableRow.value, 4, '应真实统计到 4 条已登记 Artifact');
    assert.equal(artTableRow.unit, '条');
    assert.ok(String(archiveLayer.note).includes('4 条产物'));

    // 3e. 只读闸验证
    process.env.AGENT_SOUL_READONLY = '1';
    const roWrite = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: { kind: 'plan', title: 'ro', content: 'blocked' },
    });
    assert.equal(roWrite.status, 403);
    assert.equal(roWrite.json.code, 'SOUL_READONLY');
    const roReview = await httpJson(port, 'POST', `/api/artifacts/${planId}/review`, {
      token,
      body: { decision: 'proceed' },
    });
    assert.equal(roReview.status, 403);
    assert.equal(roReview.json.code, 'SOUL_READONLY');
    const roRead = await httpJson(port, 'GET', '/api/artifacts');
    assert.equal(roRead.status, 200);
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    clearStatusDataCaches();
    await closeServer(server);
    rmDir(dir);
  }
});

test('4. soul-swarm Mission Control API: list / detail / steer(单发+群发) / kill(单人+整群审计) / SSE 实时流', async () => {
  const dir = makeTmpDir('as-v22-swarm-');
  let server = null;
  let pluginHost = null;
  let sseReq = null;
  try {
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const tools = new ToolRegistry();
    const bus = new EventBus();
    const mockLlm = { ready: () => false, protocol: 'openai', model: 'mock', baseUrl: '', endpoint: () => '', stats: () => ({ ready: false }) };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });

    pluginHost = createPluginHost({
      dataDir: dir,
      tools,
      loop,
      bus,
      config,
      services: { store },
      builtinPlugins: [
        {
          id: 'soul-swarm',
          name: 'Soul Swarm',
          version: '0.5.0',
          entryPath: path.join(REPO_ROOT, 'plugins', 'soul-swarm', 'index.mjs'),
          enabled: true,
        },
      ],
    });
    const started = await pluginHost.startAll();
    assert.ok(started.activated.includes('soul-swarm'), 'soul-swarm 插件应成功激活: ' + JSON.stringify(started));

    const manager = pluginHost.getService('swarm');
    assert.ok(manager, '应注册 swarm 共享服务');

    // 注入受控 mock dsh adapter 验证真实 steer / followup / dispose 调用（显式放行测试用 dsh 宿主）
    manager.allowedSpawnHosts.add('dsh');
    const calls = { spawn: [], steer: [], followup: [], dispose: [] };
    manager.adapters.dsh = {
      name: 'dsh',
      capabilities: { create: true, followup: true, steer: true, cancel: true, dispose: true },
      isOnline: () => true,
      async spawn(spec) {
        calls.spawn.push(spec);
        return { ok: true, host: 'dsh', sessionId: spec.sessionId, delivered: true };
      },
      async steer(spec) {
        calls.steer.push(spec);
        return { ok: true, delivered: true };
      },
      async followup(spec) {
        calls.followup.push(spec);
        return { ok: true, delivered: true };
      },
      async dispose(spec) {
        calls.dispose.push(spec);
        return { ok: true };
      },
    };

    const created = await manager.createSwarm({ title: 'Wave 1 联调编队', owner: 'lead' });
    assert.equal(created.ok, true);
    const swarmId = created.swarmId;

    const add1 = await manager.addMember(swarmId, {
      name: 'alpha',
      role: 'engineer',
      host: 'dsh',
      provider: 'openai',
      model: 'gpt-5',
      brief: '实现后端接口',
    });
    assert.equal(add1.ok, true);
    const add2 = await manager.addMember(swarmId, {
      name: 'beta',
      role: 'qa',
      host: 'dsh',
      provider: 'anthropic',
      model: 'claude-sonnet',
      brief: '编写回归测试',
    });
    assert.equal(add2.ok, true);
    // 将 beta 置为 waiting 态，用于验证 steerControl 对 waiting 成员的自动唤醒
    await manager.markMemberWaiting(swarmId, 'beta');
    await manager.post(swarmId, { agent: 'alpha', text: '已完成核心路由草稿', autoWake: false });

    server = createServer({ store, loop, tools, config, bus, llm: mockLlm, pluginHost });
    const port = await listen(server);
    const token = readToken(dir);

    // 4a. GET /api/p/soul-swarm/swarms
    const listRes = await httpJson(port, 'GET', '/api/p/soul-swarm/swarms');
    assert.equal(listRes.status, 200);
    assert.equal(listRes.json.ok, true);
    assert.equal(listRes.json.total, 1);
    const swItem = listRes.json.swarms[0];
    assert.equal(swItem.id, swarmId);
    assert.equal(swItem.workers.length, 2);
    const alphaSummary = swItem.workers.find((w) => w.name === 'alpha');
    assert.equal(alphaSummary.role, 'engineer');
    assert.equal(alphaSummary.model, 'gpt-5');
    assert.equal(alphaSummary.lastOutputSummary, '已完成核心路由草稿');
    assert.ok(Number.isFinite(alphaSummary.elapsedMs));

    // 4b. GET /api/p/soul-swarm/swarms/:id
    const detailRes = await httpJson(port, 'GET', `/api/p/soul-swarm/swarms/${swarmId}`);
    assert.equal(detailRes.status, 200);
    assert.equal(detailRes.json.ok, true);
    assert.ok(Array.isArray(detailRes.json.board) && detailRes.json.board.length >= 3);
    const alphaDetail = detailRes.json.workers.find((w) => w.name === 'alpha');
    assert.ok(Array.isArray(alphaDetail.recentLogs) && alphaDetail.recentLogs.length >= 2);

    // 不存在的 swarm 返回 404
    const missingSw = await httpJson(port, 'GET', '/api/p/soul-swarm/swarms/sw_not_exists');
    assert.equal(missingSw.status, 404);

    // 4c. 订阅 SSE 实时事件流 GET /api/p/soul-swarm/swarms/:id/stream
    const sseEvents = [];
    await new Promise((resolve, reject) => {
      let buf = '';
      let resolved = false;
      sseReq = http.request({
        hostname: '127.0.0.1',
        port,
        path: `/api/p/soul-swarm/swarms/${swarmId}/stream`,
        method: 'GET',
      }, (res) => {
        assert.equal(res.statusCode, 200);
        assert.ok(String(res.headers['content-type']).includes('text/event-stream'));
        res.setEncoding('utf8');
        res.on('data', (chunk) => {
          buf += chunk;
          const blocks = buf.split('\n\n');
          buf = blocks.pop();
          for (const block of blocks) {
            for (const line of block.split('\n')) {
              if (line.startsWith('data: ')) {
                try {
                  const ev = JSON.parse(line.slice(6));
                  sseEvents.push(ev);
                  if (!resolved && ev.kind === 'snapshot') {
                    resolved = true;
                    resolve();
                  }
                } catch {}
              }
            }
          }
        });
      });
      sseReq.on('error', (err) => { if (!resolved) reject(err); });
      sseReq.end();
    });

    assert.equal(sseEvents[0].kind, 'snapshot');
    assert.equal(sseEvents[0].workers.length, 2);

    // 4d. 写接口鉴权拦截测试
    const unauthSteer = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${swarmId}/steer`, {
      body: { target: 'alpha', text: '无 token 纠偏' },
    });
    assert.equal(unauthSteer.status, 401);

    // 单点 steer（alpha 处于 working → 调 adapter.steer）
    const steerAlpha = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${swarmId}/steer`, {
      token,
      body: { target: 'alpha', text: '请优先补全错误码' },
    });
    assert.equal(steerAlpha.status, 200);
    assert.equal(steerAlpha.json.mode, 'single');
    assert.equal(steerAlpha.json.results[0].action, 'steered');
    assert.equal(calls.steer.length, 1);

    // 群发 broadcast（alpha steer + beta 原本 waiting 自动 followup 唤醒！）
    const steerAll = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${swarmId}/steer`, {
      token,
      body: { broadcast: true, text: '全体进入收口验真阶段' },
    });
    assert.equal(steerAll.status, 200);
    assert.equal(steerAll.json.mode, 'broadcast');
    assert.equal(steerAll.json.targets.length, 2);
    const betaRes = steerAll.json.results.find((r) => r.name === 'beta');
    assert.equal(betaRes.action, 'woken');
    assert.equal(betaRes.delivered, true);
    assert.equal(calls.followup.length, 1);

    // 4e. Kill 单个 Worker（alpha）并验证审计记录
    const killOne = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${swarmId}/kill`, {
      token,
      body: { target: 'alpha', reason: '任务完成回收' },
    });
    assert.equal(killOne.status, 200);
    assert.equal(killOne.json.scope, 'worker');
    assert.deepEqual(killOne.json.killed, ['alpha']);
    assert.ok(killOne.json.auditEntry && killOne.json.auditEntry.meta.event === 'audit_kill');

    // Kill 整个 Swarm（回收剩余 beta + 标记 terminated + 写审计记录）
    const killAll = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${swarmId}/kill`, {
      token,
      body: { scope: 'swarm', reason: '编队整体收官' },
    });
    assert.equal(killAll.status, 200);
    assert.equal(killAll.json.scope, 'swarm');
    assert.equal(killAll.json.swarmStatus, 'terminated');
    assert.deepEqual(killAll.json.killed, ['beta']);
    assert.ok(killAll.json.auditEntry && killAll.json.auditEntry.meta.scope === 'swarm');

    // 等待 SSE 事件刷新
    await new Promise((r) => setTimeout(r, 60));
    assert.ok(sseEvents.some((e) => e.kind === 'board_post' && String(e.entry?.text || '').includes('全体进入收口验真阶段')), 'SSE 应收到新帖子');
    assert.ok(sseEvents.some((e) => e.kind === 'steer'), 'SSE 应收到 steer 状态事件');
    assert.ok(sseEvents.some((e) => e.kind === 'worker_status' && e.status === 'killed'), 'SSE 应收到 Worker 终止事件');
    assert.ok(sseEvents.some((e) => e.kind === 'swarm_status' && e.status === 'terminated'), 'SSE 应收到 Swarm 终止事件');
  } finally {
    if (sseReq) try { sseReq.destroy(); } catch {}
    if (pluginHost) try { await pluginHost.disposeAll(); } catch {}
    await closeServer(server);
    rmDir(dir);
  }
});

test('5. 清理过时僵尸配置 organs.huanqi.enabled & 新增安全 POST /api/system/restart-core', async () => {
  const dir = makeTmpDir('as-v22-ops-');
  let server = null;
  try {
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const tools = new ToolRegistry();
    const bus = new EventBus();
    const mockLlm = { ready: () => false, protocol: 'openai', model: 'mock', baseUrl: '', endpoint: () => '', stats: () => ({ ready: false }) };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });

    let restartCalled = null;
    server = createServer({
      store,
      loop,
      tools,
      config,
      bus,
      llm: mockLlm,
      onRestartCore: (info) => { restartCalled = info; },
    });
    const port = await listen(server);
    const token = readToken(dir);

    // 5a. GET /api/config 中 organs.huanqi.enabled 热生效。唯一兼容标记不提供后端切换。
    const cfgRes = await httpJson(port, 'GET', '/api/config');
    assert.equal(cfgRes.status, 200);
    const organsGroup = cfgRes.json.groups.find((g) => g.id === 'organs');
    assert.ok(organsGroup);
    const hqField = organsGroup.fields.find((f) => f.key === 'organs.huanqi.enabled');
    assert.ok(hqField && hqField.wired === true, 'v2.5 organs.huanqi.enabled 应已真实接线且 wired === true');
    // v4.6.2 retains exactly one non-switch compatibility marker. Assert
    // the complete set, so a new unwired setting cannot hide in the total.
    const legacy = cfgRes.json.groups.flatMap(g=>g.fields).filter(f=>f.wired===false);
    assert.deepEqual(legacy.map(f=>f.key),['ledger.backend']);
    assert.equal(cfgRes.json.stats.unwired,legacy.length);
    assert.equal(legacy[0].hotReload,false);
    assert.match(legacy[0].note,/不可切回 JSONL 写入/);

    // 5b. POST /api/system/restart-core 安全校验与优雅重启触发
    const unauth = await httpJson(port, 'POST', '/api/system/restart-core', { body: { reason: 'test' } });
    assert.equal(unauth.status, 401);

    const badMethod = await httpJson(port, 'GET', '/api/system/restart-core', { token });
    assert.equal(badMethod.status, 405);

    const okRestart = await httpJson(port, 'POST', '/api/system/restart-core', {
      token,
      body: { reason: 'settings-apply-restart' },
    });
    assert.equal(okRestart.status, 202);
    assert.equal(okRestart.json.ok, true);
    assert.equal(okRestart.json.accepted, true);
    assert.equal(okRestart.json.exitCode, RESTART_EXIT_CODE);
    assert.equal(okRestart.json.exitCode, 75);

    await new Promise((r) => setTimeout(r, 120));
    assert.ok(restartCalled, '应触发 onRestartCore 优雅落盘重启回调');
    assert.equal(restartCalled.reason, 'settings-apply-restart');
    assert.equal(restartCalled.exitCode, 75);
  } finally {
    await closeServer(server);
    rmDir(dir);
  }
});

test('6. 边界与安全加固：LRU 200 条上限淘汰 / reject 决策 / Swarm 非回环 403 与只读闸 / context_compacted 规整', async () => {
  const dir = makeTmpDir('as-v22-edge-');
  let server = null;
  let pluginHost = null;
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  try {
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 'sess_edge_1' }).id;
    const tools = new ToolRegistry();
    const bus = new EventBus();
    const mockLlm = { ready: () => true, protocol: 'openai', model: 'mock', baseUrl: '', endpoint: () => '', stats: () => ({ ready: true }) };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });

    // 6a. 验证工具输出 LRU 严格保留最近 200 条
    for (let i = 1; i <= 215; i++) {
      loop.recordToolOutput({
        sessionId: sid,
        callId: 'c_' + i,
        name: 'read_file',
        args: { idx: i },
        ok: true,
        content: 'payload-' + i,
        durationMs: i,
      });
    }
    assert.equal(loop.__toolOutputs.size, 200, 'LRU 应严格上限 200 条');
    assert.equal(loop.getToolOutput(sid, 'c_1'), null, '最早条 c_1 应被淘汰');
    assert.equal(loop.getToolOutput(sid, 'c_15'), null, '第 15 条 c_15 应被淘汰');
    assert.equal(loop.getToolOutput(sid, 'c_16').content, 'payload-16');
    assert.equal(loop.getToolOutput(sid, 'c_215').content, 'payload-215');

    // 6b. Artifact reject 决策 + Swarm 只读闸与非回环 403
    pluginHost = createPluginHost({
      dataDir: dir,
      tools,
      loop,
      bus,
      config,
      services: { store },
      builtinPlugins: [
        {
          id: 'soul-swarm',
          name: 'Soul Swarm',
          version: '0.5.0',
          entryPath: path.join(REPO_ROOT, 'plugins', 'soul-swarm', 'index.mjs'),
          enabled: true,
        },
      ],
    });
    await pluginHost.startAll();
    const manager = pluginHost.getService('swarm');
    const sw = await manager.createSwarm({ title: '安全边界测试队' });

    // 模拟非回环远程地址命中 soul-swarm 路由，必须 403
    let fakeStatus = 0;
    let fakeBody = '';
    const fakeRes = {
      writableEnded: false,
      headersSent: false,
      writeHead(code) { fakeStatus = code; this.headersSent = true; },
      end(data) { fakeBody = String(data || ''); this.writableEnded = true; },
    };
    await pluginHost.dispatchRoute(
      { method: 'GET', url: '/api/p/soul-swarm/swarms', socket: { remoteAddress: '192.168.1.99' } },
      fakeRes,
      '/api/p/soul-swarm/swarms',
    );
    assert.equal(fakeStatus, 403, '非本机回环访问 soul-swarm 必须 403');
    assert.equal(JSON.parse(fakeBody).code, 'LOOPBACK_ONLY');

    server = createServer({ store, loop, tools, config, bus, llm: mockLlm, pluginHost });
    const port = await listen(server);
    const token = readToken(dir);

    // 注册一份 Artifact 并测试 reject 决策
    const created = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: { sessionId: sid, kind: 'code', title: '待审代码', content: 'export const x = 1;\n' },
    });
    assert.equal(created.status, 201);
    const rej = await httpJson(port, 'POST', `/api/artifacts/${created.json.artifact.artifactId}/review`, {
      token,
      body: { decision: 'reject', comments: [{ line: 1, text: '变量名语义不明' }] },
    });
    assert.equal(rej.status, 200);
    assert.equal(rej.json.reviewStatus, 'changes_requested');
    assert.equal(rej.json.decision, 'reject');

    // AGENT_SOUL_READONLY=1 时拦截 Swarm 写控制接口
    process.env.AGENT_SOUL_READONLY = '1';
    const roSteer = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${sw.swarmId}/steer`, {
      token,
      body: { broadcast: true, text: '只读拦截测试' },
    });
    assert.equal(roSteer.status, 403);
    assert.equal(roSteer.json.code, 'SOUL_READONLY');
    const roKill = await httpJson(port, 'POST', `/api/p/soul-swarm/swarms/${sw.swarmId}/kill`, {
      token,
      body: { scope: 'swarm' },
    });
    assert.equal(roKill.status, 403);
    assert.equal(roKill.json.code, 'SOUL_READONLY');
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    if (pluginHost) try { await pluginHost.disposeAll(); } catch {}
    await closeServer(server);
    rmDir(dir);
  }
});

test('7. QA 守门对抗性回归：H1 非回环 403 / H2 简历+config+symlink+越权sourceId / M3 分块哈希 / M4 复合敏感键+JWT脱敏 / L4 驱动器相对路径', async () => {
  const dir = makeTmpDir('as-v22-qa-art-');
  const outsideDir = makeTmpDir('as-v22-qa-out-');
  let server = null;
  try {
    const config = makeConfig(dir);
    const store = new SessionStore(dir);
    const tools = new ToolRegistry();
    const bus = new EventBus();
    const mockLlm = { ready: () => false, protocol: 'openai', model: 'mock', baseUrl: '', endpoint: () => '', stats: () => ({ ready: false }) };
    const loop = new AgentLoop({ store, llm: mockLlm, tools, config });

    // H1：非回环 GET /api/artifacts 与 GET /api/artifacts/:id 必须返回 403 LOOPBACK_ONLY
    for (const urlPath of ['/api/artifacts', '/api/artifacts/art_deadbeef']) {
      let status = null;
      let body = '';
      const fakeRes = {
        headersSent: false,
        writableEnded: false,
        writeHead(c) { status = c; this.headersSent = true; },
        end(d) { body = String(d || ''); this.writableEnded = true; },
      };
      const handled = await handleArtifactsHttp(
        { method: 'GET', url: urlPath, socket: { remoteAddress: '192.168.1.55' } },
        fakeRes,
        new URL('http://127.0.0.1' + urlPath),
        { config, store },
      );
      assert.equal(handled, true);
      assert.equal(status, 403, `${urlPath} 非回环应返回 403`);
      assert.equal(JSON.parse(body).code, 'LOOPBACK_ONLY');
    }

    // H2：isDeniedArtifactPath 拦截个人简历、config.json、config.*.json、chat-devices.json、shutdown.log 与 .env
    for (const badPath of [
      path.join(dir, '个人简历.md'),
      path.join(dir, 'docs', 'my_resume_2026.pdf'),
      path.join(dir, 'curriculum_vitae.docx'),
      path.join(dir, 'config.json'),
      path.join(dir, 'config.prod.json'),
      path.join(dir, 'chat-devices.json'),
      path.join(dir, 'shutdown.log'),
      path.join(dir, '.env'),
    ]) {
      assert.equal(isDeniedArtifactPath(badPath), true, '应拒绝敏感产物路径: ' + badPath);
    }

    // 启动本地 HTTP 服务做端到端对抗校验
    server = createServer({ store, loop, tools, config, bus, llm: mockLlm });
    const port = await listen(server);
    const token = readToken(dir);

    // 真实在工作区内写入简历、config.json、.env 文件，尝试 POST /api/artifacts 必须全返 403 SENSITIVE_FILE_DENIED
    const resumeFile = path.join(dir, '候选人简历.md');
    const cfgFile = path.join(dir, 'config.json');
    const envFile = path.join(dir, '.env');
    fs.writeFileSync(resumeFile, '# 敏感个人隐私信息', 'utf8');
    fs.writeFileSync(cfgFile, '{"apiKey":"placeholder"}', 'utf8');
    fs.writeFileSync(envFile, 'SECRET_KEY=placeholder', 'utf8');

    for (const f of [resumeFile, cfgFile, envFile]) {
      const r = await httpJson(port, 'POST', '/api/artifacts', {
        token,
        body: { kind: 'report', path: f },
      });
      assert.equal(r.status, 403, '应拒绝敏感文件: ' + f);
      assert.equal(r.json.code, 'SENSITIVE_FILE_DENIED');
    }

    // 同根 symlink 绕过对抗（在允许目录内创建指向 .env / 简历 / config.json 的符号链接，若 OS 允许则验证 POST 拒收）
    const linkTargetPairs = [
      [path.join(dir, 'innocent-env-link.txt'), envFile],
      [path.join(dir, 'innocent-resume-link.md'), resumeFile],
      [path.join(dir, 'innocent-cfg-link.txt'), cfgFile],
    ];
    let symlinkSupported = false;
    for (const [linkPath, targetPath] of linkTargetPairs) {
      try {
        fs.symlinkSync(targetPath, linkPath, 'file');
        symlinkSupported = true;
      } catch {
        // Windows 非管理员且未开开发者模式时可能 EPERM，跳过文件 symlink 改走下方 DB+目录对抗
        break;
      }
      const rLink = await httpJson(port, 'POST', '/api/artifacts', {
        token,
        body: { kind: 'report', path: linkPath },
      });
      assert.equal(rLink.status, 403, '指向敏感文件的同根 symlink 必须 403');
      assert.equal(rLink.json.code, 'SENSITIVE_FILE_DENIED');
    }

    // H2 GET 复检（TOCTOU 防护）：先往 DB 登记一个处于根内的简历文件（绕过 HTTP 直接写 DB 模拟旧库/TOCTOU），
    // 再通过 GET /api/artifacts/:id 读取，必须在 readArtifactContentFromDisk 前复检返回 403 SENSITIVE_FILE_DENIED！
    const metaPath = path.join(dir, 'meta.sqlite');
    const meta = openMetaStore({ path: metaPath, mode: 'readwrite', migrateOnOpen: true });
    let dbResumeArtId = null;
    try {
      const now = new Date().toISOString();
      meta.db.prepare(
        "INSERT OR IGNORE INTO sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at, meta_json) VALUES (?, 'v4-mirror', ?, 'mirror', ?, 'dir', ?, ?, '{}')"
      ).run('v4-workspace', 'v4ws', dir, now, now);
      const regResume = registerArtifact(meta.db, {
        sourceId: 'v4-workspace',
        path: resumeFile,
        kind: 'report',
        title: 'legacy-resume',
      });
      dbResumeArtId = regResume.artifact.artifactId;

      // 同时登记一个指向 outsideDir 的越权 sourceId
      fs.writeFileSync(path.join(outsideDir, 'outside.txt'), 'secret-outside', 'utf8');
      meta.db.prepare(
        "INSERT OR REPLACE INTO sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at, meta_json) VALUES (?, 'v4-mirror', ?, 'mirror', ?, 'dir', ?, ?, '{}')"
      ).run('evil-outside-source', 'evil', outsideDir, now, now);
    } finally {
      meta.close();
    }

    const rGetResume = await httpJson(port, 'GET', `/api/artifacts/${dbResumeArtId}`);
    assert.equal(rGetResume.status, 403, 'GET /api/artifacts/:id 对已入库敏感/简历路径必须 403');
    assert.equal(rGetResume.json.code, 'SENSITIVE_FILE_DENIED');

    // H2 越权 sourceId 对抗：POST /api/artifacts 携带根目录在允许范围外的 sourceId 必须返 403 PATH_OUTSIDE_ALLOWED_ROOTS
    const rEvilSrc = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: { sourceId: 'evil-outside-source', path: 'outside.txt', kind: 'report' },
    });
    assert.equal(rEvilSrc.status, 403, '越权 sourceId 必须返 403');
    assert.equal(rEvilSrc.json.code, 'PATH_OUTSIDE_ALLOWED_ROOTS');

    // M3 流式 64KB 分块 SHA256 校验：写一份 220KB（>3 个 64KB 分块）的合法产物并核对 sha256 精确一致
    const bigPayload = Buffer.alloc(220 * 1024, 'A');
    bigPayload.write('CHUNK_BOUNDARY_CHECK', 65530);
    bigPayload.write('END_MARKER', bigPayload.length - 16);
    const expectedSha = crypto.createHash('sha256').update(bigPayload).digest('hex');
    const bigFile = path.join(dir, 'chunked-report.txt');
    fs.writeFileSync(bigFile, bigPayload);
    const rBig = await httpJson(port, 'POST', '/api/artifacts', {
      token,
      body: { kind: 'report', path: bigFile, title: 'big-chunked' },
    });
    assert.equal(rBig.status, 201);
    assert.equal(rBig.json.artifact.bytes, bigPayload.length);
    assert.equal(rBig.json.artifact.sha256, expectedSha, '分块流式 SHA256 必须与整块计算逐字节一致');

    // M4 复合敏感键 + JWT / kv / Header 脱敏验证
    const createdSess = store.create({ title: 'qa-m4-redact' });
    const sid = createdSess.id;
    const fakeJwt = ['eyJ', 'hbGciOiJIUzI1NiJ9', '.eyJ', 'zdWIiOiJ0ZXN0In0', '.sig_mocktestplaceholder123'].join('');
    const callId = 'call_qa_m4_1';
    loop.recordToolOutput({
      sessionId: sid,
      callId,
      name: 'mock_http',
      args: {
        url: 'https://example.invalid',
        github_token: 'mock-gh-val-123456',
        dbPassword: 'mock-db-pass-123456',
        clientSecret: 'mock-client-sec-123456',
        oauthCredential: 'mock-cred-123456',
        nested: { nestedAuthToken: 'mock-nested-123456', safeField: 'keep-me' },
      },
      ok: true,
      content: [
        'normal log line',
        'token=mock_kv_token_value_999',
        'api_key="mock_kv_apikey_888"',
        'password: mock_kv_pwd_777',
        'Cookie: session=mock_cookie_val_666',
        'X-Soul-Token: mock_soul_hdr_555',
        'jwt=' + fakeJwt,
      ].join('\n'),
      durationMs: 12,
    });
    const rToolOut = await httpJson(port, 'GET', `/api/sessions/${sid}/tool-outputs/${callId}`);
    assert.equal(rToolOut.status, 200);
    assert.equal(rToolOut.json.args.github_token, '<REDACTED>');
    assert.equal(rToolOut.json.args.dbPassword, '<REDACTED>');
    assert.equal(rToolOut.json.args.clientSecret, '<REDACTED>');
    assert.equal(rToolOut.json.args.oauthCredential, '<REDACTED>');
    assert.equal(rToolOut.json.args.nested.nestedAuthToken, '<REDACTED>');
    assert.equal(rToolOut.json.args.nested.safeField, 'keep-me');
    const outTxt = String(rToolOut.json.output || '');
    for (const secretFrag of ['mock_kv_token_value_999', 'mock_kv_apikey_888', 'mock_kv_pwd_777', 'mock_cookie_val_666', 'mock_soul_hdr_555', fakeJwt]) {
      assert.equal(outTxt.includes(secretFrag), false, '输出文本不应包含未脱敏凭据: ' + secretFrag);
    }
    assert.ok(outTxt.includes('<JWT_REDACTED>') || outTxt.includes('<REDACTED>'));
    assert.ok(redactArtifactText('Authorization: Basic dXNlcjpwYXNz').includes('<REDACTED>'));

    // L4 locator.mjs 驱动器相对路径拒绝 & Windows 盘符大小写规范化
    assert.equal(relToSource('D:/work', 'C:evil.txt'), null, '驱动器相对路径 C:evil.txt 必须拒绝');
    assert.equal(relToSource('C:/Work', 'c:\\Work\\sub\\file.md'), 'sub/file.md', 'Windows 盘符大小写差异应正常归一');
    assert.equal(relToSource('C:/Work', 'D:/Other/file.md'), null, '不同盘符绝对路径应拒绝');
    void symlinkSupported;
  } finally {
    await closeServer(server);
    rmDir(dir);
    rmDir(outsideDir);
  }
});
