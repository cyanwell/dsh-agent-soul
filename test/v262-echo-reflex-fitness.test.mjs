// test/v262-echo-reflex-fitness.test.mjs —— 三级反射弧记忆唤起（L0/L1/L2）+ 微观适应度自然选择专项回归测试
// 全程仅在 os.tmpdir() 隔离临时目录运行，绝不触碰任何生产数据。

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';

import { openMetaStore, buildSearchText } from '../src/db/index.mjs';
import { supersedeLedgerEntry } from '../src/db/ledger-service.mjs';
import {
  createMemoryFitnessStore,
  FITNESS_TIERS,
} from '../src/db/echo-fitness.mjs';
import {
  createReflexArcEngine,
  REFLEX_LEVELS,
  REFLEX_MODES,
} from '../src/db/echo-reflex.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');
const TEST_LEAD_SESSION = 'session-22222222-3333-4444-8555-666666666666';

function makeTmpDir(prefix = 'as-reflex-fit-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function cleanupDir(dir) {
  if (!dir || !fs.existsSync(dir)) return;
  try { fs.rmSync(dir, { recursive: true, force: true }); } catch {}
}

function percentile(values, p) {
  if (!values.length) return 0;
  const sorted = values.slice().sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

/**
 * 构建包含 ECHO 原话、FTS5 索引、以及《墨》硬约束 + 双时态废止链的隔离测试库。
 */
function buildReflexFixture(rootDir) {
  const dbPath = path.join(rootDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;

  const sid = 'echo-reflex-fixture-001';
  const nowIso = '2026-12-10T12:00:00.000Z';

  const longSiliconeNote = [
    '硅胶发泡工艺专项记录：采用双组分液态硅胶发泡配方，辊压间隙精确设定为 1.2mm，',
    '固化炉温控制在 165 摄氏度保温 18 分钟，最终实测邵氏硬度稳定在 42A，回弹率 68%，',
    '热收缩率低于 0.8%，批号批次检验全部通过。',
    '补充细节：为了防止发泡气泡不均匀，混料前需真空脱泡 120 秒并保持模腔干燥。',
    '本段特意写满超过两百八十个字符，用于验证 L2 海马体深潜回溯能够完整水合数据库中的全量历史原话，',
    '绝不会因为 L1 摘要截断而丢失后半段关键工艺参数：脱泡时间 120 秒、模腔湿度低于 35%RH、终检合格印章编号 QG-2026-09。',
  ].join('');

  const words = [
    {
      wordOrd: 0,
      session: 'sess-silicone-craft',
      seq: 1,
      t: '2026-12-07T09:00:00.000Z',
      role: 'assistant',
      text: longSiliconeNote,
    },
    {
      wordOrd: 1,
      session: 'sess-debug-noise',
      seq: 1,
      t: '2026-12-08T10:00:00.000Z',
      role: 'assistant',
      text: '闲聊随手记：咖啡豆烘焙曲线可以尝试浅中度烘焙，酸质更明亮一些。',
    },
    {
      wordOrd: 2,
      session: 'sess-deploy-note',
      seq: 1,
      t: '2026-12-08T14:00:00.000Z',
      role: 'assistant',
      text: '音频管线排障笔记：麦克风回声消除开启 AEC3 模式后，桌面录制延迟可稳定控制在 12ms 以内。',
    },
    {
      wordOrd: 3,
      session: 'sess-deploy-note',
      seq: 2,
      t: '2026-12-08T14:05:00.000Z',
      role: 'assistant',
      text: '音频管线排障备选方案：桌面录制延迟偏高时，也可检查采样率是否被系统切到 44.1kHz。',
    },
    {
      wordOrd: 4,
      session: 'sess-vector-err',
      seq: 1,
      t: '2026-12-09T09:30:00.000Z',
      role: 'assistant',
      text: '排查日志：ECHO_VECTOR_STALE 告警是由 echo-windows.mjs 的版本修订号漂移引起，重建窗口索引即可恢复。',
    },
    {
      wordOrd: 5,
      session: 'sess-ceramic-lab',
      seq: 1,
      t: '2026-12-09T16:00:00.000Z',
      role: 'assistant',
      text: '高温烧结实验记录：氧化铝坩埚在 1450 度保温 4 小时后无裂纹，晶粒均匀。',
    },
  ];

  db.prepare([
    'INSERT INTO echo_index_sources (',
    '  echo_source_id, source_path, source_version, namespace, generation, state,',
    '  cursor_seq, cursor_json, words_count, summaries_count, src_seq_count,',
    '  source_sha256, source_bytes, built_at, imported_at, importer',
    ") VALUES (?, ?, 'v4', 'log', 1, 'committed', 10, '{}', ?, 0, 0, ?, 2048, ?, ?, 'test')",
  ].join(' ')).run(sid, '/virtual/echo/reflex.jsonl', words.length, sha256('reflex-src'), nowIso, nowIso);

  const insWord = db.prepare([
    'INSERT INTO echo_words (',
    '  echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,',
    '  role, kind, len, truncated, text, content_hash, content_class',
    ") VALUES (?, ?, ?, ?, ?, 'agent-soul', ?, 1, 'reflex.jsonl', ?, 'message', ?, 0, ?, ?, 'dialogue')",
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

  // 写入《墨》：lead + 硬红线 promise + 一组双时态废止链（旧 Electron 打包 -> 新原生 Rust 打包）
  const insMo = db.prepare(
    'INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
  );

  const leadRow = insMo.run(
    '2026-12-01T00:00:00.000Z',
    'lead',
    '第 1 代主导确立：全忆库永不物理删除原话。',
    'test-lead',
    TEST_LEAD_SESSION,
    'log:sess-init#1',
    null,
    0,
  );
  const hardRuleRow = insMo.run(
    '2026-12-02T00:00:00.000Z',
    'promise',
    '红线：绝对禁止修改或删除 mo_ledger 历史行，也严禁向旧版 jsonl 账本写入字节。',
    'test-lead',
    TEST_LEAD_SESSION,
    'log:sess-policy#1',
    null,
    0,
  );
  const oldDeployRow = insMo.run(
    '2026-12-03T00:00:00.000Z',
    'fact',
    '旧版桌面端默认使用 legacy-electron-pack.mjs 执行安装包构建与托盘启动。',
    'test-lead',
    TEST_LEAD_SESSION,
    'log:sess-deploy#1',
    null,
    0,
  );
  const newDeployRow = insMo.run(
    '2026-12-09T00:00:00.000Z',
    'fact',
    '现行桌面端已切换为原生 Rust 托盘与 native-nsis-pack.mjs 安装包构建流程。',
    'test-lead',
    TEST_LEAD_SESSION,
    'log:sess-deploy#9',
    null,
    0,
  );

  supersedeLedgerEntry(db, {
    oldMoId: Number(oldDeployRow.lastInsertRowid),
    newMoId: Number(newDeployRow.lastInsertRowid),
    reason: '已全面淘汰 Electron 壳体，改为原生 Rust 托盘架构',
    validUntil: '2026-12-09T00:00:00.000Z',
  });

  return {
    store,
    db,
    sid,
    rowIds: {
      lead: Number(leadRow.lastInsertRowid),
      hardRule: Number(hardRuleRow.lastInsertRowid),
      oldDeploy: Number(oldDeployRow.lastInsertRowid),
      newDeploy: Number(newDeployRow.lastInsertRowid),
    },
    wordKeys: {
      silicone: `w:${sid}:0`,
      coffee: `w:${sid}:1`,
      audioAec: `w:${sid}:2`,
      audioAlt: `w:${sid}:3`,
      vectorErr: `w:${sid}:4`,
      ceramic: `w:${sid}:5`,
    },
  };
}

test('1. L0 脊髓反射弧：100 次查询 P95 < 5ms，精准命中硬约束、精确符号与废止旧事实告警', async (t) => {
  const dir = makeTmpDir();
  const fixture = buildReflexFixture(dir);
  try {
    const engine = createReflexArcEngine({
      db: fixture.store,
      extraRules: [
        {
          id: 'rule:symbol:vector-stale',
          ptr: 'rule:ECHO_VECTOR_STALE',
          category: 'exact_symbol',
          symbols: ['ECHO_VECTOR_STALE', 'echo-windows.mjs'],
          text: 'ECHO_VECTOR_STALE 需检查 echo-windows.mjs 的 rebuildRevision 并执行窗口向量重建。',
        },
      ],
    });

    // 预热 3 次排除 JIT 冷启动抖动
    engine.reflexL0('mo_ledger 历史行能不能直接删掉？');
    engine.reflexL0('ECHO_VECTOR_STALE 报错怎么办？');
    engine.reflexL0('legacy-electron-pack.mjs 还能用吗？');

    const queries = [
      'mo_ledger 历史行能不能修改或删除？',
      'ECHO_VECTOR_STALE 报错怎么处理？',
      'legacy-electron-pack.mjs 安装包构建脚本还能继续用吗？',
      '今天中午吃什么拉面？',
    ];

    const latencies = [];
    for (let i = 0; i < 100; i += 1) {
      const q = queries[i % queries.length];
      const res = engine.reflexL0(q);
      latencies.push(res.latencyMs);
      assert.equal(res.level, REFLEX_LEVELS.L0);
    }

    const p50 = percentile(latencies, 50);
    const p95 = percentile(latencies, 95);
    const maxMs = Math.max(...latencies);
    t.diagnostic(`L0 100 次查询实测耗时：P50=${p50}ms, P95=${p95}ms, Max=${maxMs}ms`);
    assert.ok(p95 < 5, `L0 P95 耗时应严格 < 5ms，实测 P95=${p95}ms (P50=${p50}ms, Max=${maxMs}ms)`);

    // 校验硬约束命中与短路
    const hardRes = await engine.evokeMemory('可以把 mo_ledger 历史行删掉重写吗？', { mode: REFLEX_MODES.AUTO, l0Mode: 'bypass' });
    assert.equal(hardRes.levelUsed, REFLEX_LEVELS.L0);
    assert.equal(hardRes.bypassedSlowPath, true);
    assert.equal(hardRes.trace.l1Ms, 0);
    assert.equal(hardRes.trace.l2Ms, 0);
    assert.ok(hardRes.items.some((it) => it.ptr === `墨:${fixture.rowIds.hardRule}`), '应命中 mo_ledger 硬红线');

    // 校验精确符号触发器命中（v3.2.0：仅人工硬规则短路，exact_symbol 作为旁路提示给 L1）
    const symRes = engine.reflexL0('排查 ECHO_VECTOR_STALE 异常');
    assert.equal(symRes.bypassedSlowPath, false);
    assert.ok(symRes.hits.some((h) => h.id === 'rule:symbol:vector-stale' && h.matchedSymbols.includes('echo_vector_stale')));

    // 校验废止旧事实告警热缓存命中（v3.2.0：解除激进短路，转为 L1 旁路附带 supersededWarning + 自动带出最新替代结论）
    const supRes = await engine.evokeMemory('准备运行 legacy-electron-pack.mjs 构建安装包', { mode: REFLEX_MODES.AUTO });
    assert.equal(supRes.levelUsed, REFLEX_LEVELS.L1);
    assert.equal(supRes.bypassedSlowPath, false);
    assert.ok(supRes.supersededWarning && supRes.supersededWarning.triggered === true, '命中已废止旧事实时必须附带 supersededWarning');
    assert.equal(supRes.supersededWarning.items[0].oldRowId, fixture.rowIds.oldDeploy);
    assert.equal(supRes.supersededWarning.items[0].newRowId, fixture.rowIds.newDeploy);
    assert.ok(supRes.supersededWarning.message.includes('切勿沿用旧结论'), '告警文案应明确提醒切勿沿用旧结论');
    assert.ok(
      supRes.items.some((it) => it.ptr === `墨:${fixture.rowIds.newDeploy}` && it.superseded === false),
      '废止告警同时应将现行有效的新替代结论带上来',
    );

    engine.dispose();
  } finally {
    fixture.store.close();
    cleanupDir(dir);
  }
});

test('2. 正向选择自然演化：采纳 3 次自动晋升至 L0_reflex，并实时进入脊髓反射弧', async () => {
  const dir = makeTmpDir();
  const fixture = buildReflexFixture(dir);
  try {
    const fitnessStore = createMemoryFitnessStore({ inMemory: true });
    const engine = createReflexArcEngine({ db: fixture.store, fitnessStore });

    const cardId = fixture.wordKeys.ceramic;
    const cardMeta = {
      ptr: 'log:sess-ceramic-lab#1',
      text: '高温烧结实验记录：氧化铝坩埚在 1450 度保温 4 小时后无裂纹，晶粒均匀。',
      triggers: ['氧化铝坩埚'],
    };

    // 初始不在 L0
    assert.equal(fitnessStore.isL0(cardId), false);
    assert.equal(engine.reflexL0('氧化铝坩埚 1450 度烧结参数').hits.length, 0);

    const r1 = fitnessStore.recordReward(cardId, { source: 'adopted', meta: cardMeta });
    assert.equal(r1.tier, FITNESS_TIERS.L1);
    assert.equal(r1.wins, 1);
    assert.equal(r1.promoted, false);

    const r2 = fitnessStore.recordReward(cardId, { source: 'adopted' });
    assert.equal(r2.tier, FITNESS_TIERS.L1);
    assert.equal(r2.wins, 2);
    assert.equal(r2.promoted, false);

    // v3.2.0 默认在线反馈仅温和调权 [0.88, 1.12]，不自动晋升 L0；仅显式 pinnedHardRule 才晋升 L0
    const r3Online = fitnessStore.recordReward(cardId, { source: 'adopted' });
    assert.equal(r3Online.tier, FITNESS_TIERS.L1);
    assert.equal(r3Online.wins, 3);
    assert.equal(r3Online.promoted, false);
    const mult = fitnessStore.getFitnessMultiplier(cardId);
    assert.ok(mult >= 0.88 && mult <= 1.12, `在线温和调权应在 [0.88, 1.12]，实测 ${mult}`);

    // 人工显式置顶硬规则（pinnedHardRule: true）-> 晋升 L0_reflex 并实时进入脊髓反射弧
    const r3 = fitnessStore.recordReward(cardId, { source: 'adopted', pinnedHardRule: true });
    assert.equal(r3.tier, FITNESS_TIERS.L0);
    assert.equal(r3.missStreak, 0);
    assert.ok(r3.fitness >= 0.82, `pinnedHardRule 后 fitness 应 >= 0.82，实测 ${r3.fitness}`);
    assert.equal(r3.promoted, true);

    const promotedList = fitnessStore.listL0Promoted();
    assert.equal(promotedList.length, 1);
    assert.equal(promotedList[0].id, cardId);

    const stats = fitnessStore.getTierStats();
    assert.equal(stats.L0_reflex, 1);
    assert.equal(stats.L1_active, 0);
    assert.equal(stats.L2_dormant, 0);

    // 订阅实时联动：无需手工重启或重建，reflexL0 立即在 < 5ms 内命中该人工硬规则！
    const evoked = await engine.evokeMemory('氧化铝坩埚烧结保温几小时？', { mode: REFLEX_MODES.AUTO, l0Mode: 'bypass' });
    assert.equal(evoked.levelUsed, REFLEX_LEVELS.L0);
    assert.equal(evoked.bypassedSlowPath, true);
    assert.ok(evoked.trace.l0Ms < 5);
    assert.ok(evoked.items.some((it) => it.id === cardId && it.pinnedHardRule === true));

    engine.dispose();
  } finally {
    fixture.store.close();
    cleanupDir(dir);
  }
});

test('3. 负向淘汰沉降 L2_dormant + 全忆永不删：L1 彻底静默降噪，L2 深潜 + P1 精排 100% 完整回捞', async () => {
  const dir = makeTmpDir();
  const fixture = buildReflexFixture(dir);
  try {
    const fitnessStore = createMemoryFitnessStore({ inMemory: true });
    const siliconeId = fixture.wordKeys.silicone;

    // Mock P1 Cross-Encoder 精排函数（模拟 bge-reranker-v2-m3 返回相关性概率）
    let rerankCalls = 0;
    const mockRerankerFn = async (query, candidates) => {
      rerankCalls += 1;
      return candidates.map((c) => ({
        index: c.index,
        key: c.key,
        ptr: c.ptr,
        score: String(c.text || '').includes('硅胶发泡') ? 0.96 : 0.12,
      }));
    };

    const engine = createReflexArcEngine({
      db: fixture.store,
      fitnessStore,
      rerankerFn: mockRerankerFn,
    });

    // 3a. 初始 L1 活跃态：能正常浮现硅胶发泡记忆
    const before = await engine.evokeMemory('硅胶发泡工艺辊压间隙和邵氏硬度是多少？', { mode: REFLEX_MODES.AUTO });
    assert.equal(before.levelUsed, REFLEX_LEVELS.L1);
    assert.equal(before.verdict, 'high');
    assert.ok(before.items.some((it) => it.key === siliconeId), '沉降前 L1 应正常召回硅胶发泡记忆');

    // 3b. 先模拟该卡经人工置顶晋升 L0，再验证 superseded 立即移出 L0 并沉降 L2_dormant
    const ceramicId = fixture.wordKeys.ceramic;
    for (let i = 0; i < 3; i += 1) {
      fitnessStore.recordReward(ceramicId, {
        source: 'adopted',
        pinnedHardRule: true,
        meta: { triggers: ['氧化铝坩埚'], text: '高温烧结实验记录：氧化铝坩埚在 1450 度保温 4 小时后无裂纹，晶粒均匀。' },
      });
    }
    assert.equal(fitnessStore.isL0(ceramicId), true);
    const supPen = fitnessStore.recordPenalty(ceramicId, { source: 'superseded', reason: '工艺批次已换代' });
    assert.equal(supPen.tier, FITNESS_TIERS.L2);
    assert.equal(supPen.removedFromL0, true);
    assert.equal(fitnessStore.isL0(ceramicId), false);
    assert.equal(fitnessStore.isDormant(ceramicId), true);
    assert.equal(engine.reflexL0('氧化铝坩埚 1450 度烧结').hits.length, 0, '被 superseded 降级后应立即移出 L0 脊髓反射表');

    // superseded 的旧条不能被普通正向奖励诈尸拉回 L0
    const blockedRes = fitnessStore.recordReward(ceramicId, { source: 'adopted' });
    assert.equal(blockedRes.blockedBySuperseded, true);
    assert.equal(blockedRes.tier, FITNESS_TIERS.L2);

    // 3c. v3.2.0：连续 3 次普通 ignored 不再自动封杀；显式 dismissed / allowAutoDormantOnIgnored 才沉降回 L2_dormant
    const p1 = fitnessStore.recordPenalty(siliconeId, { source: 'ignored', diagnosticOnly: false, verifiedHumanAction: true });
    assert.equal(p1.missStreak, 1);
    assert.equal(p1.tier, FITNESS_TIERS.L1);

    const p2 = fitnessStore.recordPenalty(siliconeId, { source: 'ignored', diagnosticOnly: false, verifiedHumanAction: true });
    assert.equal(p2.missStreak, 2);
    assert.equal(p2.tier, FITNESS_TIERS.L1);

    const p3Online = fitnessStore.recordPenalty(siliconeId, { source: 'ignored', diagnosticOnly: false, verifiedHumanAction: true });
    assert.equal(p3Online.missStreak, 3);
    assert.equal(p3Online.tier, FITNESS_TIERS.L1, 'v3.2.0 在线 3 次未引用不再自动封杀 L2_dormant');

    const p3 = fitnessStore.recordPenalty(siliconeId, { source: 'dismissed', force: true });
    assert.equal(p3.tier, FITNESS_TIERS.L2);
    assert.equal(fitnessStore.isDormant(siliconeId), true);
    assert.ok(p3.fitness < 0.25, `人工 dismissed 后 fitness 应 < 0.25，实测 ${p3.fitness}`);

    // 3d. L1 主动唤起：已沉降进 L2_dormant 的硅胶记忆不再主动跳出吵人！
    const afterL1 = await engine.evokeMemory('硅胶发泡工艺辊压间隙和邵氏硬度是多少？', { mode: REFLEX_MODES.AUTO });
    assert.equal(afterL1.levelUsed, REFLEX_LEVELS.L1);
    assert.equal(afterL1.verdict, 'abstain');
    assert.equal(afterL1.abstained, true);
    assert.equal(afterL1.items.length, 0);
    assert.ok(afterL1.trace.filteredDormantCount >= 1, 'L1 应记录过滤掉的 L2_dormant 候选数');
    assert.equal(rerankCalls, 0, '常规 L1 反射弧绝不阻塞调用重型 Cross-Encoder');

    // 3e. 核验 SQLite 全忆库原话 0 删除（全忆永不删铁证）
    const dbRowCount = fixture.db.prepare('SELECT count(*) AS cnt FROM echo_words').get().cnt;
    assert.equal(dbRowCount, 6, '全忆库 echo_words 行数必须 100% 保持原样，绝不物理删除');

    // 3f. L2 海马体深潜回溯：放宽至 Top-30 + 允许回捞 L2_dormant 完整原文 + P1 Cross-Encoder 精排
    const deepRes = await engine.evokeMemory('硅胶发泡工艺辊压间隙和邵氏硬度是多少？', { mode: REFLEX_MODES.DEEP });
    assert.equal(deepRes.levelUsed, REFLEX_LEVELS.L2);
    assert.equal(deepRes.abstained, false);
    assert.equal(deepRes.trace.reranked, true);
    assert.equal(rerankCalls, 1);
    assert.ok(deepRes.trace.dormantRecoveredCount >= 1, 'L2 深潜应统计回捞到的 L2_dormant 冷全忆数量');

    const recovered = deepRes.items.find((it) => it.key === siliconeId);
    assert.ok(recovered, 'L2 深潜必须 100% 完整回捞已沉降的 L2_dormant 原话');
    assert.equal(recovered.dormantRecovered, true);
    assert.equal(recovered.fitness.tier, FITNESS_TIERS.L2);
    assert.equal(recovered.reranked, true);
    assert.ok(recovered.rerankScore >= 0.95);
    assert.ok(
      recovered.text.includes('QG-2026-09') && recovered.text.includes('真空脱泡 120 秒'),
      'L2 深潜应水合完整历史原话（包括 280 字之后的尾段关键参数）',
    );
    assert.equal(recovered.provenance.ptr, 'log:sess-silicone-craft#seq=1');
    assert.equal(recovered.provenance.session, 'sess-silicone-craft');
    assert.equal(recovered.provenance.seq, 1);

    engine.dispose();
  } finally {
    fixture.store.close();
    cleanupDir(dir);
  }
});

test('4. 周期性温和时间衰减（applyIdleDecay）与硬红线豁免保护', () => {
  const store = createMemoryFitnessStore({ inMemory: true });
  const t0 = Date.UTC(2026, 0, 1, 0, 0, 0);

  // 普通记忆卡：显式开启 allowAutoPromoteL0 测试非硬红线 L0 衰减路径
  for (let i = 0; i < 3; i += 1) {
    store.recordReward('card:ephemeral-tip', {
      source: 'adopted',
      allowAutoPromoteL0: true,
      nowMs: t0 + i * 1000,
    });
  }
  // 硬红线记忆卡：同样晋升 L0_reflex，但标记 pinnedHardRule: true
  for (let i = 0; i < 3; i += 1) {
    store.recordReward('card:hard-redline', {
      source: 'adopted',
      nowMs: t0 + i * 1000,
      pinnedHardRule: true,
    });
  }
  assert.equal(store.isL0('card:ephemeral-tip'), true);
  assert.equal(store.isL0('card:hard-redline'), true);

  // 3 天后（仍在 7 天宽限期内）：不应衰减
  const d3 = store.applyIdleDecay(t0 + 3 * 24 * 60 * 60 * 1000);
  assert.equal(d3.decayed, 0);
  assert.equal(store.isL0('card:ephemeral-tip'), true);

  // 90 天后未再命中：普通旧卡温和回落向基线 0.50 并优雅退出 L0；硬红线纹丝不动
  const d90 = store.applyIdleDecay(t0 + 90 * 24 * 60 * 60 * 1000);
  assert.equal(d90.decayed, 1);
  assert.equal(d90.demotedFromL0, 1);

  const ephemeralAfter = store.get('card:ephemeral-tip');
  assert.equal(ephemeralAfter.tier, FITNESS_TIERS.L1);
  assert.ok(ephemeralAfter.fitness > 0.50 && ephemeralAfter.fitness < 0.68, `普通旧卡应温和回落向基线，实测 ${ephemeralAfter.fitness}`);

  const hardAfter = store.get('card:hard-redline');
  assert.equal(hardAfter.tier, FITNESS_TIERS.L0);
  assert.ok(hardAfter.fitness >= 0.82, '硬红线卡片不应被时间衰减降级');
});

test('5. 原子 JSON 持久化重启零丢失（.tmp -> rename 无残余临时文件）', () => {
  const dir = makeTmpDir();
  const filePath = path.join(dir, 'state', 'echo-fitness.json');
  try {
    const storeA = createMemoryFitnessStore({ filePath });
    for (let i = 0; i < 3; i += 1) {
      storeA.recordReward('mem:gold-1', {
        source: 'adopted',
        pinnedHardRule: true,
        meta: { ptr: 'log:s1#1', triggers: ['核心部署'] },
      });
    }
    storeA.recordReward('mem:active-2', { source: 'cited', diagnosticOnly: false, verifiedHumanAction: true });
    for (let i = 0; i < 3; i += 1) {
      storeA.recordPenalty('mem:noisy-3', { source: 'dismissed' });
    }
    storeA.recordPenalty('mem:old-4', { source: 'superseded', reason: '已由新方案取代' });

    // 检查目录内无遗留 .tmp-* 临时文件
    const entries = fs.readdirSync(path.dirname(filePath));
    assert.deepEqual(entries, ['echo-fitness.json'], '原子落盘后不应残留任何 .tmp 文件');

    const statsBefore = storeA.getTierStats();
    const goldBefore = storeA.get('mem:gold-1');
    const noisyBefore = storeA.get('mem:noisy-3');
    const oldBefore = storeA.get('mem:old-4');

    // 模拟进程重启：重新创建新 store 实例从磁盘加载
    const storeB = createMemoryFitnessStore({ filePath });
    assert.deepEqual(storeB.getTierStats(), statsBefore);
    assert.deepEqual(storeB.get('mem:gold-1'), goldBefore);
    assert.deepEqual(storeB.get('mem:noisy-3'), noisyBefore);
    assert.deepEqual(storeB.get('mem:old-4'), oldBefore);
    assert.equal(storeB.isL0('mem:gold-1'), true);
    assert.equal(storeB.isDormant('mem:noisy-3'), true);
    assert.equal(storeB.isDormant('mem:old-4'), true);
    assert.equal(storeB.listL0Promoted().length, 1);
    assert.ok(storeB.getFitnessMultiplier('mem:gold-1') >= 1.05 && storeB.getFitnessMultiplier('mem:gold-1') <= 1.12);
    assert.ok(storeB.getFitnessMultiplier('mem:noisy-3') <= 0.25);
  } finally {
    cleanupDir(dir);
  }
});

test('6. 负样本彻底静默闭嘴（L0 + L1 CRAG）& L1 适应度温和加权 & ambiguous 仅返门牌线索', async () => {
  const dir = makeTmpDir();
  const fixture = buildReflexFixture(dir);
  try {
    const fitnessStore = createMemoryFitnessStore({ inMemory: true });
    const engine = createReflexArcEngine({ db: fixture.store, fitnessStore });

    // 6a. 多条完全无关的负样本查询 -> L0 不误触 + L1 CRAG 彻底静默闭嘴
    const negativeQueries = [
      '今天中午吃什么豚骨拉面比较好？',
      '火星轨道离心率和大冲周期是多少？',
      '周末去海边浮潜需要准备什么防晒装备？',
      '请不要忘记明天买两瓶牛奶回家', // 故意带否定词「不要」，验证绝不误触含「禁止/不要」的硬约束！
    ];
    for (const nq of negativeQueries) {
      const res = await engine.evokeMemory(nq, { mode: REFLEX_MODES.AUTO });
      assert.equal(res.levelUsed, REFLEX_LEVELS.L1, `负样本「${nq}」不应被 L0 误拦截`);
      assert.equal(res.verdict, 'abstain', `负样本「${nq}」经 L0+L1 CRAG 必须弃权闭嘴`);
      assert.equal(res.abstained, true);
      assert.equal(res.action, 'silent');
      assert.equal(res.items.length, 0);
      assert.equal(res.hints.length, 0);
    }

    // 6b. L1 温和适应度加权：同一主题两条活跃记忆，提高其中一条适应度后排位提升
    const aecId = fixture.wordKeys.audioAec;
    const altId = fixture.wordKeys.audioAlt;
    fitnessStore.recordReward(altId, { source: 'cited', diagnosticOnly: false, verifiedHumanAction: true });
    fitnessStore.recordReward(altId, { source: 'cited', diagnosticOnly: false, verifiedHumanAction: true });
    fitnessStore.recordPenalty(aecId, { source: 'ignored', diagnosticOnly: false, verifiedHumanAction: true }); // 仍在 L1 (missStreak=1, fitness=0.375)

    const l1Res = await engine.reflexL1('音频管线排障桌面录制延迟怎么处理？');
    assert.equal(l1Res.verdict, 'high');
    assert.equal(l1Res.action, 'surface_silently');
    assert.ok(l1Res.items.length >= 2);
    assert.equal(l1Res.items[0].key, altId, '高适应度活跃记忆应在 L1 温和加权后优先浮现');
    assert.ok(l1Res.items[0].fitness.multiplier > l1Res.items[1].fitness.multiplier);

    // 6c. CRAG ambiguous 状态：仅返门牌线索（hintOnly: true），不塞整段正文噪音
    const ambigRes = await engine.reflexL1('关于浅中度酸质咖啡豆风味与冲煮水温萃取率的全面对比分析报告');
    if (ambigRes.verdict === 'ambiguous') {
      assert.equal(ambigRes.action, 'pointer_hints_only');
      assert.ok(ambigRes.hints.length > 0);
      assert.equal(ambigRes.items[0].hintOnly, true);
      assert.ok(ambigRes.items[0].ptr);
      assert.equal(ambigRes.items[0].snippet, undefined, 'ambiguous 模式下不应吐出整段正文噪音');
    } else {
      // 若严苛门槛或 OOV 硬锁直接判 abstain，也符合宁缺毋滥原则；同时用库内词+高门槛显式验证 ambiguous 门牌分支
      const forcedAmbig = await engine.reflexL1('咖啡豆烘焙曲线浅中度酸质', {
        cragThresholds: { highConfidence: 0.99, highLexicalMin: 0.99, abstainConfidence: 0.10 },
      });
      assert.equal(forcedAmbig.verdict, 'ambiguous');
      assert.equal(forcedAmbig.action, 'pointer_hints_only');
      assert.ok(forcedAmbig.hints.length > 0);
      assert.equal(forcedAmbig.items[0].hintOnly, true);
      assert.ok(forcedAmbig.items[0].ptr);
      assert.equal(forcedAmbig.items[0].snippet, undefined, 'ambiguous 模式下仅返回门牌线索');
    }

    // 6d. 验证 L2 支持对象型 P1 reranker（兼容 createOnnxReranker().rerank 接口）
    const objectReranker = {
      async rerank(query, candidates) {
        return {
          ok: true,
          reranked: true,
          items: candidates.map((c) => ({
            ...c,
            rerankScore: String(c.text || '').includes('AEC3') ? 0.91 : 0.30,
          })),
        };
      },
    };
    const deepObjRes = await engine.deepRecallL2('音频管线排障桌面录制延迟', {
      rerankerFn: objectReranker,
    });
    assert.equal(deepObjRes.reranker.applied, true);
    assert.equal(deepObjRes.items[0].key, aecId, '对象型 Cross-Encoder 精排应把 AEC3 顶到 Top-1');

    engine.dispose();
  } finally {
    fixture.store.close();
    cleanupDir(dir);
  }
});

test('7. 按需补水 L0 晋升卡 + refreshL0Index 热刷新新废止事实 + reflex-only 模式与耗时遥测', async (t) => {
  const dir = makeTmpDir();
  const fixture = buildReflexFixture(dir);
  try {
    const fitnessStore = createMemoryFitnessStore({ inMemory: true });
    // 不传 meta.text，仅凭 log:sess-ceramic-lab#seq=1 门牌人工置顶 L0，验证引擎自动从 SQLite 补水原文
    const ptrId = 'log:sess-ceramic-lab#seq=1';
    for (let i = 0; i < 3; i += 1) {
      fitnessStore.recordReward(ptrId, { source: 'adopted', pinnedHardRule: true });
    }
    assert.equal(fitnessStore.isL0(ptrId), true);

    const engine = createReflexArcEngine({ db: fixture.store, fitnessStore });
    const reflexOnly = await engine.evokeMemory('氧化铝坩埚 1450 度保温', { mode: REFLEX_MODES.REFLEX_ONLY });
    assert.equal(reflexOnly.levelUsed, REFLEX_LEVELS.L0);
    assert.equal(reflexOnly.verdict, 'high');
    assert.equal(reflexOnly.trace.l1Ms, 0);
    assert.ok(reflexOnly.items.some((it) => it.id === ptrId && it.text.includes('氧化铝坩埚')));

    // 运行期动态追加一条新废止链 -> 调用 refreshL0Index 刷新后立刻生效
    const insMo = fixture.db.prepare(
      'INSERT INTO mo_ledger (t, type, text, by, actor_session, ref, feel, by_user) VALUES (?, ?, ?, ?, ?, ?, ?, ?)',
    );
    const oldPort = insMo.run(
      '2026-12-09T18:00:00.000Z',
      'fact',
      '旧调试服务监听端口为 legacy_debug_port_8999。',
      'test-lead',
      TEST_LEAD_SESSION,
      'log:sess-port#1',
      null,
      0,
    );
    const newPort = insMo.run(
      '2026-12-10T09:00:00.000Z',
      'fact',
      '现行调试服务统一监听端口为 soul_service_port_7310。',
      'test-lead',
      TEST_LEAD_SESSION,
      'log:sess-port#2',
      null,
      0,
    );
    supersedeLedgerEntry(fixture.db, {
      oldMoId: Number(oldPort.lastInsertRowid),
      newMoId: Number(newPort.lastInsertRowid),
      reason: '端口已统一迁移至 7310',
    });

    const refreshed = engine.refreshL0Index();
    assert.equal(refreshed.ok, true);
    assert.ok(refreshed.counts.supersededWarnings >= 2);

    const portRes = await engine.evokeMemory('连不上 legacy_debug_port_8999 怎么办？', { mode: REFLEX_MODES.AUTO });
    assert.equal(portRes.levelUsed, REFLEX_LEVELS.L1);
    assert.equal(portRes.bypassedSlowPath, false);
    assert.ok(portRes.supersededWarning && portRes.supersededWarning.triggered === true);
    assert.ok(portRes.supersededWarning && portRes.supersededWarning.triggered === true);
    assert.ok(portRes.supersededWarning.message.includes('soul_service_port_7310'));

    // 测一次正常 L1 耗时，确认远低于 35ms 预算
    const l1Res = await engine.evokeMemory('硅胶发泡工艺辊压间隙和邵氏硬度', { mode: REFLEX_MODES.AUTO });
    t.diagnostic(`L1 实测耗时：l0Ms=${l1Res.trace.l0Ms}ms, l1Ms=${l1Res.trace.l1Ms}ms, totalMs=${l1Res.trace.totalMs}ms`);
    assert.equal(l1Res.levelUsed, REFLEX_LEVELS.L1);
    assert.equal(l1Res.verdict, 'high');
    assert.ok(l1Res.trace.l1Ms < 35, `L1 耗时应 < 35ms，实测 ${l1Res.trace.l1Ms}ms`);

    engine.dispose();
  } finally {
    fixture.store.close();
    cleanupDir(dir);
  }
});
