import { fingerprintDarwinDataset, getDarwinApprovalBinding, darwinApprovalPayload } from '../src/db/echo-evolution.mjs';
// test/v262-darwin-echo-evolution.test.mjs —— Darwin-ECHO 权重竞争进化 + LLM 判官双序盲评回归测试
// 全程只在 os.tmpdir() 隔离目录运行，绝不触碰生产数据，绝不发起任何外部网络调用。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import {
  DEFAULT_ECHO_GENOME,
  GENOME_BOUNDS,
  INTENT_KEYS,
  MAX_GENOME_HISTORY,
  HARD_LLM_JUDGE_MAX_CASES,
  createSeededRng,
  validateAndClampGenome,
  mutateGenome,
  crossoverGenome,
  computeObjectiveFitness,
  checkHardRegression,
  sanitizeForLlmJudge,
  parseLlmJudgeResponse,
  runLlmJudgePairwise,
  loadActiveGenome,
  saveActiveGenome,
  rollbackGenome,
  runEvolutionCycle,
} from '../src/db/echo-evolution.mjs';
import {
  RRF_K,
  echoHybridSearch,
  setDefaultEchoGenome,
  getDefaultEchoGenome,
} from '../src/db/echo-hybrid-search.mjs';
import {
  createGoldenBenchmarkEvaluator,
  runDarwinCli,
  parseCliArgs,
} from '../tools/darwin-echo-evolve.mjs';
import { openMetaStore, buildSearchText } from '../src/db/index.mjs';

// The test harness provides evaluation provenance and a verifier across the release boundary.
const TEST_PROVENANCE = {
  ...fingerprintDarwinDataset({ corpus: { words: [{ text: 'Review staging turnover records.' }] },
    queries: [{ query: 'Which staging task finished?' }] }),
  embedderBackend: 'onnx',
  embedderSha256: createHash('sha256').update('fixture-model-artifact').digest('hex'),
};
function signTestTicket(binding) {
  const approver = 'release-test-operator';
  const payload = darwinApprovalPayload(approver, binding);
  return { schema: 'echo-darwin-release/1', approver, ...binding,
    signature: createHash('sha256').update('isolated-verifier:' + payload).digest('hex') };
}
function verifyTestTicket(ticket, binding) {
  return ticket.signature === signTestTicket(binding).signature;
}
function approvalFor(genome) {
  return { promoteApproved: true, evaluationProvenance: TEST_PROVENANCE, verifyApprovalTicket: verifyTestTicket,
    approvalTicket: signTestTicket(getDarwinApprovalBinding(genome, TEST_PROVENANCE)) };
}



function makeTmpDir(prefix = 'as-darwin-echo-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function assertGenomeWithinBounds(g, label = 'genome') {
  for (const key of INTENT_KEYS) {
    const w = g.intentWeights[key];
    assert.ok(w, `${label}: missing intentWeights.${key}`);
    for (const ch of ['fts', 'vector', 'ledger']) {
      assert.ok(
        w[ch] >= GENOME_BOUNDS.intentWeight.min - 1e-9 && w[ch] <= GENOME_BOUNDS.intentWeight.max + 1e-9,
        `${label}: intentWeights.${key}.${ch}=${w[ch]} out of bounds`,
      );
    }
    const sum = w.fts + w.vector + w.ledger;
    assert.ok(Math.abs(sum - 1.0) <= 1e-3, `${label}: intentWeights.${key} sum=${sum} !== 1.0`);
  }

  assert.ok(g.cragHighConf >= GENOME_BOUNDS.cragHighConf.min && g.cragHighConf <= GENOME_BOUNDS.cragHighConf.max);
  assert.ok(g.cragAbstainConf >= GENOME_BOUNDS.cragAbstainConf.min && g.cragAbstainConf <= GENOME_BOUNDS.cragAbstainConf.max);
  assert.ok(
    g.cragHighConf >= g.cragAbstainConf + GENOME_BOUNDS.cragMinGap - 1e-9,
    `${label}: CRAG invariant violated: high=${g.cragHighConf}, abstain=${g.cragAbstainConf}`,
  );
  assert.ok(g.cragMinLexical >= GENOME_BOUNDS.cragMinLexical.min && g.cragMinLexical <= GENOME_BOUNDS.cragMinLexical.max);
  assert.ok(g.ledgerNormFloor >= GENOME_BOUNDS.ledgerNormFloor.min && g.ledgerNormFloor <= GENOME_BOUNDS.ledgerNormFloor.max);
  assert.ok(g.ledgerNormSlope >= GENOME_BOUNDS.ledgerNormSlope.min && g.ledgerNormSlope <= GENOME_BOUNDS.ledgerNormSlope.max);
  assert.ok(g.supersededPenalty >= GENOME_BOUNDS.supersededPenalty.min && g.supersededPenalty <= GENOME_BOUNDS.supersededPenalty.max);
  assert.ok(g.exactSymbolBoost >= GENOME_BOUNDS.exactSymbolBoost.min && g.exactSymbolBoost <= GENOME_BOUNDS.exactSymbolBoost.max);
  assert.ok(g.negationBoost >= GENOME_BOUNDS.negationBoost.min && g.negationBoost <= GENOME_BOUNDS.negationBoost.max);
  assert.ok(Number.isInteger(g.rrfK) && g.rrfK >= GENOME_BOUNDS.rrfK.min && g.rrfK <= GENOME_BOUNDS.rrfK.max);
}

