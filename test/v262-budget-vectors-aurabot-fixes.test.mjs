import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import http from 'node:http';
import net from 'node:net';
import { createHash } from 'node:crypto';

import { DEFAULTS } from '../src/config.mjs';
import {
  DEFAULT_BUDGET_RATIO,
  resolveEffectiveContextWindow,
  computeEffectiveContextBudget,
} from '../src/llm/context-window.mjs';
import { SessionStore } from '../src/session/store.mjs';
import { FRAME } from '../src/session/frame.mjs';
import { ToolRegistry } from '../src/tools/registry.mjs';
import { AgentLoop } from '../src/agent/loop.mjs';
import {
  compactNativeSessionAsync,
  SUMMARY_FRAME_TYPE,
} from '../src/agent/context-manager.mjs';
import { LlmClient } from '../src/llm/client.mjs';
import { createServer } from '../src/web/server.mjs';

import { openMetaStore } from '../src/db/index.mjs';
import {
  openVectorsStore,
  resolveVectorsDbPath,
} from '../src/db/vectors-store.mjs';
import {
  registerEchoVectorModel,
  putEchoSourceVectors,
  searchEchoSourceVectors,
} from '../src/db/echo-vectors.mjs';
import { putWindowVectors } from '../src/db/echo-windows.mjs';
import { searchWindowVectors } from '../src/db/echo-window-search.mjs';
import { inspectTieredStorageHealth } from '../src/db/tiered-storage.mjs';

import { createAurabotCtx } from '../src/aurabot/adapter/ctx.mjs';
import { canStartOneBot, canAutoStartSnowLuma } from '../src/aurabot/src/host.js';
import {
  probeQqGateway,
  connectQqOneClick,
  syncCoreTransportFromAurabotConfig,
} from '../src/aurabot/qq-connect.mjs';

const sha256 = (s) => createHash('sha256').update(String(s), 'utf8').digest('hex');

function makeTmpDir(prefix) {
  return fs.mkdtempSync(path.join(os.tmpdir(), prefix));
}

function makeUnitVec(dim, hotIdx) {
  const arr = new Float32Array(dim);
  for (let i = 0; i < dim; i++) arr[i] = i === hotIdx ? 1.0 : 0.01;
  let sq = 0;
  for (let i = 0; i < dim; i++) sq += arr[i] * arr[i];
  const inv = 1 / Math.sqrt(sq);
  for (let i = 0; i < dim; i++) arr[i] *= inv;
  return arr;
}

function startMockHttp(handler) {
  return new Promise((resolve) => {
    const srv = http.createServer(handler);
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      resolve({
        url: `http://127.0.0.1:${port}`,
        port,
        close: () => new Promise((r) => srv.close(r)),
      });
    });
  });
}

function startMockTcp() {
  return new Promise((resolve) => {
    const srv = net.createServer((sock) => sock.end());
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      resolve({
        wsUrl: `ws://127.0.0.1:${port}/`,
        port,
        close: () => new Promise((r) => srv.close(r)),
      });
    });
  });
}

// ============================================================================
// 任务 1：换气预算不砍成 34K + 防 0-token 换气死循环 + /api/context/vitals 一致性
// ============================================================================

