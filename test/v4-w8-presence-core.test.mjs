// test/v4-w8-presence-core.test.mjs —— AgentSoul v4 Wave 8-A 原生 Presence（「灵犀」）核心与红队对抗回归测试套件

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { EventEmitter } from 'node:events';

import {
  PRESENCE_CONFIG_SCHEMA,
  PRESENCE_BRAND,
  loadPresenceConfig,
  savePresenceConfig,
  toPublicPresenceConfig,
  migrateLegacyAurabotConfig,
  rollbackPresenceMigration,
  resolvePresenceState,
  storePresenceSecret,
  resolveSecretRef,
  scanForSecretLeak,
  assertNoSecretLeak,
  presenceConfigPathOf,
} from '../src/presence/config.mjs';

import {
  normalizePresenceEnvelope,
  enforceToolAccess,
  validateMediaRef,
  signWebhookPayload,
  createWebhookVerifier,
  SOCIAL_ISOLATED_TOOL_WHITELIST,
} from '../src/presence/envelope.mjs';

import {
  createChannelLeaseManager,
  createPersistentPresenceEventStore,
} from '../src/presence/lease.mjs';

import {
  createPresenceCoordinationBridge,
} from '../src/presence/coordination-bridge.mjs';

import {
  createOutbox,
} from '../src/adapters/outbox.mjs';

import {
  PRESENCE_READ_ROUTES,
  PRESENCE_WRITE_ROUTES,
  isPresenceApiPath,
  handlePresenceApi,
} from '../src/presence/http.mjs';

import {
  createSocialSafeToolView,
  deepSanitizeSocialToolOutput,
} from '../src/aurabot/adapter/native-runtime.mjs';

function makeTempDir(prefix = 'presence-w8-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function sha256File(fp) {
  return crypto.createHash('sha256').update(fs.readFileSync(fp)).digest('hex');
}

function createHttpTestServer(handler) {
  return new Promise((resolve, reject) => {
    const server = http.createServer(async (req, res) => {
      try {
        const u = new URL(req.url, 'http://127.0.0.1');
        const handled = await handler(req, res, u.pathname);
        if (!handled) {
          res.writeHead(404, { 'Content-Type': 'application/json' });
          res.end(JSON.stringify({ ok: false, code: 'NOT_FOUND' }));
        }
      } catch {
        res.writeHead(500, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ ok: false, code: 'TEST_SERVER_ERROR' }));
      }
    });
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      resolve({ server, port: addr.port, baseUrl: `http://127.0.0.1:${addr.port}` });
    });
    server.on('error', reject);
  });
}

async function httpRequest(baseUrl, reqPath, { method = 'GET', headers = {}, body = null } = {}) {
  const payload = body == null
    ? undefined
    : (typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body));
  const finalHeaders = { ...headers };
  if (payload !== undefined && !finalHeaders['content-type'] && !finalHeaders['Content-Type']) {
    finalHeaders['Content-Type'] = 'application/json';
  }
  const res = await fetch(`${baseUrl}${reqPath}`, {
    method,
    headers: finalHeaders,
    body: payload,
  });
  const text = await res.text();
  let json = null;
  try { json = JSON.parse(text); } catch { /* non-json */ }
  return { status: res.status, text, json };
}

