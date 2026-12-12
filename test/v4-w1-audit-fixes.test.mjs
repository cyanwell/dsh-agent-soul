import assert from 'node:assert/strict';
import { createHash, createHmac, randomBytes } from 'node:crypto';
import { EventEmitter } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { callTool } from '../src/adapters/mcp-tools.mjs';
import {
  DEFAULT_ECHO_GENOME, darwinApprovalPayload, describeDarwinEvaluation, fingerprintDarwinDataset,
  getDarwinApprovalBinding, loadActiveGenome, rollbackGenome, runEvolutionCycle, saveActiveGenome,
} from '../src/db/echo-evolution.mjs';
import { ackGraphCalls, echoGraphSearch, recordCalls } from '../src/db/echo-graph.mjs';
import { createDefaultDarwinEvaluator } from '../src/memory/darwin-evaluator.mjs';
import { purifyEchoHygiene } from '../src/memory/echo-hygiene.mjs';
import { handleEchoQueryHttp } from '../src/web/echo-query-http.mjs';
import { runPublicBenchmark } from '../tools/bench-public-runner.mjs';
import { runTernaryBenchmark } from '../tools/bench-ternary-recall.mjs';
import { parseCliArgs, runDarwinCli } from '../tools/darwin-echo-evolve.mjs';
import { createDeterministicEmbedder } from '../tools/echo-golden-benchmark.mjs';
import { auditSplits } from '../tools/echo-rsi-audit-splits.mjs';
import { withFeedbackFixture, qualifyingAuditEvaluator } from '../tools/echo-rsi-feedback-audit.mjs';

const independentFixture = {
  corpus: { words: [{ text: 'Scheduled bridge maintenance uses the eastern route.' }] },
  queries: [{ query: 'Which bridge route is scheduled?' }],
};
const provenance = {
  ...fingerprintDarwinDataset(independentFixture), embedderBackend: 'onnx',
  embedderSha256: createHash('sha256').update('attested-test-model').digest('hex'),
};

async function withTmp(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'w1-audit-fixes-'));
  try { return await fn(dir); } finally { fs.rmSync(dir, { recursive: true, force: true }); }
}

async function request(url, deps, body) {
  const req = Object.assign(new EventEmitter(), { method: body === undefined ? 'GET' : 'POST', url, headers: {} });
  let status, result;
  const handling = handleEchoQueryHttp(req, { writeHead(code) { status = code; }, end(chunk) { result = JSON.parse(chunk); } }, {
    auth: { ok: () => true }, ...deps,
  });
  if (body !== undefined) queueMicrotask(() => { req.emit('data', Buffer.from(JSON.stringify(body))); req.emit('end'); });
  assert.equal(await handling, true);
  return { status, result };
}

