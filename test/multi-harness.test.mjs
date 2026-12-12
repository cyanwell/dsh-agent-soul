import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  HARNESS_IDS,
  HARNESS_REGISTRY,
  listHarnesses,
  getHarness,
  parseClaudeCodeJsonl,
  parseCodexJsonl,
  parseZCodeJsonl,
  getHarnessesOverview,
} from '../src/adapters/harnesses.mjs';
import { ControlHub } from '../src/control/hub.mjs';
import {
  resolveTranscriptSource,
  resolveTranscriptPath,
  toAgyFrames,
  summarizeToolTrace,
} from '../src/migrate/antigravity.mjs';
import { ensureGraphSchema, inspectGraphHealth, recordCalls } from '../src/db/echo-graph.mjs';
import { openDatabase } from '../src/db/engine.mjs';

function makeFakeConn(transport = 'ws') {
  const sent = [];
  const conn = {
    open: true,
    transport,
    onmessage: null,
    onclose: null,
    send(msg) { sent.push(msg); return true; },
    close() { conn.open = false; if (conn.onclose) conn.onclose(); },
    receive(obj) { if (conn.onmessage) conn.onmessage(JSON.stringify(obj)); },
    sent,
  };
  return conn;
}

test('five-harness registry covers DSH / Antigravity / Claude Code / Codex / ZCode with capability matrices', () => {
  assert.deepEqual([...HARNESS_IDS], ['dsh', 'antigravity', 'claude-code', 'codex', 'zcode']);
  assert.equal(listHarnesses().length, 5);
  assert.equal(getHarness('claude').id, 'claude-code');
  assert.equal(getHarness('agy').id, 'antigravity');

  for (const h of listHarnesses()) {
    assert.equal(typeof h.detectInstalled, 'function');
    assert.equal(typeof h.readSessions, 'function');
    assert.equal(typeof h.generateMcpConfig, 'function');
    for (const key of ['mcp', 'sessionSync', 'controlChannel', 'activeWake', 'contextSurgery', 'hostStatus']) {
      assert.equal(typeof h.capabilities[key], 'boolean', `${h.id}.capabilities.${key} must be boolean`);
    }
    assert.equal(h.capabilities.mcp, true);
    assert.equal(h.capabilities.sessionSync, true);
  }
  assert.equal(HARNESS_REGISTRY.dsh.capabilities.activeWake, true);
  assert.equal(HARNESS_REGISTRY.antigravity.capabilities.activeWake, false);
  assert.equal(HARNESS_REGISTRY.antigravity.capabilities.contextSurgery, false);
});

