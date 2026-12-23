import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore } from '../src/db/index.mjs';
import { searchEcho } from '../src/db/echo.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import {
  echoHybridSearch,
  fuseHybridCandidates,
  dedupeSameOriginCandidates,
  classifyQueryIntent,
  evaluateCragGate,
  isResidualSecondHopEnabled,
} from '../src/db/echo-hybrid-search.mjs';
import {
  extractTemporalQuerySpec,
  visibleAt,
  extractScopedAliases,
} from '../src/db/echo-temporal.mjs';
import {
  inspectUtterance,
  proposedEdge,
  classifyChineseStateTransition,
  buildReadOnlyEvolutionTimeline,
} from '../src/memory/echo-event-worlds.mjs';
import { planVectorUse, compileEvidenceQuery } from '../src/memory/echo-evidence-policy.mjs';
import { queryFtsInWorker, disposeFtsWorkerPool } from '../src/db/echo-query-worker.mjs';
import {
  ECHO_ASIDE_MARKER,
  isEchoAsideText,
  isSelfEchoMemory,
  formatReflexTailSection,
  selectNaturalAside,
  recordLastTurnEchoReceipt,
  getLastTurnEchoReceipt,
  clearLastTurnEchoReceipt,
} from '../src/memory/echo-kernel.mjs';
import { diagnoseEventSidecar, eventDiagnosticsForRecall } from '../src/memory/echo-event-sidecar.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { createServer } from '../src/web/server.mjs';
import { FIRST_CLASS_REPO_PLUGIN_IDS, createFirstClassRepoPluginDescriptors } from '../src/plugins/index.mjs';
import { ProjectLedger } from '../src/harness/project-ledger.mjs';
import {
  createOutbox,
  classifyExternalDelivery,
  filterSpokenByDefault,
} from '../src/adapters/outbox.mjs';
import {
  TOOLS,
  ECHO_TOOL_NAMES,
  callTool,
  closeEchoReaders,
} from '../src/adapters/mcp-tools.mjs';
import {
  DEPRECATED_NOTICE,
  resolveVectorizeCliOptions,
  buildUnifiedVectorSpec,
} from '../tools/echo-vectorize.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');

function makeTempDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function seedEchoSource(db, {
  echoSourceId,
  namespace = 'log',
  generation = 1,
  state = 'committed',
  words = [],
  summaries = [],
}) {
  const now = '2026-12-20T12:00:00.000Z';
  const totalSrcSeqs = summaries.reduce((acc, s) => acc + (Array.isArray(s.srcSeqs) ? s.srcSeqs.length : 0), 0);
  db.prepare([
    'INSERT INTO echo_index_sources (',
    '  echo_source_id, source_path, source_version, namespace, generation, state,',
    '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
    '  source_sha256, source_bytes, built_at, imported_at, importer',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' ')).run(
    echoSourceId,
    '/synthetic/echo/' + echoSourceId,
    'echo-index/1',
    namespace,
    generation,
    state,
    words.length,
    JSON.stringify({ seq: words.length }),
    words.length,
    summaries.length,
    totalSrcSeqs,
    sha256(echoSourceId + ':' + generation),
    1024,
    now,
    now,
    'test-seeder',
  );
  db.prepare([
    'INSERT INTO echo_source_builds (',
    '  echo_source_id, generation, source_sha256, source_bytes, words_count, summaries_count,',
    '  src_seq_count, cursor_seq, cursor_json, built_at, imported_at, importer',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' ')).run(
    echoSourceId,
    generation,
    sha256(echoSourceId + ':' + generation),
    1024,
    words.length,
    summaries.length,
    totalSrcSeqs,
    words.length,
    JSON.stringify({ seq: words.length }),
    now,
    now,
    'test-seeder',
  );

  const insWord = db.prepare([
    'INSERT INTO echo_words (',
    '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  const insWordFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, echo_source_id, word_ord, session, seq) VALUES (?,?,?,?,?,?)',
  );
  words.forEach((w, idx) => {
    const wordOrd = w.wordOrd ?? (idx + 1);
    const seq = w.seq ?? (idx + 1);
    const session = w.session || ('sess-' + echoSourceId);
    const text = String(w.text || '');
    const r = insWord.run(
      echoSourceId,
      wordOrd,
      idx + 1,
      w.t || now,
      session,
      w.ws || null,
      seq,
      idx + 1,
      null,
      w.role || 'user',
      w.kind || 'user',
      text.length,
      0,
      text,
      w.contentHash || sha256(text),
      w.contentClass || 'dialogue',
    );
    const built = buildSearchText(text);
    insWordFts.run(Number(r.lastInsertRowid), built.searchText, echoSourceId, wordOrd, session, seq);
  });

  const insSum = db.prepare([
    'INSERT INTO echo_summaries (',
    '  echo_source_id, cmp_id, ord, src_line, t, session, ws, log, shadowed_tokens, shadowed_chars, provider, model, status, summary, full_json, src_seq_count, content_hash',
    ') VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  const insSumFts = db.prepare(
    'INSERT INTO echo_summaries_fts (rowid, search_text, echo_source_id, cmp_id) VALUES (?,?,?,?)',
  );
  const insSeq = db.prepare(
    'INSERT INTO echo_summary_src_seqs (echo_source_id, cmp_id, ord, seq) VALUES (?,?,?,?)',
  );
  summaries.forEach((s, sIdx) => {
    const seqs = Array.isArray(s.srcSeqs) ? s.srcSeqs : [];
    const text = String(s.summary || '');
    const r = insSum.run(
      echoSourceId,
      s.cmpId,
      s.ord ?? sIdx,
      s.srcLine ?? (sIdx + 1),
      s.t || now,
      s.session || ('sess-' + echoSourceId),
      null,
      null,
      100,
      text.length,
      'test',
      'test',
      s.status || 'active',
      text,
      JSON.stringify({ summary: text }),
      seqs.length,
      sha256(text),
    );
    const built = buildSearchText(text);
    insSumFts.run(Number(r.lastInsertRowid), built.searchText, echoSourceId, s.cmpId);
    seqs.forEach((sq, ord) => insSeq.run(echoSourceId, s.cmpId, ord, sq));
  });
}

test('1. multi-source searchEcho(both) succeeds across different per-source generations and preserves fail-closed', async () => {
  const dir = makeTempDir('as-v450-multigen-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  try {
    seedEchoSource(store.db, {
      echoSourceId: 'echo-log-primary',
      namespace: 'log',
      generation: 3891,
      words: [{ seq: 10, text: '部署校验记录：主干日志里的核心配置已确认' }],
      summaries: [{ cmpId: 'cmp-log-1', summary: '部署校验摘要：三源对齐核查完成', srcSeqs: [10] }],
    });
    seedEchoSource(store.db, {
      echoSourceId: 'echo-v4-ab',
      namespace: 'v4log',
      generation: 111,
      words: [{ seq: 20, text: '部署校验记录：v4log 第二来源会话命中' }],
      summaries: [],
    });
    seedEchoSource(store.db, {
      echoSourceId: 'echo-v4-s',
      namespace: 'v4log',
      generation: 39,
      words: [{ seq: 30, text: '部署校验记录：v4log 第三来源实时增量命中' }],
      summaries: [{ cmpId: 'cmp-v4-1', summary: '部署校验增量摘要：实时增量确认', srcSeqs: [30] }],
    });

    // 默认 surface='both'、不带 sources/echoSourceId，多代 committed 源必须 ok:true 且双面出结果
    const multi = searchEcho(store.db, { terms: ['部署校验'] });
    assert.equal(multi.ok, true);
    assert.equal(multi.surface, 'both');
    assert.equal(multi.sharedGeneration, null);
    assert.deepEqual(multi.generationsBySource, {
      'echo-log-primary': 3891,
      'echo-v4-ab': 111,
      'echo-v4-s': 39,
    });
    assert.equal(multi.words.results.length, 3);
    assert.equal(multi.summaries.results.length, 2);

    // 单来源查询保留 sharedGeneration 数值
    const single = searchEcho(store.db, { terms: ['部署校验'], sources: ['echo-log-primary'] });
    assert.equal(single.ok, true);
    assert.equal(single.sharedGeneration, 3891);
    assert.deepEqual(single.generationsBySource, { 'echo-log-primary': 3891 });

    // Worker FTS 路径（soul_echo_search 默认入口）同样零报错返回 words + summaries
    const wRes = await queryFtsInWorker({ dbPath, query: '部署校验', limit: 20 });
    assert.equal(wRes.ok, true, JSON.stringify(wRes));
    assert.equal(wRes.surface, 'both');
    assert.equal(wRes.counts.words, 3);
    assert.equal(wRes.counts.summaries, 2);

    // fail-closed：显式指定未提交来源仍必须拒查
    store.db.prepare("UPDATE echo_index_sources SET state='pending' WHERE echo_source_id='echo-v4-s'").run();
    assert.throws(
      () => searchEcho(store.db, { terms: ['部署校验'], sources: ['echo-v4-s'] }),
      (err) => err && err.code === 'ECHO_SOURCE_NOT_COMMITTED',
    );
    store.db.prepare("UPDATE echo_index_sources SET state='committed' WHERE echo_source_id='echo-v4-s'").run();
  } finally {
    disposeFtsWorkerPool();
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('2. P0-A Chinese lexical expansion stays off by default, resists filler padding, and never evicts exact hits', async () => {
  const dir = makeTempDir('as-v450-p0a-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  const prevEnv = process.env.AGENT_SOUL_ECHO_LEXICAL_EXPAND;
  delete process.env.AGENT_SOUL_ECHO_LEXICAL_EXPAND;
  try {
    seedEchoSource(store.db, {
      echoSourceId: 'echo-lex-src',
      namespace: 'log',
      generation: 7,
      words: [
        { seq: 1, text: '蚂蚁项目小时候的记录和预算变化，含完整台账对照' },
        { seq: 2, text: '小时候记得很多往事和日常闲聊' },
        { seq: 3, text: '精确锚点问句：请问库里无蚂蚁的记录是否和小时候预算变化有关（原句1）' },
        { seq: 4, text: '精确锚点问句：请问库里无蚂蚁的记录是否和小时候预算变化有关（原句2）' },
      ],
    });

    const longQuery = '请问库里无蚂蚁的记录是否和小时候预算变化有关';

    // 默认关闭：仅返回 2 条精确子串命中，绝不触发放宽
    const offRes = searchEcho(store.db, { terms: [longQuery], surface: 'words', limit: 10 });
    assert.equal(offRes.ok, true);
    assert.equal(offRes.words.results.length, 2);
    assert.equal(offRes.words.lexicalExpansion, undefined);

    // 显式开启 lexicalExpand：原 2 条精确命中严格占前两位（绝不挤出或重排），追加真相关候选，拒绝凑数噪音
    const onRes = searchEcho(store.db, { terms: [longQuery], surface: 'words', limit: 10, lexicalExpand: true });
    assert.equal(onRes.ok, true);
    assert.equal(onRes.words.results.length, 3);
    assert.equal(onRes.words.results[0].seq, 3);
    assert.equal(onRes.words.results[1].seq, 4);
    assert.equal(onRes.words.results[2].seq, 1);
    assert.equal(onRes.words.results[2].lexicalExpanded, true);
    assert.ok(!onRes.words.results.some((r) => r.seq === 2), 'filler doc must be rejected');

    // limit=2 时槽位已满，放宽绝不挤出任何一条精确命中
    const tightRes = searchEcho(store.db, { terms: [longQuery], surface: 'words', limit: 2, lexicalExpand: true });
    assert.equal(tightRes.words.results.length, 2);
    assert.deepEqual(tightRes.words.results.map((r) => r.seq), [3, 4]);

    // 环境变量 AGENT_SOUL_ECHO_LEXICAL_EXPAND=1 在 hybrid 路径生效且可被 lexicalExpand:false 显式覆盖
    process.env.AGENT_SOUL_ECHO_LEXICAL_EXPAND = '1';
    const hybridOn = await echoHybridSearch(store.db, '请问星港档案库里无蚂蚁的记录是否和小时候预算变化有关', {
      enableVector: false,
      limit: 5,
    });
    assert.equal(hybridOn.channels.fts.lexicalExpansion?.enabled, true);

    const hybridForcedOff = await echoHybridSearch(store.db, '请问星港档案库里无蚂蚁的记录是否和小时候预算变化有关', {
      enableVector: false,
      lexicalExpand: false,
      limit: 5,
    });
    assert.equal(hybridForcedOff.channels.fts.lexicalExpansion, undefined);

    // 防凑数：无真实实体命中时即便开启开关也不凑数
    const noEntityRes = searchEcho(store.db, {
      terms: ['库里无海豚不能靠小时候凑过线'],
      surface: 'words',
      limit: 10,
      lexicalExpand: true,
    });
    assert.equal(noEntityRes.words.results.length, 0);
  } finally {
    if (prevEnv === undefined) delete process.env.AGENT_SOUL_ECHO_LEXICAL_EXPAND;
    else process.env.AGENT_SOUL_ECHO_LEXICAL_EXPAND = prevEnv;
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('3. P0-B anti-echo marker blocks re-ingestion, same-origin dedup adds zero votes, low confidence/margin returns null', () => {
  const dir = makeTempDir('as-v450-p0b-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  try {
    // 3a. 自动注入 ECHO 旁注带标记，防二次入库成用户断言，也防自回声召回
    const aside = formatReflexTailSection({
      stage: 'L1',
      verdict: 'high',
      ms: 8,
      confidence: 0.91,
      results: [
        { ptr: 'log:sess-1#seq=1', echoSourceId: 'src-a', score: 0.92, snippet: '港口网关默认监听 7310 端口。' },
      ],
    });
    assert.ok(aside);
    assert.equal(aside.echoAside, true);
    assert.equal(aside.autoInjected, true);
    assert.equal(aside.marker, ECHO_ASIDE_MARKER);
    assert.ok(aside.text.includes(ECHO_ASIDE_MARKER));
    assert.equal(isEchoAsideText(aside.text), true);
    assert.equal(isSelfEchoMemory({ ptr: 'log:sess-2#seq=9', snippet: aside.text }, '港口端口'), true);

    // 禁止二次入库为 mo_ledger 断言
    assert.throws(
      () => store.appendLedger({ type: 'fact', text: aside.text }, { sessionId: '123e4567-e89b-12d3-a456-426614174000' }),
      (err) => err && err.code === 'INVALID_INPUT',
    );

    // 禁止二次入库为 frame_index 用户帧
    const ingestRes = store.ingest({
      source: { sourceId: 'v4-local', kind: 'v4-session', namespace: 'v4log', authority: 'mirror', rawPath: path.join(dir, 'sessions') },
      session: { sessionId: 's_aside_test' },
      frame: { seq: 1, frameOrdinal: 0, rawPath: path.join(dir, 'sessions', 's_aside_test', 'frames.jsonl'), type: 'user', text: aside.text },
    });
    assert.equal(ingestRes.status, 'skipped');
    assert.equal(ingestRes.skipped, true);
    assert.equal(store.countFrames({}), 0);

    // 3b. 同出处副本按源去重不增票；不同来源保持独立
    const body = '核心网关启动前必须校验端口占用与签名证书状态。';
    const intent = classifyQueryIntent('核心网关端口校验');
    const dupInput = [
      { key: 'w:src-1:1', echoSourceId: 'src-1', ptr: 'log:s1#seq=1', text: body, channelScore: 2.0 },
      { key: 'w:src-1:2', echoSourceId: 'src-1', ptr: 'log:s1#seq=2', text: body, channelScore: 2.0 },
      { key: 'w:src-2:1', echoSourceId: 'src-2', ptr: 'log:s1#seq=1', text: body, channelScore: 2.0 },
    ];
    const deduped = dedupeSameOriginCandidates(dupInput);
    assert.equal(deduped.length, 2, 'same-source copy collapses; distinct source remains');

    const fusedSingle = fuseHybridCandidates({
      ftsItems: [dupInput[0]],
      intent,
      query: '核心网关端口校验',
      adaptiveFusion: false,
      disableDirectedInheritance: true,
    });
    const fusedWithDup = fuseHybridCandidates({
      ftsItems: [dupInput[0], dupInput[1]],
      intent,
      query: '核心网关端口校验',
      adaptiveFusion: false,
      disableDirectedInheritance: true,
    });
    assert.equal(fusedWithDup.length, 1);
    assert.equal(fusedWithDup[0].score, fusedSingle[0].score, 'duplicate copy from same source must not add votes');

    // 3c. 自然联想/旁注置信度不足或 Top-2 分差过近返回 null
    assert.equal(
      selectNaturalAside({
        stage: 'L1',
        verdict: 'high',
        confidence: 0.45,
        results: [{ ptr: 'log:s1#seq=1', echoSourceId: 'src-1', score: 0.9, snippet: body }],
      }),
      null,
      'low confidence must return null',
    );
    assert.equal(
      selectNaturalAside({
        stage: 'L1',
        verdict: 'high',
        confidence: 0.85,
        results: [
          { ptr: 'log:s1#seq=1', echoSourceId: 'src-1', score: 0.81, snippet: '候选一：方案定为周五上午发布。' },
          { ptr: 'log:s2#seq=2', echoSourceId: 'src-2', score: 0.80, snippet: '候选二：方案定为周六下午发布。' },
        ],
      }),
      null,
      'narrow top-2 score margin must return null',
    );
    assert.equal(
      selectNaturalAside({
        stage: 'L1',
        verdict: 'ambiguous',
        confidence: 0.85,
        results: [{ ptr: 'log:s1#seq=1', echoSourceId: 'src-1', score: 0.9, snippet: body }],
      }),
      null,
      'ambiguous verdict must return null for natural aside',
    );
    const strongAside = selectNaturalAside({
      stage: 'L1',
      verdict: 'high',
      confidence: 0.88,
      results: [
        { ptr: 'log:s1#seq=1', echoSourceId: 'src-1', score: 0.92, snippet: body },
        { ptr: 'log:s2#seq=2', echoSourceId: 'src-2', score: 0.50, snippet: '次相关背景说明文本。' },
      ],
    });
    assert.ok(strongAside && strongAside.echoAside === true && strongAside.text.includes(ECHO_ASIDE_MARKER));

    // 3d. L1 主路径正常 RRF 高置信结果（1/61 vs 1/62 相对分差 1.61%）绝不被 formatReflexTailSection 误杀，
    //     而自然联想 selectNaturalAside 仍严格返 null。
    const rrfRecall = {
      stage: 'L1',
      verdict: 'high',
      confidence: 0.92,
      ms: 5,
      results: [
        { ptr: 'log:s1#seq=1', echoSourceId: 'src-1', score: 1 / 61, snippet: '主路径 RRF 第一条高置信命中。' },
        { ptr: 'log:s1#seq=2', echoSourceId: 'src-1', score: 1 / 62, snippet: '主路径 RRF 第二条高置信命中。' },
      ],
    };
    const rrfTail = formatReflexTailSection(rrfRecall);
    assert.ok(rrfTail && rrfTail.text.includes('主路径 RRF 第一条高置信命中'), 'default L1 high-confidence RRF must not be dropped');
    assert.equal(selectNaturalAside(rrfRecall), null, 'selectNaturalAside must still return null on 1/61 vs 1/62 narrow margin');
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('4. P1-A read-only MCP soul_echo_topic_card projects authorized mo_ledger with conflicts preserved', async () => {
  assert.ok(ECHO_TOOL_NAMES.includes('soul_echo_topic_card'));
  assert.ok(TOOLS.some((t) => t.name === 'soul_echo_topic_card'));

  const dir = makeTempDir('as-v450-topic-card-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  const prevMetaEnv = process.env.AGENT_SOUL_META_DB;
  try {
    const sid = '123e4567-e89b-12d3-a456-426614174000';
    const rActive = store.appendLedger({ type: 'fact', text: '监听端口: 7310', ref: 'v4log:s_cfg#seq=1', t: '2026-12-20T01:00:00.000Z' }, { sessionId: sid });
    const rProp = store.appendLedger({ type: 'fact', text: '拟启用双层缓存: 待灰度确认', ref: 'v4log:s_cfg#seq=2', t: '2026-12-20T02:00:00.000Z' }, { sessionId: sid });
    const rWithdrawn = store.appendLedger({ type: 'shelved', text: '旧方案: 暂停旧索引迁移', ref: 'v4log:s_cfg#seq=3', t: '2026-12-20T03:00:00.000Z' }, { sessionId: sid });
    const rUnres = store.appendLedger({ type: 'fact', text: '待定排期: 尚未拍板', ref: 'v4log:s_cfg#seq=4', t: '2026-12-20T03:30:00.000Z' }, { sessionId: sid });
    const rC1 = store.appendLedger({ type: 'fact', text: '发布窗口: 周五 20:00', ref: 'v4log:s_rel#seq=1', t: '2026-12-20T04:00:00.000Z' }, { sessionId: sid });
    const rC2 = store.appendLedger({ type: 'fact', text: '发布窗口: 周六 10:00', ref: 'v4log:s_rel#seq=2', t: '2026-12-20T05:00:00.000Z' }, { sessionId: sid });
    const rPrivate = store.appendLedger({ type: 'fact', text: '私密备注: 仅本人可见内容', ref: 'v4log:s_priv#seq=1', t: '2026-12-20T06:00:00.000Z' }, { sessionId: sid });

    store.db.exec('CREATE TABLE IF NOT EXISTS mo_ledger_visibility (row_id INTEGER PRIMARY KEY, audience TEXT NOT NULL DEFAULT \'self\', scene TEXT NOT NULL DEFAULT \'direct\')');
    const insVis = store.db.prepare('INSERT OR REPLACE INTO mo_ledger_visibility (row_id, audience, scene) VALUES (?,?,?)');
    for (const r of [rActive, rProp, rWithdrawn, rUnres, rC1, rC2]) insVis.run(r.rowId, 'public', 'direct');
    insVis.run(rPrivate.rowId, 'self', 'direct');

    process.env.AGENT_SOUL_META_DB = dbPath;
    closeEchoReaders();

    // 未授权 fail-closed
    const denied = JSON.parse(await callTool('soul_echo_topic_card', { authorized: false }));
    assert.equal(denied.ok, false);
    assert.equal(denied.code, 'AUTH_REQUIRED');

    // 授权读取全量投影：含 active / proposed / withdrawn / unresolved / conflict + 门牌指针，冲突绝不按时间强裁
    const card = JSON.parse(await callTool('soul_echo_topic_card', {}));
    assert.equal(card.ok, true);
    assert.equal(card.source, 'mo_ledger');
    assert.equal(card.readOnly, true);

    const byTopic = new Map(card.items.map((x) => [x.topic, x]));
    assert.equal(byTopic.get('监听端口')?.state, 'active');
    assert.ok(byTopic.get('监听端口')?.pointers.includes('v4log:s_cfg#seq=1'));
    assert.ok(byTopic.get('监听端口')?.pointers.includes('墨:' + rActive.rowId));

    assert.equal(byTopic.get('拟启用双层缓存')?.state, 'proposed');
    assert.equal(byTopic.get('旧方案')?.state, 'withdrawn');
    assert.equal(byTopic.get('待定排期')?.state, 'conflict');
    assert.equal(byTopic.get('待定排期')?.byStatus.unresolved.length, 1);
    assert.equal(byTopic.get('发布窗口')?.state, 'conflict');
    assert.deepEqual(byTopic.get('发布窗口')?.values.sort(), ['周五 20:00', '周六 10:00'].sort());
    assert.ok(byTopic.get('发布窗口')?.pointers.includes('v4log:s_rel#seq=1'));
    assert.ok(byTopic.get('发布窗口')?.pointers.includes('v4log:s_rel#seq=2'));

    // 按非 owner public viewer 裁决时，自动隐藏 audience='self' 的私密主题
    const publicCard = JSON.parse(await callTool('soul_echo_topic_card', {
      viewer: { role: 'public', scene: 'direct' },
    }));
    assert.equal(publicCard.ok, true);
    assert.ok(!publicCard.items.some((x) => x.topic === '私密备注'));
    assert.ok(publicCard.items.some((x) => x.topic === '监听端口'));

    // 安全防提权：ctx.authorized===false 不可被 args.authorized=true 绕过
    const bypassAuth = JSON.parse(await callTool('soul_echo_topic_card', { authorized: true }, { authorized: false }));
    assert.equal(bypassAuth.ok, false);
    assert.equal(bypassAuth.code, 'AUTH_REQUIRED');

    // 安全防提权：服务端受限 ctx.viewer 永远优先于 args.viewer={role:'owner'}
    const escalateViewer = JSON.parse(await callTool(
      'soul_echo_topic_card',
      { viewer: { role: 'owner', scene: 'direct' } },
      { viewer: { role: 'public', scene: 'direct' } },
    ));
    assert.equal(escalateViewer.ok, true);
    assert.ok(!escalateViewer.items.some((x) => x.topic === '私密备注'), 'args.viewer must never override ctx.viewer');

    // 最新窗口分页：limit=2 应覆盖最新插入的行而不是截断丢弃最新行
    const latestWindow = JSON.parse(await callTool('soul_echo_topic_card', { limit: 2 }));
    assert.equal(latestWindow.ok, true);
    assert.ok(latestWindow.items.some((x) => x.topic === '私密备注'), 'limit must take latest rows instead of dropping newest');
  } finally {
    closeEchoReaders();
    if (prevMetaEnv === undefined) delete process.env.AGENT_SOUL_META_DB;
    else process.env.AGENT_SOUL_META_DB = prevMetaEnv;
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('5. P1-B outbox classifies spoken vs attempt receipts and excludes attempts from default projection & fusion', async () => {
  let step = 0;
  const outbox = createOutbox({
    mode: 'onebot-http',
    baseUrl: 'http://127.0.0.1:5700',
    register: false,
    fetchImpl: async () => {
      step += 1;
      if (step === 1) {
        return { ok: true, status: 200, text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: { message_id: 9001 } }) };
      }
      if (step === 2) {
        return { ok: false, status: 500, text: async () => JSON.stringify({ status: 'failed', retcode: 500, wording: 'gateway down' }) };
      }
      if (step === 3) {
        const err = new Error('request timed out');
        err.code = 'ETIMEDOUT';
        throw err;
      }
      return { ok: true, status: 200, text: async () => JSON.stringify({ status: 'ok', retcode: 0, data: {} }) };
    },
  });

  try {
    const rSpoken = await outbox.send('group:90000001', '已送达的一手话语');
    assert.equal(rSpoken.ok, true);
    assert.equal(rSpoken.messageId, 9001);
    assert.equal(rSpoken.speechState, 'spoken');
    assert.equal(rSpoken.searchableByDefault, true);

    const rFailed = await outbox.send('group:90000001', '失败草稿不应进默认话语');
    assert.equal(rFailed.ok, false);
    assert.equal(rFailed.speechState, 'attempt');
    assert.equal(rFailed.searchableByDefault, false);

    const rUnc = await outbox.send('group:90000001', '超时未确认不应进默认话语');
    assert.equal(rUnc.ok, false);
    assert.equal(rUnc.unconfirmed, true);
    assert.equal(rUnc.speechState, 'attempt');
    assert.equal(rUnc.searchableByDefault, false);

    const rNoMid = await outbox.send('group:90000001', '缺 message_id 不算 spoken');
    assert.equal(rNoMid.ok, true);
    assert.equal(rNoMid.messageId, null);
    assert.equal(rNoMid.speechState, 'attempt');
    assert.equal(rNoMid.searchableByDefault, false);

    const v = outbox.view(20);
    assert.equal(v.recent.length, 4);
    assert.equal(v.spoken.length, 1);
    assert.equal(v.spoken[0].messageId, 9001);
    assert.equal(v.spoken[0].speechState, 'spoken');
    assert.equal(v.stats.spoken, 1);
    assert.equal(v.stats.attempts, 3);

    const defaultProj = outbox.projectUtterances();
    assert.equal(defaultProj.length, 1);
    assert.equal(defaultProj[0].messageId, 9001);
    assert.equal(outbox.projectUtterances({ includeAttempts: true }).length, 4);
    assert.equal(filterSpokenByDefault(v.recent).length, 1);

    // 人工核对 unconfirmed -> confirmed 后，recent/view().spoken/stats.spoken 同步一致且重复核对不重复计数
    const recRes = outbox.reconcileUnconfirmed(rUnc.unconfirmedId, { resolution: 'confirmed', messageId: 9002 });
    assert.equal(recRes.ok, true);
    const vAfter = outbox.view(20);
    assert.equal(vAfter.spoken.length, 2);
    assert.ok(vAfter.spoken.some((x) => x.messageId === 9002 && x.speechState === 'spoken'));
    assert.equal(vAfter.stats.spoken, 2);
    assert.equal(vAfter.stats.attempts, 2);
    assert.equal(outbox.projectUtterances().length, 2);
    outbox.reconcileUnconfirmed(rUnc.unconfirmedId, { resolution: 'confirmed', messageId: 9002 });
    assert.equal(outbox.stats().spoken, 2, 're-reconciling must not double-count spoken');

    // 确认 filterSpokenByDefault 直接对更新后的 recent 生效且 hybrid fusion 默认排除 attempt
    assert.equal(filterSpokenByDefault(vAfter.recent).length, 2);
    const intent = classifyQueryIntent('已送达话语');
    const fusedDefault = fuseHybridCandidates({
      ftsItems: [
        { key: 'out:1', echoSourceId: 'outbox', ptr: 'v4log:ob#seq=1', text: '已送达话语确认版本', delivery: rSpoken.delivery, channelScore: 2 },
        { key: 'out:2', echoSourceId: 'outbox', ptr: 'v4log:ob#seq=2', text: '已送达话语失败草稿', delivery: rFailed.delivery, channelScore: 3 },
      ],
      intent,
      query: '已送达话语',
      adaptiveFusion: false,
      disableDirectedInheritance: true,
    });
    assert.equal(fusedDefault.length, 1);
    assert.equal(fusedDefault[0].key, 'out:1');
    assert.equal(classifyExternalDelivery(rSpoken.delivery).state, 'spoken');
    assert.equal(classifyExternalDelivery(rFailed.delivery).state, 'attempt');
  } finally {
    outbox.close();
  }
});

test('6. Issue #38 store.echoOpen v4log fallback resolves unindexed frames safely & Issue #33 echo-vectorize unified', () => {
  const dir = makeTempDir('as-v450-i38-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const sessionsDir = path.join(dir, 'sessions');
  const sessDir = path.join(sessionsDir, 's_v4_only_01');
  fs.mkdirSync(sessDir, { recursive: true });
  fs.writeFileSync(
    path.join(sessDir, 'frames.jsonl'),
    [
      JSON.stringify({ type: 'session', cwd: '/synthetic/workspace', seq: 0, t: '2026-12-20T10:00:00.000Z' }),
      JSON.stringify({ type: 'user', seq: 1, t: '2026-12-20T10:01:00.000Z', text: '上一帧上下文' }),
      JSON.stringify({ type: 'assistant', seq: 2, t: '2026-12-20T10:02:00.000Z', text: 'Issue #38 回退原文：尚未导入 echo_words 的 v4 帧' }),
      JSON.stringify({ type: 'user', seq: 3, t: '2026-12-20T10:03:00.000Z', text: '下一帧上下文' }),
    ].join('\n') + '\n',
    'utf8',
  );

  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  try {
    // 规范门牌 v4log:<sid>#seq=<n> 未入 echo_words 时不再 404
    const opened = store.echoOpen('v4log:s_v4_only_01#seq=2', { sessionsDir, contextRadius: 1 });
    assert.equal(opened.status, 'ok');
    assert.equal(opened.namespace, 'v4log');
    assert.equal(opened.fallback, 'session_store');
    assert.equal(opened.word.text, 'Issue #38 回退原文：尚未导入 echo_words 的 v4 帧');
    assert.equal(opened.context.before.length, 1);
    assert.equal(opened.context.after.length, 1);

    // 简写门牌 v4log:<sid>:<n> 同样正常回退
    const shortOpened = store.echoOpen('v4log:s_v4_only_01:2', { sessionsDir });
    assert.equal(shortOpened.status, 'ok');
    assert.equal(shortOpened.ptr, 'v4log:s_v4_only_01#seq=2');

    // log: 命名空间绝不借本地 v4 SessionStore 冒充
    assert.throws(
      () => store.echoOpen('log:s_v4_only_01#seq=2', { sessionsDir }),
      (err) => err && err.code === 'ECHO_PTR_NOT_FOUND',
    );

    // 路径穿越严禁放行
    assert.throws(
      () => store.echoOpen('v4log:../outside#seq=1', { sessionsDir }),
      (err) => err && err.code === 'ECHO_PTR_MALFORMED',
    );

    // Issue #33: tools/echo-vectorize.mjs 无写死 <RepoRoot> 占位、统一生产护栏与 spec
    const vecSrc = fs.readFileSync(new URL('../tools/echo-vectorize.mjs', import.meta.url), 'utf8');
    assert.ok(!vecSrc.includes('<RepoRoot>'), 'must not retain hardcoded <RepoRoot> placeholders');
    assert.match(DEPRECATED_NOTICE, /echo-vectorize-production\.mjs/);
    const refused = resolveVectorizeCliOptions(['--db=/synthetic/prod/meta.sqlite'], {});
    assert.equal(refused.allowedTarget, false);
    const allowedTmp = resolveVectorizeCliOptions([path.join(os.tmpdir(), 'copy-meta.sqlite')], {});
    assert.equal(allowedTmp.allowedTarget, true);
    const allowedProd = resolveVectorizeCliOptions(['--db=/synthetic/prod/meta.sqlite', '--yes-production'], {});
    assert.equal(allowedProd.allowedTarget, true);
    const spec = buildUnifiedVectorSpec({
      modelId: 'BAAI/bge-small-zh-v1.5',
      modelRevision: 'local',
      modelSha256: 'a'.repeat(64),
      tokenizerSha256: 'b'.repeat(64),
      configSha256: 'c'.repeat(64),
      queryPrefix: 'q:',
      documentPrefix: '',
      maxInputChars: 1000,
      truncation: 'slice',
      pooling: 'mean',
      dtype: 'q8',
      normalized: true,
      dimension: 512,
    });
    assert.equal(JSON.parse(spec.preprocessSpec).skipInjected, true);
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('7. Real recall rows adapt to STN order/lag, demand, and causalBounds (sidecar + MCP)', async () => {
  const rows = Object.freeze([
    Object.freeze({
      ptr: 'v4log:sess-alpha#seq=10',
      text: '先执行数据库迁移脚本',
      ts: 1766200000000, // ms timestamp -> 1766200000 s
      sourceId: 'native-v4',
      sessionId: 'sess-alpha',
      score: 0.91,
    }),
    Object.freeze({
      ptr: 'v4log:sess-alpha#seq=14',
      text: '迁移完成后重启网关服务',
      ts: '2025-12-20T03:09:40.000Z', // 1766200180 s (+180s)
      sourceId: 'native-v4',
      sessionId: 'sess-alpha',
      score: 0.87,
    }),
    Object.freeze({
      ptr: 'log:ext-beta#seq=3',
      text: '另一数据源未校准时钟的外部记录',
      t: 1766200500,
      echoSourceId: 'external-log',
      session: 'sess-beta',
      score: 0.72,
    }),
  ]);
  const frozenBefore = JSON.stringify(rows);

  const diag = diagnoseEventSidecar(rows, [], {
    question: '为什么网关重启发生在数据库迁移之后？',
    causalCounts: {
      exposures: [0, 1],
      results: [0, 1],
      allowed: [[true, false], [false, true]],
    },
  });
  assert.equal(JSON.stringify(rows), frozenBefore, 'sidecar must preserve recall rows byte-for-byte');
  assert.equal(diag.scope, 'feasible');
  assert.equal(diag.readOnly, true);
  assert.equal(diag.affectsRecall, false);
  assert.ok(diag.demand && typeof diag.demand === 'object', 'demand must be compiled when question is supplied');

  const sameClockPair = diag.annotations.find(
    (a) => a.left === 'v4log:sess-alpha#seq=10' && a.right === 'v4log:sess-alpha#seq=14',
  );
  assert.ok(sameClockPair, 'same-source pair annotation must exist');
  assert.equal(sameClockPair.order, 'before');
  assert.deepEqual(sameClockPair.lag, [180, 180]);
  assert.equal(sameClockPair.sameEpisode, true);

  const crossClockPair = diag.annotations.find(
    (a) => a.left === 'v4log:sess-alpha#seq=10' && a.right === 'log:ext-beta#seq=3',
  );
  assert.ok(crossClockPair, 'cross-source pair annotation must exist');
  assert.equal(crossClockPair.order, 'unresolved', 'uncalibrated distinct sources must stay unresolved');
  assert.deepEqual(crossClockPair.lag, [null, null]);
  assert.equal(crossClockPair.sameEpisode, false);

  // causalBounds: exact sharp bounds & null vs 0 distinction & no-feasible-linkage alarm
  assert.equal(diag.causalBounds.state, 'partial');
  assert.deepEqual(diag.causalBounds.range, [0, 1]);
  assert.equal(diag.causalBounds.lower, 0);
  assert.equal(diag.causalBounds.upper, 1);

  const missingVsZero = diagnoseEventSidecar([], [], {
    causalCounts: { n00: 1, n11: 0, n1Missing: 1 },
  });
  assert.equal(missingVsZero.causalBounds.state, 'partial');
  assert.deepEqual(missingVsZero.causalBounds.range, [-0.5, 1]);

  const zeroObserved = diagnoseEventSidecar([], [], {
    causalCounts: { n00: 1, n10: 1 },
  });
  assert.deepEqual(zeroObserved.causalBounds.range, [-0.5, 0.5]);

  const impossible = diagnoseEventSidecar([], [], {
    causalCounts: {
      exposures: [0, 1],
      results: [0, 1],
      allowed: [[true, false], [true, false]],
    },
  });
  assert.equal(impossible.causalBounds.state, 'no-feasible-linkage');

  // P1-1 regression: unclocked recorded_ts rows must NEVER bind to certified reference clock n
  const unclockedDiag = diagnoseEventSidecar([
    { ptr: 'unclocked:1', ts: 1766200000, text: '无来源时钟记录 1' },
    { ptr: 'unclocked:2', ts: 1766200500, text: '无来源时钟记录 2' },
    { id: 'cert-ref', occurred: [1766200100, 1766200100], timeBasis: 'certified' },
  ]);
  assert.equal(unclockedDiag.scope, 'feasible');
  const unclockedPair = unclockedDiag.annotations.find(
    (a) => a.left === 'unclocked:1' && a.right === 'unclocked:2',
  );
  assert.ok(unclockedPair);
  assert.equal(unclockedPair.order, 'unresolved', 'unclocked recorded_ts pair must remain unresolved');
  assert.deepEqual(unclockedPair.lag, [null, null]);
  const unclockedVsCert = unclockedDiag.annotations.find(
    (a) => a.left === 'unclocked:1' && a.right === 'cert-ref',
  );
  assert.ok(unclockedVsCert);
  assert.equal(unclockedVsCert.order, 'unresolved', 'unclocked recorded_ts must not align with certified clock n');
  assert.deepEqual(unclockedVsCert.lag, [null, null]);

  // Explicit occurred/clock/episode take precedence over ts/sourceId/sessionId
  const explicitDiag = diagnoseEventSidecar([
    { id: 'e1', occurred: [10, 10], timeBasis: 'certified', clock: 'clkA', ts: 999999, sourceId: 'other' },
    { id: 'e2', occurred: [25, 25], timeBasis: 'certified', clock: 'clkA', ts: 100, sourceId: 'diff' },
  ]);
  assert.equal(explicitDiag.annotations[0].order, 'before');
  assert.deepEqual(explicitDiag.annotations[0].lag, [15, 15]);

  // MCP soul_echo_event_diagnose forwards question + causalCounts
  const mcpRaw = await callTool('soul_echo_event_diagnose', {
    mentions: rows.slice(0, 2),
    question: '哪一步先发生？',
    causalCounts: { exposures: [0, 1], results: [0, 1], allowed: [[true, false], [false, true]] },
  });
  const mcpRes = JSON.parse(mcpRaw);
  assert.equal(mcpRes.scope, 'feasible');
  assert.equal(mcpRes.annotations[0].order, 'before');
  assert.deepEqual(mcpRes.annotations[0].lag, [180, 180]);
  assert.ok(mcpRes.demand);
  assert.equal(mcpRes.causalBounds.state, 'partial');
  assert.deepEqual(mcpRes.causalBounds.range, [0, 1]);
});

test('8. AgentLoop wires eventDiagnostics, selectNaturalAside gating, and 3-stage last-turn receipt', async () => {
  const dir = makeTempDir('as-v450-loop-');
  clearLastTurnEchoReceipt();
  try {
    assert.deepEqual(getLastTurnEchoReceipt(), { available: false, reason: 'no_turn_recorded' });

    const store = new SessionStore(path.join(dir, 'sessions'));
    const created = store.create({ cwd: dir, title: 'v450-loop-test' });
    const sid = typeof created === 'string' ? created : created.id;
    const recallRows = [
      {
        ptr: 'v4log:s_hist#seq=11',
        echoSourceId: 'native-v4',
        sessionId: 's_hist',
        ts: 1766201000,
        score: 0.92,
        snippet: '港口网关默认运行在 7310 端口，并启用回环校验。',
      },
      {
        ptr: 'v4log:s_hist#seq=19',
        echoSourceId: 'native-v4',
        sessionId: 's_hist',
        ts: 1766201120,
        score: 0.61,
        snippet: '后续补充：回环校验覆盖管理接口与虚拟化控制面。',
      },
    ];
    const diagPayload = eventDiagnosticsForRecall({ results: recallRows }, [], { question: '端口和回环校验先后顺序？' });

    const llm = {
      protocol: 'openai',
      provider: 'mock',
      model: 'test-model',
      maxTokens: 4096,
      ready: () => true,
      async chatRetry() {
        return { text: '根据历史记录，港口网关默认运行在 7310 端口并启用了回环校验。', toolCalls: [] };
      },
    };
    const loop = new AgentLoop({
      store,
      llm,
      tools: [],
      config: { dataDir: dir, workspace: dir, huanqi: { processGuard: false }, persona: { files: [] }, context: { maxTokens: 80000 } },
    });
    loop.__echoKernel = {
      async recall({ query }) {
        return {
          ok: true,
          traceId: 'trace-v450-1',
          stage: 'L1',
          verdict: 'high',
          confidence: 0.89,
          abstained: false,
          results: recallRows,
          ...eventDiagnosticsForRecall({ results: recallRows }, [], { question: query }),
          trace: { traceId: 'trace-v450-1', stage: 'L1', returnedCount: 2 },
          ms: 7,
        };
      },
      observeOutcome({ traceId }) {
        return {
          ok: true,
          observed: true,
          traceId,
          observations: [{ id: 'v4log:s_hist#seq=11', source: 'cited' }],
          shifts: [],
        };
      },
    };

    store.append(sid, FRAME.USER, { text: '端口和回环校验先后顺序是什么？' });
    const res = await loop.turn(sid, () => {});
    assert.ok(res && typeof res.text === 'string' && res.text.includes('7310'));

    const receipt = getLastTurnEchoReceipt();
    assert.equal(receipt.available, true);
    assert.equal(receipt.sessionId, sid);
    assert.equal(receipt.recallStage, 'L1');
    assert.equal(receipt.retrieved.length, 2);
    assert.ok(receipt.injected.length >= 1);
    assert.equal(receipt.cited.length, 1);
    assert.equal(receipt.cited[0].ptr, 'v4log:s_hist#seq=11');
    assert.ok(receipt.eventDiagnostics && receipt.eventDiagnostics.scope === 'feasible');
    assert.equal(receipt.eventDiagnostics.annotations[0].order, 'before');
    assert.deepEqual(receipt.eventDiagnostics.annotations[0].lag, [120, 120]);
    assert.ok(receipt.eventDiagnostics.demand);
    assert.equal(diagPayload.eventDiagnostics.scope, 'feasible');

    // Natural aside gating in AgentLoop: narrow top-2 margin suppresses injection
    let capturedTail = '';
    const asideLoop = new AgentLoop({
      store,
      llm: {
        protocol: 'openai',
        provider: 'mock',
        model: 'test-model',
        maxTokens: 4096,
        ready: () => true,
        async chatRetry(_msgs, _specs, _onDelta, _maxAttempts, callOpts) {
          capturedTail = String(callOpts?.runtimeTail?.text || callOpts?.runtimeTail || '');
          return { text: '好的，继续当前任务。', toolCalls: [] };
        },
      },
      tools: [],
      config: { dataDir: dir, workspace: dir, huanqi: { processGuard: false }, persona: { files: [] }, context: { maxTokens: 80000 } },
    });
    asideLoop.__echoKernel = {
      async recall() {
        return {
          ok: true,
          traceId: 'trace-v450-aside-narrow',
          stage: 'L1',
          verdict: 'high',
          naturalAside: true,
          confidence: 0.85,
          abstained: false,
          results: [
            { ptr: 'log:a#seq=1', echoSourceId: 's1', score: 0.81, snippet: '候选一：方案 A。' },
            { ptr: 'log:a#seq=2', echoSourceId: 's2', score: 0.80, snippet: '候选二：方案 B。' },
          ],
          ms: 4,
        };
      },
    };
    store.append(sid, FRAME.USER, { text: '随便聊聊今天的安排' });
    await asideLoop.turn(sid, () => {}, { naturalAside: true });
    assert.equal(capturedTail.includes(ECHO_ASIDE_MARKER), false, 'narrow-margin naturalAside must return null and inject nothing');
    assert.equal(getLastTurnEchoReceipt().asideSelected, false);

    // Receipt sanitization strips secrets and unauthorized rows
    const sanitized = recordLastTurnEchoReceipt({
      turnId: 't-sec',
      sessionId: 's-sec',
      query: 'check Bearer secretTokenValue1234567890',
      retrieved: [
        { ptr: 'v4log:s#seq=1', allowed: false, snippet: 'SECRET_MUST_NOT_APPEAR' },
        { ptr: 'v4log:s#seq=2', allowed: true, snippet: 'ok Bearer anotherSecretToken987654321' },
      ],
      injected: [],
      cited: [],
    });
    assert.equal(sanitized.retrieved.length, 1);
    assert.equal(JSON.stringify(sanitized).includes('SECRET_MUST_NOT_APPEAR'), false);
    assert.equal(JSON.stringify(sanitized).includes('secretTokenValue1234567890'), false);
    assert.equal(JSON.stringify(sanitized).includes('anotherSecretToken987654321'), false);
  } finally {
    clearLastTurnEchoReceipt();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('9. Live HTTP server exposes ECHO 4.5 endpoints, Soul VM /api/vms/* (auth+readonly), and Harness /api/harness/projects', async () => {
  const dir = makeTempDir('as-v450-http-');
  const prevReadonly = process.env.AGENT_SOUL_READONLY;
  delete process.env.AGENT_SOUL_READONLY;
  clearLastTurnEchoReceipt();

  const metaDbPath = path.join(dir, 'meta.sqlite');
  const metaStore = openMetaStore({ path: metaDbPath, mode: 'readwrite', migrateOnOpen: true });
  metaStore.db.prepare(
    'INSERT INTO mo_ledger (t, type, text, by, ref) VALUES (?, ?, ?, ?, ?)',
  ).run('2026-12-20T09:00:00Z', 'fact', '发布窗口：周五上午 10:00', 'user', 'v4log:s_http#seq=1');
  metaStore.db.prepare(
    'INSERT INTO mo_ledger (t, type, text, by, ref) VALUES (?, ?, ?, ?, ?)',
  ).run('2026-12-21T09:00:00Z', 'fact', '发布窗口：周六下午 14:00', 'user', 'v4log:s_http#seq=2');
  metaStore.close();

  const sessionStore = new SessionStore(path.join(dir, 'sessions'));
  const srv = createServer({
    store: sessionStore,
    config: { dataDir: dir, workspace: dir, quiet: true, host: '127.0.0.1', port: 0 },
  });

  await new Promise((resolve) => srv.listen(0, '127.0.0.1', resolve));
  const { port } = srv.address();
  const base = `http://127.0.0.1:${port}`;

  try {
    const token = fs.readFileSync(path.join(dir, 'token.txt'), 'utf8').trim();
    assert.ok(token.length >= 24);
    const authHeaders = { 'X-Soul-Token': token };
    // 9a. GET /api/echo/last-turn-receipt (auth gate + empty state + populated state)
    const rUnauth = await fetch(`${base}/api/echo/last-turn-receipt`);
    assert.equal(rUnauth.status, 401);

    const rEmpty = await fetch(`${base}/api/echo/last-turn-receipt`, { headers: authHeaders });
    assert.equal(rEmpty.status, 200);
    const jEmpty = await rEmpty.json();
    assert.equal(jEmpty.ok, true);
    assert.equal(jEmpty.available, false);
    assert.equal(jEmpty.reason, 'no_turn_recorded');

    recordLastTurnEchoReceipt({
      turnId: 'turn-http-1',
      sessionId: 's_http',
      query: '检查港口发布窗口',
      retrieved: [{ ptr: 'v4log:s_http#seq=1', sourceId: 'native-v4', score: 0.9, snippet: '发布窗口：周五上午 10:00' }],
      injected: [{ ptr: 'v4log:s_http#seq=1', sourceId: 'native-v4', body: true }],
      cited: [{ ptr: 'v4log:s_http#seq=1', sourceId: 'native-v4', snippet: '发布窗口：周五上午 10:00' }],
      eventDiagnostics: diagnoseEventSidecar([
        { ptr: 'v4log:s_http#seq=1', ts: 1766200000, sourceId: 'native-v4', sessionId: 's_http' },
        { ptr: 'v4log:s_http#seq=2', ts: 1766200600, sourceId: 'native-v4', sessionId: 's_http' },
      ], [], { question: '哪条先记录？' }),
      recallStage: 'L1',
      ms: 6,
    });
    const rPop = await fetch(`${base}/api/echo/last-turn-receipt`, { headers: authHeaders });
    assert.equal(rPop.status, 200);
    const jPop = await rPop.json();
    assert.equal(jPop.ok, true);
    assert.equal(jPop.available, true);
    assert.equal(jPop.turnId, 'turn-http-1');
    assert.equal(jPop.retrieved.length, 1);
    assert.equal(jPop.injected.length, 1);
    assert.equal(jPop.cited.length, 1);
    assert.equal(jPop.eventDiagnostics.annotations[0].order, 'before');
    assert.deepEqual(jPop.eventDiagnostics.annotations[0].lag, [600, 600]);

    // 9b. POST /api/echo/event-diagnose (auth gate + live diagnostics + causalBounds)
    const rDiagUnauth = await fetch(`${base}/api/echo/event-diagnose`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ mentions: [] }),
    });
    assert.equal(rDiagUnauth.status, 401);

    const rDiag = await fetch(`${base}/api/echo/event-diagnose`, {
      method: 'POST',
      headers: { ...authHeaders, 'Content-Type': 'application/json' },
      body: JSON.stringify({
        mentions: [
          { ptr: 'v4log:s_http#seq=1', ts: 1766200000, sourceId: 'native-v4', sessionId: 's_http' },
          { ptr: 'v4log:s_http#seq=2', ts: 1766200300, sourceId: 'native-v4', sessionId: 's_http' },
        ],
        question: '为什么网关重启发生在数据库迁移之后？',
        causalCounts: { exposures: [0, 1], results: [0, 1], allowed: [[true, false], [false, true]] },
      }),
    });
    assert.equal(rDiag.status, 200);
    const jDiag = await rDiag.json();
    assert.equal(jDiag.ok, true);
    assert.equal(jDiag.scope, 'feasible');
    assert.equal(jDiag.annotations[0].order, 'before');
    assert.deepEqual(jDiag.annotations[0].lag, [300, 300]);
    assert.ok(jDiag.demand);
    assert.equal(jDiag.causalBounds.state, 'partial');
    assert.deepEqual(jDiag.causalBounds.range, [0, 1]);

    // 9c. GET /api/echo/topic-card?topic=... (auth gate + real mo_ledger projection)
    const rTopicUnauth = await fetch(`${base}/api/echo/topic-card?topic=${encodeURIComponent('发布窗口')}`);
    assert.equal(rTopicUnauth.status, 401);

    const rTopic = await fetch(`${base}/api/echo/topic-card?topic=${encodeURIComponent('发布窗口')}`, { headers: authHeaders });
    assert.equal(rTopic.status, 200);
    const jTopic = await rTopic.json();
    assert.equal(jTopic.ok, true);
    assert.equal(jTopic.available, true);
    assert.equal(jTopic.readOnly, true);
    assert.equal(jTopic.source, 'mo_ledger');
    assert.equal(jTopic.items.length, 1);
    assert.equal(jTopic.items[0].state, 'conflict');
    assert.ok(jTopic.items[0].pointers.includes('v4log:s_http#seq=1'));
    assert.ok(jTopic.items[0].pointers.includes('v4log:s_http#seq=2'));

    // 9d. Soul VM HTTP mount: GET /api/vms/env + write auth 401 + readonly 403
    const rVmEnv = await fetch(`${base}/api/vms/env`);
    assert.equal(rVmEnv.status, 200);
    const jVmEnv = await rVmEnv.json();
    assert.equal(jVmEnv.ok, true);
    assert.ok(jVmEnv.env && typeof jVmEnv.env.platform === 'string');

    const rVmWriteNoAuth = await fetch(`${base}/api/vms`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: 'vm-unauth', name: 'No Auth' }),
    });
    assert.equal(rVmWriteNoAuth.status, 401);

    process.env.AGENT_SOUL_READONLY = '1';
    const rVmWriteReadonly = await fetch(`${base}/api/vms`, {
      method: 'POST',
      headers: { ...authHeaders, 'Content-Type': 'application/json' },
      body: JSON.stringify({ id: 'vm-ro', name: 'Readonly Blocked' }),
    });
    assert.equal(rVmWriteReadonly.status, 403);
    const jVmRo = await rVmWriteReadonly.json();
    assert.equal(jVmRo.code, 'SOUL_READONLY');

    // P1-2 regression: GET /api/vms/:id/screen.png enforces header-only X-Soul-Token (401) & SOUL_READONLY (403)
    const rVmScreenRo = await fetch(`${base}/api/vms/box1/screen.png`, { headers: authHeaders });
    assert.equal(rVmScreenRo.status, 403);
    const jVmScreenRo = await rVmScreenRo.json();
    assert.equal(jVmScreenRo.code, 'SOUL_READONLY');
    assert.equal(fs.existsSync(path.join(dir, 'vms', '_shots')), false, 'readonly screen.png must not create _shots dir');

    delete process.env.AGENT_SOUL_READONLY;
    const rVmScreenNoAuth = await fetch(`${base}/api/vms/box1/screen.png`);
    assert.equal(rVmScreenNoAuth.status, 401);
    const rVmScreenQueryTok = await fetch(`${base}/api/vms/box1/screen.png?token=${encodeURIComponent(token)}`);
    assert.equal(rVmScreenQueryTok.status, 401, 'query token must be rejected on screen.png');

    // 9e. Harness Project Execution Layer: GET /api/harness/projects (zero-create when missing, real read when present)
    const projDbPath = path.join(dir, 'project-ledger.sqlite');
    const rProjEmpty = await fetch(`${base}/api/harness/projects`);
    assert.equal(rProjEmpty.status, 200);
    const jProjEmpty = await rProjEmpty.json();
    assert.equal(jProjEmpty.ok, true);
    assert.equal(jProjEmpty.available, false);
    assert.equal(jProjEmpty.readOnly, true);
    assert.deepEqual(jProjEmpty.projects, []);
    assert.equal(fs.existsSync(projDbPath), false, 'readonly GET /api/harness/projects must not create sqlite file');

    const ledger = new ProjectLedger(projDbPath);
    try {
      const onboarded = ledger.onboardProject({
        projectId: 'proj-v450-demo',
        name: 'AgentSoul 4.5 Demo',
        goal: 'Verify project ledger HTTP wiring',
        rootCwd: dir,
      });
      assert.equal(onboarded.ok, true);
    } finally {
      ledger.close();
    }

    const rProjLive = await fetch(`${base}/api/harness/projects`);
    assert.equal(rProjLive.status, 200);
    const jProjLive = await rProjLive.json();
    assert.equal(jProjLive.ok, true);
    assert.equal(jProjLive.available, true);
    assert.equal(jProjLive.count, 1);
    assert.equal(jProjLive.projects[0].projectId, 'proj-v450-demo');
    assert.equal(jProjLive.projects[0].state, 'ONBOARDING');
  } finally {
    if (prevReadonly === undefined) delete process.env.AGENT_SOUL_READONLY;
    else process.env.AGENT_SOUL_READONLY = prevReadonly;
    clearLastTurnEchoReceipt();
    try { srv.closeAllConnections?.(); } catch {}
    await new Promise((resolve) => srv.close(resolve));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('10. FIRST_CLASS_REPO_PLUGIN_IDS includes soul-vm-bridge with safe disabled default', () => {
  assert.ok(FIRST_CLASS_REPO_PLUGIN_IDS.includes('soul-vm-bridge'));
  const descriptors = createFirstClassRepoPluginDescriptors();
  const vmBridge = descriptors.find((d) => d.id === 'soul-vm-bridge');
  assert.ok(vmBridge, 'soul-vm-bridge descriptor must be loaded from plugins/soul-vm-bridge/manifest.json');
  assert.equal(vmBridge.enabled, false, 'soul-vm-bridge must stay disabled by default for safety');
  assert.ok(vmBridge.capabilities.includes('tool'));
  assert.ok(fs.existsSync(vmBridge.entryPath));
});

test('11. Temporal ordinal cuts, visibleAt, and same-source scoped aliases stay precise and isolated', () => {
  const positiveCases = [
    { q: '截至第4次提交，端口方案是什么？', value: 4, op: 'by', mode: 'as_of' },
    { q: '在第3期的时候我们定下什么规则？', value: 3, op: 'at', mode: 'as_of' },
    { q: '第2轮结束时网关状态如何？', value: 2, op: 'by', mode: 'as_of' },
    { q: '第5回之前谁负责值班？', value: 5, op: 'before', mode: 'as_of' },
    { q: '第2步之后发生了什么变更？', value: 2, op: 'after', mode: 'as_of' },
    { q: 'until round 4 what was the port?', value: 4, op: 'by', mode: 'as_of' },
    { q: '截至第一期预算如何？', value: 1, op: 'by', mode: 'as_of' },
    { q: '第3次之前记录是什么？', value: 3, op: 'before', mode: 'as_of' },
  ];
  for (const tc of positiveCases) {
    const spec = extractTemporalQuerySpec(tc.q);
    assert.ok(spec.ordinalAnchor, `expected ordinalAnchor for "${tc.q}"`);
    assert.equal(spec.ordinalAnchor.value, tc.value, `value mismatch for "${tc.q}"`);
    assert.equal(spec.ordinalAnchor.operator, tc.op, `operator mismatch for "${tc.q}"`);
    assert.equal(spec.temporalMode, tc.mode, `temporalMode mismatch for "${tc.q}"`);
    assert.ok(spec.bitemporalCut && spec.bitemporalCut.ordinal === tc.value, `bitemporalCut missing for "${tc.q}"`);
  }

  // Casual ordinal mentions must stay null (no false temporal cuts)
  for (const casual of ['我们第一次去日本是什么时候？', '第一期预算多少？', '第三步怎么配置？']) {
    const spec = extractTemporalQuerySpec(casual);
    assert.equal(spec.ordinalAnchor, null, `casual query must not trigger ordinalAnchor: "${casual}"`);
  }

  // visibleAt ordinal cut enforcement
  const by3Cut = extractTemporalQuerySpec('截至第3次提交状态是什么？').bitemporalCut;
  assert.equal(visibleAt({ seq: 2 }, by3Cut), true);
  assert.equal(visibleAt({ seq: 3 }, by3Cut), true);
  assert.equal(visibleAt({ seq: 4 }, by3Cut), false);

  const before3Cut = extractTemporalQuerySpec('第3次之前状态是什么？').bitemporalCut;
  assert.equal(visibleAt({ seq: 2 }, before3Cut), true);
  assert.equal(visibleAt({ seq: 3 }, before3Cut), false);

  // Scoped alias extraction must never leak across echoSourceId
  const aliases = extractScopedAliases([
    { echoSourceId: 'src-alpha', text: '第2轮记录：猎户网关正式改名为海豚网关。' },
    { echoSourceId: 'src-alpha', text: '星桥内核（原名旧桥引擎）完成迁移。' },
    { echoSourceId: 'src-beta', text: 'Atlas was renamed to Borealis in release 2.' },
  ]);
  assert.ok(aliases.get('src-alpha')?.get('海豚网关')?.has('猎户网关'));
  assert.ok(aliases.get('src-alpha')?.get('猎户网关')?.has('海豚网关'));
  assert.ok(aliases.get('src-alpha')?.get('星桥内核')?.has('旧桥引擎'));
  assert.equal(aliases.get('src-beta')?.has('海豚网关'), false, 'aliases must stay strictly isolated per echoSourceId');
  assert.ok(aliases.get('src-beta')?.get('borealis')?.has('Atlas'));
});

test('12. Scoped rename alias FTS closure, causal residual 2-hop auto-gating, and evolution vector policy', async () => {
  const dir = makeTempDir('as-v450-alias-');
  const dbPath = path.join(dir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite', migrateOnOpen: true });
  try {
    seedEchoSource(store.db, {
      echoSourceId: 'src-own',
      namespace: 'log',
      generation: 1,
      words: [
        { seq: 1, t: '2026-12-01T10:00:00Z', text: '第1次记录：猎户座引擎底层采用 Rust 编写。' },
        { seq: 2, t: '2026-12-02T10:00:00Z', text: '第2次记录：猎户座引擎正式改名为海豚协议，同时保留完整审计日志。' },
      ],
    });
    seedEchoSource(store.db, {
      echoSourceId: 'src-other',
      namespace: 'log',
      generation: 2,
      words: [
        { seq: 1, t: '2026-12-01T11:00:00Z', text: '第1次记录：猎户座引擎在外部演示环境的备用代码采用 Go 编写。' },
      ],
    });

    const res = await echoHybridSearch(store.db, '海豚协议最早是什么语言？', {
      enableVector: false,
      limit: 6,
    });
    assert.equal(res.ok, true);
    assert.equal(res.abstained, false);
    assert.ok(res.channels.fts.scopedAliasAdded >= 1, 'same-source alias expansion must add pre-rename doc');
    const returnedSrcsAndSeqs = res.results.map((r) => `${r.echoSourceId}#${r.seq}`);
    assert.ok(returnedSrcsAndSeqs.includes('src-own#2'), 'direct hit on new name must be returned');
    assert.ok(returnedSrcsAndSeqs.includes('src-own#1'), 'pre-rename record in same source must be recalled via alias');
    assert.equal(returnedSrcsAndSeqs.includes('src-other#1'), false, 'cross-source doc must never be pulled via src-own alias');
    assert.ok(res.meta.evolution && res.meta.evolution.readOnly === true && res.meta.evolution.affectsRecall === false);

    // Residual 2-hop auto-gating preserves {} === false invariant while activating on causal/evolution queries
    assert.equal(isResidualSecondHopEnabled({}), false);
    assert.equal(isResidualSecondHopEnabled({}, null, '为什么端口策略经过多次变更最终回退？'), true);
    assert.equal(isResidualSecondHopEnabled({ enableResidualSecondHop: false }, null, '为什么端口策略经过多次变更最终回退？'), false);
    assert.equal(isResidualSecondHopEnabled({ enableVector: false }, null, '为什么端口策略经过多次变更最终回退？'), false);

    // planVectorUse preserves hybrid role for causal/evolution multi-hop queries
    const qEvo = '为什么网关策略经过调整后最终废止？';
    const compiled = compileEvidenceQuery(qEvo, classifyQueryIntent(qEvo), {});
    const plan = planVectorUse(
      compiled,
      [{ key: 'w:1', ptr: 'log:s#seq=1', score: 0.9, text: '网关策略第1次调整为模式A', overlap: { lexicalCoverage: 0.7 } }],
      [],
      {},
    );
    assert.equal(plan.role, 'hybrid', 'causal/evolution queries must keep vector channel active');
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('13. CRAG calibration eliminates conversational false abstentions while keeping strict OOV & Hopfield locks', () => {
  // 13a. Chinese evolution query with framing words + multi-hop Top-3 union coverage must not false-abstain
  const zhQ = '请问根据最新记录，为什么端口策略经过调整最终改为 8443？';
  const zhIntent = classifyQueryIntent(zhQ);
  const zhCrag = evaluateCragGate({
    query: zhQ,
    intent: zhIntent,
    candidates: [
      {
        key: 'w:s1:1',
        ptr: 'log:s1#seq=1',
        echoSourceId: 's1',
        score: 0.032,
        channels: ['fts', 'vector'],
        vectorScore: 0.66,
        text: '第1次记录：端口策略最初设为 8080。',
        overlap: { lexicalCoverage: 0.45, weightedLexicalCoverage: 0.45, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
      {
        key: 'w:s1:2',
        ptr: 'log:s1#seq=2',
        echoSourceId: 's1',
        score: 0.029,
        channels: ['fts', 'vector'],
        vectorScore: 0.64,
        text: '第2次记录：因安全审计要求，端口策略调整并最终改为 8443。',
        overlap: { lexicalCoverage: 0.55, weightedLexicalCoverage: 0.55, exactSymbolCoverage: 1.0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(zhCrag.locks.oovLock, false, 'grounded Chinese evolution evidence must not trigger false oovLock');
  assert.equal(zhCrag.abstained, false);

  // 13b. English conversational query with framing words ("Wait, what did we actually decide...") must not false-abstain
  const enQ = 'Wait, what did we actually decide about the gateway timeout?';
  const enIntent = classifyQueryIntent(enQ);
  const enCrag = evaluateCragGate({
    query: enQ,
    intent: enIntent,
    candidates: [
      {
        key: 'w:s2:1',
        ptr: 'log:s2#seq=1',
        echoSourceId: 's2',
        score: 0.031,
        channels: ['fts', 'vector'],
        vectorScore: 0.68,
        text: 'We set the gateway timeout to 15 seconds for all upstream calls.',
        overlap: { lexicalCoverage: 0.6, weightedLexicalCoverage: 0.6, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(enCrag.locks.oovLock, false, 'conversational English framing words must not cause false oovLock');
  assert.equal(enCrag.abstained, false);

  // 13c. Pure OOV negative queries MUST stay strictly locked & abstain
  const oovEnQ = 'Magnetosphere Cryostat 8731';
  const oovEn = evaluateCragGate({
    query: oovEnQ,
    intent: classifyQueryIntent(oovEnQ),
    candidates: [
      {
        key: 'w:s3:1',
        ptr: 'log:s3#seq=1',
        echoSourceId: 's3',
        score: 0.015,
        channels: ['vector'],
        vectorScore: 0.61,
        text: 'Weekly lunch order and office supply checklist.',
        overlap: { lexicalCoverage: 0, weightedLexicalCoverage: 0, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(oovEn.locks.oovLock, true, 'pure OOV English query must keep oovLock=true');
  assert.equal(oovEn.abstained, true);
  assert.equal(oovEn.verdict, 'abstain');

  // 13d. Hopfield-only candidate (even with high rerankProb) must NEVER unlock oovLock
  const hopOnly = evaluateCragGate({
    query: 'Magnetosphere Cryostat 8731',
    intent: classifyQueryIntent('Magnetosphere Cryostat 8731'),
    rerankerApplied: true,
    candidates: [
      {
        key: 'w:s4:1',
        ptr: 'log:s4#seq=1',
        echoSourceId: 's4',
        score: 0.02,
        channels: ['hopfield'],
        hopfieldScore: 0.95,
        vectorScore: null,
        reranked: true,
        rerankProb: 0.96,
        text: 'Ordinary routine record without any matching domain terms.',
        overlap: { lexicalCoverage: 0, weightedLexicalCoverage: 0, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(hopOnly.locks.oovLock, true, 'hopfield-only candidate must never unlock oovLock');
  assert.equal(hopOnly.abstained, true);
});

test('14. Event-worlds Chinese transition timeline & chronological reflex aside preserve evidenceOut and read-only invariant', () => {
  // 14a. Chinese transition lexicon & attribution inspection keep causalEffect='unidentified' and hardConstraints=[]
  const u1 = inspectUtterance({ ref: 'r1', text: '第1轮确立主库端口为 5432。' });
  assert.equal(u1.causalEffect, 'unidentified');
  assert.deepEqual(u1.hardConstraints, []);
  assert.equal(classifyChineseStateTransition('第1轮确立为 5432 端口。').transition, 'establish');

  const edge1 = proposedEdge({ ref: 'r2', text: '重启致使报警。' });
  assert.equal(edge1.causalEffect, 'unidentified');
  assert.deepEqual(edge1.reported, { from: '重启', to: '报警', type: 'speaker-cause' });

  const edgeRev = proposedEdge({ ref: 'r3', text: '报警起因是重启。' });
  assert.equal(edgeRev.causalEffect, 'unidentified');
  assert.deepEqual(edgeRev.reported, { from: '重启', to: '报警', type: 'speaker-cause' });

  assert.equal(classifyChineseStateTransition('第2轮调整为 6432 端口。').transition, 'revise');
  assert.equal(classifyChineseStateTransition('第3轮回退为 5432 方案。').transition, 'revise');
  assert.equal(classifyChineseStateTransition('该旧策略已废止并下线。').transition, 'withdraw');
  assert.equal(classifyChineseStateTransition('两种方案存在冲突，目前搁置。').transition, 'conflict');

  // 14b. Read-only evolution timeline orders chronologically, tracks non-resurrection withdrawal, never merges sources
  const timeline = buildReadOnlyEvolutionTimeline([
    { ptr: 'log:s1#seq=3', echoSourceId: 'src-1', seq: 3, t: '2026-12-03T10:00:00Z', snippet: '第3次更新：方案A已废止并下线。' },
    { ptr: 'log:s1#seq=1', echoSourceId: 'src-1', seq: 1, t: '2026-12-01T10:00:00Z', snippet: '第1次确立为方案A。' },
    { ptr: 'log:s1#seq=2', echoSourceId: 'src-1', seq: 2, t: '2026-12-02T10:00:00Z', snippet: '第2次变更为方案B。' },
  ]);
  assert.equal(timeline.readOnly, true);
  assert.equal(timeline.affectsRecall, false);
  assert.equal(timeline.causalEffect, 'unidentified');
  assert.equal(timeline.hasTransition, true);
  assert.equal(timeline.terminalStatus, 'withdrawn');
  assert.deepEqual(timeline.entries.map((e) => e.orderValue), [1, 2, 3]);
  assert.equal(timeline.entries[0].status, 'historical');
  assert.equal(timeline.entries[2].status, 'withdrawn');

  // Cross-source records must NOT be merged into a single timeline
  const crossSourceTimeline = buildReadOnlyEvolutionTimeline([
    { ptr: 'log:s1#seq=1', echoSourceId: 'src-1', seq: 1, snippet: '第1次确立为方案A。' },
    { ptr: 'log:s2#seq=2', echoSourceId: 'src-2', seq: 2, snippet: '第2次变更为方案B。' },
  ]);
  assert.equal(crossSourceTimeline, null, 'timeline must never merge records across different sources');

  // 14c. formatReflexTailSection renders chronological order + read-only aside without mutating evidenceOut
  const evidenceOut = [];
  const tail = formatReflexTailSection({
    stage: 'L1',
    verdict: 'high',
    confidence: 0.9,
    ms: 4,
    results: [
      { ptr: 'log:s1#seq=3', echoSourceId: 'src-1', seq: 3, t: '2026-12-03T10:00:00Z', score: 0.92, snippet: '第3次变更为方案C并正式启用。' },
      { ptr: 'log:s1#seq=1', echoSourceId: 'src-1', seq: 1, t: '2026-12-01T10:00:00Z', score: 0.85, snippet: '第1次确立为方案A。' },
    ],
  }, { evidenceOut });
  assert.ok(tail && tail.text.includes('[时序演进旁注 · 只读]'));
  assert.ok(tail.text.includes(ECHO_ASIDE_MARKER));
  assert.equal(evidenceOut.length, 2, 'evidenceOut must preserve all recalled items');
  assert.ok(
    tail.text.indexOf('log:s1#seq=1') < tail.text.indexOf('log:s1#seq=3'),
    'chronological evolution rendering must present earlier event before later update',
  );
});

test('15. CRAG framing rescue is strictly monotone and rescues dense Chinese ordinal pools without weakening OOV lock', () => {
  // 15a. Strict monotonicity: short English query matching framing words under lexical-only adaptive route must NEVER downgrade to abstain
  const monoQ = 'Which place was mentioned?';
  const monoCrag = evaluateCragGate({
    query: monoQ,
    intent: classifyQueryIntent(monoQ),
    evidenceRoute: 'adaptive',
    candidates: [
      {
        key: 'w:mono:1',
        ptr: 'log:mono#seq=1',
        echoSourceId: 'src-mono',
        score: 0.016,
        channels: ['fts'],
        text: 'The meeting place mentioned in the notes was Harbor Hall.',
        overlap: { lexicalCoverage: 0.67, weightedLexicalCoverage: 0.67, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(monoCrag.abstained, false, 'monotone framing calibration must never downgrade baseline non-abstain to abstain');

  // 15b. Dense 20-candidate clustered Chinese pool with ordinal anchor & framing words must NOT falsely abstain
  const denseQ = '截至第30章，星港分部的状态归属目前是否仍然有效？';
  const denseTemporal = extractTemporalQuerySpec(denseQ);
  const denseCandidates = [
    {
      key: 'w:dense:28',
      ptr: 'log:dense#seq=28',
      echoSourceId: 'src-dense',
      seq: 28,
      score: 0.031,
      channels: ['fts', 'vector'],
      vectorScore: 0.72,
      rawScore: 0.72,
      text: '第28章：星港分部正式移交林岚负责。',
      overlap: { lexicalCoverage: 0.14, weightedLexicalCoverage: 0.14, exactSymbolCoverage: 0, onlyGenericHits: false },
    },
    ...Array.from({ length: 19 }, (_, idx) => ({
      key: `w:dense:${idx + 1}`,
      ptr: `log:dense#seq=${idx + 1}`,
      echoSourceId: 'src-dense',
      seq: idx + 1,
      score: 0.025 - idx * 0.0004,
      channels: ['vector'],
      vectorScore: Number((0.70 - idx * 0.004).toFixed(4)),
      rawScore: Number((0.70 - idx * 0.004).toFixed(4)),
      text: `第${idx + 1}章：日常巡检例会与值守记录。`,
      overlap: { lexicalCoverage: 0, weightedLexicalCoverage: 0, exactSymbolCoverage: 0, onlyGenericHits: false },
    })),
  ];
  const denseCrag = evaluateCragGate({
    query: denseQ,
    intent: classifyQueryIntent(denseQ),
    temporalSpec: denseTemporal,
    candidates: denseCandidates,
  });
  assert.equal(denseCrag.locks.oovLock, false, 'dense Chinese ordinal pool with matched entity must not trigger false oovLock');
  assert.equal(denseCrag.abstained, false, 'dense Chinese ordinal pool with FTS+Vector entity hit must not falsely abstain');

  // 15c. Pure OOV entities wrapped in English conversational framing MUST stay strictly locked even if framing word matches
  const framedOovQ = 'Wait, what did we actually decide about Magnetosphere Cryostat?';
  const framedOov = evaluateCragGate({
    query: framedOovQ,
    intent: classifyQueryIntent(framedOovQ),
    candidates: [
      {
        key: 'w:oov:1',
        ptr: 'log:oov#seq=1',
        echoSourceId: 'src-oov',
        score: 0.02,
        channels: ['fts', 'vector'],
        vectorScore: 0.62,
        rawScore: 0.62,
        text: 'We actually ordered lunch for Friday.',
        overlap: { lexicalCoverage: 0.20, weightedLexicalCoverage: 0.20, exactSymbolCoverage: 0, onlyGenericHits: false },
      },
    ],
  });
  assert.equal(framedOov.locks.oovLock, true, 'OOV entities wrapped in framing words must keep oovLock=true');
  assert.equal(framedOov.abstained, true);
});