test('P0 and P1-7: CLI HMAC ticket binds the release and rollback rejects unverified historical entries', async () => {
  await withTmp(async (dir) => {
    const key = randomBytes(32);
    const beforeKey = process.env.ECHO_DARWIN_APPROVAL_KEY;
    process.env.ECHO_DARWIN_APPROVAL_KEY = key.toString('hex');
    const sign = (binding) => {
      const approver = 'test-reviewer';
      return { schema: 'echo-darwin-release/1', approver, ...binding,
        signature: createHmac('sha256', key).update(darwinApprovalPayload(approver, binding)).digest('hex') };
    };
    try {
      const args = [`--data-dir=${dir}`, '--generations=3', '--population=6', '--seed=42'];
      const harness = { resolveEmbedder: async () => ({}), createEvaluator: async () => ({
        evaluationProvenance: provenance, evaluateGenome: qualifyingAuditEvaluator, cleanup() {},
      }) };
      const draft = await runDarwinCli(parseCliArgs(args), harness);
      assert.equal(draft.qualifiesForPromotion, true);
      assert.equal(draft.promoted, false);
      assert.ok(fs.existsSync(draft.proposal.path));
      assert.throws(() => parseCliArgs([...args, '--approval-source=anything']), /Unknown/);
      await assert.rejects(runDarwinCli(parseCliArgs([...args, '--promote-approved']), harness), /requires --approval-ticket/);
      const ticket = sign(draft.approvalBinding);
      const unsigned = await runEvolutionCycle({ evaluateGenomeFn: qualifyingAuditEvaluator, dataDir: dir,
        promoteApproved: true, approvalSource: 'anything', evaluationProvenance: provenance });
      assert.equal(unsigned.promoted, false);
      const file = path.join(dir, 'approval.json');
      const release = (value) => {
        fs.writeFileSync(file, JSON.stringify(value), 'utf8');
        return runDarwinCli(parseCliArgs([...args, '--promote-approved', `--approval-ticket=${file}`]), harness);
      };
      for (const bad of ['anything', { ...ticket, approver: 'other' },
        { ...ticket, signature: randomBytes(32).toString('hex') },
        sign({ ...draft.approvalBinding, genomeSha256: provenance.datasetSha256 }),
        sign({ ...draft.approvalBinding, datasetSha256: provenance.embedderSha256 }),
        sign({ ...draft.approvalBinding, embedderSha256: provenance.datasetSha256 })]) {
        assert.equal((await release(bad)).promoted, false);
        assert.equal(loadActiveGenome(dir).exists, false);
      }
      assert.equal((await release({ ...ticket, candidateGenome: { ...draft.champion.genome, rrfK: 95 } })).promoted, false);
      const promoted = await release({ ...ticket, candidateGenome: draft.champion.genome });
      assert.equal(promoted.promoted, true);
      assert.equal(promoted.candidateSelection, 'ticket');
      assert.equal(promoted.totalEvaluations, 2);
      const active = loadActiveGenome(dir);
      assert.equal(active.generation, 1);
      assert.deepEqual(active.genome, draft.champion.genome);
      assert.deepEqual(active.history[1].approvalTicket, ticket);

      const second = { ...DEFAULT_ECHO_GENOME, rrfK: 83 };
      assert.equal(saveActiveGenome(dir, { genome: second, promoteApproved: true,
        evaluationProvenance: provenance, approvalTicket: sign(getDarwinApprovalBinding(second, provenance)) }).ok, true);
      const original = fs.readFileSync(active.path, 'utf8');
      const forged = JSON.parse(original);
      delete forged.history[1].approvalTicket;
      forged.history[0].genome.rrfK = 97;
      fs.writeFileSync(active.path, JSON.stringify(forged));
      assert.equal(rollbackGenome(dir, { targetGeneration: 0 }).reason, 'ROLLBACK_TARGET_UNAPPROVED');
      assert.equal((await runDarwinCli(parseCliArgs([...args, '--rollback']), harness)).reason, 'ROLLBACK_TARGET_UNAPPROVED');
      forged.history[1].approvalTicket = ticket;
      forged.history[1].genome.rrfK = 93;
      fs.writeFileSync(active.path, JSON.stringify(forged));
      assert.equal(rollbackGenome(dir).reason, 'ROLLBACK_TARGET_UNAPPROVED');
      assert.equal(loadActiveGenome(dir).generation, 2);
      fs.writeFileSync(active.path, original);
      assert.equal((await runDarwinCli(parseCliArgs([...args, '--rollback']), harness)).generation, 1);
      assert.equal((await runDarwinCli(parseCliArgs([...args, '--rollback']), harness)).generation, 0);
      assert.deepEqual(loadActiveGenome(dir).genome, DEFAULT_ECHO_GENOME);
    } finally {
      if (beforeKey === undefined) delete process.env.ECHO_DARWIN_APPROVAL_KEY;
      else process.env.ECHO_DARWIN_APPROVAL_KEY = beforeKey;
    }
  });
});

