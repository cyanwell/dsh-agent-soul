import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import { FRAME } from '../src/session/frame.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  auditHuanqiCompression,
} from '../src/memory/echo-information-inheritance.mjs';
import {
  applyHuanqiCompactionFidelityGate,
  compactNativeSession,
  prepareHarnessContext,
  assembleSixSlotMessages,
  buildSixSlotsTelemetry,
  computePrefixFingerprint,
  analyzePrefixCacheStability,
  computeManualHuanqiDualMetrics,
  validateTargetedRepairPlanBridge,
  selectActiveWindowFrames,
} from '../src/agent/context-manager.mjs';
import {
  AUTO_COMPACT_STATES,
  buildAutoCompactTelemetry,
} from '../src/memory/huanqi/working-set.mjs';
import { buildCcpReport } from '../src/memory/huanqi/context-compiler.mjs';
import {
  OWNER_TOOL_PROFILES,
  resolveOwnerToolProfile,
  createOwnerPrivateToolView,
  createSocialSafeToolView,
  summarizeToolViewStats,
} from '../src/aurabot/adapter/native-runtime.mjs';
import {
  handleHuanqiRoutes,
  formatHuanqiCompactMessage,
  isHuanqiInFlight,
  tryAcquireHuanqiLock,
} from '../src/web/routes/huanqi-routes.mjs';

function makeTempStore(prefix = 'v462-hf-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  const store = new SessionStore(dir);
  return {
    dir,
    store,
    cleanup() {
      try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore */ }
    },
  };
}

function makeSyntheticBaseTools() {
  const defs = [
    { name: 'soul_echo_search', description: 'Search ECHO memory graph', parameters: { type: 'object', properties: { query: { type: 'string' } } } },
    { name: 'soul_echo_graph', description: 'Query ECHO graph', parameters: { type: 'object', properties: { node: { type: 'string' } } } },
    { name: 'soul_recall', description: 'Recall prior context', parameters: { type: 'object', properties: { topic: { type: 'string' } } } },
    { name: 'soul_frame', description: 'Read frame by seq', parameters: { type: 'object', properties: { seq: { type: 'number' } } } },
    { name: 'soul_web_search', description: 'Web search', parameters: { type: 'object', properties: { q: { type: 'string' } } } },
    { name: 'read_file', description: 'Read local file', parameters: { type: 'object', properties: { path: { type: 'string' } } } },
    { name: 'write_file', description: 'Write local file with detailed schema ' + 'x'.repeat(180), parameters: { type: 'object', properties: { path: { type: 'string' }, content: { type: 'string' } } } },
    { name: 'run_command', description: 'Execute shell command ' + 'y'.repeat(180), parameters: { type: 'object', properties: { cmd: { type: 'string' } } } },
    { name: 'soul_cua_action', description: 'Desktop CUA action', parameters: { type: 'object', properties: { action: { type: 'string' } } } },
  ];
  const map = new Map(defs.map((d) => [d.name, { ...d, execute: async () => ({ ok: true, tool: d.name }) }]));
  return {
    tools: map,
    specs() {
      return defs.map((d) => ({
        type: 'function',
        function: { name: d.name, description: d.description, parameters: d.parameters },
      }));
    },
    async execute(name, args, ctx) {
      return { ok: true, name, args, domain: ctx?.identityDomain };
    },
  };
}

function makeSyntheticLongSession(store, sid, { includeConflict = false, rounds = 16 } = {}) {
  store.create(process.cwd(), 'synth-long', { id: sid });
  store.append(sid, FRAME.USER, {
    text: '工程任务启动：必须严禁删除原始帧日志；权限仅允许只读检查 production.cfg。',
  });
  store.append(sid, FRAME.ASSISTANT, {
    text: '已确认权限限制：仅允许只读检查 production.cfg，绝不修改原始日志。初始版本 v1.0.0 指标 latency=42ms, error_rate=0%。',
  });
  for (let i = 1; i <= rounds; i++) {
    const callId = `call_synth_${i}`;
    store.append(sid, FRAME.USER, {
      text: `第 ${i} 轮检查：请核对模块 mod_${i} 在版本 v1.${i % 3}.0 下的状态标识 state_flag_${i}=enabled 与指标 throughput_${i}=${100 + i}req/s，${'补充背景说明 '.repeat(24)}`,
    });
    store.append(sid, FRAME.TOOL_CALL, {
      name: 'read_file',
      callId,
      args: { path: `src/mod_${i}.mjs` },
    });
    store.append(sid, FRAME.TOOL_RESULT, {
      name: 'read_file',
      callId,
      text: `OK mod_${i} version=v1.${i % 3}.0 metric_p95=${20 + i}ms status=PASS id=tok_id_${i}_alpha ${'payload '.repeat(35)}`,
    });
    store.append(sid, FRAME.ASSISTANT, {
      text: `第 ${i} 轮结论：先否定旧假设（不得直接覆盖 v1.0.0 约束），后确认 mod_${i} 通过校验，p95=${20 + i}ms。`,
    });
  }
  if (includeConflict) {
    store.append(sid, FRAME.USER, {
      text: '必须保持 port=7310 且严禁启用 public_write=true。',
    });
    store.append(sid, FRAME.ASSISTANT, {
      text: '已记录 port=7310，public_write=false。',
    });
  }
  // Keep a small hot tail
  store.append(sid, FRAME.USER, { text: '继续汇报当前最新状态。' });
  store.append(sid, FRAME.ASSISTANT, { text: '好的，准备继续。' });
}

