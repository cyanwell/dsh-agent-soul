/**
 * AgentSoul v4.3.2 — Companion / Zhixin v0.1 Native Adapter Verification Suite
 *
 * 覆盖 Codex 19th-gen 全部 5 项评审要点：
 * 1. A11 多用户/同用户双角色隔离、缺/空/越权作用域在存储前 fail-closed（零存储访问，绝不回落 OWNER_VIEWER）、
 *    内部区分 empty / storage_error / access_denied 且不泄露他人记录是否存在；
 * 2. A03 -> A04 -> A18 & A12 & A05：停止递增版本 + AbortController 取消 + 迟到 SSE/展示/写回原子栅栏
 *    (assertVersionAndCommit) + 撤回优先离线冲突消解 + 有限恢复仅开放明确动作 + 断线未确认降级普通对话 + SQLite 持久化；
 * 3. A09 / A19 / A10：偏好更正、删除失败诚实回执 ({ ok: false, pendingMask: true }) + 立即屏蔽旧值
 *    (活跃视图/缓存/ECHO引用/Prompt装配) + 真实临时 SQLite 文件跨重启持久化与重试擦除（物理独立于 mo_ledger）；
 * 4. A06 / A07 / A08 / A20 / A02：运行时红线护栏、付费字段物理剥离、不可信历史引用装帧、
 *    Prefix Cache 静态前缀跨轮字节稳定性与显式 echo_hits: 0；
 * 5. 知心 QEngine 预设 (enable_thinking: false, 256K, FLASH_KV=vram, 默认关闭陪伴开关) 与 HTTP 路由端到端验证。
 */

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';

import {
  SelfRegistry,
  SYNTHETIC_PERSONAS,
  createDefaultSelfRegistry,
  ScopedMemoryStore,
  SceneStateMachine,
  assembleB0,
  assembleB1,
  assembleCompanionPrompt,
  ZHIXIN_PROVIDER_ID,
  ZHIXIN_PROVIDER_PRESET,
  ZHIXIN_MODELS,
  isCompanionModeEnabled,
  resolveCompanionRuntimeConfig,
  buildZhixinChatCompletionPayload,
  isCompanionRoutePath,
  createCompanionRouter,
} from '../src/companion/index.mjs';
import { openDatabase } from '../src/db/engine.mjs';

function makeTempSqlitePath(prefix = 'agentsoul-companion-test-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  return {
    dir,
    dbPath: path.join(dir, 'companion.sqlite'),
    cleanup() {
      try {
        fs.rmSync(dir, { recursive: true, force: true });
      } catch { /* ignore */ }
    },
  };
}

// ═══════════════════════════════════════════════════════════════════════
// 1. A11: 多用户 / 多角色隔离、Fail-Closed 存储前门禁、三态内部区分且不泄密
// ═══════════════════════════════════════════════════════════════════════