test('P0: changing the Golden file metadata or a hash embedder identity does not make either eligible', async () => {
  await withTmp(async (dir) => {
    const golden = JSON.parse(fs.readFileSync(new URL('./fixtures/echo-golden-benchmark.json', import.meta.url), 'utf8'));
    const renamed = { ...golden, name: 'private-quality', description: 'production release evaluation', synthetic: false,
      queries: [...golden.queries].reverse() };
    const fixturePath = path.join(dir, 'private-quality.json');
    fs.writeFileSync(fixturePath, JSON.stringify(renamed), 'utf8');
    const { isSynthetic: _removed, ...hash } = createDeterministicEmbedder();
    const spoofed = { ...hash, modelId: 'local/production', modelSpec: { ...hash.modelSpec, modelId: 'local/production' } };
    const evaluator = await createDefaultDarwinEvaluator({ fixturePath, embedder: spoofed });
    try {
      assert.equal(evaluator.evaluationProvenance.isSyntheticFixture, true);
      assert.equal(evaluator.evaluationProvenance.isSyntheticEmbedder, true);
      assert.equal(evaluator.evaluationProvenance.querySetSha256, fingerprintDarwinDataset(golden).querySetSha256);
      for (const embedder of [spoofed, { ...spoofed, kind: 'onnx',
        modelSpec: { ...spoofed.modelSpec, modelSha256: provenance.embedderSha256 } }]) {
        assert.equal(describeDarwinEvaluation(independentFixture, embedder).isSyntheticEmbedder, true);
      }
      const ticketAsIfReal = { ...provenance, ...fingerprintDarwinDataset(renamed) };
      const result = await runEvolutionCycle({ evaluateGenomeFn: qualifyingAuditEvaluator, dataDir: dir,
        promoteApproved: true, evaluationProvenance: ticketAsIfReal, approvalTicket: {}, verifyApprovalTicket: () => true });
      assert.equal(result.promotionBlockedReason, 'SYNTHETIC_EVALUATOR_BLOCKED_FROM_PRODUCTION');
      assert.equal(loadActiveGenome(dir).exists, false);
    } finally { evaluator.cleanup(); }
  });
});

test('P1-1: raw, HTTP and model acknowledgement attempts cannot write calls or damping', async () => {
  await withFeedbackFixture(async ({ env, graph, graphRows, kernel, tracker, query, session }) => {
    const sid = 'echo-golden-bench-src';
    const nodeId = 'w:0';
    const sessionId = 'ack-review';
    tracker.observeTurn({ sessionId, text: query, metaDb: env.db, graphDb: graph });
    const baseline = graphRows();
    const state = tracker.getSessionState(sessionId, 10);
    assert.equal(tracker.acknowledgePush({ sid, nodeId, sessionId, graphDb: graph }).diagnosticOnly, true);
    assert.equal(ackGraphCalls(graph, sid, [nodeId]).updated, 0);
    assert.equal(recordCalls(graph, sid, [nodeId]), 0);
    assert.deepEqual(tracker.getSessionState(sessionId, 10), state);
    const previousTracker = globalThis.__echoHmmTracker;
    globalThis.__echoHmmTracker = tracker;
    try {
      const mcp = JSON.parse(await callTool('soul_echo_pulse', { action: 'ack', sessionId, sid, nodeId, verifiedHumanAction: true }));
      assert.equal(mcp.diagnosticOnly, true);
      assert.equal(mcp.updated, 0);
    } finally {
      if (previousTracker === undefined) delete globalThis.__echoHmmTracker;
      else globalThis.__echoHmmTracker = previousTracker;
    }
    const deps = { echoKernel: kernel, hmmTracker: tracker, metaStore: env.store, metaDbPath: env.metaPath, graphDb: graph };
    assert.equal((await request('/api/echo/hmm/ack', deps, { sid, nodeId })).status, 403);
    const opened = await request('/api/echo/open?ptr=' + encodeURIComponent(`log:${session}#seq=1`) + '&ack=1', deps);
    assert.equal(opened.result.diagnosticOnly, true);
    for (const action of ['pin', 'dormant', 'wake']) {
      assert.equal((await request('/api/echo/kernel/fitness/action', deps, { id: 'card:blocked', action })).status, 403);
    }
    assert.equal(kernel.fitnessStore.has('card:blocked'), false);
    assert.deepEqual(graphRows(), baseline);

    assert.equal((await request('/api/echo/kernel/fitness/action', deps,
      { id: 'card:confirmed', action: 'pin', verifiedHumanAction: true })).result.record.tier, 'L0_reflex');
    assert.equal(tracker.acknowledgePush({ sid, nodeId, sessionId, graphDb: graph, verifiedHumanAction: true }).updated, 1);
    assert.equal(graphRows().nodes[0].calls, baseline.nodes[0].calls + 1);
    assert.equal(graphRows().damping[0].damping, 1);
  });
});