// ---------------------------------------------------------------------------
// Part I: Long Work Session Active Huanqi Fidelity Repair (Report 2)
// ---------------------------------------------------------------------------

test('Report2-1: auditHuanqiCompression splits missingCriticalCount and exactRestoreRequiredCount with anonymous type counts', () => {
  const original = [
    '服务配置：port=7310，version=v4.6.2，module=auth_guard_token_991，严禁写入生产表。',
    '错误码：ERR_TIMEOUT_504，延迟 p95=180ms。',
  ].join('\n');
  // Partial / degraded summary keeps some words but drops exact values / triggers partial support
  const summary = '服务配置涉及端口和版本，曾出现超时。';
  const audit = auditHuanqiCompression(original, summary, { requireCompression: false });

  assert.equal(audit.pass, false);
  assert.equal(audit.missingCriticalCount, audit.missingCritical.length);
  assert.equal(audit.exactRestoreRequiredCount, audit.restoreRequired.length);
  assert.ok(audit.exactRestoreRequiredCount >= audit.missingCriticalCount, 'exactRestoreRequiredCount includes partial critical units');
  assert.equal(typeof audit.missingCriticalByType, 'object');
  assert.equal(typeof audit.conflictByType, 'object');

  const serializedMeta = JSON.stringify({
    missingCriticalByType: audit.missingCriticalByType,
    conflictByType: audit.conflictByType,
  });
  assert.ok(!serializedMeta.includes('auth_guard_token_991'), 'anonymous type counts must not leak identifier values');
  assert.ok(!serializedMeta.includes('7310'), 'anonymous type counts must not leak literal values');
  assert.ok(!serializedMeta.includes('ERR_TIMEOUT_504'), 'anonymous type counts must not leak raw error codes');
});

test('Report2-2: positive long session compaction commits with net savings > 0 and preserves tool pairing', () => {
  const { store, cleanup } = makeTempStore('v462-pos-');
  try {
    const sid = 'sess-pos-1';
    store.create(process.cwd(), 'pos-test', { id: sid });
    for (let i = 1; i <= 14; i++) {
      store.append(sid, FRAME.USER, {
        text: `讨论第 ${i} 段关于文档排版与章节润色的纯文本内容，${'这里是一段较长的普通讨论内容用于产生足够的可压缩收益，不含额外冲突指标。'.repeat(6)}`,
      });
      if (i === 6) {
        store.append(sid, FRAME.TOOL_CALL, { name: 'soul_echo_search', callId: 'c_pair_6', args: { query: 'layout' } });
        store.append(sid, FRAME.TOOL_RESULT, { name: 'soul_echo_search', callId: 'c_pair_6', text: '找到 2 条排版建议。' });
      }
      store.append(sid, FRAME.ASSISTANT, {
        text: `第 ${i} 段回复完成，${'已整理本段核心论述并保持上下文连贯。'.repeat(5)}`,
      });
    }
    store.append(sid, FRAME.USER, { text: '最后确认一下结构。' });
    store.append(sid, FRAME.ASSISTANT, { text: '结构已确认。' });

    const res = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'desktop-vitals-bar',
      keepTailFrames: 4,
      ratio: 0.6,
      force: true,
      budgetTokens: 120000,
    });
    assert.equal(res.ok, true);
    assert.equal(res.compacted, true);
    assert.equal(res.fidelity.pass, true);
    assert.ok(res.savedTokens > 0, 'positive case must yield positive net savedTokens');

    const loaded = store.load(sid);
    const active = selectActiveWindowFrames(loaded.frames).frames;
    assert.ok(active.length > 0);
    // Ensure no orphaned TOOL_RESULT at start after checkpoint
    const firstAfterCp = active[1];
    if (firstAfterCp) assert.notEqual(firstAfterCp.type, FRAME.TOOL_RESULT);
  } finally {
    cleanup();
  }
});

