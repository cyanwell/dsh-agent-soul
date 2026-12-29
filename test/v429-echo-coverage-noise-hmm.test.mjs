// test/v429-echo-coverage-noise-hmm.test.mjs
// AgentSoul v4.2.9-preview.1 · ECHO 全源覆盖、摘要面分流、系统噪音净化与 HMM 双轨校准专项验收
// 全程仅使用 os.tmpdir() 隔离临时目录，绝不污染生产数据。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import {
  INJECTED_PREFIXES,
  INJECTED_BODY_SUBSTRINGS,
  classifyEchoWordContent,
  isInjectedText,
} from '../src/db/echo-injection-guard.mjs';
import {
  TOOL_REF_RE,
  isToolFrame,
  isNonDialogueNoiseFrame,
  detectBatchTemplates,
} from '../src/db/echo-tool-compact.mjs';
import { toAgyFrames } from '../src/migrate/antigravity.mjs';
import { runV4EchoSync } from '../tools/echo-v4-sync.mjs';
import { createEchoLive } from '../src/organs/echo-live.mjs';
import {
  registerEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../src/db/echo-vectors.mjs';
import {
  ensureGraphSchema,
  syncGraph,
  echoGraphSearch,
  MO_GRAPH_SID,
  encodeEdgeTarget,
} from '../src/db/echo-graph.mjs';
import {
  DEFAULT_HMM_CONFIG,
  createEchoGraphHmmTracker,
} from '../src/db/echo-graph-hmm.mjs';
import {
  createHmmActiveDispatcher,
  renderActiveChainBlock,
} from '../src/organs/hmm-active-dispatcher.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');

function makeTmpDir(prefix = 'as-v429-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function unitVec(dim, hotIdx) {
  const v = new Float32Array(dim);
  v[hotIdx % dim] = 1.0;
  return v;
}

// ── 1. 入库与分类去噪单一真相源 ───────────────────────────────────────────

test('1. 去噪分类：<SYSTEM_MESSAGE>/纯[tool_calls]/> ⛬/[TOOL_REF]/toAgyFrames 事件分流', () => {
  for (const pfx of [
    'The following is a <SYSTEM_MESSAGE>',
    '<SYSTEM_MESSAGE>',
    '[TOOL_REF ',
    '> ⛬ 压缩索引',
    '> ⛬ 会话检查点',
    '> ⛬ 内嵌 Harness 检查点摘要',
  ]) {
    assert.ok(INJECTED_PREFIXES.includes(pfx), `INJECTED_PREFIXES 缺少 ${pfx}`);
    assert.equal(classifyEchoWordContent({ text: pfx + ' payload', role: 'user' }), 'injection', `${pfx} 应分类为 injection`);
    assert.equal(isInjectedText(pfx + ' payload'), true, `${pfx} 的 isInjectedText 应为 true`);
  }

  for (const sub of ['The following is a <SYSTEM_MESSAGE>', '[tool trace truncated:']) {
    assert.ok(INJECTED_BODY_SUBSTRINGS.includes(sub), `INJECTED_BODY_SUBSTRINGS 缺少 ${sub}`);
    const body = '前文普通说明\n' + sub + ' 中间截断细节';
    assert.equal(isInjectedText(body), true, `${sub} 应触发 isInjectedText`);
    assert.equal(classifyEchoWordContent({ text: body, role: 'assistant' }), 'injection');
  }

  // P2-3 回归：正文正常讨论 <SYSTEM_MESSAGE> 标签不得被误杀为 injection
  const normalMention = '今天排查 echo-injection-guard 时发现，我们在讨论 <SYSTEM_MESSAGE> 标签过滤边界。';
  assert.equal(isInjectedText(normalMention), false, '正文提及 <SYSTEM_MESSAGE> 的真实人话不得触发 isInjectedText');
  assert.equal(classifyEchoWordContent({ text: normalMention, role: 'user' }), 'dialogue');
  assert.equal(classifyEchoWordContent({ text: normalMention, role: 'assistant' }), 'dialogue');

  // assistant 剥离 [tool_calls]/[thinking] 后剩余 < 10 字符 → other
  assert.equal(
    classifyEchoWordContent({ role: 'assistant', text: '[tool_calls] read_file, edit_file' }),
    'other',
    '纯 [tool_calls] 轨迹应归类为 other',
  );
  assert.equal(
    classifyEchoWordContent({ role: 'assistant', text: '[thinking] check file\n[tool_calls] run_command\n好的' }),
    'other',
    '剥离 [thinking]/[tool_calls] 后不足 10 字应归类为 other',
  );
  assert.equal(
    classifyEchoWordContent({ role: 'assistant', text: '已经完成端口 7310 冲突排查，问题已修复。\n[tool_calls] run_command' }),
    'dialogue',
    '含完整自然语言回复 + 工具轨迹仍应归类为 dialogue',
  );
  assert.equal(
    classifyEchoWordContent({ role: 'assistant', text: '好的，明白' }),
    'dialogue',
    '不含工具标记的正常短回复不误杀',
  );

  // echo-tool-compact：TOOL_REF_RE + system role/kind + isNonDialogueNoiseFrame
  assert.equal(TOOL_REF_RE.test('[TOOL_REF id=t1]'), true);
  assert.equal(isToolFrame({ role: 'user', kind: 'human', text: '[TOOL_REF id=t1] 输出已外置' }), true);
  assert.equal(isToolFrame({ role: 'system', kind: 'system', text: '短系统消息' }), true);
  assert.equal(isToolFrame({ role: 'assistant', kind: 'message', text: '正常自然对话内容' }), false);
  assert.equal(isNonDialogueNoiseFrame({ content_class: 'other', role: 'assistant', text: '任意文本' }), true);
  assert.equal(isNonDialogueNoiseFrame({ content_class: 'dialogue', role: 'assistant', text: '正常对话' }), false);

  // antigravity.mjs：PLANNER_RESPONSE 无自然语言 content 时输出 type:'event'
  const { frames } = toAgyFrames([
    { step_index: 1, type: 'PLANNER_RESPONSE', content: '', tool_calls: [{ name: 'read_file' }] },
    { step_index: 2, type: 'PLANNER_RESPONSE', content: '', thinking: '内部推理链草稿' },
    { step_index: 3, type: 'PLANNER_RESPONSE', content: '这是自然语言总结回复。', tool_calls: [{ name: 'edit_file' }] },
  ]);
  assert.equal(frames.length, 3);
  assert.equal(frames[0].type, 'event', '仅有 tool_calls 的 PLANNER_RESPONSE 应输出 event');
  assert.equal(frames[1].type, 'event', '仅有 thinking 的 PLANNER_RESPONSE 应输出 event');
  assert.equal(frames[2].type, 'assistant', '含自然语言 content 的 PLANNER_RESPONSE 保持 assistant');
});

