import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { EventEmitter } from 'node:events';
import { PassThrough } from 'node:stream';
import { DatabaseSync } from 'node:sqlite';

import {
  computeSourceDirSignature,
  computeSourceDirSignatureAsync,
} from '../src/organs/echo-live.mjs';
import {
  readEchoLayer,
  readArchiveLayer,
  readEchoIntegrityItem,
  readEchoIntegrityItemAsync,
  clearStatusDataCaches,
  invalidateEchoIntegrityCache,
} from '../src/web/status-data.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { createKernelClient } from '../src/native/kernel-client.mjs';
import { createDejaVuWorker as createPluginDejaVuWorker } from '../plugins/dejavu/lib/worker.mjs';
// Legacy data/plugins is an optional runtime installation, absent in
// clean public worktrees. The shipped worker is always exercised above.
const legacyWorker = new URL('../data/plugins/dejavu/lib/worker.mjs',import.meta.url);

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function measureTimerJitter(intervalMs = 10) {
  let stopped = false;
  let maxJitter = 0;
  let ticks = 0;
  let expected = performance.now() + intervalMs;
  let timer = null;

  const schedule = () => {
    if (stopped) return;
    timer = setTimeout(() => {
      if (stopped) return;
      const now = performance.now();
      const jitter = Math.max(0, now - expected);
      if (jitter > maxJitter) maxJitter = jitter;
      ticks += 1;
      expected = now + intervalMs;
      schedule();
    }, intervalMs);
    timer.unref?.();
  };
  schedule();

  return {
    stop() {
      stopped = true;
      if (timer) clearTimeout(timer);
      return { maxJitter, ticks };
    },
  };
}

test('echo-live: computeSourceDirSignatureAsync matches sync byte-for-byte on edge cases & nested dirs', async (t) => {
  const root = makeTempDir('v463-sig-edge-');
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));

  // Edge cases
  assert.equal(await computeSourceDirSignatureAsync(''), 'NONE');
  assert.equal(await computeSourceDirSignatureAsync(null), 'NONE');
  assert.equal(await computeSourceDirSignatureAsync(path.join(root, 'nope')), 'MISSING');

  const singleFile = path.join(root, 'single.txt');
  fs.writeFileSync(singleFile, 'hello-world', 'utf8');
  assert.equal(
    await computeSourceDirSignatureAsync(singleFile),
    computeSourceDirSignature(singleFile),
  );

  const emptyDir = path.join(root, 'empty-dir');
  fs.mkdirSync(emptyDir);
  assert.equal(await computeSourceDirSignatureAsync(emptyDir), 'EMPTY:0');
  assert.equal(computeSourceDirSignature(emptyDir), 'EMPTY:0');

  // Complex multi-level tree with empty dirs, skipped dirs, deep nesting
  const tree = path.join(root, 'tree');
  fs.mkdirSync(path.join(tree, 'a', 'b', 'c'), { recursive: true });
  fs.mkdirSync(path.join(tree, 'empty-sub'), { recursive: true });
  fs.mkdirSync(path.join(tree, 'node_modules', 'pkg'), { recursive: true });
  fs.mkdirSync(path.join(tree, '.git', 'objects'), { recursive: true });
  fs.mkdirSync(path.join(tree, '.cache', 'tmp'), { recursive: true });
  fs.mkdirSync(path.join(tree, 'z-dir', 'nested'), { recursive: true });

  fs.writeFileSync(path.join(tree, 'root.jsonl'), '{"a":1}\n');
  fs.writeFileSync(path.join(tree, 'a', 'f1.txt'), 'file1');
  fs.writeFileSync(path.join(tree, 'a', 'b', 'c', 'deep.txt'), 'deep-content');
  fs.writeFileSync(path.join(tree, 'node_modules', 'pkg', 'ignored.js'), 'skip');
  fs.writeFileSync(path.join(tree, '.git', 'objects', 'ignored'), 'skip');
  fs.writeFileSync(path.join(tree, '.cache', 'tmp', 'ignored'), 'skip');
  fs.writeFileSync(path.join(tree, 'z-dir', 'nested', 'last.log'), 'tail');

  const syncSig = computeSourceDirSignature(tree, { maxDepth: 6 });
  const asyncSig = await computeSourceDirSignatureAsync(tree, { maxDepth: 6, concurrency: 8, yieldMs: 2 });
  assert.equal(asyncSig, syncSig);
  assert.match(asyncSig, /^N:\d+:[0-9a-f]{24}$/);

  // maxDepth truncation parity
  const syncShallow = computeSourceDirSignature(tree, { maxDepth: 1 });
  const asyncShallow = await computeSourceDirSignatureAsync(tree, { maxDepth: 1, concurrency: 4, yieldMs: 2 });
  assert.equal(asyncShallow, syncShallow);
});

