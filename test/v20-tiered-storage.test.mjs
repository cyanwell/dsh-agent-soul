// test/v20-tiered-storage.test.mjs —— AgentSoul v4 Final (v2.0.0) 四域分层重构端到端真测试。
// 全程只在 os.tmpdir() 隔离临时目录运行，绝不触碰任何生产记忆库。
// ★ 架构铁律：node:sqlite 只经 src/db/engine.mjs 入口使用。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

import { openDatabase, configureConnection } from '../src/db/engine.mjs';
import { openMetaStore, buildSearchText, makeStreamFingerprint } from '../src/db/index.mjs';
import { searchEcho, openEchoPtr, echoStatsFor } from '../src/db/echo.mjs';
import {
  registerEchoVectorModel,
  findEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../src/db/echo-vectors.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';
import {
  openVectorsStore,
  quantizeFloat32ToInt8,
  searchVectorsTwoStage,
  gcDeprecatedModels,
  upsertWindowVectors,
  identifyActiveModels,
} from '../src/db/vectors-store.mjs';
import {
  listArchiveShards,
  verifyArchiveShard,
  openArchiveShardReadonly,
  queryWithArchives,
  resolveColdPtr,
} from '../src/db/archive-shard.mjs';
import {
  inspectTieredStorageHealth,
  inspectFtsMode,
  ensureExternalContentFtsSchema,
  runDatabaseMaintenance,
} from '../src/db/tiered-storage.mjs';
import {
  dryRunTieredMigration,
  shadowTieredMigration,
  verifyTieredMigration,
  applyTieredMigration,
  rollbackTieredMigration,
  RECEIPT_FILENAME,
} from '../tools/migrate-tiered-storage.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '..');
const MIGRATE_CLI = path.join(REPO_ROOT, 'tools', 'migrate-tiered-storage.mjs');

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');
const sha256File = (p) => createHash('sha256').update(fs.readFileSync(p)).digest('hex');

// 确定性生成单位归一化的 512 维语义向量（带主题簇偏移，便于测试真实余弦排序）
function makeDeterministicUnitVec(dim, topicId, salt) {
  const out = new Float32Array(dim);
  let state = ((topicId + 1) * 2654435761 + (salt + 17) * 2246822519) >>> 0;
  let normSq = 0;
  for (let i = 0; i < dim; i += 1) {
    state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
    const base = ((state / 0xffffffff) - 0.5) * 0.25;
    // 在主题专属维度段注入强信号，使同主题向量余弦高度区分
    const bandStart = (topicId * 32) % dim;
    const inBand = i >= bandStart && i < bandStart + 32;
    const v = inBand ? (0.8 + base) : base;
    out[i] = v;
    normSq += v * v;
  }
  const inv = 1 / (Math.sqrt(normSq) || 1);
  for (let i = 0; i < dim; i += 1) out[i] *= inv;
  return out;
}

function makeModelSpec({ modelId, revision, preprocessObj, dimension = 512 }) {
  return {
    modelId,
    revision,
    modelSha256: sha256(modelId + '@' + revision),
    tokenizerSpec: sha256('tokenizer-' + modelId),
    preprocessSpec: JSON.stringify(preprocessObj),
    poolingSpec: 'cls',
    normalize: true,
    dimension,
    maxSeqLength: 512,
  };
}

/**
 * 构造一个全要素旧式单体库（模拟 14 GiB 生产库结构，缩小规模以实现秒级实测）：
 *  - 跨 3 个季度：2025Q4（冷）、2026Q1（冷）、2026Q4（热），锚定 now = 2026-12-03T12:00:00Z, hotDays = 90
 *  - 3 套向量模型：
 *      1) 废弃词级向量模型（echo_word_vectors）
 *      2) 废弃旧版句窗模型（echo_word_windows）
 *      3) 当前活跃 512 维句窗模型（echo_word_windows）
 *  - 完整 mo_ledger（含历史导入批次 + 本机 lead / promise / fact / feel）
 *  - 完整 echo_summaries + echo_summary_src_seqs
 *  - 跨季度 frame_index + frame_fts，并故意放一条 tail_state='open' 的 2025Q4 活跃流帧（验证不误归档）
 *  - 库内残留滞后双轨 echo_graph_nodes / echo_graph_edges / echo_graph_state + 外置 echo-graph.db
 *  - 未执行 ANALYZE（无 sqlite_stat1）
 */
function buildLegacyFixture(rootDir) {
  const metaPath = path.join(rootDir, 'meta.sqlite');
  const graphPath = path.join(rootDir, 'echo-graph.db');
  const store = openMetaStore({ path: metaPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;

  const anchorIso = '2026-12-03T12:00:00.000Z';
  const sourceIdLog = 'echo-synth-log-001';
  const sourceIdV4 = 'echo-synth-v4-002';

  // ── 1. mo_import_batches + mo_ledger ────────────────────────────────────
  const batchRes = db.prepare([
    'INSERT INTO mo_import_batches (source_path, source_sha256, source_bytes, physical_lines, blank_lines, rows_imported, imported_at, importer)',
    'VALUES (?,?,?,?,?,?,?,?)',
  ].join(' ')).run('D:/synthetic/02-mo.jsonl', sha256('mo-legacy-batch'), 512, 2, 0, 2, '2026-10-01T00:00:00.000Z', 'fixture-importer');
  const batchId = Number(batchRes.lastInsertRowid);

  const insMo = db.prepare([
    'INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user, legacy_line, legacy_raw, import_batch_id)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  insMo.run('2025-11-10T08:00:00.000Z', 'fact', '历史导入：早期发泡实验基线记录', 'hist-01', null, null, null, 0, 1, '{"type":"fact","line":1}', batchId);
  insMo.run('2025-11-12T08:00:00.000Z', 'gain', '历史导入：找到稳定压辊间隙参数', 'hist-01', null, null, '踏实', 0, 2, '{"type":"gain","line":2}', batchId);
  const leadActor = '11111111-2222-4333-8444-555555555555';
  insMo.run('2026-11-20T09:00:00.000Z', 'lead', '第42代本机主导接任，开启四域重构', 'lead-42', leadActor, 'log:sess-hot#seq=1', '清醒且坚定', 0, null, null, null);
  insMo.run('2026-11-21T10:00:00.000Z', 'promise', '承诺：四域重构零静默丢失，任何一项对账不过即中止', 'lead-42', leadActor, 'log:sess-hot#seq=2', '郑重', 0, null, null, null);
  insMo.run('2026-12-01T10:00:00.000Z', 'fact', '确认外置 echo-graph.db 为唯一图真相', 'lead-42', leadActor, null, null, 0, null, null, null);

  // ── 2. sources / sessions / sync_cursors / frame_index / frame_fts ──────
  const fpClosed = makeStreamFingerprint({ parserVersion: 'v4-frame-1', sessionId: 'sess-frame-cold', firstCompleteFrame: '{"seq":0}' });
  const fpOpen = makeStreamFingerprint({ parserVersion: 'v4-frame-1', sessionId: 'sess-frame-open', firstCompleteFrame: '{"seq":0}' });
  const dshRoot = 'D:/synthetic/dsh/sessions';
  const dshSource = { sourceId: 'dsh-main', kind: 'dsh-log', namespace: 'log', authority: 'primary', rawPath: dshRoot, pathKind: 'dir' };

  // 2025Q4 已定稿冷帧（应当迁入 echo-2025Q4.sqlite）
  for (let i = 0; i < 6; i += 1) {
    store.ingest({
      source: dshSource,
      session: { sessionId: 'sess-frame-cold' },
      frame: {
        seq: i,
        frameOrdinal: i,
        rawPath: dshRoot + '/sess-frame-cold/frames.jsonl',
        text: '2025Q4 冷帧记录：早期低温硫化曲线测试批次 #' + i + ' ' + '长上下文冗余填充文本'.repeat(120),
        type: 'user',
        eventAt: '2025-11-15T10:0' + i + ':00.000Z',
      },
      cursor: { tailOffset: (i + 1) * 128, frameOrdinal: i, fileFingerprint: fpClosed, tailState: 'closed' },
    });
  }
  // 2025Q4 未定稿 open 尾巴帧（必须安全留在热库，绝不可被错误归档！）
  store.ingest({
    source: dshSource,
    session: { sessionId: 'sess-frame-open' },
    frame: {
      seq: 0,
      frameOrdinal: 0,
      rawPath: dshRoot + '/sess-frame-open/frames.jsonl',
      text: '未定稿活跃尾巴帧：虽然时间戳老但 tail_state=open 必须留热库',
      type: 'user',
      eventAt: '2025-11-16T08:00:00.000Z',
    },
    cursor: { tailOffset: 64, frameOrdinal: 0, fileFingerprint: fpOpen, tailState: 'open' },
  });
  // 2026Q4 热帧（应当留在热库）
  for (let i = 0; i < 4; i += 1) {
    store.ingest({
      source: dshSource,
      session: { sessionId: 'sess-frame-hot' },
      frame: {
        seq: i,
        frameOrdinal: i,
        rawPath: dshRoot + '/sess-frame-hot/frames.jsonl',
        text: '2026Q4 热帧记录：四域架构联调热窗批次 #' + i + ' ' + '实时交互正文'.repeat(40),
        type: 'assistant',
        eventAt: '2026-11-28T10:0' + i + ':00.000Z',
      },
    });
  }

  // ── 3. ECHO sources / words / words_fts / summaries / src_seqs ──────────
  const wordsSpec = [
    // 2025Q4 冷词 (sourceIdLog, 8 条)
    ...Array.from({ length: 8 }, (_, i) => ({
      src: sourceIdLog, wordOrd: i, t: '2025-11-1' + i + 'T09:00:00.000Z',
      session: 'sess-2025q4', seq: i + 1, topic: 0,
      text: `2025第四季度冷记忆：硅胶发泡配方第${i + 1}号样件采用双辊低温混炼，记号 COLD2025Q4_${i}。` + '详细实验记录数据段落。'.repeat(60),
    })),
    // 2026Q1 冷词 (sourceIdLog, 8 条)
    ...Array.from({ length: 8 }, (_, i) => ({
      src: sourceIdLog, wordOrd: 8 + i, t: '2026-02-1' + i + 'T11:30:00.000Z',
      session: 'sess-2026q1', seq: i + 1, topic: 1,
      text: `2026第一季度冷记忆：量子化学变分求解器 VQE 基态能量收敛复核第${i + 1}次，记号 COLD2026Q1_${i}。` + '量子线路演化参数补充。'.repeat(60),
    })),
    // 2026Q4 热词 (sourceIdLog, 10 条)
    ...Array.from({ length: 10 }, (_, i) => ({
      src: sourceIdLog, wordOrd: 16 + i, t: '2026-11-2' + (i % 9) + 'T14:00:00.000Z',
      session: 'sess-2026q4-hot', seq: i + 1, topic: 2,
      text: `2026第四季度热记忆：四域分层重构与外部内容索引瘦身验证第${i + 1}步，共有热冷词硅胶与记号 HOT2026Q4_${i}。` + '热窗高频检索内容。'.repeat(50),
    })),
    // v4log 另一来源（2026Q1 冷 + 2026Q4 热，各 4 条）
    ...Array.from({ length: 4 }, (_, i) => ({
      src: sourceIdV4, wordOrd: i, t: '2026-01-2' + i + 'T08:00:00.000Z',
      session: 'sess-v4-cold', seq: i + 1, topic: 3,
      text: `V4镜像冷记忆：跨季度只读分片校验测试 ${i + 1}，记号 V4COLD_${i}。` + '冷归档补充正文。'.repeat(50),
    })),
    ...Array.from({ length: 4 }, (_, i) => ({
      src: sourceIdV4, wordOrd: 4 + i, t: '2026-12-01T16:0' + i + ':00.000Z',
      session: 'sess-v4-hot', seq: i + 1, topic: 4,
      text: `V4镜像热记忆：独立向量分库两阶段检索测试 ${i + 1}，记号 V4HOT_${i}。` + '热窗补充正文。'.repeat(40),
    })),
  ];

  const logWordsCount = wordsSpec.filter((w) => w.src === sourceIdLog).length;
  const v4WordsCount = wordsSpec.filter((w) => w.src === sourceIdV4).length;

  const insEchoSrc = db.prepare([
    'INSERT INTO echo_index_sources (',
    '  echo_source_id, source_path, source_version, namespace, generation, state,',
    '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
    '  source_sha256, source_bytes, built_at, imported_at, importer',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  insEchoSrc.run(sourceIdLog, 'D:/synthetic/echo/log', 'echo-index/1', 'log', 2, 'committed', 26, '{"seq":26}', logWordsCount, 2, 5, sha256('src-log'), 4096, anchorIso, anchorIso, 'fixture');
  insEchoSrc.run(sourceIdV4, 'D:/synthetic/echo/v4', 'echo-index/1', 'v4log', 2, 'committed', 8, '{"seq":8}', v4WordsCount, 1, 2, sha256('src-v4'), 2048, anchorIso, anchorIso, 'fixture');

  const insBuild = db.prepare([
    'INSERT INTO echo_source_builds (echo_source_id, generation, source_sha256, source_bytes, words_count, summaries_count, src_seq_count, cursor_seq, cursor_json, built_at, imported_at, importer)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  insBuild.run(sourceIdLog, 2, sha256('src-log'), 4096, logWordsCount, 2, 5, 26, '{"seq":26}', anchorIso, anchorIso, 'fixture');
  insBuild.run(sourceIdV4, 2, sha256('src-v4'), 2048, v4WordsCount, 1, 2, 8, '{"seq":8}', anchorIso, anchorIso, 'fixture');

  const insWord = db.prepare([
    'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  const insWordFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?,?,?,?,?,?,?)',
  );

  const insertedWords = [];
  for (let i = 0; i < wordsSpec.length; i += 1) {
    const w = wordsSpec[i];
    const hash = sha256(w.src + '|' + w.wordOrd + '|' + w.text);
    const res = insWord.run(w.src, w.wordOrd, i + 1, w.t, w.session, 'ws-test', w.seq, i, 'redacted-log', 'user', 'human', Array.from(w.text).length, 0, w.text, hash, 'dialogue');
    const built = buildSearchText(w.text);
    insWordFts.run(Number(res.lastInsertRowid), built.searchText, w.text, w.src, w.wordOrd, w.session, w.seq);
    insertedWords.push(Object.assign({}, w, { contentHash: hash, rowid: Number(res.lastInsertRowid) }));
  }

  // echo_summaries + echo_summary_src_seqs + echo_summaries_fts
  const insSum = db.prepare([
    'INSERT INTO echo_summaries (echo_source_id, cmp_id, ord, src_line, t, session, ws, log, shadowed_tokens, shadowed_chars, provider, model, status, summary, full_json, src_seq_count, content_hash)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  const insSumSeq = db.prepare('INSERT INTO echo_summary_src_seqs (echo_source_id, cmp_id, ord, seq) VALUES (?,?,?,?)');
  const insSumFts = db.prepare('INSERT INTO echo_summaries_fts (rowid, search_text, raw_text, echo_source_id, cmp_id) VALUES (?,?,?,?,?)');

  const summariesData = [
    { src: sourceIdLog, cmpId: 'cmp-cold-q4', ord: 0, t: '2025-11-20T00:00:00.000Z', session: 'sess-2025q4', seqs: [1, 2, 3], summary: '摘要：2025Q4 硅胶发泡低温混炼实验总结' },
    { src: sourceIdLog, cmpId: 'cmp-hot-q4', ord: 1, t: '2026-12-01T00:00:00.000Z', session: 'sess-2026q4-hot', seqs: [1, 2], summary: '摘要：2026Q4 四域分层重构实施结论' },
    { src: sourceIdV4, cmpId: 'cmp-v4-mix', ord: 0, t: '2026-12-02T00:00:00.000Z', session: 'sess-v4-hot', seqs: [1, 2], summary: '摘要：V4 镜像冷热向量协同校验结论' },
  ];
  summariesData.forEach((s, idx) => {
    const fullJson = JSON.stringify(s);
    const res = insSum.run(s.src, s.cmpId, s.ord, idx + 1, s.t, s.session, 'ws-test', 'redacted-log', 1200, 4800, 'synth', 'synth-1', 'active', s.summary, fullJson, s.seqs.length, sha256(fullJson));
    s.seqs.forEach((seqVal, ordIdx) => insSumSeq.run(s.src, s.cmpId, ordIdx, seqVal));
    insSumFts.run(Number(res.lastInsertRowid), buildSearchText(s.summary).searchText, s.summary, s.src, s.cmpId);
  });

  // ── 4. 三套向量模型（1 活跃 512 维句窗 + 2 废弃）──────────────────────────
  const dim = 512;
  const specOldWord = makeModelSpec({
    modelId: 'BAAI/bge-small-zh-v1.5',
    revision: 'rev-legacy-word',
    preprocessObj: { queryPrefix: 'q:', documentPrefix: '', maxInputChars: 1000, truncation: 'slice', skipInjected: true },
    dimension: dim,
  });
  const specOldWin = makeModelSpec({
    modelId: 'BAAI/bge-small-zh-v1.5',
    revision: 'rev-legacy-win',
    preprocessObj: { queryPrefix: 'q:', documentPrefix: '', maxInputChars: 1000, truncation: 'slice', granularity: 'sentence-window', targetChars: 192, maxChars: 512 },
    dimension: dim,
  });
  const specActiveWin = makeModelSpec({
    modelId: 'BAAI/bge-small-zh-v1.5',
    revision: 'rev-active-win',
    preprocessObj: { queryPrefix: 'q:', documentPrefix: '', maxInputChars: 1000, truncation: 'slice', granularity: 'sentence-window', targetChars: 192, maxChars: 512, includeInjected: false },
    dimension: dim,
  });

  const regOldWord = registerEchoVectorModel(db, specOldWord);
  db.prepare('UPDATE echo_vector_models SET created_at=? WHERE model_key=?').run('2026-11-22T10:00:00.000Z', regOldWord.modelKey);
  const regOldWin = registerEchoVectorModel(db, specOldWin);
  db.prepare('UPDATE echo_vector_models SET created_at=? WHERE model_key=?').run('2026-11-26T10:00:00.000Z', regOldWin.modelKey);
  const regActiveWin = registerEchoVectorModel(db, specActiveWin);
  db.prepare('UPDATE echo_vector_models SET created_at=? WHERE model_key=?').run('2026-11-27T10:00:00.000Z', regActiveWin.modelKey);

  // 为每个 source 写入废弃词级向量 + 废弃旧句窗向量 + 活跃句窗向量（每词 3 窗以放大真实向量体积）
  for (const src of [sourceIdLog, sourceIdV4]) {
    const srcWords = insertedWords.filter((w) => w.src === src);
    putEchoSourceVectors(db, src, specOldWord, srcWords.map((w, idx) => ({
      wordOrd: w.wordOrd,
      contentHash: w.contentHash,
      vector: makeDeterministicUnitVec(dim, w.topic, idx + 100),
    })));

    const oldWinRows = [];
    const activeWinRows = [];
    for (let i = 0; i < srcWords.length; i += 1) {
      const w = srcWords[i];
      for (let winOrd = 0; winOrd < 3; winOrd += 1) {
        const start = winOrd * 40;
        const end = Math.min(w.text.length, start + 60);
        const slice = w.text.slice(start, end);
        oldWinRows.push({
          wordOrd: w.wordOrd,
          windowOrd: winOrd,
          charStart: start,
          charEnd: end,
          text: slice,
          sourceContentHash: w.contentHash,
          vector: makeDeterministicUnitVec(dim, (w.topic + 1) % 5, i * 10 + winOrd + 500),
        });
        activeWinRows.push({
          wordOrd: w.wordOrd,
          windowOrd: winOrd,
          charStart: start,
          charEnd: end,
          text: slice,
          sourceContentHash: w.contentHash,
          vector: makeDeterministicUnitVec(dim, w.topic, i * 10 + winOrd),
        });
      }
    }
    putWindowVectors(db, src, regOldWin.modelKey, dim, oldWinRows, { mode: 'replace' });
    putWindowVectors(db, src, regActiveWin.modelKey, dim, activeWinRows, { mode: 'replace' });
  }

  // ── 5. 植入旧双轨滞后 echo_graph_* 表 + 外置 echo-graph.db ───────────────
  db.exec([
    'CREATE TABLE echo_graph_nodes (echo_source_id TEXT NOT NULL, node_id TEXT NOT NULL, kind TEXT NOT NULL, session TEXT NOT NULL, seq INTEGER NOT NULL DEFAULT 0, t_ms INTEGER NOT NULL DEFAULT 0, calls INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (echo_source_id, node_id));',
    'CREATE TABLE echo_graph_edges (echo_source_id TEXT NOT NULL, src_node TEXT NOT NULL, dst_node TEXT NOT NULL, kind TEXT NOT NULL, weight REAL NOT NULL DEFAULT 1.0, PRIMARY KEY (echo_source_id, src_node, dst_node, kind));',
    'CREATE TABLE echo_graph_state (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID;',
  ].join('\n'));
  const insNode = db.prepare('INSERT INTO echo_graph_nodes VALUES (?,?,?,?,?,?,?)');
  const insEdge = db.prepare('INSERT INTO echo_graph_edges VALUES (?,?,?,?,?)');
  for (let i = 0; i < 20; i += 1) {
    insNode.run(sourceIdLog, 'w:' + i, 'word', 'sess-old', i + 1, 1700000000000 + i * 1000, 0);
    if (i > 0) insEdge.run(sourceIdLog, 'w:' + (i - 1), 'w:' + i, 'adjacent', 1.0);
  }
  // 滞后于当前 MAX(echo_words.rowid) = 34
  db.prepare("INSERT INTO echo_graph_state (k, v) VALUES ('word_rowid', 20)").run();

  // 建外置 echo-graph.db
  const extGraph = openDatabase(graphPath, { readOnly: false });
  extGraph.exec('CREATE TABLE echo_graph_state (k TEXT PRIMARY KEY, v INTEGER NOT NULL) WITHOUT ROWID; INSERT INTO echo_graph_state VALUES (\'word_rowid\', 34);');
  extGraph.close();

  // 确保测试初始无 sqlite_stat1（模拟从未 ANALYZE 的生产库）
  try { db.exec('DROP TABLE IF EXISTS sqlite_stat1'); } catch {}
  try { db.exec('PRAGMA wal_checkpoint(TRUNCATE)'); } catch {}
  store.close();

  return {
    metaPath,
    graphPath,
    anchorIso,
    sourceIdLog,
    sourceIdV4,
    dim,
    models: {
      oldWord: { spec: specOldWord, modelKey: regOldWord.modelKey },
      oldWin: { spec: specOldWin, modelKey: regOldWin.modelKey },
      activeWin: { spec: specActiveWin, modelKey: regActiveWin.modelKey },
    },
    insertedWords,
  };
}

// ── Test 1: vectors-store 两阶段检索（int8 粗排 + Float32 精排）与 GC 审计 ──

test('vectors-store: int8 4x quantization, two-stage search exact top-K parity, and deprecated model GC audit', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'v20-vec-store-'));
  try {
    const dim = 512;
    const sample = makeDeterministicUnitVec(dim, 2, 7);
    const q = quantizeFloat32ToInt8(sample, dim);
    assert.equal(q.q8Buf.byteLength, 512, '512-dim int8 quantized vector must be exactly 512 bytes (4x compression vs 2048B)');
    assert.ok(q.scale > 0 && q.norm > 0.99 && q.norm < 1.01);

    const vecPath = path.join(dir, 'vectors.sqlite');
    const store = openVectorsStore(vecPath, { readOnly: false });
    try {
      const db = store.db;
      const activeKey = sha256('active-model-512');
      const oldKey = sha256('old-model-512');
      const insM = db.prepare('INSERT INTO echo_vector_models VALUES (?,?,?,?,?,?,?,?,?,?,?,?)');
      insM.run(oldKey, 'bge', 'v1', sha256('m1'), 'tok', '{"granularity":"sentence-window"}', 'cls', 1, dim, 512, oldKey, '2026-11-20T00:00:00.000Z');
      insM.run(activeKey, 'bge', 'v2', sha256('m2'), 'tok', '{"granularity":"sentence-window","includeInjected":false}', 'cls', 1, dim, 512, activeKey, '2026-11-27T00:00:00.000Z');

      const activeRows = [];
      const oldRows = [];
      const truthVecs = [];
      for (let i = 0; i < 60; i += 1) {
        const v = makeDeterministicUnitVec(dim, i % 6, i);
        truthVecs.push({ wordOrd: i, v });
        activeRows.push({
          echoSourceId: 'src-a',
          wordOrd: i,
          windowOrd: 0,
          modelKey: activeKey,
          charStart: 0,
          charEnd: 32,
          windowTextSha256: sha256('win-' + i),
          sourceContentHash: sha256('src-' + i),
          vectorDimension: dim,
          vector: v,
        });
        if (i < 15) {
          oldRows.push({
            echoSourceId: 'src-a',
            wordOrd: i,
            windowOrd: 0,
            modelKey: oldKey,
            charStart: 0,
            charEnd: 32,
            windowTextSha256: sha256('old-' + i),
            sourceContentHash: sha256('src-' + i),
            vectorDimension: dim,
            vector: makeDeterministicUnitVec(dim, 0, i + 100),
          });
        }
      }
      upsertWindowVectors(db, activeRows, { withQ8: true });
      upsertWindowVectors(db, oldRows, { withQ8: true });

      // 构造非平凡查询向量并对比精确 Float32 全扫 vs 两阶段 int8+Float32 检索
      const qv = new Float32Array(dim);
      const vA = makeDeterministicUnitVec(dim, 3, 9);
      const vB = makeDeterministicUnitVec(dim, 1, 1);
      for (let i = 0; i < dim; i += 1) qv[i] = vA[i] * 0.78 + vB[i] * 0.22;

      const brute = truthVecs.map(({ wordOrd, v }) => {
        let dot = 0, qn = 0, vn = 0;
        for (let i = 0; i < dim; i += 1) { dot += qv[i] * v[i]; qn += qv[i] * qv[i]; vn += v[i] * v[i]; }
        return { wordOrd, score: dot / (Math.sqrt(qn) * Math.sqrt(vn)) };
      }).sort((a, b) => b.score - a.score).slice(0, 10);

      const twoStage = searchVectorsTwoStage(db, qv, { modelKey: activeKey, topK: 10, coarseK: 32 });
      assert.equal(twoStage.ok, true);
      assert.equal(twoStage.mode, 'two-stage-int8-float32');
      assert.equal(twoStage.usedInt8Rows, 60);
      assert.equal(twoStage.results.length, 10);
      assert.deepEqual(twoStage.results.map((r) => r.wordOrd), brute.map((r) => r.wordOrd), 'Top-10 recall order must match exact Float32');
      for (let i = 0; i < 10; i += 1) {
        assert.ok(Math.abs(twoStage.results[i].score - brute[i].score) < 1e-6, 'Stage 2 Float32 score must be exact');
      }

      // 淘汰废弃模型并校验 vector_gc_audit
      const gc = gcDeprecatedModels(db);
      assert.deepEqual(gc.keptModelKeys, [activeKey]);
      assert.equal(gc.deletedWindowRows, 15);
      assert.equal(gc.deletedModels, 1);
      const audits = db.prepare('SELECT * FROM vector_gc_audit').all();
      assert.equal(audits.length, 1);
      assert.equal(audits[0].model_key, oldKey);
      assert.equal(Number(audits[0].deleted_rows), 15);
    } finally {
      store.close();
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── Test 2: --dry-run 纯只读体检（严格 0 写盘）──────────────────────────────

test('dry-run: inspects four-domain health accurately with strictly zero bytes written', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'v20-dryrun-'));
  try {
    const fx = buildLegacyFixture(dir);
    const beforeSha = sha256File(fx.metaPath);
    const beforeSize = fs.statSync(fx.metaPath).size;

    const res = dryRunTieredMigration({ libraryDir: dir, hotDays: 90, anchorIso: fx.anchorIso });
    assert.equal(res.ok, true);
    assert.equal(res.bytesWritten, 0);

    const h = res.health;
    assert.equal(h.tierStatus, 'monolithic-legacy');
    assert.equal(h.analyzeHealth.analyzed, false);
    assert.equal(h.analyzeHealth.stat1Rows, 0);
    assert.equal(h.ftsHealth.echoWordsFts.isExternalContent, false);
    assert.equal(h.ftsHealth.echoWordsFts.hasRedundantRawText, true);
    assert.equal(h.legacyGraphHealth.hasLegacyGraphTables, true);
    assert.equal(h.legacyGraphHealth.wordRowidCursor, 20);
    assert.equal(h.legacyGraphHealth.lagRows, 14);
    assert.equal(h.legacyGraphHealth.externalGraphPresent, true);
    assert.equal(h.vectorsHealth.deprecatedModelsCount, 2);
    assert.deepEqual(h.vectorsHealth.activeModelKeys, [fx.models.activeWin.modelKey]);
    assert.equal(h.vectorsHealth.deprecatedRowsInMeta, 34 + 34 * 3); // 34 word vectors + 102 old window vectors
    assert.equal(h.tierDistribution.echoWords.totalRows, 34);
    assert.equal(h.tierDistribution.echoWords.coldRows, 20); // 8 (2025Q4) + 8 (2026Q1) + 4 (v4 2026Q1)
    assert.equal(h.tierDistribution.echoWords.hotRows, 14);  // 10 + 4
    assert.equal(h.tierDistribution.frameIndex.coldRows, 6); // 6 closed cold frames; 1 open stays hot!
    assert.equal(h.tierDistribution.frameIndex.hotRows, 5);  // 1 open + 4 hot
    assert.ok(h.reclaimEstimate.estimatedHotMetaShrinkBytes > 0);

    // 严格证明 0 字节写盘
    assert.equal(sha256File(fx.metaPath), beforeSha, 'dry-run must not mutate meta.sqlite');
    assert.equal(fs.statSync(fx.metaPath).size, beforeSize);
    assert.equal(fs.existsSync(path.join(dir, 'vectors.sqlite')), false);
    assert.equal(fs.existsSync(path.join(dir, 'archive')), false);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ── Test 3 & 4 & 5: --shadow 完整四域瘦身 + 5 项硬核对账 + 热冷查询 + 兼容层 ──

test('shadow migration: shrinks hot meta.sqlite, passes all 5 reconciliation checks, and works seamlessly with echo & echo-vectors', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'v20-shadow-'));
  const libDir = path.join(root, 'lib');
  const shadowDir = path.join(root, 'shadow');
  fs.mkdirSync(libDir, { recursive: true });

  try {
    const fx = buildLegacyFixture(libDir);
    const srcShaBefore = sha256File(fx.metaPath);

    const shadow = shadowTieredMigration({
      libraryDir: libDir,
      outDir: shadowDir,
      hotDays: 90,
      anchorIso: fx.anchorIso,
      sampleSize: 1000,
    });

    assert.equal(shadow.ok, true, 'shadow migration must pass all 5 reconciliation checks: ' + JSON.stringify(shadow.reconciliation, null, 2));
    assert.equal(shadow.reconciliation.ok, true);
    assert.equal(shadow.reconciliation.checks.length, 5);
    for (const c of shadow.reconciliation.checks) {
      assert.equal(c.ok, true, 'reconciliation check failed: ' + c.id + ' -> ' + JSON.stringify(c));
    }

    // 原库 100% 纹丝不动
    assert.equal(sha256File(fx.metaPath), srcShaBefore, 'source meta.sqlite must remain untouched during --shadow');

    // 热库显著瘦身验证
    assert.ok(shadow.sizes.afterHotMetaBytes < shadow.sizes.beforeMetaBytes * 0.5,
      `hot meta.sqlite should shrink dramatically: before=${shadow.sizes.beforeMetaBytes} after=${shadow.sizes.afterHotMetaBytes}`);
    assert.equal(shadow.fts.echoWordsExternalContent, true);
    assert.equal(shadow.fts.frameFtsExternalContent, true);
    assert.equal(shadow.maintenance.stat1Rows > 0, true, 'ANALYZE must populate sqlite_stat1');

    // 检查冷分片：2025Q4 与 2026Q1
    const shards = listArchiveShards(shadowDir);
    assert.deepEqual(shards.map((s) => s.quarter), ['2025Q4', '2026Q1']);
    for (const s of shards) {
      const ver = verifyArchiveShard(s.path);
      assert.equal(ver.ok, true, 'archive shard verify failed: ' + JSON.stringify(ver));
      // 确认冷分片为单文件 DELETE 模式，无 -wal/-shm
      assert.equal(fs.existsSync(s.path + '-wal'), false);
      assert.equal(fs.existsSync(s.path + '-shm'), false);
    }

    // 检查影子热库内部状态：无旧双轨 echo_graph_*，External-Content FTS5 无 raw_text，open 尾巴帧留在热库
    const shDb = openDatabase(path.join(shadowDir, 'meta.sqlite'), { readOnly: true });
    configureConnection(shDb, { readOnly: true });
    try {
      const ftsInfo = inspectFtsMode(shDb, 'echo_words_fts');
      assert.equal(ftsInfo.isExternalContent, true);
      assert.equal(ftsInfo.hasRedundantRawText, false);
      assert.equal(ftsInfo.hasContentShadowTable, false);
      assert.equal(ftsInfo.columns.includes('raw_text'), false);

      const graphTables = shDb.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name LIKE 'echo_graph_%'").all();
      assert.equal(graphTables.length, 0, 'legacy embedded echo_graph_* tables must be retired');

      // 验证 tail_state='open' 的老帧安全留在热库
      const openFrame = shDb.prepare("SELECT * FROM frame_index WHERE session_id = 'sess-frame-open'").get();
      assert.ok(openFrame, 'open-tail frame must remain in hot meta.sqlite');

      // 验证热库 0 向量残留，且独立 vectors.sqlite 仅含活跃模型 + vec_q8 + vector_gc_audit
      assert.equal(Number(shDb.prepare('SELECT COUNT(*) AS n FROM echo_word_windows').get().n), 0);
      assert.equal(Number(shDb.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors').get().n), 0);

      // 验证只读守卫：runDatabaseMaintenance({ readonly: true }) 严格 0 写盘
      const shShaBeforeMaint = sha256File(path.join(shadowDir, 'meta.sqlite'));
      const maintRo = runDatabaseMaintenance(shDb, { readonly: true });
      assert.equal(maintRo.skipped, true);
      assert.equal(maintRo.readonly, true);
      assert.equal(sha256File(path.join(shadowDir, 'meta.sqlite')), shShaBeforeMaint);

      // ── 热/冷透明联合查询（queryWithArchives）验证 ──────────────────────
      // 1) 查 2025Q4 专属冷词（应通过透明 ATTACH 命中冷分片）
      const coldQ4 = queryWithArchives({ metaDb: shDb, libraryDir: shadowDir, query: '双辊低温混炼', limit: 20, includeCold: true });
      assert.equal(coldQ4.ok, true);
      assert.equal(coldQ4.hotHits, 0);
      assert.equal(coldQ4.coldHits, 8);
      assert.ok(coldQ4.attachedShards.includes('2025Q4'));
      assert.ok(coldQ4.results.every((r) => r.tier === 'cold' && r.shard === '2025Q4'));

      // 2) 时间剪枝验证：查 2026Q1 范围时应跳过 2025Q4 分片
      const pruned = queryWithArchives({
        metaDb: shDb, libraryDir: shadowDir, query: '变分求解器',
        since: '2026-01-01T00:00:00.000Z', until: '2026-03-31T23:59:59.000Z',
        limit: 20, includeCold: true,
      });
      assert.equal(pruned.coldHits, 8);
      assert.ok(pruned.shardsPruned.includes('2025Q4'), '2025Q4 shard should be time-pruned');

      // 3) 跨热冷共有词联合检索（forceCold:true 合并热 + 冷）
      const cross = queryWithArchives({ metaDb: shDb, libraryDir: shadowDir, query: '硅胶', limit: 30, includeCold: true, forceCold: true });
      assert.equal(cross.hotHits, 10);
      assert.equal(cross.coldHits, 8);
      assert.equal(cross.results.length, 18);

      // 4) 门牌冷回取（resolveColdPtr）
      const coldWordPtr = resolveColdPtr({ libraryDir: shadowDir, ptr: 'log:sess-2025q4#seq=3' });
      assert.equal(coldWordPtr.status, 'ok');
      assert.equal(coldWordPtr.tier, 'cold');
      assert.equal(coldWordPtr.shard.quarter, '2025Q4');
      assert.match(coldWordPtr.word.text, /COLD2025Q4_2/);

      const coldFramePtr = resolveColdPtr({ libraryDir: shadowDir, ptr: 'log:sess-frame-cold#seq=2' });
      assert.equal(coldFramePtr.status, 'ok');
      assert.equal(coldFramePtr.kind, 'frame');
      assert.equal(coldFramePtr.tier, 'cold');

      // ── src/db/echo.mjs 向后兼容验证（External-Content FTS5 + 冷分片透明穿透）──
      // 热词检索
      const hotSearch = searchEcho(shDb, { surface: 'words', terms: ['热窗高频'], limit: 5 });
      assert.equal(hotSearch.ok, true);
      assert.equal(hotSearch.words.results.length, 5);

      // 冷词透明检索（含 both 模式下位于 SAVEPOINT 事务内自动降级只读句柄不炸！）
      const coldSearchBoth = searchEcho(shDb, { surface: 'both', terms: ['双辊低温混炼'], limit: 10 });
      assert.equal(coldSearchBoth.ok, true);
      assert.equal(coldSearchBoth.words.results.length, 8);
      assert.ok(coldSearchBoth.words.results.every((r) => r.tier === 'cold'));

      // 摘要检索仍在热库 100% 可用
      const sumSearch = searchEcho(shDb, { surface: 'summaries', terms: ['低温混炼'], limit: 10 });
      assert.equal(sumSearch.ok, true);
      assert.equal(sumSearch.summaries.results.length, 1);
      assert.equal(sumSearch.summaries.results[0].ptr, 'idx:cmp-cold-q4');

      // openEchoPtr 透明打开热门牌、冷门牌、idx 摘要门牌
      const openHot = openEchoPtr(shDb, 'log:sess-2026q4-hot#seq=1');
      assert.equal(openHot.ok, true);
      assert.match(openHot.word.text, /HOT2026Q4_0/);

      const openCold = openEchoPtr(shDb, 'log:sess-2025q4#seq=5');
      assert.equal(openCold.ok, true);
      assert.equal(openCold.tier, 'cold');
      assert.match(openCold.word.text, /COLD2025Q4_4/);

      const openSum = openEchoPtr(shDb, 'idx:cmp-cold-q4');
      assert.equal(openSum.ok, true);
      assert.deepEqual(openSum.srcSeqs, [1, 2, 3]);

      // echoStatsFor 报告 aligned=true 且带出 archives 统计
      const stats = echoStatsFor(shDb);
      assert.equal(stats.ok, true);
      assert.equal(stats.index.aligned, true);
      assert.equal(stats.archives.shardCount, 2);
      assert.equal(stats.archives.totalWords, 20);

      // ── src/db/echo-vectors.mjs 向后兼容验证（无缝路由至独立 vectors.sqlite）──
      const foundModel = findEchoVectorModel(shDb, fx.models.activeWin.spec, { granularity: 'sentence-window' });
      assert.ok(foundModel, 'findEchoVectorModel must seamlessly locate active model in vectors.sqlite');
      assert.equal(foundModel.modelKey, fx.models.activeWin.modelKey);
      assert.equal(foundModel.store, 'vectors.sqlite');

      // 查询指向 2025Q4 冷词（topic=0）的向量，验证从 vectors.sqlite 检索并从冷分片解析出完整 ptr！
      const qColdTopic = makeDeterministicUnitVec(fx.dim, 0, 0);
      const vecSearch = searchEchoSourceVectors(shDb, qColdTopic, {
        modelKey: fx.models.activeWin.modelKey,
        limit: 5,
      });
      assert.equal(vecSearch.store, 'vectors.sqlite');
      assert.equal(vecSearch.mode, 'two-stage-int8-float32');
      assert.equal(vecSearch.results.length, 5);
      assert.ok(vecSearch.results.some((r) => r.tier === 'cold' && r.ptr.startsWith('log:sess-2025q4#seq=')));
    } finally {
      shDb.close();
    }

    // 检查独立 vectors.sqlite 的 GC 审计表
    const vs = openVectorsStore(path.join(shadowDir, 'vectors.sqlite'), { readOnly: true });
    try {
      const models = identifyActiveModels(vs.db);
      assert.deepEqual(models.activeModelKeys, [fx.models.activeWin.modelKey]);
      assert.equal(models.deprecatedModels.length, 0);
      const audits = vs.db.prepare('SELECT * FROM vector_gc_audit').all();
      assert.equal(audits.length, 2, 'both deprecated models must be recorded in vector_gc_audit');
    } finally {
      vs.close();
    }
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

// ── Test 6: 对账门禁防假放行（篡改冷分片或 mo_ledger 必须精准 FAIL）────────

test('reconciliation fails closed when cold shard or mo_ledger is tampered', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'v20-tamper-'));
  const libDir = path.join(root, 'lib');
  const shadowDir = path.join(root, 'shadow');
  fs.mkdirSync(libDir, { recursive: true });

  try {
    const fx = buildLegacyFixture(libDir);
    const shadow = shadowTieredMigration({
      libraryDir: libDir,
      outDir: shadowDir,
      hotDays: 90,
      anchorIso: fx.anchorIso,
    });
    assert.equal(shadow.ok, true);

    // 篡改 2025Q4 冷分片中 1 条词行的 content_hash
    const q4Path = path.join(shadowDir, 'archive', 'echo-2025Q4.sqlite');
    const rw = openDatabase(q4Path, { readOnly: false });
    rw.prepare('UPDATE echo_words SET content_hash = ? WHERE word_ord = 0').run('0'.repeat(64));
    rw.close();

    // 1) verifyArchiveShard 必须立刻抓到
    const shardVer = verifyArchiveShard(q4Path);
    assert.equal(shardVer.ok, false);
    assert.ok(shardVer.problems.some((p) => p.includes('words_content_sha256')));

    // 2) verifyTieredMigration 必须立刻 FAIL（Check 2 与 Check 4）
    const rec = verifyTieredMigration({ sourceLibraryDir: libDir, targetLibraryDir: shadowDir });
    assert.equal(rec.ok, false);
    const c2 = rec.checks.find((c) => c.id === '2_echo_words_conservation');
    const c4 = rec.checks.find((c) => c.id === '4_ptr_sample_resolution');
    assert.equal(c2.ok, false);
    assert.equal(c2.hashMismatch, 1);
    assert.equal(c4.ok, false);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

// ── Test 7: --apply 对账失败立刻中止且原库纹丝不动 ───────────────────────────

test('apply aborts cleanly without touching live library if reconciliation fails', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'v20-apply-abort-'));
  const libDir = path.join(root, 'lib');
  const backupDir = path.join(root, 'backup');
  fs.mkdirSync(libDir, { recursive: true });

  try {
    const fx = buildLegacyFixture(libDir);
    const origSha = sha256File(fx.metaPath);

    assert.throws(
      () => applyTieredMigration({
        libraryDir: libDir,
        backupDir,
        hotDays: 90,
        anchorIso: fx.anchorIso,
        _beforeApplyVerifyHook: ({ shadowDir }) => {
          // 在对账复核前注入故障：删掉一条冷分片词行
          const q4Path = path.join(shadowDir, 'archive', 'echo-2025Q4.sqlite');
          const rw = openDatabase(q4Path, { readOnly: false });
          rw.exec('DELETE FROM echo_words WHERE word_ord = 0');
          rw.close();
        },
      }),
      (err) => err && err.code === 'RECONCILIATION_FAILED',
    );

    // 原库必须纹丝不动，无 receipt，无新分片
    assert.equal(sha256File(fx.metaPath), origSha, 'live meta.sqlite must be untouched after failed apply');
    assert.equal(fs.existsSync(path.join(libDir, RECEIPT_FILENAME)), false);
    assert.equal(fs.existsSync(path.join(libDir, 'vectors.sqlite')), false);
    assert.equal(fs.existsSync(path.join(libDir, 'archive')), false);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

// ── Test 8: 真实 CLI 子进程全闭环 --dry-run → --apply → --rollback ───────────

test('CLI end-to-end: --dry-run -> --apply (shrink + receipt) -> --rollback (byte-for-byte restore)', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'v20-cli-e2e-'));
  const libDir = path.join(root, 'lib');
  const backupDir = path.join(root, 'backup');
  fs.mkdirSync(libDir, { recursive: true });

  try {
    const fx = buildLegacyFixture(libDir);
    const origMetaSha = sha256File(fx.metaPath);
    const origMetaBytes = fs.statSync(fx.metaPath).size;

    // 1. CLI --dry-run
    const dryCli = spawnSync(
      process.execPath,
      [MIGRATE_CLI, '--dry-run', '--library', libDir, '--hot-days', '90', '--anchor', fx.anchorIso, '--json'],
      { encoding: 'utf8' },
    );
    assert.equal(dryCli.status, 0, 'dry-run CLI failed: ' + dryCli.stderr);
    const dryOut = JSON.parse(dryCli.stdout);
    assert.equal(dryOut.ok, true);
    assert.equal(sha256File(fx.metaPath), origMetaSha);

    // 2. CLI --apply
    const applyCli = spawnSync(
      process.execPath,
      [MIGRATE_CLI, '--apply', '--library', libDir, '--backup', backupDir, '--hot-days', '90', '--anchor', fx.anchorIso, '--json'],
      { encoding: 'utf8' },
    );
    assert.equal(applyCli.status, 0, 'apply CLI failed: ' + applyCli.stderr + '\n' + applyCli.stdout);
    const applyOut = JSON.parse(applyCli.stdout);
    assert.equal(applyOut.ok, true);
    assert.equal(fs.existsSync(path.join(libDir, RECEIPT_FILENAME)), true);
    assert.equal(fs.existsSync(path.join(libDir, 'vectors.sqlite')), true);
    assert.equal(fs.existsSync(path.join(libDir, 'archive', 'echo-2025Q4.sqlite')), true);
    assert.equal(fs.existsSync(path.join(libDir, 'archive', 'echo-2026Q1.sqlite')), true);

    const newMetaBytes = fs.statSync(fx.metaPath).size;
    assert.ok(newMetaBytes < origMetaBytes * 0.5, `applied hot meta.sqlite should shrink: ${origMetaBytes} -> ${newMetaBytes}`);

    // 迁移后健康体检应升级为 four-domain-optimal
    const afterHealth = inspectTieredStorageHealth({ libraryDir: libDir, hotDays: 90, anchorIso: fx.anchorIso });
    assert.equal(afterHealth.tierStatus, 'four-domain-optimal');
    assert.equal(afterHealth.analyzeHealth.analyzed, true);
    assert.equal(afterHealth.legacyGraphHealth.hasLegacyGraphTables, false);
    assert.equal(afterHealth.domains.vectors.isolated, true);
    assert.equal(afterHealth.domains.archives.shardCount, 2);

    // 3. CLI --rollback
    const rbCli = spawnSync(
      process.execPath,
      [MIGRATE_CLI, '--rollback', '--library', libDir, '--json'],
      { encoding: 'utf8' },
    );
    assert.equal(rbCli.status, 0, 'rollback CLI failed: ' + rbCli.stderr + '\n' + rbCli.stdout);
    const rbOut = JSON.parse(rbCli.stdout);
    assert.equal(rbOut.ok, true);

    // 验证逐字节完全复原！
    assert.equal(sha256File(fx.metaPath), origMetaSha, 'rollback must restore meta.sqlite byte-for-byte');
    assert.equal(fs.statSync(fx.metaPath).size, origMetaBytes);
    assert.equal(fs.existsSync(path.join(libDir, 'vectors.sqlite')), false, 'vectors.sqlite created by migration must be removed on rollback');
    assert.equal(fs.existsSync(path.join(libDir, 'archive')), false, 'archive/ created by migration must be removed on rollback');
    assert.equal(fs.existsSync(path.join(libDir, 'tiered-migration-receipt.rolled-back.json')), true);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
