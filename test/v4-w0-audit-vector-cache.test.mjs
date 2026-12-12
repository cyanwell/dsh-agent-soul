import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { openMetaStore, registerEchoVectorModel } from '../src/db/index.mjs';
import { clearVectorCacheAll, loadWindowMatrix } from '../src/db/echo-vector-cache.mjs';
import { searchWindowVectors } from '../src/db/echo-window-search.mjs';

const stamp = '2026-12-12T00:00:00.000Z';
const source = 'audit-fixture';
const hash = (data) => createHash('sha256').update(data).digest('hex');
function vector(axis) {
  const v = new Float32Array(512);
  v[axis] = 1;
  return v;
}

function fixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'wave0-audit-cache-'));
  const file = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: file });
  const { db } = store;
  clearVectorCacheAll();
  const env = Object.fromEntries(['AGENT_SOUL_ECHO_VECTOR_STRICT', 'AGENT_SOUL_ECHO_VECTOR_CACHE',
    'AGENT_SOUL_ECHO_VECTOR_CACHE_TTL_MS'].map((key) => [key, process.env[key]]));
  t.after(() => {
    for (const [key, previous] of Object.entries(env)) {
      if (previous === undefined) delete process.env[key];
      else process.env[key] = previous;
    }
    clearVectorCacheAll();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });
  process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '0';
  process.env.AGENT_SOUL_ECHO_VECTOR_CACHE = '1';
  process.env.AGENT_SOUL_ECHO_VECTOR_CACHE_TTL_MS = '30000';
  store.migrate();
  db.prepare(`INSERT INTO echo_index_sources
    (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,
     summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)
    VALUES (?, ?, 'v4', 'log', 1, 'committed', 2, '{}', 2, 0, 2, ?, 100, ?, ?, 'test')`)
    .run(source, path.join(dir, 'fixture.jsonl').split(path.sep).join('/'), hash(source), stamp, stamp);
  const { modelKey } = registerEchoVectorModel(db, {
    modelId: 'audit-window-model', revision: 'fixture', modelSha256: hash('model'), dimension: 512,
    maxSeqLength: 512, tokenizerSpec: '{}', preprocessSpec: '{"granularity":"sentence-window"}',
    poolingSpec: '{}', normalize: true,
  });
  const addWindow = (ord, axis = ord) => {
    const message = `fixture message ${ord}`;
    db.prepare(`INSERT INTO echo_words
      (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
      VALUES (?, ?, ?, ?, ?, 'fixture', ?, 1, 'fixture.jsonl', 'user', 'message', ?, 0, ?, ?, 'dialogue')`)
      .run(source, ord, ord + 1, stamp, source, ord + 1, message.length, message, hash(message));
    const blob = Buffer.from(vector(axis).buffer);
    db.prepare(`INSERT INTO echo_word_windows
      (echo_source_id, word_ord, window_ord, model_key, char_start, char_end, window_text_sha256,
       source_content_hash, vector_dimension, vector_blob, vector_sha256, created_at)
      VALUES (?, ?, 0, ?, 0, ?, ?, ?, 512, ?, ?, ?)`)
      .run(source, ord, modelKey, message.length, hash(message), hash(message), blob, hash(blob), stamp);
  };
  addWindow(0);
  addWindow(1);
  const bestPtr = (reader) => searchWindowVectors(reader, vector(0), {
    echoSourceId: source, modelKey, preferMetaOnly: true, limit: 1,
  }).results[0]?.ptr;
  return { db, file, modelKey, bestPtr, addWindow };
}

test('同长度 BLOB 原位改写且摘要未更新时冷快照须失效', (t) => {
  const { db, modelKey, bestPtr } = fixture(t);
  assert.equal(bestPtr(db), 'log:audit-fixture#seq=1');
  for (const ord of [0, 1]) {
    db.prepare('UPDATE echo_word_windows SET vector_blob=? WHERE echo_source_id=? AND model_key=? AND word_ord=?')
      .run(Buffer.from(vector(1 - ord).buffer), source, modelKey, ord);
  }
  clearVectorCacheAll();
  const snapshotPtr = bestPtr(db);
  process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '1';
  const currentPtr = bestPtr(db);
  assert.equal(currentPtr, 'log:audit-fixture#seq=2');
  assert.equal(snapshotPtr, currentPtr);
});

test('快照增量拼接不能保留已原位改写的旧前缀', (t) => {
  const { db, modelKey, bestPtr, addWindow } = fixture(t);
  assert.equal(bestPtr(db), 'log:audit-fixture#seq=1');
  for (const ord of [0, 1]) {
    db.prepare('UPDATE echo_word_windows SET vector_blob=? WHERE echo_source_id=? AND model_key=? AND word_ord=?')
      .run(Buffer.from(vector(1 - ord).buffer), source, modelKey, ord);
  }
  addWindow(2, 1);
  clearVectorCacheAll();
  const appendedPtr = bestPtr(db);
  process.env.AGENT_SOUL_ECHO_VECTOR_STRICT = '1';
  assert.equal(bestPtr(db), 'log:audit-fixture#seq=2');
  assert.equal(appendedPtr, 'log:audit-fixture#seq=2');
});

test('长驻矩阵须在另一 SQLite 连接删除窗口后立即刷新', (t) => {
  const { db, file, modelKey } = fixture(t);
  const reader = openMetaStore({ path: file, mode: 'readonly' });
  let before;
  let after;
  try {
    before = loadWindowMatrix(reader.db, source, modelKey).n;
    assert.equal(db.prepare('DELETE FROM echo_word_windows WHERE echo_source_id=? AND model_key=? AND word_ord=0')
      .run(source, modelKey).changes, 1);
    const refreshed = loadWindowMatrix(reader.db, source, modelKey);
    after = Array.from(refreshed.wordOrd.subarray(0, refreshed.n));
  } finally {
    reader.close();
  }
  assert.equal(before, 2);
  assert.equal(db.prepare('SELECT COUNT(*) AS n FROM echo_word_windows').get().n, 1);
  assert.deepEqual(after, [1]);
});
