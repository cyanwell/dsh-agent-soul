import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { createKernelClient, findKernelBinary } from '../src/native/kernel-client.mjs';
import {
  readActiveWater,
  readArchiveLayer,
  readCore,
  clearStatusDataCaches,
} from '../src/web/status-data.mjs';
import {
  HARNESS_REGISTRY,
  listHarnesses,
  getHarnessesOverview,
  refreshAllHarnessesDetectionAsync,
  clearHarnessDetectCache,
  DETECT_CACHE_TTL_MS,
} from '../src/adapters/harnesses.mjs';
import {
  MIGRATIONS,
  SCHEMA_VERSION,
  migrationDigest,
  isAcceptedMigrationChecksum,
  migrate,
  CODES,
} from '../src/db/index.mjs';
import { openDatabase, configureConnection } from '../src/db/engine.mjs';
import { createServer } from '../src/web/server.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function requireKernelBinary(t) {
  const bin = findKernelBinary({ root: REPO_ROOT });
  if (bin) return bin;
  if (process.env.AGENT_SOUL_ALLOW_RUST_SKIP === '1') {
    t.skip('AGENT_SOUL_ALLOW_RUST_SKIP=1: agent-soul-kernel binary not found');
    return null;
  }
  assert.fail('agent-soul-kernel binary not found via findKernelBinary({ root: REPO_ROOT })');
}

function rawHttp(port, method, reqPath, headers = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      agent: false,
      headers: { Host: `127.0.0.1:${port}`, ...headers },
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const raw = Buffer.concat(chunks);
        resolve({
          status: res.statusCode,
          headers: res.headers,
          raw,
          body: raw.toString('utf8'),
        });
      });
    });
    req.on('error', reject);
    req.end();
  });
}

// ── 1. store.rs: zero `420` estimation + exact line count via live Rust kernel ──

