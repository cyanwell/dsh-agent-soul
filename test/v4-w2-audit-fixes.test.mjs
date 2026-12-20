import test from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { buildBenchmarkEnv, createDeterministicEmbedder } from '../tools/echo-golden-benchmark.mjs';
import { registerEchoVectorModel } from '../src/db/index.mjs';
import { supersedeLedgerEntry } from '../src/db/ledger-service.mjs';
import { buildIsotropyFrame, loadActiveIsotropyFrame, prepareIsotropyProjection,
  projectVector, saveIsotropyFrame, validIsotropyFrame } from '../src/db/echo-isotropy.mjs';
import { echoHybridSearch, evaluateCragGate, extractQueryDomainTerms } from '../src/db/echo-hybrid-search.mjs';
import { searchWindowVectors, searchWindowVectorsAsync } from '../src/db/echo-window-search.mjs';
import { clearVectorCacheAll } from '../src/db/echo-vector-cache.mjs';
import { createReflexArcEngine } from '../src/db/echo-reflex.mjs';
import { createEchoMemoryKernel } from '../src/memory/echo-kernel.mjs';

const source = 'echo-golden-bench-src';
const t0 = '2026-10-01T00:00:00Z';
const dim = 64;
const sha = x => createHash('sha256').update(x).digest('hex');
const dot = (a, b) => a.reduce((sum, x, i) => sum + x * b[i], 0);
const ledger = (id, text, type = 'fact') => ({ id, text, type, t: t0 });
const doc = (i, text) => ({ id: 'test-' + i, sessionId: 'audit', seq: i + 1, t: t0, text });

async function seed(t, corpus) {
  const env = await buildBenchmarkEnv({ corpus }, createDeterministicEmbedder());
  t.after(() => { clearVectorCacheAll(); env.cleanup(); });
  return env;
}

async function windowFixture(t, addRaw = false) {
  let state = 271;
  const rng = () => (state = (Math.imul(state, 1664525) + 1013904223) >>> 0) / 4294967296;
  const vectors = Array.from({ length: 48 }, () => {
    const v = Float32Array.from({ length: dim }, () => rng() - 0.5);
    v[0] = 2;
    const norm = Math.sqrt(dot(v, v));
    return v.map(x => x / norm);
  });
  const rawWord = doc(48, '[ECHO L1] 常驻提示，应被过滤。');
  const records = vectors.map((_, i) => doc(i, '离线背景样本 ' + i));
  const { db } = await seed(t, { words: addRaw ? [...records, rawWord] : records });
  const { modelKey } = registerEchoVectorModel(db, {
    ...createDeterministicEmbedder(dim).modelSpec, preprocessSpec: '{"granularity":"sentence-window"}',
  }, { preferMetaOnly: true });
  const options = { modelKey, echoSourceId: source, preferMetaOnly: true, limit: 5 };
  const insert = db.prepare(`INSERT INTO echo_word_windows
    (echo_source_id, word_ord, window_ord, model_key, char_start, char_end, window_text_sha256,
     source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at)
    SELECT echo_source_id, word_ord, 0, ?, 0, len, content_hash, content_hash, ?, ?, ?, ?
    FROM echo_words WHERE echo_source_id=? AND word_ord=?`);
  for (const [i, v] of vectors.entries()) insert.run(modelKey, dim, v, sha(v), t0, source, i);
  const sibling = 'raw-source';
  const altered = vectors[0].map((v, i) => i === dim - 1 ? v + 0.05 : v);
  const scale = Math.sqrt(dot(altered, altered));
  const mixedQuery = altered.map(v => v / scale);
  if (addRaw) {
    db.prepare(`INSERT INTO echo_index_sources
      (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
       summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
      SELECT ?, source_path || '/raw',source_version,namespace,generation,state,1,'{}',1,0,1,source_sha256,
        source_bytes,built_at,imported_at,importer FROM echo_index_sources WHERE echo_source_id=?`).run(sibling, source);
    db.prepare(`INSERT INTO echo_words
      (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)
      SELECT ?,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class
      FROM echo_words WHERE echo_source_id=? AND word_ord=48`).run(sibling, source);
    insert.run(modelKey, dim, mixedQuery, sha(mixedQuery), t0, sibling, 48);
  }
  const frame = buildIsotropyFrame(vectors, { source, modelKey });
  return { db, frame, options, vectors, modelKey, sibling, mixedQuery };
}

