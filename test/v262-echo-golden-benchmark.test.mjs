import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import {
  loadBenchmarkFixture,
  runBenchmark,
  formatBenchmarkReport,
} from '../tools/echo-golden-benchmark.mjs';
import {
  loadLocalPrivacyRules,
  scanAndSanitizeText,
} from '../.githooks/privacy-guard.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const FIXTURE_PATH = path.join(REPO_ROOT, 'test', 'fixtures', 'echo-golden-benchmark.json');
const RUNNER_PATH = path.join(REPO_ROOT, 'tools', 'echo-golden-benchmark.mjs');

const EXPECTED_CATEGORIES = [
  'exact_symbol',
  'stale_fact_override',
  'negation_constraint',
  'multihop_2hop',
  'negative_abstain',
];

const CORE_METRIC_KEYS = [
  'RecallAt5',
  'MRRAt10',
  'StaleFactSuppressionRate',
  'NegationTop1Acc',
  'AbstainPrecision',
  'P95LatencyMs',
];

function assertValidMetrics(metrics, label) {
  assert.ok(metrics && typeof metrics === 'object', `${label}: metrics must be an object`);
  for (const key of CORE_METRIC_KEYS) {
    assert.ok(
      Object.prototype.hasOwnProperty.call(metrics, key),
      `${label}: missing core metric ${key}`,
    );
    const val = metrics[key];
    assert.equal(typeof val, 'number', `${label}: metric ${key} must be number`);
    assert.ok(Number.isFinite(val), `${label}: metric ${key} must be finite`);
    if (key === 'P95LatencyMs') {
      assert.ok(val >= 0, `${label}: P95LatencyMs must be >= 0, got ${val}`);
    } else {
      assert.ok(val >= 0 && val <= 1, `${label}: ${key} must be within [0, 1], got ${val}`);
    }
  }
}

