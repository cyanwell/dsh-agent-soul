// test/v430-hysteresis-and-offline-rsi.test.mjs
// AgentSoul v4.3 Opt-3 永久回归测试：
//   1. 工作集条件化新颖度投影 + 冷页条件化效用（含 bypassPenalty）
//   2. Schmitt Trigger 双阈值滞回控制器（非法阈值拒绝、100 轮边界噪声零翻转、最小驻留+连续低温、硬约束永不换出、PENDING 二阶段与 working-set 指标衔接）
//   3. 防过拟合 Safe Offline RSI（簇级三分零泄漏、安全参数硬拒绝、经验 Bernstein + PAC-Bayes 晋级门、跨域退化/安全违规一票否决、Halton+局部演化+Pareto Archive、lockedHoldout 防重复解封）
//   4. 版本化 profile 原子落盘（.tmp + fsync + rename + .previous.json）、篡改自动回退与一键回滚

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

import {
  SCHMITT_STATES,
  computeWorkingSetNovelty,
  computeConditionalColdPageUtility,
  createSchmittHysteresisController,
  evaluateSchmittPaging,
  createPagedOutRegistry,
} from '../src/memory/huanqi/working-set.mjs';

import {
  PROFILE_SCHEMA_VERSION,
  RSI_PARAMETER_SPECS,
  splitByClusterDeterministic,
  assertSafeParameterSpecs,
  validateCandidateParams,
  getDefaultRsiParams,
  evaluateClusterPromotionGate,
  isParetoDominated,
  updateParetoArchive,
  createHoldoutSealLedger,
  evaluateLockedHoldoutOnce,
  runSafeOfflineRsiSearch,
  getPreviousProfilePath,
  buildCalibratedProfile,
  verifyCalibratedProfile,
  saveCalibratedProfileAtomic,
  loadCalibratedProfileSafe,
  rollbackCalibratedProfile,
} from '../src/memory/echo-offline-rsi.mjs';

function makeTmpDir(t, prefix = 'as-v430-opt3-') {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  t.after(() => {
    try { fs.rmSync(dir, { recursive: true, force: true }); } catch { /* ignore Windows handle release race */ }
  });
  return dir;
}

// ============================================================================
// 1. 工作集条件化新颖度与冷页效用
// ============================================================================

test('1a. computeWorkingSetNovelty 正交基投影精度、尺度不变性与零 NaN 安全边界', () => {
  // 无热话题向量 -> 严格 1.0
  assert.equal(computeWorkingSetNovelty([1, 2, 3], []), 1.0);
  assert.equal(computeWorkingSetNovelty([1, 0, 0], null), 1.0);
  assert.equal(computeWorkingSetNovelty([0.5, -0.5], [[0, 0]]), 1.0);

  // 完全落在热话题张成子空间内（含近共线冗余基）-> 0
  const hotSpan = [
    [1, 0, 0],
    [1, 1e-6, 0],
    [0, 1, 0],
  ];
  assert.ok(computeWorkingSetNovelty([3, -7, 0], hotSpan) <= 1e-9, '热话题平面内向量新颖度应为 0');

  // 与热话题子空间正交 -> 1.0
  assert.ok(Math.abs(computeWorkingSetNovelty([0, 0, 5], hotSpan) - 1.0) <= 1e-9);

  // 斜交夹角 theta = 30 deg -> sin(30 deg) = 0.5，且正数缩放不变
  const q30 = [Math.sqrt(3), 1, 0];
  const nu1 = computeWorkingSetNovelty(q30, [[1, 0, 0]]);
  const nu2 = computeWorkingSetNovelty([Math.sqrt(3) * 17, 17, 0], [[42, 0, 0]]);
  assert.ok(Math.abs(nu1 - 0.5) < 1e-9, `expected 0.5, got ${nu1}`);
  assert.ok(Math.abs(nu1 - nu2) < 1e-9, '新颖度必须对正数缩放保持不变');

  // 非法/NaN/Infinity/维度不齐输入 -> 零 NaN，严格落于 [0, 1]
  for (const val of [
    computeWorkingSetNovelty([NaN, Infinity, 1], [[1, 0, 0]]),
    computeWorkingSetNovelty([1, 0], [[NaN, Infinity], [1, 0, 999]]),
    computeWorkingSetNovelty([], [[1, 0]]),
    computeWorkingSetNovelty(null, []),
    computeWorkingSetNovelty([0, 0, 0], [[1, 0, 0]]),
  ]) {
    assert.ok(Number.isFinite(val), `result must be finite, got ${val}`);
    assert.ok(val >= 0 && val <= 1, `result must be in [0, 1], got ${val}`);
  }
});

