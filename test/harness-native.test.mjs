import { describe, it, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import { ToolRegistry } from '../src/tools/registry.mjs';
import { ControlHub } from '../src/control/hub.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { createMcpClientHub, buildNamespacedToolName } from '../src/harness/mcp-client-hub.mjs';
import { registerCoderTools, assertSafeWorkspacePath } from '../src/harness/coder-tools.mjs';
import { createHarnessRuntime } from '../src/harness/session-runtime.mjs';
import { createDshHarnessPlugin, DSH_PLUGIN_ID, STANDBY_HINT } from '../src/plugins/dsh-harness-plugin.mjs';

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
}

/** 构造模拟 ControlHub 连接对象（双向内存通道，便于完整测试 Bridge 协议） */
function createMockBridgeConn(onExec) {
  const sent = [];
  const conn = {
    open: true,
    transport: 'ws-mock',
    onmessage: null,
    onclose: null,
    send(obj) {
      sent.push(obj);
      if (obj && obj.type === 'exec' && typeof onExec === 'function') {
        Promise.resolve()
          .then(() => onExec(obj))
          .then((res) => {
            if (!conn.open) return;
            if (res && res.__error) {
              conn.receive({ type: 'result', id: obj.id, ok: false, error: res.__error, code: res.code, stage: res.stage });
            } else {
              conn.receive({ type: 'result', id: obj.id, ok: true, data: res });
            }
          })
          .catch((err) => {
            if (!conn.open) return;
            conn.receive({ type: 'result', id: obj.id, ok: false, error: String((err && err.message) || err) });
          });
      }
    },
    receive(obj) {
      if (typeof conn.onmessage === 'function') {
        conn.onmessage(JSON.stringify(obj));
      }
    },
    close() {
      if (!conn.open) return;
      conn.open = false;
      if (typeof conn.onclose === 'function') conn.onclose();
    },
    sent,
  };
  return conn;
}

// ═══════════════════════════════════════════════════════════════════════════
// 1. 原生零依赖 MCP Client Hub（HTTP JSON/SSE + stdio 子进程 + 熔断隔离 + 0 残留）
// ═══════════════════════════════════════════════════════════════════════════

