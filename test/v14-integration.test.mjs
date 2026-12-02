import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const srv = http.createServer(() => {});
    srv.listen(0, '127.0.0.1', () => {
      const p = srv.address().port;
      srv.close(() => resolve(p));
    });
    srv.on('error', reject);
  });
}

function req(port, method, reqPath, body = null, token = '') {
  return new Promise((resolve, reject) => {
    const payload = body == null ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const headers = {};
    if (token) headers['X-Soul-Token'] = token;
    if (payload) {
      headers['Content-Type'] = 'application/json';
      headers['Content-Length'] = payload.length;
    }
    const r = http.request({ hostname: '127.0.0.1', port, path: reqPath, method, headers, timeout: 10000 }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, headers: res.headers, text, json });
      });
    });
    r.on('error', reject);
    r.on('timeout', () => { try { r.destroy(); } catch {} reject(new Error('timeout ' + reqPath)); });
    if (payload) r.write(payload);
    r.end();
  });
}

async function waitHealth(port, deadlineMs = 30000, getDiag = null) {
  const end = Date.now() + deadlineMs;
  let lastErr = '';
  while (Date.now() < end) {
    try {
      const r = await req(port, 'GET', '/api/health');
      if (r.status === 200 && r.json && r.json.ok) return r.json;
      lastErr = 'status=' + r.status;
    } catch (e) {
      lastErr = String((e && e.message) || e);
    }
    await new Promise((r) => setTimeout(r, 150));
  }
  const diag = typeof getDiag === 'function' ? getDiag() : '';
  throw new Error('server did not become healthy in time (' + lastErr + ')' + (diag ? '\n' + diag : ''));
}

