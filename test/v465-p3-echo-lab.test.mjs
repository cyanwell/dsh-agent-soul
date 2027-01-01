// test/v465-p3-echo-lab.test.mjs
// Focused verification for echo-lab (AgentSoul 4.6.5-preview.3):
//   1. Online Zero-False-Reject echo-decision Gate (hard veto vs soft fail-open, root folding, circuit-breaker, ERB1 off)
//   2. Math Vol 1 & 2 invariants + Huanqi alignment (r2front Theorem B, mute/pause_search/revoke_read separation, ledger.enabled=false, interrogative evidenceCue)
//   3. planContinuation anti-hijack (high-IDF subject entity requirement) + entity-slot victim protection (slot0 & slot12)
//   4. echo-kernel decisionGate integration & verdictSemantics diagnostics

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  DEFAULT_ERB1_ENABLED,
  DECISION_GATE_MODES,
  isHardEvidenceFact,
  buildGuardedBookFromCandidates,
  evaluateDecisionBook,
  createDecisionGate,
} from '../src/memory/echo-decision-bridge.mjs';
import { evidenceCue } from '../src/memory/echo-scoped-review.mjs';
import {
  checkIntervalWindowBudget,
  isLedgerActive,
  createControlChannelState,
  applyControlAction,
} from '../src/memory/huanqi/open-questions-ledger.mjs';
import { planContinuation } from '../src/memory/echo-continuation.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { evaluateCragGate } from '../src/db/echo-hybrid/crag.mjs';
import { DatabaseSync } from 'node:sqlite';
import { migrate } from '../src/db/migrate.mjs';
import { buildSearchText } from '../src/db/index.mjs';

test('1a. echo-decision-bridge: ERB1 default OFF & mode contract', () => {
  assert.equal(DEFAULT_ERB1_ENABLED, false);
  assert.deepEqual(DECISION_GATE_MODES, ['off', 'shadow', 'live-guarded']);
  const gate = createDecisionGate();
  assert.equal(gate.mode, 'off');
  assert.equal(gate.erb1Enabled, false);
});