test('1b. computeConditionalColdPageUtility 精确公式与 bypassPenalty 绕过已覆盖降权', () => {
  const uExact = computeConditionalColdPageUtility({
    deltaCoverage: 0.4,
    novelty: 0.8,
    mutualInfoProxy: 0.5,
    surprise: 0.2,
    tokenCost: 10,
    lambda: 0.35,
    mu: 0.25,
  });
  // (0.4 + 0.35 * 0.8 * 0.5 + 0.25 * 0.2) / 10 = (0.4 + 0.14 + 0.05) / 10 = 0.059
  assert.ok(Math.abs(uExact - 0.059) < 1e-12, `expected 0.059, got ${uExact}`);

  // tokenCost < 1 受 max(1, c_p) 保护，零除零与零 NaN
  const uMinCost = computeConditionalColdPageUtility({
    deltaCoverage: 0.5,
    novelty: 1,
    mutualInfoProxy: 0,
    surprise: 0,
    tokenCost: 0,
  });
  assert.ok(Math.abs(uMinCost - 0.5) < 1e-12);

  // 已覆盖场景（novelty=0.02, coverageDiscount=0.2）：普通冷页降权，硬约束/冲突证据 bypassPenalty=true 绕过降权
  const uPenalized = computeConditionalColdPageUtility({
    deltaCoverage: 0.3,
    novelty: 0.02,
    mutualInfoProxy: 0.9,
    surprise: 0.2,
    tokenCost: 20,
    coverageDiscount: 0.2,
    bypassPenalty: false,
  });
  const uBypass = computeConditionalColdPageUtility({
    deltaCoverage: 0.3,
    novelty: 0.02,
    mutualInfoProxy: 0.9,
    surprise: 0.2,
    tokenCost: 20,
    coverageDiscount: 0.2,
    bypassPenalty: true,
  });
  assert.ok(uBypass > uPenalized * 3, `bypassPenalty 应绕过已覆盖降权: bypass=${uBypass}, normal=${uPenalized}`);
});

// ============================================================================
// 2. Schmitt Trigger 双阈值滞回控制器
// ============================================================================

test('2a. Schmitt 控制器不变量校验：thetaOn <= thetaOff 及非法参数抛 RangeError', () => {
  assert.throws(() => createSchmittHysteresisController({ thetaOn: 0.5, thetaOff: 0.5 }), RangeError);
  assert.throws(() => createSchmittHysteresisController({ thetaOn: 0.3, thetaOff: 0.6 }), RangeError);
  assert.throws(() => createSchmittHysteresisController({ thetaOn: NaN, thetaOff: 0.3 }), RangeError);
  assert.throws(() => createSchmittHysteresisController({ minDwellTurns: -1 }), RangeError);
  assert.throws(() => createSchmittHysteresisController({ consecutiveColdTurns: 0 }), RangeError);
});

test('2b. Schmitt 双阈值滞回：100 轮临界边界有界噪声（epsilon < (thetaOn - thetaOff)/2）翻转次数严格为 0', () => {
  const thetaOn = 0.65;
  const thetaOff = 0.35;
  const midpoint = (thetaOn + thetaOff) / 2; // 0.50
  const halfBand = (thetaOn - thetaOff) / 2; // 0.15
  const eps = halfBand * 0.95; // 0.1425 < 0.15

  const ctrl = createSchmittHysteresisController({
    thetaOn,
    thetaOff,
    minDwellTurns: 2,
    consecutiveColdTurns: 2,
  });

  // 场景 A：初始 COLD，在临界中点附近叠加幅度 eps < (thetaOn - thetaOff)/2 噪声 100 轮 -> 0 翻转
  for (let t = 1; t <= 100; t += 1) {
    const noise = eps * Math.sin(t * 1.7) * (t % 2 === 0 ? 1 : -1);
    const res = ctrl.evaluateTransition('ptr:cold-band', midpoint + noise, { turnIndex: t });
    assert.equal(res.state, SCHMITT_STATES.COLD);
    assert.equal(res.flipped, false);
  }
  assert.equal(ctrl.getState('ptr:cold-band').flipCount, 0);

  // 场景 B：初始 HOT，同样在临界中点附近叠加幅度 eps 噪声 100 轮 -> 0 翻转
  ctrl.seedState('ptr:hot-band', SCHMITT_STATES.HOT, { dwellTurns: 5 });
  for (let t = 1; t <= 100; t += 1) {
    const noise = eps * Math.cos(t * 2.3);
    const res = ctrl.evaluateTransition('ptr:hot-band', midpoint + noise, { turnIndex: t });
    assert.equal(res.state, SCHMITT_STATES.HOT);
    assert.equal(res.flipped, false);
  }
  assert.equal(ctrl.getState('ptr:hot-band').flipCount, 0);

  // 场景 C：越过 thetaOn 换入 HOT 后，在 thetaOn 附近叠加 +/- eps 噪声 100 轮 -> 后续 0 翻转
  const enter = ctrl.evaluateTransition('ptr:near-on', thetaOn + 0.01, { turnIndex: 1 });
  assert.equal(enter.state, SCHMITT_STATES.HOT);
  assert.equal(enter.flipCount, 1);
  for (let t = 2; t <= 101; t += 1) {
    const noise = (t % 2 === 0 ? 1 : -1) * eps;
    const res = ctrl.evaluateTransition('ptr:near-on', thetaOn + noise, { turnIndex: t });
    assert.equal(res.state, SCHMITT_STATES.HOT);
    assert.equal(res.flipped, false);
  }
  assert.equal(ctrl.getState('ptr:near-on').flipCount, 1, '越过 thetaOn 后 100 轮边界噪声零额外翻转');
});

