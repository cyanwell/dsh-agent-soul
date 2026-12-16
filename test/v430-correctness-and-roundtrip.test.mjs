// test/v430-correctness-and-roundtrip.test.mjs
// AgentSoul v4.3 Campaign 2 永久回归测试：
//   1. 漏洞 1：统一来源限定身份谓词（normalizeScope / sameSupersessionScope / resolveScopedAlias）
//   2. 漏洞 2：四时间双时态解析（visibleAt / resolveBitemporal）+ Tarjan SCC 环隔离 + 默认主线严格拓扑序
//   3. 漏洞 3：ECHO × 换气单一代际预算账户 + 800 vs pageCap=100 + INFEASIBLE 证书 + contentEpoch + 4 步 Round-Trip + 抖动诊断
//   4. v3 换气常青退路契约锁死（repeatRatio 仅诊断量 / PURGEABLE_TYPES 仅含 tool_result）

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';

import {
  normalizeScope,
  sameSupersessionScope,
  resolveScopedAlias,
  analyzeSupersessionScc,
  buildExactSupersedeEdges,
  signedEdgeRerank,
  linearizeExactSupersessionOrder,
} from '../src/db/echo-signed-rerank.mjs';
import {
  BITEMPORAL_STATES,
  visibleAt,
  resolveBitemporal,
} from '../src/db/echo-temporal.mjs';
import {
  BUDGET_ERROR_CODES,
  arbitrateTurnBudget,
  createTurnBudgetGeneration,
  settleTurnBudgetGeneration,
} from '../src/vctx/budget-arbiter.mjs';
import {
  makeBoundCorpusPagePtr,
  parseBoundPtr,
  createPtrResolutionRecord,
  verifyPtrEpochBinding,
  computePtrContentHash,
  tryParseCorpusPtr,
} from '../src/vctx/corpus-ptr.mjs';
import {
  assembleSixSlotMessages,
  prepareHarnessContext,
} from '../src/agent/context-manager.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  extractPagedOutContract,
  createPagedOutRegistry,
} from '../src/memory/huanqi/working-set.mjs';
import { compileCcpContext } from '../src/memory/huanqi/context-compiler.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import {
  repeatRatio,
  containment,
  grams,
  trailingCycle,
  periodicTailSpan,
  HuanqiDetector,
} from '../src/organs/huanqi.mjs';
import {
  PURGEABLE_TYPES,
  analyzeContext,
} from '../src/organs/huanqi-llm.mjs';

function makeTmpDir(t, prefix = 'as-v430-c2-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => {
    try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore Windows handle release race */ }
  });
  return dir;
}

// ============================================================================
// 1. 漏洞 1：统一来源限定身份谓词（fail-closed）
// ============================================================================

test('1a. normalizeScope / sameSupersessionScope / resolveScopedAlias 统一 fail-closed 契约', () => {
  assert.equal(normalizeScope(null), null);
  assert.equal(normalizeScope({}), null);
  assert.equal(normalizeScope({ echoSourceId: '   ' }), null);
  assert.equal(normalizeScope({ echoSourceId: 'Src-Alpha ' }), 'src-alpha');
  assert.equal(normalizeScope({ sourceId: 'SRC-BETA' }), 'src-beta');
  assert.equal(normalizeScope({ relationScopeId: 'Scope-Gamma' }), 'scope-gamma');

  // sameSupersessionScope: 来源缺失、跨来源、边端点声明不符一律返回 false
  assert.equal(sameSupersessionScope(null, { echoSourceId: 's1' }, { echoSourceId: 's1' }), true);
  assert.equal(sameSupersessionScope({ sourceId: 's1' }, { echoSourceId: 's1' }, { echoSourceId: 's1' }), true);
  assert.equal(sameSupersessionScope(null, { id: 'n' }, { id: 'o' }), false, '双端缺失来源必须拒收');
  assert.equal(sameSupersessionScope(null, { echoSourceId: 's1' }, { id: 'o' }), false, '旧端缺失来源必须拒收');
  assert.equal(sameSupersessionScope(null, { id: 'n' }, { echoSourceId: 's1' }), false, '新端缺失来源必须拒收');
  assert.equal(sameSupersessionScope(null, { echoSourceId: 's1' }, { echoSourceId: 's2' }), false, '跨来源必须拒收');
  assert.equal(sameSupersessionScope({ sourceId: 's2' }, { echoSourceId: 's1' }, { echoSourceId: 's1' }), false, '边来源不匹配必须拒收');
  assert.equal(sameSupersessionScope({ oldEchoSourceId: 's2' }, { echoSourceId: 's1' }, { echoSourceId: 's1' }), false);
  assert.equal(sameSupersessionScope({ newEchoSourceId: 's2' }, { echoSourceId: 's1' }, { echoSourceId: 's1' }), false);

  // resolveScopedAlias: 缺失来源 -> missing_scope；单命中 -> ok；多命中 -> ambiguous；零命中 -> not_found
  const idx = new Map([
    ['s1\u0000doc-1', [0]],
    ['s1\u0000dup-1', [1, 2]],
    ['s2\u0000doc-1', [3]],
  ]);
  assert.deepEqual(resolveScopedAlias('doc-1', null, idx), { status: 'missing_scope' });
  assert.deepEqual(resolveScopedAlias('doc-1', '', idx), { status: 'missing_scope' });
  assert.deepEqual(resolveScopedAlias('doc-1', 'S1', idx), { status: 'ok', candidate: 0 });
  assert.deepEqual(resolveScopedAlias('dup-1', 's1', idx), { status: 'ambiguous' });
  assert.deepEqual(resolveScopedAlias('missing', 's1', idx), { status: 'not_found' });
});

test('1b. 反例 1：单一非空来源与来源缺失候选混合、跨来源、多重命中全部拒收为废止边，且保留普通证据', () => {
  // 混合池：一个有来源 src-a，一个缺失来源，共享同一指针与 ID
  const mixedCandidates = [
    { id: 'shared-id', echoSourceId: 'src-a', ptr: 'v4log:sess#seq=5', baseScore: 0.90 },
    { id: 'shared-id', ptr: 'v4log:sess#seq=5', baseScore: 0.88 }, // 缺失来源
    { id: 'newer-unscoped', ptr: 'v4log:sess#seq=9', baseScore: 0.60, supersedesId: 'shared-id', supersedesPtr: 'v4log:sess#seq=5' },
    { id: 'newer-cross', echoSourceId: 'src-b', ptr: 'v4log:sess#seq=10', baseScore: 0.65, supersedesId: 'shared-id', supersedesPtr: 'v4log:sess#seq=5' },
  ];
  const diag = {};
  const edges = buildExactSupersedeEdges(mixedCandidates, null, { diagnostics: diag });
  assert.equal(edges.length, 0, '来源缺失与跨来源别名不得构造任何废止边');
  assert.ok(diag.skippedMissingScope >= 1);

  // 即使通过 supersededMap 传入无 oldEchoSourceId 的记录，混合池也绝不能命中 src-a 或来源缺失候选
  const mapDiag = {};
  const mapEdges = buildExactSupersedeEdges(
    [
      { id: 'mo-new', rowId: 20, kind: 'mo_ledger', baseScore: 0.7 },
      { id: 'word-a', kind: 'echo_word', echoSourceId: 'src-a', ptr: 'v4log:sess#seq=5', baseScore: 0.9 },
      { id: 'word-missing', kind: 'echo_word', ptr: 'v4log:sess#seq=5', baseScore: 0.88 },
    ],
    new Map([[10, { supersededBy: 20, oldRef: 'v4log:sess#seq=5' }]]),
    { diagnostics: mapDiag },
  );
  assert.equal(mapEdges.length, 0, '混合池中缺失 oldEchoSourceId 不得穿透匹配单来源或无来源候选');
  assert.ok(mapDiag.skippedMissingScope >= 1);

  // 同源多重命中（ambiguous）同样拒收
  const dupScopeCands = [
    { id: 'dup', echoSourceId: 'src-a', ptr: 'v4log:s#seq=1', baseScore: 0.9 },
    { id: 'dup', echoSourceId: 'src-a', ptr: 'v4log:s#seq=1', baseScore: 0.85 },
    { id: 'new', echoSourceId: 'src-a', ptr: 'v4log:s#seq=2', baseScore: 0.7, supersedesId: 'dup', supersedesPtr: 'v4log:s#seq=1' },
  ];
  assert.equal(buildExactSupersedeEdges(dupScopeCands).length, 0, '同源别名多重命中必须 fail-closed 拒收');

  // linearizeExactSupersessionOrder 同样对整数索引与别名端点的来源缺失/跨来源/多重命中 fail-closed，但保留全部普通候选
  const linRes = linearizeExactSupersessionOrder(mixedCandidates, [
    { newIdx: 2, oldIdx: 0, kind: 'supersedes' }, // newIdx 缺失来源
    { newIdx: 0, oldIdx: 1, kind: 'supersedes' }, // oldIdx 缺失来源
    { newIdx: 3, oldIdx: 0, kind: 'supersedes' }, // 跨来源 src-b -> src-a
    { newId: 'newer-unscoped', oldId: 'shared-id', kind: 'supersedes' }, // 无来源别名
  ]);
  assert.equal(linRes.appliedEdges.length, 0);
  assert.equal(linRes.items.length, mixedCandidates.length, '来源缺失候选仍须作为普通证据完整保留');
  assert.ok(linRes.stats.skippedMissingScope >= 2);
  assert.ok(linRes.stats.skippedCrossSource >= 1);
});

// ============================================================================
// 2. 漏洞 2：四时间双时态解析 + Tarjan SCC 环隔离 + 默认主线严格拓扑序
// ============================================================================