test('1b. echo-decision-bridge: hard-evidence lane vetoes revoked/superseded & blocks resurrection + folds derived summaries', async () => {
  const nowMs = Date.parse('2027-01-01T00:00:00.000Z');
  const candidates = [
    // Revoked structured fact (hard lane, closed=true)
    {
      kind: 'mo_ledger',
      ptr: '墨:1',
      factKey: 'deploy.region',
      echoSourceId: 'src-a',
      epoch: 3,
      revoked: true,
      text: '部署区域为 ap-east-1（已撤回）',
    },
    // Derived summary trying to resurrect the revoked fact from the SAME source
    {
      kind: 'mo_ledger',
      ptr: '墨:2',
      factKey: 'summary:deploy',
      echoSourceId: 'src-a',
      epoch: 3,
      parents: ['deploy.region'],
      originRootId: 'deploy.region',
      validFrom: nowMs - 60_000,
      text: '汇总：之前提到部署区域为 ap-east-1',
    },
    // Valid live structured fact + duplicate derived summary from SAME root (must fold -> 1 vote!)
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=10',
      contextEvidence: { key: 'api.port', from: nowMs - 60_000, state: 'active' },
      echoSourceId: 'src-a',
      epoch: 4,
      text: '服务监听端口为 7310',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=11',
      originRootId: 'api.port',
      isDerivedSummary: true,
      contextEvidence: { key: 'api.port.summary', from: nowMs - 30_000, state: 'active' },
      echoSourceId: 'src-a',
      epoch: 4,
      text: '同源摘要：服务监听端口为 7310',
    },
    // Soft-evidence lane: unannotated natural language / metaphor / omitted-subject
    {
      kind: 'echo_word',
      ptr: 'log:s1#seq=20',
      text: '是不是取消了？感觉这事像雾里看花',
    },
  ];

  assert.equal(isHardEvidenceFact(candidates[0]), true);
  assert.equal(isHardEvidenceFact(candidates[4]), false);

  const built = buildGuardedBookFromCandidates(candidates, { nowMs });
  assert.equal(built.hardMeta.length, 4);
  assert.equal(built.softAdvisory.length, 1);
  assert.ok(built.foldedSummaries >= 1, 'same-source derived summaries must fold onto one root');

  const evaluated = evaluateDecisionBook(built.book);
  assert.ok(evaluated.states.size >= 4);

  // Shadow mode: reports veto/advisory without mutating recall output
  const shadowGate = createDecisionGate({ mode: 'shadow', nowFn: () => nowMs });
  const shadowRes = await shadowGate.apply(candidates, { nowMs });
  assert.equal(shadowRes.items.length, 5);
  assert.equal(shadowRes.diagnostics.applied, false);
  assert.equal(shadowRes.vetoed.length, 2, 'shadow detects both revoked root and derived summary');
  assert.equal(shadowRes.advisory.length, 1);

  // Live-guarded mode: hard-vetoes revoked root + resurrecting summary, folds live duplicate to 1, keeps soft prose Fail-Open!
  const liveGate = createDecisionGate({ mode: 'live-guarded', nowFn: () => nowMs });
  const liveRes = await liveGate.apply(candidates, { nowMs });
  assert.equal(liveRes.diagnostics.applied, true);
  const keptPtrs = liveRes.items.map((x) => x.ptr);
  assert.ok(!keptPtrs.includes('墨:1'), 'revoked structured fact must be hard-vetoed');
  assert.ok(!keptPtrs.includes('墨:2'), 'same-source derived summary must NOT resurrect revoked value');
  assert.ok(keptPtrs.includes('log:s1#seq=10'), 'live structured fact must be retained');
  assert.ok(!keptPtrs.includes('log:s1#seq=11'), 'folded same-source duplicate summary must not double-vote');
  assert.ok(keptPtrs.includes('log:s1#seq=20'), 'soft unannotated prose must Fail-Open (zero false-reject)');
  assert.equal(liveRes.foldedDuplicatesDropped, 1);

  // Multi-hop transitive revocation closure (A retired -> B -> C)
  const chainRes = await liveGate.apply([
    { kind: 'mo_ledger', ptr: '墨:100', factKey: 'hop.a', echoSourceId: 'src-c', epoch: 1, revoked: true, text: 'A revoked' },
    { kind: 'mo_ledger', ptr: '墨:101', factKey: 'hop.b', echoSourceId: 'src-c', epoch: 1, parents: ['hop.a'], validFrom: nowMs - 1000, text: 'B derived from A' },
    { kind: 'mo_ledger', ptr: '墨:102', factKey: 'hop.c', echoSourceId: 'src-c', epoch: 1, parents: ['hop.b'], validFrom: nowMs - 500, text: 'C derived from B' },
  ], { nowMs });
  assert.equal(chainRes.items.length, 0, 'all hops in A->B->C retired chain must be vetoed');
  assert.equal(chainRes.vetoed.length, 3);
});

