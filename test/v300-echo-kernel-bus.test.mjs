// test/v300-echo-kernel-bus.test.mjs —— AgentSoul v3.0 Wave 1 端到端闭环验收测试
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import crypto from 'node:crypto';
import { openMetaStore } from '../src/db/index.mjs';
import { buildSearchText } from '../src/db/search.mjs';
import { supersedeLedgerEntry } from '../src/memory/ledger-service.mjs';
import { echoHybridSearch } from '../src/db/echo-hybrid-search.mjs';
import { createEchoMemoryKernel, formatReflexTailSection } from '../src/memory/echo-kernel.mjs';
import { handleEchoQueryHttp, isEchoQueryPath } from '../src/web/echo-query-http.mjs';

function seedTestMetaDb() {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'echo-v3-kernel-'));
  const dbPath = path.join(tmpDir, 'meta.sqlite');
  const store = openMetaStore({ path: dbPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-10T00:00:00.000Z';

  db.prepare(`
    INSERT INTO echo_index_sources
      (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json,
       words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)
    VALUES ('src-v3', '/virtual/v3', 'echo-index/1', 'log', 1, 'committed', 6, '{"seq":6}', 6, 0, 0, 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', 1024, ?, ?, 'test')
  `).run(now, now);

  const sha = (s) => crypto.createHash('sha256').update(String(s), 'utf8').digest('hex');
  const insertWord = db.prepare(`
    INSERT INTO echo_words (
      echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log,
      role, kind, len, truncated, text, content_hash, content_class
    ) VALUES ('src-v3', ?, ?, ?, ?, 'ws-v3', ?, 1, 'v3.jsonl', 'assistant', 'message', ?, 0, ?, ?, 'dialogue')
  `);
  const insertFts = db.prepare(
    'INSERT INTO echo_words_fts (rowid, search_text, raw_text, echo_source_id, word_ord, session, seq) VALUES (?, ?, ?, ?, ?, ?, ?)',
  );

  const words = [
    [0, 'sess-a', 1, '2026-11-01T10:00:00.000Z', '上下文预算默认比例设置为 0.75，避免爆窗。'],
    [1, 'sess-b', 2, '2026-12-01T10:00:00.000Z', '架构别名登记：“赤道缓存池”在底层指向热矩阵对象 TinyLfuPool。'],
    [2, 'sess-c', 3, '2026-12-02T10:00:00.000Z', '对象 TinyLfuPool 资源配额：常驻内存硬上限由参数 cacheCapMB 锁定为 256 MB。'],
    [3, 'sess-d', 4, '2026-12-03T10:00:00.000Z', '排查记录 ECONNREFUSED 3002：本地网关未监听 3002 端口，调整启动顺序修复。'],
    [4, 'sess-d', 5, '2026-12-03T10:05:00.000Z', '排查记录 ECONNREFUSED 7310：核心进程尚未绑定 7310 端口导致拒连。'],
    [5, 'sess-e', 6, '2026-12-04T10:00:00.000Z', '常规配置备忘：修改本地配置文件后建议查看系统运行日志确认界面加载正常。'],
  ];

  for (const [ord, sess, seq, t, txt] of words) {
    const rid = Number(insertWord.run(ord, ord + 1, t, sess, seq, txt.length, txt, sha(txt)).lastInsertRowid);
    const built = buildSearchText(txt);
    insertFts.run(rid, built.searchText, txt, 'src-v3', ord, sess, seq);
  }

  // 插入旧《墨》与新《墨》，并建立双时态废止链
  const insMo = db.prepare('INSERT INTO mo_ledger (t, type, text, by, by_user) VALUES (?, ?, ?, ?, 0)');
  const oldMoId = Number(insMo.run('2026-11-01T10:00:00.000Z', 'fact', '旧定案：DEFAULT_BUDGET_RATIO 上下文预算默认比例设置为 0.75。', 'test').lastInsertRowid);
  const newMoId = Number(insMo.run('2026-12-09T10:00:00.000Z', 'fact', '最新定案：DEFAULT_BUDGET_RATIO 上下文预算默认比例已提升为 0.90，替代原 0.75。', 'test').lastInsertRowid);
  supersedeLedgerEntry(db, {
    oldMoId,
    newMoId,
    reason: '预算比例升级',
    validUntil: '2026-12-09T10:00:00.000Z',
  });

  // 同步 FTS5（触发器或手工 rebuild）
  try { db.exec("INSERT INTO echo_words_fts(echo_words_fts) VALUES('rebuild')"); } catch {}

  return {
    tmpDir,
    dbPath,
    store,
    db,
    oldMoId,
    newMoId,
    cleanup() {
      try { store.close(); } catch {}
      try { fs.rmSync(tmpDir, { recursive: true, force: true }); } catch {}
    },
  };
}

test('1. 四路融合：POSIX 错误码+端口精准区分、跨表级联废止、2-Hop 实体桥接、全泛词负样本 CRAG 弃权', async () => {
  const env = seedTestMetaDb();
  try {
    // 1a. POSIX 错误码 + 端口号精确命中 3002 而非 7310
    const rPort = await echoHybridSearch(env.db, '端口排查日志里 ECONNREFUSED 3002 怎么修的？', { limit: 5 });
    assert.equal(rPort.abstained, false);
    assert.equal(rPort.results[0].ptr, 'log:sess-d#seq=4');

    // 1b. camelCase <-> SNAKE_CASE 等价 + 跨表级联废止：新《墨》稳居 Top-1，旧原文帧也被级联标记 superseded
    const rStale = await echoHybridSearch(env.db, '上下文预算默认比例 budgetRatio 现在改为多少？', { limit: 5 });
    assert.equal(rStale.abstained, false);
    assert.equal(rStale.results[0].kind, 'mo_ledger');
    assert.equal(rStale.results[0].rowId, env.newMoId);
    assert.equal(rStale.results[0].superseded, false);
    assert.ok((rStale.channels.cascade?.cascadedWords || 0) >= 1, '应级联压制含旧值 0.75 的 echo_words 原文帧');

    // 1c. 2-Hop 实体桥接：问“赤道缓存池”内存上限 → 借 TinyLfuPool 跳到 256 MB 规格帧
    const rHop = await echoHybridSearch(env.db, '“赤道缓存池”允许占用的最大内存上限是多少 MB？', { limit: 5 });
    assert.equal(rHop.abstained, false);
    const hopPtrs = rHop.results.map((x) => x.ptr);
    assert.ok(hopPtrs.includes('log:sess-c#seq=3'), `应通过 2-hop 实体桥接命中 seq=3，实际=${hopPtrs.join(',')}`);
    assert.ok(rHop.channels.bridge?.bridges?.includes('TinyLfuPool'));

    // 1d. 负样本（全泛词 + 跨领域）：CRAG 果断弃权闭嘴
    const rNeg1 = await echoHybridSearch(env.db, '日志报错了怎么处理？', { limit: 5 });
    assert.equal(rNeg1.abstained, true);
    assert.equal(rNeg1.verdict, 'abstain');
    assert.equal(rNeg1.results.length, 0);

    const rNeg2 = await echoHybridSearch(env.db, 'Kubernetes Ingress 证书自动续签失败原因是什么？', { limit: 5 });
    assert.equal(rNeg2.abstained, true);
    assert.equal(rNeg2.verdict, 'abstain');
    assert.equal(rNeg2.results.length, 0);
  } finally {
    env.cleanup();
  }
});

test('2. EchoMemoryKernel 神经总线：换气 activePtrs 去重、冷库回页标记、回合反馈驱动晋升 L0 与沉降 L2_dormant', async () => {
  const env = seedTestMetaDb();
  try {
    const kernel = createEchoMemoryKernel({
      dataDir: env.tmpDir,
      db: env.db,
    });

    // 2a. activePtrs 去重 + pagedOutPtrs 冷库回页标注
    const r1 = await kernel.recall({
      sessionId: 's-1',
      query: 'ECONNREFUSED 3002 端口排查',
      activePtrs: ['log:sess-d#seq=5'],
      pagedOutPtrs: ['log:sess-d#seq=4'],
    });
    assert.equal(r1.ok, true);
    assert.equal(r1.abstained, false);
    assert.equal(r1.results[0].ptr, 'log:sess-d#seq=4');
    assert.equal(r1.results[0].pagedInFromCold, true);
    assert.equal(r1.coldPageIns, 1);

    const tailSec = formatReflexTailSection(r1);
    assert.ok(tailSec && tailSec.id === 'echo-reflex-kernel');
    assert.ok(tailSec.text.includes('冷库回页'));

    // 2b. 回合反馈闭环：连续采纳 3 次晋升 L0，手动 pin/wake/dormant 正常流转
    for (let i = 0; i < 3; i += 1) {
      const rx = await kernel.recall({ sessionId: 's-1', query: 'ECONNREFUSED 3002 端口排查' });
      kernel.observeOutcome({
        traceId: rx.traceId,
        sessionId: 's-1',
        replyText: '根据历史记录 log:sess-d#seq=4，ECONNREFUSED 3002 是本地网关启动顺序问题。',
      });
    }
    const fit1 = kernel.getFitnessSnapshot();
    assert.ok(fit1.counts.l0Reflex >= 1, '连续引用 3 次应晋升至 L0_reflex');

    // 手动让一条记忆休眠沉降，再一键唤醒
    kernel.applyFitnessAction({ id: 'log:sess-e#seq=6', action: 'dormant' });
    const fit2 = kernel.getFitnessSnapshot();
    assert.ok(fit2.l2Dormant.some((x) => x.id === 'log:sess-e#seq=6'));

    kernel.applyFitnessAction({ id: 'log:sess-e#seq=6', action: 'wake' });
    const fit3 = kernel.getFitnessSnapshot();
    assert.ok(!fit3.l2Dormant.some((x) => x.id === 'log:sess-e#seq=6'));

    // 2c. Darwin-ECHO 默认策略严格关闭自动烧额度，上限 <= 20 题
    const dSnap = kernel.getDarwinSnapshot();
    assert.equal(dSnap.policy.autoWeeklyEnabled, false);
    assert.ok(dSnap.policy.maxJudgeCases <= 20);
    const updatedPolicy = kernel.setAutoWeeklyPolicy({ enabled: true, maxJudgeCases: 999 });
    assert.equal(updatedPolicy.autoWeeklyEnabled, true);
    assert.equal(updatedPolicy.maxJudgeCases, 20);
    kernel.setAutoWeeklyPolicy({ enabled: false });

    const obs = kernel.getObservabilitySnapshot();
    assert.equal(obs.version, 'echo-kernel/3.0');
    assert.ok(obs.counters.totalRecalls >= 4);
    assert.ok(kernel.getRecentTraces(10).length >= 4);
    kernel.close();
  } finally {
    env.cleanup();
  }
});

test('3. HTTP /api/echo/kernel/* 与 /api/echo/darwin/* 路由鉴权、只读门禁与全量接线核验', async () => {
  const env = seedTestMetaDb();
  const kernel = createEchoMemoryKernel({ dataDir: env.tmpDir, db: env.db });

  assert.equal(isEchoQueryPath('/api/echo/kernel/status'), true);
  assert.equal(isEchoQueryPath('/api/echo/kernel/traces'), true);
  assert.equal(isEchoQueryPath('/api/echo/kernel/fitness'), true);
  assert.equal(isEchoQueryPath('/api/echo/darwin/status'), true);
  assert.equal(isEchoQueryPath('/api/echo/darwin/evolve'), true);

  let readonlyFlag = false;
  const server = http.createServer(async (req, res) => {
    const handled = await handleEchoQueryHttp(req, res, {
      config: { dataDir: env.tmpDir },
      echoKernel: kernel,
      auth: { check: () => true, needsAuth: () => false },
      readonly: readonlyFlag,
    });
    if (!handled) {
      res.writeHead(404);
      res.end('not found');
    }
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const base = `http://127.0.0.1:${port}`;

  try {
    const st = await fetch(`${base}/api/echo/kernel/status`).then((r) => r.json());
    assert.equal(st.ok, true);
    assert.equal(st.available, true);
    assert.equal(st.version, 'echo-kernel/3.0');

    const rc = await fetch(`${base}/api/echo/kernel/recall`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ query: 'ECONNREFUSED 3002' }),
    }).then((r) => r.json());
    assert.equal(rc.ok, true);
    assert.equal(rc.results[0].ptr, 'log:sess-d#seq=4');

    const tr = await fetch(`${base}/api/echo/kernel/traces`).then((r) => r.json());
    assert.equal(tr.ok, true);
    assert.ok(tr.count >= 1);

    const ds = await fetch(`${base}/api/echo/darwin/status`).then((r) => r.json());
    assert.equal(ds.ok, true);
    assert.equal(ds.policy.autoWeeklyEnabled, false);

    // 只读模式拦写
    readonlyFlag = true;
    const roRes = await fetch(`${base}/api/echo/darwin/policy`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ autoWeeklyEnabled: true }),
    });
    assert.equal(roRes.status, 403);

    // 静态核查主循环与 Core 入口真接线
    const loopSrc = fs.readFileSync(path.resolve('src/agent/loop.mjs'), 'utf8');
    const coreSrc = fs.readFileSync(path.resolve('src/core-entry.mjs'), 'utf8');
    const srvSrc = fs.readFileSync(path.resolve('src/web/server.mjs'), 'utf8');
    assert.ok(loopSrc.includes('this.__echoKernel.recall'));
    assert.ok(loopSrc.includes('this.__echoKernel.observeOutcome'));
    assert.ok(coreSrc.includes('createEchoMemoryKernel'));
    assert.ok(srvSrc.includes('globalThis.__echoKernel'));
  } finally {
    await new Promise((resolve) => server.close(resolve));
    kernel.close();
    env.cleanup();
  }
});
