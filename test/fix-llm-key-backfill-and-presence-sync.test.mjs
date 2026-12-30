import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { loadConfig } from '../src/config.mjs';
import {
  migrateLegacyAurabotConfig,
  syncPresenceConfigFromAurabot,
  loadPresenceConfig,
  savePresenceConfig,
  presenceConfigPathOf,
} from '../src/presence/config.mjs';

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

test('Bug 1: loadConfig backfills top-level llm.apiKey from active llm.providers[provider] when apiKeyRef is unresolved', () => {
  const tmp = makeTempDir('agentsoul-cfg-key-');
  const prevEnvKey = process.env.AGENT_SOUL_KEY;
  delete process.env.AGENT_SOUL_KEY;
  try {
    const cfgPath = path.join(tmp, 'config.json');
    const mockRelayKey = ['mock', 'relay', 'key', '12345'].join('-');
    fs.writeFileSync(cfgPath, JSON.stringify({
      dataDir: path.join(tmp, 'data'),
      llm: {
        provider: 'ssll',
        baseUrl: 'https://api2.ssll.asia/v1',
        model: 'deepseek-v4.1-flash',
        apiKey: '',
        apiKeyRef: 'dpapi:ssll_missing_slot_for_test',
        providers: {
          ssll: {
            baseUrl: 'https://api2.ssll.asia/v1',
            model: 'deepseek-v4.1-flash',
            apiKey: mockRelayKey,
          },
        },
      },
    }, null, 2), 'utf8');

    const cfg = loadConfig(cfgPath);
    assert.equal(cfg.llm.apiKey, mockRelayKey);
    assert.equal(cfg.llm.apiKeySource, 'config:llm.providers.ssll');
    assert.equal(cfg.llm.apiKeyRefError, undefined);
  } finally {
    if (prevEnvKey !== undefined) process.env.AGENT_SOUL_KEY = prevEnvKey;
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Bug 1: loadConfig preserves top-level resolved apiKeyRef precedence and unresolved error when provider has no key', () => {
  const tmp = makeTempDir('agentsoul-cfg-key-prec-');
  const prevEnvKey = process.env.AGENT_SOUL_KEY;
  const prevCustomEnv = process.env.TEST_AS_TOP_KEY;
  delete process.env.AGENT_SOUL_KEY;
  process.env.TEST_AS_TOP_KEY = ['top', 'env', 'secret'].join('-');
  try {
    // 1) 顶层 apiKeyRef 已解析成功时，不得被 providers[pid].apiKey 覆盖
    const cfgPath1 = path.join(tmp, 'config-env.json');
    fs.writeFileSync(cfgPath1, JSON.stringify({
      dataDir: path.join(tmp, 'data'),
      llm: {
        provider: 'ssll',
        apiKey: '',
        apiKeyRef: 'env:TEST_AS_TOP_KEY',
        providers: {
          ssll: { apiKey: ['provider', 'fallback', 'key'].join('-') },
        },
      },
    }), 'utf8');
    const cfg1 = loadConfig(cfgPath1);
    assert.equal(cfg1.llm.apiKey, process.env.TEST_AS_TOP_KEY);
    assert.equal(cfg1.llm.apiKeySource, 'env:TEST_AS_TOP_KEY');

    // 2) 顶层与 providers 均无可用密钥时，保留 unresolved 与错误诊断
    const cfgPath2 = path.join(tmp, 'config-missing.json');
    fs.writeFileSync(cfgPath2, JSON.stringify({
      dataDir: path.join(tmp, 'data'),
      llm: {
        provider: 'ssll',
        apiKey: '',
        apiKeyRef: 'dpapi:ssll_definitely_absent',
        providers: {
          ssll: { baseUrl: 'https://api2.ssll.asia/v1', apiKey: '' },
        },
      },
    }), 'utf8');
    const cfg2 = loadConfig(cfgPath2);
    assert.equal(cfg2.llm.apiKey, '');
    assert.equal(cfg2.llm.apiKeySource, 'unresolved');
    assert.ok(cfg2.llm.apiKeyRefError);
  } finally {
    if (prevEnvKey !== undefined) process.env.AGENT_SOUL_KEY = prevEnvKey;
    if (prevCustomEnv !== undefined) process.env.TEST_AS_TOP_KEY = prevCustomEnv;
    else delete process.env.TEST_AS_TOP_KEY;
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

test('Bug 2: syncPresenceConfigFromAurabot keeps presence/config.json in sync without leaking secrets or clobbering other channels', () => {
  const tmp = makeTempDir('agentsoul-presence-sync-');
  try {
    const aurabotDir = path.join(tmp, 'aurabot');
    fs.mkdirSync(aurabotDir, { recursive: true });
    const abCfgPath = path.join(aurabotDir, 'config.json');

    // 1) 首启默认关闭态迁移
    fs.writeFileSync(abCfgPath, JSON.stringify({
      enabled: false,
      dryRun: true,
      gateway: 'snowluma',
      ownerQQ: '10001',
      botQQ: '20002',
      snowluma: { httpUrl: 'http://127.0.0.1:3000', wsUrl: 'ws://127.0.0.1:3001' },
    }, null, 2), 'utf8');

    let clock = 1_760_000_000_000;
    const mig = migrateLegacyAurabotConfig({ dataDir: tmp, legacyConfigPath: abCfgPath, now: () => clock });
    assert.equal(mig.ok, true);
    assert.equal(mig.migrated, true);
    assert.equal(mig.config.enabled, false);
    assert.equal(mig.config.channels.qq_onebot.enabled, false);

    // 额外添加一个非 QQ 通道，验证同步绝不误删
    const addWh = savePresenceConfig({
      dataDir: tmp,
      patch: {
        channels: {
          wh_ci: { id: 'wh_ci', kind: 'webhook', enabled: true, label: 'CI Webhook', secretRef: 'env:TEST_WH_SECRET' },
        },
      },
      now: () => (clock += 1000),
    });
    assert.equal(addWh.ok, true);

    // 2) 用户在 AuraBot 面板打开总开关并保存含明文 token 的配置
    const mockSecret = ['plain', 'snowluma', 'tok', '999'].join('-');
    fs.writeFileSync(abCfgPath, JSON.stringify({
      enabled: true,
      dryRun: false,
      setupDone: true,
      gateway: 'snowluma',
      ownerName: '主人',
      ownerQQ: '846281146',
      botQQ: '2471574074',
      snowluma: {
        httpUrl: `http://127.0.0.1:3000?access_token=${mockSecret}`,
        wsUrl: 'ws://127.0.0.1:3001',
        httpToken: mockSecret,
      },
      groupPolicy: { enabled: true, allowGroups: ['661580035'], requireMention: true },
    }, null, 2), 'utf8');

    const sync1 = syncPresenceConfigFromAurabot({ dataDir: tmp, legacyConfigPath: abCfgPath, now: () => (clock += 1000) });
    assert.equal(sync1.ok, true);
    assert.equal(sync1.synced, true);
    assert.equal(sync1.changed, true);
    assert.equal(sync1.config.enabled, true);
    assert.equal(sync1.config.dryRun, false);
    assert.equal(sync1.config.channels.qq_onebot.enabled, true);
    assert.equal(sync1.config.channels.qq_onebot.endpoint, 'ws://127.0.0.1:3001');
    assert.equal(sync1.config.channels.wh_ci.enabled, true, '非 QQ 通道必须完整保留');
    assert.deepEqual(sync1.config.groupPolicy.allowGroups, ['661580035']);
    assert.ok(sync1.config.ownerIds.includes('846281146'));
    assert.deepEqual(sync1.config.botIds, ['2471574074']);

    // 零明文落盘校验
    const diskRaw = fs.readFileSync(presenceConfigPathOf(tmp), 'utf8');
    assert.equal(diskRaw.includes(mockSecret), false, 'presence/config.json 绝不得写入明文 token');

    // 3) 再次同步完全幂等，不空转 configVersion
    const verBefore = sync1.config.configVersion;
    const sync2 = syncPresenceConfigFromAurabot({ dataDir: tmp, legacyConfigPath: abCfgPath, now: () => (clock += 1000) });
    assert.equal(sync2.ok, true);
    assert.equal(sync2.synced, false);
    assert.equal(sync2.changed, false);
    assert.equal(sync2.reason, 'already_in_sync');
    assert.equal(loadPresenceConfig({ dataDir: tmp }).config.configVersion, verBefore);

    // 4) onlyIfNewer=true：若 presence/config.json 更新时间不旧于 aurabot/config.json（例如通过 PUT /api/presence/config 主动关闭），启动不覆盖
    const disabledByPresence = savePresenceConfig({
      dataDir: tmp,
      patch: { enabled: false },
      now: () => (clock += 1000),
    });
    assert.equal(disabledByPresence.ok, true);
    const nowSec = Date.now() / 1000;
    fs.utimesSync(abCfgPath, nowSec - 10, nowSec - 10);
    fs.utimesSync(presenceConfigPathOf(tmp), nowSec, nowSec);
    const syncSkip = syncPresenceConfigFromAurabot({
      dataDir: tmp,
      legacyConfigPath: abCfgPath,
      onlyIfNewer: true,
      now: () => (clock += 1000),
    });
    assert.equal(syncSkip.ok, true);
    assert.equal(syncSkip.synced, false);
    assert.equal(syncSkip.reason, 'presence_newer_or_equal');
    assert.equal(loadPresenceConfig({ dataDir: tmp }).config.enabled, false);

    // 若离线修改了 aurabot/config.json 使其 mtime 更新，则 onlyIfNewer=true 会自动同步
    fs.utimesSync(abCfgPath, nowSec + 10, nowSec + 10);
    const syncNewer = syncPresenceConfigFromAurabot({
      dataDir: tmp,
      legacyConfigPath: abCfgPath,
      onlyIfNewer: true,
      now: () => (clock += 1000),
    });
    assert.equal(syncNewer.ok, true);
    assert.equal(syncNewer.synced, true);
    assert.equal(syncNewer.config.enabled, true);

    // 5) 在 AuraBot 面板关闭总开关时，同步关闭 presence 总开关与 qq_onebot 通道
    fs.writeFileSync(abCfgPath, JSON.stringify({
      enabled: false,
      dryRun: false,
      gateway: 'snowluma',
      ownerQQ: '846281146',
      botQQ: '2471574074',
    }, null, 2), 'utf8');
    const syncOff = syncPresenceConfigFromAurabot({ dataDir: tmp, legacyConfigPath: abCfgPath, now: () => (clock += 1000) });
    assert.equal(syncOff.ok, true);
    assert.equal(syncOff.synced, true);
    assert.equal(syncOff.config.enabled, false);
    assert.equal(syncOff.config.channels.qq_onebot.enabled, false);
    assert.equal(syncOff.config.channels.wh_ci.enabled, true, '关闭 QQ 通道不应影响其他通道');
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
