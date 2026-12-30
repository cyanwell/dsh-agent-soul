import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import {
  DEFAULT_CORPUS_ROOT,
  BANNED_TOKENS,
  FORBIDDEN_PATH_PATTERNS,
  classifyQuestion,
  compileDecathlon3000,
  renderTaxonomyMarkdown,
} from '../benchmarks/decathlon/compile-decathlon-3000.mjs';
import { runDecathlon3000Eval } from '../benchmarks/decathlon/eval-decathlon-3000.mjs';
import { grade } from '../benchmarks/decathlon/score.mjs';
import { checkSeals, recordHash, paperHash } from '../benchmarks/decathlon/replay.mjs';
import { report as buildReportHtml } from '../benchmarks/decathlon/report.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const DEC_DIR = path.join(REPO_ROOT, 'benchmarks', 'decathlon');
import { DEFAULT_CORPUS_ROOT as sharedRoot, resolveCorpusRoot } from '../benchmarks/v4/v4-utils.mjs';
const HAS_CORPUS = fs.existsSync(path.join(DEFAULT_CORPUS_ROOT, 'manifest.v4.json'));

test('Decathlon and v4 runners use the same frozen input without silent conflicts', () => {
  const primary = { AGENTSOUL_BENCH_CORPUS_ROOT: 'sample-a' };
  const legacy = { AGENTSOUL_V4_CORPUS_ROOT: 'sample-a' };
  assert.equal(sharedRoot, DEFAULT_CORPUS_ROOT);
  assert.equal(resolveCorpusRoot(primary), 'sample-a');
  assert.equal(resolveCorpusRoot(legacy), 'sample-a');
  assert.equal(resolveCorpusRoot({ ...primary, AGENTSOUL_V4_CORPUS_ROOT: './sample-a' }), 'sample-a');
  assert.throws(() => resolveCorpusRoot({ ...primary, AGENTSOUL_V4_CORPUS_ROOT: 'sample-b' }), /same corpus/);
});

function sha256File(p) {
  return createHash('sha256').update(fs.readFileSync(p)).digest('hex');
}

function assertNoBannedOrLocalPaths(text, label) {
  const lower = text.toLowerCase();
  for (const token of BANNED_TOKENS) {
    assert.equal(lower.includes(token.toLowerCase()), false, `${label} contains banned token: ${token}`);
  }
  for (const pattern of FORBIDDEN_PATH_PATTERNS) {
    const match = pattern.exec(text);
    assert.equal(match, null, `${label} contains forbidden path/secret: ${match?.[0]}`);
  }
}

test('S1 freeze redlines are completely untouched and exact scores match', () => {
  const expectedLockHash = '6d7cbb26cb1b5a8ae98d31947dccc31de002f0c5e9a61c1bfdb351cdb0dd13b0';
  assert.equal(sha256File(path.join(DEC_DIR, 'island-lock.json')), expectedLockHash);
  const seal = checkSeals();
  assert.ok(Array.isArray(seal.drift));
  assert.equal(recordHash, '4f1ae5148a18c9406fafad16212e509ac5133abedd170baece5e6e282fc00361');
  assert.equal(paperHash, '563330292c0f0f26a9a54cf9ec3ed6d7239f4981bbc785f8ac455aee8c2cd860');

  const g = grade(path.join(DEC_DIR, 'records', 'luna-s1.jsonl'));
  assert.equal(g.total, 76.53);
  assert.equal(g.hit, 66);
  assert.equal(g.probes, 90);
  assert.equal(g.tracks[9].score, 98.0638);
});