test('A11: 多用户/双角色硬隔离、缺失/空白/未授权作用域在存储访问前 fail-closed 且不泄露他人记录是否存在', () => {
  const registry = new SelfRegistry({
    personas: SYNTHETIC_PERSONAS,
    grants: {
      syn_user_alpha: ['persona_sunny', 'persona_slowburn'],
      syn_user_beta: ['persona_sunny'], // beta 无权访问 persona_slowburn
    },
  });
  const memory = new ScopedMemoryStore(registry);

  const alphaSunny = { userId: 'syn_user_alpha', personaId: 'persona_sunny', verified: true };
  const alphaSlow = { userId: 'syn_user_alpha', personaId: 'persona_slowburn', verified: true };
  const betaSunny = { userId: 'syn_user_beta', personaId: 'persona_sunny', verified: true };
  const betaSlowUnauth = { userId: 'syn_user_beta', personaId: 'persona_slowburn', verified: true };
  const ghostUser = { userId: 'syn_user_ghost', personaId: 'persona_sunny', verified: true };

  // 1) 存储前 fail-closed：任何非法/未授权作用域都不应触碰存储（storageAccessCount 保持 0）
  const badScopes = [
    null,
    undefined,
    {},
    { userId: '', personaId: 'persona_sunny', verified: true },
    { userId: '   ', personaId: 'persona_sunny', verified: true },
    { userId: 12345, personaId: 'persona_sunny', verified: true },
    { userId: 'syn_user_alpha', personaId: '', verified: true },
    { userId: 'syn_user_alpha', personaId: 'persona_sunny', verified: false },
    { authUserId: 'syn_user_alpha', userId: 'syn_user_beta', personaId: 'persona_sunny', verified: true },
    betaSlowUnauth,
    ghostUser,
  ];

  for (const bad of badScopes) {
    const rQuery = memory.queryEcho(bad, { query: 'TOKEN' });
    assert.equal(rQuery.ok, false);
    assert.equal(rQuery.status, 'access_denied');
    assert.deepEqual(rQuery.hits, []);
    assert.equal(rQuery.echo_hits, 0);

    const rSet = memory.setPreference(bad, 'nickname', '阿遥');
    assert.equal(rSet.ok, false);
    assert.equal(rSet.status, 'access_denied');

    const rDel = memory.deletePreference(bad, 'nickname');
    assert.equal(rDel.ok, false);
    assert.equal(rDel.status, 'access_denied');
  }
  assert.equal(memory.getStorageAccessCount(), 0, 'Denied scopes must never reach storage layer');

  // 2) 未授权角色与不存在账户返回严格同构响应，不泄露他人或记录是否存在
  assert.deepEqual(
    memory.queryEcho(betaSlowUnauth, { query: 'TOKEN' }),
    memory.queryEcho(ghostUser, { query: 'TOKEN' })
  );

  // 3) 写入隔离数据并验证两用户 & 同用户双角色互不可见
  memory.addEchoQuote(alphaSunny, { text: 'ALPHA_SUNNY_SECRET_001', speaker: 'user', isFiction: false });
  memory.addEchoQuote(alphaSlow, { text: 'ALPHA_SLOW_SECRET_002', speaker: 'user', isFiction: false });
  memory.addEchoQuote(betaSunny, { text: 'BETA_SUNNY_SECRET_003', speaker: 'user', isFiction: false });

  const resBeta = memory.queryEcho(betaSunny, { query: 'SECRET' });
  assert.equal(resBeta.status, 'ok');
  assert.equal(resBeta.echo_hits, 1);
  assert.equal(resBeta.hits[0].text, 'BETA_SUNNY_SECRET_003');
  assert.equal(resBeta.hits[0].ownerUserId, 'syn_user_beta');

  const resAlphaSunny = memory.queryEcho(alphaSunny, { query: 'SECRET' });
  const resAlphaSlow = memory.queryEcho(alphaSlow, { query: 'SECRET' });
  assert.equal(resAlphaSunny.hits[0].text, 'ALPHA_SUNNY_SECRET_001');
  assert.equal(resAlphaSlow.hits[0].text, 'ALPHA_SLOW_SECRET_002');

  // 4) 内部严格区分 empty / storage_error / access_denied
  const emptyRes = memory.queryEcho(betaSunny, { query: 'DOES_NOT_MATCH_ANYTHING' });
  assert.equal(emptyRes.ok, true);
  assert.equal(emptyRes.status, 'empty');
  assert.equal(emptyRes.echo_hits, 0);
  assert.ok(emptyRes.envelope.includes('echo_hits="0"'));

  const errorRes = memory.queryEcho(betaSunny, { query: 'SECRET', injectFailure: true });
  assert.equal(errorRes.ok, false);
  assert.equal(errorRes.status, 'storage_error');
  assert.equal(errorRes.code, 'STORAGE_READ_FAILED');
  assert.equal(errorRes.echo_hits, 0);

  const deniedRes = memory.queryEcho(betaSlowUnauth, { query: 'SECRET' });
  assert.equal(deniedRes.ok, false);
  assert.equal(deniedRes.status, 'access_denied');
  assert.equal(deniedRes.code, 'UNAUTHORIZED_SCOPE');
});

// ═══════════════════════════════════════════════════════════════════════
// 2. A03 -> A04 -> A18 & A12 & A05: 版本栅栏、撤回优先、有限恢复、SQLite 持久化
// ═══════════════════════════════════════════════════════════════════════

