// test/v462-echo-research-wiring.test.mjs
// End-to-end verification of Wave 3 P0 & safe P1 production wiring:
//   P0-1: kernel-client.mjs lastError stickiness cleared ONLY on res.ok && body.ok !== false
//   P0-2: kernel-client.mjs batchOpenFrames (<=128, maxBytes) + tool-log-read.mjs batchReadV4LogFrames + JSONL fallback
//   P0-3: echo-hybrid-search.mjs default-OFF AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS read-only integration
//   P0-4: echo-kernel.mjs Darwin-ECHO PROPOSAL_ONLY stop-spinning when ECHO_DARWIN_APPROVAL_KEY absent
//   P1-1: echo-pulse-review.mjs + echo-query-http.mjs projectEchoPulseAtlas & resolveDurabilityOverlay (grantsPermission: false, auth intact)
//   P1-3: coding-http.mjs project-config.mjs + review-triggers.mjs routes (auth intact, no git worktrees created)
//   P1-5: open-questions-ledger.mjs buildOpenQuestionsPursuitAdvice (SUMMARY untouched) + echo-rsi-merge-gate.mjs scoreBoundedReplay guard

import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { EventEmitter } from 'node:events';
import { DatabaseSync } from 'node:sqlite';

import {
  createKernelClient,
  BATCH_OPEN_MAX_ITEMS,
} from '../src/native/kernel-client.mjs';
import {
  batchReadV4LogFrames,
  createToolLogReadDef,
} from '../src/tools/tool-log-read.mjs';
import { createHash } from 'node:crypto';
import {
  echoHybridSearch,
  isStructuralAnchorsEnabled,
} from '../src/db/echo-hybrid-search.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import {
  createPulseReview,
  buildPulseAtlasProjection,
} from '../src/memory/echo-pulse-review.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import {
  buildOpenQuestionsPursuitAdvice,
} from '../src/memory/huanqi/open-questions-ledger.mjs';
import {
  createCodingController,
  handleCodingApi,
} from '../src/harness/coding-http.mjs';
import {
  evaluateSequentialReplayGuard,
  evaluateMergeGate,
} from '../tools/echo-rsi-merge-gate.mjs';

function makeTmpDir(prefix = 'v462-wiring-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeMockRes() {
  const res = {
    statusCode: 0,
    headers: {},
    body: '',
    headersSent: false,
    setHeader(k, v) { this.headers[String(k).toLowerCase()] = v; },
    writeHead(code, hdrs = {}) {
      this.statusCode = code;
      this.headersSent = true;
      for (const [k, v] of Object.entries(hdrs)) {
        this.headers[String(k).toLowerCase()] = v;
      }
    },
    end(chunk = '') {
      if (chunk) this.body += String(chunk);
      this.headersSent = true;
    },
    json() {
      return this.body ? JSON.parse(this.body) : null;
    },
  };
  return res;
}

function makeFakeSpawn(port) {
  return () => {
    const proc = new EventEmitter();
    proc.pid = 42424;
    proc.exitCode = null;
    proc.signalCode = null;
    proc.stdout = new EventEmitter();
    proc.stderr = new EventEmitter();
    proc.stdin = Object.assign(new EventEmitter(), { end() {} });
    proc.kill = () => {
      proc.exitCode = 0;
      proc.emit('exit', 0, null);
    };
    setImmediate(() => {
      proc.stdout.emit('data', Buffer.from(`${JSON.stringify({ ready: true, port, pid: proc.pid })}\n`));
    });
    return proc;
  };
}