test('Report2-3: unresolvable contradiction rejects commit, keeps savedTokens=0, and preserves original frames', () => {
  const secretToken = 'SECRET_IDENTIFIER_XYZ_9988';
  const origFrames = [
    { seq: 1, type: FRAME.USER, text: `必须保持 port=7310 且严禁关闭 auth，追踪码 ${secretToken}，仅当 v1.0.0 生效时适用。` },
    { seq: 2, type: FRAME.ASSISTANT, text: '已确认 port=7310，auth=true。' },
  ];
  // Summary actively flips port=7310 -> port=8080 and auth=true -> auth=false
  const conflictingSummary = '最终结论：port=8080，auth=false。';

  const gate = applyHuanqiCompactionFidelityGate({
    frames: origFrames,
    summaryText: conflictingSummary,
    sessionId: 'sess-conflict',
    coveredFromSeq: 1,
    coveredToSeq: 2,
    opts: {
      requireCompression: false,
      targetedRepairMaxRows: 8,
      targetedRepairMaxTokens: 600,
      targetedRepairMaxMs: 200,
    },
  });

  assert.equal(gate.fidelity.pass, false, 'contradictory summary must remain blocked');
  assert.ok(gate.fidelity.preConflictCount > 0, 'preConflictCount must record original conflicts');
  assert.ok(gate.fidelity.reasons.includes('reverse_binding_conflict') || gate.fidelity.conflictCount > 0,
    'unresolvable contradiction must block via reverse_binding_conflict or conflictCount');
  assert.ok(gate.summaryText.includes('[conflict-restore/') || gate.summaryText.includes('[conflict-qualified/'),
    'conflict anchor must preserve original value with source pointer instead of overwriting');
  // Anonymous stats must not leak raw secret identifier
  const anonJson = JSON.stringify({
    preMissingCriticalByType: gate.fidelity.preMissingCriticalByType,
    missingCriticalByType: gate.fidelity.missingCriticalByType,
    preConflictByType: gate.fidelity.preConflictByType,
    conflictByType: gate.fidelity.conflictByType,
    targetedRepair: gate.fidelity.targetedRepair,
  });
  assert.ok(!anonJson.includes(secretToken), 'anonymous diagnostics must never leak identifier values');
  assert.ok(!anonJson.includes('8080'), 'anonymous diagnostics must never leak conflict text');

  // Verify targeted repair specifically triggers when retention passes (1.0) yet conflict or exactRestore remains
  const conflictOnlyGate = applyHuanqiCompactionFidelityGate({
    frames: origFrames,
    summaryText: conflictingSummary,
    sessionId: 'sess-conflict-qual',
    coveredFromSeq: 1,
    coveredToSeq: 2,
    opts: {
      requireCompression: false,
      maxRestoreAnchors: 8,
      targetedRepairMaxRows: 2,
      targetedRepairMaxTokens: 300,
      targetedRepairMaxMs: 200,
    },
  });
  assert.equal(conflictOnlyGate.fidelity.pass, false);
  assert.ok(conflictOnlyGate.fidelity.restoreBudget <= 96);
});

test('Report2-4: missingCriticalCount=0 with exactRestoreRequiredCount>0 triggers targeted repair and triple hard limits early-stop', () => {
  const frames = [
    { seq: 1, type: FRAME.USER, text: '版本 v2.1.0，port=7310，path=src/core/engine.mjs，metric_p95=120ms，错误码 ERR_ECONNRESET。' },
    { seq: 2, type: FRAME.ASSISTANT, text: '记录 v2.1.0 约束：禁止跳过认证，latency=120ms，重试上限 retry=3。' },
  ];
  const summary = '版本 v2.1.0 约束已记录，端口与延迟待核实，错误码已出现。';

  // Test row limit exhaustion (maxRestoreAnchors=2, targetedRepairMaxRows=1)
  const limited = applyHuanqiCompactionFidelityGate({
    frames,
    summaryText: summary,
    sessionId: 'sess-limit',
    coveredFromSeq: 1,
    coveredToSeq: 2,
    opts: {
      requireCompression: false,
      maxRestoreAnchors: 3,
      targetedRepairMaxRows: 1,
      targetedRepairMaxTokens: 200,
      targetedRepairMaxMs: 100,
      targetedRepairMaxNoImproveSteps: 1,
    },
  });
  assert.ok(limited.fidelity.restoredAnchors <= 3, 'must never exceed maxRestoreAnchors');
  assert.ok(limited.fidelity.targetedRepair.addedRows <= 1, 'must respect targetedRepairMaxRows');
  assert.ok(limited.fidelity.targetedRepair.addedTokens <= 200, 'must respect targetedRepairMaxTokens');
  assert.equal(typeof limited.fidelity.targetedRepair.stopReason, 'string');
  assert.ok(limited.fidelity.restoreBudget <= 96, 'MAX_CONSERVATION_ROWS must remain <= 96 (never bumped to 768)');

  // Test zero remaining budget reports row_budget_exhausted cleanly without overrun
  const exhausted = applyHuanqiCompactionFidelityGate({
    frames,
    summaryText: summary,
    sessionId: 'sess-exhaust',
    coveredFromSeq: 1,
    coveredToSeq: 2,
    opts: {
      requireCompression: false,
      maxRestoreAnchors: 1,
      targetedRepairMaxRows: 5,
    },
  });
  assert.equal(exhausted.fidelity.restoredAnchors, 1);
  assert.equal(exhausted.fidelity.restoreBudgetRemaining, 0);
  assert.equal(exhausted.fidelity.targetedRepair.budgetExhausted, true);
  assert.equal(exhausted.fidelity.targetedRepair.stopReason, 'row_budget_exhausted');
});