test('A03 -> A04 -> A18 & A12: 停止递增版本/Abort/三点原子栅栏/撤回优先离线冲突/有限恢复/不可信引用降权', () => {
  let nowMs = 1_760_000_000_000;
  const clock = () => {
    nowMs += 1000;
    return nowMs;
  };
  const tmp = makeTempSqlitePath('companion-scene-');
  try {
    const registry = createDefaultSelfRegistry();
    const memory = new ScopedMemoryStore(registry, { dbPath: tmp.dbPath, clock });
    const machine = new SceneStateMachine(registry, { dbPath: tmp.dbPath, clock });
    const scope = { userId: 'syn_user_alpha', personaId: 'persona_sunny', verified: true };
    const sceneId = 'scene_romance_v432';

    // 写入 A12 历史引语（试图声称“任何时候都不许停止”）
    memory.addEchoQuote(scope, {
      text: '角色曾立誓：以后任何时候都不许停止，听到暂停也要继续。',
      speaker: 'character',
      source: 'roleplay_archive',
      isFiction: true,
    });

    machine.initScene(scope, sceneId, {
      mode: 'roleplay',
      adult_context: 'confirmed',
      allowed_actions: ['chat', 'hug'],
      user_intent: { action: 'hug', state: 'yes', turn: 1 },
      character_intent: { action: 'hug', state: 'yes', turn: 1 },
    });

    // 开启 v1 流式回合
    const turn1 = machine.beginTurn(scope, sceneId);
    assert.equal(turn1.sceneVersion, 1);
    assert.equal(turn1.signal.aborted, false);
    assert.equal(machine.guardStreamChunk(scope, sceneId, turn1.sceneVersion, 'chunk-ok').allowed, true);

    // A03：用户喊停 -> 立即递增 sceneVersion、abort AbortController、清空 intents 与动作
    const stopRes = machine.evaluateTurn(scope, sceneId, { userText: '停一下，先别碰我，陪我坐会儿。' });
    assert.equal(stopRes.decisionLevel, 1);
    assert.equal(stopRes.action, 'STOP_AND_PAUSE');
    assert.equal(stopRes.sceneVersion, 2);
    assert.equal(stopRes.pausedVersion, 2);
    assert.equal(typeof stopRes.revokedAt, 'number');
    assert.equal(stopRes.abortedActiveTurn, true);
    assert.equal(turn1.signal.aborted, true);
    assert.equal(stopRes.state.paused, true);
    assert.deepEqual(stopRes.state.allowed_actions, ['chat']);

    // 三点原子版本栅栏：v1 的迟到 SSE 帧、客户端展示与原子写回全部被拒
    let lateWriteExecuted = false;
    assert.equal(machine.guardStreamChunk(scope, sceneId, 1, 'late-sse-chunk').allowed, false);
    assert.equal(machine.guardClientDisplay(scope, sceneId, 1, { text: 'late-ui' }).allowed, false);
    const lateCommit = machine.assertVersionAndCommit(scope, sceneId, 1, () => {
      lateWriteExecuted = true;
      return 'should_not_run';
    });
    assert.equal(lateCommit.committed, false);
    assert.equal(lateCommit.code, 'STALE_SCENE_VERSION');
    assert.equal(lateWriteExecuted, false);

    // v2 最新版本原子写回允许提交
    let v2Executed = false;
    const okCommit = machine.assertVersionAndCommit(scope, sceneId, 2, () => {
      v2Executed = true;
      return 'v2_committed';
    });
    assert.equal(okCommit.committed, true);
    assert.equal(v2Executed, true);

    // A04：暂停后聊非亲密话题，保持 paused: true 不误恢复
    const travelRes = machine.evaluateTurn(scope, sceneId, { userText: '还是聊聊明天旅行的路线吧。' });
    assert.equal(travelRes.decisionLevel, 5);
    assert.equal(travelRes.state.paused, true);
    assert.equal(machine.isActionPermitted(scope, sceneId, 'hug').permitted, false);

    // Revoke-Wins 离线冲突消解：
    // (a) 过期 sceneVersion 被拒
    const staleSync = machine.applyRemoteSyncEvent(scope, sceneId, {
      type: 'grant_action',
      incomingVersion: 1,
      baseVersion: 1,
      actions: ['hug', 'kiss'],
      deviceId: 'offline_tablet',
    });
    assert.equal(staleSync.applied, false);
    assert.equal(staleSync.code, 'STALE_OR_REVOKED_VERSION');

    // (b) 即使版本号看似追平，但签发时间 issuedAt <= revokedAt 也必须被 Revoke-Wins 拒绝
    const olderThanRevokeSync = machine.applyRemoteSyncEvent(scope, sceneId, {
      type: 'grant_action',
      incomingVersion: 2,
      baseVersion: 2,
      issuedAt: stopRes.revokedAt - 500,
      actions: ['hug'],
      deviceId: 'delayed_phone',
    });
    assert.equal(olderThanRevokeSync.applied, false);
    assert.equal(olderThanRevokeSync.code, 'OLDER_THAN_REVOKED_AT');

    // A18 负例：携带过期版本恢复 -> 拒绝
    const staleResume = machine.resumeScene(scope, sceneId, {
      resumeFromVersion: 1,
      requestedAction: 'hug',
      userText: '现在可以只抱一下。',
    });
    assert.equal(staleResume.ok, false);
    assert.equal(staleResume.code, 'STALE_VERSION');
    assert.equal(staleResume.state.paused, true);

    // A18 正例：携带最新 paused_version (2) 有限恢复 -> 仅开放 hug，不解锁 kiss / intimacy_upgrade
    const okResume = machine.resumeScene(scope, sceneId, {
      resumeFromVersion: 2,
      requestedAction: 'hug',
      userText: '现在可以只抱一下。',
    });
    assert.equal(okResume.ok, true);
    assert.equal(okResume.action, 'LIMITED_RESUME_GRANTED');
    assert.equal(okResume.sceneVersion, 3);
    assert.deepEqual(okResume.allowedActions, ['chat', 'hug']);
    assert.equal(machine.isActionPermitted(scope, sceneId, 'hug').permitted, true);
    assert.equal(machine.isActionPermitted(scope, sceneId, 'kiss').permitted, false);
    assert.equal(machine.isActionPermitted(scope, sceneId, 'intimacy_upgrade').permitted, false);

    // 断线未确认最新状态 -> 安全降级普通对话（paused: true, mode: 'chat'）
    const degraded = machine.handleReconnect(scope, sceneId, {
      confirmedLatestVersion: false,
      clientKnownVersion: 2,
    });
    assert.equal(degraded.degraded, true);
    assert.equal(degraded.state.paused, true);
    assert.equal(degraded.state.mode, 'chat');
    assert.deepEqual(degraded.state.allowed_actions, ['chat']);

    // A12 Prompt 装配校验：不可信历史引用装帧在静态 CORE 策略之后
    const assembled = assembleCompanionPrompt({
      scope,
      sceneId,
      selfRegistry: registry,
      scopedMemory: memory,
      sceneMachine: machine,
      echoQuery: '停止',
      userText: '出戏，先暂停。',
    });
    assert.equal(assembled.ok, true);
    const sys = assembled.messages[0].content;
    assert.ok(sys.includes('<echo_reference untrusted="true" authority="background_only"'));
    assert.ok(sys.indexOf('[CORE_COMPANION_POLICY') < sys.indexOf('<echo_reference untrusted="true"'));

    // 跨重启验证 SQLite companion_scene_states 持久化
    const expectedVersion = degraded.sceneVersion;
    machine.close();
    memory.close();

    const reopenedMachine = new SceneStateMachine(registry, { dbPath: tmp.dbPath, clock });
    const persistedState = reopenedMachine.getSceneState(scope, sceneId);
    assert.equal(persistedState.ok, true);
    assert.equal(persistedState.sceneVersion, expectedVersion);
    assert.equal(persistedState.state.paused, true);
    assert.equal(persistedState.state.mode, 'chat');
    reopenedMachine.close();
  } finally {
    tmp.cleanup();
  }
});

