import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { createKernelClient, findKernelBinary } from '../src/native/kernel-client.mjs';
import { createDshTurboController } from '../src/native/dsh-turbo.mjs';
import { findUserPathsInBinary } from '../tools/dist-sign.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function requireKernelBinary(t) {
  const bin = findKernelBinary({ root: REPO_ROOT });
  if (bin) return bin;
  if (process.env.AGENT_SOUL_ALLOW_RUST_SKIP === '1') {
    t.skip('AGENT_SOUL_ALLOW_RUST_SKIP=1: agent-soul-kernel binary not found');
    return null;
  }
  assert.fail(
    'agent-soul-kernel binary not found via findKernelBinary({ root: REPO_ROOT }). '
    + 'Build bin/agent-soul-kernel(.exe) first, or set AGENT_SOUL_ALLOW_RUST_SKIP=1 to explicitly allow skipping.',
  );
}

function httpRequest(port, method, reqPath, { headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const payload = body == null
      ? null
      : (Buffer.isBuffer(body) ? body : Buffer.from(typeof body === 'string' ? body : JSON.stringify(body), 'utf8'));
    const mergedHeaders = { ...headers };
    if (payload && mergedHeaders['Content-Length'] === undefined) {
      mergedHeaders['Content-Length'] = payload.length;
    }
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method,
      agent: false,
      headers: mergedHeaders,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const buf = Buffer.concat(chunks);
        resolve({
          status: res.statusCode,
          headers: res.headers,
          body: buf.toString('utf8'),
          raw: buf,
        });
      });
    });
    req.on('error', reject);
    if (payload) req.write(payload);
    req.end();
  });
}

function getUnusedLoopbackPort() {
  return new Promise((resolve, reject) => {
    const srv = net.createServer();
    srv.unref();
    srv.on('error', reject);
    srv.listen(0, '127.0.0.1', () => {
      const { port } = srv.address();
      srv.close(() => resolve(port));
    });
  });
}