test('Task 1A: 128K + 64K maxTokens budget stays ~96K-104K (never 34K), 1M ~880K+, modelOverrides & context.windowTokens wired', () => {
  assert.equal(DEFAULT_BUDGET_RATIO, 0.90);
  assert.equal(DEFAULTS.context.maxTokens, null, 'DEFAULTS.context.maxTokens 不得硬编码 40000 截断大模型');
  assert.equal(DEFAULTS.context.budgetRatio, 0.90);

  // 128K (131072) + 64K (65536) maxOutputTokens
  const b128 = computeEffectiveContextBudget({
    contextWindow: 131072,
    maxOutputTokens: 65536,
  });
  assert.ok(b128.outputReserve <= 16384, `128K 输出预留应 <= 16384，实际 ${b128.outputReserve}`);
  assert.ok(b128.safetyMargin <= 4096, `安全余量应 <= 4096，实际 ${b128.safetyMargin}`);
  assert.ok(b128.budgetTokens >= 94000 && b128.budgetTokens <= 106000,
    `128K + 64K 输出有效输入预算应在 94K-106K，实际 ${b128.budgetTokens}`);
  const wm72 = Math.floor(b128.budgetTokens * 0.72);
  assert.ok(wm72 >= 68000, `72% 水位线应 >= 68K，不再 34K 狂压，实际 ${wm72}`);

  // 1M (1048576) + 64K maxOutputTokens
  const b1m = computeEffectiveContextBudget({
    contextWindow: 1048576,
    maxOutputTokens: 65536,
  });
  assert.ok(b1m.budgetTokens >= 880000, `1M 有效预算应 >= 880K，实际 ${b1m.budgetTokens}`);

  // deepseek-v4.1-flash 识别为 1M preset
  const dsV4 = resolveEffectiveContextWindow({
    config: structuredClone(DEFAULTS),
    providerId: 'deepseek-official',
    modelId: 'deepseek-v4.1-flash',
  });
  assert.equal(dsV4.contextWindow, 1048576);
  assert.equal(dsV4.contextWindowSource, 'preset');

  // llm.modelOverrides 与 providers[pid].modelOverrides 联动
  const cfgOv = structuredClone(DEFAULTS);
  cfgOv.llm.modelOverrides = { 'custom-x': { contextWindow: 256000 } };
  const ovRes = resolveEffectiveContextWindow({
    config: cfgOv,
    providerId: 'custom-p',
    modelId: 'custom-x',
  });
  assert.equal(ovRes.contextWindow, 256000);
  assert.equal(ovRes.contextWindowSource, 'user');

  // context.windowTokens（非默认 1M）联动进未知模型兜底
  const cfgCtxWin = structuredClone(DEFAULTS);
  cfgCtxWin.context.windowTokens = 196608;
  const ctxWinRes = resolveEffectiveContextWindow({
    config: cfgCtxWin,
    providerId: 'unknown-p',
    modelId: 'unknown-model-xyz',
  });
  assert.equal(ctxWinRes.contextWindow, 196608);
  assert.equal(ctxWinRes.contextWindowSource, 'user');
  assert.equal(ctxWinRes.overrideScope, 'context-window');
});

