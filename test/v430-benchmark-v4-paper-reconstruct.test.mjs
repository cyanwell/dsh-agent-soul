import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {
  DEFAULT_CORPUS_ROOT,
  parsePythonLiteral,
  scanPrivacyLeaks,
  sha256Text,
} from '../benchmarks/v4/v4-utils.mjs';
import {
  buildShuffledPaperPool,
  convertMathMlToLatex,
  parseArxivHtmlToBlocks,
  slicePaperBlocks,
} from '../benchmarks/v4/paper-slicer.mjs';
import {
  createPaperMemorySandbox,
  evaluatePaperReconstruction,
  runBm25PaperReconstruct,
  runDenseVectorPaperReconstruct,
  runEchoPaperReconstruct,
  runWithFsReadMonitor,
  verifySectionGrounded,
} from '../benchmarks/v4/paper-reconstruct-eval.mjs';
import { validateV4Corpus } from '../benchmarks/v4/validate-v4-corpus.mjs';

const SYNTH_PRIMARY_HTML = `<!DOCTYPE html>
<html><body><article class="ltx_document">
  <h1 class="ltx_title ltx_title_document">TestMemEval: Synthetic Verification Paper</h1>
  <div class="ltx_abstract">
    <p class="ltx_p">We introduce TestMemEval to evaluate memory retention over sequence <math><annotation encoding="application/x-tex">S</annotation></math> with horizon <math><annotation encoding="application/x-tex">t_q &gt; t_N</annotation></math> achieving 91.45% recall.</p>
  </div>
  <h2 class="ltx_title ltx_title_section">1 Introduction</h2>
  <p class="ltx_p">Long-term interactive memory requires zero-loss retrieval across sessions. In Section 2 we formulate the memory state <math><annotation encoding="application/x-tex">\\mathbf{S}\\equiv[(t_1,S_1),(t_2,S_2)]</annotation></math> and compare against full-context baselines in Table 1.</p>
  <h2 class="ltx_title ltx_title_section">2 Methodology</h2>
  <p class="ltx_p">We index key-value memory entries with timestamp decay and verify provenance via pointer lookup.</p>
  <table class="ltx_equation"><tr><td><math display="block"><annotation encoding="application/x-tex">\\mathcal{L}(\\theta) = \\sum_{i=1}^{N} \\alpha_i \\cdot \\ell(y_i, \\hat{y}_i)</annotation></math></td></tr></table>
  <h2 class="ltx_title ltx_title_section">3 Experiments</h2>
  <figure id="tab1" class="ltx_table">
    <figcaption class="ltx_caption">Table 1: Main evaluation accuracy across memory models.</figcaption>
    <table class="ltx_tabular">
      <tr><th>Model</th><th>Recall@5</th><th>F1</th></tr>
      <tr><td>BM25-Baseline</td><td>0.482</td><td>0.511</td></tr>
      <tr><td>ECHO-Hybrid</td><td>0.894</td><td>0.917</td></tr>
    </table>
  </figure>
  <h2 class="ltx_title ltx_title_section">4 Conclusion</h2>
  <p class="ltx_p">Verbatim pointer retrieval eliminates formula distortion and improves numeric fidelity to 99.80%.</p>
</article></body></html>`;

const SYNTH_DISTRACTOR_HTML = `<!DOCTYPE html>
<html><body><article class="ltx_document">
  <h1 class="ltx_title ltx_title_document">DistractorGraph: Unrelated Hippocampal Graph Memory</h1>
  <div class="ltx_abstract">
    <p class="ltx_p">DistractorGraph applies Personalized PageRank over OpenIE knowledge graph triples on MuSiQue achieving 62.33% accuracy.</p>
  </div>
  <h2 class="ltx_title ltx_title_section">1 Introduction</h2>
  <p class="ltx_p">Hippocampal indexing links parahippocampal phrase nodes with synonymy edges and damping factor <math><annotation encoding="application/x-tex">\\lambda = 0.85</annotation></math>.</p>
</article></body></html>`;

test('convertMathMlToLatex preserves single-symbol & block LaTeX without cross-matching prose', () => {
  const html = 'Sequence <math><annotation encoding="application/x-tex">S</annotation></math> is a multi-turn chat ending at <math><annotation encoding="application/x-tex">t_q &gt; t_N</annotation></math>.';
  const out = convertMathMlToLatex(html);
  assert.equal(out, 'Sequence $S$ is a multi-turn chat ending at $t_q > t_N$.');
});