function spawnRawKernel(bin, args) {
  return new Promise((resolve, reject) => {
    const child = spawn(bin, args, {
      windowsHide: true,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    let buf = '';
    const timer = setTimeout(() => {
      try { child.kill('SIGKILL'); } catch {}
      reject(new Error('kernel startup timeout'));
    }, 5000);
    child.on('error', (err) => {
      clearTimeout(timer);
      reject(err);
    });
    child.stdout.on('data', (chunk) => {
      buf += chunk.toString('utf8');
      const nl = buf.indexOf('\n');
      if (nl < 0) return;
      const line = buf.slice(0, nl).trim();
      try {
        const info = JSON.parse(line);
        if (info && info.ready && info.port > 0) {
          clearTimeout(timer);
          resolve({ child, info });
        }
      } catch {}
    });
  });
}

test('Rust kernel v0.4.0: binary zero user-path leak & health version/features', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  // Verify zero local user-directory leaks inside compiled binary
  const leaked = findUserPathsInBinary(bin);
  assert.deepEqual(leaked, [], `unexpected user path leak in binary: ${JSON.stringify(leaked)}`);

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-v040-health-'));
  const kernel = createKernelClient({ binPath: bin, dataDir: dir });
  try {
    assert.equal(await kernel.start(5000), true);
    const hl = await kernel.health();
    assert.equal(hl.ok, true);
    assert.equal(hl.engine, 'rust');
    const cargoToml = fs.readFileSync(path.resolve(REPO_ROOT, 'native/agent-soul-kernel/Cargo.toml'), 'utf8');
    const cargoVerMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);
    assert.ok(cargoVerMatch, 'Cargo.toml should declare package version');
    assert.equal(hl.version, cargoVerMatch[1]);
    assert.ok(Array.isArray(hl.features));
    for (const feat of ['index', 'search-2gram', 'diagnose-stream', 'peer-probe', 'dsh-turbo-proxy', 'fs-sweep']) {
      assert.ok(hl.features.includes(feat), `missing feature: ${feat}`);
    }
  } finally {
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Rust kernel v0.4.0: native Tokio peer probe (online 200, offline failure circuit, SSRF 400)', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-peer-probe-'));
  const kernel = createKernelClient({ binPath: bin, dataDir: dir });
  const turbo = createDshTurboController({ kernel });

  const mockPeer = http.createServer((req, res) => {
    if (req.url === '/ok') {
      res.writeHead(200, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({ alive: true }));
    } else {
      res.writeHead(503, { 'Content-Type': 'text/plain' });
      res.end('busy');
    }
  });
  await new Promise((r) => mockPeer.listen(0, '127.0.0.1', r));
  const peerPort = mockPeer.address().port;

  try {
    assert.equal(await kernel.start(5000), true);
    assert.equal(turbo.isAvailable(), true);

    // 1. Online 200 probe
    const r1 = await turbo.probePeer({
      id: 'dsh',
      url: `http://127.0.0.1:${peerPort}/ok`,
      timeoutMs: 1000,
    });
    assert.equal(r1.ok, true);
    assert.equal(r1.httpStatus, 200);
    assert.equal(r1.peer.id, 'dsh');
    assert.equal(r1.peer.online, true);
    assert.equal(r1.peer.statusCode, 200);
    assert.equal(r1.peer.consecutiveFailures, 0);
    assert.equal(r1.peer.circuitOpen, false);
    assert.equal(r1.peer.lastError, null);
    assert.ok(r1.peer.lastOkAtMs > 0);
    assert.ok(r1.peer.checkedAtMs >= r1.peer.lastOkAtMs);

    // 2. Status snapshot reflects tracked peer
    const snap1 = await turbo.getPeerStatus();
    assert.equal(snap1.ok, true);
    assert.equal(snap1.count, 1);
    assert.equal(snap1.peers[0].id, 'dsh');
    assert.equal(snap1.peers[0].online, true);

    // 3. Close mock peer -> consecutive failure counting & circuit breaker at 3
    mockPeer.closeAllConnections?.();
    await new Promise((r) => mockPeer.close(r));

    for (let attempt = 1; attempt <= 3; attempt++) {
      const rf = await turbo.probePeer({
        id: 'dsh',
        url: `http://127.0.0.1:${peerPort}/ok`,
        timeoutMs: 250,
      });
      assert.equal(rf.ok, true);
      assert.equal(rf.peer.online, false);
      assert.equal(rf.peer.consecutiveFailures, attempt);
      assert.equal(rf.peer.circuitOpen, attempt >= 3);
      assert.ok(typeof rf.peer.lastError === 'string' && rf.peer.lastError.length > 0);
      assert.ok(rf.peer.lastOkAtMs > 0, 'lastOkAtMs should preserve last healthy timestamp');
    }

    // 4. Reject SSRF attempts with HTTP 400
    const ssrfUrls = [
      'http://example.com/',
      'http://169.254.169.254/latest/meta-data/',
      'http://127.0.0.1@evil.com:80/',
      'https://127.0.0.1:7310/',
      'http://192.168.1.1:8080/',
    ];
    for (const badUrl of ssrfUrls) {
      const bad = await turbo.probePeer({ id: 'ssrf-test', url: badUrl, timeoutMs: 300 });
      assert.equal(bad.ok, false, `expected rejection for ${badUrl}`);
      assert.equal(bad.httpStatus, 400, `expected HTTP 400 for ${badUrl}, got ${bad.httpStatus}`);
    }
  } finally {
    try { mockPeer.close(); } catch {}
    turbo.dispose();
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Rust kernel v0.4.0: DSH turbo proxy cold-start takeover, hot cutover, static LRU cache, POST, purge & WS tunnel', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-dsh-turbo-'));
  const kernel = createKernelClient({ binPath: bin, dataDir: dir });
  const turbo = createDshTurboController({ kernel });
  const dshPort = await getUnusedLoopbackPort();
  let mockDsh = null;

  try {
    assert.equal(await kernel.start(5000), true);

    // 0. Reject non-loopback upstreamUrl with HTTP 400
    const badStart = await turbo.startProxy({
      listenPort: 0,
      upstreamUrl: 'http://example.com:3080',
      soulUrl: 'http://127.0.0.1:7310',
    });
    assert.equal(badStart.ok, false);
    assert.equal(badStart.httpStatus, 400);

    // 1. Start DSH turbo proxy pointing to not-yet-started mock DSH port
    const started = await turbo.startProxy({
      listenPort: 0,
      upstreamUrl: `http://127.0.0.1:${dshPort}`,
      soulUrl: 'http://127.0.0.1:7310',
    });
    assert.equal(started.ok, true);
    assert.equal(started.running, true);
    assert.ok(started.listenPort > 0);
    assert.equal(started.upstreamOnline, false);
    const proxyPort = started.listenPort;

    // 2. Cold-start stage: browser GET / -> HTTP 503 + Retry-After: 2 + moonlit glass page
    const coldHtml = await httpRequest(proxyPort, 'GET', '/', {
      headers: { Accept: 'text/html,application/xhtml+xml' },
    });
    assert.equal(coldHtml.status, 503);
    assert.equal(coldHtml.headers['retry-after'], '2');
    assert.match(String(coldHtml.headers['content-type'] || ''), /text\/html/i);
    assert.ok(coldHtml.body.includes('DSH 正在极速唤醒'));
    assert.ok(coldHtml.body.includes('/__turbo/health'));
    assert.ok(coldHtml.body.includes('AgentSoul 原生工作台'));
    assert.ok(coldHtml.body.includes('http://127.0.0.1:7310'));

    // Cold-start stage: /__turbo/health reports upstreamOnline: false
    const hCold = await turbo.getTurboHealth(proxyPort);
    assert.equal(hCold.ok, true);
    assert.equal(hCold.turbo, true);
    assert.equal(hCold.upstreamOnline, false);
    assert.equal(hCold.cacheHits, 0);
    assert.equal(hCold.cacheEntries, 0);
    assert.equal(typeof hCold.rssMb, 'number');

    // Cold-start stage: explicit JSON request gets 503 JSON
    const coldJson = await httpRequest(proxyPort, 'GET', '/api/status', {
      headers: { Accept: 'application/json' },
    });
    assert.equal(coldJson.status, 503);
    const coldJsonBody = JSON.parse(coldJson.body);
    assert.equal(coldJsonBody.ok, false);
    assert.equal(coldJsonBody.coldStart, true);
    assert.equal(coldJsonBody.upstreamOnline, false);

    // 3. Bring up mock DSH HTTP + Static Asset + WebSocket server on dshPort
    let jsHits = 0;
    let noStoreHits = 0;
    mockDsh = http.createServer((req, res) => {
      if (req.url === '/' || req.url.startsWith('/workspace?')) {
        res.writeHead(200, { 'Content-Type': 'application/json', 'X-Mock-Upstream': 'dsh-v1' });
        res.end(JSON.stringify({ path: req.url, method: req.method, host: req.headers.host }));
        return;
      }
      if (req.url === '/assets/app.js?v=1') {
        jsHits += 1;
        res.writeHead(200, { 'Content-Type': 'application/javascript; charset=utf-8' });
        res.end(`console.log("dsh-bundle-hit-${jsHits}");`);
        return;
      }
      if (req.url === '/assets/secret.js') {
        noStoreHits += 1;
        res.writeHead(200, {
          'Content-Type': 'application/javascript',
          'Cache-Control': 'no-store',
        });
        res.end(`console.log("no-store-${noStoreHits}");`);
        return;
      }
      if (req.method === 'POST' && req.url.startsWith('/api/echo')) {
        const chunks = [];
        req.on('data', (c) => chunks.push(c));
        req.on('end', () => {
          const parsed = JSON.parse(Buffer.concat(chunks).toString('utf8'));
          res.writeHead(201, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({
            echoed: parsed,
            url: req.url,
            customHeader: req.headers['x-client-tag'] || '',
          }));
        });
        return;
      }
      res.writeHead(404, { 'Content-Type': 'text/plain' });
      res.end('not found');
    });

    // Support raw HTTP Upgrade WebSocket duplex echo on mock DSH
    mockDsh.on('upgrade', (req, socket) => {
      socket.write(
        'HTTP/1.1 101 Switching Protocols\r\n'
        + 'Upgrade: websocket\r\n'
        + 'Connection: Upgrade\r\n'
        + `X-WS-Url: ${req.url}\r\n`
        + 'Sec-WebSocket-Accept: mock-accept-key\r\n\r\n',
      );
      socket.on('data', (chunk) => {
        socket.write(Buffer.concat([Buffer.from('echo:'), chunk]));
      });
      socket.on('end', () => socket.end());
      socket.on('error', () => {});
    });

    await new Promise((r) => mockDsh.listen(dshPort, '127.0.0.1', r));

    // 4. Instant hot cutover: /__turbo/health flips to upstreamOnline: true
    const hWarm = await turbo.getTurboHealth(proxyPort);
    assert.equal(hWarm.ok, true);
    assert.equal(hWarm.upstreamOnline, true);

    // Query parameter (?token=abc) preservation
    const qRes = await httpRequest(proxyPort, 'GET', '/workspace?token=abc&mode=fast');
    assert.equal(qRes.status, 200);
    assert.equal(qRes.headers['x-mock-upstream'], 'dsh-v1');
    const qBody = JSON.parse(qRes.body);
    assert.equal(qBody.path, '/workspace?token=abc&mode=fast');
    assert.equal(qBody.host, `127.0.0.1:${dshPort}`);

    // 5. Static asset LRU cache: first request MISS -> second request HIT (upstream count unchanged)
    const js1 = await httpRequest(proxyPort, 'GET', '/assets/app.js?v=1');
    assert.equal(js1.status, 200);
    assert.equal(js1.headers['x-dsh-turbo-cache'], 'MISS');
    assert.equal(js1.body, 'console.log("dsh-bundle-hit-1");');
    assert.equal(jsHits, 1);

    const js2 = await httpRequest(proxyPort, 'GET', '/assets/app.js?v=1');
    assert.equal(js2.status, 200);
    assert.equal(js2.headers['x-dsh-turbo-cache'], 'HIT');
    assert.equal(js2.body, 'console.log("dsh-bundle-hit-1");');
    assert.equal(jsHits, 1, 'cached static asset must not hit upstream');

    // no-store static asset bypasses cache
    const ns1 = await httpRequest(proxyPort, 'GET', '/assets/secret.js');
    const ns2 = await httpRequest(proxyPort, 'GET', '/assets/secret.js');
    assert.equal(ns1.headers['x-dsh-turbo-cache'], 'BYPASS');
    assert.equal(ns2.headers['x-dsh-turbo-cache'], 'BYPASS');
    assert.equal(noStoreHits, 2);

    // 6. POST JSON full passthrough (preserving query + custom header + status 201)
    const postRes = await httpRequest(proxyPort, 'POST', '/api/echo?token=abc', {
      headers: {
        'Content-Type': 'application/json',
        'X-Client-Tag': 'dualcore-p4',
      },
      body: { msg: 'hello-rust-turbo', n: 42 },
    });
    assert.equal(postRes.status, 201);
    const postBody = JSON.parse(postRes.body);
    assert.deepEqual(postBody.echoed, { msg: 'hello-rust-turbo', n: 42 });
    assert.equal(postBody.url, '/api/echo?token=abc');
    assert.equal(postBody.customHeader, 'dualcore-p4');

    // 7. Purge cache -> subsequent static request becomes MISS again
    const stBeforePurge = await turbo.getProxyStatus();
    assert.equal(stBeforePurge.ok, true);
    assert.equal(stBeforePurge.cacheEntries, 1);
    assert.ok(stBeforePurge.cacheBytes > 0);
    assert.equal(stBeforePurge.cacheHits, 1);
    assert.ok(stBeforePurge.coldStartServed >= 2);

    const purged = await turbo.purgeCache();
    assert.equal(purged.ok, true);
    assert.equal(purged.purgedEntries, 1);
    assert.equal(purged.cacheEntries, 0);

    const js3 = await httpRequest(proxyPort, 'GET', '/assets/app.js?v=1');
    assert.equal(js3.status, 200);
    assert.equal(js3.headers['x-dsh-turbo-cache'], 'MISS');
    assert.equal(js3.body, 'console.log("dsh-bundle-hit-2");');
    assert.equal(jsHits, 2);

    // 8. WebSocket Upgrade full-duplex raw byte tunnel passthrough
    const wsEcho = await new Promise((resolve, reject) => {
      const sock = net.connect(proxyPort, '127.0.0.1');
      let gotUpgrade = false;
      let headerBuf = '';
      const timer = setTimeout(() => {
        sock.destroy();
        reject(new Error('websocket tunnel timeout'));
      }, 3000);

      sock.on('error', (err) => {
        clearTimeout(timer);
        reject(err);
      });
      sock.on('connect', () => {
        sock.write(
          'GET /ws/live?token=abc HTTP/1.1\r\n'
          + `Host: 127.0.0.1:${proxyPort}\r\n`
          + 'Upgrade: websocket\r\n'
          + 'Connection: Upgrade\r\n'
          + 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n'
          + 'Sec-WebSocket-Version: 13\r\n\r\n',
        );
      });
      sock.on('data', (chunk) => {
        if (!gotUpgrade) {
          headerBuf += chunk.toString('utf8');
          const idx = headerBuf.indexOf('\r\n\r\n');
          if (idx >= 0) {
            gotUpgrade = true;
            const head = headerBuf.slice(0, idx);
            if (!head.startsWith('HTTP/1.1 101') || !head.includes('/ws/live?token=abc')) {
              clearTimeout(timer);
              sock.destroy();
              reject(new Error('unexpected upgrade response: ' + head));
              return;
            }
            sock.write('ping-turbo-ws');
          }
        } else {
          clearTimeout(timer);
          const msg = chunk.toString('utf8');
          sock.end();
          resolve(msg);
        }
      });
    });
    assert.equal(wsEcho, 'echo:ping-turbo-ws');

    // 9. Stop proxy cleanly
    const stopped = await turbo.stopProxy();
    assert.equal(stopped.ok, true);
    assert.equal(stopped.running, false);

    const stAfterStop = await turbo.getProxyStatus();
    assert.equal(stAfterStop.ok, true);
    assert.equal(stAfterStop.running, false);
  } finally {
    if (mockDsh) {
      mockDsh.closeAllConnections?.();
      await new Promise((r) => mockDsh.close(r));
    }
    turbo.dispose();
    await kernel.stop();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Rust kernel v0.4.0: CLI flags --dsh-proxy-port/--dsh-upstream/--soul-url start proxy & exit cleanly', async (t) => {
  const bin = requireKernelBinary(t);
  if (!bin) return;

  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-rust-cli-turbo-'));
  const unusedPort = await getUnusedLoopbackPort();
  const { child, info } = await spawnRawKernel(bin, [
    '--data-dir', dir,
    '--port', '0',
    '--dsh-proxy-port', '0',
    '--dsh-upstream', `http://127.0.0.1:${unusedPort}`,
    '--soul-url', 'http://127.0.0.1:7310',
  ]);

  try {
    assert.ok(info.port > 0);
    assert.ok(info.dshProxyPort > 0, 'CLI startup JSON should include dshProxyPort');

    const healthRes = await httpRequest(info.dshProxyPort, 'GET', '/__turbo/health');
    assert.equal(healthRes.status, 200);
    const healthJson = JSON.parse(healthRes.body);
    assert.equal(healthJson.ok, true);
    assert.equal(healthJson.turbo, true);
    assert.equal(healthJson.upstreamOnline, false);
    assert.equal(healthJson.upstreamUrl, `http://127.0.0.1:${unusedPort}`);

    // Graceful shutdown must tear down both kernel and turbo proxy with exit code 0
    const exitP = new Promise((r) => child.once('exit', (code) => r(code)));
    await httpRequest(info.port, 'POST', '/kernel/shutdown', {
      headers: { 'Content-Type': 'application/json' },
      body: {},
    });
    const code = await Promise.race([
      exitP,
      new Promise((r) => setTimeout(() => r('timeout'), 3000)),
    ]);
    if (code === 'timeout') {
      try { child.kill('SIGKILL'); } catch {}
    }
    assert.equal(code, 0, 'kernel + CLI turbo proxy must exit cleanly with code 0');
  } finally {
    if (child.exitCode === null && child.signalCode === null) {
      try { child.kill('SIGKILL'); } catch {}
    }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