describe('McpClientHub 原生 MCP 客户端聚合器', () => {
  let tmpDir;
  let httpServer;
  let httpUrl;
  let stdioScriptPath;
  let lastSessionHeader = null;
  let customHeaderSeen = null;

  before(async () => {
    tmpDir = makeTmpDir('soul-mcp-hub-');

    // 1) 本地临时 HTTP MCP mock server（支持 JSON + SSE + Mcp-Session-Id + 分页 tools/list）
    httpServer = http.createServer(async (req, res) => {
      if (req.url !== '/mcp') {
        res.writeHead(404);
        res.end('not found');
        return;
      }
      if (req.method !== 'POST') {
        res.writeHead(405);
        res.end();
        return;
      }
      let body = '';
      for await (const ch of req) body += ch;
      const msg = JSON.parse(body);

      if (req.headers['mcp-session-id']) lastSessionHeader = req.headers['mcp-session-id'];
      if (req.headers['x-custom-ro']) customHeaderSeen = req.headers['x-custom-ro'];

      if (msg.method === 'initialize') {
        res.writeHead(200, {
          'Content-Type': 'application/json',
          'Mcp-Session-Id': 'mock-http-session-42',
        });
        res.end(JSON.stringify({
          jsonrpc: '2.0',
          id: msg.id,
          result: {
            protocolVersion: '2024-11-05',
            capabilities: { tools: {} },
            serverInfo: { name: 'mock-http-mcp', version: '1.2.3' },
          },
        }));
        return;
      }

      if (msg.method === 'notifications/initialized') {
        res.writeHead(202);
        res.end();
        return;
      }

      if (msg.method === 'tools/list') {
        const cursor = msg.params && msg.params.cursor;
        res.writeHead(200, { 'Content-Type': 'application/json' });
        if (!cursor) {
          res.end(JSON.stringify({
            jsonrpc: '2.0',
            id: msg.id,
            result: {
              tools: [{
                name: 'echo_json',
                description: '返回 JSON 文本回显',
                inputSchema: { type: 'object', properties: { text: { type: 'string' } }, required: ['text'] },
              }],
              nextCursor: 'page-2',
            },
          }));
        } else {
          res.end(JSON.stringify({
            jsonrpc: '2.0',
            id: msg.id,
            result: {
              tools: [{
                name: 'echo_sse',
                description: '通过 SSE 流式返回回显',
                inputSchema: { type: 'object', properties: { msg: { type: 'string' } }, required: ['msg'] },
              }],
            },
          }));
        }
        return;
      }

      if (msg.method === 'tools/call') {
        const tName = msg.params && msg.params.name;
        const tArgs = (msg.params && msg.params.arguments) || {};
        if (tName === 'echo_json') {
          res.writeHead(200, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({
            jsonrpc: '2.0',
            id: msg.id,
            result: {
              content: [{ type: 'text', text: 'HTTP_JSON:' + String(tArgs.text || '') }],
            },
          }));
          return;
        }
        if (tName === 'echo_sse') {
          res.writeHead(200, { 'Content-Type': 'text/event-stream; charset=utf-8' });
          res.write(': keepalive comment\n\n');
          res.write('event: message\ndata: ' + JSON.stringify({ jsonrpc: '2.0', method: 'notifications/progress', params: { progress: 1 } }) + '\n\n');
          res.write('event: message\ndata: ' + JSON.stringify({
            jsonrpc: '2.0',
            id: msg.id,
            result: {
              content: [{ type: 'text', text: 'HTTP_SSE:' + String(tArgs.msg || '') }],
            },
          }) + '\n\n');
          res.end();
          return;
        }
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ jsonrpc: '2.0', id: msg.id, error: { code: -32601, message: 'unknown tool' } }));
        return;
      }

      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ jsonrpc: '2.0', id: msg.id, error: { code: -32601, message: 'unknown method' } }));
    });

    await new Promise((resolve) => httpServer.listen(0, '127.0.0.1', resolve));
    const addr = httpServer.address();
    httpUrl = 'http://127.0.0.1:' + addr.port + '/mcp';

    // 2) 本地临时 stdio MCP mock server 脚本
    stdioScriptPath = path.join(tmpDir, 'mock-stdio-mcp.mjs');
    fs.writeFileSync(stdioScriptPath, `
let buf = '';
process.stdin.setEncoding('utf8');
const send = (obj) => process.stdout.write(JSON.stringify(obj) + '\\n');
process.stdin.on('data', (chunk) => {
  buf += chunk;
  let i;
  while ((i = buf.indexOf('\\n')) >= 0) {
    const line = buf.slice(0, i).trim();
    buf = buf.slice(i + 1);
    if (!line) continue;
    const msg = JSON.parse(line);
    if (msg.method === 'initialize') {
      send({
        jsonrpc: '2.0',
        id: msg.id,
        result: {
          protocolVersion: '2024-11-05',
          capabilities: { tools: {} },
          serverInfo: { name: 'mock-stdio-mcp', version: '0.9.0' },
        },
      });
    } else if (msg.method === 'notifications/initialized') {
      // notification: no reply
    } else if (msg.method === 'tools/list') {
      send({
        jsonrpc: '2.0',
        id: msg.id,
        result: {
          tools: [
            {
              name: 'sum',
              description: '计算两个数之和',
              inputSchema: {
                type: 'object',
                properties: { a: { type: 'number' }, b: { type: 'number' } },
                required: ['a', 'b'],
              },
            },
            {
              name: 'fail_tool',
              description: '模拟 MCP 业务错误',
              inputSchema: { type: 'object', properties: {} },
            },
          ],
        },
      });
    } else if (msg.method === 'tools/call') {
      const name = msg.params && msg.params.name;
      const args = (msg.params && msg.params.arguments) || {};
      if (name === 'sum') {
        const val = Number(args.a || 0) + Number(args.b || 0);
        send({
          jsonrpc: '2.0',
          id: msg.id,
          result: { content: [{ type: 'text', text: String(val) }] },
        });
      } else if (name === 'fail_tool') {
        send({
          jsonrpc: '2.0',
          id: msg.id,
          result: { isError: true, content: [{ type: 'text', text: 'simulated_business_error' }] },
        });
      } else {
        send({ jsonrpc: '2.0', id: msg.id, error: { code: -32601, message: 'unknown tool' } });
      }
    }
  }
});
process.stdin.on('end', () => process.exit(0));
`, 'utf8');
  });

  after(async () => {
    if (httpServer) {
      await new Promise((resolve) => httpServer.close(resolve));
    }
    cleanupDir(tmpDir);
  });

  it('同时接入 HTTP (JSON + SSE) 与 stdio MCP Server，命名空间挂载、实调、故障隔离、断开0残留', async () => {
    const registry = new ToolRegistry();
    const hub = createMcpClientHub({ toolRegistry: registry });

    hub.addServer({
      id: 'http_mock',
      transport: 'http',
      url: httpUrl,
      headers: { 'x-custom-ro': 'readonly-ok' },
      timeoutMs: 5000,
    });

    hub.addServer({
      id: 'stdio_mock',
      transport: 'stdio',
      command: process.execPath,
      args: [stdioScriptPath],
      timeoutMs: 5000,
    });

    // 故意添加一个坏 stdio server 与不可达 HTTP server 验证熔断隔离
    hub.addServer({
      id: 'broken_stdio',
      transport: 'stdio',
      command: 'nonexistent-binary-soul-xyz-9999',
      args: [],
      timeoutMs: 1500,
    });

    const [rHttp, rStdio, rBroken] = await Promise.all([
      hub.connect('http_mock'),
      hub.connect('stdio_mock'),
      hub.connect('broken_stdio'),
    ]);

    assert.equal(rHttp.ok, true);
    assert.equal(rHttp.toolCount, 2);
    assert.equal(rStdio.ok, true);
    assert.equal(rStdio.toolCount, 2);
    assert.equal(rBroken.ok, false);
    assert.equal(rBroken.status, 'error');
    assert.ok(rBroken.error);

    // 验证 Mcp-Session-Id 与只读自定义头透传
    assert.equal(lastSessionHeader, 'mock-http-session-42');
    assert.equal(customHeaderSeen, 'readonly-ok');

    // 验证命名空间挂载到 ToolRegistry
    const httpJsonName = buildNamespacedToolName('http_mock', 'echo_json');
    const httpSseName = buildNamespacedToolName('http_mock', 'echo_sse');
    const stdioSumName = buildNamespacedToolName('stdio_mock', 'sum');
    const stdioFailName = buildNamespacedToolName('stdio_mock', 'fail_tool');

    assert.equal(httpJsonName, 'mcp_http_mock__echo_json');
    assert.equal(stdioSumName, 'mcp_stdio_mock__sum');
    assert.equal(registry.tools.has(httpJsonName), true);
    assert.equal(registry.tools.has(httpSseName), true);
    assert.equal(registry.tools.has(stdioSumName), true);
    assert.equal(registry.tools.has(stdioFailName), true);
    assert.equal(registry.tools.size, 4);

    // 真实调用 HTTP JSON + HTTP SSE + stdio sum + stdio error
    const execJson = await registry.execute(httpJsonName, { text: 'hello-soul' });
    assert.equal(execJson.ok, true);
    assert.equal(execJson.content, 'HTTP_JSON:hello-soul');

    const execSse = await registry.execute(httpSseName, { msg: 'stream-ok' });
    assert.equal(execSse.ok, true);
    assert.equal(execSse.content, 'HTTP_SSE:stream-ok');

    const execSum = await registry.execute(stdioSumName, { a: 19, b: 23 });
    assert.equal(execSum.ok, true);
    assert.equal(execSum.content, '42');

    const execFail = await registry.execute(stdioFailName, {});
    assert.equal(execFail.ok, false);
    assert.match(execFail.error, /simulated_business_error/);

    // 直接通过 hub.callTool 调用
    const directRes = await hub.callTool('stdio_mock', 'sum', { a: 100, b: 200 });
    assert.equal(directRes.ok, true);
    assert.equal(directRes.text, '300');
    assert.equal(typeof directRes.latencyMs, 'number');

    // 验证 listServers() 状态汇总
    const list = hub.listServers();
    assert.equal(list.length, 3);
    assert.equal(list.find((s) => s.id === 'http_mock').status, 'connected');
    assert.equal(list.find((s) => s.id === 'stdio_mock').status, 'connected');
    assert.equal(list.find((s) => s.id === 'broken_stdio').status, 'error');

    // 验证断开单个 server 仅摘除其自身工具，不影响其他 server
    const discHttp = await hub.disconnect('http_mock');
    assert.equal(discHttp.ok, true);
    assert.equal(discHttp.removedTools, 2);
    assert.equal(registry.tools.has(httpJsonName), false);
    assert.equal(registry.tools.has(httpSseName), false);
    assert.equal(registry.tools.has(stdioSumName), true);

    // 验证 reconnect 恢复挂载
    const reconn = await hub.reconnect('http_mock');
    assert.equal(reconn.ok, true);
    assert.equal(registry.tools.has(httpJsonName), true);

    // 验证 removeServer & disposeAll 后 ToolRegistry 0 残留
    await hub.removeServer('stdio_mock');
    assert.equal(registry.tools.has(stdioSumName), false);
    assert.equal(hub.listServers().some((s) => s.id === 'stdio_mock'), false);

    await hub.disposeAll();
    assert.equal(registry.tools.size, 0);
  });
});