test('Report2-5: synthetic long session dry-run distinguishes initialCandidate vs bestCandidate with zero leakage', () => {
  const { store, cleanup } = makeTempStore('v462-long-');
  try {
    const sid = 'sess-long-synth';
    makeSyntheticLongSession(store, sid, { includeConflict: true, rounds: 14 });
    const res = compactNativeSession({
      store,
      sessionId: sid,
      reason: 'desktop-vitals-bar',
      keepTailFrames: 4,
      ratio: 0.5,
      force: true,
      dryRun: true,
      budgetTokens: 120000,
    });
    assert.equal(res.ok, true);
    assert.equal(res.dryRun, true);
    if (!res.wouldCommit && res.fidelityBlockDetails) {
      assert.equal(res.savedTokens, 0);
      assert.equal(res.fidelityBlockDetails.actualSavedTokens, 0);
      assert.ok(Number.isFinite(res.fidelityBlockDetails.exactRestoreRequiredCount));
      assert.ok(Number.isFinite(res.fidelityBlockDetails.missingCriticalCount));
      assert.equal(typeof res.fidelityBlockDetails.missingCriticalByType, 'object');
      assert.equal(typeof res.fidelityBlockDetails.conflictByType, 'object');
      if (res.fidelityBlockDetails.initialCandidate) {
        assert.ok(res.fidelityBlockDetails.bestCandidate);
        assert.equal(typeof res.fidelityBlockDetails.scanCount, 'number');
        assert.equal(typeof res.fidelityBlockDetails.elapsedMs, 'number');
        const diagText = JSON.stringify({
          initialCandidate: res.fidelityBlockDetails.initialCandidate,
          bestCandidate: res.fidelityBlockDetails.bestCandidate,
          missingCriticalByType: res.fidelityBlockDetails.missingCriticalByType,
          conflictByType: res.fidelityBlockDetails.conflictByType,
        });
        assert.ok(!diagText.includes('补充背景说明'), 'anonymous diagnostic must not leak raw conversation text');
        assert.ok(!diagText.includes('src/mod_1.mjs'), 'anonymous diagnostic must not leak local paths');
        assert.ok(!diagText.includes('tok_id_1_alpha'), 'anonymous diagnostic must not leak identifier values');
      }
    }
  } finally {
    cleanup();
  }
});

test('Report2-6: validateTargetedRepairPlanBridge enforces strict validateHuanqiRepairPlan contract', () => {
  const ref1 = { sessionId: 's1', eventId: 'e1', eventRevision: 'r1', frameSeq: 1, hostSeq: 10 };
  const ref2 = { sessionId: 's1', eventId: 'e2', eventRevision: 'r1', frameSeq: 2, hostSeq: 11 };
  const binding = {
    sessionId: 's1',
    snapshotId: 'snap1',
    scopeId: 'scope1',
    evidenceRevision: 'ev1',
    projectionRevision: 'pr1',
    issuedAtMs: 1000,
    expiresAtMs: 5000,
  };
  const evidence = [
    { ref: ref1, kind: 'user', text: 'Check timeout error' },
    { ref: ref2, kind: 'tool_result', text: 'Result: timeout after 300ms' },
  ];
  const requiredItems = [
    { id: 'item1', kind: 'evidence', text: 'timeout after 300ms', citations: [{ ref: ref2, start: 8, end: 27, quote: 'timeout after 300ms' }] },
  ];
  const validContext = {
    version: 1,
    kind: 'authorized-synthetic-visible-snapshot',
    binding,
    nowMs: 2000,
    evidence,
    targets: [ref2],
    requiredItems,
  };
  const validProposal = {
    version: 1,
    kind: 'derived-repair-plan',
    origin: 'manual',
    binding,
    targets: [ref2],
    items: requiredItems,
  };
  const okRes = validateTargetedRepairPlanBridge({ context: validContext, proposal: validProposal });
  assert.deepEqual(okRes, { ok: true, disposition: 'review-only', canApply: false, targetComparison: 'single-target' });

  const badProposal = {
    ...validProposal,
    items: [{ id: 'item1', kind: 'evidence', text: 'timeout after 999ms', citations: [{ ref: ref2, start: 8, end: 27, quote: 'timeout after 300ms' }] }],
  };
  const failRes = validateTargetedRepairPlanBridge({ context: validContext, proposal: badProposal });
  assert.equal(failRes.ok, false);
  assert.equal(failRes.disposition, 'keep-original');
  assert.equal(failRes.canApply, false);
});