test('v1.4.0 核心总装端到端：插件热加载 + 时光机 + 原生 Harness + DSH 反转 + 联邦 MCP + 鉴权红线', async () => {
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v14-e2e-'));
  const dataDir = path.join(tmpHome, 'data');
  fs.mkdirSync(path.join(tmpHome, 'workspace'), { recursive: true });
  const port = await pickFreePort();

  const cfg = {
    host: '127.0.0.1',
    port,
    dataDir: 'data',
    workspace: 'workspace',
    quiet: true,
    kernel: { enabled: true },
    aurabot: { enabled: false },
    sync: { enabled: false },
    index: { autoSync: false },
    llm: { baseUrl: '', apiKey: '', model: 'deepseek-chat' },
    soul: { root: null },
    diary: { dir: null },
    persona: { files: [] },
    watchdog: { enabled: true, autoHeal: false },
  };
  fs.writeFileSync(path.join(tmpHome, 'config.json'), JSON.stringify(cfg, null, 2), 'utf8');

  const env = { ...process.env };
  for (const k of Object.keys(env)) {
    if (k.startsWith('AGENT_SOUL_')) delete env[k];
  }
  env.AGENT_SOUL_HOME = tmpHome;
  env.AGENT_SOUL_SYNC = 'off';
  env.AGENT_SOUL_CHAT = 'off';

  const child = spawn(process.execPath, [path.join(ROOT, 'src', 'index.mjs')], {
    cwd: tmpHome,
    env,
    windowsHide: true,
    stdio: ['ignore', 'pipe', 'pipe'],
  });

  let stderr = '';
  child.stderr.on('data', (c) => { stderr += c.toString('utf8'); });

  try {
    const health = await waitHealth(port, 30000, () => (stderr ? 'child stderr:\n' + stderr.slice(-1200) : ''));
    assert.equal(health.service, 'agent-soul-core');
    assert.ok(Array.isArray(health.tools));
    for (const toolName of ['patch_file', 'grep_files', 'glob_files', 'read_file_range', 'workspace_status']) {
      assert.ok(health.tools.includes(toolName), `缺少原生编程工具: ${toolName}`);
    }

    const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
    assert.ok(token.length >= 24);

    // 1. /plugins 页面注入 token
    const pageRes = await req(port, 'GET', '/plugins');
    assert.equal(pageRes.status, 200);
    assert.ok(pageRes.text.includes('window.__SOUL_TOKEN='));
    assert.ok(pageRes.text.includes('插件工坊'));

    // 2. 鉴权红线：写面无 token 必须 401
    for (const p of ['/api/plugins/discover', '/api/federation/send', '/api/harness/steer', '/api/p/watchdog/probe']) {
      const unauth = await req(port, 'POST', p, {});
      assert.equal(unauth.status, 401, `${p} 无 token 应返回 401`);
    }

    // 3. 内置 3 插件激活 + 动态路由 200
    const pView = await req(port, 'GET', '/api/plugins');
    assert.equal(pView.status, 200);
    const ids = pView.json.plugins.map((p) => p.id);
    assert.ok(ids.includes('soul-echo-telemetry'));
    assert.ok(ids.includes('dsh-external-harness'));
    assert.ok(ids.includes('peer-watchdog'));

    const tele = await req(port, 'GET', '/api/p/soul-echo-telemetry/status');
    assert.equal(tele.status, 200);
    assert.equal(tele.json.ok, true);

    const dshSt = await req(port, 'GET', '/api/p/dsh/status');
    assert.equal(dshSt.status, 200);
    assert.equal(dshSt.json.online, false);

    const wdSt = await req(port, 'GET', '/api/p/watchdog/status');
    assert.equal(wdSt.status, 200);
    assert.equal(wdSt.json.hostMutationPolicy, 'read-only-proposal');

    // 4. 一键生成用户热加载插件（含只读 MCP）并实时验证热重载 + MCP tools/list 动态出现
    const sc = await req(port, 'POST', '/api/plugins/scaffold', {
      id: 'demo-hot',
      name: '热加载测试插件',
      template: 'mcp',
      activate: true,
    }, token);
    assert.equal(sc.status, 200, JSON.stringify(sc.json));
    assert.equal(sc.json.ok, true);

    const ping1 = await req(port, 'GET', '/api/p/demo-hot/ping');
    assert.equal(ping1.status, 200);
    assert.equal(ping1.json.plugin, 'demo-hot');

    // 动态 MCP 工具出现在 /mcp tools/list 且可直接调用
    const mcpList = await req(port, 'POST', '/mcp', { jsonrpc: '2.0', id: 1, method: 'tools/list' }, token);
    assert.equal(mcpList.status, 200);
    const mcpNames = mcpList.json.result.tools.map((t) => t.name);
    assert.ok(mcpNames.includes('soul_federation_peers'));
    assert.ok(mcpNames.includes('soul_federation_send'));
    assert.ok(mcpNames.includes('plugin_demo_hot_info'), '热加载插件 MCP 工具应实时暴露在 /mcp tools/list');

    const mcpCall = await req(port, 'POST', '/mcp', {
      jsonrpc: '2.0',
      id: 2,
      method: 'tools/call',
      params: { name: 'plugin_demo_hot_info', arguments: {} },
    }, token);
    assert.equal(mcpCall.status, 200);
    const mcpParsed = JSON.parse(mcpCall.json.result.content[0].text);
    assert.equal(mcpParsed.plugin, 'demo-hot');

    // 修改插件源码并零重启热重载
    const entryFile = path.join(dataDir, 'plugins', 'demo-hot', 'index.mjs');
    const src1 = fs.readFileSync(entryFile, 'utf8');
    fs.writeFileSync(entryFile, src1.replace("now: new Date().toISOString(),", "now: new Date().toISOString(), hotVersion: 'v2',"), 'utf8');
    const rel = await req(port, 'POST', '/api/plugins/demo-hot/reload', {}, token);
    assert.equal(rel.status, 200);
    assert.equal(rel.json.ok, true);
    const ping2 = await req(port, 'GET', '/api/p/demo-hot/ping');
    assert.equal(ping2.json.hotVersion, 'v2');

    // 5. 灵魂时光机：拍快照 -> 停用 -> 回滚恢复
    const snap = await req(port, 'POST', '/api/plugins/snapshots', { reason: 'before-disable' }, token);
    assert.equal(snap.status, 200);
    const snapId = snap.json.snapshot.id;
    await req(port, 'POST', '/api/plugins/demo-hot/disable', {}, token);
    const afterDis = await req(port, 'GET', '/api/p/demo-hot/ping');
    assert.notEqual(afterDis.status, 200);
    const rb = await req(port, 'POST', '/api/plugins/rollback', { snapshotId: snapId }, token);
    assert.equal(rb.status, 200);
    assert.equal(rb.json.ok, true);
    const afterRb = await req(port, 'GET', '/api/p/demo-hot/ping');
    assert.equal(afterRb.status, 200);
    assert.equal(afterRb.json.hotVersion, 'v2');

    // 6. 跨平台联邦通信 + 宪章脱敏 + MCP 互通
    const fedSend = await req(port, 'POST', '/api/federation/send', {
      fromPeer: 'antigravity',
      toPeer: 'claude-code',
      kind: 'task',
      title: '核验任务',
      body: '请审查改动，不要泄露 test-token=Bearer abcdefgh12345678',
    }, token);
    assert.equal(fedSend.status, 200);
    assert.equal(fedSend.json.ok, true);
    assert.ok(!fedSend.json.message.body.includes('abcdefgh12345678'));

    const fedInboxMcp = await req(port, 'POST', '/mcp', {
      jsonrpc: '2.0',
      id: 3,
      method: 'tools/call',
      params: { name: 'soul_federation_inbox', arguments: { peer: 'claude-code', unreadOnly: true } },
    }, token);
    assert.equal(fedInboxMcp.status, 200);
    const inboxObj = JSON.parse(fedInboxMcp.json.result.content[0].text);
    assert.equal(inboxObj.messages.length, 1);
    assert.equal(inboxObj.messages[0].fromPeer, 'antigravity');

    // 6.5 Rust v0.3.0 原生引擎 + DSH Turbo Proxy + Tokio Peer Probe 端到端
    const tbSt = await req(port, 'GET', '/api/dsh-turbo/status');
    assert.equal(tbSt.status, 200);
    assert.equal(tbSt.json.kernelReady, true, 'Rust v0.3.0 内核应已就绪');

    const probeSelf = await req(port, 'POST', '/api/dsh-turbo/peer-probe', {
      id: 'soul-self',
      url: `http://127.0.0.1:${port}/api/health`,
    }, token);
    assert.equal(probeSelf.status, 200);
    assert.equal(probeSelf.json.online, true);
    assert.equal(probeSelf.json.statusCode, 200);

    const deadPort = await pickFreePort();
    const tbStart = await req(port, 'POST', '/api/dsh-turbo/start', {
      listenPort: 0,
      upstreamPort: deadPort,
    }, token);
    assert.equal(tbStart.status, 200, JSON.stringify(tbStart.json));
    assert.equal(tbStart.json.ok, true);
    const proxyPort = tbStart.json.listenPort;
    assert.ok(proxyPort > 0);

    // 上游离线时秒开 503 冷启动接管页（拒绝白屏）
    const coldPage = await req(proxyPort, 'GET', '/');
    assert.equal(coldPage.status, 503);
    assert.ok(coldPage.text.includes('AgentSoul') || coldPage.text.includes('DSH'));

    const tbStop = await req(port, 'POST', '/api/dsh-turbo/stop', {}, token);
    assert.equal(tbStop.status, 200);
    assert.equal(tbStop.json.ok, true);

    // 7. 优雅关闭
    const sd = await req(port, 'POST', '/api/shutdown', null, token);
    assert.equal(sd.status, 202);
    await new Promise((resolve) => {
      const t = setTimeout(resolve, 6000);
      child.once('exit', () => { clearTimeout(t); resolve(); });
    });
  } finally {
    try { if (child.exitCode === null) child.kill('SIGKILL'); } catch {}
    await new Promise((r) => setTimeout(r, 200));
    try { fs.rmSync(tmpHome, { recursive: true, force: true }); } catch {}
  }
});
