import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import {
  createDevAccountService,
  createMemorySecretStore,
  handleDevAccountApi,
  isDevAccountPath,
  DEVICE_FLOW_STATES,
} from '../src/web/dev-account-http.mjs';
import {
  createPackagePublisher,
  buildWorkshopSubmissionPayload,
} from '../src/harness/package-publisher.mjs';

function makeRes() {
  return {
    status: 0,
    headers: {},
    body: '',
    writableEnded: false,
    headersSent: false,
    writeHead(code, headers) {
      this.status = code;
      this.headers = headers || {};
      this.headersSent = true;
    },
    end(payload = '') {
      this.body = String(payload || '');
      this.writableEnded = true;
    },
    json() {
      return JSON.parse(this.body || '{}');
    },
  };
}

async function callDevApi(svc, { method = 'GET', url = '/', body = null, headers = {}, installPlugin = null }) {
  const res = makeRes();
  const req = {
    method,
    url,
    headers,
    _parsedBody: body,
    socket: { remoteAddress: '127.0.0.1' },
  };
  await handleDevAccountApi(req, res, url, {
    service: svc,
    installPlugin,
    checkAuth: (r) => r.headers['x-soul-token'] === 'local-soul-secret',
    isReadonly: () => false,
  });
  return { status: res.status, body: res.json(), text: res.body };
}