test('echo-live: computeSourceDirSignatureAsync scans thousands of entries with <40ms event-loop jitter', async (t) => {
  const root = makeTempDir('v463-sig-big-');
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));

  // Create 2,400 files across 12 subdirectories
  const subdirs = 12;
  const filesPerDir = 200;
  for (let d = 0; d < subdirs; d++) {
    const dir = path.join(root, `bucket-${String(d).padStart(2, '0')}`);
    fs.mkdirSync(dir, { recursive: true });
    for (let f = 0; f < filesPerDir; f++) {
      fs.writeFileSync(path.join(dir, `s-${String(f).padStart(4, '0')}.jsonl`), `{"i":${f}}\n`);
    }
  }

  // Let event loop & NTFS settle after synchronous fixture creation before measuring scan jitter
  await new Promise((r) => setTimeout(r, 30));

  const probe = measureTimerJitter(10);
  const asyncSig = await computeSourceDirSignatureAsync(root, { maxDepth: 6, concurrency: 32, yieldMs: 6 });
  const { maxJitter } = probe.stop();

  const syncSig = computeSourceDirSignature(root, { maxDepth: 6 });
  assert.equal(asyncSig, syncSig, 'async signature must match sync signature on large tree');
  assert.ok(maxJitter < 40, `expected event-loop setTimeout(10) max jitter < 40ms, got ${maxJitter.toFixed(2)}ms`);
});

