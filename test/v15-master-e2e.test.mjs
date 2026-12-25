import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const s = http.createServer();
    s.listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
    s.on('error', reject);
  });
}

function req(port, method, reqPath, body = null, token = null) {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {};
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    if (token) headers['X-Soul-Token'] = token;
    const r = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers,
      timeout: 10000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, text, json });
      });
    });
    r.on('error', reject);
    r.on('timeout', () => { try { r.destroy(); } catch {} reject(new Error('timeout ' + reqPath)); });
    if (payload) r.write(payload);
    r.end();
  });
}

test('v1.5.0 总装端到端：SQLite《墨》首装种子 + 受控写 + 双向溯源 + HMM图脉冲 + MCP一等工具', async () => {
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v15-master-'));
  const dataDir = path.join(tmpHome, 'data');
  fs.mkdirSync(path.join(tmpHome, 'workspace'), { recursive: true });
  const port = await pickFreePort();

  const cfg = {
    host: '127.0.0.1',
    port,
    dataDir: 'data',
    workspace: 'workspace',
    quiet: true,
    kernel: { enabled: false },
    aurabot: { enabled: false },
    echoLive: { enabled: false },
    sync: { enabled: false },
    index: { autoSync: false },
    llm: { baseUrl: '', apiKey: '', model: 'deepseek-chat' },
    soul: { root: null },
    diary: { dir: null },
    persona: { files: [] },
    watchdog: { enabled: false, autoHeal: false },
  };
  fs.writeFileSync(path.join(tmpHome, 'config.json'), JSON.stringify(cfg, null, 2), 'utf8');

  const env = { ...process.env };
  for (const k of Object.keys(env)) {
    if (k.startsWith('AGENT_SOUL_')) delete env[k];
  }
  env.AGENT_SOUL_HOME = tmpHome;
  env.AGENT_SOUL_SYNC = 'off';
  env.AGENT_SOUL_CHAT = 'off';
  env.AGENT_SOUL_NO_SINGLE_INSTANCE = '1';

  const child = spawn(process.execPath, [path.join(ROOT, 'src', 'index.mjs')], {
    cwd: tmpHome,
    env,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  });

  let stderr = '';
  child.stderr.on('data', (c) => { stderr += c.toString('utf8'); });

  try {
    let healthy = false;
    const end = Date.now() + 25000;
    while (Date.now() < end) {
      try {
        const h = await req(port, 'GET', '/api/health');
        if (h.status === 200 && h.json && h.json.ok) { healthy = true; break; }
      } catch {}
      await new Promise((r) => setTimeout(r, 150));
    }
    assert.ok(healthy, 'v1.5 server did not become healthy\n' + stderr.slice(-1000));

    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
    assert.ok(token.length >= 24);

    // 1. 首装自动种子：GET /api/ledger/stats 与 /list 应至少有 2 条（container + fact），纯 SQLite 后端
    const st = await req(port, 'GET', '/api/ledger/stats');
    assert.equal(st.status, 200);
    assert.equal(st.json.ok, true);
    assert.equal(st.json.backend, 'sqlite');
    assert.ok(st.json.total >= 2, `首装应自动种下 container + fact，实际 total=${st.json.total}`);

    // 2. 鉴权红线：无 token 调写面必须 401
    assert.equal((await req(port, 'POST', '/api/ledger/append', { type: 'fact', text: 'unauth' })).status, 401);
    assert.equal((await req(port, 'POST', '/api/echo/hmm/observe', { sessionId: 's1', text: 'test' })).status, 401);

    // 3. 受控写通道：写入带合法 ref 的 fact，确认 0 字节写入 JSONL，且非法 ref / 未人签 promise 被硬拒
    const jsonlSeed = path.join(dataDir, 'ledger', '02-墨.jsonl');
    const jsonlSizeBefore = fs.existsSync(jsonlSeed) ? fs.statSync(jsonlSeed).size : 0;

    const badRef = await req(port, 'POST', '/api/ledger/append', { type: 'fact', text: '坏门牌', ref: 'not-a-valid-ref' }, token);
    assert.equal(badRef.status, 400);
    assert.equal(badRef.json.code, 'INVALID_REF');

    const badPromise = await req(port, 'POST', '/api/ledger/append', { type: 'promise', text: '擅自写承诺' }, token);
    assert.equal(badPromise.status, 403);
    assert.equal(badPromise.json.code, 'PROMISE_HUMAN_REQUIRED');

    const okAppend = await req(port, 'POST', '/api/ledger/append', {
      type: 'fact',
      text: '已验证 SQLite 墨账本受控写通道',
      ref: '墨:1',
      feel: '踏实',
    }, token);
    assert.equal(okAppend.status, 200, JSON.stringify(okAppend.json));
    assert.equal(okAppend.json.ok, true);
    assert.equal(okAppend.json.backend, 'sqlite');
    const newRowId = okAppend.json.row.rowId;
    assert.ok(newRowId > 0);

    const jsonlSizeAfter = fs.existsSync(jsonlSeed) ? fs.statSync(jsonlSeed).size : 0;
    assert.equal(jsonlSizeAfter, jsonlSizeBefore, 'SQLite-Only 写入绝不能再向 JSONL 追加任何字节');

    // 4. 双向追溯：GET /api/ledger/trace/:rowId
    const trace = await req(port, 'GET', `/api/ledger/trace/${newRowId}`);
    assert.equal(trace.status, 200);
    assert.equal(trace.json.ok, true);
    assert.equal(trace.json.traced, true);
    assert.equal(trace.json.targetKind, 'mo-ledger');

    // 5. HMM 图脉冲 HTTP 接口：state / observe / reset 完整闭环
    const obs = await req(port, 'POST', '/api/echo/hmm/observe', { sessionId: 'e2e-s1', text: '讨论 SQLite 墨账本迁移' }, token);
    assert.equal(obs.status, 200);
    assert.equal(obs.json.ok, true);
    assert.equal(obs.json.turn, 1);

    const hmmSt = await req(port, 'GET', '/api/echo/hmm/state?session=e2e-s1', null, token);
    assert.equal(hmmSt.status, 200);
    assert.equal(hmmSt.json.ok, true);

    const rst = await req(port, 'POST', '/api/echo/hmm/reset', { sessionId: 'e2e-s1' }, token);
    assert.equal(rst.status, 200);
    assert.equal(rst.json.ok, true);

    // 6. MCP 工具集成：soul_ledger_append / soul_ledger_trace / soul_echo_pulse
    const mcpList = await req(port, 'POST', '/mcp', { jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} }, token);
    assert.equal(mcpList.status, 200);
    const toolNames = (mcpList.json.result.tools || []).map((t) => t.name);
    for (const expected of ['soul_ledger_append', 'soul_ledger_trace', 'soul_echo_pulse']) {
      assert.ok(toolNames.includes(expected), `MCP tools/list 缺少 ${expected}`);
    }

    const mcpAppend = await req(port, 'POST', '/mcp', {
      jsonrpc: '2.0',
      id: 2,
      method: 'tools/call',
      params: { name: 'soul_ledger_append', arguments: { type: 'gain', text: 'MCP 写入 SQLite 墨成功', ref: `墨:${newRowId}` } },
    }, token);
    assert.equal(mcpAppend.status, 200);
    const mcpAppendBody = JSON.parse(mcpAppend.json.result.content[0].text);
    assert.equal(mcpAppendBody.ok, true);
    assert.equal(mcpAppendBody.backend, 'sqlite');

    const mcpTrace = await req(port, 'POST', '/mcp', {
      jsonrpc: '2.0',
      id: 3,
      method: 'tools/call',
      params: { name: 'soul_ledger_trace', arguments: { rowId: mcpAppendBody.row.rowId } },
    }, token);
    assert.equal(mcpTrace.status, 200);
    const mcpTraceBody = JSON.parse(mcpTrace.json.result.content[0].text);
    assert.equal(mcpTraceBody.ok, true);
    assert.equal(mcpTraceBody.traced, true);
    assert.equal(mcpTraceBody.targetRow.rowId, newRowId);

    const mcpPulse = await req(port, 'POST', '/mcp', {
      jsonrpc: '2.0',
      id: 4,
      method: 'tools/call',
      params: { name: 'soul_echo_pulse', arguments: { action: 'state' } },
    }, token);
    assert.equal(mcpPulse.status, 200);
    const mcpPulseBody = JSON.parse(mcpPulse.json.result.content[0].text);
    assert.equal(mcpPulseBody.ok, true);
  } finally {
    try { child.kill('SIGTERM'); } catch {}
    await new Promise((r) => {
      const t = setTimeout(() => { try { child.kill('SIGKILL'); } catch {} r(); }, 4000);
      child.once('exit', () => { clearTimeout(t); r(); });
    });
    try { fs.rmSync(tmpHome, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }); } catch {}
  }
});
