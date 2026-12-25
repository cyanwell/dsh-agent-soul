// test/v462-fake-switches-and-contracts.test.mjs
// Wave 4 fake-switch-killer regression & contract suite.
// Covers all 8 audited fixes:
//   1. hmm.enabled dynamic short-circuit in hmm-active-dispatcher & core-entry loop.__hmmObserver
//   2. ledger.enabled respected in core-entry & ledger.backend marked wired: false (SQLite-only honest note)
//   3. update.channel <-> dualUpdateRouter / update-prefs.json single source of truth (bidirectional sync)
//   4. Field-level hotReload accuracy (no group-level false claims; GET & POST /api/config aligned)
//   5. plugins/soul-vm-bridge/index.mjs prefers ctx.dataDir over process.env.AGENT_SOUL_DATA
//   6. src/kernel/plugin-host.mjs plugin.json priority / manifest.json fallback & spc/ns/isolation/optional
//   7. src/adapters/mcp-tools.mjs updated soul_ledger guidance (no stale "SQLite LedgerService 尚未实现")
//   8. src/security/write-manifest.mjs full coverage of Coding & DevAccount routes

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import { fileURLToPath } from 'node:url';

import { createHmmActiveDispatcher } from '../src/organs/hmm-active-dispatcher.mjs';
import { createServer } from '../src/web/server.mjs';
import { DEFAULTS } from '../src/config.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';
import { TOOLS, runLedger, LEDGER_WRITE_LOCK_CODE } from '../src/adapters/mcp-tools.mjs';
import {
  CODING_READ_ROUTES,
  CODING_WRITE_ROUTES,
} from '../src/harness/coding-http.mjs';
import {
  DEV_ACCOUNT_READ_ROUTES,
  DEV_ACCOUNT_WRITE_ROUTES,
} from '../src/web/dev-account-http.mjs';
import {
  HTTP_GET_READ_ROUTES,
  classifyHttp,
} from '../src/security/write-manifest.mjs';
import {
  UPDATE_PREFS_FILENAME,
  loadUpdatePrefs,
} from '../src/update/dual-channel-updater.mjs';
import soulVmBridgePlugin from '../plugins/soul-vm-bridge/index.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function mkTmp(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function rmTmp(dir) {
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function httpJson(port, method, reqPath, { body, headers = {} } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body === undefined ? null : Buffer.from(JSON.stringify(body), 'utf8');
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      headers: {
        ...(payload ? { 'Content-Type': 'application/json', 'Content-Length': payload.length } : {}),
        ...headers,
      },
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
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

async function bootConfigServer() {
  const dataDir = mkTmp('as-w4-fakesw-data-');
  const workspace = mkTmp('as-w4-fakesw-ws-');
  const configFile = path.join(dataDir, 'config.json');
  const initialCfg = {
    host: '127.0.0.1',
    port: 0,
    dataDir,
    workspace,
    update: { channel: 'stable' },
    hmm: { enabled: true, milestoneDeltaThreshold: 0.22 },
    organs: {
      huanqi: { enabled: true, stallThreshold: 3, containmentMin: 0.85, autoPatrolMinutes: 30 },
      degradation: {
        lowOutputTokens: 0,
        sameTurnGrowthMin: 10000,
        watchAt: 3,
        interveneAt: 6,
        breakZeroStreak: 3,
      },
    },
    harness: {
      maxSteps: 120,
      loopRepeatLimit: 3,
      parallelReadOnlyTools: true,
      bridgeSoulTools: true,
    },
    ledger: { enabled: true, readonly: false, backend: 'sqlite' },
  };
  fs.writeFileSync(configFile, JSON.stringify(initialCfg, null, 2) + '\n', 'utf8');

  const config = structuredClone(DEFAULTS);
  config.host = '127.0.0.1';
  config.port = 0;
  config.dataDir = dataDir;
  config.workspace = workspace;
  config.configPath = configFile;
  config.quiet = true;
  config.update = { ...(config.update || {}), channel: 'stable' };
  config.hmm = { ...(config.hmm || {}), enabled: true, milestoneDeltaThreshold: 0.22 };
  config.organs = structuredClone(initialCfg.organs);
  config.harness = structuredClone(initialCfg.harness);
  config.ledger = structuredClone(initialCfg.ledger);

  const store = new SessionStore(dataDir);
  const tools = new ToolRegistry();
  const llm = new LlmClient(config.llm || {});
  const loop = {
    config,
    busy: () => false,
    running: () => false,
    stats: () => ({}),
    status: () => ({}),
  };

  const prevHomeEnv = process.env.AGENT_SOUL_HOME;
  const prevConfigEnv = process.env.AGENT_SOUL_CONFIG;
  process.env.AGENT_SOUL_HOME = dataDir;
  process.env.AGENT_SOUL_CONFIG = configFile;

  const srv = createServer({ store, loop, tools, config, llm });
  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const port = srv.address().port;
  const token = fs.readFileSync(path.join(dataDir, 'token.txt'), 'utf8').trim();
  const authHeaders = { 'x-soul-token': token };

  return {
    dataDir,
    workspace,
    configFile,
    config,
    port,
    authHeaders,
    async close() {
      await new Promise((resolve) => srv.close(resolve));
      if (prevHomeEnv === undefined) delete process.env.AGENT_SOUL_HOME;
      else process.env.AGENT_SOUL_HOME = prevHomeEnv;
      if (prevConfigEnv === undefined) delete process.env.AGENT_SOUL_CONFIG;
      else process.env.AGENT_SOUL_CONFIG = prevConfigEnv;
      rmTmp(dataDir);
      rmTmp(workspace);
    },
  };
}

test('1. hmm.enabled dynamically short-circuits hmm-active-dispatcher and core-entry observer', async () => {
  let observeCalls = 0;
  const tracker = {
    observeTurn() {
      observeCalls += 1;
      return {
        turn: observeCalls,
        chainAction: 'observing',
        shouldDeliver: false,
        stageVersion: 0,
        activeChain: null,
        pushed: null,
      };
    },
  };

  const config = { hmm: { enabled: false } };
  const dispatcher = createHmmActiveDispatcher({ tracker, config });

  const rDisabled = await dispatcher.observeAndDeliver({ sessionId: 's-hmm-1', text: 'hello' });
  assert.deepEqual(rDisabled, { ok: true, skipped: true, reason: 'hmm-disabled' });
  assert.equal(observeCalls, 0);

  // Dynamically re-enable without rebuilding dispatcher
  config.hmm.enabled = true;
  const rEnabled = await dispatcher.observeAndDeliver({ sessionId: 's-hmm-1', text: 'hello again' });
  assert.equal(rEnabled.chainAction, 'observing');
  assert.equal(observeCalls, 1);

  // Dynamically disable again
  config.hmm.enabled = false;
  const rDisabledAgain = await dispatcher.observeAndDeliver({ sessionId: 's-hmm-1', text: 'ignored' });
  assert.deepEqual(rDisabledAgain, { ok: true, skipped: true, reason: 'hmm-disabled' });
  assert.equal(observeCalls, 1);

  // core-entry loop.__hmmObserver must guard config?.hmm?.enabled === false
  const coreEntrySrc = fs.readFileSync(path.join(REPO_ROOT, 'src/core-entry.mjs'), 'utf8');
  assert.match(
    coreEntrySrc,
    /loop\.__hmmObserver\s*=\s*async\s*\(\{[^}]*\}\)\s*=>\s*\{\s*if\s*\(\s*config\?\.hmm\?\.enabled\s*===\s*false\s*\)\s*\{\s*return\s*\{\s*ok:\s*true,\s*skipped:\s*true,\s*reason:\s*'hmm-disabled'\s*\};/,
  );
});

test('2. core-entry respects ledger.enabled=false and GET /api/config marks ledger.backend wired:false', async () => {
  const coreEntrySrc = fs.readFileSync(path.join(REPO_ROOT, 'src/core-entry.mjs'), 'utf8');
  assert.match(
    coreEntrySrc,
    /const\s+ledgerEnabled\s*=\s*!\(\s*config\s*&&\s*config\.ledger\s*&&\s*config\.ledger\.enabled\s*===\s*false\s*\);/,
  );
  assert.match(coreEntrySrc, /if\s*\(\s*!ledgerEnabled\s*\)/);

  const app = await bootConfigServer();
  try {
    const rGet = await httpJson(app.port, 'GET', '/api/config');
    assert.equal(rGet.status, 200);
    const fields = rGet.json.groups.flatMap((g) => g.fields);
    const backendField = fields.find((f) => f.key === 'ledger.backend');
    assert.ok(backendField, 'ledger.backend field must exist');
    assert.equal(backendField.wired, false);
    assert.equal(backendField.restart, true);
    assert.equal(backendField.hotReload, false);
    assert.match(backendField.note, /SQLite/);
    assert.match(backendField.note, /不可切回 JSONL 写入/);
  } finally {
    await app.close();
  }
});

test('3. update.channel and dualUpdateRouter/update-prefs.json stay bidirectionally synchronized', async () => {
  const app = await bootConfigServer();
  try {
    // Direction A: POST /api/config update.channel -> update-prefs.json & GET /api/update/prefs
    const rSetPreview = await httpJson(app.port, 'POST', '/api/config', {
      headers: app.authHeaders,
      body: { patch: { 'update.channel': 'preview' } },
    });
    assert.equal(rSetPreview.status, 200);
    assert.equal(rSetPreview.json.ok, true);
    assert.equal(app.config.update.channel, 'preview');

    const prefsPath = path.join(app.dataDir, UPDATE_PREFS_FILENAME);
    assert.ok(fs.existsSync(prefsPath), 'update-prefs.json should be written');
    const diskPrefs = loadUpdatePrefs(prefsPath);
    assert.equal(diskPrefs.channel, 'preview');
    assert.equal(diskPrefs.enablePreviewUpdates, true);

    const rGetPrefs = await httpJson(app.port, 'GET', '/api/update/prefs');
    assert.equal(rGetPrefs.status, 200);
    assert.equal(rGetPrefs.json.activeChannel, 'preview');
    assert.equal(rGetPrefs.json.prefs.enablePreviewUpdates, true);

    // Direction B: POST /api/update/prefs -> syncs back to config.update.channel
    const rPostPrefs = await httpJson(app.port, 'POST', '/api/update/prefs', {
      headers: app.authHeaders,
      body: { channel: 'stable' },
    });
    assert.equal(rPostPrefs.status, 200);
    assert.equal(rPostPrefs.json.activeChannel, 'stable');
    assert.equal(app.config.update.channel, 'stable');

    // Also via enablePreviewUpdates boolean
    const rPostBool = await httpJson(app.port, 'POST', '/api/update/prefs', {
      headers: app.authHeaders,
      body: { enablePreviewUpdates: true },
    });
    assert.equal(rPostBool.status, 200);
    assert.equal(rPostBool.json.activeChannel, 'preview');
    assert.equal(app.config.update.channel, 'preview');
  } finally {
    await app.close();
  }
});

test('4. GET and POST /api/config honestly report field-level hotReload and restart', async () => {
  const snapshotKeys = [
    'organs.degradation.lowOutputTokens',
    'organs.degradation.sameTurnGrowthMin',
    'organs.degradation.watchAt',
    'organs.degradation.interveneAt',
    'organs.degradation.breakZeroStreak',
    'organs.huanqi.autoPatrolMinutes',
    'organs.huanqi.stallThreshold',
    'organs.huanqi.containmentMin',
    'hmm.milestoneDeltaThreshold',
    'harness.bridgeSoulTools',
  ];
  const liveHotKeys = [
    'llm.model',
    'context.compactWatermarkRatio',
    'organs.huanqi.enabled',
    'hmm.enabled',
    'harness.maxSteps',
    'harness.loopRepeatLimit',
    'harness.parallelReadOnlyTools',
    'update.channel',
    'autonomy.enabled',
  ];

  const app = await bootConfigServer();
  try {
    const rGet = await httpJson(app.port, 'GET', '/api/config');
    assert.equal(rGet.status, 200);
    const byKey = new Map(rGet.json.groups.flatMap((g) => g.fields).map((f) => [f.key, f]));

    for (const k of snapshotKeys) {
      const f = byKey.get(k);
      assert.ok(f, `missing snapshot field ${k}`);
      assert.equal(f.restart, true, `${k} must report restart: true`);
      assert.equal(f.hotReload, false, `${k} must report hotReload: false`);
    }
    for (const k of liveHotKeys) {
      const f = byKey.get(k);
      assert.ok(f, `missing live hot field ${k}`);
      assert.equal(f.restart, false, `${k} must report restart: false`);
      assert.equal(f.hotReload, true, `${k} must report hotReload: true`);
    }

    // POST /api/config must match GET /api/config for mixed patch
    const rPost = await httpJson(app.port, 'POST', '/api/config', {
      headers: app.authHeaders,
      body: {
        patch: {
          'organs.degradation.watchAt': 4,
          'organs.huanqi.autoPatrolMinutes': 45,
          'organs.huanqi.stallThreshold': 5,
          'organs.huanqi.containmentMin': 0.9,
          'hmm.milestoneDeltaThreshold': 0.3,
          'harness.bridgeSoulTools': false,
          'hmm.enabled': false,
          'organs.huanqi.enabled': false,
        },
      },
    });
    assert.equal(rPost.status, 200, rPost.text);
    assert.equal(rPost.json.ok, true);

    const changedByKey = new Map(rPost.json.changed.map((c) => [c.key, c]));
    for (const k of [
      'organs.degradation.watchAt',
      'organs.huanqi.autoPatrolMinutes',
      'organs.huanqi.stallThreshold',
      'organs.huanqi.containmentMin',
      'hmm.milestoneDeltaThreshold',
      'harness.bridgeSoulTools',
    ]) {
      const item = changedByKey.get(k);
      assert.ok(item, `missing changed item ${k}`);
      assert.equal(item.restart, true, `POST changed ${k} must report restart: true`);
      assert.equal(item.hotReload, false, `POST changed ${k} must report hotReload: false`);
      assert.notEqual(item.hotReloaded, true, `POST changed ${k} must not claim hotReloaded: true`);
    }

    const reqKeys = new Set(rPost.json.restartRequired.map((c) => c.key));
    for (const k of [
      'organs.degradation.watchAt',
      'organs.huanqi.autoPatrolMinutes',
      'organs.huanqi.stallThreshold',
      'organs.huanqi.containmentMin',
      'hmm.milestoneDeltaThreshold',
      'harness.bridgeSoulTools',
    ]) {
      assert.ok(reqKeys.has(k), `restartRequired must contain ${k}`);
    }

    for (const k of ['hmm.enabled', 'organs.huanqi.enabled']) {
      const item = changedByKey.get(k);
      assert.equal(item.restart, false, `POST changed ${k} must report restart: false`);
      assert.equal(item.hotReload, true, `POST changed ${k} must report hotReload: true`);
      assert.equal(item.hotReloaded, true, `POST changed ${k} must report hotReloaded: true`);
      assert.ok(!reqKeys.has(k), `restartRequired must not contain ${k}`);
    }

    // Snapshot keys must NOT have mutated live config when marked restart: true
    assert.equal(app.config.organs.huanqi.autoPatrolMinutes, 30);
    assert.equal(app.config.hmm.milestoneDeltaThreshold, 0.22);
    assert.equal(app.config.hmm.enabled, false);
    assert.equal(app.config.organs.huanqi.enabled, false);
  } finally {
    await app.close();
  }
});

test('5. plugins/soul-vm-bridge prioritizes ctx.dataDir over AGENT_SOUL_DATA env var', async () => {
  const ctxDir = mkTmp('as-w4-vm-ctx-');
  const envDir = mkTmp('as-w4-vm-env-');
  const prevEnv = process.env.AGENT_SOUL_DATA;
  process.env.AGENT_SOUL_DATA = envDir;

  try {
    const registeredCtx = new Map();
    await soulVmBridgePlugin.activate({
      dataDir: ctxDir,
      registerTool(t) { registeredCtx.set(t.name, t); },
    });
    const listResCtx = await registeredCtx.get('vm_list').handler();
    assert.equal(listResCtx.ok, true);
    assert.equal(
      path.resolve(listResCtx.settings.storageRoot).toLowerCase(),
      path.resolve(path.join(ctxDir, 'vms')).toLowerCase(),
      'ctx.dataDir should take precedence over AGENT_SOUL_DATA',
    );

    const registeredEnv = new Map();
    await soulVmBridgePlugin.activate({
      registerTool(t) { registeredEnv.set(t.name, t); },
    });
    const listResEnv = await registeredEnv.get('vm_list').handler();
    assert.equal(listResEnv.ok, true);
    assert.equal(
      path.resolve(listResEnv.settings.storageRoot).toLowerCase(),
      path.resolve(path.join(envDir, 'vms')).toLowerCase(),
      'should fall back to AGENT_SOUL_DATA when ctx.dataDir is omitted',
    );
  } finally {
    if (prevEnv === undefined) delete process.env.AGENT_SOUL_DATA;
    else process.env.AGENT_SOUL_DATA = prevEnv;
    rmTmp(ctxDir);
    rmTmp(envDir);
  }
});

test('6. plugin-host supports plugin.json priority, manifest.json fallback, and passes through spc/ns/isolation/optional', async () => {
  const dataDir = mkTmp('as-w4-ph-');
  const userPluginsDir = path.join(dataDir, 'plugins');
  fs.mkdirSync(userPluginsDir, { recursive: true });

  // Plugin A: manifest.json only + spc/ns/isolation/optional
  const pADir = path.join(userPluginsDir, 'manifest-only');
  fs.mkdirSync(pADir, { recursive: true });
  fs.writeFileSync(path.join(pADir, 'manifest.json'), JSON.stringify({
    id: 'manifest-only',
    name: 'Manifest Only Plugin',
    version: '1.2.3',
    main: 'index.mjs',
    spc: 'spc.alpha',
    ns: 'ns.custom',
    isolation: 'process',
    optional: true,
    capabilities: ['tool'],
  }, null, 2), 'utf8');
  fs.writeFileSync(path.join(pADir, 'index.mjs'), `
    export default {
      id: 'manifest-only',
      activate(ctx) {
        globalThis.__w4PluginAMeta = ctx.meta;
      },
    };
  `, 'utf8');

  // Plugin B: both plugin.json and manifest.json -> plugin.json wins
  const pBDir = path.join(userPluginsDir, 'dual-manifest');
  fs.mkdirSync(pBDir, { recursive: true });
  fs.writeFileSync(path.join(pBDir, 'plugin.json'), JSON.stringify({
    id: 'dual-manifest',
    name: 'From plugin.json',
    version: '2.0.0',
    main: 'index.mjs',
    spc: 'spc.primary',
    isolation: 'inline',
  }, null, 2), 'utf8');
  fs.writeFileSync(path.join(pBDir, 'manifest.json'), JSON.stringify({
    id: 'dual-manifest',
    name: 'From manifest.json',
    version: '0.1.0',
    main: 'index.mjs',
    spc: 'spc.fallback',
  }, null, 2), 'utf8');
  fs.writeFileSync(path.join(pBDir, 'index.mjs'), `export default { id: 'dual-manifest', activate() {} };`, 'utf8');

  try {
    const host = new PluginHost({ dataDir, tools: new ToolRegistry(), readonly: false });
    const startRes = await host.startAll();
    assert.equal(startRes.ok, true);
    assert.ok(startRes.activated.includes('manifest-only'), 'manifest.json fallback plugin should activate');
    assert.ok(startRes.activated.includes('dual-manifest'), 'dual manifest plugin should activate');

    const view = host.view();
    const pA = view.plugins.find((p) => p.id === 'manifest-only');
    assert.ok(pA);
    assert.equal(pA.manifestName, 'manifest.json');
    assert.equal(pA.spc, 'spc.alpha');
    assert.equal(pA.ns, 'ns.custom');
    assert.equal(pA.isolation, 'process');
    assert.match(pA.isolationNote, /inline/);
    assert.equal(pA.optional, true);

    assert.equal(globalThis.__w4PluginAMeta.spc, 'spc.alpha');
    assert.equal(globalThis.__w4PluginAMeta.ns, 'ns.custom');
    assert.equal(globalThis.__w4PluginAMeta.isolation, 'process');
    assert.match(globalThis.__w4PluginAMeta.isolationNote, /inline/);
    assert.equal(globalThis.__w4PluginAMeta.optional, true);

    const pB = view.plugins.find((p) => p.id === 'dual-manifest');
    assert.ok(pB);
    assert.equal(pB.manifestName, 'plugin.json');
    assert.equal(pB.name, 'From plugin.json');
    assert.equal(pB.version, '2.0.0');
    assert.equal(pB.spc, 'spc.primary');
    assert.equal(pB.isolation, 'inline');
    assert.match(pB.isolationNote, /inline/);
  } finally {
    delete globalThis.__w4PluginAMeta;
    rmTmp(dataDir);
  }
});

test('7. mcp-tools soul_ledger removes stale LedgerService message and points to soul_ledger_append', async () => {
  const toolDef = TOOLS.find((t) => t.name === 'soul_ledger');
  assert.ok(toolDef);
  assert.doesNotMatch(toolDef.description, /LedgerService 尚未实现/);
  assert.match(toolDef.description, /soul_ledger_append/);

  const rawReply = await runLedger({ action: 'write', type: 'fact', text: 'blocked' }, {});
  const parsed = JSON.parse(rawReply);
  assert.equal(parsed.ok, false);
  assert.equal(parsed.status, 'rejected');
  assert.equal(parsed.code, LEDGER_WRITE_LOCK_CODE);
  assert.doesNotMatch(rawReply, /LedgerService 尚未实现/);
  assert.match(rawReply, /soul_ledger_append/);
});

test('8. write-manifest covers all CODING and DEV_ACCOUNT write and read routes', () => {
  for (const routeKey of Object.keys(CODING_WRITE_ROUTES)) {
    const [method, rawPath] = routeKey.split(' ');
    const concretePath = rawPath.replace(':id', 'sample-id-1');
    assert.equal(classifyHttp(method, concretePath).verdict, 'write', `missing coding write route: ${routeKey}`);
  }
  for (const routeKey of Object.keys(DEV_ACCOUNT_WRITE_ROUTES)) {
    const [method, rawPath] = routeKey.split(' ');
    assert.equal(classifyHttp(method, rawPath).verdict, 'write', `missing dev-account write route: ${routeKey}`);
  }
  for (const readPath of [...CODING_READ_ROUTES, ...DEV_ACCOUNT_READ_ROUTES]) {
    assert.ok(HTTP_GET_READ_ROUTES.includes(readPath), `missing read route: ${readPath}`);
    assert.equal(classifyHttp('GET', readPath).verdict, 'read', `GET ${readPath} must classify as read`);
  }
  assert.equal(classifyHttp('POST', '/api/coding/review/triggers/evaluate').verdict, 'write');
  assert.ok(HTTP_GET_READ_ROUTES.includes('/api/coding/project-config'));
  assert.ok(HTTP_GET_READ_ROUTES.includes('/api/coding/review/triggers'));
});
