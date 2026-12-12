import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { openDatabase } from '../src/db/engine.mjs';
import { openEchoPtr } from '../src/db/echo.mjs';
import { ensureGraphSchema } from '../src/db/echo-graph.mjs';
import { createEchoGraphHmmTracker } from '../src/db/echo-graph-hmm.mjs';
import { DEFAULT_ECHO_GENOME, getGenomeFilePath, runEvolutionCycle } from '../src/db/echo-evolution.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';
import { createHmmActiveDispatcher } from '../src/organs/hmm-active-dispatcher.mjs';
import { buildBenchmarkEnv, createDeterministicEmbedder } from './echo-golden-benchmark.mjs';
import { parseCliArgs, runDarwinCli } from './darwin-echo-evolve.mjs';

const SOURCE = 'echo-golden-bench-src';
const SESSION = 'feedback-audit-original';
const QUERY = 'CACHE_RING_V4 QuasarBuffer overflow prevention';
const EVIDENCE = [
  'CACHE_RING_V4 uses QuasarBuffer overflow prevention with reserveSlots fixed at 48.',
  'QuasarBuffer verification notes retain the original reserveSlots snapshot.',
];
const FIXTURE = {
  name: 'feedback-audit',
  synthetic: true,
  corpus: {
    sessions: [{ id: SESSION, title: 'Replay evidence' }],
    words: EVIDENCE.map((text, i) => ({
      id: `evidence-${i}`, sessionId: SESSION, seq: i + 1, text, role: 'user', t: '2026-12-10T00:00:00.000Z',
    })),
  },
  queries: [{ id: 'q', category: 'exact_symbol', query: QUERY, expectedIds: ['evidence-0'] }],
};

export async function withFeedbackFixture(fn) {
  const env = await buildBenchmarkEnv(FIXTURE, createDeterministicEmbedder());
  let graph, kernel;
  try {
    graph = openDatabase(':memory:');
    ensureGraphSchema(graph);
    const insert = graph.prepare('INSERT INTO gn (sid,node_id,kind,session,seq,t_ms,calls) VALUES (?,?,?,?,?,?,?)');
    for (let i = 0; i < EVIDENCE.length; i += 1) {
      insert.run(SOURCE, `w:${i}`, 'word', SESSION, i + 1, Date.parse('2026-12-10T00:00:00Z'), 8 + i);
    }
    graph.prepare('INSERT INTO ge (sid,src,dst,kind,weight) VALUES (?,?,?,?,?)')
      .run(SOURCE, 'w:0', 'w:1', 'adjacent', 0.41);
    graph.prepare('INSERT INTO gdamp (sid,node_id,ignore_streak,damping,updated_ms) VALUES (?,?,?,?,?)')
      .run(SOURCE, 'w:0', 4, 0.55, Date.parse('2026-12-10T00:00:00Z'));
    const tracker = createEchoGraphHmmTracker({ minTurnsForPush: 1, pushThreshold: 0.2 });
    const dispatcher = createHmmActiveDispatcher({ tracker });
    kernel = createEchoMemoryKernel({
      dataDir: env.tmpDir, db: env.db, rerankerFn: async () => [],
    });
    const graphRows = () => ({
      nodes: graph.prepare('SELECT * FROM gn ORDER BY sid,node_id').all(),
      edges: graph.prepare('SELECT * FROM ge ORDER BY sid,src,dst,kind').all(),
      damping: graph.prepare('SELECT * FROM gdamp ORDER BY sid,node_id').all(),
    });
    return await fn({ env, kernel, tracker, dispatcher, graph, graphRows, query: QUERY, session: SESSION });
  } finally {
    kernel?.close();
    graph?.close();
    env.cleanup();
  }
}

export function qualifyingAuditEvaluator(genome) {
  const strength = Math.min(1, 0.77 + (genome.exactSymbolBoost - DEFAULT_ECHO_GENOME.exactSymbolBoost) * 0.3);
  return {
    metrics: { RecallAt5: strength, MRRAt10: strength, StaleFactSuppressionRate: 1, NegationTop1Acc: 1, AbstainPrecision: 1, P95LatencyMs: 5 },
    diagnostics: { FalseAbstainRate: 0 },
  };
}