test('1c. P1-02: circuit-breaker trips on timeoutMs, REBUILD_REQUIRED & invalid snapshot while NEVER resurrecting revoked/denied evidence', async () => {
  const sample = [
    {
      kind: 'mo_ledger',
      ptr: '墨:9',
      factKey: 'cfg.flag',
      echoSourceId: 'src-b',
      epoch: 1,
      revoked: true,
      text: '已撤回标记',
    },
    {
      kind: 'echo_word',
      ptr: 'log:s1#seq=99',
      text: '普通未标注对话内容保持 Fail-Open',
    },
  ];

  // Timeout fallback: revoked structured item MUST still be vetoed; soft prose fails open!
  const timeoutGate = createDecisionGate({
    mode: 'live-guarded',
    timeoutMs: 20,
    failureThreshold: 1,
    cooldownMs: 5000,
    kernelEvaluate: () => new Promise(() => {}), // never resolves
  });
  const rTimeout = await timeoutGate.apply(sample);
  assert.equal(rTimeout.diagnostics.degraded, true);
  assert.equal(rTimeout.diagnostics.fallback, 'mandatory-filter-only');
  assert.equal(rTimeout.diagnostics.reason, 'DECISION_TIMEOUT');
  assert.deepEqual(rTimeout.items.map((x) => x.ptr), ['log:s1#seq=99'], 'timeout must STILL exclude revoked items while soft prose fails open');

  // Subsequent call hits open circuit immediately and STILL excludes revoked items
  const rOpen = await timeoutGate.apply(sample);
  assert.equal(rOpen.diagnostics.reason, 'CIRCUIT_OPEN');
  assert.deepEqual(rOpen.items.map((x) => x.ptr), ['log:s1#seq=99']);

  // REBUILD_REQUIRED trips breaker immediately and STILL excludes revoked items
  const rebuildGate = createDecisionGate({
    mode: 'live-guarded',
    failureThreshold: 3,
    kernelEvaluate: async () => ({ ok: false, error: 'REBUILD_REQUIRED' }),
  });
  const rRebuild = await rebuildGate.apply(sample);
  assert.equal(rRebuild.diagnostics.degraded, true);
  assert.equal(rRebuild.diagnostics.reason, 'REBUILD_REQUIRED');
  assert.equal(rebuildGate.stats().circuitOpen, true);
  assert.deepEqual(rRebuild.items.map((x) => x.ptr), ['log:s1#seq=99']);

  // Invalid snapshot (thrown inside kernelEvaluate) still enforces mandatory exclusions
  const badSnapGate = createDecisionGate({
    mode: 'live-guarded',
    failureThreshold: 2,
    kernelEvaluate: async () => { throw Object.assign(new Error('bad book'), { code: 'INVALID_SNAPSHOT' }); },
  });
  const rBad = await badSnapGate.apply(sample);
  assert.equal(rBad.diagnostics.degraded, true);
  assert.equal(rBad.diagnostics.reason, 'INVALID_SNAPSHOT');
  assert.deepEqual(rBad.items.map((x) => x.ptr), ['log:s1#seq=99']);

  // P1-02 degraded multi-hop: permit_denied root MUST be recorded BEFORE skipping so derived summaries are also vetoed!
  const degradedChainGate = createDecisionGate({
    mode: 'live-guarded',
    failureThreshold: 1,
    kernelEvaluate: async () => ({ ok: false, error: 'REBUILD_REQUIRED' }),
  });
  const rDegradedChain = await degradedChainGate.apply([
    { kind: 'mo_ledger', ptr: '墨:200', factKey: 'chain.a', echoSourceId: 'src-d', epoch: 1, validFrom: Date.now() - 1000, text: 'A denied' },
    { kind: 'mo_ledger', ptr: '墨:201', factKey: 'chain.b', echoSourceId: 'src-d', epoch: 2, parents: ['chain.a'], validFrom: Date.now() - 500, text: 'B unversioned parent ref to A' },
    { kind: 'mo_ledger', ptr: '墨:202', factKey: 'chain.c', echoSourceId: 'src-d', epoch: 3, parents: ['chain.b'], validFrom: Date.now() - 100, text: 'C derived from B' },
    { kind: 'echo_word', ptr: 'log:s1#seq=203', text: '普通软对话保持 Fail-Open' },
  ], { permit: (item) => item.ptr !== '墨:200' });
  assert.equal(rDegradedChain.diagnostics.degraded, true);
  assert.deepEqual(rDegradedChain.items.map((x) => x.ptr), ['log:s1#seq=203'], 'degraded permit_denied must transitively veto B & C even with higher descendant epochs');
});