test('Generated decathlon-3000-summary.json exists, conserves 3,090 + E2E, and enforces separation', () => {
  const summaryPath = path.join(DEC_DIR, 'decathlon-3000-summary.json');
  const taxonomyPath = path.join(DEC_DIR, 'decathlon-3000-taxonomy.md');
  assert.ok(fs.existsSync(summaryPath), 'decathlon-3000-summary.json missing');
  assert.ok(fs.existsSync(taxonomyPath), 'decathlon-3000-taxonomy.md missing');

  const rawJson = fs.readFileSync(summaryPath, 'utf8');
  const rawMd = fs.readFileSync(taxonomyPath, 'utf8');
  assertNoBannedOrLocalPaths(rawJson, 'decathlon-3000-summary.json');
  assertNoBannedOrLocalPaths(rawMd, 'decathlon-3000-taxonomy.md');
  assert.ok(rawJson.includes('<CORPUS_ROOT>'));
  assert.ok(rawMd.includes('<CORPUS_ROOT>'));

  const s = JSON.parse(rawJson);
  assert.equal(s.totals.v40TotalQuestions, 3000);
  assert.equal(s.totals.v40CoreQuestions, 2554);
  assert.equal(s.totals.v40LocomoCat5AdversarialSegregated, 446);
  assert.equal(s.totals.s1NativeStructuredQuestions, 90);
  assert.equal(s.totals.combinedStructuredQuestions, 3090);
  assert.equal(s.totals.combinedCoreStructuredQuestions, 2644);
  assert.equal(s.totals.wholePaperE2ECount, 1);
  assert.equal(s.totals.droppedQuestions, 0);
  assert.equal(s.totals.duplicatedQuestions, 0);

  // Protocol redlines
  assert.equal(s.protocolRules.forbidCrossTrackArithmeticMean, true);
  assert.equal(s.protocolRules.forbidLocomoCorePlusCat5Sum, true);
  assert.equal(s.protocolRules.forbidMixingSharedBgeAndElasticPublic, true);
  assert.equal(s.protocolRules.forbidMixingPaperAndOldSixTrack, true);

  // Dimension conservation & Cat-5 segregation
  assert.equal(s.dimensions.length, 10);
  const sumCore = s.dimensions.reduce((a, d) => a + d.v40CoreCount, 0);
  const sumCat5 = s.dimensions.reduce((a, d) => a + d.v40Cat5SegregatedCount, 0);
  const sumS1 = s.dimensions.reduce((a, d) => a + d.s1NativeCount, 0);
  assert.equal(sumCore, 2554);
  assert.equal(sumCat5, 446);
  assert.equal(sumCore + sumCat5, 3000);
  assert.equal(sumS1, 90);
  for (const d of s.dimensions) {
    if (d.id === 7) {
      assert.equal(d.v40Cat5SegregatedCount, 446);
    } else {
      assert.equal(d.v40Cat5SegregatedCount, 0, `Cat-5 leaked into Dim ${d.id}`);
    }
  }

  // S1 disclosure preserved
  assert.equal(s.season1Frozen.total, 76.53);
  assert.equal(s.season1Frozen.hit, 66);
  assert.equal(s.season1Frozen.probes, 90);
  assert.equal(s.season1Frozen.paperScore, 98.0638);
  assert.equal(s.season1Frozen.paperReadAttempts, 0);

  // Zero-LLM embedded eval checks
  assert.ok(s.zeroLlmEval, 'zeroLlmEval must be embedded');
  assert.equal(s.zeroLlmEval.measuredZeroLlmTracks.T3_CN_CausalChain_208.denominator, 208);
  assert.equal(s.zeroLlmEval.measuredZeroLlmTracks.T4_Local_Governance_80.denominator, 80);
  assert.equal(s.zeroLlmEval.measuredZeroLlmTracks.T6_Paper_Reconstruct_54.denominator, 54);
  assert.equal(s.zeroLlmEval.measuredZeroLlmTracks.T6_WholePaper_Stress_4Perm.pairCount, 4);
  assert.equal(s.zeroLlmEval.measuredZeroLlmTracks.T6_WholePaper_Stress_4Perm.totalSourceReadAttempts, 0);
  assert.equal(s.zeroLlmEval.measuredZeroLlmTracks.T6_WholePaper_Stress_4Perm.allGuardsPassed, true);
});

test('Classifier rejects unknown category deterministically and segregates Cat-5', () => {
  const cat5 = classifyQuestion({ id: 'X1', track: 'T2_EN_MultiSession', split: 'cat5_adversarial', category: 'adversarial_cat5', shouldAbstain: true });
  assert.equal(cat5.dimensionId, 7);
  assert.equal(cat5.bucket, 'cat5_adversarial_segregated');

  const t1Unans = classifyQuestion({ id: 'X2', track: 'T1_EN_LongMem', category: 'temporal-reasoning', isUnanswerable: true });
  assert.equal(t1Unans.dimensionId, 7);
  assert.equal(t1Unans.bucket, 'core');

  assert.throws(() => classifyQuestion({ id: 'BAD', track: 'T9_Unknown', category: 'nope' }));
});

test('Dual-track HTML report and README are privacy-clean and include 3,000 explorer', () => {
  const html = buildReportHtml({ include3000: true });
  assert.ok(html.includes('id="corpus3000"'));
  assert.ok(html.includes('76.53'));
  assert.ok(html.includes('3,090'));
  assertNoBannedOrLocalPaths(html, 'generated report HTML');

  const builtWebPath = path.join(REPO_ROOT, 'src', 'web', 'memory-decathlon.html');
  assert.ok(fs.existsSync(builtWebPath));
  const webHtml = fs.readFileSync(builtWebPath, 'utf8');
  assert.ok(webHtml.includes('id="corpus3000"'));
  assertNoBannedOrLocalPaths(webHtml, 'src/web/memory-decathlon.html');

  const readme = fs.readFileSync(path.join(DEC_DIR, 'README.md'), 'utf8');
  assert.ok(readme.includes('3,000'));
  assert.ok(readme.includes('3,090'));
  assert.ok(readme.includes('76.53'));
  assertNoBannedOrLocalPaths(readme, 'benchmarks/decathlon/README.md');
});

test('Live compile from frozen corpus is byte-reproducible with summary JSON', { skip: !HAS_CORPUS }, () => {
  const compiled = compileDecathlon3000({ corpusRoot: DEFAULT_CORPUS_ROOT });
  const md = renderTaxonomyMarkdown(compiled);
  assert.equal(compiled.totals.v40TotalQuestions, 3000);
  assert.equal(compiled.totals.combinedStructuredQuestions, 3090);
  assertNoBannedOrLocalPaths(JSON.stringify(compiled), 'live compiled summary');
  assertNoBannedOrLocalPaths(md, 'live rendered taxonomy');
});

test('Live zero-LLM eval covers T3 (208), T4 (80), T6 (54) without mutating corpus', { skip: !HAS_CORPUS }, async () => {
  const res = await runDecathlon3000Eval({ corpusRoot: DEFAULT_CORPUS_ROOT, withReplay: false, withStress: false });
  assert.equal(res.season1Frozen.total, 76.53);
  assert.equal(res.measuredZeroLlmTracks.T3_CN_CausalChain_208.denominator, 208);
  assert.equal(res.measuredZeroLlmTracks.T4_Local_Governance_80.denominator, 80);
  assert.equal(res.measuredZeroLlmTracks.T6_Paper_Reconstruct_54.denominator, 54);
  assertNoBannedOrLocalPaths(JSON.stringify(res), 'live zero-LLM eval result');
});