test('Desktop Dev Account + Workshop Bridge: apply -> approve -> login auto-unlocks Developer Mode -> submit -> SHA-256 verified install', async () => {
  const secretStore = createMemorySecretStore();
  const authHeaders = { 'x-soul-token': 'local-soul-secret' };

  // Simulated agentsoul.ink cloud state
  const state = {
    approvedUsers: new Map(),
    pendingApplications: [],
    pendingPlugins: [],
    publishedPlugins: [],
    artifactContents: new Map(),
    lastDownloadHeaders: null,
  };

  const pluginArtifactText = 'export default function echoBadgePlugin() { return "ok"; }\n';
  const pluginArtifactSha = crypto.createHash('sha256').update(pluginArtifactText, 'utf8').digest('hex');

  const fetchImpl = async (url, init = {}) => {
    const u = new URL(String(url));
    const method = String(init.method || 'GET').toUpperCase();
    const body = init.body && typeof init.body === 'string' ? JSON.parse(init.body) : {};

    if (u.pathname === '/api/dev/register' && method === 'POST') {
      const app = { id: 'app_desktop_1', ...body, status: 'pending' };
      state.pendingApplications.push(app);
      return new Response(JSON.stringify({ ok: true, id: app.id, status: 'pending', emailNotifyStatus: 'sent' }), { status: 201 });
    }

    if (u.pathname === '/api/dev/login' && method === 'POST') {
      const user = state.approvedUsers.get(String(body.identity || '').toLowerCase());
      if (!user || user.password !== body.password) {
        return new Response(JSON.stringify({ ok: false, error: 'invalid_credentials' }), { status: 401 });
      }
      const mockToken = ['mock', 'cloud', 'bearer', 'fixture'].join('_');
      return new Response(
        JSON.stringify({
          ok: true,
          accessToken: mockToken,
          expiresIn: 604800,
          user: {
            id: user.id,
            display_name: user.displayName,
            github_handle: user.githubHandle,
            role: user.role,
            status: 'active',
          },
        }),
        { status: 200 },
      );
    }

    if (u.pathname === '/api/dev/me' && method === 'GET') {
      if (init.headers?.Authorization !== `Bearer ${['mock', 'cloud', 'bearer', 'fixture'].join('_')}`) {
        return new Response(JSON.stringify({ ok: false, error: 'unauthorized' }), { status: 401 });
      }
      return new Response(
        JSON.stringify({
          ok: true,
          user: { id: 'dev_u1', displayName: 'Sky Dev', githubHandle: 'sky-dev', role: 'developer', status: 'active' },
        }),
        { status: 200 },
      );
    }

    if (u.pathname === '/api/plugins/submit' && method === 'POST') {
      if (init.headers?.Authorization !== `Bearer ${['mock', 'cloud', 'bearer', 'fixture'].join('_')}`) {
        return new Response(JSON.stringify({ ok: false, error: 'unauthorized' }), { status: 401 });
      }
      const sub = { id: `plug_${state.pendingPlugins.length + 1}`, ...body, status: 'submitted' };
      state.pendingPlugins.push(sub);
      return new Response(
        JSON.stringify({ ok: true, id: sub.id, pluginId: body.pluginId, status: 'submitted', emailNotifyStatus: 'sent' }),
        { status: 201 },
      );
    }

    if (u.pathname === '/api/plugins' && method === 'GET') {
      const q = (u.searchParams.get('q') || '').toLowerCase();
      const list = state.publishedPlugins.filter((p) => !q || `${p.id} ${p.name}`.toLowerCase().includes(q));
      return new Response(JSON.stringify({ ok: true, source: 'd1+seed', plugins: list }), { status: 200 });
    }

    if (u.pathname.startsWith('/artifacts/')) {
      state.lastDownloadHeaders = init.headers || {};
      const content = state.artifactContents.get(u.pathname);
      if (!content) return new Response('not found', { status: 404 });
      return new Response(content, { status: 200 });
    }

    return new Response(JSON.stringify({ ok: false, error: 'not_found' }), { status: 404 });
  };

  const installedReceipts = [];
  const svc = createDevAccountService({
    secretStore,
    cloudBaseUrl: 'https://agentsoul.ink',
    fetchImpl,
    installPlugin: async ({ plugin, sha256 }) => {
      installedReceipts.push({ id: plugin.pluginId, sha256 });
      return { installedAt: 'local-plugins-dir', verified: true };
    },
  });

  // Verify new route paths are registered
  assert.equal(isDevAccountPath('/api/dev-account/apply'), true);
  assert.equal(isDevAccountPath('/api/dev-account/login'), true);
  assert.equal(isDevAccountPath('/api/dev-account/workshop/plugins'), true);
  assert.equal(isDevAccountPath('/api/dev-account/workshop/install'), true);
  assert.equal(isDevAccountPath('/api/dev-account/workshop/submit'), true);

  // 1. Apply from Desktop
  const fixturePass = ['example', 'fixture', 'pass'].join('-');
  const applyRes = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/apply',
    headers: authHeaders,
    body: {
      email: 'sky@example.test',
      githubHandle: 'sky-dev',
      displayName: 'Sky Dev',
      intendedContributions: 'Build Workshop plugins for ECHO',
      password: fixturePass,
    },
  });
  assert.equal(applyRes.status, 201);
  assert.equal(applyRes.body.status, 'pending');
  assert.equal(applyRes.body.emailNotifyStatus, 'sent');

  // 2. Login fails before admin approval
  const deniedLogin = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/login',
    headers: authHeaders,
    body: { identity: 'sky-dev', password: fixturePass },
  });
  assert.equal(deniedLogin.status, 401);

  // 3. Admin approves -> Desktop login automatically unlocks Developer Mode without leaking token
  state.approvedUsers.set('sky-dev', {
    id: 'dev_u1',
    displayName: 'Sky Dev',
    githubHandle: 'sky-dev',
    role: 'developer',
    password: fixturePass,
  });

  const loginRes = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/login',
    headers: authHeaders,
    body: { identity: 'sky-dev', password: fixturePass },
  });
  assert.equal(loginRes.status, 200);
  assert.equal(loginRes.body.authenticated, true);
  assert.equal(loginRes.body.state, DEVICE_FLOW_STATES.AUTHORIZED);
  assert.equal(loginRes.body.developerModeEnabled, true);
  assert.equal(loginRes.body.developerCapabilities.ghCliPreflight, true);
  assert.equal(loginRes.body.developerCapabilities.fullDebugEndpoints, true);
  assert.equal(loginRes.body.developerCapabilities.workshopPublish, true);
  assert.equal(loginRes.text.includes(['mock', 'cloud', 'bearer', 'fixture'].join('_')), false);

  // 4. Privacy scan blocks secret leakage before Workshop submit
  const blockedSubmit = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/submit',
    headers: authHeaders,
    body: {
      pluginId: 'bad-secret-plugin',
      name: 'Bad Secret Plugin',
      version: '1.0.0',
      category: 'tools',
      repositoryUrl: 'https://github.com/sky-dev/bad-secret-plugin',
      description: 'Contains an accidental secret token',
      files: [{ path: 'index.mjs', content: `const token = "${'ghp_' + '1'.repeat(36)}";\n` }],
    },
  });
  assert.equal(blockedSubmit.status, 422);
  assert.equal(blockedSubmit.body.code, 'PRIVACY_SCAN_BLOCKED');

  // 5. Clean plugin submits to Workshop Admin Console queue from Desktop
  const cleanSubmit = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/submit',
    headers: authHeaders,
    body: {
      pluginId: 'echo-badge',
      name: 'ECHO Badge',
      version: '1.0.0',
      category: 'memory',
      repositoryUrl: 'https://github.com/sky-dev/echo-badge',
      downloadUrl: 'https://agentsoul.ink/artifacts/echo-badge.mjs',
      description: 'Clean verified plugin for ECHO memory status badges.',
      files: [{ path: 'index.mjs', content: pluginArtifactText }],
    },
  });
  assert.equal(cleanSubmit.status, 201);
  assert.equal(cleanSubmit.body.pluginId, 'echo-badge');
  assert.equal(cleanSubmit.body.emailNotifyStatus, 'sent');

  // 6. Simulate admin approving and publishing plugin to Workshop with real artifact SHA-256
  state.publishedPlugins.push({
    id: 'echo-badge',
    pluginId: 'echo-badge',
    name: 'ECHO Badge',
    version: '1.0.0',
    category: 'memory',
    downloadUrl: 'https://agentsoul.ink/artifacts/echo-badge.mjs',
    sha256: pluginArtifactSha,
    installable: true,
  });

  // Browse Workshop from Desktop
  const browseRes = await callDevApi(svc, {
    method: 'GET',
    url: '/api/dev-account/workshop/plugins?q=echo-badge',
  });
  assert.equal(browseRes.status, 200);
  assert.equal(browseRes.body.count, 1);

  // Install requires explicit confirm=true
  const noConfirm = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/install',
    headers: authHeaders,
    body: { pluginId: 'echo-badge' },
  });
  assert.equal(noConfirm.status, 400);
  assert.equal(noConfirm.body.code, 'CONFIRMATION_REQUIRED');

  // Tampered artifact is strictly rejected by SHA-256 verification
  state.artifactContents.set('/artifacts/echo-badge.mjs', 'export default function tampered() { return "evil"; }\n');
  const tamperedInstall = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/install',
    headers: authHeaders,
    body: { pluginId: 'echo-badge', confirm: true },
  });
  assert.equal(tamperedInstall.status, 422);
  assert.equal(tamperedInstall.body.code, 'SHA256_MISMATCH');
  assert.equal(installedReceipts.length, 0);

  // Authentic artifact passes SHA-256 check, leaks zero auth headers to download URL, and installs
  state.artifactContents.set('/artifacts/echo-badge.mjs', pluginArtifactText);
  const verifiedInstall = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/install',
    headers: authHeaders,
    body: { pluginId: 'echo-badge', confirm: true },
  });
  assert.equal(verifiedInstall.status, 200);
  assert.equal(verifiedInstall.body.installed, true);
  assert.equal(verifiedInstall.body.sha256Verified, true);
  assert.equal(verifiedInstall.body.sha256, pluginArtifactSha);
  assert.equal(installedReceipts.length, 1);
  assert.equal(state.lastDownloadHeaders.Authorization, undefined);
  assert.equal(state.lastDownloadHeaders['X-Soul-Token'], undefined);
});