test('1d. P2-01: revision-aware revocation and deterministic primary-evidence folding', async () => {
  const nowMs = Date.parse('2027-01-01T00:00:00.000Z');
  const gate = createDecisionGate({ mode: 'live-guarded', nowFn: () => nowMs });

  // Older retired revision (epoch=1) must NOT veto a newer live correction (epoch=2) on the same root!
  const revRes = await gate.apply([
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=1',
      contextEvidence: { key: 'meeting.room', from: nowMs - 10_000, state: 'revoked' },
      echoSourceId: 'src-r',
      epoch: 1,
      text: '旧会议室 A（已撤回）',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=2',
      contextEvidence: { key: 'meeting.room', from: nowMs - 5_000, state: 'active' },
      echoSourceId: 'src-r',
      epoch: 2,
      text: '新会议室 B（有效更正）',
    },
  ], { nowMs });
  assert.deepEqual(revRes.items.map((x) => x.ptr), ['log:s1#seq=2'], 'newer valid revision must survive older retired revision');

  // When derived summary appears BEFORE authoritative original at equal epoch, original MUST be kept!
  const foldRes = await gate.apply([
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=20',
      originRootId: 'cfg.mode',
      isDerivedSummary: true,
      contextEvidence: { key: 'cfg.mode.summary', from: nowMs - 5_000, state: 'active' },
      echoSourceId: 'src-r',
      epoch: 3,
      text: '派生摘要：模式为 strict',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=19',
      contextEvidence: { key: 'cfg.mode', from: nowMs - 5_000, state: 'active' },
      echoSourceId: 'src-r',
      epoch: 3,
      text: '原始事实：模式为 strict',
    },
  ], { nowMs });
  assert.deepEqual(foldRes.items.map((x) => x.ptr), ['log:s1#seq=19'], 'authoritative original must win over earlier-listed derived summary');

  // NEW-01 mixed-revision: unversioned parent ref MUST NOT inherit descendant's higher epoch,
  // while an explicitly versioned parent ref pointing to the live epoch=2 revision survives.
  const mixedRes = await gate.apply([
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=30',
      contextEvidence: { key: 'parent.x', from: nowMs - 10_000, state: 'revoked' },
      echoSourceId: 'src-m',
      epoch: 1,
      text: 'X@1 已撤回',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=31',
      contextEvidence: { key: 'parent.x', from: nowMs - 5_000, state: 'active' },
      echoSourceId: 'src-m',
      epoch: 2,
      text: 'X@2 有效更正',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=32',
      contextEvidence: { key: 'child.unversioned', from: nowMs - 2_000, state: 'active', parents: ['parent.x'] },
      echoSourceId: 'src-m',
      epoch: 5,
      text: '未指定父版本的摘要不得复活已撤回 X@1',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=33',
      contextEvidence: { key: 'child.versioned', from: nowMs - 2_000, state: 'active', parents: [{ key: 'parent.x', epoch: 2 }] },
      echoSourceId: 'src-m',
      epoch: 5,
      text: '显式绑定 X@2 的摘要保留',
    },
  ], { nowMs });
  assert.deepEqual(mixedRes.items.map((x) => x.ptr), ['log:s1#seq=31', 'log:s1#seq=33']);

  // NEW-01 originRootId isolation: rev-1 retired, rev-2 valid correction survives,
  // rev-5 unversioned derived summary pointing at originRootId is vetoed WITHOUT poisoning rev-2!
  const originRes = await gate.apply([
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=40',
      contextEvidence: { key: 'origin.target', from: nowMs - 10_000, state: 'revoked' },
      echoSourceId: 'src-o',
      epoch: 1,
      text: 'target@1 已撤回',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=41',
      contextEvidence: { key: 'origin.target', from: nowMs - 5_000, state: 'active' },
      echoSourceId: 'src-o',
      epoch: 2,
      text: 'target@2 有效更正必须存活',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=42',
      originRootId: 'origin.target',
      isDerivedSummary: true,
      contextEvidence: { key: 'origin.target.summary', from: nowMs - 1_000, state: 'active' },
      echoSourceId: 'src-o',
      epoch: 5,
      text: 'rev-5 未绑定版本的摘要不得回写污染 rev-2',
    },
  ], { nowMs });
  assert.deepEqual(originRes.items.map((x) => x.ptr), ['log:s1#seq=41']);

  // NEW-01 same-key originRootId isolation (key === originRootId at higher epoch=5):
  // MUST keep rev-2 valid correction in BOTH normal AND degraded evaluation paths!
  const sameKeyOriginItems = [
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=50',
      contextEvidence: { key: 'shared.origin', from: nowMs - 10_000, state: 'revoked' },
      echoSourceId: 'src-sk',
      epoch: 1,
      text: 'shared@1 已撤回',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=51',
      contextEvidence: { key: 'shared.origin', from: nowMs - 5_000, state: 'active' },
      echoSourceId: 'src-sk',
      epoch: 2,
      text: 'shared@2 有效更正必须存活',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=52',
      originRootId: 'shared.origin',
      isDerivedSummary: true,
      contextEvidence: { key: 'shared.origin', from: nowMs - 1_000, state: 'active' },
      echoSourceId: 'src-sk',
      epoch: 5,
      text: 'rev-5 同键派生摘要不得污染 rev-2',
    },
    {
      kind: 'context_evidence',
      ptr: 'log:s1#seq=53',
      contextEvidence: { key: 'shared.grandchild', from: nowMs - 500, state: 'active', parents: [{ key: 'shared.origin', epoch: 5 }] },
      echoSourceId: 'src-sk',
      epoch: 6,
      text: 'rev-6 显式引用被否决的 derived epoch 5 必须被拦截',
    },
  ];
  const normalSameKey = await gate.apply(sameKeyOriginItems, { nowMs });
  assert.deepEqual(normalSameKey.items.map((x) => x.ptr), ['log:s1#seq=51'], 'normal path must keep only rev-2 (veto rev-5 and rev-6)');
  const degradedGate = createDecisionGate({
    mode: 'live-guarded',
    nowFn: () => nowMs,
    failureThreshold: 1,
    kernelEvaluate: async () => ({ ok: false, error: 'REBUILD_REQUIRED' }),
  });
  const degradedSameKey = await degradedGate.apply(sameKeyOriginItems, { nowMs });
  assert.equal(degradedSameKey.diagnostics.degraded, true);
  assert.deepEqual(degradedSameKey.items.map((x) => x.ptr), ['log:s1#seq=51'], 'degraded path must keep only rev-2 (veto rev-5 and rev-6)');
});