test('P0 validates basis, canonical hash, same-ID cache and SIMD after mutation', async t => {
  const { db, frame, options, vectors, modelKey } = await windowFixture(t);
  const query = vectors[0];
  const scratch = new Float32Array(dim);
  assert.equal(projectVector(query, frame, scratch), scratch);
  const first = prepareIsotropyProjection(frame);
  assert.match(first.frameContentHash, /^[a-f0-9]{64}$/);
  assert.equal(prepareIsotropyProjection(structuredClone(frame)).frameContentHash, first.frameContentHash);
  for (const corrupt of [
    f => f.eigvecs[0].fill(0),
    f => { f.eigvecs[0] = new Float32Array(0); },
    f => { f.eigvecs[0][1] = NaN; },
    f => { f.eigvecs[1].set(f.eigvecs[0]); },
    f => { f.eigvecs[0] = f.eigvecs[0].map(x => x * 1.02); },
    f => { f.eigvals[0] = -0.2; },
    f => { f.eigvals[0] = Infinity; },
    f => { f.alpha[1] = -0.995; },
    f => { f.mu[1] = Infinity; },
    f => { f.whitenEps = Infinity; },
    f => { f.noiseStd = 0; },
  ]) {
    const bad = structuredClone(frame);
    projectVector(query, bad, scratch);
    const previous = scratch.slice();
    corrupt(bad);
    assert.equal(validIsotropyFrame(bad), false);
    assert.throws(() => projectVector(query, bad, scratch), RangeError);
    assert.deepEqual(scratch, previous);
    assert.equal(searchWindowVectors(db, query, { ...options, isotropyFrame: bad }).geometry.mode, 'raw');
  }

  // A permitted near-orthogonal frame must still project each axis from the
  // original centered input. A rank-one update must not affect the next dot.
  const close = structuredClone(frame);
  const u = close.eigvecs[0], v = close.eigvecs[1];
  v.set(v.map((x, i) => (x + 0.009 * u[i]) / Math.hypot(1, 0.009)));
  assert.equal(validIsotropyFrame(close), true);
  const input = Float32Array.from(query, (x, i) => x - close.mu[i]);
  const coeff = close.eigvecs.map((axis, i) => dot(axis, input) * close.alpha[i]);
  const expected = Array.from(input, (x, i) => close.eigvecs.reduce((sum, axis, j) => sum + coeff[j] * axis[i], x));
  const norm = Math.hypot(...expected);
  assert.ok(projectVector(query, close).every((x, i) => Math.abs(x - expected[i] / norm) < 1e-6));

  const vectorsOnDisk = () => db.prepare('SELECT vector_blob FROM echo_word_windows ORDER BY word_ord').all();
  const original = vectorsOnDisk();
  const search = () => searchWindowVectors(db, query, { ...options, isotropyFrame: frame });
  const before = search();
  const changed = structuredClone(frame);
  const shift = f => { f.mu[0] -= 0.3; f.mu[1] += 0.2; };
  shift(changed);
  saveIsotropyFrame(db, frame);
  shift(frame); // keep object identity, old frame ID, and old advertised content hash
  assert.equal(frame.frameId, first.frameId);
  assert.notEqual(prepareIsotropyProjection(frame).frameContentHash, first.frameContentHash);
  const verify = res => {
    assert.equal(res.geometry.frameId, first.frameId);
    assert.equal(res.results[0].wordOrd, 0);
    for (const hit of res.results) {
      const expected = dot(projectVector(query, changed), projectVector(vectors[hit.wordOrd], changed));
      assert.ok(Math.abs(hit.score - expected) < 1e-5);
    }
  };
  const after = search();
  assert.notDeepEqual(after.results, before.results);
  verify(after);
  searchWindowVectors(db, query, options); // warm the persisted, original frame
  db.prepare('UPDATE echo_isotropy_frames SET mu_blob=? WHERE frame_id=?').run(changed.mu, frame.frameId);
  const loaded = loadActiveIsotropyFrame(db, source, modelKey, dim);
  assert.equal(loaded.frameContentHash, prepareIsotropyProjection(changed).frameContentHash);
  verify(await searchWindowVectorsAsync(db, query, options));
  db.prepare('UPDATE echo_isotropy_frames SET eigvecs_blob=zeroblob(length(eigvecs_blob)) WHERE frame_id=?').run(frame.frameId);
  assert.equal((await searchWindowVectorsAsync(db, query, options)).geometry.mode, 'raw');
  assert.deepEqual(vectorsOnDisk(), original);
});