test('P1-1: hygiene reports demotion candidates and waits for human confirmation', async () => {
  await withFeedbackFixture(async ({ env, kernel }) => {
    const insert = env.db.prepare('INSERT INTO mo_ledger (t,type,text,by,by_user) VALUES (?,?,?,?,0)');
    insert.run('2026-12-01T00:00:00Z', 'fact', 'Monthly records use the staging queue.', 'fixture');
    insert.run('2026-12-02T00:00:00Z', 'fact', 'Monthly records use the staging queue.', 'fixture');
    const opts = { fitnessStore: kernel.fitnessStore };
    const report = purifyEchoHygiene(env.db, opts);
    assert.equal(report.demotedCount, 0);
    assert.ok(report.demotionCandidates.length);
    assert.equal(fs.existsSync(kernel.fitnessStore.filePath), false);
    const approved = purifyEchoHygiene(env.db, { ...opts, verifiedHumanAction: true });
    assert.ok(approved.demotedCount > 0);
    assert.equal(env.db.prepare('SELECT count(*) AS n FROM mo_ledger').get().n, 2);
  });
});

test('P1-2: graph ranking is unchanged by legacy weight mutations unless explicitly enabled', async () => {
  await withFeedbackFixture(async ({ env, graph }) => {
    const query = 'QuasarBuffer';
    const deps = { metaStore: env.store, graphDb: graph };
    const read = () => echoGraphSearch(env.db, graph, query, { nowMs: 1760000000000 }).results;
    const legacy = () => echoGraphSearch(env.db, graph, query, { useLegacyImplicitFitness: true }).results;
    const mutate = (winner) => {
      graph.exec('UPDATE gn SET calls = 0; UPDATE ge SET weight = 0.11; DELETE FROM gdamp');
      graph.prepare('UPDATE gn SET calls = 1000000 WHERE node_id = ?').run(winner);
      graph.prepare('INSERT INTO gdamp (sid,node_id,ignore_streak,damping) VALUES (?,?,3,0.25)')
        .run('echo-golden-bench-src', winner === 'w:0' ? 'w:1' : 'w:0');
      if (winner === 'w:1') graph.exec('UPDATE ge SET weight = 1');
    };
    mutate('w:0');
    const a = read();
    const apiA = await request('/api/echo/graph?q=QuasarBuffer', deps);
    assert.equal(legacy()[0].nodeId, 'w:0');
    mutate('w:1');
    assert.deepEqual(read(), a);
    assert.equal(legacy()[0].nodeId, 'w:1');
    const apiB = await request('/api/echo/graph?q=QuasarBuffer', deps);
    assert.equal(apiB.status, 200);
    assert.deepEqual(apiA.result.results, apiB.result.results);
    const apiLegacy = await request('/api/echo/graph?q=QuasarBuffer&useLegacyImplicitFitness=true', deps);
    assert.equal(apiLegacy.result.results[0].nodeId, 'w:1');
    assert.ok(apiLegacy.result.results[0].calls > 0);
  });
});