test('1e. P2-02: crag OOV relief refuses unattributed fragments missing echoSourceId', () => {
  const mk = (src, seq, text, rawScore) => ({
    key: `k:${src || 'empty'}:${seq}`,
    ptr: `log:s1#seq=${seq}`,
    echoSourceId: src,
    channels: ['vector'],
    rawScore,
    vectorScore: rawScore,
    score: rawScore,
    text,
    overlap: { lexicalCoverage: 0.16, weightedLexicalCoverage: 0.16, onlyGenericHits: false, exactSymbolCoverage: 0 },
  });
  // Individual docs each cover <35% of domainTerms (so baseOovLock triggers),
  // while their union across Top-6 covers >=45% (would trigger relief ONLY if sourceIds are non-empty & matching).
  const q = '星海迁移 容灾切换 演练结论 灰测节点 回滚预案';
  const missingSrc = evaluateCragGate({
    query: q,
    candidates: [
      mk('', 1, '星海迁移 概要', 0.62),
      mk('', 2, '容灾切换 步骤', 0.59),
      mk('', 3, '演练结论 归档', 0.57),
      mk('', 4, '灰测节点 观察', 0.55),
    ],
  });
  assert.equal(missingSrc.locks.oovLock, true, 'empty echoSourceId must NEVER unlock OOV refusal lock');
  const matchingSrc = evaluateCragGate({
    query: q,
    candidates: [
      mk('src-ok', 1, '星海迁移 概要', 0.62),
      mk('src-ok', 2, '容灾切换 步骤', 0.59),
      mk('src-ok', 3, '演练结论 归档', 0.57),
      mk('src-ok', 4, '灰测节点 观察', 0.55),
    ],
  });
  assert.equal(matchingSrc.locks.oovLock, false, 'matching non-empty echoSourceId union may unlock OOV lock');
});