test('status-data: async Worker SQLite stats & SWR do not block main thread', async (t) => {
  const dir = makeTempDir('v463-status-');
  t.after(() => {
    clearStatusDataCaches();
    invalidateEchoIntegrityCache();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  clearStatusDataCaches();
  invalidateEchoIntegrityCache();

  const metaPath = path.join(dir, 'meta.sqlite');
  const graphPath = path.join(dir, 'echo-graph.db');

  // Seed meta.sqlite via openMetaStore (artifacts + echo_index_sources)
  const store = openMetaStore({ path: metaPath, mode: 'readwrite' });
  store.migrate();
  const sha = '0'.repeat(64);
  store.db.exec(`
    INSERT INTO echo_index_sources (
      echo_source_id, source_path, source_version, namespace, generation, state,
      cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,
      source_sha256, source_bytes, built_at, imported_at, importer
    ) VALUES
      ('src1', '/tmp/s1', 'v10', 'v4log', 1, 'committed', 10, '{}', 1234, 56, 10, '${sha}', 100, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'test'),
      ('src2', '/tmp/s2', 'v10', 'log', 1, 'committed', 5, '{}', 766, 44, 5, '${sha}', 50, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'test');
  `);
  const rawRoot = dir.replace(/\\/g, '/');
  fs.mkdirSync(path.join(dir, 'reports'), { recursive: true });
  fs.writeFileSync(path.join(dir, 'reports', 'wave9.md'), '# Wave 9\n', 'utf8');
  store.db.exec(`
    INSERT INTO sources (source_id, kind, namespace, authority, raw_path, path_kind, created_at, updated_at)
    VALUES ('test', 'v4-mirror', 'v4log', 'mirror', '${rawRoot}', 'dir', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
  `);
  store.registerArtifact({
    sourceId: 'test',
    title: 'Wave 9 perf report',
    kind: 'report',
    status: 'draft',
    path: 'reports/wave9.md',
  });
  store.close();

  // Seed echo-graph.db
  const gDb = new DatabaseSync(graphPath);
  gDb.exec(`
    CREATE TABLE gn (id INTEGER PRIMARY KEY, label TEXT);
    CREATE TABLE ge (id INTEGER PRIMARY KEY, src INTEGER, dst INTEGER);
    INSERT INTO gn (label) VALUES ('a'), ('b'), ('c');
    INSERT INTO ge (src, dst) VALUES (1, 2), (2, 3);
  `);
  gDb.close();

  const config = { dataDir: dir, db: { path: metaPath }, soul: { root: dir } };
  const core = { pid: process.pid, startedAt: new Date().toISOString() };

  // Cold start: spawns reusable readonly SQLite Worker & returns accurate stats
  const [echoLayer, archiveLayer] = await Promise.all([
    readEchoLayer({ store: null, config, kernel: null, opts: { core, echoDbPath: metaPath, echoGraphDbPath: graphPath } }),
    readArchiveLayer({ config, persona: null, opts: { core } }),
  ]);

  assert.equal(echoLayer.data.echoAuthority.ok, true);
  assert.equal(echoLayer.data.echoAuthority.sources, 2);
  assert.equal(echoLayer.data.echoAuthority.words, 2000);
  assert.equal(echoLayer.data.echoAuthority.summaries, 100);
  assert.equal(echoLayer.data.echoGraph.ok, true);
  assert.equal(echoLayer.data.echoGraph.nodes, 3);
  assert.equal(echoLayer.data.echoGraph.edges, 2);

  const artItem = archiveLayer.items.find((x) => x.label === '产物表');
  assert.ok(artItem, 'archive layer should contain artifact ledger item');
  assert.equal(artItem.value, 1);

  // Fresh Worker query (reusing the warm Worker) must not block the event loop
  await new Promise((r) => setTimeout(r, 20));
  const probe = measureTimerJitter(10);
  const [echoFresh, archiveFresh] = await Promise.all([
    readEchoLayer({ store: null, config, kernel: null, opts: { core, echoDbPath: metaPath, echoGraphDbPath: graphPath, fresh: true } }),
    readArchiveLayer({ config, persona: null, opts: { core, fresh: true } }),
  ]);
  const { maxJitter } = probe.stop();
  assert.equal(echoFresh.data.echoAuthority.words, 2000);
  assert.equal(archiveFresh.items.find((x) => x.label === '产物表')?.value, 1);
  assert.ok(maxJitter < 150, `status-data worker reads should not block event loop (jitter=${maxJitter.toFixed(2)}ms)`);

  // Second call hits warm cache in ~0ms
  const tCache0 = performance.now();
  const echoLayerCached = await readEchoLayer({
    store: null,
    config,
    kernel: null,
    opts: { core, echoDbPath: metaPath, echoGraphDbPath: graphPath },
  });
  const cacheMs = performance.now() - tCache0;
  assert.equal(echoLayerCached.data.echoAuthority.words, 2000);
  assert.ok(cacheMs < 50, `warm cache hit should be fast, got ${cacheMs.toFixed(2)}ms`);

  // Sync readEchoIntegrityItem without dataDir returns immediately (non-blocking) & triggers worker warmup
  invalidateEchoIntegrityCache();
  const tSync0 = performance.now();
  const syncIntegrity = readEchoIntegrityItem({}, { echoDbPath: metaPath });
  const syncMs = performance.now() - tSync0;
  assert.ok(syncMs < 30, `sync readEchoIntegrityItem must not block main thread, got ${syncMs.toFixed(2)}ms`);
  assert.equal(syncIntegrity.label, 'ECHO v9 索引');

  // Async readEchoIntegrityItemAsync resolves via Worker
  const asyncIntegrity = await readEchoIntegrityItemAsync({}, { echoDbPath: metaPath, fresh: true });
  assert.equal(asyncIntegrity.label, 'ECHO v9 索引');
});

test('dejavu workers (plugins/ & data/plugins/) read meta.sqlite asynchronously via worker_threads', async (t) => {
  const dir = makeTempDir('v463-dejavu-');
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));

  const metaPath = path.join(dir, 'meta.sqlite');
  const mDb = new DatabaseSync(metaPath);
  mDb.exec(`
    CREATE TABLE echo_index_sources (echo_source_id TEXT PRIMARY KEY, namespace TEXT);
    CREATE TABLE echo_words (
      echo_source_id TEXT,
      session TEXT,
      seq INTEGER,
      t TEXT,
      role TEXT,
      text TEXT,
      content_class TEXT
    );
    INSERT INTO echo_index_sources VALUES ('s1', 'v4log');
    INSERT INTO echo_words VALUES
      ('s1', 'sess-1', 1, '2026-01-01T00:00:00Z', 'user', 'We are building a fast Rust kernel for AgentSoul.', 'dialogue'),
      ('s1', 'sess-1', 2, '2026-01-01T00:01:00Z', 'assistant', 'Great, let us keep the Node event loop zero-blocked.', 'dialogue');
  `);
  mDb.close();

  const mockEngine = {
    reload() {},
    async topCardsFor() { return []; },
    async embedCls(texts) { return texts.map(() => new Float32Array([1, 0, 0])); },
  };
  const mockLlm = {
    ready: () => false,
    async chat() { return '{}'; },
  };

  // 1. plugins/dejavu/lib/worker.mjs (has cold-start seed window)
  const dbPlugin = path.join(dir, 'dejavu-plugin.db');
  const wPlugin = createPluginDejaVuWorker({
    metaPath,
    dbPath: dbPlugin,
    engine: mockEngine,
    llm: mockLlm,
  });
  const rPlugin = await wPlugin.runOnce('test');
  assert.equal(rPlugin.ok, true);
  assert.equal(rPlugin.code, 'WATERMARK_INITIALIZED');
  assert.equal(rPlugin.watermarkRowid, 0);
  assert.equal(rPlugin.seedWindow, 2);

  // 2. Local compatibility arm, when this specific old installation exists.
  if (!fs.existsSync(legacyWorker)) {
    t.diagnostic('Optional legacy data plugin is absent. Shipped plugin verified.');
    return;
  }
  const {createDejaVuWorker:createDataDejaVuWorker}=await import(legacyWorker.href);
  const dbData = path.join(dir, 'dejavu-data.db');
  const wData = createDataDejaVuWorker({
    metaPath,
    dbPath: dbData,
    engine: mockEngine,
    llm: mockLlm,
  });
  const rData = await wData.runOnce('test');
  assert.equal(rData.ok, true);
  assert.equal(rData.code, 'WATERMARK_INITIALIZED');
  assert.equal(rData.watermarkRowid, 2);
});