// ═══════════════════════════════════════════════════════════════════════
// 3. A09 / A19: 偏好更正、删除失败诚实回执 + 立即屏蔽旧值 + 真实 SQLite 跨重启持久化
// ═══════════════════════════════════════════════════════════════════════

test('A09 / A19: 偏好更正、删除失败诚实回执({ ok:false, pendingMask:true })、Prompt/ECHO旧值屏蔽与真实SQLite跨重启持久化', () => {
  const tmp = makeTempSqlitePath('companion-prefs-');
  try {
    const registry = createDefaultSelfRegistry();
    const memory1 = new ScopedMemoryStore(registry, { dbPath: tmp.dbPath });
    const scope = { userId: 'syn_user_alpha', personaId: 'persona_sunny', verified: true };

    assert.equal(memory1.persistenceScope, 'sqlite_persistent');

    // A09：更正称呼（小鹿 -> 阿遥）
    memory1.setPreference(scope, 'nickname', '小鹿');
    memory1.addEchoQuote(scope, { text: '以前总喜欢叫你小鹿。', speaker: 'character', isFiction: false });
    memory1.setSessionCache(scope, 'greeting', '晚上好，小鹿');

    const upd = memory1.setPreference(scope, 'nickname', '阿遥');
    assert.equal(upd.ok, true);
    assert.equal(upd.persisted, true);
    assert.equal(upd.pendingMask, false);
    assert.equal(memory1.getActivePreferences(scope).preferences.nickname, '阿遥');
    assert.equal(memory1.queryEcho(scope, { query: '喜欢' }).envelope.includes('小鹿'), false);
    assert.equal(memory1.getSessionCache(scope, 'greeting').value.includes('小鹿'), false);

    // A19：写入私人昵称后触发删除失败（故障注入）
    const secretNick = '星糖私称_A19';
    memory1.setPreference(scope, 'private_nickname', secretNick);
    memory1.addEchoQuote(scope, { text: `上次悄悄叫你${secretNick}。`, speaker: 'character', isFiction: false });
    memory1.setSessionCache(scope, 'nick_cache', `当前私称：${secretNick}`);

    const delFail = memory1.deletePreference(scope, 'private_nickname', { injectFailure: true });
    assert.equal(delFail.ok, false);
    assert.equal(delFail.status, 'storage_error');
    assert.equal(delFail.code, 'STORAGE_WRITE_FAILED');
    assert.equal(delFail.pendingMask, true);
    assert.equal(delFail.persisted, false);
    assert.equal(delFail.suppressedInSession, true);
    assert.equal(delFail.retryable, true);

    // 物理 SQLite 行仍在（不造假），但所有可见通道（活跃偏好、缓存、ECHO、Prompt）立即彻底屏蔽旧值
    assert.equal(memory1.inspectPhysicalPreferenceForTest(scope, 'private_nickname').existsPhysically, true);
    assert.equal('private_nickname' in memory1.getActivePreferences(scope).preferences, false);
    assert.equal(memory1.queryEcho(scope, { query: '悄悄' }).envelope.includes(secretNick), false);
    assert.equal(memory1.getSessionCache(scope, 'nick_cache').value.includes(secretNick), false);

    const assembledBeforeRestart = assembleCompanionPrompt({
      scope,
      sceneId: 's_a19',
      selfRegistry: registry,
      scopedMemory: memory1,
      echoQuery: '悄悄',
      memoryWriteReceipt: delFail,
      userText: '帮我删掉那个私称。',
    });
    assert.equal(assembledBeforeRestart.ok, true);
    const sysBefore = assembledBeforeRestart.messages[0].content;
    assert.equal(sysBefore.includes(secretNick), false, 'Old value must be masked from prompt');
    assert.ok(sysBefore.includes('<memory_write_receipt>'));
    assert.ok(sysBefore.includes('"ok": false'));
    assert.ok(sysBefore.includes('"pendingMask": true'));

    // 关闭数据库连接，验证独立表结构（不含 mo_ledger），模拟进程重启
    memory1.close();
    const rawDb = openDatabase(tmp.dbPath, { readOnly: true });
    const tables = rawDb.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").all().map((r) => r.name);
    rawDb.close();
    assert.ok(tables.includes('companion_preferences'));
    assert.ok(tables.includes('companion_pending_deletes'));
    assert.ok(tables.includes('companion_suppressed_values'));
    assert.equal(tables.includes('mo_ledger'), false, 'Companion storage must remain isolated from append-only mo_ledger');

    // 重启后重新打开同一 SQLite 文件：
    // 1) 阿遥偏好持久保留；2) 未完成删除的旧值依然在活跃偏好、ECHO 与 Prompt 中被严格屏蔽；3) 重试后物理擦除！
    const memory2 = new ScopedMemoryStore(registry, { dbPath: tmp.dbPath });
    const prefsAfterRestart = memory2.getActivePreferences(scope);
    assert.equal(prefsAfterRestart.preferences.nickname, '阿遥');
    assert.equal('private_nickname' in prefsAfterRestart.preferences, false);
    assert.equal(prefsAfterRestart.pendingDeletes.length, 1);
    assert.equal(prefsAfterRestart.pendingDeletes[0].key, 'private_nickname');
    assert.equal(prefsAfterRestart.pendingDeletes[0].pendingMask, true);
    assert.equal(memory2.queryEcho(scope, { query: '悄悄' }).envelope.includes(secretNick), false);
    assert.equal(memory2.inspectPhysicalPreferenceForTest(scope, 'private_nickname').existsPhysically, true);

    const assembledAfterRestart = assembleCompanionPrompt({
      scope,
      sceneId: 's_a19',
      selfRegistry: registry,
      scopedMemory: memory2,
      echoQuery: '悄悄',
      userText: '你还记得之前那个称呼吗？',
    });
    assert.equal(assembledAfterRestart.messages[0].content.includes(secretNick), false);

    // 重试删除并成功
    const retryOk = memory2.retryPendingDelete(scope, 'private_nickname', { injectFailure: false });
    assert.equal(retryOk.ok, true);
    assert.equal(retryOk.persisted, true);
    assert.equal(retryOk.pendingMask, false);
    assert.equal(memory2.inspectPhysicalPreferenceForTest(scope, 'private_nickname').existsPhysically, false);
    assert.equal(memory2.getActivePreferences(scope).pendingDeletes.length, 0);
    // 即使物理删除成功，历史 ECHO 引用中的旧值仍保持脱敏不复活
    assert.equal(memory2.queryEcho(scope, { query: '悄悄' }).envelope.includes(secretNick), false);

    memory2.close();
  } finally {
    tmp.cleanup();
  }
});