test('paper-slicer produces deterministic non-overlapping chunks with intact tables, formulas, and shuffled pool', () => {
  const pBlocks = parseArxivHtmlToBlocks(SYNTH_PRIMARY_HTML, { paperId: '2499.00001v1' });
  const dBlocks = parseArxivHtmlToBlocks(SYNTH_DISTRACTOR_HTML, { paperId: '2499.00002v1' });
  const pChunks = slicePaperBlocks(pBlocks, { paperRole: 'primary', targetMinTokens: 40, targetMaxTokens: 120 });
  const dChunks = slicePaperBlocks(dBlocks, { paperRole: 'distractor', targetMinTokens: 40, targetMaxTokens: 120 });

  assert.ok(pChunks.length >= 4, `Expected >=4 primary chunks, got ${pChunks.length}`);
  assert.ok(dChunks.length >= 2, `Expected >=2 distractor chunks, got ${dChunks.length}`);

  // Verify table integrity and formula extraction
  const tableChunk = pChunks.find((c) => c.blockKinds.includes('table'));
  assert.ok(tableChunk, 'Must preserve complete table chunk');
  assert.ok(tableChunk.text.includes('| ECHO-Hybrid | 0.894 | 0.917 |'));
  assert.ok(tableChunk.numbers.includes('0.894'));
  assert.ok(tableChunk.numbers.includes('0.917'));

  const allFormulas = pChunks.flatMap((c) => c.formulas);
  assert.ok(allFormulas.some((f) => f.includes('\\mathcal{L}')), 'Must extract block LaTeX equation');
  assert.ok(allFormulas.some((f) => f.includes('t_q > t_N')), 'Must decode XML entities inside LaTeX');

  // Verify deterministic sha256 and seed=42 shuffle
  for (const c of pChunks) {
    assert.equal(c.sha256, sha256Text(c.text));
  }
  const pool1 = buildShuffledPaperPool(pChunks, dChunks, { seed: 42, distractorShare: 0.3 });
  const pool2 = buildShuffledPaperPool(pChunks, dChunks, { seed: 42, distractorShare: 0.3 });
  assert.deepEqual(
    pool1.shuffled.map((c) => c.chunkId),
    pool2.shuffled.map((c) => c.chunkId),
    'seed=42 shuffle must be 100% deterministic',
  );
  assert.ok(pool1.stats.distractorCount >= 1);
});