// ── P0-1 & P0-2: kernel-client.mjs lastError clearing + batchOpenFrames ──────
test('P0-1: lastError sticks on timeout/504/body.ok=false and clears only on HTTP 2xx with ok!==false', async () => {
  let mode = 'timeout';
  let lastBatchPayload = null;

  const server = http.createServer((req, res) => {
    if (req.url.startsWith('/kernel/health')) {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, indexBuilt: true, indexBuilding: false, sessions: 1, indexRows: 2 }));
      return;
    }
    if (req.url === '/kernel/shutdown') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true }));
      return;
    }
    if (req.url.startsWith('/kernel/search')) {
      if (mode === 'timeout') {
        setTimeout(() => {
          if (!res.writableEnded) {
            res.writeHead(200, { 'Content-Type': 'application/json' });
            res.end(JSON.stringify({ ok: true }));
          }
        }, 250);
        return;
      }
      if (mode === '504') {
        res.writeHead(504, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: 'gateway timeout' }));
        return;
      }
      if (mode === 'partial_false') {
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: 'partial error' }));
        return;
      }
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ ok: true, hits: [] }));
      return;
    }
    if (req.url === '/kernel/batch_open' && req.method === 'POST') {
      const chunks = [];
      req.on('data', (c) => chunks.push(c));
      req.on('end', () => {
        const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        lastBatchPayload = parsed;
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({
          ok: true,
          engine: 'rust-batch-open',
          requested: parsed.items.length,
          found: parsed.items.length,
          missing: 0,
          truncated: false,
          totalBytes: 128,
          results: parsed.items.map((it, index) => ({
            index,
            session_id: it.session_id || 's1',
            seq: it.seq ?? index,
            ok: true,
            found: true,
            bytes: 32,
            frame: { seq: it.seq ?? index, type: 'assistant', content: `frame-${index}` },
          })),
        }));
      });
      return;
    }
    res.writeHead(404);
    res.end();
  });

  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const { port } = server.address();
  const client = createKernelClient({
    binPath: 'fake-kernel.exe',
    spawnFn: makeFakeSpawn(port),
    keepalivePollMs: 60000,
    fastPollMs: 60000,
  });

  try {
    const started = await client.start(2000);
    assert.equal(started, true);
    assert.equal(client.status().lastError, null);
    assert.ok(client.status().lastSuccessAt > 0);
    const t0 = client.status().lastSuccessAt;

    // 1) Timeout sets lastError
    mode = 'timeout';
    const rTimeout = await client.searchAll('abc', 10, 50);
    assert.equal(rTimeout, null);
    assert.ok(client.status().lastError, 'timeout must set lastError');
    const errAfterTimeout = client.status().lastError;

    // 2) 504 must NOT clear lastError
    mode = '504';
    const r504 = await client.searchAll('abc', 10, 1000);
    assert.equal(r504.ok, false);
    assert.equal(client.status().lastError, errAfterTimeout, '504 must not clear lastError');

    // 3) HTTP 200 with body.ok === false must NOT clear lastError
    mode = 'partial_false';
    const rPartial = await client.searchAll('abc', 10, 1000);
    assert.equal(rPartial.ok, false);
    assert.equal(client.status().lastError, errAfterTimeout, 'body.ok=false must not clear lastError');

    // 4) RequestJsonWithStatus on 504/body.ok=false also must NOT clear
    const rStatusPartial = await client.requestJsonWithStatus('GET', '/kernel/search?q=abc', null, 1000);
    assert.equal(rStatusPartial.body.ok, false);
    assert.equal(client.status().lastError, errAfterTimeout, 'requestJsonWithStatus body.ok=false must not clear lastError');

    // 5) Genuine HTTP 200 with ok!==false clears lastError & updates lastSuccessAt
    mode = 'ok';
    await new Promise((r) => setTimeout(r, 10));
    const rOk = await client.searchAll('abc', 10, 1000);
    assert.equal(rOk.ok, true);
    assert.equal(client.status().lastError, null, '200 ok must clear lastError');
    assert.equal(client.status().lastErrorKind, null);
    assert.ok(client.status().lastSuccessAt >= t0);

    // P0-2: batchOpenFrames enforces <= 128 cap and maxBytes clamping
    const manyItems = Array.from({ length: BATCH_OPEN_MAX_ITEMS + 20 }, (_, i) => ({
      sessionId: 'sess-alpha',
      seq: i + 1,
    }));
    const batchRes = await client.batchOpenFrames(manyItems, { maxBytes: 99 * 1024 * 1024, timeoutMs: 2000 });
    assert.equal(batchRes.ok, true);
    assert.equal(lastBatchPayload.items.length, BATCH_OPEN_MAX_ITEMS, 'must clamp batch size to 128');
    assert.equal(lastBatchPayload.max_bytes, 8 * 1024 * 1024, 'must clamp max_bytes to hard cap 8MB');
    assert.equal(batchRes.truncated, true);
    assert.equal(batchRes.clientTruncated, true);
    assert.equal(batchRes.requestedTotal, BATCH_OPEN_MAX_ITEMS + 20);
  } finally {
    await client.stop(500);
    await new Promise((r) => server.close(r));
  }
});