// ═══════════════════════════════════════════════════════════════════════════
// 2. coder-tools 编程执行工具组 + 硬安全守卫
// ═══════════════════════════════════════════════════════════════════════════

describe('coder-tools 编程工具组与沙箱安全守卫', () => {
  let wsDir;
  let outsideDir;
  let registry;
  let disposeTools;

  before(() => {
    wsDir = makeTmpDir('soul-coder-ws-');
    outsideDir = makeTmpDir('soul-coder-out-');

    fs.mkdirSync(path.join(wsDir, 'src'), { recursive: true });
    fs.mkdirSync(path.join(wsDir, '.git'), { recursive: true });
    fs.mkdirSync(path.join(wsDir, 'node_modules', 'fake-pkg'), { recursive: true });
    fs.mkdirSync(path.join(wsDir, 'dist'), { recursive: true });
    fs.mkdirSync(path.join(wsDir, 'target'), { recursive: true });

    fs.writeFileSync(path.join(wsDir, '.git', 'HEAD'), 'ref: refs/heads/main\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, '.git', 'config'), 'NEEDLE_IN_GIT\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'node_modules', 'fake-pkg', 'index.js'), 'const x = "NEEDLE_IN_NODE_MODULES";\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'dist', 'bundle.js'), 'const y = "NEEDLE_IN_DIST";\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'target', 'out.txt'), 'NEEDLE_IN_TARGET\n', 'utf8');

    // 正常源码文件
    fs.writeFileSync(
      path.join(wsDir, 'src', 'app.mjs'),
      [
        'export const VERSION = "1.0.0";',
        'export function greet(name) {',
        '  // NEEDLE_MATCH_HERE',
        '  return "hello " + name;',
        '}',
        'export const dup = "DUP_TOKEN";',
        'export const dup2 = "DUP_TOKEN";',
      ].join('\n'),
      'utf8'
    );
    fs.writeFileSync(path.join(wsDir, 'src', 'a1.txt'), 'line1\nline2\nline3\nline4\nline5\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'src', 'a2.txt'), 'needle_lowercase\n', 'utf8');

    // 二进制文件（含 \0）
    fs.writeFileSync(path.join(wsDir, 'src', 'blob.dat'), Buffer.from([0x4e, 0x45, 0x45, 0x44, 0x4c, 0x45, 0x00, 0xff]));

    // 敏感文件（应全部硬拒绝）
    fs.writeFileSync(path.join(wsDir, '.env'), 'SECRET_KEY=NEEDLE_ENV\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, '.env.local'), 'LOCAL_KEY=123\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'token.txt'), 'top-secret-token\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'private.pem'), 'SYNTHETIC_PEM_FIXTURE_CONTENT\n', 'utf8');
    fs.writeFileSync(path.join(wsDir, 'id_rsa'), 'PRIVATE_KEY_DATA\n', 'utf8');

    // 工作区外文件
    fs.writeFileSync(path.join(outsideDir, 'escape.txt'), 'OUTSIDE_SECRET\n', 'utf8');

    registry = new ToolRegistry();
    disposeTools = registerCoderTools(registry, { workspace: wsDir });
  });

  after(() => {
    if (disposeTools) disposeTools();
    cleanupDir(wsDir);
    cleanupDir(outsideDir);
  });

  it('patch_file 精确替换、多匹配拒绝、replaceAll 与统一行号 diff 摘要', async () => {
    // 1) 多处匹配默认拒绝，且原文件保持不变
    const multiFail = await registry.execute('patch_file', {
      path: 'src/app.mjs',
      target: 'DUP_TOKEN',
      replacement: 'NEW_TOKEN',
    });
    assert.equal(multiFail.ok, false);
    assert.match(multiFail.error, /匹配到 2 处/);
    assert.ok(fs.readFileSync(path.join(wsDir, 'src', 'app.mjs'), 'utf8').includes('DUP_TOKEN'));

    // 2) 精确唯一替换成功 + 输出 unified diff
    const okPatch = await registry.execute('patch_file', {
      path: 'src/app.mjs',
      target: 'export const VERSION = "1.0.0";',
      replacement: 'export const VERSION = "2.0.0";',
    });
    assert.equal(okPatch.ok, true);
    const parsed = JSON.parse(okPatch.content);
    assert.equal(parsed.ok, true);
    assert.equal(parsed.replaced, 1);
    assert.match(parsed.diff, /@@ -1,/);
    assert.match(parsed.diff, /-export const VERSION = "1\.0\.0";/);
    assert.match(parsed.diff, /\+export const VERSION = "2\.0\.0";/);
    assert.ok(fs.readFileSync(path.join(wsDir, 'src', 'app.mjs'), 'utf8').includes('2.0.0'));

    // 3) replaceAll: true 替换多处
    const allPatch = await registry.execute('patch_file', {
      path: 'src/app.mjs',
      target: 'DUP_TOKEN',
      replacement: 'REPLACED_TOKEN',
      replaceAll: true,
    });
    assert.equal(allPatch.ok, true);
    assert.equal(JSON.parse(allPatch.content).replaced, 2);
    assert.equal(fs.readFileSync(path.join(wsDir, 'src', 'app.mjs'), 'utf8').includes('DUP_TOKEN'), false);
  });

  it('grep_files 精确命中且跳过 .git / node_modules / dist / target / 二进制 / 敏感文件', async () => {
    const res = await registry.execute('grep_files', {
      pattern: 'NEEDLE',
      ignoreCase: true,
    });
    assert.equal(res.ok, true);
    const data = JSON.parse(res.content);
    const hitFiles = data.matches.map((m) => m.file);

    assert.ok(hitFiles.includes('src/app.mjs'));
    assert.ok(hitFiles.includes('src/a2.txt'));
    assert.equal(hitFiles.some((f) => f.includes('.git')), false);
    assert.equal(hitFiles.some((f) => f.includes('node_modules')), false);
    assert.equal(hitFiles.some((f) => f.includes('dist')), false);
    assert.equal(hitFiles.some((f) => f.includes('target')), false);
    assert.equal(hitFiles.some((f) => f.includes('.env')), false);
    assert.equal(hitFiles.some((f) => f.includes('blob.dat')), false);
    assert.ok(data.lines.some((l) => l.startsWith('src/app.mjs:3:')));

    // include 过滤仅匹配 .mjs
    const mjsOnly = await registry.execute('grep_files', {
      pattern: 'NEEDLE',
      include: '*.mjs',
      ignoreCase: true,
    });
    assert.equal(mjsOnly.ok, true);
    const mjsData = JSON.parse(mjsOnly.content);
    assert.deepEqual(mjsData.matches.map((m) => m.file), ['src/app.mjs']);
  });

  it('glob_files 支持 * / ** / ? 且自动跳过大目录与敏感文件', async () => {
    const resAll = await registry.execute('glob_files', { pattern: '**/*.mjs' });
    assert.equal(resAll.ok, true);
    assert.deepEqual(JSON.parse(resAll.content).files, ['src/app.mjs']);

    const resQ = await registry.execute('glob_files', { pattern: 'src/a?.txt' });
    assert.equal(resQ.ok, true);
    assert.deepEqual(JSON.parse(resQ.content).files, ['src/a1.txt', 'src/a2.txt']);

    const resStar = await registry.execute('glob_files', { pattern: '**/*' });
    const allFiles = JSON.parse(resStar.content).files;
    assert.equal(allFiles.some((f) => f.includes('node_modules') || f.includes('.git') || f.includes('dist') || f.includes('target')), false);
    assert.equal(allFiles.some((f) => f.includes('.env') || f.includes('token.txt') || f.includes('private.pem') || f.includes('id_rsa')), false);
  });

  it('read_file_range 分页行号读取与 maxBytes 上限截断保护', async () => {
    const r1 = await registry.execute('read_file_range', { path: 'src/a1.txt', startLine: 2, endLine: 4 });
    assert.equal(r1.ok, true);
    const d1 = JSON.parse(r1.content);
    assert.equal(d1.startLine, 2);
    assert.equal(d1.endLine, 4);
    assert.equal(d1.totalLines, 5);
    assert.equal(d1.nextStartLine, 5);
    assert.match(d1.content, /2 \| line2/);
    assert.match(d1.content, /4 \| line4/);

    // 空文件读取应优雅返回 totalLines=0
    fs.writeFileSync(path.join(wsDir, 'src', 'empty.txt'), '', 'utf8');
    const rEmpty = await registry.execute('read_file_range', { path: 'src/empty.txt', startLine: 1, endLine: 10 });
    assert.equal(rEmpty.ok, true);
    const dEmpty = JSON.parse(rEmpty.content);
    assert.equal(dEmpty.totalLines, 0);
    assert.equal(dEmpty.content, '');

    // 写一个多行长文件测试字节截断
    const bigLines = Array.from({ length: 80 }, (_, i) => 'row-' + (i + 1) + '-' + 'x'.repeat(60)).join('\n');
    fs.writeFileSync(path.join(wsDir, 'src', 'big.txt'), bigLines, 'utf8');
    const rCap = await registry.execute('read_file_range', { path: 'src/big.txt', startLine: 1, endLine: 80, maxBytes: 512 });
    assert.equal(rCap.ok, true);
    const dCap = JSON.parse(rCap.content);
    assert.equal(dCap.truncatedByBytes, true);
    assert.ok(dCap.bytes <= 512);
    assert.ok(dCap.endLine < 80);
    assert.equal(dCap.nextStartLine, dCap.endLine + 1);
  });

  it('workspace_status 只读工作区概览与 git 分支识别', async () => {
    const res = await registry.execute('workspace_status', {});
    assert.equal(res.ok, true);
    const st = JSON.parse(res.content);
    assert.equal(st.ok, true);
    assert.equal(st.git.isGitRepo, true);
    assert.equal(st.git.branch, 'main');
    assert.ok(st.stats.totalFiles >= 3);
    assert.ok(st.tree.includes('src/'));
  });

  it('硬安全守卫：拒绝 ../../ 路径穿越、symlink 逃逸及 .env / token.txt / 私钥', async () => {
    // 1) ../../ 穿越拒绝
    const trav = await registry.execute('read_file_range', { path: '../../etc/passwd' });
    assert.equal(trav.ok, false);
    assert.match(trav.error, /路径越界/);

    const travOut = await registry.execute('read_file_range', { path: path.relative(wsDir, path.join(outsideDir, 'escape.txt')) });
    assert.equal(travOut.ok, false);
    assert.match(travOut.error, /路径越界/);

    // 2) 敏感文件硬拒绝（读与改均拒）
    for (const sensitive of ['.env', '.env.local', 'token.txt', 'private.pem', 'id_rsa']) {
      const rRead = await registry.execute('read_file_range', { path: sensitive });
      assert.equal(rRead.ok, false, '应拒绝读取 ' + sensitive);
      assert.match(rRead.error, /敏感凭证|密钥/);

      const rPatch = await registry.execute('patch_file', { path: sensitive, target: 'a', replacement: 'b' });
      assert.equal(rPatch.ok, false, '应拒绝修改 ' + sensitive);
    }

    // 3) symlink 逃逸检测（尝试在工作区内创建指向工作区外的链接；若 OS 权限允许则实测拦截）
    const linkPath = path.join(wsDir, 'src', 'escape-link');
    let symlinkCreated = false;
    try {
      fs.symlinkSync(outsideDir, linkPath, 'junction');
      symlinkCreated = true;
    } catch {
      try {
        fs.symlinkSync(path.join(outsideDir, 'escape.txt'), linkPath, 'file');
        symlinkCreated = true;
      } catch { /* 非特权账户可能禁止 file symlink */ }
    }
    if (symlinkCreated) {
      assert.throws(() => assertSafeWorkspacePath('src/escape-link/escape.txt', wsDir), /符号链接路径越界|路径越界/);
      const rSym = await registry.execute('read_file_range', { path: 'src/escape-link/escape.txt' });
      assert.equal(rSym.ok, false);
    }

    // 4) 热卸载验证
    const tmpReg = new ToolRegistry();
    const disp = registerCoderTools(tmpReg, { workspace: wsDir });
    assert.equal(tmpReg.tools.size, 5);
    disp();
    assert.equal(tmpReg.tools.size, 0);
  });
});

