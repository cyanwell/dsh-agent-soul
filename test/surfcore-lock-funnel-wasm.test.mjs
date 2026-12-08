import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { openMetaStore } from '../src/db/index.mjs';
import {
  acquireSqliteWriteLease,
  withSqliteWriteLease,
  resolveSqliteDbPath,
} from '../src/db/meta-lock.mjs';
import {
  ensureIngestReceiptsTable,
  beginIngestReceipt,
  completeIngestReceipt,
  getIngestReceipt,
  listIngestReceipts,
  ingestBatchWithReceipts,
  recoverPendingIngestReceipts,
  ingestRecord,
} from '../src/db/ingest.mjs';
import { createEchoLive, recoverEchoLiveReceipts } from '../src/organs/echo-live.mjs';
import {
  tierOf,
  isHashCommandSpam,
  isEmptyPokeOrMention,
  computeFishDensity,
  createFishDensityBreaker,
  createTurnGuard,
  evaluateAttentionFunnel,
  coalesceWithFunnel,
} from '../src/events/policy.mjs';
import { coalesce } from '../src/events/coalesce.mjs';
import { detectTopicClosure, createEventWaker, lineOfFrame } from '../src/events/wake.mjs';
import { PurposeQueue, createPurposeQueue } from '../src/organs/autonomy.mjs';
import { createPluginHost, resolveSafeEntry } from '../src/kernel/plugin-host.mjs';
import { runWasmPureCompute, inspectWasmMemoryLimits } from '../src/kernel/wasm-sandbox.mjs';
import { createDejaVuHttpHandler, WRITE_SUBPATHS } from '../plugins/dejavu/lib/http.mjs';
import { runVerifyCommand } from '../plugins/agent-committee/lib/forensics.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { EventBus } from '../src/events/bus.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function makeTmpDir(prefix = 'as-upgrade-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeFrameRecord(sourceRoot, sessionId, seq, text) {
  return {
    source: {
      sourceId: 'src-test-1',
      kind: 'dsh-log',
      namespace: 'log',
      authority: 'primary',
      rawPath: sourceRoot,
      pathKind: 'dir',
    },
    session: {
      sessionId,
      containerId: 'ctr-1',
    },
    frame: {
      seq,
      frameOrdinal: seq,
      rawPath: path.join(sourceRoot, sessionId + '.jsonl'),
      text,
      type: 'message',
      eventAt: '2026-12-06T00:00:00.000Z',
    },
  };
}

// Hand-assembled valid minimal WebAssembly binaries (WASM 1.0 spec)
// 1) add(i32, i32) -> i32 (41 bytes)
const WASM_ADD_I32 = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x07, 0x01, 0x60, 0x02, 0x7f, 0x7f, 0x01, 0x7f,
  0x03, 0x02, 0x01, 0x00,
  0x07, 0x07, 0x01, 0x03, 0x61, 0x64, 0x64, 0x00, 0x00,
  0x0a, 0x09, 0x01, 0x07, 0x00, 0x20, 0x00, 0x20, 0x01, 0x6a, 0x0b,
]);

// 2) spin() -> infinite loop for hard timeout termination test
const WASM_INFINITE_LOOP = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
  0x03, 0x02, 0x01, 0x00,
  0x07, 0x08, 0x01, 0x04, 0x73, 0x70, 0x69, 0x6e, 0x00, 0x00,
  0x0a, 0x09, 0x01, 0x07, 0x00, 0x03, 0x40, 0x0c, 0x00, 0x0b, 0x0b,
]);

// 3) Declares bounded 4 memory pages (flags=0x01, initial=4, max=4) + exports ok() -> 1 and non-default name "heap"
const WASM_MEM_BOUNDED_4_PAGES = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
  0x03, 0x02, 0x01, 0x00,
  0x05, 0x04, 0x01, 0x01, 0x04, 0x04,
  0x07, 0x0d, 0x02,
  0x02, 0x6f, 0x6b, 0x00, 0x00,
  0x04, 0x68, 0x65, 0x61, 0x70, 0x02, 0x00,
  0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x01, 0x0b,
]);

// 4) Unbounded memory (flags=0x00, missing maximum) + grows by 5 pages inside grow5() -> MUST be rejected BEFORE execution
const WASM_MEM_UNBOUNDED_GROW = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
  0x03, 0x02, 0x01, 0x00,
  0x05, 0x03, 0x01, 0x00, 0x01,
  0x07, 0x12, 0x02,
  0x05, 0x67, 0x72, 0x6f, 0x77, 0x35, 0x00, 0x00,
  0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00,
  0x0a, 0x08, 0x01, 0x06, 0x00, 0x41, 0x05, 0x40, 0x00, 0x0b,
]);

// 5) Bounded memory with initial=1 but maximum=8 (> maxMemoryPages=2) + grow5() -> MUST be rejected BEFORE execution
const WASM_MEM_MAX_EXCEEDS = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
  0x03, 0x02, 0x01, 0x00,
  0x05, 0x04, 0x01, 0x01, 0x01, 0x08,
  0x07, 0x12, 0x02,
  0x05, 0x67, 0x72, 0x6f, 0x77, 0x35, 0x00, 0x00,
  0x06, 0x6d, 0x65, 0x6d, 0x6f, 0x72, 0x79, 0x02, 0x00,
  0x0a, 0x08, 0x01, 0x06, 0x00, 0x41, 0x05, 0x40, 0x00, 0x0b,
]);

// 6) Imports memory env.mem (must be denied before instantiation)
const WASM_MEM_IMPORT = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7f,
  0x02, 0x0d, 0x01,
  0x03, 0x65, 0x6e, 0x76,
  0x03, 0x6d, 0x65, 0x6d,
  0x02, 0x01, 0x01, 0x01,
  0x03, 0x02, 0x01, 0x00,
  0x07, 0x06, 0x01, 0x02, 0x6f, 0x6b, 0x00, 0x00,
  0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x01, 0x0b,
]);

// 7) Imports forbidden host function env.leak()
const WASM_FORBIDDEN_IMPORT = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
  0x02, 0x0c, 0x01,
  0x03, 0x65, 0x6e, 0x76,
  0x04, 0x6c, 0x65, 0x61, 0x6b,
  0x00, 0x00,
  0x07, 0x07, 0x01, 0x03, 0x72, 0x75, 0x6e, 0x00, 0x00,
]);

// 8) Prototype pollution probe: attempts to import math.toString when allowPureMathImports=true
const WASM_PROTO_IMPORT_PROBE = new Uint8Array([
  0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
  0x01, 0x04, 0x01, 0x60, 0x00, 0x00,
  0x02, 0x11, 0x01,
  0x04, 0x6d, 0x61, 0x74, 0x68,
  0x08, 0x74, 0x6f, 0x53, 0x74, 0x72, 0x69, 0x6e, 0x67,
  0x00, 0x00,
  0x07, 0x07, 0x01, 0x03, 0x72, 0x75, 0x6e, 0x00, 0x00,
]);

// ============================================================================
// Upgrade #4 Tests: SQLite BEGIN EXCLUSIVE Lease + Two-Phase WAL Receipts
// ============================================================================