test('P0-2: tool-log-read batchReadV4LogFrames uses kernel fast path and falls back to JSONL cleanly', async () => {
  const dir = makeTmpDir('v462-batch-open-');
  try {
    const sessDir = path.join(dir, 'sessions', 'sess1');
    fs.mkdirSync(sessDir, { recursive: true });
    const lines = [];
    for (let i = 1; i <= 20; i += 1) {
      lines.push(JSON.stringify({ seq: i, type: 'assistant', content: `disk-content-${i}` }));
    }
    fs.writeFileSync(path.join(sessDir, 'frames.jsonl'), `${lines.join('\n')}\n`, 'utf8');

    const ptrs = Array.from({ length: 20 }, (_, i) => `v4log:sess1#seq=${i + 1}`);

    // 1) Kernel fast path
    let kernelCalls = 0;
    let expectedKernelLen = 20;
    const mockKernel = {
      isReady: () => true,
      batchOpenFrames: async (items, opts) => {
        kernelCalls += 1;
        assert.equal(items.length, expectedKernelLen);
        assert.ok(opts.maxBytes > 0);
        return {
          ok: true,
          truncated: false,
          totalBytes: 512,
          results: items.map((it, index) => ({
            index,
            ok: true,
            found: true,
            bytes: 25,
            frame: { seq: it.seq, type: 'assistant', content: `kernel-content-${it.seq}` },
          })),
        };
      },
    };
    const fastRes = await batchReadV4LogFrames(ptrs, { kernel: mockKernel, dataDir: dir });
    assert.equal(kernelCalls, 1);
    assert.equal(fastRes.engine, 'rust-kernel-batch-open');
    assert.equal(fastRes.found, 20);
    assert.equal(fastRes.results[0].frame.content, 'kernel-content-1');

    // 2) Kernel timeout/throw falls back to JSONL transparently
    const failingKernel = {
      isReady: () => true,
      batchOpenFrames: async () => { throw new Error('timeout'); },
    };
    const fbRes = await batchReadV4LogFrames(ptrs, { kernel: failingKernel, dataDir: dir });
    assert.equal(fbRes.engine, 'jsonl-fallback');
    assert.equal(fbRes.found, 20);
    assert.equal(fbRes.results[19].frame.content, 'disk-content-20');

    // 3) maxBytes truncation enforced on JSONL fallback
    const truncRes = await batchReadV4LogFrames(ptrs, { kernel: null, dataDir: dir, maxBytes: 150 });
    assert.equal(truncRes.engine, 'jsonl-fallback');
    assert.equal(truncRes.truncated, true);
    assert.ok(truncRes.found < 20 && truncRes.found > 0);

    // 4) tool_log_read handler accepts args.ptrs fast path
    expectedKernelLen = 5;
    const def = createToolLogReadDef({ dataDir: dir, getClient: () => ({}) });
    const toolRes = await def.handler({ ptrs: ptrs.slice(0, 5) }, { kernel: mockKernel });
    assert.equal(toolRes.ok, true);
    assert.equal(toolRes.found, 5);
    assert.equal(toolRes.engine, 'rust-kernel-batch-open');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── P0-3: echo-hybrid-search.mjs structural anchors feature gate ─────────────
test('P0-3: structural anchors are OFF by default and read-only fault-isolated when ON', async () => {
  const prevEnv = process.env.AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS;
  delete process.env.AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS;
  const dir = makeTmpDir('v462-sa-');
  const metaPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: metaPath, mode: 'readwrite', migrateOnOpen: true });
  try {
    const db = store.db;
    const stamp = '2026-12-25T00:00:00.000Z';
    const sha = (s) => createHash('sha256').update(s).digest('hex');
    const sourceId = 'src-v462-sa';
    db.prepare(`INSERT INTO echo_index_sources
      (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
       summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
      VALUES (?, ?, 'v4', 'v4log', 1, 'committed', 2, '{}', 2, 0, 2, ?, 1024, ?, ?, 'test')
    `).run(sourceId, 'D:/synthetic/' + sourceId, sha(sourceId), stamp, stamp);

    const insWord = db.prepare(`INSERT INTO echo_words
      (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
      VALUES (?,?,?,?,?,?,?,?,?,?,?,?,0,?,?,?)`);
    const insFts = db.prepare('INSERT INTO echo_words_fts (rowid,search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?,?)');
    const docs = [
      '# Introduction\nWe define attention score $S = QK^T / \\sqrt{d_k}$.',
      '# Method\nUsing softmax normalization yields stable gradients for Eq. (1).',
    ];
    docs.forEach((text, i) => {
      const info = insWord.run(sourceId, i, i + 1, stamp, 's1', 'ws-test', i + 1, i + 1, `${sourceId}.jsonl`, 'assistant', 'message', text.length, text, sha(text), 'dialogue');
      insFts.run(info.lastInsertRowid, buildSearchText(text).searchText, text, sourceId, i, 's1', i + 1);
    });

    assert.equal(isStructuralAnchorsEnabled(), false);

    // OFF: zero structuralAnchors field
    const offRes = await echoHybridSearch(store, 'attention softmax', { enableVector: false });
    assert.equal(offRes.ok, true);
    assert.ok(offRes.results.length > 0, 'FTS fixture must return hits');
    assert.equal(offRes.structuralAnchors, undefined);

    // ON via env: attaches read-only structuralAnchors without dropping results
    process.env.AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS = '1';
    assert.equal(isStructuralAnchorsEnabled(), true);
    const onRes = await echoHybridSearch(store, 'attention softmax', { enableVector: false });
    assert.equal(onRes.ok, true);
    assert.equal(onRes.structuralAnchors?.enabled, true);
    assert.equal(onRes.structuralAnchors?.ok, true);
    assert.equal(onRes.structuralAnchors?.readOnly, true);
    assert.equal(onRes.results.length, offRes.results.length, 'must not drop main retrieval hits');
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 50 });
    if (prevEnv === undefined) delete process.env.AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS;
    else process.env.AGENT_SOUL_ECHO_STRUCTURAL_ANCHORS = prevEnv;
  }
});