test('2a. visibleAt 与 resolveBitemporal 四时间切片：(v, tau, g)、三态返回与 utteredAt 不替代 eventTime/knownAt', () => {
  const T_JAN1 = Date.UTC(2025, 0, 1);
  const T_FEB1 = Date.UTC(2025, 1, 1);
  const T_MAR1 = Date.UTC(2025, 2, 1);
  const T_APR1 = Date.UTC(2025, 3, 1);

  // 左闭右开 [validFrom, validUntil) 与 utteredAt 独立性
  const row = {
    id: 'fact-1',
    echoSourceId: 'src-1',
    validFrom: T_FEB1,
    validUntil: T_MAR1,
    utteredAt: T_JAN1, // 早于 validFrom 与 knownAt，绝不可替代二者！
    knownAt: T_FEB1,
    governanceVersion: 2,
  };
  assert.equal(visibleAt(row, { validAt: T_JAN1, knownAt: T_APR1, governanceVersion: 5 }), false, 'utteredAt 不得替代 validFrom');
  assert.equal(visibleAt(row, { validAt: T_FEB1, knownAt: T_JAN1, governanceVersion: 5 }), false, 'utteredAt 不得替代 knownAt');
  assert.equal(visibleAt(row, { validAt: T_FEB1, knownAt: T_FEB1, governanceVersion: 1 }), false, 'governanceVersion=2 不可见于 g=1');
  assert.equal(visibleAt(row, { validAt: T_MAR1, knownAt: T_APR1, governanceVersion: 5 }), false, 'validUntil 右开边界不可见');
  assert.equal(visibleAt(row, { validAt: T_FEB1, knownAt: T_FEB1, governanceVersion: 2 }), true);

  // 状态 1: ABSTAIN_NO_EVIDENCE
  const abstain = resolveBitemporal([row], [], { validAt: T_JAN1, knownAt: T_APR1, governanceVersion: 5 });
  assert.equal(abstain.state, BITEMPORAL_STATES.ABSTAIN_NO_EVIDENCE);
  assert.equal(abstain.evidence.length, 0);
  assert.equal(abstain.conflicts.length, 0);

  // 状态 2 & 3: 互斥主张 + 按 (tau, g) 与同源边决定是否唯一解决
  const claimOld = {
    id: 'port-old',
    ptr: 'v4log:s#seq=1',
    echoSourceId: 'src-1',
    claimKey: 'gateway.port',
    claimValue: '7300',
    validFrom: T_JAN1,
    validUntil: T_APR1,
    utteredAt: T_JAN1,
    knownAt: T_JAN1,
    governanceVersion: 1,
  };
  const claimNew = {
    id: 'port-new',
    ptr: 'v4log:s#seq=2',
    echoSourceId: 'src-1',
    claimKey: 'gateway.port',
    claimValue: '7310',
    validFrom: T_JAN1,
    validUntil: T_APR1,
    utteredAt: T_FEB1,
    knownAt: T_FEB1,
    governanceVersion: 1,
  };
  const edgeSameSrcV2 = {
    newId: 'port-new',
    oldId: 'port-old',
    sourceId: 'src-1',
    kind: 'supersedes',
    validFrom: T_JAN1,
    validUntil: T_APR1,
    knownAt: T_MAR1,
    governanceVersion: 2,
  };
  const edgeCrossSrc = {
    newId: 'port-new',
    oldId: 'port-old',
    sourceId: 'src-other',
    kind: 'supersedes',
    validFrom: T_JAN1,
    validUntil: T_APR1,
    knownAt: T_FEB1,
    governanceVersion: 1,
  };

  // 在 tau=FEB1（废止边尚未获知）或仅有跨源边时 -> CONFLICT_UNRESOLVED
  const unresolvedByTau = resolveBitemporal([claimOld, claimNew], [edgeSameSrcV2, edgeCrossSrc], {
    validAt: T_FEB1,
    knownAt: T_FEB1,
    governanceVersion: 2,
  });
  assert.equal(unresolvedByTau.state, BITEMPORAL_STATES.CONFLICT_UNRESOLVED);
  assert.equal(unresolvedByTau.conflicts.length, 1);
  assert.equal(unresolvedByTau.conflicts[0].items.length, 2);
  assert.equal(unresolvedByTau.conflicts[0].items[0].ptr, 'v4log:s#seq=1');

  // 在 tau=MAR1 但 governanceVersion=1（废止边属于 g=2）时 -> 仍为 CONFLICT_UNRESOLVED
  const unresolvedByGov = resolveBitemporal([claimOld, claimNew], [edgeSameSrcV2], {
    validAt: T_FEB1,
    knownAt: T_MAR1,
    governanceVersion: 1,
  });
  assert.equal(unresolvedByGov.state, BITEMPORAL_STATES.CONFLICT_UNRESOLVED);

  // 在 tau=MAR1 且 governanceVersion=2 -> 废止边可见且同源唯一解决 -> EVIDENCE_RESOLVED（仅留 port-new）
  const resolved = resolveBitemporal([claimOld, claimNew], [edgeSameSrcV2], {
    validAt: T_FEB1,
    knownAt: T_MAR1,
    governanceVersion: 2,
  });
  assert.equal(resolved.state, BITEMPORAL_STATES.EVIDENCE_RESOLVED);
  assert.deepEqual(resolved.evidence.map((e) => e.id), ['port-new']);
  assert.equal(resolved.conflicts.length, 0);
});

test('2b. 反例 2：Tarjan SCC 局部环隔离（不清空整图）+ signedEdgeRerank 默认主线严格拓扑序（0.1 对 1.0 不改 evidenceScore）', () => {
  // 混合图：2-node 冲突环 {A <-> B} + 自环 {S -> S} + 无环合法废止边 {C(0.1) -> D(1.0)}
  const cands = [
    { id: 'cyc-a', echoSourceId: 's1', baseScore: 0.90, rankScore: 0.90, evidenceScore: 0.90 },
    { id: 'cyc-b', echoSourceId: 's1', baseScore: 0.85, rankScore: 0.85, evidenceScore: 0.85 },
    { id: 'self-s', echoSourceId: 's1', baseScore: 0.50, rankScore: 0.50, evidenceScore: 0.50 },
    { id: 'new-weak', echoSourceId: 's1', baseScore: 0.10, rankScore: 0.10, evidenceScore: 0.10 },
    { id: 'old-strong', echoSourceId: 's1', baseScore: 1.00, rankScore: 1.00, evidenceScore: 1.00 },
  ];

  // 1) linearizeExactSupersessionOrder：仅剥离环内边，绝不清空 {new-weak -> old-strong}
  const lin = linearizeExactSupersessionOrder(cands, [
    { newId: 'cyc-a', oldId: 'cyc-b', sourceId: 's1', kind: 'supersedes' },
    { newId: 'cyc-b', oldId: 'cyc-a', sourceId: 's1', kind: 'supersedes' },
    { newId: 'self-s', oldId: 'self-s', sourceId: 's1', kind: 'supersedes' },
    { newId: 'new-weak', oldId: 'old-strong', sourceId: 's1', kind: 'supersedes' },
  ]);
  assert.equal(lin.cycleBroken, true);
  assert.equal(lin.unresolvedConflictCycles.length, 2, '应精确识别 2 个含环 SCC（2-cycle 与 self-loop）');
  assert.equal(lin.appliedEdges.length, 1, '无环合法边 new-weak -> old-strong 绝不可被整图回退清空');
  const linIds = lin.items.map((x) => x.id);
  assert.ok(linIds.indexOf('new-weak') < linIds.indexOf('old-strong'), `合法无环边必须严格生效，实际=${linIds}`);
  assert.equal(lin.items.find((x) => x.id === 'new-weak').evidenceScore, 0.10, 'evidenceScore 绝不被覆盖');
  assert.equal(lin.items.find((x) => x.id === 'old-strong').evidenceScore, 1.00, 'evidenceScore 绝不被覆盖');

  // 2) signedEdgeRerank 默认主线：即使 0.1 对 1.0 且含不相交环，也严格拓扑排序且不改 evidenceScore
  const edges = [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 0.8, echoSourceId: 's1' },
    { fromIdx: 1, toIdx: 0, polarity: -1, weight: 0.8, echoSourceId: 's1' },
    { fromIdx: 3, toIdx: 4, polarity: -1, weight: 0.01, echoSourceId: 's1' }, // 0.1 vs 1.0 极弱边！
  ];
  const srDefault = signedEdgeRerank(cands, edges);
  const defIds = srDefault.items.map((x) => x.id);
  assert.ok(defIds.indexOf('new-weak') < defIds.indexOf('old-strong'), `默认主线 0.1 必须排在 1.0 之前，实际=${defIds}`);
  assert.strictEqual(srDefault.evidenceScores[3], 0.10, '原始 evidenceScore=0.10 必须原样冻结');
  assert.strictEqual(srDefault.evidenceScores[4], 1.00, '原始 evidenceScore=1.00 必须原样冻结');
  assert.equal(srDefault.stats.topologicalOrderApplied, true);
  assert.equal(srDefault.stats.unresolvedConflictCycles.length, 1);
  assert.equal(srDefault.stats.cycleEdgesSkipped, 2);

  // 即使关闭分数投影（enforceDominance: false），默认主线末尾终态拓扑序依然保证 new-weak 在 old-strong 前！
  const srNoProj = signedEdgeRerank(cands, edges, { enforceDominance: false });
  const noProjIds = srNoProj.items.map((x) => x.id);
  assert.ok(noProjIds.indexOf('new-weak') < noProjIds.indexOf('old-strong'), `即使关闭分数投影，主线拓扑序也必须保序，实际=${noProjIds}`);
  assert.strictEqual(srNoProj.evidenceScores[3], 0.10);
  assert.strictEqual(srNoProj.evidenceScores[4], 1.00);

  // analyzeSupersessionScc 直接导出可用
  const sccDirect = analyzeSupersessionScc(3, [{ newIdx: 0, oldIdx: 1 }, { newIdx: 1, oldIdx: 0 }, { newIdx: 2, oldIdx: 1 }]);
  assert.equal(sccDirect.cyclicEdges.length, 2);
  assert.equal(sccDirect.acyclicEdges.length, 1);
});

// ============================================================================
// 3. 漏洞 3：单一代际预算账户 + 800 vs pageCap=100 + INFEASIBLE 证书 + contentEpoch + 4 步 Round-Trip + 抖动诊断
// ============================================================================