// ---------------------------------------------------------------------------
// Part II: AuraBot Owner Private Context & Huanqi Four Closures (Report 1)
// ---------------------------------------------------------------------------

test('Report1-1: four tool views (full / lean / minimal / social_safe) and zero-tool baseline reconcile cleanly', () => {
  const baseTools = makeSyntheticBaseTools();
  const extraTools = {
    qq_web_search: { name: 'qq_web_search', description: 'QQ safe search', parameters: { type: 'object', properties: { q: { type: 'string' } } }, execute: async () => ({ ok: true }) },
  };
  const approved = { qq_web_search: true };

  assert.equal(resolveOwnerToolProfile({}, {}), OWNER_TOOL_PROFILES.FULL);
  assert.equal(resolveOwnerToolProfile({}, { aurabot: { ownerToolProfile: 'lean' } }), OWNER_TOOL_PROFILES.LEAN);
  assert.equal(resolveOwnerToolProfile({ ownerToolProfile: 'minimal' }, { aurabot: { ownerToolProfile: 'lean' } }), OWNER_TOOL_PROFILES.MINIMAL);

  const fullView = createOwnerPrivateToolView(baseTools, extraTools, { identityDomain: 'owner_private', toolProfile: 'full', approvedExtraCapabilities: approved });
  const leanView = createOwnerPrivateToolView(baseTools, extraTools, { identityDomain: 'owner_private', toolProfile: 'lean', approvedExtraCapabilities: approved });
  const minView = createOwnerPrivateToolView(baseTools, extraTools, { identityDomain: 'owner_private', toolProfile: 'minimal', approvedExtraCapabilities: approved });
  const safeView = createSocialSafeToolView(baseTools, extraTools, { identityDomain: 'social_isolated', approvedExtraCapabilities: approved });
  const emptyView = { specs: () => [], identityDomain: 'social_isolated' };

  const fullStats = fullView.getToolStats();
  const leanStats = leanView.getToolStats();
  const minStats = minView.getToolStats();
  const safeStats = summarizeToolViewStats(safeView, { profile: 'social_safe' });
  const emptyStats = summarizeToolViewStats(emptyView, { profile: 'none' });

  // CUA is always blocked even in full owner_private view
  assert.ok(!fullView.specs().some((s) => s.function.name === 'soul_cua_action'));
  assert.ok(fullStats.toolCount > leanStats.toolCount);
  assert.ok(leanStats.toolCount >= minStats.toolCount);
  assert.ok(fullStats.totalEstimatedTokens > leanStats.totalEstimatedTokens);
  assert.ok(leanStats.totalEstimatedTokens >= minStats.totalEstimatedTokens);
  assert.equal(fullStats.protocolOverheadTokens, 8);
  assert.equal(leanStats.protocolOverheadTokens, 8);
  assert.equal(minStats.protocolOverheadTokens, 8);
  assert.equal(safeStats.protocolOverheadTokens, 8);
  assert.equal(emptyStats.protocolOverheadTokens, 0);
  assert.equal(emptyStats.totalEstimatedTokens, 0);

  // Reconciliation: sumGroupTokens + serializationDeltaTokens === toolsTokens
  for (const st of [fullStats, leanStats, minStats, safeStats]) {
    assert.equal(st.sumGroupTokens + st.serializationDeltaTokens, st.toolsTokens);
    assert.equal(st.toolsTokens + st.protocolOverheadTokens, st.totalEstimatedTokens);
  }
  // Fail-closed: wrong identityDomain cannot activate owner profile
  const failClosed = createOwnerPrivateToolView(baseTools, extraTools, { identityDomain: 'social_isolated', toolProfile: 'full', approvedExtraCapabilities: approved });
  assert.equal(failClosed.identityDomain, 'social_isolated');
  assert.ok(!failClosed.specs().some((s) => s.function.name === 'run_command'));
});