test('kernel-client: status().lastPingMs initializes null and updates on health & requests', async (t) => {
  let delayMs = 0;
  const server = http.createServer((req, res) => {
    const respond = () => {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      if (req.url && req.url.startsWith('/kernel/health')) {
        res.end(JSON.stringify({ ok: true, rssMB: 12.5, indexBuilt: true, indexBuilding: false, sessions: 4, indexRows: 42 }));
      } else if (req.url && req.url.startsWith('/kernel/overview')) {
        res.end(JSON.stringify({ ok: true, sessions: 4, indexRows: 42, indexBuilt: true }));
      } else if (req.url === '/kernel/shutdown') {
        res.end(JSON.stringify({ ok: true }));
      } else {
        res.end(JSON.stringify({ ok: true }));
      }
    };
    if (delayMs > 0) setTimeout(respond, delayMs);
    else respond();
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const port = server.address().port;
  t.after(() => new Promise((resolve) => server.close(() => resolve())));

  const fakeSpawn = () => {
    const proc = new EventEmitter();
    proc.pid = 42424;
    proc.exitCode = null;
    proc.signalCode = null;
    proc.stdin = new PassThrough();
    proc.stdout = new PassThrough();
    proc.stderr = new PassThrough();
    proc.kill = () => {
      proc.exitCode = 0;
      proc.emit('exit', 0, null);
    };
    setImmediate(() => {
      proc.stdout.write(JSON.stringify({ ready: true, port, pid: 42424 }) + '\n');
    });
    return proc;
  };

  const client = createKernelClient({
    binPath: process.execPath,
    dataDir: os.tmpdir(),
    spawnFn: fakeSpawn,
    keepalivePollMs: 60000,
  });

  // Initial state: lastPingMs is null
  assert.equal(client.status().lastPingMs, null);

  const started = await client.start(3000);
  assert.equal(started, true);

  const st1 = client.status();
  assert.equal(typeof st1.lastPingMs, 'number');
  assert.ok(st1.lastPingMs >= 0, `expected non-negative lastPingMs, got ${st1.lastPingMs}`);
  assert.equal(st1.lastPingMs, Math.round(st1.lastPingMs * 100) / 100, 'lastPingMs should be rounded to 2 decimals');

  // Verify delayed request updates lastPingMs accurately
  delayMs = 20;
  const ov = await client.getOverview(false, 2000);
  assert.equal(ov.ok, true);
  const st2 = client.status();
  assert.equal(typeof st2.lastPingMs, 'number');
  assert.ok(st2.lastPingMs >= 12, `expected lastPingMs >= 12ms with 20ms server delay, got ${st2.lastPingMs}`);
  assert.equal(st2.lastPingMs, Math.round(st2.lastPingMs * 100) / 100);

  await client.stop(1000);
  assert.equal(client.status().lastPingMs, null);
});