test('1. 基因组严格物理边界钳制、不变量校验与 100 代变异交叉稳健性', () => {
  // 极端非法/越界/倒挂输入
  const clamped = validateAndClampGenome({
    intentWeights: {
      exact_symbol: { fts: -10, vector: 999, ledger: Number.NaN },
      semantic: { fts: 0, vector: 0, ledger: 0 },
      ledger_temporal: { fts: 0.7, vector: 0.2, ledger: 0.1 }, // 兼容旧别名
      balanced: { fts: 5, vector: 5, ledger: 5 },
    },
    cragHighConf: 0.30,      // 低于下限且低于 abstainConf
    cragAbstainConf: 0.55,   // 高于 highConf，制造倒挂
    cragMinLexical: 0,       // 试图设 0
    ledgerNormFloor: -1,
    ledgerNormSlope: 99,
    supersededPenalty: -0.5,
    exactSymbolBoost: 100,
    negationBoost: 0.5,
    rrfK: 999.7,
  });

  assertGenomeWithinBounds(clamped, 'extreme-clamped');
  assert.equal(clamped.rrfK, GENOME_BOUNDS.rrfK.max);
  assert.equal(clamped.supersededPenalty, GENOME_BOUNDS.supersededPenalty.min);
  assert.equal(clamped.exactSymbolBoost, GENOME_BOUNDS.exactSymbolBoost.max);
  assert.equal(clamped.negationBoost, GENOME_BOUNDS.negationBoost.min);
  assert.equal(clamped.cragMinLexical, GENOME_BOUNDS.cragMinLexical.min);
  assert.ok(clamped.cragHighConf >= clamped.cragAbstainConf + 0.15 - 1e-9);
  // ledger_temporal 别名正确映射到 temporal
  assert.ok(clamped.intentWeights.temporal.fts > clamped.intentWeights.temporal.ledger);

  // 连续 100 次高强度变异与交叉，绝不破坏任何边界与不变量
  const rng = createSeededRng(20261210);
  let cur = validateAndClampGenome(DEFAULT_ECHO_GENOME);
  for (let i = 0; i < 100; i += 1) {
    const m = mutateGenome(cur, rng, 0.65);
    assertGenomeWithinBounds(m, `mutate-${i}`);
    const c = crossoverGenome(cur, m, rng);
    assertGenomeWithinBounds(c, `crossover-${i}`);
    cur = c;
  }
});

test('2. 确定性种子 PRNG：变异与交叉 100% 可复现', () => {
  const m1 = mutateGenome(DEFAULT_ECHO_GENOME, createSeededRng(777), 0.25);
  const m2 = mutateGenome(DEFAULT_ECHO_GENOME, createSeededRng(777), 0.25);
  const m3 = mutateGenome(DEFAULT_ECHO_GENOME, createSeededRng(778), 0.25);

  assert.deepEqual(m1, m2, '同种子变异必须逐字段一致');
  assert.notDeepEqual(m1, m3, '不同种子应产生不同变异个体');

  const c1 = crossoverGenome(m1, m3, createSeededRng(999));
  const c2 = crossoverGenome(m1, m3, createSeededRng(999));
  assert.deepEqual(c1, c2, '同种子交叉必须逐字段一致');
});