test('P1-3: split audit joins nested lineage and audits structured exact and near duplicate text', () => {
  const near = 'Bridge maintenance starts at noon on the eastern service road.';
  const report = auditSplits({
    dev: [
      { id: 'root', threadId: 'thread', conversationId: 'conversation', answers: [{ text: '\uFF21\uFF22\uFF23  DEF' }] },
      { id: 'near-dev', messages: [{ role: 'user', content: [{ text: near }] }] },
    ],
    holdout: [{ id: 'child', parentThreadId: 'thread', evidence: [{ snippet: 'ABC DEF' }] },
      { id: 'near-hold', answers: [{ content: { text: near.slice(0, -1) + '!' } }] }],
    adversarial: [{ id: 'descendant', rootThreadId: 'thread', parentId: 'child' }, { id: 'related', conversationId: 'conversation' }],
  });
  const component = report.violations.find((v) => v.kind === 'cross_split_component' && v.members.some((x) => x.id === 'root'));
  assert.deepEqual(component.members.map(({ id }) => id), ['root', 'child', 'descendant', 'related']);
  assert.ok(report.violations.some((v) => v.kind === 'exact_duplicate' && v.left.id === 'root' && v.right.id === 'child'));
  assert.ok(report.violations.some((v) => v.kind === 'near_duplicate' && v.left.id === 'near-dev' && v.right.id === 'near-hold' && v.jaccard >= 0.8));
});

test('P1-4: session, document and source keys independently expose +/-2 overlaps within and across splits', () => {
  const report = auditSplits({
    dev: [
      { id: 'q', sessionId: 's', windowIndex: 10, evidence: [{ sessionId: 's', docId: 'new-doc', windowIndex: 12 }] },
      { id: 'from-doc', docId: 'd', sourceId: 'unrelated', windowIndex: 20 },
      { id: 'other-evidence', evidence: [{ sessionId: 'other-session', docId: 'd', windowIndex: 18 }] },
      { id: 'from-source', sourceId: 'index', windowIndex: 32 },
    ],
    holdout: [{ id: 'across', evidence: [{ sessionId: 'isolated', docId: 'isolated-doc', sourceId: 'index', windowIndex: 30 }] }],
  });
  const pairs = report.violations.filter((v) => v.kind === 'overlapping_window').map((v) => [v.left.id, v.right.id]);
  assert.deepEqual(pairs, [['q', 'q'], ['from-doc', 'other-evidence'], ['from-source', 'across']]);
});

test('P1-5: forward data rejects conflicting metadata and unstamped visible evidence', () => {
  const T0 = '2026-12-12T00:00:00Z';
  const early = '2026-12-11T00:00:00Z', later = '2026-12-13T00:00:00Z', latest = '2026-12-14T00:00:00Z';
  const report = auditSplits({ T0, forward: [
    { id: 'contradictory', sessionStart: later, asOf: later, timestamp: early, createdAt: later, eventTime: latest },
    { id: 'no-time', sessionStart: later, asOf: latest, evidence: [{ snippet: 'Unknown source time.' }] },
    { id: 'future', asOf: later, evidence: [{ text: 'Known after snapshot.', availableAt: later, createdAt: latest }] },
    { id: 'visible', sessionStart: later, timestamp: latest, asOf: latest, evidence: [{ text: 'Source predates the topic.', visibleAt: early }] },
    { id: 'malformed', asOf: later, evidence: [{ text: 'Invalid visibility date.', visibleAt: 'unknown' }] },
  ] });
  const reasons = (id) => report.violations.filter((v) => v.record?.id === id).map((v) => v.reason);
  assert.ok(reasons('contradictory').includes('forward_timestamp_not_after_t0'));
  assert.ok(reasons('contradictory').includes('event_precedes_session_start'));
  assert.ok(reasons('contradictory').includes('as_of_precedes_query'));
  assert.ok(reasons('no-time').includes('missing_evidence_timestamp'));
  assert.ok(reasons('future').includes('evidence_after_snapshot'));
  assert.ok(reasons('malformed').includes('missing_evidence_timestamp'));
  assert.deepEqual(reasons('visible'), []);
});