test('Benchmark fixture integrity: 80 queries (16 x 5 categories), unique IDs, all references valid', () => {
  assert.ok(fs.existsSync(FIXTURE_PATH), 'echo-golden-benchmark.json must exist');
  const { data: fx } = loadBenchmarkFixture(FIXTURE_PATH);

  assert.equal(fx.queries.length, 80, 'Total benchmark queries must equal 80');
  assert.deepEqual(fx.categories, EXPECTED_CATEGORIES);

  // Sessions uniqueness
  const sessionIds = new Set();
  for (const s of fx.corpus.sessions) {
    assert.ok(s.id && typeof s.id === 'string');
    assert.ok(!sessionIds.has(s.id), `Duplicate session id: ${s.id}`);
    sessionIds.add(s.id);
  }

  // Unified corpus document IDs (words + moLedger)
  const docIds = new Set();
  for (const w of fx.corpus.words) {
    assert.ok(w.id && typeof w.id === 'string');
    assert.ok(!docIds.has(w.id), `Duplicate corpus doc id: ${w.id}`);
    assert.ok(sessionIds.has(w.sessionId), `Word ${w.id} references unknown session ${w.sessionId}`);
    assert.ok(typeof w.text === 'string' && w.text.trim().length > 0, `Word ${w.id} has empty text`);
    docIds.add(w.id);
  }
  for (const m of fx.corpus.moLedger) {
    assert.ok(m.id && typeof m.id === 'string');
    assert.ok(!docIds.has(m.id), `Duplicate corpus doc id: ${m.id}`);
    assert.ok(typeof m.text === 'string' && m.text.trim().length > 0, `moLedger ${m.id} has empty text`);
    docIds.add(m.id);
  }

  // Supersedes links valid
  const supPairs = new Set();
  const supIds = new Set();
  for (const sup of fx.corpus.supersedes) {
    assert.ok(!supIds.has(sup.id), `Duplicate supersede id: ${sup.id}`);
    supIds.add(sup.id);
    assert.ok(docIds.has(sup.newerId), `Supersede ${sup.id} newerId missing: ${sup.newerId}`);
    assert.ok(docIds.has(sup.olderId), `Supersede ${sup.id} olderId missing: ${sup.olderId}`);
    assert.notEqual(sup.newerId, sup.olderId, `Supersede ${sup.id} cannot point to itself`);
    supPairs.add(`${sup.olderId}->${sup.newerId}`);
  }

  // Graph edges valid
  const edgePairs = new Set();
  const edgeIds = new Set();
  for (const edge of fx.corpus.graphEdges) {
    assert.ok(!edgeIds.has(edge.id), `Duplicate graph edge id: ${edge.id}`);
    edgeIds.add(edge.id);
    assert.ok(docIds.has(edge.srcId), `Edge ${edge.id} srcId missing: ${edge.srcId}`);
    assert.ok(docIds.has(edge.dstId), `Edge ${edge.id} dstId missing: ${edge.dstId}`);
    assert.notEqual(edge.srcId, edge.dstId, `Edge ${edge.id} cannot be self-loop`);
    edgePairs.add(`${edge.srcId}->${edge.dstId}`);
  }

  // Per-category counts and query-level contracts
  const queryIds = new Set();
  const counts = Object.fromEntries(EXPECTED_CATEGORIES.map((c) => [c, 0]));

  for (const q of fx.queries) {
    assert.ok(q.id && typeof q.id === 'string');
    assert.ok(!queryIds.has(q.id), `Duplicate query id: ${q.id}`);
    queryIds.add(q.id);
    assert.ok(Object.prototype.hasOwnProperty.call(counts, q.category), `Unknown category: ${q.category}`);
    counts[q.category] += 1;
    assert.ok(typeof q.query === 'string' && q.query.trim().length > 0, `Empty query text: ${q.id}`);
    assert.ok(Array.isArray(q.expectedIds), `${q.id}: expectedIds must be array`);
    assert.ok(Array.isArray(q.forbiddenStaleIds), `${q.id}: forbiddenStaleIds must be array`);

    for (const id of q.expectedIds) {
      assert.ok(docIds.has(id), `${q.id}: expectedId ${id} missing in corpus`);
    }
    for (const id of q.forbiddenStaleIds) {
      assert.ok(docIds.has(id), `${q.id}: forbiddenStaleId ${id} missing in corpus`);
    }

    if (q.category === 'negative_abstain') {
      assert.equal(q.shouldAbstain, true, `${q.id}: negative_abstain must set shouldAbstain=true`);
      assert.equal(q.expectedIds.length, 0, `${q.id}: negative_abstain must have empty expectedIds`);
    } else {
      assert.equal(q.shouldAbstain, false, `${q.id}: positive category must set shouldAbstain=false`);
      assert.ok(q.expectedIds.length >= 1, `${q.id}: positive category must have >= 1 expectedId`);
    }

    if (q.category === 'stale_fact_override') {
      assert.ok(q.forbiddenStaleIds.length >= 1, `${q.id}: stale_fact_override must specify forbiddenStaleIds`);
      const hasLinkedSup = q.forbiddenStaleIds.some((oldId) =>
        q.expectedIds.some((newId) => supPairs.has(`${oldId}->${newId}`)),
      );
      assert.ok(hasLinkedSup, `${q.id}: stale_fact_override must have matching supersede link`);
    }

    if (q.category === 'multihop_2hop') {
      assert.ok(Array.isArray(q.bridgeDocIds) && q.bridgeDocIds.length >= 1, `${q.id}: multihop_2hop needs bridgeDocIds`);
      for (const bid of q.bridgeDocIds) {
        assert.ok(docIds.has(bid), `${q.id}: bridgeDocId ${bid} missing in corpus`);
      }
      const hasEdge = q.bridgeDocIds.some((bid) =>
        q.expectedIds.some((aid) => edgePairs.has(`${bid}->${aid}`)),
      );
      assert.ok(hasEdge, `${q.id}: multihop_2hop must connect bridgeDocId -> expectedId via graphEdges`);
    }
  }

  for (const cat of EXPECTED_CATEGORIES) {
    assert.equal(counts[cat], 16, `Category ${cat} must have strictly 16 queries, got ${counts[cat]}`);
  }
});