test('3. 第一裁判：客观复合适应度 [0, 100]、误弃权/超延迟重罚与硬回退拦截', () => {
  const perfect = computeObjectiveFitness({
    RecallAt5: 1,
    MRRAt10: 1,
    StaleFactSuppressionRate: 1,
    NegationTop1Acc: 1,
    AbstainPrecision: 1,
    P95LatencyMs: 12,
  }, { FalseAbstainRate: 0 });
  assert.equal(perfect.score, 100);

  const highFalseAbstain = computeObjectiveFitness({
    RecallAt5: 1,
    MRRAt10: 1,
    StaleFactSuppressionRate: 1,
    NegationTop1Acc: 1,
    AbstainPrecision: 1,
    P95LatencyMs: 12,
  }, { FalseAbstainRate: 0.20 });
  assert.ok(highFalseAbstain.score < 90, '20% 误弃权必须受到显著重罚');
  assert.equal(highFalseAbstain.breakdown.falseAbstainPenalty, 12);

  const slowRun = computeObjectiveFitness({
    RecallAt5: 1,
    MRRAt10: 1,
    StaleFactSuppressionRate: 1,
    NegationTop1Acc: 1,
    AbstainPrecision: 1,
    P95LatencyMs: 50,
  }, { FalseAbstainRate: 0 });
  assert.equal(slowRun.breakdown.latencyPenalty, 10);
  assert.equal(slowRun.score, 90);

  // 硬回退检查：某项暴跌 10pp 必须被拦下
  const reg = checkHardRegression(
    { RecallAt5: 0.85, MRRAt10: 0.72, StaleFactSuppressionRate: 0.80, NegationTop1Acc: 1.0, AbstainPrecision: 0.80, P95LatencyMs: 15, FalseAbstainRate: 0.05 },
    { RecallAt5: 0.88, MRRAt10: 0.75, StaleFactSuppressionRate: 0.85, NegationTop1Acc: 0.88, AbstainPrecision: 0.95, P95LatencyMs: 16, FalseAbstainRate: 0.05 },
  );
  assert.equal(reg.passed, false);
  assert.ok(reg.violations.some((v) => v.metric === 'NegationTop1Acc'));
});