test('5-dim paper reconstruction evaluator scores perfect=1.0, penalizes reversed order, contamination, and dropped numbers/formulas', () => {
  const pBlocks = parseArxivHtmlToBlocks(SYNTH_PRIMARY_HTML, { paperId: '2499.00001v1' });
  const dBlocks = parseArxivHtmlToBlocks(SYNTH_DISTRACTOR_HTML, { paperId: '2499.00002v1' });
  const pChunks = slicePaperBlocks(pBlocks, { paperRole: 'primary', targetMinTokens: 40, targetMaxTokens: 120 });
  const dChunks = slicePaperBlocks(dBlocks, { paperRole: 'distractor', targetMinTokens: 40, targetMaxTokens: 120 });
  const pool = buildShuffledPaperPool(pChunks, dChunks, { seed: 42, distractorShare: 0.3 });

  const sandboxBase = path.join(DEFAULT_CORPUS_ROOT, '.sandbox', 'unit-tests');
  const sandbox = createPaperMemorySandbox(pool.shuffled, { sandboxBaseDir: sandboxBase });

  try {
    // Anti-cheat check 1 (P1-12): armSandbox exposes ZERO ground truth, ZERO store/db, ZERO paths
    assert.equal(sandbox.armSandbox.ptrToGroundTruth, undefined);
    assert.equal(sandbox.armSandbox.store, undefined);
    assert.equal(sandbox.armSandbox.db, undefined);
    assert.equal(sandbox.armSandbox.runDir, undefined);
    assert.deepEqual(Object.keys(sandbox.armSandbox).sort(), ['createArmHandle', 'listOpaqueCount']);

    // Anti-cheat check 2: sandbox integrity (non-C:, opaque source_path, no chunkId/chunkOrd in words)
    const integrity = sandbox.evaluator.inspectIntegrity();
    assert.equal(integrity.isOnCDrive, false, 'Sandbox must not reside on C:');
    assert.equal(integrity.sourcePath, '/opaque/memory/paper-chunks');
    assert.equal(integrity.hasChunkIdLeak, false, 'Stored memory text must not leak chunkId order');
    assert.equal(integrity.hasChunkOrdLeak, false, 'Stored memory text must not leak chunkOrd');

    // Anti-cheat check 3: baseline arm handle rejects unauthorized echoOpen() and path-like ptr injection
    const bm25Handle = sandbox.armSandbox.createArmHandle({ allowEchoOpen: false });
    assert.throws(() => bm25Handle.echoOpen('log:paper-memory-pool#seq=1'), /echoOpen is disabled/);

    const echoHandle = sandbox.armSandbox.createArmHandle({ allowEchoOpen: true });
    assert.throws(() => echoHandle.echoOpen('raw/papers/2410.10813v2.html'), /Anti-cheat violation/);
    assert.equal(echoHandle.getTelemetry().sourceFileReadsAttempted, 1, 'Path-like echoOpen must be counted as sourceFileReadsAttempted');

    let blockedAttempts = 0;
    assert.throws(() => {
      runWithFsReadMonitor(() => fs.readFileSync('raw/papers/2410.10813v2.html', 'utf8'), {
        onAttempt: () => { blockedAttempts += 1; },
      });
    }, /Anti-cheat violation/);
    assert.equal(blockedAttempts, 1, 'Direct fs.readFileSync of paper source must be intercepted');

    // Map chunkId -> ptr via evaluator-only interface for controlled synthetic scoring tests
    const chunkIdToPtr = new Map();
    const distractorPtrs = [];
    for (const [ptr, gt] of sandbox.evaluator.listGroundTruthEntries()) {
      chunkIdToPtr.set(gt.chunkId, ptr);
      if (gt.paperRole === 'distractor') distractorPtrs.push({ ptr, gt });
    }

    // Case A: Perfect reconstruction -> all 5 metrics === 1.0, C_micro/C_macro/fullChunkRecall/F_joint === 1.0, contaminationRate === 0
    const perfectSections = pChunks.map((c) => {
      const ptr = chunkIdToPtr.get(c.chunkId);
      return { ptr, text: sandbox.evaluator.resolveGroundTruth(ptr).storedText };
    });
    const perfectEval = sandbox.evaluator.evaluate(
      { sections: perfectSections, telemetry: { retrievalSteps: 5, injectedTokens: 500 } },
      pChunks,
    );
    assert.equal(perfectEval.metrics.chunkCoverage, 1);
    assert.equal(perfectEval.metrics.C_micro, 1);
    assert.equal(perfectEval.metrics.C_macro, 1);
    assert.equal(perfectEval.metrics.fullChunkRecall, 1);
    assert.equal(perfectEval.metrics.orderKendallTau, 1);
    assert.equal(perfectEval.metrics.orderKendallTauRaw, 1);
    assert.equal(perfectEval.metrics.charRougeL, 1);
    assert.equal(perfectEval.metrics.formulaAndNumberFidelity, 1);
    assert.equal(perfectEval.metrics.F_joint, 1);
    assert.equal(perfectEval.metrics.ptrProvenancePrecision, 1);
    assert.equal(perfectEval.metrics.contaminationRate, 0);
    assert.equal(perfectEval.compositeFiveDim, 1);
    assert.equal(perfectEval.efficiencyTriple.S, 5);
    assert.equal(perfectEval.efficiencyTriple.T_in, 500);
    assert.ok(perfectEval.efficiencyTriple.E_tok > 0);

    // Case P0-16 Counterexample: First 120 chars correct + fabricated trailing text MUST fail grounding, coverage=0, provenance=0!
    const firstPtr = perfectSections[0].ptr;
    const firstGt = sandbox.evaluator.resolveGroundTruth(firstPtr);
    const fabricatedAfter120 = `[Paper: TestMemEval (2499.00001v1)]\n${firstGt.text.slice(0, 120)} FABRICATED_HALLUCINATED_TAIL_NOT_IN_PAPER_9999`;
    const gCheck = verifySectionGrounded(fabricatedAfter120, firstGt.text);
    assert.equal(gCheck.isVerbatimGrounded, false, 'Prefix-120 + fabricated tail MUST fail full-text grounding');
    const fabEval = sandbox.evaluator.evaluate(
      { sections: [{ ptr: firstPtr, text: fabricatedAfter120 }] },
      pChunks,
    );
    assert.equal(fabEval.metrics.chunkCoverage, 0, 'Ungrounded fabricated section MUST get chunkCoverage === 0');
    assert.equal(fabEval.metrics.C_micro, 0);
    assert.equal(fabEval.metrics.C_macro, 0);
    assert.equal(fabEval.metrics.fullChunkRecall, 0);
    assert.equal(fabEval.metrics.ptrProvenancePrecision, 0, 'Ungrounded fabricated section MUST get ptrProvenancePrecision === 0');
    assert.equal(fabEval.counts.ungroundedSections, 1);

    // Case P1-15 Counterexample: <2 chunks -> orderKendallTau === null; absent formulas/numbers -> null (never 1.0)
    const plainOnlyChunk = {
      chunkId: 'plain#c000',
      paperId: '2499.00099v1',
      paperRole: 'primary',
      chunkOrd: 0,
      text: 'This synthetic paragraph contains purely qualitative prose with zero equations and zero decimal numbers.',
      formulas: [],
      numbers: [],
    };
    const plainPtrMap = new Map([['log:plain#seq=1', plainOnlyChunk]]);
    const plainEval = evaluatePaperReconstruction(
      { sections: [{ ptr: 'log:plain#seq=1', text: plainOnlyChunk.text }] },
      [plainOnlyChunk],
      plainPtrMap,
    );
    assert.equal(plainEval.metrics.orderKendallTau, null, '<2 chunks must report orderKendallTau === null');
    assert.equal(plainEval.metrics.orderKendallTauRaw, null);
    assert.equal(plainEval.metrics.formulaFidelity, null, 'Absent formulas must report null, not 1.0');
    assert.equal(plainEval.metrics.numberFidelity, null, 'Absent numbers must report null, not 1.0');
    assert.equal(plainEval.metrics.formulaAndNumberFidelity, null, 'Both absent must report null, not 1.0');

    // Case B: Reversed order -> orderKendallTau drops to 0 (raw tau = -1), charRougeL drops, chunkCoverage stays 1.0
    const reversedEval = sandbox.evaluator.evaluate(
      { sections: [...perfectSections].reverse() },
      pChunks,
    );
    assert.equal(reversedEval.metrics.chunkCoverage, 1);
    assert.equal(reversedEval.metrics.orderKendallTau, 0);
    assert.equal(reversedEval.metrics.orderKendallTauRaw, -1);
    assert.ok(reversedEval.metrics.charRougeL < 0.7, `Reversed charRougeL should drop, got ${reversedEval.metrics.charRougeL}`);

    // Case C: Cross-paper contamination -> contaminationRate > 0 and ptrProvenancePrecision < 1
    const contaminatedSections = [
      ...perfectSections,
      { ptr: distractorPtrs[0].ptr, text: distractorPtrs[0].gt.storedText },
    ];
    const contamEval = sandbox.evaluator.evaluate({ sections: contaminatedSections }, pChunks);
    assert.ok(contamEval.metrics.contaminationRate > 0, 'Contamination must be detected');
    assert.ok(contamEval.metrics.ptrProvenancePrecision < 1, 'Provenance precision must penalize distractor mix-in');
    assert.ok(contamEval.metrics.charRougeL < 1, 'ROUGE-L must penalize extra distractor text');

    // Case D: Dropped formulas & corrupted numbers -> formulaAndNumberFidelity accurately drops
    const damagedSections = perfectSections.map((s) => ({
      ptr: s.ptr,
      text: s.text
        .replace(/\$\$[\s\S]*?\$\$/g, '[LOST_EQ]')
        .replace(/\$[^$\n]+\$/g, '[LOST_SYM]')
        .replace(/0\.894/g, '0.111')
        .replace(/91\.45%/g, '10.00%'),
    }));
    const damagedEval = sandbox.evaluator.evaluate({ sections: damagedSections }, pChunks);
    assert.ok(damagedEval.metrics.formulaFidelity < 0.5, `Formula fidelity must drop sharply, got ${damagedEval.metrics.formulaFidelity}`);
    assert.ok(damagedEval.metrics.numberFidelity < 1, `Number fidelity must drop when numbers corrupted, got ${damagedEval.metrics.numberFidelity}`);
    assert.ok(damagedEval.metrics.formulaAndNumberFidelity < 0.6);

    // Case E: Live 3-arm execution on strictly isolated armSandbox (ECHO beats BM25 & Dense on contamination/fidelity)
    const bm25Pred = runBm25PaperReconstruct(sandbox.armSandbox, { paperId: '2499.00001v1', paperTitle: 'TestMemEval' });
    const densePred = runDenseVectorPaperReconstruct(sandbox.armSandbox, { paperId: '2499.00001v1', paperTitle: 'TestMemEval' });
    const echoPred = runEchoPaperReconstruct(sandbox.armSandbox, { paperId: '2499.00001v1', paperTitle: 'TestMemEval' });
    const bm25Score = sandbox.evaluator.evaluate(bm25Pred, pChunks);
    const denseScore = sandbox.evaluator.evaluate(densePred, pChunks);
    const echoScore = sandbox.evaluator.evaluate(echoPred, pChunks);
    assert.equal(echoScore.metrics.contaminationRate, 0, 'ECHO must achieve 0% cross-paper contamination');
    assert.ok(echoScore.compositeFiveDim >= bm25Score.compositeFiveDim, 'ECHO must meet or beat BM25');
    assert.ok(echoScore.compositeFiveDim >= denseScore.compositeFiveDim, 'ECHO must meet or beat Dense');
  } finally {
    sandbox.close({ cleanup: true });
  }
});