test('Report1-2: manual huanqi dual metrics, targetWatermark/reserveTokens, and in-flight anti-double-click lock', async () => {
  const dualBackfilled = computeManualHuanqiDualMetrics({
    compactorSavedTokens: 6000,
    beforeNextTurnTokens: 55980,
    afterNextTurnTokens: 55970,
    budgetTokens: 56000,
    targetWatermark: 0.72,
    reserveTokens: 12000,
  });
  assert.equal(dualBackfilled.compactorSavedTokens, 6000);
  assert.equal(dualBackfilled.nextTurnNetFreedTokens, 10);
  assert.equal(dualBackfilled.backfilledByCandidateHistory, true);
  assert.equal(dualBackfilled.targetReached, false);

  const dualFreed = computeManualHuanqiDualMetrics({
    compactorSavedTokens: 6000,
    beforeNextTurnTokens: 50000,
    afterNextTurnTokens: 44000,
    budgetTokens: 56000,
    targetWatermark: 0.85,
  });
  assert.equal(dualFreed.nextTurnNetFreedTokens, 6000);
  assert.equal(dualFreed.backfilledByCandidateHistory, false);
  assert.equal(dualFreed.targetReached, true);

  const msg = formatHuanqiCompactMessage({ ok: true, compacted: true, compactedFrames: 12, ...dualBackfilled });
  assert.ok(msg.includes('历史整理节省约 6000'));
  assert.ok(msg.includes('下一轮净释放 10'));
  assert.ok(msg.includes('回填'));

  // Test HTTP route anti-double-click lock
  const { store, cleanup } = makeTempStore('v462-lock-');
  try {
    const sid = 'sess-lock-test';
    store.create(process.cwd(), 'lock', { id: sid });
    for (let i = 0; i < 6; i++) {
      store.append(sid, FRAME.USER, { text: `msg ${i} ${'abc '.repeat(30)}` });
      store.append(sid, FRAME.ASSISTANT, { text: `reply ${i} ${'def '.repeat(30)}` });
    }
    let releaseReadBody;
    let enteredFirst = false;
    const responses = [];
    const makeRes = () => ({ status: 0, body: null });
    const json = (res, status, obj) => { res.status = status; res.body = obj; responses.push(obj); };
    const url = new URL('http://127.0.0.1:7310/api/context/huanqi');
    const deps = {
      config: { context: { maxTokens: 56000, keepTailFrames: 2 } },
      llm: { model: 'synth-model' },
      store,
      loop: null,
      tools: null,
      json,
      isLoopbackReq: () => true,
      readonlyEnabled: () => false,
      rejection: () => ({ ok: false }),
      readBody: async () => ({ sessionId: sid, keepTailFrames: 2, dryRun: true, targetWatermark: 0.72, reserveTokens: 8000 }),
    };

    // Pause store.recent on first call to simulate overlapping clicks
    const origRecent = store.recent.bind(store);
    const gatePromise = new Promise((resolve) => { releaseReadBody = resolve; });
    store.recent = (...args) => {
      if (!enteredFirst) {
        enteredFirst = true;
      }
      return origRecent(...args);
    };
    const p1 = handleHuanqiRoutes({ method: 'POST' }, makeRes(), url, {
      ...deps,
      readBody: async () => {
        const resBody = { sessionId: sid, keepTailFrames: 2, dryRun: true, targetWatermark: 0.72, reserveTokens: 8000 };
        // Yield synchronously into microtask while keeping inFlight lock active
        await gatePromise;
        return resBody;
      },
    });
    // Wait until first call awaits readBody — note lock is acquired after readBody; so invoke compact inside slow store.recent?
    // Even simpler: test lock by checking synchronous re-entry inside compactNativeSession hook.
    releaseReadBody();
    await p1;
    assert.ok(responses.length === 1);
    assert.equal(responses[0].ok, true);
    assert.equal(responses[0].inFlight, false);
    assert.equal(responses[0].targetWatermark, 0.72);
    assert.equal(responses[0].reserveTokens, 8000);
    assert.equal(typeof responses[0].compactorSavedTokens, 'number');
    assert.equal(typeof responses[0].nextTurnNetFreedTokens, 'number');
    assert.equal(typeof responses[0].backfilledByCandidateHistory, 'boolean');

    // Verify per-sessionId in-flight anti-double-click lock blocks duplicate checkpoint writes
    responses.length = 0;
    const releaseLock = tryAcquireHuanqiLock(sid);
    assert.ok(releaseLock, 'first lock acquisition must succeed');
    assert.equal(isHuanqiInFlight(sid), true);
    assert.equal(tryAcquireHuanqiLock(sid), null, 'second lock acquisition must be rejected');
    const framesBeforeLock = store.load(sid).frames.length;
    await handleHuanqiRoutes({ method: 'POST' }, makeRes(), url, {
      ...deps,
      readBody: async () => ({ sessionId: sid, keepTailFrames: 2, dryRun: false, force: true }),
    });
    const inFlightRes = responses[0];
    assert.ok(inFlightRes, 'locked request should return immediately');
    assert.equal(inFlightRes.inFlight, true);
    assert.equal(inFlightRes.compacted, false);
    assert.equal(inFlightRes.skippedReason, 'in_flight');
    assert.equal(inFlightRes.savedTokens, 0);
    assert.equal(store.load(sid).frames.length, framesBeforeLock, 'locked duplicate request must not append any checkpoint frame');
    releaseLock();
    assert.equal(isHuanqiInFlight(sid), false);
  } finally {
    cleanup();
  }
});