test('P1-1 a raw source removed by hygiene cannot pick CRAG geometry', async t => {
  const { db, frame, options, sibling, mixedQuery: queryVector } = await windowFixture(t, true);
  const search = opts => echoHybridSearch(db, '配置', {
    ...options, queryVector, returnAbstainedCandidates: true, disableTernary: true, ...opts,
  });
  saveIsotropyFrame(db, { ...frame, noiseMean: 0.98, noiseStd: 0.1 });
  const raw = await search({ echoSourceId: sibling, includeInjected: true });
  assert.equal(raw.geometry?.mode, 'raw', JSON.stringify(raw.channels));
  const one = await search({});
  assert.equal(one.crag.locks.geometryZLock, true);
  const mixed = await search({ echoSourceId: undefined });
  assert.deepEqual(new Set(mixed.channels.vector.coveredSources), new Set([source, sibling]));
  assert.ok(mixed.meta.hygieneFiltered.injection > 0);
  assert.equal(mixed.rawCandidates[0].geometry.mode, 'softwhite');
  assert.deepEqual(mixed.crag.locks, one.crag.locks);
  assert.equal(mixed.verdict, 'abstain');
  const forcedRawStatus = evaluateCragGate({ query: '配置', candidates: mixed.rawCandidates,
    channels: { vector: { geometry: raw.geometry } }, geometry: raw.geometry });
  assert.equal(forcedRawStatus.locks.geometryZLock, true);
});

const oov = 'AtlasShard Magnetosphere Cryostat port 8731';
const card = { ptr: 'log:standards#seq=1', text: 'AtlasShard 常驻约定，端口 8731', score: 0.92 };
function gate(c = {}, query = oov, extra = {}) {
  return evaluateCragGate({ query, candidates: [{
    ...card, score: 0.016, vectorScore: 0.95, channels: ['vector'],
    overlap: { lexicalCoverage: 0.5, exactSymbolCoverage: 1 }, ...c,
  }], ...extra });
}