// ═══════════════════════════════════════════════════════════════════════════
// 3. session-runtime 多会话并行、Steer 注入、Abort 中止与子任务委派树
// ═══════════════════════════════════════════════════════════════════════════

describe('session-runtime 多会话编排、Steer / Abort 与子任务树', () => {
  let dataDir;
  let store;

  before(() => {
    dataDir = makeTmpDir('soul-runtime-');
    store = new SessionStore(dataDir);
  });

  after(() => {
    try { store.closeAll && store.closeAll(); } catch { /* ignore */ }
    cleanupDir(dataDir);
  });

  it('多会话并发 + 长回合中途 steer 注入下一步自动生效 + 空闲队列待办消费', async () => {
    const seenContexts = new Map();
    const gates = new Map();

    const mockLoop = {
      async turn(sessionId, onEvent, turnOpts) {
        const ctx1 = await turnOpts.systemContext();
        seenContexts.set(sessionId + ':step1', ctx1);
        onEvent({ kind: 'step', step: 1 });

        // 等待测试放行到第 2 步
        await new Promise((resolve) => {
          gates.set(sessionId, resolve);
        });

        const ctx2 = await turnOpts.systemContext();
        seenContexts.set(sessionId + ':step2', ctx2);
        onEvent({ kind: 'step', step: 2 });
        return { text: 'done:' + sessionId, steps: 2 };
      },
    };

    const runtime = createHarnessRuntime({ store, loop: mockLoop });
    const sA = store.create(dataDir, null, { id: 'sess-parallel-a' }).id;
    const sB = store.create(dataDir, null, { id: 'sess-parallel-b' }).id;

    // 空闲时先给 sB 挂一条待办 steer
    const queuedRes = runtime.steer(sB, '保持输出精简');
    assert.equal(queuedRes.ok, true);
    assert.equal(queuedRes.mode, 'queued');

    // 并发启动两个会话
    const pA = runtime.runTurn(sA, '执行任务 A');
    const pB = runtime.runTurn(sB, '执行任务 B');

    await new Promise((r) => setTimeout(r, 20));
    assert.equal(runtime.activeTurns.size, 2);
    assert.equal(runtime.view().activeCount, 2);

    // 在 sA 第 1 步执行中途实时注入纠偏 steer
    const injRes = runtime.steer(sA, '改用增量补丁方案');
    assert.equal(injRes.ok, true);
    assert.equal(injRes.mode, 'injected');
    assert.equal(injRes.queueDepth, 1);

    // 放行两个会话进入第 2 步
    gates.get(sA)();
    gates.get(sB)();

    const [resA, resB] = await Promise.all([pA, pB]);
    assert.equal(resA.ok, true);
    assert.equal(resB.ok, true);
    assert.equal(runtime.activeTurns.size, 0);

    // 校验 sA 在第 2 步收到了实时纠偏，sB 在第 1 步消费了待办纠偏
    assert.match(seenContexts.get(sA + ':step2'), /改用增量补丁方案/);
    assert.match(seenContexts.get(sB + ':step1'), /保持输出精简/);
    assert.equal(resA.appliedSteers.length, 1);
    assert.equal(resB.appliedSteers.length, 1);

    // 校验事件帧持久化落盘
    const framesA = store.recent(sA, 50);
    assert.ok(framesA.some((f) => f.type === 'event' && f.kind === 'harness-steer-queued'));
    assert.ok(framesA.some((f) => f.type === 'event' && f.kind === 'harness-steer-applied'));
  });

  it('abort 优雅中止活跃回合并写中止帧、短路后续工具调用', async () => {
    const tools = new ToolRegistry();
    let toolRan = false;
    tools.register({
      name: 'noop_tool',
      description: '测试工具',
      digest: { kind: 'text', targetArgs: [], foldPolicy: 'turn-end' },
      handler: () => { toolRan = true; return 'ok'; },
    });

    let signalObserved = null;
    let wrappedToolsRef = null;
    const mockLoop = {
      async turn(_sid, _onEvent, turnOpts) {
        signalObserved = turnOpts.signal;
        wrappedToolsRef = turnOpts.tools;
        // 模拟永不返回的长耗时步骤
        return new Promise(() => {});
      },
    };

    const runtime = createHarnessRuntime({ store, loop: mockLoop, tools });
    const sid = store.create(dataDir, null, { id: 'sess-abort-test' }).id;

    const p = runtime.runTurn(sid, '长时间运行的任务');
    await new Promise((r) => setTimeout(r, 15));
    assert.equal(runtime.activeTurns.has(sid), true);

    const ab = runtime.abort(sid, 'user_clicked_stop');
    assert.equal(ab.ok, true);
    assert.equal(ab.aborted, true);

    const turnRes = await p;
    assert.equal(turnRes.ok, false);
    assert.equal(turnRes.aborted, true);
    assert.equal(turnRes.reason, 'user_clicked_stop');
    assert.equal(signalObserved.aborted, true);
    assert.equal(runtime.activeTurns.has(sid), false);

    // 已中止回合的包装工具应直接拒绝执行
    const blocked = await wrappedToolsRef.execute('noop_tool', {});
    assert.equal(blocked.ok, false);
    assert.equal(blocked.aborted, true);
    assert.equal(toolRan, false);

    // 校验中止帧写入 SessionStore
    const frames = store.recent(sid, 50);
    const abortFrames = frames.filter((f) => f.type === 'event' && f.kind === 'harness-abort');
    assert.equal(abortFrames.length, 1);
    assert.equal(abortFrames[0].reason, 'user_clicked_stop');
  });

  it('spawnSubtask / listSubtasks 追踪父子委派树与 done / aborted / failed 状态', async () => {
    const mockLoop = {
      async turn(sessionId, _onEvent, turnOpts) {
        const frames = store.recent(sessionId, 20);
        const userFrame = frames.find((f) => f.type === 'user');
        const txt = userFrame ? userFrame.text : '';
        if (txt.includes('FAIL_ME')) return { text: '', steps: 1, error: 'boom_subtask' };
        if (txt.includes('HANG_ME')) {
          return new Promise((resolve) => {
            turnOpts.signal.addEventListener('abort', () => resolve({ text: '', steps: 1 }), { once: true });
          });
        }
        return { text: 'summary:' + txt.slice(0, 30), steps: 1 };
      },
    };

    const runtime = createHarnessRuntime({ store, loop: mockLoop, maxSubtaskDepth: 2 });
    const rootSid = store.create(dataDir, null, { id: 'sess-root-tree' }).id;

    // 1) 成功子任务
    const subDone = await runtime.spawnSubtask({ parentSessionId: rootSid, task: '分析索引结构' });
    assert.equal(subDone.ok, true);
    assert.equal(subDone.status, 'done');
    assert.match(subDone.summary, /分析索引结构/);

    // 2) 二级孙子任务（depth = 2，合法）
    const grandChild = await runtime.spawnSubtask({ parentSessionId: subDone.sessionId, task: '校验叶子节点' });
    assert.equal(grandChild.status, 'done');
    assert.equal(grandChild.depth, 2);

    // 3) 超出深度上限（depth = 3 > maxSubtaskDepth=2）拒绝
    assert.throws(() => {
      runtime.spawnSubtask({ parentSessionId: grandChild.sessionId, task: '超深递归' });
    }, /深度上限/);

    // 4) 失败子任务
    const subFail = await runtime.spawnSubtask({ parentSessionId: rootSid, task: 'FAIL_ME 测试失败' });
    assert.equal(subFail.ok, false);
    assert.equal(subFail.status, 'failed');
    assert.match(subFail.error, /boom_subtask/);

    // 5) 后台运行 + 中止子任务
    const bg = runtime.spawnSubtask({ parentSessionId: rootSid, task: 'HANG_ME 长时间等待', background: true });
    assert.equal(bg.status, 'running');
    await new Promise((r) => setTimeout(r, 15));
    runtime.abort(bg.sessionId, 'cancel_sub');
    const subAborted = await bg.promise;
    assert.equal(subAborted.status, 'aborted');
    assert.equal(subAborted.abortReason, 'cancel_sub');

    // 验证树视图与统计
    const treeView = runtime.listSubtasks({ parentSessionId: rootSid, includeTree: true });
    assert.equal(treeView.items.length, 3);
    const doneNode = treeView.tree.find((n) => n.id === subDone.id);
    assert.equal(doneNode.children.length, 1);
    assert.equal(doneNode.children[0].id, grandChild.id);

    const runtimeView = runtime.view();
    assert.equal(runtimeView.subtasks.total, 4);
    assert.equal(runtimeView.subtasks.done, 2);
    assert.equal(runtimeView.subtasks.failed, 1);
    assert.equal(runtimeView.subtasks.aborted, 1);
  });
});