test('3a. 反例 3：剩余 800 vs pageCap=100 / singlePageTokens=100 硬红线 + INFEASIBLE_HARD_BUDGET 费用证书', () => {
  // 1) arbitrateTurnBudget: remaining = 800（单页降级区间 512..1024）但 singlePageTokens=100 / pageCap=100
  const arb1 = arbitrateTurnBudget({
    B_total: 20_000,
    C_S123: 4_000,
    C_S4: 14_400,
    C_nav: 0,
    C_S6_reserve: 800,
    singlePageTokens: 100,
    generationId: 'gen-800-vs-100',
  });
  assert.equal(arb1.phase1Remaining, 800);
  assert.equal(arb1.B_page_in, 100, '单页降级模式不得越过 singlePageTokens=100 红线');
  assert.equal(arb1.singlePageTokens, 100);
  assert.equal(arb1.generationId, 'gen-800-vs-100');

  // 2) createTurnBudgetGeneration + settleTurnBudgetGeneration:
  //    可选超标页（140 tok > singlePageTokens=100）被撤销，合法页（80 tok <= 100）被提交
  const gen = createTurnBudgetGeneration({
    generationId: 'gen-cap-test',
    sessionId: 'sess-budget',
    budgetTokens: 2000,
    fixedCosts: { total: 1200 }, // 剩余 800
    caps: { pageInTokens: 200, singlePageTokens: 100, echoTokens: 400, memoryTokens: 400 },
    stagedPageIns: [
      { id: 'p-oversize', ptr: 'v4log:sess-budget#seq=1', tokens: 140, priority: 20 },
      { id: 'p-fit', ptr: 'v4log:sess-budget#seq=2', tokens: 80, priority: 30 },
    ],
  });
  assert.equal(Object.isFrozen(gen), true, '单轮预算代际对象必须不可变');

  const settled = settleTurnBudgetGeneration(gen, { tailTokens: 10 });
  assert.equal(settled.ok, true);
  assert.deepEqual(settled.committedPageIns.map((p) => p.id), ['p-fit']);
  assert.equal(settled.revokedPageIns.length, 1);
  assert.equal(settled.revokedPageIns[0].revokedReason, BUDGET_ERROR_CODES.SINGLE_PAGE_EXCEEDS_CAP);
  assert.ok(settled.costs.total <= 2000);

  // 3) 必需硬约束单页超限或总预算硬不可行 -> 返回结构化 INFEASIBLE_HARD_BUDGET 与逐项费用证书，committedPageIns === []
  const infeasible = settleTurnBudgetGeneration(gen, {
    pageInItems: [
      { id: 'p-hard-oversize', ptr: 'v4log:sess-budget#seq=3', tokens: 150, required: true },
    ],
    memoryItems: [
      { id: 'm-hard', tokens: 900, required: true },
    ],
    tailTokens: 20,
  });
  assert.equal(infeasible.ok, false);
  assert.equal(infeasible.code, 'INFEASIBLE_HARD_BUDGET');
  assert.equal(infeasible.committedPageIns.length, 0, '硬不可行时绝不可提交任何回页');
  assert.ok(infeasible.certificate);
  assert.equal(infeasible.certificate.code, 'INFEASIBLE_HARD_BUDGET');
  assert.equal(infeasible.certificate.generationId, 'gen-cap-test');
  assert.ok(infeasible.certificate.violations.some((v) => v.constraint === 'SINGLE_PAGE_CAP'));
  assert.ok(infeasible.certificate.violations.some((v) => v.constraint === 'TOTAL_BUDGET'));

  // 4) assembleSixSlotMessages 真实透传 singlePageTokens / generationId，硬不可行绝不污染 activePtrs
  const activeSet = new Set(['v4log:sess-budget#seq=0']);
  const assembledInfeasible = assembleSixSlotMessages({
    sessionId: 'sess-budget',
    generationId: 'gen-ctx-infeasible',
    persona: 'System persona prompt.',
    input: 'Check strict cap.',
    maxTokens: 1000,
    singlePageTokens: 100,
    pageInTokens: 100,
    stagedPageIns: [
      { id: 'hard-huge-page', ptr: 'v4log:sess-budget#seq=99', text: 'Oversized required page '.repeat(40), tokens: 240, required: true },
    ],
    activePtrs: activeSet,
    runtimeTail: true,
  });
  assert.equal(assembledInfeasible.budgetGeneration.generationId, 'gen-ctx-infeasible');
  assert.equal(assembledInfeasible.budgetSettlement.ok, false);
  assert.equal(assembledInfeasible.budgetSettlement.code, 'INFEASIBLE_HARD_BUDGET');
  assert.ok(assembledInfeasible.budgetSettlement.certificate);
  assert.equal(activeSet.has('v4log:sess-budget#seq=99'), false, '硬不可行结算失败绝不污染热集 activePtrs');
  assert.equal(assembledInfeasible.sixSlots.vctxArbitration.singlePageTokens, 100);
});

test('3b. 门牌 contentEpoch 与 contentHash 绑定（兼容旧门牌字符串）', () => {
  // 旧门牌字符串 100% 兼容
  const legacy = tryParseCorpusPtr('corpus:logs_2026#p=00003');
  assert.ok(legacy && legacy.page === 3 && legacy.contentEpoch === null && legacy.contentHash === null);

  // 新绑定门牌构造与解析
  const body = 'Exact page payload for epoch 4';
  const hash = computePtrContentHash(body);
  const boundStr = makeBoundCorpusPagePtr('logs_2026', 3, { contentEpoch: 4, contentHash: hash });
  const parsed = parseBoundPtr(boundStr);
  assert.equal(parsed.ptr, 'corpus:logs_2026#p=00003');
  assert.equal(parsed.contentEpoch, 4);
  assert.equal(parsed.contentHash, hash);

  const rec = createPtrResolutionRecord({
    ptr: 'v4log:sess-1#seq=12',
    sourceId: 'src-main',
    contentEpoch: 4,
    byteStart: 128,
    byteEnd: 512,
    aclScope: 'workspace:dev',
    content: body,
  });
  assert.equal(rec.sourceId, 'src-main');
  assert.equal(rec.contentEpoch, 4);
  assert.equal(rec.seqStart, 12);
  assert.equal(rec.seqEnd, 12);
  assert.equal(rec.byteStart, 128);
  assert.equal(rec.byteEnd, 512);
  assert.equal(rec.aclScope, 'workspace:dev');
  assert.equal(rec.contentHash, hash);

  assert.equal(verifyPtrEpochBinding(rec, { contentEpoch: 4, content: body, aclScope: 'workspace:dev', sourceId: 'src-main' }).ok, true);
  assert.equal(verifyPtrEpochBinding(rec, { contentEpoch: 5 }).code, 'CONTENT_EPOCH_MISMATCH');
  assert.equal(verifyPtrEpochBinding(rec, { content: 'tampered body' }).code, 'CONTENT_HASH_MISMATCH');
  assert.equal(verifyPtrEpochBinding(rec, { aclScope: 'workspace:other' }).code, 'ACL_SCOPE_MISMATCH');
  assert.equal(verifyPtrEpochBinding(rec, { sourceId: 'src-other' }).code, 'SOURCE_SCOPE_MISMATCH');
});