test('P1-2 and P1-6 OOV exemption requires applied non-Hopfield rerank, including high Hopfield probabilities', async t => {
  assert.equal(gate({ rerankProb: 0.95 }).locks.oovLock, true);
  assert.equal(gate({ reranked: false, rerankProb: 0.95 }, oov, { rerankerApplied: true }).locks.oovLock, true);
  assert.equal(gate({ reranked: true, rerankProb: 0.85 }).locks.oovLock, false);
  for (const hopfield of [{ channels: ['hopfield'] }, { isHopfieldOnly: true }]) {
    const result = gate({ ...hopfield, reranked: true, rerankProb: 0.95 });
    assert.equal(result.locks.oovLock, true);
    assert.equal(result.verdict, 'abstain');
  }
  const legacy = gate({ rerankScore: 0.09 }, '配置');
  assert.equal(legacy.locks.rerankLock, false);
  assert.equal(legacy.verdict, 'high');
  assert.equal(gate({ rerankScore: 0.09, reranked: true }, '配置').locks.rerankLock, true);
  const env = await seed(t, { words: [] });
  const opts = { vectorSearchFn: () => [card], forceRerank: true };
  const stopped = (_, candidates) => ({ reranked: false, items: candidates.map(c => ({ ...c, score: 0.95 })) });
  const declined = await echoHybridSearch(env.db, oov, { ...opts, rerankerFn: stopped });
  assert.equal(declined.reranker.applied, false);
  assert.equal(declined.crag.locks.oovLock, true);
  const declinedRows = await echoHybridSearch(env.db, oov, { ...opts,
    rerankerFn: (_, candidates) => candidates.map(c => ({ ...c, reranked: false, score: 0.95 })) });
  assert.equal(declinedRows.reranker.applied, false);
  assert.equal(declinedRows.crag.locks.oovLock, true);
  const engine = createReflexArcEngine({ db: env.db, reranker: { rerank: stopped } });
  t.after(() => engine.dispose());
  const l2 = await engine.evokeMemory(oov, { ...opts, mode: 'deep' });
  assert.equal(l2.l2.reranker.applied, false);
  assert.equal(l2.crag.locks.oovLock, true);
  const completed = await echoHybridSearch(env.db, oov, { ...opts, rerankerFn: () => [0.95] });
  assert.equal(completed.reranker.applied, true);
  assert.equal(completed.crag.locks.oovLock, false);
  assert.equal(completed.results[0].rerankProb, 0.95);
});

test('P1-3 ranges, decimals, and numeric pairs never enter OOV coverage', () => {
  for (const numbers of ['8731-8732 9030-9031', '3.14 2.71', '173/219 32:64 128–256', '１．２ １２３－４５６']) {
    const q = 'Magnetosphere Cryostat ' + numbers;
    assert.deepEqual(extractQueryDomainTerms(q).map(x => x.low), ['magnetosphere', 'cryostat']);
    const result = gate({ text: '常驻约定 ' + numbers }, q);
    assert.equal(result.signals.top3DomainMissing, 2);
    assert.equal(result.signals.top3DomainCoverage, 0);
    assert.equal(result.locks.oovLock, true);
  }
  assert.ok(extractQueryDomainTerms('v3.14 PUMP-2 cryostat').some(x => x.low === 'v3.14'));
});

test('P1-4 Kernel re-gates after active pointer dedup and self-echo filtering', async t => {
  const complete = oov + '，校准方案由质量组复核后确认。';
  const env = await seed(t, { words: [doc(0, complete)], moLedger: [ledger('card', card.text)] });
  const kernel = createEchoMemoryKernel({ db: env.db });
  t.after(() => kernel.close());
  // The first wording avoids self-echo. Only active pointer dedup removes the support.
  const reordered = 'Cryostat 8731 Magnetosphere AtlasShard port';
  const recall = await kernel.recall({ query: reordered });
  assert.equal(recall.verdict, 'high', JSON.stringify(recall.crag));
  assert.ok(recall.results.some(c => c.ptr === '墨:1'));
  const withoutActive = await kernel.recall({
    query: reordered, activePtrs: ['log:audit#seq=1'],
  });
  assert.equal(withoutActive.trace.dedupedByActivePtrs, 1);
  assert.equal(withoutActive.crag.locks.oovLock, true);
  assert.equal(withoutActive.verdict, 'abstain');
  assert.equal(withoutActive.trace.verdict, 'abstain');
  assert.deepEqual(withoutActive.results, []);
  const self = await kernel.recall({ query: oov });
  assert.equal(self.crag.locks.oovLock, true);
  assert.deepEqual(self.results, []);
  assert.ok(kernel.getObservabilitySnapshot().counters.selfEchoFiltered > 0);
});