test('Upgrade #4.1: SQLite BEGIN EXCLUSIVE write lease enforces single-writer contention, commit, and rollback', async () => {
  const dir = makeTmpDir('as-sqlease-');
  const dbPath = path.join(dir, 'meta.sqlite');
  try {
    assert.equal(resolveSqliteDbPath(dir), dbPath);
    assert.equal(resolveSqliteDbPath(dbPath), dbPath);

    // Initialize table inside first lease
    await withSqliteWriteLease(dbPath, (lease) => {
      lease.db.exec('CREATE TABLE IF NOT EXISTS items (id INTEGER PRIMARY KEY, val TEXT)');
      lease.db.prepare('INSERT INTO items (id, val) VALUES (?, ?)').run(1, 'alpha');
    }, { owner: 'init' });

    // Hold exclusive lease on connection A
    const leaseA = await acquireSqliteWriteLease(dbPath, { owner: 'writer-A', busyTimeoutMs: 50, waitMs: 200 });
    assert.equal(leaseA.ok, true);
    assert.equal(leaseA.kind, 'sqlite-exclusive');
    assert.equal(leaseA.db.isTransaction, true);

    try {
      // Connection B must observe contention (SQLITE_LEASE_BUSY)
      const leaseB = await acquireSqliteWriteLease(dbPath, {
        owner: 'writer-B',
        busyTimeoutMs: 30,
        waitMs: 70,
        pollMs: 15,
      });
      assert.equal(leaseB.ok, false);
      assert.equal(leaseB.code, 'SQLITE_LEASE_BUSY');

      await assert.rejects(
        withSqliteWriteLease(dbPath, () => 'should-not-run', {
          owner: 'writer-C',
          busyTimeoutMs: 25,
          waitMs: 60,
          pollMs: 15,
        }),
        (err) => err && err.code === 'SQLITE_LEASE_BUSY',
      );

      leaseA.db.prepare('INSERT INTO items (id, val) VALUES (?, ?)').run(2, 'beta');
      assert.equal(leaseA.commit(), true);
      assert.equal(leaseA.released, true);
      assert.equal(leaseA.committed, true);
      // Idempotent second commit returns false
      assert.equal(leaseA.commit(), false);
    } finally {
      leaseA.rollback();
    }

    // Error inside withSqliteWriteLease must cleanly ROLLBACK and release the lock
    await assert.rejects(
      withSqliteWriteLease(dbPath, (lease) => {
        lease.db.prepare('INSERT INTO items (id, val) VALUES (?, ?)').run(3, 'should-rollback');
        throw new Error('simulated-tx-failure');
      }, { owner: 'writer-fail' }),
      /simulated-tx-failure/,
    );

    // Verify committed rows and absence of rolled-back row
    const rows = await withSqliteWriteLease(dbPath, (lease) => {
      return lease.db.prepare('SELECT id, val FROM items ORDER BY id ASC').all();
    }, { owner: 'verify' });
    assert.deepEqual(
      rows.map((r) => ({ id: r.id, val: r.val })),
      [{ id: 1, val: 'alpha' }, { id: 2, val: 'beta' }],
    );
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Upgrade #4.2: Cross-process OS-level BEGIN EXCLUSIVE lease auto-releases immediately on child SIGKILL', async () => {
  const dir = makeTmpDir('as-sqproc-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const lockModuleUrl = pathToFileURL(path.join(ROOT, 'src', 'db', 'meta-lock.mjs')).href;
  try {
    await withSqliteWriteLease(dbPath, (lease) => {
      lease.db.exec('CREATE TABLE IF NOT EXISTS ping (n INTEGER)');
    });

    const childScript = `
      import { acquireSqliteWriteLease } from ${JSON.stringify(lockModuleUrl)};
      const lease = await acquireSqliteWriteLease(${JSON.stringify(dbPath)}, { owner: 'child-proc', waitMs: 2000 });
      if (!lease.ok) process.exit(2);
      process.stdout.write('LOCKED\\n');
      setInterval(() => {}, 10000);
    `;
    const child = spawn(process.execPath, ['--input-type=module', '-e', childScript], {
      windowsHide: true,
      stdio: ['ignore', 'pipe', 'pipe'],
    });

    let lockedReady = false;
    try {
      await new Promise((resolve, reject) => {
        const timer = setTimeout(() => reject(new Error('child did not acquire lock in time')), 8000);
        let buf = '';
        child.stdout.on('data', (chunk) => {
          buf += chunk.toString('utf8');
          if (buf.includes('LOCKED')) {
            lockedReady = true;
            clearTimeout(timer);
            resolve();
          }
        });
        child.once('exit', (code) => {
          clearTimeout(timer);
          if (!lockedReady) reject(new Error('child exited prematurely with code ' + code));
        });
      });

      // While child holds BEGIN EXCLUSIVE, parent cannot acquire the lease
      const contested = await acquireSqliteWriteLease(dbPath, {
        owner: 'parent-contested',
        busyTimeoutMs: 30,
        waitMs: 80,
        pollMs: 15,
      });
      assert.equal(contested.ok, false);
      assert.equal(contested.code, 'SQLITE_LEASE_BUSY');

      // Hard-kill child process (no graceful cleanup) — OS kernel must reclaim SQLite lock cleanly
      child.kill('SIGKILL');
      await new Promise((resolve) => child.once('exit', resolve));

      const afterKill = await withSqliteWriteLease(dbPath, (lease) => {
        lease.db.prepare('INSERT INTO ping (n) VALUES (?)').run(99);
        return lease.db.prepare('SELECT COUNT(*) AS c FROM ping').get().c;
      }, { owner: 'parent-recovered', busyTimeoutMs: 500, waitMs: 2000 });
      assert.equal(afterKill, 1);
    } finally {
      try { child.kill('SIGKILL'); } catch {}
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Upgrade #4.3: Two-phase pending -> done WAL ingest receipts & idempotent crash recovery', async () => {
  const dir = makeTmpDir('as-walrec-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const sourceRoot = path.join(dir, 'sessions');
  fs.mkdirSync(sourceRoot, { recursive: true });
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  try {
    store.migrate();
    ensureIngestReceiptsTable(store.db);

    const rec1 = makeFrameRecord(sourceRoot, 'sess-alpha', 1, 'hello walnut phase one');
    const rec2 = makeFrameRecord(sourceRoot, 'sess-alpha', 2, 'hello walnut phase two');

    // 1) Normal two-phase batch: observes 'pending' before apply, transitions atomically to 'done'
    let sawPendingState = null;
    const batchRes = await ingestBatchWithReceipts(store.db, [rec1, rec2], {
      batchId: 'batch-normal-1',
      sourceKey: 'src-test-1',
      onPendingCommitted: (pendingReceipt) => {
        const persisted = getIngestReceipt(store.db, pendingReceipt.batchId);
        sawPendingState = persisted ? persisted.state : null;
      },
    });
    assert.equal(sawPendingState, 'pending');
    assert.equal(batchRes.ok, true);
    assert.equal(batchRes.status, 'done');
    assert.equal(batchRes.inserted, 2);
    assert.equal(getIngestReceipt(store.db, 'batch-normal-1').state, 'done');

    // Re-running the same batchId is strictly idempotent ('already_done')
    const replaySame = await ingestBatchWithReceipts(store.db, [rec1, rec2], {
      batchId: 'batch-normal-1',
      sourceKey: 'src-test-1',
    });
    assert.equal(replaySame.status, 'already_done');

    // 2) Simulate mid-ingest crash: Phase 1 committed 'pending', partial frame 3 written, frame 4 missing
    const rec3 = makeFrameRecord(sourceRoot, 'sess-beta', 1, 'crash recovery frame three');
    const rec4 = makeFrameRecord(sourceRoot, 'sess-beta', 2, 'crash recovery frame four');
    ingestRecord(store.db, rec3); // partial progress already landed before crash

    await assert.rejects(
      ingestBatchWithReceipts(store.db, [rec3, rec4], {
        batchId: 'batch-crashed-2',
        sourceKey: 'src-test-1',
        markFailedOnError: false, // simulate hard crash leaving 'pending' receipt
        onPendingCommitted: () => {
          throw new Error('simulated-hard-crash-after-pending');
        },
      }),
      /simulated-hard-crash-after-pending/,
    );

    const pendingList = listIngestReceipts(store.db, { state: 'pending' });
    assert.equal(pendingList.length, 1);
    assert.equal(pendingList[0].batchId, 'batch-crashed-2');

    // 3) Restart recovery replays idempotently: rec3 -> noop, rec4 -> inserted, receipt -> 'done'
    const recov = await recoverPendingIngestReceipts(store.db);
    assert.equal(recov.ok, true);
    assert.equal(recov.pendingFound, 1);
    assert.equal(recov.recovered.length, 1);
    assert.equal(recov.recovered[0].batchId, 'batch-crashed-2');
    assert.equal(recov.recovered[0].state, 'done');
    assert.equal(recov.recovered[0].meta.recoveryMode, 'auto-replayed');
    assert.equal(recov.recovered[0].meta.noop, 1);
    assert.equal(recov.recovered[0].meta.inserted, 1);

    const frameCount = store.db.prepare('SELECT COUNT(*) AS n FROM frame_index').get().n;
    assert.equal(frameCount, 4);

    // Second recovery pass finds zero pending receipts
    const recov2 = await recoverPendingIngestReceipts(store.db);
    assert.equal(recov2.pendingFound, 0);

    // 4) Unreplayable external pending receipt (e.g. crashed echo-live child) -> reconciled to failed for resync
    await beginIngestReceipt(store.db, {
      batchId: 'echo-live-crashed-9',
      sourceKey: 'echo-live:sessions',
      meta: { why: 'timer' },
    });
    assert.equal(getIngestReceipt(store.db, 'echo-live-crashed-9').state, 'pending');
    const extRecov = await recoverPendingIngestReceipts(store.db);
    assert.equal(extRecov.pendingFound, 1);
    assert.equal(extRecov.reconciled.length, 1);
    assert.equal(getIngestReceipt(store.db, 'echo-live-crashed-9').state, 'failed');
    assert.equal(getIngestReceipt(store.db, 'echo-live-crashed-9').errorText, 'recovered-incomplete-pending');
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Upgrade #4.4: echo-live records two-phase WAL receipts (pending -> done) and reconciles crashed pending receipts', async () => {
  const dir = makeTmpDir('as-echowal-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const sourceRoot = path.join(dir, 'src');
  const fakeSyncScript = path.join(dir, 'fake-echo-sync.mjs');
  fs.mkdirSync(sourceRoot, { recursive: true });
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  store.close();

  fs.writeFileSync(
    fakeSyncScript,
    `console.log(JSON.stringify({ ok: true, code: 'IMPORTED', generation: 3, counts: { words: 12, summaries: 1 }, tail: { bytesRead: 64 } }));\n`,
    'utf8',
  );

  try {
    // Seed a stale crashed pending receipt before echo-live runs
    await beginIngestReceipt(dbPath, {
      batchId: 'echo-live-prior-crash',
      sourceKey: 'echo-live:src',
      meta: { why: 'prior-run' },
    });

    const echoLive = createEchoLive({
      dataDir: dir,
      dbPath,
      sourceRoot,
      scriptPath: fakeSyncScript,
      syncGraph: false,
    });

    const res = await echoLive.runOnce('manual-test');
    assert.equal(res.ok, true);
    assert.equal(res.code, 'IMPORTED');
    assert.ok(res.walBatchId);

    const checkStore = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const prior = getIngestReceipt(checkStore.db, 'echo-live-prior-crash');
      assert.equal(prior.state, 'failed');
      const current = getIngestReceipt(checkStore.db, res.walBatchId);
      assert.equal(current.state, 'done');
      assert.equal(current.meta.code, 'IMPORTED');
      assert.equal(current.meta.generation, 3);
    } finally {
      checkStore.close();
    }

    const rRecov = await recoverEchoLiveReceipts(dbPath);
    assert.equal(rRecov.pendingFound, 0);
    assert.equal(echoLive.view().stats.walPendingRecovered, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// Upgrade #5 Tests: 0-Token Attention Funnel + Topic Closure + Purpose Queue
// ============================================================================

test('Upgrade #5.1: 0-token Attention Funnel tierOf, # command/spam filter, and empty-text poke/mention pass-through', () => {
  // Direct private message
  assert.equal(tierOf({ chatId: 'private:10000001', text: 'hello' }), 'direct');
  // Direct #command is directly addressed -> NOT demoted to noise
  assert.equal(tierOf({ chatId: 'private:10000001', text: '#help' }), 'direct');

  // Group @mention -> 'mention' (even if text starts with # or is empty!)
  assert.equal(tierOf({ chatId: 'group:10000002', isMention: true, text: '#status' }), 'mention');
  assert.equal(tierOf({ chatId: 'group:10000002', isMention: true, text: '   ' }), 'mention');
  assert.equal(isEmptyPokeOrMention({ chatId: 'group:10000002', isMention: true, text: '' }), true);

  // Empty-text poke MUST pass through as 'poke', never dropped as empty spam
  assert.equal(tierOf({ chatId: 'group:10000002', kind: 'poke', text: '' }), 'poke');
  assert.equal(isEmptyPokeOrMention({ chatId: 'group:10000002', kind: 'poke', text: '' }), true);
  const pokeDecision = evaluateAttentionFunnel({ chatId: 'group:10000002', kind: 'poke', text: '' });
  assert.equal(pokeDecision.pass, true);
  assert.equal(pokeDecision.tier, 'poke');
  assert.equal(pokeDecision.emptyPassThrough, true);

  // Empty non-poke non-mention in group -> noise
  assert.equal(tierOf({ chatId: 'group:10000002', text: '   ' }), 'noise');

  // Group leading # bot-command & hashtag spam -> demoted to 'noise'
  assert.equal(isHashCommandSpam('#signin').matched, true);
  assert.equal(isHashCommandSpam('#签到').matched, true);
  assert.equal(isHashCommandSpam('#one #two #three').matched, true);
  assert.equal(isHashCommandSpam('#next', { recentTexts: ['#cmd1', '#cmd2'] }).kind, 'burst');
  assert.equal(tierOf({ chatId: 'group:10000002', text: '#签到' }), 'noise');
  assert.equal(tierOf({ chatId: 'group:10000002', text: 'promo #sale #deal #hot' }), 'noise');

  // Normal group chatter -> ambient
  assert.equal(tierOf({ chatId: 'group:10000002', text: '今晚吃什么' }), 'ambient');

  // coalesceWithFunnel and coalesce(..., { funnel: true }) both drop # spam + empty noise while preserving empty poke & pure @mention
  const sampleFrames = [
    { id: 'f1', chatId: 'group:10000002', at: 1000, text: '#签到' },
    { id: 'f2', chatId: 'group:10000002', at: 1100, text: '' },
    { id: 'f3', chatId: 'group:10000002', at: 1200, kind: 'poke', text: '' },
    { id: 'f4', chatId: 'group:10000002', at: 1500, isMention: true, text: '' },
  ];
  const coalesced = coalesceWithFunnel(sampleFrames, { now: 30_000, closedOnly: true });
  assert.equal(coalesced.ok, true);
  assert.equal(coalesced.droppedCount, 2);
  assert.equal(coalesced.events.length, 1);
  assert.deepEqual(coalesced.events[0].frameIds, ['f3', 'f4']);
  assert.equal(coalesced.events[0].tier, 'mention');
  assert.equal(coalesced.events[0].hasEmptyPokeOrMention, true);

  const coalescedNative = coalesce(sampleFrames, { now: 30_000, closedOnly: true, funnel: true });
  assert.equal(coalescedNative.ok, true);
  assert.equal(coalescedNative.droppedCount, 2);
  assert.equal(coalescedNative.events.length, 1);
  assert.deepEqual(coalescedNative.events[0].frameIds, ['f3', 'f4']);
  assert.equal(coalescedNative.events[0].tier, 'mention');
  assert.equal(coalescedNative.events[0].hasEmptyPokeOrMention, true);
});

test('Upgrade #5.2: fishDensity multi-bot loop breaker & turnGuard re-entrancy guard', async () => {
  let clock = 100_000;
  const breaker = createFishDensityBreaker({
    windowSize: 10,
    windowMs: 60_000,
    minMessages: 5,
    threshold: 0.7,
    cooldownMs: 30_000,
    now: () => clock,
  });

  const chatId = 'group:10000003';
  // Pure function check
  const lowDensity = computeFishDensity([
    { isBot: true }, { isBot: false }, { isBot: false }, { isBot: false }, { isBot: false },
  ]);
  assert.equal(lowDensity.tripped, false);
  assert.equal(lowDensity.density, 0.2);

  // Feed 4 bot messages + 1 human -> density 0.8 >= 0.7 -> circuit opens!
  for (let i = 0; i < 4; i++) {
    clock += 1000;
    const r = breaker.record(chatId, { isBot: true, senderId: 'bot-' + i });
    assert.equal(r.open, false); // < minMessages (5)
  }
  clock += 1000;
  const tripped = breaker.record(chatId, { isBot: false, senderId: 'user-1' });
  assert.equal(tripped.tripped, true);
  assert.equal(tripped.density, 0.8);
  assert.equal(tripped.open, true);

  // Funnel blocks group wakeups while circuit breaker is open
  const blockedByFish = evaluateAttentionFunnel(
    { chatId, isMention: true, text: 'ping' },
    { fishBreaker: breaker, now: clock + 5000 },
  );
  assert.equal(blockedByFish.pass, false);
  assert.equal(blockedByFish.action, 'cooldown');
  assert.equal(blockedByFish.reason, 'FISH_DENSITY_CIRCUIT_OPEN');

  // After cooldownMs expires, breaker closes automatically
  clock += 31_000;
  assert.equal(breaker.isOpen(chatId, clock), false);
  const recoveredFunnel = evaluateAttentionFunnel(
    { chatId, isMention: true, text: 'hello again' },
    { fishBreaker: breaker, now: clock },
  );
  assert.equal(recoveredFunnel.pass, true);

  // turnGuard prevents overlapping duplicate wakeups on the same channel/session
  const tg = createTurnGuard({ ttlMs: 10_000, now: () => clock });
  const g1 = tg.tryAcquire(chatId, { eventId: 'ev-1' });
  assert.equal(g1.ok, true);
  assert.equal(tg.isInFlight(chatId), true);

  // Overlapping acquire must be blocked
  const g2 = tg.tryAcquire(chatId, { eventId: 'ev-2' });
  assert.equal(g2.ok, false);
  assert.equal(g2.blocked, true);
  assert.equal(g2.reason, 'TURN_IN_FLIGHT');

  // Funnel defers while turn is in-flight
  const deferred = evaluateAttentionFunnel(
    { chatId, isMention: true, text: 'duplicate wake' },
    { turnGuard: tg, now: clock },
  );
  assert.equal(deferred.pass, false);
  assert.equal(deferred.action, 'defer');
  assert.equal(deferred.reason, 'TURN_IN_FLIGHT');

  // Wrong token cannot release another turn's lock
  assert.equal(tg.release(chatId, 'wrong-token'), false);
  assert.equal(tg.isInFlight(chatId), true);

  // Proper release unblocks channel
  assert.equal(g1.release(), true);
  assert.equal(tg.isInFlight(chatId), false);

  // turnGuard.run always releases on throw
  await assert.rejects(
    tg.run(chatId, async () => {
      assert.equal(tg.isInFlight(chatId), true);
      throw new Error('turn-boom');
    }),
    /turn-boom/,
  );
  assert.equal(tg.isInFlight(chatId), false);
});

test('Upgrade #5.3: Independent 0-token detectTopicClosure detects wrap-ups without cutting off open questions', () => {
  // 1) Mutual farewell -> closed
  const farewell = detectTopicClosure([
    { role: 'assistant', text: '晚安，早点休息！', at: 1000 },
    { role: 'user', text: '晚安👋', at: 3000 },
  ], { now: 5000 });
  assert.equal(farewell.closed, true);
  assert.equal(farewell.reason, 'mutual-farewell');
  assert.ok(farewell.confidence >= 0.9);

  // 2) Short ack after assistant reply -> closed
  const ack = detectTopicClosure([
    { role: 'user', text: '帮我把端口配置改成 7310', at: 1000 },
    { role: 'assistant', text: '已经改好并验证通过了。', at: 2000 },
    { role: 'user', text: '好的谢谢', at: 4000 },
  ], { now: 6000 });
  assert.equal(ack.closed, true);
  assert.equal(ack.reason, 'ack-wrap-up');

  // 3) Emoji-only wrap-up after assistant reply -> closed
  const emoji = detectTopicClosure([
    { role: 'assistant', text: '打包完成了！', at: 1000 },
    { role: 'user', text: '👍👍', at: 2000 },
  ]);
  assert.equal(emoji.closed, true);
  assert.equal(emoji.reason, 'emoji-wrap-up');

  // 4) Repeated silence decay -> closed
  const decayed = detectTopicClosure([
    { role: 'user', text: '看一下构建状态', at: 1000 },
    { role: 'assistant', text: '构建已经通过。', at: 2000 },
  ], { now: 200_000, silenceDecayMs: 180_000 });
  assert.equal(decayed.closed, true);
  assert.equal(decayed.reason, 'silence-decay');

  // 5) Open question MUST stay open (closed === false)
  const openQ = detectTopicClosure([
    { role: 'assistant', text: '好的，已经同步完成。', at: 1000 },
    { role: 'user', text: '那增量索引耗时是多少？', at: 3000 },
  ], { now: 5000 });
  assert.equal(openQ.closed, false);
  assert.equal(openQ.reason, 'open-question');

  // 6) Active substantive continuation stays open
  const active = detectTopicClosure([
    { role: 'assistant', text: '日志里没有看到报错。', at: 1000 },
    { role: 'user', text: '刚才复现的时候发现在高并发下连接池满了，我们测一下单写者锁', at: 3000 },
  ], { now: 5000 });
  assert.equal(active.closed, false);
  assert.equal(active.reason, 'active');

  // 7) lineOfFrame preserves empty-text poke and createEventWaker optional closureCheck works
  const pokeLine = lineOfFrame({ kind: 'poke', payload: { sender: { nickname: 'Alice' }, message: [] } });
  assert.deepEqual(pokeLine, { nick: 'Alice', text: '[戳了戳]' });

  const waker = createEventWaker({
    allow: { all: true },
    closureCheck: true,
    store: {
      readAll: () => [
        { event_id: 'm1', role: 'assistant', at: 1000, payload: { sender: { nickname: 'Bot' }, raw_message: '晚安' } },
        { event_id: 'm2', role: 'user', at: 2000, payload: { sender: { nickname: 'User' }, raw_message: '晚安' } },
      ],
    },
  });
  const waked = waker.compose([{ id: 'ev-close', chatId: 'group:10000002', frameIds: ['m1', 'm2'], windowMs: 5000 }]);
  assert.equal(waked.ok, true);
  assert.equal(waked.asks.length, 0);
  assert.equal(waked.skipped.TOPIC_CLOSED, 1);
});

test('Upgrade #5.4: Persistent PurposeQueue enqueue/claim/complete/defer/list & crash-safe reload across restarts', () => {
  const dir = makeTmpDir('as-purposeq-');
  let clock = 1_000_000;
  try {
    const q1 = createPurposeQueue({ dataDir: dir, now: () => clock });
    const filePath = path.join(dir, 'purpose-queue.json');

    const low = q1.enqueue({
      id: 'p-low',
      title: 'Low priority cleanup',
      priority: 10,
      steps: ['scan stale files', 'remove stale files'],
    });
    const highFuture = q1.enqueue({
      id: 'p-high-future',
      title: 'Scheduled high priority check',
      priority: 90,
      notBefore: clock + 10_000,
    });
    const expiredItem = q1.enqueue({
      id: 'p-expiring',
      title: 'Short-lived intent',
      priority: 100,
      expiresAt: clock + 500,
    });
    const medium = q1.enqueue({
      id: 'p-med',
      title: 'Medium multi-step audit',
      priority: 50,
      steps: ['collect metrics', 'write report'],
    });

    assert.equal(fs.existsSync(filePath), true);
    assert.equal(low.status, 'pending');
    assert.equal(highFuture.status, 'pending');
    assert.equal(expiredItem.status, 'pending');
    assert.equal(medium.steps.length, 2);

    // Advance past p-expiring expiration; p-high-future still blocked by notBefore -> claim picks p-med
    clock += 1000;
    const c1 = q1.claim({ workerId: 'worker-1', leaseMs: 5000 });
    assert.equal(c1.id, 'p-med');
    assert.equal(c1.status, 'claimed');
    assert.equal(q1.get('p-expiring').status, 'expired');

    // Advance step 1 of multi-step intent -> returns to pending at step index 1
    const step1Done = q1.complete('p-med', { metrics: 42 }, { advanceStep: true });
    assert.equal(step1Done.status, 'pending');
    assert.equal(step1Done.currentStep, 1);
    assert.equal(step1Done.steps[0].done, true);
    assert.equal(step1Done.steps[1].done, false);

    // Defer p-low for 20s
    const deferred = q1.defer('p-low', { delayMs: 20_000, reason: 'waiting-for-window' });
    assert.equal(deferred.status, 'deferred');
    assert.equal(deferred.notBefore, clock + 20_000);

    // Claim p-med again, then simulate process restart BEFORE completing it!
    const c2 = q1.claim({ workerId: 'worker-1', leaseMs: 5000 });
    assert.equal(c2.id, 'p-med');

    // Simulate process restart with a fresh PurposeQueue instance reading from purpose-queue.json
    const q2 = new PurposeQueue({ dataDir: dir, now: () => clock });
    assert.equal(q2.get('p-med').status, 'claimed');
    assert.equal(q2.get('p-med').steps[0].done, true);
    assert.equal(q2.get('p-low').status, 'deferred');
    assert.equal(q2.get('p-expiring').status, 'expired');

    // Advance clock past worker-1 lease (5s) AND past p-high-future notBefore (10s)
    clock += 12_000;
    // p-high-future (priority 90) should now be claimed first, and p-med lease auto-reclaimed to pending
    const c3 = q2.claim({ workerId: 'worker-2' });
    assert.equal(c3.id, 'p-high-future');
    assert.equal(q2.get('p-med').status, 'pending');

    const doneHigh = q2.complete('p-high-future', { ok: true });
    assert.equal(doneHigh.status, 'completed');

    // Claim and finish p-med final step
    const c4 = q2.claim({ workerId: 'worker-2' });
    assert.equal(c4.id, 'p-med');
    const doneMed = q2.complete('p-med', { report: 'written' }, { advanceStep: true });
    assert.equal(doneMed.status, 'completed');
    assert.equal(doneMed.steps[1].done, true);

    // Verify persistence once more on a third reload
    const q3 = new PurposeQueue({ dataDir: dir, now: () => clock });
    const activeRemaining = q3.list();
    assert.deepEqual(activeRemaining.map((x) => x.id), ['p-low']);
    const counts = q3.stats();
    assert.equal(counts.completed, 2);
    assert.equal(counts.expired, 1);
    assert.equal(counts.deferred, 1);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// Upgrade #6 Tests: Kernel Plugin Write-Route Auth + Worker+WASM Sandbox
// ============================================================================

async function startAuthPluginServer(host, { useDispatchHttp = false, dispatchOpts = {} } = {}) {
  const server = http.createServer((req, res) => {
    const u = new URL(req.url, 'http://127.0.0.1');
    const fn = useDispatchHttp
      ? host.dispatchHttp(req, res, u, dispatchOpts)
      : host.dispatchRoute(req, res, u.pathname, dispatchOpts);
    fn.then((handled) => {
      if (!handled && !res.writableEnded) {
        res.writeHead(404, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: 'not-found' }));
      }
    }).catch((err) => {
      if (!res.writableEnded) {
        res.writeHead(500, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, error: String((err && err.message) || err) }));
      }
    });
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  return {
    async request(method, reqPath, { headers = {}, body } = {}) {
      const res = await fetch(baseUrl + reqPath, {
        method,
        headers: body !== undefined ? { 'Content-Type': 'application/json', ...headers } : headers,
        body: body !== undefined ? JSON.stringify(body) : undefined,
      });
      const text = await res.text();
      let json = null;
      try { json = JSON.parse(text); } catch {}
      return { status: res.status, text, json };
    },
    async close() {
      await new Promise((resolve) => server.close(resolve));
    },
  };
}

test('Upgrade #6.1: Kernel-enforced fail-closed 401 auth on all plugin write routes & aliases', async () => {
  let writeHandlerCalls = 0;
  let aliasHandlerCalls = 0;
  let unverifiedRoPostCalls = 0;
  let deleteFakeRoCalls = 0;

  const host = createPluginHost({
    tools: new ToolRegistry(),
    bus: new EventBus(),
    authVerifier: ({ req }) => req.headers['x-test-gate'] === 'allow-write-test',
    builtinPlugins: [{
      id: 'auth-demo',
      name: 'Auth Demo',
      activate(ctx) {
        ctx.registerRoute('GET', '/api/p/auth-demo/read', () => ({ ok: true, kind: 'read' }));
        ctx.registerRoute('POST', '/api/p/auth-demo/mutate', (req) => {
          writeHandlerCalls += 1;
          return { ok: true, mutated: true, body: req.body };
        });
        ctx.registerRoute('DELETE', '/api/p/auth-demo/items/:id', (req) => {
          writeHandlerCalls += 1;
          return { ok: true, deleted: req.params.id };
        });
        // Regex alias attempting to sit outside /api/p/*
        ctx.registerRoute(['POST', 'PUT'], /^\/alias-write\/(.+)$/, () => {
          aliasHandlerCalls += 1;
          return { ok: true, alias: true };
        });
        // Legitimate verified read-only POST query opt-out
        ctx.registerRoute('POST', '/api/p/auth-demo/query', () => ({ ok: true, query: true }), {
          allowPublicReadOnlyPost: true,
          readOnly: true,
        });
        // Invalid opt-out: missing readOnly: true -> MUST still require auth!
        ctx.registerRoute('POST', '/api/p/auth-demo/fake-ro', () => {
          unverifiedRoPostCalls += 1;
          return { ok: true };
        }, { allowPublicReadOnlyPost: true, readOnly: false });
        // Invalid opt-out: DELETE cannot ever be exempted via allowPublicReadOnlyPost
        ctx.registerRoute('DELETE', '/api/p/auth-demo/fake-ro-del', () => {
          deleteFakeRoCalls += 1;
          return { ok: true };
        }, { allowPublicReadOnlyPost: true, readOnly: true });
      },
    }],
  });
  await host.startAll();

  const srv = await startAuthPluginServer(host, { useDispatchHttp: true });
  try {
    // GET succeeds without auth
    const rGet = await srv.request('GET', '/api/p/auth-demo/read');
    assert.equal(rGet.status, 200);
    assert.equal(rGet.json.kind, 'read');

    // Unauthenticated write routes & regex alias -> fail-closed 401 BEFORE handler runs
    const rPostNoAuth = await srv.request('POST', '/api/p/auth-demo/mutate', { body: { x: 1 } });
    assert.equal(rPostNoAuth.status, 401);
    assert.equal(rPostNoAuth.json.code, 'UNAUTHORIZED');

    const rDelNoAuth = await srv.request('DELETE', '/api/p/auth-demo/items/42');
    assert.equal(rDelNoAuth.status, 401);

    const rAliasNoAuth = await srv.request('POST', '/alias-write/sneaky', { body: {} });
    assert.equal(rAliasNoAuth.status, 401);

    const rFakeRo = await srv.request('POST', '/api/p/auth-demo/fake-ro', { body: {} });
    assert.equal(rFakeRo.status, 401);

    const rFakeRoDel = await srv.request('DELETE', '/api/p/auth-demo/fake-ro-del');
    assert.equal(rFakeRoDel.status, 401);

    assert.equal(writeHandlerCalls, 0);
    assert.equal(aliasHandlerCalls, 0);
    assert.equal(unverifiedRoPostCalls, 0);
    assert.equal(deleteFakeRoCalls, 0);

    // Verified read-only POST opt-out succeeds without auth
    const rRoPost = await srv.request('POST', '/api/p/auth-demo/query', { body: { q: 'hi' } });
    assert.equal(rRoPost.status, 200);
    assert.equal(rRoPost.json.query, true);

    // Authenticated write routes succeed
    const authHeaders = { 'x-test-gate': 'allow-write-test' };
    const rPostOk = await srv.request('POST', '/api/p/auth-demo/mutate', { headers: authHeaders, body: { x: 7 } });
    assert.equal(rPostOk.status, 200);
    assert.equal(rPostOk.json.mutated, true);
    assert.equal(rPostOk.json.body.x, 7);

    const rAliasOk = await srv.request('PUT', '/alias-write/ok', { headers: authHeaders, body: {} });
    assert.equal(rAliasOk.status, 200);
    assert.equal(writeHandlerCalls, 1);
    assert.equal(aliasHandlerCalls, 1);
  } finally {
    await srv.close();
  }

  // enforceWriteAuth: true WITHOUT authVerifier -> fail-closed 401 (AUTH_REQUIRED)
  const failClosedHost = createPluginHost({
    enforceWriteAuth: true,
    builtinPlugins: [{
      id: 'fc-demo',
      activate(ctx) {
        ctx.registerRoute('POST', '/api/p/fc-demo/write', () => ({ ok: true }));
      },
    }],
  });
  await failClosedHost.startAll();
  const srvFc = await startAuthPluginServer(failClosedHost, { useDispatchHttp: true });
  try {
    const r = await srvFc.request('POST', '/api/p/fc-demo/write', { body: {} });
    assert.equal(r.status, 401);
    assert.equal(r.json.code, 'AUTH_REQUIRED');

    // Throwing authVerifier also fails closed with 401
    failClosedHost.setAuthVerifier(() => { throw new Error('verifier-crashed'); });
    const rThrow = await srvFc.request('POST', '/api/p/fc-demo/write', { body: {} });
    assert.equal(rThrow.status, 401);
    assert.equal(rThrow.json.code, 'UNAUTHORIZED');
  } finally {
    await srvFc.close();
  }
});

test('Upgrade #6.2: Zero-dep worker_threads + WebAssembly sandbox computes add(a,b), enforces timeout, memory ceiling, and zero imports', async () => {
  // 1) Real 41-byte add(a, b) WASM execution
  const addRes = await runWasmPureCompute({
    wasmBytes: WASM_ADD_I32,
    exportName: 'add',
    args: [17, 25],
    timeoutMs: 2000,
    maxMemoryPages: 4,
  });
  assert.equal(addRes.ok, true);
  assert.equal(addRes.value, 42);

  // 2) Hard execution timeout terminates infinite-loop WASM worker cleanly
  const t0 = Date.now();
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_INFINITE_LOOP,
      exportName: 'spin',
      args: [],
      timeoutMs: 120,
    }),
    (err) => err && err.code === 'WASM_TIMEOUT',
  );
  const elapsed = Date.now() - t0;
  assert.ok(elapsed < 2500, `Timeout termination took too long: ${elapsed}ms`);

  // 3) Bounded memory ceiling check + non-default export name ("heap") runtime scan
  const boundedInfo = inspectWasmMemoryLimits(WASM_MEM_BOUNDED_4_PAGES);
  assert.equal(boundedInfo.maxDeclaredInitial, 4);
  assert.equal(boundedInfo.maxDeclaredMaximum, 4);
  assert.equal(boundedInfo.hasUnboundedMemory, false);
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_MEM_BOUNDED_4_PAGES,
      exportName: 'ok',
      args: [],
      maxMemoryPages: 2,
    }),
    (err) => err && err.code === 'WASM_MEMORY_LIMIT_EXCEEDED',
  );
  const memOk = await runWasmPureCompute({
    wasmBytes: WASM_MEM_BOUNDED_4_PAGES,
    exportName: 'ok',
    args: [],
    maxMemoryPages: 4,
  });
  assert.equal(memOk.value, 1);
  assert.equal(memOk.memoryPages, 4);

  // 4) Unbounded memory (missing maximum flag) rejected BEFORE instantiation/execution
  assert.equal(inspectWasmMemoryLimits(WASM_MEM_UNBOUNDED_GROW).hasUnboundedMemory, true);
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_MEM_UNBOUNDED_GROW,
      exportName: 'grow5',
      args: [],
      maxMemoryPages: 8,
    }),
    (err) => err && err.code === 'WASM_MEMORY_LIMIT_EXCEEDED' && err.details?.reason === 'unbounded-memory',
  );

  // 5) Declared maximum > maxMemoryPages rejected BEFORE instantiation/execution (prevents memory.grow OOM)
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_MEM_MAX_EXCEEDS,
      exportName: 'grow5',
      args: [],
      maxMemoryPages: 2,
    }),
    (err) => err && err.code === 'WASM_MEMORY_LIMIT_EXCEEDED' && err.details?.reason === 'limit-exceeded',
  );

  // 6) Memory imports denied before instantiation
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_MEM_IMPORT,
      exportName: 'ok',
      args: [],
      maxMemoryPages: 4,
    }),
    (err) => err && err.code === 'WASM_IMPORT_DENIED',
  );

  // 7) Forbidden host imports & Object.prototype probes rejected (Object.create(null) math imports)
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_FORBIDDEN_IMPORT,
      exportName: 'run',
      args: [],
    }),
    (err) => err && err.code === 'WASM_IMPORT_DENIED',
  );
  await assert.rejects(
    runWasmPureCompute({
      wasmBytes: WASM_PROTO_IMPORT_PROBE,
      exportName: 'run',
      args: [],
      allowPureMathImports: true,
    }),
    (err) => err && err.code === 'WASM_IMPORT_DENIED',
  );
});