test('Task 1B: prevents 0-token/low-savings compaction death spiral and enforces step cooldown', async () => {
  const dir = makeTmpDir('as-v262-compact-guard-');
  try {
    const store = new SessionStore(dir);
    const sid = store.create(dir, null, { id: 's_no_spiral' }).id;
    // 短历史帧（总计远不足 2000 tokens）
    for (let i = 1; i <= 10; i++) {
      store.append(sid, FRAME.USER, { text: `短问 #${i}` });
      store.append(sid, FRAME.ASSISTANT, { text: `短答 #${i}` });
    }
    const framesBefore = store.load(sid).frames.length;

    // 1. 直接调 compactNativeSessionAsync(reason='watermark', force=false) 必须以 low-savings 跳过且不写盘
    const skipped = await compactNativeSessionAsync({
      store,
      sessionId: sid,
      reason: 'watermark',
      keepTailFrames: 4,
      ratio: 0.5,
      force: false,
    });
    assert.equal(skipped.ok, true);
    assert.equal(skipped.compacted, false);
    assert.equal(skipped.skippedReason, 'low-savings');
    assert.equal(store.load(sid).frames.length, framesBefore, 'low-savings 时严禁写入 summary 或 event 帧');

    // 2. AgentLoop 多步工具回合：超大固定 system prompt (占 80%+ 预算) + 少量历史帧 → 绝不触发空压死循环
    let stepCalls = 0;
    const mockLlm = {
      model: 'deepseek-chat',
      provider: 'deepseek-official',
      async chatRetry() {
        stepCalls++;
        if (stepCalls <= 3) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: `c_${stepCalls}`, name: 'noop_tool', arguments: { step: stepCalls } }],
          };
        }
        return { text: '多步执行完成，未被空压打断', reasoning: '', toolCalls: [] };
      },
    };
    const tools = new ToolRegistry();
    tools.register({
      name: 'noop_tool',
      description: 'noop',
      parameters: { type: 'object', properties: { step: { type: 'number' } } },
      digest: { kind: 'text', targetArgs: [] },
      async handler({ step }) { return `ok-${step}`; },
    });
    const cfg = structuredClone(DEFAULTS);
    cfg.huanqi = { processGuard: false };
    cfg.context = {
      ...cfg.context,
      maxTokens: 20000,
      keepTailFrames: 4,
      compactWatermarkRatio: 0.72,
    };

    const loop = new AgentLoop({ store, llm: mockLlm, tools, config: cfg });
    const events = [];
    const hugeFixedSystem = '固定系统规则与大量工具定义说明段落。'.repeat(1800); // ~16K tokens (> 72% of 20K)
    const turnRes = await loop.turn(sid, (ev) => events.push(ev), {
      systemContext: hugeFixedSystem,
      maxSteps: 6,
    });
    assert.equal(turnRes.text, '多步执行完成，未被空压打断');
    assert.equal(events.filter((e) => e.kind === 'context_compacted').length, 0,
      '固定系统前缀占高比例但历史很小时，严禁触发无意义换气压缩');
    assert.equal(store.load(sid).frames.filter((f) => f.type === SUMMARY_FRAME_TYPE).length, 0);

    // 3. 步间冷却验证：大历史首次成功压缩后，紧邻 2 步即使水印仍高也不连续每步狂刷压缩
    const sidCool = store.create(dir, null, { id: 's_cooldown' }).id;
    for (let i = 1; i <= 14; i++) {
      store.append(sidCool, FRAME.USER, { text: `长任务轮次 #${i}：` + '详细日志与排查记录正文内容。'.repeat(70) });
      store.append(sidCool, FRAME.ASSISTANT, { text: `长任务回复 #${i}：` + '阶段分析结论与代码变更明细。'.repeat(70) });
    }
    let coolCalls = 0;
    const coolLlm = {
      model: 'deepseek-chat',
      provider: 'deepseek-official',
      async chatRetry() {
        coolCalls++;
        if (coolCalls <= 3) {
          return {
            text: '',
            reasoning: '',
            toolCalls: [{ id: `cool_${coolCalls}`, name: 'noop_tool', arguments: { step: coolCalls } }],
          };
        }
        return { text: '冷却校验结束', reasoning: '', toolCalls: [] };
      },
    };
    const cfgCool = structuredClone(DEFAULTS);
    cfgCool.huanqi = { processGuard: false };
    cfgCool.context = {
      ...cfgCool.context,
      maxTokens: 16000,
      keepTailFrames: 4,
      compactWatermarkRatio: 0.45,
    };
    const loopCool = new AgentLoop({ store, llm: coolLlm, tools, config: cfgCool });
    const coolEvents = [];
    await loopCool.turn(sidCool, (ev) => coolEvents.push(ev), { maxSteps: 6 });
    const compactEvents = coolEvents.filter((e) => e.kind === 'context_compacted');
    assert.equal(compactEvents.length, 1, `步间冷却应阻止连续 3 步反复刷换气，实际触发次数=${compactEvents.length}`);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Task 1C: /api/context/vitals matches loop.__lastBudget and unified budget denominator', async () => {
  const tmpDir = makeTmpDir('as-v262-vitals-');
  const dataDir = path.join(tmpDir, 'data');
  fs.mkdirSync(dataDir, { recursive: true });
  const store = new SessionStore(dataDir);
  const sess = store.create(tmpDir, null, { id: 's_vitals_check' });
  store.append(sess.id, FRAME.USER, { text: '测试肺活量一致性' });

  const config = structuredClone(DEFAULTS);
  config.dataDir = dataDir;
  config.llm.provider = 'deepseek-official';
  config.llm.model = 'deepseek-chat';
  config.llm.maxTokens = 65536;

  const llm = new LlmClient({
    protocol: 'openai',
    provider: 'deepseek-official',
    model: 'deepseek-chat',
    apiKey: '',
  });

  const mockLoop = {
    organs: [],
    activeRuns: () => [],
    __budgetSession: sess.id,
    __lastBudget: {
      calibratedTotalTokens: 77000,
      totalTokens: 76500,
      keptTokens: 45000,
      budgetTokens: 97484,
      contextWindow: 131072,
      contextWindowSource: 'preset',
      watermarkRatio: 77000 / 97484,
    },
  };

  const srv = createServer({
    config,
    store,
    llm,
    loop: mockLoop,
    tools: { specs: () => [], tools: new Map() },
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${srv.address().port}`;
  try {
    // 1. 命中 live __lastBudget：77K / 97484 ≈ 79%，绝不再报 0%
    const res1 = await fetch(`${base}/api/context/vitals?session=${encodeURIComponent(sess.id)}`);
    assert.equal(res1.status, 200);
    const v1 = await res1.json();
    assert.equal(v1.source, 'live-budget');
    assert.equal(v1.estimatedTokens, 77000);
    assert.equal(v1.budgetTokens, 97484);
    assert.equal(v1.windowTokens, 131072);
    assert.equal(v1.usageRatio, Number((77000 / 97484).toFixed(4)));
    assert.ok(v1.usageRatio > 0.75, '77K 占用时肺活量应真实反映 ~79% 而非 0%');
    assert.equal(v1.level, 'alert');

    // 2. 无 live __lastBudget 时，使用与 loop 同口径的 computeEffectiveContextBudget + tools/systemPrefix 估算
    mockLoop.__lastBudget = null;
    const res2 = await fetch(`${base}/api/context/vitals?session=${encodeURIComponent(sess.id)}`);
    assert.equal(res2.status, 200);
    const v2 = await res2.json();
    assert.equal(v2.source, 'estimated');
    const expectedBudget = computeEffectiveContextBudget({
      contextWindow: 131072,
      maxOutputTokens: 65536,
      budgetRatio: config.context.budgetRatio,
      safetyMargin: config.context.safetyMargin,
    }).budgetTokens;
    assert.equal(v2.budgetTokens, expectedBudget);
  } finally {
    await new Promise((r) => srv.close(r));
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});

// ============================================================================
// 任务 2：vectors.sqlite 统一读写 + 半迁移热回退不误报 + 不出危险删除建议
// ============================================================================

function seedEchoMetaDb(metaPath) {
  const store = openMetaStore({ path: metaPath, mode: 'readwrite' });
  store.migrate();
  const db = store.db;
  const now = '2026-12-10T00:00:00.000Z';
  const sid = 'echo-src-v262';
  const words = [
    { wordOrd: 0, session: 's1', seq: 1, text: '关于量子计算的初步设计记录与验证实验。' },
    { wordOrd: 1, session: 's1', seq: 2, text: '关于分层向量库自动切换读写的排查结论。' },
    { wordOrd: 2, session: 's1', seq: 3, text: '关于换气预算与肺活量一致性的修复方案。' },
  ].map((w) => ({ ...w, contentHash: sha256(`${sid}|${w.wordOrd}|${w.text}`) }));

  db.prepare([
    'INSERT INTO echo_index_sources (echo_source_id, source_path, source_version, namespace, generation, state, cursor_seq, cursor_json, words_count, summaries_count, src_seq_count, source_sha256, source_bytes, built_at, imported_at, importer)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' ')).run(sid, '/synthetic/echo/v262', 'echo-index/1', 'log', 5, 'committed', 3, '{"seq":3}', words.length, 0, 0, sha256('src'), 1024, now, now, 'test');

  const insW = db.prepare([
    'INSERT INTO echo_words (echo_source_id, word_ord, src_line, t, session, ws, seq, turn, log, role, kind, len, truncated, text, content_hash, content_class)',
    'VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)',
  ].join(' '));
  words.forEach((w, idx) => {
    insW.run(sid, w.wordOrd, idx + 1, now, w.session, 'ws', w.seq, idx, 'log', 'user', 'human', w.text.length, 0, w.text, w.contentHash, 'dialogue');
  });
  return { store, db, sid, words };
}

test('Task 2A: when vectors.sqlite exists, writes and reads automatically route to vectors.sqlite without splitting meta.sqlite', () => {
  const dir = makeTmpDir('as-v262-vec-route-');
  const metaPath = path.join(dir, 'meta.sqlite');
  const vecPath = resolveVectorsDbPath(metaPath);
  const { store, db, sid, words } = seedEchoMetaDb(metaPath);
  // 预先创建空 vectors.sqlite（模拟已初始化向量分库）
  const initVec = openVectorsStore(vecPath, { readOnly: false });
  initVec.close();

  try {
    const dim = 16;
    const wordSpec = {
      modelId: 'test/bge-mini',
      revision: 'r1',
      modelSha256: sha256('bge-word'),
      tokenizerSpec: sha256('tok'),
      preprocessSpec: JSON.stringify({ queryPrefix: 'q:', documentPrefix: '', maxInputChars: 512, truncation: 'slice' }),
      poolingSpec: 'cls',
      normalize: true,
      dimension: dim,
      maxSeqLength: 512,
    };
    const winSpec = {
      ...wordSpec,
      revision: 'r1-win',
      preprocessSpec: JSON.stringify({ queryPrefix: 'q:', documentPrefix: '', maxInputChars: 512, truncation: 'slice', granularity: 'sentence-window' }),
    };

    const regWord = registerEchoVectorModel(db, wordSpec);
    assert.equal(regWord.store, 'vectors.sqlite');
    const putW = putEchoSourceVectors(db, sid, wordSpec, words.map((w, i) => ({
      wordOrd: w.wordOrd,
      contentHash: w.contentHash,
      vector: makeUnitVec(dim, i + 1),
    })));
    assert.equal(putW.store, 'vectors.sqlite');

    const regWin = registerEchoVectorModel(db, winSpec);
    assert.equal(regWin.store, 'vectors.sqlite');
    const putWin = putWindowVectors(db, sid, regWin.modelKey, dim, words.map((w, i) => ({
      wordOrd: w.wordOrd,
      windowOrd: 0,
      charStart: 0,
      charEnd: w.text.length,
      text: w.text,
      sourceContentHash: w.contentHash,
      vector: makeUnitVec(dim, i + 5),
    })), { mode: 'replace' });
    assert.equal(putWin.store, 'vectors.sqlite');

    // 验证 meta.sqlite 中 0 行向量（绝无双库分裂）
    assert.equal(db.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors').get().n, 0);
    assert.equal(db.prepare('SELECT COUNT(*) AS n FROM echo_word_windows').get().n, 0);

    // 验证 vectors.sqlite 中已完整写入且含 vec_q8
    const vecRo = openVectorsStore(vecPath, { readOnly: true });
    try {
      assert.equal(vecRo.db.prepare('SELECT COUNT(*) AS n FROM echo_word_vectors').get().n, 3);
      assert.equal(vecRo.db.prepare('SELECT COUNT(*) AS n FROM echo_word_windows').get().n, 3);
      assert.equal(vecRo.db.prepare('SELECT COUNT(*) AS n FROM echo_word_windows WHERE vec_q8 IS NOT NULL').get().n, 3);
    } finally {
      vecRo.close();
    }

    // 读端验证：词检索与句窗检索均直读 vectors.sqlite 并命中精准结果
    const wordHit = searchEchoSourceVectors(db, makeUnitVec(dim, 2), { echoSourceId: sid, modelKey: regWord.modelKey, limit: 2 });
    assert.equal(wordHit.store, 'vectors.sqlite');
    assert.equal(wordHit.results[0].ptr, 'log:s1#seq=2');

    const winHit = searchWindowVectors(db, makeUnitVec(dim, 7), { echoSourceId: sid, modelKey: regWin.modelKey, limit: 2 });
    assert.equal(winHit.store, 'vectors.sqlite');
    assert.equal(winHit.results[0].ptr, 'log:s1#seq=3');
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Task 2B & 2C: partially-tiered stale vectors.sqlite safely falls back to verified meta.sqlite, fails closed when both stale, and emits safe sync-first guidance', () => {
  const dir = makeTmpDir('as-v262-partial-tier-');
  const metaPath = path.join(dir, 'meta.sqlite');
  const vecPath = resolveVectorsDbPath(metaPath);
  const { store, db, sid, words } = seedEchoMetaDb(metaPath);

  try {
    const dim = 16;
    const wordSpec = {
      modelId: 'test/bge-partial',
      revision: 'r2',
      modelSha256: sha256('bge-partial'),
      tokenizerSpec: sha256('tok-p'),
      preprocessSpec: JSON.stringify({ queryPrefix: 'q:', documentPrefix: '', maxInputChars: 512, truncation: 'slice' }),
      poolingSpec: 'cls',
      normalize: true,
      dimension: dim,
      maxSeqLength: 512,
    };
    const winSpec = {
      ...wordSpec,
      revision: 'r2-win',
      preprocessSpec: JSON.stringify({ queryPrefix: 'q:', documentPrefix: '', maxInputChars: 512, truncation: 'slice', granularity: 'sentence-window' }),
    };

    // 先在 meta.sqlite 写入完整、最新的当前代向量（模拟旧写入路径已服务最新代）
    const regWord = registerEchoVectorModel(db, wordSpec, { preferMetaOnly: true });
    putEchoSourceVectors(db, sid, wordSpec, words.map((w, i) => ({
      wordOrd: w.wordOrd,
      contentHash: w.contentHash,
      vector: makeUnitVec(dim, i + 1),
    })), { preferMetaOnly: true });

    const regWin = registerEchoVectorModel(db, winSpec, { preferMetaOnly: true });
    putWindowVectors(db, sid, regWin.modelKey, dim, words.map((w, i) => ({
      wordOrd: w.wordOrd,
      windowOrd: 0,
      charStart: 0,
      charEnd: w.text.length,
      text: w.text,
      sourceContentHash: w.contentHash,
      vector: makeUnitVec(dim, i + 4),
    })), { mode: 'replace', preferMetaOnly: true });

    // 再创建停摆在旧代的 vectors.sqlite（仅含 1 条旧行，落后于 meta.sqlite 的 3 条）
    const vecSt = openVectorsStore(vecPath, { readOnly: false });
    try {
      registerEchoVectorModel(db, wordSpec, { vectorDb: vecSt.db });
      putEchoSourceVectors(db, sid, wordSpec, [{
        wordOrd: words[0].wordOrd,
        contentHash: words[0].contentHash,
        vector: makeUnitVec(dim, 1),
      }], { vectorDb: vecSt.db });

      registerEchoVectorModel(db, winSpec, { vectorDb: vecSt.db });
      putWindowVectors(db, sid, regWin.modelKey, dim, [{
        wordOrd: words[0].wordOrd,
        windowOrd: 0,
        charStart: 0,
        charEnd: words[0].text.length,
        text: words[0].text,
        sourceContentHash: words[0].contentHash,
        vector: makeUnitVec(dim, 4),
      }], { mode: 'replace', vectorDb: vecSt.db });
    } finally {
      vecSt.close();
    }

    // 1. 读端安全回退：vectors.sqlite 滞后，但 meta.sqlite 与当前权威 generation & content_hash 严格一致 → 安全回退并标明来源
    const fbWord = searchEchoSourceVectors(db, makeUnitVec(dim, 3), { echoSourceId: sid, modelKey: regWord.modelKey, limit: 2 });
    assert.equal(fbWord.store, 'meta.sqlite (fallback-from-stale-tiered)');
    assert.equal(fbWord.results[0].ptr, 'log:s1#seq=3');

    const fbWin = searchWindowVectors(db, makeUnitVec(dim, 6), { echoSourceId: sid, modelKey: regWin.modelKey, limit: 2 });
    assert.equal(fbWin.store, 'meta.sqlite (fallback-from-stale-tiered)');
    assert.equal(fbWin.results[0].ptr, 'log:s1#seq=3');

    // 2. 诊断检查：partially-tiered 且 meta 仍在服役 → 绝不建议直接删除 meta 向量，必须输出安全三步指引
    const health = inspectTieredStorageHealth({ metaPath });
    assert.equal(health.tierStatus, 'partially-tiered');
    const syncRec = health.recommendations.find((r) => r.code === 'PARTIALLY_TIERED_VECTORS_SYNC_REQUIRED');
    assert.ok(syncRec, '必须产出 PARTIALLY_TIERED_VECTORS_SYNC_REQUIRED 安全迁移指引');
    assert.equal(syncRec.doNotDeleteMetaVectorsYet, true);
    assert.ok(Array.isArray(syncRec.safeOrder) && syncRec.safeOrder.length === 3);
    assert.ok(syncRec.message.includes('切勿直接删除'));
    assert.equal(
      health.recommendations.some((r) => r.code === 'DEPRECATED_VECTOR_MODELS'),
      false,
      '半迁移活跃态下不得产出直接淘汰/删除 meta 向量表的旧建议',
    );

    // 3. 严守真相红线：若两边都漂移（篡改 echo_words.content_hash），必须抛 STALE 绝不静默返回旧向量
    db.prepare('UPDATE echo_words SET content_hash=? WHERE echo_source_id=? AND word_ord=0')
      .run(sha256('tampered-word-0'), sid);
    assert.throws(
      () => searchEchoSourceVectors(db, makeUnitVec(dim, 1), { echoSourceId: sid, modelKey: regWord.modelKey, limit: 2 }),
      (err) => err && err.code === 'ECHO_VECTOR_STALE',
      '两边都漂移时词向量检索必须抛 ECHO_VECTOR_STALE',
    );
    assert.throws(
      () => searchWindowVectors(db, makeUnitVec(dim, 4), { echoSourceId: sid, modelKey: regWin.modelKey, limit: 2 }),
      (err) => err && err.code === 'ECHO_WINDOW_STALE',
      '两边都漂移时句窗检索必须抛 ECHO_WINDOW_STALE',
    );
  } finally {
    store.close();
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

// ============================================================================
// 任务 3：AuraBot SnowLuma 受控自启门禁 + qq-connect autoStartSnowluma + 热同步重连
// ============================================================================

test('Task 3A: canAutoStartSnowLuma allows controlled startup even when onebotConnect=false, and blocks readonly/managedTemp/AURABOT_NO_CONNECT=1', () => {
  const normalAdapter = createAurabotCtx({ onebotConnect: false, snowlumaAutoStart: true, managedTemp: false });
  assert.equal(canStartOneBot(normalAdapter.ctx, {}), false, 'onebotConnect=false 时仍由 Core 独占 OneBot WS');
  assert.equal(canAutoStartSnowLuma(normalAdapter.ctx, {}), true, '正常启动允许受控拉起 SnowLuma');
  assert.equal(canAutoStartSnowLuma(normalAdapter.ctx, { AGENT_SOUL_READONLY: '1' }), false, '只读模式严禁拉起 SnowLuma');
  assert.equal(canAutoStartSnowLuma(normalAdapter.ctx, { AURABOT_NO_CONNECT: '1' }), false, 'AURABOT_NO_CONNECT=1 严禁拉起 SnowLuma');
  normalAdapter.ctx.dispose();

  const tempAdapter = createAurabotCtx({ onebotConnect: false, snowlumaAutoStart: true, managedTemp: true });
  assert.equal(canAutoStartSnowLuma(tempAdapter.ctx, {}), false, 'managedTemp 严禁拉起 SnowLuma');
  tempAdapter.ctx.dispose();

  const blockedAdapter = createAurabotCtx({ onebotConnect: false, snowlumaAutoStart: false });
  assert.equal(canAutoStartSnowLuma(blockedAdapter.ctx, {}), false);
  blockedAdapter.ctx.dispose();
});

test('Task 3B: probeQqGateway reports snowlumaStatus and connectQqOneClick({ autoStartSnowluma: true }) starts SnowLuma then connects', async () => {
  const dir = makeTmpDir('as-v262-qq-autostart-');
  const slDir = path.join(dir, 'snowluma-bin');
  fs.mkdirSync(slDir, { recursive: true });
  fs.writeFileSync(path.join(slDir, 'index.mjs'), '// mock snowluma entry\n', 'utf8');

  const cfgPath = path.join(dir, 'config.json');
  fs.writeFileSync(cfgPath, JSON.stringify({ events: {}, aurabot: { enabled: true } }, null, 2));

  let gatewayStarted = false;
  let startCalled = 0;

  const mockHttp = await startMockHttp((_req, res) => {
    res.writeHead(200, { 'content-type': 'application/json' });
    res.end(JSON.stringify({ status: 'ok', retcode: 0, data: { user_id: 20001, nickname: 'AutoStartBot' } }));
  });
  const mockWs = await startMockTcp();

  const fetchImpl = async (url, init) => {
    if (!gatewayStarted) {
      const e = new Error('connect ECONNREFUSED');
      e.code = 'ECONNREFUSED';
      throw e;
    }
    return fetch(url, init);
  };
  const tcpProbeImpl = async () => (gatewayStarted ? { reachable: true, latencyMs: 1, error: null } : { reachable: false, latencyMs: 1, error: 'ECONNREFUSED' });

  const mockAurabot = {
    getConfig: () => ({ enabled: true, gateway: 'snowluma', snowluma: { dir: slDir, autoStart: true } }),
    snowluma: {
      detect: () => ({ installed: true, dir: slDir, version: '1.15.0' }),
      running: async () => gatewayStarted,
      start: async () => {
        startCalled++;
        setTimeout(() => { gatewayStarted = true; }, 40);
        return { ok: true, message: 'SnowLuma started' };
      },
    },
  };

  try {
    // 1. 启动前探诊：精准返回 installed_not_running + start_snowluma
    const preProbe = await probeQqGateway({
      config: {},
      aurabot: mockAurabot,
      httpUrl: mockHttp.url,
      wsUrl: mockWs.wsUrl,
      probeSnowLuma: false,
      fetchImpl,
      tcpProbeImpl,
    });
    assert.equal(preProbe.status, 'gateway_offline');
    assert.equal(preProbe.snowlumaStatus, 'installed_not_running');
    assert.equal(preProbe.nextAction, 'start_snowluma');

    // 2. 未安装场景：精准返回 not_installed
    const notInstProbe = await probeQqGateway({
      config: {},
      aurabotConfig: { gateway: 'snowluma', snowluma: { dir: path.join(dir, 'missing-dir') } },
      httpUrl: mockHttp.url,
      wsUrl: mockWs.wsUrl,
      probeSnowLuma: false,
      fetchImpl,
      tcpProbeImpl,
    });
    assert.equal(notInstProbe.snowlumaStatus, 'not_installed');

    // 3. 一键打通 + autoStartSnowluma: true → 自动先调 snowluma.start()，等网关就绪后完成 4 步打通
    let reloadedOutbox = 0;
    let reloadedIngress = 0;
    const liveCfg = { events: {}, aurabot: { enabled: true } };
    const conn = await connectQqOneClick({
      config: liveCfg,
      configPath: cfgPath,
      aurabot: mockAurabot,
      options: {
        httpUrl: mockHttp.url,
        wsUrl: mockWs.wsUrl,
        autoStartSnowluma: true,
        snowlumaWaitMs: 2000,
        snowlumaPollMs: 50,
      },
      env: {},
      onReloadOutbox: () => { reloadedOutbox++; },
      onReloadIngress: () => { reloadedIngress++; },
      fetchImpl,
      tcpProbeImpl,
    });
    assert.equal(startCalled, 1, '应自动调用一次 aurabot.snowluma.start()');
    assert.equal(conn.ok, true);
    assert.equal(conn.connected, true);
    assert.equal(conn.snowlumaStatus, 'ready');
    assert.ok(conn.steps.some((s) => s.id === 'start_snowluma' && s.ok));
    assert.equal(reloadedOutbox, 1);
    assert.equal(reloadedIngress, 1);
    assert.equal(liveCfg.events.ingress.mode, 'direct-ws');
    assert.equal(liveCfg.events.egress.mode, 'onebot-http');
  } finally {
    await Promise.all([mockHttp.close(), mockWs.close()]);
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test('Task 3C: syncCoreTransportFromAurabotConfig hot-syncs ingress/outbox/qqRuntime on config toggle without restart', () => {
  const coreCfg = {
    events: {
      ingress: { mode: 'off', onebot: { wsUrl: '', tokenEnv: '' } },
      egress: { mode: 'off', onebot: { httpUrl: '', tokenEnv: '' } },
    },
  };
  const memEnv = {};
  let outboxReloads = 0;
  let ingressReloads = 0;

  const mockTok = ['unit', 'mem', 'tok'].join('-');
  // 打开总开关 + 配置 OneBot 端点
  const r1 = syncCoreTransportFromAurabotConfig({
    aurabotConfig: {
      enabled: true,
      gateway: 'onebot',
      botQQ: '100088',
      onebot: {
        httpUrl: 'http://127.0.0.1:3002',
        wsUrl: 'ws://127.0.0.1:3003/',
        accessToken: mockTok,
      },
    },
    config: coreCfg,
    env: memEnv,
    onReloadOutbox: () => { outboxReloads++; },
    onReloadIngress: () => { ingressReloads++; },
  });
  assert.equal(r1.synced, true);
  assert.equal(r1.changedOutbox, true);
  assert.equal(r1.changedIngress, true);
  assert.equal(outboxReloads, 1);
  assert.equal(ingressReloads, 1);
  assert.equal(coreCfg.events.ingress.mode, 'direct-ws');
  assert.equal(coreCfg.events.ingress.onebot.wsUrl, 'ws://127.0.0.1:3003/');
  assert.equal(coreCfg.events.ingress.onebot.selfId, '100088');
  assert.equal(coreCfg.events.egress.mode, 'onebot-http');
  assert.equal(coreCfg.events.egress.onebot.httpUrl, 'http://127.0.0.1:3002');
  // 零明文落 config：token 仅在内存 env 中，config 仅存 env 变量名
  assert.equal(memEnv[coreCfg.events.ingress.onebot.tokenEnv], mockTok);
  assert.equal(JSON.stringify(coreCfg).includes(mockTok), false);

  // 关闭总开关 → 自动热停 ingress/egress
  const r2 = syncCoreTransportFromAurabotConfig({
    aurabotConfig: { enabled: false, gateway: 'onebot' },
    config: coreCfg,
    env: memEnv,
    onReloadOutbox: () => { outboxReloads++; },
    onReloadIngress: () => { ingressReloads++; },
  });
  assert.equal(r2.synced, true);
  assert.equal(coreCfg.events.ingress.mode, 'off');
  assert.equal(coreCfg.events.egress.mode, 'off');
  assert.equal(outboxReloads, 2);
  assert.equal(ingressReloads, 2);
});