test('Benchmark fixture zero-privacy verification via privacy-guard', () => {
  const localRules = loadLocalPrivacyRules();
  const content = fs.readFileSync(FIXTURE_PATH, 'utf8');
  const res = scanAndSanitizeText('test/fixtures/echo-golden-benchmark.json', content, localRules, {
    autoFix: false,
    skipUnknownQqCheck: false,
  });
  assert.equal(res.secretHits.length, 0, `Secret hits found: ${JSON.stringify(res.secretHits)}`);
  assert.equal(res.privacyHits.length, 0, `Privacy hits found: ${JSON.stringify(res.privacyHits)}`);
  assert.equal(res.unknownIdHits.length, 0, `Unknown ID hits found: ${JSON.stringify(res.unknownIdHits)}`);
  assert.equal(res.contractErrors.length, 0, `Contract errors found: ${JSON.stringify(res.contractErrors)}`);
});

test('Runner API executes legacy, hybrid, and compare cleanly with all 6 metrics and 5-category breakdown', async () => {
  const cmp = await runBenchmark({ mode: 'compare' });
  assert.equal(cmp.mode, 'compare');
  assert.equal(cmp.totalQueries, 80);

  assertValidMetrics(cmp.legacy.metrics, 'legacy');
  assertValidMetrics(cmp.hybrid.metrics, 'hybrid');

  for (const cat of EXPECTED_CATEGORIES) {
    assert.equal(cmp.legacy.byCategory[cat]?.count, 16, `legacy byCategory.${cat}.count must be 16`);
    assert.equal(cmp.hybrid.byCategory[cat]?.count, 16, `hybrid byCategory.${cat}.count must be 16`);
  }

  // Delta mathematical consistency
  for (const key of CORE_METRIC_KEYS) {
    const expectedDelta = Number((cmp.hybrid.metrics[key] - cmp.legacy.metrics[key]).toFixed(key === 'P95LatencyMs' ? 3 : 4));
    assert.ok(
      Math.abs(cmp.delta[key] - expectedDelta) <= 1e-3,
      `Delta mismatch on ${key}: got ${cmp.delta[key]}, expected ${expectedDelta}`,
    );
  }

  // Human-readable report renders all 6 metric names and all 5 categories
  const reportText = formatBenchmarkReport(cmp);
  for (const token of ['Recall@5', 'MRR@10', 'StaleFactSuppressionRate', 'NegationTop1Acc', 'AbstainPrecision', 'P95LatencyMs', ...EXPECTED_CATEGORIES]) {
    assert.ok(reportText.includes(token), `Formatted report missing ${token}`);
  }
});

test('CLI runner supports --mode=legacy --json and --mode=compare --json cleanly without uncaught errors', () => {
  const legacyRaw = execFileSync(process.execPath, [RUNNER_PATH, '--mode=legacy', '--json'], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    windowsHide: true,
  });
  const legacyJson = JSON.parse(legacyRaw);
  assert.equal(legacyJson.mode, 'legacy');
  assert.equal(legacyJson.totalQueries, 80);
  assertValidMetrics(legacyJson.metrics, 'cli-legacy');

  const compareRaw = execFileSync(process.execPath, [RUNNER_PATH, '--mode=compare', '--json'], {
    cwd: REPO_ROOT,
    encoding: 'utf8',
    windowsHide: true,
  });
  const compareJson = JSON.parse(compareRaw);
  assert.equal(compareJson.mode, 'compare');
  assert.equal(compareJson.totalQueries, 80);
  assertValidMetrics(compareJson.legacy.metrics, 'cli-compare-legacy');
  assertValidMetrics(compareJson.hybrid.metrics, 'cli-compare-hybrid');
});