test('2a. r2front Theorem B: interval-window truncation budget check', () => {
  const ok = checkIntervalWindowBudget({
    totalFrames: 100,
    windowStart: 20,
    windowEnd: 80,
    maxBudget: 64,
    requiredOriginSeqs: [20, 45, 79],
  });
  assert.equal(ok.ok, true);
  assert.equal(ok.windowSize, 60);

  const overBudget = checkIntervalWindowBudget({
    totalFrames: 100,
    windowStart: 0,
    windowEnd: 90,
    maxBudget: 64,
    requiredOriginSeqs: [10],
  });
  assert.equal(overBudget.ok, false);
  assert.equal(overBudget.code, 'INTERVAL_WINDOW_BUDGET_VIOLATION');

  const truncated = checkIntervalWindowBudget({
    totalFrames: 100,
    windowStart: 30,
    windowEnd: 80,
    maxBudget: 64,
    requiredOriginSeqs: [12, 40, 85],
  });
  assert.equal(truncated.ok, false);
  assert.equal(truncated.code, 'ORIGIN_TRUNCATED_OUTSIDE_WINDOW');
  assert.deepEqual(truncated.truncatedSeqs, [12, 85]);
});

test('2b. physically separate mute / pause_search / revoke_read and align ledger.enabled=false', () => {
  assert.equal(isLedgerActive(false), false);
  assert.equal(isLedgerActive({ enabled: false }), false);
  assert.equal(isLedgerActive({ ledger: { enabled: false } }), false);
  assert.equal(isLedgerActive({ ledger: { enabled: true } }), true);
  assert.equal(isLedgerActive({}), true);

  const s0 = createControlChannelState({ epoch: 5, permitId: 'perm-1' });
  const sMute = applyControlAction(s0, 'mute');
  assert.equal(sMute.muted, true);
  assert.equal(sMute.searchPaused, false);
  assert.equal(sMute.readRevoked, false);
  assert.equal(sMute.epoch, 5);
  assert.equal(sMute.permitId, 'perm-1');

  const sPause = applyControlAction(sMute, 'pause_search');
  assert.equal(sPause.muted, true);
  assert.equal(sPause.searchPaused, true);
  assert.equal(sPause.readRevoked, false);
  assert.equal(sPause.epoch, 5);
  assert.equal(sPause.permitId, 'perm-1');

  const sRevoke = applyControlAction(sPause, 'revoke_read', { revokedScopeId: 'scope-x' });
  assert.equal(sRevoke.readRevoked, true);
  assert.equal(sRevoke.epoch, 6, 'revoke_read must bump epoch');
  assert.equal(sRevoke.permitId, null, 'revoke_read must invalidate permit');
  assert.deepEqual(sRevoke.revokedScopes, ['scope-x']);
});

test('2c. evidenceCue rejects interrogative sentences while preserving affirmative transitions', () => {
  assert.equal(evidenceCue('取消了吗？').transition, 'none');
  assert.equal(evidenceCue('撤回了吗？').transition, 'none');
  assert.equal(evidenceCue('是不是废弃了？').transition, 'none');
  assert.equal(evidenceCue('门禁安排是否已经改为周三？').transition, 'none');
  assert.equal(evidenceCue('Was the reservation cancelled?').transition, 'none');
  assert.equal(evidenceCue('Is it revoked?').transition, 'none');

  // Affirmative transitions unchanged (including English declarative!)
  assert.deepEqual(evidenceCue('门禁停用是因为水泵检修。'), { attribution: 'attributed', transition: 'none' });
  assert.equal(evidenceCue('我撤回门禁停用的安排。').transition, 'withdraw');
  assert.equal(evidenceCue('门禁停用时间改为周三。').transition, 'revise');
  assert.equal(evidenceCue('The order is cancelled.').transition, 'withdraw');
  assert.equal(evidenceCue('The grant was revoked.').transition, 'withdraw');
  assert.equal(evidenceCue('The plan changed to Wednesday.').transition, 'revise');
});