// ── 2. echo-v4-sync 摘要面分流 + echo-live 前缀与解耦建窗 ──────────────────

test('2. echo-v4-sync 分流 summary / compaction.summary 到 summaries.jsonl 且不写进 words.jsonl + echo-live 解耦触发', async () => {
  const dir = makeTmpDir('as-v429-v4sync-');
  try {
    const dbPath = path.join(dir, 'meta.sqlite');
    const sessionsRoot = path.join(dir, 'sessions');
    const sessDir = path.join(sessionsRoot, 's_native_demo');
    fs.mkdirSync(sessDir, { recursive: true });

    const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
    store.migrate();
    store.close();

    const framesFile = path.join(sessDir, 'frames.jsonl');
    const gen1Lines = [
      JSON.stringify({ type: 'session', id: 's_native_demo', t: Date.parse('2026-12-15T01:00:00Z') }),
      JSON.stringify({ seq: 1, type: 'user', t: Date.parse('2026-12-15T01:00:01Z'), text: '帮我分析氧化锆烧结炉的保温温度曲线。' }),
      JSON.stringify({ seq: 2, type: 'assistant', t: Date.parse('2026-12-15T01:00:02Z'), text: '氧化锆坯体建议 1150 度预烧，主烧结 1450 度保温 4 小时。' }),
      JSON.stringify({
        seq: 3,
        type: 'summary',
        cmpId: 'cmp-native-001',
        t: Date.parse('2026-12-15T01:00:03Z'),
        coveredFromSeq: 1,
        coveredToSeq: 2,
        shadowedTokens: 180,
        shadowedChars: 64,
        provider: 'deepseek',
        model: 'deepseek-chat',
        text: '阶段摘要：确定氧化锆预烧 1150 度、主烧结 1450 度保温 4 小时。',
      }),
    ];
    fs.writeFileSync(framesFile, gen1Lines.join('\n') + '\n', 'utf8');

    // 第 1 代全量导入
    const r1 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 's_' });
    assert.equal(r1.ok, true, `首代同步应成功: ${JSON.stringify(r1)}`);
    assert.equal(r1.code, 'IMPORTED');
    assert.equal(r1.counts.words, 2, '首代应只写入 2 条对话词，摘要绝不写进 words');
    assert.equal(r1.counts.summaries, 1, '首代应分流写入 1 条 summary');

    // 第 2 代增量追加：追加一条 event(meta.kind='compaction.summary') 与一条新对话
    const gen2Append = [
      JSON.stringify({ seq: 4, type: 'user', t: Date.parse('2026-12-15T01:05:00Z'), text: '随炉冷却到 200 度再开炉门可以吗？' }),
      JSON.stringify({
        seq: 5,
        type: 'event',
        t: Date.parse('2026-12-15T01:05:05Z'),
        text: '压缩摘要：随炉缓冷至 200 度开炉门可避免氧化锆坯体热震开裂。',
        meta: {
          kind: 'compaction.summary',
          cmpId: 'cmp-native-002',
          shadowedSeqs: [4, 999], // 999 不存在，必须被过滤掉只留真实 seq=4
          shadowedTokens: 90,
          provider: 'deepseek',
          model: 'deepseek-chat',
        },
      }),
    ];
    // 稍微推进 mtime 确保 key 变化
    fs.appendFileSync(framesFile, gen2Append.join('\n') + '\n', 'utf8');
    const stNow = fs.statSync(framesFile);
    fs.utimesSync(framesFile, stNow.atime, new Date(stNow.mtimeMs + 2000));

    const r2 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 's_' });
    assert.equal(r2.ok, true, `增代 --append 同步应通过计数断言: ${JSON.stringify(r2)}`);
    assert.equal(r2.code, 'IMPORTED');
    assert.equal(r2.counts.words, 3, '累计 words 应为 3');
    assert.equal(r2.counts.summaries, 2, '累计 summaries 应为 2');

    // 第 3 代增量追加（P1-4 回归）：新帧携带与历史代重复的 cmpId='cmp-native-001'，自动消歧不撞 UNIQUE
    const gen3Append = [
      JSON.stringify({
        seq: 6,
        type: 'summary',
        cmpId: 'cmp-native-001',
        t: Date.parse('2026-12-15T01:10:00Z'),
        shadowedSeqs: [4],
        shadowedTokens: 45,
        text: '复盘补充摘要：跨代重复 cmpId 必须自动消歧为 cmp-native-001-6 而非撞 UNIQUE 报错。',
      }),
    ];
    fs.appendFileSync(framesFile, gen3Append.join('\n') + '\n', 'utf8');
    const stNow3 = fs.statSync(framesFile);
    fs.utimesSync(framesFile, stNow3.atime, new Date(stNow3.mtimeMs + 4000));

    const r3 = runV4EchoSync({ db: dbPath, sessionsRoot, prefix: 's_' });
    assert.equal(r3.ok, true, `跨代重复 cmpId 增量同步不得撞 UNIQUE: ${JSON.stringify(r3)}`);
    assert.equal(r3.code, 'IMPORTED');
    assert.equal(r3.counts.summaries, 3, '累计 summaries 应为 3');

    // 核查库内表事实：words 无摘要，summaries 与 src_seqs 完全对齐
    const ro = openMetaStore({ path: dbPath, mode: 'readonly' });
    try {
      const words = ro.db.prepare('SELECT seq, text FROM echo_words ORDER BY seq').all();
      assert.deepEqual(words.map((w) => Number(w.seq)), [1, 2, 4], 'summary 与 compaction.summary 绝不得进入 echo_words');
      const sums = ro.db.prepare('SELECT cmp_id, status, summary FROM echo_summaries ORDER BY ord').all();
      assert.equal(sums.length, 3);
      assert.equal(sums[0].cmp_id, 'cmp-native-001');
      assert.equal(sums[0].status, 'active');
      assert.equal(sums[1].cmp_id, 'cmp-native-002');
      assert.equal(sums[1].status, 'active');
      assert.equal(sums[2].cmp_id, 'cmp-native-001-6', '跨代冲突 cmpId 必须消歧为 cmp-native-001-6');
      assert.equal(sums[2].status, 'active');
      const seqs1 = ro.db.prepare('SELECT seq FROM echo_summary_src_seqs WHERE cmp_id = ? ORDER BY ord').all('cmp-native-001').map((x) => Number(x.seq));
      const seqs2 = ro.db.prepare('SELECT seq FROM echo_summary_src_seqs WHERE cmp_id = ? ORDER BY ord').all('cmp-native-002').map((x) => Number(x.seq));
      const seqs3 = ro.db.prepare('SELECT seq FROM echo_summary_src_seqs WHERE cmp_id = ? ORDER BY ord').all('cmp-native-001-6').map((x) => Number(x.seq));
      assert.deepEqual(seqs1, [1, 2], 'coveredFromSeq..coveredToSeq 应映射到真实 seq [1, 2]');
      assert.deepEqual(seqs2, [4], 'shadowedSeqs 应过滤掉不存在的 seq=999，仅保留 [4]');
      assert.deepEqual(seqs3, [4], '消歧后的摘要 src_seqs 也应正确落库');
    } finally {
      ro.close();
    }

    // 验证 echo-live 默认 v4Prefixes 覆盖 agy-/ab-/s_/codex- 且 v4 IMPORTED 时解耦触发 windowize()
    const liveDataDir = path.join(dir, 'live-data');
    const liveSessions = path.join(liveDataDir, 'sessions');
    fs.mkdirSync(path.join(liveSessions, 'codex-test-01'), { recursive: true });
    fs.writeFileSync(
      path.join(liveSessions, 'codex-test-01', 'frames.jsonl'),
      JSON.stringify({ seq: 1, type: 'user', t: Date.now(), text: 'codex 会话同步测试消息，用于验证 v4 解耦建窗触发。' }) + '\n',
      'utf8',
    );
    const liveDbPath = path.join(liveDataDir, 'meta.sqlite');
    const sLive = openMetaStore({ path: liveDbPath, mode: 'readwrite' });
    sLive.migrate();
    sLive.close();

    const fakeDshScript = path.join(dir, 'fake-dsh-sync.mjs');
    fs.writeFileSync(fakeDshScript, 'console.log(JSON.stringify({ ok: true, code: "UNCHANGED", generation: 1, counts: { words: 0, summaries: 0 } }));\n', 'utf8');
    // 与 echo-v4-sync.mjs 放同目录（复制薄桥脚本，调用真实 echo-v4-sync.mjs）
    const toolsDir = path.join(dir, 'tools');
    fs.mkdirSync(toolsDir, { recursive: true });
    const fakeDshInTools = path.join(toolsDir, 'echo-live-sync.mjs');
    fs.writeFileSync(fakeDshInTools, 'console.log(JSON.stringify({ ok: true, code: "UNCHANGED", generation: 1, counts: { words: 0, summaries: 0 } }));\n', 'utf8');
    const v4Bridge = path.join(toolsDir, 'echo-v4-sync.mjs');
    const realV4Url = new URL('../tools/echo-v4-sync.mjs', import.meta.url).href;
    fs.writeFileSync(v4Bridge, `import { runV4EchoSync } from ${JSON.stringify(realV4Url)};\nconst argv = process.argv.slice(2);\nconst g = (k) => { const i = argv.indexOf(k); return i >= 0 ? argv[i + 1] : undefined; };\nconst r = runV4EchoSync({ db: g('--db'), sessionsRoot: g('--sessions-root'), prefix: g('--prefix') });\nconsole.log(JSON.stringify(r));\n`, 'utf8');
    const winMarker = path.join(dir, 'windowize-called.txt');
    const fakeWinScript = path.join(toolsDir, 'fake-window-vec.mjs');
    fs.writeFileSync(fakeWinScript, `import fs from 'node:fs';\nfs.writeFileSync(${JSON.stringify(winMarker)}, 'called');\nconsole.log(JSON.stringify({ ok: true, windowsWritten: 1 }));\n`, 'utf8');

    const dshSrcDir = path.join(dir, 'empty-dsh');
    fs.mkdirSync(dshSrcDir, { recursive: true });
    const live = createEchoLive({
      dataDir: liveDataDir,
      dbPath: liveDbPath,
      sourceRoot: dshSrcDir,
      scriptPath: fakeDshInTools,
      windowVectorizeScriptPath: fakeWinScript,
    });
    assert.deepEqual(live.view().v4Prefixes, ['agy-', 'ab-', 's_', 'codex-'], '默认 v4Prefixes 必须覆盖 agy-/ab-/s_/codex-');

    const runRes = await live.runOnce('manual');
    assert.equal(runRes.dshCode, 'UNCHANGED', 'DSH 侧为 UNCHANGED');
    assert.equal(runRes.code, 'IMPORTED', 'v4 有新增时总回执须报告已导入');
    assert.equal(runRes.health.ok,true);
    assert.ok(runRes.v4 && runRes.v4.ok && runRes.v4.code === 'IMPORTED', `v4(codex-) 应返回 IMPORTED: ${JSON.stringify(runRes.v4)}`);

    // 等待异步 windowize 子进程完成（最多 5s）
    const deadline = Date.now() + 5000;
    while (!fs.existsSync(winMarker) && Date.now() < deadline) {
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.equal(fs.existsSync(winMarker), true, 'DSH UNCHANGED 但 v4 IMPORTED 时必须异步触发 windowize()');
    live.stop('test-done');
  } finally {
    cleanupDir(dir);
  }
});

