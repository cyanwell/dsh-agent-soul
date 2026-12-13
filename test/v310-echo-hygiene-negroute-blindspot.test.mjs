// test/v310-echo-hygiene-negroute-blindspot.test.mjs —— ECHO v3.1 卫生治理 / 条件负路由 / 盲区地图端到端验收
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';

import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import {
  classifyEchoText,
  isInjectedText,
  isSecondhandTranscript,
  stripPromptWrappers,
  injectedSqlWhere,
} from '../src/db/echo-injection-guard.mjs';
import * as echoWindows from '../src/db/echo-windows.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createMemoryFitnessStore, FITNESS_TIERS } from '../src/db/echo-fitness.mjs';
import {
  scanEchoHygiene,
  purifyEchoHygiene,
  restoreEchoHygiene,
  loadActiveQuarantinedSet,
  getHygieneSummary,
} from '../src/memory/echo-hygiene.mjs';
import {
  setLedgerCondition,
  listLedgerConditions,
  getConditionsByMoId,
  extractInlineNegativeConditions,
  evaluateNegativeCondition,
} from '../src/memory/echo-conditions.mjs';
import {
  normalizeBlindspotTopic,
  createBlindspotStore,
} from '../src/memory/echo-blindspot.mjs';
import {
  createEchoMemoryKernel,
  formatReflexTailSection,
} from '../src/memory/echo-kernel.mjs';
import {
  handleEchoQueryHttp,
  isEchoQueryPath,
} from '../src/web/echo-query-http.mjs';
import {
  classifyHttp,
  HTTP_GET_READ_ROUTES,
} from '../src/security/write-manifest.mjs';