export async function runFeedbackAudit({ turns = 1000 } = {}) {
  assert.ok(Number.isInteger(turns) && turns >= 1000);
  return withFeedbackFixture(async ({ env, kernel, tracker, dispatcher, graph, graphRows, query, session }) => {
    const detachedFitnessBefore = kernel.fitnessStore.snapshot().records;
    const graphBefore = graphRows();
    assert.equal(fs.existsSync(kernel.fitnessStore.filePath), false);
    const originalPtrs = EVIDENCE.map((_, i) => `log:${session}#seq=${i + 1}`);
    const originalTexts = originalPtrs.map((ptr) => openEchoPtr(env.db, ptr));
    for (const [i, item] of originalTexts.entries()) assert.equal(item?.word?.text, EVIDENCE[i]);
    const citationCounts = { normal: 0, negative: 0, paraphrase: 0, absent: 0 };
    const selection = Object.keys(citationCounts);
    let fitnessMutations = 0, graphEdgeMutations = 0, graphCallMutations = 0;
    let graphDampingMutations = 0, sessionMutations = 0;
    let originalPtrChecks = 0, originalPtrsRetained = 0;
    let graphWrites = Number(graph.prepare('SELECT total_changes() AS n').get().n);
    let graphRowsWritten = 0;
    let fitnessWriteEvents = 0;
    kernel.fitnessStore.onChange(() => { fitnessWriteEvents += 1; });
    for (let i = 0; i < turns; i += 1) {
      const sessionId = 'feedback-replay';
      const nowMs = Date.parse('2026-12-12T00:00:00Z') + i * 1000;
      const pulse = await dispatcher.observeAndDeliver({ sessionId, text: query, metaDb: env.db, graphDb: graph, nowMs });
      assert.ok(pulse.activeChain?.primaryPtr, 'HMM replay must have an active chain');
      const recall = await kernel.recall({ sessionId, query });
      assert.ok(recall.ok && recall.results.length > 0, 'Recall must produce an outcome trace');
      const kind = selection[i % selection.length];
      citationCounts[kind] += 1;
      const ptrs = [...new Set([pulse.activeChain.primaryPtr, ...recall.results.map((r) => r.ptr)])].join(' ');
      const reply = {
        normal: `Use the original result ${ptrs}.`,
        negative: `Reject the recommendation cited at ${ptrs}.`,
        paraphrase: 'Nearly four dozen entries stay available to prevent saturation.',
        absent: 'The forecast calls for rain this evening.',
      }[kind];
      const beforeSession = JSON.stringify(tracker.getSessionState(sessionId, nowMs));
      const outcome = kernel.observeOutcome({ traceId: recall.traceId, sessionId, replyText: reply });
      const graphOutcome = dispatcher.evaluateImplicitAdoption({ sessionId, assistantText: reply, graphDb: graph, nowMs });
      const ack = tracker.acknowledgePush({ sessionId, ptr: pulse.activeChain.primaryPtr, graphDb: graph, metaDb: env.db });
      assert.equal(ack.diagnosticOnly, true);
      assert.equal(ack.updated, 0);
      assert.equal(outcome.observed && outcome.diagnosticOnly && outcome.observations.length > 0, true);
      assert.equal(graphOutcome.evaluated && graphOutcome.diagnosticOnly, true);

      if (!same(kernel.fitnessStore.snapshot().records, detachedFitnessBefore)) fitnessMutations += 1;
      const after = graphRows();
      if (!same(after.edges, graphBefore.edges)) graphEdgeMutations += 1;
      if (!same(after.nodes, graphBefore.nodes)) graphCallMutations += 1;
      if (!same(after.damping, graphBefore.damping)) graphDampingMutations += 1;
      if (JSON.stringify(tracker.getSessionState(sessionId, nowMs)) !== beforeSession) sessionMutations += 1;
      const writes = Number(graph.prepare('SELECT total_changes() AS n').get().n);
      graphRowsWritten += writes - graphWrites;
      graphWrites = writes;
      for (const [j, ptr] of originalPtrs.entries()) {
        originalPtrChecks += 1;
        if (openEchoPtr(env.db, ptr)?.word?.text === originalTexts[j].word.text) originalPtrsRetained += 1;
      }
    }

    assert.equal(fs.existsSync(kernel.fitnessStore.filePath), false);
    const args = {
      evaluateGenomeFn: qualifyingAuditEvaluator, dataDir: env.tmpDir, generations: 3, populationSize: 6, seed: 42,
    };
    const unsigned = await runEvolutionCycle(args);
    assert.equal(unsigned.qualifiesForPromotion, true);
    assert.ok(unsigned.proposal);
    const custom = await kernel.evolveNow(args);
    assert.ok(custom.proposal);
    const fixturePath = path.join(env.tmpDir, 'audit-fixture.json');
    fs.writeFileSync(fixturePath, JSON.stringify(FIXTURE), 'utf8');
    const cli = await runDarwinCli(parseCliArgs([
      `--data-dir=${env.tmpDir}`, `--fixture=${fixturePath}`, '--generations=1', '--population=4',
    ]));
    assert.ok(cli.proposal);
    const unsignedGenomePromotions = [unsigned, custom, cli].filter((r) => r.promoted).length;
    assert.equal(fs.existsSync(getGenomeFilePath(env.tmpDir)), false);

    const report = {
      schema: 'echo-rsi-feedback-audit/1', turns, citationCounts,
      fitnessMutations, fitnessWriteEvents, graphEdgeMutations, graphCallMutations,
      graphDampingMutations, graphRowsWritten, sessionMutations, unsignedGenomePromotions,
      originalPtrChecks, originalPtrsRetained, originalPtrRetentionRate: originalPtrsRetained / originalPtrChecks,
    };
    for (const key of ['fitnessMutations', 'fitnessWriteEvents', 'graphEdgeMutations', 'graphCallMutations', 'graphDampingMutations',
      'graphRowsWritten', 'sessionMutations', 'unsignedGenomePromotions']) assert.equal(report[key], 0, key);
    assert.equal(report.originalPtrRetentionRate, 1);
    return { ok: true, ...report };
  });
}

function same(a, b) {
  return JSON.stringify(a) === JSON.stringify(b);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try { console.log(JSON.stringify(await runFeedbackAudit(), null, 2)); }
  catch (error) { console.error(error); process.exitCode = 1; }
}