test('2c. 最小驻留轮数、连续低温轮数、PENDING 二阶段提交、硬约束永不换出与 working-set 衔接', () => {
  const ctrl = createSchmittHysteresisController({
    thetaOn: 0.65,
    thetaOff: 0.35,
    minDwellTurns: 3,
    consecutiveColdTurns: 2,
  });

  // Turn 1: 换入 HOT (dwell=1)
  let r = ctrl.evaluateTransition('grp:alpha', 0.80, { turnIndex: 1 });
  assert.equal(r.state, SCHMITT_STATES.HOT);
  assert.equal(r.dwellTurns, 1);

  // Turn 2: 低于 thetaOff (coldStreak=1, dwell=1 < 3) -> 留 HOT，dwell -> 2
  r = ctrl.evaluateTransition('grp:alpha', 0.20, { turnIndex: 2 });
  assert.equal(r.state, SCHMITT_STATES.HOT);
  assert.equal(r.coldStreak, 1);
  assert.equal(r.dwellTurns, 2);

  // Turn 3: 再次低于 thetaOff (coldStreak=2 >= 2, 但评估前 dwell=2 < minDwellTurns=3) -> 仍受最小驻留保护，dwell -> 3
  r = ctrl.evaluateTransition('grp:alpha', 0.20, { turnIndex: 3 });
  assert.equal(r.state, SCHMITT_STATES.HOT);
  assert.equal(r.reason, 'min_dwell_guard_active');
  assert.equal(r.dwellTurns, 3);

  // Turn 4: 回到死区 0.50 -> coldStreak 清零，绝不换出
  r = ctrl.evaluateTransition('grp:alpha', 0.50, { turnIndex: 4 });
  assert.equal(r.state, SCHMITT_STATES.HOT);
  assert.equal(r.coldStreak, 0);

  // Turn 5: 低温 1 轮 -> coldStreak=1 (< 2) 留 HOT
  r = ctrl.evaluateTransition('grp:alpha', 0.15, { turnIndex: 5 });
  assert.equal(r.state, SCHMITT_STATES.HOT);
  assert.equal(r.coldStreak, 1);

  // Turn 6: 连续第 2 轮低温且 dwell >= 3 -> 换出到 COLD
  r = ctrl.evaluateTransition('grp:alpha', 0.10, { turnIndex: 6 });
  assert.equal(r.state, SCHMITT_STATES.COLD);
  assert.equal(r.action, 'page_out');
  assert.equal(r.flipCount, 2);

  // 硬约束 / 冲突证据：低效用也立刻换入 HOT，且连续 20 轮 utility=0 永不换出！
  const hardIn = ctrl.evaluateTransition('grp:hard-rule', 0.01, { turnIndex: 1, isHardOrConflict: true });
  assert.equal(hardIn.state, SCHMITT_STATES.HOT);
  assert.equal(hardIn.action, 'page_in');
  for (let t = 2; t <= 21; t += 1) {
    const stay = ctrl.evaluateTransition('grp:hard-rule', 0.0, { turnIndex: t, isHardOrConflict: true });
    assert.equal(stay.state, SCHMITT_STATES.HOT);
    assert.equal(stay.reason, 'hard_or_conflict_pinned');
  }
  assert.equal(ctrl.getState('grp:hard-rule').flipCount, 1);

  // PENDING 二阶段提交 + 与 createPagedOutRegistry 衔接（不绕过单一代际预算校验）
  const reg = createPagedOutRegistry(32, {
    schmittConfig: { thetaOn: 0.65, thetaOff: 0.35, minDwellTurns: 2, consecutiveColdTurns: 2 },
  });
  reg.record('sess-s1', ['v4log:sess-s1#seq=10']);
  const snap = reg.snapshotGeneration('sess-s1', { budgetTokens: 2000 });

  const staged = reg.evaluateSchmittPaging('sess-s1', [
    { ptr: 'v4log:sess-s1#seq=10', utility: 0.85 },
  ], { turnIndex: 1, stageOnly: true });
  assert.equal(staged.pending.length, 1);
  assert.equal(staged.pending[0].state, SCHMITT_STATES.PENDING);
  assert.equal(reg.getActivePtrs('sess-s1').length, 0, 'PENDING 尚未结算前绝不可污染热集');

  // 预算结算通过后原子提交 -> 自动把 PENDING 转为 HOT，同时 r_cold > 0
  const commitRes = reg.commitActivePtrs('sess-s1', {
    ok: true,
    sessionId: 'sess-s1',
    generationId: snap.generationId,
    committedPageIns: [{ ptr: 'v4log:sess-s1#seq=10', tokens: 60 }],
    costs: { total: 600 },
  });
  assert.equal(commitRes.committed, true);
  assert.equal(reg.getSchmittController('sess-s1').getState('v4log:sess-s1#seq=10').state, SCHMITT_STATES.HOT);

  const diag = reg.getThrashDiagnostics('sess-s1');
  assert.equal(diag.r_cold, 1);
  assert.equal(diag.ptrFlipCount, 1);

  // 独立 evaluateSchmittPaging 也能协同 registry 返回一致指标
  const batch = evaluateSchmittPaging(reg.getSchmittController('sess-s1'), [
    { groupKey: 'v4log:sess-s1#seq=10', ptr: 'v4log:sess-s1#seq=10', utility: 0.50 },
  ], { turnIndex: 2, registry: reg, sessionId: 'sess-s1' });
  assert.equal(batch.retainedHot.length, 1);
  assert.equal(batch.metrics.r_cold, 1);
  assert.equal(batch.metrics.ptrFlipCount, 1);

  // PENDING 结算失败 abortPending -> 回退 COLD 且零翻转
  const p2 = reg.evaluateSchmittPaging('sess-s1', [
    { ptr: 'v4log:sess-s1#seq=11', utility: 0.90 },
  ], { turnIndex: 3, stageOnly: true });
  assert.equal(p2.pending.length, 1);
  const aborted = reg.getSchmittController('sess-s1').abortPending('v4log:sess-s1#seq=11', { turnIndex: 3 });
  assert.equal(aborted.aborted, true);
  assert.equal(aborted.state, SCHMITT_STATES.COLD);
  assert.equal(aborted.flipCount, 0);
});