test('4. 第二裁判 LLM 判官：正反双序置换粉碎位置偏置 + 强脱敏 + 畸形输出安全降级 + 预算上限', async () => {
  const synthKey = 'sk' + '-9876543210' + 'secretjudgekey';
  const synthPath = 'C:' + '\\' + 'Users' + '\\' + 'alice_private' + '\\' + 'notes.md';
  const synthEmail = 'alice.demo@example.org';

  const sampleCases = Array.from({ length: 25 }, (_, idx) => ({
    id: `q-${idx + 1}`,
    category: 'exact_symbol',
    query: `排查问题 #${idx + 1} 路径 ${synthPath} 联系 ${synthEmail}`,
    resultsA: [{ snippet: `旧噪音结果 ${synthKey} 泛泛而谈` }],
    resultsB: [{ snippet: `精确命中的最新权威结论 GOOD_ANSWER_${idx + 1}` }],
  }));

  // 4a. 永远选位置 A 的恶意位置偏置假判官 -> 必须全部识别为 positionBias 并判 tie，绝不被骗过！
  const seenPrompts = [];
  const alwaysFirstSlotJudge = async ({ prompt }) => {
    seenPrompts.push(prompt);
    return JSON.stringify({
      winner: 'A',
      relevanceScore: { A: 0.95, B: 0.20 },
      factualityScore: { A: 0.95, B: 0.20 },
      noiseScore: { A: 0.05, B: 0.80 },
      rationale: 'blindly picked slot A',
    });
  };

  const biasRes = await runLlmJudgePairwise({
    llmJudgeFn: alwaysFirstSlotJudge,
    cases: sampleCases,
    maxCases: 8,
  });

  assert.equal(biasRes.evaluatedCases, 8, '默认只评测 maxCases=8 题');
  assert.equal(seenPrompts.length, 16, '8 题 × 正反双序 = 16 次调用');
  assert.equal(biasRes.positionBiasCount, 8, '8 题全部触发位置偏置检测');
  assert.equal(biasRes.winsA, 0);
  assert.equal(biasRes.winsB, 0);
  assert.equal(biasRes.ties, 8, '位置偏置假判官结果必须全部强制退回 tie');
  assert.equal(biasRes.winRate, 0.5);
  assert.equal(biasRes.passed, false, '永远选位置 A 的假判官绝不能让候选通过闸门');

  // 验证强隐私脱敏：prompt 中绝不能泄露 key / 用户目录 / 邮箱
  for (const p of seenPrompts) {
    assert.equal(p.includes(synthKey), false, '送往 LLM 判官的 prompt 不得含 API key');
    assert.equal(p.includes('alice_private'), false, '送往 LLM 判官的 prompt 不得含本地用户名路径');
    assert.equal(p.includes(synthEmail), false, '送往 LLM 判官的 prompt 不得含明文邮箱');
  }

  // 4b. 永远选位置 B 的偏置假判官也必须全部识别并判 tie
  const alwaysSecondSlotJudge = async () => ({
    winner: 'B',
    relevanceScore: { A: 0.1, B: 0.9 },
    factualityScore: { A: 0.1, B: 0.9 },
    noiseScore: { A: 0.8, B: 0.1 },
    rationale: 'always slot B',
  });
  const biasResB = await runLlmJudgePairwise({
    llmJudgeFn: alwaysSecondSlotJudge,
    cases: sampleCases.slice(0, 6),
    maxCases: 6,
  });
  assert.equal(biasResB.positionBiasCount, 6);
  assert.equal(biasResB.ties, 6);
  assert.equal(biasResB.passed, false);

  // 4c. 真正内容敏感的公平判官（看哪一槽包含 GOOD_ANSWER）-> 双序一致判定 B 胜
  const contentAwareJudge = async ({ slotA, slotB }) => {
    const aGood = slotA.includes('GOOD_ANSWER_');
    const bGood = slotB.includes('GOOD_ANSWER_');
    const winner = aGood && !bGood ? 'A' : (bGood && !aGood ? 'B' : 'tie');
    return '```json\n' + JSON.stringify({
      winner,
      relevanceScore: { A: aGood ? 0.95 : 0.25, B: bGood ? 0.95 : 0.25 },
      factualityScore: { A: aGood ? 0.92 : 0.30, B: bGood ? 0.92 : 0.30 },
      noiseScore: { A: aGood ? 0.10 : 0.75, B: bGood ? 0.10 : 0.75 },
      rationale: 'Candidate with GOOD_ANSWER is accurate and low-noise',
    }) + '\n```';
  };

  const fairRes = await runLlmJudgePairwise({
    llmJudgeFn: contentAwareJudge,
    cases: sampleCases,
    maxCases: 99, // 测试硬上限护栏：不得超过 HARD_LLM_JUDGE_MAX_CASES (20)
  });
  assert.equal(fairRes.evaluatedCases, HARD_LLM_JUDGE_MAX_CASES);
  assert.equal(fairRes.positionBiasCount, 0);
  assert.equal(fairRes.winsB, HARD_LLM_JUDGE_MAX_CASES);
  assert.equal(fairRes.winsA, 0);
  assert.equal(fairRes.winRate, 1);
  assert.equal(fairRes.passed, true);

  // 4d. 畸形输出与异常抛出 -> 安全退回 tie，绝不崩溃
  assert.equal(parseLlmJudgeResponse('not json at all').winner, 'tie');
  assert.equal(parseLlmJudgeResponse('{"winner":"UNKNOWN"}').winner, 'tie');
  const brokenJudgeRes = await runLlmJudgePairwise({
    llmJudgeFn: async ({ order }) => {
      if (order === 'AB') throw new Error('network timeout');
      return '<<<corrupted response>>>';
    },
    cases: sampleCases.slice(0, 3),
    maxCases: 3,
  });
  assert.equal(brokenJudgeRes.ties, 3);
  assert.equal(brokenJudgeRes.parseFailures, 6);
  assert.equal(brokenJudgeRes.passed, false);
});