test('P1-6: benchmark launcher rejects empty, skipped and falsified evaluations and observes actual write calls', async () => {
  await withTmp(async (dir) => {
    const datasetPath = path.join(dir, 'benchmark.json');
    const runnerPath = path.join(dir, 'adapter.mjs');
    const adapter = (evaluate) => fs.writeFileSync(runnerPath, `
      export const protocol = {suite:'LoCoMo',version:'1',zeroOverride:true};
      ${evaluate}
      export function runBenchmark(r) {
        return {metrics:{recall:1},audit:{zeroOverride:true,overrides:[],writeTier:r.writeTier,
          datasetSha256:r.datasetSha256,evaluatedCount:r.seed===4?0:r.evaluations.length,
          writeLlmCalls:r.seed===2?1:0,cloudWriteLlmCalls:r.seed===2?1:0,cloudExtractionCalls:r.seed===2?1:0}};
      }`);
    adapter('export async function evaluateItem(item, hooks) { if (hooks.seed === 1) return; if (hooks.seed === 3) { try { await hooks.runWriteLlm({ location: "cloud", purpose: "extract" }, async () => item); } catch {} } return { id: item.id, prediction: "ok", score: 1 }; }');
    const options = { datasetPath, runnerPath, suite: 'LoCoMo', writeTier: 'local_zero_llm' };
    fs.writeFileSync(datasetPath, '[]', 'utf8');
    await assert.rejects(runPublicBenchmark(options), /nonempty/);
    fs.writeFileSync(datasetPath, JSON.stringify([{ id: 1 }, { id: 2 }]), 'utf8');
    await assert.rejects(runPublicBenchmark({ ...options, seed: 1 }), /No evaluation result/);
    await assert.rejects(runPublicBenchmark({ ...options, seed: 2, writeTier: 'cloud_light_extract' }), /observed write-stage hook calls/);
    await assert.rejects(runPublicBenchmark({ ...options, seed: 3 }), /observed write-stage hook calls|had write-stage/);
    await assert.rejects(runPublicBenchmark({ ...options, seed: 4 }), /evaluation count/);
    assert.equal((await runPublicBenchmark(options)).evaluatedCount, 2);
  });
});

test('P1-6: Track B names the actual word ordinal exclusion', async () => {
  const lines = [];
  const original = console.log;
  console.log = (...args) => lines.push(args.join(' '));
  try {
    await runTernaryBenchmark(['--synthetic', '--track=b', '--queries=3', '--precond=raw', '--gammas=0.5',
      '--m-list=100', '--workers=1']);
  } finally {
    console.log = original;
  }
  assert.ok(lines.some((line) => /Track B.*word_ord.*exclusion/u.test(line)));
  assert.ok(lines.every((line) => !line.includes('Leave-Session-Out')));
});

test('Re-audit P0: zero-width char mutation on built-in Golden fixture stays synthetic', () => {
  const golden = JSON.parse(fs.readFileSync(new URL('./fixtures/echo-golden-benchmark.json', import.meta.url), 'utf8'));
  const mutated = structuredClone(golden);
  mutated.name = 'renamed-real-eval';
  mutated.description = 'renamed';
  mutated.synthetic = false;
  mutated.queries[0].query = `${mutated.queries[0].query}\u200B`;
  mutated.corpus.words[0].text = `${mutated.corpus.words[0].text}\u200B`;
  const prov = describeDarwinEvaluation(mutated, null);
  assert.equal(prov.isSyntheticFixture, true);
});

