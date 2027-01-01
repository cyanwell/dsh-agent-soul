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

test('1c. echo-decision-bridge: circuit-breaker trips on timeoutMs, REBUILD_REQUIRED & invalid snapshot', async () => {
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
  ];

  // Timeout fallback
  const timeoutGate = createDecisionGate({
    mode: 'live-guarded',
    timeoutMs: 20,
    failureThreshold: 1,
    cooldownMs: 5000,
    kernelEvaluate: () => new Promise(() => {}), // never resolves
  });
  const rTimeout = await timeoutGate.apply(sample);
  assert.equal(rTimeout.diagnostics.degraded, true);
  assert.equal(rTimeout.diagnostics.fallback, 'normal-recall');
  assert.equal(rTimeout.diagnostics.reason, 'DECISION_TIMEOUT');
  assert.equal(rTimeout.items.length, 1, 'timeout must fall back gracefully to normal recall');

  // Subsequent call hits open circuit immediately
  const rOpen = await timeoutGate.apply(sample);
  assert.equal(rOpen.diagnostics.reason, 'CIRCUIT_OPEN');
  assert.equal(rOpen.items.length, 1);

  // REBUILD_REQUIRED trips breaker immediately
  const rebuildGate = createDecisionGate({
    mode: 'live-guarded',
    failureThreshold: 3,
    kernelEvaluate: async () => ({ ok: false, error: 'REBUILD_REQUIRED' }),
  });
  const rRebuild = await rebuildGate.apply(sample);
  assert.equal(rRebuild.diagnostics.degraded, true);
  assert.equal(rRebuild.diagnostics.reason, 'REBUILD_REQUIRED');
  assert.equal(rebuildGate.stats().circuitOpen, true);

  // Invalid snapshot (thrown inside kernelEvaluate) falls back cleanly
  const badSnapGate = createDecisionGate({
    mode: 'live-guarded',
    failureThreshold: 2,
    kernelEvaluate: async () => { throw Object.assign(new Error('bad book'), { code: 'INVALID_SNAPSHOT' }); },
  });
  const rBad = await badSnapGate.apply(sample);
  assert.equal(rBad.diagnostics.degraded, true);
  assert.equal(rBad.diagnostics.reason, 'INVALID_SNAPSHOT');
  assert.equal(rBad.items.length, 1);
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