function seedV31MetaDb() {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v31-test-'));
  const dbPath = path.join(tmpDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-11T00:00:00.000Z';

  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-v31', '/virtual/v31', 'echo-index/1', 'log', 1, 'committed', 8, '{"seq":8}', 8, 0, 0,
            'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb', 2048, ?, ?, 'test')
  `).run(now, now);

  const sha = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');
  const insertWord = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-v31', ?, ?, ?, ?, 'ws-v31', ?, 1, 'v31.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const insertFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  const words = [
    [0, 'sess-clean', 1, '2026-12-10T10:00:00.000Z', '关于 ECHO 神经反射弧：我们在 v3.0 实现了 L0 脊髓反射与 L1 混合直觉，目标响应低于 30ms。'],
    [1, 'sess-dirty', 2, '2026-12-10T10:01:00.000Z', '（你记得这些事，方括号里是什么时候的事）：[2026-12-10] 关于 ECHO 神经反射弧的自动回忆块。'],
    [2, 'sess-dirty', 3, '2026-12-10T10:02:00.000Z', '[测试群友] 【群聊 900001】刚才新说的（1 条）\n[1] 测试群友(1000001)：那echo神经反射弧呢？'],
    [3, 'sess-dirty', 4, '2026-12-10T10:03:00.000Z', '把这一段当成整体来回：大多数时候直接说就行。只有想专门接其中某一条，才在那句话开头写 <reply:编号>。关于 ECHO 神经反射弧。'],
    [4, 'sess-dirty', 5, '2026-12-10T10:04:00.000Z', '<system_reminder>系统注入：请勿忽略 ECHO 神经反射弧状态。</system_reminder>'],
    [5, 'sess-clean', 6, '2026-12-10T10:05:00.000Z', '用户真实原话：今天测试了 ECHO 神经反射弧的延迟与吞吐表现，整体表现很稳。<system_reminder>附注：只读检查</system_reminder>'],
    [6, 'sess-cond', 7, '2026-12-10T10:06:00.000Z', '本地编译提示：请使用 PowerShell 5.1 的分号分隔命令。不适用于：Linux 容器环境、macOS 构建机。'],
    [7, 'sess-clean', 8, '2026-12-10T10:07:00.000Z', '讨论回溯：刚才看到「ECHO L1 神经召回 · 120ms · conf=0.81」运行非常顺畅。'],
  ];

  for (const [ord, sess, seq, t, txt] of words) {
    const rid = Number(insertWord.run(ord, ord + 1, t, sess, seq, txt.length, txt, sha(txt)).lastInsertRowid);
    const built = buildSearchText(txt);
    insertFts.run(rid, built.searchText, txt, 'src-v31', ord, sess, seq);
  }

  const insMo = db.prepare('INSERT INTO mo_ledger (t, type, text, by, by_user) VALUES (?, ?, ?, ?, 0)');
  const mo1 = Number(insMo.run('2026-12-08T10:00:00.000Z', 'fact', '缓存调优原则：将 SQLite cache_size 调高至 64MB 可显著加速热查询。', 'test').lastInsertRowid);
  const moDup = Number(insMo.run('2026-12-09T10:00:00.000Z', 'fact', '缓存调优原则：将 SQLite cache_size 调高至 64MB 可显著加速热查询。', 'test').lastInsertRowid);
  const moWin = Number(insMo.run('2026-12-10T10:00:00.000Z', 'fact', '端口诊断方案：使用 netstat -ano 结合 Get-Process 定位占用端口进程。', 'test').lastInsertRowid);
  const moUnix = Number(insMo.run('2026-12-10T10:10:00.000Z', 'fact', '端口诊断方案：使用 lsof -i 与 ss -tulpn 排查监听端口冲突。仅适用于：Linux、macOS。', 'test').lastInsertRowid);

  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  return {
    tmpDir,
    dbPath,
    store,
    db,
    mo1,
    moDup,
    moWin,
    moUnix,
    cleanup() {
      try { store.close(); } catch {}
      try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
    },
  };
}

test('1. echo-injection-guard 单一真相源分类、精细 <system_reminder> 区分与 echo-windows 兼容', () => {
  // 1a. injection 全部覆盖
  const injCases = [
    '（你记得这些事，方括号里是什么时候的事）：[2026-12-01] 测试',
    '你记得这些事，方括号里是什么时候的事',
    '<runtime_tail>[ECHO L1 神经召回]</runtime_tail>',
    '[ECHO L1 神经召回 · 25ms · conf=0.80] 命中 2 条',
    '[ECHO L0 脊髓反射 · 1ms] 红线命中',
    '<system_reminder>整条都是系统提醒块</system_reminder>',
    '<system-reminder>legacy reminder</system-reminder>',
    'Current runtime context. cwd=/tmp',
    'Instructions from: AGENTS.md',
    'Image-gen workbench canvas: ready',
    '[MNEMON] hot memory',
    '⛬ 压缩索引 #1',
    '把这一段当成整体来回：请简洁回复',
    '大多数时候直接说就行。只有想专门接其中某一条',
    '如需单独回复请写 <reply:编号> 或 <at:QQ号>',
    '以下记忆由系统自动注入，请参考',
    '=== 相关记忆 ===',
    '<CONTEXT_SUMMARY>摘要</CONTEXT_SUMMARY>',
    '【系统提示】当前为只读模式',
  ];
  for (const sample of injCases) {
    const cls = classifyEchoText(sample);
    assert.equal(cls.kind, 'injection', `应判为 injection: ${sample}`);
    assert.equal(isInjectedText(sample), true, `isInjectedText 应为 true: ${sample}`);
    assert.ok(cls.pattern, '应返回命中模式标识');
  }

  // 1b. 审慎区分：末尾仅附少量 <system_reminder> 的真实人话绝不误杀
  const userWithFootNote = '今天我们把 ECHO 神经反射弧的延迟从两秒压到了二十毫秒，顺便修掉了缓存问题。<system_reminder>附注</system_reminder>';
  assert.equal(classifyEchoText(userWithFootNote).kind, 'dialogue');
  assert.equal(isInjectedText(userWithFootNote), false);
  assert.ok(!stripPromptWrappers(userWithFootNote).includes('<system_reminder>'));

  // 1c. 用户聊天中讨论「ECHO L1 神经召回」不带方括号不误杀
  const discussion = '刚才看到「ECHO L1 神经召回 · 120ms · conf=0.81」运行非常顺畅。';
  assert.equal(classifyEchoText(discussion).kind, 'dialogue');

  // 1d. secondhand_transcript 精准识别
  const transcriptCases = [
    '[测试用户] 【群聊 900001】刚才新说的（2 条）\n[1] 甲(1000001)：你好',
    '【群聊 900001】之前在聊\n[1] 乙(1000002)：上次那个方案',
    '【私聊 900002】刚才新说的（1 条）\n[1] 丙(1000003)：晚上好',
  ];
  for (const t of transcriptCases) {
    const cls = classifyEchoText(t);
    assert.equal(cls.kind, 'secondhand_transcript', `应判为 secondhand_transcript: ${t}`);
    assert.equal(isSecondhandTranscript(t), true);
  }

  // 1e. echo-windows.mjs 导出兼容与 SQL 谓词可用
  assert.equal(echoWindows.isInjectedText, isInjectedText);
  assert.equal(echoWindows.injectedSqlWhere, injectedSqlWhere);
  assert.ok(Array.isArray(echoWindows.INJECTED_PREFIXES) && echoWindows.INJECTED_PREFIXES.length >= 6);
  const whereSql = injectedSqlWhere('text');
  assert.ok(whereSql.includes('LIKE'));
});

test('2. echo-hygiene 零 DELETE 可逆治理、只读库安全与混合检索三面隔离', async () => {
  const env = seedV31MetaDb();
  try {
    const origWordsCount = env.db.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n;
    const origMoCount = env.db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n;

    // 2a. 只读连接扫描与查隔离表绝不抛错（此时尚未建 echo_hygiene_quarantine 表）
    const roStore = openMetaStore({ path: env.dbPath, mode: 'readonly' });
    try {
      assert.equal(loadActiveQuarantinedSet(roStore.db).size, 0);
      assert.equal(getHygieneSummary(roStore.db).quarantinedCount, 0);
      const scanRo = scanEchoHygiene(roStore.db, { sampleLimit: 100 });
      assert.equal(scanRo.ok, true);
      assert.equal(scanRo.findings.injection, 3);
      assert.equal(scanRo.findings.secondhand_transcript, 1);
      assert.equal(scanRo.findings.duplicate_mo, 1);
      assert.ok(scanRo.samples.length > 0);
      // 确认样例已脱敏（7 位号码被替换）
      assert.ok(scanRo.samples.every((s) => !s.preview.includes('1000001')));
    } finally {
      roStore.close();
    }

    // 2b. 默认检索自动过滤 injection 与 secondhand_transcript，保留真实人话与带附注的真实人话
    const searchClean = await echoHybridSearch(env.db, 'ECHO 神经反射弧 延迟', { limit: 10 });
    assert.equal(searchClean.abstained, false);
    const cleanPtrs = searchClean.results.map((r) => r.ptr);
    assert.ok(cleanPtrs.includes('log:sess-clean#seq=1'), '真实人话应命中');
    assert.ok(cleanPtrs.includes('log:sess-clean#seq=6'), '末尾带少量 <system_reminder> 附注的真实人话不应误杀');
    assert.ok(!cleanPtrs.includes('log:sess-dirty#seq=2'), '记忆回灌注入块必须过滤');
    assert.ok(!cleanPtrs.includes('log:sess-dirty#seq=3'), '二手群聊转录必须过滤');
    assert.ok(!cleanPtrs.includes('log:sess-dirty#seq=4'), '群聊回复说明书必须过滤');
    assert.ok(!cleanPtrs.includes('log:sess-dirty#seq=5'), '整块 <system_reminder> 必须过滤');
    assert.ok(searchClean.meta.hygieneFiltered.injection >= 1);
    assert.ok(searchClean.meta.hygieneFiltered.secondhand_transcript >= 1);

    // 2c. 显式打开 includeInjected / includeTranscripts 时原话仍可 100% 召回
    const searchAll = await echoHybridSearch(env.db, 'ECHO 神经反射弧', {
      limit: 10,
      includeInjected: true,
      includeTranscripts: true,
    });
    const allPtrs = searchAll.results.map((r) => r.ptr);
    assert.ok(allPtrs.includes('log:sess-dirty#seq=2'));
    assert.ok(allPtrs.includes('log:sess-dirty#seq=3'));

    // 2d. dryRun 试运行不写表
    const dry = purifyEchoHygiene(env.db, { dryRun: true, limit: 100 });
    assert.equal(dry.ok, true);
    assert.equal(dry.dryRun, true);
    assert.equal(dry.quarantinedAdded, 5); // 3 injection + 1 secondhand_transcript + 1 duplicate_mo
    assert.equal(dry.totalQuarantined, 0);

    // 2e. 真正执行 purify：写入旁路表 + 温和沉降 fitnessStore + 零 DELETE 原表
    const fitnessStore = createMemoryFitnessStore({ inMemory: true });
    const purified = purifyEchoHygiene(env.db, { dryRun: false, limit: 100, fitnessStore, verifiedHumanAction: true });
    assert.equal(purified.ok, true);
    assert.equal(purified.quarantinedAdded, 5);
    assert.equal(purified.totalQuarantined, 5);
    assert.equal(purified.demotedCount, 5);
    assert.equal(fitnessStore.isDormant('log:sess-dirty#seq=2'), true);
    assert.equal(fitnessStore.get('log:sess-dirty#seq=2').tier, FITNESS_TIERS.L2);

    // 严格验证：原话零删除！
    assert.equal(env.db.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n, origWordsCount);
    assert.equal(env.db.prepare('SELECT COUNT(*) AS n FROM mo_ledger').get().n, origMoCount);

    // 隔离后即便 includeInjected=true，默认也尊重 quarantine 旁路表
    const afterPurify = await echoHybridSearch(env.db, 'SQLite cache_size 64MB', { limit: 10 });
    const moPtrs = afterPurify.results.filter((x) => x.kind === 'mo_ledger').map((x) => x.ptr);
    assert.ok(moPtrs.includes('墨:' + env.moDup), '较新《墨》应保留');
    assert.ok(!moPtrs.includes('墨:' + env.mo1), '旧重复副本已被旁路隔离');

    // 2f. 可逆恢复（单条 + 全量）
    const rOne = restoreEchoHygiene(env.db, { ptrs: ['墨:' + env.mo1] });
    assert.equal(rOne.restoredCount, 1);
    assert.equal(rOne.totalQuarantined, 4);

    const rAll = restoreEchoHygiene(env.db, { all: true });
    assert.equal(rAll.restoredCount, 4);
    assert.equal(rAll.totalQuarantined, 0);
    assert.equal(loadActiveQuarantinedSet(env.db).size, 0);
  } finally {
    env.cleanup();
  }
});

test('3. echo-conditions 条件级负路由（旁路表 + 内联提取 + 检索剔除 + MO_APPEND_ONLY 零触碰）', async () => {
  const env = seedV31MetaDb();
  try {
    // 3a. 内联提取
    const inline = extractInlineNegativeConditions('本策略用于快速打包。不适用于：生产环境、Linux 容器；仅适用于：本地开发。');
    assert.deepEqual(inline.notApplicableWhen, ['生产环境', 'Linux 容器']);
    assert.deepEqual(inline.applicableWhen, ['本地开发']);

    // 3b. 旁路表写入（绝不触碰 mo_ledger MO_APPEND_ONLY）
    const saved = setLedgerCondition(env.db, {
      moId: env.moWin,
      notApplicableWhen: ['Linux 服务器', 'macOS'],
      applicableWhen: ['Windows'],
      note: 'netstat -ano + Get-Process 仅用于 Windows',
    });
    assert.equal(saved.ok, true);
    assert.equal(saved.condition.moId, env.moWin);
    assert.equal(listLedgerConditions(env.db).length, 1);
    assert.equal(getConditionsByMoId(env.db).has(env.moWin), true);

    // 3c. evaluateNegativeCondition 单元测试
    const evalHit = evaluateNegativeCondition('我在 Linux 服务器上端口诊断怎么做？', '', saved.condition);
    assert.equal(evalHit.excluded, true);
    assert.equal(evalHit.reason, 'not_applicable_when');

    const evalSafe = evaluateNegativeCondition('Windows 下端口诊断怎么做？', '', saved.condition);
    assert.equal(evalSafe.excluded, false);

    // 白名单互斥检验（moUnix 写了 "仅适用于：Linux、macOS"，在 Windows 查询下应负路由排除）
    const unixInline = extractInlineNegativeConditions('仅适用于：Linux、macOS。');
    const evalMutex = evaluateNegativeCondition('Windows 电脑上端口冲突怎么查？', '', unixInline);
    assert.equal(evalMutex.excluded, true);
    assert.equal(evalMutex.reason, 'outside_applicable_when');

    // 泛问不带环境词时不误排除白名单
    const evalGeneric = evaluateNegativeCondition('端口诊断方案有哪些？', '', unixInline);
    assert.equal(evalGeneric.excluded, false);

    // 3d. 接入 echoHybridSearch：在 Linux 服务器场景查询端口诊断，应剔除 Windows 专属《墨》并保留 Linux/macOS《墨》
    const resLinux = await echoHybridSearch(env.db, 'Linux 服务器上端口诊断方案怎么排查端口占用？', { limit: 10 });
    assert.equal(resLinux.abstained, false);
    const linuxPtrs = resLinux.results.map((r) => r.ptr);
    assert.ok(linuxPtrs.includes('墨:' + env.moUnix), '适用场景《墨》应召回');
    assert.ok(!linuxPtrs.includes('墨:' + env.moWin), '命中 notApplicableWhen 的 Windows《墨》应被负路由剔除');
    assert.ok(
      resLinux.meta.excludedByNegativeCondition.some((x) => x.ptr === '墨:' + env.moWin),
      'meta.excludedByNegativeCondition 应记录被负路由剔除的条目',
    );

    // 3e. 对话中的内联 "不适用于：Linux 容器环境" 也应在融合阶段生效
    const resInline = await echoHybridSearch(env.db, 'Linux 容器环境里本地编译提示用什么分隔命令？', { limit: 10 });
    assert.ok(
      !resInline.results.some((r) => r.ptr === 'log:sess-cond#seq=7'),
      '内联不适用条件命中时应剔除该对话条目',
    );
    assert.ok(
      resInline.meta.excludedByNegativeCondition.some((x) => x.ptr === 'log:sess-cond#seq=7'),
    );
  } finally {
    env.cleanup();
  }
});

test('4. echo-blindspot 元认知盲区地图持久化、self_check 与 echo-kernel 自动解盲闭环', async () => {
  const env = seedV31MetaDb();
  try {
    // 4a. 主题键归一化
    assert.equal(normalizeBlindspotTopic('请问 Kubernetes Ingress 证书续签怎么配置？'), 'kubernetes ingress 证书续签');

    // 4b. 持久化与重启恢复
    const bs1 = createBlindspotStore({ dataDir: env.tmpDir });
    bs1.recordAbstain({ query: '请问 QuantumMesh 量子路由表怎么配置？', reason: 'no_hit', sessionId: 's1', confidence: 0.05 });
    bs1.recordAbstain({ query: 'QuantumMesh 量子路由表在哪里改？', reason: 'no_hit', sessionId: 's1', confidence: 0.08 });
    const chk1 = bs1.selfCheck('帮我查一下 QuantumMesh 量子路由表');
    assert.equal(chk1.hitBlindspot, true);
    assert.equal(chk1.abstainCount, 2);
    assert.ok(chk1.advisory && chk1.advisory.includes('切勿编造'));

    const bsReloaded = createBlindspotStore({ dataDir: env.tmpDir });
    const ov = bsReloaded.getBlindspotOverview(20);
    assert.equal(ov.openCount, 1);
    assert.equal(ov.items[0].abstainCount, 2);
    assert.ok(ov.items[0].samples.length <= 3);

    // 高置信度命中自动解盲
    const autoRes = bsReloaded.markResolvedByRecall({
      query: 'QuantumMesh 量子路由表',
      topPtr: '墨:99',
      confidence: 0.85,
    });
    assert.equal(autoRes.resolved, true);
    assert.equal(bsReloaded.getBlindspotOverview(20).openCount, 0);
    assert.equal(bsReloaded.getBlindspotOverview(20).resolvedCount, 1);

    // 4c. echo-kernel 集成：连续弃权生成 blindspotAdvisory，formatReflexTailSection 输出诚实盲区自检
    const kernel = createEchoMemoryKernel({
      dataDir: env.tmpDir,
      db: env.db,
    });
    const rMiss1 = await kernel.recall({ sessionId: 's-bs', query: 'HyperFlux 量子总线配额是多少？' });
    assert.equal(rMiss1.abstained, true);
    // 首次弃权不喧宾夺主，formatReflexTailSection 返回 null
    assert.equal(formatReflexTailSection(rMiss1), null);

    const rMiss2 = await kernel.recall({ sessionId: 's-bs', query: 'HyperFlux 量子总线配额怎么查？' });
    assert.equal(rMiss2.abstained, true);
    assert.ok(rMiss2.blindspotAdvisory, '二次命中盲区应附带诚实自检提示');
    const tail = formatReflexTailSection(rMiss2);
    assert.ok(tail && tail.text.includes('认知盲区自检'));

    // 人工解盲
    const resolved = kernel.resolveBlindspot(rMiss2.blindspot.topic);
    assert.equal(resolved.ok, true);
    assert.equal(resolved.resolved, true);

    const v31Ov = kernel.getV31Overview();
    assert.equal(v31Ov.ok, true);
    assert.equal(v31Ov.version, 'echo/3.1');
    assert.ok(v31Ov.blindspots.resolvedCount >= 2);
    kernel.close();
  } finally {
    env.cleanup();
  }
});

test('5. HTTP /api/echo/v31/* 契约、write-manifest 只读门禁与鉴权端到端', async () => {
  const env = seedV31MetaDb();
  const token = 'test-v31-token';

  // 5a. write-manifest 静态分类验证
  for (const r of ['/api/echo/v31/overview', '/api/echo/v31/conditions', '/api/echo/v31/blindspots']) {
    assert.ok(HTTP_GET_READ_ROUTES.includes(r), `${r} 应登记在 HTTP_GET_READ_ROUTES`);
    assert.equal(classifyHttp('GET', r).verdict, 'read');
    assert.equal(isEchoQueryPath(r), true);
  }
  for (const r of [
    '/api/echo/v31/hygiene/scan',
    '/api/echo/v31/hygiene/purify',
    '/api/echo/v31/hygiene/restore',
    '/api/echo/v31/conditions',
    '/api/echo/v31/blindspots/resolve',
  ]) {
    assert.equal(classifyHttp('POST', r).verdict, 'write', `POST ${r} 应归类为 write`);
    assert.equal(isEchoQueryPath(r), true);
  }

  let readonlyFlag = false;
  const kernel = createEchoMemoryKernel({
    dataDir: env.tmpDir,
    metaDbPath: env.dbPath,
  });
  // 预造一条盲区供 HTTP 路由解盲验证
  await kernel.recall({ sessionId: 'http-bs', query: 'NebulaGrid 调度参数在哪？' });

  const server = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, {
      metaDbPath: env.dbPath,
      dataDir: env.tmpDir,
      echoKernel: kernel,
      readonly: readonlyFlag,
      auth: {
        ok: (r) => r.headers['x-soul-token'] === token,
      },
    });
    if (!handled) {
      res.writeHead(404);
      res.end();
    }
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;
  const authHeaders = { 'Content-Type': 'application/json', 'x-soul-token': token };

  try {
    // 5b. 无鉴权 POST 返回 401
    const unauth = await fetch(`${base}/api/echo/v31/hygiene/purify`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ dryRun: true }),
    });
    assert.equal(unauth.status, 401);

    // 5c. GET /api/echo/v31/overview（无 token 返回 401，带 token 返回 200）
    const ovUnauth = await fetch(`${base}/api/echo/v31/overview`);
    assert.equal(ovUnauth.status, 401);
    const ov1 = await fetch(`${base}/api/echo/v31/overview`, { headers: { 'x-soul-token': token } }).then((r) => r.json());
    assert.equal(ov1.ok, true);
    assert.equal(ov1.version, 'echo/3.1');
    assert.equal(typeof ov1.hygiene.quarantinedCount, 'number');
    assert.equal(typeof ov1.conditions.count, 'number');
    assert.equal(ov1.blindspots.openCount, 1);

    // 5d. POST /api/echo/v31/hygiene/scan -> purify -> restore
    const scanRes = await fetch(`${base}/api/echo/v31/hygiene/scan`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({ sampleLimit: 200 }),
    }).then((r) => r.json());
    assert.equal(scanRes.ok, true);
    assert.equal(scanRes.findings.injection, 3);
    assert.equal(scanRes.findings.secondhand_transcript, 1);

    const purifyRes = await fetch(`${base}/api/echo/v31/hygiene/purify`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({ dryRun: false, limit: 100 }),
    }).then((r) => r.json());
    assert.equal(purifyRes.ok, true);
    assert.equal(purifyRes.totalQuarantined, 5);

    const restoreRes = await fetch(`${base}/api/echo/v31/hygiene/restore`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({ all: true }),
    }).then((r) => r.json());
    assert.equal(restoreRes.ok, true);
    assert.equal(restoreRes.restoredCount, 5);
    assert.equal(restoreRes.totalQuarantined, 0);

    // 5e. POST & GET /api/echo/v31/conditions
    const condPost = await fetch(`${base}/api/echo/v31/conditions`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({
        moId: env.moWin,
        notApplicableWhen: ['Linux 服务器'],
        applicableWhen: ['Windows'],
        note: 'http-test',
      }),
    }).then((r) => r.json());
    assert.equal(condPost.ok, true);
    assert.equal(condPost.condition.moId, env.moWin);

    const condGet = await fetch(`${base}/api/echo/v31/conditions`, { headers: { 'x-soul-token': token } }).then((r) => r.json());
    assert.equal(condGet.ok, true);
    assert.equal(condGet.count, 1);

    // 5f. GET /api/echo/v31/blindspots & POST /api/echo/v31/blindspots/resolve
    const bsGet = await fetch(`${base}/api/echo/v31/blindspots`, { headers: { 'x-soul-token': token } }).then((r) => r.json());
    assert.equal(bsGet.ok, true);
    assert.equal(bsGet.openCount, 1);
    const topicToResolve = bsGet.items[0].topic;

    const bsResolve = await fetch(`${base}/api/echo/v31/blindspots/resolve`, {
      method: 'POST',
      headers: authHeaders,
      body: JSON.stringify({ topic: topicToResolve }),
    }).then((r) => r.json());
    assert.equal(bsResolve.ok, true);
    assert.equal(bsResolve.resolved, true);

    // 5g. 只读模式门禁：写路由一律 403 SOUL_READONLY，读路由仍 200
    readonlyFlag = true;
    for (const [ep, payload] of [
      ['/api/echo/v31/hygiene/purify', { dryRun: false }],
      ['/api/echo/v31/hygiene/restore', { all: true }],
      ['/api/echo/v31/conditions', { moId: env.moWin, notApplicableWhen: ['x'] }],
      ['/api/echo/v31/blindspots/resolve', { topic: topicToResolve }],
    ]) {
      const resp = await fetch(`${base}${ep}`, {
        method: 'POST',
        headers: authHeaders,
        body: JSON.stringify(payload),
      });
      assert.equal(resp.status, 403, `只读模式下 POST ${ep} 应返回 403`);
      const data = await resp.json();
      assert.equal(data.code, 'SOUL_READONLY');
    }

    const ovRo = await fetch(`${base}/api/echo/v31/overview`, { headers: { 'x-soul-token': token } });
    assert.equal(ovRo.status, 200);
  } finally {
    await new Promise((resolve) => server.close(resolve));
    kernel.close();
    env.cleanup();
  }
});