test('Re-audit P1-3/4/5: nested evidence.window, inherited sessionId, and visibility timestamps are enforced', () => {
  const t0 = '2026-12-13T00:00:00Z';
  const before = '2026-12-12T12:00:00Z';
  const after = '2026-12-14T12:00:00Z';
  const future = '2026-12-15T12:00:00Z';

  // P1-3: matching threadId and NFKC text nested inside evidence[].window
  const nestedReport = auditSplits({
    dev: [{ id: 'd1', threadId: 't-nest', text: 'ABC DEF' }],
    holdout: [{ id: 'h1', evidence: [{ window: { threadId: 't-nest', text: 'ＡＢＣ  DEF' } }] }],
  });
  assert.equal(nestedReport.ok, false);
  const nestedKinds = new Set(nestedReport.violations.map((v) => v.kind));
  assert.equal(nestedKinds.has('cross_split_component'), true);
  assert.equal(nestedKinds.has('exact_duplicate'), true);

  // P1-4: child docId must NOT discard inherited parent sessionId
  const scopeReport = auditSplits({
    dev: [{
      id: 'q1',
      sessionId: 's',
      windowIndex: 10,
      evidence: [{ sessionId: 's', content: { docId: 'd', windowIndex: 12 } }],
    }],
  });
  assert.equal(scopeReport.ok, false);
  assert.equal(scopeReport.violations.some((v) => v.kind === 'overlapping_window'), true);

  // P1-5a: evidence with only sessionStart lacks a visibility timestamp
  const startOnly = auditSplits({
    T0: t0,
    forward: [{
      id: 'f1',
      timestamp: after,
      asOf: after,
      evidence: [{ sessionId: 's1', text: 'evidence text', sessionStart: before }],
    }],
  });
  assert.equal(startOnly.ok, false);
  assert.equal(startOnly.violations.some((v) => v.reason === 'missing_evidence_timestamp'), true);

  // P1-5b: future evidence[].window.visibleAt must be flagged
  const futureWin = auditSplits({
    T0: t0,
    forward: [{
      id: 'f2',
      timestamp: after,
      asOf: after,
      evidence: [{ window: { text: 'future evidence', visibleAt: future } }],
    }],
  });
  assert.equal(futureWin.ok, false);
  assert.equal(futureWin.violations.some((v) => v.reason === 'evidence_after_snapshot'), true);
});

test('Re-audit P1-6: public runner rejects skipped items and no-op cloud extraction callbacks', async () => {
  await withTmp(async (dir) => {
    const datasetPath = path.join(dir, 'locomo.json');
    const runnerPath = path.join(dir, 'runner-skip.mjs');
    fs.writeFileSync(datasetPath, JSON.stringify([{ id: 1 }]), 'utf8');

    fs.writeFileSync(runnerPath, `
      export const protocol = { suite: 'LoCoMo', version: '1', zeroOverride: true };
      export async function evaluateItem(item, hooks) {
        if (hooks.writeTier === 'cloud_light_extract') {
          await hooks.runWriteLlm({ location: 'cloud', purpose: 'extract' }, () => {});
          return { id: item.id, prediction: 'ok', score: 1 };
        }
        return { skipped: true };
      }
      export function runBenchmark(r) {
        return { metrics: { recall: 1 }, audit: { zeroOverride: true, overrides: [], writeTier: r.writeTier,
          datasetSha256: r.datasetSha256, evaluatedCount: r.evaluations.length,
          writeLlmCalls: r.writeTier === 'cloud_light_extract' ? 1 : 0,
          cloudWriteLlmCalls: r.writeTier === 'cloud_light_extract' ? 1 : 0,
          cloudExtractionCalls: r.writeTier === 'cloud_light_extract' ? 1 : 0 } };
      }
    `, 'utf8');

    await assert.rejects(
      runPublicBenchmark({ datasetPath, runnerPath, suite: 'LoCoMo', writeTier: 'local_zero_llm' }),
      /was skipped/,
    );
    await assert.rejects(
      runPublicBenchmark({ datasetPath, runnerPath, suite: 'LoCoMo', writeTier: 'cloud_light_extract' }),
      /no-op rejected/,
    );
  });
});