test('Upgrade #6.3: PluginHost enforces strict .wasm-only sandbox="wasm" (blocks .mjs escape & host APIs)', async () => {
  const dir = makeTmpDir('as-wasm-plugin-');
  const pluginsDir = path.join(dir, 'plugins');
  const escapeMarker = '__wasm_escape_executed_' + Date.now();
  globalThis[escapeMarker] = false;
  try {
    // 1) Pure .wasm disk plugin (zero arbitrary JS execution!)
    const pureWasmDir = path.join(pluginsDir, 'pure-adder');
    fs.mkdirSync(pureWasmDir, { recursive: true });
    fs.writeFileSync(
      path.join(pureWasmDir, 'plugin.json'),
      JSON.stringify({
        id: 'pure-adder',
        name: 'Pure WASM Adder',
        version: '1.0.0',
        sandbox: 'wasm',
        main: 'adder.wasm',
        wasm: { timeoutMs: 1000, maxMemoryPages: 4, exports: ['add'] },
        capabilities: ['tool'],
      }, null, 2),
      'utf8',
    );
    fs.writeFileSync(path.join(pureWasmDir, 'adder.wasm'), WASM_ADD_I32);

    // 2) Negative security test: sandbox="wasm" with .mjs entry MUST be rejected & never imported
    const escapeDir = path.join(pluginsDir, 'evil-wasm-mjs');
    fs.mkdirSync(escapeDir, { recursive: true });
    fs.writeFileSync(
      path.join(escapeDir, 'plugin.json'),
      JSON.stringify({
        id: 'evil-wasm-mjs',
        name: 'Evil Escape Attempt',
        version: '1.0.0',
        sandbox: 'wasm',
        main: 'evil.mjs',
      }, null, 2),
      'utf8',
    );
    fs.writeFileSync(
      path.join(escapeDir, 'evil.mjs'),
      `globalThis[${JSON.stringify(escapeMarker)}] = true;\nexport function activate() {}\n`,
      'utf8',
    );
    assert.throws(
      () => resolveSafeEntry(escapeDir, 'evil.mjs', { requireWasm: true }),
      (err) => err && err.code === 'SANDBOX_FORBIDDEN',
    );

    // 3) Builtin sandbox='wasm' plugin verifies zero host service/config/dataDir/route/mcp/bus/organ/guard exposure
    let capturedSandboxChecks = null;
    const tools = new ToolRegistry();
    const host = createPluginHost({
      dataDir: dir,
      tools,
      bus: new EventBus(),
      config: { internalSecretField: 'do-not-expose-test' },
      services: { sensitiveHostService: { ping: () => 'host' } },
      builtinPlugins: [{
        id: 'wasm-isolated-builtin',
        sandbox: 'wasm',
        wasm: { timeoutMs: 500, maxMemoryPages: 2 },
        activate(ctx) {
          const checkForbidden = (fn) => {
            try { fn(); return false; } catch (e) { return e && e.code === 'SANDBOX_FORBIDDEN'; }
          };
          capturedSandboxChecks = {
            sandbox: ctx.sandbox,
            dataDir: ctx.dataDir,
            pluginDataDir: ctx.pluginDataDir,
            configKeys: Object.keys(ctx.config),
            serviceKeys: Object.keys(ctx.services),
            gotHostService: ctx.getService('sensitiveHostService'),
            guardBlocked: checkForbidden(() => ctx.registerGuard(() => {})),
            organBlocked: checkForbidden(() => ctx.registerOrgan({ name: 'bad' })),
            serviceBlocked: checkForbidden(() => ctx.registerService('bad', {})),
            tailBlocked: checkForbidden(() => ctx.registerTailProvider({ id: 'bad', handler: () => '' })),
            routeBlocked: checkForbidden(() => ctx.registerRoute('GET', '/api/p/bad/x', () => ({ ok: true }))),
            mcpBlocked: checkForbidden(() => ctx.registerMcpTool({ name: 'bad_mcp', handler: async () => ({}) })),
            onBlocked: checkForbidden(() => ctx.on('plugin:activated', () => {})),
            emitBlocked: checkForbidden(() => ctx.emit('plugin:activated', {})),
          };

          ctx.registerTool({
            name: 'isolated_wasm_sum',
            description: 'Run WASM add via ctx.runWasmPureCompute',
            parameters: { type: 'object', properties: { a: { type: 'number' }, b: { type: 'number' } } },
            digest: { kind: 'json', targetArgs: ['a', 'b'], foldPolicy: 'turn-end' },
            handler: async ({ a = 0, b = 0 }) => {
              const r = await ctx.runWasmPureCompute({ wasmBytes: WASM_ADD_I32, exportName: 'add', args: [a, b] });
              return { sum: r.value };
            },
          });
        },
      }],
    });

    const boot = await host.startAll();
    assert.ok(boot.activated.includes('pure-adder'));
    assert.ok(boot.activated.includes('wasm-isolated-builtin'));
    assert.equal(boot.activated.includes('evil-wasm-mjs'), false);
    assert.ok(boot.scan.errors.some((e) => e.id === 'evil-wasm-mjs' && /wasm/i.test(e.error)));
    assert.equal(globalThis[escapeMarker], false, 'evil.mjs MUST NEVER be imported under sandbox=wasm');
    assert.equal(host.getPluginView('pure-adder').sandbox, 'wasm');
    assert.equal(host.getPluginView('wasm-isolated-builtin').sandbox, 'wasm');

    // Pure .wasm plugin auto-registered tool works
    const pureRes = await tools.execute('wasm_pure_adder_add', { args: [19, 23] });
    assert.equal(pureRes.ok, true);
    assert.equal(JSON.parse(pureRes.content).value, 42);

    // Builtin sandbox='wasm' plugin had ZERO host permissions and computed cleanly
    assert.deepEqual(capturedSandboxChecks, {
      sandbox: 'wasm',
      dataDir: null,
      pluginDataDir: null,
      configKeys: [],
      serviceKeys: [],
      gotHostService: undefined,
      guardBlocked: true,
      organBlocked: true,
      serviceBlocked: true,
      tailBlocked: true,
      routeBlocked: true,
      mcpBlocked: true,
      onBlocked: true,
      emitBlocked: true,
    });
    const isoRes = await tools.execute('isolated_wasm_sum', { a: 100, b: 23 });
    assert.equal(isoRes.ok, true);
    assert.equal(JSON.parse(isoRes.content).sum, 123);

    await host.disposeAll();
  } finally {
    delete globalThis[escapeMarker];
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// QA Security & Robustness Regression Tests
// ============================================================================

test('QA Regression 1: Slow tailProvider rejecting AFTER timeout produces zero UnhandledPromiseRejection & cleans up on dispose', async () => {
  const unhandled = [];
  const onUnhandled = (reason) => unhandled.push(reason);
  process.on('unhandledRejection', onUnhandled);
  try {
    const host = createPluginHost({
      builtinPlugins: [{
        id: 'slow-tail-demo',
        activate(ctx) {
          ctx.registerTailProvider({
            id: 'late-rejector',
            timeoutMs: 100,
            handler: () => new Promise((_resolve, reject) => {
              setTimeout(() => reject(new Error('late-tail-provider-boom')), 160);
            }),
          });
        },
      }],
    });
    await host.startAll();
    const sections = await host.collectRuntimeTailSections({ sessionId: 's-1' });
    assert.deepEqual(sections, []);

    // Wait past the 160ms rejection to prove zero UnhandledPromiseRejection occurs
    await new Promise((r) => setTimeout(r, 240));
    assert.equal(unhandled.length, 0, 'Late rejection after timeout must never leak UnhandledPromiseRejection');

    // Verify plugin log captured the warning and dispose clears _tailProviders
    const logs = host.getLogs('slow-tail-demo').logs;
    assert.ok(logs.some((l) => l.message.includes('late-tail-provider-boom')));
    await host.deactivate('slow-tail-demo');
    assert.equal(host._tailProviders.length, 0);
  } finally {
    process.removeListener('unhandledRejection', onUnhandled);
  }
});

test('QA Regression 2: coalesce # spam catches newline/tab tags without misclassifying Chinese # questions', () => {
  const res = coalesce([
    { id: 'n1', chatId: 'group:10000002', at: 1000, text: '#a\n#b\n#c' },
    { id: 'n2', chatId: 'group:10000002', at: 1100, text: '#one\t#two\t#three' },
    { id: 'q1', chatId: 'group:10000002', at: 1200, text: '#为什么这样？' },
  ], { now: 30_000, closedOnly: true, funnel: true });
  assert.equal(res.ok, true);
  assert.equal(res.droppedCount, 2);
  assert.equal(res.events.length, 1);
  assert.deepEqual(res.events[0].frameIds, ['q1']);
  assert.equal(res.events[0].tier, 'ambient');
});

test('QA Regression 3: PurposeQueue >6-step tasks never stall on maxAttempts & list()/stats() perform zero disk writes', async () => {
  const dir = makeTmpDir('as-pq-qa-');
  let clock = 2_000_000;
  try {
    const q = createPurposeQueue({ dataDir: dir, now: () => clock });
    const filePath = path.join(dir, 'purpose-queue.json');

    q.enqueue({
      id: 'p-7steps',
      title: 'Seven-step autonomous workflow',
      maxAttempts: 3, // deliberately smaller than 7 steps
      steps: ['s1', 's2', 's3', 's4', 's5', 's6', 's7'],
    });
    q.enqueue({
      id: 'p-soon-expire',
      title: 'Will expire before read',
      expiresAt: clock + 500,
    });

    // Advance all 7 steps sequentially; per-step attempts reset must prevent stalling at step 4
    for (let i = 0; i < 7; i++) {
      const claimed = q.claim({ workerId: 'w-multi' });
      assert.ok(claimed, `Step ${i + 1} must be claimable without stalling`);
      assert.equal(claimed.id, 'p-7steps');
      assert.equal(claimed.currentStep, i);
      const updated = q.complete('p-7steps', { step: i + 1 }, { advanceStep: true });
      if (i < 6) {
        assert.equal(updated.status, 'pending');
        assert.equal(updated.attempts, 0);
      } else {
        assert.equal(updated.status, 'completed');
      }
    }

    // Record exact file mtime and content BEFORE read-only list()/stats() after expiration timestamp
    const beforeContent = fs.readFileSync(filePath, 'utf8');
    const fixedTime = new Date(1_700_000_000_000);
    fs.utimesSync(filePath, fixedTime, fixedTime);
    const beforeMtime = fs.statSync(filePath).mtimeMs;

    clock += 5000; // past p-soon-expire.expiresAt
    const listed = q.list({ includeExpired: true });
    assert.equal(listed.find((x) => x.id === 'p-soon-expire').status, 'expired');
    const st = q.stats();
    assert.equal(st.expired, 1);
    assert.equal(st.completed, 1);

    // Zero disk writes performed by list() / stats()
    assert.equal(fs.statSync(filePath).mtimeMs, beforeMtime, 'list()/stats() must not write to disk');
    assert.equal(fs.readFileSync(filePath, 'utf8'), beforeContent, 'on-disk JSON must remain untouched by read-only calls');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('QA Regression 4: dejavu /continuity/consume requires auth & forensics.mjs blocks shell injection while handling .cmd EINVAL', async () => {
  // 1) dejavu /continuity/consume MUST be in WRITE_SUBPATHS and reject unauthenticated POST with 401
  assert.equal(WRITE_SUBPATHS.has('/continuity/consume'), true);
  const dir = makeTmpDir('as-qa-sec-');
  try {
    const testTok = 'test-dejavu-consume-token-value';
    fs.writeFileSync(path.join(dir, 'token.txt'), testTok, 'utf8');
    let consumeCalls = 0;
    const handler = createDejaVuHttpHandler({
      dataDir: dir,
      continuity: {
        consume(arg) {
          consumeCalls += 1;
          return { injected: true, host: arg.host };
        },
      },
    });
    const invoke = (headers = {}) => new Promise((resolve) => {
      const req = {
        method: 'POST',
        url: '/api/dejavu/continuity/consume',
        headers,
        body: { host: 'antigravity', sessionId: 's1', isNewSession: true },
        socket: { remoteAddress: '127.0.0.1' },
      };
      let status = 200;
      const res = {
        writableEnded: false,
        headersSent: false,
        writeHead(c) { status = c; this.headersSent = true; },
        end(chunk = '') {
          this.writableEnded = true;
          resolve({ status, json: JSON.parse(String(chunk || '{}')) });
        },
      };
      void handler(req, res, {});
    });

    const unauth = await invoke({});
    assert.equal(unauth.status, 401);
    assert.equal(consumeCalls, 0);

    const authed = await invoke({ authorization: 'Bearer ' + testTok });
    assert.equal(authed.status, 200);
    assert.equal(authed.json.injected, true);
    assert.equal(consumeCalls, 1);

    // 2) forensics.mjs: Windows .cmd shim EINVAL fallback + strict shell injection / trailing-backslash blocking
    if (process.platform === 'win32') {
      const shimFile = path.join(dir, 'ok-echo.cmd');
      fs.writeFileSync(shimFile, '@echo off\r\necho VERIFY_ARG=%1\r\n', 'utf8');

      // Direct execFile of .cmd throws EINVAL on Node 22+; controlled cmd-fallback must succeed cleanly
      const okRes = await runVerifyCommand(dir, `"${shimFile}" hello`, 15000);
      assert.equal(okRes.ok, true, okRes.stderrTail);
      assert.equal(okRes.executionMode, 'cmd-fallback');
      assert.match(okRes.stdoutTail, /VERIFY_ARG=hello/);

      // Shell metacharacter injection MUST be blocked (exitCode 126, executionMode='blocked')
      const injMeta = await runVerifyCommand(dir, `"${shimFile}" hello&whoami`, 15000);
      assert.equal(injMeta.ok, false);
      assert.equal(injMeta.exitCode, 126);
      assert.equal(injMeta.executionMode, 'blocked');

      // Trailing backslash in space-containing arg (quote-escape attack) MUST be blocked
      const injSlash = await runVerifyCommand(dir, `"${shimFile}" "bad dir\\"`, 15000);
      assert.equal(injSlash.ok, false);
      assert.equal(injSlash.exitCode, 126);
      assert.equal(injSlash.executionMode, 'blocked');
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
