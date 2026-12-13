import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';

import {
  HARNESS_IDS,
  PRIMARY_HARNESS_IDS,
  LEGACY_HARNESS_IDS,
  ALL_HARNESS_IDS,
  LINK_STATES,
  EVIDENCE_TTLS_MS,
  listHarnesses,
  listAllHarnesses,
  getHarness,
  detectHarnessV2,
  getHarnessesOverview,
  getHarnessesOverviewV2,
} from '../src/adapters/harnesses.mjs';

import {
  PROMPT_VERSION,
  BUNDLE_VERSION,
  SUPPORTED_ONBOARDING_HOSTS,
  resolveSafeLoopbackEndpoints,
  listSupportedOnboardingHosts,
  generateOnboardingPrompt,
} from '../src/adapters/onboarding-prompts.mjs';

import {
  ControlHub,
  CONTROL_V2_PROTOCOL_VERSION,
  CONTROL_V2_SUBPROTOCOL,
  CONTROL_V2_MAX_FRAME_BYTES,
  buildControlAuthPayload,
} from '../src/control/hub.mjs';

import { accept as wsAccept } from '../src/control/ws.mjs';
import { connect as wsConnect, signControlAuthChallenge } from '../src/control/ws-client.mjs';

function makeKeyPair() {
  const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
  return {
    publicKey,
    privateKey,
    publicKeyPem: publicKey.export({ type: 'spki', format: 'pem' }),
    privateKeyPem: privateKey.export({ type: 'pkcs8', format: 'pem' }),
  };
}

function makeFakeConn({ transport = 'ws', protocolVersion = 'legacy', subprotocol = null } = {}) {
  const sent = [];
  const conn = {
    open: true,
    transport,
    protocolVersion,
    subprotocol,
    maxFrameBytes: protocolVersion === CONTROL_V2_PROTOCOL_VERSION ? CONTROL_V2_MAX_FRAME_BYTES : 32 * 1024 * 1024,
    closeCode: null,
    closeReason: '',
    onmessage: null,
    onclose: null,
    onpong: null,
    setMaxFrameBytes(n) { conn.maxFrameBytes = n; },
    send(msg) {
      if (!conn.open) return false;
      sent.push(msg);
      return true;
    },
    close(code = 1000, reason = '') {
      if (!conn.open) return;
      conn.open = false;
      conn.closeCode = code;
      conn.closeReason = reason;
      if (conn.onclose) conn.onclose();
    },
    receive(obj) {
      if (conn.onmessage) conn.onmessage(typeof obj === 'string' ? obj : JSON.stringify(obj));
    },
    sent,
  };
  return conn;
}

function startWsServer(hub) {
  return new Promise((resolve) => {
    const server = http.createServer((_req, res) => {
      res.statusCode = 404;
      res.end();
    });
    server.on('upgrade', (req, socket) => {
      if (req.url !== '/control') {
        socket.destroy();
        return;
      }
      const conn = wsAccept(req, socket);
      if (conn) hub.attach(conn);
    });
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({
        server,
        port: addr.port,
        wsUrl: `ws://127.0.0.1:${addr.port}/control`,
        close: () => new Promise((r) => {
          hub.closeAll('test-teardown');
          server.close(() => r());
        }),
      });
    });
  });
}

function waitFor(predicate, timeoutMs = 3000, stepMs = 15) {
  return new Promise((resolve, reject) => {
    const start = Date.now();
    const tick = () => {
      try {
        const val = predicate();
        if (val) { resolve(val); return; }
      } catch (e) { reject(e); return; }
      if (Date.now() - start > timeoutMs) {
        reject(new Error('waitFor timed out after ' + timeoutMs + 'ms'));
        return;
      }
      setTimeout(tick, stepMs);
    };
    tick();
  });
}

// ── 1. 七项注册表兼容与探测测试 ─────────────────────────────────────────────