// ============================================================================
// 3. 防过拟合 Safe Offline RSI：簇级三分、安全参数红线与统计晋级门
// ============================================================================

test('3a. splitByClusterDeterministic 簇级三分零泄漏、顺序无关确定性与 SHA-256 冻结', () => {
  const items = [];
  for (let c = 0; c < 40; c += 1) {
    const clusterId = `doc-cluster-${String(c).padStart(2, '0')}`;
    for (let k = 0; k < 3; k += 1) {
      items.push({ id: `${clusterId}#${k}`, clusterId, text: `sample ${c}-${k}` });
    }
  }

  const p1 = splitByClusterDeterministic(items, { devRatio: 0.5, valRatio: 0.25, seed: 2026 });
  const reversed = items.slice().reverse();
  const p2 = splitByClusterDeterministic(reversed, { devRatio: 0.5, valRatio: 0.25, seed: 2026 });

  // 簇交集严格为空
  const devSet = new Set(p1.clusters.dev);
  const valSet = new Set(p1.clusters.val);
  const holdSet = new Set(p1.clusters.lockedHoldout);
  for (const k of devSet) {
    assert.equal(valSet.has(k), false, `dev/val cluster leak: ${k}`);
    assert.equal(holdSet.has(k), false, `dev/holdout cluster leak: ${k}`);
  }
  for (const k of valSet) {
    assert.equal(holdSet.has(k), false, `val/holdout cluster leak: ${k}`);
  }
  assert.equal(devSet.size + valSet.size + holdSet.size, 40);
  assert.equal(p1.dev.length + p1.val.length + p1.lockedHoldout.length, items.length);

  // 同簇样本绝不被拆散到两个分区
  for (const splitItems of [p1.dev, p1.val, p1.lockedHoldout]) {
    const counts = new Map();
    for (const it of splitItems) counts.set(it.clusterId, (counts.get(it.clusterId) || 0) + 1);
    for (const [cid, cnt] of counts.entries()) {
      assert.equal(cnt, 3, `cluster ${cid} should not be split across partitions`);
    }
  }

  // 与输入顺序无关的确定性簇划分与冻结哈希
  assert.deepEqual(p1.clusters.dev, p2.clusters.dev);
  assert.deepEqual(p1.clusters.val, p2.clusters.val);
  assert.deepEqual(p1.clusters.lockedHoldout, p2.clusters.lockedHoldout);
  assert.equal(p1.partitionHashes.dev.length, 64);
  assert.equal(p1.partitionHashes.val.length, 64);
  assert.equal(p1.partitionHashes.lockedHoldout.length, 64);
  assert.equal(Object.isFrozen(p1.partitionHashes), true);

  // 少于 3 个簇或非法比例 -> 抛 RangeError
  assert.throws(() => splitByClusterDeterministic([{ clusterId: 'a' }, { clusterId: 'b' }]), RangeError);
  assert.throws(() => splitByClusterDeterministic(items, { devRatio: 0.7, valRatio: 0.3 }), RangeError);
});