test('5. 双闸门严格阻拦：客观高分被 LLM 判官否决不晋级；客观不达标即使判官同意也不晋级；双过才落盘', async () => {
  const dir = makeTmpDir('as-darwin-gates-');
  try {
    // 合成评分器：cragAbstainConf 越小客观分越高（baseline 0.26 -> 80 分，更小值可达 92 分）
    const synthEval = async (genome) => {
      const gain = Math.max(0, (0.26 - genome.cragAbstainConf) * 1.2);
      const r5 = Math.min(0.98, 0.80 + gain);
      return {
        metrics: {
          RecallAt5: r5,
          MRRAt10: Math.min(0.95, 0.70 + gain),
          StaleFactSuppressionRate: 0.85,
          NegationTop1Acc: 0.95,
          AbstainPrecision: 0.85,
          P95LatencyMs: 12,
        },
        diagnostics: { FalseAbstainRate: 0.04 },
      };
    };

    const dummyCases = [
      { id: 'c1', query: '测试查询 1', resultsA: [{ snippet: 'A1' }], resultsB: [{ snippet: 'B1' }] },
      { id: 'c2', query: '测试查询 2', resultsA: [{ snippet: 'A2' }], resultsB: [{ snippet: 'B2' }] },
      { id: 'c3', query: '测试查询 3', resultsA: [{ snippet: 'A3' }], resultsB: [{ snippet: 'B3' }] },
      { id: 'c4', query: '测试查询 4', resultsA: [{ snippet: 'A4' }], resultsB: [{ snippet: 'B4' }] },
    ];

    const wouldWin = await runEvolutionCycle({ evaluateGenomeFn: synthEval, generations: 4,
      populationSize: 6, seed: 42, minGain: 0.5, dryRun: true });
    const validApproval = approvalFor(wouldWin.champion.genome);

    // 5a. 客观分大涨，但 LLM 判官是位置偏置假判官（永远选槽 A）-> 必须拦截，绝不落盘！
    const blockedByJudge = await runEvolutionCycle({
      ...validApproval,
      evaluateGenomeFn: synthEval,
      generations: 4,
      populationSize: 6,
      seed: 42,
      minGain: 0.5,
      llmJudgeFn: async () => JSON.stringify({ winner: 'A', rationale: 'slot-A bias' }),
      llmJudgeCases: dummyCases,
      dataDir: dir,
      dryRun: false,
    });
    assert.equal(blockedByJudge.gates.objective.passed, true);
    assert.equal(blockedByJudge.gates.llmJudge.passed, false);
    assert.equal(blockedByJudge.promoted, false);
    assert.equal(blockedByJudge.rejectReason, 'LLM_JUDGE_REJECTED');
    assert.equal(blockedByJudge.persisted, null);
    assert.equal(loadActiveGenome(dir).exists, false, '被 LLM 判官否决时绝不能写入 echo-genome.json');

    // 5b. LLM 判官愿意投 B，但客观分提升不足 minGain -> 必须拦截（甚至不浪费 LLM 判官调用）
    let judgeCallCount = 0;
    const flatEval = async () => ({
      metrics: {
        RecallAt5: 0.80,
        MRRAt10: 0.70,
        StaleFactSuppressionRate: 0.85,
        NegationTop1Acc: 0.95,
        AbstainPrecision: 0.85,
        P95LatencyMs: 12,
      },
      diagnostics: { FalseAbstainRate: 0.04 },
    });
    const blockedByObj = await runEvolutionCycle({
      ...approvalFor(DEFAULT_ECHO_GENOME),
      evaluateGenomeFn: flatEval,
      generations: 3,
      populationSize: 4,
      seed: 42,
      minGain: 0.5,
      llmJudgeFn: async ({ slotA, slotB }) => {
        judgeCallCount += 1;
        return JSON.stringify({ winner: slotB.includes('B') ? 'B' : 'A', rationale: 'prefer B' });
      },
      llmJudgeCases: dummyCases,
      dataDir: dir,
      dryRun: false,
    });
    assert.equal(blockedByObj.gates.objective.passed, false);
    assert.equal(blockedByObj.promoted, false);
    assert.equal(blockedByObj.rejectReason, 'INSUFFICIENT_OBJECTIVE_GAIN');
    assert.equal(judgeCallCount, 0, '客观闸门未通过时直接跳过 LLM 判官以节约 token');
    assert.equal(loadActiveGenome(dir).exists, false);

    // 5c. 客观分大涨 + 公平内容敏感 LLM 判官一致支持 B -> 双闸门全过并原子落盘！
    const promoted = await runEvolutionCycle({
      ...validApproval,
      evaluateGenomeFn: synthEval,
      generations: 4,
      populationSize: 6,
      seed: 42,
      minGain: 0.5,
      llmJudgeFn: async ({ slotA, slotB }) => {
        const bIsSlotA = slotA.includes('B');
        return JSON.stringify({
          winner: bIsSlotA ? 'A' : 'B',
          relevanceScore: { A: bIsSlotA ? 0.9 : 0.3, B: bIsSlotA ? 0.3 : 0.9 },
          factualityScore: { A: bIsSlotA ? 0.9 : 0.3, B: bIsSlotA ? 0.3 : 0.9 },
          noiseScore: { A: bIsSlotA ? 0.1 : 0.7, B: bIsSlotA ? 0.7 : 0.1 },
          rationale: 'Candidate B is consistently better',
        });
      },
      llmJudgeCases: dummyCases,
      dataDir: dir,
      dryRun: false,
    });
    assert.equal(promoted.gates.objective.passed, true);
    assert.equal(promoted.gates.llmJudge.passed, true);
    assert.equal(promoted.gates.llmJudge.winRate, 1);
    assert.equal(promoted.promoted, true);
    assert.ok(promoted.persisted && promoted.persisted.ok);

    const loaded = loadActiveGenome(dir);
    assert.equal(loaded.exists, true);
    assert.deepEqual(loaded.genome, promoted.champion.genome);
    assert.equal(loaded.history.length, 2, '含第 0 代基线快照 + 第 1 代晋级记录');
    assert.ok(loaded.llmJudgeSummary && loaded.llmJudgeSummary.passed === true);
  } finally {
    cleanupDir(dir);
  }
});