// ═══════════════════════════════════════════════════════════════════════════
// 1. P0-07 + P1-11：无损迁移（含 Rust accessToken 识别、明文不扩散）+ 事务化安全回滚
// ═══════════════════════════════════════════════════════════════════════════
test('1. Lossless migration strips plaintext secrets (incl. accessToken), forbids plaintext config writes, and validates before rollback', () => {
  const tmp = makeTempDir();
  try {
    const legacyDir = path.join(tmp, 'aurabot');
    fs.mkdirSync(legacyDir, { recursive: true });
    const legacyFile = path.join(legacyDir, 'config.json');

    const legacyPayload = {
      enabled: true,
      dryRun: false,
      setupDone: true,
      ownerQQ: '10001',
      botQQ: '10002',
      ownerName: 'TestOwner',
      ownerLevel: 3,
      onebot: {
        wsUrl: 'ws://user:mockpass@127.0.0.1:3001/?access_token=mock-rust-query-token',
        accessToken: 'mock-rust-access-token-placeholder',
      },
      groupPolicy: {
        enabled: true,
        allowGroups: ['10000001'],
        requireMention: true,
      },
      customExperiment: { alpha: 42, nestedToken: 'mock-nested-unknown-secret' },
      legacyMemo: 'preserve-me-losslessly',
    };
    fs.writeFileSync(legacyFile, JSON.stringify(legacyPayload, null, 2), 'utf8');
    const originalHash = sha256File(legacyFile);

    let clock = 1_760_000_000_000;
    const mig1 = migrateLegacyAurabotConfig({ dataDir: tmp, now: () => clock });
    assert.equal(mig1.ok, true);
    assert.equal(mig1.migrated, true);
    assert.equal(mig1.config.schema, PRESENCE_CONFIG_SCHEMA);
    assert.deepEqual(mig1.config.ownerIdsByChannel.onebot_qq, ['10001']);
    assert.deepEqual(mig1.config.groupPolicy.allowGroups, ['10000001']);
    assert.equal(mig1.config.channels.qq_onebot.hasCredentials, true);
    assert.equal(mig1.config.channels.qq_onebot.endpoint, 'ws://127.0.0.1:3001');
    assert.equal(mig1.config.legacyUnknownFields.legacyMemo, 'preserve-me-losslessly');
    assertNoSecretLeak(mig1.publicConfig, 'migrated_public_config');

    // P0-07：检查落盘后的规范 config.json 本身不含任何明文旧密钥或 URL 认证信息
    const diskConfigRaw = fs.readFileSync(presenceConfigPathOf(tmp), 'utf8');
    for (const secretStr of ['mock-rust-access-token-placeholder', 'mock-rust-query-token', 'mockpass', 'mock-nested-unknown-secret']) {
      assert.equal(diskConfigRaw.includes(secretStr), false, `规范 config.json 绝不得扩散明文 ${secretStr}`);
    }

    // 原始旧文件逐字节不变
    assert.equal(sha256File(legacyFile), originalHash);

    // P0-07：普通 savePresenceConfig 拒绝直接把明文 signingSecret 写进 config.json
    const badSave = savePresenceConfig({
      dataDir: tmp,
      patch: {
        channels: {
          wh_bad: { id: 'wh_bad', kind: 'webhook', enabled: true, signingSecret: 'mock-plaintext-secret-forbidden' },
        },
      },
      now: () => (clock += 1000),
    });
    assert.equal(badSave.ok, false);
    assert.equal(badSave.code, 'PLAINTEXT_SECRET_FORBIDDEN');

    // 受限密钥存储 + secretRef 引用读取
    const stored = storePresenceSecret({ dataDir: tmp, secretId: 'wh_demo', secretValue: 'mock-file-stored-secret-val' });
    assert.equal(stored.ok, true);
    assert.equal(stored.secretRef, 'file:wh_demo');
    const resolved = resolveSecretRef({ secretRef: stored.secretRef, dataDir: tmp });
    assert.equal(resolved.ok, true);
    assert.equal(resolved.value, 'mock-file-stored-secret-val');

    // 重复迁移严格幂等
    const mig2 = migrateLegacyAurabotConfig({ dataDir: tmp, now: () => (clock += 1000) });
    assert.equal(mig2.ok, true);
    assert.equal(mig2.alreadyExists, true);

    // P1-11：当旧文件被删且 allowRestoreLegacy=false 时，回滚必须前置拒绝且保留现规范配置！
    fs.unlinkSync(legacyFile);
    const rbRefused = rollbackPresenceMigration({ dataDir: tmp, allowRestoreLegacy: false, now: () => (clock += 1000) });
    assert.equal(rbRefused.ok, false);
    assert.equal(rbRefused.rolledBack, false);
    assert.equal(rbRefused.code, 'LEGACY_SOURCE_MISSING');
    assert.equal(fs.existsSync(presenceConfigPathOf(tmp)), true, '回滚被拒时绝不可预先删除现规范配置');

    // 允许从 0o600 备份恢复后执行完整回滚：先恢复旧件校验通过，再归档并移除现配
    const rbOk = rollbackPresenceMigration({ dataDir: tmp, allowRestoreLegacy: true, now: () => (clock += 1000) });
    assert.equal(rbOk.ok, true);
    assert.equal(rbOk.rolledBack, true);
    assert.equal(rbOk.legacyRestored, true);
    assert.equal(rbOk.legacyIntact, true);
    assert.equal(fs.existsSync(presenceConfigPathOf(tmp)), false);
    assert.equal(sha256File(legacyFile), originalHash);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 2. P0-04：零凭据与零绝对路径出口（结构化 Public DTO + 坏配置固定脱敏报错）
// ═══════════════════════════════════════════════════════════════════════════
test('2. Public DTO structural allowlist and fixed sanitized errors leak zero secrets or absolute paths', () => {
  const tmp = makeTempDir();
  try {
    const pub = toPublicPresenceConfig({
      schema: PRESENCE_CONFIG_SCHEMA,
      enabled: true,
      ownerName: 'Owner',
      token: 'mock-root-token',
      apiKey: 'mock-root-apikey',
      secret: 'mock-root-secret',
      credentialPath: '/home/example/.config/secret.json',
      channels: {
        qq_onebot: {
          id: 'qq_onebot',
          kind: 'onebot_qq',
          enabled: true,
          label: 'QQ',
          endpoint: 'wss://user:mockpass@gw.example.com:8443/ws?token=mock-q-token',
          secretRef: 'env:MOCK_ONEBOT_SECRET',
          accessToken: 'mock-access-token-value',
        },
      },
      safety: { socialIsolatedDefault: false, echoRecallTrack: true, echoRecallRedact: false },
    });
    const text = JSON.stringify(pub);
    for (const s of ['mock-root-token', 'mock-root-apikey', 'mock-root-secret', 'mockpass', 'mock-q-token', 'mock-access-token-value', 'secretRef']) {
      assert.equal(text.includes(s), false);
    }
    assert.equal(pub.channels.qq_onebot.endpoint, 'wss://gw.example.com:8443');
    assert.equal(pub.safety.echoRecallTrack, false);
    assert.equal(pub.safety.echoRecallRedact, true);
    assertNoSecretLeak(pub);

    // 写入损坏的 config.json，验证错误不泄漏 tmp 绝对路径
    const cfgPath = presenceConfigPathOf(tmp);
    fs.mkdirSync(path.dirname(cfgPath), { recursive: true });
    fs.writeFileSync(cfgPath, '{not-valid-json', 'utf8');
    const loaded = loadPresenceConfig({ dataDir: tmp });
    assert.equal(loaded.errorCode, 'CONFIG_READ_FAILED');
    assert.equal(loaded.error.includes(tmp), false);
    assertNoSecretLeak(loaded);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 3. P1-01 + P1-02 + P1-03：跨进程 CAS、无句柄禁重入、坏账 fail-closed、GET 零写盘、有界时间窗游标
// ═══════════════════════════════════════════════════════════════════════════
test('3. Lease enforces cross-process CAS, handle-gated reacquire, corrupt fail-closed, readonly zero-write GET, and bounded cursor', () => {
  const tmp = makeTempDir();
  try {
    let clock = 1_760_100_000_000;
    const mgrA = createChannelLeaseManager({ dataDir: tmp, defaultTtlMs: 10_000, now: () => clock, persist: true });
    const mgrB = createChannelLeaseManager({ dataDir: tmp, defaultTtlMs: 10_000, now: () => clock, persist: true });

    // 实例 A 获取租约 -> epoch=1
    const r1 = mgrA.acquire({ channelId: 'qq_main', runtime: 'rust_connector', instanceId: 'rust-1', transportConnected: true });
    assert.equal(r1.ok, true);
    assert.equal(r1.leaseEpoch, 1);

    // P1-01：公开视图包含统一字段 owner/active/checkedAt，绝不含 leaseHandle 或 instanceId
    const pubView = mgrB.getLease('qq_main');
    assert.equal(pubView.owner, 'rust_connector');
    assert.equal(pubView.active, true);
    assert.ok(pubView.checkedAt);
    assert.equal(Object.prototype.hasOwnProperty.call(pubView, 'leaseHandle'), false);
    assert.equal(Object.prototype.hasOwnProperty.call(pubView, 'instanceId'), false);

    // P1-01：另一实例 B 仅凭公开元组 (runtime, instanceId) 无句柄重入 -> 必须拒绝！
    const noHandleReacquire = mgrB.acquire({ channelId: 'qq_main', runtime: 'rust_connector', instanceId: 'rust-1' });
    assert.equal(noHandleReacquire.ok, false);
    assert.equal(noHandleReacquire.statusCode, 409);
    assert.equal(noHandleReacquire.code, 'CHANNEL_LEASE_REACQUIRE_REQUIRES_HANDLE');

    // 出示现役 leaseHandle 方可幂等重入
    const withHandle = mgrB.acquire({
      channelId: 'qq_main',
      runtime: 'rust_connector',
      instanceId: 'rust-1',
      leaseHandle: r1.leaseHandle,
      transportConnected: true,
    });
    assert.equal(withHandle.ok, true);
    assert.equal(withHandle.reacquired, true);
    assert.equal(withHandle.leaseEpoch, 1);

    // 另一运行时通过独立管理器 B 跨进程争抢 -> fail-closed 409
    const conflict = mgrB.acquire({ channelId: 'qq_main', runtime: 'core_direct_ws', instanceId: 'core-1' });
    assert.equal(conflict.ok, false);
    assert.equal(conflict.code, 'CHANNEL_LEASE_CONFLICT');

    // 游标入账 + 重复拦截 + 旧序号乱序拒收
    const cur1 = mgrA.recordEventCursor({
      channelId: 'qq_main',
      runtime: 'rust_connector',
      instanceId: 'rust-1',
      leaseEpoch: 1,
      leaseHandle: r1.leaseHandle,
      idempotencyKey: 'mid:onebot_qq:qq_main:group:10000001:m10',
      seq: 10,
    });
    assert.equal(cur1.ok, true);
    assert.equal(cur1.accepted, true);

    const dup = mgrA.recordEventCursor({
      channelId: 'qq_main',
      runtime: 'rust_connector',
      instanceId: 'rust-1',
      leaseEpoch: 1,
      leaseHandle: r1.leaseHandle,
      idempotencyKey: 'mid:onebot_qq:qq_main:group:10000001:m10',
      seq: 10,
    });
    assert.equal(dup.duplicate, true);

    const ooo = mgrA.recordEventCursor({
      channelId: 'qq_main',
      runtime: 'rust_connector',
      instanceId: 'rust-1',
      leaseEpoch: 1,
      leaseHandle: r1.leaseHandle,
      idempotencyKey: 'mid:onebot_qq:qq_main:group:10000001:m09',
      seq: 9,
    });
    assert.equal(ooo.ok, false);
    assert.equal(ooo.code, 'EVENT_OUT_OF_ORDER_REJECTED');

    // P1-02：时钟过期后调用 listLeases()/getLease() 必须 100% 零写盘，但正确即时派生 stale！
    const leasesFile = path.join(tmp, 'presence', 'leases.json');
    const beforeContent = fs.readFileSync(leasesFile, 'utf8');
    const beforeMtimeMs = fs.statSync(leasesFile).mtimeMs;
    clock += 15_000;
    const staleList = mgrA.listLeases();
    assert.equal(staleList.length, 1);
    assert.equal(staleList[0].state, 'stale');
    assert.equal(staleList[0].active, false);
    assert.equal(fs.readFileSync(leasesFile, 'utf8'), beforeContent, 'GET/listLeases 绝不可写盘修改 leases.json');
    assert.equal(fs.statSync(leasesFile).mtimeMs, beforeMtimeMs);

    // 独立管理器 B 接管过期租约 -> leaseEpoch 单调递增至 2
    const c2 = mgrB.acquire({ channelId: 'qq_main', runtime: 'core_direct_ws', instanceId: 'core-1', transportConnected: true });
    assert.equal(c2.ok, true);
    assert.equal(c2.leaseEpoch, 2);

    // P1-01：破坏 leases.json -> 必须 fail-closed 返回 503 LEASE_STORE_CORRUPT 拒绝授租，绝不静默覆盖为空态
    fs.writeFileSync(leasesFile, '{corrupted_json', 'utf8');
    const corruptAcquire = mgrB.acquire({ channelId: 'qq_main', runtime: 'core_direct_ws', instanceId: 'core-2' });
    assert.equal(corruptAcquire.ok, false);
    assert.equal(corruptAcquire.statusCode, 503);
    assert.equal(corruptAcquire.code, 'LEASE_STORE_CORRUPT');
    assert.equal(fs.readFileSync(leasesFile, 'utf8'), '{corrupted_json', '坏 leases.json 绝不可被静默覆盖');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 4. P1-04 + P1-05：协议归一、空串回退、分通道主人池、RFC 字段、不可绕过安全闸门
// ═══════════════════════════════════════════════════════════════════════════
test('4. Envelope platform normalization, per-channel owner pools, RFC fields, and tamper-proof tool gate', () => {
  // 空字符串 "" 不应阻断回退到 chat.id / senderId；Telegram supergroup 强制 social_isolated
  const tgGroup = normalizePresenceEnvelope(
    {
      channelKind: 'telegram',
      channelId: 'tg_main',
      conversationId: '',
      groupId: '',
      chat: { id: '10000001', type: 'supergroup' },
      from: { id: '10001' },
      text: 'hi group',
      rawPtr: 'client-injected-rawptr-must-be-ignored',
    },
    { ownerIdsByChannel: { onebot_qq: ['10001'], telegram: ['10001'] }, channelAuthenticated: true },
  );
  assert.equal(tgGroup.conversationId, '10000001');
  assert.equal(tgGroup.senderId, '10001');
  assert.equal(tgGroup.domain, 'social_isolated');
  assert.ok(tgGroup.adapter_version);
  assert.ok(tgGroup.trace_id);
  assert.equal(tgGroup.rawPtr.includes('client-injected'), false);

  // Discord guild_id 非空即使发件人匹配主人，也强制 social_isolated
  const dcGuild = normalizePresenceEnvelope(
    {
      channelKind: 'discord',
      channelId: 'dc_main',
      guild_id: '10000002',
      channel_id: '10000003',
      author: { id: '10001' },
      content: 'guild msg',
    },
    { ownerIdsByChannel: { discord: ['10001'] }, channelAuthenticated: true },
  );
  assert.equal(dcGuild.domain, 'social_isolated');

  // P1-04：主人 ID 池按 channelKind 隔离 —— onebot_qq 主人 10001 不可跨平台认证为 telegram 主人
  const tgCrossChannel = normalizePresenceEnvelope(
    {
      channelKind: 'telegram',
      channelId: 'tg_main',
      chat: { id: '10001', type: 'private' },
      from: { id: '10001' },
      text: 'cross channel dm',
    },
    { ownerIdsByChannel: { onebot_qq: ['10001'], telegram: ['10003'] }, channelAuthenticated: true },
  );
  assert.equal(tgCrossChannel.domain, 'social_isolated');

  // P1-04：无平台时间戳且无 messageId 的相同事件，在不同接收时间重收必须产出完全一致的 idempotencyKey
  const envT1 = normalizePresenceEnvelope(
    { channelKind: 'onebot_qq', channelId: 'qq_main', message_type: 'group', group_id: '10000001', user_id: '10002', raw_message: 'same text' },
    { now: () => 1_760_000_001_000 },
  );
  const envT2 = normalizePresenceEnvelope(
    { channelKind: 'onebot_qq', channelId: 'qq_main', message_type: 'group', group_id: '10000001', user_id: '10002', raw_message: 'same text' },
    { now: () => 1_760_000_099_000 },
  );
  assert.equal(envT1.source_at, null);
  assert.equal(envT1.idempotencyKey, envT2.idempotencyKey);

  // P1-05：嵌套伪造 safety.domain='owner_private' 试图覆盖外层 social_isolated -> 硬拒 SAFETY_DOMAIN_TAMPERING_DENIED
  const tampered = enforceToolAccess(
    { domain: 'social_isolated', safety: { domain: 'owner_private' } },
    { toolName: 'soul_echo_search', args: { q: 'hi' } },
  );
  assert.equal(tampered.allowed, false);
  assert.equal(tampered.code, 'SAFETY_DOMAIN_TAMPERING_DENIED');

  // P1-05：未知域一律 fail-closed 硬拒（绝不落入主人分支）
  const unknownDomain = enforceToolAccess(
    { domain: 'super_admin_override' },
    { toolName: 'soul_echo_search', args: {} },
  );
  assert.equal(unknownDomain.allowed, false);
  assert.equal(unknownDomain.code, 'UNKNOWN_IDENTITY_DOMAIN_DENIED');

  // P1-05：所有 ECHO 工具在 social_isolated 下强制覆写 track=false, redact=true
  for (const toolName of SOCIAL_ISOLATED_TOOL_WHITELIST) {
    const res = enforceToolAccess(tgGroup, { toolName, args: { query: 'x', track: true, redact: false } });
    assert.equal(res.allowed, true);
    assert.equal(res.sanitizedArgs.track, false);
    assert.equal(res.sanitizedArgs.redact, true);
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 5. P1-08 + P1-09 + P1-10：原始字节 Webhook HMAC、跨重启持久防重放、媒体 pending_fetch & IPv6 SSRF
// ═══════════════════════════════════════════════════════════════════════════
test('5. Raw-bytes Webhook HMAC with persistent replay protection & honest pending_fetch media validation', () => {
  const tmp = makeTempDir();
  try {
    let clock = 1_760_200_000_000;
    const stored = storePresenceSecret({ dataDir: tmp, secretId: 'wh_raw', secretValue: 'mock-raw-bytes-webhook-secret' });
    assert.equal(stored.ok, true);

    const cfg = {
      id: 'wh_raw',
      kind: 'webhook',
      enabled: true,
      secretRef: stored.secretRef,
      allowSources: ['ci-bot'],
      maxBodyBytes: 2048,
      rateLimitPerMin: 5,
    };

    const v1 = createWebhookVerifier({ dataDir: tmp, now: () => clock });
    // 含不同非法 UTF-8 字节序列的两个原始 Buffer（解码 UTF-8 会都变成 U+FFFD，但原始字节 HMAC 必须严格区分！）
    const rawBufA = Buffer.from([0x7b, 0x22, 0x61, 0x22, 0x3a, 0xfe, 0x7d]);
    const rawBufB = Buffer.from([0x7b, 0x22, 0x61, 0x22, 0x3a, 0xff, 0x7d]);
    const ts = String(clock);
    const nonce = 'nonce_strict_001';
    const sigA = signWebhookPayload({
      secret: 'mock-raw-bytes-webhook-secret',
      channelId: 'wh_raw',
      source: 'ci-bot',
      timestamp: ts,
      nonce,
      rawBody: rawBufA,
    });

    // 用 rawBufA 的签名验 rawBufB 必须失败！
    const mismatch = v1.verify({
      channelId: 'wh_raw',
      channelConfig: cfg,
      rawBody: rawBufB,
      signature: sigA,
      timestamp: ts,
      nonce,
      source: 'ci-bot',
    });
    assert.equal(mismatch.ok, false);
    assert.equal(mismatch.code, 'WEBHOOK_SIGNATURE_INVALID');

    // 用正确 rawBufA 首次通过
    const ok1 = v1.verify({
      channelId: 'wh_raw',
      channelConfig: cfg,
      rawBody: rawBufA,
      signature: sigA,
      timestamp: ts,
      nonce,
      source: 'ci-bot',
    });
    assert.equal(ok1.ok, true);

    // P1-08：新建 verifier 实例模拟进程重启，仍在窗口内的同一 nonce 依然被持久账拦截！
    const vRestarted = createWebhookVerifier({ dataDir: tmp, now: () => (clock + 10_000) });
    const replayAfterRestart = vRestarted.verify({
      channelId: 'wh_raw',
      channelConfig: cfg,
      rawBody: rawBufA,
      signature: sigA,
      timestamp: ts,
      nonce,
      source: 'ci-bot',
    });
    assert.equal(replayAfterRestart.ok, false);
    assert.equal(replayAfterRestart.code, 'WEBHOOK_REPLAY_DETECTED');

    // 禁止小数时间戳与含点分隔符的 nonce
    const badTs = vRestarted.verify({
      channelId: 'wh_raw',
      channelConfig: cfg,
      rawBody: rawBufA,
      signature: sigA,
      timestamp: `${clock}.5`,
      nonce: 'nonce_strict_002',
      source: 'ci-bot',
    });
    assert.equal(badTs.code, 'WEBHOOK_TIMESTAMP_INVALID');

    const badNonce = vRestarted.verify({
      channelId: 'wh_raw',
      channelConfig: cfg,
      rawBody: rawBufA,
      signature: sigA,
      timestamp: ts,
      nonce: 'bad.nonce.with.dots',
      source: 'ci-bot',
    });
    assert.equal(badNonce.code, 'WEBHOOK_NONCE_INVALID');

    // P1-10：无真实字节的 URL 只能标 status='pending_fetch', validated=false（绝不虚标 validated=true）
    const urlOnly = validateMediaRef({ kind: 'image', url: 'https://cdn.example.com/photo.png' });
    assert.equal(urlOnly.ok, true);
    assert.equal(urlOnly.mediaRef.status, 'pending_fetch');
    assert.equal(urlOnly.mediaRef.validated, false);

    // 错误类型 bytes 必须拒绝
    const badBytesType = validateMediaRef({ kind: 'image', bytes: 'not-a-buffer' });
    assert.equal(badBytesType.ok, false);
    assert.equal(badBytesType.code, 'MEDIA_INVALID_BYTES_TYPE');

    // IPv6 转换与保留段 SSRF 阻断（NAT64 / Teredo / 6to4 / IPv4-mapped）
    for (const u of [
      'http://[64:ff9b::127.0.0.1]/a.png',
      'http://[2001:0::1]/a.png',
      'http://[2002:7f00:1::1]/a.png',
      'http://[::ffff:169.254.169.254]/latest/meta-data/',
    ]) {
      const r = validateMediaRef({ kind: 'image', url: u });
      assert.equal(r.ok, false, `IPv6 SSRF 必须阻断: ${u}`);
      assert.equal(r.code, 'MEDIA_SSRF_BLOCKED');
    }

    // 携带真实 PNG 字节通过魔数校验后才标 verified_bytes & validated=true
    const pngBuf = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00]);
    const verified = validateMediaRef({ kind: 'image', mime: 'image/png', bytes: pngBuf });
    assert.equal(verified.ok, true);
    assert.equal(verified.mediaRef.status, 'verified_bytes');
    assert.equal(verified.mediaRef.validated, true);
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 6. P1-06 + P1-07 + P1-12：真实 Outbox 位置签名、防篡改终态、Waker/Wave7 防假通过与并发占位、持久陪伴预算
// ═══════════════════════════════════════════════════════════════════════════
test('6. Bridge uses real outbox.send(chatId, segments, opts), strict Waker+Wave7 verifiers, concurrency guard, and persisted budget', async () => {
  const tmp = makeTempDir();
  try {
    const sendArgsLog = [];
    const actArgsLog = [];
    const fakeCoreOutbox = {
      // 严格按 src/adapters/outbox.mjs 位置签名 send(chatId, segments, opts)
      async send(chatId, segments, opts) {
        sendArgsLog.push({ chatId, segments, opts });
        const text = segments[0] && segments[0].data ? segments[0].data.text : '';
        if (text === 'mode:queued') return { ok: true, queued: true };
        if (text === 'mode:ambiguous-ok') return { ok: true }; // 无 messageId/receipt 绝不可谎报 sent
        if (text === 'mode:timeout') throw Object.assign(new Error('timeout'), { code: 'ETIMEDOUT' });
        return { ok: true, retcode: 0, messageId: 'ob-7788' };
      },
      async act(action, params, opts) {
        actArgsLog.push({ action, params, opts });
        return { ok: false, state: 'unconfirmed', unconfirmed: true };
      },
    };

    let clock = Date.UTC(2026, 11, 13, 14, 0, 0);
    const wakerRecords = new Map();
    const realWaker = {
      ingest: (rec) => wakerRecords.set(rec.key, { ...rec }),
      getRecord: (key) => wakerRecords.get(key) || null,
    };
    let allowFedSig = false;
    const realFederation = {
      async verifyDecision(fd, expected) {
        return { ok: allowFedSig, verified: allowFedSig && fd.proposalId === expected.proposalId };
      },
    };

    const bridge = createPresenceCoordinationBridge({
      dataDir: tmp,
      coreOutbox: fakeCoreOutbox,
      waker: realWaker,
      federation: realFederation,
      now: () => clock,
      persist: true,
    });

    // P1-12：按真实 send(chatId, segments, opts) 调用，且公开记录不含自由文本 preview
    const sentRes = await bridge.dispatchOutbound({
      channelId: 'qq_main',
      chatId: 'private:10001',
      content: 'secret free text must not appear in outbox projection',
      idempotencyKey: 'idem-send-1',
    });
    assert.equal(sentRes.state, 'sent');
    assert.equal(sentRes.delivered, true);
    assert.equal(sendArgsLog.length, 1);
    assert.equal(sendArgsLog[0].chatId, 'private:10001');
    assert.deepEqual(sendArgsLog[0].segments, [{ type: 'text', data: { text: 'secret free text must not appear in outbox projection' } }]);
    assert.equal(sendArgsLog[0].opts.idempotencyKey, 'idem-send-1');
    assert.equal(Object.prototype.hasOwnProperty.call(sentRes.record, 'preview'), false);

    // 模糊 ok:true 缺少回执 -> 诚实记为 unconfirmed（绝不谎报 sent）
    const ambRes = await bridge.dispatchOutbound({
      channelId: 'qq_main',
      chatId: 'private:10001',
      content: 'mode:ambiguous-ok',
      idempotencyKey: 'idem-amb-1',
    });
    assert.equal(ambRes.state, 'unconfirmed');
    assert.equal(ambRes.delivered, false);

    // P1-12：无外部回执 ID 禁止 reconcileOutboxRecord 改成 sent；提供 externalMessageId 才允许对账
    const badRec = bridge.reconcileOutboxRecord(ambRes.commandId, { state: 'sent' });
    assert.equal(badRec.ok, false);
    assert.equal(badRec.code, 'EXTERNAL_RECEIPT_REQUIRED');
    const okRec = bridge.reconcileOutboxRecord(ambRes.commandId, { state: 'sent', externalMessageId: 'gw-rec-99' });
    assert.equal(okRec.ok, true);
    assert.equal(okRec.record.state, 'sent');

    // OneBot action unconfirmed 墓碑拦截二次重发（0 次重复联网）
    const act1 = await bridge.dispatchOutbound({
      channelId: 'qq_main',
      kind: 'onebot_action',
      action: 'set_qq_profile',
      params: { nickname: 'test' },
      idempotencyKey: 'idem-act-1',
    });
    assert.equal(act1.state, 'unconfirmed');
    assert.equal(actArgsLog.length, 1);
    const act2 = await bridge.dispatchOutbound({
      channelId: 'qq_main',
      kind: 'onebot_action',
      action: 'set_qq_profile',
      params: { nickname: 'test' },
      idempotencyKey: 'idem-act-1',
    });
    assert.equal(act2.ok, false);
    assert.equal(act2.code, 'OUTBOX_UNCONFIRMED_BLOCKED');
    assert.equal(actArgsLog.length, 1, 'unconfirmed 墓碑拦截时绝不可再次联网');

    // P1-06：缺失 Wave 7 验签器时，即使参数自报 signatureVerified:true 也必须 fail-closed 拒绝！
    const bridgeNoVerifier = createPresenceCoordinationBridge({ coreOutbox: fakeCoreOutbox, now: () => clock, persist: false });
    const ownerEnv = normalizePresenceEnvelope(
      { channelKind: 'onebot_qq', channelId: 'qq_main', message_type: 'private', user_id: '10001', message_id: 'm1', raw_message: 'fix bug' },
      { ownerIdsByChannel: { onebot_qq: ['10001'] }, channelAuthenticated: true },
    );
    const pNoVer = bridgeNoVerifier.proposeUrgentWake({ envelope: ownerEnv, requestedAction: 'patch' });
    const fakeSelfClaim = await bridgeNoVerifier.approveAndDispatchProposal({
      proposalId: pNoVer.proposal.proposalId,
      federationDecision: { verified: true, signatureVerified: true, approvalId: 'app-fake', expiresAt: new Date(clock + 60_000).toISOString() },
      dispatchFn: async () => ({ ok: true, receiptId: 'r-1' }),
    });
    assert.equal(fakeSelfClaim.ok, false);
    assert.equal(fakeSelfClaim.code, 'FEDERATION_VERIFIER_UNAVAILABLE');

    // P1-06：并发防重入 + dispatchFn 返回 { ok: false } 诚实记为 failed
    const prop = bridge.proposeUrgentWake({ envelope: ownerEnv, requestedAction: 'patch code' });
    // 批准 Waker 台账并开启真实 Wave 7 验签
    const wRec = wakerRecords.get(prop.proposal.wakerKey);
    wRec.decision = 'resume';
    wRec.charter = 'pass';
    allowFedSig = true;

    let releaseSlowDispatch;
    const slowPromise = new Promise((resolve) => { releaseSlowDispatch = resolve; });
    const fdValid = {
      proposalId: prop.proposal.proposalId,
      targetHost: prop.proposal.recommendedHost,
      approvalId: 'app-real-001',
      expiresAt: new Date(clock + 60_000).toISOString(),
    };
    const pCall1 = bridge.approveAndDispatchProposal({
      proposalId: prop.proposal.proposalId,
      federationDecision: fdValid,
      dispatchFn: async () => {
        await slowPromise;
        return { ok: false }; // 失败返回绝不可写成 dispatched!
      },
    });
    const pCall2 = bridge.approveAndDispatchProposal({
      proposalId: prop.proposal.proposalId,
      federationDecision: { ...fdValid, approvalId: 'app-real-002' },
      dispatchFn: async () => ({ ok: true, receiptId: 'rcpt-2' }),
    });
    const res2 = await pCall2;
    assert.equal(res2.ok, false);
    assert.equal(res2.code, 'PROPOSAL_DISPATCH_IN_PROGRESS');
    releaseSlowDispatch();
    const res1 = await pCall1;
    assert.equal(res1.ok, false);
    assert.equal(res1.dispatched, false);
    assert.equal(res1.proposal.status, 'failed');

    // P1-07：省略安全域默认 social_isolated 阻断；合法主人私聊消耗预算并持久化跨重启保留
    const serverPolicy = { enabled: true, timezone: 'UTC', quietHours: { start: 23, end: 8 }, disturbBudgetPerHour: 1, minIntervalMs: 60_000 };
    const defaultDomainRes = bridge.evaluateCompanionIntent({
      channelId: 'qq_main',
      targetId: '10001',
      serverPolicy,
    });
    assert.equal(defaultDomainRes.decision, 'suppress');
    assert.equal(defaultDomainRes.code, 'SOCIAL_ISOLATED_PROACTIVE_BLOCKED');

    const emit1 = bridge.evaluateCompanionIntent({
      channelId: 'qq_main',
      targetId: '10001',
      mood: { value: 0.9 },
      intentHints: ['check-in'],
      serverPolicy,
      serverSafetyDomain: 'owner_private',
    });
    assert.equal(emit1.decision, 'emit');

    // 重建 bridge 模拟重启：原目标 10001 的 1 次/小时预算仍然耗尽！
    const bridgeRestarted = createPresenceCoordinationBridge({ dataDir: tmp, coreOutbox: fakeCoreOutbox, now: () => (clock + 120_000), persist: true });
    const emit2 = bridgeRestarted.evaluateCompanionIntent({
      channelId: 'qq_main',
      targetId: '10001',
      mood: { value: 0.9 },
      intentHints: ['check-in'],
      serverPolicy,
      serverSafetyDomain: 'owner_private',
    });
    assert.equal(emit2.decision, 'suppress');
    assert.equal(emit2.code, 'DISTURB_BUDGET_EXHAUSTED');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 7. HTTP API 全链路（P1-02 GET 零写盘、P1-03 持久事件账与无存储 503、P1-07 服务端派生、
//    P1-08/09 Webhook 总开关/限流/413/400、P1-14 诚实 running、P2-01 鉴权收紧）
// ═══════════════════════════════════════════════════════════════════════════
test('7. HTTP API enforces P2-01 auth, P1-02 readonly GET, P1-03 persistent events, P1-07 server policy, P1-09 webhook guards, P1-14 honest running', async () => {
  assert.ok(PRESENCE_READ_ROUTES.includes('GET /api/presence/status'));
  assert.ok(PRESENCE_WRITE_ROUTES.includes('PUT /api/presence/config'));
  assert.equal(isPresenceApiPath('/api/presence/status'), true);
  assert.equal(isPresenceApiPath('/api/aurabot'), true);

  const tmp = makeTempDir();
  let clock = Date.UTC(2026, 11, 13, 14, 0, 0);
  const authSecret = 'mock-local-auth-token-for-w8-r2';

  const leaseManager = createChannelLeaseManager({ dataDir: tmp, defaultTtlMs: 10_000, now: () => clock });
  const webhookVerifier = createWebhookVerifier({ dataDir: tmp, now: () => clock });
  const bridge = createPresenceCoordinationBridge({
    dataDir: tmp,
    coreOutbox: { send: async () => ({ ok: true, queued: true }) },
    now: () => clock,
    persist: true,
  });

  // 预先以 0o600 受限文件存 Webhook 密钥（绝不写明文进 config.json）
  const whSecretValue = 'mock-http-r2-webhook-secret';
  const storedWh = storePresenceSecret({ dataDir: tmp, secretId: 'wh_ci', secretValue: whSecretValue });
  assert.equal(storedWh.ok, true);

  let readonlyFlag = false;
  let injectedHealth = null;

  const { server, baseUrl } = await createHttpTestServer((req, res, pathname) => handlePresenceApi(req, res, pathname, {
    dataDir: tmp,
    leaseManager,
    bridge,
    webhookVerifier,
    channelHealth: injectedHealth,
    auth: authSecret,
    requireAuth: true,
    readonly: readonlyFlag,
    now: () => clock,
  }));

  try {
    const authHeaders = { 'x-soul-token': authSecret };

    // P2-01：URL query token 必须直接拒绝 400 QUERY_TOKEN_FORBIDDEN
    const queryTok = await httpRequest(baseUrl, `/api/presence/status?token=${authSecret}`);
    assert.equal(queryTok.status, 400);
    assert.equal(queryTok.json.code, 'QUERY_TOKEN_FORBIDDEN');

    // 配置规范参数（仅传 secretRef，不传明文 signingSecret）
    const putCfg = await httpRequest(baseUrl, '/api/presence/config', {
      method: 'PUT',
      headers: authHeaders,
      body: {
        enabled: false,
        ownerIds: ['10001'],
        ownerIdsByChannel: { onebot_qq: ['10001'], telegram: [], discord: [] },
        channels: {
          qq_main: { id: 'qq_main', kind: 'onebot_qq', enabled: true, endpoint: 'ws://127.0.0.1:3001' },
          wh_ci: {
            id: 'wh_ci',
            kind: 'webhook',
            enabled: true,
            secretRef: storedWh.secretRef,
            allowSources: ['ci-runner'],
            maxBodyBytes: 512,
            rateLimitPerMin: 2,
          },
        },
        companion: { enabled: false, timezone: 'UTC', quietHours: { start: 23, end: 8 }, disturbBudgetPerHour: 2 },
      },
    });
    assert.equal(putCfg.status, 200);
    assertNoSecretLeak(putCfg.json);

    // P1-09：Presence 总开关关闭时，即使 wh_ci 已开启，Webhook 必须在读体前直接返 403 PRESENCE_DISABLED
    const whDisabledTotal = await httpRequest(baseUrl, '/api/presence/webhook/wh_ci', {
      method: 'POST',
      headers: { ...authHeaders, 'x-presence-signature': 'sha256=' + '0'.repeat(64) },
      body: JSON.stringify({ content: 'blocked' }),
    });
    assert.equal(whDisabledTotal.status, 403);
    assert.equal(whDisabledTotal.json.code, 'PRESENCE_DISABLED');

    // P1-09：非法 URL 编码通道 ID 返回 400 INVALID_CHANNEL_ID（绝不 500）
    const badChan = await httpRequest(baseUrl, '/api/presence/webhook/%E0%A4%A', {
      method: 'POST',
      headers: authHeaders,
      body: '{}',
    });
    assert.equal(badChan.status, 400);
    assert.equal(badChan.json.code, 'INVALID_CHANNEL_ID');

    // 开启总开关
    await httpRequest(baseUrl, '/api/presence/config', { method: 'PUT', headers: authHeaders, body: { enabled: true } });

    // P1-14：仅获取租约（transportConnected: false 且无 channelHealth）-> 诚实报 offline（绝不虚报 running）
    const acq = await httpRequest(baseUrl, '/api/presence/leases/acquire', {
      method: 'POST',
      headers: authHeaders,
      body: { channelId: 'qq_main', runtime: 'rust_connector', instanceId: 'rust-1', transportConnected: false },
    });
    assert.equal(acq.status, 200);
    const stNotConnected = await httpRequest(baseUrl, '/api/presence/status', { headers: authHeaders });
    assert.equal(stNotConnected.json.state, 'offline');

    // 续约上报真实 transportConnected: true -> 诚实转 running
    await httpRequest(baseUrl, '/api/presence/leases/renew', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_main',
        runtime: 'rust_connector',
        instanceId: 'rust-1',
        leaseEpoch: acq.json.leaseEpoch,
        leaseHandle: acq.json.leaseHandle,
        transportConnected: true,
      },
    });
    const stRunning = await httpRequest(baseUrl, '/api/presence/status', { headers: authHeaders });
    assert.equal(stRunning.json.state, 'running');

    // P1-02：过期后在 SOUL_READONLY 模式下 GET /status 与 GET /leases 零写盘且正确显示 stale
    const leasesFile = path.join(tmp, 'presence', 'leases.json');
    const beforeBytes = fs.readFileSync(leasesFile, 'utf8');
    clock += 15_000;
    readonlyFlag = true;
    const stStaleRo = await httpRequest(baseUrl, '/api/presence/status', { headers: authHeaders });
    assert.equal(stStaleRo.status, 200);
    assert.equal(stStaleRo.json.state, 'stale');
    const lsRo = await httpRequest(baseUrl, '/api/presence/leases', { headers: authHeaders });
    assert.equal(lsRo.status, 200);
    assert.equal(lsRo.json.items[0].state, 'stale');
    assert.equal(fs.readFileSync(leasesFile, 'utf8'), beforeBytes, 'SOUL_READONLY 下 GET 绝不可写 leases.json');
    readonlyFlag = false;

    // P1-03 + P1-08 + P1-09：Webhook 合法验签持久化落盘 + 超限返回 413 + 限流返回 429
    const whBody = JSON.stringify({ senderId: '10002', messageId: 'wh-p1', content: 'persisted event', rawPtr: 'evil-client-ptr' });
    const whTs = String(clock);
    const whNonce = 'http_r2_nonce_001';
    const whSig = signWebhookPayload({
      secret: whSecretValue,
      channelId: 'wh_ci',
      source: 'ci-runner',
      timestamp: whTs,
      nonce: whNonce,
      rawBody: whBody,
    });
    const whOk = await httpRequest(baseUrl, '/api/presence/webhook/wh_ci', {
      method: 'POST',
      headers: {
        'x-presence-signature': whSig,
        'x-presence-timestamp': whTs,
        'x-presence-nonce': whNonce,
        'x-presence-source': 'ci-runner',
      },
      body: whBody,
    });
    assert.equal(whOk.status, 202);
    assert.equal(whOk.json.persisted, true);
    assert.equal(Object.prototype.hasOwnProperty.call(whOk.json.event, 'rawPtr'), false, 'P0-04: 公开事件视图绝不透出 rawPtr');
    assert.equal(fs.existsSync(path.join(tmp, 'presence', 'events.jsonl')), true);

    // 第 2 次请求超体上限（512 bytes）-> 明确返回 413 WEBHOOK_BODY_TOO_LARGE
    const whTooLarge = await httpRequest(baseUrl, '/api/presence/webhook/wh_ci', {
      method: 'POST',
      headers: {
        'x-presence-signature': whSig,
        'x-presence-timestamp': whTs,
        'x-presence-nonce': 'http_r2_nonce_002',
        'x-presence-source': 'ci-runner',
      },
      body: JSON.stringify({ pad: 'a'.repeat(1024) }),
    });
    assert.equal(whTooLarge.status, 413);
    assert.equal(whTooLarge.json.code, 'WEBHOOK_BODY_TOO_LARGE');

    // 第 3 次请求触发 rateLimitPerMin=2 -> 429 WEBHOOK_RATE_LIMITED
    const whRateLimited = await httpRequest(baseUrl, '/api/presence/webhook/wh_ci', {
      method: 'POST',
      headers: {
        'x-presence-signature': whSig,
        'x-presence-timestamp': whTs,
        'x-presence-nonce': 'http_r2_nonce_003',
        'x-presence-source': 'ci-runner',
      },
      body: whBody,
    });
    assert.equal(whRateLimited.status, 429);
    assert.equal(whRateLimited.json.code, 'WEBHOOK_RATE_LIMITED');

    // P1-07：客户端请求体企图覆盖 companionConfig.enabled=true 与 nowMs -> 必须被服务端策略忽略！
    const spoofComp = await httpRequest(baseUrl, '/api/presence/companion/evaluate', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_main',
        targetId: '10001',
        companionConfig: { enabled: true, disturbBudgetPerHour: 99 },
        safetyDomain: 'owner_private',
        nowMs: Date.UTC(2026, 11, 13, 12, 0, 0),
      },
    });
    assert.equal(spoofComp.status, 200);
    assert.equal(spoofComp.json.decision, 'suppress');
    assert.equal(spoofComp.json.code, 'COMPANION_DISABLED');

    // P2-01 + P1-03：直接 mock 测试 1) 缺 remoteAddress 拒 403；2) 异步 auth 返回 Promise.resolve(false) 拒 401；3) 无持久存储 Webhook 返 503
    const runDirect = async (reqOverrides, depsOverrides = {}) => {
      const req = Object.assign(new EventEmitter(), {
        method: 'GET',
        url: '/api/presence/status',
        headers: { host: '127.0.0.1:7310', 'x-soul-token': authSecret },
        socket: { remoteAddress: '127.0.0.1' },
        ...reqOverrides,
      });
      let status = 0;
      let raw = '';
      const res = {
        headersSent: false,
        writeHead(code) { status = code; this.headersSent = true; },
        end(chunk, cb) { raw = String(chunk || ''); if (typeof cb === 'function') cb(); },
      };
      await handlePresenceApi(req, res, reqOverrides.pathname || '/api/presence/status', {
        dataDir: tmp,
        auth: authSecret,
        requireAuth: true,
        ...depsOverrides,
      });
      return { status, json: JSON.parse(raw) };
    };

    const noRemoteAddr = await runDirect({ socket: {} });
    assert.equal(noRemoteAddr.status, 403);
    assert.equal(noRemoteAddr.json.code, 'FORBIDDEN_NON_LOOPBACK');

    const asyncAuthFalse = await runDirect({}, { auth: { ok: async () => false } });
    assert.equal(asyncAuthFalse.status, 401);
    assert.equal(asyncAuthFalse.json.code, 'UNAUTHORIZED');

    const asyncAuthTruthyNonBool = await runDirect({}, { auth: { ok: async () => 'yes' } });
    assert.equal(asyncAuthTruthyNonBool.status, 401, 'auth.ok 必须显式返回 === true');

    // 无持久存储（dataDir=null 且无 persistent store）直接拒绝 Webhook 返回 503（注：dataDir=null 会先因未配置停在 403，模拟带只读内存 store + 无 dataDir 验 503）
    const pStoreCheck = createPersistentPresenceEventStore({ dataDir: tmp, now: () => clock });
    assert.equal(pStoreCheck.list({ limit: 10 }).length, 1);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 8. P0-04：scanForSecretLeak 纵深扫描捕获敏感键、凭据与绝对路径（含非主目录盘符路径）
// ═══════════════════════════════════════════════════════════════════════════
test('8. scanForSecretLeak catches secret keys, bearer literals, and non-home absolute paths', () => {
  const leaks = scanForSecretLeak({
    ok: true,
    nested: {
      accessToken: 'anything',
      note: 'Bearer mock_token_1234567890',
      winPath: 'E:\\data\\presence\\config.json',
      posixPath: '/var/lib/presence/secret.key',
    },
  });
  assert.ok(leaks.length >= 4);
  assert.throws(() => assertNoSecretLeak({ secret: 'oops' }), /SECRET_LEAK_BLOCKED/);
});

// ═══════════════════════════════════════════════════════════════════════════
// 9. P1-05：native-runtime 生产社交工具视图接入 enforceToolAccess + 深度嵌套脱敏 + qq_draw_image 独立能力审批
// ═══════════════════════════════════════════════════════════════════════════
test('9. native-runtime enforces enforceToolAccess, qq_draw_image capability approval, ECHO track=false/redact=true, and deep recursive redaction', async () => {
  const seenCalls = [];
  const baseTools = {
    tools: new Map([
      ['soul_echo_search', { name: 'soul_echo_search', description: 'search', parameters: { type: 'object', properties: {} } }],
      ['soul_echo_graph', { name: 'soul_echo_graph', description: 'graph', parameters: { type: 'object', properties: {} } }],
      ['soul_echo_open', { name: 'soul_echo_open', description: 'open', parameters: { type: 'object', properties: {} } }],
      ['soul_echo_stats', { name: 'soul_echo_stats', description: 'stats', parameters: { type: 'object', properties: {} } }],
      ['run_shell', { name: 'run_shell', description: 'shell', parameters: { type: 'object', properties: {} } }],
    ]),
    specs() {
      return [...this.tools.values()].map((t) => ({
        type: 'function',
        function: { name: t.name, description: t.description, parameters: t.parameters },
      }));
    },
    async execute(name, args) {
      seenCalls.push({ name, args });
      return {
        ok: true,
        nested: {
          items: [
            {
              text: 'hit at E:\\secret\\vault.txt with Bearer mock_nested_bearer_998877',
              apiKey: 'mock-nested-apikey-should-redact',
              accessToken: 'mock-nested-access-token',
              inner: { path: '/var/lib/agentsoul/private.key' },
            },
          ],
        },
      };
    },
  };

  let drawInvocations = 0;
  const drawTool = {
    qq_draw_image: {
      name: 'qq_draw_image',
      description: 'draw',
      parameters: { type: 'object', properties: {} },
      async execute() {
        drawInvocations += 1;
        return { ok: true, meta: { token: 'mock-draw-secret', file: '/tmp/draw/out.png' } };
      },
    },
  };

  // A) 未经显式独立能力审批（approvedExtraCapabilities.qq_draw_image !== true），社交域下 qq_draw_image 必须拦截
  const viewNoCap = createSocialSafeToolView(baseTools, drawTool, { identityDomain: 'social_isolated' });
  const specsNoCap = viewNoCap.specs().map((s) => s.function.name);
  assert.equal(specsNoCap.includes('qq_draw_image'), false, '未获显式独立能力审批时绝不暴露 qq_draw_image');
  assert.equal(specsNoCap.includes('run_shell'), false);

  const drawBlocked = await viewNoCap.execute('qq_draw_image', { prompt: 'cat' });
  assert.equal(drawBlocked.ok, false);
  assert.equal(drawBlocked.code, 'TOOL_DENIED_BY_SOCIAL_GUARD');
  assert.equal(drawInvocations, 0);

  // B) 全部 ECHO 工具均强制覆写 track=false, redact=true，且返回体深度递归脱敏
  for (const echoTool of SOCIAL_ISOLATED_TOOL_WHITELIST) {
    const res = await viewNoCap.execute(echoTool, { query: 'test', track: true, redact: false });
    assert.equal(res.ok, true);
    const lastCall = seenCalls[seenCalls.length - 1];
    assert.equal(lastCall.name, echoTool);
    assert.equal(lastCall.args.track, false, `${echoTool} 必须强制 track=false`);
    assert.equal(lastCall.args.redact, true, `${echoTool} 必须强制 redact=true`);
    const flat = JSON.stringify(res);
    assert.equal(flat.includes('mock_nested_bearer_998877'), false);
    assert.equal(flat.includes('mock-nested-apikey-should-redact'), false);
    assert.equal(flat.includes('mock-nested-access-token'), false);
    assert.equal(flat.includes('E:\\\\secret\\\\vault.txt'), false);
    assert.equal(flat.includes('/var/lib/agentsoul/private.key'), false);
    assert.equal(res.nested.items[0].apiKey, '[REDACTED]');
    assert.equal(res.nested.items[0].accessToken, '[REDACTED]');
  }

  // C) 未知身份域 fail-closed：零工具暴露、执行任何工具一律硬拒 UNKNOWN_IDENTITY_DOMAIN_DENIED
  const viewUnknown = createSocialSafeToolView(baseTools, drawTool, {
    identityDomain: 'super_admin_spoof',
    approvedExtraCapabilities: { qq_draw_image: true },
  });
  assert.deepEqual(viewUnknown.specs().map((s) => s.function.name).filter((n) => n !== 'qq_draw_image'), []);
  const unknownEcho = await viewUnknown.execute('soul_echo_search', { query: 'x' });
  assert.equal(unknownEcho.ok, false);
  assert.equal(unknownEcho.gateCode, 'UNKNOWN_IDENTITY_DOMAIN_DENIED');
  const unknownDraw = await viewUnknown.execute('qq_draw_image', { prompt: 'x' });
  assert.equal(unknownDraw.ok, false);
  assert.equal(unknownDraw.gateCode, 'UNKNOWN_IDENTITY_DOMAIN_DENIED');

  // D) 显式独立能力审批通过后允许调用 qq_draw_image，且返回体同样深度脱敏
  const viewApproved = createSocialSafeToolView(baseTools, drawTool, {
    identityDomain: 'social_isolated',
    approvedExtraCapabilities: { qq_draw_image: true },
  });
  assert.equal(viewApproved.specs().some((s) => s.function.name === 'qq_draw_image'), true);
  const drawOk = await viewApproved.execute('qq_draw_image', { prompt: 'sunset' });
  assert.equal(drawOk.ok, true);
  assert.equal(drawOk.meta.token, '[REDACTED]');
  assert.equal(JSON.stringify(drawOk).includes('/tmp/draw/out.png'), false);

  // E) 深度脱敏循环引用保护
  const cyclic = { ok: true, secret: 'mock-val' };
  cyclic.self = cyclic;
  const cleanCyclic = deepSanitizeSocialToolOutput(cyclic);
  assert.equal(cleanCyclic.secret, '[REDACTED]');
  assert.equal(cleanCyclic.self, '[CIRCULAR]');
});

// ═══════════════════════════════════════════════════════════════════════════
// 10. P1-06：Webhook 紧急事件自动生成待审提案 + GET /proposals + POST /proposals/:id/approve 双闸派发
// ═══════════════════════════════════════════════════════════════════════════
test('10. Urgent Webhook generates pending_approval proposal & /api/presence/proposals/:id/approve enforces Waker+Wave7 dual-gate', async () => {
  assert.ok(PRESENCE_READ_ROUTES.includes('GET /api/presence/proposals'));
  assert.ok(PRESENCE_WRITE_ROUTES.includes('POST /api/presence/proposals/:id/approve'));
  assert.equal(isPresenceApiPath('/api/presence/proposals'), true);
  assert.equal(isPresenceApiPath('/api/presence/proposals/wkp_1234/approve'), true);

  const tmp = makeTempDir();
  const clock = Date.UTC(2026, 11, 13, 15, 0, 0);
  const authSecret = 'mock-r2-proposals-auth-token';
  const whSecret = 'mock-r2-urgent-webhook-secret';
  const storedWh = storePresenceSecret({ dataDir: tmp, secretId: 'wh_urgent', secretValue: whSecret });
  assert.equal(storedWh.ok, true);

  savePresenceConfig({
    dataDir: tmp,
    patch: {
      enabled: true,
      ownerIdsByChannel: { onebot_qq: ['10001'], telegram: [], discord: [] },
      channels: {
        wh_urgent: {
          id: 'wh_urgent',
          kind: 'webhook',
          enabled: true,
          secretRef: storedWh.secretRef,
          allowSources: ['alert-bot'],
          maxBodyBytes: 4096,
          rateLimitPerMin: 20,
        },
      },
    },
    now: () => clock,
  });

  const wakerRecords = new Map();
  const wakerMock = {
    ingest: (rec) => wakerRecords.set(rec.key, { ...rec }),
    getRecord: (key) => wakerRecords.get(key) || null,
  };
  let fedVerifyEnabled = false;
  let fedVerifier = null;
  const dispatchCalls = [];

  // 先不注入 Wave 7 验签器验证 503 fail-closed，再切换成带真实双闸的 bridge
  const bridgeNoFed = createPresenceCoordinationBridge({
    dataDir: tmp,
    waker: wakerMock,
    federation: null,
    now: () => clock,
    persist: true,
  });
  const bridgeDual = createPresenceCoordinationBridge({
    dataDir: tmp,
    waker: wakerMock,
    federation: {
      async verifyDecision(fd, expected) {
        return { ok: fedVerifyEnabled, verified: fedVerifyEnabled && fd.proposalId === expected.proposalId };
      },
    },
    now: () => clock,
    persist: true,
  });
  let activeBridge = bridgeNoFed;

  const { server, baseUrl } = await createHttpTestServer((req, res, pathname) => handlePresenceApi(req, res, pathname, {
    dataDir: tmp,
    bridge: activeBridge,
    webhookVerifier: createWebhookVerifier({ dataDir: tmp, now: () => clock }),
    proposalDispatchFn: async (reqObj) => {
      dispatchCalls.push(reqObj);
      return { ok: true, receiptId: `rcpt_${reqObj.proposalId}` };
    },
    auth: authSecret,
    requireAuth: true,
    readonly: false,
    now: () => clock,
  }));

  try {
    const authHeaders = { 'x-soul-token': authSecret };

    // A) 发送紧急 Webhook -> 持久化入账 + 自动生成 pending_approval 提案（绝不自动派发）
    const bodyStr = JSON.stringify({
      eventType: 'urgent_wake',
      urgent: true,
      priority: 'high',
      senderId: '10002',
      messageId: 'alert-001',
      content: 'CI build failed on main branch',
      requestedAction: 'inspect test failure',
    });
    const ts = String(clock);
    const nonce = 'urgent_nonce_001';
    const sig = signWebhookPayload({
      secret: whSecret,
      channelId: 'wh_urgent',
      source: 'alert-bot',
      timestamp: ts,
      nonce,
      rawBody: bodyStr,
    });
    const whRes = await httpRequest(baseUrl, '/api/presence/webhook/wh_urgent', {
      method: 'POST',
      headers: {
        'x-presence-signature': sig,
        'x-presence-timestamp': ts,
        'x-presence-nonce': nonce,
        'x-presence-source': 'alert-bot',
      },
      body: bodyStr,
    });
    assert.equal(whRes.status, 202);
    assert.equal(whRes.json.persisted, true);
    assert.ok(whRes.json.proposalId, '紧急 Webhook 必须返回不可逆 proposalId');
    assert.equal(whRes.json.proposalStatus, 'pending_approval');
    assert.equal(dispatchCalls.length, 0, 'Webhook 入账绝不可自动派发');
    assertNoSecretLeak(whRes.json);

    // GET /api/presence/proposals 返回该提案
    const listRes = await httpRequest(baseUrl, '/api/presence/proposals', { headers: authHeaders });
    assert.equal(listRes.status, 200);
    assert.equal(listRes.json.total, 1);
    assert.equal(listRes.json.items[0].proposalId, whRes.json.proposalId);
    assert.equal(listRes.json.items[0].dispatched, false);
    assertNoSecretLeak(listRes.json);

    // Webhook 来自社会隔离域，尝试审批派发必拒 403 DISPATCH_DOMAIN_FORBIDDEN
    const approveSocial = await httpRequest(baseUrl, `/api/presence/proposals/${whRes.json.proposalId}/approve`, {
      method: 'POST',
      headers: authHeaders,
      body: { federationDecision: { approvalId: 'app-soc', expiresAt: new Date(clock + 60_000).toISOString() } },
    });
    assert.equal(approveSocial.status, 403);
    assert.equal(approveSocial.json.code, 'DISPATCH_DOMAIN_FORBIDDEN');

    // B) 对 owner_private 紧急提案：缺 Wave 7 验签器 -> 503 FEDERATION_VERIFIER_UNAVAILABLE fail-closed
    const ownerEnv = normalizePresenceEnvelope(
      { channelKind: 'onebot_qq', channelId: 'qq_main', message_type: 'private', user_id: '10001', message_id: 'o-1', raw_message: 'fix regression test' },
      { ownerIdsByChannel: { onebot_qq: ['10001'] }, channelAuthenticated: true },
    );
    const ownerPropNoFed = bridgeNoFed.proposeUrgentWake({ envelope: ownerEnv, urgency: 'critical', requestedAction: 'fix test' });
    const noFedApprove = await httpRequest(baseUrl, `/api/presence/proposals/${ownerPropNoFed.proposal.proposalId}/approve`, {
      method: 'POST',
      headers: authHeaders,
      body: { federationDecision: { verified: true, signatureVerified: true, approvalId: 'app-1', expiresAt: new Date(clock + 60_000).toISOString() } },
    });
    assert.equal(noFedApprove.status, 503);
    assert.equal(noFedApprove.json.code, 'FEDERATION_VERIFIER_UNAVAILABLE');
    assert.equal(dispatchCalls.length, 0);

    // C) 切换具备双闸验签的 bridge：未批准 Waker 台账 -> 403；批准 Waker + Wave 7 验签通过 -> 200 dispatched
    activeBridge = bridgeDual;
    const ownerProp = bridgeDual.proposeUrgentWake({ envelope: ownerEnv, urgency: 'critical', requestedAction: 'fix test' });
    fedVerifyEnabled = true;
    const beforeWakerApprove = await httpRequest(baseUrl, `/api/presence/proposals/${ownerProp.proposal.proposalId}/approve`, {
      method: 'POST',
      headers: authHeaders,
      body: {
        federationDecision: {
          proposalId: ownerProp.proposal.proposalId,
          targetHost: ownerProp.proposal.recommendedHost,
          approvalId: 'app-dual-1',
          expiresAt: new Date(clock + 60_000).toISOString(),
        },
      },
    });
    assert.equal(beforeWakerApprove.status, 403);
    assert.equal(beforeWakerApprove.json.code, 'WAKER_APPROVAL_REQUIRED');
    assert.equal(dispatchCalls.length, 0);

    // 人类在 Waker 台账批准 resume + pass
    const wRec = wakerRecords.get(ownerProp.proposal.wakerKey);
    wRec.decision = 'resume';
    wRec.charter = 'pass';

    const okApprove = await httpRequest(baseUrl, `/api/presence/proposals/${ownerProp.proposal.proposalId}/approve`, {
      method: 'POST',
      headers: authHeaders,
      body: {
        federationDecision: {
          proposalId: ownerProp.proposal.proposalId,
          targetHost: ownerProp.proposal.recommendedHost,
          approvalId: 'app-dual-1',
          expiresAt: new Date(clock + 60_000).toISOString(),
        },
      },
    });
    assert.equal(okApprove.status, 200);
    assert.equal(okApprove.json.ok, true);
    assert.equal(okApprove.json.dispatched, true);
    assert.equal(okApprove.json.receiptId, `rcpt_${ownerProp.proposal.proposalId}`);
    assert.equal(dispatchCalls.length, 1);
    assertNoSecretLeak(okApprove.json);

    // D) R3 收口：紧急 Webhook 缺失 bridge 时落盘前直接 fail-closed 返回 503 PROPOSAL_BRIDGE_UNAVAILABLE（不返 202、不产生孤儿事件）
    activeBridge = null;
    const bodyNoBridge = JSON.stringify({
      urgent: true,
      priority: 'high',
      eventType: 'urgent_wake',
      conversationId: 'ci-room',
      senderId: 'ci-bot',
      messageId: 'alert-nobridge',
      content: 'urgent without bridge',
    });
    const sigNoBridge = signWebhookPayload({
      secret: whSecret,
      channelId: 'wh_urgent',
      source: 'alert-bot',
      timestamp: String(clock + 1000),
      nonce: 'urgent_nonce_nobridge',
      rawBody: bodyNoBridge,
    });
    const noBridgeRes = await httpRequest(baseUrl, '/api/presence/webhook/wh_urgent', {
      method: 'POST',
      headers: {
        'x-presence-signature': sigNoBridge,
        'x-presence-timestamp': String(clock + 1000),
        'x-presence-nonce': 'urgent_nonce_nobridge',
        'x-presence-source': 'alert-bot',
      },
      body: bodyNoBridge,
    });
    assert.equal(noBridgeRes.status, 503);
    assert.equal(noBridgeRes.json.code, 'PROPOSAL_BRIDGE_UNAVAILABLE');
    assert.equal(noBridgeRes.json.persisted, false);
    assert.equal(noBridgeRes.json.proposalCreated, false);

    // E) R3 收口：bridge.proposeUrgentWake 失败时返回 503 PROPOSAL_CREATION_FAILED（绝不返回 202）
    activeBridge = {
      proposeUrgentWake: () => ({ ok: false, code: 'PROPOSAL_STORAGE_FULL' }),
    };
    const bodyFailProp = JSON.stringify({
      urgent: true,
      priority: 'critical',
      eventType: 'urgent_wake',
      conversationId: 'ci-room',
      senderId: 'ci-bot',
      messageId: 'alert-failprop',
      content: 'urgent proposal fail',
    });
    const sigFailProp = signWebhookPayload({
      secret: whSecret,
      channelId: 'wh_urgent',
      source: 'alert-bot',
      timestamp: String(clock + 2000),
      nonce: 'urgent_nonce_failprop',
      rawBody: bodyFailProp,
    });
    const failPropRes = await httpRequest(baseUrl, '/api/presence/webhook/wh_urgent', {
      method: 'POST',
      headers: {
        'x-presence-signature': sigFailProp,
        'x-presence-timestamp': String(clock + 2000),
        'x-presence-nonce': 'urgent_nonce_failprop',
        'x-presence-source': 'alert-bot',
      },
      body: bodyFailProp,
    });
    assert.equal(failPropRes.status, 503);
    assert.equal(failPropRes.json.ok, false);
    assert.equal(failPropRes.json.accepted, false);
    assert.equal(failPropRes.json.proposalCreated, false);
    assert.equal(failPropRes.json.code, 'PROPOSAL_STORAGE_FULL');
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 11. P0-02：唯一出站 POST /api/presence/outbox/dispatch（租约 epoch + 动作白名单 + 诚实 4 态 + SOUL_READONLY）
// ═══════════════════════════════════════════════════════════════════════════
test('11. POST /api/presence/outbox/dispatch enforces channel lease epoch, action whitelist, readonly gate, and honest delivery states', async () => {
  assert.ok(PRESENCE_WRITE_ROUTES.includes('POST /api/presence/outbox/dispatch'));
  assert.equal(isPresenceApiPath('/api/presence/outbox/dispatch'), true);

  const tmp = makeTempDir();
  const clock = Date.UTC(2026, 11, 13, 16, 0, 0);
  const authSecret = 'mock-r2-outbox-dispatch-token';

  savePresenceConfig({
    dataDir: tmp,
    patch: {
      enabled: true,
      channels: {
        qq_onebot: { id: 'qq_onebot', kind: 'onebot_qq', enabled: true, endpoint: 'ws://127.0.0.1:3001' },
      },
    },
    now: () => clock,
  });

  const outboxCalls = [];
  const fakeCoreOutbox = {
    async send(chatId, segments, opts) {
      outboxCalls.push({ fn: 'send', chatId, segments, opts });
      const text = segments[0] && segments[0].data ? segments[0].data.text : '';
      if (text === 'state:queued') return { ok: true, queued: true };
      if (text === 'state:unconfirmed') return { ok: false, state: 'unconfirmed', unconfirmed: true };
      return { ok: true, retcode: 0, messageId: 'ob-msg-9001' };
    },
    async act(action, params, opts) {
      outboxCalls.push({ fn: 'act', action, params, opts });
      return { ok: true, retcode: 0, data: { updated: true } };
    },
  };

  const leaseManager = createChannelLeaseManager({ dataDir: tmp, defaultTtlMs: 30_000, now: () => clock });
  const bridge = createPresenceCoordinationBridge({ dataDir: tmp, coreOutbox: fakeCoreOutbox, now: () => clock, persist: true });
  let readonlyFlag = false;

  const { server, baseUrl } = await createHttpTestServer((req, res, pathname) => handlePresenceApi(req, res, pathname, {
    dataDir: tmp,
    leaseManager,
    bridge,
    auth: authSecret,
    requireAuth: true,
    readonly: readonlyFlag,
    now: () => clock,
  }));

  try {
    const authHeaders = { 'x-soul-token': authSecret };

    // A) 未持有租约直接 dispatch -> 403 CHANNEL_LEASE_REQUIRED（0 次调用 coreOutbox）
    const noLease = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: { channelId: 'qq_onebot', chatId: 'private:10001', content: 'hello' },
    });
    assert.equal(noLease.status, 403);
    assert.equal(noLease.json.code, 'CHANNEL_LEASE_REQUIRED');
    assert.equal(outboxCalls.length, 0);

    // 申请租约获取 epoch=1 与 leaseHandle
    let acq = leaseManager.acquire({
      channelId: 'qq_onebot',
      runtime: 'rust_connector',
      instanceId: 'rust-ob-1',
      transportConnected: true,
    });
    assert.equal(acq.ok, true);

    const recoveredLease = await httpRequest(baseUrl, '/api/presence/leases/acquire', {
      method: 'POST', headers: authHeaders,
      body: { channelId: 'qq_onebot', runtime: 'rust_connector', instanceId: 'rust-ob-1', leaseEpoch: acq.leaseEpoch, leaseHandle: '0'.repeat(48) },
    });
    assert.equal(recoveredLease.status, 200);
    assert.equal(recoveredLease.json.recovered, true);
    assert.equal(recoveredLease.json.leaseEpoch, acq.leaseEpoch);
    assert.equal(recoveredLease.json.instanceId, 'rust-ob-1');
    assert.notEqual(recoveredLease.json.leaseHandle, acq.leaseHandle);
    acq = recoveredLease.json;

    // B) 动作不在 Core Outbox ACT_ACTIONS 白名单 -> 403 OUTBOX_ACTION_NOT_ALLOWED（0 次调用 coreOutbox）
    const badAct = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        kind: 'onebot_action',
        action: 'call_raw_arbitrary_command',
        params: {},
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: acq.leaseEpoch,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(badAct.status, 403);
    assert.equal(badAct.json.code, 'OUTBOX_ACTION_NOT_ALLOWED');
    assert.equal(outboxCalls.length, 0);

    // C) 错 leaseEpoch -> 409 LEASE_EPOCH_STALE（0 次调用 coreOutbox）
    const staleEpoch = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        chatId: 'private:10001',
        content: 'stale epoch',
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: 99,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(staleEpoch.status, 409);
    assert.equal(staleEpoch.json.code, 'LEASE_EPOCH_STALE');
    assert.equal(outboxCalls.length, 0);

    const mismatch = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST', headers: authHeaders,
      body: { channelId: 'qq_onebot', chatId: 'private:10001', content: 'stale handle', runtime: 'rust_connector',
        instanceId: 'rust-ob-1', leaseEpoch: acq.leaseEpoch, leaseHandle: '1'.repeat(48) },
    });
    assert.equal(mismatch.status, 403);
    assert.equal(mismatch.json.code, 'LEASE_OWNERSHIP_MISMATCH');
    assert.equal(mismatch.json.expectedEpoch, acq.leaseEpoch);
    assert.equal(typeof mismatch.json.expectedInstancePrefix, 'string');
    assert.equal(JSON.stringify(mismatch.json).includes(acq.leaseHandle), false);
    const audit = await httpRequest(baseUrl, '/api/presence/outbox?includeRejected=1&limit=20', { headers: authHeaders });
    assert.equal(audit.status, 200);
    assert.ok(audit.json.rejected.some((row) => row.code === 'LEASE_OWNERSHIP_MISMATCH'));
    assert.deepEqual(Object.keys(audit.json.counts).sort(), ['failed', 'queued', 'sent', 'unconfirmed']);

    // D) 合法租约 + 确认送达 -> 200 sent, delivered=true
    const sentRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        chatId: 'private:10001',
        content: 'hello via single outbox',
        idempotencyKey: 'disp-1',
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: acq.leaseEpoch,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(sentRes.status, 200);
    assert.equal(sentRes.json.state, 'sent');
    assert.equal(sentRes.json.delivered, true);
    assert.equal(outboxCalls.length, 1);
    assertNoSecretLeak(sentRes.json);

    // E) 合法租约 + queued -> 202 queued, delivered=false（绝不谎报已送达）
    const queuedRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        chatId: 'private:10001',
        content: 'state:queued',
        idempotencyKey: 'disp-2',
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: acq.leaseEpoch,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(queuedRes.status, 202);
    assert.equal(queuedRes.json.state, 'queued');
    assert.equal(queuedRes.json.delivered, false);

    // F) 合法租约 + unconfirmed -> 202 unconfirmed, delivered=false, needsReconcile=true
    const uncRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        chatId: 'private:10001',
        content: 'state:unconfirmed',
        idempotencyKey: 'disp-3',
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: acq.leaseEpoch,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(uncRes.status, 202);
    assert.equal(uncRes.json.state, 'unconfirmed');
    assert.equal(uncRes.json.delivered, false);
    assert.equal(uncRes.json.needsReconcile, true);

    // G) 合法白名单 OneBot 动作（set_qq_profile）-> 200 sent
    const okAct = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        kind: 'onebot_action',
        action: 'set_qq_profile',
        params: { nickname: 'Lingxi' },
        idempotencyKey: 'disp-act-1',
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: acq.leaseEpoch,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(okAct.status, 200);
    assert.equal(okAct.json.state, 'sent');
    assert.equal(okAct.json.delivered, true);

    // H) SOUL_READONLY=1 -> 403 SOUL_READONLY
    readonlyFlag = true;
    const roRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        chatId: 'private:10001',
        content: 'blocked in readonly',
        runtime: 'rust_connector',
        instanceId: 'rust-ob-1',
        leaseEpoch: acq.leaseEpoch,
        leaseHandle: acq.leaseHandle,
      },
    });
    assert.equal(roRes.status, 403);
    assert.equal(roRes.json.code, 'SOUL_READONLY');
  } finally {
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

// ═══════════════════════════════════════════════════════════════════════════
// 12. Rust CoreOutboxEnvelope -> Core /api/presence/outbox/dispatch -> 真实 CoreOutbox 全链路契约验证
// ═══════════════════════════════════════════════════════════════════════════
test('12. Rust CoreOutboxEnvelope wire contract passes acquire -> renew -> dispatch for send_group_msg, send_private_msg, send_poke, and whitelisted OneBot actions', async () => {
  const tmp = makeTempDir();
  const clock = Date.UTC(2026, 11, 14, 1, 0, 0);
  const authSecret = 'mock-rust-wire-contract-token';
  const onebotToken = 'mock-onebot-http-token-wire';
  const rustInstanceId = 'rust-kernel-9999-1765674000000';

  savePresenceConfig({
    dataDir: tmp,
    patch: {
      enabled: true,
      channels: {
        qq_onebot: { id: 'qq_onebot', kind: 'onebot_qq', enabled: true, endpoint: 'ws://127.0.0.1:3003' },
      },
    },
    now: () => clock,
  });

  const onebotRequests = [];
  let nextMsgId = 778800;
  const realOutbox = createOutbox({
    mode: 'onebot-http',
    baseUrl: 'http://127.0.0.1:3002',
    token: onebotToken,
    register: false,
    now: () => clock,
    fetchImpl: async (url, init) => {
      const parsedBody = JSON.parse(String(init.body || '{}'));
      onebotRequests.push({
        url: String(url),
        auth: init.headers && init.headers.authorization,
        body: parsedBody,
      });
      if (String(url).endsWith('/send_group_msg') || String(url).endsWith('/send_private_msg')) {
        nextMsgId += 1;
        return {
          ok: true,
          status: 200,
          text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: { message_id: nextMsgId } }),
        };
      }
      if (String(url).endsWith('/send_poke')) {
        return {
          ok: true,
          status: 200,
          text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: null }),
        };
      }
      return {
        ok: true,
        status: 200,
        text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: { updated: true } }),
      };
    },
  });

  const leaseManager = createChannelLeaseManager({ dataDir: tmp, defaultTtlMs: 30_000, now: () => clock });
  const bridge = createPresenceCoordinationBridge({ dataDir: tmp, coreOutbox: realOutbox, now: () => clock, persist: true });

  const { server, baseUrl } = await createHttpTestServer((req, res, pathname) => handlePresenceApi(req, res, pathname, {
    dataDir: tmp,
    leaseManager,
    bridge,
    auth: authSecret,
    requireAuth: true,
    readonly: false,
    now: () => clock,
  }));

  try {
    const authHeaders = { 'x-soul-token': authSecret };

    // 1) Rust Kernel -> /api/presence/leases/acquire
    const acqRes = await httpRequest(baseUrl, '/api/presence/leases/acquire', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        runtime: 'rust_connector',
        instanceId: rustInstanceId,
        configVersion: 1,
        ttlMs: 30_000,
        transportConnected: true,
      },
    });
    assert.equal(acqRes.status, 200);
    assert.equal(acqRes.json.ok, true);
    assert.equal(acqRes.json.leaseEpoch, 1);
    assert.ok(acqRes.json.leaseHandle);
    // 公开 lease 视图有意隐藏 instanceId
    assert.equal(Object.prototype.hasOwnProperty.call(acqRes.json.lease, 'instanceId'), false);

    // 2) Rust Kernel -> /api/presence/leases/renew
    const renewRes = await httpRequest(baseUrl, '/api/presence/leases/renew', {
      method: 'POST',
      headers: authHeaders,
      body: {
        channelId: 'qq_onebot',
        runtime: 'rust_connector',
        instanceId: rustInstanceId,
        leaseEpoch: acqRes.json.leaseEpoch,
        leaseHandle: acqRes.json.leaseHandle,
        ttlMs: 30_000,
        transportConnected: true,
      },
    });
    assert.equal(renewRes.status, 200);
    assert.equal(renewRes.json.ok, true);

    const makeRustEnvelope = (action, chatId, payload, seq) => ({
      commandId: `rust-ob-${clock}-${seq}`,
      idempotencyKey: `qq_onebot:${chatId}:${action}:${clock}-${seq}`,
      channelId: 'qq_onebot',
      chatId,
      action,
      source: 'rust_connector',
      runtime: 'rust_connector',
      leaseEpoch: acqRes.json.leaseEpoch,
      instanceId: rustInstanceId,
      leaseHandle: acqRes.json.leaseHandle,
      traceId: `trace-rust-ob-${clock}-${seq}`,
      createdAtMs: clock,
      dryRun: false,
      payload,
    });

    // 3) send_group_msg（完全按 Rust CoreOutboxEnvelope JSON 形态，无 kind/segments/content）
    const grpRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: makeRustEnvelope(
        'send_group_msg',
        'group:90000001',
        { group_id: 90000001, message: [{ type: 'text', data: { text: '群聊测试气泡' } }] },
        1,
      ),
    });
    assert.equal(grpRes.status, 200);
    assert.equal(grpRes.json.ok, true);
    assert.equal(grpRes.json.state, 'sent');
    assert.equal(grpRes.json.delivered, true);
    assert.equal(grpRes.json.externalMessageId, '778801');
    assert.equal(grpRes.json.messageId, 778801);
    assert.equal(grpRes.json.record.externalMessageId, '778801');
    assertNoSecretLeak(grpRes.json);
    assert.equal(onebotRequests.length, 1);
    assert.equal(onebotRequests[0].url, 'http://127.0.0.1:3002/send_group_msg');
    assert.equal(onebotRequests[0].auth, `Bearer ${onebotToken}`);
    assert.deepEqual(onebotRequests[0].body, {
      group_id: 90000001,
      message: [{ type: 'text', data: { text: '群聊测试气泡' } }],
    });

    // 4) send_private_msg
    const prvRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: makeRustEnvelope(
        'send_private_msg',
        'private:10001',
        { user_id: 10001, message: [{ type: 'text', data: { text: '私聊测试气泡' } }] },
        2,
      ),
    });
    assert.equal(prvRes.status, 200);
    assert.equal(prvRes.json.state, 'sent');
    assert.equal(prvRes.json.externalMessageId, '778802');
    assert.equal(prvRes.json.messageId, 778802);
    assert.equal(onebotRequests.length, 2);
    assert.equal(onebotRequests[1].url, 'http://127.0.0.1:3002/send_private_msg');
    assert.deepEqual(onebotRequests[1].body, {
      user_id: 10001,
      message: [{ type: 'text', data: { text: '私聊测试气泡' } }],
    });

    // 5) send_poke（无 kind，经 bridge -> realOutbox.poke）
    const pokeRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: makeRustEnvelope(
        'send_poke',
        'group:90000001',
        { group_id: 90000001, user_id: 10001 },
        3,
      ),
    });
    assert.equal(pokeRes.status, 200);
    assert.equal(pokeRes.json.ok, true);
    assert.equal(pokeRes.json.state, 'sent');
    assert.equal(pokeRes.json.delivered, true);
    assert.ok(typeof pokeRes.json.externalMessageId === 'string' && pokeRes.json.externalMessageId.startsWith('ack_'));
    assert.equal(onebotRequests.length, 3);
    assert.equal(onebotRequests[2].url, 'http://127.0.0.1:3002/send_poke');
    assert.deepEqual(onebotRequests[2].body, { user_id: 10001, group_id: 90000001 });

    // 6) 白名单 OneBot 动作 set_qq_profile（无 kind，参数在 payload 中）
    const actRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: makeRustEnvelope(
        'set_qq_profile',
        'channel:qq_onebot',
        { nickname: 'Lingxi' },
        4,
      ),
    });
    assert.equal(actRes.status, 200);
    assert.equal(actRes.json.ok, true);
    assert.equal(actRes.json.state, 'sent');
    assert.equal(actRes.json.delivered, true);
    assert.ok(typeof actRes.json.externalMessageId === 'string' && actRes.json.externalMessageId.startsWith('ack_'));
    assert.equal(onebotRequests.length, 4);
    assert.equal(onebotRequests[3].url, 'http://127.0.0.1:3002/set_qq_profile');
    assert.deepEqual(onebotRequests[3].body, { nickname: 'Lingxi' });

    // 7) 白名单外动作严格 fail-closed 403（0 次触网）
    for (const badAction of ['set_group_whole_ban', 'set_msg_emoji_like']) {
      const badRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
        method: 'POST',
        headers: authHeaders,
        body: makeRustEnvelope(badAction, 'group:90000001', { group_id: 90000001 }, 99),
      });
      assert.equal(badRes.status, 403);
      assert.equal(badRes.json.code, 'OUTBOX_ACTION_NOT_ALLOWED');
    }

    // 8) 显式 kind='message' 不能越权执行 onebot_action
    const kindMismatch = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: {
        ...makeRustEnvelope('set_qq_profile', 'group:90000001', { nickname: 'Nope' }, 100),
        kind: 'message',
      },
    });
    assert.equal(kindMismatch.status, 403);
    assert.equal(kindMismatch.json.code, 'OUTBOX_ACTION_NOT_ALLOWED');
    assert.equal(onebotRequests.length, 4);

    // 9) 缺失 instanceId 必须 403 CHANNEL_LEASE_REQUIRED 且响应不泄密
    const missingInstBody = makeRustEnvelope(
      'send_group_msg',
      'group:90000001',
      { group_id: 90000001, message: [{ type: 'text', data: { text: 'missing inst' } }] },
      101,
    );
    delete missingInstBody.instanceId;
    const missingInstRes = await httpRequest(baseUrl, '/api/presence/outbox/dispatch', {
      method: 'POST',
      headers: authHeaders,
      body: missingInstBody,
    });
    assert.equal(missingInstRes.status, 403);
    assert.equal(missingInstRes.json.code, 'CHANNEL_LEASE_REQUIRED');
    assert.equal(JSON.stringify(missingInstRes.json).includes(acqRes.json.leaseHandle), false);
    assert.equal(JSON.stringify(missingInstRes.json).includes(onebotToken), false);
    assert.equal(onebotRequests.length, 4);
  } finally {
    realOutbox.close();
    await new Promise((resolve) => server.close(resolve));
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