test('3c. ECHO × 换气完整 4 步 Round-Trip + 同代际快照 + 零重复注入 + 抖动诊断指标（r_cold / r_repage / ptrFlipCount）', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'as-v430-rt-'));
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  let kernel = null;
  t.after(() => {
    try { kernel?.close(); } catch {}
    try { store.close(); } catch {}
    try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
  });

  const db = store.db;
  const nowIso = '2026-12-16T00:00:00.000Z';
  const sha = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');

  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-rt', '/virtual/rt', 'echo-index/1', 'log', 1, 'committed', 2, '{"seq":2}', 2, 0, 0, ?, 512, ?, ?, 'test')
  `).run(sha('src-rt'), nowIso, nowIso);

  const sessionStore = new SessionStore(dir);
  const sid = sessionStore.create({ title: 'roundtrip test' }).id;
  sessionStore.append(sid, FRAME.USER, { text: '排查 ECONNREFUSED 9443 的 TLS 监听器配置' });

  const insWord = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-rt', ?, ?, ?, ?, 'ws-rt', ?, 1, 'rt.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const insFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  const coldText = '故障根因 ECONNREFUSED 9443：冷库换出记录表明 TLS 监听器端口锁定为 9443。';
  const hotText = '故障记录 ECONNREFUSED 7310：热窗内已有 7310 主服务监听说明。';
  for (const [ord, seq, txt] of [[0, 11, coldText], [1, 12, hotText]]) {
    const rid = Number(insWord.run(ord, ord + 1, nowIso, sid, seq, txt.length, txt, sha(txt)).lastInsertRowid);
    const built = buildSearchText(txt);
    insFts.run(rid, built.searchText, txt, 'src-rt', ord, sid, seq);
  }
  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  let fakeNow = 1_765_000_000_000;
  const registry = createPagedOutRegistry(64, { nowFn: () => fakeNow });
  kernel = createEchoMemoryKernel({
    dataDir: dir,
    db,
    darwinScheduler: { nowFn: () => fakeNow },
  });

  // ── Step 1: 换气将移出帧写入 pagedOutPtrs，携带精确命名空间、contentEpoch / aclScope / contentHash ──
  const coldLogPtr = `log:${sid}#seq=11`;
  const hotLogPtr = `log:${sid}#seq=12`;
  const contract = extractPagedOutContract([
    { seq: 11, type: FRAME.ASSISTANT, text: coldText, echoSourceId: 'src-rt', namespace: 'log' },
  ], sid, { contentEpoch: 3, sourceId: 'src-rt', aclScope: 'acl:main', namespace: 'log' });
  assert.equal(contract.contentEpoch, 3);
  assert.deepEqual(contract.pagedOutPtrs, [coldLogPtr]);
  assert.equal(contract.pagedOutBindings[0].namespace, 'log');
  assert.equal(contract.pagedOutBindings[0].contentEpoch, 3);
  assert.equal(contract.pagedOutBindings[0].contentHash, computePtrContentHash(coldText));

  registry.setActivePtrs(sid, [hotLogPtr]); // seq=12 已在热窗
  registry.record(sid, contract.pagedOutBindings);
  kernel.recordPageOut({ sessionId: sid, ptrs: contract.pagedOutBindings });

  // ── Step 2: 产出同代际不可变快照并交给 ECHO recall ──
  const snap = registry.snapshotGeneration(sid, {
    budgetTokens: 4000,
    caps: { pageInTokens: 400, singlePageTokens: 200, echoTokens: 600, memoryTokens: 600 },
  });
  const recallRes = await kernel.recall({
    sessionId: sid,
    query: 'ECONNREFUSED 9443 TLS 监听器端口',
    budgetGeneration: snap.budgetGeneration,
    pagedOutBindings: snap.pagedOutBindings,
    aclScope: 'acl:main',
  });
  assert.equal(recallRes.ok, true);
  assert.equal(recallRes.abstained, false);
  assert.equal(recallRes.generationId, snap.generationId);
  assert.equal(recallRes.stagedPageIns.length, 1);
  assert.equal(recallRes.stagedPageIns[0].ptr, coldLogPtr);
  assert.equal(recallRes.stagedPageIns[0].contentEpoch, 3);
  assert.equal(recallRes.stagedPageIns[0].generationId, snap.generationId);
  assert.ok(recallRes.stagedPageIns[0].tokenReservation > 0);
  // 此时尚未结算，绝不能提前污染 activePtrs！
  assert.equal(registry.getActivePtrs(sid).some((p) => p.includes('#seq=11')), false);

  // ── Step 3a: 模拟硬不可行结算失败 -> 绝不提交到 activePtrs ──
  const failedCommit = kernel.commitPageIns({
    sessionId: sid,
    generationId: snap.generationId,
    settlement: { ok: false, code: 'INFEASIBLE_HARD_BUDGET', committedPageIns: [], revokedPageIns: recallRes.stagedPageIns },
    workingSetRegistry: registry,
  });
  assert.equal(failedCommit.committed, false);
  assert.equal(registry.getActivePtrs(sid).some((p) => p.includes('#seq=11')), false, '结算失败绝不污染热集');

  // ── Step 3b & Step 4: 经 compileCcpContext / prepareHarnessContext 全材料序列化结算通过后提交 activePtrs ──
  const compiled = compileCcpContext({
    store: sessionStore,
    sessionId: sid,
    persona: '你是严谨的工程助手。',
    budgetGeneration: snap.budgetGeneration,
    stagedPageIns: recallRes.stagedPageIns,
    maxTokens: 4000,
    singlePageTokens: 200,
    pageInTokens: 400,
    thrashDiagnostics: recallRes.thrashDiagnostics,
  });
  assert.equal(compiled.budgetSettlement.ok, true);
  assert.equal(compiled.budgetSettlement.generationId, snap.generationId);
  assert.equal(compiled.budgetSettlement.committedPageIns.length, 1);
  assert.equal(compiled.manifestDraft.budgetAccount.ok, true);
  assert.equal(compiled.manifestDraft.budgetAccount.committedPageInCount, 1);

  const okCommit = kernel.commitPageIns({
    sessionId: sid,
    generationId: snap.generationId,
    settlement: compiled.budgetSettlement,
    workingSetRegistry: registry,
    acceptedEchoItems: recallRes.results.length,
  });
  assert.equal(okCommit.committed, true);
  assert.deepEqual(okCommit.committedPtrs, [coldLogPtr]);
  assert.equal(registry.getActivePtrs(sid).includes(coldLogPtr), true, '结算通过后应进入新 activePtrs');

  // 下一轮同代际新快照再次 recall -> 已在 activePtrs 内，绝不重复注入！
  const snapNext = registry.snapshotGeneration(sid, { budgetTokens: 4000 });
  const recallNext = await kernel.recall({
    sessionId: sid,
    query: 'ECONNREFUSED 9443 TLS 监听器端口',
    budgetGeneration: snapNext.budgetGeneration,
  });
  assert.equal(recallNext.results.some((r) => String(r.ptr).includes('#seq=11')), false, '已提交进热集的门牌不得重复注入');
  assert.ok(recallNext.dedupedByActivePtrs >= 1);

  // ── 抖动诊断指标验证（r_cold / r_repage / ptrFlipCount / duplicateInjectionCount） ──
  // 模拟同一门牌在时间窗内再次被换出 -> 触发第 2 次翻转（pageOut -> pageIn -> pageOut）
  fakeNow += 1000;
  registry.record(sid, [coldLogPtr]);
  kernel.recordPageOut({ sessionId: sid, ptrs: [coldLogPtr] });

  const regDiag = registry.getThrashDiagnostics(sid);
  const kernelDiag = kernel.getThrashDiagnostics(sid);
  assert.ok(regDiag.r_cold > 0 && regDiag.r_cold <= 1, `expected r_cold in (0, 1], got ${regDiag.r_cold}`);
  assert.equal(regDiag.r_repage, 1, '窗口内同时发生 pageOut 与 pageIn 的门牌应计入 r_repage');
  assert.equal(regDiag.ptrFlipCount, 2, 'pageOut -> pageIn -> pageOut 应计为 2 次门牌翻转');
  assert.equal(regDiag.duplicateInjectionCount, 0);
  assert.ok(regDiag.tokenCosts.p50 > 0 && regDiag.tokenCosts.p95 >= regDiag.tokenCosts.p50);

  assert.ok(kernelDiag.r_cold > 0 && kernelDiag.r_cold <= 1);
  assert.equal(kernelDiag.r_repage, 1);
  assert.equal(kernelDiag.ptrFlipCount, 2);
  assert.equal(kernelDiag.duplicateInjectionCount, 0);
  assert.ok(kernel.getObservabilitySnapshot().thrashDiagnostics);
});

// ============================================================================
// 4. v3 换气常青退路契约锁死（src/organs/huanqi.mjs & huanqi-llm.mjs）
// ============================================================================

test('4. v3 换气常青退路契约锁死：repeatRatio 仅作诊断量 + containment/精确周期判定 + PURGEABLE_TYPES 仅含 tool_result', async () => {
  // 4a. repeatRatio 随长文本自然上升，但 HuanqiDetector 不得因长正常文本而误判停滞
  const normalStep1 = '第一步分析 src/db/echo-signed-rerank.mjs 中的作用域谓词和强连通分量隔离边界，核对所有导出签名。'.repeat(6);
  const normalStep2 = '第二步检查 src/vctx/budget-arbiter.mjs 的单一代际预算方程与序列化复算回滚证书，确保零溢出。'.repeat(6);
  assert.ok(repeatRatio(normalStep1) > 0.5, '长文本 repeatRatio 自然高于 0.5，验证其仅为诊断量');

  const detector = new HuanqiDetector({ containmentMin: 0.85, stallThreshold: 2 });
  const o1 = detector.observe({ hasOutput: true, reasoning: normalStep1 });
  const o2 = detector.observe({ hasOutput: true, reasoning: normalStep2 });
  assert.equal(o1.stalled, false);
  assert.equal(o2.stalled, false);
  assert.equal(detector.shouldBreak(), false);

  // 真实重复材料（containment >= 0.85）与精确尾部周期可准确检出
  assert.ok(containment(grams(normalStep2), grams(normalStep2 + ' 再补一句')) >= 0.85);
  const o3 = detector.observe({ hasOutput: true, reasoning: normalStep2 + ' 重复一下' });
  const o4 = detector.observe({ hasOutput: true, reasoning: normalStep2 + ' 再重复一下' });
  assert.equal(o3.stalled, true);
  assert.equal(o4.stalled, true);
  assert.equal(detector.shouldBreak(), true);

  // 单字符分隔线绝不误判为周期，多字符精确周期被检出
  assert.equal(trailingCycle('='.repeat(1200), 512, 512), 0);
  const loopChunk = 'check-loop-step;'.repeat(50);
  assert.ok(trailingCycle(loopChunk, 64, 128) >= 128);
  assert.ok(periodicTailSpan(loopChunk, 64, 128) >= 128);

  // 4b. PURGEABLE_TYPES 严格冻结且仅含 tool_result，analyzeContext 严格使可分析集合 === 可清理集合
  assert.equal(Object.isFrozen(PURGEABLE_TYPES), true);
  assert.deepEqual(PURGEABLE_TYPES, ['tool_result']);

  let llmCalled = false;
  const mockLlm = {
    ready: () => true,
    async chat() {
      llmCalled = true;
      return JSON.stringify({ polluted: false, ranges: [], keep: [], confidence: 0.1 });
    },
  };
  const noPurgeable = await analyzeContext({
    llm: mockLlm,
    frames: [
      { seq: 1, type: 'user', text: 'hello' },
      { seq: 2, type: 'assistant', text: 'world' },
    ],
    onlyTypes: PURGEABLE_TYPES,
  });
  assert.equal(noPurgeable.ok, false, '窗口内无 tool_result 时必须拒绝且不拿其他类型凑数');
  assert.equal(llmCalled, false, '没有可清理类型帧时不调用 LLM');
});

// ============================================================================
// 5. Red-Team W2 永久回归测试：7 P0 + 5 P1 + 1 P2 + P1-07 + P1-09 全清零锁死
// ============================================================================