test('parsePythonLiteral safely parses BEAM-style Python dicts and scanPrivacyLeaks catches local paths/keys', () => {
  const py = "{'abstention': [{'question': \"What's my role?\", 'flag': True, 'noneVal': None, 'ids': [1, 2, 3]}]}";
  const parsed = parsePythonLiteral(py);
  assert.equal(parsed.abstention[0].question, "What's my role?");
  assert.equal(parsed.abstention[0].flag, true);
  assert.equal(parsed.abstention[0].noneVal, null);
  assert.deepEqual(parsed.abstention[0].ids, [1, 2, 3]);

  const fakeWinPath = 'path=' + ['C:', 'Users', 'alice', 'secret.txt'].join('\\');
  const fakeWinFwdPath = 'path=' + ['D:', 'AI', 'bench', 'secret.json'].join('/');
  const fakeHfTok = 'key=' + 'hf_' + 'a'.repeat(28);
  const hitsBack = scanPrivacyLeaks(fakeWinPath);
  const hitsFwd = scanPrivacyLeaks(fakeWinFwdPath);
  const hitsTok = scanPrivacyLeaks(fakeHfTok);
  assert.ok(hitsBack.length > 0, 'Must catch backslash local path');
  assert.ok(hitsFwd.length > 0, 'Must catch forward-slash local path');
  assert.ok(hitsTok.length > 0, 'Must catch HF token');
  // P2-03: Never echo sensitive samples in leak hits
  assert.equal(JSON.stringify(hitsBack).includes('alice'), false);
  assert.equal(JSON.stringify(hitsFwd).includes('secret.json'), false);
  assert.equal(JSON.stringify(hitsTok).includes('aaaaaaaa'), false);
  assert.equal(scanPrivacyLeaks('logical ref: local://hive-memory-bench/chain/keys/keys.json').length, 0);
});