test('P1-5 cached L0 cannot reinstate a superseded prior or overwrite the live warning', async t => {
  const old = ledger('old', 'LegacyMux 校准规程已停用。');
  const middle = ledger('middle', 'LegacyMux 中间校准规程。');
  const latest = ledger('latest', 'LegacyMux 当前校准规程。');
  const env = await seed(t, { words: [], moLedger: [old, middle, latest],
    supersedes: [{ id: 'one', olderId: 'old', newerId: 'middle', reason: '更新' }] });
  const query = 'LegacyMux 校准规程';
  const engine = createReflexArcEngine({ db: env.db });
  const kernel = createEchoMemoryKernel({ db: env.db });
  t.after(() => { engine.dispose(); kernel.close(); });
  assert.equal(engine.reflexL0(query).supersededWarning.items[0].newPtr, '墨:2');
  assert.equal((await kernel.recall({ query })).supersededWarning.items[0].newPtr, '墨:2');
  supersedeLedgerEntry(env.db, { oldMoId: 2, newMoId: 3, reason: '再更新' });
  assert.equal(engine.reflexL0(query).supersededWarning.items[0].newPtr, '墨:2'); // deliberately stale
  const capped = await engine.evokeMemory(query, { l0Limit: 1 });
  assert.ok(capped.supersededWarning.items.some(w => w.oldPtr === '墨:1' && w.newPtr === '墨:3'));
  for (const result of [await engine.evokeMemory(query), await kernel.recall({ query })]) {
    assert.equal(result.l0Bypassed, false);
    assert.equal(result.l0BoostApplied, true);
    assert.ok(result.supersededWarning.items.every(w => w.newPtr === '墨:3' && w.newText === latest.text));
    assert.ok(result.l0Hits.some(h => h.ptr === '墨:2' && h.superseded && h.supersededBy === 3));
    assert.ok(result.l0Hits.some(h => h.ptr === '墨:3' && !h.superseded));
    assert.ok((result.results ?? result.items).every(h => h.ptr !== '墨:2' || (h.superseded && !h.l0Boost)));
  }
  supersedeLedgerEntry(env.db, { oldMoId: 3, newMoId: null, reason: '彻底停用' });
  const retired = await engine.evokeMemory(query);
  assert.ok(retired.supersededWarning.items.every(w => w.newPtr === null));
  assert.equal(retired.l0BoostApplied, false);
});

test('Round 3 P1-1 mixing raw and low-Z softwhite hits cannot manufacture vector support', () => {
  const check = (...candidates) => evaluateCragGate({ query: '配置', candidates });
  const raw = { score: 0.016, channels: ['fts', 'vector'], geometry: { mode: 'raw' },
    vectorScore: 0.65, overlap: { onlyGenericHits: true, lexicalCoverage: 0.5 } };
  const soft = { score: 0.014, channels: ['vector'], geometry: { mode: 'softwhite' },
    vectorScore: 0.91, rawScore: 0.99, zScore: 0.10 };
  assert.equal(check(raw).verdict, 'abstain');
  assert.equal(check(soft).locks.geometryZLock, true);
  assert.equal(check(soft).verdict, 'abstain');
  for (const hit of [soft, { ...soft, rawScore: undefined }]) {
    for (const result of [check(raw, hit), check(hit, raw)]) {
      assert.equal(result.verdict, 'abstain');
      assert.equal(result.locks.topZScore, 0.10);
    }
  }
  assert.equal(check(raw, { ...soft, zScore: 2.6 }).verdict, 'high');
});

test('Round 3 P1-2 FTS cannot turn a reranked Hopfield hit into a one-hop OOV exemption', () => {
  const query = '脉冲激光沉积薄膜外延生长速率与衬底退火温度如何控制与真空度';
  const hit = { text: '实验室讨论了普通风扇的控制方式', vectorScore: 0.56, hopfieldScore: 0.89,
    overlap: { lexicalCoverage: 0.18, exactSymbolCoverage: 0 }, reranked: true, rerankProb: 0.95 };
  for (const channels of [['hopfield'], ['fts', 'hopfield'], ['hopfield', 'fts', 'l0']]) {
    const result = gate({ ...hit, channels }, query);
    assert.equal(result.signals.top3DomainCoverage, 0.25);
    assert.equal(result.locks.oovLock, true);
    assert.equal(result.verdict, 'abstain');
  }
  for (const channels of [['vector'], ['fts', 'hopfield', 'vector']]) {
    assert.equal(gate({ ...hit, channels, rerankProb: 0.85 }, query).verdict, 'high');
  }
});