test('5a. [P0-01] 账本废止链跨来源绕回反例 [A:1 -> B:X, B:X -> A:0] 绝不生成 0 -> 1 边，且支持同源多跳与歧义拒收', () => {
  const candidates = [
    { id: '0', rowId: 0, echoSourceId: 'A', baseScore: 0.60 },
    { id: '1', rowId: 1, echoSourceId: 'A', baseScore: 0.90 },
    { id: 'X', rowId: 'X', echoSourceId: 'B', baseScore: 0.80 },
  ];

  // 反例 1：跨来源绕回 [A:1 -> B:X, B:X -> A:0]（分别在 requireExplicitScope true/false 下均不得生成 0 -> 1）
  const bounceChain = [
    { oldId: '1', newId: 'X', oldEchoSourceId: 'A', newEchoSourceId: 'B' },
    { oldId: 'X', newId: '0', oldEchoSourceId: 'B', newEchoSourceId: 'A' },
  ];
  const diagStrict = {};
  const edgesStrict = buildExactSupersedeEdges(candidates, bounceChain, {
    requireExplicitScope: true,
    diagnostics: diagStrict,
  });
  assert.equal(edgesStrict.length, 0, 'requireExplicitScope=true 跨源绕回绝不得生成 0 -> 1 边');
  assert.ok(diagStrict.skippedCrossSource >= 2);

  const diagLoose = {};
  const edgesLoose = buildExactSupersedeEdges(candidates, bounceChain, {
    requireExplicitScope: false,
    diagnostics: diagLoose,
  });
  assert.equal(edgesLoose.length, 0, 'requireExplicitScope=false 跨源绕回同样绝不得生成 0 -> 1 边');
  assert.ok(diagLoose.skippedCrossSource >= 2);

  // 反例 2：首跳缺失 newEchoSourceId 企图搭桥跨源跳
  const partialBounce = [
    { oldId: '1', newId: 'X', oldEchoSourceId: 'A' },
    { oldId: 'X', newId: '0', oldEchoSourceId: 'B', newEchoSourceId: 'A' },
  ];
  assert.equal(
    buildExactSupersedeEdges(candidates, partialBounce, { requireExplicitScope: true }).length,
    0,
    '缺失目标来源声明的跳必须立即终止',
  );
  assert.equal(
    buildExactSupersedeEdges(candidates, partialBounce, { requireExplicitScope: false }).length,
    0,
    '(scope, id) 查找键下 A:X 绝不会命中 B:X',
  );

  // 反例 3：同 (scope, id) 多重冲突条目必须判 ambiguous 立即终止整条链
  const ambigChain = [
    { oldId: '1', newId: '0', oldEchoSourceId: 'A', newEchoSourceId: 'A' },
    { oldId: '1', newId: '2', oldEchoSourceId: 'A', newEchoSourceId: 'A' },
  ];
  const ambigDiag = {};
  assert.equal(
    buildExactSupersedeEdges(candidates, ambigChain, { requireExplicitScope: true, diagnostics: ambigDiag }).length,
    0,
    '同 (scope, id) 多重条目必须判歧义拒收',
  );
  assert.ok(ambigDiag.skippedAmbiguousCrossSource >= 1);

  // 正例：同源两跳 [A:1 -> A:2, A:2 -> A:0] 应正常解析为 0 -> 1
  const validCands = [
    { id: '0', echoSourceId: 'A', baseScore: 0.60 },
    { id: '1', echoSourceId: 'A', baseScore: 0.90 },
    { id: '2', echoSourceId: 'A', baseScore: 0.75 },
  ];
  const sameScopeChain = [
    { oldId: '1', newId: '2', oldEchoSourceId: 'A', newEchoSourceId: 'A' },
    { oldId: '2', newId: '0', oldEchoSourceId: 'A', newEchoSourceId: 'A' },
  ];
  const okEdges = buildExactSupersedeEdges(validCands, sameScopeChain, { requireExplicitScope: true });
  assert.ok(okEdges.some((e) => e.fromIdx === 0 && e.toIdx === 1), '合法同源多跳必须生成 0 -> 1');
});

test('5b. [P0-02] signedEdgeRerank 删除 source=mo_ledger_supersede 免检通道：跨来源 mo_ledger 边一律拒绝', () => {
  const crossLedgerCands = [
    { id: 'mo-a', kind: 'mo_ledger', echoSourceId: 'src-a', baseScore: 0.50 },
    { id: 'mo-b', kind: 'mo_ledger', echoSourceId: 'src-b', baseScore: 0.90 },
  ];
  const forgedEdge = [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 1.0, source: 'mo_ledger_supersede', kind: 'conflict_supersede' },
  ];
  const res = signedEdgeRerank(crossLedgerCands, forgedEdge);
  assert.equal(res.stats.negEdgesApplied, 0, '带不同显式来源的 mo_ledger 边绝不可凭 source=mo_ledger_supersede 免检通过');
  assert.equal(res.stats.skippedCrossSource, 1);
  assert.equal(res.scores[0], 0.50);
  assert.equal(res.scores[1], 0.90);

  // 单端缺失来源 + 另一端显式来源，即使带 source='mo_ledger_supersede' 同样拒收
  const halfScoped = [
    { id: 'mo-unscoped', kind: 'mo_ledger', baseScore: 0.50 },
    { id: 'word-a', kind: 'echo_word', echoSourceId: 'src-a', baseScore: 0.90 },
  ];
  const halfRes = signedEdgeRerank(halfScoped, [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 1.0, source: 'mo_ledger_supersede', echoSourceId: 'src-a' },
  ]);
  assert.equal(halfRes.stats.negEdgesApplied, 0, '单端缺失来源绝不可通过免检通道');
  assert.equal(halfRes.stats.skippedCrossSource, 1);

  // 兼容旧账本：两端均无显式来源且被可信账本适配器赋予同一内部作用域 `__mo_ledger__` 允许通过
  const legacyCands = [
    { id: 'mo-new', kind: 'mo_ledger', baseScore: 0.50 },
    { id: 'mo-old', kind: 'mo_ledger', baseScore: 0.90 },
  ];
  const legacyRes = signedEdgeRerank(legacyCands, [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 1.0, source: 'mo_ledger_supersede', echoSourceId: '__mo_ledger__' },
  ]);
  assert.equal(legacyRes.stats.negEdgesApplied, 1);
  assert.ok(legacyRes.items[0].id === 'mo-new');
});

test('5c. [P0-03] resolveBitemporal 过滤后保留 originalIndex -> visibleIndex 映射，不可见端点边立即丢弃不误伤 [A, B]', () => {
  const T_JAN = Date.UTC(2025, 0, 1);
  const T_FEB = Date.UTC(2025, 1, 1);
  const T_MAR = Date.UTC(2025, 2, 1);
  const T_APR = Date.UTC(2025, 3, 1);

  const candidates = [
    // index 0: 在 cut=(FEB, FEB, 1) 下不可见（validFrom=MAR）
    { id: 'hidden-0', ptr: 'v4log:s#seq=0', echoSourceId: 's1', validFrom: T_MAR, validUntil: T_APR, knownAt: T_JAN, governanceVersion: 1 },
    // index 1 -> visible[0]: A
    { id: 'A', ptr: 'v4log:s#seq=1', echoSourceId: 's1', validFrom: T_JAN, validUntil: T_APR, knownAt: T_JAN, governanceVersion: 1 },
    // index 2 -> visible[1]: B
    { id: 'B', ptr: 'v4log:s#seq=2', echoSourceId: 's1', validFrom: T_JAN, validUntil: T_APR, knownAt: T_JAN, governanceVersion: 1 },
  ];

  // 原始下标边 0 -> 1（hidden-0 废止 A）与冲突边 0 <-> 2（hidden-0 与 B 冲突）：由于 0 不可见，两条边都必须丢弃！
  const edges = [
    { newIdx: 0, oldIdx: 1, sourceId: 's1', kind: 'supersedes', validFrom: T_JAN, validUntil: T_APR, knownAt: T_JAN, governanceVersion: 1 },
    { aIdx: 0, bIdx: 2, sourceId: 's1', kind: 'conflict', validFrom: T_JAN, validUntil: T_APR, knownAt: T_JAN, governanceVersion: 1 },
  ];

  const res = resolveBitemporal(candidates, edges, { validAt: T_FEB, knownAt: T_FEB, governanceVersion: 1 });
  assert.equal(res.state, BITEMPORAL_STATES.EVIDENCE_RESOLVED);
  assert.deepEqual(res.evidence.map((x) => x.id), ['A', 'B'], '绝不可把原始 0 -> 1 误映射到压缩后的 A -> B 废止 B');
  assert.equal(res.activeEdges.length, 0);
  assert.equal(res.conflicts.length, 0);
});

test('5d. [P0-04 + P1-07] 双时态内联废止保留目标来源声明并与 signed 语义一致 + conflicts 标准化 left/right/a/b/sccId 零 null', () => {
  const T_JAN = Date.UTC(2025, 0, 1);
  const T_FEB = Date.UTC(2025, 1, 1);
  const T_APR = Date.UTC(2025, 3, 1);

  // 1) 声明了跨源 supersedesEchoSourceId='src-b' 的内联废止，即使同源存在同 ID/ptr 目标也绝不可绕过目标来源声明
  const crossDeclCands = [
    {
      id: 'target-1', ptr: 'v4log:s#seq=1', echoSourceId: 'src-a',
      validFrom: T_JAN, validUntil: T_APR, utteredAt: T_JAN, knownAt: T_JAN, governanceVersion: 1,
    },
    {
      id: 'newer-1', ptr: 'v4log:s#seq=2', echoSourceId: 'src-a',
      supersedesId: 'target-1', supersedesPtrs: ['v4log:s#seq=1'], supersedesEchoSourceId: 'src-b',
      validFrom: T_JAN, validUntil: T_APR, utteredAt: T_FEB, knownAt: T_FEB, governanceVersion: 1,
    },
  ];
  assert.equal(buildExactSupersedeEdges(crossDeclCands).length, 0, 'signed 路径必须拒收跨源目标声明');
  const btCross = resolveBitemporal(crossDeclCands, [], { validAt: T_FEB, knownAt: T_FEB, governanceVersion: 1 });
  assert.equal(btCross.activeEdges.length, 0, '双时态内联废止不得覆盖 supersedesEchoSourceId 绕过目标来源声明');
  assert.deepEqual(btCross.evidence.map((e) => e.id), ['target-1', 'newer-1']);

  // 2) 复数 supersedesPtrs + supersedes 别名在双时态和 signed 两条路径行为完全一致
  const pluralCands = [
    {
      id: 'old-p', ptr: 'v4log:s#seq=10', echoSourceId: 'src-a',
      validFrom: T_JAN, validUntil: T_APR, utteredAt: T_JAN, knownAt: T_JAN, governanceVersion: 1,
    },
    {
      id: 'new-p', ptr: 'v4log:s#seq=11', echoSourceId: 'src-a',
      supersedesPtrs: ['v4log:s#seq=10'],
      validFrom: T_JAN, validUntil: T_APR, utteredAt: T_FEB, knownAt: T_FEB, governanceVersion: 1,
    },
  ];
  assert.equal(buildExactSupersedeEdges(pluralCands).length, 1);
  const btPlural = resolveBitemporal(pluralCands, [], { validAt: T_FEB, knownAt: T_FEB, governanceVersion: 1 });
  assert.equal(btPlural.state, BITEMPORAL_STATES.EVIDENCE_RESOLVED);
  assert.deepEqual(btPlural.evidence.map((e) => e.id), ['new-p']);

  // 3) P1-07: 互斥冲突与 SCC 环冲突都返回标准化 left/right/a/b + sccId + 完整四时间字段，零 null！
  const cycCands = [
    {
      id: 'c1', ptr: 'v4log:s#seq=21', echoSourceId: 'src-a',
      claimKey: 'mode', claimValue: 'alpha',
      validFrom: T_JAN, validUntil: T_APR, utteredAt: T_JAN, knownAt: T_JAN, governanceVersion: 2,
      supersedesId: 'c2',
    },
    {
      id: 'c2', ptr: 'v4log:s#seq=22', echoSourceId: 'src-a',
      claimKey: 'mode', claimValue: 'beta',
      validFrom: T_JAN, validUntil: T_APR, utteredAt: T_FEB, knownAt: T_FEB, governanceVersion: 3,
      supersedesId: 'c1',
    },
  ];
  const btConflict = resolveBitemporal(cycCands, [], { validAt: T_FEB, knownAt: T_FEB, governanceVersion: 5 });
  assert.equal(btConflict.state, BITEMPORAL_STATES.CONFLICT_UNRESOLVED);
  assert.ok(btConflict.conflicts.length >= 1);
  const sccConf = btConflict.conflicts.find((c) => c.sccId !== null);
  assert.ok(sccConf, '环冲突必须带非空 sccId');
  for (const side of [sccConf.left, sccConf.right, sccConf.a, sccConf.b]) {
    assert.ok(side && side.ptr && side.id && side.echoSourceId, 'left/right/a/b 必须完整含 ptr/id/echoSourceId');
    assert.ok(side.eventTime !== null && side.validFrom !== null && side.validUntil !== null);
    assert.ok(side.utteredAt !== null && side.knownAt !== null && Number.isFinite(side.governanceVersion));
  }
  assert.equal(sccConf.ptrA, sccConf.left.ptr);
  assert.equal(sccConf.ptrB, sccConf.right.ptr);
});