test('detectInstalled detects all 5 harnesses in an isolated fake home without leaking raw home path in overview', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-harnesses-'));
  try {
    const fakeHome = path.join(tmp, 'fake-home');
    const wsDir = path.join(tmp, 'workspace');
    fs.mkdirSync(path.join(fakeHome, '.dsh', 'sessions'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.gemini', 'antigravity', 'brain'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.claude', 'projects'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.codex', 'sessions'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.zcode', 'sessions'), { recursive: true });
    fs.mkdirSync(wsDir, { recursive: true });

    const cleanEnv = {};
    for (const h of listHarnesses()) {
      const det = h.detectInstalled({ homeDir: fakeHome, env: cleanEnv, workspaceDir: wsDir });
      assert.equal(det.installed, true, `${h.id} should be detected in fakeHome`);
      assert.ok(det.redactedPaths.every((p) => p.includes('~')), `${h.id} redactedPaths must replace home with ~`);
    }

    // 空目录下都不应误判为已安装
    const emptyHome = path.join(tmp, 'empty-home');
    fs.mkdirSync(emptyHome, { recursive: true });
    for (const h of listHarnesses()) {
      const det = h.detectInstalled({ homeDir: emptyHome, env: cleanEnv, workspaceDir: wsDir });
      assert.equal(det.installed, false, `${h.id} should not be detected in empty home`);
    }

    // getHarnessesOverview 输出脱敏且含 MCP 配置
    const hub = new ControlHub();
    const agyConn = makeFakeConn('ws');
    hub.attach(agyConn);
    agyConn.receive({
      type: 'hello',
      host: 'antigravity',
      caps: ['agy-sessions'],
      capabilities: { hostStatus: true, eventsSubscribe: false, followup: false },
    });

    const overview = getHarnessesOverview({
      controlHub: hub,
      port: 7310,
      homeDir: fakeHome,
      env: cleanEnv,
      workspaceDir: wsDir,
    });
    assert.equal(overview.ok, true);
    assert.equal(overview.total, 5);
    assert.equal(overview.installedCount, 5);
    assert.equal(overview.connectedCount, 1);
    const agy = overview.harnesses.find((x) => x.id === 'antigravity');
    assert.equal(agy.connected, true);
    assert.equal(agy.capabilities.eventsSubscribe, false);
    assert.equal(agy.capabilities.followup, false);
    assert.equal(JSON.stringify(overview).includes(fakeHome), false, 'overview 不得泄漏真实 home 路径');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('read-only JSONL parsers & session scanners for Claude Code, Codex, and ZCode', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-sessions-'));
  try {
    const fakeHome = path.join(tmp, 'home');
    // 1. Claude Code fixture
    const claudeFile = path.join(fakeHome, '.claude', 'projects', 'demo-proj', 'sess-cc-1.jsonl');
    fs.mkdirSync(path.dirname(claudeFile), { recursive: true });
    const hugeToolOut = 'X'.repeat(5000);
    const claudeLines = [
      JSON.stringify({ type: 'user', sessionId: 'cc-001', cwd: '/proj/demo', timestamp: '2026-12-01T10:00:00Z', message: { role: 'user', content: '帮我修一个 SQLite 锁问题' } }),
      '{bad json line}',
      JSON.stringify({ type: 'assistant', sessionId: 'cc-001', timestamp: '2026-12-01T10:00:05Z', message: { role: 'assistant', model: 'claude-sonnet-4-5', content: [{ type: 'text', text: '我来检查 meta-lock.mjs。' }, { type: 'tool_use', name: 'read_file' }] } }),
      JSON.stringify({ type: 'user', sessionId: 'cc-001', timestamp: '2026-12-01T10:00:06Z', message: { role: 'user', content: [{ type: 'tool_result', content: hugeToolOut }] } }),
    ].join('\n');
    fs.writeFileSync(claudeFile, claudeLines + '\n', 'utf8');

    const ccParsed = parseClaudeCodeJsonl(claudeLines);
    assert.equal(ccParsed.sessionId, 'cc-001');
    assert.equal(ccParsed.badLines, 1);
    assert.equal(ccParsed.totalFrames, 3);
    assert.equal(ccParsed.frames[0].meta.host, 'claude-code');
    assert.match(ccParsed.frames[1].text, /\[tool_use\] read_file/);
    assert.ok(ccParsed.frames[2].text.length < 1500, '超大 tool_result 应被截断摘要');

    const ccScan = HARNESS_REGISTRY['claude-code'].readSessions({ homeDir: fakeHome, env: {}, includeFrames: true });
    assert.equal(ccScan.sessions.length, 1);
    assert.equal(ccScan.sessions[0].id, 'claude-cc-001');
    assert.equal(ccScan.sessions[0].frames.length, 3);

    // 2. Codex fixture
    const codexFile = path.join(fakeHome, '.codex', 'sessions', '2026', '12', '02', 'rollout-codex-1.jsonl');
    fs.mkdirSync(path.dirname(codexFile), { recursive: true });
    const codexLines = [
      JSON.stringify({ type: 'session_meta', timestamp: '2026-12-02T01:00:00Z', payload: { id: 'cdx-99', cwd: '/repo/demo' } }),
      JSON.stringify({ type: 'response_item', timestamp: '2026-12-02T01:00:02Z', payload: { type: 'message', role: 'user', content: [{ type: 'input_text', text: '列出所有测试' }] } }),
      JSON.stringify({ type: 'response_item', timestamp: '2026-12-02T01:00:04Z', payload: { type: 'function_call', name: 'shell', arguments: '{"cmd":"npm test"}', call_id: 'call_1' } }),
      JSON.stringify({ type: 'response_item', timestamp: '2026-12-02T01:00:06Z', payload: { type: 'function_call_output', call_id: 'call_1', output: 'PASS ' + 'Z'.repeat(3000) } }),
      JSON.stringify({ type: 'event_msg', timestamp: '2026-12-02T01:00:08Z', payload: { type: 'agent_message', message: '所有测试均已通过。' } }),
    ].join('\n');
    fs.writeFileSync(codexFile, codexLines + '\n', 'utf8');

    const cdxParsed = parseCodexJsonl(codexLines);
    assert.equal(cdxParsed.sessionId, 'cdx-99');
    assert.equal(cdxParsed.totalFrames, 4);
    assert.equal(cdxParsed.frames[0].type, 'user');
    assert.equal(cdxParsed.frames[0].meta.host, 'codex');
    assert.match(cdxParsed.frames[2].text, /tool trace truncated/);
    assert.equal(cdxParsed.frames[3].type, 'assistant');

    const cdxScan = HARNESS_REGISTRY.codex.readSessions({ homeDir: fakeHome, env: {}, includeFrames: true });
    assert.equal(cdxScan.sessions.length, 1);
    assert.equal(cdxScan.sessions[0].id, 'codex-cdx-99');
    assert.equal(cdxScan.sessions[0].frames.length, 4);

    // 3. ZCode fixture
    const zcodeFile = path.join(fakeHome, '.zcode', 'sessions', 'zc-007.jsonl');
    fs.mkdirSync(path.dirname(zcodeFile), { recursive: true });
    const zcodeLines = [
      JSON.stringify({ type: 'session', sessionId: 'zc-007', title: 'ZCode 重构', cwd: '/ws/zcode' }),
      JSON.stringify({ role: 'user', content: '生成 MCP 配置', timestamp: '2026-12-02T02:00:00Z' }),
      JSON.stringify({ role: 'assistant', content: '已生成标准 JSON 片段。', timestamp: '2026-12-02T02:00:03Z' }),
    ].join('\n');
    fs.writeFileSync(zcodeFile, zcodeLines + '\n', 'utf8');

    const zcParsed = parseZCodeJsonl(zcodeLines);
    assert.equal(zcParsed.sessionId, 'zc-007');
    assert.equal(zcParsed.title, 'ZCode 重构');
    assert.equal(zcParsed.totalFrames, 2);
    assert.equal(zcParsed.frames[0].meta.host, 'zcode');

    const zcScan = HARNESS_REGISTRY.zcode.readSessions({ homeDir: fakeHome, env: {}, includeFrames: true });
    assert.equal(zcScan.sessions.length, 1);
    assert.equal(zcScan.sessions[0].id, 'zcode-zc-007');
    assert.equal(zcScan.sessions[0].frames.length, 2);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('generateMcpConfig outputs valid ready-to-paste snippets for all 5 harnesses', () => {
  const opts = { baseUrl: 'http://127.0.0.1:7310', mcpPath: '/mcp', dataDir: 'data' };

  const dsh = HARNESS_REGISTRY.dsh.generateMcpConfig(opts);
  assert.equal(dsh.format, 'json');
  assert.ok(JSON.parse(dsh.snippet)['agent-soul']);

  const agy = HARNESS_REGISTRY.antigravity.generateMcpConfig(opts);
  assert.equal(agy.format, 'json');
  assert.equal(JSON.parse(agy.snippet).mcpServers['agent-soul'].serverUrl, 'http://127.0.0.1:7310/mcp');

  const cc = HARNESS_REGISTRY['claude-code'].generateMcpConfig(opts);
  assert.equal(cc.format, 'json');
  assert.equal(JSON.parse(cc.snippet).mcpServers['agent-soul'].url, 'http://127.0.0.1:7310/mcp');
  assert.match(cc.cliCommand, /claude mcp add --transport http agent-soul http:\/\/127\.0\.0\.1:7310\/mcp/);

  const cdx = HARNESS_REGISTRY.codex.generateMcpConfig(opts);
  assert.equal(cdx.format, 'toml');
  assert.match(cdx.snippet, /\[mcp_servers\.agent_soul\]/);
  assert.match(cdx.snippet, /url = "http:\/\/127\.0\.0\.1:7310\/mcp"/);

  const zc = HARNESS_REGISTRY.zcode.generateMcpConfig(opts);
  assert.equal(zc.format, 'json');
  assert.equal(JSON.parse(zc.snippet).mcpServers['agent-soul'].url, 'http://127.0.0.1:7310/mcp');
});

test('Antigravity truth-source policy: prefers transcript_full.jsonl, refuses compact transcript.jsonl by default, truncates huge traces', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-agy-src-'));
  try {
    const logsDir = path.join(tmp, 'brain', 'cid-1', '.system_generated', 'logs');
    fs.mkdirSync(logsDir, { recursive: true });
    // 只有截断版 transcript.jsonl 时，默认不返回它作为权威真源
    fs.writeFileSync(path.join(logsDir, 'transcript.jsonl'), '{}\n', 'utf8');
    const s1 = resolveTranscriptSource('cid-1', tmp);
    assert.equal(s1.path, null);
    assert.equal(s1.authoritative, false);
    assert.equal(s1.truncatedOnly, true);
    assert.equal(resolveTranscriptPath('cid-1', tmp), null);
    // 显式 allowCompact 才放行
    assert.ok(resolveTranscriptPath('cid-1', tmp, null, { allowCompact: true }).endsWith('transcript.jsonl'));

    // 有 transcript_full.jsonl 时严格优先它
    const fullPath = path.join(logsDir, 'transcript_full.jsonl');
    fs.writeFileSync(fullPath, '{}\n', 'utf8');
    const s2 = resolveTranscriptSource('cid-1', tmp);
    assert.equal(s2.path, fullPath);
    assert.equal(s2.authoritative, true);
    assert.equal(s2.kind, 'transcript_full');

    // toAgyFrames 写入 host:'antigravity' 并截断超大 tool trace
    const huge = 'LOG_LINE\n'.repeat(600);
    const { frames } = toAgyFrames([
      { step_index: 1, type: 'USER_INPUT', content: '<USER_REQUEST>测试真源</USER_REQUEST>' },
      { step_index: 2, type: 'GENERIC', content: huge },
    ]);
    assert.equal(frames.length, 2);
    assert.equal(frames[0].meta.host, 'antigravity');
    assert.equal(frames[1].meta.host, 'antigravity');
    assert.equal(frames[1].meta.truncated, true);
    assert.match(frames[1].text, /tool trace truncated/);
    assert.ok(summarizeToolTrace(huge, 800).length < 1000);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('ControlHub capability matrix: calling unsupported capability returns structured unsupported and never increments failures', async () => {
  const hub = new ControlHub();
  const conn = makeFakeConn('ws');
  const hostId = hub.attach(conn);
  conn.receive({
    type: 'hello',
    host: 'antigravity',
    caps: ['agy-sessions', 'agy-session'],
    capabilities: {
      mcp: true,
      sessionSync: true,
      hostStatus: true,
      eventsSubscribe: false,
      'events/subscribe': false,
      followup: false,
      activeWake: false,
      contextSurgery: false,
    },
  });

  // 连续调用不支持的能力 20 次：全部返回 { ok:false, unsupported:true, reason:'capability_unsupported' } 且 failures=0, calls=0
  for (let i = 0; i < 20; i++) {
    const r1 = await hub.exec(hostId, 'events', 'subscribe', { topic: 'session/event' });
    assert.equal(r1.ok, false);
    assert.equal(r1.unsupported, true);
    assert.equal(r1.reason, 'capability_unsupported');

    const r2 = await hub.exec(hostId, 'followup', 'send', { text: 'ping' });
    assert.equal(r2.ok, false);
    assert.equal(r2.unsupported, true);
    assert.equal(r2.reason, 'capability_unsupported');

    const r3 = await hub.exec(hostId, 'pruner', 'targeted-cleanup', {});
    assert.equal(r3.ok, false);
    assert.equal(r3.unsupported, true);
    assert.equal(r3.reason, 'capability_unsupported');
  }

  // 一次都没有向宿主发 exec 帧，failures 与 calls 均为 0
  const execSent = conn.sent.filter((m) => m.type === 'exec');
  assert.equal(execSent.length, 0);
  const snap = hub.snapshot()[0];
  assert.equal(snap.calls, 0);
  assert.equal(snap.failures, 0);
  assert.equal(snap.lastError, null);
  assert.equal(hub.supports(hostId, 'events', 'subscribe'), false);
  assert.equal(hub.supports(hostId, 'agy-sessions'), true);

  // 动态回传 unsupported:true 的结果帧同样不计入 failures
  const p = hub.exec(hostId, 'agy-session', 'unsupported-action', {});
  const sentExec = conn.sent.find((m) => m.type === 'exec');
  assert.ok(sentExec);
  conn.receive({ type: 'result', id: sentExec.id, ok: false, unsupported: true, reason: 'capability_unsupported', error: 'nope' });
  const dynRes = await p;
  assert.equal(dynRes.ok, false);
  assert.equal(dynRes.unsupported, true);
  assert.equal(hub.snapshot()[0].failures, 0, '动态 unsupported 回执也不得计入 failures');
});

test('echo-graph: inspectGraphHealth verifies gn table & non-empty nodes, and recordCalls updates gn(sid)', () => {
  const db = openDatabase(':memory:');
  try {
    // 建表前：不可用
    assert.deepEqual(inspectGraphHealth(db), { schemaReady: false, hasNodes: false, ready: false, nodes: 0 });
    // 建表后但空表：schemaReady=true, ready=false
    ensureGraphSchema(db);
    assert.deepEqual(inspectGraphHealth(db), { schemaReady: true, hasNodes: false, ready: false, nodes: 0 });
    // 插入节点后：ready=true，且 recordCalls 真实递增 gn.calls
    db.prepare("INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES ('src-1', 'w:1', 'word', 's1', 1, 1000, 0)").run();
    assert.deepEqual(inspectGraphHealth(db), { schemaReady: true, hasNodes: true, ready: true, nodes: 1 });
    assert.equal(recordCalls(db, 'src-1', ['w:1'], { verifiedHumanAction: true }), 1);
    const row = db.prepare("SELECT calls FROM gn WHERE sid = 'src-1' AND node_id = 'w:1'").get();
    assert.equal(Number(row.calls), 1);
  } finally {
    db.close();
  }
});