test('Round 3 P1-3 scientific notation cannot cover missing domain terms or count as strong symbols', () => {
  for (const numbers of ['1e3 2e4', '-12.5E+3 +2e-4', '1e3-2e4 12.5e-3-20.4E+5']) {
    const query = 'Magnetosphere Cryostat ' + numbers;
    assert.deepEqual(extractQueryDomainTerms(query).map(x => x.low), ['magnetosphere', 'cryostat']);
    const result = gate({ text: numbers }, query);
    assert.equal(result.signals.top3DomainCoverage, 0);
    assert.equal(result.signals.top3DomainMissing, 2);
    assert.equal(result.locks.oovLock, true);
    assert.equal(result.verdict, 'abstain');
    const symbols = numbers.split(' ');
    const numeric = gate({ text: numbers, reranked: true, rerankProb: 0.05 }, numbers, {
      intent: { hasExactSymbols: true, exactSymbols: symbols, strongSymbols: symbols },
    });
    assert.equal(numeric.locks.rerankLock, true);
  }
});

test('Round 3 P1-4 L1 and L2 must recheck coverage after limit removes the only domain evidence', async t => {
  const env = await seed(t, { words: [doc(0, oov + '，校准方案由质量组复核后确认。')],
    moLedger: [ledger('card', card.text)] });
  const kernel = createEchoMemoryKernel({ db: env.db });
  t.after(() => kernel.close());
  const query = 'Cryostat 8731 Magnetosphere AtlasShard port';
  for (const forceDeep of [false, true]) {
    const full = await kernel.recall({ query, forceDeep, limit: 2 });
    assert.equal(full.verdict, 'high');
    // With directional coverage the complete document now wins. Check
    // the unmodified one-item cut, then remove that evidence as a hot frame.
    assert.deepEqual(full.results.map(c => c.ptr), ['log:audit#seq=1', '墨:1']);
    assert.equal(full.crag.signals.top3DomainCoverage, 1);
    const direct = await kernel.recall({ query, forceDeep, limit: 1 });
    assert.equal(direct.results[0].ptr, 'log:audit#seq=1');
    assert.equal(direct.crag.signals.top3DomainCoverage, 1);
    const cut = await kernel.recall({ query, forceDeep, limit: 1, activePtrs:['log:audit#seq=1'] });
    assert.equal(cut.dedupedByActivePtrs, 1);
    assert.equal(cut.stage, forceDeep ? 'L2' : 'L1');
    assert.equal(cut.crag.signals.top3DomainCoverage, 0.3333);
    assert.equal(cut.crag.locks.oovLock, true);
    assert.equal(cut.verdict, 'abstain');
    assert.equal(cut.trace.verdict, 'abstain');
    assert.deepEqual(cut.trace.returnedPtrs, []);
    assert.deepEqual(cut.results, []);
  }
});