test('5e. [P1-01 + P1-02] Tarjan SCC 先于数值抑制（双节点环零扣分无 suppressedBy、保留自环冲突）+ evidenceScore 与 rankBase 严格隔离', () => {
  // P1-01: 2-node 环 {0 <-> 1} + 自环 {2 -> 2} + 独立合法无环边 {3 -> 4}
  const cands = [
    { id: 'r0', echoSourceId: 's1', score: 0.80, evidenceScore: 0.80 },
    { id: 'r1', echoSourceId: 's1', score: 0.70, evidenceScore: 0.70 },
    { id: 'self', echoSourceId: 's1', score: 0.60, evidenceScore: 0.60 },
    { id: 'new-ok', echoSourceId: 's1', score: 0.30, evidenceScore: 0.30 },
    { id: 'old-ok', echoSourceId: 's1', score: 0.90, evidenceScore: 0.90 },
  ];
  const edges = [
    { fromIdx: 0, toIdx: 1, polarity: -1, weight: 1.0, echoSourceId: 's1' },
    { fromIdx: 1, toIdx: 0, polarity: -1, weight: 1.0, echoSourceId: 's1' },
    { fromIdx: 2, toIdx: 2, polarity: -1, weight: 1.0, echoSourceId: 's1' },
    { fromIdx: 3, toIdx: 4, polarity: -1, weight: 0.5, echoSourceId: 's1' },
  ];
  const res = signedEdgeRerank(cands, edges);
  const byId = new Map(res.items.map((x) => [x.id, x]));
  assert.strictEqual(byId.get('r0').rankScore, 0.80, '双节点环 r0 绝不扣分也不加确认分');
  assert.strictEqual(byId.get('r1').rankScore, 0.70, '双节点环 r1 绝不扣分也不加确认分');
  assert.strictEqual(byId.get('r0').suppressedBy, null, '双节点环绝不设 suppressedBy');
  assert.strictEqual(byId.get('r1').suppressedBy, null, '双节点环绝不设 suppressedBy');
  assert.strictEqual(byId.get('self').rankScore, 0.60, '自环节点绝不自我扣分');
  assert.strictEqual(byId.get('self').suppressedBy, null);
  assert.equal(res.stats.unresolvedConflictCycles.length, 2, '应保留双节点环与自环两个未决冲突 SCC');
  assert.ok(res.stats.unresolvedConflictCycles.some((c) => c.kind === 'self_loop_conflict'));
  assert.ok(res.stats.unresolvedConflictCycles.some((c) => c.kind === 'supersession_cycle_conflict'));
  assert.ok(res.items.findIndex((x) => x.id === 'new-ok') < res.items.findIndex((x) => x.id === 'old-ok'), '无环边仍正常生效');

  // P1-02: { score: 0.9, evidenceScore: 0.1 } 在空边集与有边集下 evidenceScore 必须恒保持 0.1
  const isoCands = [
    { id: 'iso-a', echoSourceId: 's1', score: 0.9, evidenceScore: 0.1 },
    { id: 'iso-b', echoSourceId: 's1', score: 0.4, evidenceScore: 0.2 },
  ];
  const emptyEdgeRes = signedEdgeRerank(isoCands, []);
  assert.strictEqual(emptyEdgeRes.evidenceScores[0], 0.1, '空边集下 evidenceScore 必须保持 0.1');
  assert.strictEqual(emptyEdgeRes.items.find((x) => x.id === 'iso-a').evidenceScore, 0.1);
  assert.strictEqual(emptyEdgeRes.items.find((x) => x.id === 'iso-a').rankScore, 0.9);

  const nonEmptyEdgeRes = signedEdgeRerank(isoCands, [
    { fromIdx: 1, toIdx: 0, polarity: -1, weight: 0.8, echoSourceId: 's1' },
  ]);
  assert.strictEqual(nonEmptyEdgeRes.evidenceScores[0], 0.1, '有边集下 evidenceScore 仍必须保持 0.1');
  assert.strictEqual(nonEmptyEdgeRes.items.find((x) => x.id === 'iso-a').evidenceScore, 0.1);
});