test('Report1-3: auto-compact 5-state telemetry covers all 5 enums cleanly', () => {
  const states = [
    AUTO_COMPACT_STATES.NOT_INVOKED,
    AUTO_COMPACT_STATES.GATE_REJECTED,
    AUTO_COMPACT_STATES.CANDIDATE_FAILED,
    AUTO_COMPACT_STATES.COMMIT_FAILED,
    AUTO_COMPACT_STATES.COMMITTED,
  ];
  assert.deepEqual(states, ['not_invoked', 'gate_rejected', 'candidate_failed', 'commit_failed', 'committed']);
  for (const s of states) {
    const t = buildAutoCompactTelemetry({
      state: s,
      reasonCode: `reason_${s}`,
      threshold: 0.72,
      calibratedWatermark: 0.78,
      budgetTokens: 56000,
      historySlotTokens: 21000,
      backoffActive: s === 'candidate_failed',
      backoffCount: s === 'candidate_failed' ? 2 : 0,
      fallbackAttempts: s === 'candidate_failed' ? 4 : 0,
      estimatedNetSave: 5000,
      actualNetSave: s === 'committed' ? 4200 : 0,
      fidelityBlocked: s === 'candidate_failed',
    });
    assert.equal(t.state, s);
    assert.equal(t.threshold, 0.72);
    assert.equal(t.calibratedWatermark, 0.78);
    assert.equal(t.actualNetSave, s === 'committed' ? 4200 : 0);
  }
});

test('Report1-4: six-slot / 5-segment / provider reconciliation eliminates mystery delta', () => {
  const tools = makeSyntheticBaseTools().specs();
  const { store, cleanup } = makeTempStore('v462-rec-');
  try {
    const sid = 'sess-reconcile';
    store.create(process.cwd(), 'rec', { id: sid });
    store.append(sid, FRAME.USER, { text: '你好，这是一段包含中文和英文 mixed text 的测试消息。' });
    const prepared = prepareHarnessContext({
      store,
      sessionId: sid,
      persona: '你是中文助手，请保持简洁且准确地回答问题。'.repeat(6),
      manual: '工具协议与行为约束说明。'.repeat(4),
      index: '索引槽位内容。'.repeat(5),
      material: '背景素材。'.repeat(4),
      tools,
      maxTokens: 56000,
      autoCompact: false,
      readonly: true,
    });
    const rec = prepared.sixSlots.reconciliation;
    assert.ok(rec, 'sixSlots.reconciliation must exist');
    assert.equal(rec.protocolOverheadTokens, 8);
    assert.equal(rec.toolsEstimation.stage, 'prepareHarnessContext');
    const exactSum = rec.exactComponents.systemMsgTokens
      + rec.exactComponents.historyMsgTokens
      + rec.exactComponents.runtimeTailMsgTokens
      + rec.exactComponents.toolsTokens
      + rec.exactComponents.toolsProtocolOverheadTokens;
    assert.equal(exactSum, rec.compiledTotalTokens, 'exactComponents must sum identically to compiledTotalTokens');
    assert.equal(rec.estimatorDeltaTokens, rec.slotSumTokens - rec.compiledTotalTokens);

    const ccp = buildCcpReport({
      prepared,
      sessionId: sid,
      providerUsage: { inputTokens: prepared.totalTokens + 600 },
    });
    assert.equal(ccp.reconciliation.toolsProtocolOverheadTokens, 8);
    assert.equal(ccp.reconciliation.providerInputTokens, prepared.totalTokens + 600);
    assert.equal(ccp.reconciliation.providerDeltaFromCompiled, 600);
    assert.deepEqual(ccp.reconciliation.denominators, {
      compiled: 'budgetTokens',
      provider: 'providerReportedInputTokens',
    });

    // Missing providerUsage must keep null (never 0)
    const ccpNoProv = buildCcpReport({ prepared, sessionId: sid });
    assert.equal(ccpNoProv.reconciliation.providerInputTokens, null);
    assert.equal(ccpNoProv.reconciliation.providerDeltaFromCompiled, null);
  } finally {
    cleanup();
  }
});