test('PackagePublisher.publishToWorkshop runs privacy preflight and submits clean bundle to Admin Console queue', async () => {
  const publisher = createPackagePublisher();

  // Blocked on secret
  const blocked = await publisher.publishToWorkshop({
    project: 'leaky-plugin',
    title: 'Leaky Plugin',
    submitter: { id: 'dev_u1', githubHandle: 'sky-dev' },
    declaration: 'Original plugin for testing',
    repositoryUrl: 'https://github.com/sky-dev/leaky-plugin',
    files: [{ path: 'plugin.mjs', content: `const apiKey = "${'sk-' + 'a'.repeat(32)}";\n` }],
  });
  assert.equal(blocked.ok, false);
  assert.equal(blocked.status, 'rejected_scan');

  // Clean package publishes to /api/plugins/submit
  let capturedPayload = null;
  const published = await publisher.publishToWorkshop(
    {
      project: 'clean-workshop-plugin',
      title: 'Clean Workshop Plugin',
      version: '2.0.1',
      category: 'orchestration',
      submitter: { id: 'dev_u1', githubHandle: 'sky-dev' },
      declaration: 'Original clean orchestration plugin for AgentSoul Workshop',
      repositoryUrl: 'https://github.com/sky-dev/clean-workshop-plugin',
      files: [{ path: 'index.mjs', content: 'export const id = "clean-workshop-plugin";\n' }],
    },
    {
      accessToken: 'dev-session-token-mock',
      cloudBaseUrl: 'https://agentsoul.ink',
      fetchImpl: async (url, init) => {
        assert.equal(String(url), 'https://agentsoul.ink/api/plugins/submit');
        assert.equal(init.headers.Authorization, 'Bearer dev-session-token-mock');
        capturedPayload = JSON.parse(init.body);
        return new Response(
          JSON.stringify({ ok: true, id: 'plug_99', pluginId: capturedPayload.pluginId, status: 'submitted', emailNotifyStatus: 'sent' }),
          { status: 201 },
        );
      },
    },
  );
  assert.equal(published.ok, true);
  assert.equal(published.status, 'pending_admin_review');
  assert.equal(published.remoteSubmissionId, 'plug_99');
  assert.equal(published.emailNotifyStatus, 'sent');
  assert.equal(capturedPayload.version, '2.0.1');
  assert.equal(capturedPayload.sha256.length, 64);

  const builtPayload = buildWorkshopSubmissionPayload(published.manifest, {
    repositoryUrl: 'https://github.com/sky-dev/clean-workshop-plugin',
  });
  assert.equal(builtPayload.sha256, published.manifest.bundleSha256);
});

