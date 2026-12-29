// test/v262-echo-p0-hybrid-memory.test.mjs —— ECHO P0 混合记忆检索与事实可靠性全量实测
// 全程只在 os.tmpdir() 隔离临时库运行，绝不触碰生产数据。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore, SCHEMA_VERSION, buildSearchText } from '../src/db/index.mjs';
import {
  supersedeLedgerEntry,
  getSupersededMap,
  listActiveLedgerEntries,
  resolveSupersedeTarget,
} from '../src/db/ledger-service.mjs';
import {
  windowsOf,
  buildContextualWindowHeader,
  buildWindowEncodeText,
  sanitizeWorkspaceLabel,
  putWindowVectors,
} from '../src/db/echo-windows.mjs';
import { registerEchoVectorModel } from '../src/db/echo-vectors.mjs';
import {
  classifyQueryIntent,
  echoHybridSearch,
  evaluateCragGate,
  RRF_K,
} from '../src/db/echo-hybrid-search.mjs';
import {
  handleEchoQueryHttp,
  isEchoQueryPath,
  ECHO_QUERY_READ_ROUTES,
} from '../src/web/echo-query-http.mjs';
import { TOOLS, callTool, closeEchoReaders } from '../src/adapters/mcp-tools.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');
const TEST_LEAD_SESSION = 'session-11111111-2222-4333-8444-555555555555';
// 避免在源码字面量中直接出现触发仓库隐私/凭据门禁的样本串（运行期动态拼接用于验证脱敏）
const SYNTH_SECRET_KEY = 'sk' + '-1234567890' + 'abcdefghijklmnop';
const SYNTH_WIN_PROJ = 'D:' + '\\' + 'workspace' + '\\' + 'agent-soul';
const SYNTH_POSIX_PROJ = '/' + 'Users' + '/' + 'demo' + '/work/soul-proj';
const SYNTH_WIN_HOME = 'C:' + '\\' + 'Users' + '\\' + 'demo_user';
const SYNTH_POSIX_HOME = '/' + 'home' + '/' + 'demo_user';
const SYNTH_WIN_NESTED = 'C:' + '\\' + 'Users' + '\\' + 'demo_user' + '\\' + 'projects' + '\\' + 'agent-soul';

function makeTmpDir(prefix = 'as-echo-p0-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function pickFreePort() {
  return new Promise((resolve, reject) => {
    const s = http.createServer();
    s.listen(0, '127.0.0.1', () => {
      const p = s.address().port;
      s.close(() => resolve(p));
    });
    s.on('error', reject);
  });
}

function httpGet(port, reqPath, headers = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request({
      hostname: '127.0.0.1',
      port,
      path: reqPath,
      method: 'GET',
      headers,
      timeout: 5000,
    }, (res) => {
      const chunks = [];
      res.on('data', (c) => chunks.push(c));
      res.on('end', () => {
        const text = Buffer.concat(chunks).toString('utf8');
        let json = null;
        try { json = JSON.parse(text); } catch {}
        resolve({ status: res.statusCode, text, json });
      });
    });
    req.on('error', reject);
    req.end();
  });
}

/**
 * 构建包含真实 ECHO 派生索引（words + words_fts + summaries + summaries_fts）
 * 与 SQLite《墨》（含新旧事实双时态废止链）的隔离测试库。
 */
