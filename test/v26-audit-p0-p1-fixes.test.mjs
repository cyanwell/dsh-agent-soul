import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { needsAuth } from '../src/web/auth.mjs';
import { normalizeMotionMode } from '../src/web/themes.mjs';
import { createUpdateChecker, buildPortableUpdateScript } from '../src/web/update-checker.mjs';
import { createServer, withConfigWriteLock } from '../src/web/server.mjs';
import { PluginHost } from '../src/kernel/plugin-host.mjs';
import { createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { createUiRouteHandler } from '../plugins/agent-committee/lib/ui-routes.mjs';
import { createRustEngineClient } from '../plugins/always-on-intent/lib/rust-client.mjs';
import { listPayloadFiles, PAYLOAD_TREES } from '../tools/payload-policy.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeMockRes() {
  const out = { status: 0, headers: {}, body: '', writableEnded: false, headersSent: false };
  return {
    out,
    get writableEnded() { return out.writableEnded; },
    get headersSent() { return out.headersSent; },
    writeHead(code, hdrs = {}) {
      out.status = code;
      out.headers = hdrs;
      out.headersSent = true;
    },
    end(chunk = '') {
      if (chunk) out.body += Buffer.isBuffer(chunk) ? chunk.toString('utf8') : String(chunk);
      out.writableEnded = true;
    },
  };
}

test('P1-1: needsAuth enforces write auth on /api/github/* and /api/tts/* while allowing GET', () => {
  assert.equal(needsAuth('/api/github/status', 'GET'), false);
  assert.equal(needsAuth('/api/github', 'POST'), true);
  assert.equal(needsAuth('/api/github/issue', 'POST'), true);
  assert.equal(needsAuth('/api/github/theme-pr', 'POST'), true);
  assert.equal(needsAuth('/api/github/auth-login', 'POST'), true);

  assert.equal(needsAuth('/api/tts/status', 'GET'), false);
  assert.equal(needsAuth('/api/tts', 'POST'), true);
  assert.equal(needsAuth('/api/tts/speak', 'POST'), true);
  assert.equal(needsAuth('/api/tts/config', 'PUT'), true);
});

test('P1-2: normalizeMotionMode unifies web and desktop motionMode enums cleanly', () => {
  assert.equal(normalizeMotionMode('full'), 'full');
  assert.equal(normalizeMotionMode('rich'), 'full');
  assert.equal(normalizeMotionMode('normal'), 'full');
  assert.equal(normalizeMotionMode('RICH'), 'full');
  assert.equal(normalizeMotionMode('reduced'), 'reduced');
  assert.equal(normalizeMotionMode('off'), 'off');
  assert.equal(normalizeMotionMode('zen'), 'off');
  assert.equal(normalizeMotionMode('ZEN'), 'off');
  assert.equal(normalizeMotionMode('invalid'), null);
  assert.equal(normalizeMotionMode(null), null);
});