// ── P0-4: Darwin-ECHO PROPOSAL_ONLY stop-spinning ────────────────────────────
test('P0-4: echo-kernel evolveNow returns PROPOSAL_ONLY without ECHO_DARWIN_APPROVAL_KEY', async () => {
  const prevKey = process.env.ECHO_DARWIN_APPROVAL_KEY;
  delete process.env.ECHO_DARWIN_APPROVAL_KEY;
  const dir = makeTmpDir('v462-darwin-');
  const kernel = createEchoMemoryKernel({
    dataDir: dir,
    readonly: false,
    darwin: { autoWeeklyEnabled: true },
    darwinModelDir: path.join(dir, 'nonexistent-model-dir'),
  });
  try {
    kernel.setAutoWeeklyPolicy({ enabled: true });
    const evo = await kernel.evolveNow({ generations: 2, populationSize: 4 });
    assert.equal(evo.ok, true);
    assert.equal(evo.status, 'PROPOSAL_ONLY');
    assert.equal(evo.proposalOnly, true);
    assert.equal(evo.promoted, false);
    assert.equal(evo.blockedBySyntheticGuard, false);
    assert.equal(evo.reason, 'DARWIN_APPROVAL_KEY_MISSING');

    const autoCheck = await kernel.checkAndRunDueAutoEvolution();
    assert.equal(autoCheck.triggered, false);
    assert.equal(autoCheck.status, 'PROPOSAL_ONLY');
    assert.equal(autoCheck.reason, 'DARWIN_APPROVAL_KEY_MISSING');
  } finally {
    kernel.close?.();
    fs.rmSync(dir, { recursive: true, force: true });
    if (prevKey !== undefined) process.env.ECHO_DARWIN_APPROVAL_KEY = prevKey;
  }
});