test('5f. [P0-06 + P1-03 + P1-04 + P1-05 + P1-09] 工具定义超总预算零提交 + tokenizerId 计费 + 真实最低硬费用 + 事务撤销累计 + 代际守卫 + dSB 透传', () => {
  // 1) P0-06: toolsTokens 超总预算 -> 直接 INFEASIBLE_HARD_BUDGET，零绕行、零提交 activePtrs
  const activeSet = new Set();
  let commitCalled = 0;
  const toolOverflowRes = assembleSixSlotMessages({
    sessionId: 'sess-tools',
    generationId: 'gen-tool-overflow',
    persona: 'System prompt.',
    input: 'Hello.',
    maxTokens: 1500,
    toolsTokens: 2200,
    pageInTokens: 400,
    singlePageTokens: 200,
    stagedPageIns: [
      { id: 'p-opt', ptr: 'log:sess-tools#seq=1', text: 'optional cold page', tokens: 40 },
    ],
    activePtrs: activeSet,
    onCommitActivePtrs: () => { commitCalled += 1; },
    runtimeTail: true,
  });
  assert.ok(toolOverflowRes.totalTokens >= 2200, 'measure() 必须把 toolsTokens 与协议封装完整计入 totalTokens');
  assert.equal(toolOverflowRes.budgetSettlement.ok, false);
  assert.equal(toolOverflowRes.budgetSettlement.code, 'INFEASIBLE_HARD_BUDGET');
  assert.equal(toolOverflowRes.budgetSettlement.committedPageIns.length, 0);
  assert.equal(activeSet.size, 0, '固定项超总预算时 activePtrs 必须零提交');
  assert.equal(commitCalled, 0);

  // 2) P0-06: tokenizerId 真实绑定对应计数逻辑并记录真实计费器
  const sampleInput = 'Verify tokenizer scaling across estimate-tokens-v1 vs conservative-char-v1. '.repeat(20);
  const resStd = assembleSixSlotMessages({
    persona: 'Persona.',
    input: sampleInput,
    maxTokens: 4000,
    generationId: 'gen-tok-std',
    tokenizerId: 'estimate-tokens-v1',
    runtimeTail: true,
  });
  const resCons = assembleSixSlotMessages({
    persona: 'Persona.',
    input: sampleInput,
    maxTokens: 4000,
    generationId: 'gen-tok-cons',
    tokenizerId: 'conservative-char-v1',
    runtimeTail: true,
  });
  assert.ok(resCons.totalTokens > resStd.totalTokens, `conservative-char-v1(${resCons.totalTokens}) 应大于 estimate-tokens-v1(${resStd.totalTokens})`);
  assert.equal(resCons.budgetSettlement.tokenizerId, 'conservative-char-v1');
  assert.equal(resCons.budgetSettlement.tokenizerSpec.id, 'conservative-char-v1');

  // 3) P1-03: 记忆分项超限但总额未超限 -> 使用真实最低费用，只报 MEMORY_CAP，不捏造 budget - baseTotalTokens + 1 的虚假 TOTAL_BUDGET
  const memCapRes = assembleSixSlotMessages({
    sessionId: 'sess-memcap',
    generationId: 'gen-memcap',
    persona: 'System.',
    input: 'Test memory cap.',
    maxTokens: 4000,
    memoryBudget: 40,
    packerMode: 'dsb',
    memoryCandidates: [
      { id: 'hard-1', ptr: 'log:sess-memcap#seq=1', text: 'Hard safety constraint rule '.repeat(12), score: 0.99, tokenCost: 110, isHardConstraint: true },
    ],
    runtimeTail: true,
  });
  assert.equal(memCapRes.budgetSettlement.ok, false);
  assert.equal(memCapRes.budgetSettlement.code, 'INFEASIBLE_HARD_BUDGET');
  assert.ok(memCapRes.budgetSettlement.costs.memory < 1000, `硬不可行证书应使用真实最低费用，实际=${memCapRes.budgetSettlement.costs.memory}`);
  assert.ok(memCapRes.budgetSettlement.certificate.violations.some((v) => v.constraint === 'MEMORY_CAP'), '应准确报告 MEMORY_CAP 违规');
  assert.equal(memCapRes.budgetSettlement.certificate.violations.some((v) => v.constraint === 'TOTAL_BUDGET'), false, '总额未超限时不得伪造 TOTAL_BUDGET 违规');

  // 4) P1-04: 预结算与序列化裁剪共享同一事务撤销记录（累计保留原因）
  const txnRes = assembleSixSlotMessages({
    sessionId: 'sess-txn',
    generationId: 'gen-txn',
    persona: 'System prompt.',
    input: 'Keep small.',
    maxTokens: 320,
    pageInTokens: 200,
    singlePageTokens: 80,
    stagedPageIns: [
      { id: 'p-too-big', ptr: 'log:sess-txn#seq=1', text: 'X'.repeat(300), tokens: 150, priority: 10 }, // 预结算超 singlePageTokens=80
      { id: 'p-fit-1', ptr: 'log:sess-txn#seq=2', text: 'Small page one', tokens: 60, priority: 20 },
      { id: 'p-fit-2', ptr: 'log:sess-txn#seq=3', text: 'Small page two', tokens: 60, priority: 50 },
      { id: 'p-fit-3', ptr: 'log:sess-txn#seq=4', text: 'Small page three', tokens: 60, priority: 80 }, // 预结算或总预算淘汰
    ],
    runtimeTail: true,
  });
  assert.equal(txnRes.budgetSettlement.ok, true);
  assert.ok(
    txnRes.budgetSettlement.revokedPageIns.some((p) => p.id === 'p-too-big' && p.revokedReason === BUDGET_ERROR_CODES.SINGLE_PAGE_EXCEEDS_CAP),
    '预结算撤销记录必须合并保留至最终结算证书中',
  );

  // 5) P1-05: 校验 sessionId / generationId / 预算上限（不可扩大）+ workingSetRegistry 拒绝裸数组/跨 session/旧 generation
  const reg = createPagedOutRegistry(32);
  const g1 = reg.snapshotGeneration('sess-A', {
    budgetTokens: 2000,
    caps: { pageInTokens: 150, singlePageTokens: 80, memoryTokens: 300 },
  });
  const crossSess = assembleSixSlotMessages({
    sessionId: 'sess-B',
    budgetGeneration: g1.budgetGeneration,
    persona: 'P',
    input: 'I',
    stagedPageIns: [{ id: 'p1', ptr: 'log:sess-A#seq=1', text: 'ok', tokens: 20 }],
    activePtrs: reg,
  });
  assert.equal(crossSess.budgetSettlement.ok, false, '跨 session 调用必须被拒绝');

  const inflatedAttempt = assembleSixSlotMessages({
    sessionId: 'sess-A',
    budgetGeneration: g1.budgetGeneration,
    maxTokens: 99999,
    pageInTokens: 9999,
    singlePageTokens: 9999,
    persona: 'P',
    input: 'I',
    stagedPageIns: [{ id: 'p-over', ptr: 'log:sess-A#seq=2', text: 'x'.repeat(250), tokens: 120 }],
    deferCommit: true,
  });
  assert.equal(inflatedAttempt.budgetTokens, 2000, '不得扩大上游代际总预算');
  assert.equal(inflatedAttempt.budgetGeneration.caps.singlePageTokens, 80, '不得扩大上游代际 singlePageTokens');
  assert.equal(inflatedAttempt.budgetSettlement.committedPageIns.length, 0, '超过上游 singlePageTokens=80 的页必须被撤销');

  // workingSetRegistry.commitActivePtrs 拒绝裸数组、跨 session、旧代际
  assert.equal(reg.commitActivePtrs('sess-A', ['log:sess-A#seq=9']).committed, false, '拒绝裸数组直接激活');
  const g2 = reg.snapshotGeneration('sess-A', { budgetTokens: 2000 });
  const staleSettlement = {
    ok: true,
    sessionId: 'sess-A',
    generationId: g1.generationId,
    committedPageIns: [{ ptr: 'log:sess-A#seq=5', tokens: 20 }],
    costs: { total: 100 },
  };
  assert.equal(reg.commitActivePtrs('sess-A', staleSettlement).code, 'STALE_GENERATION', '拒绝旧 generation 提交');
  assert.equal(reg.commitActivePtrs('sess-B', { ...staleSettlement, generationId: g2.generationId }).code, 'SESSION_MISMATCH', '拒绝跨 session 提交');

  // 6) P1-09: 透传 atomicGroups 与 pairCouplings 给 packContextWithDsb
  const dsbRes = assembleSixSlotMessages({
    sessionId: 'sess-dsb',
    persona: 'System.',
    input: 'Query with bundle.',
    maxTokens: 4000,
    memoryBudget: 800,
    packerMode: 'dsb',
    memoryCandidates: [
      { id: 'b1', ptr: 'log:sess-dsb#seq=1', text: 'Bundle member 1', score: 0.8, tokenCost: 30 },
      { id: 'b2', ptr: 'log:sess-dsb#seq=2', text: 'Bundle member 2', score: 0.7, tokenCost: 30 },
    ],
    memoryAtomicGroups: [{ groupId: 'grp-1', memberIds: ['b1', 'b2'] }],
    memoryPairCouplings: [{ uId: 'b1', vId: 'b2', weight: 0.4 }],
    runtimeTail: true,
  });
  assert.equal(dsbRes.memoryPacker.ok, true);
  assert.equal(dsbRes.memoryPacker.metrics.atomicGroupCount, 1, 'atomicGroups 必须真实透传给 packContextWithDsb');
  assert.equal(dsbRes.memoryPacker.metrics.atomicGroupsIntact, true);
});

test('5g. [P0-07 + P2-01] 生产回页路径强制校验命名空间/sourceId/acl/epoch/区间/重算内容哈希 + corpus-ptr 对称安全整数约束', async (t) => {
  // P2-01: parseBoundPtr 拒绝超出 Number.MAX_SAFE_INTEGER 与重复参数，与 makeBoundCorpusPagePtr 严格对称
  assert.equal(parseBoundPtr('corpus:logs_2026#p=00001?e=9007199254740992'), null, '超出 MAX_SAFE_INTEGER 的 epoch 必须拒绝');
  assert.equal(parseBoundPtr('corpus:logs_2026#p=00001?e=1&e=2'), null, '重复 e 参数必须拒绝');
  assert.equal(parseBoundPtr('corpus:logs_2026#p=00001?h=abcdef12&h=12345678'), null, '重复 h 参数必须拒绝');
  assert.ok(parseBoundPtr(`corpus:logs_2026#p=00001?e=${Number.MAX_SAFE_INTEGER}`));

  // verifyPtrEpochBinding 逐项校验 namespace / sourceId / aclScope / epoch / 区间 / 重算内容哈希
  const origBody = 'Original immutable cold page content';
  const serverBinding = createPtrResolutionRecord({
    ptr: 'log:sess-sec#seq=7',
    namespace: 'log',
    sourceId: 'src-sec',
    aclScope: 'acl:prod',
    contentEpoch: 5,
    seqStart: 7,
    seqEnd: 7,
    byteStart: 64,
    byteEnd: 192,
    content: origBody,
  });
  assert.equal(
    verifyPtrEpochBinding({ ptr: 'v4log:sess-sec#seq=7', sourceId: 'src-sec', aclScope: 'acl:prod', contentEpoch: 5, byteStart: 64, byteEnd: 192, content: origBody }, serverBinding).code,
    'NAMESPACE_MISMATCH',
    'v4log: 与 log: 绝不可混为一谈',
  );
  assert.equal(
    verifyPtrEpochBinding({ ptr: 'log:sess-sec#seq=7', sourceId: 'src-sec', aclScope: 'acl:prod', contentEpoch: 5, byteStart: 0, byteEnd: 192, content: origBody }, serverBinding).code,
    'RANGE_MISMATCH',
  );
  assert.equal(
    verifyPtrEpochBinding({ ptr: 'log:sess-sec#seq=7', sourceId: 'src-sec', aclScope: 'acl:prod', contentEpoch: 5, byteStart: 64, byteEnd: 192, content: 'Tampered content!', contentHash: serverBinding.contentHash }, serverBinding).code,
    'CONTENT_HASH_MISMATCH',
    '即使新召回伪造旧 contentHash，重算哈希也必须识破内容篡改',
  );

  // 端到端 echo-kernel recall 生产回页拒收：命名空间不匹配、内容哈希不匹配、sourceId 不匹配、ACL 不匹配
  const dir = makeTmpDir(t, 'as-v430-p007-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  let kernel = null;
  t.after(() => {
    try { kernel?.close(); } catch {}
    try { store.close(); } catch {}
  });

  const db = store.db;
  const nowIso = '2026-12-16T00:00:00.000Z';
  const sha = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');
  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-sec', '/virtual/sec', 'echo-index/1', 'log', 1, 'committed', 1, '{"seq":1}', 1, 0, 0, ?, 256, ?, ?, 'test')
  `).run(sha('src-sec'), nowIso, nowIso);

  const realText = '密钥隔离校验：ZETA_VERIFY_9981 服务冷页真实原文内容。';
  const rid = Number(db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-sec', 0, 1, ?, 'sess-sec', 'ws-sec', 7, 1, 'sec.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `).run(nowIso, realText.length, realText, sha(realText)).lastInsertRowid);
  const built = buildSearchText(realText);
  db.prepare('INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)')
    .run(rid, built.searchText, realText, 'src-sec', 0, 'sess-sec', 7);
  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  kernel = createEchoMemoryKernel({ dataDir: dir, db });

  // 1. 跨命名空间绑定（v4log: 绑定 vs 库内 log: 召回）-> 拒收！
  const nsRes = await kernel.recall({
    sessionId: 'sess-sec',
    query: 'ZETA_VERIFY_9981 服务冷页',
    pagedOutBindings: [createPtrResolutionRecord({
      ptr: 'v4log:sess-sec#seq=7',
      namespace: 'v4log',
      sourceId: 'src-sec',
      aclScope: 'acl:prod',
      contentEpoch: 2,
      content: realText,
    })],
    aclScope: 'acl:prod',
  });
  assert.equal(nsRes.stagedPageIns.length, 0, 'v4log 绑定绝不可匹配 log 召回');
  assert.ok(nsRes.rejectedColdPageIns.some((r) => r.code === 'NAMESPACE_MISMATCH'));

  // 2. 内容哈希篡改（服务端绑定记录的是旧正文哈希）-> 拒收！
  const hashRes = await kernel.recall({
    sessionId: 'sess-sec',
    query: 'ZETA_VERIFY_9981 服务冷页',
    pagedOutBindings: [createPtrResolutionRecord({
      ptr: 'log:sess-sec#seq=7',
      namespace: 'log',
      sourceId: 'src-sec',
      aclScope: 'acl:prod',
      contentEpoch: 2,
      content: 'Completely different older content before tampering',
    })],
    aclScope: 'acl:prod',
  });
  assert.equal(hashRes.stagedPageIns.length, 0, '正文重算哈希与服务端绑定不符时必须拒收');
  assert.ok(hashRes.rejectedColdPageIns.some((r) => r.code === 'CONTENT_HASH_MISMATCH'));

  // 3. sourceId 不匹配 -> 拒收！
  const srcRes = await kernel.recall({
    sessionId: 'sess-sec',
    query: 'ZETA_VERIFY_9981 服务冷页',
    pagedOutBindings: [createPtrResolutionRecord({
      ptr: 'log:sess-sec#seq=7',
      namespace: 'log',
      sourceId: 'src-other',
      aclScope: 'acl:prod',
      contentEpoch: 2,
      content: realText,
    })],
    aclScope: 'acl:prod',
  });
  assert.equal(srcRes.stagedPageIns.length, 0, 'sourceId 不符必须拒收');
  assert.ok(srcRes.rejectedColdPageIns.some((r) => r.code === 'SOURCE_SCOPE_MISMATCH'));
});