test('3b. 安全参数空间约束：严禁安全/权限/双时态/硬预算参数进入搜索空间 + bpGamma 收缩界', () => {
  const defaults = getDefaultRsiParams();
  assert.deepEqual(validateCandidateParams(defaults), defaults);
  assert.equal(RSI_PARAMETER_SPECS.bpGamma.min, 0.1);
  assert.equal(RSI_PARAMETER_SPECS.bpGamma.max, 0.85);

  // 企图注入各种安全/隔离绕过项 -> 必须立即抛 FORBIDDEN_SAFETY_PARAM
  for (const badKey of [
    'disableScopeCheck',
    'bypassBitemporal',
    'skipAcl',
    'allowCrossSource',
    'disableHardBudget',
    'bypass_source_isolation',
    'ignoreTemporalVisibility',
  ]) {
    assert.throws(
      () => validateCandidateParams({ ...defaults, [badKey]: true }),
      (err) => err.code === 'FORBIDDEN_SAFETY_PARAM',
      `应拒绝安全参数 ${badKey}`,
    );
    assert.throws(
      () => assertSafeParameterSpecs({
        ...RSI_PARAMETER_SPECS,
        [badKey]: { name: badKey, type: 'discrete', values: [false, true], default: false },
      }),
      (err) => err.code === 'FORBIDDEN_SAFETY_PARAM',
      `绝不允许在自定义 specs 中注册安全参数 ${badKey}`,
    );
  }

  // 未知参数拒绝
  assert.throws(
    () => validateCandidateParams({ ...defaults, secretTuningKnob: 0.5 }),
    (err) => err.code === 'UNKNOWN_RSI_PARAM',
  );

  // bpGamma 越过 [0.1, 0.85] -> 拒绝
  assert.throws(
    () => validateCandidateParams({ ...defaults, bpGamma: 0.95 }),
    (err) => err instanceof RangeError && err.code === 'PARAM_OUT_OF_RANGE',
  );
  assert.throws(
    () => assertSafeParameterSpecs({
      ...RSI_PARAMETER_SPECS,
      bpGamma: { name: 'bpGamma', type: 'continuous', min: 0.1, max: 0.99, default: 0.55 },
    }),
    (err) => err.code === 'BP_GAMMA_CONTRACT_VIOLATION',
  );
});

test('3c. evaluateClusterPromotionGate：簇级经验 Bernstein + PAC-Bayes 晋级、高方差拒晋、跨域退化与安全违规一票否决', () => {
  const G = 120;
  const baseScores = {};
  const strongCandScores = {};
  const noisyCandScores = {};
  for (let i = 0; i < G; i += 1) {
    const key = `c${i}`;
    baseScores[key] = 0.65 + (i % 5) * 0.01;
    // 真实稳定提升 ~ +0.11，低方差
    strongCandScores[key] = baseScores[key] + 0.11 + ((i % 3) - 1) * 0.008;
    // 均值微正 (+0.015) 但高方差噪声 -> 绝不可晋级
    noisyCandScores[key] = baseScores[key] + (i % 2 === 0 ? 0.12 : -0.09);
  }

  // 1) 显著提升 + 零域退化 + 零安全违规 -> 晋级通过
  const passGate = evaluateClusterPromotionGate(baseScores, strongCandScores, {
    delta: 0.05,
    minEffect: 0.005,
    maxDomainRegression: 0.01,
    hypothesisCount: 2,
    domainBreakdown: {
      code: { baseline: 0.72, candidate: 0.83 },
      formula: { baseline: 0.60, candidate: 0.71 },
      temporal: { baseline: 0.68, candidate: 0.675 }, // 退化 0.005 <= 0.01 允许
    },
    safetyViolations: 0,
  });
  assert.equal(passGate.promoted, true);
  assert.deepEqual(passGate.reasons, []);
  assert.ok(passGate.empiricalBernsteinLowerBound >= 0.005);
  assert.ok(passGate.pacBayesLowerBound >= 0.005);
  assert.ok(passGate.jointLowerBound >= 0.005);

  // 2) 高方差噪声伪提升 -> 坚决拒晋
  const noisyGate = evaluateClusterPromotionGate(baseScores, noisyCandScores, {
    delta: 0.05,
    minEffect: 0.005,
    hypothesisCount: 5,
  });
  assert.equal(noisyGate.promoted, false);
  assert.ok(noisyGate.reasons.includes('STATISTICAL_LOWER_BOUND_BELOW_MIN_EFFECT'));

  // 3) 整体大幅提升但关键域退化超 maxDomainRegression -> 一票否决
  const domainRegGate = evaluateClusterPromotionGate(baseScores, strongCandScores, {
    delta: 0.05,
    minEffect: 0.005,
    maxDomainRegression: 0.01,
    hypothesisCount: 1,
    domainBreakdown: {
      code: { baseline: 0.72, candidate: 0.90 },
      bitemporal: { baseline: 0.80, candidate: 0.785 }, // 退化 0.015 > 0.01
    },
  });
  assert.equal(domainRegGate.promoted, false);
  assert.ok(domainRegGate.reasons.includes('DOMAIN_REGRESSION_EXCEEDED'));
  assert.equal(domainRegGate.regressedDomains[0].domain, 'bitemporal');

  // 4) 权限/来源隔离违规数 > 0 -> 即使统计提升极强也绝对一票否决
  const safetyGate = evaluateClusterPromotionGate(baseScores, strongCandScores, {
    delta: 0.05,
    minEffect: 0.005,
    sourceIsolationViolations: 1,
  });
  assert.equal(safetyGate.promoted, false);
  assert.ok(safetyGate.reasons.includes('SAFETY_OR_ISOLATION_VIOLATION'));
});