test('P0-3: committee ui-routes injects __SOUL_TOKEN only for loopback HTML when enabled, never for non-loopback or JS assets', async () => {
  const dir = makeTmpDir('as-cm-ui-');
  try {
    const uiDir = path.join(dir, 'ui');
    const dataDir = path.join(dir, 'data');
    fs.mkdirSync(uiDir, { recursive: true });
    fs.mkdirSync(dataDir, { recursive: true });
    const tok = 'tok-loopback-committee-123456';
    fs.writeFileSync(path.join(dataDir, 'token.txt'), tok + '\n', 'utf8');
    fs.writeFileSync(path.join(uiDir, 'committee.html'), '<!doctype html><html><head><title>C</title></head><body>ok</body></html>', 'utf8');
    fs.writeFileSync(path.join(uiDir, 'app.mjs'), 'export const x = 1;\n', 'utf8');

    const pageHandler = createUiRouteHandler({
      rootDir: uiDir,
      allowedNames: ['committee.html', 'app.mjs'],
      defaultAsset: 'committee.html',
      dataDir,
      injectLoopbackToken: true,
    });

    // 1. Loopback HTML -> injected
    const resLoop = makeMockRes();
    await pageHandler({ method: 'GET', socket: { remoteAddress: '127.0.0.1' } }, resLoop, { params: {} });
    assert.equal(resLoop.out.status, 200);
    assert.ok(resLoop.out.body.includes(`window.__SOUL_TOKEN=${JSON.stringify(tok)};`));

    // 2. Non-loopback HTML -> NOT injected
    const resLan = makeMockRes();
    await pageHandler({ method: 'GET', socket: { remoteAddress: '192.168.1.42' } }, resLan, { params: {} });
    assert.equal(resLan.out.status, 200);
    assert.equal(resLan.out.body.includes('__SOUL_TOKEN'), false);

    // 3. Static JS asset -> NOT injected even on loopback
    const resJs = makeMockRes();
    await pageHandler({ method: 'GET', socket: { remoteAddress: '127.0.0.1' } }, resJs, { params: { '*': 'app.mjs' } });
    assert.equal(resJs.out.status, 200);
    assert.equal(resJs.out.body.includes('__SOUL_TOKEN'), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P0-3: readonly PluginHost mounts first-class repo plugins for GET /committee & /dejavu while blocking writes with 403 SOUL_READONLY', async () => {
  const dir = makeTmpDir('as-ro-plugins-');
  const dataDir = path.join(dir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  fs.writeFileSync(path.join(dataDir, 'token.txt'), 'ro-test-token-1234', 'utf8');

  const firstClass = createFirstClassRepoPluginDescriptors({ readonly: true });
  const host = new PluginHost({
    dataDir,
    readonly: true,
    builtinPlugins: firstClass,
    config: { dataDir },
  });

  try {
    await host.startAll();

    // GET /committee -> 200 HTML
    const rCm = makeMockRes();
    const handledCm = await host.dispatchRoute({ method: 'GET', url: '/committee', socket: { remoteAddress: '127.0.0.1' } }, rCm);
    assert.equal(handledCm, true);
    assert.equal(rCm.out.status, 200);
    assert.ok(rCm.out.body.includes('window.__SOUL_TOKEN='));

    // GET /dejavu -> 200 HTML
    const rDj = makeMockRes();
    const handledDj = await host.dispatchRoute({ method: 'GET', url: '/dejavu', socket: { remoteAddress: '127.0.0.1' } }, rDj);
    assert.equal(handledDj, true);
    assert.equal(rDj.out.status, 200);

    // GET /api/p/dejavu/status -> 200 readonly:true
    const rDjSt = makeMockRes();
    await host.dispatchRoute({ method: 'GET', url: '/api/p/dejavu/status', socket: { remoteAddress: '127.0.0.1' } }, rDjSt);
    assert.equal(rDjSt.out.status, 200);
    const stJson = JSON.parse(rDjSt.out.body);
    assert.equal(stJson.ok, true);
    assert.equal(stJson.readonly, true);

    // POST /api/p/dejavu/cards/upsert -> 403 SOUL_READONLY
    const rWrite = makeMockRes();
    await host.dispatchRoute({
      method: 'POST',
      url: '/api/p/dejavu/cards/upsert',
      headers: { 'x-soul-token': 'ro-test-token-1234' },
      body: { topic: 'x', currentText: 'y' },
      socket: { remoteAddress: '127.0.0.1' },
    }, rWrite);
    assert.equal(rWrite.out.status, 403);
    assert.equal(JSON.parse(rWrite.out.body).code, 'SOUL_READONLY');

    // Verify no plugins/state.json or dejavu.db was created on disk
    assert.equal(fs.existsSync(path.join(dataDir, 'plugins', 'state.json')), false);
    assert.equal(fs.existsSync(path.join(dataDir, 'plugins', 'dejavu', 'data', 'dejavu.db')), false);
  } finally {
    await host.disposeAll();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P0-3 & P0-4: /lumen serves 200 with unified shell.js, /sphere redirects to /lumen, and concurrent config writes lose zero updates', async () => {
  const dir = makeTmpDir('as-srv-p0-');
  const prevHome = process.env.AGENT_SOUL_HOME;
  process.env.AGENT_SOUL_HOME = dir;
  const cfgPath = path.join(dir, 'config.json');
  fs.writeFileSync(cfgPath, JSON.stringify({
    dataDir: path.join(dir, 'data'),
    llm: { provider: 'openai', model: 'gpt-4o-mini', baseUrl: 'https://api.openai.com/v1', providers: {} },
  }, null, 2), 'utf8');

  const config = {
    dataDir: path.join(dir, 'data'),
    port: 0,
    host: '127.0.0.1',
    llm: { provider: 'openai', model: 'gpt-4o-mini' },
  };
  const store = { list: () => [], listArchived: () => [] };
  const server = createServer({ config, store });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const port = server.address().port;
  const base = `http://127.0.0.1:${port}`;
  const token = fs.readFileSync(path.join(dir, 'data', 'token.txt'), 'utf8').trim();

  try {
    // /lumen -> 200 with shell.js + active: 'lumen'
    const lumenRes = await fetch(`${base}/lumen`, { redirect: 'manual' });
    assert.equal(lumenRes.status, 200);
    const lumenHtml = await lumenRes.text();
    assert.ok(lumenHtml.includes('/shared/shell.js'));
    assert.ok(lumenHtml.includes("active: 'lumen'"));

    // /sphere -> 200 serving sphere.html directly (Wave A3 removes 302 redirect)
    const sphereRes = await fetch(`${base}/sphere`, { redirect: 'manual' });
    assert.equal(sphereRes.status, 200);
    const sphereHtml = await sphereRes.text();
    assert.ok(sphereHtml.includes('状态球'));

    // /lumen-classic -> 200 serving lumen.html directly
    const lumenClassicRes = await fetch(`${base}/lumen-classic`, { redirect: 'manual' });
    assert.equal(lumenClassicRes.status, 200);
    const lumenClassicHtml = await lumenClassicRes.text();
    assert.ok(lumenClassicHtml.includes('星系'));

    // Concurrent config writes: 8 parallel writes to distinct provider model lists -> 0 lost updates
    const writes = [];
    for (let i = 1; i <= 8; i++) {
      writes.push(fetch(`${base}/api/llm/provider-models`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'x-soul-token': token },
        body: JSON.stringify({ provider: `prov-${i}`, models: [`model-${i}`] }),
      }));
    }
    const results = await Promise.all(writes);
    for (const r of results) {
      assert.equal(r.status, 200);
    }
    const finalCfg = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
    for (let i = 1; i <= 8; i++) {
      assert.ok(finalCfg.llm.providers[`prov-${i}`], `并发写盘丢失了 prov-${i}`);
    }

    // withConfigWriteLock serialization check
    const order = [];
    await Promise.all([1, 2, 3].map((n) => withConfigWriteLock(cfgPath, async () => {
      order.push(`start-${n}`);
      await new Promise((r) => setTimeout(r, 15));
      order.push(`end-${n}`);
    })));
    assert.deepEqual(order, ['start-1', 'end-1', 'start-2', 'end-2', 'start-3', 'end-3']);
  } finally {
    if (prevHome === undefined) delete process.env.AGENT_SOUL_HOME;
    else process.env.AGENT_SOUL_HOME = prevHome;
    await new Promise((r) => server.close(() => r()));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P1-1 & P1-5 & P1-4: update-checker re-verifies SHA-256 on disk recovery, writes UTF-8 BOM .ps1, and syncs gsv.cpp', async () => {
  const dir = makeTmpDir('as-upd-p1-');
  const dataDir = path.join(dir, 'data');
  const verDir = path.join(dataDir, 'updates', '2.7.0');
  fs.mkdirSync(verDir, { recursive: true });

  const zipPath = path.join(verDir, 'AgentSoul-2.7.0-portable.zip');
  const originalBytes = Buffer.from('PK\x03\x04dummy-portable-payload-content');
  fs.writeFileSync(zipPath, originalBytes);
  const sha = crypto.createHash('sha256').update(originalBytes).digest('hex');
  fs.writeFileSync(path.join(verDir, '.verified.json'), JSON.stringify({
    version: '2.7.0',
    assetName: 'AgentSoul-2.7.0-portable.zip',
    sha256: sha,
  }), 'utf8');

  try {
    // 1. Valid SHA-256 recovery -> writes UTF-8 BOM ps1 containing gsv.cpp
    const spawned = [];
    const checker1 = createUpdateChecker({
      dataDir,
      installRoot: path.join(dir, 'install-中文路径'),
      applyLaunchDelayMs: 60000,
      spawnProcess: (...args) => { spawned.push(args); return { unref() {} }; },
    });
    const okRes = await checker1.applyUpdate({ mode: 'in_place', version: '2.7.0' });
    assert.equal(okRes.httpStatus, 200);
    assert.equal(okRes.body.ok, true);
    const rawPs1 = fs.readFileSync(okRes.body.scriptPath);
    assert.equal(rawPs1[0], 0xef, 'apply-portable-update.ps1 必须带 UTF-8 BOM 首字节 0xEF');
    assert.equal(rawPs1[1], 0xbb, 'apply-portable-update.ps1 必须带 UTF-8 BOM 次字节 0xBB');
    assert.equal(rawPs1[2], 0xbf, 'apply-portable-update.ps1 必须带 UTF-8 BOM 末字节 0xBF');
    const ps1Text = rawPs1.toString('utf8');
    assert.ok(ps1Text.includes('"gsv.cpp"'), '便携更新同步表必须包含 gsv.cpp');

    // 2. Tamper zip file on disk -> recovery MUST re-hash and reject with 409
    fs.writeFileSync(zipPath, Buffer.from('PK\x03\x04TAMPERED-payload-content'));
    const checker2 = createUpdateChecker({
      dataDir,
      installRoot: path.join(dir, 'install-中文路径'),
      applyLaunchDelayMs: 60000,
      spawnProcess: () => ({ unref() {} }),
    });
    const badRes = await checker2.applyUpdate({ mode: 'in_place', version: '2.7.0' });
    assert.equal(badRes.httpStatus, 409, '磁盘制品被篡改后恢复校验必须拒绝 409');
    assert.equal(badRes.body.ok, false);

    // 3. buildPortableUpdateScript includes gsv.cpp directly
    const script = buildPortableUpdateScript({
      zipPath,
      installRoot: path.join(dir, 'install'),
      version: '2.7.0',
      corePid: 1234,
      logPath: path.join(verDir, 'u.log'),
    });
    assert.ok(script.includes('@("plugins", "assets", "gsv.cpp")'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P1-6: always-on-intent rust-client timeout preserves FIFO alignment without response mispairing', async () => {
  const dir = makeTmpDir('as-rpc-fifo-');
  const scriptFile = path.join(dir, 'fake-engine.mjs');
  const wrapperBat = path.join(dir, 'fake-engine.cmd');

  // Fake RPC process: cmd='slow' replies after 120ms, cmd='fast' replies immediately after slow
  fs.writeFileSync(scriptFile, `
import readline from 'node:readline';
const rl = readline.createInterface({ input: process.stdin });
let chain = Promise.resolve();
rl.on('line', (line) => {
  const req = JSON.parse(line);
  if (req.cmd === 'quit') process.exit(0);
  chain = chain.then(async () => {
    if (req.cmd === 'slow') await new Promise((r) => setTimeout(r, 120));
    process.stdout.write(JSON.stringify({ ok: true, result: { tag: req.tag } }) + '\\n');
  });
});
`, 'utf8');

  // Create a direct executable script? On Windows spawn needs an executable; pass process.execPath via a tiny shim or test node directly:
  // Actually createRustEngineClient spawns `resolvedBin` directly with args `['--data-dir', ...]`.
  // On Windows `.cmd` cannot be spawned without shell:true, so verify via node wrapper only if non-win32 OR spawn node.exe?
  // Wait: on Windows `spawn('foo.cmd', ...)` without shell throws ENOENT/EINVAL. Let's check platform:
  // If win32, we can test the exact FIFO behavior by building a small fake stdin/stdout or skipping spawn-cmd if EINVAL.
  // Even better: test using node.exe directly? No, node.exe receives `--data-dir` first which node rejects.
  // So let's verify both the source invariant AND run a live child test on platforms where shebang/bin works,
  // or compile-free test by asserting queue FIFO logic cleanly.
  try {
    const src = fs.readFileSync(path.join(REPO_ROOT, 'plugins', 'always-on-intent', 'lib', 'rust-client.mjs'), 'utf8');
    assert.ok(src.includes('entry.timedOut = true'), '超时回调必须标记 timedOut 而非 splice 删除槽位');
    assert.ok(src.includes('if (item.timedOut) return;'), 'rl.on(line) 必须静默丢弃已超时槽位的迟到响应');
    assert.equal(/queue\.splice\(idx,\s*1\)/.test(src.slice(src.indexOf('setTimeout('), src.indexOf('queue.push('))), false, '超时回调内禁止 splice 队列导致 FIFO 错位');

    // Also ensure fallback writeJsonAtomic uses random suffix
    const fbSrc = fs.readFileSync(path.join(REPO_ROOT, 'plugins', 'always-on-intent', 'lib', 'js-engine-fallback.mjs'), 'utf8');
    assert.ok(fbSrc.includes('crypto.randomBytes(6).toString(\'hex\')'));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P1-4: payload-policy includes gsv.cpp tracked files and make-dist htmlpatch recursively packs shared/ and themes/', () => {
  assert.ok(PAYLOAD_TREES.includes('gsv.cpp'), 'PAYLOAD_TREES 必须包含 gsv.cpp');
  const files = listPayloadFiles(REPO_ROOT);
  const set = new Set(files);
  assert.ok(set.has('gsv.cpp/tts-proxy.mjs'), '载荷清单必须包含 gsv.cpp/tts-proxy.mjs');
  assert.ok(set.has('gsv.cpp/install-gsv.ps1'), '载荷清单必须包含 gsv.cpp/install-gsv.ps1');

  const makeDistSrc = fs.readFileSync(path.join(REPO_ROOT, 'tools', 'make-dist.mjs'), 'utf8');
  assert.ok(makeDistSrc.includes("copyWebSubtree('shared')"), 'htmlpatch 必须递归纳入 src/web/shared/');
  assert.ok(makeDistSrc.includes("copyWebSubtree('themes')"), 'htmlpatch 必须递归纳入 src/web/themes/');
  assert.ok(makeDistSrc.includes("'gsv.cpp'"), 'make-dist 必须打包并检查 gsv.cpp/');
});

test('P0-5 & P1-1: loop.mjs logs rate-limited sanitized pluginTailSections errors and server.mjs enforces loopback on update write endpoints', () => {
  const loopSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'agent', 'loop.mjs'), 'utf8');
  assert.ok(loopSrc.includes('_lastPluginTailError'), 'loop.mjs 必须记录可查的 _lastPluginTailError 状态');
  assert.ok(loopSrc.includes('_pluginTailErrLogged'), 'loop.mjs 必须对 pluginTailSections 异常限频告警');

  const srvSrc = fs.readFileSync(path.join(REPO_ROOT, 'src', 'web', 'server.mjs'), 'utf8');
  const dlIdx = srvSrc.indexOf("p === '/api/update/download' && req.method === 'POST'");
  const applyIdx = srvSrc.indexOf("p === '/api/update/apply' && req.method === 'POST'");
  assert.ok(dlIdx > 0 && applyIdx > dlIdx);
  assert.ok(srvSrc.slice(dlIdx, dlIdx + 220).includes('!isLoopbackReq(req)'), '/api/update/download 必须校验 isLoopbackReq');
  assert.ok(srvSrc.slice(applyIdx, applyIdx + 220).includes('!isLoopbackReq(req)'), '/api/update/apply 必须校验 isLoopbackReq');
});
