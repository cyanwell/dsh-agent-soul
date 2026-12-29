import { fingerprintDarwinDataset, getDarwinApprovalBinding, darwinApprovalPayload } from '../src/db/echo-evolution.mjs';
import { createHash } from 'node:crypto';
// test/v300-echo-kernel-bus.test.mjs —— AgentSoul v3.0 Wave 1 端到端闭环验收测试
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { supersedeLedgerEntry } from '../src/memory/ledger-service.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createEchoMemoryKernel, formatReflexTailSection, isSelfEchoMemory, stripPromptWrappers } from '../src/memory/echo-kernel.mjs';
import { createDefaultDarwinEvaluator } from '../src/memory/darwin-evaluator.mjs';
import { saveActiveGenome, DEFAULT_ECHO_GENOME, validateAndClampGenome } from '../src/db/echo-evolution.mjs';
import { handleEchoQueryHttp, isEchoQueryPath } from '../src/web/echo-query-http.mjs';
import { handleSystemV3Routes } from '../src/web/routes/system-v3-routes.mjs';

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



function seedTestMetaDb() {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v3-kernel-'));
  const dbPath = path.join(tmpDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-10T00:00:00.000Z';

  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-v3', '/virtual/v3', 'echo-index/1', 'log', 1, 'committed', 6, '{"seq":6}', 6, 0, 0, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 1024, ?, ?, 'test')
  `).run(now, now);

  const sha = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');
  const insertWord = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-v3', ?, ?, ?, ?, 'ws-v3', ?, 1, 'v3.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const insertFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  const words = [
    [0, 'sess-a', 1, '2026-11-01T10:00:00.000Z', '上下文预算默认比例设置为 0.75，避免爆窗。'],
    [1, 'sess-b', 2, '2026-12-01T10:00:00.000Z', '架构别名登记：“赤道缓存池”在底层指向热矩阵对象 TinyLfuPool。'],
    [2, 'sess-c', 3, '2026-12-02T10:00:00.000Z', '对象 TinyLfuPool 资源配额：常驻内存硬上限由参数 cacheCapMB 锁定为 256 MB。'],
    [3, 'sess-d', 4, '2026-12-03T10:00:00.000Z', '排查记录 ECONNREFUSED 3002：本地网关未监听 3002 端口，调整启动顺序修复。'],
    [4, 'sess-d', 5, '2026-12-03T10:05:00.000Z', '排查记录 ECONNREFUSED 7310：核心进程尚未绑定 7310 端口导致拒连。'],
    [5, 'sess-e', 6, '2026-12-04T10:00:00.000Z', '常规配置备忘：修改本地配置文件后建议查看系统运行日志确认界面加载正常。'],
  ];

  for (const [ord, sess, seq, t, txt] of words) {
    const rid = Number(insertWord.run(ord, ord + 1, t, sess, seq, txt.length, txt, sha(txt)).lastInsertRowid);
    const built = buildSearchText(txt);
    insertFts.run(rid, built.searchText, txt, 'src-v3', ord, sess, seq);
  }

  // 插入旧《墨》与新《墨》，并建立双时态废止链
  const insMo = db.prepare('INSERT INTO mo_ledger (t, type, text, by, by_user) VALUES (?, ?, ?, ?, 0)');
  const oldMoId = Number(insMo.run('2026-11-01T10:00:00.000Z', 'fact', '旧定案：DEFAULT_BUDGET_RATIO 上下文预算默认比例设置为 0.75。', 'test').lastInsertRowid);
  const newMoId = Number(insMo.run('2026-12-09T10:00:00.000Z', 'fact', '最新定案：DEFAULT_BUDGET_RATIO 上下文预算默认比例已提升为 0.90，替代原 0.75。', 'test').lastInsertRowid);
  supersedeLedgerEntry(db, {
    oldMoId,
    newMoId,
    reason: '预算比例升级',
    validUntil: '2026-12-09T10:00:00.000Z',
  });

  // 同步 FTS5（触发器或手工 rebuild）
  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  return {
    tmpDir,
    dbPath,
    store,
    db,
    oldMoId,
    newMoId,
    cleanup() {
      try { store.close(); } catch {}
      try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
    },
  };
}

test('1. 四路融合：POSIX 错误码+端口精准区分、跨表级联废止、2-Hop 实体桥接、全泛词负样本 CRAG 弃权', async () => {
  const env = seedTestMetaDb();
  try {
    // 1a. POSIX 错误码 + 端口号精确命中 3002 而非 7310
    const rPort = await echoHybridSearch(env.db, '端口排查日志里 ECONNREFUSED 3002 怎么修的？', { limit: 5 });
    assert.equal(rPort.abstained, false);
    assert.equal(rPort.results[0].ptr, 'log:sess-d#seq=4');

    // 1b. camelCase <-> SNAKE_CASE 等价 + 跨表级联废止：新《墨》稳居 Top-1，旧原文帧也被级联标记 superseded
    const rStale = await echoHybridSearch(env.db, '上下文预算默认比例 budgetRatio 现在改为多少？', { limit: 5 });
    assert.equal(rStale.abstained, false);
    assert.equal(rStale.results[0].kind, 'mo_ledger');
    assert.equal(rStale.results[0].rowId, env.newMoId);
    assert.equal(rStale.results[0].superseded, false);
    assert.ok((rStale.channels.cascade?.lexicalDiagnostics || 0) >= 1, '无精确来源锚点时应仅记录词面废止诊断');
    assert.equal(rStale.channels.cascade?.cascadedWords || 0, 0, '词面相似不能直接连坐压制原文帧');

    // 1c. 2-Hop 实体桥接：问“赤道缓存池”内存上限 → 借 TinyLfuPool 跳到 256 MB 规格帧
    const rHop = await echoHybridSearch(env.db, '“赤道缓存池”允许占用的最大内存上限是多少 MB？', { limit: 5 });
    assert.equal(rHop.abstained, false);
    const hopPtrs = rHop.results.map((x) => x.ptr);
    assert.ok(hopPtrs.includes('log:sess-c#seq=3'), `应通过 2-hop 实体桥接命中 seq=3，实际=${hopPtrs.join(',')}`);
    assert.ok(rHop.channels.bridge?.bridges?.includes('TinyLfuPool'));

    // 1d. 负样本（全泛词 + 跨领域）：CRAG 果断弃权闭嘴
    const rNeg1 = await echoHybridSearch(env.db, '日志报错了怎么处理？', { limit: 5 });
    assert.equal(rNeg1.abstained, true);
    assert.equal(rNeg1.verdict, 'abstain');
    assert.equal(rNeg1.results.length, 0);

    const rNeg2 = await echoHybridSearch(env.db, 'Kubernetes Ingress 证书自动续签失败原因是什么？', { limit: 5 });
    assert.equal(rNeg2.abstained, true);
    assert.equal(rNeg2.verdict, 'abstain');
    assert.equal(rNeg2.results.length, 0);
  } finally {
    env.cleanup();
  }
});

test('2. EchoMemoryKernel 神经总线：换气 activePtrs 去重、冷库回页标记、回合反馈驱动晋升 L0 与沉降 L2_dormant', async () => {
  const env = seedTestMetaDb();
  try {
    const kernel = createEchoMemoryKernel({
      dataDir: env.tmpDir,
      db: env.db,
    });

    // 2a. activePtrs 去重 + pagedOutPtrs 冷库回页标注
    const r1 = await kernel.recall({
      sessionId: 's-1',
      query: 'ECONNREFUSED 3002 端口排查',
      activePtrs: ['log:sess-d#seq=5'],
      pagedOutPtrs: ['log:sess-d#seq=4'],
    });
    assert.equal(r1.ok, true);
    assert.equal(r1.abstained, false);
    assert.equal(r1.results[0].ptr, 'log:sess-d#seq=4');
    assert.equal(r1.results[0].pagedInFromCold, true);
    assert.equal(r1.coldPageIns, 1);

    const tailSec = formatReflexTailSection(r1);
    assert.ok(tailSec && tailSec.id === 'echo-reflex-kernel');
    assert.ok(tailSec.text.includes('冷库回页'));

    // 2b. 回合反馈闭环：v3.2.0 在线反馈仅温和调权 [0.88, 1.12] 不自动晋升 L0，人工 pin/wake/dormant 正常流转
    for (let i = 0; i < 3; i += 1) {
      const rx = await kernel.recall({ sessionId: 's-1', query: 'ECONNREFUSED 3002 端口排查' });
      kernel.observeOutcome({
        traceId: rx.traceId,
        sessionId: 's-1',
        replyText: '根据历史记录 log:sess-d#seq=4，ECONNREFUSED 3002 是本地网关启动顺序问题。',
      });
    }
    const fitOnline = kernel.getFitnessSnapshot();
    assert.equal(fitOnline.counts.l0Reflex, 0, 'v3.2.0 在线反馈不应自动晋升 L0_reflex');

    kernel.applyFitnessAction({ verifiedHumanAction: true, id: 'log:sess-d#seq=4', action: 'pin', note: '人工硬规则置顶' });
    const fit1 = kernel.getFitnessSnapshot();
    assert.ok(fit1.counts.l0Reflex >= 1, '人工 pin 应晋升至 L0_reflex');

    // 手动让一条记忆休眠沉降，再一键唤醒
    kernel.applyFitnessAction({ verifiedHumanAction: true, id: 'log:sess-e#seq=6', action: 'dormant' });
    const fit2 = kernel.getFitnessSnapshot();
    assert.ok(fit2.l2Dormant.some((x) => x.id === 'log:sess-e#seq=6'));

    kernel.applyFitnessAction({ verifiedHumanAction: true, id: 'log:sess-e#seq=6', action: 'wake' });
    const fit3 = kernel.getFitnessSnapshot();
    assert.ok(!fit3.l2Dormant.some((x) => x.id === 'log:sess-e#seq=6'));

    // 2c. Darwin-ECHO 默认策略严格关闭自动烧额度，上限 <= 20 题
    const dSnap = kernel.getDarwinSnapshot();
    assert.equal(dSnap.policy.autoWeeklyEnabled, false);
    assert.ok(dSnap.policy.maxJudgeCases <= 20);
    const updatedPolicy = kernel.setAutoWeeklyPolicy({ enabled: true, maxJudgeCases: 999 });
    assert.equal(updatedPolicy.autoWeeklyEnabled, true);
    assert.equal(updatedPolicy.maxJudgeCases, 20);
    kernel.setAutoWeeklyPolicy({ enabled: false });

    const obs = kernel.getObservabilitySnapshot();
    assert.equal(obs.version, 'echo-kernel/3.0');
    assert.ok(obs.counters.totalRecalls >= 4);
    assert.ok(kernel.getRecentTraces(10).length >= 4);
    kernel.close();
  } finally {
    env.cleanup();
  }
});

test('3. HTTP /api/echo/kernel/* 与 /api/echo/darwin/* 路由鉴权、只读门禁与全量接线核验', async () => {
  const env = seedTestMetaDb();
  const kernel = createEchoMemoryKernel({ dataDir: env.tmpDir, db: env.db });

  assert.equal(isEchoQueryPath('/api/echo/kernel/status'), true);
  assert.equal(isEchoQueryPath('/api/echo/kernel/traces'), true);
  assert.equal(isEchoQueryPath('/api/echo/kernel/fitness'), true);
  assert.equal(isEchoQueryPath('/api/echo/darwin/status'), true);
  assert.equal(isEchoQueryPath('/api/echo/darwin/evolve'), true);

  let readonlyFlag = false;
  const server = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, {
      config: { dataDir: env.tmpDir },
      echoKernel: kernel,
      auth: { check: () => true, needsAuth: () => false },
      readonly: readonlyFlag,
    });
    if (!handled) {
      res.writeHead(404);
      res.end('not found');
    }
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;

  try {
    const st = await fetch(`${base}/api/echo/kernel/status`).then((r) => r.json());
    assert.equal(st.ok, true);
    assert.equal(st.available, true);
    assert.equal(st.version, 'echo-kernel/3.0');

    const rc = await fetch(`${base}/api/echo/kernel/recall`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ query: 'ECONNREFUSED 3002' }),
    }).then((r) => r.json());
    assert.equal(rc.ok, true);
    assert.equal(rc.results[0].ptr, 'log:sess-d#seq=4');

    const tr = await fetch(`${base}/api/echo/kernel/traces`).then((r) => r.json());
    assert.equal(tr.ok, true);
    assert.ok(tr.count >= 1);

    const ds = await fetch(`${base}/api/echo/darwin/status`).then((r) => r.json());
    assert.equal(ds.ok, true);
    assert.equal(ds.policy.autoWeeklyEnabled, false);

    // 只读模式拦写
    readonlyFlag = true;
    const roRes = await fetch(`${base}/api/echo/darwin/policy`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ autoWeeklyEnabled: true }),
    });
    assert.equal(roRes.status, 403);

    // 静态核查主循环与 Core 入口真接线
    const loopSrc = fs.readFileSync(path.resolve('src/agent/loop.mjs'), 'utf8');
    const coreSrc = fs.readFileSync(path.resolve('src/core-entry.mjs'), 'utf8');
    const srvSrc = fs.readFileSync(path.resolve('src/web/server.mjs'), 'utf8');
    assert.ok(loopSrc.includes('this.__echoKernel.recall'));
    assert.ok(loopSrc.includes('this.__echoKernel.observeOutcome'));
    assert.ok(coreSrc.includes('createEchoMemoryKernel'));
    assert.ok(srvSrc.includes('globalThis.__echoKernel'));
  } finally {
    await new Promise((resolve) => server.close(resolve));
    kernel.close();
    env.cleanup();
  }
});

test('4. 回归：Reflex 真实走 evokeMemory + 短连接只读 DB 连续多次检索绝不复用已关闭句柄', async () => {
  const env = seedTestMetaDb();
  // 关闭 seedTestMetaDb 的读写连接，完全模拟线上每次 recall 临时开/关 readonly store 的真实场景
  env.store.close();
  const kernel = createEchoMemoryKernel({
    dataDir: env.tmpDir,
    metaDbPath: env.dbPath,
  });

  try {
    // 第 1 次 recall（L1）：打开 readonly store -> evokeMemory -> 关闭 store
    const r1 = await kernel.recall({
      sessionId: 's-ephemeral',
      query: 'ECONNREFUSED 3002 端口排查',
      limit: 5,
    });
    assert.equal(r1.ok, true);
    assert.equal(r1.stage, 'L1');
    assert.equal(r1.abstained, false);
    assert.equal(r1.results[0].ptr, 'log:sess-d#seq=4');

    // 第 2 次 recall（L1）：必须使用新鲜打开的 db 句柄，绝不报 database is not open
    const r2 = await kernel.recall({
      sessionId: 's-ephemeral',
      query: 'ECONNREFUSED 7310 端口',
      limit: 5,
    });
    assert.equal(r2.ok, true);
    assert.equal(r2.stage, 'L1');
    assert.equal(r2.results[0].ptr, 'log:sess-d#seq=5');

    // 人工 pin 硬规则使 log:sess-d#seq=4 晋升 L0_reflex，随后 recall 必须触发真实 L0 脊髓反射短路！
    for (let i = 0; i < 2; i += 1) {
      const rx = await kernel.recall({ sessionId: 's-ephemeral', query: 'ECONNREFUSED 3002 端口排查' });
      assert.equal(rx.ok, true);
      kernel.observeOutcome({
        traceId: rx.traceId,
        sessionId: 's-ephemeral',
        replyText: '已按 log:sess-d#seq=4 修复 ECONNREFUSED 3002 网关启动顺序问题。',
      });
    }
    kernel.applyFitnessAction({ verifiedHumanAction: true, id: 'log:sess-d#seq=4', action: 'pin', note: '人工硬规则' });
    const rL0 = await kernel.recall({ l0Mode: 'bypass', sessionId: 's-ephemeral', query: 'ECONNREFUSED 3002 端口排查' });
    assert.equal(rL0.ok, true);
    assert.equal(rL0.stage, 'L0', '人工置顶 L0 硬规则后应真正走 L0 脊髓反射弧短路');
    assert.equal(rL0.results[0].ptr, 'log:sess-d#seq=4');

    // L2 深潜回溯（同样用新鲜 readonly db）
    const rL2 = await kernel.recall({ sessionId: 's-ephemeral', query: 'ECONNREFUSED 3002', stage: 'L2', forceDeep: true });
    assert.equal(rL2.ok, true);
    assert.equal(rL2.stage, 'L2');

    // 手动 dormant 必须记录合法惩罚源 'dismissed'（而非无效的 'user_dismiss'）
    const dormRes = kernel.applyFitnessAction({ verifiedHumanAction: true, id: 'log:sess-e#seq=6', action: 'dormant' });
    assert.equal(dormRes.record.lastSource, 'dismissed');

    const obs = kernel.getObservabilitySnapshot();
    assert.ok(obs.counters.l0ShortCircuits >= 1);
    assert.ok(obs.counters.l1Recalls >= 2);
    assert.ok(obs.counters.l2DeepRecalls >= 1);
  } finally {
    kernel.close();
    env.cleanup();
  }
});

test('5. 回归：Darwin-Evaluator 真实写入 mo_ledger_supersede + POST /api/echo/darwin/evolve & rollback + Reranker 状态路由', async () => {
  // 5a. 验证 darwin-evaluator 真实启用 mo_ledger_supersede 废止链（不再因列名错被 catch 吞掉）
  const ev = await createDefaultDarwinEvaluator({ fixturePath: 'builtin-mini' });
  try {
    const rep = await ev.evaluateGenome(DEFAULT_ECHO_GENOME);
    assert.equal(rep.metrics.StaleFactSuppressionRate, 1, 'builtin-mini 废止链必须真实生效');
  } finally {
    ev.cleanup();
  }

  // 5b. 验证 genomeDir 字符串传参、baselineGenome/llmJudgeMaxCases/objectiveScore 对齐、evolve + rollback HTTP 闭环
  const env = seedTestMetaDb();
  const suboptimal = validateAndClampGenome({
    ...DEFAULT_ECHO_GENOME,
    cragAbstainConf: 0.50,
    cragHighConf: 0.85,
    exactSymbolBoost: 0.25,
    supersededPenalty: 0.45,
  });
  saveActiveGenome(env.tmpDir, { ...approvalFor(suboptimal), generation: 0, genome: suboptimal, note: 'init-suboptimal' });

  const kernel = createEchoMemoryKernel({
    dataDir: env.tmpDir,
    db: env.db,
    verifyDarwinApprovalTicket: verifyTestTicket,
    ...(process.env.AGENT_SOUL_TEST_BGE_DIR ? {
      darwinOnnxTier: 'bge-small-zh',
      darwinModelDir: process.env.AGENT_SOUL_TEST_BGE_DIR,
    } : {}),
  });

  // 启动即应成功从磁盘字符串目录加载活跃基因组（source === 'disk'）
  const snapBefore = kernel.getDarwinSnapshot();
  assert.equal(snapBefore.source, 'disk');
  assert.deepEqual(snapBefore.activeGenome, suboptimal);

  let judgeCasesSeen = null;
  const mockEval = async (g) => {
    // 越接近 exactSymbolBoost=0.80 分越高，确保确定性晋级
    const bonus = Math.max(0, 1 - Math.abs(g.exactSymbolBoost - 0.80));
    return {
      metrics: {
        RecallAt5: Math.min(1, 0.70 + 0.28 * bonus),
        MRRAt10: Math.min(1, 0.65 + 0.30 * bonus),
        StaleFactSuppressionRate: 1,
        NegationTop1Acc: 1,
        AbstainPrecision: 1,
        P95LatencyMs: 10,
      },
      diagnostics: { FalseAbstainRate: 0 },
    };
  };

  try {
    const cycle = {
      generations: 3,
      populationSize: 6,
      seed: 7,
      withLlmJudge: true,
      maxJudgeCases: 5,
      evaluateGenomeFn: mockEval,
      selectJudgeCasesFn: ({ maxCases }) => {
        judgeCasesSeen = maxCases;
        return [{ id: 'c1', query: 'test', resultsA: { results: [] }, resultsB: { results: [{ snippet: 'hit' }] } }];
      },
      llmJudgeFn: async ({ prompt }) => {
        const partA = (prompt.split('--- Candidate A ---')[1] || '').split('--- Candidate B ---')[0] || '';
        const winner = partA.includes('hit') ? 'A' : 'B';
        return JSON.stringify({
          winner,
          relevanceScore: winner === 'A' ? { A: 0.9, B: 0.2 } : { A: 0.2, B: 0.9 },
          factualityScore: winner === 'A' ? { A: 0.9, B: 0.2 } : { A: 0.2, B: 0.9 },
          noiseScore: winner === 'A' ? { A: 0.1, B: 0.5 } : { A: 0.5, B: 0.1 },
          rationale: 'prefers hit',
        });
      },
    };
    const draft = await kernel.evolveNow({ ...cycle, dryRun: true });
    const evoRes = await kernel.evolveNow({ ...cycle, ...approvalFor(draft.champion.genome) });
    assert.equal(evoRes.ok, true);
    assert.equal(evoRes.promoted, true);
    assert.equal(judgeCasesSeen, 5, 'llmJudgeMaxCases 必须正确透传');

    const obs = kernel.getObservabilitySnapshot();
    assert.equal(typeof obs.darwin.lastEvolutionSummary.baselineScore, 'number', 'baselineScore 不应为 null');
    assert.equal(typeof obs.darwin.lastEvolutionSummary.championScore, 'number', 'championScore 不应为 null');
    assert.ok(obs.darwin.lastEvolutionSummary.championScore > obs.darwin.lastEvolutionSummary.baselineScore);

    // 经由 HTTP /api/echo/darwin/rollback 与 /api/v3/architecture/status 验证端到端契约
    const server = http.createServer(async (req, res) => {
      const url = new URL(req.url, 'http://127.0.0.1');
      if (url.pathname === '/api/v3/architecture/status') {
        await handleSystemV3Routes(req, res, url, {
          config: { dataDir: env.tmpDir, context: {} },
          echoKernel: kernel,
          json: (r, status, data) => {
            const body = JSON.stringify(data);
            r.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8' });
            r.end(body);
          },
        });
        return;
      }
      const handled = await handleEchoQueryHttp(req, res, {
        config: { dataDir: env.tmpDir },
        echoKernel: kernel,
        auth: { ok: () => true },
        readonly: false,
      });
      if (!handled) {
        res.writeHead(404);
        res.end('not found');
      }
    });
    await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    const { port } = server.address();
    const base = `http://127.0.0.1:${port}`;
    try {
      // POST /api/echo/darwin/evolve (dryRun) 不静默报错
      const httpEvo = await fetch(`${base}/api/echo/darwin/evolve`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ generations: 1, populationSize: 4, dryRun: true }),
      }).then((r) => r.json());
      assert.equal(httpEvo.ok, true);
      assert.ok(httpEvo.baseline, 'Real BGE baseline missing: ' + (httpEvo.reason || 'unknown'));
      assert.equal(typeof httpEvo.baseline.objectiveScore, 'number');
      assert.ok(Number.isFinite(httpEvo.baseline.objectiveScore));

      // POST /api/echo/darwin/rollback 精确回滚至第 0 代
      const httpRb = await fetch(`${base}/api/echo/darwin/rollback`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ generation: 0 }),
      }).then((r) => r.json());
      assert.equal(httpRb.ok, true);
      assert.equal(httpRb.generation, 0);

      // GET /api/v3/architecture/status 返回完整非空 reranker 摘要（签名与字段名对齐）
      const arch = await fetch(`${base}/api/v3/architecture/status`).then((r) => r.json());
      assert.equal(arch.ok, true);
      assert.ok(arch.reranker && typeof arch.reranker === 'object', 'reranker 摘要不应被 catch 吞成 null');
      assert.equal(arch.reranker.activeTier, 'off');
      assert.ok(['v2-m3', 'base', 'off'].includes(arch.reranker.recommendedTier));
      assert.ok(arch.reranker.ramGB > 0, 'ramGB 应来自 hardware.totalRamGb');
      assert.equal(arch.reranker.state, 'idle');
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  } finally {
    kernel.close();
    env.cleanup();
  }
});