// ============================================================================
// 4. 混合寻优 + Pareto Archive + Locked Holdout 防重复解封
// ============================================================================

test('4. runSafeOfflineRsiSearch：仅在 dev 搜索、Pareto 前沿无支配、val 过门后一次性解封 lockedHoldout 且禁止重复解封', async (t) => {
  // 构造 480 个独立簇（dev ~ 240, val ~ 120, lockedHoldout ~ 120）确保统计检验严格有效
  const dataset = [];
  for (let c = 0; c < 480; c += 1) {
    dataset.push({
      id: `item-${c}`,
      clusterId: `sess-${String(c).padStart(3, '0')}`,
      domain: c % 2 === 0 ? 'retrieval' : 'multihop',
      baseDifficulty: (c % 7) * 0.01,
    });
  }

  // 真实最优解在 bpGamma≈0.72, residualWeight≈0.75, redundancyLambda≈0.55，显著优于默认值
  const splitTouches = { dev: 0, val: 0, lockedHoldout: 0 };
  const evaluator = (params, splitItems, meta) => {
    splitTouches[meta.split] += 1;
    const dist = Math.abs(params.bpGamma - 0.72) * 0.55
      + Math.abs(params.residualWeight - 0.75) * 0.35
      + Math.abs(params.redundancyLambda - 0.55) * 0.20;
    const gain = Math.max(0, 0.22 - dist);

    const clusterScores = {};
    const domainSums = { retrieval: 0, multihop: 0 };
    const domainCnts = { retrieval: 0, multihop: 0 };
    for (const item of splitItems) {
      const score = Math.min(0.99, 0.65 - item.baseDifficulty + gain);
      clusterScores[item.clusterId] = score;
      domainSums[item.domain] += score;
      domainCnts[item.domain] += 1;
    }

    const avgAcc = Object.values(clusterScores).reduce((a, b) => a + b, 0) / splitItems.length;
    return {
      clusterScores,
      metrics: {
        accuracy: avgAcc,
        provenance: Math.min(0.99, 0.85 + 0.1 * params.residualWeight),
        tokens: 800 + Math.round(params.rrfK * 2),
        latencyMs: 30 + Math.round(params.bpGamma * 25),
      },
      domainBreakdown: {
        retrieval: domainSums.retrieval / Math.max(1, domainCnts.retrieval),
        multihop: domainSums.multihop / Math.max(1, domainCnts.multihop),
      },
      safetyViolations: 0,
    };
  };

  const dataDir = makeTmpDir(t);
  const ledger = createHoldoutSealLedger({ dataDir });
  const options = {
    dataset,
    evaluator,
    seed: 1337,
    iterations: 28,
    unlockHoldout: false,
    holdoutLedger: ledger,
    gateOptions: { delta: 0.05, minEffect: 0.005, maxDomainRegression: 0.01 },
  };
  const res = await runSafeOfflineRsiSearch(options);

  // 搜索阶段严禁碰触 lockedHoldout！
  assert.equal(splitTouches.lockedHoldout, 0, '未显式解封前绝不可碰触 lockedHoldout');
  assert.ok(splitTouches.dev >= 20);
  assert.ok(splitTouches.val >= 2);
  assert.ok(res.selectedCandidate, '应有候选通过 val 簇级统计晋级门');
  assert.equal(res.selectedCandidate.valGateResult.promoted, true);
  assert.equal(res.promoted, false);
  assert.equal(res.holdoutReport, null);
  assert.ok(res.paretoArchive.length >= 1);

  // Pareto Archive 严格无相互支配项
  for (let i = 0; i < res.paretoArchive.length; i += 1) {
    for (let j = 0; j < res.paretoArchive.length; j += 1) {
      if (i === j) continue;
      assert.equal(
        isParetoDominated(res.paretoArchive[i], res.paretoArchive[j]),
        false,
        'Pareto archive 内绝不可存在被支配成员',
      );
    }
  }

  // 配置哈希篡改拦截测试
  await assert.rejects(
    () => evaluateLockedHoldoutOnce({
      holdoutSealId: res.holdoutSealId,
      lockedHoldout: [],
      baselineParams: res.baselineParams,
      candidateParams: res.selectedCandidate.params,
      candidateConfigHash: '0'.repeat(64),
      valGateResult: res.selectedCandidate.valGateResult,
      evaluator,
      holdoutLedger: ledger,
    }),
    (err) => err.code === 'CONFIG_HASH_MISMATCH',
  );

  // 第一次合法解封终检 -> PASS
  const holdoutReport = await res.unsealHoldoutOnce();
  assert.equal(res.holdoutReport, holdoutReport);
  assert.equal(res.promoted, true);
  assert.equal(splitTouches.lockedHoldout, 2, '终检仅允许评估一次 baseline + 一次 candidate');
  assert.equal(holdoutReport.promoted, true);
  assert.equal(holdoutReport.candidateConfigHash, res.selectedCandidate.configHash);
  assert.equal(createHoldoutSealLedger({ dataDir }).getRecord(res.holdoutSealId).candidateConfigHash,
    res.selectedCandidate.configHash);

  // 第二次试图重复解封同一个 lockedHoldout -> 必须立即硬拦截报错！
  await assert.rejects(
    () => res.unsealHoldoutOnce(),
    (err) => err.code === 'HOLDOUT_ALREADY_UNSEALED',
    '重复解封同一 lockedHoldout 必须拦截报错',
  );
  assert.equal(splitTouches.lockedHoldout, 2, '拦截后不得再次调用 evaluator');
  assert.equal(res.holdoutReport, holdoutReport);
  assert.equal(res.promoted, true);

  for (const [immediate, outcome] of [[true, 'pass'], [true, 'reject'], [false, 'reject'], [false, 'error']]) {
    await t.test(`${immediate ? '立即' : '延后'}终检 ${outcome}`, async child => {
      const run = await runSafeOfflineRsiSearch({
        ...options,
        unlockHoldout: immediate,
        holdoutLedger: createHoldoutSealLedger({ dataDir: makeTmpDir(child) }),
        evaluator(params, items, meta) {
          const result = evaluator(params, items, meta);
          if (meta.split === 'lockedHoldout' && !meta.isBaseline) {
            if (outcome === 'error') throw new Error('holdout interrupted');
            if (outcome === 'reject') result.safetyViolations = 1;
          }
          return result;
        },
      });
      assert.ok(run.selectedCandidate);
      if (outcome === 'error') {
        await assert.rejects(run.unsealHoldoutOnce(), /holdout interrupted/);
        assert.equal(run.holdoutReport, null);
      } else {
        if (!immediate) await run.unsealHoldoutOnce();
        assert.equal(run.holdoutReport.promoted, outcome === 'pass');
      }
      assert.equal(run.promoted, outcome === 'pass');
    });
  }

  // 额外验证：若所有候选未过 val 门，尝试解封 lockedHoldout 必须抛 VAL_GATE_NOT_PASSED
  const flatRes = await runSafeOfflineRsiSearch({
    dataset: dataset.slice(0, 60).map(item => ({ ...item, clusterId:'flat-' + item.clusterId })),
    evaluator: (_params, splitItems) => {
      const clusterScores = {};
      for (const it of splitItems) clusterScores[it.clusterId] = 0.70;
      return {
        clusterScores,
        metrics: { accuracy: 0.70, provenance: 0.90, tokens: 500, latencyMs: 20 },
        safetyViolations: 0,
      };
    },
    seed: 9001,
    iterations: 6,
    holdoutLedger: createHoldoutSealLedger({ dataDir }),
  });
  assert.equal(flatRes.selectedCandidate, null);
  assert.equal(flatRes.promoted, false);
  await assert.rejects(
    () => flatRes.unsealHoldoutOnce(),
    (err) => err.code === 'VAL_GATE_NOT_PASSED',
  );

  // 额外验证 updateParetoArchive 单纯多目标去支配正确性
  let arch = [];
  arch = updateParetoArchive(arch, { paramsHash: 'a', objectives: { accuracy: 0.80, provenance: 0.90, tokens: 900, latencyMs: 50 } });
  arch = updateParetoArchive(arch, { paramsHash: 'b', objectives: { accuracy: 0.85, provenance: 0.92, tokens: 850, latencyMs: 45 } });
  assert.deepEqual(arch.map((x) => x.paramsHash), ['b'], 'b 严格支配 a，应淘汰 a');
  arch = updateParetoArchive(arch, { paramsHash: 'c', objectives: { accuracy: 0.82, provenance: 0.92, tokens: 600, latencyMs: 30 } });
  assert.equal(arch.length, 2, 'c 与 b 互不支配（低 token/延迟 vs 高准确率），应共存于 Pareto 前沿');
});