test('v1.5.0 [1]: store.rs has zero bytes/420 estimation and live kernel returns exact lines', async (t) => {
  const storeRs = fs.readFileSync(
    path.join(REPO_ROOT, 'native', 'agent-soul-kernel', 'src', 'store.rs'),
    'utf8',
  );
  assert.equal(storeRs.includes('420'), false, 'store.rs must have zero occurrences of 420');

  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v15-exact-lines-'));
  try {
    const s1 = path.join(dir, 'sessions', 's_one_no_nl');
    const s5 = path.join(dir, 'sessions', 's_five');
    const s137 = path.join(dir, 'sessions', 's_137_uneven');
    fs.mkdirSync(s1, { recursive: true });
    fs.mkdirSync(s5, { recursive: true });
    fs.mkdirSync(s137, { recursive: true });

    // 1 line without trailing newline
    fs.writeFileSync(
      path.join(s1, 'frames.jsonl'),
      JSON.stringify({ seq: 0, t: 1700000100000, type: 'session', id: 's_one_no_nl', cwd: '/ws', persona: 'p' }),
      'utf8',
    );

    // 5 short lines with trailing newline
    const fiveLines = [
      JSON.stringify({ seq: 0, t: 1700000200000, type: 'session', id: 's_five' }),
      JSON.stringify({ seq: 1, type: 'user', text: 'a' }),
      JSON.stringify({ seq: 2, type: 'assistant', text: 'b' }),
      JSON.stringify({ seq: 3, type: 'user', text: 'c' }),
      JSON.stringify({ seq: 4, type: 'assistant', text: 'd' }),
    ].join('\n') + '\n';
    fs.writeFileSync(path.join(s5, 'frames.jsonl'), fiveLines, 'utf8');

    // 137 uneven lines including two >70KB lines (bytes/420 would estimate ~350+ lines)
    const uneven = [JSON.stringify({ seq: 0, t: 1700000300000, type: 'session', id: 's_137_uneven' })];
    const huge = 'X'.repeat(72000);
    for (let i = 1; i < 137; i++) {
      uneven.push(JSON.stringify({ seq: i, type: 'user', text: (i === 15 || i === 100) ? huge : String(i) }));
    }
    fs.writeFileSync(path.join(s137, 'frames.jsonl'), uneven.join('\n'), 'utf8'); // no trailing \n

    const kernel = createKernelClient({ binPath: bin, dataDir: dir });
    try {
      assert.equal(await kernel.start(5000), true);
      const res = await kernel.listSessions({ fresh: true });
      assert.equal(res.ok, true);
      assert.equal(res.engine, 'rust');
      const byId = new Map(res.sessions.map((s) => [s.id, s]));
      assert.equal(byId.get('s_one_no_nl').lines, 1);
      assert.equal(byId.get('s_five').lines, 5);
      assert.equal(byId.get('s_137_uneven').lines, 137);
      assert.ok(byId.get('s_137_uneven').bytes > 140000);
    } finally {
      await kernel.stop();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── 2. Rust Kernel v0.4.0 /kernel/fs/sweep-stats + async status-data & harnesses TTL cache ──

test('v1.5.0 [2a]: Rust kernel POST /kernel/fs/sweep-stats concurrent scan + path security checks', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v15-fs-sweep-'));
  const d1 = path.join(dir, 'dir1');
  const d2 = path.join(dir, 'dir2');
  const missing = path.join(dir, 'nonexistent');
  fs.mkdirSync(d1, { recursive: true });
  fs.mkdirSync(d2, { recursive: true });
  fs.writeFileSync(path.join(d1, 's1.json'), '{"a":1}', 'utf8');
  fs.writeFileSync(path.join(d1, 's2.json'), '{"b":22}', 'utf8');
  fs.writeFileSync(path.join(d1, 'ignore.log'), 'skip me', 'utf8');
  fs.writeFileSync(path.join(d2, 's3.json'), '{"c":333}', 'utf8');

  const kernel = createKernelClient({ binPath: bin, dataDir: dir });
  try {
    assert.equal(await kernel.start(5000), true);

    const res = await kernel.fsSweepStats({
      dirs: [d1, d2, missing],
      extensions: ['.json'],
      maxFiles: 500,
      maxTopRecent: 2,
    });
    assert.equal(res.ok, true);
    assert.equal(res.engine, 'rust');
    assert.equal(res.count, 3);
    assert.equal(res.totalBytes, Buffer.byteLength('{"a":1}{"b":22}{"c":333}'));
    assert.ok(typeof res.newestMtimeMs === 'number' && res.newestMtimeMs > 0);
    assert.equal(res.topRecent.length, 2);
    assert.equal(res.dirs.length, 3);
    assert.equal(res.dirs[0].exists, true);
    assert.equal(res.dirs[0].count, 2);
    assert.equal(res.dirs[1].exists, true);
    assert.equal(res.dirs[1].count, 1);
    assert.equal(res.dirs[2].exists, false);

    // Path traversal, relative path, and UNC paths must be rejected with HTTP 400
    const port = kernel.status().port;
    const badPayloads = [
      { dirs: [] },
      { dirs: ['relative/path'] },
      { dirs: [`${d1}${path.sep}..${path.sep}dir2`] },
      { dirs: ['\\\\evil-host\\share'] },
    ];
    for (const bad of badPayloads) {
      const rawRes = await new Promise((resolve, reject) => {
        const payload = Buffer.from(JSON.stringify(bad), 'utf8');
        const req = http.request({
          hostname: '127.0.0.1',
          port,
          path: '/kernel/fs/sweep-stats',
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'Content-Length': payload.length },
        }, (r) => {
          const chunks = [];
          r.on('data', (c) => chunks.push(c));
          r.on('end', () => resolve({ status: r.statusCode, body: JSON.parse(Buffer.concat(chunks).toString('utf8')) }));
        });
        req.on('error', reject);
        req.write(payload);
        req.end();
      });
      assert.equal(rawRes.status, 400, `expected 400 for ${JSON.stringify(bad)}`);
      assert.equal(rawRes.body.ok, false);
    }
  } finally {
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('v1.5.0 [2b]: status-data readActiveWater & readArchiveLayer async + 15s TTL + in-flight coalesce + Rust kernel offload', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v15-status-data-'));
  const dshHome = path.join(tmp, 'dsh-home');
  const projDir = path.join(dshHome, 'storages', 'session_projcache', 'sessions');
  const soulRoot = path.join(tmp, 'soul-root');
  const artDir = path.join(soulRoot, '40-产物索引');
  fs.mkdirSync(projDir, { recursive: true });
  fs.mkdirSync(artDir, { recursive: true });

  // Write 2 active projcache files
  const mkProj = (title, used, win, seq) => JSON.stringify({
    record: {
      rows: {
        title: { val: title },
        contextPressure: { seq, val: { pressureTokens: used, contextWindow: win } },
      },
    },
  });
  fs.writeFileSync(path.join(projDir, 'session-alpha.json'), mkProj('Alpha 会话', 30000, 100000, 12), 'utf8');
  fs.writeFileSync(path.join(projDir, 'session-beta.json'), mkProj('Beta 会话', 75000, 100000, 25), 'utf8');

  // Write archive artifacts & 02-墨.jsonl
  fs.writeFileSync(path.join(artDir, 'report-1.md'), '# r1', 'utf8');
  fs.writeFileSync(path.join(artDir, 'report-2.md'), '# r2', 'utf8');
  fs.writeFileSync(
    path.join(soulRoot, '02-墨.jsonl'),
    [
      JSON.stringify({ type: 'lead', by: 'alpha123', text: '第17代' }),
      JSON.stringify({ type: 'fact', text: '记录一' }),
      '',
      JSON.stringify({ type: 'fact', text: '记录二' }),
    ].join('\n') + '\n',
    'utf8',
  );

  const kernel = createKernelClient({ binPath: bin, dataDir: tmp });
  try {
    assert.equal(await kernel.start(5000), true);
    clearStatusDataCaches();

    // 1. Offload through real Rust kernel + verify in-flight coalescing & TTL caching
    let sweepCalls = 0;
    const origSweep = kernel.fsSweepStats.bind(kernel);
    const wrappedKernel = {
      ...kernel,
      isReady: () => kernel.isReady(),
      fsSweepStats: async (...args) => {
        sweepCalls += 1;
        return origSweep(...args);
      },
    };

    const concurrent = await Promise.all([
      readActiveWater({}, { dshHome, kernel: wrappedKernel }),
      readActiveWater({}, { dshHome, kernel: wrappedKernel }),
      readActiveWater({}, { dshHome, kernel: wrappedKernel }),
    ]);
    assert.equal(sweepCalls, 1, 'concurrent readActiveWater calls must coalesce into 1 sweep');
    for (const r of concurrent) {
      assert.equal(r.ok, true);
      assert.equal(r.scanned, 2);
      assert.equal(r.count, 2);
      assert.equal(r.top.title, 'Beta 会话');
      assert.equal(r.top.pct, 75);
    }

    // Subsequent call within 15s TTL hits memory cache -> still 1 sweep call
    const cachedRes = await readActiveWater({}, { dshHome, kernel: wrappedKernel });
    assert.equal(cachedRes.ok, true);
    assert.equal(sweepCalls, 1, 'TTL cache hit must not trigger another sweep');

    // 2. Fallback to async fs.promises when kernel is unavailable
    clearStatusDataCaches();
    const fallbackRes = await readActiveWater({}, { dshHome, kernel: { isReady: () => false } });
    assert.equal(fallbackRes.ok, true);
    assert.equal(fallbackRes.count, 2);
    assert.equal(fallbackRes.top.pct, 75);

    // 3. readArchiveLayer async reads artifact dir and 02-墨.jsonl with 15s TTL cache
    const cfg = { soul: { root: soulRoot }, dataDir: tmp };
    const core = readCore(cfg, {});
    const arch1 = await readArchiveLayer({ config: cfg, persona: null, opts: { core } });
    const moItem = arch1.items.find((x) => x.label === '《墨》');
    const artItem = arch1.items.find((x) => x.label === '产物索引');
    assert.equal(moItem.value, 3);
    assert.equal(artItem.value, '2 文件 / 0 目录');
  } finally {
    clearStatusDataCaches();
    await kernel.stop();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('v1.5.0 [2c]: harnesses detectInstalled 30s TTL cache + async refresh preserves exact API contract', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v15-harnesses-ttl-'));
  try {
    clearHarnessDetectCache();
    assert.equal(DETECT_CACHE_TTL_MS, 30 * 1000);
    const fakeHome = path.join(tmp, 'home');
    fs.mkdirSync(fakeHome, { recursive: true });
    const cleanEnv = {};

    // Initially nothing installed
    const first = HARNESS_REGISTRY.codex.detectInstalled({ homeDir: fakeHome, env: cleanEnv });
    assert.equal(first.installed, false);

    // Create .codex/sessions on disk: within 30s TTL, cached sync call returns cached false without hitting disk
    fs.mkdirSync(path.join(fakeHome, '.codex', 'sessions'), { recursive: true });
    const cached = HARNESS_REGISTRY.codex.detectInstalled({ homeDir: fakeHome, env: cleanEnv });
    assert.equal(cached.installed, false, 'within 30s TTL, detectInstalled should serve cached result');

    // Explicit async refresh updates the cache off the main thread
    const refreshed = await refreshAllHarnessesDetectionAsync({ homeDir: fakeHome, env: cleanEnv });
    assert.equal(refreshed.codex.installed, true);

    // Subsequent sync call immediately sees refreshed cached true
    const afterRefresh = HARNESS_REGISTRY.codex.detectInstalled({ homeDir: fakeHome, env: cleanEnv });
    assert.equal(afterRefresh.installed, true);

    // getHarnessesOverview keeps identical synchronous signature and return shape
    const ov = getHarnessesOverview({ homeDir: fakeHome, env: cleanEnv, port: 7310 });
    assert.equal(ov.ok, true);
    assert.equal(ov.total, listHarnesses().length);
    assert.equal(ov.installedCount, 1);
  } finally {
    clearHarnessDetectCache();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ── 3. Migration v11 legacy checksum compatibility ──

test('v1.5.0 [3]: migration v11 accepts verified legacy pre-sanitization digest while rejecting tampering', () => {
  const LEGACY_V11_DIGEST = 'd271f71b2585688e578b67e88575b8127af9529a967542e7b8bedbed3534d8f8';
  const m11 = MIGRATIONS.find((m) => m.version === 11);
  assert.ok(m11);
  assert.equal(isAcceptedMigrationChecksum(m11, migrationDigest(m11)), true);
  assert.equal(isAcceptedMigrationChecksum(m11, LEGACY_V11_DIGEST), true);
  assert.equal(isAcceptedMigrationChecksum(m11, '0'.repeat(64)), false);

  // 1. Legacy DB at v11 with stored legacy digest migrates cleanly to SCHEMA_VERSION
  const db = openDatabase(':memory:');
  configureConnection(db, { readOnly: false });
  try {
    const upTo11 = MIGRATIONS.filter((m) => m.version <= 11);
    migrate(db, { migrations: upTo11, targetVersion: 11 });
    db.prepare('UPDATE schema_migrations SET checksum = ? WHERE version = 11').run(LEGACY_V11_DIGEST);

    const res = migrate(db);
    assert.equal(res.current, SCHEMA_VERSION);
    const expectedFrom12 = MIGRATIONS.filter((m) => m.version >= 12).map((m) => m.version);
    assert.deepEqual(res.applied.map((a) => a.version), expectedFrom12);

    // Subsequent migrate() is a clean no-op
    const res2 = migrate(db);
    assert.equal(res2.current, SCHEMA_VERSION);
    assert.deepEqual(res2.applied, []);

    // 2. Code-side SQL tampering of v11 MUST still fail closed even when DB has legacy digest
    const tamperedMigrations = MIGRATIONS.map((m) => (
      m.version === 11 ? { ...m, sql: m.sql + '\n-- tampered' } : m
    ));
    assert.throws(
      () => migrate(db, { migrations: tamperedMigrations }),
      (err) => err && err.code === CODES.MIGRATION_CHECKSUM_MISMATCH,
    );

    // 3. Unknown DB-side checksum tampering MUST still fail closed
    db.prepare('UPDATE schema_migrations SET checksum = ? WHERE version = 11').run('f'.repeat(64));
    assert.throws(
      () => migrate(db),
      (err) => err && err.code === CODES.MIGRATION_CHECKSUM_MISMATCH,
    );
  } finally {
    db.close();
  }
});

// ── 4. Mobile URL `http://http://` fix ──

test('v1.5.0 [4]: core-entry.mjs normalizes mobile URL without duplicating http:// prefix', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'src', 'core-entry.mjs'), 'utf8');
  assert.equal(
    src.includes("console.log('  手机    http://' + (r.urls"),
    false,
    'core-entry.mjs must no longer blindly prepend http:// to r.urls[0]',
  );
  assert.match(src, /\^https\?:\\\/\\\//i, 'core-entry.mjs should detect existing http(s):// scheme');

  const formatMobileUrl = (rawUrl) => (/^https?:\/\//i.test(String(rawUrl)) ? String(rawUrl) : ('http://' + rawUrl));
  assert.equal(formatMobileUrl('http://172.24.0.14:8898/'), 'http://172.24.0.14:8898/');
  assert.equal(formatMobileUrl('https://lan.local:8898/'), 'https://lan.local:8898/');
  assert.equal(formatMobileUrl('0.0.0.0:8898'), 'http://0.0.0.0:8898');
});

// ── 5. server.mjs HEAD handling + /assets/* static serving ──

test('v1.5.0 [5]: server.mjs handles HEAD identically to GET (0-byte body) and serves /assets/*', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v15-head-http-'));
  const store = new SessionStore(tmp);
  const tools = new ToolRegistry();
  const config = {
    host: '127.0.0.1',
    port: 0,
    dataDir: tmp,
    quiet: true,
    __managedTemp: true,
    llm: { protocol: 'openai', baseUrl: 'http://127.0.0.1:9', apiKey: '', model: 'mock' },
    context: { maxFrames: 20, windowTokens: 128000 },
  };
  const llm = new LlmClient(config.llm);
  const loop = new AgentLoop({ store, llm, tools, config });
  const srv = createServer({ store, loop, tools, config });

  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const port = srv.address().port;

  try {
    const routes = [
      { reqPath: '/shared/api.js', mimeRe: /application\/javascript/i },
      { reqPath: '/assets/bg-nebula-ink.jpg', mimeRe: /image\/jpeg/i },
      { reqPath: '/assets/bg-workshop-sanctum.jpg', mimeRe: /image\/jpeg/i },
      { reqPath: '/', mimeRe: /text\/html/i },
      { reqPath: '/plugins', mimeRe: /text\/html/i },
      { reqPath: '/api/health', mimeRe: /application\/json/i },
    ];

    for (const { reqPath, mimeRe } of routes) {
      const getRes = await rawHttp(port, 'GET', reqPath);
      const headRes = await rawHttp(port, 'HEAD', reqPath);

      assert.equal(getRes.status, 200, `GET ${reqPath} expected 200`);
      assert.equal(headRes.status, getRes.status, `HEAD ${reqPath} status must match GET`);
      assert.match(String(getRes.headers['content-type'] || ''), mimeRe, `GET ${reqPath} mime mismatch`);
      assert.equal(
        headRes.headers['content-type'],
        getRes.headers['content-type'],
        `HEAD ${reqPath} Content-Type must match GET`,
      );
      assert.equal(
        headRes.headers['content-length'],
        getRes.headers['content-length'],
        `HEAD ${reqPath} Content-Length must match GET`,
      );
      assert.ok(Number(headRes.headers['content-length']) > 0, `HEAD ${reqPath} Content-Length must be > 0`);
      assert.equal(headRes.raw.length, 0, `HEAD ${reqPath} body MUST be empty (0 bytes)`);
    }

    // Security: /assets/ path traversal or disallowed file type must be rejected with 404
    const badAsset = await rawHttp(port, 'GET', '/assets/../server.mjs');
    assert.equal(badAsset.status, 404);
    const badAsset2 = await rawHttp(port, 'GET', '/assets/evil.exe');
    assert.equal(badAsset2.status, 404);
  } finally {
    srv.closeAllConnections?.();
    await new Promise((r) => srv.close(r));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ── 6. rust-dualcore-turbo.test.mjs: unified findKernelBinary + no silent skip ──

test('v1.5.0 [6]: rust-dualcore-turbo.test.mjs unifies findKernelBinary and gates skip behind AGENT_SOUL_ALLOW_RUST_SKIP=1', () => {
  const src = fs.readFileSync(path.join(REPO_ROOT, 'test', 'rust-dualcore-turbo.test.mjs'), 'utf8');
  assert.equal(
    src.includes("path.join(REPO_ROOT, 'bin'"),
    false,
    'must not hardcode bin/agent-soul-kernel path; always use findKernelBinary',
  );
  assert.ok(src.includes('findKernelBinary({ root: REPO_ROOT })'));
  assert.ok(src.includes("process.env.AGENT_SOUL_ALLOW_RUST_SKIP === '1'"));
  assert.ok(src.includes('assert.fail('));
  assert.ok(src.includes('hl.version') && src.includes('Cargo.toml'));
  assert.ok(src.includes("'fs-sweep'"));
});