test('3. planContinuation: blocks generic/ticket-ID hijacking and protects slot0 & slot12', () => {
  const verify = () => 'ws-main';
  const makeItem = (i, session, text) => ({
    kind: 'echo_word',
    role: 'user',
    echoSourceId: 'src-1',
    session,
    wordOrd: i + 1,
    seq: i + 1,
    ptr: `log:${session}#seq=${i + 1}`,
    text,
  });

  // Unrelated ticket T-999 shares only generic words across two sessions, while primary subject is 星海数据库迁移
  const items = [];
  for (let i = 0; i < 16; i += 1) {
    items.push(makeItem(i, `s${i}`, i === 0
      ? '继续讨论星海数据库迁移的方案安排'
      : i === 12
        ? '项目第十二节点槽位 槽位十二 重要确认记录'
        : `一般方案讨论记录 进度更新 T-999 第${i}条`));
  }
  items[14] = makeItem(14, 's14', '方案更新进度跟进 T-999 调整');
  items[15] = makeItem(15, 's15', '方案更新进度跟进 T-999 完成');

  const res = planContinuation('接着跟进星海数据库迁移和槽位十二目前的方案', items, {
    limit: 13,
    verify,
  });
  assert.equal(res.items[0].ptr, items[0].ptr, 'slot0 must remain protected');
  assert.equal(res.items[12].ptr, items[12].ptr, 'slot12 must remain protected');
  assert.equal(res.summary.changed, false, 'generic template words + unrelated ticket ID must not hijack');
});

test('4. echo-kernel exposes decisionGate diagnostics and default ERB1=false', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-gate-kernel-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const kernel = createEchoMemoryKernel({
    dataDir: dir,
    metaDbPath: path.join(dir, 'meta.sqlite'),
    config: { echo: { decisionGate: { mode: 'shadow' } } },
  });
  t.after(() => kernel.close());
  assert.equal(kernel.decisionGateMode, 'shadow');
  assert.equal(kernel.erb1Enabled, false);
  const st = kernel.getDecisionGateStats();
  assert.equal(st.mode, 'shadow');
  assert.equal(st.erb1Enabled, false);
  assert.equal(st.circuitOpen, false);
});

test('5a. P1-03: cache-eligible live-guarded recall bypasses dedup cache on permit toggle', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-p103-cache-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const db = new DatabaseSync(':memory:');
  t.after(() => db.close());
  migrate(db);
  const now = '2027-01-01T00:00:00.000Z';
  db.prepare(`
    INSERT INTO echo_index_sources
    (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
     words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
  `).run('src-rt', '/synthetic', 'echo-index/1', 'log', 1, 'committed', 1, '{}', 1, 0, 0, 'a'.repeat(64), 100, now, now, 'test');
  const txt = '星海数据库迁移端口已确认为 7310';
  db.prepare(`
    INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
  `).run('src-rt', 0, 1, now, 's1', 'default', 1, 1, 'log', 'user', 'say', txt.length, 0, txt, 'b'.repeat(64), 'dialogue');
  db.prepare(`
    INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq)
    VALUES (?,?,?,?,?,?)
  `).run(buildSearchText(txt).searchText, txt, 'src-rt', 0, 's1', 1);
  const moInfo = db.prepare(`
    INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user)
    VALUES (?,?,?,?,?,?,?,?)
  `).run(now, 'fact', '星海数据库迁移已批准使用 7310 端口', 'owner', 's1', 'log:s1#seq=1', null, 1);
  const moPtr = `墨:${Number(moInfo.lastInsertRowid)}`;

  let allowMo = true;
  const kernel = createEchoMemoryKernel({
    dataDir: dir,
    db,
    enableVector: false,
    config: { echo: { decisionGate: { mode: 'live-guarded' } } },
    decisionGate: { mode: 'live-guarded', permit: (item) => (allowMo ? true : item.ptr !== moPtr) },
  });
  t.after(() => kernel.close());

  // No pagedOutPtrs: cache-eligible recall in normal mode!
  const r1 = await kernel.recall({ sessionId: 's1', query: '星海数据库迁移 7310 端口', enableVector: false, limit: 6 });
  assert.equal(r1.ok, true);
  assert.equal(r1.cacheHit ?? false, false);
  assert.ok(r1.results.some((x) => x.ptr === moPtr), 'first recall allows permitted mo_ledger item');
  assert.equal(r1.results.find((x) => x.ptr === moPtr)?.structuredEvidence, true, 'fusion.mjs must tag mo_ledger with hard-lane structuredEvidence');

  allowMo = false;
  const r2 = await kernel.recall({ sessionId: 's1', query: '星海数据库迁移 7310 端口', enableVector: false, limit: 6 });
  assert.equal(r2.cacheHit ?? false, false, 'live-guarded recall must bypass dedup cache even without pagedOutPtrs');
  assert.ok(!r2.results.some((x) => x.ptr === moPtr), 'newly denied mo_ledger item must be excluded immediately');
});