test('5h. [P0-05 + P1-04] 生产 AgentLoop 贯通单一代际预算账户、冷回页零重复注入、发送前单次提交 & prepareHarnessContext 自动压缩仅提交一次', async (t) => {
  const dir = makeTmpDir(t, 'as-v430-loop-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const metaStore = openMetaStore({ path: dbPath, mode: 'readwrite' });
  metaStore.migrate();
  const sessionStore = new SessionStore(dir);
  let kernel = null;
  let loop = null;
  t.after(() => {
    try { loop?.dispose(); } catch {}
    try { kernel?.close(); } catch {}
    try { metaStore.close(); } catch {}
  });

  const db = metaStore.db;
  const nowIso = '2026-12-16T00:00:00.000Z';
  const sha = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');
  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-loop', '/virtual/loop', 'echo-index/1', 'log', 1, 'committed', 1, '{"seq":1}', 1, 0, 0, ?, 256, ?, ?, 'test')
  `).run(sha('src-loop'), nowIso, nowIso);

  const sid = sessionStore.create({ title: 'loop budget generation test' }).id;
  const coldText = '故障根因 QUASAR-7741：冷库换出记录表明主备节点心跳超时阈值锁定为 4200ms，且必须启用双向校验。';
  const rid = Number(db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-loop', 0, 1, ?, ?, 'ws-loop', 15, 1, 'loop.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `).run(nowIso, sid, coldText.length, coldText, sha(coldText)).lastInsertRowid);
  const built = buildSearchText(coldText);
  db.prepare('INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)')
    .run(rid, built.searchText, coldText, 'src-loop', 0, sid, 15);
  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  kernel = createEchoMemoryKernel({ dataDir: dir, db });
  const recallSpyCalls = [];
  const origRecall = kernel.recall;
  const wrappedKernel = {
    ...kernel,
    async recall(args) {
      recallSpyCalls.push(args);
      return origRecall(args);
    },
  };

  let capturedTailText = '';
  const mockLlm = {
    provider: 'mock',
    protocol: 'openai',
    model: 'mock-gpt',
    ready: () => true,
    resolveProfile: () => ({ id: 'mock', protocol: 'openai', model: 'mock-gpt', reasoningEffort: 'off', maxTokens: 1024 }),
    async chatRetry(_messages, _tools, _onDelta, _retries, callOpts = {}) {
      capturedTailText = String(callOpts?.runtimeTail?.text || '');
      return {
        text: '已收到冷页上下文并完成核验。',
        toolCalls: [],
        usage: { inputTokens: 120, outputTokens: 20, totalTokens: 140 },
      };
    },
  };

  loop = new AgentLoop({
    store: sessionStore,
    llm: mockLlm,
    tools: { specs: () => [], has: () => false },
    config: { context: { windowTokens: 16000, maxTokens: 8000 } },
  });
  loop.__echoKernel = wrappedKernel;
  loop.__pagedOutRegistry = createPagedOutRegistry(64);
  const coldContract = extractPagedOutContract([
    { seq: 15, type: FRAME.ASSISTANT, text: coldText, echoSourceId: 'src-loop', namespace: 'log' },
  ], sid, { contentEpoch: 4, sourceId: 'src-loop', aclScope: 'acl:loop', namespace: 'log' });
  loop.__pagedOutRegistry.record(sid, coldContract.pagedOutBindings);

  sessionStore.append(sid, FRAME.USER, { text: 'QUASAR-7741 主备节点心跳超时阈值是多少？' });
  await loop.turn(sid, () => {}, {
    aclScope: 'acl:loop',
    maxTokens: 8000,
    autoCompact: false,
  });

  // 1) AgentLoop 必须传同一 generationId 与完整 pagedOutBindings 给 echoKernel.recall
  assert.equal(recallSpyCalls.length, 1);
  assert.ok(recallSpyCalls[0].generationId && recallSpyCalls[0].budgetGeneration?.generationId === recallSpyCalls[0].generationId);
  assert.equal(recallSpyCalls[0].pagedOutBindings.length, 1);
  assert.equal(recallSpyCalls[0].pagedOutBindings[0].contentEpoch, 4);

  // 2) 冷回页只经 [COLD_PAGE_IN ...] 统一结算注入一次，绝不经 frozenEchoKernelSection 重复注入
  const markerHits = capturedTailText.split('QUASAR-7741').length - 1;
  assert.equal(markerHits, 1, `冷回页在最终包尾中只能出现 1 次（不得重复注入），实际=${markerHits}`);
  assert.ok(capturedTailText.includes('[COLD_PAGE_IN log:'));

  // 3) 最终发送前结算通过后，冷回页已一次性提交进工作集 activePtrs
  assert.equal(loop.__pagedOutRegistry.getActivePtrs(sid).includes(`log:${sid}#seq=15`), true);

  // 3b) 极端不可行预算（tools 定义远超 maxTokens）时，AgentLoop 绝不可提交冷回页到 activePtrs
  const sidFail = sessionStore.create({ title: 'loop infeasible budget test' }).id;
  const ridFail = Number(db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-loop', 1, 2, ?, ?, 'ws-loop', 25, 1, 'loop.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `).run(nowIso, sidFail, coldText.length, coldText, sha(coldText)).lastInsertRowid);
  db.prepare('INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)')
    .run(ridFail, built.searchText, coldText, 'src-loop', 1, sidFail, 25);
  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  const hugeToolsLoop = new AgentLoop({
    store: sessionStore,
    llm: mockLlm,
    tools: {
      specs: () => [{ name: 'giant_tool', description: 'X'.repeat(12000), parameters: { type: 'object', properties: {} } }],
      has: () => false,
    },
    config: { context: { windowTokens: 4000, maxTokens: 2000 } },
  });
  t.after(() => { try { hugeToolsLoop.dispose(); } catch {} });
  hugeToolsLoop.__echoKernel = kernel;
  hugeToolsLoop.__pagedOutRegistry = createPagedOutRegistry(64);
  const failContract = extractPagedOutContract([
    { seq: 25, type: FRAME.ASSISTANT, text: coldText, echoSourceId: 'src-loop', namespace: 'log' },
  ], sidFail, { contentEpoch: 4, sourceId: 'src-loop', aclScope: 'acl:loop', namespace: 'log' });
  hugeToolsLoop.__pagedOutRegistry.record(sidFail, failContract.pagedOutBindings);
  sessionStore.append(sidFail, FRAME.USER, { text: 'QUASAR-7741 主备节点心跳超时阈值是多少？' });
  await hugeToolsLoop.turn(sidFail, () => {}, {
    aclScope: 'acl:loop',
    maxTokens: 2000,
    autoCompact: false,
  });
  assert.equal(
    hugeToolsLoop.__pagedOutRegistry.getActivePtrs(sidFail).includes(`log:${sidFail}#seq=25`),
    false,
    '工具定义超总预算不可行时，AgentLoop 绝不可把冷回页提交进工作集',
  );

  // 4) P1-04: prepareHarnessContext 在触发自动压缩（两次装配）时，onCommitActivePtrs 整轮只能触发 1 次
  const compSid = sessionStore.create({ title: 'single commit after compact' }).id;
  for (let i = 0; i < 20; i += 1) {
    sessionStore.append(compSid, FRAME.USER, { text: `第 ${i} 轮长对话内容：${'测试上下文压缩与单次提交语义 '.repeat(45)}` });
    sessionStore.append(compSid, FRAME.ASSISTANT, { text: `第 ${i} 轮助手回复：${'记录详细工程排查进展与日志证据 '.repeat(45)}` });
  }
  const compReg = createPagedOutRegistry(64);
  const compSnap = compReg.snapshotGeneration(compSid, { budgetTokens: 6000, caps: { pageInTokens: 400, singlePageTokens: 200 } });
  let commitCallbacks = 0;
  const prepRes = prepareHarnessContext({
    store: sessionStore,
    sessionId: compSid,
    persona: 'System.',
    maxTokens: 6000,
    keepTailFrames: 4,
    compactWatermarkRatio: 0.45,
    autoCompact: true,
    budgetGeneration: compSnap.budgetGeneration,
    stagedPageIns: [{ id: 'cp-1', ptr: `log:${compSid}#seq=999`, text: 'Staged cold page for single commit', tokens: 30 }],
    activePtrs: compReg,
    onCommitActivePtrs: () => { commitCallbacks += 1; },
  });
  assert.ok(prepRes.compacted && prepRes.compacted.compacted, '应触发自动压缩进行二次装配');
  assert.equal(prepRes.budgetSettlement.ok, true);
  assert.equal(commitCallbacks, 1, '即使发生自动压缩二次装配，整轮也只能提交 activePtrs 一次');
  assert.equal(compReg.getActivePtrs(compSid).includes(`log:${compSid}#seq=999`), true);
});