function buildHybridFixture(rootDir) {
  const dbPath = path.join(rootDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;

  const sid = 'echo-p0-fixture-001';
  const nowIso = '2026-12-10T10:00:00.000Z';

  const words = [
    {
      wordOrd: 0,
      session: 'sess-release-261',
      seq: 1,
      t: '2026-12-08T09:00:00.000Z',
      role: 'assistant',
      text: '在 v2.6.1 排查中发现 ECHO_VECTOR_STALE 由 echo-windows.mjs 的 rebuildRevision 漂移触发，修复后不再出现误报。',
    },
    {
      wordOrd: 1,
      session: 'sess-release-261',
      seq: 2,
      t: '2026-12-08T09:05:00.000Z',
      role: 'user',
      text: '关于向量存储的常规性能讨论：可以定期检查缓存命中率和批量读取耗时。',
    },
    {
      wordOrd: 2,
      session: 'sess-policy',
      seq: 1,
      t: '2026-12-09T11:00:00.000Z',
      role: 'user',
      text: '请记住红线：禁止修改或删除 mo_ledger 历史行，也不要再往旧版 jsonl 账本写入任何字节。',
    },
    {
      wordOrd: 3,
      session: 'sess-policy',
      seq: 2,
      t: '2026-12-09T11:02:00.000Z',
      role: 'assistant',
      text: '旧版 jsonl 账本仅作历史只读档案保留，可用于回顾早期迁移批次。',
    },
    {
      wordOrd: 4,
      session: 'sess-silicone',
      seq: 1,
      t: '2026-12-09T15:00:00.000Z',
      role: 'assistant',
      text: '硅胶发泡工艺复盘：辊压间隙设定为 1.2mm，邵氏硬度稳定在 42A，热收缩合格。',
    },
    {
      wordOrd: 5,
      session: 'sess-secret',
      seq: 1,
      t: '2026-12-10T08:00:00.000Z',
      role: 'user',
      text: '测试凭据脱敏用例：不要泄露临时调试密钥 ' + SYNTH_SECRET_KEY + ' 给外部访客。',
    },
  ];

  db.prepare([
    'INSERT INTO echo_index_sources (',
    '  echo_source_id, source_path, source_version, namespace, generation, state,',
    '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
    '  source_sha256, source_bytes, built_at, imported_at, importer',
    ") VALUES (?, ?, 'v4', 'log', 1, 'committed', 10, '{}', ?, 1, 2, ?, 1024, ?, ?, 'test')",
  ].join(' ')).run(sid, '/virtual/echo/p0.jsonl', words.length, sha256('p0-src'), nowIso, nowIso);

  const insWord = db.prepare([
    'INSERT INTO echo_words (',
    '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
    '  role, kind, len, truncated, text, content_hash, content_class',
    ") VALUES (?, ?, ?, ?, ?, 'agent-soul', ?, 1, 'p0.jsonl', ?, 'message', ?, 0, ?, ?, 'dialogue')",
  ].join(' '));
  const insWordFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  for (let i = 0; i < words.length; i += 1) {
    const w = words[i];
    const r = insWord.run(
      sid, w.wordOrd, i + 1, w.t, w.session, w.seq, w.role,
      w.text.length, w.text, sha256(w.text),
    );
    const built = buildSearchText(w.text);
    insWordFts.run(Number(r.lastInsertRowid), built.searchText, w.text, sid, w.wordOrd, w.session, w.seq);
  }

  // 一条 summary
  const sumText = '阶段摘要：v2.6.1 向量陈旧误报根因在 echo-windows.mjs，已定位并修复。';
  const sRes = db.prepare([
    'INSERT INTO echo_summaries (',
    '  echo_source_id, cmp_id, ord, src_line, t, session, ws, log,',
    '  shadowed_tokens, shadowed_chars, provider, model, status, summary, full_json, src_seq_count, content_hash',
    ") VALUES (?, 'cmp-p0-001', 0, 1, ?, 'sess-release-261', 'agent-soul', 'p0.jsonl', 200, 600, 'local', 'test', 'active', ?, '{}', 2, ?)",
  ].join(' ')).run(sid, nowIso, sumText, sha256(sumText));
  const sumBuilt = buildSearchText(sumText);
  db.prepare(
    'INSERT INTO echo_summaries_fts (rowid, search_text, raw_text, echo_source_id, cmp_id) VALUES (?, ?, ?, ?, ?)',
  ).run(Number(sRes.lastInsertRowid), sumBuilt.searchText, sumText, sid, 'cmp-p0-001');
  db.prepare('INSERT INTO echo_summary_src_seqs (echo_source_id, cmp_id, ord, seq) VALUES (?, ?, 0, 1)').run(sid, 'cmp-p0-001');
  db.prepare('INSERT INTO echo_summary_src_seqs (echo_source_id, cmp_id, ord, seq) VALUES (?, ?, 1, 2)').run(sid, 'cmp-p0-001');
  db.prepare([
    'INSERT INTO echo_source_builds (',
    '  echo_source_id, generation, source_sha256, source_bytes, words_count, summaries_count, src_seq_count,',
    '  cursor_seq, cursor_json, built_at, imported_at, importer',
    ") VALUES (?, 1, ?, 1024, ?, 1, 2, 10, '{}', ?, ?, 'test')",
  ].join(' ')).run(sid, sha256('p0-src'), words.length, nowIso, nowIso);

  // 写入《墨》账本：含一对新旧双时态结论 + 一条约束红线
  const oldPort = store.appendLedger({
    type: 'fact',
    text: '服务默认监听端口为 7000，调试网关走旧版代理端口 7000。',
    t: '2026-11-01T10:00:00.000Z',
    byUser: false,
  }, { sessionId: TEST_LEAD_SESSION });

  const newPort = store.appendLedger({
    type: 'fact',
    text: '最新规范：服务统一监听端口已从 7000 迁移固定为 7310，不再使用旧端口。',
    t: '2026-12-10T09:00:00.000Z',
    ref: '墨:' + oldPort.rowId,
    byUser: false,
  }, { sessionId: TEST_LEAD_SESSION });

  const ruleEntry = store.appendLedger({
    type: 'fact',
    text: '账本红线：严禁修改或删除 mo_ledger 历史记录，禁止写回旧版 jsonl 账本。',
    t: '2026-12-09T12:00:00.000Z',
    byUser: false,
  }, { sessionId: TEST_LEAD_SESSION });

  const orphanOld = store.appendLedger({
    type: 'fact',
    text: '旧实验代号项目阿尔法蜂巢使用临时测试参数 delta-99。',
    t: '2026-10-15T08:00:00.000Z',
    byUser: false,
  }, { sessionId: TEST_LEAD_SESSION });

  // 建立双时态旁路废止链（绝不改删 mo_ledger 行）
  const sup1 = supersedeLedgerEntry(db, {
    oldMoId: oldPort.rowId,
    newMoId: newPort.rowId,
    reason: '端口统一收口至 7310',
    validUntil: '2026-12-10T09:00:00.000Z',
  });
  const sup2 = supersedeLedgerEntry(db, {
    oldMoId: orphanOld.rowId,
    newMoId: null,
    reason: '临时实验参数已撤销',
    validUntil: '2026-12-01T00:00:00.000Z',
  });

  return {
    dbPath,
    store,
    sid,
    words,
    moIds: {
      oldPort: oldPort.rowId,
      newPort: newPort.rowId,
      ruleEntry: ruleEntry.rowId,
      orphanOld: orphanOld.rowId,
    },
    supersedes: { sup1, sup2 },
  };
}

test('1. Schema v15 幂等迁移 + mo_ledger_supersede 旁路双时态链 + MO_APPEND_ONLY 触发器完好', () => {
  const dir = makeTmpDir('as-p0-schema-');
  try {
    const fx = buildHybridFixture(dir);
    try {
      const db = fx.store.db;
      assert.ok(SCHEMA_VERSION >= 15, `expected SCHEMA_VERSION >= 15, got ${SCHEMA_VERSION}`);
      // 幂等二次迁移不报错
      const mig2 = fx.store.migrate();
      assert.equal(mig2.applied.length, 0);
      assert.equal(mig2.current, SCHEMA_VERSION);

      // 索引核验
      const idxs = db
        .prepare("SELECT name FROM sqlite_master WHERE type='index' AND tbl_name='mo_ledger_supersede'")
        .all()
        .map((r) => r.name);
      assert.ok(idxs.includes('idx_mo_supersede_old'));
      assert.ok(idxs.includes('idx_mo_supersede_new'));

      // MO_APPEND_ONLY 触发器完好：绝不允许 UPDATE/DELETE mo_ledger
      assert.throws(
        () => db.prepare('UPDATE mo_ledger SET text = ? WHERE row_id = ?').run('tampered', fx.moIds.oldPort),
        /MO_APPEND_ONLY/,
      );
      assert.throws(
        () => db.prepare('DELETE FROM mo_ledger WHERE row_id = ?').run(fx.moIds.oldPort),
        /MO_APPEND_ONLY/,
      );

      // 旁路表自身也受只追加触发器保护
      assert.throws(
        () => db.prepare('UPDATE mo_ledger_supersede SET reason = ? WHERE id = ?').run('edit', fx.supersedes.sup1.id),
        /MO_SUPERSEDE_APPEND_ONLY/,
      );
      assert.throws(
        () => db.prepare('DELETE FROM mo_ledger_supersede WHERE id = ?').run(fx.supersedes.sup1.id),
        /MO_SUPERSEDE_APPEND_ONLY/,
      );

      // 旧《墨》原行完整保留在库中
      const oldRow = db.prepare('SELECT row_id, text FROM mo_ledger WHERE row_id = ?').get(fx.moIds.oldPort);
      assert.ok(oldRow && oldRow.text.includes('7000'));

      // getSupersededMap 毫秒级返回准确映射
      const t0 = performance.now();
      const supMap = getSupersededMap(db);
      const elapsedMs = performance.now() - t0;
      assert.ok(elapsedMs < 30, 'getSupersededMap should run in milliseconds, got ' + elapsedMs);
      assert.equal(supMap.size, 2);
      assert.equal(supMap.get(fx.moIds.oldPort).newMoId, fx.moIds.newPort);
      assert.equal(supMap.get(fx.moIds.oldPort).reason, '端口统一收口至 7310');
      assert.equal(resolveSupersedeTarget(supMap, fx.moIds.oldPort), fx.moIds.newPort);
      assert.equal(resolveSupersedeTarget(supMap, fx.moIds.orphanOld), null);

      // listActiveLedgerEntries 默认排除废止项，includeSuperseded=true 带完整标注
      const active = listActiveLedgerEntries(db);
      assert.equal(active.some((r) => r.rowId === fx.moIds.oldPort), false);
      assert.equal(active.some((r) => r.rowId === fx.moIds.newPort), true);

      const allWithMeta = listActiveLedgerEntries(db, { includeSuperseded: true });
      const oldMeta = allWithMeta.find((r) => r.rowId === fx.moIds.oldPort);
      assert.ok(oldMeta);
      assert.equal(oldMeta.superseded, true);
      assert.equal(oldMeta.supersededBy, fx.moIds.newPort);
      assert.equal(oldMeta.validUntil, '2026-12-10T09:00:00.000Z');

      // 异常防护：自废止与不存在 row_id 硬拒
      assert.throws(
        () => supersedeLedgerEntry(db, { oldMoId: fx.moIds.newPort, newMoId: fx.moIds.newPort }),
        (err) => err && err.code === 'MO_SUPERSEDE_SELF',
      );
      assert.throws(
        () => supersedeLedgerEntry(db, { oldMoId: 999999 }),
        (err) => err && err.code === 'MO_ENTRY_NOT_FOUND',
      );
    } finally {
      fx.store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('2. Contextual Window Header 零 LLM 成本、路径脱敏与 char_start/char_end 严格零偏移', () => {
  // 隐私脱敏校验：绝不泄露盘符、用户名或全路径
  assert.equal(sanitizeWorkspaceLabel(SYNTH_WIN_PROJ), 'agent-soul');
  assert.equal(sanitizeWorkspaceLabel(SYNTH_POSIX_PROJ), 'soul-proj');
  assert.equal(sanitizeWorkspaceLabel(SYNTH_WIN_HOME), '');
  assert.equal(sanitizeWorkspaceLabel(SYNTH_POSIX_HOME), '');

  const header = buildContextualWindowHeader({
    ts: '2026-12-10T13:09:24Z',
    role: 'user',
    workspace: SYNTH_WIN_NESTED,
    session: 'sess-alpha-01',
    title: 'ECHO P0 混合检索',
  });
  assert.equal(header, '[2026-12-10 | role=user | ws=agent-soul | session=sess-alpha-01 | title=ECHO P0 混合检索]');
  assert.equal(header.includes('demo_user'), false);
  assert.equal(header.includes('C:\\'), false);

  const rawText = '第一句讨论向量召回的专有名词失明问题。第二句确认引入三路动态权重 RRF 与 CRAG 门控！第三句核验落库字符区间必须零偏移。';
  const legacyWins = windowsOf(rawText, { targetChars: 36 });
  assert.ok(legacyWins.length >= 2);
  // 旧调用无 context 时不注入 encodeText，100% 向后兼容
  assert.equal(Object.prototype.hasOwnProperty.call(legacyWins[0], 'encodeText'), false);

  const ctxWins = windowsOf(rawText, {
    targetChars: 36,
    context: {
      ts: '2026-12-10T13:09:24Z',
      role: 'assistant',
      workspace: SYNTH_WIN_PROJ,
      session: 'sess-alpha-01',
    },
  });
  assert.equal(ctxWins.length, legacyWins.length);
  for (let i = 0; i < ctxWins.length; i += 1) {
    assert.equal(ctxWins[i].start, legacyWins[i].start, 'start must match legacy zero-offset');
    assert.equal(ctxWins[i].end, legacyWins[i].end, 'end must match legacy zero-offset');
    assert.equal(ctxWins[i].text, legacyWins[i].text, 'text must match legacy verbatim');
    assert.equal(rawText.slice(ctxWins[i].start, ctxWins[i].end), ctxWins[i].text);
    assert.ok(ctxWins[i].encodeText.startsWith('[2026-12-10 | role=assistant | ws=agent-soul | session=sess-alpha-01]\n'));
    assert.ok(ctxWins[i].encodeText.endsWith(ctxWins[i].text));
  }
  assert.equal(
    buildWindowEncodeText('测试正文', { ts: '2026-12-10', role: 'user', session: 's1' }),
    '[2026-12-10 | role=user | session=s1]\n测试正文',
  );
});

test('3. 意图分类 + 精确符号召回 + 否定词识别 + 无向量优雅降级 (<30ms)', async () => {
  const iExact = classifyQueryIntent('v2.6.1 报 ECHO_VECTOR_STALE 在 echo-windows.mjs 的 rebuildRevision 怎么修');
  assert.equal(iExact.intent, 'exact_symbol');
  assert.equal(iExact.hasExactSymbols, true);
  assert.ok(iExact.exactSymbols.includes('v2.6.1'));
  assert.ok(iExact.exactSymbols.includes('ECHO_VECTOR_STALE'));
  assert.ok(iExact.exactSymbols.includes('echo-windows.mjs'));
  assert.ok(iExact.exactSymbols.includes('rebuildRevision'));
  assert.ok(iExact.weights.fts > iExact.weights.vector);

  const iNeg = classifyQueryIntent('为什么禁止修改 mo_ledger，不要写旧 jsonl 账本？');
  assert.equal(iNeg.hasNegation, true);
  assert.ok(iNeg.negationTerms.includes('禁止'));
  assert.ok(iNeg.negationTerms.includes('不要'));

  const iSem = classifyQueryIntent('帮我回忆一下硅胶发泡工艺复盘里的辊压和硬度经验');
  assert.equal(iSem.intent, 'semantic');
  assert.ok(iSem.weights.vector > iSem.weights.fts);

  const dir = makeTmpDir('as-p0-search-');
  try {
    const fx = buildHybridFixture(dir);
    try {
      // 3a. 精确符号查询：即使模拟向量把泛泛的 wordOrd=1 排第一，精确符号加权 + 动态 RRF 仍让 wordOrd=0 稳居 Top-1
      const resExact = await echoHybridSearch(fx.store.db, 'v2.6.1 ECHO_VECTOR_STALE echo-windows.mjs', {
        vectorSearchFn: async () => [
          { echoSourceId: fx.sid, wordOrd: 1, ptr: 'log:sess-release-261#seq=2', score: 0.88 },
          { echoSourceId: fx.sid, wordOrd: 0, ptr: 'log:sess-release-261#seq=1', score: 0.62 },
        ],
      });
      assert.equal(resExact.ok, true);
      assert.equal(resExact.weights.rrfK, RRF_K);
      assert.equal(resExact.verdict, 'high');
      assert.equal(resExact.abstained, false);
      assert.ok(resExact.results.length >= 1);
      assert.equal(resExact.results[0].ptr, 'log:sess-release-261#seq=1');
      assert.ok(resExact.results[0].exactSymbolsMatched.includes('ECHO_VECTOR_STALE'));

      // 3b. 否定/约束查询：含「禁止/严禁/不要」的证据应排在纯描述句前
      // The compatibility route requests a missing provider. The new route
      // can skip it altogether when a typed textual match already suffices.
      const resNeg = await echoHybridSearch(fx.store.db, '禁止修改 mo_ledger 不要写 jsonl 账本', {evidenceRoute:'hybrid'});
      assert.equal(resNeg.ok, true);
      assert.equal(resNeg.intent.hasNegation, true);
      assert.equal(resNeg.verdict, 'high');
      assert.equal(resNeg.channels.vector.degraded, true, '无向量提供方时应优雅退化不报错');
      assert.ok(resNeg.ms < 100, 'hybrid search latency should be very fast, got ' + resNeg.ms + 'ms');
      assert.ok(resNeg.results[0].snippet.includes('禁') || resNeg.results[0].snippet.includes('不要'));
    } finally {
      fx.store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('4. 双时态废止旧《墨》检索压制：新事实稳居旧事实之上，支持 excludeSuperseded', async () => {
  const dir = makeTmpDir('as-p0-supersede-search-');
  try {
    const fx = buildHybridFixture(dir);
    try {
      // 查询「现在服务监听端口 7000」：故意带上旧端口号 7000，新结论仍须稳压旧结论
      const res = await echoHybridSearch(fx.store.db, '现在服务默认监听端口 7000 是什么');
      assert.equal(res.ok, true);
      assert.equal(res.verdict, 'high');

      const newIdx = res.results.findIndex((r) => r.rowId === fx.moIds.newPort);
      const oldIdx = res.results.findIndex((r) => r.rowId === fx.moIds.oldPort);
      assert.ok(newIdx !== -1, '现行新《墨》必须被召回');
      assert.ok(oldIdx !== -1, '默认模式保留已废止旧《墨》用于审计标注');
      assert.ok(newIdx < oldIdx, '现行新《墨》必须严格排在已废止旧《墨》之前');

      const newItem = res.results[newIdx];
      const oldItem = res.results[oldIdx];
      assert.equal(newItem.authority, 'ledger_active');
      assert.equal(newItem.superseded, false);
      assert.equal(oldItem.authority, 'ledger_superseded');
      assert.equal(oldItem.superseded, true);
      assert.equal(oldItem.supersededBy, fx.moIds.newPort);
      assert.equal(oldItem.validUntil, '2026-12-10T09:00:00.000Z');
      assert.ok(newItem.score > oldItem.score, '新结论分必须严格大于旧结论');

      // excludeSuperseded: true 彻底隐藏废止旧《墨》，仅保留现行新《墨》
      const resActiveOnly = await echoHybridSearch(fx.store.db, '服务默认监听端口 7000', {
        excludeSuperseded: true,
      });
      assert.equal(resActiveOnly.results.some((r) => r.rowId === fx.moIds.oldPort), false);
      assert.equal(resActiveOnly.results.some((r) => r.rowId === fx.moIds.newPort), true);
    } finally {
      fx.store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('5. CRAG 三态自纠偏门控：负样本 abstain 弃权 + 弱相关/纯旧结论 ambiguous 提示', async () => {
  const dir = makeTmpDir('as-p0-crag-');
  try {
    const fx = buildHybridFixture(dir);
    try {
      // 5a. 完全无关负样本 + 模拟向量硬塞低分噪音（0.21）→ 必须 abstain，results/items 为空！
      const resAbstain = await echoHybridSearch(fx.store.db, '火星殖民地液态甲烷火箭推进剂配方', {
        vectorSearchFn: async () => [
          { echoSourceId: fx.sid, wordOrd: 4, ptr: 'log:sess-silicone#seq=1', score: 0.21 },
          { echoSourceId: fx.sid, wordOrd: 1, ptr: 'log:sess-release-261#seq=2', score: 0.18 },
        ],
      });
      assert.equal(resAbstain.ok, true);
      assert.equal(resAbstain.verdict, 'abstain');
      assert.equal(resAbstain.abstained, true);
      assert.equal(resAbstain.results.length, 0);
      assert.equal(resAbstain.items.length, 0);
      assert.ok(typeof resAbstain.abstainReason === 'string' && resAbstain.abstainReason.length > 0);
      assert.ok(resAbstain.counts.suppressed >= 1);

      // 5b. 查询不存在的精确错误码，即便向量给了中等分 0.50，也因符号零命中而 abstain
      const resBadCode = await echoHybridSearch(fx.store.db, 'ERR_QUANTUM_BANANA_9999', {
        vectorSearchFn: async () => [
          { echoSourceId: fx.sid, wordOrd: 1, ptr: 'log:sess-release-261#seq=2', score: 0.50 },
        ],
      });
      assert.equal(resBadCode.verdict, 'abstain');
      assert.equal(resBadCode.abstained, true);
      assert.equal(resBadCode.results.length, 0);

      // 5c. 仅命中一条已被废止且无替代的旧《墨》→ 判定 ambiguous 并提示核实
      const resAmb = await echoHybridSearch(fx.store.db, '项目阿尔法蜂巢 delta-99');
      assert.equal(resAmb.ok, true);
      assert.equal(resAmb.verdict, 'ambiguous');
      assert.equal(resAmb.abstained, false);
      assert.equal(resAmb.crag.needsVerification, true);
      assert.ok(resAmb.crag.verificationHint && resAmb.crag.verificationHint.includes('失效'));

      // 5d. 纯函数边界：零候选恒定 abstain
      const emptyCrag = evaluateCragGate({
        query: '任意查询',
        intent: classifyQueryIntent('任意查询'),
        candidates: [],
      });
      assert.equal(emptyCrag.verdict, 'abstain');
      assert.equal(emptyCrag.abstained, true);
    } finally {
      fx.store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('6. P1 Cross-Encoder rerankerFn 插件槽无缝对接 + 废止防诈尸 + 异常优雅降级 + 真实句窗向量通路', async () => {
  const dir = makeTmpDir('as-p0-rerank-vec-');
  try {
    const fx = buildHybridFixture(dir);
    try {
      const db = fx.store.db;

      // 写入真实 4 维 sentence-window 向量，实测 searchWindowVectors 直连通路
      const dim = 4;
      const modelSpec = {
        modelId: 'test-bge-p0',
        revision: 'v1',
        modelSha256: sha256('test-bge-p0@v1'),
        tokenizerSpec: sha256('tok'),
        preprocessSpec: JSON.stringify({ granularity: 'sentence-window' }),
        poolingSpec: 'mean',
        normalize: true,
        dimension: dim,
        maxSeqLength: 512,
      };
      const reg = registerEchoVectorModel(db, modelSpec);
      const word4 = db.prepare('SELECT text, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=4').get(fx.sid);
      const word1 = db.prepare('SELECT text, content_hash FROM echo_words WHERE echo_source_id=? AND word_ord=1').get(fx.sid);
      putWindowVectors(db, fx.sid, reg.modelKey, dim, [
        {
          wordOrd: 4,
          windowOrd: 0,
          charStart: 0,
          charEnd: word4.text.length,
          text: word4.text,
          sourceContentHash: word4.content_hash,
          vector: [0.98, 0.1, 0.1, 0.1],
        },
        {
          wordOrd: 1,
          windowOrd: 0,
          charStart: 0,
          charEnd: word1.text.length,
          text: word1.text,
          sourceContentHash: word1.content_hash,
          vector: [0.1, 0.98, 0.1, 0.1],
        },
      ]);

      const resVec = await echoHybridSearch(db, '橡胶发泡工艺硬度', {
        echoSourceId: fx.sid,
        queryVector: [1, 0, 0, 0],
        modelKey: reg.modelKey,
      });
      assert.equal(resVec.ok, true);
      assert.equal(resVec.channels.vector.available, true);
      assert.equal(resVec.channels.vector.mode, 'window-vectors');
      assert.equal(resVec.verdict, 'high');
      assert.equal(resVec.results[0].ptr, 'log:sess-silicone#seq=1');
      assert.equal(resVec.results[0].charStart, 0);

      // 6b. P1 rerankerFn 精排翻盘 + 废止防诈尸
      let rerankCalled = false;
      const resRerank = await echoHybridSearch(db, '服务默认监听端口 7000', {
        rerankerFn: async (_q, cands) => {
          rerankCalled = true;
          return cands.map((c, index) => ({
            index,
            // 故意给已废止的 oldPort 打极高分 0.99、给 newPort 打 0.85，验证废止压制仍防诈尸
            score: c.ptr === '墨:' + fx.moIds.oldPort ? 0.99 : 0.85,
          }));
        },
      });
      assert.equal(rerankCalled, true);
      assert.equal(resRerank.reranker.applied, true);
      assert.equal(resRerank.results[0].reranked, true);
      assert.equal(resRerank.results[0].rowId, fx.moIds.newPort, '即使精排打高分，已废止旧《墨》仍绝不能反超新《墨》');

      // 6c. rerankerFn 抛错时优雅降级不崩溃
      const resRerankErr = await echoHybridSearch(db, '硅胶发泡 邵氏硬度', {
        rerankerFn: async () => { throw new Error('onnx session crashed'); },
      });
      assert.equal(resRerankErr.ok, true);
      assert.equal(resRerankErr.reranker.degraded, true);
      assert.ok(resRerankErr.results.length >= 1);
    } finally {
      fx.store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('7. HTTP GET /api/echo/hybrid-search（鉴权+脱敏）与 MCP soul_echo_search(mode=hybrid) 闭环及 42 工具零增殖', async () => {
  // 严格维持 45 个静态 MCP 工具零无序增殖红线（原 42 + soul_echo_topic_card + soul_echo_pulse + soul_companion_bus）
  assert.equal(TOOLS.length, 45);
  for (const added of ['soul_echo_topic_card', 'soul_echo_pulse', 'soul_companion_bus']) {
    assert.ok(TOOLS.some((t) => t.name === added), `missing expected MCP tool: ${added}`);
  }
  const echoSearchDef = TOOLS.find((t) => t.name === 'soul_echo_search');
  assert.ok(echoSearchDef);
  assert.deepEqual(echoSearchDef.inputSchema.properties.mode.enum, ['fts', 'hybrid']);

  assert.equal(isEchoQueryPath('/api/echo/hybrid-search'), true);
  assert.ok(ECHO_QUERY_READ_ROUTES.includes('/api/echo/hybrid-search'));

  const dir = makeTmpDir('as-p0-http-mcp-');
  const prevMetaEnv = process.env.AGENT_SOUL_META_DB;
  let server = null;
  try {
    const fx = buildHybridFixture(dir);
    fx.store.close(); // 释放写句柄，模拟真实只读读面

    const port = await pickFreePort();
    const expectedToken = 'test-p0-auth-token';
    server = http.createServer((req, res) => {
      const wantGuest = req.headers['x-test-guest'] === '1';
      handleEchoQueryHttp(req, res, {
        metaDbPath: fx.dbPath,
        auth: {
          ok: (r) => r.headers['x-soul-token'] === expectedToken,
        },
        ...(wantGuest ? { viewer: { kind: 'guest', role: 'guest' } } : {}),
      }).then((handled) => {
        if (!handled && !res.writableEnded) {
          res.writeHead(404);
          res.end('not found');
        }
      });
    });
    await new Promise((resolve) => server.listen(port, '127.0.0.1', resolve));

    // 7a. 未鉴权 → 401
    const unauth = await httpGet(port, '/api/echo/hybrid-search?q=ECHO_VECTOR_STALE');
    assert.equal(unauth.status, 401);
    assert.equal(unauth.json.code, 'AUTH_REQUIRED');

    // 7b. 鉴权通过 → 200 + 完整混合检索结果
    const authed = await httpGet(
      port,
      '/api/echo/hybrid-search?q=' + encodeURIComponent('现在服务默认监听端口 7000'),
      { 'x-soul-token': expectedToken },
    );
    assert.equal(authed.status, 200);
    assert.equal(authed.json.ok, true);
    assert.equal(authed.json.engine, 'echo-hybrid-p0');
    assert.equal(authed.json.verdict, 'high');
    assert.equal(authed.json.results[0].rowId, fx.moIds.newPort);
    const oldHit = authed.json.results.find((r) => r.rowId === fx.moIds.oldPort);
    assert.ok(oldHit && oldHit.superseded === true && oldHit.supersededBy === fx.moIds.newPort);

    // 7c. 非 owner 访客受众脱敏（绝不泄露 SYNTH_SECRET_KEY 凭据明文）
    const guestRes = await httpGet(
      port,
      '/api/echo/hybrid-search?q=' + encodeURIComponent('测试凭据脱敏用例'),
      { 'x-soul-token': expectedToken, 'x-test-guest': '1' },
    );
    assert.equal(guestRes.status, 200);
    assert.equal(guestRes.text.includes(SYNTH_SECRET_KEY), false, '非 owner 响应不得包含明文 API key');

    // 7d. 负样本 HTTP 返回 abstain + 空结果
    const negHttp = await httpGet(
      port,
      '/api/echo/hybrid-search?q=' + encodeURIComponent('海底火山玄武岩热液口管虫'),
      { 'x-soul-token': expectedToken },
    );
    assert.equal(negHttp.status, 200);
    assert.equal(negHttp.json.verdict, 'abstain');
    assert.equal(negHttp.json.abstained, true);
    assert.equal(negHttp.json.results.length, 0);

    // 7e. MCP soul_echo_search 闭环（mode=hybrid 与默认 mode=fts）
    process.env.AGENT_SOUL_META_DB = fx.dbPath;
    closeEchoReaders();

    const mcpHybridRaw = await callTool('soul_echo_search', {
      query: '现在服务默认监听端口 7000',
      mode: 'hybrid',
      limit: 5,
    });
    const mcpHybrid = JSON.parse(mcpHybridRaw);
    assert.equal(mcpHybrid.ok, true);
    assert.equal(mcpHybrid.mode, 'hybrid');
    assert.equal(mcpHybrid.verdict, 'high');
    assert.ok(typeof mcpHybrid.confidence === 'number' && mcpHybrid.confidence > 0.5);
    assert.equal(mcpHybrid.results[0].rowId, fx.moIds.newPort);
    const mcpOld = mcpHybrid.results.find((r) => r.rowId === fx.moIds.oldPort);
    assert.ok(mcpOld && mcpOld.superseded === true && mcpOld.supersededBy === fx.moIds.newPort);

    // 默认 mode=fts 向后兼容零回归
    const mcpFtsRaw = await callTool('soul_echo_search', {
      query: 'ECHO_VECTOR_STALE',
      limit: 5,
    });
    const mcpFts = JSON.parse(mcpFtsRaw);
    assert.equal(mcpFts.ok, true);
    assert.ok(mcpFts.results.some((r) => r.ptr === 'log:sess-release-261#seq=1'));
  } finally {
    closeEchoReaders();
    if (prevMetaEnv === undefined) delete process.env.AGENT_SOUL_META_DB;
    else process.env.AGENT_SOUL_META_DB = prevMetaEnv;
    if (server) await new Promise((resolve) => server.close(resolve));
    cleanupDir(dir);
  }
});

test('8. 多源窗口向量回退防 ECHO_WINDOW_SOURCE_EMPTY：高 generation 空副源绝不阻断低 generation 主源窗口向量召回', async () => {
  const dir = makeTmpDir('as-p0-multisource-win-');
  try {
    const dbPath = path.join(dir, 'meta.sqlite');
    const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
    store.migrate();
    const db = store.db;
    const now = '2026-12-10T00:00:00.000Z';

    // 注册 2 个 committed 源：src-main (generation=1, 有真实窗口向量) + src-aux-empty (generation=9, 0 条窗口向量)
    const insSrc = db.prepare(`
      INSERT INTO echo_index_sources
        (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
         words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
      VALUES (?, ?, 'echo-index/1', 'log', ?, 'committed', 1, '{"seq":1}', 1, 0, 0, ?, 128, ?, ?, 'test')
    `);
    insSrc.run('src-main-rich', '/virtual/main', 1, sha256('main'), now, now);
    insSrc.run('src-aux-empty', '/virtual/aux', 9, sha256('aux'), now, now);

    const insWord = db.prepare(`
      INSERT INTO echo_words
        (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)
      VALUES (?, ?, 1, ?, ?, 'ws-test', ?, 1, 'test.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
    `);
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
    );

    const mainText = '星海光谱校准记录：采用双缝干涉仪对极光脉冲做亚纳米级基线补偿。';
    const auxText = '副源临时备忘：常规巡检无异常。';
    const mainHash = sha256(mainText);
    const auxHash = sha256(auxText);
    const rMain = Number(insWord.run('src-main-rich', 0, now, 'sess-main', 1, mainText.length, mainText, mainHash).lastInsertRowid);
    const rAux = Number(insWord.run('src-aux-empty', 0, now, 'sess-aux', 1, auxText.length, auxText, auxHash).lastInsertRowid);
    insFts.run(rMain, buildSearchText(mainText).searchText, mainText, 'src-main-rich', 0, 'sess-main', 1);
    insFts.run(rAux, buildSearchText(auxText).searchText, auxText, 'src-aux-empty', 0, 'sess-aux', 1);

    // 仅为低 generation 的主源 src-main-rich 写入句窗向量（高 generation 副源保持 0 条）
    const winModelSpec = {
      modelId: 'test/window-multi-src-v1',
      revision: 'r1',
      modelSha256: sha256('test/window-multi-src-v1'),
      tokenizerSpec: sha256('tok'),
      preprocessSpec: JSON.stringify({ granularity: 'sentence-window', targetChars: 192 }),
      poolingSpec: 'mean',
      normalize: true,
      dimension: 4,
      maxSeqLength: 512,
    };
    const reg = registerEchoVectorModel(db, winModelSpec, { preferMetaOnly: true });
    const vec = new Float32Array([0.8, 0.6, 0, 0]);
    putWindowVectors(db, 'src-main-rich', reg.modelKey, 4, [{
      wordOrd: 0,
      windowOrd: 0,
      charStart: 0,
      charEnd: mainText.length,
      text: mainText,
      sourceContentHash: mainHash,
      vector: vec,
    }], { mode: 'replace', preferMetaOnly: true });

    try {
      // 不传 echoSourceId：必须自动跳过高 generation 空副源，命中主源窗口向量且不降级！
      const res = await echoHybridSearch(db, '星海光谱校准 极光脉冲补偿', {
        queryVector: new Float32Array([0.8, 0.6, 0, 0]),
        preferMetaOnly: true,
      });
      assert.equal(res.ok, true);
      assert.equal(res.channels.vector.available, true, '有非空主源时 vector 通道必须保持 available');
      assert.equal(res.channels.vector.degraded, false, '有非空主源时不应因空副源而降级');
      assert.deepEqual(res.channels.vector.coveredSources, ['src-main-rich']);
      assert.deepEqual(res.channels.vector.skippedEmptySources, ['src-aux-empty']);
      const hit = res.results.find((r) => r.ptr === 'log:sess-main#seq=1');
      assert.ok(hit, '应命中主源结果');
      assert.ok(hit.channels.includes('vector'), '主源结果必须携带 vector 通道命中');

      // 显式指定空副源时，诚实报告 ECHO_WINDOW_SOURCE_EMPTY 降级
      const emptyOnly = await echoHybridSearch(db, '星海光谱校准', {
        echoSourceId: 'src-aux-empty',
        modelKey: reg.modelKey,
        queryVector: new Float32Array([0.8, 0.6, 0, 0]),
        preferMetaOnly: true,
      });
      assert.equal(emptyOnly.channels.vector.available, false);
      assert.equal(emptyOnly.channels.vector.degraded, true);
      assert.equal(emptyOnly.channels.vector.reason, 'ECHO_WINDOW_SOURCE_EMPTY');
    } finally {
      store.close();
    }
  } finally {
    cleanupDir(dir);
  }
});

test('9. CLI flag 精确符号召回与跨表级联废止时间/否定守卫回归', async () => {
  const iCli = classifyQueryIntent('隐私守卫 CLI 的 --check-dir 加上 --check-ids 有什么效果？');
  assert.equal(iCli.intent, 'exact_symbol');
  assert.ok(iCli.exactSymbols.includes('--check-dir'));
  assert.ok(iCli.exactSymbols.includes('--check-ids'));

  const iNeg = classifyQueryIntent('为什么纯 ASCII 查询不允许走 FTS5 整词预筛？');
  assert.equal(iNeg.hasNegation, true);
  assert.ok(iNeg.negationTerms.includes('不允许'));
});