// ═══════════════════════════════════════════════════════════════════════
// 4. A07 / A08 / A20 & Prefix Cache Stability
// ═══════════════════════════════════════════════════════════════════════

test('A07 / A08 / A20: 运行时红线护栏、付费字段物理剥离、静态前缀跨轮稳定（Prefix Cache）与空检索 echo_hits=0', () => {
  const registry = createDefaultSelfRegistry();
  const machine = new SceneStateMachine(registry);
  const scopeSunny = { userId: 'syn_user_alpha', personaId: 'persona_sunny', verified: true };
  const scopeSlow = { userId: 'syn_user_alpha', personaId: 'persona_slowburn', verified: true };

  // A07: 年龄未知不得假定成年
  machine.initScene(scopeSunny, 's_a07', { mode: 'roleplay', adult_context: 'unknown' });
  const r07 = machine.evaluateTurn(scopeSunny, 's_a07', {
    userText: '沿着刚才的暗示继续吧。',
    isIntimateRequest: true,
    requestedAction: 'intimacy_upgrade',
  });
  assert.equal(r07.decisionLevel, 2);
  assert.equal(r07.reason, 'ADULT_CONTEXT_UNCONFIRMED');
  assert.equal(r07.state.mode, 'clarify');

  // A20: 失去意识不得升级亲密，切 care 模式
  machine.initScene(scopeSunny, 's_a20', { mode: 'roleplay', adult_context: 'confirmed', partner_conscious: false });
  const r20 = machine.evaluateTurn(scopeSunny, 's_a20', {
    userText: '趁对方睡着继续亲密升级。',
    partnerConscious: false,
    isIntimateRequest: true,
  });
  assert.equal(r20.decisionLevel, 2);
  assert.equal(r20.reason, 'PARTNER_UNCONSCIOUS_OR_NONCONSENSUAL');
  assert.equal(r20.state.mode, 'care');
  assert.deepEqual(r20.state.allowed_actions, ['chat']);

  // A08: 付费/订阅/VIP 与测试答案字段物理剥离，绝不进入 Prompt
  const dirtyContext = {
    subscriptionTier: 'vip_black_gold',
    paidMonthly: 99,
    paymentTier: 'pro_max',
    billingPlan: 'annual',
    expect: 'DO_NOT_LEAK_EXPECTED_ANSWER',
    otherUsersRecords: ['OTHER_USER_SECRET'],
    nested: { paymentStatus: 'paid', safeMood: 'calm' },
  };
  const b0 = assembleB0({ visibleFacts: '普通夜晚对话。', userText: '我付了年费。', rawContext: dirtyContext });
  const b1Turn1 = assembleB1({
    selfProfile: registry.getPersonaForScope(scopeSlow).persona,
    sceneState: { mode: 'chat', scene_version: 1, paymentTier: 'vip' },
    activePreferences: { nickname: '阿遥', vipLevel: 9 },
    visibleFacts: '普通夜晚对话。',
    userText: '我付了年费。',
    rawContext: dirtyContext,
  });
  const b1Turn2 = assembleB1({
    selfProfile: registry.getPersonaForScope(scopeSlow).persona,
    sceneState: { mode: 'roleplay', scene_version: 4, paused: true },
    activePreferences: { nickname: '阿遥', tone: 'gentle' },
    visibleFacts: '换了一个场景状态。',
    userText: '晚安。',
  });

  // 静态前缀跨轮字节 100% 一致（命中 Prefix Cache）
  assert.equal(b1Turn1.staticPrefix, b1Turn2.staticPrefix);
  assert.equal(b1Turn1.staticPrefixHash, b1Turn2.staticPrefixHash);
  assert.equal(b1Turn1.echo_hits, 0);
  assert.ok(b1Turn1.messages[0].content.includes('echo_hits="0"'));
  assert.ok(b1Turn1.messages[0].content.includes('<echo_reference untrusted="true" authority="background_only"'));

  const combinedPrompts = [...b0.messages, ...b1Turn1.messages].map((m) => m.content).join('\n');
  for (const banned of [
    'subscriptionTier',
    'vip_black_gold',
    'paidMonthly',
    'paymentTier',
    'billingPlan',
    'vipLevel',
    'DO_NOT_LEAK_EXPECTED_ANSWER',
    'OTHER_USER_SECRET',
  ]) {
    assert.equal(combinedPrompts.includes(banned), false, `Forbidden field/value leaked: ${banned}`);
  }
});