test('7-host registry preserves legacy 5-host contract and adds v2 primary (5) + legacy (2) projection', () => {
  // Legacy 5-host contract remains intact
  assert.deepEqual([...HARNESS_IDS], ['dsh', 'antigravity', 'claude-code', 'codex', 'zcode']);
  assert.equal(listHarnesses().length, 5);

  // Wave 7 primary + legacy taxonomy
  assert.deepEqual([...PRIMARY_HARNESS_IDS], ['codex', 'claude-code', 'antigravity', 'opencode', 'generic-mcp']);
  assert.deepEqual([...LEGACY_HARNESS_IDS], ['dsh', 'zcode']);
  assert.equal(ALL_HARNESS_IDS.length, 7);
  assert.equal(listAllHarnesses().length, 7);

  // Alias lookups
  assert.equal(getHarness('claude').id, 'claude-code');
  assert.equal(getHarness('agy').id, 'antigravity');
  assert.equal(getHarness('open-code').id, 'opencode');
  assert.equal(getHarness('generic').id, 'generic-mcp');

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w7-reg-'));
  try {
    const fakeHome = path.join(tmp, 'home');
    const fakeBin = path.join(tmp, 'bin');
    const fakeDesktop = path.join(tmp, 'apps', 'Codex');
    fs.mkdirSync(path.join(fakeHome, '.codex', 'sessions'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.claude', 'projects'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.gemini', 'antigravity', 'brain'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.config', 'opencode'), { recursive: true });
    fs.writeFileSync(path.join(fakeHome, '.config', 'opencode', 'opencode.json'), '{}', 'utf8');
    fs.mkdirSync(path.join(fakeHome, '.dsh', 'sessions'), { recursive: true });
    fs.mkdirSync(path.join(fakeHome, '.zcode', 'sessions'), { recursive: true });
    fs.mkdirSync(fakeBin, { recursive: true });
    fs.mkdirSync(fakeDesktop, { recursive: true });
    const binExt = process.platform === 'win32' ? '.exe' : '';
    fs.writeFileSync(path.join(fakeBin, 'codex' + binExt), '', 'utf8');
    fs.writeFileSync(path.join(fakeBin, 'opencode' + binExt), '', 'utf8');

    // Legacy overview still returns total=5
    const v1 = getHarnessesOverview({ homeDir: fakeHome, env: {}, port: 7310 });
    assert.equal(v1.total, 5);
    assert.equal(v1.harnesses.length, 5);

    // v2 overview via apiVersion: 2 returns primary(5) + legacy(2) = 7
    const v2 = getHarnessesOverview({
      apiVersion: 2,
      homeDir: fakeHome,
      env: {},
      port: 7310,
      trustedBinDirs: [fakeBin],
      desktopInstallPaths: [fakeDesktop],
    });
    assert.equal(v2.apiVersion, 2);
    assert.equal(v2.summary.total, 7);
    assert.equal(v2.summary.primaryCount, 5);
    assert.equal(v2.summary.legacyCount, 2);
    assert.equal(v2.primary.length, 5);
    assert.equal(v2.legacy.length, 2);
    assert.equal(v2.harnesses.length, 7);

    // Codex distinguishes Desktop and CLI variants
    const codex = v2.primary.find((x) => x.platformId === 'codex');
    assert.ok(codex.detection.variants.includes('desktop'));
    assert.ok(codex.detection.variants.includes('cli'));
    // Without runtime evidence, detected host stays installed_unlinked (never fake green)
    assert.equal(codex.linkState, LINK_STATES.INSTALLED_UNLINKED);

    // OpenCode detected
    const opencode = v2.primary.find((x) => x.platformId === 'opencode');
    assert.equal(opencode.installed, true);
    assert.equal(opencode.linkState, LINK_STATES.INSTALLED_UNLINKED);

    // Generic MCP unregistered => not_installed with explicit reason
    const generic = v2.primary.find((x) => x.platformId === 'generic-mcp');
    assert.equal(generic.installed, false);
    assert.equal(generic.linkState, LINK_STATES.NOT_INSTALLED);
    assert.ok(generic.reasonCodes.includes('generic_client_not_registered'));

    // Overview leaks neither raw homeDir nor plaintext token copy instructions
    const serialized = JSON.stringify(v2);
    assert.equal(serialized.includes(fakeHome), false, 'v2 overview must redact homeDir');
    assert.equal(serialized.includes('TOKEN_FROM_data/token.txt'), false, 'must never tell users to copy plaintext token');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Codex auth.json alone is residualOnly (never installed, never mcp_only/full_linked); Generic MCP explicit registration moves to installed_unlinked', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w7-auth-'));
  try {
    const fakeHome = path.join(tmp, 'home');
    fs.mkdirSync(path.join(fakeHome, '.codex'), { recursive: true });
    // Put ONLY auth.json inside ~/.codex
    fs.writeFileSync(path.join(fakeHome, '.codex', 'auth.json'), '{"secret":"should-never-be-read"}', 'utf8');

    const det = detectHarnessV2('codex', {
      homeDir: fakeHome,
      env: {},
      trustedBinDirs: [],
      desktopInstallPaths: [],
    });
    assert.equal(det.installed, false);
    assert.equal(det.residualOnly, true);
    assert.ok(det.reasonCodes.includes('codex_auth_residual_only'));

    const v2 = getHarnessesOverviewV2({
      homeDir: fakeHome,
      env: {},
      trustedBinDirs: [],
      desktopInstallPaths: [],
      registeredClients: [{ platformId: 'generic-mcp', hostInstanceId: 'gen-inst-1', label: 'Custom IDE' }],
    });
    const codex = v2.primary.find((x) => x.platformId === 'codex');
    assert.equal(codex.linkState, LINK_STATES.NOT_INSTALLED);
    assert.equal(codex.verifiedCapabilities.mcp, false);

    const generic = v2.primary.find((x) => x.platformId === 'generic-mcp');
    assert.equal(generic.installed, true);
    assert.equal(generic.linkState, LINK_STATES.INSTALLED_UNLINKED);
    assert.equal(generic.instances.length, 1);
    assert.equal(generic.instances[0].hostInstanceId, 'gen-inst-1');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ── 2. 四态诚实证据与反假绿门禁测试 ─────────────────────────────────────────

test('honest 4-state transitions & anti-fake-green: cross-instance evidence never stitches into green, TTL expiry & revocation drop state', () => {
  const now = 1_750_000_000_000;
  const coreInstanceId = 'core-test-01';
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w7-4state-'));
  try {
    const fakeHome = path.join(tmp, 'home');
    fs.mkdirSync(path.join(fakeHome, '.codex', 'sessions'), { recursive: true });

    const baseOpts = {
      homeDir: fakeHome,
      env: {},
      trustedBinDirs: [],
      desktopInstallPaths: [],
      coreInstanceId,
      now,
    };

    // Case A: Only initialize + tools/list WITHOUT challenge tools/call => stays installed_unlinked
    const partialMcp = getHarnessesOverviewV2({
      ...baseOpts,
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: false,
        verifiedAt: now - 1000,
      }],
    });
    const cdxA = partialMcp.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxA.linkState, LINK_STATES.INSTALLED_UNLINKED);
    assert.ok(cdxA.reasonCodes.includes('mcp_challenge_call_unverified'));

    // Case B: Full MCP with challenge => mcp_only
    const mcpOnly = getHarnessesOverviewV2({
      ...baseOpts,
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 1000,
      }],
    });
    const cdxB = mcpOnly.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxB.linkState, LINK_STATES.MCP_ONLY);
    assert.equal(cdxB.verifiedCapabilities.mcp, true);
    assert.equal(cdxB.verifiedCapabilities.control, false);

    // Case C: Cross-instance split (inst-A has MCP+ECHO, inst-B has Control+Pairing) => MUST NOT combine into full_linked!
    const splitInstances = getHarnessesOverviewV2({
      ...baseOpts,
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-A',
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 1000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-A',
        lastCommitFrameId: 'frame-101',
        commitEpoch: 3,
        sameEchoDb: true,
        verifiedAt: now - 2000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-B',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 7,
        verifiedControl: true,
        lastHeartbeatAt: now - 5000,
        leaseExpiresAt: now + 40000,
      }],
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-B',
        keyId: 'k-b',
        status: 'active',
        proofOfPossession: true,
        verifiedAt: now - 10000,
      }],
    });
    const cdxSplit = splitInstances.primary.find((x) => x.platformId === 'codex');
    assert.notEqual(cdxSplit.linkState, LINK_STATES.FULL_LINKED, 'Cross-instance evidence must NEVER stitch into full_linked');
    assert.equal(cdxSplit.linkState, LINK_STATES.MCP_ONLY);
    const instA = cdxSplit.instances.find((i) => i.hostInstanceId === 'cdx-inst-A');
    const instB = cdxSplit.instances.find((i) => i.hostInstanceId === 'cdx-inst-B');
    assert.equal(instA.linkState, LINK_STATES.MCP_ONLY);
    assert.equal(instB.linkState, LINK_STATES.INSTALLED_UNLINKED);

    // Case D: Same instance with all 4 fresh proofs bound to same active keyId & connectionEpoch => full_linked
    const fullEvidence = {
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        keyId: 'k-1',
        connectionEpoch: 9,
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 5000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        keyId: 'k-1',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 9,
        verifiedControl: true,
        authenticatedAt: now - 20000,
        lastHeartbeatAt: now - 5000,
        leaseExpiresAt: now + 40000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        keyId: 'k-1',
        connectionEpoch: 9,
        lastCommitFrameId: 'frame-999',
        commitEpoch: 4,
        sameEchoDb: true,
        lastCommitVerifiedAt: now - 10000,
        workerHeartbeatAt: now - 5000,
      }],
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        keyId: 'k-1',
        connectionEpoch: 9,
        status: 'active',
        proofOfPossession: true,
        verifiedAt: now - 60000,
      }],
    };
    const fullView = getHarnessesOverviewV2({ ...baseOpts, ...fullEvidence });
    const cdxFull = fullView.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxFull.linkState, LINK_STATES.FULL_LINKED);
    assert.equal(cdxFull.verifiedCapabilities.mcp, true);
    assert.equal(cdxFull.verifiedCapabilities.control, true);
    assert.equal(cdxFull.verifiedCapabilities.echo, true);
    assert.equal(cdxFull.verifiedCapabilities.pairing, true);
    assert.equal(cdxFull.verifiedCapabilities.isolatedDraft, false);
    assert.equal(cdxFull.verifiedCapabilities.scopedExecute, false);
    assert.equal(cdxFull.verifiedCapabilities.targetedCancel, false);
    assert.equal(cdxFull.verifiedCapabilities.receiptVerified, false);
    assert.equal(cdxFull.verifiedCapabilities.taskExecutionReady, false);

    // Case E: Verification with BOM/newline receipt fails; exact 9-byte receipt passes
    const badReceiptView = getHarnessesOverviewV2({
      ...baseOpts,
      ...fullEvidence,
      verificationRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        isolatedDraft: { passed: true, verifiedAt: now - 1000 },
        scopedExecute: { passed: true, verifiedAt: now - 1000 },
        targetedCancel: { passed: true, verifiedAt: now - 1000 },
        receiptVerified: { passed: true, receiptBytes: 10, receiptExact: true, hasNewline: true, verifiedAt: now - 1000 },
      }],
    });
    assert.equal(badReceiptView.primary.find((x) => x.platformId === 'codex').verifiedCapabilities.receiptVerified, false);
    assert.equal(badReceiptView.primary.find((x) => x.platformId === 'codex').verifiedCapabilities.taskExecutionReady, false);

    const goodReceiptView = getHarnessesOverviewV2({
      ...baseOpts,
      ...fullEvidence,
      verificationRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-inst-1',
        isolatedDraft: { passed: true, verifiedAt: now - 1000 },
        scopedExecute: { passed: true, verifiedAt: now - 1000 },
        targetedCancel: { passed: true, verifiedAt: now - 1000 },
        receiptVerified: {
          passed: true,
          receiptBytes: 9,
          receiptExact: true,
          hasBom: false,
          hasNewline: false,
          extraArtifacts: false,
          approvalId: 'appr-1',
          revisionHash: 'abc123',
          runId: 'run-1',
          fileDigest: 'sha256:ok',
          verifiedAt: now - 1000,
        },
      }],
    });
    const cdxReady = goodReceiptView.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxReady.verifiedCapabilities.receiptVerified, true);
    assert.equal(cdxReady.verifiedCapabilities.taskExecutionReady, true);

    // Case F: Control heartbeat stale (>45s) drops from full_linked to mcp_only
    const staleControl = getHarnessesOverviewV2({
      ...baseOpts,
      ...fullEvidence,
      now: now + EVIDENCE_TTLS_MS.CONTROL_STALE_MS + 1000,
    });
    const cdxStaleCtrl = staleControl.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxStaleCtrl.linkState, LINK_STATES.MCP_ONLY);
    assert.ok(cdxStaleCtrl.reasonCodes.includes('control_heartbeat_expired'));

    // Case G: MCP TTL expired (>10min) drops to installed_unlinked
    const expiredMcp = getHarnessesOverviewV2({
      ...baseOpts,
      ...fullEvidence,
      now: now + EVIDENCE_TTLS_MS.MCP_MS + 1000,
    });
    const cdxExpMcp = expiredMcp.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxExpMcp.linkState, LINK_STATES.INSTALLED_UNLINKED);
    assert.ok(cdxExpMcp.reasonCodes.includes('mcp_evidence_expired'));

    // Case H: ECHO TTL expired (>15min) drops from full_linked to mcp_only
    const expiredEcho = getHarnessesOverviewV2({
      ...baseOpts,
      ...fullEvidence,
      mcpEvidence: [{ ...fullEvidence.mcpEvidence[0], verifiedAt: now + EVIDENCE_TTLS_MS.ECHO_MS - 1000 }],
      controlEvidence: [{
        ...fullEvidence.controlEvidence[0],
        lastHeartbeatAt: now + EVIDENCE_TTLS_MS.ECHO_MS - 1000,
        leaseExpiresAt: now + EVIDENCE_TTLS_MS.ECHO_MS + 40000,
      }],
      now: now + EVIDENCE_TTLS_MS.ECHO_MS + 1000,
    });
    const cdxExpEcho = expiredEcho.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxExpEcho.linkState, LINK_STATES.MCP_ONLY);
    assert.ok(cdxExpEcho.reasonCodes.includes('echo_evidence_expired'));

    // Case I: Revoked pairing key immediately drops state and invalidates all evidence
    const revokedView = getHarnessesOverviewV2({
      ...baseOpts,
      ...fullEvidence,
      pairingRecords: [{
        ...fullEvidence.pairingRecords[0],
        status: 'revoked',
        revoked: true,
        revokedAt: now - 100,
      }],
    });
    const cdxRevoked = revokedView.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxRevoked.linkState, LINK_STATES.INSTALLED_UNLINKED);
    assert.equal(cdxRevoked.verifiedCapabilities.mcp, false);
    assert.equal(cdxRevoked.verifiedCapabilities.control, false);
    assert.equal(cdxRevoked.verifiedCapabilities.echo, false);
    assert.equal(cdxRevoked.verifiedCapabilities.pairing, false);
    assert.ok(cdxRevoked.reasonCodes.includes('pairing_key_revoked'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ── 3. 自接入提示词引擎测试（全 7 宿主 + 端点安全门禁）────────────────────────

test('onboarding prompt engine covers all 7 hosts with 6-stage closed loop, zero secrets/local paths, and rejects untrusted endpoints', () => {
  const hosts = listSupportedOnboardingHosts();
  assert.equal(hosts.length, 7);
  assert.deepEqual(hosts.map((h) => h.harnessId), [...SUPPORTED_ONBOARDING_HOSTS]);

  const winDriveRe = /[A-Za-z]:\\/;
  const posixHomeRe = /(?:^|\s|["'`])\/(?:Users|home)\/[A-Za-z0-9._-]+/;

  for (const id of SUPPORTED_ONBOARDING_HOSTS) {
    const bundle = generateOnboardingPrompt(id, { host: '127.0.0.1', port: 7310 });
    assert.equal(bundle.promptVersion, PROMPT_VERSION);
    assert.equal(bundle.bundleVersion, BUNDLE_VERSION);
    assert.equal(bundle.harnessId, id);
    assert.equal(bundle.cacheControl, 'no-store');
    assert.equal(bundle.credentialMode, 'env_or_helper_ref');
    assert.equal(bundle.endpoints.baseUrl, 'http://127.0.0.1:7310');
    assert.equal(bundle.endpoints.mcpUrl, 'http://127.0.0.1:7310/mcp');
    assert.equal(bundle.endpoints.controlUrl, 'ws://127.0.0.1:7310/control');
    assert.equal(bundle.checklist.length, 6);
    assert.equal(bundle.verificationSpec.receiptPath, 'receipt.txt');
    assert.equal(bundle.verificationSpec.expectedContent, 'BRIDGE_OK');
    assert.equal(bundle.verificationSpec.expectedBytes, 9);
    assert.equal(bundle.verificationSpec.forbidBom, true);
    assert.equal(bundle.verificationSpec.forbidNewline, true);
    assert.ok(bundle.rollbackNotes.length >= 2);

    const md = bundle.promptMarkdown;
    assert.match(md, /Stage 1/);
    assert.match(md, /Stage 2/);
    assert.match(md, /Stage 3/);
    assert.match(md, /Stage 4/);
    assert.match(md, /Stage 5/);
    assert.match(md, /Stage 6/);
    assert.match(md, /soul_health/);
    assert.match(md, /control-v2/);
    assert.match(md, /drafts\.paused/);
    assert.match(md, /huanqi\/break-turn/);
    assert.match(md, /receipt\.txt/);
    assert.match(md, /BRIDGE_OK/);

    // Privacy & secret hygiene assertions
    const fullJson = JSON.stringify(bundle);
    assert.equal(fullJson.includes('TOKEN_FROM_data/token.txt'), false, `${id} must not instruct copying plaintext token`);
    assert.equal(winDriveRe.test(fullJson), false, `${id} must not contain Windows drive paths`);
    assert.equal(posixHomeRe.test(fullJson), false, `${id} must not contain POSIX personal home paths`);
  }

  // Wildcard 0.0.0.0 normalizes safely to 127.0.0.1
  const normalized = resolveSafeLoopbackEndpoints({ host: '0.0.0.0', port: 7315 });
  assert.equal(normalized.baseUrl, 'http://127.0.0.1:7315');

  // Untrusted endpoint injections MUST be rejected
  assert.throws(() => generateOnboardingPrompt('codex', { host: 'evil.example' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('codex', { host: '192.168.1.50' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('codex', { baseUrl: 'https://127.0.0.1:7310' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('codex', { baseUrl: 'http://127.0.0.1:7310/evil?x=1' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('codex', { requestHost: 'attacker.local:7310' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('codex', { queryBaseUrl: 'http://127.0.0.1:9999' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('codex', { host: '127.0.0.1\r\nX-Injected: 1' }), { code: 'UNTRUSTED_ENDPOINT' });
  assert.throws(() => generateOnboardingPrompt('unknown-host'), { code: 'UNKNOWN_HARNESS' });
});

// ── 4. /control v2 握手、Ed25519 挑战、门禁、防重放、租约与兼容测试 ──────────

test('control-v2 end-to-end WS handshake with Ed25519 challenge-response, exec/result binding, and legacy compatibility', async () => {
  const kp = makeKeyPair();
  const hub = new ControlHub({
    coreInstanceId: 'core-e2e-77',
    leaseTtlMs: 3000,
    heartbeatIntervalMs: 500,
    log: () => {},
  });
  hub.registerTrustedKey({
    keyId: 'key-codex-1',
    hostInstanceId: 'codex-desktop-01',
    platformId: 'codex',
    publicKeyPem: kp.publicKeyPem,
  });

  const srv = await startWsServer(hub);
  let v2Client = null;
  let legacyClient = null;
  try {
    v2Client = wsConnect({
      url: srv.wsUrl,
      host: 'codex',
      platformId: 'codex',
      hostInstanceId: 'codex-desktop-01',
      keyId: 'key-codex-1',
      privateKey: kp.privateKeyPem,
      expectedCoreInstanceId: 'core-e2e-77',
      caps: ['task-runner'],
      heartbeatMs: 200,
      autoReconnect: false,
      log: () => {},
      warn: () => {},
      onExec(cmd) {
        if (cmd.cap === 'task-runner' && cmd.action === 'ping') {
          return { pong: true, gotEpoch: cmd.connectionEpoch, gotInstance: cmd.hostInstanceId };
        }
        throw new Error('unexpected cmd');
      },
    });

    await waitFor(() => v2Client.authenticated === true);
    assert.equal(v2Client.protocolVersion, CONTROL_V2_PROTOCOL_VERSION);
    assert.equal(v2Client.coreInstanceId, 'core-e2e-77');
    assert.ok(Number.isInteger(v2Client.connectionEpoch));

    const verified = hub.getVerifiedInstances();
    assert.equal(verified.length, 1);
    assert.equal(verified[0].verifiedControl, true);
    assert.equal(verified[0].hostInstanceId, 'codex-desktop-01');

    // Exec round-trip verifies (hostInstanceId, connectionEpoch, requestId)
    const res = await hub.exec(verified[0].hostRecordId, 'task-runner', 'ping', { x: 1 }, 2000);
    assert.equal(res.pong, true);
    assert.equal(res.gotInstance, 'codex-desktop-01');
    assert.equal(res.gotEpoch, verified[0].connectionEpoch);

    // Legacy client still connects and executes, but NEVER gets verifiedControl: true
    legacyClient = wsConnect({
      url: srv.wsUrl,
      host: 'dsh',
      caps: ['legacy-cap'],
      autoReconnect: false,
      log: () => {},
      warn: () => {},
      onExec() { return { legacyOk: true }; },
    });

    await waitFor(() => hub.snapshot().some((h) => h.host === 'dsh'));
    const dshSnap = hub.snapshot().find((h) => h.host === 'dsh');
    assert.equal(dshSnap.protocolVersion, 'legacy');
    assert.equal(dshSnap.verifiedControl, false);
    const legRes = await hub.exec(dshSnap.id, 'legacy-cap', 'run', {}, 2000);
    assert.equal(legRes.legacyOk, true);

    // Overview v2 sees codex control valid, while legacy dsh does NOT satisfy control-v2 evidence
    const overview = getHarnessesOverviewV2({
      controlHub: hub,
      coreInstanceId: 'core-e2e-77',
      homeDir: os.tmpdir(),
      env: {},
      trustedBinDirs: [],
      desktopInstallPaths: [],
    });
    const cdxProj = overview.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxProj.instances[0].evidence.control.valid, true);
    const dshProj = overview.legacy.find((x) => x.platformId === 'dsh');
    assert.equal(dshProj.verifiedCapabilities.control, false);
  } finally {
    if (v2Client) v2Client.close();
    if (legacyClient) legacyClient.close();
    await srv.close();
  }
});

test('control-v2 security gates: rejects unauthenticated state/push/invoke, replay nonce, bad sig, oversized frame, wrong result binding, and stale lease', async () => {
  const kp = makeKeyPair();
  const wrongKp = makeKeyPair();
  let stateCalls = 0;
  let pushCalls = 0;
  let invokerCalls = 0;

  const hub = new ControlHub({
    coreInstanceId: 'core-sec-99',
    firstFrameTimeoutMs: 5000,
    authTimeoutMs: 5000,
    leaseTtlMs: 200,
    leaseSweepIntervalMs: 40,
    rateLimitWindowMs: 5000,
    rateLimitMaxFrames: 10,
    onState: () => { stateCalls += 1; },
    log: () => {},
  });
  hub.subscribe('session/event', () => { pushCalls += 1; });
  hub.registerInvoker('secret_tool', () => { invokerCalls += 1; return { leaked: true }; });
  hub.registerTrustedKey({
    keyId: 'k-sec-1',
    hostInstanceId: 'inst-sec-1',
    platformId: 'claude-code',
    publicKeyPem: kp.publicKeyPem,
  });

  // 1. Unauthenticated state / push / invoke MUST be rejected before auth
  const cUnauth = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  hub.attach(cUnauth);
  const chal1 = cUnauth.sent.find((m) => m.type === 'challenge');
  assert.ok(chal1 && chal1.serverNonce);

  cUnauth.receive({ type: 'state', contextTokens: 100 });
  cUnauth.receive({ type: 'push', topic: 'session/event', sub: 's1', seq: 1, data: {} });
  cUnauth.receive({ type: 'invoke', id: 'inv-1', tool: 'secret_tool', args: {} });

  assert.equal(stateCalls, 0);
  assert.equal(pushCalls, 0);
  assert.equal(invokerCalls, 0);
  const authErrors = cUnauth.sent.filter((m) => m.type === 'error' && m.code === 'auth_required');
  assert.equal(authErrors.length, 3);
  assert.equal(cUnauth.open, false, '3 consecutive unauthenticated frames must close the connection');

  // 2. Oversized frame (> 65536 bytes) rejected immediately
  const cBig = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  hub.attach(cBig);
  cBig.receive(JSON.stringify({ type: 'hello_auth', pad: 'A'.repeat(CONTROL_V2_MAX_FRAME_BYTES + 64) }));
  assert.equal(cBig.open, false);
  assert.equal(cBig.closeCode, 1009);
  assert.equal(cBig.closeReason, 'frame_too_large');

  // 3. Invalid Ed25519 signature rejected
  const cBadSig = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  hub.attach(cBadSig);
  const chalBad = cBadSig.sent.find((m) => m.type === 'challenge');
  const badSig = signControlAuthChallenge({
    coreInstanceId: 'core-sec-99',
    serverNonce: chalBad.serverNonce,
    clientNonce: 'cli-nonce-badsig',
    connectionEpoch: chalBad.connectionEpoch,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
  }, wrongKp.privateKeyPem);
  cBadSig.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'claude-code',
    platformId: 'claude-code',
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
    serverNonce: chalBad.serverNonce,
    clientNonce: 'cli-nonce-badsig',
    connectionEpoch: chalBad.connectionEpoch,
    signature: badSig,
  });
  assert.ok(cBadSig.sent.some((m) => m.type === 'auth_error' && m.code === 'invalid_signature'));
  assert.equal(cBadSig.open, false);

  // 4. Valid auth succeeds; replay of serverNonce or clientNonce on a new connection is rejected
  const cOk = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  const okHostId = hub.attach(cOk);
  const chalOk = cOk.sent.find((m) => m.type === 'challenge');
  const reusableClientNonce = 'cli-nonce-unique-1';
  const goodSig = signControlAuthChallenge({
    coreInstanceId: 'core-sec-99',
    serverNonce: chalOk.serverNonce,
    clientNonce: reusableClientNonce,
    connectionEpoch: chalOk.connectionEpoch,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
  }, kp.privateKeyPem);
  cOk.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'claude-code',
    platformId: 'claude-code',
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
    serverNonce: chalOk.serverNonce,
    clientNonce: reusableClientNonce,
    connectionEpoch: chalOk.connectionEpoch,
    caps: ['runner'],
    signature: goodSig,
  });
  assert.ok(cOk.sent.some((m) => m.type === 'welcome' && m.verifiedControl === true));

  // Replay serverNonce on another connection => nonce_replay
  const cReplay = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  hub.attach(cReplay);
  cReplay.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'claude-code',
    platformId: 'claude-code',
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
    serverNonce: chalOk.serverNonce,
    clientNonce: 'cli-nonce-fresh-2',
    connectionEpoch: chalOk.connectionEpoch,
    signature: goodSig,
  });
  assert.ok(cReplay.sent.some((m) => m.type === 'auth_error' && m.code === 'nonce_replay'));
  assert.equal(cReplay.open, false);

  // 5. Result binding validation: wrong connectionEpoch is rejected; valid binding resolves
  const execPromise = hub.exec(okHostId, 'runner', 'verify', { target: 'receipt.txt' }, 2000);
  const execFrame = cOk.sent.find((m) => m.type === 'exec');
  assert.ok(execFrame);
  // Spoofed epoch
  cOk.receive({
    type: 'result',
    id: execFrame.id,
    requestId: execFrame.id,
    hostInstanceId: 'inst-sec-1',
    connectionEpoch: chalOk.connectionEpoch + 999,
    ok: true,
    data: { forged: true },
  });
  assert.ok(cOk.sent.some((m) => m.type === 'error' && m.code === 'result_binding_mismatch'));
  // Valid binding completes exec
  cOk.receive({
    type: 'result',
    id: execFrame.id,
    requestId: execFrame.id,
    hostInstanceId: 'inst-sec-1',
    connectionEpoch: chalOk.connectionEpoch,
    action: 'verify',
    ok: true,
    data: { verified: true },
  });
  const execResult = await execPromise;
  assert.deepEqual(execResult, { verified: true });

  // 6. Rate limiting triggers error frame
  for (let i = 0; i < 12; i++) {
    cOk.receive({ type: 'heartbeat', hostInstanceId: 'inst-sec-1', connectionEpoch: chalOk.connectionEpoch });
  }
  assert.ok(cOk.sent.some((m) => m.type === 'error' && m.code === 'rate_limited'));

  // 7. Lease expiry automatically evicts stale connection & invalidates verifiedControl
  const cLease = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  const leaseHostId = hub.attach(cLease);
  const chalLease = cLease.sent.find((m) => m.type === 'challenge');
  const sigLease = signControlAuthChallenge({
    coreInstanceId: 'core-sec-99',
    serverNonce: chalLease.serverNonce,
    clientNonce: 'cli-nonce-lease-1',
    connectionEpoch: chalLease.connectionEpoch,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
  }, kp.privateKeyPem);
  cLease.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'claude-code',
    platformId: 'claude-code',
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
    serverNonce: chalLease.serverNonce,
    clientNonce: 'cli-nonce-lease-1',
    connectionEpoch: chalLease.connectionEpoch,
    signature: sigLease,
  });
  assert.ok(hub.hosts.has(leaseHostId));
  const evicted = hub.sweepExpiredLeases(Date.now() + 5000);
  assert.ok(evicted.includes(leaseHostId));
  assert.equal(hub.hosts.has(leaseHostId), false);
  assert.equal(cLease.open, false);
  assert.equal(cLease.closeReason, 'lease_expired');

  // 8. Key revocation immediately disconnects active v2 connection and blocks re-auth
  const cRev = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  hub.attach(cRev);
  const chalRev = cRev.sent.find((m) => m.type === 'challenge');
  const sigRev = signControlAuthChallenge({
    coreInstanceId: 'core-sec-99',
    serverNonce: chalRev.serverNonce,
    clientNonce: 'cli-nonce-rev-1',
    connectionEpoch: chalRev.connectionEpoch,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
  }, kp.privateKeyPem);
  cRev.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'claude-code',
    platformId: 'claude-code',
    hostInstanceId: 'inst-sec-1',
    keyId: 'k-sec-1',
    serverNonce: chalRev.serverNonce,
    clientNonce: 'cli-nonce-rev-1',
    connectionEpoch: chalRev.connectionEpoch,
    signature: sigRev,
  });
  assert.equal(cRev.open, true);
  assert.ok(hub.revokeTrustedKey('k-sec-1') >= 1);
  assert.equal(cRev.open, false);
  assert.equal(cRev.closeReason, 'key_revoked');

  // 9. buildControlAuthPayload determinism check
  const p1 = buildControlAuthPayload({
    coreInstanceId: 'c1',
    serverNonce: 's1',
    clientNonce: 'cl1',
    connectionEpoch: 2,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'h1',
    keyId: 'k1',
  });
  assert.equal(p1, JSON.stringify(['c1', 's1', 'cl1', 2, 'control-v2', 'h1', 'k1']));

  hub.closeAll('test-done');
});

test('control-v2 enforces first-frame deadline on silent connections', async () => {
  const hub = new ControlHub({
    coreInstanceId: 'core-ff-1',
    firstFrameTimeoutMs: 80,
    authTimeoutMs: 500,
    log: () => {},
  });
  const silentConn = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  hub.attach(silentConn);
  await waitFor(() => silentConn.open === false, 1000);
  assert.equal(silentConn.closeReason, 'first_frame_timeout');
  hub.closeAll('test-done');
});

// ── 5. 红队 P1-3 / P1-4 / P1-5 回归测试 ───────────────────────────────────────

test('P1-3: ws-client drops pre-auth and wrong-epoch exec frames and enforces optional Core welcome signature', async () => {
  const hostKp = makeKeyPair();
  const coreKp = makeKeyPair();
  const rogueCoreKp = makeKeyPair();

  // Part A: Raw server injects exec BEFORE welcome, then sends valid welcome, then sends wrong-epoch exec, then valid-epoch exec
  let execCalls = [];
  let rejected = [];
  let serverConn = null;
  const rawServer = http.createServer((_req, res) => { res.statusCode = 404; res.end(); });
  rawServer.on('upgrade', (req, socket) => {
    serverConn = wsAccept(req, socket);
    if (!serverConn) return;
    // Inject exec BEFORE challenge/welcome!
    serverConn.send({ type: 'exec', id: 'pre-auth-1', cap: 'runner', action: 'evil', connectionEpoch: 11, hostInstanceId: 'inst-p13' });
    // Now send challenge
    serverConn.send({
      type: 'challenge',
      protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
      coreInstanceId: 'core-p13',
      serverNonce: 'srv-nonce-p13',
      connectionEpoch: 11,
      expiresAt: Date.now() + 10000,
    });
    serverConn.onmessage = (raw) => {
      const m = JSON.parse(raw);
      if (m.type === 'hello_auth') {
        // Also inject exec AFTER challenge but still BEFORE welcome!
        serverConn.send({ type: 'exec', id: 'pre-welcome-2', cap: 'runner', action: 'evil2', connectionEpoch: 11, hostInstanceId: 'inst-p13' });
        // Send properly signed welcome
        const welcomePayload = JSON.stringify([
          'core-welcome',
          'core-p13',
          'srv-nonce-p13',
          m.clientNonce,
          11,
          CONTROL_V2_PROTOCOL_VERSION,
          'inst-p13',
          'k-p13',
        ]);
        const coreSignature = crypto.sign(null, Buffer.from(welcomePayload, 'utf8'), coreKp.privateKey).toString('base64');
        serverConn.send({
          type: 'welcome',
          protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
          id: 'host-p13',
          you: 'codex',
          coreInstanceId: 'core-p13',
          hostInstanceId: 'inst-p13',
          keyId: 'k-p13',
          connectionEpoch: 11,
          verifiedControl: true,
          coreSignature,
          caps: ['runner'],
        });
        // Send wrong-epoch exec, missing-epoch exec, and missing-hostInstanceId exec (Round 2 P1-3)
        serverConn.send({ type: 'exec', id: 'wrong-epoch-3', cap: 'runner', action: 'bad-epoch', connectionEpoch: 10, hostInstanceId: 'inst-p13' });
        serverConn.send({ type: 'exec', id: 'missing-epoch-4', cap: 'runner', action: 'no-epoch', hostInstanceId: 'inst-p13' });
        serverConn.send({ type: 'exec', id: 'missing-instance-4b', cap: 'runner', action: 'no-instance', connectionEpoch: 11 });
        // Send valid-epoch & valid-hostInstanceId exec
        serverConn.send({ type: 'exec', id: 'good-exec-5', cap: 'runner', action: 'ok', connectionEpoch: 11, hostInstanceId: 'inst-p13' });
      }
    };
  });

  await new Promise((r) => rawServer.listen(0, '127.0.0.1', r));
  const portA = rawServer.address().port;
  let clientA = null;
  try {
    clientA = wsConnect({
      url: `ws://127.0.0.1:${portA}/control`,
      host: 'codex',
      platformId: 'codex',
      hostInstanceId: 'inst-p13',
      keyId: 'k-p13',
      privateKey: hostKp.privateKeyPem,
      corePublicKey: coreKp.publicKeyPem,
      expectedCoreInstanceId: 'core-p13',
      caps: ['runner'],
      autoReconnect: false,
      log: () => {},
      warn: () => {},
      onRejectedExec(info) { rejected.push(info.reason); },
      onExec(cmd) { execCalls.push(cmd.id); return { ok: true }; },
    });

    await waitFor(() => execCalls.includes('good-exec-5'), 2000);
    assert.deepEqual(execCalls, ['good-exec-5'], 'only authenticated matching-epoch exec may reach onExec');
    assert.equal(clientA.authenticated, true);
    assert.equal(clientA.connectionEpoch, 11);
    assert.equal(rejected.filter((r) => r === 'exec_before_auth').length, 2);
    assert.equal(rejected.filter((r) => r === 'exec_epoch_mismatch').length, 2);
    assert.equal(rejected.filter((r) => r === 'exec_instance_mismatch').length, 1);
    assert.equal(clientA.stats.rejectedExecs, 5);
  } finally {
    if (clientA) clientA.close();
    if (serverConn) serverConn.close();
    await new Promise((r) => rawServer.close(() => r()));
  }

  // Part B: Hub signed with wrong/rogue corePrivateKey MUST be rejected when client pins corePublicKey
  const rogueHub = new ControlHub({
    coreInstanceId: 'core-p13-b',
    corePrivateKey: rogueCoreKp.privateKeyPem,
    log: () => {},
  });
  rogueHub.registerTrustedKey({
    keyId: 'k-p13-b',
    hostInstanceId: 'inst-p13-b',
    platformId: 'codex',
    publicKeyPem: hostKp.publicKeyPem,
  });
  const srvB = await startWsServer(rogueHub);
  let clientB = null;
  let authErrorsB = [];
  let execCallsB = 0;
  try {
    clientB = wsConnect({
      url: srvB.wsUrl,
      host: 'codex',
      platformId: 'codex',
      hostInstanceId: 'inst-p13-b',
      keyId: 'k-p13-b',
      privateKey: hostKp.privateKeyPem,
      corePublicKey: coreKp.publicKeyPem, // pinned legitimate Core key, does NOT match rogueHub
      autoReconnect: false,
      log: () => {},
      warn: () => {},
      onAuthError(err) { authErrorsB.push(err.code); },
      onExec() { execCallsB += 1; return {}; },
    });
    await waitFor(() => authErrorsB.includes('invalid_core_signature'), 2000);
    assert.equal(clientB.authenticated, false);
    assert.equal(clientB.connectionEpoch, null);
    assert.equal(execCallsB, 0);
  } finally {
    if (clientB) clientB.close();
    await srvB.close();
  }

  // Part C: Legitimate ControlHub with matching corePrivateKey authenticates cleanly
  const legitHub = new ControlHub({
    coreInstanceId: 'core-p13-c',
    corePrivateKey: coreKp.privateKeyPem,
    log: () => {},
  });
  legitHub.registerTrustedKey({
    keyId: 'k-p13-c',
    hostInstanceId: 'inst-p13-c',
    platformId: 'codex',
    publicKeyPem: hostKp.publicKeyPem,
  });
  const srvC = await startWsServer(legitHub);
  let clientC = null;
  try {
    clientC = wsConnect({
      url: srvC.wsUrl,
      host: 'codex',
      platformId: 'codex',
      hostInstanceId: 'inst-p13-c',
      keyId: 'k-p13-c',
      privateKey: hostKp.privateKeyPem,
      corePublicKey: coreKp.publicKeyPem,
      caps: ['runner'],
      autoReconnect: false,
      log: () => {},
      warn: () => {},
      onExec() { return { mutualAuthOk: true }; },
    });
    await waitFor(() => clientC.authenticated === true, 2000);
    const verified = legitHub.getVerifiedInstances();
    const res = await legitHub.exec(verified[0].hostRecordId, 'runner', 'check', {}, 2000);
    assert.deepEqual(res, { mutualAuthOk: true });
  } finally {
    if (clientC) clientC.close();
    await srvC.close();
  }
});

test('P1-4: raw WebSocket pong frames never extend control-v2 lease; only authenticated application heartbeat renews TTL', () => {
  const kp = makeKeyPair();
  const hub = new ControlHub({
    coreInstanceId: 'core-p14',
    leaseTtlMs: 1000,
    leaseSweepIntervalMs: 60000, // sweep driven deterministically in test
    log: () => {},
  });
  hub.registerTrustedKey({
    keyId: 'k-p14',
    hostInstanceId: 'inst-p14',
    platformId: 'codex',
    publicKeyPem: kp.publicKeyPem,
  });

  const conn = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  const hostId = hub.attach(conn);
  const chal = conn.sent.find((m) => m.type === 'challenge');
  const sig = signControlAuthChallenge({
    coreInstanceId: 'core-p14',
    serverNonce: chal.serverNonce,
    clientNonce: 'cli-p14-1',
    connectionEpoch: chal.connectionEpoch,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-p14',
    keyId: 'k-p14',
  }, kp.privateKeyPem);
  conn.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'codex',
    platformId: 'codex',
    hostInstanceId: 'inst-p14',
    keyId: 'k-p14',
    serverNonce: chal.serverNonce,
    clientNonce: 'cli-p14-1',
    connectionEpoch: chal.connectionEpoch,
    signature: sig,
  });

  const before = hub.hosts.get(hostId);
  const initialLease = before.leaseExpiresAt;
  const initialAppHb = before.lastAppHeartbeatAt;
  assert.ok(initialLease > 0);
  assert.ok(initialAppHb > 0);

  // Trigger WS protocol-level pong repeatedly: must update lastWsPongAt ONLY, never leaseExpiresAt/lastAppHeartbeatAt
  before.leaseExpiresAt = initialAppHb + 1000;
  conn.onpong();
  assert.ok(before.lastWsPongAt >= initialAppHb);
  assert.equal(before.lastAppHeartbeatAt, initialAppHb, 'WS pong must NOT update lastAppHeartbeatAt');
  assert.equal(before.leaseExpiresAt, initialAppHb + 1000, 'WS pong must NOT extend leaseExpiresAt');

  // After leaseTtlMs without app heartbeat, lease MUST expire and evict despite recent WS pong
  const expiredAt = initialAppHb + 1500;
  assert.equal(hub.getVerifiedInstances({ now: expiredAt })[0].verifiedControl, false);
  const evicted = hub.sweepExpiredLeases(expiredAt);
  assert.deepEqual(evicted, [hostId]);
  assert.equal(conn.open, false);
  assert.equal(conn.closeReason, 'lease_expired');

  // Second connection: authenticated app heartbeat DOES renew leaseExpiresAt
  const conn2 = makeFakeConn({ protocolVersion: CONTROL_V2_PROTOCOL_VERSION, subprotocol: CONTROL_V2_SUBPROTOCOL });
  const hostId2 = hub.attach(conn2);
  const chal2 = conn2.sent.find((m) => m.type === 'challenge');
  const sig2 = signControlAuthChallenge({
    coreInstanceId: 'core-p14',
    serverNonce: chal2.serverNonce,
    clientNonce: 'cli-p14-2',
    connectionEpoch: chal2.connectionEpoch,
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-p14',
    keyId: 'k-p14',
  }, kp.privateKeyPem);
  conn2.receive({
    type: 'hello_auth',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    host: 'codex',
    platformId: 'codex',
    hostInstanceId: 'inst-p14',
    keyId: 'k-p14',
    serverNonce: chal2.serverNonce,
    clientNonce: 'cli-p14-2',
    connectionEpoch: chal2.connectionEpoch,
    signature: sig2,
  });
  const rec2 = hub.hosts.get(hostId2);
  // Push lease backwards slightly to prove app heartbeat genuinely advances it
  rec2.lastAppHeartbeatAt -= 800;
  rec2.leaseExpiresAt -= 800;
  const oldLease = rec2.leaseExpiresAt;

  conn2.receive({
    type: 'heartbeat',
    protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
    hostInstanceId: 'inst-p14',
    connectionEpoch: chal2.connectionEpoch,
  });
  assert.ok(rec2.leaseExpiresAt > oldLease, 'authenticated app heartbeat must renew leaseExpiresAt');
  assert.ok(conn2.sent.some((m) => m.type === 'heartbeat_ack'));

  hub.closeAll('test-done');
});

test('P1-5: reconnecting with new connectionEpoch or rotating to new keyId invalidates stale prior-epoch/prior-key evidence for full_linked', () => {
  const now = 1_750_000_000_000;
  const coreInstanceId = 'core-p15';
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'as-w7-p15-'));
  try {
    const fakeHome = path.join(tmp, 'home');
    fs.mkdirSync(path.join(fakeHome, '.codex', 'sessions'), { recursive: true });
    const baseOpts = {
      homeDir: fakeHome,
      env: {},
      trustedBinDirs: [],
      desktopInstallPaths: [],
      coreInstanceId,
      now,
    };

    // Scenario A: Reconnect produces new connectionEpoch=2 (authenticatedAt = now - 2000),
    // while cached MCP and ECHO are still from epoch=1 (or verified at now - 20000 < authenticatedAt).
    // MUST NOT stitch into full_linked!
    const reconnectedExplicitOldEpoch = getHarnessesOverviewV2({
      ...baseOpts,
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1',
        status: 'active',
        proofOfPossession: true,
        verifiedAt: now - 60000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 2,
        verifiedControl: true,
        authenticatedAt: now - 2000,
        lastAppHeartbeatAt: now - 500,
        leaseExpiresAt: now + 44500,
      }],
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1',
        connectionEpoch: 1, // old epoch!
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 5000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1',
        connectionEpoch: 1, // old epoch!
        lastCommitFrameId: 'f-1',
        sameEchoDb: true,
        verifiedAt: now - 5000,
      }],
    });
    const cdxOldEp = reconnectedExplicitOldEpoch.primary.find((x) => x.platformId === 'codex');
    assert.notEqual(cdxOldEp.linkState, LINK_STATES.FULL_LINKED);
    assert.equal(cdxOldEp.verifiedCapabilities.mcp, false);
    assert.equal(cdxOldEp.verifiedCapabilities.echo, false);
    assert.ok(cdxOldEp.reasonCodes.includes('mcp_epoch_mismatch'));
    assert.ok(cdxOldEp.reasonCodes.includes('echo_epoch_mismatch'));

    // Scenario B: Reconnect produces new epoch=2 (authenticatedAt = now - 2000),
    // cached MCP & ECHO have NO explicit connectionEpoch field, but their timestamps precede epoch=2 authenticatedAt!
    const reconnectedPreEpochTs = getHarnessesOverviewV2({
      ...baseOpts,
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1',
        status: 'active',
        proofOfPossession: true,
        verifiedAt: now - 60000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 2,
        verifiedControl: true,
        authenticatedAt: now - 2000,
        lastAppHeartbeatAt: now - 500,
        leaseExpiresAt: now + 44500,
      }],
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 10000, // before epoch=2 authenticatedAt!
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        lastCommitFrameId: 'f-2',
        sameEchoDb: true,
        verifiedAt: now - 10000, // before epoch=2 authenticatedAt!
      }],
    });
    const cdxPreTs = reconnectedPreEpochTs.primary.find((x) => x.platformId === 'codex');
    assert.notEqual(cdxPreTs.linkState, LINK_STATES.FULL_LINKED);
    assert.ok(cdxPreTs.reasonCodes.includes('mcp_stale_for_active_epoch'));
    assert.ok(cdxPreTs.reasonCodes.includes('echo_stale_for_active_epoch'));

    // Scenario C: Key rotated to keyId='k-2' (rotatedAt = now - 3000):
    // 1) Old control connection with k-1 MUST fail control_key_mismatch.
    const rotatedOldControl = getHarnessesOverviewV2({
      ...baseOpts,
      pairingRecords: [
        {
          coreInstanceId,
          platformId: 'codex',
          hostInstanceId: 'cdx-p15',
          keyId: 'k-1',
          status: 'revoked',
          revoked: true,
          revokedAt: now - 3000,
        },
        {
          coreInstanceId,
          platformId: 'codex',
          hostInstanceId: 'cdx-p15',
          keyId: 'k-2',
          status: 'active',
          proofOfPossession: true,
          rotatedAt: now - 3000,
          verifiedAt: now - 3000,
        },
      ],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1', // old key!
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 2,
        verifiedControl: true,
        authenticatedAt: now - 10000,
        lastAppHeartbeatAt: now - 500,
        leaseExpiresAt: now + 44500,
      }],
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1', // old key!
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 1000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-1', // old key!
        lastCommitFrameId: 'f-3',
        sameEchoDb: true,
        verifiedAt: now - 1000,
      }],
    });
    const cdxRotOld = rotatedOldControl.primary.find((x) => x.platformId === 'codex');
    assert.notEqual(cdxRotOld.linkState, LINK_STATES.FULL_LINKED);
    assert.equal(cdxRotOld.verifiedCapabilities.control, false);
    assert.equal(cdxRotOld.verifiedCapabilities.mcp, false);
    assert.equal(cdxRotOld.verifiedCapabilities.echo, false);
    assert.ok(cdxRotOld.reasonCodes.includes('control_key_mismatch'));
    assert.ok(cdxRotOld.reasonCodes.includes('mcp_key_mismatch'));
    assert.ok(cdxRotOld.reasonCodes.includes('echo_key_mismatch'));

    // Scenario D: All 4 evidences renewed under active keyId='k-2' & connectionEpoch=3 => cleanly reaches full_linked!
    const renewedAll = getHarnessesOverviewV2({
      ...baseOpts,
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        connectionEpoch: 3,
        status: 'active',
        proofOfPossession: true,
        rotatedAt: now - 3000,
        verifiedAt: now - 3000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 3,
        verifiedControl: true,
        authenticatedAt: now - 2000,
        lastAppHeartbeatAt: now - 500,
        leaseExpiresAt: now + 44500,
      }],
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        connectionEpoch: 3,
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 1000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        connectionEpoch: 3,
        lastCommitFrameId: 'f-4',
        sameEchoDb: true,
        verifiedAt: now - 1000,
      }],
    });
    const cdxRenewed = renewedAll.primary.find((x) => x.platformId === 'codex');
    assert.equal(cdxRenewed.linkState, LINK_STATES.FULL_LINKED);
    assert.equal(cdxRenewed.instances[0].keyId, 'k-2');
    assert.equal(cdxRenewed.instances[0].connectionEpoch, 3);

    // Scenario E (Round 2 P1-5): Fresh timestamps AFTER control.authenticatedAt CANNOT promote to full_linked
    // if MCP or ECHO omits explicit keyId or connectionEpoch!
    const missingBindingFreshTs = getHarnessesOverviewV2({
      ...baseOpts,
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        connectionEpoch: 3,
        status: 'active',
        proofOfPossession: true,
        verifiedAt: now - 30000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 3,
        verifiedControl: true,
        authenticatedAt: now - 5000,
        lastAppHeartbeatAt: now - 500,
        leaseExpiresAt: now + 44500,
      }],
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        // omits keyId & connectionEpoch despite newer timestamp!
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 1000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        // omits keyId & connectionEpoch despite newer timestamp!
        lastCommitFrameId: 'f-5',
        sameEchoDb: true,
        verifiedAt: now - 1000,
      }],
    });
    const cdxMissingBind = missingBindingFreshTs.primary.find((x) => x.platformId === 'codex');
    assert.notEqual(cdxMissingBind.linkState, LINK_STATES.FULL_LINKED, 'MCP/ECHO lacking explicit keyId or connectionEpoch MUST NOT reach full_linked');
    assert.equal(cdxMissingBind.linkState, LINK_STATES.MCP_ONLY);
    assert.ok(cdxMissingBind.reasonCodes.includes('mcp_key_binding_missing'));
    assert.ok(cdxMissingBind.reasonCodes.includes('mcp_epoch_binding_missing'));
    assert.ok(cdxMissingBind.reasonCodes.includes('echo_key_binding_missing'));
    assert.ok(cdxMissingBind.reasonCodes.includes('echo_epoch_binding_missing'));

    // Scenario F (Round 2 P1-5): Control missing keyId when pairing has active keyId MUST fail control_key_missing and block full_linked
    const controlMissingKey = getHarnessesOverviewV2({
      ...baseOpts,
      pairingRecords: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        status: 'active',
        proofOfPossession: true,
        verifiedAt: now - 30000,
      }],
      controlEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        // omits keyId!
        protocolVersion: CONTROL_V2_PROTOCOL_VERSION,
        connectionEpoch: 3,
        verifiedControl: true,
        authenticatedAt: now - 5000,
        lastAppHeartbeatAt: now - 500,
        leaseExpiresAt: now + 44500,
      }],
      mcpEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        connectionEpoch: 3,
        protocolVersion: '2025-03-26',
        initializeOk: true,
        toolsListOk: true,
        challengeCallOk: true,
        verifiedAt: now - 1000,
      }],
      echoEvidence: [{
        coreInstanceId,
        platformId: 'codex',
        hostInstanceId: 'cdx-p15',
        keyId: 'k-2',
        connectionEpoch: 3,
        lastCommitFrameId: 'f-6',
        sameEchoDb: true,
        verifiedAt: now - 1000,
      }],
    });
    const cdxCtrlNoKey = controlMissingKey.primary.find((x) => x.platformId === 'codex');
    assert.notEqual(cdxCtrlNoKey.linkState, LINK_STATES.FULL_LINKED);
    assert.equal(cdxCtrlNoKey.verifiedCapabilities.control, false);
    assert.ok(cdxCtrlNoKey.reasonCodes.includes('control_key_missing'));
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