// ── P1-1: echo-pulse-review + echo-query-http 4.5.2 wiring & auth intact ─────
test('P1-1: pulse projection redacts denied items and HTTP routes keep auth & grantsPermission=false', async () => {
  // Direct projection redaction check
  const proj = buildPulseAtlasProjection([
    { id: 'p-covered', title: 'Covered Check', state: 'open', reviewed: true, lastCheck: 'covered', rev: 1, allowed: true },
    { id: 'p-public', title: 'Public Check', state: 'open', reviewed: false, lastCheck: 'unknown', rev: 1, allowed: true },
    { id: 'p-secret', title: 'Secret Private Note', state: 'open', reviewed: false, lastCheck: 'unknown', rev: 1, allowed: false },
  ]);
  assert.equal(proj.schema, 'echo-pulse-atlas/1.1');
  assert.equal(proj.coverage.displayed, 1);
  assert.equal(proj.pulseSummary.redactedReviewCount, 1);
  assert.equal(proj.pulseSummary.spilloverReviewIds.includes('p-secret'), false, 'denied id must not leak');
  assert.equal(proj.pulseSummary.failClosed, true);

  const dir = makeTmpDir('v462-pulse-http-');
  const pulseReview = createPulseReview({ dataDir: dir });
  const db = new DatabaseSync(path.join(dir, 'meta.sqlite'));
  try {
    db.exec(`
      CREATE TABLE mo_ledger (
        row_id INTEGER PRIMARY KEY AUTOINCREMENT,
        t INTEGER,
        type TEXT,
        text TEXT,
        by TEXT,
        ref TEXT,
        feel TEXT
      );
      INSERT INTO mo_ledger (t, type, text, by, ref, feel) VALUES (1000, 'fact', 'Project uses port 7310', 'user', '', '');
    `);
    pulseReview.dispatch({
      op: 'op-1',
      action: 'create',
      scope: 'release',
      title: 'Check changelog',
      checks: ['notes'],
    });

    const authToken = 'secret-test-token';
    const deps = {
      metaDbPath: path.join(dir, 'meta.sqlite'),
      echoKernel: { pulseReview },
      auth: {
        ok: (req) => req.headers?.['x-soul-token'] === authToken,
      },
    };

    // Unauthenticated pulse-review MUST stay 401
    const unauthRes = makeMockRes();
    await handleEchoQueryHttp(
      { method: 'GET', url: '/api/echo/pulse-review', headers: {} },
      unauthRes,
      deps,
    );
    assert.equal(unauthRes.statusCode, 401, 'auth must not be weakened');

    // Authenticated pulse-review includes atlasProjection
    const pulseRes = makeMockRes();
    await handleEchoQueryHttp(
      { method: 'GET', url: '/api/echo/pulse-review', headers: { 'x-soul-token': authToken } },
      pulseRes,
      deps,
    );
    assert.equal(pulseRes.statusCode, 200);
    const pulseJson = pulseRes.json();
    assert.equal(pulseJson.ok, true);
    assert.equal(pulseJson.atlasProjection?.schema, 'echo-pulse-atlas/1.1');
    assert.equal(pulseJson.atlasProjection?.coverage?.totalScope, 1);
    assert.equal(pulseJson.atlasProjection?.coverage?.supplemented, 1, 'unknown/unverified item stays gated in supplement');
    assert.equal(pulseJson.atlasProjection?.pulseSummary?.failClosed, true);

    // Authenticated topic-card includes durabilityOverlay with grantsPermission: false
    const cardRes = makeMockRes();
    await handleEchoQueryHttp(
      { method: 'GET', url: '/api/echo/topic-card?topic=infra', headers: { 'x-soul-token': authToken } },
      cardRes,
      deps,
    );
    assert.equal(cardRes.statusCode, 200);
    const cardJson = cardRes.json();
    assert.equal(cardJson.ok, true);
    assert.ok(cardJson.durabilityOverlay, 'durabilityOverlay should be present');
    assert.equal(cardJson.durabilityOverlay.grantsPermission, false, 'must never grant permission');
  } finally {
    db.close();
    pulseReview.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── P1-3: coding-http.mjs project-config & review-triggers wiring ────────────
test('P1-3: coding-http exposes project-config and review trigger evaluation without creating worktrees', async () => {
  const dir = makeTmpDir('v462-coding-');
  const repoDir = path.join(dir, 'repo');
  fs.mkdirSync(path.join(repoDir, '.agentsoul'), { recursive: true });
  fs.writeFileSync(path.join(repoDir, '.agentsoul', 'harness.json'), JSON.stringify({
    version: 1,
    coding: {
      worktrees: { enabled: false, isolation: 'disabled' },
    },
  }), 'utf8');

  const ctrl = createCodingController({
    repoRoot: repoDir,
    dataDir: dir,
    reviewExecutor: async () => ({ status: 'clean', counts: { P0: 0, P1: 0, P2: 0, P3: 0 }, findings: [] }),
  });
  const token = 'coding-tok';
  const deps = {
    controller: ctrl,
    isLoopbackReq: () => true,
    auth: { ok: (req) => req.headers?.['x-soul-token'] === token },
  };
  try {
    // 1) GET /api/coding/project-config
    const cfgRes = makeMockRes();
    await handleCodingApi(
      { method: 'GET', url: '/api/coding/project-config', headers: {} },
      cfgRes,
      new URL('http://127.0.0.1/api/coding/project-config'),
      deps,
    );
    assert.equal(cfgRes.statusCode, 200);
    const cfgJson = cfgRes.json();
    assert.equal(cfgJson.ok, true);
    assert.equal(cfgJson.exists, true);
    assert.equal(cfgJson.config.coding.worktrees.isolation, 'disabled');

    // 2) POST /api/coding/review/triggers/evaluate rejects unauthenticated
    const unauth = makeMockRes();
    await handleCodingApi(
      { method: 'POST', url: '/api/coding/review/triggers/evaluate', headers: {} },
      unauth,
      new URL('http://127.0.0.1/api/coding/review/triggers/evaluate'),
      deps,
    );
    assert.equal(unauth.statusCode, 401);

    // 3) Authenticated pre_commit trigger blocks non-blockingly and does NOT create worktree
    const mkPostReq = (url, payload) => {
      const req = new EventEmitter();
      req.method = 'POST';
      req.url = url;
      req.headers = { 'x-soul-token': token, 'content-type': 'application/json' };
      setImmediate(() => {
        req.emit('data', Buffer.from(JSON.stringify(payload)));
        req.emit('end');
      });
      return req;
    };
    const trigRes = makeMockRes();
    await handleCodingApi(
      mkPostReq('/api/coding/review/triggers/evaluate', { trigger: 'pre_commit', repo: 'repo', snapshotHash: 'abc123def456' }),
      trigRes,
      new URL('http://127.0.0.1/api/coding/review/triggers/evaluate'),
      deps,
    );
    assert.equal(trigRes.statusCode, 200);
    const trigJson = trigRes.json();
    assert.equal(trigJson.ok, true);
    assert.equal(trigJson.createsWorktree, false);
    assert.equal(trigJson.decision, 'block');
    assert.equal(fs.existsSync(path.join(dir, 'harness', 'worktrees')), false, 'must not create worktrees');

    // 4) GET /api/coding/review/triggers exposes stats
    const statsRes = makeMockRes();
    await handleCodingApi(
      { method: 'GET', url: '/api/coding/review/triggers', headers: {} },
      statsRes,
      new URL('http://127.0.0.1/api/coding/review/triggers'),
      deps,
    );
    assert.equal(statsRes.statusCode, 200);
    assert.equal(statsRes.json().ok, true);
    // Allow background pre_commit trigger job to finish before cleaning up temp repo dir on Windows
    await new Promise((r) => setTimeout(r, 150));
  } finally {
    ctrl.close?.();
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
  }
});

// ── P1-5: open-questions-pursuit & scoreBoundedReplay ────────────────────────
test('P1-5: open-questions pursuit advice never modifies SUMMARY; merge gate integrates scoreBoundedReplay', () => {
  const manifest = {
    version: 1,
    sid: 's1',
    generation: 2,
    items: [
      {
        id: 'q-high',
        status: 'open',
        budget: { remaining: 5, spent: 0.2 },
        pursuitPeriods: [{ need: 0.8, natural: 0.05, expire: 0.05, success: 0.9, saved: 5, cost: 0.5 }],
        potentialHistory: { D: [0, 2, 4], costs: [0.5, 0.5], verified: 4 },
      },
      {
        id: 'q-low',
        status: 'open',
        budget: { remaining: 0.1, spent: 5 },
        pursuitPeriods: [{ need: 0.1, natural: 0.4, expire: 0.4, success: 0.2, saved: 0.5, cost: 2 }],
      },
      {
        id: 'q-retired',
        status: 'retired',
        budget: { remaining: 10, spent: 0 },
      },
    ],
  };
  const advice = buildOpenQuestionsPursuitAdvice(manifest);
  assert.equal(advice.advisoryOnly, true);
  assert.equal(advice.modifiesSummary, false);
  assert.equal(advice.grantsPermission, false);
  assert.equal(advice.recommendations.length, 2);
  assert.equal(advice.recommendations[0].id, 'q-high');
  assert.equal(advice.recommendations[0].decision, 'pursue');
  assert.equal(advice.recommendations[0].reconciliation.settled, 3);
  assert.equal(advice.recommendations[1].id, 'q-low');
  assert.equal(advice.recommendations[1].decision, 'wait');

  // scoreBoundedReplay guard
  const weak = evaluateSequentialReplayGuard([0, 0, 0], [0.1, 0.1, 0.1]);
  assert.equal(weak.allowed, false);
  assert.equal(weak.state, 'hold');

  const base = Array(20).fill(0);
  const cand = Array(20).fill(1);
  const strong = evaluateSequentialReplayGuard(base, cand, { stake: 0.5, candidateIndex: 1, alphaBudget: 0.05 });
  assert.equal(strong.allowed, true);
  assert.equal(strong.state, 'eligible-for-sandbox');

  // Confirm evaluateMergeGate fails closed when enforceSequentialGuard=true on weak replay
  const gateFail = evaluateMergeGate({
    candidateGenome: { rrfK: 60 },
    candidateVersionId: 'v-test',
    candidateSha256: 'a'.repeat(64),
    provenance: { embedderMode: 'onnx', fixtureType: 'external_verified', modelKey: 'qwen3-0.6b', splitFingerprints: {} },
    splitData: {
      t0: '2025-01-15T00:00:00Z',
      splits: {
        dev: [{ id: 'dev-alpha-1', sessionId: 'sd1', text: 'unique dev sentence alpha one two three', timestamp: '2025-01-01T00:00:00Z' }],
        holdout: [{ id: 'hold-beta-2', sessionId: 'sh2', text: 'distinct holdout corpus beta four five six', timestamp: '2025-01-10T00:00:00Z' }],
        forward: [{ id: 'fwd-gamma-3', sessionId: 'sf3', text: 'future forward observation gamma seven eight nine', timestamp: '2025-02-01T00:00:00Z' }],
        adversarial: [{ id: 'adv-delta-4', sessionId: 'sa4', text: 'adversarial sentinel probe delta ten eleven twelve', timestamp: '2025-01-12T00:00:00Z' }],
      },
    },
    evaluations: {
      baseline: {
        dev: { score: 80, pairedScores: [80, 80, 80, 80, 80] },
        holdout: { score: 80, pairedScores: [80, 80, 80, 80, 80] },
        forward: { score: 80, pairedScores: [80, 80, 80, 80, 80] },
        adversarial: { score: 90, severeViolations: 0 },
      },
      candidate: {
        dev: { score: 82, pairedScores: [82, 82, 82, 82, 82] },
        holdout: { score: 81, pairedScores: [81, 81, 81, 81, 81] },
        forward: { score: 81, pairedScores: [81, 81, 81, 81, 81] },
        adversarial: { score: 91, severeViolations: 0 },
      },
    },
    policy: { enforceSequentialGuard: true },
  });
  assert.equal(gateFail.ok, false);
  assert.equal(gateFail.gates.sequentialReplay?.enforced, true);
  assert.equal(gateFail.gates.sequentialReplay?.passed, false);
});
