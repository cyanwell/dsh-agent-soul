import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import { clearVectorCacheAll, loadWindowMatrix, windowAppendInfo } from '../src/db/echo-vector-cache.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { searchWindowVectors } from '../src/db/echo-window-search.mjs';

const sha = (value) => createHash('sha256').update(value).digest('hex');
const stamp = '2026-12-12T00:00:00.000Z';
const source = 'wave-fixture';
const other = 'other-fixture';

function unit(dim, axis = 0) {
  const v = new Float32Array(dim);
  v[axis] = 1;
  return v;
}

function addWindow(db, sid, model, dim, ord, axis) {
  const text = 'fixture memory ' + ord;
  db.prepare(`INSERT OR IGNORE INTO echo_words
    (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
    VALUES (?, ?, ?, ?, ?, 'fixture', ?, 1, 'fixture.jsonl', 'user', 'message', ?, 0, ?, ?, 'dialogue')
  `).run(sid, ord, ord + 1, stamp, sid, ord + 1, text.length, text, sha(text));
  const blob = Buffer.from(unit(dim, axis).buffer);
  db.prepare(`INSERT OR REPLACE INTO echo_word_windows
    (echo_source_id, word_ord, window_ord, model_key, char_start, char_end, window_text_sha256,
     source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at)
    VALUES (?, ?, 0, ?, 0, ?, ?, ?, ?, ?, ?, ?)
  `).run(sid, ord, model, text.length, sha(text), sha(text), dim, blob, sha(blob), stamp);
}

