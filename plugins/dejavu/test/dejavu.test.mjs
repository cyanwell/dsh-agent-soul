import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { openSqlite } from '../lib/db.mjs';
import {
  VEC_DIM,
  ensureDejaVuSchema,
  upsertCard,
  getCard,
  listCards,
  setCardStatus,
  appendHistory,
  listHistory,
  rollbackCard,
  insertSeed,
  listSeeds,
  deleteSeed,
  getStateMark,
  setStateMark,
} from '../lib/store.mjs';
import {
  filterInputV2,
  isPollutedDialogueRow,
  computeThreshold,
  applyConflictTransition,
  createDejaVuEngine,
} from '../lib/engine.mjs';
import {
  isSubagentRequest,
  createDejaVuContinuity,
} from '../lib/continuity.mjs';
import { createDejaVuHttpHandler } from '../lib/http.mjs';
import { createDejaVuWorker } from '../lib/worker.mjs';
import { activate } from '../index.mjs';

function makeTmpDir(prefix = 'dejavu-test-') {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function unitVec(axis) {
  const v = new Float32Array(VEC_DIM);
  v[axis % VEC_DIM] = 1.0;
  return v;
}

function mockEmbedder(texts) {
  return texts.map((raw) => {
    const t = String(raw || '');
    if (t.includes('水培薄荷') || t.includes('阳台植物')) return unitVec(1);
    if (t.includes('量子计算') || t.includes('超导比特')) return unitVec(2);
    if (t.includes('手冲咖啡') || t.includes('浅烘豆子')) return unitVec(3);
    if (t.includes('机械键盘') || t.includes('热插拔轴体')) return unitVec(4);
    return unitVec(99);
  });
}

function createMockMetaDb(metaPath) {
  const db = openSqlite(metaPath, { mode: 'readwrite' });
  db.exec(`
    CREATE TABLE echo_index_sources (echo_source_id INTEGER PRIMARY KEY, namespace TEXT);
    CREATE TABLE echo_words (
      echo_source_id INTEGER,
      session TEXT,
      seq INTEGER,
      t TEXT,
      role TEXT,
      content_class TEXT,
      text TEXT
    );
  `);
  db.prepare('INSERT INTO echo_index_sources (echo_source_id, namespace) VALUES (1, ?)').run('log');
  const ins = db.prepare('INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?, ?)');
  // 真实主会话
  ins.run(1, 'session-human-01', 1, '2026-12-01T10:00:00.000Z', 'user', 'dialogue', '我最近在阳台搞水培薄荷，已经长出第三批嫩芽了，准备换营养液。');
  ins.run(1, 'session-human-01', 2, '2026-12-01T10:01:00.000Z', 'assistant', 'dialogue', '薄荷水培长得很快，建议每两周换一次清水并控制光照。');
  ins.run(1, 'session-human-01', 3, '2026-12-01T10:05:00.000Z', 'user', 'dialogue', '好的，那我明天顺便把光照支架也装上，再看看新叶颜色。');
  ins.run(1, 'session-human-01', 4, '2026-12-01T10:06:00.000Z', 'assistant', 'dialogue', '装完补光支架后注意离叶面留出二十厘米距离避免灼伤。');
  // 委员会子代理会话（必须被过滤）
  ins.run(1, 'committee-audit-99', 1, '2026-12-02T10:00:00.000Z', 'user', 'dialogue', '你是智能体委员会审计员，请对方案做盲审。');
  ins.run(1, 'committee-audit-99', 2, '2026-12-02T10:01:00.000Z', 'assistant', 'dialogue', '已收到，开始逐条核验。');
  db.close();
}

function invokeHandler(handler, { method = 'GET', url = '/', body = undefined, headers = {}, remoteAddress = '127.0.0.1' } = {}) {
  return new Promise((resolve, reject) => {
    const req = {
      method,
      url,
      headers,
      body,
      socket: { remoteAddress },
    };
    let statusCode = 200;
    let resHeaders = {};
    let rawBody = '';
    const res = {
      writableEnded: false,
      headersSent: false,
      writeHead(code, hdrs = {}) {
        statusCode = code;
        resHeaders = hdrs;
        this.headersSent = true;
      },
      end(chunk = '') {
        rawBody += String(chunk || '');
        this.writableEnded = true;
        let json = null;
        try { json = JSON.parse(rawBody); } catch {}
        resolve({ status: statusCode, headers: resHeaders, text: rawBody, json });
      },
    };
    Promise.resolve(handler(req, res, {})).catch(reject);
  });
}

test('store: CRUD, rollback, seeds, and watermark state marks', () => {
  const dir = makeTmpDir();
  const dbPath = path.join(dir, 'dejavu.db');
  const db = openSqlite(dbPath, { mode: 'readwrite' });
  try {
    ensureDejaVuSchema(db);
    assert.equal(getStateMark(db, 'dejavu_word_rowid'), 0);
    setStateMark(db, 'dejavu_word_rowid', 420);
    assert.equal(getStateMark(db, 'dejavu_word_rowid'), 420);

    const c = upsertCard(db, {
      cardId: 'bc:mint',
      topic: '阳台水培薄荷',
      scope: '仅记录阳台薄荷种植现状',
      cardKind: 'status',
      currentText: '已水培发芽并准备补光',
      evidencePtrs: ['log:session-human-01#seq=1'],
      vec: unitVec(1),
    });
    assert.equal(c.cardId, 'bc:mint');
    assert.equal(c.hasVec, true);

    appendHistory(db, {
      cardId: 'bc:mint',
      text: '刚买回薄荷种子准备发芽',
      validFrom: '2026-11-20T00:00:00.000Z',
      validUntil: '2026-12-01T00:00:00.000Z',
      reason: 'flip',
    });
    assert.equal(listHistory(db, 'bc:mint').length, 1);

    const rb = rollbackCard(db, 'bc:mint');
    assert.equal(rb.ok, true);
    assert.equal(rb.card.currentText, '刚买回薄荷种子准备发芽');
    assert.equal(listHistory(db, 'bc:mint').length, 2);

    const arch = setCardStatus(db, 'bc:mint', 'archived');
    assert.equal(arch.status, 'archived');
    assert.equal(listCards(db, { status: 'active' }).length, 0);

    insertSeed(db, {
      seedId: 'sd:coffee',
      seedTopic: '手冲咖啡',
      note: '偏爱水洗浅烘埃塞豆',
      sessionId: 's1',
      vec: unitVec(3),
    });
    assert.equal(listSeeds(db).length, 1);
    deleteSeed(db, 'sd:coffee');
    assert.equal(listSeeds(db).length, 0);
  } finally {
    db.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('FilterV2 & pollution guard filter system noise and allow substantive queries', () => {
  assert.equal(filterInputV2('').ok, false);
  assert.equal(filterInputV2('好的收到').reason, 'too_short_han');
  assert.equal(filterInputV2('[既视感] 0.91 · 某个主题：内容内容内容内容').reason, 'sys_prefix');
  assert.equal(filterInputV2('<runtime_tail>\n以下是本次请求的运行时附注：测试内容很多汉字').reason, 'sys_prefix');
  assert.equal(filterInputV2('请检查一下重启好了没，应该可以了吧？').reason, 'ack_noise');
  assert.equal(filterInputV2('请帮我看下 123e4567-e89b-12d3-a456-426614174000 这条记录的内容').reason, 'uuid');
  assert.equal(
    filterInputV2('【自定义前缀】我想查一下阳台水培薄荷最近怎么样了', { extraNonHumanPrefixes: ['【自定义前缀】'] }).reason,
    'sys_prefix',
  );
  assert.equal(filterInputV2('最近阳台水培薄荷的新叶长得不错，要不要换一波营养液？').ok, true);
  assert.equal(isPollutedDialogueRow({ session: 'committee-1', role: 'user', text: '正常文本' }), true);
  assert.equal(isPollutedDialogueRow({ session: 'session-1', role: 'user', text: '普通用户发言' }), false);
});

test('G7 conflict state machine: reinforce, anti-drift, accumulate, warn, flip, and dedup', () => {
  const baseCard = {
    cardId: 'bc:coffee',
    topic: '手冲咖啡偏好',
    scope: '仅记录手冲咖啡豆风味偏好',
    cardKind: 'status',
    currentText: '目前主要喝浅烘水洗埃塞豆',
    updatedAt: '2026-12-01T00:00:00.000Z',
    confirmCount: 1,
    conflictScore: 0,
    lastConflictAt: null,
    pendingText: '',
    pendingPtr: '',
    evidencePtrs: [],
    lastSessionId: 's0',
  };
  assert.ok(computeThreshold('status', 1) > 2.5);

  // 同会话去重
  const same = applyConflictTransition(baseCard, { in_scope: true, relation: 'contradict', hardness: 'committed', candidate: '改成深烘' }, {
    sessionId: 's0',
    nowIso: '2026-12-02T00:00:00.000Z',
  });
  assert.equal(same.action, 'skip_same_session');

  // Anti-Drift 守卫：标 reinforce 但语义余弦过低 -> 降级为 drift
  const ad = applyConflictTransition(baseCard, { in_scope: true, relation: 'reinforce', hardness: 'stated', candidate: '彻底戒咖啡改喝乌龙茶' }, {
    sessionId: 's1',
    nowIso: '2026-12-02T00:00:00.000Z',
    curCos: 0.25,
  });
  assert.equal(ad.effRelation, 'drift');
  assert.equal(ad.action, 'accumulate');

  // 强推翻直接翻转
  const flip = applyConflictTransition(ad.nextCard, { in_scope: true, relation: 'contradict', hardness: 'committed', candidate: '已彻底戒掉咖啡改喝乌龙茶' }, {
    sessionId: 's2',
    nowIso: '2026-12-03T00:00:00.000Z',
    pendCos: 0.85,
    triggerPtr: 'log:s2#seq=3',
  });
  assert.equal(flip.action, 'flip');
  assert.equal(flip.nextCard.currentText, '已彻底戒掉咖啡改喝乌龙茶');
  assert.equal(flip.historyRecord.text, '目前主要喝浅烘水洗埃塞豆');
});

test('engine recall: vector hit, z-score pass, same-turn dedup & same-session cooldown', async () => {
  const dir = makeTmpDir();
  const dbPath = path.join(dir, 'dejavu.db');
  try {
    const db = openSqlite(dbPath, { mode: 'readwrite' });
    ensureDejaVuSchema(db);
    // 需要 >= 11 张不同轴向量卡片，保证 top-1 z-score >= 3.1（z_max = sqrt(N-1)）
    const samples = [
      ['bc:mint', '阳台水培薄荷', '已发芽准备补光', 1],
      ['bc:qc', '量子计算学习', '正在看超导比特纠错论文', 2],
      ['bc:coffee', '手冲咖啡', '偏爱浅烘豆子', 3],
      ['bc:kb', '机械键盘', '喜欢安静线性热插拔轴体', 4],
      ['bc:c5', '话题五', '说明五', 5],
      ['bc:c6', '话题六', '说明六', 6],
      ['bc:c7', '话题七', '说明七', 7],
      ['bc:c8', '话题八', '说明八', 8],
      ['bc:c9', '话题九', '说明九', 9],
      ['bc:c10', '话题十', '说明十', 10],
      ['bc:c11', '话题十一', '说明十一', 11],
      ['bc:c12', '话题十二', '说明十二', 12],
    ];
    for (const [id, topic, text, axis] of samples) {
      upsertCard(db, { cardId: id, topic, scope: topic, currentText: text, vec: unitVec(axis) });
    }
    db.close();

    const engine = createDejaVuEngine({ dbPath, embedder: mockEmbedder });
    await engine.warm();

    const q = '我最近在阳台种的水培薄荷长得特别快，是不是要换水了？';
    const dry = await engine.recall({ text: q, sessionId: 'sess-1', dryRun: true });
    assert.equal(dry.hit, true);
    assert.equal(dry.cardId, 'bc:mint');
    assert.ok(dry.hint.startsWith('[既视感]'));

    const real1 = await engine.recall({ text: q, sessionId: 'sess-1', dryRun: false });
    assert.equal(real1.hit, true);

    const sameTurn = await engine.recall({ text: q, sessionId: 'sess-1', dryRun: false });
    assert.equal(sameTurn.hit, false);
    assert.equal(sameTurn.reason, 'dedup_same_turn');

    const cooled = await engine.recall({ text: '阳台植物水培薄荷再观察几天看看叶子颜色变化吧', sessionId: 'sess-1', dryRun: false });
    assert.equal(cooled.hit, false);
    assert.equal(cooled.reason, 'cooldown_same_session');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('P0-5 engine recall: breaks Samuelson deadlock for N = 1, 4, 8 active cards while blocking low/flat matches', async () => {
  const queryText = '我最近在阳台种的水培薄荷长得特别快，是不是要换水了？';
  const lowMatchQuery = '今天下午想去城南公园散散步看看落日和晚霞顺便拍点风景照片。';

  // N = 0 -> cards_insufficient
  {
    const dir = makeTmpDir('dejavu-n0-');
    const dbPath = path.join(dir, 'dejavu.db');
    try {
      const db = openSqlite(dbPath, { mode: 'readwrite' });
      ensureDejaVuSchema(db);
      db.close();
      const engine = createDejaVuEngine({ dbPath, embedder: mockEmbedder });
      const r = await engine.recall({ text: queryText, sessionId: 's-n0', dryRun: true });
      assert.equal(r.hit, false);
      assert.equal(r.reason, 'cards_insufficient');
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }

  // N = 1, 4, 8: strong match MUST trigger; low match MUST NOT trigger
  for (const cardCount of [1, 4, 8]) {
    const dir = makeTmpDir(`dejavu-n${cardCount}-`);
    const dbPath = path.join(dir, 'dejavu.db');
    try {
      const db = openSqlite(dbPath, { mode: 'readwrite' });
      ensureDejaVuSchema(db);
      upsertCard(db, {
        cardId: 'bc:mint',
        topic: '阳台水培薄荷',
        scope: '阳台水培薄荷',
        currentText: '已发芽准备补光',
        vec: unitVec(1),
      });
      for (let i = 2; i <= cardCount; i++) {
        upsertCard(db, {
          cardId: `bc:other-${i}`,
          topic: `其他话题${i}`,
          scope: `其他话题${i}`,
          currentText: `说明${i}`,
          vec: unitVec(i),
        });
      }
      db.close();

      const engine = createDejaVuEngine({ dbPath, embedder: mockEmbedder });
      await engine.warm();

      const hitRes = await engine.recall({ text: queryText, sessionId: `s-${cardCount}`, dryRun: true });
      assert.equal(hitRes.hit, true, `N=${cardCount} 强匹配必须触发（实际 reason=${hitRes.reason}）`);
      assert.equal(hitRes.cardId, 'bc:mint');

      const missRes = await engine.recall({ text: lowMatchQuery, sessionId: `s-${cardCount}`, dryRun: true });
      assert.equal(missRes.hit, false, `N=${cardCount} 低匹配绝不能误触发`);
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }

  // N = 4 平坦高相似（gap12 < 0.05）不得误触发
  {
    const dir = makeTmpDir('dejavu-n4-flat-');
    const dbPath = path.join(dir, 'dejavu.db');
    try {
      const db = openSqlite(dbPath, { mode: 'readwrite' });
      ensureDejaVuSchema(db);
      for (let i = 1; i <= 4; i++) {
        upsertCard(db, {
          cardId: `bc:flat-${i}`,
          topic: `薄荷分身${i}`,
          scope: `薄荷分身${i}`,
          currentText: `内容${i}`,
          vec: unitVec(1),
        });
      }
      db.close();
      const engine = createDejaVuEngine({ dbPath, embedder: mockEmbedder });
      await engine.warm();
      const flatRes = await engine.recall({ text: queryText, sessionId: 's-flat', dryRun: true });
      assert.equal(flatRes.hit, false, '4 张完全同向无区分度卡片不应误触发');
    } finally {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

test('P0-5 worker cold start: backtracks last 200 rows instead of skipping entire history', async () => {
  const dir = makeTmpDir('dejavu-coldstart-');
  const metaPath = path.join(dir, 'meta.sqlite');
  const dbPath = path.join(dir, 'dejavu.db');
  try {
    const mDb = openSqlite(metaPath, { mode: 'readwrite' });
    mDb.exec(`
      CREATE TABLE echo_index_sources (echo_source_id INTEGER PRIMARY KEY, namespace TEXT);
      CREATE TABLE echo_words (
        echo_source_id INTEGER, session TEXT, seq INTEGER, t TEXT, role TEXT, content_class TEXT, text TEXT
      );
    `);
    mDb.prepare('INSERT INTO echo_index_sources (echo_source_id, namespace) VALUES (1, ?)').run('log');
    const ins = mDb.prepare('INSERT INTO echo_words VALUES (?, ?, ?, ?, ?, ?, ?)');
    for (let i = 1; i <= 260; i++) {
      ins.run(1, `sess-${Math.floor(i / 4)}`, i, '2026-12-01T00:00:00.000Z', 'user', 'dialogue', `第 ${i} 条历史测试对话内容水培薄荷`);
    }
    mDb.close();

    const engine = createDejaVuEngine({ dbPath, embedder: mockEmbedder });
    // llm 未就绪时应将游标回溯到 maxRowid - 200 (= 60) 而非直接跳到 260
    const worker = createDejaVuWorker({ metaPath, dbPath, engine, llm: null });
    const r = await worker.runOnce('cold-start-test');
    assert.equal(r.ok, true);
    assert.equal(r.code, 'WATERMARK_INITIALIZED');
    assert.equal(r.watermarkRowid, 60);
    assert.equal(r.seedWindow, 200);

    const gDb = openSqlite(dbPath, { mode: 'readonly' });
    assert.equal(getStateMark(gDb, 'dejavu_word_rowid'), 60);
    gDb.close();
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('continuity 3.0: preview (no gn fallback), arm, host lock, subagent block, atomic 1-shot consume', () => {
  const dir = makeTmpDir();
  const metaPath = path.join(dir, 'meta.sqlite');
  const dbPath = path.join(dir, 'dejavu.db');
  try {
    createMockMetaDb(metaPath);
    const continuity = createDejaVuContinuity({
      metaPath,
      dbPath,
      userLabel: '访客',
      assistantLabel: '向导',
    });

    const st0 = continuity.status();
    assert.equal(st0.ok, true);
    assert.equal(st0.arm.armed, false);
    assert.equal(st0.mainSessions.length, 1);
    assert.equal(st0.mainSessions[0].sessionId, 'session-human-01');

    const pv = continuity.preview({ mode: 'latest_tail', turns: 4 });
    assert.equal(pv.ok, true);
    assert.ok(pv.text.includes('访客：'));
    assert.ok(pv.text.includes('向导：'));
    assert.ok(pv.text.includes('水培薄荷'));

    const armed = continuity.arm({ mode: 'latest_tail', targetHost: 'antigravity', ttlMinutes: 30 });
    assert.equal(armed.ok, true);
    assert.equal(armed.arm.armed, true);

    // 拦截子代理
    assert.equal(isSubagentRequest({ sessionId: 'committee-x', firstUserText: 'hello' }).blocked, true);
    const blk = continuity.consume({ host: 'antigravity', sessionId: 'committee-1', isNewSession: true, firstUserText: '继续' });
    assert.equal(blk.injected, false);

    // 拦截宿主不匹配
    const wrongHost = continuity.consume({ host: 'dsh', sessionId: 'session-new-1', isNewSession: true, firstUserText: '继续干活' });
    assert.equal(wrongHost.injected, false);
    assert.equal(wrongHost.reason, 'host_mismatch');

    // 正确宿主 + 真实新会话 -> 消费一次并立刻复位
    const ok1 = continuity.consume({ host: 'antigravity', sessionId: 'agy-new-1', isNewSession: true, firstUserText: '继续干活' });
    assert.equal(ok1.injected, true);
    assert.ok(ok1.text.includes('水培薄荷'));

    // 二次消费必须为 not_armed
    const ok2 = continuity.consume({ host: 'antigravity', sessionId: 'agy-new-2', isNewSession: true, firstUserText: '再次测试' });
    assert.equal(ok2.injected, false);
    assert.equal(ok2.reason, 'not_armed');

    const st1 = continuity.status();
    assert.equal(st1.arm.armed, false);
    assert.equal(st1.logs.length, 1);
    assert.equal(st1.logs[0].sessionId, 'agy-new-1');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('HTTP handler & plugin activate lifecycle: auth gate, loopback guard, UI, and MCP tools', async () => {
  const dir = makeTmpDir();
  const dataDir = path.join(dir, 'data');
  const pluginDataDir = path.join(dataDir, 'plugins', 'dejavu', 'data');
  fs.mkdirSync(pluginDataDir, { recursive: true });
  const secretToken = 'test-secret-token-1234567890abcdef';
  fs.writeFileSync(path.join(dataDir, 'token.txt'), secretToken, 'utf8');

  const metaPath = path.join(dataDir, 'meta.sqlite');
  createMockMetaDb(metaPath);

  const routes = [];
  const mcpTools = new Map();
  const services = new Map();
  const tailProviders = [];
  const disposers = [];
  const timers = new Set();

  const ctx = {
    id: 'dejavu',
    config: { dataDir },
    dataDir,
    pluginDataDir,
    log() {},
    getService() { return null; },
    registerService(name, impl) { services.set(name, impl); },
    registerTailProvider(spec) { tailProviders.push(spec); },
    registerRoute(method, pattern, handler) { routes.push({ method, pattern, handler }); },
    registerMcpTool(spec) { mcpTools.set(spec.name, spec); },
    setTimeout(fn, ms) { const h = setTimeout(fn, ms); h.unref?.(); timers.add(h); return h; },
    clearTimeout(h) { clearTimeout(h); timers.delete(h); },
    setInterval(fn, ms) { const h = setInterval(fn, ms); h.unref?.(); timers.add(h); return h; },
    clearInterval(h) { clearInterval(h); timers.delete(h); },
    onDispose(fn) { disposers.push(fn); },
  };

  try {
    await activate(ctx);
    assert.ok(services.has('dejavu'));
    assert.ok(services.has('dejavuContinuity'));
    assert.equal(tailProviders.length, 1);
    assert.equal(tailProviders[0].id, 'dejavu-card');
    assert.equal(mcpTools.size, 5);
    assert.ok(routes.length >= 5);

    // 验证包尾提供者：空文本直接返回 null，不阻塞主循环
    assert.equal(await tailProviders[0].handler({ sessionId: 's1', latestUserText: '' }), null);

    const handler = routes[0].handler;
    // 非回环直接 403
    const r403 = await invokeHandler(handler, { method: 'GET', url: '/api/p/dejavu/status', remoteAddress: '192.168.1.9' });
    assert.equal(r403.status, 403);

    // 只读 status 200
    const rStatus = await invokeHandler(handler, { method: 'GET', url: '/api/p/dejavu/status' });
    assert.equal(rStatus.status, 200);
    assert.equal(rStatus.json.ok, true);

    // UI 页面注入 __SOUL_TOKEN
    const rUi = await invokeHandler(handler, { method: 'GET', url: '/api/p/dejavu/ui' });
    assert.equal(rUi.status, 200);
    assert.ok(rUi.text.includes('window.__SOUL_TOKEN='));

    // 写接口无 token 返回 401
    const r401 = await invokeHandler(handler, {
      method: 'POST',
      url: '/api/dejavu/cards/upsert',
      body: { topic: '测试主题', currentText: '测试内容' },
    });
    assert.equal(r401.status, 401);

    // 写接口带 token 成功
    const r200 = await invokeHandler(handler, {
      method: 'POST',
      url: '/api/p/dejavu/cards/upsert',
      headers: { authorization: 'Bearer ' + secretToken },
      body: { topic: '测试主题', currentText: '测试内容' },
    });
    assert.equal(r200.status, 200);
    assert.equal(r200.json.card.topic, '测试主题');

    // MCP 工具可调用
    const mcpStatus = await mcpTools.get('dejavu_status').handler({});
    assert.equal(mcpStatus.ok, true);
    assert.equal(mcpStatus.counts.active, 1);
  } finally {
    for (const d of disposers) await d();
    for (const t of timers) { clearTimeout(t); clearInterval(t); }
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