// ── 3. echo-vectors: skipInjected=true 且 actual > expected 解除假死锁 ───────

test('3. echo-vectors: skipInjected=true 时 actual > expected 不再误报 ECHO_VECTOR_SOURCE_INCOMPLETE 且水合过滤非 dialogue', () => {
  const dir = makeTmpDir('as-v429-vec-');
  try {
    const dbPath = path.join(dir, 'meta.sqlite');
    const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
    store.migrate();
    const db = store.db;
    const sid = 'src-vec-over';
    const nowIso = '2026-12-15T02:00:00.000Z';

    const words = [
      { wordOrd: 0, session: 's1', seq: 1, text: '真实对话：量子退火算法在组合优化中的实测加速比达到 3.2 倍。', cls: 'dialogue' },
      { wordOrd: 1, session: 's1', seq: 2, text: 'The following is a <SYSTEM_MESSAGE>\n历史库里旧口径曾经向量化过的系统注入噪音块。', cls: 'injection' },
      { wordOrd: 2, session: 's1', seq: 3, text: '[tool_calls] run_command, read_file', cls: 'other' },
    ];
    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      " VALUES (?,?,?,?,1,'committed',3,'{}',3,0,0,?,512,?,?, 'test')",
    ).run(sid, '/virtual/vec-over', 'echo-index/1', 'log', sha256(sid), nowIso, nowIso);

    const insW = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      " VALUES (?,?,?,?,?,'ws',?,1,'v.jsonl','assistant','chat',?,0,?,?,?)",
    );
    const hashes = words.map((w) => {
      const h = sha256(w.text);
      insW.run(sid, w.wordOrd, w.wordOrd + 1, nowIso, w.session, w.seq, w.text.length, w.text, h, w.cls);
      return h;
    });

    const spec = {
      modelId: 'test-bge-skip',
      revision: 'r1',
      modelSha256: sha256('model-weights-skip'),
      tokenizerSpec: '{}',
      preprocessSpec: JSON.stringify({ skipInjected: true }),
      poolingSpec: JSON.stringify({ pooling: 'cls' }),
      normalize: true,
      dimension: 4,
      maxSeqLength: 512,
    };
    const reg = registerEchoVectorModel(db, spec, { preferMetaOnly: true });

    // 给全部 3 条词都写入向量（actual=3 > expected=2，因为 wordOrd=1 是 <SYSTEM_MESSAGE> 被新口径跳过）
    putEchoSourceVectors(db, sid, spec, [
      { wordOrd: 0, contentHash: hashes[0], vector: unitVec(4, 0) },
      { wordOrd: 1, contentHash: hashes[1], vector: unitVec(4, 0) },
      { wordOrd: 2, contentHash: hashes[2], vector: unitVec(4, 0) },
    ], { preferMetaOnly: true });

    const res = searchEchoSourceVectors(db, unitVec(4, 0), {
      modelKey: reg.modelKey,
      echoSourceId: sid,
      limit: 5,
      preferMetaOnly: true,
    });
    assert.equal(res.results.length, 1, '水合过滤后应仅返回 1 条真实 dialogue，剔除 injection 与 other');
    assert.equal(res.results[0].ptr, 'log:s1#seq=1');

    // 验证 actual < expected 仍然严格拒绝 ECHO_VECTOR_SOURCE_INCOMPLETE
    db.prepare('DELETE FROM echo_word_vectors WHERE echo_source_id=? AND word_ord IN (1, 2)').run(sid);
    assert.throws(
      () => searchEchoSourceVectors(db, unitVec(4, 0), { modelKey: reg.modelKey, echoSourceId: sid, limit: 5, preferMetaOnly: true }),
      (err) => err && err.code === 'ECHO_VECTOR_SOURCE_INCOMPLETE',
      'actual < expected（真缺失）必须仍报 ECHO_VECTOR_SOURCE_INCOMPLETE',
    );
    store.close();
  } finally {
    cleanupDir(dir);
  }
});