test('窗口快照按源及模型校验指纹，增量只读新 BLOB，门牌与严格旧路径一致', async (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-vectors-'));
  const store = openMetaStore({ path: path.join(dir, 'meta.sqlite') });
  t.after(() => { clearVectorCacheAll(); store.close(); fs.rmSync(dir, { recursive: true, force: true }); });
  store.migrate();
  const db = store.db;
  for (const sid of [source, other]) {
    db.prepare(`INSERT INTO echo_index_sources
      (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
       summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
      VALUES (?, ?, 'v4', 'log', 1, 'committed', 3, '{}', 3, 0, 3, ?, 100, ?, ?, 'test')
    `).run(sid, path.join(dir, sid + '.jsonl').split(path.sep).join('/'), sha(sid), stamp, stamp);
  }
  const model = (id, dimension) => registerEchoVectorModel(db, {
    modelId: id, revision: 'fixture', modelSha256: sha(id), dimension, maxSeqLength: 512,
    tokenizerSpec: '{}', preprocessSpec: '{"granularity":"sentence-window"}', poolingSpec: '{}', normalize: true,
  }).modelKey;
  const small = model('fixture-small', 512);
  const large = model('fixture-large', 1024);
  const sibling = model('fixture-sibling', 512);
  for (const [sid, key, dim] of [[source, small, 512], [source, large, 1024], [source, sibling, 512], [other, small, 512]]) {
    addWindow(db, sid, key, dim, 0, 0);
    addWindow(db, sid, key, dim, 1, 1);
    loadWindowMatrix(db, sid, key);
  }
  const opts = { echoSourceId: source, modelKey: small, limit: 1, preferMetaOnly: true };
  const ptrs = () => searchWindowVectors(db, unit(512), opts).results.map((r) => r.ptr).sort();
  const previousStrict = process.env.AGENT_SOUL_ECHO_VECTOR_STRICT;
  t.after(() => {
    if (previousStrict === undefined) delete process.env.AGENT_SOUL_ECHO_VECTOR_STRICT;
    else process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = previousStrict;
  });
  process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '1';
  const baseline = ptrs();
  assert.equal(baseline.length, 1);
  process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '0';
  clearVectorCacheAll();

  const vectorReads = [];
  const fingerprints = [];
  const prepare = db.prepare.bind(db);
  t.mock.method(db, 'prepare', (sql) => {
    const stmt = prepare(sql);
    if (sql.includes('length(w.vector_blob) AS vector_bytes')) {
      const iterate = stmt.iterate.bind(stmt);
      stmt.iterate = (...args) => { fingerprints.push(args); return iterate(...args); };
    } else if (/SELECT.*\bw\.vector_blob/.test(sql)) {
      const all = stmt.all.bind(stmt);
      stmt.all = (...args) => { vectorReads.push(args); return all(...args); };
    }
    return stmt;
  });
  const floatReads = t.mock.method(DataView.prototype, 'getFloat32');
  const hit = loadWindowMatrix(db, source, small);
  assert.equal(hit.fromSnapshot, true);
  assert.deepEqual(ptrs(), baseline);
  assert.deepEqual(vectorReads, [], '快照命中不得读取数据库中的向量 BLOB');
  assert.deepEqual(fingerprints, [[source, small]]);

  fingerprints.length = 0;
  clearVectorCacheAll();
  const hybrid = await echoHybridSearch(db, 'fixture memory', {
    ...opts, modelKey: undefined, queryVector: unit(512), modelId: 'fixture-small', disableTernary: true,
  });
  assert.equal(hybrid.channels.vector.modelKey, small);
  assert.deepEqual(fingerprints, [[source, small]], '同维模型和其他源均不做矩阵指纹校验');
  assert.deepEqual(vectorReads, []);
  const readonly = openMetaStore({ path: path.join(dir, 'meta.sqlite'), mode: 'readonly' });
  let embeds = 0;
  let reranks = 0;
  const hybridOptions = {
    ...opts, returnAbstainedCandidates: true, disableTernary: true, forceRerank: true,
    embedder: {
      dimension: 512,
      async embedQueries(queries) {
        embeds += 1;
        assert.deepEqual(queries, ['fixture memory']);
        return [{ vector: unit(512) }];
      },
    },
    rerankerFn: async (_query, candidates) => { reranks += 1; return candidates.map(() => 0.9); },
  };
  try {
    const direct = await echoHybridSearch(db, 'fixture memory', hybridOptions);
    const threaded = await echoHybridSearch(readonly.db, 'fixture memory', hybridOptions);
    assert.equal(embeds, 2);
    assert.equal(reranks, 2);
    assert.equal(threaded.reranker.applied, true);
    assert.equal(threaded.channels.vector.modelKey, small);
    assert.deepEqual(threaded.results, direct.results);
    assert.deepEqual(threaded.rawCandidates, direct.rawCandidates);
  } finally {
    readonly.close();
  }

  clearVectorCacheAll();
  assert.equal(loadWindowMatrix(db, source, large).dim, 1024);
  assert.equal(loadWindowMatrix(db, source, small).dim, 512);
  assert.equal(loadWindowMatrix(db, source, large).fromSnapshot, true);
  clearVectorCacheAll();
  const appendedBefore = windowAppendInfo().appended;
  addWindow(db, source, small, 512, 2, 1);
  const appended = loadWindowMatrix(db, source, small);
  assert.equal(appended.n, 3);
  assert.equal(windowAppendInfo().appended, appendedBefore + 1);
  assert.deepEqual(vectorReads, [[source, small, 1]], '增量只读取前缀之后的 BLOB');
  assert.deepEqual(ptrs(), baseline);
  assert.equal(floatReads.mock.callCount(), 0);

  // A same-length rewrite of an existing vector invalidates the append prefix.
  addWindow(db, source, small, 512, 0, 1);
  addWindow(db, source, small, 512, 1, 0);
  clearVectorCacheAll();
  const rebuilt = loadWindowMatrix(db, source, small);
  assert.equal(rebuilt.fromSnapshot, undefined);
  assert.notDeepEqual(ptrs(), baseline);
  const afterRewrite = ptrs();
  process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '1';
  assert.deepEqual(ptrs(), afterRewrite);
  t.diagnostic('512/1024 维快照隔离，缓存命中零 BLOB 读取，追加读取 1 行，逐 float 校验 0 次，门牌对拍通过');
});