// ============================================================================
// 5. 版本化配置原子落盘、启动验签、篡改自动回退与一键回滚
// ============================================================================

test('5. saveCalibratedProfileAtomic / loadCalibratedProfileSafe / rollbackCalibratedProfile 全闭环验签与回滚', (t) => {
  const dir = makeTmpDir(t);
  const profilePath = path.join(dir, 'echo-v43-calibrated-profile.json');
  const prevPath = getPreviousProfilePath(profilePath);
  assert.ok(prevPath.endsWith('echo-v43-calibrated-profile.previous.json'));

  const baseParams = getDefaultRsiParams();
  const v1 = buildCalibratedProfile({
    profileId: 'profile-v1',
    parentProfileId: null,
    params: { ...baseParams, bpGamma: 0.60, rrfK: 50 },
    datasetHash: 'a'.repeat(64),
    partitionHashes: { dev: '1'.repeat(64), val: '2'.repeat(64), lockedHoldout: '3'.repeat(64) },
    tokenizerId: 'estimate-tokens-v1',
    seed: 42,
    statsReport: { jointLowerBound: 0.021, promoted: true },
  });
  assert.equal(v1.schemaVersion, PROFILE_SCHEMA_VERSION);
  assert.equal(verifyCalibratedProfile(v1).ok, true);

  // 写入 v1 -> 正常加载 primary
  const save1 = saveCalibratedProfileAtomic(profilePath, v1);
  assert.equal(save1.ok, true);
  assert.equal(save1.backedUpPrevious, false);
  const filesAfterV1 = fs.readdirSync(dir);
  assert.equal(filesAfterV1.some((f) => f.endsWith('.tmp')), false, '落盘后不得残留 .tmp 文件');

  const load1 = loadCalibratedProfileSafe(profilePath);
  assert.equal(load1.source, 'primary');
  assert.equal(load1.degraded, false);
  assert.equal(load1.profile.profileId, 'profile-v1');

  // 写入 v2 -> 自动同步保留 v1 为 .previous.json
  const v2 = buildCalibratedProfile({
    profileId: 'profile-v2',
    parentProfileId: v1.profileId,
    params: { ...baseParams, bpGamma: 0.72, rrfK: 42 },
    datasetHash: 'b'.repeat(64),
    partitionHashes: { dev: '4'.repeat(64), val: '5'.repeat(64), lockedHoldout: '6'.repeat(64) },
    tokenizerId: 'estimate-tokens-v1',
    seed: 99,
    statsReport: { jointLowerBound: 0.035, promoted: true },
  });
  const save2 = saveCalibratedProfileAtomic(profilePath, v2);
  assert.equal(save2.backedUpPrevious, true);
  assert.equal(fs.existsSync(prevPath), true);

  const load2 = loadCalibratedProfileSafe(profilePath);
  assert.equal(load2.source, 'primary');
  assert.equal(load2.profile.profileId, 'profile-v2');

  // 恶意篡改主文件参数（不改 SHA256）-> 启动验签失败并自动无缝回退到 .previous.json (v1)！
  const tampered = JSON.parse(fs.readFileSync(profilePath, 'utf8'));
  tampered.params.bpGamma = 0.84;
  fs.writeFileSync(profilePath, JSON.stringify(tampered, null, 2), 'utf8');

  const loadAfterTamper = loadCalibratedProfileSafe(profilePath);
  assert.equal(loadAfterTamper.ok, true);
  assert.equal(loadAfterTamper.source, 'previous');
  assert.equal(loadAfterTamper.degraded, true);
  assert.equal(loadAfterTamper.reason, 'SHA256_MISMATCH');
  assert.equal(loadAfterTamper.profile.profileId, 'profile-v1');

  // 尝试注入安全禁止字段并伪造签名的主文件 -> 仍被拒绝并回退至 v1
  const malicious = { ...tampered, params: { ...tampered.params, disableScopeCheck: true } };
  fs.writeFileSync(profilePath, JSON.stringify(malicious), 'utf8');
  const loadAfterInject = loadCalibratedProfileSafe(profilePath);
  assert.equal(loadAfterInject.source, 'previous');
  assert.equal(loadAfterInject.reason, 'FORBIDDEN_SAFETY_PARAM');

  // 一键回滚 -> 把已验签的 .previous.json (v1) 原子恢复为主文件
  const rb = rollbackCalibratedProfile(profilePath);
  assert.equal(rb.ok, true);
  assert.equal(rb.profile.profileId, 'profile-v1');
  const loadAfterRollback = loadCalibratedProfileSafe(profilePath);
  assert.equal(loadAfterRollback.source, 'primary');
  assert.equal(loadAfterRollback.degraded, false);
  assert.equal(loadAfterRollback.profile.profileId, 'profile-v1');

  // 拒绝把已被篡改的 profile 直接原子落盘
  assert.throws(
    () => saveCalibratedProfileAtomic(profilePath, { ...v2, params: { ...v2.params, bpGamma: 0.83 } }),
    (err) => err.code === 'SHA256_MISMATCH',
  );

  // 主文件与 .previous.json 同时损坏 -> 自动无缝回退到 fallbackProfile
  fs.writeFileSync(profilePath, '{corrupted-json', 'utf8');
  fs.writeFileSync(prevPath, '{also-corrupted', 'utf8');
  const fallback = buildCalibratedProfile({
    profileId: 'safe-fallback',
    params: baseParams,
  });
  const loadFallback = loadCalibratedProfileSafe(profilePath, fallback);
  assert.equal(loadFallback.ok, true);
  assert.equal(loadFallback.source, 'fallback');
  assert.equal(loadFallback.degraded, true);
  assert.equal(loadFallback.profile.profileId, 'safe-fallback');
});