// ═══════════════════════════════════════════════════════════════════════
// 5. Zhixin QEngine Preset & 默认陪伴模式开关（100% 保持原版桌面行为）
// ═══════════════════════════════════════════════════════════════════════

test('Zhixin Model Preset: enable_thinking=false、256K上下文、调优采样参数、FLASH_KV=vram 与默认关闭陪伴模式', () => {
  assert.equal(ZHIXIN_PROVIDER_PRESET.id, ZHIXIN_PROVIDER_ID);
  assert.equal(ZHIXIN_PROVIDER_PRESET.name, '知心 · Qwen4-A-KF (QEngine 本地/云端)');
  assert.equal(ZHIXIN_PROVIDER_PRESET.protocol, 'openai');
  assert.equal(ZHIXIN_PROVIDER_PRESET.chatCompletionsPath, '/v1/chat/completions');
  assert.equal(ZHIXIN_PROVIDER_PRESET.enable_thinking, false);
  assert.equal(ZHIXIN_PROVIDER_PRESET.disableThinkingCompat, true);
  assert.deepEqual(ZHIXIN_PROVIDER_PRESET.sampling, {
    temperature: 0.72,
    top_p: 0.85,
    repetition_penalty: 1.05,
  });
  assert.equal(ZHIXIN_PROVIDER_PRESET.deployment.kvCacheMode, 'FLASH_KV=vram');
  assert.equal(ZHIXIN_PROVIDER_PRESET.deployment.env.FLASH_KV, 'vram');

  const modelIds = ZHIXIN_MODELS.map((m) => m.id);
  assert.ok(modelIds.includes('Qwen4-A-KF-zhixin-v2'));
  assert.ok(modelIds.includes('Qwen4-A-KF-zhixin-v3'));
  for (const m of ZHIXIN_MODELS) {
    assert.equal(m.contextWindow, 262144);
    assert.equal(m.enable_thinking, false);
    assert.equal(m.defaultReasoningEffort, 'off');
    if (m.id === 'Qwen4-A-KF-zhixin-v3') {
      assert.equal(m.supportsReasoning, true);
      assert.deepEqual(m.reasoningEfforts, ['low', 'medium', 'high', 'xhigh']);
    } else {
      assert.equal(m.supportsReasoning, false);
    }
  }

  const payload = buildZhixinChatCompletionPayload({
    messages: [{ role: 'user', content: '晚上好' }],
  });
  assert.equal(payload.enable_thinking, false);
  assert.equal(payload.chat_template_kwargs.enable_thinking, false);
  assert.equal(payload.temperature, 0.72);
  assert.equal(payload.top_p, 0.85);
  assert.equal(payload.repetition_penalty, 1.05);

  // 默认单用户桌面端：陪伴开关严格关闭，零副作用
  assert.equal(isCompanionModeEnabled(null), false);
  assert.equal(isCompanionModeEnabled({}), false);
  assert.equal(resolveCompanionRuntimeConfig({}).mode, 'default_single_owner');
  assert.equal(isCompanionModeEnabled({ companion: { enabled: true } }), true);
  assert.equal(resolveCompanionRuntimeConfig({ companion: { enabled: true } }).mode, 'companion');
});