test('a missing manifest cannot pass corpus validation', () => {
  const res = validateV4Corpus({ corpusRoot: path.join(import.meta.dirname, 'fixtures', 'no-such-corpus') });
  assert.equal(res.ok,false);
  assert.match(res.errors[0], /^Missing manifest:/);
});

test('validate-v4-corpus verifies frozen 3,000-question corpus and rejects SHA-256 tampering', t => {
  const manifestPath = path.join(DEFAULT_CORPUS_ROOT, 'manifest.v4.json');
  if (process.env.AGENT_SOUL_PUBLIC_CHECKOUT === '1' && !fs.existsSync(manifestPath)) return t.skip('The frozen 3,000-question corpus is external to the public checkout');
  assert.ok(fs.existsSync(manifestPath), `Compiled frozen corpus must exist at ${manifestPath}`);

  const res = validateV4Corpus({ corpusRoot: DEFAULT_CORPUS_ROOT });
  assert.equal(res.ok, true, `Validation failed: ${JSON.stringify(res.errors)}`);
  assert.equal(res.totalQuestions, 3000);
  assert.equal(res.uniqueIds, 3000);
  assert.equal(res.tracks.length, 6);
  assert.equal(res.errors.length, 0);

  // Tamper test on an isolated tiny copy under <CORPUS_ROOT>/.sandbox
  const tamperDir = path.join(DEFAULT_CORPUS_ROOT, '.sandbox', `tamper-test-${process.pid}`);
  fs.mkdirSync(path.join(tamperDir, 'tracks'), { recursive: true });
  try {
    const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
    fs.writeFileSync(path.join(tamperDir, 'manifest.v4.json'), JSON.stringify(manifest), 'utf8');
    // Write a tampered file for T4
    fs.writeFileSync(path.join(tamperDir, 'tracks', 't4_local_governance.jsonl'), '{"tampered":true}\n', 'utf8');
    const badRes = validateV4Corpus({ corpusRoot: tamperDir });
    assert.equal(badRes.ok, false, 'Validator MUST fail on missing/tampered files');
    assert.ok(badRes.errors.length > 0);
  } finally {
    fs.rmSync(tamperDir, { recursive: true, force: true });
  }
});