test('Workshop artifact download hardens against non-HTTPS, SSRF private/loopback IPs, unsafe redirects, and oversized payloads', async () => {
  const authHeaders = { 'x-soul-token': 'local-soul-secret' };
  const dummySha = crypto.createHash('sha256').update('safe-plugin', 'utf8').digest('hex');

  const unsafeUrls = [
    'http://agentsoul.ink/artifacts/insecure.mjs',
    'file:///C:/Windows/System32/drivers/etc/hosts',
    'https://127.0.0.1/artifacts/local.mjs',
    'https://localhost/artifacts/local.mjs',
    'https://10.0.0.5/artifacts/private.mjs',
    'https://192.168.1.10/artifacts/private.mjs',
    'https://172.16.4.2/artifacts/private.mjs',
    'https://169.254.169.254/latest/meta-data/',
    'https://[::1]/artifacts/local6.mjs',
    'https://[::ffff:127.0.0.1]/artifacts/mapped.mjs',
  ];

  let activeDownloadUrl = '';
  let downloadFetchCalls = 0;
  let customArtifactResponse = null;

  const svc = createDevAccountService({
    secretStore: createMemorySecretStore(),
    cloudBaseUrl: 'https://agentsoul.ink',
    maxArtifactBytes: 1024,
    fetchImpl: async (url) => {
      const u = new URL(String(url));
      if (u.pathname === '/api/plugins') {
        return new Response(
          JSON.stringify({
            ok: true,
            plugins: [
              {
                id: 'sec-plugin',
                pluginId: 'sec-plugin',
                name: 'Sec Plugin',
                version: '1.0.0',
                downloadUrl: activeDownloadUrl,
                sha256: dummySha,
                installable: true,
              },
            ],
          }),
          { status: 200 },
        );
      }
      downloadFetchCalls += 1;
      if (typeof customArtifactResponse === 'function') {
        return customArtifactResponse(u);
      }
      return new Response('should-not-be-fetched', { status: 200 });
    },
  });

  // 1. Non-HTTPS & SSRF private/loopback URLs must be rejected BEFORE fetch is ever invoked
  for (const badUrl of unsafeUrls) {
    activeDownloadUrl = badUrl;
    const res = await callDevApi(svc, {
      method: 'POST',
      url: '/api/dev-account/workshop/install',
      headers: authHeaders,
      body: { pluginId: 'sec-plugin', confirm: true },
    });
    assert.equal(res.status, 400, `必须拒绝不安全下载 URL: ${badUrl}`);
    assert.equal(res.body.code, 'UNSAFE_DOWNLOAD_URL', `URL ${badUrl} 应返回 UNSAFE_DOWNLOAD_URL`);
  }
  assert.equal(downloadFetchCalls, 0, '被拦截的 SSRF / 非 HTTPS URL 绝不应触发底层 fetch');

  // 2. Redirect to loopback IP must be blocked before following
  activeDownloadUrl = 'https://agentsoul.ink/artifacts/redir.mjs';
  customArtifactResponse = () => new Response(null, {
    status: 302,
    headers: { location: 'https://127.0.0.1/internal-secret' },
  });
  const redirRes = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/install',
    headers: authHeaders,
    body: { pluginId: 'sec-plugin', confirm: true },
  });
  assert.equal(redirRes.status, 400);
  assert.equal(redirRes.body.code, 'UNSAFE_DOWNLOAD_URL');
  assert.equal(downloadFetchCalls, 1);

  // 3. Oversized Content-Length header rejected cleanly with 413 ARTIFACT_TOO_LARGE
  activeDownloadUrl = 'https://agentsoul.ink/artifacts/huge-header.mjs';
  customArtifactResponse = () => new Response('x', {
    status: 200,
    headers: { 'content-length': '9999999' },
  });
  const hugeHeaderRes = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/install',
    headers: authHeaders,
    body: { pluginId: 'sec-plugin', confirm: true },
  });
  assert.equal(hugeHeaderRes.status, 413);
  assert.equal(hugeHeaderRes.body.code, 'ARTIFACT_TOO_LARGE');

  // 4. Oversized streaming body (without Content-Length) aborts mid-stream with 413 ARTIFACT_TOO_LARGE
  activeDownloadUrl = 'https://agentsoul.ink/artifacts/huge-stream.mjs';
  let chunksProduced = 0;
  customArtifactResponse = () => {
    const stream = new ReadableStream({
      pull(controller) {
        chunksProduced += 1;
        if (chunksProduced > 100) {
          controller.close();
          return;
        }
        controller.enqueue(new Uint8Array(512));
      },
    });
    return new Response(stream, { status: 200 });
  };
  const hugeStreamRes = await callDevApi(svc, {
    method: 'POST',
    url: '/api/dev-account/workshop/install',
    headers: authHeaders,
    body: { pluginId: 'sec-plugin', confirm: true },
  });
  assert.equal(hugeStreamRes.status, 413);
  assert.equal(hugeStreamRes.body.code, 'ARTIFACT_TOO_LARGE');
  assert.ok(chunksProduced < 10, `流式下载超限应尽早中止，实际产生 chunk 数: ${chunksProduced}`);
});
