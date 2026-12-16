import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { DualFramingParser, encodeRpcFrame } from '../src/mcp/echo-standalone-server.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const BIN_PATH = path.join(REPO_ROOT, 'bin', 'echo-mcp.mjs');

class StdioMcpClient {
  constructor(args = []) {
    this.child = spawn(process.execPath, [BIN_PATH, ...args], {
      cwd: REPO_ROOT,
      stdio: ['pipe', 'pipe', 'pipe'],
      windowsHide: true,
    });
    this.parser = new DualFramingParser();
    this.stderrChunks = [];
    this.pending = new Map();
    this.nextId = 1;
    this.protocolErrors = [];
    this.framingHistory = [];

    this.child.stderr.on('data', (chunk) => {
      this.stderrChunks.push(chunk.toString('utf8'));
    });

    this.child.stdout.on('data', (chunk) => {
      const frames = this.parser.push(chunk);
      for (const frame of frames) {
        if (frame.error) {
          this.protocolErrors.push(frame.error);
          continue;
        }
        let parsed;
        try {
          parsed = JSON.parse(frame.raw);
        } catch (err) {
          this.protocolErrors.push(`Invalid JSON on stdout: ${err.message} (${frame.raw})`);
          continue;
        }
        this.framingHistory.push(frame.framing);
        const id = parsed.id;
        if (id !== undefined && this.pending.has(id)) {
          const entry = this.pending.get(id);
          this.pending.delete(id);
          clearTimeout(entry.timer);
          entry.resolve({ msg: parsed, framing: frame.framing });
        }
      }
    });
  }

  request(method, params = undefined, { framing = 'ndjson', timeoutMs = 8000 } = {}) {
    const id = this.nextId++;
    const payload = { jsonrpc: '2.0', id, method, ...(params !== undefined ? { params } : {}) };
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`RPC timeout for ${method} (id=${id}). stderr=${this.stderr()}`));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
      this.child.stdin.write(encodeRpcFrame(payload, framing));
    });
  }

  notify(method, params = undefined, { framing = 'ndjson' } = {}) {
    const payload = { jsonrpc: '2.0', method, ...(params !== undefined ? { params } : {}) };
    this.child.stdin.write(encodeRpcFrame(payload, framing));
  }

  async callTool(name, args = {}, opts = {}) {
    const { msg, framing } = await this.request('tools/call', { name, arguments: args }, opts);
    assert.equal(msg.error, undefined, `unexpected JSON-RPC error for ${name}: ${JSON.stringify(msg.error)}`);
    assert.ok(msg.result && Array.isArray(msg.result.content) && msg.result.content.length > 0);
    const text = msg.result.content[0].text;
    const data = JSON.parse(text);
    return { data, isError: Boolean(msg.result.isError), rawText: text, framing };
  }

  stderr() {
    return this.stderrChunks.join('');
  }

  async close() {
    if (this.child.exitCode !== null) return this.child.exitCode;
    return new Promise((resolve) => {
      const killTimer = setTimeout(() => {
        try { this.child.kill('SIGKILL'); } catch { /* ignore */ }
      }, 3000);
      this.child.once('exit', (code) => {
        clearTimeout(killTimer);
        resolve(code);
      });
      try { this.child.stdin.end(); } catch { /* ignore */ }
    });
  }
}

test('CLI --help, --version, and unknown argument exit code', () => {
  const ver = execFileSync(process.execPath, [BIN_PATH, '--version'], { encoding: 'utf8' }).trim();
  assert.equal(ver, 'agentsoul-echo-mcp 4.3.0');

  const help = execFileSync(process.execPath, [BIN_PATH, '--help'], { encoding: 'utf8' });
  assert.match(help, /--data-dir/);
  assert.match(help, /--read-only/);
  assert.match(help, /--enable-relational/);
  assert.match(help, /--enable-derived-clues/);

  assert.throws(
    () => execFileSync(process.execPath, [BIN_PATH, '--nonexistent-flag'], { stdio: 'pipe' }),
    (err) => err.status === 2,
  );
});