// ── 4. echo-graph 净化 + includeNonDialogue + 同会话多样性软上限 ────────────

test('4. echo-graph: syncGraph 仅建 dialogue 节点 + echoGraphSearch 屏蔽噪音/降权召回 + 同会话多样性软上限', () => {
  const dir = makeTmpDir('as-v429-graph-');
  try {
    const metaPath = path.join(dir, 'meta.sqlite');
    const graphPath = path.join(dir, 'echo-graph.db');
    const meta = openMetaStore({ path: metaPath, mode: 'readwrite' });
    const graph = openMetaStore({ path: graphPath, mode: 'readwrite' });
    meta.migrate();
    ensureGraphSchema(graph.db);

    const db = meta.db;
    const sid = 'src-graph-v429';
    const baseMs = Date.parse('2026-12-15T04:00:00.000Z');
    const nowIso = new Date(baseMs).toISOString();

    const words = [
      // 会话 A 有 5 条都含「光子晶体」（测试同会话软上限 Math.max(2, ceil(5*0.4))=2）
      { ord: 0, sess: 'sess-A', seq: 1, cls: 'dialogue', text: '光子晶体波导设计方案第 1 步：确定周期晶格常数为 420nm。' },
      { ord: 1, sess: 'sess-A', seq: 2, cls: 'dialogue', text: '光子晶体波导设计方案第 2 步：硅基空气孔占空比优化至 0.34。' },
      { ord: 2, sess: 'sess-A', seq: 3, cls: 'dialogue', text: '光子晶体波导设计方案第 3 步：FDTD 仿真确认带隙覆盖 1550nm。' },
      { ord: 3, sess: 'sess-A', seq: 4, cls: 'dialogue', text: '光子晶体波导设计方案第 4 步：测量耦合损耗低于 0.8dB。' },
      { ord: 4, sess: 'sess-A', seq: 5, cls: 'dialogue', text: '光子晶体波导设计方案第 5 步：完成掩膜版流片核验。' },
      // 会话 B、C、D 各 1 条 dialogue
      { ord: 5, sess: 'sess-B', seq: 1, cls: 'dialogue', text: '光子晶体谐振腔 Q 值在低温下提升至十万量级。' },
      { ord: 6, sess: 'sess-C', seq: 1, cls: 'dialogue', text: '光子晶体光纤在超连续谱产生实验中表现稳定。' },
      { ord: 7, sess: 'sess-D', seq: 1, cls: 'dialogue', text: '光子晶体微腔传感器对折射率变化极度敏感。' },
      // 噪音节点：other / injection（都含「光子晶体」）
      { ord: 8, sess: 'sess-noise', seq: 1, cls: 'other', text: '[tool_calls] 光子晶体仿真脚本原始工具输出日志。' },
      { ord: 9, sess: 'sess-noise', seq: 2, cls: 'injection', text: '<SYSTEM_MESSAGE> 光子晶体系统注入提醒块。' },
    ];

    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      " VALUES (?,?,?,?,1,'committed',10,'{}',10,0,0,?,1024,?,?,'test')",
    ).run(sid, '/virtual/graph-v429', 'echo-index/1', 'log', sha256(sid), nowIso, nowIso);

    const insW = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      " VALUES (?,?,?,?,?,'ws',?,1,'g.jsonl','assistant','chat',?,0,?,?,?)",
    );
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)',
    );
    for (const w of words) {
      const tIso = new Date(baseMs + w.ord * 1000).toISOString();
      insW.run(sid, w.ord, w.ord + 1, tIso, w.sess, w.seq, w.text.length, w.text, sha256(w.text), w.cls);
      insFts.run(buildSearchText(w.text).searchText, w.text, sid, w.ord, w.sess, w.seq);
    }

    // 4a. syncGraph 仅建 dialogue 节点（8 个），且 echo_words 原话 10 条完好无损
    const syncRes = syncGraph(db, graph.db);
    assert.equal(syncRes.ok, true);
    assert.equal(syncRes.marks.words.nodes, 8, 'syncGraph 应仅对 8 条 dialogue 建立 gn 节点');
    assert.equal(Number(db.prepare('SELECT COUNT(*) AS n FROM echo_words').get().n), 10, '绝不删除 echo_words 原话');

    // 手动植入历史脏节点（w:8）并连边到 w:0，验证检索期沿边扩展同样拦截非对话
    graph.db.prepare("INSERT OR IGNORE INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)")
      .run(sid, 'w:8', 'word', 'sess-noise', 1, baseMs + 8000);
    graph.db.prepare("INSERT OR IGNORE INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)")
      .run(sid, 'w:0', 'w:8', 'co_entity', 1.0);

    // 4b. 默认 echoGraphSearch 屏蔽 other/injection + 同会话软上限（limit=5 → 每会话最多 2 条）
    const rClean = echoGraphSearch(db, graph.db, '光子晶体', { limit: 5, nowMs: baseMs + 20000 });
    assert.equal(rClean.ok, true);
    assert.equal(rClean.results.length, 5);
    assert.equal(rClean.results.some((r) => r.session === 'sess-noise'), false, '默认检索必须彻底屏蔽 other/injection 节点');
    const sessACount = rClean.results.filter((r) => r.session === 'sess-A').length;
    assert.ok(sessACount <= 2, `limit=5 时单会话最多占 max(2, ceil(5*0.4))=2 名额，实际 sess-A 占 ${sessACount}`);
    const distinctSessions = new Set(rClean.results.map((r) => r.session));
    assert.ok(distinctSessions.size >= 3, `跨会话多样性应 >= 3，实际 ${distinctSessions.size}`);

    // 4c. includeNonDialogue: true 可召回非对话节点，但乘 0.4 降权排在真实对话后面
    const rWithNoise = echoGraphSearch(db, graph.db, '光子晶体', { limit: 15, includeNonDialogue: true, nowMs: baseMs + 20000 });
    const noiseHit = rWithNoise.results.find((r) => r.session === 'sess-noise');
    const dialogueHit = rWithNoise.results.find((r) => r.session === 'sess-B');
    assert.ok(noiseHit, 'includeNonDialogue: true 时应允许召回非对话节点');
    assert.ok(dialogueHit && dialogueHit.score > noiseHit.score, `非对话节点应乘 0.4 降权：dialogue=${dialogueHit.score}, noise=${noiseHit.score}`);

    graph.close();
    meta.close();
  } finally {
    cleanupDir(dir);
  }
});