test('Darwin keeps an unavailable encoder distinct from a scored baseline', async () => {
  const env = seedTestMetaDb();
  const kernel = createEchoMemoryKernel({
    dataDir: env.tmpDir, db: env.db, darwinOnnxTier: 'bge-small-zh',
    darwinModelDir: path.join(env.tmpDir, 'missing'),
    verifyDarwinApprovalTicket: verifyTestTicket,
  });
  try {
    const before = kernel.getDarwinSnapshot();
    const proposal = await kernel.evolveNow({dryRun:true, generations:1, populationSize:4});
    assert.equal(proposal.status, 'PROPOSAL_ONLY');
    assert.equal(proposal.reason, 'DARWIN_ONNX_UNAVAILABLE');
    assert.equal(proposal.baseline, null);
    assert.equal(proposal.champion, null);
    assert.equal(proposal.promoted, false);
    assert.deepEqual(kernel.getDarwinSnapshot().activeGenome, before.activeGenome);
  } finally {
    kernel.close();
    env.cleanup();
  }
});

test('6. 回归：Self-Echo 防自我引用回声室护栏（过滤系统自注入 + 复述长文自引用 + 命名空间归一 activePtrs，不误杀权威《墨》）', async () => {
  // 6a. 单元测试 isSelfEchoMemory 边界
  const pasted = '为什么慢到 2098 ms？纯混合检索本身只花了 177 ms，多出来的是 ONNX 向量模型和窗口向量矩阵的首次冷加载。';
  assert.equal(
    isSelfEchoMemory({ ptr: 'log:sess-a#seq=9', snippet: pasted }, pasted + ' 请帮忙复核一下这段分析'),
    true,
    '高度重合本轮粘贴正文的历史日志帧应被判为 Self-Echo',
  );
  assert.equal(
    isSelfEchoMemory({ ptr: 'log:sess-a#seq=10', snippet: '[ECHO L1 神经召回 · 92ms · conf=0.81] 历史记录' }, '测试自注入'),
    true,
    '含 ECHO 自注入头的回声文本必须被拦截',
  );
  assert.equal(
    isSelfEchoMemory({ ptr: '墨:101', source: 'ledger', snippet: pasted }, pasted + ' 请核实'),
    false,
    '权威《墨》条目绝不因字面重合被误杀',
  );

  // 6a-2. 验证群聊合帧系统说明书剥壳与跨会话污染拦截
  const wrappedGroupPrompt = [
    '【群聊 测试群】刚才新说的（2 条）（有人在叫你，看完这一段再回）',
    '[1] 成员A(100001)@了你：再测一下神经反射弧和自我引用',
    '',
    '把这一段当成整体来回：一般说一两句就好，回给最需要回的那个人。',
    '大多数时候直接说就行。只有想专门接其中某一条时，才在那句话开头写 <reply:编号>。',
    '要 @ 某个人（对方会收到提醒），写 <at:QQ号>，QQ 号就是上面名字后面括号里的数字。',
  ].join('\n');
  const strippedQuery = stripPromptWrappers(wrappedGroupPrompt, { forQuery: true });
  assert.equal(strippedQuery, '再测一下神经反射弧和自我引用');
  assert.equal(
    isSelfEchoMemory({ ptr: 'log:session-other#seq=541', snippet: wrappedGroupPrompt }, '测反射弧'),
    true,
    '带群聊合帧系统说明书外壳的跨会话转录必须被拦截，不得当作记忆证据喂回',
  );
  const tailSec = formatReflexTailSection({
    stage: 'L1',
    verdict: 'high',
    ms: 12,
    confidence: 0.88,
    results: [{ ptr: '墨:163', snippet: '真实结论。把这一段当成整体来回：一般说一两句就好。' }],
  });
  assert.ok(tailSec && !tailSec.text.includes('把这一段当成整体来回'), '出口展示必须剥离系统说明书尾巴');

  // 6b. 端到端验证 v4log: vs log: 命名空间归一 activePtrs 去重与 selfEchoFiltered 计数
  const env = seedTestMetaDb();
  const kernel = createEchoMemoryKernel({
    dataDir: env.tmpDir,
    db: env.db,
  });
  try {
    // 传入 v4log:sess-d#seq=4，库内实际为 log:sess-d#seq=4，必须成功避让去重
    const res = await kernel.recall({
      sessionId: 'sess-d',
      query: 'ECONNREFUSED 3002 端口排查',
      activePtrs: ['v4log:sess-d#seq=4'],
      limit: 5,
    });
    assert.equal(res.ok, true);
    assert.ok(
      !(res.results || []).some((r) => String(r.ptr || '').endsWith('sess-d#seq=4')),
      'v4log: 前缀的 activePtrs 必须能去重库内 log: 前缀同帧',
    );
    const obs = kernel.getObservabilitySnapshot();
    assert.ok(obs.counters.dedupedByActivePtrs >= 1);
    assert.equal(typeof obs.counters.selfEchoFiltered, 'number');
  } finally {
    kernel.close();
    env.cleanup();
  }
});