// ═══════════════════════════════════════════════════════════════════════════
// 4. dsh-external-harness 插件（把 DSH 倒反过来当插件用 + 离线 standby）
// ═══════════════════════════════════════════════════════════════════════════

describe('dsh-external-harness 反转插件架构（在线调用 + 离线 standby + 原生独立接管）', () => {
  let wsDir;
  let dshProbeServer;
  let dshOrigin;

  before(async () => {
    wsDir = makeTmpDir('soul-dsh-plugin-');
    fs.writeFileSync(path.join(wsDir, 'hello.txt'), 'native-harness-alive\n', 'utf8');

    // 模拟 DSH 本机只读 MCP 信息端点
    dshProbeServer = http.createServer((req, res) => {
      if (req.method === 'GET' && req.url === '/mcp') {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({
          server: 'dsh-mcp-hub',
          version: '2.4.0',
          tools: ['dsh_echo', 'dsh_search'],
        }));
        return;
      }
      res.writeHead(404);
      res.end();
    });
    await new Promise((resolve) => dshProbeServer.listen(0, '127.0.0.1', resolve));
    dshOrigin = 'http://127.0.0.1:' + dshProbeServer.address().port;
  });

  after(async () => {
    if (dshProbeServer) await new Promise((resolve) => dshProbeServer.close(resolve));
    cleanupDir(wsDir);
  });

  it('在线正常调用 4 大 DSH 插件工具，离线平滑切 standby 且 AgentSoul 原生工具 100% 可用', async () => {
    const registry = new ToolRegistry();
    const disposeNative = registerCoderTools(registry, { workspace: wsDir });

    // 模拟 PluginHost 上下文
    const routes = new Map();
    const pluginLogs = [];
    const pluginCtx = {
      log: (m) => pluginLogs.push(String(m)),
      registerTool: (def) => registry.register(def),
      registerRoute: (method, routePath, handler) => {
        const key = method.toUpperCase() + ' ' + routePath;
        routes.set(key, handler);
        return () => routes.delete(key);
      },
    };

    const control = new ControlHub();
    const execTrace = [];
    let mismatchNext = false;

    const dshConn = createMockBridgeConn((cmd) => {
      execTrace.push({ cap: cmd.cap, action: cmd.action, args: cmd.args });
      if (cmd.cap === 'sessions' && cmd.action === 'list') {
        return {
          ok: true,
          items: [
            { id: 'dsh-s1', title: '重构主线', workspace: os.homedir() + '/proj', sizeBytes: 4096, mtimeMs: Date.now() },
            { id: 'dsh-s2', title: '文档巡检', workspace: '/tmp/docs', sizeBytes: 1024, mtimeMs: Date.now() - 60000 },
          ],
        };
      }
      if (cmd.cap === 'session' && (cmd.action === 'followup' || cmd.action === 'steer')) {
        return {
          ok: true,
          delivered: true,
          sessionId: mismatchNext ? 'wrong-session-id' : cmd.args.sessionId,
        };
      }
      if (cmd.cap === 'context' && cmd.action === 'candidates') {
        return {
          count: 2,
          items: [
            { seq: 11, tool: 'read_file', chars: 18000, preview: 'long file dump...' },
            { seq: 24, tool: 'run_shell', chars: 12000, preview: 'build log...' },
          ],
        };
      }
      throw new Error('unexpected exec: ' + cmd.cap + '/' + cmd.action);
    });

    const plugin = createDshHarnessPlugin({
      control,
      config: { integrations: { dshBaseUrl: dshOrigin } },
    });

    assert.equal(plugin.id, DSH_PLUGIN_ID);
    assert.equal(plugin.category, 'harness');
    await plugin.activate(pluginCtx);

    // 校验 4 个 DSH 工具 + 5 个原生工具 + 状态路由已注册
    assert.equal(registry.tools.has('dsh_status'), true);
    assert.equal(registry.tools.has('dsh_sessions'), true);
    assert.equal(registry.tools.has('dsh_dispatch'), true);
    assert.equal(registry.tools.has('dsh_context_inspect'), true);
    assert.equal(routes.has('GET /api/p/dsh/status'), true);

    // 初始 DSH 未连上 → standby
    const initStatus = JSON.parse((await registry.execute('dsh_status', {})).content);
    assert.equal(initStatus.online, false);
    assert.equal(initStatus.standby, true);
    assert.equal(initStatus.hint, STANDBY_HINT);

    // 模拟 DSH 连入 ControlHub 并上报 hello + state
    control.attach(dshConn);
    dshConn.receive({
      type: 'hello',
      host: 'dsh',
      caps: ['sessions', 'session', 'context'],
      meta: { version: '2.4.0', pid: 4321, dshBaseUrl: dshOrigin },
    });
    dshConn.receive({
      type: 'state',
      sessionId: 'dsh-s1',
      sessionTitle: '重构主线',
      contextTokens: 820000,
      contextWindow: 1000000,
      turn: 9,
      step: 2,
    });

    // 1) dsh_status（含只读 MCP 探测）
    const stRes = JSON.parse((await registry.execute('dsh_status', { probeMcp: true })).content);
    assert.equal(stRes.online, true);
    assert.equal(stRes.standby, false);
    assert.equal(stRes.version, '2.4.0');
    assert.equal(stRes.context.usageRatio, 0.82);
    assert.equal(stRes.context.pressure, 'high');
    assert.equal(stRes.mcpProbe.reachable, true);
    assert.deepEqual(stRes.mcpProbe.servers, ['dsh_echo', 'dsh_search']);

    // 2) GET /api/p/dsh/status 路由校验（同时覆盖对象返回与 Node (req, res) 写响应两种分发模式）
    const routeRes = await routes.get('GET /api/p/dsh/status')({}, null);
    assert.equal(routeRes.online, true);
    assert.equal(routeRes.pluginId, DSH_PLUGIN_ID);

    let capturedStatus = null;
    let capturedBody = '';
    const mockRes = {
      writeHead(code) { capturedStatus = code; },
      end(body) { capturedBody = String(body || ''); },
    };
    await routes.get('GET /api/p/dsh/status')({}, mockRes);
    assert.equal(capturedStatus, 200);
    assert.equal(JSON.parse(capturedBody).online, true);

    // 3) dsh_sessions（含路径脱敏与 query 过滤）
    const sessRes = JSON.parse((await registry.execute('dsh_sessions', { query: '重构' })).content);
    assert.equal(sessRes.ok, true);
    assert.equal(sessRes.count, 1);
    assert.equal(sessRes.sessions[0].id, 'dsh-s1');
    assert.equal(sessRes.sessions[0].workspace.startsWith('~'), true);

    // 4) dsh_dispatch（followup + steer + 正文保密 + mismatch 校验）
    const secretPayload = 'CONFIDENTIAL_BODY_SHOULD_NOT_LEAK';
    const dispOk = JSON.parse((await registry.execute('dsh_dispatch', {
      sessionId: 'dsh-s1',
      text: secretPayload,
      mode: 'followup',
    })).content);
    assert.equal(dispOk.ok, true);
    assert.equal(dispOk.delivered, true);
    assert.equal(dispOk.sessionId, 'dsh-s1');

    const steerOk = JSON.parse((await registry.execute('dsh_dispatch', {
      sessionId: 'dsh-s1',
      text: '转向只读检查',
      mode: 'steer',
    })).content);
    assert.equal(steerOk.ok, true);
    assert.equal(steerOk.delivered, true);
    assert.equal(steerOk.mode, 'steer');

    // 验证日志和状态回执绝不含派发正文
    assert.equal(pluginLogs.join('\n').includes(secretPayload), false);
    assert.equal(JSON.stringify(plugin.meta.statusView()).includes(secretPayload), false);

    // 验证回执 sessionId 不一致时明确拒绝
    mismatchNext = true;
    const dispMismatch = JSON.parse((await registry.execute('dsh_dispatch', {
      sessionId: 'dsh-s1',
      text: 'check mismatch',
      mode: 'followup',
    })).content);
    mismatchNext = false;
    assert.equal(dispMismatch.ok, false);
    assert.equal(dispMismatch.code, 'MISMATCH');

    // 5) dsh_context_inspect（严格只读，绝不调 purge）
    const ctxInspect = JSON.parse((await registry.execute('dsh_context_inspect', { sessionId: 'dsh-s1' })).content);
    assert.equal(ctxInspect.ok, true);
    assert.equal(ctxInspect.readonly, true);
    assert.equal(ctxInspect.requiresHumanApproval, true);
    assert.equal(ctxInspect.candidatesAvailable, true);
    assert.equal(ctxInspect.candidateCount, 2);
    assert.equal(execTrace.some((e) => e.action === 'purge'), false);

    // ── 模拟 DSH 掉线：平滑切回 standby，AgentSoul 原生工具链 100% 独立正常 ──
    dshConn.close();

    const offStatus = JSON.parse((await registry.execute('dsh_status', {})).content);
    assert.equal(offStatus.online, false);
    assert.equal(offStatus.standby, true);
    assert.equal(offStatus.mode, 'standby');

    for (const [toolName, args] of [
      ['dsh_sessions', {}],
      ['dsh_dispatch', { sessionId: 'dsh-s1', text: 'hello' }],
      ['dsh_context_inspect', { sessionId: 'dsh-s1' }],
    ]) {
      const r = JSON.parse((await registry.execute(toolName, args)).content);
      assert.equal(r.ok, false, toolName + ' 离线应回 ok:false');
      assert.equal(r.standby, true, toolName + ' 离线应回 standby:true');
      assert.equal(r.hint, STANDBY_HINT);
    }

    // DSH 离线后，AgentSoul 原生 coder-tools 仍 100% 正常工作！
    const nativeRead = await registry.execute('read_file_range', { path: 'hello.txt', startLine: 1, endLine: 5 });
    assert.equal(nativeRead.ok, true);
    assert.match(JSON.parse(nativeRead.content).content, /native-harness-alive/);

    // 卸载插件：4 个 DSH 工具与路由 0 残留，原生工具不受影响
    await plugin.deactivate();
    assert.equal(registry.tools.has('dsh_status'), false);
    assert.equal(registry.tools.has('dsh_sessions'), false);
    assert.equal(registry.tools.has('dsh_dispatch'), false);
    assert.equal(registry.tools.has('dsh_context_inspect'), false);
    assert.equal(routes.has('GET /api/p/dsh/status'), false);
    assert.equal(registry.tools.has('read_file_range'), true);

    disposeNative();
    assert.equal(registry.tools.size, 0);
  });
});