test('Round 3 P1-5 a supersede during async reranking takes effect in the same recall', async t => {
  const query = 'LegacyMux 校准规程';
  const latest = ledger('latest', 'LegacyMux 当前校准规程。');
  const validUntil = '2026-10-02T00:00:00Z';
  for (const deep of [false, true]) {
    const { db } = await seed(t, { words: [], moLedger: [
      ledger('old', 'LegacyMux 校准规程已停用。'), ledger('middle', 'LegacyMux 中间校准规程。'), latest,
    ], supersedes: [{ id: 'one', olderId: 'old', newerId: 'middle', reason: '更新' }] });
    const engine = createReflexArcEngine({ db });
    t.after(() => engine.dispose());
    const l0 = engine.reflexL0(query);
    assert.equal(l0.supersededWarning.items[0].newPtr, '墨:2');
    // Isolate the boost on the soon-to-be-retired row. The warning also
    // resolves to that row until the reranker advances the chain.
    const opts = { l0Hits: l0.hits.filter(h => h.ptr === '墨:2'), l0WarningItems: l0.supersededWarning.items };
    const before = await echoHybridSearch(db, query, opts);
    assert.ok(before.results.some(c => c.ptr === '墨:2' && !c.superseded && c.l0Boost > 0));
    assert.equal(before.l0BoostApplied, true);
    let activeDuringRerank = false;
    const rerankerFn = async (_, items) => {
      activeDuringRerank = items.some(c => c.ptr === '墨:2' && !c.superseded);
      await Promise.resolve();
      supersedeLedgerEntry(db, { oldMoId: 2, newMoId: 3, reason: '再更新', validUntil });
      return items.map(c => c.ptr === '墨:2' ? 0.99 : 0.80);
    };
    const kernel = createEchoMemoryKernel({ db, rerankerFn });
    t.after(() => kernel.close());
    const result = deep ? await kernel.recall({ query, forceDeep: true })
      : await echoHybridSearch(db, query, { ...opts, forceRerank: true, rerankerFn });
    assert.ok(activeDuringRerank);
    assert.equal(result.reranker.applied, true);
    const middle = result.results.find(c => c.ptr === '墨:2');
    assert.equal(middle?.superseded, true);
    assert.equal(middle.supersededBy, 3);
    assert.equal(middle.validUntil, validUntil);
    assert.ok(!middle.l0Boost);
    assert.equal(result.l0BoostApplied, false);
    assert.equal(result.results[0].ptr, '墨:3');
    assert.ok(middle.score < result.results[0].score);
    assert.ok(result.l0Hits.some(h => h.ptr === '墨:2' && h.supersededBy === 3 && h.superseded));
    assert.ok(result.l0Hits.some(h => h.ptr === '墨:3' && !h.superseded));
    assert.ok(result.supersededWarning.items.some(w => w.oldPtr === '墨:1'));
    assert.ok(result.supersededWarning.items.every(w => w.newPtr === '墨:3' && w.newText === latest.text));
    assert.match(result.supersededWarning.message, /墨:3/);
  }
});

test('Final audit P1-3 tail: dotted scientific notation 1.e+03 2.e+04 cannot bypass OOV', async t => {
  const { db } = await seed(t, {
    words: [doc(0, 'Calibration values 1.e+03 and 2.e+04 recorded.')],
    moLedger: [],
  });
  const res = await echoHybridSearch(db, 'Magnetosphere Cryostat 1.e+03 2.e+04', { preferMetaOnly: true });
  assert.equal(res.verdict, 'abstain');
  assert.equal(res.crag.locks.oovLock, true);
  assert.equal(res.crag.signals.domainTermCount, 2);
});

test('Final audit P1-5 tail: mid-rerank supersede also retires explicitly referenced original log', async t => {
  const query = 'LegacyMux 校准规程';
  const refPtr = 'log:audit#seq=1';
  const { db } = await seed(t, {
    words: [doc(0, 'LegacyMux 校准规程：旧原话记录。')],
    moLedger: [
      ledger('old', 'LegacyMux 校准规程旧版。'),
      { ...ledger('middle', 'LegacyMux 校准规程中间版。'), ref: refPtr },
      ledger('latest', 'LegacyMux 校准规程最新现行版。'),
    ],
    supersedes: [{ id: 'one', olderId: 'old', newerId: 'middle', reason: '更新' }],
  });
  const rerankerFn = async (_, items) => {
    await Promise.resolve();
    supersedeLedgerEntry(db, { oldMoId: 2, newMoId: 3, reason: '再更新', validUntil: '2026-10-02T00:00:00Z' });
    return items.map(c => (c.ptr === refPtr ? 0.99 : 0.80));
  };
  const res = await echoHybridSearch(db, query, { forceRerank: true, rerankerFn });
  const refItem = res.results.find(c => c.ptr === refPtr);
  assert.equal(refItem?.superseded, true, '被刚废止账本显式引用的原话须同步标为 superseded');
  assert.equal(refItem?.supersededBy, 3);
  assert.notEqual(res.results[0].ptr, refPtr, '已废止原话不得排在现行结论之前');
});