test('6. echo-genome.json 原子落盘、最近 20 代裁剪、一键回滚与 echoHybridSearch 基因组热注入', async () => {
  const dir = makeTmpDir('as-darwin-persist-');
  try {
    // 写入 24 代，验证 history 自动裁剪至最近 20 代且不遗留 tmp 文件
    for (let gen = 1; gen <= 24; gen += 1) {
      const g = validateAndClampGenome({
        ...DEFAULT_ECHO_GENOME,
        rrfK: 20 + gen * 2,
      });
      saveActiveGenome(dir, {
        ...approvalFor(g),
        generation: gen,
        genome: g,
        objectiveScore: 70 + gen * 0.5,
        note: `gen-${gen}`,
      });
    }

    const files = fs.readdirSync(dir);
    assert.deepEqual(files, ['echo-genome.json'], '原子落盘不得遗留任何 .tmp 临时文件');

    const loaded = loadActiveGenome(dir);
    assert.equal(loaded.exists, true);
    assert.equal(loaded.generation, 24);
    assert.equal(loaded.genome.rrfK, 68);
    assert.equal(loaded.history.length, MAX_GENOME_HISTORY, '仅保留最近 20 代历史');
    assert.equal(loaded.history[0].generation, 5);
    assert.equal(loaded.history[loaded.history.length - 1].generation, 24);

    // 一键回滚到上一代（24 -> 23）
    const rb1 = rollbackGenome(dir, { verifyApprovalTicket: verifyTestTicket });
    assert.equal(rb1.ok, true);
    assert.equal(rb1.rolledBackFrom, 24);
    assert.equal(rb1.generation, 23);
    assert.equal(rb1.genome.rrfK, 66);
    assert.equal(loadActiveGenome(dir).generation, 23);

    // 指定回滚到第 10 代
    const rb10 = rollbackGenome(dir, { targetGeneration: 10, verifyApprovalTicket: verifyTestTicket });
    assert.equal(rb10.ok, true);
    assert.equal(rb10.generation, 10);
    assert.equal(rb10.genome.rrfK, 40);

    // 验证 echoHybridSearch 接入 opts.genome 与 setDefaultEchoGenome 生效且重置后零回归
    const store = openMetaStore({ path: path.join(dir, 'meta.sqlite'), mode: 'readwrite' });
    try {
      store.migrate();
      const db = store.db;
      const nowIso = '2026-12-10T10:00:00.000Z';
      const srcHash = createHash('sha256').update('darwin-genome-test-src').digest('hex');
      db.prepare([
        'INSERT INTO echo_index_sources (',
        '  echo_source_id, source_path, source_version, namespace, generation, state,',
        '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
        '  source_sha256, source_bytes, built_at, imported_at, importer',
        ") VALUES ('s1', '/v', 'v4', 'log', 1, 'committed', 1, '{}', 1, 0, 0, ?, 100, ?, ?, 'test')",
      ].join(' ')).run(srcHash, nowIso, nowIso);
      const txt = 'ECHO_GENOME_TEST_TOKEN 验证基因组热注入与默认参数零回归。';
      const txtHash = createHash('sha256').update(txt).digest('hex');
      const r = db.prepare([
        'INSERT INTO echo_words (',
        '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
        '  role, kind, len, truncated, text, content_hash, content_class',
        ") VALUES ('s1', 0, 1, ?, 'sess1', 'ws', 1, 1, 'l', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')",
      ].join(' ')).run(nowIso, txt.length, txt, txtHash);
      db.prepare(
        'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
      ).run(Number(r.lastInsertRowid), buildSearchText(txt).searchText, txt, 's1', 0, 'sess1', 1);

      const customGenome = validateAndClampGenome({
        ...DEFAULT_ECHO_GENOME,
        rrfK: 33,
        intentWeights: {
          ...DEFAULT_ECHO_GENOME.intentWeights,
          exact_symbol: { fts: 0.70, vector: 0.15, ledger: 0.15 },
        },
      });

      // 显式 opts.genome 生效
      const resCustom = await echoHybridSearch(db, 'ECHO_GENOME_TEST_TOKEN', { genome: customGenome });
      assert.equal(resCustom.weights.rrfK, 33);
      assert.equal(resCustom.weights.base.fts, 0.7);

      // setDefaultEchoGenome 生效
      setDefaultEchoGenome(customGenome);
      assert.deepEqual(getDefaultEchoGenome(), customGenome);
      const resDefaultInjected = await echoHybridSearch(db, 'ECHO_GENOME_TEST_TOKEN');
      assert.equal(resDefaultInjected.weights.rrfK, 33);

      // 清除后恢复默认 RRF_K = 60
      setDefaultEchoGenome(null);
      const resRestored = await echoHybridSearch(db, 'ECHO_GENOME_TEST_TOKEN');
      assert.equal(resRestored.weights.rrfK, RRF_K);
    } finally {
      setDefaultEchoGenome(null);
      store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('7. 真实 80 题 Golden Benchmark 离线竞争进化实测提分 + CLI 落盘与回滚闭环', async () => {
  const dir = makeTmpDir('as-darwin-bench-');
  const liveDir = makeTmpDir('as-darwin-bench-live-');
  try {
    // 7a. 校验默认基因组在真实 80 题 Golden Benchmark 上已达高分基线，再以受控次优初始基因组验证竞争进化严格提分
    const ev = await createGoldenBenchmarkEvaluator();
    let defaultScore = 0;
    try {
      const baseEval = await ev.evaluateGenome(DEFAULT_ECHO_GENOME);
      assert.equal(baseEval.diagnostics.totalQueries, 80);
      assert.ok(baseEval.metrics.RecallAt5 >= 0.95);
      defaultScore = computeObjectiveFitness(baseEval).score;
      assert.ok(defaultScore >= 95, `默认基因客观分应 >= 95，实际=${defaultScore}`);
    } finally {
      ev.cleanup();
    }

    // 构造一个故意偏置的次优初始基因（高弃权门槛 + 弱精确符号加权 + 弱废止惩罚），验证 Darwin 竞争进化能真实修回高分
    const suboptimalBaseline = validateAndClampGenome({
      ...DEFAULT_ECHO_GENOME,
      cragAbstainConf: 0.52,
      cragHighConf: 0.88,
      cragMinLexical: 0.42,
      exactSymbolBoost: 0.20,
      supersededPenalty: 0.50,
      ledgerNormFloor: 0.20,
      ledgerNormSlope: 0.10,
      intentWeights: {
        exact_symbol: { fts: 0.15, vector: 0.75, ledger: 0.10 },
        semantic: { fts: 0.15, vector: 0.75, ledger: 0.10 },
        temporal: { fts: 0.45, vector: 0.45, ledger: 0.10 },
        balanced: { fts: 0.15, vector: 0.75, ledger: 0.10 },
      },
    });
    saveActiveGenome(dir, { ...approvalFor(suboptimalBaseline), generation: 0, genome: suboptimalBaseline, note: 'suboptimal-seed' });
    saveActiveGenome(liveDir, { ...approvalFor(suboptimalBaseline), generation: 0, genome: suboptimalBaseline, note: 'suboptimal-seed' });

    // 7b. dry-run：在真实 80 题 Golden Benchmark 上跑 4 代 × 6 个体，验证冠军严格提分且不修改磁盘代数
    const dryOpts = parseCliArgs([
      '--generations=4',
      '--population=6',
      '--seed=42',
      '--min-gain=0.1',
      '--dry-run',
      `--data-dir=${dir}`,
    ]);
    const dryRes = await runDarwinCli(dryOpts);
    assert.equal(dryRes.action, 'evolve');
    assert.equal(dryRes.dryRun, true);
    assert.ok(
      dryRes.champion.objectiveScore > dryRes.baseline.objectiveScore,
      `预期进化冠军分(${dryRes.champion.objectiveScore}) > 次优基线分(${dryRes.baseline.objectiveScore})`,
    );
    assert.equal(dryRes.gates.objective.passed, true);
    assert.equal(dryRes.qualifiesForPromotion, true);
    assert.equal(dryRes.promoted, false);
    assert.equal(dryRes.persisted, null, 'dry-run 绝不能落盘');
    assert.equal(loadActiveGenome(dir).generation, 0, 'dry-run 不得推进落盘代数');

    // 7c. 实盘写入隔离目录并一键回滚
    const liveOpts = parseCliArgs([
      '--generations=3',
      '--population=6',
      '--seed=42',
      '--min-gain=0.1',
      `--data-dir=${liveDir}`,
    ]);
    const liveRes = await runDarwinCli(liveOpts);
    assert.equal(liveRes.qualifiesForPromotion, true);
    assert.equal(liveRes.promoted, false);
    assert.deepEqual(loadActiveGenome(liveDir).genome, suboptimalBaseline);
    assert.equal(loadActiveGenome(liveDir).generation, 0);
    const proposal = JSON.parse(fs.readFileSync(liveRes.proposal.path, 'utf8'));
    assert.deepEqual(proposal.champion.genome, liveRes.champion.genome);

    // The CLI parses a ticket file and publishes through the real evolution/persistence path.
    // The explicit harness supplies deterministic scores and the trusted verifier for portability.
    const harness = {
      resolveEmbedder: async () => ({}),
      createEvaluator: async () => ({
        evaluationProvenance: TEST_PROVENANCE,
        evaluateGenome: async (g) => ({
          metrics: { RecallAt5: g.rrfK / 200, MRRAt10: g.rrfK / 200,
            StaleFactSuppressionRate: 1, NegationTop1Acc: 1, AbstainPrecision: 1, P95LatencyMs: 5 },
          diagnostics: { FalseAbstainRate: 0 },
        }),
        cleanup() {},
      }),
      verifyApprovalTicket: verifyTestTicket,
    };
    const releaseArgs = ['--generations=3', '--population=6', '--seed=42', '--min-gain=0',
      '--embedder=real', `--data-dir=${liveDir}`];
    const draft = await runDarwinCli(parseCliArgs(releaseArgs), harness);
    assert.ok(draft.proposal);
    assert.equal(draft.promoted, false);
    const ticket = signTestTicket(draft.approvalBinding);
    const ticketPath = path.join(liveDir, 'approval.json');
    fs.writeFileSync(ticketPath, JSON.stringify({ ...ticket, candidateGenome: draft.champion.genome }), 'utf8');
    const approved = await runDarwinCli(parseCliArgs([
      ...releaseArgs, '--promote-approved', `--approval-ticket=${ticketPath}`,
    ]), harness);
    assert.equal(approved.promoted, true);
    assert.equal(approved.candidateSelection, 'ticket');
    assert.equal(approved.persisted.generation, 1);
    const active = loadActiveGenome(liveDir);
    assert.deepEqual(active.genome, draft.champion.genome);
    assert.equal(active.history.length, 2);
    assert.deepEqual(active.history.at(-1).approvalTicket, ticket);

    const rbRes = await runDarwinCli(parseCliArgs(['--rollback', `--data-dir=${liveDir}`]), harness);
    assert.equal(rbRes.action, 'rollback');
    assert.equal(rbRes.ok, true);
    assert.equal(rbRes.generation, 0, '一键回滚应精确退回第 0 代初始基因');
    assert.deepEqual(loadActiveGenome(liveDir).genome, suboptimalBaseline);
  } finally {
    cleanupDir(dir);
    cleanupDir(liveDir);
  }
});