test('End-to-end stdio MCP lifecycle: handshake, dual framing, ingest, search, open, graph, bitemporal, stats, traversal guard', async () => {
  const tempDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-standalone-mcp-'));
  const client = new StdioMcpClient(['--data-dir', tempDir]);

  try {
    // 1. Handshake (NDJSON)
    const init = await client.request('initialize', {
      protocolVersion: '2024-11-05',
      capabilities: {},
      clientInfo: { name: 'test-harness', version: '1.0.0' },
    });
    assert.equal(init.framing, 'ndjson');
    assert.equal(init.msg.result.protocolVersion, '2024-11-05');
    assert.deepEqual(init.msg.result.serverInfo, { name: 'agentsoul-echo-mcp', version: '4.3.0' });
    assert.deepEqual(init.msg.result.capabilities, { tools: {} });

    client.notify('notifications/initialized');

    const pingNdjson = await client.request('ping');
    assert.deepEqual(pingNdjson.msg.result, {});

    // 2. Content-Length framing (mirrors caller framing, handles UTF-8 multibyte lengths)
    const pingCl = await client.request('ping', undefined, { framing: 'content-length' });
    assert.equal(pingCl.framing, 'content-length');
    assert.deepEqual(pingCl.msg.result, {});

    // 3. tools/list
    const listRes = await client.request('tools/list');
    const toolNames = listRes.msg.result.tools.map((t) => t.name).sort();
    assert.deepEqual(toolNames, [
      'echo_bitemporal_resolve',
      'echo_graph_neighbors',
      'echo_ingest',
      'echo_open',
      'echo_search',
      'echo_stats',
    ]);

    // 4. echo_ingest (including multibyte Chinese over Content-Length framing & historical_bridge edge)
    const ing1 = await client.callTool(
      'echo_ingest',
      {
        sourceId: 'proj-alpha',
        sessionId: 'sess-001',
        seq: 1,
        role: 'user',
        text: '我们决定使用 QuasarKernel 引擎处理流式索引，默认端口为 9401。',
        eventTime: '2026-01-10T00:00:00.000Z',
        validFrom: '2026-01-10T00:00:00.000Z',
        validUntil: '2026-03-01T00:00:00.000Z',
        governanceVersion: 1,
      },
      { framing: 'content-length' },
    );
    assert.equal(ing1.framing, 'content-length');
    assert.equal(ing1.isError, false);
    assert.equal(ing1.data.ok, true);
    assert.equal(ing1.data.ptr, 'log:sess-001#seq=1');

    const ing2 = await client.callTool('echo_ingest', {
      sourceId: 'proj-alpha',
      sessionId: 'sess-001',
      seq: 2,
      role: 'assistant',
      text: '已确认：QuasarKernel 升级至 v2 后，默认端口切换为 9402 并启用严格门牌校验。',
      eventTime: '2026-03-01T00:00:00.000Z',
      validFrom: '2026-03-01T00:00:00.000Z',
      governanceVersion: 2,
      bridgeToPtrs: [{ toPtr: 'log:sess-001#seq=1', edgeKind: 'historical_bridge', weight: 0.85 }],
    });
    assert.equal(ing2.isError, false);
    assert.equal(ing2.data.ptr, 'log:sess-001#seq=2');
    assert.equal(ing2.data.bridgesUpserted, 1);

    const ing3 = await client.callTool('echo_ingest', {
      sourceId: 'proj-alpha',
      sessionId: 'sess-001',
      seq: 3,
      role: 'user',
      text: '后续补充：所有外部客户端通过 stdio 连接 QuasarKernel 检索服务。',
      eventTime: '2026-03-05T00:00:00.000Z',
      validFrom: '2026-03-05T00:00:00.000Z',
      governanceVersion: 2,
    });
    assert.equal(ing3.isError, false);

    // 5. echo_search (standard + relational + bitemporal slice)
    const searchAll = await client.callTool('echo_search', {
      query: 'QuasarKernel 端口',
      topK: 5,
      sourceId: 'proj-alpha',
      enableRelational: true,
    });
    assert.equal(searchAll.isError, false);
    assert.equal(searchAll.data.ok, true);
    assert.ok(searchAll.data.results.length >= 2);
    assert.ok(typeof searchAll.data.cragState === 'string' && searchAll.data.cragState.length > 0);
    assert.ok(Array.isArray(searchAll.data.conflicts));
    assert.ok(searchAll.data.results.some((r) => r.ptr === 'log:sess-001#seq=2'));

    // Bitemporal slice at Feb 2026 with governanceVersion=1 -> only seq=1 is visible
    const searchFeb = await client.callTool('echo_search', {
      query: 'QuasarKernel 端口',
      topK: 5,
      sourceId: 'proj-alpha',
      validAt: '2026-02-01T00:00:00.000Z',
      governanceVersion: 1,
    });
    assert.equal(searchFeb.isError, false);
    assert.deepEqual(searchFeb.data.results.map((r) => r.ptr), ['log:sess-001#seq=1']);

    // Bitemporal slice before any record existed -> ABSTAIN_NO_EVIDENCE
    const searchEmptyCut = await client.callTool('echo_search', {
      query: 'QuasarKernel 端口',
      validAt: '2025-01-01T00:00:00.000Z',
    });
    assert.equal(searchEmptyCut.isError, false);
    assert.equal(searchEmptyCut.data.cragState, 'ABSTAIN_NO_EVIDENCE');
    assert.equal(searchEmptyCut.data.results.length, 0);

    // 6. echo_open (exact retrieval + surrounding session window)
    const openRes = await client.callTool('echo_open', {
      ptr: 'log:sess-001#seq=2',
      windowBefore: 1,
      windowAfter: 1,
    });
    assert.equal(openRes.isError, false);
    assert.equal(openRes.data.ptr, 'log:sess-001#seq=2');
    assert.match(openRes.data.text, /9402/);
    assert.equal(openRes.data.contextBefore.length, 1);
    assert.equal(openRes.data.contextBefore[0].ptr, 'log:sess-001#seq=1');
    assert.equal(openRes.data.contextAfter.length, 1);
    assert.equal(openRes.data.contextAfter[0].ptr, 'log:sess-001#seq=3');
    assert.equal(openRes.data.temporal.governanceVersion, 2);

    // 7. echo_graph_neighbors (historical_bridge + adjacent topology, zero host path leakage)
    const neighbors = await client.callTool('echo_graph_neighbors', {
      ptr: 'log:sess-001#seq=2',
    });
    assert.equal(neighbors.isError, false);
    assert.equal(neighbors.data.historicalBridges.length, 1);
    assert.equal(neighbors.data.historicalBridges[0].fromPtr, 'log:sess-001#seq=2');
    assert.equal(neighbors.data.historicalBridges[0].toPtr, 'log:sess-001#seq=1');
    assert.ok(neighbors.data.graphEdges.some((e) => e.kind === 'adjacent'));
    assert.equal(neighbors.rawText.includes(tempDir), false);

    // 8. echo_bitemporal_resolve (resolved supersession, unresolved conflict, abstain)
    const resolvedSup = await client.callTool('echo_bitemporal_resolve', {
      candidates: [
        {
          id: 'fact-old',
          ptr: 'log:sess-001#seq=1',
          echoSourceId: 'proj-alpha',
          claimKey: 'quasar_port',
          claimValue: '9401',
          validFrom: '2026-01-10T00:00:00.000Z',
          knownAt: '2026-01-10T00:00:00.000Z',
          governanceVersion: 1,
        },
        {
          id: 'fact-new',
          ptr: 'log:sess-001#seq=2',
          echoSourceId: 'proj-alpha',
          claimKey: 'quasar_port',
          claimValue: '9402',
          validFrom: '2026-03-01T00:00:00.000Z',
          knownAt: '2026-03-01T00:00:00.000Z',
          governanceVersion: 2,
        },
      ],
      edges: [
        {
          kind: 'supersedes',
          echoSourceId: 'proj-alpha',
          newId: 'fact-new',
          oldId: 'fact-old',
          validFrom: '2026-03-01T00:00:00.000Z',
          knownAt: '2026-03-01T00:00:00.000Z',
          governanceVersion: 2,
        },
      ],
      validAt: '2026-04-01T00:00:00.000Z',
      knownAt: '2026-04-01T00:00:00.000Z',
      governanceVersion: 2,
    });
    assert.equal(resolvedSup.isError, false);
    assert.equal(resolvedSup.data.state, 'EVIDENCE_RESOLVED');
    assert.deepEqual(resolvedSup.data.evidence.map((e) => e.id), ['fact-new']);
    assert.deepEqual(resolvedSup.data.superseded.map((e) => e.id), ['fact-old']);

    const unresolvedConflict = await client.callTool('echo_bitemporal_resolve', {
      candidates: [
        {
          id: 'c1',
          echoSourceId: 'proj-alpha',
          claimKey: 'deploy_mode',
          claimValue: 'standalone',
          validFrom: '2026-03-01T00:00:00.000Z',
          knownAt: '2026-03-01T00:00:00.000Z',
          governanceVersion: 1,
        },
        {
          id: 'c2',
          echoSourceId: 'proj-alpha',
          claimKey: 'deploy_mode',
          claimValue: 'daemon',
          validFrom: '2026-03-01T00:00:00.000Z',
          knownAt: '2026-03-01T00:00:00.000Z',
          governanceVersion: 1,
        },
      ],
      validAt: '2026-04-01T00:00:00.000Z',
      knownAt: '2026-04-01T00:00:00.000Z',
      governanceVersion: 1,
    });
    assert.equal(unresolvedConflict.isError, false);
    assert.equal(unresolvedConflict.data.state, 'CONFLICT_UNRESOLVED');
    assert.equal(unresolvedConflict.data.conflicts.length, 1);

    // 9. echo_stats (accurate counts, zero host path leakage)
    const statsRes = await client.callTool('echo_stats', {});
    assert.equal(statsRes.isError, false);
    assert.equal(statsRes.data.protocolVersion, '2024-11-05');
    assert.equal(statsRes.data.readOnly, false);
    assert.equal(statsRes.data.counts.slices, 3);
    assert.equal(statsRes.data.counts.sources, 1);
    assert.equal(statsRes.data.counts.historicalBridgeEdges, 1);
    assert.equal(statsRes.rawText.includes(tempDir), false);

    // 10. Strict pointer traversal / whitelist guard
    const maliciousPtrs = [
      'log:../secret#seq=1',
      'log:sess/../../etc/passwd#seq=0',
      'log:sess\\..\\win#seq=1',
      'file:///etc/passwd',
      'log:sess-001#seq=01',
      'evil:sess-001#seq=1',
      'idx:../bad',
      'log:sess-001#seq=-1',
    ];
    for (const badPtr of maliciousPtrs) {
      const openBad = await client.callTool('echo_open', { ptr: badPtr });
      assert.equal(openBad.isError, true, `expected echo_open to reject ${badPtr}`);
      assert.equal(openBad.data.code, 'PTR_INVALID');

      const graphBad = await client.callTool('echo_graph_neighbors', { ptr: badPtr });
      assert.equal(graphBad.isError, true, `expected echo_graph_neighbors to reject ${badPtr}`);
      assert.equal(graphBad.data.code, 'PTR_INVALID');
    }

    // 11. Zero stdout pollution check
    assert.deepEqual(client.protocolErrors, []);
    assert.match(client.stderr(), /\[agentsoul-echo-mcp\] ready/);

    const exitCode = await client.close();
    assert.equal(exitCode, 0);

    // 12. Re-open same data-dir in --read-only mode with relational + derived-clues flags
    const roClient = new StdioMcpClient([
      '--data-dir',
      tempDir,
      '--read-only',
      '--enable-relational',
      '--enable-derived-clues',
    ]);
    try {
      const roInit = await roClient.request('initialize', { protocolVersion: '2024-11-05' });
      assert.equal(roInit.msg.result.serverInfo.name, 'agentsoul-echo-mcp');

      // Write rejected cleanly
      const roWrite = await roClient.callTool('echo_ingest', {
        sourceId: 'proj-alpha',
        sessionId: 'sess-001',
        seq: 99,
        role: 'user',
        text: 'Attempted write in read-only mode',
      });
      assert.equal(roWrite.isError, true);
      assert.equal(roWrite.data.code, 'READ_ONLY_MODE');

      // Reads continue to work in read-only mode
      const roSearch = await roClient.callTool('echo_search', { query: 'QuasarKernel 9402' });
      assert.equal(roSearch.isError, false);
      assert.ok(roSearch.data.results.some((r) => r.ptr === 'log:sess-001#seq=2'));
      assert.equal(roSearch.data.relationalEnabled, true);
      assert.equal(roSearch.data.derivedCluesEnabled, true);

      const roOpen = await roClient.callTool('echo_open', { ptr: 'log:sess-001#seq=2' });
      assert.equal(roOpen.isError, false);
      assert.match(roOpen.data.text, /9402/);

      const roStats = await roClient.callTool('echo_stats', {});
      assert.equal(roStats.isError, false);
      assert.equal(roStats.data.readOnly, true);
      assert.equal(roStats.data.flags.enableRelational, true);
      assert.equal(roStats.data.flags.enableDerivedClues, true);
      assert.equal(roStats.data.counts.slices, 3);
      assert.deepEqual(roClient.protocolErrors, []);

      const roExit = await roClient.close();
      assert.equal(roExit, 0);
    } finally {
      await roClient.close();
    }
  } finally {
    await client.close();
    fs.rmSync(tempDir, { recursive: true, force: true });
  }
});

test('--read-only mode against a non-existent directory does not create files or directories', async () => {
  const missingDir = path.join(os.tmpdir(), `echo-ro-missing-${Date.now()}-${Math.random().toString(36).slice(2)}`);
  const client = new StdioMcpClient(['--data-dir', missingDir, '--read-only']);
  try {
    await client.request('initialize', { protocolVersion: '2024-11-05' });
    const stats = await client.callTool('echo_stats', {});
    assert.equal(stats.isError, false);
    assert.equal(stats.data.readOnly, true);
    assert.equal(stats.data.dbReady, false);
    assert.equal(stats.data.counts.slices, 0);

    const search = await client.callTool('echo_search', { query: 'anything' });
    assert.equal(search.isError, false);
    assert.equal(search.data.cragState, 'ABSTAIN_NO_EVIDENCE');
    assert.equal(fs.existsSync(missingDir), false);
  } finally {
    await client.close();
    if (fs.existsSync(missingDir)) fs.rmSync(missingDir, { recursive: true, force: true });
  }
});