// ── 5. HMM 双轨触发 + 净度守卫 + 切题 0.35 保活 + 强实体续接不误切 ──────────

test('5. HMM 双轨校准：dwell 2 轮破 0.50、单轮强实体共振 fast-track、mo 锚点 fast-track、单泛词 0 误触、切题 0.35 保活、强实体不误切、拒绝噪音', async () => {
  assert.equal(DEFAULT_HMM_CONFIG.seedBoost, 0.42);
  assert.equal(DEFAULT_HMM_CONFIG.stayDecay, 0.86);
  assert.equal(DEFAULT_HMM_CONFIG.pushThreshold, 0.50);
  assert.equal(DEFAULT_HMM_CONFIG.shiftReclaimFactor, 0.35);
  assert.equal(DEFAULT_HMM_CONFIG.topicShiftThreshold, 0.10);
  assert.equal(DEFAULT_HMM_CONFIG.fastTrackThreshold, 0.44);
  assert.equal(DEFAULT_HMM_CONFIG.fastTrackMaxTurnDelta, 0.62);

  const dir = makeTmpDir('as-v429-hmm-');
  try {
    const metaPath = path.join(dir, 'meta.sqlite');
    const graphPath = path.join(dir, 'echo-graph.db');
    const meta = openMetaStore({ path: metaPath, mode: 'readwrite' });
    const graph = openMetaStore({ path: graphPath, mode: 'readwrite' });
    meta.migrate();
    ensureGraphSchema(graph.db);

    const db = meta.db;
    const sid = 'src-hmm-v429';
    const baseMs = Date.parse('2026-12-15T06:00:00.000Z');
    const nowIso = new Date(baseMs).toISOString();

    const words = [];
    let ord = 0;
    const addWord = (sess, seq, text, cls = 'dialogue', role = 'assistant') => {
      words.push({ ord: ord++, sess, seq, text, cls, role, t: new Date(baseMs + ord * 1000).toISOString() });
      return ord - 1;
    };

    // 210 条泛化背景文档进入大库模式（>= 200）
    for (let i = 0; i < 210; i++) {
      addWord(`sess-bg-${i % 15}`, Math.floor(i / 15) + 1, `日常运维记录 #${i}：检查配置文件与系统日志报错，确认代码接口运行状态。`);
    }
    // 话题 A（无强英文实体，纯中文领域词，测试 2 轮驻留 dwell 破 0.50）
    const a0 = addWord('sess-ceramic', 1, '陶瓷坯体烧结炉第一阶段：氧化铝坩埚预热升温速率控制在每分钟三度。');
    const a1 = addWord('sess-ceramic', 2, '陶瓷坯体主烧结结论：氧化铝坩埚在高温保温四小时后致密度达到最佳且无裂纹。');
    // 话题 B（含强工程实体 MicroRigRenderer / echo-graph-hmm.mjs，测试单轮 fast-track）
    const b0 = addWord('sess-strong', 1, '排查 MicroRigRenderer 在 echo-graph-hmm.mjs 联动时的绿幕亚像素校准异常与缓冲对齐方案。');
    // 话题 C（无强实体独立新话题，用于测切题 0.35 保活）
    const c0 = addWord('sess-coffee', 1, '浅烘埃塞俄比亚水洗豆手冲参数：水温九十二度闷蒸三十秒萃取风味明亮。');
    // 噪音碎片（other + [TOOL_REF + 3 会话批量模板，均含强实体 QuantumNoiseCore，验证 verifyPushCandidate 彻底拒绝！）
    const nOther = addWord('sess-dirty-other', 1, 'QuantumNoiseCore 触发告警：但本条 content_class 为 other 不允许推送。', 'other');
    const nToolRef = addWord('sess-dirty-ref', 1, '[TOOL_REF id=99] QuantumNoiseCore 指针占位输出不应推送。', 'dialogue');
    const batchHead = '你是后台自动巡检子智能体，请严格扫描目标仓库的构建产物并汇总结构化结果，不要遗漏任何错误项：';
    const bTpl1 = addWord('sess-tpl-1', 2, batchHead + ' QuantumBatchOnly 参数检测 1。', 'dialogue');
    const bTpl2 = addWord('sess-tpl-2', 2, batchHead + ' QuantumBatchOnly 参数检测 2。', 'dialogue');
    const bTpl3 = addWord('sess-tpl-3', 2, batchHead + ' QuantumBatchOnly 参数检测 3。', 'dialogue');
    // 用于测 mo 锚点单轮 fast-track：通过 mo_anchor 连到 mo:1
    const mWord = addWord('sess-mo-src', 1, '今天复盘超导磁体失超保护线圈的低温恒温器液氦液位告警阈值。');

    db.prepare(
      'INSERT INTO echo_index_sources (echo_source_id,source_path,source_version,namespace,generation,state,cursor_seq,cursor_json,words_count,summaries_count,src_seq_count,source_sha256,source_bytes,built_at,imported_at,importer)' +
      " VALUES (?,?,?,?,1,'committed',?,'{}',?,0,0,?,4096,?,?,'test')",
    ).run(sid, '/virtual/hmm-v429', 'echo-index/1', 'log', words.length, words.length, sha256(sid), nowIso, nowIso);

    const insW = db.prepare(
      'INSERT INTO echo_words (echo_source_id,word_ord,src_line,t,session,ws,seq,turn,log,role,kind,len,truncated,text,content_hash,content_class)' +
      " VALUES (?,?,?,?,?,'ws',?,1,'h.jsonl',?,'chat',?,0,?,?,?)",
    );
    const insFts = db.prepare(
      'INSERT INTO echo_words_fts (search_text,raw_text,echo_source_id,word_ord,session,seq) VALUES (?,?,?,?,?,?)',
    );
    for (const w of words) {
      insW.run(sid, w.ord, w.ord + 1, w.t, w.sess, w.seq, w.role, w.text.length, w.text, sha256(w.text + ':' + w.ord), w.cls);
      insFts.run(buildSearchText(w.text).searchText, w.text, sid, w.ord, w.sess, w.seq);
    }

    // 写入 1 条《墨》恒星锚点记录
    const moRow = db.prepare(
      "INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user) VALUES (?, 'fact', ?, 'test', 'session-42900000-1111-4222-8333-444444444444', ?, null, 0)",
    ).run(nowIso, '超导磁体失超保护线圈液氦液位低于 40% 必须立即触发降流保护。', 'log:sess-mo-src#seq=1');
    const moRowId = Number(moRow.lastInsertRowid);

    // 预写批量模板旁路表
    detectBatchTemplates(db, { persist: true });

    // 构建图节点与边
    const insGn = graph.db.prepare('INSERT INTO gn (sid, node_id, kind, session, seq, t_ms, calls) VALUES (?,?,?,?,?,?,0)');
    for (const w of words) insGn.run(sid, 'w:' + w.ord, 'word', w.sess, w.seq, Date.parse(w.t));
    insGn.run(MO_GRAPH_SID, 'mo:' + moRowId, 'mo', 'mo_ledger', moRowId, baseMs + 500000);

    const insGe = graph.db.prepare('INSERT INTO ge (sid, src, dst, kind, weight) VALUES (?,?,?,?,?)');
    insGe.run(sid, 'w:' + a0, 'w:' + a1, 'adjacent', 1.0);
    insGe.run(sid, 'w:' + a0, 'w:' + a1, 'same_block', 0.95);
    insGe.run(sid, 'w:' + mWord, encodeEdgeTarget(sid, MO_GRAPH_SID, 'mo:' + moRowId), 'mo_anchor', 1.0);
    // 给噪音节点也建同会话边，确保哪怕有图边也不能绕过净度守卫
    insGe.run(sid, 'w:' + bTpl1, 'w:' + bTpl2, 'co_entity', 0.9);
    insGe.run(sid, 'w:' + nOther, 'w:' + nToolRef, 'co_entity', 0.9);

    const tracker = createEchoGraphHmmTracker();
    const dispatcher = createHmmActiveDispatcher({ tracker });

    // 5a. 单泛词绝不误触
    const gRes = await dispatcher.observeAndDeliver({
      sessionId: 'live-generic',
      text: '帮我查一下配置文件和日志报错',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 1000,
    });
    assert.equal(gRes.pushed, null, '单/纯泛词绝不得触发推送');
    assert.equal(gRes.chainAction, 'observing');

    // 5b. 轨 A (dwell)：2 轮驻留破 0.50 触发，且 held 期间 renderActiveChainBlock 逐字节稳定
    const d1 = await dispatcher.observeAndDeliver({
      sessionId: 'live-dwell',
      text: '陶瓷坯体烧结炉的氧化铝坩埚升温速率怎么定',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 2000,
    });
    assert.equal(d1.pushed, null, '无强实体时第 1 轮不走 fast-track');
    assert.equal(d1.chainAction, 'observing');

    const d2 = await dispatcher.observeAndDeliver({
      sessionId: 'live-dwell',
      text: '氧化铝坩埚高温保温四小时的致密度与裂纹结论',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 3000,
    });
    assert.equal(d2.chainAction, 'loaded');
    assert.equal(d2.triggerTrack, 'dwell');
    assert.equal(d2.pushed.triggerTrack, 'dwell');
    assert.ok(d2.pushed.effectiveWeight >= 0.50);
    const deltaDwell = dispatcher.consumePendingMcpDelta('live-dwell');
    assert.equal(deltaDwell.triggerTrack, 'dwell', 'MCP delta 应透传 triggerTrack=dwell');
    const blockBeforeHeld = dispatcher.getLoadedChainBlock('live-dwell');
    assert.equal(blockBeforeHeld, renderActiveChainBlock(d2.activeChain));

    const d3 = await dispatcher.observeAndDeliver({
      sessionId: 'live-dwell',
      text: '氧化铝坩埚还有别的烧结要点要注意吗',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 4000,
    });
    assert.equal(d3.chainAction, 'held');
    assert.equal(dispatcher.getLoadedChainBlock('live-dwell'), blockBeforeHeld, 'held 期间 renderActiveChainBlock 必须逐字节稳定');

    // 5c. 切题 0.35 保活 1 轮：从陶瓷话题切到咖啡手冲，旧陶瓷节点乘 0.35 后仍保留 > 0.20（非旧 0.12 瞬清）
    const dShift = await dispatcher.observeAndDeliver({
      sessionId: 'live-dwell',
      text: '换个话题，聊聊浅烘埃塞俄比亚水洗豆手冲水温九十二度闷蒸风味',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 5000,
    });
    assert.equal(dShift.topicShifted, true, 'dShift should shift topic: ' + JSON.stringify({ sim: dShift.topicSimilarity, overlap: dShift.subgraphOverlap, terms: dShift.terms, activeTopicTerms: tracker.getSessionState('live-dwell').activeTopicTerms }));
    assert.equal(dShift.chainAction, 'unloaded');
    const stShift = tracker.getSessionState('live-dwell');
    const preservedCeramic = stShift.hotNodes.find((n) => n.session === 'sess-ceramic');
    assert.ok(preservedCeramic && preservedCeramic.shiftedOut === true, '切题后旧话题高权节点应以 0.35 系数保活 1 轮');
    assert.ok(preservedCeramic.ephemeralWeight >= 0.20, `0.35 保活后权重应 >= 0.20，实际 ${preservedCeramic.ephemeralWeight}`);

    // 5d. 轨 B (fast-track)：单轮强实体共振（>=2 词 + >=1 强实体）即刻触发！
    const f1 = await dispatcher.observeAndDeliver({
      sessionId: 'live-fast',
      text: '排查 MicroRigRenderer 在 echo-graph-hmm.mjs 下的绿幕亚像素校准异常',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 10000,
    });
    assert.equal(f1.chainAction, 'loaded', '单轮强实体共振应触发 fast-track');
    assert.equal(f1.triggerTrack, 'fast-track');
    assert.equal(f1.pushed.triggerTrack, 'fast-track');
    assert.equal(f1.pushed.session, 'sess-strong');
    assert.equal(f1.delivery.triggerTrack, 'fast-track', 'delivery 应透传 triggerTrack=fast-track');
    const deltaFast = dispatcher.consumePendingMcpDelta('live-fast');
    assert.equal(deltaFast.triggerTrack, 'fast-track', 'MCP delta 应透传 triggerTrack=fast-track');

    // 5e. 强实体续接保护：下一轮哪怕换了一套词面，但仍包含共享强实体 MicroRigRenderer → 强制 topicShifted=false！
    const fCont = await dispatcher.observeAndDeliver({
      sessionId: 'live-fast',
      text: '那顺便评估下 MicroRigRenderer 内存峰值能不能再降一半',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 11000,
    });
    assert.equal(fCont.topicShifted, false, '共享强实体 MicroRigRenderer 时必须保护不误切题');
    assert.equal(fCont.chainAction, 'held');

    // 5f. 轨 B (mo 恒星锚点 fast-track)：经 mo_anchor 扩散单轮 >= 0.38 触发 fast-track
    const m1 = await dispatcher.observeAndDeliver({
      sessionId: 'live-mo-fast',
      text: '核对超导磁体失超保护线圈的低温恒温器液氦液位告警阈值',
      metaDb: db,
      graphDb: graph.db,
      nowMs: baseMs + 20000,
    });
    assert.equal(m1.chainAction, 'loaded', 'mo 锚点达 0.38 应通过 fast-track 触发');
    assert.equal(m1.triggerTrack, 'fast-track');
    assert.equal(m1.pushed.kind, 'mo');

    // 5g. 净度守卫：拒绝 other / [TOOL_REF / 批量模板碎片（哪怕带强实体反复提及 2 轮）
    for (let k = 0; k < 2; k++) {
      const rDirty = await dispatcher.observeAndDeliver({
        sessionId: 'live-dirty-guard',
        text: '排查 QuantumNoiseCore 指针占位与告警状态',
        metaDb: db,
        graphDb: graph.db,
        nowMs: baseMs + 30000 + k * 1000,
      });
      assert.equal(rDirty.pushed, null, 'other 与 [TOOL_REF 节点必须被净度守卫拦截');
    }
    for (let k = 0; k < 2; k++) {
      const rTpl = await dispatcher.observeAndDeliver({
        sessionId: 'live-tpl-guard',
        text: '核对 QuantumBatchOnly 的构建产物巡检参数检测',
        metaDb: db,
        graphDb: graph.db,
        nowMs: baseMs + 40000 + k * 1000,
      });
      assert.equal(rTpl.pushed, null, '批量子智能体模板碎片必须被净度守卫拦截');
    }

    graph.close();
    meta.close();
  } finally {
    cleanupDir(dir);
  }
});