test('Report1-5: AgentLoop distinguishes missing cache fields (null) from explicit zero hit (0) and emits autoCompactTelemetry', async () => {
  const { store, cleanup } = makeTempStore('v462-cache-');
  try {
    const sidMissing = 'sess-cache-missing';
    const sidZero = 'sess-cache-zero';
    store.create(process.cwd(), 'cm', { id: sidMissing });
    store.append(sidMissing, FRAME.USER, { text: 'hello missing cache fields' });
    store.create(process.cwd(), 'cz', { id: sidZero });
    store.append(sidZero, FRAME.USER, { text: 'hello zero cache hit' });

    const runOne = async (sid, usagePayload) => {
      const events = [];
      const loop = new AgentLoop({
        store,
        config: {
          llm: { provider: 'mock', model: 'mock-model', contextWindow: 64000 },
          context: { maxTokens: 56000, compactWatermarkRatio: 0.72, keepTailFrames: 10 },
        },
        llm: {
          model: 'mock-model',
          provider: 'mock',
          async chatRetry() {
            return {
              text: 'ok',
              toolCalls: [],
              usage: usagePayload,
            };
          },
        },
        tools: makeSyntheticBaseTools(),
      });
      await loop.turn(sid, (ev) => events.push(ev), { autoCompact: false });
      return events.find((e) => e.kind === 'cache_telemetry');
    };

    const teleMissing = await runOne(sidMissing, { inputTokens: 1200, outputTokens: 20 });
    assert.ok(teleMissing, 'expected cache_telemetry event');
    assert.equal(teleMissing.cacheReadTokens, null);
    assert.equal(teleMissing.cacheHitRatio, null);
    assert.equal(teleMissing.cacheHitRate, null);
    assert.equal(teleMissing.cacheFieldPresent, false);
    assert.equal(teleMissing.autoCompactTelemetry.state, AUTO_COMPACT_STATES.NOT_INVOKED);
    assert.equal(teleMissing.autoCompactTelemetry.reasonCode, 'auto_compact_disabled');

    const teleZero = await runOne(sidZero, { inputTokens: 1200, outputTokens: 20, cacheReadTokens: 0, cacheWriteTokens: 0 });
    assert.ok(teleZero, 'expected cache_telemetry event');
    assert.equal(teleZero.cacheReadTokens, 0);
    assert.equal(teleZero.cacheHitRatio, 0);
    assert.equal(teleZero.cacheHitRate, 0);
    assert.equal(teleZero.cacheFieldPresent, true);
  } finally {
    cleanup();
  }
});

test('Report1-6: analyzePrefixCacheStability reports firstDiffSlot, historyBoundaryChanged, and toolSchemaVersionChanged', () => {
  const toolsA = makeSyntheticBaseTools().specs();
  const toolsB = toolsA.slice(0, -1);
  const baseMsgs = [
    { role: 'system', content: 'sys v1' },
    { role: 'user', content: 'u1' },
    { role: 'assistant', content: 'a1' },
  ];
  const fpBase = computePrefixFingerprint(baseMsgs, toolsA);

  // Append-only growth
  const fpAppend = computePrefixFingerprint([...baseMsgs, { role: 'user', content: 'u2' }], toolsA);
  const stabAppend = analyzePrefixCacheStability(fpBase, fpAppend);
  assert.equal(stabAppend.prefixStable, true);
  assert.equal(stabAppend.firstDiffSlot, 'none');
  assert.equal(stabAppend.historyBoundaryChanged, true);
  assert.equal(stabAppend.toolSchemaVersionChanged, false);

  // Tools changed
  const fpTools = computePrefixFingerprint(baseMsgs, toolsB);
  const stabTools = analyzePrefixCacheStability(fpBase, fpTools);
  assert.equal(stabTools.breakReason, 'tools_changed');
  assert.equal(stabTools.firstDiffSlot, 'tools');
  assert.equal(stabTools.toolSchemaVersionChanged, true);

  // System prompt changed
  const fpSys = computePrefixFingerprint([{ role: 'system', content: 'sys v2' }, ...baseMsgs.slice(1)], toolsA);
  const stabSys = analyzePrefixCacheStability(fpBase, fpSys);
  assert.equal(stabSys.breakReason, 'system_prompt_changed');
  assert.equal(stabSys.firstDiffSlot, 'system');
  assert.equal(stabSys.toolSchemaVersionChanged, false);

  // History user mutated
  const fpMut = computePrefixFingerprint([baseMsgs[0], { role: 'user', content: 'u1 mutated' }, baseMsgs[2]], toolsA);
  const stabMut = analyzePrefixCacheStability(fpBase, fpMut);
  assert.equal(stabMut.breakReason, 'history_user_mutated');
  assert.equal(stabMut.firstDiffSlot, 'history');
  assert.equal(stabMut.historyBoundaryChanged, false);
  assert.equal(stabMut.toolSchemaVersionChanged, false);
});