test('5b. P1-03: stagedPageIns exclusion is source-qualified (same ptr across two sources) and logs ECHO_DECISION_VETOED', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-p103-stage-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const db = new DatabaseSync(':memory:');
  t.after(() => db.close());
  migrate(db);
  const now = '2027-01-01T00:00:00.000Z';
  const insSrc = db.prepare(`
    INSERT INTO echo_index_sources
    (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
     words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
  `);
  const insWord = db.prepare(`
    INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
    VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
  `);
  const insFts = db.prepare(`
    INSERT INTO echo_words_fts (search_text, raw_text, echo_source_id, word_ord, session, seq)
    VALUES (?,?,?,?,?,?)
  `);
  for (const [srcId, body] of [
    ['src-a', '星海集群切换端口 7310 主站记录'],
    ['src-b', '星海集群切换端口 7310 备站记录'],
  ]) {
    insSrc.run(srcId, `/synthetic/${srcId}`, 'echo-index/1', 'log', 1, 'committed', 1, '{}', 1, 0, 0, 'c'.repeat(64), 100, now, now, 'test');
    insWord.run(srcId, 0, 1, now, 's1', 'default', 1, 1, 'log', 'user', 'say', body.length, 0, body, 'd'.repeat(64), 'dialogue');
    insFts.run(buildSearchText(body).searchText, body, srcId, 0, 's1', 1);
  }

  let denySrcA = false;
  const kernel = createEchoMemoryKernel({
    dataDir: dir,
    db,
    enableVector: false,
    config: { echo: { decisionGate: { mode: 'live-guarded' } } },
    decisionGate: {
      mode: 'live-guarded',
      permit: (item) => !(denySrcA && (item.echoSourceId === 'src-a' || item.sourceId === 'src-a')),
    },
  });
  t.after(() => kernel.close());

  // Positive pre-denial staging: BOTH src-a and src-b share log:s1#seq=1 and are staged!
  const r1 = await kernel.recall({
    sessionId: 's1',
    query: '星海集群切换端口 7310',
    enableVector: false,
    pagedOutPtrs: ['log:s1#seq=1'],
    limit: 6,
  });
  assert.ok(r1.stagedPageIns.some((sp) => sp.ptr === 'log:s1#seq=1' && sp.sourceId === 'src-a'), 'src-a must be staged before denial');
  assert.ok(r1.stagedPageIns.some((sp) => sp.ptr === 'log:s1#seq=1' && sp.sourceId === 'src-b'), 'src-b must be staged before denial');

  // Deny ONLY src-a: src-a MUST be dropped with ECHO_DECISION_VETOED while src-b survives!
  denySrcA = true;
  const r2 = await kernel.recall({
    sessionId: 's1',
    query: '星海集群切换端口 7310',
    enableVector: false,
    pagedOutPtrs: ['log:s1#seq=1'],
    limit: 6,
  });
  assert.ok(!r2.stagedPageIns.some((sp) => sp.ptr === 'log:s1#seq=1' && sp.sourceId === 'src-a'), 'denied src-a staged page must be removed');
  assert.ok(r2.stagedPageIns.some((sp) => sp.ptr === 'log:s1#seq=1' && sp.sourceId === 'src-b'), 'permitted src-b with identical ptr must survive');
  assert.ok(r2.rejectedColdPageIns.some((r) => r.ptr === 'log:s1#seq=1' && r.sourceId === 'src-a' && r.code === 'ECHO_DECISION_VETOED'), 'src-a drop must record ECHO_DECISION_VETOED');
});