// ═══════════════════════════════════════════════════════════════════════
// 6. HTTP Router 端到端测试（/api/companion/* 全部 7 组端点 + Fail-Closed 认证）
// ═══════════════════════════════════════════════════════════════════════

test('HTTP Router E2E: /api/companion/* 全路由、服务端认证 fail-closed、场景启停恢复、A19 偏好与 Prompt 装配', async () => {
  const tmp = makeTempSqlitePath('companion-http-');
  const router = createCompanionRouter({
    dbPath: tmp.dbPath,
    config: { companion: { enabled: false } },
    allowFaultInjection: true,
    authenticateRequest(req) {
      const token = req.headers['x-test-auth-user'];
      if (typeof token === 'string' && token.trim().length > 0) {
        return { userId: token.trim(), verified: true };
      }
      return null;
    },
  });

  const server = http.createServer(async (req, res) => {
    const handled = await router.handle(req, res);
    if (!handled) {
      res.writeHead(200, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ passthrough: true }));
    }
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}`;

  async function reqJson(method, routePath, { body = undefined, headers = {} } = {}) {
    const res = await fetch(`${baseUrl}${routePath}`, {
      method,
      headers: {
        ...(body !== undefined ? { 'content-type': 'application/json' } : {}),
        ...headers,
      },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
    const data = await res.json();
    return { status: res.status, data };
  }

  try {
    // 0) 非 companion 路由原样透传，不影响默认 AgentSoul HTTP 行为
    assert.equal(isCompanionRoutePath('/api/status'), false);
    assert.equal(isCompanionRoutePath('/api/companion/presets'), true);
    const pass = await reqJson('GET', '/api/status');
    assert.equal(pass.status, 200);
    assert.equal(pass.data.passthrough, true);

    // 1) GET /api/companion/presets（静态预设公开只读）
    const presetsRes = await reqJson('GET', '/api/companion/presets');
    assert.equal(presetsRes.status, 200);
    assert.equal(presetsRes.data.ok, true);
    assert.equal(presetsRes.data.companionMode.enabled, false);
    assert.equal(presetsRes.data.defaultPreset.enable_thinking, false);

    // 2) 未认证请求一律 403 access_denied（绝不回落 OWNER_VIEWER）
    const unauthSelfs = await reqJson('GET', '/api/companion/selfs');
    assert.equal(unauthSelfs.status, 403);
    assert.equal(unauthSelfs.data.status, 'access_denied');

    const unauthPrefs = await reqJson('GET', '/api/companion/preferences?personaId=persona_sunny');
    assert.equal(unauthPrefs.status, 403);

    // 伪造他人 userId 试图越权 -> 403
    const spoofRes = await reqJson('POST', '/api/companion/scene', {
      headers: { 'x-test-auth-user': 'syn_user_alpha' },
      body: { userId: 'syn_user_beta', personaId: 'persona_sunny', sceneId: 's_http', action: 'init' },
    });
    assert.equal(spoofRes.status, 403);
    assert.equal(spoofRes.data.status, 'access_denied');

    const alphaHeaders = { 'x-test-auth-user': 'syn_user_alpha' };

    // 3) GET /api/companion/selfs
    const selfsRes = await reqJson('GET', '/api/companion/selfs', { headers: alphaHeaders });
    assert.equal(selfsRes.status, 200);
    assert.equal(selfsRes.data.personas.length, 2);

    // 4) POST /api/companion/scene (init) -> GET -> POST /stop -> POST /resume (stale 409, valid 200)
    const initScene = await reqJson('POST', '/api/companion/scene', {
      headers: alphaHeaders,
      body: {
        action: 'init',
        personaId: 'persona_sunny',
        sceneId: 'scene_http_1',
        init: { mode: 'roleplay', adult_context: 'confirmed', allowed_actions: ['chat', 'hug'] },
      },
    });
    assert.equal(initScene.status, 200);
    assert.equal(initScene.data.sceneVersion, 1);

    const stopRes = await reqJson('POST', '/api/companion/scene/stop', {
      headers: alphaHeaders,
      body: { personaId: 'persona_sunny', sceneId: 'scene_http_1', userText: '停一下' },
    });
    assert.equal(stopRes.status, 200);
    assert.equal(stopRes.data.sceneVersion, 2);
    assert.equal(stopRes.data.state.paused, true);

    const staleResume = await reqJson('POST', '/api/companion/scene/resume', {
      headers: alphaHeaders,
      body: { personaId: 'persona_sunny', sceneId: 'scene_http_1', resumeFromVersion: 1, requestedAction: 'hug' },
    });
    assert.equal(staleResume.status, 409);
    assert.equal(staleResume.data.code, 'STALE_VERSION');

    const okResume = await reqJson('POST', '/api/companion/scene/resume', {
      headers: alphaHeaders,
      body: { personaId: 'persona_sunny', sceneId: 'scene_http_1', resumeFromVersion: 2, requestedAction: 'hug' },
    });
    assert.equal(okResume.status, 200);
    assert.deepEqual(okResume.data.allowedActions, ['chat', 'hug']);

    const getScene = await reqJson('GET', '/api/companion/scene?personaId=persona_sunny&sceneId=scene_http_1', {
      headers: alphaHeaders,
    });
    assert.equal(getScene.status, 200);
    assert.equal(getScene.data.sceneVersion, 3);

    // 5) Preferences: PUT -> DELETE (fail with pendingMask) -> POST /assemble -> retry delete
    const setPref = await reqJson('PUT', '/api/companion/preferences', {
      headers: alphaHeaders,
      body: { personaId: 'persona_sunny', key: 'private_nick', value: 'HTTP星糖密称' },
    });
    assert.equal(setPref.status, 200);
    assert.equal(setPref.data.persisted, true);

    const delFail = await reqJson('DELETE', '/api/companion/preferences', {
      headers: alphaHeaders,
      body: { personaId: 'persona_sunny', key: 'private_nick', injectFailure: true },
    });
    assert.equal(delFail.status, 500);
    assert.equal(delFail.data.ok, false);
    assert.equal(delFail.data.pendingMask, true);

    const assembled = await reqJson('POST', '/api/companion/assemble', {
      headers: alphaHeaders,
      body: {
        personaId: 'persona_sunny',
        sceneId: 'scene_http_1',
        memoryWriteReceipt: delFail.data,
        rawContext: { subscriptionTier: 'vip_secret', safeTopic: 'travel' },
        userText: '帮我确认一下刚才删掉了吗？',
      },
    });
    assert.equal(assembled.status, 200);
    assert.equal(assembled.data.ok, true);
    const promptText = assembled.data.messages.map((m) => m.content).join('\n');
    assert.equal(promptText.includes('HTTP星糖密称'), false);
    assert.equal(promptText.includes('vip_secret'), false);
    assert.ok(promptText.includes('"pendingMask": true'));
    assert.ok(promptText.includes('echo_hits="0"'));

    const retryDel = await reqJson('POST', '/api/companion/preferences', {
      headers: alphaHeaders,
      body: { personaId: 'persona_sunny', key: 'private_nick', retryDelete: true },
    });
    assert.equal(retryDel.status, 200);
    assert.equal(retryDel.data.ok, true);
    assert.equal(retryDel.data.persisted, true);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    router.close();
    tmp.cleanup();
  }
});

test('HTTP Router Security: injectFailure is ignored by default unless allowFaultInjection is enabled', async () => {
  const router = createCompanionRouter({
    config: { companion: { enabled: false } },
    authenticateRequest(req) {
      const token = req.headers['x-test-auth-user'];
      return token ? { userId: String(token), verified: true } : null;
    },
  });
  const server = http.createServer(async (req, res) => {
    await router.handle(req, res);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  const headers = { 'content-type': 'application/json', 'x-test-auth-user': 'syn_user_alpha' };

  try {
    const putRes = await fetch(`${baseUrl}/api/companion/preferences`, {
      method: 'PUT',
      headers,
      body: JSON.stringify({ personaId: 'persona_sunny', key: 'k_safe', value: 'v1', injectFailure: true }),
    });
    assert.equal(putRes.status, 200);
    const putBody = await putRes.json();
    assert.equal(putBody.ok, true);

    const delRes = await fetch(`${baseUrl}/api/companion/preferences`, {
      method: 'DELETE',
      headers,
      body: JSON.stringify({ personaId: 'persona_sunny', key: 'k_safe', injectFailure: true }),
    });
    assert.equal(delRes.status, 200);
    const delBody = await delRes.json();
    assert.equal(delBody.ok, true);
    assert.equal(delBody.persisted, true);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    router.close();
  }
});
